# Sustainable Collaboration Round 3 — Terminal Report

Round: sustainable-collaboration-round3 (2026-11-27)
Scope: goal §7.6 — module **internal editing** with seal-digest invalidation and
forced re-encapsulation/re-seal, plus real CDP browser evidence.
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made; all
changes are working-tree only).
Acceptance mode: **TARGETED_ACCEPTANCE** — only `af-composition` tests and the
editor headless scripts related to this change were executed.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. What changed and why

Round 2 left module bodies read-only: the expansion toggle only previewed the
sealed body. This round makes the body genuinely editable while preserving the
seal contract — a module digest covers canonical body content, so any accepted
edit invalidates the seal and the authoritative `module.seal` op must run before
the document validates again. The browser never computes a digest.

### 1.1 Pure document primitives (`editor/modules.js`, DOM-free, VM-tested)

- `moduleBodyAsDocument(document, moduleId, version)` — extracts one module body
  as a workflow-shaped sub-document, reusing the parent component catalog so
  the normal canvas tools and inspector work unchanged inside the body.
- `editModuleBody(document, moduleId, version, bodyDocument)` — applies an
  edited body fail-closed: unknown module, empty/duplicate body node ids,
  nested module instances, dangling edge endpoints and **boundary port
  tampering** are all rejected. The boundary input/output nodes
  (`boundary-*`) are immutable by design: changing the port surface would
  invalidate crossing edges on the parent graph and requires a fresh
  encapsulation. On acceptance it replaces the body, recomputes
  `capabilities`, and clears `digest` on the definition **and every instance**.
  The input document is never mutated.
- `unsealedModules(document)` — fact rows for empty definition digests and
  stale instance pins, feeding the workbench precheck.

### 1.2 Sub-canvas edit mode (`editor/app.js`, `index.html`, `styles.css`)

- Expanded module instances show a *✎ 内部编辑* button. Entering mode stashes
  the parent document, layout map, id sequence and undo stacks, then opens the
  body in the same canvas with a breadcrumb bar (moved into the topbar so it
  can never overlap canvas content).
- *应用并返回* runs the pure transform; the whole body edit is **one
  undoable top-level transaction** (`Ctrl+Z` restores the sealed document in a
  single step). *放弃编辑* discards everything with no seal change.
- Boundary nodes are additionally protected at the gesture layer: a real
  Delete on one shows `boundary_protected` and leaves the node in place.
- Encapsulation and template instantiation are blocked while editing
  (`mode_guard`), since they assume top-level semantics.
- The precheck now emits `module_unsealed` diagnostics, and the module library
  shows a sealed/unsealed badge plus a *重新密封* button. Clicking it without a
  connected bridge reports `module_seal_failed` instead of inventing a digest;
  with a bridge it posts the existing `module.seal` op (stale digest stripped)
  and re-binds the returned digest via `attachSealedDigest`.

### 1.3 Layout defect found and fixed through real-browser testing

CDP debugging exposed that stacked panels painted over the inspector inputs and
the bottom panels row overflowed the 100vh grid onto the workspace, so real
clicks could not focus property fields and the apply button was being
intercepted by the topbar encapsulate button. Fixes, all in `styles.css` /
`index.html`: grid containment (`minmax(0,1fr)` rows, `overflow: hidden`),
bounded scrollable `.panels` (`max-height: 38vh`), scrollable inspector with
`min-height: 0`, and the edit bar as a full-width topbar flex row.

## 2. Evidence

### 2.1 Real Chrome CDP (`headless-drag-browser.mjs`, 59 assertions, 0 failures)

New T11 section (14 assertions) driven entirely by real mouse/keyboard input —
no JS graph mutation:

1. sealed fixture imported through the real file input shows the sealed badge;
2. real click on *✎ 内部编辑* opens the breadcrumb and swaps the canvas to body
   nodes (instance leaves the canvas while editing);
3. real keyboard edit (click, Ctrl+A, Delete, `Input.insertText`, blur click)
   commits `default=harbour` on a boundary input;
4. apply returns to the parent canvas and clears both digests
   (`{def:"",inst:""}`), precheck reports `module_unsealed`;
5. one `Ctrl+Z` restores the full sealed document in a single transaction;
6. re-enter → real Delete on a boundary node is blocked with
   `boundary_protected`, node survives;
7. cancel restores the parent view with the original digest unchanged;
8. re-enter/apply then *重新密封* without a bridge reports
   `module_seal_failed` and the digest stays empty (no invented identity).

### 2.2 Real af-bridge subprocess (`headless-check.mjs`, VM + token-authed HTTP)

The section-7 bridge flow now includes the full seal lifecycle over the
existing loopback bridge: sealed document validates → body edit invalidates
every seal → `workflow.validate` over HTTP fails with a module error →
restoring the original body content and re-running `module.seal` returns the
**byte-identical content-derived digest** (proving digest stability), the
reattached document has zero unsealed rows and validates green. The pure
primitives are additionally covered by 6f/6g VM assertions (apply, input
immutability, boundary/nested/dangling/duplicate/unknown negatives).

### 2.3 Formal timed acceptance batch

Logs: `docs/implementation/sustainable-collaboration/round3-logs/`.

| # | Command | Exit | Time | Result |
|---|---|---|---|---|
| 01 | `cargo test --locked --offline -j 1 -p af-composition --test workflow_modules` | 0 | 0.0 s | 14 passed / 0 failed |
| 02 | `node editor/headless-check.mjs` (VM + real bridge) | 0 | 0.2 s | `EDITOR_HEADLESS_OK` |
| 03 | `node editor/headless-agent-check.mjs` | 0 | 0.0 s | `AGENT_EDITOR_HEADLESS_OK` |
| 04 | `node editor/headless-drag-browser.mjs` (real Chrome CDP) | 0 | 9.2 s | 59/59 checks, `DRAG_BROWSER_HEADLESS_OK` |
| 05 | `node editor/headless-orchestration-browser.mjs` | 0 | 15.4 s | 15/15 checks, `ORCH_BROWSER_HEADLESS_OK` |
| 06 | `node editor/headless-orchestration.mjs` (real bridge) | 0 | 0.2 s | `ORCHESTRATION_HEADLESS_OK` |
| 07 | `node editor/headless-agent-workflow.mjs` (real bridge) | 0 | 0.1 s | `SCENARIO_H_HEADLESS_OK`, replay handler_calls=0 |

Totals: **14 Rust + 74 real-browser assertions, 0 failures**. No Rust source,
`Cargo.toml` or `Cargo.lock` was modified this round — the seal, validator and
reducer contracts are reused unchanged. Unlisted targets carry no fresh pass
claim (`NOT_RUN_BY_POLICY`).

## 3. Contract and governance

- Opcodes (13), journal events (22), runtime commands (11), internal decisions
  (5), hash domains (14), ABI, AFIDL, historical goldens: unchanged. No new
  session op — the existing `module.seal` performs the re-seal.
- No new external dependency, no `unsafe`, no threads, no commit/push/merge, no
  `fwq` access. Bridge constraints unchanged: 127.0.0.1, bearer token, Origin
  allowlist (the file:// CDP suite therefore proves the UI contract without
  relaxing the Origin rule; authoritative sealing is proven over the real
  bridge from Node, which sends no browser Origin).
- Evidence generation untouched: current published generation remains
  `eev-gen-workspace0019` (186 inputs); this round stays
  `PENDING_FULL_REGRESSION`, no PUBLISHED directory touched.
- `RELEASE_READINESS=RELEASE_BLOCKED`; P49-B `NOT_AUTHORIZED`; production
  providers, C1/C2, cross-UID sockets, MAC, sudo/VM and real power loss remain
  prohibited and untouched.

## 4. Files changed this round

`editor/modules.js`, `editor/app.js`, `editor/index.html`, `editor/styles.css`,
`editor/headless-drag-browser.mjs`, `editor/headless-check.mjs`,
`editor/README.md`; this report and 7 acceptance logs. No Rust files changed.
