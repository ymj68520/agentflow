//! Read-only draft projections for the P34 controlled crash recovery gate.
//! Every projection keeps power-loss, host-filesystem-crash and production
//! authority claims explicitly unsupported and INTERNAL_DRAFT approval.

use af_audit_runtime::lcr::LocalCrashRecoveryViolation as LCR;

const MARKERS: [&str; 4] = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
];

fn base(
    title: &str,
    source_rule: &str,
    actual_test: &str,
    experiment_type: &str,
) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.local-crash-recovery/1-draft",
        "status_markers": MARKERS,
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P33",
            "directory": "docs/implementation/drafts/runtime-local-durable-prototype",
            "draft_version": "P34 controlled crash recovery over P33 local durable prototype",
            "semantic_difference": "adds supervised child termination, deterministic phase barriers, commit/ACK uncertainty classification and cooperative single-writer epoch fencing",
            "security_rationale": "only owned supervised children are signalled; recovery never invents facts; same-UID hostile processes remain an open threat",
            "compatibility_impact": "additive LCR-001..048; DLV and all earlier families retained; no new external dependency and Cargo.lock byte-identical",
            "evidence_level": "CONTROLLED_CHILD_TERMINATION_OBSERVED",
            "test_reference": actual_test,
            "approval_status": "INTERNAL_DRAFT"
        },
        "source_rule": source_rule,
        "actual_test": actual_test,
        "experiment_type": experiment_type,
        "approval_status": "INTERNAL_DRAFT",
        "freeze_eligibility": "BLOCKED"
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

/// 1. crash-machine-admission.draft.json
#[must_use]
pub fn crash_machine_admission_json() -> String {
    let mut projection = base(
        "Controlled child crash machine admission",
        "P34 spec §3.1/§3.5",
        "cr01..cr03 / gate26 admission arms",
        "admission",
    );
    projection["admission_verdict"] = serde_json::json!("CRASH_CHILD_SANDBOX_ADMITTED");
    projection["crash_child_sandbox_admitted"] = serde_json::json!(true);
    projection["sandbox_root"] =
        serde_json::json!("target/p34-local-crash/<run-id>/ (contained, owner-marked)");
    projection["resource_limits"] = serde_json::json!({
        "sandbox_bytes": 67_108_864,
        "snapshot_bytes": 4_194_304,
        "files_per_run": 128,
        "write_transactions": 1000,
        "concurrent_writers": 1,
        "concurrent_termination_targets": 1,
        "termination_rounds": 64
    });
    projection["evidence_level"] = serde_json::json!("STRUCTURAL_VERIFIED");
    projection["unsupported_claims"] = serde_json::json!([
        "real power-loss behavior",
        "host filesystem journal recovery",
        "cross-host authority"
    ]);
    render(&projection)
}

/// 2. child-process-isolation.draft.json
#[must_use]
pub fn child_process_isolation_json() -> String {
    let mut projection = base(
        "Supervised child process isolation",
        "P34 spec §3.2/§3.3/§3.4, INV-P34-01",
        "cr04..cr06 / local_crash_recovery",
        "child_termination",
    );
    projection["owned_child_termination_observed"] = serde_json::json!(true);
    projection["supervision_primitives"] = serde_json::json!([
        "LocalCrashExperimentSupervisor",
        "LocalCrashChildHandle",
        "CrashExperimentRunIdentity",
        "CrashExperimentPhaseBarrier",
        "CrashExperimentEvidence"
    ]);
    projection["environment"] = serde_json::json!("Command::env_clear; no inherited credentials");
    projection["pid_reuse_control"] =
        serde_json::json!("immediate wait reaps zombie; PID not reusable before reap");
    projection["foreign_termination_rejected"] =
        serde_json::json!(LCR::ChildNotOwnedBySupervisor.code());
    projection["already_exited_not_signalled"] = serde_json::json!(LCR::ChildAlreadyExited.code());
    projection["evidence_level"] = serde_json::json!("CONTROLLED_CHILD_TERMINATION_OBSERVED");
    projection["unsupported_claims"] = serde_json::json!([
        "termination of arbitrary PIDs",
        "kernel-internal rename interruption",
        "device cache persistence"
    ]);
    render(&projection)
}

/// 3. commit-pointer-windows.draft.json
#[must_use]
pub fn commit_pointer_windows_json() -> String {
    let mut projection = base(
        "Commit pointer crash windows",
        "P34 spec §4, P34-COMMIT-POINTER-CRASH-WINDOW-INVENTORY",
        "cr07..cr11 / crash_window_inventory",
        "crash_window_audit",
    );
    projection["inventory_stages"] = serde_json::json!(10);
    projection["phase_barriers"] = serde_json::json!(15);
    projection["filesystem_contracts"] = serde_json::json!([
        "ATOMIC_NAMESPACE_REPLACEMENT",
        "FILE_DATA_SYNC_COMPLETED",
        "DIRECTORY_ENTRY_SYNC_COMPLETED",
        "APPLICATION_COMMIT_ACK_RETURNED",
        "POWER_LOSS_RECOVERY_VERIFIED"
    ]);
    projection["power_loss_recovery_verified"] = serde_json::json!(false);
    projection["evidence_level"] = serde_json::json!("CONTROLLED_CHILD_TERMINATION_OBSERVED");
    projection["unsupported_claims"] = serde_json::json!([
        "rename implies full durability",
        "pointer visibility implies completed directory sync"
    ]);
    render(&projection)
}

/// 4. ack-recovery.draft.json
#[must_use]
pub fn ack_recovery_json() -> String {
    let mut projection = base(
        "Commit ACK uncertainty and recovery",
        "P34 spec §6, INV-P34-02",
        "cr08..cr12 / classification",
        "ack_boundary",
    );
    projection["separate_facts"] = serde_json::json!([
        "POINTER_PUBLISHED",
        "REQUIRED_SYNC_COMPLETED",
        "ACK_OBSERVED_BY_CLIENT"
    ]);
    projection["classifications"] = serde_json::json!([
        "RECOVERED_COMMITTED_LOCAL",
        "PREPARED_NOT_PUBLISHED",
        "PUBLISHED_ACK_UNKNOWN",
        "SYNC_SEQUENCE_INCOMPLETE",
        "RECOVERY_CORRUPTED",
        "RECOVERY_CONFLICT",
        "RECOVERY_REQUIRED",
        "HISTORY_UNKNOWN",
        "VOLATILE_CLIENT_ACK_LOST"
    ]);
    projection["ack_unknown_fails_closed"] = serde_json::json!(true);
    projection["missing_ack_never_not_applied"] =
        serde_json::json!(LCR::MissingAckInferredNotApplied.code());
    projection["evidence_level"] = serde_json::json!("CONTROLLED_CHILD_RECOVERY_OBSERVED");
    projection["unsupported_claims"] =
        serde_json::json!(["blind resubmit after ACK loss", "auto-replay to providers"]);
    render(&projection)
}

/// 5. single-writer-fencing.draft.json
#[must_use]
pub fn single_writer_fencing_json() -> String {
    let mut projection = base(
        "Cooperative single writer and epoch fencing",
        "P34 spec §7",
        "sw01..sw10 / local_single_writer",
        "single_writer",
    );
    projection["single_writer_exclusivity_verified"] = serde_json::json!(true);
    projection["writer_epoch_fencing_verified"] = serde_json::json!(true);
    projection["mechanism"] = serde_json::json!([
        "O_CREAT|O_EXCL lock acquisition",
        "validated ownership record",
        "monotonic LocalWriterEpoch",
        "supervisor-confirmed stale takeover"
    ]);
    projection["claim_boundary"] = serde_json::json!("LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED");
    projection["stale_epoch_rejected"] = serde_json::json!(LCR::StaleWriterEpochRejected.code());
    projection["evidence_level"] = serde_json::json!("LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED");
    projection["unsupported_claims"] = serde_json::json!([
        "HOSTILE_LOCAL_PROCESS_TAMPERING_PREVENTED",
        "CROSS_PROCESS_PRODUCTION_AUTHORITY_VERIFIED"
    ]);
    render(&projection)
}

/// 6. recovery-lineage.draft.json
#[must_use]
pub fn recovery_lineage_json() -> String {
    let mut projection = base(
        "Crash recovery lineage",
        "P34 spec §8",
        "cr13..cr14 / local_crash_recovery",
        "child_recovery",
    );
    projection["recovery_identity_consistent"] = serde_json::json!(true);
    projection["lineage_fields"] = serde_json::json!([
        "store_identity",
        "run_identity",
        "generation",
        "owner_fence",
        "commit_pointer",
        "snapshot_digest",
        "transaction_identity",
        "record_identity",
        "permit_identity",
        "consumption_index",
        "append_idempotency_index",
        "stream_hash_chain",
        "authority_scope",
        "recovery_evidence_level"
    ]);
    projection["fresh_process_required"] = serde_json::json!(true);
    projection["forbidden_inferences"] = serde_json::json!([
        "MISSING_POINTER => EMPTY_VALID_STORE",
        "MISSING_ACK => NOT_APPLIED",
        "ORPHAN_GENERATION => COMMITTED",
        "RECOVERED_AUDIT => WITNESS_ISSUED",
        "RECOVERED_ADMISSION => PROVIDER_APPLIED"
    ]);
    projection["evidence_level"] = serde_json::json!("CONTROLLED_CHILD_RECOVERY_OBSERVED");
    projection["unsupported_claims"] =
        serde_json::json!(["production witness minting", "provider side effects"]);
    render(&projection)
}

/// 7. durability-evidence.draft.json
#[must_use]
pub fn durability_evidence_json() -> String {
    let mut projection = base(
        "Durability evidence separation",
        "P34 spec §19.4, INV-P34-06/07",
        "cr16..cr17 / p34_matrix",
        "evidence_governance",
    );
    projection["observed_levels"] = serde_json::json!([
        "STRUCTURAL_VERIFIED",
        "IN_MEMORY_RUNTIME_VERIFIED",
        "LOCAL_FILE_IO_OBSERVED",
        "LOCAL_SYNC_SEQUENCE_OBSERVED",
        "LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED",
        "CONTROLLED_CHILD_TERMINATION_OBSERVED",
        "CONTROLLED_CHILD_RECOVERY_OBSERVED",
        "LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED",
        "DETERMINISTIC_IO_FAULT_VERIFIED"
    ]);
    projection["unverified_levels"] = serde_json::json!([
        "POWER_LOSS_DURABILITY_UNVERIFIED",
        "PRODUCTION_CRASH_CONSISTENCY_UNVERIFIED"
    ]);
    projection["power_loss_durability_verified"] = serde_json::json!(false);
    projection["production_crash_consistency_verified"] = serde_json::json!(false);
    projection["overclaim_rejected"] = serde_json::json!(LCR::ChildKillClaimedAsPowerLoss.code());
    projection["evidence_level"] = serde_json::json!("STRUCTURAL_VERIFIED");
    projection["unsupported_claims"] = serde_json::json!([
        "single generic DURABLE VERIFIED token",
        "SIGKILL recovery as power-loss proof"
    ]);
    render(&projection)
}

/// 8. approval-readiness.draft.json
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base(
        "Approval and release readiness",
        "P34 spec §20/§21.3",
        "gate26 governance arms",
        "governance",
    );
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    projection["production_durable_backend_approved"] = serde_json::json!(false);
    projection["production_authority_linearization_verified"] = serde_json::json!(false);
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["release_gate_opened_early_rejected"] =
        serde_json::json!(LCR::ReleaseReadinessIncorrectlyOpened.code());
    projection["evidence_level"] = serde_json::json!("STRUCTURAL_VERIFIED");
    projection["unsupported_claims"] = serde_json::json!([
        "production durable backend",
        "production authority root",
        "distributed permit single-use",
        "external exactly-once"
    ]);
    render(&projection)
}
