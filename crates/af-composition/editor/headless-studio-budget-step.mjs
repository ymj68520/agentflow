#!/usr/bin node
/*
 * Same-origin Studio: budget, validation location, one advance, then cancel.
 *
 * Chrome pointer and keyboard events only. This script does not POST a
 * harness and does not mutate the graph through Runtime.evaluate.
 */
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const token = "budget-step-token";
const work = mkdtempSync(join(tmpdir(), "af-budget-step-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, "docs/implementation/sustainable-collaboration/round13-logs");
mkdirSync(logDir, { recursive: true });
const results = [];
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  results.push([name, !!cond, detail]);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const bridge = spawn(bridgeBin, ["--studio", "--port", "0", "--token", token, "--projects", projects], {
  stdio: ["ignore", "pipe", "pipe"],
});
let chrome = null;
let bridgeErr = "";

try {
  const ready = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`bridge did not start\n${bridgeErr}`)), 15000);
    let buffer = "";
    let settled = false;
    bridge.stdout.on("data", (chunk) => {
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
    bridge.stderr.on("data", (chunk) => { bridgeErr += chunk.toString(); });
    bridge.on("exit", (code) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(new Error(`bridge exited ${code}\n${bridgeErr}`));
    });
  });
  check("studio-url-has-no-token", !ready.studio.includes(token), ready.studio);
  chrome = spawn(chromeBin, [
    "--headless=new", "--disable-gpu", "--window-size=1600,1200",
    "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
  ], { stdio: ["ignore", "pipe", "pipe"] });
  let chromeLog = "";
  const cdpPort = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`chrome did not expose CDP\n${chromeLog}`)), 15000);
    const onData = (chunk) => {
      chromeLog += chunk.toString();
      const match = chromeLog.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (match) { clearTimeout(timer); resolve(match[1]); }
    };
    chrome.stderr.on("data", onData);
    chrome.stdout.on("data", onData);
  });
  const version = await (await fetch(`http://127.0.0.1:${cdpPort}/json/version`)).json();
  const browserWs = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    browserWs.addEventListener("open", resolve);
    browserWs.addEventListener("error", reject);
  });
  let nextId = 1;
  const pending = new Map();
  browserWs.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pending.has(msg.id)) {
      const waiter = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) waiter.reject(new Error(msg.error.message));
      else waiter.resolve(msg.result);
    }
  });
  const send = (method, params = {}) => {
    const id = nextId++;
    const done = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
    browserWs.send(JSON.stringify({ id, method, params }));
    return done;
  };
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const listed = await (await fetch(`http://127.0.0.1:${cdpPort}/json/list`)).json();
  const pageTarget = listed.find((target) => target.id === targetId);
  const pageWs = new WebSocket(pageTarget.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    pageWs.addEventListener("open", resolve);
    pageWs.addEventListener("error", reject);
  });
  const pagePending = new Map();
  pageWs.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pagePending.has(msg.id)) {
      const waiter = pagePending.get(msg.id);
      pagePending.delete(msg.id);
      if (msg.error) waiter.reject(new Error(msg.error.message));
      else waiter.resolve(msg.result);
    }
  });
  const page = (method, params = {}) => {
    const id = nextId++;
    const done = new Promise((resolve, reject) => pagePending.set(id, { resolve, reject }));
    pageWs.send(JSON.stringify({ id, method, params }));
    return done;
  };
  const evalPage = async (expression) => {
    const result = await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.text || "page exception");
    return result.result.value;
  };
  await page("Page.enable");
  await page("Runtime.enable");
  await page("Page.navigate", { url: ready.studio });
  for (let i = 0; i < 50; i += 1) {
    if ((await evalPage("document.readyState")) === "complete") break;
    await sleep(100);
  }
  check("same-origin", (await evalPage("location.origin")) === ready.origin);

  async function box(selector, scroll = false) {
    const rect = await evalPage(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null;
      if (${scroll ? "true" : "false"}) el.scrollIntoView({ block: "center", inline: "center" });
      const r = el.getBoundingClientRect();
      return { x: r.x, y: r.y, width: r.width, height: r.height, cx: r.x + r.width / 2, cy: r.y + r.height / 2 };
    })()`);
    assert.ok(rect && rect.width > 0, `missing ${selector}`);
    return rect;
  }
  async function mouse(type, x, y) {
    await page("Input.dispatchMouseEvent", {
      type, x, y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1,
    });
  }
  async function click(selector) {
    const target = await box(selector, true);
    await mouse("mouseMoved", target.cx, target.cy);
    await mouse("mousePressed", target.cx, target.cy);
    await mouse("mouseReleased", target.cx, target.cy);
  }
  async function drag(from, to) {
    await mouse("mouseMoved", from.x, from.y);
    await mouse("mousePressed", from.x, from.y);
    for (let i = 1; i <= 12; i += 1) {
      await mouse("mouseMoved", from.x + ((to.x - from.x) * i) / 12, from.y + ((to.y - from.y) * i) / 12);
    }
    await mouse("mouseReleased", to.x, to.y);
  }
  async function key(keyName, code, vk, modifiers = 0) {
    await page("Input.dispatchKeyEvent", { type: "rawKeyDown", key: keyName, code, windowsVirtualKeyCode: vk, modifiers });
    await page("Input.dispatchKeyEvent", { type: "keyUp", key: keyName, code, windowsVirtualKeyCode: vk, modifiers });
  }
  async function replaceField(selector, text) {
    await click(selector);
    await key("a", "KeyA", 65, 2);
    await page("Input.insertText", { text });
    await key("Tab", "Tab", 9);
    await sleep(80);
  }
  async function waitLog(marker, timeoutMs = 20000) {
    const started = Date.now();
    let text = "";
    while (Date.now() - started < timeoutMs) {
      text = await evalPage("document.getElementById('studio-log').textContent");
      if (text.includes(marker)) return text;
      await sleep(200);
    }
    throw new Error(`timeout waiting for ${marker}\n${text.slice(0, 900)}`);
  }

  await replaceField("#studio-token", token);
  await click("#studio-connect");
  check("authorized-health", (await waitLog("health ")).includes("200"));
  await replaceField("#studio-project", "canvas-step");
  await replaceField("#studio-harness-id", "canvas-step");
  await click("#studio-project-create");
  check("project-created", (await waitLog("project ")).includes("canvas-step"));
  await click("#clear");
  await sleep(150);

  const canvas = await box("#canvas", true);
  async function dragKind(kind, drop) {
    const chip = await box(`.chip[data-kind="${kind}"]`, true);
    const before = await evalPage("document.querySelectorAll('#nodes .node').length");
    await drag({ x: chip.cx, y: chip.cy }, drop);
    await sleep(120);
    const after = await evalPage("document.querySelectorAll('#nodes .node').length");
    assert.equal(after, before + 1, `drag ${kind} missed`);
  }
  await dragKind("sequence", { x: canvas.x + 80, y: canvas.y + 80 });
  await dragKind("input", { x: canvas.x + 280, y: canvas.y + 70 });
  await dragKind("agent", { x: canvas.x + 500, y: canvas.y + 150 });
  const ids = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => ({ id: n.dataset.id, kind: n.querySelector('.node-kind').textContent }))");
  const sequence = ids.find((row) => row.kind === "sequence");
  const input = ids.find((row) => row.kind === "input");
  const agent = ids.find((row) => row.kind === "agent");
  check("dragged-graph", !!(sequence && input && agent), JSON.stringify(ids));

  await click("#validate");
  await sleep(200);
  const diagnostics = await evalPage("document.getElementById('diagnostics').textContent");
  const located = await evalPage("document.getElementById('diagnostics').dataset.located");
  const marked = await evalPage(`!!document.querySelector('#nodes .node[data-id="${agent.id}"].error-located')`);
  check("located-validation-error", located === agent.id && diagnostics.includes(agent.id) && marked === true, `${located} ${diagnostics.slice(0, 180)}`);

  await replaceField('input[data-budget="model_calls"]', "nope");
  await sleep(150);
  const rejected = await evalPage("document.getElementById('diagnostics').textContent");
  check("budget-rejected", rejected.includes("budget_rejected"), rejected.slice(0, 160));
  await replaceField('input[data-budget="model_calls"]', "4");
  await sleep(200);
  const budgetValue = await evalPage(`document.querySelector('input[data-budget="model_calls"]') && document.querySelector('input[data-budget="model_calls"]').value`);
  check("budget-set", budgetValue === "4", String(budgetValue));

  const outPort = await box(`#nodes .node[data-id="${input.id}"] .port.out .dot`);
  const inPort = await box(`#nodes .node[data-id="${agent.id}"] .port.in .dot`);
  await drag({ x: outPort.cx, y: outPort.cy }, { x: inPort.cx, y: inPort.cy });
  await sleep(150);
  await click(`#nodes .node[data-id="${sequence.id}"] .ports small`);
  await sleep(120);
  await click(`input[data-child="children"][value="${agent.id}"]`);
  await sleep(120);
  await click(`#nodes .node[data-id="${input.id}"] .node-kind`);
  await sleep(120);
  await replaceField('input[data-k="name"]', "task");
  await click(`#nodes .node[data-id="${agent.id}"] .node-kind`);
  await sleep(120);
  await replaceField('input[data-adapter="prefix"]', "canvas");
  await click("#canvas-counts");
  await sleep(120);

  await click("#studio-save-canvas");
  check("saved-canvas", (await waitLog("save-canvas ")).includes("save-canvas id=canvas-step") && !(await evalPage("document.getElementById('studio-log').textContent")).includes("save-canvas FAIL"));
  const harnessText = readFileSync(join(projects, "canvas-step", "harnesses", "canvas-step.harness.json"), "utf8");
  check("saved-budget-and-graph", harnessText.includes("model_calls") && harnessText.includes(agent.id) && !harnessText.includes("react_model"), harnessText.slice(0, 160));

  await click("#studio-create-agent");
  check("created-agent", (await waitLog("create-agent ")).includes("create-agent id=canvas-step"));
  await click("#studio-join-step");
  check("joined-two-steps", (await waitLog("join-step ")).includes("join-step phase=prepared"));
  await click("#studio-compile-canvas");
  check("compiled", (await waitLog("compile-canvas ")).includes("compiled=true"));
  await click("#studio-step-cancel");
  const stepped = await waitLog("step-cancel ");
  check("advanced-once-then-cancelled", stepped.includes("cancel_requested=true") && !stepped.includes("step-cancel FAIL"), stepped.slice(0, 240));
  const image = await page("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(logDir, "budget-step-chrome.png"), Buffer.from(image.data, "base64"));
} catch (error) {
  console.error(String(error && error.stack || error));
  results.push(["budget-step-exception", false, String(error && error.message || error)]);
} finally {
  chrome?.kill();
  await sleep(200);
  if (bridge.exitCode === null) bridge.kill();
  try { rmSync(work, { recursive: true, force: true }); } catch { /* profile may still be open */ }
}
const failed = results.filter((row) => !row[1]);
console.log(failed.length === 0 ? "BUDGET_STEP_OK" : "BUDGET_STEP_FAILED");
process.exit(failed.length === 0 ? 0 : 1);
