# P25 runtime authority freshness / repair transaction drafts

Status: **INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN**.
Nothing here is a registered wire schema, golden, production durability claim
or durable backend approval. All evidence is deterministic in-memory behavior.

## Provenance

- Model source: `crates/af-audit-runtime/src/{ftv,freshness,repair_transaction,
  commitment_producer,durable_prototype,p25_matrix}.rs`
- Validator/runner: `crates/af-spec/src/runtime_authority_freshness_repair_transaction/`
- Independent expected corpus:
  `tools/authority-freshness-repair-transaction-oracle.py` (stdlib only,
  90 cases, experiments A–J)
- Gate: `spec-check authority-freshness-repair-transaction` (the seventeenth
  spec-check gate)

## Files

| File | Content |
| --- | --- |
| `authority-freshness.draft.json` | AF-01..12 faults, sealed expectation/guard types, FTV-001..008 |
| `commit-preconditions.draft.json` | seven-fact atomic state set and failure semantics |
| `repair-transaction.draft.json` | five repair stages, R-A clone-and-swap, FTV-009..013 |
| `repair-recovery.draft.json` | ACK-loss, R-B markers and volatile-loss rules |
| `commitment-producer.draft.json` | validated identity/canonical key sealed types, FTV-016..019 |
| `transaction-recovery.draft.json` | three recovery classes; production durable recovery unreachable |
| `durable-prototype-preflight.draft.json` | 20 durable fields, 15 contract answers, PARTIAL verdict |
| `approval-readiness.draft.json` | allowed/forbidden claims; release readiness RELEASE_BLOCKED |
| `authority-freshness-repair-transaction-oracle.json` | independent Python expected verdicts (90 cases) |

## Relationship to prior phases

- `previous_draft` in every projection points at
  `docs/implementation/drafts/runtime-authority-enforcement-transaction`.
- P18–P24 projections remain byte-pinned and are never rewritten here.
- AUV/AHV/PBV/MGV/CPC/SAV/AEV codes stay valid; FTV-001..026 is additive.
  Where a P25 rule reuses an existing boundary (e.g. the D-C outbox), the
  actual model code keeps its AEV code and the corpus records that code rather
  than inventing a duplicate.

## Regeneration

```sh
python3 -I tools/authority-freshness-repair-transaction-oracle.py
for kind in authority-freshness commit-preconditions repair-transaction \
            repair-recovery commitment-producer transaction-recovery \
            durable-prototype-preflight approval-readiness; do
  cargo run --locked --offline -p af-spec --bin spec-check -- \
    authority-freshness-repair-transaction export "$kind" \
    > "docs/implementation/drafts/runtime-authority-freshness-repair-transaction/$kind.draft.json"
done
cargo run --locked --offline -p af-spec --bin spec-check -- \
  authority-freshness-repair-transaction
```
