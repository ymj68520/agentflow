# P41-GENESIS-LEGACY-COMPATIBILITY-DECISION

> INTERNAL DRAFT / NON_NORMATIVE / RELEASE_BLOCKED
> Record of the read/recover/initialize/migrate decision for legacy V0/V1
> stores relative to the P41 genesis boundary
> (AF-PHASE-P41-EXECUTION@1 §12).

## Question

Can a store created through the historical V0 (`LocalFileTransactionStorePrototype`)
or V1 (`LocalDurableTransactionStore`) commit path be re-labelled, migrated or
re-initialized as a P41 verified genesis store?

## Decision

No automatic migration or re-initialization. Every existing committed store
stays on its legacy read-only/compatibility boundary until an explicit,
separately authorized migration exists. P41 introduces no frame/version change
(`GENESIS_FORMAT_ADMISSION_DECISION = REUSE_V1_INTERNAL_FORMAT`) and never
rewrites a historical byte.

## What can and cannot happen

| Operation | V0 store | Existing V1 store (no genesis) | New P41 genesis |
| --- | --- | --- | --- |
| Read protected state | allowed via guarded/legacy read boundary | allowed via protected session | allowed |
| Recover committed history | legacy V0 recovery, no genesis facts | V1 recovery, no genesis facts | idempotent `replay_genesis` |
| Initialize a genesis | refused (GNV-043/GNV-041) | refused (GNV-036) | n/a |
| Implicit format migration | refused (GNV-042) | refused (GNV-042) | n/a |
| Fabricate empty index/history | refused (GNV-044) | refused (GNV-044) | n/a |
| Provenance label | `LEGACY_V0_READ_ONLY` | `EXISTING_VALID_LEGACY_STORE` | `NEWLY_VERIFIED_GENESIS_STORE` |

## Rationale

1. A legacy generation-1 snapshot binds an ordinary transaction identity, not
   a deterministic genesis request identity, so it cannot satisfy the
   `replay_genesis` request-identity equality without fabricating evidence.
2. Reinitializing on a missing index or pointer would orphan real material;
   the seven forbidden inferences (GNV-026..031/043) explicitly reject that.
3. Keeping the V1 internal frame avoids touching the frozen V0/V1 codecs and
   keeps the historical corpora byte-identical.

## Evidence

- `p41_legacy_compat::{provenance_distinguishes_genesis_from_legacy_v1,
  legacy_v0_is_read_only_and_not_reinitialized,
  legacy_v1_replay_does_not_fabricate_genesis}`.
- `p41_genesis_identity::gi14_legacy_v0_not_misjudged_fresh`.
- Gate-33 projection `legacy-and-evidence.draft.json` and decisive fields
  `legacy_v0_genesis_fabrication=0`, `legacy_v1_genesis_fabrication=0`.

## Residual

A future explicit migration gate would need its own authority, evidence and
frozen-surface review; none is authorized in P41.
