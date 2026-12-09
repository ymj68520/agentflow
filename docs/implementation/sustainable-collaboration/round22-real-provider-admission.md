# Round22 — Real provider access admission package

Status: **REAL_PROVIDER_ACCESS = NOT_AUTHORIZED** (unchanged; this package is
an application, not an authorization). Baseline: `af141ea` · generation
`workspace0019` · tree `PENDING_FULL_REGRESSION`. Independent of P49-B, which
remains NOT_AUTHORIZED. In Round22 no credential was read, no external
network request was issued, and no real provider or MCP endpoint was
contacted.

## 1. Requested scope (smallest experiment)

Exactly one获准 provider, one model, one offline-shaped request path, run
manually from the engineering host under the limits below. This is a
connectivity-and-contract experiment only — no product surface, no Studio
browser path, no scheduled or batched usage.

| Item | Proposed value |
|---|---|
| Provider | the single operator-selected provider (one; named in the host grant) |
| Target address | one fixed HTTPS endpoint, hard-pinned in the host grant, never taken from harness text or project documents |
| Protocol | one wire protocol (OpenAI-style or Anthropic-style) implemented behind the existing `ProviderTransport` boundary |
| Model scope | exactly one model id + version, pinned |
| Request ceiling | ≤ 64 KiB encoded request, ≤ 16 KiB response, ≤ 4 requests total for the experiment |
| Cost ceiling | ≤ 1 USD equivalent across the whole experiment; zero-cost free-tier endpoint preferred |
| Timeout | 30 s per request; no retry beyond one manual operator-initiated retry |
| Credentials | resolved only by the获准 host at the transport boundary; never enter the project, Journal, ordinary logs, evidence rows or the browser (the existing `CredentialReference` boundary is reused unchanged) |

## 2. Implementation entry (reuses the existing boundary unchanged)

- The experiment transport implements the existing
  `crate::provider::ProviderTransport` trait (`execute`, `identity`,
  `capabilities` with `external_network: true` declared honestly) and
  registers through the existing `ProviderExecutionRegistry`. No core
  handler, compiler or reducer change; the Round22
  protocol-consistency rule (`protocol_name` agreement at bind time) and the
  response validation path apply unchanged.
- The wire protocol adapter implements the existing
  `ModelProtocolAdapter` trait; its `implementation_digest` pins the real
  protocol implementation, and the adapter identity digest therefore changes
  when the implementation changes.
- Existing response-safety validation (identity agreement, recomputed sizes,
  declared tool names, call-id uniqueness, single-action contract) runs
  unmodified on real responses; a non-conforming real response is refused
  exactly like a fixture one.

## 3. Credential and data boundaries

- Credential material resolves only inside the transport's execute call on
  the获准 host (environment or host keyring at the operator's choice); the
  handle digest path of `CredentialReference` is reused so evidence keeps
  showing presence + digest only. No key enters: project files, Journal
  events, AdapterCall rows, ProviderExchange evidence, ordinary logs,
  browser values, or this repository.
- Network target: fixed by the host grant; the runtime refuses any request
  whose endpoint differs from the pinned one. Harness text, project
  documents and model responses can never set or change the endpoint.
- External data flow: request content is limited to the declared harness
  task text and tool declarations of the experiment graph; no Journal
  content, no other projects' data, no credential-adjacent material is
  serialized into a request.
- Side effects: the experiment model is read-only (no tool execution bound,
  or only the deterministic echo fixture); no external side-effecting tool is
  exposed to the real model in this experiment.
- Response validation and user confirmation: every real response is captured
  (sanitized) as worker evidence and shown to the operator before any follow
  -up request; the experiment aborts on the first policy-relevant refusal.
- Log sanitization: endpoint host name and model id may appear; keys,
  full request bodies containing user text beyond the experiment task, and
  raw headers are excluded from any persisted log.
- Termination: the operator kills the experiment with the host grant's stop
  instruction; the transport carries no persistent connection state beyond
  one request; a missed timeout classifies as `Timeout` (local observation
  only, no claim the provider stopped).

## 4. Required artifacts before execution

1. The host grant naming the provider, endpoint, model, ceilings and stop
   instruction (operator-authored; this repository never stores it).
2. A dedicated experiment transport in a scratch workspace (not in the
   product tree) implementing the trait above.
3. The directed acceptance command set (single-run, capped) recorded in the
   round verdict before any request is issued.

## 5. What this package does not request

- No P49-B widening (still NOT_AUTHORIZED).
- No Studio/browser real-provider surface (the workbench keeps offline
  fixtures only; no API key input exists).
- No non-blocking execution authorization (separate package; workers stay
  uncreated).
- No change to `REAL_NONBLOCKING_EXECUTION = BLOCKED`,
  `RELEASE_READINESS = RELEASE_BLOCKED`, cross-process semantic replay
  BLOCKED, or any frozen asset.

**准入申请完成不代表授权通过。** Until a separate explicit host grant exists,
no credential is read, no endpoint is contacted, and this package remains an
application only.
