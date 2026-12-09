#!/usr/bin node
/*
 * Headless verification for the agent workbench module. No framework, no npm
 * deps, no live bridge: agents.js runs in a vm and its pure request builders
 * and renderers are asserted against the exact `agent.*` op names the Rust
 * SessionManager dispatches. Real execution stays on the Rust admission path.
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
vm.runInContext(readFileSync(join(here, "agents.js"), "utf8"), context);
const Agent = context.AgentWorkbench;
assert.ok(Agent, "AgentWorkbench global is exported");

// Request envelopes mirror the Rust session protocol op names exactly.
const register = Agent.buildRequest("r1", Agent.AGENT_OPS.definitionRegister, {
  session_id: "s1",
  id: "writer",
  version: "1.0.0",
});
assert.equal(register.op, "agent.definition.register");
assert.equal(register.request_id, "r1");
assert.equal(register.params.session_id, "s1");

// Definition params map camel-case editor fields onto snake-case wire fields.
const definition = Agent.definitionParams("s1", {
  id: "writer",
  version: "1.0.0",
  document: { format: "agentflow.workflow.experimental" },
  bindings: [
    { component: "h-model", adapterId: "react-model", role: "agent" },
    { component: "h-tool", adapterId: "search", role: "tool" },
  ],
});
assert.equal(definition.bindings[0].adapter_id, "react-model");
assert.equal(definition.task_input, "task");
assert.equal(definition.result_output, "answer");

// Task run envelope carries the bounded turn limit.
const taskRun = Agent.buildRequest(
  "r2",
  Agent.AGENT_OPS.taskRun,
  Agent.taskRunParams("s1", "agent-sess", "research tides", { maxTurns: 8 }),
);
assert.equal(taskRun.op, "agent.task.run");
assert.equal(taskRun.params.agent_session, "agent-sess");
assert.equal(taskRun.params.max_turns, 8);

// Routing rules map to the structural router wire shape.
const route = Agent.buildRequest(
  "r3",
  Agent.AGENT_OPS.collabRoute,
  Agent.routeParams("s1", "agent-sess", {
    defaultInstance: "generalist",
    task: "please research",
    rules: [{ keyword: "research", specialistInstance: "researcher" }],
  }),
);
assert.equal(route.op, "agent.collab.route");
assert.equal(route.params.rules[0].specialist_instance, "researcher");

// Conversation renderer classifies roles and escapes untrusted content.
const conversationHtml = Agent.renderConversation({
  messages: [
    { seq: 1, role: "user", content: "hi", origin: "input:1" },
    { seq: 2, role: "model", content: "action=final&answer=ok", origin: "run:r" },
  ],
});
assert.match(conversationHtml, /agent-msg-user/);
assert.match(conversationHtml, /agent-msg-model/);
assert.match(conversationHtml, /#2/);
const escaped = Agent.renderConversation({
  messages: [{ seq: 1, role: "error", content: "<script>x</script>", origin: "run:r" }],
});
assert.ok(!escaped.includes("<script>"), "untrusted content is HTML-escaped");
assert.match(escaped, /&lt;script&gt;/);

// Timeline renderer lists frozen journal events in order.
const timeline = Agent.renderTimeline({
  events: [
    { seq: 1, event: "RunStarted" },
    { seq: 2, event: "SelectCaseChosen" },
  ],
});
assert.match(timeline, /RunStarted/);
assert.match(timeline, /SelectCaseChosen/);

// Delegation provenance renderer surfaces source/target/run.
const delegations = Agent.renderDelegations({
  delegations: [
    {
      seq: 1,
      source_session: "s1",
      target_instance: "researcher-inst",
      target_run: "run-x",
      result: "done",
    },
  ],
});
assert.match(delegations, /researcher-inst/);
assert.match(delegations, /run-x/);

// Empty payloads render a muted placeholder rather than crashing.
assert.match(Agent.renderConversation({}), /muted/);
assert.match(Agent.renderTimeline({}), /muted/);
assert.match(Agent.renderDelegations({}), /muted/);

// Terminal badge normalizes running vs terminal outcomes.
assert.equal(Agent.terminalBadge({ terminal: "succeeded" }), "succeeded");
assert.equal(Agent.terminalBadge({}), "running");

// Observation envelopes mirror the Rust session protocol op name.
assert.equal(Agent.AGENT_OPS.taskObservation, "agent.task.observation");

// The unified lifecycle renderer surfaces the fact-derived token, counters,
// the decisive refusal row and the derived flags.
const blocked = Agent.renderObservation({
  run_id: "run-42",
  lifecycle: "budget_blocked",
  model_calls: 0,
  tool_calls: 0,
  invocations: 0,
  occurrences: 2,
  attempts: 0,
  refusal_count: 1,
  journal_head_seq: 7,
  failed_attempts: 0,
  turn_cap_reached: false,
  cancel: { requested: false, terminal_cancelled: false, event_in_journal: false },
  latest_refusal: { budget: "tool_calls", node_id: "echo", stage: "pre_dispatch" },
});
assert.match(blocked, /agent-obs-budget_blocked/);
assert.match(blocked, /run-42/);
assert.match(blocked, /tool_calls/);
assert.match(blocked, /pre_dispatch/);
assert.match(blocked, />2</); // occurrences counter
const waiting = Agent.renderObservation({
  run_id: "run-7", lifecycle: "waiting_turn_budget",
  model_calls: 1, tool_calls: 2, invocations: 3, occurrences: 4, attempts: 5,
  refusal_count: 0, journal_head_seq: 9, failed_attempts: 0,
  turn_cap_reached: true,
  cancel: { requested: false, terminal_cancelled: false, event_in_journal: false },
});
assert.match(waiting, /agent-obs-waiting_turn_budget/);
assert.match(waiting, /turn_cap/);
// Untrusted run ids are escaped like every other renderer.
const hostile = Agent.renderObservation({
  run_id: "<img src=x onerror=alert(1)>", lifecycle: "running",
  model_calls: 0, tool_calls: 0, invocations: 0, occurrences: 0, attempts: 0,
  refusal_count: 0, journal_head_seq: 0, failed_attempts: 0,
  turn_cap_reached: false,
  cancel: { requested: false, terminal_cancelled: false, event_in_journal: false },
});
assert.ok(!hostile.includes("<img"), "run id is HTML-escaped");
assert.match(Agent.renderObservation({}), /muted/);

console.log("AGENT_EDITOR_HEADLESS_OK");
