#!/usr/bin/env bash
# P41 final acceptance evidence (AF-PHASE-P41-EXECUTION@1 §19, §21, §22).
#
# Mirrors the P40 acceptance driver: every command runs under the locked
# offline toolchain with -j 1, and machine-readable rc markers land in
# docs/implementation/evidence/p41-logs. The independent Python oracle and
# release probes run under `python3 -I`. Historical corpus, Cargo.lock and
# the P40 gate are re-validated; no frozen artifact is modified.
# Note: `-e` is intentionally omitted so one failing step still lets the
# remaining steps record rc markers; the final summary exits nonzero.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"
export RUST_TEST_THREADS=2

LOG="docs/implementation/evidence/p41-logs"
mkdir -p "$LOG"

rc_marker() {
    # $1 result marker file, $2 rc
    echo "$2" > "$1"
}

01_fmt() {
    cargo fmt --all -- --check > "$LOG/01-fmt.log" 2>&1
    rc_marker "$LOG/01-fmt.rc" "$?"
}
02_clippy() {
    cargo clippy --locked --offline -j1 --workspace --all-targets --all-features \
      > "$LOG/02-clippy.log" 2>&1
    rc_marker "$LOG/02-clippy.rc" "$?"
}
03_runtime_tests() {
    cargo test --locked --offline -j1 -p af-audit-runtime \
      > "$LOG/03-runtime-tests.log" 2>&1
    rc_marker "$LOG/03-runtime-tests.rc" "$?"
}
04_doctests() {
    cargo test --locked --offline -j1 -p af-audit-runtime --doc \
      > "$LOG/04-runtime-doctests.log" 2>&1
    rc_marker "$LOG/04-runtime-doctests.rc" "$?"
}
05_spec_build() {
    cargo build --locked --offline -j1 -p af-spec --bin spec-check \
      > "$LOG/05-spec-check-build.log" 2>&1
    rc_marker "$LOG/05-spec-check-build.rc" "$?"
}
06_gate33() {
    cargo run --locked --offline -j1 -q -p af-spec --bin spec-check -- \
      store-genesis-admission > "$LOG/06-gate33.log" 2>&1
    rc_marker "$LOG/06-gate33.rc" "$?"
}
07_oracle_224() {
    # Also rewrites the gate-consumed corpus and evidence report.
    python3 -I tools/store-genesis-admission-oracle.py \
      > "$LOG/07-oracle-224.log" 2>&1
    rc_marker "$LOG/07-oracle-224.rc" "$?"
}
08_probe_216() {
    python3 -I tools/release-probe/verify-independent.py \
      --report tools/release-probe/release-independent-probe-216.json \
      > "$LOG/08-probe-216.log" 2>&1
    rc_marker "$LOG/08-probe-216.rc" "$?"
}
09_historical_md5() {
    {
      for f in \
          docs/implementation/drafts/runtime-local-durable-prototype/local-durable-prototype-oracle.json \
          docs/implementation/drafts/runtime-kernel-local-writer-closure/kernel-local-writer-oracle.json \
          docs/implementation/drafts/runtime-durable-transaction-identity/durable-transaction-identity-oracle.json \
          docs/implementation/drafts/runtime-durable-history-retention/durable-history-retention-oracle.json \
          docs/implementation/drafts/runtime-reader-reclamation-coordination/reader-reclamation-oracle.json \
          docs/implementation/drafts/runtime-bootstrap-read-consistency/bootstrap-read-consistency-oracle.json \
          docs/implementation/drafts/runtime-release-bootstrap-entry-closure/release-bootstrap-entry-oracle.json ; do
          md5sum "$f"
      done
      md5sum Cargo.lock
    } > "$LOG/09-historical-corpus-md5.txt" 2>&1
    rc_marker "$LOG/09-historical-corpus-md5.rc" "$?"
}
10_gate_sweep() {
    bash tools/run-p41-gate-sweep.sh > "$LOG/10-gate-sweep.log" 2>&1
    rc_marker "$LOG/10-gate-sweep.rc" "$?"
}
11_workspace_test() {
    cargo test --locked --offline -j1 --workspace > "$LOG/11-workspace-test.log" 2>&1
    rc_marker "$LOG/11-workspace-test.rc" "$?"
}
12_release_build() {
    cargo build --locked --offline -j1 -p af-audit-runtime --release \
      > "$LOG/12-release-build.log" 2>&1
    rc_marker "$LOG/12-release-build.rc" "$?"
}

for step in \
  01_fmt 02_clippy 03_runtime_tests 04_doctests 05_spec_build 06_gate33 \
  07_oracle_224 08_probe_216 09_historical_md5 10_gate_sweep 11_workspace_test \
  12_release_build ; do
    echo "=== $step ==="
    "$step"
done

echo "=== P41 ACCEPTANCE RC MARKERS ==="
overall=0
for f in "$LOG"/*.rc; do
    rc="$(cat "$f")"
    printf '%s=%s\n' "$(basename "$f")" "$rc"
    if [ "$rc" != "0" ]; then
        overall=1
    fi
done
exit "$overall"
