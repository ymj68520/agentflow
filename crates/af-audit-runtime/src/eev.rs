//! Evidence-epoch publication diagnostics (EEV-001..056).
//!
//! # Prefix audit
//!
//! The charter proposed this family for the evidence-epoch publication closure.
//! A repository scan found no `EEV-` diagnostic prefix in `crates/`, `docs/`,
//! `tools/` or `spec/` before registration, so the prefix is used as specified.
//! Earlier families (CMV, CPV, MSV, DLV, ...) are not renumbered. These codes
//! name development-acceptance evidence failures. They are not Durable Store
//! errors and are not folded into the DLV vocabulary.
//!
//! A code is emitted only when the publisher, a loader, or a machine validator
//! actually rejects the condition. Local SHA-256 consistency is never reported
//! as an external signature, hostile same-UID protection, or power-loss
//! durability (EEV-054..056).

use std::fmt;

/// Development-acceptance evidence epoch violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum EvidenceEpochViolation {
    // EEV-001..008 launch / assertion identity.
    SchedulingDependentLaunchId = 1,
    GlobalSpawnSequenceInLaunchId = 2,
    DuplicateLogicalLaunchId = 3,
    AssertionMintsLaunch = 4,
    OrphanAssertion = 5,
    AssertionLaunchMismatch = 6,
    PidUsedAsStableIdentity = 7,
    CaseLocalCounterReinitialized = 8,
    // EEV-009..016 evidence generation.
    MissingGenerationId = 9,
    GenerationIdConflict = 10,
    SourceTreeIdentityMissing = 11,
    SourceTreeIdentityMismatch = 12,
    HeadOnlySourceIdentityRejected = 13,
    InputOutputDigestCoupled = 14,
    ValidatedTreatedAsPublished = 15,
    UnnamedLatestConsumed = 16,
    // EEV-017..024 artifact manifest.
    ManifestMissingArtifact = 17,
    ManifestDigestMismatch = 18,
    ManifestExtraArtifact = 19,
    ManifestSchemaInvalid = 20,
    PublishedStatusForged = 21,
    ArtifactReplacedAfterPublish = 22,
    ManifestSelfAuthenticatingOverclaim = 23,
    ReservedArtifactNameRejected = 24,
    // EEV-025..032 mixed generation.
    MixedLedgerSidecar = 25,
    MixedLedgerOracle = 26,
    MixedSidecarGate = 27,
    StaleSidecarReused = 28,
    StaleGateProjection = 29,
    SchemaDowngrade = 30,
    ChangedSourceReusedEvidence = 31,
    ChangedLockfileReusedEvidence = 32,
    // EEV-033..040 partial publication.
    StagingConsumedAsPublished = 33,
    IncompleteManifestConsumed = 34,
    PartialLedgerWithoutSidecar = 35,
    FailureLeftFalsePass = 36,
    ResidualStagingMarkedPublished = 37,
    PublishInterrupted = 38,
    RepublishReusedIdentity = 39,
    MissingActual = 40,
    // EEV-041..048 concurrent regeneration.
    ConcurrentGenerationCollision = 41,
    ConcurrentLedgerOverwrite = 42,
    ConcurrentSidecarOverwrite = 43,
    CrossRunManifestRead = 44,
    SharedPublishIdentity = 45,
    FailedRunPollutedSuccess = 46,
    ConcurrentHistoryBroken = 47,
    CrossGenerationReferenceWithoutContract = 48,
    // EEV-049..053 compatibility / integrity.
    HistoricalArtifactRewrite = 49,
    ProcessLaunchCountInflated = 50,
    SharedExecutionUndisclosed = 51,
    RawOutputDigestMismatch = 52,
    ValidatorSkipped = 53,
    // EEV-054..056 governance / overclaim.
    ExternalAuthenticationOverclaim = 54,
    HostileSameUidOverclaim = 55,
    PowerLossDurabilityOverclaim = 56,
}

const CODES: [&str; 56] = [
    "EEV-001", "EEV-002", "EEV-003", "EEV-004", "EEV-005", "EEV-006", "EEV-007", "EEV-008",
    "EEV-009", "EEV-010", "EEV-011", "EEV-012", "EEV-013", "EEV-014", "EEV-015", "EEV-016",
    "EEV-017", "EEV-018", "EEV-019", "EEV-020", "EEV-021", "EEV-022", "EEV-023", "EEV-024",
    "EEV-025", "EEV-026", "EEV-027", "EEV-028", "EEV-029", "EEV-030", "EEV-031", "EEV-032",
    "EEV-033", "EEV-034", "EEV-035", "EEV-036", "EEV-037", "EEV-038", "EEV-039", "EEV-040",
    "EEV-041", "EEV-042", "EEV-043", "EEV-044", "EEV-045", "EEV-046", "EEV-047", "EEV-048",
    "EEV-049", "EEV-050", "EEV-051", "EEV-052", "EEV-053", "EEV-054", "EEV-055", "EEV-056",
];

impl EvidenceEpochViolation {
    /// Stable machine code `EEV-NNN`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        CODES[(self as u16 as usize) - 1]
    }

    /// Every registered code, in numeric order.
    #[must_use]
    pub const fn all() -> [Self; 56] {
        [
            Self::SchedulingDependentLaunchId,
            Self::GlobalSpawnSequenceInLaunchId,
            Self::DuplicateLogicalLaunchId,
            Self::AssertionMintsLaunch,
            Self::OrphanAssertion,
            Self::AssertionLaunchMismatch,
            Self::PidUsedAsStableIdentity,
            Self::CaseLocalCounterReinitialized,
            Self::MissingGenerationId,
            Self::GenerationIdConflict,
            Self::SourceTreeIdentityMissing,
            Self::SourceTreeIdentityMismatch,
            Self::HeadOnlySourceIdentityRejected,
            Self::InputOutputDigestCoupled,
            Self::ValidatedTreatedAsPublished,
            Self::UnnamedLatestConsumed,
            Self::ManifestMissingArtifact,
            Self::ManifestDigestMismatch,
            Self::ManifestExtraArtifact,
            Self::ManifestSchemaInvalid,
            Self::PublishedStatusForged,
            Self::ArtifactReplacedAfterPublish,
            Self::ManifestSelfAuthenticatingOverclaim,
            Self::ReservedArtifactNameRejected,
            Self::MixedLedgerSidecar,
            Self::MixedLedgerOracle,
            Self::MixedSidecarGate,
            Self::StaleSidecarReused,
            Self::StaleGateProjection,
            Self::SchemaDowngrade,
            Self::ChangedSourceReusedEvidence,
            Self::ChangedLockfileReusedEvidence,
            Self::StagingConsumedAsPublished,
            Self::IncompleteManifestConsumed,
            Self::PartialLedgerWithoutSidecar,
            Self::FailureLeftFalsePass,
            Self::ResidualStagingMarkedPublished,
            Self::PublishInterrupted,
            Self::RepublishReusedIdentity,
            Self::MissingActual,
            Self::ConcurrentGenerationCollision,
            Self::ConcurrentLedgerOverwrite,
            Self::ConcurrentSidecarOverwrite,
            Self::CrossRunManifestRead,
            Self::SharedPublishIdentity,
            Self::FailedRunPollutedSuccess,
            Self::ConcurrentHistoryBroken,
            Self::CrossGenerationReferenceWithoutContract,
            Self::HistoricalArtifactRewrite,
            Self::ProcessLaunchCountInflated,
            Self::SharedExecutionUndisclosed,
            Self::RawOutputDigestMismatch,
            Self::ValidatorSkipped,
            Self::ExternalAuthenticationOverclaim,
            Self::HostileSameUidOverclaim,
            Self::PowerLossDurabilityOverclaim,
        ]
    }
}

impl fmt::Display for EvidenceEpochViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code())
    }
}

/// Publisher or loader rejection. The code is the stable diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceEpochError {
    code: EvidenceEpochViolation,
    detail: String,
}

impl EvidenceEpochError {
    #[must_use]
    pub fn new(code: EvidenceEpochViolation, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    #[must_use]
    pub const fn code(&self) -> EvidenceEpochViolation {
        self.code
    }

    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for EvidenceEpochError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for EvidenceEpochError {}

#[cfg(test)]
mod tests {
    use super::EvidenceEpochViolation;

    #[test]
    fn eev_codes_are_contiguous_and_unique() {
        let all = EvidenceEpochViolation::all();
        assert_eq!(all.len(), 56);
        for (index, code) in all.iter().enumerate() {
            let expected = format!("EEV-{:03}", index + 1);
            assert_eq!(code.code(), expected);
            assert_eq!(*code as u16, u16::try_from(index + 1).expect("code fits"));
        }
    }
}
