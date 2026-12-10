//! AF-WIN-05A: platform authority admission (AF-WIN-B04).
//!
//! The round does not claim that Windows has durable-store equivalence. It
//! claims something narrower and provable:
//!
//! 1. every durable *write* authority passes through exactly two acquisition
//!    points (`LocalKernelWriterGuard::acquire` and
//!    `GenesisLockGuard::establish`), and both now refuse on a platform whose
//!    directory-durability primitive is absent;
//! 2. the refusal happens *before* any lock object, candidate or receipt is
//!    created, so no authority is issued and no business handler can run;
//! 3. read-only observation of an existing store, and the native file-lock
//!    contract, keep working — the round closes an unsupported capability
//!    without disabling the product.
//!
//! Every test uses this round's own temporary directory and never inspects
//! another user's files.

use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::GenesisLockGuard;
use af_audit_runtime::durable::{LocalFileTransactionStorePrototype, LocalRecoveryVerdict};
use af_audit_runtime::klv::KernelLocalWriterViolation;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::platform;
use std::fs::File;
use std::path::{Path, PathBuf};

fn case_dir(label: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "af-win05a-platform-authority-{}-{label}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a private temporary directory");
    base
}

fn entry_count(directory: &Path) -> usize {
    std::fs::read_dir(directory)
        .map(|iter| iter.filter_map(Result::ok).count())
        .unwrap_or(0)
}

fn writer_record() -> WriterLockRecord {
    WriterLockRecord::new(
        "af-win05a-authority",
        "af-win05a-supervisor",
        "store-af-win05a",
        "owner-af-win05a",
        "af-win05a-start-token",
        LocalWriterEpoch::from_u64(1),
        std::process::id(),
        "writer",
    )
    .expect("a valid writer lock record")
}

/// The admission gate and the full probe must agree about this platform, and on
/// Windows they must both refuse.
#[test]
fn directory_durability_gate_matches_the_measured_primitive() {
    let directory = case_dir("durability");
    let gate = platform::require_directory_durability(&directory);
    let probe = platform::directory_sync_probe(&directory);

    if cfg!(windows) {
        let gate_error = gate.expect_err("Windows cannot open a directory as a syncable file object");
        let probe_error = probe.expect_err("Windows cannot sync a directory");
        assert!(!gate_error.detail.trim().is_empty(), "the refusal must carry the operating-system answer");
        assert!(!probe_error.detail.trim().is_empty());
        assert!(
            gate_error.to_string().contains("durable_write_authority_unavailable"),
            "the refusal text must name the capability it refuses: {gate_error}"
        );
    } else {
        gate.expect("the platform must satisfy its own durability precondition");
        probe.expect("the platform must sync a directory");
    }

    let _ = std::fs::remove_dir_all(&directory);
}

/// The writer guard is the first of the two durable write-authority acquisition
/// points. A refusal must leave no lock object behind.
#[test]
fn durable_writer_authority_is_refused_before_a_lock_object_is_created() {
    let directory = case_dir("writer-authority");
    let outcome = LocalKernelWriterGuard::acquire(&directory, writer_record());

    if cfg!(windows) {
        let error = outcome.expect_err("durable write authority must not be issued on this platform");
        assert_eq!(
            error,
            KernelLocalWriterViolation::KernelLockAdmissionBlocked,
            "the refusal must be the typed admission refusal, not an I/O failure"
        );
        assert_eq!(
            entry_count(&directory),
            0,
            "no lock object, record or candidate may be created when authority is refused"
        );
    } else {
        let guard = outcome.expect("the licensed platform must keep acquiring the writer guard");
        assert!(entry_count(&directory) >= 1, "the lock object exists on the licensed platform");
        drop(guard);
    }

    let _ = std::fs::remove_dir_all(&directory);
}

/// The genesis guard is the second acquisition point; it establishes write
/// authority for a fresh namespace and must refuse before `O_EXCL` creation.
#[test]
fn genesis_write_authority_is_refused_before_the_lock_object() {
    let directory = case_dir("genesis-authority");
    let outcome = GenesisLockGuard::establish(&directory, writer_record());

    if cfg!(windows) {
        let error = outcome.expect_err("genesis write authority must not be issued on this platform");
        let text = format!("{error}");
        assert!(
            text.contains("GNV-003"),
            "the genesis refusal must be a typed admission refusal, got {text}"
        );
        assert_eq!(
            entry_count(&directory),
            0,
            "no lock object may be created for a namespace that cannot receive authority"
        );
    } else {
        let guard = outcome.expect("the licensed platform must keep establishing the genesis lock");
        assert!(entry_count(&directory) >= 1);
        drop(guard);
    }

    let _ = std::fs::remove_dir_all(&directory);
}

/// Read-only observation of a store that was never initialised must keep
/// working: closing the write capability must not disable the product's read
/// surface.
#[test]
fn read_only_observation_still_works() {
    let directory = case_dir("read-only");
    let outcome = LocalFileTransactionStorePrototype::open(&directory, "store-af-win05a")
        .expect("observing an empty store must not need write authority");
    assert!(
        matches!(
            outcome.verdict,
            LocalRecoveryVerdict::NotCommittedWithEvidence | LocalRecoveryVerdict::PreparedOnly
        ),
        "an uninitialised store reports an observational verdict, got {:?}",
        outcome.verdict
    );
    assert_eq!(entry_count(&directory), 0, "observation must not create material");
    let _ = std::fs::remove_dir_all(&directory);
}

/// The native file-lock contract is untouched by the durability gate: a second
/// exclusive attempt is refused while the first is held, and the object is
/// usable again after release.
#[test]
fn native_file_lock_exclusion_is_unchanged() {
    let directory = case_dir("file-lock");
    let lock_path = directory.join("exclusion.lock");

    let first = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .expect("create the lock object");
    first.try_lock().expect("the first exclusive lock", );

    let second = File::options()
        .read(true)
        .write(true)
        .create(false)
        .truncate(false)
        .open(&lock_path)
        .expect("open the same lock object");
    match second.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => {}
        other => panic!("a second exclusive lock must be refused, got {other:?}"),
    }
    drop(second);

    first.unlock().expect("release the exclusive lock");
    let third = File::options()
        .read(true)
        .write(true)
        .create(false)
        .truncate(false)
        .open(&lock_path)
        .expect("reopen the lock object");
    third
        .try_lock()
        .expect("a released lock must be acquirable again");
    drop(third);

    let _ = std::fs::remove_dir_all(&directory);
}
