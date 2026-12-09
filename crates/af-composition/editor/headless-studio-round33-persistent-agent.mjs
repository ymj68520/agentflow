#!/usr/bin/env node
/* Round33 same-origin real-Chrome persistent Agent/Run workbench.
 * A Rust parent owns and reaps af-bridge. This script owns only Chrome and uses
 * real keyboard/mouse input for every mutation; evaluate() is read-only. */
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import assert from "node:assert/strict";

const phase = process.env.R33_PHASE;
const base = process.env.R33_BASE_URL;
const token = process.env.R33_TOKEN;
const project = process.env.R33_PROJECT;
const runA = process.env.R33_RUN_A;
const runB = process.env.R33_RUN_B;
const resultPath = process.env.R33_RESULT_PATH;
const profile = process.env.R33_CHROME_PROFILE;
const screenshot = process.env.R33_SCREENSHOT;
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
assert.ok(phase && base && token && project && runA && runB && resultPath && profile);

const checks = [];
const requests = [];
let chrome;
let browserWs;
let pageWs;
let nextId = 1;
const pending = new Map();
let bridgeClosedByUI = false;
let originalAgentSession = "";
const expectedOriginalSession = process.env.R33_ORIGINAL_AGENT_SESSION || "";
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const check = (name, condition, detail = "") => {
  const passed = Boolean(condition);
  checks.push({ name, passed, detail: String(detail).slice(0, 800) });
  console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` ${String(detail).slice(0, 240)}` : ""}`);
};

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
    if (message.method === "Network.requestWillBeSent") requests.push(message.params.request.url);
  });
}
async function evaluate(expression) {
  const result = await wsSend(pageWs, "Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
  return result.result.value;
}
async function waitFor(expression, timeoutMs = 30000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (await evaluate(expression)) return true;
    await sleep(100);
  }
  throw new Error(`waitFor timeout: ${expression}`);
}
async function click(selector) {
  const point = await evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return null;
    el.scrollIntoView({block:'center'});
    const r = el.getBoundingClientRect();
    return {x:r.x+r.width/2,y:r.y+r.height/2};
  })()`);
  assert.ok(point, `missing ${selector}`);
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mousePressed", ...point, button: "left", buttons: 1, clickCount: 1 });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseReleased", ...point, button: "left", buttons: 0, clickCount: 1 });
  await sleep(180);
  const agentOperation = await evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    return el && el.tagName === 'BUTTON' && el.id.startsWith('agent-') ? el.id : null;
  })()`);
  if (agentOperation) {
    try {
      await waitFor(`document.getElementById('agent-result').dataset.operation === ${JSON.stringify(agentOperation)} && document.getElementById('agent-result').dataset.pending === 'false'`);
    } catch (error) {
      const state = await evaluate(`(() => { const result = document.getElementById('agent-result'); const button = document.querySelector(${JSON.stringify(selector)}); return {operation:result.dataset.operation, pending:result.dataset.pending, result:result.textContent, disabled:button.disabled, active:document.activeElement && document.activeElement.id, studio:document.getElementById('studio-log').textContent}; })()`);
      throw new Error(`${error.message}; click=${selector}; state=${JSON.stringify(state)}`);
    }
  }
}
async function replaceField(selector, text) {
  for (let attempt = 0; attempt < 2; attempt += 1) {
    await click(selector);
    await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
    await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65 });
    await wsSend(pageWs, "Input.insertText", { text });
    // Commit before the next click. Inspector changes rerender the properties
    // DOM; without Tab, that rerender can remove the next click's target.
    await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await sleep(80);
    const value = await evaluate(`document.querySelector(${JSON.stringify(selector)}).value`);
    if (value === text) return;
  }
  assert.equal(await evaluate(`document.querySelector(${JSON.stringify(selector)}).value`), text, `field did not commit: ${selector}`);
}
async function clearField(selector) {
  await click(selector);
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
}
async function key(key, code = key) {
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key, code });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key, code });
}
async function selectBehavior(value) {
  const values = ["echo", "prefix", "join", "pair", "fail", "react_model", "react_model_final", "react_parser", "react_tool"];
  await click("#properties select[data-adapter='behavior']");
  await key("Home", "Home");
  for (let index = 0; index < values.indexOf(value); index += 1) await key("ArrowDown", "ArrowDown");
  await key("Enter", "Enter");
}
async function selectPurePolicy() {
  await click("#properties select[data-policy='side_effect']");
  await key("Home", "Home");
  await key("Enter", "Enter");
  assert.equal(await evaluate("document.querySelector(\"#properties select[data-policy='side_effect']\").value"), "pure");
}
async function openPage() {
  const { targetId } = await wsSend(browserWs, "Target.createTarget", { url: "about:blank" });
  const targets = await (await fetch(`http://127.0.0.1:${profilePort}/json/list`)).json();
  const target = targets.find((row) => row.id === targetId);
  if (pageWs) pageWs.close();
  pageWs = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    pageWs.addEventListener("open", resolve);
    pageWs.addEventListener("error", reject);
  });
  wireSocket(pageWs);
  await wsSend(pageWs, "Page.enable");
  await wsSend(pageWs, "Runtime.enable");
  await wsSend(pageWs, "Network.enable");
  await wsSend(pageWs, "Page.navigate", { url: `${base}/` });
  await waitFor("document.readyState === 'complete' && !!document.getElementById('studio-token')");
}
async function connect() {
  await openPage();
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitFor("document.getElementById('studio-status').textContent.includes('已连接')");
  for (const [selector, value] of [["#bridge-url", base], ["#bridge-token", token], ["#session-id", "studio-session"]]) {
    await replaceField(selector, value);
  }
  await click("#bridge-connect");
  await waitFor("document.getElementById('bridge-status').textContent.includes('connected')");
  for (const [selector, value] of [["#agent-bridge-url", base], ["#agent-bridge-token", token], ["#agent-session-id", "studio-session"]]) {
    await replaceField(selector, value);
  }
  check("same_origin_connected", await evaluate(`location.origin === ${JSON.stringify(base)}`), base);
}
async function addNode(kind, id, component, implementation, behavior) {
  await click(`.chip[data-kind='${kind}']`);
  await replaceField("#properties input[data-k='id']", id);
  if (kind === "input") await replaceField("#properties input[data-k='name']", id);
  if (component) await replaceField("#properties input[data-k='component']", component);
  if (implementation) await replaceField("#properties input[data-k='implementation']", implementation);
  if (behavior) await selectBehavior(behavior);
  if (kind === "model" || kind === "tool") {
    await selectPurePolicy();
    await replaceField("#properties input[data-policy='completion_timeout_ms']", "5000");
    await replaceField("#properties input[data-policy='max_pending']", "2");
  }
}
async function connectPorts(from, fromPort, to, toPort) {
  await click(`.node[data-id='${from}'] .port[data-dir='out'][data-port='${fromPort}']`);
  await click(`.node[data-id='${to}'] .port[data-dir='in'][data-port='${toPort}']`);
}
async function agentResult() {
  const text = await evaluate("document.getElementById('agent-result').textContent");
  try { return JSON.parse(text); } catch (_) { return { error: text }; }
}
async function startPersistent(runId, input) {
  await replaceField("#agent-persistent-run-id", runId);
  await replaceField("#agent-task", input);
  await click("#agent-persistent-run");
  await waitFor("document.getElementById('agent-result').textContent.trim().length > 0");
  const result = await agentResult();
  assert.equal(result.persistent_run, true, JSON.stringify(result));
}
async function advancePersistent(runId, terminal) {
  await replaceField("#agent-run-id", runId);
  for (let round = 0; round < 32; round += 1) {
    await click("#agent-persistent-advance");
    const result = await agentResult();
    if (result.error) throw new Error(`persistent advance: ${result.error}`);
    if (terminal && result.terminal) return result;
    if (!terminal) return result;
  }
  throw new Error(`persistent Run ${runId} did not reach a bounded terminal`);
}
async function advanceAgentToTerminal() {
  for (let round = 0; round < 32; round += 1) {
    await click("#agent-advance");
    const result = await agentResult();
    if (result.error) throw new Error(result.error);
    if (result.terminal) return result;
  }
  throw new Error("Agent task did not reach terminal");
}
async function showRecovery(runId) {
  await replaceField("#r32-run-id", runId);
  await click("#r32-status-btn");
  await sleep(250);
  return evaluate("document.getElementById('r32-recovery-status').textContent");
}
async function capture() {
  if (!screenshot) return;
  for (const selector of ["#studio-token", "#bridge-token", "#agent-bridge-token", "#orch-bridge-token", "#effect-completion-token"]) {
    await clearField(selector);
    assert.equal(await evaluate(`document.querySelector(${JSON.stringify(selector)}).value`), "");
  }
  const image = await wsSend(pageWs, "Page.captureScreenshot", { format: "png" });
  writeFileSync(screenshot, Buffer.from(image.data, "base64"));
}
async function shutdownUI() {
  await click("#studio-shutdown");
  await waitFor("document.getElementById('studio-log').textContent.includes('shutdown 200')");
  bridgeClosedByUI = true;
}

async function advanceOriginalToReceipts(runId) {
  let text = "";
  for (let round = 0; round < 64; round += 1) {
    text = await showRecovery(runId);
    if (text.includes("Receipt=2") && text.includes("terminal=nonterminal")) return text;
    if (/terminal=(?!nonterminal)/.test(text)) {
      await click("#agent-report");
      const report = await agentResult();
      throw new Error(`original Agent Run reached terminal before the safe point: ${text}; report=${JSON.stringify(report)}`);
    }
    await click("#agent-advance");
    const result = await agentResult();
    if (result.error) throw new Error(result.error);
  }
  throw new Error(`original Agent Run did not reach two Receipts: ${text}`);
}
async function sealChromeProfile() {
  const instance = await evaluate("document.getElementById('agent-instance-id').value");
  // Seal the component in the assembled Agent Definition, not the canvas's
  // pre-lowering display/component name. The instance owns only the former.
  const component = await evaluate("(() => { const rows = (window.__studioDocument || {}).components || []; const agent = rows.find((row) => row.role === 'agent'); return agent ? agent.name : ''; })()");
  assert.ok(component, "assembled Agent has no agent-role component");
  if (!(await evaluate("document.getElementById('eco-profile-final').checked"))) {
    await click("#eco-profile-final");
  }
  assert.equal(await evaluate("document.getElementById('eco-profile-final').checked"), true);
  for (const [selector, value] of [
    ["#eco-profile-id", "chrome-shared"], ["#eco-profile-impl", "react-model"],
    ["#eco-profile-default", "echo"], ["#eco-profile-catalog", "echo"],
    ["#eco-model-budget", "8"], ["#eco-seal-instance", instance],
    ["#eco-seal-component", component], ["#eco-seal-profile", "chrome-shared"],
    ["#eco-seal-version", "1.0.0"],
  ]) await replaceField(selector, value);
  await click("#eco-profile-register");
  await waitFor("document.getElementById('eco-view').textContent.includes('studio.profile.register')");
  await click("#eco-seal");
  try {
    await waitFor("document.getElementById('eco-view').textContent.includes('studio.instance.seal') || document.getElementById('eco-view').textContent.includes('FAIL')");
  } catch (error) {
    const current = await evaluate("({text:document.getElementById('eco-view').textContent, disabled:document.getElementById('eco-seal').disabled, instance:document.getElementById('eco-seal-instance').value, component:document.getElementById('eco-seal-component').value})");
    throw new Error(`${error.message}; eco=${JSON.stringify(current)}`);
  }
  const sealView = await evaluate("document.getElementById('eco-view').textContent");
  if (sealView.includes("FAIL")) throw new Error(sealView);
}
async function sealChromeMemory() {
  for (const [selector, value] of [
    ["#mem-asset", "mem-base"], ["#mem-source", "run_input"], ["#mem-version", "1"],
    ["#mem-scope", "session:studio-session"], ["#mem-capacity", "4"],
    ["#mem-key", "topic"], ["#mem-value", "alpha-first"],
  ]) await replaceField(selector, value);
  await click("#mem-seal");
  await waitFor("document.getElementById('mem-identity').textContent.includes('identity_digest')");
}

let profilePort;
try {
  mkdirSync(profile, { recursive: true });
  chrome = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--window-size=2400,1800", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "pipe", "pipe"] });
  let chromeLog = "";
  profilePort = await new Promise((resolve, reject) => {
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
  await new Promise((resolve, reject) => {
    browserWs.addEventListener("open", resolve);
    browserWs.addEventListener("error", reject);
  });
  wireSocket(browserWs);
  await connect();

  if (phase === "a") {
    await replaceField("#studio-project", project);
    await click("#studio-project-create");
    await waitFor("document.getElementById('studio-log').textContent.includes('project ')")
    await click("#clear");
    await click(".chip[data-kind='sequence']");
    await replaceField("#properties input[data-k='id']", "main");
    await addNode("input", "task");
    await addNode("model", "m1", "chrome-model", "react-model", "react_model");
    await addNode("tool", "t1", "chrome-tool", "echo", "echo");
    await addNode("model", "m2", "chrome-model", "react-model", "react_model");
    await connectPorts("task", "out", "m1", "in");
    await connectPorts("m1", "out", "t1", "in");
    await connectPorts("task", "out", "m2", "in");
    await connectPorts("t1", "out", "m2", "context");
    await click(".node[data-id='main']");
    for (const id of ["m1", "t1", "m2"]) await click(`#properties input[data-child='children'][value='${id}']`);
    for (const [key, value] of [["model_calls", "4"], ["tool_calls", "4"], ["invocations", "8"], ["advance_turns", "128"]]) {
      await replaceField(`#properties input[data-budget='${key}']`, value);
    }
    await replaceField("#studio-harness-id", project + "-harness");
    await click("#studio-save-canvas");
    await waitFor("document.getElementById('studio-log').textContent.includes('save-canvas')");
    await click("#studio-create-agent");
    await waitFor("document.getElementById('studio-log').textContent.includes('create-agent id=')");
    check("normal_ui_created_reusable_agent", (await evaluate("document.getElementById('agent-instance-id').value")).length > 0);

    await sealChromeProfile();
    await click("#effect-mode");
    await key("End", "End");
    await key("Enter", "Enter");
    await replaceField("#effect-capacity", "4");
    await click("#effect-enable");
    await waitFor("document.getElementById('studio-log').textContent.includes('effect-enable mode=automatic')");
    await replaceField("#agent-max-turns", "1");
    await replaceField("#agent-conv-name", "original");
    await click("#agent-open");
    originalAgentSession = await evaluate("document.getElementById('agent-conv-id').value");
    assert.ok(originalAgentSession.length > 0);
    await replaceField("#agent-run-id", runA);
    await replaceField("#agent-task", "obs=chrome-alpha");
    await click("#agent-submit");
    const recoveryText = await advanceOriginalToReceipts(runA);
    check("midway_two_committed_receipts", recoveryText.includes("Receipt=2") && recoveryText.includes("terminal=nonterminal"), recoveryText);
    await replaceField("#agent-run-id", runA);
    await click("#agent-persistent-budget");
    const beforeBudget = await agentResult();
    check("midway_budget_model_tool", beforeBudget.observation?.model_calls === 1 && beforeBudget.observation?.tool_calls === 1, JSON.stringify(beforeBudget));
    await sealChromeMemory();
    await click("#agent-hibernate");
    const hibernated = await agentResult();
    check("original_session_safe_hibernate", hibernated.reopenable === true && hibernated.cancelled === false && hibernated.safe_point === "committed_owner_release_no_active_resources", JSON.stringify(hibernated));

    await startPersistent(runB, "obs=chrome-beta");
    const finalB = await advancePersistent(runB, true);
    await click("#agent-report");
    const reportB = await agentResult();
    check(
      "second_run_unaffected_by_first_close",
      finalB.terminal === "succeeded" && reportB.workflow_outcome === "succeeded",
      JSON.stringify({ advance: finalB, report: reportB }),
    );
    await click("#agent-persistent-outputs");
    const outputsB = await agentResult();
    check("second_run_real_output", JSON.stringify(outputsB).includes("chrome-beta"), JSON.stringify(outputsB));
    await shutdownUI();
    await capture();
  } else if (phase === "b") {
    await replaceField("#studio-project", project);
    await click("#studio-project-restore");
    await waitFor("document.getElementById('studio-log').textContent.includes('runs_restored=false')");
    check("normal_ui_project_asset_restore", (await evaluate("document.getElementById('agent-instance-id').value")).length > 0);
    // Project restore deliberately does not restore live execution authority.
    // Re-declare the same exact Profile through the normal UI; R32 genesis
    // verification below rejects any digest or implementation difference.
    await sealChromeProfile();
    await click("#effect-mode");
    await key("End", "End");
    await key("Enter", "Enter");
    await replaceField("#effect-capacity", "4");
    await click("#effect-enable");
    await waitFor("document.getElementById('studio-log').textContent.includes('effect-enable mode=automatic')");
    const before = await showRecovery(runA);
    check("readonly_old_owner_released", before.includes("generation=1") && before.includes("released=是") && before.includes("terminal=nonterminal"), before);
    await replaceField("#agent-conv-name", "original");
    await click("#agent-reopen");
    const reopened = await agentResult();
    check("original_session_reopened", reopened.original_session === true && reopened.reopened === true, JSON.stringify(reopened));
    originalAgentSession = reopened.agent_session_id || originalAgentSession;
    if (expectedOriginalSession) {
      check("same_original_agent_session_identity", reopened.agent_session_id === expectedOriginalSession, `${reopened.agent_session_id} != ${expectedOriginalSession}`);
    }
    await replaceField("#agent-run-id", runA);
    await click("#agent-recover");
    const recovered = await agentResult();
    check("same_original_session_takeover", recovered.same_original_session === true && recovered.new_run_created === false, JSON.stringify(recovered));
    const finalA = await advanceAgentToTerminal();
    check("same_run_real_terminal_after_chrome_takeover", finalA.terminal === "succeeded", JSON.stringify(finalA));
    await click("#agent-persistent-budget");
    const budget = await agentResult();
    check("chrome_budget_not_reset", budget.observation?.model_calls === 2 && budget.observation?.tool_calls === 1, JSON.stringify(budget));
    await click("#agent-persistent-outputs");
    const outputs = await agentResult();
    check("chrome_historical_and_final_outputs", JSON.stringify(outputs).includes("chrome-alpha") && JSON.stringify(outputs).includes("m2"), JSON.stringify(outputs));

    await click("#agent-shared-budget");
    const sharedBefore = await agentResult();
    check("shared_profile_position_after_original_and_peer", Object.values(sharedBefore.profile_budget?.model_calls || {}).includes(4), JSON.stringify(sharedBefore));
    await replaceField("#agent-run-id", runA);
    await replaceField("#agent-task", "obs=chrome-followup");
    await click("#agent-followup");
    const followup = await agentResult();
    check("same_original_session_followup", followup.continuation === "new_run_snapshot" && followup.snapshot?.prior_run_id === runA && followup.run_id !== runA && typeof followup.snapshot?.memory_versions?.["mem-base"] === "string", JSON.stringify(followup));
    await advanceAgentToTerminal();
    await click("#agent-shared-budget");
    const sharedAfter = await agentResult();
    check("shared_profile_not_reset_by_recovery_or_followup", Object.values(sharedAfter.profile_budget?.model_calls || {}).includes(6), JSON.stringify(sharedAfter));
    // Run B is a real completed persistent Run in the same outer Studio
    // Session, but it is not owned by the current original AgentSession.
    // Recovery must reject it before any owner acquisition or execution.
    await replaceField("#agent-run-id", runB);
    await click("#agent-recover");
    const foreignRecovery = await agentResult();
    check(
      "foreign_agent_session_run_recovery_rejected",
      typeof foreignRecovery.error === "string"
        && foreignRecovery.error.includes("agent_task_unknown")
        && foreignRecovery.error.includes("not owned by this AgentSession"),
      JSON.stringify(foreignRecovery),
    );
    await click("#agent-management");
    const management = await evaluate("document.getElementById('agent-management-view').textContent");
    const managedSessions = await evaluate("[...document.querySelectorAll('#agent-management-view .agent-select-session')].map((row) => row.dataset.agentSession)");
    check(
      "original_session_history_and_followup_visible",
      management.includes(runA) && management.includes(followup.run_id) && managedSessions.includes(originalAgentSession),
      JSON.stringify({ visible_history: management, managed_sessions: managedSessions }),
    );
    await click("#agent-close-session");
    await replaceField("#agent-run-id", "after-close");
    await click("#agent-submit");
    const closed = await agentResult();
    check("closed_session_rejects_new_task", typeof closed.error === "string" && closed.error.includes("agent_session_closed"), JSON.stringify(closed));
    await shutdownUI();
    await capture();
  } else {
    throw new Error("R33_PHASE must be a or b");
  }
  check("zero_external_network", requests.every((url) => url.startsWith("http://127.0.0.1:") || url.startsWith("http://localhost:") || url === "about:blank" || url.startsWith("data:")), requests.join("\n"));
  const failed = checks.filter((row) => !row.passed);
  if (failed.length) throw new Error(`failed Chrome checks: ${failed.map((row) => row.name).join(", ")}`);
  writeFileSync(resultPath, JSON.stringify({ ok: true, phase, run_a: runA, run_b: runB, original_agent_session: originalAgentSession, checks, requests }, null, 2));
  console.log(`ROUND33_CHROME_${phase.toUpperCase()}_OK ${checks.length}/${checks.length}`);
} catch (error) {
  console.error(error.stack || error);
  writeFileSync(resultPath, JSON.stringify({ ok: false, phase, error: String(error.stack || error), checks, requests }, null, 2));
  process.exitCode = 1;
} finally {
  if (browserWs) try { browserWs.close(); } catch (_) {}
  if (pageWs) try { pageWs.close(); } catch (_) {}
  if (chrome) chrome.kill("SIGTERM");
  if (!bridgeClosedByUI) {
    try { await fetch(`${base}/api/shutdown`, { method: "POST", headers: { Authorization: `Bearer ${token}` } }); } catch (_) {}
  }
}
