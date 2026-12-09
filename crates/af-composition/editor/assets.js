/*
 * Unified asset library primitives (goal §7.1).
 *
 * Pure, DOM-free aggregation over the agentflow.workflow.experimental
 * document. The editor renders these rows into one panel; every action still
 * goes through the existing canvas/bridge paths (addModuleInstance,
 * harness.instantiate, module.seal, normal node creation). No runtime
 * contract, op or digest calculation is added here.
 */
"use strict";

const ASSET_TYPES = ["component", "harness", "module", "skill", "agent", "profile", "tool", "provider", "collaboration"];
const ASSET_TYPE_LABELS = {
  component: "组件",
  harness: "Harness",
  module: "Module",
  skill: "Skill",
  agent: "Agent",
  profile: "Profile",
  tool: "Tool",
  provider: "Provider",
  collaboration: "Collaboration",
};

/* Mirrors harness_template_catalog() in the Rust session surface. The
 * authoritative list still comes from the harness.templates op when a bridge
 * is connected; this static list keeps the panel useful offline. */
const HARNESS_CATALOG = [
  { name: "react", description: "bounded model/tool loop with SELECT latches" },
  { name: "plan-execute-review", description: "planner, retried executor and reviewer decision" },
  { name: "generate-critique-refine", description: "generator, critic verdict and refinement pass" },
  { name: "router-specialist", description: "model-driven router selecting one specialist" },
  { name: "free-composition", description: "user assembly of the minimal components" },
];

function clone(value) {
  return JSON.parse(JSON.stringify(value));
}

/* Builds one flat, typed asset row list from a workflow document.
 *
 * - component: tool-role sim components (create tool nodes)
 * - agent:     agent-role sim components (create agent nodes)
 * - harness:   the static harness template catalog
 * - module:    embedded reusable module definitions with seal status
 *
 * Rows are intentionally small views; the document itself is never mutated. */
function collectAssets(document) {
  const rows = [];
  const components = document.components || [];
  for (const component of components) {
    const row = {
      type: component.role === "agent" ? "agent" : "component",
      id: `${component.role === "agent" ? "agent" : "component"}:${component.name}`,
      title: component.name,
      subtitle: `${component.behavior || "?"} · ${component.name}@${component.version || "?"}`,
      badges: [component.role, component.support || "simulated"],
      action: "add-node",
      meta: { kind: component.role === "agent" ? "agent" : "tool", component: component.name },
    };
    rows.push(row);
  }
  for (const template of HARNESS_CATALOG) {
    rows.push({
      type: "harness",
      id: `harness:${template.name}`,
      title: template.name,
      subtitle: template.description,
      badges: ["template"],
      action: "instantiate-harness",
      meta: { template: template.name },
    });
  }
  for (const module of document.modules || []) {
    const sealed = !!module.digest;
    rows.push({
      type: "module",
      id: `module:${module.id}@${module.version}`,
      title: module.id,
      subtitle: `${module.version} · in(${(module.inputs || []).map((p) => p.name).join(",") || "∅"})`
        + ` out(${(module.outputs || []).map((p) => p.name).join(",") || "∅"})`,
      badges: [sealed ? "sealed" : "unsealed"],
      action: "module-actions",
      meta: {
        module: module.id,
        version: module.version,
        sealed,
      },
    });
  }
  for (const skill of document.skills || []) {
    const sealed = !!skill.digest;
    const module = skill.module || {};
    rows.push({
      type: "skill",
      id: `skill:${skill.id}@${skill.version}`,
      title: skill.id,
      subtitle: `${skill.version} · ${skill.description || skill.name || ""} · `
        + `in(${(module.inputs || []).map((p) => p.name).join(",") || "∅"})`
        + ` out(${(module.outputs || []).map((p) => p.name).join(",") || "∅"})`,
      badges: [sealed ? "sealed" : "unsealed"],
      action: "skill-actions",
      meta: {
        skill: skill.id,
        version: skill.version,
        sealed,
      },
    });
  }
  return rows;
}

/* Project-backed rows that are not embedded in a workflow document. The
 * unified library therefore shows adapter Profiles and saved Collaborations
 * beside canvas components, Skills, Modules, Harnesses and Agent definitions
 * without inventing another registry. */
function collectProjectAssets(manifest, documentTypes = {}) {
  const source = manifest || {};
  const rows = [];
  for (const name of source.profiles || []) {
    const format = documentTypes[name] || "agentflow.adapter-profile.experimental";
    const type = format === "agentflow.tool-definition.experimental"
      ? "tool"
      : format === "agentflow.provider-definition.experimental" ? "provider" : "profile";
    rows.push({
      type,
      id: `project:${type}:${name}`,
      title: name.replace(/\.profile\.json$/, ""),
      subtitle: `saved ${type} · exact document format`,
      badges: ["project"],
      action: "project-asset",
      meta: { kind: type, asset: name, format },
    });
  }
  for (const name of source.orchestrations || []) {
    rows.push({
      type: "collaboration",
      id: `project:collaboration:${name}`,
      title: name.replace(/\.orchestration\.json$/, ""),
      subtitle: "saved Collaboration",
      badges: ["project"],
      action: "project-asset",
      meta: { kind: "orchestration", asset: name },
    });
  }
  return rows;
}

/* Case-insensitive substring match over the searchable text of one row. */
function rowMatchesQuery(row, query) {
  const needle = String(query || "").trim().toLowerCase();
  if (!needle) return true;
  const haystack = [
    row.type,
    row.title,
    row.subtitle,
    ...(row.badges || []),
    ...Object.values(row.meta || {}).map((value) => String(value)),
  ].join(" ").toLowerCase();
  return haystack.includes(needle);
}

/* Filters rows by one of ASSET_TYPES (or "all") and a free-text query.
 * An unknown category fails closed instead of silently showing everything. */
function filterAssets(rows, category, query) {
  if (category !== "all" && !ASSET_TYPES.includes(category)) {
    throw new Error(`unknown asset category ${category}`);
  }
  return rows.filter((row) => {
    if (category !== "all" && row.type !== category) return false;
    return rowMatchesQuery(row, query);
  });
}

/* Per-type row counts for the filter chips, computed once per render. */
function assetCounts(rows) {
  const counts = { all: rows.length };
  for (const type of ASSET_TYPES) counts[type] = 0;
  for (const row of rows) counts[row.type] = (counts[row.type] || 0) + 1;
  return counts;
}

globalThis.AssetLibrary = {
  ASSET_TYPES,
  ASSET_TYPE_LABELS,
  HARNESS_CATALOG,
  collectAssets,
  collectProjectAssets,
  filterAssets,
  assetCounts,
  clone,
};
