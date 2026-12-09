#!/usr/bin/env bash
# P19/P20 release-surface probe (P19 task §3.4/§20.1; P20 task §12).
#
# Builds two standalone crates that depend on af-audit-runtime exactly like
# external release dependents:
#   - allowed: documented append/verify/projection/proof/gate API must build;
#   - denied:  dangerous APIs (fault hooks, mutable history, string anchor,
#              forged P20 proofs/witnesses, private support modules, record
#              mutation, head/witness substitution, production elevation)
#              must fail at the visibility/type-check stage.
#
# The script asserts the *nature* of every denied failure, so a
# missing-dependency or environment error (E0432/E0433, "can't find crate")
# is never mistaken for isolation evidence.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CARGO="${CARGO:-cargo}"

echo "== allowed probe =="
"$CARGO" build --offline --manifest-path "$SCRIPT_DIR/allowed/Cargo.toml"
echo "allowed probe: OK"

echo "== denied probe (expected compile failure) =="
set +e
# Keep the log under the gitignored target/ directory so build-host paths
# never enter the repository's porcelain/file-hash statistics.
DENIED_LOG="$SCRIPT_DIR/denied/target/denied-build.log"
mkdir -p "$SCRIPT_DIR/denied/target"
"$CARGO" build --offline --manifest-path "$SCRIPT_DIR/denied/Cargo.toml" \
    >"$DENIED_LOG" 2>&1
STATUS=$?
set -e

if [ "$STATUS" -eq 0 ]; then
    echo "FAIL: denied probe compiled; dangerous API is reachable in release" >&2
    exit 1
fi

# Environment/dependency failures are not isolation evidence. E0433 is
# allowed: a path inside the dependency that fails to resolve (e.g. a
# cfg(test)-removed module) is an isolation signal, not a missing crate.
if grep -Eq "E0432|can't find crate|failed to query|no such file or directory" "$DENIED_LOG"; then
    echo "FAIL: denied probe failed for an environment reason:" >&2
    cat "$DENIED_LOG" >&2
    exit 1
fi

# Every P19/P20 negative probe must produce its explicit Rust error nature.
# Codes observed under the pinned toolchain (rustc 1.96):
REQUIRED_CODES=(
    "E0603" # private module: witness_private_support
    "E0433" # cfg(test)-removed fault_injection module absent from release
    "E0599" # removed with_test_anchor; cfg(test) records_mut_internal; missing production method
    "E0605" # AuditSeq primitive cast
    "E0616" # sealed struct private fields (literals and mutation)
    "E0596" # mutation through the public immutable slice
    "E0308" # TrustedHeadReference substituted for AuditCommitWitness
)
for code in "${REQUIRED_CODES[@]}"; do
    if ! grep -Fq "[$code]" "$DENIED_LOG"; then
        echo "FAIL: denied probe is missing expected error $code:" >&2
        cat "$DENIED_LOG" >&2
        exit 1
    fi
done

echo "denied probe: all expected visibility/type errors observed"
grep -E "error\[" "$DENIED_LOG" || true
echo "release-surface probe: PASS"
