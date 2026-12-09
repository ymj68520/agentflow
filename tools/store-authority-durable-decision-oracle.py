#!/usr/bin/env python3
"""Independent Store Authority / Durable Decision oracle (P23).

Generates expected verdicts for store identity provenance, ledger
ownership, operation-scoped repair authority, hold trust origin,
commitment canonicalization and the D-A/D-B/D-C durable decision
without reading the Rust implementation.

Experiments (P23 task section 15.1):
  A Store Identity     B Consumption Ledger   C Repair Authorization
  D Legal Hold         E Commitment Canonicalization
  F Durable D-A        G Durable D-B          H Durable D-C
  I Decision / Governance

Scope: stdlib only; unregistered draft; every case freeze_eligibility=BLOCKED.

Run from the repository root:
    python3 tools/store-authority-durable-decision-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-store-authority-durable-preflight"
    / "store-authority-durable-decision-oracle.json"
)

GENERATOR = "tools/store-authority-durable-decision-oracle.py"


def case(case_id, experiment, case_type, title, source_note, check, expected_code):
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
            "verdicts derived from the five P23 invariants and SAV "
            "vocabulary; canonicalization rules specified independently; "
            "never copied from Rust output"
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


# --- A. Store identity ------------------------------------------------------

def experiment_a():
    data = [
        ("SID-01", "same_label_distinct_instances", "SAV-002",
         "identical labels without registry resolution are not authority"),
        ("SID-02", "default_store_identity_is_label_only", "SAV-001",
         "the default in-process label cannot self-attest ownership"),
        ("SID-03", "caller_supplied_identity_not_trusted", "SAV-001",
         "a caller-constructed identity reaches only label well-formed"),
        ("SID-04", "rebuilt_store_does_not_inherit_permits", "SAV-004",
         "a new generation invalidates earlier permits"),
        ("SID-05", "cloned_state_does_not_share_authority", "SAV-003",
         "a snapshot clone is a distinct physical instance"),
        ("SID-06", "same_action_context_distinct_store", "SAV-003",
         "matching action context never unifies two stores"),
        ("SID-07", "unregistered_instance_resolution", "SAV-002",
         "resolution without an ownership binding fails"),
        ("SID-08", "generation_regression_rejected", "SAV-004",
         "registering an older generation is rejected"),
        ("SID-09", "owner_generation_n_permit_at_n_plus_one", "SAV-004",
         "owner fence movement invalidates the permit via the store generation"),
        ("SID-10", "test_registry_cannot_issue_production", "",
         "production store authority has no constructor"),
    ]
    return rows("A", "store-identity", "P23 task section 3-4", data)


# --- B. Consumption ledger -------------------------------------------------

def experiment_b():
    data = [
        ("LED-01", "permit_consumed_once", "",
         "the first consumption on the owning store succeeds"),
        ("LED-02", "permit_double_consumption", "CPC-007",
         "a second consumption of the same permit is rejected"),
        ("LED-03", "foreign_store_consumption", "CPC-006",
         "a permit presented to another store is rejected"),
        ("LED-04", "cross_generation_consumption", "SAV-004",
         "a permit cannot be consumed at a newer generation"),
        ("LED-05", "two_consumers_single_winner", "",
         "CAS admits exactly one competing consumer"),
        ("LED-06", "stale_cas_version", "MGV-009",
         "a stale expected version loses the compare"),
        ("LED-07", "stale_owner_fence", "SAV-007",
         "an advanced fence blocks the transition"),
        ("LED-08", "ledger_owner_mismatch", "SAV-005",
         "ledger and state owner must share the controlled context"),
        ("LED-09", "ack_loss_no_second_logical_action", "",
         "a lost consumption ACK is resolved by querying the ledger"),
        ("LED-10", "distributed_single_use_not_claimed", "",
         "only STORE_SCOPED consumption is verifiable"),
    ]
    return rows("B", "consumption-ledger", "P23 task section 5-6", data)


# --- C. Repair authorization ------------------------------------------------

def experiment_c():
    data = [
        ("REP-01", "generic_verdict_cannot_repair", "SAV-010",
         "an authority-sufficient verdict is not an operation proof"),
        ("REP-02", "structured_repair_proof_succeeds", "",
         "a sealed RepairAuthorityProof drives an authorized backfill"),
        ("REP-03", "repair_proof_cross_stream", "SAV-012",
         "a proof for stream A cannot repair stream B"),
        ("REP-04", "repair_proof_cross_operation", "SAV-011",
         "a proof cannot authorize a different repair operation id"),
        ("REP-05", "repair_evidence_mismatch", "SAV-012",
         "evidence identity/digest must match the proof"),
        ("REP-06", "repair_run_epoch_mismatch", "SAV-012",
         "run/epoch context is part of the operation binding"),
        ("REP-07", "repair_stale_revision", "SAV-013",
         "a zero or expired authority revision is rejected"),
        ("REP-08", "repair_creates_no_grant", "",
         "repair appends history but never issues grant/policy facts"),
        ("REP-09", "repair_keeps_append_only", "",
         "backfill never overwrites an existing audit record"),
        ("REP-10", "repair_unknown_stays_unknown", "",
         "STILL_UNKNOWN is never rewritten to NOT_APPLIED"),
    ]
    return rows("C", "repair-authorization", "P23 task section 7", data)


# --- D. Legal hold trust ----------------------------------------------------

def experiment_d():
    data = [
        ("HOLD-01", "self_registered_credential_test_only", "SAV-014",
         "a caller registry cannot grant production hold authority"),
        ("HOLD-02", "place_proof_cannot_release", "PBV-016",
         "place and release remain distinct operations"),
        ("HOLD-03", "hold_a_proof_not_hold_b", "PBV-016",
         "a proof is bound to one hold identity"),
        ("HOLD-04", "cross_security_boundary", "AUV-015",
         "holds cannot cross their security boundary"),
        ("HOLD-05", "stale_hold_revision", "PBV-006",
         "an expired credential revision is rejected"),
        ("HOLD-06", "index_rebuild_keeps_holds", "",
         "projection rebuild never clears an active hold"),
    ]
    return rows("D", "legal-hold", "P23 task section 8", data)


# --- E. Commitment canonicalization ----------------------------------------

def experiment_e():
    data = [
        ("CAN-01", "canonical_v2_round_trip", "",
         "strict parsing reconstructs the identical key"),
        ("CAN-02", "legacy_key_under_v2_gate", "SAV-018",
         "a truncated legacy key cannot authorize a new action"),
        ("CAN-03", "unknown_version_fail_closed", "SAV-017",
         "an unrecognized prefix is rejected, not guessed"),
        ("CAN-04", "uppercase_hex_non_canonical", "SAV-016",
         "only lowercase hex is canonical"),
        ("CAN-05", "whitespace_rejected", "SAV-016",
         "leading/trailing whitespace breaks canonicality"),
        ("CAN-06", "extra_separator_rejected", "SAV-016",
         "additional colon sections are ambiguous"),
        ("CAN-07", "short_digest_rejected", "SAV-016",
         "a digest shorter than 64 hex chars is truncated"),
        ("CAN-08", "long_digest_rejected", "SAV-016",
         "a digest longer than 64 hex chars is malformed"),
        ("CAN-09", "non_hex_characters_rejected", "SAV-016",
         "characters outside 0-9a-f fail parsing"),
        ("CAN-10", "repeated_prefix_rejected", "SAV-016",
         "duplicated version markers are non-canonical"),
    ]
    return rows("E", "commitment-canonicalization", "P23 task section 10", data)


# --- F. Durable D-A ---------------------------------------------------------

def experiment_f():
    data = [
        ("DA-01", "single_owner_transaction_model", "",
         "admission/consumption/start share one model transaction"),
        ("DA-02", "crash_before_commit_no_partial_state", "",
         "an interrupted D-A transaction leaves no partial commit"),
        ("DA-03", "crash_after_commit_idempotent_redelivery", "",
         "committed state survives redelivery without a second start"),
        ("DA-04", "cas_single_winner", "",
         "competing transitions resolve to one winner"),
        ("DA-05", "old_fence_rejected", "SAV-007",
         "a stale owner fence cannot commit"),
        ("DA-06", "external_effect_not_atomic", "SAV-020",
         "provider effects stay outside the in-process transaction"),
    ]
    return rows("F", "durable-da", "P23 task section 11.1", data)


# --- G. Durable D-B ---------------------------------------------------------

def experiment_g():
    data = [
        ("DB-01", "audit_commit_action_fail_window", "SAV-019",
         "split stores exhibit a real non-atomic window"),
        ("DB-02", "action_commit_audit_ack_lost", "SAV-019",
         "independent ACKs cannot be assumed correlated"),
        ("DB-03", "stale_writer_rejected", "SAV-007",
         "a writer observing an old revision is fenced"),
        ("DB-04", "recovery_without_correlation_blocked", "SAV-019",
         "missing cross-store correlation fails closed in the split-store model"),
        ("DB-05", "one_side_unknown_requires_reconciliation", "",
         "partial success routes to reconciliation, not retry"),
        ("DB-06", "repair_is_not_new_authority", "",
         "backfill cannot bridge the split-store authority gap"),
    ]
    return rows("G", "durable-db", "P23 task section 11.2", data)


# --- H. Durable D-C ---------------------------------------------------------

def experiment_h():
    data = [
        ("DC-01", "outbox_intent_dispatch_separation", "",
         "intent write and external dispatch are distinct facts"),
        ("DC-02", "redelivery_keeps_logical_action", "",
         "redelivery reuses the protected action identity"),
        ("DC-03", "provider_unknown_blocks_blind_retry", "SAV-020",
         "without an idempotency contract retry is blocked"),
        ("DC-04", "takeover_preserves_unknown", "",
         "owner takeover never clears outbox UNKNOWN state"),
        ("DC-05", "outbox_not_second_journal", "",
         "the candidate never becomes a canonical journal"),
        ("DC-06", "outbox_creates_no_grant_authority", "",
         "outbox entries do not issue grant or policy facts"),
    ]
    return rows("H", "durable-dc", "P23 task section 11.3", data)


# --- I. Decision and governance ---------------------------------------------

def experiment_i():
    data = [
        ("GOV-01", "conditional_preference_is_d_a", "",
         "D-A has the clearest single-owner transaction boundary"),
        ("GOV-02", "decision_requires_evidence", "SAV-021",
         "a preference without simulation evidence is invalid"),
        ("GOV-03", "no_durable_backend_approved", "SAV-019",
         "the decision never ratifies a production backend"),
        ("GOV-04", "prototype_contract_has_blocked_fields", "",
         "reconciliation reference remains a missing machine contract"),
        ("GOV-05", "frozen_vocabulary_unchanged", "",
         "22/11/13/5 protocol counts stay fixed"),
        ("GOV-06", "fourteen_domains_unchanged", "",
         "no fifteenth HashV1 domain is registered"),
        ("GOV-07", "p17_patch_still_unapplied", "",
         "the compiler alignment patch remains review-only"),
        ("GOV-08", "ratified_zero", "",
         "RATIFIED decisions remain zero"),
        ("GOV-09", "external_exactly_once_unverified", "",
         "external exactly-once has no supporting contract"),
        ("GOV-10", "release_gate_stays_blocked", "",
         "readiness remains RELEASE_BLOCKED"),
    ]
    return rows("I", "decision-governance", "P23 task section 12-13", data)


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
        experiment_i,
    ):
        cases.extend(builder())
    return {
        "schema": "agentflow.internal.store-authority-durable-decision-oracle/1-draft",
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
