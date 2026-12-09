//! P36 draft projection producers (gate phase 3).
//!
//! Each projection is deterministic JSON with the same seven required keys
//! (`previous_draft`, `source_rule`, `actual_test`, `evidence_type`,
//! `evidence_level`, `residual_blocker`, `approval_status`) and the internal
//! draft markers. They are byte-compared against the files under
//! `docs/implementation/drafts/runtime-durable-transaction-identity/`, which
//! are generated exclusively through `spec-check ... export`. Nothing here
//! is wire-compatible, golden-frozen or ratified.

use af_audit_runtime::dti::DurableTransactionIntegrityViolation as DTI;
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

/// 1. Transaction identity and the physical/logical distinction.
#[must_use]
pub fn transaction_identity_json() -> String {
    envelope(
        "transaction-identity",
        "INV-P36-01 physical generation is not logical transaction identity",
        "TI-01/TI-09/TI-10, gate R-01/R-07/R-16",
        "durable_index_observation",
        "LOCAL_FILE_IO_OBSERVED",
        "local prototype only; no production durable backend",
        &json!({
            "dti_family_size": DTI::ALL.len(),
            "identity_layers": [
                "physical_snapshot_generation",
                "logical_transaction_identity",
                "protected_fact_identity",
                "commit_receipt_identity"
            ],
            "index_disposition": "COMMITTED entries only; replay returns existing",
        }),
    )
}

/// 2. Replay classification (absent / idempotent replay / conflict).
#[must_use]
pub fn replay_classification_json() -> String {
    envelope(
        "replay-classification",
        "INV-P36-02/03 same-id same-material returns existing; different material conflicts",
        "TI-02/TI-03/TI-05/TI-06/TI-07, gate R-02/R-03/R-15",
        "runtime_replay_decision",
        "LOCAL_TRANSACTION_REPLAY_VERIFIED",
        "local scope only; external exactly-once stays UNVERIFIED",
        &json!({
            "decisions": ["Absent", "Replay", "Conflict"],
            "same_tx_same_material_duplicate_facts": 0,
            "same_tx_different_material_successes": 0,
            "conflict_diagnostic": DTI::SameTransactionDifferentMaterialConflict.code(),
        }),
    )
}

/// 3. Disk-head compare-and-swap under the kernel lock.
#[must_use]
pub fn disk_head_cas_json() -> String {
    envelope(
        "disk-head-cas",
        "INV-P36-04 commit uses current disk pointer, not cached memory revision",
        "DH-01..DH-08, PX-04/PX-05, gate R-04/R-05/R-06/R-14/R-17",
        "runtime_disk_head_revalidation",
        "LOCAL_DISK_HEAD_CAS_VERIFIED",
        "advisory flock; hostile same-UID uncontained",
        &json!({
            "stale_memory_handle_successes": 0,
            "under_lock_reads": ["entry disk pointer", "pre-publish disk pointer"],
            "stale_generation": DTI::StaleMemoryGeneration.code(),
            "stale_revision": DTI::StaleMemoryRevision.code(),
            "missing_head": DTI::DiskPointerSnapshotMissing.code(),
        }),
    )
}

/// 4. Writer takeover and generation monotonicity.
#[must_use]
pub fn writer_takeover_json() -> String {
    envelope(
        "writer-takeover",
        "takeover never resets generation, epoch or durable history",
        "DH-09/DH-10/DH-16, PX-07, gate R-12/R-17",
        "cross_process_recovery_observation",
        "LOCAL_CROSS_PROCESS_REVALIDATION_VERIFIED",
        "controlled SIGKILL is process lifecycle, not power loss",
        &json!({
            "epoch_regression": "rejected by KLV-017",
            "foreign_store": "rejected by KLV-018",
            "history_after_sigkill": "cumulative index recovered",
            "power_loss_claim": "absent",
        }),
    )
}

/// 5. ACK-unknown recovery through durable evidence.
#[must_use]
pub fn ack_unknown_recovery_json() -> String {
    envelope(
        "ack-unknown-recovery",
        "INV-P36-05 ACK unknown resolves through durable facts, never NOT_APPLIED",
        "AR-01..AR-12, TI-08, gate R-10/R-11",
        "runtime_recovery_classification",
        "LOCAL_TRANSACTION_REPLAY_VERIFIED",
        "provider/network ACK outcomes remain external",
        &json!({
            "forbidden_inferences": [
                "ACK_MISSING => NOT_APPLIED",
                "POINTER_EXISTS => VALID_TRANSACTION",
                "LOCK_RELEASED => SAFE_TO_RETRY"
            ],
            "unknown_query": "HISTORY_UNKNOWN",
            "ack_lost_stage": "ACK_LOST_AFTER_LOCAL_COMMIT",
        }),
    )
}

/// 6. Protected fact consistency between index and payload.
#[must_use]
pub fn protected_fact_consistency_json() -> String {
    envelope(
        "protected-fact-consistency",
        "index records, permits and operations cross-validate against the snapshot",
        "tx_index unit DTI-013/014/038, TI-12/TI-13, gate R-08",
        "index_payload_cross_validation",
        "STRUCTURAL_VERIFIED",
        "SHA-256 gives content integrity, not source authentication",
        &json!({
            "dangling_record": DTI::IndexRecordReferenceDangling.code(),
            "dangling_permit": DTI::IndexPermitReferenceDangling.code(),
            "index_digest_failure": DTI::TransactionIndexDigestMismatch.code(),
            "permit_cross_transaction": DTI::PermitReuseAcrossTransaction.code(),
        }),
    )
}

/// 7. Fault and corruption matrix.
#[must_use]
pub fn fault_and_corruption_json() -> String {
    let faults = af_audit_runtime::p36_matrix::p36_fault_matrix();
    let threats = af_audit_runtime::p36_matrix::p36_threat_matrix();
    envelope(
        "fault-and-corruption",
        "F52/T30 matrix with explicit evidence levels and residual blockers",
        "p36_matrix unit dimensions, TI-12..TI-14, AR-08/AR-09",
        "deterministic_fault_classification",
        "DETERMINISTIC_FAULT_VERIFIED",
        "real power-loss and host crash stay UNVERIFIED",
        &json!({
            "fault_rows": faults.len(),
            "threat_rows": threats.len(),
            "structural_rows": faults
                .iter()
                .filter(|row| row.evidence_level == "STRUCTURAL_VERIFIED")
                .count(),
            "power_loss_durability": "UNVERIFIED",
        }),
    )
}

/// 8. Approval readiness and governance non-claims.
#[must_use]
pub fn approval_readiness_json() -> String {
    envelope(
        "approval-readiness",
        "release stays blocked while durable-transaction blockers remain",
        "gate 28 decisive fields, AR-11, governance pins DTI-044..048",
        "governance_non_claim",
        "STRUCTURAL_VERIFIED",
        "production backend, authority and external EOS all blocked",
        &json!({
            "release_readiness": "RELEASE_BLOCKED",
            "external_exactly_once_verified": false,
            "power_loss_durability_verified": false,
            "hostile_same_uid_protection": "UNVERIFIED",
            "overclaim_codes": ["DTI-044", "DTI-045", "DTI-046", "DTI-047", "DTI-048"],
        }),
    )
}
