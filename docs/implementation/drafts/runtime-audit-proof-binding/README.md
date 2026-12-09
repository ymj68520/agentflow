# P20 runtime-audit-proof-binding drafts

Status: **INTERNAL DRAFT / NON-NORMATIVE / NOT WIRE COMPATIBLE / NOT GOLDEN
FROZEN**. Every file in this directory is generated deterministic output of
the P20 in-memory model and its independent Python oracle. No file here is
a registered wire schema, a HashV1 digest domain or production evidence.

## Provenance

- Model source: `crates/af-audit-runtime/src/{binding,witness,gate,recovery}.rs`
- Spec validator/runner: `crates/af-spec/src/runtime_audit_proof_binding.rs`
- Independent expected corpus: `tools/audit-proof-binding-oracle.py`
  (stdlib only; 68 cases across experiments A-H; every case
  `freeze_eligibility = BLOCKED`)
- Gate: `spec-check audit-proof-binding` (the twelfth spec-check gate)

## Files

| File | Content |
| --- | --- |
| `audit-proof-binding-oracle.json` | Independent Python-generated expected verdicts (68 cases) |
| `authority-proof.draft.json` | Operation authorization levels, sealed proof bindings, replay diagnostics |
| `evidence-context.draft.json` | Thirteen-attribute evidence context matrix over real P8/P9 types |
| `commit-witness.draft.json` | Five commit-status levels, witness fields, PBV diagnostics |
| `action-gate.draft.json` | Dual-proof gate, write paths, zero-count rejection guarantees |
| `crash-recovery.draft.json` | C1-C16 fault points and the 16-row P20 fault matrix |
| `trust-boundary.draft.json` | Head-assurance levels and the head/witness non-substitution rule |
| `cross-plane-proof.draft.json` | Forbidden proof escalations and identity separation |
| `approval-readiness.draft.json` | Allowed/forbidden maturity claims, RELEASE_BLOCKED |

## Relationship to prior phases

- P19 projections in `../runtime-audit-hardening/` remain byte-pinned and
  are still validated by the `audit-hardening` gate. Each projection here
  carries a `previous_draft` pointer to that directory.
- P19 `AHV-###` and P18 `AUV-###` codes remain valid; P20 adds the distinct
  `PBV-001..PBV-021` family for proof-binding failures.
- The P18 `F01-F18` and P19 `P19-F01..F16` matrices are unchanged; P20 adds
  `P20-F01..F16` without reusing any prior id.

## Regeneration

```sh
python3 -I tools/audit-proof-binding-oracle.py
for kind in authority-proof evidence-context commit-witness action-gate \
            crash-recovery trust-boundary cross-plane-proof approval-readiness; do
  cargo run --locked --offline -p af-spec --bin spec-check -- \
      audit-proof-binding export "$kind" \
      > "docs/implementation/drafts/runtime-audit-proof-binding/$kind.draft.json"
done
cargo run --locked --offline -p af-spec --bin spec-check -- audit-proof-binding
```
