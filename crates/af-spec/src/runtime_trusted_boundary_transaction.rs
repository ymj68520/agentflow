//! P27 trusted boundary and transaction integrity validator, oracle
//! runner and draft projections (gate `trusted-boundary-transaction`).

mod oracle;
mod projection;

pub use oracle::{TrustedBoundaryVerdict, run_trusted_boundary_oracle};
pub use projection::{
    approval_readiness_json, authority_provenance_json, canonical_precommit_json,
    commit_authority_boundary_json, durable_prototype_admission_json, repair_ledger_ownership_json,
    repair_transaction_identity_json, security_fact_separation_json,
};

use af_audit_runtime::authority_source::{
    AuthorityProvenanceLevel, ProductionAuthorityRoot, TestAuthoritySourceRegistry,
};
use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
use af_audit_runtime::tbv::TrustedBoundaryError;

/// Structural validation of the P27 model. This proves the sealed types,
/// the TBV vocabulary and the P27 matrices are present independently of
/// the Python oracle; the oracle adds 112 independent expected verdicts.
#[must_use]
pub fn validate_trusted_boundary() -> Vec<TrustedBoundaryError> {
    let mut errors = Vec::new();

    // Rule 1: TBV vocabulary endpoints and matrix dimensions.
    let first = TrustedBoundaryError::CallerSuppliedSnapshotNotTrusted {
        detail: String::new(),
    };
    let last = TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
        detail: String::new(),
    };
    if first.code() != "TBV-001" || last.code() != "TBV-028" {
        errors.push(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "TBV vocabulary endpoints shifted".to_string(),
        });
    }
    let faults = af_audit_runtime::p27_matrix::p27_fault_matrix();
    let threats = af_audit_runtime::p27_matrix::p27_threat_matrix();
    if faults.len() != 24 || threats.len() != 18 {
        errors.push(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "P27 matrix dimensions regressed".to_string(),
        });
    }
    if faults
        .iter()
        .any(|row| !row.expected_diagnostic.starts_with("TBV-"))
    {
        errors.push(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "a P27 fault lost its TBV diagnostic".to_string(),
        });
    }

    // Rule 2: self-attestation cannot reach commit authority.
    let snapshot = af_audit_runtime::resolver::AuthoritySnapshot::new(1);
    let level = TestAuthoritySourceRegistry::classify_caller_snapshot(&snapshot);
    if level.is_commit_authoritative() {
        errors.push(TrustedBoundaryError::CallerSuppliedSnapshotNotTrusted {
            detail: "bare snapshot classified as authoritative".to_string(),
        });
    }
    if AuthorityProvenanceLevel::CurrentAuthorityRevisionVerified
        == AuthorityProvenanceLevel::SnapshotSelfConsistent
    {
        errors.push(TrustedBoundaryError::SelfConsistentNotAuthoritative {
            detail: "provenance levels collapsed".to_string(),
        });
    }
    let empty_source = TestAuthoritySourceRegistry::new("structural-empty");
    if empty_source.issue_handle(None).is_ok() {
        errors.push(TrustedBoundaryError::SnapshotNotRegistered {
            detail: "handle issued without a published snapshot".to_string(),
        });
    }
    if ProductionAuthorityRoot::claim().is_ok() {
        errors.push(TrustedBoundaryError::ProductionAuthorityRootUnreachable {
            detail: "production authority root became constructible".to_string(),
        });
    }

    // Rule 3: canonical pre-commit types seal illegal material out.
    if ValidatedAppendIdentity::new("non-ascii-ä").is_ok() {
        errors.push(TrustedBoundaryError::NoncanonicalPreCommit {
            detail: "illegal identity sealed".to_string(),
        });
    }

    // Rule 4: frozen vocabulary and the P17 patch remain intact.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::opcodes::FROZEN_OPCODES.len() != 13
        || crate::INTERNAL_DECISIONS.len() != 5
    {
        errors.push(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "frozen 22/11/13/5 vocabulary changed".to_string(),
        });
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "P17 alignment patch must stay unapplied".to_string(),
        });
    }
    let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
    if missing != 1 || durable != 0 {
        errors.push(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "evidence inventory integrity regressed".to_string(),
        });
    }

    errors
}
