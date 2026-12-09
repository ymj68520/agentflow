# Round22 — Independent execution admission package

Status: **REAL_NONBLOCKING_EXECUTION = BLOCKED** (unchanged in Round22; this
package is an application, not an authorization and not an implementation).
Baseline: `af141ea` · generation `workspace0019` · tree `PENDING_FULL_REGRESSION`.
Deepens `round21-nonblocking-execution-plan.md`; no worker thread, pool or
process was created or started, and no `ready_after` / delay-counter emulation
was added. The explicit sentence of record: **this development instruction is
not an execution authorization; nothing in Round22 created or started a
worker.**

## 1. Requested authorization (exactly one item)

Authorization to create and start **one in-process worker facility** with a
global capacity ceiling, for the sole purpose of moving already-admitted
deferred adapter executions (including provider transports) off the driving
thread. Everything else in this package is design; until the authorization
is granted, the acceptance fixture stays disabled and
`REAL_NONBLOCKING_EXECUTION` stays BLOCKED.

## 2. Facility design (global-capacity execution facility)

Preference recorded: **one global bounded execution facility, not unbounded
per-run worker creation.** Per-run worker counts are derived leases against
one global ceiling, never independently spawned threads.

- **Allowed worker type**: `std::thread` join handles owned by the facility;
  no async runtime, no new dependencies, no process, no shell, no dynamic
  library loading.
- **Global worker ceiling**: `max_global_workers` (application proposes 4,
  bounded by host CPU fraction; hard maximum 8). Configurable only through a
  host-declared constant at facility construction; no runtime resizing.
- **Per-run worker ceiling**: at most one executing lease per run at any
  instant; a run's second queued job waits in the existing
  `DeferredEffectQueue` (queue capacity remains the only pending admission
  gate — global pending ≤ global queue capacity, per-run pending unchanged).
- **Immutable work request**: the worker receives the admitted
  `InvocationRequest` snapshot already captured in `queued_requests` at
  dispatch. The execution step can never resolve different inputs; the
  request is cloned once at lease time and never mutated.
- **Execution grant**: a facility-issued lease token bound to
  (attempt key, run id, request digest). Exactly one live lease per attempt
  key; the handler verifies the grant on completion — an unleased completion
  is refused, never applied.
- **Bounded completion channel**: results re-enter only through the existing
  `DeferredEffectQueue` completion inbox (`take_result` → poll →
  `finish_started_attempt`); the channel is bounded by the queue capacity and
  the worker blocks on a bounded submit (never an unbounded queue push).
- **Actual Started evidence**: `execution_started_at` is stamped by the
  worker immediately before the transport call with the shared monotonic
  clock; the dispatch deadline anchors at that instant (existing contract,
  unchanged semantics).
- **Cancellation**: the existing `cancel_pending` gains a cooperative cancel
  flag the worker checks before and after the transport call; the transport's
  own `ProviderCancelDisposition` classifies before-start/unknown. Unprovable
  cancellation stays `UnknownStarted` and enters the existing Unknown
  recovery — the worker never fabricates a cancelled outcome.
- **Timeout/Unknown**: unchanged phased deadline sweep; the worker never
  widens or refreshes budgets; a timed-out attempt's late completion is
  refused by the existing late-completion path.
- **Active worker ownership**: each lease records the owning run; a run's
  terminal sweep releases its leases. A worker whose run reached terminal
  completes its current call and exits without taking new leases.
- **Non-exit containment**: if a worker cannot exit within a declared join
  window at facility shutdown, the facility detaches the handle, keeps the
  worker's evidence rows, marks the run's pending attempts Unknown and
  refuses further leases — isolation without killing the process.
- **Safe shutdown and failure disposition**: `close()` drains bookkeeping
  first, then stops lease issuance, then joins with the declared window;
  worker panics are caught at the lease boundary, recorded as a classified
  adapter failure on the attempt, and never poison the queue lock.
- **Hard prohibitions (facility lifetime)**: no network, no external
  process, no arbitrary shell, no file system writes outside the project's
  own evidence paths, no new dependency, no `unsafe`.

## 3. Acceptance fixture design (runnable, default-disabled)

Fixture: `round23_nonblocking_acceptance` (dedicated test target), gated
behind an env flag (`AF_NONBLOCKING_ACCEPTANCE=1`) that is absent by default,
so ordinary targeted runs never construct a worker.

- Transport A: a test-only wrapper over `ScriptedProtocolTransport` whose
  first turn blocks on a cross-thread latch (no sleeps; finite timeout).
- Scenario A→B: A's provider call enters the real blocking call; the run
  owner advances instance B (independent run) through reducer turns; the
  effect-host view and delivery log answer while A is in flight.
- Release A: the latch opens; A completes through the controlled channel.
- Assertions: B's turns committed; bounded query latency; A's completion
  legal (owner-source gated); budget settles exactly one A call; in-process
  replay (`replay_recorded`) matches the live projection with zero extra
  provider calls.

Directed commands (run only under explicit authorization):

```
AF_NONBLOCKING_ACCEPTANCE=1 cargo test --locked --offline -j 1 \
  -p af-composition --test round23_nonblocking_acceptance
```

## 4. What stays forbidden regardless of authorization

Network, external processes, arbitrary shell, MCP, real providers, unbounded
worker creation, per-call thread spawning, budget refresh on timeout,
fabricated cancellation outcomes, and any widening of `P49-B` (still
NOT_AUTHORIZED). Authorization of this facility does not authorize real
provider access (separate package) and does not change
`RELEASE_READINESS=RELEASE_BLOCKED`.
