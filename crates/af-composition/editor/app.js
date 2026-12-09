/*
 * AgentFlow static composition editor.
 *
 * Zero dependencies. It edits the agentflow.workflow.experimental v1 document
 * and never executes business logic: validation/compile/run stay in the
 * af-compose CLI. Port and control-tree rules here mirror
 * crates/af-composition/src/catalog.rs and src/model.rs so the pre-check is a
 * useful hint, but the CLI remains the authoritative validator.
 */
"use strict";

/* Hoisted readers. Assigned before any render so a later startup throw cannot
   hide the canvas from the Studio buttons. */
function currentDocument() { return JSON.parse(exportWorkflowJson()); }
window.AfCanvas = {
  currentDocument: currentDocument,
  applyWorkflow: (document) => applyWorkflow(document),
  // Read-only layout truth for observation and tests; mutation stays on the
  // pointer paths.
  nodeLayout: () => Object.fromEntries(layout),
  refreshAssets: () => renderAssets(),
  fitToView: () => fitCanvasToView(),
  setZoom: (value) => setCanvasZoom(value),
};

/* ---------- static port catalog (mirrors catalog.rs) ---------- */
const CONTROL_KINDS = ["sequence", "branch", "retry", "handle", "parallel", "loop", "bounded_while"];
const PORT_TYPES = ["string", "int64", "bool", "list"];

function portsOf(node) {
  const inPorts = [], outPorts = [];
  switch (node.kind) {
    case "input":
      outPorts.push({ name: "out", type: node.value_type || "string", required: false });
      break;
    case "agent":
    case "model":
    case "context":
    case "prompt":
      inPorts.push({ name: "in", type: "string", required: true });
      inPorts.push({ name: "context", type: "string", required: false });
      outPorts.push({ name: "out", type: "string", required: false });
      break;
    case "tool":
      inPorts.push({ name: "in", type: "string", required: true });
      inPorts.push({ name: "code", type: "int64", required: false });
      inPorts.push({ name: "flag", type: "bool", required: false });
      inPorts.push({ name: "context", type: "string", required: false });
      outPorts.push({ name: "out", type: "string", required: false });
      outPorts.push({ name: "flag", type: "bool", required: false });
      outPorts.push({ name: "code", type: "int64", required: false });
      outPorts.push({ name: "items", type: "list", required: false });
      break;
    case "loop":
      inPorts.push({ name: "source", type: "list", required: false });
      inPorts.push({ name: "local", type: "string", required: false });
      outPorts.push({ name: "item", type: "string", required: false });
      outPorts.push({ name: "local", type: "string", required: false });
      break;
    case "bounded_while": {
      const carryType = node.carry_type || "string";
      inPorts.push({ name: "local", type: carryType, required: false });
      inPorts.push({ name: "guard", type: "bool", required: false });
      inPorts.push({ name: "observation", type: "string", required: false });
      inPorts.push({ name: "count", type: "int64", required: false });
      outPorts.push({ name: "local", type: carryType, required: false });
      outPorts.push({ name: "out", type: carryType, required: false });
      break;
    }
    case "branch":
      inPorts.push({ name: "selector", type: "int64", required: false });
      break;
    case "output":
      inPorts.push({ name: "in", type: "string", required: true });
      break;
    case "module": {
      const definition = AfSkillEditor.definitionForInstance(currentDocument(), node);
      if (definition) {
        for (const port of definition.inputs || []) {
          inPorts.push({ name: port.name, type: port.value_type || "string", required: port.required !== false });
        }
        for (const port of definition.outputs || []) {
          outPorts.push({ name: port.name, type: port.value_type || "string", required: false });
        }
      }
      break;
    }
    default:
      break; // sequence / retry / handle / parallel carry no data ports
  }
  return { inPorts, outPorts };
}
const findPort = (node, dir, name) =>
  portsOf(node)[dir === "in" ? "inPorts" : "outPorts"].find((p) => p.name === name);

/* ---------- state ---------- */
const state = {
  name: "my-workflow",
  root: null,
  nodes: [],
  edges: [],
  skills: [],
  components: [
    { name: "echo-tool", version: "sim-1", role: "tool", behavior: "echo", prefix: "", support: "simulated" },
    { name: "think-agent", version: "sim-1", role: "agent", behavior: "prefix", prefix: "thought", support: "simulated" },
    { name: "window-context", version: "1.0.0", role: "tool", behavior: "join", prefix: "ctx", support: "simulated" },
    { name: "ctx-source", version: "1.0.0", role: "tool", behavior: "context_source", prefix: "source=run_input;ref=task;role=user", support: "simulated" },
    { name: "ctx-select", version: "1.0.0", role: "tool", behavior: "context_select", prefix: "order=context,in;roles=user;missing=empty", support: "simulated" },
    { name: "ctx-merge", version: "1.0.0", role: "tool", behavior: "context_merge", prefix: "order=context,in", support: "simulated" },
    { name: "ctx-window", version: "1.0.0", role: "tool", behavior: "context_window", prefix: "2", support: "simulated" },
    { name: "prompt-template", version: "1.0.0", role: "tool", behavior: "prompt_template", prefix: "@@pt version=1.0.0 params=topic:string:required\nDecide {topic}", support: "simulated" },
    { name: "memory-read", version: "1.0.0", role: "tool", behavior: "memory_read", prefix: "key=topic;scope=session:s1;identity=REQUIRED", support: "simulated" },
    { name: "memory-proposal", version: "1.0.0", role: "tool", behavior: "memory_propose", prefix: "key=topic;scope=session:s1;identity=REQUIRED;next_version=2", support: "simulated" },
    { name: "interaction-request", version: "1.0.0", role: "tool", behavior: "interaction_request", prefix: "kind=approval_request;input=decision", support: "simulated" },
    { name: "state-condition", version: "1.0.0", role: "tool", behavior: "condition", prefix: "op=eq;type=string;literal=go", support: "simulated" },
    { name: "fail-tool", version: "sim-1", role: "tool", behavior: "fail", prefix: "", support: "simulated",
      failure: "agentflow.test.semantic@1/User" },
  ],
  cancel: null,
  budgets: null,
  modules: [{
    format: "agentflow.module.experimental",
    format_version: 1,
    id: "palette-mod",
    version: "1.0.0",
    inputs: [{ name: "topic", value_type: "string", required: true, default: null }],
    outputs: [{ name: "result", value_type: "string", required: true, default: null }],
    params: [],
    capabilities: ["echo-tool"],
    body: {
      root: "echo",
      nodes: [
        { id: "in-topic", kind: "input", name: "topic", value_type: "string" },
        { id: "echo", kind: "tool", component: "echo-tool" },
        { id: "out-result", kind: "output", name: "result" },
      ],
      edges: [
        { from: "in-topic", from_port: "out", to: "echo", to_port: "in" },
        { from: "echo", from_port: "out", to: "out-result", to_port: "in" },
      ],
    },
  }],
};
const selectedIds = new Set(); // shift-click multi-selection for encapsulation
const layout = new Map(); // node id -> {x,y}; separate from workflow JSON
let selectedId = null;
let armedPort = null; // {nodeId, port}
let seq = 0;
let runHighlights = {}; // flattened node id -> succeeded|failed from run records
const collapsedModules = new Set(); // module instance ids shown compact; view-only state
/* Non-null while the canvas edits one module body instead of the parent
 * graph. Holds everything needed to restore the parent view on apply/cancel. */
let moduleEdit = null;
/* §7.13 unified execution timeline: normalized evidence entries plus the
 * current filter/search view state. Entries come only from run-records and
 * existing read-only session ops. */
let timelineEntries = [];
let timelineFilter = "all";
let timelineQuery = "";
let timelineSourceLabel = "";
/* §7.8 local version snapshots: read-only timestamped document copies. */
let workflowSnapshots = [];
let snapshotSeq = 0;

const $ = (id) => document.getElementById(id);
const nodeById = (id) => state.nodes.find((n) => n.id === id);
const assemblyPin = (c) => `experimental-sim/${c.name}@${c.version}`;
const FAILURE_PIN = {
  specification_id: "agentflow.test.semantic@1",
  type_name: "User",
  digest_hex: "4db8cdf6ac53afcb0b011496db71d941304ebe57e2a6c1529bc27af754b40e5c",
};

/* ---------- node factory ---------- */
function makeNode(kind, spec) {
  seq += 1;
  const id = `${kind}-${seq}`;
  const node = { id, kind };
  if (kind === "input") Object.assign(node, { name: spec && spec.behavior === "" && spec.component === "" ? "snapshot" : id, value_type: "string" });
  if (kind === "output") Object.assign(node, { name: id });
  if (kind === "agent" || kind === "model" || kind === "tool" || kind === "context" || kind === "prompt") {
    const wanted = spec && spec.component
      ? spec.component
      : kind === "context" ? "window-context" : kind === "tool" || kind === "prompt" ? "echo-tool" : "think-agent";
    const comp = state.components.find((c) => c.name === wanted)
      || state.components.find((c) => c.role === (kind === "model" || kind === "agent" ? "agent" : "tool"));
    node.component = comp ? comp.name : "";
  }
  if (kind === "module") {
    const definition = state.modules.find((module) => module.id === "palette-mod") || state.modules[0];
    if (definition) {
      node.module = definition.id;
      node.version = definition.version;
      node.digest = definition.digest || "";
      node.bindings = {};
    }
  }
  if (kind === "sequence") node.children = [];
  if (kind === "branch") node.selector = 0, node.cases = [
    { ordinal: 1, child: "" }, { ordinal: 2, child: "" },
  ];
  if (kind === "retry") node.child = "";
  if (kind === "handle") node.child = "", node.handler = "", node.failure = { ...FAILURE_PIN };
  if (kind === "parallel") node.branches = [];
  if (kind === "loop") node.items = [], node.body = "";
  if (kind === "bounded_while") {
    node.body = "";
    node.max_iterations = 4;
    node.initial_carry = "go";
    node.continue_token = "go";
  }
  layout.set(id, { x: 60 + (seq % 6) * 220, y: 60 + Math.floor(seq / 6) * 160 });
  if (!state.root && !["input", "output"].includes(kind)) state.root = id;
  return node;
}

/* ---------- control tree helpers (mirror model.rs) ---------- */
function controlChildren(node) {
  switch (node.kind) {
    case "sequence": return node.children || [];
    case "branch": return (node.cases || []).map((c) => c.child).filter(Boolean);
    case "retry": case "loop": case "bounded_while": return node.body ? [node.body] : [];
    case "handle": return [node.child, node.handler].filter(Boolean);
    case "parallel": return node.branches || [];
    default: return [];
  }
}
/* Rewrites every edge and control reference after a node id rename. */
function renameReferences(oldId, newId) {
  for (const e of state.edges) {
    if (e.from === oldId) e.from = newId;
    if (e.to === oldId) e.to = newId;
  }
  const remap = (value) => (value === oldId ? newId : value);
  for (const n of state.nodes) {
    if (n.kind === "sequence" || n.kind === "parallel")
      n[kids(n)] = (n[kids(n)] || []).map(remap);
    if (n.kind === "branch") (n.cases || []).forEach((c) => { c.child = remap(c.child); });
    if (n.kind === "retry") n.child = remap(n.child);
    if (n.kind === "loop" || n.kind === "bounded_while") n.body = remap(n.body);
    if (n.kind === "handle") { n.child = remap(n.child); n.handler = remap(n.handler); }
  }
}
function detachControl(id) {
  for (const n of state.nodes) {
    if (n.kind === "sequence" || n.kind === "parallel")
      n[kids(n)] = (n[kids(n)] || []).filter((c) => c !== id);
    if (n.kind === "branch") (n.cases || []).forEach((c) => { if (c.child === id) c.child = ""; });
    if (n.kind === "retry" || n.kind === "loop" || n.kind === "bounded_while") {
      if (n.child === id || n.body === id) n[n.kind === "retry" ? "child" : "body"] = "";
    }
    if (n.kind === "handle") { if (n.child === id) n.child = ""; if (n.handler === id) n.handler = ""; }
  }
}
const kids = (n) => (n.kind === "sequence" ? "children" : "branches");

function underControl(rootId, targetId) {
  if (rootId === targetId) return true;
  const root = nodeById(rootId);
  if (!root) return false;
  // controlChildren returns the node's live children array; the walk below
  // pops and pushes the stack in place, so it must start from a copy or the
  // first loop/loop-local edge check rewrites the real control children.
  const stack = [...controlChildren(root)];
  const seen = new Set();
  while (stack.length) {
    const id = stack.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    if (id === targetId) return true;
    const n = nodeById(id);
    if (n) stack.push(...controlChildren(n));
  }
  return false;
}

/* ---------- connection validation (mirrors model.rs edge checks) ---------- */
function checkEdge(edge) {
  const from = nodeById(edge.from), to = nodeById(edge.to);
  if (!from || !to) return { ok: false, code: "bad_edge", msg: "edge endpoint is not a node" };
  const out = findPort(from, "out", edge.from_port);
  const inn = findPort(to, "in", edge.to_port);
  if (!out || !inn) {
    if (CONTROL_KINDS.includes(from.kind) && edge.from_port)
      return from.kind === "parallel"
        ? { ok: false, code: "value_join_blocked", msg: "parallel value join is blocked; control join only" }
        : { ok: false, code: "control_has_no_data_port", msg: `${from.kind} has no data ports` };
    if (CONTROL_KINDS.includes(to.kind))
      return { ok: false, code: "control_has_no_data_port", msg: `${to.kind} has no data ports` };
    return { ok: false, code: "bad_port", msg: "port does not exist on the catalog kind" };
  }
  if (out.type !== inn.type)
    return { ok: false, code: "port_type_mismatch", msg: `${edge.from}.${edge.from_port} ${out.type} -> ${edge.to}.${edge.to_port} ${inn.type}` };
  if (state.edges.some((e) => e !== edge && e.to === edge.to && e.to_port === edge.to_port))
    return { ok: false, code: "duplicate_input", msg: `port ${edge.to}.${edge.to_port} already has a producer` };
  if (from.kind === "loop" && ["item", "local"].includes(edge.from_port) &&
      !underControl(from.body, edge.to))
    return {
      ok: false,
      code: edge.from_port === "item" ? "loop_item_escape" : "loop_local_escape",
      msg: "loop item/local must stay inside the body subtree",
    };
  return { ok: true, code: null, msg: "ok" };
}

/* ---------- pre-check (editor-side hint; CLI is authoritative) ---------- */
function precheck() {
  const errors = [];
  if (!/^[A-Za-z0-9-]+$/.test(state.name))
    errors.push({ code: "invalid_name", msg: "workflow name must be an ascii token" });
  const ids = new Set();
  for (const n of state.nodes) {
    if (!n.id || ids.has(n.id)) errors.push({ code: "duplicate_node", msg: `node ${n.id} id missing or duplicated` });
    ids.add(n.id);
  }
  const root = nodeById(state.root);
  if (!root) errors.push({ code: "missing_root", msg: "root is not a node" });
  else if (["input", "output"].includes(root.kind))
    errors.push({ code: "input_root", msg: "input/output cannot be the control root" });

  // control tree: children exist, single parent, reachable, no cycle
  const parents = new Map();
  for (const n of state.nodes) {
    for (const child of controlChildren(n)) {
      if (!ids.has(child)) errors.push({ code: "missing_child", msg: `node ${n.id} references missing child ${child}` });
      else if (parents.has(child)) errors.push({ code: "multiple_parents", msg: `node ${child} has multiple control parents` });
      else parents.set(child, n.id);
    }
    if (n.kind === "branch") {
      const ordinals = new Set();
      for (const c of n.cases || []) {
        if (!c.ordinal || ordinals.has(c.ordinal)) errors.push({ code: "bad_branch", msg: `branch ${n.id} case ordinal invalid` });
        ordinals.add(c.ordinal);
      }
      if ((n.cases || []).length < 2) errors.push({ code: "bad_branch", msg: `branch ${n.id} needs >=2 cases` });
    }
    if (n.kind === "parallel" && (n.branches || []).length < 2)
      errors.push({ code: "bad_parallel", msg: `parallel ${n.id} needs >=2 branches` });
    if (n.kind === "handle" && (!n.child || !n.handler || n.child === n.handler))
      errors.push({ code: "bad_handle", msg: `handle ${n.id} needs distinct child and handler` });
    if (n.kind === "handle" && (!/^[0-9a-f]{64}$/.test(n.failure?.digest_hex || "")))
      errors.push({ code: "bad_failure_pin", msg: `handle ${n.id} failure digest must be 64 lowercase hex` });
    if (n.kind === "loop" && !(n.items || []).length &&
        !state.edges.some((e) => e.to === n.id && e.to_port === "source"))
      errors.push({ code: "empty_loop", msg: `loop ${n.id} needs constant items or a source edge` });
    if ((n.kind === "retry" || n.kind === "loop" || n.kind === "bounded_while") && !(n.child || n.body))
      errors.push({ code: "missing_child", msg: `node ${n.id} has an empty child` });
    if (n.kind === "bounded_while" && !(Number(n.max_iterations) > 0))
      errors.push({ code: "while_bound_rejected", msg: `bounded while ${n.id} needs max_iterations > 0` });
  }
  for (const n of state.nodes)
    if (n.id !== state.root && !["input", "output"].includes(n.kind) && !parents.has(n.id))
      errors.push({ code: "unreachable", msg: `node ${n.id} is not reachable from the root` });

  // edges
  for (const e of state.edges) {
    const r = checkEdge(e);
    if (!r.ok) errors.push({ code: r.code, msg: r.msg });
  }
  // required leaf inputs
  const consumers = new Map(state.edges.map((e) => [`${e.to}:${e.to_port}`, true]));
  for (const n of state.nodes) {
    if (n.kind !== "agent" && n.kind !== "tool") continue;
    for (const p of portsOf(n).inPorts)
      if (p.required && !consumers.has(`${n.id}:${p.name}`))
        errors.push({ code: "missing_input", msg: `node ${n.id} missing required port ${p.name}` });
    if (!n.component || !state.components.some((c) => c.name === n.component))
      errors.push({ code: "component_unregistered", msg: `node ${n.id} component ${n.component || "(none)"} is not registered` });
  }
  // Module seals: an edited body invalidates the digest until the
  // authoritative module.seal op re-seals definition and every instance.
  for (const row of AfModuleEditor.unsealedModules(currentDocument())) {
    errors.push({ code: "module_unsealed", msg: `${row.id}@${row.version}: ${row.reason}` });
  }
  for (const row of AfSkillEditor.unsealedSkills(currentDocument())) {
    errors.push({ code: "skill_unsealed", msg: `${row.id}@${row.version}: ${row.reason}` });
  }
  // Document-level budget envelope: mirror the Rust budget_rejected rule.
  if (typeof NodeSettings !== "undefined") {
    for (const msg of NodeSettings.validateBudgets(state.budgets)) {
      errors.push({ code: "budget_rejected", msg });
    }
  }
  return errors;
}

/* ---------- JSON export / import ---------- */
/* Undo/redo history: each entry is a full snapshot of the workflow document,
 * the canvas layout map and the node-id sequence, so an undo restores both
 * graph semantics and geometry. The stack is view state only — it never
 * executes business logic and never leaves the browser tab. */
const HISTORY_LIMIT = 60;
const editorHistory = {
  undoStack: [],
  redoStack: [],
  snapshot() {
    return {
      doc: currentDocument(),
      layout: [...layout.entries()].map(([id, pos]) => [id, { ...pos }]),
      seq,
    };
  },
  commitSnapshot(snapshot) {
    this.undoStack.push(snapshot);
    if (this.undoStack.length > HISTORY_LIMIT) this.undoStack.shift();
    this.redoStack.length = 0;
    refreshHistoryButtons();
  },
  /* Records the current state as the restore point for the next mutation. */
  push() { this.commitSnapshot(this.snapshot()); },
  undo() {
    if (!this.undoStack.length) return false;
    this.redoStack.push(this.snapshot());
    restoreSnapshot(this.undoStack.pop());
    refreshHistoryButtons();
    return true;
  },
  redo() {
    if (!this.redoStack.length) return false;
    this.undoStack.push(this.snapshot());
    restoreSnapshot(this.redoStack.pop());
    refreshHistoryButtons();
    return true;
  },
  canUndo() { return this.undoStack.length > 0; },
  canRedo() { return this.redoStack.length > 0; },
  reset() {
    this.undoStack.length = 0;
    this.redoStack.length = 0;
    refreshHistoryButtons();
  },
  /* Deep stack snapshot used when swapping the canvas between the parent
   * graph and a module body sub-document. */
  exportStacks() {
    return JSON.parse(JSON.stringify({ undoStack: this.undoStack, redoStack: this.redoStack }));
  },
  loadStacks(stacks) {
    this.undoStack = JSON.parse(JSON.stringify(stacks.undoStack || []));
    this.redoStack = JSON.parse(JSON.stringify(stacks.redoStack || []));
    refreshHistoryButtons();
  },
};

function refreshHistoryButtons() {
  const undoBtn = $("undo"), redoBtn = $("redo");
  if (undoBtn) undoBtn.disabled = !editorHistory.canUndo();
  if (redoBtn) redoBtn.disabled = !editorHistory.canRedo();
}

/* Rebinds state from a workflow object; layout keeps existing entries and
 * only backfills positions for nodes without one. */
function applyWorkflow(w) {
  state.name = w.name; state.root = w.root; state.cancel = w.cancel || null;
  state.budgets = w.budgets || null;
  state.nodes = (w.nodes || []).map((n) => ({ ...n }));
  for (const row of (w.invocation_policies || [])) {
    const node = state.nodes.find((candidate) => candidate.id === row.node_id);
    if (node) {
      const policy = { ...row };
      delete policy.node_id;
      delete policy.policy_digest;
      node.policy = policy;
    }
  }
  state.edges = (w.edges || []).map((e) => ({ ...e }));
  state.components = (w.components || []).map((c) => ({ ...c }));
  state.modules = (w.modules || []).map((m) => ({ ...m }));
  state.skills = (w.skills || []).map((s) => JSON.parse(JSON.stringify(s)));
  seq = state.nodes.length;
  state.nodes.forEach((n, i) => {
    if (!layout.has(n.id)) layout.set(n.id, { x: 60 + (i % 5) * 230, y: 60 + Math.floor(i / 5) * 170 });
  });
  selectedId = null; armedPort = null; selectedIds.clear();
  collapsedModules.clear();
  $("workflow-name").value = state.name;
  renderAll();
}

function restoreSnapshot(snapshot) {
  applyWorkflow(snapshot.doc);
  seq = snapshot.seq;
  layout.clear();
  for (const [id, pos] of snapshot.layout) layout.set(id, { ...pos });
  renderNodes();
  renderEdges();
}

function componentJson(c) {
  const o = {
    name: c.name, version: c.version, role: c.role, behavior: c.behavior,
    prefix: c.prefix || "", assembly_pin: assemblyPin(c), support: c.support || "simulated",
  };
  if (c.failure) o.failure = c.failure;
  if (Array.isArray(c.tool_catalog) && c.tool_catalog.length) o.tool_catalog = c.tool_catalog;
  return o;
}
function nodeJson(n) {
  const o = { id: n.id, kind: n.kind };
  switch (n.kind) {
    case "input":
      Object.assign(o, { name: n.name, value_type: n.value_type });
      if (n.default) o.default = n.default;
      break;
    case "agent": case "model": case "tool": case "context": case "prompt":
      o.component = n.component;
      if (n.profile) {
        o.profile = n.profile;
        o.profile_version = n.profile_version || "1.0.0";
      }
      // Per-node implementation identity: the registered adapter that
      // executes this node. Authoritative for create-agent bindings; absent
      // means the node keeps its harness-simulator behavior.
      if (n.implementation) o.implementation = n.implementation;
      if (n.policy && Object.keys(n.policy).length) {
        o.policy = { ...n.policy };
        if (n.implementation) o.policy.adapter_id = n.implementation;
        if (n.profile) {
          o.policy.profile_id = n.profile;
          o.policy.profile_version = n.profile_version || "1.0.0";
        }
      }
      break;
    case "sequence": o.children = n.children || []; break;
    case "branch": o.selector = n.selector, o.cases = n.cases || []; break;
    case "retry": o.child = n.child; break;
    case "handle": o.child = n.child, o.handler = n.handler, o.failure = n.failure; break;
    case "parallel": o.branches = n.branches || []; break;
    case "loop": o.items = n.items || [], o.body = n.body; break;
    case "bounded_while":
      o.body = n.body || "";
      o.max_iterations = Number(n.max_iterations) || 0;
      o.initial_carry = n.initial_carry || "";
      o.continue_token = n.continue_token || "";
      if (n.stop_token) o.stop_token = n.stop_token;
      if (n.carry_type) o.carry_type = n.carry_type;
      if (n.guard) o.guard = n.guard;
      break;
    case "output": o.name = n.name; break;
    case "module":
      Object.assign(o, {
        module: n.module, version: n.version, digest: n.digest || "", bindings: n.bindings || {},
      });
      if (n.skill_digest) o.skill_digest = n.skill_digest;
      break;
  }
  return o;
}
/* The parser reads top-level fields; emit a plain object, not a wrapped one. */
function exportWorkflowJson() {
  const doc = {
    format: "agentflow.workflow.experimental",
    format_version: 1,
    name: state.name,
    root: state.root,
    nodes: state.nodes.map(nodeJson),
    edges: state.edges.map((e) => ({ from: e.from, from_port: e.from_port, to: e.to, to_port: e.to_port })),
    components: state.components.map(componentJson),
  };
  if (state.cancel) doc.cancel = "before_start";
  if (state.budgets) doc.budgets = state.budgets;
  if (Array.isArray(state.modules) && state.modules.length) doc.modules = state.modules;
  if (Array.isArray(state.skills) && state.skills.length) doc.skills = state.skills;
  return JSON.stringify(doc, null, 2);
}

function importWorkflowJson(text) {
  const w = JSON.parse(text);
  if (w.format !== "agentflow.workflow.experimental") throw new Error("format is not agentflow.workflow.experimental");
  if (w.format_version !== 1) throw new Error("format_version must be 1");
  applyWorkflow(w);
  // A freshly opened document is a new history baseline, not an undoable edit.
  editorHistory.reset();
}

/* ---------- rendering ---------- */
let suppressControlMutation = false;
function renderAll() {
  suppressControlMutation = true;
  try {
    renderAssets(); renderNodes(); renderEdges(); renderInspector(); renderCounts(); renderCli();
  } finally {
    suppressControlMutation = false;
  }
}
function commitDataEdge(edge) {
  editorHistory.push();
  state.edges.push(edge);
  armedPort = null;
  renderNodes();
  renderEdges();
  renderCounts();
  renderCli();
}
let viewZoom = 1;
function applyViewTransform() {
  const transform = `scale(${viewZoom})`;
  $("nodes").style.transformOrigin = "0 0";
  $("edges").style.transformOrigin = "0 0";
  $("nodes").style.transform = transform;
  $("edges").style.transform = transform;
  $("canvas").dataset.zoom = String(viewZoom);
}
function setCanvasZoom(value) {
  viewZoom = Math.min(2, Math.max(0.35, Number(value) || 1));
  applyViewTransform();
  renderCounts();
}
function fitCanvasToView() {
  const canvas = $("canvas");
  if (!state.nodes.length) {
    setCanvasZoom(1);
    canvas.scrollLeft = 0;
    canvas.scrollTop = 0;
    return;
  }
  const rows = state.nodes.map((node) => {
    const el = document.querySelector(`.node[data-id="${CSS.escape(node.id)}"]`);
    const point = layout.get(node.id) || { x: 0, y: 0 };
    return {
      left: point.x,
      top: point.y,
      right: point.x + (el ? el.offsetWidth : 180),
      bottom: point.y + (el ? el.offsetHeight : 100),
    };
  });
  const left = Math.min(...rows.map((row) => row.left));
  const top = Math.min(...rows.map((row) => row.top));
  const right = Math.max(...rows.map((row) => row.right));
  const bottom = Math.max(...rows.map((row) => row.bottom));
  const width = Math.max(180, right - left);
  const height = Math.max(100, bottom - top);
  const widthRatio = Math.max(0.2, (canvas.clientWidth - 80) / width);
  const heightRatio = Math.max(0.2, (canvas.clientHeight - 80) / height);
  setCanvasZoom(Math.min(1.1, Math.max(0.75, widthRatio, heightRatio)));
  canvas.scrollLeft = Math.max(0, left * viewZoom - (canvas.clientWidth - width * viewZoom) / 2);
  canvas.scrollTop = Math.max(0, top * viewZoom - (canvas.clientHeight - height * viewZoom) / 2);
}
function panCanvasBy(dx, dy) {
  const canvas = $("canvas");
  canvas.scrollLeft += dx;
  canvas.scrollTop += dy;
}

function renderCounts() {
  $("canvas-counts").textContent = `${state.nodes.length} nodes · ${state.edges.length} edges · root=${state.root || "none"} · ${Math.round(viewZoom * 100)}%`;
}
/* ---------- unified asset library (goal §7.1) ----------
 * One panel over the four asset classes (component/harness/module/agent)
 * with category filtering and free-text search. Every action reuses an
 * existing path: node creation, addModuleInstance, harness.instantiate or
 * module.seal — no new runtime contract. */
let assetFilter = "all";
let assetQuery = "";

function escapeAttr(value) {
  return String(value).replaceAll("&", "&amp;").replaceAll('"', "&quot;").replaceAll("<", "&lt;");
}

function renderAssets() {
  const panel = $("asset-library");
  if (!panel || typeof AssetLibrary === "undefined") return;
  const rows = [
    ...AssetLibrary.collectAssets(currentDocument()),
    ...AssetLibrary.collectProjectAssets(window.__studioProjectManifest, window.__studioProjectDocumentTypes),
  ];
  const visible = AssetLibrary.filterAssets(rows, assetFilter, assetQuery);
  document.querySelectorAll(".asset-filter").forEach((button) => {
    button.classList.toggle("active", button.dataset.assetFilter === assetFilter);
  });
  const search = $("asset-search");
  if (search && search.value !== assetQuery) search.value = assetQuery;
  if (!visible.length) {
    panel.innerHTML = `<p class="muted">没有匹配的资产（过滤=${assetFilter}${assetQuery ? ` · 检索=${escapeAttr(assetQuery)}` : ""}）。</p>`;
    return;
  }
  panel.innerHTML = visible.map((row) => {
    const badges = (row.badges || [])
      .map((badge) => `<small class="asset-badge asset-badge-${escapeAttr(badge)}">${escapeAttr(badge)}</small>`)
      .join("");
    let actions = "";
    if (row.action === "add-node") {
      actions = `<button class="ghost asset-add-node" data-kind="${escapeAttr(row.meta.kind)}"
        data-component="${escapeAttr(row.meta.component)}">+ 节点</button>`;
    } else if (row.action === "instantiate-harness") {
      actions = `<button class="ghost asset-harness" data-template="${escapeAttr(row.meta.template)}">实例化</button>`;
    } else if (row.action === "module-actions") {
      actions = `<span class="module-row-actions">
        <button class="ghost asset-add-instance" data-module="${escapeAttr(row.meta.module)}"
          data-version="${escapeAttr(row.meta.version)}">+ 实例</button>
        <button class="ghost asset-reseal" data-module="${escapeAttr(row.meta.module)}"
          data-version="${escapeAttr(row.meta.version)}" ${row.meta.sealed ? "disabled" : ""}>重新密封</button>
      </span>`;
    } else if (row.action === "skill-actions") {
      actions = `<span class="module-row-actions">
        <button class="ghost asset-add-skill-instance" data-skill="${escapeAttr(row.meta.skill)}"
          data-version="${escapeAttr(row.meta.version)}">+ Skill 引用</button>
        <button class="ghost asset-drag-skill" data-skill="${escapeAttr(row.meta.skill)}"
          data-version="${escapeAttr(row.meta.version)}" title="拖到画布放入该版本">⇩ 拖入</button>
      </span>`;
    }
    return `<div class="component-row asset-row asset-type-${escapeAttr(row.type)}" data-asset-id="${escapeAttr(row.id)}">
      <span><span class="asset-type-label">${escapeAttr(AssetLibrary.ASSET_TYPE_LABELS[row.type] || row.type)}</span>
        ${escapeAttr(row.title)} <small>${escapeAttr(row.subtitle)}</small><br>${badges}</span>
      ${actions}
    </div>`;
  }).join("");
  panel.querySelectorAll(".asset-drag-skill").forEach(wireSkillAssetDrag);
}

function allocateSkillInstanceId(skillId) {
  let instanceSeq = seq + 1;
  let instanceId = `${skillId}-inst-${instanceSeq}`;
  while (state.nodes.some((node) => node.id === instanceId)) {
    instanceSeq += 1;
    instanceId = `${skillId}-inst-${instanceSeq}`;
  }
  seq = instanceSeq;
  return instanceId;
}

/* Adds a canvas node already bound to the chosen component, through the
 * same factory and history path as palette creation. */
function addNodeFromAsset(kind, componentName) {
  const component = state.components.find((c) => c.name === componentName);
  if (!component || (kind !== "agent" && kind !== "tool")) {
    logDiagnostics([{ code: "asset_error", msg: `unknown component ${componentName}` }], true);
    return;
  }
  editorHistory.push();
  const node = makeNode(kind);
  node.component = componentName;
  state.nodes.push(node);
  selectedId = node.id;
  renderAll();
}

/* Re-seals one edited module through the authoritative bridge op, then
 * reattaches the digest to the definition and every instance. The browser
 * never computes a digest itself. */
async function resealModule(moduleId, version) {
  const definition = (state.modules || []).find((m) => m.id === moduleId && m.version === version);
  if (!definition) {
    logDiagnostics([{ code: "module_error", msg: `unknown module ${moduleId}@${version}` }], true);
    return;
  }
  try {
    const payload = JSON.parse(JSON.stringify(definition));
    delete payload.digest; // the op recomputes it from canonical body content
    const studio = window.StudioWorkspace;
    const sealed = studio && typeof studio.session === "function"
      ? await studio.session("module.seal", { module: payload }, true)
      : await runtimeCall("module.seal", { module: payload });
    if (!sealed.digest || !/^[0-9a-f]{64}$/.test(sealed.digest)) {
      throw new Error("bridge returned an invalid module digest");
    }
    const reattached = AfModuleEditor.attachSealedDigest(currentDocument(), moduleId, version, sealed.digest);
    commitDocument(reattached);
    logDiagnostics(precheck(), false);
  } catch (err) {
    logDiagnostics([{ code: "module_seal_failed", msg: `${err.message} — connect the bridge to re-seal modules` }], true);
  }
}

/* Applies a bridge-produced document as one undoable edit. */
function commitDocument(document) {
  editorHistory.push();
  applyWorkflow(document);
  refreshHistoryButtons();
}

/* ---------- module body sub-canvas editing (goal §7.6) ----------
 * The body opens in the same canvas with the parent graph stashed. Applying
 * runs the pure editModuleBody contract (boundary ports immutable, seal
 * invalidated); the authoritative module.seal op must re-seal before the
 * document validates again. */
function enterModuleBodyEdit(node) {
  if (moduleEdit) return;
  let bodyDoc;
  try {
    bodyDoc = AfModuleEditor.moduleBodyAsDocument(currentDocument(), node.module, node.version);
  } catch (err) {
    logDiagnostics([{ code: "module_body_rejected", msg: err.message }], true);
    return;
  }
  moduleEdit = {
    moduleId: node.module,
    version: node.version,
    returnDoc: currentDocument(),
    returnLayout: [...layout.entries()].map(([id, pos]) => [id, { ...pos }]),
    returnHistory: editorHistory.exportStacks(),
    returnSeq: seq,
  };
  layout.clear();
  applyWorkflow(bodyDoc);
  editorHistory.reset();
  updateModuleEditBar();
  logDiagnostics(
    [{ code: "module_body_editing", msg: `正在编辑模块内部 ${node.module}@${node.version}；边界端口节点不可删除，应用后密封摘要失效，需重新 module.seal` }],
    true,
  );
}

function applyModuleBodyEdit() {
  const ctx = moduleEdit;
  if (!ctx) return;
  let updated;
  try {
    updated = AfModuleEditor.editModuleBody(ctx.returnDoc, ctx.moduleId, ctx.version, currentDocument()).document;
  } catch (err) {
    logDiagnostics([{ code: "module_body_rejected", msg: err.message }], true);
    return;
  }
  const preEditSnapshot = { doc: ctx.returnDoc, layout: ctx.returnLayout, seq: ctx.returnSeq };
  layout.clear();
  for (const [id, pos] of ctx.returnLayout) layout.set(id, { ...pos });
  editorHistory.loadStacks(ctx.returnHistory);
  editorHistory.commitSnapshot(preEditSnapshot);
  applyWorkflow(updated);
  seq = ctx.returnSeq;
  moduleEdit = null;
  updateModuleEditBar();
  logDiagnostics(precheck(), false);
}

function cancelModuleBodyEdit() {
  const ctx = moduleEdit;
  if (!ctx) return;
  layout.clear();
  for (const [id, pos] of ctx.returnLayout) layout.set(id, { ...pos });
  editorHistory.loadStacks(ctx.returnHistory);
  applyWorkflow(ctx.returnDoc);
  seq = ctx.returnSeq;
  moduleEdit = null;
  updateModuleEditBar();
  logDiagnostics([], false);
}

function updateModuleEditBar() {
  const bar = $("module-edit-bar");
  if (!bar) return;
  bar.hidden = !moduleEdit;
  if (moduleEdit) {
    $("module-edit-crumb").textContent =
      `模块内部编辑：${moduleEdit.moduleId}@${moduleEdit.version} · 应用后密封失效，须重新密封`;
  }
}

$("module-edit-apply")?.addEventListener("click", applyModuleBodyEdit);
$("module-edit-cancel")?.addEventListener("click", cancelModuleBodyEdit);

function renderNodes() {
  const layer = $("nodes");
  layer.innerHTML = "";
  for (const n of state.nodes) {
    const pos = layout.get(n.id) || { x: 40, y: 40 };
    const el = document.createElement("div");
    el.className = `node ${CONTROL_KINDS.includes(n.kind) ? "control" : ""} ${n.kind === "module" ? "module-node" : ""} ${n.id === selectedId || selectedIds.has(n.id) ? "selected" : ""} ${n.id === locatedErrorId ? "error-located" : ""} ${runHighlights[n.id] || ""}`;
    el.style.left = `${pos.x}px`; el.style.top = `${pos.y}px`;
    el.dataset.id = n.id;
    const { inPorts, outPorts } = portsOf(n);
    const portsHtml = [
      ...inPorts.map((p) => `<div class="port in required-${p.required}" data-dir="in" data-port="${p.name}" data-type="${p.type}">
        <span class="dot"></span><span class="port-name">${p.name}：${p.type}${p.required ? " *" : ""}</span></div>`),
      ...outPorts.map((p) => `<div class="port out" data-dir="out" data-port="${p.name}" data-type="${p.type}">
        <span class="port-name">${p.name}：${p.type}</span><span class="dot"></span></div>`),
    ].join("");
    const isModule = n.kind === "module";
    const toggle = isModule
      ? `<button class="module-toggle" title="折叠/展开模块内部">${collapsedModules.has(n.id) ? "+" : "−"}</button>`
      : "";
    const editButton = isModule
      ? `<button class="module-edit" title="展开后编辑内部；应用会使密封失效并强制重新 module.seal">✎ 内部编辑</button>`
      : "";
    let moduleBody = "";
    if (isModule && !collapsedModules.has(n.id)) {
      const definition = AfSkillEditor.definitionForInstance(currentDocument(), n);
      const skill = AfSkillEditor.skillForInstance(currentDocument(), n);
      const sealLabel = skill
        ? (skill.digest
          ? `sealed skill ${skill.id}@${skill.version} · 编辑内部须重新 skill.seal`
          : "unsealed skill · validate 拒绝未密封 Skill，需 skill.seal")
        : "";
      const bodyNodes = definition?.body?.nodes || [];
      const bodyEdges = definition?.body?.edges || [];
      const seal = n.digest
        ? "sealed · 编辑内部应用后摘要失效，须重新 module.seal"
        : "unsealed · validate 拒绝未密封模块，需重新密封";
      moduleBody = `<div class="module-body">
        ${skill ? `<div class="muted">${sealLabel}</div>` : ""}
        <div class="muted">${seal}</div>
        ${bodyNodes.map((bn) => `<div class="module-body-row"><code>${bn.id}</code><small>${bn.kind}</small></div>`).join("")}
        <div class="muted">${bodyNodes.length} body nodes · ${bodyEdges.length} edges</div>
      </div>`;
    }
    el.innerHTML = `<div class="node-head"><div><div>${n.id}</div><div class="node-kind">${n.kind}</div></div>
      <span class="node-head-actions">${toggle}<button class="node-delete" title="delete">✕</button></span></div>
      ${editButton ? `<div class="module-edit-row">${editButton}</div>` : ""}
      ${moduleBody}<div class="ports">${portsHtml || "<small class='muted'>control structure</small>"}</div>`;
    layer.appendChild(el);
    wireNodeEl(el, n);
  }
}

function wireNodeEl(el, n) {
  el.querySelector(".node-head").addEventListener("pointerdown", startDrag(n.id));
  el.querySelector(".node-delete").addEventListener("click", () => deleteNode(n.id));
  el.querySelector(".module-toggle")?.addEventListener("click", (ev) => {
    ev.stopPropagation();
    if (collapsedModules.has(n.id)) collapsedModules.delete(n.id);
    else collapsedModules.add(n.id);
    renderNodes();
    renderEdges();
  });
  el.querySelector(".module-edit")?.addEventListener("click", (ev) => {
    ev.stopPropagation();
    enterModuleBodyEdit(n);
  });
  el.addEventListener("click", (ev) => {
    if (ev.target.closest(".port")) return;
    selectedId = n.id;
    if (ev.shiftKey) {
      if (selectedIds.has(n.id)) selectedIds.delete(n.id);
      else selectedIds.add(n.id);
    } else {
      selectedIds.clear();
      selectedIds.add(n.id);
    }
    renderAll();
  });
  el.querySelectorAll(".port").forEach((portEl) => {
    portEl.addEventListener("click", () => onPortClick(n, portEl));
    portEl.addEventListener("pointerdown", (ev) => {
      // A new press is a fresh gesture: stale click suppression from a
      // previous connect (whose trailing click may never have fired because
      // renderAll replaced the element) must not swallow it.
      suppressNextPortClick = false;
      startPortDrag(n, portEl, ev);
    });
  });
}

function startDrag(id) {
  return (ev) => {
    // No preventDefault here: suppressing pointerdown suppresses the
    // compatibility click event, which the node selection handler relies on.
    // Text selection is already disabled in CSS for the node head.
    // Keep the viewport pointer origin and the canvas-content position in
    // distinct fields: merging them under the same x/y keys made the move
    // delta collapse to an absolute pointer coordinate.
    const origin = { clientX: ev.clientX, clientY: ev.clientY };
    const initial = layout.get(id) || { x: 0, y: 0 };
    const before = editorHistory.snapshot();
    let moved = false;
    const move = (e) => {
      moved = true;
      layout.set(id, {
        x: initial.x + (e.clientX - origin.clientX) / viewZoom,
        y: initial.y + (e.clientY - origin.clientY) / viewZoom,
      });
    };
    const up = () => {
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", up);
      // Re-render only after a real move: rebuilding the node on a plain
      // pointerup would detach it before the compatibility click fires and
      // silently break node selection.
      if (moved) { editorHistory.commitSnapshot(before); renderNodes(); renderEdges(); }
    };
    document.addEventListener("pointermove", move);
    document.addEventListener("pointerup", up);
  };
}

function onPortClick(n, portEl) {
  if (suppressNextPortClick) { suppressNextPortClick = false; return; }
  const dir = portEl.dataset.dir, port = portEl.dataset.port;
  if (dir === "out") {
    armedPort = { nodeId: n.id, port };
    renderNodes();
    document.querySelectorAll(".port.out").forEach((p) =>
      p.classList.toggle("armed", p.dataset.port === port && p.closest(".node").dataset.id === n.id));
    return;
  }
  if (!armedPort) { flash(portEl); logDiagnostics([{ code: "no_source", msg: "先点击一个输出端口，再点击输入端口连接" }], true); return; }
  const edge = { from: armedPort.nodeId, from_port: armedPort.port, to: n.id, to_port: port };
  const result = checkEdge(edge);
  if (!result.ok) { flash(portEl); logDiagnostics([result], true); return; }
  commitDataEdge(edge);
}
function flash(el2) { el2.classList.add("illegal"); setTimeout(() => el2.classList.remove("illegal"), 700); }

/* ---------- real pointer interactions (drag-create / drag-connect) ----------
 * Both gestures use the same pointer events a human browser generates, so a
 * CDP mouse sequence drives them exactly like a user. No test-only API mutates
 * the graph: every mutation still goes through makeNode/checkEdge.
 */
const DRAG_THRESHOLD = 6; // px before a press becomes a drag
let suppressNextChipClick = false;
let dragGhost = null;

function removeGhost() {
  dragGhost?.remove();
  dragGhost = null;
}

/* Drag a palette chip onto the canvas to create a node at the drop point. */
function wirePaletteDrag(chip) {
  chip.addEventListener("pointerdown", (ev) => {
    if (ev.button !== 0) return;
    // A fresh press always starts in click mode; a real drag flips this.
    suppressNextChipClick = false;
    const origin = { x: ev.clientX, y: ev.clientY, kind: chip.dataset.kind, spec: chip.dataset };
    const move = (e) => {
      if (!dragGhost && Math.hypot(e.clientX - origin.x, e.clientY - origin.y) > DRAG_THRESHOLD) {
        dragGhost = document.createElement("div");
        dragGhost.className = "drag-ghost";
        dragGhost.textContent = origin.kind;
        document.body.appendChild(dragGhost);
        suppressNextChipClick = true;
      }
      if (dragGhost) {
        dragGhost.style.left = `${e.clientX + 10}px`;
        dragGhost.style.top = `${e.clientY + 10}px`;
      }
    };
    const up = (e) => {
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", up);
      const wasDrag = !!dragGhost;
      const canvas = $("canvas");
      const rect = canvas.getBoundingClientRect();
      const overCanvas = e.clientX >= rect.left && e.clientX <= rect.right
        && e.clientY >= rect.top && e.clientY <= rect.bottom;
      removeGhost();
      if (wasDrag && overCanvas) {
        editorHistory.push();
        const node = makeNode(origin.kind, origin.spec);
        const x = (e.clientX - rect.left + canvas.scrollLeft - 40) / viewZoom;
        const y = (e.clientY - rect.top + canvas.scrollTop - 14) / viewZoom;
        layout.set(node.id, { x: Math.max(0, x), y: Math.max(0, y) });
        state.nodes.push(node);
        selectedId = node.id;
        selectedIds.clear();
        selectedIds.add(node.id);
        renderAll();
      }
    };
    document.addEventListener("pointermove", move);
    document.addEventListener("pointerup", up);
  });
}

/* Drag one exact Skill version from the unified Palette onto the canvas.
 * The drop still uses the ordinary addSkillInstance/commitDocument path; no
 * DOM-only occurrence or prebuilt execution result is introduced. */
function wireSkillAssetDrag(handle) {
  handle.style.touchAction = "none";
  handle.addEventListener("pointerdown", (ev) => {
    if (ev.button !== 0) return;
    ev.preventDefault();
    const origin = {
      x: ev.clientX,
      y: ev.clientY,
      skill: handle.dataset.skill,
      version: handle.dataset.version,
    };
    const move = (e) => {
      if (!dragGhost && Math.hypot(e.clientX - origin.x, e.clientY - origin.y) > DRAG_THRESHOLD) {
        dragGhost = document.createElement("div");
        dragGhost.className = "drag-ghost";
        dragGhost.textContent = `Skill ${origin.skill}@${origin.version}`;
        document.body.appendChild(dragGhost);
      }
      if (dragGhost) {
        dragGhost.style.left = `${e.clientX + 10}px`;
        dragGhost.style.top = `${e.clientY + 10}px`;
      }
    };
    const up = (e) => {
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", up);
      const wasDrag = !!dragGhost;
      removeGhost();
      if (!wasDrag) return;
      const canvas = $("canvas");
      const rect = canvas.getBoundingClientRect();
      const overCanvas = e.clientX >= rect.left && e.clientX <= rect.right
        && e.clientY >= rect.top && e.clientY <= rect.bottom;
      if (!overCanvas) return;
      try {
        const instanceId = allocateSkillInstanceId(origin.skill);
        const result = AfSkillEditor.addSkillInstance(
          currentDocument(), origin.skill, instanceId, {}, origin.version,
        );
        layout.set(instanceId, {
          x: Math.max(0, (e.clientX - rect.left + canvas.scrollLeft - 40) / viewZoom),
          y: Math.max(0, (e.clientY - rect.top + canvas.scrollTop - 14) / viewZoom),
        });
        commitDocument(result.document);
      } catch (err) {
        logDiagnostics([{ code: "skill_error", msg: err.message }], true);
      }
    };
    document.addEventListener("pointermove", move);
    document.addEventListener("pointerup", up);
  });
}

/* Drag from an output port to an input port to draw an edge. */
let suppressNextPortClick = false;
function startPortDrag(node, portEl, ev) {
  if (ev.button !== 0) return;
  // No preventDefault: the compatibility click must still fire so the
  // established click-to-connect path keeps working alongside dragging.
  // Input ports stay click-only; only output ports start a drag, otherwise a
  // plain input click would connect once here and once again on the click.
  if (portEl.dataset.dir !== "out") return;
  // A new press starts a fresh gesture; discard any stale suppression.
  suppressNextPortClick = false;
  const port = portEl.dataset.port;
  armedPort = { nodeId: node.id, port };
  // Toggle the class in place: re-rendering on pointerdown would replace the
  // element under the pointer and suppress the compatibility click.
  portEl.classList.add("armed");
  const svg = $("edges");
  const canvas = $("canvas");
  const temp = document.createElementNS("http://www.w3.org/2000/svg", "path");
  temp.setAttribute("class", "temp-edge");
  const originRect = portEl.getBoundingClientRect();
  const start = {
    x: (originRect.left - canvas.getBoundingClientRect().left + canvas.scrollLeft) / viewZoom,
    y: (originRect.top - canvas.getBoundingClientRect().top + canvas.scrollTop
      + originRect.height / 2) / viewZoom,
  };
  const drawTo = (clientX, clientY) => {
    const r = canvas.getBoundingClientRect();
    const x = (clientX - r.left + canvas.scrollLeft) / viewZoom;
    const y = (clientY - r.top + canvas.scrollTop) / viewZoom;
    temp.setAttribute("d",
      `M ${start.x} ${start.y} C ${start.x + 60} ${start.y}, ${x - 60} ${y}, ${x} ${y}`);
  };
  svg.appendChild(temp);
  let moved = false;
  const move = (e) => { moved = true; drawTo(e.clientX, e.clientY); };
  const up = (e) => {
    document.removeEventListener("pointermove", move);
    document.removeEventListener("pointerup", up);
    temp.remove();
    const target = document.elementFromPoint(e.clientX, e.clientY)?.closest(".port.in");
    if (target) {
      const targetNode = nodeById(target.closest(".node").dataset.id);
      if (targetNode) {
        onPortClick(targetNode, target);
        // renderAll inside onPortClick rebuilds the DOM; swallow the trailing
        // compatibility click so it cannot flash a spurious no-source warning.
        suppressNextPortClick = true;
        return;
      }
    }
    const releasedOnOwnPort = (() => {
      if (!armedPort) return false;
      const under = document.elementFromPoint(e.clientX, e.clientY);
      const port = under && under.closest(".port.out");
      return !!port
        && port.dataset.port === armedPort.port
        && port.closest(".node")?.dataset.id === armedPort.nodeId;
    })();
    if (moved && !releasedOnOwnPort) {
      // A real drag that missed every input port clears the armed source.
      // A press that never left its own output port stays armed so the
      // compatibility click still reaches onPortClick even when the browser
      // synthesizes a hover move between press and release.
      armedPort = null;
      renderNodes();
    }
  };
  document.addEventListener("pointermove", move);
  document.addEventListener("pointerup", up);
}

/* Middle-button and Shift+Arrow panning use the same native canvas scroll
 * coordinates as fitToView; node/port gestures stay unchanged. */
let canvasPan = null;
$("canvas").addEventListener("pointerdown", (event) => {
  if (event.button !== 1) return;
  event.preventDefault();
  canvasPan = {
    x: event.clientX,
    y: event.clientY,
    left: $("canvas").scrollLeft,
    top: $("canvas").scrollTop,
  };
});
document.addEventListener("pointermove", (event) => {
  if (!canvasPan) return;
  $("canvas").scrollLeft = canvasPan.left - (event.clientX - canvasPan.x);
  $("canvas").scrollTop = canvasPan.top - (event.clientY - canvasPan.y);
});
document.addEventListener("pointerup", () => { canvasPan = null; });
$("canvas").addEventListener("keydown", (event) => {
  if (!event.shiftKey) return;
  const deltas = { ArrowLeft: [-40, 0], ArrowRight: [40, 0], ArrowUp: [0, -40], ArrowDown: [0, 40] };
  const delta = deltas[event.key];
  if (!delta) return;
  event.preventDefault();
  panCanvasBy(delta[0], delta[1]);
});

function deleteNode(id, record = true) {
  // Inside a module body the boundary nodes define the immutable port
  // surface; the pure editModuleBody guard rejects this on apply as well.
  if (moduleEdit) {
    const node = nodeById(id);
    if (node && (node.kind === "input" || node.kind === "output") &&
        node.id.startsWith("boundary-")) {
      logDiagnostics([{
        code: "boundary_protected",
        msg: "模块边界端口节点不可删除；修改端口面需退出内部编辑并重新封装模块",
      }], true);
      return;
    }
  }
  if (record) editorHistory.push();
  detachControl(id);
  state.nodes = state.nodes.filter((n) => n.id !== id);
  state.edges = state.edges.filter((e) => e.from !== id && e.to !== id);
  // Root stability: deleting the root promotes the first remaining
  // non-boundary node so the graph keeps a reachable control root.
  if (state.root === id) {
    const candidate = state.nodes.find((n) => !["input", "output"].includes(n.kind))
      || state.nodes[0];
    state.root = candidate ? candidate.id : null;
  }
  if (selectedId === id) selectedId = null;
  selectedIds.delete(id);
  layout.delete(id);
  collapsedModules.delete(id);
  renderAll();
}

/* Deletes every node in the multi-selection as one undoable transaction. */
function deleteSelected() {
  if (!selectedIds.size) return;
  const active = document.activeElement;
  if (active && ["INPUT", "TEXTAREA", "SELECT"].includes(active.tagName)) return;
  editorHistory.push();
  for (const id of [...selectedIds]) deleteNode(id, false);
  selectedIds.clear();
}

/* Internal clipboard: a deep snapshot of the current multi-selection. */
const copyBuffer = { nodes: null, layout: null, edges: null };

/* Stores a deep snapshot of the current selection. */
function copySelection() {
  const ids = [...selectedIds];
  if (!ids.length) return;
  copyBuffer.nodes = ids.map((id) => nodeById(id)).filter(Boolean)
    .map((node) => JSON.parse(JSON.stringify(node)));
  copyBuffer.layout = ids.map((id) => [id, layout.get(id) || { x: 40, y: 40 }]);
  const idSet = new Set(ids);
  copyBuffer.edges = state.edges
    .filter((edge) => idSet.has(edge.from) && idSet.has(edge.to))
    .map((edge) => JSON.parse(JSON.stringify(edge)));
}

/* Pastes the clipboard with fresh ids and rewired internal references. */
function pasteClipboard() {
  if (!copyBuffer.nodes?.length) return;
  editorHistory.push();
  const clones = new Map();
  const pasted = [];
  for (const node of copyBuffer.nodes) {
    seq += 1;
    const freshId = `${node.kind}-${seq}`;
    clones.set(node.id, freshId);
    const copy = JSON.parse(JSON.stringify(node));
    copy.id = freshId;
    const oldPos = copyBuffer.layout.find(([id]) => id === node.id)?.[1]
      || { x: 40, y: 40 };
    layout.set(freshId, { x: oldPos.x + 32, y: oldPos.y + 32 });
    state.nodes.push(copy);
    pasted.push(freshId);
  }
  const remap = (value) => clones.get(value) || value;
  const freshIds = new Set(clones.values());
  for (const copy of state.nodes) {
    if (!freshIds.has(copy.id)) continue;
    if (copy.kind === "sequence" || copy.kind === "parallel")
      copy[kids(copy)] = (copy[kids(copy)] || []).map(remap);
    if (copy.kind === "branch")
      (copy.cases || []).forEach((c) => { c.child = remap(c.child); });
    if (copy.kind === "retry") copy.child = remap(copy.child);
    if (copy.kind === "loop" || copy.kind === "bounded_while") copy.body = remap(copy.body);
    if (copy.kind === "handle") {
      copy.child = remap(copy.child);
      copy.handler = remap(copy.handler);
    }
  }
  for (const edge of copyBuffer.edges) {
    state.edges.push({
      ...edge,
      from: remap(edge.from),
      to: remap(edge.to),
    });
  }
  selectedIds.clear();
  pasted.forEach((id) => selectedIds.add(id));
  selectedId = pasted[pasted.length - 1] || null;
  renderAll();
}

function clearSelection() {
  selectedIds.clear();
  selectedId = null;
  renderAll();
}

function renderEdges() {
  const canvas = $("canvas"), svg = $("edges");
  const rect = canvas.getBoundingClientRect();
  const point = (nodeId, dir, port) => {
    const nodeEl = document.querySelector(`.node[data-id="${CSS.escape(nodeId)}"]`);
    if (!nodeEl) return null;
    const portEl = [...nodeEl.querySelectorAll(".port")].find((p) => p.dataset.dir === dir && p.dataset.port === port);
    if (!portEl) return null;
    const r = portEl.getBoundingClientRect();
    return { x: r.left - rect.left + canvas.scrollLeft, y: r.top - rect.top + canvas.scrollTop + r.height / 2 };
  };
  svg.innerHTML = "";
  for (const e of state.edges) {
    const a = point(e.from, "out", e.from_port), b = point(e.to, "in", e.to_port);
    if (!a || !b) continue;
    const mid = `M ${a.x} ${a.y} C ${a.x + 60} ${a.y}, ${b.x - 60} ${b.y}, ${b.x} ${b.y}`;
    svg.insertAdjacentHTML("beforeend",
      `<path class="edge-data" d="${mid}"></path><path class="edge-hit" d="${mid}" data-edge='${JSON.stringify(e)}'></path>`);
  }
  // Control-parent → control-child relations are not data producers. Render
  // them from the same control tree without conflating them with Value edges.
  const center = (nodeId) => {
    const nodeEl = document.querySelector(`.node[data-id="${CSS.escape(nodeId)}"]`);
    if (!nodeEl) return null;
    const rect = nodeEl.getBoundingClientRect();
    return {
      x: rect.left - rect.left + canvas.scrollLeft + nodeEl.offsetWidth / 2,
      y: rect.top - rect.top + canvas.scrollTop + nodeEl.offsetHeight / 2,
    };
  };
  for (const parent of state.nodes.filter((node) => CONTROL_KINDS.includes(node.kind))) {
    for (const child of kids(parent)) {
      const a = center(parent.id), b = center(child);
      if (!a || !b) continue;
      const mid = `M ${a.x} ${a.y} C ${a.x + 50} ${a.y}, ${b.x - 50} ${b.y}, ${b.x} ${b.y}`;
      svg.insertAdjacentHTML("beforeend", `<path class="edge-control" d="${mid}"></path>`);
    }
  }
  svg.querySelectorAll(".edge-hit").forEach((hit) =>
    hit.addEventListener("click", () => {
      const e = JSON.parse(hit.dataset.edge);
      editorHistory.push();
      state.edges = state.edges.filter((x) => !(x.from === e.from && x.from_port === e.from_port && x.to === e.to && x.to_port === e.to_port));
      renderAll();
    }));
}

/* ---------- inspector ---------- */
function renderInspector() {
  const box = $("properties");
  if (!selectedId) {
    box.innerHTML = documentSettingsHtml()
      + "<p class='muted'>选择一个节点查看它的参数与文本端口。</p>";
    wireDocumentSettings();
    return;
  }
  const n = nodeById(selectedId);
  if (!n) { box.innerHTML = "<p class='muted'>节点已删除。</p>"; return; }
  const ids = state.nodes.filter((x) => x.id !== n.id).map((x) => x.id);
  const options = (value) => ids.map((id) => `<option value="${id}" ${id === value ? "selected" : ""}>${id}</option>`).join("");
  let html = `<span class="pill">${n.kind}</span>`;
  html += `<label>节点 id</label><input data-k="id" value="${n.id}">`;

  if (n.kind === "input") {
    html += `<label>参数名</label><input data-k="name" value="${n.name || ""}">`;
    html += `<label>值类型</label><select data-k="value_type">${PORT_TYPES.filter((t) => t !== "list").map((t) => `<option ${n.value_type === t ? "selected" : ""}>${t}</option>`).join("")}</select>`;
    html += `<label>默认值（可选）</label><input data-k="default" value="${escapeAttr(n.default || "")}">`;
  }
  if (n.kind === "output") html += `<label>结果名</label><input data-k="name" value="${n.name || ""}">`;
  if (n.kind === "model" || n.kind === "agent") {
    html += `<label>AdapterProfile</label><input data-k="profile" value="${escapeAttr(n.profile || "")}" placeholder="profile id">`;
  }
  if (n.kind === "agent" || n.kind === "model" || n.kind === "tool"
    || n.kind === "context" || n.kind === "prompt") {
    html += `<label>实现身份（留空=模拟行为）</label><input data-k="implementation" value="${escapeAttr(n.implementation || "")}" placeholder="registered adapter id">`;
  }
  if (n.kind === "agent" || n.kind === "model" || n.kind === "tool") {
    const role = n.kind === "tool" ? "tool" : "agent";
    const comps = state.components.filter((c) => c.role === role).map((c) => c.name);
    // The component field is editable: a node may declare a NEW component
    // name so two nodes never have to share one component identity just to
    // carry different implementation bindings.
    html += `<label>绑定组件（可新建，role=${role}）</label><input data-k="component" list="component-options" value="${escapeAttr(n.component || "")}">`
      + `<datalist id="component-options">${comps.map((c) => `<option value="${escapeAttr(c)}">`).join("")}</datalist>`;
    const c = state.components.find((x) => x.name === n.component);
    if (c) {
      // §7.7 unified adapter binding + tool catalog for the bound component.
      html += `<div class="settings-section"><h4>Adapter 绑定（组件级，所有绑定节点共享）</h4>`;
      html += `<label>behavior</label><select data-adapter="behavior" data-component="${escapeAttr(c.name)}">`
        + ["echo", "prefix", "join", "pair", "fail", "react_model", "react_model_final", "react_parser", "react_tool"]
          .map((b) => `<option ${c.behavior === b ? "selected" : ""}>${b}</option>`).join("")
        + `</select>`;
      html += `<label>version</label><input data-adapter="version" data-component="${escapeAttr(c.name)}" value="${escapeAttr(c.version || "")}">`;
      html += `<label>prefix</label><input data-adapter="prefix" data-component="${escapeAttr(c.name)}" value="${escapeAttr(c.prefix || "")}">`;
      html += `<label>assembly_pin</label><input data-adapter="assembly_pin" data-component="${escapeAttr(c.name)}" value="${escapeAttr(c.assembly_pin || "")}">`;
      html += `<label>support</label><input data-adapter="support" data-component="${escapeAttr(c.name)}" value="${escapeAttr(c.support || "simulated")}">`;
      html += `<label>failure（可选，pin 字符串）</label><input data-adapter="failure" data-component="${escapeAttr(c.name)}" value="${escapeAttr(c.failure || "")}">`;
      html += `</div>`;
      html += `<div class="settings-section"><h4>工具目录 tool_catalog（逗号或换行分隔）</h4>`;
      html += `<textarea data-tool-catalog="${escapeAttr(c.name)}" rows="2">${escapeAttr((c.tool_catalog || []).join(", "))}</textarea>`;
      html += `<p class="muted">空目录拒绝全部工具动作（react_tool fail-closed）。</p></div>`;
      html += `<p class="muted">能力：${c.behavior === "fail" ? "失败关闭，上报 failure pin" : "确定性本地模拟，不接入 Provider"}</p>`;
    }
  }
  if (n.kind === "agent" || n.kind === "model" || n.kind === "tool") {
    html += invocationPolicySectionHtml(n);
  }
  if (n.kind === "context" || n.kind === "prompt" || (n.kind === "tool" && n.component === "state-condition")) {
    const comps = state.components.filter((c) => c.role === "tool").map((c) => c.name);
    html += `<label>绑定组件（可新建）</label><input data-k="component" list="component-options-tool" value="${escapeAttr(n.component || "")}">`
      + `<datalist id="component-options-tool">${comps.map((c) => `<option value="${escapeAttr(c)}">`).join("")}</datalist>`;
    const c = state.components.find((x) => x.name === n.component);
    if (c) {
      html += `<div class="settings-section"><h4>装配配置（组件级，进入真实 INVOKE）</h4>`;
      html += `<label>behavior</label><input data-adapter="behavior" data-component="${escapeAttr(c.name)}" value="${escapeAttr(c.behavior || "")}">`;
      html += `<label>prefix / 筛选 / 模板</label><textarea data-adapter="prefix" data-component="${escapeAttr(c.name)}" rows="3">${escapeAttr(c.prefix || "")}</textarea>`;
      html += `<p class="muted">输出是 admitted string，不是 native record。Memory Proposal 的 accepted 恒为 false。</p></div>`;
    }
  }
  if (n.kind === "module") {
    const definition = AfSkillEditor.definitionForInstance(currentDocument(), n);
    const skill = AfSkillEditor.skillForInstance(currentDocument(), n);
    const ref = `${n.module}@${n.version}`;
    const seal = skill
      ? (skill.digest ? `Skill 已密封 · digest=${skill.digest.slice(0, 12)}…` : "Skill 未密封（skill.seal 后生效）")
      : "模块引用";
    html += `<div class="settings-section"><h4>引用 ${escapeAttr(ref)}</h4><p class="muted">${escapeAttr(seal)}</p>`;
    html += `<label>引用摘要 pin（只读；由密封 op 填写）</label><input readonly value="${escapeAttr(n.digest || "")}">`;
    const params = (definition && definition.params) || [];
    if (params.length) {
      html += `<h4>公开参数（写入引用实例 bindings）</h4>`;
      for (const param of params) {
        const current = (n.bindings || {})[param.name] ?? param.default ?? "";
        html += `<label>${escapeAttr(param.name)}：${escapeAttr(param.value_type)}（默认 ${escapeAttr(String(param.default ?? "∅"))}）</label>`
          + `<input data-binding="${escapeAttr(param.name)}" value="${escapeAttr(String(current))}">`;
      }
    } else {
      html += `<p class="muted">该资产没有公开参数。</p>`;
    }
    html += `</div>`;
  }
  if (n.kind === "sequence")
    html += childChecklist("children", n.children || [], ids);
  if (n.kind === "parallel")
    html += childChecklist("branches", n.branches || [], ids);
  if (n.kind === "retry")
    html += `<label>保护子节点</label><select data-k="child"><option value="">（空）</option>${options(n.child)}</select>`;
  if (n.kind === "bounded_while") {
    html += `<label>body 子节点</label><select data-k="body"><option value="">（空）</option>${options(n.body)}</select>`;
    html += `<label>最大迭代（&gt; 0；不是无界 while）</label><input data-k="max_iterations" type="number" value="${n.max_iterations || ""}">`;
    html += `<label>初始 Carry</label><input data-k="initial_carry" value="${escapeAttr(n.initial_carry || "")}">`;
    html += `<label>Carry 类型（显式，不按文本猜测）</label><select data-k="carry_type">${["string", "bool", "int64"].map((type) => `<option ${type === (n.carry_type || "string") ? "selected" : ""}>${type}</option>`).join("")}</select>`;
    html += `<label>继续条件：Carry 等于（legacy）</label><input data-k="continue_token" value="${escapeAttr(n.continue_token || "")}">`;
    html += `<label>停止令牌（可选，legacy Not Equals）</label><input data-k="stop_token" value="${escapeAttr(n.stop_token || "")}">`;
    html += `<label>类型化 Guard JSON（可选；local/guard/observation/count）</label><textarea data-k="guard" rows="5" spellcheck="false" placeholder='{"eq":[{"port":"local"},{"literal":{"type":"string","value":"go"}}]}'>${escapeAttr(n.guard ? JSON.stringify(n.guard, null, 2) : "")}</textarea>`;
    html += `<p class="muted">Guard 编译到现有 Constant/ValueSlot/Equals/Not/And/Or。布尔与 int64 必须显式 carry_type；不使用文本外观推断。</p>`;
  }
  if (n.kind === "loop") {
    html += `<label>body 子节点</label><select data-k="body"><option value="">（空）</option>${options(n.body)}</select>`;
    html += `<label>循环体（点击设置；不是 while）</label>` + ids.map((id) =>
      `<label style="text-transform:none;letter-spacing:0;color:var(--text);display:flex;gap:6px;align-items:center">
        <input type="checkbox" data-loop-body="${id}" ${n.body === id ? "checked" : ""}> ${id}</label>`).join("");
    html += `<label>常量 items（逗号分隔；动态集合改接 source 端口）</label><textarea data-k="items">${(n.items || []).join(",")}</textarea>`;
  }
  if (n.kind === "handle") {
    html += `<label>child</label><select data-k="child"><option value="">（空）</option>${options(n.child)}</select>`;
    html += `<label>handler</label><select data-k="handler"><option value="">（空）</option>${options(n.handler)}</select>`;
    html += `<div class="settings-section"><h4>失败策略 failure pin</h4>`;
    html += `<label>failure specification_id</label><input data-k="f_spec" value="${escapeAttr(n.failure?.specification_id || "")}">`;
    html += `<label>failure type_name</label><input data-k="f_type" value="${escapeAttr(n.failure?.type_name || "")}">`;
    const digest = n.failure?.digest_hex || "";
    const digestClass = digest && !NodeSettings.isValidFailureDigest(digest) ? " settings-input-bad" : "";
    html += `<label>failure digest_hex（64 小写 hex）</label><input class="${digestClass.trim()}" data-k="f_digest" value="${escapeAttr(digest)}">`;
    if (digest && !NodeSettings.isValidFailureDigest(digest)) {
      html += `<p class="settings-hint-bad">摘要必须是 64 位小写 hex；precheck/CLI 将拒绝该 failure pin。</p>`;
    }
    html += `</div>`;
  }
  if (n.kind === "branch") {
    html += `<label>常量 selector（动态选择改接 selector 端口）</label><input data-k="selector" type="number" value="${n.selector}">`;
    html += "<label>cases</label>";
    (n.cases || []).forEach((c, i) => {
      html += `<div style="display:flex;gap:6px"><input style="width:60px" data-case-ord="${i}" value="${c.ordinal}">
        <select data-case-child="${i}"><option value="">（空）</option>${options(c.child)}</select>
        <button data-case-del="${i}" style="width:auto">−</button></div>`;
    });
    html += `<button id="add-case" style="width:auto">+ case</button>`;
  }
  const incomingEdges = state.edges
    .map((edge, index) => ({ edge, index }))
    .filter((row) => row.edge.to === n.id);
  if (incomingEdges.length) {
    html += `<div class="settings-section"><h4>入边连接</h4>` + incomingEdges.map((row) =>
      `<div class="incoming-edge-row"><span>${escapeAttr(row.edge.from)}.${escapeAttr(row.edge.from_port)} → ${escapeAttr(row.edge.to_port)}</span>
        <button type="button" class="ghost" data-remove-edge="${row.index}" aria-label="删除 ${escapeAttr(row.edge.from)}.${escapeAttr(row.edge.from_port)} 到 ${escapeAttr(row.edge.to_port)} 的连接">删除连接</button>
      </div>`).join("") + `</div>`;
  }
  // §7.7 document-level budget envelope, reachable from every node.
  html += budgetsSectionHtml();
  box.innerHTML = html;
  wireInspector(n);
  wireDocumentSettings();
}

/* Document-level settings card shown even without a node selection. */
function documentSettingsHtml() {
  return `<div class="settings-section"><h4>工作流设置（文档级）</h4>${budgetsSectionHtml()}</div>`;
}

function invocationPolicySectionHtml(n) {
  const p = n.policy || {};
  const number = (key, label) => `<label>${label}<input data-policy="${key}" type="number" min="1" value="${escapeAttr(p[key] ?? "")}"></label>`;
  return `<div class="settings-section"><h4>InvocationPolicy（节点级，只能收紧）</h4>`
    + number("logical_deadline_turns", "逻辑期限 turns")
    + number("queue_timeout_ms", "排队单调期限 ms")
    + number("dispatch_timeout_ms", "Transport 单调期限 ms")
    + number("completion_timeout_ms", "完成接收边界 ms")
    + number("cancel_timeout_ms", "取消/关闭期限 ms")
    + number("max_request_bytes", "请求字节上限")
    + number("max_response_bytes", "响应字节上限")
    + number("max_attempts", "最大 Attempt（1/2）")
    + number("max_pending", "节点 Pending 额度")
    + `<label>允许的失败（逗号分隔）</label><input data-policy="allowed_failures" value="${escapeAttr((p.allowed_failures || []).join(","))}">`
    + `<label>取消能力</label><select data-policy="cancellation"><option ${p.cancellation !== "forbidden" ? "selected" : ""}>cooperative</option><option ${p.cancellation === "forbidden" ? "selected" : ""}>forbidden</option></select>`
    + `<label>副作用分类</label><select data-policy="side_effect">${["pure", "observable", "exclusive"].map((kind) => `<option ${((p.side_effect || "exclusive") === kind) ? "selected" : ""}>${kind}</option>`).join("")}</select>`
    + `<label><input data-policy="retry_unknown" type="checkbox" ${p.retry_unknown ? "checked" : ""}> Unknown 后允许重试（仅 pure）</label>`
    + `<p class="muted">Adapter/Profile 身份取自本节点实现与 Profile 字段，并进入 Admission Seal；非 pure 操作不能声明 Unknown 安全重试。</p></div>`;
}

function budgetsSectionHtml() {
  const budgets = state.budgets || {};
  let html = `<div class="settings-section"><h4>预算 budgets（留空 = 不设上限）</h4><div class="budget-grid">`;
  for (const dim of NodeSettings.BUDGET_DIMENSIONS) {
    const value = budgets[dim.key];
    const bad = value !== undefined && value !== null && value !== ""
      && !/^\d+$/.test(String(value));
    html += `<label>${dim.label}<input class="budget-input${bad ? " settings-input-bad" : ""}"`
      + ` data-budget="${dim.key}" inputmode="numeric" value="${value ?? ""}"></label>`;
  }
  html += `</div><p class="muted">仅接受非负整数；非法值在 precheck/CLI 按 budget_rejected 拒绝。</p></div>`;
  return html;
}

function childChecklist(key, selected, ids) {
  return `<label>控制子节点（顺序即语义顺序）</label>` + ids.map((id, index) =>
    `<div class="child-row">
      <label><input type="checkbox" data-child="${key}" value="${id}" ${selected.includes(id) ? "checked" : ""}> ${id}</label>
      <span class="child-order-actions">
        <button type="button" class="ghost" data-child-move="${key}" data-child-id="${id}" data-direction="-1" aria-label="上移 ${id}" ${!selected.includes(id) || index === 0 ? "disabled" : ""}>↑</button>
        <button type="button" class="ghost" data-child-move="${key}" data-child-id="${id}" data-direction="1" aria-label="下移 ${id}" ${!selected.includes(id) || index === ids.length - 1 ? "disabled" : ""}>↓</button>
      </span>
    </div>`).join("");
}

function wireInspector(n) {
  $("properties").querySelectorAll("[data-remove-edge]").forEach((button) => {
    button.addEventListener("click", () => {
      if (suppressControlMutation) return;
      editorHistory.push();
      state.edges = state.edges.filter((_, index) => index !== Number(button.dataset.removeEdge));
      renderAll();
    });
  });
  $("properties").querySelectorAll("[data-binding]").forEach((input) => {
    input.addEventListener("change", () => {
      if (suppressControlMutation) return;
      editorHistory.push();
      const name = input.dataset.binding;
      n.bindings = { ...(n.bindings || {}) };
      const definition = AfSkillEditor.definitionForInstance(currentDocument(), n);
      const declared = (definition && definition.params || []).find((p) => p.name === name);
      if (!input.value.trim() && declared && declared.default != null) {
        delete n.bindings[name];
      } else {
        n.bindings[name] = input.value;
      }
      renderAll();
    });
  });
  $("properties").querySelectorAll("[data-k]").forEach((input) => {
    input.addEventListener("change", () => {
      if (suppressControlMutation) return;
      editorHistory.push();
      const k = input.dataset.k, v = input.value;
      if (k === "id") {
        if (!v || nodeById(v)) return;
        const oldId = selectedId;
        n.id = v;
        const p = layout.get(oldId);
        layout.set(v, p); layout.delete(oldId);
        selectedId = v;
        renameReferences(oldId, v);
        if (state.root === oldId) state.root = v;
      } else if (k === "guard") {
        try {
          if (v.trim()) n.guard = JSON.parse(v);
          else delete n.guard;
        } catch (error) {
          logDiagnostics([{ code: "state_expr_rejected", msg: String(error) }], true);
          return;
        }
      } else if (k === "implementation") {
        if (v.trim()) n.implementation = v.trim();
        else delete n.implementation;
      } else if (k === "component") {
        const name = v.trim();
        if (name) {
          const role = (n.kind === "tool" || n.kind === "context" || n.kind === "prompt")
            ? "tool" : "agent";
          if (!state.components.some((c) => c.name === name)) {
            // A newly named component starts from the same deterministic
            // simulated defaults makeNode uses for its auto-bound catalog.
            state.components.push({
              name,
              version: "sim-1",
              role,
              behavior: role === "tool" ? "echo" : "prefix",
              prefix: "",
              support: "simulated",
            });
          }
          n.component = name;
        }
      } else if (k === "items") n.items = v.split(",").map((s) => s.trim()).filter(Boolean);
      else if (k === "selector" || k === "max_iterations") n[k] = Number(v);
      else if (k === "f_spec") n.failure.specification_id = v;
      else if (k === "f_type") n.failure.type_name = v;
      else if (k === "f_digest") n.failure.digest_hex = v;
      else n[k] = v;
      renderAll();
    });
  });
  $("properties").querySelectorAll("[data-policy]").forEach((input) => {
    input.addEventListener("change", () => {
      const key = input.dataset.policy;
      const numeric = ["logical_deadline_turns", "queue_timeout_ms", "dispatch_timeout_ms",
        "completion_timeout_ms", "cancel_timeout_ms", "max_request_bytes", "max_response_bytes",
        "max_attempts", "max_pending"].includes(key);
      let value;
      if (input.type === "checkbox") value = input.checked;
      else if (key === "allowed_failures") value = input.value.split(",").map((v) => v.trim()).filter(Boolean);
      else if (numeric) {
        if (!input.value.trim()) value = null;
        else if (!/^\d+$/.test(input.value.trim()) || Number(input.value) < 1) {
          input.classList.add("settings-input-bad");
          logDiagnostics([{ code: "invocation_policy_rejected", msg: `${key} must be a positive integer` }], true);
          return;
        } else value = Number(input.value);
      } else value = input.value;
      input.classList.remove("settings-input-bad");
      editorHistory.push();
      n.policy = n.policy || {};
      if (value === null || (key === "retry_unknown" && !value)) delete n.policy[key];
      else n.policy[key] = value;
      if (!Object.keys(n.policy).length) delete n.policy;
      renderAll();
    });
  });
  $("properties").querySelectorAll("[data-loop-body]").forEach((cb) => {
    cb.addEventListener("change", () => {
      editorHistory.push();
      n.body = cb.checked ? cb.dataset.loopBody : "";
      renderAll();
    });
  });
  $("properties").querySelectorAll("[data-child-move]").forEach((button) => {
    button.addEventListener("click", () => {
      if (suppressControlMutation || button.disabled) return;
      editorHistory.push();
      const key = button.dataset.childMove;
      const id = button.dataset.childId;
      const direction = Number(button.dataset.direction);
      const children = n[key] || [];
      const index = children.indexOf(id);
      const destination = index + direction;
      if (index >= 0 && destination >= 0 && destination < children.length) {
        [children[index], children[destination]] = [children[destination], children[index]];
        n[key] = children;
      }
      renderAll();
    });
  });
  $("properties").querySelectorAll("[data-child]").forEach((cb) => {
    cb.addEventListener("change", () => {
      if (suppressControlMutation) return;
      editorHistory.push();
      const key = cb.dataset.child;
      n[key] = n[key] || [];
      if (cb.checked) { if (!n[key].includes(cb.value)) n[key].push(cb.value); }
      else n[key] = n[key].filter((x) => x !== cb.value);
      queueMicrotask(() => {
        if (!suppressControlMutation) renderAll();
      });
    });
  });
  $("properties").querySelectorAll("[data-case-ord]").forEach((i) =>
    i.addEventListener("change", () => { editorHistory.push(); n.cases[Number(i.dataset.caseOrd)].ordinal = Number(i.value); renderAll(); }));
  $("properties").querySelectorAll("[data-case-child]").forEach((s) =>
    s.addEventListener("change", () => { editorHistory.push(); n.cases[Number(s.dataset.caseChild)].child = s.value; renderAll(); }));
  $("properties").querySelectorAll("[data-case-del]").forEach((b) =>
    b.addEventListener("click", () => { editorHistory.push(); n.cases.splice(Number(b.dataset.caseDel), 1); renderAll(); }));
  $("add-case")?.addEventListener("click", () => {
    editorHistory.push();
    const next = Math.max(0, ...n.cases.map((c) => c.ordinal)) + 1;
    n.cases.push({ ordinal: next, child: "" }); renderAll();
  });

  // §7.7 adapter binding fields on the component shared by bound nodes.
  $("properties").querySelectorAll("[data-adapter]").forEach((input) => {
    input.addEventListener("change", () => {
      const component = state.components.find((c) => c.name === input.dataset.component);
      if (!component) return;
      try {
        NodeSettings.setAdapterField(
          currentDocument(), input.dataset.component, input.dataset.adapter, input.value,
        );
      } catch (err) {
        logDiagnostics([{ code: "adapter_field_rejected", msg: err.message }], true);
        renderAll();
        return;
      }
      editorHistory.push();
      component[input.dataset.adapter] =
        input.dataset.adapter === "failure" && !input.value ? null : input.value;
      renderAll();
    });
  });

  // §7.7 tool catalog editor (component-level allowlist).
  $("properties").querySelectorAll("[data-tool-catalog]").forEach((area) => {
    area.addEventListener("change", () => {
      const tools = NodeSettings.parseToolCatalogText(area.value);
      editorHistory.push();
      const component = state.components.find((c) => c.name === area.dataset.toolCatalog);
      if (component) component.tool_catalog = tools;
      renderAll();
    });
  });
}

/* Wires document-level budget inputs; used both in the no-selection card
 * and in every node inspector. Invalid input is reported, never applied. */
function wireDocumentSettings() {
  $("properties").querySelectorAll("[data-budget]").forEach((input) => {
    input.addEventListener("change", () => {
      const key = input.dataset.budget;
      const parsed = NodeSettings.parseBudgetValue(input.value);
      if (parsed.error) {
        // Keep the offending text and mark the field; the CLI remains the
        // authoritative gate and precheck reports budget_rejected.
        input.classList.add("settings-input-bad");
        logDiagnostics([{ code: "budget_rejected", msg: `${key}: ${parsed.error}` }], true);
        return;
      }
      input.classList.remove("settings-input-bad");
      editorHistory.push();
      state.budgets = state.budgets || {};
      if (parsed.unset) delete state.budgets[key];
      else state.budgets[key] = parsed.value;
      renderAll();
      logDiagnostics(precheck(), false);
    });
  });
}

/* ---------- diagnostics / CLI / run record ---------- */
let locatedErrorId = null;
function locateDiagnosticNode(errors) {
  const ids = state.nodes.map((node) => node.id).sort((left, right) => right.length - left.length);
  for (const error of errors || []) {
    const text = `${error.code || ""} ${error.msg || ""}`;
    for (const id of ids) {
      if (text.includes(id)) return id;
    }
  }
  return "";
}
function logDiagnostics(errors, warnOnly) {
  const box = $("diagnostics");
  locatedErrorId = errors.length ? locateDiagnosticNode(errors) : "";
  if (locatedErrorId) selectedId = locatedErrorId;
  if (box) box.dataset.located = locatedErrorId;
  if (!errors.length) {
    if (box) box.innerHTML = "<p class='ok'>✓ 本地预检通过（仍以 af-compose validate 为权威）</p>";
    return;
  }
  box.innerHTML = errors.map((e) => `<div class="${warnOnly ? "warn" : "err"}">[${e.code}] ${e.msg}</div>`).join("");
  const located = document.querySelector(`#nodes .node[data-id="${locatedErrorId}"]`);
  if (located) {
    located.classList.add("error-located");
    located.scrollIntoView({ block: "center", inline: "center" });
  }
}
function renderCli() {
  const file = "workflow.workflow.json";
  $("cli-commands").textContent =
    `af-compose validate ${file}\n` +
    `af-compose inspect ${file}\n` +
    `af-compose runs ${file} --input name=value --id run-0001 --export run-record.json\n` +
    `af-compose replay ${file} --input name=value\n` +
    `af-compose record run-record.json`;
}

/* Renders the read-only skill-reference view: every embedded skill with the
 * occurrences it materialized in the run, their parameters and per-node
 * states. Derived locally from the cached expansion provenance and the
 * committed run record; this never triggers execution. */
function renderSkillOccurrences(runRecord) {
  const panel = $("skill-occurrences");
  if (!panel || typeof AfSkillEditor === "undefined") return;
  let rows = [];
  try {
    rows = AfSkillEditor.skillOccurrences(currentDocument(), runRecord);
  } catch (err) {
    panel.innerHTML = `<p class="muted">Skill 引用视图不可用：${escapeAttr(err.message)}</p>`;
    return;
  }
  if (!rows.length) {
    panel.innerHTML = "<p class='muted'>当前文档没有嵌入 Skill 或本次运行没有 Skill 引用。</p>";
    return;
  }
  panel.innerHTML = rows.map((row) => {
    const occurrences = row.occurrences.map((occ) => {
      const nodes = occ.nodes.map((node) =>
        `<span class="timeline-badge timeline-badge-${escapeAttr(node.state)}">${escapeAttr(node.node)}=${escapeAttr(node.state)}</span>`
      ).join(" ");
      const params = Object.entries(occ.params).map(([key, value]) => `${key}=${escapeAttr(String(value))}`).join(", ") || "∅";
      return `<div class="timeline-row"><span class="timeline-type-label">occurrence</span>
        <span class="timeline-content"><b>${escapeAttr(occ.occurrence)}</b> params(${params}) <small>${nodes}</small></span></div>`;
    }).join("");
    return `<div class="timeline-row"><span class="timeline-type-label">skill</span>
      <span class="timeline-content"><b>${escapeAttr(row.skill)}</b> ${row.sealed ? "sealed" : "unsealed"}</span></div>${occurrences}`;
  }).join("");
}

/* Renders the backend skill-reference view from the read-only
 * `skill.occurrences` session op: committed occurrences, their parameters and
 * lifecycle states. Observation only; this never triggers execution. */
function renderSkillOccurrencesData(data) {
  const panel = $("skill-occurrences");
  if (!panel) return;
  const rows = data && data.skills ? data.skills : [];
  if (!rows.length) {
    panel.innerHTML = "<p class='muted'>本次运行没有 Skill 引用（或尚未运行）。</p>";
    return;
  }
  const agent = data.agent || null;
  const budget = data.budget || {};
  const header = `<p class="muted">run=${escapeAttr(data.run_id || "")} · terminal=${escapeAttr(data.terminal || "")}`
    + ` · agent=${agent ? escapeAttr(`${agent.definition_id}@${agent.definition_version} / ${agent.instance_name}`) : "plain-session"}`
    + `${agent && agent.profile_digest ? ` · profile=${escapeAttr(agent.profile_digest)}` : ""}`
    + ` · budget=model ${escapeAttr(String(budget.model_calls ?? 0))}, tool ${escapeAttr(String(budget.tool_calls ?? 0))}, loop ${escapeAttr(String(budget.loop_iterations ?? 0))}</p>`;
  panel.innerHTML = header + rows.map((row) => {
    const params = Object.entries(row.params || {})
      .map(([key, value]) => `${key}=${escapeAttr(String(value))}`).join(", ") || "∅";
    const occurrences = (row.instances || []).map((instance) =>
      `<div class="timeline-row"><span class="timeline-type-label">occurrence</span>
        <span class="timeline-content"><b>${escapeAttr(instance.node || instance.occurrence)}</b>
        <small>${escapeAttr(instance.occurrence)} · ${escapeAttr(instance.opcode)} · ${escapeAttr(instance.lifecycle)}${instance.outcome ? ` · ${escapeAttr(instance.outcome)}` : ""}</small>
        <small>${escapeAttr(instance.component || "")} · ${escapeAttr(instance.role || "")} · attempt=${escapeAttr(String(instance.attempt ?? ""))}</small>
        <small>adapter=${escapeAttr(instance.adapter?.adapter_id || "simulated")}${instance.adapter?.profile_digest ? ` · profile=${escapeAttr(instance.adapter.profile_digest)}` : ""}${instance.adapter?.request_digest ? ` · request=${escapeAttr(instance.adapter.request_digest)}` : ""}</small>
        <small>inputs=${escapeAttr(JSON.stringify(instance.inputs || {}))} output=${escapeAttr(String(instance.output ?? ""))}${instance.failure ? ` · failure=${escapeAttr(instance.failure)}` : ""}</small>
        <small>origin=${escapeAttr(instance.origin?.module || "")} / ${escapeAttr(instance.origin?.node || "")}</small></span></div>`
    ).join("");
    return `<div class="timeline-row"><span class="timeline-type-label">skill</span>
      <span class="timeline-content"><b>${escapeAttr(row.skill)}</b> occurrence=${escapeAttr(row.occurrence)} params(${params})
      <small>terminal=${escapeAttr(row.run_terminal || "")} · model=${escapeAttr(String(row.budget?.model_calls ?? 0))} tool=${escapeAttr(String(row.budget?.tool_calls ?? 0))} failures=${escapeAttr(String(row.budget?.failures ?? 0))}</small></span></div>${occurrences}`;
  }).join("");
}

function renderRunRecord(text) {
  const r = JSON.parse(text);
  if (r.format !== "agentflow.run-record.experimental") throw new Error("not a run-record export");
  const journal = (r.journal || []).map((e) => `<tr><td>${e.seq}</td><td>${e.event}</td></tr>`).join("");
  const outputs = (r.outputs || []).map((o) => `<tr><td>${o.node_id}</td><td>${o.value}</td></tr>`).join("");
  const invokes = (r.invocations || []).map((i) => `<tr><td>${i.node_id}</td><td>${i.component}</td><td>${i.role}</td><td>${i.attempt}</td><td>${i.outcome}</td></tr>`).join("");
  $("run-record").innerHTML =
    `<p>run=<b>${r.run_id}</b> · terminal=<b>${r.terminal || "none"}</b> · scope=${r.scope} · cross_process_restore=${r.cross_process_restore}</p>
     <p class="muted">model/tool calls=${(r.invocations || []).length} · instances=${(r.instances || []).length} · attempts=${(r.attempts || []).length} · recovery=${r.recovery_matches}</p>
     <h4>Journal（${(r.journal || []).length}）</h4><table><tr><th>seq</th><th>event</th></tr>${journal}</table>
     <h4>Outputs</h4><table><tr><th>node</th><th>value</th></tr>${outputs || "<tr><td colspan=2 class=muted>none</td></tr>"}</table>
     <h4>Invocations</h4><table><tr><th>node</th><th>component</th><th>role</th><th>attempt</th><th>outcome</th></tr>${invokes}</table>
     <p class="warn">${(r.non_claims || []).join("<br>")}<br>${r.release}</p>`;
  // Occurrence-driven highlighting, including prefixed module nodes.
  runHighlights = AfModuleEditor.occurrenceHighlights(r);
  renderSkillOccurrences(r);
  renderNodes();
  // §7.13 the same run-record feeds the unified execution timeline.
  setTimeline(
    ExecutionTimeline.buildTimeline({ runRecord: r }),
    `run-record · ${r.run_id}`,
  );
}

/* ---------- unified execution timeline (goal §7.13) ---------- */
function setTimeline(entries, sourceLabel) {
  timelineEntries = entries;
  timelineSourceLabel = sourceLabel || "";
  renderTimeline();
}

function renderTimeline() {
  const panel = $("unified-timeline");
  if (!panel || typeof ExecutionTimeline === "undefined") return;
  document.querySelectorAll(".timeline-filter").forEach((button) => {
    button.classList.toggle("active", button.dataset.timelineFilter === timelineFilter);
  });
  const search = $("timeline-search");
  if (search && search.value !== timelineQuery) search.value = timelineQuery;
  const visible = ExecutionTimeline.filterTimeline(timelineEntries, timelineFilter, timelineQuery);
  const counts = ExecutionTimeline.timelineCounts(timelineEntries);
  if (!timelineEntries.length) {
    panel.innerHTML = "<p class='muted'>暂无执行证据；导入 run-record 或从会话拉取。</p>";
    return;
  }
  const header = `<p class="muted">来源：${escapeAttr(timelineSourceLabel)} · ${timelineEntries.length} 条`
    + `（C:${counts.conversation} A:${counts.action} O:${counts.observation} J:${counts.journal} B:${counts.budget}）</p>`;
  if (!visible.length) {
    panel.innerHTML = header + "<p class='muted'>当前过滤/检索条件下没有条目。</p>";
    return;
  }
  panel.innerHTML = header + visible.map((entry) => {
    const label = ExecutionTimeline.TIMELINE_LABELS[entry.type] || entry.type;
    const badge = entry.badge ? ` <small class="timeline-badge timeline-badge-${escapeAttr(entry.badge)}">${escapeAttr(entry.badge)}</small>` : "";
    return `<div class="timeline-row timeline-type-${escapeAttr(entry.type)}">
      <span class="timeline-seq">#${entry.seq}</span>
      <span class="timeline-type-label">${escapeAttr(label)}</span>
      <span class="timeline-content"><b>${escapeAttr(entry.title)}</b><small>${escapeAttr(entry.detail || "")}</small>
      <small class="muted">source=${escapeAttr(entry.source)}${entry.origin ? ` · ${escapeAttr(entry.origin)}` : ""}</small></span>${badge}
    </div>`;
  }).join("");
}

/* Pulls evidence through existing read-only session ops and normalizes it.
 * The browser only posts envelopes; all facts come from the backend. */
async function pullTimelineFromSession() {
  const agentSession = $("timeline-agent-session").value.trim();
  const runId = $("timeline-run-id").value.trim() || runtimeState.runId;
  if (!runId) {
    logDiagnostics([{ code: "timeline_rejected", msg: "live 时间线需要 run id" }], true);
    return;
  }
  try {
    const [journal, budget] = await Promise.all([
      runtimeCall("agent.run.journal", { run_id: runId }),
      runtimeCall("run.budget", { run_id: runId }),
    ]);
    let conversation = null;
    if (agentSession) {
      conversation = await runtimeCall("agent.conversation", { agent_session: agentSession });
    }
    setTimeline(
      ExecutionTimeline.buildTimeline({ conversation, journal: journal.events, budget }),
      `session ops · ${runId}${agentSession ? ` · ${agentSession}` : ""}`,
    );
  } catch (err) {
    logDiagnostics([{ code: "timeline_pull_failed", msg: err.message }], true);
  }
}

/* ---------- example ---------- */
const EXAMPLE = {
  format: "agentflow.workflow.experimental", format_version: 1, name: "research-tool-writer", root: "flow",
  nodes: [
    { id: "topic", kind: "input", name: "topic", value_type: "string" },
    { id: "brief", kind: "input", name: "brief", value_type: "string" },
    { id: "flow", kind: "sequence", children: ["research", "lookup", "writer"] },
    { id: "research", kind: "agent", component: "research-agent" },
    { id: "lookup", kind: "tool", component: "source-lookup" },
    { id: "writer", kind: "agent", component: "writer-agent" },
  ],
  edges: [
    { from: "topic", from_port: "out", to: "research", to_port: "in" },
    { from: "research", from_port: "out", to: "lookup", to_port: "in" },
    { from: "brief", from_port: "out", to: "research", to_port: "context" },
    { from: "lookup", from_port: "out", to: "writer", to_port: "in" },
    { from: "research", from_port: "out", to: "writer", to_port: "context" },
  ],
  components: [
    { name: "research-agent", version: "sim-1", role: "agent", behavior: "prefix", prefix: "research", assembly_pin: "experimental-sim/research-agent@sim-1", support: "simulated" },
    { name: "source-lookup", version: "sim-1", role: "tool", behavior: "prefix", prefix: "sources", assembly_pin: "experimental-sim/source-lookup@sim-1", support: "simulated" },
    { name: "writer-agent", version: "sim-1", role: "agent", behavior: "join", prefix: "summary", assembly_pin: "experimental-sim/writer-agent@sim-1", support: "simulated" },
  ],
};

/* ---------- wire UI ---------- */
document.querySelectorAll(".chip").forEach((chip) => {
  wirePaletteDrag(chip);
  chip.addEventListener("click", () => {
    // A completed drag already created the node; do not create a second one.
    if (suppressNextChipClick) { suppressNextChipClick = false; return; }
    editorHistory.push();
    const n = makeNode(chip.dataset.kind, chip.dataset);
    state.nodes.push(n);
    selectedId = n.id;
    renderAll();
  });
});
/* Keyboard multi-selection operations. Input fields keep their own keys. */
document.addEventListener("keydown", (ev) => {
  const active = document.activeElement;
  const typing = active && ["INPUT", "TEXTAREA", "SELECT"].includes(active.tagName);
  if (ev.key === "Escape") { clearSelection(); return; }
  if (typing) return;
  if (ev.key === "Delete" || ev.key === "Backspace") { ev.preventDefault(); deleteSelected(); }
  if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "c") copySelection();
  if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "v") {
    ev.preventDefault();
    pasteClipboard();
  }
  if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "z") {
    ev.preventDefault();
    if (ev.shiftKey) editorHistory.redo(); else editorHistory.undo();
  }
  if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "y") {
    ev.preventDefault();
    editorHistory.redo();
  }
});
/* A name edit becomes one history entry on commit (blur/Enter), not one per
 * keystroke; the pre-edit snapshot is taken at focus. */
let nameFocusSnapshot = null;
$("workflow-name").addEventListener("focus", () => { nameFocusSnapshot = editorHistory.snapshot(); });
$("workflow-name").addEventListener("change", (e) => {
  if (nameFocusSnapshot && e.target.value !== state.name) editorHistory.commitSnapshot(nameFocusSnapshot);
  state.name = e.target.value;
  nameFocusSnapshot = null;
  renderCounts();
});
$("validate").addEventListener("click", () => logDiagnostics(precheck(), false));
$("export").addEventListener("click", () => {
  $("json-title").textContent = "导出工作流 JSON";
  $("json-text").value = exportWorkflowJson(); $("json-error").textContent = "";
  $("json-dialog").showModal();
});
$("import").addEventListener("click", () => $("import-file").click());
$("import-file").addEventListener("change", async (e) => {
  try { importWorkflowJson(await e.target.files[0].text()); logDiagnostics(precheck(), false); }
  catch (err) { logDiagnostics([{ code: "workflow_json_rejected", msg: err.message }], false); }
});
$("load-example").addEventListener("click", () => { importWorkflowJson(JSON.stringify(EXAMPLE)); logDiagnostics([], false); });
$("canvas-zoom-out").addEventListener("click", () => setCanvasZoom(viewZoom - 0.1));
$("canvas-zoom-in").addEventListener("click", () => setCanvasZoom(viewZoom + 0.1));
$("canvas-fit").addEventListener("click", () => fitCanvasToView());

/* Round36 application loading lives in product.js and imports the same
   canonical AuthoringProject bundles used by Rust and Chrome acceptance. */
$("clear").addEventListener("click", () => {
  editorHistory.push();
  state.nodes = []; state.edges = []; state.root = null; selectedId = null;
  layout.clear(); collapsedModules.clear(); renderAll();
});
$("add-component").addEventListener("click", () => {
  editorHistory.push();
  const role = state.components.filter((c) => c.role === "agent").length <= state.components.filter((c) => c.role === "tool").length ? "agent" : "tool";
  const name = `new-${role}-${state.components.length + 1}`;
  state.components.push({ name, version: "sim-1", role, behavior: "echo", prefix: "", support: "simulated" });
  renderAll();
});
$("json-close").addEventListener("click", () => $("json-dialog").close());
$("json-apply").addEventListener("click", () => {
  try { importWorkflowJson($("json-text").value); $("json-error").textContent = "已应用"; logDiagnostics(precheck(), false); }
  catch (err) { $("json-error").textContent = err.message; }
});
$("json-download").addEventListener("click", () => {
  const blob = new Blob([$("json-text").value], { type: "application/json" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob); a.download = `${state.name}.workflow.json`; a.click();
});
$("import-record").addEventListener("click", () => $("record-file").click());
$("record-file").addEventListener("change", async (e) => {
  try { renderRunRecord(await e.target.files[0].text()); }
  catch (err) { $("run-record").innerHTML = `<span class="err">[run_record_rejected] ${err.message}</span>`; }
});

/* §7.13 unified timeline filter, search and live pull. */
document.querySelectorAll(".timeline-filter").forEach((button) => {
  button.addEventListener("click", () => {
    timelineFilter = button.dataset.timelineFilter;
    renderTimeline();
  });
});
$("timeline-search").addEventListener("input", (event) => {
  timelineQuery = event.target.value;
  renderTimeline();
});
$("timeline-pull").addEventListener("click", pullTimelineFromSession);

/* ---------- local version snapshots (goal §7.8) ---------- */
function createWorkflowSnapshot() {
  try {
    snapshotSeq += 1;
    const snapshot = WorkflowSnapshots.createSnapshot(currentDocument(), {
      note: $("snapshot-note").value,
      nowMs: Date.now(),
      seq: snapshotSeq,
    });
    workflowSnapshots.push(snapshot);
    $("snapshot-note").value = "";
    renderSnapshots();
    logDiagnostics([], false);
  } catch (err) {
    logDiagnostics([{ code: "snapshot_rejected", msg: err.message }], true);
  }
}

function renderSnapshots() {
  const panel = $("snapshot-list");
  if (!panel || typeof WorkflowSnapshots === "undefined") return;
  const rows = WorkflowSnapshots.listSnapshots(workflowSnapshots);
  if (!rows.length) {
    panel.innerHTML = "<p class='muted'>尚无快照。</p>";
    return;
  }
  panel.innerHTML = rows.map((row) => `
    <div class="snapshot-row" data-snapshot-id="${escapeAttr(row.id)}">
      <div class="snapshot-meta">
        <b>${escapeAttr(row.note || "（无备注）")}</b>
        <small>${escapeAttr(row.created_at)} · ${row.node_count} nodes / ${row.edge_count} edges · ${escapeAttr(row.workflow_name)}</small>
      </div>
      <button class="ghost snapshot-restore" data-snapshot-id="${escapeAttr(row.id)}">恢复</button>
    </div>`).join("");
}

$("snapshot-create").addEventListener("click", createWorkflowSnapshot);
$("snapshot-list").addEventListener("click", (event) => {
  const button = event.target.closest(".snapshot-restore");
  if (!button) return;
  try {
    const document_ = WorkflowSnapshots.restoreSnapshot(workflowSnapshots, button.dataset.snapshotId);
    // Restore is an undoable edit through the normal document binding.
    editorHistory.push();
    applyWorkflow(document_);
    logDiagnostics(precheck(), false);
  } catch (err) {
    logDiagnostics([{ code: "snapshot_restore_failed", msg: err.message }], true);
  }
});
window.addEventListener("resize", renderEdges);
document.addEventListener("scroll", renderEdges, true);

renderAll();

/* ---------- runtime workbench (experimental loopback bridge) ----------
 * The editor only builds request envelopes; the af-bridge process owns the
 * SessionManager and every execution still goes through the sealed reducer
 * path. No business result is ever generated in the browser.
 */
const runtimeState = { baseUrl: "", token: "", sessionId: "editor-session", runId: "editor-run", requestSeq: 0 };

function runtimeLog(title, value, ok = true) {
  const el = document.getElementById("runtime-log");
  if (!el || !el.insertAdjacentHTML) return;
  const line = document.createElement("div");
  line.className = ok ? "runtime-line" : "runtime-line err";
  line.textContent = `# ${title}\n${typeof value === "string" ? value : JSON.stringify(value, null, 2)}`;
  el.prepend(line);
}

async function runtimeCall(op, params = {}) {
  if (!runtimeState.baseUrl) throw new Error("bridge not connected");
  runtimeState.requestSeq += 1;
  const envelope = { request_id: `ui-${runtimeState.requestSeq}`, op, params };
  const response = await fetch(`${runtimeState.baseUrl}/api/session`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${runtimeState.token}`,
    },
    body: JSON.stringify(envelope),
  });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  const decoded = await response.json();
  runtimeLog(op, decoded, decoded.ok !== false);
  if (decoded.ok === false) throw new Error(`${decoded.error.code}: ${decoded.error.message}`);
  return decoded.data;
}

async function bridgeHealth() {
  const response = await fetch(`${runtimeState.baseUrl}/api/health`, {
    headers: { Authorization: `Bearer ${runtimeState.token}` },
  });
  if (!response.ok) throw new Error(`health ${response.status}`);
  return response.json();
}

function currentInputs() {
  const raw = document.getElementById("run-inputs").value.trim();
  return raw ? JSON.parse(raw) : {};
}

const AfRuntime = {
  configure(baseUrl, token) {
    runtimeState.baseUrl = baseUrl.replace(/\/$/, "");
    runtimeState.token = token;
  },
  async health() { return bridgeHealth(); },
  async createSession(sessionId) {
    runtimeState.sessionId = sessionId || runtimeState.sessionId;
    return runtimeCall("session.create", { session_id: runtimeState.sessionId });
  },
  async closeSession() {
    const data = await runtimeCall("session.close", { session_id: runtimeState.sessionId });
    return data;
  },
  async op(op, extra = {}) {
    const params = { session_id: runtimeState.sessionId, ...extra };
    if (op.startsWith("workflow.")) params.document = currentDocument();
    if (op.startsWith("run.")) {
      params.run_id = extra.run_id || runtimeState.runId;
      if (op === "run.prepare") {
        params.document = extra.document || currentDocument();
        params.inputs = extra.inputs || currentInputs();
      }
      if (op === "run.start") params.inputs = extra.inputs || currentInputs();
      if (op === "run.advance") params.max_turns = 1;
    }
    return runtimeCall(op, params);
  },
  loadDocument(jsonText) { importWorkflowJson(jsonText); return currentDocument(); },
  state: runtimeState,
};
globalThis.AfRuntime = AfRuntime;

function wireRuntime() {
  const connect = document.getElementById("bridge-connect");
  if (!connect || !connect.addEventListener) return;
  connect.addEventListener("click", async () => {
    runtimeState.baseUrl = document.getElementById("bridge-url").value.trim().replace(/\/$/, "");
    runtimeState.token = document.getElementById("bridge-token").value.trim();
    runtimeState.sessionId = document.getElementById("session-id").value.trim() || "editor-session";
    runtimeState.runId = document.getElementById("run-id").value.trim() || "editor-run";
    const status = document.getElementById("bridge-status");
    try {
      const health = await AfRuntime.health();
      status.textContent = `connected · ${health.scope}`;
      status.className = "ok";
      runtimeLog("health", health);
    } catch (err) {
      status.textContent = "connection failed";
      status.className = "err";
      runtimeLog("health", err.message, false);
    }
  });
  document.getElementById("session-create").addEventListener("click", () =>
    AfRuntime.createSession(document.getElementById("session-id").value.trim()).catch(() => {}));
  document.getElementById("session-close").addEventListener("click", () =>
    AfRuntime.closeSession().catch(() => {}));
  document.querySelectorAll(".runtime-actions button[data-op]").forEach((button) => {
    button.addEventListener("click", () => AfRuntime.op(button.dataset.op).catch(() => {}));
  });
  document.querySelectorAll(".runtime-actions button[data-view]").forEach((button) => {
    button.addEventListener("click", () => {
      const op = button.dataset.view;
      const params = { session_id: runtimeState.sessionId, run_id: runtimeState.runId };
      if (op === "run.journal") { params.after_seq = 0; params.max_items = 32; }
      if (op === "skill.occurrences") {
        runtimeCall(op, params).then((data) => renderSkillOccurrencesData(data)).catch(() => {});
        return;
      }
      runtimeCall(op, params).catch(() => {});
    });
  });
}
wireRuntime();

/* ---------- reusable modules, history and harness templates ---------- */
refreshHistoryButtons();

$("undo").addEventListener("click", () => editorHistory.undo());
$("redo").addEventListener("click", () => editorHistory.redo());

$("encapsulate").addEventListener("click", async () => {
  if (moduleEdit) {
    logDiagnostics([{ code: "mode_guard", msg: "先应用或放弃模块内部编辑，再封装父级画布节点" }], true);
    return;
  }
  const ids = selectedIds.size ? [...selectedIds] : selectedId ? [selectedId] : [];
  if (!ids.length) {
    logDiagnostics([{ code: "selection_empty", msg: "shift-click to select the nodes to encapsulate" }], true);
    return;
  }
  const moduleId = `module-${seq + 1}`;
  const instanceId = `${moduleId}-inst`;
  let built;
  try {
    built = AfModuleEditor.buildEncapsulation(currentDocument(), ids, {
      id: moduleId,
      version: "1.0.0",
      instanceId,
    });
  } catch (err) {
    logDiagnostics([{ code: "encapsulation_rejected", msg: err.message }], true);
    return;
  }
  // The digest is authoritative: only the Rust session op may seal it.
  try {
    const sealed = await runtimeCall("module.seal", { module: built.moduleDefinition });
    const sealedDocument = AfModuleEditor.attachSealedDigest(
      built.document,
      moduleId,
      "1.0.0",
      sealed.digest,
    );
    commitDocument(sealedDocument);
    logDiagnostics(precheck(), false);
  } catch (err) {
    logDiagnostics([{ code: "module_seal_failed", msg: `${err.message} — connect the bridge to seal modules` }], true);
  }
});

/* Encapsulates the selection into a reusable Skill asset. The whole graph
 * transformation reuses the module encapsulation; the contract wrapper and
 * its authoritative digest come from the `skill.seal` session op. The placed
 * reference is an ordinary module instance pin, so undo/redo, precheck and
 * the compile path are unchanged. */
$("encapsulate-skill").addEventListener("click", async () => {
  if (moduleEdit) {
    logDiagnostics([{ code: "mode_guard", msg: "先应用或放弃模块内部编辑，再封装 Skill" }], true);
    return;
  }
  const ids = selectedIds.size ? [...selectedIds] : selectedId ? [selectedId] : [];
  if (!ids.length) {
    logDiagnostics([{ code: "selection_empty", msg: "shift-click 选择要封装为 Skill 的节点" }], true);
    return;
  }
  const skillId = `skill-${seq + 1}`;
  const skillVersion = ($("skill-version")?.value || "1.0.0").trim();
  const instanceId = `${skillId}-inst`;
  const paramName = ($("skill-param-name")?.value || "").trim();
  const paramDefault = ($("skill-param-default")?.value || "").trim();
  const params = paramName
    ? [{ name: paramName, default: paramDefault }]
    : [];
  let built;
  try {
    built = AfSkillEditor.buildSkillEncapsulation(currentDocument(), ids, {
      id: skillId,
      version: skillVersion,
      instanceId,
      params,
    });
  } catch (err) {
    logDiagnostics([{ code: "skill_encapsulation_rejected", msg: err.message }], true);
    return;
  }
  try {
    // Same dual path as module.seal: the connected same-origin studio session
    // is authoritative; the runtime session is the fallback.
    const studio = window.StudioWorkspace;
    const sealed = studio && typeof studio.session === "function"
      ? await studio.session("skill.seal", { skill: built.skill }, true)
      : await runtimeCall("skill.seal", { skill: built.skill });
    const sealedDocument = AfSkillEditor.attachSealedSkillDigest(
      built.document, skillId, skillVersion, sealed.digest, sealed.module_digest,
    );
    commitDocument(sealedDocument);
    logDiagnostics(precheck(), false);
    logDiagnostics([{ code: "skill_sealed", msg: `${skillId}@${skillVersion} digest=${sealed.digest.slice(0, 12)}…` }], false);
  } catch (err) {
    // Fail closed like the module path: the unsealed skill stays in the
    // document and validate refuses it until a bridge seal succeeds.
    commitDocument(built.document);
    logDiagnostics([{ code: "skill_seal_failed", msg: `${err.message} — 连接 bridge 后重新封装以密封 Skill` }], true);
  }
});

/* ---------- Scratch nested control blocks (goal §7.5) ----------
 * Pure wrapping in existing sequence control nodes: no new opcode, no
 * module boundary, and the normal precheck/undo paths apply unchanged. */
$("scratch-wrap").addEventListener("click", () => {
  if (moduleEdit) {
    logDiagnostics([{ code: "mode_guard", msg: "先应用或放弃模块内部编辑，再嵌套控制块" }], true);
    return;
  }
  const ids = selectedIds.size ? [...selectedIds] : selectedId ? [selectedId] : [];
  if (!ids.length) {
    logDiagnostics([{ code: "selection_empty", msg: "shift-click 选择要嵌套的节点，再使用 Scratch 嵌套" }], true);
    return;
  }
  try {
    const wrapperId = `scratch-${seq + 1}`;
    const result = ScratchBlocks.wrapSelection(currentDocument(), ids, { id: wrapperId });
    commitDocument(result.document);
    selectedIds.clear();
    selectedId = result.wrapper;
    renderAll();
    logDiagnostics(precheck(), false);
  } catch (err) {
    logDiagnostics([{ code: "scratch_wrap_rejected", msg: err.message }], true);
  }
});

$("scratch-unwrap").addEventListener("click", () => {
  if (moduleEdit) {
    logDiagnostics([{ code: "mode_guard", msg: "先应用或放弃模块内部编辑，再解包控制块" }], true);
    return;
  }
  const ids = selectedIds.size ? [...selectedIds] : selectedId ? [selectedId] : [];
  const containers = ids.filter((id) => nodeById(id)?.kind === "sequence");
  if (containers.length !== 1) {
    logDiagnostics([{ code: "scratch_unwrap_rejected", msg: "选中恰好一个 sequence 控制块后再解包" }], true);
    return;
  }
  try {
    const result = ScratchBlocks.unwrapContainer(currentDocument(), containers[0]);
    commitDocument(result.document);
    selectedIds.clear();
    selectedId = result.unwrapped[0] || null;
    renderAll();
    logDiagnostics(precheck(), false);
  } catch (err) {
    logDiagnostics([{ code: "scratch_unwrap_rejected", msg: err.message }], true);
  }
});

/* Instantiates a harness template through the authoritative session op.
 * Shared by the unified asset library; no new runtime contract. */
async function instantiateHarnessTemplate(template) {
  if (moduleEdit) {
    logDiagnostics([{ code: "mode_guard", msg: "先应用或放弃模块内部编辑，再实例化模板" }], true);
    return;
  }
  try {
    const data = await runtimeCall("harness.instantiate", {
      template,
      name: `template-${Date.now()}`,
      rounds: 2,
    });
    commitDocument(data.document);
    logDiagnostics(precheck(), false);
  } catch (err) {
    logDiagnostics([{ code: "template_failed", msg: `${err.message} — connect the bridge to instantiate templates` }], true);
  }
}

/* ---------- unified asset library: filter, search, row actions ---------- */
document.querySelectorAll(".asset-filter").forEach((button) => {
  button.addEventListener("click", () => {
    assetFilter = button.dataset.assetFilter;
    renderAssets();
  });
});
$("asset-search").addEventListener("input", (event) => {
  assetQuery = event.target.value;
  renderAssets();
});
$("asset-library").addEventListener("click", (event) => {
  const button = event.target.closest("button");
  if (!button) return;
  if (button.classList.contains("asset-add-node")) {
    addNodeFromAsset(button.dataset.kind, button.dataset.component);
  } else if (button.classList.contains("asset-harness")) {
    instantiateHarnessTemplate(button.dataset.template);
  } else if (button.classList.contains("asset-add-instance")) {
    try {
      const instanceId = `${button.dataset.module}-inst-${seq + 1}`;
      const result = AfModuleEditor.addModuleInstance(
        currentDocument(), button.dataset.module, instanceId,
      );
      commitDocument(result.document);
    } catch (err) {
      logDiagnostics([{ code: "module_error", msg: err.message }], true);
    }
  } else if (button.classList.contains("asset-reseal")) {
    resealModule(button.dataset.module, button.dataset.version);
  } else if (button.classList.contains("asset-add-skill-instance")) {
    try {
      const instanceId = allocateSkillInstanceId(button.dataset.skill);
      const result = AfSkillEditor.addSkillInstance(
        currentDocument(), button.dataset.skill, instanceId, {}, button.dataset.version,
      );
      commitDocument(result.document);
    } catch (err) {
      logDiagnostics([{ code: "skill_error", msg: err.message }], true);
    }
  }
});

document.getElementById("studio-assemble-canvas")?.addEventListener("click", async () => {
  const graph = window.AfHarnessGraph;
  const studio = window.StudioWorkspace;
  if (!graph || typeof currentDocument !== "function") return;
  const idField = document.getElementById("studio-harness-id");
  const harness = graph.workflowToHarness(currentDocument(), idField ? idField.value.trim() : "");
  window.__studioHarness = harness;
  const jsonBox = document.getElementById("json-text");
  if (jsonBox) jsonBox.value = JSON.stringify(harness, null, 2);
  if (!studio || typeof studio.assembleDocument !== "function") {
    logDiagnostics([{ code: "harness_local", msg: "画布已导出为用户图；连接同源会话后再装配" }], true);
    return;
  }
  try {
    const data = await studio.assembleDocument(harness);
    logDiagnostics([{ code: "harness_assembled", msg: "plan=" + data.plan_digest_hex + " lowering=" + data.lowering }], false);
  } catch (error) {
    logDiagnostics([{ code: "harness_rejected", msg: String(error && error.message) }], true);
  }
});

/* ---------- searchable palette ---------- */
(function wirePaletteFilter() {
  const filter = document.getElementById("palette-filter");
  if (!filter || !filter.addEventListener) return;
  filter.addEventListener("input", () => {
    const needle = filter.value.trim().toLowerCase();
    document.querySelectorAll(".palette-group").forEach((group) => {
      let visible = 0;
      group.querySelectorAll(".chip").forEach((chip) => {
        const match = !needle || chip.textContent.toLowerCase().includes(needle)
          || (chip.dataset.kind || "").toLowerCase().includes(needle);
        chip.style.display = match ? "" : "none";
        if (match) visible += 1;
      });
      group.style.display = visible ? "" : "none";
    });
  });
})();
