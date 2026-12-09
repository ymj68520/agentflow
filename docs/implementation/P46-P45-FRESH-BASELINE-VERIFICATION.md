# P46 — P45 Fresh Baseline Verification

Charter: AF-PHASE-P46-EXECUTION@1 §3. The full P45 acceptance driver
(`tools/run-p45-acceptance.sh`) was re-executed unchanged before any P46
modification, with its log captured under
`docs/implementation/evidence/p46-logs/00-p45-baseline-driver.log`.

## 1. Identity and toolchain

| Item | Measured value | Classification |
|---|---|---|
| Git HEAD | `af141eaa3b3c45cb7aad2b683792efc5c79cc327` | BASELINE_MATCH (P45 terminal manifest) |
| Branch | `linux/linux-primary-migration` | BASELINE_MATCH |
| Staged changes | 0 | BASELINE_MATCH |
| Cargo.lock MD5 | `8034d85e7de559397c284e5a11ce4d74` | BASELINE_MATCH (P45 manifest hash; contains only the internal testkit workspace package added after P44) |
| rustc / cargo | 1.96.1 | BASELINE_MATCH |
| Python | 3.12.3, all oracle runs via `python3 -I` | BASELINE_MATCH |

## 2. Re-executed P45 results

| Measure | P45 manifest | Fresh rerun | Classification |
|---|---:|---:|---|
| rc markers (`docs/implementation/evidence/p45-logs/*.rc`) | 16 × 0 | 16 × 0 | BASELINE_MATCH |
| af-audit-runtime tests | 1321 passed / 0 failed | 1321 / 0 | BASELINE_MATCH |
| Workspace tests | 2759 passed / 0 failed | 2759 / 0 | BASELINE_MATCH |
| P45 oracle | 256/256 (184 RUNTIME / 64 PROCESS / 4 EVIDENCE / 4 STRUCTURAL) | identical | BASELINE_MATCH |
| Release probes | 264/264 independently verified | identical | BASELINE_MATCH |
| Gate sweep | 36 specialized + 1 aggregate, PASS | identical | BASELINE_MATCH |
| Gate 37 | 18 verdicts, 0 failed, 8/8 byte match, RELEASE_BLOCKED | identical | BASELINE_MATCH |
| Tamper self-check | 24 categories fail closed | identical | BASELINE_MATCH |
| MSRV | af-audit-runtime 1.89 | unchanged | BASELINE_MATCH |

## 3. Conclusion

No `UNEXPLAINED_DRIFT` was found. Historical corpora, projections and the Git
identity match the P45 terminal state, so modification work was authorized.
The P45 corpus and the six-record P45 process ledger are preserved
byte-for-byte; all P46 evidence is additive (INV-P46-09).
