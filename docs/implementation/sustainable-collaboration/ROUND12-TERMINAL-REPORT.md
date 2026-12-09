# Round 12 terminal report

Experimental local studio over the existing compiler, admission, agent runtime
and orchestration instance. Not a production platform. No new opcode, journal
event, hash domain, external dependency, or `unsafe`. No commit, push, fwq,
VM, real provider, or external network.

HEAD remains `af141eaa3b3c45cb7aad2b683792efc5c79cc327`.
Formal generation remains `workspace0019`.
`FULL_WORKSPACE_REGRESSION=NOT_RUN_BY_POLICY`.
`RELEASE_READINESS=RELEASE_BLOCKED`.
`P49-B=NOT_AUTHORIZED`.

## Verdicts

| Gate | Status |
|---|---|
| LOCAL_STUDIO_INTEGRATION | TESTED |
| BROWSER_SAME_ORIGIN | TESTED |
| CONFIGURABLE_ADAPTER_ASSEMBLY | TESTED |
| USER_HARNESS_AUTHORING | TESTED |
| STRUCTURED_AGENT_DATAFLOW | TESTED |
| PROJECT_RUN_CONFIGURATION | TESTED |
| EXECUTION_OWNERSHIP | TESTED |
| END_TO_END_USER_WORKFLOW | TESTED |
| TARGETED_ACCEPTANCE | TESTED |
| FULL_WORKSPACE_REGRESSION | NOT_RUN_BY_POLICY |

## What a user can do

Start the workbench with one command. The token is the value passed to
`--token`. It is not echoed, not placed in the URL, and not embedded in
static files.

```sh
TOKEN="$(head -c 24 /dev/urandom | base64)"
cargo build --locked --offline -j 1 -p af-composition --bin af-bridge
target/debug/af-bridge --studio --port 8731 --token "$TOKEN" --projects "$HOME/agentflow-studio"
```

Open the printed `studio_url` in a normal browser. The page and
`/api/session` share that origin. Type the token into the Studio panel.

The bridge binds `127.0.0.1` only, keeps bearer and Origin checks on API
routes, caps bodies at 1 MiB, times out sockets at 30s, and serves only an
allowlisted set of editor files. A port conflict prints
`bridge_bind_failed: port_conflict`. Static GET does not require the token,
because a navigation cannot send a bearer header without putting the secret
in the URL. API routes still require it. Cross-origin API calls are rejected
with 403 and no `Access-Control-Allow-Origin` header. A browser therefore
observes `TypeError: Failed to fetch`; a raw request with a foreign Origin
observes 403.

## Product path

- Adapter profiles are a configuration identity (`profile_digest`) separate
  from the implementation pin. Two profiles of `react-model` select different
  tools (`search` vs `echo`) and therefore different observations. Unknown
  implementations, illegal config keys, and post-seal replacement are
  rejected. Editing the store does not rewrite an already sealed instance.
- A user harness document names parts and edges
  (input → model → decision → tool → context → final) and a compile-time
  step cap. A template name alone is refused. Lowering reuses the existing
  bounded builder and `COMPILE_TIME_BOUNDED_UNROLLING`. No opcode was added
  and the loop is not hidden in a handler. Native dynamic `while` remains
  unsupported.
- Structured assembly binds `{task}` and `{observation}` as native string
  fields. A JSON object string is rejected as a record
  (`json_string_is_not_record`). In the user harness, the model output
  selects the tool, the tool observation is bound into the next model input,
  and a final decision emits no later tool call.
- Projects under the operator-selected `--projects` directory store harness,
  agent, profile, and run-configuration assets. Save, copy, export, import,
  and reopen were exercised. The client names a token, not a path. Saving a
  project does not persist the runtime store and does not claim checkpoint
  recovery.
- Handoff capacity is reserved before the facade starts child runs. A retain
  failure returns the instance instead of dropping it. An injected facade
  failure keeps the original stall error, the active children, and open
  reservations. The supervisor does not re-queue a turn-budget `Waiting`
  instance on the next scheduling round; cancellation still drains it.
- Same-run new input remains `BLOCKED_USE_FOLLOWUP_RUN`. Cross-process
  semantic replay remains `BLOCKED`.

## Targeted commands

First-run results. Not re-executed for log capture.

| Command | Exit | Result |
|---|---|---|
| `cargo test --locked --offline -j 1 -p af-composition --test studio_round12 -- --test-threads=1` | 0 | 8 passed (profiles, harness, project, handoff, structured) |
| `cargo test --locked --offline -j 1 -p af-composition --test studio_round12 project_round_trip_keeps_asset_references -- --test-threads=1` | 0 | copy, export, import, reopen |
| `cargo test --locked --offline -j 1 -p af-composition --test studio_round12 same_harness_two_agents_keep_distinct_profile_results -- --test-threads=1` | 0 | one harness, two agents, distinct tools and seal digests |
| `cargo test --locked --offline -j 1 -p af-composition --test orchestration_cleanup handoff_store -- --test-threads=1` | 0 | 2 passed |
| `cargo test --locked --offline -j 1 -p af-composition --test orchestration_cleanup facade_stall -- --test-threads=1` | 0 | path B still drains |
| `cargo test --locked --offline -j 1 -p af-composition --test collaboration_scheduler parked_instance_does_not_busy_poll -- --test-threads=1` | 0 | parked sibling still does not block or spawn runs |
| `cargo test --locked --offline -j 1 -p af-composition --test bridge_http token_origin_path_and_size_guards_all_enforce -- --test-threads=1` | 0 | token, origin, size guards still hold |
| `cargo clippy --locked --offline -j 1 -p af-composition --lib --bins --test studio_round12 -- -D warnings` | 0 | clean for the affected surface |
| `node crates/af-composition/editor/headless-studio-same-origin.mjs` | 0 | `STUDIO_SAME_ORIGIN_OK` |

Browser log: `docs/implementation/sustainable-collaboration/round12-logs/01-studio-same-origin.log`.

The Chrome scenario opens `studio_url` directly. It does not enable the Fetch
domain, does not rewrite Origin, and does not pass `--disable-web-security`.
Checks: page load, same origin, no token in the URL, authorized health 200,
unauthorized 401, foreign Origin 403 (browser sees a failed fetch because
CORS is not relaxed), prepare, start, single step, continue, observe
(`phase=succeeded`), and shutdown exit 0.

Round 11's 196 Rust tests and 5 browser scripts were not re-run.

## Still blocked

- Native dynamic loops are not in the frozen opcode set.
- Cross-process semantic replay is `BLOCKED`.
- A new user input on the same run is `BLOCKED_USE_FOLLOWUP_RUN`.
- This studio is an experimental loopback tool with deterministic local
  adapters. It is not a production authority, provider, or recovery service.
