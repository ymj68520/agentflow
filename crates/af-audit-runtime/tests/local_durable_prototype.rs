//! P33 restricted local durable prototype harness (spec §7/§9/§11),
//! migrated to the P43 global store-authority contract.
//!
//! A V0 frame cannot carry a V1 genesis proof, so the V0 prototype write entry
//! is retired: every guarded commit fails closed with GAV-002 and performs no
//! file I/O. Historical V0 data remains readable through the protected
//! bootstrap / static classification entries, produced here by the explicit
//! TEST_ONLY fixture constructor (never a commit entry). All evidence stays
//! LOCAL_FILE_IO_OBSERVED — never power-loss, process-abort or production
//! durability.

mod common;

use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    BootstrapLockMode, LegacyStaticObservation, LocalCommitAckStage, LocalCommitReceipt,
    LocalDurableFaultPoint, LocalFileTransactionStorePrototype, LocalRecoveryOutcome,
    LocalRecoveryVerdict, VerifiedLocalBootstrapSession, classify_v0_static, safe_cleanup,
};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};
use std::fs;
use std::path::{Path, PathBuf};

const SANDBOX_BASE: &str = "target/p33-local-durable";
const OWNER: &str = "p33-test-owner";
const STORE: &str = "p33-test-store";

/// Acquires the P35 kernel writer guard for a P33 sandbox root (advisory flock).
fn kernel_guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    let start = format!("{run}-writer-start");
    let record = WriterLockRecord::new(
        run,
        "p35-test-supervisor",
        STORE,
        OWNER,
        &start,
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap();
    LocalKernelWriterGuard::acquire(root, record).unwrap()
}

/// P43: a guarded V0 commit must always fail closed with GAV-002, with no
/// generation, pointer or receipt and no modeled fault firing.
fn assert_commit_rejected(
    store: &mut LocalFileTransactionStorePrototype,
    root: &Path,
    run: &str,
    state: &ProtectedAppendState,
    tx: &str,
) {
    let guard = kernel_guard(root, run);
    let error = store
        .commit_with_kernel_guard(&guard, state, tx)
        .expect_err("V0 commit entry is retired");
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(
        !root.join("commit.pointer").exists(),
        "no pointer may appear"
    );
    assert!(
        !root.join("generations/gen-1.snap").exists(),
        "no generation may appear"
    );
}

/// P40: authority-free static classification of a V0 sandbox. Returns only
/// verdict/diagnostic/generation facts and can never reconstruct protected
/// state or a write handle.
fn static_v0(root: &Path, store: &str) -> LegacyStaticObservation {
    classify_v0_static(root, store).expect("static classification runs")
}

/// P40: protected V0 restart recovery through a real shared reader guard.
/// This is the only path allowed to reconstruct protected state.
fn protected_v0_outcome(root: &Path, run: &str) -> LocalRecoveryOutcome {
    let record = ReaderLockRecord::new(
        STORE,
        OWNER,
        &format!("{run}-reader-run"),
        &format!("{run}-reader-scope"),
        std::process::id(),
    )
    .expect("valid reader record");
    let mut session =
        VerifiedLocalBootstrapSession::open(root, record, BootstrapLockMode::CooperativeExisting)
            .expect("protected session opens");
    let observation = session.bootstrap_v0().expect("protected V0 bootstrap");
    LocalRecoveryOutcome {
        verdict: LocalRecoveryVerdict::Committed,
        diagnostic: None,
        state: observation.state().cloned(),
        generation: observation.generation(),
    }
}

fn sandbox_root(run_id: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("sandbox created");
    root
}

fn core(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![common::make_ref("g1")],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

fn request_for(record: AuditRecordCore) -> ProtectedAppendRequest<'static> {
    let append_identity = record.idempotency_key.clone();
    ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "p33-op".to_string(),
        authority_reference: "test-only:p33".to_string(),
        proof_identity: None,
        record,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    }
}

/// Builds a committed in-memory protected state through the single owner.
fn committed_state(label: &str, run_id: &str) -> ProtectedAppendState {
    let mut source = af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new(label);
    source.publish(common::snapshot());
    let handle = source.issue_handle(None).unwrap();
    let key = AuditStreamKey::new("boundary-p33", run_id, "retain-standard").unwrap();
    let mut state =
        ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new());
    let record = core(&format!("{run_id}-1"));
    let material = record_material_fingerprint(&record);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "p33-op",
        "test-only:p33",
        &state.stream().key().identity_material(),
        source.current_revision().raw(),
        &material,
        &handle,
    );
    let identity = state.stream().key().identity_material();
    let context =
        ProtectedOperationContext::for_test_model(&source, &handle, &identity, None, None).unwrap();
    state
        .commit("p33-writer", &request_for(record), &context, &permit, None)
        .unwrap();
    state
}

/// Plants a historical V0 head through the TEST_ONLY fixture constructor.
fn plant_v0(root: &Path, run: &str, state: &ProtectedAppendState) -> LocalCommitReceipt {
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        state,
        &format!("tx-{run}-v0"),
    )
    .expect("historical V0 fixture planted")
}

// DL-01 (P43): the V0 commit entry fails closed with GAV-002; a legacy head
// exists only through the explicit fixture constructor.
#[test]
fn dl01_normal_local_commit_writes_snapshot_and_pointer() {
    let run = "dl01";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl01", run);
    let mut store = LocalFileTransactionStorePrototype::admit(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .unwrap();
    assert_commit_rejected(&mut store, &root, run, &state, "tx-dl01");

    // The fixture constructor remains the only way to place historical V0
    // bytes, and they are readable under the legacy contract.
    let receipt = plant_v0(&root, run, &state);
    assert_eq!(receipt.generation, 1);
    assert_eq!(
        receipt.ack_stage,
        LocalCommitAckStage::LocalCommitAckReturned
    );
    assert!(root.join("commit.pointer").is_file());
    assert!(root.join("generations/gen-1.snap").is_file());
    assert_eq!(receipt.payload_digest_hex.len(), 64);
    safe_cleanup(&root, OWNER).unwrap();
}

// DL-02: a planted historical V0 head is recovered by a new process through
// the guarded protected path without old in-memory state.
#[test]
fn dl02_reopen_recovers_committed_state_without_old_process_memory() {
    let run = "dl02";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl02-a", run);
    plant_v0(&root, run, &state);
    let outcome = protected_v0_outcome(&root, run);
    assert_eq!(outcome.verdict, LocalRecoveryVerdict::Committed);
    assert_eq!(outcome.generation, Some(1));
    let recovered = outcome.state.expect("rebuilt protected state");
    assert_eq!(recovered.stream_len(), 1);
    assert_eq!(recovered.ledger().len(), 1);
    assert!(recovered.stream().verify_chain().is_ok());
    safe_cleanup(&root, OWNER).unwrap();
}

#[test]
fn dl03_empty_sandbox_reports_not_committed_with_evidence() {
    let run = "dl03";
    let root = sandbox_root(run);
    let _store = LocalFileTransactionStorePrototype::admit(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .unwrap();
    let outcome = LocalFileTransactionStorePrototype::open(root.clone(), STORE).unwrap();
    assert_eq!(
        outcome.verdict,
        LocalRecoveryVerdict::NotCommittedWithEvidence
    );
    assert!(outcome.state.is_none());
    safe_cleanup(&root, OWNER).unwrap();
}

#[test]
fn dl04_corrupt_snapshot_fails_closed() {
    let run = "dl04";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl04", run);
    plant_v0(&root, run, &state);
    let snap = root.join("generations/gen-1.snap");
    let mut bytes = fs::read(&snap).unwrap();
    let index = bytes.len() - 4;
    bytes[index] ^= 0xFF;
    fs::write(&snap, bytes).unwrap();
    let observation = static_v0(&root, STORE);
    assert_eq!(observation.verdict, "LOCAL_RECOVERY_CORRUPTED");
    assert_eq!(
        observation.diagnostic,
        Some(DLV::SnapshotDigestMismatch.code())
    );
    // P45 compatibility decision (AF-PHASE-P45 §6.3,
    // P45-CLEANUP-PROVENANCE-DECISION): P33 previously still owned-cleaned a
    // corrupted V0 frame. P45 tightens this to fail-closed: corrupted genesis
    // material is CorruptedProtectedStore (CPV-018), never legacy, and cleanup
    // removes nothing. The valid-frame P33 cleanup contract is unchanged.
    let error = safe_cleanup(&root, OWNER).expect_err("corrupted frame blocks cleanup");
    assert_eq!(error.code(), "CPV-018");
    assert!(snap.is_file(), "corrupted evidence preserved for recovery");
}

#[test]
fn dl05_corrupt_pointer_fails_closed() {
    let run = "dl05";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl05", run);
    plant_v0(&root, run, &state);
    fs::write(root.join("commit.pointer"), b"garbage-not-a-pointer").unwrap();
    let observation = static_v0(&root, STORE);
    assert_eq!(observation.verdict, "LOCAL_RECOVERY_CORRUPTED");
    assert_eq!(
        observation.diagnostic,
        Some(DLV::RecoveryPointerCorrupt.code())
    );
    // P45: a frame whose pointer cannot be parsed cannot be positively
    // classified as legacy V0, so cleanup fails closed (CPV-010) and the frame
    // is preserved rather than broad-cleaned as implicit legacy material.
    let snap = root.join("generations/gen-1.snap");
    let error = safe_cleanup(&root, OWNER).expect_err("unparseable pointer blocks cleanup");
    assert_eq!(error.code(), "CPV-010");
    assert!(snap.is_file());
}

#[test]
fn dl06_foreign_store_identity_rejected() {
    let run = "dl06";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl06", run);
    plant_v0(&root, run, &state);
    let observation = static_v0(&root, "foreign-store");
    assert_eq!(observation.verdict, "LOCAL_RECOVERY_CORRUPTED");
    assert_eq!(
        observation.diagnostic,
        Some(DLV::SnapshotForeignStoreIdentity.code())
    );
    safe_cleanup(&root, OWNER).unwrap();
}

// DL-07 (P43): repeated V0 commit attempts are all rejected and the legacy
// head never advances past the fixture generation.
#[test]
fn dl07_generation_monotonic_and_replay_idempotent() {
    let run = "dl07";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl07", run);
    let mut store = LocalFileTransactionStorePrototype::admit(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .unwrap();
    assert_commit_rejected(&mut store, &root, &format!("{run}-a"), &state, "tx-dl07");
    assert_commit_rejected(&mut store, &root, &format!("{run}-b"), &state, "tx-dl07");
    plant_v0(&root, run, &state);
    let observation = static_v0(&root, STORE);
    assert_eq!(observation.generation, Some(1));
    assert_eq!(
        observation.verdict,
        LocalRecoveryVerdict::Committed.as_str()
    );
    safe_cleanup(&root, OWNER).unwrap();
}

// DL-08 (P43): modeled I/O faults can never fire on a retired entry; every
// attempt returns GAV-002 before any file work, regardless of the fault set.
#[test]
fn dl08_deterministic_io_faults_leave_no_partial_commit() {
    let run = "dl08";
    let state = committed_state("p33-dl08", run);
    let faults = [
        LocalDurableFaultPoint::DuringTempWrite,
        LocalDurableFaultPoint::FileSyncFailure,
        LocalDurableFaultPoint::GenerationRenameFailure,
        LocalDurableFaultPoint::PointerWriteFailure,
        LocalDurableFaultPoint::PointerRenameFailure,
        LocalDurableFaultPoint::FinalDirSyncFailure,
    ];
    for fault in faults {
        let fault_root = sandbox_root(&format!("dl08-{fault:?}"));
        let mut store = LocalFileTransactionStorePrototype::admit(
            fault_root.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .unwrap()
        .with_fault(fault);
        let guard = kernel_guard(&fault_root, run);
        let error = store
            .commit_with_kernel_guard(&guard, &state, "tx-dl08")
            .expect_err("retired entry never reaches the fault machinery");
        assert_eq!(
            error.code(),
            GAV::LegacyV0CommitEntryRequiresAuthority.code()
        );
        assert!(
            !fault_root.join("commit.pointer").exists(),
            "fault {fault:?} must not publish a pointer"
        );
        // P46: cleanup shares the writer exclusion domain; release the guard
        // before the owned teardown so the flock is no longer held.
        drop(guard);
        safe_cleanup(&fault_root, OWNER).unwrap();
    }
}

// DL-09 (P43): ACK-loss modeling is moot on a retired V0 entry; the attempt
// fails closed with GAV-002 and leaves no committed state.
#[test]
fn dl09_ack_loss_keeps_the_commit_recoverable() {
    let run = "dl09";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl09", run);
    let mut store = LocalFileTransactionStorePrototype::admit(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .unwrap()
    .with_fault(LocalDurableFaultPoint::AckLoss);
    let guard = kernel_guard(&root, run);
    let error = store
        .commit_with_kernel_guard(&guard, &state, "tx-dl09")
        .expect_err("retired entry cannot lose an ACK it never returns");
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert!(!root.join("commit.pointer").exists());
    // P46: cleanup enters the shared writer exclusion domain; release the
    // guard first rather than expecting a lock-free teardown bypass.
    drop(guard);
    safe_cleanup(&root, OWNER).unwrap();
}

#[test]
fn dl10_foreign_owner_cleanup_rejected() {
    let run = "dl10";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl10", run);
    plant_v0(&root, run, &state);
    let error = safe_cleanup(&root, "foreign-owner").unwrap_err();
    assert_eq!(error.code(), DLV::SandboxOwnerMismatch.code());
    assert!(root.join("commit.pointer").is_file());
    safe_cleanup(&root, OWNER).unwrap();
}

#[test]
fn dl11_snapshot_size_budget_enforced() {
    use af_audit_runtime::durable::MAX_SANDBOX_BYTES;
    const PER_SNAPSHOT_CAP: u64 = 4 * 1024 * 1024;
    const _: () = assert!(PER_SNAPSHOT_CAP < MAX_SANDBOX_BYTES);
    let run = "dl11";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl11", run);
    let receipt = plant_v0(&root, run, &state);
    let snapshot_size = fs::metadata(root.join("generations/gen-1.snap"))
        .unwrap()
        .len();
    assert!(snapshot_size < PER_SNAPSHOT_CAP);
    assert_eq!(receipt.payload_digest_hex.len(), 64);
    safe_cleanup(&root, OWNER).unwrap();
}

// DL-12 (P43): historical V0 data stays TEST_ONLY/LOCAL_PROTOTYPE: the fixture
// mints no production witness, and no commit entry can extend it.
#[test]
fn dl12_durable_store_cannot_mint_production_authority() {
    let run = "dl12";
    let root = sandbox_root(run);
    let state = committed_state("p33-dl12", run);
    let receipt = plant_v0(&root, run, &state);
    assert_eq!(receipt.store_identity, STORE);
    assert!(!receipt.payload_digest_hex.is_empty());
    let mut store = LocalFileTransactionStorePrototype::admit(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    )
    .unwrap();
    let guard = kernel_guard(&root, run);
    let error = store
        .commit_with_kernel_guard(&guard, &state, "tx-dl12")
        .expect_err("legacy V0 data cannot be extended");
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    // P46: the guard must release before cleanup can enter the shared domain.
    drop(guard);
    safe_cleanup(&root, OWNER).unwrap();
}
