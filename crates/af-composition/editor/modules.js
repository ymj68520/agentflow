/*
 * Reusable-module workbench primitives.
 *
 * Pure, DOM-free functions over the agentflow.workflow.experimental document
 * shape. The editor calls these from its UI; the headless harness loads the
 * file in a VM and asserts every transformation. No business execution and
 * no digest calculation happens in JavaScript: module content digests are
 * sealed by the authoritative `module.seal` session op so the editor cannot
 * invent an identity.
 */
"use strict";

const MODULE_NODE_KIND = "module";
const MODULE_FORMAT = "agentflow.module.experimental";
const MODULE_FORMAT_VERSION = 1;

/* ---------- undo / redo over serialized document snapshots ---------- */
function createEditHistory(initialDocument) {
  const undoStack = [];
  const redoStack = [];
  let current = cloneDocument(initialDocument);
  return {
    push(nextDocument) {
      undoStack.push(cloneDocument(current));
      redoStack.length = 0;
      current = cloneDocument(nextDocument);
      return current;
    },
    undo() {
      if (!undoStack.length) return current;
      redoStack.push(cloneDocument(current));
      current = undoStack.pop();
      return cloneDocument(current);
    },
    redo() {
      if (!redoStack.length) return current;
      undoStack.push(cloneDocument(current));
      current = redoStack.pop();
      return cloneDocument(current);
    },
    canUndo: () => undoStack.length > 0,
    canRedo: () => redoStack.length > 0,
    current: () => cloneDocument(current),
  };
}

function cloneDocument(document) {
  return JSON.parse(JSON.stringify(document));
}

/* ---------- module library view ---------- */
function moduleLibrary(document) {
  const modules = document.modules || [];
  return modules.map((module) => ({
    id: module.id,
    version: module.version,
    digest: module.digest || null,
    inputs: module.inputs.map((port) => ({ name: port.name, value_type: port.value_type })),
    outputs: module.outputs.map((port) => ({ name: port.name, value_type: port.value_type })),
    params: (module.params || []).map((param) => ({ name: param.name, value_type: param.value_type })),
  }));
}

/* ---------- control-tree helpers ---------- */
function controlChildIds(node) {
  if (!node) return [];
  if (node.kind === "sequence") return node.children || [];
  if (node.kind === "branch") return (node.cases || []).map((c) => c.child).filter(Boolean);
  if (node.kind === "retry") return node.child ? [node.child] : [];
  if (node.kind === "handle") return [node.child, node.handler].filter(Boolean);
  if (node.kind === "parallel") return node.branches || [];
  if (node.kind === "loop") return node.body ? [node.body] : [];
  return [];
}

function findControlParent(document, childId) {
  for (const node of document.nodes) {
    if (controlChildIds(node).includes(childId)) return node;
  }
  return null;
}

function componentsUsed(nodes) {
  const names = new Set();
  for (const node of nodes) {
    if ((node.kind === "agent" || node.kind === "tool") && node.component) {
      names.add(node.component);
    }
  }
  return [...names].sort();
}

/*
 * Builds a reusable module from a selected subgraph.
 *
 * The selection must be a closed control subtree under a single parent:
 * every control child of a selected node is selected too, and no input,
 * output or existing module instance may be selected. Crossing edges become
 * typed module input/output ports; internal edges move into the module body.
 * The returned document already contains the instance node, but its digest
 * (and the module's) stay empty until `attachSealedDigest` fills the value
 * returned by the `module.seal` session op.
 */
function buildEncapsulation(document, selectedIds, spec) {
  const ids = [...new Set(selectedIds)];
  if (!ids.length) throw new Error("encapsulation requires a non-empty selection");
  if (!/^[a-z0-9-]+$/.test(spec.id)) throw new Error("unsafe module id");
  if (!/^[a-z0-9.-]+$/.test(spec.version)) throw new Error("unsafe module version");
  if (!/^[a-z0-9-]+$/.test(spec.instanceId)) throw new Error("unsafe instance id");

  const selected = document.nodes.filter((node) => ids.includes(node.id));
  if (selected.length !== ids.length) throw new Error("selection contains unknown nodes");
  for (const node of selected) {
    if (["input", "output", MODULE_NODE_KIND].includes(node.kind)) {
      throw new Error(`cannot encapsulate node kind ${node.kind}`);
    }
    // Control closure: every control child must be selected too.
    for (const child of controlChildIds(node)) {
      if (!ids.includes(child)) {
        throw new Error(`control child ${child} of ${node.id} must also be selected`);
      }
    }
  }
  const parents = new Set(
    ids.map((id) => findControlParent(document, id)?.id || "__root__"),
  );
  if (parents.size !== 1) {
    throw new Error("selected nodes must share one control parent");
  }

  const selectedSet = new Set(ids);
  const bodyNodes = selected.map((node) => cloneDocument(node));
  const bodyEdges = [];
  const inputPorts = [];
  const outputPorts = [];
  const inboundBinding = new Map(); // `${nodeId}:${port}` -> module port name
  const outboundBinding = new Map(); // `${nodeId}:${port}` -> module port name

  let portCounter = 0;
  const nextPort = (prefix) => `${prefix}-${(portCounter += 1)}`;

  // Internal edges plus boundary rewiring inside the body.
  for (const edge of document.edges) {
    const fromInside = selectedSet.has(edge.from);
    const toInside = selectedSet.has(edge.to);
    if (fromInside && toInside) {
      bodyEdges.push(cloneDocument(edge));
    } else if (!fromInside && toInside) {
      const key = `${edge.to}:${edge.to_port}`;
      let portName = inboundBinding.get(key);
      if (!portName) {
        portName = nextPort("in");
        inboundBinding.set(key, portName);
        inputPorts.push({
          name: portName,
          value_type: "string",
          required: true,
          default: null,
        });
        const inputNode = {
          id: `boundary-${portName}`,
          kind: "input",
          name: portName,
          value_type: "string",
        };
        bodyNodes.push(inputNode);
      }
      bodyEdges.push({
        from: `boundary-${portName}`,
        from_port: "out",
        to: edge.to,
        to_port: edge.to_port,
      });
    } else if (fromInside && !toInside) {
      const key = `${edge.from}:${edge.from_port}`;
      let portName = outboundBinding.get(key);
      if (!portName) {
        portName = nextPort("out");
        outboundBinding.set(key, portName);
        outputPorts.push({
          name: portName,
          value_type: "string",
          required: true,
          default: null,
        });
        const outputNode = { id: `boundary-${portName}`, kind: "output", name: portName };
        bodyNodes.push(outputNode);
        bodyEdges.push({
          from: edge.from,
          from_port: edge.from_port,
          to: `boundary-${portName}`,
          to_port: "in",
        });
      }
    }
  }

  // The module body needs its own control root. The top-level selected
  // nodes are those whose control parent stays outside the selection; a
  // synthetic sequence wraps them when there is more than one. A closed
  // subtree keeps its own root node.
  const topLevel = ids.filter((id) => {
    const parent = findControlParent(document, id);
    return !parent || !selectedSet.has(parent.id);
  });
  let bodyRoot;
  if (topLevel.length === 1) {
    bodyRoot = topLevel[0];
  } else {
    bodyRoot = "mod-root";
    bodyNodes.unshift({ id: bodyRoot, kind: "sequence", children: [...topLevel] });
  }

  const moduleDefinition = {
    format: MODULE_FORMAT,
    format_version: MODULE_FORMAT_VERSION,
    id: spec.id,
    version: spec.version,
    inputs: inputPorts,
    outputs: outputPorts,
    params: [],
    capabilities: componentsUsed(selected),
    body: {
      root: bodyRoot,
      nodes: bodyNodes,
      edges: bodyEdges,
    },
  };

  // Build the new top-level graph: selection replaced by one instance.
  const instanceNode = {
    id: spec.instanceId,
    kind: MODULE_NODE_KIND,
    module: spec.id,
    version: spec.version,
    digest: "",
    bindings: {},
  };
  const remainingNodes = document.nodes.filter((node) => !selectedSet.has(node.id));
  const nodes = [...remainingNodes, instanceNode];

  // Rewrite control references from selected ids to the instance id.
  for (const node of nodes) {
    if (node.kind === "sequence" && Array.isArray(node.children)) {
      node.children = node.children.map((child) =>
        selectedSet.has(child) ? spec.instanceId : child,
      );
      node.children = [...new Set(node.children)];
    }
    if (node.kind === "branch" && Array.isArray(node.cases)) {
      for (const caseNode of node.cases) {
        if (selectedSet.has(caseNode.child)) caseNode.child = spec.instanceId;
      }
    }
    if (node.kind === "retry" && selectedSet.has(node.child)) node.child = spec.instanceId;
    if (node.kind === "handle") {
      if (selectedSet.has(node.child)) node.child = spec.instanceId;
      if (selectedSet.has(node.handler)) node.handler = spec.instanceId;
    }
    if (node.kind === "parallel" && Array.isArray(node.branches)) {
      node.branches = node.branches.map((branch) =>
        selectedSet.has(branch) ? spec.instanceId : branch,
      );
    }
  }

  // Rewrite crossing data edges at the top level.
  const edges = [];
  for (const edge of document.edges) {
    const fromInside = selectedSet.has(edge.from);
    const toInside = selectedSet.has(edge.to);
    if (fromInside && toInside) continue; // moved into the module body
    if (!fromInside && toInside) {
      const portName = inboundBinding.get(`${edge.to}:${edge.to_port}`);
      edges.push({ ...edge, to: spec.instanceId, to_port: portName });
    } else if (fromInside && !toInside) {
      const portName = outboundBinding.get(`${edge.from}:${edge.from_port}`);
      edges.push({ ...edge, from: spec.instanceId, from_port: portName });
    } else {
      edges.push(cloneDocument(edge));
    }
  }

  const modules = [...(document.modules || [])];
  if (!modules.some((module) => module.id === spec.id && module.version === spec.version)) {
    modules.push(moduleDefinition);
  }
  // Root stability: when the encapsulation consumes the current root node,
  // the placed instance becomes the root so the graph keeps a reachable
  // control root.
  const nextRoot = document.root && selectedSet.has(document.root)
    ? spec.instanceId
    : document.root;
  return {
    moduleDefinition,
    document: { ...cloneDocument(document), root: nextRoot, nodes, edges, modules },
  };
}

/// Fills the digest returned by the authoritative `module.seal` session op.
function attachSealedDigest(document, moduleId, version, digest) {
  const next = cloneDocument(document);
  for (const module of next.modules || []) {
    if (module.id === moduleId && module.version === version) module.digest = digest;
  }
  for (const node of next.nodes) {
    if (node.kind === MODULE_NODE_KIND && node.module === moduleId && node.version === version) {
      node.digest = digest;
    }
  }
  return next;
}

/// Adds another instance of an already-embedded module.
function addModuleInstance(document, moduleId, instanceId, bindings = {}) {
  const module = (document.modules || []).find(
    (candidate) => candidate.id === moduleId,
  );
  if (!module) throw new Error(`unknown module ${moduleId}`);
  if (document.nodes.some((node) => node.id === instanceId)) {
    throw new Error(`node id ${instanceId} already exists`);
  }
  const node = {
    id: instanceId,
    kind: MODULE_NODE_KIND,
    module: module.id,
    version: module.version,
    digest: module.digest || "",
    bindings: { ...bindings },
  };
  return {
    node,
    document: {
      ...cloneDocument(document),
      nodes: [...document.nodes, node],
    },
  };
}

/* ---------- module internal (body) editing ----------
 * The seal contract: a module digest covers the canonical body content, so
 * any accepted body edit invalidates the digest on the definition and on
 * every instance. The authoritative `module.seal` session op must recompute
 * it before the document validates again. These helpers never compute a
 * digest themselves.
 */

const BOUNDARY_PREFIX = "boundary-";

function findModuleVersion(document, moduleId, version) {
  const module = (document.modules || []).find(
    (candidate) => candidate.id === moduleId && candidate.version === version,
  );
  if (!module) throw new Error(`unknown module ${moduleId}@${version}`);
  return module;
}

/// Extracts a module body as a workflow-shaped document so the normal canvas
/// tools can edit it. The parent component catalog is reused because body
/// nodes reference the same registered component names.
function moduleBodyAsDocument(document, moduleId, version) {
  const module = findModuleVersion(document, moduleId, version);
  return {
    format: "agentflow.workflow.experimental",
    format_version: 1,
    name: `body:${module.id}@${module.version}`,
    root: module.body.root,
    nodes: cloneDocument(module.body.nodes || []),
    edges: cloneDocument(module.body.edges || []),
    components: cloneDocument(document.components || []),
    modules: [],
  };
}

/// Modules (and their instances) whose seal is missing or no longer matches
/// the current body content. The workbench precheck and the Rust validator
/// both treat these as not-yet-valid.
function unsealedModules(document) {
  const rows = [];
  for (const module of document.modules || []) {
    if (!module.digest) {
      rows.push({
        id: module.id,
        version: module.version,
        reason: "definition digest empty; run module.seal after the body edit",
      });
    }
  }
  for (const node of document.nodes || []) {
    if (node.kind !== MODULE_NODE_KIND) continue;
    const definition = (document.modules || []).find(
      (module) => module.id === node.module && module.version === node.version,
    );
    if (!definition) {
      rows.push({ id: node.module, version: node.version, reason: `instance ${node.id} references an unknown module` });
    } else if ((node.digest || "") !== (definition.digest || "")) {
      rows.push({
        id: node.module,
        version: node.version,
        reason: `instance ${node.id} pins a stale digest; re-seal the module`,
      });
    }
  }
  return rows;
}

/// Applies an edited body back onto a module definition. The external port
/// surface (boundary input/output nodes) is immutable here: changing it
/// would invalidate crossing edges on the parent graph and requires a fresh
/// encapsulation. Every accepted edit clears the seal on the definition and
/// on all instances. The input document is never mutated.
function editModuleBody(document, moduleId, version, bodyDocument) {
  const module = findModuleVersion(document, moduleId, version);
  const body = bodyDocument && bodyDocument.body ? bodyDocument.body : bodyDocument;
  const nodes = body && Array.isArray(body.nodes) ? body.nodes : null;
  const edges = body && Array.isArray(body.edges) ? body.edges : null;
  if (!nodes || !nodes.length) throw new Error("module body must contain at least one node");
  if (!body.root || !nodes.some((node) => node.id === body.root)) {
    throw new Error("module body root must reference one of its nodes");
  }
  if (nodes.some((node) => node.kind === MODULE_NODE_KIND)) {
    throw new Error("nested module instances inside a module body are not supported");
  }
  const ids = new Set();
  for (const node of nodes) {
    if (!node.id || ids.has(node.id)) throw new Error(`duplicate or empty body node id ${node.id || ""}`);
    ids.add(node.id);
  }
  for (const edge of edges) {
    if (!ids.has(edge.from) || !ids.has(edge.to)) {
      throw new Error(`body edge endpoint is not a body node: ${edge.from} -> ${edge.to}`);
    }
  }

  // Boundary stability: the declared ports must still map 1:1 onto boundary
  // nodes of the matching kind and name.
  const expectedInputs = new Set((module.inputs || []).map((port) => BOUNDARY_PREFIX + port.name));
  const expectedOutputs = new Set((module.outputs || []).map((port) => BOUNDARY_PREFIX + port.name));
  const actualInputs = new Set();
  const actualOutputs = new Set();
  for (const node of nodes) {
    if (!node.id.startsWith(BOUNDARY_PREFIX)) continue;
    if (node.kind === "input") actualInputs.add(node.id);
    else if (node.kind === "output") actualOutputs.add(node.id);
    else throw new Error(`boundary node ${node.id} must be an input or output node`);
  }
  const sameSet = (a, b) => a.size === b.size && [...a].every((value) => b.has(value));
  if (!sameSet(expectedInputs, actualInputs) || !sameSet(expectedOutputs, actualOutputs)) {
    throw new Error(
      "module boundary ports are immutable; keep every boundary input/output node and use re-encapsulation to change the port surface",
    );
  }

  const next = cloneDocument(document);
  const target = next.modules.find(
    (candidate) => candidate.id === moduleId && candidate.version === version,
  );
  target.body = {
    root: body.root,
    nodes: cloneDocument(nodes),
    edges: cloneDocument(edges),
  };
  target.capabilities = componentsUsed(nodes);
  // The body content changed: every seal derived from the old body is stale.
  target.digest = "";
  for (const node of next.nodes) {
    if (node.kind === MODULE_NODE_KIND && node.module === moduleId && node.version === version) {
      node.digest = "";
    }
  }
  return { document: next, module: target };
}

/* ---------- occurrence-driven run highlighting ---------- */
/// Maps flattened node ids to their terminal invocation outcome using the
/// CLI run record. Module instance prefixes are preserved, so a node id like
/// `i2__writer` highlights the matching expanded node inside the instance.
function occurrenceHighlights(runRecord) {
  const highlights = {};
  for (const invocation of runRecord.invocations || []) {
    highlights[invocation.node_id] = invocation.outcome === "succeeded" ? "succeeded" : "failed";
  }
  for (const instance of runRecord.instances || []) {
    if (instance.lifecycle === "terminal" && instance.outcome) {
      highlights[instance.occurrence] = instance.outcome;
    }
  }
  return highlights;
}

/// Maps flattened invocation nodes back to their module instance when the
/// document carries expansion provenance.
function provenanceOf(document, flattenedNodeId) {
  // Provenance is produced by the backend (module.expand); the editor only
  // stores what the session returned. This helper reads the cached map.
  const cache = document.__provenance__ || { origins: {} };
  return cache.origins[flattenedNodeId] || null;
}

function cacheProvenance(document, provenanceJson) {
  const next = cloneDocument(document);
  next.__provenance__ = provenanceJson;
  return next;
}

globalThis.AfModuleEditor = {
  MODULE_FORMAT,
  createEditHistory,
  moduleLibrary,
  buildEncapsulation,
  attachSealedDigest,
  addModuleInstance,
  moduleBodyAsDocument,
  editModuleBody,
  unsealedModules,
  occurrenceHighlights,
  provenanceOf,
  cacheProvenance,
  controlChildIds,
  findControlParent,
};
