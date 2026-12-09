/*
 * Scratch-style nested control blocks (goal §7.5).
 *
 * Pure, DOM-free document transforms that wrap a canvas selection in a new
 * control container and flatten it back. Only existing control kinds are
 * materialized — the wrapper is a normal `sequence` node, so validation,
 * lowering, the control-tree precheck and undo/redo all keep working with
 * no new opcode, journal event or runtime contract. Data edges never need
 * rewiring: wrapped nodes keep their ids, and a sequence carries no data
 * ports. The input document is never mutated.
 */
"use strict";

const WRAPPER_KIND = "sequence";
const SAFE_ID = /^[a-z0-9-]+$/;

function clone(value) {
  return JSON.parse(JSON.stringify(value));
}

function childIds(node, helpers) {
  return helpers.controlChildIds(node);
}

/* Replaces one control reference with one or many ids, honoring the slot
 * shape of each control kind. Fails when several ids would be forced into a
 * single-child slot. */
function replaceChildRef(node, oldId, newIds) {
  const next = clone(node);
  const many = newIds.length;
  if (next.kind === "sequence") {
    const index = (next.children || []).indexOf(oldId);
    if (index < 0) return null;
    next.children.splice(index, 1, ...newIds);
    next.children = [...new Set(next.children)];
    return next;
  }
  if (next.kind === "parallel") {
    const index = (next.branches || []).indexOf(oldId);
    if (index < 0) return null;
    next.branches.splice(index, 1, ...newIds);
    return next;
  }
  if (next.kind === "branch") {
    if (many !== 1) {
      throw new Error("a branch case holds one child; unwrap a single-child wrapper here");
    }
    let touched = false;
    for (const caseNode of next.cases || []) {
      if (caseNode.child === oldId) { caseNode.child = newIds[0]; touched = true; }
    }
    return touched ? next : null;
  }
  if (next.kind === "retry") {
    if (many !== 1) throw new Error("retry holds one child; unwrap a single-child wrapper here");
    if (next.child !== oldId) return null;
    next.child = newIds[0];
    return next;
  }
  if (next.kind === "handle") {
    if (many !== 1) throw new Error("handle slots hold one child; unwrap a single-child wrapper here");
    let touched = false;
    if (next.child === oldId) { next.child = newIds[0]; touched = true; }
    if (next.handler === oldId) { next.handler = newIds[0]; touched = true; }
    return touched ? next : null;
  }
  if (next.kind === "loop") {
    if (many !== 1) throw new Error("a loop body holds one child; unwrap a single-child wrapper here");
    if (next.body !== oldId) return null;
    next.body = newIds[0];
    return next;
  }
  return null;
}

/* Single-pass parent rewrite for wrapping: every selected top-level id is
 * mapped onto the wrapper id at its existing position. Single-slot kinds
 * can only host one selected child. */
function rewriteParentForWrap(parent, topLevelSet, wrapperId) {
  const next = clone(parent);
  if (next.kind === "sequence") {
    next.children = (next.children || [])
      .map((id) => (topLevelSet.has(id) ? wrapperId : id));
    next.children = [...new Set(next.children)];
    return next;
  }
  if (next.kind === "parallel") {
    next.branches = (next.branches || [])
      .map((id) => (topLevelSet.has(id) ? wrapperId : id));
    return next;
  }
  const single = [...topLevelSet];
  if (single.length !== 1) {
    throw new Error(`${next.kind} slots hold one child; wrap one selected node here`);
  }
  const oldId = single[0];
  if (next.kind === "branch") {
    let touched = false;
    for (const caseNode of next.cases || []) {
      if (caseNode.child === oldId) { caseNode.child = wrapperId; touched = true; }
    }
    if (!touched) throw new Error(`branch ${next.id} does not reference ${oldId}`);
    return next;
  }
  if (next.kind === "retry") {
    if (next.child !== oldId) throw new Error(`retry ${next.id} does not reference ${oldId}`);
    next.child = wrapperId;
    return next;
  }
  if (next.kind === "handle") {
    let touched = false;
    if (next.child === oldId) { next.child = wrapperId; touched = true; }
    if (next.handler === oldId) { next.handler = wrapperId; touched = true; }
    if (!touched) throw new Error(`handle ${next.id} does not reference ${oldId}`);
    return next;
  }
  if (next.kind === "loop") {
    if (next.body !== oldId) throw new Error(`loop ${next.id} body does not reference ${oldId}`);
    next.body = wrapperId;
    return next;
  }
  throw new Error(`node kind ${next.kind} has no control children to wrap`);
}

/* Validates the closed-subtree precondition shared with module
 * encapsulation and returns the top-level (outermost) selected ids. */
function topLevelSelection(document, selectedIds, helpers) {
  const ids = [...new Set(selectedIds)];
  if (!ids.length) throw new Error("scratch wrap requires a non-empty selection");
  const selected = new Set(ids);
  const present = new Set((document.nodes || []).map((node) => node.id));
  for (const id of ids) {
    if (!present.has(id)) throw new Error(`selection contains unknown node ${id}`);
  }
  for (const id of ids) {
    const node = document.nodes.find((candidate) => candidate.id === id);
    if (["input", "output", "module"].includes(node.kind)) {
      throw new Error(`cannot wrap node kind ${node.kind} in a control container`);
    }
    // Control closure: every control child of a selected node is selected too.
    for (const child of childIds(node, helpers)) {
      if (!selected.has(child)) {
        throw new Error(`control child ${child} of ${id} must be selected with its parent`);
      }
    }
  }
  return ids.filter((id) => {
    const parent = helpers.findControlParent(document, id);
    return !parent || !selected.has(parent.id);
  });
}

/* Wraps a closed control subtree in a fresh sequence container. The wrapper
 * takes the selection's place in the parent control tree; when the document
 * root itself is wrapped, the wrapper becomes the new root. */
function wrapSelection(document, selectedIds, spec) {
  const helpers = globalThis.AfModuleEditor;
  if (!spec || !SAFE_ID.test(spec.id || "")) {
    throw new Error("unsafe scratch container id");
  }
  if ((document.nodes || []).some((node) => node.id === spec.id)) {
    throw new Error(`node id ${spec.id} already exists`);
  }
  const topLevel = topLevelSelection(document, selectedIds, helpers);
  const parents = new Set(
    topLevel.map((id) => helpers.findControlParent(document, id)?.id || "__root__"),
  );
  if (parents.size !== 1) {
    throw new Error("selected nodes must share one control parent");
  }
  const wrapper = { id: spec.id, kind: WRAPPER_KIND, children: [...topLevel] };
  const nodes = (document.nodes || []).map(clone);
  let root = document.root;
  const parentId = [...parents][0];

  if (parentId === "__root__") {
    // Root replacement: a single-root tree can only wrap the root node.
    if (topLevel.length !== 1 || topLevel[0] !== document.root) {
      throw new Error("only the document root can be wrapped without a control parent");
    }
    root = spec.id;
  } else {
    const parentIndex = nodes.findIndex((node) => node.id === parentId);
    nodes[parentIndex] = rewriteParentForWrap(
      nodes[parentIndex], new Set(topLevel), spec.id,
    );
  }
  nodes.push(wrapper);
  return {
    wrapper: spec.id,
    document: { ...clone(document), nodes, root },
  };
}

/* Flattens one sequence container back into its parent's control slot(s).
 * The wrapper node is removed; wrapped nodes and all data edges are kept. */
function unwrapContainer(document, containerId) {
  const helpers = globalThis.AfModuleEditor;
  const container = (document.nodes || []).find((node) => node.id === containerId);
  if (!container) throw new Error(`unknown container ${containerId}`);
  if (container.kind !== WRAPPER_KIND) {
    throw new Error(`node ${containerId} is not a ${WRAPPER_KIND} container`);
  }
  const children = [...(container.children || [])];
  if (!children.length) throw new Error(`container ${containerId} is empty`);
  const nodes = (document.nodes || []).map(clone);
  let root = document.root;
  const parent = helpers.findControlParent(document, containerId);

  if (!parent) {
    if (document.root !== containerId || children.length !== 1) {
      throw new Error("unwrapping a root container requires exactly one child");
    }
    root = children[0];
  } else {
    const parentIndex = nodes.findIndex((node) => node.id === parent.id);
    const replaced = replaceChildRef(nodes[parentIndex], containerId, children);
    if (!replaced) throw new Error(`parent ${parent.id} does not reference ${containerId}`);
    nodes[parentIndex] = replaced;
  }
  const nextNodes = nodes.filter((node) => node.id !== containerId);
  return {
    unwrapped: children,
    document: { ...clone(document), nodes: nextNodes, root },
  };
}

globalThis.ScratchBlocks = {
  WRAPPER_KIND,
  wrapSelection,
  unwrapContainer,
  replaceChildRef,
};
