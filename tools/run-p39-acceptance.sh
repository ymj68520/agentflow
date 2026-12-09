#!/usr/bin/env bash
# P39 final acceptance evidence (AF-PHASE-P39-EXECUTION@1 §19).
#
# Mirrors the P38 baseline discipline: every command runs under the locked
# offline toolchain with -j 1, and machine-readable logs land in the P39
# evidence directory. Historical P18..P38 oracle/projection bytes are
# checksum-verified, never regenerated.

set -uo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"
LOG="docs/implementation/evidence/p39-logs"
mkdir -p "$LOG"
export RUST_TEST_THREADS=2

rc_marker() {
  # $1 result marker file; $2 rc
  echo "$2" > "$1"
}

# 01 fmt.
cargo fmt --all -- --check > "$LOG/01-fmt.log" 2>&1
rc_marker "$LOG/01-fmt.rc" "$?"

# 02 workspace clippy.
cargo clippy --locked --offline -j 1 --workspace --all-targets -- -D warnings \
  > "$LOG/02-clippy.log" 2>&1
rc_marker "$LOG/02-clippy.rc" "$?"

# 03 full af-audit-runtime test package.
cargo test --locked --offline -j 1 -p af-audit-runtime \
  > "$LOG/03-runtime-tests.log" 2>&1
rc_marker "$LOG/03-runtime-tests.rc" "$?"

# 04 runtime doctests.
cargo test --locked --offline -j 1 -p af-audit-runtime --doc \
  > "$LOG/04-runtime-doctests.log" 2>&1
rc_marker "$LOG/04-runtime-doctests.rc" "$?"

# 05 spec-check build.
cargo build --locked --offline -j 1 -p af-spec --bin spec-check \
  > "$LOG/05-spec-check-build.log" 2>&1
rc_marker "$LOG/05-spec-check-build.rc" "$?"

# 06 gate 31 standalone.
cargo run --locked --offline -j 1 -q -p af-spec --bin spec-check -- \
  bootstrap-read-consistency-closure > "$LOG/06-gate31.log" 2>&1
rc_marker "$LOG/06-gate31.rc" "$?"

# 07 full gate sweep (aggregate + 30 specialized).
tools/run-p39-gate-sweep.sh > "$LOG/07-gate-sweep.log" 2>&1
rc_marker "$LOG/07-gate-sweep.rc" "$?"

# 08 independent 208-case oracle (also rewrites its corpus/report bytes;
# stability is checked in step 09).
python3 -I tools/bootstrap-read-consistency-oracle.py \
  > "$LOG/08-oracle-208.log" 2>&1
rc_marker "$LOG/08-oracle-208.rc" "$?"

# 09 oracle byte stability: rerun and compare the generated corpus.
cp docs/implementation/drafts/runtime-bootstrap-read-consistency/bootstrap-read-consistency-oracle.json \
  /tmp/p39-oracle-first.json
python3 -I tools/bootstrap-read-consistency-oracle.py \
  > /tmp/p39-oracle-rerun.log 2>&1
rc_marker "$LOG/09-oracle-byte-stability.rc" "$?"
if diff -u /tmp/p39-oracle-first.json \
  docs/implementation/drafts/runtime-bootstrap-read-consistency/bootstrap-read-consistency-oracle.json \
  > "$LOG/09-oracle-byte-diff.txt"; then
  echo "P39 oracle byte-stable" > "$LOG/09-oracle-byte-stability.txt"
else
  echo 1 > "$LOG/09-oracle-byte-stability.rc"
fi

# 10 release probes (already built; rerun the independent verifier).
python3 tools/release-probe/verify-independent.py \
  --report "$LOG/release-probe-independent-192.json" \
  > "$LOG/10-probe-independent.log" 2>&1
rc_marker "$LOG/10-probe-independent.rc" "$?"
python3 tools/release-probe/semantic-coverage.py \
  --report "$LOG/release-probe-semantic-192.json" \
  --independent "$LOG/release-probe-independent-192.json" \
  > "$LOG/10-probe-semantic.log" 2>&1
rc_marker "$LOG/10-probe-semantic.rc" "$?"

# 11 historical corpus MD5 (P18..P38 must remain byte-identical).
{
  md5sum docs/implementation/drafts/runtime-local-durable-prototype/local-durable-prototype-oracle.json
  md5sum docs/implementation/drafts/runtime-kernel-local-writer-closure/kernel-local-writer-oracle.json
  md5sum docs/implementation/drafts/runtime-durable-history-retention/durable-history-retention-oracle.json
  md5sum docs/implementation/drafts/runtime-reader-reclamation-coordination/reader-reclamation-oracle.json
  for f in docs/implementation/drafts/runtime-reader-reclamation-coordination/*.draft.json; do
    md5sum "$f"
  done
  md5sum Cargo.lock
} > "$LOG/11-historical-corpus-md5.txt" 2>&1

# 12 release build.
cargo build --locked --offline -j 1 -p af-audit-runtime --release \
  > "$LOG/12-release-build.log" 2>&1
rc_marker "$LOG/12-release-build.rc" "$?"

# 13 aggregate governance check.
cargo run --locked --offline -j 1 -q -p af-spec --bin spec-check -- check \
  > "$LOG/13-aggregate-check.log" 2>&1
rc_marker "$LOG/13-aggregate-check.rc" "$?"

echo "=== P39 ACCEPTANCE RC MARKERS ==="
for f in "$LOG"/*.rc; do
  printf "%s " "$(basename "$f")"
  cat "$f"
done
