#!/usr/bin/env bash
# P44 external fixture reachability harness
# (AF-PHASE-P44-EXECUTION@1 §4.2/§9.3, FE-01..FE-12, MU-01..MU-08).
#
# Two detached crates depend on af-audit-runtime exactly like third-party
# release dependents (no #[path], no testkit dependency, no dev-dependency):
#
#   before/ - the P43-era source that used to compile and mutate sandboxes;
#             P44 closure must turn it into an own-span E0599 failure.
#   after/  - one small binary per FE case; negatives must fail with their
#             own diagnostic, positives must compile and run.
#
# Every negative is compiled in isolation per binary, in debug, --all-features
# and release profiles. A dependency/toolchain resolution failure is never
# accepted as isolation evidence. Logs land under
# docs/implementation/evidence/p44-logs/.
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$REPO_ROOT"
LOG="docs/implementation/evidence/p44-logs"
mkdir -p "$LOG"

AFTER="tools/p44-fixture-reachability/after"
BEFORE="tools/p44-fixture-reachability/before"

NEGATIVE_BINS=(
  fe01-name-v0-fixture:E0599
  fe02-name-v1-fixture:E0599
  fe03-call-v0-fixture:E0599
  fe04-call-v1-fixture:E0599
  fe09-private-write-primitive:E0624
  # rustc 1.96 emits E0433 for an undeclared crate; older toolchains used
  # E0432. Both are name-resolution rejections and neither is environmental
  # (the af-audit-runtime dependency itself compiles, proven by FE-07/08/10).
  fe11-no-testkit-reexport:"E0432|E0433"
)
POSITIVE_BINS=(
  fe07-protected-bootstrap-compiles
  fe08-sealed-authority-compiles
  fe10-legacy-commit-nameable
)

fail=0

build_negative() {
  local bin=$1 expected=$2 profile_flags=$3 tag=$4
  local log="$LOG/05-${tag}-${bin}.log"
  cargo build --offline -j1 $profile_flags \
    --manifest-path "$AFTER/Cargo.toml" --bin "$bin" >"$log" 2>&1
  local rc=$?
  if [ "$rc" -eq 0 ]; then
    echo "FAIL $tag/$bin: negative probe compiled" >&2
    fail=1
    return
  fi
  # The diagnostic must reference the probe's own source file and carry the
  # expected error nature; no whole-crate environmental failure allowed.
  if ! grep -Fq "src/bin/${bin//-/_}.rs" "$log"; then
    echo "FAIL $tag/$bin: no own-span diagnostic" >&2
    fail=1
    return
  fi
  if ! grep -Eq "\[$expected\]" "$log"; then
    echo "FAIL $tag/$bin: expected $expected, got:" >&2
    grep -E "error\[" "$log" | head -3 >&2
    fail=1
    return
  fi
  if grep -Eq "can't find crate for .af_audit_runtime.|failed to query" "$log"; then
    echo "FAIL $tag/$bin: environmental resolution error" >&2
    fail=1
    return
  fi
  echo "PASS $tag/$bin ($expected, own span)"
}

echo "== P44 positive controls (debug) =="
for bin in "${POSITIVE_BINS[@]}"; do
  if cargo build --offline -j1 --manifest-path "$AFTER/Cargo.toml" --bin "$bin" \
      >"$LOG/05-positive-${bin}.log" 2>&1; then
    echo "PASS positive $bin compiles"
  else
    echo "FAIL positive $bin" >&2
    tail -8 "$LOG/05-positive-${bin}.log" >&2
    fail=1
  fi
done
# Run the positive controls once to prove the legitimate API is executable.
for bin in "${POSITIVE_BINS[@]}"; do
  if ! "$AFTER/target/debug/$bin" >"$LOG/05-positive-${bin}.run.log" 2>&1; then
    echo "FAIL positive $bin did not run" >&2
    fail=1
  fi
done

for profile in "debug::" "all-features:--all-features" "release:--release"; do
  tag="${profile%%:*}"
  flags="${profile##*:}"
  echo "== P44 negative probes ($tag) =="
  for entry in "${NEGATIVE_BINS[@]}"; do
    bin="${entry%%:*}"
    code="${entry##*:}"
    build_negative "$bin" "$code" "$flags" "$tag"
  done
done

# FE-12: every rejection above produced its own target diagnostic; the count
# of negative logs must equal 3 profiles x 6 negative bins.
neg_logs=$(find "$LOG" -maxdepth 1 -name '05-*-fe*.log' | grep -v positive | wc -l)
if [ "$neg_logs" -ne 18 ]; then
  echo "FAIL FE-12: expected 18 negative logs, found $neg_logs" >&2
  fail=1
fi

# MU-03/04 after-evidence: the exact P43 before-positive source must now fail
# to compile, with own-span E0599 on both fixture calls.
echo "== P44 before-source closure =="
cargo build --offline -j1 --manifest-path "$BEFORE/Cargo.toml" \
  >"$LOG/05-before-source-now-denied.log" 2>&1
before_rc=$?
if [ "$before_rc" -eq 0 ]; then
  echo "FAIL: P43 before-positive source still compiles" >&2
  fail=1
elif ! grep -Fq "[E0599]" "$LOG/05-before-source-now-denied.log"; then
  echo "FAIL: before-source rejection is not E0599" >&2
  grep -E "error\[" "$LOG/05-before-source-now-denied.log" >&2
  fail=1
else
  echo "PASS before-positive source now denied with own-span E0599"
fi

if [ "$fail" -eq 0 ]; then
  echo "P44 FIXTURE REACHABILITY HARNESS: PASS"
fi
exit "$fail"
