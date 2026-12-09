# P23 runtime-store-authority-durable-preflight drafts

Status: **INTERNAL DRAFT / NON-NORMATIVE / NOT WIRE COMPATIBLE / NOT GOLDEN
FROZEN**. Deterministic output of the P23 store-authority model and its
independent Python oracle. Nothing here is a registered wire schema, HashV1
domain or production evidence.

## Provenance

- Model source: `crates/af-audit-runtime/src/{sav,store_authority,repair_authority,commitment_canonical,durable_decision}.rs`
- Validator/runner: `crates/af-spec/src/runtime_store_authority_preflight/`
- Independent expected corpus: `tools/store-authority-durable-decision-oracle.py`
  (stdlib only; 74 cases, experiments A-I; every case `freeze_eligibility = BLOCKED`)
- Gate: `spec-check store-authority-durable-preflight` (the fifteenth gate)

## Files

| File | Content |
| --- | --- |
| `store-authority-durable-decision-oracle.json` | Independent Python expected verdicts (74 cases) |
| `store-authority.draft.json` | four trust levels, label-is-not-authority SAV-001 |
| `store-lifecycle.draft.json` | 8 lifecycle states, 4 recovery evidence levels |
| `consumption-ownership.draft.json` | ledger ownership codes, model-only claims |
| `repair-authorization.draft.json` | operation proof fields, SAV-010..013 |
| `legal-hold-trust.draft.json` | trust origin layers, production hold blocked |
| `commitment-canonicalization.draft.json` | strict K-B encoding, SAV-016..018 |
| `durable-decision.draft.json` | 14-dimension matrix, conditional D-A preference |
| `approval-readiness.draft.json` | allowed/forbidden claims, RELEASE_BLOCKED |

## Relationship to prior phases

- P18-P22 projections remain byte-pinned under their own directories and all
  fifteen gates still run; every P23 projection carries a `previous_draft`
  pointer to the P22 directory.
- Diagnostic families are cumulative: AUV/AHV (P18/P19), PBV (P20), MGV (P21),
  CPC (P22), SAV (P23). Fault ids never collide across phases.
- The P21 truncated 16-hex commitment remains readable historical material;
  P23 strict parsing (SAV-018) keeps it unable to authorize new actions.

## Regeneration

```sh
python3 -I tools/store-authority-durable-decision-oracle.py
for kind in store-authority store-lifecycle consumption-ownership \
            repair-authorization legal-hold-trust commitment-canonicalization \
            durable-decision approval-readiness; do
  cargo run --locked --offline -p af-spec --bin spec-check -- \
      store-authority-durable-preflight export "$kind" \
      > "docs/implementation/drafts/runtime-store-authority-durable-preflight/$kind.draft.json"
done
cargo run --locked --offline -p af-spec --bin spec-check -- store-authority-durable-preflight
```
