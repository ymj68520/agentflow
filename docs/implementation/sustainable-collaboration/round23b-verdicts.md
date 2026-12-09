# Round23-B verdicts — bounded independent execution implementation

Baseline: `af141ea` · generation `workspace0019` · tree `PENDING_FULL_REGRESSION` ·
`RELEASE_BLOCKED` · Reducer `reference-reducer-closure@4` (no reducer change).

## Authorization (gate of record)

`AF-R23B-WORKER-GRANT-001` — **APPROVED**, decision message of the project
Owner, saved verbatim at
`engineering/policies/round23b-independent-execution-grant.md`
(SHA256 `719c182381eed6874b50b695f8d16ad373bfb77f3fc3ab7ff4843cd0b983afcf`,
recorded in `SHA256SUMS.round23b` and the execution JSON). Scope honored:
`std::thread` only, one global facility, ≤4 workers, ≤1 executing lease per
run, ≤32 unsettled jobs, 64 KiB per job request/result, 2 MiB total reserves,
offline deterministic transports only. No bypass of any other gate: P49-B,
real providers, cross-process replay, same-run new input all keep their
standing BLOCKED/NOT_AUTHORIZED status; no frozen asset moved.

## Separate verdicts

| Verdict | Status | Evidence |
|---|---|---|
| INDEPENDENT_EXECUTION_AUTHORIZATION | **AUTHORIZED** | Grant on disk and verified before any worker was created; the whole round executed inside its scope. |
| GLOBAL_WORKER_CAPACITY | **TESTED** | `worker.rs`: one facility (`install_global`, single-slot, replacement only after a fully observed shutdown), 4 join-handle workers, per-run live-lease ceiling, 32-unsettled ceiling, 64 KiB/2 MiB byte reserves. Behavioral proofs: second-install refusal (`worker_facility_exists`), duplicate-lease refusal on re-due jobs, run-lease/closed/`request_bytes` refusals recorded once as evidence (`scenario_f`), all observed in `FacilityView`. Note: the 33rd-job boundary of the numeric 32 ceiling is enforced by the same guard the refusal tests exercise; a 33-concurrent-run construction was not built. |
| REAL_NONBLOCKING_EXECUTION | **TESTED** | `round23_nonblocking_acceptance` scenario A–E (default-disabled target, `AF_NONBLOCKING_ACCEPTANCE=1`): run A enters the real blocking transport — lease `Executing` with the worker-stamped real `started_at_ms`, queue phase `ExecutionStarted` — run B reaches `succeeded` through the same coordinator while A is blocked, read-only queries (facility view, host view, live scopes, call log) respond during execution, and the latch release lets A finish through the legal completion channel. |
| EXECUTION_LEASE_OWNERSHIP | **TESTED** | Lease identity = run-scoped attempt key, bound to run/occurrence/attempt/request digest/adapter id/implementation digest/profile digest/policy digest/grant id; duplicate and conflicting identities refused before execution; budget reservation settles exactly once via `mark_budget_settled` (release on provable non-execution, conservative consumption on Unknown, never twice — late cancel after settlement answers `NotPending`); per-lease records with state/stamps/worker visible in `FacilityView`. |
| COMPLETION_CHANNEL_INTEGRITY | **TESTED** | The bounded completion channel is written only by facility workers holding a lease; rows are drained per run into the existing `DeferredEffectQueue` inbox (`transport_completed`) so every existing completion-fact admission rule is unchanged; polls still only read. Late results after cancel/timeout drain as counted orphans and never become completion facts (`scenario_g`: zero model rows for the cancelled attempt, `orphans_dropped == 1`). Replay drives zero worker jobs and zero extra provider calls (scenario I). |
| WORKER_SHUTDOWN | **TESTED** | `close()` revokes queued leases, wakes workers, joins every worker that exits inside the join window, and — for a worker stuck in a real transport call — detaches the handle and records a queryable `CleanupPending` (detached workers, executing lease ids, undrained completions) (`zz_shutdown_race`); detach is never presented as a stop (done flags stay observable; the detached worker's exit is observed after the latch release and its completion drains lawfully); replacement is refused while a cleanup record survives; a closed facility refuses new leases with recorded evidence. |
| TIMEOUT_RESOURCE_INTEGRITY | **TESTED** | Phase deadlines are unchanged in law and now observe the worker-stamped real boundaries (`execution_started`/`transport_completed` are stamped by the worker with the shared monotonic clock); `round20_phase_deadlines` (5 tests) green after the change. Cancel while provably executing stays Unknown (recovery hold per the frozen contract), the late result is dropped without touching the budget, and a worker panic is caught at the lease boundary into a classified untyped failure with conservative consumption (`scenario_g`). |
| CONVERSATION_RESOURCE_LIFECYCLE | **TESTED** | Round23's unified `release_terminal_run_resources` carried forward (6-test target green); `ProviderTransportModelAdapter` now meters in-flight checkouts: `live_conversations` counts executing conversations, the admission meter (`occupied_slots`) keeps an executing conversation occupying its slot, and the Round23 capacity-256 recycling test stays green. |
| CONVERSATION_CONCURRENCY | **TESTED** | In-flight transaction occupancy: a conversation checked out by an active transaction is refused to any contender BEFORE any business call (`scenario_h`: the refused contender produced zero extra wire exchanges and the winner's conversation is never treated as a new session); failure/cancel restores roll back only their own transaction (occupancy guard drops on every exit path, including unwinds); a terminal release while a transaction is in flight makes the commit refuse — the released conversation is never resurrected and a late caller cannot recreate the scope (`scenario_h` second half). The optimistic generation check is retained underneath the occupancy layer. |
| TOOL_RESULT_PROVENANCE | **TESTED** | Round23's consumed-proofs fix carried forward; the exact two-chain stale-alias counterexample stays green; worker execution does not move any provenance decision — completions reach `record_tool_observation` through the unchanged driver `finish_started_attempt` path, and the provenance-bearing round22 subset (11 tests) is green. No new formal value lineage. |
| VISUAL_CONCURRENT_EXECUTION | **PARTIAL** | Real same-origin Chrome scenario (`headless-studio-round23b-worker.mjs`, 25/25 checks, log `round23b-logs/round23b-worker-chrome.log`): the facility is enabled through the studio path, the Effect workbench renders a new read-only `Worker 设施` section (grant, 4-worker capacity, unsettled job/byte reserves, per-lease run/job ownership with real phase stamps, totals, CleanupPending), run B reaches a real `succeeded` terminal while run A is genuinely mid-flight in the same coordinator, A's lease carries its real worker stamps, and the typed cancel control is exercised honestly. Not achieved in-browser: a live snapshot of the transient `Executing` state — the offline transports execute in microseconds, and the scenario does not fabricate concurrency with Queued/latency counts; the true executing-overlap is proven in-process by acceptance scenarios A/B/D. |
| TARGETED_ACCEPTANCE | **TESTED** | New dedicated target `round23_nonblocking_acceptance` (default-disabled; whole-target runs authorized by §四): 5 tests, scenarios A–J. Affected exact-filtered reruns after each related source change, all green: `round23_lifecycle_closure` 6, `round22_provider_closure` 11, `round18_deferred_effect` 10, `round19_autonomous_effect` 8, `round20_phase_deadlines` 5, `round20_budget_integrity` 4, `round20_completion_authority` 2, `round20_effect_host` 4, `round21_provider_runtime` 3, `budget_enforcement` 3. `cargo fmt -p af-composition --check` clean; clippy: zero warnings attributable to Round23-B code (worker.rs, the new adapter/session surfaces, the acceptance target); one pre-existing compile break in `agent_collaboration_e2e` (missing `conversation` field from an earlier round) minimally repaired so `--all-targets` compiles. `FULL_WORKSPACE_REGRESSION = NOT_RUN_BY_POLICY`. |

## Honesty constraints honored

- One facility, four workers, one lease per run: never exceeded; nothing
  detached-without-record; no `unsafe`, no new dependency, no process, no
  shell, no network, no real provider, no MCP, no credential read.
- Frozen assets untouched: 13 Opcodes, 22 Journal Events, 11 Runtime
  Commands, 5 Internal Decisions, 14 Hash domains, formal ABI, AFIDL,
  historical Golden, workspace0019 pins. No reducer change; `Cargo.lock`
  unchanged (standard library only).
- The 32-job numeric boundary is enforced by tested guard code; the exact
  33-job construction was not built (documented, not hidden).
- `VISUAL_CONCURRENT_EXECUTION` is PARTIAL by honesty, not by omission: the
  browser never counts a Queued or latency-waiting job as execution.
- Standing gates unchanged: `REAL_PROVIDER_ADMISSION = NOT_AUTHORIZED`,
  `FULL_WORKSPACE_REGRESSION = NOT_RUN_BY_POLICY`,
  `RELEASE_READINESS = RELEASE_BLOCKED`, P49-B `NOT_AUTHORIZED`,
  cross-process semantic Replay BLOCKED, same-run new user input
  BLOCKED_USE_FOLLOWUP_RUN.
- No git commit/push/merge; no sudo/VM/C1/C2/cross-UID socket; no fwq access.
