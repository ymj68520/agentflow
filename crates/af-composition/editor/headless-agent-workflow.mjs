#!/usr/bin node
/*
 * Scenario H — headless editor → agent collaboration workflow lifecycle.
 *
 * Drives the same loopback bridge the visual editor uses, with no browser:
 *   editor builder creates a workflow → save to file → re-open/parse →
 *   workflow.compile → bootstrap adapters → register/instantiate/open agent →
 *   run a task → observe Conversation and Journal → handler-free replay.
 *
 * Every business result is produced by the Rust compiler/admission/reducer;
 * this script only posts envelopes and asserts on committed responses. It
 * exercises a real af-bridge subprocess and the real on-disk save/open path.
 */
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { spawn } from "node:child_process";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import vm from "node:vm";

// §7.13 pure timeline normalization, reused exactly like the editor does.
const timelineVm = { console, globalThis: undefined };
timelineVm.globalThis = timelineVm;
vm.createContext(timelineVm);
vm.runInContext(readFileSync(join(dirname(fileURLToPath(import.meta.url)), "timeline.js"), "utf8"), timelineVm);
const ExecutionTimeline = timelineVm.ExecutionTimeline;

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const outDir = "/tmp/af-editor";
mkdirSync(outDir, { recursive: true });
const workflowPath = join(outDir, "agent-collab.workflow.json");

const bridge = spawn(bridgeBin, ["--port", "0", "--token", "headless-secret"], {
  stdio: ["ignore", "pipe", "pipe"],
});
let bridgeUrl = "";
try {
  bridgeUrl = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("bridge did not start")), 10000);
    bridge.stdout.once("data", (chunk) => {
      clearTimeout(timer);
      const line = chunk
        .toString()
        .split("\n")
        .find((l) => l.startsWith("bridge_ready="));
      resolve(line.replace("bridge_ready=", "").trim());
    });
    bridge.stderr.on("data", (chunk) => reject(new Error(chunk.toString())));
  });

  let seq = 0;
  async function op(name, params = {}) {
    seq += 1;
    const response = await fetch(`${bridgeUrl}/api/session`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Authorization: "Bearer headless-secret",
      },
      body: JSON.stringify({ request_id: `h-${seq}`, op: name, params }),
    });
    assert.equal(response.status, 200, `HTTP ${response.status} for ${name}`);
    const decoded = await response.json();
    assert.notEqual(decoded.ok, false, `${name} failed: ${JSON.stringify(decoded.error)}`);
    return decoded.data;
  }

  const protocolSession = "headless-agent";
  await op("session.create", { session_id: protocolSession });

  // 1. Editor builder path: instantiate a react harness workflow document.
  const instantiated = await op("harness.instantiate", {
    session_id: protocolSession,
    template: "react",
    name: "agent-collab",
    rounds: 2,
  });
  const document = instantiated.document;
  assert.equal(document.format, "agentflow.workflow.experimental");
  assert.ok(document.nodes.length > 0, "builder produced a graph");

  // 2. Save to disk, then re-open (the editor save/open lifecycle).
  writeFileSync(workflowPath, JSON.stringify(document, null, 2));
  const reopened = JSON.parse(readFileSync(workflowPath, "utf8"));
  assert.equal(reopened.format, document.format);
  assert.equal(reopened.name, document.name);

  // 3. Authoritative compile of the re-opened document.
  const compiled = await op("workflow.compile", {
    session_id: protocolSession,
    document: reopened,
  });
  assert.equal(compiled.compiled, true);
  assert.equal(compiled.publish_gate_closed, true);
  assert.ok(compiled.plan_digest_hex.length === 64, "sealed plan digest present");

  // 4. Bootstrap the deterministic adapter set and register an agent over
  //    the re-opened workflow, binding only the model + business tool.
  const boot = await op("agent.registry.bootstrap", { session_id: protocolSession });
  assert.ok(boot.model_adapters >= 2 && boot.tool_adapters >= 3);
  const registered = await op("agent.definition.register", {
    session_id: protocolSession,
    id: "headless-researcher",
    version: "1.0.0",
    task_input: "task",
    result_output: "answer",
    document: reopened,
    bindings: [
      { component: "h-model", adapter_id: "react-model", role: "agent" },
      { component: "h-tool", adapter_id: "search", role: "tool" },
    ],
    capabilities: ["research"],
  });
  assert.ok(registered.definition_digest.length === 64);

  // 5. Instantiate the agent and open an interaction session.
  const instance = await op("agent.instantiate", {
    session_id: protocolSession,
    definition: "headless-researcher",
    version: "1.0.0",
    name: "primary",
  });
  assert.ok(instance.instance_id.startsWith("agent-inst-"));
  const opened = await op("agent.session.open", {
    session_id: protocolSession,
    instance: instance.instance_id,
    name: "conversation",
  });
  const agentSession = opened.agent_session_id;
  assert.ok(agentSession.startsWith("agent-sess-"));

  // 6. Run a real task through the adapter-driven reducer path.
  const run = await op("agent.task.run", {
    session_id: protocolSession,
    agent_session: agentSession,
    task: "research tides",
    max_turns: 8,
  });
  assert.equal(run.terminal, "succeeded");
  const runId = run.run_id;

  // 7. Observe the bounded Conversation (explicit user input + model facts).
  const conversation = await op("agent.conversation", {
    session_id: protocolSession,
    agent_session: agentSession,
  });
  assert.ok(conversation.messages.length >= 2);
  assert.ok(
    conversation.messages.some((m) => m.role === "user" && m.content === "research tides"),
    "user task is recorded",
  );
  assert.ok(
    conversation.messages.some((m) => m.role === "model"),
    "a model-derived fact is recorded",
  );

  // 8. Observe the frozen Journal timeline for the same run.
  const journal = await op("agent.run.journal", {
    session_id: protocolSession,
    run_id: runId,
  });
  const eventNames = journal.events.map((e) => e.event);
  assert.ok(eventNames.includes("RunStarted"));
  assert.ok(eventNames.includes("SelectCaseChosen"), "model decision drove a SELECT");

  // 9. Handler-free replay: a fresh reducer interpretation, zero handlers.
  const replay = await op("agent.run.replay_existing", {
    session_id: protocolSession,
    run_id: runId,
  });
  assert.equal(replay.handler_calls, 0, "replay must not invoke any adapter/handler");
  assert.equal(replay.source, "recorded_journal");
  assert.equal(replay.matches, true, "replayed projection matches the committed state");
  assert.equal(replay.live_projection_hex, replay.replay_projection_hex);

  // 10. §7.13 unified timeline over the real read-only agent ops:
  //     conversation envelopes become typed Action/Observation rows and
  //     journal events join the same ordered view without a new contract.
  //     (Budget rows are covered separately against generic runs in
  //     headless-check.mjs; agent runs use the agent repository.)
  const unified = ExecutionTimeline.buildTimeline({
    conversation,
    journal: journal.events,
  });
  const unifiedCounts = ExecutionTimeline.timelineCounts(unified);
  assert.ok(unifiedCounts.journal >= eventNames.length, "all journal events projected");
  assert.ok(
    unified.some((row) => row.type === "action" && /tool|final|unknown/.test(row.title)),
    "model envelopes classify as Action rows",
  );
  assert.ok(
    unified.every((row) => ["conversation", "action", "observation", "journal", "budget"].includes(row.type)),
    "only the five closed timeline types appear",
  );
  assert.equal(
    ExecutionTimeline.filterTimeline(unified, "journal", "").every((r) => r.type === "journal"),
    true,
  );

  // 10. Bridge auth constraint remains enforced.
  const unauthenticated = await fetch(`${bridgeUrl}/api/session`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ request_id: "x", op: "ping", params: {} }),
  });
  assert.equal(unauthenticated.status, 401);

  // 11. A second consecutive task in the same session is an independent run.
  const second = await op("agent.task.run", {
    session_id: protocolSession,
    agent_session: agentSession,
    task: "research currents",
    max_turns: 8,
  });
  assert.equal(second.terminal, "succeeded");
  assert.notEqual(second.run_id, runId);

  const shutdown = await fetch(`${bridgeUrl}/api/shutdown`, {
    method: "POST",
    headers: { Authorization: "Bearer headless-secret" },
  });
  assert.equal(shutdown.status, 200);

  console.log("SCENARIO_H_HEADLESS_OK");
  console.log(`workflow=${workflowPath}`);
  console.log(
    `run=${runId} journal_events=${eventNames.length} conversation=${conversation.messages.length} replay_handler_calls=${replay.handler_calls}`,
  );
} catch (error) {
  bridge.kill();
  console.error(error);
  process.exit(1);
}
