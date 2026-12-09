//! P41 genesis replay and conflict resolution (AF-PHASE-P41-EXECUTION@1 §9).
//!
//! A retry after publication must not create a second logical store. Replay
//! reads the committed generation-1 snapshot (under the same on-disk facts the
//! protected boundary uses) and compares its bound genesis request identity
//! with the presented request: the identical request returns the identical
//! genesis (idempotent), a different request on the same store conflicts, and
//! missing/partial history routes to recovery rather than a fresh rebuild.

use super::GenesisError;
use super::identity::{GenesisIdentity, GenesisRequest, GenesisRequestIdentity};
use super::publication::LocalGenesisReceipt;
use crate::durable::crash::writer::WRITER_LOCK_NAME;
use crate::durable::snapshot_v1::{LocalDurableSnapshotV1, is_v1_snapshot};
use crate::durable::store::{GEN_DIR, POINTER_NAME};
use crate::gnv::GenesisNamespaceViolation as GNV;
use crate::integrity::frame_hash;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// The outcome of replaying a genesis request against an initialized store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenesisReplayOutcome {
    /// Stable verdict token.
    pub verdict: &'static str,
    /// The recovered genesis receipt on an idempotent replay.
    pub receipt: Option<LocalGenesisReceipt>,
}

/// Replays a genesis request against an existing committed genesis.
///
/// # Errors
/// GNV-048 when no pointer is published (partial/unknown history), GNV-015 when
/// the stable lock is missing, GNV-021/041 for unreadable or legacy generations,
/// GNV-036 when the request identity does not match the committed genesis.
pub fn replay_genesis(
    root: &Path,
    request: &GenesisRequest,
) -> Result<GenesisReplayOutcome, GenesisError> {
    let canonical = std::fs::canonicalize(root).map_err(|_| GNV::SandboxAdmissionNotApproved)?;

    // A replay requires a published pointer; its absence is partial history.
    let pointer_path = canonical.join(POINTER_NAME);
    if !pointer_path.exists() {
        return Err(GNV::GenesisHistoryUnknownRecoveryRequired.into());
    }
    let head = crate::durable::tx_store::read_pointer(&canonical, &request.store_identity)
        .map_err(|_| GNV::GenesisHistoryUnknownRecoveryRequired)?
        .ok_or(GNV::GenesisHistoryUnknownRecoveryRequired)?;

    // The stable lock object must still name the domain.
    let lock_path = canonical.join(WRITER_LOCK_NAME);
    if !lock_path.exists() {
        return Err(GNV::LockObjectMissingForRecovery.into());
    }
    let lock_metadata =
        std::fs::symlink_metadata(&lock_path).map_err(|_| GNV::LockObjectMissingForRecovery)?;
    if lock_metadata.file_type().is_symlink() {
        return Err(GNV::SymlinkEscapeRejected.into());
    }

    let gen_path = canonical
        .join(GEN_DIR)
        .join(format!("gen-{}.snap", head.generation));
    let bytes = std::fs::read(&gen_path).map_err(|_| GNV::GenerationPublicationFailed)?;
    if !is_v1_snapshot(&bytes) {
        // A V0/legacy head cannot be replayed as a verified genesis.
        return Err(GNV::LegacyV0GenesisFabricationRejected.into());
    }
    let snapshot = LocalDurableSnapshotV1::decode(&bytes, &request.store_identity)
        .map_err(|_| GNV::GenesisHistoryUnknownRecoveryRequired)?;

    let presented = GenesisRequestIdentity::from_request(request);
    if snapshot.transaction_identity != presented.as_hex() {
        // A different request identity on the same committed store conflicts;
        // genesis is never overwritten with a second identity.
        return Err(GNV::DifferentRequestSameStoreConflict.into());
    }

    let genesis_identity = GenesisIdentity::from_request(request, &presented);
    let snapshot_digest_hex = frame_hash("p41.genesis-snapshot/1-draft", &bytes)
        .as_hex()
        .to_string();
    let receipt = LocalGenesisReceipt::recovered(
        request,
        genesis_identity.as_hex().to_string(),
        presented.as_hex().to_string(),
        snapshot.generation,
        snapshot.state_revision,
        lock_metadata.dev(),
        lock_metadata.ino(),
        snapshot_digest_hex,
    );
    Ok(GenesisReplayOutcome {
        verdict: "GENESIS_IDEMPOTENT_REPLAY",
        receipt: Some(receipt),
    })
}
