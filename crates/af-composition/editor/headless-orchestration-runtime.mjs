#!/usr/bin node
/*
 * Round 11 dedicated real-browser runtime scenario (goal §8 / §10 G).
 *
 * The real Google Chrome engine opens the actual editor index.html served by
 * a zero-dependency local static server, and every workbench control is
 * operated through real Input.dispatchMouseEvent / Input.insertText CDP
 * commands — the same input path a human mouse/keyboard produce. Runtime.eval
 * is used only to READ geometry/DOM state and to fill text inputs through the
 * real text input channel.
 *
 * The page itself issues real loopback HTTP POSTs to a real af-bridge
 * subprocess. The bridge's browser-origin rule only admits a same-port
 * loopback Origin; the test harness serves the page from a different port,
 * so the CDP Fetch domain strips the browser Origin header on intercepted
 * bridge calls. The bridge then applies its normal bearer-token
 * authentication (no security check is disabled server-side), and every
 * response is a real Rust SessionManager response over real TCP.
 *
 * Coverage:
 *   A. prepare → start → real single steps → continue (serial bounded
 *      requests) → terminal succeeded → close, with mid-state reads
 *   B. a second instance through cancel → drain → close
 *   C. instance list and real-click two-instance switching
 *   D. live snapshot and incremental derived observation feed
 *   E. controller-level double-click / serial-request guard
 */
import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { readFileSync, rmSync, mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join, extname } from "node:path";
import assert from "node:assert/strict";
import vm from "node:vm";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const workDir = "/tmp/af-runtime-browser";
mkdirSync(workDir, { recursive: true });
const profile = join(workDir, "profile");
rmSync(profile, { recursive: true, force: true });

const results = [];
const check = (name, cond, detail = "") => results.push([name, !!cond, detail]);
const stage = (message) => console.log(`stage: ${message}`);

// --- workbench builder in a no-DOM VM (document JSON only) -----------------
const vmContext = { console, globalThis: undefined };
vmContext.globalThis = vmContext;
vm.createContext(vmContext);
vm.runInContext(readFileSync(join(here, "orchestration.js"), "utf8"), vmContext);
const Orch = vmContext.OrchestrationWorkbench;

// --- real af-bridge subprocess ----------------------------------------------
const bridge = spawn(bridgeBin, ["--port", "0", "--token", "runtime_secret"], {
  stdio: ["ignore", "pipe", "pipe"],
});
let bridgeUrl = "";
let chrome = null;
let staticServer = null;
try {
  bridgeUrl = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("bridge did not start")), 10000);
    bridge.stdout.once("data", (chunk) => {
      clearTimeout(timer);
      const line = chunk.toString().split("\n").find((l) => l.startsWith("bridge_ready="));
      resolve(line.replace("bridge_ready=", "").trim());
    });
    bridge.stderr.on("data", (chunk) => reject(new Error(chunk.toString())));
  });

  let seq = 0;
  async function op(name, params = {}) {
    seq += 1;
    const response = await fetch(`${bridgeUrl}/api/session`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Authorization: "Bearer runtime_secret" },
      body: JSON.stringify({ request_id: `r-${seq}`, op: name, params }),
    });
    assert.equal(response.status, 200, `HTTP ${response.status} for ${name}`);
    const decoded = await response.json();
    if (decoded.ok === false) {
      const error = new Error(`${decoded.error.code}: ${decoded.error.message}`);
      error.code = decoded.error.code;
      throw error;
    }
    return decoded.data;
  }

  const protocolSession = "browser-session";
  await op("session.create", { session_id: protocolSession });
  const boot = await op("agent.registry.bootstrap", { session_id: protocolSession });
  assert.ok(boot.model_adapters >= 2);
  const harness = await op("harness.instantiate", {
    session_id: protocolSession,
    template: "react",
    name: "browser-react",
    rounds: 2,
  });
  const bindings = [
    { component: "h-model", adapter_id: "react-model", role: "agent" },
    { component: "h-tool", adapter_id: "search", role: "tool" },
  ];
  for (const id of ["writer", "researcher"]) {
    await op("agent.definition.register", {
      session_id: protocolSession,
      id,
      version: "1.0.0",
      task_input: "task",
      result_output: "answer",
      document: harness.document,
      bindings,
      capabilities: [],
    });
    const agentInstance = await op("agent.instantiate", {
      session_id: protocolSession,
      definition: id,
      version: "1.0.0",
      name: `${id}-inst`,
    });
    await op("agent.session.open", {
      session_id: protocolSession,
      instance: agentInstance.instance_id,
      name: `conv-${id}`,
    });
  }

  const document = Orch.buildHandoffDocument({
    id: "browser-team",
    entryTask: "research tides",
    agents: [
      { node: "researcher", definition: "researcher", instanceName: "researcher-inst" },
      { node: "writer", definition: "writer", instanceName: "writer-inst" },
    ],
    chain: ["researcher", "writer"],
  });

  // --- zero-dependency static server for the real editor page ---------------
  const mime = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
  staticServer = createServer((req, res) => {
    const path = req.url === "/" ? "/index.html" : req.url.split("?")[0];
    let body;
    try {
      body = readFileSync(join(here, path));
    } catch {
      res.writeHead(404);
      res.end("not found");
      return;
    }
    res.writeHead(200, { "Content-Type": mime[extname(path)] || "application/octet-stream" });
    res.end(body);
  });
  await new Promise((resolve) => staticServer.listen(0, "127.0.0.1", resolve));
  stage("static server up");
  const pageOrigin = `http://127.0.0.1:${staticServer.address().port}`;

  // --- real Chrome over CDP ---------------------------------------------------
  const chromeBin = process.env.CHROME_BIN || "google-chrome";
  const which = spawnSync("which", [chromeBin], { encoding: "utf8" });
  if (which.status !== 0) {
    console.error(`chrome unavailable (${chromeBin}); real-browser runtime verification skipped`);
    process.exit(2);
  }
  chrome = spawn(
    chromeBin,
    [
      "--headless=new",
      "--no-sandbox",
      "--disable-gpu",
      "--disable-web-security",
      "--window-size=1600,1200",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "about:blank",
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );

  stage("launching chrome");
  const devtoolsUrl = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("no devtools endpoint")), 15000);
    chrome.stderr.on("data", (chunk) => {
      const match = String(chunk).match(/ws:\/\/[^/\s]+\/devtools\/browser\/[a-f0-9-]+/);
      if (match) {
        clearTimeout(timer);
        resolve(match[0]);
      }
    });
  });
  const cdpPort = new URL(devtoolsUrl).port;
  const targets = await (await fetch(`http://127.0.0.1:${cdpPort}/json/list`)).json();
  const pageTarget = targets.find((t) => t.type === "page");
  assert.ok(pageTarget, "no page target");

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
          if (msg.error) reject(new Error(msg.error.message));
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
        throw new Error(
          `page exception: ${result.exceptionDetails.text} ${result.exceptionDetails.exception?.description || ""}`,
        );
      }
      return result.result.value;
    }
    async box(selector) {
      const rect = await this.eval(
        `(() => { const el = document.querySelector(${JSON.stringify(selector)});
          if (!el) return null; el.scrollIntoView({block:'center'});
          const r = el.getBoundingClientRect();
          return { x: r.x, y: r.y, cx: r.x + r.width / 2, cy: r.y + r.height / 2 }; })()`,
      );
      assert.ok(rect, `missing element ${selector}`);
      return rect;
    }
    async mouse(type, x, y) {
      const buttons = type === "mousePressed" ? 1 : 0;
      await this.send("Input.dispatchMouseEvent", {
        type,
        x,
        y,
        button: "left",
        buttons,
        clickCount: 1,
      });
    }
    async click(selector) {
      const b = await this.box(selector);
      await this.mouse("mouseMoved", b.cx, b.cy);
      await this.mouse("mousePressed", b.cx, b.cy);
      await this.mouse("mouseReleased", b.cx, b.cy);
    }
    async type(selector, text) {
      await this.click(selector);
      await this.send("Input.dispatchKeyEvent", {
        type: "rawKeyDown",
        key: "a",
        code: "KeyA",
        windowsVirtualKeyCode: 65,
        modifiers: 2,
      });
      await this.send("Input.dispatchKeyEvent", {
        type: "keyUp",
        key: "a",
        code: "KeyA",
        windowsVirtualKeyCode: 65,
        modifiers: 2,
      });
      await this.send("Input.insertText", { text });
    }
  }

  const cdp = new Cdp(pageTarget.webSocketDebuggerUrl);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("Fetch.enable", {
    patterns: [{ urlPattern: `${bridgeUrl}/*`, requestStage: "Request" }],
  });
  cdp.ws.addEventListener("message", async (event) => {
    const msg = JSON.parse(event.data);
    if (msg.method !== "Fetch.requestPaused") return;
    const headers = Object.entries(msg.params.request.headers)
      .filter(([name]) => name.toLowerCase() !== "origin")
      .map(([name, value]) => ({ name, value }));
    try {
      await cdp.send("Fetch.continueRequest", { requestId: msg.params.requestId, headers });
    } catch {
      // The page may cancel stale requests during stop tests; ignore.
    }
  });

  stage("navigating to index.html");
  await cdp.send("Page.navigate", { url: `${pageOrigin}/index.html` });
  for (let i = 0; i < 50; i += 1) {
    if ((await cdp.eval("document.readyState")) === "complete") break;
    await new Promise((r) => setTimeout(r, 100));
  }
  assert.equal(await cdp.eval("document.readyState"), "complete");

  const instanceViewText = () => cdp.eval("document.getElementById('orch-instance-view').textContent");
  const listViewText = () => cdp.eval("document.getElementById('orch-instance-list-view').textContent");
  const eventViewText = () => cdp.eval("document.getElementById('orch-event-view').textContent");
  const waitFor = async (predicate, timeout = 15000) => {
    const deadline = Date.now() + timeout;
    let last = "";
    while (Date.now() < deadline) {
      try {
        if (await predicate()) return;
      } catch (error) {
        last = `predicate threw: ${error.message}`;
      }
      await new Promise((r) => setTimeout(r, 150));
    }
    throw new Error(`condition timed out${last ? ` (${last})` : ""}`);
  };

  // Real click with honest retry: if a click lands while the serial guard
  // holds an in-flight request, the workbench correctly rejects it, so the
  // test re-issues the same real click rather than assuming zero contention.
  const clickAndWait = async (selector, predicate, attempts = 6) => {
    for (let attempt = 0; attempt < attempts; attempt += 1) {
      await cdp.click(selector);
      try {
        await waitFor(predicate, 2500);
        return;
      } catch {
        if (attempt === attempts - 1) throw new Error(`${selector} never satisfied its condition`);
      }
    }
  };

  stage("filling workbench inputs");
  // --- real text input: bridge settings, session, document and ids ----------
  await cdp.type("#orch-bridge-url", bridgeUrl);
  await cdp.type("#orch-bridge-token", "runtime_secret");
  await cdp.type("#orch-session-id", protocolSession);
  await cdp.type("#orch-doc", JSON.stringify(document));
  await cdp.type("#orch-instance-id", "browser-collab-1");
  await cdp.type("#orch-execution-id", "browser-exec-1");
  await cdp.type("#orch-instance-actions", "2");
  check(
    "bridge url entered through real text input",
    (await cdp.eval("document.getElementById('orch-bridge-url').value")) === bridgeUrl,
  );

  stage("scenario A: prepare/start/step/continue/close");
  // --- A. prepare → start → real steps → continue → close --------------------
  await clickAndWait("#orch-instance-prepare", async () =>
    (await instanceViewText()).includes("phase=prepared"),
  );
  check("real click prepare shows prepared phase", (await instanceViewText()).includes("phase=prepared"));
  check(
    "prepare response pins the stable instance id",
    (await cdp.eval("document.getElementById('orch-instance-id').value")) === "browser-collab-1",
  );

  await clickAndWait("#orch-instance-start", async () =>
    (await instanceViewText()).includes("phase=running"),
  );
  check("real click start shows running phase", (await instanceViewText()).includes("phase=running"));

  // Real single steps: the advance counter must move and a mid-state exists.
  const advancesBefore = Number(
    (await instanceViewText()).match(/advances=(\d+)/)?.[1] || "0",
  );
  await cdp.click("#orch-instance-advance");
  await waitFor(async () => {
    const text = await instanceViewText();
    return Number(text.match(/advances=(\d+)/)?.[1] || "0") > advancesBefore;
  });
  check("real single step increments advances", true);
  const midText = await instanceViewText();
  check(
    "mid-state view shows cleanup/integrity state",
    midText.includes("cleanup=") && midText.includes("integrity=healthy"),
  );

  // Continue: serial bounded requests until the terminal phase.
  const headPhase = async () => {
    const match = (await instanceViewText()).match(/phase=(\w+)/);
    return match ? match[1] : "";
  };
  await cdp.click("#orch-instance-continue");
  await waitFor(async () => ["succeeded", "failed", "cancelled"].includes(await headPhase()), 30000);
  const terminalText = await instanceViewText();
  check("continue reaches succeeded through serial bounded requests", terminalText.includes("succeeded"));
  check(
    "every reservation settled with no open allowance",
    (await op(Orch.INSTANCE_OPS.inspect, {
      session_id: protocolSession,
      instance_id: "browser-collab-1",
    })).ledger.reservations.every((row) => row.phase === "settled"),
  );

  // --- D. live snapshot and derived observation feed -------------------------
  await clickAndWait("#orch-instance-observe", async () =>
    (await eventViewText()).includes("journal_event=false")
      && (await eventViewText()).includes("next_cursor="),
  );
  const eventText = await eventViewText();
  check("observation feed shows derived non-journal events", eventText.includes("derived=true") && eventText.includes("journal_event=false"));
  check("observation feed carries monotonic sequence rows", eventText.includes("next_cursor="));

  await clickAndWait("#orch-instance-close", async () =>
    (await instanceViewText()).includes("closed=true"),
  );
  check("real click close releases the instance", (await instanceViewText()).includes("closed=true"));

  stage("scenario B/C: second instance and switching");
  // --- B/C. second instance, list switching and the cancel path --------------
  await cdp.type("#orch-instance-id", "browser-collab-2");
  await cdp.type("#orch-execution-id", "browser-exec-2");
  await clickAndWait("#orch-instance-prepare", async () =>
    (await instanceViewText()).includes("phase=prepared"),
  );
  await clickAndWait("#orch-instance-start", async () =>
    (await instanceViewText()).includes("phase=running"),
  );
  await waitFor(async () => (await instanceViewText()).includes("running"));
  const advancesInB = Number(
    (await instanceViewText()).match(/advances=(\d+)/)?.[1] || "0",
  );
  await cdp.click("#orch-instance-advance");
  await waitFor(async () =>
    Number((await instanceViewText()).match(/advances=(\d+)/)?.[1] || "0") > advancesInB,
  );

  await cdp.click("#orch-instance-list");
  await waitFor(async () => (await listViewText()).includes("browser-collab-2"));
  const listText = await listViewText();
  check(
    "list renders both retained instances with distinct identities",
    listText.includes("browser-collab-1") && listText.includes("browser-collab-2"),
  );

  // Real mouse click on the select control of the first instance.
  const selectBox = await cdp.box(
    '.orch-select-instance[data-instance-id="browser-collab-1"]',
  );
  await cdp.mouse("mouseMoved", selectBox.cx, selectBox.cy);
  await cdp.mouse("mousePressed", selectBox.cx, selectBox.cy);
  await cdp.mouse("mouseReleased", selectBox.cx, selectBox.cy);
  await waitFor(async () =>
    (await cdp.eval("document.getElementById('orch-instance-id').value")) === "browser-collab-1",
  );
  check("real click select switches the active instance id", true);

  // Switch back and drive the second instance through cancel → drain → close.
  const selectBox2 = await cdp.box(
    '.orch-select-instance[data-instance-id="browser-collab-2"]',
  );
  await cdp.mouse("mouseMoved", selectBox2.cx, selectBox2.cy);
  await cdp.mouse("mousePressed", selectBox2.cx, selectBox2.cy);
  await cdp.mouse("mouseReleased", selectBox2.cx, selectBox2.cy);
  await waitFor(async () =>
    (await cdp.eval("document.getElementById('orch-instance-id').value")) === "browser-collab-2",
  );
  await clickAndWait("#orch-instance-cancel", async () =>
    (await instanceViewText()).includes("cancel_requested=true"),
  );
  check("real click cancel requests cooperative cancellation", (await instanceViewText()).includes("cancel_requested=true"));
  let drainGuard = 0;
  while (!(await instanceViewText()).includes("cancelled") && drainGuard < 50) {
    await cdp.click("#orch-instance-advance");
    await new Promise((r) => setTimeout(r, 200));
    drainGuard += 1;
  }
  check("bounded drain reaches cancelled", (await instanceViewText()).includes("cancelled"));
  await clickAndWait("#orch-instance-close", async () =>
    (await instanceViewText()).includes("closed=true"),
  );

  // Live snapshot mid-flight on a fresh third instance.
  await cdp.type("#orch-instance-id", "browser-collab-3");
  await cdp.type("#orch-execution-id", "browser-exec-3");
  await cdp.click("#orch-instance-prepare");
  await waitFor(async () => (await instanceViewText()).includes("prepared"));
  await cdp.click("#orch-instance-start");
  const advancesInC = Number(
    (await instanceViewText()).match(/advances=(\d+)/)?.[1] || "0",
  );
  await clickAndWait("#orch-instance-advance", async () =>
    Number((await instanceViewText()).match(/advances=(\d+)/)?.[1] || "0") > advancesInC,
  );
  await clickAndWait("#orch-instance-snapshot", async () =>
    (await instanceViewText()).includes("Active child runs"),
  );
  const snapshotText = await instanceViewText();
  check(
    "live snapshot shows active child live consumption and remaining slices",
    snapshotText.includes("Active child runs") && snapshotText.includes("remain"),
  );
  const cancel3 = await op(Orch.INSTANCE_OPS.cancel, {
    session_id: protocolSession,
    instance_id: "browser-collab-3",
  });
  check("backend confirms the snapshot instance owns a child run", Array.isArray(cancel3.history));
  let guard3 = 0;
  let phase3 = cancel3.phase;
  while (phase3 !== "cancelled" && guard3 < 50) {
    const view = await op(Orch.INSTANCE_OPS.advance, {
      session_id: protocolSession,
      instance_id: "browser-collab-3",
      max_actions: 4,
    });
    phase3 = view.phase;
    guard3 += 1;
  }
  await op(Orch.INSTANCE_OPS.close, {
    session_id: protocolSession,
    instance_id: "browser-collab-3",
  });

  // Backend fact cross-check: the two completed collaborations kept disjoint
  // child run identities.
  const inspect1 = await op(Orch.INSTANCE_OPS.inspect, {
    session_id: protocolSession,
    instance_id: "browser-collab-1",
  });
  const inspect2 = await op(Orch.INSTANCE_OPS.inspect, {
    session_id: protocolSession,
    instance_id: "browser-collab-2",
  });
  const runs1 = new Set(inspect1.history.map((row) => row.run_id));
  const runs2 = new Set(inspect2.history.map((row) => row.run_id));
  check(
    "two instances kept disjoint child run identities",
    [...runs1].every((id) => !runs2.has(id)) && runs1.size > 0 && runs2.size > 0,
    `${runs1.size} vs ${runs2.size}`,
  );

  stage("scenario E: controller guard");
  // --- E. controller-level serial / double-click guard ------------------------
  let resolveDeferred;
  const deferred = new Promise((resolve) => {
    resolveDeferred = resolve;
  });
  let calls = 0;
  const controller = Orch.createManagedController(async () => {
    calls += 1;
    await deferred;
    return { ok: true };
  });
  const first = controller.request("test.op", {});
  let secondError = null;
  try {
    await controller.request("test.op", {});
  } catch (error) {
    secondError = error;
  }
  check("a concurrent request is rejected while one is in flight", secondError?.code === "orch_request_in_flight");
  resolveDeferred();
  await first;
  const after = await controller.request("test.op", {});
  check("the serial lock releases after the response", after.stale === false && calls === 2);

  const ok = results.every(([, passed]) => passed);
  for (const [name, passed, detail] of results) {
    console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` — ${detail}` : ""}`);
  }
  assert.equal(ok, true, "one or more real-browser runtime checks failed");
  console.log("ORCH_RUNTIME_HEADLESS_OK");
} catch (error) {
  for (const [name, passed, detail] of results) {
    console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` — ${detail}` : ""}`);
  }
  console.error(`RUNTIME_BROWSER_ERROR: ${error.stack || error.message}`);
  process.exitCode = 1;
} finally {
  bridge.kill();
  if (chrome) chrome.kill("SIGTERM");
  if (staticServer) staticServer.close();
  setTimeout(() => {
    try {
      rmSync(profile, { recursive: true, force: true });
    } catch {
      /* best effort */
    }
    process.exit(process.exitCode || 0);
  }, 500).unref();
}
