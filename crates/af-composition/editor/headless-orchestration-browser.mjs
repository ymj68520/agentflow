#!/usr/bin node
/*
 * Real-headless-browser verification for the orchestration workbench.
 *
 * Unlike headless-orchestration-check.mjs (a Node VM), this drives the actual
 * Google Chrome browser engine against the real index-panel DOM and the real
 * orchestration.js module: panel initialization, example loading, canvas
 * rendering with source-mapped highlights, XSS escaping and the management
 * view. No npm dependency is installed; it shells out to an already-present
 * `google-chrome` binary and reads the rendered DOM via --dump-dom.
 *
 * It verifies rendering and DOM wiring only. Live execution through the bridge
 * is covered separately by headless-orchestration.mjs (a real af-bridge
 * subprocess); full human drag-and-drop interaction stays PARTIAL.
 */
import { mkdirSync, writeFileSync, rmSync } from "node:fs";
import { spawnSync } from "node:child_process";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const outDir = "/tmp/af-orch-browser";
mkdirSync(outDir, { recursive: true });
const harnessPath = join(outDir, "harness.html");

const harness = `<!doctype html><html><head><meta charset="utf-8">
<link rel="stylesheet" href="file://${here}/styles.css"></head><body>
<div id="orch-panel">
  <input id="orch-bridge-url" value="http://127.0.0.1:8731">
  <input id="orch-bridge-token" value="t">
  <input id="orch-session-id" value="s">
  <input id="orch-execution-id" value="e1">
  <textarea id="orch-doc"></textarea>
  <button id="orch-load-example"></button>
  <button id="orch-render"></button>
  <button id="orch-validate"></button>
  <button id="orch-bind"></button>
  <button id="orch-execute"></button>
  <button id="orch-management"></button>
  <button id="orch-resume"></button>
  <button id="orch-followup"></button>
  <input id="orch-conv-id"><input id="orch-run-id"><input id="orch-input">
  <input id="orch-max-turns" value="8"><input id="orch-window" value="8">
  <div id="orch-canvas-view"></div>
  <div id="orch-result"></div>
  <div id="orch-management-view"></div>
</div>
<script src="file://${here}/orchestration.js"></script>
<script>
const results = [];
const check = (name, cond) => results.push([name, !!cond]);
try {
  check("global exported", typeof OrchestrationWorkbench === "object");
  check("op names", OrchestrationWorkbench.ORCH_OPS.execute === "agent.orchestration.execute");
  const doc = OrchestrationWorkbench.exampleDocument();
  check("example has 2 agents", doc.agents.length === 2);
  check("example has sequence", doc.steps.some((s) => s.kind === "sequence"));
  const api = OrchestrationWorkbench.initOrchestrationPanel();
  check("panel initializer returns api", !!api);
  document.getElementById("orch-load-example").click();
  const textarea = document.getElementById("orch-doc");
  check("load-example populated textarea", textarea.value.includes("agentflow.orchestration.experimental"));
  document.getElementById("orch-render").click();
  const canvas = document.getElementById("orch-canvas-view");
  check("canvas rendered two agent nodes", canvas.querySelectorAll(".orch-node").length === 2);
  check("canvas rendered a typed edge", !!canvas.querySelector(".orch-edge"));
  check("declared-only state (no fake success)", canvas.querySelectorAll(".orch-node-declared").length === 2);
  check("no fabricated run state", !canvas.innerHTML.includes("orch-node-succeeded"));
  const report = { terminal: "succeeded", binding_digest: "b", steps: [
    { step_id: doc.steps[0].id, kind: "task", terminal: "succeeded", run_ids: ["run-1"], error: null },
    { step_id: doc.steps[1].id, kind: "task", terminal: "failed", run_ids: ["run-2"], error: "boom" }
  ]};
  canvas.innerHTML = OrchestrationWorkbench.renderCanvas(doc, report);
  check("report highlights one succeeded node", canvas.querySelectorAll(".orch-node-succeeded").length === 1);
  check("report highlights one failed node", canvas.querySelectorAll(".orch-node-failed").length === 1);
  check("report shows the real run id", canvas.innerHTML.includes("run-1"));
  const malicious = OrchestrationWorkbench.renderCanvas(
    { steps: [{ id: "t", kind: "task", agent: "<img src=x>" }], agents: [{ node: "<img src=x>", definition: "d", version: "1" }], edges: [] },
    null
  );
  check("untrusted content escaped", !malicious.includes("<img"));
  document.getElementById("orch-management-view").innerHTML = OrchestrationWorkbench.renderManagement({
    instances: [{ instance_id: "i1", name: "primary", definition_id: "writer", version: "1.0.0" }],
    sessions: [{ agent_session_id: "s1", name: "c", state: "open", tasks: 2, conversation_messages: 5 }],
    runs_in_repository: 2, delegations: 1, runtime_closed: false
  });
  check("management renders the instance", document.getElementById("orch-management-view").innerHTML.includes("i1"));
} catch (error) {
  results.push(["EXCEPTION: " + error.message, false]);
}
const ok = results.every((entry) => entry[1]);
document.title = ok ? "BROWSER_PASS" : "BROWSER_FAIL";
const pre = document.createElement("pre");
pre.id = "browser-result";
pre.textContent = JSON.stringify({ ok, results });
document.body.appendChild(pre);
</script></body>`;

writeFileSync(harnessPath, harness);

const chromeBin = process.env.CHROME_BIN || "google-chrome";
const run = spawnSync(
  chromeBin,
  [
    "--headless=new",
    "--no-sandbox",
    "--disable-gpu",
    "--virtual-time-budget=4000",
    "--dump-dom",
    `file://${harnessPath}`,
  ],
  { encoding: "utf8", maxBuffer: 32 * 1024 * 1024 },
);

if (run.error) {
  rmSync(outDir, { recursive: true, force: true });
  console.error(`chrome unavailable (${run.error.message}); real-browser verification skipped`);
  process.exit(2);
}

const match = run.stdout.match(/<pre id="browser-result">(.*?)<\/pre>/s);
assert.ok(match, "browser result element missing; chrome output:\n" + run.stdout.slice(0, 500));
const outcome = JSON.parse(match[1]);
for (const [name, ok] of outcome.results) {
  console.log(`${ok ? "PASS" : "FAIL"} ${name}`);
}
assert.equal(outcome.ok, true, "one or more browser checks failed");
rmSync(outDir, { recursive: true, force: true });
console.log("ORCH_BROWSER_HEADLESS_OK");
