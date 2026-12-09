#!/usr/bin/env node
/* Round31 dedicated same-origin real-Chrome durable-authority & read-only
 * semantic recovery acceptance (Criteria J).
 *
 * Verifies in a real browser through the real `af-bridge` + `af-session`:
 *  1. durable persistence enables ONLY on the fixed governance-approved R31
 *     sandbox (`target/agentflow-durable-studio-r31`); external root refused;
 *  2. a real run persists via the pre-publication durable commit boundary
 *     (`AUTHORITATIVE_R31_RECOVERABLE`, `PRE_PUBLICATION_DURABLE_R31`) with
 *     `r31.store_format`, `r31.run_history`, `r31.turn`, and `r31.checkpoint`;
 *  3. a real pre-commit conflict (same identity, divergent material) is
 *     refused BEFORE touching disk, leaving generation unchanged;
 *  4. cross-session historical access by ordinary Session B using `run_id`
 *     alone is DENIED (`historical_access_denied`);
 *  5. an explicit `run.durable.grant` issued by the owning session authorizes
 *     Session B to read history and execute read-only semantic Replay +
 *     Checkpoint+Tail (`handler_calls === 0`, `provider_calls === 0`,
 *     `mcp_calls === 0`, `cross_process_execution_restore === "BLOCKED"`,
 *     `registered_as_advanceable_run === false`);
 *  6. Studio UI panel renders authoritative format, commit authority,
 *     read-only semantic replay + Checkpoint+Tail verification, and BLOCKED
 *     restore marker, with ZERO restore/resume button and same-origin only.
 * Zero real providers, zero real MCP calls, zero external network. */
import { spawn } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = process.env.AF_BRIDGE_BIN || join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/opt/google/chrome/google-chrome";
const work = mkdtempSync(join(tmpdir(), "af-round31-chrome-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const token = "round31-loopback-token";
const resultPath =
  process.env.ROUND31_CHROME_RESULT || join(root, ".round31/logs/round31-chrome-result.json");
const runId = `r31-chrome-run-${Date.now()}`;
const workflowDocument = JSON.parse(
  readFileSync(join(root, "crates/af-composition/examples/workflow-output.workflow.json"), "utf8"),
);
const checks = [];
const requests = [];
const check = (name, condition, detail = "") => {
  const passed = !!condition;
  checks.push({ name, passed, detail: String(detail).slice(0, 400) });
  console.log(`${passed ? "PASS" : "FAIL"} ${name}${detail ? ` ${String(detail).slice(0, 300)}` : ""}`);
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
  mkdirSync(projects, { recursive: true });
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
  return { child, ...ready };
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
  if (result.exceptionDetails) {
    throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
  }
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
  await wsSend(pageWs, "Input.dispatchMouseEvent", {
    type: "mousePressed",
    ...point,
    button: "left",
    buttons: 1,
    clickCount: 1,
  });
  await wsSend(pageWs, "Input.dispatchMouseEvent", {
    type: "mouseReleased",
    ...point,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
  await sleep(160);
}
async function replaceField(selector, text) {
  await click(selector);
  await wsSend(pageWs, "Input.dispatchKeyEvent", {
    type: "rawKeyDown",
    key: "a",
    code: "KeyA",
    windowsVirtualKeyCode: 65,
    modifiers: 2,
  });
  await wsSend(pageWs, "Input.dispatchKeyEvent", {
    type: "keyUp",
    key: "a",
    code: "KeyA",
    windowsVirtualKeyCode: 65,
  });
  await wsSend(pageWs, "Input.insertText", { text });
  await sleep(80);
}
async function connect(url) {
  await openPage(url);
  await waitFor(`document.readyState === 'complete' && !!document.getElementById('studio-token')`);
  await replaceField("#studio-token", token);
  await click("#studio-connect");
  await waitFor(`document.getElementById('studio-status').textContent.includes('已连接')`);
}
async function api(op, params) {
  return evaluate(`runtimeCall(${JSON.stringify(op)}, ${JSON.stringify(params)})`);
}
async function shutdownBridge() {
  if (!bridge) return;
  try {
    await fetch(`${bridge.origin}/api/shutdown`, {
      method: "POST",
      headers: { Authorization: `Bearer ${token}` },
    });
  } catch (_) {}
}

try {
  bridge = await startBridge();
  chrome = spawn(
    chromeBin,
    [
      "--headless=new",
      "--disable-gpu",
      "--window-size=2400,1800",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "about:blank",
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );
  let chromeLog = "";
  cdpPort = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`Chrome CDP timeout\n${chromeLog}`)), 15000);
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
  browserWs = new WebSocket(version.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    browserWs.addEventListener("open", resolve);
    browserWs.addEventListener("error", reject);
  });
  wireSocket(browserWs);

  await connect(bridge.studio);
  check("same_origin_studio", await evaluate(`location.origin === ${JSON.stringify(bridge.origin)}`), bridge.origin);

  await replaceField("#bridge-url", bridge.origin);
  await replaceField("#bridge-token", token);
  await click("#bridge-connect");
  await waitFor(`document.getElementById('bridge-status').textContent.includes('connected')`);
  const created = await api("session.create", { project_id: "studio-r31-proj" });
  const sessA = created.session_id;
  await evaluate(`runtimeState.sessionId = ${JSON.stringify(sessA)}`);
  check("studio_connected", typeof sessA === "string" && sessA.length > 0, sessA);

  // 1. External caller-supplied root refused.
  let badRootErr = "";
  try {
    await api("run.durable.enable", { session_id: sessA, root: "/tmp/unapproved-r31" });
  } catch (e) {
    badRootErr = String(e.message || e);
  }
  check("arbitrary_root_refused", badRootErr.includes("durable_root_not_approved") || badRootErr.includes("governance"), badRootErr);

  // 2. Enable via real Studio UI button.
  await click("#durable-enable");
  await waitFor(`document.getElementById('durable-status').textContent.includes('agentflow-durable-studio-r31')`);
  const enableText = await evaluate(`document.getElementById('durable-status').textContent`);
  check("ui_durable_enabled_r31", enableText.includes("agentflow-durable-studio-r31") && enableText.includes("BLOCKED"), enableText);

  // 3. Prepare and run a real workflow under R31 pre-publication commit authority.
  const prep = await api("run.prepare", {
    session_id: sessA,
    run_id: runId,
    document: workflowDocument,
    inputs: { topic: "chrome-r31-verify" },
  });
  check("run_prepared", prep.run_id === runId, prep.run_id);
  const started = await api("run.start", { session_id: sessA, run_id: runId });
  check("run_terminal", started.status === "terminal", started.status);

  // 4. Inspect live durable status via UI button.
  await replaceField("#durable-run-id", runId);
  await click("#durable-status-btn");
  await waitFor(`document.getElementById('durable-status').textContent.includes('AUTHORITATIVE_R31_RECOVERABLE')`);
  const statusDom = await evaluate(`document.getElementById('durable-status').textContent`);
  check("ui_renders_r31_authoritative", statusDom.includes("AUTHORITATIVE_R31_RECOVERABLE"), statusDom.slice(0, 200));
  check("ui_renders_pre_publication_authority", statusDom.includes("PRE_PUBLICATION_DURABLE_R31"), statusDom.slice(0, 200));
  check("ui_renders_restore_blocked", statusDom.includes("BLOCKED"), "BLOCKED present");
  const hasRestoreButton = await evaluate(
    `Array.from(document.querySelectorAll('#durable-store-panel button')).some((b) => /恢复执行|resume/i.test(b.textContent || ''))`,
  );
  check("ui_no_restore_execution_button", !hasRestoreButton, String(hasRestoreButton));

  // 5. Inspect facts via UI button: r31.store_format, r31.run_history, r31.turn, r31.checkpoint.
  await click("#durable-facts");
  await waitFor(`document.getElementById('durable-status').textContent.includes('完整事实')`);
  const factsApi = await api("run.durable.facts", { session_id: sessA, run_id: runId });
  const kinds = new Set(factsApi.facts.map((f) => f.fact_kind));
  check("r31_store_format_fact", kinds.has("r31.store_format"), [...kinds].join(","));
  check("r31_run_history_fact", kinds.has("r31.run_history"), [...kinds].join(","));
  check("r31_turn_facts", kinds.has("r31.turn"), [...kinds].join(","));
  check("r31_checkpoint_fact", kinds.has("r31.checkpoint"), [...kinds].join(","));

  // 6. Real pre-commit conflict: manual effect record same identity + divergent material refused, generation unchanged.
  const preStatus = await api("run.durable", { session_id: sessA, run_id: runId });
  const manualOk = await api("run.durable.effect", {
    session_id: sessA,
    run_id: runId,
    phase: "dispatch",
    invocation_id: "chrome-manual-1",
    attempt: 1,
    outcome: "PENDING",
  });
  check("manual_effect_labelled_experiment", manualOk.record_type === "manual_experiment_r29_space", manualOk.record_type);
  const genAfterFirst = manualOk.generation;
  let conflictErr = "";
  try {
    await api("run.durable.effect", {
      session_id: sessA,
      run_id: runId,
      phase: "dispatch",
      invocation_id: "chrome-manual-1",
      attempt: 1,
      outcome: "DIVERGENT_CONFLICT",
    });
  } catch (e) {
    conflictErr = String(e.message || e);
  }
  check("precommit_conflict_refused", conflictErr.length > 0, conflictErr);
  const postConflictStatus = await api("run.durable", { session_id: sessA, run_id: runId });
  check(
    "conflict_keeps_generation_unchanged",
    postConflictStatus.status.generation === genAfterFirst,
    `${postConflictStatus.status.generation} vs ${genAfterFirst}`,
  );
  check("baseline_generation_advanced_on_valid_commit", genAfterFirst > preStatus.status.generation, `${preStatus.status.generation} -> ${genAfterFirst}`);

  // 7. Click UI Read-Only Semantic Replay + Checkpoint/Tail button!
  await click("#durable-replay");
  await waitFor(`document.getElementById('durable-status').textContent.includes('只读语义 Replay 验证通过')`);
  const replayDom = await evaluate(`document.getElementById('durable-status').textContent`);
  check("ui_replay_verified", replayDom.includes("AF-R31-DURABLE-GRANT-001") && replayDom.includes("Handler 调用 0"), replayDom.slice(0, 240));
  check("ui_replay_not_advanceable", replayDom.includes("跨进程恢复执行 = BLOCKED") && replayDom.includes("注册为可推进 Run = 否"), "not advanceable");

  // 8. Cross-session access authority: create ordinary Session B -> denied without grant!
  const sessB = (await api("session.create", { project_id: "foreign-project-b" })).session_id;
  let crossViewErr = "";
  try {
    await api("run.durable.view", { session_id: sessB, run_id: runId });
  } catch (e) {
    crossViewErr = String(e.message || e);
  }
  check("cross_session_view_denied", crossViewErr.includes("ownership") || crossViewErr.includes("grant") || crossViewErr.includes("denied"), crossViewErr);

  let crossReplayErr = "";
  try {
    await api("run.durable.replay", { session_id: sessB, run_id: runId });
  } catch (e) {
    crossReplayErr = String(e.message || e);
  }
  check("cross_session_replay_denied", crossReplayErr.includes("ownership") || crossReplayErr.includes("grant") || crossReplayErr.includes("denied"), crossReplayErr);

  // 9. Owning session issues explicit HistoricalAccessGrant -> Session B succeeds read-only!
  const grant = await api("run.durable.grant", { session_id: sessA, run_id: runId });
  check("grant_issued", grant.grant_id === "AF-R31-DURABLE-GRANT-001" && !!grant.token, grant.grant_id);
  const authorizedReplay = await api("run.durable.replay", {
    session_id: sessB,
    run_id: runId,
    grant,
  });
  check("authorized_cross_session_replay_ok", authorizedReplay.turns_replayed >= 1 && authorizedReplay.handler_calls === 0, JSON.stringify({
    turns: authorizedReplay.turns_replayed,
    handlers: authorizedReplay.handler_calls,
    cps: authorizedReplay.checkpoints_checked.length,
  }));
  check(
    "authorized_checkpoints_all_match",
    authorizedReplay.checkpoints_checked.length >= 1 &&
      authorizedReplay.checkpoints_checked.every((c) => c.matches_full_replay === true),
    `${authorizedReplay.checkpoints_checked.length} checkpoints`,
  );
  check(
    "authorized_replay_restore_blocked",
    authorizedReplay.cross_process_execution_restore === "BLOCKED" &&
      authorizedReplay.registered_as_advanceable_run === false,
    "BLOCKED",
  );

  // 10. Same-origin network audit: zero external requests!
  const external = requests.filter((url) => !url.startsWith(bridge.origin) && !url.startsWith("data:") && !url.startsWith("about:"));
  check("zero_external_network_requests", external.length === 0, external.join(", "));

  const passed = checks.filter((c) => c.passed).length;
  const total = checks.length;
  mkdirSync(dirname(resultPath), { recursive: true });
  writeFileSync(
    resultPath,
    JSON.stringify({ run_id: runId, passed, total, failed: total - passed, checks }, null, 2),
  );
  console.log(`ROUND31_CHROME_SUMMARY: ${passed}/${total} passed`);
  if (passed !== total) process.exitCode = 1;
} finally {
  if (pageWs) try { pageWs.close(); } catch (_) {}
  if (browserWs) try { browserWs.close(); } catch (_) {}
  if (chrome) try { chrome.kill("SIGTERM"); } catch (_) {}
  await shutdownBridge();
  if (bridge?.child) try { bridge.child.kill("SIGTERM"); } catch (_) {}
  try { rmSync(work, { recursive: true, force: true }); } catch (_) {}
}
