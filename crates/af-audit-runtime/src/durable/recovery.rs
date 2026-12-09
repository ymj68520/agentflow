//! P33 local recovery evidence and explicit, non-boolean verdicts.
//!
//! Recovery never trusts stored bytes: the snapshot codec re-validates magic,
//! version, length, digest and store identity, the stream chain rules are
//! re-run on every record, and the ledger single-use index is rebuilt. A
//! missing or corrupt state is never silently interpreted as "not applied".

use crate::capability::ProtectedCapabilityDomain;
use crate::consumption::{PermitConsumptionLedger, PermitConsumptionRecord};
use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::snapshot::{self, LocalDurableSnapshotV0, LocalStatePayload, StoredRecord};
use crate::integrity::{DraftAuditDigest, genesis_digest};
use crate::protected_transaction::ProtectedAppendState;
use crate::stream::{
    AuditRecord, AuditRecordCore, AuditRecordEnvelope, AuditSeq, AuditStream, AuditStreamKey,
};

/// The nine explicit recovery interpretations (spec §7.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalRecoveryVerdict {
    /// The latest generation committed and re-validated successfully.
    Committed,
    /// Evidence shows the transaction never committed.
    NotCommittedWithEvidence,
    /// Only a private candidate exists; no pointer was published.
    PreparedOnly,
    /// A commit landed but the ACK outcome is unknown; query only.
    AckUnknown,
    /// Conflicting material for one identity was detected.
    Conflict,
    /// The persisted state is corrupt or fails integrity validation.
    Corrupted(DLV),
    /// Manual reconciliation is required.
    Required,
    /// The snapshot format version is unsupported.
    UnsupportedVersion,
    /// Pre-prototype volatile history cannot be reconstructed.
    VolatileHistoryUnknown,
}

impl LocalRecoveryVerdict {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Committed => "LOCAL_RECOVERY_COMMITTED",
            Self::NotCommittedWithEvidence => "LOCAL_RECOVERY_NOT_COMMITTED_WITH_EVIDENCE",
            Self::PreparedOnly => "LOCAL_RECOVERY_PREPARED_ONLY",
            Self::AckUnknown => "LOCAL_RECOVERY_ACK_UNKNOWN",
            Self::Conflict => "LOCAL_RECOVERY_CONFLICT",
            Self::Corrupted(_) => "LOCAL_RECOVERY_CORRUPTED",
            Self::Required => "LOCAL_RECOVERY_REQUIRED",
            Self::UnsupportedVersion => "LOCAL_RECOVERY_UNSUPPORTED_VERSION",
            Self::VolatileHistoryUnknown => "LOCAL_RECOVERY_VOLATILE_HISTORY_UNKNOWN",
        }
    }
}

/// The outcome of opening a sandbox: an explicit verdict plus, when
/// committed, the rebuilt single-owner protected state.
#[derive(Debug)]
pub struct LocalRecoveryOutcome {
    /// Machine verdict.
    pub verdict: LocalRecoveryVerdict,
    /// The diagnostic when the verdict is a corruption classification.
    pub diagnostic: Option<DLV>,
    /// The rebuilt protected state, present only for `Committed`.
    pub state: Option<ProtectedAppendState>,
    /// The recovered commit generation, when known.
    pub generation: Option<u64>,
}

impl LocalRecoveryOutcome {
    pub(crate) fn failed(verdict: LocalRecoveryVerdict, diagnostic: DLV) -> Self {
        Self {
            verdict,
            diagnostic: Some(diagnostic),
            state: None,
            generation: None,
        }
    }
}

fn reconstruct_record(stored: &StoredRecord) -> Result<AuditRecord, DLV> {
    let key = AuditStreamKey::new(
        &stored.envelope.stream_security_boundary,
        &stored.envelope.stream_audit_category,
        &stored.envelope.stream_retention_class,
    )
    .map_err(|_| DLV::SnapshotUnknownField)?;
    let primary_evidence_refs = stored
        .core
        .primary_evidence_refs
        .iter()
        .map(|reference| {
            crate::evidence::PrimaryEvidenceRef::new(
                &reference.evidence_kind,
                &reference.source_crate,
                &reference.identity_reference,
                &reference.evidence_digest_hex,
            )
            .map_err(|_| DLV::SnapshotUnknownField)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let core = AuditRecordCore {
        record_type: stored.core.record_type.clone(),
        primary_evidence_refs,
        narrative_category: stored.core.narrative_category.clone(),
        idempotency_key: stored.core.idempotency_key.clone(),
    };
    let previous_digest = DraftAuditDigest::from_hex(&stored.envelope.previous_digest_hex)
        .map_err(|_| DLV::SnapshotUnknownField)?;
    let digest =
        DraftAuditDigest::from_hex(&stored.digest_hex).map_err(|_| DLV::SnapshotUnknownField)?;
    Ok(AuditRecord {
        core,
        envelope: AuditRecordEnvelope {
            stream: key,
            seq: AuditSeq(stored.envelope.seq),
            previous_digest,
            writer_identity: stored.envelope.writer_identity.clone(),
            digest_class: crate::integrity::INTERNAL_AUDIT_SHA256_DRAFT,
        },
        digest,
    })
}

pub(crate) fn reconstruct_payload(payload: LocalStatePayload) -> Result<ProtectedAppendState, DLV> {
    let key = AuditStreamKey::new(
        &payload.stream_security_boundary,
        &payload.stream_audit_category,
        &payload.stream_retention_class,
    )
    .map_err(|_| DLV::SnapshotUnknownField)?;
    // Genesis must match the bound stream identity.
    let expected_genesis = genesis_digest(&key.identity_material());
    let records = payload
        .records
        .iter()
        .map(reconstruct_record)
        .collect::<Result<Vec<_>, _>>()?;
    // The stream constructor re-runs the full chain/sequence/digest rules.
    let stream =
        AuditStream::from_persisted(key, records).map_err(|_| DLV::SnapshotDigestMismatch)?;
    if stream.genesis() != &expected_genesis {
        return Err(DLV::SnapshotDigestMismatch);
    }
    let mut consumed = std::collections::BTreeMap::new();
    for stored in payload.consumed.into_values() {
        let domain: ProtectedCapabilityDomain = snapshot::parse_domain(&stored.domain_token)?;
        let record = PermitConsumptionRecord::from_persisted(
            stored.append_identity,
            stored.permit_fingerprint,
            domain,
            stored.operation_id,
            stored.material_fingerprint,
            stored.stream_identity,
            snapshot::parse_seq(stored.seq),
            stored.generation,
        );
        consumed.insert(record.append_identity().to_string(), record);
    }
    let ledger = PermitConsumptionLedger::from_persisted(consumed, payload.ledger_generation);
    Ok(ProtectedAppendState::new(stream, ledger))
}

/// Decodes snapshot bytes for an opened store and rebuilds the protected
/// state, classifying every integrity failure as an explicit verdict.
pub(crate) fn recover_from_bytes(bytes: &[u8], store_identity: &str) -> LocalRecoveryOutcome {
    let snapshot: LocalDurableSnapshotV0 =
        match LocalDurableSnapshotV0::decode(bytes, store_identity) {
            Ok(snapshot) => snapshot,
            Err(diagnostic) => {
                let verdict = match diagnostic {
                    DLV::SnapshotUnsupportedVersion => LocalRecoveryVerdict::UnsupportedVersion,
                    DLV::SnapshotTruncated
                    | DLV::SnapshotPayloadLengthMismatch
                    | DLV::SnapshotMagicMismatch => {
                        LocalRecoveryVerdict::Corrupted(diagnostic.clone())
                    }
                    _ => LocalRecoveryVerdict::Corrupted(diagnostic.clone()),
                };
                return LocalRecoveryOutcome::failed(verdict, diagnostic);
            }
        };
    let generation = snapshot.generation;
    match reconstruct_payload(snapshot.payload) {
        Ok(state) => LocalRecoveryOutcome {
            verdict: LocalRecoveryVerdict::Committed,
            diagnostic: None,
            state: Some(state),
            generation: Some(generation),
        },
        Err(diagnostic) => LocalRecoveryOutcome::failed(
            LocalRecoveryVerdict::Corrupted(diagnostic.clone()),
            diagnostic,
        ),
    }
}
