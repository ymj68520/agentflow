# Sustainable Collaboration Round 4 — Terminal Report

Round: sustainable-collaboration-round4 (2026-11-27)
Scope: goal §7.1 — unified asset library aggregating the four asset classes
(component / harness / module / agent) with category filtering and free-text
search, plus real Chrome CDP evidence.
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made; all
changes are working-tree only).
Acceptance mode: **TARGETED_ACCEPTANCE** — only editor headless scripts
covering this change were executed. No Rust source was modified this round, so
no Rust test target is part of the ledger (the existing debug binaries used by
the bridge scripts are reused unchanged).
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. What changed and why

The asset surfaces were previously three disconnected sidebar sections
(模拟组件库, 可复用模块库, the harness template select) with no shared
filtering or search. This round replaces them with one unified panel while
reusing every existing action path — no new runtime contract, op, digest
calculation or execution path was introduced.

### 1.1 Pure aggregation primitives (`editor/assets.js`, new, DOM-free)

- `collectAssets(document)` builds one flat typed row list:
  - **component** — tool-role sim components (`action: add-node`, kind `tool`);
  - **agent** — agent-role sim components (`action: add-node`, kind `agent`);
  - **harness** — the five-template catalog mirroring the Rust
    `harness_template_catalog()` (react, plan-execute-review,
    generate-critique-refine, router-specialist, free-composition);
  - **module** — embedded module definitions with `sealed`/`unsealed` badges
    and identity metadata.
- `filterAssets(rows, category, query)` — category filtering over the fixed
  four-type closure plus case-insensitive substring search across title,
  subtitle, badges and metadata; an unknown category fails closed instead of
  silently showing everything.
- `assetCounts(rows)` — per-type counts for the filter chips. The input
  document is never mutated; rows are read-only views.

### 1.2 Single panel UI (`index.html`, `app.js`, `styles.css`)

- One **统一资产库** section replaces the three old sections: search box
  (`#asset-search`), five filter chips (全部/组件/Harness/Module/Agent with
  active-state styling) and one scrollable row list (`#asset-library`) with
  per-type color labels and seal badges.
- Row actions, all pre-existing paths:
  - `+ 节点` → normal `makeNode` factory with the chosen component explicitly
    bound, through the standard undo history;
  - `实例化` (harness) → existing `harness.instantiate` bridge op
    (honest `template_failed` without a connected bridge, unchanged behavior);
  - `+ 实例` (module) → existing `addModuleInstance` pure transform;
  - `重新密封` (unsealed modules) → existing `module.seal` bridge op via the
    round-3 re-seal flow.
- Filter/search state survives `renderAll()`; an empty result shows an
  explicit muted placeholder. The node palette, inspector, runtime panels and
  all round-1–3 features (undo/redo, module body editing, observation) are
  untouched.

## 2. Evidence

### 2.1 Pure-logic VM tests (`headless-check.mjs`, section 6h)

The VM harness now loads `assets.js` in both of its contexts and asserts: the
four-type closure, row counts per class on a sealed document, role-based
component/agent split (no cross-class rows), module seal badge and action
metadata, `all`/category filtering, unknown-category fail-closed, search over
title/badge/metadata including zero-match, chip counts, and empty-document
robustness. The same run still completes the full real-bridge lifecycle
(`EDITOR_HEADLESS_OK`).

### 2.2 Real Chrome CDP (new T12 in `headless-drag-browser.mjs`, 20 checks)

Driven entirely by real mouse clicks and keyboard input — `Runtime.evaluate`
is used only to read DOM/state, never to mutate the graph:

1. the example document aggregates into one panel (2 agent + 1 tool + 5
   harness = 8 rows);
2. real clicks on every filter chip produce the expected row counts, the
   active chip follows each selection, and the empty Module category shows
   the muted placeholder; restoring 全部 returns all rows;
3. real keyboard search (`Input.insertText`) narrows to `research-agent`,
   appending a non-matching suffix yields zero rows, and Ctrl+A/Delete
   restores the full list;
4. a real row-action click adds one canvas node bound to `source-lookup`
   (kind `tool`);
5. after importing a sealed module fixture through the real file input, the
   Module category shows the sealed row and its `+ 实例` action instantiates a
   module node through the same panel.

A headless-window finding was absorbed as part of the evidence: the palette
scrolls, so filter/action chips below the fold required the existing
`scrollIntoView`-based `visibleBox` helper (human-equivalent, read-only
geometry) — no hidden JS actuation.

### 2.3 Formal timed acceptance batch

Logs: `docs/implementation/sustainable-collaboration/round4-logs/`. No Rust
source, `Cargo.toml` or `Cargo.lock` was modified this round.

| # | Command | Exit | Time | Result |
|---|---|---|---|---|
| 01 | `node editor/headless-check.mjs` (VM + real af-bridge) | 0 | 0.2 s | `EDITOR_HEADLESS_OK` |
| 02 | `node editor/headless-agent-check.mjs` | 0 | 0.0 s | `AGENT_EDITOR_HEADLESS_OK` |
| 03 | `node editor/headless-orchestration-check.mjs` | 0 | 0.0 s | `ORCH_EDITOR_HEADLESS_OK` |
| 04 | `node editor/headless-drag-browser.mjs` (real Chrome CDP) | 0 | 8.9 s | 79/79 checks, `DRAG_BROWSER_HEADLESS_OK` |
| 05 | `node editor/headless-orchestration-browser.mjs` | 0 | 15.8 s | 15/15 checks, `ORCH_BROWSER_HEADLESS_OK` |
| 06 | `node editor/headless-orchestration.mjs` (real bridge) | 0 | 0.2 s | `ORCHESTRATION_HEADLESS_OK` |
| 07 | `node editor/headless-agent-workflow.mjs` (real bridge) | 0 | 0.1 s | `SCENARIO_H_HEADLESS_OK`, replay handler_calls=0 |

Totals: **94 real-browser assertions (79 CDP + 15 orchestration), 0
failures**, plus the VM/bridge lifecycle suites green. Unlisted targets carry
no fresh pass claim (`NOT_RUN_BY_POLICY`).

## 3. Contract and governance

- Opcodes (13), journal events (22), runtime commands (11), internal
  decisions (5), hash domains (14), ABI, AFIDL, historical goldens:
  unchanged. No new session op — rows only call `harness.instantiate`,
  `module.seal`, `addModuleInstance` and the normal node factory.
- No new external dependency, no `unsafe`, no threads, no commit/push/merge,
  no `fwq` access. Bridge constraints unchanged (127.0.0.1, bearer token,
  Origin allowlist); the CDP suite stays on `file://` and proves UI behavior,
  while authoritative ops remain covered through the token-authed Node/bridge
  path which sends no browser Origin.
- Evidence generation untouched: current published generation remains
  `eev-gen-workspace0019` (186 inputs); round stays
  `PENDING_FULL_REGRESSION`, no PUBLISHED directory touched.
- `RELEASE_READINESS=RELEASE_BLOCKED`; P49-B `NOT_AUTHORIZED`; production
  providers, C1/C2, cross-UID sockets, MAC, sudo/VM and real power loss remain
  prohibited and untouched.

## 4. Files changed this round

New: `editor/assets.js`.
Modified: `editor/index.html`, `editor/app.js`, `editor/styles.css`,
`editor/headless-drag-browser.mjs`, `editor/headless-check.mjs`,
`editor/README.md`; this report and 7 acceptance logs. No Rust files changed.
