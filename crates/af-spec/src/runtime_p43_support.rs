//! P43 shared genesis-authority fixtures for embedded oracles.
//!
//! Every embedded oracle runs the real runtime inside unique gate sandboxes.
//! P43 requires protected writes to flow through a sealed
//! [`VerifiedLocalStoreAuthority`]; these helpers give each gate a
//! deterministic, pid-free genesis request and a genesis-verified V1 handle
//! without duplicating the admission sequence in every oracle module.

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, LocalDurableTransactionStore, VerifiedLocalBootstrapSession,
    VerifiedLocalStoreAuthority, resolve_local_store_authority,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use std::path::Path;

/// A deterministic genesis request bound to the gate's store/owner labels.
#[must_use]
pub fn genesis_request(store: &str, owner: &str, namespace: &str, run: &str) -> GenesisRequest {
    GenesisRequest {
        store_namespace: namespace.to_string(),
        store_identity: store.to_string(),
        owner_identity: owner.to_string(),
        test_run_id: run.to_string(),
        initial_epoch: 1,
        canonical_material: format!("{namespace}|empty-genesis-state"),
    }
}

/// Publishes a real genesis publication into `dir`.
pub fn initialize_genesis(dir: &Path, request: &GenesisRequest, supervisor: &str) {
    let record = WriterLockRecord::new(
        &format!("{}-genesis", request.test_run_id),
        supervisor,
        &request.store_identity,
        &request.owner_identity,
        &format!("{}-genesis-start", request.test_run_id),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid genesis writer record");
    let admission = admit_fresh_genesis(dir, request, record).expect("fresh genesis admission");
    admission
        .publish(None)
        .expect("genesis publication succeeds");
}

/// Resolves the sealed authority for a genesis-verified sandbox.
#[must_use]
pub fn authority(dir: &Path, request: &GenesisRequest) -> VerifiedLocalStoreAuthority {
    resolve_local_store_authority(dir, request).expect("verified store authority")
}

/// Initializes a genesis publication and reopens a writable V1 handle through
/// the protected bootstrap, mirroring the integration-test `genesis_store`.
#[must_use]
pub fn genesis_store(
    dir: &Path,
    request: &GenesisRequest,
    supervisor: &str,
) -> LocalDurableTransactionStore {
    initialize_genesis(dir, request, supervisor);
    reopen_store(dir, &request.store_identity, &request.owner_identity)
}

/// Protected-bootstrap V1 handle used by gates that already published genesis.
#[must_use]
pub fn reopen_store(
    dir: &Path,
    store_identity: &str,
    owner_identity: &str,
) -> LocalDurableTransactionStore {
    let pid = std::process::id();
    let record = ReaderLockRecord::new(
        store_identity,
        owner_identity,
        &format!("p43-gate-run-{pid}"),
        &format!("p43-gate-scope-{pid}"),
        pid,
    )
    .expect("valid reader record");
    let mut session =
        VerifiedLocalBootstrapSession::open(dir, record, BootstrapLockMode::CooperativeExisting)
            .expect("protected session opens");
    let observation = session
        .bootstrap_v1()
        .expect("protected V1 bootstrap recovers the head");
    observation
        .into_store_handle()
        .expect("committed V1 head yields a store handle")
}

/// Deterministic kernel-writer record for gates that need to hold the same
/// exclusion domain a committer uses.
#[must_use]
pub fn writer_record(run: &str, supervisor: &str, store: &str, owner: &str) -> WriterLockRecord {
    WriterLockRecord::new(
        run,
        supervisor,
        store,
        owner,
        &format!("{run}-start"),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid gate writer record")
}

/// An empty protected business state with a gate-boundary label.
#[must_use]
pub fn business_state(
    label: &str,
) -> af_audit_runtime::protected_transaction::ProtectedAppendState {
    use af_audit_runtime::consumption::PermitConsumptionLedger;
    use af_audit_runtime::protected_transaction::ProtectedAppendState;
    use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
    let key = AuditStreamKey::new("boundary-p46-gate", label, "retain-standard")
        .expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}
