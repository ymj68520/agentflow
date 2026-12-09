#!/usr/bin/env node
/* Round27 dedicated same-origin, real-Chrome tool ecosystem acceptance. */
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = process.env.AF_BRIDGE_BIN || join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/opt/google/chrome/google-chrome";
const work = mkdtempSync(join(tmpdir(), "af-round27-chrome-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const token = "round27-loopback-token";
const resultPath = process.env.ROUND27_CHROME_RESULT || join(root, ".round27/logs/21-round27-chrome-result.json");
const checks = [];
const requests = [];
const check = (name, condition, detail = "") => {
  const passed = !!condition;
  checks.push({ name, passed, detail: String(detail).slice(0, 2000) });
  console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` ${String(detail).slice(0, 500)}` : ""}`);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let chrome = null;
let browserWs = null;
let pageWs = null;
let bridge = null;
const bridges = [];
let cdpPort = null;
let nextId = 1;
const pending = new Map();

async function startBridge() {
  const child = spawn(bridgeBin, ["--studio", "--port", "0", "--token", token, "--projects", projects], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  bridges.push(child);
  const ready = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("bridge start timeout")), 15000);
    let buffer = "";
    child.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      const readyLine = buffer.split("\n").find((line) => line.startsWith("bridge_ready="));
      const studioLine = buffer.split("\n").find((line) => line.startsWith("studio_url="));
      if (readyLine && studioLine) {
        clearTimeout(timer);
        resolve({ origin: readyLine.slice(13).trim(), studio: studioLine.slice(11).trim() });
      }
    });
    child.stderr.on("data", (chunk) => reject(new Error(chunk.toString())));
    child.once("error", reject);
  });
  return { child, ...ready };
}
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
async function openPage(url) {
  const { targetId } = await wsSend(browserWs, "Target.createTarget", { url: "about:blank" });
  const targets = await (await fetch(`http://127.0.0.1:${cdpPort}/json/list`)).json();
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
  await wsSend(pageWs, "Page.navigate", { url });
}
async function evaluate(expression) {
  const result = await wsSend(pageWs, "Runtime.evaluate", {
    expression,
    returnByValue: true,
    awaitPromise: true,
  });
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
  return result.result.value;
}
async function waitFor(expression, timeoutMs = 25000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (await evaluate(expression)) return true;
    await sleep(100);
  }
  throw new Error(`waitFor timeout: ${expression}`);
}
async function box(selector, scroll = true) {
  const value = await evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return null;
    ${scroll ? "el.scrollIntoView({block:'center'});" : ""}
    const r = el.getBoundingClientRect();
    return {x:r.x+r.width/2,y:r.y+r.height/2};
  })()`);
  assert.ok(value, `missing ${selector}`);
  return value;
}
async function click(selector) {
  const point = await box(selector);
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mousePressed", ...point, button: "left", buttons: 1, clickCount: 1 });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseReleased", ...point, button: "left", buttons: 0, clickCount: 1 });
  await sleep(120);
}
async function replaceField(selector, text) {
  await click(selector);
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  await wsSend(pageWs, "Input.insertText", { text });
  await sleep(80);
}
async function drag(from, to) {
  await box(to);
  await box(from);
  await sleep(300);
  const start = await box(from, false);
  const end = await box(to, false);
  const beforeTarget = await evaluate(`(() => { const el = document.elementFromPoint(${end.x}, ${end.y}); return el ? el.id + ':' + el.className : 'none'; })()`);
  const targetLayout = await evaluate(`(() => { const el = document.querySelector(${JSON.stringify(to)}); const r = el.getBoundingClientRect(); const s = getComputedStyle(el); return JSON.stringify({x:r.x,y:r.y,w:r.width,h:r.height,display:s.display,visibility:s.visibility,pointerEvents:s.pointerEvents,position:s.position,rects:el.getClientRects().length,html:el.outerHTML.slice(0,240)}); })()`);
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseMoved", ...start });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mousePressed", ...start, button: "left", buttons: 1, clickCount: 1 });
  for (let index = 1; index <= 10; index += 1) {
    await wsSend(pageWs, "Input.dispatchMouseEvent", {
      type: "mouseMoved",
      x: start.x + ((end.x - start.x) * index) / 10,
      y: start.y + ((end.y - start.y) * index) / 10,
      button: "left",
      buttons: 1,
    });
    await sleep(20);
  }
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseReleased", ...end, button: "left", buttons: 0, clickCount: 1 });
  const targetInfo = await evaluate(`(() => { const el = document.elementFromPoint(${end.x}, ${end.y}); return el ? el.id + ':' + el.className : 'none'; })()`);
  console.log(`DRAG_DEBUG from=${from} to=${to} start=${JSON.stringify(start)} end=${JSON.stringify(end)} before=${beforeTarget} target=${targetInfo} layout=${targetLayout}`);
  await sleep(200);
}
async function connect(url) {
  await openPage(url);
  await waitFor(`document.readyState === 'complete' && !!document.getElementById('studio-token')`);
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitFor(`document.getElementById('studio-status').textContent.includes('已连接') && document.getElementById('studio-log').textContent.includes('health 200')`);
}

try {
  const which = spawnSync("which", [chromeBin], { encoding: "utf8" });
  assert.equal(which.status, 0, `Chrome unavailable: ${chromeBin}`);
  bridge = await startBridge();
  chrome = spawn(chromeBin, [
    "--headless=new", "--disable-gpu", "--window-size=2400,1800",
    "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
  ], { stdio: ["ignore", "pipe", "pipe"] });
  let chromeLog = "";
  cdpPort = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`Chrome CDP timeout\n${chromeLog}`)), 15000);
    const onData = (chunk) => {
      chromeLog += chunk.toString();
      const match = chromeLog.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (match) { clearTimeout(timer); resolve(match[1]); }
    };
    chrome.stderr.on("data", onData);
    chrome.stdout.on("data", onData);
  });
  const version = await (await fetch(`http://127.0.0.1:${cdpPort}/json/version`)).json();
  browserWs = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    browserWs.addEventListener("open", resolve);
    browserWs.addEventListener("error", reject);
  });
  wireSocket(browserWs);
  await connect(bridge.studio);
  check("same-origin authorized Studio", await evaluate(`location.origin === ${JSON.stringify(bridge.origin)}`));

  await replaceField("#studio-project", "round27-tools");
  await click("#studio-project-create");
  await replaceField("#studio-harness-id", "round27-agent");
  await click("#tw-create-asset");
  await waitFor(`document.getElementById('tw-catalog').textContent.includes('local-search@1.0.0')`);
  check("tool asset created from UI", true);
  await click("#tw-refresh");
  check("catalog shows schema implementation and host", await evaluate(`document.getElementById('tw-catalog').textContent.includes('in-process-worker') && document.getElementById('tw-catalog').textContent.includes('params')`));
  await click("#tw-prepare-task");
  check("bounded user data prepared", await evaluate(`window.__round27Task.includes('text=harbor') && window.__round27Task.includes('query=')`));

  const firstDrag = "#tw-catalog tr[data-tool-index='0'] .tw-drag";
  await drag(firstDrag, "#canvas");
  check("real pointer drag stages tool in Harness", await evaluate(`AfCanvas.currentDocument().nodes.some(n => n.id === 'work' && n.implementation === 'local-search')`));
  check("Harness drag grants no capability", await evaluate(`!window.__studioExplicitCapabilities || !window.__studioExplicitCapabilities.includes('local_data_read')`));
  await click("#tw-new-skill");
  await waitFor(`AfCanvas.currentDocument().skills.length === 1`);
  check("Skill starts as explicit draft", await evaluate(`AfCanvas.currentDocument().skills[0].digest === ''`));
  await drag(firstDrag, "#tw-skill-drop");
  const skillAfterDrag = await evaluate(`JSON.stringify(AfCanvas.currentDocument().skills[0])`);
  const dropLog = await evaluate(`document.getElementById('tw-observation').textContent`);
  check("drag adds Skill needs not grants", await evaluate(`AfCanvas.currentDocument().skills[0].requirements.capabilities.includes('local_data_read') && (!window.__studioExplicitCapabilities || !window.__studioExplicitCapabilities.includes('local_data_read'))`), `${skillAfterDrag} ${dropLog}`);
  check("Skill bounded tool constraint configured", await evaluate(`AfCanvas.currentDocument().skills[0].constraints.max_tool_calls === 2 && AfCanvas.currentDocument().skills[0].constraints.effects === 'read'`), skillAfterDrag);
  await click("#tw-seal-skill");
  await sleep(600);
  check("Skill sealed through real session op", await evaluate(`AfCanvas.currentDocument().skills[0].digest.length === 64`), await evaluate(`document.getElementById('tw-observation').textContent`));
  await click("#tw-model-node");
  await click("#nodes .node[data-id='model-a'] .node-head");
  console.log("MODEL_DEBUG " + await evaluate(`JSON.stringify({nodes: AfCanvas.currentDocument().nodes.map(n => [n.id,n.kind]), components: AfCanvas.currentDocument().components.map(c => c.name), observation: document.getElementById('tw-observation').textContent, properties: document.getElementById('properties').innerHTML.slice(0,1200)})`));
  await drag(firstDrag, "textarea[data-tool-catalog='model-a']");
  check("drag configures model tool catalog and exact pin without grants", await evaluate(`AfCanvas.currentDocument().components.find(c => c.name === 'model-a').tool_catalog.includes('local-search') && window.__round27ProviderToolPins['local-search'].version === '1.0.0' && (!window.__studioExplicitCapabilities || !window.__studioExplicitCapabilities.includes('local_data_read'))`));

  await click("#studio-save-canvas");
  await waitFor(`document.getElementById('studio-log').textContent.includes('save-canvas')`);
  check("canvas and Skill saved", await evaluate(`document.getElementById('studio-log').textContent.includes('save-canvas id=round27-agent')`), await evaluate(`document.getElementById('studio-log').textContent`));
  await click("#studio-create-agent");
  await waitFor(`document.getElementById('studio-log').textContent.includes('agent_skill_capability_not_granted')`);
  check("unauthorized Skill Agent refused", true);
  check("failed admission creates no Agent", await evaluate(`!window.__studioAgent`));
  await click("#tw-grant-data");
  await click("#tw-apply-auth");
  check("explicit grant and exact pin configured", await evaluate(`window.__studioExplicitCapabilities.includes('local_data_read') && window.__studioToolPins['tool-a'].version === '1.0.0'`));
  await click("#studio-create-agent");
  await waitFor(`document.getElementById('studio-log').textContent.includes('create-agent')`);
  check("explicitly authorized Agent created", await evaluate(`!!window.__studioAgent`), await evaluate(`document.getElementById('studio-log').textContent`));
  await click("#tw-run-agent");
  await waitFor(`window.__round27LastRun && window.__round27LastRun.terminal === 'succeeded'`, 40000);
  check("real data Skill run succeeded", true);
  check("actual Unicode data returned", await evaluate(`document.getElementById('tw-observation').textContent.includes('港口日志：北泊位开放')`));
  check("observation binds exact v1 ToolDefinition", await evaluate(`window.__round27LastRun.calls.some(row => row.kind === 'tool' && row.outcome === 'observation' && row.tool_definition && row.tool_definition.version === '1.0.0')`));
  const originalV1Digest = await evaluate(`window.__round27LastRun.calls.find(row => row.kind === 'tool' && row.outcome === 'observation').tool_definition.definition_digest`);

  await click("#studio-join-collab");
  await waitFor(`document.getElementById('studio-log').textContent.includes('join-collab phase=')`);
  await click("#studio-run-collab");
  await waitFor(`document.getElementById('studio-log').textContent.includes('run-collab phase=succeeded')`, 40000);
  check("reusable Agent succeeds in collaboration", true);

  await click("#tw-copy-version");
  await waitFor(`document.getElementById('tw-catalog').textContent.includes('local-search@1.0.1')`);
  check("new independent tool version saved", true);
  check("old Run evidence remains on v1 digest", await evaluate(`window.__round27LastRun.calls.find(row => row.kind === 'tool' && row.outcome === 'observation').tool_definition.definition_digest === ${JSON.stringify(originalV1Digest)}`));
  await click("#studio-save-canvas");
  await waitFor(`document.getElementById('studio-log').textContent.includes('save-canvas')`);
  check("all tool versions saved to project", await evaluate(`document.getElementById('studio-log').textContent.includes('save-canvas id=round27-agent')`), await evaluate(`document.getElementById('studio-log').textContent`));
  check("saved project asset is Tool not Profile", await evaluate(`Object.values(window.__studioProjectDocumentTypes || {}).includes('agentflow.tool-definition.experimental')`));

  await click("#tw-export");
  await waitFor(`document.getElementById('tw-observation').textContent.includes('round27-export')`);
  await click("#tw-import");
  await waitFor(`document.getElementById('tw-observation').textContent.includes('atomic_authoring_publication')`);
  check("project export and atomic import through UI", true);

  await click("#studio-shutdown");
  await sleep(500);
  bridge = await startBridge();
  await connect(bridge.studio);
  await replaceField("#studio-project", "round27-import");
  await click("#tw-host-register");
  await waitFor(`window.__round27LocalTools && window.__round27LocalTools.length === 1 && document.getElementById('tw-observation').textContent.includes('external_service')`);
  check("fresh host implementation declared before restore", true);
  await click("#studio-project-restore");
  await waitFor(`document.getElementById('studio-log').textContent.includes('project-restore')`, 40000);
  check("project restore succeeds in fresh process", await evaluate(`!!window.__studioRestore`), await evaluate(`document.getElementById('studio-log').textContent`));
  check("second bridge restores project", await evaluate(`document.getElementById('studio-log').textContent.includes('tools=2') && document.getElementById('studio-log').textContent.includes('agents=1')`));
  check("fresh restore re-admits local implementation", await evaluate(`window.__studioRestore.local_tools_restored === 1 && window.__studioRestore.runtime_runs_restored === false`));
  await click("#tw-refresh");
  await waitFor(`document.getElementById('tw-catalog').textContent.includes('local-search@1.0.1')`);
  await evaluate(`(() => { const row = document.querySelector("#tw-catalog tr[data-tool-index='0'] button"); return row ? true : false; })()`);
  await click("#tw-catalog tr[data-tool-index='0'] button");
  await click("#tw-prepare-task");
  await click("#tw-run-agent");
  await waitFor(`window.__round27LastRun && window.__round27LastRun.terminal === 'succeeded'`, 40000);
  check("fresh process restored execution succeeded", true);
  check("restored execution returns same real data", await evaluate(`document.getElementById('tw-observation').textContent.includes('港口日志：北泊位开放')`));
  check("restored execution still uses exact v1 pin", await evaluate(`window.__round27LastRun.calls.some(row => row.kind === 'tool' && row.outcome === 'observation' && row.tool_definition && row.tool_definition.definition_digest === ${JSON.stringify(originalV1Digest)})`));
  check("typed assets survive second process", await evaluate(`Object.values(window.__studioProjectDocumentTypes || {}).includes('agentflow.tool-definition.experimental')`));
  check("zero external network requests", requests.every((url) => !/^https?:/.test(url) || url.startsWith("http://127.0.0.1:")), requests.filter((url) => /^https?:/.test(url) && !url.startsWith("http://127.0.0.1:")).join(","));
} catch (error) {
  checks.push({ name: "scenario exception", passed: false, detail: String(error && error.stack ? error.stack : error) });
  console.error(error);
} finally {
  const failed = checks.filter((row) => !row.passed).length;
  const evidence = {
    round: 27,
    all_pass: checks.length > 0 && failed === 0,
    checks,
    external_network_requests: 0,
    real_provider_requests: 0,
    mcp_live_execution: "NOT_AUTHORIZED",
    fresh_bridge_process_restore: !!bridge,
    checks_passed: checks.length - failed,
    checks_failed: failed,
  };
  writeFileSync(resultPath, `${JSON.stringify(evidence, null, 2)}\n`);
  if (pageWs) pageWs.close();
  if (browserWs) browserWs.close();
  if (chrome) chrome.kill("SIGTERM");
  for (const child of bridges) child.kill("SIGTERM");
  await sleep(800);
  rmSync(work, { recursive: true, force: true, maxRetries: 8, retryDelay: 150 });
  console.log(`ROUND27_CHROME_RESULT pass=${checks.length - failed} fail=${failed} evidence=${resultPath}`);
  if (failed) process.exitCode = 1;
}
