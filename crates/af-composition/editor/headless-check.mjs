#!/usr/bin node
/*
 * Headless verification for the static editor. No framework, no npm deps:
 * app.js runs in a vm with stubbed DOM, then this harness drives its real
 * state functions, exports a workflow, runs the actual af-compose CLI against
 * the exported file, and imports the resulting run record.
 */
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { execFileSync, spawn } from "node:child_process";
import vm from "node:vm";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../..");
const bin = join(root, "target/debug/af-compose");
const outDir = "/tmp/af-editor";
mkdirSync(outDir, { recursive: true });

function makeEl() {
  return {
    addEventListener() {}, appendChild() {}, insertAdjacentHTML() {}, showModal() {}, close() {},
    prepend() {}, remove() {},
    querySelector: () => makeEl(), querySelectorAll: () => [],
    classList: { toggle() {}, add() {}, remove() {} },
    innerHTML: "", textContent: "", value: "", style: {}, dataset: {}, files: [],
    getBoundingClientRect: () => ({ left: 0, top: 0, height: 0 }),
  };
}
const ids = {};
const documentStub = {
  getElementById: (id) => ids[id] || (ids[id] = makeEl()),
  querySelector: () => null,
  querySelectorAll: () => [], createElement: () => makeEl(), addEventListener() {},
};
const context = {
  document: documentStub, window: { addEventListener() {} }, console,
  URL: { createObjectURL: () => "blob:stub" }, Blob: class {},
  CSS: { escape: (s) => String(s).replace(/[^a-zA-Z0-9_-]/g, "\\$&") },
};
context.globalThis = context;
vm.createContext(context);
vm.runInContext(readFileSync(join(here, "modules.js"), "utf8"), context);
vm.runInContext(readFileSync(join(here, "skills.js"), "utf8"), context);
vm.runInContext(readFileSync(join(here, "assets.js"), "utf8"), context);
vm.runInContext(readFileSync(join(here, "scratch.js"), "utf8"), context);
vm.runInContext(readFileSync(join(here, "settings.js"), "utf8"), context);
vm.runInContext(readFileSync(join(here, "timeline.js"), "utf8"), context);
vm.runInContext(readFileSync(join(here, "snapshots.js"), "utf8"), context);
const source = readFileSync(join(here, "app.js"), "utf8");
vm.runInContext(source, context);
vm.runInContext(
  "globalThis.__api = { state, makeNode, checkEdge, precheck, importWorkflowJson, exportWorkflowJson, renderRunRecord, EXAMPLE, AfModuleEditor };",
  context,
);
const { state, makeNode, checkEdge, precheck, importWorkflowJson, exportWorkflowJson, renderRunRecord, EXAMPLE, AfModuleEditor } =
  context.__api;

// 1. The bundled example imports clean and passes the editor pre-check.
importWorkflowJson(JSON.stringify(EXAMPLE));
assert.equal(precheck().length, 0, "example should precheck clean");
const initialJson = exportWorkflowJson();
JSON.parse(initialJson); // syntactically valid

// 2. Editor-side negative checks mirror the Rust validator.
const legal = checkEdge({ from: "topic", from_port: "out", to: "lookup", to_port: "context" });
assert.equal(legal.ok, true);
const mismatch = checkEdge({ from: "topic", from_port: "out", to: "flow", to_port: "in" });
assert.equal(mismatch.ok, false);
assert.equal(mismatch.code, "control_has_no_data_port");
const joinBlocked = checkEdge({ from: "flow", from_port: "out", to: "writer", to_port: "in" });
assert.equal(joinBlocked.ok, false);
assert.equal(joinBlocked.code, "control_has_no_data_port");
// A data edge out of a parallel node is the blocked value join.
state.nodes.push({ id: "par", kind: "parallel", branches: ["writer"] });
const parallelJoin = checkEdge({ from: "par", from_port: "out", to: "writer", to_port: "context" });
assert.equal(parallelJoin.ok, false);
assert.equal(parallelJoin.code, "value_join_blocked");
state.nodes = state.nodes.filter((n) => n.id !== "par");

// 3. Build a new node in the editor and attach it to the control tree.
const tool = makeNode("tool");
tool.component = "source-lookup";
state.nodes.push(tool);
const seq = state.nodes.find((n) => n.id === "flow");
seq.children.splice(1, 0, tool.id);
state.edges.push({ from: "research", from_port: "out", to: tool.id, to_port: "in" });
state.edges.push({ from: tool.id, from_port: "out", to: "lookup", to_port: "in" });
// the old direct edge research->lookup would now duplicate inputs on lookup.in
state.edges = state.edges.filter(
  (e) => !(e.from === "research" && e.to === "lookup" && e.to_port === "in"),
);
const pre = precheck();
assert.equal(pre.length, 0, pre.map((e) => `${e.code}: ${e.msg}`).join("; "));

// 4. Export and let the real Rust CLI validate, compile/inspect and run it.
const workflowPath = join(outDir, "editor-created.workflow.json");
const exported = exportWorkflowJson();
writeFileSync(workflowPath, exported);

const validate = execFileSync(bin, ["validate", workflowPath], { encoding: "utf8" });
assert.match(validate, /validated=true/);
const inspect = execFileSync(bin, ["inspect", workflowPath], { encoding: "utf8" });
assert.match(inspect, /compiled=true/);
const recordPath = join(outDir, "editor-run-record.json");
const runs = execFileSync(
  bin,
  ["runs", workflowPath, "--input", "topic=tide", "--input", "brief=note", "--id", "editor-run-1", "--export", recordPath],
  { encoding: "utf8" },
);
assert.match(runs, /terminal=succeeded/);
assert.match(runs, /replay_handler_calls=0/);
assert.match(runs, /budget_violations=none/);

// 5. Re-import the CLI-produced run record into the editor's result panel.
const recordText = readFileSync(recordPath, "utf8");
const record = JSON.parse(recordText);
assert.equal(record.cross_process_restore, false);
renderRunRecord(recordText);
assert.match(ids["run-record"].innerHTML, /editor-run-1/);
assert.match(ids["run-record"].innerHTML, /RunStarted/);

// 6. Round-trip stability: re-import the exported workflow and re-export.
importWorkflowJson(exported);
assert.equal(exportWorkflowJson(), exported);
assert.equal(precheck().length, 0);

// 6a. Undo/redo history over document snapshots.
const history = AfModuleEditor.createEditHistory(JSON.parse(exported));
const mutated = JSON.parse(exported);
mutated.name = "renamed";
history.push(mutated);
assert.equal(history.canUndo(), true);
assert.equal(history.current().name, "renamed");
assert.equal(history.undo().name, "research-tool-writer");
assert.equal(history.redo().name, "renamed");

// 6b. Encapsulate a closed subgraph (lookup + writer under the flow sequence)
//     into a reusable module with typed boundary ports.
const beforeDoc = JSON.parse(exported);
const built = AfModuleEditor.buildEncapsulation(beforeDoc, ["lookup", "writer"], {
  id: "lookup-writer",
  version: "1.0.0",
  instanceId: "lw-inst",
});
assert.equal(built.moduleDefinition.format, "agentflow.module.experimental");
assert.equal(built.moduleDefinition.body.nodes.length >= 2, true);
assert.ok(built.moduleDefinition.inputs.length >= 1, "crossing edges create input ports");
assert.equal(
  JSON.stringify([...built.moduleDefinition.capabilities].sort()),
  JSON.stringify(["source-lookup", "writer-agent"]),
);
const instance = built.document.nodes.find((n) => n.id === "lw-inst");
assert.equal(instance.kind, "module");
assert.equal(instance.module, "lookup-writer");
// The original selected nodes are gone from the top graph.
assert.equal(built.document.nodes.some((n) => n.id === "writer"), false);
// The control parent now references the instance instead of the selection.
const flow = built.document.nodes.find((n) => n.id === "flow");
assert.ok(flow.children.includes("lw-inst"));
// Encapsulation rejects non-closed selections and unsafe ids.
assert.throws(() => AfModuleEditor.buildEncapsulation(beforeDoc, ["flow"], {
  id: "bad", version: "1.0.0", instanceId: "bad-inst",
}), /control child/);
assert.throws(() => AfModuleEditor.buildEncapsulation(beforeDoc, ["lookup"], {
  id: "../escape", version: "1.0.0", instanceId: "x-inst",
}), /unsafe module id/);

// 6c. A second instance of the same module is registered through the library.
const withSecond = AfModuleEditor.addModuleInstance(built.document, "lookup-writer", "lw-inst-2");
assert.equal(withSecond.document.nodes.filter((n) => n.kind === "module").length, 2);
assert.throws(() => AfModuleEditor.addModuleInstance(built.document, "missing", "x"), /unknown module/);
assert.equal(AfModuleEditor.moduleLibrary(built.document)[0].id, "lookup-writer");

// 6d. Occurrence highlights are derived from a run record without name guessing.
const highlights = AfModuleEditor.occurrenceHighlights({
  invocations: [
    { node_id: "research", outcome: "succeeded" },
    { node_id: "lookup", outcome: "failed" },
  ],
  instances: [],
});
assert.equal(highlights.research, "succeeded");
assert.equal(highlights.lookup, "failed");

// 6e. Seal the encapsulated module through the authoritative CLI-equivalent
//     bridge op later; until then an empty digest is rejected by the CLI.
const sealedPath = join(outDir, "editor-module.workflow.json");
writeFileSync(sealedPath, JSON.stringify(built.document, null, 2));
let rejected = true;
try {
  execFileSync(bin, ["validate", sealedPath], { encoding: "utf8", stdio: "pipe" });
  rejected = false;
} catch (error) {
  assert.match(String(error.stderr || error), /module_version_replaced|pin|digest/);
}
assert.equal(rejected, true, "unsealed module must not validate");

// 6f. Module body editing: extract, edit, apply with seal invalidation.
const bodyDoc = AfModuleEditor.moduleBodyAsDocument(built.document, "lookup-writer", "1.0.0");
assert.equal(bodyDoc.root, "mod-root");
assert.ok(bodyDoc.nodes.some((n) => n.id === "lookup"));
assert.ok(bodyDoc.components.some((c) => c.name === "source-lookup"),
  "body editing reuses the parent component catalog");
const modRoot = bodyDoc.nodes.find((n) => n.id === "mod-root");
assert.ok(Array.isArray(modRoot.children) && modRoot.children.length === 2);
// A structural but boundary-preserving edit: reverse the control child order.
modRoot.children = [...modRoot.children].reverse();
const edited = AfModuleEditor.editModuleBody(
  built.document, "lookup-writer", "1.0.0", bodyDoc,
);
const editedDef = edited.document.modules.find((m) => m.id === "lookup-writer");
const editedInstance = edited.document.nodes.find((n) => n.id === "lw-inst");
assert.equal(editedDef.digest, "", "the edited definition loses its seal");
assert.equal(editedInstance.digest, "", "every instance loses its stale seal");
assert.equal(editedDef.body.root, "mod-root");
assert.equal(editedDef.capabilities.length, 2, "capabilities recomputed from body content");
// The input document is never mutated.
const untouchedDef = built.document.modules.find((m) => m.id === "lookup-writer");
assert.equal(untouchedDef.body.nodes.find((n) => n.id === "mod-root").children[0], "lookup");
const unsealed = AfModuleEditor.unsealedModules(edited.document);
assert.ok(unsealed.some((row) => row.id === "lookup-writer" && /digest empty/.test(row.reason)));
// A document whose instance pins a different digest than its definition
// reports a per-instance stale-seal row.
const staleDoc = JSON.parse(JSON.stringify(edited.document));
staleDoc.modules[0].digest = "a".repeat(64);
const staleRows = AfModuleEditor.unsealedModules(staleDoc);
assert.ok(staleRows.some((row) => /stale digest/.test(row.reason)));

// 6g. Body editing fail-closed negatives.
const tampered = AfModuleEditor.moduleBodyAsDocument(built.document, "lookup-writer", "1.0.0");
const boundaryId = tampered.nodes.find((n) => n.kind === "input" && n.id.startsWith("boundary-")).id;
tampered.nodes = tampered.nodes.filter((n) => n.id !== boundaryId);
tampered.edges = tampered.edges.filter((e) => e.from !== boundaryId && e.to !== boundaryId);
assert.throws(
  () => AfModuleEditor.editModuleBody(built.document, "lookup-writer", "1.0.0", tampered),
  /boundary ports are immutable/,
);
const nested = AfModuleEditor.moduleBodyAsDocument(built.document, "lookup-writer", "1.0.0");
nested.nodes.push({ id: "nested-inst", kind: "module", module: "other", version: "1.0.0", digest: "" });
assert.throws(
  () => AfModuleEditor.editModuleBody(built.document, "lookup-writer", "1.0.0", nested),
  /nested module instances/,
);
const dangling = AfModuleEditor.moduleBodyAsDocument(built.document, "lookup-writer", "1.0.0");
dangling.edges.push({ from: "lookup", from_port: "out", to: "ghost", to_port: "in" });
assert.throws(
  () => AfModuleEditor.editModuleBody(built.document, "lookup-writer", "1.0.0", dangling),
  /edge endpoint/,
);
assert.throws(
  () => AfModuleEditor.editModuleBody(built.document, "missing-module", "1.0.0", bodyDoc),
  /unknown module/,
);
const duplicate = AfModuleEditor.moduleBodyAsDocument(built.document, "lookup-writer", "1.0.0");
duplicate.nodes.push({ ...duplicate.nodes[0] });
assert.throws(
  () => AfModuleEditor.editModuleBody(built.document, "lookup-writer", "1.0.0", duplicate),
  /duplicate or empty body node id/,
);

// 6h. Unified asset library: one aggregated, filterable, searchable view of
//     the four asset classes over one document.
const AssetLibrary = context.AssetLibrary;
assert.ok(AssetLibrary, "AssetLibrary global is exported");
assert.equal(JSON.stringify(AssetLibrary.ASSET_TYPES),
  JSON.stringify(["component", "harness", "module", "skill", "agent", "profile", "collaboration"]));
const sealedForAssets = AfModuleEditor.attachSealedDigest(
  built.document, "lookup-writer", "1.0.0", "a".repeat(64),
);
const assetRows = AssetLibrary.collectAssets(sealedForAssets);
const countByType = (type) => assetRows.filter((row) => row.type === type).length;
assert.equal(countByType("harness"), 5, "all five harness templates are listed");
assert.equal(countByType("module"), 1, "the encapsulated module is one module asset");
assert.ok(assetRows.some((row) => row.type === "module" && row.badges.includes("sealed")));
// Document components split by role: agent-role components become agent
// assets, tool-role components become component assets.
const componentRows = assetRows.filter((row) => row.type === "component");
assert.ok(componentRows.every((row) => row.meta.kind === "tool"));
const agentRows = assetRows.filter((row) => row.type === "agent");
assert.ok(agentRows.length >= 1 && agentRows.every((row) => row.meta.kind === "agent"));
// A module row carries the actions and identity the panel reuses.
const moduleRow = assetRows.find((row) => row.type === "module");
assert.equal(moduleRow.action, "module-actions");
assert.equal(moduleRow.meta.module, "lookup-writer");
assert.equal(moduleRow.meta.sealed, true);
// Category filtering: "all" and each fixed category; unknown fails closed.
assert.equal(AssetLibrary.filterAssets(assetRows, "all", "").length, assetRows.length);
assert.equal(AssetLibrary.filterAssets(assetRows, "harness", "").length, 5);
assert.throws(() => AssetLibrary.filterAssets(assetRows, "nonsense", ""), /unknown asset category/);
// Free-text search matches title, subtitle, badge and meta text.
assert.ok(AssetLibrary.filterAssets(assetRows, "all", "lookup-writer").some((r) => r.type === "module"));
assert.equal(AssetLibrary.filterAssets(assetRows, "harness", "react").length, 1);
assert.equal(AssetLibrary.filterAssets(assetRows, "all", "no-such-asset-xyz").length, 0);
assert.equal(AssetLibrary.filterAssets(assetRows, "module", "sealed").length, 1);
// Counts feed the filter chips.
const counts = AssetLibrary.assetCounts(assetRows);
assert.equal(counts.all, assetRows.length);
assert.equal(counts.module, 1);
// Empty/missing document sections never throw.
const emptyRows = AssetLibrary.collectAssets({ components: [], modules: [] });
assert.equal(emptyRows.filter((r) => r.type === "harness").length, 5);
assert.equal(AssetLibrary.filterAssets(emptyRows, "module", "").length, 0);

// 6i. Scratch-style nested control blocks: pure wrapping in existing
//     sequence kinds with full rewind, fail-closed negatives and CLI
//     acceptance through the unchanged validator.
const Scratch = context.ScratchBlocks;
assert.ok(Scratch, "ScratchBlocks global is exported");
assert.equal(Scratch.WRAPPER_KIND, "sequence");
const scratchBase = JSON.parse(JSON.stringify(EXAMPLE));
const baseFlow = scratchBase.nodes.find((n) => n.id === "flow");
assert.equal(JSON.stringify(baseFlow.children), JSON.stringify(["research", "lookup", "writer"]));
const edgeCountBefore = scratchBase.edges.length;

// Wrap two siblings in one scratch container.
const wrapped = Scratch.wrapSelection(scratchBase, ["lookup", "writer"], { id: "scratch-1" });
const wDoc = wrapped.document;
const wNode = wDoc.nodes.find((n) => n.id === "scratch-1");
assert.equal(wNode.kind, "sequence");
assert.equal(JSON.stringify(wNode.children), JSON.stringify(["lookup", "writer"]));
assert.equal(
  JSON.stringify(wDoc.nodes.find((n) => n.id === "flow").children),
  JSON.stringify(["research", "scratch-1"]),
);
assert.equal(wDoc.root, "flow", "the wrapper is not the root");
assert.equal(wDoc.edges.length, edgeCountBefore, "data edges are untouched");
// The source document is never mutated.
assert.equal(
  JSON.stringify(scratchBase.nodes.find((n) => n.id === "flow").children),
  JSON.stringify(["research", "lookup", "writer"]),
);

// The existing editor precheck accepts the wrapped graph.
importWorkflowJson(JSON.stringify(wDoc));
assert.equal(precheck().length, 0, `precheck rejects wrapper: ${JSON.stringify(precheck())}`);

// Nesting: wrap the remaining sibling together with the whole closed
// subtree of the first container (its children stay inside it).
const scratchNested = Scratch.wrapSelection(
  wDoc, ["research", "scratch-1", "lookup", "writer"], { id: "scratch-2" },
).document;
assert.equal(
  JSON.stringify(scratchNested.nodes.find((n) => n.id === "scratch-2").children),
  JSON.stringify(["research", "scratch-1"]),
);
assert.equal(
  JSON.stringify(scratchNested.nodes.find((n) => n.id === "flow").children),
  JSON.stringify(["scratch-2"]),
);
// Unwind both layers; the document must return byte-identical content.
const scratchUnwrapped1 = Scratch.unwrapContainer(scratchNested, "scratch-2").document;
const scratchUnwrapped2 = Scratch.unwrapContainer(scratchUnwrapped1, "scratch-1").document;
assert.equal(JSON.stringify(scratchUnwrapped2), JSON.stringify(scratchBase));

// Wrapping the whole closed control subtree replaces the document root.
const rootWrap = Scratch.wrapSelection(
  scratchBase, ["flow", "research", "lookup", "writer"], { id: "scratch-root" },
).document;
assert.equal(rootWrap.root, "scratch-root");
assert.equal(
  JSON.stringify(rootWrap.nodes.find((n) => n.id === "scratch-root").children),
  JSON.stringify(["flow"]),
);
assert.equal(Scratch.unwrapContainer(rootWrap, "scratch-root").document.root, "flow");

// Fail-closed negatives.
assert.throws(() => Scratch.wrapSelection(scratchBase, [], { id: "scratch-x" }), /non-empty/);
assert.throws(() => Scratch.wrapSelection(scratchBase, ["ghost"], { id: "scratch-x" }), /unknown node/);
assert.throws(() => Scratch.wrapSelection(scratchBase, ["flow"], { id: "../bad" }), /unsafe/);
assert.throws(() => Scratch.wrapSelection(scratchBase, ["flow"], { id: "research" }), /already exists/);
assert.throws(() => Scratch.wrapSelection(scratchBase, ["flow"], { id: "scratch-x" }),
  /must be selected with its parent|control child/);
assert.throws(() => Scratch.wrapSelection(scratchBase, ["topic"], { id: "scratch-x" }),
  /cannot wrap node kind input/);
assert.throws(
  () => Scratch.wrapSelection(scratchBase, ["research", "flow"], { id: "scratch-x" }),
  /control child|control parent/,
);
assert.throws(() => Scratch.unwrapContainer(scratchBase, "research"), /not a sequence container/);
assert.throws(() => Scratch.unwrapContainer(scratchBase, "ghost"), /unknown container/);

// The unchanged Rust validator and compiler accept a scratch-wrapped
// workflow, proving no new runtime contract is involved.
const cliDoc = Scratch.wrapSelection(scratchBase, ["lookup", "writer"], { id: "scratch-cli" }).document;
const scratchPath = join(outDir, "scratch-wrapped.workflow.json");
writeFileSync(scratchPath, JSON.stringify(cliDoc, null, 2));
const scratchValidate = execFileSync(bin, ["validate", scratchPath], { encoding: "utf8" });
assert.match(scratchValidate, /validated=true/);
const scratchInspect = execFileSync(bin, ["inspect", scratchPath], { encoding: "utf8" });
assert.match(scratchInspect, /compiled=true/);

// 6j. Unified node settings (goal §7.7): budgets, adapter binding,
//     tool_catalog and failure pin over existing document fields.
const Settings = context.NodeSettings;
assert.ok(Settings, "NodeSettings global is exported");
assert.equal(Settings.BUDGET_DIMENSIONS.length, 8, "all eight budget dimensions");
const settingsDoc = JSON.parse(JSON.stringify(EXAMPLE));
settingsDoc.budgets = {};

// Budget envelope: set, unset, non-integer rejection, unknown dimension.
const b1 = Settings.setBudgetDimension(settingsDoc.budgets, "tool_calls", "3");
assert.equal(b1.tool_calls, 3);
const b2 = Settings.setBudgetDimension(b1, "tool_calls", "  ");
assert.equal(b2.tool_calls, undefined, "blank input removes the bound");
assert.throws(() => Settings.setBudgetDimension(b1, "tool_calls", "-1"), /non-negative/);
assert.throws(() => Settings.setBudgetDimension(b1, "tool_calls", "2.5"), /non-negative/);
assert.throws(() => Settings.setBudgetDimension(b1, "ghost_dim", "1"), /unknown budget/);
assert.equal(Settings.validateBudgets({ model_calls: 2 }).length, 0);
assert.ok(Settings.validateBudgets({ ghost: 1 })[0].includes("unknown"));
assert.ok(Settings.validateBudgets({ tool_calls: -1 })[0].includes("non-negative"));
assert.ok(Settings.validateBudgets([])[0].includes("must be an object"));

// Adapter binding: component fields shared by every bound node.
const agentNode = settingsDoc.nodes.find((n) => n.kind === "agent");
const componentName = Settings.boundComponent(settingsDoc, agentNode).name;
const adapted = Settings.setAdapterField(settingsDoc, componentName, "behavior", "join");
assert.equal(adapted.components.find((c) => c.name === componentName).behavior, "join");
assert.throws(() => Settings.setAdapterField(settingsDoc, componentName, "support", "production"),
  /simulated/);
assert.throws(() => Settings.setAdapterField(settingsDoc, "ghost", "prefix", "x"), /unknown component/);
assert.throws(() => Settings.setAdapterField(settingsDoc, componentName, "tool_catalog", []),
  /unsupported adapter field/);
// The input document is never mutated.
assert.equal(
  settingsDoc.components.find((c) => c.name === componentName).behavior,
  EXAMPLE.components.find((c) => c.name === componentName).behavior,
);

// Tool catalog: trimmed, de-duplicated, type-checked.
const catalogDoc = Settings.setToolCatalog(settingsDoc, componentName,
  [" search ", "search", "lookup", ""]);
assert.equal(
  JSON.stringify(catalogDoc.components.find((c) => c.name === componentName).tool_catalog),
  JSON.stringify(["search", "lookup"]),
);
assert.equal(JSON.stringify(Settings.parseToolCatalogText("a, b\nc, a")),
  JSON.stringify(["a", "b", "c"]));
assert.throws(() => Settings.setToolCatalog(settingsDoc, componentName, "not-array"), /array of strings/);

// Failure pin: 64 lowercase hex only, matching precheck/CLI.
const validPin = {
  specification_id: "agentflow.test.semantic@1",
  type_name: "User",
  digest_hex: "a".repeat(64),
};
assert.equal(Settings.validateFailurePin(validPin).length, 0);
assert.ok(Settings.validateFailurePin({ ...validPin, digest_hex: "zzz" })[0].includes("64"));
assert.ok(Settings.validateFailurePin({ ...validPin, type_name: "" })[0].includes("type_name"));
assert.ok(Settings.validateFailurePin(null)[0].includes("required"));

// Section descriptors drive the unified inspector layout.
const sections = Settings.nodeSettingsSections(settingsDoc, agentNode)
  .map((section) => section.id);
assert.equal(JSON.stringify(sections),
  JSON.stringify(["params", "adapter", "tool_catalog", "budgets"]));
const handleNode = {
  id: "h1", kind: "handle", child: "c1", handler: "c2",
  failure: { ...validPin, digest_hex: "bad" },
};
const handleSections = Settings.nodeSettingsSections(settingsDoc, handleNode)
  .map((section) => section.id);
assert.equal(JSON.stringify(handleSections),
  JSON.stringify(["params", "failure", "budgets"]));
assert.equal(
  Settings.nodeSettingsSections(settingsDoc, handleNode).find((s) => s.id === "failure").digestValid,
  false,
);

// The authoritative CLI accepts a document carrying edited budgets and a
// tool catalog, proving no new runtime contract is involved.
const settingsExport = JSON.parse(JSON.stringify(settingsDoc));
settingsExport.budgets = { model_calls: 4, tool_calls: 6, invocations: 10 };
const reactLike = settingsExport.components.find((c) => c.role === "tool");
const withCatalog = Settings.setToolCatalog(settingsExport, reactLike.name, ["search", "lookup"]);
const settingsPath = join(outDir, "settings.workflow.json");
writeFileSync(settingsPath, JSON.stringify(withCatalog, null, 2));
assert.match(execFileSync(bin, ["validate", settingsPath], { encoding: "utf8" }), /validated=true/);
assert.match(execFileSync(bin, ["inspect", settingsPath], { encoding: "utf8" }), /compiled=true/);
// A bad budget and a bad failure digest are both rejected by the CLI.
const badBudget = JSON.parse(JSON.stringify(withCatalog));
badBudget.budgets.tool_calls = -1;
const badBudgetPath = join(outDir, "settings-bad-budget.workflow.json");
writeFileSync(badBudgetPath, JSON.stringify(badBudget, null, 2));
assert.throws(() => execFileSync(bin, ["validate", badBudgetPath], { encoding: "utf8", stdio: "pipe" }),
  /budget/);

// 6k. Unified execution timeline (goal §7.13): normalization of the four
//     evidence classes over existing run-record and session-op shapes.
const Timeline = context.ExecutionTimeline;
assert.ok(Timeline, "ExecutionTimeline global is exported");
assert.equal(JSON.stringify(Timeline.TIMELINE_TYPES),
  JSON.stringify(["conversation", "action", "observation", "journal", "budget"]));
// Envelope grammar: actions/observations classified, plain text preserved.
assert.equal(Timeline.parseEnvelope("action=tool&tool=search&args=tide").kind, "action");
assert.equal(Timeline.parseEnvelope("action=final&answer=done").action, "final");
assert.equal(Timeline.parseEnvelope("action=unknown&reason=bad").reason, "bad");
assert.equal(Timeline.parseEnvelope("obs=search:42 results").kind, "observation");
assert.equal(Timeline.parseEnvelope("hello world"), null);

const timelineSources = {
  conversation: {
    messages: [
      { seq: 1, role: "user", content: "research tides", origin: "input:1" },
      { seq: 2, role: "model", content: "action=tool&tool=search&args=tides", origin: "run:2" },
      { seq: 3, role: "tool", content: "obs=search:found 3 sources", origin: "run:3" },
      { seq: 4, role: "model", content: "action=final&answer=summary", origin: "run:4" },
    ],
  },
  journal: [
    { seq: 1, event: "RunStarted" },
    { seq: 2, event: "TaskAttemptStarted" },
    { seq: 3, event: "TaskAttemptCompleted" },
  ],
  budget: {
    observation: { model_calls: 2, tool_calls: 1, invocations: 3 },
    refusals: [],
  },
};
const timeline = Timeline.buildTimeline(timelineSources);
const timelineCountsAll = Timeline.timelineCounts(timeline);
assert.equal(timelineCountsAll.all, 8, "4 conversation-derived + 3 journal + 1 budget snapshot");
assert.equal(timelineCountsAll.action, 2, "tool + final actions");
assert.equal(timelineCountsAll.observation, 1);
assert.equal(timelineCountsAll.journal, 3);
assert.equal(timelineCountsAll.conversation, 1, "only the plain user message stays a conversation entry");
assert.equal(timelineCountsAll.budget, 1);
// Entries carry their source and are ordered by seq with stable ranks.
assert.ok(timeline[0].type === "budget" && timeline[0].seq === 0);
assert.equal(
  JSON.stringify(timeline.filter((e) => e.source === "conversation").map((e) => e.type)),
  JSON.stringify(["conversation", "action", "observation", "action"]),
);
// Filters and search, including the unknown-type fail-closed rule.
assert.equal(Timeline.filterTimeline(timeline, "action", "").length, 2);
assert.equal(Timeline.filterTimeline(timeline, "all", "search").length, 3);
assert.throws(() => Timeline.filterTimeline(timeline, "ghost", ""), /unknown timeline type/);
assert.equal(Timeline.filterTimeline(timeline, "budget", "").length, 1);

// run-record shape (journal + invocations + outputs + refusals) normalizes too.
const recordTimeline = Timeline.buildTimeline({
  runRecord: {
    journal: [{ seq: 1, event: "RunStarted" }, { seq: 2, event: "RunSucceeded" }],
    invocations: [
      { node_id: "a1", component: "echo-tool", role: "tool", attempt: 1, outcome: "succeeded" },
    ],
    outputs: [{ node_id: "w1", value: "answer" }],
    budget_limits: { tool_calls: 5 },
    budget_refusals: [{ seq: 2, node_id: "a1", component: "echo-tool", role: "tool", budget: "tool_calls", stage: "pre_dispatch", limit: 0, observed: 1 }],
  },
});
const recordCounts = Timeline.timelineCounts(recordTimeline);
assert.equal(recordCounts.journal, 2);
assert.equal(recordCounts.action, 1, "invocation becomes an action entry");
assert.equal(recordCounts.observation, 1, "output becomes an observation entry");
assert.equal(recordCounts.budget, 2, "snapshot plus one refusal");
assert.ok(recordTimeline.some((e) => e.badge === "refusal"));
// Source documents are never mutated.
assert.equal(timelineSources.conversation.messages.length, 4);

// 6l. Local version snapshots (goal §7.8): timestamped read-only document
//     copies with notes, listing and a restore path over the normal import
//     fields — no new runtime contract.
const Snapshots = context.WorkflowSnapshots;
assert.ok(Snapshots, "WorkflowSnapshots global is exported");
assert.equal(Snapshots.SNAPSHOT_FORMAT, "agentflow.snapshot.experimental");
const t0 = Date.UTC(2026, 10, 27, 10, 0, 0);
const snapshotDoc = JSON.parse(JSON.stringify(EXAMPLE));
const snap1 = Snapshots.createSnapshot(snapshotDoc, { nowMs: t0, seq: 1, note: "baseline" });
const snap2 = Snapshots.createSnapshot(
  { ...JSON.parse(JSON.stringify(EXAMPLE)), name: "renamed-workflow" },
  { nowMs: t0 + 60_000, seq: 2, note: "rename" },
);
assert.equal(snap1.format, "agentflow.snapshot.experimental");
assert.equal(snap1.workflow_name, EXAMPLE.name);
assert.equal(snap1.node_count, EXAMPLE.nodes.length);
assert.equal(snap1.edge_count, EXAMPLE.edges.length);
assert.equal(snap1.note, "baseline");
assert.ok(/^snap-2026-11-27T10-00-00-000Z-1$/.test(snap1.id));
assert.equal(snap1.created_at, "2026-11-27T10:00:00.000Z");

// Read-only list view: newest first, no document payloads.
const list = Snapshots.listSnapshots([snap1, snap2]);
assert.equal(list.length, 2);
assert.equal(list[0].id, snap2.id, "newest snapshot first");
assert.equal(list[0].document, undefined, "list rows must not embed documents");

// Restore returns an independent document clone.
const restored = Snapshots.restoreSnapshot([snap1, snap2], snap1.id);
assert.equal(restored.name, EXAMPLE.name);
restored.name = "tampered";
assert.equal(snap1.document.name, EXAMPLE.name, "snapshot payload stays immutable");
assert.throws(() => Snapshots.restoreSnapshot([snap1], "ghost"), /unknown snapshot/);

// Snapshot envelope re-validates for file import/export round-trips.
assert.equal(Snapshots.validateSnapshot(snap1), true);
assert.throws(() => Snapshots.validateSnapshot({ ...snap1, format: "other" }), /snapshot format/);
assert.throws(() => Snapshots.validateSnapshot({ ...snap1, created_at: "not-a-date" }), /timestamp/);
assert.throws(() => Snapshots.validateSnapshot({ ...snap1, document: { format: "other" } }), /workflow/);
const snapshotFile = JSON.parse(Snapshots.snapshotFile(snap2));
assert.equal(Snapshots.validateSnapshot(snapshotFile), true, "exported file re-imports");

// Fail-closed creation inputs.
assert.throws(() => Snapshots.createSnapshot({ format: "other" }, { nowMs: t0 }), /workflow/);
assert.throws(() => Snapshots.createSnapshot(snapshotDoc, { nowMs: -1 }), /timestamp|nowMs/);
assert.throws(() => Snapshots.createSnapshot(snapshotDoc, { nowMs: t0, seq: -2 }), /sequence/);
// The source document is never mutated by snapshot creation.
assert.equal(snapshotDoc.name, EXAMPLE.name);
// A restored snapshot still validates through the unchanged CLI contract.
const restoredPath = join(outDir, "snapshot-restored.workflow.json");
writeFileSync(restoredPath, JSON.stringify(restored, null, 2));
assert.match(execFileSync(bin, ["validate", restoredPath], { encoding: "utf8" }), /validated=true/);
assert.match(execFileSync(bin, ["inspect", restoredPath], { encoding: "utf8" }), /compiled=true/);

// 7. Runtime workbench: spawn the real af-bridge and drive the editor's own
//    AfRuntime API over HTTP, including handler-free replay and a pre-dispatch
//    budget refusal.
const bridgeBin = join(root, "target/debug/af-bridge");
const bridgeToken = "headless-secret";
const bridge = spawn(bridgeBin, ["--port", "0", "--token", bridgeToken], { stdio: ["ignore", "pipe", "pipe"] });
let bridgeUrl = "";
try {
  bridgeUrl = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("bridge did not start")), 10000);
    bridge.stdout.once("data", (chunk) => {
      clearTimeout(timer);
      const line = chunk.toString().split("\n").find((l) => l.startsWith("bridge_ready="));
      resolve(line.replace("bridge_ready=", "").trim());
    });
    bridge.stderr.on("data", (chunk) => reject(new Error(chunk.toString())));
  });

  const runtimeContext = {
    document: documentStub, window: { addEventListener() {} }, console,
    URL: { createObjectURL: () => "blob:stub" }, Blob: class {},
    CSS: { escape: (s) => String(s).replace(/[^a-zA-Z0-9_-]/g, "\\$&") },
    fetch: globalThis.fetch,
  };
  runtimeContext.globalThis = runtimeContext;
  vm.createContext(runtimeContext);
  vm.runInContext(readFileSync(join(here, "modules.js"), "utf8"), runtimeContext);
  vm.runInContext(readFileSync(join(here, "skills.js"), "utf8"), runtimeContext);
  vm.runInContext(readFileSync(join(here, "assets.js"), "utf8"), runtimeContext);
  vm.runInContext(readFileSync(join(here, "scratch.js"), "utf8"), runtimeContext);
  vm.runInContext(readFileSync(join(here, "settings.js"), "utf8"), runtimeContext);
  vm.runInContext(readFileSync(join(here, "timeline.js"), "utf8"), runtimeContext);
  vm.runInContext(readFileSync(join(here, "snapshots.js"), "utf8"), runtimeContext);
  vm.runInContext(source, runtimeContext);
  const runtime = runtimeContext.AfRuntime;
  assert.ok(runtime, "AfRuntime must be exposed");

  runtime.configure(bridgeUrl, bridgeToken);
  const health = await runtime.health();
  assert.equal(health.status, "ok");
  await runtime.createSession("headless-session");
  // The runtime VM starts from default state; load the workflow built above.
  runtime.loadDocument(exported);
  const validate = await runtime.op("workflow.validate");
  assert.equal(validate.valid, true);
  const prepared = await runtime.op("run.prepare", {
    run_id: "headless-run",
    inputs: { topic: "tide", brief: "note" },
  });
  assert.equal(prepared.status, "prepared");
  const started = await runtime.op("run.start", { run_id: "headless-run" });
  assert.equal(started.terminal, "succeeded");
  const replay = await runtime.op("run.replay_existing", { run_id: "headless-run" });
  assert.equal(replay.handler_calls, 0);
  assert.equal(replay.matches, true);
  const list = await runtime.op("run.list", {});
  assert.equal(list.runs.length, 1);

  // Budget refusal through the same HTTP surface.
  const budgetDoc = JSON.parse(exported);
  budgetDoc.budgets = { tool_calls: 0 };
  runtime.loadDocument(JSON.stringify(budgetDoc));
  await runtime.op("run.prepare", {
    run_id: "headless-budget",
    inputs: { topic: "tide", brief: "note" },
  });
  const refused = await runtime.op("run.start", { run_id: "headless-budget" });
  assert.equal(refused.terminal, "failed");
  const budget = await runtime.op("run.budget", { run_id: "headless-budget" });
  assert.equal(budget.refusals.length, 1);
  assert.equal(budget.refusals[0].budget, "tool_calls");
  assert.equal(budget.refusals[0].stage, "pre_dispatch");

  // §7.13 unified timeline assembled purely from existing read-only ops:
  // run.journal + run.budget over the real bridge, normalized client-side.
  const liveJournal = await runtime.op("run.journal", { run_id: "headless-run" });
  const liveBudget = await runtime.op("run.budget", { run_id: "headless-run" });
  const liveTimeline = Timeline.buildTimeline({
    journal: liveJournal.events, budget: liveBudget,
  });
  const liveCounts = Timeline.timelineCounts(liveTimeline);
  assert.ok(liveCounts.journal >= 1, "real journal events reach the timeline");
  assert.equal(liveCounts.budget, 1, "budget observation snapshot");
  const refusedTimeline = Timeline.buildTimeline({
    journal: liveJournal.events, budget,
  });
  assert.ok(Timeline.timelineCounts(refusedTimeline).budget >= 2,
    "refusal becomes its own budget entry");
  assert.ok(refusedTimeline.some((entry) => entry.badge === "refusal"));
  assert.equal(
    Timeline.filterTimeline(refusedTimeline, "budget", "").every((e) => e.type === "budget"),
    true,
  );

  // Token guard: a request without the bearer token is rejected.
  const unauthenticated = await fetch(`${bridgeUrl}/api/session`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ request_id: "x", op: "ping", params: {} }),
  });
  assert.equal(unauthenticated.status, 401);

  // Module sealing through the authoritative session op, then validation
  // of the editor-encapsulated document over the same HTTP surface.
  const sealed = await runtime.op("module.seal", {
    session_id: "headless-session",
    module: built.moduleDefinition,
  });
  assert.equal(sealed.digest.length, 64);
  assert.equal(sealed.id, "lookup-writer");
  const sealedDocument = AfModuleEditor.attachSealedDigest(
    built.document,
    "lookup-writer",
    "1.0.0",
    sealed.digest,
  );
  runtime.loadDocument(JSON.stringify(sealedDocument));
  const moduleValidation = await runtime.op("workflow.validate", {});
  assert.equal(moduleValidation.valid, true);
  const expansion = await runtime.op("module.expand", {
    session_id: "headless-session",
    document: sealedDocument,
  });
  assert.equal(expansion.provenance.instances.length, 1);
  const registrySnapshot = await runtime.op("registry.snapshot", {
    session_id: "headless-session",
    document: sealedDocument,
  });
  assert.ok(registrySnapshot.registry_digest.length === 64);

  // Internal body edit invalidates the seal, the backend rejects the
  // document, and a fresh module.seal re-binds definition + instances.
  const editedBody = AfModuleEditor.moduleBodyAsDocument(sealedDocument, "lookup-writer", "1.0.0");
  const bodyRoot = editedBody.nodes.find((n) => n.id === "mod-root");
  bodyRoot.children = [...bodyRoot.children].reverse();
  const bodyEdited = AfModuleEditor.editModuleBody(
    sealedDocument, "lookup-writer", "1.0.0", editedBody,
  ).document;
  assert.equal(bodyEdited.modules[0].digest, "");
  assert.ok(AfModuleEditor.unsealedModules(bodyEdited).length >= 1);
  assert.ok(
    AfModuleEditor.unsealedModules(bodyEdited).some((row) => /digest empty/.test(row.reason)),
  );
  const invalidResponse = await fetch(`${bridgeUrl}/api/session`, {
    method: "POST",
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${bridgeToken}` },
    body: JSON.stringify({
      request_id: "unsealed-validate",
      op: "workflow.validate",
      params: { session_id: "headless-session", document: bodyEdited },
    }),
  });
  const invalidEnvelope = await invalidResponse.json();
  assert.equal(invalidEnvelope.ok, false);
  assert.match(invalidEnvelope.error.code, /module/);
  // A second edit restores the original body content; the content-derived
  // digest must then come back byte-identical to the first seal.
  const restoredBody = AfModuleEditor.moduleBodyAsDocument(bodyEdited, "lookup-writer", "1.0.0");
  restoredBody.nodes.find((n) => n.id === "mod-root").children =
    [...restoredBody.nodes.find((n) => n.id === "mod-root").children].reverse();
  const restored = AfModuleEditor.editModuleBody(
    bodyEdited, "lookup-writer", "1.0.0", restoredBody,
  ).document;
  const editedDefinition = restored.modules.find((m) => m.id === "lookup-writer");
  const sealPayload = JSON.parse(JSON.stringify(editedDefinition));
  delete sealPayload.digest;
  const resealed = await runtime.op("module.seal", {
    session_id: "headless-session",
    module: sealPayload,
  });
  assert.equal(resealed.digest.length, 64);
  assert.equal(resealed.digest, sealed.digest,
    "the content-derived digest is stable once the original body is restored");
  const reattached = AfModuleEditor.attachSealedDigest(
    restored, "lookup-writer", "1.0.0", resealed.digest,
  );
  assert.equal(reattached.modules[0].digest, resealed.digest);
  assert.equal(
    reattached.nodes.find((n) => n.id === "lw-inst").digest,
    resealed.digest,
  );
  assert.equal(AfModuleEditor.unsealedModules(reattached).length, 0);
  runtime.loadDocument(JSON.stringify(reattached));
  const revalidated = await runtime.op("workflow.validate", {});
  assert.equal(revalidated.valid, true);

  // Harness template instantiation returns a runnable document.
  const instantiated = await runtime.op("harness.instantiate", {
    session_id: "headless-session",
    template: "react",
    name: "headless-template",
    rounds: 1,
  });
  assert.equal(instantiated.document.format, "agentflow.workflow.experimental");
  runtime.loadDocument(JSON.stringify(instantiated.document));
  const templateValidation = await runtime.op("workflow.validate", {});
  assert.equal(templateValidation.valid, true);
  const catalog = await runtime.op("harness.templates", { session_id: "headless-session" });
  assert.equal(catalog.templates.length, 5);
  assert.equal(catalog.parts.length, 13);

  const shutdown = await fetch(`${bridgeUrl}/api/shutdown`, {
    method: "POST",
    headers: { "X-Session-Token": bridgeToken },
  });
  assert.equal(shutdown.status, 200);
} finally {
  bridge.kill();
}

console.log("EDITOR_HEADLESS_OK");
console.log(`workflow=${workflowPath}`);
console.log(`record=${recordPath}`);
console.log(`nodes=${state.nodes.length} edges=${state.edges.length} journal_events=${record.journal.length}`);
