#!/usr/bin/env node
/* Round32 same-origin real-Chrome recovery workbench acceptance.
 * Real sequential af-resume-r32 and af-bridge processes, normal close/reopen,
 * fenced takeover and same-Run continuation; Unknown/forged grant refusal.
 * Zero Provider/MCP/external network/credentials. */
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = process.env.AF_BRIDGE_BIN || join(root, "target/debug/af-bridge");
const resumeBin = process.env.AF_RESUME_R32_BIN || join(root, "target/debug/af-resume-r32");
const chromeBin = process.env.CHROME_BIN || "/opt/google/chrome/google-chrome";
const work = join(root, "target/r32-chrome-work");
rmSync(work, { recursive: true, force: true });
rmSync(join(root, "target/agentflow-r32-studio"), { recursive: true, force: true });
mkdirSync(work, { recursive: true });
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const approved = join(root, "target/agentflow-r32-studio/approved");
const runRoot = join(approved, "runs");
const token = "round32-loopback-token";
const resultPath = process.env.ROUND32_CHROME_RESULT || join(root, ".round32/logs/round32-chrome-result.json");
const checks = [];
const requests = [];
const check = (name, condition, detail = "") => {
  const passed = !!condition;
  checks.push({ name, passed, detail: String(detail).slice(0, 500) });
  console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` ${String(detail).slice(0, 300)}` : ""}`);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let bridge = null;
let chrome = null;
let browserWs = null;
let pageWs = null;
let cdpPort = null;
let nextId = 1;
const pending = new Map();

function runFixture(mode, runId) {
  return new Promise((resolve, reject) => {
    const child = spawn(resumeBin, [mode, "--approved-root", approved, "--run-root", runRoot, "--run-id", runId], {
      cwd: root, stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => { stdout += chunk; });
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    child.once("error", reject);
    child.once("close", (code, signal) => {
      writeFileSync(join(work, `${runId}-${mode}-stdout.log`), stdout);
      writeFileSync(join(work, `${runId}-${mode}-stderr.log`), stderr);
      if (code !== 0) return reject(new Error(`${mode} exit ${code}/${signal}: ${stdout}\n${stderr}`));
      const report = JSON.parse(stdout);
      resolve({ report, pid: child.pid, exitCode: code });
    });
  });
}
function startBridge() {
  mkdirSync(projects, { recursive: true });
  const child = spawn(bridgeBin, ["--studio", "--port", "0", "--token", token, "--projects", projects], {
    cwd: root, stdio: ["ignore", "pipe", "pipe"],
  });
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("bridge start timeout")), 15000);
    let buffer = "";
    child.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      const readyLine = buffer.split("\n").find((line) => line.startsWith("bridge_ready="));
      const studioLine = buffer.split("\n").find((line) => line.startsWith("studio_url="));
      if (readyLine && studioLine) {
        clearTimeout(timer);
        resolve({ child, origin: readyLine.slice(13).trim(), studio: studioLine.slice(11).trim() });
      }
    });
    child.stderr.on("data", (chunk) => reject(new Error(chunk.toString())));
    child.once("error", reject);
  });
}
async function stopBridge() {
  if (!bridge) return;
  const child = bridge.child;
  try { await fetch(`${bridge.origin}/api/shutdown`, { method: "POST", headers: { Authorization: `Bearer ${token}` } }); } catch (_) {}
  const code = await new Promise((resolve) => child.once("close", resolve));
  check("bridge_normal_close_reaped", code === 0, `exit=${code}`);
  bridge = null;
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
  const result = await wsSend(pageWs, "Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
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
  await sleep(180);
}
async function replaceField(selector, text) {
  await click(selector);
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  await wsSend(pageWs, "Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65 });
  await wsSend(pageWs, "Input.insertText", { text });
  await sleep(80);
}
async function connectStudio() {
  await openPage(bridge.studio);
  await waitFor(`document.readyState === 'complete' && !!document.getElementById('studio-token')`);
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitFor(`document.getElementById('studio-status').textContent.includes('已连接')`);
  await replaceField("#bridge-url", bridge.origin);
  await replaceField("#bridge-token", token);
  await click("#bridge-connect");
  await waitFor(`document.getElementById('bridge-status').textContent.includes('connected')`);
  const created = await api("session.create", { session_id: "sess-r32-a", project_id: "proj-r32-a" });
  await evaluate(`runtimeState.sessionId = ${JSON.stringify(created.session_id)}`);
  check("studio_session_connected", created.session_id === "sess-r32-a", created.session_id);
}
async function api(op, params) {
  return evaluate(`runtimeCall(${JSON.stringify(op)}, {session_id: runtimeState.sessionId, ...${JSON.stringify(params)}})`);
}
async function apiError(op, params) {
  try { await api(op, params); return null; } catch (error) { return String(error.message || error); }
}

try {
  bridge = await startBridge();
  chrome = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--window-size=2400,1800", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "pipe", "pipe"] });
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
  });
  const version = await (await fetch(`http://127.0.0.1:${cdpPort}/json/version`)).json();
  browserWs = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    browserWs.addEventListener("open", resolve);
    browserWs.addEventListener("error", reject);
  });
  wireSocket(browserWs);

  const runId = "r32-studio-run";
  const processA = await runFixture("process-a", runId);
  check("process_a_real_close", processA.report.normal_controlled_close === true && processA.exitCode === 0, `pid=${processA.pid}`);
  await connectStudio();
  check("same_origin_studio", await evaluate(`location.origin === ${JSON.stringify(bridge.origin)}`), bridge.origin);
  await replaceField("#r32-run-id", runId);
  await replaceField("#r32-old-exit-pid", String(processA.pid));
  await replaceField("#r32-old-exit-code", "0");
  await click("#r32-status-btn");
  await sleep(500);
  console.log("R32 status panel:", await evaluate(`document.getElementById('r32-recovery-status').textContent`));
  await waitFor(`document.getElementById('r32-recovery-status').textContent.includes('只读可恢复性检查完成')`);
  const before = await api("run.r32.status", { run_id: runId });
  check("readonly_recoverable_owner_released", before.owner_released === true && before.owner_generation === 1, JSON.stringify(before));
  check("takeover_initially_disabled", await evaluate(`document.getElementById('r32-takeover-btn').disabled && document.getElementById('r32-advance-btn').disabled`));
  check("readonly_zero_execution", before.effect_fact_counts.receipt === 1 && before.effect_fact_counts.dispatch === 1);

  await stopBridge();
  bridge = await startBridge();
  await connectStudio();
  await replaceField("#r32-run-id", runId);
  await replaceField("#r32-old-exit-pid", String(processA.pid));
  await replaceField("#r32-old-exit-code", "0");
  await click("#r32-grant-btn");
  await waitFor(`document.getElementById('r32-takeover-btn').disabled === false`);
  await click("#r32-takeover-btn");
  await waitFor(`document.getElementById('r32-advance-btn').disabled === false`);
  const acquired = await api("run.r32.status", { run_id: runId });
  check("real_takeover_owner_gen2", acquired.owner_generation === 2 && acquired.owner_released === false, JSON.stringify(acquired));
  check("takeover_epoch_unchanged", acquired.epoch === 0 && acquired.execution_epoch_migration.includes("UNCHANGED"));
  await click("#r32-advance-btn");
  await waitFor(`document.getElementById('r32-recovery-status').textContent.includes('succeeded')`);
  const final = await api("run.r32.status", { run_id: runId });
  check("same_run_terminal_after_continue", final.owner_generation === 2 && final.turns > before.turns && final.effect_fact_counts.receipt === 3, JSON.stringify(final));
  const historyGrant = await api("run.durable.grant", { run_id: runId });
  const replay = await api("run.durable.replay", { run_id: runId, grant: historyGrant });
  check("restored_full_replay_matches", replay.turns_replayed === final.turns && replay.handler_calls === 0 && replay.registered_as_advanceable_run === false, JSON.stringify(replay));
  check("checkpoint_tail_verified", replay.checkpoints_checked.length > 0 && replay.checkpoints_checked.every((row) => row.matches_full_replay), replay.checkpoints_checked.length);

  const unknownId = "r32-studio-unknown";
  const unknownA = await runFixture("unknown-a", unknownId);
  await replaceField("#r32-run-id", unknownId);
  await replaceField("#r32-old-exit-pid", String(unknownA.pid));
  await replaceField("#r32-old-exit-code", "0");
  await click("#r32-status-btn");
  await waitFor(`document.getElementById('r32-recovery-status').textContent.includes('RecoveryBlocked')`);
  const unknownGrant = await api("run.r32.grant", { run_id: unknownId });
  const forged = structuredClone(unknownGrant.grant);
  forged.capability = "forged-capability";
  const forgedError = await apiError("run.r32.takeover", { run_id: unknownId, grant: forged, old_exit_pid: unknownA.pid, old_exit_code: 0 });
  check("forged_grant_rejected", forgedError && forgedError.includes("r32_execution_grant"), forgedError || "accepted");
  await click("#r32-grant-btn");
  await waitFor(`document.getElementById('r32-takeover-btn').disabled === false`);
  await click("#r32-takeover-btn");
  await waitFor(`document.getElementById('r32-recovery-status').textContent.includes('Unknown Effect')`);
  check("unknown_continue_disabled", await evaluate(`document.getElementById('r32-advance-btn').disabled === true`));
  const unknownAdvance = await apiError("run.advance", { run_id: unknownId, max_turns: 4 });
  check("unknown_backend_no_auto_retry", unknownAdvance && unknownAdvance.includes("run_not_running"), unknownAdvance || "advanced");
  const unknownView = await api("run.r32.status", { run_id: unknownId });
  check("unknown_fact_retained", unknownView.unknown_effects.length === 1 && unknownView.effect_fact_counts.receipt === 0, JSON.stringify(unknownView));
  check("zero_external_network", requests.every((url) => url.startsWith("http://127.0.0.1:") || url.startsWith("http://localhost:") || url === "about:blank" || url.startsWith("data:")), requests.join("\n"));
  const failed = checks.filter((row) => !row.passed);
  if (failed.length) throw new Error(`failed Chrome checks: ${failed.map((row) => row.name).join(", ")}`);

  writeFileSync(resultPath, JSON.stringify({ ok: true, checks, requests, process_a: processA.report, unknown_process_a: unknownA.report, before, acquired, final, unknownView }, null, 2));
  console.log(`ROUND32_CHROME_OK ${checks.length}/${checks.length}`);
} catch (error) {
  console.error(error.stack || error);
  writeFileSync(resultPath, JSON.stringify({ ok: false, error: String(error.stack || error), checks, requests }, null, 2));
  process.exitCode = 1;
} finally {
  if (browserWs) try { browserWs.close(); } catch (_) {}
  if (pageWs) try { pageWs.close(); } catch (_) {}
  if (chrome) chrome.kill("SIGTERM");
  if (bridge) {
    try { await fetch(`${bridge.origin}/api/shutdown`, { method: "POST", headers: { Authorization: `Bearer ${token}` } }); } catch (_) {}
    bridge.child.kill("SIGTERM");
  }
}
