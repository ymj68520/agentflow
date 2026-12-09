#!/usr/bin node
/*
 * Real-browser pointer/keyboard verification for the visual workbench.
 *
 * Unlike headless-orchestration-browser.mjs (--dump-dom render checks), this
 * script drives the actual Google Chrome rendering engine through the Chrome
 * DevTools Protocol: every gesture is a sequence of real Input.dispatchMouseEvent
 * / Input.dispatchKeyEvent commands, i.e. the same input path a human mouse and
 * keyboard produce. Runtime.evaluate is used only to READ geometry and DOM
 * state; the graph is never mutated through JS. No npm package is installed —
 * Node 22's built-in WebSocket and fetch provide the CDP transport.
 *
 * Covered gestures:
 *   1. palette drag-create onto the canvas (real press/move/release sequence)
 *   2. node head drag-move with coordinate assertions
 *   3. output-port -> input-port drag-connect (temporary edge + drop connect)
 *   4. shift multi-select and keyboard Delete
 *   5. Ctrl+C / Ctrl+V duplication with fresh ids
 *   6. export to JSON and re-import through the real file input (open/save)
 *   7. property edit through real key events / Input.insertText
 *   8. undo/redo through real Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z and toolbar
 *      buttons, covering create/connect/delete/move/paste/clear and the
 *      redo-stack-clear and 60-entry cap rules
 *   9. module collapse/expand through real mouse clicks, with a read-only
 *      sealed-body preview and proof that view toggles never mutate the
 *      workflow document
 *  10. module internal editing: real-click body sub-canvas, real keyboard
 *      property edits, seal invalidation on apply, single-step undo,
 *      boundary-node delete protection, cancel discard and honest
 *      re-seal failure without a connected bridge
 *  11. unified asset library: one panel over component/harness/module/agent
 *      assets with real-click category filters, real-keyboard search and
 *      row-action node creation / module instantiation
 *  12. scratch nested control blocks: real shift-click multi-selection,
 *      wrap in sequence containers, nested wrapping, unwrap, undo and
 *      export/import round-trip, with fail-closed selection guards
 *  13. unified node settings: real keyboard edits of document budgets,
 *      adapter binding selects, tool_catalog allowlists and handle failure
 *      pins, with live validation and export/import round-trips
 *  14. unified execution timeline: run-record import aggregates
 *      Conversation/Action/Observation/Journal/budget entries, real-click
 *      filters, real-keyboard search and honest no-bridge pull failure
 *  15. local version snapshots: real keyboard note, create/list/restore,
 *      undoable restore and embedded-document export/import round-trip
 */
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync, rmSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import assert from "node:assert/strict";
import vm from "node:vm";

const here = dirname(fileURLToPath(import.meta.url));
const workDir = "/tmp/af-drag-browser";
mkdirSync(workDir, { recursive: true });
const profile = join(workDir, "profile");
rmSync(profile, { recursive: true, force: true });

const chromeBin = process.env.CHROME_BIN || "google-chrome";
const which = spawnSync("which", [chromeBin], { encoding: "utf8" });
if (which.status !== 0) {
  console.error(`chrome unavailable (${chromeBin}); real-browser drag verification skipped`);
  process.exit(2);
}

const chrome = spawn(
  chromeBin,
  [
    "--headless=new",
    "--no-sandbox",
    "--disable-gpu",
    "--window-size=1600,1000",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "about:blank",
  ],
  { stdio: ["ignore", "pipe", "pipe"] },
);

const results = [];
const check = (name, cond, detail = "") => {
  results.push([name, !!cond, detail]);
};

function waitForDevToolsUrl() {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error("timeout waiting for DevTools endpoint")),
      15000,
    );
    chrome.stderr.on("data", (chunk) => {
      const match = String(chunk).match(/ws:\/\/[^/\s]+\/devtools\/browser\/[a-f0-9-]+/);
      if (match) {
        clearTimeout(timer);
        resolve(match[0]);
      }
    });
  });
}

class Cdp {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.nextId = 1;
    this.pending = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve);
      this.ws.addEventListener("error", reject);
    });
    this.ws.addEventListener("message", (event) => {
      const msg = JSON.parse(event.data);
      if (msg.id && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(`${msg.method || "cdp"}: ${msg.error.message}`));
        else resolve(msg.result);
      }
    });
  }

  async send(method, params = {}) {
    await this.ready;
    const id = this.nextId++;
    const done = new Promise((resolve, reject) => this.pending.set(id, { resolve, reject }));
    this.ws.send(JSON.stringify({ id, method, params }));
    return done;
  }

  async eval(expression) {
    const result = await this.send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (result.exceptionDetails) {
      throw new Error(`page exception: ${result.exceptionDetails.text} ${
        result.exceptionDetails.exception?.description || ""}`);
    }
    return result.result.value;
  }

  async box(selector) {
    const rect = await this.eval(
      `(() => { const el = document.querySelector(${JSON.stringify(selector)});
        if (!el) return null; const r = el.getBoundingClientRect();
        return { x: r.x, y: r.y, width: r.width, height: r.height,
                 cx: r.x + r.width / 2, cy: r.y + r.height / 2 }; })()`,
    );
    assert.ok(rect, `missing element ${selector}`);
    return rect;
  }

  /* Scrolls an element into view like a human would before a click, then
   * returns its fresh viewport rect. Read-only geometry, never a graph
   * mutation; required where stacked panels overlap in the headless window. */
  async visibleBox(selector) {
    await this.eval(
      `(() => { const el = document.querySelector(${JSON.stringify(selector)});
        if (!el) throw new Error("missing element");
        el.scrollIntoView({ block: "center", inline: "center" }); return true; })()`,
    );
    return this.box(selector);
  }

  async mouse(type, x, y, modifiers = 0) {
    const buttons = type === "mousePressed" ? 1 : 0;
    await this.send("Input.dispatchMouseEvent", {
      type, x, y, modifiers, button: "left", buttons, clickCount: 1,
    });
  }

  async click(x, y, modifiers = 0) {
    await this.mouse("mouseMoved", x, y, modifiers);
    await this.mouse("mousePressed", x, y, modifiers);
    await this.mouse("mouseReleased", x, y, modifiers);
  }

  async drag(from, to, steps = 10) {
    await this.mouse("mouseMoved", from.x, from.y);
    await this.mouse("mousePressed", from.x, from.y);
    for (let i = 1; i <= steps; i += 1) {
      const x = from.x + ((to.x - from.x) * i) / steps;
      const y = from.y + ((to.y - from.y) * i) / steps;
      await this.mouse("mouseMoved", x, y);
    }
    await this.mouse("mouseReleased", to.x, to.y);
  }

  async key(key, code, vk, modifiers = 0) {
    await this.send("Input.dispatchKeyEvent", {
      type: "rawKeyDown", key, code, windowsVirtualKeyCode: vk, modifiers,
    });
    await this.send("Input.dispatchKeyEvent", {
      type: "keyUp", key, code, windowsVirtualKeyCode: vk, modifiers,
    });
  }

  /* Real shift-click with hit verification: re-issues genuine mouse events
   * (never a JS .click()) until the target element receives the press,
   * which keeps the suite deterministic under headless scroll changes. */
  async shiftClick(selector) {
    for (let attempt = 0; attempt < 3; attempt += 1) {
      const box = await this.visibleBox(selector);
      const before = await this.eval(
        `document.elementFromPoint(${box.cx}, ${box.cy})?.closest('.node')?.dataset.id || null`);
      await this.mouse("mouseMoved", box.cx, box.cy, 8);
      await this.mouse("mousePressed", box.cx, box.cy, 8);
      await this.mouse("mouseReleased", box.cx, box.cy, 8);
      const targetId = await this.eval(
        `document.querySelector(${JSON.stringify(selector)}).closest('.node').dataset.id`);
      const selected = await this.eval(
        `selectedIds.has(${JSON.stringify(targetId)}) || selectedId === ${JSON.stringify(targetId)}`);
      if (before === targetId && selected) return targetId;
    }
    throw new Error(`shift-click did not land on ${selector} after retries`);
  }
}

const nodeCount = () =>
  cdp.eval("document.querySelectorAll('#nodes .node').length");
const nodeIds = () =>
  cdp.eval("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id)");
const edgeCount = () =>
  cdp.eval("document.querySelectorAll('#edges .edge-hit').length");

let cdp;
try {
  const browserWs = await waitForDevToolsUrl();
  const port = new URL(browserWs).port;
  const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const page = targets.find((t) => t.type === "page");
  assert.ok(page, "no page target");
  cdp = new Cdp(page.webSocketDebuggerUrl);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("DOM.enable");

  await cdp.send("Page.navigate", { url: `file://${join(here, "index.html")}` });
  for (let i = 0; i < 50; i += 1) {
    if ((await cdp.eval("document.readyState")) === "complete") break;
    await new Promise((r) => setTimeout(r, 100));
  }
  assert.equal(await cdp.eval("document.readyState"), "complete");

  // --- T1: palette drag-create ------------------------------------------------
  const before = await nodeCount();
  const chip = await cdp.box('.chip[data-kind="agent"]');
  const canvas = await cdp.box("#canvas");
  const drop = { x: canvas.x + 360, y: canvas.y + 220 };
  await cdp.drag({ x: chip.cx, y: chip.cy }, drop);
  const afterT1 = await nodeCount();
  check("drag-create adds one node", afterT1 === before + 1,
    `${before} -> ${afterT1}`);
  const createdKind = await cdp.eval(
    "document.querySelector('#nodes .node.selected')?.dataset.id || ''",
  );
  check("drag-created node is selected", createdKind.startsWith("agent-"), createdKind);
  const createdPos = await cdp.box(`.node[data-id="${createdKind}"]`);
  check(
    "node lands near the drop point",
    Math.abs(createdPos.cx - drop.x) < 80 && Math.abs(createdPos.cy - drop.y) < 80,
    `node=(${createdPos.cx},${createdPos.cy}) drop=(${drop.x},${drop.y})`,
  );

  // --- T2: node head drag-move ------------------------------------------------
  const head = await cdp.box(`.node[data-id="${createdKind}"] .node-head`);
  const beforePos = await cdp.eval(
    `JSON.stringify(layout.get(${JSON.stringify(createdKind)}))`,
  );
  await cdp.drag(
    { x: head.cx, y: head.cy },
    { x: head.cx + 120, y: head.cy + 70 },
  );
  const afterPos = JSON.parse(await cdp.eval(
    `JSON.stringify(layout.get(${JSON.stringify(createdKind)}))`,
  ));
  const beforeXY = JSON.parse(beforePos);
  check(
    "head drag moves the node about 120/70",
    Math.abs(afterPos.x - beforeXY.x - 120) <= 2
      && Math.abs(afterPos.y - beforeXY.y - 70) <= 2,
    `${JSON.stringify(beforeXY)} -> ${JSON.stringify(afterPos)}`,
  );

  // --- T3: reset and build input+agent through drag-create --------------------
  await cdp.click(...Object.values(await cdp.box("#clear")).slice(4, 6));
  check("clear empties the canvas", (await nodeCount()) === 0);
  const inputChip = await cdp.box('.chip[data-kind="input"]');
  const agentChip = await cdp.box('.chip[data-kind="agent"]');
  await cdp.drag(
    { x: inputChip.cx, y: inputChip.cy },
    { x: canvas.x + 240, y: canvas.y + 160 },
  );
  await cdp.drag(
    { x: agentChip.cx, y: agentChip.cy },
    { x: canvas.x + 520, y: canvas.y + 160 },
  );
  check("two nodes created by drag", (await nodeCount()) === 2);
  const ids = await nodeIds();
  const inputId = ids.find((id) => id.startsWith("input-"));
  const agentId = ids.find((id) => id.startsWith("agent-"));
  assert.ok(inputId && agentId, `ids=${JSON.stringify(ids)}`);

  // --- T4: port drag-connect --------------------------------------------------
  const edgesBefore = await edgeCount();
  const outPort = await cdp.box(`.node[data-id="${inputId}"] .port.out`);
  const inPort = await cdp.box(`.node[data-id="${agentId}"] .port.in`);
  await cdp.drag({ x: outPort.cx, y: outPort.cy }, { x: inPort.cx, y: inPort.cy });
  const edgesAfter = await edgeCount();
  check("port drag adds exactly one edge", edgesAfter === edgesBefore + 1,
    `${edgesBefore} -> ${edgesAfter}`);
  const edgeJson = await cdp.eval(
    `JSON.stringify(state.edges.find((e) => e.from === ${JSON.stringify(inputId)}
      && e.to === ${JSON.stringify(agentId)}))`,
  );
  check("edge carries the real port binding", edgeJson !== "undefined", edgeJson);

  // --- T5: shift multi-select + keyboard delete -------------------------------
  // Click the node head: the node body center can overlap a port, whose click
  // is intentionally ignored by the selection handler.
  const first = await cdp.box(`.node[data-id="${inputId}"] .node-head`);
  const second = await cdp.box(`.node[data-id="${agentId}"] .node-head`);
  await cdp.click(first.cx, first.cy);
  await cdp.click(second.cx, second.cy, 8); // shift
  const selectedCount = await cdp.eval("document.querySelectorAll('.node.selected').length");
  check("shift click multi-selects two nodes", selectedCount === 2, `${selectedCount}`);
  await cdp.key("Delete", "Delete", 46);
  check("Delete removes the whole selection", (await nodeCount()) === 0);

  // --- T6: Ctrl+C / Ctrl+V duplication ----------------------------------------
  await cdp.click(...Object.values(await cdp.box("#load-example")).slice(4, 6));
  const exampleCount = await nodeCount();
  check("example loads six nodes", exampleCount === 6, `${exampleCount}`);
  const exampleIds = await nodeIds();
  const anyNode = await cdp.box(`.node[data-id="${exampleIds[0]}"] .node-head`);
  await cdp.click(anyNode.cx, anyNode.cy);
  await cdp.key("c", "KeyC", 67, 2);
  await cdp.key("v", "KeyV", 86, 2);
  const pastedCount = await nodeCount();
  check("Ctrl+C/V pastes one fresh node", pastedCount === exampleCount + 1,
    `${exampleCount} -> ${pastedCount}`);
  const pasteId = await cdp.eval(
    "document.querySelector('#nodes .node.selected')?.dataset.id || ''",
  );
  check("pasted node has a fresh id", !exampleIds.includes(pasteId), pasteId);

  // --- T7: export then re-import through the real file input ------------------
  await cdp.click(...Object.values(await cdp.box("#export")).slice(4, 6));
  const exported = await cdp.eval("document.getElementById('json-text').value");
  assert.ok(exported.includes("agentflow.workflow.experimental"));
  const exportedCount = await nodeCount();
  const savedPath = join(workDir, "roundtrip.workflow.json");
  writeFileSync(savedPath, exported);
  // The export dialog is modal; dismiss it before driving the toolbar.
  await cdp.click(...Object.values(await cdp.box("#json-close")).slice(4, 6));
  await cdp.click(...Object.values(await cdp.box("#clear")).slice(4, 6));
  assert.equal(await nodeCount(), 0);
  const root = await cdp.send("DOM.getDocument", { depth: -1 });
  const fileNode = await cdp.send("DOM.querySelector", {
    nodeId: root.root.nodeId,
    selector: "#import-file",
  });
  assert.ok(fileNode.nodeId, "file input node");
  await cdp.send("DOM.setFileInputFiles", {
    files: [savedPath],
    nodeId: fileNode.nodeId,
  });
  // The change event re-imports; give the synchronous handler a tick.
  await new Promise((r) => setTimeout(r, 200));
  check("re-import restores the saved workflow", (await nodeCount()) === exportedCount,
    `restored=${await nodeCount()} expected=${exportedCount}`);

  // --- T8: property edit through real key input -------------------------------
  const nameBox = await cdp.box("#workflow-name");
  await cdp.click(nameBox.cx, nameBox.cy);
  await cdp.key("a", "KeyA", 65, 2); // select all
  await cdp.key("Delete", "Delete", 46);
  await cdp.send("Input.insertText", { text: "renamed-by-real-keys" });
  const nameValue = await cdp.eval("document.getElementById('workflow-name').value");
  check("real keyboard edits the workflow name", nameValue === "renamed-by-real-keys",
    nameValue);

  // --- T10: module collapse/expand with view-only state ----------------------
  // Build the fixture with the production module primitive, then import it
  // through the real file input: no graph mutation is driven through JS.
  const moduleVm = { console, globalThis: undefined };
  moduleVm.globalThis = moduleVm;
  vm.createContext(moduleVm);
  vm.runInContext(readFileSync(join(here, "modules.js"), "utf8"), moduleVm);
  const AfModuleEditor = moduleVm.AfModuleEditor;
  const baseDoc = {
    format: "agentflow.workflow.experimental",
    format_version: 1,
    name: "collapse-fixture",
    root: "flow",
    nodes: [
      { id: "topic", kind: "input", name: "topic", value_type: "string" },
      { id: "flow", kind: "sequence", children: ["alpha", "beta"] },
      { id: "alpha", kind: "tool", component: "alpha-tool" },
      { id: "beta", kind: "tool", component: "beta-tool" },
    ],
    edges: [
      { from: "topic", from_port: "out", to: "alpha", to_port: "in" },
      { from: "alpha", from_port: "out", to: "beta", to_port: "in" },
    ],
    components: [
      { name: "alpha-tool", version: "sim-1", role: "tool", behavior: "prefix", prefix: "a",
        assembly_pin: "experimental-sim/alpha-tool@sim-1", support: "simulated" },
      { name: "beta-tool", version: "sim-1", role: "tool", behavior: "prefix", prefix: "b",
        assembly_pin: "experimental-sim/beta-tool@sim-1", support: "simulated" },
    ],
  };
  const built = AfModuleEditor.buildEncapsulation(baseDoc, ["alpha", "beta"], {
    id: "ab-module", version: "1.0.0", instanceId: "ab-inst",
  });
  const moduleFixture = join(workDir, "module-collapse.workflow.json");
  writeFileSync(moduleFixture, JSON.stringify(built.document, null, 2));
  const modRoot = await cdp.send("DOM.getDocument", { depth: -1 });
  const modFile = await cdp.send("DOM.querySelector", {
    nodeId: modRoot.root.nodeId,
    selector: "#import-file",
  });
  await cdp.send("DOM.setFileInputFiles", {
    files: [moduleFixture],
    nodeId: modFile.nodeId,
  });
  await new Promise((r) => setTimeout(r, 200));
  check("module instance imported",
    (await cdp.eval("document.querySelectorAll('.node.module-node').length")) === 1);
  const toggleSelector = '.node[data-id="ab-inst"] .module-toggle';
  const bodySelector = '.node[data-id="ab-inst"] .module-body';
  check("module starts expanded with its sealed body",
    (await cdp.eval(`!!document.querySelector(${JSON.stringify(bodySelector)})`)) === true
      && (await cdp.eval(`document.querySelector(${JSON.stringify(toggleSelector)}).textContent`)) === "−");
  const bodyText = await cdp.eval(`document.querySelector(${JSON.stringify(bodySelector)}).textContent`);
  check("expanded body lists the encapsulated nodes",
    bodyText.includes("alpha") && bodyText.includes("beta"), bodyText);

  // The export before toggling is the baseline for the no-mutation guarantee.
  await cdp.click(...Object.values(await cdp.box("#export")).slice(4, 6));
  const exportBefore = await cdp.eval("document.getElementById('json-text').value");
  await cdp.click(...Object.values(await cdp.box("#json-close")).slice(4, 6));

  const toggleBox = await cdp.box(toggleSelector);
  await cdp.click(toggleBox.cx, toggleBox.cy);
  check("real click collapses the module body",
    (await cdp.eval(`!!document.querySelector(${JSON.stringify(bodySelector)})`)) === false
      && (await cdp.eval(`document.querySelector(${JSON.stringify(toggleSelector)}).textContent`)) === "+");
  await cdp.click(toggleBox.cx, toggleBox.cy);
  check("second click expands it again",
    (await cdp.eval(`!!document.querySelector(${JSON.stringify(bodySelector)})`)) === true);

  await cdp.click(...Object.values(await cdp.box("#export")).slice(4, 6));
  const exportAfter = await cdp.eval("document.getElementById('json-text').value");
  await cdp.click(...Object.values(await cdp.box("#json-close")).slice(4, 6));
  check("collapse toggles never mutate the workflow document",
    exportBefore === exportAfter);

  // --- T11: module internal editing with seal invalidation -------------------
  // A sealed fixture: the production attachSealedDigest primitive binds a
  // 64-hex digest to definition and instance before the real file import.
  const testDigest = "a".repeat(64);
  const sealedFixtureDoc = AfModuleEditor.attachSealedDigest(
    built.document, "ab-module", "1.0.0", testDigest,
  );
  const sealedFixturePath = join(workDir, "module-sealed.workflow.json");
  writeFileSync(sealedFixturePath, JSON.stringify(sealedFixtureDoc, null, 2));
  const sealRoot = await cdp.send("DOM.getDocument", { depth: -1 });
  const sealFile = await cdp.send("DOM.querySelector", {
    nodeId: sealRoot.root.nodeId,
    selector: "#import-file",
  });
  await cdp.send("DOM.setFileInputFiles", {
    files: [sealedFixturePath],
    nodeId: sealFile.nodeId,
  });
  await new Promise((r) => setTimeout(r, 200));
  check("sealed module fixture imported",
    (await cdp.eval("document.querySelector('#asset-library').textContent")).includes("sealed"));

  // T11.1 real click enters body sub-canvas mode with a visible breadcrumb.
  const editBtn = ".node[data-id=\"ab-inst\"] .module-edit";
  const editBox = await cdp.box(editBtn);
  await cdp.click(editBox.cx, editBox.cy);
  await new Promise((r) => setTimeout(r, 100));
  const barHidden = await cdp.eval("document.getElementById('module-edit-bar').hidden");
  check("edit click opens the body sub-canvas breadcrumb", barHidden === false);
  const bodyIds = await cdp.eval("[...document.querySelectorAll('#nodes .node')].map((n) => n.dataset.id)");
  check("canvas shows body nodes including the boundary and control root",
    bodyIds.includes("boundary-in-1") && bodyIds.includes("mod-root"),
    JSON.stringify(bodyIds));
  check("module instance leaves the canvas while editing",
    !(await nodeIds()).includes("ab-inst"));

  // T11.2 real keyboard property edit on a boundary input's default field.
  const boundaryHead = await cdp.box('.node[data-id="boundary-in-1"] .node-head');
  await cdp.click(boundaryHead.cx, boundaryHead.cy);
  const defaultInput = await cdp.visibleBox('#properties input[data-k="default"]');
  await cdp.click(defaultInput.cx, defaultInput.cy);
  await cdp.key("a", "KeyA", 65, 2);
  await cdp.key("Delete", "Delete", 46);
  await cdp.send("Input.insertText", { text: "harbour" });
  // A real click on the neutral canvas header blurs the field and fires the
  // change handler without Tab's focus-walk scrolling other panels.
  const headBox = await cdp.box(".canvas-head");
  await cdp.click(headBox.cx, headBox.cy);
  check("body property edit is committed in the sub-document",
    (await cdp.eval("state.nodes.find((n) => n.id === 'boundary-in-1').default")) === "harbour");

  // T11.3 apply invalidates every seal and returns to the parent graph.
  const applyBox = await cdp.box("#module-edit-apply");
  await cdp.click(applyBox.cx, applyBox.cy);
  await new Promise((r) => setTimeout(r, 100));
  check("apply returns to the parent canvas",
    (await nodeIds()).includes("ab-inst")
      && (await cdp.eval("document.getElementById('module-edit-bar').hidden")) === true);
  const sealsAfterApply = await cdp.eval(
    "JSON.stringify({def: state.modules[0].digest, inst: state.nodes.find((n) => n.id === 'ab-inst').digest})",
  );
  check("apply clears the seal on definition and instance", sealsAfterApply === JSON.stringify({ def: "", inst: "" }),
    sealsAfterApply);
  const diagText = await cdp.eval("document.getElementById('diagnostics').textContent");
  check("precheck reports module_unsealed after the body edit", diagText.includes("module_unsealed"),
    diagText.slice(0, 120));

  // T11.4 the whole body edit is one undoable top-level transaction.
  await cdp.key("z", "KeyZ", 90, 2);
  const sealsAfterUndo = await cdp.eval(
    "JSON.stringify({def: state.modules[0].digest, inst: state.nodes.find((n) => n.id === 'ab-inst').digest})",
  );
  check("Ctrl+Z restores the sealed document in one step",
    sealsAfterUndo === JSON.stringify({ def: testDigest, inst: testDigest }), sealsAfterUndo);

  // T11.5 re-enter: boundary node deletion is blocked by the real Delete key.
  await cdp.click((await cdp.box(editBtn)).cx, (await cdp.box(editBtn)).cy);
  await new Promise((r) => setTimeout(r, 100));
  const boundaryNode = '.node[data-id="boundary-in-1"] .node-head';
  const bBox = await cdp.box(boundaryNode);
  await cdp.click(bBox.cx, bBox.cy);
  await cdp.key("Delete", "Delete", 46);
  check("boundary port node survives a real Delete gesture",
    (await cdp.eval("!!document.querySelector('.node[data-id=\"boundary-in-1\"]')")) === true);
  check("boundary protection diagnostic is shown",
    (await cdp.eval("document.getElementById('diagnostics').textContent")).includes("boundary_protected"));

  // T11.6 cancel discards every body edit and restores the parent view.
  const cancelBox = await cdp.box("#module-edit-cancel");
  await cdp.click(cancelBox.cx, cancelBox.cy);
  check("cancel restores the parent canvas without a seal change",
    (await nodeIds()).includes("ab-inst")
      && (await cdp.eval("state.modules[0].digest")) === testDigest
      && (await cdp.eval("document.getElementById('module-edit-bar').hidden")) === true);

  // T11.7 re-seal without a connected bridge fails honestly (no invented digest).
  await cdp.click((await cdp.box(editBtn)).cx, (await cdp.box(editBtn)).cy);
  await new Promise((r) => setTimeout(r, 100));
  await cdp.click((await cdp.box("#module-edit-apply")).cx, (await cdp.box("#module-edit-apply")).cy);
  await new Promise((r) => setTimeout(r, 100));
  const resealBtn = await cdp.visibleBox(".asset-reseal:not([disabled])");
  await cdp.click(resealBtn.cx, resealBtn.cy);
  await new Promise((r) => setTimeout(r, 100));
  check("re-seal without a bridge reports module_seal_failed instead of inventing a digest",
    (await cdp.eval("document.getElementById('diagnostics').textContent")).includes("module_seal_failed"));
  check("digest stays empty after the failed seal",
    (await cdp.eval("state.modules[0].digest")) === "");

  // --- T12: unified asset library (goal §7.1) --------------------------------
  // Deterministic baseline: the bundled example has 2 agent-role components,
  // 1 tool-role component, no modules.
  await cdp.click(...Object.values(await cdp.box("#load-example")).slice(4, 6));
  const assetRows = () => cdp.eval("document.querySelectorAll('#asset-library .asset-row').length");
  const activeFilter = () => cdp.eval(
    "document.querySelector('.asset-filter.active')?.dataset.assetFilter || ''");
  const expectedAgents = await cdp.eval(
    "state.components.filter((c) => c.role === 'agent').length");
  const expectedComponents = await cdp.eval(
    "state.components.filter((c) => c.role === 'tool').length");
  const expectedAll = expectedAgents + expectedComponents + 5;
  const allFilter = await cdp.visibleBox(".asset-filter[data-asset-filter='all']");
  await cdp.click(allFilter.cx, allFilter.cy);
  check("unified panel aggregates every asset class",
    (await assetRows()) === expectedAll, `${await assetRows()}`);

  // T12.2 real clicks drive the category filters. The palette scrolls, so
  // each chip is scrolled into view like a human would before clicking.
  for (const [category, expected] of [
    ["harness", 5],
    ["agent", expectedAgents],
    ["component", expectedComponents],
    ["module", 0],
  ]) {
    const box = await cdp.visibleBox(`.asset-filter[data-asset-filter='${category}']`);
    await cdp.click(box.cx, box.cy);
    check(`filter ${category} shows ${expected} row(s)`, (await assetRows()) === expected);
    check(`active chip follows the ${category} filter`, (await activeFilter()) === category);
  }
  check("empty category shows the muted placeholder",
    (await cdp.eval("document.querySelector('#asset-library .muted') !== null")) === true);
  const allFilterAgain = await cdp.visibleBox(".asset-filter[data-asset-filter='all']");
  await cdp.click(allFilterAgain.cx, allFilterAgain.cy);
  check("all filter restores the full list", (await assetRows()) === expectedAll);

  // T12.3 real keyboard search narrows and restores the list.
  const searchBox = await cdp.visibleBox("#asset-search");
  await cdp.click(searchBox.cx, searchBox.cy);
  await cdp.send("Input.insertText", { text: "research" });
  check("free-text search narrows to the matching assets",
    (await assetRows()) >= 1 && (await assetRows()) < expectedAll);
  check("search matches the research-agent row",
    (await cdp.eval("document.querySelector('#asset-library .asset-row')?.dataset.assetId || ''"))
      === "agent:research-agent");
  await cdp.send("Input.insertText", { text: "zzz" });
  check("a query with no matches shows zero rows", (await assetRows()) === 0);
  await cdp.key("a", "KeyA", 65, 2);
  await cdp.key("Delete", "Delete", 46);
  check("clearing the search restores all rows", (await assetRows()) === expectedAll);

  // T12.4 a real row-action click creates a node already bound to the asset.
  const nodesBefore = await nodeCount();
  const addNodeBtn = ".asset-add-node[data-component='source-lookup']";
  const addBox = await cdp.visibleBox(addNodeBtn);
  await cdp.click(addBox.cx, addBox.cy);
  check("asset row action adds one canvas node", (await nodeCount()) === nodesBefore + 1);
  check("the new node is bound to the chosen component",
    (await cdp.eval("state.nodes[state.nodes.length - 1].component")) === "source-lookup"
      && (await cdp.eval("state.nodes[state.nodes.length - 1].kind")) === "tool");

  // T12.5 module assets surface seal status and instantiate from the same panel.
  const moduleFixture2 = join(workDir, "asset-module.workflow.json");
  writeFileSync(moduleFixture2, JSON.stringify(sealedFixtureDoc, null, 2));
  const assetRoot = await cdp.send("DOM.getDocument", { depth: -1 });
  const assetFile = await cdp.send("DOM.querySelector", {
    nodeId: assetRoot.root.nodeId,
    selector: "#import-file",
  });
  await cdp.send("DOM.setFileInputFiles", { files: [moduleFixture2], nodeId: assetFile.nodeId });
  await new Promise((r) => setTimeout(r, 200));
  const moduleFilter = await cdp.visibleBox(".asset-filter[data-asset-filter='module']");
  await cdp.click(moduleFilter.cx, moduleFilter.cy);
  check("module category lists the sealed module asset",
    (await assetRows()) === 1
      && (await cdp.eval("document.querySelector('#asset-library').textContent")).includes("sealed"));
  const moduleNodesBefore = await nodeCount();
  const instanceBtn = await cdp.visibleBox(".asset-add-instance");
  await cdp.click(instanceBtn.cx, instanceBtn.cy);
  check("module row action instantiates through addModuleInstance",
    (await nodeCount()) === moduleNodesBefore + 1);
  check("the instantiated node is a module instance",
    (await cdp.eval("state.nodes[state.nodes.length - 1].kind")) === "module");
  await cdp.click(allFilter.cx, allFilter.cy);

  // --- T9: undo / redo through real keyboard and toolbar buttons -------------
  const ctrlZ = () => cdp.key("z", "KeyZ", 90, 2);
  const ctrlY = () => cdp.key("y", "KeyY", 89, 2);
  const ctrlShiftZ = () => cdp.key("Z", "KeyZ", 90, 10); // ctrl(2) + shift(8)
  const undoDisabled = () => cdp.eval("document.getElementById('undo').disabled");
  const redoDisabled = () => cdp.eval("document.getElementById('redo').disabled");

  // Deterministic baseline: clear, then input+agent created by drag, one edge.
  // Re-measure geometry: earlier sections (and layout changes) may have moved
  // the palette and canvas since the script-wide boxes were captured.
  await cdp.click(...Object.values(await cdp.box("#clear")).slice(4, 6));
  assert.equal(await nodeCount(), 0);
  // Measure after Clear: its layout/panel reset can move the scrollable
  // palette, so pre-Clear chip coordinates are not valid drag origins.
  async function dragT9(kind, x, y) {
    const chip = await cdp.visibleBox(`.chip[data-kind="${kind}"]`);
    const canvas = await cdp.box("#canvas");
    await cdp.drag(
      { x: chip.cx, y: chip.cy },
      { x: canvas.x + x, y: canvas.y + y },
    );
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  await dragT9("input", 240, 200);
  await dragT9("agent", 520, 200);
  const baseIds = await nodeIds();
  const uId = baseIds.find((id) => id.startsWith("input-"));
  const aId = baseIds.find((id) => id.startsWith("agent-"));
  assert.ok(uId && aId, `base ids=${JSON.stringify(baseIds)}`);
  const uPort = await cdp.box(`.node[data-id="${uId}"] .port.out`);
  const aPort = await cdp.box(`.node[data-id="${aId}"] .port.in`);
  await cdp.drag({ x: uPort.cx, y: uPort.cy }, { x: aPort.cx, y: aPort.cy });
  assert.equal(await edgeCount(), 1);
  check("history armed after real edits", (await undoDisabled()) === false);

  // T9.1 undo the connect, then both creates, in exact reverse order.
  await ctrlZ();
  check("Ctrl+Z removes the last edge", (await edgeCount()) === 0);
  await ctrlZ();
  let left = await nodeIds();
  check("Ctrl+Z removes the agent node", (await nodeCount()) === 1 && left[0] === uId,
    JSON.stringify(left));
  await ctrlZ();
  check("Ctrl+Z removes the input node", (await nodeCount()) === 0);

  // T9.2 redo restores nodes, geometry and the edge with the original ids.
  await ctrlY();
  await ctrlY();
  await ctrlY();
  check("Ctrl+Y x3 restores both nodes", (await nodeCount()) === 2
    && JSON.stringify((await nodeIds()).sort()) === JSON.stringify(baseIds.sort()));
  check("Ctrl+Y restores the edge", (await edgeCount()) === 1);
  check("redo exhausted disables redo", (await redoDisabled()) === true
    && (await undoDisabled()) === false);
  const edgesBeforeNoop = await edgeCount();
  await ctrlY();
  check("Ctrl+Y with empty redo stack is a no-op", (await edgeCount()) === edgesBeforeNoop);

  // T9.3 Ctrl+Shift+Z is the alternate redo shortcut.
  await ctrlZ();
  check("Ctrl+Z again removes the edge", (await edgeCount()) === 0);
  await ctrlShiftZ();
  check("Ctrl+Shift+Z redoes the edge", (await edgeCount()) === 1);

  // T9.4 keyboard delete is one undoable transaction, edge included.
  const aHead = await cdp.box(`.node[data-id="${aId}"] .node-head`);
  await cdp.click(aHead.cx, aHead.cy);
  await cdp.key("Delete", "Delete", 46);
  check("Delete removes the node and its edge", (await nodeCount()) === 1
    && (await edgeCount()) === 0);
  await ctrlZ();
  check("Ctrl+Z restores the deleted node and edge", (await nodeCount()) === 2
    && (await edgeCount()) === 1);

  // T9.5 a head drag is undoable and restores the exact drop coordinates.
  const moveHead = await cdp.box(`.node[data-id="${aId}"] .node-head`);
  const posBefore = JSON.parse(await cdp.eval(
    `JSON.stringify(layout.get(${JSON.stringify(aId)}))`,
  ));
  await cdp.drag(
    { x: moveHead.cx, y: moveHead.cy },
    { x: moveHead.cx + 100, y: moveHead.cy + 60 },
  );
  const posDragged = JSON.parse(await cdp.eval(
    `JSON.stringify(layout.get(${JSON.stringify(aId)}))`,
  ));
  check("drag really moved the node",
    Math.abs(posDragged.x - posBefore.x - 100) <= 2
      && Math.abs(posDragged.y - posBefore.y - 60) <= 2);
  await ctrlZ();
  const posRestored = JSON.parse(await cdp.eval(
    `JSON.stringify(layout.get(${JSON.stringify(aId)}))`,
  ));
  check("Ctrl+Z restores the exact pre-drag position",
    posRestored.x === posBefore.x && posRestored.y === posBefore.y,
    `${JSON.stringify(posBefore)} -> ${JSON.stringify(posRestored)}`);

  // T9.6 a fresh edit clears the redo stack (no duplicate-id redo hazard).
  check("redo available before the new edit", (await redoDisabled()) === false);
  const chipBox = await cdp.box('.chip[data-kind="input"]');
  await cdp.click(chipBox.cx, chipBox.cy); // real palette click creates a node
  check("new edit clears the redo stack", (await redoDisabled()) === true);
  const countBeforeNoop = await nodeCount();
  await ctrlY();
  check("Ctrl+Y after a new edit is a no-op", (await nodeCount()) === countBeforeNoop);

  // T9.7 paste is one undoable transaction.
  const newest = (await nodeIds()).slice(-1)[0];
  const newestHead = await cdp.box(`.node[data-id="${newest}"] .node-head`);
  await cdp.click(newestHead.cx, newestHead.cy);
  await cdp.key("c", "KeyC", 67, 2);
  await cdp.key("v", "KeyV", 86, 2);
  const t9PastedCount = await nodeCount();
  check("Ctrl+C/V adds one node", t9PastedCount === countBeforeNoop + 1);
  await ctrlZ();
  check("Ctrl+Z removes the pasted node", (await nodeCount()) === countBeforeNoop);

  // T9.8 clear is undoable and the toolbar buttons drive the same history.
  await cdp.click(...Object.values(await cdp.box("#clear")).slice(4, 6));
  check("clear empties the canvas", (await nodeCount()) === 0);
  await ctrlZ();
  const restoredCount = await nodeCount();
  check("Ctrl+Z restores the cleared canvas", restoredCount === countBeforeNoop);
  const undoBtn = await cdp.box("#undo");
  const redoBtn = await cdp.box("#redo");
  await cdp.click(undoBtn.cx, undoBtn.cy);
  check("toolbar undo removes one node", (await nodeCount()) === restoredCount - 1);
  await cdp.click(redoBtn.cx, redoBtn.cy);
  check("toolbar redo restores it", (await nodeCount()) === restoredCount);

  // T9.9 the history keeps at most 60 entries.
  for (let i = 0; i < 62; i += 1) {
    const box = await cdp.box('.chip[data-kind="output"]');
    await cdp.click(box.cx, box.cy);
  }
  const stackDepth = await cdp.eval("editorHistory.undoStack.length");
  check("undo stack is capped at 60 entries", stackDepth === 60, `${stackDepth}`);

  // --- T13: scratch nested control blocks (goal §7.5) ------------------------
  // Fresh example document; nothing is selected right after the import.
  await cdp.click(...Object.values(await cdp.box("#load-example")).slice(4, 6));
  const scratchBaseCount = await nodeCount();
  check("example baseline loaded for scratch", scratchBaseCount >= 6);

  // T13.1 wrapping with an empty selection fails honestly.
  const wrapBtn = await cdp.visibleBox("#scratch-wrap");
  await cdp.click(wrapBtn.cx, wrapBtn.cy);
  check("empty-selection scratch wrap is rejected",
    (await cdp.eval("document.getElementById('diagnostics').textContent")).includes("selection_empty"));

  // T13.2 real shift-clicks multi-select two siblings, then wrap them.
  const lookupHead = await cdp.visibleBox('.node[data-id="lookup"] .node-head');
  await cdp.click(lookupHead.cx, lookupHead.cy);
  await cdp.shiftClick('.node[data-id="writer"] .node-head');
  check("shift click grows the selection",
    (await cdp.eval("selectedIds.size")) === 2);
  const wrapBtn2 = await cdp.visibleBox("#scratch-wrap");
  await cdp.click(wrapBtn2.cx, wrapBtn2.cy);
  const wrapperId = await cdp.eval("state.nodes[state.nodes.length - 1].id");
  check("scratch wrap adds one sequence container",
    (await nodeCount()) === scratchBaseCount + 1
      && (await cdp.eval(`state.nodes.find((n) => n.id === ${JSON.stringify(wrapperId)}).kind`)) === "sequence");
  check("the wrapper holds the two selected nodes",
    JSON.stringify(await cdp.eval(`state.nodes.find((n) => n.id === ${JSON.stringify(wrapperId)}).children`))
      === JSON.stringify(["lookup", "writer"]));
  check("the parent sequence now references the wrapper",
    (await cdp.eval("state.nodes.find((n) => n.id === 'flow').children.join(',')"))
      === `research,${wrapperId}`);
  check("the existing precheck stays clean after wrapping",
    !(await cdp.eval("document.getElementById('diagnostics').textContent")).includes("["));

  // T13.3 the wrapper is a normal node: the inspector shows its children.
  const wrapperHead = await cdp.visibleBox(`.node[data-id="${wrapperId}"] .node-head`);
  await cdp.click(wrapperHead.cx, wrapperHead.cy);
  const inspectorText = await cdp.eval("document.getElementById('properties').textContent");
  check("inspector renders the wrapper children",
    inspectorText.includes("lookup") && inspectorText.includes("writer"));

  // T13.4 the wrap is one undoable transaction.
  await ctrlZ();
  check("Ctrl+Z removes the scratch wrapper in one step",
    (await nodeCount()) === scratchBaseCount
      && (await cdp.eval("state.nodes.find((n) => n.id === 'flow').children.join(',')"))
        === "research,lookup,writer");
  // Re-select the siblings (undo restores the document, not the selection)
  // and re-wrap for the nesting/unwrap steps.
  const lookupHead2 = await cdp.visibleBox('.node[data-id="lookup"] .node-head');
  await cdp.click(lookupHead2.cx, lookupHead2.cy);
  await cdp.shiftClick('.node[data-id="writer"] .node-head');
  const wrapBtnFresh = await cdp.visibleBox("#scratch-wrap");
  await cdp.click(wrapBtnFresh.cx, wrapBtnFresh.cy);
  const wrapperId2 = await cdp.eval("state.nodes[state.nodes.length - 1].id");
  check("re-wrap after undo recreates a container",
    (await nodeCount()) === scratchBaseCount + 1
      && (await cdp.eval(`state.nodes.find((n) => n.id === ${JSON.stringify(wrapperId2)}).kind`)) === "sequence");
  check("the recreated wrapper is selected",
    (await cdp.eval("selectedId")) === wrapperId2);

  // T13.5 nested wrap: select the closed subtree of both remaining branches.
  const researchHead = await cdp.visibleBox('.node[data-id="research"] .node-head');
  await cdp.click(researchHead.cx, researchHead.cy);
  for (const id of [wrapperId2, "lookup", "writer"]) {
    await cdp.shiftClick(`.node[data-id="${id}"] .node-head`);
  }
  check("closed subtree is multi-selected", (await cdp.eval("selectedIds.size")) === 4);
  const nestWrapBtn = await cdp.visibleBox("#scratch-wrap");
  await cdp.click(nestWrapBtn.cx, nestWrapBtn.cy);
  const outerId = await cdp.eval("state.nodes[state.nodes.length - 1].id");
  check("a second wrap nests the first container",
    JSON.stringify(await cdp.eval(`state.nodes.find((n) => n.id === ${JSON.stringify(outerId)}).children`))
      === JSON.stringify(["research", wrapperId2])
      && (await cdp.eval("state.nodes.find((n) => n.id === 'flow').children.join(',')")) === outerId);

  // T13.6 unwrap flattens the outer container back into the parent.
  const outerHead = await cdp.visibleBox(`.node[data-id="${outerId}"] .node-head`);
  await cdp.click(outerHead.cx, outerHead.cy);
  const unwrapBtn = await cdp.visibleBox("#scratch-unwrap");
  await cdp.click(unwrapBtn.cx, unwrapBtn.cy);
  check("scratch unwrap removes the outer container",
    (await nodeCount()) === scratchBaseCount + 1
      && (await cdp.eval("state.nodes.find((n) => n.id === 'flow').children.join(',')"))
        === `research,${wrapperId2}`);
  // Unwrapping a non-sequence selection is rejected.
  const researchHead2 = await cdp.visibleBox('.node[data-id="research"] .node-head');
  await cdp.click(researchHead2.cx, researchHead2.cy);
  const unwrapBtn2 = await cdp.visibleBox("#scratch-unwrap");
  await cdp.click(unwrapBtn2.cx, unwrapBtn2.cy);
  check("unwrap requires one sequence selection",
    (await cdp.eval("document.getElementById('diagnostics').textContent")).includes("scratch_unwrap_rejected"));

  // T13.7 the wrapped graph survives export/import through the real file input.
  await cdp.click(...Object.values(await cdp.box("#export")).slice(4, 6));
  const scratchJson = await cdp.eval("document.getElementById('json-text').value");
  await cdp.click(...Object.values(await cdp.box("#json-close")).slice(4, 6));
  const scratchFile = join(workDir, "scratch-wrapped.workflow.json");
  writeFileSync(scratchFile, scratchJson);
  const scratchRoot = await cdp.send("DOM.getDocument", { depth: -1 });
  const scratchInput = await cdp.send("DOM.querySelector", {
    nodeId: scratchRoot.root.nodeId,
    selector: "#import-file",
  });
  await cdp.send("DOM.setFileInputFiles", { files: [scratchFile], nodeId: scratchInput.nodeId });
  await new Promise((r) => setTimeout(r, 200));
  check("the scratch wrapper round-trips through export/import",
    (await cdp.eval(`state.nodes.some((n) => n.id === ${JSON.stringify(wrapperId2)} && n.kind === 'sequence')`)) === true
      && (await nodeCount()) === exampleCount + 1);

  // --- T14: unified node settings (goal §7.7) --------------------------------
  await cdp.click(...Object.values(await cdp.box("#load-example")).slice(4, 6));
  await new Promise((r) => setTimeout(r, 100));

  // T14.1 document-level budgets editable with no node selected.
  check("budget card renders without a selection",
    (await cdp.eval("document.querySelectorAll('#properties [data-budget]').length")) === 8);
  const toolBudget = await cdp.visibleBox('[data-budget="tool_calls"]');
  await cdp.click(toolBudget.cx, toolBudget.cy);
  await cdp.key("a", "KeyA", 65, 2);
  await cdp.key("Delete", "Delete", 46);
  await cdp.send("Input.insertText", { text: "6" });
  const propsTitle = await cdp.box("#properties h4");
  await cdp.click(propsTitle.cx, propsTitle.cy); // blur → change event
  check("a valid budget value is committed to the document",
    (await cdp.eval("state.budgets.tool_calls")) === 6);
  check("the precheck stays clean with a valid budget",
    !(await cdp.eval("document.getElementById('diagnostics').textContent")).includes("budget_rejected"));
  const modelBudget = await cdp.visibleBox('[data-budget="model_calls"]');
  await cdp.click(modelBudget.cx, modelBudget.cy);
  await cdp.send("Input.insertText", { text: "abc" });
  await cdp.click(propsTitle.cx, propsTitle.cy);
  check("a non-integer budget is rejected and not committed",
    (await cdp.eval("document.getElementById('diagnostics').textContent")).includes("budget_rejected")
      && (await cdp.eval("state.budgets.model_calls === undefined")) === true
      && (await cdp.eval("!!document.querySelector('.settings-input-bad')")) === true);
  // Clearing the bad input restores a clean precheck.
  const modelBudget2 = await cdp.visibleBox('[data-budget="model_calls"]');
  await cdp.click(modelBudget2.cx, modelBudget2.cy);
  await cdp.key("a", "KeyA", 65, 2);
  await cdp.key("Delete", "Delete", 46);
  await cdp.click(propsTitle.cx, propsTitle.cy);

  // T14.2 adapter binding fields on a selected agent node.
  const agentHead = await cdp.visibleBox('.node[data-id="research"] .node-head');
  await cdp.click(agentHead.cx, agentHead.cy);
  const behaviorSelect = await cdp.visibleBox('[data-adapter="behavior"]');
  check("adapter section renders for the bound component",
    (await cdp.eval("document.querySelectorAll('[data-adapter]').length")) >= 5
      && (await cdp.eval("!!document.querySelector('[data-tool-catalog]')")) === true);
  const beforeBehavior = await cdp.eval(
    "state.components.find((c) => c.name === 'research-agent').behavior");
  await cdp.click(behaviorSelect.cx, behaviorSelect.cy);
  // Headless native selects accept arrow navigation + Enter as real input.
  await cdp.key("ArrowDown", "ArrowDown", 40);
  await cdp.key("Enter", "Enter", 13);
  await new Promise((r) => setTimeout(r, 50));
  check("adapter behavior changes through the real select control",
    (await cdp.eval("state.components.find((c) => c.name === 'research-agent').behavior"))
      !== beforeBehavior);

  // T14.3 tool catalog editor updates the component allowlist.
  const catalogArea = await cdp.visibleBox('[data-tool-catalog="research-agent"]');
  await cdp.click(catalogArea.cx, catalogArea.cy);
  await cdp.key("a", "KeyA", 65, 2);
  await cdp.key("Delete", "Delete", 46);
  await cdp.send("Input.insertText", { text: "search, lookup, search" });
  await cdp.click(propsTitle.cx, propsTitle.cy);
  check("tool catalog is trimmed and de-duplicated on the component",
    JSON.stringify(await cdp.eval(
      "state.components.find((c) => c.name === 'research-agent').tool_catalog"))
      === JSON.stringify(["search", "lookup"]));

  // T14.4 settings survive an export/import round-trip through a real file.
  await cdp.click(...Object.values(await cdp.box("#export")).slice(4, 6));
  const settingsJson = await cdp.eval("document.getElementById('json-text').value");
  const parsed = JSON.parse(settingsJson);
  check("exported document carries the edited budgets and tool catalog",
    parsed.budgets.tool_calls === 6
      && JSON.stringify(parsed.components.find((c) => c.name === "research-agent").tool_catalog)
        === JSON.stringify(["search", "lookup"]));
  await cdp.click(...Object.values(await cdp.box("#json-close")).slice(4, 6));
  const settingsFile = join(workDir, "node-settings.workflow.json");
  writeFileSync(settingsFile, settingsJson);
  const settingsRoot = await cdp.send("DOM.getDocument", { depth: -1 });
  const settingsInput = await cdp.send("DOM.querySelector", {
    nodeId: settingsRoot.root.nodeId,
    selector: "#import-file",
  });
  await cdp.send("DOM.setFileInputFiles", { files: [settingsFile], nodeId: settingsInput.nodeId });
  await new Promise((r) => setTimeout(r, 200));
  check("imported document restores the settings edits",
    (await cdp.eval("state.budgets.tool_calls")) === 6
      && JSON.stringify(await cdp.eval(
        "state.components.find((c) => c.name === 'research-agent').tool_catalog"))
        === JSON.stringify(["search", "lookup"]));

  // T14.5 failure pin validation on a real handle node (real file import).
  const handleFixture = {
    format: "agentflow.workflow.experimental",
    format_version: 1,
    name: "handle-settings",
    root: "h1",
    nodes: [
      { id: "topic", kind: "input", name: "topic", value_type: "string" },
      { id: "a1", kind: "tool", component: "echo-tool" },
      { id: "a2", kind: "tool", component: "echo-tool" },
      {
        id: "h1", kind: "handle", child: "a1", handler: "a2",
        failure: {
          specification_id: "agentflow.test.semantic@1",
          type_name: "User",
          digest_hex: "a".repeat(64),
        },
      },
    ],
    edges: [{ from: "topic", from_port: "out", to: "a1", to_port: "in" }],
    components: [{
      name: "echo-tool", version: "sim-1", role: "tool", behavior: "echo",
      assembly_pin: "experimental-sim/echo-tool@sim-1", support: "simulated",
    }],
  };
  const handlePath = join(workDir, "handle-settings.workflow.json");
  writeFileSync(handlePath, JSON.stringify(handleFixture, null, 2));
  const handleRoot = await cdp.send("DOM.getDocument", { depth: -1 });
  const handleInput = await cdp.send("DOM.querySelector", {
    nodeId: handleRoot.root.nodeId,
    selector: "#import-file",
  });
  await cdp.send("DOM.setFileInputFiles", { files: [handlePath], nodeId: handleInput.nodeId });
  await new Promise((r) => setTimeout(r, 200));
  const handleHead = await cdp.visibleBox('.node[data-id="h1"] .node-head');
  await cdp.click(handleHead.cx, handleHead.cy);
  const digestInput = await cdp.visibleBox('[data-k="f_digest"]');
  check("valid failure pin renders without an error hint",
    (await cdp.eval("document.querySelectorAll('.settings-hint-bad').length")) === 0);
  await cdp.click(digestInput.cx, digestInput.cy);
  await cdp.key("a", "KeyA", 65, 2);
  await cdp.key("Delete", "Delete", 46);
  await cdp.send("Input.insertText", { text: "bad" });
  await cdp.click(propsTitle.cx, propsTitle.cy);
  check("an invalid failure digest is flagged live",
    (await cdp.eval("!!document.querySelector('.settings-input-bad')")) === true
      && (await cdp.eval("document.querySelectorAll('.settings-hint-bad').length")) === 1);

  // --- T15: unified execution timeline (goal §7.13) --------------------------
  // A run-record fixture imported through the real file input feeds both the
  // legacy run-record view and the new aggregated timeline.
  const timelineRecord = {
    format: "agentflow.run-record.experimental",
    format_version: 1,
    scope: "in_process_store_model",
    cross_process_restore: false,
    run_id: "timeline-run-1",
    workflow: "timeline-fixture",
    status: "terminal",
    terminal: "succeeded",
    journal: [
      { seq: 1, event: "RunStarted" },
      { seq: 2, event: "TaskAttemptStarted" },
      { seq: 3, event: "TaskAttemptCompleted" },
      { seq: 4, event: "RunSucceeded" },
    ],
    instances: [],
    attempts: [],
    invocations: [
      { node_id: "research", component: "research-agent", role: "agent", attempt: 1, outcome: "succeeded" },
      { node_id: "lookup", component: "source-lookup", role: "tool", attempt: 1, outcome: "succeeded" },
    ],
    outputs: [{ node_id: "writer", value: "final summary" }],
    budget_limits: { tool_calls: 6, model_calls: 4 },
    budget_refusals: [{
      seq: 2, node_id: "lookup", component: "source-lookup", role: "tool",
      budget: "tool_calls", stage: "pre_dispatch", limit: 0, observed: 1,
    }],
    recovery_matches: 0,
    non_claims: [],
    release: "RELEASE_BLOCKED",
  };
  const timelinePath = join(workDir, "timeline-record.json");
  writeFileSync(timelinePath, JSON.stringify(timelineRecord, null, 2));
  const recordRoot = await cdp.send("DOM.getDocument", { depth: -1 });
  const recordInput = await cdp.send("DOM.querySelector", {
    nodeId: recordRoot.root.nodeId,
    selector: "#record-file",
  });
  await cdp.send("DOM.setFileInputFiles", { files: [timelinePath], nodeId: recordInput.nodeId });
  await new Promise((r) => setTimeout(r, 200));
  const timelineRows = () => cdp.eval("document.querySelectorAll('#unified-timeline .timeline-row').length");
  const activeTimelineFilter = () => cdp.eval(
    "document.querySelector('.timeline-filter.active')?.dataset.timelineFilter || ''");
  // 4 journal + 2 invocations(action) + 1 output(observation) + budget snapshot + 1 refusal.
  check("the run-record populates the unified timeline",
    (await timelineRows()) === 9);
  // Real-click category filters.
  for (const [type, expected] of [["journal", 4], ["action", 2], ["observation", 1], ["budget", 2], ["conversation", 0]]) {
    const chip = await cdp.visibleBox(`.timeline-filter[data-timeline-filter='${type}']`);
    await cdp.click(chip.cx, chip.cy);
    check(`timeline filter ${type} shows ${expected} row(s)`, (await timelineRows()) === expected);
    check(`active timeline chip follows ${type}`, (await activeTimelineFilter()) === type);
  }
  check("an empty category shows the muted placeholder",
    (await cdp.eval("!!document.querySelector('#unified-timeline .muted')")) === true);
  const allChip = await cdp.visibleBox(".timeline-filter[data-timeline-filter='all']");
  await cdp.click(allChip.cx, allChip.cy);
  check("all restores every timeline row", (await timelineRows()) === 9);

  // Real keyboard search narrows across title/detail/source text.
  const timelineSearch = await cdp.visibleBox("#timeline-search");
  await cdp.click(timelineSearch.cx, timelineSearch.cy);
  await cdp.send("Input.insertText", { text: "pre-dispatch refusal" });
  check("search narrows to the refusal budget entry",
    (await timelineRows()) === 1
      && (await cdp.eval("document.querySelector('#unified-timeline .timeline-badge')?.textContent || ''")) === "refusal");
  await cdp.key("a", "KeyA", 65, 2);
  await cdp.key("Delete", "Delete", 46);
  check("clearing the search restores all rows", (await timelineRows()) === 9);

  // Action and observation rows carry their typed labels and sources.
  const actionChip = await cdp.visibleBox(".timeline-filter[data-timeline-filter='action']");
  await cdp.click(actionChip.cx, actionChip.cy);
  check("action rows derive from run-record invocations",
    (await cdp.eval("document.querySelectorAll('#unified-timeline .timeline-type-action').length")) === 2
      && (await cdp.eval("document.querySelector('#unified-timeline .timeline-row').textContent")).includes("invocation"));
  const obsChip = await cdp.visibleBox(".timeline-filter[data-timeline-filter='observation']");
  await cdp.click(obsChip.cx, obsChip.cy);
  check("the output row becomes an observation entry",
    (await cdp.eval("document.querySelector('#unified-timeline .timeline-row').textContent")).includes("writer"));
  await cdp.click(allChip.cx, allChip.cy);
  // No bridge connected: a live pull fails honestly instead of fabricating rows.
  const runInput = await cdp.visibleBox("#timeline-run-id");
  await cdp.click(runInput.cx, runInput.cy);
  await cdp.send("Input.insertText", { text: "no-such-run" });
  // Re-measure after the scroll: the earlier geometry may have moved.
  const pullBox = await cdp.visibleBox("#timeline-pull");
  await cdp.click(pullBox.cx, pullBox.cy);
  await new Promise((r) => setTimeout(r, 150));
  check("a live pull without a connected bridge reports a failure honestly",
    (await cdp.eval("document.getElementById('diagnostics').textContent")).includes("timeline_pull_failed"));

  // --- T16: local version snapshots (goal §7.8) ------------------------------
  // Fresh example document as the snapshot baseline.
  await cdp.click(...Object.values(await cdp.box("#load-example")).slice(4, 6));
  await new Promise((r) => setTimeout(r, 100));
  const baselineName = await cdp.eval("state.name");
  const baselineNodes = await nodeCount();
  const snapshotRows = () => cdp.eval("document.querySelectorAll('#snapshot-list .snapshot-row').length");

  // T16.1 real keyboard note + click creates a read-only snapshot row.
  const noteBox = await cdp.visibleBox("#snapshot-note");
  await cdp.click(noteBox.cx, noteBox.cy);
  await cdp.send("Input.insertText", { text: "baseline before rename" });
  const createBox = await cdp.visibleBox("#snapshot-create");
  await cdp.click(createBox.cx, createBox.cy);
  check("snapshot create adds one listed row", (await snapshotRows()) === 1);
  check("the row carries the user note and summary",
    (await cdp.eval("document.querySelector('#snapshot-list .snapshot-row').textContent"))
      .includes("baseline before rename")
    && (await cdp.eval("document.querySelector('#snapshot-list').textContent")).includes(`${baselineNodes} nodes`));
  check("the note input is cleared after creation",
    (await cdp.eval("document.getElementById('snapshot-note').value")) === "");

  // T16.2 edit the workflow, then take a second snapshot.
  const snapNameBox = await cdp.visibleBox("#workflow-name");
  await cdp.click(snapNameBox.cx, snapNameBox.cy);
  await cdp.key("a", "KeyA", 65, 2);
  await cdp.key("Delete", "Delete", 46);
  await cdp.send("Input.insertText", { text: "renamed-in-browser" });
  const nameCrumb = await cdp.box(".canvas-head");
  await cdp.click(nameCrumb.cx, nameCrumb.cy); // blur → change
  check("the workflow name edit is committed",
    (await cdp.eval("state.name")) === "renamed-in-browser");
  await cdp.click(createBox.cx, createBox.cy);
  check("a second snapshot is listed newest first",
    (await snapshotRows()) === 2
      && (await cdp.eval("document.querySelectorAll('#snapshot-list .snapshot-row')[0].textContent"))
        .includes("（无备注）"));

  // T16.3 restoring the first snapshot returns the earlier document and
  //       is itself undoable through the normal history path.
  const restoreButtons = await cdp.eval(
    "[...document.querySelectorAll('.snapshot-restore')].map((b) => b.dataset.snapshotId)");
  check("each row exposes a distinct restore id",
    restoreButtons.length === 2 && restoreButtons[0] !== restoreButtons[1]);
  const firstSnapshotId = restoreButtons[1]; // older row, list is newest-first
  const restoreBox = await cdp.visibleBox(
    `.snapshot-restore[data-snapshot-id="${firstSnapshotId}"]`);
  await cdp.click(restoreBox.cx, restoreBox.cy);
  check("snapshot restore returns the baseline name",
    (await cdp.eval("state.name")) === baselineName);
  check("restore preserves the snapshot list itself", (await snapshotRows()) === 2);
  await cdp.key("z", "KeyZ", 90, 2);
  check("restore is an undoable editor transaction",
    (await cdp.eval("state.name")) === "renamed-in-browser");

  // T16.4 snapshot document export/import round-trip through the real file
  //       input: the embedded workflow document is a normal workflow file.
  const snapshotDoc = await cdp.eval(
    `WorkflowSnapshots.snapshotById(workflowSnapshots, ${JSON.stringify(firstSnapshotId)}).document`);
  check("the snapshot embeds a workflow-format document",
    snapshotDoc.format === "agentflow.workflow.experimental"
      && snapshotDoc.nodes.length === baselineNodes);
  const snapshotWorkflowPath = join(workDir, "snapshot-embedded.workflow.json");
  writeFileSync(snapshotWorkflowPath, JSON.stringify(snapshotDoc, null, 2));
  const snapRoot = await cdp.send("DOM.getDocument", { depth: -1 });
  const snapFile = await cdp.send("DOM.querySelector", {
    nodeId: snapRoot.root.nodeId, selector: "#import-file",
  });
  await cdp.send("DOM.setFileInputFiles", { files: [snapshotWorkflowPath], nodeId: snapFile.nodeId });
  await new Promise((r) => setTimeout(r, 200));
  check("the embedded snapshot document re-imports cleanly",
    (await cdp.eval("state.name")) === baselineName
      && (await nodeCount()) === baselineNodes);

  // T16.5 a full snapshot envelope re-validates through the pure gate.
  const envelopeOk = await cdp.eval(
    `WorkflowSnapshots.validateSnapshot(WorkflowSnapshots.snapshotById(workflowSnapshots, ${JSON.stringify(firstSnapshotId)}))`);
  check("the snapshot envelope passes its own read-only validation", envelopeOk === true);

  const ok = results.every(([, passed]) => passed);
  for (const [name, passed, detail] of results) {
    console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` — ${detail}` : ""}`);
  }
  assert.equal(ok, true, "one or more real-browser drag checks failed");
  console.log("DRAG_BROWSER_HEADLESS_OK");
} catch (error) {
  for (const [name, passed, detail] of results) {
    console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` — ${detail}` : ""}`);
  }
  console.error(`DRAG_BROWSER_ERROR: ${error.message}`);
  process.exitCode = 1;
} finally {
  chrome.kill("SIGTERM");
  setTimeout(() => {
    try { rmSync(profile, { recursive: true, force: true }); } catch { /* best effort */ }
  }, 500).unref();
}
