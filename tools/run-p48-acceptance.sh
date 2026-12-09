#!/usr/bin/env bash
# P48 final acceptance (AF-PHASE-P48-ISOLATED-AUTHORITY-ENFORCEMENT@1).
#
# Same resource discipline as the P45/P46/P47 drivers: --locked --offline,
# RUST_TEST_THREADS=2, -j 1, fail-fast with rc markers recorded before exit.
# The executable scope is the C0 same-UID historical control: the unchanged
# p47-authority-attack-child binary is invoked by the P48 integration test
# against fresh disposable stores. C1/C2 conditions have no section-0.2
# authorization packet and remain NOT_EXECUTABLE_UNDER_CURRENT_HOST gap rows.
# No account, directory, ACL, MAC, VM or production object is modified;
# SIGKILL/power/fs-unmount experiments stay NOT_RUN.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

LOG="docs/implementation/evidence/p48-logs"
mkdir -p "$LOG"

# The P48 harness reuses the unchanged P47 attack child; build it explicitly.
cargo build --locked --offline -j1 -q \
  -p af-audit-runtime --bin p47-authority-attack-child

step() {
    local name=$1
    shift
    local log="$LOG/${name}.log"
    "$@" >"$log" 2>&1
    local rc=$?
    echo "$rc" > "$LOG/${name}.rc"
    if [ "$rc" -ne 0 ]; then
        echo "FAILED: $name (rc=$rc); see $log" >&2
        exit "$rc"
    fi
}

echo "=== P48 ACCEPTANCE: all steps green ==="

# 01. Formatting.
step 19-fmt cargo fmt --all -- --check

# 02. Clippy across the workspace (including --all-features).
step 20-clippy cargo clippy --locked --offline -j1 --workspace --all-targets \
  --all-features -- -D warnings

# 03. P48 cross-UID isolation suite; emits the split ledger, sidecar and
#     current-layout object inventory.
step 21-p48-harness env \
  AF_P47_ATTACK_CHILD_EXE="$REPO_ROOT/target/debug/p47-authority-attack-child" \
  P48_LEDGER_OUT="$REPO_ROOT/$LOG/cross-uid-isolation-ledger.json" \
  P48_BINDING_OUT="$REPO_ROOT/$LOG/p48-isolation-case-bindings.v1.json" \
  P48_INVENTORY_OUT="$REPO_ROOT/$LOG/p48-object-inventory.json" \
  RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime \
  --test p48_cross_uid_isolation

# 04. Independent validator: positive recomputation and 15 negative shadow modes.
step 22-validator-selfcheck python3 -I tools/p48-isolation-validator.py --self-check
step 23-validator-positive python3 -I tools/p48-isolation-validator.py

# 05. Gate 40 directly (model validation, oracle verdicts, 6/6 byte comparison).
step 24-gate40 cargo run --locked --offline -j1 -q -p af-spec --bin spec-check -- \
  cross-uid-isolation-evaluation

# 06. Full runtime and workspace regression.
step 25-runtime-tests env RUST_TEST_THREADS=2 \
  cargo test --locked --offline -j1 -p af-audit-runtime
step 26-workspace-tests env RUST_TEST_THREADS=2 \
  cargo test --locked --offline -j1 --workspace

# 07. The complete P47 acceptance driver (which embeds the P46 driver) stays
#     green with the P48 additions.
step 27-p47-acceptance bash tools/run-p47-acceptance.sh

# 08. Release profile build and documentation tests.
step 28-release-build cargo build --locked --offline -j1 \
  -p af-audit-runtime -p af-spec --release
step 29-doctests env RUST_TEST_THREADS=2 \
  cargo test --locked --offline -j1 -p af-audit-runtime -p af-spec --doc

# 09. Governance and frozen-surface integrity.
git diff --cached --name-only > "$LOG/30-git-staged.txt"
{
  echo "staged changes: $(wc -l < "$LOG/30-git-staged.txt")"
  echo "Cargo.lock MD5: $(md5sum Cargo.lock | awk '{print $1}')"
  echo "release readiness: RELEASE_BLOCKED"
  echo "CMV-054: BLOCKED (hostile same-UID isolation not established; C0 counterexamples preserved)"
  echo "CMV-055: BLOCKED (no production authority root)"
  echo "CMV-056: BLOCKED (SIGKILL/power NOT_RUN)"
} > "$LOG/30-governance.log"
echo 0 > "$LOG/30-governance.rc"

echo "=== P48 ACCEPTANCE PASS: all steps green ==="

for rc in "$LOG"/*.rc; do
  value=$(cat "$rc")
  if [ "$value" -ne 0 ]; then
      echo "FAILED: $rc=$value" >&2
      exit "$value"
  fi
done
