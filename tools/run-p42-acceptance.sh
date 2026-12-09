#!/usr/bin/env bash
# P42 final acceptance evidence (AF-PHASE-P42-EXECUTION@1 §19, §21, §22).
#
# Mirrors the P41 driver: every command runs under the locked offline
# toolchain with -j1 and RUST_TEST_THREADS=2, and machine-readable rc
# markers land in docs/implementation/evidence/p42-logs. The independent
# Python oracle and the release-probe verifier run under `python3 -I`.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

LOG="docs/implementation/evidence/p42-logs"
mkdir -p "$LOG"
rc_marker() {
    # $1 result marker, $2 rc
    echo "$2" > "$1"
}

01_fmt() {
    cargo fmt --all -- --check > "$LOG/01-fmt.log" 2>&1
}
02_clippy() {
    cargo clippy --locked --offline --workspace --all-targets \
      -- -D warnings > "$LOG/02-clippy.log" 2>&1
}
03_runtime_tests() {
    RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime \
      > "$LOG/03-runtime-tests.log" 2>&1
}
04_doctests() {
    cargo test --locked --offline -j1 -p af-audit-runtime --doc \
      > "$LOG/04-runtime-doctests.log" 2>&1
}
05_spec_build() {
    cargo build --locked --offline -j1 -p af-spec --bin spec-check \
      > "$LOG/05-spec-check-build.log" 2>&1
    cargo build --locked --offline -j1 -p af-audit-runtime --bin p42-handoff-child \
      >> "$LOG/05-spec-check-build.log" 2>&1
}
06_gate34() {
    target/debug/spec-check genesis-authority-continuity-closure \
      > "$LOG/06-gate34.log" 2>&1
}
07_oracle_232() {
    python3 -I tools/genesis-authority-continuity-oracle.py \
      > "$LOG/07-oracle-232.log" 2>&1
}
08_probe_228() {
    python3 -I tools/release-probe/verify-independent.py \
      --report tools/release-probe/release-independent-probe-228.json \
      > "$LOG/08-probe-228.log" 2>&1
}
09_historical_corpus_md5() {
    {
      for f in \
          spec/conformance/suites.json \
          docs/implementation/drafts/runtime-local-durable-prototype/local-durable-prototype-oracle.json \
          docs/implementation/drafts/runtime-kernel-local-writer-closure/kernel-local-writer-oracle.json \
          docs/implementation/drafts/runtime-durable-transaction-identity/durable-transaction-identity-oracle.json \
          docs/implementation/drafts/runtime-durable-history-retention/durable-history-retention-oracle.json \
          docs/implementation/drafts/runtime-reader-reclamation-coordination/reader-reclamation-oracle.json \
          docs/implementation/drafts/runtime-bootstrap-read-consistency/bootstrap-read-consistency-oracle.json \
          docs/implementation/drafts/runtime-release-bootstrap-entry-closure/release-bootstrap-entry-oracle.json \
          docs/implementation/drafts/runtime-store-genesis-admission/store-genesis-admission-oracle.json \
          docs/implementation/drafts/runtime-genesis-authority-continuity/genesis-authority-continuity-oracle.json ; do
          md5sum "$f"
      done
      md5sum Cargo.lock
    } > "$LOG/09-historical-corpus-md5.txt" 2>&1
}
10_gate_sweep() {
    bash tools/run-p42-gate-sweep.sh > "$LOG/10-gate-sweep.log" 2>&1
}
11_workspace_test() {
    RUST_TEST_THREADS=2 cargo test --locked --offline -j1 --workspace \
      > "$LOG/11-workspace-test.log" 2>&1
}
12_release_build() {
    cargo build --locked --offline -j1 -p af-audit-runtime --release \
      > "$LOG/12-release-build.log" 2>&1
}

for step in \
  01_fmt 02_clippy 03_runtime_tests 04_doctests 05_spec_build 06_gate34 \
  07_oracle_232 08_probe_228 09_historical_corpus_md5 10_gate_sweep \
  11_workspace_test 12_release_build ; do
    echo "=== $step ==="
    "$step"
    rc=$?
    rc_marker "$LOG/${step//_/-}.rc" "$rc"
    if [ "$rc" -ne 0 ]; then
        echo "STEP FAILED: $step (rc=$rc)" >&2
        exit "$rc"
    fi
done

echo "=== P42 ACCEPTANCE RC MARKERS ==="
for f in "$LOG"/*.rc; do
    printf '%s=%s\n' "$(basename "$f")" "$(cat "$f")"
done
