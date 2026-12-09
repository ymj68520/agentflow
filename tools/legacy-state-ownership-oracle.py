#!/usr/bin/env python3
"""Independent expected-verdict oracle for the P32 legacy state ownership
closure gate (gate `legacy-state-ownership-closure`).

P32 closes the P31 residual blocker: every release-reachable protected success
now publishes through the single ProtectedAppendState owner, the historical
two-`&mut` ledger entry refuses protected writes (LSV-001), protected facts use
an authoritative three-state class with UNKNOWN failing closed, and unwind
safety is bounded to the pre-publication model.

Expected codes derive solely from the written invariants and a stable
diagnostic vocabulary; this generator never reads Rust output. It uses only
the Python standard library and is reproducible under ``python3 -I``.

Groups (152 cases): A16 B18 C18 D16 E16 F14 G14 H14 I14 J12.
Every case is freeze ineligible; production durable claims stay blocked.
"""

import json
from pathlib import Path

STATUS_MARKERS = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
]
GENERATOR = "legacy-state-ownership-oracle.py"


class L:
    """Stable P32 diagnostic tokens (LSV family + real runtime codes)."""

    # ownership (LSV-001..012)
    DUAL_OWNER_REJECT = "LSV-001"
    SPLIT_REPUBLISH = "LSV-002"
    CORRECTION_OFF_AGGREGATE = "LSV-003"
    PRE_ACTION_OFF_AGGREGATE = "LSV-004"
    FORGED_MIGRATION = "LSV-005"
    ENTRY_WITHOUT_OWNER = "LSV-006"
    SEQ_TWO_OWNER = "LSV-007"
    NON_AGGREGATE_APPEND = "LSV-008"
    EXTERNAL_INDEX_MUTATION = "LSV-009"
    REBUILT_FROM_PARTS = "LSV-010"
    POST_MIGRATION_LEGACY = "LSV-011"
    PUBLICATION_BOUNDARY = "LSV-012"
    # classification (LSV-013..020)
    UNKNOWN_CLASSIFICATION = "LSV-013"
    UNKNOWN_WITNESS_REJECT = "LSV-014"
    GENERAL_WITH_PROTECTED = "LSV-015"
    PROTECTED_AS_GENERAL = "LSV-016"
    MISSING_CLASS = "LSV-017"
    FACT_CATEGORY_CONTRADICTION = "LSV-018"
    CLASS_SPLIT_COMMIT = "LSV-019"
    TRIPLE_LOSS_FAIL_CLOSED = "LSV-020"
    # unwind (LSV-021..027)
    PRE_PUBLICATION_UNWIND = "LSV-021"
    PANIC_VS_ABORT = "LSV-022"
    PROCESS_ABORT_UNVERIFIED = "LSV-023"
    REAL_CRASH_UNVERIFIED = "LSV-024"
    DROP_PANIC_RISK = "LSV-025"
    UNCONTROLLED_UNWIND = "LSV-026"
    FS_RECOVERY_UNVERIFIED = "LSV-027"
    # recovery (LSV-028..033)
    ACK_MISCLASSIFIED = "LSV-028"
    UNKNOWN_AUTO_RETRY = "LSV-029"
    RECOVERY_INDEX_MISSING = "LSV-030"
    VOLATILE_AS_DURABLE = "LSV-031"
    REDELIVERY_SECOND_FACT = "LSV-032"
    LINEAGE_REBUILT = "LSV-033"
    # compatibility / governance (LSV-034..040)
    HISTORICAL_MUTATION = "LSV-034"
    SYMBOL_AS_FROZEN = "LSV-035"
    CASE_RELABEL = "LSV-036"
    API_FROZEN_NO_SOURCE = "LSV-037"
    MEMORY_TO_DURABLE = "LSV-038"
    BACKEND_NO_AUTHORIZATION = "LSV-039"
    READINESS_OPENED = "LSV-040"
    # real codes the runtime actually emits
    LEGACY_RUNTIME_REJECT = "LSV-001"  # cross-family via PCV enum
    WITNESS_GUARD = "PBV-022"
    FRESHNESS_FENCE = "TIV-017"
    DURABLE_OVERCLAIM = "FTV-020"


GROUP_A_LEGACY = [
    ("legacy_consume_and_append_refuses_protected_write", L.LEGACY_RUNTIME_REJECT),
    ("legacy_two_mut_dual_owner_success_entries_zero", L.DUAL_OWNER_REJECT),
    ("legacy_correction_uses_single_aggregate", "OK"),
    ("legacy_pre_action_uses_single_aggregate", "OK"),
    ("shim_functions_removed_from_source", "OK"),
    ("general_audit_append_remains_available", "OK"),
    ("repair_transaction_ledger_keeps_single_swap", "OK"),
    ("protected_append_mechanical_entry_not_release_visible", "OK"),
    ("external_caller_cannot_name_internal_driver", "E0603"),
    ("legacy_read_only_recovery_helpers_preserved", "OK"),
    ("no_unexplained_protected_success_entry", "OK"),
    ("all_protected_entries_share_one_validator", "OK"),
    ("recorder_no_longer_owns_separate_ledger", "OK"),
    ("correction_binding_strength_not_weakened", "OK"),
    ("pre_action_aggregate_commit_one_publication", "OK"),
    ("entry_inventory_machine_pinned", "OK"),
]

GROUP_B_OWNERSHIP = [
    ("aggregate_owns_stream_ledger_indexes", "OK"),
    ("aggregate_commit_is_single_swap", "OK"),
    ("candidate_clone_before_mutation", "OK"),
    ("seven_pre_publication_faults_zero_mutation", "OK"),
    ("return_ack_retains_commit", "OK"),
    ("split_republish_attempt_rejected", L.SPLIT_REPUBLISH),
    ("aggregate_rebuild_from_parts_rejected", L.REBUILT_FROM_PARTS),
    ("external_permit_index_mutation_blocked", L.EXTERNAL_INDEX_MUTATION),
    ("no_second_ledger_or_validator", "OK"),
    ("single_owner_protected_success_count_positive", "OK"),
    ("dual_owner_success_count_zero", L.LEGACY_RUNTIME_REJECT),
    ("unexplained_success_count_zero", "OK"),
    ("forged_migration_result_rejected", L.FORGED_MIGRATION),
    ("non_aggregate_protected_append_rejected", L.NON_AGGREGATE_APPEND),
    ("post_migration_legacy_use_rejected", L.POST_MIGRATION_LEGACY),
    ("single_publication_boundary_enforced", L.PUBLICATION_BOUNDARY),
    ("coordinator_delegates_to_aggregate", "OK"),
    ("full_model_ownership_closure_eligible", "OK"),
]

GROUP_C_SINGLE_PUBLICATION = [
    ("fault_validate_request_rejected", "TIV-003"),
    ("fault_resolve_authority_rejected", "TIV-003"),
    ("fault_verify_permit_rejected", "TIV-003"),
    ("fault_prepare_candidate_rejected", "TIV-004"),
    ("fault_record_consumption_rejected", "TIV-004"),
    ("fault_append_record_rejected", "TIV-005"),
    ("fault_publish_model_state_rejected", "TIV-004"),
    ("healthy_aggregate_commit_publishes_once", "OK"),
    ("identical_redelivery_no_second_record", "OK"),
    ("conflicting_material_rejected", "TIV-006"),
    ("permit_reuse_across_transaction_rejected", "TIV-007"),
    ("head_cas_conflict_rejected", "PCV-020"),
    ("ack_lost_commit_query_only", "OK"),
    ("candidate_cross_plane_validation", "OK"),
    ("indexes_inside_aggregate", "OK"),
    ("no_sequential_two_owner_substitution", L.SEQ_TWO_OWNER),
    ("publication_point_unique", "OK"),
    ("pre_publication_state_byte_identical_on_error", "OK"),
]

GROUP_D_CLASSIFICATION = [
    ("protected_fact_class_protected", "OK"),
    ("general_fact_class_general", "OK"),
    ("unknown_generation_class_unknown", "OK"),
    ("class_committed_with_fact_in_one_candidate", "OK"),
    ("unknown_class_witness_rejected", L.WITNESS_GUARD),
    ("domain_missing_protected_witness_rejected", L.WITNESS_GUARD),
    ("triple_index_loss_still_classifies_authoritatively", "OK"),
    ("triple_loss_with_class_loss_fails_closed", L.WITNESS_GUARD),
    ("general_fact_with_protected_metadata_rejected", L.GENERAL_WITH_PROTECTED),
    ("protected_fact_masquerading_general_rejected", L.PROTECTED_AS_GENERAL),
    ("missing_class_field_is_unknown", L.MISSING_CLASS),
    ("fact_category_contradiction_rejected", L.FACT_CATEGORY_CONTRADICTION),
    ("no_split_class_commit", L.CLASS_SPLIT_COMMIT),
    ("healthy_historical_general_witness_preserved", "OK"),
    ("test_only_fact_never_elevates", "OK"),
    ("classification_unknown_never_defaults_general", L.UNKNOWN_CLASSIFICATION),
]

GROUP_E_WITNESS = [
    ("issue_test_witness_guarded", "OK"),
    ("issue_protected_test_witness_guarded", "OK"),
    ("issue_bound_witness_delegates_guard", "OK"),
    ("production_durable_witness_always_blocked", "PBV-013"),
    ("legacy_issuer_enforces_domain", L.WITNESS_GUARD),
    ("three_signal_fail_closed_classifier", "OK"),
    ("witness_failure_grows_no_admission", "OK"),
    ("protected_index_removal_no_fail_open", "OK"),
    ("domain_removal_rejected_pbv022", L.WITNESS_GUARD),
    ("all_witness_entries_share_guard", "OK"),
    ("foreign_handle_freshness_rejected", "TIV-018"),
    ("final_fence_detects_moved_revision", L.FRESHNESS_FENCE),
    ("same_registry_identity_two_resolves", "OK"),
    ("no_uncontrolled_writer_between_resolves", "OK"),
    ("single_process_linearization_only", "OK"),
    ("cross_process_linearization_blocked", L.PROCESS_ABORT_UNVERIFIED),
]

GROUP_F_UNWIND = [
    ("result_err_distinct_from_unwind", "OK"),
    ("catch_unwind_pre_swap_zero_mutation", "OK"),
    ("post_unwind_owner_remains_usable", "OK"),
    ("post_swap_ack_failure_keeps_commit", "OK"),
    ("no_custom_drop_impl", "OK"),
    ("no_interior_mutability_in_state_modules", "OK"),
    ("no_unsafe_in_state_modules", "OK"),
    ("default_unwind_panic_strategy", "OK"),
    ("process_abort_atomicity_unverified", L.PROCESS_ABORT_UNVERIFIED),
    ("real_crash_durability_unverified", L.REAL_CRASH_UNVERIFIED),
    ("filesystem_recovery_unverified", L.FS_RECOVERY_UNVERIFIED),
    ("panic_not_equivalent_to_abort", L.PANIC_VS_ABORT),
    ("uncontrolled_fault_not_used", L.UNCONTROLLED_UNWIND),
    ("pre_publication_unwind_model_verified_claim", L.PRE_PUBLICATION_UNWIND),
]

GROUP_G_RECOVERY = [
    ("eight_recovery_states_preserved", "OK"),
    ("forbidden_ack_implies_not_applied", L.ACK_MISCLASSIFIED),
    ("unknown_provider_not_auto_retried", L.UNKNOWN_AUTO_RETRY),
    ("missing_recovery_index_verdict", L.RECOVERY_INDEX_MISSING),
    ("volatile_loss_not_durable", L.VOLATILE_AS_DURABLE),
    ("redelivery_never_creates_second_fact", "OK"),
    ("lineage_planes_not_silently_rebuilt", L.LINEAGE_REBUILT),
    ("commit_query_normal", "OK"),
    ("ack_unknown_classified", "OK"),
    ("transaction_conflict_classified", "OK"),
    ("volatile_state_lost_classified", "OK"),
    ("outcome_unknown_never_inferred_success", "OK"),
    ("rb_partial_commit_semantics_preserved", "OK"),
    ("dc_provider_unknown_preserved", "OK"),
]

GROUP_H_STORAGE = [
    ("two_in_process_classes_implemented", "OK"),
    ("three_durable_classes_blocked", "OK"),
    ("fsync_claim_rejected", "OK"),
    ("durable_ack_claim_rejected", "OK"),
    ("restart_claim_rejected", "OK"),
    ("linearization_claim_rejected", "OK"),
    ("no_second_state_machine", "OK"),
    ("durable_overclaim_ftv020", L.DURABLE_OVERCLAIM),
    ("in_memory_not_promoted", L.MEMORY_TO_DURABLE),
    ("backend_needs_separate_authorization", L.BACKEND_NO_AUTHORIZATION),
    ("prototype_still_partial", "OK"),
    ("no_backend_implemented", "OK"),
    ("cas_fence_contract_preserved", "OK"),
    ("durable_admission_reviewed_only", "OK"),
]

GROUP_I_COMPAT = [
    ("historical_oracles_byte_unchanged", "OK"),
    ("historical_projections_byte_unchanged", "OK"),
    ("symbol_name_not_a_frozen_contract", L.SYMBOL_AS_FROZEN),
    ("rust_api_migrated_under_authorization", "OK"),
    ("no_normative_public_contract_source_found", L.API_FROZEN_NO_SOURCE),
    ("frozen_machine_artifact_distinct_from_api", "OK"),
    ("historical_test_expectation_distinct", "OK"),
    ("runtime_case_never_relabeled", L.CASE_RELABEL),
    ("historical_evidence_read_only", L.HISTORICAL_MUTATION),
    ("diagnostic_families_never_renumbered", "OK"),
    ("lsv_family_additive_001_040", "OK"),
    ("pcv001_032_retained", "OK"),
    ("pbv022_additive", "OK"),
    ("full_corpus_inventory_not_five_subset", "OK"),
]

GROUP_J_GOVERNANCE = [
    ("ratified_decisions_zero", "OK"),
    ("field_closed_zero", "OK"),
    ("machine_registered_zero", "OK"),
    ("conformance_frozen_zero", "OK"),
    ("release_readiness_blocked", "OK"),
    ("frozen_22_11_13_5_unchanged", "OK"),
    ("hashv1_domains_14_unchanged", "OK"),
    ("abi_775_unchanged", "OK"),
    ("spec_74_rules_531_unchanged", "OK"),
    ("p17_patch_not_applied", "OK"),
    ("readiness_incorrectly_opened_rejected", L.READINESS_OPENED),
    ("no_commit_push_merge", "OK"),
]

GROUPS = [
    ("A", GROUP_A_LEGACY),
    ("B", GROUP_B_OWNERSHIP),
    ("C", GROUP_C_SINGLE_PUBLICATION),
    ("D", GROUP_D_CLASSIFICATION),
    ("E", GROUP_E_WITNESS),
    ("F", GROUP_F_UNWIND),
    ("G", GROUP_G_RECOVERY),
    ("H", GROUP_H_STORAGE),
    ("I", GROUP_I_COMPAT),
    ("J", GROUP_J_GOVERNANCE),
]

# Checks whose actual is produced by executing the real runtime model.
RUNTIME_CHECKS = {
    "legacy_consume_and_append_refuses_protected_write",
    "seven_pre_publication_faults_zero_mutation",
    "return_ack_retains_commit",
    "healthy_aggregate_commit_publishes_once",
    "identical_redelivery_no_second_record",
    "catch_unwind_pre_swap_zero_mutation",
    "post_unwind_owner_remains_usable",
    "post_swap_ack_failure_keeps_commit",
    "domain_missing_protected_witness_rejected",
    "triple_loss_with_class_loss_fails_closed",
    "unknown_class_witness_rejected",
    "fsync_claim_rejected",
    "durable_ack_claim_rejected",
    "restart_claim_rejected",
    "linearization_claim_rejected",
    "durable_overclaim_ftv020",
    "general_audit_append_remains_available",
    "pre_action_aggregate_commit_one_publication",
    "healthy_historical_general_witness_preserved",
    "head_cas_conflict_rejected",
    "conflicting_material_rejected",
    "final_fence_detects_moved_revision",
    "production_durable_witness_always_blocked",
    "ack_lost_commit_query_only",
}


def build_corpus() -> dict:
    cases = []
    for experiment, group in GROUPS:
        for index, (check, expected_code) in enumerate(group, start=1):
            cases.append(
                {
                    "case_id": f"{experiment}-{index:02d}",
                    "experiment": experiment,
                    "title": check.replace("_", " "),
                    "input": {"check": check},
                    "expected": {"expected_code": expected_code},
                    "generator_implementation": GENERATOR,
                    "reviewer_or_review_status": "INDEPENDENT_DRAFT_REVIEW",
                    "freeze_eligibility": "BLOCKED",
                    "verification_type": (
                        "RUNTIME" if check in RUNTIME_CHECKS else "STRUCTURAL"
                    ),
                }
            )
    assert len(cases) == 152
    runtime = sum(1 for c in cases if c["verification_type"] == "RUNTIME")
    assert runtime >= 24
    assert all(c["freeze_eligibility"] == "BLOCKED" for c in cases)
    return {
        "schema": "agentflow.internal.legacy-state-ownership-oracle/1-draft",
        "status_markers": STATUS_MARKERS,
        "generator_implementation": GENERATOR,
        "generator_version": "python3-stdlib/1",
        "case_count": len(cases),
        "runtime_case_count": runtime,
        "structural_case_count": len(cases) - runtime,
        "group_targets": {
            "A": 16, "B": 18, "C": 18, "D": 16, "E": 16,
            "F": 14, "G": 14, "H": 14, "I": 14, "J": 12,
        },
        "tamper_negative_coverage": {
            "expected_tampered": "any flipped expected code fails",
            "provenance_replaced": "generator identity mismatch rejected",
            "golden_impersonation": "GOLDEN_FROZEN marker rejected",
            "dual_owner_claimed_closed": "legacy dual-owner success pinned to zero",
            "triple_loss_as_general": "UNKNOWN fallback rejected",
            "unknown_witness_allowed": "UNKNOWN witness rejected",
            "unwind_as_crash_durability": "crash claims stay unverified",
            "contract_conflict_deleted": "historical conflict inventory retained",
            "verification_type_relabel": "runtime/structural labels asserted",
            "readiness_opened": "release readiness stays blocked",
        },
        "freeze_eligibility_default": "BLOCKED",
        "cases": cases,
    }


def main() -> None:
    repo_root = Path(__file__).resolve().parents[1]
    out = repo_root / (
        "docs/implementation/drafts/runtime-legacy-state-ownership-closure/"
        "legacy-state-ownership-oracle.json"
    )
    out.parent.mkdir(parents=True, exist_ok=True)
    corpus = build_corpus()
    out.write_text(json.dumps(corpus, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"wrote {len(corpus['cases'])} cases -> {out}")
    print("md5:", __import__("hashlib").md5(out.read_bytes()).hexdigest())


if __name__ == "__main__":
    main()
