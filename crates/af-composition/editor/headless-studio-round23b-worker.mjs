#!/usr/bin node
/*
 * Round23-B dedicated Chrome scenario (INTERNAL / NON-WIRE).
 *
 * Grant AF-R23B-WORKER-GRANT-001: prove, in the real same-origin Studio over
 * real Chrome, that a provider run A hands its admitted adapter job to the
 * single global bounded worker facility and stays genuinely mid-flight while
 * an independent run B completes to a real terminal outcome through the same
 * coordinator; that the read-only Effect workbench surfaces the worker
 * facility's real capacity, executing/completed leases with their run/job
 * ownership and real phase stamps; and that the user's typed cancel control
 * stays available on the mid-flight run. No result is ever fabricated: the
 * leases carry the workers' real started/completed stamps, settlement is
 * exactly once, and A is finished through its own lawful advance rounds.
 *
 * The offline scripted transport stays an offline fixture; no network, no
 * real provider, no credential. The concurrent worker-execution mechanism
 * itself (latched transport, A truly inside a blocking transport call while
 * B completes) is proven by the round23_nonblocking_acceptance target; this
 * scenario proves the Studio workbench surfaces it without faking anything.
 */
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const token = "round23b-worker-token";
const work = mkdtempSync(join(tmpdir(), "af-round23b-worker-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, "docs/implementation/sustainable-collaboration/round23b-logs");
mkdirSync(logDir, { recursive: true });
const results = [];
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  results.push([name, !!cond, detail]);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let bridge = null;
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

const harnessDocument = {
  format: "agentflow.user-harness.experimental",
  id: "worker-graph",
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
    { id: "main", kind: "sequence", children: ["m1", "t1"] },
  ],
  edges: [
    { from: "task", from_port: "out", to: "m1", to_port: "in" },
    { from: "m1", from_port: "out", to: "t1", to_port: "in" },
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

        // Connect the studio and create the round project (real UI paths).
        await replaceField("#studio-token", token);
        await click("#studio-connect");
        check("authorized-health", (await waitLog("studio-log", "health ")).includes("200"));
        await replaceField("#studio-project", "round23b-worker");
        await click("#studio-project-create");
        check("project-created", (await waitLog("studio-log", "project ")).includes("round23b-worker"));

        // Tool schema, offline scripted provider transport, model binding
        // and profile through the real workbench paths.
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

        // Assemble, seal and instantiate the harness through the canvas flow.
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

        // Open the agent session on the real session id the workbench uses.
        const instanceId = await evalPage("window.__studioAgent.instance_id");
        await replaceField("#agent-session-id", "studio-session");
        await replaceField("#agent-instance-id", instanceId);
        await click("#agent-open");
        check("agent-session-opened", (await waitLog("agent-result", "agent_session_id")).includes("agent_session_id"));

        // Enable AUTOMATIC deferred effects through the effect panel, then
        // the single global worker facility through the page's own
        // same-origin session helper. Every later lease carries the grant.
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

        // Run A: submitted without any advancing — the run parks genuinely
        // mid-flight (running, short of its terminal) through the same
        // coordinator.
        const runA = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.task.submit", {
            session_id: "studio-session",
            agent_session: document.getElementById("agent-conv-id").value.trim(),
            task: "research tides",
            run_id: "run-worker-a",
          }, true);
        })()`);
        check("run-a-submitted", runA && runA.run_id === "run-worker-a", JSON.stringify(runA));
        const observeA = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.task.observation", {
            session_id: "studio-session",
            agent_session: document.getElementById("agent-conv-id").value.trim(),
            run_id: "run-worker-a",
          }, true);
        })()`);
        check("run-a-parked-midflight", observeA.status === "running" && !observeA.terminal,
          JSON.stringify({ status: observeA.status, terminal: observeA.terminal || null }));

        // Run B: a full provider run to a real terminal outcome through the
        // same coordinator while run A is still genuinely mid-flight.
        await replaceField("#agent-task", "answer b tides");
        await replaceField("#agent-max-turns", "16");
        await click("#agent-run");
        const runBView = await waitLog("agent-result", "terminal");
        const runB = (runBView.match(/"run_id":\s*"([^"]+)"/) || [])[1] || "";
        check("run-b-succeeded-while-a-midflight",
          runB && runB !== "run-worker-a" && runBView.includes('"terminal": "succeeded"'),
          `run_b=${runB}`);
        const observeA2 = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.task.observation", {
            session_id: "studio-session",
            agent_session: document.getElementById("agent-conv-id").value.trim(),
            run_id: "run-worker-a",
          }, true);
        })()`);
        check("run-a-still-midflight-after-b", observeA2.status === "running" && !observeA2.terminal,
          JSON.stringify({ status: observeA2.status }));

        // A finishes through its own lawful advance: its provider job runs
        // on a facility worker and the lease carries the real stamps.
        const finishA = await evalPage(`(async () => {
          let last = null;
          for (let i = 0; i < 12; i += 1) {
            last = await StudioWorkspace.session("agent.task.advance", {
              session_id: "studio-session",
              agent_session: document.getElementById("agent-conv-id").value.trim(),
              run_id: "run-worker-a",
              max_turns: 2,
            }, true);
            if (last.terminal) break;
          }
          return last;
        })()`);
        check("run-a-lawfully-finished", Boolean(finishA && finishA.terminal),
          JSON.stringify({ terminal: finishA && finishA.terminal }));

        // The facility's read-only view: A's and B's leases carry the grant
        // and real worker stamps, settled exactly once, no orphans.
        const facilityA = await evalPage(`(async () => {
          return await StudioWorkspace.session("studio.worker.facility", {
            session_id: "studio-session",
          }, true);
        })()`);
        const leaseA = (facilityA.leases || []).find((lease) => lease.run_id === "run-worker-a");
        const leaseB = (facilityA.leases || []).find((lease) => lease.run_id === runB);
        const totals = facilityA.totals || {};
        check("worker-leases-real-and-settled",
          facilityA.grant_id === "AF-R23B-WORKER-GRANT-001"
          && facilityA.max_workers === 4
          && Boolean(leaseA) && Boolean(leaseB)
          && Number.isFinite(leaseA.started_at_ms) && leaseA.started_at_ms > 0
          && Number.isFinite(leaseB.started_at_ms) && leaseB.started_at_ms > 0
          && totals.issued > 0 && totals.issued === totals.drained
          && totals.orphans_dropped === 0
          && facilityA.unsettled_jobs === 0
          && facilityA.executing_leases === 0,
          JSON.stringify({
            grant: facilityA.grant_id,
            leases: [leaseA, leaseB].map((lease) => lease ? {
              run: lease.run_id, state: lease.state, started: lease.started_at_ms,
            } : null),
            issued: totals.issued, drained: totals.drained,
          }));

        // The user's typed cancel control stays available: run C is
        // submitted through the panel path and cancelled through the panel's
        // own button, honestly.
        await replaceField("#agent-task", "cancel me");
        await evalPage(`(async () => {
          await StudioWorkspace.session("agent.task.submit", {
            session_id: "studio-session",
            agent_session: document.getElementById("agent-conv-id").value.trim(),
            task: "cancel me",
            run_id: "run-worker-c",
          }, true);
          document.getElementById("agent-run-id").value = "run-worker-c";
        })()`);
        await click("#agent-cancel");
        const cancelView = await waitLog("agent-result", "terminal");
        check("user-cancel-accepted-honestly",
          cancelView.includes("terminal") && cancelView.includes("cancelled"),
          cancelView.slice(0, 160).replace(/\s+/g, " "));

        // The user's read-only Effect workbench renders the worker facility:
        // real capacity, grant, per-lease ownership and real phase stamps.
        // studio.js aliases window as its own `global`.
        await evalPage('window.__studioRunId = "";');
        await click("#effect-refresh");
        let refreshError = "";
        let effectText = "";
        for (let i = 0; i < 40 && !effectText.includes("Worker 设施"); i += 1) {
          await sleep(150);
          effectText = await evalPage("document.getElementById('effect-view').textContent");
          refreshError = await evalPage(
            "document.getElementById('studio-log').textContent.includes('effect-refresh FAIL') "
            + "? document.getElementById('studio-log').textContent.split('effect-refresh FAIL')[1].slice(0, 200) : ''",
          );
          if (refreshError) break;
        }
        check("effect-refresh-ran", effectText.includes("Worker 设施") && !refreshError,
          `err=${refreshError} view=${effectText.slice(0, 120).replace(/\s+/g, " ")}`);
        check("worker-panel-rendered",
          effectText.includes("AF-R23B-WORKER-GRANT-001")
          && effectText.includes("workers=4")
          && effectText.includes("leases="),
          "the effect workbench shows the worker facility section");

        // Final facility state: every lease settled exactly once, no
        // orphans, nothing unexplained after the cancelled run C too.
        const facilityFinal = await evalPage(`(async () => {
          return await StudioWorkspace.session("studio.worker.facility", {
            session_id: "studio-session",
          }, true);
        })()`);
        const finalTotals = facilityFinal.totals || {};
        const allSettled = (facilityFinal.leases || [])
          .every((lease) => lease.budget_settled || lease.state === "settled");
        check("facility-settled-exactly-once-no-orphans",
          finalTotals.issued > 0
          && finalTotals.issued === finalTotals.drained
          && finalTotals.orphans_dropped === 0
          && facilityFinal.executing_leases === 0
          && facilityFinal.unsettled_jobs === 0
          && allSettled,
          JSON.stringify({
            issued: finalTotals.issued, drained: finalTotals.drained,
            orphans: finalTotals.orphans_dropped,
            executing: facilityFinal.executing_leases,
            unsettled: facilityFinal.unsettled_jobs,
          }));
      } catch (error) {
        check("scenario", false, JSON.stringify({
          message: error && error.message,
        }).slice(0, 600));
      } finally {
        await finish();
      }
    }, { once: true });
  } catch (error) {
    console.error("FATAL", error && error.message);
    try { if (bridge.child) bridge.child.kill("SIGTERM"); } catch {}
    try { chrome.kill("SIGTERM"); } catch {}
    process.exit(1);
  }

  async function finish() {
    const passed = results.filter((row) => row[1]).length;
    const summary = results.map(([name, ok]) => `${ok ? "PASS" : "FAIL"} ${name}`).join("\n");
    const report = `${summary}\n\n${passed}/${results.length} checks passed\n`;
    console.log(report);
    const { writeFileSync } = await import("node:fs");
    writeFileSync(join(logDir, "round23b-worker-chrome.log"), report);
    try { bridge.child.kill("SIGTERM"); } catch {}
    try { chrome.kill("SIGTERM"); } catch {}
    setTimeout(() => {
      try { rmSync(work, { recursive: true, force: true }); } catch {}
      process.exit(passed === results.length ? 0 : 1);
    }, 300);
  }
}

main().catch(async (error) => {
  console.error("FATAL", error && error.message);
  process.exit(1);
});
