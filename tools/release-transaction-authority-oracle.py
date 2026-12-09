#!/usr/bin/env python3
"""Independent expected-verdict oracle for the P31 release-reachable
transaction authority closure gate (spec section 14, groups A-J, 144 cases).

Expected codes derive solely from the six P31 invariants
(INV-P31-01..06) and the live diagnostic vocabulary. A full-repository
prefix audit found no prior LIV- diagnostic family, so LIV-001..036 is
registered for the P31 linearization conditions while every historical
family (AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV/PCV/TIV, OCV) is
retained and never renumbered. Runtime rejections keep the code the live
Rust path actually emits: the aggregate append driver emits TIV-001..008,
the unified witness guard emits the additive PBV-022 (and TIV-013 on the
protected issuer), the final-commit freshness fence maps onto TIV-017, and
durability overclaim keeps FTV-020/TIV-029..036. LIV is the af-spec
validator vocabulary naming the same linearization conditions.

This generator never reads Rust output, never imports af-spec or
af-audit-runtime and uses only the Python standard library. Expected code
"OK" means "accepted / invariant holds". Every case is freeze-ineligible
experimental bytes.
"""

import json
from pathlib import Path

STATUS_MARKERS = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
]

GENERATOR = "release-transaction-authority-oracle.py"

# (check, expected_code, title)

GROUP_A_RELEASE_ENTRY_REACHABILITY = [
    ("aggregate_is_named_single_owner", "OK", "ProtectedAppendState owns stream, ledger and indexes"),
    ("coordinator_delegates_to_aggregate", "OK", "coordinator commits through the aggregate swap"),
    ("legacy_consume_and_append_is_compat_shim", "OK", "two-ref entry routes through the transient aggregate"),
    ("recorder_uses_shared_aggregate_algorithm", "OK", "pre-action recorder cannot bypass the boundary"),
    ("correction_uses_shared_aggregate_algorithm", "OK", "correction cannot bypass the boundary"),
    ("mechanical_append_stays_crate_internal", "OK", "AuditStream::append_protected remains pub(crate)"),
    ("general_append_rejects_protected_category", "TBV-018", "general append cannot mint a protected record"),
    ("repair_keeps_single_aggregate_swap", "OK", "RepairTransactionLedger keeps clone-and-swap ownership"),
    ("no_new_pub_constructor_for_sealed_permit", "OK", "authority-issued permit constructors stay pub(crate)"),
    ("all_protected_entries_share_one_driver", "OK", "one run_protected_append algorithm backs every entry"),
    ("entry_inventory_leaves_no_unexplained_success", "OK", "every protected success entry is dispositioned"),
    ("test_only_handle_cannot_become_authority_issued", "PCV-001", "test handle provenance cannot elevate"),
    ("external_crate_cannot_name_internal_driver", "E0603", "run_protected_append is invisible to release crates"),
    ("release_probe_denied_surface_grows_to_96", "OK", "96 denied compile probes guard the private surface"),
]

GROUP_B_SINGLE_PUBLICATION = [
    ("aggregate_clones_once_before_swap", "OK", "one self.clone precedes the single assignment"),
    ("single_swap_publishes_stream_and_ledger", "OK", "*state = ProtectedAppendState is one publication"),
    ("no_two_deref_assignments_on_aggregate_path", "OK", "coordinator path has no split two-write tail"),
    ("legacy_shim_materialization_is_fault_free", "OK", "legacy split runs after the aggregate commit"),
    ("legacy_shim_not_claimed_single_aggregate", "OK", "shim documents Result::Err-only atomicity"),
    ("panic_unwind_atomicity_marked_unverified", "OK", "no Drop/catch_unwind; panic safety honestly UNVERIFIED"),
    ("publication_rejected_code", "TIV-004", "pre-swap publication rejection vocabulary"),
    ("candidate_validation_code", "TIV-003", "aggregate candidate validation vocabulary"),
    ("split_owner_publication_liv", "LIV-001", "LIV-001 names the split-owner condition"),
    ("single_publication_boundary_liv", "LIV-008", "LIV-008 names a multiple-publication violation"),
    ("indexes_live_inside_the_aggregate", "OK", "permit and idempotency indexes are ledger fields"),
    ("repair_and_append_share_ownership_principle", "OK", "both use one owner, one clone, one swap"),
    ("candidate_swap_linearity_liv", "LIV-007", "LIV-007 names a non-linear candidate swap"),
    ("aggregate_state_corruption_liv", "LIV-005", "LIV-005 names aggregate corruption"),
]

GROUP_C_LEDGER_STREAM_ATOMICITY = [
    ("stage_validate_request", "TIV-003", "VALIDATE_REQUEST fault rejects before state"),
    ("stage_resolve_authority", "TIV-003", "RESOLVE_AUTHORITY fault rejects before state"),
    ("stage_verify_permit", "TIV-003", "VERIFY_PERMIT fault rejects before state"),
    ("stage_prepare_candidate", "TIV-004", "PREPARE_CANDIDATE fault leaves formal state untouched"),
    ("stage_record_consumption", "TIV-004", "RECORD_CONSUMPTION fault leaves zero mutation"),
    ("stage_append_record", "TIV-005", "APPEND_RECORD fault simulates head CAS conflict"),
    ("stage_publish_model_state", "TIV-004", "PUBLISH_MODEL_STATE fault prevents the swap"),
    ("pre_publication_zero_mutation", "OK", "every pre-publication fault leaves both planes unchanged"),
    ("return_ack_keeps_commit", "OK", "RETURN_ACK withholds ACK but retains the committed fact"),
    ("consumption_without_append_code", "TIV-001", "consumption observable without append rejected"),
    ("append_without_consumption_index_code", "TIV-002", "append without consumption index rejected"),
    ("head_cas_conflict_code", "TIV-005", "head CAS conflict vocabulary"),
    ("permit_reuse_across_transaction", "TIV-007", "permit across transaction identity rejected"),
    ("permit_reuse_across_record", "TIV-006", "permit across record material rejected"),
    ("working_set_corruption_code", "TIV-008", "append working set corruption vocabulary"),
    ("complete_candidate_cross_plane_check", "OK", "consumption, record and indexes agree before swap"),
]

GROUP_D_WITNESS_AUTHORITY = [
    ("legacy_issuer_guards_protected_fact", "PBV-022", "issue_test_witness rejects a domainless protected fact"),
    ("protected_issuer_requires_domain", "TIV-013", "issue_protected_test_witness domain vocabulary"),
    ("healthy_protected_fact_still_witnessable", "OK", "domain present: legacy issuer keeps historical capability"),
    ("general_fact_uses_general_path", "OK", "non-protected facts are absent from protected_index"),
    ("fact_without_domain_rejected", "TIV-009", "commit fact without domain rejected at commit"),
    ("protected_index_foreign_fact", "TIV-012", "protected index pointing at missing fact rejected"),
    ("domain_generation_mismatch", "TIV-011", "domain/fact generation mismatch vocabulary"),
    ("binding_incomplete_rejected", "MGV-007", "bound witness binding mismatch vocabulary"),
    ("cross_transaction_witness_rejected", "LIV-013", "witness reused across transactions rejected"),
    ("cross_action_witness_rejected", "MGV-007", "one fact cannot back another action's witness"),
    ("test_only_fails_production_gate", "PBV-013", "TEST_ONLY witness cannot reach production"),
    ("production_durable_constructor_absent", "PBV-013", "production_durable_witness always errors"),
    ("no_admission_without_guarded_witness", "OK", "mandatory gate blocks admission without a witness"),
    ("witness_failure_grows_no_admission", "OK", "a rejected issuance never starts the action"),
    ("protected_index_survives_domain_removal", "PBV-022", "the unified guard still fires after domain corruption"),
    ("liv_witness_guard_family", "LIV-009", "LIV-009 names the legacy protected-witness entry"),
]

GROUP_E_COMMIT_TIME_FRESHNESS = [
    ("registry_advanced_after_prepare", "TIV-017", "stale CurrentAuthorityRevision at the fence"),
    ("grant_revoked_after_prepare", "TIV-017", "revoked grant cannot commit"),
    ("policy_narrowed_after_prepare", "TIV-017", "narrowed policy cannot commit"),
    ("foreign_registry_revision", "TIV-018", "foreign registry handle at commit rejected"),
    ("source_identity_replaced", "TIV-019", "authority source replacement vocabulary"),
    ("store_generation_changed", "LIV-020", "store owner generation takeover vocabulary"),
    ("owner_takeover_rejected", "ECV-004", "store owner fence/CAS rejection"),
    ("fence_re_resolves_before_swap", "OK", "a second sealed resolution equals the first on the happy path"),
    ("validate_publish_window_change", "TIV-017", "a moved revision in the window fails the fence"),
    ("credential_cross_transaction", "PCV-021", "target reused across transaction identity"),
    ("target_revision_moved", "PCV-022", "target pinned revision moved vocabulary"),
    ("target_material_changed", "PCV-023", "target record material changed vocabulary"),
    ("foreign_handle_resolution", "TBV-006", "foreign handle resolution vocabulary"),
    ("missing_current_revision", "TIV-021", "no sealed current revision at commit"),
    ("caller_supplied_revision", "TIV-016", "bare caller number cannot be a current revision"),
    ("single_owner_serialization_documented", "OK", "freshness is in-process linearization, not distributed"),
]

GROUP_F_TRANSACTION_IDENTITY_IDEMPOTENCY = [
    ("identical_redelivery_idempotent", "OK", "same identity and material returns the same consumption"),
    ("different_material_same_identity", "TIV-006", "conflicting material for one identity rejected"),
    ("same_permit_new_identity", "TIV-007", "single-use permit identity conflict"),
    ("commit_same_tx_different_record", "PCV-024", "duplicate commit fact conflict vocabulary"),
    ("commit_foreign_tx", "PCV-021", "foreign transaction target vocabulary"),
    ("transaction_index_dedups_facts", "OK", "transaction index prevents a second protected fact"),
    ("protected_index_dedups_locations", "OK", "stream/seq/identity index enforces one fact"),
    ("idempotent_redelivery_no_second_record", "OK", "redelivery never appends a second stream record"),
    ("conflict_is_explicit_recovery_state", "OK", "conflict is classified, never silently overwritten"),
    ("material_fingerprint_deterministic", "OK", "draft hash framing is deterministic"),
    ("append_identity_must_equal_key", "PCV-019", "append identity/idempotency key mismatch rejected"),
    ("no_blind_retry_on_unknown", "OK", "UNKNOWN outcomes are queried, not re-executed"),
    ("ack_lost_redelivery_keeps_sequence", "OK", "ACK-lost replay keeps the original sequence"),
    ("single_use_index_authoritative", "OK", "the permit index remains the single-use authority"),
]

GROUP_G_RECOVERY_LINEAGE = [
    ("state_not_prepared_distinct", "OK", "recovery states stay distinct and never collapse"),
    ("committed_in_model_queryable", "OK", "a committed fact is queryable by identity"),
    ("commit_ack_unknown_classified", "OK", "ACK unknown is an explicit state"),
    ("conflict_classified", "OK", "conflicting material is a CONFLICT verdict"),
    ("recovery_required_on_missing_plane", "OK", "missing evidence requires recovery"),
    ("volatile_state_lost_classified", "OK", "destroyed volatile plane is VOLATILE_STATE_LOST"),
    ("outcome_unknown_never_not_applied", "OK", "unknown identity is OUTCOME_UNKNOWN, not NOT_APPLIED"),
    ("ack_lost_not_not_applied", "TIV-022", "ACK loss misclassification vocabulary"),
    ("lineage_broken_code", "TIV-023", "broken recovery lineage vocabulary"),
    ("snapshot_stale_code", "TIV-024", "stale recovery snapshot vocabulary"),
    ("snapshot_inconsistent_code", "TIV-025", "inconsistent snapshot vocabulary"),
    ("volatile_claimed_durable", "TIV-026", "volatile loss as durable recovery rejected"),
    ("blind_retry_unknown", "TIV-027", "blind UNKNOWN retry vocabulary"),
    ("no_implication_chain_inference", "OK", "one plane's fact never implies another plane's fact"),
]

GROUP_H_STORAGE_CONTRACT = [
    ("in_memory_store_conditional_commit", "OK", "in-memory store keeps conditional commits"),
    ("cas_conflict_code", "TIV-030", "store revision CAS conflict vocabulary"),
    ("owner_fence_rejected_code", "TIV-031", "store owner fence rejection vocabulary"),
    ("unsupported_durability_code", "TIV-029", "unsupported durability capability vocabulary"),
    ("in_memory_masquerades_durable", "TIV-032", "in-memory commit as durable rejected"),
    ("duplicate_state_machine_code", "TIV-033", "second workflow state machine rejected"),
    ("no_second_canonical_journal", "OK", "the store never redefines the journal"),
    ("no_second_opcode_or_reducer", "OK", "the store never redefines opcodes or the reducer"),
    ("twenty_candidate_fields_reviewed", "OK", "the 20 durable state field candidates stay reviewed"),
    ("fifteen_transaction_contracts_reviewed", "OK", "the 15 transaction contracts stay answered"),
    ("twelve_resource_constraints_reviewed", "OK", "the 12 resource/isolation constraints stay documented"),
    ("four_durable_claims_rejected", "OK", "fsync/ACK/restart/linearization durability stay rejected"),
]

GROUP_I_DURABLE_ADMISSION = [
    ("admission_verdict_stays_partial", "OK", "prototype admission remains PROTOTYPE_CONTRACT_PARTIAL"),
    ("durable_overclaim_rejected", "FTV-020", "durable recovery overclaim vocabulary"),
    ("honest_false_claim_accepted", "OK", "the overclaim guard accepts the honest false claim"),
    ("backend_approval_overclaim", "TIV-034", "unauthorized backend approval vocabulary"),
    ("no_backend_implemented", "OK", "no SQLite/RocksDB/filesystem adapter exists"),
    ("no_fsync_or_rename_experiment", "OK", "no filesystem durability experiment is run"),
    ("no_process_kill_recovery_claim", "OK", "no kill/restart is used to claim durable recovery"),
    ("candidate_needs_separate_approval", "OK", "a real prototype needs a new independent authorization"),
    ("local_environment_only_reviewed", "OK", "only the current Linux host environment is examined"),
    ("dedicated_directory_required", "OK", "a dedicated isolated test directory is required"),
    ("disk_budget_and_cleanup_documented", "OK", "write budget, file cap and cleanup are documented"),
    ("no_external_dependency_added", "OK", "the prototype adds no unpinned external dependency"),
    ("provider_outcome_stays_unknown", "OK", "the effect provider outcome remains UNKNOWN"),
    ("external_idempotency_unverified", "OK", "external exactly-once remains UNVERIFIED"),
]

GROUP_J_GOVERNANCE_COMPATIBILITY = [
    ("journal_events_22", "OK", "22 journal events remain frozen"),
    ("runtime_commands_11", "OK", "11 runtime commands remain frozen"),
    ("frozen_opcodes_13", "OK", "13 kernel opcodes remain frozen"),
    ("internal_decisions_5", "OK", "5 internal decisions remain frozen"),
    ("hashv1_domains_14", "OK", "14 HashV1 domains remain frozen"),
    ("abi_775_unchanged", "OK", "ABI active count stays 775"),
    ("specifications_74_unchanged", "OK", "specification count stays 74"),
    ("rules_531_unchanged", "OK", "normative rule count stays 531"),
    ("liv_family_spans_001_036", "OK", "the new LIV family spans exactly 001..036"),
    ("pbv022_is_additive_only", "OK", "PBV-022 extends without renumbering PBV-001..021"),
    ("ratified_decisions_zero", "OK", "ratified decisions stay zero"),
    ("field_closed_zero", "OK", "field-closed count stays zero"),
    ("machine_registered_zero", "OK", "machine-registered count stays zero"),
    ("conformance_frozen_zero_and_blocked", "OK", "conformance frozen stays zero; readiness RELEASE_BLOCKED"),
]

GROUPS = [
    ("A", GROUP_A_RELEASE_ENTRY_REACHABILITY),
    ("B", GROUP_B_SINGLE_PUBLICATION),
    ("C", GROUP_C_LEDGER_STREAM_ATOMICITY),
    ("D", GROUP_D_WITNESS_AUTHORITY),
    ("E", GROUP_E_COMMIT_TIME_FRESHNESS),
    ("F", GROUP_F_TRANSACTION_IDENTITY_IDEMPOTENCY),
    ("G", GROUP_G_RECOVERY_LINEAGE),
    ("H", GROUP_H_STORAGE_CONTRACT),
    ("I", GROUP_I_DURABLE_ADMISSION),
    ("J", GROUP_J_GOVERNANCE_COMPATIBILITY),
]

# Spec section 14.3 tamper negatives: each misjudgment is guarded by named
# corpus cases. A tampered expected/provenance must never pass the gate.
TAMPER_COVERAGE = {
    "expected_code_tampered": ["C-stage_publish_model_state", "D-legacy_issuer_guards_protected_fact"],
    "provenance_replaced": ["J-conformance_frozen_zero_and_blocked"],
    "golden_frozen_impersonation": ["J-conformance_frozen_zero_and_blocked"],
    "two_state_writeback_claimed_single_commit": [
        "B-no_two_deref_assignments_on_aggregate_path",
        "B-legacy_shim_not_claimed_single_aggregate",
    ],
    "legacy_witness_bypasses_domain": [
        "D-legacy_issuer_guards_protected_fact",
        "D-protected_index_survives_domain_removal",
    ],
    "domainless_fact_judged_valid": ["D-protected_issuer_requires_domain", "D-fact_without_domain_rejected"],
    "stale_revision_judged_fresh": [
        "E-registry_advanced_after_prepare",
        "E-validate_publish_window_change",
    ],
    "foreign_registry_accepted": ["E-foreign_registry_revision", "E-foreign_handle_resolution"],
    "ack_lost_judged_not_applied": ["G-ack_lost_not_not_applied", "F-ack_lost_redelivery_keeps_sequence"],
    "recovery_missing_judged_not_committed": [
        "G-recovery_required_on_missing_plane",
        "G-lineage_broken_code",
    ],
    "in_memory_store_judged_durable": [
        "H-in_memory_masquerades_durable",
        "I-durable_overclaim_rejected",
    ],
    "release_readiness_illegally_opened": [
        "J-conformance_frozen_zero_and_blocked",
        "I-admission_verdict_stays_partial",
    ],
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
            "expected verdicts derived from the six INV-P31 invariants and the "
            "live diagnostic vocabulary; no Rust output is read"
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
    assert expected_total == 144, expected_total
    assert len(cases) == 144
    assert all(c["freeze_eligibility"] == "BLOCKED" for c in cases)
    assert all(marker != "GOLDEN_FROZEN" for marker in STATUS_MARKERS)
    return {
        "schema": "agentflow.internal.release-transaction-authority-oracle/1-draft",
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
        / "docs/implementation/drafts/runtime-release-transaction-authority"
        / "release-transaction-authority-oracle.json"
    )
    out.parent.mkdir(parents=True, exist_ok=True)
    corpus = build_corpus()
    out.write_text(json.dumps(corpus, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    md5 = __import__("hashlib").md5(out.read_bytes()).hexdigest()
    print(f"wrote {len(corpus['cases'])} cases -> {out}")
    print(f"md5: {md5}")


if __name__ == "__main__":
    main()
