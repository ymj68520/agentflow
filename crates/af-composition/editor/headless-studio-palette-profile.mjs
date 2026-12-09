#!/usr/bin node
/*
 * Same-origin Studio: on a palette-dragged model/tool/context/loop/module
 * graph, bind an AdapterProfile and prove it enters compile and the real run.
 *
 * Chrome pointer and keyboard events only. This script does not POST a
 * harness and does not mutate the graph through Runtime.evaluate. A sequence
 * is dragged as the loop body because the existing validator rejects nodes
 * with no control parent. An input is dragged so the existing collaboration
 * run can admit its task under the input node id. No while.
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
const token = "palette-profile-token";
const work = mkdtempSync(join(tmpdir(), "af-palette-profile-"));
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
      type,
      x,
      y,
      button: "left",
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
      await mouse(
        "mouseMoved",
        from.x + ((to.x - from.x) * i) / steps,
        from.y + ((to.y - from.y) * i) / steps,
        1,
      );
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
    const value = await evalPage(`document.querySelector(${JSON.stringify(selector)}).value`);
    if (value !== text) {
      await click(selector);
      for (let i = 0; i < 32; i += 1) await key("Backspace", "Backspace", 8);
      await page("Input.insertText", { text });
      await key("Tab", "Tab", 9);
      await sleep(80);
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
    const fromSel = `#nodes .node[data-id="${fromId}"] .port.out[data-port="${fromPort}"]`;
    const toSel = `#nodes .node[data-id="${toId}"] .port.in[data-port="${toPort}"]`;
    // Click-to-connect is the page's own port path. Scrolling each port into
    // view before its click avoids a drag whose start coordinate goes stale.
    await click(fromSel);
    await sleep(80);
    await click(toSel);
    await sleep(160);
    if (hasEdge(await edgesOf(), fromId, fromPort, toId, toPort)) return true;
    const source = await box(fromSel, false);
    const target = await box(toSel, false);
    await drag({ x: source.cx, y: source.cy }, { x: target.cx, y: target.cy });
    await sleep(160);
    return hasEdge(await edgesOf(), fromId, fromPort, toId, toPort);
  }

  await replaceField("#studio-token", token);
  await click("#studio-connect");
  check("authorized-health", (await waitLog("health ")).includes("200"));
  await replaceField("#studio-project", "palette-profile");
  await replaceField("#studio-harness-id", "palette-profile");
  await click("#studio-project-create");
  check("project-created", (await waitLog("project ")).includes("palette-profile"));
  await click("#studio-profile-echo");
  check("profile-registered", (await waitLog("profile echo-route")).includes("pin="));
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
  await dragKind("loop", { x: canvas.x + 48, y: canvas.y + 36 });
  await dragKind("sequence", { x: canvas.x + 48, y: canvas.y + 168 });
  await dragKind("model", { x: canvas.x + 250, y: canvas.y + 36 });
  await dragKind("context", { x: canvas.x + 460, y: canvas.y + 36 });
  await dragKind("tool", { x: canvas.x + 250, y: canvas.y + 168 });
  await dragKind("module", { x: canvas.x + 460, y: canvas.y + 168 });
  await dragKind("input", { x: canvas.x + 48, y: canvas.y + 280 });
  const ids = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => ({ id: n.dataset.id, kind: n.querySelector('.node-kind').textContent }))");
  const loop = ids.find((row) => row.kind === "loop");
  const sequence = ids.find((row) => row.kind === "sequence");
  const model = ids.find((row) => row.kind === "model");
  const tool = ids.find((row) => row.kind === "tool");
  const context = ids.find((row) => row.kind === "context");
  const moduleNode = ids.find((row) => row.kind === "module");
  const input = ids.find((row) => row.kind === "input");
  check(
    "dragged-palette",
    !!(loop && sequence && model && tool && context && moduleNode && input),
    JSON.stringify(ids),
  );

  await click(`#nodes .node[data-id="${loop.id}"] .node-kind`);
  await sleep(150);
  await replaceField('textarea[data-k="items"]', "a,b");
  await click(`input[data-loop-body="${sequence.id}"]`);
  await sleep(150);
  const loopState = await evalPage(`(() => {
    const doc = window.AfCanvas.currentDocument();
    const node = doc.nodes.find((row) => row.kind === "loop");
    return { items: node && node.items, body: node && node.body, root: doc.root };
  })()`);
  check(
    "loop-body-sequence",
    loopState.items.join(",") === "a,b" && loopState.body === sequence.id && loopState.root === loop.id,
    JSON.stringify(loopState),
  );

  await click(`#nodes .node[data-id="${sequence.id}"] .ports small`);
  await sleep(150);
  for (const child of [model, context, tool, moduleNode]) {
    await click(`input[data-child="children"][value="${child.id}"]`);
    await sleep(120);
  }
  const children = await evalPage(`(() => {
    const doc = window.AfCanvas.currentDocument();
    const node = doc.nodes.find((row) => row.id === ${JSON.stringify(sequence.id)});
    return node && node.children;
  })()`);
  check(
    "sequence-children",
    Array.isArray(children)
      && children.join(",") === [model.id, context.id, tool.id, moduleNode.id].join(","),
    JSON.stringify(children),
  );

  await replaceField('input[data-budget="model_calls"]', "4");
  await replaceField('input[data-budget="tool_calls"]', "8");
  await replaceField('input[data-budget="invocations"]', "16");
  await replaceField('input[data-budget="loop_iterations"]', "4");
  const budgets = await evalPage(`(() => {
    const doc = window.AfCanvas.currentDocument();
    return doc.budgets || null;
  })()`);
  check(
    "budget-set",
    budgets
      && budgets.model_calls === 4
      && budgets.tool_calls === 8
      && budgets.invocations === 16
      && budgets.loop_iterations === 4,
    JSON.stringify(budgets),
  );

  await click(`#nodes .node[data-id="${moduleNode.id}"] .module-toggle`);
  await sleep(120);
  await click(`#nodes .node[data-id="${loop.id}"] .node-kind`);
  await sleep(120);
  const links = [
    [loop.id, "item", model.id, "in"],
    [model.id, "out", context.id, "in"],
    [context.id, "out", tool.id, "in"],
    [tool.id, "out", moduleNode.id, "topic"],
  ];
  const linked = [];
  for (const [from, fromPort, to, toPort] of links) {
    linked.push(await connectPorts(from, fromPort, to, toPort));
  }
  const edges = await edgesOf();
  check("typed-ports", linked.every(Boolean) && edges.length === 4, JSON.stringify(edges));
  const childrenAfterEdges = await evalPage(`(() => {
    const node = window.AfCanvas.currentDocument().nodes.find((row) => row.kind === "sequence");
    return node && node.children;
  })()`);
  console.log("CHILDREN_AFTER_EDGES", JSON.stringify(childrenAfterEdges));
  check(
    "children-after-edges",
    Array.isArray(childrenAfterEdges)
      && childrenAfterEdges.join(",") === [model.id, context.id, tool.id, moduleNode.id].join(","),
    JSON.stringify(childrenAfterEdges),
  );
  await click(`#nodes .node[data-id="${model.id}"] .node-kind`);
  await sleep(150);
  await replaceField('input[data-k="profile"]', "echo-route");
  const profileValue = await evalPage(`document.querySelector('input[data-k="profile"]') && document.querySelector('input[data-k="profile"]').value`);
  check("profile-set-on-model", profileValue === "echo-route", String(profileValue));

  await click("#studio-save-canvas");
  const savedLog = await waitLog("save-canvas ");
  check(
    "saved-canvas",
    savedLog.includes("save-canvas id=palette-profile") && !savedLog.includes("save-canvas FAIL"),
    savedLog.slice(0, 240),
  );
  const harnessPath = join(projects, "palette-profile", "harnesses", "palette-profile.harness.json");
  const harnessText = readFileSync(harnessPath, "utf8");
  writeFileSync(join(logDir, "palette-profile-harness.json"), harnessText);
  const sequenceNode = JSON.parse(harnessText).nodes.find((node) => node.kind === "sequence");
  console.log("SEQUENCE", JSON.stringify(sequenceNode));
  check(
    "saved-user-graph",
    harnessText.includes('"kind":"model"')
      && harnessText.includes('"kind":"tool"')
      && harnessText.includes('"kind":"context"')
      && harnessText.includes('"kind":"loop"')
      && harnessText.includes('"kind":"module"')
      && harnessText.includes('"kind":"sequence"')
      && harnessText.includes("palette-mod")
      && harnessText.includes('"from_port":"item"')
      && harnessText.includes('"to_port":"topic"')
      && /"model_calls": ?4/.test(harnessText)
      && harnessText.includes("echo-route")
      && !harnessText.includes("while")
      && !harnessText.includes("react_model"),
    harnessText.slice(0, 220),
  );

  if (!linked.every(Boolean)) {
    throw new Error(`typed ports incomplete ${JSON.stringify(edges)}`);
  }
  await click("#studio-create-agent");
  const agentLog = await waitLog("create-agent ", 45000);
  check(
    "created-agent",
    agentLog.includes("create-agent id=palette-profile")
      && agentLog.includes("profile=echo-route")
      && agentLog.includes("seal=")
      && !agentLog.includes("create-agent FAIL"),
    agentLog.slice(0, 280),
  );
  await click("#studio-join-collab");
  const joinLog = await waitLog("join-collab ", 30000);
  check(
    "joined-collab",
    joinLog.includes("join-collab phase=prepared") && !joinLog.includes("join-collab FAIL"),
    joinLog.slice(0, 220),
  );
  await click("#studio-compile-canvas");
  const compileLog = await waitLog("compile-canvas ", 45000);
  check(
    "compiled",
    compileLog.includes("compiled=true")
      && compileLog.includes("profiles=echo-route")
      && !compileLog.includes("compile-canvas FAIL"),
    compileLog.slice(0, 280),
  );
  await click("#studio-run-collab");
  const runLog = await waitLog("run-collab ", 90000);
  check(
    "ran",
    runLog.includes("phase=succeeded") && !runLog.includes("run-collab FAIL") && !runLog.includes("while"),
    runLog.slice(0, 700),
  );
  await click("#studio-observe-canvas");
  const observeLog = await waitLog("observe-canvas ", 45000);
  check(
    "observed-real-backend",
    observeLog.includes("observe-canvas ")
      && !observeLog.includes("observe-canvas FAIL")
      && observeLog.includes("terminal=succeeded")
      && observeLog.includes(`"user_node":"${model.id}"`)
      && observeLog.includes("action=tool&tool=search")
      && !observeLog.includes("thought:")
      && observeLog.includes(`"user_node":"${context.id}"`)
      && observeLog.includes("ctx:"),
    observeLog.slice(0, 800),
  );
  // Fabrication is tested against the invoked-node rows only. The trace's
  // carry provenance legitimately names the loop that produced an item
  // value; a carry row is not an invocation.
  const invokedNodes = (observeLog.match(/nodes=(\[\{.*\}\]) carries=/) || [])[1] || "";
  check(
    "uninvoked-nodes-not-fabricated",
    invokedNodes.length > 0
      && !invokedNodes.includes(`"user_node":"${sequence.id}"`)
      && !invokedNodes.includes(`"user_node":"${input.id}"`)
      && !invokedNodes.includes(`"user_node":"${loop.id}"`),
    invokedNodes.slice(0, 500),
  );
  await click("#studio-reopen-canvas");
  const reopenLog = await waitLog("reopen-canvas ", 30000);
  check(
    "reopened",
    reopenLog.includes("reopen-canvas ")
      && !reopenLog.includes("reopen-canvas FAIL")
      && reopenLog.includes(`${loop.id}:loop`)
      && reopenLog.includes(`${model.id}:model`)
      && reopenLog.includes(`${tool.id}:tool`)
      && reopenLog.includes(`${context.id}:context`)
      && reopenLog.includes(`${moduleNode.id}:module`)
      && reopenLog.includes("edges=4"),
    reopenLog.slice(0, 500),
  );
  const reread = readFileSync(harnessPath, "utf8");
  check(
    "reopen-file-still-the-dragged-graph",
    reread.includes('"from_port":"item"')
      && reread.includes('"to_port":"topic"')
      && reread.includes("palette-mod")
      && reread.includes("echo-route")
      && !reread.includes("while")
      && !reread.includes("react_model"),
    reread.slice(0, 180),
  );
  const image = await page("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(logDir, "palette-profile-chrome.png"), Buffer.from(image.data, "base64"));
} catch (error) {
  console.error(String(error && error.stack || error));
  results.push(["palette-profile-exception", false, String(error && error.message || error)]);
} finally {
  chrome?.kill();
  await sleep(200);
  if (bridge.exitCode === null) bridge.kill();
  try { rmSync(work, { recursive: true, force: true }); } catch { /* profile may still be open */ }
}
const failed = results.filter((row) => !row[1]);
console.log(failed.length === 0 ? "PALETTE_PROFILE_OK" : "PALETTE_PROFILE_FAILED");
process.exit(failed.length === 0 ? 0 : 1);
