#!/usr/bin/env node
/* Round30 dedicated same-origin, real-Chrome durable-authority acceptance.
 *
 * Proves in a real browser, through the real bridge and the real
 * compiler/admission/runtime/reducer path:
 *  1. durable persistence enables ONLY on the governance-approved r30
 *     sandbox (a caller-supplied root is refused);
 *  2. a real run's committed turns land as authoritative Round30 facts
 *     (AUTHORITATIVE_R30; full framed material with payload material,
 *     decision and command identities — not summaries);
 *  3. a REAL durable commit failure is observable end-to-end: a divergent
 *     re-record under the same effect identity is refused by the backend
 *     (DTI conflict) and the store stays consistent (generation unchanged);
 *  4. manual experiment effect facts are labelled as experiment-only and
 *     stay in their separate r29 identity space;
 *  5. illegal run ids are refused before any path is touched; a closed
 *     session's history reopens read-only from disk with identical facts,
 *     zero business execution, and the BLOCKED restore markers;
 *  6. the real UI panel renders the authoritative format, the full-fact
 *     marker and the BLOCKED markers, with no restore button.
 * Zero real providers and zero real MCP calls by construction. */
import { spawn } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = process.env.AF_BRIDGE_BIN || join(root, "target/debug/af-bridge");
const chromeBin = process.env.CHROME_BIN || "/opt/google/chrome/google-chrome";
const work = mkdtempSync(join(tmpdir(), "af-round30-chrome-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const token = "round30-loopback-token";
const resultPath = process.env.ROUND30_CHROME_RESULT || join(root, ".round30/logs/round30-chrome-result.json");
// The approved sandbox persists across invocations, so the run id is unique
// per scenario execution: a rerun never impersonates or replays an old run.
const runId = `r30-chrome-run-${Date.now()}`;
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
  await waitFor(`document.getElementById('studio-status').textContent.includes('已连接')`);
}
async function api(op, params) {
  return evaluate(`runtimeCall(${JSON.stringify(op)}, ${JSON.stringify(params)})`);
}
async function shutdownBridge() {
  if (!bridge) return;
  try {
    await fetch(`${bridge.origin}/api/shutdown`, { method: "POST", headers: { Authorization: `Bearer ${token}` } });
  } catch (_) {}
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

  await replaceField("#bridge-url", bridge.origin);
  await replaceField("#bridge-token", token);
  await click("#bridge-connect");
  await waitFor(`document.getElementById('bridge-status').textContent.includes('connected')`);
  check("runtime panel connected same-origin", true);

  // Session 1: durable persistence with the approved root only.
  const session1 = await api("session.create", {});
  check("session 1 created", !!session1.session_id, session1.session_id);
  let rootRefused = null;
  try {
    await api("run.durable.enable", { session_id: session1.session_id, root: "/tmp/attacker-chosen-root" });
  } catch (error) {
    rootRefused = String(error.message || error);
  }
  check("non-approved durable root refused", rootRefused !== null && rootRefused.includes("durable_root_not_approved"), rootRefused || "no refusal");
  const enable = await api("run.durable.enable", { session_id: session1.session_id });
  check(
    "durable persistence enabled on approved r30 sandbox",
    enable.durable_enabled === true && enable.root.includes("agentflow-durable-studio-r30") && enable.format === "AUTHORITATIVE_R30",
    enable.root,
  );
  check("restore blocked marker at enable", enable.cross_process_execution_restore === "BLOCKED");

  const prepared = await api("run.prepare", {
    session_id: session1.session_id,
    document: workflowDocument,
    inputs: { topic: "tide" },
    run_id: runId,
  });
  check("run prepared", prepared.run_id === runId, prepared.status);
  const started = await api("run.start", { session_id: session1.session_id, run_id: runId });
  check("run reached terminal", started.status === "terminal", started.status);
  const report = await api("run.report", { session_id: session1.session_id, run_id: runId });
  check("report turns counted", typeof report.turns === "number" && report.turns >= 1, `turns=${report.turns}`);

  // Authoritative full facts: every turn mirrored, framed material present.
  const status = await api("run.durable", { session_id: session1.session_id, run_id: runId });
  check("durable status live", status.source === "live_session", status.source);
  check("store is AUTHORITATIVE_R30", status.status.authoritative === true && status.status.format === "AUTHORITATIVE_R30", status.status.format);
  check("every turn mirrored", status.status.mirrored_turns === report.turns, `mirrored=${status.status.mirrored_turns}`);
  check("binding verified", status.status.binding_verified === true);
  check("authority verified", status.status.authority_verified === true);
  check("restore blocked marker", status.status.cross_process_execution_restore === "BLOCKED");
  const facts1 = await api("run.durable.facts", { session_id: session1.session_id, run_id: runId });
  check("format fact first", facts1.facts[0]?.fact_kind === "r30.store_format", facts1.facts[0]?.fact_kind);
  check("binding fact present", facts1.facts.some((fact) => fact.fact_kind === "r29.run_binding"));
  const turnFacts = facts1.facts.filter((fact) => fact.fact_kind === "r30.turn");
  check("full turn facts complete", turnFacts.length === report.turns, `turn facts=${turnFacts.length}`);
  check(
    "full turn facts carry framed payload material",
    turnFacts.every((fact) => /^\d+:r30turn/.test(fact.material)),
    turnFacts[0]?.material?.slice(0, 60),
  );
  check(
    "full turn facts embed envelope payload digests",
    turnFacts.every((fact) => fact.material.split("\u0001").length > 10),
    `frames=${turnFacts[0]?.material.split("\u0001").length}`,
  );
  const generationLive = status.status.generation;
  check("generation committed", generationLive >= 3, `generation=${generationLive}`);

  // REAL durable commit failure: divergent re-record under the same effect
  // identity is refused by the backend index (DTI conflict, fail closed).
  const dispatch = await api("run.durable.effect", {
    session_id: session1.session_id, run_id: runId,
    phase: "dispatch", invocation_id: "inv-op1-1", attempt: 1,
    occurrence: "op1:", request_digest_hex: "ab".repeat(32),
    implementation: "echo-adapter@1", outcome: "PENDING",
  });
  check(
    "manual effect record labelled experiment-only",
    dispatch.record_type === "manual_experiment_r29_space" && dispatch.outcome === "ORIGINAL_COMMIT",
    dispatch.identity,
  );
  const generationBeforeConflict = dispatch.generation;
  let conflict = null;
  try {
    await api("run.durable.effect", {
      session_id: session1.session_id, run_id: runId,
      phase: "dispatch", invocation_id: "inv-op1-1", attempt: 1,
      occurrence: "op1:", request_digest_hex: "cd".repeat(32),
      implementation: "echo-adapter@1", outcome: "PENDING",
    });
  } catch (error) {
    conflict = String(error.message || error);
  }
  check(
    "divergent same-identity record refused (real durable commit failure)",
    conflict !== null && conflict.includes("durable_backend"),
    conflict || "no refusal",
  );
  const statusAfterConflict = await api("run.durable", { session_id: session1.session_id, run_id: runId });
  check(
    "store stays consistent after the refused commit (generation unchanged)",
    statusAfterConflict.status.generation === generationBeforeConflict,
    `before=${generationBeforeConflict} after=${statusAfterConflict.status.generation}`,
  );
  const factsAfterConflict = await api("run.durable.facts", { session_id: session1.session_id, run_id: runId });
  check(
    "conflict created no second dispatch fact",
    factsAfterConflict.facts.filter((fact) => fact.fact_kind === "r29.effect_dispatch").length === 1,
    `manual facts=${factsAfterConflict.facts.filter((fact) => fact.fact_kind === "r29.effect_dispatch").length}`,
  );

  // Illegal run id is refused before any path is touched.
  let identityRefused = null;
  try {
    await api("run.durable.view", { session_id: session1.session_id, run_id: "../escape" });
  } catch (error) {
    identityRefused = String(error.message || error);
  }
  check("illegal run id refused", identityRefused !== null && identityRefused.includes("durable_run_identity_rejected"), identityRefused || "no refusal");

  // Final live snapshot after every record; then session close + a NEW
  // session in the same bridge: history view from disk.
  const finalStatus = await api("run.durable", { session_id: session1.session_id, run_id: runId });
  const factsFinal = await api("run.durable.facts", { session_id: session1.session_id, run_id: runId });
  await api("session.close", { session_id: session1.session_id });
  const session2 = await api("session.create", {});
  check("session 2 created (fresh)", !!session2.session_id && session2.session_id !== session1.session_id);
  const view = await api("run.durable.view", { session_id: session2.session_id, run_id: runId });
  check("reopen is read-only disk view", view.source === "read_only_disk_view", view.source);
  const canon = ({ stream_seq, fact_kind, identity, material, record_digest_hex }) => ({
    stream_seq, fact_kind, identity, material, record_digest_hex,
  });
  const liveFacts = factsFinal.facts.map(canon);
  const viewFacts = view.facts.map(canon);
  const factsMatch = JSON.stringify(viewFacts) === JSON.stringify(liveFacts);
  let factsDiff = "";
  if (!factsMatch) {
    for (let index = 0; index < Math.max(liveFacts.length, viewFacts.length); index += 1) {
      const left = JSON.stringify(liveFacts[index]);
      const right = JSON.stringify(viewFacts[index]);
      if (left !== right) {
        factsDiff = `row ${index}: live=${left} view=${right}`;
        break;
      }
    }
  }
  check("reopen facts identical", factsMatch, factsDiff.slice(0, 380));
  check("reopen identity consistent", view.status.store_identity === status.status.store_identity);
  check(
    "reopen versions consistent",
    view.status.generation === finalStatus.status.generation &&
      view.status.state_revision === finalStatus.status.state_revision,
    `gen live=${finalStatus.status.generation} disk=${view.status.generation}`,
  );
  check("reopen never re-executes", view.status.fact_count === factsFinal.facts.length);
  check("reopen reports restore BLOCKED", view.restore === "BLOCKED" && view.status.cross_process_execution_restore === "BLOCKED");
  check("reopened store still authoritative", view.status.authoritative === true);

  // Real-UI panel: session create + enable + reopen through the actual DOM.
  await click("#session-create");
  await sleep(200);
  await click("#durable-enable");
  await waitFor(`document.getElementById('durable-status').textContent.includes('持久化已启用')`);
  await replaceField("#durable-run-id", runId);
  await click("#durable-reopen");
  await waitFor(`document.getElementById('durable-status').textContent.includes('只读重开成功')`);
  const panelText = await evaluate(`document.getElementById('durable-status').textContent`);
  check("UI panel shows reopen evidence", panelText.includes("只读重开成功"));
  check("UI panel shows authoritative format", panelText.includes("AUTHORITATIVE_R30"));
  check("UI panel shows full-fact marker", panelText.includes("完整事实"));
  check("UI panel shows restore BLOCKED", panelText.includes("BLOCKED"));
  check("UI has no restore button", await evaluate(`!document.querySelector('#durable-store-panel button#durable-restore') && Array.from(document.querySelectorAll('#durable-store-panel button')).every((button) => !/恢复/.test(button.textContent))`));

  // Read-only proof: no external traffic beyond the same-origin bridge.
  const external = requests.filter((url) => !url.startsWith(bridge.origin) && !url.startsWith("devtools") && !url.startsWith("ws://"));
  check("zero external network requests", external.length === 0, external.slice(0, 3).join(","));

  const passed = checks.every((row) => row.passed);
  const result = {
    round: "round30-durable-authority",
    live_facts: liveFacts,
    view_facts: viewFacts,
    origin: bridge.origin,
    run_id: runId,
    generation_live: generationLive,
    checks,
    passed,
    external_requests: external,
    non_claims: [
      "observed local persistence only; not power-loss durability",
      "cross_process_execution_restore=BLOCKED",
      "cross_process_semantic_replay=BLOCKED (no frozen payload AFIDL; existing admission refuses)",
      "simulated local components; zero real provider and zero real MCP calls",
    ],
  };
  mkdirSync(dirname(resultPath), { recursive: true });
  writeFileSync(resultPath, `${JSON.stringify(result, null, 1)}\n`);
  console.log(`ROUND30_CHROME_${passed ? "PASS" : "FAIL"} checks=${checks.length} result=${resultPath}`);
  if (!passed) process.exitCode = 1;
} catch (error) {
  console.error("ROUND30_CHROME_ERROR", error);
  writeFileSync(resultPath, `${JSON.stringify({ error: String(error), checks }, null, 1)}\n`);
  process.exitCode = 1;
} finally {
  await shutdownBridge();
  try { if (browserWs) browserWs.close(); } catch (_) {}
  try { if (pageWs) pageWs.close(); } catch (_) {}
  try { if (chrome) chrome.kill(); } catch (_) {}
  await sleep(200);
  try { rmSync(work, { recursive: true, force: true }); } catch (_) {}
}
