#!/usr/bin node
/*
 * Round 14 unroll scene. The compile-time template is not a native while.
 * Does not re-run earlier Chrome scenes.
 */
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const token = "unroll-scene-token";
const work = mkdtempSync(join(tmpdir(), "af-unroll-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
mkdirSync(join(root, "docs/implementation/sustainable-collaboration/round14-logs"), { recursive: true });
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
  assert.ok(pageTarget, "missing page target");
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
  async function mouse(type, x, y, buttons = 0) {
    await page("Input.dispatchMouseEvent", {
      type, x, y, button: "left",
      buttons: type === "mousePressed" ? 1 : buttons,
      clickCount: 1,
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
      await mouse("mouseMoved", from.x + ((to.x - from.x) * i) / 12, from.y + ((to.y - from.y) * i) / 12, 1);
    }
    await mouse("mouseReleased", to.x, to.y, 0);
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
    throw new Error(`timeout waiting for ${marker}\n${text.slice(0, 400)}`);
  }
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  const health = await waitLog("health ");
  check("authorized-health", health.includes("200"), health.slice(0, 160));
  await click("#clear");
  await sleep(150);

  const canvas = await box("#canvas", true);
  async function dragKind(kind, drop) {
    const chip = await box(`.chip[data-kind="${kind}"]`, true);
    const before = await evalPage("document.querySelectorAll('#nodes .node').length");
    await drag({ x: chip.cx, y: chip.cy }, drop);
    await sleep(150);
    const after = await evalPage("document.querySelectorAll('#nodes .node').length");
    assert.equal(after, before + 1, `drag ${kind} missed`);
  }
  const chips = await evalPage(`[...document.querySelectorAll(".chip")].map((el) => el.dataset.kind)`);
  check("while-chip", chips.includes("bounded_while"), JSON.stringify(chips));
  check("unroll-template", await evalPage(`!!document.querySelector('button.asset-harness[data-template="react"]')`));
  await dragKind("bounded_while", { x: canvas.x + 80, y: canvas.y + 80 });
  const whileId = await evalPage(`[...document.querySelectorAll("#nodes .node")].find((n) => n.querySelector(".node-kind").textContent === "bounded_while").dataset.id`);
  await click(`#nodes .node[data-id="${whileId}"] .node-kind`);
  await sleep(150);
  const whileText = await evalPage(`document.getElementById("properties").textContent`);
  console.log("WHILE_INSPECTOR", whileText.slice(0, 240));
  check(
    "while-is-not-unroll",
    whileText.includes("IterateBody::While") && whileText.includes("不是编译期展开"),
    whileText.slice(0, 180),
  );
  await evalPage(`(() => {
    document.getElementById("bridge-url").value = location.origin;
    document.getElementById("bridge-token").value = ${JSON.stringify(token)};
  })()`);
  await click("#bridge-connect");
  let connected = "";
  for (let i = 0; i < 30; i += 1) {
    connected = await evalPage(`document.getElementById("bridge-status").textContent`);
    if (connected.includes("connected")) break;
    await sleep(200);
  }
  check("runtime-connected", connected.includes("connected"), connected);
  const clicked = await evalPage(`(() => {
    const button = document.querySelector('button.asset-harness[data-template="react"]');
    if (!button) return false;
    button.scrollIntoView({ block: "center", inline: "center" });
    button.click();
    return true;
  })()`);
  check("unroll-clicked", clicked === true);
  let unrolled = null;
  for (let i = 0; i < 40; i += 1) {
    unrolled = await evalPage(`(() => {
      const doc = window.AfCanvas.currentDocument();
      const kinds = doc.nodes.map((node) => node.kind);
      const ids = doc.nodes.map((node) => node.id);
      return { kinds, ids, name: doc.name || "" };
    })()`);
    if (unrolled.ids.includes("model1") && unrolled.ids.includes("model2")) break;
    await sleep(200);
  }
  const diagnostics = await evalPage(`document.getElementById("diagnostics") ? document.getElementById("diagnostics").textContent : ""`);
  console.log("UNROLL_DIAG", diagnostics.slice(0, 300));
  console.log("UNROLL_DOCUMENT", JSON.stringify(unrolled));
  check(
    "unroll-is-not-while",
    unrolled
      && unrolled.ids.includes("model1")
      && unrolled.ids.includes("model2")
      && !unrolled.kinds.includes("bounded_while")
      && !unrolled.ids.some((id) => id.includes("while")),
    JSON.stringify(unrolled),
  );
} catch (error) {
  console.error(String(error && error.stack || error));
  results.push(["unroll-exception", false, String(error && error.message || error)]);
} finally {
  chrome?.kill();
  await sleep(200);
  if (bridge.exitCode === null) bridge.kill();
  try { rmSync(work, { recursive: true, force: true }); } catch { /* profile may still be open */ }
}
const failed = results.filter((row) => !row[1]);
console.log(failed.length === 0 ? "UNROLL_OK" : "UNROLL_FAILED");
process.exit(failed.length === 0 ? 0 : 1);
