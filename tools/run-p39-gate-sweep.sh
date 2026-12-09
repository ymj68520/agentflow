#!/usr/bin/env bash
# P39 full gate sweep (AF-PHASE-P39-EXECUTION@1 §13.4).
#
# Unlike the P38 sweep filename claim, this driver enumerates every
# registered specialized gate straight from the spec-check dispatch table
# (grep), so adding/removing a gate changes the executed set automatically.
# It runs:
#   - the aggregate `check` contract;
#   - all specialized gates (29 historical + reader-reclamation +
#     bootstrap-read-consistency = 31 entries);
# Any non-zero exit code, or a gate whose rc line is missing, fails the sweep.
# The historical P33..P38 projection byte comparisons stay byte-identical:
# this script never regenerates a draft.

set -uo pipefail
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

# Enumerate every specialized gate from the dispatch table itself; the
# `export` utility arm is excluded. This is the structural count the
# addendum requires: the registry is the source of truth, not this script.
mapfile -t GATES < <(
  grep -oE 'Some\("[a-z0-9-]+"\) => match args' crates/af-spec/src/bin/spec-check.rs \
    | sed -E 's/Some\("([a-z0-9-]+)"\) => match args/\1/' | sort -u
)

fail=0
echo "P39 GATE SWEEP: aggregate check + ${#GATES[@]} specialized gate entries"

check() {
  local gate="$1"
  echo "== $gate =="
  local log
  log="$(mktemp)"
  # The gate's own exit code is the verdict; stdout is recorded for the
  # per-entry rc evidence (a zero exit with empty output would still be a
  # driver bug worth surfacing).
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

check check

# Enumerate the dispatch table itself and require it to contain the P39 arm.
if ! grep -q 'Some("bootstrap-read-consistency-closure")' \
  crates/af-spec/src/bin/spec-check.rs; then
  echo "FAIL: bootstrap-read-consistency-closure missing from dispatch"
  fail=1
fi

for gate in "${GATES[@]}"; do
  check "$gate"
done

if [ "$fail" -ne 0 ]; then
  echo "P39 GATE SWEEP: FAIL"
  exit 1
fi
echo "P39 GATE SWEEP: PASS (1 aggregate + ${#GATES[@]} specialized entries)"
