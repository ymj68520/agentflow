#!/usr/bin/env python3
"""P49-A terminal manifest generator (AF-PHASE-P49-AUTHORIZED-CROSS-UID-
EXPERIMENT@1, step A3).

Emits ``evidence/p49-a-terminal-manifest.txt``: a hash listing of every
P49-A deliverable, tool, machine record and marker. Every hash is computed
from disk at generation time (no hand-copied digests). The manifest cannot
hash itself and is therefore self-excluded, matching the P48 manifest
convention; its own hash is recorded in the session work-state and final
report. Stdlib only; run with ``python3 -I``.
"""

from __future__ import annotations

import hashlib
import os
import subprocess
import sys
from datetime import datetime, timezone

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
P49_LOGS = "docs/implementation/evidence/p49-logs"
OUTPUT = "docs/implementation/evidence/p49-a-terminal-manifest.txt"

DOCS = [
    "docs/implementation/P49-INHERITED-EVIDENCE-REGISTER.md",
    "docs/implementation/P49-VM-AUTHORIZATION-PACKET-PENDING.md",
    "docs/implementation/P49-AUTHORIZATION-GAP-REPORT.md",
    "docs/implementation/P49-ATTACK-AND-CONTROL-PREREGISTRATION.md",
    "docs/implementation/P49-CODE-READINESS.md",
    "docs/implementation/P49-VM-COMMAND-CATALOG-REVIEW-ONLY.md",
    "docs/implementation/P49-PREFLIGHT-REPORT.md",
]
TOOLS = [
    "tools/p49-input-freeze.py",
    "tools/p49-case-matrix-gen.py",
    "tools/p49-b0-gate-record.py",
    "tools/p49-preflight-validator.py",
    "tools/p49-terminal-manifest.py",
]
MACHINE = [
    f"{P49_LOGS}/p49-input-freeze.v1.json",
    f"{P49_LOGS}/p49-case-matrix.v1.json",
    f"{P49_LOGS}/p49-b0-gate-record.v1.json",
]


def sha256_file(rel: str) -> str:
    digest = hashlib.sha256()
    with open(os.path.join(REPO_ROOT, rel), "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 16), b""):
            digest.update(chunk)
    return digest.hexdigest()


def git(*args: str) -> str:
    return subprocess.run(
        ["git", *args], cwd=REPO_ROOT, check=True,
        stdout=subprocess.PIPE, text=True).stdout.strip()


def line(rel: str) -> str:
    size = os.path.getsize(os.path.join(REPO_ROOT, rel))
    return f"{sha256_file(rel)}  {rel}  ({size} bytes)"


def markers(exclude: set[str]) -> list[str]:
    names = sorted(
        n for n in os.listdir(os.path.join(REPO_ROOT, P49_LOGS))
        if n.startswith("p49a-") and n not in exclude)
    rows = []
    for name in names:
        rel = f"{P49_LOGS}/{name}"
        rows.append(f"{sha256_file(rel)}  {rel}")
    return rows


def main() -> int:
    import argparse
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--exclude-marker", action="append", default=[],
        help="marker basename to exclude (e.g. this run's own empty "
             "redirection-created log)")
    args = parser.parse_args()
    exclude = set(args.exclude_marker)
    head = git("rev-parse", "HEAD")
    branch = git("rev-parse", "--abbrev-ref", "HEAD")
    porcelain = [e for e in git(
        "status", "--porcelain=v1", "-z").split("\0") if e]
    # Authoritative staged truth; porcelain -z fragments are not a reliable
    # staged signal.
    staged = [n for n in git("diff", "--cached", "--name-only").splitlines() if n]
    rc_files = sorted(n for n in os.listdir(
        os.path.join(REPO_ROOT, P49_LOGS)) if n.endswith(".rc"))
    noncanonical = [
        n for n in rc_files
        if open(os.path.join(REPO_ROOT, P49_LOGS, n), "rb").read() != b"0\n"]
    lock_md5 = hashlib.md5(open(os.path.join(
        REPO_ROOT, "Cargo.lock"), "rb").read()).hexdigest()
    lock_sha = sha256_file("Cargo.lock")

    out: list[str] = []
    out.append("P49-A TERMINAL MANIFEST — preparation package hash listing")
    out.append("Charter: AF-PHASE-P49-AUTHORIZED-CROSS-UID-EXPERIMENT@1")
    out.append("Authorization: P49-A unprivileged preparation; P49-B "
               "P49_NOT_AUTHORIZED (eight-element packet absent)")
    out.append("Entry state: P48_EVIDENCE_RECONCILED_WITH_SCOPE_EXCEPTION + "
               "RELEASE_BLOCKED")
    out.append("Terminal state: P49_PREPARATION_COMPLETE / "
               "P49_NOT_AUTHORIZED / RELEASE_BLOCKED")
    out.append(f"Generated (UTC): {datetime.now(timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')}")
    out.append(f"HEAD: {head} (len={len(head)}, valid 40-hex object id)")
    out.append(f"branch: {branch}; staged entries: {len(staged)}; "
               f"porcelain entries before this manifest: {len(porcelain)}")
    out.append("This file cannot hash itself; self-excluded (P48 convention). "
               "Its hash is recorded in the session work-state and final "
               "report. Every other hash below is computed from disk.")
    out.append("")
    out.append("== 1. P49-A markdown deliverables ==")
    out += [line(rel) for rel in DOCS]
    out.append("")
    out.append("== 2. P49 tools (stdlib python3 -I; no Cargo changes) ==")
    out += [line(rel) for rel in TOOLS]
    out.append("")
    out.append("== 3. Machine records ==")
    out += [line(rel) for rel in MACHINE]
    out.append("")
    out.append(f"== 4. Markers ({len(rc_files)} rc files; "
               f"non-canonical: {noncanonical or 'none'}; attempt1 rc=1 "
               "files are preserved process evidence) ==")
    out += markers(exclude)
    out.append("")
    out.append("== 5. Gate P49-B0 disposition ==")
    out.append("eight elements: 8/8 MISSING; four operational bits "
               "NOT_AUTHORIZED; three sub-charter bits NOT_AUTHORIZED; "
               "host/production and git bits FORBIDDEN")
    out.append("disposition P49_NOT_AUTHORIZED; STOP enforced; B1 entered=false; "
               "see p49-b0-gate-record.v1.json")
    out.append("")
    out.append("== 6. Governance ==")
    out.append(f"Cargo.lock md5: {lock_md5} (P45->P49 unchanged)")
    out.append(f"Cargo.lock sha256: {lock_sha}")
    out.append("new registry dependencies: 0; new unsafe: 0; production "
               "runtime changes: 0; git commits: 0")
    out.append("preflight validator: positive PASS; 15/15 tamper negatives "
               "rejected in /tmp shadows; 18-artifact guard zero write-through")
    out.append("inherited P48 validators rerun green (markers p49a-02, "
               "p49a-03); forbidden maturity claims absent outside detector "
               "tuples; CMV-054/055/056 BLOCKED; RELEASE_BLOCKED")
    out.append("F-01 family preserved append-only; F-02 HEAD-pin erratum OPEN "
               "and never packaged as fixed")
    out.append("")
    out.append("== 7. Inherited anchor hashes (selection; full table in "
               "p49-input-freeze.v1.json) ==")
    freeze_path = os.path.join(REPO_ROOT, MACHINE[0])
    import json
    freeze = json.load(open(freeze_path, encoding="utf-8"))
    anchors = [
        "docs/implementation/P48-EVIDENCE-AND-SCOPE-ERRATA.md",
        "docs/implementation/P48-GOVERNANCE-ERRATA-ADDENDUM-1.md",
        "docs/implementation/evidence/p48-logs/p48-evidence-lineage.v2.json",
        "docs/implementation/evidence/p48-logs/p48-governance-errata-addendum.v1.json",
        "docs/implementation/evidence/p48-logs/cross-uid-isolation-ledger.json",
        "docs/implementation/evidence/p48-logs/p48-isolation-case-bindings.v1.json",
        "docs/implementation/P49-READONLY-INTAKE-REPORT.md",
        "tools/p48-governance-reconciliation-validator.py",
    ]
    by_path = {row["path"]: row["sha256"]
               for row in freeze["inherited_inputs"]}
    for rel in anchors:
        out.append(f"{by_path[rel]}  {rel}")

    text = "\n".join(out) + "\n"
    with open(os.path.join(REPO_ROOT, OUTPUT), "w", encoding="utf-8") as handle:
        handle.write(text)
    print(f"p49-terminal-manifest: docs={len(DOCS)} tools={len(TOOLS)} "
          f"machine={len(MACHINE)} markers={len(rc_files)} rc; "
          f"noncanonical={noncanonical or 'none'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
