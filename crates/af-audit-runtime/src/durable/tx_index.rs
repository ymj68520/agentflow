//! P36 durable transaction index (AF-PHASE-P36-EXECUTION@1 §4).
//!
//! The P33 [`super::snapshot::LocalDurableSnapshotV0`] records only the latest
//! transaction identity in its header: it cannot prove whether a retried
//! transaction was already committed, and therefore cannot distinguish an
//! idempotent replay from a conflicting re-binding. The
//! [`DurableTransactionIndex`] closes that gap inside the restricted local
//! prototype: one entry per originally committed logical transaction, keyed by
//! transaction identity and bound to the canonical material digest and the
//! exact protected facts (record/permit/operation identities) that the
//! transaction created.
//!
//! The index is persisted *inside* the same V1 snapshot byte blob as the
//! protected state (see [`super::snapshot_v1`]), so it is published and
//! recovered as one atomic unit. There is deliberately no separate index file
//! and therefore no window in which the state and the index can be observed
//! independently. A damaged or missing index is a corruption verdict, never a
//! reason to fabricate an empty index and re-evaluate the transaction
//! (DTI-009/DTI-043).
//!
//! Every digest here is a plain internal SHA-256 content check (non-HashV1):
//! it detects accidental modification, not a privileged attacker.

use crate::dlv::DurableLocalViolation as DLV;
use crate::dti::DurableTransactionIntegrityViolation as DTI;
use crate::durable::snapshot::LocalStatePayload;
use crate::integrity::frame_hash;
use std::collections::BTreeMap;

/// Integrity tag for the canonical index encoding.
const INDEX_DIGEST_TAG: &str = "p36.transaction-index";
/// Maximum accepted encoded index size (fits inside the snapshot byte budget).
const MAX_INDEX_BYTES: usize = 1024 * 1024;
/// Maximum number of indexed transactions for one restricted sandbox run.
const MAX_INDEX_ENTRIES: usize = 1_000;

/// The admitted disposition of an indexed transaction. Only the original
/// commit creates an entry; a replay returns the existing entry instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransactionDisposition {
    /// The original protected commit created this entry.
    Committed,
}

impl TransactionDisposition {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Committed => "COMMITTED",
        }
    }

    fn parse(token: &str) -> Result<Self, DLV> {
        match token {
            "COMMITTED" => Ok(Self::Committed),
            _ => Err(DLV::SnapshotUnknownField),
        }
    }
}

/// One durable transaction fact. All identities are bound at the original
/// commit and re-validated against the snapshot payload on every recovery.
/// The type is visible to release dependents as an observed fact while every
/// field stays crate-private: facts can only be minted by the store's commit
/// path, never constructed externally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionIndexEntry {
    pub(crate) transaction_identity: String,
    pub(crate) material_digest_hex: String,
    pub(crate) record_identities: Vec<String>,
    pub(crate) permit_identities: Vec<String>,
    pub(crate) operation_identities: Vec<String>,
    pub(crate) stream_identity: String,
    pub(crate) commit_generation: u64,
    pub(crate) commit_revision: u64,
    pub(crate) receipt_identity: String,
    pub(crate) authority_revision: u64,
    pub(crate) disposition: TransactionDisposition,
    pub(crate) ack_stage: String,
}

impl TransactionIndexEntry {
    #[must_use]
    pub fn transaction_identity(&self) -> &str {
        &self.transaction_identity
    }
    #[must_use]
    pub fn material_digest_hex(&self) -> &str {
        &self.material_digest_hex
    }
    #[must_use]
    pub fn record_identities(&self) -> &[String] {
        &self.record_identities
    }
    #[must_use]
    pub fn permit_identities(&self) -> &[String] {
        &self.permit_identities
    }
    #[must_use]
    pub fn operation_identities(&self) -> &[String] {
        &self.operation_identities
    }
    #[must_use]
    pub fn stream_identity(&self) -> &str {
        &self.stream_identity
    }
    #[must_use]
    pub const fn commit_generation(&self) -> u64 {
        self.commit_generation
    }
    #[must_use]
    pub const fn commit_revision(&self) -> u64 {
        self.commit_revision
    }
    #[must_use]
    pub fn receipt_identity(&self) -> &str {
        &self.receipt_identity
    }
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }
    /// Stable machine token of the entry disposition.
    #[must_use]
    pub const fn disposition_token(&self) -> &'static str {
        self.disposition.as_str()
    }
    #[must_use]
    pub fn ack_stage(&self) -> &str {
        &self.ack_stage
    }
}

/// The decision of looking one candidate transaction up in the durable index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TransactionIndexDecision {
    /// The identity is unknown to the durable history; evaluation may proceed.
    Absent,
    /// Same identity and same material: the existing logical commit is returned.
    Replay(TransactionIndexEntry),
    /// Same identity bound to different material: conflict, must be rejected.
    Conflict(TransactionIndexEntry),
}

/// The persistent transaction index, BTree-ordered by transaction identity so
/// the encoding is deterministic without relying on insertion order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct DurableTransactionIndex {
    entries: BTreeMap<String, TransactionIndexEntry>,
}

impl DurableTransactionIndex {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Registers the original commit of a previously unknown transaction.
    /// A duplicate identity is a caller bug: the conflict decision belongs to
    /// [`Self::lookup`], so this returns DTI-010 rather than overwriting.
    pub(crate) fn register(&mut self, entry: TransactionIndexEntry) -> Result<(), DTI> {
        if self.entries.contains_key(&entry.transaction_identity) {
            return Err(DTI::SameTransactionDifferentMaterialConflict);
        }
        if self.entries.len() >= MAX_INDEX_ENTRIES {
            return Err(DTI::TransactionIdentityMalformed);
        }
        self.entries
            .insert(entry.transaction_identity.clone(), entry);
        Ok(())
    }

    /// Classifies a candidate against the durable history. A missing identity
    /// is an explicit `Absent` decision; it is never read as "not applied".
    pub(crate) fn lookup(
        &self,
        transaction_identity: &str,
        material_digest_hex: &str,
    ) -> TransactionIndexDecision {
        match self.entries.get(transaction_identity) {
            None => TransactionIndexDecision::Absent,
            Some(existing) if existing.material_digest_hex == material_digest_hex => {
                TransactionIndexDecision::Replay(existing.clone())
            }
            Some(existing) => TransactionIndexDecision::Conflict(existing.clone()),
        }
    }

    /// One indexed entry, for recovery queries.
    pub(crate) fn entry(&self, transaction_identity: &str) -> Option<&TransactionIndexEntry> {
        self.entries.get(transaction_identity)
    }

    /// All indexed entries in BTree (canonical) order; P37 retention proofs
    /// iterate the historical index to prove head inheritance.
    pub(crate) fn iter_entries(&self) -> impl Iterator<Item = &TransactionIndexEntry> {
        self.entries.values()
    }

    /// Defense-in-depth across separate commits: a permit already bound to a
    /// different transaction may never appear in a new candidate. The in-memory
    /// ledger already rejects this through TIV; the durable index keeps the
    /// same invariant enforceable after a process restart, when only the
    /// persisted payload and index are available.
    pub(crate) fn detect_cross_transaction_permit_reuse(
        &self,
        candidate_permits: &std::collections::BTreeSet<String>,
        transaction_identity: &str,
    ) -> Option<DTI> {
        for entry in self.entries.values() {
            if entry.transaction_identity == transaction_identity {
                continue;
            }
            if entry
                .permit_identities
                .iter()
                .any(|permit| candidate_permits.contains(permit))
            {
                return Some(DTI::PermitReuseAcrossTransaction);
            }
        }
        None
    }

    /// Deterministic integrity digest over the canonical encoded bytes.
    pub(crate) fn integrity_digest_hex(&self) -> String {
        let bytes = encode_index(self);
        frame_hash(INDEX_DIGEST_TAG, &bytes).as_hex().to_string()
    }

    /// Cross-validates every indexed fact against the co-persisted payload:
    /// record identities must exist in the stream, permit identities in the
    /// consumption ledger, and the generation/revision bindings must not
    /// exceed the snapshot head. Any disagreement is an explicit DTI code;
    /// recovery fails closed instead of trusting the damaged plane.
    pub(crate) fn verify_against_payload(
        &self,
        payload: &LocalStatePayload,
        head_generation: u64,
        head_revision: u64,
    ) -> Vec<DTI> {
        let mut errors = Vec::new();
        let record_keys: std::collections::BTreeSet<&str> = payload
            .records
            .iter()
            .map(|record| record.core.idempotency_key.as_str())
            .collect();
        let permit_keys: std::collections::BTreeSet<&str> = payload
            .consumed
            .values()
            .map(|consumption| consumption.permit_fingerprint.as_str())
            .collect();
        for entry in self.entries.values() {
            for record_id in &entry.record_identities {
                if !record_keys.contains(record_id.as_str()) {
                    errors.push(DTI::IndexRecordReferenceDangling);
                }
            }
            for permit_id in &entry.permit_identities {
                if !permit_keys.contains(permit_id.as_str()) {
                    errors.push(DTI::IndexPermitReferenceDangling);
                }
            }
            if entry.commit_generation > head_generation || entry.commit_revision > head_revision {
                errors.push(DTI::SnapshotLogicalIdentityMismatch);
            }
            if entry.disposition != TransactionDisposition::Committed {
                errors.push(DTI::IndexDispositionInvalid);
            }
        }
        errors
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>, DLV> {
        let bytes = encode_index(self);
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(DLV::SnapshotSizeBudgetExceeded);
        }
        Ok(bytes)
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, DLV> {
        decode_index(bytes)
    }
}

struct IndexWriter {
    bytes: Vec<u8>,
}

impl IndexWriter {
    fn new() -> Self {
        Self { bytes: Vec::new() }
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_be_bytes());
    }

    fn text(&mut self, value: &str) -> Result<(), DLV> {
        let length = u32::try_from(value.len()).map_err(|_| DLV::SnapshotPayloadLengthMismatch)?;
        self.u32(length);
        self.bytes.extend_from_slice(value.as_bytes());
        Ok(())
    }

    fn str_list(&mut self, values: &[String]) -> Result<(), DLV> {
        let count = u32::try_from(values.len()).map_err(|_| DLV::SnapshotPayloadLengthMismatch)?;
        self.u32(count);
        for value in values {
            self.text(value)?;
        }
        Ok(())
    }
}

struct IndexReader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> IndexReader<'a> {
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

    fn text(&mut self) -> Result<String, DLV> {
        let length = self.u32()? as usize;
        if length > MAX_INDEX_BYTES {
            return Err(DLV::SnapshotSizeBudgetExceeded);
        }
        let slice = self.take(length)?;
        std::str::from_utf8(slice)
            .map(String::from)
            .map_err(|_| DLV::SnapshotUnknownField)
    }

    fn str_list(&mut self) -> Result<Vec<String>, DLV> {
        let count = self.u32()? as usize;
        if count > MAX_INDEX_ENTRIES {
            return Err(DLV::SnapshotSizeBudgetExceeded);
        }
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(self.text()?);
        }
        Ok(values)
    }

    fn is_empty(&self) -> bool {
        self.cursor == self.bytes.len()
    }
}

fn encode_index(index: &DurableTransactionIndex) -> Vec<u8> {
    let mut writer = IndexWriter::new();
    // Bounded at registration by MAX_INDEX_ENTRIES; the cast cannot truncate.
    let count = u32::try_from(index.entries.len()).expect("index entry count fits u32");
    writer.u32(count);
    for entry in index.entries.values() {
        writer.text(&entry.transaction_identity).expect("bounded");
        writer.text(&entry.material_digest_hex).expect("bounded");
        writer.str_list(&entry.record_identities).expect("bounded");
        writer.str_list(&entry.permit_identities).expect("bounded");
        writer
            .str_list(&entry.operation_identities)
            .expect("bounded");
        writer.text(&entry.stream_identity).expect("bounded");
        writer.u64(entry.commit_generation);
        writer.u64(entry.commit_revision);
        writer.text(&entry.receipt_identity).expect("bounded");
        writer.u64(entry.authority_revision);
        writer.text(entry.disposition.as_str()).expect("bounded");
        writer.text(&entry.ack_stage).expect("bounded");
    }
    writer.bytes
}

fn decode_index(bytes: &[u8]) -> Result<DurableTransactionIndex, DLV> {
    if bytes.len() > MAX_INDEX_BYTES {
        return Err(DLV::SnapshotSizeBudgetExceeded);
    }
    let mut reader = IndexReader::new(bytes);
    let count = reader.u32()? as usize;
    if count > MAX_INDEX_ENTRIES {
        return Err(DLV::SnapshotSizeBudgetExceeded);
    }
    let mut index = DurableTransactionIndex::new();
    for _ in 0..count {
        let transaction_identity = reader.text()?;
        let material_digest_hex = reader.text()?;
        let record_identities = reader.str_list()?;
        let permit_identities = reader.str_list()?;
        let operation_identities = reader.str_list()?;
        let stream_identity = reader.text()?;
        let commit_generation = reader.u64()?;
        let commit_revision = reader.u64()?;
        let receipt_identity = reader.text()?;
        let authority_revision = reader.u64()?;
        let disposition = TransactionDisposition::parse(&reader.text()?)?;
        let ack_stage = reader.text()?;
        let entry = TransactionIndexEntry {
            transaction_identity: transaction_identity.clone(),
            material_digest_hex,
            record_identities,
            permit_identities,
            operation_identities,
            stream_identity,
            commit_generation,
            commit_revision,
            receipt_identity,
            authority_revision,
            disposition,
            ack_stage,
        };
        if index.entries.contains_key(&transaction_identity) {
            return Err(DLV::SnapshotUnknownField);
        }
        index.entries.insert(transaction_identity, entry);
    }
    if !reader.is_empty() {
        return Err(DLV::SnapshotUnknownField);
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(identity: &str, digest: &str, generation: u64) -> TransactionIndexEntry {
        TransactionIndexEntry {
            transaction_identity: identity.to_string(),
            material_digest_hex: digest.to_string(),
            record_identities: vec![format!("{identity}-record-1")],
            permit_identities: vec![format!("{identity}-permit-1")],
            operation_identities: vec![format!("{identity}-op-1")],
            stream_identity: "stream-p36".to_string(),
            commit_generation: generation,
            commit_revision: generation,
            receipt_identity: format!("{identity}-receipt"),
            authority_revision: 1,
            disposition: TransactionDisposition::Committed,
            ack_stage: "LOCAL_COMMIT_ACK_RETURNED".to_string(),
        }
    }

    #[test]
    fn codec_roundtrip_is_byte_deterministic() {
        let mut index = DurableTransactionIndex::new();
        index.register(sample("tx-b", "digest-b", 2)).unwrap();
        index.register(sample("tx-a", "digest-a", 1)).unwrap();
        let encoded_once = index.encode().unwrap();
        let encoded_twice = index.encode().unwrap();
        assert_eq!(encoded_once, encoded_twice);
        let decoded = DurableTransactionIndex::decode(&encoded_once).unwrap();
        assert_eq!(decoded, index);
        // BTree ordering: tx-a precedes tx-b on the wire regardless of insert.
        let a_pos = encoded_once
            .windows(4)
            .position(|w| w == b"tx-a")
            .expect("tx-a present");
        let b_pos = encoded_once
            .windows(4)
            .position(|w| w == b"tx-b")
            .expect("tx-b present");
        assert!(a_pos < b_pos);
    }

    #[test]
    fn lookup_distinguishes_absent_replay_and_conflict() {
        let mut index = DurableTransactionIndex::new();
        index.register(sample("tx-1", "material-1", 1)).unwrap();
        assert_eq!(
            index.lookup("tx-1", "material-1"),
            TransactionIndexDecision::Replay(sample("tx-1", "material-1", 1))
        );
        assert!(matches!(
            index.lookup("tx-1", "material-2"),
            TransactionIndexDecision::Conflict(_)
        ));
        assert_eq!(
            index.lookup("tx-unknown", "material-x"),
            TransactionIndexDecision::Absent
        );
    }

    #[test]
    fn truncated_and_foreign_bytes_fail_closed() {
        let mut index = DurableTransactionIndex::new();
        index.register(sample("tx-1", "material-1", 1)).unwrap();
        let encoded = index.encode().unwrap();
        assert!(DurableTransactionIndex::decode(&encoded[..encoded.len() - 1]).is_err());
        assert!(DurableTransactionIndex::decode(b"").is_err());
    }

    use crate::durable::snapshot::{
        StoredConsumption, StoredEnvelope, StoredRecord, StoredRecordCore,
    };
    use std::collections::{BTreeMap, BTreeSet};

    fn payload_with_record(idempotency_key: &str) -> LocalStatePayload {
        let core = StoredRecordCore {
            record_type: "AUDIT_BACKFILL".to_string(),
            primary_evidence_refs: Vec::new(),
            narrative_category: "backfill".to_string(),
            idempotency_key: idempotency_key.to_string(),
        };
        let envelope = StoredEnvelope {
            stream_security_boundary: "boundary-p36".to_string(),
            stream_audit_category: "category-p36".to_string(),
            stream_retention_class: "retain-standard".to_string(),
            seq: 1,
            previous_digest_hex: String::new(),
            writer_identity: "writer-p36".to_string(),
        };
        let record = StoredRecord {
            core,
            envelope,
            digest_hex: "digest-p36".to_string(),
        };
        LocalStatePayload {
            stream_security_boundary: "boundary-p36".to_string(),
            stream_audit_category: "category-p36".to_string(),
            stream_retention_class: "retain-standard".to_string(),
            records: vec![record],
            consumed: BTreeMap::new(),
            ledger_generation: 1,
        }
    }

    fn payload_with_consumption(append_identity: &str, permit: &str) -> LocalStatePayload {
        let consumption = StoredConsumption {
            append_identity: append_identity.to_string(),
            permit_fingerprint: permit.to_string(),
            domain_token: "REPAIR".to_string(),
            operation_id: "op-p36".to_string(),
            material_fingerprint: "material-p36".to_string(),
            stream_identity: "stream-p36".to_string(),
            seq: 1,
            generation: 1,
        };
        let mut consumed = BTreeMap::new();
        consumed.insert(append_identity.to_string(), consumption);
        LocalStatePayload {
            stream_security_boundary: "boundary-p36".to_string(),
            stream_audit_category: "category-p36".to_string(),
            stream_retention_class: "retain-standard".to_string(),
            records: Vec::new(),
            consumed,
            ledger_generation: 1,
        }
    }

    #[test]
    fn dangling_record_reference_is_dti_013() {
        let mut index = DurableTransactionIndex::new();
        index.register(sample("tx-1", "m1", 1)).unwrap();
        let payload = payload_with_record("some-other-record");
        let errors = index.verify_against_payload(&payload, 1, 1);
        assert!(errors.contains(&DTI::IndexRecordReferenceDangling));
    }

    #[test]
    fn dangling_permit_reference_is_dti_014() {
        let mut index = DurableTransactionIndex::new();
        index.register(sample("tx-1", "m1", 1)).unwrap();
        let payload = payload_with_consumption("append-1", "some-other-permit");
        let errors = index.verify_against_payload(&payload, 1, 1);
        assert!(errors.contains(&DTI::IndexPermitReferenceDangling));
    }

    #[test]
    fn entry_beyond_head_generation_is_dti_038() {
        let mut index = DurableTransactionIndex::new();
        index.register(sample("tx-1", "m1", 5)).unwrap();
        let payload = LocalStatePayload {
            stream_security_boundary: "b".to_string(),
            stream_audit_category: "c".to_string(),
            stream_retention_class: "r".to_string(),
            records: Vec::new(),
            consumed: BTreeMap::new(),
            ledger_generation: 0,
        };
        let errors = index.verify_against_payload(&payload, 1, 1);
        assert!(errors.contains(&DTI::SnapshotLogicalIdentityMismatch));
    }

    #[test]
    fn cross_transaction_permit_reuse_is_dti_012() {
        let mut index = DurableTransactionIndex::new();
        index.register(sample("tx-1", "m1", 1)).unwrap();
        let mut permits = BTreeSet::new();
        permits.insert("tx-1-permit-1".to_string());
        assert_eq!(
            index.detect_cross_transaction_permit_reuse(&permits, "tx-2"),
            Some(DTI::PermitReuseAcrossTransaction)
        );
        // Same transaction re-using its own permit is a replay, not a conflict.
        assert_eq!(
            index.detect_cross_transaction_permit_reuse(&permits, "tx-1"),
            None
        );
    }
}
