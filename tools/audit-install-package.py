#!/usr/bin/env python3
"""Verify a locally built AF-B21 `.6` install package.

Checks the embedded `agentflow-package.json` against every archive member:
resource paths, sizes and SHA-256 digests; the pinned package version,
revision and `bin/af-launch` bytes; the AF-B21 docs addendum; and that no
credential-like material is packaged. The `af-bridge` digest is reported but
not pinned, because it is rebuilt on the local host.

Usage (from the repository root):

    python3 -I tools/audit-install-package.py

Defaults:
    archive  build/agentflow-boundary-closure-6-install.tar.gz
    report   build/install-package-audit.json
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXPECTED_VERSION = "0.39.0-experimental.2-boundary-closure.6"
EXPECTED_REVISION = "AF-B21-Durable-Failure-Commit-Fix"
EXPECTED_LAUNCH_SHA256 = (
    "eac9f845d86640da1e435fb6ba3aa4011fa3373c951df5aa57822c52558cfbba"
)
SECRET_PATTERNS = [
    re.compile(r"access_token=(?!\[REDACTED\])[A-Za-z0-9_-]{8,}"),
    re.compile(r"Bearer\s+[A-Za-z0-9._-]{16,}"),
    re.compile(r"BEGIN [A-Z ]*PRIVATE KEY"),
    re.compile(r"\bsk-[A-Za-z0-9]{16,}"),
]


def resolve(value: str) -> Path:
    path = Path(value)
    return path if path.is_absolute() else ROOT / path


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--archive", default="build/agentflow-boundary-closure-6-install.tar.gz"
    )
    parser.add_argument("--report", default="build/install-package-audit.json")
    args = parser.parse_args()
    archive_path = resolve(args.archive)
    report_path = resolve(args.report)

    report = {"ok": False, "archive": str(archive_path), "failures": []}
    if not archive_path.is_file():
        raise SystemExit(f"archive missing: {archive_path}")
    report["archive_sha256"] = digest(archive_path.read_bytes())

    members: dict[str, bytes] = {}
    seen = set()
    with tarfile.open(archive_path, "r:gz") as archive:
        for member in archive.getmembers():
            name = member.name
            if name.startswith("./"):
                name = name[2:]
            if name in seen:
                report["failures"].append(f"duplicate member: {name}")
                continue
            seen.add(name)
            if not member.isfile():
                report["failures"].append(f"non-regular member: {name}")
                continue
            source = archive.extractfile(member)
            if source is None:
                report["failures"].append(f"unreadable member: {name}")
                continue
            members[name] = source.read()

    manifest = json.loads(members["agentflow-package.json"].decode("utf-8"))
    report["package_version"] = manifest.get("package_version")
    report["revision"] = manifest.get("revision")
    report["resources"] = len(manifest.get("resources", []))
    report["members"] = len(members)
    listed = {}
    for row in manifest.get("resources", []):
        path = row["path"]
        listed[path] = row
        data = members.get(path)
        if data is None:
            report["failures"].append(f"missing resource: {path}")
            continue
        if len(data) != row["bytes"]:
            report["failures"].append(f"bytes mismatch: {path}")
        if digest(data) != row["sha256"]:
            report["failures"].append(f"sha256 mismatch: {path}")
    extras = sorted(
        name for name in members if name != "agentflow-package.json" and name not in listed
    )
    if extras:
        report["failures"].append(f"unlisted members: {extras}")

    report["af_launch_sha256"] = digest(members["bin/af-launch"])
    report["af_bridge_sha256"] = digest(members["bin/af-bridge"])
    report["addendum_present"] = all(
        b"AF-B21-Durable-Failure-Commit-Fix" in members[name]
        for name in ("docs/快速入门.md", "docs/技术说明.md")
    )
    if not report["addendum_present"]:
        report["failures"].append("AF-B21 addendum missing from docs")

    hits = []
    for name, data in members.items():
        if name in ("bin/af-bridge", "bin/af-launch"):
            continue
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError:
            continue
        for pattern in SECRET_PATTERNS:
            for match in pattern.finditer(text):
                hits.append({"member": name, "match": match.group(0)[:40]})
    report["credential_hits"] = hits
    if hits:
        report["failures"].append("credential-like material found")

    if report["package_version"] != EXPECTED_VERSION:
        report["failures"].append(
            f"package_version: expected {EXPECTED_VERSION!r} got {report['package_version']!r}"
        )
    if report["revision"] != EXPECTED_REVISION:
        report["failures"].append(
            f"revision: expected {EXPECTED_REVISION!r} got {report['revision']!r}"
        )
    if report["resources"] != 51:
        report["failures"].append(f"resources: expected 51 got {report['resources']}")
    if report["members"] != 52:
        report["failures"].append(f"members: expected 52 got {report['members']}")
    if report["af_launch_sha256"] != EXPECTED_LAUNCH_SHA256:
        report["failures"].append(
            "af-launch bytes drifted from the pinned .5 baseline"
        )

    report["ok"] = not report["failures"]
    report_path.parent.mkdir(parents=True, exist_ok=True)
    report_path.write_text(
        json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0 if report["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
