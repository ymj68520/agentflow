#!/usr/bin/env node
/* Round38 package acceptance: minimal same-origin Chrome scenario driven
 * FROM the installed package entry (af-launch spawned bridge). Phase A:
 * connect with the launcher token, load the three complete applications,
 * run real local-data tasks with backend-verified results, observe the real
 * worker facility, prepare/start/advance/hibernate one real durable
 * collaboration (app B's own durable team), then close the host through the
 * product UI. Phase B (after the launcher relaunch): reconnect, re-open the
 * persisted app C session, restore the collaboration, advance to a real
 * terminal, verify zero duplicate receipts and read-only replay with zero
 * business calls, and read the sanitized diagnostics export. No forced
 * termination, no fixed receipts, no fabricated success. */
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import assert from "node:assert/strict";

const phase = process.env.R38_PHASE;
const base = process.env.R38_BASE_URL;
const token = process.env.R38_TOKEN;
const sessionNamespace = process.env.R38_SESSION_NAMESPACE;
const resultPath = process.env.R38_RESULT_PATH;
const profile = process.env.R38_CHROME_PROFILE;
const evidenceDir = process.env.R38_EVIDENCE_DIR;
const collabId = process.env.R38_COLLAB_ID || "";
const priorRunC = process.env.R38_PRIOR_RUN_C || "";
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
assert.ok(phase && base && token && sessionNamespace && resultPath && profile && evidenceDir);
mkdirSync(evidenceDir, { recursive: true });

const checks = [];
const artifacts = {
  phase,
  appBSession: "",
  runSearcher: "",
  runAppA: "",
  runAppC: "",
  agentSessionC: "",
  collabId: collabId,
  collabRuns: [],
  projectExportAssets: 0,
  latencies: { navigationMs: 0, taskAdvanceMs: 0, reopenMs: 0 },
};
const check = (name, condition, detail = "") => {
  const passed = Boolean(condition);
  checks.push({ name, passed, detail: String(detail).slice(0, 700) });
  console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` ${String(detail).slice(0, 240)}` : ""}`);
};
let chrome;
let browserWs;
let pageWs;
let nextId = 1;
const pending = new Map();
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function wsSend(socket, method, params = {}) {
  const id = nextId++;
  const done = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
  socket.send(JSON.stringify({ id, method, params }));
  return done;
}
function wireSocket(socket) {
  socket.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
    if (message.id && pending.has(message.id)) {
      const { resolve, reject } = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) reject(new Error(message.error.message));
      else resolve(message.result);
    }
  });
}
async function evaluate(expression) {
  const result = await wsSend(pageWs, "Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
  return result.result.value;
}
async function rpc(op, params = {}) {
  return evaluate(`window.StudioWorkspace.session(${JSON.stringify(op)}, {session_id:"studio-session",...${JSON.stringify(params)}}, true)`);
}
async function waitFor(expression, timeoutMs = 45000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (await evaluate(expression)) return true;
    await sleep(120);
  }
  throw new Error(`waitFor timeout: ${expression.slice(0, 120)}`);
}
async function click(selector) {
  const point = await evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return null;
    el.scrollIntoView({block:'center'});
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return null;
    return {x:r.x+r.width/2,y:r.y+r.height/2};
  })()`);
  assert.ok(point, `missing or invisible ${selector}`);
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mousePressed", ...point, button: "left", buttons: 1, clickCount: 1 });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseReleased", ...point, button: "left", buttons: 0, clickCount: 1 });
  await sleep(220);
}
async function clickByText(text) {
  const point = await evaluate(`(() => {
    const el = [...document.querySelectorAll("button")].find((row) => row.textContent.trim() === ${JSON.stringify(text)} && !row.closest("[hidden]"));
    if (!el) return null;
    el.scrollIntoView({block:'center'});
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return null;
    return {x:r.x+r.width/2,y:r.y+r.height/2};
  })()`);
  assert.ok(point, `missing button by text ${text}`);
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mousePressed", ...point, button: "left", buttons: 1, clickCount: 1 });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseReleased", ...point, button: "left", buttons: 0, clickCount: 1 });
  await sleep(220);
}
async function key(key, code, virtualKey) {
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key, code, windowsVirtualKeyCode: virtualKey });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: virtualKey });
}
async function replaceField(selector, text) {
  await click(selector);
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  await key("a", "KeyA", 65);
  await wsSend(pageWs, "Input.insertText", { text });
  await key("Tab", "Tab", 9);
  const actual = await evaluate(`document.querySelector(${JSON.stringify(selector)}).value`);
  assert.equal(actual, text, `field did not commit: ${selector}`);
}
async function selectByValue(selector, value) {
  const index = await evaluate(`(() => {
    const select = document.querySelector(${JSON.stringify(selector)});
    return [...select.options].findIndex((option) => option.value === ${JSON.stringify(value)});
  })()`);
  assert.ok(index >= 0, `missing option ${value} on ${selector}`);
  await click(selector);
  await key("Home", "Home", 36);
  for (let i = 0; i < index; i += 1) await key("ArrowDown", "ArrowDown", 40);
  await key("Enter", "Enter", 13);
}
async function activate(name) {
  await click(`#product-nav-${name}`);
  await waitFor(`document.getElementById("product-${name}") && !document.getElementById("product-${name}").hidden`);
}
async function capture(name) {
  const shot = await wsSend(pageWs, "Page.captureScreenshot", { format: "png" });
  writeFileSync(`${evidenceDir}/${name}.png`, Buffer.from(shot.data, "base64"));
}
async function openApp(choice, expectedAgents, expectedAssets) {
  await activate("home");
  await selectByValue("#app-example-select", choice);
  await click("#load-app-example");
  await sleep(1000);
  const projectName = { appa: "app-a-research", appb: "app-b-team", appc: "app-c-persistent-agent" }[choice];
  try {
    await waitFor(`window.AfProduct.state.project === ${JSON.stringify(projectName)} && document.getElementById("product-save-state").dataset.state === "saved" && window.__studioRestore && window.__studioRestore.agents && window.__studioRestore.agents.length >= ${expectedAgents}`, 90000);
  } catch (openError) {
    console.log("OPEN_FAIL_DEBUG", choice, JSON.stringify(await evaluate(`({project:window.AfProduct.state.project,save:document.getElementById("product-save-state").dataset.state,diagnostics:document.getElementById("diagnostics").textContent.slice(-800),busy:window.AfProduct.state.busy,agents:(window.__studioRestore||{}).agents})`)));
    throw openError;
  }
  const exported = await rpc("studio.project.export", { name: await evaluate(`document.getElementById("studio-project").value`), inline: true });
  check(`${choice}_complete_project_imported`, exported.bundle.assets.length >= expectedAssets, `${exported.bundle.assets.length} assets`);
  check(`${choice}_agents_restored`, (await evaluate(`window.__studioRestore.agents.length`)) >= expectedAgents);
  return exported.bundle.assets.length;
}
async function runProductTask(tag, text) {
  await activate("interact");
  await replaceField("#product-task-input", text);
  const advanceStart = Date.now();
  await click("#product-submit-task");
  await waitFor(`window.AfProduct.state.runTerminal && window.AfProduct.state.runTerminal.length > 0`, 120000);
  artifacts.latencies.taskAdvanceMs = Date.now() - advanceStart;
  const runId = await evaluate(`window.AfProduct.state.runId`);
  const report = await rpc("agent.run.report", { run_id: runId });
  check(`run_${tag}_succeeded`, report.workflow_outcome === "succeeded", JSON.stringify(report.outputs).slice(0, 200));
  const calls = await rpc("agent.run.calls", { run_id: runId });
  return { runId, report, calls };
}

try {
  mkdirSync(profile, { recursive: true });
  chrome = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--window-size=1920,1080", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "pipe", "pipe"] });
  const chromeExit = new Promise((resolve) => chrome.once("exit", (code, signal) => resolve({ code, signal })));
  let chromeLog = "";
  const profilePort = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`Chrome CDP timeout\n${chromeLog}`)), 15000);
    const onData = (chunk) => {
      chromeLog += chunk.toString();
      const match = chromeLog.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (match) { clearTimeout(timer); resolve(match[1]); }
    };
    chrome.stderr.on("data", onData);
    chrome.stdout.on("data", onData);
  });
  const version = await (await fetch(`http://127.0.0.1:${profilePort}/json/version`)).json();
  browserWs = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { browserWs.addEventListener("open", resolve); browserWs.addEventListener("error", reject); });
  wireSocket(browserWs);
  const { targetId } = await wsSend(browserWs, "Target.createTarget", { url: "about:blank" });
  const targets = await (await fetch(`http://127.0.0.1:${profilePort}/json/list`)).json();
  const target = targets.find((row) => row.id === targetId);
  pageWs = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { pageWs.addEventListener("open", resolve); pageWs.addEventListener("error", reject); });
  wireSocket(pageWs);
  await wsSend(pageWs, "Page.enable");
  await wsSend(pageWs, "Runtime.enable");
  const navigationStart = Date.now();
  await wsSend(pageWs, "Page.navigate", { url: `${base}/?session=${encodeURIComponent(sessionNamespace)}` });
  try {
    await waitFor("document.readyState === 'complete' && !!document.getElementById('studio-token')");
  } catch (navError) {
    console.log("NAV_DEBUG", JSON.stringify(await evaluate(`({href:location.href,ready:document.readyState,title:document.title,body:(document.body&&document.body.textContent||'').slice(0,200),token:!!document.getElementById('studio-token')})`).catch((e)=>String(e))));
    throw navError;
  }
  artifacts.latencies.navigationMs = Date.now() - navigationStart;
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitFor("document.getElementById('studio-status').textContent.includes('已连接')");
  check("studio_connected_same_origin", true, base);

  if (phase === "a") {
    // 1. App B first: complete import, real task, worker observation and
    //    the durable collaboration all bind to app B's project session.
    await openApp("appb", 6, 29);
    artifacts.appBSession = await evaluate("window.__studioSessionId");
    await activate("interact");
    const searcherInstance = await evaluate(`window.__studioAgents.find((agent) => agent.id === "app-b-searcher-agent").instance_id`);
    await selectByValue("#product-agent-select", searcherInstance);
    await waitFor("window.__studioAgent && window.__studioAgent.id === 'app-b-searcher-agent'");
    const runSearcher = await runProductTask("appb_searcher", "ERROR disk full on node7\nINFO retry\nERROR timeout on node9");
    artifacts.runSearcher = runSearcher.runId;
    check("searcher_result_from_backend", JSON.stringify(runSearcher.report.outputs).includes("ERROR disk full on node7"), JSON.stringify(runSearcher.report.outputs).slice(0, 200));
    check("searcher_tool_identity", runSearcher.calls.calls.some((call) => call.adapter_id === "local-search" && call.outcome === "observation"), JSON.stringify(runSearcher.calls.calls.map((call) => [call.adapter_id, call.outcome])).slice(0, 200));

    // 2. Real worker observation (Round38 contract) on the live product.
    await rpc("studio.worker.enable", {});
    const worker = await rpc("studio.worker.facility", {});
    check("worker_observation_available", worker.available === true && Array.isArray(worker.worker_threads) && worker.worker_threads.length === 4, JSON.stringify(worker).slice(0, 200));
    check("worker_thread_names_real", worker.worker_threads.every((thread, index) => thread.name === `af-worker-${index}` && Number.isFinite(thread.executed_jobs)), JSON.stringify(worker.worker_threads));

    // 3. Real durable collaboration through the product: prepare, start,
    //    bounded advances to a mid-flight safe point, legal hibernation.
    const orchDoc = await rpc("studio.project.read", { name: "app-b-team", kind: "orchestration", asset: "app-b-durable-team" });
    check("durable_orchestration_document_read", Boolean(orchDoc.document?.agents?.length === 3), JSON.stringify(orchDoc.document?.agents?.length));
    await rpc("agent.orchestration.durable.prepare", { instance_id: collabId, execution_id: `exec-${collabId}`, document: orchDoc.document });
    await rpc("agent.orchestration.durable.start", { instance_id: collabId });
    let history = [];
    for (let index = 0; index < 40; index += 1) {
      const mid = await rpc("agent.orchestration.durable.advance", { instance_id: collabId, max_actions: 1, child_max_turns: 4 });
      history = mid.instance?.history || [];
      if (history[0]?.terminal === "succeeded" && history[1] && !history[1].terminal) break;
      if (mid.instance?.phase === "failed") break;
    }
    check("collab_midflight_safe_point", history[0]?.terminal === "succeeded" && history[1] && !history[1].terminal, JSON.stringify(history.map((row) => [row.run_id, row.terminal])).slice(0, 240));
    artifacts.collabRuns = history.map((row) => row.run_id);
    const hibernated = await rpc("agent.orchestration.durable.hibernate", { instance_id: collabId });
    check("collab_hibernated_safe_point", hibernated.safe_point === "committed_collab_and_child_owner_release", JSON.stringify(hibernated).slice(0, 200));

    // 4. App A: complete import + quick real task.
    await openApp("appa", 1, 10);
    await activate("interact");
    const appAInstance = await evaluate(`window.__studioAgents[0].instance_id`);
    await selectByValue("#product-agent-select", appAInstance);
    await waitFor("window.__studioAgent");
    const runA = await runProductTask("appa", "text=INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9;query=ERROR;ignore_case=true");
    artifacts.runAppA = runA.runId;

    // 5. App C: complete import + persistent task (session survives reopen).
    await openApp("appc", 1, 13);
    await activate("interact");
    const appCInstance = await evaluate(`window.__studioAgents[0].instance_id`);
    await selectByValue("#product-agent-select", appCInstance);
    await waitFor("window.__studioAgent");
    const runC = await runProductTask("appc", "obs=task-one-marker");
    artifacts.runAppC = runC.runId;
    artifacts.agentSessionC = await evaluate(`window.AfProduct.state.agentSession`);
    check("appc_persistent_session_bound", Boolean(artifacts.agentSessionC), artifacts.agentSessionC);

    await capture("round38-package-phase-a");
    artifacts.ok = checks.every((row) => row.passed);
    writeFileSync(resultPath, JSON.stringify({ ok: artifacts.ok, checks, artifacts }, null, 2));
    // 6. Real user close: the product shutdown control (settings panel).
    await activate("home");
    await click("#studio-shutdown");
    check("bridge_shutdown_via_ui_requested", true);
    console.log("R38_PHASE_A_DONE");
  } else if (phase === "b") {
    // 1. Reconnect + re-open app C's persisted session through the UI.
    await openApp("appc", 1, 13);
    await activate("interact");
    const appCInstance = await evaluate(`window.__studioAgents[0].instance_id`);
    await selectByValue("#product-agent-select", appCInstance);
    await waitFor("window.__studioAgent");
    const reopenStart = Date.now();
    await clickByText("重开原 Session");
    await waitFor(`window.AfProduct.state.agentSession && window.AfProduct.state.agentSession.length > 0`, 30000);
    artifacts.latencies.reopenMs = Date.now() - reopenStart;
    const reopenedSession = await evaluate("window.AfProduct.state.agentSession");
    check("appc_session_reopened", Boolean(reopenedSession), reopenedSession);

    // The reopened Session is discoverable in THIS project session's
    // management view (per-project Session isolation is the product design).
    const managementNow = await rpc("agent.management.view", {});
    check(
        "sessions_discovered_after_reopen",
        (managementNow.sessions || []).some(
            (row) => (row.agent_session_id || row.session_id) === reopenedSession,
        ),
        JSON.stringify((managementNow.sessions || []).map((row) => [row.agent_session_id, row.state])).slice(0, 240),
    );

    // 2. A duplicate submit of a completed run is refused by the backend.
    let refused = "";
    try {
      await rpc("agent.task.submit", { agent_session: reopenedSession, task: "duplicate probe", run_id: priorRunC || artifacts.runAppC });
    } catch (error) {
      refused = String(error.message || error);
    }
    check("duplicate_run_refused", refused.includes("duplicate_run"), refused.slice(0, 160));

    // 3. Restore the hibernated collaboration under app B's session and
    //    drive it to a real terminal.
    await openApp("appb", 6, 29);
    const restored = await rpc("agent.orchestration.durable.restore", { instance_id: collabId });
    check("collab_restored_after_reopen", Boolean(restored.instance), JSON.stringify(restored.restore || {}).slice(0, 240));
    let terminal = "";
    for (let index = 0; index < 48 && terminal !== "succeeded"; index += 1) {
      const advanced = await rpc("agent.orchestration.durable.advance", { instance_id: collabId, max_actions: 1, child_max_turns: 4 });
      terminal = advanced.instance?.phase || "";
      if (terminal === "failed") break;
    }
    check("collab_restored_to_terminal", terminal === "succeeded", `phase=${terminal}`);
    const status = await rpc("agent.orchestration.durable.status", { instance_id: collabId });
    const childRows = status.children || [];
    check("collab_children_settled_no_unknown", childRows.length >= 3 && childRows.every((row) => row.unknown_effects === 0 && row.settled), JSON.stringify(childRows.map((row) => [row.child_run_id, row.settled, row.unknown_effects])).slice(0, 300));
    const history = childRows.map((row) => row.child_run_id);

    // 4. Read-only replay of a completed child run: the product mints a
    //    host-authorized read-only grant, then replay makes zero business
    //    calls (the legitimate two-step product RPC path; no caller-injected
    //    authority fields).
    const grant = await rpc("run.durable.grant", { run_id: history[0] });
    check("historical_grant_issued", Boolean(grant.grant_id && grant.token), JSON.stringify(grant).slice(0, 200));
    const replay = await rpc("run.durable.replay", { run_id: history[0], grant });
    check("replay_zero_business_calls", replay && replay.handler_calls === 0 && replay.provider_calls === 0 && replay.mcp_calls === 0, JSON.stringify(replay).slice(0, 240));

    // 5. Sanitized diagnostics export on the live product.
    const diagnostics = await rpc("studio.diagnostics.export", {});
    const diagnosticsText = JSON.stringify(diagnostics).toLowerCase();
    // worker_facility is null when this session never enabled the facility
    // and an available object otherwise — both honest; it must never be a
    // fabricated zero object.
    const workerHonest = diagnostics.worker_facility === null
      || (diagnostics.worker_facility && (diagnostics.worker_facility.available === true || diagnostics.worker_facility.available === false));
    check("diagnostics_export_sanitized", diagnostics.installed_mode === true && Boolean(diagnostics.package_version) && workerHonest, JSON.stringify({ v: diagnostics.package_version, w: diagnostics.worker_facility }));
    // The real security property: the LIVE access token of this launch never
    // appears anywhere in the exported payload.
    check("diagnostics_no_token_material", !diagnosticsText.includes(String(token).toLowerCase()) && !diagnosticsText.includes("access_token=") && !diagnosticsText.includes("authorization"), "live token absent from export");

    await capture("round38-package-phase-b");
    artifacts.ok = checks.every((row) => row.passed);
    writeFileSync(resultPath, JSON.stringify({ ok: artifacts.ok, checks, artifacts }, null, 2));
    await activate("home");
    await click("#studio-shutdown");
    check("bridge_shutdown_via_ui_requested_b", true);
    console.log("R38_PHASE_B_DONE");
  } else {
    throw new Error(`unknown phase ${phase}`);
  }
} catch (error) {
  console.error("R38_CHROME_FATAL", error);
  try {
    writeFileSync(resultPath, JSON.stringify({ ok: false, checks, artifacts, fatal: String(error).slice(0, 900) }, null, 2));
  } catch {}
  if (browserWs) await wsSend(browserWs, "Browser.close").catch(() => null);
  process.exitCode = 1;
} finally {
  // Normal and failure paths alike must end the real browser cleanly so the
  // host driver's subprocess wait returns (no leftover Chrome processes).
  if (browserWs) await wsSend(browserWs, "Browser.close").catch(() => null);
  const deadline = Date.now() + 8000;
  while (Date.now() < deadline && chrome.exitCode === null) await sleep(100);
  if (chrome.exitCode === null) chrome.kill("SIGTERM");
}
