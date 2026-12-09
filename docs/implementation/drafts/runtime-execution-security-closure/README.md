# P26 runtime execution security closure drafts

Status: **INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN**.
Nothing here is a registered wire schema, golden, production durability claim
or durable backend approval. All evidence is deterministic in-memory behavior.

## Provenance

- Model source: `crates/af-audit-runtime/src/{ecv,freshness,repair_transaction,
  commitment_producer,precommit,witness,p26_matrix}.rs`
- Validator/runner: `crates/af-spec/src/runtime_execution_security_closure/`
- Independent expected corpus:
  `tools/execution-security-closure-oracle.py` (stdlib only, 100 cases, A–J)
- Gate: `spec-check execution-security-closure` (the eighteenth spec-check gate)

## Files

| File | Content |
| --- | --- |
| `execution-entry-surfaces.draft.json` | protected entry inventory and their mandatory guards |
| `mandatory-commit-freshness.draft.json` | non-optional freshness field, ECV-001..006 |
| `grant-policy-authority.draft.json` | live snapshot grant/policy checks, ECV-007..010 |
| `repair-path-closure.draft.json` | single transactional repair core, ECV-011..013 |
| `crash-recovery.draft.json` | four-plane recovery facts, ECV-014/015/020..022 |
| `canonical-commitment-enforcement.draft.json` | producer/witness canonical gates, ECV-016..019 |
| `security-threats.draft.json` | P26-T01..T16 with residual risks |
| `approval-readiness.draft.json` | allowed/forbidden claims; RELEASE_BLOCKED |
| `execution-security-closure-oracle.json` | independent Python expected verdicts (100 cases) |

## Relationship to prior phases

- `previous_draft` in every projection points at the P25 freshness directory.
- P18–P25 projections remain byte-pinned and are never rewritten.
- AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV codes stay valid; ECV-001..024 is additive.
  Where a P26 gate re-expresses an earlier boundary, the runner records an
  explicit vocabulary mapping (e.g. producer FTV-016 → closure ECV-016) rather
  than changing model error types.

## Regeneration

```sh
python3 -I tools/execution-security-closure-oracle.py
for kind in execution-entry-surfaces mandatory-commit-freshness \
            grant-policy-authority repair-path-closure crash-recovery \
            canonical-commitment-enforcement security-threats approval-readiness; do
  cargo run --locked --offline -p af-spec --bin spec-check -- \
    execution-security-closure export "$kind" \
    > "docs/implementation/drafts/runtime-execution-security-closure/$kind.draft.json"
done
cargo run --locked --offline -p af-spec --bin spec-check -- \
  execution-security-closure
```
