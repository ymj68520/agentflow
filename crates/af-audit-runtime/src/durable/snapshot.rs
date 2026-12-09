//! P33 experimental local durable snapshot version 0 (`LocalDurableSnapshotV0`).
//!
//! This is an internal, non-wire, non-ABI persistence format for the
//! restricted local file prototype. Encoding is deterministic: every
//! variable-length value uses an explicit `u32` big-endian length prefix,
//! maps are BTree-ordered by construction, and no Rust memory layout,
//! `transmute`, `unsafe` or unstable `Debug` output is written.
//!
//! The payload digest is a plain internal SHA-256 (non-HashV1): it detects
//! accidental corruption but is not a signature, external anchor or proof
//! against a privileged local attacker.

use crate::capability::ProtectedCapabilityDomain;
use crate::dlv::DurableLocalViolation as DLV;
use crate::integrity::frame_hash;
use crate::stream::{AuditRecordCore, AuditSeq, AuditStreamKey};
use std::collections::BTreeMap;

/// Magic prefix identifying a LocalDurableSnapshotV0.
pub const SNAPSHOT_MAGIC: &[u8; 8] = b"AFP33LS0";
/// Only this format version is accepted during recovery.
pub const SNAPSHOT_VERSION: u32 = 0;
/// Integrity tag for the payload digest frame.
pub(crate) const PAYLOAD_DIGEST_TAG: &str = "p33.local-durable.payload";
/// Maximum accepted payload (4 MiB hard budget, spec §3.3).
pub const MAX_SNAPSHOT_PAYLOAD: usize = 4 * 1024 * 1024;
/// Maximum accepted overall snapshot bytes.
pub const MAX_SNAPSHOT_BYTES: usize = MAX_SNAPSHOT_PAYLOAD + 4096;

/// Persisted primary evidence reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredEvidenceRef {
    pub evidence_kind: String,
    pub source_crate: String,
    pub identity_reference: String,
    pub evidence_digest_hex: String,
}

/// Persisted record core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredRecordCore {
    pub record_type: String,
    pub primary_evidence_refs: Vec<StoredEvidenceRef>,
    pub narrative_category: String,
    pub idempotency_key: String,
}

/// Persisted envelope (the digest class is a constant, not stored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredEnvelope {
    pub stream_security_boundary: String,
    pub stream_audit_category: String,
    pub stream_retention_class: String,
    pub seq: u64,
    pub previous_digest_hex: String,
    pub writer_identity: String,
}

/// Persisted audit record including its recomputed-on-recovery digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredRecord {
    pub core: StoredRecordCore,
    pub envelope: StoredEnvelope,
    pub digest_hex: String,
}

/// Persisted permit consumption fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoredConsumption {
    pub append_identity: String,
    pub permit_fingerprint: String,
    pub domain_token: String,
    pub operation_id: String,
    pub material_fingerprint: String,
    pub stream_identity: String,
    pub seq: u64,
    pub generation: u64,
}

/// The durable payload derived from a `ProtectedAppendState`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalStatePayload {
    pub stream_security_boundary: String,
    pub stream_audit_category: String,
    pub stream_retention_class: String,
    pub records: Vec<StoredRecord>,
    pub consumed: BTreeMap<String, StoredConsumption>,
    pub ledger_generation: u64,
}

/// The full on-disk snapshot with integrity header and payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalDurableSnapshotV0 {
    pub store_identity: String,
    pub generation: u64,
    pub owner_identity: String,
    pub owner_fence: u64,
    pub transaction_identity: String,
    pub state_revision: u64,
    pub previous_generation: Option<u64>,
    pub payload_digest_hex: String,
    pub payload: LocalStatePayload,
}

/// Deterministic length-prefixed byte writer.
struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn bytes(&mut self, value: &[u8]) -> Result<(), DLV> {
        let length = u32::try_from(value.len()).map_err(|_| DLV::SnapshotPayloadLengthMismatch)?;
        self.u32(length);
        self.bytes.extend_from_slice(value);
        Ok(())
    }

    fn text(&mut self, value: &str) -> Result<(), DLV> {
        self.bytes(value.as_bytes())
    }

    fn optional_u64(&mut self, value: Option<u64>) {
        match value {
            Some(v) => {
                self.u32(1);
                self.u64(v);
            }
            None => self.u32(0),
        }
    }
}

/// Bounded length-prefixed reader; any over-long or truncated read fails.
struct Reader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, cursor: 0 }
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], DLV> {
        let end = self
            .cursor
            .checked_add(count)
            .ok_or(DLV::SnapshotTruncated)?;
        if end > self.bytes.len() {
            return Err(DLV::SnapshotTruncated);
        }
        let slice = &self.bytes[self.cursor..end];
        self.cursor = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32, DLV> {
        let bytes: [u8; 4] = self.take(4)?.try_into().unwrap();
        Ok(u32::from_be_bytes(bytes))
    }

    fn u64(&mut self) -> Result<u64, DLV> {
        let bytes: [u8; 8] = self.take(8)?.try_into().unwrap();
        Ok(u64::from_be_bytes(bytes))
    }

    fn length_bounded(&mut self) -> Result<usize, DLV> {
        let length = self.u32()? as usize;
        if length > MAX_SNAPSHOT_PAYLOAD {
            return Err(DLV::SnapshotSizeBudgetExceeded);
        }
        Ok(length)
    }

    fn bytes(&mut self) -> Result<&'a [u8], DLV> {
        let length = self.length_bounded()?;
        self.take(length)
    }

    fn text(&mut self) -> Result<&'a str, DLV> {
        let bytes = self.bytes()?;
        std::str::from_utf8(bytes).map_err(|_| DLV::SnapshotUnknownField)
    }

    fn optional_u64(&mut self) -> Result<Option<u64>, DLV> {
        match self.u32()? {
            0 => Ok(None),
            1 => Ok(Some(self.u64()?)),
            _ => Err(DLV::SnapshotUnknownField),
        }
    }

    fn is_empty(&self) -> bool {
        self.cursor == self.bytes.len()
    }
}

fn encode_evidence(writer: &mut Writer, reference: &StoredEvidenceRef) -> Result<(), DLV> {
    writer.text(&reference.evidence_kind)?;
    writer.text(&reference.source_crate)?;
    writer.text(&reference.identity_reference)?;
    writer.text(&reference.evidence_digest_hex)?;
    Ok(())
}

fn decode_evidence(reader: &mut Reader<'_>) -> Result<StoredEvidenceRef, DLV> {
    Ok(StoredEvidenceRef {
        evidence_kind: reader.text()?.to_string(),
        source_crate: reader.text()?.to_string(),
        identity_reference: reader.text()?.to_string(),
        evidence_digest_hex: reader.text()?.to_string(),
    })
}

pub(crate) fn encode_payload(payload: &LocalStatePayload) -> Result<Vec<u8>, DLV> {
    let mut writer = Writer::new();
    writer.text(&payload.stream_security_boundary)?;
    writer.text(&payload.stream_audit_category)?;
    writer.text(&payload.stream_retention_class)?;
    writer.u64(payload.records.len() as u64);
    for record in &payload.records {
        let core = &record.core;
        writer.text(&core.record_type)?;
        writer.u64(core.primary_evidence_refs.len() as u64);
        for reference in &core.primary_evidence_refs {
            encode_evidence(&mut writer, reference)?;
        }
        writer.text(&core.narrative_category)?;
        writer.text(&core.idempotency_key)?;
        let envelope = &record.envelope;
        writer.text(&envelope.stream_security_boundary)?;
        writer.text(&envelope.stream_audit_category)?;
        writer.text(&envelope.stream_retention_class)?;
        writer.u64(envelope.seq);
        writer.text(&envelope.previous_digest_hex)?;
        writer.text(&envelope.writer_identity)?;
        writer.text(&record.digest_hex)?;
    }
    writer.u64(payload.consumed.len() as u64);
    for (identity, consumption) in &payload.consumed {
        writer.text(identity)?;
        writer.text(&consumption.permit_fingerprint)?;
        writer.text(&consumption.domain_token)?;
        writer.text(&consumption.operation_id)?;
        writer.text(&consumption.material_fingerprint)?;
        writer.text(&consumption.stream_identity)?;
        writer.u64(consumption.seq);
        writer.u64(consumption.generation);
    }
    writer.u64(payload.ledger_generation);
    if writer.bytes.len() > MAX_SNAPSHOT_PAYLOAD {
        return Err(DLV::SnapshotSizeBudgetExceeded);
    }
    Ok(writer.bytes)
}

pub(crate) fn decode_payload(bytes: &[u8]) -> Result<LocalStatePayload, DLV> {
    let mut reader = Reader::new(bytes);
    let stream_security_boundary = reader.text()?.to_string();
    let stream_audit_category = reader.text()?.to_string();
    let stream_retention_class = reader.text()?.to_string();
    let record_count = usize::try_from(reader.u64()?).map_err(|_| DLV::SnapshotTruncated)?;
    if record_count > MAX_SNAPSHOT_PAYLOAD {
        return Err(DLV::SnapshotSizeBudgetExceeded);
    }
    let mut records = Vec::with_capacity(record_count);
    for _ in 0..record_count {
        let record_type = reader.text()?.to_string();
        let ref_count = usize::try_from(reader.u64()?).map_err(|_| DLV::SnapshotTruncated)?;
        let mut primary_evidence_refs = Vec::with_capacity(ref_count);
        for _ in 0..ref_count {
            primary_evidence_refs.push(decode_evidence(&mut reader)?);
        }
        let core = StoredRecordCore {
            record_type,
            primary_evidence_refs,
            narrative_category: reader.text()?.to_string(),
            idempotency_key: reader.text()?.to_string(),
        };
        let envelope = StoredEnvelope {
            stream_security_boundary: reader.text()?.to_string(),
            stream_audit_category: reader.text()?.to_string(),
            stream_retention_class: reader.text()?.to_string(),
            seq: reader.u64()?,
            previous_digest_hex: reader.text()?.to_string(),
            writer_identity: reader.text()?.to_string(),
        };
        records.push(StoredRecord {
            core,
            envelope,
            digest_hex: reader.text()?.to_string(),
        });
    }
    let consumed_count = usize::try_from(reader.u64()?).map_err(|_| DLV::SnapshotTruncated)?;
    let mut consumed = BTreeMap::new();
    for _ in 0..consumed_count {
        let identity = reader.text()?.to_string();
        let consumption = StoredConsumption {
            append_identity: identity.clone(),
            permit_fingerprint: reader.text()?.to_string(),
            domain_token: reader.text()?.to_string(),
            operation_id: reader.text()?.to_string(),
            material_fingerprint: reader.text()?.to_string(),
            stream_identity: reader.text()?.to_string(),
            seq: reader.u64()?,
            generation: reader.u64()?,
        };
        consumed.insert(identity, consumption);
    }
    let ledger_generation = reader.u64()?;
    if !reader.is_empty() {
        return Err(DLV::SnapshotUnknownField);
    }
    Ok(LocalStatePayload {
        stream_security_boundary,
        stream_audit_category,
        stream_retention_class,
        records,
        consumed,
        ledger_generation,
    })
}

/// Returns true when `bytes` carry the V0 magic, allowing the P45 provenance
/// classifier to dispatch on format without attempting a full decode. Like
/// the V1 codec, the eight-byte magic is length-prefixed (`u32` length then
/// magic) and occupies bytes 4..12 of every well-formed frame. A magic-only
/// header is not a valid frame and still fails the full decode.
pub(crate) fn is_v0_snapshot(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && bytes[..4] == [0, 0, 0, 8] && &bytes[4..12] == SNAPSHOT_MAGIC
}

impl LocalDurableSnapshotV0 {
    /// Encodes the full snapshot (magic + header + payload) and verifies the
    /// payload digest against the declared header value.
    pub(crate) fn encode(&self) -> Result<Vec<u8>, DLV> {
        let payload_bytes = encode_payload(&self.payload)?;
        let computed = frame_hash(PAYLOAD_DIGEST_TAG, &payload_bytes);
        if computed.as_hex() != self.payload_digest_hex {
            return Err(DLV::SnapshotDigestMismatch);
        }
        let mut writer = Writer::new();
        writer.bytes(SNAPSHOT_MAGIC)?;
        writer.u32(SNAPSHOT_VERSION);
        writer.text(&self.store_identity)?;
        writer.u64(self.generation);
        writer.text(&self.owner_identity)?;
        writer.u64(self.owner_fence);
        writer.text(&self.transaction_identity)?;
        writer.u64(self.state_revision);
        writer.optional_u64(self.previous_generation);
        writer.text(&self.payload_digest_hex)?;
        writer.bytes(&payload_bytes)?;
        if writer.bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(DLV::SnapshotSizeBudgetExceeded);
        }
        Ok(writer.bytes)
    }

    /// Decodes and validates magic, version, length bounds, digest and the
    /// single-writer store identity. Callers additionally check generation
    /// monotonicity against the opened store.
    pub(crate) fn decode(bytes: &[u8], expected_store_identity: &str) -> Result<Self, DLV> {
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(DLV::SnapshotSizeBudgetExceeded);
        }
        let mut reader = Reader::new(bytes);
        let magic = reader.bytes()?;
        if magic != SNAPSHOT_MAGIC {
            return Err(DLV::SnapshotMagicMismatch);
        }
        let version = reader.u32()?;
        if version != SNAPSHOT_VERSION {
            return Err(DLV::SnapshotUnsupportedVersion);
        }
        let store_identity = reader.text()?.to_string();
        if store_identity != expected_store_identity {
            return Err(DLV::SnapshotForeignStoreIdentity);
        }
        let snapshot = LocalDurableSnapshotV0 {
            store_identity,
            generation: reader.u64()?,
            owner_identity: reader.text()?.to_string(),
            owner_fence: reader.u64()?,
            transaction_identity: reader.text()?.to_string(),
            state_revision: reader.u64()?,
            previous_generation: reader.optional_u64()?,
            payload_digest_hex: reader.text()?.to_string(),
            payload: decode_payload(reader.bytes()?)?,
        };
        if !reader.is_empty() {
            return Err(DLV::SnapshotUnknownField);
        }
        // Re-encode the payload and verify the integrity digest.
        let payload_bytes = encode_payload(&snapshot.payload)?;
        let computed = frame_hash(PAYLOAD_DIGEST_TAG, &payload_bytes);
        if computed.as_hex() != snapshot.payload_digest_hex {
            return Err(DLV::SnapshotDigestMismatch);
        }
        Ok(snapshot)
    }

    /// Builds a snapshot from a derived payload, computing the digest and
    /// binding it to the supplied single-writer header.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        store_identity: String,
        generation: u64,
        owner_identity: String,
        owner_fence: u64,
        transaction_identity: String,
        state_revision: u64,
        previous_generation: Option<u64>,
        payload: LocalStatePayload,
    ) -> Self {
        let payload_bytes = encode_payload(&payload).expect("in-memory payload fits budget");
        let payload_digest_hex = frame_hash(PAYLOAD_DIGEST_TAG, &payload_bytes)
            .as_hex()
            .to_string();
        Self {
            store_identity,
            generation,
            owner_identity,
            owner_fence,
            transaction_identity,
            state_revision,
            previous_generation,
            payload_digest_hex,
            payload,
        }
    }
}

/// Domain token helper reused by the store when deriving payload facts.
pub(crate) fn domain_token(domain: ProtectedCapabilityDomain) -> String {
    domain.as_str().to_string()
}

/// Re-exported record shape helpers for the store module.
pub(crate) use crate::stream::AuditRecord;

impl From<&AuditRecordCore> for StoredRecordCore {
    fn from(core: &AuditRecordCore) -> Self {
        StoredRecordCore {
            record_type: core.record_type.clone(),
            primary_evidence_refs: core
                .primary_evidence_refs
                .iter()
                .map(|reference| StoredEvidenceRef {
                    evidence_kind: reference.evidence_kind.clone(),
                    source_crate: reference.source_crate.clone(),
                    identity_reference: reference.identity_reference.clone(),
                    evidence_digest_hex: reference.evidence_digest.as_hex().to_string(),
                })
                .collect(),
            narrative_category: core.narrative_category.clone(),
            idempotency_key: core.idempotency_key.clone(),
        }
    }
}

impl From<&AuditRecord> for StoredRecord {
    fn from(record: &AuditRecord) -> Self {
        let envelope = &record.envelope;
        let key: &AuditStreamKey = &envelope.stream;
        StoredRecord {
            core: StoredRecordCore::from(&record.core),
            envelope: StoredEnvelope {
                stream_security_boundary: key.security_boundary.clone(),
                stream_audit_category: key.audit_category.clone(),
                stream_retention_class: key.retention_class.clone(),
                seq: envelope.seq.raw(),
                previous_digest_hex: envelope.previous_digest.as_hex().to_string(),
                writer_identity: envelope.writer_identity.clone(),
            },
            digest_hex: record.digest.as_hex().to_string(),
        }
    }
}

/// Reconstructs a domain enum from its token, failing closed on unknowns.
pub(crate) fn parse_domain(token: &str) -> Result<ProtectedCapabilityDomain, DLV> {
    ProtectedCapabilityDomain::from_token(token).map_err(|_| DLV::SnapshotUnknownField)
}

/// Reconstructs an audit sequence, rejecting overflow by construction.
pub(crate) fn parse_seq(value: u64) -> AuditSeq {
    AuditSeq(value)
}
