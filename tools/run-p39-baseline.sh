#!/usr/bin/env bash
# P39 step 1 (AF-PHASE-P39-EXECUTION@1 §2.2): fresh re-verification of the
# P38 baseline on THIS machine. No old log is substituted; every command is
# re-executed under --locked --offline -j 1 with RUST_TEST_THREADS=2.
#
# Historical P38 oracle regeneration is allowed because the script is
# deterministic: corpus/report MD5 are snapshotted before and compared after.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"
LOG="docs/implementation/evidence/p39-logs"
mkdir -p "$LOG"
export RUST_TEST_THREADS=2

rc_marker() { echo "$1_RC=$?"; }

echo "== 00 git/toolchain/lock facts =="
{
  echo "git rev-parse HEAD: $(git rev-parse HEAD)"
  echo "branch: $(git rev-parse --abbrev-ref HEAD)"
  echo "porcelain paths: $(git status --porcelain | wc -l)"
  echo "staged: $(git diff --cached --name-only | wc -l)"
  cargo --version
  rustc --version
  md5sum Cargo.lock
} > "$LOG/00-baseline-facts.txt" 2>&1

echo "== 01 fmt =="
cargo fmt --all -- --check > "$LOG/01-fmt.log" 2>&1
rc_marker FMT >> "$LOG/01-fmt.log"

echo "== 02 workspace full test =="
cargo test --locked --offline -j 1 --workspace > "$LOG/02-workspace-test.log" 2>&1
rc_marker WORKSPACE_TEST >> "$LOG/02-workspace-test.log"

echo "== 03 af-audit-runtime package tests =="
cargo test --locked --offline -j 1 -p af-audit-runtime > "$LOG/03-runtime-tests.log" 2>&1
rc_marker RUNTIME_TEST >> "$LOG/03-runtime-tests.log"

echo "== 04 workspace clippy =="
cargo clippy --locked --offline -j 1 --workspace --all-targets --all-features \
  -- -D warnings > "$LOG/04-clippy.log" 2>&1
rc_marker CLIPPY >> "$LOG/04-clippy.log"

echo "== 05 release build =="
cargo build --locked --offline -j 1 --release -p af-audit-runtime \
  > "$LOG/05-release-build.log" 2>&1
rc_marker RELEASE_BUILD >> "$LOG/05-release-build.log"

echo "== 05b spec-check build =="
cargo build --locked --offline -j 1 -p af-spec --bin spec-check \
  > "$LOG/05b-spec-check-build.log" 2>&1
rc_marker SPEC_BUILD >> "$LOG/05b-spec-check-build.log"

echo "== 06 release probe verify.sh =="
bash tools/release-probe/verify.sh > "$LOG/06-verify-sh.log" 2>&1
rc_marker VERIFY_SH >> "$LOG/06-verify-sh.log"

echo "== 07 independent compile probes (180) =="
python3 -I tools/release-probe/verify-independent.py \
  --report "$LOG/release-probe-independent-180.json" \
  > "$LOG/07-probe-independent-180.log" 2>&1
rc_marker PROBE_INDEPENDENT >> "$LOG/07-probe-independent-180.log"

echo "== 07b semantic coverage =="
python3 -I tools/release-probe/semantic-coverage.py \
  --independent "$LOG/release-probe-independent-180.json" \
  --report "$LOG/release-probe-semantic-180.json" \
  > "$LOG/07b-semantic-coverage.log" 2>&1
rc_marker SEMANTIC >> "$LOG/07b-semantic-coverage.log"

echo "== 08 P38-era gate sweep (29 specialized gates + aggregate check) =="
bash tools/run-p38-gate-sweep.sh > "$LOG/08-p38-registry-sweep.log" 2>&1
rc_marker GATE_SWEEP >> "$LOG/08-p38-registry-sweep.log"

echo "== 09 aggregate check governance tail =="
cargo run --locked --offline -j 1 -q -p af-spec --bin spec-check -- check \
  > "$LOG/09-aggregate-check.log" 2>&1
rc_marker AGGREGATE_CHECK >> "$LOG/09-aggregate-check.log"

echo "== 10 doctests =="
cargo test --locked --offline -j 1 -p af-audit-runtime --doc \
  > "$LOG/10-runtime-doctests.log" 2>&1
rc_marker DOCTEST >> "$LOG/10-runtime-doctests.log"

echo "== 11 P38 oracle byte regeneration =="
P38_CORPUS="docs/implementation/drafts/runtime-reader-reclamation-coordination/reader-reclamation-oracle.json"
P38_REPORT="docs/implementation/evidence/p38-logs/reader-reclamation-oracle.json"
md5sum "$P38_CORPUS" "$P38_REPORT" > "$LOG/11-oracle-before-md5.txt"
python3 -I tools/reader-reclamation-coordination-oracle.py \
  > "$LOG/11-oracle-200-rerun.log" 2>&1
rc_marker ORACLE >> "$LOG/11-oracle-200-rerun.log"
md5sum "$P38_CORPUS" "$P38_REPORT" > "$LOG/11-oracle-after-md5.txt"
if diff -u "$LOG/11-oracle-before-md5.txt" "$LOG/11-oracle-after-md5.txt" \
     > "$LOG/11-oracle-byte-diff.txt" 2>&1; then
  echo "P38_ORACLE_BYTE_STABLE=yes" >> "$LOG/11-oracle-byte-diff.txt"
else
  echo "P38_ORACLE_BYTE_STABLE=NO" >> "$LOG/11-oracle-byte-diff.txt"
fi

echo "== 12 historical corpus MD5 verification =="
md5sum -c docs/implementation/evidence/p38-logs/18-historical-corpus-md5.txt \
  > "$LOG/12-historical-corpus-md5.txt" 2>&1
rc_marker HISTORICAL_MD5 >> "$LOG/12-historical-corpus-md5.txt"

echo "== P39 BASELINE DONE =="
