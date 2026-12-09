# Gate 41 final-source regression addendum

This records the regression of the source tree after `spec-check.rs` was
added to the evidence-generation input list and generation
`eev-gen-final0001` was published. It does not overwrite
`eev-gen-canonical01`.

## Identity

- Branch: `linux/linux-primary-migration`
- HEAD: `af141eaa3b3c45cb7aad2b683792efc5c79cc327` (40 hex). Not the worktree identity.
- Staged entries: 0. No commit, push, or merge.
- Cargo.lock MD5: `8034d85e7de559397c284e5a11ce4d74`
- Cargo.lock SHA-256: `5568b37d835cff1263c592dbc408d3ab812f03d618f78cb61be3749687362b09`
- rustc 1.96.1 (31fca3adb 2026-06-26)
- cargo 1.96.1 (356927216 2026-06-26)
- Python 3.12.3
- New generation source-tree identity: `fda256f179440da73eb2bbee2b79f7f915a34b83a82b41c2f8f3ed3783e6be15`
- New manifest SHA-256: `03f800084e96850f6b217d185ad3db0ed96f1bd5e57de32825d5754acd020297`
- Prior generation `eev-gen-canonical01` still present. Its manifest SHA-256 remains `6624bdcd025e15fd7be5e217d16c50133b08da57aa8677e08b4a9ddf815bbb52`.

`spec-check.rs` can change whether Gate 41 runs, how drafts are compared, and the command exit code. It is now in the input fingerprint of `eev-gen-final0001` only.

Local publication commit point remains the rename to `.published`.
`REAL_POWER_LOSS_DURABILITY` stays unverified. `PUBLISHED` is not a production durable ACK.

## Commands rerun on this source

Log: `docs/implementation/evidence/evidence-epoch-logs/acceptance/final-source-regression.log`
SHA-256: `7e5f2f2aee83fcff381f08793c95a29cd2ab161f1e6442e0568239b009547e63`

| Step | Exit |
|---|---:|
| `cargo fmt --all -- --check` | 0 |
| `cargo clippy --locked --offline -j 1 --workspace --all-targets --all-features -- -D warnings` | 0 |
| `RUST_TEST_THREADS=2 cargo test --locked --offline -j 1 --workspace` | 0 |
| `cargo build --locked --offline -j 1 --release -p af-audit-runtime` | 0 |

Workspace test on this log: 321 `test result` lines, all `ok`; 2895 passed; 0 failed; 0 ignored; 295 `Running` lines. This is not the earlier 2893 log.

Sweep log: `docs/implementation/evidence/evidence-epoch-logs/acceptance/final-gate-sweep.log`
SHA-256: `da046f6324ba3755fce614d6c7d893f62fe37994a2e0eb47e2ff1db5de5933c6`
Enumerated specialized gates: 40. Aggregate: 1. `SWEEP_EXIT=0`. FAIL lines: 0.

| Gate | Result on this sweep |
|---|---|
| 36 `release-mutation-surface-closure` | model errors 0; verdicts 17 failed 0; projection 8/8; RELEASE_BLOCKED |
| 37 `cleanup-provenance-closure` | model errors 0; verdicts 18 failed 0; projection 8/8; RELEASE_BLOCKED |
| 38 `mutation-linearization-evidence-closure` | model errors 0; verdicts 18 failed 0; projection 8/8; RELEASE_BLOCKED |
| 39 `authority-boundary-evaluation` | model errors 0; verdicts 21 failed 0; projection 6/6; RELEASE_BLOCKED |
| 40 `cross-uid-isolation-evaluation` | model errors 0; verdicts 21 failed 0; projection 6/6; RELEASE_BLOCKED |
| 41 `evidence-epoch-publication-closure` | model errors 0; verdicts 3 failed 0; projection 8/8; RELEASE_BLOCKED |

Also rerun after the new generation existed, not copied from an older log:

- Oracle 272/272 against `eev-gen-final0001`.
- 30 tamper modes, 30 rejected.
- Validator self-check, 15 negative modes rejected.
- Release probes 288/288, 0 environment failures. Report: `docs/implementation/evidence/evidence-epoch-logs/acceptance/release-probe-final.json`, SHA-256 `59422427bb0b6d342c1344abe19eb69c06ed1cc8438904dfdf0274acb663cc26`.

Testkit remains a dev-dependency of `af-audit-runtime`, not a release dependency.

Aggregate `spec-check check` in the earlier sweep of this tree family printed specifications 74, rules 531, ABI active 775. This final sweep's aggregate command exited 0. Frozen P45–P49 files were not rewritten. Historical pins in the new generation still recompute.

## Non-claims

`RELEASE_BLOCKED`. Hostile same-UID protection unverified. Real power-loss durability unverified. Directory fsync after rename is not that proof.

The stressed P46 race under parallel clippy was not rerun for this acceptance closure. Token: `SB-02_NOT_RERUN`. That is not a pass and is not covered by the commands in the table above.
