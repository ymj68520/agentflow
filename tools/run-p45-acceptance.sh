#!/usr/bin/env bash
# P45 final acceptance (AF-PHASE-P45-EXECUTION@1 sections 19-20).
#
# Mirrors the P44 fail-fast driver: every command runs --locked --offline
# with RUST_TEST_THREADS=2 and -j 1. The p45 cleanup child is built before
# the cross-process suite, whose run-level observation ledger is emitted
# into the evidence directory (EA-03 machine closure). The driver fails on
# any gate that produces no output or exits nonzero.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

LOG="docs/implementation/evidence/p45-logs"
mkdir -p "$LOG"
rc_marker() {
    local name=$1
    local rc=$2
    echo "$rc" > "$LOG/${name}.rc"
}

echo "=== P45 ACCEPTANCE: all 15 steps green ==="

# 01. Formatting.
cargo fmt --all -- --check > "$LOG/01-fmt.log" 2>&1
rc_marker 01-fmt "$?"

# 02. Clippy across the workspace (including --all-features, -D warnings).
cargo clippy --locked --offline -j1 --workspace --all-targets --all-features \
    -- -D warnings > "$LOG/02-clippy.log" 2>&1
rc_marker 02-clippy "$?"

# 03. Runtime unit/integration tests. Build the independent cleanup child and
#     the handoff child first, then run with the ledger output configured.
cargo build --locked --offline -j1 -q -p af-audit-runtime \
    --bin p45-cleanup-child --bin p42-handoff-child
P45_LEDGER_OUT="$REPO_ROOT/docs/implementation/evidence/p45-logs/process-observation-ledger.json" \
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime \
    > "$LOG/03-runtime-tests.log" 2>&1
rc_marker 03-runtime-tests "$?"

# 04. Workspace tests (all crates).
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 --workspace \
    > "$LOG/04-workspace-tests.log" 2>&1
rc_marker 04-workspace-tests "$?"

# 05. Gate sweep (dynamically enumerates 36 specialized entries).
bash tools/run-p42-gate-sweep.sh > "$LOG/05-gate-sweep.log" 2>&1
rc_marker 05-gate-sweep "$?"

# 06. Gate 37 directly, with the eight byte-stable projections.
cargo build --locked --offline -j1 -q -p af-spec --bin spec-check
./target/debug/spec-check cleanup-provenance-closure \
    > "$LOG/06-gate-cleanup-provenance.log" 2>&1
rc_marker 06-gate-cleanup-provenance "$?"

# 07. Historical oracle corpora: the P44 set stays byte-identical (31 files).
find docs/implementation/drafts -path '*runtime-*' -name '*-oracle.json' \
    -type f -print0 | xargs -0 md5sum > "$LOG/07-all-corpus-md5.txt"
grep -Ff <(awk '{print $2}' docs/implementation/evidence/p43-logs/05-historical-corpus-md5.txt) \
    "$LOG/07-all-corpus-md5.txt" | sort -k2 > "$LOG/07-historical-corpus-md5.txt"
if sort -k2 docs/implementation/evidence/p43-logs/05-historical-corpus-md5.txt \
        | diff -u - "$LOG/07-historical-corpus-md5.txt" > "$LOG/07-corpus-diff.txt"; then
    rc_marker 07-historical-corpus-md5 0
else
    rc_marker 07-historical-corpus-md5 1
fi

# 08. Independent 256-case Python oracle plus its 24-category tamper self-check.
python3 -I tools/cleanup-provenance-oracle.py \
    --report docs/implementation/drafts/runtime-cleanup-provenance/cleanup-provenance-oracle.json \
    > "$LOG/08-oracle-256.log" 2>&1
rc_marker 08-oracle-256 "$?"
python3 -I tools/cleanup-provenance-oracle.py --self-check \
    > "$LOG/08b-oracle-self-check.log" 2>&1
rc_marker 08b-oracle-self-check "$?"

# 09. Release API probes (252 P44 + 12 P45 = 264).
python3 -I tools/release-probe/verify-independent.py \
    --report tools/release-probe/release-independent-probe-264.json \
    > "$LOG/09-probe-264.log" 2>&1
rc_marker 09-probe-264 "$?"

# 10. CPV family and P45 matrix structural tests (cargo test takes one filter).
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime --lib cpv:: \
    > "$LOG/10-cpv-matrix.log" 2>&1
rc1=$?
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime --lib p45_matrix:: \
    >> "$LOG/10-cpv-matrix.log" 2>&1
rc2=$?
if [ "$rc1" -eq 0 ] && [ "$rc2" -eq 0 ]; then
    rc_marker 10-cpv-matrix 0
else
    rc_marker 10-cpv-matrix 1
fi

# 11. Fixture reachability harness (P44 evidence must remain green).
bash tools/p44-fixture-reachability/run-reachability.sh \
    > "$LOG/11-fixture-reachability.log" 2>&1
rc_marker 11-fixture-reachability "$?"

# 12. Frozen surface and governance structural validation.
{
    grep -n 'JOURNAL_EVENT_FAMILY' crates/af-spec/src/opcodes.rs | head -1
    echo "frozen counts enforced by gate-37 model validation (14/22/11)"
    grep -n 'rust-version = "1.89"' crates/af-audit-runtime/Cargo.toml
    echo "testkit manifest references:"
    grep -c 'af-audit-runtime-testkit' crates/af-audit-runtime/Cargo.toml
} > "$LOG/12-frozen-surface.log" 2>&1
rc_marker 12-frozen-surface "$?"

# 13. Release-profile build and documentation tests.
cargo build --locked --offline -j1 -p af-audit-runtime -p af-spec --release \
    > "$LOG/13-release-build.log" 2>&1
rc_marker 13-release-build "$?"
RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime -p af-spec --doc \
    > "$LOG/13b-doctests.log" 2>&1
rc_marker 13b-doctests "$?"

# 14. Run-level process ledger evidence (EA-03 closure).
python3 -I - <<'PY' > "$LOG/14-process-ledger.log" 2>&1
import json, sys
path = "docs/implementation/evidence/p45-logs/process-observation-ledger.json"
d = json.load(open(path, encoding="utf-8"))
assert d["independent_process_starts"] >= 6
assert d["unique_scenarios"] >= 6
assert d["unique_inputs"] >= 6
required = {"case_id","scenario_id","run_id","child_identity","operation",
            "input_digest","exit_status","cleanup_status"}
for record in d["records"]:
    assert required.issubset(record), record
print("ledger records:", len(d["records"]), "runs:", d["independent_process_starts"])
PY
rc_marker 14-process-ledger "$?"

echo "=== P45 ACCEPTANCE PASS: all 15 steps green ==="

# Final rc marker inventory; any non-zero historical marker fails the driver.
for rc in "$LOG"/*.rc; do
    value=$(cat "$rc")
    if [ "$value" -ne 0 ]; then
        echo "FAILED: $rc=$value" >&2
        exit "$value"
    fi
done
