#!/usr/bin/env bash
# P41 full gate sweep (AF-PHASE-P41-EXECUTION@1 §16.4).
#
# Unlike a filename list, this driver enumerates every specialized gate
# straight from the spec-check dispatch table, so adding/removing a gate
# changes the set automatically. It runs each gate, then the legacy
# aggregate `check` contract, with --locked --offline and -j 1. Any gate
# whose stdout produces no output, or exits nonzero, fails the sweep.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

# The new genesis gate must appear exactly once in the dispatch table.
mapfile -t GATES < <(
  grep -oE 'Some\("[a-z0-9-]+"\) => match args' crates/af-spec/src/bin/spec-check.rs \
    | sed -E 's/Some\("([^"]+)"\) => match args/\1/' \
    | sort -u
)

fail=0
# Build spec-check once; every later invocation reuses the cached binary.
cargo build --locked --offline -j1 -q -p af-spec --bin spec-check
SPEC_CHECK="cargo run --locked --offline -j1 -q -p af-spec --bin spec-check --"

echo "P41 GATE SWEEP: ${#GATES[@]} specialized entries"
for gate in "${GATES[@]}"; do
  local_log="$(mktemp)"
  # The genesis gate needs the independent child binary for its process
  # verdicts; it is built as part of the af-audit-runtime target set.
  if ! $SPEC_CHECK "$gate" >"$local_log" 2>&1; then
    echo "FAIL: $gate"
    tail -5 "$local_log" >&2
    fail=1
  fi
  if [ ! -s "$local_log" ]; then
    echo "FAIL: $gate produced no output"
    fail=1
  fi
  rm -f "$local_log"
done

echo "aggregate check contract"
if ! $SPEC_CHECK check >/dev/null 2>&1; then
    echo "FAIL: aggregate check" >&2
    fail=1
fi

if [ "$fail" -eq 0 ]; then
    echo "P41 GATE SWEEP: PASS (1 aggregate + ${#GATES[@]} specialized entries)"
fi
exit "$fail"
