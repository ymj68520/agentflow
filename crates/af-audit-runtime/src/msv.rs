//! P44 release mutation surface diagnostics (MSV-001..056).
//!
//! # Prefix audit (AF-PHASE-P44-EXECUTION@1 §12)
//!
//! Before registration the whole repository was scanned for the proposed
//! prefix. The bare token `MSV-` and the name `MutationSurfaceViolation`
//! appeared nowhere in `crates/`, `docs/`, `tools/` or `spec/` (only the
//! unrelated substring `MSVC` in older toolchain reports), so the spec-
//! proposed prefix is used without substitution. All earlier families
//! (GNV/GHV/EBV/BOV/RQV/HRV/DTI/KLV/DLV/LCR/GAV/...) are retained and never
//! renumbered.
//!
//! An MSV code names a condition of the P44 *mutation surface* boundary:
//! persistent store-file creation, replacement or deletion must flow through
//! an authority-classified release entry, historical fixture writers must be
//! confined to the unpublishable testkit rather than the release library,
//! and valid snapshot bytes must never be mistaken for genesis or write
//! authority.
//!
//! Compile-time-removed entry points (the two fixture constructors) need no
//! runtime emission: their isolation is proven by own-span external
//! compilation diagnostics (E0599/E0624/E0433) in the P44 reachability
//! harness. MSV variants classify runtime rejections, validator verdicts and
//! governance non-claims, and never upgrade cooperative local checks into
//! hostile same-UID isolation, production authority or power-loss durability
//! (MSV-054..056 name those limits).
//!
//! Ranges (AF-PHASE-P44-EXECUTION@1 §12.1):
//! - MSV-001..008: fixture release exposure;
//! - MSV-009..016: unauthorized snapshot / pointer;
//! - MSV-017..024: mutation authority classification;
//! - MSV-025..032: store provenance / identity;
//! - MSV-033..040: cleanup / reclamation;
//! - MSV-041..048: cargo feature / API reachability;
//! - MSV-049..053: evidence / compatibility;
//! - MSV-054..056: governance / overclaim.

use std::fmt;

/// P44 release mutation surface violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MutationSurfaceViolation {
    // MSV-001..008 fixture release exposure.
    /// MSV-001: the P43 V0 fixture writer was release-reachable by naming alone (closed in P44).
    V0FixtureWriterWasReleaseReachable,
    /// MSV-002: the P43 V1 fixture writer was release-reachable by naming alone (closed in P44).
    V1FixtureWriterWasReleaseReachable,
    /// MSV-003: a TEST_ONLY/fixture/internal name or doc label is not access control.
    TestOnlyNamingIsNotAccessControl,
    /// MSV-004: the fixture writer is confined to the unpublishable testkit crate.
    FixtureWriterMovedToUnpublishableTestkit,
    /// MSV-005: no testkit symbol is re-exported through the release library.
    FixtureWriterNotReexported,
    /// MSV-006: the testkit is not resolvable as an external registry dependency.
    TestkitNotARegistryDependency,
    /// MSV-007: the runtime references the testkit only as a dev-dependency.
    DevDependencyOnlyTestkitReference,
    /// MSV-008: the public legacy frame encoders are pure, non-mutating byte constructors.
    LegacyFrameEncoderIsPureNonMutating,
    // MSV-009..016 unauthorized snapshot / pointer.
    /// MSV-009: a direct snapshot publication was attempted outside the commit contract.
    DirectSnapshotPublicationRejected,
    /// MSV-010: a direct commit-pointer replacement outside the commit contract was rejected.
    DirectPointerReplacementRejected,
    /// MSV-011: a generation file publication without store authority was rejected.
    UnauthorizedGenerationPublication,
    /// MSV-012: replacement of the generation-1 genesis proof was rejected.
    GenesisProofReplacementRejected,
    /// MSV-013: a direct V0 frame write bypassing the retired V0 entry was rejected.
    DirectV0FrameWriteRejected,
    /// MSV-014: a direct V1 frame write bypassing the authority entry was rejected.
    DirectV1FrameWriteRejected,
    /// MSV-015: no pointer may move without a matching protected transaction.
    PointerWithoutTransactionRejected,
    /// MSV-016: overwriting an existing generation outside the CAS contract was rejected.
    GenerationOverwriteRejected,
    // MSV-017..024 mutation authority classification.
    /// MSV-017: a release-reachable persistent mutator lacks an authority class.
    UnclassifiedMutationEntryPresent,
    /// MSV-018: the mutation request carried no recognized authority classification.
    MutationWithoutAuthorityClass,
    /// MSV-019: an owner marker proves run ownership, never commit or GC authority.
    OwnerMarkerIsNotCommitAuthority,
    /// MSV-020: cleanup qualification cannot replace commit or maintenance authority.
    CleanupIsNotCommitAuthority,
    /// MSV-021: a kernel lock guard proves cooperative exclusivity, not mutation authority.
    GuardIsNotMutationAuthority,
    /// MSV-022: an observational verdict cannot authorize a persistent mutation.
    ObservationIsNotMutationAuthority,
    /// MSV-023: valid encoded bytes and correct digests are not write authority.
    ValidBytesAreNotAuthority,
    /// MSV-024: every rejected mutation must account for its (zero) protected side effects.
    SideEffectAccountingRequired,
    // MSV-025..032 store provenance / identity.
    /// MSV-025: a historical fixture cannot be promoted into a verified genesis.
    FixtureCannotBecomeGenesis,
    /// MSV-026: a historical fixture cannot mint a sealed local store authority.
    FixtureCannotMintStoreAuthority,
    /// MSV-027: a mutation against a foreign store identity was rejected.
    ForeignStoreIdentityRejected,
    /// MSV-028: a lock identity/inode mismatch against the binding was rejected.
    LockIdentityMismatchRejected,
    /// MSV-029: a stale disk head against the authoritative pointer was rejected.
    StaleDiskHeadRejected,
    /// MSV-030: a SHA-256 snapshot digest is integrity, not source authentication.
    SnapshotDigestIsNotAuthentication,
    /// MSV-031: a legacy format is never implicitly migrated into genesis lineage.
    LegacyFormatNoImplicitMigration,
    /// MSV-032: every persisted store must carry an explicit provenance classification.
    ProvenanceClassificationRequired,
    // MSV-033..040 cleanup / reclamation.
    /// MSV-033: owned cleanup preserves the generation-1 genesis proof on V1 stores.
    CleanupGenesisProofPreserved,
    /// MSV-034: owned cleanup preserves the current pointer-referenced head on V1 stores.
    CleanupCurrentHeadPreserved,
    /// MSV-035: files of unknown ownership are preserved, never broadly deleted.
    UnknownOwnerFilePreserved,
    /// MSV-036: files owned by another run namespace are preserved.
    ForeignRunFilePreserved,
    /// MSV-037: a symlink escaping the sandbox at cleanup was rejected fail-closed.
    SymlinkEscapeCleanupRejected,
    /// MSV-038: repeating cleanup never widens the removable file set.
    RepeatedCleanupNoScopeExpansion,
    /// MSV-039: protected history reclamation is exclusive to the maintenance engine.
    ReclamationOnlyViaMaintenanceEngine,
    /// MSV-040: a reader-pinned generation is not reclaimed.
    ReaderPinnedGenerationPreserved,
    // MSV-041..048 cargo feature / API reachability.
    /// MSV-041: --all-features cannot reopen a fixture writer on the release library.
    AllFeaturesNoFixtureEscape,
    /// MSV-042: the release profile cannot reopen a fixture writer on the release library.
    ReleaseProfileNoFixtureEscape,
    /// MSV-043: no feature-gated fixture writer exists on the release library.
    NoFeatureGatedFixtureWriter,
    /// MSV-044: no test helper escapes through a public re-export chain.
    ReexportedTestHelperAbsent,
    /// MSV-045: a crate-private write primitive cannot be named externally.
    PrivatePrimitiveNotNameable,
    /// MSV-046: retired legacy entries stay nameable for compatibility but fail closed at runtime.
    LegacyEntryNameableButRuntimeClosed,
    /// MSV-047: external negative compilation carries its own target diagnostic.
    ExternalNegativeCompilationVerified,
    /// MSV-048: legitimate public APIs still compile for an ordinary release dependent.
    ExternalPositiveApiStillCompiles,
    // MSV-049..053 evidence / compatibility.
    /// MSV-049: historical V0 fixtures stay reproducible inside the isolated test boundary.
    HistoricalV0ReproducibilityPreserved,
    /// MSV-050: historical V1 fixtures stay reproducible inside the isolated test boundary.
    HistoricalV1ReproducibilityPreserved,
    /// MSV-051: a RUNTIME rejection needs real execution evidence, not a registry constant.
    RuntimeRejectionNeedsExecutionEvidence,
    /// MSV-052: a COMPILE rejection needs an own-span diagnostic, not sibling pollution.
    CompileRejectionNeedsOwnSpan,
    /// MSV-053: a RUNTIME_PROCESS verdict needs an independent child process.
    ProcessCaseNeedsChildEvidence,
    // MSV-054..056 governance / overclaim.
    /// MSV-054: hostile same-UID full-file replacement protection remains unverified.
    HostileSameUidProtectionUnverified,
    /// MSV-055: local provenance is not a production durable authority; release stays blocked.
    ProductionAuthorityOverclaimBlocked,
    /// MSV-056: local checks are not power-loss/host-crash durability evidence.
    PowerLossDurabilityOverclaimBlocked,
}

impl MutationSurfaceViolation {
    /// Every variant in declaration order (MSV-001..056).
    pub const ALL: [Self; 56] = [
        Self::V0FixtureWriterWasReleaseReachable,
        Self::V1FixtureWriterWasReleaseReachable,
        Self::TestOnlyNamingIsNotAccessControl,
        Self::FixtureWriterMovedToUnpublishableTestkit,
        Self::FixtureWriterNotReexported,
        Self::TestkitNotARegistryDependency,
        Self::DevDependencyOnlyTestkitReference,
        Self::LegacyFrameEncoderIsPureNonMutating,
        Self::DirectSnapshotPublicationRejected,
        Self::DirectPointerReplacementRejected,
        Self::UnauthorizedGenerationPublication,
        Self::GenesisProofReplacementRejected,
        Self::DirectV0FrameWriteRejected,
        Self::DirectV1FrameWriteRejected,
        Self::PointerWithoutTransactionRejected,
        Self::GenerationOverwriteRejected,
        Self::UnclassifiedMutationEntryPresent,
        Self::MutationWithoutAuthorityClass,
        Self::OwnerMarkerIsNotCommitAuthority,
        Self::CleanupIsNotCommitAuthority,
        Self::GuardIsNotMutationAuthority,
        Self::ObservationIsNotMutationAuthority,
        Self::ValidBytesAreNotAuthority,
        Self::SideEffectAccountingRequired,
        Self::FixtureCannotBecomeGenesis,
        Self::FixtureCannotMintStoreAuthority,
        Self::ForeignStoreIdentityRejected,
        Self::LockIdentityMismatchRejected,
        Self::StaleDiskHeadRejected,
        Self::SnapshotDigestIsNotAuthentication,
        Self::LegacyFormatNoImplicitMigration,
        Self::ProvenanceClassificationRequired,
        Self::CleanupGenesisProofPreserved,
        Self::CleanupCurrentHeadPreserved,
        Self::UnknownOwnerFilePreserved,
        Self::ForeignRunFilePreserved,
        Self::SymlinkEscapeCleanupRejected,
        Self::RepeatedCleanupNoScopeExpansion,
        Self::ReclamationOnlyViaMaintenanceEngine,
        Self::ReaderPinnedGenerationPreserved,
        Self::AllFeaturesNoFixtureEscape,
        Self::ReleaseProfileNoFixtureEscape,
        Self::NoFeatureGatedFixtureWriter,
        Self::ReexportedTestHelperAbsent,
        Self::PrivatePrimitiveNotNameable,
        Self::LegacyEntryNameableButRuntimeClosed,
        Self::ExternalNegativeCompilationVerified,
        Self::ExternalPositiveApiStillCompiles,
        Self::HistoricalV0ReproducibilityPreserved,
        Self::HistoricalV1ReproducibilityPreserved,
        Self::RuntimeRejectionNeedsExecutionEvidence,
        Self::CompileRejectionNeedsOwnSpan,
        Self::ProcessCaseNeedsChildEvidence,
        Self::HostileSameUidProtectionUnverified,
        Self::ProductionAuthorityOverclaimBlocked,
        Self::PowerLossDurabilityOverclaimBlocked,
    ];

    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::V0FixtureWriterWasReleaseReachable => "MSV-001",
            Self::V1FixtureWriterWasReleaseReachable => "MSV-002",
            Self::TestOnlyNamingIsNotAccessControl => "MSV-003",
            Self::FixtureWriterMovedToUnpublishableTestkit => "MSV-004",
            Self::FixtureWriterNotReexported => "MSV-005",
            Self::TestkitNotARegistryDependency => "MSV-006",
            Self::DevDependencyOnlyTestkitReference => "MSV-007",
            Self::LegacyFrameEncoderIsPureNonMutating => "MSV-008",
            Self::DirectSnapshotPublicationRejected => "MSV-009",
            Self::DirectPointerReplacementRejected => "MSV-010",
            Self::UnauthorizedGenerationPublication => "MSV-011",
            Self::GenesisProofReplacementRejected => "MSV-012",
            Self::DirectV0FrameWriteRejected => "MSV-013",
            Self::DirectV1FrameWriteRejected => "MSV-014",
            Self::PointerWithoutTransactionRejected => "MSV-015",
            Self::GenerationOverwriteRejected => "MSV-016",
            Self::UnclassifiedMutationEntryPresent => "MSV-017",
            Self::MutationWithoutAuthorityClass => "MSV-018",
            Self::OwnerMarkerIsNotCommitAuthority => "MSV-019",
            Self::CleanupIsNotCommitAuthority => "MSV-020",
            Self::GuardIsNotMutationAuthority => "MSV-021",
            Self::ObservationIsNotMutationAuthority => "MSV-022",
            Self::ValidBytesAreNotAuthority => "MSV-023",
            Self::SideEffectAccountingRequired => "MSV-024",
            Self::FixtureCannotBecomeGenesis => "MSV-025",
            Self::FixtureCannotMintStoreAuthority => "MSV-026",
            Self::ForeignStoreIdentityRejected => "MSV-027",
            Self::LockIdentityMismatchRejected => "MSV-028",
            Self::StaleDiskHeadRejected => "MSV-029",
            Self::SnapshotDigestIsNotAuthentication => "MSV-030",
            Self::LegacyFormatNoImplicitMigration => "MSV-031",
            Self::ProvenanceClassificationRequired => "MSV-032",
            Self::CleanupGenesisProofPreserved => "MSV-033",
            Self::CleanupCurrentHeadPreserved => "MSV-034",
            Self::UnknownOwnerFilePreserved => "MSV-035",
            Self::ForeignRunFilePreserved => "MSV-036",
            Self::SymlinkEscapeCleanupRejected => "MSV-037",
            Self::RepeatedCleanupNoScopeExpansion => "MSV-038",
            Self::ReclamationOnlyViaMaintenanceEngine => "MSV-039",
            Self::ReaderPinnedGenerationPreserved => "MSV-040",
            Self::AllFeaturesNoFixtureEscape => "MSV-041",
            Self::ReleaseProfileNoFixtureEscape => "MSV-042",
            Self::NoFeatureGatedFixtureWriter => "MSV-043",
            Self::ReexportedTestHelperAbsent => "MSV-044",
            Self::PrivatePrimitiveNotNameable => "MSV-045",
            Self::LegacyEntryNameableButRuntimeClosed => "MSV-046",
            Self::ExternalNegativeCompilationVerified => "MSV-047",
            Self::ExternalPositiveApiStillCompiles => "MSV-048",
            Self::HistoricalV0ReproducibilityPreserved => "MSV-049",
            Self::HistoricalV1ReproducibilityPreserved => "MSV-050",
            Self::RuntimeRejectionNeedsExecutionEvidence => "MSV-051",
            Self::CompileRejectionNeedsOwnSpan => "MSV-052",
            Self::ProcessCaseNeedsChildEvidence => "MSV-053",
            Self::HostileSameUidProtectionUnverified => "MSV-054",
            Self::ProductionAuthorityOverclaimBlocked => "MSV-055",
            Self::PowerLossDurabilityOverclaimBlocked => "MSV-056",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::V0FixtureWriterWasReleaseReachable => "v0_fixture_writer_was_release_reachable",
            Self::V1FixtureWriterWasReleaseReachable => "v1_fixture_writer_was_release_reachable",
            Self::TestOnlyNamingIsNotAccessControl => "test_only_naming_is_not_access_control",
            Self::FixtureWriterMovedToUnpublishableTestkit => {
                "fixture_writer_moved_to_unpublishable_testkit"
            }
            Self::FixtureWriterNotReexported => "fixture_writer_not_reexported",
            Self::TestkitNotARegistryDependency => "testkit_not_a_registry_dependency",
            Self::DevDependencyOnlyTestkitReference => "dev_dependency_only_testkit_reference",
            Self::LegacyFrameEncoderIsPureNonMutating => {
                "legacy_frame_encoder_is_pure_non_mutating"
            }
            Self::DirectSnapshotPublicationRejected => "direct_snapshot_publication_rejected",
            Self::DirectPointerReplacementRejected => "direct_pointer_replacement_rejected",
            Self::UnauthorizedGenerationPublication => "unauthorized_generation_publication",
            Self::GenesisProofReplacementRejected => "genesis_proof_replacement_rejected",
            Self::DirectV0FrameWriteRejected => "direct_v0_frame_write_rejected",
            Self::DirectV1FrameWriteRejected => "direct_v1_frame_write_rejected",
            Self::PointerWithoutTransactionRejected => "pointer_without_transaction_rejected",
            Self::GenerationOverwriteRejected => "generation_overwrite_rejected",
            Self::UnclassifiedMutationEntryPresent => "unclassified_mutation_entry_present",
            Self::MutationWithoutAuthorityClass => "mutation_without_authority_class",
            Self::OwnerMarkerIsNotCommitAuthority => "owner_marker_is_not_commit_authority",
            Self::CleanupIsNotCommitAuthority => "cleanup_is_not_commit_authority",
            Self::GuardIsNotMutationAuthority => "guard_is_not_mutation_authority",
            Self::ObservationIsNotMutationAuthority => "observation_is_not_mutation_authority",
            Self::ValidBytesAreNotAuthority => "valid_bytes_are_not_authority",
            Self::SideEffectAccountingRequired => "side_effect_accounting_required",
            Self::FixtureCannotBecomeGenesis => "fixture_cannot_become_genesis",
            Self::FixtureCannotMintStoreAuthority => "fixture_cannot_mint_store_authority",
            Self::ForeignStoreIdentityRejected => "foreign_store_identity_rejected",
            Self::LockIdentityMismatchRejected => "lock_identity_mismatch_rejected",
            Self::StaleDiskHeadRejected => "stale_disk_head_rejected",
            Self::SnapshotDigestIsNotAuthentication => "snapshot_digest_is_not_authentication",
            Self::LegacyFormatNoImplicitMigration => "legacy_format_no_implicit_migration",
            Self::ProvenanceClassificationRequired => "provenance_classification_required",
            Self::CleanupGenesisProofPreserved => "cleanup_genesis_proof_preserved",
            Self::CleanupCurrentHeadPreserved => "cleanup_current_head_preserved",
            Self::UnknownOwnerFilePreserved => "unknown_owner_file_preserved",
            Self::ForeignRunFilePreserved => "foreign_run_file_preserved",
            Self::SymlinkEscapeCleanupRejected => "symlink_escape_cleanup_rejected",
            Self::RepeatedCleanupNoScopeExpansion => "repeated_cleanup_no_scope_expansion",
            Self::ReclamationOnlyViaMaintenanceEngine => "reclamation_only_via_maintenance_engine",
            Self::ReaderPinnedGenerationPreserved => "reader_pinned_generation_preserved",
            Self::AllFeaturesNoFixtureEscape => "all_features_no_fixture_escape",
            Self::ReleaseProfileNoFixtureEscape => "release_profile_no_fixture_escape",
            Self::NoFeatureGatedFixtureWriter => "no_feature_gated_fixture_writer",
            Self::ReexportedTestHelperAbsent => "reexported_test_helper_absent",
            Self::PrivatePrimitiveNotNameable => "private_primitive_not_nameable",
            Self::LegacyEntryNameableButRuntimeClosed => "legacy_entry_nameable_but_runtime_closed",
            Self::ExternalNegativeCompilationVerified => "external_negative_compilation_verified",
            Self::ExternalPositiveApiStillCompiles => "external_positive_api_still_compiles",
            Self::HistoricalV0ReproducibilityPreserved => "historical_v0_reproducibility_preserved",
            Self::HistoricalV1ReproducibilityPreserved => "historical_v1_reproducibility_preserved",
            Self::RuntimeRejectionNeedsExecutionEvidence => {
                "runtime_rejection_needs_execution_evidence"
            }
            Self::CompileRejectionNeedsOwnSpan => "compile_rejection_needs_own_span",
            Self::ProcessCaseNeedsChildEvidence => "process_case_needs_child_evidence",
            Self::HostileSameUidProtectionUnverified => "hostile_same_uid_protection_unverified",
            Self::ProductionAuthorityOverclaimBlocked => "production_authority_overclaim_blocked",
            Self::PowerLossDurabilityOverclaimBlocked => "power_loss_durability_overclaim_blocked",
        }
    }

    /// Documented result of the pre-implementation full-repository prefix audit.
    #[must_use]
    pub const fn prefix_audit_note() -> &'static str {
        "MSV prefix free at P44 start: no MSV- code or MutationSurfaceViolation existed across the prior diagnostic families; MSV-001..056 registered per AF-PHASE-P44-EXECUTION@1 section 12"
    }

    /// The governance code that keeps release readiness blocked.
    #[must_use]
    pub const fn release_blocked_code() -> Self {
        Self::ProductionAuthorityOverclaimBlocked
    }

    /// The code naming the doc-label-only exposure that P44 closes.
    #[must_use]
    pub const fn naming_not_access_control_code() -> Self {
        Self::TestOnlyNamingIsNotAccessControl
    }

    /// The code naming cleanup preservation of the permanent genesis proof.
    #[must_use]
    pub const fn cleanup_genesis_preserved_code() -> Self {
        Self::CleanupGenesisProofPreserved
    }
}

impl fmt::Display for MutationSurfaceViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for MutationSurfaceViolation {}

#[cfg(test)]
mod tests {
    use super::MutationSurfaceViolation as MSV;

    #[test]
    fn msv_codes_are_contiguous_and_unique() {
        let mut codes: Vec<&str> = MSV::ALL.iter().map(|msv| msv.code()).collect();
        assert_eq!(codes.len(), 56);
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        assert_eq!(unique.len(), 56, "MSV codes must be unique");
        codes.sort_unstable();
        for (index, code) in codes.iter().enumerate() {
            let expected = format!("MSV-{:03}", index + 1);
            assert_eq!(code, &expected);
        }
    }

    #[test]
    fn msv_family_stays_distinct_from_earlier_families() {
        assert_ne!(MSV::TestOnlyNamingIsNotAccessControl.code(), "GAV-003");
        assert_ne!(MSV::CleanupGenesisProofPreserved.code(), "GAV-026");
        assert!(MSV::prefix_audit_note().contains("MSV prefix free"));
    }

    #[test]
    fn rejection_constructors_stay_stable() {
        assert_eq!(MSV::naming_not_access_control_code().code(), "MSV-003");
        assert_eq!(MSV::cleanup_genesis_preserved_code().code(), "MSV-033");
        assert_eq!(MSV::release_blocked_code().code(), "MSV-055");
    }
}
