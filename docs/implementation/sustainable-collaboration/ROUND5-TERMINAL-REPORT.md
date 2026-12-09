# Sustainable Collaboration Round 5 — Terminal Report

Round: sustainable-collaboration-round5 (2026-11-27)
Scope: goal §7.5 — Scratch-style nested control blocks created from canvas
selections, reusing existing control kinds, validation and undo paths.
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made; all
changes are working-tree only).
Acceptance mode: **TARGETED_ACCEPTANCE** — only editor headless scripts
covering this change were executed. No Rust source was modified this round, so
no Rust test target is part of the ledger; the unchanged `af-compose`
validate/inspect CLI is exercised from the VM harness as the authoritative
acceptance gate.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. What changed and why

The editor could place control nodes one at a time but could not group an
existing selection into a nested container — the Scratch "wrap block in
block" interaction was missing (completion-verifier gap §7.5). This round
adds it as pure document transformations over the **existing** `sequence`
control kind: no opcode, journal event, runtime command, hash domain or
session op is introduced.

### 1.1 Pure transforms (`editor/scratch.js`, new, DOM-free)

- `wrapSelection(document, selectedIds, spec)` — wraps a closed control
  subtree in a fresh `sequence` container:
  - validates non-empty selection, known nodes, safe wrapper id
    (`/^[a-z0-9-]+$/`, no collisions), no `input`/`output`/`module` data
    leaves, and the same control-closure rule as module encapsulation
    (every control child of a selected node is selected too);
  - the wrapper takes the selection's place via a single-pass parent
    rewrite (`rewriteParentForWrap`) honoring every parent slot shape —
    sequence/parallel accept many children, branch/retry/handle/loop slots
    accept exactly one and fail closed otherwise;
  - wrapping the whole tree replaces `document.root`; data edges are never
    touched (wrapped nodes keep their ids; a sequence has no data ports);
  - nesting works naturally — wrapping a selection that already contains a
    container produces nested sequences; the input document is never
    mutated.
- `unwrapContainer(document, containerId)` — flattens one sequence container
  back into its parent slots (multi-ids only into multi-child slots; root
  unwrap requires a single child), removes the container and preserves all
  other nodes/edges.
- `replaceChildRef` — shared slot-aware rewrite used by unwrap, exported for
  unit-level reuse.
- `modules.js` exports the already-internal `findControlParent` so scratch
  reuses one control-tree implementation instead of duplicating it.

### 1.2 Editor UI (`app.js`, `index.html`, `README.md`)

- Two topbar buttons: *Scratch 嵌套* (`#scratch-wrap`) and *Scratch 解包*
  (`#scratch-unwrap`), disabled by mode guards while editing a module body.
- Wrap goes through the existing `commitDocument` history path, so the whole
  wrap is **one undoable transaction** (`Ctrl+Z` restores the prior graph in
  one step); the new wrapper becomes the active selection.
- Unwrap requires exactly one selected sequence; illegal selections report
  `scratch_unwrap_rejected`, empty/illegal wraps report
  `scratch_wrap_rejected` / `selection_empty`. The existing precheck runs
  after every action and stays clean for valid wrappings.

## 2. Evidence

### 2.1 VM + CLI (`headless-check.mjs`, section 6i)

Both VM contexts now load `scratch.js`. Assertions cover: sibling wrap
(container children, parent rewrite, untouched edges, root unchanged),
source-document immutability, precheck acceptance on the imported wrapped
graph, two-level nesting and full byte-identical rewind through two
unwraps, root replacement wrap/unwrap, and nine fail-closed negatives (empty
selection, unknown node, unsafe/colliding id, control-closure violation,
data-leaf kind, mixed parents, non-sequence/unknown unwrap). The unchanged
Rust CLI then accepts a scratch-wrapped workflow — `af-compose validate`
prints `validated=true` and `af-compose inspect` prints `compiled=true` —
proving the feature adds no runtime contract.

### 2.2 Real Chrome CDP (new T13 in `headless-drag-browser.mjs`, 16 checks)

Driven entirely by real mouse/keyboard input; `Runtime.evaluate` only reads
state/DOM:

1. empty-selection wrap rejected with `selection_empty`;
2. real plain click + real shift-click multi-selects two siblings, wrap adds
   one sequence container holding exactly them, parent `flow` references it,
   precheck stays clean;
3. inspector renders the wrapper's children;
4. one `Ctrl+Z` removes the wrapper and restores the original `flow` order;
5. re-select + re-wrap recreates a selected container (id sequence is
   history-backed, so the post-undo id is deterministically reused);
6. a four-node closed subtree is multi-selected and wrapped again, producing
   a genuinely nested outer container;
7. unwrap flattens the outer container; unwrapping a non-sequence selection
   is rejected with `scratch_unwrap_rejected`;
8. the wrapped graph survives export → real file-input import round-trip.

A new `shiftClick(selector)` CDP helper was added: it issues genuine
shift-modifier mouse events, verifies via hit-testing that the press landed
on the intended node and that the selection set changed, and re-issues real
events on a miss (never a synthetic `.click()`). This removed headless
scroll-related flakiness and the full suite is deterministic over repeated
runs.

### 2.3 Formal timed acceptance batch

Logs: `docs/implementation/sustainable-collaboration/round5-logs/`. No Rust
source, `Cargo.toml` or `Cargo.lock` was modified this round.

| # | Command | Exit | Time | Result |
|---|---|---|---|---|
| 01 | `node editor/headless-check.mjs` (VM + real af-bridge + af-compose CLI) | 0 | 0.2 s | `EDITOR_HEADLESS_OK` |
| 02 | `node editor/headless-agent-check.mjs` | 0 | 0.0 s | `AGENT_EDITOR_HEADLESS_OK` |
| 03 | `node editor/headless-orchestration-check.mjs` | 0 | 0.0 s | `ORCH_EDITOR_HEADLESS_OK` |
| 04 | `node editor/headless-drag-browser.mjs` (real Chrome CDP) | 0 | 10.3 s | 95/95 checks, `DRAG_BROWSER_HEADLESS_OK` |
| 05 | `node editor/headless-orchestration-browser.mjs` | 0 | 15.7 s | 15/15 checks, `ORCH_BROWSER_HEADLESS_OK` |
| 06 | `node editor/headless-orchestration.mjs` (real bridge) | 0 | 0.2 s | `ORCHESTRATION_HEADLESS_OK` |
| 07 | `node editor/headless-agent-workflow.mjs` (real bridge) | 0 | 0.1 s | `SCENARIO_H_HEADLESS_OK`, replay handler_calls=0 |

Totals: **110 real-browser assertions (95 CDP + 15 orchestration), 0
failures**, plus VM/bridge/CLI suites green across two deterministic CDP
runs. Unlisted targets carry no fresh pass claim (`NOT_RUN_BY_POLICY`).

## 3. Contract and governance

- Opcodes (13), journal events (22), runtime commands (11), internal
  decisions (5), hash domains (14), ABI, AFIDL, historical goldens:
  unchanged. The wrapper is a normal `sequence` node parsed, validated and
  lowered by existing code.
- No new external dependency, no `unsafe`, no threads, no commit/push/merge,
  no `fwq` access. Bridge constraints unchanged (127.0.0.1, bearer token,
  Origin allowlist); authoritative CLI/bridge acceptance runs from Node
  without browser Origin.
- Evidence generation untouched: current published generation remains
  `eev-gen-workspace0019` (186 inputs); round stays
  `PENDING_FULL_REGRESSION`, no PUBLISHED directory touched.
- `RELEASE_READINESS=RELEASE_BLOCKED`; P49-B `NOT_AUTHORIZED`; production
  providers, C1/C2, cross-UID sockets, MAC, sudo/VM and real power loss remain
  prohibited and untouched.

## 4. Files changed this round

New: `editor/scratch.js`.
Modified: `editor/modules.js` (one additional export),
`editor/app.js`, `editor/index.html`, `editor/headless-check.mjs`,
`editor/headless-drag-browser.mjs`, `editor/README.md`; this report and 7
acceptance logs. No Rust files changed.
