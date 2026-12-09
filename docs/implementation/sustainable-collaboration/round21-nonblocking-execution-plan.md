# Round21 — Minimal independent execution host admission plan

Status: **REAL_NONBLOCKING_EXECUTION = BLOCKED** (unchanged in Round21).
Scope: admission plan + prepared acceptance fixture only. No worker thread,
no thread pool, no process, no network facility was created or run: there is
no explicit authorization for a non-RunDriver execution thread in this round.

## 1. Current state (audited, Round21)

- `AdapterHandler::execute_due` executes the actual adapter call
  synchronously on the caller's thread — the RunDriver advance path (or the
  runtime owner's bounded drive call). This is the single execution site for
  deferred adapter effects, including provider transports.
- `DeferredEffectQueue` (the managed effect host) owns job bookkeeping,
  phased readiness/deadlines and the controlled completion inbox. It performs
  **scheduling**, not off-thread execution.
- Poll separation, cooperative ownership, completion authority (only the
  handler that dispatched may complete its own attempt), phased deadlines and
  the budget transaction are all already host-side and stay unchanged.
- The deferred dispatch path never blocks the reducer: a submitted attempt
  parks until its poll/execute step. What it does **not** do is move the
  actual transport call off the driving thread. Round21 adds no `ready_after`
  or delay-counter emulation for this (explicitly out of scope).

## 2. What is already contract-supported

- **Request ownership and immutability**: the host's execution step uses the
  admitted `InvocationRequest` captured at dispatch (`queued_requests`), so a
  worker can receive an immutable snapshot; completion identity
  (`CompletionIdentity`, attempt key, request digest) is already pinned.
- **Controlled completion channel**: results re-enter only through
  `take_result` → poll → `finish_started_attempt`; owner-source gating
  (`accepts_owner_source`) already classifies who may deliver.
- **Cancellation**: `CancelDisposition` semantics (including
  `UnknownStarted`) and `cancel_pending` are defined at the handler and
  queue level; a provider transport additionally reports
  `ProviderCancelDisposition` per call id.
- **Timeout/Unknown**: the phased deadline sweep (`expired_dispatch_sweep`)
  and `timeout_pending_attempt_*` already produce the Unknown recovery path
  without assuming the provider stopped.

## 3. Minimal admission plan (requires explicit authorization first)

A compliant independent host is the smallest addition that preserves the
above contracts:

1. **Allowed worker**: exactly one dedicated in-process worker per run
   (std::thread, no async runtime, no new dependencies), created only when a
   run enables deferred effects under an explicit authorization flag. No
   thread-per-call.
2. **Bounded capacity**: the existing `DeferredEffectQueue` capacity stays
   the single admission gate; the worker takes at most one job at a time
   (`execute_due`-equivalent lease), so in-flight ≤ 1 per worker and queue
   capacity bounds the rest.
3. **Ownership**: the worker receives the immutable admitted request plus the
   handler-leased execution grant; the handler keeps completion authority —
   the worker returns `InvocationReply` values into the existing inbox only.
4. **Cancellation**: the existing `cancel_pending` gains a cooperative flag
   the worker checks before/after the transport call; unprovable cancellation
   stays `UnknownStarted` and enters the existing Unknown recovery.
5. **Reclamation/shutdown**: queue `close()` drains bookkeeping; the worker
   exits on run terminal state or close; the handler retains evidence.
6. **Timeouts/Unknown**: unchanged — the phased deadline sweep classifies
   locally; the worker never widens or refreshes budgets on timeout.
7. **Offline validation conditions**: no network; fixtures only (scripted
   transports); deterministic clock for deadline tests.

## 4. Prepared acceptance fixture (defined, NOT run)

The future acceptance scenario, ready to enable once authorized:

- Transport A: a `ScriptedProtocolTransport` whose first turn blocks until a
  cross-thread latch is released (a test-only wrapper — no sleeps for
  synchronization, latch + finite timeout).
- While A is in-flight, the run owner advances instance B (independent run)
  through reducer turns, and a session query (effect host view / delivery
  log) answers without waiting on A.
- Acceptance: B's turns commit, the query returns bounded, A completes via
  the controlled channel, budget accounts exactly one A call, and in-process
  replay shows zero additional provider calls.
- Until that scenario is actually executed under authorization, any claim of
  real non-blocking execution is prohibited; status stays BLOCKED.

## 5. Tool origin proof audit (Round21, section 十 P1)

- The direct-edge proof (`RunDriver::tool_origin_proof`) requires: tool role,
  unprojected `in` port, exactly one agent producer for the slot, the
  `action=tool&` envelope shape, an owner walk (or the strict fallback), and
  a journal `TaskAttemptOutcome` binding the exact model attempt with the
  exact output.
- The unique historical-candidate fallback admits a candidate only when
  exactly one successful occurrence of the statically proven producer node
  holds the same slot with byte-identical value — a unique string match
  alone is never sufficient; same-text loop iterations, repeated module
  instances and multi-occurrence ambiguity stay refusals.
- Merge or multi-source values remain refused (projection check +
  `producers.len() != 1`).
- Round21 made no change to these rules; no widening of historical-value
  guessing, no new formal value lineage.
