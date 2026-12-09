//! Primary evidence authority resolver (P19 task §4/§5).
//!
//! A well-formed [`PrimaryEvidenceRef`] plus a self-consistent digest only
//! reaches [`EvidenceResolutionLevel::DigestSelfConsistent`]. Authority
//! requires resolving a real object from a trusted snapshot and binding it
//! to the run/epoch/scope context. Untrusted callers cannot upgrade their
//! own strings: the resolver owns the authoritative object set.

use crate::evidence::{EVIDENCE_SOURCE_INVENTORY, PrimaryEvidenceRef};
use crate::hardening::{EvidenceResolutionLevel, HardeningError};
use crate::stream::AuditStreamKey;
use std::collections::BTreeMap;

/// Marker proving a snapshot is test-only; there is no constructor for a
/// production authority store in this crate.
pub const TEST_ONLY_AUTHORITY_SNAPSHOT: &str = "TEST_ONLY_AUTHORITY_SNAPSHOT";

/// The state of one authoritative object inside a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityObjectState {
    /// Usable for resolution.
    Active,
    /// Explicitly revoked.
    Revoked,
    /// Past its validity revision.
    Expired,
}

impl AuthorityObjectState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            AuthorityObjectState::Active => "ACTIVE",
            AuthorityObjectState::Revoked => "REVOKED",
            AuthorityObjectState::Expired => "EXPIRED",
        }
    }
}

/// One authoritative primary-evidence object registered in a snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorityObject {
    /// Evidence kind, must match an inventory row.
    pub evidence_kind: String,
    /// Stable object identity.
    pub identity_reference: String,
    /// Owning crate, must match the inventory.
    pub source_crate: String,
    /// Named authority source (not a free-form caller string).
    pub authority_source: String,
    /// Snapshot revision at which the object is valid.
    pub revision: u64,
    /// Expected material digest (draft SHA-256).
    pub material_digest_hex: String,
    /// Bound run identity.
    pub run_id: String,
    /// Bound execution epoch.
    pub execution_epoch: u64,
    /// Bound grant/action scope.
    pub grant_scope: String,
    /// Producing component identity.
    pub producer: String,
    /// Current object state.
    pub state: AuthorityObjectState,
}

/// The run/epoch/scope/fence context a resolution is evaluated against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceResolutionContext {
    /// Run the action belongs to.
    pub run_id: String,
    /// Current execution epoch.
    pub execution_epoch: u64,
    /// Current owner generation (fence).
    pub owner_generation: u64,
    /// Scope the evidence must authorize.
    pub required_scope: String,
    /// Snapshot revision the caller holds.
    pub snapshot_revision: u64,
}

/// The verdict of one resolution attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceAuthorityVerdict {
    /// Maximum level reached.
    pub level: EvidenceResolutionLevel,
    /// Stable error code when authority is not reached, empty otherwise.
    pub error_code: Option<&'static str>,
    /// Human-readable reason.
    pub reason: String,
    /// Identity of the resolved object when applicable.
    pub resolved_identity: Option<String>,
}

impl EvidenceAuthorityVerdict {
    fn rejected(
        level: EvidenceResolutionLevel,
        error: &HardeningError,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            level,
            error_code: Some(error.code()),
            reason: reason.into(),
            resolved_identity: None,
        }
    }

    fn granted(
        level: EvidenceResolutionLevel,
        identity: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            level,
            error_code: None,
            reason: reason.into(),
            resolved_identity: Some(identity.into()),
        }
    }
}

/// A deterministic, test-only authority snapshot. The `marker` field is
/// the only construction path, so a snapshot can never be presented as a
/// cross-process production authority store.
#[derive(Debug, Clone)]
pub struct AuthoritySnapshot {
    /// Fixed test-only marker.
    pub marker: &'static str,
    /// Monotonic snapshot revision.
    pub revision: u64,
    objects: BTreeMap<(String, String), AuthorityObject>,
}

impl AuthoritySnapshot {
    /// Creates an empty snapshot at a revision.
    #[must_use]
    pub fn new(revision: u64) -> Self {
        Self {
            marker: TEST_ONLY_AUTHORITY_SNAPSHOT,
            revision,
            objects: BTreeMap::new(),
        }
    }

    /// Registers one authoritative object.
    pub fn register(&mut self, object: AuthorityObject) {
        self.objects.insert(
            (
                object.evidence_kind.clone(),
                object.identity_reference.clone(),
            ),
            object,
        );
    }

    /// Looks up an object.
    #[must_use]
    pub fn object(
        &self,
        evidence_kind: &str,
        identity_reference: &str,
    ) -> Option<&AuthorityObject> {
        self.objects
            .get(&(evidence_kind.to_string(), identity_reference.to_string()))
    }

    /// Number of registered objects.
    #[must_use]
    pub fn object_count(&self) -> usize {
        self.objects.len()
    }
}

/// The resolver abstraction. Implementations must source objects from a
/// trusted provider, never from caller-supplied strings.
pub trait PrimaryEvidenceResolver {
    /// Resolves one reference against a context.
    fn resolve(
        &self,
        reference: &PrimaryEvidenceRef,
        context: &EvidenceResolutionContext,
    ) -> EvidenceAuthorityVerdict;
}

/// Snapshot-backed resolver used by the deterministic internal model.
#[derive(Debug)]
pub struct SnapshotEvidenceResolver<'a> {
    snapshot: &'a AuthoritySnapshot,
}

impl<'a> SnapshotEvidenceResolver<'a> {
    /// Binds the resolver to one authority snapshot.
    #[must_use]
    pub fn new(snapshot: &'a AuthoritySnapshot) -> Self {
        Self { snapshot }
    }

    fn inventory_row(
        evidence_kind: &str,
        source_crate: &str,
    ) -> Option<&'static crate::evidence::EvidenceSourceRow> {
        EVIDENCE_SOURCE_INVENTORY
            .iter()
            .find(|row| row.evidence_kind == evidence_kind && row.source_crate == source_crate)
    }
}

impl PrimaryEvidenceResolver for SnapshotEvidenceResolver<'_> {
    fn resolve(
        &self,
        reference: &PrimaryEvidenceRef,
        context: &EvidenceResolutionContext,
    ) -> EvidenceAuthorityVerdict {
        // Level 1: structural well-formedness is guaranteed by the type.
        // Level 2: the reference digest is self-consistent by construction;
        // self-consistency alone must never imply authority.
        let well_formed = EvidenceResolutionLevel::ReferenceWellFormed;

        // Unknown evidence kind or unregistered source crate.
        let Some(inventory_row) =
            Self::inventory_row(&reference.evidence_kind, &reference.source_crate)
        else {
            return EvidenceAuthorityVerdict::rejected(
                well_formed,
                &HardeningError::EvidenceRefWithoutAuthority {
                    detail: String::new(),
                },
                format!(
                    "unknown evidence type {}@{}",
                    reference.evidence_kind, reference.source_crate
                ),
            );
        };
        if inventory_row.schema_status == crate::evidence::MISSING_PRIMARY_EVIDENCE_SOURCE {
            return EvidenceAuthorityVerdict::rejected(
                well_formed,
                &HardeningError::EvidenceRefWithoutAuthority {
                    detail: String::new(),
                },
                "RunAdmissionRecord has no primary source and cannot resolve",
            );
        }

        // Stale snapshot: the caller's revision must match the trusted one.
        if context.snapshot_revision != self.snapshot.revision {
            return EvidenceAuthorityVerdict::rejected(
                EvidenceResolutionLevel::DigestSelfConsistent,
                &HardeningError::StaleAuthoritySnapshot {
                    detail: String::new(),
                },
                format!(
                    "snapshot revision {} != trusted {}",
                    context.snapshot_revision, self.snapshot.revision
                ),
            );
        }

        // Level 3: a real authoritative object must exist.
        let Some(object) = self
            .snapshot
            .object(&reference.evidence_kind, &reference.identity_reference)
        else {
            return EvidenceAuthorityVerdict::rejected(
                EvidenceResolutionLevel::DigestSelfConsistent,
                &HardeningError::EvidenceRefWithoutAuthority {
                    detail: String::new(),
                },
                "no authoritative object registered for the reference",
            );
        };

        // Authority source must match the inventory's owning crate.
        if object.source_crate != reference.source_crate {
            return EvidenceAuthorityVerdict::rejected(
                EvidenceResolutionLevel::DigestSelfConsistent,
                &HardeningError::AuthoritySourceMismatch {
                    detail: String::new(),
                },
                "object source crate does not match the reference",
            );
        }

        // Digest must match the authoritative object's material — this is
        // strictly stronger than self-consistency.
        if object.material_digest_hex != reference.evidence_digest.as_hex() {
            return EvidenceAuthorityVerdict::rejected(
                EvidenceResolutionLevel::DigestSelfConsistent,
                &HardeningError::AuthorityDigestMismatch {
                    detail: String::new(),
                },
                "reference digest does not match the authoritative object",
            );
        }

        // Revoked/expired authority is unusable regardless of digest.
        if object.state != AuthorityObjectState::Active {
            return EvidenceAuthorityVerdict::rejected(
                EvidenceResolutionLevel::AuthoritativeObjectResolved,
                &HardeningError::StaleAuthoritySnapshot {
                    detail: String::new(),
                },
                format!("authority object is {}", object.state.as_str()),
            );
        }

        // Level 4: context binding — run, epoch, scope and producer.
        if object.run_id != context.run_id || object.execution_epoch != context.execution_epoch {
            return EvidenceAuthorityVerdict::rejected(
                EvidenceResolutionLevel::AuthoritativeObjectResolved,
                &HardeningError::ContextBindingMismatch {
                    detail: String::new(),
                },
                "run/epoch binding does not match the resolution context",
            );
        }
        if object.grant_scope != context.required_scope {
            return EvidenceAuthorityVerdict::rejected(
                EvidenceResolutionLevel::AuthoritativeObjectResolved,
                &HardeningError::ContextBindingMismatch {
                    detail: String::new(),
                },
                "grant scope does not match the required action scope",
            );
        }
        if object.authority_source.is_empty() || object.producer.is_empty() {
            return EvidenceAuthorityVerdict::rejected(
                EvidenceResolutionLevel::AuthoritativeObjectResolved,
                &HardeningError::AuthoritySourceMismatch {
                    detail: String::new(),
                },
                "authority source or producer is unspecified",
            );
        }

        EvidenceAuthorityVerdict::granted(
            EvidenceResolutionLevel::AuthorityAndContextVerified,
            object.identity_reference.clone(),
            format!(
                "resolved via {} at snapshot revision {}",
                object.authority_source, self.snapshot.revision
            ),
        )
    }
}

/// Guard used by repair/correction paths: only authority-sufficient
/// verdicts may back a repair.
///
/// # Errors
/// AHV-016 when the verdict is below the resolved level.
pub fn require_resolved_evidence(verdict: &EvidenceAuthorityVerdict) -> Result<(), HardeningError> {
    if verdict.level.authority_sufficient() && verdict.error_code.is_none() {
        Ok(())
    } else {
        Err(HardeningError::RepairFabricatesEvidence {
            detail: format!(
                "repair requires resolved primary evidence, got level {} ({})",
                verdict.level.as_str(),
                verdict.reason
            ),
        })
    }
}

/// Binds an audit stream to the authority boundary it accepts evidence
/// from. Used by hardening checks to keep stream/scope crossing explicit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamAuthorityBinding {
    /// Stream whose evidence is bounded.
    pub stream: AuditStreamKey,
    /// Authority source allowed to feed it.
    pub authority_source: String,
    /// Retention scope label.
    pub retention_scope: String,
}
