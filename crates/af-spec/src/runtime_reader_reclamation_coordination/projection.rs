//! P38 draft projection producers (gate phase 3).
//!
//! Each projection is deterministic JSON with the same seven required keys
//! (`previous_draft`, `source_rule`, `actual_test`, `evidence_type`,
//! `evidence_level`, `residual_blocker`, `approval_status`) and the internal
//! draft markers. They are byte-compared against the files under
//! `docs/implementation/drafts/runtime-reader-reclamation-coordination/`,
//! which are generated exclusively through `spec-check ... export`. Nothing
//! here is wire-compatible, golden-frozen or ratified.

use af_audit_runtime::rrv::ReaderReclamationViolation as RQV;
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

/// 1. The audited Release-reachable reader entry surfaces.
#[must_use]
pub fn reader_entry_surfaces_json() -> String {
    envelope(
        "reader-entry-surfaces",
        "INV-P38-01 every Release-reachable protected read has a verified lifetime",
        "RD-01..RD-18, gate Q-01/Q-19/Q-20",
        "reader_surface_audit",
        "STRUCTURAL_VERIFIED",
        "legacy recovery open reaches current-head bootstrap only",
        &json!({
            "protected_historical_read_entry": "VerifiedLocalReadSession",
            "guardless_rejection": RQV::ProtectedReadWithoutGuardRejected.code(),
            "unprotected_success_entries": 0,
            "current_head_recovery_entries": [
                "LocalDurableTransactionStore::open",
                "LocalFileTransactionStorePrototype::open"
            ],
            "no_raw_descriptor_escape": "VerifiedGenerationHandle owns decoded bytes only",
        }),
    )
}

/// 2. The unified reader/writer lock identity.
#[must_use]
pub fn reader_lock_identity_json() -> String {
    envelope(
        "reader-lock-identity",
        "INV-P38-02 reader and writer share one stable lock object",
        "RD-09/RD-16, RQ-05, gate Q-03/Q-04/Q-05",
        "shared_exclusive_flock_observation",
        "LOCAL_READER_WRITER_EXCLUSION_VERIFIED",
        "advisory flock coordinates protocol followers only",
        &json!({
            "shared_lock": "try_lock_shared on writer.lock",
            "exclusive_lock": "try_lock on writer.lock",
            "identity": "held-descriptor (dev,inode) vs path stat",
            "device_mismatch": RQV::ReaderLockIdentityDeviceMismatch.code(),
            "inode_mismatch": RQV::ReaderLockIdentityInodeMismatch.code(),
            "lock_replaced": RQV::ReaderLockFileReplaced.code(),
            "domain_split": RQV::ReaderWriterLockIdentitySplit.code(),
        }),
    )
}

/// 3. Protected read session lifetime and phase ordering.
#[must_use]
pub fn read_session_lifetime_json() -> String {
    envelope(
        "read-session-lifetime",
        "INV-P38-03 the pointer is resolved only inside the held lock",
        "RD-02/RD-08/RD-11/RD-12/RD-15, RL-01/RL-02",
        "protected_read_execution",
        "LOCAL_READER_WRITER_EXCLUSION_VERIFIED",
        "a cooperating writer cannot move the pointer while the shared lock is held",
        &json!({
            "phases": [
                "BEFORE_SHARED_LOCK",
                "AFTER_SHARED_LOCK",
                "BEFORE_POINTER_READ",
                "AFTER_POINTER_READ",
                "AFTER_SNAPSHOT_OPEN",
                "BEFORE_READ_COMPLETE",
                "AFTER_READ_COMPLETE",
                "BEFORE_READER_RELEASE",
                "AFTER_READER_RELEASE"
            ],
            "released_guard_read": RQV::ReaderGuardAlreadyReleased.code(),
            "pointer_changed_under_lock": RQV::ReadSessionPointerChangedUnderLock.code(),
            "immutable_view_after_release": "owned decoded ReaderSnapshotView",
        }),
    )
}

/// 4. Maintenance quiescence and the six predicates.
#[must_use]
pub fn maintenance_quiescence_json() -> String {
    envelope(
        "maintenance-quiescence",
        "INV-P38-04 maintenance requires proven reader quiescence",
        "RQ-01..RQ-07, gate Q-08/Q-09/Q-10/Q-11",
        "quiescence_evidence",
        "LOCAL_READER_GC_QUIESCENCE_VERIFIED",
        "an empty pin set never proves quiescence by itself",
        &json!({
            "predicates": [
                "reader_quiescence",
                "shared_lock_conflict_absent",
                "lock_object_identity_stable",
                "no_unprotected_release_readers",
                "generation_handle_lifetime_safe",
                "reclamation_plan_current"
            ],
            "reader_active": RQV::MaintenanceDeferredReaderActive.code(),
            "writer_active": RQV::MaintenanceDeferredWriterActive.code(),
            "lock_identity_invalid": RQV::MaintenanceDeferredLockIdentityInvalid.code(),
            "empty_pins_with_lock": RQV::EmptyPinSetButSharedLockHeld.code(),
            "wait_policy": "non-blocking probes only, no unbounded wait",
        }),
    )
}

/// 5. Reader/writer exclusion and the cross-process contract.
#[must_use]
pub fn reader_writer_exclusion_json() -> String {
    envelope(
        "reader-writer-exclusion",
        "shared readers coexist; exclusive writer/maintenance is refused while any reader is held",
        "XP-01..XP-16, RD-03/RD-04/RD-05, gate Q-17",
        "cross_process_flock_observation",
        "LOCAL_CROSS_PROCESS_READER_OBSERVED",
        "hostile same-UID code that ignores the protocol is not contained",
        &json!({
            "process_child": "p38-reader-child",
            "shared_shared_coexist": true,
            "exclusive_refused_under_shared": true,
            "sigkill_releases_lock": "CONTROLLED_READER_TERMINATION_OBSERVED under AF_P34_ENABLE_CRASH_EXPERIMENT",
            "duplicated_descriptor": RQV::InheritedDescriptorRetainsSharedLock.code(),
            "hostile_isolation_overclaim": RQV::HostileReaderIsolationOverclaim.code(),
        }),
    )
}

/// 6. Capacity pressure and recovery/replay preservation.
#[must_use]
pub fn capacity_and_recovery_json() -> String {
    let faults = af_audit_runtime::p38_matrix::p38_fault_matrix();
    envelope(
        "capacity-and-recovery",
        "reader pressure never deletes protected history; replay semantics survive GC",
        "RC-01..RC-12, RR-01..RR-09, FU-01..FU-08, gate Q-12/Q-13/Q-14/Q-15",
        "capacity_and_replay_observation",
        "LOCAL_CAPACITY_FAILURE_VERIFIED",
        "the 1 MiB index sub-limit and 4 MiB snapshot cap are independent of lock state",
        &json!({
            "snapshot_budget_bytes": super::MAX_SNAPSHOT_PAYLOAD,
            "sandbox_budget_bytes": super::MAX_SANDBOX_BYTES,
            "file_budget": super::MAX_FILES_PER_RUN,
            "transaction_budget": super::MAX_WRITE_TRANSACTIONS,
            "pressure_forbidden_path": RQV::UnsafeReclamationUnderReaderPressureRejected.code(),
            "capacity_with_reader": RQV::CapacityExhaustedWithActiveReader.code(),
            "unavailable_generation": RQV::HistoricalGenerationUnavailable.code(),
            "reopen_after_unlink": RQV::ReopenByPathAfterUnlinkRejected.code(),
            "ack_unknown": RQV::ReaderAckUnknownInferredNotApplied.code(),
            "matrix_fault_rows": faults.len(),
        }),
    )
}

/// 7. Fault and threat matrix evidence.
#[must_use]
pub fn fault_and_threat_evidence_json() -> String {
    let threats = af_audit_runtime::p38_matrix::p38_threat_matrix();
    envelope(
        "fault-and-threat-evidence",
        "F56 rows map 1:1 to RQV codes; T32 rows cover every spec §13.2 threat",
        "p38_matrix unit tests, gate Q-21/Q-22/Q-23",
        "matrix_registry_check",
        "STRUCTURAL_VERIFIED",
        "unreachable hostile/production conditions stay named with explicit blockers",
        &json!({
            "fault_rows": 56,
            "threat_rows": threats.len(),
            "diagnostic_prefix": super::DIAGNOSTIC_PREFIX,
            "prefix_substitution": RQV::substituted_prefix_note(),
            "termination_evidence_level": "CONTROLLED_READER_TERMINATION_OBSERVED",
            "unlink_evidence_level": "LOCAL_FILE_UNLINK_RACE_VERIFIED",
        }),
    )
}

/// 8. Approval readiness and governance non-claims.
#[must_use]
pub fn approval_readiness_json() -> String {
    envelope(
        "approval-readiness",
        "release stays blocked while reader coordination blockers remain",
        "gate 30 decisive fields, governance pins RQV-053..056",
        "governance_non_claim",
        "STRUCTURAL_VERIFIED",
        "hostile isolation, production linearization, distributed leases and power loss remain blocked",
        &json!({
            "release_readiness": "RELEASE_BLOCKED",
            "hostile_reader_isolation_verified": false,
            "power_loss_durability_verified": false,
            "production_authority_linearization_verified": false,
            "overclaim_codes": ["RQV-053", "RQV-054", "RQV-055", "RQV-056"],
            "forbidden_claim_tokens": [
                "HOSTILE_LOCAL_READER_ISOLATION_VERIFIED",
                "PRODUCTION_READ_LINEARIZABILITY_VERIFIED",
                "DISTRIBUTED_READER_LEASE_VERIFIED"
            ],
        }),
    )
}
