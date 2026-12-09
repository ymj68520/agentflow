#!/usr/bin/env python3
"""Independent Authority Freshness / Repair Transaction oracle (P25).

Expected verdicts for commit-time authority freshness, transactional
repair consistency, commitment producer/parser closure, D-A recovery,
D-B/D-C boundaries and durable-prototype admission, derived without
reading the Rust implementation.

Experiments (P25 task section 14.1):
  A Commit Authority Freshness   B Atomic Commit Preconditions
  C Repair Transaction            D Repair Crash Recovery
  E Commitment Producer           F Commitment Round-trip
  G D-A Transaction Recovery      H D-B/D-C Compatibility
  I Durable Prototype Preflight   J Governance

Expected codes derive from the five P25 invariants and the FTV vocabulary
specified in the phase document:
  * prepare evidence never authorizes a later commit by itself;
  * proof consumption and repair append commit together or not at all;
  * one legal-domain rule binds producer and parser;
  * missing receipts never imply "not executed";
  * model evidence never implies durability.

Scope: stdlib only; unregistered draft; every case freeze_eligibility=BLOCKED.

Run from the repository root:
    python3 tools/authority-freshness-repair-transaction-oracle.py
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = (
    ROOT
    / "docs/implementation/drafts/runtime-authority-freshness-repair-transaction"
    / "authority-freshness-repair-transaction-oracle.json"
)

GENERATOR = "tools/authority-freshness-repair-transaction-oracle.py"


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
            "verdicts derived from the five P25 invariants and the "
            "FTV vocabulary specified in the phase document; framing "
            "and recovery rules specified independently; never copied "
            "from Rust output"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
        "expected_error": expected_code,
        "actual": "PENDING_RUST_RUNNER",
        "verdict": "DRAFT_EXPECTED",
    }


def rows(experiment, case_type, source, data):
    return [
        case(
            f"{experiment}-{index:02d}",
            experiment,
            case_type,
            title,
            source,
            check,
            code,
        )
        for index, (title, check, code) in enumerate(data, start=1)
    ]


# A: commit authority freshness.
freshness_cases = rows(
    "A",
    "authority-freshness",
    "INV-P25-01 commit-time revalidation",
    [
        ("authority revision stale at commit", "af01_revision_stale", "FTV-001"),
        ("store generation changed", "af02_generation_changed", "FTV-002"),
        ("owner fence changed", "af03_fence_changed", "FTV-003"),
        ("ledger owner changed", "af04_ledger_owner_changed", "FTV-004"),
        ("grant revoked after prepare", "af05_grant_revoked", "FTV-005"),
        ("policy narrowed after prepare", "af06_policy_narrowed", "FTV-005"),
        ("intent changed after prepare", "af07_intent_mismatch", "FTV-006"),
        ("binding changed after prepare", "af08_binding_changed", "FTV-018"),
        ("cas revision advanced", "af09_cas_conflict", "FTV-007"),
        ("evidence revoked after prepare", "af10_evidence_revoked", "FTV-005"),
        ("ownership token superseded", "af11_token_superseded", "FTV-008"),
        ("same transaction id conflicting context", "af12_redelivery_conflict", "FTV-006"),
        ("fresh expectation commits", "fresh_commit", ""),
    ],
)

# B: atomic commit preconditions.
precondition_cases = rows(
    "B",
    "commit-preconditions",
    "INV-P25-01/05 single controlled commit",
    [
        ("cas conflict has a single winner", "cas_single_winner", "FTV-007"),
        ("stale writer fails closed", "stale_writer", "FTV-003"),
        ("conflicting intent rejected", "conflicting_intent", "FTV-006"),
        ("commit failure leaves zero consumption", "no_partial_consumption", ""),
        ("prepare and commit facts are distinct", "three_commit_facts", ""),
        ("model commit never claims durability", "no_durable_claim", "FTV-020"),
        ("unknown auto retry rejected", "unknown_auto_retry", "FTV-021"),
        ("duplicate transaction id idempotent", "duplicate_idempotent", ""),
    ],
)

# C: transactional repair.
repair_cases = rows(
    "C",
    "repair-transaction",
    "INV-P25-02 consumption/append consistency",
    [
        ("happy path consumption and append together", "happy_path", ""),
        ("stale authority rejected", "stale_authority", "FTV-011"),
        ("stream head changed", "head_changed", "FTV-012"),
        ("proof consumed without commit prevented", "no_consumed_without_commit", "FTV-009"),
        ("append without consumption fact", "append_without_consumption", "FTV-010"),
        ("cross stream rejected", "cross_stream", "SAV-010"),
        ("self-supplied proof still closed", "self_supplied_closed", "SAV-010"),
        ("conflicting redelivery rejected", "conflicting_redelivery", "FTV-013"),
        ("idempotent redelivery", "idempotent_redelivery", ""),
        ("append-only history preserved", "append_only", ""),
    ],
)

# D: repair crash recovery.
repair_recovery_cases = rows(
    "D",
    "repair-recovery",
    "INV-P25-04 explicit recovery evidence",
    [
        ("append ack lost is queried", "ack_loss_query", "FTV-014"),
        ("ledger ack lost stays unknown", "ledger_ack_unknown", "FTV-015"),
        ("crash before consumption leaves clean state", "crash_before_consumption", ""),
        ("crash after prepare before commit", "crash_after_prepare", "FTV-009"),
        ("volatile loss reported honestly", "volatile_loss", ""),
        ("missing ledger blocks recovery", "missing_ledger", "FTV-015"),
        ("partial independent owner window", "partial_commit_window", "FTV-022"),
        ("unknown id is not not-applied", "unknown_id", ""),
    ],
)

# E: commitment producer.
producer_cases = rows(
    "E",
    "commitment-producer",
    "INV-P25-03 single legal domain",
    [
        ("illegal empty identity rejected", "empty_identity", "FTV-016"),
        ("non-ascii identity rejected", "non_ascii", "FTV-016"),
        ("over-length identity rejected", "over_length", "FTV-016"),
        ("whitespace identity rejected", "whitespace", "FTV-016"),
        ("control character rejected", "control_character", "FTV-016"),
        ("legal colon identity sealed", "colon_identity", ""),
        ("noncanonical digest rejected", "noncanonical_digest", "FTV-018"),
        ("generator/parser share one rule", "single_domain_rule", ""),
        ("legacy key cannot authorize", "legacy_authorization", "FTV-019"),
        ("unknown version rejected", "unknown_version", "SAV-017"),
    ],
)

# F: commitment round-trip.
roundtrip_cases = rows(
    "F",
    "commitment-roundtrip",
    "INV-P25-03 encode/commit/parse/verify/witness",
    [
        ("plain identity round trip", "plain_roundtrip", ""),
        ("multi-colon round trip", "multi_colon_roundtrip", ""),
        ("leading colon round trip", "leading_colon_roundtrip", ""),
        ("trailing colon round trip", "trailing_colon_roundtrip", ""),
        ("256 byte boundary", "boundary_256", ""),
        ("257 byte rejection", "boundary_257", "FTV-016"),
        ("committed record parses identically", "committed_record", ""),
        ("witness material matches record", "witness_match", ""),
        ("idempotent redelivery keeps one record", "idempotent_record", ""),
    ],
)

# G: D-A transaction recovery.
da_recovery_cases = rows(
    "G",
    "da-transaction-recovery",
    "INV-P25-04/05 model-only recovery",
    [
        ("valid commit", "valid_commit", ""),
        ("cas single winner", "cas_single_winner", "FTV-007"),
        ("commit ack lost query", "commit_ack_lost", "AEV-019"),
        ("duplicate idempotent", "duplicate_idempotent", ""),
        ("conflicting intent", "conflicting_intent", "FTV-006"),
        ("crash before commit", "crash_before_commit", ""),
        ("crash after commit queryable", "crash_after_commit", ""),
        ("volatile state lost", "volatile_state_lost", ""),
        ("stale snapshot", "stale_snapshot", "FTV-002"),
        ("unknown transaction id", "unknown_transaction", ""),
    ],
)

# H: D-B/D-C compatibility.
compatibility_cases = rows(
    "H",
    "db-dc-compatibility",
    "candidate boundaries preserved",
    [
        ("split store partial commit", "split_partial_commit", "FTV-022"),
        ("outbox needs provider contract", "outbox_contract", "AEV-023"),
        ("outbox is not a journal", "outbox_not_journal", ""),
        ("provider unknown blocks redelivery", "provider_unknown", "AEV-023"),
        ("da never shows cross-store window", "da_no_window", ""),
        ("outbox reuses logical action id", "outbox_action_id", ""),
    ],
)

# I: durable prototype preflight.
prototype_cases = rows(
    "I",
    "durable-prototype-preflight",
    "contract without implementation",
    [
        ("twenty minimum durable fields", "twenty_fields", ""),
        ("fifteen contract answers", "fifteen_answers", ""),
        ("blocked machine contracts enumerated", "blocked_contracts", ""),
        ("verdict is partial not approved", "partial_verdict", ""),
        ("durable overclaim rejected", "durable_overclaim", "FTV-020"),
        ("no external dependency", "no_external_dependency", ""),
        ("production use forbidden", "production_forbidden", ""),
        ("fsync requirement specified", "fsync_requirement", ""),
    ],
)

# J: governance.
governance_cases = rows(
    "J",
    "governance",
    "release discipline",
    [
        ("ftv vocabulary endpoints", "ftv_endpoints", ""),
        ("frozen vocabulary unchanged", "frozen_vocabulary", ""),
        ("fourteen domains unchanged", "domains_unchanged", ""),
        ("p17 patch unapplied", "p17_unapplied", ""),
        ("ratified zero", "ratified_zero", ""),
        ("release blocked", "release_blocked", ""),
        ("oracle provenance required", "oracle_provenance", "FTV-024"),
        ("release gate tamper rejected", "release_gate_tamper", "FTV-026"),
    ],
)

all_cases = (
    freshness_cases
    + precondition_cases
    + repair_cases
    + repair_recovery_cases
    + producer_cases
    + roundtrip_cases
    + da_recovery_cases
    + compatibility_cases
    + prototype_cases
    + governance_cases
)

corpus = {
    "schema": "agentflow.internal.authority-freshness-repair-transaction/1-draft",
    "status_markers": [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ],
    "generator_implementation": GENERATOR,
    "generator_version": "python3-stdlib/1",
    "title": "P25 authority freshness and repair transaction oracle",
    "ratified": False,
    "freeze_eligibility": "BLOCKED",
    "case_count": len(all_cases),
    "experiment_counts": {
        "A": len(freshness_cases),
        "B": len(precondition_cases),
        "C": len(repair_cases),
        "D": len(repair_recovery_cases),
        "E": len(producer_cases),
        "F": len(roundtrip_cases),
        "G": len(da_recovery_cases),
        "H": len(compatibility_cases),
        "I": len(prototype_cases),
        "J": len(governance_cases),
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
