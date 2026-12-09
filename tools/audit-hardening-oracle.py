#!/usr/bin/env python3
"""Independent Audit Authority Hardening oracle (P19).

Generates expected verdicts for the hardened af-audit-runtime model without
reading or invoking the Rust implementation. The Rust runner recomputes each
case with its own code and compares against these expectations.

Experiments (P19 task §15.1):
  A  API Surface (release isolation declarations; compile checks stay in Rust)
  B  Evidence Resolution (authority vs self-consistency)
  C  Privileged Action State (identity separation, UNKNOWN retry block)
  D  Trusted Head (independent reference, unreachable authenticated level)
  E  Repair / Legal Hold (resolved-evidence requirement, hold authority)
  F  Incident / Cause evidence
  G  Cross-plane authority and frozen vocabulary

Scope: stdlib only; unregistered draft area; every case freeze_eligibility=BLOCKED.

Run from the repository root:
    python tools/audit-hardening-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-audit-hardening"
    / "audit-hardening-oracle.json"
)

GENERATOR = "tools/audit-hardening-oracle.py"


def case(case_id, experiment, case_type, title, source_note, check, expected_code):
    """One independent oracle case with the P19 §15.2 provenance envelope."""
    return {
        "case_id": case_id,
        "case_type": case_type,
        "experiment": experiment,
        "title": title,
        "source": source_note,
        "input": {"check": check},
        "expected": {"expected_code": expected_code},
        "generator_implementation": GENERATOR,
        "generator_version": "python3-stdlib/1",
        "independence_basis": (
            "verdicts derived from v6 §24.20 authority boundaries and the "
            "P19 hardening rules; never copied from Rust output or digests"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
        "expected_error": expected_code,
        "actual": "PENDING_RUST_RUNNER",
        "verdict": "DRAFT_EXPECTED",
    }


# --- Experiment A: release API surface --------------------------------------

def experiment_a():
    return [
        case("SURF-01", "A", "surface", "fault hooks are absent from release surface",
             "P19 task §3.2 doc(hidden) is not isolation", "fault_hook_private", ""),
        case("SURF-02", "A", "surface", "no mutable audit-history accessor is public",
             "P19 task §3.4 compile-fail probe", "no_mutable_history", ""),
        case("SURF-03", "A", "surface", "string-label anchor constructor is removed",
             "P19 task §8.2 independent expected head", "no_string_anchor", ""),
        case("SURF-04", "A", "surface", "append and pure verify APIs remain available",
             "P19 task §3.4 allowed probe must build",
             "public_append_verify_present", ""),
        case("SURF-05", "A", "surface", "registered HashV1 domain claims are refused",
             "14-domain registry unchanged", "digest_class_separation", ""),
    ]


# --- Experiment B: evidence resolution ---------------------------------------

def experiment_b():
    rows = [
        ("RES-01", "unregistered_reference", "AHV-003",
         "self-consistent ref without an authoritative object"),
        ("RES-02", "self_consistent_not_authority", "AHV-003",
         "self-computed digest proves only self-consistency"),
        ("RES-03", "resolved_object", "",
         "registered active object with matching context verifies"),
        ("RES-04", "stale_snapshot", "AHV-007",
         "caller snapshot revision differs from the trusted revision"),
        ("RES-05", "revoked_authority", "AHV-007",
         "revoked objects cannot support authority decisions"),
        ("RES-06", "context_mismatch", "AHV-006",
         "run/epoch/scope binding differs from the object"),
    ]
    return [
        case(case_id, "B", "resolution", title,
             "P19 task §4.3 resolver checks", check, code)
        for case_id, check, code, title in rows
    ]


# --- Experiment C: privileged action state -----------------------------------

def experiment_c():
    rows = [
        ("ACT-01", "identity_conflation", "AHV-008",
         "audit idempotency key equals the action id"),
        ("ACT-02", "denied_keeps_counter_zero", "",
         "policy denial records REJECTED without any start"),
        ("ACT-03", "recorder_down_blocks", "AHV-010",
         "pre-action durability gate fails operationally"),
        ("ACT-04", "full_lifecycle_dedup", "",
         "redelivery with a new delivery id reuses the logical action"),
        ("ACT-05", "unknown_blocks_retry", "AHV-009",
         "ACTION_OUTCOME_UNKNOWN forbids blind retry"),
    ]
    return [
        case(case_id, "C", "action", title,
             "P19 task §6 action lifecycle", check, code)
        for case_id, check, code, title in rows
    ]


# --- Experiment D: trusted head ----------------------------------------------

def experiment_d():
    rows = [
        ("HEAD-01", "anchor_requires_expected_head", "AHV-012",
         "zero sequence reference cannot be constructed"),
        ("HEAD-02", "matching_reference", "",
         "independent head digest and sequence match"),
        ("HEAD-03", "wrong_stream", "AHV-012",
         "reference bound to another stream is rejected"),
        ("HEAD-04", "truncation_detected", "AHV-012",
         "truncated chain cannot match the independent reference"),
        ("HEAD-05", "authenticated_unreachable", "AHV-013",
         "no trust root exists for authenticated head verification"),
    ]
    return [
        case(case_id, "D", "trust", title,
             "P19 task §8 assurance levels", check, code)
        for case_id, check, code, title in rows
    ]


# --- Experiment E: repair / legal hold ---------------------------------------

def experiment_e():
    rows = [
        ("HOLD-01", "forged_hold_string", "AUV-015",
         "unregistered hold credential is rejected"),
        ("HOLD-02", "resolved_hold_then_cleanup_blocked", "AUV-015",
         "active hold blocks retention cleanup (AUV-015 is the expected block)"),
        ("HOLD-03", "scope_mismatch", "AUV-015",
         "credential target stream differs from the request"),
        ("REP-02", "unresolved_repair_blocked", "AHV-016",
         "repair requires authority-sufficient evidence"),
    ]
    return [
        case(case_id, "E", "authority", title,
             "P19 task §10/§11 authority hardening", check, code)
        for case_id, check, code, title in rows
    ]


# --- Experiment F: incident boundary -----------------------------------------

def experiment_f():
    rows = [
        ("INC-01", "incident_not_failure", "",
         "incidents occupy runtime/platform planes, never semantic failure"),
        ("INC-02", "unverified_cause_default", "",
         "a well-formed digest never auto-verifies the cause"),
        ("INC-03", "cause_requires_resolved_authority", "AHV-016",
         "cause verification needs resolved primary evidence"),
        ("INC-04", "operational_condition_separated", "",
         "RecoveryBlocked/WaitingQuota stay outside the incident plane"),
        ("INC-05", "unknown_not_rewritten", "",
         "STILL_UNKNOWN cannot be closed by audit repair"),
    ]
    return [
        case(case_id, "F", "incident", title,
             "P19 task §12.3 cause evidence levels", check, code)
        for case_id, check, code, title in rows
    ]


# --- Experiment G: cross-plane ------------------------------------------------

def experiment_g():
    rows = [
        ("XPL-01", "no_reducer_input", "AUV-017",
         "audit material never drives the reducer"),
        ("XPL-02", "no_grant_issuance", "AUV-002",
         "audit references cannot issue EffectGrant"),
        ("XPL-03", "no_synthetic_failure", "AUV-016",
         "incidents never synthesize workflow failures"),
        ("XPL-04", "takeover_no_authority", "",
         "ownership change preserves evidence identity"),
        ("XPL-05", "frozen_vocabulary", "",
         "22 events / 11 commands / 5 decisions remain frozen"),
        ("XPL-06", "p17_blockers_preserved", "",
         "the alignment patch stays review-only"),
    ]
    return [
        case(case_id, "G", "cross-plane", title,
             "v6 §24.20 hard boundaries", check, code)
        for case_id, check, code, title in rows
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
        "schema": "agentflow.internal.audit-hardening-oracle/1-draft",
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
