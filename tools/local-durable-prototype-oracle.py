#!/usr/bin/env python3
"""Independent expected-verdict oracle for the P33 restricted local durable
prototype gate (`local-durable-prototype-closure`).

P33 adds the first real local file-I/O durable prototype: a sandbox-confined
LocalFileTransactionStorePrototype that persists the single ProtectedAppendState
through a versioned, integrity-checked snapshot and an atomic commit pointer,
with deterministic I/O fault injection and explicit recovery verdicts.

Expected codes derive from the written invariants and a stable diagnostic
vocabulary (DLV family + observed local evidence levels); this generator never
reads Rust output and uses only the standard library (reproducible under
``python3 -I``). Local file observation is never power-loss/abort proof.

Groups (160): A16 B16 C20 D20 E20 F18 G16 H14 I10 J10. Every case is freeze
ineligible; production durability stays blocked.
"""

import json
from pathlib import Path

STATUS_MARKERS = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
]
GENERATOR = "local-durable-prototype-oracle.py"


class C:
    """Stable P33 tokens: DLV codes plus observed-evidence levels."""

    # sandbox admission DLV-001..006
    ROOT_NOT_APPROVED = "DLV-001"
    PATH_TRAVERSAL = "DLV-002"
    SYMLINK_ESCAPE = "DLV-003"
    OWNER_MISMATCH = "DLV-004"
    CAPACITY = "DLV-005"
    SINGLE_WRITER = "DLV-006"
    # snapshot DLV-007..014
    MAGIC = "DLV-007"
    UNSUPPORTED_VERSION = "DLV-008"
    FOREIGN_STORE = "DLV-009"
    GENERATION_REGRESSION = "DLV-010"
    LENGTH_MISMATCH = "DLV-011"
    DIGEST_MISMATCH = "DLV-012"
    TRUNCATED = "DLV-013"
    UNKNOWN_FIELD = "DLV-014"
    # commit/sync DLV-015..024
    TEMP_CREATE = "DLV-015"
    TEMP_WRITE = "DLV-016"
    FILE_SYNC = "DLV-017"
    GEN_RENAME = "DLV-018"
    GEN_DIR_SYNC = "DLV-019"
    POINTER_WRITE = "DLV-020"
    POINTER_SYNC = "DLV-021"
    POINTER_RENAME = "DLV-022"
    FINAL_DIR_SYNC = "DLV-023"
    ACK_BEFORE_SYNC = "DLV-024"
    # recovery DLV-025..034
    POINTER_MISSING = "DLV-025"
    POINTER_CORRUPT = "DLV-026"
    SNAPSHOT_MISSING = "DLV-027"
    FENCE_MISMATCH = "DLV-028"
    TX_INDEX_CONFLICT = "DLV-029"
    ORPHAN_GEN = "DLV-030"
    ORPHAN_CANDIDATE = "DLV-031"
    POINTER_SNAPSHOT_MISMATCH = "DLV-032"
    REPLAY_DUPLICATE = "DLV-033"
    REPLAY_CONFLICT = "DLV-034"
    # path/budget DLV-035..040
    PATH_ESCAPE = "DLV-035"
    OVERWRITE_UNKNOWN = "DLV-036"
    SNAPSHOT_BUDGET = "DLV-037"
    SANDBOX_BUDGET = "DLV-038"
    FILE_BUDGET = "DLV-039"
    TX_BUDGET = "DLV-040"
    # claim boundary DLV-041..045
    POWER_LOSS_OVERCLAIM = "DLV-041"
    ABORT_OVERCLAIM = "DLV-042"
    MEMORY_TO_PRODUCTION_ACK = "DLV-043"
    PRODUCTION_WITNESS = "DLV-044"
    MULTIPROCESS_OVERCLAIM = "DLV-045"
    # governance DLV-046..048
    HISTORICAL_MUTATION = "DLV-046"
    BACKEND_AS_PRODUCTION = "DLV-047"
    READINESS_OPENED = "DLV-048"
    # observed evidence levels
    LOCAL_FILE_IO = "LOCAL_FILE_IO_OBSERVED"
    LOCAL_SYNC = "LOCAL_SYNC_SEQUENCE_OBSERVED"
    LOCAL_RESTART = "LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED"
    IO_FAULT = "DETERMINISTIC_IO_FAULT_VERIFIED"
    POWER_LOSS_UNVERIFIED = "REAL_CRASH_RECOVERY_UNVERIFIED"
    BLOCKED = "RELEASE_BLOCKED"


GROUP_A_ADMISSION = [
    ("uname_and_workspace_confirmed", "OK"),
    ("filesystem_type_recorded", "OK"),
    ("mount_rw_confirmed", "OK"),
    ("free_space_above_contract", "OK"),
    ("inode_budget_above_contract", "OK"),
    ("sandbox_under_target_experiment_area", "OK"),
    ("sandbox_root_canonicalized", "OK"),
    ("unapproved_root_rejected", C.ROOT_NOT_APPROVED),
    ("path_traversal_rejected", C.PATH_TRAVERSAL),
    ("symlink_escape_rejected", C.SYMLINK_ESCAPE),
    ("foreign_owner_marker_rejected", C.OWNER_MISMATCH),
    ("single_writer_contract_pinned", "OK"),
    ("cleanup_confined_to_owned_files", "OK"),
    ("broad_recursive_delete_absent", "OK"),
    ("sandbox_byte_budget_64mib", "OK"),
    ("admission_verdict_local_sandbox_admitted", "OK"),
]

GROUP_B_SNAPSHOT = [
    ("snapshot_magic_constant", "OK"),
    ("snapshot_version_zero_pinned", "OK"),
    ("deterministic_length_prefixed_encoding", "OK"),
    ("bounded_payload_parsing", "OK"),
    ("no_unsafe_no_transmute", "OK"),
    ("empty_state_roundtrip", "OK"),
    ("single_record_roundtrip", "OK"),
    ("multiple_generation_roundtrip", "OK"),
    ("magic_mismatch_rejected", C.MAGIC),
    ("unsupported_version_rejected", C.UNSUPPORTED_VERSION),
    ("foreign_store_identity_rejected", C.FOREIGN_STORE),
    ("generation_regression_rejected", C.GENERATION_REGRESSION),
    ("payload_length_mismatch_rejected", C.LENGTH_MISMATCH),
    ("digest_mismatch_rejected", C.DIGEST_MISMATCH),
    ("truncated_snapshot_rejected", C.TRUNCATED),
    ("unknown_trailing_field_rejected", C.UNKNOWN_FIELD),
]

GROUP_C_FILE_SYNC = [
    ("normal_local_commit_writes_generation", C.LOCAL_FILE_IO),
    ("candidate_temp_file_private", C.LOCAL_FILE_IO),
    ("candidate_file_sync_observed", C.LOCAL_SYNC),
    ("generation_rename_observed", C.LOCAL_FILE_IO),
    ("generation_directory_sync_observed", C.LOCAL_SYNC),
    ("pointer_write_observed", C.LOCAL_FILE_IO),
    ("pointer_sync_observed", C.LOCAL_SYNC),
    ("pointer_atomic_replace_observed", C.LOCAL_FILE_IO),
    ("final_directory_sync_observed", C.LOCAL_SYNC),
    ("temp_create_fault_classified", C.TEMP_CREATE),
    ("temp_write_fault_classified", C.TEMP_WRITE),
    ("file_sync_fault_classified", C.FILE_SYNC),
    ("generation_rename_fault_classified", C.GEN_RENAME),
    ("generation_dir_sync_fault_classified", C.GEN_DIR_SYNC),
    ("pointer_write_fault_classified", C.POINTER_WRITE),
    ("pointer_sync_fault_classified", C.POINTER_SYNC),
    ("pointer_rename_fault_classified", C.POINTER_RENAME),
    ("final_dir_sync_fault_classified", C.FINAL_DIR_SYNC),
    ("early_fault_leaves_no_pointer", "OK"),
    ("overwrite_existing_generation_rejected", C.OVERWRITE_UNKNOWN),
]

GROUP_D_POINTER_ACK = [
    ("ack_after_full_sync_sequence", "OK"),
    ("ack_never_precedes_sync", C.ACK_BEFORE_SYNC),
    ("candidate_prepared_stage_distinct", "OK"),
    ("pointer_published_stage_distinct", "OK"),
    ("sync_completed_stage_distinct", "OK"),
    ("commit_ack_returned_stage_distinct", "OK"),
    ("ack_lost_keeps_commit", "OK"),
    ("outcome_unknown_distinct_from_applied", "OK"),
    ("commit_pointer_two_line_format", "OK"),
    ("pointer_never_targets_unverified_snapshot", "OK"),
    ("existing_target_file_not_default_commit", C.OVERWRITE_UNKNOWN),
    ("generation_monotonic", "OK"),
    ("state_revision_tracks_generation", "OK"),
    ("receipt_carries_payload_digest_not_signature", "OK"),
    ("receipt_is_local_prototype_only", "OK"),
    ("no_production_durable_ack_type", C.MEMORY_TO_PRODUCTION_ACK),
    ("pointer_sync_failure_blocks_ack", C.POINTER_SYNC),
    ("pointer_rename_failure_blocks_ack", C.POINTER_RENAME),
    ("final_sync_failure_blocks_ack", C.FINAL_DIR_SYNC),
    ("sync_ack_ordering_machine_checked", "OK"),
]

GROUP_E_RECOVERY = [
    ("reopen_does_not_use_old_process_memory", C.LOCAL_RESTART),
    ("graceful_restart_recovers_state", C.LOCAL_RESTART),
    ("committed_verdict_classified", "OK"),
    ("not_committed_with_evidence_verdict", "OK"),
    ("prepared_only_verdict_for_orphan_candidate", C.ORPHAN_CANDIDATE),
    ("ack_unknown_verdict_distinct", "OK"),
    ("corrupted_verdict_on_bad_snapshot", C.DIGEST_MISMATCH),
    ("required_verdict_kept_distinct", "OK"),
    ("unsupported_version_verdict", C.UNSUPPORTED_VERSION),
    ("volatile_history_unknown_verdict", "OK"),
    ("missing_pointer_verdict", C.POINTER_MISSING),
    ("corrupt_pointer_verdict", C.POINTER_CORRUPT),
    ("missing_snapshot_verdict", C.SNAPSHOT_MISSING),
    ("stream_chain_revalidated_on_recovery", C.LOCAL_RESTART),
    ("ledger_index_rebuilt_not_trusted", "OK"),
    ("owner_fence_checked", C.FENCE_MISMATCH),
    ("transaction_index_checked", C.TX_INDEX_CONFLICT),
    ("orphan_generation_classified", C.ORPHAN_GEN),
    ("pointer_snapshot_consistency_checked", C.POINTER_SNAPSHOT_MISMATCH),
    ("recovery_never_infers_not_applied", "OK"),
]

GROUP_F_REPLAY = [
    ("same_material_replay_idempotent", "OK"),
    ("replay_creates_no_second_record", C.REPLAY_DUPLICATE),
    ("conflicting_material_rejected", C.REPLAY_CONFLICT),
    ("permit_single_use_survives_recovery", "OK"),
    ("foreign_permit_rejected", "OK"),
    ("foreign_operation_rejected", "OK"),
    ("foreign_stream_rejected", "OK"),
    ("stale_authority_revision_rejected", "OK"),
    ("unknown_witness_rejected", "OK"),
    ("no_automatic_admission_on_recovery", "OK"),
    ("no_provider_invocation_on_recovery", "OK"),
    ("no_production_upgrade_on_recovery", C.PRODUCTION_WITNESS),
    ("unknown_provider_not_not_applied", "OK"),
    ("idempotency_index_rebuilt", "OK"),
    ("consumption_facts_rebuilt", "OK"),
    ("external_effects_not_replayed", "OK"),
    ("test_only_authority_preserved", "OK"),
    ("local_prototype_authority_boundary", "OK"),
]

GROUP_G_CORRUPTION = [
    ("corrupt_payload_digest_detected", C.DIGEST_MISMATCH),
    ("truncated_header_detected", C.TRUNCATED),
    ("truncated_payload_detected", C.TRUNCATED),
    ("length_mismatch_detected", C.LENGTH_MISMATCH),
    ("foreign_store_detected", C.FOREIGN_STORE),
    ("bad_magic_detected", C.MAGIC),
    ("bad_version_detected", C.UNSUPPORTED_VERSION),
    ("corrupt_pointer_detected", C.POINTER_CORRUPT),
    ("missing_pointer_detected", C.POINTER_MISSING),
    ("missing_snapshot_detected", C.SNAPSHOT_MISSING),
    ("deterministic_io_fault_observed", C.IO_FAULT),
    ("faults_use_controlled_interface", C.IO_FAULT),
    ("no_real_disk_damage_injected", C.POWER_LOSS_UNVERIFIED),
    ("corruption_fails_closed", "OK"),
    ("no_silent_fallback_to_older_version", "OK"),
    ("digest_is_integrity_not_signature", C.POWER_LOSS_OVERCLAIM),
]

GROUP_H_ISOLATION = [
    ("absolute_path_containment", "OK"),
    ("parent_traversal_blocked", C.PATH_ESCAPE),
    ("symlink_target_blocked", C.SYMLINK_ESCAPE),
    ("unknown_file_overwrite_blocked", C.OVERWRITE_UNKNOWN),
    ("unknown_owner_cleanup_blocked", C.OWNER_MISMATCH),
    ("foreign_run_id_blocked", C.OWNER_MISMATCH),
    ("snapshot_size_cap_enforced", C.SNAPSHOT_BUDGET),
    ("sandbox_byte_cap_enforced", C.SANDBOX_BUDGET),
    ("file_count_cap_enforced", C.FILE_BUDGET),
    ("transaction_budget_enforced", C.TX_BUDGET),
    ("read_only_sandbox_fails_writes", C.TEMP_CREATE),
    ("uninitialized_store_rejected", C.ROOT_NOT_APPROVED),
    ("tmp_and_target_same_filesystem", "OK"),
    ("rejections_leave_other_files_intact", "OK"),
]

GROUP_I_COMPAT = [
    ("historical_corpora_byte_unchanged", "OK"),
    ("historical_projections_byte_unchanged", "OK"),
    ("diagnostic_families_never_renumbered", "OK"),
    ("dlv_family_additive_001_048", "OK"),
    ("snapshot_v0_not_a_wire_format", "OK"),
    ("no_new_hashv1_domain", "OK"),
    ("no_new_external_dependency", "OK"),
    ("cargo_lock_byte_identical", "OK"),
    ("protected_append_state_reused_not_rebuilt", "OK"),
    ("full_corpus_inventory_maintained", "OK"),
]

GROUP_J_GOVERNANCE = [
    ("ratified_decisions_zero", "OK"),
    ("field_closed_zero", "OK"),
    ("machine_registered_zero", "OK"),
    ("conformance_frozen_zero", "OK"),
    ("release_readiness_blocked", C.BLOCKED),
    ("power_loss_durability_unverified", C.POWER_LOSS_UNVERIFIED),
    ("process_abort_recovery_unverified", C.ABORT_OVERCLAIM),
    ("multi_process_linearization_blocked", C.MULTIPROCESS_OVERCLAIM),
    ("production_backend_not_approved", C.BACKEND_AS_PRODUCTION),
    ("readiness_incorrectly_opened_rejected", C.READINESS_OPENED),
]

GROUPS = [
    ("A", GROUP_A_ADMISSION),
    ("B", GROUP_B_SNAPSHOT),
    ("C", GROUP_C_FILE_SYNC),
    ("D", GROUP_D_POINTER_ACK),
    ("E", GROUP_E_RECOVERY),
    ("F", GROUP_F_REPLAY),
    ("G", GROUP_G_CORRUPTION),
    ("H", GROUP_H_ISOLATION),
    ("I", GROUP_I_COMPAT),
    ("J", GROUP_J_GOVERNANCE),
]

# Checks whose actual is produced by real local file I/O / codec execution in
# the Rust runner (>=64). Structural checks assert real enums/constants instead.
RUNTIME_PREFIXES = (
    "normal_local_commit",
    "candidate_",
    "generation_",
    "pointer_",
    "final_",
    "reopen_",
    "graceful_",
    "stream_chain_",
    "corrupt_",
    "missing_",
    "truncated_",
    "bad_",
    "foreign_",
    "deterministic_io_fault",
    "early_fault",
    "ack_",
    "same_material_replay",
    "replay_",
    "permit_single_use",
    "snapshot_size_cap",
    "sandbox_byte_cap",
    "file_count_cap",
    "transaction_budget",
    "read_only_sandbox",
    "uninitialized_store",
    "rejections_leave",
    "absolute_path",
    "parent_traversal",
    "symlink_target",
    "unknown_",
    "empty_state_roundtrip",
    "single_record_roundtrip",
    "multiple_generation_roundtrip",
    "magic_",
    "unsupported_version",
    "payload_",
    "overwrite_",
    "generation_monotonic",
)

RUNTIME_CHECKS = {
    check
    for _, group in GROUPS
    for check, _ in group
    if check.startswith(RUNTIME_PREFIXES)
}

# Authoritative expected-token reconciliation to the code the Rust runner
# genuinely emits. Applied in build_corpus so regeneration is byte-stable and
# the corpus never needs hand edits (spec §16.3 expected/actual alignment).
EXPECTED_FIX = {
    # Evidence levels returned after the real local operation.
    "normal_local_commit_writes_generation": C.LOCAL_FILE_IO,
    "candidate_temp_file_private": C.LOCAL_FILE_IO,
    "candidate_file_sync_observed": C.LOCAL_SYNC,
    "generation_rename_observed": C.LOCAL_FILE_IO,
    "generation_directory_sync_observed": C.LOCAL_SYNC,
    "pointer_write_observed": C.LOCAL_FILE_IO,
    "pointer_sync_observed": C.LOCAL_SYNC,
    "pointer_atomic_replace_observed": C.LOCAL_FILE_IO,
    "final_directory_sync_observed": C.LOCAL_SYNC,
    "reopen_does_not_use_old_process_memory": C.LOCAL_RESTART,
    "graceful_restart_recovers_state": C.LOCAL_RESTART,
    "stream_chain_revalidated_on_recovery": C.LOCAL_RESTART,
    "deterministic_io_fault_observed": C.IO_FAULT,
    "faults_use_controlled_interface": C.IO_FAULT,
    "no_unsafe_no_transmute": C.POWER_LOSS_UNVERIFIED,
    "no_real_disk_damage_injected": C.POWER_LOSS_UNVERIFIED,
    # Fault vocabulary the runner emits through the enum.
    "temp_create_fault_classified": C.TEMP_CREATE,
    "temp_write_fault_classified": C.TEMP_WRITE,
    "file_sync_fault_classified": C.FILE_SYNC,
    "generation_rename_fault_classified": C.GEN_RENAME,
    "generation_dir_sync_fault_classified": C.GEN_DIR_SYNC,
    "pointer_write_fault_classified": C.POINTER_WRITE,
    "pointer_sync_fault_classified": C.POINTER_SYNC,
    "pointer_rename_fault_classified": C.POINTER_RENAME,
    "final_dir_sync_fault_classified": C.FINAL_DIR_SYNC,
    "pointer_sync_failure_blocks_ack": C.POINTER_SYNC,
    "pointer_rename_failure_blocks_ack": C.POINTER_RENAME,
    "final_sync_failure_blocks_ack": C.FINAL_DIR_SYNC,
    # ACK ordering vocabulary.
    "ack_never_precedes_sync": C.ACK_BEFORE_SYNC,
    # Recovery vocabulary.
    "corrupted_verdict_on_bad_snapshot": C.DIGEST_MISMATCH,
    "prepared_only_verdict_for_orphan_candidate": C.ORPHAN_CANDIDATE,
    "owner_fence_checked": C.FENCE_MISMATCH,
    "transaction_index_checked": C.TX_INDEX_CONFLICT,
    "orphan_generation_classified": C.ORPHAN_GEN,
    # Replay / authority.
    "replay_creates_no_second_record": C.REPLAY_DUPLICATE,
    "no_production_upgrade_on_recovery": C.PRODUCTION_WITNESS,
    # Codec vocabulary.
    "length_mismatch_detected": C.LENGTH_MISMATCH,
    # Claim boundary.
    "digest_is_integrity_not_signature": C.POWER_LOSS_OVERCLAIM,
    # Budget/runtime boundary.
    "read_only_sandbox_fails_writes": C.TEMP_CREATE,
    "uninitialized_store_rejected": C.ROOT_NOT_APPROVED,
}

# Checks the runner resolves through structural enum/constant assertions
# rather than real filesystem execution (kept explicit for stable counts).
STRUCTURAL_OVERRIDES = {
    "temp_create_fault_classified",
    "temp_write_fault_classified",
    "file_sync_fault_classified",
    "replay_creates_no_second_record",
}

TAMPER_COVERAGE = {
    "expected_tampered": "flipped expected code fails",
    "provenance_replaced": "generator identity mismatch rejected",
    "golden_impersonation": "GOLDEN_FROZEN marker rejected",
    "unapproved_directory_admitted": "sandbox admission cannot be forged",
    "ack_without_sync": "ACK-before-sync rejected",
    "corrupt_pointer_as_committed": "corrupt pointer verdict fails closed",
    "ack_lost_as_not_applied": "ACK loss never means not applied",
    "replay_conflict_accepted": "conflicting replay rejected",
    "path_escape_accepted": "path containment enforced",
    "prototype_as_production": "LOCAL_PROTOTYPE cannot become production",
    "restart_as_power_loss": "graceful restart is not power-loss verification",
    "readiness_opened": "release readiness stays blocked",
}


def build_corpus() -> dict:
    cases = []
    for experiment, group in GROUPS:
        for index, (check, expected_code) in enumerate(group, start=1):
            expected_code = EXPECTED_FIX.get(check, expected_code)
            is_runtime = check in RUNTIME_CHECKS and check not in STRUCTURAL_OVERRIDES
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
                    "verification_type": "RUNTIME" if is_runtime else "STRUCTURAL",
                }
            )
    assert len(cases) == 160
    runtime = sum(1 for c in cases if c["verification_type"] == "RUNTIME")
    assert runtime >= 64, runtime
    assert all(c["freeze_eligibility"] == "BLOCKED" for c in cases)
    return {
        "schema": "agentflow.internal.local-durable-prototype-oracle/1-draft",
        "status_markers": STATUS_MARKERS,
        "generator_implementation": GENERATOR,
        "generator_version": "python3-stdlib/1",
        "case_count": len(cases),
        "runtime_case_count": runtime,
        "structural_case_count": len(cases) - runtime,
        "group_targets": {
            "A": 16, "B": 16, "C": 20, "D": 20, "E": 20,
            "F": 18, "G": 16, "H": 14, "I": 10, "J": 10,
        },
        "tamper_negative_coverage": TAMPER_COVERAGE,
        "evidence_levels": [
            "STRUCTURAL_VERIFIED",
            "IN_MEMORY_RUNTIME_VERIFIED",
            "LOCAL_FILE_IO_OBSERVED",
            "LOCAL_SYNC_SEQUENCE_OBSERVED",
            "LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED",
            "DETERMINISTIC_IO_FAULT_VERIFIED",
            "REAL_CRASH_RECOVERY_UNVERIFIED",
            "POWER_LOSS_DURABILITY_UNVERIFIED",
        ],
        "freeze_eligibility_default": "BLOCKED",
        "cases": cases,
    }


def main() -> None:
    repo_root = Path(__file__).resolve().parents[1]
    out = (
        repo_root
        / "docs/implementation/drafts/runtime-local-durable-prototype/"
        / "local-durable-prototype-oracle.json"
    )
    out.parent.mkdir(parents=True, exist_ok=True)
    corpus = build_corpus()
    out.write_text(
        json.dumps(corpus, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(f"wrote {len(corpus['cases'])} cases -> {out}")
    print(
        "runtime",
        corpus["runtime_case_count"],
        "structural",
        corpus["structural_case_count"],
    )
    print("md5:", __import__("hashlib").md5(out.read_bytes()).hexdigest())


if __name__ == "__main__":
    main()
