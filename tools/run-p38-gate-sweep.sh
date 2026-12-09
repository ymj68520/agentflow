#!/usr/bin/env bash
# P38 full gate sweep (AF-PHASE-P38-EXECUTION@1 §14.4).
#
# Unlike the P37 sweep (whose filename claimed 29 gates but executed 22 entry
# points), this driver enumerates every registered spec-check subcommand and
# records a per-gate exit code. It runs:
#   - the aggregate `check` contract;
#   - all 28 registered phase gates;
#   - gate 30 reader-reclamation-coordination-closure.
# Any non-zero exit code fails the sweep; the output log lists every gate.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

GATES=(
  "runtime-contracts"
  "runtime-drafts"
  "field-closure"
  "canonical-material"
  "decision-review"
  "schema-closure"
  "contract-alignment"
  "lockgraph-version-preflight"
  "audit-evidence"
  "audit-hardening"
  "audit-proof-binding"
  "mandatory-security-gate"
  "commitment-permit-closure"
  "store-authority-durable-preflight"
  "authority-enforcement-transaction"
  "authority-freshness-repair-transaction"
  "execution-security-closure"
  "trusted-boundary-transaction"
  "kernel-local-writer-closure"
  "durable-transaction-identity-closure"
  "durable-history-retention-closure"
  "capability-domain-consumption-closure"
  "legacy-state-ownership-closure"
  "local-crash-recovery-fencing"
  "local-durable-prototype-closure"
  "protected-append-binding-closure"
  "release-transaction-authority-closure"
  "transaction-integrity-recovery-closure"
  "reader-reclamation-coordination-closure"
)

fail=0
echo "P38 gate sweep: aggregate check + ${#GATES[@]} registered gates"
echo "check rc=?"
cargo run --locked --offline -j 1 -q -p af-spec --bin spec-check -- check >/tmp/p38-check.log 2>&1
rc=$?
echo "check rc=$rc"
[ "$rc" -eq 0 ] || fail=1

for gate in "${GATES[@]}"; do
  cargo run --locked --offline -j 1 -q -p af-spec --bin spec-check -- "$gate" \
    >"/tmp/p38-gate-${gate}.log" 2>&1
  rc=$?
  echo "$gate rc=$rc"
  if [ "$rc" -ne 0 ]; then
    fail=1
    tail -5 "/tmp/p38-gate-${gate}.log" >&2
  fi
done

if [ "$fail" -ne 0 ]; then
  echo "P38 GATE SWEEP: FAIL"
  exit 1
fi
echo "P38 GATE SWEEP: PASS (1 check + ${#GATES[@]} gates, all rc=0)"
