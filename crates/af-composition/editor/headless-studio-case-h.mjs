#!/usr/bin node
/*
 * Case H: same-origin Studio, real Chrome pointer path.
 *
 * This script starts af-bridge --studio and drives /usr/bin/google-chrome
 * with Input.dispatchMouseEvent / Input.dispatchKeyEvent only. It does not
 * POST a harness, does not call session ops itself, and does not mutate the
 * graph through Runtime.evaluate. Reads are limited to geometry, the studio
 * log, and the project files the page saved.
 */
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const token = "case-h-studio-token";
const work = mkdtempSync(join(tmpdir(), "af-case-h-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, "docs/implementation/sustainable-collaboration/round13-logs");
mkdirSync(logDir, { recursive: true });

const results = [];
const check = (name, cond, detail = "") => {
  const text = `${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`;
  results.push([name, !!cond, detail]);
  console.log(text);
};

const bridge = spawn(
  bridgeBin,
  ["--studio", "--port", "0", "--token", token, "--projects", projects],
  { stdio: ["ignore", "pipe", "pipe"] },
);
let chrome = null;
let bridgeErr = "";
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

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
    bridge.stderr.on("data", (chunk) => {
      bridgeErr += chunk.toString();
    });
    bridge.on("exit", (code) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(new Error(`bridge exited ${code}\n${bridgeErr}`));
    });
  });
  check("studio-url-has-no-token", !ready.studio.includes(token), ready.studio);

  chrome = spawn(
    chromeBin,
    [
      "--headless=new",
      "--disable-gpu",
      "--window-size=1600,1200",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "about:blank",
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  let chromeLog = "";
  const cdpPort = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`chrome did not expose CDP\n${chromeLog}`)), 15000);
    const onData = (chunk) => {
      chromeLog += chunk.toString();
      const match = chromeLog.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (match) {
        clearTimeout(timer);
        resolve(match[1]);
      }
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
      const { resolve, reject } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) reject(new Error(msg.error.message));
      else resolve(msg.result);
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
      const { resolve, reject } = pagePending.get(msg.id);
      pagePending.delete(msg.id);
      if (msg.error) reject(new Error(msg.error.message));
      else resolve(msg.result);
    }
  });
  const page = (method, params = {}) => {
    const id = nextId++;
    const done = new Promise((resolve, reject) => pagePending.set(id, { resolve, reject }));
    pageWs.send(JSON.stringify({ id, method, params }));
    return done;
  };
  const evalPage = async (expression) => {
    const result = await page("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (result.exceptionDetails) {
      throw new Error(result.exceptionDetails.text || result.exceptionDetails.exception?.description || "page exception");
    }
    return result.result.value;
  };
  await page("Page.enable");
  await page("Runtime.enable");
  await page("Page.navigate", { url: ready.studio });
  for (let i = 0; i < 50; i += 1) {
    if ((await evalPage("document.readyState")) === "complete") break;
    await sleep(100);
  }
  const origin = await evalPage("location.origin");
  check("page-loaded", (await evalPage("!!document.getElementById('studio-save-canvas')")) === true);
  check("same-origin", origin === ready.origin, `${origin} vs ${ready.origin}`);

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
      type,
      x,
      y,
      button: "left",
      buttons: type === "mousePressed" ? 1 : 0,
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
    const steps = 12;
    for (let i = 1; i <= steps; i += 1) {
      const x = from.x + ((to.x - from.x) * i) / steps;
      const y = from.y + ((to.y - from.y) * i) / steps;
      await mouse("mouseMoved", x, y);
    }
    await mouse("mouseReleased", to.x, to.y);
  }
  async function key(keyName, code, vk, modifiers = 0) {
    await page("Input.dispatchKeyEvent", {
      type: "rawKeyDown",
      key: keyName,
      code,
      windowsVirtualKeyCode: vk,
      modifiers,
    });
    await page("Input.dispatchKeyEvent", {
      type: "keyUp",
      key: keyName,
      code,
      windowsVirtualKeyCode: vk,
      modifiers,
    });
  }
  async function replaceField(selector, text) {
    await click(selector);
    await key("a", "KeyA", 65, 2);
    await page("Input.insertText", { text });
    await key("Tab", "Tab", 9);
    await sleep(80);
    const value = await evalPage(`document.querySelector(${JSON.stringify(selector)}).value`);
    if (value !== text) {
      await click(selector);
      for (let i = 0; i < 32; i += 1) await key("Backspace", "Backspace", 8);
      await page("Input.insertText", { text });
      await key("Tab", "Tab", 9);
    }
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
  async function shot(name) {
    const image = await page("Page.captureScreenshot", { format: "png" });
    const path = join(logDir, name);
    const { writeFileSync } = await import("node:fs");
    writeFileSync(path, Buffer.from(image.data, "base64"));
  }

  await replaceField("#studio-token", token);
  await click("#studio-connect");
  const health = await waitLog("health ");
  check("authorized-health", health.includes("200"), health.slice(0, 160));

  await replaceField("#studio-project", "canvas-h");
  await replaceField("#studio-harness-id", "canvas-h");
  await click("#studio-project-create");
  const created = await waitLog("project ");
  check("project-created", created.includes("project ") && !created.includes("FAIL"), created.slice(0, 180));

  await click("#clear");
  await sleep(200);
  const empty = await evalPage("document.querySelectorAll('#nodes .node').length");
  check("empty-harness", empty === 0, String(empty));

  const canvas = await box("#canvas", true);
  async function dragKind(kind, drop) {
    const chip = await box(`.chip[data-kind="${kind}"]`, true);
    const before = await evalPage("document.querySelectorAll('#nodes .node').length");
    await drag({ x: chip.cx, y: chip.cy }, drop);
    await sleep(150);
    const after = await evalPage("document.querySelectorAll('#nodes .node').length");
    assert.equal(after, before + 1, `drag ${kind} did not create a node`);
  }
  await dragKind("sequence", { x: canvas.x + 80, y: canvas.y + 80 });
  await dragKind("input", { x: canvas.x + 280, y: canvas.y + 70 });
  await dragKind("agent", { x: canvas.x + 500, y: canvas.y + 150 });
  const ids = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => ({ id: n.dataset.id, kind: n.querySelector('.node-kind').textContent }))");
  const sequence = ids.find((row) => row.kind === "sequence");
  const input = ids.find((row) => row.kind === "input");
  const agent = ids.find((row) => row.kind === "agent");
  check("dragged-three", !!(sequence && input && agent), JSON.stringify(ids));

  const outPort = await box(`#nodes .node[data-id="${input.id}"] .port.out .dot`);
  const inPort = await box(`#nodes .node[data-id="${agent.id}"] .port.in .dot`);
  await drag({ x: outPort.cx, y: outPort.cy }, { x: inPort.cx, y: inPort.cy });
  await sleep(200);
  const edges = await evalPage(`[...document.querySelectorAll('#edges .edge-hit')].map((el) => el.getAttribute('data-edge'))`);
  check(
    "connected-input-to-agent",
    edges.some((edge) => edge && edge.includes(`"from":"${input.id}"`) && edge.includes(`"to":"${agent.id}"`) && edge.includes('"from_port":"out"') && edge.includes('"to_port":"in"')),
    JSON.stringify(edges),
  );

  await click(`#nodes .node[data-id="${sequence.id}"] .ports small`);
  await sleep(150);
  await click(`input[data-child="children"][value="${agent.id}"]`);
  await sleep(150);
  const childChecked = await evalPage(`!!document.querySelector('input[data-child="children"][value="${agent.id}"]:checked')`);
  check("sequence-child", childChecked === true, String(childChecked));

  await click(`#nodes .node[data-id="${input.id}"] .node-kind`);
  await sleep(150);
  await replaceField('input[data-k="name"]', "task");
  await click("#canvas-counts");
  await sleep(150);
  const inputName = await evalPage(`document.querySelector('input[data-k="name"]') && document.querySelector('input[data-k="name"]').value`);
  check("input-renamed", inputName === "task", String(inputName));

  await click(`#nodes .node[data-id="${agent.id}"] .node-kind`);
  await sleep(150);
  await replaceField('input[data-adapter="prefix"]', "canvas");
  await click("#canvas-counts");
  await sleep(150);
  const prefix = await evalPage(`document.querySelector('input[data-adapter="prefix"]') && document.querySelector('input[data-adapter="prefix"]').value`);
  check("adapter-prefix", prefix === "canvas", String(prefix));
  check("not-a-template", ids.length === 3 && !ids.some((row) => row.id.includes("decide")), JSON.stringify(ids));

  await click("#studio-save-canvas");
  const savedLog = await waitLog("save-canvas ");
  check("saved-canvas", savedLog.includes("save-canvas id=canvas-h") && !savedLog.includes("save-canvas FAIL"), savedLog.slice(0, 240));
  const harnessPath = join(projects, "canvas-h", "harnesses", "canvas-h.harness.json");
  let harnessText = "";
  try {
    harnessText = readFileSync(harnessPath, "utf8");
  } catch (error) {
    harnessText = "";
    check("saved-file-readable", false, String(error && error.message));
  }
  if (!harnessText) {
    throw new Error("saved harness file missing");
  }
  check(
    "saved-file-is-the-dragged-graph",
    harnessText.includes(input.id) && harnessText.includes(agent.id) && !harnessText.includes("react_model"),
    harnessText.slice(0, 180),
  );

  await click("#studio-create-agent");
  const agentLog = await waitLog("create-agent ");
  check("created-agent", agentLog.includes("create-agent id=canvas-h") && !agentLog.includes("create-agent FAIL"), agentLog.slice(0, 280));

  await click("#studio-join-collab");
  const joinLog = await waitLog("join-collab ");
  check("joined-collab", joinLog.includes("join-collab phase=prepared") && !joinLog.includes("join-collab FAIL"), joinLog.slice(0, 220));

  await click("#studio-compile-canvas");
  const compileLog = await waitLog("compile-canvas ");
  check("compiled", compileLog.includes("compiled=true") && !compileLog.includes("compile-canvas FAIL"), compileLog.slice(0, 220));

  await click("#studio-run-collab");
  const runLog = await waitLog("run-collab ");
  check("ran", runLog.includes("phase=succeeded") && !runLog.includes("run-collab FAIL"), runLog.slice(0, 500));

  await click("#studio-observe-canvas");
  const observeLog = await waitLog("observe-canvas ");
  check(
    "observed-real-invocation",
    // The agent node binds the registered react-model implementation, so the
    // real invocation's output is the adapter's tool action envelope; the
    // component-level prefix applies to the simulator path only.
    observeLog.includes("action=tool&tool=search&args=tides")
      && observeLog.includes(agent.id)
      && !observeLog.includes("observe-canvas FAIL"),
    observeLog.slice(0, 500),
  );
  check(
    "uninvoked-nodes-not-fabricated",
    !observeLog.includes(`"user_node":"${sequence.id}"`) && !observeLog.includes(`"user_node":"${input.id}"`),
    observeLog.slice(0, 500),
  );

  await click("#studio-reopen-canvas");
  const reopenLog = await waitLog("reopen-canvas ");
  check(
    "reopened",
    reopenLog.includes(sequence.id) && reopenLog.includes(agent.id) && !reopenLog.includes("reopen-canvas FAIL"),
    reopenLog.slice(0, 400),
  );
  const reread = readFileSync(harnessPath, "utf8");
  check("reopen-file-still-the-dragged-graph", reread.includes('"prefix":"canvas"') || reread.includes('"prefix": "canvas"'), reread.slice(0, 240));
  await shot("case-h-chrome.png");
} catch (error) {
  console.error(String(error && error.stack || error));
  results.push(["case-h-exception", false, String(error && error.message || error)]);
} finally {
  chrome?.kill();
  await sleep(300);
  if (bridge.exitCode === null) bridge.kill();
  try {
    rmSync(work, { recursive: true, force: true });
  } catch {
    // Chrome may still be releasing the profile directory.
  }
}

const failed = results.filter((row) => !row[1]);
console.log(failed.length === 0 ? "CASE_H_OK" : "CASE_H_FAILED");
process.exit(failed.length === 0 ? 0 : 1);
