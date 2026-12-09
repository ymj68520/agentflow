#!/usr/bin/env node
/* Round37 minimal same-origin product acceptance: run-in-progress response,
 * real backend state, bounded-advance non-terminal + cancel wait, reconnect
 * from the real Session task list, multi-task isolation, and one real
 * data-dependent collaboration recovery. Real pointer/keyboard input drives
 * the product; existing Session RPCs return authoritative business state.
 * No forced process termination, fixed receipts or static success DOM. */
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import assert from "node:assert/strict";

const phase = process.env.R37_PHASE;
const base = process.env.R37_BASE_URL;
const token = process.env.R37_TOKEN;
const sessionNamespace = process.env.R37_SESSION_NAMESPACE;
const collabId = process.env.R37_COLLAB_ID;
const resultPath = process.env.R37_RESULT_PATH;
const profile = process.env.R37_CHROME_PROFILE;
const evidenceDir = process.env.R37_EVIDENCE_DIR;
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
assert.ok(phase && base && token && sessionNamespace && collabId && resultPath && profile && evidenceDir);
mkdirSync(evidenceDir, { recursive: true });

const checks = [];
const artifacts = {
  phase,
  runOne: "",
  runBounded: "",
  runCancelled: "",
  runIsolation: "",
  sessionRunOne: "",
  collabRunA: "",
  collabRunB: "",
  collabRunC: "",
  latencies: { navigationMs: 0, taskAdvanceMs: 0, statusQueryMs: 0, reopenMs: 0 },
};
const check = (name, condition, detail = "") => {
  const passed = Boolean(condition);
  checks.push({ name, passed, detail: String(detail).slice(0, 700) });
  console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` ${String(detail).slice(0, 240)}` : ""}`);
};
let chrome;
let chromeExit;
let browserWs;
let pageWs;
let nextId = 1;
const pending = new Map();
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let bridgeShutdown = false;
let fatalError = null;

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
  throw new Error(`waitFor timeout: ${expression}`);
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
async function closeChromeGracefully() {
  if (!chrome) return { code: 0, signal: null };
  if (browserWs) await wsSend(browserWs, "Browser.close").catch(() => null);
  return chromeExit;
}
async function openApp(choice, expectedAgents, expectedAssets) {
  await activate("home");
  await selectByValue("#app-example-select", choice);
  const navigationStart = Date.now();
  await click("#load-app-example");
  await sleep(1000);
  const projectName = { appa: "app-a-research", appb: "app-b-team", appc: "app-c-persistent-agent" }[choice];
  try {
    await waitFor(`window.AfProduct.state.project === ${JSON.stringify(projectName)} && document.getElementById("product-save-state").dataset.state === "saved" && window.__studioRestore && window.__studioRestore.agents && window.__studioRestore.agents.length >= ${expectedAgents}`, 90000);
  } catch (openError) {
    console.log("OPEN_FAIL_DEBUG", choice, JSON.stringify(await evaluate(`({project:window.AfProduct.state.project,save:document.getElementById("product-save-state").dataset.state,diagnostics:document.getElementById("diagnostics").textContent.slice(-1600),restore:window.__studioRestore||null,busy:window.AfProduct.state.busy})`)));
    throw openError;
  }
  artifacts.latencies.navigationMs = Date.now() - navigationStart;
  const exported = await rpc("studio.project.export", { name: await evaluate(`document.getElementById("studio-project").value`), inline: true });
  check(`${choice}_complete_project_imported`, exported.bundle.assets.length >= expectedAssets, `${exported.bundle.assets.length} assets`);
  check(`${choice}_agents_restored`, (await evaluate(`window.__studioRestore.agents.length`)) >= expectedAgents);
}
async function runProductTask(text) {
  await activate("interact");
  await replaceField("#product-task-input", text);
  const advanceStart = Date.now();
  await click("#product-submit-task");
  try {
    await waitFor(`window.AfProduct.state.runTerminal && window.AfProduct.state.runTerminal.length > 0`, 90000);
  } catch (waitError) {
    console.log("TASK_WAIT_DEBUG", JSON.stringify(await evaluate(`({state:window.AfProduct.state,progress:document.getElementById("product-task-progress").textContent,diagnostics:document.getElementById("diagnostics").textContent.slice(-300)})`)));
    throw waitError;
  }
  artifacts.latencies.taskAdvanceMs = Date.now() - advanceStart;
  const runId = await evaluate(`window.AfProduct.state.runId`);
  const statusStart = Date.now();
  const report = await rpc("agent.run.report", { run_id: runId });
  artifacts.latencies.statusQueryMs = Date.now() - statusStart;
  check("product_task_succeeded", report.workflow_outcome === "succeeded", JSON.stringify(report.outputs));
  const calls = await rpc("agent.run.calls", { run_id: runId });
  return { runId, report, calls };
}

try {
  mkdirSync(profile, { recursive: true });
  chrome = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--window-size=1920,1080", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "pipe", "pipe"] });
  chromeExit = new Promise((resolve) => chrome.once("exit", (code, signal) => resolve({ code, signal })));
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
  await waitFor("document.readyState === 'complete' && !!document.getElementById('studio-token')");
  artifacts.latencies.navigationMs = Date.now() - navigationStart;
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitFor("document.getElementById('studio-status').textContent.includes('已连接')");


  if (phase === "a") {
    await openApp("appb", 6, 29);

    // 1. A normal user task through the product UI: real result, call
    //    identity and exact business call count from the backend.
    await activate("interact");
    const searcherInstance = await evaluate(`window.__studioAgents.find((agent) => agent.id === "app-b-searcher-agent").instance_id`);
    await selectByValue("#product-agent-select", searcherInstance);
    await waitFor("window.__studioAgent && window.__studioAgent.id === 'app-b-searcher-agent'");
    const runOne = await runProductTask("ERROR disk full on node7\nINFO retry\nERROR timeout on node9");
    artifacts.runOne = runOne.runId;
    check("run_result_from_backend", JSON.stringify(runOne.report.outputs).includes("ERROR disk full on node7"), JSON.stringify(runOne.report.outputs));
    check("run_tool_identity_and_count", runOne.calls.calls.filter((call) => call.adapter_id === "local-search" && call.outcome === "observation").length === 1, JSON.stringify(runOne.calls.calls.map((call) => [call.adapter_id, call.outcome])));

    // 2. One legal bounded advance that ends WITHOUT a terminal: the
    //    backend keeps the run active and the frontend never fabricates a
    //    terminal for a run it does not own.
    const submitted = await rpc("agent.task.submit", {
      agent_session: await evaluate("window.AfProduct.state.agentSession"),
      task: "ERROR bounded one\nERROR bounded two\nERROR bounded three",
      run_id: `r37-bounded-${Date.now()}`,
    });
    artifacts.runBounded = submitted.run_id;
    const bounded = await rpc("agent.task.advance", { agent_session: await evaluate("window.AfProduct.state.agentSession"), run_id: submitted.run_id, max_turns: 1 });
    check("bounded_advance_without_terminal", bounded.terminal === null || bounded.terminal === undefined, JSON.stringify({terminal: bounded.terminal, turns: bounded.turns_driven}));
    const currentAgentSession = await evaluate("window.AfProduct.state.agentSession");
    const managementMid = await rpc("agent.management.view", {});
    const midRow = managementMid.sessions
      .find((row) => row.agent_session_id === currentAgentSession)
      ?.task_rows.find((row) => row.run_id === submitted.run_id);
    check("backend_keeps_run_active", midRow && ["Running", "Waiting"].includes(midRow.projection), JSON.stringify(midRow));
    const productRunId = await evaluate("window.AfProduct.state.runId");
    const progressText = await evaluate(`document.getElementById("product-task-progress").textContent`);
    check(
      "frontend_does_not_fabricate_terminal",
      productRunId !== submitted.run_id && !progressText.includes(submitted.run_id),
      JSON.stringify({ productRunId, bounded: submitted.run_id, progress: progressText.slice(0, 120) }),
    );

    // 3. Cancel the non-terminal run and WAIT for the backend terminal: an
    //    accepted cancel is not a terminal until the backend settles one.
    const cancelAccepted = await rpc("agent.task.cancel", { agent_session: currentAgentSession, run_id: submitted.run_id });
    let cancelTerminal = cancelAccepted.terminal || "";
    for (let index = 0; index < 60 && !cancelTerminal; index += 1) {
      const settle = await rpc("agent.task.advance", { agent_session: currentAgentSession, run_id: submitted.run_id, max_turns: 4 });
      cancelTerminal = settle.terminal || "";
      if (!cancelTerminal) await sleep(200);
    }
    check("cancel_settled_by_backend", cancelTerminal === "cancelled", cancelTerminal);
    const managementAfterCancel = await rpc("agent.management.view", {});
    const cancelledRow = managementAfterCancel.sessions
      .find((row) => row.agent_session_id === currentAgentSession)
      ?.task_rows.find((row) => row.run_id === submitted.run_id);
    check("cancelled_run_projection_terminal", cancelledRow && cancelledRow.projection === "Terminal", JSON.stringify(cancelledRow));

    // 4. Multi-task isolation: switch to the durable searcher agent (a fresh
    //    Session by design) and run a FIRST task with its segment parameters;
    //    every session keeps its own distinct backend state.
    const durableSearcherInstance = await evaluate(`window.__studioAgents.find((agent) => agent.id === "app-b-durable-searcher-agent").instance_id`);
    await selectByValue("#product-agent-select", durableSearcherInstance);
    await waitFor("window.__studioAgent && window.__studioAgent.id === 'app-b-durable-searcher-agent'");
    const runIsolation = await runProductTask("text=ERROR isolation marker;query=ERROR;ignore_case=true");
    artifacts.runIsolation = runIsolation.runId;
    const isolationSession = await evaluate("window.AfProduct.state.agentSession");
    const managementIsolation = await rpc("agent.management.view", {});
    const productRows = managementIsolation.sessions
      .find((row) => row.agent_session_id === currentAgentSession)
      ?.task_rows.filter((row) => [artifacts.runOne, submitted.run_id].includes(row.run_id));
    const isolationRows = managementIsolation.sessions
      .find((row) => row.agent_session_id === isolationSession)
      ?.task_rows.filter((row) => row.run_id === artifacts.runIsolation);
    check(
      "multi_task_isolation_states",
      productRows && productRows.length === 2 && productRows.every((row) => row.projection === "Terminal")
        && isolationRows && isolationRows.length === 1 && isolationRows[0].projection === "Terminal",
      JSON.stringify({
        product: productRows?.map((row) => [row.run_id === artifacts.runOne ? "one" : "cancel", row.projection, row.terminal]),
        isolation: isolationRows?.map((row) => [row.projection, row.terminal]),
      }),
    );
    const cancelledOutcome = productRows?.find((row) => row.run_id === submitted.run_id)?.terminal;
    check("cancelled_run_keeps_own_outcome", cancelledOutcome === "cancelled", String(cancelledOutcome));

    // 5. Real three-agent durable collaboration at a nonterminal safe point:
    //    submit the real data chain, advance until A succeeded and B is
    //    live, then hibernate.
    await activate("runs");
    await click("#orch-refresh-agents");
    await waitFor("document.getElementById('orch-agent-a').options.length >= 3 && document.getElementById('orch-agent-b').options.length >= 3 && document.getElementById('orch-agent-c').options.length >= 3");
    await replaceField("#orch-durable-id", collabId);
    await replaceField("#orch-user-task", "ERROR disk full on node7\nERROR timeout on node9");
    await selectByValue("#orch-document-select", "app-b-durable-team.orchestration.json");
    await waitFor("document.getElementById('orch-doc').value.includes('app-b-durable-team')");
    await click("#orch-durable-submit");
    try {
      await waitFor("document.getElementById('orch-durable-summary').textContent.includes('running') || document.getElementById('orch-durable-summary').textContent.includes('pending')", 120000);
    } catch (submitWaitError) {
      console.log("SUBMIT_DEBUG", JSON.stringify(await evaluate(`(async () => ({summary:document.getElementById("orch-durable-summary").textContent.slice(0,300),diagnostics:document.getElementById("diagnostics").textContent.slice(-300)}))()`)));
      throw submitWaitError;
    }
    let mid = null;
    for (let index = 0; index < 40; index += 1) {
      const advanceStart2 = Date.now();
      mid = await rpc("agent.orchestration.durable.advance", { instance_id: collabId, max_actions: 1, child_max_turns: 4 });
      artifacts.latencies.taskAdvanceMs = Math.max(artifacts.latencies.taskAdvanceMs, Date.now() - advanceStart2);
      const history = mid.instance.history || [];
      if (history[0]?.terminal === "succeeded" && history[1] && !history[1].terminal) break;
      if (mid.instance.phase === "failed") break;
    }
    const history = mid.instance.history || [];
    check("collaboration_midflight_safe_point", history[0]?.terminal === "succeeded" && history[1] && !history[1].terminal, JSON.stringify(history));
    artifacts.collabRunA = history[0].run_id;
    artifacts.collabRunB = history[1].run_id;
    await click("#orch-durable-hibernate");
    await waitFor("document.getElementById('orch-durable-summary').textContent.includes('安全暂停关闭完成')", 120000);
    check("collaboration_hibernated", true);
    await capture("round37-collaboration-hibernated");
  } else {
    // Phase B: restore the same collaboration, finish the real data chain,
    // then validate persistent-session continuity across a real page
    // refresh on the same bridge.
    await openApp("appb", 6, 29);
    await activate("runs");
    await replaceField("#orch-durable-id", collabId);
    await click("#orch-durable-restore");
    try {
      await waitFor("document.getElementById('orch-durable-summary').textContent.includes('running') || document.getElementById('orch-durable-summary').textContent.includes('recovery')", 120000);
    } catch (restoreWaitError) {
      console.log("RESTORE_DEBUG", JSON.stringify(await evaluate(`(async () => ({summary:document.getElementById("orch-durable-summary").textContent.slice(0,400),status:(await window.StudioWorkspace.session("agent.orchestration.durable.status",{session_id:window.__studioSessionId,instance_id:${JSON.stringify(collabId)}},true))}))()`)));
      throw restoreWaitError;
    }
    let finalInstance = null;
    for (let index = 0; index < 30; index += 1) {
      finalInstance = await rpc("agent.orchestration.durable.advance", { instance_id: collabId, max_actions: 4 });
      if (finalInstance.instance.phase === "succeeded") break;
    }
    check("collaboration_restored_to_succeeded", finalInstance.instance.phase === "succeeded", JSON.stringify(finalInstance.instance.history));
    const restoredHistory = finalInstance.instance.history || [];
    artifacts.collabRunA = restoredHistory[0].run_id;
    artifacts.collabRunB = restoredHistory[1].run_id;
    artifacts.collabRunC = restoredHistory[2].run_id;
    check("collaboration_exact_three_unique_runs", restoredHistory.length === 3 && new Set(restoredHistory.map((row) => row.run_id)).size === 3);
    check("collaboration_real_data_chain_verifier_valid", String(restoredHistory[2].result).includes('"valid":true'), String(restoredHistory[2].result).slice(0, 240));
    await capture("round37-restored-runs");

    // 7. Persistent-session continuity (App C shape) after the restored
    //    collaboration is complete (all App B tasks terminal, so the project
    //    switch guard allows it): one task creates a persistent session
    //    task; then a real page-refresh reconnect re-adopts the Studio
    //    session from sessionStorage, the project re-restores into the live
    //    runtime, and the persistent Session's real task list drives the
    //    next Followup binding (never stale browser variables).
    await openApp("appc", 1, 13);
    const persistRun = await runProductTask("obs=chrome37-persist-one");
    artifacts.sessionRunOne = persistRun.runId;
    await wsSend(pageWs, "Page.navigate", { url: `${base}/?session=${encodeURIComponent(sessionNamespace)}` });
    await waitFor("document.readyState === 'complete' && !!document.getElementById('studio-token')");
    const reopenStart = Date.now();
    await replaceField("#studio-token", token);
    await click("#studio-connect");
    await waitFor("document.getElementById('studio-status').textContent.includes('已连接')");
    await openApp("appc", 1, 13);
    await activate("interact");
    artifacts.latencies.reopenMs = Date.now() - reopenStart;
    await replaceField("#product-task-input", "obs=chrome37-followup");
    await click("#product-submit-task");
    try {
      await waitFor(`window.AfProduct.state.runId !== ${JSON.stringify(artifacts.sessionRunOne)}`, 30000);
      await waitFor(`window.AfProduct.state.runTerminal && window.AfProduct.state.runTerminal.length > 0`, 90000);
    } catch (waitError) {
      console.log("TASK_WAIT_DEBUG", JSON.stringify(await evaluate(`({state:window.AfProduct.state,progress:document.getElementById("product-task-progress").textContent})`)));
      throw waitError;
    }
    artifacts.sessionRunTwo = await evaluate("window.AfProduct.state.runId");
    check("session_followup_is_new_run", artifacts.sessionRunOne !== artifacts.sessionRunTwo, `${artifacts.sessionRunOne} -> ${artifacts.sessionRunTwo}`);
    const managementReopen = await rpc("agent.management.view", {});
    const currentSession = await evaluate("window.AfProduct.state.agentSession");
    const followupEntry = managementReopen.sessions.find((row) => row.agent_session_id === currentSession);
    check("reconnect_prior_run_from_backend", followupEntry && followupEntry.task_order.length === 2 && followupEntry.task_order[0] === artifacts.sessionRunOne, JSON.stringify({currentSession, taskOrder: followupEntry?.task_order}));
    check("session_history_preserved", followupEntry && followupEntry.task_order[1] === artifacts.sessionRunTwo, JSON.stringify(followupEntry?.task_order));
    await capture("round37-reconnected-interact");
  }
  await activate("home");
  await click("#studio-shutdown");
  bridgeShutdown = true;
  check("bridge_shutdown_protocol_requested", true);
  const browserExit = await closeChromeGracefully();
  check("chrome_clean_exit", browserExit.code === 0 && browserExit.signal === null, JSON.stringify(browserExit));
} catch (error) {
  fatalError = error;
  console.error("FATAL:", error);
  check("scenario_completed_without_error", false, String(error && error.message));
  if (!bridgeShutdown) {
    const response = await fetch(`${base}/api/shutdown`, { method: "POST", headers: { "x-session-token": token } }).catch(() => null);
    bridgeShutdown = Boolean(response && response.ok);
  }
  const browserExit = await closeChromeGracefully().catch((closeError) => ({ code: -1, signal: String(closeError) }));
  check("chrome_clean_exit_after_failure", browserExit.code === 0 && browserExit.signal === null, JSON.stringify(browserExit));
}

const allPassed = !fatalError && bridgeShutdown && checks.length > 0 && checks.every((row) => row.passed);
writeFileSync(resultPath, JSON.stringify({ ok: allPassed, bridgeShutdown, checks, artifacts }, null, 2));
console.log(`RESULT: ${allPassed ? "ALL PASS" : "SOME FAILED"} (${checks.length} checks)`);
process.exit(allPassed ? 0 : 1);
