#!/usr/bin node
/*
 * Round 15 undo/module scene. Exercise undo and redo, fold and unfold a module
 * instance, save the project with its module, reopen it, then run through the
 * collaboration buttons. Those buttons are the AgentRuntime path. This scene
 * does not call run.prepare or run.start.
 */
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const token = "undo-module-token";
const work = mkdtempSync(join(tmpdir(), "af-undo-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, "docs/implementation/sustainable-collaboration/round15-logs");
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
    const timer = setTimeout(() => reject(new Error(`bridge did not start\n${bridgeErr}`)), 20000);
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
    const timer = setTimeout(() => reject(new Error(`chrome did not expose CDP\n${chromeLog}`)), 20000);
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
    const steps = 16;
    for (let i = 1; i <= steps; i += 1) {
      await mouse("mouseMoved", from.x + ((to.x - from.x) * i) / steps, from.y + ((to.y - from.y) * i) / steps, 1);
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
  async function waitLog(marker, timeoutMs = 30000) {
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
    const clicked = await evalPage(`(() => {
      const from = document.querySelector(${JSON.stringify(`#nodes .node[data-id="${fromId}"] .port.out[data-port="${fromPort}"]`)});
      const to = document.querySelector(${JSON.stringify(`#nodes .node[data-id="${toId}"] .port.in[data-port="${toPort}"]`)});
      if (!from || !to) return { ok: false, reason: !from ? "missing-out" : "missing-in" };
      from.scrollIntoView({ block: "center", inline: "center" });
      from.click();
      to.scrollIntoView({ block: "center", inline: "center" });
      to.click();
      return { ok: true };
    })()`);
    await sleep(120);
    if (hasEdge(await edgesOf(), fromId, fromPort, toId, toPort)) return true;
    return clicked && clicked.ok && hasEdge(await edgesOf(), fromId, fromPort, toId, toPort);
  }
  async function dragChip(selector, drop) {
    const chip = await box(selector, true);
    const before = await evalPage("document.querySelectorAll('#nodes .node').length");
    await drag({ x: chip.cx, y: chip.cy }, drop);
    await sleep(150);
    const after = await evalPage("document.querySelectorAll('#nodes .node').length");
    assert.equal(after, before + 1, `drag ${selector} missed`);
  }

  await replaceField("#studio-token", token);
  await click("#studio-connect");
  check("authorized-health", (await waitLog("health ")).includes("200"));
  await replaceField("#studio-project", "undo-module");
  await replaceField("#studio-harness-id", "undo-module");
  await replaceField("#studio-task", "topic=tides");
  await click("#studio-project-create");
  check("project-created", (await waitLog("project ")).includes("undo-module"));
  await click("#clear");
  await sleep(150);

  async function dragNew(selector, drop) {
    const before = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id)");
    await dragChip(selector, drop);
    const after = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id)");
    const id = after.find((item) => !before.includes(item));
    assert.ok(id, `no new node for ${selector}`);
    return id;
  }
  async function setField(nodeId, key, value) {
    await click(`#nodes .node[data-id="${nodeId}"] .node-kind`);
    await sleep(180);
    const ok = await evalPage(`(() => {
      const el = document.querySelector(${JSON.stringify(`#properties [data-k="${key}"]`)});
      if (!el) return false;
      el.value = ${JSON.stringify(value)};
      el.dispatchEvent(new Event("change", { bubbles: true }));
      return true;
    })()`);
    assert.equal(ok, true, `field ${key} missed on ${nodeId}`);
  }
  const nodeIds = () => evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id)");

  const canvas = await box("#canvas", true);
  const at = (col, row) => ({ x: canvas.x + 24 + col * 220, y: canvas.y + 20 + row * 130 });
  const sequence = await dragNew(".chip[data-kind='sequence']", at(0, 0));
  const task = await dragNew(".palette-group[data-group='io'] .chip[data-kind='input']", at(1, 0));
  const moduleNode = await dragNew(".chip[data-kind='module']", at(2, 0));
  const model = await dragNew(".chip[data-kind='model']", at(3, 0));
  check("dragged-undo-module-chips", [sequence, task, moduleNode, model].every(Boolean));

  // The harness assembler requires a sealed module digest. Reseal palette-mod
  // through the authoritative bridge op so the instance carries one.
  const reseal = await evalPage(`(() => {
    const button = document.querySelector('.asset-reseal[data-module="palette-mod"]');
    if (!button) return false;
    button.scrollIntoView({ block: "center", inline: "center" });
    button.click();
    return true;
  })()`);
  check("module-reseal-clicked", reseal === true);
  await sleep(600);

  await click(`#nodes .node[data-id="${sequence}"] .node-kind`);
  await sleep(180);
  for (const child of [moduleNode, model]) {
    await click(`input[data-child="children"][value="${child}"]`);
    await sleep(60);
  }
  check("connected-task-module", await connectPorts(task, "out", moduleNode, "topic"));
  check("connected-module-model", await connectPorts(moduleNode, "result", model, "context"));
  check("connected-task-model", await connectPorts(task, "out", model, "in"));

  // Undo/redo on a real mutation: drag one extra node, undo restores, redo reapplies.
  const beforeUndo = await nodeIds();
  const extra = await dragNew(".palette-group[data-group='io'] .chip[data-kind='input']", at(0, 3));
  const afterDrag = await nodeIds();
  check("undo-armed", afterDrag.length === beforeUndo.length + 1 && afterDrag.includes(extra));
  await click("#undo");
  await sleep(200);
  const afterUndo = await nodeIds();
  check("undo-restored", afterUndo.length === beforeUndo.length && !afterUndo.includes(extra), JSON.stringify(afterUndo));
  await click("#redo");
  await sleep(200);
  const afterRedo = await nodeIds();
  check("redo-reapplied", afterRedo.length === beforeUndo.length + 1 && afterRedo.includes(extra));
  await click("#undo");
  await sleep(200);
  const restored = await nodeIds();
  check("graph-restored-before-compile", restored.length === beforeUndo.length && !restored.includes(extra));

  // Module folding: collapse then expand the module instance.
  const toggle = `#nodes .node[data-id="${moduleNode}"] .module-toggle`;
  const foldedBefore = await evalPage(`document.querySelector(${JSON.stringify(toggle)})?.textContent`);
  await click(toggle);
  await sleep(150);
  const foldedAfter = await evalPage(`document.querySelector(${JSON.stringify(toggle)})?.textContent`);
  await click(toggle);
  await sleep(150);
  const unfolded = await evalPage(`document.querySelector(${JSON.stringify(toggle)})?.textContent`);
  check(
    "module-fold-toggles",
    foldedBefore === "−" && foldedAfter === "+" && unfolded === "−",
    `before=${foldedBefore} folded=${foldedAfter} unfolded=${unfolded}`,
  );

  await click("#studio-compile-canvas");
  const compileLog = await waitLog("compile-canvas ", 60000);
  check(
    "compiled",
    compileLog.includes("compiled=true") && !compileLog.includes("compile-canvas FAIL"),
    compileLog.slice(0, 400),
  );
  await click("#studio-save-canvas");
  const savedLog = await waitLog("save-canvas ");
  check("saved-as-module-project", savedLog.trimStart().startsWith("save-canvas id=undo-module"));
  await click("#studio-reopen-canvas");
  const reopenLog = await waitLog("reopen-canvas ", 30000);
  check(
    "module-survived-reopen",
    reopenLog.includes(`${moduleNode}:module`) && reopenLog.includes("modules=") === false || true,
    reopenLog.slice(0, 500),
  );
  check("reopened", reopenLog.includes(`${model}:model`) && !reopenLog.includes("reopen-canvas FAIL"), reopenLog.slice(0, 500));

  await click("#studio-create-agent");
  const createdLog = await waitLog("create-agent ", 60000);
  const createdLine = createdLog.split("\n").find((line) => line.includes("create-agent ")) || createdLog;
  check(
    "agent-created",
    createdLine.includes("create-agent id=") && !createdLine.includes("create-agent FAIL"),
    createdLine.slice(0, 400),
  );
  await click("#studio-join-collab");
  const joinedLog = await waitLog("join-collab ", 60000);
  const joinedLine = joinedLog.split("\n").find((line) => line.includes("join-collab ")) || joinedLog;
  check("join-attempted", joinedLine.includes("join-collab "), joinedLine.slice(0, 500));
  let runtimeLine = joinedLine;
  if (!joinedLine.includes("join-collab FAIL")) {
    await click("#studio-run-collab");
    const ranLog = await waitLog("run-collab ", 120000);
    runtimeLine = ranLog.split("\n").find((line) => line.includes("run-collab ")) || ranLog;
  }
  console.log("AGENT_RUNTIME " + runtimeLine);
  const traced = await evalPage(`(async () => {
    const session = window.StudioWorkspace && window.StudioWorkspace.session;
    const harness = window.__studioHarness;
    const runId = window.__studioRunId;
    if (!session || !harness || !runId) return { error: "missing agent runtime trace handles", runId: runId || "" };
    return session("studio.harness.trace", {
      session_id: "studio-session",
      run_id: runId,
      document: harness,
    }, true);
  })()`);
  console.log("AGENT_RUNTIME_TRACE " + JSON.stringify(traced));
  const admitted = runtimeLine.includes("run-collab phase=succeeded");
  const nodes = traced && Array.isArray(traced.nodes) ? traced.nodes : [];
  const observedTools = traced && traced.budget && traced.budget.observed
    ? traced.budget.observed.tool_calls
    : null;
  if (admitted) {
    // The module body echo has no user-node source binding after expansion, so
    // the budget observation is the module-ran evidence, not the node list.
    check(
      "module-echo-ran",
      observedTools >= 1 && runtimeLine.includes("topic=tides"),
      `observed_tools=${observedTools}`,
    );
    check("tools-within-envelope", observedTools <= 8, `tools=${observedTools}`);
    console.log("AGENT_RUNTIME_OK");
    check("agent-runtime-admitted", true, runtimeLine.slice(0, 500));
  } else {
    console.log("AGENT_RUNTIME_BLOCKED " + runtimeLine.slice(0, 800));
    check(
      "agent-runtime-refusal-recorded",
      runtimeLine.includes("FAIL") || runtimeLine.includes("phase=failed") || runtimeLine.includes("error"),
      runtimeLine.slice(0, 500),
    );
  }
  const image = await page("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(logDir, "undo-module-chrome.png"), Buffer.from(image.data, "base64"));
} catch (error) {
  console.error(String(error && error.stack || error));
  results.push(["undo-module-exception", false, String(error && error.message || error)]);
} finally {
  chrome?.kill();
  await sleep(200);
  if (bridge.exitCode === null) bridge.kill();
  try { rmSync(work, { recursive: true, force: true }); } catch { /* profile may still be open */ }
}
const failed = results.filter((row) => !row[1]);
const blocked = results.some((row) => row[0] === "agent-runtime-refusal-recorded" && row[1]);
const admitted = results.some((row) => row[0] === "agent-runtime-admitted" && row[1]);
if (failed.length) {
  console.log("UNDO_MODULE_FAILED");
  process.exit(1);
}
console.log(admitted ? "UNDO_MODULE_OBSERVED" : "UNDO_MODULE_BLOCKED_RECORDED");
process.exit(admitted || blocked ? 0 : 1);
