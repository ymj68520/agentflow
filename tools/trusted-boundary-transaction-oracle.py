#!/usr/bin/env python3
"""Independent expected-verdict oracle for the P27 trusted-boundary and
transaction-integrity gate (spec section 15, table A-J).

The expected codes are derived solely from the P27 invariants and the TBV
vocabulary definition: this generator never reads Rust output, never imports
af-spec/af-audit-runtime and uses only the Python standard library. An empty
expected code means "accepted / no violation". Every case stays
freeze-ineligible because the corpus is experimental bytes.
"""

import json
from pathlib import Path

STATUS_MARKERS = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
]


def case(experiment, index, check, expected_code, title):
    return {
        "case_id": f"{experiment}-{index:02d}",
        "experiment": experiment,
        "title": title,
        "input": {"check": check},
        "expected": {"expected_code": expected_code},
        "generator_implementation": "trusted-boundary-transaction-oracle.py",
        "generator_version": "python3-stdlib/1",
        "independence_basis": (
            "expected verdicts derived from the four P27 invariants and the "
            "TBV-001..028 vocabulary; no Rust output is read"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
    }


def build_cases():
    cases = []

    # A: snapshot self-attestation (12)
    a = [
        ("caller_snapshot_untrusted", "TBV-001", "self-built snapshot is material not authority"),
        ("self_consistent_not_authoritative", "TBV-002", "equal self-made fields prove nothing"),
        ("unregistered_snapshot", "TBV-003", "no published snapshot means no handle"),
        ("revision_self_bump", "TBV-004", "caller cannot advance the source revision"),
        ("stale_clone_commit", "TBV-005", "a held handle is stale after republish"),
        ("foreign_registry", "TBV-006", "handle source identity must match the registry"),
        ("production_root", "TBV-007", "production authority root is uninhabited"),
        ("empty_registry_handle", "TBV-003", "handle issuance before publish fails"),
        ("handle_not_clone", "", "handles cannot be silently duplicated"),
        ("provenance_levels_ordered", "", "four provenance levels keep strict order"),
        ("trusted_handle_resolves", "", "current handle resolves the published snapshot"),
        ("untrusted_binding_rejected", "TBV-001", "caller-supplied binding fails the source guard"),
    ]
    for index, (check, code, title) in enumerate(a, start=1):
        cases.append(case("A", index, check, code, title))

    # B: trusted authority source resolution (12)
    b = [
        ("publish_bumps_revision", "", "publishing advances the monotonic source revision"),
        ("current_revision_advanced", "TBV-008", "prepared revision loses to a newer source"),
        ("source_identity_changed", "TBV-009", "replaced source cannot inherit authority"),
        ("store_source_binding_mismatch", "TBV-010", "handle store binding must match the commit store"),
        ("unbound_store_handle", "TBV-010", "store-scoped commit requires a bound handle"),
        ("proof_without_trusted_source", "TBV-011", "well-formed proof without a handle is rejected"),
        ("missing_machine_contract", "TBV-012", "absent normative source is an explicit block"),
        ("revocation_publishes_new_revision", "", "revocation is a new current revision"),
        ("stale_handle_cannot_bypass_revocation", "TBV-005", "old handle sees the revoked current state"),
        ("cross_registry_rejected", "TBV-006", "registry A handle is foreign to registry B"),
        ("handle_carries_test_marker", "", "trusted handles carry the TEST_ONLY marker"),
        ("classify_bare_snapshot", "", "bare snapshots stay at or below self-consistent"),
    ]
    for index, (check, code, title) in enumerate(b, start=1):
        cases.append(case("B", index, check, code, title))

    # C: commit-time revision / trust boundary (10)
    c = [
        ("fresh_commit_uses_current_revision", "", "the full freshness chain stays usable"),
        ("ecv_revocation_still_observed", "", "live grant object checks remain in force"),
        ("revision_advance_before_commit", "TBV-008", "source revision moves between prepare and commit"),
        ("identity_change_rejected", "TBV-009", "source identity change fails closed"),
        ("fence_store_mismatch", "TBV-010", "store owner/fence is not bound to the source"),
        ("proof_alone_insufficient", "TBV-011", "a proof is not an authority source"),
        ("normative_source_missing", "TBV-012", "test constants cannot replace machine contracts"),
        ("grant_still_checked_after_source", "", "trusted source gate precedes the ECV grant gate"),
        ("frozen_vocabulary_untouched", "", "22/11/13/5 vocabulary and ABI 775 stay fixed"),
        ("single_owner_commit", "", "the model commit stays single-owner, not linearized"),
    ]
    for index, (check, code, title) in enumerate(c, start=1):
        cases.append(case("C", index, check, code, title))

    # D: repair transaction identity (12)
    d = [
        ("coordinator_happy_path", "", "one repair commit yields one committed fact"),
        ("empty_identity_rejected", "TBV-013", "repair without an identity is refused"),
        ("same_identity_conflict", "TBV-014", "identity redelivery with other material conflicts"),
        ("same_identity_idempotent", "", "identical redelivery appends nothing"),
        ("proof_reused_across_transaction", "TBV-015", "one proof cannot serve two identities"),
        ("committed_index_shared", "", "flat and coordinator entries share one index"),
        ("index_bypass_blocked", "TBV-016", "no write core bypasses the committed index"),
        ("direct_proof_use_without_commit", "TBV-017", "record_use alone creates no repair fact"),
        ("direct_backfill_append", "TBV-018", "general append cannot emit AUDIT_BACKFILL"),
        ("ack_lost_is_query_only", "", "ACK loss never triggers a second backfill"),
        ("unknown_identity_volatile", "", "an unknown id is volatile loss, not not-applied"),
        ("flat_entry_uses_ledger", "", "the flat entry delegates with an explicit identity"),
    ]
    for index, (check, code, title) in enumerate(d, start=1):
        cases.append(case("D", index, check, code, title))

    # E: repair ledger ownership (12)
    e = [
        ("single_aggregate_swap", "", "one ledger assignment publishes the whole working set"),
        ("failed_commit_no_consumption", "", "a failed prepare leaves the proof unconsumed"),
        ("proof_index_records_identity", "", "the proof->transaction index is queryable"),
        ("conflict_fingerprint_stable", "TBV-014", "operation/backfill/proof fingerprint conflicts"),
        ("cross_temporary_proof_reuse", "TBV-015", "cross-identity proof reuse is blocked"),
        ("protected_permit_required", "TBV-018", "protected categories require a sealed permit"),
        ("permit_category_mismatch", "TBV-018", "a permit cannot back a different category"),
        ("general_append_still_available", "", "non-protected records use the ordinary entry"),
        ("recovery_fact_queryable", "", "the committed fact is the single recovery source"),
        ("rb_partial_markers_retained", "", "R-B reconciliation markers stay explicit"),
        ("stream_recoverable_from_ledger", "", "the ledger can hand back the owned stream"),
        ("legacy_shims_stay_closed", "", "legacy free-form repair/correction entries stay errors"),
    ]
    for index, (check, code, title) in enumerate(e, start=1):
        cases.append(case("E", index, check, code, title))

    # F: canonical pre-commit (10)
    f = [
        ("verified_record_seals", "", "legal material seals into a verified pre-commit record"),
        ("noncanonical_pre_commit", "TBV-019", "non-canonical key fails before any commit fact"),
        ("legacy_pre_commit_authorization", "TBV-020", "truncated commitment cannot authorize"),
        ("unknown_pre_commit_version", "TBV-021", "unknown versions fail closed"),
        ("record_key_mismatch", "TBV-022", "core and key disagreement is rejected pre-commit"),
        ("post_commit_rebinding", "TBV-023", "a new context cannot attach to an old record"),
        ("commit_fact_requires_verified_record", "", "the authorization commit cross-checks the record"),
        ("general_commit_blocks_noncanonical", "TBV-019", "general entry cannot sneak in protected material"),
        ("witness_gate_remains_second_layer", "", "the P26 witness parser gate still exists"),
        ("general_category_rejected_by_gate", "TBV-018", "the pre-commit gate serves protected categories only"),
    ]
    for index, (check, code, title) in enumerate(f, start=1):
        cases.append(case("F", index, check, code, title))

    # G: security fact separation (10)
    g = [
        ("seven_planes_distinct", "", "seven fact planes need separate evidence"),
        ("audit_masquerades_admission", "TBV-024", "an audit fact is not an admission fact"),
        ("unknown_downgraded_to_not_applied", "TBV-025", "UNKNOWN never becomes NOT_APPLIED"),
        ("missing_receipt_without_recovery", "TBV-026", "missing receipts require recovery evidence"),
        ("witness_is_not_provider_invocation", "", "witness and provider planes stay independent"),
        ("empty_evidence_reference_rejected", "TBV-026", "fact rows require independent references"),
        ("admission_requires_own_evidence", "", "the admission plane needs its own fact row"),
        ("action_start_separate_from_admission", "", "action start is its own plane"),
        ("outcome_unknown_distinct_plane", "", "outcome observation is independent of invocation"),
        ("binding_verification_separate_plane", "", "binding verification is not an audit commit"),
    ]
    for index, (check, code, title) in enumerate(g, start=1):
        cases.append(case("G", index, check, code, title))

    # H: crash / recovery (10)
    h = [
        ("volatile_loss_honest", "", "destroyed in-memory state reports VOLATILE_STATE_LOST"),
        ("no_not_applied_inference", "TBV-025", "a missing receipt is never an automatic no-op"),
        ("insufficient_recovery_evidence", "TBV-026", "UNKNOWN stays UNKNOWN without evidence"),
        ("four_planes_retained", "", "audit/admission/invocation/outcome planes stay separate"),
        ("ack_query_not_retry", "", "commit ACK loss is a query path"),
        ("outbox_not_journal", "", "the D-C outbox is never a second canonical journal"),
        ("db_partial_markers", "", "D-B partial commit keeps reconciliation markers"),
        ("restart_cannot_reconstruct_index", "", "a destroyed proof index cannot be rebuilt"),
        ("recovery_requires_current_handle", "", "repair recovery still resolves a trusted handle"),
        ("crash_before_consumption_clean", "", "failure before swap leaves every state untouched"),
    ]
    for index, (check, code, title) in enumerate(h, start=1):
        cases.append(case("H", index, check, code, title))

    # I: durable prototype admission (12)
    i = [
        ("six_evidence_labels", "", "the review uses six explicit evidence labels"),
        ("twenty_state_fields", "", "all twenty durable fields keep review rows"),
        ("fifteen_contract_questions", "", "all fifteen contract questions are reviewed"),
        ("twelve_resource_constraints", "", "twelve resource/isolation constraints are reviewed"),
        ("emergency_ro_history_open", "", "the P25 filesystem fault keeps environment evidence missing"),
        ("current_rw_not_reliability", "", "a writable mount is not crash/restart evidence"),
        ("fsync_remains_unauthorized", "", "no fsync/rename experiment is authorized"),
        ("verdict_stays_partial", "", "the admission verdict cannot improve beyond PARTIAL"),
        ("dedicated_partition_missing", "", "no isolated test partition is approved"),
        ("production_evidence_blocked", "", "production evidence is structurally blocked"),
        ("overclaim_rejected", "TBV-027", "prototype review cannot claim production durability"),
        ("no_backend_implemented", "", "the review prepares approval inputs, it builds nothing"),
    ]
    for index, (check, code, title) in enumerate(i, start=1):
        cases.append(case("I", index, check, code, title))

    # J: governance / compatibility (12)
    j = [
        ("ratified_zero", "", "ratified decisions stay at zero"),
        ("field_closed_zero", "", "field-closed count stays zero"),
        ("machine_registered_zero", "", "machine-registered count stays zero"),
        ("conformance_frozen_zero", "", "conformance-frozen count stays zero"),
        ("release_blocked", "", "release readiness stays RELEASE_BLOCKED"),
        ("p17_patch_unapplied", "", "the compiler alignment patch stays review-only"),
        ("historical_families_retained", "", "AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV stay valid"),
        ("historical_oracles_untouched", "", "P18-P26 oracle bytes are never rewritten"),
        ("journal_vocabulary_frozen", "", "22/11/13/5 vocabulary stays frozen"),
        ("no_v3_commitment", "", "no V3 commitment is introduced"),
        ("gate_tamper_detected", "TBV-028", "gate/readiness tamper fails closed"),
        ("oracle_provenance_independent", "TBV-028", "non-Python provenance is rejected by the gate"),
    ]
    for index, (check, code, title) in enumerate(j, start=1):
        cases.append(case("J", index, check, code, title))

    return cases


def main():
    cases = build_cases()
    counts = {}
    for item in cases:
        counts[item["experiment"]] = counts.get(item["experiment"], 0) + 1
    assert counts == {
        "A": 12,
        "B": 12,
        "C": 10,
        "D": 12,
        "E": 12,
        "F": 10,
        "G": 10,
        "H": 10,
        "I": 12,
        "J": 12,
    }
    assert len(cases) == 112
    blocked = [item for item in cases if item["freeze_eligibility"] != "BLOCKED"]
    assert not blocked
    corpus = {
        "schema": "agentflow.internal.trusted-boundary-transaction/1-draft",
        "status_markers": STATUS_MARKERS,
        "generator_implementation": "trusted-boundary-transaction-oracle.py",
        "generator_version": "python3-stdlib/1",
        "experiment_counts": counts,
        "total_cases": len(cases),
        "cases": cases,
    }
    target = Path(
        "docs/implementation/drafts/runtime-trusted-boundary-transaction/"
        "trusted-boundary-transaction-oracle.json"
    )
    target.parent.mkdir(parents=True, exist_ok=True)
    rendered = json.dumps(corpus, indent=2, ensure_ascii=False) + "\n"
    target.write_text(rendered, encoding="utf-8")
    print(f"wrote {len(cases)} cases to {target}")


if __name__ == "__main__":
    main()
