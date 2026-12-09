#!/usr/bin/env node
/* New Round27 small editor-only target; no browser, server or network. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const root = new URL(".", import.meta.url);
const source = (name) => readFileSync(new URL(name, root), "utf8");
let checks = 0;
for (const name of ["studio.js", "agents.js", "assets.js", "provider_workbench.js", "tool_workbench.js", "app.js"]) {
  new vm.Script(source(name), { filename: name });
  checks += 1;
  console.log(`PASS syntax ${name}`);
}

const studio = source("studio.js");
const agents = source("agents.js");
assert.ok(!studio.includes("const grantedCapabilities = [...requiredCapabilities].sort()"));
assert.ok(!agents.includes("capabilities: [...capabilities, ...skills]"));
assert.ok(studio.includes("required_capabilities: [...requiredCapabilities].sort()"));
checks += 1;
console.log("PASS Skill requirements stay separate from explicit grants");

const context = vm.createContext({ console });
vm.runInContext(source("assets.js"), context, { filename: "assets.js" });
const rows = context.AssetLibrary.collectProjectAssets(
  { profiles: ["a.profile.json", "b.profile.json", "c.profile.json"] },
  {
    "a.profile.json": "agentflow.tool-definition.experimental",
    "b.profile.json": "agentflow.provider-definition.experimental",
    "c.profile.json": "agentflow.adapter-profile.experimental",
  },
);
assert.equal(rows.map((row) => row.type).join(","), "tool,provider,profile");
assert.equal(rows[0].meta.format, "agentflow.tool-definition.experimental");
checks += 1;
console.log("PASS saved assets are typed by document format, not filename");

const dom = { getElementById: () => null };
const workbenchContext = vm.createContext({
  console,
  document: dom,
  window: null,
  globalThis: null,
  setTimeout,
});
workbenchContext.window = workbenchContext;
workbenchContext.globalThis = workbenchContext;
vm.runInContext(source("tool_workbench.js"), workbenchContext, { filename: "tool_workbench.js" });
assert.equal(typeof workbenchContext.AfToolWorkbench.refresh, "function");
assert.equal(typeof workbenchContext.AfToolWorkbench.refreshProjectAssets, "function");
checks += 1;
console.log("PASS tool workbench initializes without DOM or business execution");
console.log(`ROUND27_EDITOR_HEADLESS_OK checks=${checks}`);
