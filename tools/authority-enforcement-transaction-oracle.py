#!/usr/bin/env python3
"""Independent Authority Enforcement / D-A Transaction oracle (P24).

Generates expected verdicts for mandatory store-authority enforcement,
resolver-backed repair issuance, commitment encoding compatibility,
the P23 oracle-independence review, the single-authority model
transaction and its crash/recovery boundaries without reading the
Rust implementation.

Experiments (P24 task section 17.1):
  A Store Enforcement     B Ownership / Ledger    C Repair Issuer
  D Commitment Compatibility                       E Oracle Independence
  F D-A Transaction       G Crash Recovery        H D-B / D-C Compatibility
  I Governance

The expected codes are derived from the P24 invariants and the AEV/SAV/
CPC/MGV vocabulary defined in the phase specification:
  * identity digests and self-supplied strings are never authority;
  * only the current registry issuance may back an admission;
  * repair proofs require an authoritative resolver verdict;
  * the commitment parser splits at the last colon and rejects anything
    outside the explicit legal byte domain;
  * the model transaction commits atomically in memory but never claims
    durable production semantics.

Scope: stdlib only; unregistered draft; every case freeze_eligibility=BLOCKED.

Run from the repository root:
    python3 tools/authority-enforcement-transaction-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-authority-enforcement-transaction"
    / "authority-enforcement-transaction-oracle.json"
)

GENERATOR = "tools/authority-enforcement-transaction-oracle.py"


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
            "verdicts derived from the five P24 invariants and the "
            "AEV/SAV/CPC/MGV vocabulary specified in the phase document; "
            "canonicalization and fault rules specified independently; "
            "never copied from Rust output"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
        "expected_error": expected_code,
        "actual": "PENDING_RUST_RUNNER",
        "verdict": "DRAFT_EXPECTED",
    }


def rows(experiment, case_type, source, data):
    out = []
    for index, (title, check, code) in enumerate(data, start=1):
        out.append(
            case(
                f"{experiment}-{index:02d}",
                experiment,
                case_type,
                title,
                source,
                check,
                code,
            )
        )
    return out


# A: mandatory store-authority enforcement.
store_cases = rows(
    "A",
    "store-enforcement",
    "INV-P24-01 registry ownership",
    [
        ("unregistered instance cannot mint a token", "unregistered_token_refused", "SAV-002"),
        ("unbound store CAS fails closed", "unbound_cas_refused", "MGV-002"),
        ("identical digest material gets distinct ledger owners", "identical_digest_distinct_ledger", "AEV-005"),
        ("stale generation cannot mint a current context", "stale_generation_rejected", "AEV-004"),
        ("stale owner fence is rejected", "stale_fence_rejected", "AEV-006"),
        ("TEST_ONLY authority cannot claim production", "test_only_production_blocked", "AEV-007"),
        ("current ownership verifies against its bound store", "current_ownership_verifies", ""),
        ("superseded token is rejected at context minting", "superseded_token_refused", "AEV-005"),
        ("foreign registry context cannot verify the store", "foreign_registry_rejected", "AEV-005"),
        ("bound store tracks its sealed ownership view", "bound_store_tracks_ownership", ""),
    ],
)

# B: ownership and consumption ledger.
ledger_cases = rows(
    "B",
    "ownership-ledger",
    "INV-P24-01 ledger owner",
    [
        ("permit double consumption is rejected", "permit_double_consumption", "CPC-007"),
        ("foreign store consumption is rejected", "foreign_store_consumption", "CPC-006"),
        ("ledger owner mismatch is an AEV-005 condition", "ledger_owner_mismatch", "AEV-005"),
        ("permit consumption needs an ownership-bound store", "unbound_permit_consumption", "MGV-002"),
        ("single-process store-owned claim is supported", "single_process_claim", ""),
        ("distributed single-use claim stays blocked", "distributed_claim_blocked", ""),
        ("store generation is a private-field newtype", "store_generation_type_is_private", ""),
        ("bound store ownership stays observable", "bound_store_tracks_ownership", ""),
    ],
)

# C: resolver-backed repair issuer.
repair_cases = rows(
    "C",
    "repair-issuer",
    "INV-P24-02 repair provenance",
    [
        ("self-supplied context cannot mint a proof", "self_supplied_context_refused", "SAV-010"),
        ("missing authoritative object is rejected", "missing_object_refused", "SAV-010"),
        ("revoked evidence is rejected", "revoked_evidence_refused", "SAV-010"),
        ("authority source mismatch is rejected", "source_mismatch", "SAV-012"),
        ("run/epoch/scope context mismatch is rejected", "run_epoch_scope_mismatch", "SAV-012"),
        ("stale authority revision is rejected", "stale_revision", "SAV-013"),
        ("proof reuse for another operation is rejected", "cross_operation_proof", "SAV-011"),
        ("cross-stream execution is rejected", "cross_stream_execution", "SAV-010"),
        ("head change after issuance blocks execution", "head_change_refused", "SAV-010"),
        ("authorized repair appends once", "happy_path_append", ""),
    ],
)

# D: commitment encoding compatibility.
commitment_cases = rows(
    "D",
    "commitment-compatibility",
    "INV-P24-03 canonical identity",
    [
        ("plain append identity round-trips", "plain_round_trip", ""),
        ("single-colon append identity round-trips", "colon_round_trip", ""),
        ("multi-colon append identity round-trips", "multi_colon_round_trip", ""),
        ("non-ASCII append identity is rejected", "non_ascii_rejected", "SAV-016"),
        ("empty append identity is rejected", "empty_append_rejected", "SAV-016"),
        ("whitespace is rejected", "whitespace_rejected", "SAV-016"),
        ("short digest is rejected", "short_digest_rejected", "SAV-016"),
        ("unknown version fails closed", "unknown_version", "SAV-017"),
        ("legacy key cannot authorize", "legacy_version", "SAV-018"),
        ("repeated version prefix is rejected", "repeated_prefix", "SAV-016"),
    ],
)

# E: the six documented P23 independence-review entries.
review_cases = rows(
    "E",
    "oracle-independence",
    "INV-P24-04 independent oracle",
    [
        ("the review documents six entries", "review_has_six_entries", ""),
        ("every entry carries an independent basis", "all_entries_have_basis", ""),
        ("original mismatch evidence is honestly marked unavailable", "original_evidence_marker", ""),
        ("tampered status markers are rejected", "tamper_marker_rejected", ""),
        ("back-fitted expectations are rejected", "no_backfit_allowed", "AEV-016"),
        ("expectations without a basis are rejected", "expectation_requires_basis", "AEV-015"),
    ],
)

# F: D-A single-authority model transaction.
transaction_cases = rows(
    "F",
    "da-transaction",
    "INV-P24-05 model transaction",
    [
        ("valid transaction commits the atomic state set", "valid_commit", ""),
        ("duplicate transaction id is idempotent", "duplicate_idempotent", ""),
        ("CAS conflict has a single winner", "cas_conflict", "AEV-017"),
        ("TX01 authority fault aborts before commit", "tx01_authority_fault", "AEV-001"),
        ("TX03 partial-state fault aborts cleanly", "tx03_partial_fault", "AEV-018"),
        ("TX11 owner takeover blocks the stale writer", "tx11_takeover", "AEV-006"),
        ("TX13 stale generation is rejected", "tx13_stale_generation", "AEV-004"),
        ("TX14 foreign ledger is rejected", "tx14_foreign_ledger", "AEV-005"),
        ("TX16 already-consumed permit is rejected", "tx16_permit_consumed", "AEV-018"),
        ("TX24 needs a provider idempotency contract", "tx24_provider_idempotency", "AEV-023"),
    ],
)

# G: crash and ACK-loss recovery.
recovery_cases = rows(
    "G",
    "crash-recovery",
    "INV-P24-05 recovery honesty",
    [
        ("commit ACK loss is queried, never retried", "ack_loss_query_not_retry", "AEV-019"),
        ("UNKNOWN outcome blocks blind retry", "tx19_unknown_no_retry", "AEV-021"),
        ("missing recovery snapshot is untrusted", "tx20_missing_snapshot", "AEV-020"),
        ("stale recovery snapshot is rejected", "tx22_stale_snapshot", "AEV-004"),
        ("volatile state loss is honestly marked", "volatile_state_lost", ""),
        ("unknown transaction id is untrusted, not not-applied", "unknown_id_untrusted", ""),
        ("recovery view exposes four fact planes", "four_fact_recovery_view", ""),
        ("ACK kinds stay separately classified", "ack_classification", ""),
    ],
)

# H: D-B/D-C compatibility.
compatibility_cases = rows(
    "H",
    "db-dc-compatibility",
    "INV-P24-05 candidate boundaries",
    [
        ("outbox redelivery needs a provider contract", "outbox_requires_contract", "AEV-023"),
        ("split-commit atomicity overclaim is rejected", "split_overclaim", "AEV-022"),
        ("D-B partial commits stay detectable", "db_partial_commit", ""),
        ("D-A never shows a cross-store window", "da_no_partial_window", ""),
        ("outbox redelivery reuses the logical action id", "outbox_reuses_action_id", ""),
        ("D-C external effect window stays open", "dc_external_window", ""),
    ],
)

# I: governance and frozen surfaces.
governance_cases = rows(
    "I",
    "governance",
    "release discipline",
    [
        ("no durable backend is approved", "no_durable_backend_approved", "AEV-024"),
        ("frozen 22/11/13/5 vocabulary is unchanged", "frozen_vocabulary_unchanged", ""),
        ("evidence inventory keeps one missing source", "domains_unchanged", ""),
        ("P17 alignment patch stays unapplied", "p17_patch_unapplied", ""),
        ("ratified decisions stay at zero", "ratified_zero", ""),
        ("release readiness stays blocked", "release_blocked", ""),
        ("AEV vocabulary endpoints are AEV-001/AEV-026", "aev_vocabulary_endpoints", ""),
        ("P24 matrix dimensions stay 16/16", "matrix_dimensions", ""),
    ],
)

all_cases = (
    store_cases
    + ledger_cases
    + repair_cases
    + commitment_cases
    + review_cases
    + transaction_cases
    + recovery_cases
    + compatibility_cases
    + governance_cases
)

corpus = {
    "schema": "agentflow.internal.authority-enforcement-transaction/1-draft",
    "status_markers": [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ],
    "generator_implementation": GENERATOR,
    "generator_version": "python3-stdlib/1",
    "title": "P24 authority enforcement and D-A transaction oracle",
    "ratified": False,
    "freeze_eligibility": "BLOCKED",
    "case_count": len(all_cases),
    "experiment_counts": {
        "A": len(store_cases),
        "B": len(ledger_cases),
        "C": len(repair_cases),
        "D": len(commitment_cases),
        "E": len(review_cases),
        "F": len(transaction_cases),
        "G": len(recovery_cases),
        "H": len(compatibility_cases),
        "I": len(governance_cases),
    },
    "cases": all_cases,
}


def main():
    OUT.parent.mkdir(parents=True, exist_ok=True)
    rendered = json.dumps(corpus, indent=2, ensure_ascii=False) + "\n"
    OUT.write_text(rendered, encoding="utf-8")
    print(f"wrote {len(all_cases)} cases to {OUT}")


if __name__ == "__main__":
    main()
