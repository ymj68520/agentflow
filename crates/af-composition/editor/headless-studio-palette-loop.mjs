#!/usr/bin node
/*
 * Same-origin Studio: drag model, tool, context, and a loop, set items, nest palette-mod.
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
const token = "palette-loop-token";
const work = mkdtempSync(join(tmpdir(), "af-palette-loop-"));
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
  await replaceField("#studio-project", "palette-loop");
  await replaceField("#studio-harness-id", "palette-loop");
  await click("#studio-project-create");
  check("project-created", (await waitLog("project ")).includes("palette-loop"));
  await click("#clear");
  await sleep(150);
  await click('.asset-filter[data-asset-filter="module"]');
  await sleep(120);
  await click(".asset-reseal");
  let sealed = "";
  for (let i = 0; i < 30; i += 1) {
    sealed = await evalPage("((window.AfCanvas && window.AfCanvas.currentDocument && window.AfCanvas.currentDocument().modules) || []).map((m) => m.digest || '').join(',')");
    if (sealed && sealed.length >= 64) break;
    await sleep(200);
  }
  check("existing-module-sealed", sealed.length >= 64, sealed.slice(0, 16));

  const canvas = await box("#canvas", true);
  async function dragKind(kind, drop) {
    const chip = await box(`.chip[data-kind="${kind}"]`, true);
    const before = await evalPage("document.querySelectorAll('#nodes .node').length");
    await drag({ x: chip.cx, y: chip.cy }, drop);
    await sleep(120);
    const after = await evalPage("document.querySelectorAll('#nodes .node').length");
    assert.equal(after, before + 1, `drag ${kind} missed`);
  }
  await dragKind("loop", { x: canvas.x + 80, y: canvas.y + 80 });
  await dragKind("model", { x: canvas.x + 280, y: canvas.y + 70 });
  await dragKind("tool", { x: canvas.x + 480, y: canvas.y + 70 });
  await dragKind("context", { x: canvas.x + 280, y: canvas.y + 220 });
  await dragKind("module", { x: canvas.x + 480, y: canvas.y + 220 });
  const ids = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => ({ id: n.dataset.id, kind: n.querySelector('.node-kind').textContent }))");
  const loop = ids.find((row) => row.kind === "loop");
  const model = ids.find((row) => row.kind === "model");
  const tool = ids.find((row) => row.kind === "tool");
  const context = ids.find((row) => row.kind === "context");
  const moduleNode = ids.find((row) => row.kind === "module");
  check("dragged-palette", !!(loop && model && tool && context && moduleNode), JSON.stringify(ids));

  await click(`#nodes .node[data-id="${loop.id}"] .node-kind`);
  await sleep(150);
  await replaceField('textarea[data-k="items"]', "a,b");
  await click(`input[data-loop-body="${moduleNode.id}"]`);
  await sleep(150);
  const loopState = await evalPage(`(() => {
    const doc = window.AfCanvas.currentDocument();
    const node = doc.nodes.find((row) => row.kind === "loop");
    return { items: node && node.items, body: node && node.body, modules: (doc.modules || []).map((row) => row.id) };
  })()`);
  check("loop-condition-set", Array.isArray(loopState.items) && loopState.items.join(",") === "a,b" && loopState.body === moduleNode.id, JSON.stringify(loopState));
  check("nested-existing-module", loopState.modules.includes("palette-mod") && moduleNode.id.startsWith("module-"), moduleNode.id);

  await click("#studio-save-canvas");
  check("saved-canvas", (await waitLog("save-canvas ")).includes("save-canvas id=palette-loop") && !(await evalPage("document.getElementById('studio-log').textContent")).includes("save-canvas FAIL"));
  const harnessText = readFileSync(join(projects, "palette-loop", "harnesses", "palette-loop.harness.json"), "utf8");
  check(
    "saved-user-graph",
    harnessText.includes('"kind":"model"')
      && harnessText.includes('"kind":"tool"')
      && harnessText.includes('"kind":"context"')
      && harnessText.includes('"kind":"loop"')
      && harnessText.includes('"kind":"module"')
      && harnessText.includes("palette-mod")
      && !harnessText.includes("while")
      && !harnessText.includes("react_model"),
    harnessText.slice(0, 180),
  );
  const image = await page("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(logDir, "palette-loop-chrome.png"), Buffer.from(image.data, "base64"));
} catch (error) {
  console.error(String(error && error.stack || error));
  results.push(["palette-loop-exception", false, String(error && error.message || error)]);
} finally {
  chrome?.kill();
  await sleep(200);
  if (bridge.exitCode === null) bridge.kill();
  try { rmSync(work, { recursive: true, force: true }); } catch { /* profile may still be open */ }
}
const failed = results.filter((row) => !row[1]);
console.log(failed.length === 0 ? "PALETTE_LOOP_OK" : "PALETTE_LOOP_FAILED");
process.exit(failed.length === 0 ? 0 : 1);
