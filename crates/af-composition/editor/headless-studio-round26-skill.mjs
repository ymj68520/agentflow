#!/usr/bin node
/*
 * Round26 Chrome acceptance scene: reusable Skill authoring and composition.
 *
 * Real Chrome, real mouse/keyboard, same-origin studio, real backend
 * compiler and agent runtime. Offline: the deterministic simulators and the
 * builtin adapter set drive every execution; zero real provider requests.
 *
 * Flow: create project → drag components → wire → encapsulate Skill (with a
 * declared public parameter) → place two Skill references with different
 * parameters → compile → run to terminal → inspect the Skill reference view
 * → create the Agent → instantiate two instances → run the collaboration
 * through the declarative orchestration panel → close and reopen the
 * project. New scene; does not re-run earlier scenes.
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
const token = "round26-skill-scene-token";
const work = mkdtempSync(join(tmpdir(), "af-r26-skill-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, ".round26/logs");
mkdirSync(logDir, { recursive: true });
const results = [];
const evidence = {};
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  results.push([name, !!cond, detail]);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const RESET_SCROLL_JS = `(() => {
  const node = document.querySelector('#nodes .node');
  let el = node ? node.parentElement : document.querySelector('#canvas');
  while (el && el !== document.body) { el.scrollLeft = 0; el.scrollTop = 0; el = el.parentElement; }
  document.documentElement.scrollLeft = 0;
  document.documentElement.scrollTop = 0;
  document.body.scrollLeft = 0;
  document.body.scrollTop = 0;
  window.scrollTo(0, 0);
  return true;
})()`;

const bridge = spawn(bridgeBin, ["--studio", "--port", "0", "--token", token, "--projects", projects], {
  stdio: ["ignore", "pipe", "pipe"],
});
let chrome = null;
let secondBridge = null;
let bridgeErr = "";
let pageWs = null;
let browserWs = null;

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
      if (!settled) { settled = true; clearTimeout(timer); reject(new Error(`bridge exited ${code}\n${bridgeErr}`)); }
    });
  });

  chrome = spawn(chromeBin, [
    "--headless=new", "--disable-gpu", "--window-size=1680,1400",
    "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
  ], { stdio: ["ignore", "pipe", "pipe"] });
  const cdpPort = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("chrome did not expose CDP")), 20000);
    const onData = (chunk) => {
      const match = chunk.toString().match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (match) { clearTimeout(timer); resolve(match[1]); }
    };
    chrome.stderr.on("data", onData);
    chrome.stdout.on("data", onData);
  });
  const version = await (await fetch(`http://127.0.0.1:${cdpPort}/json/version`)).json();
  browserWs = new WebSocket(version.webSocketDebuggerUrl);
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
  pageWs = new WebSocket(pageTarget.webSocketDebuggerUrl);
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
  async function mouse(type, x, y, buttons = 0, modifiers = 0) {
    await page("Input.dispatchMouseEvent", {
      type, x, y, button: "left",
      buttons: type === "mousePressed" ? 1 : buttons,
      clickCount: 1,
      modifiers,
    });
  }
  async function click(selector, shift = false) {
    const target = await box(selector, true);
    const modifiers = shift ? 8 : 0;
    await mouse("mouseMoved", target.cx, target.cy, 0, modifiers);
    await mouse("mousePressed", target.cx, target.cy, 1, modifiers);
    await mouse("mouseReleased", target.cx, target.cy, 0, modifiers);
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
    let diagnostics = "";
    while (Date.now() - started < timeoutMs) {
      text = await evalPage("document.getElementById('studio-log').textContent");
      diagnostics = await evalPage("document.getElementById('diagnostics').textContent");
      const runtime = await evalPage("document.getElementById('runtime-log').textContent");
      const orchestration = await evalPage("document.getElementById('orch-result').textContent");
      const agent = await evalPage("document.getElementById('agent-result').textContent");
      if (text.includes(marker)) return text;
      if (diagnostics.includes(marker)) return diagnostics;
      if (runtime.includes(marker)) return runtime;
      if (orchestration.includes(marker)) return orchestration;
      if (agent.includes(marker)) return agent;
      await sleep(200);
    }
    throw new Error(`timeout waiting for ${marker}\nlog=${text.slice(0, 300)}\ndiagnostics=${diagnostics.slice(0, 500)}`);
  }
  const nodeIds = () => evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id)");

  // --- connect + create the project -----------------------------------------
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  const health = await waitLog("health ");
  check("authorized-health", health.includes("200"), health.slice(0, 120));
  await replaceField("#studio-project", "round26-skill");
  await click("#studio-project-create");
  await waitLog("project ");
  check("project-created", true);

  // --- author the base graph with real drags --------------------------------
  await click("#clear");
  await sleep(150);
  const canvas = await box("#canvas", true);
  async function dragKind(kind, x, y) {
    const chip = await box(`.chip[data-kind="${kind}"]`, true);
    const before = await evalPage("document.querySelectorAll('#nodes .node').length");
    await drag({ x: chip.cx, y: chip.cy }, { x: canvas.x + x, y: canvas.y + y });
    await sleep(150);
    const after = await evalPage("document.querySelectorAll('#nodes .node').length");
    assert.equal(after, before + 1, `drag ${kind} missed`);
  }
  await dragKind("input", 60, 60);
  await dragKind("input", 60, 220);
  await dragKind("agent", 360, 120);
  await dragKind("tool", 360, 300);
  const authored = await nodeIds();
  check("four-nodes-authored", authored.length === 4, JSON.stringify(authored));
  const taskNode = authored[0];
  const toneNode = authored[1];
  const agentNode = authored[2];
  const toolNode = authored[3];

  // Give the secondary input a legal default so an Agent task (which carries
  // one task text input) can be admitted without dropping the Skill's second
  // typed boundary source.
  await click(`#nodes .node[data-id="${toneNode}"] .node-head`);
  await replaceField('[data-k="default"]', 'raw tide notes');

  // Wire: task→agent.in, tone→tool.in, agent.out→output.in. The tone input
  // stays a crossing edge, so the encapsulation gains a second typed input
  // port and the agent's context port stays free for the declared parameter.
  // The editor keeps a click-to-connect path beside port dragging: one click
  // on the output port arms it, one click on the input port connects. Both
  // are real mouse clicks.
  async function wire(fromId, fromPort, toId, toPort) {
    const from = await box(`.node[data-id="${fromId}"] .port.out[data-port="${fromPort}"]`, true);
    await mouse("mouseMoved", from.cx, from.cy);
    await mouse("mousePressed", from.cx, from.cy);
    await mouse("mouseReleased", from.cx, from.cy);
    await sleep(100);
    const to = await box(`.node[data-id="${toId}"] .port.in[data-port="${toPort}"]`, true);
    await mouse("mouseMoved", to.cx, to.cy);
    await mouse("mousePressed", to.cx, to.cy);
    await mouse("mouseReleased", to.cx, to.cy);
    await sleep(150);
  }
  await wire(taskNode, "out", agentNode, "in");
  await wire(toneNode, "out", toolNode, "in");
  const edgeCount = await evalPage("window.AfCanvas.currentDocument().edges.length");
  check("two-edges-wired", edgeCount === 2, `edges=${edgeCount}`);

  // --- encapsulate the two execution nodes into a Skill with one parameter --
  await click(`#nodes .node[data-id="${agentNode}"] .node-head`);
  await click(`#nodes .node[data-id="${toolNode}"] .node-head`, true);
  const selectedCount = await evalPage("document.querySelectorAll('.node.selected').length");
  check("two-nodes-selected", selectedCount === 2, `${selectedCount}`);
  await replaceField("#skill-param-name", "tone");
  await replaceField("#skill-param-default", "concise");
  await click("#encapsulate-skill");
  const sealLog = await waitLog("skill_sealed", 20000);
  check("skill-sealed-through-bridge", sealLog.includes("digest="), sealLog.slice(-160));
  const docAfterSkill = await evalPage("(() => { const d = window.AfCanvas.currentDocument(); return { skills: d.skills.length, modules: (d.modules||[]).map((m) => m.id + '@' + m.version), nodes: d.nodes.length }; })()");
  check("skill-embedded-in-document",
    docAfterSkill.skills === 1
    && !docAfterSkill.modules.some((m) => m.startsWith("skill-")),
    JSON.stringify(docAfterSkill));
  const rootAfter = await evalPage("(() => { const d = window.AfCanvas.currentDocument(); return { root: d.root, node_ids: d.nodes.map((n) => n.id) }; })()");
  check("root-rewritten-to-live-node", rootAfter.node_ids.includes(rootAfter.root), JSON.stringify(rootAfter));
  const skillDigest = await evalPage("window.AfCanvas.currentDocument().skills[0].digest.length");
  check("skill-digest-is-64hex", skillDigest === 64);

  await replaceField('#studio-harness-id', 'round26-skill-harness');
  await click('#studio-save-skills');
  const initialSaveLog = await waitLog('save-skills count=1', 20000);
  check('independent-skill-version-saved', initialSaveLog.includes('save-skills count=1'), initialSaveLog.slice(-200));

  // --- compose two Skill references under one existing Sequence root -------
  // Create the Sequence before deleting the encapsulation instance, so the
  // normal root-promotion path makes it the document root.
  const sequenceChip = await box('.chip[data-kind="sequence"]', true);
  const sequenceCanvas = await box('#canvas', true);
  const beforeSequence = await evalPage("document.querySelectorAll('#nodes .node').length");
  await drag(
    { x: sequenceChip.cx, y: sequenceChip.cy },
    { x: sequenceCanvas.x + 700, y: sequenceCanvas.y + 470 },
  );
  await sleep(160);
  const afterSequence = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id)");
  assert.equal(afterSequence.length, beforeSequence + 1, 'sequence drag missed');
  const sequenceId = afterSequence.find((id) => id.startsWith('sequence-'));
  const encapsulationId = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id).find((id) => !id.includes('-inst-') && id.includes('skill-'))");
  if (encapsulationId) {
    await click(`#nodes .node[data-id="${encapsulationId}"] .node-delete`);
    await sleep(140);
  }
  const promotedRoot = await evalPage("window.AfCanvas.currentDocument().root");
  check('sequence-becomes-root', promotedRoot === sequenceId, `root=${promotedRoot}`);

  // Drag two references from the unified Palette, verifying each committed
  // placement before starting the next gesture.
  let refs = [];
  for (const [index, drop] of [[0, { x: 660, y: 60 }], [1, { x: 660, y: 320 }]]) {
    const handle = await box('#asset-library .asset-drag-skill', true);
    const dropCanvas = await box('#canvas', true);
    const before = await evalPage("document.querySelectorAll('#nodes .node').length");
    await drag(
      { x: handle.cx, y: handle.cy },
      { x: dropCanvas.x + drop.x, y: dropCanvas.y + drop.y },
    );
    await sleep(220);
    refs = await evalPage("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id).filter((id) => id.includes('-inst-'))");
    assert.equal(refs.length, index + 1, `Skill Palette drag ${index + 1} missed`);
    assert.equal(await evalPage("document.querySelectorAll('#nodes .node').length"), before + 1);
  }
  check("two-references-dragged-from-palette", refs.length === 2, JSON.stringify(refs));

  // Reset every scrollable ancestor before coordinate-based interaction.
  await evalPage(RESET_SCROLL_JS);
  await sleep(100);
  // Collapse internal previews and move the references apart.
  for (const reference of refs) {
    await click(`#nodes .node[data-id="${reference}"] .module-toggle`);
    await sleep(100);
  }
  async function moveNode(id, x, y) {
    for (let attempt = 0; attempt < 5; attempt += 1) {
      await evalPage(RESET_SCROLL_JS);
      await sleep(60);
      const probe = await evalPage(`(() => {
        const position = window.AfCanvas.nodeLayout()[${JSON.stringify(id)}];
        return position ? { dx: Math.round(position.x), dy: Math.round(position.y) } : null;
      })()`);
      if (probe && Math.abs(probe.dx - x) <= 6 && Math.abs(probe.dy - y) <= 6) return;
      const head = await box(`#nodes .node[data-id="${id}"] .node-head`);
      const dx = probe ? x - probe.dx : 0;
      const dy = probe ? y - probe.dy : 0;
      await drag({ x: head.cx, y: head.cy }, { x: head.cx + dx, y: head.cy + dy });
      await sleep(180);
    }
    throw new Error(`could not move ${id} to (${x}, ${y})`);
  }
  await moveNode(refs[0], 620, 40);
  await moveNode(refs[1], 620, 300);

  // Put both references into the Sequence through its real inspector now
  // that their cards no longer overlap the Sequence node.
  await click(`#nodes .node[data-id="${sequenceId}"] .node-head`);
  for (const reference of refs) {
    await click(`input[data-child="children"][value="${reference}"]`);
    await sleep(100);
  }
  const sequenceChildren = await evalPage(`JSON.stringify(window.AfCanvas.currentDocument().nodes.find((n) => n.id === ${JSON.stringify(sequenceId)}).children)`);
  check('sequence-contains-both-references', refs.every((id) => sequenceChildren.includes(id)), sequenceChildren);

  // Every generated boundary input is required; wire each from its original
  // source through the editor's ordinary click-to-connect path.
  const requiredPorts = await evalPage("window.AfCanvas.currentDocument().skills[0].module.inputs.filter((p) => p.required !== false).map((p) => p.name)");
  assert.equal(requiredPorts.length, 2, `expected two required boundary inputs: ${JSON.stringify(requiredPorts)}`);
  for (const reference of refs) {
    await wire(taskNode, "out", reference, requiredPorts[0]);
    await wire(toneNode, "out", reference, requiredPorts[1]);
  }
  const rewired = await evalPage("window.AfCanvas.currentDocument().edges.length");
  check("references-rewired", rewired === 4, `edges=${rewired}`);

  // Configure distinct parameters through the inspector binding inputs.
  await click(`#nodes .node[data-id="${refs[0]}"] .node-head`);
  await replaceField('input[data-binding="tone"]', "formal");
  await click(`#nodes .node[data-id="${refs[1]}"] .node-head`);
  await replaceField('input[data-binding="tone"]', "brief");
  const bindings = await evalPage(`JSON.stringify([window.AfCanvas.currentDocument().nodes.find((n) => n.id === ${JSON.stringify(refs[0])}).bindings, window.AfCanvas.currentDocument().nodes.find((n) => n.id === ${JSON.stringify(refs[1])}).bindings])`);
  check("references-have-distinct-parameters", bindings.includes("formal") && bindings.includes("brief"), bindings);
  await click('#undo');
  await sleep(120);
  const undoneTone = await evalPage(`window.AfCanvas.currentDocument().nodes.find((n) => n.id === ${JSON.stringify(refs[1])}).bindings?.tone || ''`);
  check('skill-parameter-undo', undoneTone !== 'brief', `tone=${undoneTone}`);
  await click('#redo');
  await sleep(120);
  const redoneTone = await evalPage(`window.AfCanvas.currentDocument().nodes.find((n) => n.id === ${JSON.stringify(refs[1])}).bindings?.tone || ''`);
  check('skill-parameter-redo', redoneTone === 'brief', `tone=${redoneTone}`);
  await click(`#nodes .node[data-id="${refs[1]}"] .node-head`);
  const beforeCopy = await evalPage("document.querySelectorAll('#nodes .node').length");
  await key('c', 'KeyC', 67, 2);
  await key('v', 'KeyV', 86, 2);
  await sleep(160);
  const copiedRefs = await evalPage(`window.AfCanvas.currentDocument().nodes.filter((n) => n.kind === 'module' && n.bindings?.tone === 'brief').map((n) => n.id)`);
  check('skill-reference-keyboard-copy', copiedRefs.length === 2
    && (await evalPage("document.querySelectorAll('#nodes .node').length")) === beforeCopy + 1,
    JSON.stringify(copiedRefs));
  await key('z', 'KeyZ', 90, 2);
  await sleep(120);
  check('skill-reference-copy-undo', (await evalPage("document.querySelectorAll('#nodes .node').length")) === beforeCopy);

  // Rewire the references: every required boundary input is wired from its
  // original source (in-1 ← task, in-2 ← tone; order follows the authored
  // crossing edges).
  // --- compile through the real backend --------------------------------------
  await replaceField("#studio-harness-id", "round26-skill-harness");
  await click("#studio-assemble-canvas");
  const assembledLog = await waitLog("harness_assembled", 25000);
  check("backend-compiled-with-plan-digest", assembledLog.includes("plan="), assembledLog.slice(-160));

  // --- run to terminal through the sealed backend path -----------------------
  // Connect the generic runtime workbench to the same loopback bridge and
  // drive the actual WorkflowDocument admission/reducer path.
  await replaceField('#bridge-url', ready.origin);
  await replaceField('#bridge-token', token);
  await replaceField('#session-id', 'round26-session');
  await replaceField('#run-id', 'round26-run');
  await replaceField('#run-inputs', JSON.stringify({ [taskNode]: 'harbor log', [toneNode]: 'raw tide notes' }));
  await click('#bridge-connect');
  await sleep(250);
  const bridgeStatus = await evalPage("document.getElementById('bridge-status').textContent");
  check('runtime-workbench-connected', bridgeStatus.includes('connected'), bridgeStatus);
  await click('#session-create');
  await waitLog('round26-session');
  await click('[data-op="run.prepare"]');
  const preparedLog = await waitLog('\"status\": \"prepared\"', 20000);
  check('backend-run-prepared', preparedLog.includes('\"status\": \"prepared\"'), preparedLog.slice(-180));
  await click('[data-op="run.start"]');
  const runLog = await waitLog('\"terminal\": \"succeeded\"', 30000);
  check('simulated-run-succeeded', runLog.includes('\"terminal\": \"succeeded\"'), runLog.slice(-260));
  const initialRunOutputs = await evalPage(`(async () => {
    return await StudioWorkspace.session('run.outputs', {
      session_id: 'round26-session', run_id: 'round26-run',
    }, true);
  })()`);
  evidence.initial_run_outputs = initialRunOutputs;


  // --- inspect the Skill reference view (read-only) ---------------------------
  await click('[data-view="skill.occurrences"]');
  await sleep(500);
  const occurrenceView = await evalPage("document.getElementById('skill-occurrences').textContent");
  const occurrenceEvidence = await evalPage(`(async () => {
    return await StudioWorkspace.session('skill.occurrences', {
      session_id: 'round26-session', run_id: 'round26-run',
    }, true);
  })()`);
  evidence.skill_observation = occurrenceEvidence;
  check('skill-observation-includes-run-budget', occurrenceEvidence.budget?.invocations === 4
    && occurrenceEvidence.agent === null,
    JSON.stringify(occurrenceEvidence.budget));

  const skillRows = occurrenceEvidence.skills || [];
  check('skill-observation-has-two-independent-references',
    skillRows.length === 2
    && skillRows.some((row) => row.params?.tone === 'formal')
    && skillRows.some((row) => row.params?.tone === 'brief'),
    JSON.stringify(skillRows.map((row) => ({ occurrence: row.occurrence, params: row.params }))));
  check('skill-observation-has-real-internal-io',
    skillRows.every((row) => (row.instances || []).length > 0
      && row.instances.every((row) => row.node.includes('__') && row.occurrence && row.inputs && row.output)),
    JSON.stringify(skillRows.map((row) => (row.instances || []).map((item) => ({ node: item.node, occurrence: item.occurrence, output: item.output })))).slice(0, 400));
  const modelOutputs = skillRows.flatMap((row) => (row.instances || [])
    .filter((item) => item.role === 'agent')
    .map((item) => item.output));
  check('different-skill-parameters-produce-different-real-results',
    modelOutputs.length === 2
    && new Set(modelOutputs).size === 2
    && modelOutputs.some((output) => output.includes('formal'))
    && modelOutputs.some((output) => output.includes('brief')),
    JSON.stringify(modelOutputs));
  check("skill-occurrence-view-shows-both-parameters",
    occurrenceView.includes("formal") && occurrenceView.includes("brief"),
    occurrenceView.slice(0, 240));
  check("skill-occurrence-view-shows-internal-nodes",
    occurrenceView.includes("__") && occurrenceView.includes("occurrence"),
    occurrenceView.slice(0, 240));

  // --- save the reusable assets and create an Agent Definition ---------------
  await click('#studio-profile-search');
  const profileLog = await waitLog('profile search-first', 20000);
  check('adapter-profile-registered', profileLog.includes('profile search-first'), profileLog.slice(-160));
  await click("#studio-save-canvas");
  const savedLog = await waitLog("save-canvas id=", 20000);
  check('canvas-and-skill-assets-saved', savedLog.includes('save-canvas id='), savedLog.slice(-180));
  await click('#studio-create-agent');
  const createAgentLog = await waitLog('create-agent id=', 30000);
  check('agent-definition-created', createAgentLog.includes('create-agent id=round26-skill-harness'), createAgentLog.slice(-220));

  // --- combine two Agents through the existing no-JSON collaboration UI ---
  await replaceField('#studio-task', 'answer the harbor log');
  await click('#studio-join-step');
  const joinStepLog = await waitLog('join-step phase=', 30000);
  check('two-agent-collaboration-prepared', joinStepLog.includes('join-step phase='), joinStepLog.slice(-220));
  await click('#studio-run-collab');
  const collaborationLog = await waitLog('run-collab phase=', 60000);
  check('two-agent-collaboration-succeeded', collaborationLog.includes('run-collab phase=succeeded'), collaborationLog.slice(-320));
  const collaborationInspect = await evalPage(`(async () => {
    return await StudioWorkspace.session('agent.orchestration.instance.inspect', {
      session_id: 'studio-session', instance_id: 'canvas-step',
    }, true);
  })()`);
  evidence.collaboration_inspect = collaborationInspect;
  const collaborationRuns = (collaborationInspect.history || []).filter((row) => row.run_id);
  check('collaboration-has-two-independent-successful-runs',
    collaborationInspect.phase === 'succeeded'
    && collaborationRuns.length === 2
    && collaborationRuns.every((row) => row.terminal === 'succeeded')
    && collaborationRuns[0].run_id !== collaborationRuns[1].run_id,
    JSON.stringify(collaborationRuns.map((row) => ({ run_id: row.run_id, terminal: row.terminal }))));
  const agentSkillObservation = await evalPage(`(async () => {
    return await StudioWorkspace.session('skill.occurrences', {
      session_id: 'studio-session', run_id: ${JSON.stringify(collaborationRuns[0].run_id)},
    }, true);
  })()`);
  evidence.agent_skill_observation = agentSkillObservation;
  const observedAdapters = (agentSkillObservation.skills || []).flatMap((row) => row.instances || [])
    .map((item) => item.adapter).filter(Boolean);
  check('agent-skill-observation-shows-owner-adapter-and-budget',
    agentSkillObservation.agent?.definition_id === 'round26-skill-harness'
    && agentSkillObservation.agent?.instance_name === 'primary'
    && agentSkillObservation.budget?.invocations > 0
    && observedAdapters.some((adapter) => adapter.adapter_id === 'react-model')
    && (agentSkillObservation.skills || []).every((row) => (row.instances || []).every((item) => item.origin?.module)),
    JSON.stringify({ agent: agentSkillObservation.agent, budget: agentSkillObservation.budget, adapters: observedAdapters }));
  const afterObservationInspect = await evalPage(`(async () => {
    return await StudioWorkspace.session('agent.orchestration.instance.inspect', {
      session_id: 'studio-session', instance_id: 'canvas-step',
    }, true);
  })()`);
  check('agent-skill-observation-triggers-no-execution',
    JSON.stringify(afterObservationInspect) === JSON.stringify(collaborationInspect));

  // --- close and reopen the project ------------------------------------------
  await click("#studio-project-open");
  const reopenLog = await waitLog("reopened", 20000);
  check("project-reopened-with-assets", reopenLog.includes("skills") && reopenLog.includes("harnesses") && reopenLog.includes("workflows"),
    reopenLog.slice(0, 260));
  const assetTypes = await evalPage(`[...new Set([...document.querySelectorAll('#asset-library .asset-row')].flatMap((row) => [...row.classList].filter((name) => name.startsWith('asset-type-')).map((name) => name.slice('asset-type-'.length))))].sort()`);
  check('unified-library-shows-all-asset-classes',
    ['component', 'harness', 'module', 'skill', 'agent', 'profile', 'collaboration'].every((type) => assetTypes.includes(type)),
    JSON.stringify(assetTypes));
  await click('#studio-reopen-canvas');
  const canvasReopenLog = await waitLog('reopen-canvas assets=', 20000);
  check('saved-canvas-read-back', refs.every((id) => canvasReopenLog.includes(id)),
    canvasReopenLog.slice(0, 340));
  // Close the backend and restore through a genuinely fresh process over the
  // same project directory. The non-empty restore gate remains in force.
  await click('#studio-shutdown');
  await sleep(500);
  let secondBridgeError = '';
  secondBridge = spawn(bridgeBin, ["--studio", "--port", "0", "--token", token, "--projects", projects], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  const secondReady = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`second bridge did not start\n${secondBridgeError}`)), 15000);
    let buffer = '';
    let settled = false;
    secondBridge.stdout.on('data', (chunk) => {
      buffer += chunk.toString();
      const readyLine = buffer.split('\n').find((line) => line.startsWith('bridge_ready='));
      const studioLine = buffer.split('\n').find((line) => line.startsWith('studio_url='));
      if (readyLine && studioLine && !settled) {
        settled = true;
        clearTimeout(timer);
        resolve({
          origin: readyLine.slice('bridge_ready='.length).trim(),
          studio: studioLine.slice('studio_url='.length).trim(),
        });
      }
    });
    secondBridge.stderr.on('data', (chunk) => { secondBridgeError += chunk.toString(); });
    secondBridge.on('exit', (code) => {
      if (!settled) { settled = true; clearTimeout(timer); reject(new Error(`second bridge exited ${code}`)); }
    });
  });
  await page('Page.navigate', { url: secondReady.studio });
  await sleep(300);
  for (let attempt = 0; attempt < 50; attempt += 1) {
    if ((await evalPage('document.readyState')) === 'complete'
      && (await evalPage('location.origin')) === secondReady.origin) break;
    await sleep(100);
  }
  check('second-process-same-origin-studio', (await evalPage('location.origin')) === secondReady.origin);
  await replaceField('#studio-token', token);
  await replaceField('#studio-project', 'round26-skill');
  await click('#studio-connect');
  await waitLog('health ');
  await click('#studio-project-restore');
  const restoreLog = await waitLog('project-restore providers=', 40000);
  check('project-restore-rechecks-agent-admission', restoreLog.includes('agents=1') && restoreLog.includes('runs_restored=false'),
    restoreLog.slice(-260));
  const restoredAgent = await evalPage("window.__studioRestore?.agents?.[0] || null");
  evidence.restored_agent = restoredAgent;
  check('restored-agent-preserves-skill-catalog',
    restoredAgent && Array.isArray(restoredAgent.skill_catalog)
    && restoredAgent.skill_catalog.length === 1
    && restoredAgent.skill_catalog[0].startsWith('skill-'),
    JSON.stringify(restoredAgent));
  const restoredCanvasSkills = await evalPage("window.AfCanvas.currentDocument().skills?.length || 0");
  check('restored-canvas-preserves-skill-assets', restoredCanvasSkills === 1, `skills=${restoredCanvasSkills}`);
  await replaceField('#bridge-url', secondReady.origin);
  await replaceField('#bridge-token', token);
  await replaceField('#session-id', 'round26-restored-session');
  await replaceField('#run-id', 'round26-restored-run');
  await replaceField('#run-inputs', JSON.stringify({ [taskNode]: 'harbor log', [toneNode]: 'raw tide notes' }));
  await click('#bridge-connect');
  await sleep(250);
  await click('#session-create');
  await waitLog('round26-restored-session');
  await click('[data-op="run.prepare"]');
  await waitLog('"status": "prepared"', 20000);
  await click('[data-op="run.start"]');
  const restoredRunLog = await waitLog('"terminal": "succeeded"', 30000);
  check('restored-project-re-executes-to-succeeded', restoredRunLog.includes('"terminal": "succeeded"'), restoredRunLog.slice(-240));
  const restoredRunOutputs = await evalPage(`(async () => {
    return await StudioWorkspace.session('run.outputs', {
      session_id: 'round26-restored-session', run_id: 'round26-restored-run',
    }, true);
  })()`);
  evidence.restored_run_outputs = restoredRunOutputs;
  const normalizeRunOutputs = (value) => JSON.stringify((value.outputs || [])
    .map((row) => ({ node_id: row.node_id, value: row.value }))
    .sort((left, right) => left.node_id.localeCompare(right.node_id)));
  check('restored-project-execution-matches-original',
    normalizeRunOutputs(restoredRunOutputs) === normalizeRunOutputs(initialRunOutputs),
    normalizeRunOutputs(restoredRunOutputs));

  writeFileSync(join(logDir, "07-round26-chrome-scene-result.json"), JSON.stringify({
    scene: "round26-skill",
    checks: results,
    evidence,
    all_pass: results.every(([, ok]) => ok),
  }, null, 2));
} catch (error) {
  console.error(String(error && error.stack || error));
  results.push(["scene-exception", false, String(error && error.message || error)]);
  writeFileSync(join(logDir, "07-round26-chrome-scene-result.json"), JSON.stringify({
    scene: "round26-skill",
    checks: results,
    evidence,
    all_pass: false,
  }, null, 2));
  process.exitCode = 1;
} finally {
  try { pageWs && pageWs.close(); } catch {}
  try { browserWs && browserWs.close(); } catch {}
  if (chrome) { try { chrome.kill("SIGKILL"); } catch {} }
  try { bridge.kill("SIGKILL"); } catch {}
  if (secondBridge) { try { secondBridge.kill("SIGKILL"); } catch {} }
  await sleep(300);
  try { rmSync(work, { recursive: true, force: true }); } catch {}
}
const failed = results.filter(([, ok]) => !ok);
console.log(`ROUND26_CHROME_SCENE checks=${results.length} failed=${failed.length}`);
for (const [name, , detail] of failed) console.log(`FAILED ${name} ${detail}`);
