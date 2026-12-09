#!/usr/bin/env python3
"""Independent Commitment/Permit Closure oracle (P22).

Generates expected verdicts for full-width commitment, store-scoped
permit consumption, legacy authority closure and recovery-fact
separation without reading the Rust implementation.

Experiments (P22 task §15.1):
  A  Commitment Integrity (full digest, synthetic prefix collision, framing)
  B  Post-commit Binding (committed material, legacy upgrade, rebinding)
  C  Permit Consumption (store/issuer/consumer identity, single use)
  D  Atomicity (gate, recorder, action machine commit windows)
  E  Legacy Authority (correction, hold, repair, incident)
  F  Recovery Refinement (audit/admission/start/outcome, ACK loss)
  G  Durable Candidates (D-A/D-B/D-C simulated transactions)
  H  Governance (ABI, hash domain, RATIFIED, golden, release readiness)

Scope: stdlib only; unregistered draft; every case freeze_eligibility=BLOCKED.

Run from the repository root:
    python3 tools/commitment-permit-closure-oracle.py
"""

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-commitment-permit-closure"
    / "commitment-permit-closure-oracle.json"
)

GENERATOR = "tools/commitment-permit-closure-oracle.py"


def case(case_id, experiment, case_type, title, source_note, check, expected_code):
    """One independent oracle case with the P22 provenance envelope."""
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
            "verdicts derived from the five P22 invariants and the CPC "
            "vocabulary; full-width commitment recomputed independently; "
            "never copied from Rust output or digests"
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


def independent_full_commitment(material: str) -> str:
    """Independent full-width SHA-256 hex commitment (64 chars / 256 bits)."""
    return hashlib.sha256(material.encode("utf-8")).hexdigest()


# --- A. Commitment integrity ------------------------------------------------

def experiment_a():
    full = independent_full_commitment("precommit-binding-v2-fields")
    truncated = full[:16]
    data = [
        ("CMT-01", "full_width_is_64_hex", "",
         "a full-width commitment carries 64 hex characters"),
        ("CMT-02", "truncated_16_hex_rejected", "CPC-001",
         "a 16-hex-char (64-bit) token is a truncated commitment"),
        ("CMT-03", "synthetic_prefix_collision_distinct_full", "",
         "two full digests sharing a prefix remain distinct at full width"),
        ("CMT-04", "framing_length_prefixed", "",
         "length-prefixed framing prevents field-concatenation ambiguity"),
        ("CMT-05", "separator_in_append_identity_safe", "",
         "colons inside an append identity do not create ambiguous material"),
        ("CMT-06", "long_input_not_truncated", "",
         "long field values are fully framed, never silently cut"),
        ("CMT-07", "version_v1_v2_distinct", "CPC-003",
         "a legacy truncated key cannot be read as a full-width V2 key"),
        ("CMT-08", "empty_field_distinct_from_missing", "",
         "an empty field changes the commitment rather than being ignored"),
    ]
    # Demonstrate the information-capacity argument without a collision search.
    assert len(full) == 64
    assert len(truncated) == 16
    return rows("A", "commitment-integrity", "P22 task §3 full-width audit", data)


# --- B. Post-commit binding -------------------------------------------------

def experiment_b():
    data = [
        ("BIN-01", "committed_record_matches_binding", "",
         "a V2 record key promises the full-width binding"),
        ("BIN-02", "post_commit_other_action", "CPC-004",
         "re-binding a committed record to another action is rejected"),
        ("BIN-03", "post_commit_other_intent", "CPC-004",
         "a different intent breaks the committed commitment"),
        ("BIN-04", "legacy_key_under_new_gate", "CPC-003",
         "a P21 truncated key cannot authorize a new witness"),
        ("BIN-05", "witness_without_committed_material", "CPC-005",
         "a witness needs an underlying commit fact"),
        ("BIN-06", "staged_never_committed", "CPC-005",
         "an append that never committed cannot verify a witness"),
        ("BIN-07", "wrong_stream_same_digest", "CPC-004",
         "the same digest on another stream is not the same commitment"),
        ("BIN-08", "full_commitment_in_record_digest", "",
         "the bound idempotency key enters the existing record digest chain"),
    ]
    return rows("B", "postcommit-binding", "P22 task §4 version compatibility", data)


# --- C. Permit consumption --------------------------------------------------

def experiment_c():
    data = [
        ("PER-01", "permit_through_mandatory_gate", "",
         "a permit is issued only by the mandatory gate"),
        ("PER-02", "foreign_store_rejected", "CPC-006",
         "store B cannot consume a permit issued by store A"),
        ("PER-03", "same_action_different_store_rejected", "CPC-006",
         "an identical action context does not unify two stores"),
        ("PER-04", "double_consumption_rejected", "CPC-007",
         "one permit cannot drive two starts"),
        ("PER-05", "two_consumers_single_winner", "",
         "competing consumers resolve through one CAS winner"),
        ("PER-06", "permit_context_modification", "CPC-006",
         "a modified run/context breaks the store binding"),
        ("PER-07", "stale_cas_version", "MGV-009",
         "a stale expected version loses the CAS compare"),
        ("PER-08", "stale_owner_fence", "CPC-011",
         "an advanced owner generation invalidates the permit"),
        ("PER-09", "permit_ack_loss_queryable", "",
         "a lost consumption ACK is resolved by querying the ledger"),
        ("PER-10", "store_identity_deterministic", "",
         "store identity derives from a stable label, not randomness"),
    ]
    return rows("C", "permit-consumption", "P22 task §6 store-scoped rules", data)


# --- D. Atomicity -----------------------------------------------------------

def experiment_d():
    data = [
        ("ATM-01", "gate_recorder_consistency", "",
         "gate admission and recorder counter share the store owner"),
        ("ATM-02", "gate_machine_consistency", "",
         "a lifecycle transition needs a matching permit track"),
        ("ATM-03", "permit_consumed_machine_unconfirmed", "CPC-010",
         "consumption without a machine transition is detectable"),
        ("ATM-04", "admit_without_recorder", "CPC-009",
         "missing recorder state fails closed"),
        ("ATM-05", "no_permit_counter_zero", "",
         "protected action counters stay at zero without a permit"),
        ("ATM-06", "model_atomicity_not_durable", "CPC-019",
         "in-process CAS cannot claim cross-process atomicity"),
        ("ATM-07", "single_process_claim_only", "",
         "the only supported claim is SINGLE_PROCESS_MODEL_ATOMICITY"),
        ("ATM-08", "redelivery_single_logical_track", "",
         "redelivery never creates a second action track"),
    ]
    return rows("D", "atomicity", "P22 task §7 transaction boundary", data)


# --- E. Legacy authority ----------------------------------------------------

def experiment_e():
    data = [
        ("LEG-01", "correction_string_not_authority", "CPC-012",
         "the authorized: string alone cannot append a correction"),
        ("LEG-02", "structured_correction_succeeds", "",
         "CorrectionAuthority + append_correction_authorized works"),
        ("LEG-03", "correction_cross_stream", "PBV-017",
         "a correction proof for another stream is rejected"),
        ("LEG-04", "hold_self_registration_not_production", "CPC-013",
         "a caller-created resolver grants no production authority"),
        ("LEG-05", "hold_place_not_release", "PBV-016",
         "a place proof cannot release a hold"),
        ("LEG-06", "hold_a_not_hold_b", "PBV-016",
         "a hold-A proof cannot authorize hold B"),
        ("LEG-07", "incident_generic_verdict_closed", "CPC-014",
         "a generic authority verdict cannot confirm a cause"),
        ("LEG-08", "incident_bound_evidence_succeeds", "",
         "identity-bound incident cause verification works"),
        ("LEG-09", "repair_generic_verdict_insufficient", "AHV-016",
         "self-consistent-only evidence cannot drive a repair"),
        ("LEG-10", "audit_never_grants_effect", "",
         "the audit plane cannot issue EffectGrant"),
    ]
    return rows("E", "legacy-authority", "P22 task §8-10 authority closure", data)


# --- F. Recovery refinement -------------------------------------------------

def experiment_f():
    data = [
        ("REC-01", "audit_commit_is_not_start", "CPC-016",
         "an audit commit fact does not imply an action start fact"),
        ("REC-02", "admission_is_not_invocation", "",
         "admission and invocation are separate plane states"),
        ("REC-03", "invocation_is_not_outcome", "",
         "a start does not imply an observed outcome"),
        ("REC-04", "audit_ack_loss", "CPC-017",
         "an audit commit ACK loss is classified by its source plane"),
        ("REC-05", "admission_ack_loss", "CPC-017",
         "an admission ACK loss differs from an audit ACK loss"),
        ("REC-06", "invocation_ack_loss", "CPC-017",
         "a start ACK loss never means not-started"),
        ("REC-07", "outcome_ack_loss_unknown", "CPC-018",
         "an outcome ACK loss keeps OUTCOME_UNKNOWN"),
        ("REC-08", "unknown_never_not_applied", "CPC-018",
         "unobservable is not equivalent to did-not-happen"),
        ("REC-09", "takeover_preserves_unknown", "",
         "owner takeover cannot clear an UNKNOWN outcome"),
        ("REC-10", "p21_c07_refined", "",
         "C07 is audit-committed with admission not yet verified"),
    ]
    return rows("F", "recovery-refinement", "P22 task §11 fact separation", data)


# --- G. Durable candidates --------------------------------------------------

def experiment_g():
    data = [
        ("DUR-01", "da_single_transaction_model", "",
         "D-A commits proof/admission/start in one model transaction"),
        ("DUR-02", "da_crash_before_commit", "",
         "D-A leaves no partial state on a pre-commit crash"),
        ("DUR-03", "da_crash_after_commit", "",
         "D-A committed state survives redelivery idempotently"),
        ("DUR-04", "db_partial_commit_window", "CPC-019",
         "D-B split stores exhibit a real non-atomic window"),
        ("DUR-05", "db_stale_writer", "CPC-011",
         "D-B stale writers are rejected by revision/fence"),
        ("DUR-06", "db_inconsistent_recovery", "CPC-019",
         "D-B cannot assume both stores always commit"),
        ("DUR-07", "dc_outbox_redelivery", "",
         "D-C redelivery reuses the logical action identity"),
        ("DUR-08", "dc_unknown_blocks_blind_retry", "CPC-018",
         "D-C without provider idempotency stays UNKNOWN"),
        ("DUR-09", "no_production_durable_claim", "CPC-020",
         "none of the simulations is a production durable transaction"),
        ("DUR-10", "outbox_not_second_journal", "",
         "the outbox candidate never becomes a canonical journal"),
    ]
    return rows("G", "durable-candidates", "P22 task §12 simulation", data)


# --- H. Governance ----------------------------------------------------------

def experiment_h():
    data = [
        ("GOV-01", "frozen_vocabulary", "",
         "22 events / 11 commands / 13 opcodes / 5 decisions stay frozen"),
        ("GOV-02", "fourteen_domains_unchanged", "",
         "no fifteenth HashV1 domain is registered"),
        ("GOV-03", "p17_patch_blocked", "",
         "the alignment patch stays review-only"),
        ("GOV-04", "ratified_zero", "",
         "RATIFIED decisions remain zero"),
        ("GOV-05", "machine_registered_zero", "",
         "no machine registration occurs"),
        ("GOV-06", "production_durable_blocked", "CPC-020",
         "production durable atomicity has no constructor"),
        ("GOV-07", "external_exactly_once_unverified", "",
         "external exactly-once remains unverified"),
        ("GOV-08", "release_gate_closed", "",
         "readiness stays at RELEASE_BLOCKED"),
        ("GOV-09", "historical_oracles_unchanged", "",
         "P12-P21 oracle corpora keep their case counts"),
        ("GOV-10", "distributed_single_use_not_claimed", "",
         "DISTRIBUTED_PERMIT_SINGLE_USE is never a supported claim"),
    ]
    return rows("H", "governance", "P22 task §23 maturity discipline", data)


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
        "schema": "agentflow.internal.commitment-permit-closure-oracle/1-draft",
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
