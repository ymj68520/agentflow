//! Shared helpers for P40 release bootstrap entry closure tests.
//!
//! Every test performs real, sandbox-confined file I/O under
//! `target/p40-entry-closure/<run-id>/`. The legacy `open` symbols are
//! exercised only to prove their P40 fail-closed behaviour; every successful
//! current-head recovery goes through a guarded protected session.

#![allow(dead_code)]

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, DurableRecoveryVerdict, DurableTransactionRecoveryOutcome,
    LocalDurableTransactionStore, VerifiedLocalBootstrapSession, VerifiedLocalStoreAuthority,
    classify_v0_static, resolve_local_store_authority,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BASE: &str = "target/p40-entry-closure";
pub const STORE: &str = "p40-store";
pub const OWNER: &str = "p40-owner";
pub const SUPERVISOR: &str = "p40-supervisor";

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Fresh canonicalized sandbox initialized to the empty-store shape.
pub fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(BASE).join(format!("{run_id}-{}", SEQ.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("generations")).expect("gen dir");
    fs::create_dir_all(root.join("tmp")).expect("tmp dir");
    fs::write(root.join("p33.owner"), OWNER).expect("owner marker");
    fs::canonicalize(root).expect("canonical sandbox")
}

pub fn empty_state(label: &str) -> ProtectedAppendState {
    let key =
        AuditStreamKey::new("boundary-p40", label, "retain-standard").expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

pub fn writer_record(run: &str) -> WriterLockRecord {
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        &format!("{run}-start"),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer record")
}

pub fn writer_guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    LocalKernelWriterGuard::acquire(root, writer_record(run)).expect("writer guard")
}

pub fn reader_record(scope: &str) -> ReaderLockRecord {
    ReaderLockRecord::new(
        STORE,
        OWNER,
        &format!("p40-run-{}", std::process::id()),
        scope,
        std::process::id(),
    )
    .expect("valid reader record")
}

/// Fresh legacy V1 store handle (P43: no genesis authority; the public commit
/// entry is retired to GAV-001; retained for negative/legacy fixtures).
pub fn admit_v1(root: &Path) -> LocalDurableTransactionStore {
    LocalDurableTransactionStore::admit(root.to_path_buf(), STORE.to_string(), OWNER.to_string(), 1)
        .expect("v1 admit")
}

/// Deterministic, pid-free genesis request shared by every p40 fixture.
pub fn genesis_request() -> GenesisRequest {
    GenesisRequest {
        store_namespace: "p40-namespace-fixture".to_string(),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: "p40-fixture".to_string(),
        initial_epoch: 1,
        canonical_material: "p40-fixture|empty-genesis-state".to_string(),
    }
}

/// Publishes a real genesis into `root` through the P41 admission gate.
pub fn initialize_genesis(root: &Path) {
    let record = WriterLockRecord::new(
        "p40-genesis-fixture",
        SUPERVISOR,
        STORE,
        OWNER,
        "p40-genesis-fixture-start",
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

/// A genesis-verified V1 store recovered through the protected bootstrap.
pub fn genesis_store(root: &Path) -> LocalDurableTransactionStore {
    initialize_genesis(root);
    protected_v1_outcome(root)
        .store
        .expect("protected bootstrap returns the genesis store handle")
}

/// Commit `count` distinct V1 transactions under the sealed store authority.
pub fn commit_v1(store: &mut LocalDurableTransactionStore, root: &Path, run: &str, count: u64) {
    for index in 1..=count {
        let state = empty_state(&format!("{run}-m{index}"));
        let guard = writer_guard(root, &format!("{run}-g{index}"));
        store
            .commit_with_local_store_authority(
                &authority(root),
                &guard,
                &state,
                &format!("tx-{run}-{index}"),
                None,
                1,
            )
            .expect("v1 authorized commit");
    }
}

/// Plants one historical V0 head through the P43 TEST_ONLY fixture
/// constructor (no commit entry; read-only legacy data that can never gain
/// write qualification).
pub fn plant_v0_head(root: &Path, run: &str) {
    let state = empty_state(&format!("{run}-v0"));
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        &state,
        &format!("tx-{run}-v0"),
    )
    .expect("historical v0 fixture planted");
}

/// Authoritative protected V1 recovery returning the full outcome shape.
pub fn protected_v1_outcome(root: &Path) -> DurableTransactionRecoveryOutcome {
    let mut session = VerifiedLocalBootstrapSession::open(
        root,
        reader_record("p40-protected-v1"),
        BootstrapLockMode::CooperativeExisting,
    )
    .expect("protected session");
    let observation = session.bootstrap_current().expect("protected bootstrap");
    let verdict = match observation.version() {
        af_audit_runtime::durable::BootstrapVersion::V1 => DurableRecoveryVerdict::CommittedV1,
        af_audit_runtime::durable::BootstrapVersion::V0 => {
            DurableRecoveryVerdict::LegacyV0WithoutIndex
        }
    };
    DurableTransactionRecoveryOutcome {
        verdict,
        generation: observation.generation(),
        state_revision: observation.state_revision(),
        store: observation.into_store_handle(),
        state: None,
    }
}

/// Authority-free V0 static classification helper.
pub fn static_v0(root: &Path) -> af_audit_runtime::durable::LegacyStaticObservation {
    classify_v0_static(root, STORE).expect("static v0 classification")
}
