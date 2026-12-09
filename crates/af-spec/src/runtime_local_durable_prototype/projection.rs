//! Read-only draft projections for the P33 local durable prototype gate.
//! Production/power-loss claims stay explicitly blocked in every projection.

use af_audit_runtime::dlv::DurableLocalViolation as DLV;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.local-durable-prototype/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P32",
            "directory": "docs/implementation/drafts/runtime-legacy-state-ownership-closure",
            "draft_version": "P33 local durable prototype over P32 legacy state ownership",
            "semantic_difference": "adds the first sandbox-confined real file-I/O durable prototype with versioned snapshots, atomic commit pointers, deterministic I/O faults and explicit recovery verdicts",
            "security_rationale": "all writes confined to an admitted sandbox; ACK follows the full sync sequence; corruption fails closed; local observation is never power-loss or production durability",
            "compatibility_impact": "additive DLV-001..048; all earlier diagnostic families retained; no new external dependency and Cargo.lock byte-identical",
            "evidence_level": "LOCAL_FILE_IO_OBSERVED",
            "test_reference": "local_durable_prototype / p33_matrix / gate25",
            "approval_status": "INTERNAL_DRAFT"
        }
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

#[must_use]
pub fn machine_admission_json() -> String {
    let mut projection = base("Local durable machine admission");
    projection["local_sandbox_admitted"] = serde_json::json!(true);
    projection["admission_verdict"] = serde_json::json!("LOCAL_SANDBOX_ADMITTED");
    projection["sandbox_root"] =
        serde_json::json!("target/p33-local-durable/<run-id>/ (contained, owner-marked)");
    projection["single_writer_contract"] =
        serde_json::json!("one LocalFileTransactionStorePrototype per sandbox");
    projection["resource_limits"] = serde_json::json!({
        "sandbox_bytes": 67_108_864,
        "snapshot_bytes": 4_194_304,
        "files_per_run": 128,
        "write_transactions": 1000,
        "concurrent_writers": 1
    });
    projection["allowed_syscalls"] =
        serde_json::json!(["create", "write", "fsync", "rename", "read", "mkdir"]);
    projection["allowed_faults"] = serde_json::json!("deterministic LocalDurableFaultPoint only");
    projection["cleanup_policy"] =
        serde_json::json!("per-file ownership-verified removal, no broad recursive delete");
    render(&projection)
}

#[must_use]
pub fn sandbox_isolation_json() -> String {
    let mut projection = base("Sandbox isolation");
    projection["path_traversal_rejected"] = serde_json::json!(DLV::SandboxPathTraversal.code());
    projection["symlink_escape_rejected"] = serde_json::json!(DLV::SandboxSymlinkEscape.code());
    projection["foreign_owner_rejected"] = serde_json::json!(DLV::SandboxOwnerMismatch.code());
    projection["path_escape_rejected"] = serde_json::json!(DLV::PathEscapesSandbox.code());
    projection["unknown_file_overwrite_rejected"] =
        serde_json::json!(DLV::WouldOverwriteUnknownFile.code());
    projection["no_symlink_follow_for_unverified_paths"] = serde_json::json!(true);
    projection["source_and_evidence_dirs_untouched"] = serde_json::json!(true);
    render(&projection)
}

#[must_use]
pub fn snapshot_format_json() -> String {
    let mut projection = base("Versioned snapshot format V0");
    projection["magic"] = serde_json::json!("AFP33LS0");
    projection["format_version"] = serde_json::json!(0);
    projection["encoding"] = serde_json::json!(
        "deterministic u32-be length-prefixed, BTree-ordered maps, no unsafe, no transmute, no Debug output"
    );
    projection["integrity_digest"] =
        serde_json::json!("internal SHA-256 over the payload (non-HashV1, integrity only)");
    projection["digest_is_not_signature"] = serde_json::json!(true);
    projection["magic_mismatch"] = serde_json::json!(DLV::SnapshotMagicMismatch.code());
    projection["unsupported_version"] = serde_json::json!(DLV::SnapshotUnsupportedVersion.code());
    projection["digest_mismatch"] = serde_json::json!(DLV::SnapshotDigestMismatch.code());
    projection["truncated"] = serde_json::json!(DLV::SnapshotTruncated.code());
    projection["length_mismatch"] = serde_json::json!(DLV::SnapshotPayloadLengthMismatch.code());
    render(&projection)
}

#[must_use]
pub fn commit_protocol_json() -> String {
    let mut projection = base("Local commit pointer protocol");
    projection["commit_pointer_protocol"] = serde_json::json!([
        "build candidate",
        "encode snapshot",
        "write private temp",
        "sync temp file",
        "publish immutable generation",
        "sync generation dir",
        "write pointer candidate",
        "sync pointer",
        "atomic pointer replace",
        "sync root dir",
        "return receipt"
    ]);
    projection["ack_after_required_sync"] =
        serde_json::json!("LOCAL_SYNC_SEQUENCE_COMPLETED -> LOCAL_COMMIT_ACK_RETURNED");
    projection["ack_before_sync_rejected"] = serde_json::json!(DLV::CommitAckBeforeSync.code());
    projection["local_file_store_implemented"] = serde_json::json!(true);
    projection["single_writer_enforced"] = serde_json::json!(true);
    projection["pointer_never_targets_unverified_snapshot"] = serde_json::json!(true);
    render(&projection)
}

#[must_use]
pub fn recovery_evidence_json() -> String {
    let mut projection = base("Recovery evidence");
    projection["nine_recovery_verdicts"] = serde_json::json!([
        "LOCAL_RECOVERY_COMMITTED",
        "LOCAL_RECOVERY_NOT_COMMITTED_WITH_EVIDENCE",
        "LOCAL_RECOVERY_PREPARED_ONLY",
        "LOCAL_RECOVERY_ACK_UNKNOWN",
        "LOCAL_RECOVERY_CONFLICT",
        "LOCAL_RECOVERY_CORRUPTED",
        "LOCAL_RECOVERY_REQUIRED",
        "LOCAL_RECOVERY_UNSUPPORTED_VERSION",
        "LOCAL_RECOVERY_VOLATILE_HISTORY_UNKNOWN"
    ]);
    projection["recovery_validates_integrity"] = serde_json::json!(true);
    projection["corrupt_state_fails_closed"] = serde_json::json!("REJECT");
    projection["graceful_restart_observed"] =
        serde_json::json!("LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED");
    projection["stream_chain_revalidated_on_recovery"] = serde_json::json!(true);
    projection["ledger_index_rebuilt_not_trusted"] = serde_json::json!(true);
    render(&projection)
}

#[must_use]
pub fn fault_injection_json() -> String {
    let mut projection = base("Deterministic filesystem fault injection");
    projection["fault_point_count"] = serde_json::json!(22);
    projection["faults_are_controlled_enum_injection"] = serde_json::json!(true);
    projection["no_real_power_loss_or_kill"] = serde_json::json!(true);
    projection["deterministic_io_fault_evidence"] =
        serde_json::json!("DETERMINISTIC_IO_FAULT_VERIFIED");
    projection["early_fault_leaves_no_commit_pointer"] = serde_json::json!(true);
    projection["example_diagnostics"] = serde_json::json!({
        "temp_write": DLV::CommitTempWriteFailed.code(),
        "file_sync": DLV::CommitFileSyncFailed.code(),
        "pointer_rename": DLV::CommitPointerRenameFailed.code(),
        "final_dir_sync": DLV::CommitFinalDirSyncFailed.code(),
        "recovery_read": DLV::RecoveryPointerMissing.code()
    });
    render(&projection)
}

#[must_use]
pub fn durability_capabilities_json() -> String {
    let mut projection = base("Durable prototype capability matrix");
    projection["capabilities"] = serde_json::json!({
        "in_memory_transaction": "P32_MODEL_VERIFIED",
        "local_file_write_read": "LOCAL_FILE_IO_OBSERVED",
        "file_sync_sequence": "LOCAL_SYNC_SEQUENCE_OBSERVED",
        "atomic_pointer_replacement": "LOCAL_FILE_IO_OBSERVED",
        "normal_process_restart": "LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED",
        "deterministic_io_fault_injection": "DETERMINISTIC_IO_FAULT_VERIFIED",
        "corruption_detection": "LOCAL_FILE_IO_OBSERVED",
        "single_writer_local_contract": "LOCAL_FILE_IO_OBSERVED",
        "process_abort_recovery": "UNVERIFIED",
        "real_power_loss_recovery": "UNVERIFIED",
        "multi_process_authority_linearization": "BLOCKED",
        "distributed_exactly_once": "BLOCKED",
        "production_durable_ack": "BLOCKED",
        "production_authority_root": "BLOCKED"
    });
    projection["power_loss_durability_verified"] = serde_json::json!(false);
    projection["production_durable_backend_approved"] = serde_json::json!(false);
    projection["filesystem_api_is_not_end_to_end_durability"] = serde_json::json!(true);
    render(&projection)
}

#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("Approval readiness and governance");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    projection["vocabulary_range"] = serde_json::json!({
        "first": "DLV-001",
        "last": "DLV-048",
        "retained": "AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV/PCV/TIV/LIV/LSV/OCV"
    });
    projection["forbidden_production_claims"] = serde_json::json!([
        "POWER_LOSS_DURABILITY_VERIFIED",
        "REAL_CRASH_ATOMICITY_VERIFIED",
        "PRODUCTION_RECOVERY_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    projection["prototype_verdict"] =
        serde_json::json!("P33_RESTRICTED_LOCAL_PROTOTYPE_VERIFIED (model+local I/O scope)");
    render(&projection)
}
