#!/usr/bin/env python3
"""Independent expected-verdict oracle for the P28 protected append binding
closure gate (spec section 11, table A-J, 120 cases).

Expected codes derive solely from the P28 invariants and the PAV-001..030
vocabulary. This generator never reads Rust output, never imports
af-spec/af-audit-runtime and uses only the Python standard library. An
empty expected code means "accepted / no violation". Every case is
freeze-ineligible experimental bytes.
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
        "generator_implementation": "protected-append-binding-closure-oracle.py",
        "generator_version": "python3-stdlib/1",
        "independence_basis": (
            "expected verdicts derived from the five P28 invariants and the "
            "PAV-001..030 vocabulary; no Rust output is read"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
    }


def build_cases():
    cases = []

    # A: permit constructor reachability (12)
    a = [
        ("arbitrary_reference_rejected", "PAV-001", "a non-empty string cannot mint write qualification"),
        ("test_only_cannot_elevate", "PAV-002", "TEST_ONLY provenance cannot claim production authority"),
        ("literal_construction_refused", "PAV-003", "sealed permit fields reject struct literals"),
        ("unrecognized_issuer", "PAV-004", "only the three crate-internal issuers mint authority permits"),
        ("provenance_missing", "PAV-005", "provenance is a mandatory enum field"),
        ("provenance_conflated", "PAV-006", "authority and test provenance stay distinct"),
        ("operation_binding_missing", "PAV-007", "a permit always carries an operation binding"),
        ("test_constructor_requires_handle", "", "the TEST_ONLY factory needs a registry handle"),
        ("permit_is_stream_bound", "", "the binding names one stream identity"),
        ("permit_carries_revision", "", "the binding captures the authority revision"),
        ("three_protected_operations", "", "repair/correction/pre-action are the only operations"),
        ("general_append_needs_no_permit", "", "general projection records use the ordinary entry"),
    ]
    for index, (check, code, title) in enumerate(a, start=1):
        cases.append(case("A", index, check, code, title))

    # B: authority provenance (12)
    b = [
        ("registry_handle_is_mandatory", "PAV-001", "without a handle no TEST_ONLY permit exists"),
        ("foreign_handle_rejected", "", "foreign registry handles are already blocked by TBV-006"),
        ("stale_handle_rejected", "", "stale handles are blocked by TBV-005"),
        ("production_root_unreachable", "PAV-027", "the production authority root is uninhabited"),
        ("cross_process_authority", "PAV-028", "cross-process authority is unsupported in the model"),
        ("authority_issuer_provenance", "", "ledger/correction/recorder issuers mark AuthorityIssued"),
        ("test_factory_provenance", "", "handle factory marks TestOnlyHandle"),
        ("permit_clone_keeps_provenance", "", "cloning preserves the provenance marker"),
        ("no_feature_gated_factory", "", "no cargo feature exposes a write factory"),
        ("snapshot_self_attestation_blocked", "", "P27 TBV-001 remains the first gate"),
        ("authority_revision_captured", "", "permit binding records the revision"),
        ("store_owner_context_unchanged", "", "P24 store ownership stays a separate boundary"),
    ]
    for index, (check, code, title) in enumerate(b, start=1):
        cases.append(case("B", index, check, code, title))

    # C: operation/category binding (14)
    c = [
        ("repair_permit_for_correction", "PAV-008", "PC-01 cross-category rejection"),
        ("correction_permit_for_pre_action", "PAV-008", "PC-02 cross-category rejection"),
        ("pre_action_permit_for_repair", "PAV-008", "PC-03 cross-category rejection"),
        ("foreign_operation_reuse", "PAV-009", "a permit cannot serve another operation id"),
        ("foreign_stream_permit", "PAV-010", "PC-05 stream binding mismatch"),
        ("foreign_proof_permit", "PAV-011", "proof/operation mismatch"),
        ("foreign_run_epoch", "PAV-012", "run/epoch context mismatch"),
        ("stale_revision_replay", "PAV-013", "PC-09 stale permit replay"),
        ("category_enum_closed", "", "ProtectedOperation has exactly three variants"),
        ("unknown_category_is_none", "", "from_category rejects non-protected strings"),
        ("permit_a_for_record_b", "", "PC-04 operation identity stays record-specific"),
        ("duplicate_protected_append_idempotent", "", "identical redelivery returns the same record"),
        ("permit_handoff_does_not_rebind", "", "handoff cannot change the bound stream"),
        ("category_mismatch_detail_carries_pav", "PAV-008", "runtime errors carry the PAV-008 marker"),
    ]
    for index, (check, code, title) in enumerate(c, start=1):
        cases.append(case("C", index, check, code, title))

    # D: repair/correction/pre-action paths (12)
    d = [
        ("repair_happy_path", "", "ledger commit keeps the single write core"),
        ("repair_foreign_proof", "PAV-011", "foreign proof cannot drive backfill"),
        ("repair_unified_ledger", "", "flat and coordinator entries share one ledger"),
        ("correction_happy_path", "", "structured correction authority still succeeds"),
        ("correction_cross_seq", "", "target seq existence is still enforced (PBV-017)"),
        ("correction_without_authority", "", "string-only correction remains a closed shim"),
        ("pre_action_happy_path", "", "recorder permit drives the pre-action append"),
        ("pre_action_foreign_permit", "PAV-008", "foreign permit category rejected"),
        ("pre_action_missing_witness", "", "missing witness still fails the mandatory gate"),
        ("general_projection_kept", "", "primary evidence projections never require a permit"),
        ("direct_protected_append_blocked", "PAV-023", "general commit cannot create protected facts"),
        ("legal_hold_unchanged", "", "legal hold authority does not regress"),
    ]
    for index, (check, code, title) in enumerate(d, start=1):
        cases.append(case("D", index, check, code, title))

    # E: full commitment binding (14)
    e = [
        ("legal_v2_encoding", "", "a canonical V2 key passes encoding validation"),
        ("full_256bit_commitment", "", "the embedded commitment is 64 lowercase hex chars"),
        ("encoding_without_binding", "PAV-014", "encoding validity alone never authorizes"),
        ("cross_binding_commitment", "PAV-015", "commitment from binding B on record A"),
        ("record_core_mismatch", "PAV-016", "live core differs from verified material"),
        ("verified_object_cross_record", "PAV-017", "a verified object cannot target another record"),
        ("commit_target_mismatch", "PAV-018", "wrong stream/seq/head at commit"),
        ("legacy_truncated_commit", "PAV-019", "truncated commitment cannot authorize"),
        ("append_identity_mismatch", "PAV-020", "parsed identity disagrees with the binding"),
        ("unknown_commitment_version", "", "unknown versions stay classified Unknown"),
        ("binding_recomputed_every_time", "", "the target recomputes the current binding commitment"),
        ("action_intent_fields_checked", "", "action/intent/run/epoch are part of the binding"),
        ("evidence_identity_checked", "", "evidence identities feed the record fingerprint"),
        ("head_seq_current", "", "target verification reads the live stream record"),
    ]
    for index, (check, code, title) in enumerate(e, start=1):
        cases.append(case("E", index, check, code, title))

    # F: model commit entry surfaces (12)
    f = [
        ("general_entry_protected_rejected", "PAV-023", "commit_in_model refuses protected records"),
        ("authorization_entry_full_binding", "", "commit_authorization_record requires a target"),
        ("staged_without_validation", "PAV-024", "a staged record cannot become a fact unverified"),
        ("noncanonical_protected_no_fact", "", "non-canonical material never creates a fact"),
        ("general_categories_unchanged", "", "general records keep commit_in_model"),
        ("single_protected_commit_door", "", "exactly one protected commit entry exists"),
        ("target_pins_stream_and_seq", "", "the target binds stream identity and seq"),
        ("target_pins_record_fingerprint", "", "the target pins the record fingerprint"),
        ("target_pins_binding_commitment", "", "the target pins the binding commitment"),
        ("commit_generation_monotonic", "", "fact generations stay monotonic"),
        ("protected_fact_requires_acceptance", "", "an unaccepted append cannot commit"),
        ("receipt_matches_live_record", "", "the receipt reads the live record digest"),
    ]
    for index, (check, code, title) in enumerate(f, start=1):
        cases.append(case("F", index, check, code, title))

    # G: witness/admission separation (10)
    g = [
        ("commit_fact_not_witness", "PAV-021", "a fact cannot be presented as a witness"),
        ("witness_not_admission", "PAV-022", "a witness cannot be presented as admission"),
        ("seven_planes_independent", "", "every plane needs independent evidence"),
        ("witness_second_layer_retained", "", "the P26 parser gate remains after commit"),
        ("admission_requires_own_fact", "", "admission needs its own fact row"),
        ("action_start_separate", "", "action start is its own plane"),
        ("provider_invocation_separate", "", "provider invocation is never inferred"),
        ("outcome_unknown_distinct", "", "outcome observation is a distinct plane"),
        ("binding_verification_separate", "", "binding verification is not an audit commit"),
        ("empty_evidence_reference", "TBV-026", "fact rows reject empty evidence references"),
    ]
    for index, (check, code, title) in enumerate(g, start=1):
        cases.append(case("G", index, check, code, title))

    # H: crash/recovery (12)
    h = [
        ("volatile_loss_honest", "", "destroyed state reports VOLATILE_STATE_LOST"),
        ("not_applied_inference_blocked", "TBV-025", "UNKNOWN never downgrades to NOT_APPLIED"),
        ("insufficient_recovery_evidence", "TBV-026", "missing receipts require recovery evidence"),
        ("replay_uses_committed_identity", "PAV-025", "replay consults the committed fact"),
        ("ack_query_not_retry", "", "ACK loss is a query, never a re-execution"),
        ("rb_partial_markers", "", "R-B reconciliation markers remain explicit"),
        ("dc_outbox_not_journal", "", "the outbox is never a second canonical journal"),
        ("proof_index_volatile", "", "a destroyed proof index cannot be reconstructed"),
        ("single_swap_boundary", "", "the ledger publishes through one aggregate swap"),
        ("unknown_transaction_volatile", "", "unknown repair ids are volatile loss"),
        ("recovery_needs_trusted_handle", "", "repair recovery still resolves a trusted handle"),
        ("crash_before_swap_clean", "", "failure before swap leaves all state untouched"),
    ]
    for index, (check, code, title) in enumerate(h, start=1):
        cases.append(case("H", index, check, code, title))

    # I: durable readiness (12)
    i = [
        ("six_evidence_labels", "", "the review keeps six explicit evidence labels"),
        ("twenty_state_fields", "", "all twenty durable fields are reviewed"),
        ("fifteen_contracts", "", "all fifteen contract questions are reviewed"),
        ("twelve_resource_constraints", "", "twelve resource/isolation constraints are reviewed"),
        ("emergency_ro_history_open", "", "the P25 filesystem fault stays on record"),
        ("current_rw_not_reliability", "", "a writable mount is not crash evidence"),
        ("fsync_unauthorized", "", "no fsync/rename experiment is authorized"),
        ("verdict_stays_partial", "", "the admission verdict cannot improve beyond PARTIAL"),
        ("contract_masquerades_backend", "PAV-026", "a prototype contract is not a backend"),
        ("production_root_requested", "PAV-027", "production authority remains unreachable"),
        ("cross_process_unsupported", "PAV-028", "cross-process authority is blocked"),
        ("no_backend_implemented", "", "the review builds nothing durable"),
    ]
    for index, (check, code, title) in enumerate(i, start=1):
        cases.append(case("I", index, check, code, title))

    # J: governance/compatibility (10)
    j = [
        ("ratified_zero", "", "ratified decisions stay at zero"),
        ("field_closed_zero", "", "field-closed count stays zero"),
        ("machine_registered_zero", "", "machine-registered count stays zero"),
        ("conformance_frozen_zero", "", "conformance-frozen count stays zero"),
        ("release_blocked", "", "release readiness stays RELEASE_BLOCKED"),
        ("p17_patch_unapplied", "", "the compiler alignment patch stays review-only"),
        ("historical_families_retained", "", "AUV..TBV codes remain valid and unrenumbered"),
        ("historical_oracles_untouched", "", "P18-P27 corpus bytes are never rewritten"),
        ("frozen_vocabulary_kept", "PAV-029", "22/11/13/5 vocabulary changes are tamper"),
        ("gate_tamper_detected", "PAV-030", "gate/readiness tamper fails closed"),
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
        "C": 14,
        "D": 12,
        "E": 14,
        "F": 12,
        "G": 10,
        "H": 12,
        "I": 12,
        "J": 10,
    }
    assert len(cases) == 120
    blocked = [item for item in cases if item["freeze_eligibility"] != "BLOCKED"]
    assert not blocked
    corpus = {
        "schema": "agentflow.internal.protected-append-binding-closure/1-draft",
        "status_markers": STATUS_MARKERS,
        "generator_implementation": "protected-append-binding-closure-oracle.py",
        "generator_version": "python3-stdlib/1",
        "experiment_counts": counts,
        "total_cases": len(cases),
        "cases": cases,
    }
    target = Path(
        "docs/implementation/drafts/runtime-protected-append-binding-closure/"
        "protected-append-binding-closure-oracle.json"
    )
    target.parent.mkdir(parents=True, exist_ok=True)
    rendered = json.dumps(corpus, indent=2, ensure_ascii=False) + "\n"
    target.write_text(rendered, encoding="utf-8")
    print(f"wrote {len(cases)} cases to {target}")


if __name__ == "__main__":
    main()
