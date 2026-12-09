# Phase Spec P43 — Global Store Authority Enforcement Report

AF-PHASE-P43-EXECUTION@1, sections A..T. Status: INTERNAL DEVELOPMENT,
RELEASE_BLOCKED.

## A. Environment / P42 baseline

The P42 baseline was re-measured before any P43 source change: runtime
1173/0, workspace tests green, gate sweep 1 aggregate + 33 specialized,
228/228 release probes, `Cargo.lock` md5
`bb48df4897a17487f655c792ce2520efc5b87750f0547466bb1197520efc5f0f0`,
MSRV 1.89. The P42 manifest's 41-character HEAD transcription is an
inserted-`50` typo against the real 40-character SHA; no history changed.

## B. Authorization

The sealed `VerifiedLocalStoreAuthority` is the sole write authority. It
carries the canonical root, store/request/genesis/owner identities, the
genesis proof generation/path/digest, current head and stable lock
identity. Its constructor is `pub(crate)`; the only mint is
`resolve_local_store_authority` over a verified lineage.

## C. Protected commit entry

`LocalDurableTransactionStore::commit_with_local_store_authority` validates
the authority (root, proof digest, lock continuity, disk head) before
delegating to the unchanged P36 locked algorithm. A failed validation
returns before any file mutation.

## D. Legacy first-commit closure

The V1 guard-only entry returns GAV-001 and the V0 guarded entry GAV-002,
both with zero side effects. WA-01/WA-02 and the migrated P42 GAP tests
prove closure; historical heads exist only through TEST_ONLY fixture
constructors.

## E. Engine-level genesis retention

`LocalHistoryMaintenance::plan` excludes generation 1 unconditionally and
`execute` rejects any plan naming it (GAV-026). The P42 wrapper functions
remain as defense-in-depth. GA-01..GA-12 cover normal, stale, corrupted and
repeated-cycle behavior.

## F. Frozen compatibility contract

Journal events (22), digest domains (14), runtime commands (11), DLV/DTI/
HRV/KLV/RQV/EBV/GNV/GHV families and every historical corpus/projection
stay byte-stable. GAV-001..056 are purely additive; the dependency set and
`Cargo.lock` are unchanged.

## G. Gate 35

`global-store-authority-closure` runs model validation, a 17-verdict
embedded oracle (8 RUNTIME, 2 RUNTIME_PROCESS, 6 STRUCTURAL, 1 EVIDENCE)
and byte comparison of eight compact JSON projections; all phases pass and
release readiness reports RELEASE_BLOCKED.

## H. Cross-process end to end

The independent `p36-tx-child` creates a deterministic genesis then commits
through the sealed authority. First business facts land at generation 2;
idempotent replay and post-GC reopen preserve the genesis root (gate 35
R-09/R-10, `p36_process_stale_state`).

## I. Legacy compatibility

LC-01..LC-12 establish read-only legacy classification, TEST_ONLY fixture
sealing, no implicit migration and no write qualification for historical
V0/V1 heads.

## J. Matrix and diagnostics

`p43_matrix.rs` builds 56 fault rows 1:1 from `GAV::ALL` and 32 explicit
threat rows with real test/oracle references and evidence levels; unit
tests assert uniqueness and dimensions.

## K. Independent oracle

`tools/global-store-authority-oracle.py` emits 240 cases (168 RUNTIME,
64 RUNTIME_PROCESS, 4 EVIDENCE, 4 STRUCTURAL) evaluated against independent
source/artifact predicates; the tamper self-check flips 76 cases to FAIL.

## L. Release probes

Probes 229..240 prove the sealed authority, crate-private locked algorithms
and fixture constructors are unreachable by an external release dependent.
The independent verifier reports 240/240 verified with zero environment
failures.

## M. Frozen surfaces

All P18..P42 oracle corpora, the conformance suite and the historical
projections remain byte-identical; the gate sweep re-validates them.

## N. Resource boundaries

The 64 MiB sandbox, 128-file and 1000-transaction limits are re-asserted in
gate 35's model validation; generation 1 retention does not consume
additional budget.

## O. Recovery and replay

Recovery without genesis fails closed; ACK UNKNOWN stays an explicit
history unknown; replay remains index-idempotent with no duplicate facts.

## P. ACK and receipts

Local commit ACK vocabulary is unchanged. The genesis receipt stays
distinct from business transaction receipts; no production ACK type is
introduced.

## Q. Qualification

WA 16, LC 12 and GA 12 new runtime tests join the migrated P33..P42 suites;
the full workspace test run and 34-gate sweep pass.

## R. Regression

The retired guard-only entries and engine-level root rule required
re-basing every historical embedded oracle and integration suite onto
genesis-backed stores; business generation numbering offsets by one from
the permanent genesis root.

## S. Residual risks

Hostile same-UID isolation, production durable authority and real
power-loss/host-crash durability remain outside the cooperative-process
threat model and are recorded as GAV-054..056 non-claims.

## T. Stop condition

The target verdict `P43_GLOBAL_LOCAL_STORE_AUTHORITY_ENFORCEMENT_VERIFIED`
is supported for local cooperative processes: every release-reachable
protected write requires a sealed authority and every reachable
reclamation entry preserves the genesis root, with release still blocked.
