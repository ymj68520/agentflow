#!/usr/bin/env node
/* Round28 dedicated same-origin, real-Chrome fixed local MCP acceptance. */
import { spawn } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
import { isDeepStrictEqual } from "node:util";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = process.env.AF_BRIDGE_BIN || join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/opt/google/chrome/google-chrome";
const work = mkdtempSync(join(tmpdir(), "af-round28-chrome-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const token = "round28-loopback-token";
const resultPath = process.env.ROUND28_CHROME_RESULT || join(root, ".round28/logs/20-round28-chrome-result.json");
const deliveredProject = process.env.ROUND28_PROJECT_COPY || join(root, ".round28/projects/round28-mcp");
const prelaunch = JSON.parse(readFileSync(join(root, ".round28/prelaunch-admission.json"), "utf8"));
const checks = [];
const requests = [];
const bridges = [];
const observedCallCounts = [];
const observedProcessIds = [];
const lifecycleEvidence = [];
const check = (name, condition, detail = "") => {
  const passed = !!condition;
  checks.push({ name, passed, detail: String(detail).slice(0, 2000) });
  console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` ${String(detail).slice(0, 500)}` : ""}`);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let chrome = null;
let browserWs = null;
let pageWs = null;
let bridge = null;
let cdpPort = null;
let nextId = 1;
const pending = new Map();

async function startBridge() {
  const child = spawn(bridgeBin, ["--studio", "--port", "0", "--token", token, "--projects", projects], {
    stdio: ["ignore", "pipe", "pipe"],
  });
  const ready = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("bridge start timeout")), 15000);
    let buffer = "";
    child.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      const readyLine = buffer.split("\n").find((line) => line.startsWith("bridge_ready="));
      const studioLine = buffer.split("\n").find((line) => line.startsWith("studio_url="));
      if (readyLine && studioLine) {
        clearTimeout(timer);
        resolve({ origin: readyLine.slice(13).trim(), studio: studioLine.slice(11).trim() });
      }
    });
    child.stderr.on("data", (chunk) => reject(new Error(chunk.toString())));
    child.once("error", reject);
  });
  const started = { child, ...ready };
  bridges.push(started);
  return started;
}
function wsSend(socket, method, params = {}) {
  const id = nextId++;
  const done = new Promise((resolve, reject) => pending.set(id, { resolve, reject }));
  socket.send(JSON.stringify({ id, method, params }));
  return done;
}
function wireSocket(socket) {
  socket.addEventListener("message", (event) => {
    const message = JSON.parse(event.data);
    if (message.id && pending.has(message.id)) {
      const { resolve, reject } = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) reject(new Error(message.error.message));
      else resolve(message.result);
    }
    if (message.method === "Network.requestWillBeSent") requests.push(message.params.request.url);
  });
}
async function openPage(url) {
  const { targetId } = await wsSend(browserWs, "Target.createTarget", { url: "about:blank" });
  const targets = await (await fetch(`http://127.0.0.1:${cdpPort}/json/list`)).json();
  const target = targets.find((row) => row.id === targetId);
  if (pageWs) pageWs.close();
  pageWs = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    pageWs.addEventListener("open", resolve);
    pageWs.addEventListener("error", reject);
  });
  wireSocket(pageWs);
  await wsSend(pageWs, "Page.enable");
  await wsSend(pageWs, "Runtime.enable");
  await wsSend(pageWs, "Network.enable");
  await wsSend(pageWs, "Page.navigate", { url });
}
async function evaluate(expression) {
  const result = await wsSend(pageWs, "Runtime.evaluate", {
    expression,
    returnByValue: true,
    awaitPromise: true,
  });
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
  return result.result.value;
}
async function waitFor(expression, timeoutMs = 30000) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (await evaluate(expression)) return true;
    await sleep(100);
  }
  throw new Error(`waitFor timeout: ${expression}`);
}
async function click(selector) {
  const point = await evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    if (!el) return null;
    el.scrollIntoView({block:'center'});
    const r = el.getBoundingClientRect();
    return {x:r.x+r.width/2,y:r.y+r.height/2};
  })()`);
  assert.ok(point, `missing ${selector}`);
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mousePressed", ...point, button: "left", buttons: 1, clickCount: 1 });
  await wsSend(pageWs, "Input.dispatchMouseEvent", { type: "mouseReleased", ...point, button: "left", buttons: 0, clickCount: 1 });
  await sleep(160);
}
async function replaceField(selector, text) {
  await click(selector);
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65 });
  await wsSend(pageWs, "Input.insertText", { text });
  await sleep(80);
}
async function connect(url) {
  await openPage(url);
  await waitFor(`document.readyState === 'complete' && !!document.getElementById('studio-token')`);
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitFor(`document.getElementById('studio-status').textContent.includes('已连接') && document.getElementById('studio-log').textContent.includes('health 200')`);
}
async function saveProjectCopy() {
  await evaluate(`AfToolWorkbench.refreshProjectAssets()`);
  cpSync(join(projects, "round28-mcp"), deliveredProject, { recursive: true, force: false, errorOnExist: true });
}
async function closeBridge(item) {
  if (!item) return;
  try {
    await fetch(`${item.origin}/api/shutdown`, {
      method: "POST",
      headers: { Authorization: `Bearer ${token}` },
    });
  } catch (_) {
    // The scenario's normal UI shutdown may already have closed this listener.
  }
}

try {
  bridge = await startBridge();
  chrome = spawn(chromeBin, [
    "--headless=new", "--disable-gpu", "--window-size=2400,1800",
    "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
  ], { stdio: ["ignore", "pipe", "pipe"] });
  let chromeLog = "";
  cdpPort = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`Chrome CDP timeout\n${chromeLog}`)), 15000);
    const onData = (chunk) => {
      chromeLog += chunk.toString();
      const match = chromeLog.match(/DevTools listening on ws:\/\/127\.0\.0\.1:(\d+)/);
      if (match) { clearTimeout(timer); resolve(match[1]); }
    };
    chrome.stderr.on("data", onData);
    chrome.stdout.on("data", onData);
    chrome.once("error", reject);
  });
  const version = await (await fetch(`http://127.0.0.1:${cdpPort}/json/version`)).json();
  browserWs = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    browserWs.addEventListener("open", resolve);
    browserWs.addEventListener("error", reject);
  });
  wireSocket(browserWs);

  await connect(bridge.studio);
  check("same-origin authorized Studio", await evaluate(`location.origin === ${JSON.stringify(bridge.origin)}`));
  await replaceField("#studio-project", "round28-mcp");
  await click("#studio-project-create");
  await replaceField("#studio-harness-id", "round28-mcp-agent");
  await click("#tw-mcp-register");
  await waitFor(`window.__round28Mcp && window.__round28Mcp.enabled === true && window.__round28Mcp.tools.length === 2`);
  const initial = await evaluate(`window.__round28Mcp`);
  observedProcessIds.push(initial.process_id);
  lifecycleEvidence.push(initial);
  check("fixed server identity and binary digest verified", initial.grant_id === "AF-R28-MCP-GRANT-001" && initial.contract.binary_sha256.length === 64);
  check("live launch and schemas equal prelaunch admission", isDeepStrictEqual(initial.contract, prelaunch));
  check("empty args and environment with fixed stdio", initial.contract.arguments.length === 0 && initial.contract.environment_whitelist.length === 0 && initial.contract.transport === "fixed-stdio-jsonrpc");
  check("exactly two fixed schemas discovered", initial.tools.length === 2 && initial.contract.tool_schemas.length === 2);
  check("initialize notification and discovery independently recorded", initial.message_records.map((row) => row.phase).join(",") === "initialize,initialized,discovery");
  check("one live process and no initial tool calls", initial.process_active === 1 && initial.tool_calls_attempted === 0);

  await click("#tw-prepare-task");
  check("bounded real input prepared", await evaluate(`window.__round27Task.includes('text=harbor') && window.__round27Task.includes('query=')`));
  await click("#tw-stage-tool");
  check("MCP tool staged with exact implementation", await evaluate(`AfCanvas.currentDocument().nodes.some(n => n.id === 'work' && n.implementation === 'local-mcp-round28')`));
  check("staging grants no capability", await evaluate(`!window.__studioExplicitCapabilities || !window.__studioExplicitCapabilities.includes('local_data_read')`));
  await click("#studio-save-canvas");
  await waitFor(`document.getElementById('studio-log').textContent.includes('save-canvas id=round28-mcp-agent')`);
  await click("#studio-create-agent");
  await waitFor(`document.getElementById('studio-log').textContent.includes('create-agent FAIL')`);
  check("Agent without explicit capability is refused", await evaluate(`document.getElementById('studio-log').textContent.includes('capability') && !window.__studioAgent`), await evaluate(`document.getElementById('studio-log').textContent`));
  await click("#tw-grant-data");
  await click("#tw-apply-auth");
  await click("#studio-create-agent");
  await waitFor(`!!window.__studioAgent`);
  check("explicit grant and exact pin admit Agent", await evaluate(`window.__studioExplicitCapabilities.includes('local_data_read') && window.__studioToolPins['tool-a'].definition_digest.length === 64`));
  await click("#tw-run-agent");
  await waitFor(`window.__round28LastRun && window.__round28LastRun.terminal === 'succeeded'`, 40000);
  check("real Worker to STDIO MCP run succeeded", true);
  check("real Unicode search result observed", await evaluate(`document.getElementById('tw-observation').textContent.includes('港口日志：北泊位开放')`));
  check("call evidence binds adapter and exact ToolDefinition", await evaluate(`window.__round28LastRun.calls.some(row => row.kind === 'tool' && row.outcome === 'observation' && row.adapter_id === 'local-mcp-round28' && row.tool_definition && row.tool_definition.definition_digest.length === 64)`));
  const originalDigest = await evaluate(`window.__round28LastRun.calls.find(row => row.kind === 'tool' && row.outcome === 'observation').tool_definition.definition_digest`);
  const afterFirst = await evaluate(`AfToolWorkbench.mcpStatus()`);
  observedCallCounts.push(afterFirst.tool_calls_attempted);
  lifecycleEvidence.push(afterFirst);
  check("first live call is actually accounted", afterFirst.tool_calls_attempted === 1 && afterFirst.message_records.filter((row) => row.phase === 'tool_call').length === 1);

  await click("#studio-save-canvas");
  await waitFor(`document.getElementById('studio-log').textContent.includes('save-canvas id=round28-mcp-agent')`);
  const savedTools = await evaluate(`(async () => {
    const manifest = window.__studioProjectManifest;
    const rows = [];
    for (const asset of (manifest && manifest.profiles) || []) {
      const read = await StudioWorkspace.session('studio.project.read', {
        session_id: 'studio-session', name: 'round28-mcp', kind: 'profile', asset: asset.replace(/\.profile\.json$/, ''),
      }, true);
      if (read.document && read.document.format === 'agentflow.tool-definition.experimental') rows.push(read.document);
    }
    return rows;
  })()`);
  check("two declarative MCP ToolDefinitions saved", savedTools.filter((row) => row.implementation_id === 'local-mcp-round28').length === 2, JSON.stringify(savedTools).slice(0, 500));
  check("saved tools contain no launch authority", savedTools.every((row) => !('binary_path' in row) && !('arguments' in row) && !('environment_whitelist' in row) && !('working_directory' in row) && !('binary_sha256' in row)));
  const firstClosed = await evaluate(`AfToolWorkbench.shutdownFixedMcp()`);
  lifecycleEvidence.push(firstClosed);
  check("first server closes and is reaped within deadline", firstClosed.clean_exit === true && firstClosed.reaped === true && firstClosed.io_joined === true && firstClosed.cleanup_pending === false && firstClosed.process_active === 0);
  check("first close message independently recorded", firstClosed.message_records.filter((row) => row.phase === 'shutdown').length === 1);
  await click("#studio-shutdown");
  await sleep(500);

  bridge = await startBridge();
  await connect(bridge.studio);
  await replaceField("#studio-project", "round28-mcp");
  await click("#studio-project-restore");
  await waitFor(`document.getElementById('studio-log').textContent.includes('project-restore FAIL')`);
  check("fresh restore without MCP redeclaration fails closed", await evaluate(`document.getElementById('studio-log').textContent.includes('tool_implementation_unknown') && !window.__studioRestore`), await evaluate(`document.getElementById('studio-log').textContent`));
  const withoutHost = await evaluate(`AfToolWorkbench.mcpStatus()`);
  check("failed restore starts no MCP process", withoutHost.enabled === false && withoutHost.process_active === 0);

  await click("#tw-mcp-register");
  await waitFor(`window.__round28Mcp && window.__round28Mcp.enabled === true`);
  const secondBeforeRestore = await evaluate(`window.__round28Mcp`);
  observedProcessIds.push(secondBeforeRestore.process_id);
  lifecycleEvidence.push(secondBeforeRestore);
  await click("#studio-project-restore");
  await waitFor(`!!window.__studioRestore`, 40000);
  check("explicit verified redeclaration restores two tools", await evaluate(`window.__studioRestore.mcp_tools_restored === 2 && window.__studioRestore.mcp_host_redeclared_without_respawn === true`));
  const secondAfterRestore = await evaluate(`AfToolWorkbench.mcpStatus()`);
  lifecycleEvidence.push(secondAfterRestore);
  check("restore reuses the same server process", secondAfterRestore.process_id === secondBeforeRestore.process_id && secondAfterRestore.message_records.length === 3);
  await evaluate(`AfToolWorkbench.refresh()`);
  await evaluate(`AfToolWorkbench.selectFixedMcpSearch()`);
  await click("#tw-prepare-task");
  await click("#tw-run-agent");
  await waitFor(`window.__round28LastRun && window.__round28LastRun.terminal === 'succeeded'`, 40000);
  check("fresh bridge restored execution succeeds", true);
  check("restored execution returns the same real data", await evaluate(`document.getElementById('tw-observation').textContent.includes('港口日志：北泊位开放')`));
  check("restored execution retains exact original pin", await evaluate(`window.__round28LastRun.calls.some(row => row.kind === 'tool' && row.outcome === 'observation' && row.tool_definition && row.tool_definition.definition_digest === ${JSON.stringify(originalDigest)})`));
  const afterSecond = await evaluate(`AfToolWorkbench.mcpStatus()`);
  observedCallCounts.push(afterSecond.tool_calls_attempted);
  lifecycleEvidence.push(afterSecond);
  check("second bridge has one separately accounted call", afterSecond.tool_calls_attempted === 1);
  check("all lifecycle frames and deadlines stay within grant", afterSecond.message_records.every((row) => row.request_bytes <= 65536 && row.response_bytes <= 65536 && row.elapsed_ms <= 5000 && row.outcome === 'ok'));
  const secondClosed = await evaluate(`AfToolWorkbench.shutdownFixedMcp()`);
  lifecycleEvidence.push(secondClosed);
  check("second server closes with complete cleanup", secondClosed.clean_exit === true && secondClosed.reaped === true && secondClosed.io_joined === true && secondClosed.cleanup_pending === false && secondClosed.process_active === 0);
  await saveProjectCopy();
  check("real project copy retained for independent inspection", true);
  const external = requests.filter((url) => /^https?:/.test(url) && !url.startsWith("http://127.0.0.1:"));
  check("zero browser external network requests", external.length === 0, external.join(","));
} catch (error) {
  checks.push({ name: "scenario exception", passed: false, detail: String(error && error.stack ? error.stack : error) });
  console.error(error);
} finally {
  const failed = checks.filter((row) => !row.passed).length;
  const external = requests.filter((url) => /^https?:/.test(url) && !url.startsWith("http://127.0.0.1:"));
  const evidence = {
    round: 28,
    grant_id: "AF-R28-MCP-GRANT-001",
    all_pass: checks.length > 0 && failed === 0,
    checks,
    external_network_requests: external.length,
    real_provider_requests: 0,
    mcp_live_execution: failed === 0 && checks.length > 0 ? "TESTED" : "PARTIAL",
    mcp_server_processes_observed: observedProcessIds,
    mcp_max_concurrent_server_processes: 1,
    mcp_tools_calls_observed: observedCallCounts,
    mcp_tools_calls_total_observed: observedCallCounts.reduce((sum, count) => sum + count, 0),
    mcp_lifecycle_evidence: lifecycleEvidence,
    project_copy: deliveredProject,
    checks_passed: checks.length - failed,
    checks_failed: failed,
    full_workspace_regression: "NOT_RUN_BY_POLICY",
    release_readiness: "RELEASE_BLOCKED",
  };
  writeFileSync(resultPath, `${JSON.stringify(evidence, null, 2)}\n`);
  if (pageWs) pageWs.close();
  if (browserWs) browserWs.close();
  for (const item of bridges) await closeBridge(item);
  await sleep(500);
  if (chrome) chrome.kill("SIGTERM");
  for (const item of bridges) item.child.kill("SIGTERM");
  await sleep(500);
  rmSync(work, { recursive: true, force: true, maxRetries: 8, retryDelay: 150 });
  console.log(`ROUND28_CHROME_RESULT pass=${checks.length - failed} fail=${failed} evidence=${resultPath}`);
  if (failed) process.exitCode = 1;
}
