//! P32 legacy state and verification diagnostics (LSV-001..040).
//!
//! Additive family: every earlier prefix (AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/
//! ECV/TBV/PAV/PCV/TIV/LIV/OCV) is retained and never renumbered. A full
//! repository audit found no prior `LSV-` use, so the suggested prefix is
//! registered as-is.
//!
//! LSV names the P32 migration conditions: legacy dual-owner protected
//! writes, authoritative protected-fact classification, the unwind
//! evidence boundary, recovery/idempotency, historical compatibility and
//! durable-admission governance. The ownership and classification codes
//! (LSV-001/013/014) are emitted by real runtime rejection paths; the
//! remaining codes are asserted by the 24th gate against real types and
//! constants rather than existing only in draft prose.
//!
//! Ranges:
//! - LSV-001..012: legacy API / state ownership;
//! - LSV-013..020: protected fact classification;
//! - LSV-021..027: panic/unwind model;
//! - LSV-028..033: recovery / idempotency;
//! - LSV-034..037: historical compatibility;
//! - LSV-038..040: durable admission / governance.

use std::fmt;

/// P32 legacy-state and verification errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacyStateViolation {
    // LSV-001..012: legacy API / state ownership.
    /// LSV-001: a protected write was attempted through the historical
    /// two-`&mut` entry instead of the single aggregate owner.
    LegacyDualOwnerProtectedWriteRejected,
    /// LSV-002: a caller tried to split the aggregate and republish parts.
    AggregateSplitRepublishRejected,
    /// LSV-003: the legacy correction entry was reached off the aggregate.
    LegacyCorrectionOffAggregateRejected,
    /// LSV-004: the legacy pre-action entry was reached off the aggregate.
    LegacyPreActionOffAggregateRejected,
    /// LSV-005: a migration result was forged without an aggregate commit.
    ForgedMigrationResult,
    /// LSV-006: a protected entry point has no single controlling owner.
    ProtectedEntryWithoutOwner,
    /// LSV-007: two formal owners were substituted in sequence.
    SequentialTwoOwnerSubstitution,
    /// LSV-008: a non-aggregate holder attempted a protected append.
    NonAggregateProtectedAppend,
    /// LSV-009: the permit consumption index was edited outside the owner.
    ExternalPermitIndexMutation,
    /// LSV-010: an aggregate was rebuilt from independently supplied parts.
    AggregateRebuiltFromParts,
    /// LSV-011: a legacy symbol was used for a protected write after migration.
    PostMigrationLegacyProtectedUse,
    /// LSV-012: the single-publication boundary was violated.
    SinglePublicationBoundaryViolation,
    // LSV-013..020: protected fact classification.
    /// LSV-013: a fact could not be classified and fell back to UNKNOWN.
    ProtectedFactUnknownClassification,
    /// LSV-014: an UNKNOWN-classified fact was asked to witness.
    UnknownFactWitnessRejected,
    /// LSV-015: a general fact carried protected metadata.
    GeneralFactWithProtectedMetadata,
    /// LSV-016: a protected fact was presented as general.
    ProtectedFactMasqueradesGeneral,
    /// LSV-017: the authoritative protection class field was missing.
    MissingProtectionClass,
    /// LSV-018: a fact and its record category contradicted each other.
    FactCategoryContradiction,
    /// LSV-019: a class metadata commit was split from its fact commit.
    ProtectionClassSplitCommit,
    /// LSV-020: all auxiliary indexes were lost and classification failed closed.
    TripleMetadataLossFailClosed,
    // LSV-021..027: panic / unwind model.
    /// LSV-021: unwind safety is only modeled for the aggregate pre-swap path.
    PrePublicationUnwindModelOnly,
    /// LSV-022: a panic was claimed equivalent to a process abort.
    PanicConfusedWithProcessAbort,
    /// LSV-023: process-abort atomicity was claimed without evidence.
    ProcessAbortAtomicityUnverified,
    /// LSV-024: real crash durability was claimed from an in-process unwind.
    RealCrashDurabilityUnverified,
    /// LSV-025: a `Drop` impl introduced a panic risk after publication.
    PostPublicationDropPanicRisk,
    /// LSV-026: an unwind test used an uncontrolled fault.
    UncontrolledUnwindFault,
    /// LSV-027: filesystem recovery was claimed without a backend.
    FilesystemRecoveryUnverified,
    // LSV-028..033: recovery / idempotency.
    /// LSV-028: an ACK-loss outcome was misclassified as NOT_APPLIED.
    AckLostMisclassified,
    /// LSV-029: an UNKNOWN provider outcome was auto-retried.
    UnknownProviderAutoRetry,
    /// LSV-030: a recovery index was missing for a committed fact.
    RecoveryIndexMissing,
    /// LSV-031: a volatile loss was presented as durable recovery.
    VolatileLossAsDurable,
    /// LSV-032: an idempotent redelivery produced a second protected fact.
    RedeliveryCreatedSecondFact,
    /// LSV-033: a recovery lineage plane was silently rebuilt.
    LineagePlaneSilentlyRebuilt,
    // LSV-034..037: historical compatibility.
    /// LSV-034: a frozen historical artifact would be changed by the migration.
    HistoricalArtifactMutationRejected,
    /// LSV-035: a Rust symbol was incorrectly treated as a frozen contract.
    SymbolTreatedAsFrozenContract,
    /// LSV-036: a historical runtime case was relabeled to change its type.
    RuntimeCaseRelabelRejected,
    /// LSV-037: a non-frozen internal API was frozen without a normative source.
    ApiFrozenWithoutNormativeSource,
    // LSV-038..040: durable admission / governance.
    /// LSV-038: an in-memory result was promoted to a durable approval.
    InMemoryPromotedToDurableApproval,
    /// LSV-039: a durable backend was approved without separate authorization.
    DurableBackendApprovedWithoutAuthorization,
    /// LSV-040: the release gate was opened while blockers remain.
    ReleaseReadinessIncorrectlyOpened,
}

impl LegacyStateViolation {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::LegacyDualOwnerProtectedWriteRejected => "LSV-001",
            Self::AggregateSplitRepublishRejected => "LSV-002",
            Self::LegacyCorrectionOffAggregateRejected => "LSV-003",
            Self::LegacyPreActionOffAggregateRejected => "LSV-004",
            Self::ForgedMigrationResult => "LSV-005",
            Self::ProtectedEntryWithoutOwner => "LSV-006",
            Self::SequentialTwoOwnerSubstitution => "LSV-007",
            Self::NonAggregateProtectedAppend => "LSV-008",
            Self::ExternalPermitIndexMutation => "LSV-009",
            Self::AggregateRebuiltFromParts => "LSV-010",
            Self::PostMigrationLegacyProtectedUse => "LSV-011",
            Self::SinglePublicationBoundaryViolation => "LSV-012",
            Self::ProtectedFactUnknownClassification => "LSV-013",
            Self::UnknownFactWitnessRejected => "LSV-014",
            Self::GeneralFactWithProtectedMetadata => "LSV-015",
            Self::ProtectedFactMasqueradesGeneral => "LSV-016",
            Self::MissingProtectionClass => "LSV-017",
            Self::FactCategoryContradiction => "LSV-018",
            Self::ProtectionClassSplitCommit => "LSV-019",
            Self::TripleMetadataLossFailClosed => "LSV-020",
            Self::PrePublicationUnwindModelOnly => "LSV-021",
            Self::PanicConfusedWithProcessAbort => "LSV-022",
            Self::ProcessAbortAtomicityUnverified => "LSV-023",
            Self::RealCrashDurabilityUnverified => "LSV-024",
            Self::PostPublicationDropPanicRisk => "LSV-025",
            Self::UncontrolledUnwindFault => "LSV-026",
            Self::FilesystemRecoveryUnverified => "LSV-027",
            Self::AckLostMisclassified => "LSV-028",
            Self::UnknownProviderAutoRetry => "LSV-029",
            Self::RecoveryIndexMissing => "LSV-030",
            Self::VolatileLossAsDurable => "LSV-031",
            Self::RedeliveryCreatedSecondFact => "LSV-032",
            Self::LineagePlaneSilentlyRebuilt => "LSV-033",
            Self::HistoricalArtifactMutationRejected => "LSV-034",
            Self::SymbolTreatedAsFrozenContract => "LSV-035",
            Self::RuntimeCaseRelabelRejected => "LSV-036",
            Self::ApiFrozenWithoutNormativeSource => "LSV-037",
            Self::InMemoryPromotedToDurableApproval => "LSV-038",
            Self::DurableBackendApprovedWithoutAuthorization => "LSV-039",
            Self::ReleaseReadinessIncorrectlyOpened => "LSV-040",
        }
    }

    /// Snake-case machine kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::LegacyDualOwnerProtectedWriteRejected => {
                "legacy_dual_owner_protected_write_rejected"
            }
            Self::AggregateSplitRepublishRejected => "aggregate_split_republish_rejected",
            Self::LegacyCorrectionOffAggregateRejected => {
                "legacy_correction_off_aggregate_rejected"
            }
            Self::LegacyPreActionOffAggregateRejected => "legacy_pre_action_off_aggregate_rejected",
            Self::ForgedMigrationResult => "forged_migration_result",
            Self::ProtectedEntryWithoutOwner => "protected_entry_without_owner",
            Self::SequentialTwoOwnerSubstitution => "sequential_two_owner_substitution",
            Self::NonAggregateProtectedAppend => "non_aggregate_protected_append",
            Self::ExternalPermitIndexMutation => "external_permit_index_mutation",
            Self::AggregateRebuiltFromParts => "aggregate_rebuilt_from_parts",
            Self::PostMigrationLegacyProtectedUse => "post_migration_legacy_protected_use",
            Self::SinglePublicationBoundaryViolation => "single_publication_boundary_violation",
            Self::ProtectedFactUnknownClassification => "protected_fact_unknown_classification",
            Self::UnknownFactWitnessRejected => "unknown_fact_witness_rejected",
            Self::GeneralFactWithProtectedMetadata => "general_fact_with_protected_metadata",
            Self::ProtectedFactMasqueradesGeneral => "protected_fact_masquerades_general",
            Self::MissingProtectionClass => "missing_protection_class",
            Self::FactCategoryContradiction => "fact_category_contradiction",
            Self::ProtectionClassSplitCommit => "protection_class_split_commit",
            Self::TripleMetadataLossFailClosed => "triple_metadata_loss_fail_closed",
            Self::PrePublicationUnwindModelOnly => "pre_publication_unwind_model_only",
            Self::PanicConfusedWithProcessAbort => "panic_confused_with_process_abort",
            Self::ProcessAbortAtomicityUnverified => "process_abort_atomicity_unverified",
            Self::RealCrashDurabilityUnverified => "real_crash_durability_unverified",
            Self::PostPublicationDropPanicRisk => "post_publication_drop_panic_risk",
            Self::UncontrolledUnwindFault => "uncontrolled_unwind_fault",
            Self::FilesystemRecoveryUnverified => "filesystem_recovery_unverified",
            Self::AckLostMisclassified => "ack_lost_misclassified",
            Self::UnknownProviderAutoRetry => "unknown_provider_auto_retry",
            Self::RecoveryIndexMissing => "recovery_index_missing",
            Self::VolatileLossAsDurable => "volatile_loss_as_durable",
            Self::RedeliveryCreatedSecondFact => "redelivery_created_second_fact",
            Self::LineagePlaneSilentlyRebuilt => "lineage_plane_silently_rebuilt",
            Self::HistoricalArtifactMutationRejected => "historical_artifact_mutation_rejected",
            Self::SymbolTreatedAsFrozenContract => "symbol_treated_as_frozen_contract",
            Self::RuntimeCaseRelabelRejected => "runtime_case_relabel_rejected",
            Self::ApiFrozenWithoutNormativeSource => "api_frozen_without_normative_source",
            Self::InMemoryPromotedToDurableApproval => "in_memory_promoted_to_durable_approval",
            Self::DurableBackendApprovedWithoutAuthorization => {
                "durable_backend_approved_without_authorization"
            }
            Self::ReleaseReadinessIncorrectlyOpened => "release_readiness_incorrectly_opened",
        }
    }
}

impl fmt::Display for LegacyStateViolation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code(), self.kind())
    }
}

impl std::error::Error for LegacyStateViolation {}
