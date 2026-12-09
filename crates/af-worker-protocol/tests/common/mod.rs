//! Shared P6 test fixtures: the P5 SEQUENCE(INVOKE A, INVOKE B) scenario
//! plus the full P6 harness (P5 store + handler, P6 controller/scheduler/
//! workers/permit issuer/ledgers). Every canonical transition is driven
//! through the P5 gate — the worker side never touches the journal.

// Shared across several test binaries; per-binary dead-code analysis is a
// false positive here.
#![allow(dead_code)]
//!
//! Fixture documents are leaked for the test process lifetime (bounded
//! set), which makes the plan input `&'static` without lifetime games.

use af_durability::{
    AttemptExecutionGeneration, CommandDispatchGeneration, DedupeInput, DispatchOutcome,
    DurabilityStore, ExecutionEpoch, ExternalSemanticCandidate, JournalWriterFence, PlanPin,
    RunIdentity, SimulatedHandler, TurnCommitOutcome, build_verified_proposal,
    journal::internal_sha2,
};
use af_ir::{ComputationId, SemanticIrDocument};
use af_reference_interpreter::{
    CommandPayload, EventPayload, ReferenceProfile, TerminalOutcome, plan::ReferencePlanInput,
};
use af_semantic::TypeSchemaUniverse;
use af_worker_protocol::{
    AttemptController, AttemptExecutionLease, AttemptId, FakeScheduler, FakeWorker, InvocationId,
    OutcomeLedger, PermitIssuer, StartPermit, WorkerId,
};
use std::collections::BTreeMap;

pub const SEMANTICS_VERSION: &str = "agentflow.root-export-checker@8";
pub const RUN_ID: &str = "run-p6-1";

/// SEQUENCE(INVOKE A, INVOKE B) — the minimal success chain (P4/P5 fixture).
pub fn sequence_two_invokes_document() -> SemanticIrDocument {
    const INV_A: &str = r#"{"id": 2, "outputs": [{"port_no": 1, "value_slot": 3}], "body": {"invoke": {"contract": 1, "inputs": [], "resources": []}}}"#;
    const INV_B: &str = r#"{"id": 3, "outputs": [], "body": {"invoke": {"contract": 1, "inputs": [], "resources": []}}}"#;
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [
            {{"id": 1, "body": {{"primitive": "int64"}}}},
            {{"id": 2, "body": {{"primitive": "bool"}}}}
          ],
          "values": [
            {{"id": 1, "type": 1}},
            {{"id": 2, "type": 2}},
            {{"id": 3, "type": 1}}
          ],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [
            {{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}
          ],
          "run_parameters": [
            {{"id": 1, "name": "limit", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "flag", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [{{"name": "done", "expression": 2}}],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"sequence": {{"children": [2, 3]}}}}}},
            {INV_A},
            {INV_B}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

/// The pinned plan over a leaked fixture document set (test-scoped).
pub fn pinned_plan() -> (PlanPin, ReferencePlanInput<'static, 'static>) {
    let document: &'static SemanticIrDocument =
        Box::leak(Box::new(sequence_two_invokes_document()));
    let fixture_schema =
        include_str!("../../../../spec/conformance/semantic-core/schema-universe.afidl");
    let compiled = af_idl::compile(fixture_schema).expect("fixture schema compiles");
    let universe: &'static TypeSchemaUniverse = Box::leak({
        let mut universe = TypeSchemaUniverse::new();
        universe
            .insert_compiled(&compiled)
            .expect("fixture registers");
        Box::new(universe)
    });
    let plan = ReferencePlanInput::new(
        document,
        universe,
        ReferenceProfile {
            semantics_version: SEMANTICS_VERSION.to_owned(),
            max_task_attempts: 2,
        },
    )
    .expect("fixture plan validates");
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root");
    let read_normative = |name: &str| {
        std::fs::read_to_string(repo_root.join("spec/idl").join(name))
            .unwrap_or_else(|error| panic!("cannot read spec/idl/{name}: {error}"))
    };
    let module_set: &'static af_idl::CompiledModuleSet = Box::leak(Box::new(
        af_idl::compile_module_set(&[
            (
                "semantic-core.afidl".to_owned(),
                read_normative("semantic-core.afidl"),
            ),
            (
                "semantic-ir.afidl".to_owned(),
                read_normative("semantic-ir.afidl"),
            ),
        ])
        .expect("the normative module set compiles"),
    ));
    let ir_digest = document.digest(module_set).expect("fixture IR digest");
    (
        PlanPin {
            ir_digest_hex: ir_digest.hex().to_owned(),
            semantics_version: SEMANTICS_VERSION.to_owned(),
            max_task_attempts: 2,
        },
        plan,
    )
}

/// One attempt under test: occurrence key + ordinal + derived ids.
#[derive(Debug, Clone)]
pub struct AttemptFlow {
    pub invocation: InvocationId,
    pub attempt: AttemptId,
    pub ordinal: u32,
    pub occurrence_key: String,
}

impl AttemptFlow {
    /// The flow for one invocation/ordinal over one occurrence.
    #[must_use]
    pub fn new(invocation: &InvocationId, ordinal: u32, occurrence_key: &str) -> Self {
        Self {
            attempt: AttemptController::attempt_id(invocation, ordinal),
            invocation: invocation.clone(),
            ordinal,
            occurrence_key: occurrence_key.to_owned(),
        }
    }

    /// The flow derived from just the occurrence key (invocation id derived
    /// by the canonical rule; ordinal 1).
    #[must_use]
    pub fn new_by_key(occurrence_key: &str) -> Self {
        let invocation = InvocationId(format!("{RUN_ID}/invocation/{occurrence_key}"));
        Self::new(&invocation, 1, occurrence_key)
    }

    /// The P4 occurrence of this attempt's computation.
    #[must_use]
    pub fn occurrence(&self) -> af_reference_interpreter::ComputationOccurrence {
        let (op, step) = parse_occurrence_key(&self.occurrence_key);
        af_reference_interpreter::ComputationOccurrence::root(ComputationId::from_raw(op))
            .child(step)
    }

    /// The canonical candidate key prefix for this attempt.
    #[must_use]
    pub fn fact_key(&self, kind: &str) -> String {
        format!("{kind}/{}", self.attempt.0)
    }
}

/// Queries the canonical started fact for one flow (P5 store witness).
#[must_use]
pub fn canonical_started_fact_public(
    h: &Harness,
    flow: &AttemptFlow,
) -> Option<(af_worker_protocol::StartedFactRef, u64)> {
    af_worker_protocol::barrier::canonical_started_fact(
        &h.store,
        &h.store.run().clone(),
        &af_worker_protocol::AttemptBinding::new(flow.invocation.clone(), flow.attempt.clone()),
        Some(&flow.occurrence_key),
        flow.ordinal,
    )
}

/// Parses `opN:branch.M` into (N, Branch(M)) — the fixture key shape.
#[must_use]
pub fn parse_occurrence_key(key: &str) -> (u32, af_reference_interpreter::OccurrenceStep) {
    let (op, step) = key.split_once(':').expect("occurrence key shape");
    let op = op.trim_start_matches("op").parse().expect("op id");
    let step = step
        .trim_start_matches("branch.")
        .parse()
        .expect("branch index");
    (op, af_reference_interpreter::OccurrenceStep::Branch(step))
}

/// The full P6 harness over the P5 store.
pub struct Harness {
    pub store: DurabilityStore,
    pub fence: JournalWriterFence,
    pub plan: ReferencePlanInput<'static, 'static>,
    pub plan_pin: PlanPin,
    pub handler: SimulatedHandler,
    pub dispatch_gen: CommandDispatchGeneration,
    pub controller: AttemptController,
    pub scheduler: FakeScheduler,
    pub workers: BTreeMap<WorkerId, FakeWorker>,
    pub issuer: PermitIssuer,
    pub outcomes: OutcomeLedger,
    pub invocation: InvocationId,
    /// Attempts with a durable cancel tombstone (handler-side FSM mirror).
    pub cancel_tombstones: std::collections::BTreeSet<AttemptId>,
    turn_no: u64,
}

impl Harness {
    /// The next turn number.
    pub fn next_turn(&mut self) -> u64 {
        self.turn_no += 1;
        self.turn_no
    }

    /// The worker by id (panics on unknown id — test bug).
    pub fn worker(&mut self, worker: &WorkerId) -> &mut FakeWorker {
        self.workers.get_mut(worker).expect("registered worker")
    }
}

/// Boots the canonical scenario: P5 RunStarted turn committed; P6
/// controller/scheduler/workers ready. Child A is in `Preparing`.
#[must_use]
pub fn boot() -> Harness {
    let (plan_pin, plan) = pinned_plan();
    let mut store = DurabilityStore::new(RunIdentity {
        run_id: RUN_ID.to_owned(),
        epoch: ExecutionEpoch(0),
    });
    store.initialize_run().expect("RunStarted appended");
    store.acquire_ownership("owner-1").expect("first owner");
    let fence = store.current_fence().expect("owner fence");
    let (proposal, _outcome) =
        build_verified_proposal(&store, &plan, &fence, 1, Some(1)).expect("bootstrap turn");
    match store
        .commit_turn(&fence, proposal)
        .expect("bootstrap commit")
    {
        TurnCommitOutcome::Committed(_) => {}
        TurnCommitOutcome::IdempotentDuplicate(record) => panic!(
            "bootstrap turn must be a fresh commit, got idempotent duplicate of {:?}",
            record.turn
        ),
    }
    let workers: std::collections::BTreeMap<WorkerId, FakeWorker> = ["worker-1", "worker-2"]
        .iter()
        .map(|name| {
            (
                WorkerId((*name).to_owned()),
                FakeWorker::new(WorkerId((*name).to_owned())),
            )
        })
        .collect();
    let invocation = InvocationId(format!("{RUN_ID}/invocation/op2:branch.0"));
    Harness {
        store,
        fence,
        plan,
        plan_pin,
        handler: SimulatedHandler::default(),
        dispatch_gen: CommandDispatchGeneration(1),
        controller: AttemptController::for_run(
            RunIdentity {
                run_id: RUN_ID.to_owned(),
                epoch: ExecutionEpoch(0),
            },
            4,
        ),
        scheduler: FakeScheduler::over(
            vec![
                WorkerId("worker-1".to_owned()),
                WorkerId("worker-2".to_owned()),
            ],
            4,
        ),
        workers,
        issuer: PermitIssuer::default(),
        outcomes: OutcomeLedger::default(),
        invocation,
        cancel_tombstones: std::collections::BTreeSet::new(),
        turn_no: 1,
    }
}

/// One owner-side canonical cycle: ingress → gate admit → verified turn.
pub fn submit_fact(h: &mut Harness, key: &str, payload: EventPayload) -> u64 {
    let candidate = ExternalSemanticCandidate {
        run_id: RUN_ID.to_owned(),
        source: "worker-protocol".to_owned(),
        target: String::new(),
        execution_epoch: ExecutionEpoch(0),
        event_key: key.to_owned(),
        payload,
        dedupe: DedupeInput(format!("dedupe/{key}")),
    };
    let order = h.store.offer_candidate(candidate).expect("ingress");
    let admission = h
        .store
        .admit_candidate(&h.fence, order)
        .expect("gate admits");
    let seq = match admission {
        af_durability::AppendOutcome::Accepted { journal_seq, .. } => journal_seq,
        af_durability::AppendOutcome::Duplicate { journal_seq } => {
            panic!("scenario expects a fresh acceptance, got duplicate at {journal_seq}")
        }
    };
    let turn = h.next_turn();
    let (proposal, _outcome) =
        build_verified_proposal(&h.store, &h.plan, &h.fence, turn, Some(seq))
            .expect("turn proposal");
    match h
        .store
        .commit_turn(&h.fence, proposal)
        .expect("turn commits")
    {
        TurnCommitOutcome::Committed(_) => {}
        TurnCommitOutcome::IdempotentDuplicate(record) => panic!(
            "scenario expects a fresh commit, got idempotent duplicate of {:?}",
            record.turn
        ),
    }
    seq
}

/// Offers a candidate WITHOUT admitting it (durable ingress only —
/// used by the "candidate enqueued is not a fact" tests).
pub fn offer_only(h: &mut Harness, key: &str, payload: EventPayload) -> u64 {
    let candidate = ExternalSemanticCandidate {
        run_id: RUN_ID.to_owned(),
        source: "worker-protocol".to_owned(),
        target: String::new(),
        execution_epoch: ExecutionEpoch(0),
        event_key: key.to_owned(),
        payload,
        dedupe: DedupeInput(format!("dedupe/{key}")),
    };
    h.store.offer_candidate(candidate).expect("ingress")
}

/// A no-event scheduling turn (drives scheduling commands).
pub fn scheduling_turn(h: &mut Harness) {
    let turn = h.next_turn();
    let (proposal, _outcome) = build_verified_proposal(&h.store, &h.plan, &h.fence, turn, None)
        .expect("scheduling proposal");
    match h
        .store
        .commit_turn(&h.fence, proposal)
        .expect("scheduling commit")
    {
        TurnCommitOutcome::Committed(_) => {}
        TurnCommitOutcome::IdempotentDuplicate(record) => panic!(
            "scenario expects a fresh commit, got idempotent duplicate of {:?}",
            record.turn
        ),
    }
}

/// Dispatches one committed outbox command through the P5 handler and
/// records its ACK.
pub fn dispatch_and_accept(h: &mut Harness) -> Vec<(String, String)> {
    let command_ids: Vec<_> = h.store.outbox().entries.keys().copied().collect();
    let mut acked = Vec::new();
    for command_id in command_ids {
        let entry = h.store.outbox().entries.get(&command_id).unwrap().clone();
        if !matches!(
            entry.state,
            af_durability::OutboxEntryState::Pending
                | af_durability::OutboxEntryState::RetryableTransport
        ) {
            continue;
        }
        let DispatchOutcome::Dispatched(delivery) = h
            .store
            .dispatch_command(&h.fence, h.dispatch_gen, &command_id)
            .expect("claim")
        else {
            continue;
        };
        let ack = h
            .handler
            .accept(&command_id, entry.command_type, &entry.slot, h.dispatch_gen);
        h.store
            .ack_delivery(&h.fence, delivery.delivery_id, ack)
            .expect("ack recorded");
        acked.push((entry.command_type.to_owned(), entry.slot.0));
    }
    acked
}

/// Drives child A to the point where `ScheduleTaskAttempt` is committed in
/// the outbox and accepted by the handler; returns the flow.
pub fn schedule_attempt(h: &mut Harness, occurrence_key: &str) -> AttemptFlow {
    // Preparation command (from boot or from the previous attempt's
    // terminal turn) → preparation outcome candidate → scheduling turn →
    // ScheduleTaskAttempt command → handler acceptance.
    dispatch_and_accept(h);
    let (op, step) = parse_occurrence_key(occurrence_key);
    let occurrence =
        af_reference_interpreter::ComputationOccurrence::root(ComputationId::from_raw(op))
            .child(step);
    let invocation = InvocationId(format!("{RUN_ID}/invocation/{occurrence_key}"));
    submit_fact(
        h,
        &format!("prep/{occurrence_key}"),
        EventPayload::InvocationPreparationOutcome {
            occurrence,
            ready: true,
        },
    );
    scheduling_turn(h);
    let acked = dispatch_and_accept(h);
    assert!(
        acked.iter().any(|(kind, _)| kind == "ScheduleTaskAttempt"),
        "a ScheduleTaskAttempt command must be accepted, got {acked:?}"
    );
    // Find the accepted command's ordinal from the outbox entries.
    let ordinal = h
        .store
        .outbox()
        .entries
        .values()
        .filter_map(|entry| match &entry.payload {
            CommandPayload::ScheduleTaskAttempt { attempt, .. }
                if entry.command_type == "ScheduleTaskAttempt" =>
            {
                Some(*attempt)
            }
            _ => None,
        })
        .max()
        .expect("schedule command present");
    let flow = AttemptFlow::new(&invocation, ordinal, occurrence_key);
    // P6: ticket from the committed outbox command (handler accepted it).
    let command_hex = h
        .store
        .outbox()
        .entries
        .iter()
        .find(|(_, entry)| {
            entry.command_type == "ScheduleTaskAttempt"
                && matches!(
                    &entry.payload,
                    CommandPayload::ScheduleTaskAttempt { attempt, .. } if *attempt == ordinal
                )
        })
        .map(|(id, _)| id.hex())
        .expect("command id");
    let payload = CommandPayload::ScheduleTaskAttempt {
        occurrence: occurrence_of_key(occurrence_key),
        attempt: ordinal,
    };
    h.controller
        .accept_schedule(command_hex, invocation.clone(), &payload)
        .expect("ticket accepted");
    flow
}

/// The occurrence for an `opN:branch.M` key.
#[must_use]
pub fn occurrence_of_key(key: &str) -> af_reference_interpreter::ComputationOccurrence {
    let (op, step) = parse_occurrence_key(key);
    af_reference_interpreter::ComputationOccurrence::root(ComputationId::from_raw(op)).child(step)
}

/// Places the attempt (controller generation + lease + scheduler placement)
/// and builds the envelope; runs the worker prepare gate.
pub fn place_and_prepare(
    h: &mut Harness,
    flow: &AttemptFlow,
) -> (WorkerId, af_worker_protocol::AttemptEnvelope) {
    let generation = h
        .controller
        .allocate_generation(&flow.attempt)
        .expect("generation allocated");
    let placement = h
        .scheduler
        .place(
            &af_worker_protocol::AttemptBinding::new(flow.invocation.clone(), flow.attempt.clone()),
            generation,
        )
        .expect("placed");
    let lease = h
        .controller
        .issue_lease(&flow.attempt, placement.worker.clone(), generation)
        .expect("lease issued");
    let envelope = build_envelope(h, flow, &lease, generation);
    let view = worker_view(h, flow);
    let worker = h.worker(&placement.worker);
    let checks = worker.prepare(&envelope, &view).expect("prepare passes");
    assert_eq!(checks.len(), 8, "all eight prepare checks ran");
    (placement.worker.clone(), envelope)
}

/// The worker's protocol view of one attempt (controller + semantic truth).
#[must_use]
pub fn worker_view(h: &Harness, flow: &AttemptFlow) -> af_worker_protocol::WorkerView {
    let occurrence = flow.occurrence();
    let attempt_terminal = h
        .store
        .state()
        .instance(&occurrence)
        .is_some_and(|instance| {
            instance.lifecycle == af_reference_interpreter::LifecyclePhase::Terminal
        });
    af_worker_protocol::WorkerView {
        current_generation: h
            .controller
            .current_generation(&flow.attempt)
            .expect("generation allocated"),
        fenced_generations: h.controller.fenced_generations(&flow.attempt),
        cancel_tombstoned: h.cancel_tombstones.contains(&flow.attempt),
        attempt_terminal,
    }
}

/// Builds the internal test envelope for one attempt.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn build_envelope(
    h: &Harness,
    flow: &AttemptFlow,
    lease: &AttemptExecutionLease,
    _generation: AttemptExecutionGeneration,
) -> af_worker_protocol::AttemptEnvelope {
    af_worker_protocol::AttemptEnvelope {
        protocol_version: 1,
        run: h.store.run().clone(),
        binding: af_worker_protocol::AttemptBinding::new(
            flow.invocation.clone(),
            flow.attempt.clone(),
        ),
        occurrence_key: flow.occurrence_key.clone(),
        attempt_ordinal: flow.ordinal,
        contract: af_worker_protocol::TaskContractRef {
            contract_id: 1,
            digest_hex: "a".repeat(64),
            implementation_ref: "impl://fixture-component-1".to_owned(),
        },
        input_ref: None,
        execution_requirements: vec!["fixture-cpu:1".to_owned()],
        authority_refs: vec!["test-authority/delegation-1".to_owned()],
        resource_refs: vec!["test-resource/handle-1".to_owned()],
        credential_requirements: vec!["test-credential/label-1".to_owned()],
        recovery_class: af_worker_protocol::RecoveryClass::KeyedIdempotent,
        deadline_heartbeat: af_worker_protocol::DeadlineHeartbeatPolicy::default(),
        lease: lease.clone(),
    }
}

/// Runs the full Started Barrier: candidate → canonical fact → permit.
pub fn run_started_barrier(
    h: &mut Harness,
    flow: &AttemptFlow,
    worker_id: &WorkerId,
    envelope: &af_worker_protocol::AttemptEnvelope,
) -> StartPermit {
    // Worker submits the candidate (never a fact).
    let candidate = h
        .workers
        .get(worker_id)
        .expect("worker")
        .submit_started_candidate(envelope);
    // Owner drives it through the P5 gate into the canonical journal.
    let occurrence = flow.occurrence();
    submit_fact(
        h,
        &candidate.event_key,
        EventPayload::TaskAttemptStarted {
            occurrence,
            attempt: flow.ordinal,
        },
    );
    issue_permit_now(h, flow)
}

/// Issues the permit for an attempt whose started fact is already
/// canonical (idempotent issuance path for tests that submit the fact
/// themselves).
pub fn issue_permit_now(h: &mut Harness, flow: &AttemptFlow) -> StartPermit {
    let lease = h
        .controller
        .active_lease(&flow.attempt)
        .expect("active lease")
        .clone();
    let generation = lease.generation;
    h.issuer
        .issue(af_worker_protocol::PermitRequest {
            store: &h.store,
            run: &h.store.run().clone(),
            invocation: &flow.invocation,
            attempt: &flow.attempt,
            occurrence_key: Some(&flow.occurrence_key),
            attempt_ordinal: flow.ordinal,
            generation,
            lease: &lease,
        })
        .expect("permit issued against the canonical started fact")
}

/// Executions the effect (counter increments), validates the outcome at the
/// protocol gate, and submits the outcome fact into the canonical journal.
pub fn execute_and_complete(
    h: &mut Harness,
    flow: &AttemptFlow,
    worker_id: &WorkerId,
    permit: &StartPermit,
    envelope: &af_worker_protocol::AttemptEnvelope,
    output: i64,
) {
    let handle = {
        let worker = h.worker(worker_id);
        let handle = worker
            .verify_permit(permit, envelope)
            .expect("permit verifies");
        worker.begin_effect_capable_execution(&handle, &flow.attempt, &flow.occurrence_key);
        handle
    };
    let _ = handle;
    complete_with_outcome(
        h,
        flow,
        permit.generation,
        TerminalOutcome::Succeeded,
        Some(af_core::Value::Int64(output)),
        None,
    );
}

/// Outcome protocol gate + canonical outcome fact.
pub fn complete_with_outcome(
    h: &mut Harness,
    flow: &AttemptFlow,
    presented_generation: AttemptExecutionGeneration,
    outcome: TerminalOutcome,
    output: Option<af_core::Value>,
    failure: Option<&str>,
) {
    let digest = af_worker_protocol::OutcomeDigest::of(&outcome, output.as_ref(), failure);
    let valid_generation = h
        .controller
        .current_generation(&flow.attempt)
        .expect("generation");
    let decision = h.outcomes.submit(
        &flow.attempt,
        digest,
        presented_generation,
        valid_generation,
        false,
    );
    assert!(
        matches!(decision, af_worker_protocol::OutcomeDecision::Accept),
        "outcome must be accepted by the protocol gate, got {decision:?}"
    );
    let occurrence = flow.occurrence();
    submit_fact(
        h,
        &flow.fact_key("attempt-outcome"),
        EventPayload::TaskAttemptOutcome {
            occurrence,
            attempt: flow.ordinal,
            outcome,
            output,
            failure: failure.map(str::to_owned),
        },
    );
}

/// Submits a `TaskAttemptLost` fact (post-start worker loss).
pub fn submit_lost(h: &mut Harness, flow: &AttemptFlow) {
    let occurrence = flow.occurrence();
    submit_fact(
        h,
        &flow.fact_key("attempt-lost"),
        EventPayload::TaskAttemptLost {
            occurrence,
            attempt: flow.ordinal,
        },
    );
}

/// A digest helper for outcome-content hashing in tests.
#[must_use]
pub fn test_digest(material: &str) -> [u8; 32] {
    internal_sha2(material.as_bytes())
}
