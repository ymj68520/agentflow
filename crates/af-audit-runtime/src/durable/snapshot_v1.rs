//! P36 experimental local durable snapshot version 1 (`LocalDurableSnapshotV1`).
//!
//! V1 is an internal, non-wire, non-ABI extension of the P33
//! [`super::snapshot::LocalDurableSnapshotV0`]. It keeps the exact V0 header
//! and payload encoding and appends two frames: the canonical
//! [`super::tx_index::DurableTransactionIndex`] and its integrity digest.
//! Because the index rides inside the same snapshot byte blob that the
//! existing temp-file/rename/dir-sync sequence publishes, the protected state
//! and its transaction history become observable as one recoverable unit:
//! there is no separate index file whose publication could land between two
//! snapshots (AF-PHASE-P36-EXECUTION@1 §4.3).
//!
//! Compatibility discipline (§4.4/§9.1):
//! - the V0 magic/version/codec is untouched and V0 fixtures stay read-only;
//! - V1 is recognised by its own magic `AFP36LS1`, never by guessing;
//! - a V0 store cannot be asked to prove V1 replay history — the caller
//!   receives an explicit legacy verdict instead of a fabricated empty index;
//! - no historical V0 byte is ever migrated in place.
//!
//! Digests remain plain internal SHA-256 content checks (non-HashV1).

use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::snapshot::{
    LocalStatePayload, MAX_SNAPSHOT_BYTES, PAYLOAD_DIGEST_TAG, decode_payload, encode_payload,
};
use crate::durable::tx_index::DurableTransactionIndex;
use crate::integrity::frame_hash;

/// Magic prefix identifying a LocalDurableSnapshotV1.
pub const SNAPSHOT_V1_MAGIC: &[u8; 8] = b"AFP36LS1";
/// Only this format version is accepted during V1 recovery.
pub const SNAPSHOT_V1_VERSION: u32 = 1;

/// The full on-disk V1 snapshot: V0-equivalent header and payload plus the
/// durable transaction index and its digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalDurableSnapshotV1 {
    pub store_identity: String,
    pub generation: u64,
    pub owner_identity: String,
    pub owner_fence: u64,
    pub transaction_identity: String,
    pub state_revision: u64,
    pub previous_generation: Option<u64>,
    pub payload_digest_hex: String,
    pub payload: LocalStatePayload,
    pub index_digest_hex: String,
    pub index: DurableTransactionIndex,
}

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

    fn raw(&mut self, value: &[u8]) -> Result<(), DLV> {
        let length = u32::try_from(value.len()).map_err(|_| DLV::SnapshotPayloadLengthMismatch)?;
        self.u32(length);
        self.bytes.extend_from_slice(value);
        Ok(())
    }

    fn text(&mut self, value: &str) -> Result<(), DLV> {
        self.raw(value.as_bytes())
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

    fn raw(&mut self) -> Result<&'a [u8], DLV> {
        let length = self.u32()? as usize;
        self.take(length)
    }

    fn text(&mut self) -> Result<String, DLV> {
        self.raw().and_then(|bytes| {
            std::str::from_utf8(bytes)
                .map(str::to_string)
                .map_err(|_| DLV::SnapshotUnknownField)
        })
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

impl LocalDurableSnapshotV1 {
    /// Builds a V1 snapshot from a derived payload and the committed index,
    /// computing both integrity digests and binding them to the header.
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
        index: DurableTransactionIndex,
    ) -> Self {
        let payload_bytes = encode_payload(&payload).expect("in-memory payload fits budget");
        let payload_digest_hex = frame_hash(PAYLOAD_DIGEST_TAG, &payload_bytes)
            .as_hex()
            .to_string();
        let index_digest_hex = index.integrity_digest_hex();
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
            index_digest_hex,
            index,
        }
    }

    /// Encodes the full V1 snapshot and verifies both declared digests.
    pub(crate) fn encode(&self) -> Result<Vec<u8>, DLV> {
        let payload_bytes = encode_payload(&self.payload)?;
        if frame_hash(PAYLOAD_DIGEST_TAG, &payload_bytes).as_hex() != self.payload_digest_hex {
            return Err(DLV::SnapshotDigestMismatch);
        }
        let index_bytes = self.index.encode()?;
        if self.index.integrity_digest_hex() != self.index_digest_hex {
            return Err(DLV::SnapshotDigestMismatch);
        }
        let mut writer = Writer::new();
        writer.raw(SNAPSHOT_V1_MAGIC)?;
        writer.u32(SNAPSHOT_V1_VERSION);
        writer.text(&self.store_identity)?;
        writer.u64(self.generation);
        writer.text(&self.owner_identity)?;
        writer.u64(self.owner_fence);
        writer.text(&self.transaction_identity)?;
        writer.u64(self.state_revision);
        writer.optional_u64(self.previous_generation);
        writer.text(&self.payload_digest_hex)?;
        writer.raw(&payload_bytes)?;
        writer.text(&self.index_digest_hex)?;
        writer.raw(&index_bytes)?;
        if writer.bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(DLV::SnapshotSizeBudgetExceeded);
        }
        Ok(writer.bytes)
    }

    /// Decodes and validates magic, version, length bounds, both digests and
    /// the single-writer store identity. The caller additionally cross-checks
    /// the index against the payload and the on-disk generation.
    pub(crate) fn decode(bytes: &[u8], expected_store_identity: &str) -> Result<Self, DLV> {
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(DLV::SnapshotSizeBudgetExceeded);
        }
        let mut reader = Reader::new(bytes);
        let magic = reader.raw()?;
        if magic != SNAPSHOT_V1_MAGIC {
            return Err(DLV::SnapshotMagicMismatch);
        }
        if reader.u32()? != SNAPSHOT_V1_VERSION {
            return Err(DLV::SnapshotUnsupportedVersion);
        }
        let store_identity = reader.text()?;
        if store_identity != expected_store_identity {
            return Err(DLV::SnapshotForeignStoreIdentity);
        }
        let generation = reader.u64()?;
        let owner_identity = reader.text()?;
        let owner_fence = reader.u64()?;
        let transaction_identity = reader.text()?;
        let state_revision = reader.u64()?;
        let previous_generation = reader.optional_u64()?;
        let payload_digest_hex = reader.text()?;
        let payload_bytes = reader.raw()?;
        let index_digest_hex = reader.text()?;
        let index_bytes = reader.raw()?;
        if !reader.is_empty() {
            return Err(DLV::SnapshotUnknownField);
        }
        let payload = decode_payload(payload_bytes)?;
        if frame_hash(PAYLOAD_DIGEST_TAG, payload_bytes).as_hex() != payload_digest_hex {
            return Err(DLV::SnapshotDigestMismatch);
        }
        let index = DurableTransactionIndex::decode(index_bytes)?;
        if index.integrity_digest_hex() != index_digest_hex {
            return Err(DLV::SnapshotDigestMismatch);
        }
        Ok(Self {
            store_identity,
            generation,
            owner_identity,
            owner_fence,
            transaction_identity,
            state_revision,
            previous_generation,
            payload_digest_hex,
            payload,
            index_digest_hex,
            index,
        })
    }
}

/// Returns true when `bytes` carry the V1 magic, allowing the recovery path
/// to dispatch on format without attempting a full decode. Both snapshot
/// codecs length-prefix the eight-byte magic (`u32` length then magic), so the
/// magic occupies bytes 4..12 of every well-formed frame.
pub(crate) fn is_v1_snapshot(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && bytes[..4] == [0, 0, 0, 8] && &bytes[4..12] == SNAPSHOT_V1_MAGIC
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durable::snapshot::LocalStatePayload;
    use std::collections::BTreeMap;

    fn empty_payload() -> LocalStatePayload {
        LocalStatePayload {
            stream_security_boundary: "boundary-p36".to_string(),
            stream_audit_category: "category-p36".to_string(),
            stream_retention_class: "retain-standard".to_string(),
            records: Vec::new(),
            consumed: BTreeMap::new(),
            ledger_generation: 0,
        }
    }

    #[test]
    fn v1_roundtrip_preserves_header_payload_and_empty_index() {
        let snapshot = LocalDurableSnapshotV1::new(
            "store-p36".to_string(),
            1,
            "owner-p36".to_string(),
            1,
            "tx-1".to_string(),
            1,
            None,
            empty_payload(),
            DurableTransactionIndex::new(),
        );
        let bytes = snapshot.encode().unwrap();
        assert!(is_v1_snapshot(&bytes));
        let decoded = LocalDurableSnapshotV1::decode(&bytes, "store-p36").unwrap();
        assert_eq!(decoded, snapshot);
    }

    #[test]
    fn foreign_store_magic_and_trailing_bytes_fail_closed() {
        let snapshot = LocalDurableSnapshotV1::new(
            "store-p36".to_string(),
            1,
            "owner".to_string(),
            1,
            "tx".to_string(),
            1,
            None,
            empty_payload(),
            DurableTransactionIndex::new(),
        );
        let mut bytes = snapshot.encode().unwrap();
        assert!(LocalDurableSnapshotV1::decode(&bytes, "foreign").is_err());
        bytes.push(0x00);
        assert!(LocalDurableSnapshotV1::decode(&bytes, "store-p36").is_err());
        assert!(!is_v1_snapshot(b"AFP33LS0-rest"));
    }
}
