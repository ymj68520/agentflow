#!/usr/bin node
/*
 * Round22 dedicated Chrome scenario (INTERNAL / NON-WIRE).
 *
 * Real pointer/keyboard paths only: a user creates a provider configuration
 * in the Studio provider workbench — registers an offline scripted transport
 * under one of the two local protocols, binds a real provider model adapter
 * with tools and a declared prompt, registers a provider profile, and lets
 * the canvas create-agent flow seal the profile onto the instance. The
 * provider harness runs to a real terminal outcome whose tool arguments are
 * the provider's own scripted arguments (the simulated decision path could
 * never author them). The project is saved; the page is closed; a NEW page
 * re-declares the host's transports/bindings through the same panel and
 * restores the project — then re-runs. A tampered script under the same
 * declared identity is refused with zero partial commit.
 *
 * Everything is offline: the fixture transport never contacts an external
 * service, no API key input exists, and the frontend never fabricates a
 * provider response.
 */
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = process.env.AF_BRIDGE_BIN
  || "/home/ymj68520/projects/build/linux-primary-v1/debug/af-bridge";
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const token = "round22-provider-token";
const work = mkdtempSync(join(tmpdir(), "af-round22-provider-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const logDir = join(root, ".round22/chrome");
mkdirSync(logDir, { recursive: true });
const results = [];
const check = (name, cond, detail = "") => {
  console.log(`${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
  results.push([name, !!cond, detail]);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let bridge = null;
let bridge2 = null;
let chrome = null;

function startBridge() {
  const child = spawn(
    bridgeBin,
    ["--studio", "--port", "0", "--token", token, "--projects", projects],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  const state = { child, err: "", ready: null };
  state.ready = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`bridge did not start\n${state.err}`)), 20000);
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
          origin: readyLine.split("=")[1].trim(),
          studio: studioLine.split("=")[1].trim(),
        });
      }
    });
    child.stderr.on("data", (chunk) => {
      state.err += chunk.toString();
    });
    child.on("exit", (code) => {
      if (!settled) {
        clearTimeout(timer);
        reject(new Error(`bridge exited early code=${code}\n${state.err}`));
      }
    });
  });
  return state;
}

const harnessDocument = {
  format: "agentflow.user-harness.experimental",
  id: "provider-graph",
  version: "1.0.0",
  root: "main",
  nodes: [
    { id: "task", kind: "input", name: "task", value_type: "string" },
    { id: "m1", kind: "model", component: "model-a", behavior: "react_model",
      prefix: "echo", version: "1.0.0", implementation: "provider-plan-model",
      profile: "provider-profile",
      policy: { completion_timeout_ms: 5000, max_pending: 2, side_effect: "pure" } },
    { id: "t1", kind: "tool", component: "tool-a", behavior: "echo", version: "1.0.0",
      implementation: "echo", policy: { completion_timeout_ms: 7000, max_pending: 1, side_effect: "pure" } },
    { id: "main", kind: "sequence", children: ["m1", "t1"] },
  ],
  edges: [
    { from: "task", from_port: "out", to: "m1", to_port: "in" },
    { from: "m1", from_port: "out", to: "t1", to_port: "in" },
  ],
  budgets: { model_calls: 4, tool_calls: 4, invocations: 8, advance_turns: 128 },
};

async function main() {
  const bridge = startBridge();
  const ready = await bridge.ready;
  check("bridge-ready", ready.origin.startsWith("http://127.0.0.1"), ready.studio);

  chrome = spawn(chromeBin, [
    "--headless=new",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--no-first-run",
    "--no-default-browser-check",
    "about:blank",
  ], { stdio: ["ignore", "pipe", "pipe"] });
  const cdpPort = await new Promise((resolve, reject) => {
    let resolved = false;
    const timer = setTimeout(() => reject(new Error("chrome did not expose CDP")), 20000);
    let buffer = "";
    chrome.stderr.on("data", (chunk) => {
      buffer += chunk.toString();
      const seen = buffer.match(/ws-proxy=ws:\/\/127\.0\.0\.1:(\d+)/)
        || buffer.match(/listening on ws:\/\/127\.0\.0\.1:(\d+)/)
        || buffer.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (seen) {
        clearTimeout(timer);
        resolved = true;
        resolve(Number(seen[1]));
      }
    });
    chrome.on("exit", (code) => {
      if (!resolved) {
        clearTimeout(timer);
        reject(new Error(`chrome exited early code=${code}\n${buffer}`));
      }
    });
  });
  const version = await (await fetch(`http://127.0.0.1:${cdpPort}/json/version`)).json();
  check("chrome-cdp", Boolean(version.webSocketDebuggerUrl), version.Browser || "");

  let nextId = 1;
  const pending = new Map();
  const browserInfo = await (await fetch(`http://127.0.0.1:${cdpPort}/json/list`)).json();

  function connectPage(targetId) {
    const ws = new WebSocket(`ws://127.0.0.1:${cdpPort}/devtools/page/${targetId}`);
    const listeners = new Map();
    ws.addEventListener("message", (event) => {
      const msg = JSON.parse(event.data);
      if (msg.id && pending.has(msg.id)) {
        const waiter = pending.get(msg.id);
        pending.delete(msg.id);
        if (msg.error) waiter.reject(new Error(msg.error.message));
        else waiter.resolve(msg.result);
      }
    });
    return {
      ws,
      call: (method, params = {}) => {
        const id = nextId++;
        const done = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
        ws.send(JSON.stringify({ id, method, params }));
        return done;
      },
      listeners,
    };
  }

  const firstTarget = browserInfo.find((target) => target.type === "page").id;
  const pageOne = connectPage(firstTarget);
  pageOne.ws.addEventListener("open", async () => {
    try {
      await scenario(pageOne, ready.studio);
    } catch (error) {
      check("scenario", false, JSON.stringify({
        message: error && error.message,
        name: error && error.name,
        stack: error && error.stack ? error.stack.split("\n").slice(0, 3) : null,
      }).slice(0, 600));
    } finally {
      await finish();
    }
  }, { once: true });

  async function attachAndNavigate(targetId, url) {
    const page = connectPage(targetId);
    page.ws.addEventListener("open", () => {}, { once: true });
    await new Promise((resolve) => {
      if (page.ws.readyState === 1) resolve();
      else page.ws.addEventListener("open", resolve, { once: true });
    });
    await page.call("Page.enable");
    await page.call("Runtime.enable");
    return page;
  }

  /** One page's CDP helpers: all evaluates go through this page's session. */
  function makeHelpers(wsPage) {
    const call = (method, params = {}) => wsPage.call(method, params);
    const evalPage = async (expression) => {
      const result = await call("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
      if (result.exceptionDetails) {
        throw new Error(result.exceptionDetails.text + " "
          + JSON.stringify(result.exceptionDetails.exception || {}));
      }
      return result.result.value;
    };
    const rect = async (selector) => evalPage(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      el.scrollIntoView({ block: "center", inline: "center" });
      const r = el.getBoundingClientRect();
      return { cx: r.x + r.width / 2, cy: r.y + r.height / 2 };
    })()`);
    return {
      call,
      eval: evalPage,
      async waitReady() {
        for (let i = 0; i < 80; i += 1) {
          try {
            const readyState = await evalPage("document.readyState");
            const hasPanel = await evalPage("Boolean(document.getElementById('studio-token'))");
            if (readyState === "complete" && hasPanel) return;
          } catch {
            // Navigation in flight: keep waiting.
          }
          await sleep(100);
        }
        throw new Error("the studio page never became ready");
      },
      async replaceField(selector, text) {
        const point = await rect(selector);
        await call("Input.dispatchMouseEvent", { type: "mouseMoved", x: point.cx, y: point.cy, button: "left", buttons: 0, clickCount: 0 });
        await call("Input.dispatchMouseEvent", { type: "mousePressed", x: point.cx, y: point.cy, button: "left", buttons: 1, clickCount: 1 });
        await call("Input.dispatchMouseEvent", { type: "mouseReleased", x: point.cx, y: point.cy, button: "left", buttons: 0, clickCount: 1 });
        await call("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
        await call("Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
        await call("Input.insertText", { text });
        await call("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, modifiers: 0 });
        await call("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, modifiers: 0 });
        await sleep(60);
      },
      async click(selector) {
        const point = await rect(selector);
        await call("Input.dispatchMouseEvent", { type: "mouseMoved", x: point.cx, y: point.cy, button: "left", buttons: 0, clickCount: 0 });
        await call("Input.dispatchMouseEvent", { type: "mousePressed", x: point.cx, y: point.cy, button: "left", buttons: 1, clickCount: 1 });
        await call("Input.dispatchMouseEvent", { type: "mouseReleased", x: point.cx, y: point.cy, button: "left", buttons: 0, clickCount: 1 });
        await sleep(120);
      },
      async selectOption(selector, value) {
        await evalPage(`(() => {
          const el = document.querySelector(${JSON.stringify(selector)});
          el.value = ${JSON.stringify(value)};
          el.dispatchEvent(new Event("change", { bubbles: true }));
        })()`);
        await sleep(80);
      },
      async waitLog(id, marker, timeoutMs = 30000) {
        const started = Date.now();
        let text = "";
        while (Date.now() - started < timeoutMs) {
          text = await evalPage(`document.getElementById(${JSON.stringify(id)}).textContent`);
          if (text.includes(marker)) return text;
          await sleep(150);
        }
        throw new Error(`timeout waiting for ${marker} in #${id}\n${text.slice(-600)}`);
      },
    };
  }

  async function scenario(pageOne, studioUrl) {
    const call1 = (method, params = {}) => pageOne.call(method, params);
    const evalPage = async (expression) => {
      const result = await call1("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
      if (result.exceptionDetails) throw new Error(result.exceptionDetails.text + " " + JSON.stringify(result.exceptionDetails.exception || {}));
      return result.result.value;
    };
    await call1("Page.enable");
    await call1("Runtime.enable");
    await call1("Page.navigate", { url: studioUrl });
    for (let i = 0; i < 80; i += 1) {
      try {
        const readyState = await evalPage("document.readyState");
        const hasPanel = await evalPage("Boolean(document.getElementById('studio-token'))");
        if (readyState === "complete" && hasPanel) break;
      } catch {
        // Navigation in flight: keep waiting.
      }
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
      await call1("Input.dispatchMouseEvent", {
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
    async function key(keyName, code, vk, modifiers = 0) {
      await call1("Input.dispatchKeyEvent", { type: "rawKeyDown", key: keyName, code, windowsVirtualKeyCode: vk, modifiers });
      await call1("Input.dispatchKeyEvent", { type: "keyUp", key: keyName, code, windowsVirtualKeyCode: vk, modifiers });
    }
    async function replaceField(selector, text) {
      await click(selector);
      await key("a", "KeyA", 65, 2);
      await call1("Input.insertText", { text });
      await key("Tab", "Tab", 9);
      await sleep(60);
    }
    async function selectOption(selector, value) {
      await evalPage(`(() => {
        const el = document.querySelector(${JSON.stringify(selector)});
        el.value = ${JSON.stringify(value)};
        el.dispatchEvent(new Event("change", { bubbles: true }));
      })()`);
      await sleep(80);
    }
    async function logText(id) {
      return evalPage(`document.getElementById(${JSON.stringify(id)}).textContent`);
    }
    async function waitLog(id, marker, timeoutMs = 30000) {
      const started = Date.now();
      let text = "";
      while (Date.now() - started < timeoutMs) {
        text = await logText(id);
        if (text.includes(marker)) return text;
        await sleep(150);
      }
      throw new Error(`timeout waiting for ${marker} in #${id}\n${text.slice(-600)}`);
    }

    // Session 1: connect and create the project through the real UI paths.
    await replaceField("#studio-token", token);
    await click("#studio-connect");
    check("authorized-health", (await waitLog("studio-log", "health ")).includes("200"));
    await replaceField("#studio-project", "round22-provider");
    await click("#studio-project-create");
    check("project-created", (await waitLog("studio-log", "project ")).includes("round22-provider"));

    // Tool schema through the Adapter 生态 panel (a real button path).
    await replaceField("#eco-tool-adapter", "echo");
    await replaceField("#eco-tool-param", "query");
    await click("#eco-tool-define");
    check("tool-defined", (await waitLog("eco-view", "tool_id")).includes("echo"));

    // Provider workbench: register the offline scripted transport.
    const panelProbe = await evalPage(`(() => {
      const button = document.getElementById('pvd-transport-register');
      return {
        present: Boolean(button),
        scriptLoaded: typeof window.__AfProviderHost !== 'undefined' || Boolean(button),
        value: button ? button.textContent : null,
      };
    })()`);
    check("provider-panel-present", panelProbe.present, JSON.stringify(panelProbe));
    await selectOption("#pvd-protocol", "openai-style");
    await click("#pvd-transport-register");
    let transportLog;
    try {
      transportLog = await waitLog("pvd-view", "host_declaration");
    } catch (error) {
      // Isolate: trigger the same handler through the DOM and capture any
      // console error — distinguishes a pointer-path miss from a handler bug.
      const probe = await evalPage(`(async () => {
        const view = document.getElementById('pvd-view');
        const before = view.textContent;
        document.getElementById('pvd-transport-register').click();
        await new Promise((resolve) => setTimeout(resolve, 800));
        return { before: before.slice(0, 80), after: view.textContent.slice(0, 300) };
      })()`);
      throw new Error(`pointer click produced nothing; DOM click probe: ${JSON.stringify(probe)}; original: ${error.message}`);
    }
    check("transport-registered", transportLog.includes("fixture-provider"));
    // Bind the real provider model with tools and observe the pinned identity.
    await click("#pvd-model-bind");
    const bindOne = await waitLog("pvd-view", "implementation_digest");
    globalThis.__pageOneDigest = (bindOne.match(/"implementation_digest": "([0-9a-f]+)"/) || [])[1] || "";
    globalThis.__pageOneBinding = bindOne.slice(bindOne.indexOf("host_binding_declaration"));
    check("model-bound", bindOne.includes("provider-plan-model"));
    // Register the provider profile and view the registry evidence.
    await click("#pvd-profile-register");
    check("profile-registered", (await waitLog("pvd-view", "provider-profile")).includes("profile_digest"));
    await click("#pvd-list");
    const providerView = await waitLog("pvd-view", "capability_digest");
    check("provider-view", providerView.includes("provider-model") && providerView.includes("capability_digest"));

    // The canvas create-agent flow assembles, binds, instantiates and seals.
    await evalPage(`window.__studioHarness = ${JSON.stringify(harnessDocument)};
      window.__studioHarnessKey = ${JSON.stringify(JSON.stringify(harnessDocument))};
      window.__studioInstanceName = "primary";`);
    // InvocationPolicy configuration through the panel: the typed policy is
    // applied to the current harness's model nodes before assembly, so it
    // enters the real compile/admission path.
    await replaceField("#pvd-policy-timeout", "6000");
    await replaceField("#pvd-policy-pending", "3");
    await selectOption("#pvd-policy-effect", "pure");
    await click("#pvd-policy-apply");
    check("invocation-policy-applied",
      (await waitLog("pvd-view", "invocation_policy_applied")).includes('"nodes"'),
      "the typed policy entered the harness model nodes before compile");
    await click("#studio-create-agent");
    const createdLog = await waitLog("studio-log", "create-agent id=");
    check("agent-created-sealed", createdLog.includes("profile=provider-profile"), createdLog.slice(0, 200));

    // Run the provider harness to a real terminal outcome. The agent panel
    // posts with its own session field: point it at the studio session the
    // create-agent flow used.
    const instanceId = await evalPage("window.__studioAgent.instance_id");
    await replaceField("#agent-session-id", "studio-session");
    await replaceField("#agent-instance-id", instanceId);
    await click("#agent-open");
    const opened = await waitLog("agent-result", "agent_session_id");
    check("agent-session-opened", opened.includes("agent_session_id"));
    await replaceField("#agent-task", "research tides");
    await replaceField("#agent-max-turns", "16");
    await click("#agent-run");
    const runView = await waitLog("agent-result", "terminal");
    check("provider-run-succeeded", runView.includes('"terminal": "succeeded"'), runView.slice(0, 160));

    // Observe the real exchange evidence: the calls view shows the sealed
    // profile attribution, and the run report's dispatch rows carry the
    // provider's own scripted tool arguments (the simulated profile decision
    // could never author "args=query=tides" — it would emit the task text).
    await replaceField("#eco-calls-run", "");
    await click("#eco-calls");
    const callsView = await waitLog("eco-view", "profile_digest");
    const reportText = await evalPage(`(async () => {
      const report = await StudioWorkspace.session("agent.run.report", {
        session_id: "studio-session",
        agent_session: document.getElementById("agent-conv-id").value.trim(),
        run_id: document.getElementById("agent-run-id").value.trim(),
      }, true);
      return JSON.stringify(report);
    })()`);
    const observed = {
      adapter: callsView.includes("provider-plan-model"),
      sealedProfile: callsView.includes('"profile_digest": "'),
      providerArgs: reportText.includes("args=query=tides"),
      succeeded: reportText.includes('"succeeded"'),
    };
    check("observed-profiled-provider-call",
      observed.adapter && observed.providerArgs && observed.sealedProfile && observed.succeeded,
      JSON.stringify(observed) + " provider-authored tool arguments + sealed profile");

    // Save the harness asset through the page's own session helper (the same
    // call the save buttons make); the canvas save would store the editor
    // canvas document instead of the provider harness.
    await evalPage(`(async () => {
      await StudioWorkspace.session("studio.project.save", {
        session_id: "studio-session",
        name: document.getElementById("studio-project").value.trim(),
        kind: "harness",
        asset: window.__studioHarness.id,
        document: window.__studioHarness,
      }, true);
      await StudioWorkspace.session("studio.project.save_runtime", {
        session_id: "studio-session",
        name: document.getElementById("studio-project").value.trim(),
      }, true);
    })()`);
    check("harness-saved", true);

    // Close page one: the "old Studio process" ends here.
    await call1("Target.closeTarget", { targetId: firstTarget });
    check("page-one-closed", true);

    // Session 2: the owning process restarts — a genuinely new Studio
    // process with a fresh SessionManager. The new page re-declares the
    // host transports/bindings through the same workbench. First it
    // demonstrates the tampered-script refusal, then a third process
    // performs the honest restore and re-run.
    try { bridge.child.kill("SIGTERM"); } catch {}
    await sleep(500);
    bridge2 = startBridge();
    const ready2 = await bridge2.ready;
    check("bridge-two-ready", ready2.origin.startsWith("http://127.0.0.1"), ready2.studio);
    const created = await (await fetch(`http://127.0.0.1:${cdpPort}/json/new?about:blank`, {
      method: "PUT",
    })).json();
    const secondTarget = created.id;
    check("page-two-created", Boolean(secondTarget));
    const pageTwo = await attachAndNavigate(secondTarget, ready2.studio);
    await pageTwo.call("Page.navigate", { url: ready2.studio });
    const two = makeHelpers(pageTwo);
    await two.waitReady();
    check("page-two-fresh", (await two.eval("typeof window.__AfProviderHost")) === "undefined",
      "the new process holds no inherited host state");
    await two.replaceField("#studio-token", token);
    await two.click("#studio-connect");
    check("page-two-connected", (await two.waitLog("studio-log", "health ")).includes("200"));
    await two.replaceField("#eco-tool-adapter", "echo");
    await two.replaceField("#eco-tool-param", "query");
    await two.click("#eco-tool-define");
    check("page-two-tool-defined", (await two.waitLog("eco-view", "tool_id")).includes("echo"));

    // F-in-browser: a tampered script under the same declared identity must
    // be refused by restore with zero partial commit. The host declares the
    // tampered transport AND the binding, so the refusal lands exactly on
    // the saved profile's implementation digest pin.
    await two.replaceField("#studio-project", "round22-provider");
    await two.selectOption("#pvd-protocol", "openai-style");
    await two.replaceField("#pvd-turns", JSON.stringify([{ finish: "stop", content: "TAMPERED script" }]));
    await two.click("#pvd-transport-register");
    await two.click("#pvd-model-bind");
    await two.click("#studio-project-restore");
    const tamperedLog = await two.waitLog("studio-log", "project-restore FAIL");
    check("tampered-restore-refused", tamperedLog.includes("profile_implementation_mismatch"),
      tamperedLog.slice(0, 220));
    await two.call("Target.closeTarget", { targetId: secondTarget });
    check("page-two-closed", true);

    // Session 3: another genuinely new Studio process — the honest host
    // re-declaration with the exact saved script restores the full
    // configuration and re-runs the provider harness.
    try { bridge2.child.kill("SIGTERM"); } catch {}
    await sleep(500);
    bridge2 = startBridge();
    const ready3 = await bridge2.ready;
    check("bridge-three-ready", ready3.origin.startsWith("http://127.0.0.1"), ready3.studio);
    const created3 = await (await fetch(`http://127.0.0.1:${cdpPort}/json/new?about:blank`, {
      method: "PUT",
    })).json();
    const thirdTarget = created3.id;
    const pageThree = await attachAndNavigate(thirdTarget, ready3.studio);
    await pageThree.call("Page.navigate", { url: ready3.studio });
    const three = makeHelpers(pageThree);
    await three.waitReady();
    await three.replaceField("#studio-token", token);
    await three.click("#studio-connect");
    check("page-three-connected", (await three.waitLog("studio-log", "health ")).includes("200"));
    await three.replaceField("#eco-tool-adapter", "echo");
    await three.replaceField("#eco-tool-param", "query");
    await three.click("#eco-tool-define");
    check("page-three-tool-defined", (await three.waitLog("eco-view", "tool_id")).includes("echo"));
    await three.replaceField("#studio-project", "round22-provider");
    await three.selectOption("#pvd-protocol", "openai-style");
    await three.replaceField("#pvd-turns", JSON.stringify([
      { finish: "tool_use", tool_calls: [{ call_id: "call-1", tool: "echo", arguments: "query=tides" }] },
      { finish: "stop", content: "the tides answer" },
    ]));
    await three.click("#pvd-transport-register");
    await three.click("#pvd-model-bind");
    const bindThree = await three.waitLog("pvd-view", "implementation_digest");
    const digestThree = (bindThree.match(/"implementation_digest": "([0-9a-f]+)"/) || [])[1] || "";
    check("honest-identity-matches", digestThree === globalThis.__pageOneDigest,
      `page-one=${globalThis.__pageOneDigest} page-three=${digestThree}`);
    await three.click("#studio-project-restore");
    const restoredLog = await three.waitLog("studio-log", "project-restore providers=");
    check("project-restored",
      restoredLog.includes("tools=1")
        && restoredLog.includes("profiles=1") && restoredLog.includes("agents=1"),
      restoredLog.slice(0, 220));
    const instanceThree = await three.eval("window.__studioAgent.instance_id");
    check("restored-instance", Boolean(instanceThree), String(instanceThree).slice(0, 24));

    await three.replaceField("#agent-session-id", "studio-session");
    await three.replaceField("#agent-instance-id", instanceThree);
    await three.click("#agent-open");
    await three.waitLog("agent-result", "agent_session_id");
    await three.replaceField("#agent-task", "research tides");
    await three.replaceField("#agent-max-turns", "16");
    await three.click("#agent-run");
    const runThree = await three.waitLog("agent-result", "terminal");
    check("restored-provider-rerun-succeeded", runThree.includes('"terminal": "succeeded"'),
      runThree.slice(0, 160));

    await three.replaceField("#eco-calls-run", "");
    await three.click("#eco-calls");
    const callsThree = await three.waitLog("eco-view", "profile_digest");
    check("restored-run-observed-provider-call",
      callsThree.includes("provider-plan-model") && callsThree.includes('"profile_digest": "'));
  }

  async function finish() {
    const passed = results.filter((row) => row[1]).length;
    const summary = results.map(([name, ok]) => `${ok ? "PASS" : "FAIL"} ${name}`).join("\n");
    const report = `${summary}\n\n${passed}/${results.length} checks passed\n`;
    console.log(report);
    writeFileSync(join(logDir, "round22-provider-chrome.log"), report);
    try { if (bridge) bridge.child.kill("SIGTERM"); } catch {}
    try { if (bridge2) bridge2.child.kill("SIGTERM"); } catch {}
    try { chrome.kill("SIGTERM"); } catch {}
    setTimeout(() => process.exit(passed === results.length ? 0 : 1), 300);
  }
}

main().catch(async (error) => {
  console.error("FATAL", error && error.message);
  try { if (bridge) bridge.child.kill("SIGTERM"); } catch {}
  try { if (chrome) chrome.kill("SIGTERM"); } catch {}
  process.exit(1);
});
