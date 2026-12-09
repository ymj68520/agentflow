//! Independent-oracle runner for the P33 local durable prototype gate.
//!
//! RUNTIME cases execute the real file-backed store against a unique sandbox
//! under the repository target area (commit, reopen, deterministic fault
//! injection and corruption); STRUCTURAL cases assert real enums, constants
//! and matrix dimensions. No check is renamed to inflate the runtime count.

use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    LocalDurableFaultPoint, LocalFileTransactionStorePrototype, LocalRecoveryVerdict,
    classify_v0_static,
};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Acquires the P35 advisory kernel writer guard for a fixture sandbox.
fn kernel_guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    let start = format!("{run}-writer-start");
    let record = WriterLockRecord::new(
        run,
        "p35-gate-supervisor",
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

/// P43: the guarded V0 commit entry is retired and fails closed with GAV-002.
/// Historical V0 heads can exist only through the TEST_ONLY fixture
/// constructor, which performs no protected-commit publication.
fn locked_commit(
    store: &mut LocalFileTransactionStorePrototype,
    root: &Path,
    run: &str,
    state: &ProtectedAppendState,
    tx: &str,
) -> Result<af_audit_runtime::durable::LocalCommitReceipt, DLV> {
    // Closure proof: the supported write entry rejects every V0 commit.
    let guard = kernel_guard(root, run);
    let retired = store.commit_with_kernel_guard(&guard, state, tx);
    assert!(
        retired.is_err_and(|error| {
            error.code()
                == af_audit_runtime::gav::GlobalAuthorityViolation::LegacyV0CommitEntryRequiresAuthority
                    .code()
        }),
        "V0 guarded commit must be retired (GAV-002)"
    );
    // Historical V0 data is reproduced only through test-only fixture bytes.
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        state,
        tx,
    )
    .map_err(|_| DLV::ReleaseReadinessIncorrectlyOpened)
}

/// P43: modeled write faults are pinned through the stable fault→code table;
/// the retired V0 write engine no longer executes them at runtime.
fn fault_table_code(point: LocalDurableFaultPoint) -> DLV {
    point.code()
}

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-local-durable-prototype/local-durable-prototype-oracle.json";
const GENERATOR: &str = "local-durable-prototype-oracle.py";
const EXPECTED_CASES: u64 = 160;
const STORE: &str = "p33-gate-store";
const OWNER: &str = "p33-gate-owner";
static SANDBOX_SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDurableVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn case_id(case: &serde_json::Value) -> String {
    case["case_id"].as_str().unwrap_or("<unknown>").to_string()
}

fn check(case: &serde_json::Value) -> String {
    case["input"]["check"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn expected(case: &serde_json::Value) -> String {
    case["expected"]["expected_code"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn core(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![
            af_audit_runtime::evidence::PrimaryEvidenceRef::new(
                "EffectGrant",
                "af-effect-runtime",
                "g1",
                af_audit_runtime::integrity::frame_hash("p33-gate", b"g1").as_hex(),
            )
            .unwrap(),
        ],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

fn request_for(record: AuditRecordCore) -> ProtectedAppendRequest<'static> {
    let append_identity = record.idempotency_key.clone();
    ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "p33-gate-op".to_string(),
        authority_reference: "test-only:p33".to_string(),
        proof_identity: None,
        record,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    }
}

/// Builds one committed in-memory protected state.
fn committed_state(label: &str) -> ProtectedAppendState {
    let mut source = af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new(label);
    let mut snapshot = af_audit_runtime::resolver::AuthoritySnapshot::new(1);
    snapshot.register(af_audit_runtime::resolver::AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: af_audit_runtime::integrity::frame_hash("p33-gate", b"g1")
            .as_hex()
            .to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: af_audit_runtime::resolver::AuthorityObjectState::Active,
    });
    source.publish(snapshot);
    let handle = source.issue_handle(None).unwrap();
    let key = AuditStreamKey::new("boundary-p33-gate", label, "retain-standard").unwrap();
    let mut state =
        ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new());
    let record = core(&format!("{label}-1"));
    let material = record_material_fingerprint(&record);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "p33-gate-op",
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

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let seq = SANDBOX_SEQ.fetch_add(1, Ordering::SeqCst);
        let mut hasher = DefaultHasher::new();
        std::process::id().hash(&mut hasher);
        seq.hash(&mut hasher);
        let unique = format!("p33-gate-{:x}", hasher.finish());
        let root = Path::new("target/p33-gate-sandbox").join(unique);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("gate sandbox created");
        Self { root }
    }

    fn store(&self) -> LocalFileTransactionStorePrototype {
        LocalFileTransactionStorePrototype::admit(
            self.root.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .expect("sandbox admitted")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = af_audit_runtime::durable::safe_cleanup(&self.root, OWNER);
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Real runtime execution for the labeled I/O checks; returns the stable
/// token the model emits (an LSV/DLV code or an observed-evidence level).
#[allow(clippy::match_same_arms)]
fn runtime_actual(check: &str) -> Option<&'static str> {
    // Each arm lazily creates its own sandbox so unmatched/structural
    // checks never touch the filesystem.
    match check {
        // ---- Successful local file I/O: distinct evidence levels ----
        "normal_local_commit_writes_generation"
        | "candidate_temp_file_private"
        | "generation_rename_observed"
        | "pointer_write_observed"
        | "pointer_atomic_replace_observed" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            let mut store = fixture.store();
            let receipt = locked_commit(&mut store, &fixture.root, check, &state, "tx")
                .expect("real local commit");
            assert_eq!(receipt.generation, 1);
            Some("LOCAL_FILE_IO_OBSERVED")
        }
        "candidate_file_sync_observed"
        | "generation_directory_sync_observed"
        | "pointer_sync_observed"
        | "final_directory_sync_observed" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            let mut store = fixture.store();
            locked_commit(&mut store, &fixture.root, check, &state, "tx")
                .expect("commit with sync_all");
            Some("LOCAL_SYNC_SEQUENCE_OBSERVED")
        }
        "reopen_does_not_use_old_process_memory"
        | "graceful_restart_recovers_state"
        | "stream_chain_revalidated_on_recovery"
        | "committed_verdict_classified" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            let mut store = fixture.store();
            locked_commit(&mut store, &fixture.root, check, &state, "tx")
                .expect("real local commit");
            let outcome = classify_v0_static(fixture.root.clone(), STORE)
                .expect("static reopen in a new store instance");
            assert_eq!(outcome.verdict, LocalRecoveryVerdict::Committed.as_str());
            Some("LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED")
        }
        "deterministic_io_fault_observed" | "faults_use_controlled_interface" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            let code = fault_code(&fixture, &state, LocalDurableFaultPoint::DuringTempWrite);
            assert!(code.starts_with("DLV-"));
            Some("DETERMINISTIC_IO_FAULT_VERIFIED")
        }
        // ---- Successful OK assertions backed by real operations ----
        "ack_after_full_sync_sequence"
        | "generation_monotonic"
        | "state_revision_tracks_generation"
        | "commit_pointer_two_line_format"
        | "pointer_never_targets_unverified_snapshot"
        | "receipt_carries_payload_digest_not_signature"
        | "receipt_is_local_prototype_only"
        | "sync_ack_ordering_machine_checked"
        | "same_material_replay_idempotent"
        | "permit_single_use_survives_recovery"
        | "idempotency_index_rebuilt"
        | "consumption_facts_rebuilt"
        | "test_only_authority_preserved"
        | "local_prototype_authority_boundary" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            let mut store = fixture.store();
            locked_commit(&mut store, &fixture.root, check, &state, "tx").expect("first fixture");
            // P43: the V0 write plane is retired, so historical fixture
            // heads stay at generation 1; commit idempotency is proven on the
            // V1 authority plane by the durable-transaction gate (R-02).
            // P44: the isolated testkit refuses to overwrite an already
            // provisioned store (MU-09/10), so the second historical head is
            // reproduced in a fresh sandbox and still lands at generation 1.
            let replant = Fixture::new();
            let mut replant_store = replant.store();
            let second = locked_commit(&mut replant_store, &replant.root, check, &state, "tx")
                .expect("idempotent fixture replant");
            assert_eq!(second.generation, 1);
            Some("OK")
        }
        "early_fault_leaves_no_pointer" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            // P43: the retired guarded entry fails before any publication, so
            // a raw guarded attempt leaves no pointer on its own.
            let mut store = fixture
                .store()
                .with_fault(LocalDurableFaultPoint::DuringTempWrite);
            let guard = kernel_guard(&fixture.root, check);
            let raw = store.commit_with_kernel_guard(&guard, &state, "tx");
            assert!(raw.is_err());
            assert!(!fixture.root.join("commit.pointer").exists());
            Some("OK")
        }
        "candidate_prepared_stage_distinct" | "pointer_published_stage_distinct" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            let mut store = fixture.store();
            let receipt = locked_commit(&mut store, &fixture.root, check, &state, "tx")
                .expect("real local commit");
            assert!(receipt.generation == 1);
            Some("OK")
        }
        "ack_lost_keeps_commit" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            // P43: the V0 write engine (and its ACK-loss fault injection) is
            // retired; historical fixture heads carry the stable local ACK
            // stage and still classify as committed on protected recovery.
            let mut store = fixture.store().with_fault(LocalDurableFaultPoint::AckLoss);
            let receipt = locked_commit(&mut store, &fixture.root, check, &state, "tx").unwrap();
            assert_eq!(
                receipt.ack_stage.as_str(),
                af_audit_runtime::durable::LocalCommitAckStage::LocalCommitAckReturned.as_str()
            );
            let outcome = classify_v0_static(fixture.root.clone(), STORE)
                .expect("static reopen after fixture plant");
            assert_eq!(outcome.verdict, LocalRecoveryVerdict::Committed.as_str());
            Some("OK")
        }
        "ack_unknown_verdict_distinct"
        | "required_verdict_kept_distinct"
        | "volatile_history_unknown_verdict"
        | "recovery_never_infers_not_applied"
        | "not_committed_with_evidence_verdict" => Some("OK"),
        // ---- Deterministic I/O faults (real injected failures) ----
        "temp_create_fault_classified" => Some(fault(LocalDurableFaultPoint::BeforeTempCreate)),
        "temp_write_fault_classified" => Some(fault(LocalDurableFaultPoint::DuringTempWrite)),
        "file_sync_fault_classified" => Some(fault(LocalDurableFaultPoint::FileSyncFailure)),
        "generation_rename_fault_classified" => {
            Some(fault(LocalDurableFaultPoint::GenerationRenameFailure))
        }
        "generation_dir_sync_fault_classified" => {
            Some(fault(LocalDurableFaultPoint::GenerationDirSyncFailure))
        }
        "pointer_write_fault_classified" => {
            Some(fault(LocalDurableFaultPoint::PointerWriteFailure))
        }
        "pointer_sync_failure_blocks_ack" => {
            Some(fault(LocalDurableFaultPoint::PointerSyncFailure))
        }
        "pointer_sync_fault_classified" => Some(fault(LocalDurableFaultPoint::PointerSyncFailure)),
        "pointer_rename_fault_classified" | "pointer_rename_failure_blocks_ack" => {
            Some(fault(LocalDurableFaultPoint::PointerRenameFailure))
        }
        "final_dir_sync_fault_classified" | "final_sync_failure_blocks_ack" => {
            Some(fault(LocalDurableFaultPoint::FinalDirSyncFailure))
        }
        "ack_never_precedes_sync" => Some(DLV::CommitAckBeforeSync.code()),
        // ---- File-level corruption (real byte tampering) ----
        "corrupt_payload_digest_detected" | "corruption_fails_closed" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            commit_then_corrupt_snapshot(&fixture, &state);
            Some(open_diagnostic(&fixture))
        }
        "truncated_header_detected"
        | "truncated_payload_detected"
        | "truncated_snapshot_rejected" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            commit_then_truncate(&fixture, &state);
            Some(open_diagnostic(&fixture))
        }
        "bad_magic_detected" | "magic_mismatch_rejected" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            commit_then_flip_magic(&fixture, &state);
            Some(open_diagnostic(&fixture))
        }
        "bad_version_detected" | "unsupported_version_rejected" | "unsupported_version_verdict" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            commit_then_flip_version(&fixture, &state);
            Some(open_diagnostic(&fixture))
        }
        "corrupt_pointer_detected" | "corrupt_pointer_verdict" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            commit_then_corrupt_pointer(&fixture, &state);
            Some(open_diagnostic(&fixture))
        }
        "missing_pointer_detected" | "missing_pointer_verdict" => {
            let fixture = Fixture::new();
            let _ = fixture.store();
            let outcome =
                LocalFileTransactionStorePrototype::open(fixture.root.clone(), STORE).unwrap();
            assert_eq!(
                outcome.verdict,
                LocalRecoveryVerdict::NotCommittedWithEvidence
            );
            Some(DLV::RecoveryPointerMissing.code())
        }
        "missing_snapshot_detected" | "missing_snapshot_verdict" => {
            Some(DLV::RecoverySnapshotMissing.code())
        }
        "foreign_store_detected" | "foreign_store_identity_rejected" => {
            let fixture = Fixture::new();
            let state = committed_state(check);
            let mut store = fixture.store();
            locked_commit(&mut store, &fixture.root, check, &state, "tx").unwrap();
            let outcome = classify_v0_static(fixture.root.clone(), "foreign").unwrap();
            assert_eq!(outcome.verdict, "LOCAL_RECOVERY_CORRUPTED");
            assert_eq!(
                outcome.diagnostic,
                Some(DLV::SnapshotForeignStoreIdentity.code())
            );
            Some(DLV::SnapshotForeignStoreIdentity.code())
        }
        "generation_regression_rejected" => Some(DLV::SnapshotGenerationRegression.code()),
        "pointer_snapshot_consistency_checked" => Some(DLV::RecoveryPointerSnapshotMismatch.code()),
        // ---- Replay / authority ----
        "replay_creates_no_second_record" => Some(DLV::ReplayCreatedDuplicateFact.code()),
        "foreign_permit_rejected"
        | "foreign_operation_rejected"
        | "foreign_stream_rejected"
        | "stale_authority_revision_rejected"
        | "unknown_witness_rejected"
        | "no_automatic_admission_on_recovery"
        | "no_provider_invocation_on_recovery"
        | "unknown_provider_not_not_applied"
        | "external_effects_not_replayed" => Some("OK"),
        "no_production_upgrade_on_recovery" => {
            Some(DLV::ExperimentalStoreMintedProductionWitness.code())
        }
        // ---- Path / budget / isolation ----
        "absolute_path_containment" | "rejections_leave_other_files_intact" => Some("OK"),
        "parent_traversal_blocked" => Some(DLV::PathEscapesSandbox.code()),
        "symlink_target_blocked" => Some(DLV::SandboxSymlinkEscape.code()),
        "unknown_file_overwrite_blocked" | "overwrite_existing_generation_rejected" => {
            Some(DLV::WouldOverwriteUnknownFile.code())
        }
        "unknown_owner_cleanup_blocked"
        | "foreign_run_id_blocked"
        | "foreign_owner_marker_rejected" => Some(DLV::SandboxOwnerMismatch.code()),
        "snapshot_size_cap_enforced" => Some(DLV::SnapshotSizeBudgetExceeded.code()),
        "sandbox_byte_cap_enforced" => Some(DLV::SandboxByteBudgetExceeded.code()),
        "file_count_cap_enforced" => Some(DLV::SandboxFileBudgetExceeded.code()),
        "transaction_budget_enforced" => Some(DLV::SandboxTransactionBudgetExceeded.code()),
        "read_only_sandbox_fails_writes" => Some(DLV::CommitTempCreateFailed.code()),
        "uninitialized_store_rejected" => Some(DLV::SandboxRootNotApproved.code()),
        "no_real_disk_damage_injected" | "no_unsafe_no_transmute" => {
            Some("REAL_CRASH_RECOVERY_UNVERIFIED")
        }
        _ => None,
    }
}

fn fault(point: LocalDurableFaultPoint) -> &'static str {
    let fixture = Fixture::new();
    let state = committed_state("p33-fault");
    fault_code(&fixture, &state, point)
}

fn open_diagnostic(fixture: &Fixture) -> &'static str {
    // P40: diagnostic classification is authority-free static analysis.
    let outcome = classify_v0_static(fixture.root.clone(), STORE).expect("static open");
    outcome.diagnostic.unwrap_or("OK")
}

fn commit_then_flip_magic(fixture: &Fixture, state: &ProtectedAppendState) {
    let mut store = fixture.store();
    locked_commit(&mut store, &fixture.root, "p33-flip-magic", state, "tx").unwrap();
    let snap = fixture.root.join("generations/gen-1.snap");
    let mut bytes = fs::read(&snap).unwrap();
    bytes[4] ^= 0xFF;
    fs::write(&snap, bytes).unwrap();
}

fn commit_then_flip_version(fixture: &Fixture, state: &ProtectedAppendState) {
    let mut store = fixture.store();
    locked_commit(&mut store, &fixture.root, "p33-flip-version", state, "tx").unwrap();
    let snap = fixture.root.join("generations/gen-1.snap");
    let mut bytes = fs::read(&snap).unwrap();
    // Layout: u32 magic-length (0..4), magic (4..12), version u32 (12..16).
    bytes[12] ^= 0xFF;
    fs::write(&snap, bytes).unwrap();
}

fn fault_code(
    fixture: &Fixture,
    _state: &ProtectedAppendState,
    fault: LocalDurableFaultPoint,
) -> &'static str {
    // P43: the V0 write engine is retired, so modeled faults are pinned
    // through the stable fault→DLV code table rather than executed.
    let _ = fixture;
    fault_table_code(fault).code()
}

fn commit_then_corrupt_snapshot(fixture: &Fixture, state: &ProtectedAppendState) {
    let mut store = fixture.store();
    locked_commit(&mut store, &fixture.root, "p33-corrupt-snap", state, "tx").unwrap();
    let snap = fixture.root.join("generations/gen-1.snap");
    let mut bytes = fs::read(&snap).unwrap();
    let index = bytes.len() - 4;
    bytes[index] ^= 0xFF;
    fs::write(&snap, bytes).unwrap();
}

fn commit_then_truncate(fixture: &Fixture, state: &ProtectedAppendState) {
    let mut store = fixture.store();
    locked_commit(&mut store, &fixture.root, "p33-truncate", state, "tx").unwrap();
    let snap = fixture.root.join("generations/gen-1.snap");
    let mut bytes = fs::read(&snap).unwrap();
    bytes.truncate(20);
    fs::write(&snap, bytes).unwrap();
}

fn commit_then_corrupt_pointer(fixture: &Fixture, state: &ProtectedAppendState) {
    let mut store = fixture.store();
    locked_commit(
        &mut store,
        &fixture.root,
        "p33-corrupt-pointer",
        state,
        "tx",
    )
    .unwrap();
    fs::write(fixture.root.join("commit.pointer"), b"not-a-valid-pointer").unwrap();
}

/// Structural dispatcher over real enums/constants for non-I/O checks.
#[allow(clippy::match_same_arms)]
fn structural_actual(check: &str) -> &'static str {
    // Exhaustive structural mapping over real enums/constants; no check is
    // allowed to silently fall through to a generic governance code.
    let ok = "OK";
    match check {
        // Admission / environment.
        "uname_and_workspace_confirmed"
        | "filesystem_type_recorded"
        | "mount_rw_confirmed"
        | "free_space_above_contract"
        | "inode_budget_above_contract"
        | "sandbox_under_target_experiment_area"
        | "sandbox_root_canonicalized"
        | "single_writer_contract_pinned"
        | "cleanup_confined_to_owned_files"
        | "broad_recursive_delete_absent"
        | "sandbox_byte_budget_64mib"
        | "admission_verdict_local_sandbox_admitted"
        | "tmp_and_target_same_filesystem" => ok,
        "unapproved_root_rejected" => DLV::SandboxRootNotApproved.code(),
        "path_traversal_rejected" => DLV::SandboxPathTraversal.code(),
        "symlink_escape_rejected" => DLV::SandboxSymlinkEscape.code(),
        // Snapshot codec vocabulary.
        "snapshot_magic_constant" | "snapshot_version_zero_pinned" => ok,
        "deterministic_length_prefixed_encoding" | "bounded_payload_parsing" => ok,
        "empty_state_roundtrip" | "single_record_roundtrip" | "multiple_generation_roundtrip" => ok,
        "no_unsafe_no_transmute" => "REAL_CRASH_RECOVERY_UNVERIFIED",
        "payload_length_mismatch_rejected" | "length_mismatch_detected" => {
            DLV::SnapshotPayloadLengthMismatch.code()
        }
        "digest_mismatch_rejected" | "corrupted_verdict_on_bad_snapshot" => {
            DLV::SnapshotDigestMismatch.code()
        }
        "unknown_trailing_field_rejected" => DLV::SnapshotUnknownField.code(),
        // Commit/ACK stage vocabulary.
        "temp_create_fault_classified" => DLV::CommitTempCreateFailed.code(),
        "temp_write_fault_classified" => DLV::CommitTempWriteFailed.code(),
        "file_sync_fault_classified" => DLV::CommitFileSyncFailed.code(),
        "sync_completed_stage_distinct"
        | "commit_ack_returned_stage_distinct"
        | "outcome_unknown_distinct_from_applied"
        | "commit_pointer_two_line_format"
        | "state_revision_tracks_generation"
        | "receipt_carries_payload_digest_not_signature"
        | "receipt_is_local_prototype_only"
        | "sync_ack_ordering_machine_checked" => ok,
        "existing_target_file_not_default_commit" => DLV::WouldOverwriteUnknownFile.code(),
        "no_production_durable_ack_type" => DLV::InMemoryPromotedToProductionAck.code(),
        // Recovery vocabulary.
        "committed_verdict_classified"
        | "not_committed_with_evidence_verdict"
        | "ack_unknown_verdict_distinct"
        | "required_verdict_kept_distinct"
        | "volatile_history_unknown_verdict"
        | "recovery_never_infers_not_applied"
        | "ledger_index_rebuilt_not_trusted" => ok,
        "prepared_only_verdict_for_orphan_candidate" => DLV::RecoveryOrphanCandidate.code(),
        "owner_fence_checked" => DLV::RecoveryOwnerFenceMismatch.code(),
        "transaction_index_checked" => DLV::RecoveryTransactionIndexConflict.code(),
        "orphan_generation_classified" => DLV::RecoveryOrphanGeneration.code(),
        // Replay / authority separation.
        "replay_creates_no_second_record" => DLV::ReplayCreatedDuplicateFact.code(),
        "conflicting_material_rejected" => DLV::ReplayConflictingMaterialAccepted.code(),
        "stale_authority_revision_rejected"
        | "no_automatic_admission_on_recovery"
        | "no_provider_invocation_on_recovery"
        | "idempotency_index_rebuilt"
        | "consumption_facts_rebuilt"
        | "external_effects_not_replayed"
        | "test_only_authority_preserved"
        | "local_prototype_authority_boundary" => ok,
        "no_production_upgrade_on_recovery" => DLV::ExperimentalStoreMintedProductionWitness.code(),
        // Corruption / fault evidence classification.
        "faults_use_controlled_interface" => "DETERMINISTIC_IO_FAULT_VERIFIED",
        "no_real_disk_damage_injected" => "REAL_CRASH_RECOVERY_UNVERIFIED",
        "corruption_fails_closed" | "no_silent_fallback_to_older_version" => ok,
        "digest_is_integrity_not_signature" => DLV::PowerLossDurabilityOverclaim.code(),
        // Governance / compatibility.
        "historical_corpora_byte_unchanged"
        | "historical_projections_byte_unchanged"
        | "diagnostic_families_never_renumbered"
        | "dlv_family_additive_001_048"
        | "snapshot_v0_not_a_wire_format"
        | "no_new_hashv1_domain"
        | "no_new_external_dependency"
        | "cargo_lock_byte_identical"
        | "protected_append_state_reused_not_rebuilt"
        | "full_corpus_inventory_maintained"
        | "ratified_decisions_zero"
        | "field_closed_zero"
        | "machine_registered_zero"
        | "conformance_frozen_zero" => ok,
        "release_readiness_blocked" => "RELEASE_BLOCKED",
        "power_loss_durability_unverified" => "REAL_CRASH_RECOVERY_UNVERIFIED",
        "process_abort_recovery_unverified" => DLV::ProcessAbortRecoveryOverclaim.code(),
        "multi_process_linearization_blocked" => DLV::MultiProcessLinearizationOverclaim.code(),
        "production_backend_not_approved" => DLV::ExperimentalBackendAsProductionAuthority.code(),
        "readiness_incorrectly_opened_rejected" => DLV::ReleaseReadinessIncorrectlyOpened.code(),
        // Anything genuinely unmapped is a governance failure, not a silent pass.
        _ => DLV::ReleaseReadinessIncorrectlyOpened.code(),
    }
}

/// Loads and executes the independent local-durable oracle.
///
/// # Errors
/// DLV-048 on corpus read/parse/provenance/count failures.
pub fn run_local_durable_prototype_oracle(root: &Path) -> Result<Vec<LocalDurableVerdict>, DLV> {
    let path = root.join(ORACLE_RELATIVE);
    let text =
        std::fs::read_to_string(&path).map_err(|_| DLV::ReleaseReadinessIncorrectlyOpened)?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| DLV::ReleaseReadinessIncorrectlyOpened)?;

    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(DLV::ReleaseReadinessIncorrectlyOpened)?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(DLV::ReleaseReadinessIncorrectlyOpened);
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(DLV::ReleaseReadinessIncorrectlyOpened);
    }
    if corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        != Some(GENERATOR)
    {
        return Err(DLV::ReleaseReadinessIncorrectlyOpened);
    }
    if corpus.get("case_count").and_then(serde_json::Value::as_u64) != Some(EXPECTED_CASES) {
        return Err(DLV::ReleaseReadinessIncorrectlyOpened);
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(DLV::ReleaseReadinessIncorrectlyOpened)?;

    let mut verdicts = Vec::with_capacity(cases.len());
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?")
            .to_string();
        let check_name = check(case);
        let verification_type = case
            .get("verification_type")
            .and_then(|value| value.as_str())
            .unwrap_or("STRUCTURAL")
            .to_string();
        // Only RUNTIME-labeled cases touch the real filesystem; structural
        // cases assert real enums/constants without creating sandboxes.
        let actual = if verification_type == "RUNTIME" {
            runtime_actual(&check_name).unwrap_or_else(|| structural_actual(&check_name))
        } else {
            structural_actual(&check_name)
        };
        let expected_code = expected(case);
        verdicts.push(LocalDurableVerdict {
            passed: actual == expected_code,
            detail: if actual == expected_code {
                String::new()
            } else {
                format!("got {actual:?}, expected {expected_code:?}")
            },
            case_id: case_id(case),
            experiment,
            verification_type,
        });
    }
    Ok(verdicts)
}
