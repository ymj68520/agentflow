# P21 runtime-mandatory-security-gate drafts

Status: **INTERNAL DRAFT / NON-NORMATIVE / NOT WIRE COMPATIBLE / NOT GOLDEN
FROZEN**. Deterministic output of the P21 mandatory-admission model and its
independent Python oracle. Nothing here is a registered wire schema, HashV1
domain or production evidence.

## Provenance

- Model source: `crates/af-audit-runtime/src/{admission,precommit,atomicity}.rs`
- Validator/runner: `crates/af-spec/src/runtime_mandatory_security_gate/`
- Independent expected corpus: `tools/mandatory-security-gate-oracle.py`
  (stdlib only; 70 cases, experiments A-H; every case
  `freeze_eligibility = BLOCKED`)
- Gate: `spec-check mandatory-security-gate` (the thirteenth spec-check gate)

## Files

| File | Content |
| --- | --- |
| `mandatory-security-gate-oracle.json` | Independent Python expected verdicts (70 cases) |
| `entry-surfaces.draft.json` | 16-entry inventory with twelve attributes and six dispositions |
| `legacy-migration.draft.json` | old_api → new_api migration records with test evidence |
| `precommit-binding.draft.json` | commitment chain and post-commit rebinding codes |
| `admission-protocol.draft.json` | transition chain, permit rules, atomicity claim |
| `crash-atomicity.draft.json` | C01-C18 fault verdicts and the 16-row threat matrix |
| `durable-contract.draft.json` | 15 durable field candidates, D-A/D-B/D-C options, blocks |
| `cross-plane-enforcement.draft.json` | cross-plane guards and identity separation |
| `approval-readiness.draft.json` | allowed/forbidden maturity claims, RELEASE_BLOCKED |

## Relationship to prior phases

- P18/P19/P20 projections remain byte-pinned under their own directories and
  their gates still run; every P21 projection carries a `previous_draft`
  pointer to the P20 directory.
- Diagnostic families are cumulative: AUV/AHV (P18/P19), PBV (P20), MGV (P21).
- Fault matrices never reuse ids: P18 `F01-F18`, P19 `P19-F01..F16`,
  P20 `P20-F01..F16`, P21 `P21-C01..C18` plus threats `P21-T01..T16`.

## Regeneration

```sh
python3 -I tools/mandatory-security-gate-oracle.py
for kind in entry-surfaces legacy-migration precommit-binding admission-protocol \
            crash-atomicity durable-contract cross-plane-enforcement approval-readiness; do
  cargo run --locked --offline -p af-spec --bin spec-check -- \
      mandatory-security-gate export "$kind" \
      > "docs/implementation/drafts/runtime-mandatory-security-gate/$kind.draft.json"
done
cargo run --locked --offline -p af-spec --bin spec-check -- mandatory-security-gate
```
