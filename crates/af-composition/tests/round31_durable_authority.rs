//! Round31 Durable Execution Authority & Read-only Recovery targeted
//! acceptance suite (`AF-R31-DURABLE-GRANT-001` + `AF-R23B-WORKER-GRANT-001`).
//!
//! Covers acceptance criteria A–I end-to-end through the real compiler →
//! admission → `RunDriver` → `DurabilityStore` → `DurableRunStore` (P33–P46)
//! → `af_reference_interpreter` path, with deterministic local adapters only.
//! Zero real Provider, zero real MCP, zero external network, zero credential
//! reads.
//!
//! Explicit non-claims:
//! * `CROSS_PROCESS_EXECUTION_RESTORE = BLOCKED`
//! * `P49-B = NOT_AUTHORIZED`
//! * `FULL_WORKSPACE_REGRESSION = NOT_RUN_BY_POLICY`
//! * `RELEASE_READINESS = RELEASE_BLOCKED`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use af_composition::{
    AdapterBindingRequest, AdapterHandler, AdapterIdentity, AdapterKind, AdapterRegistry,
    CompileWorld, DeferredEffectQueue, ExecutionFacility, RunRepository, SessionManager,
    ToolAdapter, ToolRequest, ToolResult, WorkflowDocument,
    durable_codec::{
        decode_checkpoint_snapshot, decode_command_payload, decode_event_payload,
        decode_journal_envelope, decode_outbox_entry, decode_semantic_state, decode_value,
        encode_checkpoint_snapshot, encode_command_payload, encode_event_payload,
        encode_journal_envelope, encode_outbox_entry, encode_semantic_state, encode_value,
    },
    durable_ledger::{GlobalLedgerEntry, GlobalResourceLedgerStore, ReservationStatus},
    durable_replay::{
        CheckpointFallbackPolicy, replay_store_read_only, verify_checkpoint_tail_from_encoded,
    },
    durable_run::{
        DURABLE_FORMAT_AUTHORITATIVE, DURABLE_FORMAT_R31, DURABLE_FORMAT_REFERENCE_ONLY,
        DURABLE_GRANT_R31_ID, DurableCheckpointFactR31, DurableEffectRuntimeFactR31,
        DurableResourceEntry, DurableRunBinding, DurableRunError, DurableRunHistoryR31,
        DurableRunStore, DurableTurnFactR31, FACT_KIND_R31_CHECKPOINT, FACT_KIND_R31_TURN,
        HistoricalAccessBinding, parse_r31_checkpoint, parse_r31_turn, store_identity_for,
    },
    execute::{InvocationHandler, InvocationReply, InvocationRequest},
    invocation::{EffectExecutionMode, MonotonicClock},
};
use af_core::decimal::Decimal;
use af_core::value::{Duration as AfDuration, Float64, Timestamp, Value};
use af_durability::{
    AckKind, CommandId, CommandSlotKey, DedupeInput, DurabilityStore, ExecutionEpoch, PlanPin,
    RunIdentity,
    checkpoint::{CheckpointStateSnapshot, JournalAnchor},
    journal::{
        PAYLOAD_SCHEMA_VERSION_DRAFT, dedupe_digest, internal_payload_encoding, internal_sha2,
    },
    outbox::{OutboxEntry, OutboxEntryState},
};
use af_ir::ComputationId;
use af_reference_interpreter::state::{
    CommandPayload, ComputationOccurrence, EffectReceiptState, EventPayload, OccurrencePath,
    OccurrenceStep, TerminalOutcome,
};
use serde_json::json;

const SANDBOX_BASE: &str = "target/r31-durable-authority-tests";

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("workflow file");
    WorkflowDocument::parse(&text).expect("parse workflow")
}

fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn sandbox(name: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox created");
    root
}

fn binding_for(
    doc: &WorkflowDocument,
    run_id: &str,
    run_inputs: &BTreeMap<String, String>,
) -> DurableRunBinding {
    let world = CompileWorld::load().expect("world");
    let admission = af_composition::inspect_document(&world, doc).expect("admission");
    DurableRunBinding {
        run_id: run_id.to_owned(),
        plan_digest_hex: admission.plan_digest_hex().to_owned(),
        ir_digest_hex: admission.ir_digest_hex().to_owned(),
        lock_graph_digest_hex: admission.lock_graph_digest_hex().to_owned(),
        reducer_revision: admission.reducer_revision().to_owned(),
        semantics_version: admission.semantics_version().to_owned(),
        workflow: doc.composition.name.clone(),
        max_task_attempts: admission.max_task_attempts(),
        component_contract_pins: admission.component_contract_pins().to_vec(),
        resolution_snapshot: admission.resolution_snapshot().to_owned(),
        invocation_policy_digest: admission.invocation_policy_digest().to_owned(),
        inputs_digest_hex: DurableRunBinding::inputs_digest(run_inputs),
    }
}

/// Deterministic counting local handler so tests assert exact effect call counts.
struct CountingHandler {
    calls: Arc<AtomicUsize>,
    fail_first: bool,
}

impl InvocationHandler for CountingHandler {
    fn complete(&mut self, request: &InvocationRequest) -> InvocationReply {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_first && n == 1 {
            return InvocationReply::Failed {
                failure: Some("agentflow.composition.demo/v1/TransientFailure".to_owned()),
            };
        }
        let first_in = request
            .inputs
            .values()
            .next()
            .cloned()
            .unwrap_or_else(|| "empty".to_owned());
        InvocationReply::Succeeded {
            output: format!(
                "det:{}:{}:{}:{}",
                request.node_id, request.attempt, n, first_in
            ),
        }
    }
}

/// Finite latch for deterministic active-Worker CommitBlocked testing within
/// `AF-R23B-WORKER-GRANT-001`.
struct FiniteLatch {
    state: Mutex<(bool, bool)>, // (entered, released)
    cv: Condvar,
}

impl FiniteLatch {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((false, false)),
            cv: Condvar::new(),
        })
    }

    fn wait_until_entered(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        let mut guard = self.state.lock().expect("latch lock");
        while !guard.0 {
            if start.elapsed() >= timeout {
                return false;
            }
            let (next, _) = self
                .cv
                .wait_timeout(guard, Duration::from_millis(10))
                .expect("latch wait");
            guard = next;
        }
        true
    }

    fn release(&self) {
        let mut guard = self.state.lock().expect("latch lock");
        guard.1 = true;
        self.cv.notify_all();
    }

    fn enter_and_wait(&self, timeout: Duration) {
        let start = Instant::now();
        let mut guard = self.state.lock().expect("latch lock");
        guard.0 = true;
        self.cv.notify_all();
        while !guard.1 {
            if start.elapsed() >= timeout {
                break;
            }
            let (next, _) = self
                .cv
                .wait_timeout(guard, Duration::from_millis(10))
                .expect("latch wait");
            guard = next;
        }
    }
}

struct LatchedToolAdapter {
    identity: AdapterIdentity,
    latch: Arc<FiniteLatch>,
    calls: Arc<AtomicUsize>,
}

impl ToolAdapter for LatchedToolAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, _request: &ToolRequest) -> ToolResult {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.latch.enter_and_wait(Duration::from_secs(3));
        ToolResult::Observation {
            observation: "latched-tool-ok".to_owned(),
        }
    }
}

/// Deterministic local handler that parks once as Pending on the first
/// submit (producing a genuine no-fact scheduling turn that shares the
/// previous turn's `journal_cursor`), then delivers deterministically.
struct OneWaitDeferredHandler {
    parked_once: bool,
}

impl InvocationHandler for OneWaitDeferredHandler {
    fn complete(&mut self, request: &InvocationRequest) -> InvocationReply {
        let input = request.inputs.values().next().cloned().unwrap_or_default();
        InvocationReply::Succeeded { output: input }
    }

    fn submit(&mut self, request: &InvocationRequest) -> af_composition::execute::DeferredOutcome {
        if self.parked_once {
            af_composition::execute::DeferredOutcome::Ready(self.complete(request))
        } else {
            self.parked_once = true;
            af_composition::execute::DeferredOutcome::Pending {
                deadline_turns: Some(16),
            }
        }
    }

    fn poll(&mut self, request: &InvocationRequest) -> af_composition::execute::PollOutcome {
        af_composition::execute::PollOutcome::Delivered(self.complete(request))
    }

    fn has_pending_dispatches(&self) -> bool {
        false
    }
}

/// Session RPC envelope helper: `Ok(data)` / `Err((code, message))`.
#[allow(clippy::needless_pass_by_value)]
fn rpc(
    mgr: &mut SessionManager,
    body: serde_json::Value,
) -> Result<serde_json::Value, (String, String)> {
    let response = mgr.dispatch(&body);
    if response["ok"] == json!(true) {
        Ok(response["data"].clone())
    } else {
        Err((
            response["error"]["code"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            response["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        ))
    }
}

// ===========================================================================
// A. Real harness candidate turn persists atomically BEFORE memory publish;
//    disk-committed + memory-publish-failed keeps the committed disk fact
//    intact and enters reconstruction-blocked CommitBlocked without
//    duplicating business work. Non-durable mode preserved.
// ===========================================================================

#[test]
fn r31_a_candidate_turn_persists_before_memory_publish_and_disk_ahead_recovery() {
    let root = sandbox("acc_a_prepublish");
    let world = CompileWorld::load().expect("world");
    let doc = load("workflow-output");
    let run_inputs = inputs(&[("topic", "aurora")]);

    // 1. Non-durable mode remains preserved and functional.
    {
        let mut plain_repo = RunRepository::new(world.clone());
        let h = plain_repo
            .prepare_run(&doc, &run_inputs, Some("r31-nondurable"))
            .expect("prepare plain");
        plain_repo.start_run(&h.run_id).expect("start plain");
        assert_eq!(plain_repo.status_of(&h.run_id).unwrap(), "terminal");
        assert!(plain_repo.durable_status(&h.run_id).is_err());
    }

    // 2. Durable mode: candidate Turn commits atomically BEFORE memory publish,
    //    and a deterministic post-disk memory-publish fault leaves Turn 2 on
    //    disk while memory stays at Turn 1 in reconstruction-blocked CommitBlocked.
    let mut repo = RunRepository::new(world.clone());
    repo.set_historical_access_context("sess-a", "proj-a");
    repo.enable_durable_store(&root);
    let handle = repo
        .prepare_run(&doc, &run_inputs, Some("r31-prepub"))
        .expect("prepare");
    let calls = Arc::new(AtomicUsize::new(0));
    repo.start_driver_with_handler(
        &handle.run_id,
        Box::new(CountingHandler {
            calls: Arc::clone(&calls),
            fail_first: false,
        }),
    )
    .expect("start driver");

    let status_after_boot = repo.durable_status(&handle.run_id).expect("durable status");
    assert_eq!(status_after_boot.format, DURABLE_FORMAT_R31);
    assert_eq!(
        status_after_boot.commit_authority,
        "PRE_PUBLICATION_DURABLE_R31"
    );
    assert!(status_after_boot.recoverable_semantic_replay);
    assert_eq!(
        status_after_boot.mirrored_turns, 1,
        "bootstrap Turn 1 must be on disk"
    );

    // Arm deterministic post-disk / pre-memory-publish failure on Turn 2.
    repo.arm_post_disk_publish_fault("injected_after_disk_commit_before_memory_swap");
    let err = repo
        .advance_run(&handle.run_id, 1)
        .expect_err("memory publish fault must fail advance_run");
    assert_eq!(err.code(), "disk_committed_memory_publish_failed");

    // Run MUST be in CommitBlocked with disk ahead of memory!
    assert_eq!(repo.status_of(&handle.run_id).unwrap(), "commit_blocked");
    let cb = repo
        .commit_blocked_status(&handle.run_id)
        .unwrap()
        .expect("commit_blocked_status");
    assert!(cb.disk_ahead_of_memory);
    assert_eq!(
        cb.committed_turns_in_memory, 1,
        "memory must stay at Turn 1"
    );
    assert_eq!(
        cb.disk_committed_turns, 2,
        "disk already committed Turn 2 atomically"
    );

    // Fresh read-only open from disk confirms Turn 2 IS durably committed on disk.
    let grant = repo.issue_historical_grant(&handle.run_id).expect("grant");
    let disk_view =
        DurableRunStore::open_view_authorized(&root, &handle.run_id, None, None, Some(&grant))
            .expect("open disk view");
    assert_eq!(disk_view.status().mirrored_turns, 2);

    // Further advance MUST be refused; zero duplicate business calls!
    let calls_before = calls.load(Ordering::SeqCst);
    assert!(repo.advance_run(&handle.run_id, 4).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), calls_before);
}

// ===========================================================================
// B. Durable commit failure (real disk-head CAS interloper) leaves the Runtime
//    projection NOT ahead of disk and guarantees ZERO subsequent effect
//    invocations; writer-guard contention returns a clean error (never panics)
//    and preserves the original stream state.
// ===========================================================================

#[test]
fn r31_b_commit_failure_does_not_advance_runtime_and_zero_subsequent_effects() {
    let root = sandbox("acc_b_commit_fail");
    let world = CompileWorld::load().expect("world");
    let doc = load("workflow-output");
    let run_inputs = inputs(&[("topic", "glacier")]);

    let mut repo = RunRepository::new(world.clone());
    repo.set_historical_access_context("sess-b", "proj-b");
    repo.enable_durable_store(&root);
    let handle = repo
        .prepare_run(&doc, &run_inputs, Some("r31-cas-fail"))
        .expect("prepare");
    let calls = Arc::new(AtomicUsize::new(0));
    repo.start_driver_with_handler(
        &handle.run_id,
        Box::new(CountingHandler {
            calls: Arc::clone(&calls),
            fail_first: false,
        }),
    )
    .expect("start driver");

    // Snapshot pre-failure memory state & disk generation.
    let pre_status = repo.durable_status(&handle.run_id).expect("pre status");
    assert_eq!(pre_status.mirrored_turns, 1);
    let pre_journal_len = repo.journal_all(&handle.run_id).expect("journal").len();
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // Inject REAL disk-head CAS contention: a second writer handle legally
    // advances the committed head before the driver's next turn commit.
    let binding = binding_for(&doc, &handle.run_id, &run_inputs);
    let mut second_writer = DurableRunStore::open(&root, &binding).expect("second writer");
    let foreign_receipt = second_writer
        .record_resource(&DurableResourceEntry {
            kind: "grant".to_owned(),
            ledger_id: "g-cas-interloper".to_owned(),
            reference: None,
            units: 1,
            scope: "second_writer_advance".to_owned(),
        })
        .expect("second writer commits");
    let foreign_gen = foreign_receipt.generation;
    assert!(foreign_gen > pre_status.generation);

    // Drive Turn 2 in the real RunRepository: the candidate Turn 2 MUST fail at
    // disk CAS BEFORE publishing memory state!
    let err = repo
        .advance_run(&handle.run_id, 1)
        .expect_err("CAS conflict must refuse commit before memory publish");
    assert!(
        err.code().starts_with("durable_"),
        "expected durable error code, got {}",
        err.code()
    );

    // CRITICAL ASSERTIONS:
    // 1. Run is retained and queryable in CommitBlocked.
    assert_eq!(repo.status_of(&handle.run_id).unwrap(), "commit_blocked");
    let cb = repo
        .commit_blocked_status(&handle.run_id)
        .unwrap()
        .expect("cb status");
    assert!(!cb.disk_ahead_of_memory);
    assert_eq!(
        cb.committed_turns_in_memory, 1,
        "memory MUST NOT advance to Turn 2"
    );
    assert_eq!(
        repo.journal_all(&handle.run_id).unwrap().len(),
        pre_journal_len,
        "in-memory journal MUST NOT advance on durable commit refusal"
    );

    // 2. ZERO subsequent effect invocations!
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(repo.advance_run(&handle.run_id, 8).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // 3. Disk generation was NOT modified by the refused commit.
    let grant = repo.issue_historical_grant(&handle.run_id).expect("grant");
    let disk_view =
        DurableRunStore::open_view_authorized(&root, &handle.run_id, None, None, Some(&grant))
            .expect("reopen view");
    assert_eq!(disk_view.status().generation, foreign_gen);
    assert_eq!(disk_view.status().mirrored_turns, 1);

    // 4. Writer-guard contention returns clean Err(WriterGuardUnavailable), NEVER
    //    panics, and preserves the handle's stream/disk generation unchanged.
    let lock_dir = root.join(&handle.run_id);
    let held_record = af_audit_runtime::durable::crash::writer::WriterLockRecord::new(
        "r31-contention-holder",
        "af-r29-supervisor",
        &store_identity_for(&handle.run_id),
        "af-r29-durable-owner",
        "r31-contention-start",
        af_audit_runtime::durable::crash::writer::LocalWriterEpoch::from_u64(1),
        std::process::id(),
        af_audit_runtime::durable::crash::identity::CrashChildRole::Writer.as_str(),
    )
    .expect("writer record");
    let _held_guard =
        af_audit_runtime::kernel_writer::LocalKernelWriterGuard::acquire(&lock_dir, held_record)
            .expect("acquire contending guard");
    let facts_before_guard = second_writer.status().fact_count;
    let guard_err = second_writer
        .record_resource(&DurableResourceEntry {
            kind: "grant".to_owned(),
            ledger_id: "g-blocked-by-guard".to_owned(),
            reference: None,
            units: 2,
            scope: "should_fail_cleanly".to_owned(),
        })
        .expect_err("held writer guard must return Err cleanly, not panic");
    assert!(
        matches!(guard_err, DurableRunError::WriterGuardUnavailable(_)),
        "expected WriterGuardUnavailable, got {guard_err:?}"
    );
    assert_eq!(second_writer.status().generation, foreign_gen);
    assert_eq!(
        second_writer.status().fact_count,
        facts_before_guard,
        "original stream state preserved"
    );
}

// ===========================================================================
// C. Complete reversible codec round-trip (all 19 Values, all 22
//    EventPayloads, all 11 CommandPayloads, Envelope, OutboxEntry,
//    SemanticState, Checkpoint) plus strict counterexamples and preservation
//    of historical R29/R30 formats.
// ===========================================================================

#[test]
fn r31_c_reversible_codec_roundtrip_and_strict_counterexamples() {
    // 1. All 19 Value variants incl. Unicode, control chars, separators, binary.
    let tricky_str = "a|b=y:0:\u{1}\u{0}\n\r日本語🚀✨".to_owned();
    let binary_bytes = vec![0x00, 0x01, 0x7f, 0x80, 0xfe, 0xff];
    let values = vec![
        Value::Unit,
        Value::Null,
        Value::Bool(true),
        Value::Bool(false),
        Value::Int32(i32::MIN),
        Value::UInt32(u32::MAX),
        Value::Int64(i64::MIN),
        Value::UInt64(u64::MAX),
        Value::Decimal(Decimal::parse("-123456.789").unwrap()),
        Value::Float64(Float64::new(-42.125).unwrap()),
        Value::String(tricky_str.clone()),
        Value::Bytes(binary_bytes.clone()),
        Value::Timestamp(Timestamp::new(1_700_000_000_123_456)),
        Value::Duration(AfDuration::new(-987_654)),
        Value::Enum("READY".to_owned()),
        Value::List(vec![
            Value::String(tricky_str.clone()),
            Value::Bytes(binary_bytes.clone()),
        ]),
        Value::Option(None),
        Value::Option(Some(Box::new(Value::Int64(7)))),
        Value::Map(vec![
            ("k|1:a".to_owned(), Value::String("v\u{1}1".to_owned())),
            ("k2".to_owned(), Value::Bool(true)),
        ]),
        Value::Record(vec![
            ("field_a".to_owned(), Value::UInt32(9)),
            (
                "field_b".to_owned(),
                Value::Bytes(vec![0xde, 0xad, 0xbe, 0xef]),
            ),
        ]),
        Value::Variant {
            case: "CaseA".to_owned(),
            value: Box::new(Value::String(tricky_str.clone())),
        },
    ];
    assert_eq!(
        values.len(),
        21,
        "Value has 19 named variants + Unit/Null splits"
    );
    for v in &values {
        let enc = encode_value(v).expect("encode value");
        let dec = decode_value(&enc).expect("decode value");
        assert_eq!(&dec, v, "Value roundtrip failed for {v:?}");
    }

    // 2. All 22 frozen EventPayload variants.
    let occ = ComputationOccurrence {
        plan_op: ComputationId::from_raw(7),
        path: OccurrencePath::root()
            .child(OccurrenceStep::Branch(2))
            .child(OccurrenceStep::Iteration(5))
            .child(OccurrenceStep::Occurrence(1)),
    };
    let all_events = vec![
        EventPayload::RunStarted,
        EventPayload::RunPauseRequested,
        EventPayload::RunResumeRequested,
        EventPayload::RunCancelRequested,
        EventPayload::MigrationApplied,
        EventPayload::InvocationPreparationOutcome {
            occurrence: occ.clone(),
            ready: true,
        },
        EventPayload::TaskAttemptStarted {
            occurrence: occ.clone(),
            attempt: 1,
        },
        EventPayload::TaskAttemptOutcome {
            occurrence: occ.clone(),
            attempt: 1,
            outcome: TerminalOutcome::Succeeded,
            output: Some(Value::Bytes(binary_bytes.clone())),
            failure: None,
        },
        EventPayload::TaskAttemptLost {
            occurrence: occ.clone(),
            attempt: 2,
        },
        EventPayload::EffectReceiptRecorded {
            effect_id: "eff|1:x".to_owned(),
            state: EffectReceiptState::StillUnknown,
            compensation_for_seq: Some(3),
        },
        EventPayload::EffectReconciliationResolved {
            effect_id: "eff|1:x".to_owned(),
            state: EffectReceiptState::Applied,
        },
        EventPayload::SignalAccepted {
            correlation: Value::String(tricky_str.clone()),
        },
        EventPayload::TimerFired {
            timer_slot: "timer/slot:1".to_owned(),
        },
        EventPayload::ObligationResolved {
            obligation_id: "obl-1".to_owned(),
            satisfied: false,
        },
        EventPayload::ChildStarted {
            child_run: "child-run-1".to_owned(),
        },
        EventPayload::ChildTerminal {
            child_run: "child-run-1".to_owned(),
            outcome: TerminalOutcome::TimedOut,
            output: Some(Value::String(tricky_str.clone())),
        },
        EventPayload::SelectCaseChosen {
            occurrence: occ.clone(),
            ordinal: 3,
        },
        EventPayload::RaceWinnerChosen {
            occurrence: occ.clone(),
            branch: 1,
        },
        EventPayload::IterationGuardDecision {
            occurrence: occ.clone(),
            iteration: 4,
            proceed: true,
        },
        EventPayload::RetryDecision {
            occurrence: occ.clone(),
            proceed: false,
        },
        EventPayload::AttemptRetryDecision {
            occurrence: occ.clone(),
            attempt: 2,
            proceed: true,
        },
        EventPayload::ManualRecoveryResolution {
            occurrence: occ.clone(),
            attempt: 2,
            closed: true,
        },
    ];
    assert_eq!(all_events.len(), 22);
    for ev in &all_events {
        let enc = encode_event_payload(ev).expect("encode event");
        let dec = decode_event_payload(&enc).expect("decode event");
        assert_eq!(&dec, ev);
    }

    // 3. All 11 frozen CommandPayload variants.
    let all_commands = vec![
        CommandPayload::ResolveInvocationPreparation {
            occurrence: occ.clone(),
        },
        CommandPayload::ScheduleTaskAttempt {
            occurrence: occ.clone(),
            attempt: 1,
        },
        CommandPayload::CancelTaskAttempt {
            occurrence: occ.clone(),
            attempt: 1,
        },
        CommandPayload::ScheduleTimer {
            timer_slot: "t:1".to_owned(),
        },
        CommandPayload::CancelTimer {
            timer_slot: "t:1".to_owned(),
        },
        CommandPayload::ArmWait {
            occurrence: occ.clone(),
        },
        CommandPayload::CancelWait {
            occurrence: occ.clone(),
        },
        CommandPayload::StartChildExecution {
            occurrence: occ.clone(),
        },
        CommandPayload::CancelChildExecution {
            occurrence: occ.clone(),
        },
        CommandPayload::EvaluateRuntimeObligation {
            obligation_slot: "o:1".to_owned(),
        },
        CommandPayload::CancelRuntimeObligation {
            obligation_slot: "o:1".to_owned(),
        },
    ];
    assert_eq!(all_commands.len(), 11);
    for cmd in &all_commands {
        let enc = encode_command_payload(cmd).expect("encode command");
        let dec = decode_command_payload(&enc).expect("decode command");
        assert_eq!(&dec, cmd);
    }

    // 4. JournalEventEnvelope & OutboxEntry roundtrip + tamper rejection.
    let payload = EventPayload::TaskAttemptOutcome {
        occurrence: occ.clone(),
        attempt: 1,
        outcome: TerminalOutcome::Succeeded,
        output: Some(Value::String(tricky_str.clone())),
        failure: None,
    };
    let env = af_durability::journal::JournalEventEnvelope {
        event_id: "evt/run-c/0/5".to_owned(),
        event_key: "outcome/op7/1".to_owned(),
        run_id: "run-c".to_owned(),
        execution_epoch: 0,
        journal_seq: 5,
        event_type: payload.event_type(),
        payload_schema_version: PAYLOAD_SCHEMA_VERSION_DRAFT,
        logical_time: Some(5),
        source: "worker".to_owned(),
        target: "node-a".to_owned(),
        causation: Some("cmd-1".to_owned()),
        payload: payload.clone(),
        payload_digest: internal_sha2(&internal_payload_encoding(&payload)),
        dedupe_digest: dedupe_digest(payload.event_type(), &DedupeInput("k".to_owned())),
        committed_at: Some(9),
    };
    let env_enc = encode_journal_envelope(&env).expect("encode envelope");
    let env_dec = decode_journal_envelope(&env_enc).expect("decode envelope");
    assert_eq!(env_dec, env);

    // Tampered payload_digest inside an envelope MUST be rejected on decode.
    let mut bad_env = env.clone();
    bad_env.payload_digest[0] ^= 0xff;
    let bad_env_enc = encode_journal_envelope(&bad_env).expect("encode tampered");
    assert_eq!(
        decode_journal_envelope(&bad_env_enc).unwrap_err().code,
        "codec_digest_mismatch"
    );

    let slot = CommandSlotKey("op7/attempt/1".to_owned());
    let run = RunIdentity {
        run_id: "run-c".to_owned(),
        epoch: ExecutionEpoch(0),
    };
    let cmd_payload = CommandPayload::ScheduleTaskAttempt {
        occurrence: occ.clone(),
        attempt: 1,
    };
    let outbox_entry = OutboxEntry {
        command_id: CommandId::derive(&run, &slot),
        command_type: cmd_payload.command(),
        slot,
        payload: cmd_payload.clone(),
        payload_digest: internal_sha2(format!("{cmd_payload:?}").as_bytes()),
        state: OutboxEntryState::Delivered {
            ack: AckKind::Accepted,
        },
    };
    let ob_enc = encode_outbox_entry(&outbox_entry).expect("encode outbox");
    let ob_dec = decode_outbox_entry(&ob_enc, "run-c", 0).expect("decode outbox");
    assert_eq!(ob_dec, outbox_entry);

    // Foreign run_id derives a different CommandId and MUST fail!
    assert_eq!(
        decode_outbox_entry(&ob_enc, "run-other", 0)
            .unwrap_err()
            .code,
        "codec_identity_mismatch"
    );

    // 5. Strict counterexamples: duplicate fields, illegal types, truncation,
    //    trailing bytes, unknown tags, non-finite float, bad hex, over-capacity.
    let dup_map = Value::Map(vec![
        ("dup".to_owned(), Value::Int32(1)),
        ("dup".to_owned(), Value::Int32(2)),
    ]);
    assert_eq!(
        encode_value(&dup_map).unwrap_err().code,
        "codec_duplicate_field"
    );
    let dup_rec = Value::Record(vec![
        ("f".to_owned(), Value::Null),
        ("f".to_owned(), Value::Unit),
    ]);
    assert_eq!(
        encode_value(&dup_rec).unwrap_err().code,
        "codec_duplicate_field"
    );

    let valid_enc = encode_value(&Value::String("hello".to_owned())).unwrap();
    assert_eq!(
        decode_value(&valid_enc[..valid_enc.len() - 2])
            .unwrap_err()
            .code,
        "codec_truncated"
    );
    assert_eq!(
        decode_value(&format!("{valid_enc}1:x")).unwrap_err().code,
        "codec_trailing_bytes"
    );
    let bad_tag = "12:r31.codec.v15:value7:bogus99";
    assert_eq!(
        decode_value(bad_tag).unwrap_err().code,
        "codec_unknown_variant"
    );
    let nan_bits = f64::NAN.to_bits().to_string();
    let bad_f64 = format!("12:r31.codec.v15:value3:f64{}:{nan_bits}", nan_bits.len());
    assert_eq!(
        decode_value(&bad_f64).unwrap_err().code,
        "codec_invalid_type"
    );
    let bad_hex = "12:r31.codec.v15:value5:bytes4:DEAD";
    assert_eq!(decode_value(bad_hex).unwrap_err().code, "codec_invalid_hex");
    let over_cap = "12:r31.codec.v15:value4:list5:99999";
    assert_eq!(
        decode_value(over_cap).unwrap_err().code,
        "codec_capacity_exceeded"
    );

    // 6. SemanticState & CheckpointStateSnapshot roundtrip + closure tamper check.
    let store = DurabilityStore::new(run);
    let st_enc = encode_semantic_state(store.state()).expect("encode state");
    let st_dec = decode_semantic_state(&st_enc).expect("decode state");
    assert_eq!(&st_dec, store.state());

    let snap = CheckpointStateSnapshot::create(
        1,
        "run-c",
        0,
        PlanPin {
            ir_digest_hex: "ir-hex".to_owned(),
            semantics_version: "af-sem-v1".to_owned(),
            max_task_attempts: 3,
        },
        0,
        JournalAnchor {
            journal_seq: 0,
            anchor_digest: internal_sha2(b"anchor/empty"),
        },
        store.state().clone(),
    );
    let cp_enc =
        encode_checkpoint_snapshot(1, af_reference_interpreter::REDUCER_CLOSURE_REVISION, &snap)
            .expect("encode cp");
    let cp_dec = decode_checkpoint_snapshot(&cp_enc).expect("decode cp");
    assert_eq!(cp_dec.turn_no, 1);
    assert_eq!(cp_dec.snapshot.state, snap.state);

    let mut bad_snap = snap;
    bad_snap.state_projection_digest[0] ^= 0xaa;
    let bad_cp_enc = encode_checkpoint_snapshot(
        1,
        af_reference_interpreter::REDUCER_CLOSURE_REVISION,
        &bad_snap,
    )
    .unwrap();
    assert_eq!(
        decode_checkpoint_snapshot(&bad_cp_enc).unwrap_err().code,
        "codec_closure_mismatch"
    );

    // 7. Historical R29 (REFERENCE_ONLY) and R30 (AUTHORITATIVE_R30) stores stay
    //    preserved and are NEVER auto-upgraded to R31.
    let legacy_root = sandbox("acc_c_legacy_preserve");
    let doc = load("workflow-output");
    let in_map = inputs(&[("topic", "legacy")]);
    let b29 = binding_for(&doc, "legacy-r29", &in_map);
    let mut s29 = DurableRunStore::open(&legacy_root, &b29).expect("open r29");
    s29.record_binding().expect("r29 binding");
    assert_eq!(s29.status().format, DURABLE_FORMAT_REFERENCE_ONLY);
    assert!(!s29.status().recoverable_semantic_replay);
    assert!(
        s29.ensure_r31_store_format().is_err(),
        "must not auto-upgrade R29"
    );
    let b30 = binding_for(&doc, "legacy-r30", &in_map);
    let mut s30 = DurableRunStore::open(&legacy_root, &b30).expect("open r30");
    s30.ensure_store_format().expect("r30 format");
    s30.record_binding().expect("r30 binding");
    assert_eq!(s30.status().format, DURABLE_FORMAT_AUTHORITATIVE);
    assert!(!s30.status().recoverable_semantic_replay);
    assert!(
        s30.ensure_r31_store_format().is_err(),
        "must not auto-upgrade R30"
    );
}

// ===========================================================================
// D. Pre-commit validation rejects illegal candidate facts BEFORE touching
//    disk: generation unchanged, original stream state preserved, idempotency
//    and conflict semantics intact without fake poisoning.
// ===========================================================================

#[test]
fn r31_d_precommit_validation_rejects_illegal_facts_with_zero_disk_mutation() {
    let root = sandbox("acc_d_precommit");
    let doc = load("workflow-output");
    let run_inputs = inputs(&[("topic", "granite")]);
    let binding = binding_for(&doc, "r31-precommit", &run_inputs);
    let mut store = DurableRunStore::open(&root, &binding).expect("open");
    store.ensure_r31_store_format().expect("r31 format");
    let history = DurableRunHistoryR31 {
        binding: binding.clone(),
        document_json: doc.export(),
        inputs: run_inputs.clone(),
        access: HistoricalAccessBinding {
            session_id: "sess-d".to_owned(),
            project_id: "proj-d".to_owned(),
            scope: "session_owner_readonly".to_owned(),
        },
    };
    let h_receipt = store.record_r31_history(&history).expect("record history");
    let gen_before = h_receipt.generation;
    let facts_before = store.facts().len();

    // 1. Same identity + same content → idempotent replay (generation unchanged).
    let replay_receipt = store
        .record_r31_history(&history)
        .expect("idempotent replay");
    assert_eq!(replay_receipt.outcome, "IDEMPOTENT_REPLAY_EXISTING_COMMIT");
    assert_eq!(replay_receipt.generation, gen_before);
    assert_eq!(store.facts().len(), facts_before);

    // 2. Same identity + different content → FactConflict BEFORE touching disk!
    let mut divergent_history = history.clone();
    divergent_history.access.scope = "tampered_scope".to_owned();
    let conflict = store
        .record_r31_history(&divergent_history)
        .expect_err("divergent content must conflict");
    assert!(matches!(conflict, DurableRunError::FactConflict(_)));
    assert_eq!(store.status().generation, gen_before);
    assert_eq!(store.facts().len(), facts_before);

    // 3. Out-of-order turn (turn 3 when expecting turn 1) → rejected BEFORE disk!
    let bad_turn = DurableTurnFactR31 {
        run_id: "r31-precommit".to_owned(),
        turn_no: 3,
        epoch: 0,
        state_version: 2,
        commit_digest_hex: "aa".repeat(32),
        external_seq: None,
        processed_seq: 0,
        projection_digest_hex: "bb".repeat(32),
        envelopes: Vec::new(),
        decisions: Vec::new(),
        commands: Vec::new(),
        checkpoint_encoded: None,
    };
    assert!(store.record_r31_turn(&bad_turn).is_err());
    assert_eq!(store.status().generation, gen_before);

    // 4. Forged decision (RunStarted listed as an internal decision) → rejected!
    let forged_env = af_durability::journal::JournalEventEnvelope {
        event_id: "evt/r31-precommit/0/1".to_owned(),
        event_key: "run-started".to_owned(),
        run_id: "r31-precommit".to_owned(),
        execution_epoch: 0,
        journal_seq: 1,
        event_type: "RunStarted",
        payload_schema_version: PAYLOAD_SCHEMA_VERSION_DRAFT,
        logical_time: None,
        source: "platform".to_owned(),
        target: String::new(),
        causation: None,
        payload: EventPayload::RunStarted,
        payload_digest: internal_sha2(&internal_payload_encoding(&EventPayload::RunStarted)),
        dedupe_digest: dedupe_digest("RunStarted", &DedupeInput("run-started".to_owned())),
        committed_at: None,
    };
    let forged_decision_turn = DurableTurnFactR31 {
        run_id: "r31-precommit".to_owned(),
        turn_no: 1,
        epoch: 0,
        state_version: 2,
        commit_digest_hex: "cc".repeat(32),
        external_seq: Some(1),
        processed_seq: 1,
        projection_digest_hex: "dd".repeat(32),
        envelopes: vec![forged_env.clone()],
        decisions: vec![(1, "run-started".to_owned())],
        commands: Vec::new(),
        checkpoint_encoded: None,
    };
    assert!(store.record_r31_turn(&forged_decision_turn).is_err());
    assert_eq!(store.status().generation, gen_before);

    // 5. Effect dispatch referencing an UNCOMMITTED Outbox CommandId → rejected!
    let forged_effect = DurableEffectRuntimeFactR31 {
        phase: "dispatch".to_owned(),
        run_id: "r31-precommit".to_owned(),
        epoch: 0,
        occurrence: "op1:".to_owned(),
        attempt: 1,
        invocation_id: "inv-forged".to_owned(),
        request_digest_hex: "11".repeat(32),
        adapter_id: "fake".to_owned(),
        implementation_digest: "22".repeat(32),
        profile_digest: String::new(),
        command_id_hex: "ff".repeat(32),
        outbox_state: "PENDING".to_owned(),
        outcome: "PENDING".to_owned(),
        detail: "forged".to_owned(),
    };
    assert!(store.record_r31_effect(&forged_effect).is_err());
    assert_eq!(store.status().generation, gen_before);

    // 6. Handle NOT poisoned and original stream state NOT lost: a valid Turn 1
    //    still commits cleanly and increments generation by exactly 1.
    let valid_turn_1 = DurableTurnFactR31 {
        run_id: "r31-precommit".to_owned(),
        turn_no: 1,
        epoch: 0,
        state_version: 2,
        commit_digest_hex: "ee".repeat(32),
        external_seq: Some(1),
        processed_seq: 1,
        projection_digest_hex: "12".repeat(32),
        envelopes: vec![forged_env],
        decisions: Vec::new(),
        commands: Vec::new(),
        checkpoint_encoded: None,
    };
    let ok_receipt = store
        .record_r31_turn(&valid_turn_1)
        .expect("valid turn must succeed after pre-commit refusals");
    assert_eq!(ok_receipt.generation, gen_before + 1);
    assert_eq!(store.status().mirrored_turns, 1);

    // Fresh disk view agrees 100% with in-memory facts and generation!
    let disk_view = DurableRunStore::open_view(&root, &binding).expect("open view");
    assert_eq!(disk_view.status().generation, ok_receipt.generation);
    assert_eq!(disk_view.facts().len(), store.facts().len());
}

// ===========================================================================
// E. CommitBlocked resource closure with a REAL active Worker facility lease
//    (within AF-R23B-WORKER-GRANT-001 finite latch): durable commit fails
//    while the worker is in flight -> active lease retained -> conservative
//    reclaim releases the worker lease cleanly; shutdown closes the facility
//    with zero orphaned leases.
// ===========================================================================

#[test]
fn r31_e_commit_blocked_active_worker_resource_closure() {
    if let Some(existing) = ExecutionFacility::global() {
        let _ = existing.close(2000);
    }
    let clock = MonotonicClock::system();
    let facility = ExecutionFacility::install_global(clock.clone()).expect("install facility");
    let root = sandbox("acc_e_worker_closure");
    let world = CompileWorld::load().expect("world");
    let doc = load("workflow-output");
    let run_inputs = inputs(&[("topic", "worker-closure")]);

    let latch = FiniteLatch::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut registry = AdapterRegistry::new();
    let config = json!({"mode": "latched"});
    let tool_adapter = Arc::new(LatchedToolAdapter {
        identity: AdapterIdentity {
            id: "latched-tool".to_owned(),
            version: "1.0.0".to_owned(),
            contract_pin: AdapterIdentity::pin_for("latched-tool", "1.0.0"),
            kind: AdapterKind::Tool,
            implementation_digest: af_composition::adapter_digest(&config),
            capabilities: vec!["pure".to_owned()],
        },
        latch: Arc::clone(&latch),
        calls: Arc::clone(&calls),
    });
    registry.register_tool(tool_adapter).expect("register tool");

    // Bind the workflow's tool component(s) to the latched tool adapter.
    let raw: serde_json::Value = serde_json::from_str(&doc.export()).unwrap();
    let mut binding_requests = Vec::new();
    for node in raw["nodes"].as_array().expect("nodes array") {
        let Some(component) = node.get("component").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let role = node
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("tool");
        binding_requests.push(AdapterBindingRequest {
            component,
            adapter_id: "latched-tool",
            role,
        });
    }
    assert!(!binding_requests.is_empty());
    let snapshot = registry.bind(&binding_requests).expect("bind adapters");
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let handler = AdapterHandler::new(&registry, snapshot)
        .expect("build handler")
        .with_host_clock(clock.clone())
        .with_deferred_effects(Arc::clone(&queue), Some(32))
        .with_execution_facility(Arc::clone(&facility));

    let mut repo = RunRepository::new(world.clone());
    repo.set_clock(clock);
    repo.set_historical_access_context("sess-e", "proj-e");
    repo.enable_durable_store(&root);
    let handle = repo
        .prepare_run(&doc, &run_inputs, Some("r31-worker-cb"))
        .expect("prepare");
    repo.start_driver_with_handler(&handle.run_id, Box::new(handler))
        .expect("start driver");

    // Drive until the latched tool worker is actively executing inside the facility.
    let mut entered = false;
    for _ in 0..24 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        if latch.wait_until_entered(Duration::from_millis(120)) {
            entered = true;
            break;
        }
        if view.terminal.is_some() {
            break;
        }
    }
    assert!(entered, "latched worker thread must enter active execution");
    let pending_before = repo
        .pending_effects(&handle.run_id)
        .expect("pending effects");
    assert!(
        !pending_before.is_empty(),
        "run must hold an active pending deferred effect"
    );
    let fv = facility.view();
    assert!(
        fv.executing_leases >= 1 || fv.unsettled_jobs >= 1,
        "global ExecutionFacility must count the active worker lease: {fv:?}"
    );

    // While the worker lease is STILL ACTIVE, advance the disk head via a second
    // writer so the completion turn commit fails with CAS conflict -> CommitBlocked!
    let binding = binding_for(&doc, &handle.run_id, &run_inputs);
    let mut second = DurableRunStore::open(&root, &binding).expect("second handle");
    second
        .record_resource(&DurableResourceEntry {
            kind: "grant".to_owned(),
            ledger_id: "g-worker-cas".to_owned(),
            reference: None,
            units: 1,
            scope: "trigger_commit_blocked".to_owned(),
        })
        .expect("second writer advances head");

    // Release the latch: the worker completes, the next advance commits the
    // completion turn — which hits the disk CAS -> CommitBlocked.
    latch.release();
    let mut hit_commit_blocked = false;
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(20));
        if repo.advance_run(&handle.run_id, 1).is_err() {
            hit_commit_blocked = true;
            break;
        }
    }
    assert!(
        hit_commit_blocked,
        "durable CAS conflict must move the run into CommitBlocked"
    );
    assert_eq!(repo.status_of(&handle.run_id).unwrap(), "commit_blocked");

    // CommitBlocked is fully queryable and refuses new business advance.
    let cb = repo
        .commit_blocked_status(&handle.run_id)
        .unwrap()
        .expect("cb status");
    let mem_turns_at_block = cb.committed_turns_in_memory;
    assert!(repo.advance_run(&handle.run_id, 4).is_err());

    // Conservatively reclaim active resources on CommitBlocked: must NOT advance
    // reducer turns or trigger auto-retries.
    let _reclaimed = repo
        .reclaim_commit_blocked_resources(&handle.run_id)
        .expect("reclaim commit_blocked");
    let cb_after = repo
        .commit_blocked_status(&handle.run_id)
        .unwrap()
        .expect("cb status after reclaim");
    assert_eq!(cb_after.committed_turns_in_memory, mem_turns_at_block);
    assert_eq!(cb_after.active_pending_effects, 0);

    // Shutdown cleanly; the facility closes with zero orphaned leases.
    repo.shutdown();
    let cleanup = facility.close(2000);
    assert!(
        cleanup.is_none(),
        "ExecutionFacility must close cleanly with zero leaked leases: {cleanup:?}"
    );
    assert!(facility.is_fully_shutdown());
}

// ===========================================================================
// F. Historical access authority: cross-session denial, forged grant, illegal
//    run ids, symlink escape, arbitrary RPC root refusal, unknown run, and
//    legal reopen via matching session/project or valid HistoricalAccessGrant.
// ===========================================================================

#[test]
fn r31_f_historical_access_authority_and_cross_session_denial() {
    let mut mgr = SessionManager::load().expect("session manager");
    let run_id = format!("r31-acc-f-{}", std::process::id());
    let run_sandbox = Path::new(af_composition::durable_run::DURABLE_STUDIO_R31_ROOT).join(&run_id);
    let _ = std::fs::remove_dir_all(&run_sandbox);

    // 1. Caller-supplied arbitrary durable root on RPC is refused!
    rpc(
        &mut mgr,
        json!({
            "op": "session.create",
            "params": {"session_id": "sess-alpha", "project_id": "proj-alpha"}
        }),
    )
    .expect("create sess-alpha");
    let (code, _) = rpc(
        &mut mgr,
        json!({
            "op": "run.durable.enable",
            "params": {"session_id": "sess-alpha", "root": "/tmp/evil-root"}
        }),
    )
    .expect_err("arbitrary root must be refused");
    assert_eq!(code, "durable_root_not_approved");

    // 2. Enable the governance-approved R31 sandbox and run a workflow in sess-alpha.
    rpc(
        &mut mgr,
        json!({
            "op": "run.durable.enable",
            "params": {"session_id": "sess-alpha"}
        }),
    )
    .expect("enable durable");
    let doc = load("workflow-output");
    let doc_val: serde_json::Value = serde_json::from_str(&doc.export()).unwrap();
    rpc(
        &mut mgr,
        json!({
            "op": "run.prepare",
            "params": {
                "session_id": "sess-alpha",
                "run_id": run_id,
                "document": doc_val,
                "inputs": {"topic": "access-control"}
            }
        }),
    )
    .expect("prepare");
    rpc(
        &mut mgr,
        json!({
            "op": "run.start",
            "params": {"session_id": "sess-alpha", "run_id": run_id}
        }),
    )
    .expect("start");

    // 3. Ordinary Session B (different session & project) CANNOT open sess-alpha's
    //    persisted payload using run_id alone!
    rpc(
        &mut mgr,
        json!({
            "op": "session.create",
            "params": {"session_id": "sess-beta", "project_id": "proj-beta"}
        }),
    )
    .expect("create sess-beta");
    for op in [
        "run.durable",
        "run.durable.facts",
        "run.durable.view",
        "run.durable.replay",
    ] {
        let (code, _) = rpc(
            &mut mgr,
            json!({
                "op": op,
                "params": {"session_id": "sess-beta", "run_id": run_id}
            }),
        )
        .expect_err("cross-session historical read must be denied");
        assert_eq!(
            code, "historical_access_denied",
            "op {op} must return historical_access_denied"
        );
    }

    // 4. Forged grant MUST be denied!
    let (code, _) = rpc(
        &mut mgr,
        json!({
            "op": "run.durable.view",
            "params": {
                "session_id": "sess-beta",
                "run_id": run_id,
                "grant": {
                    "grant_id": DURABLE_GRANT_R31_ID,
                    "run_id": run_id,
                    "session_id": "sess-alpha",
                    "project_id": "proj-alpha",
                    "store_identity": store_identity_for(&run_id),
                    "scope": "read_only_history_replay",
                    "token": "0000forged"
                }
            }
        }),
    )
    .expect_err("forged grant must be denied");
    assert_eq!(code, "historical_access_denied");

    // 5. Illegal run ids and unknown runs MUST be refused!
    for bad_id in ["../escape", "a/b", "a\\b", ".", "..", ""] {
        let (code, _) = rpc(
            &mut mgr,
            json!({
                "op": "run.durable.view",
                "params": {"session_id": "sess-alpha", "run_id": bad_id}
            }),
        )
        .expect_err("illegal run_id must be refused");
        assert_eq!(code, "durable_run_identity_rejected");
    }
    assert!(
        rpc(
            &mut mgr,
            json!({
                "op": "run.durable.view",
                "params": {"session_id": "sess-alpha", "run_id": "nonexistent-r31-run"}
            }),
        )
        .is_err()
    );

    // 6. Symlink escape at the sandbox root MUST be refused!
    #[cfg(unix)]
    {
        let escape_root = sandbox("acc_f_symlink");
        let outside = sandbox("acc_f_outside");
        let link_path = escape_root.join("escaped-run");
        std::os::unix::fs::symlink(&outside, &link_path).expect("create symlink");
        let err = DurableRunStore::open_view_authorized(
            &escape_root,
            "escaped-run",
            Some("sess-alpha"),
            Some("proj-alpha"),
            None,
        )
        .expect_err("symlink escape must be refused");
        assert!(matches!(err, DurableRunError::RunIdentityRejected(_)));
    }

    // 7. Legal grant issued by the owning session authorizes read-only reopen & replay!
    let grant = rpc(
        &mut mgr,
        json!({
            "op": "run.durable.grant",
            "params": {"session_id": "sess-alpha", "run_id": run_id}
        }),
    )
    .expect("issue grant");
    let view = rpc(
        &mut mgr,
        json!({
            "op": "run.durable.view",
            "params": {"session_id": "sess-beta", "run_id": run_id, "grant": grant.clone()}
        }),
    )
    .expect("authorized view succeeds");
    assert_eq!(view["restore"], "BLOCKED");
    assert_eq!(view["status"]["format"], DURABLE_FORMAT_R31);

    let replay = rpc(
        &mut mgr,
        json!({
            "op": "run.durable.replay",
            "params": {"session_id": "sess-beta", "run_id": run_id, "grant": grant}
        }),
    )
    .expect("authorized replay succeeds");
    assert_eq!(replay["handler_calls"], 0);
    assert_eq!(replay["cross_process_execution_restore"], "BLOCKED");
    assert_eq!(replay["registered_as_advanceable_run"], false);
}

// ===========================================================================
// G. Global persistent resource ledger (offline fixtures only): unique global
//    Grant ownership across runs & fresh reopen, OwnerGrant vs Batch (batch
//    never expands grant), last-quota CAS concurrency, duplicate/divergent
//    send, duplicate settlement, expiry, Unknown stays consumed, historical
//    26/5 preserved.
// ===========================================================================

#[test]
fn r31_g_global_persistent_resource_ledger_across_runs_and_reopen() {
    let root = sandbox("acc_g_global_ledger");

    let mut ledger = GlobalResourceLedgerStore::open(&root).expect("open global ledger");
    let grant_entry = GlobalLedgerEntry::OwnerGrant {
        grant_id: "grant-r31-offline-1".to_owned(),
        owner_authority: "owner:AF-R31-DURABLE-GRANT-001".to_owned(),
        limit_units: 5,
        expires_at_ms: 10_000,
        source: "offline_fixture".to_owned(),
    };
    let r1 = ledger.record(grant_entry.clone()).expect("register grant");
    assert_eq!(r1.outcome, "ORIGINAL_COMMIT");
    let r_dup = ledger.record(grant_entry).expect("idempotent grant");
    assert_eq!(r_dup.outcome, "IDEMPOTENT_REPLAY_EXISTING_COMMIT");
    assert_eq!(r_dup.generation, r1.generation);
    let conflict = ledger
        .record(GlobalLedgerEntry::OwnerGrant {
            grant_id: "grant-r31-offline-1".to_owned(),
            owner_authority: "owner:AF-R31-DURABLE-GRANT-001".to_owned(),
            limit_units: 99,
            expires_at_ms: 20_000,
            source: "second_run_attempt".to_owned(),
        })
        .expect_err("cannot re-register or expand an existing grant");
    assert!(matches!(conflict, DurableRunError::FactConflict(_)));

    // 2. Batch allocation carves out of the existing grant; NEVER expands it!
    ledger
        .record(GlobalLedgerEntry::BatchAllocation {
            grant_id: "grant-r31-offline-1".to_owned(),
            batch_id: "batch-run-1".to_owned(),
            run_id: "run-1".to_owned(),
            units: 3,
        })
        .expect("batch 1");
    ledger
        .record(GlobalLedgerEntry::BatchAllocation {
            grant_id: "grant-r31-offline-1".to_owned(),
            batch_id: "batch-run-2".to_owned(),
            run_id: "run-2".to_owned(),
            units: 2,
        })
        .expect("batch 2");
    let over_batch = ledger
        .record(GlobalLedgerEntry::BatchAllocation {
            grant_id: "grant-r31-offline-1".to_owned(),
            batch_id: "batch-overflow".to_owned(),
            run_id: "run-3".to_owned(),
            units: 1,
        })
        .expect_err("batch must not expand the original grant");
    assert!(matches!(over_batch, DurableRunError::LedgerRefused(_)));

    // 3. Reserve/send/settle + duplicate-send + double-settle + Unknown.
    ledger
        .record(GlobalLedgerEntry::Reserve {
            grant_id: "grant-r31-offline-1".to_owned(),
            batch_id: "batch-run-1".to_owned(),
            reservation_id: "res-1".to_owned(),
            run_id: "run-1".to_owned(),
            units: 2,
            at_ms: 1000,
        })
        .expect("reserve 2");
    let send_1 = GlobalLedgerEntry::Send {
        reservation_id: "res-1".to_owned(),
        send_id: "send-1".to_owned(),
        run_id: "run-1".to_owned(),
        units: 1,
        at_ms: 1100,
    };
    ledger.record(send_1.clone()).expect("send 1");
    let send_dup = ledger.record(send_1).expect("duplicate identical send");
    assert_eq!(send_dup.outcome, "IDEMPOTENT_REPLAY_EXISTING_COMMIT");
    assert!(matches!(
        ledger.record(GlobalLedgerEntry::Send {
            reservation_id: "res-1".to_owned(),
            send_id: "send-1".to_owned(),
            run_id: "run-1".to_owned(),
            units: 2,
            at_ms: 1100,
        }),
        Err(DurableRunError::FactConflict(_))
    ));
    ledger
        .record(GlobalLedgerEntry::Settle {
            reservation_id: "res-1".to_owned(),
            settlement_id: "settle-1".to_owned(),
            run_id: "run-1".to_owned(),
            actual_units: 1,
        })
        .expect("settle 1");
    assert!(matches!(
        ledger.record(GlobalLedgerEntry::Settle {
            reservation_id: "res-1".to_owned(),
            settlement_id: "settle-1-again".to_owned(),
            run_id: "run-1".to_owned(),
            actual_units: 1,
        }),
        Err(DurableRunError::LedgerRefused(_))
    ));

    ledger
        .record(GlobalLedgerEntry::Reserve {
            grant_id: "grant-r31-offline-1".to_owned(),
            batch_id: "batch-run-1".to_owned(),
            reservation_id: "res-unk".to_owned(),
            run_id: "run-1".to_owned(),
            units: 2,
            at_ms: 2000,
        })
        .expect("reserve unk");
    ledger
        .record(GlobalLedgerEntry::Unknown {
            reservation_id: "res-unk".to_owned(),
            unknown_id: "unk-1".to_owned(),
            run_id: "run-1".to_owned(),
            detail: "receipt_not_committed".to_owned(),
        })
        .expect("mark unknown");
    assert!(matches!(
        ledger.state().reservations["res-unk"].status,
        ReservationStatus::Unknown { .. }
    ));

    ledger
        .record(GlobalLedgerEntry::Reserve {
            grant_id: "grant-r31-offline-1".to_owned(),
            batch_id: "batch-run-2".to_owned(),
            reservation_id: "res-r2-a".to_owned(),
            run_id: "run-2".to_owned(),
            units: 1,
            at_ms: 3000,
        })
        .expect("reserve 1 on run-2");
    assert_eq!(
        ledger.state().remaining_grant_units("grant-r31-offline-1"),
        1
    );

    assert!(matches!(
        ledger.record(GlobalLedgerEntry::Reserve {
            grant_id: "grant-r31-offline-1".to_owned(),
            batch_id: "batch-run-2".to_owned(),
            reservation_id: "res-expired".to_owned(),
            run_id: "run-2".to_owned(),
            units: 1,
            at_ms: 10_000,
        }),
        Err(DurableRunError::LedgerRefused(_))
    ));

    // 4. Last-quota CAS concurrency: two independent handles race for the last unit.
    let mut handle_a = GlobalResourceLedgerStore::open(&root).expect("reopen handle A");
    let mut handle_b = GlobalResourceLedgerStore::open(&root).expect("reopen handle B");
    assert_eq!(
        handle_a
            .state()
            .remaining_grant_units("grant-r31-offline-1"),
        1
    );
    assert_eq!(
        handle_b
            .state()
            .remaining_grant_units("grant-r31-offline-1"),
        1
    );
    let win = handle_a
        .record(GlobalLedgerEntry::Reserve {
            grant_id: "grant-r31-offline-1".to_owned(),
            batch_id: "batch-run-2".to_owned(),
            reservation_id: "res-last-win".to_owned(),
            run_id: "run-2".to_owned(),
            units: 1,
            at_ms: 4000,
        })
        .expect("handle A wins the last quota");
    assert_eq!(win.outcome, "ORIGINAL_COMMIT");
    let lose = handle_b
        .record(GlobalLedgerEntry::Reserve {
            grant_id: "grant-r31-offline-1".to_owned(),
            batch_id: "batch-run-2".to_owned(),
            reservation_id: "res-last-lose".to_owned(),
            run_id: "run-2".to_owned(),
            units: 1,
            at_ms: 4001,
        })
        .expect_err("handle B must lose the P36 CAS race");
    assert!(matches!(lose, DurableRunError::Backend(_)));

    // 5. Fresh reopen (simulated new process): quota is 0 (never refreshed);
    //    historical conservative aggregates 26/5 preserved.
    let fresh = GlobalResourceLedgerStore::open(&root).expect("fresh reopen");
    assert_eq!(
        fresh.state().remaining_grant_units("grant-r31-offline-1"),
        0
    );
    assert_eq!(fresh.state().historical_provider_conservative_total, 26);
    assert_eq!(fresh.state().historical_mcp_verified_total, 5);
}

// ===========================================================================
// H. Authorized TRUE CROSS-PROCESS read-only semantic Replay: Process A runs
//    real workflows (normal, loop/Iterate, Retry + failure, failed-terminal)
//    and drops all in-memory state; Process B (`af-replay-r31` child OS
//    process) reads from disk, verifies the grant, decodes full facts, and
//    replays every turn via the SAME Reference Interpreter & Reducer with
//    ZERO handler/model/tool/worker/provider/MCP calls.
// ===========================================================================

#[test]
fn r31_h_cross_process_semantic_replay_zero_handlers_and_complex_flows() {
    let root = sandbox("acc_h_cross_process");
    let world = CompileWorld::load().expect("world");
    let replay_bin = env!("CARGO_BIN_EXE_af-replay-r31");

    let scenarios: Vec<(&str, &str, BTreeMap<String, String>, bool)> = vec![
        (
            "workflow-output",
            "r31-cp-basic",
            inputs(&[("topic", "nebula")]),
            false,
        ),
        (
            "dynamic-foreach",
            "r31-cp-loop",
            inputs(&[("topic", "alpha,beta")]),
            false,
        ),
        (
            "retry-handle-exhaust",
            "r31-cp-retry",
            inputs(&[("topic", "storm")]),
            true,
        ),
        (
            "workflow-output-failed",
            "r31-cp-fail",
            inputs(&[("topic", "fault")]),
            false,
        ),
    ];

    for (wf_name, run_id, run_inputs, fail_first) in scenarios {
        let doc = load(wf_name);
        let run_sandbox = root.join(run_id);
        let _ = std::fs::remove_dir_all(&run_sandbox);
        let (live_turns, live_proj, live_outcome, grant) = {
            let mut repo = RunRepository::new(world.clone());
            repo.set_historical_access_context("sess-proc-a", "proj-proc-a");
            repo.enable_durable_store(&root);
            let h = repo
                .prepare_run(&doc, &run_inputs, Some(run_id))
                .expect("prepare");
            if fail_first {
                let calls = Arc::new(AtomicUsize::new(0));
                repo.start_driver_with_handler(
                    &h.run_id,
                    Box::new(CountingHandler {
                        calls,
                        fail_first: true,
                    }),
                )
                .expect("start driver");
                repo.advance_run(&h.run_id, 64)
                    .expect("advance to terminal");
            } else {
                repo.start_run(&h.run_id).expect("start run");
            }
            let report = repo.report(&h.run_id).expect("report");
            let grant = repo.issue_historical_grant(&h.run_id).expect("grant");
            (
                report.turns,
                report.live_projection_hex.clone(),
                report.workflow_outcome.clone(),
                grant,
            )
            // `repo` is DROPPED here: zero Process A memory survives!
        };

        let grant_json = json!({
            "grant_id": grant.grant_id,
            "run_id": grant.run_id,
            "session_id": grant.session_id,
            "project_id": grant.project_id,
            "store_identity": grant.store_identity,
            "scope": grant.scope,
            "token": grant.token,
            "host_capability": grant.host_capability,
        })
        .to_string();

        // Spawn a REAL separate OS process (Process B: `af-replay-r31`)!
        let output = Command::new(replay_bin)
            .args([
                "--root",
                root.to_str().unwrap(),
                "--run-id",
                run_id,
                "--grant-json",
                &grant_json,
            ])
            .output()
            .expect("spawn af-replay-r31");
        let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
        assert!(
            output.status.success(),
            "Process B replay failed for {wf_name}: stdout={stdout} stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_str(&stdout).expect("json report");
        assert_eq!(report["ok"], true);
        assert_ne!(
            report["pid"].as_u64().unwrap(),
            u64::from(std::process::id()),
            "Process B must be a distinct OS process"
        );
        assert_eq!(report["grant_id"], DURABLE_GRANT_R31_ID);
        assert_eq!(report["format"], DURABLE_FORMAT_R31);
        assert_eq!(report["turns_replayed"].as_u64().unwrap(), live_turns);
        assert_eq!(report["final_projection_hex"].as_str().unwrap(), live_proj);
        assert_eq!(
            report["workflow_outcome"].as_str().map(str::to_owned),
            live_outcome
        );
        assert_eq!(report["handler_calls"], 0);
        assert_eq!(report["provider_calls"], 0);
        assert_eq!(report["mcp_calls"], 0);
        assert_eq!(report["cross_process_execution_restore"], "BLOCKED");
        assert_eq!(report["registered_as_advanceable_run"], false);
        assert!(
            report["per_turn"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["projection_matches"] == true),
            "every per-turn projection must match in {wf_name}"
        );
        assert!(
            !report["checkpoints_checked"].as_array().unwrap().is_empty(),
            "checkpoints must be verified in {wf_name}"
        );
    }

    // Negative check: Process B WITHOUT a grant MUST fail closed!
    let denied = Command::new(replay_bin)
        .args(["--root", root.to_str().unwrap(), "--run-id", "r31-cp-basic"])
        .output()
        .expect("spawn denied");
    assert!(!denied.status.success());
    let denied_json: serde_json::Value =
        serde_json::from_slice(&denied.stdout).expect("denied json");
    assert_eq!(denied_json["ok"], false);
    assert!(
        denied_json["error"]
            .as_str()
            .unwrap()
            .contains("historical_access_denied")
    );
}

// ===========================================================================
// I. Checkpoint & Tail reconstruction: intermediate checkpoint (tail > 0),
//    multiple turns sharing one cursor, terminal checkpoint (empty tail == 0),
//    corrupted checkpoint refused under StrictRefuseInvalid, and legal full-
//    replay fallback ONLY when explicitly allowed; tampered snapshot refused
//    by store pre-commit validation.
// ===========================================================================

#[test]
fn r31_i_checkpoint_tail_equivalence_shared_cursor_and_corrupted_checkpoint() {
    let root = sandbox("acc_i_checkpoint_tail");
    let world = CompileWorld::load().expect("world");
    let doc = load("dynamic-foreach");
    let run_inputs = inputs(&[("topic", "one,two")]);
    let run_id = "r31-cp-tail";
    let replay_bin = env!("CARGO_BIN_EXE_af-replay-r31");

    let grant = {
        let mut repo = RunRepository::new(world.clone());
        repo.set_historical_access_context("sess-i", "proj-i");
        repo.enable_durable_store(&root);
        let h = repo
            .prepare_run(&doc, &run_inputs, Some(run_id))
            .expect("prepare");
        repo.start_driver_with_handler(
            &h.run_id,
            Box::new(OneWaitDeferredHandler { parked_once: false }),
        )
        .expect("start driver");
        repo.advance_run(&h.run_id, 64)
            .expect("advance to terminal");
        repo.issue_historical_grant(&h.run_id).expect("grant")
    };

    // Inspect decoded R31 turns & checkpoints from disk.
    let view = DurableRunStore::open_view_authorized(&root, run_id, None, None, Some(&grant))
        .expect("open view");
    let mut encoded_checkpoints: Vec<(u64, u64, String)> = Vec::new();
    let mut cursors_count: BTreeMap<u64, usize> = BTreeMap::new();
    for fact in view.facts() {
        if fact.fact_kind == FACT_KIND_R31_TURN {
            let t = parse_r31_turn(&fact.material).expect("parse r31 turn");
            *cursors_count.entry(t.processed_seq).or_insert(0) += 1;
            if let Some(cp) = t.checkpoint_encoded {
                encoded_checkpoints.push((t.turn_no, t.processed_seq, cp));
            }
        } else if fact.fact_kind == FACT_KIND_R31_CHECKPOINT {
            let cp = parse_r31_checkpoint(&fact.material).expect("parse r31 cp");
            encoded_checkpoints.push((cp.turn_no, cp.journal_cursor, cp.encoded_snapshot));
        }
    }
    assert!(
        encoded_checkpoints.len() >= 3,
        "expected intermediate + terminal checkpoints"
    );
    let shared_cursor = cursors_count
        .iter()
        .find(|(_, count)| **count >= 2)
        .map(|(cursor, _)| *cursor);
    assert!(
        shared_cursor.is_some(),
        "dynamic-foreach must include multiple turns sharing one journal cursor"
    );

    // Full read-only replay verifies EVERY checkpoint (intermediate, shared-cursor,
    // terminal with empty tail == 0) against full semantic replay.
    let full = replay_store_read_only(&world, &root, run_id, None, None, Some(&grant))
        .expect("full replay");
    assert!(full.scheduling_turns_replayed >= 1);
    assert!(
        full.checkpoints_checked
            .iter()
            .any(|c| c.tail_turns_replayed > 0 && c.matches_full_replay),
        "must verify an intermediate checkpoint with non-empty tail"
    );
    assert!(
        full.checkpoints_checked
            .iter()
            .any(|c| c.tail_turns_replayed == 0 && c.matches_full_replay),
        "must verify a terminal checkpoint with empty tail"
    );

    // Corrupted checkpoint through Process B:
    let (_turn_no, _cursor, good_cp) = &encoded_checkpoints[1];
    let corrupted_cp = format!("{}X", &good_cp[..good_cp.len() - 1]);
    let grant_json = json!({
        "grant_id": grant.grant_id,
        "run_id": grant.run_id,
        "session_id": grant.session_id,
        "project_id": grant.project_id,
        "store_identity": grant.store_identity,
        "scope": grant.scope,
        "token": grant.token,
    })
    .to_string();

    // 1. Strict mode (default): corrupted checkpoint MUST be rejected!
    let strict_out = Command::new(replay_bin)
        .args([
            "--root",
            root.to_str().unwrap(),
            "--run-id",
            run_id,
            "--grant-json",
            &grant_json,
            "--checkpoint-encoded",
            &corrupted_cp,
        ])
        .output()
        .expect("spawn strict");
    assert!(
        !strict_out.status.success(),
        "strict mode must reject a corrupted checkpoint"
    );

    // 2. Explicit fallback contract: corrupt checkpoint recorded + verified full replay.
    let fallback_out = Command::new(replay_bin)
        .args([
            "--root",
            root.to_str().unwrap(),
            "--run-id",
            run_id,
            "--grant-json",
            &grant_json,
            "--checkpoint-encoded",
            &corrupted_cp,
            "--allow-checkpoint-fallback",
        ])
        .output()
        .expect("spawn fallback");
    assert!(
        fallback_out.status.success(),
        "legal fallback must succeed: {}",
        String::from_utf8_lossy(&fallback_out.stdout)
    );
    let fb_json: serde_json::Value =
        serde_json::from_slice(&fallback_out.stdout).expect("fallback json");
    assert_eq!(fb_json["fell_back_to_full_replay"], true);
    assert!(fb_json["rejected_reason"].as_str().is_some());
    assert_eq!(fb_json["matches_full_replay"], true);
    assert_eq!(fb_json["final_projection_hex"], full.final_projection_hex);

    // 3. In-library helper: the good intermediate checkpoint verifies directly.
    let good_ev = verify_checkpoint_tail_from_encoded(
        &world,
        &root,
        run_id,
        None,
        None,
        Some(&grant),
        good_cp,
        CheckpointFallbackPolicy::StrictRefuseInvalid,
    )
    .expect("good intermediate checkpoint");
    assert!(good_ev.matches_full_replay);
    assert!(!good_ev.fell_back_to_full_replay);

    // 4. A snapshot with a tampered projection closure is refused by the store's
    //    pre-commit validation (generation unchanged).
    let mut decoded_good = decode_checkpoint_snapshot(good_cp).expect("decode good");
    decoded_good.snapshot.state_projection_digest[0] ^= 0xff;
    let tampered_snap = encode_checkpoint_snapshot(
        decoded_good.turn_no,
        &decoded_good.reducer_revision,
        &decoded_good.snapshot,
    )
    .unwrap();
    let mut reopen_store =
        DurableRunStore::open(&root, &binding_for(&doc, run_id, &run_inputs)).expect("reopen");
    let gen_before = reopen_store.status().generation;
    let bad_cp_fact = DurableCheckpointFactR31 {
        run_id: run_id.to_owned(),
        turn_no: decoded_good.turn_no,
        journal_cursor: decoded_good.snapshot.processed_journal_seq,
        encoded_snapshot: tampered_snap,
    };
    assert!(reopen_store.record_r31_checkpoint(&bad_cp_fact).is_err());
    assert_eq!(reopen_store.status().generation, gen_before);
}
