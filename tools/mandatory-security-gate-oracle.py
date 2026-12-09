#!/usr/bin/env python3
"""Independent Mandatory Security Gate oracle (P21).

Generates expected verdicts for the P21 mandatory admission, pre-commit
binding and crash-atomicity model without reading or invoking the Rust
implementation. The Rust runner recomputes each case and compares against
these expectations.

Experiments (P21 task §15.1):
  A  Entry Surface (legacy closure, single admission boundary)
  B  PreCommit Binding (commitment determinism, post-commit rejection)
  C  Commit Witness (witness vs committed action material)
  D  Admission Permit (issuance, consumption, CAS, reuse)
  E  Crash Atomicity (fault windows C01-C18)
  F  Owner Takeover (fence, UNKNOWN preservation, recovery)
  G  Legacy Authority (hold, correction, incident, repair closure)
  H  Governance (frozen vocabulary, blocked production claims)

Scope: stdlib only; unregistered draft area; every case
freeze_eligibility=BLOCKED.

Run from the repository root:
    python3 tools/mandatory-security-gate-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-mandatory-security-gate"
    / "mandatory-security-gate-oracle.json"
)

GENERATOR = "tools/mandatory-security-gate-oracle.py"


def case(case_id, experiment, case_type, title, source_note, check, expected_code):
    """One independent oracle case with the P21 provenance envelope."""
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
            "verdicts derived from the three P21 invariants (mandatory "
            "admission, pre-commit binding, crash-safe transition) and the "
            "MGV vocabulary; never copied from Rust output or digests"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
        "expected_error": expected_code,
        "actual": "PENDING_RUST_RUNNER",
        "verdict": "DRAFT_EXPECTED",
    }


def rows(experiment, case_type, source, data):
    return [
        case(case_id, experiment, case_type, title, source, check, code)
        for case_id, check, code, title in data
    ]


# --- A. Entry surface --------------------------------------------------------

def experiment_a():
    data = [
        ("SURF-01", "entry_inventory_complete", "",
         "every authority-sensitive entry is classified with 12 attributes"),
        ("SURF-02", "legacy_start_entry_absent", "",
         "the free-form request_start entry no longer exists in release"),
        ("SURF-03", "boolean_gate_diagnostic_only", "",
         "DualGateVerdict cannot produce an admission permit"),
        ("SURF-04", "generic_verdict_cannot_start", "",
         "a generic authority verdict alone never starts an action"),
        ("SURF-05", "witness_alone_rejected", "MGV-008",
         "a witness without the full gate chain cannot admit"),
        ("SURF-06", "single_admission_boundary", "",
         "MandatoryActionGate is the only permit-issuing path"),
        ("SURF-07", "release_inventory_excludes_forged_paths", "",
         "no permit constructor or test mutator is release reachable"),
        ("SURF-08", "recorder_needs_permit", "",
         "the protected-action recorder entry requires a bound permit"),
    ]
    return rows("A", "entry-surface", "P21 task §3 entry audit", data)


# --- B. Pre-commit binding ---------------------------------------------------

def experiment_b():
    data = [
        ("PRE-01", "commitment_deterministic", "",
         "identical bindings yield identical length-prefixed commitments"),
        ("PRE-02", "commitment_field_sensitive", "",
         "any binding field change changes the commitment"),
        ("PRE-03", "record_digest_promises_binding", "",
         "the bound idempotency key enters the existing record digest"),
        ("PRE-04", "incomplete_binding_rejected", "MGV-006",
         "empty or zero-valued required fields fail completeness"),
        ("PRE-05", "post_commit_other_action", "MGV-007",
         "a record committed for action A cannot be re-bound to action B"),
        ("PRE-06", "post_commit_other_intent", "MGV-007",
         "same action with a different intent cannot re-bind"),
        ("PRE-07", "post_commit_other_run_epoch", "MGV-007",
         "run/epoch changes break the committed commitment"),
        ("PRE-08", "post_commit_other_revision", "MGV-007",
         "authority revision changes break the committed commitment"),
        ("PRE-09", "staged_never_committed", "MGV-008",
         "an append accepted but not committed cannot gate an action"),
        ("PRE-10", "unsourced_fields_explicit", "",
         "fields without a machine source remain explicit BLOCKED entries"),
    ]
    return rows("B", "precommit-binding", "P21 task §6 pre-commit rules", data)


# --- C. Commit witness -------------------------------------------------------

def experiment_c():
    data = [
        ("WIT-01", "bound_witness_happy_path", "",
         "a witness matching fact, record and binding verifies"),
        ("WIT-02", "witness_unknown_generation", "MGV-008",
         "a witness with no queryable commit fact is rejected"),
        ("WIT-03", "witness_wrong_stream", "MGV-008",
         "a witness cannot verify against a different stream"),
        ("WIT-04", "witness_post_commit_rebind", "MGV-007",
         "witness request context differing from the record is rejected"),
        ("WIT-05", "production_gate_blocked", "MGV-018",
         "test witnesses never pass the production environment gate"),
        ("WIT-06", "production_constructor_absent", "MGV-018",
         "the production durable witness constructor is unreachable"),
        ("WIT-07", "witness_wrong_action", "MGV-007",
         "a witness bound to action A cannot serve action B"),
        ("WIT-08", "head_cannot_replace_witness", "PBV-019",
         "a trusted-head reference is not a commit witness"),
    ]
    return rows("C", "commit-witness", "P21 task §7 witness rules", data)


# --- D. Admission permit -----------------------------------------------------

def experiment_d():
    data = [
        ("PER-01", "permit_through_gate", "",
         "a sealed permit is issued only after the full gate chain"),
        ("PER-02", "permit_cross_action", "MGV-004",
         "a permit for action A cannot drive action B"),
        ("PER-03", "permit_double_consumption", "MGV-005",
         "one permit cannot be consumed twice on the transition store"),
        ("PER-04", "cas_single_winner", "",
         "concurrent compares on one action id admit exactly one winner"),
        ("PER-05", "cas_conflict_recorded", "MGV-009",
         "a stale expected version loses the CAS compare"),
        ("PER-06", "stale_revision_rejected", "MGV-011",
         "authority revision moved after permit issuance"),
        ("PER-07", "unknown_admission_blocked", "MGV-012",
         "an UNKNOWN track cannot be re-admitted"),
        ("PER-08", "policy_deny_zero_count", "MGV-002",
         "policy denial leaves the admission counter at zero"),
        ("PER-09", "permit_not_a_grant", "",
         "a permit never mints effect grant or journal authority"),
        ("PER-10", "primary_path_no_witness", "",
         "primary-evidence actions admit without a pre-action witness"),
    ]
    return rows("D", "admission-permit", "P21 task §8/§9 permit rules", data)


# --- E. Crash atomicity ------------------------------------------------------

def experiment_e():
    data = [
        ("CRH-01", "c01_known_not_started", "",
         "C01 proof validated before consumption is safely retryable"),
        ("CRH-02", "c02_admission_incomplete", "MGV-009",
         "C02 reserved consumption without admission needs reconciliation"),
        ("CRH-03", "c04_ack_loss_committed", "MGV-013",
         "C04 ACK loss after the transition is not a not-started state"),
        ("CRH-04", "c06_staged_append_retryable", "",
         "C06 staged append is not a commit and can be retried"),
        ("CRH-05", "c09_outcome_unknown", "MGV-012",
         "C09 unconfirmed external outcome stays UNKNOWN"),
        ("CRH-06", "c10_concurrent_single_winner", "MGV-009",
         "C10 competing requests resolve through one CAS winner"),
        ("CRH-07", "c11_conflicting_intent", "MGV-007",
         "C11 same action id with different intents is blocked"),
        ("CRH-08", "c14_missing_consumption_state", "MGV-014",
         "C14 recovery without consumption state fails closed"),
        ("CRH-09", "c15_missing_start_state", "MGV-014",
         "C15 recovery without start state fails closed"),
        ("CRH-10", "c16_new_delivery_same_track", "MGV-012",
         "C16 a new delivery id never creates a second logical action"),
        ("CRH-11", "c17_post_commit_rebind", "MGV-007",
         "C17 post-commit rebinding is untrusted recovery state"),
        ("CRH-12", "durable_atomicity_overclaim", "MGV-019",
         "in-process CAS cannot claim cross-process durable atomicity"),
    ]
    return rows("E", "crash-atomicity", "P21 task §10 fault points C01-C18", data)


# --- F. Owner takeover -------------------------------------------------------

def experiment_f():
    data = [
        ("OWN-01", "c12_takeover_revalidation", "MGV-011",
         "C12 takeover mid-admission requires authority revalidation"),
        ("OWN-02", "c13_stale_owner_rejected", "MGV-011",
         "C13 a stale owner fence fails the CAS compare"),
        ("OWN-03", "c18_new_owner_old_witness", "MGV-011",
         "C18 a new owner cannot present the old owner's witness"),
        ("OWN-04", "takeover_preserves_unknown", "",
         "takeover never clears an OUTCOME_UNKNOWN track"),
        ("OWN-05", "owner_epoch_distinct", "",
         "owner generation and execution epoch remain distinct types"),
        ("OWN-06", "new_owner_no_inherited_permit", "MGV-004",
         "the new owner cannot reuse the old owner's action permit"),
    ]
    return rows("F", "owner-takeover", "P21 task §10.3/§13 P9 integration", data)


# --- G. Legacy authority -----------------------------------------------------

def experiment_g():
    data = [
        ("LEG-01", "correction_string_not_authority", "MGV-015",
         "the authorized: string alone is format auxiliary, not authority"),
        ("LEG-02", "correction_requires_structural", "",
         "append_correction_authorized binds stream, seq and evidence"),
        ("LEG-03", "incident_generic_verdict_closed", "MGV-016",
         "verify_cause with a generic verdict is closed in favor of binding"),
        ("LEG-04", "incident_identity_binding", "",
         "cause verification matches incident and evidence identities"),
        ("LEG-05", "hold_place_not_release", "PBV-016",
         "a place proof cannot release the hold"),
        ("LEG-06", "hold_a_not_hold_b", "PBV-016",
         "a proof for hold A cannot authorize hold B"),
        ("LEG-07", "repair_needs_resolved_evidence", "AHV-016",
         "repair still rejects self-consistent-only verdicts"),
        ("LEG-08", "audit_never_grants_effect", "",
         "the audit plane cannot issue EffectGrant"),
    ]
    return rows("G", "legacy-authority", "P21 task §12 authority closure", data)


# --- H. Governance -----------------------------------------------------------

def experiment_h():
    data = [
        ("GOV-01", "frozen_vocabulary", "",
         "22 events / 11 commands / 13 opcodes / 5 decisions stay frozen"),
        ("GOV-02", "fourteen_domains_unchanged", "",
         "no fifteenth HashV1 domain is registered"),
        ("GOV-03", "p17_patch_blocked", "",
         "the alignment patch stays review-only"),
        ("GOV-04", "test_commit_as_production", "MGV-018",
         "test commit evidence cannot pass a production gate"),
        ("GOV-05", "model_atomicity_as_durable", "MGV-019",
         "single-process atomicity cannot be reported as durable"),
        ("GOV-06", "external_exactly_once_unverified", "",
         "no external exactly-once claim is reachable"),
        ("GOV-07", "release_gate_closed", "",
         "maturity stays at RELEASE_BLOCKED with zero registrations"),
        ("GOV-08", "historical_oracles_unchanged", "",
         "P12-P20 oracle corpora keep their case counts"),
    ]
    return rows("H", "governance", "P21 task §22 maturity discipline", data)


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
        experiment_h,
    ):
        cases.extend(builder())
    return {
        "schema": "agentflow.internal.mandatory-security-gate-oracle/1-draft",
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
