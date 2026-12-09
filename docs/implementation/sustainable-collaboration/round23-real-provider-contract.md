# Round23 — Real provider experiment contract (next-stage implementable)

Status: **REAL_PROVIDER_ADMISSION = NOT_AUTHORIZED** (unchanged in Round23;
this document refines the Round22 application into an implementable contract.
No credential was read, no endpoint was contacted, and no network request was
issued in Round23.) Baseline: `af141ea` · generation `workspace0019` · tree
`PENDING_FULL_REGRESSION`. Independent of P49-B, still NOT_AUTHORIZED.

Everything in
`round22-real-provider-admission.md` (scope table, trait-boundary reuse,
credential/data boundaries, required artifacts, non-requests) carries forward
unchanged. This document adds the five clauses Round23 was asked to make
explicit, so the next stage can implement directly without re-design.

## 1. Conservative cost reservation before execution (pre-flight)

- Before the first request the operator reserves the **full experiment cost
  ceiling** (≤ 1 USD equivalent, or the stricter value the grant names) from
  the personal/operator budget — not from any product budget ledger. The
  reservation is recorded in the grant's own bookkeeping; the repository
  stores only the statement "reserved: yes, ceiling: <value>".
- No request is issued while the reservation is unrecorded. The sum of
  **reserved-not-yet-settled + settled** cost never exceeds the ceiling; a
  request that would push past it is refused locally before any wire byte.

## 2. Actual usage settlement (post-response)

- Every completed response carries the provider's own `usage` block (prompt
  tokens, completion tokens, model's own cost figure when offered). The
  experiment records the **provider-reported usage verbatim** (sanitized of
  credential material) as the settlement fact; local token estimates are
  never substituted for it.
- Settlement is per request: `reserved → executed → settled(usage)` — one
  request settles exactly once. A response without a usage block is recorded
  as `settlement=unreported` and its ceiling share is estimated
  **conservatively upward** (the maximum per-request share), never downward.

## 3. Timeout Unknown and cost uncertainty

- A request that passes its 30 s deadline classifies locally as `Timeout`.
  The local classifier claims nothing about the provider side: the request
  may or may not have been received and billed.
- Cost uncertainty handling: a timed-out request keeps its **full reserved
  share** counted against the ceiling until the operator reconciles the
  provider console (manual step, out of repository scope). It is never
  settled at zero on the strength of the local timeout alone.
- Execution-state uncertainty: a timed-out attempt enters the existing
  Unknown recovery vocabulary (`UnknownStarted`/`RecoveryBlocked`); it is
  never auto-retried (the only retry is the single operator-initiated manual
  retry, already inside the ≤ 4 request cap) and never fabricates a
  cancelled or completed outcome.

## 4. Redirect prohibition (fixed target enforcement)

- The experiment HTTP client is configured to **never follow redirects**;
  any 3xx response is refused as `endpoint_violation` before the body is
  read.
- The pinned-endpoint check runs on the **final** (and only) request target:
  scheme `https`, exact host and path the grant names. Proxy, DNS-rebinding
  or redirect-based target changes are all refused by the same check — the
  transport resolves the pinned host directly, and a mismatched resolved
  address aborts the request.
- Harness text, project documents and model responses can never set, widen
  or redirect the target (Round22 clause carried forward; this clause adds
  the redirect-specific refusal).

## 5. Model side-effect prohibition (carried, made testable)

- The experiment graph binds **no side-effecting tool**: either no tool at
  all, or only the deterministic echo fixture. The pre-flight check refuses
  assembly when any declared tool's `side_effect` is not `pure`, so a
  model-driven external side effect is structurally impossible in this
  experiment, not merely discouraged.

## 6. Implementation entry point (unchanged)

The contract implements as a `ProviderTransport` + `ModelProtocolAdapter`
pair registered through the existing `ProviderExecutionRegistry` in a scratch
workspace (Round22 §2). Clauses 1–5 live in the experiment's own pre-flight
and post-response checks — no core handler, compiler, reducer, journal or
frozen-asset change is required or requested.

**本合同仍不是授权。** Until a separate explicit host grant names the
provider, endpoint, model, ceilings and stop instruction, nothing in this
repository contacts a real provider, reads a credential, or issues a network
request.
