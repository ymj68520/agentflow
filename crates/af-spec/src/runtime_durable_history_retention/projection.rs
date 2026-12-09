//! P37 draft projection producers (gate phase 3).
//!
//! Each projection is deterministic JSON with the same seven required keys
//! (`previous_draft`, `source_rule`, `actual_test`, `evidence_type`,
//! `evidence_level`, `residual_blocker`, `approval_status`) and the internal
//! draft markers. They are byte-compared against the files under
//! `docs/implementation/drafts/runtime-durable-history-retention/`, which are
//! generated exclusively through `spec-check ... export`. Nothing here is
//! wire-compatible, golden-frozen or ratified.

use af_audit_runtime::hrv::HistoryRetentionViolation as HRV;
use serde_json::json;

fn envelope(
    name: &str,
    source_rule: &str,
    actual_test: &str,
    evidence_type: &str,
    evidence_level: &str,
    residual_blocker: &str,
    extra: &serde_json::Value,
) -> String {
    let doc = json!({
        "projection": name,
        "status_markers": {
            "classification": "INTERNAL_DRAFT",
            "wire_compatibility": "NOT_WIRE_COMPATIBLE",
            "golden_frozen": "NOT_GOLDEN_FROZEN",
            "freeze_eligibility": "BLOCKED",
            "ratified": false,
        },
        "previous_draft": null,
        "source_rule": source_rule,
        "actual_test": actual_test,
        "evidence_type": evidence_type,
        "evidence_level": evidence_level,
        "residual_blocker": residual_blocker,
        "approval_status": "RELEASE_BLOCKED",
        "detail": extra,
    });
    serde_json::to_string_pretty(&doc).expect("valid json")
}

/// 1. File reference inventory and the retention root set.
#[must_use]
pub fn file_reference_roots_json() -> String {
    envelope(
        "file-reference-roots",
        "INV-P37-03 every reclamation needs a proven retention root set",
        "RT-01..RT-08, gate R-01/R-02/R-03",
        "sandbox_inventory_observation",
        "LOCAL_FILE_RECLAMATION_OBSERVED",
        "unknown-owner and unclassified files are always preserved",
        &json!({
            "file_classes": [
                "CURRENT_POINTER",
                "CURRENT_GENERATION",
                "PREVIOUS_GENERATION",
                "HISTORICAL_GENERATION",
                "PENDING_TEMP_SNAPSHOT",
                "POINTER_CANDIDATE",
                "ORPHAN_GENERATION",
                "LOCK_OBJECT",
                "WRITER_METADATA",
                "TEST_OWNER_MARKER",
                "CRASH_EXPERIMENT_EVIDENCE",
                "LEGACY_V0_GENERATION",
                "UNKNOWN_ENTRY"
            ],
            "root_set_always_retains": [
                "commit.pointer",
                "current generation",
                "writer.lock",
                "owner marker",
                "reader-pinned generations",
                "pending temp candidates",
                "unknown entries",
                "legacy V0 generations"
            ],
            "unknown_file_code": HRV::ReclamationUnknownFileEncountered.code(),
        }),
    )
}

/// 2. Safe generation reclamation under the kernel guard.
#[must_use]
pub fn generation_reclamation_json() -> String {
    envelope(
        "generation-reclamation",
        "INV-P37-04 maintenance obeys the same kernel boundary as commits",
        "GC-01..GC-08, UGC-01..UGC-04, gate R-04/R-11/R-13",
        "guarded_reclamation_execution",
        "LOCAL_FILE_RECLAMATION_OBSERVED",
        "advisory flock coordinates cooperators only",
        &json!({
            "guardless_rejection": HRV::ReclamationWithoutKernelGuardRejected.code(),
            "stale_plan": HRV::StaleReclamationPlanRejected.code(),
            "current_generation": HRV::CurrentGenerationReclamationRejected.code(),
            "disk_head_confirmations": ["plan formation", "before any removal"],
            "idempotent_rerun": "absent paths are skipped, not errors",
        }),
    )
}

/// 3. Transaction history preservation across physical GC.
#[must_use]
pub fn history_preservation_json() -> String {
    envelope(
        "history-preservation",
        "INV-P37-01/02 physical reclamation never forgets a logical transaction",
        "RP-01..RP-08, gate R-05/R-06/R-07/R-08/R-20",
        "replay_after_gc_observation",
        "LOCAL_REPLAY_AFTER_GC_VERIFIED",
        "full cumulative index must fit the snapshot budget",
        &json!({
            "duplicate_facts_after_gc": 0,
            "conflict_successes_after_gc": 0,
            "tombstone_forgotten": HRV::TransactionTombstoneForgotten.code(),
            "index_pruning": HRV::TransactionIndexPruningRejected.code(),
            "ack_discipline": "HISTORY_UNKNOWN, never NOT_APPLIED",
        }),
    )
}

/// 4. Replay-preserving (lossless-only) logical compaction contract.
#[must_use]
pub fn compaction_contract_json() -> String {
    envelope(
        "compaction-contract",
        "INV-P37-07 logical compaction must preserve every protected fact",
        "p37_matrix F17..F24, gate S-02",
        "structural_compaction_contract",
        "STRUCTURAL_VERIFIED",
        "no probabilistic or counter-only identity authority is admitted",
        &json!({
            "physical_vs_logical": [
                "physical: remove proven historical generation files",
                "logical: only deterministic re-encoding of the full index"
            ],
            "probabilistic_dedup": HRV::ProbabilisticDedupRejected.code(),
            "counter_only_history": HRV::CounterOnlyHistoryRejected.code(),
            "lossy_compaction": HRV::LogicalHistoryCompactionLossy.code(),
        }),
    )
}

/// 5. Capacity budget and fail-closed quota enforcement.
#[must_use]
pub fn capacity_budget_json() -> String {
    let faults = af_audit_runtime::p37_matrix::p37_fault_matrix();
    envelope(
        "capacity-budget",
        "INV-P37 quota exhaustion never deletes protected history",
        "CP-01..CP-08, gate R-14/R-15",
        "capacity_precheck_observation",
        "LOCAL_CAPACITY_FAILURE_VERIFIED",
        "64 MiB and 1000-tx limits bind through the evaluator as the file budget binds first",
        &json!({
            "snapshot_budget_bytes": super::MAX_SNAPSHOT_PAYLOAD,
            "sandbox_budget_bytes": super::MAX_SANDBOX_BYTES,
            "file_budget": super::MAX_FILES_PER_RUN,
            "transaction_budget": super::MAX_WRITE_TRANSACTIONS,
            "snapshot_code": HRV::SnapshotByteBudgetExhausted.code(),
            "sandbox_code": HRV::SandboxByteBudgetExhausted.code(),
            "file_code": HRV::FileCountBudgetExhausted.code(),
            "transaction_code": HRV::TransactionCountBudgetExhausted.code(),
            "forbidden_history_deletion": HRV::CapacityExhaustedHistoryDeletionRejected.code(),
            "matrix_fault_rows": faults.len(),
        }),
    )
}

/// 6. Partial maintenance and controlled-termination recovery.
#[must_use]
pub fn maintenance_recovery_json() -> String {
    envelope(
        "maintenance-recovery",
        "INV-P37 partial maintenance is classified and converges on rerun",
        "GC-03..GC-07, MF-01..MF-20, gate R-12/R-21",
        "maintenance_fault_classification",
        "LOCAL_MAINTENANCE_RECOVERY_VERIFIED",
        "SIGKILL is process lifecycle, never power-loss evidence",
        &json!({
            "outcomes": [
                "MAINTENANCE_NOT_STARTED",
                "MAINTENANCE_PARTIAL",
                "MAINTENANCE_COMPLETED",
                "MAINTENANCE_OUTCOME_UNKNOWN"
            ],
            "fault_points": 20,
            "partial_code": HRV::MaintenancePartialRecoveryRequired.code(),
            "ack_lost": "MAINTENANCE_ACK_LOST with idempotent completed state",
            "cross_process": "child commit -> in-process GC -> child head V1",
        }),
    )
}

/// 7. Rollback evidence boundaries.
#[must_use]
pub fn rollback_evidence_json() -> String {
    envelope(
        "rollback-evidence",
        "valid bytes, valid history, authoritative head and detectability stay distinct",
        "RB-01..RB-12, gate R-16/R-17/R-18",
        "continuity_verdict_observation",
        "LOCAL_OBSERVED_HEAD_REGRESSION_DETECTED",
        "complete same-UID store replacement remains undetectable without an independent trust root",
        &json!({
            "verdicts": [
                "CORRUPTED_SNAPSHOT_REJECTED",
                "ROLLBACK_POINTER_SNAPSHOT_MISSING",
                "LOCAL_OBSERVED_HEAD_REGRESSION_DETECTED",
                "VALID_BYTES_BUT_HISTORY_INCOMPLETE",
                "COMPLETE_STORE_REPLACEMENT_UNDETECTABLE",
                "ROLLBACK_FOREIGN_STORE_IDENTITY",
                "ROLLBACK_EVIDENCE_INSUFFICIENT",
                "HISTORY_CONTINUOUS"
            ],
            "regression_code": HRV::ObservedHeadRegressionDetected.code(),
            "undetectable_code": HRV::CompleteStoreReplacementUndetectable.code(),
            "hash_overclaim": HRV::HashIntegrityClaimedAsAuthentication.code(),
            "forbidden_claims": af_audit_runtime::durable::FORBIDDEN_ROLLBACK_CLAIMS,
        }),
    )
}

/// 8. Approval readiness and governance non-claims.
#[must_use]
pub fn approval_readiness_json() -> String {
    envelope(
        "approval-readiness",
        "release stays blocked while retention blockers remain",
        "gate 29 decisive fields, governance pins HRV-054..056",
        "governance_non_claim",
        "STRUCTURAL_VERIFIED",
        "production durability, hostile rollback protection and power loss remain blocked",
        &json!({
            "release_readiness": "RELEASE_BLOCKED",
            "hostile_rollback_protection_verified": false,
            "power_loss_durability_verified": false,
            "valid_old_snapshot_authenticity_proven": false,
            "overclaim_codes": ["HRV-054", "HRV-055", "HRV-056"],
        }),
    )
}
