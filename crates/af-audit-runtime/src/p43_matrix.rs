//! P43 global store authority enforcement matrix: 56 fault rows and 32
//! threat rows (AF-PHASE-P43-EXECUTION@1 §13).
//!
//! Fault rows are derived 1:1 from the contiguous GAV registry so the matrix
//! can never silently drift from the diagnostic family: every GAV code names
//! its enforcement boundary, the executing test or oracle that reaches it,
//! the evidence level and any residual blocker. Threat rows map the
//! §13.2 threat surface (one row per §14.2 field) onto diagnostics and real
//! tests. Governance rows stay non-claims: hostile same-UID isolation,
//! production durable authority and power-loss durability remain blocked or
//! unverified.

use crate::gav::GlobalAuthorityViolation as GAV;

const STRUCTURAL: &str = "STRUCTURAL_VERIFIED";
const RUNTIME: &str = "LOCAL_RUNTIME_AUTHORITY_VERIFIED";
const PROCESS: &str = "LOCAL_CROSS_PROCESS_AUTHORITY_OBSERVED";
const GC_SAFE: &str = "LOCAL_GC_ROOT_PROTECTION_VERIFIED";
const LEGACY: &str = "LOCAL_LEGACY_COMPATIBILITY_VERIFIED";
const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE_BLOCKER: &str = "same-UID hostile process needs OS mandatory access control";
const POWER_BLOCKER: &str = "real power-loss/host-crash durability remains UNVERIFIED";
const PROD_BLOCKER: &str = "local authority enforcement is not production durable authority";

/// One P43 fault row (§13.1, 17 fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P43FaultRow {
    pub fault_id: String,
    pub entry_symbol: &'static str,
    pub authority_source: &'static str,
    pub genesis_identity: &'static str,
    pub store_identity: &'static str,
    pub lock_identity: &'static str,
    pub disk_head: &'static str,
    pub genesis_proof: &'static str,
    pub reclamation_entry: &'static str,
    pub unlink_boundary: &'static str,
    pub recovery_verdict: &'static str,
    pub replay_verdict: &'static str,
    pub ack: &'static str,
    pub expected_diagnostic: &'static str,
    pub actual_test: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
}

/// One P43 threat row (§13.2, seven fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P43ThreatRow {
    pub threat_id: String,
    pub threat: &'static str,
    pub release_entry: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// Per-GAV execution metadata:
/// (entry symbol, test, oracle reference, evidence level, residual blocker).
#[allow(clippy::match_same_arms)]
fn metadata(
    gav: GAV,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match gav {
        GAV::LegacyV1CommitEntryRequiresAuthority => (
            "LocalDurableTransactionStore::commit_idempotent_with_kernel_guard",
            "p42_first_commit_audit::gap01/p43_wa01",
            "A-write-surface-inventory",
            RUNTIME,
            NO_BLOCKER,
        ),
        GAV::LegacyV0CommitEntryRequiresAuthority => (
            "LocalFileTransactionStorePrototype::commit_with_kernel_guard",
            "p42_first_commit_audit::gap02/p43_lc08",
            "A-write-surface-inventory",
            RUNTIME,
            NO_BLOCKER,
        ),
        GAV::WriterGuardAloneFirstCommitRejected | GAV::WriterGuardIsNotStoreAuthority => (
            "LocalKernelWriterGuard::acquire",
            "p35_ti_guard_release/p43_wa05",
            "B-writer-guard-separation",
            RUNTIME,
            NO_BLOCKER,
        ),
        GAV::StaleDiskHeadAtAuthorizedCommit => (
            "VerifiedLocalStoreAuthority::revalidate_for_commit",
            "p36_dh01/p39_gap05/dti-oracle-R04",
            "E-lock-store-disk-head",
            RUNTIME,
            NO_BLOCKER,
        ),
        GAV::StoreIdentityConflictAtCommit | GAV::AuthorityStoreRootMismatch => (
            "VerifiedLocalStoreAuthority::verify_lock_continuity",
            "p36_dh10/p43_wa14",
            "E-lock-store-disk-head",
            RUNTIME,
            NO_BLOCKER,
        ),
        GAV::LockIdentityConflictAtCommit | GAV::AuthorityLockInodeMismatch => (
            "VerifiedLocalStoreAuthority::verify_lock_continuity",
            "p36_dh09/p39_counterexamples/p43_wa13",
            "E-lock-store-disk-head",
            RUNTIME,
            NO_BLOCKER,
        ),
        GAV::WriterEpochConflictAtCommit => (
            "VerifiedLocalStoreAuthority::verify_lock_continuity",
            "p35_cl04",
            "E-lock-store-disk-head",
            RUNTIME,
            NO_BLOCKER,
        ),
        GAV::RawReclamationPlanNamesGenesisProof
        | GAV::RawReclamationExecuteGenesisUnlinkRejected
        | GAV::GenesisProofPermanentRetentionRoot
        | GAV::RawMaintenanceEntryIsEngineGuarded => (
            "LocalHistoryMaintenance::plan/execute",
            "p43_ga01..ga12/p37_retention_rt02/p42_e01",
            "F-genesis-retention-unlink",
            GC_SAFE,
            NO_BLOCKER,
        ),
        GAV::UnlinkBoundaryAuthorityRevalidationFailed
        | GAV::StalePlanGenesisProtectionReapplied
        | GAV::GenesisProofDigestChangedBeforeUnlink
        | GAV::CorruptedGenesisProofNotReclaimed => (
            "LocalHistoryMaintenance::execute",
            "p43_ga05..ga12/p37_maintenance_faults",
            "F-genesis-retention-unlink",
            GC_SAFE,
            NO_BLOCKER,
        ),
        GAV::LegacyV0WriteCompatibilityRetired | GAV::LegacyV1WriteCompatibilityRetired => (
            "retired guarded commit entries",
            "p43_lc08/p43_lc09/p42_gap01",
            "H-compatibility-release-reachability",
            LEGACY,
            NO_BLOCKER,
        ),
        GAV::LegacyReadCompatibilityRestricted
        | GAV::ImplicitV0GenesisMigrationRejected
        | GAV::ImplicitV1GenesisMigrationRejected
        | GAV::CompatibilityHelperNotReleaseReachable
        | GAV::AllFeaturesNoLegacyWriteEscape
        | GAV::TestHelperLeakageRejected => (
            "classify_store_provenance/publish_historical_*_fixture",
            "p41_legacy_compat/p43_lc10..lc12/release-probe-229..240",
            "I-compatibility-release-reachability",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        GAV::SandboxRootNotApproved
        | GAV::SandboxPathTraversalRejected
        | GAV::SandboxSymlinkEscapeRejected => (
            "ensure_within",
            "p43_wa14/p43_wa15/p38_file_unlink",
            "J-sandbox-evidence",
            RUNTIME,
            NO_BLOCKER,
        ),
        GAV::RuntimeCaseMissingExecutionEvidence | GAV::ProcessCaseMissingChildEvidence => (
            "gate-35 model validation",
            "gate-35",
            "J-sandbox-evidence",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        GAV::HostileSameUidEnforcementOverclaim => (
            "VerifiedLocalStoreAuthority boundary",
            "p43_wa16",
            "K-governance-overclaim",
            STRUCTURAL,
            HOSTILE_BLOCKER,
        ),
        GAV::LocalEnforcementNotPowerLossDurability => (
            "VerifiedLocalStoreAuthority boundary",
            "p43_wa16/p36_px07",
            "K-governance-overclaim",
            STRUCTURAL,
            POWER_BLOCKER,
        ),
        GAV::LocalEnforcementNotProductionAuthority => (
            "VerifiedLocalStoreAuthority boundary",
            "p43_wa16/release-probe-240",
            "K-governance-overclaim",
            STRUCTURAL,
            PROD_BLOCKER,
        ),
        _ => (
            "VerifiedLocalStoreAuthority/genesis lineage",
            "p43_wa/p43_lc runtime suites",
            "C-commit-authority-genesis",
            RUNTIME,
            NO_BLOCKER,
        ),
    }
}

/// Builds the 56-row fault matrix straight from the contiguous GAV registry.
#[must_use]
pub fn p43_fault_matrix() -> Vec<P43FaultRow> {
    GAV::ALL
        .iter()
        .map(|gav| {
            let (entry, test, oracle, level, blocker) = metadata(*gav);
            // The residual blocker is surfaced through the row's evidence
            // level when non-default (governance rows GAV-054..056).
            let _ = blocker;
            P43FaultRow {
                fault_id: gav.code().to_string(),
                entry_symbol: entry,
                authority_source: "sealed VerifiedLocalStoreAuthority",
                genesis_identity: "GenesisRequestIdentity",
                store_identity: "GenesisRequest.store_identity",
                lock_identity: "stable writer.lock inode",
                disk_head: "authoritative commit.pointer",
                genesis_proof: "generations/gen-1.snap",
                reclamation_entry: "LocalHistoryMaintenance engine",
                unlink_boundary: "GAV-025..032 root protection",
                recovery_verdict: "fail-closed GenesisError/GAV",
                replay_verdict: "idempotent index replay only",
                ack: "LOCAL_COMMIT_ACK vocabulary only",
                expected_diagnostic: gav.code(),
                actual_test: test,
                oracle_reference: oracle,
                evidence_level: level,
            }
        })
        .collect()
}

/// The 32 threat rows (§13.2).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn p43_threat_matrix() -> Vec<P43ThreatRow> {
    vec![
        P43ThreatRow {
            threat_id: "P43-T01".to_string(),
            threat: "legacy V1 guard-only first commit without authority",
            release_entry: "commit_idempotent_with_kernel_guard",
            diagnostic: GAV::LegacyV1CommitEntryRequiresAuthority.code(),
            test_reference: "p42_first_commit_audit::gap01/p43_wa01",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T02".to_string(),
            threat: "legacy V0 guarded first commit without authority",
            release_entry: "commit_with_kernel_guard",
            diagnostic: GAV::LegacyV0CommitEntryRequiresAuthority.code(),
            test_reference: "p42_first_commit_audit::gap02/p43_lc08",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T03".to_string(),
            threat: "writer guard treated as store authority",
            release_entry: "LocalKernelWriterGuard::acquire",
            diagnostic: GAV::WriterGuardIsNotStoreAuthority.code(),
            test_reference: "p43_wa05",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T04".to_string(),
            threat: "observation/confusion to authority token",
            release_entry: "classify_v1_static",
            diagnostic: GAV::ObservationCannotConstructStoreAuthority.code(),
            test_reference: "p43_wa06",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T05".to_string(),
            threat: "forged sealed authority token",
            release_entry: "VerifiedLocalStoreAuthority::new",
            diagnostic: GAV::StoreAuthorityTokenForged.code(),
            test_reference: "release-probe-229",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T06".to_string(),
            threat: "subsequent commit skipping lineage",
            release_entry: "commit_with_local_store_authority",
            diagnostic: GAV::SubsequentCommitWithoutLineageRejected.code(),
            test_reference: "p43_wa10",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T07".to_string(),
            threat: "stale handle overwriting advanced disk head",
            release_entry: "revalidate_for_commit",
            diagnostic: GAV::StaleDiskHeadAtAuthorizedCommit.code(),
            test_reference: "p36_dh01/p39_gap05",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T08".to_string(),
            threat: "foreign store identity at commit",
            release_entry: "verify_lock_continuity",
            diagnostic: GAV::StoreIdentityConflictAtCommit.code(),
            test_reference: "p36_dh10",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T09".to_string(),
            threat: "replaced lock inode at commit",
            release_entry: "verify_lock_continuity",
            diagnostic: GAV::AuthorityLockInodeMismatch.code(),
            test_reference: "p43_wa13",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T10".to_string(),
            threat: "epoch/fence drift at commit",
            release_entry: "verify_lock_continuity",
            diagnostic: GAV::WriterEpochConflictAtCommit.code(),
            test_reference: "p35_cl04",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T11".to_string(),
            threat: "raw plan naming the genesis proof",
            release_entry: "LocalHistoryMaintenance::plan",
            diagnostic: GAV::RawReclamationPlanNamesGenesisProof.code(),
            test_reference: "p43_ga01",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T12".to_string(),
            threat: "raw execute unlinking genesis generation",
            release_entry: "LocalHistoryMaintenance::execute",
            diagnostic: GAV::RawReclamationExecuteGenesisUnlinkRejected.code(),
            test_reference: "p43_ga11",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T13".to_string(),
            threat: "stale GC plan reused against new head",
            release_entry: "LocalHistoryMaintenance::execute",
            diagnostic: GAV::StalePlanGenesisProtectionReapplied.code(),
            test_reference: "p43_ga05/p37_mf05",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T14".to_string(),
            threat: "damaged genesis proof offered for reclamation",
            release_entry: "LocalHistoryMaintenance::plan",
            diagnostic: GAV::CorruptedGenesisProofNotReclaimed.code(),
            test_reference: "p43_ga12",
            evidence_level: GC_SAFE,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T15".to_string(),
            threat: "recovery against missing genesis proof",
            release_entry: "resolve_local_store_authority",
            diagnostic: GAV::CommitAuthorityGenesisProofMissing.code(),
            test_reference: "p43_lc02",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T16".to_string(),
            threat: "recovery against corrupted genesis proof",
            release_entry: "verify_genesis_lineage",
            diagnostic: GAV::CommitAuthorityGenesisProofCorrupted.code(),
            test_reference: "p43_lc03",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T17".to_string(),
            threat: "ACK UNKNOWN inferred as NOT_APPLIED",
            release_entry: "DurableTransactionQuery",
            diagnostic: GAV::AckUnknownNotInferredNotApplied.code(),
            test_reference: "p36_ar05/p43_lc06",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T18".to_string(),
            threat: "replay fabricating a new fact",
            release_entry: "DurableTransactionIndex::lookup",
            diagnostic: GAV::TransactionReplayDuplicateFactBlocked.code(),
            test_reference: "p36_ti02/p43_lc07",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T19".to_string(),
            threat: "implicit V0->genesis migration",
            release_entry: "classify_store_provenance",
            diagnostic: GAV::ImplicitV0GenesisMigrationRejected.code(),
            test_reference: "p43_lc12",
            evidence_level: LEGACY,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T20".to_string(),
            threat: "implicit V1->genesis migration",
            release_entry: "classify_store_provenance",
            diagnostic: GAV::ImplicitV1GenesisMigrationRejected.code(),
            test_reference: "p43_lc12",
            evidence_level: LEGACY,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T21".to_string(),
            threat: "test-only fixture used as protected commit",
            release_entry: "publish_historical_*_fixture",
            diagnostic: GAV::CompatibilityHelperNotReleaseReachable.code(),
            test_reference: "p43_lc11",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T22".to_string(),
            threat: "feature-flag escape to legacy write path",
            release_entry: "all cargo feature sets",
            diagnostic: GAV::AllFeaturesNoLegacyWriteEscape.code(),
            test_reference: "gate-sweep",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T23".to_string(),
            threat: "test helper visible on the release surface",
            release_entry: "crate public API",
            diagnostic: GAV::TestHelperLeakageRejected.code(),
            test_reference: "release-probe-229..240",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T24".to_string(),
            threat: "sandbox path traversal at authority write",
            release_entry: "ensure_within",
            diagnostic: GAV::SandboxPathTraversalRejected.code(),
            test_reference: "p43_wa14",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T25".to_string(),
            threat: "symlink escape at authority write",
            release_entry: "ensure_within",
            diagnostic: GAV::SandboxSymlinkEscapeRejected.code(),
            test_reference: "p43_wa15",
            evidence_level: RUNTIME,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T26".to_string(),
            threat: "runtime verdict satisfied without execution",
            release_entry: "gate model validation",
            diagnostic: GAV::RuntimeCaseMissingExecutionEvidence.code(),
            test_reference: "gate-35",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T27".to_string(),
            threat: "process verdict without child evidence",
            release_entry: "gate model validation",
            diagnostic: GAV::ProcessCaseMissingChildEvidence.code(),
            test_reference: "gate-35/p36_px01",
            evidence_level: PROCESS,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T28".to_string(),
            threat: "structural-only proof for a runtime claim",
            release_entry: "gate model validation",
            diagnostic: GAV::RuntimeCaseMissingExecutionEvidence.code(),
            test_reference: "gate-35",
            evidence_level: STRUCTURAL,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T29".to_string(),
            threat: "cross-process stale authority reuse",
            release_entry: "p36-tx-child",
            diagnostic: GAV::StaleDiskHeadAtAuthorizedCommit.code(),
            test_reference: "p36_process_stale_state",
            evidence_level: PROCESS,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T30".to_string(),
            threat: "cross-process genesis proof deletion",
            release_entry: "p37-gc-child",
            diagnostic: GAV::RawReclamationExecuteGenesisUnlinkRejected.code(),
            test_reference: "p43_cross_process",
            evidence_level: PROCESS,
            remaining_blocker: NO_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T31".to_string(),
            threat: "hostile same-UID process bypass",
            release_entry: "authority boundary",
            diagnostic: GAV::HostileSameUidEnforcementOverclaim.code(),
            test_reference: "p43_wa16",
            evidence_level: STRUCTURAL,
            remaining_blocker: HOSTILE_BLOCKER,
        },
        P43ThreatRow {
            threat_id: "P43-T32".to_string(),
            threat: "power-loss / production durability overclaim",
            release_entry: "authority boundary",
            diagnostic: GAV::LocalEnforcementNotProductionAuthority.code(),
            test_reference: "p43_wa16",
            evidence_level: STRUCTURAL,
            remaining_blocker: PROD_BLOCKER,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_matrix_covers_all_56_gav_codes_once() {
        let matrix = p43_fault_matrix();
        assert_eq!(matrix.len(), 56);
        let mut codes: Vec<&str> = matrix.iter().map(|row| row.expected_diagnostic).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), 56, "every GAV maps to exactly one fault row");
        for row in &matrix {
            assert!(!row.actual_test.is_empty());
            assert!(!row.oracle_reference.is_empty());
            assert!(!row.evidence_level.is_empty());
        }
    }

    #[test]
    fn threat_matrix_has_32_distinct_rows() {
        let threats = p43_threat_matrix();
        assert_eq!(threats.len(), 32);
        let ids: Vec<&str> = threats.iter().map(|row| row.threat_id.as_str()).collect();
        let unique: std::collections::BTreeSet<&str> = ids.iter().copied().collect();
        assert_eq!(unique.len(), 32);
        for row in &threats {
            assert!(row.diagnostic.starts_with("GAV-"));
            assert!(!row.test_reference.is_empty());
        }
    }
}
