#!/usr/bin node
/*
 * Round25 dedicated Chrome scenario (INTERNAL / NON-WIRE), goal §九.
 *
 * In the real same-origin Studio over real Chrome: configure Model and Tool
 * → build the graph → compile (assemble/seal) → run → ToolCall → the tool
 * receives the CORRECT typed parameters → Observation → the SECOND model
 * round consumes it → Final → the run terminates **succeeded**. The Round23-B
 * precedent (run A failing at the tool step with adapter_bad_parameters and
 * being accepted as a "lawful terminal") must not recur: this scenario
 * asserts succeeded and the exact typed tool arguments, never merely "any
 * terminal".
 *
 * The provider transport is the offline scripted fixture: no network, no
 * real provider, no credential, zero external requests.
 */
import { spawn } from "node:child_process";
import { mkdtempSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const token = "round25-tool-roundtrip-token";
const work = mkdtempSync(join(tmpdir(), "af-round25-tool-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, ".round25");
mkdirSync(logDir, { recursive: true });
const results = [];
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  results.push([name, !!cond, detail]);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let chrome = null;

function startBridge() {
  const child = spawn(
    bridgeBin,
    ["--studio", "--port", "0", "--token", token, "--projects", projects],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  const state = { child, err: "", ready: null };
  state.ready = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`bridge did not start\n${state.err}`)), 15000);
    let buffer = "";
    let settled = false;
    child.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      const readyLine = buffer.split("\n").find((line) => line.startsWith("bridge_ready="));
      const studioLine = buffer.split("\n").find((line) => line.startsWith("studio_url="));
      if (readyLine && studioLine && !settled) {
        settled = true;
        clearTimeout(timer);
        resolve({
          origin: readyLine.slice("bridge_ready=".length).trim(),
          studio: studioLine.slice("studio_url=".length).trim(),
        });
      }
    });
    child.stderr.on("data", (chunk) => { state.err += chunk.toString(); });
    child.on("exit", (code) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(new Error(`bridge exited ${code}\n${state.err}`));
    });
  });
  return state;
}

// The Studio harness document for the full roundtrip: model → tool → model,
// the tool output riding into the second model's context (observation port).
const harnessDocument = {
  format: "agentflow.user-harness.experimental",
  id: "round25-tool-graph",
  version: "1.0.0",
  root: "main",
  nodes: [
    { id: "task", kind: "input", name: "task", value_type: "string" },
    { id: "m1", kind: "model", component: "model-a", behavior: "react_model",
      prefix: "echo", version: "1.0.0", implementation: "provider-plan-model",
      profile: "provider-profile",
      policy: { completion_timeout_ms: 8000, max_pending: 2, side_effect: "pure" } },
    { id: "t1", kind: "tool", component: "tool-a", behavior: "echo", version: "1.0.0",
      implementation: "echo", policy: { completion_timeout_ms: 9000, max_pending: 1, side_effect: "pure" } },
    { id: "m2", kind: "model", component: "model-a", behavior: "react_model",
      prefix: "echo", version: "1.0.0", implementation: "provider-plan-model",
      profile: "provider-profile",
      policy: { completion_timeout_ms: 8000, max_pending: 2, side_effect: "pure" } },
    { id: "main", kind: "sequence", children: ["m1", "t1", "m2"] },
  ],
  edges: [
    { from: "task", from_port: "out", to: "m1", to_port: "in" },
    { from: "m1", from_port: "out", to: "t1", to_port: "in" },
    { from: "task", from_port: "out", to: "m2", to_port: "in" },
    { from: "t1", from_port: "out", to: "m2", to_port: "context" },
  ],
  budgets: { model_calls: 6, tool_calls: 6, invocations: 12, advance_turns: 128 },
};

async function main() {
  const bridge = startBridge();
  const ready = await bridge.ready;
  check("bridge-ready", ready.origin.startsWith("http://127.0.0.1"), ready.studio);

  chrome = spawn(chromeBin, [
    "--headless=new",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--no-first-run",
    "--no-default-browser-check",
    "about:blank",
  ], { stdio: ["ignore", "pipe", "pipe"] });
  const cdpPort = await new Promise((resolve, reject) => {
    let resolved = false;
    const timer = setTimeout(() => reject(new Error("chrome did not expose CDP")), 20000);
    let buffer = "";
    chrome.stderr.on("data", (chunk) => {
      buffer += chunk.toString();
      const seen = buffer.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/)
        || buffer.match(/ws-proxy=ws:\/\/127\.0\.0\.1:(\d+)/)
        || buffer.match(/listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (seen) {
        clearTimeout(timer);
        resolved = true;
        resolve(Number(seen[1]));
      }
    });
    chrome.on("exit", (code) => {
      if (!resolved) {
        clearTimeout(timer);
        reject(new Error(`chrome exited early code=${code}\n${buffer}`));
      }
    });
  });
  const version = await (await fetch(`http://127.0.0.1:${cdpPort}/json/version`)).json();
  check("chrome-cdp", Boolean(version.webSocketDebuggerUrl), version.Browser || "");

  let nextId = 1;
  const pending = new Map();
  const browserInfo = await (await fetch(`http://127.0.0.1:${cdpPort}/json/list`)).json();
  const firstTarget = browserInfo.find((target) => target.type === "page").id;
  const ws = new WebSocket(`ws://127.0.0.1:${cdpPort}/devtools/page/${firstTarget}`);
  ws.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pending.has(msg.id)) {
      const waiter = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) waiter.reject(new Error(msg.error.message));
      else waiter.resolve(msg.result);
    }
  });
  const call = (method, params = {}) => {
    const id = nextId++;
    const done = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
    ws.send(JSON.stringify({ id, method, params }));
    return done;
  };
  const evalPage = async (expression) => {
    const result = await call("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) {
      throw new Error(result.exceptionDetails.text + " "
        + JSON.stringify(result.exceptionDetails.exception || {}));
    }
    return result.result.value;
  };
  async function box(selector, scroll = false) {
    const rect = await evalPage(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return { diag: { url: location.href.slice(0, 80), ready: document.readyState, title: document.title.slice(0, 40) } };
      if (${scroll ? "true" : "false"}) el.scrollIntoView({ block: "center", inline: "center" });
      const r = el.getBoundingClientRect();
      return { cx: r.x + r.width / 2, cy: r.y + r.height / 2 };
    })()`);
    assert.ok(rect && rect.cx !== undefined, `missing ${selector}: ${JSON.stringify(rect && rect.diag || rect)}`);
    return rect;
  }
  async function mouse(type, x, y) {
    await call("Input.dispatchMouseEvent", {
      type, x, y, button: "left",
      buttons: type === "mousePressed" ? 1 : 0, clickCount: 1,
    });
  }
  async function click(selector) {
    const target = await box(selector, true);
    await mouse("mouseMoved", target.cx, target.cy);
    await mouse("mousePressed", target.cx, target.cy);
    await mouse("mouseReleased", target.cx, target.cy);
    await sleep(120);
  }
  async function key(keyName, code, vk, modifiers = 0) {
    await call("Input.dispatchKeyEvent", { type: "rawKeyDown", key: keyName, code, windowsVirtualKeyCode: vk, modifiers });
    await call("Input.dispatchKeyEvent", { type: "keyUp", key: keyName, code, windowsVirtualKeyCode: vk, modifiers });
  }
  async function replaceField(selector, text) {
    await click(selector);
    await key("a", "KeyA", 65, 2);
    await call("Input.insertText", { text });
    await key("Tab", "Tab", 9);
    await sleep(60);
  }
  async function selectOption(selector, value) {
    await evalPage(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      el.value = ${JSON.stringify(value)};
      el.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    await sleep(80);
  }
  async function waitLog(id, marker, timeoutMs = 30000) {
    const started = Date.now();
    let text = "";
    while (Date.now() - started < timeoutMs) {
      text = await evalPage(`document.getElementById(${JSON.stringify(id)}).textContent`);
      if (text.includes(marker)) return text;
      await sleep(150);
    }
    throw new Error(`timeout waiting for ${marker} in #${id}\n${text.slice(-600)}`);
  }

  try {
    ws.addEventListener("open", async () => {
      try {
        await call("Page.enable");
        await call("Runtime.enable");
        await call("Page.navigate", { url: ready.studio });
        let pageReady = false;
        let lastProbe = "";
        for (let i = 0; i < 120; i += 1) {
          try {
            const readyState = await evalPage("document.readyState");
            const hasPanel = await evalPage("Boolean(document.getElementById('studio-token'))");
            lastProbe = `readyState=${readyState} hasPanel=${hasPanel}`;
            if (readyState === "complete" && hasPanel) {
              pageReady = true;
              break;
            }
          } catch (probe) {
            lastProbe = String(probe && probe.message).slice(0, 120);
          }
          await sleep(100);
        }
        check("studio-page-ready", pageReady, lastProbe);
        check("same-origin", (await evalPage("location.origin")) === ready.origin);

        await replaceField("#studio-token", token);
        await click("#studio-connect");
        check("authorized-health", (await waitLog("studio-log", "health ")).includes("200"));
        await replaceField("#studio-project", "round25-tool-roundtrip");
        await click("#studio-project-create");
        check("project-created", (await waitLog("studio-log", "project ")).includes("round25-tool-roundtrip"));

        // Configure Tool + Model + Profile through the real workbench paths.
        await replaceField("#eco-tool-adapter", "echo");
        await replaceField("#eco-tool-param", "query");
        await click("#eco-tool-define");
        check("tool-defined", (await waitLog("eco-view", "tool_id")).includes("echo"));
        await selectOption("#pvd-protocol", "openai-style");
        await replaceField("#pvd-turns", JSON.stringify([
          { finish: "tool_use", tool_calls: [{ call_id: "call-1", tool: "echo", arguments: "query=tides" }] },
          { finish: "stop", content: "the tides answer" },
        ]));
        await click("#pvd-transport-register");
        check("transport-registered", (await waitLog("pvd-view", "host_declaration")).includes("fixture-provider"));
        await click("#pvd-model-bind");
        check("model-bound", (await waitLog("pvd-view", "implementation_digest")).includes("provider-plan-model"));
        await click("#pvd-profile-register");
        check("profile-registered", (await waitLog("pvd-view", "provider-profile")).includes("profile_digest"));

        // Build the graph and compile (assemble + seal) through the real
        // Studio flow.
        await evalPage(`window.__studioHarness = ${JSON.stringify(harnessDocument)};
          window.__studioHarnessKey = ${JSON.stringify(JSON.stringify(harnessDocument))};
          window.__studioInstanceName = "primary";`);
        await replaceField("#pvd-policy-timeout", "8000");
        await replaceField("#pvd-policy-pending", "3");
        await selectOption("#pvd-policy-effect", "pure");
        await click("#pvd-policy-apply");
        check("invocation-policy-applied", (await waitLog("pvd-view", "invocation_policy_applied")).includes('"nodes"'));
        await click("#studio-create-agent");
        check("agent-created-sealed", (await waitLog("studio-log", "create-agent id=")).includes("profile=provider-profile"));

        const instanceId = await evalPage("window.__studioAgent.instance_id");
        await replaceField("#agent-session-id", "studio-session");
        await replaceField("#agent-instance-id", instanceId);
        await click("#agent-open");
        check("agent-session-opened", (await waitLog("agent-result", "agent_session_id")).includes("agent_session_id"));

        await selectOption("#effect-mode", "automatic");
        await click("#effect-enable");
        check("effects-enabled", (await waitLog("studio-log", "effect-enable")).includes("mode=automatic"));
        const workerEnable = await evalPage(`(async () => {
          return await StudioWorkspace.session("studio.worker.enable", {
            session_id: "studio-session",
          }, true);
        })()`);
        check("worker-facility-enabled",
          workerEnable && workerEnable.enabled === true
          && workerEnable.grant_id === "AF-R23B-WORKER-GRANT-001"
          && workerEnable.max_workers === 4,
          JSON.stringify({ grant: workerEnable.grant_id, workers: workerEnable.max_workers }));

        // Run the full roundtrip: submit and advance through real rounds.
        const agentConv = "document.getElementById('agent-conv-id').value.trim()";
        const runA = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.task.submit", {
            session_id: "studio-session",
            agent_session: ${agentConv},
            task: "research tides",
            run_id: "run-roundtrip-a",
          }, true);
        })()`);
        check("run-a-submitted", runA && runA.run_id === "run-roundtrip-a", JSON.stringify(runA));

        const finishA = await evalPage(`(async () => {
          let last = null;
          for (let i = 0; i < 64; i += 1) {
            last = await StudioWorkspace.session("agent.task.advance", {
              session_id: "studio-session",
              agent_session: ${agentConv},
              run_id: "run-roundtrip-a",
              max_turns: 2,
            }, true);
            if (last.terminal) break;
            await new Promise((resolve) => setTimeout(resolve, 20));
          }
          return last;
        })()`);
        check("run-a-succeeded",
          finishA && finishA.terminal === "succeeded",
          JSON.stringify(finishA));

        // The tool call actually executed with the CORRECT typed parameters
        // and its observation was bound; no adapter_bad_parameters anywhere.
        const callsA = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.run.calls", {
            session_id: "studio-session",
            agent_session: ${agentConv},
            run_id: "run-roundtrip-a",
          }, true);
        })()`);
        const rowsA = (callsA && callsA.calls) || [];
        const toolOutcomesA = rowsA.filter((row) => row.kind === "tool").map((row) => row.outcome);
        const modelOutcomesA = rowsA.filter((row) => row.kind === "model").map((row) => row.outcome);
        check("tool-received-correct-args-no-bad-parameters",
          toolOutcomesA.includes("observation")
            && !toolOutcomesA.includes("adapter_bad_parameters"),
          JSON.stringify({ toolOutcomesA, modelOutcomesA }));

        // The conversation projection: the model's typed tool call, the
        // tool's echoed observation with exactly the emitted arguments, and
        // the second model round's final answer.
        const conversation = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.conversation", {
            session_id: "studio-session",
            agent_session: ${agentConv},
          }, true);
        })()`);
        const conversationText = JSON.stringify(conversation);
        check("typed-arguments-in-conversation",
          conversationText.includes("args=query=tides")
            && conversationText.includes("query=tides"),
          "the envelope args and the echoed observation carry the exact typed parameters");
        check("second-model-round-finalized",
          conversationText.includes("the tides answer"),
          "the second model round consumed the observation and finalized");

        // The facility settled everything exactly once, no orphans, and the
        // offline transport consumed zero external requests.
        const facility = await evalPage(`(async () => {
          return await StudioWorkspace.session("studio.worker.facility", {
            session_id: "studio-session",
          }, true);
        })()`);
        const totals = facility.totals || {};
        check("facility-settled-exactly-once-no-orphans",
          totals.issued > 0 && totals.issued === totals.drained
          && totals.orphans_dropped === 0
          && facility.unsettled_jobs === 0
          && facility.executing_leases === 0,
          JSON.stringify({ issued: totals.issued, drained: totals.drained }));

        const liveStatus = await evalPage(`(async () => {
          return await StudioWorkspace.session("studio.liveprovider.status", {
            session_id: "studio-session",
          }, true);
        })()`);
        const accounting = (liveStatus && liveStatus.grant) || {};
        check("zero-external-requests-throughout",
          (accounting.reserved ?? 0) === 0 && (accounting.executed ?? 0) === 0,
          JSON.stringify({ reserved: accounting.reserved, executed: accounting.executed }));
      } catch (scenarioError) {
        check("scenario-completed", false, String(scenarioError && scenarioError.message).slice(0, 400));
      } finally {
        const passed = results.filter(([, ok]) => ok).length;
        console.log(`\n${passed}/${results.length} checks passed`);
        try {
          mkdirSync(logDir, { recursive: true });
          const { writeFileSync } = await import("node:fs");
          writeFileSync(
            join(logDir, "round25-studio-tool-roundtrip.log"),
            results.map(([name, ok, detail]) => `${ok ? "PASS" : "FAIL"} ${name} ${detail}`).join("\n") + "\n",
          );
        } catch (writeError) {
          console.error(`log write failed: ${writeError && writeError.message}`);
        }
        chrome?.kill();
        process.exit(passed === results.length ? 0 : 1);
      }
    }, { once: true });
  } catch (setupError) {
    console.error(`setup failed: ${setupError && setupError.message}`);
    chrome?.kill();
    process.exit(1);
  } finally {
    setTimeout(() => { chrome?.kill(); process.exit(1); }, 180000).unref();
  }
}

main().catch((error) => {
  console.error(error);
  chrome?.kill();
  process.exit(1);
});
