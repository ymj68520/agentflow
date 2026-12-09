#!/usr/bin/env bash
# P41 mandatory P40 fresh-baseline re-execution (AF-PHASE-P41-EXECUTION@1 §3).
#
# Re-runs every P40 acceptance surface against the CURRENT tree so P41 inherits
# freshly observed evidence rather than copying P40 recorded numbers. All cargo
# invocations are serial (-j 1, --locked --offline); concurrent cargo corrupts
# the build markers, so this whole driver runs one heavy command at a time.
# Logs and rc markers land in docs/implementation/evidence/p41-logs/baseline.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

LOG="docs/implementation/evidence/p41-logs/baseline"
mkdir -p "$LOG"
export RUST_TEST_THREADS=2

rc_marker() { echo "$2" > "$1"; }

01_fmt() {
    cargo fmt --all -- --check > "$LOG/01-fmt.log" 2>&1
    rc_marker "$LOG/01-fmt.rc" "$?"
}
02_clippy() {
    cargo clippy --locked --offline -j 1 --workspace --all-targets \
      --all-features -- -D warnings > "$LOG/02-clippy.log" 2>&1
    rc_marker "$LOG/02-clippy.rc" "$?"
}
03_runtime_tests() {
    cargo test --locked --offline -j 1 -p af-audit-runtime \
      > "$LOG/03-runtime-tests.log" 2>&1
    rc_marker "$LOG/03-runtime-tests.rc" "$?"
}
04_doctests() {
    cargo test --locked --offline -j 1 -p af-audit-runtime --doc \
      > "$LOG/04-runtime-doctests.log" 2>&1
    rc_marker "$LOG/04-runtime-doctests.rc" "$?"
}
05_spec_build() {
    cargo build --locked --offline -j 1 -p af-spec --bin spec-check \
      > "$LOG/05-spec-check-build.log" 2>&1
    rc_marker "$LOG/05-spec-check-build.rc" "$?"
}
06_gate32() {
    cargo run --locked --offline -j 1 -q -p af-spec --bin spec-check -- \
      release-bootstrap-entry-closure > "$LOG/06-gate32.log" 2>&1
    rc_marker "$LOG/06-gate32.rc" "$?"
}
07_oracle_216_regen() {
    # Regenerate, then byte-compare against the gate-consumed draft corpus.
    local corpus="docs/implementation/drafts/runtime-release-bootstrap-entry-closure/release-bootstrap-entry-oracle.json"
    cp "$corpus" "$LOG/oracle-before.json" 2>/dev/null || true
    python3 -I tools/release-bootstrap-entry-oracle.py \
      > "$LOG/07-oracle-216.log" 2>&1
    rc_marker "$LOG/07-oracle-216.rc" "$?"
    if cmp -s "$LOG/oracle-before.json" "$corpus"; then
        echo "byte-identical" > "$LOG/07-oracle-bytecompare.txt"
    else
        echo "DRIFT" > "$LOG/07-oracle-bytecompare.txt"
    fi
}
08_probe_204() {
    python3 tools/release-probe/verify-independent.py \
      --report tools/release-probe/release-independent-probe-204.json \
      > "$LOG/08-probe-204.log" 2>&1
    rc_marker "$LOG/08-probe-204.rc" "$?"
}
09_historical_md5() {
    {
        for f in \
          docs/implementation/drafts/runtime-local-durable-prototype/local-durable-prototype-oracle.json \
          docs/implementation/drafts/runtime-kernel-local-writer-closure/kernel-local-writer-oracle.json \
          docs/implementation/drafts/runtime-durable-transaction-identity/durable-transaction-identity-oracle.json \
          docs/implementation/drafts/runtime-durable-history-retention/durable-history-retention-oracle.json \
          docs/implementation/drafts/runtime-reader-reclamation-coordination/reader-reclamation-oracle.json \
          docs/implementation/drafts/runtime-bootstrap-read-consistency/bootstrap-read-consistency-oracle.json ; do
            md5sum "$f"
        done
        md5sum Cargo.lock
    } > "$LOG/09-historical-corpus-md5.txt" 2>&1
    rc_marker "$LOG/09-historical-corpus-md5.rc" "$?"
}
10_gate_sweep() {
    bash tools/run-p40-gate-sweep.sh > "$LOG/10-gate-sweep.log" 2>&1
    rc_marker "$LOG/10-gate-sweep.rc" "$?"
}
11_workspace_test() {
    cargo test --locked --offline -j 1 --workspace \
      > "$LOG/11-workspace-test.log" 2>&1
    rc_marker "$LOG/11-workspace-test.rc" "$?"
}
12_release_build() {
    cargo build --locked --offline -j 1 -p af-audit-runtime --release \
      > "$LOG/12-release-build.log" 2>&1
    rc_marker "$LOG/12-release-build.rc" "$?"
}

for step in \
  01_fmt 02_clippy 03_runtime_tests 04_doctests 05_spec_build 06_gate32 \
  07_oracle_216_regen 08_probe_204 09_historical_md5 10_gate_sweep \
  11_workspace_test 12_release_build ; do
    "$step"
done

echo "=== P41 P40-BASELINE RC MARKERS ==="
for f in "$LOG"/*.rc; do
    printf "%s " "$(basename "$f")"
    cat "$f"
done
