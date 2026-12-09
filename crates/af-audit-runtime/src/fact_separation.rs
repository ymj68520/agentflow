//! P27 security fact separation (INV-P27-04).
//!
//! The seven security facts around one protected action live on distinct
//! planes. One fact can never be inferred from another without independent
//! evidence: an audit commit is not an admission, a witness is not a
//! provider invocation, and a missing receipt is not proof that nothing ran.
//! This module makes those planes explicit and gives the fail-closed
//! inference guards stable TBV diagnostics.

use crate::tbv::TrustedBoundaryError;

/// The seven independent security fact planes (spec §0.4/§10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SecurityFactPlane {
    /// An audit record landed in the model stream.
    AuditRecordCommitted,
    /// The canonical authorization binding was verified.
    AuthorizationBindingVerified,
    /// A bound commit witness was issued.
    CommitWitnessIssued,
    /// The mandatory admission transaction committed.
    AdmissionCommitted,
    /// The protected action start was recorded.
    ActionStartRecorded,
    /// The external provider was invoked (may be UNKNOWN).
    ProviderInvocation,
    /// The provider outcome was observed or remains UNKNOWN.
    OutcomeObservedOrUnknown,
}

impl SecurityFactPlane {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AuditRecordCommitted => "AUDIT_RECORD_COMMITTED",
            Self::AuthorizationBindingVerified => "AUTHORIZATION_BINDING_VERIFIED",
            Self::CommitWitnessIssued => "COMMIT_WITNESS_ISSUED",
            Self::AdmissionCommitted => "ADMISSION_COMMITTED",
            Self::ActionStartRecorded => "ACTION_START_RECORDED",
            Self::ProviderInvocation => "PROVIDER_INVOCATION",
            Self::OutcomeObservedOrUnknown => "OUTCOME_OBSERVED_OR_UNKNOWN",
        }
    }

    /// All seven planes in canonical order.
    pub const ALL: [Self; 7] = [
        Self::AuditRecordCommitted,
        Self::AuthorizationBindingVerified,
        Self::CommitWitnessIssued,
        Self::AdmissionCommitted,
        Self::ActionStartRecorded,
        Self::ProviderInvocation,
        Self::OutcomeObservedOrUnknown,
    ];
}

/// One independently evidenced fact row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityFactRow {
    plane: SecurityFactPlane,
    evidence_reference: String,
    observed: bool,
}

impl SecurityFactRow {
    /// The fact plane.
    #[must_use]
    pub const fn plane(&self) -> SecurityFactPlane {
        self.plane
    }
    /// Independent evidence reference backing the observation.
    #[must_use]
    pub fn evidence_reference(&self) -> &str {
        &self.evidence_reference
    }
    /// Whether the fact was actually observed.
    #[must_use]
    pub const fn observed(&self) -> bool {
        self.observed
    }
}

/// A table of the seven facts for one protected action. Each row needs its
/// own evidence reference; an empty table proves nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecurityFactTable {
    rows: Vec<SecurityFactRow>,
}

impl SecurityFactTable {
    /// Creates an empty fact table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one independently evidenced fact.
    pub fn record(
        &mut self,
        plane: SecurityFactPlane,
        evidence_reference: &str,
        observed: bool,
    ) -> Result<(), TrustedBoundaryError> {
        if evidence_reference.is_empty() {
            return Err(TrustedBoundaryError::RecoveryFactInsufficient {
                detail: format!(
                    "plane {} requires independent evidence; empty reference rejected (TBV-026)",
                    plane.as_str()
                ),
            });
        }
        self.rows.push(SecurityFactRow {
            plane,
            evidence_reference: evidence_reference.to_string(),
            observed,
        });
        Ok(())
    }

    /// All recorded rows.
    #[must_use]
    pub fn rows(&self) -> &[SecurityFactRow] {
        &self.rows
    }

    /// Whether an observed fact exists on one plane.
    #[must_use]
    pub fn has_observed(&self, plane: SecurityFactPlane) -> bool {
        self.rows
            .iter()
            .any(|row| row.plane == plane && row.observed)
    }
}

/// An audit commit fact cannot be presented as an admission commit.
///
/// # Errors
/// TBV-024.
pub fn reject_audit_as_admission(table: &SecurityFactTable) -> Result<(), TrustedBoundaryError> {
    if table.has_observed(SecurityFactPlane::AuditRecordCommitted)
        && !table.has_observed(SecurityFactPlane::AdmissionCommitted)
    {
        return Err(TrustedBoundaryError::AuditCommitMasqueradesAdmission {
            detail: "audit record committed without an independent admission fact (TBV-024)"
                .to_string(),
        });
    }
    Ok(())
}

/// An UNKNOWN outcome cannot be downgraded to NOT_APPLIED.
///
/// # Errors
/// TBV-025.
pub fn reject_unknown_as_not_applied(
    outcome_unknown: bool,
    not_applied_claim: bool,
) -> Result<(), TrustedBoundaryError> {
    if outcome_unknown && not_applied_claim {
        return Err(TrustedBoundaryError::UnknownDowngradedToNotApplied {
            detail: "UNKNOWN outcome cannot be inferred as NOT_APPLIED (TBV-025)".to_string(),
        });
    }
    Ok(())
}

/// A missing receipt requires an explicit recovery verdict, never an
/// automatic "not executed" conclusion.
///
/// # Errors
/// TBV-026.
pub fn require_recovery_evidence(
    receipt_present: bool,
    recovery_evidence_present: bool,
) -> Result<(), TrustedBoundaryError> {
    if !receipt_present && !recovery_evidence_present {
        return Err(TrustedBoundaryError::RecoveryFactInsufficient {
            detail: "missing receipt without recovery evidence stays UNKNOWN (TBV-026)".to_string(),
        });
    }
    Ok(())
}
