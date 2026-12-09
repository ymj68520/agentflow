#!/usr/bin/env python3
"""Bind an interactive-runtime evidence generation to the actual worktree.

Stdlib only, deterministic, no clock. Computes a source-tree identity over
the exact files the interactive runtime added or changed, binds the process
evidence ledger and the recorded test totals, and writes a local generation
manifest. This is *not* an ``eev-gen-*`` evidence-epoch publication: the
formal 272-case epoch machinery and its oracle are untouched.
"""

from __future__ import annotations

import hashlib
import json
import os
import sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT_DIR = os.path.join(
    REPO, "docs/implementation/interactive-runtime/generation"
)

SOURCE_ROOTS = [
    "crates/af-composition/src",
    "crates/af-composition/tests",
    "crates/af-composition/examples",
    "crates/af-composition/editor",
]
EXTRA_FILES = [
    "tools/run-interactive-runtime-evidence.sh",
    "tools/publish-interactive-runtime-generation.py",
]
PROCESS_LEDGER = (
    "docs/implementation/interactive-runtime/process-evidence/"
    "process-launches.jsonl"
)
PROCESS_MANIFEST = (
    "docs/implementation/interactive-runtime/process-evidence/"
    "process-evidence-manifest.json"
)


def sha256_file(path: str) -> str:
    with open(path, "rb") as handle:
        return hashlib.sha256(handle.read()).hexdigest()


def source_tree_identity() -> tuple[str, list[dict]]:
    entries: list[dict] = []
    for root in SOURCE_ROOTS:
        absolute = os.path.join(REPO, root)
        for current, _, files in os.walk(absolute):
            for name in sorted(files):
                if name.endswith((".json", ".rs", ".js", ".mjs", ".html", ".css", ".md")):
                    path = os.path.relpath(os.path.join(current, name), REPO)
                    entries.append(
                        {"path": path, "sha256": sha256_file(os.path.join(REPO, path))}
                    )
    for path in EXTRA_FILES:
        entries.append(
            {"path": path, "sha256": sha256_file(os.path.join(REPO, path))}
        )
    entries.sort(key=lambda item: item["path"])
    material = "".join(f"{item['path']}:{item['sha256']}\n" for item in entries)
    identity = hashlib.sha256(material.encode("utf-8")).hexdigest()
    return identity, entries


def main() -> int:
    test_totals_path = sys.argv[1] if len(sys.argv) > 1 else None
    test_totals = {}
    if test_totals_path:
        with open(test_totals_path, encoding="utf-8") as handle:
            test_totals = json.load(handle)

    identity, entries = source_tree_identity()
    ledger_path = os.path.join(REPO, PROCESS_LEDGER)
    manifest_path = os.path.join(REPO, PROCESS_MANIFEST)
    ledger = []
    if os.path.exists(ledger_path):
        with open(ledger_path, encoding="utf-8") as handle:
            ledger = [json.loads(line) for line in handle if line.strip()]
    process_manifest = {}
    if os.path.exists(manifest_path):
        with open(manifest_path, encoding="utf-8") as handle:
            process_manifest = json.load(handle)

    os.makedirs(OUT_DIR, exist_ok=True)
    generation = {
        "generation_id": "eev-gen-interactive-runtime-0001",
        "schema": "agentflow.interactive-runtime-generation-v1",
        "status": "local_experimental_generation",
        "source_tree_identity": identity,
        "source_file_count": len(entries),
        "process_evidence_os_launches": process_manifest.get(
            "os_process_launches", len(ledger)
        ),
        "process_evidence_http_exchanges": process_manifest.get(
            "http_exchanges", 0
        ),
        "process_evidence_assertions": process_manifest.get("assertions", 0),
        "process_ledger_entries": len(ledger),
        "test_totals": test_totals,
        "frozen_surfaces": {
            "opcodes": 13,
            "journal_events": 22,
            "runtime_commands": 11,
            "hash_domains": 14,
        },
        "non_claims": [
            "not an eev-gen evidence-epoch publication",
            "no cross-process checkpoint restore; stores stay in-process",
            "no production provider, shell entry point or external dependency",
            "release readiness remains RELEASE_BLOCKED",
        ],
    }
    with open(os.path.join(OUT_DIR, "generation.json"), "w", encoding="utf-8") as handle:
        json.dump(generation, handle, indent=2)
        handle.write("\n")
    with open(os.path.join(OUT_DIR, "source-manifest.json"), "w", encoding="utf-8") as handle:
        json.dump({"identity": identity, "files": entries}, handle, indent=2)
        handle.write("\n")
    print(json.dumps({"generation": generation["generation_id"],
                      "source_tree_identity": identity,
                      "source_file_count": len(entries)}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
