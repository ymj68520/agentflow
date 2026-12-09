//! P34 cooperative local single-writer guard with epoch fencing (spec §7).
//!
//! The guard combines three std-only primitives rather than relying on a bare
//! lock file:
//!
//! 1. atomic acquisition via `open(..., O_CREAT|O_EXCL)` (`create_new`), which
//!    the kernel resolves so that exactly one creator wins;
//! 2. a validated ownership record inside the lock (run, supervisor, start
//!    token, pid, writer epoch);
//! 3. a monotonic writer epoch cross-checked against the snapshot owner fence
//!    and pointer revision on every commit.
//!
//! This is explicitly cooperative: a same-UID process with arbitrary code
//! execution can unlink the lock or write the sandbox directly, and no claim
//! of hostile-process prevention or production authority is made
//! (LCR-046). After `SIGKILL` the lock remains because no `Drop` runs; only a
//! supervisor-confirmed takeover may remove it, never a timeout or a PID guess.

use crate::lcr::LocalCrashRecoveryViolation as LCR;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Lock file name inside the sandbox root.
pub const WRITER_LOCK_NAME: &str = "writer.lock";

/// A monotonic writer epoch; each acquisition or supervised takeover bumps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalWriterEpoch(u64);

impl LocalWriterEpoch {
    /// The first epoch for a fresh sandbox.
    #[must_use]
    pub const fn initial() -> Self {
        Self(1)
    }

    /// Constructs an epoch from persisted data.
    #[must_use]
    pub const fn from_u64(value: u64) -> Self {
        Self(value)
    }

    /// Raw epoch value.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Returns the next epoch, failing closed on overflow.
    ///
    /// # Errors
    /// LCR-021 on epoch overflow.
    pub fn next(self) -> Result<Self, LCR> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(LCR::PointerRevisionRegression)
    }
}

/// The acquisition outcomes (spec §7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalWriterAcquisitionVerdict {
    /// The guard was acquired.
    Acquired,
    /// A live writer holds the guard.
    HeldByLiveWriter,
    /// A stale lock remains after an abnormal writer exit.
    StaleLock,
    /// A foreign store identity requested the guard.
    ForeignStore,
    /// A stale writer epoch attempted a commit.
    StaleEpoch,
    /// The expected pointer revision did not match.
    RevisionMismatch,
    /// Lock and pointer state contradict each other.
    LockPointerContradiction,
    /// A takeover lacked supervisor-confirmed exit evidence.
    TakeoverUnauthorized,
}

impl LocalWriterAcquisitionVerdict {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Acquired => "WRITER_ACQUIRED",
            Self::HeldByLiveWriter => "WRITER_HELD",
            Self::StaleLock => "WRITER_STALE_LOCK",
            Self::ForeignStore => "FOREIGN_WRITER_REJECTED",
            Self::StaleEpoch => "STALE_WRITER_EPOCH_REJECTED",
            Self::RevisionMismatch => "WRITER_REVISION_MISMATCH",
            Self::LockPointerContradiction => "LOCK_POINTER_CONTRADICTION",
            Self::TakeoverUnauthorized => "WRITER_TAKEOVER_UNAUTHORIZED",
        }
    }
}

/// The validated ownership record persisted inside the lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriterLockRecord {
    test_run_id: String,
    supervisor_identity: String,
    store_identity: String,
    owner_identity: String,
    start_token: String,
    writer_epoch: u64,
    pid: u32,
    child_role: String,
}

impl WriterLockRecord {
    /// Creates a record from validated identity strings.
    ///
    /// # Errors
    /// LCR-007 on an invalid identifier.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        test_run_id: &str,
        supervisor_identity: &str,
        store_identity: &str,
        owner_identity: &str,
        start_token: &str,
        writer_epoch: LocalWriterEpoch,
        pid: u32,
        child_role: &str,
    ) -> Result<Self, LCR> {
        for value in [
            test_run_id,
            supervisor_identity,
            store_identity,
            owner_identity,
            start_token,
            child_role,
        ] {
            if value.is_empty()
                || value
                    .chars()
                    .any(|ch| matches!(ch, '\0' | '\n' | '\r' | '/'))
            {
                return Err(LCR::ChildIdentityNotVerified);
            }
        }
        Ok(Self {
            test_run_id: test_run_id.to_string(),
            supervisor_identity: supervisor_identity.to_string(),
            store_identity: store_identity.to_string(),
            owner_identity: owner_identity.to_string(),
            start_token: start_token.to_string(),
            writer_epoch: writer_epoch.as_u64(),
            pid,
            child_role: child_role.to_string(),
        })
    }

    /// Deterministic line-oriented encoding (sorted keys, no wall clock).
    #[must_use]
    pub fn encode(&self) -> String {
        let mut pairs: BTreeMap<&str, String> = BTreeMap::new();
        pairs.insert("child_role", self.child_role.clone());
        pairs.insert("owner_identity", self.owner_identity.clone());
        pairs.insert("pid", self.pid.to_string());
        pairs.insert("start_token", self.start_token.clone());
        pairs.insert("store_identity", self.store_identity.clone());
        pairs.insert("supervisor_identity", self.supervisor_identity.clone());
        pairs.insert("test_run_id", self.test_run_id.clone());
        pairs.insert("writer_epoch", self.writer_epoch.to_string());
        pairs
            .into_iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    }

    /// Parses and fully validates a lock record; unknown keys fail closed.
    ///
    /// # Errors
    /// LCR-012 for malformed content, LCR-007 for invalid fields.
    pub fn decode(text: &str) -> Result<Self, LCR> {
        let mut map: BTreeMap<&str, &str> = BTreeMap::new();
        for line in text.lines() {
            if line.is_empty() {
                continue;
            }
            let (key, value) = line.split_once('=').ok_or(LCR::ChildProtocolMalformed)?;
            if map.insert(key, value).is_some() {
                return Err(LCR::ChildProtocolMalformed);
            }
        }
        let required = [
            "child_role",
            "owner_identity",
            "pid",
            "start_token",
            "store_identity",
            "supervisor_identity",
            "test_run_id",
            "writer_epoch",
        ];
        if map.len() != required.len() || required.iter().any(|key| !map.contains_key(key)) {
            return Err(LCR::ChildProtocolMalformed);
        }
        let pid = map["pid"]
            .parse()
            .map_err(|_| LCR::ChildProtocolMalformed)?;
        let writer_epoch = map["writer_epoch"]
            .parse()
            .map_err(|_| LCR::ChildProtocolMalformed)?;
        Self::new(
            map["test_run_id"],
            map["supervisor_identity"],
            map["store_identity"],
            map["owner_identity"],
            map["start_token"],
            LocalWriterEpoch::from_u64(writer_epoch),
            pid,
            map["child_role"],
        )
    }

    #[must_use]
    pub fn test_run_id(&self) -> &str {
        &self.test_run_id
    }
    #[must_use]
    pub fn supervisor_identity(&self) -> &str {
        &self.supervisor_identity
    }
    #[must_use]
    pub fn store_identity(&self) -> &str {
        &self.store_identity
    }
    #[must_use]
    pub fn owner_identity(&self) -> &str {
        &self.owner_identity
    }
    #[must_use]
    pub fn start_token(&self) -> &str {
        &self.start_token
    }
    #[must_use]
    pub const fn writer_epoch(&self) -> LocalWriterEpoch {
        LocalWriterEpoch::from_u64(self.writer_epoch)
    }
    #[must_use]
    pub const fn pid(&self) -> u32 {
        self.pid
    }
}

/// Supervisor evidence proving the previous writer exited and was reaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisorExitEvidence {
    test_run_id: String,
    start_token: String,
    supervisor_identity: String,
    confirmed_exit: bool,
    observed_signal: i32,
}

impl SupervisorExitEvidence {
    /// Constructs exit evidence; only a confirmed supervisor exit is usable.
    ///
    /// # Errors
    /// LCR-037 when the exit was not confirmed.
    pub fn new(
        test_run_id: &str,
        start_token: &str,
        supervisor_identity: &str,
        confirmed_exit: bool,
        observed_signal: i32,
    ) -> Result<Self, LCR> {
        if !confirmed_exit {
            return Err(LCR::WriterTakeoverUnauthorized);
        }
        Ok(Self {
            test_run_id: test_run_id.to_string(),
            start_token: start_token.to_string(),
            supervisor_identity: supervisor_identity.to_string(),
            confirmed_exit,
            observed_signal,
        })
    }

    #[must_use]
    pub const fn observed_signal(&self) -> i32 {
        self.observed_signal
    }
}

/// An acquired single-writer guard. Dropping it releases only its own lock.
#[derive(Debug)]
pub struct LocalSingleWriterGuard {
    lock_path: PathBuf,
    record: WriterLockRecord,
    released: bool,
}

fn lock_path(root: &Path) -> PathBuf {
    root.join(WRITER_LOCK_NAME)
}

/// Linux liveness check through `/proc` only: the existence of `/proc/<pid>`
/// is a cooperative hint, never an authorization to signal a process.
fn pid_appears_live(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

fn persist_lock(path: &Path, record: &WriterLockRecord) -> Result<(), LCR> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| LCR::WriterLockHeld)?;
    file.write_all(record.encode().as_bytes())
        .map_err(|_| LCR::CrashAdmissionBlocked)?;
    file.sync_all().map_err(|_| LCR::CrashAdmissionBlocked)?;
    drop(file);
    Ok(())
}

impl LocalSingleWriterGuard {
    /// Atomically acquires the writer guard for `record`.
    ///
    /// # Errors
    /// LCR-031 when a live writer holds it, LCR-032 for a stale lock,
    /// LCR-034 on a foreign store identity.
    pub fn acquire(root: &Path, record: WriterLockRecord) -> Result<Self, LCR> {
        let root = fs::canonicalize(root).map_err(|_| LCR::CrashSandboxRootNotApproved)?;
        let path = lock_path(&root);
        match persist_lock(&path, &record) {
            Ok(()) => Ok(Self {
                lock_path: path,
                record,
                released: false,
            }),
            Err(LCR::WriterLockHeld) => {
                // Classify the existing holder; never overwrite it.
                let existing = fs::read_to_string(&path).map_err(|_| LCR::WriterLockStale)?;
                let existing = WriterLockRecord::decode(&existing)?;
                if existing.store_identity != record.store_identity {
                    return Err(LCR::ForeignWriterRejected);
                }
                if pid_appears_live(existing.pid()) {
                    Err(LCR::WriterLockHeld)
                } else {
                    Err(LCR::WriterLockStale)
                }
            }
            Err(other) => Err(other),
        }
    }

    /// Takes over a stale lock only after supervisor-confirmed exit. The new
    /// epoch is strictly greater than the old one.
    ///
    /// # Errors
    /// LCR-037 when evidence does not match the existing lock or the exit was
    /// not confirmed.
    pub fn supervised_takeover(
        root: &Path,
        evidence: &SupervisorExitEvidence,
        mut new_record: WriterLockRecord,
    ) -> Result<Self, LCR> {
        let root = fs::canonicalize(root).map_err(|_| LCR::CrashSandboxRootNotApproved)?;
        let path = lock_path(&root);
        let existing = fs::read_to_string(&path).map_err(|_| LCR::WriterTakeoverUnauthorized)?;
        let existing = WriterLockRecord::decode(&existing)?;
        if existing.test_run_id != evidence.test_run_id
            || existing.start_token != evidence.start_token
            || existing.supervisor_identity != evidence.supervisor_identity
        {
            return Err(LCR::WriterTakeoverUnauthorized);
        }
        if existing.store_identity != new_record.store_identity {
            return Err(LCR::ForeignWriterRejected);
        }
        // Remove the stale lock only after every identity check passes.
        fs::remove_file(&path).map_err(|_| LCR::WriterTakeoverUnauthorized)?;
        let bumped = existing.writer_epoch().next()?;
        new_record = WriterLockRecord::new(
            new_record.test_run_id(),
            new_record.supervisor_identity(),
            new_record.store_identity(),
            &new_record.owner_identity,
            &new_record.start_token,
            bumped,
            new_record.pid,
            &new_record.child_role,
        )?;
        persist_lock(&path, &new_record)?;
        Ok(Self {
            lock_path: path,
            record: new_record,
            released: false,
        })
    }

    /// The epoch held by this guard.
    #[must_use]
    pub const fn epoch(&self) -> LocalWriterEpoch {
        self.record.writer_epoch()
    }

    /// The validated lock record.
    #[must_use]
    pub fn record(&self) -> &WriterLockRecord {
        &self.record
    }

    /// Validates a commit against the current fence and pointer revision.
    ///
    /// # Errors
    /// LCR-033 stale epoch, LCR-034 foreign store, LCR-035 revision mismatch.
    pub fn validate_commit(
        &self,
        store_identity: &str,
        persisted_fence: u64,
        expected_revision: Option<u64>,
        current_revision: Option<u64>,
    ) -> Result<(), LCR> {
        if store_identity != self.record.store_identity {
            return Err(LCR::ForeignWriterRejected);
        }
        if self.record.writer_epoch < persisted_fence {
            return Err(LCR::StaleWriterEpochRejected);
        }
        if let (Some(expected), Some(current)) = (expected_revision, current_revision)
            && expected != current
        {
            return Err(LCR::WriterRevisionMismatch);
        }
        Ok(())
    }

    /// Releases the guard explicitly; `Drop` provides the safety net.
    pub fn release(mut self) -> Result<(), LCR> {
        self.remove_owned_lock()
    }

    fn remove_owned_lock(&mut self) -> Result<(), LCR> {
        if self.released {
            return Ok(());
        }
        // Re-read before unlinking: never remove a lock another writer owns.
        if let Ok(text) = fs::read_to_string(&self.lock_path)
            && let Ok(current) = WriterLockRecord::decode(&text)
            && current == self.record
        {
            fs::remove_file(&self.lock_path).map_err(|_| LCR::CleanupPathEscapesSandbox)?;
        }
        self.released = true;
        Ok(())
    }
}

impl Drop for LocalSingleWriterGuard {
    fn drop(&mut self) {
        let _ = self.remove_owned_lock();
    }
}

/// Cross-checks the persisted lock against the current pointer state.
///
/// # Errors
/// LCR-036 when the pointer revision is ahead of the lock epoch while the
/// guard belongs to a different run (an impossible single-writer history).
pub fn check_lock_pointer_consistency(
    lock: &WriterLockRecord,
    pointer_run_id: Option<&str>,
    pointer_revision: Option<u64>,
) -> Result<(), LCR> {
    if let (Some(run), Some(revision)) = (pointer_run_id, pointer_revision)
        && run != lock.test_run_id
        && revision > lock.writer_epoch
    {
        return Err(LCR::LockPointerStateContradiction);
    }
    Ok(())
}
