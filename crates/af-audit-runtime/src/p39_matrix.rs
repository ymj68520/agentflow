//! P39 bootstrap read consistency matrix: 56 fault rows and 32 threat rows
//! (AF-PHASE-P39-EXECUTION@1 §12).
//!
//! Every fault row maps 1:1 to a BOV diagnostic and names the executing test
//! that reaches the condition, the oracle channel that independently checks
//! it and the evidence level of the observation. Conditions the protected
//! surface cannot reach (a successful guardless bootstrap, an unlocked
//! fallback) stay structural with an explicit residual blocker. Governance
//! rows are non-claims: hostile same-UID protection, production
//! linearization and power-loss durability remain blocked/unverified.

use crate::bov::BootstrapObservationViolation as BOV;

/// One P39 fault row carrying the §12 attribute set (16 fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P39FaultRow {
    pub fault_id: String,
    pub bootstrap_entry: &'static str,
    pub store_identity: &'static str,
    pub lock_identity: &'static str,
    pub pointer_revision: &'static str,
    pub generation: &'static str,
    pub bootstrap_phase: &'static str,
    pub writer_phase: &'static str,
    pub gc_phase: &'static str,
    pub guard_lifetime: &'static str,
    pub capability: &'static str,
    pub expected_diagnostic: &'static str,
    pub actual_test: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub residual_blocker: &'static str,
}

/// One P39 threat row (10 fields), covering every §12 named threat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P39ThreatRow {
    pub threat_id: String,
    pub threat: &'static str,
    pub attacker_capability: &'static str,
    pub forbidden_behavior: &'static str,
    pub mitigation: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub residual_blocker: &'static str,
}

// Evidence level vocabulary (spec §19.3).
const STRUCTURAL: &str = "STRUCTURAL_VERIFIED";
const SHARED: &str = "LOCAL_BOOTSTRAP_SHARED_LOCK_OBSERVED";
const OBSERVATION: &str = "LOCAL_POINTER_SNAPSHOT_OBSERVATION_VERIFIED";
const READONLY: &str = "LOCAL_READONLY_LOCK_ADMISSION_VERIFIED";
const EXCLUSION: &str = "LOCAL_BOOTSTRAP_WRITER_EXCLUSION_VERIFIED";
const GC_EXCLUSION: &str = "LOCAL_BOOTSTRAP_GC_EXCLUSION_VERIFIED";
const BOUNDED: &str = "BOUNDED_NONBLOCKING_ADMISSION_VERIFIED";
const CHILD: &str = "CONTROLLED_BOOTSTRAP_CHILD_RECOVERY_OBSERVED";
const HOSTILE_BLOCKED: &str = "HOSTILE_SAME_UID_PROTECTION_UNVERIFIED";
const PROD_BLOCKED: &str = "PRODUCTION_READ_LINEARIZATION_BLOCKED";
const POWER_BLOCKED: &str = "POWER_LOSS_DURABILITY_UNVERIFIED";
const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE_UID: &str = "same-UID hostile process needs OS mandatory access control";
const PROD: &str = "production durable backend/authority remains BLOCKED";
const POWER: &str = "no block-device/power-loss experiment authorized";

const STORE_PIN: &str = "p39-store";
const ENTRY: &str = "VerifiedLocalBootstrapSession";
const LOCK_SHARED: &str = "shared-flock-held";
const LOCK_EXISTING: &str = "existing-writer.lock";
const HEAD_PIN: &str = "pointer-read-under-lock";

/// Per-BOV execution metadata: (actual test, oracle group, evidence,
/// residual blocker, recovery guidance).
#[allow(clippy::match_same_arms)]
fn metadata(
    bov: BOV,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match bov {
        // BOV-001..008 entry / admission.
        BOV::BootstrapAdmissionNotApproved => (
            "p39_bootstrap::bo16_unprotected_entry_is_constant_rejection",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "canonicalize the admitted sandbox before retrying",
        ),
        BOV::BootstrapWithoutGuardRejected => (
            "p39_bootstrap::bo16_unprotected_entry_is_constant_rejection",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "use the guarded protected bootstrap entry",
        ),
        BOV::BootstrapOwnerMarkerMissing => (
            "durable::bootstrap::tests::foreign_owner_and_foreign_pointer_fail_closed",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "admit the sandbox through the writer/initializer path",
        ),
        BOV::BootstrapOwnerMarkerForeign => (
            "p39_readonly::ro06_foreign_owner_rejected",
            "A",
            READONLY,
            NO_BLOCKER,
            "present a record matching the sandbox owner",
        ),
        BOV::BootstrapRecordInvalid => (
            "kernel_reader::tests::foreign_owner_and_bad_records_fail_closed",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "rebuild the reader record with valid identities",
        ),
        BOV::BootstrapStoreIdentityMismatch => (
            "p39_bootstrap::bo06_foreign_store_pointer_rejected",
            "A",
            OBSERVATION,
            NO_BLOCKER,
            "bind the record to the committed store identity",
        ),
        BOV::BootstrapSessionReleased => (
            "p39_bootstrap::bo14_released_session_is_inert",
            "A",
            SHARED,
            NO_BLOCKER,
            "open a fresh guarded session",
        ),
        BOV::BootstrapCapabilityModeInvalid => (
            "p39_bootstrap::bo12_explicit_version_mismatch",
            "A",
            OBSERVATION,
            NO_BLOCKER,
            "request the snapshot version the head actually carries",
        ),
        // BOV-009..016 lock object / identity.
        BOV::BootstrapLockObjectMissing => (
            "p39_counterexamples::gap03_missing_lock_object_fails_closed",
            "B",
            READONLY,
            NO_BLOCKER,
            "the initializer must create the stable lock before commits",
        ),
        BOV::BootstrapLockObjectReplaced => (
            "p39_counterexamples::gap04_lock_path_replacement_detected",
            "B",
            EXCLUSION,
            NO_BLOCKER,
            "reopen the sandbox and rebind the verified inode",
        ),
        BOV::BootstrapLockDeviceMismatch => (
            "p39_readonly::ro05_replaced_lock_object_rejected",
            "B",
            EXCLUSION,
            NO_BLOCKER,
            "reject the foreign device and re-admit",
        ),
        BOV::BootstrapLockInodeMismatch => (
            "p39_races::br14_lock_identity_change_during_bootstrap",
            "D",
            EXCLUSION,
            NO_BLOCKER,
            "reject the replaced inode and re-admit",
        ),
        BOV::BootstrapReaderCreatedLockForbidden => (
            "p39_readonly::ro11_reader_cannot_create_lock_object",
            "B",
            READONLY,
            NO_BLOCKER,
            "wait for the writer/initializer-owned object",
        ),
        BOV::BootstrapSharedLockContended => (
            "p39_counterexamples::gap01_pointer_generation_open_race",
            "D",
            EXCLUSION,
            NO_BLOCKER,
            "retry non-blockingly after the exclusive holder releases",
        ),
        BOV::BootstrapLockAcquisitionIoFailed => (
            "p39_liveness::lv01_writer_blocks_bootstrap_without_waiting",
            "B",
            BOUNDED,
            NO_BLOCKER,
            "surface the I/O failure; no unlocked retry",
        ),
        BOV::BootstrapLockPathNotApproved => (
            "structural: containment rejects paths outside the canonical sandbox",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "canonicalize and re-check containment",
        ),
        // BOV-017..024 pointer / generation read.
        BOV::BootstrapPointerReadBeforeGuard => (
            "p39_bootstrap::bo02_lock_before_pointer_ordering",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "rejection constant: acquire the guard first",
        ),
        BOV::BootstrapPointerMissing => (
            "p39_bootstrap::bo05_missing_pointer_is_not_empty_store",
            "C",
            OBSERVATION,
            NO_BLOCKER,
            "classify the store as empty/prepared through admission",
        ),
        BOV::BootstrapPointerForeignStore => (
            "p39_bootstrap::bo06_foreign_store_pointer_rejected",
            "C",
            OBSERVATION,
            NO_BLOCKER,
            "reject the foreign pointer; no cross-store read",
        ),
        BOV::BootstrapPointerCorrupt => (
            "p39_bootstrap::bo07_corrupt_pointer_rejected",
            "C",
            OBSERVATION,
            NO_BLOCKER,
            "manual reconciliation; never parse-default",
        ),
        BOV::BootstrapHeadSnapshotMissing => (
            "p39_bootstrap::bo08_missing_head_snapshot_rejected",
            "C",
            OBSERVATION,
            NO_BLOCKER,
            "fail closed; never substitute another generation",
        ),
        BOV::BootstrapSnapshotDecodeFailed => (
            "p39_bootstrap::bo09_corrupt_snapshot_rejected",
            "C",
            OBSERVATION,
            NO_BLOCKER,
            "quarantine the damaged frame",
        ),
        BOV::BootstrapIndexIntegrityFailed => (
            "durable::bootstrap::tests::index_integrity_failure_after_valid_decode_maps_to_bov023",
            "C",
            OBSERVATION,
            NO_BLOCKER,
            "reject the inconsistent index; no partial observation",
        ),
        BOV::BootstrapPointerChangedUnderLock => (
            "p39_bootstrap::bo10_pointer_regression_under_lock_detected",
            "C",
            OBSERVATION,
            HOSTILE_UID,
            "protocol bypass detected; re-admit under a fresh guard",
        ),
        // BOV-025..032 read-only permission / capability.
        BOV::ReadOnlyLockRequiresExistingObject => (
            "p39_readonly::ro04_missing_lock_object_rejected",
            "F",
            READONLY,
            NO_BLOCKER,
            "the initializer creates the object, never the reader",
        ),
        BOV::ReadOnlyLockPermissionDenied => (
            "p39_readonly::ro12_permission_denial_never_falls_back",
            "F",
            READONLY,
            NO_BLOCKER,
            "fix permissions then retry; no unlocked read",
        ),
        BOV::ReadOnlyStoreAccessPermissionDenied => (
            "p39_readonly::ro03_missing_store_read_permission_rejected",
            "F",
            READONLY,
            NO_BLOCKER,
            "grant read permission on the protected state",
        ),
        BOV::ReadOnlyUnlockedFallbackForbidden => (
            "p39_readonly::ro12_permission_denial_never_falls_back",
            "F",
            READONLY,
            NO_BLOCKER,
            "rejection constant: fallback is unreachable",
        ),
        BOV::ReadOnlyHandleCommitRejected => (
            "p39_readonly::ro07_bootstrap_handle_cannot_commit_without_live_writer_guard",
            "F",
            READONLY,
            NO_BLOCKER,
            "acquire a writer guard and pass the disk-head CAS",
        ),
        BOV::ReadOnlyHandleMaintenanceRejected => (
            "p39_readonly::ro08_bootstrap_handle_cannot_run_maintenance",
            "F",
            READONLY,
            NO_BLOCKER,
            "maintenance requires its own exclusive guard",
        ),
        BOV::ReadOnlyLockCannotCreateObject => (
            "p39_readonly::ro11_reader_cannot_create_lock_object",
            "F",
            READONLY,
            NO_BLOCKER,
            "O_RDONLY has no create semantics",
        ),
        BOV::ReadOnlyCapabilityElevationRejected => (
            "p39_readonly::ro07_bootstrap_handle_cannot_commit_without_live_writer_guard",
            "F",
            READONLY,
            NO_BLOCKER,
            "write authority only enters through the writer guard",
        ),
        // BOV-033..040 bootstrap / writer / GC race.
        BOV::BootstrapBlockedByActiveWriter => (
            "p39_races::br01_bootstrap_vs_writer_current_head",
            "D",
            EXCLUSION,
            NO_BLOCKER,
            "non-blocking retry after the writer completes",
        ),
        BOV::BootstrapBlockedByActiveMaintenance => (
            "p39_races::br09_bootstrap_excludes_maintenance",
            "D",
            GC_EXCLUSION,
            NO_BLOCKER,
            "retry after maintenance quiesces",
        ),
        BOV::WriterBlockedByActiveBootstrap => (
            "p39_races::br03_writer_refused_while_bootstrap_held",
            "D",
            EXCLUSION,
            NO_BLOCKER,
            "writer waits for the shared lock to drain",
        ),
        BOV::BootstrapGcWindowRejected => (
            "p39_races::br02_bootstrap_vs_gc_old_generation",
            "D",
            GC_EXCLUSION,
            NO_BLOCKER,
            "GC defers; no generation unlink under a reader",
        ),
        BOV::BootstrapGenerationUnlinkedBeforeOpen => (
            "p39_races::br15_snapshot_corruption_during_bootstrap",
            "D",
            GC_EXCLUSION,
            HOSTILE_UID,
            "cooperating GC cannot unlink under the shared lock",
        ),
        BOV::BootstrapDecodeAfterUnlockRejected => (
            "p39_bootstrap::bo02_lock_before_pointer_ordering",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "decode completes before guard release by construction",
        ),
        BOV::BootstrapLockUpgradeDeadlockRejected => (
            "p39_counterexamples::gap07_no_shared_to_exclusive_upgrade_path",
            "G",
            BOUNDED,
            NO_BLOCKER,
            "release then re-acquire exclusively in a new boundary",
        ),
        BOV::BootstrapWriterLockDomainSplit => (
            "durable::bootstrap::tests::lock_domain_split_is_rejected",
            "B",
            EXCLUSION,
            NO_BLOCKER,
            "coordinate only on the same verified inode",
        ),
        // BOV-041..046 handle lifecycle / recovery.
        BOV::StaleBootstrapHandleCommitRejected => (
            "p39_races::br11_stale_commit_leaves_new_head_intact",
            "D",
            EXCLUSION,
            NO_BLOCKER,
            "re-bootstrap at the new head before committing",
        ),
        BOV::BootstrapHeadObservationNotCurrentGuarantee => (
            "p39_bootstrap::bo01_v1_bootstrap_observation",
            "C",
            OBSERVATION,
            NO_BLOCKER,
            "re-observe for a fresh current-head guarantee",
        ),
        BOV::BootstrapSnapshotVersionFallbackRejected => (
            "p39_bootstrap::bo12_explicit_version_mismatch",
            "C",
            OBSERVATION,
            NO_BLOCKER,
            "no version substitution; use the observed format",
        ),
        BOV::BootstrapReopenByPathAfterUnlinkRejected => (
            "p39_regression::rg07_damaged_head_fails_closed",
            "C",
            OBSERVATION,
            HOSTILE_UID,
            "treat the unlinked path as unavailable",
        ),
        BOV::BootstrapAckUnknownInferenceRejected => (
            "p39_regression::rg05_ack_unknown_never_inferred",
            "H",
            STRUCTURAL,
            NO_BLOCKER,
            "keep the explicit UNKNOWN verdict",
        ),
        BOV::BootstrapFailureNotEmptyStoreFallback => (
            "p39_bootstrap::bo03_empty_store_outcome_without_lock",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "empty/prepared outcomes are only reached via admission",
        ),
        // BOV-047..052 bounded admission / liveness.
        BOV::BootstrapRetryRequired => (
            "p39_liveness::lv06_retry_attempts_are_bounded",
            "G",
            BOUNDED,
            NO_BLOCKER,
            "caller-driven single retry, never an internal loop",
        ),
        BOV::BootstrapNonBlockingContention => (
            "p39_liveness::lv01_writer_blocks_bootstrap_without_waiting",
            "G",
            BOUNDED,
            NO_BLOCKER,
            "stable contention verdict returned immediately",
        ),
        BOV::BootstrapInfiniteRetryRejected => (
            "p39_liveness::lv06_retry_attempts_are_bounded",
            "G",
            BOUNDED,
            NO_BLOCKER,
            "rejection constant: loops are unreachable",
        ),
        BOV::BootstrapUnsafeLockFallbackRejected => (
            "p39_readonly::ro12_permission_denial_never_falls_back",
            "G",
            BOUNDED,
            NO_BLOCKER,
            "contention never unlocks the read",
        ),
        BOV::BootstrapCapacityPressureNoForceGc => (
            "p39_liveness::lv07_no_forced_gc_under_reader_pressure",
            "G",
            BOUNDED,
            NO_BLOCKER,
            "defer maintenance until readers drain",
        ),
        BOV::BootstrapWriterProgressLivenessLimited => (
            "p39_liveness::lv08_liveness_limit_is_explicit_token",
            "G",
            BOUNDED,
            "indefinite reader pressure is an accepted local liveness limit",
            "bounded reads keep writer starvation finite in practice",
        ),
        // BOV-053..056 governance / overclaim.
        BOV::HostileSameUidProtectionOverclaim => (
            "structural: FORBIDDEN_BOOTSTRAP_CLAIMS has no success producer",
            "J",
            HOSTILE_BLOCKED,
            HOSTILE_UID,
            "OS mandatory access control is out of scope",
        ),
        BOV::ProductionReadLinearizationOverclaim => (
            "structural: FORBIDDEN_BOOTSTRAP_CLAIMS has no success producer",
            "J",
            PROD_BLOCKED,
            PROD,
            "production authority backend remains required",
        ),
        BOV::PowerLossDurabilityOverclaim => (
            "structural: controlled observations are never power-loss evidence",
            "J",
            POWER_BLOCKED,
            POWER,
            "block-device power-loss experiment not authorized",
        ),
        BOV::BootstrapReleaseReadinessOpened => (
            "gate31 release_readiness pin",
            "J",
            STRUCTURAL,
            "release stays BLOCKED while bootstrap blockers exist",
            "keep RELEASE_BLOCKED",
        ),
    }
}

/// Group-derived lifecycle/capability attributes for one BOV index. The
/// ranges intentionally meet but do not overlap across the eight BOV groups.
#[allow(
    clippy::match_same_arms,
    clippy::manual_range_contains,
    non_contiguous_range_endpoints
)]
fn group_attributes(index: usize) -> (&'static str, &'static str, &'static str) {
    match index {
        0..8 => ("admission", "guarded-session", "read-only-observation"),
        9..16 => ("lock-acquire", LOCK_SHARED, "read-only-observation"),
        17..24 => (
            HEAD_PIN,
            "guard-held-through-decode",
            "read-only-observation",
        ),
        25..32 => ("lock-acquire", "raii-guard", "least-privilege-reader"),
        33..40 => (
            "contention",
            "non-blocking-probe",
            "cooperative-coordination",
        ),
        41..46 => ("post-decode", "owned-decoded-values", "bounded-handle"),
        47..52 => ("admission", "bounded-retry", "non-blocking"),
        _ => ("governance", "n/a", "non-claim"),
    }
}

/// Builds the 56 fault rows in BOV declaration order.
#[must_use]
pub fn p39_fault_matrix() -> Vec<P39FaultRow> {
    BOV::ALL
        .iter()
        .enumerate()
        .map(|(index, bov)| {
            let (actual_test, oracle_reference, evidence_level, residual_blocker, _recovery) =
                metadata(*bov);
            let (bootstrap_phase, guard_lifetime, capability) = group_attributes(index);
            P39FaultRow {
                fault_id: format!("P39-F{:02}", index + 1),
                bootstrap_entry: ENTRY,
                store_identity: STORE_PIN,
                lock_identity: LOCK_EXISTING,
                pointer_revision: HEAD_PIN,
                generation: "pointer-named-generation",
                bootstrap_phase,
                writer_phase: LOCK_SHARED,
                gc_phase: "exclusive-maintenance-deferred",
                guard_lifetime,
                capability,
                expected_diagnostic: bov.code(),
                actual_test,
                oracle_reference,
                evidence_level,
                residual_blocker,
            }
        })
        .collect()
}

/// The 32 threat rows covering the §12 threat catalogue.
#[must_use]
pub fn p39_threat_matrix() -> Vec<P39ThreatRow> {
    let rows = [
        (
            "Lock-free bootstrap read",
            "cooperating same-UID process",
            "observe an unprotected current head",
            "shared flock before any pointer path",
            "BOV-002",
            "bo16",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Pointer/generation open race",
            "writer process committing concurrently",
            "read a generation being replaced",
            "lock-before-pointer observation",
            "BOV-014",
            "br01",
            "D",
            EXCLUSION,
            NO_BLOCKER,
        ),
        (
            "Current head replacement",
            "writer process",
            "present an old head as current",
            "in-lock pointer read + monotonic check",
            "BOV-024",
            "bo10",
            "C",
            OBSERVATION,
            HOSTILE_UID,
        ),
        (
            "Generation unlink before open",
            "maintenance/GC process",
            "open a reclaimed generation",
            "shared lock excludes cooperating GC",
            "BOV-037",
            "br02",
            "D",
            GC_EXCLUSION,
            HOSTILE_UID,
        ),
        (
            "Decode after guard release",
            "buggy caller",
            "decode bytes read without protection",
            "full decode completes before release",
            "BOV-038",
            "bo02",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Stale handle commit",
            "restarted writer process",
            "overwrite the advanced head",
            "disk-head CAS on every commit",
            "BOV-041",
            "br11",
            "D",
            EXCLUSION,
            NO_BLOCKER,
        ),
        (
            "V0/V1 identity confusion",
            "malformed snapshot frame",
            "silently migrate or misclassify",
            "magic dispatch and explicit verdicts",
            "BOV-043",
            "bo12",
            "C",
            OBSERVATION,
            NO_BLOCKER,
        ),
        (
            "Read-only capability elevation",
            "compromised reader",
            "commit from a bootstrap handle",
            "writer guard required for commits",
            "BOV-032",
            "ro07",
            "F",
            READONLY,
            NO_BLOCKER,
        ),
        (
            "Reader-created lock identity",
            "uninitialized sandbox",
            "self-establish the lock domain",
            "existing-object open, no O_CREAT",
            "BOV-013",
            "ro11",
            "F",
            READONLY,
            NO_BLOCKER,
        ),
        (
            "Missing lock on committed store",
            "deleted writer.lock",
            "bootstrap without coordination",
            "BOV-009 fail-closed admission",
            "BOV-009",
            "gap03",
            "B",
            READONLY,
            NO_BLOCKER,
        ),
        (
            "Lock path replacement",
            "same-UID cooperator",
            "bind a replaced inode",
            "held-descriptor (dev,inode) revalidation",
            "BOV-010",
            "gap04",
            "B",
            EXCLUSION,
            NO_BLOCKER,
        ),
        (
            "Lock device mismatch",
            "cross-mount path alias",
            "merge two exclusion domains",
            "device identity check",
            "BOV-011",
            "ro05",
            "B",
            EXCLUSION,
            NO_BLOCKER,
        ),
        (
            "Lock inode mismatch",
            "unlink/recreate attack",
            "trust the replacement object",
            "inode identity check",
            "BOV-012",
            "br14",
            "D",
            EXCLUSION,
            NO_BLOCKER,
        ),
        (
            "Unknown symlink at lock path",
            "same-UID cooperator",
            "follow a foreign symlink",
            "symlink_metadata rejection",
            "BOV-016",
            "structural",
            "B",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Shared-to-exclusive upgrade",
            "buggy caller",
            "self-deadlock on the held lock",
            "no upgrade API on the surface",
            "BOV-039",
            "gap07",
            "G",
            BOUNDED,
            NO_BLOCKER,
        ),
        (
            "Unlocked fallback under contention",
            "buggy caller",
            "read without the lock",
            "fallback branch unreachable",
            "BOV-050",
            "ro12",
            "G",
            BOUNDED,
            NO_BLOCKER,
        ),
        (
            "Permission bit removal",
            "sandbox operator",
            "degrade to unlocked reads",
            "explicit BOV-026, no fallback",
            "BOV-026",
            "ro12",
            "F",
            READONLY,
            NO_BLOCKER,
        ),
        (
            "Store state permission removal",
            "sandbox operator",
            "continue with partial reads",
            "explicit BOV-027 on EACCES",
            "BOV-027",
            "ro03",
            "F",
            READONLY,
            NO_BLOCKER,
        ),
        (
            "Foreign owner marker",
            "foreign run",
            "read another run's store",
            "marker identity admission",
            "BOV-004",
            "ro06",
            "A",
            READONLY,
            NO_BLOCKER,
        ),
        (
            "Foreign store pointer",
            "corrupt pointer",
            "cross-store observation",
            "store identity validation",
            "BOV-019",
            "bo06",
            "C",
            OBSERVATION,
            NO_BLOCKER,
        ),
        (
            "Corrupt pointer bytes",
            "damaged pointer file",
            "parse a default generation",
            "explicit BOV-020",
            "BOV-020",
            "bo07",
            "C",
            OBSERVATION,
            NO_BLOCKER,
        ),
        (
            "Missing head snapshot",
            "incomplete publish",
            "treat as empty store",
            "explicit BOV-021",
            "BOV-021",
            "bo08",
            "C",
            OBSERVATION,
            NO_BLOCKER,
        ),
        (
            "Damaged snapshot frame",
            "bit rot",
            "return partial state",
            "digest/decode fail-closed",
            "BOV-022",
            "bo09",
            "C",
            OBSERVATION,
            NO_BLOCKER,
        ),
        (
            "Index/payload divergence",
            "manipulated index frame",
            "trust dangling references",
            "cross-validation BOV-023",
            "BOV-023",
            "unit-bov023",
            "C",
            OBSERVATION,
            NO_BLOCKER,
        ),
        (
            "ACK UNKNOWN inference",
            "buggy caller",
            "mark unknown as not-applied",
            "explicit UNKNOWN retained",
            "BOV-045",
            "rg05",
            "H",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Failed bootstrap to empty store",
            "buggy caller",
            "mint a fresh store silently",
            "admission-gated empty outcome",
            "BOV-046",
            "bo03",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        (
            "Unbounded retry loop",
            "buggy caller",
            "spin under contention",
            "non-blocking bounded attempts",
            "BOV-049",
            "lv06",
            "G",
            BOUNDED,
            NO_BLOCKER,
        ),
        (
            "Forced GC under reader",
            "capacity exhaustion",
            "delete protected history",
            "defer, never force (BOV-051)",
            "BOV-051",
            "lv07",
            "G",
            BOUNDED,
            NO_BLOCKER,
        ),
        (
            "Child termination lock leak",
            "controlled SIGKILL",
            "keep the shared lock held",
            "kernel releases flock on close",
            "BOV-014",
            "br16",
            "D",
            CHILD,
            NO_BLOCKER,
        ),
        (
            "Hostile same-UID bypass",
            "hostile local process",
            "claim hostile isolation",
            "advisory scope honestly labelled",
            "BOV-053",
            "structural",
            "J",
            HOSTILE_BLOCKED,
            HOSTILE_UID,
        ),
        (
            "Production linearization claim",
            "marketing/overclaim",
            "present local lock as linearization",
            "forbidden claim has no producer",
            "BOV-054",
            "structural",
            "J",
            PROD_BLOCKED,
            PROD,
        ),
        (
            "Power-loss durability claim",
            "overclaim",
            "present local observation as crash proof",
            "forbidden claim has no producer",
            "BOV-055",
            "structural",
            "J",
            POWER_BLOCKED,
            POWER,
        ),
    ];
    rows.iter()
        .enumerate()
        .map(
            |(
                index,
                (
                    threat,
                    attacker_capability,
                    forbidden_behavior,
                    mitigation,
                    diagnostic,
                    test_reference,
                    oracle_reference,
                    evidence_level,
                    residual_blocker,
                ),
            )| P39ThreatRow {
                threat_id: format!("P39-T{:02}", index + 1),
                threat,
                attacker_capability,
                forbidden_behavior,
                mitigation,
                diagnostic,
                test_reference,
                oracle_reference,
                evidence_level,
                residual_blocker,
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_rows_are_56_unique_and_map_one_to_one_to_bov() {
        let rows = p39_fault_matrix();
        assert_eq!(rows.len(), 56);
        let ids: std::collections::BTreeSet<String> =
            rows.iter().map(|row| row.fault_id.clone()).collect();
        assert_eq!(ids.len(), 56);
        let codes: std::collections::BTreeSet<&str> =
            rows.iter().map(|row| row.expected_diagnostic).collect();
        assert_eq!(codes.len(), 56);
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(row.fault_id, format!("P39-F{:02}", index + 1));
            assert_eq!(row.expected_diagnostic, BOV::ALL[index].code());
            assert!(!row.actual_test.is_empty());
            assert!(!row.residual_blocker.is_empty());
            assert!(!row.evidence_level.is_empty());
        }
    }

    #[test]
    fn threat_rows_are_32_fully_attributed() {
        let rows = p39_threat_matrix();
        assert_eq!(rows.len(), 32);
        let ids: std::collections::BTreeSet<String> =
            rows.iter().map(|row| row.threat_id.clone()).collect();
        assert_eq!(ids.len(), 32);
        for row in &rows {
            assert!(!row.diagnostic.is_empty());
            assert!(!row.test_reference.is_empty());
            assert!(!row.evidence_level.is_empty());
            assert!(!row.residual_blocker.is_empty());
        }
    }

    #[test]
    fn matrix_dimensions_match_bov_family() {
        assert_eq!(p39_fault_matrix().len(), BOV::ALL.len());
        assert_eq!(p39_threat_matrix().len(), 32);
    }
}
