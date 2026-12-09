//! P40 strict, authority-free legacy static classification (§5.4).
//!
//! The two historical lock-free recovery entries
//! ([`super::LocalDurableTransactionStore::open`] and
//! [`super::LocalFileTransactionStorePrototype::open`]) used to reconstruct a
//! protected current head without any reader guard. P40 retires that success
//! behaviour: the public `open` symbols now fail closed on a committed head
//! (EBV-001/002) and only the guarded
//! [`super::VerifiedLocalBootstrapSession`] may produce an authoritative
//! recovery result carrying a store handle or protected state.
//!
//! A narrow, explicitly non-authoritative static analysis surface is still
//! required by the P33/P34 crash-supervision and structural gates, which must
//! classify on-disk artifacts (empty, prepared, committed, V0/V1, corrupt)
//! even when no lock is held. This module provides that surface. It is
//! deliberately incapable of conferring recovery or write authority:
//!
//! * it returns only immutable observational facts ([`LegacyStaticObservation`])
//!   — never a [`crate::durable::LocalDurableTransactionStore`] handle, never a
//!   [`crate::protected_transaction::ProtectedAppendState`], never a raw
//!   [`std::fs::File`];
//! * it never participates in current-head protected recovery, commit,
//!   initialization or admission decisions (EBV-046);
//! * a consumer that needs an authoritative recovery must re-enter
//!   [`super::protected_bootstrap`] and acquire a real shared reader guard.
//!
//! The lock-free reads here are the same byte checks the historical entries
//! performed; the security boundary is enforced by what the result type can
//! represent, not by hiding the function.

use crate::dlv::DurableLocalViolation as DLV;
use crate::dti::DurableTransactionIntegrityViolation as DTI;
use crate::durable::DurableTransactionError;
use crate::durable::LocalDurableTransactionStore;
use crate::durable::LocalRecoveryVerdict;
use crate::durable::recovery::recover_from_bytes;
use crate::durable::snapshot_v1::{LocalDurableSnapshotV1, is_v1_snapshot};
use crate::durable::store::{GEN_DIR, POINTER_NAME, TMP_DIR, ensure_within};
use std::fs;
use std::path::{Path, PathBuf};

/// A limited, non-authoritative observation of on-disk store artifacts.
///
/// Carries only classification facts: a version token, a verdict token, an
/// optional diagnostic code and the observed generation/revision. It has no
/// field capable of holding a write handle, reconstructed protected state or
/// lock identity, so it cannot be promoted into recovery or write authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyStaticObservation {
    /// Observed frame family: `"V0"`, `"V1"` or `"NONE"` when no head exists.
    pub version: &'static str,
    /// Stable machine verdict token (never an authority claim).
    pub verdict: &'static str,
    /// Corruption/integrity diagnostic code, when the head is not recoverable.
    pub diagnostic: Option<&'static str>,
    /// Generation named by the committed pointer, when one is present.
    pub generation: Option<u64>,
    /// State revision decoded from a valid V1 frame, when available.
    pub state_revision: Option<u64>,
}

impl LegacyStaticObservation {
    /// Whether the observation classified a recoverable committed head. This
    /// stays a factual label; it is not a recovery authority.
    #[must_use]
    pub fn is_committed(&self) -> bool {
        matches!(
            self.verdict,
            "DURABLE_COMMITTED_V1" | "LOCAL_RECOVERY_COMMITTED"
        )
    }
}

/// Lock-free V1 static classification. Mirrors the historical
/// `LocalDurableTransactionStore::open` byte logic but returns only
/// observational facts; the reconstructed handle is validated and discarded.
///
/// # Errors
/// Sandbox containment / I/O failures, propagated as the historical codes.
pub fn classify_v1_static(
    root: impl Into<PathBuf>,
    store_identity: &str,
) -> Result<LegacyStaticObservation, DurableTransactionError> {
    let canonical = fs::canonicalize(root.into()).map_err(|_| DLV::SandboxRootNotApproved)?;
    let pointer = canonical.join(POINTER_NAME);
    ensure_within(&canonical, &pointer)?;
    let Some(head) = super::tx_store::read_pointer(&canonical, store_identity)? else {
        return Ok(empty_observation(
            &canonical,
            "DURABLE_NOT_COMMITTED_WITH_EVIDENCE",
            "DURABLE_PREPARED_ONLY",
        ));
    };
    let snapshot_path = canonical
        .join(GEN_DIR)
        .join(format!("gen-{}.snap", head.generation));
    ensure_within(&canonical, &snapshot_path)?;
    if !snapshot_path.exists() {
        return Ok(corrupt_v1(DTI::DiskPointerSnapshotMissing));
    }
    let bytes = fs::read(&snapshot_path).map_err(|_| DLV::RecoverySnapshotMissing)?;
    if !is_v1_snapshot(&bytes) {
        // A V0 head under the V1 store is a legacy boundary, not a V1 recovery.
        return Ok(LegacyStaticObservation {
            version: "V0",
            verdict: "DURABLE_LEGACY_V0_WITHOUT_INDEX",
            diagnostic: None,
            generation: Some(head.generation),
            state_revision: None,
        });
    }
    let snapshot = match LocalDurableSnapshotV1::decode(&bytes, store_identity) {
        Ok(snapshot) => snapshot,
        Err(DLV::SnapshotDigestMismatch) => {
            return Ok(corrupt_v1(DTI::TransactionIndexDigestMismatch));
        }
        Err(_) => {
            return Ok(corrupt_v1(DTI::SnapshotLogicalIdentityMismatch));
        }
    };
    if snapshot.generation != head.generation {
        return Ok(corrupt_v1(DTI::DiskHeadChangedBetweenChecks));
    }
    // Run the identical index/payload cross-validation the guarded path uses,
    // then discard the handle: only generation/revision facts are returned.
    match LocalDurableTransactionStore::handle_from_v1_snapshot(
        canonical,
        store_identity,
        &snapshot,
    ) {
        Ok((_store, _state, generation, revision)) => Ok(LegacyStaticObservation {
            version: "V1",
            verdict: "DURABLE_COMMITTED_V1",
            diagnostic: None,
            generation: Some(generation),
            state_revision: Some(revision),
        }),
        Err(DurableTransactionError::Integrity(dti)) => Ok(corrupt_v1(dti)),
        Err(error) => Err(error),
    }
}

/// Lock-free V0 static classification. Mirrors the historical
/// `LocalFileTransactionStorePrototype::open` byte logic but returns only
/// observational facts; reconstructed protected state is discarded.
///
/// # Errors
/// Sandbox containment / I/O failures, propagated as the historical codes.
pub fn classify_v0_static(
    root: impl Into<PathBuf>,
    store_identity: &str,
) -> Result<LegacyStaticObservation, DLV> {
    let canonical = fs::canonicalize(root.into()).map_err(|_| DLV::SandboxRootNotApproved)?;
    let pointer = canonical.join(POINTER_NAME);
    ensure_within(&canonical, &pointer)?;
    if !pointer.exists() {
        return Ok(empty_observation(
            &canonical,
            "LOCAL_RECOVERY_NOT_COMMITTED_WITH_EVIDENCE",
            "LOCAL_RECOVERY_PREPARED_ONLY",
        ));
    }
    let raw = fs::read_to_string(&pointer).map_err(|_| DLV::RecoveryPointerCorrupt)?;
    let mut lines = raw.lines();
    let pointer_store = lines.next().unwrap_or_default();
    let generation: u64 = match lines.next().and_then(|value| value.parse().ok()) {
        Some(generation) => generation,
        None => {
            return Ok(LegacyStaticObservation {
                version: "NONE",
                verdict: "LOCAL_RECOVERY_CORRUPTED",
                diagnostic: Some(DLV::RecoveryPointerCorrupt.code()),
                generation: None,
                state_revision: None,
            });
        }
    };
    if pointer_store != store_identity {
        return Ok(LegacyStaticObservation {
            version: "NONE",
            verdict: "LOCAL_RECOVERY_CORRUPTED",
            diagnostic: Some(DLV::SnapshotForeignStoreIdentity.code()),
            generation: None,
            state_revision: None,
        });
    }
    let snapshot_path = canonical
        .join(GEN_DIR)
        .join(format!("gen-{generation}.snap"));
    ensure_within(&canonical, &snapshot_path)?;
    if !snapshot_path.exists() {
        return Ok(LegacyStaticObservation {
            version: "NONE",
            verdict: "LOCAL_RECOVERY_CORRUPTED",
            diagnostic: Some(DLV::RecoverySnapshotMissing.code()),
            generation: Some(generation),
            state_revision: None,
        });
    }
    let bytes = fs::read(&snapshot_path).map_err(|_| DLV::RecoverySnapshotMissing)?;
    let outcome = recover_from_bytes(&bytes, store_identity);
    let diagnostic = match &outcome.verdict {
        LocalRecoveryVerdict::Corrupted(dlv) => Some(dlv.code()),
        // UnsupportedVersion is a unit verdict but always names DLV-008.
        LocalRecoveryVerdict::UnsupportedVersion => Some(DLV::SnapshotUnsupportedVersion.code()),
        _ => None,
    };
    // The reconstructed `outcome.state` is intentionally dropped: callers get
    // only the verdict/diagnostic/generation, never protected state authority.
    Ok(LegacyStaticObservation {
        version: "V0",
        verdict: outcome.verdict.as_str(),
        diagnostic,
        generation: Some(generation),
        state_revision: None,
    })
}

/// The observational empty/prepared verdict for a pointer-less sandbox. This
/// is never a safe-to-initialize authority (EBV-018/021). The verdict tokens
/// are supplied by the caller so V0 (`LOCAL_RECOVERY_*`) and V1
/// (`DURABLE_*`) classifications keep their historical vocabulary.
fn empty_observation(
    canonical: &Path,
    empty_token: &'static str,
    prepared_token: &'static str,
) -> LegacyStaticObservation {
    let has_candidates =
        fs::read_dir(canonical.join(TMP_DIR)).is_ok_and(|mut iter| iter.next().is_some());
    let verdict = if has_candidates {
        prepared_token
    } else {
        empty_token
    };
    LegacyStaticObservation {
        version: "NONE",
        verdict,
        diagnostic: None,
        generation: None,
        state_revision: None,
    }
}

/// Builds a corrupt V1 observation carrying the precise integrity diagnostic.
fn corrupt_v1(dti: DTI) -> LegacyStaticObservation {
    LegacyStaticObservation {
        version: "V1",
        verdict: "DURABLE_CORRUPTED",
        diagnostic: Some(dti.code()),
        generation: None,
        state_revision: None,
    }
}
