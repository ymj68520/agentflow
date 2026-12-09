//! P29 protected capability domain isolation (INV-P29-01).
//!
//! A TEST_ONLY handle, snapshot or permit can never acquire production
//! execution authority merely because an API is callable, the types line up
//! or the fields match. The capability domain is not caller-declarable: it
//! is derived from the sealed permit provenance by a verification function,
//! and sealed into a [`VerifiedPermitDomain`] that carries a
//! [`TestModelAuthorityBoundary`] token no external crate can construct.
//!
//! The production domain remains structurally unreachable: the boundary
//! token's only constructors are `pub(crate)`, and the production elevation
//! guard always fails (PCV-001/006). This module adds the explicit,
//! end-to-end domain marker the P28 facts were missing (inventory GAP-5).

use crate::authority_source::{TestAuthoritySourceRegistry, VerifiedAuthoritySnapshotHandle};
use crate::pcv::PermitConsumptionError;
use crate::stream::{ProtectedAppendPermit, ProtectedPermitProvenance};
use crate::tbv::TrustedBoundaryError;

/// Marker carried by TEST_ONLY capability-domain facts.
pub const TEST_ONLY_CAPABILITY_DOMAIN: &str = "TEST_ONLY_CAPABILITY_DOMAIN";
/// Marker carried by crate-internal authority-issued capability facts.
pub const AUTHORITY_ISSUED_CAPABILITY_DOMAIN: &str = "AUTHORITY_ISSUED_CAPABILITY_DOMAIN";

/// The capability domain one protected write belongs to. The variants are
/// observable, but no protected entry accepts a caller-constructed domain as
/// authority: every sealed domain value must come from a verify function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectedCapabilityDomain {
    /// Deterministic in-process test model, backed by a TEST_ONLY registry.
    TestOnly,
    /// Crate-internal operation issuer (repair/correction/pre-action path).
    AuthorityIssued,
}

impl ProtectedCapabilityDomain {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TestOnly => TEST_ONLY_CAPABILITY_DOMAIN,
            Self::AuthorityIssued => AUTHORITY_ISSUED_CAPABILITY_DOMAIN,
        }
    }

    /// Whether this is the test-only domain.
    #[must_use]
    pub const fn is_test_only(self) -> bool {
        matches!(self, Self::TestOnly)
    }

    /// P33: parse the stable token produced by [`Self::as_str`]. Any unknown
    /// token fails closed rather than defaulting to a domain.
    ///
    /// # Errors
    /// AUV-006-shaped rejection on an unrecognized domain token.
    pub fn from_token(token: &str) -> Result<Self, crate::AuditError> {
        match token {
            TEST_ONLY_CAPABILITY_DOMAIN => Ok(Self::TestOnly),
            AUTHORITY_ISSUED_CAPABILITY_DOMAIN => Ok(Self::AuthorityIssued),
            other => Err(crate::AuditError::HashMaterialMismatch {
                detail: format!("unknown protected capability domain token {other:?}"),
            }),
        }
    }
}

/// Compile-time owner boundary for the test model. The private unit field and
/// the `pub(crate)` constructors mean an external release dependent can name
/// the type but never create a value, so any entry requiring this token is
/// unreachable outside the crate's controlled verification paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestModelAuthorityBoundary {
    _private: (),
}

impl TestModelAuthorityBoundary {
    /// Crate-internal mint for the boundary token.
    pub(crate) fn mint() -> Self {
        Self { _private: () }
    }
}

/// A sealed capability domain verdict for one permit. Private fields: the
/// only constructors are the test-registry verifier and the crate-internal
/// authority verifier, so the domain can never be self-declared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPermitDomain {
    domain: ProtectedCapabilityDomain,
    source_identity: String,
    source_revision: u64,
    registry_identity: String,
    boundary: TestModelAuthorityBoundary,
}

impl VerifiedPermitDomain {
    /// The verified capability domain.
    #[must_use]
    pub const fn domain(&self) -> ProtectedCapabilityDomain {
        self.domain
    }

    /// Authority source identity backing the verdict.
    #[must_use]
    pub fn source_identity(&self) -> &str {
        &self.source_identity
    }

    /// Source revision observed at verification.
    #[must_use]
    pub const fn source_revision(&self) -> u64 {
        self.source_revision
    }

    /// Registry that resolved the permit (test model only).
    #[must_use]
    pub fn registry_identity(&self) -> &str {
        &self.registry_identity
    }

    /// Owner-boundary token proving controlled verification.
    #[must_use]
    pub const fn boundary(&self) -> &TestModelAuthorityBoundary {
        &self.boundary
    }
}

/// Maps a trusted-boundary resolution failure onto the P29 consumption
/// vocabulary without rewriting the original TBV code.
pub(crate) fn map_resolution_public(error: &TrustedBoundaryError) -> PermitConsumptionError {
    match error.code() {
        "TBV-006" => PermitConsumptionError::ForeignRegistryHandle,
        "TBV-005" => PermitConsumptionError::StaleAuthorityHandle,
        "TBV-001" => PermitConsumptionError::TestCapabilityElevation,
        // TBV-010 and any other resolution failure bind at the registry edge.
        _ => PermitConsumptionError::HandleRegistryBindingMissing,
    }
}

/// Verifies a TEST_ONLY permit against its live registry. The handle must
/// resolve to the registry's current revision, so a stale or foreign handle
/// fails closed at the consumption point rather than at issuance (closes
/// inventory GAP-3).
///
/// # Errors
/// PCV-005 when the permit is not test-only; PCV-007/008/012 on resolution.
pub fn verify_test_permit_domain(
    permit: &ProtectedAppendPermit,
    registry: &TestAuthoritySourceRegistry,
    handle: &VerifiedAuthoritySnapshotHandle,
) -> Result<VerifiedPermitDomain, PermitConsumptionError> {
    if permit.provenance() != ProtectedPermitProvenance::TestOnlyHandle {
        return Err(PermitConsumptionError::TestFactMasqueradesAuthority);
    }
    // Live resolution is the authority read; the handle value alone proves
    // nothing. The snapshot is intentionally dropped: only the verdict and
    // the current revision are sealed into the domain.
    registry
        .resolve_current(handle)
        .map_err(|error| map_resolution_public(&error))?;
    Ok(VerifiedPermitDomain {
        domain: ProtectedCapabilityDomain::TestOnly,
        source_identity: handle.source_identity().as_str().to_string(),
        source_revision: handle.source_revision().raw(),
        registry_identity: registry.identity().as_str().to_string(),
        boundary: TestModelAuthorityBoundary::mint(),
    })
}

/// Verifies a crate-internal authority-issued permit against the current
/// authority state its issuer holds. External crates cannot mint
/// authority-issued permits, so this constructor is crate-internal.
///
/// # Errors
/// PCV-005 on a test-only permit presented to the authority path; PCV-017
/// when the bound revision no longer matches the current authority.
pub(crate) fn verify_authority_domain(
    permit: &ProtectedAppendPermit,
    current_revision: u64,
    source_identity: &str,
) -> Result<VerifiedPermitDomain, PermitConsumptionError> {
    if permit.provenance() != ProtectedPermitProvenance::AuthorityIssued {
        return Err(PermitConsumptionError::TestFactMasqueradesAuthority);
    }
    if permit.binding().authority_revision() != current_revision {
        return Err(PermitConsumptionError::StaleAuthorityRevision);
    }
    Ok(VerifiedPermitDomain {
        domain: ProtectedCapabilityDomain::AuthorityIssued,
        source_identity: source_identity.to_string(),
        source_revision: current_revision,
        registry_identity: format!("authority-issuer:{source_identity}"),
        boundary: TestModelAuthorityBoundary::mint(),
    })
}

/// Rejects any claim that a test-domain fact is production authority.
///
/// # Errors
/// PCV-001 when a production elevation is claimed without a production root.
pub fn reject_test_capability_elevation(
    claims_production_authority: bool,
) -> Result<(), PermitConsumptionError> {
    if claims_production_authority {
        return Err(PermitConsumptionError::TestCapabilityElevation);
    }
    Ok(())
}

/// The production capability domain has no constructor; naming the blocked
/// path always returns PCV-006.
///
/// # Errors
/// PCV-006 always.
pub fn claim_production_domain() -> Result<VerifiedPermitDomain, PermitConsumptionError> {
    Err(PermitConsumptionError::ProductionDomainUnreachable)
}

/// P29 additional internal security fact planes (spec §9). These supplement
/// the P27 seven planes without modifying them or the canonical journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CapabilityFactPlane {
    /// The permit's capability provenance was independently verified.
    CapabilityProvenance,
    /// The operation binding verdict at consumption.
    OperationBindingVerdict,
    /// The permit consumption fact (single-use ledger entry).
    PermitConsumptionFact,
}

impl CapabilityFactPlane {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CapabilityProvenance => "CAPABILITY_PROVENANCE",
            Self::OperationBindingVerdict => "OPERATION_BINDING_VERDICT",
            Self::PermitConsumptionFact => "PERMIT_CONSUMPTION_FACT",
        }
    }

    /// All three P29 planes.
    pub const ALL: [Self; 3] = [
        Self::CapabilityProvenance,
        Self::OperationBindingVerdict,
        Self::PermitConsumptionFact,
    ];
}

/// One independently evidenced capability fact row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityFactRow {
    plane: CapabilityFactPlane,
    evidence_reference: String,
    observed: bool,
}

impl CapabilityFactRow {
    /// The fact plane.
    #[must_use]
    pub const fn plane(&self) -> CapabilityFactPlane {
        self.plane
    }

    /// Independent evidence reference.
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

/// A table of the three P29 capability facts. An empty evidence reference is
/// rejected so a missing fact can never be silently recorded as observed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CapabilityFactTable {
    rows: Vec<CapabilityFactRow>,
}

impl CapabilityFactTable {
    /// Creates an empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one independently evidenced capability fact.
    ///
    /// # Errors
    /// PCV-027 when the evidence reference is empty.
    pub fn record(
        &mut self,
        plane: CapabilityFactPlane,
        evidence_reference: &str,
        observed: bool,
    ) -> Result<(), PermitConsumptionError> {
        if evidence_reference.is_empty() {
            return Err(PermitConsumptionError::UnknownRecoveryVerdictRequired);
        }
        self.rows.push(CapabilityFactRow {
            plane,
            evidence_reference: evidence_reference.to_string(),
            observed,
        });
        Ok(())
    }

    /// All recorded rows.
    #[must_use]
    pub fn rows(&self) -> &[CapabilityFactRow] {
        &self.rows
    }

    /// Whether an observed fact exists on one plane.
    #[must_use]
    pub fn has_observed(&self, plane: CapabilityFactPlane) -> bool {
        self.rows
            .iter()
            .any(|row| row.plane == plane && row.observed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resolver::AuthoritySnapshot;
    use crate::stream::ProtectedAppendPermit;

    fn authority_permit() -> ProtectedAppendPermit {
        ProtectedAppendPermit::for_repair(
            "proof-unit",
            "op-unit",
            "stream-unit",
            1,
            "material-unit",
        )
    }

    #[test]
    fn authority_permit_rejected_on_the_test_domain_path() {
        // PCV-005: an authority-issued permit cannot be verified as test-only.
        let mut registry = TestAuthoritySourceRegistry::new("unit-domain");
        registry.publish(AuthoritySnapshot::new(1));
        let handle = registry.issue_handle(None).unwrap();
        let permit = authority_permit();
        let error = verify_test_permit_domain(&permit, &registry, &handle).unwrap_err();
        assert_eq!(error.code(), "PCV-005");
    }

    #[test]
    fn authority_domain_verifies_against_current_revision() {
        let permit = authority_permit();
        let domain = verify_authority_domain(&permit, 1, "unit-issuer").unwrap();
        assert_eq!(domain.domain(), ProtectedCapabilityDomain::AuthorityIssued);
        let stale = verify_authority_domain(&permit, 2, "unit-issuer").unwrap_err();
        assert_eq!(stale.code(), "PCV-017");
    }
}
