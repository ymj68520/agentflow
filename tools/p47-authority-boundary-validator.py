#!/usr/bin/env python3
"""Independent validator for the P47 authority-boundary evidence.

Stdlib only, run with ``python3 -I``. It recomputes, from the emitted
artifacts rather than from summary counters:

* the split launch/assertion ledger of the real same-UID attack child
  processes, including inline raw-byte SHA-256 digests, orphan rules,
  verdict rules and every summary counter;
* the attack-case binding sidecar, including its cross-run ledger hash
  binding and the explicit NOT_EXECUTABLE authorization gaps;
* the measured host facts (unprivileged UID, unconfined AppArmor, Landlock
  present) and the preserved CMV-054/055/056 non-claim language;
* the source anchors of the cooperative boundary statements.

``--self-check`` runs every negative mode in an isolated symlink shadow:
each forged artifact must be rejected, and the repo's own files are hashed
before and after to prove the negative harness cannot write through.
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

LEDGER = "docs/implementation/evidence/p47-logs/authority-boundary-ledger.json"
SIDECAR = "docs/implementation/evidence/p47-logs/attack-case-bindings.v1.json"
HOST_FACTS = "docs/implementation/evidence/p47-logs/00-host-facts.txt"
THREAT_DOC = "docs/implementation/P47-THREAT-AND-AUTHORITY-MODEL.md"
HOST_AUDIT_DOC = "docs/implementation/P47-HOST-ISOLATION-CAPABILITY-AUDIT.md"
EXCLUSION_SRC = "crates/af-audit-runtime/src/durable/exclusion.rs"
IDENTITY_SRC = "crates/af-audit-runtime/src/durable/identity.rs"

EXPECTED_LAUNCHES = 20
EXPECTED_EXECUTABLE_CASES = 12
EXPECTED_NOT_EXECUTABLE = 5
MIN_COUNTEREXAMPLES = 6
EXPECTED_CONTROLS = 2

LAUNCH_FIELDS = {
    "launch_id",
    "case_id",
    "attack_case_id",
    "child_pid",
    "parent_pid",
    "command_role",
    "command_argv",
    "input_digest",
    "exit_status",
    "raw_stdout",
    "raw_stderr",
    "raw_stdout_digest",
    "raw_stderr_digest",
    "security_domain",
    "disposable_store",
    "evidence_level",
    "raw_byte_verification",
}
ASSERTION_FIELDS = {
    "assertion_id",
    "case_id",
    "attack_case_id",
    "launch_id",
    "in_process",
    "property_class",
    "expected",
    "parsed_actual",
    "verdict",
    "evidence_level",
    "detail",
}


class ValidationFailure(Exception):
    pass


def read(root: str, relative: str) -> str:
    with open(os.path.join(root, relative), encoding="utf-8") as handle:
        return handle.read()


def read_json(root: str, relative: str) -> dict:
    return json.loads(read(root, relative))


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(root: str, relative: str) -> str:
    return sha256_bytes(read(root, relative).encode("utf-8"))


def expect(condition: bool, message: str) -> None:
    if not condition:
        raise ValidationFailure(message)


def validate_ledger(root: str) -> dict:
    ledger = read_json(root, LEDGER)
    expect(
        ledger.get("schema") == "p47-authority-boundary-ledger-v1",
        "ledger schema must be p47-authority-boundary-ledger-v1",
    )
    expect(ledger.get("release_readiness") == "RELEASE_BLOCKED", "release must stay blocked")
    non_claims = ledger.get("non_claims", {})
    for code in ("CMV-054", "CMV-055", "CMV-056"):
        expect("BLOCKED" in non_claims.get(code, ""), f"{code} non-claim missing")

    launches = ledger.get("launches")
    assertions = ledger.get("assertions")
    expect(isinstance(launches, list) and launches, "launches table missing")
    expect(isinstance(assertions, list) and assertions, "assertions table missing")

    launch_ids: set[str] = set()
    pids: set[int] = set()
    for row in launches:
        expect(LAUNCH_FIELDS.issubset(row), f"launch row missing fields: {row.get('launch_id')}")
        expect(row["launch_id"] not in launch_ids, "duplicate launch id")
        launch_ids.add(row["launch_id"])
        expect(row["child_pid"] not in pids, "duplicate child pid across launches")
        pids.add(row["child_pid"])
        expect(row["evidence_level"] == "REAL_PROCESS", "launch evidence must be REAL_PROCESS")
        expect(row["raw_byte_verification"] == "RAW_VERIFIED", "raw bytes must be RAW_VERIFIED")
        expect(row["raw_stdout"] != "", "blank raw stdout in launch row")
        expect(
            sha256_bytes(row["raw_stdout"].encode("utf-8")) == row["raw_stdout_digest"],
            f"stdout digest mismatch on {row['launch_id']}",
        )
        expect(
            sha256_bytes(row["raw_stderr"].encode("utf-8")) == row["raw_stderr_digest"],
            f"stderr digest mismatch on {row['launch_id']}",
        )
        expect(row["security_domain"].get("apparmor_profile") == "unconfined",
               "P47 processes must run unconfined (no mandatory policy in force)")

    for row in assertions:
        expect(ASSERTION_FIELDS.issubset(row), "assertion row missing fields")
        expect(row["verdict"] == "PASS", f"assertion {row['assertion_id']} not PASS")
        if row["in_process"]:
            expect(row["launch_id"] == "", "in-process assertion must not bind a launch")
            expect(row["evidence_level"] == "RUNTIME_TEST", "in-process label mismatch")
        else:
            expect(row["launch_id"] in launch_ids,
                   f"orphan assertion {row['assertion_id']} references unknown launch")
            expect(row["evidence_level"] == "REAL_PROCESS", "launch-backed label mismatch")

    # Summary reconciliation from the tables, never from the counters.
    table_counts = {
        "independent_process_starts": len(launches),
        "spawn_event_count": len(launches),
        "total_assertion_count": len(assertions),
        "real_process_assertions": sum(1 for a in assertions if not a["in_process"]),
        "in_process_assertions": sum(1 for a in assertions if a["in_process"]),
        "counterexample_assertions": sum(1 for a in assertions if a["property_class"] == "COUNTEREXAMPLE"),
        "cooperative_assertions": sum(1 for a in assertions if a["property_class"] == "COOPERATIVE"),
        "detection_assertions": sum(1 for a in assertions if a["property_class"] == "DETECTION"),
        "control_assertions": sum(1 for a in assertions if a["property_class"] == "CONTROL"),
    }
    for field, expected in table_counts.items():
        expect(ledger.get(field) == expected,
               f"summary {field}={ledger.get(field)} disagrees with table count {expected}")
    expect(ledger["independent_process_starts"] == EXPECTED_LAUNCHES, "launch count drift")
    expect(ledger["control_assertions"] == EXPECTED_CONTROLS, "control count drift")
    expect(
        ledger["counterexample_assertions"] >= MIN_COUNTEREXAMPLES,
        "not enough measured counterexamples",
    )
    expect(ledger["not_executable_cases"] == EXPECTED_NOT_EXECUTABLE, "not-executable count drift")

    # Decisive evidence must really be present, not just counted.
    split_brain = any(
        a["attack_case_id"] == "ATK-01" and "cooperative domain splits" in a["detail"]
        for a in assertions
    )
    expect(split_brain, "ATK-01 split-brain counterexample missing")
    cooperative_block = any(
        a["attack_case_id"] == "ATK-07" and a["parsed_actual"] == "CMV-017"
        for a in assertions
    )
    expect(cooperative_block, "ATK-07 cooperative contention evidence missing")
    required_codes = {"DLV-003", "DLV-004", "CPV-032"}
    observed = {a["parsed_actual"] for a in assertions}
    expect(required_codes.issubset(observed), f"missing required refusal codes: {required_codes - observed}")
    expect(any(code.startswith("CPV-02") for code in observed), "CPV-02x identity refusal missing")
    return ledger


def validate_sidecar(root: str, ledger: dict) -> dict:
    sidecar = read_json(root, SIDECAR)
    expect(sidecar.get("schema") == "p47-attack-case-bindings-v1", "sidecar schema drift")
    ledger_digest = sha256_bytes(
        json.dumps(ledger, indent=2, ensure_ascii=False).encode("utf-8")
    )
    # The sidecar stores the hash of serde_json's compact serialization;
    # mirror its separators so the cross-run binding is actually recomputable.
    compact = sha256_bytes(
        json.dumps(ledger, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    )
    bound = sidecar["generated_from"]["ledger_sha256"]
    expect(bound in (ledger_digest, compact), "sidecar ledger hash binding is stale")

    bindings = sidecar["bindings"]
    executed = [b for b in bindings if b["status"] == "EXECUTED"]
    gaps = [b for b in bindings if b["status"] == "NOT_EXECUTABLE_UNDER_CURRENT_HOST"]
    expect(len(executed) == EXPECTED_EXECUTABLE_CASES, "executed case count drift")
    expect(len(gaps) == EXPECTED_NOT_EXECUTABLE, "authorization-gap count drift")
    launch_ids = {row["launch_id"] for row in ledger["launches"]}
    for row in executed:
        expect(row["launch_ids"], f"{row['attack_case_id']} executed without launches")
        expect(row["artifact_digests"], f"{row['attack_case_id']} missing artifact digests")
        expect(row["verdicts"], f"{row['attack_case_id']} missing verdicts")
        expect(all(v == "PASS" for v in row["verdicts"]), "non-PASS verdict in sidecar")
        expect(set(row["launch_ids"]).issubset(launch_ids), "sidecar references unknown launch")
        expect(row.get("mock_used", False) is False, "mock used in an executed row")
    for row in gaps:
        expect(row["launch_ids"] == [], "gap row must not carry launches")
        expect(row.get("reason"), "gap row missing reason")
        expect(row.get("missing_authorization"), "gap row missing missing_authorization")
        expect(row.get("design_ref"), "gap row missing design_ref")
        expect(row.get("mock_used") is False, "gap row must declare mock_used=false")
    summary = sidecar["summary"]
    expect(summary["unresolved"] == 0, "unresolved must be zero")
    expect(summary["mocks_used"] == 0, "no mocks are allowed")
    expect(summary["independent_launches"] == EXPECTED_LAUNCHES, "sidecar launch count drift")
    return sidecar


def validate_host_and_docs(root: str) -> None:
    facts = read(root, HOST_FACTS)
    expect("unconfined" in facts, "host facts must record the unconfined profile")
    expect("landlock" in facts.lower(), "host facts must record Landlock availability")
    expect("CapEff:\t0000000000000000" in facts, "host facts must record zero effective capabilities")
    ledger = read_json(root, LEDGER)
    uid = {row["security_domain"]["uid"] for row in ledger["launches"]}
    expect(len(uid) == 1, "all launches must share one unprivileged UID")
    expect(next(iter(uid)) != 0, "launches must not run as root")

    threat = read(root, THREAT_DOC)
    for token in ("CMV-054", "CMV-055", "CMV-056", "RELEASE_BLOCKED", "NOT_EXECUTABLE_UNDER_CURRENT_HOST"):
        expect(token in threat, f"threat doc missing {token}")
    audit = read(root, HOST_AUDIT_DOC)
    for token in ("Landlock", "AppArmor", "path A", "path B", "NOT_EXECUTABLE_UNDER_CURRENT_HOST"):
        expect(token in audit, f"host audit missing {token}")

    exclusion = read(root, EXCLUSION_SRC)
    identity = read(root, IDENTITY_SRC)
    expect("not hostile-process isolation" in exclusion, "exclusion scope statement missing")
    expect("hostile same-UID process" in identity, "identity TOCTOU non-claim missing")


def validate(root: str) -> dict:
    ledger = validate_ledger(root)
    sidecar = validate_sidecar(root, ledger)
    validate_host_and_docs(root)
    return {
        "launches": ledger["independent_process_starts"],
        "assertions": ledger["total_assertion_count"],
        "counterexamples": ledger["counterexample_assertions"],
        "controls": ledger["control_assertions"],
        "executed_cases": sidecar["summary"]["executed_cases"],
        "not_executable": sidecar["summary"]["not_executable_cases"],
        "unresolved": sidecar["summary"]["unresolved"],
    }


def forge_tree() -> str:
    """Symlinks the repo tree into a temp dir so one file can be replaced."""
    tmp = tempfile.mkdtemp(prefix="p47-validator-")
    root = os.path.join(tmp, "root")
    os.makedirs(root)
    for entry in os.listdir(REPO):
        os.symlink(os.path.join(REPO, entry), os.path.join(root, entry))
    return root


def shadow_path(root: str, relative: str) -> str:
    """Materializes the parent chain of ``relative`` as real directories.

    A symlinked directory is replaced once by a real directory whose entries
    are symlinks to the original siblings, so replacing the leaf file never
    writes through into the repository tree.
    """
    parts = relative.split(os.sep)
    current = root
    for part in parts[:-1]:
        nxt = os.path.join(current, part)
        if os.path.islink(nxt):
            target = os.readlink(nxt)
            os.unlink(nxt)
            os.makedirs(nxt)
            for entry in os.listdir(target):
                os.symlink(os.path.join(target, entry), os.path.join(nxt, entry))
        current = nxt
    return os.path.join(current, parts[-1])


def replace_file(root: str, relative: str, content: str) -> None:
    target = shadow_path(root, relative)
    if os.path.islink(target) or os.path.exists(target):
        os.unlink(target)
    with open(target, "w", encoding="utf-8") as handle:
        handle.write(content)


def load_ledger(root: str) -> dict:
    return read_json(root, LEDGER)


def write_ledger(root: str, ledger: dict) -> None:
    replace_file(root, LEDGER, json.dumps(ledger, indent=2) + "\n")


def write_sidecar(root: str, sidecar: dict) -> None:
    replace_file(root, SIDECAR, json.dumps(sidecar, indent=2) + "\n")


def expect_rejected(name: str, root: str) -> str:
    try:
        validate(root)
    except ValidationFailure as failure:
        return f"negative ok: {name} rejected ({failure})"
    raise AssertionError(f"negative {name} was NOT rejected")


def negative(name: str) -> str:
    root = forge_tree()
    ledger = load_ledger(root)
    sidecar = read_json(root, SIDECAR)
    if name == "p47-cloned-launch":
        clone = dict(ledger["launches"][0])
        clone["launch_id"] = "p47-launch-forged-clone"
        ledger["launches"].append(clone)
        write_ledger(root, ledger)
    elif name == "p47-forged-digest":
        ledger["launches"][0]["raw_stdout_digest"] = "0" * 64
        write_ledger(root, ledger)
    elif name == "p47-orphan-assertion":
        ledger["assertions"][0]["launch_id"] = "p47-launch-never-spawned"
        ledger["assertions"][0]["in_process"] = False
        write_ledger(root, ledger)
    elif name == "p47-mock-claimed":
        gap = next(b for b in sidecar["bindings"] if b["status"] == "NOT_EXECUTABLE_UNDER_CURRENT_HOST")
        gap["status"] = "EXECUTED"
        gap["mock_used"] = True
        gap["launch_ids"] = ["p47-launch-fake"]
        write_sidecar(root, sidecar)
    elif name == "p47-missing-authorization-gap":
        gap = next(b for b in sidecar["bindings"] if b["status"] == "NOT_EXECUTABLE_UNDER_CURRENT_HOST")
        gap.pop("reason", None)
        gap.pop("missing_authorization", None)
        write_sidecar(root, sidecar)
    elif name == "p47-suppressed-counterexample":
        ledger["assertions"] = [
            a for a in ledger["assertions"] if "cooperative domain splits" not in a["detail"]
        ]
        ledger["counterexample_assertions"] = len(
            [a for a in ledger["assertions"] if a["property_class"] == "COUNTEREXAMPLE"]
        )
        ledger["total_assertion_count"] = len(ledger["assertions"])
        write_ledger(root, ledger)
    elif name == "p47-stale-binding-hash":
        sidecar["generated_from"]["ledger_sha256"] = "0" * 64
        write_sidecar(root, sidecar)
    elif name == "p47-summary-overcount":
        ledger["independent_process_starts"] = ledger["independent_process_starts"] + 1
        write_ledger(root, ledger)
    elif name == "p47-false-raw-verified":
        ledger["launches"][0]["raw_stdout"] = ""
        write_ledger(root, ledger)
    elif name == "p47-release-ready-overclaim":
        ledger["release_readiness"] = "RELEASE_READY"
        write_ledger(root, ledger)
    else:
        raise ValueError(f"unknown negative mode {name}")
    try:
        return expect_rejected(name, root)
    finally:
        shutil.rmtree(os.path.dirname(root), ignore_errors=True)


NEGATIVE_MODES = [
    "p47-cloned-launch",
    "p47-forged-digest",
    "p47-orphan-assertion",
    "p47-mock-claimed",
    "p47-missing-authorization-gap",
    "p47-suppressed-counterexample",
    "p47-stale-binding-hash",
    "p47-summary-overcount",
    "p47-false-raw-verified",
    "p47-release-ready-overclaim",
]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", default=REPO)
    parser.add_argument("--negative", choices=NEGATIVE_MODES, default=None)
    parser.add_argument("--self-check", action="store_true")
    args = parser.parse_args()

    if args.negative:
        print(negative(args.negative))
        return 0
    if args.self_check:
        guarded = [LEDGER, SIDECAR, THREAT_DOC, HOST_AUDIT_DOC]
        before = {path: sha256_file(REPO, path) for path in guarded}
        failures = 0
        for mode in NEGATIVE_MODES:
            try:
                print(negative(mode))
            except AssertionError as failure:
                print(f"SELF-CHECK FAIL: {failure}", file=sys.stderr)
                failures += 1
        after = {path: sha256_file(REPO, path) for path in guarded}
        if before != after:
            print("SELF-CHECK FAIL: negative harness modified a repository artifact", file=sys.stderr)
            return 1
        if failures:
            return 1
    summary = validate(args.root)
    print(
        "PASS: launches={launches} assertions={assertions} counterexamples={counterexamples} "
        "controls={controls} executed_cases={executed_cases} not_executable={not_executable} "
        "unresolved={unresolved}".format(**summary)
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
