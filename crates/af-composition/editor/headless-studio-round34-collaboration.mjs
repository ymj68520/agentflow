#!/usr/bin/env node
/* Round34 same-origin real-Chrome durable multi-agent collaboration acceptance.
 * A Rust parent owns and reaps sequential af-bridge processes via Child::wait.
 * This script owns only Chrome and uses real keyboard/mouse input for every
 * mutation; Runtime.evaluate() is strictly read-only. */
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import assert from "node:assert/strict";

const phase = process.env.R34_PHASE;
const base = process.env.R34_BASE_URL;
const token = process.env.R34_TOKEN;
const project = process.env.R34_PROJECT;
const collabId = process.env.R34_COLLAB_ID;
const unauthCollabId = process.env.R34_UNAUTH_COLLAB_ID;
const resultPath = process.env.R34_RESULT_PATH;
const profile = process.env.R34_CHROME_PROFILE;
const screenshot = process.env.R34_SCREENSHOT;
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
assert.ok(phase && base && token && project && collabId && unauthCollabId && resultPath && profile);

const checks = [];
const requests = [];
let chrome;
let browserWs;
let pageWs;
let nextId = 1;
const pending = new Map();
let bridgeClosedByUI = false;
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
async function waitFor(expression, timeoutMs = 45000) {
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
}
async function clickDurable(selector, expectedOp) {
  const beforeSeq = Number(await evaluate("document.getElementById('orch-durable-summary')?.dataset?.seq || '0'"));
  await click(selector);
  await waitFor(`(() => {
    const box = document.getElementById('orch-durable-summary');
    return box && Number(box.dataset.seq || '0') > ${beforeSeq} && box.dataset.operation === ${JSON.stringify(expectedOp)} && box.dataset.pending === 'false';
  })()`, 120000);
  return evaluate("document.getElementById('orch-durable-summary').textContent");
}
async function replaceField(selector, text) {
  for (let attempt = 0; attempt < 2; attempt += 1) {
    await click(selector);
    await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
    await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65 });
    await wsSend(pageWs, "Input.insertText", { text });
    await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await sleep(80);
    const value = await evaluate(`document.querySelector(${JSON.stringify(selector)}).value`);
    if (value === text) return;
  }
  assert.equal(await evaluate(`document.querySelector(${JSON.stringify(selector)}).value`), text, `field did not commit: ${selector}`);
}
async function clearField(selector) {
  const exists = await evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); return !!(el && el.getBoundingClientRect().width > 0); })()`);
  if (!exists) return;
  await click(selector);
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 });
}
async function key(k, code = k) {
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: k, code });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: k, code });
}
async function selectBehavior(value) {
  const values = ["echo", "prefix", "join", "pair", "fail", "react_model", "react_model_final", "react_parser", "react_tool"];
  await click("#properties select[data-adapter='behavior']");
  await key("Home", "Home");
  for (let index = 0; index < values.indexOf(value); index += 1) await key("ArrowDown", "ArrowDown");
  await key("Enter", "Enter");
}
async function selectOptionContaining(selector, needle) {
  const idx = await evaluate(`(() => {
    const sel = document.querySelector(${JSON.stringify(selector)});
    if (!sel) return -1;
    return Array.from(sel.options).findIndex((opt) => opt.textContent.includes(${JSON.stringify(needle)}));
  })()`);
  assert.ok(idx >= 0, `option containing ${needle} not found in ${selector}`);
  await click(selector);
  await key("Home", "Home");
  for (let i = 0; i < idx; i += 1) await key("ArrowDown", "ArrowDown");
  await key("Enter", "Enter");
  const selectedText = await evaluate(`(() => { const s = document.querySelector(${JSON.stringify(selector)}); return s.options[s.selectedIndex]?.textContent || ''; })()`);
  assert.ok(selectedText.includes(needle), `expected ${needle} selected in ${selector}, got ${selectedText}`);
}

async function selectPurePolicy() {
  await click("#properties select[data-policy='side_effect']");
  await key("Home", "Home");
  await key("Enter", "Enter");
  assert.equal(await evaluate("document.querySelector(\"#properties select[data-policy='side_effect']\").value"), "pure");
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
async function enableAutomaticEffects() {
  await click("#effect-mode");
  await key("End", "End");
  await key("Enter", "Enter");
  await replaceField("#effect-capacity", "4");
  await click("#effect-enable");
  await waitFor("document.getElementById('studio-log').textContent.includes('effect-enable mode=automatic')");
}
async function createCanvasAgent(wfName, multiRound, modelComp, toolComp, toolImpl) {
  await click("#clear");
  await click(".chip[data-kind='sequence']");
  await replaceField("#properties input[data-k='id']", "main");
  await addNode("input", "task", null, null, null);
  let childIds;
  if (multiRound) {
    await addNode("model", "m1", modelComp, "react-model", "react_model");
    await addNode("tool", "t1", toolComp, toolImpl, "echo");
    await addNode("model", "m2", modelComp, "react-model", "react_model");
    await connectPorts("task", "out", "m1", "in");
    await connectPorts("m1", "out", "t1", "in");
    await connectPorts("task", "out", "m2", "in");
    await connectPorts("t1", "out", "m2", "context");
    childIds = ["m1", "t1", "m2"];
  } else {
    await addNode("tool", "t1", toolComp, toolImpl, "echo");
    await addNode("model", "m1", modelComp, "react-model", "react_model");
    await connectPorts("task", "out", "t1", "in");
    await connectPorts("task", "out", "m1", "in");
    await connectPorts("t1", "out", "m1", "context");
    childIds = ["t1", "m1"];
  }
  await click(".node[data-id='main']");
  for (const id of childIds) {
    await click(`#properties input[data-child='children'][value='${id}']`);
  }
  for (const [bKey, bVal] of [["model_calls", "4"], ["tool_calls", "4"], ["invocations", "8"], ["advance_turns", "64"]]) {
    await replaceField(`#properties input[data-budget='${bKey}']`, bVal);
  }
  await replaceField("#studio-harness-id", wfName);
  const beforeSaveLog = await evaluate("document.getElementById('studio-log').textContent");
  await click("#studio-save-canvas");
  await waitFor(`document.getElementById('studio-log').textContent !== ${JSON.stringify(beforeSaveLog)}`);
  const afterSaveLog = await evaluate("document.getElementById('studio-log').textContent");
  if (afterSaveLog.startsWith("save-canvas FAIL")) throw new Error(afterSaveLog);
  const beforeAgentLog = afterSaveLog;
  await click("#studio-create-agent");
  await waitFor(`document.getElementById('studio-log').textContent !== ${JSON.stringify(beforeAgentLog)}`);
  const afterAgentLog = await evaluate("document.getElementById('studio-log').textContent");
  if (afterAgentLog.startsWith("create-agent FAIL")) throw new Error(afterAgentLog);
  const instanceId = await evaluate("document.getElementById('agent-instance-id').value");
  const agentComp = modelComp;
  assert.ok(instanceId && agentComp, `failed to create ${wfName}`);
  return { wfName, instanceId, agentComp };
}
async function registerAndSealSharedProfile(targets) {
  if (!(await evaluate("document.getElementById('eco-profile-final').checked"))) {
    await click("#eco-profile-final");
  }
  for (const [selector, val] of [
    ["#eco-profile-id", "chrome-r34-shared"],
    ["#eco-profile-impl", "react-model"],
    ["#eco-profile-default", "echo"],
    ["#eco-profile-catalog", "echo"],
    ["#eco-model-budget", "12"],
  ]) await replaceField(selector, val);
  await click("#eco-profile-register");
  await waitFor("document.getElementById('eco-view').textContent.includes('studio.profile.register')");
  for (const { instanceId, agentComp } of targets) {
    for (const [selector, val] of [
      ["#eco-seal-instance", instanceId],
      ["#eco-seal-component", agentComp],
      ["#eco-seal-profile", "chrome-r34-shared"],
      ["#eco-seal-version", "1.0.0"],
    ]) await replaceField(selector, val);
    const beforeEco = await evaluate("document.getElementById('eco-view').textContent");
    await click("#eco-seal");
    await waitFor(`document.getElementById('eco-view').textContent !== ${JSON.stringify(beforeEco)}`);
    const view = await evaluate("document.getElementById('eco-view').textContent");
    if (view.includes("FAIL")) throw new Error(`seal failed: ${view}`);
  }
}
async function capture() {
  if (!screenshot) return;
  for (const selector of ["#studio-token", "#bridge-token", "#agent-bridge-token", "#effect-completion-token"]) {
    await clearField(selector);
    const val = await evaluate(`document.querySelector(${JSON.stringify(selector)}).value`);
    assert.equal(val, "", `token field ${selector} must be empty before screenshot`);
  }
  // Open advanced diagnostics momentarily ONLY if #orch-bridge-token has a value to clear it via real input.
  const orchHasToken = await evaluate("document.getElementById('orch-bridge-token').value.length > 0");
  if (orchHasToken) {
    await click("#orch-advanced-diagnostics > summary");
    await clearField("#orch-bridge-token");
    assert.equal(await evaluate("document.getElementById('orch-bridge-token').value"), "");
    await click("#orch-advanced-diagnostics > summary");
  }
  await evaluate("document.getElementById('orch-panel').scrollIntoView({block:'center'})");
  await sleep(150);
  const image = await wsSend(pageWs, "Page.captureScreenshot", { format: "png" });
  writeFileSync(screenshot, Buffer.from(image.data, "base64"));
}
async function shutdownUI() {
  await click("#studio-shutdown");
  await waitFor("document.getElementById('studio-log').textContent.includes('shutdown 200')");
  bridgeClosedByUI = true;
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
    await waitFor("document.getElementById('studio-log').textContent.includes('project ')");

    // Create 3 distinct reusable user Agents via real canvas mouse/keyboard controls.
    const agentA = await createCanvasAgent("r34-org-agent", false, "org-model", "org-tool", "echo");
    const agentB = await createCanvasAgent("r34-ana-agent", true, "ana-model", "ana-tool", "echo");
    const agentC = await createCanvasAgent("r34-ver-agent", false, "ver-model", "ver-tool", "search");
    check(
      "three_user_agents_created_via_ui",
      Boolean(agentA.instanceId && agentB.instanceId && agentC.instanceId),
      JSON.stringify([agentA.instanceId, agentB.instanceId, agentC.instanceId]),
    );

    await registerAndSealSharedProfile([agentA, agentB, agentC]);
    await enableAutomaticEffects();

    // Primary Collaboration Workspace: load registered agents, assemble graph
    // without hand-written JSON, submit durable collaboration, advance A to done
    // and B partway, then safely hibernate!
    const loadedText = await clickDurable("#orch-refresh-agents", "refresh-agents");
    check(
      "primary_workspace_loaded_agents",
      loadedText.includes("3") && loadedText.includes("AUTHORIZED_AF_R34_DURABLE_COLLABORATION_GRANT_001"),
      loadedText,
    );
    await selectOptionContaining("#orch-agent-a", "r34-org-agent");
    await selectOptionContaining("#orch-agent-b", "r34-ana-agent");
    await selectOptionContaining("#orch-agent-c", "r34-ver-agent");
    await replaceField("#orch-durable-id", collabId);
    await replaceField("#orch-user-task", "obs=chrome-team-alpha");
    const builtText = await clickDurable("#orch-build-graph", "build-graph");
    check("collaboration_graph_assembled_without_hand_json", builtText.includes("3 个 Agent"), builtText);

    const submittedText = await clickDurable("#orch-durable-submit", "durable-submit");
    check("durable_collaboration_submitted", submittedText.includes(collabId) && submittedText.includes("running"), submittedText);

    // Step 1: submit A; Step 2: finish A; Step 3: submit B; Step 4 (child_max_turns=8): B partial!
    await clickDurable("#orch-durable-step", "durable-step");
    const afterA = await clickDurable("#orch-durable-step", "durable-step");
    check("agent_a_completed_in_phase_a", afterA.includes("已完成 (1)"), afterA);
    await clickDurable("#orch-durable-step", "durable-step");
    await replaceField("#orch-durable-child-turns", "4");
    const midB = await clickDurable("#orch-durable-step", "durable-step");
    check(
      "midway_state_a_done_b_active_c_pending",
      midB.includes("已完成 (1)") && midB.includes("活动中 (1)") && midB.includes("待调度 (1)"),
      midB,
    );

    // Safe-point hibernate primary collaboration!
    const hibText = await clickDurable("#orch-durable-hibernate", "durable-hibernate");
    check("primary_collaboration_safe_hibernated", hibText.includes("安全暂停关闭完成") && hibText.includes("待恢复 (1)"), hibText);

    // Also create & hibernate a second collaboration whose host exit receipt
    // will be withheld by the parent, proving explicit unauthorized refusal in Phase B!
    await clearField("#orch-durable-child-turns");
    await replaceField("#orch-durable-id", unauthCollabId);
    await clickDurable("#orch-build-graph", "build-graph");
    await clickDurable("#orch-durable-submit", "durable-submit");
    await clickDurable("#orch-durable-step", "durable-step");
    await clickDurable("#orch-durable-hibernate", "durable-hibernate");

    await shutdownUI();
    await capture();
    writeFileSync(
      resultPath,
      JSON.stringify({
        ok: checks.every((c) => c.passed),
        phase,
        checks,
        agents: [agentA, agentB, agentC],
        requests_count: requests.length,
      }, null, 2),
    );
  } else {
    // Phase B: fresh Bridge B on new port, restore user project + agents!
    const expectedAgents = JSON.parse(process.env.R34_AGENTS_JSON || "[]");
    await replaceField("#studio-project", project);
    await click("#studio-project-restore");
    await waitFor("document.getElementById('studio-log').textContent.includes('project-restore')");
    const restoreLog = await evaluate("document.getElementById('studio-log').textContent");
    assert.ok(restoreLog.includes("runs_restored=false"), `project-restore failed: ${restoreLog}`);
    check("project_restored_in_fresh_bridge_b", true, restoreLog.slice(0, 240));

    await registerAndSealSharedProfile(expectedAgents);
    await enableAutomaticEffects();

    // Inspect durable collaboration status before restore.
    await replaceField("#orch-durable-id", collabId);
    const statusText = await clickDurable("#orch-durable-status", "durable-status");
    check(
      "durable_status_verified_before_restore",
      statusText.includes("owner_generation=1") && statusText.includes("owner_released=是") && statusText.includes("host_exit_receipt=就绪"),
      statusText,
    );

    // Restore the EXACT SAME collaboration instance!
    const restoredText = await clickDurable("#orch-durable-restore", "durable-restore");
    check(
      "same_collaboration_restored_gen2",
      restoredText.includes("owner_generation=2") && restoredText.includes("只读恢复完成=1") && restoredText.includes("接管未完成=1"),
      restoredText,
    );

    // Continue remaining tasks (Agent B finishes, Agent C schedules & finishes) -> succeeded!
    const doneText = await clickDurable("#orch-durable-continue", "durable-continue");
    check(
      "restored_collaboration_completed_succeeded",
      doneText.includes("succeeded") && doneText.includes("已完成 (3)") && doneText.includes("step_a") && doneText.includes("step_b") && doneText.includes("step_c"),
      doneText,
    );
    check(
      "shared_profile_budget_not_refreshed",
      /model_calls:\s*[0-9a-f]+:(4|5|6|7|8|9|1\d)/.test(doneText),
      doneText,
    );

    // Demonstrate explicit unauthorized recovery refusal on unauthCollabId (no host exit receipt)!
    await replaceField("#orch-durable-id", unauthCollabId);
    const refusedText = await clickDurable("#orch-durable-restore", "durable-restore");
    check(
      "unauthorized_restore_refused_in_ui",
      refusedText.includes("r34_collab_exit_receipt_required"),
      refusedText,
    );

    // Switch summary back to primary succeeded collaboration for clear final screenshot!
    await replaceField("#orch-durable-id", collabId);
    await clickDurable("#orch-durable-status", "durable-status");

    await shutdownUI();
    await capture();
    writeFileSync(
      resultPath,
      JSON.stringify({
        ok: checks.every((c) => c.passed),
        phase,
        checks,
        requests_count: requests.length,
      }, null, 2),
    );
  }

  const external = requests.filter((url) => !/^https?:\/\/(127\.0\.0\.1|localhost)(:\d+)?\//.test(url) && !url.startsWith("about:") && !url.startsWith("data:"));
  check("zero_external_network", external.length === 0, JSON.stringify(external));
  const saved = JSON.parse(await (await import("node:fs")).readFileSync(resultPath, "utf8"));
  saved.checks = checks;
  saved.ok = checks.every((c) => c.passed);
  writeFileSync(resultPath, JSON.stringify(saved, null, 2));
  if (!saved.ok) process.exitCode = 1;
} catch (error) {
  console.error(error);
  writeFileSync(resultPath, JSON.stringify({ ok: false, phase, error: String(error && error.stack || error), checks }, null, 2));
  process.exitCode = 1;
} finally {
  try { pageWs?.close(); } catch {}
  try { browserWs?.close(); } catch {}
  try { chrome?.kill("SIGTERM"); } catch {}
  if (!bridgeClosedByUI) {
    try { await fetch(`${base}/api/shutdown`, { method: "POST", headers: { Authorization: `Bearer ${token}` } }); } catch {}
  }
}
