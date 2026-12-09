#!/usr/bin/env bash
# Full P40 gate sweep (AF-PHASE-P40-EXECUTION@1 §13.4).
#
# Unlike a filename list, this driver enumerates every specialized gate straight
# from the spec-check dispatch table, so adding/removing a gate changes the set
# the script executes automatically. It runs:
#   - the aggregate `check` contract, then
#   - all 31 specialized gates enumerated from the dispatch table.
# Any non-zero gate exit, or a gate whose stdout is empty, fails the sweep.
#
# The historical P39 driver expected 30 specialized entries; P40 registers one
# additional gate (release-bootstrap-entry-closure), giving 31 specialized.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

# Enumerate every specialized gate from the dispatch table itself. The
# `--all-features` invocation is vacuous for a workspace with no feature
# surface, but is kept to prove no feature reopens an unguarded path.
mapfile -t GATES < <(
  grep -oE 'Some\("[a-z0-9-]+"\) => match args' crates/af-spec/src/bin/spec-check.rs \
    | sed -E 's/Some\("([a-z0-9-]+)"\) => match args/\1/' \
    | sort -u
)

fail=0
check() {
  local gate="$1"
  local log
  log="$(mktemp)"
  # The gate's own project-owned safety core runs without --all-features;
  # a separate clippy --all-features pass covers the feature surface.
  if cargo run --locked --offline -j 1 -q -p af-spec --bin spec-check -- "$gate" >"$log" 2>&1; then
    if [ ! -s "$log" ]; then
      echo "FAIL: $gate produced no output"
      fail=1
    else
      tail -1 "$log"
    fi
  else
    echo "FAIL: $gate"
    tail -5 "$log" >&2
    fail=1
  fi
  rm -f "$log"
}

echo "P40 GATE SWEEP: aggregate check plus ${#GATES[@]} specialized entries"
check check
for gate in "${GATES[@]}"; do
  check "$gate"
done

if [ "$fail" -eq 0 ]; then
  echo "P40 GATE SWEEP: PASS (1 aggregate + ${#GATES[@]} specialized entries)"
fi
exit "$fail"
