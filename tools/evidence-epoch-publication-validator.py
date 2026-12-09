#!/usr/bin/env python3
"""Independent evidence-epoch publication validator.

Stdlib only. Run with ``python3 -I``. Checks one published generation
directory. Local SHA-256 agreement is not an external signature, not hostile
same-UID protection, and not power-loss durability.

``--self-check`` copies a published generation into a temp tree and requires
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
from pathlib import Path

MANIFEST_SCHEMA = "evidence-epoch-manifest-v1"
LEDGER_SCHEMA = "evidence-epoch-ledger-v1"
BINDING_SCHEMA = "evidence-epoch-binding-v1"
RELEASE = "RELEASE_BLOCKED"
NEGATIVES = (
    "mixed-ledger-sidecar",
    "missing-artifact",
    "digest-mismatch",
    "staging-as-published",
    "forged-published-status",
    "missing-source-identity",
    "schema-downgrade",
    "release-overclaim",
    "power-loss-overclaim",
    "hostile-overclaim",
    "orphan-assertion",
    "duplicate-launch",
    "extra-file",
    "generation-mismatch",
    "launch-count-inflated",
)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def logical_launch_id(case_id: str, role: str, sequence: int) -> str:
    return f"eev-launch:{case_id}:{role}:{sequence}"


class Reject(Exception):
    def __init__(self, code: str, detail: str) -> None:
        super().__init__(f"{code}: {detail}")
        self.code = code
        self.detail = detail


def load_json(path: Path) -> dict:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise Reject("EEV-020", f"{path.name}: {error}") from error


def check_generation(root: Path, generation_id: str) -> dict:
    if generation_id == "latest":
        raise Reject("EEV-016", "latest is not a generation id")
    published = root / "runs" / f"{generation_id}.published"
    staging = root / "runs" / f"{generation_id}.staging"
    if not published.is_dir():
        if staging.exists():
            raise Reject("EEV-033", "staging is not published")
        raise Reject("EEV-034", "published generation is absent")
    if published.is_symlink():
        raise Reject("EEV-033", "published path is a symlink")
    manifest_path = published / "manifest.json"
    manifest_bytes = manifest_path.read_bytes()
    manifest = json.loads(manifest_bytes.decode("utf-8"))
    if manifest.get("schema") != MANIFEST_SCHEMA:
        raise Reject("EEV-020", "manifest schema")
    if manifest.get("publication_status") != "PUBLISHED":
        code = "EEV-015" if manifest.get("publication_status") == "VALIDATED" else "EEV-021"
        raise Reject(code, "status is not PUBLISHED")
    if manifest.get("evidence_generation_id") != generation_id:
        raise Reject("EEV-010", "manifest generation mismatch")
    if manifest.get("release_readiness") != RELEASE:
        raise Reject("EEV-054", "release readiness drifted")
    if manifest.get("power_loss_durability_verified") is not False:
        raise Reject("EEV-056", "power-loss flag")
    if manifest.get("hostile_same_uid_protection_verified") is not False:
        raise Reject("EEV-055", "hostile same-UID flag")
    if manifest.get("external_authentication") is not False:
        raise Reject("EEV-054", "local digest is not an external signature")
    listed: dict[str, str] = {}
    for artifact in manifest.get("artifacts", []):
        name = artifact.get("name")
        digest = artifact.get("sha256")
        if not isinstance(name, str) or not isinstance(digest, str):
            raise Reject("EEV-020", "artifact entry")
        if name in listed:
            raise Reject("EEV-020", "duplicate artifact")
        path = published / name
        if path.is_symlink() or not path.is_file():
            raise Reject("EEV-017", name)
        data = path.read_bytes()
        if sha256_bytes(data) != digest or artifact.get("bytes") != len(data):
            raise Reject("EEV-018", name)
        listed[name] = digest
    for entry in published.iterdir():
        if entry.name == "manifest.json":
            continue
        if entry.name not in listed:
            raise Reject("EEV-019", entry.name)
    generation = load_json(published / "generation.json")
    ledger = load_json(published / "ledger.json")
    sidecar = load_json(published / "sidecar.json")
    for document, code in (
        (generation, "EEV-010"),
        (ledger, "EEV-025"),
        (sidecar, "EEV-025"),
    ):
        if document.get("evidence_generation_id") != generation_id:
            raise Reject(code, "artifact generation mismatch")
    if ledger.get("schema") != LEDGER_SCHEMA or sidecar.get("schema") != BINDING_SCHEMA:
        raise Reject("EEV-030", "schema downgrade")
    source_tree = generation.get("source_tree_identity", "")
    source_revision = generation.get("source_revision", "")
    if not (isinstance(source_tree, str) and len(source_tree) == 64 and all(
        character in "0123456789abcdefABCDEF" for character in source_tree
    )):
        raise Reject("EEV-011", "source tree identity missing")
    if source_tree == source_revision or (isinstance(source_revision, str) and len(source_revision) == 64):
        raise Reject("EEV-013", "head-only source identity")
    launches = ledger.get("launches")
    assertions = ledger.get("assertions")
    if not isinstance(launches, list) or not isinstance(assertions, list):
        raise Reject("EEV-020", "ledger tables")
    if ledger.get("launch_count") != len(launches):
        raise Reject("EEV-050", "launch_count does not match launches[]")
    seen = set()
    for launch in launches:
        expected = logical_launch_id(
            launch.get("case_id", ""),
            launch.get("process_role", ""),
            int(launch.get("case_local_sequence", 0)),
        )
        launch_id = launch.get("launch_id")
        if launch_id != expected:
            raise Reject("EEV-001", "launch id is not case-local")
        if launch_id in seen:
            raise Reject("EEV-003", "duplicate launch id")
        seen.add(launch_id)
        stdout = launch.get("raw_stdout", "")
        stderr = launch.get("raw_stderr", "")
        if sha256_bytes(stdout.encode("utf-8")) != launch.get("raw_stdout_digest"):
            raise Reject("EEV-052", "stdout digest")
        if sha256_bytes(stderr.encode("utf-8")) != launch.get("raw_stderr_digest"):
            raise Reject("EEV-052", "stderr digest")
        if launch.get("evidence_level") != "REAL_PROCESS":
            raise Reject("EEV-050", "launch is not a real process observation")
    for assertion in assertions:
        if assertion.get("launch_id") not in seen:
            raise Reject("EEV-005", "orphan assertion")
        if not assertion.get("actual"):
            raise Reject("EEV-040", "missing actual")
    bindings = sidecar.get("bindings")
    if not isinstance(bindings, list) or len(bindings) != len(assertions):
        raise Reject("EEV-025", "sidecar binding count")
    return {
        "generation_id": generation_id,
        "launch_count": len(launches),
        "assertion_count": len(assertions),
        "manifest_sha256": sha256_bytes(manifest_bytes),
        "source_tree_identity": source_tree,
        "release_readiness": RELEASE,
        "power_loss_durability_verified": False,
        "hostile_same_uid_protection_verified": False,
    }


def _mutate(root: Path, generation_id: str, mode: str) -> None:
    published = root / "runs" / f"{generation_id}.published"
    if mode == "staging-as-published":
        published.rename(root / "runs" / f"{generation_id}.staging")
        return
    if mode == "extra-file":
        (published / "extra.txt").write_text("extra\n", encoding="utf-8")
        return
    if mode == "missing-artifact":
        (published / "ledger.json").unlink()
        return
    if mode == "digest-mismatch":
        path = published / "ledger.json"
        path.write_text(path.read_text(encoding="utf-8") + "\n", encoding="utf-8")
        return
    manifest_path = published / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if mode == "forged-published-status":
        manifest["publication_status"] = "TRUSTED"
    elif mode == "release-overclaim":
        manifest["release_readiness"] = "RELEASE_READY"
    elif mode == "power-loss-overclaim":
        manifest["power_loss_durability_verified"] = True
    elif mode == "hostile-overclaim":
        manifest["hostile_same_uid_protection_verified"] = True
    elif mode == "generation-mismatch":
        manifest["evidence_generation_id"] = "eev-gen-other0001"
    elif mode == "missing-source-identity":
        generation_path = published / "generation.json"
        generation = json.loads(generation_path.read_text(encoding="utf-8"))
        generation["source_tree_identity"] = "not-a-digest"
        text = json.dumps(generation, separators=(",", ":"))
        generation_path.write_text(text, encoding="utf-8")
        _replace_digest(manifest, "generation.json", text.encode("utf-8"))
    elif mode == "schema-downgrade":
        ledger_path = published / "ledger.json"
        ledger = json.loads(ledger_path.read_text(encoding="utf-8"))
        ledger["schema"] = "evidence-epoch-ledger-v0"
        text = json.dumps(ledger, separators=(",", ":"))
        ledger_path.write_text(text, encoding="utf-8")
        _replace_digest(manifest, "ledger.json", text.encode("utf-8"))
    elif mode == "orphan-assertion":
        ledger_path = published / "ledger.json"
        ledger = json.loads(ledger_path.read_text(encoding="utf-8"))
        ledger["assertions"].append(
            {
                "assertion_id": "eev-assertion:missing:exit:1",
                "case_id": "missing",
                "launch_id": "eev-launch:missing:observe:1",
                "actual": "exit=0",
                "evidence_generation_id": generation_id,
            }
        )
        text = json.dumps(ledger, separators=(",", ":"))
        ledger_path.write_text(text, encoding="utf-8")
        _replace_digest(manifest, "ledger.json", text.encode("utf-8"))
    elif mode == "duplicate-launch":
        ledger_path = published / "ledger.json"
        ledger = json.loads(ledger_path.read_text(encoding="utf-8"))
        ledger["launches"].append(dict(ledger["launches"][0]))
        ledger["launch_count"] = len(ledger["launches"])
        text = json.dumps(ledger, separators=(",", ":"))
        ledger_path.write_text(text, encoding="utf-8")
        _replace_digest(manifest, "ledger.json", text.encode("utf-8"))
    elif mode == "launch-count-inflated":
        ledger_path = published / "ledger.json"
        ledger = json.loads(ledger_path.read_text(encoding="utf-8"))
        ledger["launch_count"] = len(ledger["launches"]) + 5
        text = json.dumps(ledger, separators=(",", ":"))
        ledger_path.write_text(text, encoding="utf-8")
        _replace_digest(manifest, "ledger.json", text.encode("utf-8"))
    elif mode == "mixed-ledger-sidecar":
        sidecar_path = published / "sidecar.json"
        sidecar = json.loads(sidecar_path.read_text(encoding="utf-8"))
        sidecar["evidence_generation_id"] = "eev-gen-other0001"
        text = json.dumps(sidecar, separators=(",", ":"))
        sidecar_path.write_text(text, encoding="utf-8")
        _replace_digest(manifest, "sidecar.json", text.encode("utf-8"))
    else:
        raise SystemExit(f"unknown negative mode {mode}")
    manifest_path.write_text(json.dumps(manifest, separators=(",", ":")), encoding="utf-8")


def _replace_digest(manifest: dict, name: str, data: bytes) -> None:
    for artifact in manifest["artifacts"]:
        if artifact["name"] == name:
            artifact["sha256"] = sha256_bytes(data)
            artifact["bytes"] = len(data)


def self_check(root: Path, generation_id: str) -> int:
    failures = []
    for mode in NEGATIVES:
        with tempfile.TemporaryDirectory(prefix="eev-neg-") as temp:
            copy = Path(temp)
            shutil.copytree(root / "runs", copy / "runs")
            _mutate(copy, generation_id, mode)
            try:
                check_generation(copy, generation_id)
            except Reject:
                continue
            failures.append(mode)
    if failures:
        print("self-check accepted a negative mode: " + ", ".join(failures))
        return 1
    print(f"self-check rejected {len(NEGATIVES)} negative modes")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--generation", required=True)
    parser.add_argument("--self-check", action="store_true")
    args = parser.parse_args()
    if args.self_check:
        return self_check(args.root, args.generation)
    try:
        report = check_generation(args.root, args.generation)
    except Reject as error:
        print(f"FAIL {error}")
        return 1
    print(json.dumps(report, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
