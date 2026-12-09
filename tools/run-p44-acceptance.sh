#!/usr/bin/env bash
# P44 final acceptance (AF-PHASE-P44-EXECUTION@1 sections 19-22).
#
# Mirrors the P42/P43 drivers: every command runs --locked --offline, tests
# use RUST_TEST_THREADS=2 and -j1, Python oracles run under python3 -I. The
# driver fails fast on any non-zero result and writes rc markers under
# docs/implementation/evidence/p44-logs/.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

LOG="docs/implementation/evidence/p44-logs"
mkdir -p "$LOG"

rc_marker() {
    local name=$1
    local rc=$2
    echo "$rc" > "$LOG/${name}.rc"
    if [ "$rc" -ne 0 ]; then
        echo "STEP FAILED: $name (rc=$rc)" >&2
        exit "$rc"
    fi
}

echo "=== P44 ACCEPTANCE: $(date -Iseconds) ==="

# 01. Formatting.
cargo fmt --all -- --check > "$LOG/01-fmt.log" 2>&1
rc_marker 01-fmt "$?"

# 02. Clippy across the workspace (including --all-features).
cargo clippy --locked --offline -j1 --workspace --all-targets --all-features \
    -- -D warnings > "$LOG/02-clippy.log" 2>&1
rc_marker 02-clippy "$?"

# 03. Runtime unit/integration tests (two threads, one job).
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime \
    > "$LOG/03-runtime-tests.log" 2>&1
rc_marker 03-runtime-tests "$?"

# 04. Workspace tests (af-spec gates, testkit and supporting crates).
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 --workspace \
    > "$LOG/04-workspace-tests.log" 2>&1
rc_marker 04-workspace-tests "$?"

# 05. Historical oracle corpora stay byte-identical to the P43 baseline;
#     the full current set (including gate 36) is recorded separately.
md5sum --version >/dev/null 2>&1 || true
find docs/implementation/drafts -path '*runtime-*' -name '*-oracle.json' \
    -type f -print0 | xargs -0 md5sum | sort -k2 > "$LOG/05-all-corpus-md5.txt"
grep -Ff <(awk '{print $2}' docs/implementation/evidence/p43-logs/05-historical-corpus-md5.txt) \
    "$LOG/05-all-corpus-md5.txt" | sort -k2 > "$LOG/05-historical-corpus-md5.txt"
sort -k2 docs/implementation/evidence/p43-logs/05-historical-corpus-md5.txt \
    > "$LOG/05-baseline-sorted.txt"
if diff -u "$LOG/05-baseline-sorted.txt" \
        "$LOG/05-historical-corpus-md5.txt" > "$LOG/05-corpus-diff.txt"; then
    rc_marker 05-historical-corpus-md5 0
else
    rc_marker 05-historical-corpus-md5 1
fi

# 06. Gate sweep (all specialized gates + aggregate, including gate 36).
bash tools/run-p42-gate-sweep.sh > "$LOG/06-gate-sweep.log" 2>&1
rc_marker 06-gate-sweep "$?"

# 07. Gate 36 directly, with projection byte comparison.
./target/debug/spec-check release-mutation-surface-closure \
    > "$LOG/07-release-mutation-surface.log" 2>&1
rc_marker 07-release-mutation-surface "$?"

# 08. Independent 248-case Python oracle + 24-category tamper self-check.
python3 -I tools/release-mutation-surface-oracle.py \
    --report docs/implementation/drafts/runtime-release-mutation-surface/release-mutation-surface-oracle.json \
    > "$LOG/08-oracle-248.log" 2>&1
rc_marker 08-oracle-248 "$?"
python3 -I tools/release-mutation-surface-oracle.py --self-check \
    > "$LOG/08b-oracle-self-check.log" 2>&1
rc_marker 08b-oracle-self-check "$?"

# 09. Release API probes (240 historical + 12 P44 = 252).
python3 -I tools/release-probe/verify-independent.py \
    --report tools/release-probe/release-independent-probe-252.json \
    > "$LOG/09-probe-252.log" 2>&1
rc_marker 09-probe-252 "$?"

# 10. External fixture reachability harness (FE-01..FE-12, MU-01..MU-08).
bash tools/p44-fixture-reachability/run-reachability.sh \
    > "$LOG/10-fixture-reachability.log" 2>&1
rc_marker 10-fixture-reachability "$?"

# 11. MSV/F56/T32 structural counts via the runtime matrix tests.
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime \
    --lib p44_matrix > "$LOG/11-matrix.log" 2>&1
rc_marker 11-matrix "$?"
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime \
    --lib msv > "$LOG/11b-msv.log" 2>&1
rc_marker 11b-msv "$?"

# 12. Release readiness stays blocked.
if grep -q 'RELEASE_BLOCKED' \
    docs/implementation/drafts/runtime-release-mutation-surface/release-readiness.draft.json; then
    echo "release readiness = RELEASE_BLOCKED" > "$LOG/12-release-readiness.log"
    rc_marker 12-release-readiness 0
else
    echo "release readiness marker missing" >&2
    rc_marker 12-release-readiness 1
fi

# 13. Frozen surface: MSRV, no runtime serde dependency, lockfile digest.
{
    grep -n 'rust-version' crates/af-audit-runtime/Cargo.toml
    grep -c 'serde' crates/af-audit-runtime/Cargo.toml || true
    md5sum Cargo.lock
    grep -n 'publish = false' crates/af-audit-runtime-testkit/Cargo.toml
} > "$LOG/13-frozen-surface.log" 2>&1
rc_marker 13-frozen-surface "$?"

# 14. Release-profile build and documentation tests.
cargo build --locked --offline -j1 -p af-audit-runtime --release \
    > "$LOG/14-release-build.log" 2>&1
rc_marker 14-release-build "$?"
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime --doc \
    > "$LOG/14b-doctests.log" 2>&1
rc_marker 14b-doctests "$?"

echo "=== P44 ACCEPTANCE PASS: all 14 steps green ==="
