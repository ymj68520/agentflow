#!/usr/bin node
/*
 * Headless verification for the declarative orchestration workbench module.
 * No framework, no npm deps, no live bridge: orchestration.js runs in a vm and
 * its pure builders/renderers are asserted against the exact
 * `agent.orchestration.*` / `agent.task.*` op names the Rust SessionManager
 * dispatches. Real execution stays on the Rust admission path.
 */
import { readFileSync } from "node:fs";
import vm from "node:vm";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const context = { console, globalThis: undefined };
context.globalThis = context;
vm.createContext(context);
vm.runInContext(readFileSync(join(here, "orchestration.js"), "utf8"), context);
const Orch = context.OrchestrationWorkbench;
assert.ok(Orch, "OrchestrationWorkbench global is exported");

// Op names mirror the Rust session protocol dispatch arms exactly.
assert.equal(Orch.ORCH_OPS.validate, "agent.orchestration.validate");
assert.equal(Orch.ORCH_OPS.bind, "agent.orchestration.bind");
assert.equal(Orch.ORCH_OPS.execute, "agent.orchestration.execute");
assert.equal(Orch.ORCH_OPS.resume, "agent.task.resume");
assert.equal(Orch.ORCH_OPS.followup, "agent.task.followup");
assert.equal(Orch.ORCH_OPS.management, "agent.management.view");

// Request envelope shape.
const request = Orch.buildRequest("r1", Orch.ORCH_OPS.validate, { session_id: "s" });
assert.equal(request.op, "agent.orchestration.validate");
assert.equal(request.request_id, "r1");
assert.equal(request.params.session_id, "s");

// The handoff builder emits the experimental document with typed edges.
const document = Orch.buildHandoffDocument({
  id: "team",
  entryTask: "research tides",
  agents: [
    { node: "researcher", definition: "researcher", instanceName: "researcher-inst" },
    { node: "writer", definition: "writer", instanceName: "writer-inst" },
  ],
  chain: ["researcher", "writer"],
});
assert.equal(document.format, "agentflow.orchestration.experimental");
assert.equal(document.format_version, 1);
assert.equal(document.agents.length, 2);
const taskSteps = document.steps.filter((step) => step.kind === "task");
assert.equal(taskSteps.length, 2);
assert.equal(document.steps.at(-1).kind, "sequence");
assert.equal(document.edges.length, 1);
assert.equal(document.edges[0].output_type, "string");
assert.equal(document.edges[0].input_type, "string");
assert.equal(document.edges[0].budget_owner, "root");
assert.equal(document.edges[0].on_failure, "abort");
// The second task reads the first task's result through an explicit upstream port.
// (Cross-realm VM objects compare by JSON rather than prototype identity.)
assert.equal(
  JSON.stringify(taskSteps[1].input),
  JSON.stringify({ from: taskSteps[0].id, port: "result" }),
);

// Layout is deterministic and positions every task node from structure.
const layoutA = Orch.layoutNodes(document);
const layoutB = Orch.layoutNodes(document);
assert.deepEqual([...layoutA.positions.keys()].sort(), [...layoutB.positions.keys()].sort());
for (const [id, point] of layoutA.positions) {
  assert.deepEqual(point, layoutB.positions.get(id));
}

// Canvas without a report renders every node as "declared" — no fabricated state.
const declaredHtml = Orch.renderCanvas(document, null);
assert.match(declaredHtml, /orch-node-declared/);
assert.doesNotMatch(declaredHtml, /orch-node-succeeded/);
assert.match(declaredHtml, new RegExp(taskSteps[0].id));
assert.match(declaredHtml, /orch-edge/);

// A committed report drives highlights only by matching stable step ids; an
// unknown report id never highlights a node.
const report = {
  terminal: "succeeded",
  binding_digest: "b1",
  steps: [
    { step_id: taskSteps[0].id, kind: "task", terminal: "succeeded", run_ids: ["run-1"], error: null },
    { step_id: taskSteps[1].id, kind: "task", terminal: "failed", run_ids: ["run-2"], error: "boom" },
    { step_id: "seq-handoff", kind: "sequence", terminal: "failed", run_ids: [], error: null },
  ],
};
const reportHtml = Orch.renderCanvas(document, report);
assert.match(reportHtml, /orch-node-succeeded/);
assert.match(reportHtml, /orch-node-failed/);
assert.match(reportHtml, /run-1/);
assert.match(reportHtml, /orch-pattern-failed/);
// No node id exists for this made-up step, so it cannot light anything up.
const foreign = Orch.renderCanvas(document, {
  steps: [{ step_id: "does-not-exist", kind: "task", terminal: "succeeded", run_ids: [] }],
});
assert.doesNotMatch(foreign, /orch-node-succeeded/);

// The report renderer shows the structural ledger without token metering claims.
const reportView = Orch.renderReport({
  ...report,
  ledger: {
    max_delegations: 16, delegations_used: 2, max_depth: 4, max_depth_seen: 2,
    max_tasks: 32, tasks_started: 2, model_calls_cap: 64, model_calls_observed: 4,
    tool_calls_cap: 64, tool_calls_observed: 10, refusals: [],
  },
});
assert.match(reportView, /delegations 2\/16/);
assert.match(reportView, /model 4\/64/);

// Management view renders instances, sessions, state badges and run totals.
const management = Orch.renderManagement({
  instances: [{ instance_id: "agent-inst-1", name: "primary", definition_id: "writer", version: "1.0.0" }],
  sessions: [{ agent_session_id: "agent-sess-1", name: "conv", state: "open", tasks: 2, conversation_messages: 5 }],
  runs_in_repository: 2,
  delegations: 1,
  runtime_closed: false,
});
assert.match(management, /agent-inst-1/);
assert.match(management, /agent-sess-1/);
assert.match(management, /orch-status-open/);
assert.match(management, /runs=2/);

// Untrusted content is HTML-escaped everywhere it is rendered.
const malicious = Orch.renderCanvas(
  {
    steps: [{ id: "t1", kind: "task", agent: "<img src=x>" }],
    agents: [{ node: "<img src=x>", definition: "d", version: "1.0.0" }],
    edges: [],
  },
  null,
);
assert.ok(!malicious.includes("<img"), "untrusted node content is escaped");

// Empty payloads render placeholders rather than crashing.
assert.match(Orch.renderCanvas(null, null), /muted/);
assert.match(Orch.renderManagement(null), /muted/);
assert.match(Orch.renderReport(null), /muted/);

console.log("ORCH_EDITOR_HEADLESS_OK");
