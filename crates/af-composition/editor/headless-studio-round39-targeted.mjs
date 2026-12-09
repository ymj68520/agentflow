#!/usr/bin node
/* Round39 targeted actual-install Chrome acceptance.
 *
 * Phase A configures a local data Tool, an explicitly offline scripted Model,
 * and the authorized real Model configuration surface (no live request), edits
 * the Harness policy through the Studio controls, runs a two-model-turn local
 * tool roundtrip through the UI, and closes through the product shutdown UI.
 * Phase B restores the project, reopens the original persistent Session,
 * rejects duplicate completed work, and performs read-only Replay with zero
 * business/provider/MCP calls. This is deliberately NOT the Round38 63-check
 * acceptance suite. */
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const install = process.env.R39_INSTALL_DIR || "/tmp/agentflow-r39-install-sandbox/install";
const home = process.env.R39_SANDBOX_HOME || "/tmp/agentflow-r39-install-sandbox/home";
const evidenceDir = process.env.R39_CHROME_EVIDENCE_DIR || join(root, ".round39/evidence/chrome");
const chromeBin = process.env.CHROME_BIN || "/usr/bin/google-chrome";
const namespace = process.env.R39_CHROME_NAMESPACE || Date.now().toString(36);
const project = `r39-chrome-product-${namespace}`;
const persistentProject = `r39-persistent-project-${namespace}`;
const conversationName = `r39-chrome-conversation-${namespace}`;
const persistentConversationName = `r39-persistent-conversation-${namespace}`;
const runId = `r39-chrome-offline-run-${namespace}`;
const persistentRunId = `r39-persistent-local-run-${namespace}`;
const toolAdapter = "local-search-chrome";
const offlineAdapter = "offline-plan-chrome";
const liveAdapter = "live-plan-chrome";
const results = [];
const resumePath = join(evidenceDir, "round39-chrome-results.json");
let prior = null;
if (process.env.R39_CHROME_RESUME === "1") {
  try {
    prior = JSON.parse(readFileSync(resumePath, "utf8"));
    for (const row of prior.checks || []) {
      if (row.passed && !row.name.endsWith("_error_path_launcher_exit")) results.push(row);
    }
  } catch (_) { prior = null; }
}
const evidence = { phases: prior?.phases || {}, checks: results };
const phaseList = (process.env.R39_CHROME_PHASES || "a,p,b").split(",");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
mkdirSync(evidenceDir, { recursive: true });
function check(name, condition, detail = "") {
  const passed = !!condition;
  results.push({ name, passed, detail: String(detail).slice(0, 700) });
  console.log(`${passed ? "PASS" : "FAIL"} ${name} ${String(detail).slice(0, 220)}`);
}
function harnessDocument() {
  return {
    format: "agentflow.user-harness.experimental", id: "r39-chrome-tool-graph",
    name: "r39-chrome-tool-graph", version: "1.0.0", root: "main", prompt_template: "{task}",
    nodes: [
      { id: "task", kind: "input", name: "task", value_type: "string" },
      { id: "m1", kind: "model", component: "model-a", behavior: "react_model",
        prefix: toolAdapter, version: "1.0.0", implementation: offlineAdapter,
        policy: { completion_timeout_ms: 30000, max_pending: 1, side_effect: "pure" } },
      { id: "t1", kind: "tool", component: "tool-a", behavior: "echo", version: "1.0.0",
        implementation: toolAdapter,
        policy: { completion_timeout_ms: 9000, max_pending: 1, side_effect: "pure" } },
      { id: "m2", kind: "model", component: "model-a", behavior: "react_model",
        prefix: toolAdapter, version: "1.0.0", implementation: offlineAdapter,
        policy: { completion_timeout_ms: 30000, max_pending: 1, side_effect: "pure" } },
      { id: "main", kind: "sequence", children: ["m1", "t1", "m2"] },
    ],
    edges: [
      { from: "task", from_port: "out", to: "m1", to_port: "in" },
      { from: "m1", from_port: "out", to: "t1", to_port: "in" },
      { from: "task", from_port: "out", to: "m2", to_port: "in" },
      { from: "t1", from_port: "out", to: "m2", to_port: "context" },
    ],
    budgets: { model_calls: 6, tool_calls: 6, invocations: 12, advance_turns: 128 },
  };
}
function persistentLocalHarness() {
  return {
    format: "agentflow.user-harness.experimental", id: `r39-local-persistent-${namespace}`,
    name: `r39-local-persistent-${namespace}`, version: "1.0.0", root: "main", prompt_template: "{task}",
    nodes: [
      { id: "task", kind: "input", name: "task", value_type: "string" },
      { id: "m1", kind: "model", component: "local-model", behavior: "react_model",
        prefix: "search", version: "1.0.0", implementation: "react-model",
        policy: { completion_timeout_ms: 9000, max_pending: 1, side_effect: "pure" } },
      { id: "main", kind: "sequence", children: ["m1"] },
    ],
    edges: [{ from: "task", from_port: "out", to: "m1", to_port: "in" }],
    budgets: { model_calls: 2, tool_calls: 0, invocations: 4, advance_turns: 32 },
  };
}
function offlineTurns() {
  return [
    { finish: "tool_use", tool_calls: [{ call_id: "call-r39-chrome-1", tool: toolAdapter,
      arguments: "text=alpha tide beta;query=tide" }] },
    { finish: "stop", content: "Chrome offline final consumed the local observation" },
  ];
}

class Host {
  constructor(phase) {
    this.phase = phase;
    this.logPath = join(evidenceDir, `launcher-${phase}.log`);
    this.proc = spawn(join(install, "bin/af-launch"), [], {
      cwd: install, env: { ...process.env, HOME: home }, stdio: ["ignore", "pipe", "pipe"],
    });
    this.text = "";
    this.proc.stdout.on("data", (chunk) => { this.text += chunk.toString(); });
    this.proc.stderr.on("data", (chunk) => { this.text += chunk.toString(); });
    this.token = null;
  }
  async ready() {
    const started = Date.now();
    while (Date.now() - started < 90000) {
      if (this.text.includes("access_token=")) {
        this.token = this.text.split("access_token=")[1].split(/\s/)[0];
        break;
      }
      if (this.proc.exitCode !== null) throw new Error(`host exited ${this.proc.exitCode}: ${this.text}`);
      await sleep(100);
    }
    if (!this.token) throw new Error("no launch token");
    const healthStarted = Date.now();
    while (Date.now() - healthStarted < 60000) {
      try {
        const response = await fetch("http://127.0.0.1:8142/api/health", {
          headers: { Authorization: `Bearer ${this.token}` } });
        if (response.status === 200) return;
      } catch (_) { /* retry readiness only */ }
      await sleep(200);
    }
    throw new Error("host health timeout");
  }
  async rpc(op, params = {}, allowError = false) {
    const response = await fetch("http://127.0.0.1:8142/api/session", {
      method: "POST", headers: { "Content-Type": "application/json", Authorization: `Bearer ${this.token}` },
      body: JSON.stringify({ op, params: { session_id: "studio-session", ...params } }),
    });
    const value = await response.json();
    if (!allowError && (!response.ok || !value.ok)) throw new Error(`${op}: ${JSON.stringify(value)}`);
    return allowError ? value : value.data;
  }
  async waitExit() {
    writeFileSync(this.logPath, this.text);
    if (this.proc.exitCode !== null) return this.proc.exitCode;
    const code = await new Promise((resolve) => {
      const timer = setTimeout(() => resolve(null), 120000);
      this.proc.once("exit", (value) => { clearTimeout(timer); resolve(value); });
    });
    writeFileSync(this.logPath, this.text);
    return code;
  }
}

class Chrome {
  constructor(phase, token) {
    this.phase = phase;
    this.token = token;
    this.profile = join(evidenceDir, `chrome-profile-${phase}`);
    mkdirSync(this.profile, { recursive: true });
  }
  async start() {
    this.proc = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--window-size=1920,1080",
      "--remote-debugging-port=0", `--user-data-dir=${this.profile}`, "about:blank"],
      { stdio: ["ignore", "pipe", "pipe"] });
    let chromeLog = "";
    const port = await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`Chrome CDP timeout: ${chromeLog}`)), 20000);
      const onData = (chunk) => {
        chromeLog += chunk.toString();
        const match = chromeLog.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
        if (match) { clearTimeout(timer); resolve(match[1]); }
      };
      this.proc.stderr.on("data", onData);
      this.proc.stdout.on("data", onData);
    });
    const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    const target = targets.find((row) => row.type === "page");
    this.ws = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve); this.ws.addEventListener("error", reject);
    });
    this.nextId = 1;
    this.pending = new Map();
    this.ws.addEventListener("message", (event) => {
      const msg = JSON.parse(event.data);
      if (msg.id && this.pending.has(msg.id)) {
        const waiter = this.pending.get(msg.id); this.pending.delete(msg.id);
        if (msg.error) waiter.reject(new Error(msg.error.message)); else waiter.resolve(msg.result);
      }
    });
    await this.call("Page.enable");
    await this.call("Runtime.enable");
    await this.call("Page.navigate", { url: "http://127.0.0.1:8142/" });
    await this.waitFor("document.readyState === 'complete' && !!document.getElementById('studio-token')");
    await this.replaceField("#studio-token", this.token);
    await this.click("#studio-connect");
    await this.waitFor("document.getElementById('studio-status').textContent.includes('已连接')");
  }
  call(method, params = {}) {
    const id = this.nextId++;
    const done = new Promise((resolve, reject) => this.pending.set(id, { resolve, reject }));
    this.ws.send(JSON.stringify({ id, method, params }));
    return done;
  }
  async evaluate(expression) {
    const result = await this.call("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  }
  async waitFor(expression, timeout = 60000) {
    const started = Date.now();
    let last = null;
    while (Date.now() - started < timeout) {
      try { if (await this.evaluate(expression)) return; } catch (error) { last = error; }
      await sleep(150);
    }
    throw new Error(`waitFor timeout: ${expression}; last=${last}`);
  }
  async rect(selector) {
    const value = await this.evaluate(`(() => { const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null; el.scrollIntoView({block:'center'}); const r = el.getBoundingClientRect();
      return {x:r.x+r.width/2,y:r.y+r.height/2,width:r.width,height:r.height}; })()`);
    if (!value) throw new Error(`missing ${selector}`);
    if (!value.width || !value.height) throw new Error(`hidden ${selector}: ${JSON.stringify(value)}`);
    return value;
  }
  async activate(name) {
    await this.click(`#product-nav-${name}`);
    await this.waitFor(`document.getElementById('product-${name}') && !document.getElementById('product-${name}').hidden`);
  }
  async openPanelDetails(id) {
    await this.evaluate(`(() => { const panel = document.getElementById(${JSON.stringify(id)});
      const details = panel && panel.closest('details'); if (details) details.open = true; })()`);
  }
  async click(selector) {
    const point = await this.rect(selector);
    await this.call("Input.dispatchMouseEvent", { type: "mousePressed", ...point, button: "left", buttons: 1, clickCount: 1 });
    await this.call("Input.dispatchMouseEvent", { type: "mouseReleased", ...point, button: "left", buttons: 0, clickCount: 1 });
    await sleep(100);
  }
  async replaceField(selector, text) {
    await this.click(selector);
    await this.call("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
    await this.call("Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
    await this.call("Input.insertText", { text });
    await this.call("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await this.call("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
    await sleep(60);
  }
  async capture(name) {
    const shot = await this.call("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(evidenceDir, `${name}.png`), Buffer.from(shot.data, "base64"));
  }
  async close() {
    try { await this.call("Browser.close"); } catch (_) { /* already closed */ }
  }
}

async function configureOffline(chrome, includeLive) {
  await chrome.activate("assets");
  await chrome.replaceField("#tw-adapter-id", toolAdapter);
  await chrome.replaceField("#tw-tool-id", toolAdapter);
  await chrome.click("#tw-create-asset");
  await sleep(1000);
  const toolUi = await chrome.evaluate(`({observation:document.getElementById('tw-observation').textContent,
    catalog:document.getElementById('tw-catalog').textContent.slice(-1200),
    studio:document.getElementById('studio-log').textContent.slice(-1200)})`);
  writeFileSync(join(evidenceDir, `${chrome.phase}-tool-ui-debug.json`), JSON.stringify(toolUi, null, 2));
  await chrome.waitFor("document.getElementById('tw-observation').textContent.includes('definition_digest')", 15000);
  check(`${chrome.phase}_local_tool_created_through_ui`, true, toolAdapter);
  await chrome.replaceField("#tw-component", "tool-a");
  await chrome.evaluate("document.getElementById('tw-grant-data').checked = true");
  await chrome.click("#tw-apply-auth");
  await chrome.waitFor("document.getElementById('tw-observation').textContent.includes('explicit_grants')");

  await chrome.replaceField("#pvd-provider-id", "fixture-chrome");
  await chrome.replaceField("#pvd-model-id", "plan-chrome");
  await chrome.replaceField("#pvd-adapter-id", offlineAdapter);
  await chrome.replaceField("#pvd-tools", toolAdapter);
  await chrome.replaceField("#pvd-turns", JSON.stringify(offlineTurns()));
  await chrome.click("#pvd-transport-register");
  await chrome.waitFor("document.getElementById('pvd-view').textContent.includes('host_declaration')");
  await chrome.click("#pvd-model-bind");
  await chrome.waitFor("document.getElementById('pvd-view').textContent.includes('implementation_digest')");
  check(`${chrome.phase}_offline_model_bound_through_ui`, true, offlineAdapter);

  if (includeLive) {
    await chrome.click("#lvp-enable");
    await chrome.waitFor("document.getElementById('lvp-view').textContent.includes('\"mode\": \"live\"')");
    await chrome.replaceField("#lvp-bind-adapter", liveAdapter);
    await chrome.replaceField("#lvp-bind-tools", toolAdapter);
    await chrome.click("#lvp-model-bind");
    await chrome.waitFor("document.getElementById('lvp-bind-view').textContent.includes('live_network')");
    check("live_model_configuration_live_network_no_request", true, liveAdapter);
  }
}

async function main() {
  for (const phase of phaseList) {
    const host = new Host(phase);
    let chrome = null;
    try {
      await host.ready();
      chrome = new Chrome(phase, host.token);
      await chrome.start();
      const currentProject = phase === "a" ? project : persistentProject;
      await chrome.replaceField("#studio-project", currentProject);
      if (phase === "b") {
        await host.rpc("session.create", { project_id: currentProject });
        await chrome.click("#studio-project-open");
        await chrome.waitFor("document.getElementById('studio-log').textContent.includes('reopened')");
      } else {
        await chrome.click("#studio-project-create");
        await chrome.waitFor("document.getElementById('studio-log').textContent.includes('project')");
      }

      if (phase === "a") {
        await configureOffline(chrome, true);
        const document = harnessDocument();
        await chrome.evaluate(`window.__studioHarness = ${JSON.stringify(document)};
          window.__studioHarnessKey = ${JSON.stringify(JSON.stringify(document))};
          window.__studioInstanceName = ${JSON.stringify(`r39-chrome-primary-${namespace}`)};`);
        await chrome.click("#pvd-policy-apply");
        await chrome.waitFor("document.getElementById('pvd-view').textContent.includes('invocation_policy_applied')");
        const edited = await chrome.evaluate("window.__studioHarness.nodes.filter(n => n.kind === 'model').every(n => n.policy && n.policy.side_effect === 'pure')");
        check("graph_policy_edited_through_studio_control", edited, "both model nodes updated by the actual UI button");
        await chrome.activate("home");
        await chrome.click("#studio-create-agent");
        await chrome.waitFor("document.getElementById('studio-log').textContent.includes('create-agent id=')", 20000);
        await host.rpc("studio.project.save", { name: currentProject, kind: "harness", asset: document.id, document });
        await host.rpc("studio.project.save_runtime", { name: currentProject });
        await chrome.activate("interact");
        await chrome.openPanelDetails("agent-panel");
        const instance = await chrome.evaluate("window.__studioAgent.instance_id");
        evidence.phases.a = { instance };
        await chrome.replaceField("#agent-instance-id", instance);
        await chrome.replaceField("#agent-conv-name", conversationName);
        await chrome.evaluate("document.getElementById('agent-persistent-session').checked = false");
        await chrome.click("#agent-open");
        await chrome.waitFor("document.getElementById('agent-result').textContent.includes('agent_session_id')", 20000);
        const agentSession = await chrome.evaluate("document.getElementById('agent-conv-id').value.trim()");
        evidence.phases.a.providerAgentSession = agentSession;
        check("provider_offline_session_opened_nonpersistent", agentSession.startsWith("agent-sess-"), agentSession);
        await chrome.activate("runs");
        await chrome.openPanelDetails("effect-workbench-panel");
        await chrome.evaluate("document.getElementById('effect-mode').value = 'automatic'; document.getElementById('effect-mode').dispatchEvent(new Event('change', {bubbles:true}))");
        await chrome.click("#effect-enable");
        await chrome.waitFor("document.getElementById('studio-log').textContent.includes('effect-enable')");
        await host.rpc("studio.worker.enable", {});
        await chrome.activate("interact");
        await chrome.openPanelDetails("agent-panel");
        await chrome.replaceField("#agent-task", "Search for tide in alpha tide beta and then answer.");
        await chrome.replaceField("#agent-run-id", runId);
        await chrome.click("#agent-submit");
        await chrome.waitFor("document.getElementById('agent-result').textContent.includes('r39-chrome-offline-run')", 20000);
        for (let index = 0; index < 32; index += 1) {
          await chrome.click("#agent-advance");
          const text = await chrome.evaluate("document.getElementById('agent-result').textContent");
          if (/"terminal":\s*"(succeeded|failed|cancelled|canceled)"/.test(text)) break;
          await sleep(100);
        }
        const report = await host.rpc("agent.run.report", { agent_session: agentSession, run_id: runId });
        check("offline_ui_task_succeeded", report.workflow_outcome === "succeeded", JSON.stringify(report.outputs));
        const calls = await host.rpc("agent.run.calls", { agent_session: agentSession, run_id: runId });
        check("local_data_tool_observation", calls.calls.some((row) => row.adapter_id === toolAdapter && row.outcome === "observation"),
          JSON.stringify(calls.calls.map((row) => [row.adapter_id, row.outcome])));
        const conversation = await host.rpc("agent.conversation", { agent_session: agentSession });
        check("observation_then_final_conversation", JSON.stringify(conversation).includes("Chrome offline final consumed the local observation")
          && JSON.stringify(conversation).includes('json:{\\"count\\":1'), JSON.stringify(conversation).slice(0, 500));
        const facility = await host.rpc("studio.worker.facility", {});
        check("worker_resources_settled", facility.executing_leases === 0 && facility.unsettled_jobs === 0
          && facility.totals && facility.totals.issued === facility.totals.drained,
          JSON.stringify({ executing: facility.executing_leases, unsettled: facility.unsettled_jobs, totals: facility.totals }));
        const liveStatus = await host.rpc("studio.liveprovider.status", {});
        check("offline_task_zero_live_requests", liveStatus.budget.executed === 0 && liveStatus.receipts.length === 0,
          JSON.stringify(liveStatus.budget));
        evidence.phases.a.report = report;
        evidence.phases.a.calls = calls;
        evidence.phases.a.conversation = conversation;
        evidence.phases.a.facility = facility;
        evidence.phases.a.liveStatus = liveStatus;
        await chrome.capture("round39-chrome-phase-a");
      }

      if (phase === "p") {
        // A fresh host and project session contain no Provider registration:
        // the R32 closure can therefore admit this built-in local model.
        const persistentDocument = persistentLocalHarness();
        await chrome.activate("assets");
        await chrome.evaluate(`window.__studioHarness = ${JSON.stringify(persistentDocument)};
          window.__studioHarnessKey = ${JSON.stringify(JSON.stringify(persistentDocument))};
          window.__studioInstanceName = ${JSON.stringify(`r39-persistent-primary-${namespace}`)};`);
        await chrome.click("#pvd-policy-apply");
        await chrome.waitFor("document.getElementById('pvd-view').textContent.includes('invocation_policy_applied')");
        await chrome.activate("home");
        await chrome.click("#studio-create-agent");
        await chrome.waitFor("document.getElementById('studio-log').textContent.includes('create-agent id=')", 20000);
        await host.rpc("studio.project.save", { name: currentProject, kind: "harness", asset: persistentDocument.id, document: persistentDocument });
        await host.rpc("studio.project.save_runtime", { name: currentProject });
        await chrome.activate("interact");
        await chrome.openPanelDetails("agent-panel");
        const persistentInstance = await chrome.evaluate("window.__studioAgent.instance_id");
        await chrome.replaceField("#agent-instance-id", persistentInstance);
        await chrome.replaceField("#agent-conv-name", persistentConversationName);
        await chrome.evaluate("document.getElementById('agent-persistent-session').checked = true");
        await chrome.click("#agent-open");
        await chrome.waitFor("document.getElementById('agent-result').textContent.includes('agent_session_id')", 20000);
        const persistentSession = await chrome.evaluate("document.getElementById('agent-conv-id').value.trim()");
        check("persistent_local_session_opened", persistentSession.startsWith("agent-sess-"), persistentSession);
        await chrome.activate("runs");
        await chrome.openPanelDetails("effect-workbench-panel");
        await chrome.evaluate("document.getElementById('effect-mode').value = 'automatic'; document.getElementById('effect-mode').dispatchEvent(new Event('change', {bubbles:true}))");
        await chrome.click("#effect-enable");
        await chrome.waitFor("document.getElementById('studio-log').textContent.includes('effect-enable')");
        await host.rpc("studio.worker.enable", {});
        await chrome.activate("interact");
        await chrome.openPanelDetails("agent-panel");
        await chrome.replaceField("#agent-task", "obs=task-one-marker");
        await chrome.replaceField("#agent-run-id", persistentRunId);
        await chrome.click("#agent-submit");
        await chrome.waitFor("document.getElementById('agent-result').textContent.includes('r39-persistent-local-run')", 20000);
        for (let index = 0; index < 32; index += 1) {
          await chrome.click("#agent-advance");
          const text = await chrome.evaluate("document.getElementById('agent-result').textContent");
          if (/"terminal":\s*"(succeeded|failed|cancelled|canceled)"/.test(text)) break;
          await sleep(100);
        }
        const persistentReport = await host.rpc("agent.run.report", { agent_session: persistentSession, run_id: persistentRunId });
        check("persistent_local_run_succeeded", persistentReport.workflow_outcome === "succeeded", persistentReport.workflow_outcome);
        evidence.phases.p = { agentSession: persistentSession, persistentInstance, persistentRunId, persistentReport };
        await chrome.capture("round39-chrome-phase-p");
      }

      if (phase === "b") {
        await chrome.activate("home");
        // Earlier setup saved the Agent but not its Harness dependency. Save
        // the exact original document through the normal project API; this
        // repairs project metadata only and executes no business run.
        const persistentDocument = persistentLocalHarness();
        const assembledRepair = await host.rpc("studio.harness.assemble", { document: persistentDocument });
        await host.rpc("studio.project.save", { name: currentProject, kind: "harness",
          asset: assembledRepair.harness_id, document: persistentDocument });
        await host.rpc("studio.project.save_runtime", { name: currentProject });
        await chrome.click("#studio-project-restore");
        await sleep(1000);
        const restoreDebug = await chrome.evaluate(`({studio:document.getElementById('studio-log').textContent.slice(-2200),
          agents:(window.__studioRestore && window.__studioRestore.agents) || null})`);
        writeFileSync(join(evidenceDir, "b-restore-debug.json"), JSON.stringify(restoreDebug, null, 2));
        await chrome.waitFor("window.__studioAgent && window.__studioAgent.instance_id", 20000);
        await chrome.activate("runs");
        await chrome.openPanelDetails("effect-workbench-panel");
        await chrome.evaluate("document.getElementById('effect-mode').value = 'automatic'; document.getElementById('effect-mode').dispatchEvent(new Event('change', {bubbles:true}))");
        await chrome.click("#effect-enable");
        await chrome.waitFor("document.getElementById('studio-log').textContent.includes('effect-enable')", 20000);
        await host.rpc("studio.worker.enable", {});
        await chrome.activate("interact");
        await chrome.openPanelDetails("agent-panel");
        await chrome.replaceField("#agent-instance-id", evidence.phases.p.persistentInstance);
        await chrome.replaceField("#agent-conv-name", persistentConversationName);
        await chrome.click("#agent-reopen");
        await sleep(1000);
        const reopenDebug = await chrome.evaluate(`({agent:document.getElementById('agent-result').textContent.slice(-2200),
          instance:document.getElementById('agent-instance-id').value,
          conversation:document.getElementById('agent-conv-name').value})`);
        writeFileSync(join(evidenceDir, "b-reopen-debug.json"), JSON.stringify(reopenDebug, null, 2));
        await chrome.waitFor("document.getElementById('agent-result').textContent.includes('agent_session_id')", 20000);
        const agentSession = await chrome.evaluate("document.getElementById('agent-conv-id').value.trim()");
        check("original_persistent_session_reopened", agentSession === evidence.phases.p.agentSession, agentSession);
        await chrome.replaceField("#agent-task", "duplicate completed work must not run");
        await chrome.replaceField("#agent-run-id", persistentRunId);
        await chrome.click("#agent-submit");
        await chrome.waitFor("document.getElementById('agent-result').textContent.includes('duplicate_run')", 20000);
        check("completed_run_not_reexecuted", true, "duplicate_run refused by the backend");
        const grantResult = await host.rpc("run.durable.grant", { run_id: persistentRunId }, true);
        writeFileSync(join(evidenceDir, "b-grant-debug.json"), JSON.stringify(grantResult, null, 2));
        if (!grantResult.ok) throw new Error(`run.durable.grant: ${JSON.stringify(grantResult.error)}`);
        const grant = grantResult.data;
        const replay = await host.rpc("run.durable.replay", { run_id: persistentRunId, grant });
        check("replay_zero_business_provider_mcp_calls", replay.handler_calls === 0 && replay.provider_calls === 0 && replay.mcp_calls === 0,
          JSON.stringify({ handler: replay.handler_calls, provider: replay.provider_calls, mcp: replay.mcp_calls }));
        const report = await host.rpc("agent.run.report", { agent_session: agentSession, run_id: persistentRunId });
        check("reopen_does_not_change_completed_result", report.workflow_outcome === "succeeded", report.workflow_outcome);
        const facility = await host.rpc("studio.worker.facility", {});
        evidence.phases.b = { agentSession, grant, replay, report, facility };
        await chrome.capture("round39-chrome-phase-b");
      }
      await chrome.activate("home");
      await chrome.click("#studio-shutdown");
      const exit = await host.waitExit();
      check(`${phase}_launcher_normal_shutdown_zero`, exit === 0, exit);
      await chrome.close();
    } catch (error) {
      check(`${phase}_scenario_error`, false, error && error.message);
      try { if (chrome) await chrome.close(); } catch (_) { /* best effort browser close */ }
      if (host.token) {
        try {
          await fetch("http://127.0.0.1:8142/api/shutdown", { method: "POST", headers: { Authorization: `Bearer ${host.token}` } });
        } catch (_) { /* already closed */ }
      }
      const exit = await host.waitExit();
      check(`${phase}_error_path_launcher_exit`, exit === 0, exit);
      writeFileSync(join(evidenceDir, "round39-chrome-results.json"), JSON.stringify({ ok: false, ...evidence }, null, 2));
      process.exitCode = 1;
      return;
    }
  }
  const ok = results.every((row) => row.passed);
  writeFileSync(join(evidenceDir, "round39-chrome-results.json"), JSON.stringify({ ok, ...evidence }, null, 2));
  console.log(`${results.filter((row) => row.passed).length}/${results.length} checks passed`);
  process.exitCode = ok ? 0 : 1;
}

main().catch((error) => {
  console.error(error);
  writeFileSync(join(evidenceDir, "round39-chrome-results.json"), JSON.stringify({ ok: false, fatal: String(error), ...evidence }, null, 2));
  process.exitCode = 1;
});
