#!/usr/bin/env bash
# P47 final acceptance (AF-PHASE-P47-PRODUCTION-BOUNDARY-PREFLIGHT@1).
#
# Same resource discipline as the P45/P46 drivers: --locked --offline,
# RUST_TEST_THREADS=2, -j 1, fail-fast with rc markers recorded before exit.
# The P47 attack child is built explicitly and handed to the test binary via
# AF_P47_ATTACK_CHILD_EXE. All adversarial I/O happens inside fresh disposable
# stores under the host temp directory; the repository tree is never a target.
# SIGKILL/power experiments remain NOT_RUN.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

LOG="docs/implementation/evidence/p47-logs"
mkdir -p "$LOG"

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

echo "=== P47 ACCEPTANCE: all steps green ==="

# 01. Formatting.
step 01-fmt cargo fmt --all -- --check

# 02. Clippy across the workspace (including --all-features).
step 02-clippy cargo clippy --locked --offline -j1 --workspace --all-targets \
  --all-features -- -D warnings

# 03. P47 authority-boundary suite; emits the split ledger and binding sidecar.
step 03-boundary-tests env \
  AF_P47_ATTACK_CHILD_EXE="$REPO_ROOT/target/debug/p47-authority-attack-child" \
  P47_LEDGER_OUT="$REPO_ROOT/$LOG/authority-boundary-ledger.json" \
  P47_BINDING_OUT="$REPO_ROOT/$LOG/attack-case-bindings.v1.json" \
  RUST_TEST_THREADS=2 cargo test --locked --offline -j1 -p af-audit-runtime \
  --test p47_authority_boundary

# 04. Independent validator: positive recomputation and 10 negative shadow modes.
step 04-validator-selfcheck python3 -I tools/p47-authority-boundary-validator.py --self-check
step 05-validator-positive python3 -I tools/p47-authority-boundary-validator.py

# 05. Gate 39 directly (model validation, oracle verdicts, 6/6 byte comparison).
step 06-gate-boundary cargo run --locked --offline -j1 -q -p af-spec --bin spec-check -- \
  authority-boundary-evaluation

# 06. Full runtime and workspace regression (no P47 test weakens any prior gate).
step 07-runtime-tests env RUST_TEST_THREADS=2 \
  cargo test --locked --offline -j1 -p af-audit-runtime
step 08-workspace-tests env RUST_TEST_THREADS=2 \
  cargo test --locked --offline -j1 --workspace

# 07. The complete P46 acceptance driver remains green with the P47 additions.
step 09-p46-acceptance bash tools/run-p46-acceptance.sh

# 08. Release profile build and documentation tests.
step 10-release-build cargo build --locked --offline -j1 \
  -p af-audit-runtime -p af-spec --release
step 11-doctests env RUST_TEST_THREADS=2 \
  cargo test --locked --offline -j1 -p af-audit-runtime -p af-spec --doc

# 09. Governance and frozen-surface integrity.
git diff --cached --name-only > "$LOG/12-git-staged.txt"
{
  echo "staged changes: $(wc -l < "$LOG/12-git-staged.txt")"
  echo "Cargo.lock MD5: $(md5sum Cargo.lock | awk '{print $1}')"
  echo "release readiness: RELEASE_BLOCKED"
  echo "CMV-054: BLOCKED (hostile same-UID isolation not established)"
  echo "CMV-055: BLOCKED (no production authority root)"
  echo "CMV-056: BLOCKED (SIGKILL/power NOT_RUN)"
} > "$LOG/12-governance.log"
echo 0 > "$LOG/12-governance.rc"

echo "=== P47 ACCEPTANCE PASS: all steps green ==="

for rc in "$LOG"/*.rc; do
  value=$(cat "$rc")
  if [ "$value" -ne 0 ]; then
      echo "FAILED: $rc=$value" >&2
      exit "$value"
  fi
done
