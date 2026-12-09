//! Shared helpers for P37 history retention / reclamation tests.
//!
//! Every test gets a fresh sandbox under the gitignored `target/` tree. Real
//! file I/O — including real generation removal and reopen — stays confined to
//! that sandbox. Maintenance, capacity and rollback handles are constructed
//! through the same public surface a restarted writer would use.

#![allow(dead_code)]

use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, BootstrapVersion, DurableRecoveryVerdict, DurableTransactionRecoveryOutcome,
    LocalDurableTransactionStore, LocalHistoryMaintenance, VerifiedLocalBootstrapSession,
    VerifiedLocalStoreAuthority, classify_v1_static, resolve_local_store_authority,
};
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::integrity::frame_hash;
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BASE: &str = "target/p37-history";
pub const STORE: &str = "p37-store";
pub const OWNER: &str = "p37-owner";
pub const SUPERVISOR: &str = "p37-supervisor";

static READER_SEQ: AtomicU64 = AtomicU64::new(0);

/// Fresh canonicalized sandbox for one test run.
pub fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("p37 sandbox created");
    fs::canonicalize(&root).expect("canonical p37 sandbox")
}

/// Empty protected state; distinct labels yield distinct material digests.
pub fn empty_state(label: &str) -> ProtectedAppendState {
    let key =
        AuditStreamKey::new("boundary-p37", label, "retain-standard").expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// Kernel writer guard over one sandbox, carrying the supplied fence.
pub fn guard(root: &Path, run_id: &str, fence: u64) -> LocalKernelWriterGuard {
    let start = format!("{run_id}-start");
    let record = WriterLockRecord::new(
        run_id,
        SUPERVISOR,
        STORE,
        OWNER,
        &start,
        LocalWriterEpoch::from_u64(fence),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer lock record");
    LocalKernelWriterGuard::acquire(root, record).expect("kernel guard acquired")
}

/// Fresh legacy V1 store handle (P43: no genesis authority; its public commit
/// entry fails closed with GAV-001; retained for negative/legacy fixtures).
pub fn admit(root: &Path) -> LocalDurableTransactionStore {
    LocalDurableTransactionStore::admit(root.to_path_buf(), STORE.to_string(), OWNER.to_string(), 1)
        .expect("v1 store admitted")
}

/// Deterministic, pid-free genesis request shared by every p37 fixture.
pub fn genesis_request() -> GenesisRequest {
    GenesisRequest {
        store_namespace: "p37-namespace-fixture".to_string(),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: "p37-fixture".to_string(),
        initial_epoch: 1,
        canonical_material: "p37-fixture|empty-genesis-state".to_string(),
    }
}

/// Publishes a real genesis into `root` through the P41 admission gate.
pub fn initialize_genesis(root: &Path) {
    let record = WriterLockRecord::new(
        "p37-genesis-fixture",
        SUPERVISOR,
        STORE,
        OWNER,
        "p37-genesis-fixture-start",
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid genesis writer record");
    let admission =
        admit_fresh_genesis(root, &genesis_request(), record).expect("fresh genesis admission");
    admission
        .publish(None)
        .expect("genesis publication succeeds");
}

/// Sealed store authority resolved from the fixture genesis.
pub fn authority(root: &Path) -> VerifiedLocalStoreAuthority {
    resolve_local_store_authority(root, &genesis_request()).expect("verified store authority")
}

/// A genesis-verified V1 store ready for authorized business commits.
pub fn genesis_store(root: &Path) -> LocalDurableTransactionStore {
    initialize_genesis(root);
    open_v1(root)
        .store
        .expect("protected bootstrap returns the genesis store handle")
}

/// Validated reader record for one bootstrap scope (P40 migration helper).
pub fn reader_record(scope: &str) -> ReaderLockRecord {
    let seq = READER_SEQ.fetch_add(1, Ordering::Relaxed);
    ReaderLockRecord::new(
        STORE,
        OWNER,
        &format!("p37-run-{}-{seq}", std::process::id()),
        scope,
        std::process::id(),
    )
    .expect("valid reader record")
}

/// Recovery of a committed V1 sandbox through the P40 protected bootstrap:
/// a shared reader guard is acquired before the pointer/generation/snapshot
/// are read. A pointer-less sandbox still returns the observational
/// empty/prepared outcome; it never yields a head or handle without a guard.
pub fn open_v1(root: &Path) -> DurableTransactionRecoveryOutcome {
    if !root.join("commit.pointer").exists() {
        let observation = classify_v1_static(root, STORE).expect("static empty classification");
        let verdict = if observation.verdict == "DURABLE_PREPARED_ONLY" {
            DurableRecoveryVerdict::PreparedOnly
        } else {
            DurableRecoveryVerdict::NotCommittedWithEvidence
        };
        return DurableTransactionRecoveryOutcome {
            verdict,
            generation: None,
            state_revision: None,
            store: None,
            state: None,
        };
    }
    let mut session = VerifiedLocalBootstrapSession::open(
        root,
        reader_record("p37-open-v1"),
        BootstrapLockMode::CooperativeExisting,
    )
    .expect("protected session opens");
    let observation = session
        .bootstrap_current()
        .expect("protected bootstrap recovers the committed head");
    let verdict = match observation.version() {
        BootstrapVersion::V1 => DurableRecoveryVerdict::CommittedV1,
        BootstrapVersion::V0 => DurableRecoveryVerdict::LegacyV0WithoutIndex,
    };
    let state = observation.state().cloned();
    let generation = observation.generation();
    let state_revision = observation.state_revision();
    let store = observation.into_store_handle();
    DurableTransactionRecoveryOutcome {
        verdict,
        generation,
        state_revision,
        store,
        state,
    }
}

/// Maintenance engine admitted against an existing sandbox.
pub fn maintenance(root: &Path) -> LocalHistoryMaintenance {
    LocalHistoryMaintenance::admit(root.to_path_buf(), STORE.to_string(), OWNER.to_string())
        .expect("maintenance admitted")
}

/// Generation currently named by the authoritative pointer.
pub fn pointer_generation(root: &Path) -> Option<u64> {
    let text = fs::read_to_string(root.join("commit.pointer")).ok()?;
    text.lines().nth(1).and_then(|value| value.parse().ok())
}

/// Whether a generation file still exists on disk.
pub fn generation_exists(root: &Path, generation: u64) -> bool {
    root.join("generations")
        .join(format!("gen-{generation}.snap"))
        .is_file()
}

/// Commits `count` distinct transactions, each a new generation. Returns the
/// resulting head generation and the ordered transaction identities.
pub fn commit_distinct(
    store: &mut LocalDurableTransactionStore,
    root: &Path,
    run_id: &str,
    count: u64,
) -> (u64, Vec<String>) {
    let mut identities = Vec::new();
    for index in 1..=count {
        let expected = store.generation() + 1;
        let tx = format!("tx-{run_id}-{index}");
        let state = empty_state(&format!("{run_id}-material-{index}"));
        let g = guard(root, &format!("{run_id}-g{index}"), 1);
        let receipt = store
            .commit_with_local_store_authority(&authority(root), &g, &state, &tx, None, 1)
            .expect("distinct commit succeeds");
        assert_eq!(receipt.generation, expected);
        identities.push(tx);
    }
    (store.generation(), identities)
}

/// One protected state carrying a record whose evidence reference contains
/// `extra_bytes` payload, so snapshot size tests approach the 4 MiB budget.
pub fn large_state(run_id: &str, extra_bytes: usize) -> ProtectedAppendState {
    let mut source = af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new(run_id);
    source.publish(crate_common_snapshot());
    let handle = source.issue_handle(None).unwrap();
    let key =
        AuditStreamKey::new("boundary-p37", run_id, "retain-standard").expect("valid stream key");
    let mut state =
        ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new());
    // The idempotency key has no length cap and is persisted verbatim in the
    // stored record, so padding it drives the encoded snapshot toward the
    // 4 MiB budget without forging evidence inventory rows.
    let padding = "k".repeat(extra_bytes);
    let ref_hex = frame_hash("p37-ref", b"g1").as_hex().to_string();
    let record = AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![
            PrimaryEvidenceRef::new("EffectGrant", "af-effect-runtime", "g1", &ref_hex)
                .expect("valid evidence ref"),
        ],
        narrative_category: "backfill".to_string(),
        idempotency_key: format!("{run_id}-large-{padding}"),
    };
    let append_identity = record.idempotency_key.clone();
    let material = record_material_fingerprint(&record);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::RepairBackfill,
        "p37-op",
        "test-only:p37",
        &state.stream().key().identity_material(),
        source.current_revision().raw(),
        &material,
        &handle,
    );
    let identity = state.stream().key().identity_material();
    let context =
        ProtectedOperationContext::for_test_model(&source, &handle, &identity, None, None).unwrap();
    let request = ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "p37-op".to_string(),
        authority_reference: "test-only:p37".to_string(),
        proof_identity: None,
        record,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    };
    state
        .commit("p37-writer", &request, &context, &permit, None)
        .expect("large protected state commits");
    state
}

/// Minimal authority snapshot reused by large-state tests (same shape as the
/// P33 harness common module, kept local to avoid cross-test module paths).
fn crate_common_snapshot() -> af_audit_runtime::resolver::AuthoritySnapshot {
    use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: frame_hash("p21-ref", b"g1").as_hex().to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    });
    snapshot
}
