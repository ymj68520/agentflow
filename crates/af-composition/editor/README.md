# AgentFlow Composition Editor (static, zero-dependency prototype)

A Scratch-style local visual authoring prototype for the
`agentflow.workflow.experimental` v1 document. Open `index.html` directly in a
browser — there is no build step, no framework, no external network request and
**no local service**.

## What it does

- Left palette grouped by category: typed input/output, agent/tool (INVOKE), and
  the six control structures (`sequence`, `branch`/SELECT, `retry`, `handle`,
  `parallel`, `loop`/FOREACH).
- Central canvas: add nodes, drag them, connect ports (click an output port then
  an input port), click an edge to delete it. Ports carry their value type
  (`string` / `int64` / `bool` / `list`); illegal connections are rejected with
  the same diagnostic codes the Rust validator uses (`bad_port`,
  `port_type_mismatch`, `duplicate_input`, `control_has_no_data_port`,
  `value_join_blocked`, `loop_local_escape`).
- Right inspector: node id, typed input parameters and defaults, component
  binding/version/assembly pin, control children, branch cases, retry/handle
  pins, loop items and output names.
- **Unified node settings** (goal §7.7): the inspector aggregates the five
  setting classes over existing document fields — node parameters, adapter
  binding (component behavior/version/prefix/assembly pin/support/failure),
  the `tool_catalog` allowlist (component-level, comma/newline edited,
  de-duplicated), the eight-dimension `budgets` envelope (document-level,
  available even without a node selection; empty means unset) and the handle
  failure pin with live 64-hex validation. Every edit goes through the
  normal undo history and the existing precheck/CLI validation paths
  (`budget_rejected`, `bad_failure_pin`); no new opcode or runtime contract
  is introduced.
- **Unified execution timeline** (goal §7.13): one bottom panel normalizes
  the existing read-only evidence into five typed entry classes —
  Conversation, Action (`action=tool|final|unknown` envelopes), Observation
  (`obs=<tool>:<value>`), Journal and budget observations/refusals. Sources
  are an imported run-record or a live pull through the existing
  `agent.conversation` / `agent.run.journal` / `run.budget` session ops (the
  browser only posts envelopes; with no bridge it reports
  `timeline_pull_failed` rather than fabricating rows). Filter chips and
  free-text search operate on the normalized rows; no new runtime contract.
- **Local version snapshots** (goal §7.8): the snapshot panel takes
  timestamped, annotated read-only copies of the current workflow document
  (`agentflow.snapshot.experimental` envelopes with node/edge summaries).
  Restore feeds the embedded document back through the normal
  import/undo path (one undoable transaction); snapshots stay in local
  editor state, never hit a runtime, and add no opcode or session op.
  Snapshot envelopes carry their own validation gate for future file-based
  export/import.
- Import/export exact `agentflow.workflow.experimental` v1 JSON. Canvas
  coordinates are kept out of the workflow document.
- A local pre-check mirrors the port and control-tree rules in
  `crates/af-composition/src/model.rs` and `src/catalog.rs`. It is a hint only;
  the **af-compose CLI remains the authoritative validator**.
- A run-record panel imports the read-only evidence produced by
  `af-compose runs … --export` and renders the terminal state, journal events,
  outputs and invocation counts.
- A runtime workbench panel talks to an explicitly started local loopback
  bridge. It never generates business results: every button posts a session
  request envelope and the sealed reducer path does the work.
- Budget envelopes (`budgets`) and component tool catalogs
  (`tool_catalog`) survive import/export round-trips.
- **Unified asset library** (goal §7.1): one sidebar panel aggregates the
  four asset classes — tool-role **components**, agent-role **agents**, the
  five **harness** templates and embedded **modules** — with category filter
  chips and free-text search over titles, subtitles, badges and metadata.
  Row actions reuse only existing paths: node creation with the chosen
  component binding, `harness.instantiate`, module instantiation
  (`addModuleInstance`) and `module.seal` re-sealing. No new runtime contract
  or op is introduced; the panel is a read/action view over the document.
- **Reusable modules**: shift-click several nodes and use *封装选中为模块*
  to encapsulate a closed control subtree into an
  `agentflow.module.experimental` module with typed input/output boundary
  ports. The content digest is sealed by the authoritative `module.seal`
  session op (the editor never computes a hash). Embedded modules appear in
  the unified asset library's Module category and can be instantiated any
  number of times; each instance gets stable prefixed ids and independent
  state.
- **Scratch nested control blocks** (goal §7.5): multi-select a closed
  control subtree (shift-click) and use *Scratch 嵌套* to wrap it in a new
  `sequence` container that takes the selection's place in the parent control
  tree; the operation is nestable (containers can wrap containers) and fully
  reversible via *Scratch 解包*. These are ordinary sequence nodes, so the
  existing precheck, CLI validate/compile, undo history and data edges work
  unchanged — no new opcode or runtime contract. Selections failing the
  closed-subtree rule, data-leaf nodes (input/output/module) or empty
  selections are rejected with `scratch_wrap_rejected` /
  `scratch_unwrap_rejected` diagnostics.
- **Module internal editing**: an expanded module instance offers *✎ 内部编辑*,
  which opens the body in the same canvas (breadcrumb bar, parent graph
  stashed). All normal canvas tools work inside the body. The boundary
  input/output nodes are immutable — deleting one is blocked, and the pure
  `editModuleBody` transform rejects any boundary, nested-module, duplicate-id
  or dangling-edge tampering. Applying an edit clears the seal on the
  definition and every instance; the precheck then reports `module_unsealed`
  and the Rust validator rejects the document until *重新密封* re-runs
  `module.seal` and re-binds the content-derived digest. The whole body edit
  is one undoable top-level transaction; *放弃编辑* discards it.
- **User-defined harness templates**: the palette instantiates the four
  builder templates (react, plan-execute-review, generate-critique-refine,
  router-specialist) through the `harness.instantiate` session op. The
  returned document is generated by the Rust builder, never a hand-written
  fixture, and carries the `COMPILE_TIME_BOUNDED_UNROLLING` marker.
- Undo/redo history over serialized document **and layout** snapshots: every
  structural mutation (add, drag-move, connect, delete, paste, clear,
  inspector edits, module operations) is one transaction, with `Ctrl/⌘+Z`,
  `Ctrl/⌘+Y` / `Ctrl/⌘+Shift+Z` shortcuts, disabled-state buttons and a
  60-entry cap. Occurrence-driven node highlighting (green/red) from imported
  run records, including prefixed module nodes such as `i2__writer`.

## Runtime workbench (optional, opt-in)

The editor is static by default. For real-time control, start the
experimental bridge in a separate terminal:

```sh
TOKEN="$(head -c 24 /dev/urandom | base64)"
cargo build --locked --offline -j 1 -p af-composition --bin af-bridge
target/debug/af-bridge --studio --port 8731 --token "$TOKEN" --projects "$HOME/agentflow-studio"
```

Open the printed `studio_url` in a normal browser. The page and the session
API share that origin. Type `$TOKEN` into the Studio panel; the process does
not echo it, and it is not part of the URL. Available actions: `session.create/close`, `workflow.validate`,
`workflow.compile`, `run.prepare`, `run.start_driver`, single-turn
`run.advance`, `run.start`, `run.cancel`, handler-free
`run.replay_existing`, `run.export_bundle`, plus `run.list`, journal,
instances, budget/refusal and error views. The module workbench adds
`module.seal`, `module.list`, `module.expand`, `registry.snapshot`,
`harness.templates` and `harness.instantiate` on the same guarded surface.

Bridge safeguards: binds `127.0.0.1` only; bearer/`X-Session-Token`
authentication on every API request; browser `Origin` must be loopback
same-port; 1 MiB body cap; 30s socket timeout; `--studio` serves a fixed
editor allowlist from the same origin and does not require the token for
those GETs. The token is not echoed, not placed in the URL, and not embedded
in static files. There is no arbitrary file, shell, or external-network
primitive.

## Boundary (what it deliberately does not do)

- The editor never executes business logic and never decides a run result. It
  only edits documents and displays evidence produced by the Rust runtime;
  there is no second executor.
- Without an explicitly started local bridge the editor is static.
- `parallel` value join stays blocked: the editor refuses a data edge out of a
  parallel node, matching the frozen reducer gap.
- Simulated components only; no real model provider is reachable.

## CLI workflow shown in the editor panel

```sh
af-compose validate        workflow.workflow.json
af-compose inspect         workflow.workflow.json
af-compose run             workflow.workflow.json --input name=value
af-compose runs            workflow.workflow.json --input name=value --id run-0001 --export run-record.json
af-compose replay-demo     workflow.workflow.json   # fresh run, then handler-free replay
af-compose bundle          workflow.workflow.json --export replay-bundle.json
af-compose replay-existing replay-bundle.json       # verify a bundle, zero handlers
af-compose record          run-record.json
```

The long-lived alternative is the stdio session runtime:

```sh
cargo build --locked --offline -j 1 -p af-composition --bin af-session
printf '%s\n' '{"request_id":"r1","op":"ping","params":{}}' | target/debug/af-session
```

## Headless verification

`headless-check.mjs` runs the editor's real functions in a stubbed DOM (Node
built-ins only, no npm dependencies), exports a workflow created through the
editor API, runs the actual `af-compose` binary against it, and imports the
resulting run record:

```sh
cargo build --locked --offline -j 1 -p af-composition --bin af-compose
node crates/af-composition/editor/headless-check.mjs
```

A successful run prints `EDITOR_HEADLESS_OK`.
