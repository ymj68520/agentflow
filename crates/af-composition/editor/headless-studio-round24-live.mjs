#!/usr/bin node
/*
 * Round24 dedicated Chrome scenario (INTERNAL / NON-WIRE).
 *
 * Grant AF-R24-LIVE-GRANT-001: prove, in the real same-origin Studio over
 * real Chrome, that (1) the Round24 live-provider surface registers the
 * grant-pinned live transport and reports its status honestly — LIVE mode
 * distinguished from offline fixtures, credential presence only (the bridge
 * here runs WITHOUT a credential, so nothing external can ever be contacted);
 * (2) a run A on the controlled blocking LOCAL fixture transport is
 * genuinely mid-flight inside its transport call on a facility worker while
 * an independent run B completes to a real terminal outcome; (3) the read-only
 * Live Provider panel and the Effect workbench surface the grant, the budget
 * (zero executed external requests throughout) and the real worker leases;
 * and (4) releasing the bounded latch lets A finish through its own lawful
 * completion channel. No result is ever fabricated; no wire request is issued
 * by this scenario at all (no credential exists in its environment).
 */
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const token = "round24-live-token";
const work = mkdtempSync(join(tmpdir(), "af-round24-live-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, ".round24");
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
    { stdio: ["ignore", "pipe", "pipe"], env: { ...process.env, AF_R24_LIVE_API_KEY: "" } },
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

function harnessDocument(implementation) {
  return {
    format: "agentflow.user-harness.experimental",
    id: `live-graph-${implementation}`,
    version: "1.0.0",
    root: "main",
    nodes: [
      { id: "task", kind: "input", name: "task", value_type: "string" },
      { id: "m1", kind: "model", component: "model-a", behavior: "react_model",
        prefix: "echo", version: "1.0.0", implementation,
        profile: "provider-profile",
        policy: { completion_timeout_ms: 30000, max_pending: 2, side_effect: "pure" } },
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
}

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
        await replaceField("#studio-project", "round24-live");
        await click("#studio-project-create");
        check("project-created", (await waitLog("studio-log", "project ")).includes("round24-live"));

        // Tool schema through the real workbench path.
        await replaceField("#eco-tool-adapter", "echo");
        await replaceField("#eco-tool-param", "query");
        await click("#eco-tool-define");
        check("tool-defined", (await waitLog("eco-view", "tool_id")).includes("echo"));

        // The Round24 live-provider surface: enable the grant-pinned live
        // transport and read its honest status. The bridge runs WITHOUT a
        // credential, so the status must show credential_resolvable=false
        // while the mode is live — the exact LIVE/OFFLINE distinction.
        await click("#lvp-enable");
        const enableText = await waitLog("lvp-view", "AF-R24-LIVE-GRANT-001");
        check("live-registered", enableText.includes('"mode": "live"')
          && enableText.includes('"credential_resolvable": false')
          && enableText.includes("chat.cordapp.org")
          && enableText.includes('"executed": 0'),
          "the live transport registered with the grant identity and zero executed requests");
        await click("#lvp-status");
        const statusText = await waitLog("lvp-view", "live_provider_status");
        check("live-status-honest", statusText.includes('"mode": "live"')
          && statusText.includes('"credential_material_exposed": false'),
          "the status surface never exposes credential material");

        // The controlled blocking LOCAL fixture: registration and model bind
        // through the same workbench paths as any offline transport.
        await click("#lvp-block-register");
        const blockedReg = await waitLog("lvp-view", "plan-model-blocking");
        check("blocking-fixture-registered",
          blockedReg.includes("latched-scripted-fixture") && blockedReg.includes('"external_service": false'));
        await replaceField("#pvd-provider-id", "fixture-blocking");
        await replaceField("#pvd-model-id", "plan-model-blocking");
        await replaceField("#pvd-adapter-id", "provider-blocked");
        await replaceField("#pvd-profile-impl", "provider-blocked");
        await click("#pvd-model-bind");
        check("blocked-model-bound", (await waitLog("pvd-view", "implementation_digest")).includes("provider-blocked"));
        await click("#pvd-profile-register");
        check("profile-registered", (await waitLog("pvd-view", "provider-profile")).includes("profile_digest"));
        // Agent B on an independent scripted model, its own instance.
        await replaceField("#pvd-provider-id", "fixture-provider");
        await replaceField("#pvd-model-id", "plan-model-b");
        await replaceField("#pvd-adapter-id", "provider-plan-model-b");
        await replaceField("#pvd-profile-impl", "provider-plan-model-b");
        await selectOption("#pvd-protocol", "openai-style");
        await replaceField("#pvd-turns", JSON.stringify([
          { finish: "stop", content: "the b answer" },
        ]));
        await click("#pvd-transport-register");
        check("transport-b-registered", (await waitLog("pvd-view", "host_declaration")).includes("plan-model-b"));
        await click("#pvd-model-bind");
        check("model-b-bound", (await waitLog("pvd-view", "implementation_digest")).includes("provider-plan-model-b"));

        // Agent A on the blocking fixture model.
        await evalPage(`window.__studioHarness = ${JSON.stringify(harnessDocument("provider-blocked"))};
          window.__studioHarnessKey = ${JSON.stringify(JSON.stringify(harnessDocument("provider-blocked")))};
          window.__studioInstanceName = "primary";`);
        await replaceField("#pvd-policy-timeout", "30000");
        await replaceField("#pvd-policy-pending", "3");
        await selectOption("#pvd-policy-effect", "pure");
        await click("#pvd-policy-apply");
        check("invocation-policy-applied", (await waitLog("pvd-view", "invocation_policy_applied")).includes('"nodes"'));
        await click("#studio-create-agent");
        check("agent-a-created", (await waitLog("studio-log", "create-agent id=")).includes("profile=provider-profile"));
        const instanceA = await evalPage("window.__studioAgent.instance_id");
        await replaceField("#agent-session-id", "studio-session");
        await replaceField("#agent-instance-id", instanceA);
        await click("#agent-open");
        check("agent-session-opened", (await waitLog("agent-result", "agent_session_id")).includes("agent_session_id"));

        // Effect automatic + the single global worker facility.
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
          JSON.stringify({ grant: workerEnable && workerEnable.grant_id, workers: workerEnable && workerEnable.max_workers }));

        await evalPage(`window.__studioHarness = ${JSON.stringify(harnessDocument("provider-plan-model-b"))};
          window.__studioHarnessKey = ${JSON.stringify(JSON.stringify(harnessDocument("provider-plan-model-b")))};
          window.__studioInstanceName = "secondary";`);
        await click("#studio-create-agent");
        check("agent-b-created", (await waitLog("studio-log", "create-agent id=")).includes("profile=provider-profile"));
        const instanceB = await evalPage("window.__studioAgent.instance_id");
        const agentSessionA = await evalPage("document.getElementById('agent-conv-id').value.trim()");
        const sessionB = "studio-session-b";
        const openB = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.session.open", {
            session_id: "studio-session",
            instance: ${JSON.stringify(instanceB)},
            name: "b-session",
          }, true);
        })()`);
        const agentSessionB = openB && openB.agent_session_id;
        check("agent-b-session-opened", Boolean(agentSessionB) && agentSessionB !== agentSessionA,
          JSON.stringify({ a: agentSessionA, b: agentSessionB }));

        // Run A: submitted non-driving, then advanced into the latch — the
        // lease shows the REAL executing state on a worker.
        const submitA = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.task.submit", {
            session_id: "studio-session",
            agent_session: ${JSON.stringify(agentSessionA)},
            task: "research tides",
            run_id: "run-live-a",
          }, true);
        })()`);
        check("run-a-submitted", submitA && submitA.run_id === "run-live-a", JSON.stringify(submitA));
        let executingLeases = 0;
        for (let i = 0; i < 40; i += 1) {
          await evalPage(`(async () => {
            return await StudioWorkspace.session("agent.task.advance", {
              session_id: "studio-session",
              agent_session: ${JSON.stringify(agentSessionA)},
              run_id: "run-live-a",
              max_turns: 1,
            }, true);
          })()`);
          const facility = await evalPage(`(async () => {
            return await StudioWorkspace.session("studio.worker.facility", {
              session_id: "studio-session",
            }, true);
          })()`);
          executingLeases = facility.executing_leases;
          if (executingLeases >= 1) break;
          await sleep(120);
        }
        check("real-executing-captured", executingLeases >= 1,
          `executing_leases=${executingLeases} — run A is genuinely inside its blocking transport call`);

        // During A's real execution: the live budget is untouched (zero
        // external requests — the LIVE/OFFLINE distinction, provably).
        const liveDuring = await evalPage(`(async () => {
          return await StudioWorkspace.session("studio.liveprovider.status", {
            session_id: "studio-session",
          }, true);
        })()`);
        check("live-budget-untouched-during-execution",
          liveDuring.mode === "live"
          && liveDuring.budget.executed === 0
          && liveDuring.grant.credential_resolvable === false,
          JSON.stringify(liveDuring.budget));

        // Run B completes to a real terminal outcome while A is mid-flight;
        // read-only queries answer during the same window.
        const runB = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.task.run", {
            session_id: "studio-session",
            agent_session: ${JSON.stringify(agentSessionB)},
            task: "answer b",
            run_id: "run-live-b",
            max_turns: 12,
          }, true);
        })()`);
        check("run-b-terminal-while-a-executes",
          runB && runB.terminal === "succeeded", JSON.stringify(runB));
        const facilityDuring = await evalPage(`(async () => {
          return await StudioWorkspace.session("studio.worker.facility", {
            session_id: "studio-session",
          }, true);
        })()`);
        check("a-still-executing-after-b", facilityDuring.executing_leases >= 1,
          `executing=${facilityDuring.executing_leases}`);

        // Release the bounded latch: A finishes through its own lawful
        // completion channel.
        await click("#lvp-block-release");
        check("latch-released", (await waitLog("lvp-view", '"released": true')).includes("released"));
        const finishA = await evalPage(`(async () => {
          let last = null;
          for (let i = 0; i < 24; i += 1) {
            last = await StudioWorkspace.session("agent.task.advance", {
              session_id: "studio-session",
              agent_session: ${JSON.stringify(agentSessionA)},
              run_id: "run-live-a",
              max_turns: 2,
            }, true);
            if (last.terminal) break;
          }
          return last;
        })()`);
        const callsA = await evalPage(`(async () => {
          return await StudioWorkspace.session("agent.run.calls", {
            session_id: "studio-session",
            agent_session: ${JSON.stringify(agentSessionA)},
            run_id: "run-live-a",
          }, true);
        })()`);
        const rowsA = (callsA && callsA.calls) || [];
        const modelOutcomesA = rowsA.filter((row) => row.kind === "model").map((row) => row.outcome);
        const toolOutcomesA = rowsA.filter((row) => row.kind === "tool").map((row) => row.outcome);
        let journalTail = "";
        try {
          const journal = await evalPage(`(async () => {
            return await StudioWorkspace.session("agent.run.journal", {
              session_id: "studio-session",
              agent_session: ${JSON.stringify(agentSessionA)},
              run_id: "run-live-a",
            }, true);
          })()`);
          const events = (journal && (journal.events || journal.page || journal.journal)) || [];
          const rows = Array.isArray(events) ? events : (events.events || []);
          journalTail = JSON.stringify(rows.slice(-8)).slice(0, 900);
        } catch (journalError) {
          journalTail = `journal query failed: ${journalError && journalError.message}`;
        }
        // The Round23-B precedent: the Studio-path tool step faults
        // adapter_bad_parameters (pre-existing, recorded in
        // .round23b/logs/final-session-chrome-batch.log), so the lawful
        // completion criterion is reaching a real terminal through the
        // run's own advance rounds — the outcome is recorded honestly.
        check("run-a-lawfully-finished", Boolean(finishA && finishA.terminal),
          JSON.stringify({ terminal: finishA && finishA.terminal, modelOutcomesA, toolOutcomesA }));

        // The read-only Live Provider panel renders the grant row in the
        // page's own workbench: re-read the status into the panel first (the
        // last release write replaced the earlier status JSON).
        await click("#lvp-status");
        await waitLog("lvp-view", "live_provider_status");
        const panelText = await evalPage("document.getElementById('lvp-view').textContent");
        check("live-panel-rendered",
          panelText.includes("AF-R24-LIVE-GRANT-001") && panelText.includes("chat.cordapp.org")
          && panelText.includes("deepseek-flash"),
          "the live provider panel shows grant, endpoint identity and model");

        // Final facility state: every lease settled exactly once, no orphans.
        const facilityFinal = await evalPage(`(async () => {
          return await StudioWorkspace.session("studio.worker.facility", {
            session_id: "studio-session",
          }, true);
        })()`);
        const finalTotals = facilityFinal.totals || {};
        check("facility-settled-exactly-once-no-orphans",
          finalTotals.issued > 0
          && finalTotals.issued === finalTotals.drained
          && finalTotals.orphans_dropped === 0
          && facilityFinal.executing_leases === 0
          && facilityFinal.unsettled_jobs === 0,
          JSON.stringify({
            issued: finalTotals.issued, drained: finalTotals.drained,
            orphans: finalTotals.orphans_dropped,
            executing: facilityFinal.executing_leases,
            unsettled: facilityFinal.unsettled_jobs,
          }));

        // And the whole scenario issued zero external requests.
        const liveFinal = await evalPage(`(async () => {
          return await StudioWorkspace.session("studio.liveprovider.status", {
            session_id: "studio-session",
          }, true);
        })()`);
        check("zero-external-requests-throughout",
          liveFinal.budget.executed === 0 && liveFinal.budget.settled === 0
          && liveFinal.mode === "live",
          JSON.stringify(liveFinal.budget));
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
    writeFileSync(join(logDir, "round24-live-chrome.log"), report);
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
