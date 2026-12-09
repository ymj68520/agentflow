#!/usr/bin/env python3
"""Independent expected-verdict oracle for the P34 controlled process crash /
commit ACK recovery / single-writer fencing gate
(`local-crash-recovery-fencing`).

Expected codes derive from INV-P34-01..07, the deterministic phase barriers,
the frozen transaction contract and the limited local filesystem contract.
The generator never reads Rust output, uses only the standard library and is
reproducible under ``python3 -I``. A controlled child SIGKILL is never mapped
to power-loss, host-filesystem-crash or production durability.

Groups (168): A16 B16 C24 D20 E18 F18 G16 H16 I12 J12. Every case is freeze
ineligible; production durability and release stay blocked.
"""

import json
from pathlib import Path

STATUS_MARKERS = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
]
GENERATOR = "local-crash-recovery-oracle.py"

# Stable evidence-level and vocabulary tokens.
T_TERM = "CONTROLLED_CHILD_TERMINATION_OBSERVED"
T_RECOV = "CONTROLLED_CHILD_RECOVERY_OBSERVED"
T_WRITER = "LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED"
T_GRACE = "LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED"
T_FILE = "LOCAL_FILE_IO_OBSERVED"
T_POWER = "POWER_LOSS_DURABILITY_UNVERIFIED"
T_CRASH = "PRODUCTION_CRASH_CONSISTENCY_UNVERIFIED"
OK = "OK"

# Recovery verdict tokens emitted by the supervised recovery child.
V_COMMITTED = "LOCAL_RECOVERY_COMMITTED"
V_PREPARED = "LOCAL_RECOVERY_PREPARED_ONLY"
V_NOT_COMMITTED = "LOCAL_RECOVERY_NOT_COMMITTED_WITH_EVIDENCE"

# P34 classification tokens (spec §6.3).
K_HISTORY_UNKNOWN = "HISTORY_UNKNOWN"
K_PREPARED = "PREPARED_NOT_PUBLISHED"
K_SYNC_INCOMPLETE = "SYNC_SEQUENCE_INCOMPLETE"
K_ACK_UNKNOWN = "PUBLISHED_ACK_UNKNOWN"
K_RECOVERED = "RECOVERED_COMMITTED_LOCAL"
K_CONFLICT = "RECOVERY_CONFLICT"
K_VOLATILE = "VOLATILE_CLIENT_ACK_LOST"

ADMITTED = "CRASH_CHILD_SANDBOX_ADMITTED"
BLOCKED = "CRASH_CHILD_SANDBOX_BLOCKED"
PARTIAL = "CRASH_CHILD_SANDBOX_PARTIAL"

# (check, expected_code, verification_type, experiment_type)
GROUP_A = [
    ("admit_fresh_sandbox_admitted", ADMITTED, "RUNTIME", "admission"),
    ("admit_termination_allowed_flag", OK, "RUNTIME", "admission"),
    ("admit_rejects_unknown_executable", "LCR-003", "RUNTIME", "admission"),
    ("admit_rejects_run_reuse", "LCR-004", "RUNTIME", "admission"),
    ("admit_canonicalizes_root_under_target", OK, "RUNTIME", "admission"),
    ("admit_same_filesystem_observed", OK, "RUNTIME", "admission"),
    ("platform_linux_gate", OK, "STRUCTURAL", "admission"),
    ("budget_64mib_not_exceeded", OK, "STRUCTURAL", "admission"),
    ("budget_128_files_not_exceeded", OK, "STRUCTURAL", "admission"),
    ("budget_1000_tx_not_exceeded", OK, "STRUCTURAL", "admission"),
    ("round_limit_64", OK, "STRUCTURAL", "admission"),
    ("concurrent_termination_targets_one", OK, "STRUCTURAL", "admission"),
    ("blocked_verdict_token_pinned", BLOCKED, "STRUCTURAL", "admission"),
    ("partial_verdict_token_pinned", PARTIAL, "STRUCTURAL", "admission"),
    ("proc_liveness_cooperative_only", OK, "STRUCTURAL", "admission"),
    ("admission_record_checks_complete", OK, "STRUCTURAL", "admission"),
]

GROUP_B = [
    ("term_before_temp_write_no_commit", V_NOT_COMMITTED, "RUNTIME", "child_termination"),
    ("term_after_temp_write_prepared", V_PREPARED, "RUNTIME", "child_termination"),
    ("term_after_file_sync_prepared", V_PREPARED, "RUNTIME", "child_termination"),
    ("term_after_generation_rename_orphan", V_NOT_COMMITTED, "RUNTIME", "child_termination"),
    ("term_after_generation_dir_sync_orphan", V_NOT_COMMITTED, "RUNTIME", "child_termination"),
    ("term_after_pointer_write_prepared", V_PREPARED, "RUNTIME", "child_termination"),
    ("term_after_pointer_rename_committed", V_COMMITTED, "RUNTIME", "child_termination"),
    ("term_after_final_dir_sync_committed", V_COMMITTED, "RUNTIME", "child_termination"),
    ("barrier_all_fifteen_phases", OK, "STRUCTURAL", "phase_barrier"),
    ("barrier_placement_before_after_classes", OK, "STRUCTURAL", "phase_barrier"),
    ("barrier_unknown_token_rejected", "LCR-013", "STRUCTURAL", "phase_barrier"),
    ("child_role_unknown_rejected", "LCR-014", "STRUCTURAL", "phase_barrier"),
    ("phase_protocol_line_tokens", OK, "STRUCTURAL", "phase_barrier"),
    ("barriers_never_claim_power_loss", T_POWER, "STRUCTURAL", "phase_barrier"),
    ("barrier_order_matches_inventory", OK, "STRUCTURAL", "phase_barrier"),
    ("deterministic_no_sleep_design", OK, "STRUCTURAL", "phase_barrier"),
]

GROUP_C = [
    ("term_before_file_sync_prepared", V_PREPARED, "RUNTIME", "child_termination"),
    ("term_before_generation_rename_prepared", V_PREPARED, "RUNTIME", "child_termination"),
    ("term_after_pointer_file_sync_prepared", V_PREPARED, "RUNTIME", "child_termination"),
    ("term_before_pointer_rename_prepared", V_PREPARED, "RUNTIME", "child_termination"),
    ("term_before_final_dir_sync_committed", V_COMMITTED, "RUNTIME", "child_termination"),
    ("term_before_ack_committed", V_COMMITTED, "RUNTIME", "child_termination"),
    ("term_after_ack_committed", V_COMMITTED, "RUNTIME", "child_termination"),
    ("termination_signal_is_sigkill", T_TERM, "RUNTIME", "child_termination"),
    ("recovery_runs_in_fresh_process", T_RECOV, "RUNTIME", "child_recovery"),
    ("already_exited_child_not_signalled", "LCR-009", "RUNTIME", "child_termination"),
    ("foreign_supervisor_refuses_termination", "LCR-008", "RUNTIME", "child_termination"),
    ("start_token_mismatch_rejected", "LCR-008", "RUNTIME", "child_termination"),
    ("phase_mismatch_rejected", "LCR-011", "RUNTIME", "child_termination"),
    ("malformed_protocol_rejected", "LCR-012", "RUNTIME", "child_termination"),
    ("graceful_reopen_recovers_committed", T_GRACE, "RUNTIME", "graceful_restart"),
    ("writer_lock_remains_after_kill", T_WRITER, "RUNTIME", "single_writer"),
    ("stale_lock_classified", "LCR-032", "RUNTIME", "single_writer"),
    ("supervised_takeover_bumps_epoch", T_WRITER, "RUNTIME", "single_writer"),
    ("unauthorized_takeover_rejected", "LCR-037", "RUNTIME", "single_writer"),
    ("lifecycle_state_progression", OK, "RUNTIME", "supervision"),
    ("env_clear_no_credentials", OK, "RUNTIME", "supervision"),
    ("child_self_exe_verification", OK, "RUNTIME", "supervision"),
    ("evidence_signal_recorded", T_TERM, "RUNTIME", "child_termination"),
    ("no_writer_without_admission", OK, "RUNTIME", "admission"),
]

GROUP_D = [
    ("ca01_pre_commit_history_unknown", K_HISTORY_UNKNOWN, "RUNTIME", "child_termination"),
    ("ca02_orphan_generation_not_committed", "LCR-019", "RUNTIME", "child_termination"),
    ("ca03_sync_sequence_incomplete", K_SYNC_INCOMPLETE, "RUNTIME", "child_termination"),
    ("ca04_published_ack_unknown", K_ACK_UNKNOWN, "RUNTIME", "child_termination"),
    ("ca05_recovered_committed_local", K_RECOVERED, "RUNTIME", "child_termination"),
    ("ca06_same_material_replay", K_RECOVERED, "RUNTIME", "ack_boundary"),
    ("ca07_different_material_conflict", K_CONFLICT, "STRUCTURAL", "ack_boundary"),
    ("missing_ack_never_not_applied", "LCR-015", "STRUCTURAL", "ack_boundary"),
    ("pre_sync_durability_claim_rejected", "LCR-016", "STRUCTURAL", "ack_boundary"),
    ("ack_lost_query_required", "LCR-017", "STRUCTURAL", "ack_boundary"),
    ("pointer_missing_with_orphan_candidates", "LCR-018", "RUNTIME", "ack_boundary"),
    ("pointer_sync_incomplete_token", "LCR-020", "RUNTIME", "ack_boundary"),
    ("three_ack_facts_separated", OK, "RUNTIME", "ack_boundary"),
    ("volatile_ack_lost_token", K_VOLATILE, "STRUCTURAL", "ack_boundary"),
    ("ca_case_table_complete_ca01_ca08", OK, "STRUCTURAL", "ack_boundary"),
    ("pointer_published_fact_distinct", OK, "STRUCTURAL", "ack_boundary"),
    ("required_sync_fact_distinct", OK, "STRUCTURAL", "ack_boundary"),
    ("ack_observed_fact_distinct", OK, "STRUCTURAL", "ack_boundary"),
    ("sync_incomplete_never_durable", "LCR-016", "STRUCTURAL", "ack_boundary"),
    ("ack_unknown_never_auto_resubmit", OK, "STRUCTURAL", "ack_boundary"),
]

GROUP_E = [
    ("writer_a_acquires", "WRITER_ACQUIRED", "RUNTIME", "single_writer"),
    ("second_writer_rejected", "LCR-031", "RUNTIME", "single_writer"),
    ("foreign_store_writer_rejected", "LCR-034", "RUNTIME", "single_writer"),
    ("release_then_reacquire", OK, "RUNTIME", "single_writer"),
    ("stale_epoch_commit_rejected", "LCR-033", "RUNTIME", "single_writer"),
    ("revision_mismatch_rejected", "LCR-035", "RUNTIME", "single_writer"),
    ("lock_pointer_contradiction_rejected", "LCR-036", "RUNTIME", "single_writer"),
    ("competing_writers_max_one", OK, "RUNTIME", "single_writer"),
    ("lock_record_roundtrips", OK, "RUNTIME", "single_writer"),
    ("lock_file_o_excl_observed", T_WRITER, "RUNTIME", "single_writer"),
    ("guard_drop_releases_lock", OK, "RUNTIME", "single_writer"),
    ("takeover_requires_confirmed_exit", "LCR-037", "RUNTIME", "single_writer"),
    ("writer_epoch_monotonic", OK, "RUNTIME", "single_writer"),
    ("acquisition_verdict_vocabulary", OK, "STRUCTURAL", "single_writer"),
    ("cooperative_only_claim", "LCR-046", "STRUCTURAL", "governance"),
    ("pid_liveness_is_hint_only", OK, "STRUCTURAL", "single_writer"),
    ("hostile_same_uid_threat_stays_open", "LCR-046", "STRUCTURAL", "governance"),
    ("no_production_authority_in_lock", "LCR-045", "STRUCTURAL", "governance"),
]

GROUP_F = [
    ("recovery_store_identity_checked", OK, "RUNTIME", "recovery"),
    ("foreign_store_recovery_corrupted", "DLV-009", "RUNTIME", "recovery"),
    ("stream_chain_revalidated", OK, "RUNTIME", "recovery"),
    ("ledger_index_rebuilt", OK, "RUNTIME", "recovery"),
    ("permit_single_use_after_recovery", OK, "RUNTIME", "recovery"),
    ("idempotency_index_rebuilt", OK, "RUNTIME", "recovery"),
    ("recovery_never_uses_old_memory", T_RECOV, "RUNTIME", "child_recovery"),
    ("missing_pointer_generation", "LCR-022", "RUNTIME", "recovery"),
    ("pointer_corrupt_fails_closed", "DLV-026", "RUNTIME", "corruption"),
    ("digest_mismatch_fails_closed", "DLV-012", "RUNTIME", "corruption"),
    ("magic_mismatch_fails_closed", "DLV-007", "RUNTIME", "corruption"),
    ("unsupported_version_fails_closed", "DLV-008", "RUNTIME", "corruption"),
    ("nine_p33_verdicts_retained", OK, "STRUCTURAL", "recovery"),
    ("nine_p34_classifications_distinct", OK, "STRUCTURAL", "recovery"),
    ("no_empty_ledger_invention", "LCR-028", "STRUCTURAL", "recovery"),
    ("no_generation_reset_on_recovery", "LCR-021", "STRUCTURAL", "recovery"),
    ("no_witness_minted_on_recovery", "LCR-045", "STRUCTURAL", "governance"),
    ("lineage_fields_complete", OK, "STRUCTURAL", "recovery"),
]

GROUP_G = [
    ("dangling_pointer_to_missing_generation", "DLV-027", "RUNTIME", "corruption"),
    ("corrupt_pointer_text", "DLV-026", "RUNTIME", "corruption"),
    ("snapshot_digest_flip", "DLV-012", "RUNTIME", "corruption"),
    ("snapshot_magic_flip", "DLV-007", "RUNTIME", "corruption"),
    ("snapshot_version_flip", "DLV-008", "RUNTIME", "corruption"),
    ("snapshot_truncation", "DLV-013", "RUNTIME", "corruption"),
    ("orphan_temp_classified_first", "LCR-038", "RUNTIME", "orphan"),
    ("unknown_generation_preserved", OK, "RUNTIME", "orphan"),
    ("cleanup_unknown_owner_rejected", "LCR-039", "RUNTIME", "cleanup"),
    ("cleanup_active_writer_rejected", "LCR-040", "RUNTIME", "cleanup"),
    ("unknown_recovery_evidence_preserved", "LCR-042", "RUNTIME", "cleanup"),
    ("registered_orphan_removed", OK, "RUNTIME", "orphan"),
    ("orphan_generation_never_committed", "LCR-019", "RUNTIME", "orphan"),
    ("pointer_revision_regression_guard", "LCR-021", "STRUCTURAL", "corruption"),
    ("stream_chain_broken_guard", "LCR-027", "STRUCTURAL", "corruption"),
    ("idempotency_conflict_guard", "LCR-029", "STRUCTURAL", "corruption"),
]

GROUP_H = [
    ("sandbox_zero_leftover_after_round", OK, "RUNTIME", "sandbox"),
    ("artifact_report_fields_observed", OK, "RUNTIME", "sandbox"),
    ("run_owned_tmp_removed", OK, "RUNTIME", "cleanup"),
    ("foreign_generation_preserved_on_cleanup", OK, "RUNTIME", "cleanup"),
    ("owner_marker_required", "LCR-039", "RUNTIME", "cleanup"),
    ("path_escape_cleanup_rejected", "LCR-041", "RUNTIME", "cleanup"),
    ("p34_sandbox_under_target", OK, "RUNTIME", "sandbox"),
    ("budget_constants_bounded", OK, "RUNTIME", "sandbox"),
    ("marker_distinct_from_p33", OK, "RUNTIME", "sandbox"),
    ("fresh_run_never_reused", OK, "RUNTIME", "sandbox"),
    ("no_broad_recursive_delete", OK, "RUNTIME", "cleanup"),
    ("cleanup_protocol_ordered", OK, "STRUCTURAL", "cleanup"),
    ("unknown_evidence_never_deleted", "LCR-042", "STRUCTURAL", "cleanup"),
    ("sandbox_round_limit_enforced", "LCR-043", "STRUCTURAL", "sandbox"),
    ("containment_checks_retained", OK, "STRUCTURAL", "sandbox"),
    ("p33_sandboxes_untouched", OK, "STRUCTURAL", "sandbox"),
]

GROUP_I = [
    ("lcr_prefix_audit_unique", OK, "STRUCTURAL", "compatibility"),
    ("lcr_001_048_complete", OK, "STRUCTURAL", "compatibility"),
    ("dlv_family_retained", OK, "STRUCTURAL", "compatibility"),
    ("historical_diagnostics_no_renumber", OK, "STRUCTURAL", "compatibility"),
    ("p31_p33_corpora_byte_stable", OK, "STRUCTURAL", "compatibility"),
    ("snapshot_v0_format_unchanged", OK, "STRUCTURAL", "compatibility"),
    ("cargo_lock_md5_pinned", OK, "STRUCTURAL", "compatibility"),
    ("hashv1_domains_remain_fourteen", OK, "STRUCTURAL", "compatibility"),
    ("journal_and_opcodes_unchanged", OK, "STRUCTURAL", "compatibility"),
    ("no_new_external_dependency", OK, "STRUCTURAL", "compatibility"),
    ("p33_recovery_verdicts_nine", OK, "STRUCTURAL", "compatibility"),
    ("frozen_abi_unchanged", OK, "STRUCTURAL", "compatibility"),
]

GROUP_J = [
    ("kill_never_power_loss", "LCR-044", "STRUCTURAL", "governance"),
    ("test_only_never_promoted", "LCR-045", "STRUCTURAL", "governance"),
    ("cooperative_never_hostile_proof", "LCR-046", "STRUCTURAL", "governance"),
    ("release_stays_blocked", "LCR-048", "STRUCTURAL", "governance"),
    ("governance_counters_zero", OK, "STRUCTURAL", "governance"),
    ("ratified_decisions_zero", OK, "STRUCTURAL", "governance"),
    ("power_loss_unverified_pin", T_POWER, "STRUCTURAL", "governance"),
    ("production_crash_unverified_pin", T_CRASH, "STRUCTURAL", "governance"),
    ("no_durable_conformance_registered", OK, "STRUCTURAL", "governance"),
    ("no_provider_invoked_on_recovery", OK, "STRUCTURAL", "governance"),
    ("evidence_levels_strictly_separated", OK, "STRUCTURAL", "governance"),
    ("phase_verdict_honest", OK, "STRUCTURAL", "governance"),
]

GROUPS = [
    ("A", GROUP_A),
    ("B", GROUP_B),
    ("C", GROUP_C),
    ("D", GROUP_D),
    ("E", GROUP_E),
    ("F", GROUP_F),
    ("G", GROUP_G),
    ("H", GROUP_H),
    ("I", GROUP_I),
    ("J", GROUP_J),
]

# Checks whose expected token is baked here rather than re-derived, keeping
# regeneration byte-deterministic across independent machines.
EXPECTED_FIX: dict[str, str] = {}
# Structural checks that might otherwise look runtime-shaped stay structural.
STRUCTURAL_OVERRIDES: set[str] = set()


def build_corpus() -> dict:
    cases = []
    for group_name, group in GROUPS:
        for index, (check, expected_code, vtype, experiment) in enumerate(group, start=1):
            expected_code = EXPECTED_FIX.get(check, expected_code)
            is_runtime = vtype == "RUNTIME" and check not in STRUCTURAL_OVERRIDES
            cases.append(
                {
                    "case_id": f"{group_name}{index:02d}",
                    "status_markers": STATUS_MARKERS,
                    "generator_implementation": GENERATOR,
                    "input": {"check": check, "group": group_name},
                    "expected": {"expected_code": expected_code},
                    "experiment_type": experiment,
                    "freeze_eligibility": "BLOCKED",
                    "verification_type": "RUNTIME" if is_runtime else "STRUCTURAL",
                }
            )
    runtime = sum(1 for c in cases if c["verification_type"] == "RUNTIME")
    structural = len(cases) - runtime
    termination = sum(
        1 for c in cases if c["experiment_type"] == "child_termination"
    )
    assert len(cases) == 168, len(cases)
    assert runtime >= 96, runtime
    assert termination >= 24, termination
    assert all(c["freeze_eligibility"] == "BLOCKED" for c in cases)
    return {
        "gate": "local-crash-recovery-fencing",
        "generator_implementation": GENERATOR,
        "status_markers": STATUS_MARKERS,
        "total_cases": len(cases),
        "runtime_case_count": runtime,
        "structural_case_count": structural,
        "child_termination_case_count": termination,
        "minimum_runtime_cases": 96,
        "minimum_termination_cases": 24,
        "freeze_eligibility_default": "BLOCKED",
        "release_readiness": "RELEASE_BLOCKED",
        "power_loss_durability_verified": False,
        "production_crash_consistency_verified": False,
        "cases": cases,
    }


def main() -> None:
    corpus = build_corpus()
    out_dir = (
        Path(__file__).resolve().parents[1]
        / "docs/implementation/drafts/runtime-local-crash-recovery/"
    )
    out_dir.mkdir(parents=True, exist_ok=True)
    out = out_dir / "local-crash-recovery-oracle.json"
    out.write_text(
        json.dumps(corpus, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print("wrote", corpus["total_cases"], "cases ->", out)
    print(
        "runtime",
        corpus["runtime_case_count"],
        "structural",
        corpus["structural_case_count"],
        "termination",
        corpus["child_termination_case_count"],
    )
    import hashlib

    print("md5:", hashlib.md5(out.read_bytes()).hexdigest())


if __name__ == "__main__":
    main()
