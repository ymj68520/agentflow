//! P34 local crash recovery diagnostics (LCR-001..048).
//!
//! Additive family: every earlier prefix (AUV..OCV, including the P33 DLV
//! family) is retained and never renumbered. A full-repository audit before
//! P34 found no prior `LCR-` use. Every code corresponds to a real P34
//! execution path: controlled child-termination admission, owned-child
//! supervision, commit-pointer/ACK uncertainty, recovery consistency,
//! cooperative single-writer fencing, orphan cleanup and durability claim
//! boundaries.
//!
//! Evidence discipline (INV-P34-06/07): an LCR code names a modeled condition
//! of the restricted local experiment. It never converts an observed
//! controlled child termination into power-loss, host-filesystem-crash or
//! production authority evidence.
//!
//! Ranges:
//! - LCR-001..006: crash experiment admission;
//! - LCR-007..014: child process ownership / phase barriers;
//! - LCR-015..022: commit pointer / ACK uncertainty;
//! - LCR-023..030: recovery / snapshot consistency;
//! - LCR-031..037: single writer / fence;
//! - LCR-038..043: orphan / cleanup / sandbox;
//! - LCR-044..048: durability claims / governance.

use std::fmt;

/// P34 controlled local crash recovery errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalCrashRecoveryViolation {
    // LCR-001..006 crash experiment admission.
    /// LCR-001: the crash experiment sandbox root is not an approved directory.
    CrashSandboxRootNotApproved,
    /// LCR-002: a configured resource budget exceeds the P33 caps.
    CrashSandboxBudgetExceeded,
    /// LCR-003: the dedicated child executable is unknown or outside target/.
    CrashChildExecutableUnknown,
    /// LCR-004: the crash run identity was already used by an existing sandbox.
    CrashRunIdentityReused,
    /// LCR-005: the controlled termination experiment is not supported here.
    CrashPlatformUnsupported,
    /// LCR-006: a required admission precondition is missing, so admission is blocked.
    CrashAdmissionBlocked,
    // LCR-007..014 child process ownership / phase.
    /// LCR-007: the child process identity could not be verified.
    ChildIdentityNotVerified,
    /// LCR-008: a termination target is not owned by this supervisor run.
    ChildNotOwnedBySupervisor,
    /// LCR-009: the owned child had already exited, so no signal is sent.
    ChildAlreadyExited,
    /// LCR-010: the child start token does not match the supervised run.
    ChildStartTokenMismatch,
    /// LCR-011: the child reported an unexpected phase barrier.
    ChildPhaseUnexpected,
    /// LCR-012: the child emitted a malformed supervision protocol line.
    ChildProtocolMalformed,
    /// LCR-013: the requested phase barrier cannot be installed deterministically.
    ChildBarrierUnavailable,
    /// LCR-014: the child role is neither writer nor recovery.
    ChildRoleUnknown,
    // LCR-015..022 commit pointer / ACK uncertainty.
    /// LCR-015: a missing client ACK was incorrectly inferred as not-applied.
    MissingAckInferredNotApplied,
    /// LCR-016: a commit pointer was published before the required syncs.
    PointerPublishedBeforeSyncDetected,
    /// LCR-017: the ACK is lost after a synced commit; query-only recovery required.
    AckLostCommitQueryRequired,
    /// LCR-018: no pointer exists but private candidate files are present.
    PointerMissingWithOrphanCandidates,
    /// LCR-019: an orphan generation was treated as a committed fact.
    OrphanGenerationNotCommitted,
    /// LCR-020: the pointer exists but the full sync sequence is not evidenced.
    PointerSyncSequenceIncomplete,
    /// LCR-021: the commit pointer revision moved backwards.
    PointerRevisionRegression,
    /// LCR-022: the pointer references a generation file that does not exist.
    PointerGenerationMissing,
    // LCR-023..030 recovery / snapshot consistency.
    /// LCR-023: the recovered snapshot payload digest does not verify.
    RecoverySnapshotDigestMismatch,
    /// LCR-024: the recovered snapshot magic does not match V0.
    RecoveryMagicMismatch,
    /// LCR-025: the recovered snapshot version is unsupported.
    RecoveryVersionUnsupported,
    /// LCR-026: the recovered snapshot declared length does not match.
    RecoveryLengthMismatch,
    /// LCR-027: the recovered stream hash chain is broken.
    RecoveryStreamChainBroken,
    /// LCR-028: the permit consumption index is missing from recovery state.
    RecoveryConsumptionIndexMissing,
    /// LCR-029: the transaction idempotency index conflicts on recovery.
    RecoveryIdempotencyIndexConflict,
    /// LCR-030: the persisted owner fence does not match the current writer.
    RecoveryOwnerFenceMismatch,
    // LCR-031..037 single writer / fence.
    /// LCR-031: a second writer attempted acquisition while the guard was held.
    WriterLockHeld,
    /// LCR-032: a writer lock remains after an abnormal writer exit.
    WriterLockStale,
    /// LCR-033: a commit used a writer epoch older than the current fence.
    StaleWriterEpochRejected,
    /// LCR-034: a foreign store identity attempted to acquire the writer guard.
    ForeignWriterRejected,
    /// LCR-035: the writer's expected pointer revision does not match.
    WriterRevisionMismatch,
    /// LCR-036: the writer lock and commit pointer state contradict each other.
    LockPointerStateContradiction,
    /// LCR-037: a writer takeover lacked supervisor-confirmed exit evidence.
    WriterTakeoverUnauthorized,
    // LCR-038..043 orphan / cleanup / sandbox.
    /// LCR-038: an orphan temp candidate must be classified before any cleanup.
    OrphanTempClassificationRequired,
    /// LCR-039: cleanup of a file with an unknown owner was requested.
    CleanupUnknownOwnerRejected,
    /// LCR-040: cleanup was attempted while a writer still held the guard.
    CleanupWhileWriterActiveRejected,
    /// LCR-041: a cleanup target escaped the admitted sandbox.
    CleanupPathEscapesSandbox,
    /// LCR-042: unique evidence was preserved because recovery stays UNKNOWN.
    CleanupUnknownEvidencePreserved,
    /// LCR-043: the controlled termination round limit was exceeded.
    SandboxRunLimitExceeded,
    // LCR-044..048 durability claims / governance.
    /// LCR-044: a controlled child kill was claimed as power-loss verification.
    ChildKillClaimedAsPowerLoss,
    /// LCR-045: a TEST_ONLY local recovery was promoted to a production fact.
    ControlledCrashPromotedToProduction,
    /// LCR-046: a cooperative local lock was claimed as hostile-process proof.
    CooperativeLockClaimedHostileProof,
    /// LCR-047: a historical frozen corpus/projection would be mutated.
    HistoricalArtifactMutationRejected,
    /// LCR-048: the release gate was opened while crash blockers remain.
    ReleaseReadinessIncorrectlyOpened,
}

impl LocalCrashRecoveryViolation {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::CrashSandboxRootNotApproved => "LCR-001",
            Self::CrashSandboxBudgetExceeded => "LCR-002",
            Self::CrashChildExecutableUnknown => "LCR-003",
            Self::CrashRunIdentityReused => "LCR-004",
            Self::CrashPlatformUnsupported => "LCR-005",
            Self::CrashAdmissionBlocked => "LCR-006",
            Self::ChildIdentityNotVerified => "LCR-007",
            Self::ChildNotOwnedBySupervisor => "LCR-008",
            Self::ChildAlreadyExited => "LCR-009",
            Self::ChildStartTokenMismatch => "LCR-010",
            Self::ChildPhaseUnexpected => "LCR-011",
            Self::ChildProtocolMalformed => "LCR-012",
            Self::ChildBarrierUnavailable => "LCR-013",
            Self::ChildRoleUnknown => "LCR-014",
            Self::MissingAckInferredNotApplied => "LCR-015",
            Self::PointerPublishedBeforeSyncDetected => "LCR-016",
            Self::AckLostCommitQueryRequired => "LCR-017",
            Self::PointerMissingWithOrphanCandidates => "LCR-018",
            Self::OrphanGenerationNotCommitted => "LCR-019",
            Self::PointerSyncSequenceIncomplete => "LCR-020",
            Self::PointerRevisionRegression => "LCR-021",
            Self::PointerGenerationMissing => "LCR-022",
            Self::RecoverySnapshotDigestMismatch => "LCR-023",
            Self::RecoveryMagicMismatch => "LCR-024",
            Self::RecoveryVersionUnsupported => "LCR-025",
            Self::RecoveryLengthMismatch => "LCR-026",
            Self::RecoveryStreamChainBroken => "LCR-027",
            Self::RecoveryConsumptionIndexMissing => "LCR-028",
            Self::RecoveryIdempotencyIndexConflict => "LCR-029",
            Self::RecoveryOwnerFenceMismatch => "LCR-030",
            Self::WriterLockHeld => "LCR-031",
            Self::WriterLockStale => "LCR-032",
            Self::StaleWriterEpochRejected => "LCR-033",
            Self::ForeignWriterRejected => "LCR-034",
            Self::WriterRevisionMismatch => "LCR-035",
            Self::LockPointerStateContradiction => "LCR-036",
            Self::WriterTakeoverUnauthorized => "LCR-037",
            Self::OrphanTempClassificationRequired => "LCR-038",
            Self::CleanupUnknownOwnerRejected => "LCR-039",
            Self::CleanupWhileWriterActiveRejected => "LCR-040",
            Self::CleanupPathEscapesSandbox => "LCR-041",
            Self::CleanupUnknownEvidencePreserved => "LCR-042",
            Self::SandboxRunLimitExceeded => "LCR-043",
            Self::ChildKillClaimedAsPowerLoss => "LCR-044",
            Self::ControlledCrashPromotedToProduction => "LCR-045",
            Self::CooperativeLockClaimedHostileProof => "LCR-046",
            Self::HistoricalArtifactMutationRejected => "LCR-047",
            Self::ReleaseReadinessIncorrectlyOpened => "LCR-048",
        }
    }

    /// Snake-case machine kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::CrashSandboxRootNotApproved => "crash_sandbox_root_not_approved",
            Self::CrashSandboxBudgetExceeded => "crash_sandbox_budget_exceeded",
            Self::CrashChildExecutableUnknown => "crash_child_executable_unknown",
            Self::CrashRunIdentityReused => "crash_run_identity_reused",
            Self::CrashPlatformUnsupported => "crash_platform_unsupported",
            Self::CrashAdmissionBlocked => "crash_admission_blocked",
            Self::ChildIdentityNotVerified => "child_identity_not_verified",
            Self::ChildNotOwnedBySupervisor => "child_not_owned_by_supervisor",
            Self::ChildAlreadyExited => "child_already_exited",
            Self::ChildStartTokenMismatch => "child_start_token_mismatch",
            Self::ChildPhaseUnexpected => "child_phase_unexpected",
            Self::ChildProtocolMalformed => "child_protocol_malformed",
            Self::ChildBarrierUnavailable => "child_barrier_unavailable",
            Self::ChildRoleUnknown => "child_role_unknown",
            Self::MissingAckInferredNotApplied => "missing_ack_inferred_not_applied",
            Self::PointerPublishedBeforeSyncDetected => "pointer_published_before_sync_detected",
            Self::AckLostCommitQueryRequired => "ack_lost_commit_query_required",
            Self::PointerMissingWithOrphanCandidates => "pointer_missing_with_orphan_candidates",
            Self::OrphanGenerationNotCommitted => "orphan_generation_not_committed",
            Self::PointerSyncSequenceIncomplete => "pointer_sync_sequence_incomplete",
            Self::PointerRevisionRegression => "pointer_revision_regression",
            Self::PointerGenerationMissing => "pointer_generation_missing",
            Self::RecoverySnapshotDigestMismatch => "recovery_snapshot_digest_mismatch",
            Self::RecoveryMagicMismatch => "recovery_magic_mismatch",
            Self::RecoveryVersionUnsupported => "recovery_version_unsupported",
            Self::RecoveryLengthMismatch => "recovery_length_mismatch",
            Self::RecoveryStreamChainBroken => "recovery_stream_chain_broken",
            Self::RecoveryConsumptionIndexMissing => "recovery_consumption_index_missing",
            Self::RecoveryIdempotencyIndexConflict => "recovery_idempotency_index_conflict",
            Self::RecoveryOwnerFenceMismatch => "recovery_owner_fence_mismatch",
            Self::WriterLockHeld => "writer_lock_held",
            Self::WriterLockStale => "writer_lock_stale",
            Self::StaleWriterEpochRejected => "stale_writer_epoch_rejected",
            Self::ForeignWriterRejected => "foreign_writer_rejected",
            Self::WriterRevisionMismatch => "writer_revision_mismatch",
            Self::LockPointerStateContradiction => "lock_pointer_state_contradiction",
            Self::WriterTakeoverUnauthorized => "writer_takeover_unauthorized",
            Self::OrphanTempClassificationRequired => "orphan_temp_classification_required",
            Self::CleanupUnknownOwnerRejected => "cleanup_unknown_owner_rejected",
            Self::CleanupWhileWriterActiveRejected => "cleanup_while_writer_active_rejected",
            Self::CleanupPathEscapesSandbox => "cleanup_path_escapes_sandbox",
            Self::CleanupUnknownEvidencePreserved => "cleanup_unknown_evidence_preserved",
            Self::SandboxRunLimitExceeded => "sandbox_run_limit_exceeded",
            Self::ChildKillClaimedAsPowerLoss => "child_kill_claimed_as_power_loss",
            Self::ControlledCrashPromotedToProduction => "controlled_crash_promoted_to_production",
            Self::CooperativeLockClaimedHostileProof => "cooperative_lock_claimed_hostile_proof",
            Self::HistoricalArtifactMutationRejected => "historical_artifact_mutation_rejected",
            Self::ReleaseReadinessIncorrectlyOpened => "release_readiness_incorrectly_opened",
        }
    }
}

impl std::error::Error for LocalCrashRecoveryViolation {}

impl fmt::Display for LocalCrashRecoveryViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code(), self.kind())
    }
}
