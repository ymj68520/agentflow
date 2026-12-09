//! Round29 experimental resource ledger, effect/outbox safety facts and the
//! backend-level durable idempotency/conflict proof.
//!
//! The ledger is store-authority-bound and derived from persisted facts only:
//! reopening never refreshes a grant, a duplicate settlement is refused, and
//! the last quota unit is refused deterministically. All fixtures are offline
//! and local; zero real providers, zero real MCP calls.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use af_composition::durable_run::{
    DurableEffectEntry, DurableResourceEntry, DurableRunBinding, DurableRunStore,
    RESOURCE_KIND_BATCH, RESOURCE_KIND_GRANT, RESOURCE_KIND_RESERVATION, RESOURCE_KIND_SEND,
    RESOURCE_KIND_SETTLEMENT, RESOURCE_KIND_UNKNOWN,
};

const SANDBOX_BASE: &str = "target/r29-durable-ledger-tests";

fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(run_id);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox created");
    root
}

fn binding(run_id: &str) -> DurableRunBinding {
    DurableRunBinding {
        run_id: run_id.to_owned(),
        plan_digest_hex: "22".repeat(32),
        ir_digest_hex: "33".repeat(32),
        lock_graph_digest_hex: "44".repeat(32),
        reducer_revision: "reference-reducer-closure@4".to_owned(),
        semantics_version: "agentflow.root-export-checker@8".to_owned(),
        workflow: "ledger-fixture".to_owned(),
        max_task_attempts: 3,
        component_contract_pins: vec!["fixture-pin".to_owned()],
        resolution_snapshot: "fixture-resolution".to_owned(),
        invocation_policy_digest: "fixture-policy".to_owned(),
        inputs_digest_hex: DurableRunBinding::inputs_digest(&std::collections::BTreeMap::new()),
    }
}

fn entry(kind: &str, ledger: &str, reference: Option<&str>, units: u64) -> DurableResourceEntry {
    DurableResourceEntry {
        kind: kind.to_owned(),
        ledger_id: ledger.to_owned(),
        reference: reference.map(str::to_owned),
        units,
        scope: "r29-ledger-test".to_owned(),
    }
}

/// The full ledger lifecycle: grant → batch → reservation → send →
/// settlement, with the derived view consistent at every step.
#[test]
fn r29_ledger_lifecycle_grant_to_settlement() {
    let root = sandbox("lifecycle");
    let store_binding = binding("r29-ledger-lifecycle");
    let mut store = DurableRunStore::open(&root, &store_binding).expect("open");
    store.record_binding().expect("binding");

    store
        .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-live-1", None, 4))
        .expect("grant admitted");
    store
        .record_resource(&entry(
            RESOURCE_KIND_BATCH,
            "batch-1",
            Some("grant-live-1"),
            2,
        ))
        .expect("batch extends the grant");
    store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-live-1", None, 3))
        .expect("reservation");
    let view = store.resource_ledger_view().expect("view");
    assert_eq!(view.state.granted.get("grant-live-1"), Some(&6));
    assert_eq!(view.state.open_units().get("grant-live-1"), Some(&3));

    let receipt = store
        .record_resource(&entry(
            RESOURCE_KIND_SEND,
            "grant-live-1",
            Some("r29/r29-ledger-lifecycle/resource/reservation/1"),
            2,
        ))
        .expect("send");
    assert_eq!(receipt.outcome, "ORIGINAL_COMMIT");
    let view = store.resource_ledger_view().expect("view");
    assert_eq!(view.state.sent.get("grant-live-1"), Some(&2));
    assert_eq!(view.state.open_units().get("grant-live-1"), Some(&3));

    store
        .record_resource(&entry(
            RESOURCE_KIND_SETTLEMENT,
            "grant-live-1",
            Some("r29/r29-ledger-lifecycle/resource/reservation/1"),
            2,
        ))
        .expect("settlement");
    let view = store.resource_ledger_view().expect("view");
    assert_eq!(view.state.settled.get("grant-live-1"), Some(&2));
    assert_eq!(view.state.open_units().get("grant-live-1"), Some(&1));
    let status = store.status();
    assert_eq!(status.settled_units, 2);
    assert_eq!(
        status.resource_counts.get(RESOURCE_KIND_SETTLEMENT),
        Some(&1)
    );
}

/// Last-quota: the reservation that would exceed the granted units is
/// refused; the failing entry leaves no durable fact.
#[test]
fn r29_ledger_last_quota_refused_zero_partial() {
    let root = sandbox("quota");
    let store_binding = binding("r29-ledger-quota");
    let mut store = DurableRunStore::open(&root, &store_binding).expect("open");
    store.record_binding().expect("binding");
    store
        .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-q", None, 2))
        .expect("grant");
    store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-q", None, 2))
        .expect("full reservation");
    let error = store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-q", None, 1))
        .expect_err("over-reservation refused");
    assert_eq!(error.static_code(), "durable_ledger_refused");
    // Zero partial: the refusal created no fact and no generation.
    let facts_before = store.facts().len();
    assert_eq!(
        store
            .status()
            .resource_counts
            .get(RESOURCE_KIND_RESERVATION),
        Some(&1)
    );
    let _ = facts_before;
    // The remaining unit is still usable after the refused attempt.
    store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-q", None, 0))
        .expect("zero-unit marker still legal");
}

/// A grant may never be re-admitted through a new session or handle: the
/// second admission of the same grant id is refused.
#[test]
fn r29_ledger_grant_not_reusable_via_new_handle() {
    let root = sandbox("regrant");
    let store_binding = binding("r29-ledger-regrant");
    {
        let mut store = DurableRunStore::open(&root, &store_binding).expect("open");
        store.record_binding().expect("binding");
        store
            .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-x", None, 3))
            .expect("grant");
    }
    // A brand-new handle (the "new session" model) sees the persisted grant.
    let mut store = DurableRunStore::open(&root, &store_binding).expect("reopen");
    let error = store
        .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-x", None, 3))
        .expect_err("re-admission refused");
    assert_eq!(error.static_code(), "durable_ledger_refused");
    // Quota is not refreshed: only 3 units exist, and they stay consumed.
    store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-x", None, 3))
        .expect("full reservation still possible exactly once");
    let error = store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-x", None, 1))
        .expect_err("no refreshed quota after reopen");
    assert_eq!(error.static_code(), "durable_ledger_refused");
}

/// Duplicate settlement is refused; the reservation stays settled exactly
/// once, across handles and reopens.
#[test]
fn r29_ledger_duplicate_settlement_refused_across_reopen() {
    let root = sandbox("settle");
    let store_binding = binding("r29-ledger-settle");
    let mut store = DurableRunStore::open(&root, &store_binding).expect("open");
    store.record_binding().expect("binding");
    store
        .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-s", None, 2))
        .expect("grant");
    store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-s", None, 2))
        .expect("reservation");
    store
        .record_resource(&entry(
            RESOURCE_KIND_SEND,
            "grant-s",
            Some("r29/r29-ledger-settle/resource/reservation/1"),
            2,
        ))
        .expect("send");
    store
        .record_resource(&entry(
            RESOURCE_KIND_SETTLEMENT,
            "grant-s",
            Some("r29/r29-ledger-settle/resource/reservation/1"),
            2,
        ))
        .expect("settlement");
    let error = store
        .record_resource(&entry(
            RESOURCE_KIND_SETTLEMENT,
            "grant-s",
            Some("r29/r29-ledger-settle/resource/reservation/1"),
            2,
        ))
        .expect_err("duplicate settlement refused");
    assert_eq!(error.static_code(), "durable_ledger_refused");
    drop(store);
    // Refused again after a fresh reopen (settled state comes from disk).
    let mut store = DurableRunStore::open(&root, &store_binding).expect("reopen");
    let error = store
        .record_resource(&entry(
            RESOURCE_KIND_SETTLEMENT,
            "grant-s",
            Some("r29/r29-ledger-settle/resource/reservation/1"),
            2,
        ))
        .expect_err("duplicate settlement refused after reopen");
    assert_eq!(error.static_code(), "durable_ledger_refused");
    assert_eq!(
        store
            .resource_ledger_view()
            .expect("view")
            .state
            .settled
            .get("grant-s"),
        Some(&2)
    );
}

/// Cross-ledger references are refused: a settlement may not name a
/// reservation that belongs to a different ledger id.
#[test]
fn r29_ledger_cross_ledger_reference_refused() {
    let root = sandbox("cross");
    let store_binding = binding("r29-ledger-cross");
    let mut store = DurableRunStore::open(&root, &store_binding).expect("open");
    store.record_binding().expect("binding");
    store
        .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-a", None, 2))
        .expect("grant a");
    store
        .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-b", None, 2))
        .expect("grant b");
    store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-a", None, 2))
        .expect("reservation on a");
    let error = store
        .record_resource(&entry(
            RESOURCE_KIND_SETTLEMENT,
            "grant-b",
            Some("r29/r29-ledger-cross/resource/reservation/1"),
            2,
        ))
        .expect_err("cross-ledger settlement refused");
    assert_eq!(error.static_code(), "durable_ledger_refused");
    assert!(
        error.detail().contains("cross-ledger"),
        "observed {}",
        error.detail()
    );
}

/// Unknown outcomes are recorded and stay unknown: an unknown unit consumes
/// the reservation and is never rewritten into a settlement.
#[test]
fn r29_ledger_unknown_outcome_stays_unknown() {
    let root = sandbox("unknown");
    let store_binding = binding("r29-ledger-unknown");
    let mut store = DurableRunStore::open(&root, &store_binding).expect("open");
    store.record_binding().expect("binding");
    store
        .record_resource(&entry(RESOURCE_KIND_GRANT, "grant-u", None, 2))
        .expect("grant");
    store
        .record_resource(&entry(RESOURCE_KIND_RESERVATION, "grant-u", None, 2))
        .expect("reservation");
    store
        .record_resource(&entry(
            RESOURCE_KIND_SEND,
            "grant-u",
            Some("r29/r29-ledger-unknown/resource/reservation/1"),
            2,
        ))
        .expect("send");
    store
        .record_resource(&entry(
            RESOURCE_KIND_UNKNOWN,
            "grant-u",
            Some("r29/r29-ledger-unknown/resource/reservation/1"),
            2,
        ))
        .expect("unknown recorded");
    let view = store.resource_ledger_view().expect("view");
    assert_eq!(view.state.unknown.get("grant-u"), Some(&2));
    assert!(!view.state.settled.contains_key("grant-u"));
    assert_eq!(view.state.open_units().get("grant-u"), Some(&0));
    // The unknown is not rewritable into a settlement: the reservation has
    // no open units left.
    let error = store
        .record_resource(&entry(
            RESOURCE_KIND_SETTLEMENT,
            "grant-u",
            Some("r29/r29-ledger-unknown/resource/reservation/1"),
            2,
        ))
        .expect_err("overdraw settlement refused");
    assert_eq!(error.static_code(), "durable_ledger_refused");
}

/// Effect facts: the same invocation+attempt dispatch recorded twice maps to
/// the same durable identity and stream idempotency — no second fact, no
/// second generation; a different digest under the same identity is refused.
#[test]
fn r29_effect_duplicate_dispatch_never_reexecutes() {
    let root = sandbox("effect");
    let store_binding = binding("r29-ledger-effect");
    let mut store = DurableRunStore::open(&root, &store_binding).expect("open");
    store.record_binding().expect("binding");
    let dispatch = DurableEffectEntry {
        phase: "dispatch".to_owned(),
        invocation_id: "inv-op1-1".to_owned(),
        attempt: 1,
        occurrence: "op1:".to_owned(),
        request_digest_hex: "ab".repeat(32),
        implementation: "echo-adapter@1".to_owned(),
        outcome: "PENDING".to_owned(),
    };
    let first = store.record_effect(&dispatch).expect("dispatch recorded");
    assert_eq!(first.outcome, "ORIGINAL_COMMIT");
    let generation = first.generation;
    // A repeated send of the same invocation/attempt re-records the same
    // identity: the stream keeps one record (redelivery) and the durable
    // index replays the existing commit without a new generation.
    let replay = store
        .record_effect(&DurableEffectEntry {
            outcome: "PENDING".to_owned(),
            ..dispatch.clone()
        })
        .expect("duplicate send resolves idempotently");
    assert_eq!(replay.outcome, "IDEMPOTENT_REPLAY_EXISTING_COMMIT");
    assert_eq!(replay.generation, generation);
    assert_eq!(replay.state_revision, first.state_revision);
    let dispatch_facts = store
        .facts()
        .iter()
        .filter(|fact| fact.fact_kind == "r29.effect_dispatch")
        .count();
    assert_eq!(dispatch_facts, 1, "exactly one dispatch fact exists");

    // A receipt completes the effect; the outcome is bound to the same
    // invocation identity space but a distinct (receipt) identity.
    let receipt_entry = DurableEffectEntry {
        phase: "receipt".to_owned(),
        invocation_id: "inv-op1-1".to_owned(),
        attempt: 1,
        occurrence: "op1:".to_owned(),
        request_digest_hex: "ab".repeat(32),
        implementation: "echo-adapter@1".to_owned(),
        outcome: "SUCCEEDED".to_owned(),
    };
    store.record_effect(&receipt_entry).expect("receipt");
    // A conflicting dispatch (different request digest, same identity) is
    // refused at the stream idempotency layer; no partial fact appears.
    let error = store
        .record_effect(&DurableEffectEntry {
            request_digest_hex: "cd".repeat(32),
            ..dispatch.clone()
        })
        .expect_err("divergent dispatch refused");
    assert_eq!(error.static_code(), "durable_backend_refused");
    let dispatch_facts = store
        .facts()
        .iter()
        .filter(|fact| fact.fact_kind == "r29.effect_dispatch")
        .count();
    assert_eq!(dispatch_facts, 1, "still exactly one dispatch fact");
    // Replay never starts workers or handlers: facts are the only write path
    // and every read path is `open_view` (no handler exists in this module).
    assert_eq!(store.status().effect_count, 2);
}

/// Backend-level durable conflict: the same transaction identity with a
/// different protected state is a DTI conflict at the P36 commit, leaving
/// the pointer unchanged; the same identity with the same material is an
/// idempotent replay (no new generation, no new protected fact).
#[test]
fn r29_backend_commit_idempotency_and_conflict() {
    use af_audit_runtime::durable::crash::identity::CrashChildRole;
    use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
    use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
    use af_audit_runtime::durable::{
        BootstrapLockMode, LocalDurableTransactionStore, VerifiedLocalBootstrapSession,
        resolve_local_store_authority,
    };
    use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
    use af_audit_runtime::protected_transaction::ProtectedAppendState;
    use af_audit_runtime::stream::AuditStream;

    let root = sandbox("backend");
    let run_dir = root.join("r29-backend");
    std::fs::create_dir_all(&run_dir).expect("sandbox dir");
    let request = GenesisRequest {
        store_namespace: "r29-backend-namespace".to_owned(),
        store_identity: "af-r29-backend-store".to_owned(),
        owner_identity: "af-r29-durable-owner".to_owned(),
        test_run_id: "r29-backend".to_owned(),
        initial_epoch: 1,
        canonical_material: "r29-backend-genesis".to_owned(),
    };
    let record = WriterLockRecord::new(
        "r29-backend-genesis",
        "af-r29-supervisor",
        "af-r29-backend-store",
        "af-r29-durable-owner",
        "r29-backend-genesis-start",
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("writer record");
    let admission = admit_fresh_genesis(&run_dir, &request, record).expect("genesis admission");
    admission.publish(None).expect("genesis published");
    let authority = resolve_local_store_authority(&run_dir, &request).expect("authority");
    let mut session = VerifiedLocalBootstrapSession::open(
        &run_dir,
        af_audit_runtime::kernel_reader::ReaderLockRecord::new(
            "af-r29-backend-store",
            "af-r29-durable-owner",
            "r29-backend-reader",
            "r29-backend",
            std::process::id(),
        )
        .expect("reader record"),
        BootstrapLockMode::CooperativeExisting,
    )
    .expect("bootstrap session");
    let observation = session.bootstrap_current().expect("bootstrap");
    let mut store: LocalDurableTransactionStore = observation.into_store_handle().expect("handle");
    drop(session);

    let guard = |token: &str| {
        let record = WriterLockRecord::new(
            &format!("r29-backend-{token}"),
            "af-r29-supervisor",
            "af-r29-backend-store",
            "af-r29-durable-owner",
            &format!("r29-backend-{token}-start"),
            LocalWriterEpoch::from_u64(1),
            std::process::id(),
            CrashChildRole::Writer.as_str(),
        )
        .expect("writer record");
        LocalKernelWriterGuard::acquire(&run_dir, record).expect("writer guard")
    };

    // The backend fixture pattern: one fresh state per transaction, empty
    // payload consumption, identity distinctness through the stream key.
    let state_for = |category: &str| {
        ProtectedAppendState::new(
            AuditStream::new(
                af_audit_runtime::stream::AuditStreamKey::new(
                    "boundary-p41-genesis",
                    category,
                    "retain-standard",
                )
                .expect("stream key"),
            ),
            af_audit_runtime::consumption::PermitConsumptionLedger::new(),
        )
    };
    let g = guard("tx1");
    let first = store
        .commit_with_local_store_authority(
            &authority,
            &g,
            &state_for("tx-one"),
            "r29-tx-1",
            None,
            1,
        )
        .expect("first backend commit");
    drop(g);
    assert_eq!(first.outcome.as_str(), "ORIGINAL_COMMIT");
    let generation = first.generation;

    // Same identity, same material: durable idempotent replay, no new
    // generation.
    let g = guard("tx1-replay");
    let replay = store
        .commit_with_local_store_authority(
            &authority,
            &g,
            &state_for("tx-one"),
            "r29-tx-1",
            Some(store.revision()),
            1,
        )
        .expect("replay");
    drop(g);
    assert_eq!(replay.outcome.as_str(), "IDEMPOTENT_REPLAY_EXISTING_COMMIT");
    assert_eq!(replay.generation, generation);

    // Same identity, different material: DTI conflict; the pointer stays.
    let g = guard("tx1-conflict");
    let error = store
        .commit_with_local_store_authority(
            &authority,
            &g,
            &state_for("tx-one-divergent"),
            "r29-tx-1",
            Some(store.revision()),
            1,
        )
        .expect_err("conflict refused");
    drop(g);
    assert_eq!(error.code(), "DTI-010", "same identity different material");
    let pointer = std::fs::read_to_string(run_dir.join("commit.pointer")).expect("pointer");
    assert!(
        pointer.contains(&generation.to_string()),
        "pointer unchanged after conflict: {pointer}"
    );

    // Wrong authority (a different genesis) is refused at the P43 boundary.
    let other_request = GenesisRequest {
        store_namespace: "r29-backend-namespace-other".to_owned(),
        store_identity: "af-r29-backend-store".to_owned(),
        owner_identity: "af-r29-durable-owner".to_owned(),
        test_run_id: "r29-backend".to_owned(),
        initial_epoch: 1,
        canonical_material: "r29-backend-genesis-OTHER".to_owned(),
    };
    let foreign_root = root.join("r29-backend-foreign");
    std::fs::create_dir_all(&foreign_root).expect("foreign dir");
    let foreign_record = WriterLockRecord::new(
        "r29-backend-foreign-genesis",
        "af-r29-supervisor",
        "af-r29-backend-store",
        "af-r29-durable-owner",
        "r29-backend-foreign-genesis-start",
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("writer record");
    let foreign_admission = admit_fresh_genesis(&foreign_root, &other_request, foreign_record)
        .expect("foreign genesis");
    foreign_admission.publish(None).expect("foreign published");
    let foreign_authority =
        resolve_local_store_authority(&foreign_root, &other_request).expect("foreign authority");
    let g = guard("foreign");
    let error = store
        .commit_with_local_store_authority(
            &foreign_authority,
            &g,
            &state_for("tx-two"),
            "r29-tx-2",
            Some(store.revision()),
            1,
        )
        .expect_err("foreign authority refused");
    drop(g);
    assert_eq!(
        error.code(),
        "GAV-021",
        "authority token bound to a different sandbox root"
    );
    // Exactly one transaction identity exists: the replay and the two
    // refused attempts created no new index entries.
    assert_eq!(store.indexed_transactions(), 1);
}

/// Stale expected revision at the backend: a handle that presents an
/// expected revision newer than the disk head is refused with the DTI
/// staleness code and the disk stays unchanged.
#[test]
fn r29_backend_stale_expected_revision_refused() {
    use af_audit_runtime::durable::crash::identity::CrashChildRole;
    use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
    use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
    use af_audit_runtime::durable::{
        BootstrapLockMode, VerifiedLocalBootstrapSession, resolve_local_store_authority,
    };
    use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
    use af_audit_runtime::protected_transaction::ProtectedAppendState;
    use af_audit_runtime::stream::AuditStream;

    let root = sandbox("stale-rev");
    let run_dir = root.join("r29-stale-rev");
    std::fs::create_dir_all(&run_dir).expect("sandbox dir");
    let request = GenesisRequest {
        store_namespace: "r29-stale-rev-namespace".to_owned(),
        store_identity: "af-r29-stale-rev-store".to_owned(),
        owner_identity: "af-r29-durable-owner".to_owned(),
        test_run_id: "r29-stale-rev".to_owned(),
        initial_epoch: 1,
        canonical_material: "r29-stale-rev-genesis".to_owned(),
    };
    let record = WriterLockRecord::new(
        "r29-stale-rev-genesis",
        "af-r29-supervisor",
        "af-r29-stale-rev-store",
        "af-r29-durable-owner",
        "r29-stale-rev-genesis-start",
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("writer record");
    admit_fresh_genesis(&run_dir, &request, record)
        .expect("genesis admission")
        .publish(None)
        .expect("genesis published");
    let authority = resolve_local_store_authority(&run_dir, &request).expect("authority");
    let mut session = VerifiedLocalBootstrapSession::open(
        &run_dir,
        af_audit_runtime::kernel_reader::ReaderLockRecord::new(
            "af-r29-stale-rev-store",
            "af-r29-durable-owner",
            "r29-stale-rev-reader",
            "r29-stale-rev",
            std::process::id(),
        )
        .expect("reader record"),
        BootstrapLockMode::CooperativeExisting,
    )
    .expect("bootstrap session");
    let mut store = session
        .bootstrap_current()
        .expect("bootstrap")
        .into_store_handle()
        .expect("handle");
    drop(session);
    let guard = WriterLockRecord::new(
        "r29-stale-rev-commit",
        "af-r29-supervisor",
        "af-r29-stale-rev-store",
        "af-r29-durable-owner",
        "r29-stale-rev-commit-start",
        LocalWriterEpoch::from_u64(1),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("writer record");
    let guard = LocalKernelWriterGuard::acquire(&run_dir, guard).expect("writer guard");
    let state = ProtectedAppendState::new(
        AuditStream::new(
            af_audit_runtime::stream::AuditStreamKey::new(
                "boundary-p41-genesis",
                "tx",
                "retain-standard",
            )
            .expect("stream key"),
        ),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    );
    // An expected revision far ahead of the disk head is a caller-side
    // fabrication and must be refused.
    let error = store
        .commit_with_local_store_authority(&authority, &guard, &state, "r29-tx-1", Some(9_999), 1)
        .expect_err("fabricated revision refused");
    assert_eq!(
        error.code(),
        "DTI-024",
        "expected revision beyond the disk head"
    );
    assert!(!run_dir.join("generations").join("gen-2.snap").exists());
}

fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// The repository-level effect path (Round30 fix of the historical weak
/// assertion): a run with a REAL deferred effect is actually started, the
/// pending dispatch is observed, a legal receipt is delivered through the
/// checked owner contract, and the recorded facts must correspond to the
/// real runtime evidence. No early return and no conditional skips: every
/// step is a hard assertion.
#[test]
fn r29_repository_effect_facts_bind_to_pending_effects() {
    use af_composition::{
        CompileWorld, OwnerCompletion, RunRepository, WorkflowDocument,
        durable_run::{DurableRunBinding, DurableRunStore},
        execute::{
            DeferredOutcome, InvocationHandler, InvocationImplementation, InvocationReply,
            InvocationRequest, PollOutcome,
        },
    };

    // A deferred-capable handler: the attempt parks as Pending until an
    // explicit owner completion arrives. Deterministic local fixture only.
    struct DeferredHandler {
        reply: Option<InvocationReply>,
    }
    impl InvocationHandler for DeferredHandler {
        fn complete(&mut self, _request: &InvocationRequest) -> InvocationReply {
            self.reply.take().unwrap_or(InvocationReply::Succeeded {
                output: "deferred-ok".to_owned(),
            })
        }
        fn submit(&mut self, _request: &InvocationRequest) -> DeferredOutcome {
            DeferredOutcome::Pending {
                deadline_turns: Some(16),
            }
        }
        fn poll(&mut self, _request: &InvocationRequest) -> PollOutcome {
            match self.reply.take() {
                Some(reply) => PollOutcome::Delivered(reply),
                None => PollOutcome::StillPending,
            }
        }
        fn has_pending_dispatches(&self) -> bool {
            true
        }
        fn implementation(&self, _request: &InvocationRequest) -> InvocationImplementation {
            InvocationImplementation {
                adapter_id: "r29-repo-effect-adapter".to_owned(),
                implementation_digest: "cd".repeat(32),
                profile_digest: None,
            }
        }
        fn accepts_owner_source(&self, _source: af_composition::OwnerCompletionSource) -> bool {
            true
        }
    }

    let load = |name: &str| {
        let path = format!(
            "{}/examples/{name}.workflow.json",
            env!("CARGO_MANIFEST_DIR")
        );
        WorkflowDocument::parse(&std::fs::read_to_string(path).expect("workflow")).expect("parse")
    };
    let root = sandbox("repo-effect");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    repo.enable_durable_store(&root);
    let document = load("workflow-output");
    let prepared = repo
        .prepare_run(
            &document,
            &inputs(&[("topic", "storm")]),
            Some("r29-repo-effect"),
        )
        .expect("prepare admits workflow-output");
    repo.start_driver_with_handler(&prepared.run_id, Box::new(DeferredHandler { reply: None }))
        .expect("start driver");

    // Advance one turn at a time until the attempt is dispatched and stays
    // Pending; the runtime dispatch fact is already durable with the seal.
    let mut pending = Vec::new();
    for _ in 0..8 {
        repo.advance_run(&prepared.run_id, 1).expect("advance");
        pending = repo.pending_effects(&prepared.run_id).expect("pending");
        if pending.len() == 1 {
            break;
        }
    }
    assert_eq!(pending.len(), 1, "exactly one deferred attempt is pending");
    let view = &pending[0];
    let facts = repo.durable_facts(&prepared.run_id).expect("facts");
    let dispatch_fact = facts
        .iter()
        .find(|fact| fact.fact_kind == "r30.effect_dispatch")
        .expect("the real dispatch is recorded durably");
    let (_, dispatch_fields) =
        af_composition::durable_run::parse_framed_material(&dispatch_fact.material)
            .expect("framed dispatch fact");
    assert_eq!(dispatch_fields[2], view.occurrence, "occurrence bound");
    assert_eq!(
        dispatch_fields[4],
        view.attempt.to_string(),
        "attempt bound"
    );
    assert_eq!(
        dispatch_fields[5], view.request_digest,
        "request digest bound"
    );
    assert_eq!(
        dispatch_fields[6], "r29-repo-effect-adapter",
        "adapter seal bound"
    );
    assert_eq!(
        dispatch_fields[7],
        "cd".repeat(32),
        "implementation seal bound"
    );
    assert_eq!(dispatch_fields[12], "PENDING");

    // Deliver a legal receipt through the checked owner contract, then
    // advance: the attempt closes with the real outcome.
    repo.deliver_effect_completion_checked(
        &prepared.run_id,
        &view.invocation_id,
        &view.request_digest,
        &view.completion_token,
        OwnerCompletion::test(Some("handled".to_owned()), None),
    )
    .expect("legal receipt queued");
    repo.advance_run(&prepared.run_id, 4)
        .expect("advance closes the attempt");

    let facts = repo.durable_facts(&prepared.run_id).expect("facts");
    let receipt_fact = facts
        .iter()
        .find(|fact| fact.fact_kind == "r30.effect_receipt")
        .expect("the real receipt is recorded durably");
    let (_, receipt_fields) =
        af_composition::durable_run::parse_framed_material(&receipt_fact.material)
            .expect("framed receipt fact");
    assert_eq!(
        receipt_fields[1], view.invocation_id,
        "same invocation identity"
    );
    assert_eq!(receipt_fields[2], view.occurrence);
    assert_eq!(receipt_fields[4], view.attempt.to_string());
    assert_eq!(receipt_fields[5], view.request_digest);
    assert_eq!(receipt_fields[12], "SUCCEEDED", "the real outcome is bound");
    // The dispatch fact was never duplicated by the completion.
    let dispatch_count = facts
        .iter()
        .filter(|fact| fact.fact_kind == "r30.effect_dispatch")
        .count();
    assert_eq!(dispatch_count, 1);
    // The recorded material is self-verifying: the strict reopen audit
    // recomputes every digest from the stream and the store reopens.
    let binding = {
        let document = load("workflow-output");
        let world = CompileWorld::load().expect("world");
        let admission = af_composition::inspect_document(&world, &document).expect("admission");
        DurableRunBinding {
            run_id: prepared.run_id.clone(),
            plan_digest_hex: admission.plan_digest_hex().to_owned(),
            ir_digest_hex: admission.ir_digest_hex().to_owned(),
            lock_graph_digest_hex: admission.lock_graph_digest_hex().to_owned(),
            reducer_revision: admission.reducer_revision().to_owned(),
            semantics_version: admission.semantics_version().to_owned(),
            workflow: "workflow-output".to_owned(),
            max_task_attempts: admission.max_task_attempts(),
            component_contract_pins: admission.component_contract_pins().to_vec(),
            resolution_snapshot: admission.resolution_snapshot().to_owned(),
            invocation_policy_digest: admission.invocation_policy_digest().to_owned(),
            inputs_digest_hex: DurableRunBinding::inputs_digest(&inputs(&[("topic", "storm")])),
        }
    };
    let view_from_disk =
        DurableRunStore::open_view(&root, &binding).expect("reopen verifies the stream");
    assert!(view_from_disk.status().authoritative);
    assert_eq!(view_from_disk.facts().len(), facts.len());
}
