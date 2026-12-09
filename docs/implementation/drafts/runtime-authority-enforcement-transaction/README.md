# P24 runtime authority enforcement / D-A transaction drafts

Status: **INTERNAL DRAFT / NON-NORMATIVE / NOT-WIRE / NOT-GOLDEN-FROZEN**.
Nothing here is a registered wire schema, a frozen golden or a production
durability claim. The model is deterministic in-memory behavior only.

## Provenance

- Model source: `crates/af-audit-runtime/src/{aev,enforcement,repair_authority,
  commitment_canonical,transaction,p24_matrix}.rs`
- Validator/runner: `crates/af-spec/src/runtime_authority_enforcement_transaction/`
- Independent expected corpus:
  `tools/authority-enforcement-transaction-oracle.py` (stdlib only,
  76 cases, experiments A-I)
- Gate: `spec-check authority-enforcement-transaction` (the sixteenth
  spec-check gate)

## Files

| File | Content |
| --- | --- |
| `store-enforcement.draft.json` | sealed ownership tokens, AEV-001..007 rejection codes, TEST_ONLY/PRODUCTION_BLOCKED markers |
| `repair-issuer-provenance.draft.json` | four issuance stages and the resolver-backed proof path |
| `commitment-compatibility.draft.json` | last-colon parse boundary, legal byte domain, no-V3 decision |
| `oracle-independence.draft.json` | the six P23-ORACLE-REVIEW entries and AEV-015/016 guards |
| `transaction-model.draft.json` | eight transaction states and the TX01..TX24 fault table |
| `crash-recovery.draft.json` | ACK-loss, volatile-state and UNKNOWN recovery boundaries |
| `db-dc-compatibility.draft.json` | D-B partial-commit markers and D-C outbox idempotency gate |
| `approval-readiness.draft.json` | allowed/forbidden claims; release readiness RELEASE_BLOCKED |
| `authority-enforcement-transaction-oracle.json` | independent Python expected verdicts (76 cases) |

## Relationship to prior phases

- `previous_draft` in every projection points at
  `docs/implementation/drafts/runtime-store-authority-durable-preflight`.
- P18–P23 projections remain byte-pinned and are never rewritten here.
- AUV/AHV/PBV/MGV/CPC/SAV codes stay valid; AEV-001..026 is an additive
  family. The mandatory gate surfaces AEV codes either directly or inside
  the stable MGV/SAV diagnostic detail strings.

## Regeneration

```sh
python3 -I tools/authority-enforcement-transaction-oracle.py
for kind in store-enforcement repair-issuer-provenance commitment-compatibility \
            oracle-independence transaction-model crash-recovery \
            db-dc-compatibility approval-readiness; do
  cargo run --locked --offline -p af-spec --bin spec-check -- \
    authority-enforcement-transaction export "$kind" \
    > "docs/implementation/drafts/runtime-authority-enforcement-transaction/$kind.draft.json"
done
cargo run --locked --offline -p af-spec --bin spec-check -- \
  authority-enforcement-transaction
```
