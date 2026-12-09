# Sustainable Collaboration Round 7 — Terminal Report

Round: sustainable-collaboration-round7 (2026-11-27)
Scope: goal §7.13 — unified execution timeline aggregating Conversation,
Action, Observation, Journal and budget evidence, reusing existing run-record
exports and read-only session ops.
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made; all
changes are working-tree only).
Acceptance mode: **TARGETED_ACCEPTANCE** — only editor headless scripts
covering this change were executed. No Rust source was modified this round;
the unchanged `af-bridge` process is driven as the authoritative evidence
source.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. What changed and why

The editor had separate Conversation, Journal and run-record views;
Action/Observation existed only inside raw transcript text and no single
ordered timeline existed (completion-verifier gap §7.13). This round adds a
pure normalization layer and one panel over **existing** data shapes — no
opcode, journal event, runtime command, hash domain or session op is added.

### 1.1 Pure normalization (`editor/timeline.js`, new, DOM-free)

- `parseEnvelope(content)` classifies the historical envelope grammar the
  Rust adapter/envelope crates already define: `action=tool&tool=…&args=…`,
  `action=final&answer=…`, `action=unknown&reason=…` → Action;
  `obs=<tool>:<value>` → Observation; plain transcript text stays a
  Conversation entry.
- `buildTimeline(sources)` merges any subset of `{conversation, journal,
  budget, runRecord}` into one ordered entry list with five closed types
  (`conversation`/`action`/`observation`/`journal`/`budget`):
  - model messages carrying action envelopes become Action rows, tool
    `obs=` messages become Observation rows, other messages remain
    Conversation rows;
  - run-record `journal` → Journal rows, `invocations` → Action rows
    (structured attempts with node/component/attempt/outcome), `outputs`
    → Observation rows;
  - `run.budget` / record budget fields → one budget-observation snapshot
    plus one row per pre-dispatch refusal (with a `refusal` badge);
  - ordering uses each source's own seq plus a documented per-source tie
    rank — the view never claims a cross-source global clock.
- `filterTimeline` (fixed five-type closure; unknown type fails closed) and
  `timelineCounts`; every transform clones its inputs.

### 1.2 Panel UI (`index.html`, `app.js`, `styles.css`)

- New bottom panel with search box, six filter chips (全部 + five types,
  live counts in the header), an agent-session/run-id form and a
  *从会话拉取（只读 op）* button.
- Importing a run-record now also populates the timeline through the same
  pure builder (the legacy run-record view is unchanged).
- The live pull posts only existing read-only ops — `agent.run.journal`,
  `run.budget`, optionally `agent.conversation` — then normalizes
  client-side. Without a connected bridge it reports
  `timeline_pull_failed` instead of fabricating evidence.
- Rows carry type labels, seq, source and origin; refusals are badged.

## 2. Evidence

### 2.1 VM + real bridge (`headless-check.mjs`, section 6k + bridge section)

Both VM contexts load `timeline.js`. Pure assertions cover envelope
classification (all four shapes + plain text + null), a four-message
conversation producing exactly 2 actions / 1 observation / 1 conversation
row, three journal events, budget snapshot, ordering, filters, free-text
search, unknown-type fail-closed, and run-record normalization (journal,
invocation→action, output→observation, budget snapshot + refusal row with
the `refusal` badge), plus source immutability. Over the **real af-bridge
subprocess**, `run.journal` and `run.budget` responses (including a real
pre-dispatch refusal from a zero-budget run) are normalized and filtered —
no mocks.

`headless-agent-workflow.mjs` (real agent bridge lifecycle) now builds the
unified timeline from the actual `agent.conversation` + `agent.run.journal`
responses of a completed agent task and asserts real model envelopes
classify as Action rows, all rows stay inside the five-type closure, and
the journal filter is type-pure — end-to-end Action/Observation evidence
from backend-produced facts (`SCENARIO_H_HEADLESS_OK`, replay still
handler_calls=0).

### 2.2 Real Chrome CDP (new T15 in `headless-drag-browser.mjs`, 18 checks)

A run-record fixture (4 journal events, 2 invocations, 1 output, budget
limits + one refusal) is imported through the real file input and drives
the panel entirely through real mouse/keyboard input:

1. the record populates exactly 9 typed rows;
2. real-click filter chips produce the expected counts
   (journal 4 / action 2 / observation 1 / budget 2 / conversation 0),
   active-chip state follows each click, empty category shows the muted
   placeholder and 全部 restores all rows;
3. real keyboard search narrows to the unique refusal row (badge text
   asserted) and restores on clear;
4. action rows trace to invocations, the output row to its node id;
5. a live pull with no bridge reports `timeline_pull_failed` honestly.

Two headless interaction defects were found and fixed during evidence
work: search text also matches raw snapshot JSON (switched to the
UI-composed refusal title phrase), and scroll-into-view on a neighboring
form field moved the pull button so stale coordinates missed it
(re-measure immediately before the click, consistent with prior rounds).
The full drag suite is deterministic over repeated runs: **124/124 checks**.

### 2.3 Formal timed acceptance batch

Logs: `docs/implementation/sustainable-collaboration/round7-logs/`. No Rust
source, `Cargo.toml` or `Cargo.lock` was modified this round.

| # | Command | Exit | Time | Result |
|---|---|---|---|---|
| 01 | `node editor/headless-check.mjs` (VM + real af-bridge + CLI) | 0 | 0.2 s | `EDITOR_HEADLESS_OK` |
| 02 | `node editor/headless-agent-check.mjs` | 0 | 0.0 s | `AGENT_EDITOR_HEADLESS_OK` |
| 03 | `node editor/headless-orchestration-check.mjs` | 0 | 0.0 s | `ORCH_EDITOR_HEADLESS_OK` |
| 04 | `node editor/headless-drag-browser.mjs` (real Chrome CDP) | 0 | 8.7 s | 124/124 checks, `DRAG_BROWSER_HEADLESS_OK` |
| 05 | `node editor/headless-orchestration-browser.mjs` | 0 | 7.5 s | 15/15 checks, `ORCH_BROWSER_HEADLESS_OK` |
| 06 | `node editor/headless-orchestration.mjs` (real bridge) | 0 | 0.2 s | `ORCHESTRATION_HEADLESS_OK` |
| 07 | `node editor/headless-agent-workflow.mjs` (real bridge) | 0 | 0.2 s | `SCENARIO_H_HEADLESS_OK`, replay handler_calls=0 |

Totals: **139 real-browser assertions (124 CDP + 15 orchestration), 0
failures**, plus VM/bridge/CLI suites green across deterministic repeated
CDP runs. Unlisted targets carry no fresh pass claim (`NOT_RUN_BY_POLICY`).

## 3. Contract and governance

- Opcodes (13), journal events (22), runtime commands (11), internal
  decisions (5), hash domains (14), ABI, AFIDL, historical goldens:
  unchanged. The panel consumes `agent.conversation`, `agent.run.journal`,
  `run.budget` and run-record exports as they already exist.
- No new external dependency, no `unsafe`, no threads, no commit/push/merge,
  no `fwq` access. Bridge constraints unchanged (127.0.0.1, bearer token,
  Origin allowlist); the `file://` CDP suite proves UI behavior while
  authoritative ops are exercised from the token-authed Node/bridge path
  which sends no browser Origin.
- Evidence generation untouched: current published generation remains
  `eev-gen-workspace0019` (186 inputs); round stays
  `PENDING_FULL_REGRESSION`, no PUBLISHED directory touched.
- `RELEASE_READINESS=RELEASE_BLOCKED`; P49-B `NOT_AUTHORIZED`; production
  providers, C1/C2, cross-UID sockets, MAC, sudo/VM and real power loss remain
  prohibited and untouched.

## 4. Files changed this round

New: `editor/timeline.js`.
Modified: `editor/app.js`, `editor/index.html`, `editor/styles.css`,
`editor/headless-check.mjs`, `editor/headless-drag-browser.mjs`,
`editor/headless-agent-workflow.mjs`, `editor/README.md`; this report and 7
acceptance logs. No Rust files changed.
