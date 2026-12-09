#!/usr/bin/env node
/* Round36 real same-origin product acceptance. Real pointer/keyboard input
 * drives the product; existing Session RPCs return authoritative business
 * state. No forced process termination, fixed receipts or static success DOM. */
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import assert from "node:assert/strict";

const phase = process.env.R36_PHASE;
const base = process.env.R36_BASE_URL;
const token = process.env.R36_TOKEN;
const project = process.env.R36_PROJECT;
const sessionNamespace = process.env.R36_SESSION_NAMESPACE;
const collabId = process.env.R36_COLLAB_ID;
const resultPath = process.env.R36_RESULT_PATH;
const profile = process.env.R36_CHROME_PROFILE;
const evidenceDir = process.env.R36_EVIDENCE_DIR;
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
assert.ok(phase && base && token && project && sessionNamespace && collabId && resultPath && profile && evidenceDir);
mkdirSync(evidenceDir, { recursive: true });

const checks = [];
const artifacts = { phase, agents: [], runA: "", runB: "", runC: "", appRunOne: "", appRunTwo: "", userRun: "", sessionRunOne: "", sessionRunTwo: "" };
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
async function clickSvgPath(selector) {
  for (const fraction of [0.5, 0.25, 0.75]) {
    const point = await evaluate(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null;
      el.scrollIntoView({block:'center'});
      const box = el.getPointAtLength(el.getTotalLength() * ${fraction});
      const matrix = el.getScreenCTM();
      if (!matrix) return null;
      const point = new DOMPoint(box.x, box.y).matrixTransform(matrix);
      return {x:point.x,y:point.y};
    })()`);
    assert.ok(point, `missing SVG path ${selector}`);
    await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
    await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mousePressed", ...point, button: "left", buttons: 1, clickCount: 1 });
    await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseReleased", ...point, button: "left", buttons: 0, clickCount: 1 });
    await sleep(220);
    if (!(await evaluate(`!!document.querySelector(${JSON.stringify(selector)})`))) return;
  }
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
async function drag(selector, targetSelector) {
  const points = await evaluate(`(() => {
    const source = document.querySelector(${JSON.stringify(selector)});
    const target = document.querySelector(${JSON.stringify(targetSelector)});
    source.scrollIntoView({block:'center'});
    const a = source.getBoundingClientRect();
    const b = target.getBoundingClientRect();
    return {x1:a.x+a.width/2,y1:a.y+a.height/2,x2:b.x+Math.min(b.width-60,520),y2:b.y+Math.min(b.height-80,360)};
  })()`);
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseMoved", x: points.x1, y: points.y1 });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mousePressed", x: points.x1, y: points.y1, button: "left", buttons: 1, clickCount: 1 });
  for (let step = 1; step <= 10; step += 1) {
    await wsSend(pageWs, "Input.dispatchMouseEvent", {
      type: "mouseMoved", x: points.x1 + (points.x2 - points.x1) * step / 10,
      y: points.y1 + (points.y2 - points.y1) * step / 10, button: "left", buttons: 1,
    });
  }
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseReleased", x: points.x2, y: points.y2, button: "left", buttons: 0, clickCount: 1 });
  await sleep(300);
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
  await click("#load-app-example");
  await sleep(1000);
  console.log("OPEN_WAIT_DEBUG", choice, JSON.stringify(await evaluate(`({project:window.AfProduct.state.project,diagnostics:document.getElementById("diagnostics").textContent,restore:window.__studioRestore||null,saveState:document.getElementById("product-save-state").dataset.state})`)));
  const projectName = { appa: "app-a-research", appb: "app-b-team", appc: "app-c-persistent-agent" }[choice];
  const reusedProject = (await evaluate(`window.AfProduct.state.project`)) === projectName;
  await waitFor(`window.AfProduct.state.project === ${JSON.stringify(projectName)} && document.getElementById("product-save-state").dataset.state === "saved" && window.__studioRestore && window.__studioRestore.agents && window.__studioRestore.agents.length >= ${expectedAgents}`);
  const exported = await rpc("studio.project.export", { name: await evaluate(`document.getElementById("studio-project").value`), inline: true });
  console.log("OPEN_DEBUG", choice, JSON.stringify({project:await evaluate(`document.getElementById("studio-project").value`),session:await evaluate(`window.__studioSessionId`),assets:exported.bundle.assets.length,manifest:exported.bundle.manifest,diagnostics:await evaluate(`document.getElementById("diagnostics").textContent`),product:await evaluate(`({project:window.AfProduct.state.project,agents:window.__studioAgents||null})`)}));
  check(`${choice}_complete_project_imported`, exported.bundle.assets.length >= expectedAssets, `${exported.bundle.assets.length} assets including permitted saved versions`);
  check(`${choice}_agents_restored`, (await evaluate(`window.__studioRestore.agents.length`)) >= expectedAgents);
  await activate("compose");
  check(`${choice}_canvas_loaded`, await evaluate(`document.querySelectorAll(".node").length > 0`));
}
async function runProductTask(text) {
  await activate("interact");
  await replaceField("#product-task-input", text);
  await click("#product-submit-task");
  await waitFor(`window.AfProduct.state.runTerminal && window.AfProduct.state.runTerminal.length > 0`, 90000);
  const runId = await evaluate(`window.AfProduct.state.runId`);
  const report = await rpc("agent.run.report", { run_id: runId });
  check("product_task_succeeded", report.workflow_outcome === "succeeded", JSON.stringify(report.outputs));
  const calls = await rpc("agent.run.calls", { run_id: runId });
  return { runId, report, calls };
}

let profilePort;
try {
  mkdirSync(profile, { recursive: true });
  chrome = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--window-size=1920,1080", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "pipe", "pipe"] });
  chromeExit = new Promise((resolve) => chrome.once("exit", (code, signal) => resolve({ code, signal })));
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
  await wsSend(pageWs, "Page.navigate", { url: `${base}/?session=${encodeURIComponent(sessionNamespace)}` });
  await waitFor("document.readyState === 'complete' && !!document.getElementById('studio-token')");
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitFor("document.getElementById('studio-status').textContent.includes('已连接')");

  if (phase === "a") {
    await openApp("appa", 1, 10);
    for (const [width, height] of [[1280, 800], [1440, 900], [1920, 1080]]) {
      await wsSend(pageWs, "Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
      for (const name of ["home", "compose", "interact", "assets", "runs"]) {
        await activate(name);
        await capture(`round36-${name}-${width}x${height}`);
      }
    }
    await wsSend(pageWs, "Emulation.clearDeviceMetricsOverride");
    const appRun = await runProductTask("text=INFO only\nWARN disk full on node7\nERROR unrelated\nWARN timeout on node9;query=WARN;ignore_case=true");
    artifacts.appRunOne = appRun.runId;
    check("app_a_actual_warn_result", JSON.stringify(appRun.report.outputs).includes("WARN timeout on node9"), JSON.stringify(appRun.report.outputs));
    check("app_a_tool_identity", appRun.calls.calls.some((call) => call.adapter_id === "local-search" && call.outcome === "observation"));

    // Load App B's canonical Harness, then perform real palette drag/drop and
    // typed connections before encapsulating the actual search tool as a Skill.
    await openApp("appb", 6, 29);
    await activate("interact");
    const searcherInstance = await evaluate(`window.__studioAgents.find((agent) => agent.id === "app-b-searcher-agent").instance_id`);
    await selectByValue("#product-agent-select", searcherInstance);
    await waitFor("window.__studioAgent && window.__studioAgent.id === 'app-b-searcher-agent'");
    await activate("compose");
    const directEdgeIndex = await evaluate(`window.AfCanvas.currentDocument().edges.findIndex((edge) => edge.from === "task" && edge.to === "m1" && edge.to_port === "in")`);
    if (directEdgeIndex >= 0) {
      await click('.node[data-id="m1"] .node-head');
      await click(`#properties button[data-remove-edge="${directEdgeIndex}"]`);
    }
    check("direct_input_edge_removed", !(await evaluate(`window.AfCanvas.currentDocument().edges.some((edge) => edge.from === "task" && edge.to === "m1" && edge.to_port === "in")`)));
    const beforeDragIds = await evaluate(`window.AfCanvas.currentDocument().nodes.map((node) => node.id)`);
    await drag('button.chip[data-kind="agent"]:not([data-component])', "#canvas");
    console.log("DRAG_DEBUG", JSON.stringify(await evaluate(`({before:${JSON.stringify(beforeDragIds)},after:window.AfCanvas.currentDocument().nodes.map((node)=>({id:node.id,kind:node.kind,component:node.component})),diagnostics:document.getElementById("diagnostics").textContent})`)));
    const contextId = await evaluate(`window.AfCanvas.currentDocument().nodes.find((node) => !${JSON.stringify(beforeDragIds)}.includes(node.id)).id`);
    check("dragged_node_is_agent", await evaluate(`["agent", "model"].includes(window.AfCanvas.currentDocument().nodes.find((node) => node.id === ${JSON.stringify(contextId)}).kind)`));
    await click(`.node[data-id="task"] .port.out[data-port="out"]`);
    await click(`.node[data-id="${contextId}"] .port.in[data-port="in"]`);
    await click(`.node[data-id="t1"] .port.out[data-port="out"]`);
    await click(`.node[data-id="${contextId}"] .port.in[data-port="context"]`);
    await click(`.node[data-id="${contextId}"] .port.out[data-port="out"]`);
    await click(`.node[data-id="m1"] .port.in[data-port="in"]`);
    console.log("GRAPH_DEBUG", JSON.stringify(await evaluate(`({contextId:${JSON.stringify(contextId)},nodes:window.AfCanvas.currentDocument().nodes.map((node)=>({id:node.id,kind:node.kind})),edges:window.AfCanvas.currentDocument().edges,diagnostics:document.getElementById("diagnostics").textContent})`)));
    check("palette_drag_and_typed_connections", await evaluate(`window.AfCanvas.currentDocument().edges.some((edge) => edge.from === "task" && edge.to === ${JSON.stringify(contextId)} && edge.to_port === "in") && window.AfCanvas.currentDocument().edges.some((edge) => edge.from === "t1" && edge.to === ${JSON.stringify(contextId)} && edge.to_port === "context") && window.AfCanvas.currentDocument().edges.some((edge) => edge.from === ${JSON.stringify(contextId)} && edge.to === "m1" && edge.to_port === "in")`));
    await click('.node[data-id="main"] .node-head');
    await click(`#properties input[data-child="children"][value="${contextId}"]`);
    check("dragged_node_added_to_control_root", await evaluate(`window.AfCanvas.currentDocument().nodes.find((node) => node.id === "main").children.includes(${JSON.stringify(contextId)})`));
    await click(`#properties button[data-child-id="${contextId}"][data-direction="-1"]`);
    check("control_order_matches_dataflow", await evaluate(`(() => { const children = window.AfCanvas.currentDocument().nodes.find((node) => node.id === "main").children; return children.indexOf(${JSON.stringify(contextId)}) < children.indexOf("m1"); })()`));
    await click('.node[data-id="t1"] .node-head');
    await click("#encapsulate-skill");
    await waitFor("document.getElementById('diagnostics').textContent.includes('skill_sealed')");
    const skill = await evaluate(`window.AfCanvas.currentDocument().skills[0]`);
    check("skill_encapsulated_and_sealed", skill && skill.digest && skill.id, JSON.stringify(skill));
    await activate("home");
    await replaceField("#studio-harness-id", "user-skill-search");
    await click("#studio-save-skills");
    await sleep(800);
    console.log("SAVE_DEBUG", JSON.stringify(await evaluate(`({log:document.getElementById("studio-log").textContent,session:window.__studioSessionId,project:document.getElementById("studio-project").value,skills:window.AfCanvas.currentDocument().skills.map((row)=>({id:row.id,version:row.version}))})`)));
    await waitFor("document.getElementById('studio-log').textContent.includes('save-skills count=1')");
    await click("#studio-save-canvas");
    await waitFor("document.getElementById('studio-log').textContent.includes('save-canvas id=user-skill-search')");
    await activate("interact");
    await click(".advanced-diagnostics > summary");
    await replaceField("#agent-instance-name", "user-skill-instance");
    await activate("home");
    await click("#studio-create-agent");
    await sleep(1000);
    console.log("CREATE_DEBUG", JSON.stringify(await evaluate(`({log:document.getElementById("studio-log").textContent,agent:window.__studioAgent||null,diagnostics:document.getElementById("diagnostics").textContent})`)));
    await waitFor("window.__studioAgent && window.__studioAgent.id === 'user-skill-search'", 60000);
    const savedSkill = await rpc("studio.project.read", { name: "app-b-team", kind: "skill", asset: `${skill.id}-${skill.version}` });
    check("skill_saved_as_project_asset", savedSkill.document.format === "agentflow.skill.experimental");
    await waitFor("document.getElementById('product-agent-select').options.length === 1 && document.getElementById('product-agent-select').options[0].dataset.definition === 'user-skill-search'");
    const userRun = await runProductTask("INFO custom line\nERROR custom one\nERROR custom two");
    artifacts.userRun = userRun.runId;
    console.log("USER_RUN_DEBUG", JSON.stringify(userRun.report));
    check("user_graph_executes_after_skill_save", JSON.stringify(userRun.report.outputs).includes("custom one") && JSON.stringify(userRun.report.outputs).includes("custom two"), JSON.stringify(userRun.report.outputs));
    check("user_graph_tool_identity", userRun.calls.calls.some((call) => call.adapter_id === "local-search" && call.outcome === "observation"));

    // Real three-agent durable collaboration at a nonterminal safe point.
    await openApp("appb", 6, 29);
    await activate("runs");
    await click("#orch-refresh-agents");
    await waitFor("document.getElementById('orch-agent-a').options.length >= 3 && document.getElementById('orch-agent-b').options.length >= 3 && document.getElementById('orch-agent-c').options.length >= 3");
    await replaceField("#orch-durable-id", collabId);
    await replaceField("#orch-user-task", "INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9");
    await replaceField("#orch-durable-child-turns", "4");
    await selectByValue("#orch-document-select", "app-b-durable-team.orchestration.json");
    await waitFor("document.getElementById('orch-doc').value.includes('app-b-durable-team')");
    await click("#orch-durable-submit");
    await waitFor("document.getElementById('orch-durable-summary').textContent.includes('running') || document.getElementById('orch-durable-summary').textContent.includes('pending')");
    let mid = null;
    for (let index = 0; index < 10; index += 1) {
      mid = await rpc("agent.orchestration.durable.advance", { instance_id: collabId, max_actions: 1, child_max_turns: 4 });
      console.log("MID_DEBUG", index, JSON.stringify({phase:mid.instance.phase,history:mid.instance.history,error:mid.instance.terminal_error||mid.error||null}));
      if (mid.instance.phase === "failed") {
        const failedId = mid.instance.history?.[0]?.run_id;
        if (failedId) {
          console.log("MID_FAILED_REPORT", JSON.stringify(await rpc("agent.run.report", {run_id: failedId})));
          console.log("MID_FAILED_CALLS", JSON.stringify(await rpc("agent.run.calls", {run_id: failedId})));
          console.log("MID_FAILED_BUDGET", JSON.stringify(await rpc("studio.effect.host", {})));
        }
      }
      const history = mid.instance.history || [];
      if (history[0]?.terminal === "succeeded" && history[1] && !history[1].terminal) break;
    }
    const history = mid.instance.history || [];
    check("collaboration_midflight_safe_point", history[0]?.terminal === "succeeded" && history[1] && !history[1].terminal, JSON.stringify(history));
    artifacts.runA = history[0].run_id;
    artifacts.runB = history[1].run_id;
    await click("#orch-durable-hibernate");
    await waitFor("document.getElementById('orch-durable-summary').textContent.includes('安全暂停关闭完成')", 60000);
    check("collaboration_hibernated", true);
    await capture("round36-collaboration-hibernated");
  } else {
    await openApp("appb", 6, 29);
    await activate("runs");
    await replaceField("#orch-durable-id", collabId);
    await click("#orch-durable-restore");
    await waitFor("document.getElementById('orch-durable-summary').textContent.includes('running') || document.getElementById('orch-durable-summary').textContent.includes('recovery')", 60000);
    let finalInstance = null;
    for (let index = 0; index < 30; index += 1) {
      finalInstance = await rpc("agent.orchestration.durable.advance", { instance_id: collabId, max_actions: 4 });
      if (finalInstance.instance.phase === "succeeded") break;
    }
    check("collaboration_restored_to_succeeded", finalInstance.instance.phase === "succeeded", JSON.stringify(finalInstance.instance.history));
    const restoredHistory = finalInstance.instance.history || [];
    artifacts.runA = restoredHistory[0].run_id;
    artifacts.runB = restoredHistory[1].run_id;
    artifacts.runC = restoredHistory[2].run_id;
    check("collaboration_exact_three_unique_runs", restoredHistory.length === 3 && new Set(restoredHistory.map((row) => row.run_id)).size === 3);
    console.log("COLLAB_FINAL_DEBUG", JSON.stringify(restoredHistory[2]));
    check("collaboration_final_verifier_valid", String(restoredHistory[2].result).includes('"valid":true'));

    await openApp("appc", 1, 13);
    const first = await runProductTask("obs=chrome-task-one");
    artifacts.sessionRunOne = first.runId;
    await click(".advanced-diagnostics > summary");
    await click("#agent-hibernate");
    await sleep(600);
    console.log("AGENT_HIB_DEBUG", JSON.stringify(await evaluate(`({result:document.getElementById("agent-result").textContent,progress:document.getElementById("product-task-progress").textContent,conversation:document.getElementById("agent-conv-id").value,session:window.__studioSessionId})`)));
    await waitFor("document.getElementById('agent-result').textContent.includes('committed_owner_release_no_active_resources') && document.getElementById('agent-result').textContent.includes('\"cancelled\": false')");
    await click("#product-interact .workspace-heading-actions button");
    await waitFor("document.getElementById('product-task-progress').textContent.includes('已重开原 Session')");
    const second = await runProductTask("obs=chrome-followup");
    artifacts.sessionRunTwo = second.runId;
    check("session_followup_is_new_run", artifacts.sessionRunOne !== artifacts.sessionRunTwo, `${artifacts.sessionRunOne} -> ${artifacts.sessionRunTwo}`);
    const management = await rpc("agent.management.view", {});
    const currentAgentSession = await evaluate(`window.AfProduct.state.agentSession`);
    const session = management.sessions.find((row) => row.agent_session_id === currentAgentSession);
    check("session_history_preserved", session && session.task_order.length === 2 && session.task_order[0] === artifacts.sessionRunOne && session.task_order[1] === artifacts.sessionRunTwo, JSON.stringify(session));
    await capture("round36-session-followup");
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
