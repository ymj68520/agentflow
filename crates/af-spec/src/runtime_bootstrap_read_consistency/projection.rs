//! P39 draft projection producers (gate phase 3).
//!
//! Each projection is deterministic JSON with the same seven required keys
//! (`previous_draft`, `source_rule`, `actual_test`, `evidence_type`,
//! `evidence_level`, `residual_blocker`, `approval_status`) and the internal
//! draft markers. They are byte-compared against the files under
//! `docs/implementation/drafts/runtime-bootstrap-read-consistency/`,
//! which are generated exclusively through `spec-check ... export`. Nothing
//! here is wire-compatible, golden-frozen or ratified.

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;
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

/// 1. The audited Release-reachable bootstrap entry surfaces.
#[must_use]
pub fn bootstrap_entry_surfaces_json() -> String {
    envelope(
        "bootstrap-entry-surfaces",
        "INV-P39-01 every protected bootstrap declares an explicit consistency boundary",
        "BO-01..BO-16, GAP-P39-01..07, gate Q-01/Q-10",
        "bootstrap_surface_audit",
        "STRUCTURAL_VERIFIED",
        "legacy lock-free open stays BOOTSTRAP_ONLY with historical byte behavior",
        &json!({
            "protected_bootstrap_entry": "VerifiedLocalBootstrapSession",
            "guardless_rejection": BOV::BootstrapWithoutGuardRejected.code(),
            "unprotected_mutable_bootstrap_success_entries": 0,
            "pointer_read_before_guard_successes": 0,
            "legacy_current_head_entries": [
                "LocalDurableTransactionStore::open",
                "LocalFileTransactionStorePrototype::open"
            ],
            "admission_classification": [
                "BOOTSTRAP_EMPTY_NO_POINTER",
                "BOOTSTRAP_PREPARED_ONLY",
                "BOOTSTRAP_READY",
                "BOOTSTRAP_LOCK_OBJECT_MISSING"
            ],
        }),
    )
}

/// 2. The lock-before-pointer current-head observation.
#[must_use]
pub fn current_head_observation_json() -> String {
    envelope(
        "current-head-observation",
        "INV-P39-02 pointer read, generation open and decode share one lock",
        "BO-02/BO-15, BR-05, gate Q-02/Q-03",
        "pointer_snapshot_observation",
        "LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED",
        "advisory flock coordinates protocol followers only",
        &json!({
            "phase_order": [
                "AFTER_BOOTSTRAP_LOCK",
                "BEFORE_POINTER_READ",
                "AFTER_POINTER_READ",
                "BEFORE_GENERATION_OPEN",
                "AFTER_GENERATION_OPEN",
                "BEFORE_SNAPSHOT_DECODE",
                "AFTER_SNAPSHOT_DECODE",
                "BEFORE_GUARD_RELEASE"
            ],
            "pointer_regression_code": BOV::BootstrapPointerChangedUnderLock.code(),
            "foreign_pointer_code": BOV::BootstrapPointerForeignStore.code(),
            "corrupt_pointer_code": BOV::BootstrapPointerCorrupt.code(),
            "head_missing_code": BOV::BootstrapHeadSnapshotMissing.code(),
        }),
    )
}

/// 3. The unified bootstrap/writer lock identity.
#[must_use]
pub fn bootstrap_lock_identity_json() -> String {
    envelope(
        "bootstrap-lock-identity",
        "INV-P39-04 reader-created lock identity is forbidden",
        "RO-04/RO-11, BR-14, gate Q-04/Q-05/Q-06/Q-07",
        "shared_exclusive_flock_observation",
        "LOCAL_BOOTSTRAP_WRITER_EXCLUSION_VERIFIED",
        "replaced lock path needs a fresh guarded admission",
        &json!({
            "shared_lock": "try_lock_shared on existing writer.lock",
            "readonly_open": "O_RDONLY without O_CREAT",
            "identity": "held-descriptor (dev,inode) vs path stat",
            "missing_object_code": BOV::BootstrapLockObjectMissing.code(),
            "reader_created_forbidden_code": BOV::BootstrapReaderCreatedLockForbidden.code(),
            "domain_split_code": BOV::BootstrapWriterLockDomainSplit.code(),
            "same_object_as_writer": true,
        }),
    )
}

/// 4. The snapshot read lifetime and self-contained result.
#[must_use]
pub fn snapshot_read_lifetime_json() -> String {
    envelope(
        "snapshot-read-lifetime",
        "INV-P39-06 only owned decoded values leave the protected boundary",
        "BO-01/BO-14, RG-04/RG-11, gate Q-03/Q-16",
        "raii_guard_lifetime",
        "LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED",
        "the observation is not a future-current-head guarantee (BOV-042)",
        &json!({
            "raw_file_escape": false,
            "released_session_code": BOV::BootstrapSessionReleased.code(),
            "decode_after_unlock_code": BOV::BootstrapDecodeAfterUnlockRejected.code(),
            "self_contained_observation": true,
            "v1_handle_authority": "commit still requires a kernel writer guard and disk-head CAS",
        }),
    )
}

/// 5. Read-only lock admission and permission separation.
#[must_use]
pub fn readonly_admission_json() -> String {
    envelope(
        "readonly-admission",
        "INV-P39-05 least-privilege read-only lock admission",
        "RO-01..RO-12, gate Q-08/Q-09",
        "permission_matrix",
        "LOCAL_READONLY_LOCK_ADMISSION_VERIFIED",
        "hostile same-UID writers remain outside the advisory contract",
        &json!({
            "readonly_mode": "BOOTSTRAP_LOCK_READONLY_EXISTING",
            "permission_denied_code": BOV::ReadOnlyLockPermissionDenied.code(),
            "store_access_denied_code": BOV::ReadOnlyStoreAccessPermissionDenied.code(),
            "unlocked_fallback_code": BOV::ReadOnlyUnlockedFallbackForbidden.code(),
            "commit_capability_code": BOV::ReadOnlyHandleCommitRejected.code(),
            "maintenance_capability_code": BOV::ReadOnlyHandleMaintenanceRejected.code(),
            "no_lock_creation": true,
        }),
    )
}

/// 6. Bootstrap/writer/GC race containment.
#[must_use]
pub fn bootstrap_writer_gc_races_json() -> String {
    envelope(
        "bootstrap-writer-gc-races",
        "INV-P39-07 contention is bounded and never degrades to unlocked reads",
        "BR-01..BR-16, LV-01..LV-08, gate Q-17/Q-18/Q-19/Q-20",
        "cross_process_race_observation",
        "LOCAL_BOOTSTRAP_GC_EXCLUSION_VERIFIED",
        "hostile protocol bypass needs OS mandatory access control",
        &json!({
            "writer_contention_code": BOV::BootstrapBlockedByActiveWriter.code(),
            "maintenance_contention_code": BOV::BootstrapBlockedByActiveMaintenance.code(),
            "gc_window_code": BOV::BootstrapGcWindowRejected.code(),
            "stale_handle_cas_class": BOV::StaleBootstrapHandleCommitRejected.code(),
            "upgrade_deadlock_code": BOV::BootstrapLockUpgradeDeadlockRejected.code(),
            "process_barrier": "stdin/stdout line protocol, no sleeps",
            "unsafe_race_successes": 0,
        }),
    )
}

/// 7. Recovery, replay, ACK and liveness semantics.
#[must_use]
pub fn recovery_and_liveness_json() -> String {
    envelope(
        "recovery-and-liveness",
        "INV-P39-03 bootstrap confers no write authority and no inference",
        "RG-01..RG-12, LV-06/LV-08, gate Q-15/Q-21/Q-22",
        "recovery_replay_liveness",
        "BOUNDED_NONBLOCKING_ADMISSION_VERIFIED",
        "indefinite reader pressure is an accepted local liveness limit",
        &json!({
            "replay_outcome": "IDEMPOTENT_REPLAY_EXISTING_COMMIT",
            "duplicate_facts": 0,
            "ack_unknown": "HistoryUnknown retained, NOT_APPLIED never inferred",
            "ack_inference_code": BOV::BootstrapAckUnknownInferenceRejected.code(),
            "empty_store_fallback_code": BOV::BootstrapFailureNotEmptyStoreFallback.code(),
            "retry_code": BOV::BootstrapRetryRequired.code(),
            "infinite_retry_code": BOV::BootstrapInfiniteRetryRejected.code(),
            "liveness_limit_code": BOV::BootstrapWriterProgressLivenessLimited.code(),
        }),
    )
}

/// 8. Approval readiness and governance non-claims.
#[must_use]
pub fn approval_readiness_json() -> String {
    envelope(
        "approval-readiness",
        "INV-P39 governance cap: local observations are not hostile/production/power claims",
        "F56/T32 matrix, gate Q-23..Q-26, 192 release probes",
        "governance_non_claim",
        "STRUCTURAL_VERIFIED",
        "release stays blocked pending production authority and OS MAC evidence",
        &json!({
            "hostile_same_uid_protection_verified": false,
            "production_read_linearization_verified": false,
            "power_loss_durability_verified": false,
            "forbidden_claims": [
                "HOSTILE_SAME_UID_PROTECTION_VERIFIED",
                "PRODUCTION_READ_LINEARIZABILITY_VERIFIED",
                "POWER_LOSS_DURABILITY_VERIFIED"
            ],
            "hostile_overclaim_code": BOV::HostileSameUidProtectionOverclaim.code(),
            "linearization_overclaim_code": BOV::ProductionReadLinearizationOverclaim.code(),
            "power_overclaim_code": BOV::PowerLossDurabilityOverclaim.code(),
            "release_opened_code": BOV::BootstrapReleaseReadinessOpened.code(),
            "release_readiness": "RELEASE_BLOCKED",
            "probe_total": 192,
            "oracle_cases": 208,
        }),
    )
}
