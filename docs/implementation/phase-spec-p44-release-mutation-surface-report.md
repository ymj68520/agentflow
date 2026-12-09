# Phase P44 — Release Mutation Surface Closure (A–T Report)

Charter: AF-PHASE-P44-EXECUTION@1
Verdict target: `P44_LOCAL_RELEASE_MUTATION_SURFACE_CLOSURE_VERIFIED`
Release status: **RELEASE_BLOCKED** (unchanged)
Host: local Linux only; rustc 1.96.1; all commands `--locked --offline -j1`
(tests `RUST_TEST_THREADS=2`, Python `python3 -I`).

## A. Environment / P43 baseline

P43 acceptance re-run before any P44 change: 13/13 driver steps green,
runtime 1218 tests, workspace 2656, 240 probes, 240 oracle cases, 34
specialized + 1 aggregate gate, RELEASE_BLOCKED. Two P43 record defects
(39-char HEAD string, invalid 65-char lock "digest") and one substantive
boundary defect (release-reachable fixture writers) were identified and are
reconciled in the two addenda.

## B. Fixture reachability audit

Full-source visibility/cfg/feature/re-export audit plus a detached external
crate proved the P43 `publish_historical_*_fixture` methods were reachable
and executable under debug, `--all-features` and release (four persistent
files per sandbox, no authority). Naming was not access control
(INV-P44-01). Evidence:
`docs/implementation/P44-P43-FIXTURE-REACHABILITY-ADDENDUM.md`,
`docs/implementation/evidence/p44-logs/04-fe-before-*.log`.

## C. Fixture isolation design and implementation

Approach A from charter §6 accepted: new unpublishable crate
`af-audit-runtime-testkit` (one-way dependency, dev-dependency-only
reference from the runtime, never re-exported) owns the file-writing
recipe; new public `durable::legacy_format` module exposes only pure frame
encoders (forbidden-token scan proves zero filesystem API); both P43
inherent methods were deleted. The testkit adds DLV-036 refusal to overwrite
a provisioned pointer/gen-1 layout. 27 call sites migrated mechanically with
byte-identical fixture output.

## D. Global mutation entry inventory

65 production fs-mutation call sites classified into six authority classes;
three deletion families; zero unclassified release mutation entries; no
production `hard_link`, symlink creation, `set_permissions` or directory
removal. Machine inventory:
`docs/implementation/p44-global-release-mutation-entry-inventory.md`,
F56 rows in `p44_matrix.rs`, gate projection
`release-entry-inventory.draft.json`.

## E. MSV diagnostics and F56/T32 matrix

New `MSV-001..056` family (prefix audited free; 8 groups; contiguous, unique,
unit-tested) and `p44_matrix.rs` with 56 fault rows (17 fields, each with a
runtime or compile evidence channel) and 32 explicit threat rows mapped to
real tests/probes/processes. Historical diagnostic families unchanged.

## F. Runtime negative harnesses

- `p44_cleanup_boundary.rs` DL-01..DL-08 (8): V1 gen-1/head retention,
  maintenance-only business GC, reader pins, unknown/foreign preservation,
  symlink fail-closed, idempotent scope, V0 legacy contract.
- `p44_store_provenance.rs` PV-01..PV-16 (16): bytes ≠ authority, no
  fixture promotion, identity/pointer/namespace conflicts fail closed.
- `p44_mutation_surface.rs` MU-07..MU-16 (10): fixture reproducibility,
  overwrite refusal DLV-036, pointer immutability, owner/foreign/lock/head
  rejection, structural zero-accounting.
- `p44_cross_process.rs` XP-01..XP-07 (7): five-role positive chain,
  negative process chain, fixture non-promotion, honest SIGKILL NOT_RUN.

## G. External compilation harness

`tools/p44-fixture-reachability/` with detached before/after crates and a
driver: 18 own-span negative builds (6 probes × debug/all-features/release),
3 positive API controls (FE-07/08/10 compile and run), before-source closure
(E0599). No environmental resolution error accepted; every negative carries
its own target diagnostic (FE-12).

## H. Cleanup hardening

`safe_cleanup` now detects V1 lineage via the gen-1 magic and preserves the
generation-1 proof plus the current pointer head, while legacy V0 stores keep
the P33 owned-cleanup semantics. `crash_safe_cleanup` gained symlink
fail-closed containment. P38 `xp16` was updated to the stronger invariant;
no other historical test changed semantics.

## I. Gate 36 and projections

New gate `release-mutation-surface-closure` (model validation, embedded
17-verdict oracle: 8 RUNTIME, 2 RUNTIME_PROCESS, 6 STRUCTURAL, 1 EVIDENCE;
8/8 byte-compared projections; RELEASE_BLOCKED). Gate sweep now enumerates
35 specialized + 1 aggregate, all green. One gate-35 producer-owned draft
was regenerated because its symbol reference moved with the fixture
constructors (documented; historical corpora otherwise byte-identical).

## J. Independent oracle

`tools/release-mutation-surface-oracle.py`: 248 cases — 172 RUNTIME,
68 RUNTIME_PROCESS, 4 EVIDENCE, 4 STRUCTURAL; expected values generated
independently from invariants; `--self-check` iterates all 24 charter
tamper categories and every category flips ≥1 case to FAIL.

## K. Release probes

240 → 252 (probes 241..252): fixture E0599, pure-encoder E0599, genesis lock
E0624, private containment E0603, authority internals E0624/E0609, testkit
resolution E0433, overclaim E0599. Verifier reports 252/252
INDEPENDENTLY_VERIFIED, 0 environmental failures, own-span diagnostics.
The P39-era `semantic-coverage.py` remains pinned to its 192-marker frozen
corpus (as in P43); the authoritative probe evidence is
`verify-independent.py` and gate 36.

## L. Frozen surface and dependency governance

Journal events (22), digest domains (14), runtime commands (11), ABI 775,
specificationId 74, rules 531, governance counts (22/14/13/11/0) unchanged.
No new registry dependency: Cargo.lock adds exactly one internal
`publish=false` package. MSRV 1.89; runtime remains serde-free.

## M. Clippy / formatting / build

`cargo fmt --all --check` clean; `cargo clippy --workspace --all-targets
--all-features -- -D warnings` clean across the runtime, testkit, spec and
all child binaries; release profile build verified in the external harness
and the acceptance driver.

## N. Cross-process and termination

All SIGKILL paths stay gated by `AF_P34_ENABLE_CRASH_EXPERIMENT`; without the
gate the harness records NOT_RUN and uses cooperative EOF only. No real
power-loss, hostile process or production service was invoked.

## O. Evidence ledger

Logs under `docs/implementation/evidence/p44-logs/`; external harness under
`tools/p44-fixture-reachability/`; probe report
`tools/release-probe/release-independent-probe-252.json`; oracle corpus and
drafts under `docs/implementation/drafts/runtime-release-mutation-surface/`.

## P. Test totals (measured)

| Surface | P43 | P44 | Delta |
|---|---:|---:|---:|
| runtime library unit tests | 128 | 133 | +5 (MSV 3, matrix 2) |
| runtime integration tests | 1090 | 1131 | +41 (DL8/PV16/MU10/XP7) |
| runtime total | 1218 | 1264 | +46 |
| independent compile probes | 240 | 252 | +12 |
| independent oracle cases | 240 | 248 | +8 net (new corpus) |

## Q. Residual risks / non-claims

Hostile same-UID full-file replacement remains unverified (OS MAC needed);
local provenance is not production durable authority; real power-loss/host
crash durability remains UNVERIFIED; distributed exactly-once is out of
scope. These are MSV-054/055/056 and keep release blocked.

## R. Documentation index

13 topic documents plus this report, the global inventory, the fixture
reachability addendum, the P43 evidence addendum, the two reconciliation
records, gate drafts/README, spec coverage §48 and the terminal manifest.

## S. Closure conditions (charter §21.1)

All 20 closure conditions satisfied: fixture mutators absent from the
release library; external E0599 across profiles; testkit dev-only and
unpublishable; every mutation entry authority-classified with zero
unclassified; genesis/commit/GC positive paths intact; cleanup protects the
V1 proof and head with V0 semantics retained; fixture reproducibility and
no-promotion provenance hold; external compile and independent process
evidence present; historical corpora byte-identical except the one
producer-owned gate-35 draft; governance non-claims retained.

## T. Next phase inputs

Gate 36 machine fields, the 252-probe/248-oracle evidence chain and the
six-class inventory are the handoff for any later production-authority
phase; the blocked non-claims remain the gating work.
