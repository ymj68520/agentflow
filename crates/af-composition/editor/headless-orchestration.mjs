#!/usr/bin node
/*
 * Headless editor → declarative multi-agent orchestration over a REAL
 * af-bridge subprocess (no browser). Drives the same loopback SessionManager
 * the visual workbench uses:
 *
 *   bootstrap adapters → register two agents → instantiate/open →
 *   orchestration.validate → bind → execute (real admitted runs) →
 *   management view → follow-up snapshot → budget refusal → 401 guard.
 *
 * Every business result comes from the Rust compiler/admission/reducer; this
 * script only posts envelopes and asserts on committed responses.
 */
import { readFileSync } from "node:fs";
import { spawn } from "node:child_process";
import assert from "node:assert/strict";
import vm from "node:vm";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");

// Load the workbench builder in a no-DOM VM, exactly like the browser would.
const vmContext = { console, globalThis: undefined };
vmContext.globalThis = vmContext;
vm.createContext(vmContext);
vm.runInContext(readFileSync(join(here, "orchestration.js"), "utf8"), vmContext);
const Orch = vmContext.OrchestrationWorkbench;

const bridge = spawn(bridgeBin, ["--port", "0", "--token", "orch_secret"], {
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
        Authorization: "Bearer orch_secret",
      },
      body: JSON.stringify({ request_id: `o-${seq}`, op: name, params }),
    });
    assert.equal(response.status, 200, `HTTP ${response.status} for ${name}`);
    const decoded = await response.json();
    if (decoded.ok === false) {
      const error = new Error(`${decoded.error.code}: ${decoded.error.message}`);
      error.code = decoded.error.code;
      throw error;
    }
    return decoded.data;
  }
  async function opExpectError(name, params, expectedCode) {
    try {
      await op(name, params);
    } catch (error) {
      assert.equal(error.code, expectedCode, `expected ${expectedCode}, got ${error.code}`);
      return;
    }
    assert.fail(`${name} should have failed with ${expectedCode}`);
  }

  const protocolSession = "headless-orch";
  await op("session.create", { session_id: protocolSession });
  const boot = await op("agent.registry.bootstrap", { session_id: protocolSession });
  assert.ok(boot.model_adapters >= 2);

  // A react harness document backs both agents.
  const harness = await op("harness.instantiate", {
    session_id: protocolSession,
    template: "react",
    name: "orch-react",
    rounds: 2,
  });
  const bindings = [
    { component: "h-model", adapter_id: "react-model", role: "agent" },
    { component: "h-tool", adapter_id: "search", role: "tool" },
  ];
  for (const id of ["writer", "researcher"]) {
    await op("agent.definition.register", {
      session_id: protocolSession,
      id,
      version: "1.0.0",
      task_input: "task",
      result_output: "answer",
      document: harness.document,
      bindings,
      capabilities: [],
    });
    const instance = await op("agent.instantiate", {
      session_id: protocolSession,
      definition: id,
      version: "1.0.0",
      name: `${id}-inst`,
    });
    await op("agent.session.open", {
      session_id: protocolSession,
      instance: instance.instance_id,
      name: `conv-${id}`,
    });
  }

  // Build the declarative document with the same builder the browser uses.
  const document = Orch.buildHandoffDocument({
    id: "headless-team",
    entryTask: "research tides",
    agents: [
      { node: "researcher", definition: "researcher", instanceName: "researcher-inst" },
      { node: "writer", definition: "writer", instanceName: "writer-inst" },
    ],
    chain: ["researcher", "writer"],
  });

  // 1. Static validation over the bridge.
  const validated = await op("agent.orchestration.validate", {
    session_id: protocolSession,
    document,
  });
  assert.ok(validated.document_digest.length === 64);
  assert.equal(validated.steps, 3);

  // 2. Runtime binding pins every instance + definition digest.
  const bound = await op("agent.orchestration.bind", {
    session_id: protocolSession,
    document,
  });
  assert.equal(bound.agents.length, 2);
  assert.ok(bound.binding_digest.length === 64);

  // 3. Real execution through compiler → admission → reducer, two delegations.
  const report = await op("agent.orchestration.execute", {
    session_id: protocolSession,
    execution_id: "headless-exec-1",
    document,
  });
  assert.equal(report.terminal, "succeeded");
  assert.equal(report.ledger.delegations_used, 2);
  const taskRows = report.steps.filter((step) => step.kind === "task");
  assert.equal(taskRows.length, 2);
  assert.notEqual(taskRows[0].run_ids[0], taskRows[1].run_ids[0]);
  assert.ok(report.ledger.model_calls_observed >= 1, "observed model invocations");

  // 4. A second execution reuses the cached binding and gets disjoint runs.
  const second = await op("agent.orchestration.execute", {
    session_id: protocolSession,
    execution_id: "headless-exec-2",
    document,
  });
  assert.equal(second.terminal, "succeeded");
  const firstRuns = taskRows.flatMap((step) => step.run_ids);
  const secondRuns = second.steps
    .filter((step) => step.kind === "task")
    .flatMap((step) => step.run_ids);
  for (const run of secondRuns) assert.ok(!firstRuns.includes(run));

  // 5. Unified management view lists both instances and their sessions.
  const management = await op("agent.management.view", {
    session_id: protocolSession,
  });
  assert.ok(management.instances.length >= 2);
  assert.ok(management.sessions.length >= 2);
  assert.equal(management.runtime_closed, false);

  // 6. Follow-up: a NEW run with an explicit digest-bound input snapshot.
  const priorRun = taskRows[0].run_ids[0];
  const researcherSession = management.sessions.find(
    (row) => row.name === "conv-researcher",
  ).agent_session_id;
  const followup = await op("agent.task.followup", {
    session_id: protocolSession,
    agent_session: researcherSession,
    task: "refine the prior answer",
    prior_run_id: priorRun,
    transcript_window: 8,
  });
  assert.equal(followup.continuation, "new_run_snapshot");
  assert.notEqual(followup.run_id, priorRun);
  assert.ok(followup.snapshot.snapshot_digest.length === 64);
  assert.equal(followup.snapshot.prior_run_id, priorRun);

  // 7. Same-run resume is rejected once the prior run is terminal.
  await opExpectError(
    "agent.task.resume",
    {
      session_id: protocolSession,
      agent_session: researcherSession,
      run_id: priorRun,
      input: "again",
    },
    "agent_task_not_resumable",
  );

  // 8. Budget exhaustion refuses the second delegation before it starts.
  const tight = JSON.parse(JSON.stringify(document));
  tight.budget.max_delegations = 1;
  await opExpectError(
    "agent.orchestration.execute",
    {
      session_id: protocolSession,
      execution_id: "tight-exec",
      document: tight,
    },
    "orchestration_budget_exhausted",
  );

  // 9. Bridge auth constraint remains enforced.
  const unauthenticated = await fetch(`${bridgeUrl}/api/session`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ request_id: "x", op: "ping", params: {} }),
  });
  assert.equal(unauthenticated.status, 401);

  const shutdown = await fetch(`${bridgeUrl}/api/shutdown`, {
    method: "POST",
    headers: { Authorization: "Bearer orch_secret" },
  });
  assert.equal(shutdown.status, 200);

  console.log("ORCHESTRATION_HEADLESS_OK");
  console.log(
    `delegations=${report.ledger.delegations_used} runs=${report.steps
      .flatMap((s) => s.run_ids)
      .length} model_calls=${report.ledger.model_calls_observed} tool_calls=${report.ledger.tool_calls_observed}`,
  );
} catch (error) {
  bridge.kill();
  console.error(error);
  process.exit(1);
}
