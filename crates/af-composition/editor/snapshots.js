/*
 * Local version snapshot primitives (goal §7.8).
 *
 * Pure, DOM-free functions over the existing
 * agentflow.workflow.experimental document shape. A snapshot is a
 * timestamped, annotated, read-only copy of one workflow document plus
 * summary metadata; restoring it goes through the editor's normal import
 * path. No opcode, session op or runtime contract is introduced — the
 * snapshot never leaves the local editor unless the user explicitly
 * exports it. All functions clone their inputs and never mutate them.
 */
"use strict";

const SNAPSHOT_FORMAT = "agentflow.snapshot.experimental";
const SNAPSHOT_FORMAT_VERSION = 1;
const WORKFLOW_FORMAT = "agentflow.workflow.experimental";

function clone(value) {
  return JSON.parse(JSON.stringify(value));
}

function assertWorkflowDocument(document) {
  if (!document || typeof document !== "object") {
    throw new Error("snapshot requires a workflow document object");
  }
  if (document.format !== WORKFLOW_FORMAT) {
    throw new Error(`snapshot source must be a ${WORKFLOW_FORMAT} document`);
  }
  if (document.format_version !== 1) {
    throw new Error("snapshot source format_version must be 1");
  }
  if (!Array.isArray(document.nodes) || !Array.isArray(document.edges)) {
    throw new Error("snapshot source needs nodes and edges arrays");
  }
}

/* Builds one read-only snapshot. `nowMs` (epoch milliseconds) and a
 * per-editor sequence number are injected so the function stays pure and
 * deterministic; the caller supplies the real clock. */
function createSnapshot(document, options = {}) {
  assertWorkflowDocument(document);
  const nowMs = Number(options.nowMs);
  if (!Number.isFinite(nowMs) || nowMs < 0) {
    throw new Error("snapshot requires a non-negative nowMs timestamp");
  }
  const seq = Number(options.seq ?? 0);
  if (!Number.isInteger(seq) || seq < 0) {
    throw new Error("snapshot sequence must be a non-negative integer");
  }
  const note = String(options.note ?? "").trim().slice(0, 200);
  const created = new Date(nowMs);
  if (Number.isNaN(created.getTime())) throw new Error("invalid snapshot timestamp");
  const stamp = created.toISOString().replace(/[:.]/g, "-");
  return {
    format: SNAPSHOT_FORMAT,
    format_version: SNAPSHOT_FORMAT_VERSION,
    id: `snap-${stamp}-${seq}`,
    created_at: created.toISOString(),
    note,
    workflow_name: document.name || "",
    node_count: document.nodes.length,
    edge_count: document.edges.length,
    document: clone(document),
  };
}

/* Read-only list view, newest first and without document payloads. */
function listSnapshots(snapshots) {
  return clone(snapshots || [])
    .sort((a, b) => (a.created_at < b.created_at ? 1 : a.created_at > b.created_at ? -1 : 0))
    .map((snapshot) => ({
      id: snapshot.id,
      created_at: snapshot.created_at,
      note: snapshot.note,
      workflow_name: snapshot.workflow_name,
      node_count: snapshot.node_count,
      edge_count: snapshot.edge_count,
    }));
}

function snapshotById(snapshots, id) {
  const found = (snapshots || []).find((snapshot) => snapshot.id === id);
  if (!found) throw new Error(`unknown snapshot ${id}`);
  return clone(found);
}

/* Restore path: returns the embedded workflow document as a fresh clone so
 * the caller can feed it through the normal import/history flow. */
function restoreSnapshot(snapshots, id) {
  const snapshot = snapshotById(snapshots, id);
  if (snapshot.format !== SNAPSHOT_FORMAT) {
    throw new Error(`snapshot ${id} has an unsupported format`);
  }
  assertWorkflowDocument(snapshot.document);
  return clone(snapshot.document);
}

/* Validates a snapshot record before accepting it (e.g. a file import). */
function validateSnapshot(value) {
  if (!value || typeof value !== "object") throw new Error("snapshot must be an object");
  if (value.format !== SNAPSHOT_FORMAT) {
    throw new Error(`snapshot format must be ${SNAPSHOT_FORMAT}`);
  }
  if (value.format_version !== SNAPSHOT_FORMAT_VERSION) {
    throw new Error("snapshot format_version mismatch");
  }
  if (!value.id || typeof value.id !== "string") throw new Error("snapshot id missing");
  if (!value.created_at || Number.isNaN(Date.parse(value.created_at))) {
    throw new Error("snapshot created_at must be a valid timestamp");
  }
  assertWorkflowDocument(value.document);
  return true;
}

/* Exports one snapshot as a standalone file document (the snapshot envelope
 * itself, which validateSnapshot can re-accept on import). */
function snapshotFile(snapshot) {
  validateSnapshot(snapshot);
  return JSON.stringify(clone(snapshot), null, 2);
}

globalThis.WorkflowSnapshots = {
  SNAPSHOT_FORMAT,
  SNAPSHOT_FORMAT_VERSION,
  createSnapshot,
  listSnapshots,
  snapshotById,
  restoreSnapshot,
  validateSnapshot,
  snapshotFile,
};
