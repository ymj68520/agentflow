# P45-HISTORICAL-PROJECTION-RECONCILIATION (EA-02)

Charter: AF-PHASE-P45-EXECUTION@1 §3.4
Scope: the single P44-modified gate-35 draft projection
`docs/implementation/drafts/runtime-global-store-authority/legacy-commit-closure.draft.json`.

## 1. Why a reconciliation is required

The P44 terminal manifest reported "31 historical oracle corpora
byte-identical" plus "one producer-owned gate-35 draft regenerated". The
charter requires the two generations to be preserved separately with hashes,
a field-level diff, the original freeze level, the producer-change reason,
and an explicit versioned replacement relationship — and forbids any
`all_historical_projections_byte_identical=true` claim unless a per-file
comparison supports it.

The whole `docs/implementation/drafts/` tree is git-untracked working-tree
state, so no VCS revision of the P43 bytes exists. The P43 generation was
recovered from the phase deliverable archive
`docs/implementation/p43-global-store-authority-deliverables.tar.gz`
(extracted into an isolated scratch directory, never over the live tree).

## 2. Preserved generations and hashes

| Generation | Preserved path | MD5 | SHA-256 |
|---|---|---|---|
| P43 (original) | `docs/implementation/evidence/p45-projection-history/runtime-global-store-authority/legacy-commit-closure.p43-generation.json` | `026487dc2a9761d8d5911f5235bdadfe` | `b7554f6880fb7ec7ab7f788cdb3d8abc85c423d25f064426e08dc38af0bc50e4` |
| P44 (current) | `docs/implementation/drafts/runtime-global-store-authority/legacy-commit-closure.draft.json` | `bd4e160f74757c51f2bcc3d7847a00ed` | `89b4feb5ea970889e39c76c4823933e936d7cba79e052c489b1c8f07c2b2a5e6` |

Both files are single-line JSON without a trailing newline, matching the
producer's byte-stable serialization.

## 3. Actual field-level diff

A `json.tool` normalized diff shows exactly one changed field,
`historical_fixture_constructors` (two array strings):

```diff
- "LocalFileTransactionStorePrototype::publish_historical_v0_fixture"
- "LocalDurableTransactionStore::publish_historical_v1_fixture"
+ "af_audit_runtime_testkit::publish_historical_v0_fixture"
+ "af_audit_runtime_testkit::publish_historical_v1_fixture"
```

Unchanged: `schema` (`p43-legacy-commit-closure-v1`), all four
`status_markers`, `fixtures_sealed_to_test_boundary`, `implicit_migration`,
and the complete `v0_first_commit` / `v1_first_commit` objects (GAV-002 /
GAV-001 entries, side-effect accounting).

A recursive comparison of the entire gate-35 draft directory against the P43
tarball generation confirms this is the **only** file that differs; every
other gate-35 artifact is byte-identical.

## 4. Freeze level of the original artifact

Both generations carry:

```json
"status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE_EXPECTED",
                   "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"]
```

The artifact is an evolvable internal draft, **not** a golden-frozen
machine artifact, not a wire/ABI surface and not a frozen oracle corpus.
The 31 byte-identical files protected by the acceptance MD5 gate are the
`*-oracle.json` corpora; this file is a draft projection and was never in
that frozen set.

## 5. Why the producer changed

In P44 the two `publish_historical_*_fixture` inherent methods were deleted
from the release library and the file-writing recipe moved into the
unpublishable `af-audit-runtime-testkit` crate. The gate-35 projection
producer
(`crates/af-spec/src/runtime_global_store_authority/projection.rs`)
embeds the constructor symbol paths, so the producer and its checked-in
draft were regenerated together to keep the 8/8 gate byte comparison
green. No semantic verdict changed: the field still asserts the same
fixture-sealing contract, only the owning crate path moved.

## 6. Versioned replacement contract

- The P43 bytes are now retained under
  `docs/implementation/evidence/p45-projection-history/` with the hashes
  above; the live draft remains the P44 generation.
- The replacement is a **symbol-path rename within the same schema
  (`p43-legacy-commit-closure-v1`)**, not a schema change and not a
  normative/frozen-artifact mutation.
- Gate 37's `evidence-compatibility` projection records
  `historical_projection_delta_accounted` from this document and the two
  hash records, and the gate never emits
  `all_historical_projections_byte_identical=true`; it instead reports the
  exact count: 31 oracle corpora byte-identical, 1 draft projection evolved
  under this documented replacement.

## 7. Verdict

The P44 change is legitimate under the artifact's INTERNAL_DRAFT /
NOT_GOLDEN_FROZEN contract, but the P44 record was incomplete because it did
not preserve the old generation or its hashes. P45 closes that evidence
gap; no restore or rollback is required, and no frozen artifact was
modified.
