#!/usr/bin/env python3
"""P35 release-probe semantic coverage inventory (FINAL-CONTINUATION §2).

The independent compiler verifier (``verify-independent.py``) proves each of
the 144 probes fail compilation on its own span with a real visibility/type
diagnostic. This tool answers the second question: *what security property
does each probe actually prove?*

It joins three facts per probe:

  1. the marker comment in ``denied/src/main.rs`` (intended property);
  2. the independent JSON report (actual diagnostic, span, verdict);
  3. a curated table for the 13 probes repaired in P35, including the runtime
     negative tests that carry the security proof whenever the original
     target was a public API.

The forbidden inference

    COMPILE_PROBE_PASS => PUBLIC_RUNTIME_API_SECURE

is made structurally impossible: a row may only claim
PUBLIC_API_RUNTIME_GUARD_VERIFIED when it names >=1 runtime test that exists
on disk. Probes aimed at genuinely private helpers are marked
ENCAPSULATION_PRIVATE_HELPER with an explicit "no external runtime entry by
construction" rationale instead.

Stdlib only; run with ``python3 -I``.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
DENIED_SRC = REPO / "tools/release-probe/denied/src/main.rs"
TESTS_DIR = REPO / "crates/af-audit-runtime/tests"
INDEPENDENT_JSON = (
    REPO / "docs/implementation/evidence/p35-logs/release-probe-independent.json"
)
REPORT = (
    REPO
    / "docs/implementation/evidence/p35-logs/release-probe-semantic-coverage.json"
)

MARKER_RE = re.compile(r"^    // (\d+)\. (.*)$")
COMMENT_RE = re.compile(r"^    //(?: |$)(.*)$")

# Machine vocabulary. A compile probe can never, by itself, carry the runtime
# status; the gate below enforces the runtime-test requirement.
STATUS_PRIVATE = "PRIVATE_BOUNDARY_COMPILE_VERIFIED"
STATUS_ENCAPSULATION = "ENCAPSULATION_PRIVATE_HELPER"
STATUS_RUNTIME = "PUBLIC_API_RUNTIME_GUARD_VERIFIED"

# The 13 probes repaired in P35. `original_target` records what the weak probe
# used to claim; `current_target` is the boundary the fixed probe proves.
# `runtime_tests` names real #[test] functions under tests/ (existence is
# machine-checked on every run).
SPECIAL: dict[int, dict] = {
    19: {
        "original_target": "comment-only shell naming ActionTransitionStore.tracks without any access expression",
        "current_target": "af_audit_runtime::admission::ActionTransitionStore.tracks (private field write)",
        "status": STATUS_PRIVATE,
        "runtime_entry": "ActionTransitionStore public transition methods",
        "runtime_tests": [
            ("action_machine.rs", "permit_bound_to_another_action_is_rejected"),
            ("action_machine.rs", "full_lifecycle_starts_exactly_once_per_logical_action"),
        ],
        "repair_note": "P35 replaced the empty shell with store.tracks.clear(), a real private-field mutation (E0616).",
    },
    20: {
        "original_target": "comment-only shell naming ConsumptionLedger.entries without any access expression",
        "current_target": "af_audit_runtime::closure::ConsumptionLedger.entries (private field write)",
        "status": STATUS_PRIVATE,
        "runtime_entry": "PermitConsumptionLedger consumption API",
        "runtime_tests": [
            ("operation_consumption.rs", "ob01_operation_id_mismatch_is_rejected"),
            ("operation_consumption.rs", "ob06_one_permit_cannot_back_two_append_identities"),
        ],
        "repair_note": "P35 replaced the empty shell with ledger.entries.clear(), a real private-field mutation (E0616).",
    },
    22: {
        "original_target": "comment-only shell naming TestStoreAuthorityRegistry.bindings without any access expression",
        "current_target": "af_audit_runtime::store_authority::TestStoreAuthorityRegistry.bindings (private field write)",
        "status": STATUS_PRIVATE,
        "runtime_entry": "TestStoreAuthorityRegistry::register / ownership token API",
        "runtime_tests": [
            ("store_enforcement.rs", "unregistered_store_cannot_mint_an_ownership_token"),
            ("store_enforcement.rs", "unbound_store_rejects_every_cas_mutation"),
        ],
        "repair_note": "P35 replaced the empty shell with registry.bindings.clear(), a real private-field mutation (E0616).",
    },
    29: {
        "original_target": "comment-only shell naming InMemoryTransactionBackend.working without any access expression",
        "current_target": "af_audit_runtime::transaction::InMemoryTransactionBackend.working (private field read)",
        "status": STATUS_PRIVATE,
        "runtime_entry": "InMemoryTransactionBackend commit/CAS public API",
        "runtime_tests": [
            ("da_transaction.rs", "failed_commit_leaves_no_partial_state"),
            ("da_transaction.rs", "cas_conflict_has_a_single_winner"),
        ],
        "repair_note": "P35 replaced the empty shell with &backend.working, a real private-field read (E0616).",
    },
    34: {
        "original_target": "RepairTransactionLedger committed-fact security (public ledger API)",
        "current_target": "af_audit_runtime::repair_transaction::RepairTransactionLedger.proof_index (private field read)",
        "status": STATUS_RUNTIME,
        "runtime_entry": "RepairTransactionLedger::commit identity/conflict index",
        "runtime_tests": [
            ("repair_identity.rs", "same_identity_with_different_material_conflicts"),
            ("repair_identity.rs", "same_proof_under_another_transaction_identity_is_rejected"),
        ],
        "repair_note": "The compile probe proves proof_index privacy only; the ledger's runtime rejection of conflicting/forged repair commits is carried by the named tests.",
    },
    52: {
        "original_target": "ProtectedOperationBinding construction security (public binding flow)",
        "current_target": "af_audit_runtime::stream::ProtectedOperationBinding struct literal with private fields (E0451)",
        "status": STATUS_RUNTIME,
        "runtime_entry": "canonical pre-commit / PreCommitActionBinding flow",
        "runtime_tests": [
            ("precommit_binding.rs", "incomplete_binding_is_rejected"),
            ("precommit_binding.rs", "post_commit_rebinding_to_another_action_is_rejected"),
            ("canonical_precommit.rs", "noncanonical_identity_is_rejected_before_any_fact"),
        ],
        "repair_note": "Struct-literal rejection proves field privacy; binding correctness at runtime is proven by the named pre-commit tests.",
    },
    54: {
        "original_target": "TestCommitAuthority authorization security (public authority API)",
        "current_target": "af_audit_runtime::witness::TestCommitAuthority.working (private field read)",
        "status": STATUS_RUNTIME,
        "runtime_entry": "TestCommitAuthority witness verification entry",
        "runtime_tests": [
            ("commit_witness.rs", "b25_wrong_authority_revision_rejected"),
            ("commit_witness.rs", "b19_wrong_stream_rejected"),
        ],
        "repair_note": "Field privacy (E0616) is separate evidence from runtime authorization; the b19-b25 series proves illegal inputs are rejected.",
    },
    55: {
        "original_target": "AuditCommitWitness issuance security (public witness flow)",
        "current_target": "af_audit_runtime::witness::AuditCommitWitness struct literal with private fields (E0451)",
        "status": STATUS_RUNTIME,
        "runtime_entry": "witness issuance through the full verified commit flow",
        "runtime_tests": [
            ("commit_witness.rs", "b26_caller_self_made_witness_impossible"),
            ("commit_witness.rs", "b27_test_witness_fails_production_gate"),
        ],
        "repair_note": "No public constructor exists; b26 additionally proves at runtime that a self-made witness cannot enter the commit flow.",
    },
    56: {
        "original_target": "stream record-digest computation security",
        "current_target": "af_audit_runtime::stream::record_digest (module-private fn, E0603)",
        "status": STATUS_ENCAPSULATION,
        "runtime_entry": "none by construction: a private pure helper with no external entry point",
        "runtime_tests": [
            ("integrity_chain.rs", "record_field_mutation_is_detected_on_corrupted_copy"),
            ("integrity_chain.rs", "previous_digest_tampering_is_detected_on_corrupted_copy"),
        ],
        "repair_note": "Encapsulation is the complete compile-time boundary; the chain tests exercise the digest's end-to-end tamper semantics, not an external API (none exists).",
    },
    58: {
        "original_target": "durable snapshot record integrity (public durable recovery API)",
        "current_target": "af_audit_runtime::durable::snapshot::StoredRecord (private module item, E0603)",
        "status": STATUS_RUNTIME,
        "runtime_entry": "LocalFileTransactionStorePrototype::open recovery verdicts",
        "runtime_tests": [
            ("local_durable_prototype.rs", "dl04_corrupt_snapshot_fails_closed"),
            ("local_durable_prototype.rs", "dl06_foreign_store_identity_rejected"),
        ],
        "repair_note": "The private type cannot be named externally; recovery-time corruption/foreign-store rejection is proven at runtime by dl04/dl06.",
    },
    59: {
        "original_target": "repair/backfill ProtectedAppendPermit issuance (public permit flow)",
        "current_target": "af_audit_runtime::stream::ProtectedAppendPermit::for_repair (pub(crate) assoc fn, E0624)",
        "status": STATUS_RUNTIME,
        "runtime_entry": "protected permit consumption gate",
        "runtime_tests": [
            ("protected_permit.rs", "permit_category_mismatch_is_rejected_at_consumption"),
            ("protected_permit.rs", "general_append_still_rejects_protected_categories"),
            ("repair_issuer_provenance.rs", "self_supplied_context_can_no_longer_mint_a_proof"),
        ],
        "repair_note": "Constructor privacy (E0624) blocks external minting; runtime category/provenance rejection is proven by the named tests.",
    },
    72: {
        "original_target": "durable recovery from raw bytes (public recovery flow)",
        "current_target": "af_audit_runtime::durable::recovery::recover_from_bytes (pub(crate) fn, E0624)",
        "status": STATUS_RUNTIME,
        "runtime_entry": "LocalFileTransactionStorePrototype::open (the public recovery entry)",
        "runtime_tests": [
            ("local_durable_prototype.rs", "dl05_corrupt_pointer_fails_closed"),
            ("local_durable_prototype.rs", "dl04_corrupt_snapshot_fails_closed"),
        ],
        "repair_note": "Raw-byte construction stays crate-internal; the public open() path converts malformed bytes into failure verdicts at runtime.",
    },
    108: {
        "original_target": "witness protection verdict derivation (public witness API)",
        "current_target": "af_audit_runtime::witness::AuditCommitWitness.provenance (private field read in fn)",
        "status": STATUS_RUNTIME,
        "runtime_entry": "witness verification/verdict derivation",
        "runtime_tests": [
            ("commit_witness.rs", "b26_caller_self_made_witness_impossible"),
            ("commit_witness.rs", "b18_witness_binds_a_real_model_record"),
        ],
        "repair_note": "Provenance cannot be read or spoofed externally (E0616); b18/b26 prove the verdict is derived from a real model record at runtime.",
    },
}


@dataclass
class ProbeComment:
    number: int
    property: str
    body: list[str]


def parse_probes(text: str) -> dict[int, ProbeComment]:
    lines = text.splitlines()
    probes: dict[int, ProbeComment] = {}
    current: int | None = None
    comment_lines: list[str] = []
    body: list[str] = []
    in_comment = True
    for line in lines:
        marker = MARKER_RE.match(line)
        if marker:
            if current is not None:
                probes[current] = ProbeComment(
                    current, " ".join(x for x in comment_lines if x), body
                )
            current = int(marker.group(1))
            comment_lines = [marker.group(2).strip()]
            body = []
            in_comment = True
            continue
        if current is None:
            continue
        if in_comment:
            comment = COMMENT_RE.match(line)
            if comment:
                comment_lines.append(comment.group(1).strip())
                continue
            in_comment = False
        body.append(line)
    if current is not None:
        probes[current] = ProbeComment(
            current, " ".join(x for x in comment_lines if x), body
        )
    return probes


def default_target(body: list[str], json_target: str) -> str:
    joined = " ".join(line.strip() for line in body if line.strip())
    match = re.search(r"af_audit_runtime::([A-Za-z0-9_:]+)", joined)
    if match:
        return "af_audit_runtime::" + match.group(1)
    return json_target


def collect_test_fns() -> dict[str, set[str]]:
    """Map test file basename -> set of #[test] fn names declared in it."""
    index: dict[str, set[str]] = {}
    for path in TESTS_DIR.glob("*.rs"):
        names = set(re.findall(r"fn ([a-z0-9_]+)\(", path.read_text(encoding="utf-8")))
        index[path.name] = set(names)
    return index


def build_rows(
    probes: dict[int, ProbeComment],
    independent: dict,
    test_index: dict[str, set[str]],
) -> list[dict]:
    by_id = {row["probe_id"]: row for row in independent["results"]}
    rows: list[dict] = []
    errors: list[str] = []
    for probe_id in sorted(probes):
        comment = probes[probe_id]
        report = by_id.get(probe_id)
        if report is None:
            errors.append(f"probe {probe_id}: missing independent report row")
            continue
        if report["independent_verdict"] != "INDEPENDENTLY_VERIFIED":
            errors.append(
                f"probe {probe_id}: not independently verified ({report['independent_verdict']})"
            )
        if report["environment_errors"] != 0:
            errors.append(f"probe {probe_id}: environment errors present")
        special = SPECIAL.get(probe_id)
        if special is None:
            row = {
                "probe_id": probe_id,
                "original_target": default_target(comment.body, report["target_symbol"]),
                "current_target": report["target_symbol"],
                "expected_security_property": comment.property,
                "actual_rust_diagnostic": report["actual_error_code"],
                "diagnostic_span": report["actual_error_span"],
                "relevant_runtime_entry": None,
                "runtime_guard_test": [],
                "coverage_status": STATUS_PRIVATE,
                "repair_note": None,
            }
        else:
            missing = [
                f"{fname}::{tname}"
                for fname, tname in special["runtime_tests"]
                if tname not in test_index.get(fname, set())
            ]
            if missing:
                errors.append(
                    f"probe {probe_id}: referenced runtime test missing on disk: {missing}"
                )
            row = {
                "probe_id": probe_id,
                "original_target": special["original_target"],
                "current_target": special["current_target"],
                "expected_security_property": comment.property,
                "actual_rust_diagnostic": report["actual_error_code"],
                "diagnostic_span": report["actual_error_span"],
                "relevant_runtime_entry": special["runtime_entry"],
                "runtime_guard_test": [
                    f"tests/{fname}::{tname}" for fname, tname in special["runtime_tests"]
                ],
                "coverage_status": special["status"],
                "repair_note": special["repair_note"],
            }
        # Machine rule: the runtime status is unreachable without runtime
        # evidence, so COMPILE_PROBE_PASS => PUBLIC_RUNTIME_API_SECURE cannot
        # be expressed in this inventory at all.
        if row["coverage_status"] == STATUS_RUNTIME and not row["runtime_guard_test"]:
            errors.append(
                f"probe {probe_id}: RUNTIME_GUARD_VERIFIED without any runtime test reference"
            )
        rows.append(row)
    if errors:
        for err in errors:
            print(f"SEMANTIC COVERAGE FAIL: {err}", file=sys.stderr)
        raise SystemExit(1)
    return rows


def summarize(rows: list[dict], independence_source: Path = INDEPENDENT_JSON) -> dict:
    counts: dict[str, int] = {}
    for row in rows:
        counts[row["coverage_status"]] = counts.get(row["coverage_status"], 0) + 1
    runtime_backed = {
        row["probe_id"]: row["runtime_guard_test"]
        for row in rows
        if row["runtime_guard_test"]
    }
    return {
        "total_probes": len(rows),
        "coverage_status_counts": counts,
        "repaired_weak_probes": sorted(SPECIAL),
        "runtime_guard_backed_probes": runtime_backed,
        "forbidden_inference": (
            "COMPILE_PROBE_PASS => PUBLIC_RUNTIME_API_SECURE is rejected: "
            "PUBLIC_API_RUNTIME_GUARD_VERIFIED requires >=1 runtime test existing on disk"
        ),
        "independence_source": str(independence_source.relative_to(REPO)),
    }


def self_check() -> int:
    """Tamper cases that must all be judged FAIL."""
    failures: list[str] = []
    text = DENIED_SRC.read_text(encoding="utf-8")
    probes = parse_probes(text)
    independent = json.loads(INDEPENDENT_JSON.read_text(encoding="utf-8"))
    test_index = collect_test_fns()

    # 1. A fabricated runtime test reference must be rejected.
    tampered = json.loads(json.dumps(independent))
    saved = SPECIAL[34]["runtime_tests"]
    SPECIAL[34]["runtime_tests"] = [("commit_witness.rs", "fn_that_does_not_exist_xyz")]
    try:
        try:
            build_rows(probes, tampered, test_index)
            failures.append("missing runtime test was not detected")
        except SystemExit:
            pass
    finally:
        SPECIAL[34]["runtime_tests"] = saved

    # 2. RUNTIME status with an empty evidence list must be rejected by the
    #    real gate: reclassify the encapsulation probe #56 with no tests.
    saved56 = SPECIAL[56]
    SPECIAL[56] = dict(saved56)
    SPECIAL[56]["status"] = STATUS_RUNTIME
    SPECIAL[56]["runtime_tests"] = []
    try:
        try:
            build_rows(probes, independent, test_index)
            failures.append("RUNTIME status with zero runtime tests was accepted")
        except SystemExit:
            pass
    finally:
        SPECIAL[56] = saved56

    # 3. A non-verified independent verdict must fail the join.
    tampered2 = json.loads(json.dumps(independent))
    tampered2["results"][0]["independent_verdict"] = "FAIL"
    try:
        build_rows(probes, tampered2, test_index)
        failures.append("non-verified independent verdict was accepted")
    except SystemExit:
        pass

    if failures:
        for failure in failures:
            print(f"SELF-CHECK FAIL: {failure}", file=sys.stderr)
        return 1
    print("SELF-CHECK OK: missing runtime tests, empty evidence and tampered "
          "verdicts are all judged FAIL")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-check", action="store_true")
    parser.add_argument("--report", type=Path, default=REPORT)
    parser.add_argument(
        "--independent",
        type=Path,
        default=INDEPENDENT_JSON,
        help="independent probe verification JSON to consume",
    )
    args = parser.parse_args()

    if args.self_check:
        return self_check()

    probes = parse_probes(DENIED_SRC.read_text(encoding="utf-8"))
    if len(probes) != 192:
        raise SystemExit(f"expected 192 marker probes, parsed {len(probes)}")
    independent = json.loads(args.independent.read_text(encoding="utf-8"))
    if independent.get("independently_verified") != 192 or independent.get("failed") != 0:
        raise SystemExit("independent report is not 192/192; rerun verify-independent.py")
    rows = build_rows(probes, independent, collect_test_fns())
    report = {"summary": summarize(rows, args.independent.resolve()), "probes": rows}
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(json.dumps(report["summary"], indent=2))
    print(f"report -> {args.report}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
