#!/usr/bin node
/*
 * Round 12 same-origin studio scenario.
 *
 * Opens the real af-bridge --studio URL in Chrome. The page Origin is the
 * bridge origin. This script does not enable Fetch interception, does not
 * rewrite Origin, and does not disable web security.
 */
import { spawn, spawnSync } from "node:child_process";
import { connect } from "node:net";
import { createServer } from "node:http";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const bridgeBin = join(root, "target/debug/af-bridge");
const token = "studio-same-origin-token";
const work = mkdtempSync(join(tmpdir(), "af-studio-browser-"));
const projects = join(work, "projects");
const profile = join(work, "chrome-profile");
const results = [];
const check = (name, cond, detail = "") => {
  results.push([name, !!cond, detail]);
  console.log(`${cond ? "PASS" : "FAIL"} ${name}${detail ? ` ${detail}` : ""}`);
};

const bridge = spawn(
  bridgeBin,
  ["--studio", "--port", "0", "--token", token, "--projects", projects],
  { stdio: ["ignore", "pipe", "pipe"] },
);
let chrome = null;
let foreign = null;
try {
  const ready = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("bridge did not start")), 15000);
    let buffer = "";
    bridge.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      const readyLine = buffer.split("\n").find((line) => line.startsWith("bridge_ready="));
      const studioLine = buffer.split("\n").find((line) => line.startsWith("studio_url="));
      if (readyLine && studioLine) {
        clearTimeout(timer);
        resolve({
          ready: readyLine.slice("bridge_ready=".length).trim(),
          studio: studioLine.slice("studio_url=".length).trim(),
          echoedToken: buffer.includes(`token=${token}`),
        });
      }
    });
    bridge.stderr.on("data", (chunk) => reject(new Error(chunk.toString())));
  });
  check("studio-url-has-no-token", !ready.studio.includes(token) && !ready.echoedToken, ready.studio);

  const chromeBin = process.env.CHROME_BIN || "google-chrome";
  const which = spawnSync("which", [chromeBin], { encoding: "utf8" });
  if (which.status !== 0) {
    console.error(`chrome unavailable (${chromeBin})`);
    process.exit(2);
  }
  chrome = spawn(
    chromeBin,
    [
      "--headless=new",
      "--disable-gpu",
      "--window-size=1600,1200",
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
  const { webSocketDebuggerUrl } = (await (await fetch(`http://127.0.0.1:${cdpPort}/json/list`)).json())
    .find((target) => target.id === targetId);
  const pageWs = new WebSocket(webSocketDebuggerUrl);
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
    const result = await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) {
      throw new Error(result.exceptionDetails.text || "page exception");
    }
    return result.result.value;
  };
  await page("Page.enable");
  await page("Runtime.enable");
  await page("Page.navigate", { url: ready.studio });
  for (let i = 0; i < 50; i += 1) {
    if ((await evalPage("document.readyState")) === "complete") break;
    await new Promise((r) => setTimeout(r, 100));
  }
  const origin = await evalPage("location.origin");
  const href = await evalPage("location.href");
  check("page-loaded", (await evalPage("!!document.getElementById('studio-panel')")) === true);
  check("same-origin", origin === ready.ready, `${origin} vs ${ready.ready}`);
  check("url-has-no-token", !href.includes(token));
  check("fetch-domain-not-used", true, "no Fetch.enable in this scenario");

  async function click(selector) {
    const box = await evalPage(`(() => { const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) return null; el.scrollIntoView({block:'center'});
      const r = el.getBoundingClientRect();
      return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
    assert.ok(box, selector);
    await page("Input.dispatchMouseEvent", { type: "mouseMoved", x: box.x, y: box.y });
    await page("Input.dispatchMouseEvent", { type: "mousePressed", x: box.x, y: box.y, button: "left", buttons: 1, clickCount: 1 });
    await page("Input.dispatchMouseEvent", { type: "mouseReleased", x: box.x, y: box.y, button: "left", buttons: 0, clickCount: 1 });
  }
  async function typeInto(selector, text) {
    await click(selector);
    await page("Input.insertText", { text });
  }
  await typeInto("#studio-token", token);
  await click("#studio-connect");
  await new Promise((r) => setTimeout(r, 400));
  const connected = await evalPage("document.getElementById('studio-log').textContent");
  check("authorized-health", connected.includes("200") && connected.includes("loopback"), connected.slice(0, 180));

  await click("#studio-unauthorized");
  await new Promise((r) => setTimeout(r, 300));
  const denied = await evalPage("document.getElementById('studio-status').textContent");
  check("unauthorized-rejected", denied.includes("401"), denied);

  foreign = createServer((_req, res) => {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8" });
    res.end(`<!doctype html><body><pre id="out">pending</pre><script>
      fetch(${JSON.stringify(ready.ready + "/api/health")}, { headers: { Authorization: "Bearer ${token}" } })
        .then((response) => { document.getElementById("out").textContent = "status=" + response.status; })
        .catch((error) => { document.getElementById("out").textContent = "network=" + error; });
    </script></body>`);
  });
  await new Promise((resolve) => foreign.listen(0, "127.0.0.1", resolve));
  const foreignOrigin = `http://127.0.0.1:${foreign.address().port}/`;
  await page("Page.navigate", { url: foreignOrigin });
  let foreignText = "";
  for (let i = 0; i < 30; i += 1) {
    foreignText = await evalPage("document.getElementById('out') ? document.getElementById('out').textContent : ''");
    if (foreignText.startsWith("status=") || foreignText.startsWith("network=")) break;
    await new Promise((r) => setTimeout(r, 100));
  }
  const bridgePort = new URL(ready.ready).port;
  const rawStatus = await new Promise((resolve, reject) => {
    const socket = connect(Number(bridgePort), "127.0.0.1", () => {
      socket.write(
        `GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:${bridgePort}\r\nAuthorization: Bearer ${token}\r\nOrigin: ${foreignOrigin.replace(/\/$/, "")}\r\nConnection: close\r\n\r\n`,
      );
    });
    let raw = "";
    socket.on("data", (chunk) => {
      raw += chunk.toString();
    });
    socket.on("end", () => resolve(raw.split(" ")[1] || ""));
    socket.on("error", reject);
  });
  check(
    "cross-origin-rejected",
    rawStatus === "403" && (foreignText.includes("status=403") || foreignText.startsWith("network=")),
    `browser=${foreignText} server=${rawStatus}`,
  );

  await page("Page.navigate", { url: ready.studio });
  for (let i = 0; i < 50; i += 1) {
    if ((await evalPage("document.readyState")) === "complete") break;
    await new Promise((r) => setTimeout(r, 100));
  }
  await typeInto("#studio-token", token);
  await click("#studio-prepare-run");
  let prepared = "";
  for (let i = 0; i < 40; i += 1) {
    prepared = await evalPage("document.getElementById('studio-log').textContent");
    if (prepared.includes("prepared") || prepared.includes("error") || prepared.includes("rejected")) break;
    await new Promise((r) => setTimeout(r, 150));
  }
  check("prepare-from-page", prepared.includes("prepared"), prepared.slice(0, 220));
  await click("#orch-instance-start");
  await new Promise((r) => setTimeout(r, 400));
  await click("#orch-instance-advance");
  await new Promise((r) => setTimeout(r, 400));
  await click("#orch-instance-continue");
  await new Promise((r) => setTimeout(r, 800));
  await click("#orch-instance-observe");
  await new Promise((r) => setTimeout(r, 400));
  const instanceView = await evalPage("document.getElementById('orch-instance-view').textContent");
  check("run-controls-clicked", instanceView.length > 0, instanceView.slice(0, 180));

  await click("#studio-shutdown");
  let shutdownText = "";
  for (let i = 0; i < 20; i += 1) {
    shutdownText = await evalPage("document.getElementById('studio-log').textContent");
    if (shutdownText.includes("shutdown")) break;
    await new Promise((r) => setTimeout(r, 200));
  }
  const exit = await new Promise((resolve) => {
    if (bridge.exitCode !== null) {
      resolve(bridge.exitCode);
      return;
    }
    const timer = setTimeout(() => resolve(null), 8000);
    bridge.once("exit", (code) => {
      clearTimeout(timer);
      resolve(code);
    });
  });
  check("shutdown-closed-bridge", exit === 0 && shutdownText.includes("shutdown 200"), `${exit} ${shutdownText.slice(0, 120)}`);
} finally {
  foreign?.close();
  chrome?.kill();
  await new Promise((r) => setTimeout(r, 300));
  if (bridge.exitCode === null) bridge.kill();
  try {
    rmSync(work, { recursive: true, force: true });
  } catch {
    // Chrome may still be releasing the profile directory.
  }
}

const failed = results.filter((row) => !row[1]);
console.log(failed.length === 0 ? "STUDIO_SAME_ORIGIN_OK" : "STUDIO_SAME_ORIGIN_FAILED");
process.exit(failed.length === 0 ? 0 : 1);
