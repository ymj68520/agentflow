# Sustainable Collaboration Round 8 — Terminal Report

Round: sustainable-collaboration-round8 (2026-11-27)
Scope: goal §7.8 — local version snapshots (timestamped, annotated, read-only
workflow document copies with a restore path), plus fresh final-verdict
evidence across the P0 areas.
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made; all
changes are working-tree only).
Acceptance mode: **TARGETED_ACCEPTANCE** — one named Rust test binary per
verdict area (no whole-package sweep) plus the editor headless scripts.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. What changed and why

Goal §7.8 lists "工作流保存、打开、导入导出及版本快照"; import/export and
file open already existed, but version snapshots had no implementation or
evidence. This round adds them as a pure local-editor feature — no opcode,
session op, hash domain or runtime contract.

### 1.1 Pure snapshot primitives (`editor/snapshots.js`, new, DOM-free)

- `createSnapshot(document, {note, nowMs, seq})` — injectable clock and
  sequence keep the function pure/deterministic. Produces an
  `agentflow.snapshot.experimental` envelope with ISO timestamp, a
  filesystem-safe id, 200-char-capped note, node/edge summary counts and a
  deep-cloned workflow document. Rejects non-workflow inputs, bad
  timestamps and invalid sequences.
- `listSnapshots` — newest-first read-only rows without embedded payloads;
  `snapshotById` / `restoreSnapshot` return independent clones (restoring
  never mutates the stored snapshot); `validateSnapshot` re-accepts an
  envelope for file import and fails closed on format/timestamp/document
  errors; `snapshotFile` serializes one envelope.
- The restore path returns the embedded `agentflow.workflow.experimental`
  document, which the editor feeds through its existing `applyWorkflow`
  import + undo history.

### 1.2 Editor UI (`index.html`, `app.js`, `styles.css`)

- New bottom panel *版本快照（本地只读）*: note input, *创建快照* button and
  a snapshot list with timestamp/summary metadata and per-row *恢复*
  buttons. Restore is one undoable transaction (`Ctrl+Z` returns to the
  pre-restore state); snapshots stay in local editor state, never call a
  runtime, and creation failures surface as `snapshot_rejected`.
- No existing panel or data path changed shape; all round-2–7 features
  remain intact.

## 2. Evidence

### 2.1 VM + CLI (`headless-check.mjs`, section 6l)

Both VM contexts load `snapshots.js`. Assertions cover deterministic
timestamp/id generation, note and summary fields, newest-first payload-free
listing, restore returning independent immutable clones, unknown-id and
format/timestamp/document validation negatives, bad-argument creation
rejections, source immutability, and CLI acceptance
(`validated=true`/`compiled=true`) of a restored document — the snapshot
adds no runtime contract.

### 2.2 Real Chrome CDP (new T16 in `headless-drag-browser.mjs`, 12 checks)

Real keyboard/mouse only: note typing + click creates a listed row with
summary counts and clears the input; a real workflow-name edit followed by a
second snapshot gives a two-row newest-first list; restoring the older
snapshot returns the baseline name while the list itself is preserved; the
restore is undone by one `Ctrl+Z`; the embedded document round-trips through
the real file-input import; the envelope passes its own validation gate.
The full suite is deterministic over repeated runs: **136/136 checks**
(T1–T16).

### 2.3 Fresh Rust verdict evidence (one binary per area, no package sweep)

| Test binary | Verdict area | Result |
|---|---|---|
| `orchestration_e2e` | §3/§7.10 orchestration lifecycle | 11 passed / 0 failed |
| `shared_budget_enforcement` | §5 pre-dispatch budget | 9 passed / 0 failed |
| `harness_templates` | §6 user-defined harness | 11 passed / 0 failed |
| `agent_session_ops` | §4 interaction negatives | 4 passed / 0 failed |
| `task_observation` | §9 source mapping/observation | 8 passed / 0 failed |
| `session_stdio` | §10 control plane | 8 passed / 0 failed |

### 2.4 Formal timed acceptance batch

Logs: `docs/implementation/sustainable-collaboration/round8-logs/`. No Rust
source, `Cargo.toml` or `Cargo.lock` was modified this round.

| # | Command | Exit | Time |
|---|---|---|---|
| 01 | `cargo test … --test orchestration_e2e` | 0 | 3.2 s |
| 02 | `cargo test … --test shared_budget_enforcement` | 0 | 1.0 s |
| 03 | `cargo test … --test harness_templates` | 0 | 1.2 s |
| 04 | `cargo test … --test agent_session_ops` | 0 | 0.1 s |
| 05 | `cargo test … --test task_observation` | 0 | 0.1 s |
| 06 | `cargo test … --test session_stdio` | 0 | 0.1 s |
| 07 | `node headless-check.mjs` (VM + real bridge + CLI) | 0 | 0.2 s |
| 08 | `node headless-agent-check.mjs` | 0 | 0.0 s |
| 09 | `node headless-orchestration-check.mjs` | 0 | 0.0 s |
| 10 | `node headless-drag-browser.mjs` (real Chrome CDP) | 0 | 12.1 s |
| 11 | `node headless-orchestration-browser.mjs` | 0 | 16.8 s |
| 12 | `node headless-orchestration.mjs` (real bridge) | 0 | 0.2 s |
| 13 | `node headless-agent-workflow.mjs` (real bridge) | 0 | 0.2 s |

Totals: **51 targeted Rust tests + 151 real-browser assertions (136 CDP +
15 orchestration), 0 failures**. Unlisted targets carry no fresh pass claim
(`NOT_RUN_BY_POLICY`).

## 3. Governance

Opcodes (13), journal events (22), runtime commands (11), internal
decisions (5), hash domains (14), ABI/AFIDL/goldens unchanged. No new
dependency, no `unsafe`, no threads, no commit/push/merge, no `fwq`. Bridge
constraints unchanged (127.0.0.1, bearer token, Origin allowlist). Evidence
generation untouched (`eev-gen-workspace0019`, 186 inputs remains current;
`PENDING_FULL_REGRESSION`). `RELEASE_READINESS=RELEASE_BLOCKED`; P49-B
`NOT_AUTHORIZED`.

## 4. Files changed this round

New: `editor/snapshots.js`.
Modified: `editor/app.js`, `editor/index.html`, `editor/styles.css`,
`editor/headless-check.mjs`, `editor/headless-drag-browser.mjs`,
`editor/README.md`; this report and 13 acceptance logs. No Rust files changed.
