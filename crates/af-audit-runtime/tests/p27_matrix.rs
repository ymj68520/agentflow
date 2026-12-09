//! P27 vocabulary and matrix stability tests (TBV-001..028,
//! P27-F01..F24, P27-T01..T18).

use af_audit_runtime::p27_matrix::{p27_fault_matrix, p27_threat_matrix};
use af_audit_runtime::tbv::TrustedBoundaryError;

#[test]
fn tbv_vocabulary_covers_twenty_eight_stable_codes() {
    let first = TrustedBoundaryError::CallerSuppliedSnapshotNotTrusted {
        detail: String::new(),
    };
    let last = TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
        detail: String::new(),
    };
    assert_eq!(first.code(), "TBV-001");
    assert_eq!(last.code(), "TBV-028");
    let all = [
        first,
        TrustedBoundaryError::SelfConsistentNotAuthoritative {
            detail: String::new(),
        },
        TrustedBoundaryError::SnapshotNotRegistered {
            detail: String::new(),
        },
        TrustedBoundaryError::RevisionSelfBumped {
            detail: String::new(),
        },
        TrustedBoundaryError::StaleSnapshotHandle {
            detail: String::new(),
        },
        TrustedBoundaryError::ForeignAuthoritySource {
            detail: String::new(),
        },
        TrustedBoundaryError::ProductionAuthorityRootUnreachable {
            detail: String::new(),
        },
        TrustedBoundaryError::CurrentRevisionAdvanced {
            detail: String::new(),
        },
        TrustedBoundaryError::SourceIdentityChanged {
            detail: String::new(),
        },
        TrustedBoundaryError::StoreSourceBindingMismatch {
            detail: String::new(),
        },
        TrustedBoundaryError::ProofWithoutTrustedSource {
            detail: String::new(),
        },
        TrustedBoundaryError::BlockedMissingMachineContract {
            detail: String::new(),
        },
        TrustedBoundaryError::RepairWithoutTransactionIdentity {
            detail: String::new(),
        },
        TrustedBoundaryError::RepairIdentityConflict {
            detail: String::new(),
        },
        TrustedBoundaryError::ProofReusedAcrossTransaction {
            detail: String::new(),
        },
        TrustedBoundaryError::RepairCommittedIndexBypassed {
            detail: String::new(),
        },
        TrustedBoundaryError::DirectProofUseWithoutCommit {
            detail: String::new(),
        },
        TrustedBoundaryError::DirectProtectedAppend {
            detail: String::new(),
        },
        TrustedBoundaryError::NoncanonicalPreCommit {
            detail: String::new(),
        },
        TrustedBoundaryError::LegacyPreCommitAuthorization {
            detail: String::new(),
        },
        TrustedBoundaryError::UnknownPreCommitVersion {
            detail: String::new(),
        },
        TrustedBoundaryError::PreCommitRecordKeyMismatch {
            detail: String::new(),
        },
        TrustedBoundaryError::PostCommitRebindingAttempt {
            detail: String::new(),
        },
        TrustedBoundaryError::AuditCommitMasqueradesAdmission {
            detail: String::new(),
        },
        TrustedBoundaryError::UnknownDowngradedToNotApplied {
            detail: String::new(),
        },
        TrustedBoundaryError::RecoveryFactInsufficient {
            detail: String::new(),
        },
        TrustedBoundaryError::DurablePrototypeOverclaim {
            detail: String::new(),
        },
        last,
    ];
    let codes: std::collections::BTreeSet<&str> =
        all.iter().map(TrustedBoundaryError::code).collect();
    assert_eq!(codes.len(), 28);
    for index in 1..=28 {
        assert!(codes.contains(format!("TBV-{index:03}").as_str()));
    }
}

#[test]
fn fault_matrix_has_24_rows_all_tbv_diagnosed() {
    let faults = p27_fault_matrix();
    assert_eq!(faults.len(), 24);
    let ids: std::collections::BTreeSet<&str> = faults.iter().map(|row| row.fault_id).collect();
    assert_eq!(ids.len(), 24);
    assert!(
        faults
            .iter()
            .all(|row| row.expected_diagnostic.starts_with("TBV-"))
    );
    for row in &faults {
        assert!(!row.test_reference.is_empty());
        assert!(!row.oracle_reference.is_empty());
        assert!(!row.forbidden_transition.is_empty());
    }
}

#[test]
fn threat_matrix_has_18_model_verified_rows() {
    let threats = p27_threat_matrix();
    assert_eq!(threats.len(), 18);
    let ids: std::collections::BTreeSet<&str> = threats.iter().map(|row| row.threat_id).collect();
    assert_eq!(ids.len(), 18);
    assert!(
        threats
            .iter()
            .all(|row| row.evidence_level == "MODEL_VERIFIED")
    );
    // T18 explicitly keeps the in-process execution boundary honest.
    assert!(threats.iter().any(|row| {
        row.residual_risk
            .contains("not defensible inside one process")
    }));
}

#[test]
fn historical_matrices_are_unchanged() {
    assert_eq!(af_audit_runtime::p26_matrix::p26_fault_matrix().len(), 24);
    assert_eq!(af_audit_runtime::p26_matrix::p26_threat_matrix().len(), 16);
    assert_eq!(af_audit_runtime::p25_matrix::p25_fault_matrix().len(), 18);
}
