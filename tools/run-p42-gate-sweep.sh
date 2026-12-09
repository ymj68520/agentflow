#!/usr/bin/env bash
# P42 full gate sweep (AF-PHASE-P42-EXECUTION@1 §15.4).
#
# Enumerates every specialized gate straight from the spec-check dispatch
# table (the new genesis-authority-continuity gate is therefore included
# automatically), runs each gate, then the legacy aggregate `check` contract,
# with --locked --offline and -j 1. Any gate that produces no output or exits
# nonzero fails the sweep. The independent handoff child needed by gate 34 is
# built explicitly before the sweep starts.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

# Independent child processes used by the gate-34 RUNTIME_PROCESS verdicts.
cargo build --locked --offline -j1 -q -p af-audit-runtime --bin p42-handoff-child

mapfile -t GATES < <(
  grep -oE 'Some\("[a-z0-9-]+"\) => match args' crates/af-spec/src/bin/spec-check.rs \
    | sed -E 's/Some\("([^"]+)"\) => match args/\1/' \
    | sort -u
)

fail=0
cargo build --locked --offline -j1 -q -p af-spec --bin spec-check
SPEC_CHECK="cargo run --locked --offline -j1 -q -p af-spec --bin spec-check --"

echo "P42 GATE SWEEP: ${#GATES[@]} specialized entries"
for gate in "${GATES[@]}"; do
  local_log="$(mktemp)"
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
    echo "P42 GATE SWEEP: PASS (1 aggregate + ${#GATES[@]} specialized entries)"
fi
exit "$fail"
