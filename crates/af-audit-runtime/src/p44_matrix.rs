//! P44 release mutation surface matrix: 56 fault rows and 32 threat rows
//! (AF-PHASE-P44-EXECUTION@1 §13).
//!
//! Fault rows are derived 1:1 from the contiguous MSV registry so the matrix
//! cannot silently drift from the diagnostic family: every MSV code names a
//! mutation-entry boundary, the authority class that guards it, the runtime
//! or compile test that reaches it, the evidence level and any residual
//! blocker. Compile-time-removed entry points carry `compile_test` evidence
//! (own-span external diagnostics) rather than a runtime test, because a
//! method that no longer exists cannot emit a runtime diagnostic. Threat rows
//! map the §13.2 surface onto diagnostics and real tests. Governance rows stay
//! non-claims: hostile same-UID isolation, production durable authority and
//! power-loss durability remain blocked or unverified.

use crate::msv::MutationSurfaceViolation as MSV;

const STRUCTURAL: &str = "STRUCTURAL_VERIFIED";
const COMPILE_REACH: &str = "EXTERNAL_COMPILE_REACHABILITY_VERIFIED";
const COMPILE_ISOLATION: &str = "EXTERNAL_COMPILE_ISOLATION_VERIFIED";
const RUNTIME_REJECTION: &str = "LOCAL_RUNTIME_MUTATION_REJECTION_VERIFIED";
const FIXTURE_REPRO: &str = "LOCAL_FIXTURE_REPRODUCIBILITY_VERIFIED";
const GC_SAFE: &str = "LOCAL_GC_CLEANUP_BOUNDARY_VERIFIED";
const PROVENANCE: &str = "LOCAL_STORE_PROVENANCE_CLASSIFICATION_VERIFIED";
const PROCESS: &str = "LOCAL_CROSS_PROCESS_MUTATION_OBSERVED";
const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE_BLOCKER: &str =
    "same-UID hostile full-file replacement needs OS mandatory access control";
const POWER_BLOCKER: &str = "real power-loss/host-crash durability remains UNVERIFIED";
const PROD_BLOCKER: &str = "local provenance is not production durable authority";

/// One P44 fault row (§13.1, 17 fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P44FaultRow {
    pub fault_id: String,
    pub mutation_entry: &'static str,
    pub visibility: &'static str,
    pub release_reachable: bool,
    pub file_class: &'static str,
    pub authority_class: &'static str,
    pub fixture_scope: &'static str,
    pub store_identity: &'static str,
    pub lock_identity: &'static str,
    pub genesis_identity: &'static str,
    pub file_operation: &'static str,
    pub expected_diagnostic: &'static str,
    pub runtime_test: &'static str,
    pub compile_test: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// One P44 threat row (§13.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P44ThreatRow {
    pub threat_id: String,
    pub threat: &'static str,
    pub release_entry: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// Per-MSV metadata:
/// (mutation entry, visibility, release-reachable, file class, authority
/// class, fixture scope, file operation, runtime test, compile test, oracle
/// reference, evidence level, residual blocker). The 12-field tuple mirrors
/// the P44FaultRow inventory columns; the type-complexity lint is suppressed
/// at this single mapper rather than introducing a throwaway wrapper that
/// would duplicate the row structure one-to-one.
#[allow(clippy::match_same_arms, clippy::type_complexity)]
fn metadata(
    msv: MSV,
) -> (
    &'static str,
    &'static str,
    bool,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match msv {
        MSV::V0FixtureWriterWasReleaseReachable | MSV::V1FixtureWriterWasReleaseReachable => (
            "publish_historical_*_fixture (P43 pub method, P44 removed)",
            "pub(P43)->absent(P44)",
            false,
            "legacy generation + pointer",
            "TEST_ONLY_NON_RELEASE",
            "af-audit-runtime-testkit",
            "direct fs::write gen-1.snap + commit.pointer",
            "p44_mu01..mu08",
            "FE-01..FE-04 E0599 own-span",
            "B-fixture-isolation",
            COMPILE_ISOLATION,
            NO_BLOCKER,
        ),
        MSV::TestOnlyNamingIsNotAccessControl
        | MSV::FixtureWriterMovedToUnpublishableTestkit
        | MSV::FixtureWriterNotReexported
        | MSV::TestkitNotARegistryDependency
        | MSV::DevDependencyOnlyTestkitReference => (
            "af-audit-runtime-testkit dependency boundary",
            "separate publish=false crate",
            false,
            "n/a (boundary control)",
            "TEST_ONLY_NON_RELEASE",
            "af-audit-runtime-testkit",
            "no release-library mutation",
            "p43_lc11 (P44 structural seal)",
            "FE-11 E0433 + lc11 manifest checks",
            "A-release-api-reachability",
            COMPILE_ISOLATION,
            NO_BLOCKER,
        ),
        MSV::LegacyFrameEncoderIsPureNonMutating => (
            "durable::legacy_format::encode_historical_*_frame",
            "pub pure constructor",
            true,
            "in-memory bytes only",
            "NON_MUTATING_OBSERVATION",
            "none",
            "no filesystem operation",
            "p44_mu07/mu08 fixture reproducibility",
            "release-probe-243 (no fs method)",
            "C-global-mutation-inventory",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        MSV::DirectSnapshotPublicationRejected
        | MSV::DirectV0FrameWriteRejected
        | MSV::DirectV1FrameWriteRejected
        | MSV::UnauthorizedGenerationPublication
        | MSV::GenerationOverwriteRejected => (
            "commit_with_local_store_authority only",
            "pub sealed-authority entry",
            true,
            "generation snapshot",
            "AUTHORIZED_PROTECTED_COMMIT",
            "none",
            "temp+sync+rename under authority",
            "p44_mu09/mu10/p43_wa01..16",
            "FE-09 E0624 private primitive",
            "E-protected-commit",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        MSV::DirectPointerReplacementRejected
        | MSV::PointerWithoutTransactionRejected
        | MSV::GenesisProofReplacementRejected => (
            "publication pointer rename inside commit/genesis",
            "pub(crate) engine only",
            false,
            "commit pointer / gen-1 proof",
            "AUTHORIZED_PROTECTED_COMMIT",
            "none",
            "guarded pointer CAS rename",
            "p44_mu10/pv07..pv13",
            "release-probe-244/245",
            "D-genesis-publication",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        MSV::UnclassifiedMutationEntryPresent | MSV::MutationWithoutAuthorityClass => (
            "global release mutation inventory gate",
            "validator model",
            false,
            "all persistent file classes",
            "NON_MUTATING_OBSERVATION",
            "n/a",
            "inventory sweep",
            "gate-36 model validation",
            "gate-36 structural verdict",
            "C-global-mutation-inventory",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        MSV::OwnerMarkerIsNotCommitAuthority
        | MSV::CleanupIsNotCommitAuthority
        | MSV::GuardIsNotMutationAuthority
        | MSV::ObservationIsNotMutationAuthority
        | MSV::ValidBytesAreNotAuthority
        | MSV::SideEffectAccountingRequired => (
            "admit/guard/observation/cleanup entries",
            "pub helpers",
            true,
            "no protected mutation",
            "NON_MUTATING_OBSERVATION",
            "n/a",
            "no pointer/generation/index change",
            "p44_mu12..mu16/p43_wa04..08",
            "FE-10 nameable-but-closed",
            "G-store-provenance",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        MSV::FixtureCannotBecomeGenesis
        | MSV::FixtureCannotMintStoreAuthority
        | MSV::LegacyFormatNoImplicitMigration
        | MSV::ProvenanceClassificationRequired
        | MSV::SnapshotDigestIsNotAuthentication => (
            "classify_store_provenance/resolve_local_store_authority",
            "pub verifiers",
            true,
            "legacy fixture frames",
            "NON_MUTATING_OBSERVATION",
            "testkit-produced bytes",
            "read-only classification",
            "p44_pv01..pv16/p43_lc04..lc07",
            "release-probe-250",
            "G-store-provenance",
            PROVENANCE,
            NO_BLOCKER,
        ),
        MSV::ForeignStoreIdentityRejected
        | MSV::LockIdentityMismatchRejected
        | MSV::StaleDiskHeadRejected => (
            "authority revalidation + lock continuity",
            "pub(crate) sealed checks",
            false,
            "cross-store binding",
            "AUTHORIZED_PROTECTED_COMMIT",
            "n/a",
            "rejected before publication",
            "p44_mu13..mu15/p36_dh/p43_wa13/14",
            "release-probe-247/248",
            "E-protected-commit",
            RUNTIME_REJECTION,
            NO_BLOCKER,
        ),
        MSV::CleanupGenesisProofPreserved | MSV::CleanupCurrentHeadPreserved => (
            "safe_cleanup",
            "pub entries",
            true,
            "gen-1 proof / head",
            "AUTHORIZED_OWNED_CLEANUP",
            "n/a",
            "bounded remove_file with retention",
            "p44_dl01..dl08",
            "gate-36 cleanup boundary",
            "F-maintenance-cleanup",
            GC_SAFE,
            NO_BLOCKER,
        ),
        MSV::ReclamationOnlyViaMaintenanceEngine | MSV::ReaderPinnedGenerationPreserved => (
            "LocalHistoryMaintenance",
            "pub entries",
            true,
            "maintenance plan / pinned gen",
            "AUTHORIZED_MAINTENANCE",
            "n/a",
            "plan-gated remove_file with retention",
            "p43_ga01..12",
            "gate-36 cleanup boundary",
            "F-maintenance-cleanup",
            GC_SAFE,
            NO_BLOCKER,
        ),
        MSV::UnknownOwnerFilePreserved
        | MSV::ForeignRunFilePreserved
        | MSV::SymlinkEscapeCleanupRejected
        | MSV::RepeatedCleanupNoScopeExpansion => (
            "safe_cleanup / crash_safe_cleanup",
            "pub entries",
            true,
            "unknown/foreign/temp material",
            "AUTHORIZED_OWNED_CLEANUP",
            "n/a",
            "ownership-checked remove_file",
            "p44_dl05..dl08/p35_cu02..cu08",
            "gate-36 cleanup boundary",
            "F-maintenance-cleanup",
            GC_SAFE,
            NO_BLOCKER,
        ),
        MSV::AllFeaturesNoFixtureEscape
        | MSV::ReleaseProfileNoFixtureEscape
        | MSV::NoFeatureGatedFixtureWriter
        | MSV::ReexportedTestHelperAbsent => (
            "cargo feature/profile surface",
            "build configuration",
            false,
            "n/a",
            "TEST_ONLY_NON_RELEASE",
            "testkit",
            "no feature reopens a writer",
            "p43_lc11",
            "FE-05/FE-06 all-features+release E0599",
            "I-compatibility-evidence",
            COMPILE_ISOLATION,
            NO_BLOCKER,
        ),
        MSV::PrivatePrimitiveNotNameable
        | MSV::LegacyEntryNameableButRuntimeClosed
        | MSV::ExternalNegativeCompilationVerified
        | MSV::ExternalPositiveApiStillCompiles => (
            "external release dependent surface",
            "mixed",
            true,
            "n/a",
            "NON_MUTATING_OBSERVATION",
            "n/a",
            "n/a",
            "p43_wa/p44_mu",
            "FE-07..FE-12 own-span diagnostics",
            "A-release-api-reachability",
            COMPILE_REACH,
            NO_BLOCKER,
        ),
        MSV::HistoricalV0ReproducibilityPreserved | MSV::HistoricalV1ReproducibilityPreserved => (
            "af-audit-runtime-testkit publish_historical_*_fixture",
            "testkit pub (unpublishable crate)",
            false,
            "legacy generation + pointer",
            "TEST_ONLY_NON_RELEASE",
            "testkit",
            "sandbox-confined fixture write",
            "p44_mu07/mu08 + migrated p33..p43 suites",
            "n/a (integration test only)",
            "B-fixture-isolation",
            FIXTURE_REPRO,
            NO_BLOCKER,
        ),
        MSV::RuntimeRejectionNeedsExecutionEvidence
        | MSV::CompileRejectionNeedsOwnSpan
        | MSV::ProcessCaseNeedsChildEvidence => (
            "gate-36 evidence model",
            "validator",
            false,
            "evidence classes",
            // P45 EA-01: these rows perform no filesystem mutation and now
            // use a canonical authority class instead of the non-canonical
            // "evidence governance" label that made all_entries_classified
            // compute false while the disposition still claimed CLOSED.
            "NON_MUTATING_OBSERVATION",
            "n/a",
            "n/a",
            "gate-36 oracle verdicts",
            "264 independent probes",
            "J-governance",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        MSV::HostileSameUidProtectionUnverified => (
            "full local trust boundary",
            "n/a",
            true,
            "all store files",
            "NON_MUTATING_OBSERVATION",
            "n/a",
            "no hostile protection claimed",
            "non-claim retained (p43_wa16)",
            "n/a",
            "J-governance",
            STRUCTURAL,
            HOSTILE_BLOCKER,
        ),
        MSV::ProductionAuthorityOverclaimBlocked => (
            "release readiness gate",
            "n/a",
            true,
            "n/a",
            "NON_MUTATING_OBSERVATION",
            "n/a",
            "n/a",
            "release_readiness=RELEASE_BLOCKED",
            "release-probe-251",
            "J-governance",
            STRUCTURAL,
            PROD_BLOCKER,
        ),
        MSV::PowerLossDurabilityOverclaimBlocked => (
            "SIGKILL/crash experiment gate",
            "n/a",
            true,
            "n/a",
            "NON_MUTATING_OBSERVATION",
            "n/a",
            "AF_P34_ENABLE_CRASH_EXPERIMENT gated",
            "NOT_RUN recorded without gate",
            "release-probe-252",
            "J-governance",
            STRUCTURAL,
            POWER_BLOCKER,
        ),
    }
}

/// Builds the 56-row fault matrix straight from the contiguous MSV registry.
#[must_use]
pub fn p44_fault_matrix() -> Vec<P44FaultRow> {
    MSV::ALL
        .iter()
        .map(|msv| {
            let (
                entry,
                visibility,
                reachable,
                file_class,
                authority_class,
                fixture_scope,
                operation,
                runtime_test,
                compile_test,
                oracle,
                level,
                blocker,
            ) = metadata(*msv);
            P44FaultRow {
                fault_id: msv.code().to_string(),
                mutation_entry: entry,
                visibility,
                release_reachable: reachable,
                file_class,
                authority_class,
                fixture_scope,
                store_identity: "GenesisRequest.store_identity binding",
                lock_identity: "stable writer.lock dev/inode",
                genesis_identity: "generation-1 proof identity",
                file_operation: operation,
                expected_diagnostic: msv.code(),
                runtime_test,
                compile_test,
                oracle_reference: oracle,
                evidence_level: level,
                remaining_blocker: blocker,
            }
        })
        .collect()
}

/// The 32 threat rows (§13.2).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn p44_threat_matrix() -> Vec<P44ThreatRow> {
    vec![
        P44ThreatRow {
            threat_id: "P44-T01".to_string(),
            threat: "public fixture writer on the release library",
            release_entry: "publish_historical_*_fixture (removed)",
            diagnostic: MSV::V0FixtureWriterWasReleaseReachable.code(),
            test_reference: "FE-01..FE-04 / p44_mu01..mu04",
            evidence_level: COMPILE_ISOLATION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T02".to_string(),
            threat: "TEST_ONLY doc label treated as isolation",
            release_entry: "naming/audit boundary",
            diagnostic: MSV::TestOnlyNamingIsNotAccessControl.code(),
            test_reference: "p43_lc11 strengthened / FE harness",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T03".to_string(),
            threat: "cargo feature re-exposes the fixture writer",
            release_entry: "--all-features build",
            diagnostic: MSV::AllFeaturesNoFixtureEscape.code(),
            test_reference: "FE-05 all-features E0599",
            evidence_level: COMPILE_ISOLATION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T04".to_string(),
            threat: "re-exported fixture helper escape",
            release_entry: "af-audit-runtime public modules",
            diagnostic: MSV::ReexportedTestHelperAbsent.code(),
            test_reference: "FE-11 E0433 / lc11 source scan",
            evidence_level: COMPILE_ISOLATION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T05".to_string(),
            threat: "unprotected V0 snapshot publication",
            release_entry: "legacy V0 commit (retired)",
            diagnostic: MSV::DirectV0FrameWriteRejected.code(),
            test_reference: "p43_lc02 GAV-002 / p44_mu09",
            evidence_level: RUNTIME_REJECTION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T06".to_string(),
            threat: "unprotected V1 snapshot publication",
            release_entry: "legacy V1 commit (retired)",
            diagnostic: MSV::DirectV1FrameWriteRejected.code(),
            test_reference: "p43_lc03 GAV-001 / p44_mu09",
            evidence_level: RUNTIME_REJECTION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T07".to_string(),
            threat: "commit pointer replacement outside a transaction",
            release_entry: "engine pointer rename only",
            diagnostic: MSV::DirectPointerReplacementRejected.code(),
            test_reference: "p44_mu10",
            evidence_level: RUNTIME_REJECTION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T08".to_string(),
            threat: "generation file overwrite",
            release_entry: "authority commit temp/rename only",
            diagnostic: MSV::GenerationOverwriteRejected.code(),
            test_reference: "p44_mu09/p36_dh series",
            evidence_level: RUNTIME_REJECTION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T09".to_string(),
            threat: "genesis proof replacement",
            release_entry: "genesis O_EXCL publication only",
            diagnostic: MSV::GenesisProofReplacementRejected.code(),
            test_reference: "p44_pv11/pv12/p41 first-creation tests",
            evidence_level: RUNTIME_REJECTION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T10".to_string(),
            threat: "unknown owner marker mutation",
            release_entry: "admit/cleanup owner checks",
            diagnostic: MSV::OwnerMarkerIsNotCommitAuthority.code(),
            test_reference: "p44_mu12/p35_cu02",
            evidence_level: RUNTIME_REJECTION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T11".to_string(),
            threat: "foreign store mutation",
            release_entry: "authority root/identity binding",
            diagnostic: MSV::ForeignStoreIdentityRejected.code(),
            test_reference: "p44_mu13/p43_wa14",
            evidence_level: RUNTIME_REJECTION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T12".to_string(),
            threat: "wrong lock identity",
            release_entry: "verify_lock_continuity",
            diagnostic: MSV::LockIdentityMismatchRejected.code(),
            test_reference: "p44_mu14/p43_wa13",
            evidence_level: RUNTIME_REJECTION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T13".to_string(),
            threat: "stale disk head publication",
            release_entry: "revalidate_for_commit CAS",
            diagnostic: MSV::StaleDiskHeadRejected.code(),
            test_reference: "p44_mu15/p36_dh01",
            evidence_level: RUNTIME_REJECTION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T14".to_string(),
            threat: "cleanup deletes the genesis proof",
            release_entry: "safe_cleanup V1 retention",
            diagnostic: MSV::CleanupGenesisProofPreserved.code(),
            test_reference: "p44_dl01",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T15".to_string(),
            threat: "cleanup deletes the current head",
            release_entry: "safe_cleanup V1 retention",
            diagnostic: MSV::CleanupCurrentHeadPreserved.code(),
            test_reference: "p44_dl02",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T16".to_string(),
            threat: "unknown-ownership file deletion",
            release_entry: "crash_safe_cleanup allowlist",
            diagnostic: MSV::UnknownOwnerFilePreserved.code(),
            test_reference: "p44_dl05/p35_cu03",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T17".to_string(),
            threat: "reader/GC race over a pinned generation",
            release_entry: "LocalHistoryMaintenance pins",
            diagnostic: MSV::ReaderPinnedGenerationPreserved.code(),
            test_reference: "p44_dl04/p38 quiescence suite",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T18".to_string(),
            threat: "fixture promoted to genesis",
            release_entry: "classify_store_provenance",
            diagnostic: MSV::FixtureCannotBecomeGenesis.code(),
            test_reference: "p44_pv03/pv07/p43_lc05/lc07",
            evidence_level: PROVENANCE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T19".to_string(),
            threat: "fixture promoted to writer authority",
            release_entry: "resolve_local_store_authority",
            diagnostic: MSV::FixtureCannotMintStoreAuthority.code(),
            test_reference: "p44_pv05/pv06/pv14/p43_lc06",
            evidence_level: PROVENANCE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T20".to_string(),
            threat: "snapshot digest treated as authentication",
            release_entry: "provenance classification",
            diagnostic: MSV::SnapshotDigestIsNotAuthentication.code(),
            test_reference: "p44_pv13/pv15",
            evidence_level: PROVENANCE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T21".to_string(),
            threat: "legacy format implicit migration",
            release_entry: "static classifiers (read-only)",
            diagnostic: MSV::LegacyFormatNoImplicitMigration.code(),
            test_reference: "p44_pv16/p43_lc07",
            evidence_level: PROVENANCE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T22".to_string(),
            threat: "test helper release leakage",
            release_entry: "public API surface",
            diagnostic: MSV::FixtureWriterNotReexported.code(),
            test_reference: "FE-11/release-probe-241/242",
            evidence_level: COMPILE_ISOLATION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T23".to_string(),
            threat: "invalid release probe semantic mapping",
            release_entry: "independent probe verifier",
            diagnostic: MSV::CompileRejectionNeedsOwnSpan.code(),
            test_reference: "verify-independent.py 264 probes",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T24".to_string(),
            threat: "hostile same-UID bypass",
            release_entry: "cooperative trust boundary",
            diagnostic: MSV::HostileSameUidProtectionUnverified.code(),
            test_reference: "non-claim, GAV-056/MSV-054",
            evidence_level: STRUCTURAL,
            remaining_blocker: HOSTILE_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T25".to_string(),
            threat: "production authority overclaim",
            release_entry: "release readiness",
            diagnostic: MSV::ProductionAuthorityOverclaimBlocked.code(),
            test_reference: "release-probe-251/252",
            evidence_level: STRUCTURAL,
            remaining_blocker: PROD_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T26".to_string(),
            threat: "power-loss durability overclaim",
            release_entry: "crash experiment gate",
            diagnostic: MSV::PowerLossDurabilityOverclaimBlocked.code(),
            test_reference: "AF_P34_ENABLE_CRASH_EXPERIMENT NOT_RUN",
            evidence_level: STRUCTURAL,
            remaining_blocker: POWER_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T27".to_string(),
            threat: "symlink escape through cleanup",
            release_entry: "ensure_within (strong + crash variant)",
            diagnostic: MSV::SymlinkEscapeCleanupRejected.code(),
            test_reference: "p44_dl07/p35_cu06",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T28".to_string(),
            threat: "repeated cleanup widens deletion scope",
            release_entry: "safe_cleanup idempotence",
            diagnostic: MSV::RepeatedCleanupNoScopeExpansion.code(),
            test_reference: "p44_dl08/p35_cu01/cu08",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T29".to_string(),
            threat: "foreign run namespace deletion",
            release_entry: "crash_safe_cleanup registration",
            diagnostic: MSV::ForeignRunFilePreserved.code(),
            test_reference: "p44_dl06/p35_cu08",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T30".to_string(),
            threat: "pure frame encoder mistaken for a mutator",
            release_entry: "durable::legacy_format",
            diagnostic: MSV::LegacyFrameEncoderIsPureNonMutating.code(),
            test_reference: "inventory classification/release-probe-243",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T31".to_string(),
            threat: "dependency direction inversion (runtime -> testkit)",
            release_entry: "cargo manifests",
            diagnostic: MSV::DevDependencyOnlyTestkitReference.code(),
            test_reference: "p43_lc11 manifest section assertions",
            evidence_level: COMPILE_ISOLATION,
            remaining_blocker: NO_BLOCKER,
        },
        P44ThreatRow {
            threat_id: "P44-T32".to_string(),
            threat: "cross-process fixture/authority confusion",
            release_entry: "p42-handoff-child roles",
            diagnostic: MSV::ProcessCaseNeedsChildEvidence.code(),
            test_reference: "p44_cross_process",
            evidence_level: PROCESS,
            remaining_blocker: NO_BLOCKER,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_matrix_covers_all_56_msv_codes_once() {
        let matrix = p44_fault_matrix();
        assert_eq!(matrix.len(), 56);
        let mut codes: Vec<&str> = matrix.iter().map(|row| row.expected_diagnostic).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 56, "every MSV maps to exactly one fault row");
        for row in &matrix {
            assert!(!row.mutation_entry.is_empty());
            assert!(!row.authority_class.is_empty());
            assert!(!row.evidence_level.is_empty());
            // Compile-isolated rows must name a compile test, runtime rows
            // must name a runtime test; no row is allowed to name neither.
            assert!(
                !row.runtime_test.is_empty() || !row.compile_test.is_empty(),
                "{} lacks every evidence channel",
                row.fault_id
            );
        }
    }

    #[test]
    fn threat_matrix_has_32_distinct_rows() {
        let threats = p44_threat_matrix();
        assert_eq!(threats.len(), 32);
        let ids: Vec<&str> = threats.iter().map(|row| row.threat_id.as_str()).collect();
        let unique: std::collections::BTreeSet<&str> = ids.iter().copied().collect();
        assert_eq!(unique.len(), 32);
        for row in &threats {
            assert!(row.diagnostic.starts_with("MSV-"));
            assert!(!row.test_reference.is_empty());
        }
    }
}
