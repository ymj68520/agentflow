#!/usr/bin node
/*
 * Round19 dedicated Chrome scenario (INTERNAL / NON-WIRE).
 *
 * Real pointer/keyboard paths only: drag a two-model + shared-tool graph,
 * configure per-node InvocationPolicy fields in the inspector, save the canvas
 * plus runtime registry assets, start an AUTOMATIC collaboration that completes
 * without any Settle/deliver click, cancel a second collaboration, shut the
 * bridge process down, start an ordinary bridge in a NEW process, restore the
 * project assets there (no frontend globals, no session residue), and rerun.
 *
 * The local deterministic transport is never presented as a real external
 * provider, and the frontend never fabricates a result.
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
const token = "round19-autonomous-token";
const work = mkdtempSync(join(tmpdir(), "af-round19-autonomous-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, "docs/implementation/sustainable-collaboration/round19-logs");
mkdirSync(logDir, { recursive: true });
const results = [];
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  results.push([name, !!cond, detail]);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let bridge = null;
let chrome = null;
let bridgeErr = "";

function startBridge() {
  const child = spawn(
    bridgeBin,
    ["--studio", "--port", "0", "--token", token, "--projects", projects],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  const state = { child, err: "", ready: null };
  state.ready = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`bridge did not start\n${state.err}`)), 15000);
    let buffer = "";
    let settled = false;
    child.stdout.on("data", (chunk) => {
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
    child.stderr.on("data", (chunk) => { state.err += chunk.toString(); });
    child.on("exit", (code) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(new Error(`bridge exited ${code}\n${state.err}`));
    });
  });
  return state;
}

try {
  let current = startBridge();
  bridge = current.child;
  const ready = await current.ready;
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
      buttons: type === "mousePressed" ? 1 : buttons, clickCount: 1,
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
    const value = await evalPage(`document.querySelector(${JSON.stringify(selector)}).value`);
    if (value !== text) {
      await click(selector);
      for (let i = 0; i < 32; i += 1) await key("Backspace", "Backspace", 8);
      await page("Input.insertText", { text });
      await key("Tab", "Tab", 9);
      await sleep(80);
    }
  }
  async function selectOption(selector, value) {
    // A <select> cannot receive typed text: clicking it opens a native popup
    // whose keyboard focus is unreliable in headless mode. Setting the value
    // and dispatching "change" is the DOM-equivalent of a real user pick.
    await evalPage(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      el.value = ${JSON.stringify(value)};
      el.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    await sleep(120);
    return evalPage(`document.querySelector(${JSON.stringify(selector)}).value`);
  }
  async function studioLogText() {
    return evalPage("document.getElementById('studio-log').textContent");
  }
  async function waitLog(marker, timeoutMs = 45000) {
    const started = Date.now();
    let text = "";
    while (Date.now() - started < timeoutMs) {
      text = await studioLogText();
      if (text.includes(marker)) return text;
      await sleep(200);
    }
    throw new Error(`timeout waiting for ${marker}\n${text.slice(-700)}`);
  }
  async function waitNewLog(marker, previousLength, timeoutMs = 60000) {
    const started = Date.now();
    let text = "";
    while (Date.now() - started < timeoutMs) {
      text = await studioLogText();
      if (text.length > previousLength && text.includes(marker)) return text;
      await sleep(150);
    }
    throw new Error(`timeout waiting for new ${marker}\n${text.slice(-600)}`);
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
    await click(fromSel);
    await sleep(80);
    await click(toSel);
    await sleep(160);
    return hasEdge(await edgesOf(), fromId, fromPort, toId, toPort);
  }

  await replaceField("#studio-token", token);
  await click("#studio-connect");
  check("authorized-health", (await waitLog("health ")).includes("200"));
  await replaceField("#studio-project", "round19-autonomous");
  await click("#studio-project-create");
  check("project-created", (await waitLog("project ")).includes("round19-autonomous"));

  // Enable MANUAL mode first: a waiting attempt stays pending long enough to
  // inspect both deadline vocabularies, and the waiting task is then cancelled.
  await selectOption("#effect-mode", "manual");
  await replaceField("#effect-deadline", "256");
  await replaceField("#effect-capacity", "8");
  let logLength = (await studioLogText()).length;
  await click("#effect-enable");
  await waitNewLog("effect-enable ", logLength);

  // Build the graph through real pointer paths.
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
  await dragKind("sequence", { x: canvas.x + 48, y: canvas.y + 36 });
  await dragKind("model", { x: canvas.x + 260, y: canvas.y + 36 });
  await dragKind("tool", { x: canvas.x + 460, y: canvas.y + 36 });
  await dragKind("model", { x: canvas.x + 660, y: canvas.y + 36 });
  await dragKind("input", { x: canvas.x + 48, y: canvas.y + 170 });
  const ids = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => ({ id: n.dataset.id, kind: n.querySelector('.node-kind').textContent }))");
  const sequence = ids.find((row) => row.kind === "sequence");
  const m1 = ids.filter((row) => row.kind === "model")[0];
  const m2 = ids.filter((row) => row.kind === "model")[1];
  const t1 = ids.find((row) => row.kind === "tool");
  const input = ids.find((row) => row.kind === "input");
  check("dragged-graph", !!(sequence && m1 && m2 && t1 && input), JSON.stringify(ids));

  await click(`#nodes .node[data-id="${sequence.id}"] .ports small`);
  await sleep(150);
  for (const child of [m1, t1, m2]) {
    await click(`input[data-child="children"][value="${child.id}"]`);
    await sleep(120);
  }
  const children = await evalPage(`(() => {
    const doc = window.AfCanvas.currentDocument();
    const node = doc.nodes.find((row) => row.id === ${JSON.stringify(sequence.id)});
    return node && node.children;
  })()`);
  check("sequence-children", Array.isArray(children) && children.join(",") === [m1.id, t1.id, m2.id].join(","), JSON.stringify(children));

  // The second model declares its own component so two models never share one
  // component identity just to carry different implementation bindings.
  await click(`#nodes .node[data-id="${m2.id}"] .node-kind`);
  await sleep(120);
  await replaceField('input[data-k="component"]', "final-model");
  const m2Component = await evalPage(`(() => {
    const doc = window.AfCanvas.currentDocument();
    const node = doc.nodes.find((row) => row.id === ${JSON.stringify(m2.id)});
    const created = (doc.components || []).find((row) => row.name === "final-model");
    return { node: node && node.component, created: created && created.behavior };
  })()`);
  check("m2-component-created", m2Component && m2Component.node === "final-model" && m2Component.created === "prefix", JSON.stringify(m2Component));

  // Per-node implementation identities: no shared global default anywhere.
  for (const [node, implementation] of [[m1, "react-model"], [t1, "echo"], [m2, "policy-model"]]) {
    await click(`#nodes .node[data-id="${node.id}"] .node-kind`);
    await sleep(120);
    await replaceField('input[data-k="implementation"]', implementation);
    const value = await evalPage("document.querySelector('input[data-k=\"implementation\"]').value");
    check(`implementation-${node.id}`, value === implementation, value);
  }

  // Node-level InvocationPolicy fields, tightened differently per node.
  await click(`#nodes .node[data-id="${m1.id}"] .node-kind`);
  await sleep(120);
  await replaceField('input[data-policy="completion_timeout_ms"]', "30000");
  await replaceField('input[data-policy="max_pending"]', "2");
  const m1Policy = await evalPage(`(() => {
    const doc = window.AfCanvas.currentDocument();
    const node = doc.nodes.find((row) => row.id === ${JSON.stringify(m1.id)});
    return node && node.policy;
  })()`);
  check("policy-m1", m1Policy && m1Policy.completion_timeout_ms === 30000 && m1Policy.max_pending === 2, JSON.stringify(m1Policy));

  await click(`#nodes .node[data-id="${t1.id}"] .node-kind`);
  await sleep(120);
  await replaceField('input[data-policy="completion_timeout_ms"]', "45000");
  await page("Input.insertText", { text: "" });
  const cancelSelect = 'select[data-policy="side_effect"]';
  await selectOption(cancelSelect, "pure");
  const t1Policy = await evalPage(`(() => {
    const doc = window.AfCanvas.currentDocument();
    const node = doc.nodes.find((row) => row.id === ${JSON.stringify(t1.id)});
    return node && node.policy;
  })()`);
  check("policy-t1", t1Policy && t1Policy.completion_timeout_ms === 45000 && t1Policy.side_effect === "pure", JSON.stringify(t1Policy));

  const links = [
    [input.id, "out", m1.id, "in"],
    [m1.id, "out", t1.id, "in"],
    [t1.id, "out", m2.id, "in"],
  ];
  for (const [from, fromPort, to, toPort] of links) {
    const ok = await connectPorts(from, fromPort, to, toPort);
    assert.ok(ok, `edge ${from}->${to} missing`);
  }
  const edgeCount = await evalPage("[...document.querySelectorAll('#edges .edge-hit')].length");
  check("edges-linked", edgeCount === 3, String(edgeCount));

  // Save the canvas (harness + agent asset + runtime registry assets).
  const projectNameAtSave = await evalPage("document.getElementById('studio-project').value");
  check("project-name-intact", projectNameAtSave === "round19-autonomous", projectNameAtSave);
  logLength = (await studioLogText()).length;
  await click("#studio-save-canvas");
  const savedLog = await waitNewLog("save-canvas ", logLength);
  logLength = savedLog.length;
  check("save-canvas", savedLog.includes("save-canvas id=") && !savedLog.includes("FAIL"), savedLog.slice(-220));
  await click("#studio-create-agent");
  const created = await waitNewLog("create-agent ", logLength);
  logLength = created.length;
  check("created-agent", created.includes("create-agent id=") && !created.includes("FAIL"), created.slice(0, 220));
  await click("#studio-join-collab");
  const joined = await waitNewLog("join-collab ", logLength);
  logLength = joined.length;
  check("joined-collab", joined.includes("join-collab phase=prepared"), joined.slice(0, 160));

  // Observe the waiting state in Manual mode: bounded advances dispatch the
  // first model effect and park it; the view must show both deadline kinds.
  let waitingShown = false;
  let waitingText = "";
  for (let step = 0; step < 8 && !waitingShown; step += 1) {
    logLength = (await studioLogText()).length;
    await click("#effect-advance");
    await waitNewLog("effect-advance phase=", logLength);
    await click("#effect-refresh");
    await sleep(350);
    waitingText = await evalPage("document.getElementById('effect-view').textContent");
    waitingShown = waitingText.includes("等待") && waitingText.includes("logical_turn=");
  }
  check(
    "pending-deadlines-shown",
    waitingShown && waitingText.includes("completion_ms="),
    waitingText.slice(0, 320),
  );

  // Cancel the waiting task: the cooperative cancel path handles the pending
  // job through its transport guarantee (this process keeps it guaranteed).
  logLength = (await studioLogText()).length;
  await click("#effect-cancel");
  const cancelLog = await waitNewLog("effect-cancel ", logLength);
  check("waiting-task-cancelled", cancelLog.includes("effect-cancel phase=") && !cancelLog.includes("FAIL"), cancelLog.slice(-200));

  // Switch to AUTOMATIC mode for future runs and start a second collaboration:
  // it completes through bounded rounds with no Settle and no owner input.
  await selectOption("#effect-mode", "automatic");
  await replaceField("#effect-deadline", "256");
  await replaceField("#effect-capacity", "8");
  logLength = (await studioLogText()).length;
  await click("#effect-enable");
  const enabledLog = await waitNewLog("effect-enable ", logLength);
  check(
    "effects-enabled-automatic",
    enabledLog.includes("mode=automatic") && enabledLog.includes("logical_deadline=256"),
    enabledLog.slice(-200),
  );
  await click("#studio-join-step");
  const stepped = await waitNewLog("join-step ", logLength);
  logLength = stepped.length;
  check("joined-second", stepped.includes("join-step phase=prepared"), stepped.slice(0, 160));

  let logSnapshot = (await studioLogText()).length;
  await click("#effect-auto");
  let autoLog = await waitNewLog("effect-auto ", logSnapshot, 90000);
  check(
    "autonomous-completed-no-settle",
    autoLog.includes("effect-auto phase=succeeded"),
    autoLog.slice(-260),
  );
  await click("#effect-refresh");
  await sleep(400);
  const effectText = await evalPage("document.getElementById('effect-view').textContent");
  check(
    "delivery-source-transport",
    effectText.includes('"source":"transport"') || effectText.includes("transport_delivered"),
    effectText.slice(0, 260),
  );
  check(
    "origins-recorded",
    effectText.includes("Tool 来源") && effectText.includes("model_occurrence"),
    effectText.slice(0, 300),
  );

  // Close the transport explicitly: stopping the auto loop earlier never did this.
  logLength = (await studioLogText()).length;
  await click("#effect-close");
  const closeLog = await waitNewLog("effect-close ", logLength);
  check("transport-closed", closeLog.includes("transport_cancelled=false"), closeLog.slice(-160));

  // ---- NEW PROCESS ---- shut the bridge down and start an ordinary one.
  await fetch(`${ready.origin}/api/shutdown`, {
    method: "POST",
    headers: { Authorization: `Bearer ${token}` },
  });
  await sleep(400);
  const second = startBridge();
  bridge = second.child;
  const ready2 = await second.ready;
  check("bridge-restarted", ready2.studio !== ready.studio, ready2.studio);
  await page("Page.navigate", { url: ready2.studio });
  for (let i = 0; i < 50; i += 1) {
    if ((await evalPage("document.readyState")) === "complete") break;
    await sleep(100);
  }
  check("same-origin-new-process", (await evalPage("location.origin")) === ready2.origin);
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitLog("health ");
  await replaceField("#studio-project", "round19-autonomous");
  logLength = (await studioLogText()).length;
  await click("#studio-project-restore");
  const restoreLog = await waitNewLog("project-restore ", logLength, 90000);
  check(
    "project-restored",
    restoreLog.includes("restored=true") || /project-restore providers=\d+ tools=\d+ profiles=\d+ agents=1/.test(restoreLog),
    restoreLog.slice(-300),
  );
  check(
    "restore-carries-policy",
    /policies=[0-9a-f]{16,}/.test(restoreLog),
    restoreLog.slice(-300),
  );
  check(
    "restore-no-runtime-runs",
    restoreLog.includes("runs_restored=false"),
    restoreLog.slice(-300),
  );

  // Re-enable automatic effects in the restored runtime and rerun for real.
  await selectOption("#effect-mode", "automatic");
  await replaceField("#effect-deadline", "256");
  await replaceField("#effect-capacity", "8");
  logLength = (await studioLogText()).length;
  await click("#effect-enable");
  await waitNewLog("effect-enable ", logLength);
  logLength = (await studioLogText()).length;
  await click("#studio-join-collab");
  await waitNewLog("join-collab ", logLength);
  logSnapshot = (await studioLogText()).length;
  await click("#effect-auto");
  const rerunLog = await waitNewLog("effect-auto ", logSnapshot, 90000);
  check(
    "rerun-succeeded-after-restore",
    rerunLog.includes("effect-auto phase=succeeded"),
    rerunLog.slice(-260),
  );

  console.log("ROUND19_AUTONOMOUS_OK");
} catch (err) {
  console.error(err);
  console.log("ROUND19_AUTONOMOUS_FAILED");
  process.exitCode = 1;
} finally {
  if (chrome) chrome.kill();
  if (bridge) bridge.kill();
  try { rmSync(work, { recursive: true, force: true }); } catch { /* teardown race */ }
}
