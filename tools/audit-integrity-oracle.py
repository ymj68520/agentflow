#!/usr/bin/env python3
"""Independent Audit / Incident / Security Evidence integrity oracle (P18).

Independent generator of expected invariants for the af-audit-runtime model.
It never imports, invokes or reads the Rust implementation; the Rust runner
consumes the generated expectations and recomputes them with its own code.

Experiments (P18 task §15.1):
  A  Audit Sequence (per-stream seq, idempotency, stale head, no global order)
  B  Hash Chain (legal chain, tamper families, rewrite boundary, trusted head)
  C  Segment Integrity (Merkle root, ordering, ranges, proofs, no anchor)
  D  Recorder Gate (two write paths, unavailable vs denied, crash points)
  E  Repair / Correction / Legal Hold
  F  Incident Classification (six-plane separation)
  G  Cross-plane authority boundaries

Scope: stdlib only; outputs live in the unregistered draft area, never under
spec/conformance; every case stays freeze_eligibility=BLOCKED.

Run from the repository root:
    python tools/audit-integrity-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-audit-evidence"
    / "audit-integrity-oracle.json"
)

GENERATOR = "tools/audit-integrity-oracle.py"


def case(case_id, case_type, experiment, title, source_note, case_input, expected):
    """One independent oracle case with the P18 §15.2 provenance envelope."""
    return {
        "case_id": case_id,
        "case_type": case_type,
        "experiment": experiment,
        "title": title,
        "source": source_note,
        "input": case_input,
        "expected": expected,
        "generator": GENERATOR,
        "generator_version": "python3-stdlib/1",
        "independence_basis": (
            "expectations authored from v6 §24.20 prose and the closed "
            "internal vocabulary; never copied from Rust output or digests"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
        "expected_error_code": expected.get("expected_code", ""),
        "actual": "PENDING_RUST_RUNNER",
        "verdict": "DRAFT_EXPECTED",
    }


# --- Experiment A: audit sequence -------------------------------------------

def experiment_a():
    return [
        case("SEQ-01", "sequence", "A", "contiguous per-stream sequence",
             "v6 §24.20 per-stream AuditSeq",
             {"check": "contiguous"}, {"expected_code": ""}),
        case("SEQ-02", "sequence", "A", "streams have independent genesis and seq",
             "v6 §24.20 no global audit total order",
             {"check": "independent_streams"}, {"expected_code": ""}),
        case("SEQ-03", "sequence", "A", "duplicate append is an idempotent redelivery",
             "P18 task §5.3 append rule 8",
             {"check": "duplicate_idempotent"}, {"expected_code": ""}),
        case("SEQ-04", "sequence", "A", "same idempotency key, different material conflicts",
             "P18 task §5.3 append rule 9",
             {"check": "same_key_diff_material"}, {"expected_code": "AUV-005"}),
        case("SEQ-05", "sequence", "A", "stale writer head is rejected",
             "P18 task §5.3 append rule 10",
             {"check": "stale_head"}, {"expected_code": "AUV-005"}),
        case("SEQ-06", "sequence", "A", "records without primary evidence are refused",
             "P18 task §4.3 reference discipline",
             {"check": "no_evidence"}, {"expected_code": "AUV-002"}),
    ]


# --- Experiment B: hash chain ------------------------------------------------

def experiment_b():
    rows = [
        ("CHN-01", "none", "", "legal chain verifies"),
        ("CHN-02", "payload", "AUV-006", "record payload mutation is detected"),
        ("CHN-03", "previous_digest", "AUV-005", "previous-digest tampering is detected"),
        ("CHN-04", "middle_delete", "AUV-005", "middle-record deletion breaks the sequence"),
        ("CHN-05", "reorder", "AUV-005", "record reordering is detected"),
        ("CHN-06", "full_rewrite", "", "internally consistent rewrite is beyond chain-only detection"),
        ("CHN-07", "truncation_with_trusted_head", "AUV-008", "a trusted head detects truncation"),
        ("CHN-08", "genesis_replace", "AUV-005", "foreign genesis linkage is detected"),
    ]
    return [
        case(case_id, "chain", "B", title, "v6 §24.20 hash chain; P18 task §6.3/§6.4",
             {"tamper": tamper}, {"expected_code": code})
        for case_id, tamper, code, title in rows
    ]


# --- Experiment C: segment integrity -----------------------------------------

def experiment_c():
    return [
        case("SEG-01", "segment", "C", "Merkle root is deterministic",
             "P18 task §7.2 fixed draft algorithm",
             {"check": "merkle_root"}, {"expected_code": ""}),
        case("SEG-02", "segment", "C", "leaf order changes the root",
             "P18 task §7.3 leaf reorder negative",
             {"check": "leaf_order"}, {"expected_code": ""}),
        case("SEG-03", "segment", "C", "discontinuous seq range is rejected",
             "P18 task §7.3 range negative",
             {"check": "discontinuous_range"}, {"expected_code": "AUV-009"}),
        case("SEG-04", "segment", "C", "wrong previous-segment linkage is rejected",
             "P18 task §7.3 previous segment negative",
             {"check": "previous_segment"}, {"expected_code": "AUV-005"}),
        case("SEG-05", "segment", "C", "Merkle inclusion proofs verify",
             "P18 task §7.2 proof verification",
             {"check": "proof_path"}, {"expected_code": ""}),
        case("SEG-06", "segment", "C", "no external anchor is available",
             "P18 task §7.4 anchor blocker",
             {"check": "no_anchor"}, {"expected_code": ""}),
    ]


# --- Experiment D: recorder gates --------------------------------------------

def experiment_d():
    return [
        case("REC-01", "recorder", "D", "primary evidence sufficient path projects",
             "v6 §24.20 primary_evidence_sufficient",
             {"check": "primary_evidence_sufficient"}, {"expected_code": ""}),
        case("REC-02", "recorder", "D", "projection failure becomes repair work",
             "P18 task §9.1 recorder failure does not touch primary evidence",
             {"check": "projection_repair_needed"}, {"expected_code": ""}),
        case("REC-03", "recorder", "D", "pre-action durable commit precedes the action",
             "v6 §24.20 pre_action_durable",
             {"check": "pre_action_durable"}, {"expected_code": ""}),
        case("REC-04", "recorder", "D", "recorder unavailable fails closed operationally",
             "P18 task §9.2 FAIL_CLOSED_OPERATIONALLY",
             {"check": "recorder_unavailable"}, {"expected_code": "AUV-011"}),
        case("REC-05", "recorder", "D", "policy denial is not an availability failure",
             "P18 task §9.4 UNAVAILABLE != DENIED",
             {"check": "policy_denied"}, {"expected_code": "AUV-012"}),
        case("REC-06", "recorder", "D", "crash before commit keeps the action count at zero",
             "P18 task §9.4 crash before commit",
             {"check": "crash_before_commit"}, {"expected_code": "AUV-011"}),
    ]


# --- Experiment E: repair / correction / legal hold --------------------------

def experiment_e():
    return [
        case("REP-01", "repair", "E", "missing projections are backfilled append-only",
             "P18 task §10.3 repair rules",
             {"check": "backfill"}, {"expected_code": ""}),
        case("REC-02", "repair", "E", "repeated backfill is idempotent",
             "P18 task §10.3 duplicate backfill",
             {"check": "repeated_backfill"}, {"expected_code": ""}),
        case("REP-03", "repair", "E", "repair without primary evidence is blocked",
             "P18 task §10.1 repair authority",
             {"check": "missing_evidence"}, {"expected_code": "AUV-013"}),
        case("REP-04", "repair", "E", "authorized corrections append a new record",
             "P18 task §11 AuditCorrectionRecord",
             {"check": "correction_append"}, {"expected_code": ""}),
        case("REP-05", "repair", "E", "unauthorized corrections are rejected",
             "P18 task §11 unauthorized correction",
             {"check": "unauthorized_correction"}, {"expected_code": "AUV-014"}),
        case("REP-06", "repair", "E", "an active legal hold blocks cleanup",
             "P18 task §12 independent hold authority",
             {"check": "legal_hold"}, {"expected_code": "AUV-015"}),
    ]


# --- Experiment F: incident classification -----------------------------------

INCIDENT_EXPECTATIONS = [
    ("INC-01", "JournalSemanticMismatch", "RUNTIME_PROTOCOL_INCIDENT"),
    ("INC-02", "ProtocolConflict", "RUNTIME_PROTOCOL_INCIDENT"),
    ("INC-03", "CommandConflict", "RUNTIME_PROTOCOL_INCIDENT"),
    ("INC-04", "RecoveryBlocked", "RECOVERY_STATE"),
    ("INC-05", "WaitingQuota", "OPERATIONAL_CONDITION"),
    ("INC-06", "PlatformDegradation", "PLATFORM_DEGRADATION"),
    ("INC-07", "AuditIntegrityFailure", "RUNTIME_PROTOCOL_INCIDENT"),
]


def experiment_f():
    return [
        case(case_id, "incident", "F", f"classification of {incident}",
             "v6 §22.12/§24.15 six-plane separation",
             {"incident": incident}, {"expected_plane": plane})
        for case_id, incident, plane in INCIDENT_EXPECTATIONS
    ]


# --- Experiment G: cross-plane authority -------------------------------------

def experiment_g():
    return [
        case("XPL-01", "cross-plane", "G", "audit never drives the reducer",
             "v6 §24.20 hard boundary",
             {"check": "no_reducer_input"}, {"expected_code": "AUV-017"}),
        case("XPL-02", "cross-plane", "G", "audit references cannot issue grants",
             "v6 §24.20 no EffectGrant replacement",
             {"check": "no_grant_issuance"}, {"expected_code": "AUV-002"}),
        case("XPL-03", "cross-plane", "G", "incidents never synthesize workflow failures",
             "P18 task §13.4 progression gate",
             {"check": "no_synthetic_failure"}, {"expected_code": "AUV-016"}),
        case("XPL-04", "cross-plane", "G", "an evidence reference is not a bearer capability",
             "P18 task §4.3 reference discipline",
             {"check": "evidence_ref_not_capability"}, {"expected_code": "AUV-006"}),
        case("XPL-05", "cross-plane", "G", "owner takeover does not change evidence identity",
             "P18 task §14.3 owner takeover",
             {"check": "takeover_no_semantic_change"}, {"expected_code": ""}),
    ]


def build_corpus():
    cases = []
    for builder in (
        experiment_a,
        experiment_b,
        experiment_c,
        experiment_d,
        experiment_e,
        experiment_f,
        experiment_g,
    ):
        cases.extend(builder())
    return {
        "schema": "agentflow.internal.audit-integrity-oracle/1-draft",
        "status_markers": [
            "EXPERIMENTAL_BYTES",
            "NOT_NORMATIVE_EXPECTED",
            "NOT_WIRE_COMPATIBLE",
            "NOT_GOLDEN_FROZEN",
        ],
        "generator_implementation": GENERATOR,
        "generator_dependencies": ["python3-stdlib"],
        "case_count": len(cases),
        "cases": cases,
    }


def main():
    corpus = build_corpus()
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(corpus, indent=2, ensure_ascii=False) + "\n")
    counts = {}
    for row in corpus["cases"]:
        counts[row["experiment"]] = counts.get(row["experiment"], 0) + 1
    print(f"wrote {OUT.relative_to(ROOT)}")
    print(f"cases={corpus['case_count']} per_experiment={dict(sorted(counts.items()))}")
    blocked = all(row["freeze_eligibility"] == "BLOCKED" for row in corpus["cases"])
    print(f"freeze_eligibility_blocked={blocked}")


if __name__ == "__main__":
    main()
