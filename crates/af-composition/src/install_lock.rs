//! Round39 final-fix: stable kernel-backed authority for the installed launcher.
//!
//! The previous `O_CREAT|O_EXCL` implementation recovered a stale record with
//! an unprotected remove-plus-recreate. Two contenders could both observe the
//! old record and the slower one could remove the winner's new lock. This
//! module instead reuses the admitted P35/P41 kernel-lock pattern:
//!
//! * `host.lock` is a stable object, exclusively held with `File::try_lock`;
//! * the held descriptor and path must have the same `(device, inode)`;
//! * records are read and replaced only while that descriptor holds the lock;
//! * normal release unlocks in place and never unlinks or recreates the object;
//! * missing fields, unknown process identity and unproven bridge exit refuse.
//!
//! The lock is advisory and coordinates cooperating same-UID launchers only.
//! It grants no execution, network, shell or automatic-takeover capability.

use std::fs::{File, Metadata, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use af_audit_runtime::platform::MetadataExt;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Current lock schema. Version 1 records are accepted only when their exact
/// bridge identity proves that no supervised resource can still be running.
pub const HOST_LOCK_SCHEMA: &str = "agentflow.host-launch-lock.v2";
const LEGACY_HOST_LOCK_SCHEMA: &str = "agentflow.host-launch-lock.v1";
const MAX_LOCK_BYTES: u64 = 64 * 1024;

/// Why a launcher did not obtain or use the single host authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchLockRefusal {
    ActiveHolder {
        pid: u32,
        starttime: u64,
        generation: u64,
    },
    SurvivingBridge {
        pid: u32,
    },
    LockUnreadable(String),
    Contended,
    LockDirUnavailable(String),
    /// The old launcher is gone but a bridge may have been spawned without a
    /// recoverable identity. No new host may infer that this bridge exited.
    UnprovenExit(String),
    /// A stale guard or replaced lock object cannot mutate the current owner.
    NotOwner(String),
    InvalidState(String),
    GenerationConflict {
        previous: u64,
        requested: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LockIdentity {
    device: u64,
    inode: u64,
}

impl LockIdentity {
    fn from_metadata(metadata: &Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostPhase {
    /// Authority and generation exist, but bridge start has not been announced.
    Initializing,
    /// Bridge spawn may be in progress; a missing bridge identity is not proof
    /// that no child exists.
    Starting,
    Supervising,
    ExitReceiptIssued,
    Released,
    /// Version 1 had no phase. Only a bound, provably exited bridge is safe.
    Legacy,
}

impl HostPhase {
    fn parse(value: &Value, schema: &str) -> Result<Self, LaunchLockRefusal> {
        if schema == LEGACY_HOST_LOCK_SCHEMA {
            return Ok(Self::Legacy);
        }
        match value["phase"].as_str() {
            Some("initializing") => Ok(Self::Initializing),
            Some("starting") => Ok(Self::Starting),
            Some("supervising") => Ok(Self::Supervising),
            Some("exit_receipt_issued") => Ok(Self::ExitReceiptIssued),
            Some("released") => Ok(Self::Released),
            _ => Err(unreadable("missing or unknown host lock phase")),
        }
    }

    const fn as_str(self) -> Option<&'static str> {
        match self {
            Self::Initializing => Some("initializing"),
            Self::Starting => Some("starting"),
            Self::Supervising => Some("supervising"),
            Self::ExitReceiptIssued => Some("exit_receipt_issued"),
            Self::Released => Some("released"),
            Self::Legacy => None,
        }
    }
}

/// A held single-host authority. It is deliberately not `Clone`: a second
/// value must never be able to release or rewrite the owner's record.
#[derive(Debug)]
pub struct HostLaunchLock {
    path: PathBuf,
    file: Option<File>,
    identity: LockIdentity,
    previous: Option<Value>,
    record: Option<Value>,
    owner_id: String,
    held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProcessObservation {
    Alive,
    Exited,
    /// Windows only: no `/proc` and no safe-std process start time, so the
    /// recorded identity can be neither confirmed nor refuted. Callers decide
    /// per site; nothing treats this as "exited".
    #[cfg(windows)]
    Unverifiable,
}

fn unreadable(detail: impl Into<String>) -> LaunchLockRefusal {
    LaunchLockRefusal::LockUnreadable(detail.into())
}

fn lock_path(host_dir: &Path) -> PathBuf {
    host_dir.join("host.lock")
}

/// `/proc/<pid>/stat` field 22, or `None` for an absent/unreadable record.
/// Internal authority decisions use [`observe_process`] so absence and an
/// unparseable process identity are not folded into the same result.
///
/// Windows has no `/proc`, so this always reports `None` there; use
/// [`spawn_marker`] for the value the lock record stores.
#[must_use]
pub fn pid_starttime(pid: u32) -> Option<u64> {
    process_starttime(pid).ok().flatten()
}

/// Start marker the lock record stores for `pid`.
///
/// Linux: the real `/proc` start time, or `0` when the process is gone.
/// Windows: no independent start time exists in safe std, so the pid itself is
/// recorded. It is a record-shape marker only — Windows decisions never treat
/// it as proof of a live or dead process (see [`ProcessObservation`]).
#[must_use]
pub fn spawn_marker(pid: u32) -> u64 {
    #[cfg(unix)]
    {
        process_starttime(pid).ok().flatten().unwrap_or(0)
    }
    #[cfg(windows)]
    {
        u64::from(pid)
    }
}

#[cfg(unix)]
fn process_starttime(pid: u32) -> Result<Option<u64>, LaunchLockRefusal> {
    let path = Path::new("/proc").join(pid.to_string()).join("stat");
    let stat = match std::fs::read_to_string(path) {
        Ok(stat) => stat,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(unreadable(format!(
                "process {pid} identity is unavailable: {error}"
            )));
        }
    };
    let after_comm = stat
        .rsplit_once(')')
        .map(|(_, tail)| tail.as_bytes())
        .ok_or_else(|| unreadable(format!("process {pid} stat has no comm terminator")))?;
    let mut fields = after_comm
        .split(|byte| *byte == b' ')
        .filter(|field| !field.is_empty());
    let starttime = fields
        .nth(19)
        .ok_or_else(|| unreadable(format!("process {pid} stat has no starttime")))?;
    let starttime = std::str::from_utf8(starttime)
        .ok()
        .and_then(|field| field.parse::<u64>().ok())
        .filter(|starttime| *starttime > 0)
        .ok_or_else(|| unreadable(format!("process {pid} starttime is invalid")))?;
    Ok(Some(starttime))
}

/// Windows exposes no process start time through stable, safe std (the
/// `windows_by_handle` file-identity API is still unstable and FFI is not
/// authorized), so no independently verifiable process identity exists.
#[cfg(windows)]
fn process_starttime(pid: u32) -> Result<Option<u64>, LaunchLockRefusal> {
    let _ = pid;
    Ok(None)
}

fn observe_process(pid: u32, starttime: u64) -> Result<ProcessObservation, LaunchLockRefusal> {
    if starttime == 0 {
        return Err(unreadable(format!("process {pid} has zero starttime")));
    }
    match process_starttime(pid)? {
        Some(actual) if actual == starttime => Ok(ProcessObservation::Alive),
        Some(_) => Ok(ProcessObservation::Exited),
        #[cfg(unix)]
        None => Ok(ProcessObservation::Exited),
        #[cfg(windows)]
        None => Ok(ProcessObservation::Unverifiable),
    }
}

/// True only when the exact PID/starttime identity is currently alive.
#[must_use]
pub fn pid_is(pid: u32, starttime: u64) -> bool {
    matches!(
        observe_process(pid, starttime),
        Ok(ProcessObservation::Alive)
    )
}

/// Requires the exact recorded bridge process to be absent or recycled.
/// Unlike a boolean PID probe, an unavailable `/proc` identity is an error.
///
/// # Errors
/// [`LaunchLockRefusal::SurvivingBridge`] when alive, or a fail-closed
/// unreadable-identity error when exit cannot be established.
pub fn require_bridge_exited(pid: u32, starttime: u64) -> Result<(), LaunchLockRefusal> {
    match observe_process(pid, starttime)? {
        ProcessObservation::Exited => Ok(()),
        ProcessObservation::Alive => Err(LaunchLockRefusal::SurvivingBridge { pid }),
        // Windows cannot re-prove a foreign process identity. Refusing here is
        // the honest outcome: the caller must present independent exit
        // evidence (the signed launcher receipt) instead of assuming absence.
        #[cfg(windows)]
        ProcessObservation::Unverifiable => Err(LaunchLockRefusal::UnprovenExit(format!(
            "process {pid} identity cannot be verified on this platform: Windows exposes no /proc start time and FFI is not authorized, so exit is unproven"
        ))),
    }
}

fn self_identity() -> Result<(u32, u64), LaunchLockRefusal> {
    let pid = std::process::id();
    let marker = spawn_marker(pid);
    if marker == 0 {
        return Err(unreadable(
            "the current launcher has no verifiable process identity",
        ));
    }
    Ok((pid, marker))
}

fn required_u64(record: &Value, field: &str) -> Result<u64, LaunchLockRefusal> {
    record[field]
        .as_u64()
        .filter(|value| *value > 0)
        .ok_or_else(|| unreadable(format!("lock field {field} is missing or invalid")))
}

fn required_pid(record: &Value, field: &str) -> Result<u32, LaunchLockRefusal> {
    let pid = required_u64(record, field)?;
    u32::try_from(pid)
        .ok()
        .filter(|pid| *pid > 0)
        .ok_or_else(|| unreadable(format!("lock field {field} is not a valid pid")))
}

fn bridge_identity(record: &Value) -> Result<Option<(u32, u64)>, LaunchLockRefusal> {
    match (
        record["bridge_pid"].is_null(),
        record["bridge_starttime"].is_null(),
    ) {
        (true, true) => Ok(None),
        (false, false) => Ok(Some((
            required_pid(record, "bridge_pid")?,
            required_u64(record, "bridge_starttime")?,
        ))),
        _ => Err(unreadable(
            "bridge pid/starttime must both be present or null",
        )),
    }
}

fn read_record(file: &File) -> Result<String, LaunchLockRefusal> {
    let metadata = file
        .metadata()
        .map_err(|error| unreadable(format!("lock metadata unavailable: {error}")))?;
    if metadata.len() > MAX_LOCK_BYTES {
        return Err(unreadable("lock record exceeds 64 KiB"));
    }
    let mut handle = file;
    handle
        .seek(SeekFrom::Start(0))
        .and_then(|_| {
            let mut text = String::new();
            handle.read_to_string(&mut text).map(|_| text)
        })
        .map_err(|error| unreadable(format!("lock record is unreadable: {error}")))
}

fn decode_record(text: &str) -> Result<(Value, String, HostPhase), LaunchLockRefusal> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| unreadable(format!("lock record is not valid JSON: {error}")))?;
    let schema = value["schema"]
        .as_str()
        .filter(|schema| *schema == HOST_LOCK_SCHEMA || *schema == LEGACY_HOST_LOCK_SCHEMA)
        .ok_or_else(|| unreadable("lock schema is missing or unsupported"))?
        .to_owned();
    if value["label"].as_str().is_none_or(str::is_empty)
        || value["data_root"].as_str().is_none_or(str::is_empty)
        || value["started_at_ms"].as_u64().is_none()
    {
        return Err(unreadable("lock label/data_root/started_at_ms is missing"));
    }
    required_pid(&value, "launcher_pid")?;
    required_u64(&value, "launcher_starttime")?;
    required_u64(&value, "generation")?;
    bridge_identity(&value)?;
    let phase = HostPhase::parse(&value, &schema)?;
    if phase != HostPhase::Legacy
        && value["owner_id"]
            .as_str()
            .is_none_or(|owner| owner.len() != 32 || !owner.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(unreadable("current lock owner_id is missing or invalid"));
    }
    if matches!(phase, HostPhase::Initializing | HostPhase::Starting)
        && bridge_identity(&value)?.is_some()
        && phase == HostPhase::Initializing
    {
        return Err(unreadable("initializing lock cannot contain a bridge"));
    }
    Ok((value, schema, phase))
}

fn evaluate_existing(record: &Value, phase: HostPhase) -> Result<(), LaunchLockRefusal> {
    let launcher_pid = required_pid(record, "launcher_pid")?;
    let launcher_start = required_u64(record, "launcher_starttime")?;
    let generation = required_u64(record, "generation")?;
    let launcher = observe_process(launcher_pid, launcher_start)?;
    #[cfg(windows)]
    let launcher = match launcher {
        // Windows cannot prove a foreign process alive or dead. Holding this
        // exclusive lock already proves no other launcher currently owns the
        // authority, so an unverifiable launcher identity is not a refusal.
        ProcessObservation::Unverifiable => ProcessObservation::Exited,
        other => other,
    };
    if phase != HostPhase::Released && launcher == ProcessObservation::Alive {
        return Err(LaunchLockRefusal::ActiveHolder {
            pid: launcher_pid,
            starttime: launcher_start,
            generation,
        });
    }

    let bridge = bridge_identity(record)?;
    if phase == HostPhase::Starting {
        return Err(LaunchLockRefusal::UnprovenExit(
            "the previous launcher disappeared during bridge spawn/binding".to_owned(),
        ));
    }
    if phase == HostPhase::Initializing {
        return if bridge.is_none() {
            Ok(())
        } else {
            Err(unreadable("initializing lock unexpectedly has a bridge"))
        };
    }

    let Some((bridge_pid, bridge_start)) = bridge else {
        // A released `initializing` record proves that bridge start was never
        // announced. Every other phase requires an exact bridge identity.
        return if phase == HostPhase::Released {
            Ok(())
        } else {
            Err(LaunchLockRefusal::UnprovenExit(
                "the old record has no bridge identity; exit cannot be proven".to_owned(),
            ))
        };
    };
    match observe_process(bridge_pid, bridge_start)? {
        ProcessObservation::Alive => Err(LaunchLockRefusal::SurvivingBridge { pid: bridge_pid }),
        ProcessObservation::Exited => Ok(()),
        // Windows: the phase is the only exit evidence. `exit_receipt_issued`
        // and `released` are reachable solely through the owning supervisor's
        // own `Child::wait` under this held exclusive lock, so those two phases
        // are accepted; every other phase stays unproven and refused.
        #[cfg(windows)]
        ProcessObservation::Unverifiable => {
            if matches!(phase, HostPhase::ExitReceiptIssued | HostPhase::Released) {
                Ok(())
            } else {
                Err(LaunchLockRefusal::UnprovenExit(format!(
                    "previous bridge {bridge_pid} exit is unproven on this platform (phase {})",
                    phase.as_str().unwrap_or("legacy")
                )))
            }
        }
    }
}

fn open_lock(path: &Path) -> Result<(File, bool), LaunchLockRefusal> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    match options.open(path) {
        Ok(file) => Ok((file, true)),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            if std::fs::symlink_metadata(path)
                .map_err(|error| unreadable(format!("lock path metadata failed: {error}")))?
                .file_type()
                .is_symlink()
            {
                return Err(unreadable("host.lock must not be a symlink"));
            }
            let mut options = OpenOptions::new();
            options.read(true).write(true).create(false).truncate(false);
            options
                .open(path)
                .map(|file| (file, false))
                .map_err(|error| unreadable(format!("existing lock cannot be opened: {error}")))
        }
        Err(error) => Err(LaunchLockRefusal::LockDirUnavailable(error.to_string())),
    }
}

fn identity_of(file: &File, path: &Path) -> Result<LockIdentity, LaunchLockRefusal> {
    let identity = LockIdentity::from_metadata(
        &file
            .metadata()
            .map_err(|error| unreadable(format!("held lock metadata failed: {error}")))?,
    );
    let path_identity = LockIdentity::from_metadata(
        &std::fs::metadata(path)
            .map_err(|error| unreadable(format!("lock path metadata failed: {error}")))?,
    );
    if identity != path_identity {
        return Err(LaunchLockRefusal::NotOwner(
            "held descriptor and lock path name different objects".to_owned(),
        ));
    }
    Ok(identity)
}

fn new_owner_id() -> Result<String, LaunchLockRefusal> {
    let mut bytes = [0u8; 16];
    crate::platform::random_bytes(&mut bytes)
        .map_err(|error| unreadable(format!("owner identity unavailable: {error}")))?;
    Ok(crate::durable_codec::encode_lower_hex(&bytes))
}

fn acquire_authority_internal(
    host_dir: &Path,
    #[cfg(debug_assertions)] before_lock: Option<&std::sync::Barrier>,
) -> Result<HostLaunchLock, LaunchLockRefusal> {
    std::fs::create_dir_all(host_dir)
        .map_err(|error| LaunchLockRefusal::LockDirUnavailable(error.to_string()))?;
    let path = lock_path(host_dir);
    let (file, created) = open_lock(&path)?;

    #[cfg(debug_assertions)]
    if let Some(barrier) = before_lock {
        barrier.wait();
    }

    match file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Err(LaunchLockRefusal::Contended),
        Err(std::fs::TryLockError::Error(error)) => {
            return Err(unreadable(format!("kernel lock failed: {error}")));
        }
    }
    let identity = identity_of(&file, &path)?;
    let previous = if created {
        None
    } else {
        let text = read_record(&file)?;
        if text.trim().is_empty() {
            return Err(unreadable("an existing empty lock has no provable owner"));
        }
        let (record, _, phase) = decode_record(&text)?;
        evaluate_existing(&record, phase)?;
        Some(record)
    };
    Ok(HostLaunchLock {
        path,
        file: Some(file),
        identity,
        previous,
        record: None,
        owner_id: new_owner_id()?,
        held: true,
    })
}

/// Acquires the stable kernel authority but does not allocate a generation.
/// The caller performs supervision-key initialization and old-state reading
/// before [`HostLaunchLock::initialize`], all under this same held lock.
///
/// # Errors
/// Returns contention, live-holder, corrupt-record or unproven-exit refusals.
pub fn acquire_authority(host_dir: &Path) -> Result<HostLaunchLock, LaunchLockRefusal> {
    acquire_authority_internal(
        host_dir,
        #[cfg(debug_assertions)]
        None,
    )
}

/// Debug-only deterministic barrier after both contenders open the same stale
/// lock object and before either attempts the kernel lock.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn acquire_authority_with_test_barrier(
    host_dir: &Path,
    barrier: &std::sync::Barrier,
) -> Result<HostLaunchLock, LaunchLockRefusal> {
    acquire_authority_internal(host_dir, Some(barrier))
}

/// Compatibility boundary used by the original Round39 target and other
/// in-crate callers. New launcher code uses [`acquire_authority`] so old host
/// state participates in generation allocation under the lock.
///
/// # Errors
/// See [`acquire_authority`] and [`HostLaunchLock::initialize`].
pub fn acquire(
    host_dir: &Path,
    generation: u64,
    label: &str,
    data_root: &Path,
) -> Result<HostLaunchLock, LaunchLockRefusal> {
    let mut lock = acquire_authority(host_dir)?;
    lock.initialize(generation, label, data_root)?;
    Ok(lock)
}

impl HostLaunchLock {
    /// Previous lock generation, or zero for first initialization.
    #[must_use]
    pub fn previous_generation(&self) -> u64 {
        self.previous
            .as_ref()
            .and_then(|record| record["generation"].as_u64())
            .unwrap_or(0)
    }

    /// Current initialized record. `None` only during the locked key/state
    /// initialization window before [`Self::initialize`].
    #[must_use]
    pub fn record(&self) -> Option<&Value> {
        self.record.as_ref()
    }

    fn revalidate_identity(&self) -> Result<(), LaunchLockRefusal> {
        if !self.held {
            return Err(LaunchLockRefusal::NotOwner(
                "the kernel lock is not held".to_owned(),
            ));
        }
        let file = self.file.as_ref().ok_or_else(|| {
            LaunchLockRefusal::NotOwner("the lock descriptor is not held".to_owned())
        })?;
        let current = identity_of(file, &self.path)?;
        if current != self.identity {
            return Err(LaunchLockRefusal::NotOwner(
                "the held lock object changed identity".to_owned(),
            ));
        }
        Ok(())
    }

    fn ensure_owner(&self) -> Result<(), LaunchLockRefusal> {
        self.revalidate_identity()?;
        let Some(record) = self.record.as_ref() else {
            return Ok(());
        };
        let file = self.file.as_ref().ok_or_else(|| {
            LaunchLockRefusal::NotOwner("the lock descriptor is not held".to_owned())
        })?;
        let text = read_record(file)?;
        let (persisted, _, _) = decode_record(&text)?;
        for field in [
            "owner_id",
            "generation",
            "launcher_pid",
            "launcher_starttime",
        ] {
            if persisted[field] != record[field] {
                return Err(LaunchLockRefusal::NotOwner(format!(
                    "persisted lock field {field} belongs to another owner"
                )));
            }
        }
        Ok(())
    }

    fn write_record(&self, record: &Value) -> Result<(), LaunchLockRefusal> {
        let file = self.file.as_ref().ok_or_else(|| {
            LaunchLockRefusal::NotOwner("the lock descriptor is not held".to_owned())
        })?;
        let body = record.to_string();
        let mut handle = file;
        handle
            .set_len(0)
            .and_then(|()| handle.seek(SeekFrom::Start(0)).map(|_| ()))
            .and_then(|()| handle.write_all(body.as_bytes()))
            .and_then(|()| handle.sync_all())
            .map_err(|error| unreadable(format!("lock record write failed: {error}")))
    }

    fn mutate_record(
        &mut self,
        expected: HostPhase,
        mutate: impl FnOnce(&mut Value) -> Result<(), LaunchLockRefusal>,
    ) -> Result<(), LaunchLockRefusal> {
        self.ensure_owner()?;
        let mut record = self
            .record
            .clone()
            .ok_or_else(|| LaunchLockRefusal::InvalidState("lock is uninitialized".to_owned()))?;
        let phase = HostPhase::parse(&record, HOST_LOCK_SCHEMA)?;
        if phase != expected {
            return Err(LaunchLockRefusal::InvalidState(format!(
                "expected {}, found {}",
                expected.as_str().unwrap_or("legacy"),
                phase.as_str().unwrap_or("legacy")
            )));
        }
        mutate(&mut record)?;
        self.write_record(&record)?;
        self.record = Some(record);
        Ok(())
    }

    /// Publishes this launcher as the current owner and allocates a generation
    /// strictly newer than the previous lock record.
    ///
    /// # Errors
    /// Refuses duplicate initialization, generation reuse and write failures.
    pub fn initialize(
        &mut self,
        generation: u64,
        label: &str,
        data_root: &Path,
    ) -> Result<(), LaunchLockRefusal> {
        self.ensure_owner()?;
        if self.record.is_some() {
            return Err(LaunchLockRefusal::InvalidState(
                "host lock is already initialized".to_owned(),
            ));
        }
        let previous = self.previous_generation();
        if generation == 0 || generation <= previous {
            return Err(LaunchLockRefusal::GenerationConflict {
                previous,
                requested: generation,
            });
        }
        let (launcher_pid, launcher_starttime) = self_identity()?;
        let mut record = json!({
            "schema": HOST_LOCK_SCHEMA,
            "label": label,
            "phase": "initializing",
            "owner_id": self.owner_id,
            "generation": generation,
            "data_root": data_root.to_string_lossy(),
            "launcher_pid": launcher_pid,
            "launcher_starttime": launcher_starttime,
            "bridge_pid": Value::Null,
            "bridge_starttime": Value::Null,
            "started_at_ms": now_unix_ms(),
        });
        if self.previous.is_some() {
            record["recovered_generation"] = json!(previous);
        }
        self.write_record(&record)?;
        self.record = Some(record);
        Ok(())
    }

    /// Announces the spawn window before `Command::spawn`. If the launcher
    /// disappears in this phase, absence of a bridge identity is not treated as
    /// proof that no child exists.
    ///
    /// # Errors
    /// Requires the current owner in `initializing` state.
    pub fn begin_bridge_start(&mut self) -> Result<(), LaunchLockRefusal> {
        self.mutate_record(HostPhase::Initializing, |record| {
            record["phase"] = json!("starting");
            record["bridge_pid"] = Value::Null;
            record["bridge_starttime"] = Value::Null;
            Ok(())
        })
    }

    /// Binds the exact live bridge identity while still holding ownership.
    ///
    /// # Errors
    /// A stale guard, replaced path, dead/unknown bridge or wrong phase fails.
    pub fn bind_bridge(&mut self, bridge_pid: u32) -> Result<(), LaunchLockRefusal> {
        self.ensure_owner()?;
        let bridge_starttime = spawn_marker(bridge_pid);
        if bridge_starttime == 0 {
            return Err(LaunchLockRefusal::UnprovenExit(format!(
                "bridge {bridge_pid} exited before binding"
            )));
        }
        self.mutate_record(HostPhase::Starting, |record| {
            record["phase"] = json!("supervising");
            record["bridge_pid"] = json!(bridge_pid);
            record["bridge_starttime"] = json!(bridge_starttime);
            Ok(())
        })
    }

    /// Records that the supervised child was reaped and its zero-exit receipt
    /// has been persisted. This is still inside the same authority boundary.
    ///
    /// # Errors
    /// Requires the current supervising owner and a provably exited bridge.
    pub fn mark_exit_receipt_issued(&mut self) -> Result<(), LaunchLockRefusal> {
        self.ensure_owner()?;
        let bridge =
            bridge_identity(self.record.as_ref().ok_or_else(|| {
                LaunchLockRefusal::InvalidState("lock is uninitialized".to_owned())
            })?)?
            .ok_or_else(|| {
                LaunchLockRefusal::InvalidState("supervising lock has no bridge".to_owned())
            })?;
        if observe_process(bridge.0, bridge.1)? == ProcessObservation::Alive {
            return Err(LaunchLockRefusal::SurvivingBridge { pid: bridge.0 });
        }        self.mutate_record(HostPhase::Supervising, |record| {
            record["phase"] = json!("exit_receipt_issued");
            Ok(())
        })
    }

    /// Marks a normally reaped host as released and unlocks the stable object.
    /// The lock file is never removed, so no stale contender can delete a new
    /// owner's file or recreate authority through a check-then-delete race.
    ///
    /// # Errors
    /// Only the current owner may release, either before bridge start is
    /// announced or after exit-receipt issuance.
    pub fn release(mut self) -> Result<(), LaunchLockRefusal> {
        self.ensure_owner()?;
        let phase = HostPhase::parse(
            self.record.as_ref().ok_or_else(|| {
                LaunchLockRefusal::InvalidState("lock is uninitialized".to_owned())
            })?,
            HOST_LOCK_SCHEMA,
        )?;
        match phase {
            // No spawn was announced, so there is no bridge whose exit could
            // be unproven. This is the safe no-child cancellation path.
            HostPhase::Initializing => self.mutate_record(HostPhase::Initializing, |record| {
                record["phase"] = json!("released");
                Ok(())
            })?,
            HostPhase::ExitReceiptIssued => {
                self.mutate_record(HostPhase::ExitReceiptIssued, |record| {
                    record["phase"] = json!("released");
                    Ok(())
                })?;
            }
            _ => {
                return Err(LaunchLockRefusal::InvalidState(
                    "release requires initializing or exit_receipt_issued".to_owned(),
                ));
            }
        }
        let file = self.file.take().ok_or_else(|| {
            LaunchLockRefusal::NotOwner("the lock descriptor is not held".to_owned())
        })?;
        self.held = false;
        // Closing this retained descriptor releases the kernel flock in place.
        // No path operation or check-then-delete step is involved.
        drop(file);
        Ok(())
    }
}

impl Drop for HostLaunchLock {
    fn drop(&mut self) {
        // Closing the descriptor is the safety net; the stable object remains.
        let _ = self.file.take();
        self.held = false;
    }
}

/// The bridge pid only when its exact recorded process is still alive.
#[must_use]
pub fn surviving_bridge(record: &Value) -> Option<u32> {
    let (pid, starttime) = bridge_identity(record).ok().flatten()?;
    pid_is(pid, starttime).then_some(pid)
}

fn now_unix_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis())
}
