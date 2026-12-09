#!/usr/bin node
/*
 * Dedicated real-browser + real-bridge scenario for the steppable
 * OrchestrationInstance lifecycle (goal §8 / §10 H).
 *
 * Part 1 drives a REAL af-bridge subprocess over loopback HTTP through the
 * exact workbench ops:
 *   prepare → start → repeated single-action advance → mid-state inspect
 *   → terminal succeeded, then a second instance through cancel → close.
 * Every fact comes from the Rust compiler/admission/reducer; the script only
 * posts envelopes and asserts committed responses.
 *
 * Part 2 loads orchestration.js in the real Google Chrome engine
 * (--headless=new --dump-dom, no npm dependency) and verifies the instance
 * panel renders a real inspect payload with source-mapped run/reservation
 * identities, shared-budget remaining values and the waiting phase.
 */
import { mkdirSync, writeFileSync, rmSync } from "node:fs";
import { spawn, spawnSync } from "node:child_process";
import assert from "node:assert/strict";
import vm from "node:vm";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");

const vmContext = { console, globalThis: undefined };
vmContext.globalThis = vmContext;
vm.createContext(vmContext);
vm.runInContext(
  // eslint-disable-next-line no-restricted-imports
  (await import("node:fs")).readFileSync(join(here, "orchestration.js"), "utf8"),
  vmContext,
);
const Orch = vmContext.OrchestrationWorkbench;

const bridge = spawn(bridgeBin, ["--port", "0", "--token", "instance_secret"], {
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
        Authorization: "Bearer instance_secret",
      },
      body: JSON.stringify({ request_id: `i-${seq}`, op: name, params }),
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

  const protocolSession = "headless-instance";
  await op("session.create", { session_id: protocolSession });
  const boot = await op("agent.registry.bootstrap", { session_id: protocolSession });
  assert.ok(boot.model_adapters >= 2);

  const harness = await op("harness.instantiate", {
    session_id: protocolSession,
    template: "react",
    name: "inst-react",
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

  const document = Orch.buildHandoffDocument({
    id: "instance-team",
    entryTask: "research tides",
    agents: [
      { node: "researcher", definition: "researcher", instanceName: "researcher-inst" },
      { node: "writer", definition: "writer", instanceName: "writer-inst" },
    ],
    chain: ["researcher", "writer"],
  });

  // --- Part 1a: retained instance over bounded single-action advances ------
  const envelopes = Orch.instanceEnvelopes(
    protocolSession,
    "collab-headless",
    document,
    "exec-headless",
  );
  assert.equal(envelopes.prepare.op, Orch.INSTANCE_OPS.prepare);
  const prepared = await op(envelopes.prepare.op, envelopes.prepare.params);
  assert.equal(prepared.phase, "prepared");
  assert.equal(prepared.history.length, 0);

  const listed = await op(Orch.INSTANCE_OPS.list, { session_id: protocolSession });
  assert.equal(listed.instances.length, 1);

  const started = await op(Orch.INSTANCE_OPS.start, {
    session_id: protocolSession,
    instance_id: "collab-headless",
  });
  assert.equal(started.phase, "running");

  let sawMidState = false;
  let guard = 0;
  let terminal = null;
  while (guard < 100) {
    const advance = await op(Orch.INSTANCE_OPS.advance, {
      session_id: protocolSession,
      instance_id: "collab-headless",
      max_actions: 1,
    });
    // Inspection is read-only: two consecutive inspects are identical and
    // start no business call.
    const inspect1 = await op(Orch.INSTANCE_OPS.inspect, {
      session_id: protocolSession,
      instance_id: "collab-headless",
    });
    const inspect2 = await op(Orch.INSTANCE_OPS.inspect, {
      session_id: protocolSession,
      instance_id: "collab-headless",
    });
    assert.deepEqual(inspect1, inspect2);
    if (!["succeeded", "failed", "cancelled"].includes(advance.phase)) {
      sawMidState = true;
      assert.ok(inspect1.advance_count >= 1);
    }
    terminal = advance.phase;
    if (advance.phase === "succeeded") break;
    guard += 1;
  }
  assert.equal(terminal, "succeeded");
  assert.ok(sawMidState, "observed a non-terminal intermediate phase");

  const finalInspect = await op(Orch.INSTANCE_OPS.inspect, {
    session_id: protocolSession,
    instance_id: "collab-headless",
  });
  const runIds = new Set(finalInspect.history.map((row) => row.run_id));
  assert.equal(runIds.size, 2, "two distinct retained child runs");
  assert.ok(finalInspect.history.every((row) => row.terminal === "succeeded"));
  // Every reservation settled and the unused allowance returned.
  assert.ok(finalInspect.ledger.reservations.length >= 2);
  assert.ok(
    finalInspect.ledger.reservations.every((row) => row.phase === "settled"),
  );
  assert.equal(finalInspect.ledger.model_calls_reserved, 0);
  assert.ok(finalInspect.ledger.model_calls_remaining > 0);

  // Advancing a terminal instance is rejected explicitly.
  try {
    await op(Orch.INSTANCE_OPS.advance, {
      session_id: protocolSession,
      instance_id: "collab-headless",
      max_actions: 1,
    });
    assert.fail("terminal advance must be rejected");
  } catch (error) {
    assert.equal(error.code, "orchestration_instance_terminal");
  }

  const closed = await op(Orch.INSTANCE_OPS.close, {
    session_id: protocolSession,
    instance_id: "collab-headless",
  });
  assert.equal(closed.closed, true);

  // --- Part 1b: a second instance through the cancel path ------------------
  const cancelEnvelopes = Orch.instanceEnvelopes(
    protocolSession,
    "collab-cancel",
    document,
    "exec-cancel",
  );
  await op(cancelEnvelopes.prepare.op, cancelEnvelopes.prepare.params);
  await op(Orch.INSTANCE_OPS.start, {
    session_id: protocolSession,
    instance_id: "collab-cancel",
  });
  await op(Orch.INSTANCE_OPS.advance, {
    session_id: protocolSession,
    instance_id: "collab-cancel",
    max_actions: 1,
  });
  const cancelView = await op(Orch.INSTANCE_OPS.cancel, {
    session_id: protocolSession,
    instance_id: "collab-cancel",
  });
  assert.equal(cancelView.cancel_requested, true);
  let cancelPhase = cancelView.phase;
  let cancelGuard = 0;
  while (cancelPhase !== "cancelled" && cancelGuard < 50) {
    const view = await op(Orch.INSTANCE_OPS.advance, {
      session_id: protocolSession,
      instance_id: "collab-cancel",
      max_actions: 4,
    });
    cancelPhase = view.phase;
    cancelGuard += 1;
  }
  assert.equal(cancelPhase, "cancelled");
  // Repeated cancellation is idempotent.
  const again = await op(Orch.INSTANCE_OPS.cancel, {
    session_id: protocolSession,
    instance_id: "collab-cancel",
  });
  assert.equal(again.phase, "cancelled");
  await op(Orch.INSTANCE_OPS.close, {
    session_id: protocolSession,
    instance_id: "collab-cancel",
  });

  // --- Part 2: real Chrome rendering of the instance panel -----------------
  const sampleInspect = {
    instance_id: "collab-dom",
    execution_id: "exec-dom",
    document_digest: "doc-1",
    binding_digest: "bind-1",
    phase: "waiting",
    cancel_requested: false,
    closed: false,
    advance_count: 3,
    drivers: [
      {
        step_id: "seq-handoff",
        kind: "sequence",
        done: false,
        controllers: [
          {
            task_id: "t-researcher-1",
            node: "researcher",
            role: "sequence",
            state: "active",
            attempts: 1,
            active: {
              session_id: "agent-sess-1",
              run_id: "run-dom-0001",
              reservation_id: "collab-dom:t-researcher-1:a1:s1",
              delegation_seq: 1,
              attempt_no: 1,
              role: "sequence",
              state: "active",
            },
            terminal: null,
          },
        ],
        terminal: null,
      },
    ],
    results: {},
    history: [
      {
        task_id: "t-researcher-1",
        role: "sequence",
        attempt_no: 1,
        session_id: "agent-sess-1",
        run_id: "run-dom-0001",
        reservation_id: "collab-dom:t-researcher-1:a1:s1",
        delegation_seq: 1,
        terminal: null,
        result: null,
        error: null,
        model_used: 0,
        tool_used: 1,
      },
    ],
    reports: [],
    ledger: {
      max_delegations: 16,
      delegations_used: 1,
      max_depth: 4,
      max_depth_seen: 1,
      max_tasks: 32,
      tasks_started: 1,
      model_calls_cap: 64,
      model_calls_observed: 0,
      model_calls_reserved: 1,
      model_calls_remaining: 63,
      tool_calls_cap: 64,
      tool_calls_observed: 1,
      tool_calls_reserved: 2,
      tool_calls_remaining: 61,
      refusals: [],
      reservations: [
        {
          id: "collab-dom:t-researcher-1:a1:s1",
          run_id: "run-dom-0001",
          model_reserved: 1,
          tool_reserved: 2,
          phase: "bound",
          settled_model: null,
          settled_tool: null,
        },
      ],
      metering: "structural_budget_not_token_usage",
    },
    terminal_error: null,
  };

  const outDir = "/tmp/af-instance-browser";
  mkdirSync(outDir, { recursive: true });
  const harnessPath = join(outDir, "harness.html");
  const harnessHtml = `<!doctype html><html><head><meta charset="utf-8">
<link rel="stylesheet" href="file://${here}/styles.css"></head><body>
<div id="orch-panel"><div id="orch-instance-view"></div></div>
<script src="file://${here}/orchestration.js"></script>
<script>
const results = [];
const check = (name, cond) => results.push([name, !!cond]);
try {
  check("instance ops exported", typeof OrchestrationWorkbench.INSTANCE_OPS === "object");
  check("prepare op name", OrchestrationWorkbench.INSTANCE_OPS.prepare === "agent.orchestration.instance.prepare");
  check("advance op name", OrchestrationWorkbench.INSTANCE_OPS.advance === "agent.orchestration.instance.advance");
  const html = OrchestrationWorkbench.renderInstance(${JSON.stringify(sampleInspect)});
  document.getElementById("orch-instance-view").innerHTML = html;
  const view = document.getElementById("orch-instance-view");
  check("phase rendered", view.innerHTML.includes("waiting"));
  check("real run id rendered", view.innerHTML.includes("run-dom-0001"));
  check("reservation id rendered", view.innerHTML.includes("collab-dom:t-researcher-1:a1:s1"));
  check("reservation phase rendered", view.innerHTML.includes("bound"));
  check("model remaining rendered", view.innerHTML.includes("remaining 63"));
  check("tool reserved rendered", view.innerHTML.includes("reserved 2"));
  check("no fabricated success", !view.innerHTML.includes("orch-status-succeeded"));
  const env = OrchestrationWorkbench.instanceEnvelopes("s", "i", {}, "e");
  check("envelope op", env.advance(1).op === "agent.orchestration.instance.advance");
  check("envelope bounded", env.advance(1).params.max_actions === 1);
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
  writeFileSync(harnessPath, harnessHtml);

  const chromeBin = process.env.CHROME_BIN || "google-chrome";
  const chrome = spawnSync(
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
  if (chrome.error) {
    rmSync(outDir, { recursive: true, force: true });
    console.error(`chrome unavailable (${chrome.error.message}); real-browser verification skipped`);
    process.exit(2);
  }
  const match = chrome.stdout.match(/<pre id="browser-result">(.*?)<\/pre>/s);
  assert.ok(match, "browser result element missing; chrome output:\n" + chrome.stdout.slice(0, 500));
  const outcome = JSON.parse(match[1]);
  for (const [name, ok] of outcome.results) {
    console.log(`${ok ? "PASS" : "FAIL"} ${name}`);
  }
  assert.equal(outcome.ok, true, "one or more browser checks failed");
  rmSync(outDir, { recursive: true, force: true });

  console.log("ORCH_INSTANCE_HEADLESS_OK");
} finally {
  bridge.kill();
}
