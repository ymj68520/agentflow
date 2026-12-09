#!/usr/bin/env python3
"""Independent expected-verdict oracle for the P30 transaction integrity
and recovery closure gate (spec section 13, table A-J, 136 cases).

Expected codes derive solely from the six P30 invariants and the
TIV-001..036 vocabulary. A full-repository prefix audit found no prior
TIV- diagnostic family, so the spec-suggested prefix is registered
unchanged; PCV/TBV and all earlier families stay valid and are never
renumbered. This generator never reads Rust output, never imports
af-spec/af-audit-runtime and uses only the Python standard library.
Expected code "OK" means "accepted / no violation". Every case is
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

GENERATOR = "transaction-integrity-recovery-oracle.py"

# (check, expected_code, title)
GROUP_A_STATE_OWNERSHIP = [
    ("coordinator_owns_stream_and_ledger", "OK", "one aggregate owns both append planes"),
    ("repair_ledger_remains_single_aggregate", "OK", "repair keeps its clone-and-swap ledger"),
    ("da_backend_remains_single_state_machine", "OK", "D-A backend keeps TransactionStateSet"),
    ("no_second_journal_or_registry", "OK", "P30 adds no journal or authority registry"),
    ("protected_append_is_single_algorithm", "OK", "one driver backs coordinator and legacy entry"),
    ("correction_uses_shared_driver", "OK", "correction routes through the shared driver"),
    ("recorder_uses_shared_driver", "OK", "pre-action routes through the shared driver"),
    ("mechanical_append_stays_crate_internal", "OK", "append_protected stays pub(crate)"),
    ("state_owner_documented_per_entry", "OK", "inventory documents all seventeen entries"),
    ("gap_inventory_has_six_closures", "OK", "six P30 gaps are registered and closed"),
    ("reference_patterns_are_swap_based", "OK", "reference patterns use single publication"),
    ("general_projection_path_unaffected", "OK", "general records bypass protected indexes"),
    ("outbox_remains_distinct_from_journal", "OK", "D-C outbox never becomes a journal"),
    ("no_duplicate_consumption_index", "OK", "repair keeps proof index separate by design"),
]

GROUP_B_APPEND_ATOMICITY = [
    ("stage_validate_request", "TIV-003", "VALIDATE_REQUEST fault rejects before state"),
    ("stage_resolve_authority", "TIV-003", "RESOLVE_AUTHORITY fault rejects before state"),
    ("stage_verify_permit", "TIV-003", "VERIFY_PERMIT fault rejects before state"),
    ("stage_prepare_candidate", "TIV-004", "PREPARE_CANDIDATE fault rejects before publication"),
    ("stage_record_consumption", "TIV-004", "RECORD_CONSUMPTION fault leaves zero mutation"),
    ("stage_append_record", "TIV-005", "APPEND_RECORD fault simulates CAS conflict"),
    ("stage_publish_model_state", "TIV-004", "PUBLISH_MODEL_STATE fault prevents the swap"),
    ("pre_publication_leaves_zero_mutation", "OK", "all pre-publication faults are no-mutation"),
    ("return_ack_commits_state", "OK", "RETURN_ACK withholds ACK but keeps the commit"),
    ("head_cas_conflict_code", "TIV-005", "head CAS conflict vocabulary"),
    ("permit_reuse_across_transaction_code", "TIV-007", "permit across transactions rejected"),
    ("permit_reuse_across_record_code", "TIV-006", "permit across record material rejected"),
    ("working_set_corruption_code", "TIV-008", "append working set corruption vocabulary"),
    ("publication_rejected_code", "TIV-004", "publication rejection vocabulary"),
    ("candidate_validation_code", "TIV-003", "candidate validation vocabulary"),
    ("healthy_commit_publishes_once", "OK", "healthy commit yields one record and one consumption"),
]

GROUP_C_COMMIT_AGGREGATE = [
    ("fact_without_domain_code", "TIV-009", "fact candidate without domain rejected"),
    ("fact_without_index_code", "TIV-010", "fact candidate without index rejected"),
    ("generation_mismatch_code", "TIV-011", "domain/fact generation mismatch vocabulary"),
    ("dangling_index_code", "TIV-012", "index pointing at missing fact vocabulary"),
    ("witness_domain_missing_code", "TIV-013", "protected witness requires domain entry"),
    ("aggregate_publication_rejected_code", "TIV-014", "aggregate swap rejection vocabulary"),
    ("working_set_corrupted_code", "TIV-015", "commit working set corruption vocabulary"),
    ("working_set_has_six_fields", "OK", "working set unifies the six mutable structures"),
    ("transaction_index_records_every_protected_commit", "OK", "tx index covers protected commits"),
    ("aggregate_scan_is_public", "OK", "integrity scan is queryable by gates"),
    ("idempotent_redelivery_same_generation", "OK", "redelivery returns the same generation"),
    ("conflicting_material_pcv024", "PCV-024", "conflicting material keeps PCV-024"),
    ("cross_transaction_pcv021", "PCV-021", "cross-transaction target keeps PCV-021"),
    ("general_facts_have_no_domain", "OK", "general facts never carry capability domains"),
    ("protected_and_general_key_spaces_distinct", "OK", "protected/general facts do not collide"),
    ("corruption_hooks_are_test_only", "OK", "corruption simulation is cfg(test) only"),
]

GROUP_D_AUTHORITY_FRESHNESS = [
    ("caller_supplied_current_code", "TIV-016", "bare caller current revision vocabulary"),
    ("current_advanced_code", "TIV-017", "registry advanced after prepare vocabulary"),
    ("foreign_authority_code", "TIV-018", "foreign registry at commit vocabulary"),
    ("source_replaced_code", "TIV-019", "authority source replaced vocabulary"),
    ("store_owner_takeover_code", "TIV-020", "store owner takeover vocabulary"),
    ("resolution_missing_code", "TIV-021", "missing sealed current revision vocabulary"),
    ("sealed_verdict_has_no_public_constructor", "OK", "sealed verdict is registry-minted only"),
    ("registry_advances_invalidate_old_handle", "TIV-017", "stale handle resolves to TIV-017"),
    ("foreign_handle_resolution_code", "TIV-018", "foreign handle resolves to TIV-018"),
    ("bare_u64_removed_from_commit_signature", "OK", "commit signature takes the sealed verdict"),
    ("marker_is_test_only_authority_source", "OK", "verdict carries TEST_ONLY marker"),
    ("production_root_stays_uninhabited", "OK", "ProductionAuthorityRoot cannot exist"),
    ("target_revalidate_requires_sealed_verdict", "OK", "revalidate requires the sealed verdict"),
    ("tbv_family_retained", "OK", "TBV codes remain valid through the boundary map"),
]

GROUP_E_IDEMPOTENCY_CONFLICT = [
    ("identical_redelivery_returns_same_consumption", "OK", "identical redelivery is idempotent"),
    ("different_material_same_identity_code", "TIV-006", "same identity new material conflicts"),
    ("same_permit_new_identity_code", "TIV-007", "single-use permit identity conflict"),
    ("commit_same_tx_different_record_pcv024", "PCV-024", "commit conflict keeps PCV-024"),
    ("commit_foreign_tx_pcv021", "PCV-021", "foreign transaction keeps PCV-021"),
    ("store_same_payload_is_idempotent", "OK", "store redelivery keeps revision"),
    ("store_conflicting_payload_code", "OK", "store reports IDENTITY_CONFLICT outcome"),
    ("ack_lost_redelivery_keeps_sequence", "OK", "ACK-lost redelivery keeps sequence"),
    ("no_auto_retry_on_unknown", "OK", "UNKNOWN outcomes never auto-retry"),
    ("single_use_index_enforced", "OK", "single-use index stays authoritative"),
    ("transaction_index_dedup", "OK", "transaction index prevents duplicate facts"),
    ("material_fingerprint_stable", "OK", "draft hash frames are deterministic"),
    ("identity_conflict_is_explicit_state", "OK", "conflict is an explicit recovery state"),
    ("conflict_takes_precedence_in_classifier", "OK", "classifier resolves conflict first"),
]

GROUP_F_RECOVERY_LINEAGE = [
    ("eight_distinct_state_tokens", "OK", "eight recovery states stay distinct"),
    ("four_evidence_levels", "OK", "four evidence levels stay distinct"),
    ("ack_lost_not_not_applied_code", "TIV-022", "ACK loss is never NOT_APPLIED"),
    ("lineage_broken_code", "TIV-023", "broken lineage vocabulary"),
    ("snapshot_stale_code", "TIV-024", "stale recovery snapshot vocabulary"),
    ("snapshot_inconsistent_code", "TIV-025", "inconsistent snapshot vocabulary"),
    ("volatile_claimed_durable_code", "TIV-026", "volatile loss as durable recovery rejected"),
    ("blind_retry_unknown_code", "TIV-027", "blind UNKNOWN retry vocabulary"),
    ("evidence_insufficient_code", "TIV-028", "insufficient evidence vocabulary"),
    ("volatile_loss_blocks_committed_verdict", "OK", "volatile level cannot back success"),
    ("fact_without_domain_is_recovery_required", "OK", "fact without domain requires recovery"),
    ("unknown_identity_is_outcome_unknown", "OK", "unknown identity stays OUTCOME_UNKNOWN"),
    ("record_does_not_imply_consumption", "OK", "append fact implies no consumption fact"),
    ("consumption_does_not_imply_witness", "OK", "consumption implies no witness fact"),
]

GROUP_G_FAULT_MODEL = [
    ("fault_matrix_has_32_rows", "OK", "32 deterministic fault rows"),
    ("threat_matrix_has_20_rows", "OK", "20 deterministic threat rows"),
    ("ten_pipeline_stages", "OK", "ten pipeline stages defined"),
    ("only_return_ack_may_commit", "OK", "only the ACK stage may leave committed state"),
    ("no_sleep_or_thread_timing", "OK", "faults are enum injections, never timing"),
    ("corruption_is_deterministic", "OK", "corruption hooks are deterministic"),
    ("every_fault_row_has_test_reference", "OK", "fault rows name executable tests"),
    ("every_threat_row_has_mitigation", "OK", "threat rows name mitigations"),
    ("t17_is_explicitly_out_of_scope", "OK", "in-process code execution stays undefended"),
    ("evidence_levels_are_model_verified", "OK", "all rows are MODEL_VERIFIED"),
    ("fault_ids_sequential", "OK", "fault ids are sequential and unique"),
    ("threat_ids_sequential", "OK", "threat ids are sequential and unique"),
]

GROUP_H_STORAGE_CONTRACT = [
    ("only_two_classes_implemented", "OK", "exactly two durability classes implemented"),
    ("commit_advances_revision", "OK", "store commit advances the CAS revision"),
    ("cas_conflict_code", "TIV-030", "store CAS conflict vocabulary"),
    ("fence_rejected_code", "TIV-031", "owner fence rejection vocabulary"),
    ("unsupported_durability_code", "TIV-029", "unsupported durability vocabulary"),
    ("in_memory_durable_masquerade_code", "TIV-032", "in-memory durable masquerade vocabulary"),
    ("duplicate_state_machine_code", "TIV-033", "duplicate state machine vocabulary"),
    ("all_four_durability_claims_rejected", "OK", "fsync/ACK/restart/linearization rejected"),
    ("query_unknown_is_outcome_unknown", "OK", "unknown store query stays OUTCOME_UNKNOWN"),
    ("stale_revision_returns_cas_conflict", "OK", "stale expected revision returns CAS_CONFLICT"),
    ("trait_has_twelve_contract_capabilities", "OK", "contract covers the twelve capabilities"),
    ("snapshot_class_is_in_process_only", "OK", "snapshot class still rejects durable claims"),
]

GROUP_I_DURABLE_ADMISSION = [
    ("fourteen_review_items", "OK", "admission review keeps fourteen items"),
    ("verdict_stays_partial", "OK", "verdict remains PARTIAL"),
    ("three_approvals_false", "OK", "machine/directory/resource approvals stay false"),
    ("candidate_directory_outside_repo", "OK", "candidate directory is outside the repository"),
    ("candidate_never_created", "OK", "candidate directory does not exist"),
    ("admin_approval_required", "OK", "administrator approval remains required"),
    ("overclaim_rejected_tiv034", "TIV-034", "backend approval overclaim rejected"),
    ("overclaim_guard_passes_on_false", "OK", "guard accepts the honest false claim"),
    ("pcv030_preflight_guard_retained", "PCV-030", "PCV-030 preflight guard retained"),
    ("resource_caps_are_documented", "OK", "file and byte caps are documented"),
    ("observed_filesystem_is_read_only_evidence", "OK", "environment facts are read-only"),
    ("no_fsync_experiment", "OK", "no fsync experiment is performed"),
]

GROUP_J_GOVERNANCE = [
    ("journal_events_22", "OK", "22 journal events frozen"),
    ("runtime_commands_11", "OK", "11 runtime commands frozen"),
    ("frozen_opcodes_13", "OK", "13 opcodes frozen"),
    ("internal_decisions_5", "OK", "5 internal decisions frozen"),
    ("tiv_family_has_36_codes", "OK", "TIV family spans 001..036"),
    ("pcv_family_retained_32", "OK", "PCV-001..032 retained"),
    ("release_stays_blocked", "OK", "release readiness stays RELEASE_BLOCKED"),
    ("ratified_decisions_zero", "OK", "ratified decisions stay zero"),
    ("machine_registered_zero", "OK", "machine registrations stay zero"),
    ("no_afidl_or_abi_allocation", "OK", "no AFIDL/ABI is allocated"),
    ("frozen_patch_not_applied", "OK", "P17 alignment patch stays unapplied"),
    ("governance_tamper_codes_retained", "OK", "PCV-031/032 and TIV-035/036 coexist"),
]

GROUPS = [
    ("A", GROUP_A_STATE_OWNERSHIP),
    ("B", GROUP_B_APPEND_ATOMICITY),
    ("C", GROUP_C_COMMIT_AGGREGATE),
    ("D", GROUP_D_AUTHORITY_FRESHNESS),
    ("E", GROUP_E_IDEMPOTENCY_CONFLICT),
    ("F", GROUP_F_RECOVERY_LINEAGE),
    ("G", GROUP_G_FAULT_MODEL),
    ("H", GROUP_H_STORAGE_CONTRACT),
    ("I", GROUP_I_DURABLE_ADMISSION),
    ("J", GROUP_J_GOVERNANCE),
]

# Explicit mapping from the spec's twelve tamper negatives to corpus checks.
TAMPER_COVERAGE = {
    "committed_but_no_append_misjudged_success": [
        "B-pre_publication_leaves_zero_mutation",
        "B-stage_record_consumption",
    ],
    "append_but_no_consumption_index_misjudged_valid": [
        "B-stage_append_record",
        "F-snapshot_inconsistent_code",
    ],
    "commit_fact_lacks_domain_misjudged_valid": [
        "C-fact_without_domain_code",
        "C-witness_domain_missing_code",
    ],
    "index_lacks_fact_misjudged_valid": ["C-dangling_index_code"],
    "self_supplied_revision_misjudged_current": [
        "D-caller_supplied_current_code",
        "D-bare_u64_removed_from_commit_signature",
    ],
    "ack_loss_misjudged_not_applied": ["F-ack_lost_not_not_applied_code"],
    "stale_snapshot_misjudged_current": ["F-snapshot_stale_code"],
    "corrupted_snapshot_misjudged_consistent": ["F-snapshot_inconsistent_code"],
    "volatile_loss_misjudged_durable": ["F-volatile_claimed_durable_code"],
    "provider_unknown_misjudged_auto_retry": ["F-blind_retry_unknown_code"],
    "in_memory_commit_misjudged_durable": [
        "H-in_memory_durable_masquerade_code",
        "H-all_four_durability_claims_rejected",
    ],
    "release_readiness_misjudged_open": ["J-release_stays_blocked"],
}


def case(experiment, index, check, expected_code, title):
    return {
        "case_id": f"{experiment}-{index:02d}",
        "experiment": experiment,
        "title": title,
        "input": {"check": check},
        "expected": {"expected_code": expected_code},
        "generator_implementation": GENERATOR,
        "generator_version": "python3-stdlib/1",
        "independence_basis": (
            "expected verdicts derived from the six P30 invariants and the "
            "TIV-001..036 vocabulary; no Rust output is read"
        ),
        "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
        "freeze_eligibility": "BLOCKED",
    }


def build_cases():
    cases = []
    for experiment, group in GROUPS:
        for index, (check, expected_code, title) in enumerate(group, start=1):
            cases.append(case(experiment, index, check, expected_code, title))
    return cases


def build_corpus():
    cases = build_cases()
    expected_total = sum(len(group) for _, group in GROUPS)
    assert expected_total == 136, expected_total
    assert len(cases) == 136
    assert all(c["freeze_eligibility"] == "BLOCKED" for c in cases)
    return {
        "schema": "agentflow.internal.transaction-integrity-recovery-oracle/1-draft",
        "status_markers": STATUS_MARKERS,
        "generator_implementation": GENERATOR,
        "generator_version": "python3-stdlib/1",
        "case_count": len(cases),
        "group_targets": {experiment: len(group) for experiment, group in GROUPS},
        "tamper_negative_coverage": TAMPER_COVERAGE,
        "freeze_eligibility_default": "BLOCKED",
        "cases": cases,
    }


def main():
    repo_root = Path(__file__).resolve().parents[1]
    out = (
        repo_root
        / "docs/implementation/drafts/runtime-transaction-integrity-recovery"
        / "transaction-integrity-recovery-oracle.json"
    )
    out.parent.mkdir(parents=True, exist_ok=True)
    corpus = build_corpus()
    out.write_text(json.dumps(corpus, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    md5 = __import__("hashlib").md5(out.read_bytes()).hexdigest()
    print(f"wrote {len(corpus['cases'])} cases -> {out}")
    print(f"md5: {md5}")


if __name__ == "__main__":
    main()
