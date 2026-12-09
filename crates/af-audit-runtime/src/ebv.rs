//! P40 release bootstrap entry closure diagnostics (EBV-001..048).
//!
//! # Prefix audit (AF-PHASE-P40-EXECUTION@1 §11)
//!
//! Before any code was written, a full-repository audit enumerated every
//! three-letter diagnostic prefix already in use (`AEV, AHV, AUV, BOV, CPC,
//! DLV, DTI, ECV, FTV, HRV, KLV, LCR, LIV, LSV, MGV, OCV, PAV, PBV, PCV, RCV,
//! RQV, RRV, SAV, SHA, TBV, TIV`). Neither an `EBV-` code nor a bare `EBV`
//! token appeared anywhere in `crates/`, `docs/`, `tools/` or `spec/`. The
//! family therefore keeps the spec-proposed prefix without substitution.
//! Every earlier family is retained and never renumbered.
//!
//! An EBV code names a condition of retiring the two legacy lock-free
//! recovery entries (`LocalDurableTransactionStore::open` and
//! `LocalFileTransactionStorePrototype::open`): the retained symbols stay
//! nameable for source compatibility but can no longer return a protected
//! current-head recovery result without a held reader guard. The family also
//! pins classifier non-authority, recovery-error fallback rejection, release
//! reachability limits and the historical-contract / governance non-claims.
//!
//! An EBV code never turns a cooperative advisory `flock` observation into
//! hostile same-UID isolation, production read linearization, power-loss
//! durability or release readiness (EBV-046..048 name those limits).
//!
//! Ranges (AF-PHASE-P40-EXECUTION@1 §11.1):
//! - EBV-001..008: legacy entry retirement;
//! - EBV-009..016: bootstrap authority / lock;
//! - EBV-017..024: classifier / TOCTOU;
//! - EBV-025..032: recovery error / fallback;
//! - EBV-033..040: release reachability / compatibility;
//! - EBV-041..045: evidence / historical contract;
//! - EBV-046..048: governance / overclaim.

use std::fmt;

/// P40 release bootstrap entry closure violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryBootstrapViolation {
    // EBV-001..008 legacy entry retirement.
    /// EBV-001: the V1 legacy `open` was called on a committed store without a reader guard.
    LegacyV1OpenUnguardedRejected,
    /// EBV-002: the V0 legacy `open` was called on a committed store without a reader guard.
    LegacyV0OpenUnguardedRejected,
    /// EBV-003: the legacy symbol is retained for compatibility but its success behaviour is retired.
    LegacyEntrySymbolRetiredNotRemoved,
    /// EBV-004: a committed head was reached through a lock-free legacy entry and rejected.
    LegacyOpenCommittedHeadRejected,
    /// EBV-005: a V1 generation would be opened without a held guard and the entry refused.
    LegacyV1GenerationOpenWithoutGuardRejected,
    /// EBV-006: a V0 snapshot would be read without a held guard and the entry refused.
    LegacyV0SnapshotReadWithoutGuardRejected,
    /// EBV-007: a legacy entry found no stable lock object and refused rather than self-creating one.
    LegacyOpenMissingLockObjectRejected,
    /// EBV-008: a legacy entry refused to fall back to an unlocked read under contention.
    LegacyEntryNoUnlockedFallback,
    // EBV-009..016 bootstrap authority / lock.
    /// EBV-009: protected recovery requires an active shared reader guard.
    ProtectedRecoveryRequiresReaderGuard,
    /// EBV-010: a pointer read was attempted before the guard was acquired.
    PointerReadBeforeGuardRejected,
    /// EBV-011: a generation file was opened before the guard was acquired.
    GenerationOpenBeforeGuardRejected,
    /// EBV-012: snapshot decode was attempted after guard release.
    SnapshotDecodeAfterGuardReleaseRejected,
    /// EBV-013: a protected recovery entry bypassed the unified observation boundary.
    ProtectedObservationBoundaryNotUnified,
    /// EBV-014: a release bootstrap success entry has no explained protected path.
    UnexplainedBootstrapSuccessEntry,
    /// EBV-015: the protected observation carried a foreign store identity.
    BootstrapStoreIdentityInvalid,
    /// EBV-016: the protected observation lock object identity failed validation.
    BootstrapLockIdentityInvalid,
    // EBV-017..024 classifier / TOCTOU.
    /// EBV-017: an unlocked classifier result is observational only, never an authority.
    ClassifierResultObservationalOnly,
    /// EBV-018: an observed empty store must not be promoted to safe-to-initialize.
    ClassifierEmptyNotSafeToInitialize,
    /// EBV-019: a READY classification must not be promoted to an authoritative recovery.
    ClassifierReadyNotRecoveryAuthority,
    /// EBV-020: an available lock must not be promoted into granted writer authority.
    LockAvailableNotWriterAuthority,
    /// EBV-021: an observed missing pointer must not be read as no prior transaction.
    NoPointerNotNoPriorTransaction,
    /// EBV-022: a prepared-only observation must not be read as safe external-effect retry.
    PreparedOnlyNotSafeToRetryEffect,
    /// EBV-023: a classification must be revalidated under the guard before authority.
    ClassifierToctouRevalidationRequired,
    /// EBV-024: concurrent initialization produced two distinct lock objects and was rejected.
    ConcurrentInitializationLockObjectSplit,
    // EBV-025..032 recovery error / fallback.
    /// EBV-025: a legacy rejection must never be mapped to an empty-store verdict.
    LegacyErrorToEmptyStoreFallbackRejected,
    /// EBV-026: a busy lock must never be mapped to a no-commit verdict.
    LockBusyToNoCommitFallbackRejected,
    /// EBV-027: a missing pointer must never be inferred as transaction-not-applied.
    MissingPointerToNotAppliedFallbackRejected,
    /// EBV-028: snapshot corruption must never be mapped to safe replay.
    SnapshotCorruptToReplayFallbackRejected,
    /// EBV-029: a V0 head must never be mapped to an empty V1 transaction history.
    LegacyV0ToV1EmptyHistoryFallbackRejected,
    /// EBV-030: an ACK UNKNOWN must stay an explicit history-unknown, never not-applied.
    AckUnknownInferenceRejected,
    /// EBV-031: a recovery error requires a fresh protected retry, not an in-place fallback.
    RecoveryErrorRequiresProtectedRetry,
    /// EBV-032: a history-unknown query stays explicitly unknown.
    HistoryUnknownStaysExplicit,
    // EBV-033..040 release reachability / compatibility.
    /// EBV-033: a compatibility shim tried to reopen an unguarded success path.
    CompatibilityShimBypassRejected,
    /// EBV-034: a test-only helper leaked onto the release surface.
    TestOnlyHelperLeakToReleaseRejected,
    /// EBV-035: a cargo feature tried to reopen the legacy success behaviour.
    ReleaseFeatureReopensLegacySuccessRejected,
    /// EBV-036: a compile probe cannot substitute for an executed runtime rejection.
    CompileProbeNotRuntimeRejection,
    /// EBV-037: an alternate trait/wrapper reopened the legacy success behaviour.
    TraitWrapperLegacySuccessRejected,
    /// EBV-038: an `--all-features` build exposed an unguarded recovery path.
    AllFeaturesLegacyEscapeRejected,
    /// EBV-039: an internal helper was re-exported without a guard boundary.
    UnguardedReexportRejected,
    /// EBV-040: the release bootstrap success surface is unified behind the reader guard.
    ReleaseReachabilityUnified,
    // EBV-041..045 evidence / historical contract.
    /// EBV-041: a historical machine artifact was protected from backfitting.
    HistoricalMachineArtifactMustNotChange,
    /// EBV-042: a historical Rust test expectation is not a normative frozen contract.
    HistoricalTestExpectationNotNormative,
    /// EBV-043: a normative contract conflict would be registered rather than silently migrated.
    FrozenContractConflictRegistered,
    /// EBV-044: an unfrozen Rust API migration was recorded with before/after semantics.
    RustApiUnfrozenMigrationRecorded,
    /// EBV-045: rewriting historical evidence to remove a gap was rejected.
    BackfitEvidenceRejected,
    // EBV-046..048 governance / overclaim.
    /// EBV-046: static lock-free classification is not recovery or write authority.
    StaticClassificationNotRecoveryAuthority,
    /// EBV-047: the local entry closure was not production read linearization.
    LocalClosureNotProductionLinearization,
    /// EBV-048: release readiness remains blocked while entry-closure limits stand.
    ReleaseReadinessRemainsBlocked,
}

impl EntryBootstrapViolation {
    /// Every variant in declaration order (EBV-001..048).
    pub const ALL: [Self; 48] = [
        Self::LegacyV1OpenUnguardedRejected,
        Self::LegacyV0OpenUnguardedRejected,
        Self::LegacyEntrySymbolRetiredNotRemoved,
        Self::LegacyOpenCommittedHeadRejected,
        Self::LegacyV1GenerationOpenWithoutGuardRejected,
        Self::LegacyV0SnapshotReadWithoutGuardRejected,
        Self::LegacyOpenMissingLockObjectRejected,
        Self::LegacyEntryNoUnlockedFallback,
        Self::ProtectedRecoveryRequiresReaderGuard,
        Self::PointerReadBeforeGuardRejected,
        Self::GenerationOpenBeforeGuardRejected,
        Self::SnapshotDecodeAfterGuardReleaseRejected,
        Self::ProtectedObservationBoundaryNotUnified,
        Self::UnexplainedBootstrapSuccessEntry,
        Self::BootstrapStoreIdentityInvalid,
        Self::BootstrapLockIdentityInvalid,
        Self::ClassifierResultObservationalOnly,
        Self::ClassifierEmptyNotSafeToInitialize,
        Self::ClassifierReadyNotRecoveryAuthority,
        Self::LockAvailableNotWriterAuthority,
        Self::NoPointerNotNoPriorTransaction,
        Self::PreparedOnlyNotSafeToRetryEffect,
        Self::ClassifierToctouRevalidationRequired,
        Self::ConcurrentInitializationLockObjectSplit,
        Self::LegacyErrorToEmptyStoreFallbackRejected,
        Self::LockBusyToNoCommitFallbackRejected,
        Self::MissingPointerToNotAppliedFallbackRejected,
        Self::SnapshotCorruptToReplayFallbackRejected,
        Self::LegacyV0ToV1EmptyHistoryFallbackRejected,
        Self::AckUnknownInferenceRejected,
        Self::RecoveryErrorRequiresProtectedRetry,
        Self::HistoryUnknownStaysExplicit,
        Self::CompatibilityShimBypassRejected,
        Self::TestOnlyHelperLeakToReleaseRejected,
        Self::ReleaseFeatureReopensLegacySuccessRejected,
        Self::CompileProbeNotRuntimeRejection,
        Self::TraitWrapperLegacySuccessRejected,
        Self::AllFeaturesLegacyEscapeRejected,
        Self::UnguardedReexportRejected,
        Self::ReleaseReachabilityUnified,
        Self::HistoricalMachineArtifactMustNotChange,
        Self::HistoricalTestExpectationNotNormative,
        Self::FrozenContractConflictRegistered,
        Self::RustApiUnfrozenMigrationRecorded,
        Self::BackfitEvidenceRejected,
        Self::StaticClassificationNotRecoveryAuthority,
        Self::LocalClosureNotProductionLinearization,
        Self::ReleaseReadinessRemainsBlocked,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::LegacyV1OpenUnguardedRejected => "EBV-001",
            Self::LegacyV0OpenUnguardedRejected => "EBV-002",
            Self::LegacyEntrySymbolRetiredNotRemoved => "EBV-003",
            Self::LegacyOpenCommittedHeadRejected => "EBV-004",
            Self::LegacyV1GenerationOpenWithoutGuardRejected => "EBV-005",
            Self::LegacyV0SnapshotReadWithoutGuardRejected => "EBV-006",
            Self::LegacyOpenMissingLockObjectRejected => "EBV-007",
            Self::LegacyEntryNoUnlockedFallback => "EBV-008",
            Self::ProtectedRecoveryRequiresReaderGuard => "EBV-009",
            Self::PointerReadBeforeGuardRejected => "EBV-010",
            Self::GenerationOpenBeforeGuardRejected => "EBV-011",
            Self::SnapshotDecodeAfterGuardReleaseRejected => "EBV-012",
            Self::ProtectedObservationBoundaryNotUnified => "EBV-013",
            Self::UnexplainedBootstrapSuccessEntry => "EBV-014",
            Self::BootstrapStoreIdentityInvalid => "EBV-015",
            Self::BootstrapLockIdentityInvalid => "EBV-016",
            Self::ClassifierResultObservationalOnly => "EBV-017",
            Self::ClassifierEmptyNotSafeToInitialize => "EBV-018",
            Self::ClassifierReadyNotRecoveryAuthority => "EBV-019",
            Self::LockAvailableNotWriterAuthority => "EBV-020",
            Self::NoPointerNotNoPriorTransaction => "EBV-021",
            Self::PreparedOnlyNotSafeToRetryEffect => "EBV-022",
            Self::ClassifierToctouRevalidationRequired => "EBV-023",
            Self::ConcurrentInitializationLockObjectSplit => "EBV-024",
            Self::LegacyErrorToEmptyStoreFallbackRejected => "EBV-025",
            Self::LockBusyToNoCommitFallbackRejected => "EBV-026",
            Self::MissingPointerToNotAppliedFallbackRejected => "EBV-027",
            Self::SnapshotCorruptToReplayFallbackRejected => "EBV-028",
            Self::LegacyV0ToV1EmptyHistoryFallbackRejected => "EBV-029",
            Self::AckUnknownInferenceRejected => "EBV-030",
            Self::RecoveryErrorRequiresProtectedRetry => "EBV-031",
            Self::HistoryUnknownStaysExplicit => "EBV-032",
            Self::CompatibilityShimBypassRejected => "EBV-033",
            Self::TestOnlyHelperLeakToReleaseRejected => "EBV-034",
            Self::ReleaseFeatureReopensLegacySuccessRejected => "EBV-035",
            Self::CompileProbeNotRuntimeRejection => "EBV-036",
            Self::TraitWrapperLegacySuccessRejected => "EBV-037",
            Self::AllFeaturesLegacyEscapeRejected => "EBV-038",
            Self::UnguardedReexportRejected => "EBV-039",
            Self::ReleaseReachabilityUnified => "EBV-040",
            Self::HistoricalMachineArtifactMustNotChange => "EBV-041",
            Self::HistoricalTestExpectationNotNormative => "EBV-042",
            Self::FrozenContractConflictRegistered => "EBV-043",
            Self::RustApiUnfrozenMigrationRecorded => "EBV-044",
            Self::BackfitEvidenceRejected => "EBV-045",
            Self::StaticClassificationNotRecoveryAuthority => "EBV-046",
            Self::LocalClosureNotProductionLinearization => "EBV-047",
            Self::ReleaseReadinessRemainsBlocked => "EBV-048",
        }
    }

    /// Documented result of the pre-implementation full-repository prefix audit.
    #[must_use]
    pub const fn prefix_audit_note() -> &'static str {
        "EBV prefix free at P40 start: no EBV- code or bare EBV token existed; EBV-001..048 registered per AF-PHASE-P40-EXECUTION@1 section 11"
    }

    /// The fail-closed code naming a guardless V1 legacy recovery attempt.
    #[must_use]
    pub const fn legacy_v1_rejection_code() -> Self {
        Self::LegacyV1OpenUnguardedRejected
    }

    /// The fail-closed code naming a guardless V0 legacy recovery attempt.
    #[must_use]
    pub const fn legacy_v0_rejection_code() -> Self {
        Self::LegacyV0OpenUnguardedRejected
    }

    /// The rejection code naming the forbidden failed-legacy -> empty-store fallback.
    #[must_use]
    pub const fn empty_store_fallback_code() -> Self {
        Self::LegacyErrorToEmptyStoreFallbackRejected
    }

    /// The non-claim code pinning static classification below recovery authority.
    #[must_use]
    pub const fn static_classification_non_authority_code() -> Self {
        Self::StaticClassificationNotRecoveryAuthority
    }

    /// The governance code keeping release readiness blocked.
    #[must_use]
    pub const fn release_blocked_code() -> Self {
        Self::ReleaseReadinessRemainsBlocked
    }
}

impl fmt::Display for EntryBootstrapViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for EntryBootstrapViolation {}

#[cfg(test)]
mod tests {
    use super::EntryBootstrapViolation as EBV;

    #[test]
    fn ebv_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = EBV::ALL.iter().map(|ebv| ebv.code()).collect();
        assert_eq!(codes.len(), 48);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 48, "EBV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("EBV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }

    #[test]
    fn ebv_family_stays_distinct_from_earlier_families() {
        assert_ne!(EBV::LegacyV1OpenUnguardedRejected.code(), "BOV-002");
        assert_ne!(EBV::LegacyV0OpenUnguardedRejected.code(), "DLV-006");
        assert!(EBV::prefix_audit_note().contains("EBV prefix free"));
    }

    #[test]
    fn rejection_constructors_stay_stable() {
        assert_eq!(EBV::legacy_v1_rejection_code().code(), "EBV-001");
        assert_eq!(EBV::legacy_v0_rejection_code().code(), "EBV-002");
        assert_eq!(EBV::empty_store_fallback_code().code(), "EBV-025");
        assert_eq!(
            EBV::static_classification_non_authority_code().code(),
            "EBV-046"
        );
        assert_eq!(EBV::release_blocked_code().code(), "EBV-048");
    }
}
