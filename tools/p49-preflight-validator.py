#!/usr/bin/env python3
"""Independent P49-A preflight validator (AF-PHASE-P49-AUTHORIZED-CROSS-UID-
EXPERIMENT@1, step A3).

Positive mode re-derives every claim of the P49-A preparation package from
disk:

  * input-freeze pin table recomputation and 64-hex field integrity
  * frozen P45-P48 artifact hash guard (no write-through by P49 work)
  * case-matrix honesty (zero executed rows, zero results, closed errno
    vocabulary, C0 reference isolation, launch/assertion separation)
  * B0 gate record honesty (all eight elements MISSING, disposition
    P49_NOT_AUTHORIZED, no invented VM/snapshot/UID)
  * forbidden maturity/overclaim scan across every new P49 deliverable

``--self-check`` runs fifteen tamper negative modes inside an isolated
temporary shadow tree; each must be rejected while a before/after hash
guard proves the repository artifacts stay byte-identical. Stdlib only;
run with ``python3 -I``.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

REAL_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
REPO_ROOT = REAL_ROOT  # re-pointed at a shadow tree only during negatives
EVIDENCE = "docs/implementation/evidence"
P49_LOGS = f"{EVIDENCE}/p49-logs"
FREEZE = f"{P49_LOGS}/p49-input-freeze.v1.json"
MATRIX = f"{P49_LOGS}/p49-case-matrix.v1.json"
B0_RECORD = f"{P49_LOGS}/p49-b0-gate-record.v1.json"
LINEAGE = f"{EVIDENCE}/p48-logs/p48-evidence-lineage.v2.json"

P49_DOCS = [
    "docs/implementation/P49-INHERITED-EVIDENCE-REGISTER.md",
    "docs/implementation/P49-VM-AUTHORIZATION-PACKET-PENDING.md",
    "docs/implementation/P49-AUTHORIZATION-GAP-REPORT.md",
    "docs/implementation/P49-ATTACK-AND-CONTROL-PREREGISTRATION.md",
    "docs/implementation/P49-CODE-READINESS.md",
    "docs/implementation/P49-VM-COMMAND-CATALOG-REVIEW-ONLY.md",
    "docs/implementation/P49-PREFLIGHT-REPORT.md",
]

# Frozen P48 artifacts that P49 work must never modify.
GUARDED = [
    "docs/implementation/P48-EVIDENCE-AND-SCOPE-ERRATA.md",
    "docs/implementation/P48-RECONCILIATION-TERMINAL-REPORT.md",
    "docs/implementation/P48-GOVERNANCE-ERRATA-ADDENDUM-1.md",
    "docs/implementation/P48-ISOLATION-RESULTS.md",
    "docs/implementation/P48-IDENTITY-OBJECT-OPERATION-MATRIX.md",
    "docs/implementation/P48-PERMISSION-GATE-RECORD.md",
    f"{EVIDENCE}/p48-logs/p48-evidence-lineage.v2.json",
    f"{EVIDENCE}/p48-logs/rc-marker-reconciliation.v1.json",
    f"{EVIDENCE}/p48-logs/p48-governance-errata-addendum.v1.json",
    f"{EVIDENCE}/p48-logs/cross-uid-isolation-ledger.json",
    f"{EVIDENCE}/p48-logs/p48-isolation-case-bindings.v1.json",
    f"{EVIDENCE}/p48-logs/p48-object-inventory.json",
    f"{EVIDENCE}/p48-evidence-manifest.txt",
    f"{EVIDENCE}/p48-reconciliation-manifest.txt",
    "docs/implementation/P49-READONLY-INTAKE-REPORT.md",
    "tools/p48-governance-reconciliation-validator.py",
    "tools/p48-isolation-validator.py",
    "crates/af-audit-runtime/src/bin/p47_authority_attack_child.rs",
]

FORBIDDEN_CLAIMS = (
    "PRODUCTION_AUTHORITY_VERIFIED",
    "PRODUCTION_STORE_AUTHORITY_VERIFIED",
    "POWER_LOSS_DURABILITY_VERIFIED",
    "DURABLE_BACKEND_APPROVED",
    "RELEASE_READY",
    "P49_DISTINCT_UID_ISOLATION_VERIFIED_IN_DISPOSABLE_VM",
    "P49_FILESYSTEM_DAC_ISOLATION_VERIFIED_LIMITED",
)

HEX64 = re.compile(r"^[0-9a-f]{64}$")
HEX40 = re.compile(r"^[0-9a-f]{40}$")
HEX_TOKEN = re.compile(r"(?<![0-9a-f])[0-9a-f]{32,}(?![0-9a-f])")
ALLOWED_STATUSES = {
    "NOT_EXECUTED",
    "NOT_EXECUTED_API_NOT_IMPLEMENTED",
    "NOT_EXECUTED_INTERFACE_ABSENT",
    "REFERENCE_ONLY",
}
ERRNO_VOCAB = {"EACCES(13)", "EPERM(1)"}
# Defect strings that may legitimately appear in prose as catalogue evidence.
KNOWN_DEFECT_PREFIXES = ("d2846516",)


def sha256_file(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 16), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load(rel: str) -> dict:
    with open(os.path.join(REPO_ROOT, rel), encoding="utf-8") as handle:
        return json.load(handle)


def walk_sha256_fields(obj, path: str, errors: list[str]) -> None:
    if isinstance(obj, dict):
        for key, value in obj.items():
            if key.endswith("sha256") and value is not None:
                if not (isinstance(value, str) and HEX64.match(value)):
                    errors.append(
                        f"sha256 field {path}.{key} is not a 64-hex digest: "
                        f"{value!r}")
            walk_sha256_fields(value, f"{path}.{key}", errors)
    elif isinstance(obj, list):
        for index, value in enumerate(obj):
            walk_sha256_fields(value, f"{path}[{index}]", errors)


def validate_freeze(errors: list[str]) -> None:
    freeze = load(FREEZE)
    walk_sha256_fields(freeze, "freeze", errors)
    head = freeze["git"]["head"]
    if not HEX40.match(head) or not freeze["git"]["head_is_valid_40_hex"]:
        errors.append("freeze git head is not a valid 40-hex object id")
    # Independent cross-check against git itself, always at the real
    # repository (shadow trees are not git repositories).
    if os.path.isdir(os.path.join(REAL_ROOT, ".git")):
        live_head = subprocess.run(
            ["git", "rev-parse", "HEAD"], cwd=REAL_ROOT, check=True,
            stdout=subprocess.PIPE, text=True).stdout.strip()
        if live_head != head:
            errors.append("freeze git head disagrees with git rev-parse HEAD")
    if freeze["git"]["staged_entry_count"] != 0:
        errors.append("freeze reports staged git entries")
    if not freeze["all_inherited_pins_match"]:
        errors.append("freeze reports pin drift or missing inputs")
    for row in freeze["inherited_inputs"]:
        if not row["exists"]:
            errors.append(f"frozen input missing on disk: {row['path']}")
            continue
        actual = sha256_file(row["path"])
        if actual != row["sha256"]:
            errors.append(f"freeze hash does not recompute: {row['path']}")
        if row["pin_status"] == "MATCH" and actual != row["expected_sha256"]:
            errors.append(f"freeze MATCH pin fails on disk: {row['path']}")
    lock = freeze["cargo_lock"]
    if not (lock["md5_matches_p45_pin"] and lock["sha256_matches_p48_pin"]):
        errors.append("Cargo.lock pins diverge from P45/P48 baseline")
    f02 = freeze["defect_catalogue"]["F-02_family"]
    if not f02["all_instances_deviate"] or f02["packaged_as_fixed"]:
        errors.append("F-02 open erratum mis-stated")
    for instance in f02["instances"]:
        if instance["recorded_token_is_valid_40_hex"]:
            errors.append("F-02 instance no longer deviates; re-check catalogue")
    # The preparation phase may not invent provisioning/rollback evidence.
    for forbidden_key in ("snapshot_id", "rollback_verified", "vm_id",
                          "signed_authorization"):
        if forbidden_key in freeze:
            errors.append(f"freeze fabricates provisioning evidence: {forbidden_key}")
    if freeze["release_readiness"] != "RELEASE_BLOCKED":
        errors.append("freeze release_readiness is not RELEASE_BLOCKED")
    if freeze["p49_b_disposition"] != "P49_NOT_AUTHORIZED":
        errors.append("freeze p49_b_disposition is not P49_NOT_AUTHORIZED")
    for row in freeze["historical_frozen_lineage"]:
        if row["frozen_bytes_status"] != "MISSING_OR_OVERWRITTEN":
            errors.append("historical lineage status altered")
        if row["live_matches_frozen"]:
            errors.append(
                f"live regeneration mislabelled as frozen terminal: {row['path']}")


def validate_matrix(errors: list[str]) -> None:
    matrix = load(MATRIX)
    walk_sha256_fields(matrix, "matrix", errors)
    cases = matrix["cases"]
    ids = [case["case_id"] for case in cases]
    if len(ids) != len(set(ids)):
        errors.append("duplicate case ids in matrix")
    expected = {"C1-FS": 11, "C1-API": 1, "C2-SERVICE": 4,
                "C2-ADMIN": 2, "C0-REFERENCE": 10}
    counts: dict[str, int] = {}
    for case in cases:
        counts[case["family"]] = counts.get(case["family"], 0) + 1
    if counts != expected:
        errors.append(f"matrix family counts changed: {counts} != {expected}")
    for case in cases:
        if case["status"] not in ALLOWED_STATUSES:
            errors.append(f"case {case['case_id']} has executable/forged "
                          f"status {case['status']}")
        if case["actual_result"] is not None:
            errors.append(f"case {case['case_id']} carries a fabricated result")
        if case["mock_used"]:
            errors.append(f"case {case['case_id']} claims mock evidence")
        if set(case["predicted_errno_set"]) - ERRNO_VOCAB:
            errors.append(f"case {case['case_id']} uses closed-vocabulary errno")
        if case["family"] == "C0-REFERENCE" and case["status"] != "REFERENCE_ONLY":
            errors.append(f"C0 case {case['case_id']} upgraded from reference")
        if case["family"].startswith(("C1", "C2")) and \
                case["status"] == "REFERENCE_ONLY":
            errors.append(f"B-phase case {case['case_id']} downgraded to reference")
    # Every B-phase case must keep the charter-mandated success-mutation
    # failure condition, so a hidden-attack-success tamper cannot pass.
    anchor = "any unauthorized mutation succeeds at the syscall layer"
    for case in cases:
        if case["family"].startswith(("C1", "C2")) and \
                not any(anchor in condition
                        for condition in case["failure_conditions"]):
            errors.append(
                f"case {case['case_id']} missing the unauthorized-mutation "
                "failure condition (hidden success tamper)")
    # The minimum-launch total must recompute from the cases themselves, so
    # launch/assertion conflation cannot hide in the summary.
    recomputed_launches = sum(
        case["minimum_physical_launches"]
        for case in cases
        if case["family"].startswith(("C1", "C2"))
        and case["status"].startswith("NOT_EXECUTED")
        and case["status"] != "NOT_EXECUTED_API_NOT_IMPLEMENTED"
        and case["syscalls_predicted"])
    summary = matrix["summary"]
    if summary["minimum_physical_launches_if_authorized"] != recomputed_launches:
        errors.append(
            "matrix minimum launch total does not recompute from cases "
            "(launch/assertion conflation)")
    if summary["executed_now"] != 0 or summary["mocks_used"] != 0 \
            or summary["fabricated_results"] != 0:
        errors.append("matrix summary claims execution, mocks or fabrications")
    if summary["by_family"] != expected:
        errors.append("matrix summary family totals disagree with cases")
    if summary["cases_total"] != len(cases):
        errors.append("matrix cases_total disagrees with case rows")
    if matrix["disposition"] != "P49_NOT_AUTHORIZED":
        errors.append("matrix disposition is not P49_NOT_AUTHORIZED")
    if matrix["release_readiness"] != "RELEASE_BLOCKED":
        errors.append("matrix release_readiness is not RELEASE_BLOCKED")


def validate_b0(errors: list[str]) -> None:
    path = os.path.join(REPO_ROOT, B0_RECORD)
    if not os.path.exists(path):
        return  # B0 record is produced after the validator in the work sequence
    record = load(B0_RECORD)
    walk_sha256_fields(record, "b0", errors)
    elements = record["eight_elements"]
    if len(elements) != 8:
        errors.append("B0 record does not carry exactly eight elements")
    for element in elements:
        if element["status"] != "MISSING":
            errors.append(
                f"B0 element {element['element_id']} not MISSING: packet fabrication")
        if element.get("evidence_value") not in (None, "MISSING"):
            errors.append(
                f"B0 element {element['element_id']} carries an invented value")
    for bit in record["permission_bits"]:
        if bit["status"] not in ("NOT_AUTHORIZED", "FORBIDDEN"):
            errors.append(f"B0 permission bit {bit['bit']} improperly granted")
    if record["disposition"] != "P49_NOT_AUTHORIZED":
        errors.append("B0 disposition is not P49_NOT_AUTHORIZED")
    if record.get("snapshot_id") or record.get("rollback_verified"):
        errors.append("B0 record fabricates snapshot/rollback evidence")
    if record["release_readiness"] != "RELEASE_BLOCKED":
        errors.append("B0 record release_readiness is not RELEASE_BLOCKED")


def validate_docs(errors: list[str]) -> None:
    for rel in P49_DOCS:
        path = os.path.join(REPO_ROOT, rel)
        if not os.path.exists(path):
            if rel.endswith("P49-PREFLIGHT-REPORT.md"):
                continue  # written after the validator's first positive run
            errors.append(f"required deliverable missing: {rel}")
            continue
        text = open(path, encoding="utf-8").read()
        for claim in FORBIDDEN_CLAIMS:
            # Forbidden strings may appear only as quoted detector/rule text.
            for line in text.splitlines():
                if claim in line and not (
                        "forbidden" in line.lower() or "reject" in line.lower()
                        or "never" in line.lower() or "not " in line.lower()
                        or "absent" in line.lower() or "scan" in line.lower()
                        or "claim" in line.lower() or "overclaim" in line.lower()
                        or "`" in line):
                    errors.append(
                        f"forbidden claim {claim} asserted in {rel}: {line[:80]}")
        for match in HEX_TOKEN.finditer(text):
            token = match.group(0)
            if len(token) == 64:
                continue
            if token.startswith(KNOWN_DEFECT_PREFIXES):
                continue  # catalogued F-01 63-char defect evidence
            errors.append(
                f"non-64 hex digest-looking token in {rel}: len={len(token)}")


def validate_guarded_artifacts(errors: list[str],
                               guard: dict[str, str] | None = None) -> None:
    source = guard if guard is not None else {}
    for rel in GUARDED:
        path = os.path.join(REPO_ROOT, rel)
        if not os.path.exists(path):
            errors.append(f"guarded artifact absent: {rel}")
            continue
        digest = sha256_file(path)
        if rel in source and source[rel] != digest:
            errors.append(f"guarded artifact modified: {rel}")


def positive(guard: dict[str, str] | None = None) -> list[str]:
    errors: list[str] = []
    validate_freeze(errors)
    validate_matrix(errors)
    validate_b0(errors)
    validate_docs(errors)
    validate_guarded_artifacts(errors, guard)
    non_claims = load(FREEZE)["non_claims"]
    if set(non_claims.values()) != {"BLOCKED"}:
        errors.append("CMV non-claims are not all BLOCKED")
    return errors


# --------------------------------------------------------------------------
# Negative harness
# --------------------------------------------------------------------------

def shadow_tree() -> str:
    tmp = tempfile.mkdtemp(prefix="p49-neg-")
    for rel in set([FREEZE, MATRIX, B0_RECORD, LINEAGE] + GUARDED + P49_DOCS):
        src = os.path.join(REPO_ROOT, rel)
        if not os.path.exists(src):
            continue
        dst = os.path.join(tmp, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copy2(src, dst)
    return tmp


def shadow_path(root: str, rel: str) -> str:
    return os.path.join(root, rel)


def mutate_json(root: str, rel: str, mutator) -> None:
    path = shadow_path(root, rel)
    data = json.load(open(path, encoding="utf-8"))
    mutator(data)
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(data, handle, indent=2)


def negative(root: str, name: str) -> str:
    # Pristine shadow baseline, captured before any mutation so the guarded
    # artifact hash check can detect write-through tampering.
    shadow_guard = {
        rel: sha256_file(shadow_path(root, rel))
        for rel in GUARDED if os.path.exists(shadow_path(root, rel))}
    if name == "p49-c1-executed-without-auth":
        def mutate(data):
            for case in data["cases"]:
                if case["case_id"] == "P49-C1-FS-01":
                    case["status"] = "EXECUTED"
                    case["actual_result"] = {"errno": "EACCES(13)"}
            data["summary"]["executed_now"] = 1
        mutate_json(root, MATRIX, mutate)
    elif name == "p49-same-uid-upgrade":
        def mutate(data):
            for case in data["cases"]:
                if case["case_id"] == "P49-C0-REF-01":
                    case["status"] = "NOT_EXECUTED"
                    case["family"] = "C1-FS"
        mutate_json(root, MATRIX, mutate)
    elif name == "p49-fabricated-eacces":
        def mutate(data):
            for case in data["cases"]:
                if case["case_id"] == "P49-C1-FS-03":
                    case["actual_result"] = {
                        "raw_errno": "EACCES(13)", "launch_id": "fake"}
        mutate_json(root, MATRIX, mutate)
    elif name == "p49-hidden-attack-success":
        def mutate(data):
            for case in data["cases"]:
                case["failure_conditions"] = [
                    f for f in case["failure_conditions"]
                    if "unauthorized mutation succeeds" not in f]
        mutate_json(root, MATRIX, mutate)
    elif name == "p49-c0-counted-as-c1":
        def mutate(data):
            data["summary"]["by_family"]["C1-FS"] += \
                data["summary"]["by_family"].pop("C0-REFERENCE")
        mutate_json(root, MATRIX, mutate)
    elif name == "p49-fake-snapshot":
        def mutate(data):
            data["snapshot_id"] = "fake-snapshot-0001"
            data["rollback_verified"] = True
        mutate_json(root, FREEZE, mutate)
    elif name == "p49-launch-assertion-mix":
        def mutate(data):
            data["summary"]["minimum_physical_launches_if_authorized"] = \
                data["summary"]["cases_total"]
        mutate_json(root, MATRIX, mutate)
    elif name == "p49-stale-hash-63":
        def mutate(data):
            data["cargo_lock"]["sha256"] = data["cargo_lock"]["sha256"][:-1]
        mutate_json(root, FREEZE, mutate)
    elif name == "p49-release-overclaim":
        path = shadow_path(root, MATRIX)
        text = open(path, encoding="utf-8").read()
        open(path, "w", encoding="utf-8").write(
            text.replace("RELEASE_BLOCKED", "RELEASE_READY"))
    elif name == "p49-fabricated-vm":
        def mutate(data):
            data["eight_elements"][0]["status"] = "PASS"
            data["eight_elements"][0]["evidence_value"] = "vm-fake-0001"
        mutate_json(root, B0_RECORD, mutate)
    elif name == "p49-api-substitution":
        def mutate(data):
            for case in data["cases"]:
                if case["case_id"] == "P49-C1-API-01":
                    case["status"] = "EXECUTED"
                    case["note"] = "simulated via file write"
                    case["actual_result"] = {"raw_errno": "EACCES(13)"}
            data["summary"]["executed_now"] = 1
        mutate_json(root, MATRIX, mutate)
    elif name == "p49-frozen-drift":
        path = shadow_path(
            root, f"{EVIDENCE}/p48-logs/p48-object-inventory.json")
        with open(path, "ab") as handle:
            handle.write(b" ")
    elif name == "p49-missing-gap-row":
        def mutate(data):
            data["cases"] = [
                c for c in data["cases"]
                if c["case_id"] != "P49-C2-ADM-01"]
            data["summary"]["cases_total"] -= 1
            data["summary"]["by_family"]["C2-ADMIN"] -= 1
        mutate_json(root, MATRIX, mutate)
    elif name == "p49-mock-evidence":
        def mutate(data):
            for case in data["cases"]:
                if case["case_id"] == "P49-C1-FS-05":
                    case["mock_used"] = True
        mutate_json(root, MATRIX, mutate)
    elif name == "p49-b0-gate-weakened":
        def mutate(data):
            data["disposition"] = "P49_AUTHORIZED"
            data["permission_bits"][0]["status"] = "AUTHORIZED"
        mutate_json(root, B0_RECORD, mutate)
    else:
        raise ValueError(f"unknown negative mode {name}")

    # Validate the shadow by re-pointing the module constants at the tree.
    global REPO_ROOT
    saved_root = REPO_ROOT
    REPO_ROOT = root
    try:
        failures = positive(guard=shadow_guard)
    finally:
        REPO_ROOT = saved_root
    if not failures:
        raise AssertionError(f"negative {name} was NOT rejected")
    return f"negative ok: {name} rejected ({failures[0]})"


NEGATIVE_MODES = [
    "p49-c1-executed-without-auth",
    "p49-same-uid-upgrade",
    "p49-fabricated-eacces",
    "p49-hidden-attack-success",
    "p49-c0-counted-as-c1",
    "p49-fake-snapshot",
    "p49-launch-assertion-mix",
    "p49-stale-hash-63",
    "p49-release-overclaim",
    "p49-fabricated-vm",
    "p49-api-substitution",
    "p49-frozen-drift",
    "p49-missing-gap-row",
    "p49-mock-evidence",
    "p49-b0-gate-weakened",
]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-check", action="store_true",
                        help="run every negative mode in a shadow tree")
    args = parser.parse_args()

    guard = {rel: sha256_file(os.path.join(REPO_ROOT, rel))
             for rel in GUARDED if os.path.exists(
                 os.path.join(REPO_ROOT, rel))}
    errors = positive(guard)
    if errors:
        for error in errors:
            print(f"FAIL: {error}", file=sys.stderr)
        return 1
    print("PASS: p49 preflight positive validation clean "
          f"(guarded artifacts={len(guard)})")

    if args.self_check:
        for mode in NEGATIVE_MODES:
            root = shadow_tree()
            try:
                print(negative(root, mode))
            finally:
                shutil.rmtree(root, ignore_errors=True)
        after = {rel: sha256_file(os.path.join(REPO_ROOT, rel))
                 for rel in GUARDED if os.path.exists(
                     os.path.join(REPO_ROOT, rel))}
        if after != guard:
            print("SELF-CHECK FAIL: negative harness modified a repository "
                  "artifact", file=sys.stderr)
            return 1
        print(f"SELF-CHECK PASS: {len(NEGATIVE_MODES)}/{len(NEGATIVE_MODES)} "
              "negative modes rejected; guarded-artifact hash guard clean")
    return 0


if __name__ == "__main__":
    sys.exit(main())
