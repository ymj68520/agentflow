#!/usr/bin node
/* Round16 real-Chrome Context/Memory authoring and proposal acceptance scene.
 * Assets are created/edited through mouse/keyboard UI, not precreated by HTTP. */
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const token = "round16-context-memory-token";
const work = mkdtempSync(join(tmpdir(), "af-r16-context-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, "docs/implementation/sustainable-collaboration/round16-logs");
mkdirSync(logDir, { recursive: true });
const results = [];
const check = (name, condition, detail = "") => {
  console.log(`${condition ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  results.push({ name, passed: !!condition, detail });
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const bridge = spawn(bridgeBin, ["--studio", "--port", "0", "--token", token, "--projects", projects], { stdio: ["ignore", "pipe", "pipe"] });
let chrome = null;
let bridgeErr = "";
let evidence = {};

try {
  const ready = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`bridge did not start\n${bridgeErr}`)), 20000);
    let buffer = "", settled = false;
    bridge.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      const readyLine = buffer.split("\n").find((line) => line.startsWith("bridge_ready="));
      const studioLine = buffer.split("\n").find((line) => line.startsWith("studio_url="));
      if (readyLine && studioLine && !settled) {
        settled = true; clearTimeout(timer);
        resolve({ origin: readyLine.slice("bridge_ready=".length).trim(), studio: studioLine.slice("studio_url=".length).trim() });
      }
    });
    bridge.stderr.on("data", (chunk) => { bridgeErr += chunk.toString(); });
    bridge.on("exit", (code) => { if (!settled) { settled = true; clearTimeout(timer); reject(new Error(`bridge exited ${code}\n${bridgeErr}`)); } });
  });
  check("same-origin-url-no-token", !ready.studio.includes(token), ready.studio);
  chrome = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--window-size=1600,1200", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "pipe", "pipe"] });
  let chromeLog = "";
  const cdpPort = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`chrome no CDP\n${chromeLog}`)), 20000);
    const onData = (chunk) => {
      chromeLog += chunk.toString();
      const match = chromeLog.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (match) { clearTimeout(timer); resolve(match[1]); }
    };
    chrome.stderr.on("data", onData); chrome.stdout.on("data", onData);
  });
  const version = await (await fetch(`http://127.0.0.1:${cdpPort}/json/version`)).json();
  const browserWs = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { browserWs.addEventListener("open", resolve); browserWs.addEventListener("error", reject); });
  let nextId = 1;
  const pending = new Map();
  browserWs.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pending.has(msg.id)) {
      const waiter = pending.get(msg.id); pending.delete(msg.id);
      if (msg.error) waiter.reject(new Error(msg.error.message)); else waiter.resolve(msg.result);
    }
  });
  const send = (method, params = {}) => {
    const id = nextId++; const done = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
    browserWs.send(JSON.stringify({ id, method, params })); return done;
  };
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const listed = await (await fetch(`http://127.0.0.1:${cdpPort}/json/list`)).json();
  const pageTarget = listed.find((target) => target.id === targetId);
  assert.ok(pageTarget);
  const pageWs = new WebSocket(pageTarget.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { pageWs.addEventListener("open", resolve); pageWs.addEventListener("error", reject); });
  const pagePending = new Map();
  pageWs.addEventListener("message", (event) => {
    const msg = JSON.parse(event.data);
    if (msg.id && pagePending.has(msg.id)) {
      const waiter = pagePending.get(msg.id); pagePending.delete(msg.id);
      if (msg.error) waiter.reject(new Error(msg.error.message)); else waiter.resolve(msg.result);
    }
  });
  const page = (method, params = {}) => {
    const id = nextId++; const done = new Promise((resolve, reject) => pagePending.set(id, { resolve, reject }));
    pageWs.send(JSON.stringify({ id, method, params })); return done;
  };
  const evalPage = async (expression) => {
    const result = await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.text || "page exception");
    return result.result.value;
  };
  await page("Page.enable"); await page("Runtime.enable");
  await page("Page.navigate", { url: ready.studio });
  for (let i = 0; i < 50; i += 1) { if ((await evalPage("document.readyState")) === "complete") break; await sleep(100); }
  check("same-origin", (await evalPage("location.origin")) === ready.origin);

  async function box(selector, scroll = false) {
    const rect = await evalPage(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return null;
      if (${scroll}) el.scrollIntoView({ block: "center", inline: "center" }); const r = el.getBoundingClientRect();
      return { x:r.x, y:r.y, width:r.width, height:r.height, cx:r.x+r.width/2, cy:r.y+r.height/2 }; })()`);
    assert.ok(rect && rect.width > 0, `missing ${selector}`); return rect;
  }
  async function mouse(type, x, y, buttons = 0) {
    await page("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mousePressed" ? 1 : buttons, clickCount: 1 });
  }
  async function click(selector) {
    const target = await box(selector, true);
    await mouse("mouseMoved", target.cx, target.cy); await mouse("mousePressed", target.cx, target.cy); await mouse("mouseReleased", target.cx, target.cy);
  }
  async function key(keyName, code, vk, modifiers = 0) {
    await page("Input.dispatchKeyEvent", { type: "rawKeyDown", key: keyName, code, windowsVirtualKeyCode: vk, modifiers });
    await page("Input.dispatchKeyEvent", { type: "keyUp", key: keyName, code, windowsVirtualKeyCode: vk, modifiers });
  }
  async function replaceField(selector, text) {
    await click(selector); await key("a", "KeyA", 65, 2); await page("Input.insertText", { text: String(text) }); await key("Tab", "Tab", 9); await sleep(100);
  }
  async function drag(from, to) {
    await mouse("mouseMoved", from.x, from.y); await mouse("mousePressed", from.x, from.y);
    for (let i = 1; i <= 16; i += 1) await mouse("mouseMoved", from.x + ((to.x-from.x)*i)/16, from.y + ((to.y-from.y)*i)/16, 1);
    await mouse("mouseReleased", to.x, to.y);
  }
  async function dragNew(selector, drop) {
    const before = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id)");
    const chip = await box(selector, true); await drag({ x:chip.cx, y:chip.cy }, drop); await sleep(180);
    const after = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id)");
    const id = after.find((item) => !before.includes(item)); assert.ok(id, `drag missed ${selector}`); return id;
  }
  async function setField(nodeId, key, value) {
    await click(`#nodes .node[data-id="${nodeId}"] .node-kind`); await sleep(120);
    await replaceField(`#properties [data-k="${key}"]`, value);
  }
  async function connect(from, fromPort, to, toPort) {
    await click(`#nodes .node[data-id="${from}"] .port.out[data-port="${fromPort}"]`);
    await click(`#nodes .node[data-id="${to}"] .port.in[data-port="${toPort}"]`);
    await sleep(120);
    const connected = await evalPage(`window.AfCanvas.currentDocument().edges.some((edge) => edge.from === ${JSON.stringify(from)} && edge.from_port === ${JSON.stringify(fromPort)} && edge.to === ${JSON.stringify(to)} && edge.to_port === ${JSON.stringify(toPort)})`);
    check(`connect-${from}-${to}`, connected, `${from}.${fromPort} -> ${to}.${toPort}`);
  }
  async function fresh(container, marker, before, timeout = 60000) {
    const started = Date.now(); let text = "";
    while (Date.now() - started < timeout) {
      text = await evalPage(`document.getElementById(${JSON.stringify(container)}).textContent`);
      if (text !== before) {
        const added = text.slice(0, Math.max(0, text.length - before.length));
        if (added.includes(marker)) return added;
      }
      await sleep(200);
    }
    throw new Error(`timeout ${container} ${marker}\n${text.slice(0,1000)}`);
  }
  async function clickFresh(selector, container, marker, timeout) {
    const before = await evalPage(`document.getElementById(${JSON.stringify(container)}).textContent`);
    await click(selector); return fresh(container, marker, before, timeout);
  }
  async function trace() {
    return evalPage(`(async () => window.StudioWorkspace.session("studio.harness.trace", {
      session_id:"studio-session", run_id:window.__studioRunId, document:window.__studioHarness
    }, true))()`);
  }

  await replaceField("#studio-token", token); await clickFresh("#studio-connect", "studio-log", "health 200");
  await replaceField("#studio-project", "round16-memory");
  await replaceField("#studio-harness-id", "round16-memory");
  await replaceField("#studio-task", "beta-first");
  await clickFresh("#studio-project-create", "studio-log", "project ");
  await click("#clear"); await sleep(150);
  const canvas = await box("#canvas", true);
  const at = (col, row) => ({ x:canvas.x+30+col*220, y:canvas.y+25+row*140 });
  const sequence = await dragNew(".chip[data-kind='sequence']", at(0,0));
  const task = await dragNew(".palette-group[data-group='io'] .chip[data-kind='input']", at(1,0));
  const snapshot = await dragNew(".palette-group[data-group='context'] .chip[data-kind='input']", at(2,0));
  const source = await dragNew(".chip[data-component='ctx-source']", at(0,1));
  const memory = await dragNew(".chip[data-component='memory-read']", at(1,1));
  const proposal = await dragNew(".chip[data-component='memory-proposal']", at(2,1));
  const model = await dragNew(".chip[data-kind='model']", at(1,2));
  for (const [oldId, newId] of [[sequence,"main"],[task,"task"],[snapshot,"snapshot"],[source,"source"],[memory,"memory"],[proposal,"proposal"],[model,"model"]]) {
    await setField(oldId, "id", newId);
  }
  await click("#nodes .node[data-id='main'] .node-kind"); await sleep(150);
  for (const child of ["source","memory","model","proposal"]) await click(`input[data-child="children"][value="${child}"]`);
  await connect("task","out","source","in");
  await connect("task","out","proposal","in");
  await connect("snapshot","out","memory","in");
  await connect("snapshot","out","proposal","context");
  await connect("source","out","model","context");
  await connect("memory","out","model","in");

  await clickFresh("#mem-seal", "mem-identity", "identity_digest");
  await clickFresh("#mem-bind-canvas", "mem-identity", "applied_to_canvas");
  const sealed = await evalPage(`(() => { const d=window.AfCanvas.currentDocument(); const input=d.nodes.find((n)=>n.id==="snapshot");
    const read=d.components.find((c)=>c.behavior==="memory_read"); const propose=d.components.find((c)=>c.behavior==="memory_propose");
    return { text:input.default, read:read.prefix, propose:propose.prefix }; })()`);
  check("ui-sealed-afmem1", sealed.text.startsWith("AFMEM1\n") && sealed.text.includes("alpha-first"));
  check("ui-full-identity-binding", !sealed.read.includes("REQUIRED") && sealed.read.includes("identity=") && sealed.propose.includes("next_version=2"));

  await clickFresh("#studio-compile-canvas", "studio-log", "compiled=true", 60000);
  await clickFresh("#studio-create-agent", "studio-log", "create-agent id=round16-memory", 60000);
  check("token-retained-before-collab", (await evalPage("document.getElementById('studio-token').value")) === token);
  await clickFresh("#studio-join-collab", "studio-log", "join-collab phase=prepared", 60000);
  const firstRunLog = await clickFresh("#studio-run-collab", "studio-log", "run-collab phase=succeeded", 120000);
  check("first-agent-runtime-run", firstRunLog.includes("run-collab phase=succeeded"));
  const firstRun = await evalPage("window.__studioRunId");
  const first = await trace(); evidence.first = first;
  const firstModel = first.nodes.find((node) => node.user_node === "model");
  const firstProposal = first.nodes.find((node) => node.user_node === "proposal");
  check("first-model-alpha", firstModel?.inputs?.in === "alpha-first", JSON.stringify(firstModel?.inputs));
  check("first-context-afctx1", String(firstModel?.inputs?.context || "").startsWith("AFCTX1\n"));
  check("first-proposal-unaccepted", String(firstProposal?.handler_output || "").startsWith("AFPROP1\n") && String(firstProposal?.handler_output || "").includes("accepted\":false"));
  check("first-snapshot-identity", first.memory_snapshots.some((row) => row.identity.version === "1" && row.identity.content_digest));
  check("first-replay-and-accounting", first.projection.live === first.projection.replay && first.iteration_accounting.mode === "POST_HOC_OBSERVATION");

  await replaceField("#proposal-node", "proposal");
  await replaceField("#proposal-run", firstRun);
  await clickFresh("#proposal-bind", "proposal-view", "binding_id");
  const bindingId = await evalPage("document.getElementById('proposal-binding-id').value");
  check("proposal-bound-from-real-run", bindingId.length === 64, bindingId);
  await clickFresh("#proposal-accept", "proposal-view", "accepted snapshot applied", 60000);
  const rebound = await evalPage(`(() => { const d=window.AfCanvas.currentDocument(); const input=d.nodes.find((n)=>n.id==="snapshot");
    const read=d.components.find((c)=>c.behavior==="memory_read"); const propose=d.components.find((c)=>c.behavior==="memory_propose");
    return { text:input.default, read:read.prefix, propose:propose.prefix, harness:document.getElementById("studio-harness-id").value }; })()`);
  check("accepted-new-immutable-version", rebound.text.startsWith("AFMEM1\n") && rebound.text.includes("\"version\":\"2\"") && rebound.text.includes("beta-first"));
  check("accepted-rebinds-components", !rebound.read.includes(sealed.read.split("identity=")[1]) && rebound.propose.includes("next_version=3"));
  check("new-authoring-identities", rebound.harness === "round16-memory-v2", rebound.harness);

  await clickFresh("#studio-create-agent", "studio-log", "create-agent id=round16-memory-v2", 60000);
  await clickFresh("#studio-join-collab", "studio-log", "join-collab phase=prepared", 60000);
  const secondRunLog = await clickFresh("#studio-run-collab", "studio-log", "run-collab phase=succeeded", 120000);
  check("second-agent-runtime-run", secondRunLog.includes("run-collab phase=succeeded"));
  const secondRun = await evalPage("window.__studioRunId");
  console.log("RUNTIME_IDENTITIES " + JSON.stringify(await evalPage(`({
    first:${JSON.stringify(firstRun)}, second:window.__studioRunId,
    agent:window.__studioAgent, collab:window.__studioCollab,
    harness:window.__studioHarness && window.__studioHarness.id,
    harnessField:document.getElementById("studio-harness-id").value
  })`)));
  check("followup-is-new-run", secondRun && secondRun !== firstRun, `${firstRun} -> ${secondRun}`);
  const second = await trace(); evidence.second = second;
  const secondModel = second.nodes.find((node) => node.user_node === "model");
  check("second-model-beta", secondModel?.inputs?.in === "beta-first", JSON.stringify(secondModel?.inputs));
  check("second-snapshot-version2", second.memory_snapshots.some((row) => row.identity.version === "2"));
  check("second-replay", second.projection.live === second.projection.replay);
  check("old-run-projection-retained", evidence.first.projection.live === first.projection.live && evidence.first.projection.replay === first.projection.replay);
  await clickFresh("#studio-save-canvas", "studio-log", "save-canvas id=round16-memory-v2");
  evidence.assertions = results;
  writeFileSync(join(logDir, "context-memory-chrome.json"), JSON.stringify(evidence, null, 2));
  const image = await page("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(logDir, "context-memory-chrome.png"), Buffer.from(image.data, "base64"));
} catch (error) {
  console.error(String(error && error.stack || error));
  if (bridgeErr) console.error("BRIDGE_STDERR " + bridgeErr);
  results.push({ name:"scene-exception", passed:false, detail:String(error && error.message || error) });
} finally {
  chrome?.kill(); await sleep(200); if (bridge.exitCode === null) bridge.kill();
  try { rmSync(work, { recursive:true, force:true }); } catch { /* profile may still be open */ }
}
const failed = results.filter((row) => !row.passed);
if (failed.length) { console.log("ROUND16_CONTEXT_MEMORY_FAILED"); process.exit(1); }
console.log("ROUND16_CONTEXT_MEMORY_CHROME_OK");
process.exit(0);
