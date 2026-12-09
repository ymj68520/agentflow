/*
 * Unified execution timeline primitives (goal §7.13).
 *
 * Pure, DOM-free normalization of the existing read-only evidence sources
 * — agent Conversation (agent.conversation), structured Action/Observation
 * envelopes embedded in conversation content, Journal events
 * (run.journal / agent.run.journal / run-records) and Budget observations
 * plus pre-dispatch refusals (run.budget) — into one ordered, filterable
 * entry list. No new runtime contract: every entry is derived from data the
 * session ops and run-record exports already produce. Inputs are never
 * mutated.
 */
"use strict";

const TIMELINE_TYPES = ["conversation", "action", "observation", "journal", "budget"];
const TIMELINE_LABELS = {
  conversation: "Conversation",
  action: "Action",
  observation: "Observation",
  journal: "Journal",
  budget: "预算",
};

/* Source seq spaces are independent; this rank only orders entries that
 * share a seq within one merged view. */
const SOURCE_RANK = {
  budget: 0,
  journal: 1,
  conversation: 2,
  invocation: 3,
  output: 4,
};

function clone(value) {
  return JSON.parse(JSON.stringify(value));
}

/* Classifies one conversation content string against the historical
 * envelope grammar defined by the Rust adapter/envelope crates:
 *   action=tool&tool=<t>&args=<a>
 *   action=final&answer=<a>
 *   action=unknown&reason=<r>
 *   obs=<tool>:<value>
 * Returns null for ordinary transcript text. */
function parseEnvelope(content) {
  const text = String(content ?? "");
  const toolMatch = text.match(/^action=tool&tool=([^&]*)&args=(.*)$/s);
  if (toolMatch) {
    return { kind: "action", action: "tool", tool: toolMatch[1], args: toolMatch[2] };
  }
  const finalMatch = text.match(/^action=final&answer=(.*)$/s);
  if (finalMatch) return { kind: "action", action: "final", answer: finalMatch[1] };
  const unknownMatch = text.match(/^action=unknown&reason=(.*)$/s);
  if (unknownMatch) return { kind: "action", action: "unknown", reason: unknownMatch[1] };
  const obsMatch = text.match(/^obs=([^:]*):(.*)$/s);
  if (obsMatch) return { kind: "observation", tool: obsMatch[1], value: obsMatch[2] };
  return null;
}

function conversationEntries(conversation) {
  const messages = conversation?.messages || [];
  return messages.map((message) => {
    const envelope = parseEnvelope(message.content);
    if (envelope?.kind === "action") {
      return {
        type: "action",
        source: "conversation",
        seq: message.seq,
        title: `model action · ${envelope.action}`,
        detail: envelope.tool
          ? `tool=${envelope.tool} args=${envelope.args}`
          : envelope.answer ? `answer=${envelope.answer}` : `reason=${envelope.reason}`,
        role: message.role,
        origin: message.origin || "",
        raw: message.content,
      };
    }
    if (envelope?.kind === "observation") {
      return {
        type: "observation",
        source: "conversation",
        seq: message.seq,
        title: `tool observation · ${envelope.tool}`,
        detail: envelope.value,
        role: message.role,
        origin: message.origin || "",
        raw: message.content,
      };
    }
    return {
      type: "conversation",
      source: "conversation",
      seq: message.seq,
      title: `${message.role} message`,
      detail: message.content,
      role: message.role,
      origin: message.origin || "",
      raw: message.content,
    };
  });
}

function journalEntries(journal) {
  return (journal || []).map((event) => ({
    type: "journal",
    source: "journal",
    seq: event.seq,
    title: event.event || event.event_type || "journal event",
    detail: event.event_type ? "" : "",
    raw: JSON.stringify(event),
  }));
}

function invocationEntries(invocations) {
  // run-record invocations are structured action attempts (one per attempt).
  return (invocations || []).map((invoke, index) => ({
    type: "action",
    source: "invocation",
    seq: invoke.attempt ? Number(invoke.attempt) : index + 1,
    title: `${invoke.role || "invoke"} attempt #${invoke.attempt ?? index + 1} · ${invoke.outcome || "?"}`,
    detail: `${invoke.node_id} → ${invoke.component}`,
    role: invoke.role,
    raw: JSON.stringify(invoke),
  }));
}

function outputEntries(outputs) {
  return (outputs || []).map((output, index) => ({
    type: "observation",
    source: "output",
    seq: index + 1,
    title: `output · ${output.node_id}`,
    detail: String(output.value ?? ""),
    raw: JSON.stringify(output),
  }));
}

function budgetEntries(budget) {
  if (!budget) return [];
  const entries = [];
  const observation = budget.observation || budget.budget_observation || {};
  const counters = Object.entries(observation)
    .map(([key, value]) => `${key}=${value}`)
    .join(" · ");
  const limits = budget.budget_limits ? JSON.stringify(budget.budget_limits) : "";
  if (counters || limits) {
    entries.push({
      type: "budget",
      source: "budget",
      seq: 0,
      title: "budget observation",
      detail: [counters, limits].filter(Boolean).join(" · "),
      raw: JSON.stringify(budget),
    });
  }
  for (const refusal of budget.refusals || budget.budget_refusals || []) {
    entries.push({
      type: "budget",
      source: "budget",
      seq: refusal.seq ?? 0,
      title: `pre-dispatch refusal · ${refusal.budget}`,
      detail: `${refusal.node_id || ""} ${refusal.component || ""} ${refusal.stage || ""}`.trim(),
      badge: "refusal",
      raw: JSON.stringify(refusal),
    });
  }
  return entries;
}

/* Merges every available source. `sources` accepts any subset of:
 * { conversation, journal, budget, runRecord }. A run-record contributes its
 * journal, invocations, outputs and budget fields. */
function buildTimeline(sources = {}) {
  const record = sources.runRecord || null;
  const entries = [
    ...conversationEntries(sources.conversation),
    ...journalEntries(sources.journal || record?.journal),
    ...invocationEntries(record?.invocations),
    ...outputEntries(record?.outputs),
    ...budgetEntries(sources.budget || (record ? {
      observation: record.budget_observation,
      refusals: record.budget_refusals,
      budget_limits: record.budget_limits,
    } : null)),
  ];
  return entries
    .map(clone)
    .sort((a, b) => {
      const seqDelta = Number(a.seq || 0) - Number(b.seq || 0);
      if (seqDelta !== 0) return seqDelta;
      return (SOURCE_RANK[a.source] ?? 9) - (SOURCE_RANK[b.source] ?? 9);
    });
}

function entryMatchesQuery(entry, query) {
  const needle = String(query || "").trim().toLowerCase();
  if (!needle) return true;
  const haystack = [
    entry.type, entry.source, entry.title, entry.detail, entry.role,
    entry.origin, entry.raw,
  ].filter(Boolean).join(" ").toLowerCase();
  return haystack.includes(needle);
}

/* Fixed five-type filter; an unknown type fails closed. */
function filterTimeline(entries, type, query) {
  if (type !== "all" && !TIMELINE_TYPES.includes(type)) {
    throw new Error(`unknown timeline type ${type}`);
  }
  return entries.filter((entry) => {
    if (type !== "all" && entry.type !== type) return false;
    return entryMatchesQuery(entry, query);
  });
}

function timelineCounts(entries) {
  const counts = { all: entries.length };
  for (const type of TIMELINE_TYPES) counts[type] = 0;
  for (const entry of entries) counts[entry.type] = (counts[entry.type] || 0) + 1;
  return counts;
}

globalThis.ExecutionTimeline = {
  TIMELINE_TYPES,
  TIMELINE_LABELS,
  parseEnvelope,
  buildTimeline,
  filterTimeline,
  timelineCounts,
};
