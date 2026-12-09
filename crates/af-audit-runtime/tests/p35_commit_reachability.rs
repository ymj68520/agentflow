//! P35 final commit reachability audit: SC-01..SC-10
//! (AF-PHASE-P35-FINAL-CONTINUATION@1 §1).
//!
//! Every release-reachable protected *file* commit surface is exercised end to
//! end against the kernel-guard contract. The audited surfaces are:
//!
//! * `LocalFileTransactionStorePrototype::commit` — legacy symbol, compiles but
//!   always fails closed with DLV-006 (no guardless success path);
//! * `LocalFileTransactionStorePrototype::commit_with_kernel_guard` — the only
//!   guarded success path, validated at entry and again before pointer publish;
//! * `durable::crash::...::commit_barriered` — requires both the P34 record
//!   guard and the P35 kernel guard; covered by the crash oracle/harness.
//!
//! In-memory commits (`ProtectedAppendState`, repair ledgers, the storage
//! contract in-memory store) perform no file I/O and are outside P35 scope;
//! they are inventoried, not re-locked. Sandboxes live under the P35-owned
//! `target/p35-local-writer/<run-id>/` root, never in `/tmp`.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    LocalFileTransactionStorePrototype, LocalRecoveryVerdict, classify_v0_static,
};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::klv::KernelLocalWriterViolation as KLV;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const SANDBOX_BASE: &str = "target/p35-local-writer";
const STORE: &str = "p35-sc-store";
const OWNER: &str = "p35-sc-owner";
const SUPERVISOR: &str = "p35-sc-supervisor";

fn sandbox_root(run_id: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("p35 sandbox created");
    fs::canonicalize(&root).expect("canonical sandbox")
}

fn record_for(run: &str, store_identity: &str, epoch: LocalWriterEpoch) -> WriterLockRecord {
    let start = format!("{run}-writer-start");
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        store_identity,
        OWNER,
        &start,
        epoch,
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap()
}

fn guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    LocalKernelWriterGuard::acquire(root, record_for(run, STORE, LocalWriterEpoch::initial()))
        .unwrap()
}

fn admit_store(root: &Path, fence: u64) -> LocalFileTransactionStorePrototype {
    LocalFileTransactionStorePrototype::admit(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        fence,
    )
    .unwrap()
}

fn empty_state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p35-sc", run, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn pointer_exists(root: &Path) -> bool {
    root.join("commit.pointer").is_file()
}

// SC-01: a guard that was acquired but explicitly released cannot authorize a
// later commit. Holding a Rust guard object is not equivalent to holding the
// kernel lock; the inert guard fails closed at the entry validation.
#[test]
fn sc01_released_guard_commit_fails_closed() {
    let root = sandbox_root("sc01");
    let state = empty_state("p35-sc01");
    let mut store = admit_store(&root, 1);
    let mut kernel_guard = guard(&root, "p35-sc01");
    kernel_guard.release().unwrap();

    // P43: the V0 write entry is retired; it fails closed before any lock use.
    let error = store
        .commit_with_kernel_guard(&kernel_guard, &state, "tx-sc01")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root));
    assert_eq!(
        kernel_guard
            .validate_commit(STORE, 1, None, None)
            .unwrap_err(),
        KLV::LockDescriptorNotHeld
    );
}

// SC-02: a held guard whose record names a foreign store identity cannot commit
// to this store, even though the kernel flock itself was acquired.
#[test]
fn sc02_foreign_store_identity_rejected() {
    let root = sandbox_root("sc02");
    let state = empty_state("p35-sc02");
    let mut store = admit_store(&root, 1);
    let foreign_guard = LocalKernelWriterGuard::acquire(
        &root,
        record_for("p35-sc02", "p35-foreign-store", LocalWriterEpoch::initial()),
    )
    .unwrap();

    // The KLV-level foreign-store rule is unchanged; the retired V0 entry
    // independently fails closed with GAV-002.
    assert_eq!(
        foreign_guard
            .validate_commit(STORE, 1, None, None)
            .unwrap_err(),
        KLV::KernelForeignStoreIdentity
    );
    let error = store
        .commit_with_kernel_guard(&foreign_guard, &state, "tx-sc02")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root));
}

// SC-03: the same store reached through a path alias resolves to one verified
// lock identity; a guard acquired via the alias validates the canonical store.
#[test]
fn sc03_path_alias_shares_lock_identity_and_commits() {
    let real = sandbox_root("sc03");
    let alias_path = Path::new(SANDBOX_BASE).join("sc03-alias");
    let _ = fs::remove_file(&alias_path);
    std::os::unix::fs::symlink(&real, &alias_path).unwrap();

    let state = empty_state("p35-sc03");
    let mut store = admit_store(&real, 1);
    let alias_guard = LocalKernelWriterGuard::acquire(
        &alias_path,
        record_for("p35-sc03", STORE, LocalWriterEpoch::initial()),
    )
    .unwrap();
    // Both names denote the same kernel object.
    assert_eq!(
        alias_guard.identity().inode(),
        fs::metadata(real.join("writer.lock")).unwrap().ino()
    );
    // P43: the V0 entry stays retired even through a verified path alias.
    let error = store
        .commit_with_kernel_guard(&alias_guard, &state, "tx-sc03")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&real));
    let _ = fs::remove_file(&alias_path);
}

// SC-04: after the lock file is replaced underneath a held guard, committing
// through the stale guard fails closed and publishes nothing.
#[test]
fn sc04_lock_replaced_before_commit_rejected() {
    let root = sandbox_root("sc04");
    let state = empty_state("p35-sc04");
    let mut store = admit_store(&root, 1);
    let stale_guard = guard(&root, "p35-sc04");

    fs::remove_file(root.join("writer.lock")).unwrap();
    let _new_writer = guard(&root, "p35-sc04-cooperator");

    assert!(stale_guard.revalidate_identity().is_err());
    let error = store
        .commit_with_kernel_guard(&stale_guard, &state, "tx-sc04")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root));
}

// SC-05: a writer whose epoch predates the store's persisted fence is a stale
// writer and is rejected at entry (takeover fencing, end to end).
#[test]
fn sc05_stale_epoch_after_takeover_rejected() {
    let root = sandbox_root("sc05");
    let state = empty_state("p35-sc05");
    // Store fence already advanced to epoch 5 by a prior owner takeover.
    let mut store = admit_store(&root, 5);
    let stale_guard = LocalKernelWriterGuard::acquire(
        &root,
        record_for("p35-sc05", STORE, LocalWriterEpoch::initial()),
    )
    .unwrap();

    assert_eq!(
        stale_guard
            .validate_commit(STORE, 5, None, None)
            .unwrap_err(),
        KLV::KernelStaleWriterEpoch
    );
    let error = store
        .commit_with_kernel_guard(&stale_guard, &state, "tx-sc05")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root));
}

// SC-06: pointer revision drift observed after candidate preparation is
// rejected by the fence. Live drift between the two checks is prevented by the
// exclusive flock, so this is the structural fence proof plus the exclusivity
// argument; it is never claimed as an observed concurrent-write race.
#[test]
fn sc06_pointer_revision_drift_rejected() {
    let root = sandbox_root("sc06");
    let kernel_guard = guard(&root, "p35-sc06");
    let error = kernel_guard
        .validate_commit(STORE, 1, Some(2), Some(3))
        .unwrap_err();
    assert!(matches!(
        error,
        KLV::KernelPointerRevisionMismatch | KLV::KernelExpectedRevisionMismatch
    ));
    // Equal revisions pass; the store entry always passes its live revision as
    // both sides, so any external move of the pointer is caught.
    kernel_guard
        .validate_commit(STORE, 1, Some(3), Some(3))
        .unwrap();
}

// SC-07 (P43): recovery/observation never confers write qualification. The
// V0 commit entry is retired, so even a relocked V0 store fails closed; the
// guardless legacy symbol keeps its DLV-006 behavior.
#[test]
fn sc07_recovered_store_without_relock_cannot_write() {
    let root = sandbox_root("sc07");
    let mut store = admit_store(&root, 1);

    // Fresh process view of the empty sandbox: an evidence-bearing
    // non-committed verdict, which never confers write qualification.
    let outcome = classify_v0_static(root.clone(), STORE).unwrap();
    assert_ne!(outcome.verdict, LocalRecoveryVerdict::Committed.as_str());

    // The guardless entry still fails with the historical DLV-006 code.
    let state2 = empty_state("p35-sc07b");
    assert_eq!(
        store.commit(&state2, "tx-guardless").unwrap_err(),
        DLV::SandboxSingleWriterViolation
    );
    // Re-locking changes nothing: the guarded V0 entry is retired (GAV-002).
    let g2 = guard(&root, "p35-sc07-b");
    let error = store
        .commit_with_kernel_guard(&g2, &state2, "tx-second")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root));
}

// SC-08: read-only idempotent recovery queries need no lock and never mutate
// the store. They are distinct from commits and must not be counted as writes.
#[test]
fn sc08_read_only_recovery_needs_no_lock_and_writes_nothing() {
    let root = sandbox_root("sc08");

    // Before any commit: an evidence-bearing non-committed verdict, no side effects.
    let before = LocalFileTransactionStorePrototype::open(root.clone(), STORE).unwrap();
    assert_eq!(
        before.verdict,
        LocalRecoveryVerdict::NotCommittedWithEvidence
    );
    assert!(!pointer_exists(&root));
    assert!(!root.join("generations").join("gen-1.snap").is_file());

    // While a writer holds the lock, recovery reads still work (no flock taken).
    let _held = guard(&root, "p35-sc08");
    let during = LocalFileTransactionStorePrototype::open(root.clone(), STORE).unwrap();
    assert_eq!(
        during.verdict,
        LocalRecoveryVerdict::NotCommittedWithEvidence
    );
    assert!(!pointer_exists(&root));
}

// SC-09: unexpected invalidation of a held lock object fails closed. The guard
// still holds an flock on the old unlinked inode, so exclusive_confirmed stays
// true — identity revalidation, not mere descriptor ownership, is what blocks
// the commit. This is why lock identity is checked at both boundaries.
#[test]
fn sc09_held_lock_invalidation_fails_closed() {
    let root = sandbox_root("sc09");
    let state = empty_state("p35-sc09");
    let mut store = admit_store(&root, 1);
    let kernel_guard = guard(&root, "p35-sc09");

    fs::remove_file(root.join("writer.lock")).unwrap();
    let _replacement = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(root.join("writer.lock"))
        .unwrap();

    // The descriptor-level flock is technically still held on the old inode...
    assert!(kernel_guard.evidence().exclusive_confirmed());
    // ...but the path object changed, and revalidation rejects it. The retired
    // V0 entry independently fails closed with GAV-002.
    assert!(kernel_guard.revalidate_identity().is_err());
    let error = store
        .commit_with_kernel_guard(&kernel_guard, &state, "tx-sc09")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root));
}

// SC-10 (P43): release-write-surface inventory. Neither V0 symbol can produce
// a protected fact: the guardless one returns DLV-006 and the guarded one fails
// closed with GAV-002. Protected success exists only on the genesis-verified
// V1 authority entry (covered by p36/p43 suites).
#[test]
fn sc10_every_protected_file_commit_success_requires_guard() {
    let root = sandbox_root("sc10");
    let state = empty_state("p35-sc10");
    let mut store = admit_store(&root, 1);

    // Legacy entry: reachable, compilable, never successful.
    assert_eq!(
        store.commit(&state, "tx-legacy").unwrap_err(),
        DLV::SandboxSingleWriterViolation
    );
    assert!(!pointer_exists(&root));

    // The guarded V0 entry is retired behind the global authority contract.
    let kernel_guard = guard(&root, "p35-sc10");
    let error = store
        .commit_with_kernel_guard(&kernel_guard, &state, "tx-guarded")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!pointer_exists(&root));
}
