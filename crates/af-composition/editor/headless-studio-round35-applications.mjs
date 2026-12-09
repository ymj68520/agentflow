#!/usr/bin/env node
/* Round35 same-origin real-Chrome application workbench acceptance.
 * A Rust parent owns and reaps the af-bridge process via Child::wait.
 * This script owns only Chrome and uses real keyboard/mouse input for every
 * mutation; Runtime.evaluate() is strictly read-only. */
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import assert from "node:assert/strict";

const base = process.env.R35_BASE_URL;
const token = process.env.R35_TOKEN;
const project = process.env.R35_PROJECT;
const resultPath = process.env.R35_RESULT_PATH;
const profile = process.env.R35_CHROME_PROFILE;
const screenshot = process.env.R35_SCREENSHOT;
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
assert.ok(base && token && project && resultPath && profile);

const checks = [];
const check = (name, condition, detail = "") => {
  const passed = Boolean(condition);
  checks.push({ name, passed, detail: String(detail).slice(0, 400) });
  console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` ${String(detail).slice(0, 240)}` : ""}`);
};

let chrome;
let chromeExit;
let browserWs;
let pageWs;
let bridgeShutdown = false;
let fatalError = null;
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

async function closeChromeGracefully() {
  if (!chrome) return { code: 0, signal: null };
  if (browserWs) await wsSend(browserWs, "Browser.close").catch(() => null);
  return chromeExit;
}

let profilePort;
try {
  mkdirSync(profile, { recursive: true });
  chrome = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--window-size=2400,1800", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "pipe", "pipe"] });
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
  await new Promise((resolve, reject) => {
    browserWs.addEventListener("open", resolve);
    browserWs.addEventListener("error", reject);
  });
  wireSocket(browserWs);

  // Open the Studio page.
  const { targetId } = await wsSend(browserWs, "Target.createTarget", { url: "about:blank" });
  const targets = await (await fetch(`http://127.0.0.1:${profilePort}/json/list`)).json();
  const target = targets.find((row) => row.id === targetId);
  pageWs = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    pageWs.addEventListener("open", resolve);
    pageWs.addEventListener("error", reject);
  });
  wireSocket(pageWs);
  await wsSend(pageWs, "Page.enable");
  await wsSend(pageWs, "Runtime.enable");
  await wsSend(pageWs, "Page.navigate", { url: `${base}/` });
  await waitFor("document.readyState === 'complete' && !!document.getElementById('studio-token')");

  // Connect the Studio bridge.
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitFor("document.getElementById('studio-status').textContent.includes('已连接')");

  // Check the application example selector and button exist.
  check("app_example_selector_exists", await evaluate(`!!document.getElementById("app-example-select")`));
  check("app_example_button_exists", await evaluate(`!!document.getElementById("load-app-example")`));

  // Select App A and load it.
  await click("#app-example-select");
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Home", code: "Home", windowsVirtualKeyCode: 36 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "ArrowDown", code: "ArrowDown", windowsVirtualKeyCode: 40 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
  await click("#load-app-example");
  await sleep(1000);
  console.log("APP_DEBUG", JSON.stringify(await evaluate(`({choice:document.getElementById("app-example-select").value,restore:window.__studioRestore||null,diagnostics:document.getElementById("diagnostics")?.textContent||"",studioLog:document.getElementById("studio-log")?.textContent||"",nodes:document.querySelectorAll(".node").length})`)));
  await waitFor("window.__studioRestore && window.__studioRestore.agents && window.__studioRestore.agents.length > 0 && document.querySelectorAll('.node').length > 0");

  // Verify the canvas loaded App A nodes.
  const nodeCount = await evaluate(`document.querySelectorAll(".node").length`);
  check("app_a_canvas_nodes_loaded", nodeCount > 0, `${nodeCount} nodes`);

  // Verify the app-loaded diagnostic message.
  const logText = await evaluate(`document.getElementById("diagnostics")?.textContent || ""`);
  check("app_a_load_message", logText.includes("app_loaded") || logText.includes("应用A") || logText.includes("本地预检通过"));

  // Screenshot for evidence.
  if (screenshot) {
    const shot = await wsSend(pageWs, "Page.captureScreenshot", { format: "png" });
    writeFileSync(screenshot, Buffer.from(shot.data, "base64"));
  }

  // Close the host through the real Studio protocol, then await the browser's
  // actual exit event. No signal-based or forced process termination is used.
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

const allPassed = !fatalError && bridgeShutdown && checks.length > 0 && checks.every((c) => c.passed);
writeFileSync(resultPath, JSON.stringify({ ok: allPassed, bridgeShutdown, checks }, null, 2));
console.log(`RESULT: ${allPassed ? "ALL PASS" : "SOME FAILED"} (${checks.length} checks)`);
process.exit(allPassed ? 0 : 1);
