# Round23 — Independent execution authorization request

Status: **INDEPENDENT_EXECUTION_AUTHORIZATION = NOT_AUTHORIZED** — this
document is the precise request; it is not the grant. No worker thread, pool
or process was created or started in Round23, and no worker-enabled test was
run. Baseline: `af141ea` · generation `workspace0019` · tree
`PENDING_FULL_REGRESSION`.

## 1. The exact authorization requested (one item)

Grant to create and start **one in-process bounded worker facility** for the
sole purpose of moving already-admitted deferred adapter executions
(including provider transports) off the driving thread, within exactly the
following limits:

1. Worker type: `std::thread` join handles owned by one global facility; no
   async runtime, no process, no shell, no dynamic library, no new
   dependency, no `unsafe`.
2. Global ceiling: the grant names the number. Application proposes **4**
   (host CPU fraction honored); hard maximum 8; fixed at facility
   construction, never resized.
3. Per-run ceiling: at most **one** executing lease per run at any instant;
   second jobs of a run wait in the existing `DeferredEffectQueue`.
4. Scope: in-process, this project's own test/observation runs only. The
   grant does NOT widen to real providers, external networks, MCP, external
   worker processes, or P49-B (all stay NOT_AUTHORIZED).

## 2. Design baseline (already written, unchanged)

`round22-independent-execution-admission.md` §2 is the implementation
baseline: immutable admitted request snapshots, facility-issued lease
(grant token bound to attempt key / run id / request digest), bounded
completion re-entry through the existing `DeferredEffectQueue`, worker-stamped
`execution_started_at`, cooperative cancellation with Unknown containment,
lease ownership and reclamation, non-exit isolation, safe shutdown ordering,
hard prohibitions. Round23 did not change this design; Round23 completed the
lifecycle groundwork the facility will rely on:

- A single run-terminal cleanup entry (`AgentRuntime::release_terminal_run_
  resources`) now funnels adapter conversation release on every terminal
  path — advance, cancel, `close_session`, runtime `shutdown` — proven by
  the round23_lifecycle_closure target (6 tests, all green, first-run log
  retained).
- The provenance consumption ledger no longer resets across conversation
  chains, so worker-executed completions cannot alias stale facts
  (`two_identical_chains_bind_distinct_completions_and_reject_the_stale_
  alias` proves the exact counterexample class a worker host must not
  reopen).
- Read-only observation evidence (`ModelAdapter::live_resource_scopes`,
  `AdapterRegistry::live_resource_scopes`) exists for the future worker
  workbench without any business-semantics change.

## 3. What Round23 will do immediately upon a grant (and nothing else)

1. Implement the facility exactly per the §2 baseline, with the grant's
   ceiling.
2. Create the default-disabled `round23_nonblocking_acceptance` target
   (latch-based local test transport, `AF_NONBLOCKING_ACCEPTANCE=1` gate)
   and run scenarios A–J of the Round21/22 plan under the grant.
3. Wire the read-only worker-capacity view into the existing Studio effect
   host view; no fabricated-concurrency UI.
4. Rerun only directly affected targeted tests; verdicts updated separately
   for GLOBAL_WORKER_CAPACITY, REAL_NONBLOCKING_EXECUTION,
   EXECUTION_LEASE_OWNERSHIP, COMPLETION_CHANNEL_INTEGRITY, WORKER_SHUTDOWN,
   TIMEOUT_RESOURCE_INTEGRITY, CONVERSATION_CONCURRENCY (real-contention
   tests become possible only under this grant),
   VISUAL_CONCURRENT_EXECUTION.

## 4. What stays forbidden regardless of this grant

Real providers, external network, MCP, external processes, arbitrary shell,
unbounded worker creation, per-invocation thread spawning, fabricated
cancellation outcomes, budget refresh on timeout, C1/C2, cross-UID socket,
MAC, sudo, VM, git commit/push/merge, `RELEASE_READINESS` change, any frozen
asset change, and any reduction of targeted-test discipline.

**Record of honesty:** the Round23 development instruction itself states it
is not an authorization. The executing agent did not approve, implement,
create or start anything under §1. `REAL_NONBLOCKING_EXECUTION` remains
BLOCKED and no `round23_nonblocking_acceptance` target exists yet.
