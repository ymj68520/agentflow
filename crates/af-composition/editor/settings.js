/*
 * Unified node/document settings primitives (goal §7.7).
 *
 * Pure, DOM-free transforms over the agentflow.workflow.experimental
 * document shape. They only touch fields the Rust parser already admits —
 * component adapter fields, tool_catalog, the eight-dimension budgets
 * envelope and handle failure pins — so validation, precheck, CLI
 * validate/compile and undo/redo keep working with no new opcode or
 * runtime contract. The input document is never mutated.
 */
"use strict";

/* Mirrors BudgetLimits in src/budget.rs: every dimension is an optional
 * non-negative integer; an unset dimension means no bound. */
const BUDGET_DIMENSIONS = [
  { key: "model_calls", label: "model calls", integer: true },
  { key: "tool_calls", label: "tool calls", integer: true },
  { key: "invocations", label: "total invocations", integer: true },
  { key: "loop_iterations", label: "FOREACH iterations", integer: true },
  { key: "retry_occurrences", label: "retry occurrences", integer: true },
  { key: "advance_turns", label: "committed turns", integer: true },
  { key: "context_bytes", label: "context bytes", integer: true },
  { key: "output_bytes", label: "output bytes", integer: true },
];

const ADAPTER_FIELDS = ["behavior", "version", "prefix", "assembly_pin", "support", "failure"];

function clone(value) {
  return JSON.parse(JSON.stringify(value));
}

/* Parses one budget input cell: empty/blank means the dimension is unset,
 * otherwise a non-negative integer is required. Mirrors the Rust
 * `budget_rejected` rule before the CLI would see the document. */
function parseBudgetValue(raw) {
  const text = String(raw ?? "").trim();
  if (!text) return { unset: true };
  if (!/^\d+$/.test(text)) {
    return { error: "budget must be a non-negative integer or empty" };
  }
  return { value: Number(text) };
}

/* Returns a new budgets object with one dimension replaced. A null/unset
 * value removes the dimension (no bound); unknown dimensions fail closed. */
function setBudgetDimension(budgets, key, raw) {
  if (!BUDGET_DIMENSIONS.some((d) => d.key === key)) {
    throw new Error(`unknown budget dimension ${key}`);
  }
  const parsed = parseBudgetValue(raw);
  if (parsed.error) throw new Error(parsed.error);
  const next = clone(budgets || {});
  if (parsed.unset) delete next[key];
  else next[key] = parsed.value;
  return next;
}

/* Validates a complete budgets object the same way the parser does. */
function validateBudgets(budgets) {
  const errors = [];
  if (budgets === null || budgets === undefined) return errors;
  if (typeof budgets !== "object" || Array.isArray(budgets)) {
    errors.push("budgets must be an object");
    return errors;
  }
  for (const [key, value] of Object.entries(budgets)) {
    if (!BUDGET_DIMENSIONS.some((d) => d.key === key)) {
      errors.push(`unknown budget dimension ${key}`);
      continue;
    }
    if (value === null || value === undefined) continue;
    if (typeof value !== "number" || !Number.isInteger(value) || value < 0) {
      errors.push(`budget ${key} must be a non-negative integer`);
    }
  }
  return errors;
}

/* Locates the component backing a node's adapter binding. */
function boundComponent(document, node) {
  return (document.components || []).find((c) => c.name === node.component) || null;
}

/* Updates one adapter field on the component every bound node shares.
 * `tool_catalog` is excluded here and edited through its own helpers. */
function setAdapterField(document, componentName, field, value) {
  if (!ADAPTER_FIELDS.includes(field)) {
    throw new Error(`unsupported adapter field ${field}`);
  }
  const next = clone(document);
  const component = (next.components || []).find((c) => c.name === componentName);
  if (!component) throw new Error(`unknown component ${componentName}`);
  if (field === "support" && value !== "simulated") {
    throw new Error("only simulated local components are admitted");
  }
  component[field] = field === "failure" && !value ? null : value;
  return next;
}

/* Replaces the tool catalog with a de-duplicated string list. */
function setToolCatalog(document, componentName, tools) {
  if (!Array.isArray(tools)) throw new Error("tool_catalog must be an array of strings");
  if (tools.some((tool) => typeof tool !== "string")) {
    throw new Error("tool_catalog must be an array of strings");
  }
  const next = clone(document);
  const component = (next.components || []).find((c) => c.name === componentName);
  if (!component) throw new Error(`unknown component ${componentName}`);
  component.tool_catalog = [...new Set(tools.map((tool) => tool.trim()).filter(Boolean))];
  return next;
}

/* Comma/newline text editor for the catalog, matching how the inspector
 * edits loop items. */
function parseToolCatalogText(text) {
  return [...new Set(
    String(text ?? "").split(/[,\n]/).map((tool) => tool.trim()).filter(Boolean),
  )];
}

/* 64 lowercase hex digits, matching the failure pin precheck/CLI rule. */
function isValidFailureDigest(hex) {
  return /^[0-9a-f]{64}$/.test(String(hex || ""));
}

function validateFailurePin(failure) {
  if (!failure) return ["failure pin is required on a handle node"];
  const errors = [];
  if (!failure.specification_id) errors.push("failure specification_id is empty");
  if (!failure.type_name) errors.push("failure type_name is empty");
  if (!isValidFailureDigest(failure.digest_hex)) {
    errors.push("failure digest_hex must be 64 lowercase hex characters");
  }
  return errors;
}

/* Settings sections applicable to one node, in display order. The UI uses
 * this to render the unified inspector; the returned descriptors carry no
 * DOM and no behavior beyond reading the current document. */
function nodeSettingsSections(document, node) {
  if (!node) return [];
  const sections = [{ id: "params", title: "参数", fields: ["id", "kind"] }];
  if (node.kind === "agent" || node.kind === "tool") {
    const component = boundComponent(document, node);
    sections.push({
      id: "adapter",
      title: "Adapter 绑定",
      component: component ? component.name : null,
      fields: ADAPTER_FIELDS,
    });
    sections.push({
      id: "tool_catalog",
      title: "工具目录 tool_catalog",
      component: component ? component.name : null,
      tools: component ? [...(component.tool_catalog || [])] : [],
    });
  }
  if (node.kind === "handle") {
    sections.push({
      id: "failure",
      title: "失败策略 failure pin",
      failure: clone(node.failure || {}),
      digestValid: isValidFailureDigest(node.failure?.digest_hex),
    });
  }
  sections.push({
    id: "budgets",
    title: "工作流预算 budgets（文档级）",
    budgets: clone(document.budgets || {}),
    dimensions: BUDGET_DIMENSIONS,
  });
  return sections;
}

globalThis.NodeSettings = {
  BUDGET_DIMENSIONS,
  ADAPTER_FIELDS,
  parseBudgetValue,
  setBudgetDimension,
  validateBudgets,
  boundComponent,
  setAdapterField,
  setToolCatalog,
  parseToolCatalogText,
  isValidFailureDigest,
  validateFailurePin,
  nodeSettingsSections,
};
