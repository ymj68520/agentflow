#!/usr/bin/env python3
"""Reproducible workspace content manifest and aggregate MD5 (P24).

Earlier phases quoted an aggregate MD5 in delivery messages, but no
checked-in artifact recorded the exact algorithm that produced it. From
P24 onward this script is the single documented method.

The manifest covers exactly the ``git status --porcelain -uall`` path set
(tracked-modified plus untracked files, untracked directories expanded),
excluding any ``target/`` build output at every level. Each line is
``<md5>  <status>  <path>`` sorted by path. The aggregate MD5 is the MD5
of the complete manifest text, so identical content on two machines yields
an identical aggregate even when neither machine has the other's files.

Scope: stdlib only; read-only; never invokes a mutating git command.

Run from the repository root:
    python3 tools/workspace-manifest-md5.py
    python3 tools/workspace-manifest-md5.py --manifest /tmp/manifest.txt
"""

import argparse
import hashlib
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GENERATOR = "tools/workspace-manifest-md5.py"


def porcelain_entries():
    """Return (status, path) pairs from NUL-separated porcelain v1 output."""
    proc = subprocess.run(
        [
            "git",
            "-C",
            str(ROOT),
            "status",
            "--porcelain=v1",
            "-uall",
            "-z",
        ],
        check=True,
        capture_output=True,
    )
    entries = []
    for record in proc.stdout.split(b"\0"):
        if not record:
            continue
        # Porcelain v1: two status bytes, one space, then the path.
        status = record[:2].decode("ascii")
        path = record[3:].decode("utf-8")
        entries.append((status, path))
    return entries


def is_target_path(path):
    parts = path.split("/")
    return parts and parts[0] == "target"


def build_manifest():
    lines = []
    tracked_modified = 0
    untracked = 0
    for status, path in sorted(porcelain_entries(), key=lambda item: item[1]):
        if is_target_path(path):
            continue
        if status == "??":
            untracked += 1
        else:
            tracked_modified += 1
        digest = hashlib.md5()
        with (ROOT / path).open("rb") as handle:
            for chunk in iter(lambda: handle.read(1 << 20), b""):
                digest.update(chunk)
        lines.append(f"{digest.hexdigest()}  {status}  {path}")
    manifest_text = "\n".join(lines) + ("\n" if lines else "")
    aggregate = hashlib.md5(manifest_text.encode("utf-8")).hexdigest()
    return {
        "generator": GENERATOR,
        "aggregate_md5": aggregate,
        "total_paths": len(lines),
        "tracked_modified": tracked_modified,
        "untracked": untracked,
        "manifest_text": manifest_text,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--manifest",
        help="optional path to write the full per-file manifest",
    )
    args = parser.parse_args()
    result = build_manifest()
    if args.manifest:
        Path(args.manifest).write_text(result["manifest_text"], encoding="utf-8")
    print(f"generator: {result['generator']}")
    print(f"aggregate_md5: {result['aggregate_md5']}")
    print(f"total_paths: {result['total_paths']}")
    print(f"tracked_modified: {result['tracked_modified']}")
    print(f"untracked: {result['untracked']}")


if __name__ == "__main__":
    main()
