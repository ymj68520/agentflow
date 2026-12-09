#!/usr/bin node
/*
 * Round 14 nested-loop Studio scene.
 * Drag a nested FOREACH, bind the item port, set a budget, save, compile,
 * run, observe and reopen. Chrome pointer events only. No child re-check.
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
const token = "nested-loop-token";
const work = mkdtempSync(join(tmpdir(), "af-nested-loop-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, "docs/implementation/sustainable-collaboration/round14-logs");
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
    throw new Error(`timeout waiting for ${marker}\n${text.slice(0, 900)}`);
  }
  async function edgesOf() {
    return evalPage(`[...document.querySelectorAll('#edges .edge-hit')].map((el) => el.getAttribute('data-edge'))`);
  }
  function hasEdge(edges, from, fromPort, to, toPort) {
    return edges.some((edge) => edge
      && edge.includes(`"from":"${from}"`)
      && edge.includes(`"from_port":"${fromPort}"`)
      && edge.includes(`"to":"${to}"`)
      && edge.includes(`"to_port":"${toPort}"`));
  }
  async function connectPorts(fromId, fromPort, toId, toPort) {
    await click(`#nodes .node[data-id="${fromId}"] .port.out[data-port="${fromPort}"]`);
    await sleep(80);
    await click(`#nodes .node[data-id="${toId}"] .port.in[data-port="${toPort}"]`);
    await sleep(160);
    return hasEdge(await edgesOf(), fromId, fromPort, toId, toPort);
  }

  await replaceField("#studio-token", token);
  await click("#studio-connect");
  check("authorized-health", (await waitLog("health ")).includes("200"));
  await replaceField("#studio-project", "nested-loop");
  await replaceField("#studio-harness-id", "nested-loop");
  await click("#studio-project-create");
  check("project-created", (await waitLog("project ")).includes("nested-loop"));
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
  await dragKind("loop", { x: canvas.x + 40, y: canvas.y + 40 });
  await dragKind("loop", { x: canvas.x + 40, y: canvas.y + 200 });
  await dragKind("tool", { x: canvas.x + 320, y: canvas.y + 40 });
  await dragKind("input", { x: canvas.x + 320, y: canvas.y + 200 });
  const ids = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => ({ id: n.dataset.id, kind: n.querySelector('.node-kind').textContent }))");
  const loops = ids.filter((row) => row.kind === "loop");
  const outer = loops[0];
  const inner = loops[1];
  const tool = ids.find((row) => row.kind === "tool");
  const input = ids.find((row) => row.kind === "input");
  check("dragged-nested", !!(outer && inner && tool && input), JSON.stringify(ids));

  await click(`#nodes .node[data-id="${inner.id}"] .node-kind`);
  await sleep(150);
  await replaceField('textarea[data-k="items"]', "1");
  await click(`input[data-loop-body="${tool.id}"]`);
  await sleep(120);
  await click(`#nodes .node[data-id="${outer.id}"] .node-kind`);
  await sleep(150);
  await replaceField('textarea[data-k="items"]', "a,b");
  await click(`input[data-loop-body="${inner.id}"]`);
  await sleep(120);
  const bodies = await evalPage(`(() => {
    const nodes = window.AfCanvas.currentDocument().nodes;
    const row = (id) => nodes.find((node) => node.id === id);
    return { outer: row(${JSON.stringify(outer.id)}).body, inner: row(${JSON.stringify(inner.id)}).body };
  })()`);
  check("nested-bodies", bodies.outer === inner.id && bodies.inner === tool.id, JSON.stringify(bodies));

  const linked = await connectPorts(inner.id, "item", tool.id, "in");
  const bodiesAfterEdge = await evalPage(`(() => {
    const nodes = window.AfCanvas.currentDocument().nodes;
    const row = (id) => nodes.find((node) => node.id === id);
    return { outer: row(${JSON.stringify(outer.id)}).body, inner: row(${JSON.stringify(inner.id)}).body };
  })()`);
  console.log("BODIES_AFTER_EDGE", JSON.stringify(bodiesAfterEdge));
  check("item-bound", linked, JSON.stringify(await edgesOf()));
  check("bodies-survive-edge", bodiesAfterEdge.outer === inner.id && bodiesAfterEdge.inner === tool.id, JSON.stringify(bodiesAfterEdge));

  await key("Escape", "Escape", 27);
  await sleep(120);
  await replaceField('input[data-budget="tool_calls"]', "4");
  await replaceField('input[data-budget="invocations"]', "8");
  const budgets = await evalPage("window.AfCanvas.currentDocument().budgets || null");
  check("budget-set", budgets && budgets.tool_calls === 4 && budgets.invocations === 8, JSON.stringify(budgets));

  await click("#studio-save-canvas");
  const savedLog = await waitLog("save-canvas ");
  check("saved", savedLog.includes("save-canvas id=nested-loop") && !savedLog.includes("save-canvas FAIL"), savedLog.slice(0, 200));
  const harnessPath = join(projects, "nested-loop", "harnesses", "nested-loop.harness.json");
  const saved = JSON.parse(readFileSync(harnessPath, "utf8"));
  const savedOuter = saved.nodes.find((node) => node.id === outer.id);
  const savedInner = saved.nodes.find((node) => node.id === inner.id);
  check(
    "saved-nest",
    savedOuter && savedOuter.body === inner.id && savedInner && savedInner.body === tool.id,
    JSON.stringify({ savedOuter, savedInner }),
  );
  writeFileSync(join(logDir, "nested-loop-harness.json"), JSON.stringify(saved, null, 2));

  await click("#studio-create-agent");
  const agentLog = await waitLog("create-agent ", 45000);
  check("created-agent", agentLog.includes("create-agent id=nested-loop") && !agentLog.includes("create-agent FAIL"), agentLog.slice(0, 240));
  await click("#studio-join-collab");
  const joinLog = await waitLog("join-collab ", 30000);
  check("joined", joinLog.includes("join-collab phase=prepared") && !joinLog.includes("join-collab FAIL"), joinLog.slice(0, 200));
  await click("#studio-compile-canvas");
  const compileLog = await waitLog("compile-canvas ", 45000);
  check("compiled", compileLog.includes("compiled=true") && !compileLog.includes("compile-canvas FAIL"), compileLog.slice(0, 240));
  await click("#studio-run-collab");
  const runLog = await waitLog("run-collab ", 90000);
  check("ran", runLog.includes("phase=succeeded") && !runLog.includes("run-collab FAIL"), runLog.slice(0, 400));
  await click("#studio-observe-canvas");
  const observeLog = await waitLog("observe-canvas ", 45000);
  const observeStart = observeLog.indexOf("observe-canvas ");
  const observeLine = observeStart < 0 ? observeLog : observeLog.slice(observeStart);
  const budgetAt = observeLine.indexOf(" budget=");
  console.log("OBSERVE_LEVELS", [...observeLine.matchAll(/"level":\d+/g)].map((match) => match[0]).join(","));
  console.log("OBSERVE_BUDGET", budgetAt < 0 ? "missing" : observeLine.slice(budgetAt, budgetAt + 700));
  check(
    "observed",
    observeLine.includes("terminal=succeeded")
      && observeLine.includes(`"user_node":"${tool.id}"`)
      && observeLine.includes('"port":"item"')
      && observeLine.includes('"value":"1"')
      && observeLine.includes('"level":2')
      && observeLine.includes('"guards":')
      && observeLine.includes('"source_snapshot":')
      && observeLine.includes('"tool_calls":4')
      && observeLine.includes('"invocations":8')
      && !observeLine.includes("observe-canvas FAIL"),
    observeLine.slice(0, 1600),
  );
  await click("#studio-reopen-canvas");
  const reopenLog = await waitLog("reopen-canvas ");
  const reread = JSON.parse(readFileSync(harnessPath, "utf8"));
  const rereadOuter = reread.nodes.find((node) => node.id === outer.id);
  check(
    "reopened",
    reopenLog.includes(`${outer.id}:loop`)
      && reopenLog.includes(`${inner.id}:loop`)
      && !reopenLog.includes("reopen-canvas FAIL")
      && rereadOuter && rereadOuter.body === inner.id,
    reopenLog.slice(0, 240),
  );
} catch (error) {
  console.error(String(error && error.stack || error));
  results.push(["nested-loop-exception", false, String(error && error.message || error)]);
} finally {
  chrome?.kill();
  await sleep(200);
  if (bridge.exitCode === null) bridge.kill();
  try { rmSync(work, { recursive: true, force: true }); } catch { /* profile may still be open */ }
}
const failed = results.filter((row) => !row[1]);
console.log(failed.length === 0 ? "NESTED_LOOP_OK" : "NESTED_LOOP_FAILED");
process.exit(failed.length === 0 ? 0 : 1);
