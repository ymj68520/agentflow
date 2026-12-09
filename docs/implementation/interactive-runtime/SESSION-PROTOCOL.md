# Session runtime protocol (experimental)

The `af-session` stdio binary and the `af-bridge` HTTP bridge serve the same
`SessionManager` request/response protocol. It is an experimental local wire
shape, not a frozen ABI.

## Envelope

Request (one JSON object per stdin line, or one HTTP POST body to
`/api/session`):

```json
{"request_id": "r1", "op": "session.create", "params": {"session_id": "s1"}}
```

Success:

```json
{"request_id": "r1", "ok": true, "data": {"session_id": "s1", "status": "open"}}
```

Failure:

```json
{"request_id": "r1", "ok": false, "error": {"code": "duplicate_session", "message": "..."}}
```

Errors use stable machine codes (`unknown_session`, `session_closed`,
`duplicate_run`, `run_not_running`, `run_not_started`, `run_not_terminal`,
`journal_cursor_rejected`, `budget_rejected`, `unknown_op`,
`request_rejected`, `manager_closed`, `repository_capacity_reached`,
`session_capacity_reached`).

`request_id` is a correlation token echoed on the response envelope. It is
**not** an idempotency key: the manager keeps no request-response cache and
never dedupes by `request_id`. Repeating a request with the same
`request_id` but different content re-executes it, and duplicate business
identity is rejected through `duplicate_session` / `duplicate_run`, which
are scoped to one session and bound to the run/session id, not to the
request token.

## Operations

| Op | Purpose |
|---|---|
| `ping` | protocol handshake |
| `session.create` / `session.list` / `session.get` / `session.close` | session lifecycle (max 32 sessions) |
| `workflow.validate` | graph pre-check and diagnostics without storing a run |
| `workflow.compile` | sealed admission identities for a document |
| `component.describe` / `component.list` | component descriptors (identity, pin, ports, resources) |
| `module.list` / `module.expand` | embedded reusable-module inventory and expansion provenance |
| `module.seal` | authoritative content digest for an encapsulated module |
| `registry.snapshot` | component assembly snapshot with registry and implementation digests |
| `harness.templates` / `harness.instantiate` | harness template catalog and builder-generated workflow documents |
| `run.prepare` | validate + seal a run in a session (max 128 runs) |
| `run.start_driver` | bootstrap the store; enter `running`, no business handler call |
| `run.start` | prepare-independent start driving to terminal |
| `run.advance` | bounded reducer turns (`max_turns`, default 1); finalizes at terminal |
| `run.cancel` | cooperative cancel through the existing reducer sweep |
| `run.list` / `run.status` / `run.terminal` | lifecycle queries |
| `run.outputs` / `run.errors` / `run.instances` / `run.attempts` | state views |
| `run.journal` | cursor-paged canonical journal (`after_seq`, capped `max_items`) |
| `run.cancellation` / `run.budget` / `run.report` | cancel, budget observation/refusals, terminal report |
| `run.replay_existing` | handler-free replay of an existing terminal run |
| `run.export_bundle` | full read-only replay bundle |
| `run.record` | summary run record (not a replay input) |
| `memory.put` / `memory.get` / `memory.window` / `memory.clear` | experimental session-scoped memory |
| `agent.task.wait_reason` / `agent.session.wait_state` | factual wait vocabulary derived from repository facts (`advancing`, `turn_budget_exhausted`, `terminal`, session roll-up); each response carries the support matrix — `WAITING_FOR_INPUT=BLOCKED_USE_FOLLOWUP_RUN`, `PAUSED=UNSUPPORTED_USE_COOPERATIVE_CANCEL`, `WAITING_FOR_RESULT=scheduler_scheduled_state_waiting` |
| `agent.task.observation` | unified fact-derived lifecycle row for one owned task: closed seven-token vocabulary (`prepared`, `running`, `waiting_turn_budget`, `budget_blocked`, `succeeded`, `failed`, `cancelled`) joined with cancel flags, call/occurrence/attempt counters, the decisive refusal and the support matrix; read-only projection, no new state machine; a run not owned by the agent session fails `agent_task_unknown` |
| `shutdown` | close every session and release all stores |

## Boundaries

- Single-threaded, request/response driven; no background work between calls.
- Workflow documents travel inline; neither surface accepts file paths,
  shell commands or network destinations.
- Sessions are isolated: run ids, journals, budgets and memory entries do not
  cross session boundaries.
- The bridge binds `127.0.0.1` only and requires a bearer token; the stdio
  binary has no network surface.
- Simulated components only; no model provider. `RELEASE_BLOCKED`.
