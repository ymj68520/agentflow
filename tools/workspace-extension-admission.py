#!/usr/bin/env python3
"""Workspace extension admission checker.

Stdlib only. Run with ``python3 -I``. Historical pins are not rewritten.
``Cargo.lock`` is still checked: the historical generation uses the archived
lock, and the current generation uses the live lock. ``--self-check`` requires
each negative mode to fail closed.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EVIDENCE = os.path.join(REPO, "docs/implementation/evidence/evidence-epoch-logs")
ADMISSION = os.path.join(EVIDENCE, "workspace-extension-admission.json")
HISTORICAL = "eev-gen-final0001"
CURRENT = "eev-gen-workspace0019"
LOCK_PIN = "5568b37d835cff1263c592dbc408d3ab812f03d618f78cb61be3749687362b09"
NEGATIVES = (
    "unauthorized-lockfile",
    "old-sidecar-mix",
    "mixed-generation",
    "third-party-dependency",
    "manifest-tamper",
    "source-tree-drift",
)


class Reject(Exception):
    def __init__(self, code: str, detail: str) -> None:
        super().__init__(f"{code}: {detail}")
        self.code = code


def sha256_file(path: str) -> str:
    with open(path, "rb") as handle:
        return hashlib.sha256(handle.read()).hexdigest()


def packages(text: str) -> dict[str, str]:
    blocks: dict[str, str] = {}
    lines = text.splitlines()
    index = 0
    while index < len(lines):
        if lines[index].strip() != "[[package]]":
            index += 1
            continue
        start = index
        index += 1
        while index < len(lines) and lines[index].strip() != "[[package]]":
            index += 1
        block = "\n".join(lines[start:index])
        name = next(
            line.split("=", 1)[1].strip().strip('"')
            for line in block.splitlines()
            if line.startswith("name = ")
        )
        blocks[name] = block
    return blocks


def check(evidence: str, repo: str) -> None:
    admission_path = os.path.join(evidence, "workspace-extension-admission.json")
    with open(admission_path, encoding="utf-8") as handle:
        admission = json.load(handle)
    if admission.get("schema") != "workspace-extension-admission-v1":
        raise Reject("schema", "admission schema")
    if admission.get("historical_generation") != HISTORICAL or admission.get("current_generation") != CURRENT:
        raise Reject("mixed-generation", "generation ids are not the admitted pair")
    if admission.get("release_readiness") != "RELEASE_BLOCKED":
        raise Reject("release", "release readiness opened")
    pins = json.load(open(os.path.join(evidence, "historical-pins.json"), encoding="utf-8"))
    if pins["files"]["Cargo.lock"] != LOCK_PIN:
        raise Reject("historical-rewrite", "historical pin was replaced")
    for item in admission["extensions"]:
        archive = os.path.join(evidence, item["archive"])
        digest = sha256_file(archive)
        if digest != item["historical_sha256"]:
            raise Reject("archive", f"{item['path']} archive hash")
        if item["path"] == "Cargo.lock" and digest != pins["files"]["Cargo.lock"]:
            raise Reject("unauthorized-lockfile", "archive does not match the historical pin")
    historical = packages(open(os.path.join(evidence, "archives/eev-gen-final0001/Cargo.lock"), encoding="utf-8").read())
    current = packages(open(os.path.join(repo, "Cargo.lock"), encoding="utf-8").read())
    added = sorted(set(current) - set(historical))
    if added != ["af-composition"]:
        raise Reject("unauthorized-lockfile", f"package delta {added}")
    for name, block in historical.items():
        if current.get(name) != block:
            raise Reject("third-party-dependency", name)
    if "registry+" in current["af-composition"]:
        raise Reject("third-party-dependency", "af-composition registry source")
    published = os.path.join(evidence, "runs", f"{CURRENT}.published")
    if not os.path.isdir(published):
        raise Reject("missing-generation", "current generation is absent")
    manifest = json.load(open(os.path.join(published, "manifest.json"), encoding="utf-8"))
    generation = json.load(open(os.path.join(published, "generation.json"), encoding="utf-8"))
    sidecar = json.load(open(os.path.join(published, "sidecar.json"), encoding="utf-8"))
    if manifest.get("evidence_generation_id") != CURRENT or generation.get("evidence_generation_id") != CURRENT:
        raise Reject("mixed-generation", "current generation id drifted")
    if sidecar.get("evidence_generation_id") != CURRENT:
        raise Reject("old-sidecar-mix", "sidecar generation does not match")
    if HISTORICAL in json.dumps(sidecar):
        raise Reject("old-sidecar-mix", "historical generation id leaked into the sidecar")
    body = open(os.path.join(published, "input-manifest.json"), encoding="utf-8").read()
    if hashlib.sha256(body.encode("utf-8")).hexdigest() != manifest.get("input_manifest_digest"):
        raise Reject("manifest-tamper", "input manifest digest")
    lines = []
    for line in body.splitlines():
        path = line.split("\t", 1)[0]
        data = open(os.path.join(repo, path), "rb").read()
        lines.append(f"{path}\t{hashlib.sha256(data).hexdigest()}\t{len(data)}")
    lines.sort()
    identity = hashlib.sha256("\n".join(lines).encode("utf-8")).hexdigest()
    if identity != generation.get("source_tree_identity"):
        raise Reject("source-tree-drift", "live inputs do not match the current generation")
    required = (
        "Cargo.lock",
        "crates/af-composition/src/lib.rs",
        "crates/af-composition/tests/semantics_closure.rs",
        "crates/af-compiler/src/plan.rs",
        "crates/af-spec/src/bin/spec-check.rs",
        "crates/af-reference-interpreter/src/reducer.rs",
        "crates/af-durability/src/recovery.rs",
    )
    covered = {line.split("\t", 1)[0] for line in body.splitlines()}
    for path in required:
        if path not in covered:
            raise Reject("coverage", f"omitted {path}")


def self_check() -> None:
    with tempfile.TemporaryDirectory(prefix="af-extension-") as temp:
        evidence = os.path.join(temp, "evidence")
        repo = os.path.join(temp, "repo")
        shutil.copytree(EVIDENCE, evidence, symlinks=False)
        os.makedirs(repo, exist_ok=True)
        shutil.copy(os.path.join(REPO, "Cargo.lock"), os.path.join(repo, "Cargo.lock"))
        published = os.path.join(evidence, "runs", f"{CURRENT}.published")
        if not os.path.isdir(published):
            raise SystemExit("current generation must be published before self-check")
        body = open(os.path.join(published, "input-manifest.json"), encoding="utf-8").read()
        for line in body.splitlines():
            relative = line.split("\t", 1)[0]
            source = os.path.join(REPO, relative)
            target = os.path.join(repo, relative)
            os.makedirs(os.path.dirname(target), exist_ok=True)
            shutil.copy(source, target)
        check(evidence, repo)
        mutations = {
            "unauthorized-lockfile": lambda: open(os.path.join(repo, "Cargo.lock"), "a", encoding="utf-8").write(
                "\n[[package]]\nname = \"unauthorized-registry\"\nversion = \"9.9.9\"\nsource = \"registry+https://example.invalid\"\n"
            ),
            "old-sidecar-mix": lambda: patch_json(os.path.join(published, "sidecar.json"), "evidence_generation_id", HISTORICAL),
            "mixed-generation": lambda: patch_json(os.path.join(published, "manifest.json"), "evidence_generation_id", HISTORICAL),
            "third-party-dependency": lambda: mutate_archive_package(evidence),
            "manifest-tamper": lambda: patch_json(os.path.join(published, "manifest.json"), "input_manifest_digest", "0" * 64),
            "source-tree-drift": lambda: open(os.path.join(repo, "crates/af-composition/src/lib.rs"), "a", encoding="utf-8").write("\n"),
        }
        for name in NEGATIVES:
            shadow_evidence = os.path.join(temp, f"e-{name}")
            shadow_repo = os.path.join(temp, f"r-{name}")
            shutil.copytree(evidence, shadow_evidence)
            shutil.copytree(repo, shadow_repo)
            # rebind published path inside the mutation closures by local copies
            apply_named(name, shadow_evidence, shadow_repo)
            try:
                check(shadow_evidence, shadow_repo)
            except Reject:
                continue
            raise SystemExit(f"negative {name} was accepted")


def apply_named(name: str, evidence: str, repo: str) -> None:
    published = os.path.join(evidence, "runs", f"{CURRENT}.published")
    if name == "unauthorized-lockfile":
        with open(os.path.join(repo, "Cargo.lock"), "a", encoding="utf-8") as handle:
            handle.write(
                "\n[[package]]\nname = \"unauthorized-registry\"\nversion = \"9.9.9\"\nsource = \"registry+https://example.invalid\"\n"
            )
    elif name == "old-sidecar-mix":
        patch_json(os.path.join(published, "sidecar.json"), "evidence_generation_id", HISTORICAL)
    elif name == "mixed-generation":
        patch_json(os.path.join(published, "manifest.json"), "evidence_generation_id", HISTORICAL)
    elif name == "third-party-dependency":
        mutate_archive_package(evidence)
    elif name == "manifest-tamper":
        patch_json(os.path.join(published, "manifest.json"), "input_manifest_digest", "0" * 64)
    elif name == "source-tree-drift":
        with open(os.path.join(repo, "crates/af-composition/src/lib.rs"), "a", encoding="utf-8") as handle:
            handle.write("\n")


def patch_json(path: str, key: str, value: str) -> None:
    with open(path, encoding="utf-8") as handle:
        payload = json.load(handle)
    payload[key] = value
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(payload, handle, indent=2)
        handle.write("\n")


def mutate_archive_package(evidence: str) -> None:
    path = os.path.join(evidence, "archives/eev-gen-final0001/Cargo.lock")
    text = open(path, encoding="utf-8").read().replace(
        'name = "serde_json"\nversion = "1.0.151"',
        'name = "serde_json"\nversion = "1.0.152"',
        1,
    )
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(text)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-check", action="store_true")
    args = parser.parse_args()
    if args.self_check:
        self_check()
        print("workspace extension negatives rejected")
        return 0
    try:
        check(EVIDENCE, REPO)
    except Reject as error:
        print(error)
        return 1
    print("workspace extension admission verified")
    print("release_readiness=RELEASE_BLOCKED")
    return 0


if __name__ == "__main__":
    sys.exit(main())
