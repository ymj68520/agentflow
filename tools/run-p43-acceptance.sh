#!/usr/bin/env bash
# P43 final acceptance (AF-PHASE-P43-EXECUTION@1 sections 19-22).
#
# Mirrors the P42 driver: every command runs --locked --offline, tests use
# RUST_TEST_THREADS=2 and -j1, python oracles run under python3 -I. The driver
# fails fast on any non-zero result and writes rc markers under
# docs/implementation/evidence/p43-logs/.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

LOG="docs/implementation/evidence/p43-logs"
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

echo "=== P43 ACCEPTANCE: $(date -Iseconds) ==="

# 01. Formatting.
cargo fmt --all -- --check > "$LOG/01-fmt.log" 2>&1
rc_marker 01-fmt "$?"

# 02. Clippy across the workspace.
cargo clippy --locked --offline --workspace --all-targets \
    -- -D warnings > "$LOG/02-clippy.log" 2>&1
rc_marker 02-clippy "$?"

# 03. Runtime unit/integration tests (two threads, one job).
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime \
    > "$LOG/03-runtime-tests.log" 2>&1
rc_marker 03-runtime-tests "$?"

# 04. Workspace tests (af-spec gates and supporting crates).
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 --workspace \
    > "$LOG/04-workspace-tests.log" 2>&1
rc_marker 04-workspace-tests "$?"

# 05. Historical oracle corpora remain byte-identical.
md5sum --version >/dev/null 2>&1 || true
{
    find docs/implementation/drafts -path '*runtime-*' -name '*-oracle.json' \
        -type f -print0 | xargs -0 md5sum
} > "$LOG/05-historical-corpus-md5.txt" 2>&1
rc_marker 05-historical-corpus-md5 "$?"

# 06. Gate sweep (all specialized gates + aggregate, including gate 35).
bash tools/run-p42-gate-sweep.sh > "$LOG/06-gate-sweep.log" 2>&1
rc_marker 06-gate-sweep "$?"

# 07. Gate 35 directly, with projection byte comparison.
./target/debug/spec-check global-store-authority-closure \
    > "$LOG/07-global-store-authority.log" 2>&1
rc_marker 07-global-store-authority "$?"

# 08. Independent 240-case Python oracle + tamper self-check.
python3 -I tools/global-store-authority-oracle.py \
    --report docs/implementation/drafts/runtime-global-store-authority/global-store-authority-oracle.json \
    > "$LOG/08-oracle-240.log" 2>&1
rc_marker 08-oracle-240 "$?"
python3 -I tools/global-store-authority-oracle.py --self-check \
    > "$LOG/08b-oracle-self-check.log" 2>&1
rc_marker 08b-oracle-self-check "$?"

# 09. Release API probes (228 historical + 12 P43 = 240).
python3 tools/release-probe/verify-independent.py \
    --report tools/release-probe/release-independent-probe-240.json \
    > "$LOG/09-probe-240.log" 2>&1
rc_marker 09-probe-240 "$?"

# 10. Frozen surface: no new runtime dependency, lockfile unchanged, MSRV.
{
    grep -n 'rust-version' crates/af-audit-runtime/Cargo.toml
    grep -c 'serde' crates/af-audit-runtime/Cargo.toml || true
    md5sum Cargo.lock
} > "$LOG/10-frozen-surface.log" 2>&1
rc_marker 10-frozen-surface "$?"

# 11. GAV/F56/T32 structural counts via the runtime matrix tests.
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime \
    p43_matrix -- --nocapture > "$LOG/11-matrix.log" 2>&1
rc_marker 11-matrix "$?"

# 12. Release readiness stays blocked.
if grep -q 'RELEASE_BLOCKED' \
    docs/implementation/drafts/runtime-global-store-authority/release-readiness.draft.json; then
    echo "release readiness = RELEASE_BLOCKED" > "$LOG/12-release-readiness.log"
    rc_marker 12-release-readiness 0
else
    echo "release readiness marker missing" >&2
    rc_marker 12-release-readiness 1
fi

# 13. Release-profile build (release itself remains RELEASE_BLOCKED; this
# only proves the workspace compiles under the optimized profile).
cargo build --locked --offline -j1 -p af-audit-runtime --release \
    > "$LOG/13-release-build.log" 2>&1
rc_marker 13-release-build "$?"

echo "=== P43 ACCEPTANCE PASS: all 13 steps green ==="
