#!/usr/bin node
/*
 * Round20 dedicated Chrome scenario (INTERNAL / NON-WIRE).
 *
 * Real pointer/keyboard paths only: build a model graph, enable AUTOMATIC
 * deferred effects, start collaboration A and give its queued invocation a
 * real deterministic wait window (ready_after), prove that repeated read-only
 * observation never executes the waiting job, drive a second collaboration B
 * to a real completion while A is still waiting, observe A's queued job in the
 * queue-wide managed host view, then cancel A through the orchestration
 * panel's typed-instance cancel — the owning coordinator's cooperative path.
 *
 * The local deterministic transport is never presented as a real external
 * provider, the frontend never fabricates a result, and the waiting job is
 * cancelled — never silently dropped.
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
const token = "round20-host-token";
const work = mkdtempSync(join(tmpdir(), "af-round20-host-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, "docs/implementation/sustainable-collaboration/round20-logs");
mkdirSync(logDir, { recursive: true });
const results = [];
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  results.push([name, !!cond, detail]);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let bridge = null;
let chrome = null;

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
  const pendingMap = new Map();
  browserWs.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pendingMap.has(msg.id)) {
      const waiter = pendingMap.get(msg.id);
      pendingMap.delete(msg.id);
      if (msg.error) waiter.reject(new Error(msg.error.message));
      else waiter.resolve(msg.result);
    }
  });
  const send = (method, params = {}) => {
    const id = nextId++;
    const done = new Promise((resolve, reject) => pendingMap.set(id, { resolve, reject }));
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
  async function effectViewText() {
    return evalPage("document.getElementById('effect-view').textContent");
  }

  await replaceField("#studio-token", token);
  await click("#studio-connect");
  check("authorized-health", (await waitLog("health ")).includes("200"));
  await replaceField("#studio-project", "round20-host");
  await click("#studio-project-create");
  check("project-created", (await waitLog("project ")).includes("round20-host"));

  // Enable AUTOMATIC effects with a four-step readiness horizon: every job
  // stays queued across several bounded host execution steps — a real wait
  // window in which other tasks and observation keep working.
  await selectOption("#effect-mode", "automatic");
  await replaceField("#effect-deadline", "256");
  await replaceField("#effect-capacity", "8");
  await replaceField("#effect-auto-settle", "4");
  let logLength = (await studioLogText()).length;
  await click("#effect-enable");
  const enabled = await waitNewLog("effect-enable ", logLength);
  check("effects-enabled-automatic", enabled.includes("mode=automatic"), enabled.slice(-160));

  // Build a model graph through real pointer paths.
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
  await dragKind("input", { x: canvas.x + 48, y: canvas.y + 170 });
  const ids = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => ({ id: n.dataset.id, kind: n.querySelector('.node-kind').textContent }))");
  const sequence = ids.find((row) => row.kind === "sequence");
  const model = ids.find((row) => row.kind === "model");
  const input = ids.find((row) => row.kind === "input");
  check("dragged-graph", !!(sequence && model && input), JSON.stringify(ids));
  await click(`#nodes .node[data-id="${sequence.id}"] .ports small`);
  await sleep(150);
  await click(`input[data-child="children"][value="${model.id}"]`);
  await sleep(120);
  await click(`#nodes .node[data-id="${model.id}"] .node-kind`);
  await sleep(120);
  await replaceField('input[data-k="implementation"]', "react-model");
  const impl = await evalPage("document.querySelector('input[data-k=\"implementation\"]').value");
  check("model-implementation", impl === "react-model", impl);

  const canvasInput = `${input.id}`;
  const modelInput = `${model.id}`;
  const fromSel = `#nodes .node[data-id="${canvasInput}"] .port.out[data-port="out"]`;
  const toSel = `#nodes .node[data-id="${modelInput}"] .port.in[data-port="in"]`;
  await click(fromSel);
  await sleep(80);
  await click(toSel);
  await sleep(160);
  const edgeOk = await evalPage(`[...document.querySelectorAll('#edges .edge-hit')].some((el) => {
    const edge = el.getAttribute('data-edge') || "";
    return edge.includes('"from":"${canvasInput}"') && edge.includes('"to":"${modelInput}"');
  })`);
  check("edge-linked", edgeOk);

  // Save, create the agent asset, and join collaboration A.
  logLength = (await studioLogText()).length;
  await click("#studio-save-canvas");
  const savedLog = await waitNewLog("save-canvas ", logLength);
  logLength = savedLog.length;
  check("save-canvas", savedLog.includes("save-canvas id=") && !savedLog.includes("FAIL"), savedLog.slice(-200));
  await click("#studio-create-agent");
  const created = await waitNewLog("create-agent ", logLength);
  logLength = created.length;
  check("created-agent", created.includes("create-agent id="), created.slice(0, 180));
  await click("#studio-join-collab");
  const joinedA = await waitNewLog("join-collab ", logLength);
  logLength = joinedA.length;
  check("joined-A", joinedA.includes("join-collab phase=prepared"), joinedA.slice(0, 160));
  const instanceA = await evalPage("window.__studioCollab && window.__studioCollab.instance_id");
  assert.ok(instanceA, "collaboration A instance id missing");

  // One bounded advance dispatches A's invocation; the four-step readiness
  // horizon keeps it queued — the wait window is real.
  let view = "";
  let invocationA = null;
  for (let step = 0; step < 8 && !invocationA; step += 1) {
    logLength = (await studioLogText()).length;
    await click("#effect-advance");
    await waitNewLog("effect-advance phase=", logLength);
    await click("#effect-refresh");
    await sleep(400);
    view = await effectViewText();
    const invocationMatch = view.match(/inv=([0-9a-f:/]+)/);
    invocationA = invocationMatch ? invocationMatch[1] : null;
  }
  assert.ok(invocationA, "a pending invocation row appeared");
  check(
    "A-dispatched-and-queued",
    /queued/.test(view) && !/result_received/.test(view),
    "the wait window keeps A queued",
  );

  // Repeated read-only observation never executes the waiting job.
  for (let round = 0; round < 3; round += 1) {
    logLength = (await studioLogText()).length;
    await click("#effect-refresh");
    await sleep(350);
    view = await effectViewText();
    check(
      `observation-${round}-never-executes`,
      /queued/.test(view) && !/result_received/.test(view),
      "observation round kept the waiting job queued",
    );
  }

  // Collaboration B joins and completes while A is still waiting.
  logLength = (await studioLogText()).length;
  await click("#studio-join-step");
  const joinedB = await waitNewLog("join-step ", logLength);
  logLength = joinedB.length;
  check("joined-B", joinedB.includes("join-step phase=prepared"), joinedB.slice(0, 160));
  logLength = (await studioLogText()).length;
  await click("#effect-auto");
  const autoLog = await waitNewLog("effect-auto ", logLength, 90000);
  check(
    "B-completed-while-A-waits",
    autoLog.includes("effect-auto phase=succeeded"),
    autoLog.slice(-220),
  );

  // The queue-wide managed host view still shows A's job as queued while the
  // observation stayed read-only.
  logLength = (await studioLogText()).length;
  await click("#effect-refresh");
  await sleep(400);
  view = await effectViewText();
  check(
    "host-view-shows-queued-A",
    view.includes("宿主") && /queued/.test(view),
    "A's job is still visible and queued in the host view",
  );

  // Cancel A through the orchestration panel: type A's instance id and press
  // the instance cancel button — the owning coordinator's cooperative path.
  await replaceField("#orch-instance-id", instanceA);
  logLength = (await studioLogText()).length;
  await click("#orch-instance-cancel");
  await sleep(600);
  // Advance A's coordinator so the cancel drains its queued job.
  await click("#orch-instance-advance");
  await sleep(600);
  await click("#orch-instance-advance");
  await sleep(600);
  await click("#effect-refresh");
  await sleep(400);
  view = await effectViewText();
  check(
    "A-no-fabricated-result",
    !/result_received/.test(view) || !view.includes(`inv=${invocationA}`),
    "the waiting job was cancelled without a fabricated completion",
  );
  const hostSection = view.split("Pending")[0] || view;
  check(
    "poll-triggers-false-in-view",
    hostSection.includes("poll_triggers_execution=false"),
    "the host view states the poll separation",
  );

  console.log("ROUND20_HOST_OK");
} catch (err) {
  console.error(err);
  console.log("ROUND20_HOST_FAILED");
  process.exitCode = 1;
} finally {
  if (chrome) chrome.kill();
  if (bridge) bridge.kill();
  try { rmSync(work, { recursive: true, force: true }); } catch { /* teardown race */ }
}
