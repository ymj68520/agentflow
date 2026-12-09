#!/usr/bin/env python3
"""P48-0 governed source content-hash inventory.

AF-PHASE-P48-ISOLATED-AUTHORITY-ENFORCEMENT@1, section 1.2: produce a
content-hash inventory over every source, tool, ledger, oracle, draft and
acceptance script in the P45->P47 evidence lineage, including untracked
working-tree files (Git HEAD alone cannot reconstruct the worktree).

Stdlib only; run with ``python3 -I``. The inventory is deterministic: files
are emitted in sorted POSIX order, hashed as raw bytes. Build output
(``target/``), Python caches and the P48 working directory itself are
excluded; a secret-pattern scan over the included text files records hits
but never prints secret material.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
from datetime import datetime, timezone

# Explicit governed include set: everything the P46/P47 evidence can depend
# on for reproduction, scoped narrowly enough to stay reviewable.
FILE_INCLUDES = [
    "Cargo.lock",
    "Cargo.toml",
    "crates/af-audit-runtime/Cargo.toml",
    "crates/af-spec/Cargo.toml",
    "tools/p45-oracle-provenance-addendum.py",
    "tools/mutation-linearization-evidence-oracle.py",
    "tools/p46-evidence-binding-validator.py",
    "tools/p47-authority-boundary-validator.py",
    "tools/run-p45-acceptance.sh",
    "tools/run-p46-acceptance.sh",
    "tools/run-p46-evidence-repair-checks.sh",
    "tools/run-p47-acceptance.sh",
    "tools/p48-isolation-validator.py",
    "tools/p48-source-content-manifest.py",
    "tools/run-p48-acceptance.sh",
    "docs/implementation/evidence/p46-oracle-execution-bindings.v2.json",
    "docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json",
    "docs/implementation/evidence/p46-evidence-repair-manifest.txt",
    "docs/implementation/evidence/p46-terminal-manifest.txt",
    "docs/implementation/evidence/p47-evidence-manifest.txt",
    "docs/implementation/P46-EVIDENCE-REPAIR-AUDIT.md",
    "docs/implementation/P47-FINAL-REPORT.md",
    "docs/implementation/P47-THREAT-AND-AUTHORITY-MODEL.md",
    "docs/implementation/P47-HOST-ISOLATION-CAPABILITY-AUDIT.md",
    "docs/implementation/P48-ISOLATION-RESULTS.md",
    "docs/implementation/P48-IDENTITY-OBJECT-OPERATION-MATRIX.md",
    "docs/implementation/P48-PERMISSION-GATE-RECORD.md",
]

DIR_INCLUDES = [
    "crates/af-audit-runtime/src",
    "crates/af-audit-runtime/tests",
    "crates/af-spec/src",
    "docs/implementation/evidence/p47-logs",
    "docs/implementation/evidence/p46-logs",
    "docs/implementation/evidence/p48-logs",
    "docs/implementation/drafts/runtime-authority-boundary-evaluation",
    "docs/implementation/drafts/runtime-mutation-linearization-evidence",
    "docs/implementation/drafts/runtime-cross-uid-isolation-evaluation",
]

EXCLUDE_DIR_NAMES = {"target", "__pycache__", ".git"}
EXCLUDE_SUFFIXES = {".pyc", ".pyo"}
# Self-referential inventory/snapshot outputs and transient markers cannot
# hash themselves; the snapshot archives everything else byte-for-byte.
EXCLUDE_BASENAMES = {
    "p48-source-content-manifest.v1.json",
    "p48-snapshot-filelist.txt",
    "p48-read-only-source-snapshot.tar.gz",
    "p48-read-only-source-snapshot.sha256",
    "p48-evidence-manifest.txt",
    "long-1.marker",
    "long-2.marker",
}
SECRET_PATTERNS = (
    "BEGIN RSA PRIVATE KEY",
    "BEGIN OPENSSH PRIVATE KEY",
    "BEGIN EC PRIVATE KEY",
    "BEGIN PGP PRIVATE KEY BLOCK",
    "aws_secret_access_key",
    "AWS_SECRET_ACCESS_KEY",
)
TEXT_SUFFIXES = {
    ".rs", ".toml", ".py", ".sh", ".json", ".md", ".txt", ".log", ".rc",
    ".yaml", ".yml", ".csv", ".jsonl",
}


def iter_governed_files(repo_root: str) -> list[str]:
    selected: set[str] = set()
    for rel in FILE_INCLUDES:
        path = os.path.join(repo_root, rel)
        if os.path.isfile(path):
            selected.add(rel)
        else:
            print(f"WARNING: included file missing: {rel}", file=sys.stderr)
    for rel_dir in DIR_INCLUDES:
        root = os.path.join(repo_root, rel_dir)
        if not os.path.isdir(root):
            print(f"WARNING: included directory missing: {rel_dir}", file=sys.stderr)
            continue
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames[:] = sorted(d for d in dirnames if d not in EXCLUDE_DIR_NAMES)
            for name in sorted(filenames):
                if os.path.splitext(name)[1] in EXCLUDE_SUFFIXES:
                    continue
                if name in EXCLUDE_BASENAMES:
                    continue
                abs_path = os.path.join(dirpath, name)
                selected.add(os.path.relpath(abs_path, repo_root))
    return sorted(selected)


def sha256_file(path: str) -> tuple[str, int]:
    digest = hashlib.sha256()
    size = 0
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
            size += len(chunk)
    return digest.hexdigest(), size


def secret_scan(repo_root: str, rel_paths: list[str]) -> list[dict[str, object]]:
    # The scanner itself defines the pattern constants; its own signature
    # list is not a secret exposure and is excluded like a detector rule file.
    scanner_self = "tools/p48-source-content-manifest.py"
    hits: list[dict[str, object]] = []
    for rel in rel_paths:
        if rel == scanner_self or os.path.splitext(rel)[1] not in TEXT_SUFFIXES:
            continue
        path = os.path.join(repo_root, rel)
        try:
            with open(path, "r", encoding="utf-8", errors="replace") as handle:
                for lineno, line in enumerate(handle, start=1):
                    for pattern in SECRET_PATTERNS:
                        if pattern in line:
                            hits.append(
                                {
                                    "file": rel,
                                    "line": lineno,
                                    "pattern": pattern,
                                }
                            )
        except OSError:
            continue
    return hits


def build_manifest(repo_root: str) -> dict[str, object]:
    rel_paths = iter_governed_files(repo_root)
    rows = []
    section_counts: dict[str, int] = {}
    for rel in rel_paths:
        digest, size = sha256_file(os.path.join(repo_root, rel))
        section = rel.split("/", 2)[0] if rel.count("/") else "root"
        if rel.startswith("docs/implementation/evidence/"):
            section = "evidence"
        elif rel.startswith("docs/implementation/drafts/"):
            section = "drafts"
        elif rel.startswith("docs/"):
            section = "docs"
        section_counts[section] = section_counts.get(section, 0) + 1
        rows.append({"path": rel, "sha256": digest, "size_bytes": size, "section": section})
    aggregate = hashlib.sha256(
        "".join(f"{row['sha256']}  {row['path']}\n" for row in rows).encode("utf-8")
    ).hexdigest()
    return {
        "schema": "p48-source-content-manifest-v1",
        "generated_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "repo_root_note": "paths are repo-relative; raw-byte sha256; sorted POSIX order",
        "exclusions": sorted(EXCLUDE_DIR_NAMES)
        + sorted(EXCLUDE_SUFFIXES)
        + sorted(EXCLUDE_BASENAMES),
        "file_count": len(rows),
        "section_counts": dict(sorted(section_counts.items())),
        "aggregate_sha256": aggregate,
        "secret_scan_hits": secret_scan(repo_root, rel_paths),
        "files": rows,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--repo-root",
        default=os.getcwd(),
        help="repository root (defaults to current directory)",
    )
    parser.add_argument(
        "--emit-file-list",
        help="write the governed repo-relative file list (newline separated) "
        "for snapshot archival",
    )
    parser.add_argument("--output", help="write manifest JSON here instead of stdout")
    args = parser.parse_args()

    repo_root = os.path.abspath(args.repo_root)
    manifest = build_manifest(repo_root)
    rendered = json.dumps(manifest, indent=2, sort_keys=False) + "\n"
    if args.output:
        with open(args.output, "w", encoding="utf-8") as handle:
            handle.write(rendered)
    else:
        sys.stdout.write(rendered)
    if args.emit_file_list:
        with open(args.emit_file_list, "w", encoding="utf-8") as handle:
            for row in manifest["files"]:
                handle.write(row["path"] + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
