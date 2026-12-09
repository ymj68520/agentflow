#!/usr/bin node
/*
 * Round26 headless verification for the skill authoring layer.
 *
 * app.js runs in a vm with stubbed DOM, then this harness drives the real
 * skill functions: encapsulation into a Skill asset, authoritative seal
 * attachment, palette-style reference placement with distinct parameters,
 * the unsealed precheck, occurrence grouping, and — through the actual
 * af-compose CLI — validate/inspect/run of an exported skill document.
 * Offline; deterministic simulators only. New target; does not re-run
 * earlier scenes.
 */
import { readFileSync, writeFileSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { execFileSync, spawn } from "node:child_process";
import vm from "node:vm";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { tmpdir } from "node:os";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../..");
const bin = join(root, "target/debug/af-compose");
const outDir = mkdtempSync(join(tmpdir(), "af-skill-editor-"));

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
for (const file of ["modules.js", "skills.js", "assets.js", "scratch.js", "settings.js", "timeline.js", "snapshots.js"]) {
  vm.runInContext(readFileSync(join(here, file), "utf8"), context);
}
vm.runInContext(readFileSync(join(here, "app.js"), "utf8"), context);
vm.runInContext(
  "globalThis.__api = { state, makeNode, checkEdge, precheck, exportWorkflowJson, currentDocument, AfSkillEditor, AfModuleEditor };",
  context,
);
const { state, makeNode, checkEdge, precheck, exportWorkflowJson, currentDocument, AfSkillEditor, AfModuleEditor } =
  context.__api;

let pass = 0;
const check = (name, condition, detail = "") => {
  console.log(`${condition ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  if (condition) pass += 1;
  else process.exitCode = 1;
};

// 1. Build a small user graph: two input-fed agent nodes feeding one output.
state.name = "skill-authoring";
state.root = "main";
const task = makeNode("input");
task.id = "task"; task.name = "task";
const modelA = makeNode("agent");
modelA.id = "model-a"; modelA.component = "think-agent"; modelA.prefix = "thought";
const modelB = makeNode("agent");
modelB.id = "model-b"; modelB.component = "think-agent";
const out = makeNode("output");
out.id = "summary";
const mainSeq = makeNode("sequence");
mainSeq.id = "main"; mainSeq.children = ["model-a", "model-b"];
state.nodes.push(task, modelA, modelB, out, mainSeq);
state.root = "main";
checkEdge({ from: "task", from_port: "out", to: "model-a", to_port: "in" });
checkEdge({ from: "task", from_port: "out", to: "model-b", to_port: "in" });
state.edges.push(
  { from: "task", from_port: "out", to: "model-a", to_port: "in" },
  { from: "task", from_port: "out", to: "model-b", to_port: "in" },
);

// 2. Encapsulate the two model nodes into a Skill.
const built = AfSkillEditor.buildSkillEncapsulation(currentDocument(), ["model-a", "model-b"], {
  id: "note-skill",
  version: "1.0.0",
  instanceId: "skill-inst",
  name: "Note Skill",
  description: "Two-step note normalization.",
});
const doc = built.document;
check("encapsulation-places-instance", doc.nodes.some((n) => n.id === "skill-inst" && n.kind === "module"));
check("encapsulation-moves-module-out-of-modules", !(doc.modules || []).some((m) => m.id === "note-skill"));
check("encapsulation-wraps-skill-contract", doc.skills?.length === 1 && doc.skills[0].format === "agentflow.skill.experimental");
check("skill-requires-declared-capabilities", doc.skills[0].requirements.tools.includes("think-agent"));
check("skill-records-origin-nodes", JSON.stringify(doc.skills[0].origin.nodes) === JSON.stringify(["model-a", "model-b"]));

// 2b. Author one public parameter through ordinary body structures: a
//     declared module param plus its boundary input node wired into the
//     model's context port (the normal authoring path for public params).
const moduleBody = built.skill.module.body;
moduleBody.nodes.push({ id: "in-tone", kind: "input", name: "tone", value_type: "string" });
moduleBody.edges.push({ from: "in-tone", from_port: "out", to: "model-a", to_port: "context" });
built.skill.module.params = [{ name: "tone", value_type: "string", default: "concise" }];
if (!built.skill.module.inputs.some((port) => port.name === "tone")) {
  // params stay out of the declared input port list (shared boundary
  // namespace); the body input node carries the param value.
}
built.skill.requirements = {
  models: [],
  tools: built.skill.module.capabilities,
  capabilities: built.skill.module.capabilities,
};

// 3. The unsealed precheck refuses, then the authoritative seal clears it.
let rows = AfSkillEditor.unsealedSkills(doc);
check("unsealed-skill-reported", rows.length === 1 && rows[0].id === "note-skill");

// The authoritative identity comes from the real backend: the module digest
// from the af-compose CLI and the skill contract digest from the bridge
// `skill.seal` session op (loopback only; no external network).
const modulePath = join(outDir, "note-skill.module.json");
writeFileSync(modulePath, JSON.stringify(built.skill.module, null, 2));
const digestOut = execFileSync(bin, ["module", "digest", modulePath], { encoding: "utf8" });
const moduleDigest = digestOut.match(/digest=([0-9a-f]{64})/)[1];
check("cli-seals-module", !!moduleDigest, moduleDigest.slice(0, 12));

const bridgeBin = join(root, "target/debug/af-bridge");
const token = "skill-editor-check-token";
const bridge = spawn(bridgeBin, ["--port", "0", "--token", token], { stdio: ["ignore", "pipe", "pipe"] });
const ready = await new Promise((resolve, reject) => {
  const timer = setTimeout(() => reject(new Error("bridge did not start")), 15000);
  let buffer = "";
  bridge.stdout.on("data", (chunk) => {
    buffer += chunk.toString();
    const line = buffer.split("\n").find((row) => row.startsWith("bridge_ready="));
    if (line) { clearTimeout(timer); resolve(line.slice("bridge_ready=".length).trim()); }
  });
  bridge.on("exit", (code) => reject(new Error(`bridge exited ${code}`)));
});
const sealResponse = await fetch(`${ready}/api/session`, {
  method: "POST",
  headers: { "authorization": `Bearer ${token}`, "content-type": "application/json" },
  body: JSON.stringify({ request_id: "seal-1", op: "skill.seal", params: { skill: built.skill } }),
});
const sealEnvelope = await sealResponse.json();
check("bridge-seals-skill", sealEnvelope.ok === true && /^[0-9a-f]{64}$/.test(sealEnvelope.data?.digest || ""),
  (sealEnvelope.data?.digest || JSON.stringify(sealEnvelope)).slice(0, 12));
const skillDigest = sealEnvelope.data.digest;
const sealed = AfSkillEditor.attachSealedSkillDigest(doc, "note-skill", "1.0.0", skillDigest, moduleDigest);
check("seal-attached", sealed.skills[0].digest === skillDigest);
check("module-digest-attached", sealed.skills[0].module.digest === moduleDigest);
check("instance-pins-module-digest", sealed.nodes.find((n) => n.id === "skill-inst").digest === moduleDigest);
check("sealed-skill-clears-precheck", AfSkillEditor.unsealedSkills(sealed).length === 0);

// 4. Place two references of the same skill with distinct parameters.
const skillModule = sealed.skills[0].module;
const one = AfSkillEditor.addSkillInstance(sealed, "note-skill", "ref-one", { tone: "formal" });
const two = AfSkillEditor.addSkillInstance(one.document, "note-skill", "ref-two", { tone: "brief" });
check("references-are-distinct-occurrences",
  two.document.nodes.filter((n) => n.kind === "module").length === 3
  && two.document.nodes.find((n) => n.id === "ref-one").bindings.tone === "formal"
  && two.document.nodes.find((n) => n.id === "ref-two").bindings.tone === "brief");
check("reference-pins-module-digest",
  two.document.nodes.find((n) => n.id === "ref-one").digest === skillModule.digest);
check("definition-lookup-covers-skill-modules",
  AfSkillEditor.definitionForInstance(two.document, { module: "note-skill", version: "1.0.0" }).id === "note-skill");

const versioned = structuredClone(sealed);
const nextVersion = structuredClone(sealed.skills[0]);
nextVersion.version = "1.1.0";
nextVersion.module.version = "1.1.0";
nextVersion.module.digest = "f".repeat(64);
nextVersion.digest = "a".repeat(64);
versioned.skills.push(nextVersion);
const selectedVersion = AfSkillEditor.addSkillInstance(versioned, "note-skill", "future-ref", {}, "1.1.0");
check("palette-placement-selects-exact-version",
  selectedVersion.node.version === "1.1.0"
  && selectedVersion.node.digest === "f".repeat(64)
  && selectedVersion.node.skill_digest === "a".repeat(64));

// 5. Export through the real editor path and let the Rust CLI admit it.
//    The encapsulation instance is replaced by the two placed references,
//    each wired through its own boundary input port; the original output
//    node goes away with the encapsulation instance.
two.document.nodes = two.document.nodes.filter((n) => n.id !== "skill-inst" && n.kind !== "output");
two.document.edges = two.document.edges.filter((e) => e.from !== "skill-inst" && e.to !== "skill-inst");
const boundaryInputs = two.document.skills[0].module.inputs.filter(
  (port) => port.name !== "in-tone",
);
const main = two.document.nodes.find((n) => n.id === "main");
main.children = ["ref-one", "ref-two"];
// Every generated boundary input is required, so each reference wires all
// of them (from the same task source, as the original graph did).
for (const reference of ["ref-one", "ref-two"]) {
  for (const port of boundaryInputs) {
    two.document.edges.push({ from: "task", from_port: "out", to: reference, to_port: port.name });
  }
}
vm.runInContext("state.skills = []; state.nodes = []; state.edges = [];", context);
context.__import = two.document;
const workflowText = JSON.stringify(two.document, null, 2);
const workflowPath = join(outDir, "skill-authored.workflow.json");
writeFileSync(workflowPath, workflowText);

const validate = execFileSync(bin, ["validate", workflowPath], { encoding: "utf8" });
check("cli-validates-skill-document", /validated=true/.test(validate), validate.trim());
const inspect = execFileSync(bin, ["inspect", workflowPath], { encoding: "utf8" });
check("cli-compiles-skill-document", /compiled=true/.test(inspect) || /plan_digest/.test(inspect), inspect.trim().slice(0, 60));

// 5b. Cache the backend expansion provenance (the editor normally gets it
//     from the read-only module.expand op) so the occurrence view can group
//     flattened nodes back to their skill references.
const expandResponse = await fetch(`${ready}/api/session`, {
  method: "POST",
  headers: { "authorization": `Bearer ${token}`, "content-type": "application/json" },
  body: JSON.stringify({ request_id: "expand-1", op: "module.expand", params: { document: two.document } }),
});
const expandEnvelope = await expandResponse.json();
check("bridge-expands-references", expandEnvelope.ok === true && !!expandEnvelope.data?.provenance);
two.document.__provenance__ = expandEnvelope.data.provenance;

// 6. Run the authored skill document through the CLI to a terminal.
const recordPath = join(outDir, "skill-run-record.json");
const run = execFileSync(
  bin,
  ["runs", workflowPath, "--input", "task=harbor log", "--id", "r26-skill-editor", "--export", recordPath],
  { encoding: "utf8" },
);
check("cli-runs-skill-to-succeeded", /succeeded/.test(run), run.trim().slice(0, 80));
const record = JSON.parse(readFileSync(recordPath, "utf8"));
check("record-terminal-succeeded", record.terminal === "succeeded");

// 7. Occurrence grouping over the run record: both references appear with
//    their own parameter bindings and internal nodes.
const occ = AfSkillEditor.skillOccurrences(two.document, record);
check("occurrence-view-groups-two-references", occ.length === 1 && occ[0].occurrences.length === 2, JSON.stringify(occ).slice(0, 120));
check("occurrence-view-shows-parameters",
  occ[0].occurrences.some((o) => o.params.tone === "formal")
  && occ[0].occurrences.some((o) => o.params.tone === "brief"));
check("occurrence-view-exposes-internal-nodes",
  occ[0].occurrences.every((o) => o.nodes.every((node) => node.node.startsWith(`${o.occurrence}__`))));

await fetch(`${ready}/api/shutdown`, {
  method: "POST",
  headers: { "authorization": `Bearer ${token}` },
}).catch(() => {});
rmSync(outDir, { recursive: true, force: true });
console.log(`ROUND26_SKILL_EDITOR_OK pass=${pass}`);
