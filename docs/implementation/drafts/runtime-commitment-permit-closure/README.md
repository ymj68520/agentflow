# P22 runtime-commitment-permit-closure drafts

Status: **INTERNAL DRAFT / NON-NORMATIVE / NOT WIRE COMPATIBLE / NOT GOLDEN
FROZEN**. Deterministic output of the P22 closure model and its independent
Python oracle. Nothing here is a registered wire schema, HashV1 domain or
production evidence.

## Provenance

- Model source: `crates/af-audit-runtime/src/{cpc,closure}.rs` plus the
  full-width commitment in `precommit.rs` and store-scoped permits in
  `admission.rs`
- Validator/runner: `crates/af-spec/src/runtime_commitment_permit_closure/`
- Independent expected corpus: `tools/commitment-permit-closure-oracle.py`
  (stdlib only; 74 cases, experiments A-H; every case
  `freeze_eligibility = BLOCKED`)
- Gate: `spec-check commitment-permit-closure` (the fourteenth gate)

## Files

| File | Content |
| --- | --- |
| `commitment-permit-closure-oracle.json` | Independent Python expected verdicts (74 cases) |
| `commitment-integrity.draft.json` | 64-bit vs 256-bit commitment, V1/V2 prefixes, CPC-001 |
| `commitment-compatibility.draft.json` | legacy/V2/unknown version matrix and upgrade rules |
| `permit-consumption.draft.json` | store identity, foreign-store/double-consumption codes |
| `legacy-authority.draft.json` | four-entry authority closure matrix |
| `recovery-classification.draft.json` | four fact planes, six ACK kinds, P22-C01..C24 |
| `durable-candidates.draft.json` | D-A/D-B/D-C simulation outcomes and blocks |
| `security-threats.draft.json` | 20-row P22 threat matrix with residual risk |
| `approval-readiness.draft.json` | allowed/forbidden maturity claims, RELEASE_BLOCKED |

## Relationship to prior phases

- P18-P21 projections remain byte-pinned under their own directories and all
  fourteen gates still run; every P22 projection carries a `previous_draft`
  pointer to the P21 directory.
- Diagnostic families are cumulative: AUV/AHV (P18/P19), PBV (P20), MGV (P21),
  CPC (P22). Fault ids never collide: P18 `F01-F18`, P19 `P19-F01..F16`,
  P20 `P20-F01..F16`, P21 `C01-C18`/`T01-T16`, P22 `C01-C24`/`T01-T20`.
- The P21 truncated 16-hex key remains readable as historical material but can
  never authorize a new action witness (CPC-003).

## Regeneration

```sh
python3 -I tools/commitment-permit-closure-oracle.py
for kind in commitment-integrity commitment-compatibility permit-consumption \
            legacy-authority recovery-classification durable-candidates \
            security-threats approval-readiness; do
  cargo run --locked --offline -p af-spec --bin spec-check -- \
      commitment-permit-closure export "$kind" \
      > "docs/implementation/drafts/runtime-commitment-permit-closure/$kind.draft.json"
done
cargo run --locked --offline -p af-spec --bin spec-check -- commitment-permit-closure
```
