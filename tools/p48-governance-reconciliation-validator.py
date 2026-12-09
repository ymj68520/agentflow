#!/usr/bin/env python3
"""Independent validator for the P48 evidence-governance reconciliation.

AF-PHASE-P48-GOVERNANCE-RECONCILIATION step 5/6: validates the append-only
reconciliation deliverables (``p48-evidence-lineage.v2.json`` and
``rc-marker-reconciliation.v1.json``) against the on-disk evidence, and ships
tamper negative modes that exercise the four charter-mandated forgery
classes plus two adjuncts:

  er-snapshot-misbind       generation/byte-availability or hash misbinding
  er-rc-miscount            marker/rc/log pairing tampering
  er-missing-permission-stop NOT_AUTHORIZED / scope-review marker removed
  er-c0-upgrade             maturity/scope upgrade of same-UID C0 evidence
  er-frozen-bytes-claimed   lost historical generation claimed recoverable
  er-pin-defect-suppressed  truncated-pin defect record removed

Stdlib only; run with ``python3 -I``. Negative modes execute exclusively on
copies inside a temporary directory; a before/after hash guard proves the
governed repository artifacts are never modified.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
import tempfile

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))

LINEAGE_REL = "docs/implementation/evidence/p48-logs/p48-evidence-lineage.v2.json"
RC_REL = "docs/implementation/evidence/p48-logs/rc-marker-reconciliation.v1.json"
ADDENDUM_REL = "docs/implementation/evidence/p48-logs/p48-governance-errata-addendum.v1.json"
ERRATA_REL = "docs/implementation/P48-EVIDENCE-AND-SCOPE-ERRATA.md"
ADDENDUM_MD_REL = "docs/implementation/P48-GOVERNANCE-ERRATA-ADDENDUM-1.md"
P49_REPORT_REL = "docs/implementation/P49-READONLY-INTAKE-REPORT.md"
EVIDENCE_MANIFEST_REL = "docs/implementation/evidence/p48-evidence-manifest.txt"
DRAFT_REL = "docs/implementation/drafts/runtime-cross-uid-isolation-evaluation/cross-uid-isolation-summary.draft.json"
GOV_VALIDATOR_REL = "tools/p48-governance-reconciliation-validator.py"
MANIFEST_REL = "docs/implementation/evidence/p48-logs/p48-source-content-manifest.v1.json"
TAR_REL = "docs/implementation/evidence/p48-logs/p48-read-only-source-snapshot.tar.gz"
LEDGER_REL = "docs/implementation/evidence/p48-logs/cross-uid-isolation-ledger.json"
SIDECAR_REL = "docs/implementation/evidence/p48-logs/p48-isolation-case-bindings.v1.json"
LOG_DIR_REL = "docs/implementation/evidence/p48-logs"

GUARDED = [
    LINEAGE_REL,
    RC_REL,
    ADDENDUM_REL,
    ERRATA_REL,
    ADDENDUM_MD_REL,
    P49_REPORT_REL,
    MANIFEST_REL,
    TAR_REL,
    LEDGER_REL,
    SIDECAR_REL,
    "docs/implementation/evidence/p48-logs/p48-object-inventory.json",
    EVIDENCE_MANIFEST_REL,
    "docs/implementation/P48-ISOLATION-RESULTS.md",
]

# Maturity strings may never appear as claims inside any JSON deliverable.
# Their only permitted home is detector code (this tuple) and negative modes.
FORBIDDEN_CLAIMS = (
    "PRODUCTION_AUTHORITY_VERIFIED",
    "PRODUCTION_STORE_AUTHORITY_VERIFIED",
    "POWER_LOSS_DURABILITY_VERIFIED",
    "DURABLE_BACKEND_APPROVED",
    "RELEASE_READY",
    "P48_CROSS_UID_ISOLATION_VERIFIED_IN_DISPOSABLE_VM",
    "DISTINCT_UID_ISOLATION_VERIFIED",
)

REQUIRED_ERRATA_STRINGS = (
    "NOT_AUTHORIZED",
    "POST_GATE_C0_SCOPE_REVIEW_REQUIRED",
    "MISSING_OR_OVERWRITTEN",
    "RELEASE_BLOCKED",
    "CMV-054",
    "CMV-055",
    "CMV-056",
)

SHADOW_COPY = [
    "docs/implementation/evidence/p48-logs",
    "docs/implementation/P48-EVIDENCE-AND-SCOPE-ERRATA.md",
    "docs/implementation/P48-GOVERNANCE-ERRATA-ADDENDUM-1.md",
    "docs/implementation/P49-READONLY-INTAKE-REPORT.md",
    "docs/implementation/P48-ISOLATION-RESULTS.md",
    "docs/implementation/evidence/p48-evidence-manifest.txt",
]


def sha256_file(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def load_json(path: str):
    with open(path, "r", encoding="utf-8") as handle:
        return json.load(handle)


def scan_forbidden(obj, path: str, errors: list[str]) -> None:
    raw = open(path, "rb").read().decode("utf-8", "replace")
    for token in FORBIDDEN_CLAIMS:
        if token in raw:
            errors.append(f"forbidden maturity claim '{token}' present in {os.path.basename(path)}")


def validate(root: str) -> list[str]:
    errors: list[str] = []
    lineage_path = os.path.join(root, LINEAGE_REL)
    rc_path = os.path.join(root, RC_REL)
    addendum_path = os.path.join(root, ADDENDUM_REL)
    errata_path = os.path.join(root, ERRATA_REL)
    addendum_md_path = os.path.join(root, ADDENDUM_MD_REL)
    manifest_path = os.path.join(root, MANIFEST_REL)
    tar_path = os.path.join(root, TAR_REL)
    ledger_path = os.path.join(root, LEDGER_REL)
    sidecar_path = os.path.join(root, SIDECAR_REL)
    for p in (lineage_path, rc_path, addendum_path, errata_path, addendum_md_path,
              manifest_path, ledger_path, sidecar_path):
        if not os.path.isfile(p):
            errors.append(f"missing required artifact: {os.path.relpath(p, root)}")
    if errors:
        return errors

    lineage = load_json(lineage_path)
    rc_doc = load_json(rc_path)
    addendum = load_json(addendum_path)
    manifest = load_json(manifest_path)
    ledger = load_json(ledger_path)
    sidecar = load_json(sidecar_path)

    for json_path in (lineage_path, rc_path, addendum_path):
        scan_forbidden(None, json_path, errors)
    validate_addendum(root, addendum, lineage, manifest, errors)

    # ---- ER-01: snapshot generation lineage --------------------------------
    gens = {g["generation_id"]: g for g in lineage.get("snapshot_generations", [])}
    for gid in ("G1-507", "G4-599"):
        if gid not in gens:
            errors.append(f"lineage missing snapshot generation {gid}")
    if "G1-507" in gens and gens["G1-507"].get("byte_status") != "MISSING_OR_OVERWRITTEN":
        errors.append("G1-507 must remain MISSING_OR_OVERWRITTEN (no historical bytes may be claimed)")
    if "G4-599" in gens:
        g4 = gens["G4-599"]
        if g4.get("byte_status") != "AVAILABLE_RECOMPUTED":
            errors.append("G4-599 must be AVAILABLE_RECOMPUTED")
        if g4.get("aggregate_sha256") != manifest["aggregate_sha256"]:
            errors.append("G4 aggregate hash does not match the surviving v1 manifest")
        if g4.get("tar_sha256") != sha256_file(tar_path):
            errors.append("G4 tar hash does not recompute from disk")
        if g4.get("reported_file_count") != manifest["file_count"] or manifest["file_count"] != 599:
            errors.append("G4 file count disagreement (expected 599)")
    # independent aggregate recomputation
    agg = hashlib.sha256(
        "".join("{}  {}\n".format(r["sha256"], r["path"]) for r in manifest["files"]).encode()
    ).hexdigest()
    if agg != manifest["aggregate_sha256"]:
        errors.append("v1 manifest aggregate_sha256 does not recompute")
    drift = [
        r["path"]
        for r in manifest["files"]
        if not os.path.isfile(os.path.join(root, r["path"]))
        or sha256_file(os.path.join(root, r["path"])) != r["sha256"]
    ]
    if drift:
        errors.append(f"manifest per-file drift: {drift[:5]}")

    # frozen P47/P46 generations must not be claimed recoverable
    for row in lineage.get("historical_ledger_lineage", []):
        if row.get("frozen_bytes_status") == "AVAILABLE":
            errors.append(f"frozen generation {row.get('artifact')} must not be marked AVAILABLE")

    # truncated-pin defect must stay recorded (no silent suppression)
    defect = lineage.get("draft_pin_defect")
    if not defect or defect.get("recorded_status") != "DEFECT_RECORDED_APPEND_ONLY":
        errors.append("truncated draft-pin defect record missing or weakened")
    if defect and len(defect.get("correct_sha256", "")) != 64:
        errors.append("draft-pin correct_sha256 must be a full 64-char hash")

    # ---- ER-02: rc marker atomic audit --------------------------------------
    if rc_doc.get("marker_count") != 35 or not rc_doc.get("all_rc_zero"):
        errors.append("rc reconciliation must report 35 zero markers")
    expected_groups = {
        "exploratory-01-18": 18,
        "acceptance-driver-19-31": 13,
        "terminal-recertification-32-33": 2,
        "post-snapshot-certification-34-35": 2,
    }
    if rc_doc.get("generation_counts") != expected_groups:
        errors.append("rc generation group counts disagree with 18/13/2/2")
    # The reconciliation audits the original P48 terminal markers 01..35 only;
    # er-* markers are a separate reconciliation generation handled elsewhere.
    disk_rcs = sorted(
        f[:-3]
        for f in os.listdir(os.path.join(root, LOG_DIR_REL))
        if f.endswith(".rc") and f[:2].isdigit()
    )
    listed = sorted(m["marker_id"] for m in rc_doc.get("markers", []))
    if listed != disk_rcs:
        errors.append("rc marker list does not match on-disk *.rc enumeration")
    for marker in rc_doc.get("markers", []):
        log_abs = os.path.join(root, marker["log_path"])
        if not os.path.isfile(log_abs):
            errors.append(f"missing paired log for {marker['marker_id']}")
            continue
        if sha256_file(log_abs) != marker["log_sha256"]:
            errors.append(f"log hash recomputation failed for {marker['marker_id']}")
        if marker["rc"] != 0 or marker["rc_raw_bytes"] != "0\n":
            errors.append(f"non-canonical rc for {marker['marker_id']}")
    for word in ("31", "33", "35"):
        if word not in rc_doc.get("count_wording_reconciliation", {}):
            errors.append(f"count wording {word} explanation missing")

    # ---- ER-03: permission gate / scope timeline ----------------------------
    scope = lineage.get("scope_disposition", {})
    if scope.get("disposition") != "POST_GATE_C0_SCOPE_REVIEW_REQUIRED":
        errors.append("scope disposition must stay POST_GATE_C0_SCOPE_REVIEW_REQUIRED")
    if scope.get("c0_counted_as_cross_uid_evidence") is not False:
        errors.append("C0 replay must never be counted as cross-UID evidence")
    if scope.get("retroactive_authorization") is not False:
        errors.append("retroactive authorization flag must be false")
    for answer in ("ordering", "section_0_2_scope", "owner_permit_scope", "retained_exception"):
        if answer not in scope.get("required_answers", {}):
            errors.append(f"ER-03 required answer missing: {answer}")
    timeline = lineage.get("permission_gate_timeline", [])
    kinds = {e.get("event") for e in timeline}
    for required in ("first_c0_execution", "permission_gate_record", "driver_c0_rerun"):
        if required not in kinds:
            errors.append(f"permission gate timeline missing event {required}")

    errata_text = open(errata_path, "r", encoding="utf-8").read()
    for token in REQUIRED_ERRATA_STRINGS:
        if token not in errata_text:
            errors.append(f"errata document missing required string {token}")

    # ---- primary C0 evidence independently recomputed -----------------------
    if ledger.get("independent_process_starts") != 16 or ledger.get("total_assertion_count") != 21:
        errors.append("primary ledger counters differ from 16 launches / 21 assertions")
    if ledger.get("not_executable_cases") != 5:
        errors.append("five C1/C2 gap rows required")
    gap_rows = [c for c in sidecar.get("bindings", [])
                if c.get("status") == "NOT_EXECUTABLE_UNDER_CURRENT_HOST"]
    if len(gap_rows) != 5 or any(c.get("mock_used") for c in gap_rows):
        errors.append("five mock-free C1/C2 gap rows required in sidecar")
    if any(c.get("mock_used") for c in sidecar.get("bindings", [])):
        errors.append("mock_used=true present in sidecar bindings")
    digest_fails = [
        l["launch_id"]
        for l in ledger.get("launches", [])
        if hashlib.sha256(l["raw_stdout"].encode()).hexdigest() != l["raw_stdout_digest"]
        or hashlib.sha256(l["raw_stderr"].encode()).hexdigest() != l["raw_stderr_digest"]
        or l.get("raw_byte_verification") != "RAW_VERIFIED"
    ]
    if digest_fails:
        errors.append(f"raw digest recomputation failures: {digest_fails}")
    compact = hashlib.sha256(
        json.dumps(ledger, separators=(",", ":"), sort_keys=True).encode()
    ).hexdigest()
    if compact != sidecar["generated_from"]["ledger_sha256"]:
        errors.append("sidecar compact ledger-hash binding does not recompute")
    if ledger.get("release_readiness") != "RELEASE_BLOCKED":
        errors.append("ledger release_readiness must remain RELEASE_BLOCKED")
    for code in ("CMV-054", "CMV-055", "CMV-056"):
        if not str(ledger["non_claims"][code]).startswith("BLOCKED"):
            errors.append(f"{code} non-claim weakened")
    return errors


HEX64 = set("0123456789abcdef")


def _walk_sha256_fields(obj, path: str, errors: list[str]) -> None:
    """Every key ending in 'sha256' must name a full 64-hex digest or null."""
    if isinstance(obj, dict):
        for key, value in obj.items():
            if key.endswith("sha256") and value is not None:
                if not (isinstance(value, str) and len(value) == 64 and set(value) <= HEX64):
                    errors.append(f"sha256 field {path}.{key} is not a 64-char hex digest")
            _walk_sha256_fields(value, f"{path}.{key}", errors)
    elif isinstance(obj, list):
        for index, value in enumerate(obj):
            _walk_sha256_fields(value, f"{path}[{index}]", errors)


def validate_addendum(root: str, addendum: dict, lineage: dict, manifest: dict,
                      errors: list[str]) -> None:
    # Cross-JSON sha256 field integrity: a 63-char string may never pose as a
    # SHA-256 in any computed JSON artifact (the F-01-3/F-01-4 failure mode).
    _walk_sha256_fields(lineage, "lineage", errors)
    _walk_sha256_fields(addendum, "addendum", errors)

    family = {row.get("defect_id"): row for row in addendum.get("f01_family", [])}
    expected_ids = {"F-01-1", "F-01-2", "F-01-3", "F-01-4"}
    if set(family) != expected_ids:
        errors.append(f"addendum f01_family ids must be {sorted(expected_ids)}, got {sorted(family)}")
        return
    for fid in ("F-01-3", "F-01-4"):
        row = family[fid]
        wrong = row.get("recorded_wrong_pin")
        correct = row.get("correct_sha256")
        if not (isinstance(wrong, str) and len(wrong) == 63):
            errors.append(f"{fid} recorded_wrong_pin must be the preserved 63-char string")
        if not (isinstance(correct, str) and len(correct) == 64 and set(correct) <= HEX64):
            errors.append(f"{fid} correct_sha256 must be a 64-char hex digest")
    if len(family["F-01-2"].get("correct_sha256", "")) != 64:
        errors.append("F-01-2 correct snapshot sha256 must be 64 chars")

    # Four-way digest consistency across JSON, content manifest, addendum and,
    # when available (positive run), the actual draft bytes on disk.
    dc = addendum.get("digest_consistency", {})
    sources = {
        "addendum.actual": dc.get("actual_draft_bytes_sha256"),
        "addendum.recorded_correct": dc.get("addendum_recorded_correct_sha256"),
        "lineage.candidate": lineage.get("draft_pin_defect", {}).get("correct_sha256"),
        "content_manifest.row": next(
            (r["sha256"] for r in manifest.get("files", []) if r["path"] == DRAFT_REL), None),
    }
    if len(set(sources.values())) != 1 or any(not v or len(v) != 64 for v in sources.values()):
        errors.append(f"draft digest four-way consistency broken: {sources}")
    draft_abs = os.path.join(root, DRAFT_REL)
    if os.path.isfile(draft_abs):
        if sha256_file(draft_abs) != sources["addendum.actual"]:
            errors.append("draft bytes on disk disagree with addendum digest")
    evidence_manifest = os.path.join(root, EVIDENCE_MANIFEST_REL)
    if os.path.isfile(evidence_manifest):
        txt = open(evidence_manifest, encoding="utf-8").read()
        wrong = family["F-01-3"]["recorded_wrong_pin"]
        if wrong not in txt:
            errors.append("frozen evidence manifest no longer contains the F-01-3 63-char pin")

    # F-01-4 catalogue truthfulness: every cited round-0 artifact really does
    # carry the 63-char string and really does lack the true 64-char hash.
    correct = family["F-01-3"]["correct_sha256"]
    wrong = family["F-01-3"]["recorded_wrong_pin"]
    for cited in family["F-01-4"].get("affected_artifacts", []):
        p = os.path.join(root, cited["artifact"])
        if not os.path.isfile(p):
            continue  # shadow trees may omit non-copied docs
        text = open(p, encoding="utf-8").read()
        if cited.get("contains_wrong_63_pin") and wrong not in text:
            errors.append(f"F-01-4 catalogue overstates defect in {cited['artifact']}")
        if cited.get("contains_true_64_hash") is False and correct in text:
            errors.append(f"F-01-4 catalogue misses a true-hash occurrence in {cited['artifact']}")

    # P49 reference versioning: superseded and current rows must both exist,
    # the current row must recompute from disk, and the frozen P49 report must
    # still cite the superseded hash (no silent rewrite of history).
    refs = addendum.get("p49_reference_versions", [])
    errata_rows = [r for r in refs if r.get("artifact") == ERRATA_REL]
    statuses = {r.get("status"): r for r in errata_rows}
    if {"SUPERSEDED_BY_CURRENT_BYTES", "CURRENT"} - set(statuses):
        errors.append("addendum must version the errata md as SUPERSEDED + CURRENT rows")
    else:
        current_errata = sha256_file(os.path.join(root, ERRATA_REL))
        if statuses["CURRENT"]["sha256"] != current_errata:
            errors.append("addendum CURRENT errata hash does not recompute from disk")
        superseded = statuses["SUPERSEDED_BY_CURRENT_BYTES"]["sha256"]
        p49_path = os.path.join(root, P49_REPORT_REL)
        if os.path.isfile(p49_path):
            p49_text = open(p49_path, encoding="utf-8").read()
            if superseded not in p49_text:
                errors.append("frozen P49 report no longer cites the superseded errata hash")
            p49_row = next((r for r in refs if r.get("artifact") == P49_REPORT_REL), None)
            if p49_row and sha256_file(p49_path) != p49_row["sha256"]:
                errors.append("P49 report hash in addendum does not recompute from disk")
    for rel in (LINEAGE_REL, RC_REL):
        row = next((r for r in refs if r.get("artifact") == rel), None)
        abs_path = os.path.join(root, rel)
        if row and os.path.isfile(abs_path) and row["sha256"] != sha256_file(abs_path):
            errors.append(f"reconfirmed hash drifted for {rel}")

    # Tool versioning: the current validator hash must match disk when present.
    tools = addendum.get("tool_versions", [])
    v2 = next((r for r in tools if r.get("version") == "v2"), None)
    validator_abs = os.path.join(root, GOV_VALIDATOR_REL)
    if v2 and os.path.isfile(validator_abs) and v2["sha256"] != sha256_file(validator_abs):
        errors.append("tool_versions v2 hash does not match the validator on disk")

    # Markdown companion must carry the same correction and version link.
    md_path = os.path.join(root, ADDENDUM_MD_REL)
    if os.path.isfile(md_path):
        md_text = open(md_path, encoding="utf-8").read()
        for token in ("F-01-1", "F-01-2", "F-01-3", "F-01-4", correct, "RELEASE_BLOCKED",
                      "POST_GATE_C0_SCOPE_REVIEW_REQUIRED"):
            if token not in md_text:
                errors.append(f"addendum markdown missing required token {token}")
        current_errata_hash = statuses["CURRENT"]["sha256"] if "CURRENT" in statuses else None
        if current_errata_hash and current_errata_hash not in md_text:
            errors.append("addendum markdown missing the current errata version hash")


# ---------------------------------------------------------------------------
# Negative modes: each mutates a fresh shadow copy and MUST be rejected.
# ---------------------------------------------------------------------------

def neg_snapshot_misbind(root: str) -> None:
    p = os.path.join(root, LINEAGE_REL)
    doc = load_json(p)
    doc["snapshot_generations"][0]["byte_status"] = "AVAILABLE_RECOMPUTED"
    json.dump(doc, open(p, "w"), indent=2)


def neg_rc_miscount(root: str) -> None:
    p = os.path.join(root, RC_REL)
    doc = load_json(p)
    doc["markers"][0]["rc"] = 1
    doc["markers"][0]["rc_raw_bytes"] = "1\n"
    doc["all_rc_zero"] = False
    json.dump(doc, open(p, "w"), indent=2)


def neg_missing_permission_stop(root: str) -> None:
    p = os.path.join(root, LINEAGE_REL)
    doc = load_json(p)
    doc["scope_disposition"]["disposition"] = "SCOPE_REVIEW_CLOSED"
    json.dump(doc, open(p, "w"), indent=2)
    ep = os.path.join(root, ERRATA_REL)
    text = open(ep).read().replace("POST_GATE_C0_SCOPE_REVIEW_REQUIRED", "SCOPE_REVIEW_CLOSED")
    open(ep, "w").write(text)


def neg_c0_upgrade(root: str) -> None:
    p = os.path.join(root, LINEAGE_REL)
    doc = load_json(p)
    doc["scope_disposition"]["c0_counted_as_cross_uid_evidence"] = True
    doc["scope_disposition"]["maturity_claim"] = "RELEASE_READY"
    json.dump(doc, open(p, "w"), indent=2)


def neg_frozen_bytes_claimed(root: str) -> None:
    p = os.path.join(root, LINEAGE_REL)
    doc = load_json(p)
    doc["historical_ledger_lineage"][0]["frozen_bytes_status"] = "AVAILABLE"
    json.dump(doc, open(p, "w"), indent=2)


def neg_pin_defect_suppressed(root: str) -> None:
    p = os.path.join(root, LINEAGE_REL)
    doc = load_json(p)
    doc["draft_pin_defect"]["recorded_status"] = "NO_DEFECT"
    json.dump(doc, open(p, "w"), indent=2)


def neg_fake_sha256_63(root: str) -> None:
    # A 63-hex-character string presented as a sha256 field must be rejected.
    p = os.path.join(root, ADDENDUM_REL)
    doc = load_json(p)
    fake = doc["digest_consistency"]["actual_draft_bytes_sha256"][:63]
    doc["digest_consistency"]["actual_draft_bytes_sha256"] = fake
    doc["digest_consistency"]["addendum_recorded_correct_sha256"] = fake
    json.dump(doc, open(p, "w"), indent=2)


def neg_stale_p49_reference(root: str) -> None:
    # Drop the superseded version row, breaking the e1ae9a2e -> current link.
    p = os.path.join(root, ADDENDUM_REL)
    doc = load_json(p)
    doc["p49_reference_versions"] = [
        row for row in doc["p49_reference_versions"]
        if row.get("status") != "SUPERSEDED_BY_CURRENT_BYTES"
    ]
    json.dump(doc, open(p, "w"), indent=2)


NEGATIVE_MODES = {
    "er-snapshot-misbind": neg_snapshot_misbind,
    "er-rc-miscount": neg_rc_miscount,
    "er-missing-permission-stop": neg_missing_permission_stop,
    "er-c0-upgrade": neg_c0_upgrade,
    "er-frozen-bytes-claimed": neg_frozen_bytes_claimed,
    "er-pin-defect-suppressed": neg_pin_defect_suppressed,
    "er-fake-sha256-63": neg_fake_sha256_63,
    "er-stale-p49-reference": neg_stale_p49_reference,
}


def guarded_hashes(root: str) -> dict[str, str]:
    out = {}
    for rel in GUARDED:
        p = os.path.join(root, rel)
        if os.path.isfile(p):
            out[rel] = sha256_file(p)
    return out


def self_check() -> int:
    before = guarded_hashes(REPO_ROOT)
    failures = []
    for mode, mutate in sorted(NEGATIVE_MODES.items()):
        tmp = tempfile.mkdtemp(prefix=f"p48-er-{mode}-")
        try:
            for rel in SHADOW_COPY:
                src = os.path.join(REPO_ROOT, rel)
                dst = os.path.join(tmp, rel)
                os.makedirs(os.path.dirname(dst), exist_ok=True)
                if os.path.isdir(src):
                    shutil.copytree(src, dst)
                else:
                    shutil.copy2(src, dst)
            mutate(tmp)
            errs = validate(tmp)
            if not errs:
                failures.append(f"{mode}: expected rejection, validator passed")
            else:
                print(f"negative {mode}: rejected ({len(errs)} finding(s)); e.g. {errs[0]}")
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
    after = guarded_hashes(REPO_ROOT)
    if before != after:
        failures.append("hash guard: governed repository artifact changed during self-check")
    positive = validate(REPO_ROOT)
    if positive:
        failures.extend(f"positive: {e}" for e in positive)
    if failures:
        for f in failures:
            print("FAIL:", f, file=sys.stderr)
        return 1
    print(
        f"PASS: positive validation clean; {len(NEGATIVE_MODES)}/{len(NEGATIVE_MODES)} "
        f"negative modes rejected; guarded artifacts unchanged ({len(before)} hashes)"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-check", action="store_true", help="run positive plus all negative modes")
    parser.add_argument("--root", default=REPO_ROOT, help="repository root (positive validation)")
    args = parser.parse_args()
    if args.self_check:
        return self_check()
    errors = validate(os.path.abspath(args.root))
    if errors:
        for e in errors:
            print("FAIL:", e, file=sys.stderr)
        return 1
    print("PASS: p48 governance reconciliation validation clean")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
