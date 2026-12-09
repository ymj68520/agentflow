#!/usr/bin/env bash
# AF-PHASE-P46-EVIDENCE-REPAIR@1 step 09 body.
#
# Runs the independent oracle (with its 28 tamper categories and the v2
# execution-binding sidecar) and the standalone evidence-binding validator
# (positive recomputation plus 14 negative fail-closed modes). Stdlib-only
# Python via `python3 -I`; every artifact path is repo-relative.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

ORACLE_REPORT="docs/implementation/drafts/runtime-mutation-linearization-evidence/mutation-linearization-oracle.json"

python3 -I tools/mutation-linearization-evidence-oracle.py \
  --self-check \
  --report "$ORACLE_REPORT"

# Negative modes run in shadow temp trees and must never write through; the
# validator hashes the guarded artifacts before/after to prove that.
python3 -I tools/p46-evidence-binding-validator.py --self-check
python3 -I tools/p46-evidence-binding-validator.py
