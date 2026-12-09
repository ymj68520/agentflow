#!/usr/bin node
/*
 * Round17: Adapter 生态 browser path (new dedicated scenario).
 *
 * Real Chrome pointer path over the same-origin Studio: register a local
 * model through the extension API, define a tool schema, create and copy a
 * profile, build a canvas harness, bind the profile to the agent instance,
 * compile → run a real collaboration → observe the real adapter call facts →
 * save and reopen the project. The page posts every op itself; this script
 * only drives the pointer/keyboard and reads the studio and eco logs.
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
const token = "round17-eco-token";
const work = mkdtempSync(join(tmpdir(), "af-eco17-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, "docs/implementation/sustainable-collaboration/round17-logs");
mkdirSync(logDir, { recursive: true });

const results = [];
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  results.push([name, !!cond, detail]);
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
      "--window-size=1600,1400",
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
      const detail = result.exceptionDetails.exception?.description
        || result.exceptionDetails.text
        || "page exception";
      throw new Error(detail);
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
  check("page-loaded", (await evalPage("!!document.getElementById('eco-model-register')")) === true);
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
  async function readEco() {
    return evalPage("document.getElementById('eco-view').textContent");
  }
  async function waitEco(marker, timeoutMs = 20000) {
    const started = Date.now();
    let text = "";
    while (Date.now() - started < timeoutMs) {
      text = await readEco();
      if (text.includes(marker)) return text;
      await sleep(200);
    }
    throw new Error(`timeout waiting for ${marker}\n${text.slice(0, 900)}`);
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
  const health = await waitLog("health ");
  check("authorized-health", health.includes("200"), health.slice(0, 160));

  await replaceField("#studio-project", "eco17");
  await click("#studio-project-create");
  await waitLog("project ");
  check("project-created", (await waitLog("project ")).includes("project "), "");

  // Register the deterministic local model through the extension API.
  await click("#eco-model-register");
  const modelView = await waitEco("extension.model.register");
  check("model-registered", modelView.includes("studio-model") && modelView.includes("local-provider"), modelView.slice(0, 200));

  // Define the typed tool schema for the builtin echo adapter. The canvas
  // flow passes the raw task text as tool arguments, so the run's search
  // adapter intentionally stays untyped while echo carries the schema.
  await replaceField("#eco-tool-adapter", "echo");
  await click("#eco-tool-define");
  const toolView = await waitEco("extension.tool.define");
  check("tool-defined", toolView.includes("echo"), toolView.slice(0, 200));

  // Create a profile over the new model, then copy it to a new version.
  await click("#eco-profile-register");
  const profileView = await waitEco("studio.profile.register");
  check("profile-created", profileView.includes("studio-profile"), profileView.slice(0, 200));
  await click("#eco-profile-copy");
  const copyView = await waitEco("studio.profile.register");
  check("profile-copied", copyView.includes("studio-profile"), copyView.slice(0, 200));

  // The provider catalog shows exactly the wired provider and model.
  await click("#eco-list-providers");
  const providers = await waitEco("extension.provider.list");
  check(
    "provider-catalog",
    providers.includes("local-provider") && providers.includes("studio-model") && providers.includes("search"),
    providers.slice(0, 240),
  );
  await click("#eco-list-tools");
  const tools = await waitEco("extension.tool.list");
  check("tool-catalog-schema", tools.includes("query") && tools.includes("tool-definition") === false && tools.includes("definition"), tools.slice(0, 240));

  // Build the canvas harness through real pointer paths.
  await click("#clear");
  await sleep(200);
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
  await dragKind("input", { x: canvas.x + 300, y: canvas.y + 70 });
  await dragKind("agent", { x: canvas.x + 520, y: canvas.y + 130 });
  await dragKind("tool", { x: canvas.x + 740, y: canvas.y + 200 });
  const ids = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => ({ id: n.dataset.id, kind: n.querySelector('.node-kind').textContent }))");
  const sequence = ids.find((row) => row.kind === "sequence");
  const input = ids.find((row) => row.kind === "input");
  const agent = ids.find((row) => row.kind === "agent");
  const toolNode = ids.find((row) => row.kind === "tool");
  check("dragged-four", !!(sequence && input && agent && toolNode), JSON.stringify(ids));
  const agentOut = await box(`#nodes .node[data-id="${agent.id}"] .port.out .dot`);
  const toolIn = await box(`#nodes .node[data-id="${toolNode.id}"] .port.in .dot`);
  await drag({ x: agentOut.cx, y: agentOut.cy }, { x: toolIn.cx, y: toolIn.cy });
  await sleep(200);
  const inputOut = await box(`#nodes .node[data-id="${input.id}"] .port.out .dot`);
  const agentIn = await box(`#nodes .node[data-id="${agent.id}"] .port.in .dot`);
  await drag({ x: inputOut.cx, y: inputOut.cy }, { x: agentIn.cx, y: agentIn.cy });
  await sleep(200);
  await click(`#nodes .node[data-id="${sequence.id}"] .ports small`);
  await sleep(150);
  await click(`input[data-child="children"][value="${agent.id}"]`);
  await sleep(120);
  await click(`input[data-child="children"][value="${toolNode.id}"]`);
  await sleep(150);
  await click(`#nodes .node[data-id="${input.id}"] .node-kind`);
  await sleep(150);
  await replaceField('input[data-k="name"]', "task");
  await click("#canvas-counts");
  await sleep(150);

  // Save the canvas, create the agent bound to the registered model, and run.
  await click("#studio-save-canvas");
  await waitLog("save-canvas ");
  await replaceField("#studio-task", "tides");
  await click("#studio-create-agent");
  const createdAgent = await waitLog("create-agent ");
  check("agent-created", createdAgent.includes("create-agent id=") && !createdAgent.includes("FAIL"), createdAgent.slice(0, 240));
  const instanceMatch = createdAgent.match(/instance=([^\s]+)/);
  assert.ok(instanceMatch, "instance id missing from create-agent log");
  const instanceId = instanceMatch[1];

  // Bind the created profile to the agent instance through the eco panel.
  // The component name comes from the real canvas document.
  const agentComponent = await evalPage(
    "(() => { try { const doc = window.__studioDocument || {}; const rows = (doc && doc.components) || []; const agent = rows.find((c) => c.role === 'agent'); return agent ? agent.name : ''; } catch { return ''; } })()",
  );
  if (!agentComponent) {
    const dump = await evalPage("JSON.stringify((window.__studioDocument || {}).components || [])");
    throw new Error(`no agent-role component on the canvas; components=${String(dump).slice(0, 600)}`);
  }
  await replaceField("#eco-seal-instance", instanceId);
  await replaceField("#eco-seal-component", agentComponent);
  await replaceField("#eco-seal-profile", "studio-profile");
  await click("#eco-seal");
  const sealView = await waitEco("studio.instance.seal");
  check("profile-sealed", sealView.includes("profile_digest"), sealView.slice(0, 200));

  await click("#studio-join-collab");
  const joined = await waitLog("join-collab ");
  check("collab-prepared", joined.includes("join-collab phase=") && !joined.includes("FAIL"), joined.slice(0, 200));
  await click("#studio-run-collab");
  const ran = await waitLog("run-collab ");
  check("collab-ran", ran.includes("run-collab phase=succeeded"), ran.slice(0, 260));

  // Observe the real adapter call facts of the run.
  const runId = await evalPage("document.getElementById('run-id').value");
  await replaceField("#eco-calls-run", runId);
  await click("#eco-calls");
  const calls = await waitEco("agent.run.calls");
  check(
    "call-facts",
    calls.includes("studio-model") && calls.includes("occurrence") && calls.includes("request_digest"),
    calls.slice(0, 300),
  );
  check("call-run-correlation", calls.includes(`"run_id": "${runId}"`) || calls.includes(`"run_id":"${runId}"`), runId);
  console.log("CALL-FACTS " + calls.slice(0, 1400));

  // Save the project and reopen it.
  await click("#studio-save-project");
  await waitLog("saved harness ");
  await click("#studio-reopen-canvas");
  const reopened = await waitLog("reopen-canvas ");
  check("project-reopened", reopened.includes("reopen-canvas") && !reopened.includes("FAIL"), reopened.slice(0, 200));

  const passed = results.filter(([, ok]) => ok).length;
  console.log(`summary=${passed}/${results.length} passed`);
  if (passed !== results.length) {
    process.exitCode = 1;
  }
} catch (error) {
  console.error(`SCENARIO-ERROR ${error && error.message ? error.message : error}`);
  process.exitCode = 1;
} finally {
  if (chrome) chrome.kill("SIGKILL");
  bridge.kill("SIGKILL");
  rmSync(work, { recursive: true, force: true });
}
