//! Primary security evidence references and the evidence source inventory.
//!
//! Audit only *references* primary evidence (v6 §24.20): a
//! [`PrimaryEvidenceRef`] cannot issue a grant, act as a bearer capability or
//! fill in a missing source. Run admission has no formal machine contract
//! yet, so its row is explicitly `MISSING_PRIMARY_EVIDENCE_SOURCE`.

use crate::AuditError;
use crate::integrity::DraftAuditDigest;

/// Marker for evidence whose primary source does not exist yet.
pub const MISSING_PRIMARY_EVIDENCE_SOURCE: &str = "MISSING_PRIMARY_EVIDENCE_SOURCE";

/// Durability maturity of one evidence source (P18 task §4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceDurability {
    /// Observed in an in-memory internal model.
    InternalEvidenceObserved,
    /// Committed inside the in-process model transaction (clone-and-swap).
    PrimaryEvidenceCommittedInModel,
    /// A real cross-process durable commit (never claimable in P18).
    PrimaryEvidenceDurableVerified,
}

impl EvidenceDurability {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            EvidenceDurability::InternalEvidenceObserved => "INTERNAL_EVIDENCE_OBSERVED",
            EvidenceDurability::PrimaryEvidenceCommittedInModel => {
                "PRIMARY_EVIDENCE_COMMITTED_IN_MODEL"
            }
            EvidenceDurability::PrimaryEvidenceDurableVerified => {
                "PRIMARY_EVIDENCE_DURABLE_VERIFIED"
            }
        }
    }
}

/// The authority plane that owns one evidence kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityPlane {
    /// Policy/authorization decisions.
    Authorization,
    /// Execution-security (grants, dispatch, receipts).
    ExecutionSecurity,
    /// Run ownership and writer fencing.
    Coordination,
    /// Accounting / budget.
    Accounting,
    /// Run admission (no machine contract yet).
    Admission,
}

impl AuthorityPlane {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            AuthorityPlane::Authorization => "AUTHORIZATION",
            AuthorityPlane::ExecutionSecurity => "EXECUTION_SECURITY",
            AuthorityPlane::Coordination => "COORDINATION",
            AuthorityPlane::Accounting => "ACCOUNTING",
            AuthorityPlane::Admission => "ADMISSION",
        }
    }
}

/// One row of the evidence source inventory (P18 task §4.2, twelve
/// attributes). Rows describe real types in the shipping internal crates;
/// none of them is an audit-owned truth.
#[derive(Debug, Clone, Copy)]
pub struct EvidenceSourceRow {
    /// Evidence kind name.
    pub evidence_kind: &'static str,
    /// Owning crate.
    pub source_crate: &'static str,
    /// Concrete source type.
    pub source_type: &'static str,
    /// Owning authority plane.
    pub authority_plane: AuthorityPlane,
    /// Where the value is created.
    pub creation_boundary: &'static str,
    /// How the identity is referenced.
    pub identity_reference: &'static str,
    /// What integrity evidence the source carries.
    pub integrity_evidence: &'static str,
    /// Current durability class.
    pub durability_status: EvidenceDurability,
    /// What authorization the evidence depends on.
    pub authorization_dependency: &'static str,
    /// Role of the corresponding audit projection.
    pub audit_projection_role: &'static str,
    /// Machine schema status.
    pub schema_status: &'static str,
    /// Blocking gap, or "none".
    pub blocking_gap: &'static str,
}

/// The P18 evidence source inventory. Every row is grounded in a type that
/// exists in the named crate; the RunAdmissionRecord row is the only
/// missing-source row.
pub const EVIDENCE_SOURCE_INVENTORY: &[EvidenceSourceRow] = &[
    EvidenceSourceRow {
        evidence_kind: "EffectIntent",
        source_crate: "af-effect-runtime",
        source_type: "intent::ExactEffectIntent",
        authority_plane: AuthorityPlane::Authorization,
        creation_boundary: "exact intent construction before policy evaluation",
        identity_reference: "intent id + subject + operation",
        integrity_evidence: "in-process immutable struct",
        durability_status: EvidenceDurability::InternalEvidenceObserved,
        authorization_dependency: "authenticated subject and delegation chain",
        audit_projection_role: "narrative reference to the requested effect",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "none",
    },
    EvidenceSourceRow {
        evidence_kind: "PolicyDecision",
        source_crate: "af-effect-runtime",
        source_type: "policy::PolicyDecision",
        authority_plane: AuthorityPlane::Authorization,
        creation_boundary: "PDP FakePolicyEvaluator/RecordingPolicyEvaluator",
        identity_reference: "policy request hash + decision ordinal",
        integrity_evidence: "decision enum with obligations",
        durability_status: EvidenceDurability::PrimaryEvidenceCommittedInModel,
        authorization_dependency: "policy evaluator input set",
        audit_projection_role: "authorization history reference",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "no production PDP",
    },
    EvidenceSourceRow {
        evidence_kind: "DelegationGrant",
        source_crate: "af-effect-runtime",
        source_type: "authority::DelegationGrant",
        authority_plane: AuthorityPlane::Authorization,
        creation_boundary: "delegation chain evaluation with attenuation",
        identity_reference: "delegation chain node id",
        integrity_evidence: "AuthorityCeiling bounds checked at issue",
        durability_status: EvidenceDurability::InternalEvidenceObserved,
        authorization_dependency: "principal authority and grant state",
        audit_projection_role: "delegation history reference",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "none",
    },
    EvidenceSourceRow {
        evidence_kind: "ObligationEvidence",
        source_crate: "af-effect-runtime",
        source_type: "policy::ObligationEvidence",
        authority_plane: AuthorityPlane::Authorization,
        creation_boundary: "obligation state transitions in ObligationStore",
        identity_reference: "obligation id + state",
        integrity_evidence: "state enum transition model",
        durability_status: EvidenceDurability::InternalEvidenceObserved,
        authorization_dependency: "the PolicyDecision that imposed it",
        audit_projection_role: "compliance narrative reference",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "none",
    },
    EvidenceSourceRow {
        evidence_kind: "EffectGrant",
        source_crate: "af-effect-runtime",
        source_type: "grant::EffectGrant",
        authority_plane: AuthorityPlane::ExecutionSecurity,
        creation_boundary: "eight-facet grant gate after permit decision",
        identity_reference: "grant id + intent reference",
        integrity_evidence: "grant evaluation record",
        durability_status: EvidenceDurability::PrimaryEvidenceCommittedInModel,
        authorization_dependency: "PolicyDecision::Permit and all facet checks",
        audit_projection_role: "grant issuance narrative; audit never issues grants",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "none",
    },
    EvidenceSourceRow {
        evidence_kind: "ProviderDispatchRecord",
        source_crate: "af-effect-runtime",
        source_type: "dispatch::ProviderDispatchRecord",
        authority_plane: AuthorityPlane::ExecutionSecurity,
        creation_boundary: "single adapter dispatch gate",
        identity_reference: "dispatch id + grant reference",
        integrity_evidence: "DispatchLog append record",
        durability_status: EvidenceDurability::PrimaryEvidenceCommittedInModel,
        authorization_dependency: "an issued EffectGrant",
        audit_projection_role: "dispatch history reference",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "none",
    },
    EvidenceSourceRow {
        evidence_kind: "EffectReceipt",
        source_crate: "af-effect-runtime",
        source_type: "receipt::EffectReceipt",
        authority_plane: AuthorityPlane::ExecutionSecurity,
        creation_boundary: "observed reality after dispatch, incl. STILL_UNKNOWN",
        identity_reference: "receipt id + dispatch reference",
        integrity_evidence: "ObservedReality enum + quarantine path",
        durability_status: EvidenceDurability::PrimaryEvidenceCommittedInModel,
        authorization_dependency: "the dispatch record it observes",
        audit_projection_role: "receipt narrative; UNKNOWN is never rewritten by audit",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "none",
    },
    EvidenceSourceRow {
        evidence_kind: "RunOwnershipAndFenceEvidence",
        source_crate: "af-durability / af-coordination-runtime",
        source_type: "fencing::RunOwnershipRecord, JournalWriterFence; ownership::Takeover",
        authority_plane: AuthorityPlane::Coordination,
        creation_boundary: "linearized ownership acquisition and fence validation",
        identity_reference: "RunOwnerGeneration + fence token",
        integrity_evidence: "monotonic generation, STALE_OWNER rejection",
        durability_status: EvidenceDurability::PrimaryEvidenceCommittedInModel,
        authorization_dependency: "the ownership coordinator",
        audit_projection_role: "ownership transition narrative",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "no cross-process durable storage",
    },
    EvidenceSourceRow {
        evidence_kind: "ResourceHandleBinding",
        source_crate: "af-effect-runtime",
        source_type: "resource::ResourceHandle",
        authority_plane: AuthorityPlane::ExecutionSecurity,
        creation_boundary: "handle issuance under CapabilityCeiling",
        identity_reference: "handle id + resource identity",
        integrity_evidence: "HandleState lifecycle",
        durability_status: EvidenceDurability::InternalEvidenceObserved,
        authorization_dependency: "grant resource facet",
        audit_projection_role: "resource access narrative reference",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "none",
    },
    EvidenceSourceRow {
        evidence_kind: "BudgetUsageEvidence",
        source_crate: "af-effect-runtime",
        source_type: "budget::UsageEvidence, Reservation",
        authority_plane: AuthorityPlane::Accounting,
        creation_boundary: "SemanticBudget reserve/settle",
        identity_reference: "reservation id + budget id",
        integrity_evidence: "ReservationState transition",
        durability_status: EvidenceDurability::InternalEvidenceObserved,
        authorization_dependency: "budget facet of the grant",
        audit_projection_role: "accounting narrative; not a replacement Usage Ledger",
        schema_status: "INTERNAL_NON_WIRE",
        blocking_gap: "none",
    },
    EvidenceSourceRow {
        evidence_kind: "RunAdmissionRecord",
        source_crate: "(none)",
        source_type: "(unmaterialized)",
        authority_plane: AuthorityPlane::Admission,
        creation_boundary: "formal run admission machine contract absent",
        identity_reference: "n/a",
        integrity_evidence: "n/a",
        durability_status: EvidenceDurability::InternalEvidenceObserved,
        authorization_dependency: "future admission pipeline",
        audit_projection_role: "blocked: no narrative may be synthesized",
        schema_status: MISSING_PRIMARY_EVIDENCE_SOURCE,
        blocking_gap: MISSING_PRIMARY_EVIDENCE_SOURCE,
    },
];

/// Substrings that must never appear in audit narrative material.
pub const SENSITIVE_MARKERS: &[&str] = &[
    "raw_credential",
    "bearer_token",
    "secret_material",
    "bearer_capability",
    "private_key",
];

/// A typed reference to primary evidence. It carries no authority: there is
/// no method that issues a grant or opens access.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PrimaryEvidenceRef {
    /// Evidence kind, must match an inventory row.
    pub evidence_kind: String,
    /// Source crate, must match the inventory.
    pub source_crate: String,
    /// Opaque identity of the referenced primary object.
    pub identity_reference: String,
    /// Draft digest of the referenced material (non-HashV1).
    pub evidence_digest: DraftAuditDigest,
}

impl PrimaryEvidenceRef {
    /// Builds and validates a reference against the inventory.
    ///
    /// # Errors
    /// AUV-002 on unknown evidence type, missing-source rows or sensitive
    /// narrative material; AUV-006 on digest problems.
    pub fn new(
        evidence_kind: &str,
        source_crate: &str,
        identity_reference: &str,
        evidence_digest_hex: &str,
    ) -> Result<Self, AuditError> {
        let row = EVIDENCE_SOURCE_INVENTORY
            .iter()
            .find(|row| row.evidence_kind == evidence_kind && row.source_crate == source_crate)
            .ok_or_else(|| AuditError::AuditMasqueradesPrimaryEvidence {
                detail: format!("unknown evidence type {evidence_kind}@{source_crate}"),
            })?;
        if row.schema_status == MISSING_PRIMARY_EVIDENCE_SOURCE {
            return Err(AuditError::AuditMasqueradesPrimaryEvidence {
                detail: format!(
                    "{evidence_kind} has no primary source; audit narrative cannot be synthesized"
                ),
            });
        }
        screen_sensitive(identity_reference)?;
        let evidence_digest = DraftAuditDigest::from_hex(evidence_digest_hex)?;
        Ok(Self {
            evidence_kind: evidence_kind.to_string(),
            source_crate: source_crate.to_string(),
            identity_reference: identity_reference.to_string(),
            evidence_digest,
        })
    }

    /// Verifies that a presented digest matches the reference.
    ///
    /// # Errors
    /// AUV-006 on mismatch.
    pub fn verify_digest(&self, presented_hex: &str) -> Result<(), AuditError> {
        if self.evidence_digest.as_hex() == presented_hex {
            Ok(())
        } else {
            Err(AuditError::HashMaterialMismatch {
                detail: format!(
                    "evidence digest mismatch for {} ref {}",
                    self.evidence_kind, self.identity_reference
                ),
            })
        }
    }
}

/// Sensitive-material screen (P18 task §8.4/§4.3).
///
/// # Errors
/// AUV-002 when narrative material contains a forbidden marker.
pub fn screen_sensitive(material: &str) -> Result<(), AuditError> {
    let lowered = material.to_lowercase();
    for marker in SENSITIVE_MARKERS {
        if lowered.contains(marker) {
            return Err(AuditError::AuditMasqueradesPrimaryEvidence {
                detail: format!("audit narrative must not carry sensitive material ({marker})"),
            });
        }
    }
    Ok(())
}

/// Inventory guard used by the spec validator: exactly one missing-source
/// row exists and no row claims durable verification.
#[must_use]
pub fn inventory_integrity() -> (usize, usize) {
    let missing = EVIDENCE_SOURCE_INVENTORY
        .iter()
        .filter(|row| row.schema_status == MISSING_PRIMARY_EVIDENCE_SOURCE)
        .count();
    let durable_claims = EVIDENCE_SOURCE_INVENTORY
        .iter()
        .filter(|row| row.durability_status == EvidenceDurability::PrimaryEvidenceDurableVerified)
        .count();
    (missing, durable_claims)
}
