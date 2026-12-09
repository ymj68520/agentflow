//! P46 unified cleanup exclusion domain (AF-PHASE-P46-EXECUTION@1 §7/§8).
//!
//! Before P46 the P45 cleanup entry proved owner marker, store provenance and
//! per-file identity but never entered the cooperative kernel lock domain, so
//! a concurrent committer, genesis initializer or maintenance pass could hold
//! `writer.lock` while cleanup enumerated the same directories. This module
//! closes that gap without weakening any P45 check: cleanup now takes the
//! *same* stable lock object (`writer.lock`) through a non-blocking exclusive
//! `flock`, so every operation that may change the persistent store layout —
//! protected commit, genesis publication, history maintenance and cleanup —
//! shares one exclusion domain (INV-P46-01/02).
//!
//! Scope and honesty rules:
//! - The lock is advisory. It coordinates cooperating same-UID processes that
//!   use the shared lock object; it is not hostile-process isolation
//!   (CMV-054) and never unlinks or rewrites the lock object.
//! - When the lock object does not exist, no cooperative writer can be active:
//!   every commit/genesis/maintenance entry creates or opens `writer.lock`
//!   before its first mutation. Cleanup records an explicit
//!   [`CleanupLockObservation::AbsentNoCooperativeWriter`] observation and
//!   creates nothing, preserving the exact on-disk layout of legacy V0 and
//!   marker-only sandboxes.
//! - A contended lock is a deferral ([`CMV-017`]), never a blocking wait and
//!   never a reason to mutate anyway; the held descriptor is revalidated
//!   against the path inode exactly like the P35 kernel writer guard.

use crate::cmv::CleanupMutationViolation as CMV;
use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::crash::writer::WRITER_LOCK_NAME;
use crate::kernel_writer::VerifiedLocalLockIdentity;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

/// What cleanup established about the shared writer exclusion domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupLockObservation {
    /// An exclusive non-blocking `flock` was acquired on the existing
    /// `writer.lock` object; no cooperating committer, genesis initializer or
    /// maintenance pass holds the domain.
    Held {
        /// `(device, inode)` identity of the held lock object.
        device: u64,
        /// `(device, inode)` identity of the held lock object.
        inode: u64,
    },
    /// The lock object is absent. By the cooperative protocol every writer
    /// creates it before mutating, so no active writer domain exists; cleanup
    /// creates no file and records this observation.
    AbsentNoCooperativeWriter,
}

impl CleanupLockObservation {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Held { .. } => "CLEANUP_EXCLUSION_HELD",
            Self::AbsentNoCooperativeWriter => "CLEANUP_LOCK_ABSENT_NO_COOPERATIVE_WRITER",
        }
    }

    /// The held lock inode, when one exists.
    #[must_use]
    pub const fn lock_inode(self) -> Option<u64> {
        match self {
            Self::Held { inode, .. } => Some(inode),
            Self::AbsentNoCooperativeWriter => None,
        }
    }
}

/// The cleanup-side hold over the shared exclusion domain. Dropping the guard
/// releases the advisory lock but never unlinks, truncates or rewrites the
/// lock object, matching the genesis and kernel writer guard conventions.
#[derive(Debug)]
pub struct CleanupExclusionGuard {
    file: Option<File>,
    lock_path: PathBuf,
    observation: CleanupLockObservation,
    released: bool,
}

impl CleanupExclusionGuard {
    /// Enters the shared writer exclusion domain for a cleanup pass over an
    /// already canonicalized, admitted store root.
    ///
    /// # Errors
    /// [`DLV::CleanupMutationEntry`] carrying [`CMV-017`] when the domain is
    /// held by another open file description, [`CMV-021`] when the held
    /// descriptor and path object disagree on inode, and containment/open
    /// failures through the existing DLV vocabulary.
    pub fn try_acquire(canonical_root: &Path) -> Result<Self, DLV> {
        let lock_path = canonical_root.join(WRITER_LOCK_NAME);
        if !lock_path.starts_with(canonical_root) {
            return Err(DLV::PathEscapesSandbox);
        }

        // Absent lock object: no cooperative writer domain exists. Nothing is
        // created so legacy/marker-only sandbox layouts stay byte-identical.
        let Some(metadata) = std::fs::symlink_metadata(&lock_path).ok() else {
            return Ok(Self {
                file: None,
                lock_path,
                observation: CleanupLockObservation::AbsentNoCooperativeWriter,
                released: false,
            });
        };
        if metadata.file_type().is_symlink() {
            // A symlinked lock object can never be the verified stable domain.
            return Err(DLV::SandboxSymlinkEscape);
        }

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(false)
            .truncate(false)
            .open(&lock_path)
            .map_err(|_| DLV::SandboxRootNotApproved)?;

        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(DLV::CleanupMutationEntry(
                    CMV::CleanupContendedWithActiveWriter,
                ));
            }
            Err(std::fs::TryLockError::Error(_)) => {
                return Err(DLV::SandboxRootNotApproved);
            }
        }

        // Held-descriptor identity must equal the path object identity; a
        // replaced lock file fails closed before any directory is read.
        let fd_metadata = file.metadata().map_err(|_| DLV::SandboxRootNotApproved)?;
        let held = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
        let path_metadata =
            std::fs::metadata(&lock_path).map_err(|_| DLV::SandboxRootNotApproved)?;
        let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
        if held.device() != path_identity.device() || held.inode() != path_identity.inode() {
            let _ = file.unlock();
            return Err(DLV::CleanupMutationEntry(
                CMV::CleanupCommitLockIdentityMismatch,
            ));
        }

        Ok(Self {
            file: Some(file),
            lock_path,
            observation: CleanupLockObservation::Held {
                device: held.device(),
                inode: held.inode(),
            },
            released: false,
        })
    }

    /// What this guard established about the exclusion domain.
    #[must_use]
    pub const fn observation(&self) -> CleanupLockObservation {
        self.observation
    }

    /// Canonical path of the shared lock object.
    #[must_use]
    pub fn lock_path(&self) -> &Path {
        &self.lock_path
    }

    /// Whether an exclusive advisory lock is actually held by this guard.
    #[must_use]
    pub const fn is_held(&self) -> bool {
        self.file.is_some() && !self.released
    }

    /// Revalidates the held descriptor against the current path object. An
    /// absent-lock observation always revalidates (there is no held object to
    /// drift), while a replaced inode fails closed with [`CMV-026`].
    ///
    /// # Errors
    /// [`CMV-026`] when the lock object changed after acquisition.
    pub fn revalidate_identity(&self) -> Result<(), DLV> {
        let Some(file) = self.file.as_ref() else {
            return Ok(());
        };
        let fd_metadata = file
            .metadata()
            .map_err(|_| DLV::CleanupMutationEntry(CMV::PlanExecuteLockIdentityDrift))?;
        let current = VerifiedLocalLockIdentity::from_metadata(&fd_metadata);
        let path_metadata = std::fs::metadata(&self.lock_path)
            .map_err(|_| DLV::CleanupMutationEntry(CMV::PlanExecuteLockIdentityDrift))?;
        let path_identity = VerifiedLocalLockIdentity::from_metadata(&path_metadata);
        if current.device() != path_identity.device() || current.inode() != path_identity.inode() {
            return Err(DLV::CleanupMutationEntry(CMV::PlanExecuteLockIdentityDrift));
        }
        Ok(())
    }

    fn release_internal(&mut self) {
        if self.released {
            return;
        }
        if let Some(file) = self.file.take() {
            // Unlock only; the stable lock object is deliberately retained.
            let _ = file.unlock();
        }
        self.released = true;
    }
}

impl Drop for CleanupExclusionGuard {
    fn drop(&mut self) {
        self.release_internal();
    }
}

/// Distinct cleanup verdicts (AF-PHASE-P46 §9.1). Fail-closed rejections stay
/// in the outer `Result::Err`; this enum only describes the two success
/// shapes, which must never be folded together or read as a store-health /
/// recovery certification (INV-P46-06, CMV-033/034/035).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupOutcomeKind {
    /// No removable candidate existed. Nothing was mutated and no provenance
    /// certification was issued; the call is an idempotent observation.
    NoCandidates,
    /// At least one authorized candidate was removed under the exclusion
    /// domain and the P45 provenance/identity contract.
    CleanupCompleted,
}

impl CleanupOutcomeKind {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoCandidates => "NO_CANDIDATES",
            Self::CleanupCompleted => "CLEANUP_COMPLETED",
        }
    }
}

/// The detailed result of a linearized cleanup pass. It deliberately carries
/// no `store_healthy`, `recovery_complete` or `history_verified` field: a
/// cleanup entry cannot mint those conclusions (NV-11/NV-12, CMV-033/034).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupLinearizationOutcome {
    kind: CleanupOutcomeKind,
    lock_observation: CleanupLockObservation,
    candidate_count: usize,
    removed: Vec<String>,
    provenance_classification: Option<String>,
}

impl CleanupLinearizationOutcome {
    pub(crate) fn no_candidates(
        lock_observation: CleanupLockObservation,
        candidate_count: usize,
    ) -> Self {
        Self {
            kind: CleanupOutcomeKind::NoCandidates,
            lock_observation,
            candidate_count,
            removed: Vec::new(),
            provenance_classification: None,
        }
    }

    pub(crate) fn completed(
        lock_observation: CleanupLockObservation,
        candidate_count: usize,
        removed: Vec<String>,
        provenance_classification: String,
    ) -> Self {
        Self {
            kind: CleanupOutcomeKind::CleanupCompleted,
            lock_observation,
            candidate_count,
            removed,
            provenance_classification: Some(provenance_classification),
        }
    }

    /// The success verdict: `NO_CANDIDATES` or `CLEANUP_COMPLETED`.
    #[must_use]
    pub const fn kind(&self) -> CleanupOutcomeKind {
        self.kind
    }

    /// What was established about the shared exclusion domain.
    #[must_use]
    pub const fn lock_observation(&self) -> CleanupLockObservation {
        self.lock_observation
    }

    /// Number of directory entries enumerated before authorization.
    #[must_use]
    pub const fn candidate_count(&self) -> usize {
        self.candidate_count
    }

    /// Relative paths actually unlinked during this pass.
    #[must_use]
    pub fn removed(&self) -> &[String] {
        &self.removed
    }

    /// The affirmative provenance class when material was present; a
    /// no-op leaves this `None` because no classification was certified.
    #[must_use]
    pub fn provenance_classification(&self) -> Option<&str> {
        self.provenance_classification.as_deref()
    }

    /// Whether any filesystem mutation (an unlink) occurred.
    #[must_use]
    pub fn mutation_performed(&self) -> bool {
        !self.removed.is_empty()
    }
}
