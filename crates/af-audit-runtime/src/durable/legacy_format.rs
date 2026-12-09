//! P44 pure historical frame construction (AF-PHASE-P44-EXECUTION@1 §6/§8).
//!
//! These helpers encode legacy V0/V1 snapshot *bytes* for the isolated
//! test-only fixture builders that live in the separate, `publish = false`
//! `af-audit-runtime-testkit` crate. They deliberately perform **no**
//! filesystem I/O, create no directories, publish no pointer or generation and
//! confer no write qualification: correctly encoded bytes with a valid digest
//! are never themselves an authority (INV-P44-04). The only release-reachable
//! recipe that turns snapshot bytes into persistent store state is the
//! authority-gated commit path (`commit_with_local_store_authority`) and the
//! genesis publication contract.
//!
//! The module is an explicit, audited exception to the private snapshot codec
//! surface: it exposes pure constructors returning owned byte buffers only,
//! never on-disk mutation primitives. It is classified
//! `NON_MUTATING_OBSERVATION` in the P44 global release mutation inventory.

use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::snapshot::{LocalDurableSnapshotV0, LocalStatePayload};
use crate::durable::snapshot_v1::LocalDurableSnapshotV1;
use crate::durable::store::payload_for_state;
use crate::durable::tx_index::DurableTransactionIndex;
use crate::protected_transaction::ProtectedAppendState;

/// A fully encoded legacy V0 frame plus its payload digest.
///
/// Carries bytes only; constructing one never touches a filesystem and never
/// validates a genesis lineage or a store authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyV0Frame {
    /// The encoded `AFP33LS0` snapshot bytes, ready for a test-only writer.
    pub bytes: Vec<u8>,
    /// SHA-256 hex digest of the embedded payload.
    pub payload_digest_hex: String,
}

/// A fully encoded legacy V1 frame plus its payload digest.
///
/// The frame carries an empty transaction index, matching the historical
/// fixture shape; it is not a committed business fact and cannot mint a
/// [`crate::durable::VerifiedLocalStoreAuthority`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyV1Frame {
    /// The encoded `AFP36LS1` snapshot bytes, ready for a test-only writer.
    pub bytes: Vec<u8>,
    /// SHA-256 hex digest of the embedded payload.
    pub payload_digest_hex: String,
}

/// Derives the protected-state payload used by both legacy codecs.
#[must_use]
fn legacy_payload_for_state(state: &ProtectedAppendState) -> LocalStatePayload {
    payload_for_state(state)
}

/// Purely encodes a generation-1 legacy V0 fixture frame.
///
/// No filesystem operation occurs; the caller (test-only testkit) remains
/// responsible for any sandbox-confined byte placement.
///
/// # Errors
/// DLV codec errors if the in-memory payload exceeds the snapshot budget.
pub fn encode_historical_v0_frame(
    store_identity: String,
    owner_identity: String,
    transaction_identity: &str,
    state: &ProtectedAppendState,
) -> Result<LegacyV0Frame, DLV> {
    let payload = legacy_payload_for_state(state);
    let snapshot = LocalDurableSnapshotV0::new(
        store_identity,
        1,
        owner_identity,
        1,
        transaction_identity.to_string(),
        1,
        None,
        payload,
    );
    let payload_digest_hex = snapshot.payload_digest_hex.clone();
    Ok(LegacyV0Frame {
        bytes: snapshot.encode()?,
        payload_digest_hex,
    })
}

/// Purely encodes a generation-1 legacy V1 fixture frame with an empty
/// transaction index.
///
/// No filesystem operation occurs; valid bytes alone never qualify as a
/// genesis proof, a protected commit or a store authority (INV-P44-04/05).
///
/// # Errors
/// DLV codec errors if the in-memory payload exceeds the snapshot budget.
pub fn encode_historical_v1_frame(
    store_identity: String,
    owner_identity: String,
    transaction_identity: &str,
    state: &ProtectedAppendState,
) -> Result<LegacyV1Frame, DLV> {
    let payload = legacy_payload_for_state(state);
    let snapshot = LocalDurableSnapshotV1::new(
        store_identity,
        1,
        owner_identity,
        1,
        transaction_identity.to_string(),
        1,
        None,
        payload,
        DurableTransactionIndex::new(),
    );
    let payload_digest_hex = snapshot.payload_digest_hex.clone();
    Ok(LegacyV1Frame {
        bytes: snapshot.encode()?,
        payload_digest_hex,
    })
}
