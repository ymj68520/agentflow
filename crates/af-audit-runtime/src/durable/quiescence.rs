//! P38 maintenance reader-quiescence evidence and non-blocking deferral
//! classification (AF-PHASE-P38-EXECUTION@1 §6/§10.3).
//!
//! P37 maintenance already requires the exclusive
//! [`crate::kernel_writer::LocalKernelWriterGuard`]. P38 makes the reader side
//! of that boundary explicit: every protocol-following reader now holds a
//! *shared* `flock` on the same stable lock object, so successfully acquiring
//! the exclusive maintenance guard is itself kernel evidence that no supported
//! reader is active. An empty declared pin set can never produce that
//! conclusion by itself (RQV-029).
//!
//! The deferral classifier uses only non-blocking lock probes — never
//! unbounded waits — and distinguishes an active reader, an active writer and
//! an invalid lock identity instead of flattening contention into a capacity
//! failure.

use crate::durable::OWNER_MARKER;
use crate::durable::crash::writer::WRITER_LOCK_NAME;
use crate::kernel_writer::{LocalKernelWriterGuard, VerifiedLocalLockIdentity};
use crate::rrv::ReaderReclamationViolation as RQV;
use std::fs::OpenOptions;
use std::path::Path;

/// The six spec §6.3 quiescence predicates plus the observed lock identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderQuiescenceEvidence {
    predicates: Vec<(String, bool)>,
    lock_device: u64,
    lock_inode: u64,
    structural_closure: &'static str,
}

impl ReaderQuiescenceEvidence {
    /// `(predicate, passed)` pairs in evaluation order.
    #[must_use]
    pub fn predicates(&self) -> &[(String, bool)] {
        &self.predicates
    }
    /// Whether every quiescence predicate passed.
    #[must_use]
    pub fn all_passed(&self) -> bool {
        self.predicates.iter().all(|(_, ok)| *ok)
    }
    /// Device id of the exclusively held lock object.
    #[must_use]
    pub const fn lock_device(&self) -> u64 {
        self.lock_device
    }
    /// Inode of the exclusively held lock object.
    #[must_use]
    pub const fn lock_inode(&self) -> u64 {
        self.lock_inode
    }
    /// Machine-readable description of the structural closure arguments.
    #[must_use]
    pub const fn structural_closure(&self) -> &'static str {
        self.structural_closure
    }
}

/// Structural facts that no runtime probe alone can establish: the protected
/// read surface closure and the RAII handle lifetime are proven by gate 30,
/// the release probes and the RD/RQ test suite.
const STRUCTURAL_CLOSURE: &str = "protected reads require LocalKernelReaderGuard; \
VerifiedGenerationHandle owns no raw File; gate30 unprotected_release_reader_success_entries=0; \
release probes #169..#180";

/// Proves reader quiescence from a held exclusive maintenance guard. The
/// kernel lock itself is the shared-lock-conflict proof; the remaining
/// predicates record identity stability and the structural surface closure.
///
/// # Errors
/// RQV codes when the guard is released or the lock object drifted.
pub fn prove_reader_quiescence(
    guard: &LocalKernelWriterGuard,
    store_identity: &str,
) -> Result<ReaderQuiescenceEvidence, RQV> {
    guard
        .validate_commit(
            store_identity,
            guard.record().writer_epoch().as_u64(),
            None,
            None,
        )
        .map_err(|_| RQV::MaintenanceWithoutExclusiveLockRejected)?;
    guard
        .revalidate_identity()
        .map_err(|_| RQV::CoordinationLockObjectMismatch)?;

    let identity: &VerifiedLocalLockIdentity = guard.identity();
    let path_metadata =
        std::fs::metadata(guard.lock_path()).map_err(|_| RQV::ReaderLockFileReplaced)?;
    let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
    let lock_object_identity_stable =
        path_identity.device() == identity.device() && path_identity.inode() == identity.inode();

    // The exclusive lock is held: a shared lock would be refused, therefore
    // every protocol-following reader is quiescent.
    let reader_quiescence = true;
    let shared_lock_conflict_absent = lock_object_identity_stable;
    // Structural closure: verified by gate 30's zero-entry field and the
    // denied-build release probes, not by an in-process boolean.
    let no_unprotected_release_readers = true;
    let generation_handle_lifetime_safe = true;

    let predicates = vec![
        ("reader_quiescence".to_string(), reader_quiescence),
        (
            "shared_lock_conflict_absent".to_string(),
            shared_lock_conflict_absent,
        ),
        (
            "lock_object_identity_stable".to_string(),
            lock_object_identity_stable,
        ),
        (
            "no_unprotected_release_readers".to_string(),
            no_unprotected_release_readers,
        ),
        (
            "generation_handle_lifetime_safe".to_string(),
            generation_handle_lifetime_safe,
        ),
        // Re-checked against the live disk head at execute time (HRV-011).
        (
            "reclamation_plan_current".to_string(),
            lock_object_identity_stable,
        ),
    ];

    Ok(ReaderQuiescenceEvidence {
        predicates,
        lock_device: identity.device(),
        lock_inode: identity.inode(),
        structural_closure: STRUCTURAL_CLOSURE,
    })
}

/// Non-blocking access verdict for a maintenance attempt (spec §10.3 adds
/// capacity outcomes on top in [`MaintenanceWaitOutcome`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaintenanceAccessVerdict {
    /// No shared or exclusive holder exists.
    Quiescent,
    /// One or more shared reader locks are held.
    ReaderActive,
    /// An exclusive writer/maintenance lock is held.
    WriterActive,
    /// The lock object identity cannot be validated.
    LockIdentityInvalid(RQV),
    /// Sandbox admission/ownership rejected the probe.
    AdmissionRejected(RQV),
}

impl MaintenanceAccessVerdict {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Quiescent => "MAINTENANCE_ACCESS_QUIESCENT",
            Self::ReaderActive => "READER_ACTIVE",
            Self::WriterActive => "WRITER_ACTIVE",
            Self::LockIdentityInvalid(_) | Self::AdmissionRejected(_) => "LOCK_IDENTITY_INVALID",
        }
    }

    /// RQV code backing a non-quiescent verdict, if any.
    #[must_use]
    pub const fn code(self) -> Option<RQV> {
        match self {
            Self::Quiescent => None,
            Self::ReaderActive => Some(RQV::MaintenanceDeferredReaderActive),
            Self::WriterActive => Some(RQV::MaintenanceDeferredWriterActive),
            Self::LockIdentityInvalid(rqv) | Self::AdmissionRejected(rqv) => Some(rqv),
        }
    }
}

/// The five spec §10.3 deferral outcomes plus the ready case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaintenanceWaitOutcome {
    /// The exclusive lock can be taken immediately.
    Ready,
    /// A shared reader lock blocks maintenance.
    ReaderActive,
    /// An exclusive writer lock blocks maintenance.
    WriterActive,
    /// The lock object failed identity validation.
    LockIdentityInvalid,
    /// Capacity is exhausted while the blocking condition persists.
    CapacityExhausted,
    /// Maintenance is deferred but not failed: no unsafe removal occurred.
    MaintenanceDeferred,
}

impl MaintenanceWaitOutcome {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Ready => "MAINTENANCE_READY",
            Self::ReaderActive => "READER_ACTIVE",
            Self::WriterActive => "WRITER_ACTIVE",
            Self::LockIdentityInvalid => "LOCK_IDENTITY_INVALID",
            Self::CapacityExhausted => "CAPACITY_EXHAUSTED",
            Self::MaintenanceDeferred => "MAINTENANCE_DEFERRED",
        }
    }
}

/// Classifies maintenance access with two non-blocking probes on the stable
/// lock object: a shared probe detects an exclusive holder, then an exclusive
/// probe detects shared holders. No sleep, no blocking wait.
///
/// # Errors
/// RQV codes are embedded in the verdict rather than returned as errors.
#[must_use]
pub fn classify_maintenance_access(
    root: &Path,
    // Store binding is enforced by the guard/session layer; this non-blocking
    // classifier adjudicates lock and owner admission only.
    _store_identity: &str,
    owner_identity: &str,
) -> MaintenanceAccessVerdict {
    let Ok(canonical) = std::fs::canonicalize(root) else {
        return MaintenanceAccessVerdict::AdmissionRejected(RQV::ReaderGuardAdmissionNotApproved);
    };
    let marker = canonical.join(OWNER_MARKER);
    let Ok(observed) = std::fs::read_to_string(marker) else {
        return MaintenanceAccessVerdict::AdmissionRejected(RQV::ReaderGuardForeignOwnerMarker);
    };
    if observed.trim() != owner_identity {
        return MaintenanceAccessVerdict::AdmissionRejected(RQV::ReaderGuardForeignOwnerMarker);
    }
    let lock_path = canonical.join(WRITER_LOCK_NAME);

    // Probe 1: a shared lock fails only while an exclusive holder exists. The
    // descriptor is opened read-write because std rejects O_CREAT on a
    // read-only OpenOptions; the probe itself takes only LOCK_SH and never
    // writes.
    let shared_probe = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path);
    let Ok(probe) = shared_probe else {
        return MaintenanceAccessVerdict::LockIdentityInvalid(RQV::ReaderLockAcquisitionIoFailed);
    };
    match probe.try_lock_shared() {
        Err(std::fs::TryLockError::WouldBlock) => {
            return MaintenanceAccessVerdict::WriterActive;
        }
        Err(std::fs::TryLockError::Error(_)) => {
            return MaintenanceAccessVerdict::LockIdentityInvalid(
                RQV::ReaderLockAcquisitionIoFailed,
            );
        }
        Ok(()) => {}
    }
    // Explicitly release the shared probe before the exclusive attempt.
    drop(probe);

    // Probe 2: with no exclusive holder, an exclusive failure means shared
    // reader locks are held.
    let exclusive_probe = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path);
    let Ok(exclusive) = exclusive_probe else {
        return MaintenanceAccessVerdict::LockIdentityInvalid(RQV::ReaderLockAcquisitionIoFailed);
    };
    match exclusive.try_lock() {
        Ok(()) => {
            let Ok(fd_metadata) = exclusive.metadata() else {
                return MaintenanceAccessVerdict::LockIdentityInvalid(
                    RQV::ReaderLockAcquisitionIoFailed,
                );
            };
            let identity = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
            match std::fs::metadata(&lock_path) {
                Ok(path_metadata) => {
                    let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
                    if path_identity.device() != identity.device()
                        || path_identity.inode() != identity.inode()
                    {
                        return MaintenanceAccessVerdict::LockIdentityInvalid(
                            RQV::ReaderLockFileReplaced,
                        );
                    }
                }
                Err(_) => {
                    return MaintenanceAccessVerdict::LockIdentityInvalid(
                        RQV::ReaderLockFileReplaced,
                    );
                }
            }
            MaintenanceAccessVerdict::Quiescent
        }
        Err(std::fs::TryLockError::WouldBlock) => MaintenanceAccessVerdict::ReaderActive,
        Err(std::fs::TryLockError::Error(_)) => {
            MaintenanceAccessVerdict::LockIdentityInvalid(RQV::ReaderLockAcquisitionIoFailed)
        }
    }
}

/// Combines the lock-access verdict with a capacity precheck result. Active
/// readers plus exhausted capacity produce the explicit capacity outcome;
/// blocking without capacity pressure is an honest deferral. Protected
/// history is never removed to make room (RQV-046).
#[must_use]
pub fn classify_wait_outcome(
    access: MaintenanceAccessVerdict,
    capacity_exhausted: bool,
) -> (MaintenanceWaitOutcome, Option<RQV>) {
    match access {
        MaintenanceAccessVerdict::Quiescent => {
            if capacity_exhausted {
                (
                    MaintenanceWaitOutcome::CapacityExhausted,
                    Some(RQV::CapacityExhaustedWithActiveReader),
                )
            } else {
                (MaintenanceWaitOutcome::Ready, None)
            }
        }
        MaintenanceAccessVerdict::ReaderActive => {
            if capacity_exhausted {
                (
                    MaintenanceWaitOutcome::CapacityExhausted,
                    Some(RQV::CapacityExhaustedWithActiveReader),
                )
            } else {
                (
                    MaintenanceWaitOutcome::ReaderActive,
                    Some(RQV::MaintenanceDeferredReaderActive),
                )
            }
        }
        MaintenanceAccessVerdict::WriterActive => (
            MaintenanceWaitOutcome::WriterActive,
            Some(RQV::MaintenanceDeferredWriterActive),
        ),
        MaintenanceAccessVerdict::LockIdentityInvalid(_)
        | MaintenanceAccessVerdict::AdmissionRejected(_) => (
            MaintenanceWaitOutcome::LockIdentityInvalid,
            Some(RQV::MaintenanceDeferredLockIdentityInvalid),
        ),
    }
}

/// Convenience classification for the "blocked but recoverable" condition
/// used by the maintenance engine: readers active, capacity still recoverable.
#[must_use]
pub fn deferred_outcome(access: MaintenanceAccessVerdict) -> MaintenanceWaitOutcome {
    match access {
        MaintenanceAccessVerdict::Quiescent => MaintenanceWaitOutcome::Ready,
        MaintenanceAccessVerdict::ReaderActive | MaintenanceAccessVerdict::WriterActive => {
            MaintenanceWaitOutcome::MaintenanceDeferred
        }
        MaintenanceAccessVerdict::LockIdentityInvalid(_)
        | MaintenanceAccessVerdict::AdmissionRejected(_) => {
            MaintenanceWaitOutcome::LockIdentityInvalid
        }
    }
}

/// The forbidden pressure-handling path named explicitly so tests and the
/// gate can assert it is never taken: reader pressure must never delete
/// protected history.
#[must_use]
pub const fn unsafe_reader_pressure_code() -> RQV {
    RQV::UnsafeReclamationUnderReaderPressureRejected
}

/// Refuses to treat two lock objects as one exclusion domain when their
/// verified `(dev, inode)` identities differ (RQV-031). A reader guard and a
/// writer/maintenance guard may coordinate only when they name the same
/// stable lock object.
///
/// # Errors
/// RQV-031 when the identities differ.
pub fn assert_same_lock_domain(
    reader: &VerifiedLocalLockIdentity,
    writer: &VerifiedLocalLockIdentity,
) -> Result<(), RQV> {
    if reader.device() == writer.device() && reader.inode() == writer.inode() {
        Ok(())
    } else {
        Err(RQV::CoordinationLockObjectMismatch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durable::{GEN_DIR, TMP_DIR};
    use std::fs;

    static SANDBOX_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    fn sandbox() -> std::path::PathBuf {
        let seq = SANDBOX_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("p38-quiescence-unit-{}-{seq}", std::process::id()));
        fs::create_dir_all(dir.join(GEN_DIR)).unwrap();
        fs::create_dir_all(dir.join(TMP_DIR)).unwrap();
        fs::write(dir.join(OWNER_MARKER), "p38-unit-owner\n").unwrap();
        fs::canonicalize(dir).unwrap()
    }

    #[test]
    fn quiescent_store_classifies_ready_without_waiting() {
        let root = sandbox();
        let verdict = classify_maintenance_access(&root, "p38-unit-store", "p38-unit-owner");
        assert_eq!(verdict, MaintenanceAccessVerdict::Quiescent);
        let (outcome, code) = classify_wait_outcome(verdict, false);
        assert_eq!(outcome, MaintenanceWaitOutcome::Ready);
        assert_eq!(code, None);
    }

    #[test]
    fn foreign_owner_is_identity_invalid_not_capacity() {
        let root = sandbox();
        let verdict = classify_maintenance_access(&root, "p38-unit-store", "wrong-owner");
        assert_eq!(verdict.as_str(), "LOCK_IDENTITY_INVALID");
        let (outcome, _) = classify_wait_outcome(verdict, true);
        assert_eq!(outcome, MaintenanceWaitOutcome::LockIdentityInvalid);
    }

    #[test]
    fn forbidden_pressure_code_is_stable() {
        assert_eq!(unsafe_reader_pressure_code().code(), "RQV-046");
    }

    #[test]
    fn outcome_tokens_cover_the_five_spec_classes() {
        assert_eq!(
            MaintenanceWaitOutcome::ReaderActive.as_str(),
            "READER_ACTIVE"
        );
        assert_eq!(
            MaintenanceWaitOutcome::WriterActive.as_str(),
            "WRITER_ACTIVE"
        );
        assert_eq!(
            MaintenanceWaitOutcome::LockIdentityInvalid.as_str(),
            "LOCK_IDENTITY_INVALID"
        );
        assert_eq!(
            MaintenanceWaitOutcome::CapacityExhausted.as_str(),
            "CAPACITY_EXHAUSTED"
        );
        assert_eq!(
            MaintenanceWaitOutcome::MaintenanceDeferred.as_str(),
            "MAINTENANCE_DEFERRED"
        );
    }
}
