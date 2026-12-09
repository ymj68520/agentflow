//! P28 full-binding model commit closure (INV-P28-02).
//!
//! Encoding validation (the strict commitment parser accepting a well-formed
//! `bound-v2:` key) is not authorization: a syntactically legal key whose
//! digest was computed from a different binding must never create a model
//! commit fact. [`VerifiedCommitTarget`] binds one
//! [`crate::precommit_gate::VerifiedPreCommitRecord`] to one concrete live
//! stream record (identity, sequence, core fingerprint and binding
//! commitment), so a verified object cannot be replayed against another
//! record, stream or transaction.

use crate::commitment_canonical::parse_bound_v2_key;
use crate::pav::ProtectedAppendValidationError;
use crate::precommit::PreCommitActionBinding;
use crate::precommit_gate::VerifiedPreCommitRecord;
use crate::stream::{AuditSeq, AuditStream};

/// Deterministic fingerprint of one record core's authorization material.
/// Two records with the same idempotency key but different type, evidence
/// or narrative produce different fingerprints (PAV-016).
#[must_use]
pub fn record_core_fingerprint(
    record_type: &str,
    evidence_identities: &[String],
    narrative_category: &str,
    idempotency_key: &str,
) -> String {
    let evidence = evidence_identities.join(";");
    crate::integrity::hash_frames(
        "af-audit-runtime/commit-target/1-draft",
        &[
            record_type.as_bytes(),
            evidence.as_bytes(),
            narrative_category.as_bytes(),
            idempotency_key.as_bytes(),
        ],
    )
    .as_hex()
    .to_string()
}

/// A sealed, target-bound full-binding verification for exactly one model
/// commit. Private fields; the only constructor reads the live stream and
/// recomputes every identity, so a historical verification cannot be
/// replayed against a different record (PAV-017). P29 additionally pins the
/// authority revision, the owning transaction identity and the head
/// observed at verification, so a moved revision, a cross-transaction reuse
/// or a changed live record fails revalidation (PCV-021..025).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedCommitTarget {
    stream_identity: String,
    seq: AuditSeq,
    record_key: String,
    record_fingerprint: String,
    binding_commitment: String,
    authority_revision: u64,
    transaction_identity: String,
    observed_head_seq: Option<u64>,
}

impl VerifiedCommitTarget {
    /// Verifies the full authorization binding against the live stream
    /// record before any model commit fact exists.
    ///
    /// # Errors
    /// PAV-014..020 on encoding/binding/target/identity violations.
    pub fn verify(
        stream: &AuditStream,
        seq: AuditSeq,
        verified: &VerifiedPreCommitRecord,
        binding: &PreCommitActionBinding,
        authority_revision: u64,
        transaction_identity: &str,
    ) -> Result<Self, ProtectedAppendValidationError> {
        use ProtectedAppendValidationError as E;
        // Encoding validation: the live key must be a canonical V2 key.
        let parsed = parse_bound_v2_key(verified.idempotency_key())
            .map_err(|_| E::EncodingWithoutBinding)?;
        // Authorization binding validation (distinct from encoding):
        // the embedded commitment must be the current binding's own digest.
        if binding.commitment() != verified.commitment_hex() {
            return Err(E::CommitmentBindingMismatch);
        }
        if parsed.full_commitment_hex != binding.commitment() {
            return Err(E::CommitmentBindingMismatch);
        }
        if parsed.append_identity != verified.append_identity() {
            return Err(E::AppendIdentityBindingMismatch);
        }
        // Target validation: the verified object must name a real record.
        let record = stream
            .records()
            .iter()
            .find(|candidate| candidate.envelope.seq == seq)
            .ok_or(E::CommitTargetMismatch)?;
        if record.envelope.stream.identity_material() != stream.key().identity_material() {
            return Err(E::CommitTargetMismatch);
        }
        if record.core.idempotency_key != verified.idempotency_key() {
            return Err(E::VerifiedObjectCrossRecordReuse);
        }
        if record.core.record_type != verified.record_type() {
            return Err(E::RecordCoreMismatch);
        }
        let evidence_identities: Vec<String> = record
            .core
            .primary_evidence_refs
            .iter()
            .map(|reference| reference.identity_reference.clone())
            .collect();
        let live_fingerprint = record_core_fingerprint(
            &record.core.record_type,
            &evidence_identities,
            &record.core.narrative_category,
            &record.core.idempotency_key,
        );
        let verified_fingerprint = record_core_fingerprint(
            verified.record_type(),
            &verified
                .evidence_identities()
                .iter()
                .map(std::string::ToString::to_string)
                .collect::<Vec<_>>(),
            verified.narrative_category(),
            verified.idempotency_key(),
        );
        if live_fingerprint != verified_fingerprint {
            return Err(E::RecordCoreMismatch);
        }
        Ok(Self {
            stream_identity: stream.key().identity_material(),
            seq,
            record_key: verified.idempotency_key().to_string(),
            record_fingerprint: live_fingerprint,
            binding_commitment: binding.commitment(),
            authority_revision,
            transaction_identity: transaction_identity.to_string(),
            observed_head_seq: stream.head().map(|head| head.seq.raw()),
        })
    }

    /// P29: authority revision pinned at target verification.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }

    /// P29: transaction identity that owns this target.
    #[must_use]
    pub fn transaction_identity(&self) -> &str {
        &self.transaction_identity
    }

    /// P29: head sequence observed when the target was verified.
    #[must_use]
    pub const fn observed_head_seq(&self) -> Option<u64> {
        self.observed_head_seq
    }

    /// P30: commit-time revalidation against the live stream and a *sealed*
    /// current-authority revision minted by a live registry resolution
    /// (INV-P30-03). A bare caller-supplied `u64` can no longer reach this
    /// path: historical facts stay valid after normal new appends, while a
    /// changed record, a moved revision or a foreign transaction invalidates
    /// a target (PCV-021..023).
    ///
    /// # Errors
    /// PCV-021 cross-transaction, PCV-022 stale revision, PCV-023 changed
    /// material or missing record, TIV-021 when the verdict lacks the
    /// TEST_ONLY authority marker.
    pub fn revalidate(
        &self,
        stream: &AuditStream,
        current: &crate::authority_source::CurrentAuthorityRevision,
        transaction_identity: &str,
    ) -> Result<(), crate::tiv::TransactionIntegrityError> {
        use crate::pcv::PermitConsumptionError as PCV;
        use crate::tiv::TransactionIntegrityError as TIV;
        if current.marker() != crate::authority_source::TEST_ONLY_AUTHORITY_SOURCE {
            return Err(TIV::CurrentAuthorityResolutionMissing);
        }
        if transaction_identity != self.transaction_identity {
            return Err(TIV::BindingRejection(
                PCV::CommitTargetReusedAcrossTransaction,
            ));
        }
        if current.revision() != self.authority_revision {
            return Err(TIV::BindingRejection(PCV::CommitTargetRevisionMoved));
        }
        if stream.key().identity_material() != self.stream_identity {
            return Err(TIV::BindingRejection(PCV::CommitTargetMaterialChanged));
        }
        let Some(record) = stream
            .records()
            .iter()
            .find(|candidate| candidate.envelope.seq == self.seq)
        else {
            return Err(TIV::BindingRejection(PCV::CommitTargetMaterialChanged));
        };
        let evidence_identities: Vec<String> = record
            .core
            .primary_evidence_refs
            .iter()
            .map(|reference| reference.identity_reference.clone())
            .collect();
        let live_fingerprint = record_core_fingerprint(
            &record.core.record_type,
            &evidence_identities,
            &record.core.narrative_category,
            &record.core.idempotency_key,
        );
        if live_fingerprint != self.record_fingerprint
            || record.core.idempotency_key != self.record_key
        {
            return Err(TIV::BindingRejection(PCV::CommitTargetMaterialChanged));
        }
        Ok(())
    }

    /// Bound stream identity material.
    #[must_use]
    pub fn stream_identity(&self) -> &str {
        &self.stream_identity
    }

    /// Bound record sequence.
    #[must_use]
    pub const fn seq(&self) -> AuditSeq {
        self.seq
    }

    /// Bound record idempotency key.
    #[must_use]
    pub fn record_key(&self) -> &str {
        &self.record_key
    }

    /// Bound record fingerprint.
    #[must_use]
    pub fn record_fingerprint(&self) -> &str {
        &self.record_fingerprint
    }

    /// Binding commitment captured at verification.
    #[must_use]
    pub fn binding_commitment(&self) -> &str {
        &self.binding_commitment
    }
}
