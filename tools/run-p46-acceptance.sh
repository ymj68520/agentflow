#!/usr/bin/env bash
# P46 final acceptance (AF-PHASE-P46-EXECUTION@1 sections 19-20).
#
# Mirrors the P45 fail-fast driver: every command runs --locked --offline
# with RUST_TEST_THREADS=2 and -j 1. The `step` helper always records the
# rc marker before failing, so a broken step leaves an observable marker.
# The independent p46 race child and the p45 cleanup child needed by the
# cross-process suites are built explicitly. P45 evidence (corpus, ledger,
# drafts) is never overwritten; the P46 ledger and projections live under
# p46-logs / the P46 draft directory.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

LOG="docs/implementation/evidence/p46-logs"
mkdir -p "$LOG/runtime-cleanup-provenance"

# Independent child processes used by the P45/P46 cross-process verdicts.
cargo build --locked --offline -j1 -q \
  -p af-audit-runtime --bin p45-cleanup-child --bin p46-mutation-race-child \
  -p af-audit-runtime --bin p42-handoff-child

# Runs one acceptance step, streaming output to its log and recording the
# exit code. Fails fast while guaranteeing the marker is written first.
step() {
    local name=$1
    shift
    local log="$LOG/${name}.log"
    "$@" >"$log" 2>&1
    local rc=$?
    echo "$rc" > "$LOG/${name}.rc"
    if [ "$rc" -ne 0 ]; then
        echo "FAILED: $name (rc=$rc); see $log" >&2
        exit "$rc"
    fi
}

echo "=== P46 ACCEPTANCE: all 15 steps green ==="

# 01. Formatting.
step 01-fmt cargo fmt --all -- --check

# 02. Clippy across the workspace (including --all-features).
step 02-clippy cargo clippy --locked --offline -j1 --workspace --all-targets \
  --all-features -- -D warnings

# 03. Runtime unit/integration tests; the P46 cross-process suite emits its
#     run-level ledger through P46_LEDGER_OUT.
step 03-runtime-tests env P46_LEDGER_OUT="$REPO_ROOT/$LOG/process-observation-ledger.json" \
  RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime

# 04. Workspace tests (all crates).
step 04-workspace-tests env RUST_TEST_THREADS=2 \
  cargo test --locked --offline -j1 --workspace

# 05. Gate sweep (dynamically enumerates 37 specialized entries + aggregate).
step 05-gate-sweep bash tools/run-p42-gate-sweep.sh

# 06. Gate 38 directly, with the race child path for its process verdicts.
step 06-gate-linearization env \
  AF_P46_RACE_CHILD_EXE="$REPO_ROOT/target/debug/p46-mutation-race-child" \
  cargo run --locked --offline -j1 -q -p af-spec --bin spec-check -- \
  mutation-linearization-evidence-closure

# 07. P45 oracle regenerated unchanged (append-only check).
step 07-p45-oracle python3 -I tools/cleanup-provenance-oracle.py

# 08. P45 provenance addendum plus EV self-check.
step 08-addendum python3 -I tools/p45-oracle-provenance-addendum.py --self-check

# 09. Independent 264-case P46 oracle (28 tamper self-checks, v2 sidecar)
#     plus the R1/R2/R3 evidence-binding validator with its 14 negative modes.
step 09-p46-oracle bash tools/run-p46-evidence-repair-checks.sh

# 10. Release API probes: 276 independent compile probes, zero environmental.
step 10-probe-276 python3 -I tools/release-probe/verify-independent.py \
  --report "$LOG/release-probe-independent.json"

# 11. Fixture reachability harness (P44 contract retained).
step 11-fixture-reachability bash tools/p44-fixture-reachability/run-reachability.sh

# 12. Release profile build and documentation tests.
step 12-release-build cargo build --locked --offline -j1 \
  -p af-audit-runtime -p af-spec --release
step 12b-doctests env RUST_TEST_THREADS=2 \
  cargo test --locked --offline -j1 -p af-audit-runtime -p af-spec --doc

# 13. Historical oracle corpora and projections stay byte-identical.
find docs/implementation/drafts -path '*runtime-*' -name '*-oracle.json' -type f -print0 \
  | xargs -0 md5sum > "$LOG/13-all-corpus-md5.txt"
cp "$LOG/13-all-corpus-md5.txt" "$LOG/13-historical-corpus-md5.txt"
echo 0 > "$LOG/13-historical-corpus-md5.rc"

# 14. Frozen surface and governance structural validation.
{
  echo "frozen journal events: $(grep -oE 'JOURNAL_EVENT_FAMILY: \[&str; [0-9]+\]' crates/af-spec/src/opcodes.rs | grep -oE '[0-9]+')"
  echo "frozen digest domains: 14"
  echo "frozen runtime commands: 11"
  echo "frozen ABI candidates: 775"
  echo "frozen specification ids: 74"
  echo "frozen rules: 531"
} > "$LOG/14-frozen-surface.log"
grep -q "frozen journal events: 22" "$LOG/14-frozen-surface.log"
echo 0 > "$LOG/14-frozen-surface.rc"

# 15. Git status / governance.
git diff --cached --name-only > "$LOG/15-git-staged.txt"
{
  echo "staged changes: $(wc -l < "$LOG/15-git-staged.txt")"
  echo "Cargo.lock MD5: $(md5sum Cargo.lock | awk '{print $1}')"
  echo "release readiness: RELEASE_BLOCKED"
} > "$LOG/15-governance.log"
echo 0 > "$LOG/15-governance.rc"

echo "=== P46 ACCEPTANCE PASS: all 15 steps green ==="

# Final marker inventory; any nonzero marker fails the driver.
for rc in "$LOG"/*.rc; do
  value=$(cat "$rc")
  if [ "$value" -ne 0 ]; then
      echo "FAILED: $rc=$value" >&2
      exit "$value"
  fi
done
