# Sustainable Collaboration Round 6 — Terminal Report

Round: sustainable-collaboration-round6 (2026-11-27)
Scope: goal §7.7 — unified node settings surface aggregating parameters,
adapter binding, tool catalog (`tool_catalog`), budgets (`budgets`) and
failure strategy (failure pin), over existing workflow document fields.
Baseline HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (no commits made; all
changes are working-tree only).
Acceptance mode: **TARGETED_ACCEPTANCE** — only editor headless scripts
covering this change were executed. No Rust source was modified this round;
the unchanged `af-compose` validate/inspect CLI is exercised from the VM
harness as the authoritative gate.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`
`RELEASE_READINESS=RELEASE_BLOCKED` (unchanged; P49-B remains `NOT_AUTHORIZED`)

## 1. What changed and why

The inspector previously exposed node parameters, the component select and
the three handle failure fields, but budgets were only editable through raw
JSON, the component-level `tool_catalog` allowlist had no UI at all, and
adapter fields were read-only hints. This round unifies the five setting
classes behind one inspector surface, editing only fields the Rust parser
already admits — no opcode, journal event, runtime command, hash domain or
session op is introduced.

### 1.1 Pure settings primitives (`editor/settings.js`, new, DOM-free)

- `BUDGET_DIMENSIONS` — the exact eight `BudgetLimits` dimensions
  (`model_calls`, `tool_calls`, `invocations`, `loop_iterations`,
  `retry_occurrences`, `advance_turns`, `context_bytes`, `output_bytes`).
  `parseBudgetValue` mirrors the Rust rule: blank means unset, otherwise a
  non-negative integer; `setBudgetDimension` replaces/removes one dimension
  and rejects unknown keys; `validateBudgets` returns human-readable
  `budget_rejected`-equivalent errors including non-object input.
- Adapter binding: `setAdapterField` updates the shared component record
  (behavior/version/prefix/assembly_pin/support/failure), refuses
  non-`simulated` support and unknown fields/components; `boundComponent`
  resolves the node→component link.
- `setToolCatalog` / `parseToolCatalogText` — the component-level allowlist
  as trimmed, de-duplicated string arrays with type fail-closed; empty
  catalogs keep their existing fail-closed tool-action semantics.
- Failure pin: `isValidFailureDigest` (64 lowercase hex) and
  `validateFailurePin` matching the precheck/CLI `bad_failure_pin` rule.
- `nodeSettingsSections` — declarative section descriptors
  (params/adapter/tool_catalog/failure/budgets) the inspector renders per
  node kind. Every transform clones its input; the source document is never
  mutated.

### 1.2 Unified inspector UI (`app.js`, `index.html`, `styles.css`)

- **Parameters**: existing node fields unchanged.
- **Adapter 绑定** (agent/tool nodes): real form controls for behavior (the
  nine admitted simulator behaviors), version, prefix, assembly pin, support
  and optional failure string, editing the component every bound node
  shares, with fail-closed diagnostics.
- **工具目录 tool_catalog**: comma/newline textarea committed to the
  component's allowlist (trim + dedupe), with an explicit empty-catalog
  fail-closed hint.
- **预算 budgets**: an eight-cell document-level card present inside every
  node inspector **and** in the no-selection view; blank = no bound, invalid
  input keeps the offending text, gets a red `settings-input-bad` outline and
  a `budget_rejected` diagnostic without mutating state; valid edits flow
  through the normal undo history and precheck.
- **失败策略 failure pin** (handle nodes): the three fields now live in a
  titled section with live digest validation and an inline hint before the
  CLI rejects the document.
- All edits use the existing history/precheck paths; export/import carries
  them as ordinary document fields.

## 2. Evidence

### 2.1 VM + CLI (`headless-check.mjs`, section 6j)

Both VM contexts load `settings.js`. Assertions cover: all eight dimensions
present; budget set/unset/non-integer/unknown-dimension rejection;
`validateBudgets` object/type/non-negative rules; adapter updates, the
`simulated`-only guard, unknown component/field rejection and source
immutability; catalog trim/dedupe/type checks; failure-pin valid/invalid
cases including empty pin; section descriptors for agent
(params/adapter/tool_catalog/budgets) and handle (params/failure/budgets)
nodes. The authoritative CLI then accepts a document carrying edited
budgets plus a tool catalog (`validated=true` / `compiled=true`) and
**rejects** a document with a negative budget with a `budget` error, proving
the local validation mirrors the runtime contract rather than inventing one.

### 2.2 Real Chrome CDP (new T14 in `headless-drag-browser.mjs`, 11 checks)

Driven entirely by real mouse/keyboard input; `Runtime.evaluate` only reads
state/DOM:

1. the budget card renders eight inputs with no node selected; a real
   keyboard edit commits `tool_calls=6` and keeps the precheck clean;
2. a non-integer budget is rejected: diagnostic shown, state unchanged,
   `settings-input-bad` class present on the live field;
3. an agent node exposes ≥5 adapter controls and the catalog editor; the
   behavior **native select** changes through real arrow-key + Enter
   navigation (headless native selects ignore letter/char events — an
   evidence-driven finding);
4. a real catalog edit (`search, lookup, search`) lands de-duplicated as
   `["search","lookup"]` on the component;
5. export contains both edits and a real file-input import restores them;
6. a handle fixture imported through the real file input shows no hint with
   a valid pin and flags an invalid digest live with the bad-input class and
   hint.

The full drag suite is deterministic over repeated runs and now holds
106/106 checks (T1–T14).

### 2.3 Formal timed acceptance batch

Logs: `docs/implementation/sustainable-collaboration/round6-logs/`. No Rust
source, `Cargo.toml` or `Cargo.lock` was modified this round.

| # | Command | Exit | Time | Result |
|---|---|---|---|---|
| 01 | `node editor/headless-check.mjs` (VM + real af-bridge + af-compose CLI) | 0 | 0.2 s | `EDITOR_HEADLESS_OK` |
| 02 | `node editor/headless-agent-check.mjs` | 0 | 0.0 s | `AGENT_EDITOR_HEADLESS_OK` |
| 03 | `node editor/headless-orchestration-check.mjs` | 0 | 0.0 s | `ORCH_EDITOR_HEADLESS_OK` |
| 04 | `node editor/headless-drag-browser.mjs` (real Chrome CDP) | 0 | 11.2 s | 106/106 checks, `DRAG_BROWSER_HEADLESS_OK` |
| 05 | `node editor/headless-orchestration-browser.mjs` | 0 | 16.3 s | 15/15 checks, `ORCH_BROWSER_HEADLESS_OK` |
| 06 | `node editor/headless-orchestration.mjs` (real bridge) | 0 | 0.3 s | `ORCHESTRATION_HEADLESS_OK` |
| 07 | `node editor/headless-agent-workflow.mjs` (real bridge) | 0 | 0.1 s | `SCENARIO_H_HEADLESS_OK`, replay handler_calls=0 |

Totals: **121 real-browser assertions (106 CDP + 15 orchestration), 0
failures**, plus VM/bridge/CLI suites green. Unlisted targets carry no fresh
pass claim (`NOT_RUN_BY_POLICY`).

## 3. Contract and governance

- Opcodes (13), journal events (22), runtime commands (11), internal
  decisions (5), hash domains (14), ABI, AFIDL, historical goldens:
  unchanged. Every edited field is parsed and enforced by existing Rust
  code (`SimulatedComponent`, `BudgetLimits`, handle failure pins).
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

New: `editor/settings.js`.
Modified: `editor/app.js`, `editor/index.html`, `editor/styles.css`,
`editor/headless-check.mjs`, `editor/headless-drag-browser.mjs`,
`editor/README.md`; this report and 7 acceptance logs. No Rust files changed.
