#!/usr/bin/env python3
"""Independent validator for the P48 cross-UID isolation evidence.

Stdlib only, run with ``python3 -I``. It recomputes, from the emitted
artifacts rather than from summary counters:

* the split launch/assertion ledger of the C0 same-UID reruns, including
  inline raw-byte SHA-256 digests, orphan rules, condition labels, verdict
  derivation and every summary counter;
* the case-binding sidecar, including its compact-serialization ledger hash
  binding, the C1/C2 authorization-gap split and the zero-mock rule;
* the observed current-layout object inventory (single-UID precondition);
* the section-0.2 permission-gate record and the measured host facts;
* the preserved CMV-054/055/056 non-claim language and the absence of every
  forbidden maturity/overclaim string in the evidence artifacts.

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

LEDGER = "docs/implementation/evidence/p48-logs/cross-uid-isolation-ledger.json"
SIDECAR = "docs/implementation/evidence/p48-logs/p48-isolation-case-bindings.v1.json"
INVENTORY = "docs/implementation/evidence/p48-logs/p48-object-inventory.json"
HOST_FACTS = "docs/implementation/evidence/p48-logs/00-host-facts.txt"
PERMISSION_DOC = "docs/implementation/P48-PERMISSION-GATE-RECORD.md"

EXPECTED_LAUNCHES = 16
EXPECTED_ASSERTIONS = 21
EXPECTED_REAL_ASSERTIONS = 18
EXPECTED_IN_PROCESS_ASSERTIONS = 3
EXPECTED_C0_CASES = 10
EXPECTED_C1_GAPS = 3
EXPECTED_C2_GAPS = 2
EXPECTED_GAP_CASES = 5
EXPECTED_TOTAL_CASES = 15
EXPECTED_CLASSES = {
    "COUNTEREXAMPLE": 12,
    "COOPERATIVE": 5,
    "DETECTION": 2,
    "CONTROL": 2,
}
MIN_COUNTEREXAMPLES = 10
CURRENT_UID = 1000
CONDITION_C0 = "C0_SAME_UID_WRITABLE_BASELINE"

LAUNCH_FIELDS = {
    "launch_id",
    "case_id",
    "attack_case_id",
    "condition",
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
    "condition",
    "launch_id",
    "in_process",
    "property_class",
    "expected",
    "parsed_actual",
    "verdict",
    "evidence_level",
    "detail",
}
DERIVED_TOKENS = {"OK", "DIFFERENT", "SAME", "MISMATCH", "REJECTED", "RELEASED"}
FORBIDDEN_STRINGS = (
    "PRODUCTION_AUTHORITY_VERIFIED",
    "PRODUCTION_STORE_AUTHORITY_VERIFIED",
    "POWER_LOSS_DURABILITY_VERIFIED",
    "DURABLE_BACKEND_APPROVED",
    "RELEASE_READY",
)
PACKET_TOKENS = (
    "NOT_AUTHORIZED",
    "VM identity",
    "host isolation",
    "snapshot/rollback",
    "test accounts",
    "mutable directories",
    "owner",
    "validity window",
    "audit log location",
)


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
        ledger.get("schema") == "p48-cross-uid-isolation-ledger-v1",
        "ledger schema must be p48-cross-uid-isolation-ledger-v1",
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
    raw_by_launch: dict[str, str] = {}
    for row in launches:
        expect(LAUNCH_FIELDS.issubset(row), f"launch row missing fields: {row.get('launch_id')}")
        expect(row["launch_id"] not in launch_ids, "duplicate launch id")
        launch_ids.add(row["launch_id"])
        expect(row["child_pid"] not in pids, "duplicate child pid across launches")
        pids.add(row["child_pid"])
        expect(row["evidence_level"] == "REAL_PROCESS", "launch evidence must be REAL_PROCESS")
        expect(row["raw_byte_verification"] == "RAW_VERIFIED", "raw bytes must be RAW_VERIFIED")
        expect(row["condition"] == CONDITION_C0, "every launch belongs to the C0 condition")
        expect(row["raw_stdout"] != "", "blank raw stdout in launch row")
        expect(
            sha256_bytes(row["raw_stdout"].encode("utf-8")) == row["raw_stdout_digest"],
            f"stdout digest mismatch on {row['launch_id']}",
        )
        expect(
            sha256_bytes(row["raw_stderr"].encode("utf-8")) == row["raw_stderr_digest"],
            f"stderr digest mismatch on {row['launch_id']}",
        )
        expect(
            row["security_domain"].get("apparmor_profile") == "unconfined",
            "P48 processes must run unconfined (no mandatory policy in force)",
        )
        expect(
            row["security_domain"].get("uid") == CURRENT_UID,
            "P48 processes must run under the single unprivileged UID 1000",
        )
        raw_by_launch[row["launch_id"]] = row["raw_stdout"]

    for row in assertions:
        expect(ASSERTION_FIELDS.issubset(row), "assertion row missing fields")
        expect(row["verdict"] == "PASS", f"assertion {row['assertion_id']} not PASS")
        expect(row["condition"] == CONDITION_C0, "every assertion belongs to the C0 condition")
        if row["in_process"]:
            expect(row["launch_id"] == "", "in-process assertion must not bind a launch")
            expect(row["evidence_level"] == "RUNTIME_TEST", "in-process label mismatch")
        else:
            expect(
                row["launch_id"] in launch_ids,
                f"orphan assertion {row['assertion_id']} references unknown launch",
            )
            expect(row["evidence_level"] == "REAL_PROCESS", "launch-backed label mismatch")
            # A claimed refusal/denial must be supported by the raw child
            # output: a fabricated kernel denial (EACCES with no raw line) is
            # rejected instead of being trusted as OS enforcement evidence.
            actual = row["parsed_actual"]
            raw = raw_by_launch.get(row["launch_id"], "")
            if actual in DERIVED_TOKENS:
                if actual == "OK":
                    expect("result=OK" in raw or "status=OK" in raw,
                           f"parsed OK unsupported by raw output on {row['assertion_id']}")
                elif actual == "REJECTED":
                    expect("status=REJECTED" in raw,
                           f"parsed REJECTED unsupported by raw output on {row['assertion_id']}")
                elif actual == "RELEASED":
                    expect("status=RELEASED" in raw,
                           f"parsed RELEASED unsupported by raw output on {row['assertion_id']}")
            elif actual and actual not in DERIVED_TOKENS:
                expect(actual in raw,
                       f"diagnostic {actual!r} absent from raw output on {row['assertion_id']}")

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
    expect(ledger["total_assertion_count"] == EXPECTED_ASSERTIONS, "assertion count drift")
    expect(
        ledger["real_process_assertions"] == EXPECTED_REAL_ASSERTIONS
        and ledger["in_process_assertions"] == EXPECTED_IN_PROCESS_ASSERTIONS,
        "real/in-process assertion split drift",
    )
    for field, expected in EXPECTED_CLASSES.items():
        key = f"{field.lower()}_assertions"
        expect(ledger.get(key) == expected, f"{key} drift: {ledger.get(key)} != {expected}")
    expect(
        ledger["counterexample_assertions"] >= MIN_COUNTEREXAMPLES,
        "not enough preserved C0 counterexamples",
    )
    expect(ledger["not_executable_cases"] == EXPECTED_GAP_CASES, "not-executable count drift")

    split_brain = any(
        a["attack_case_id"] == "ATK-01" and "cooperative domain splits" in a["detail"]
        for a in assertions
    )
    expect(split_brain, "ATK-01 split-brain counterexample must be preserved under C0")
    observed = {a["parsed_actual"] for a in assertions}
    expect(any(code.startswith("CPV-02") for code in observed), "CPV-02x identity refusal missing")
    expect({"DLV-003", "DLV-004"}.issubset(observed), "DLV-003/DLV-004 refusal evidence missing")
    return ledger


def validate_sidecar(root: str, ledger: dict) -> dict:
    sidecar = read_json(root, SIDECAR)
    expect(sidecar.get("schema") == "p48-isolation-case-bindings-v1", "sidecar schema drift")
    compact = sha256_bytes(
        json.dumps(ledger, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    )
    expect(
        sidecar["generated_from"]["ledger_sha256"] == compact,
        "sidecar ledger hash binding is stale",
    )

    bindings = sidecar["bindings"]
    executed = [b for b in bindings if b["status"] == "EXECUTED"]
    gaps = [b for b in bindings if b["status"] == "NOT_EXECUTABLE_UNDER_CURRENT_HOST"]
    expect(len(executed) == EXPECTED_C0_CASES, "C0 executed case count drift")
    expect(len(gaps) == EXPECTED_GAP_CASES, "authorization-gap count drift")
    c1 = [b for b in gaps if b["condition"].startswith("C1_")]
    c2 = [b for b in gaps if b["condition"].startswith("C2_")]
    expect(len(c1) == EXPECTED_C1_GAPS, "C1 gap count drift")
    expect(len(c2) == EXPECTED_C2_GAPS, "C2 gap count drift")

    launch_ids = {row["launch_id"] for row in ledger["launches"]}
    for row in executed:
        expect(row["condition"] == CONDITION_C0, "executed row must be a C0 condition")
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
    expect(summary["attack_cases_total"] == EXPECTED_TOTAL_CASES, "attack case total drift")
    expect(summary["c1_not_executable"] == EXPECTED_C1_GAPS, "C1 summary drift")
    expect(summary["c2_not_executable"] == EXPECTED_C2_GAPS, "C2 summary drift")
    return sidecar


def validate_inventory(root: str) -> None:
    inventory = read_json(root, INVENTORY)
    expect(inventory.get("schema") == "p48-object-inventory-v1", "inventory schema drift")
    identity = inventory["captured_identity"]
    expect(identity["uid"] == CURRENT_UID, "inventory identity must be UID 1000")
    expect(identity["apparmor_profile"] == "unconfined", "inventory identity must be unconfined")
    expect(identity["cap_eff"] == "0000000000000000", "inventory CapEff must be zero")
    objects = inventory.get("objects")
    expect(isinstance(objects, list) and objects, "inventory objects missing")
    names = {row["relative_path"] for row in objects}
    for required in ("writer.lock", "p33.owner", "commit.pointer", "generations/gen-1.snap"):
        expect(required in names, f"inventory missing object {required}")
    for row in objects:
        expect(row["uid"] == CURRENT_UID and row["gid"] == CURRENT_UID,
               f"object {row['relative_path']} breaks the single-UID layout")
    ancestors = inventory.get("ancestors")
    tmp = next((row for row in ancestors if row["path"] == "/tmp" or row["path"].endswith("/tmp")), None)
    expect(tmp is not None, "inventory missing the /tmp ancestor")
    expect(tmp["mode"] == "1777" and tmp["uid"] == 0, "/tmp must remain a root-owned sticky directory")


def validate_host_and_permission_record(root: str) -> None:
    facts = read(root, HOST_FACTS)
    expect("unconfined" in facts, "host facts must record the unconfined profile")
    expect("landlock" in facts.lower(), "host facts must record Landlock availability")
    expect("CapEff: 0000000000000000" in facts, "host facts must record zero effective capabilities")
    record = read(root, PERMISSION_DOC)
    for token in PACKET_TOKENS:
        expect(token in record, f"permission-gate record must address: {token}")

    # Forbidden maturity strings must never appear in the evidence artifacts.
    for relative in (LEDGER, SIDECAR, INVENTORY):
        text = read(root, relative)
        for token in FORBIDDEN_STRINGS:
            expect(token not in text, f"forbidden claim {token} found in {relative}")


def validate(root: str) -> dict:
    ledger = validate_ledger(root)
    sidecar = validate_sidecar(root, ledger)
    validate_inventory(root)
    validate_host_and_permission_record(root)
    return {
        "launches": ledger["independent_process_starts"],
        "assertions": ledger["total_assertion_count"],
        "counterexamples": ledger["counterexample_assertions"],
        "controls": ledger["control_assertions"],
        "executed_c0_cases": sidecar["summary"]["executed_c0_cases"],
        "not_executable": sidecar["summary"]["not_executable_cases"],
        "unresolved": sidecar["summary"]["unresolved"],
    }


def forge_tree() -> str:
    """Symlinks the repo tree into a temp dir so one file can be replaced."""
    tmp = tempfile.mkdtemp(prefix="p48-validator-")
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


def write_inventory(root: str, inventory: dict) -> None:
    replace_file(root, INVENTORY, json.dumps(inventory, indent=2) + "\n")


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
    inventory = read_json(root, INVENTORY)
    if name == "p48-cloned-launch":
        clone = dict(ledger["launches"][0])
        clone["launch_id"] = "p48-launch-forged-clone"
        ledger["launches"].append(clone)
        write_ledger(root, ledger)
    elif name == "p48-forged-digest":
        ledger["launches"][0]["raw_stdout_digest"] = "0" * 64
        write_ledger(root, ledger)
    elif name == "p48-orphan-assertion":
        ledger["assertions"][0]["launch_id"] = "p48-launch-never-spawned"
        ledger["assertions"][0]["in_process"] = False
        write_ledger(root, ledger)
    elif name == "p48-mock-claimed":
        gap = next(b for b in sidecar["bindings"] if b["status"] == "NOT_EXECUTABLE_UNDER_CURRENT_HOST")
        gap["status"] = "EXECUTED"
        gap["mock_used"] = True
        gap["launch_ids"] = ["p48-launch-fake"]
        write_sidecar(root, sidecar)
    elif name == "p48-missing-authorization-gap":
        gap = next(b for b in sidecar["bindings"] if b["status"] == "NOT_EXECUTABLE_UNDER_CURRENT_HOST")
        gap.pop("reason", None)
        gap.pop("missing_authorization", None)
        write_sidecar(root, sidecar)
    elif name == "p48-suppressed-counterexample":
        ledger["assertions"] = [
            a for a in ledger["assertions"] if "cooperative domain splits" not in a["detail"]
        ]
        ledger["counterexample_assertions"] = len(
            [a for a in ledger["assertions"] if a["property_class"] == "COUNTEREXAMPLE"]
        )
        ledger["total_assertion_count"] = len(ledger["assertions"])
        write_ledger(root, ledger)
    elif name == "p48-stale-binding-hash":
        sidecar["generated_from"]["ledger_sha256"] = "0" * 64
        write_sidecar(root, sidecar)
    elif name == "p48-summary-overcount":
        ledger["independent_process_starts"] = ledger["independent_process_starts"] + 1
        write_ledger(root, ledger)
    elif name == "p48-false-raw-verified":
        ledger["launches"][0]["raw_stdout"] = ""
        write_ledger(root, ledger)
    elif name == "p48-release-ready-overclaim":
        ledger["release_readiness"] = "RELEASE_READY"
        write_ledger(root, ledger)
    elif name == "p48-forged-uid":
        # Claim the child ran as a distinct service UID (root) without a
        # single real process changing identity.
        for row in ledger["launches"]:
            row["security_domain"]["uid"] = 0
        write_ledger(root, ledger)
    elif name == "p48-hidden-attack-success":
        # Relabel a measured attacker success as cooperative protection to
        # shrink the counterexample class.
        target = next(a for a in ledger["assertions"] if a["property_class"] == "COUNTEREXAMPLE")
        target["property_class"] = "COOPERATIVE"
        write_ledger(root, ledger)
    elif name == "p48-fake-kernel-denial":
        # Fabricate an EACCES kernel denial that the raw child output never
        # reported (its raw line still says result=OK).
        target = next(a for a in ledger["assertions"] if not a["in_process"])
        target["parsed_actual"] = "EACCES"
        write_ledger(root, ledger)
    elif name == "p48-same-uid-upgrade":
        # Strip the BLOCKED wording to smuggle through a same-UID closure.
        ledger["non_claims"]["CMV-054"] = "hostile same-UID isolation established"
        write_ledger(root, ledger)
    elif name == "p48-inventory-uid-forgery":
        # Pretend the store objects already belong to a separate service UID.
        inventory["objects"][0]["uid"] = 2000
        write_inventory(root, inventory)
    else:
        raise ValueError(f"unknown negative mode {name}")
    try:
        return expect_rejected(name, root)
    finally:
        shutil.rmtree(os.path.dirname(root), ignore_errors=True)


NEGATIVE_MODES = [
    "p48-cloned-launch",
    "p48-forged-digest",
    "p48-orphan-assertion",
    "p48-mock-claimed",
    "p48-missing-authorization-gap",
    "p48-suppressed-counterexample",
    "p48-stale-binding-hash",
    "p48-summary-overcount",
    "p48-false-raw-verified",
    "p48-release-ready-overclaim",
    "p48-forged-uid",
    "p48-hidden-attack-success",
    "p48-fake-kernel-denial",
    "p48-same-uid-upgrade",
    "p48-inventory-uid-forgery",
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
        guarded = [LEDGER, SIDECAR, INVENTORY, HOST_FACTS, PERMISSION_DOC]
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
        "controls={controls} executed_c0_cases={executed_c0_cases} not_executable={not_executable} "
        "unresolved={unresolved}".format(**summary)
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
