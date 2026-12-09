//! Shared P7 fixtures: four pinned plans (root AWAIT,
//! SEQUENCE(INVOKE,AWAIT), TIMEOUT(INVOKE), CALL_SUBFLOW) over the P5
//! transactional store, the P7 fake services (signal ingress, virtual timer,
//! child runtime) and a compact port of the P6 worker bridge used by the
//! live-attempt timeout chain. Every canonical transition goes through the
//! P5 gate; the services produce candidates only.

#![allow(dead_code)]

use af_durability::{
    AckKind, CommandDispatchGeneration, DedupeInput, DurabilityStore, ExecutionEpoch,
    ExternalSemanticCandidate, JournalWriterFence, PlanPin, RunIdentity, SimulatedHandler,
    TurnCommitOutcome, build_verified_proposal, recovery,
};
use af_interaction_runtime::{
    ChildSidePhase, CorrelationHandle, FakeAuthenticator, FakeChildRuntime, FakeSignalValidator,
    FakeTimerService, IngressRejection, InteractionId, OutboxDispatchFilter, SignalEnvelope,
    VirtualTime, dispatch_pending,
};
use af_ir::{ComputationId, SemanticIrDocument};
use af_reference_interpreter::{
    CommandPayload, ComputationOccurrence, EventPayload, ReferencePlanInput, ReferenceProfile,
    TerminalOutcome,
};
use af_semantic::TypeSchemaUniverse;
use af_worker_protocol::{
    AttemptBinding, AttemptController, AttemptEnvelope, AttemptExecutionLease, AttemptId,
    FakeScheduler, FakeWorker, InvocationId, OutcomeDecision, OutcomeDigest, OutcomeLedger,
    PermitIssuer, PermitRequest, StartPermit, TaskContractRef, WorkerId, WorkerView,
};
use std::collections::BTreeMap;

pub const SEMANTICS_VERSION: &str = "agentflow.root-export-checker@8";
pub const RUN_ID: &str = "run-p7-1";
pub const USER_TYPE_DIGEST: &str =
    "4db8cdf6ac53afcb0b011496db71d941304ebe57e2a6c1529bc27af754b40e5c";

/// The pinned scenarios the P7 tests drive.
#[derive(Debug, Clone, Copy)]
pub enum Scenario {
    /// Root computation is a single AWAIT (correlation constant "wake").
    AwaitRoot,
    /// SEQUENCE(INVOKE A, AWAIT "wake") — early-signal chain.
    SequenceInvokeAwait,
    /// TIMEOUT(INVOKE A, 60ms duration) — timer/child race.
    Timeout,
    /// Root CALL_SUBFLOW — owned child boundary.
    Subflow,
}

impl Scenario {
    fn document(self) -> SemanticIrDocument {
        match self {
            Self::AwaitRoot => await_root_document(),
            Self::SequenceInvokeAwait => sequence_invoke_await_document(),
            Self::Timeout => timeout_document(),
            Self::Subflow => subflow_document(),
        }
    }
}

fn await_root_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "string"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"constant": {{"string": "wake"}}}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [],
          "run_parameters": [{{"id": 1, "name": "flag", "type": 2, "value_slot": 2}}],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"await": {{
                "signal_type": {{"specification_id": "agentflow.test.semantic@1", "type_name": "User",
                "schema_digest": {{"algorithm": "sha256", "domain": "type-schema", "hex": "{USER_TYPE_DIGEST}"}}}},
                "correlation": 1}}}}}}
          ],
          "root": 1
        }}"#,
    );
    serde_json::from_str(&source).unwrap()
}

fn sequence_invoke_await_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [
            {{"id": 1, "body": {{"primitive": "string"}}}},
            {{"id": 2, "body": {{"primitive": "bool"}}}},
            {{"id": 3, "body": {{"primitive": "int64"}}}}
          ],
          "values": [{{"id": 1, "type": 3}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"constant": {{"string": "wake"}}}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [
            {{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}
          ],
          "run_parameters": [
            {{"id": 1, "name": "limit", "type": 3, "value_slot": 1}},
            {{"id": 2, "name": "flag", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"sequence": {{"children": [2, 3]}}}}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}},
            {{"id": 3, "outputs": [], "body": {{"await": {{
                "signal_type": {{"specification_id": "agentflow.test.semantic@1", "type_name": "User",
                "schema_digest": {{"algorithm": "sha256", "domain": "type-schema", "hex": "{USER_TYPE_DIGEST}"}}}},
                "correlation": 1}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

fn timeout_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "duration"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"constant": {{"duration": 60000000}}}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [{{"id": 1, "name": "budget", "type": 1, "value_slot": 1}}],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"timeout": {{"child": 2, "timeout": 1}}}}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

fn subflow_document() -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "subflow", "digest": {{"algorithm": "sha256", "domain": "semantic-ir", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"call_subflow": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "b".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

fn pinned(document: SemanticIrDocument) -> (PlanPin, ReferencePlanInput<'static, 'static>) {
    let document: &'static SemanticIrDocument = Box::leak(Box::new(document));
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

/// The full P7 harness.
pub struct Harness {
    pub store: DurabilityStore,
    pub fence: JournalWriterFence,
    pub plan: ReferencePlanInput<'static, 'static>,
    pub plan_pin: PlanPin,
    pub handler: SimulatedHandler,
    pub timer: FakeTimerService,
    pub children: FakeChildRuntime,
    pub auth: FakeAuthenticator,
    pub validator: FakeSignalValidator,
    pub dispatch_gen: CommandDispatchGeneration,
    turn_no: u64,
    // P6 worker bridge (live-attempt chain only).
    pub controller: AttemptController,
    pub scheduler: FakeScheduler,
    pub workers: BTreeMap<WorkerId, FakeWorker>,
    pub issuer: PermitIssuer,
    pub outcomes: OutcomeLedger,
}

impl Harness {
    pub fn next_turn(&mut self) -> u64 {
        self.turn_no += 1;
        self.turn_no
    }

    pub fn run(&self) -> RunIdentity {
        self.store.run().clone()
    }

    /// Canonical fact cycle: offer → admit (gate) → verified turn commit.
    pub fn submit_candidate(&mut self, candidate: ExternalSemanticCandidate) -> u64 {
        let order = self
            .store
            .offer_candidate(candidate)
            .expect("candidate ingress");
        self.admit(order)
    }

    pub fn offer_only(&mut self, candidate: ExternalSemanticCandidate) -> u64 {
        self.store.offer_candidate(candidate).expect("ingress")
    }

    pub fn admit(&mut self, order: u64) -> u64 {
        let admission = self
            .store
            .admit_candidate(&self.fence, order)
            .expect("gate admits");
        let seq = match admission {
            af_durability::AppendOutcome::Accepted { journal_seq, .. }
            | af_durability::AppendOutcome::Duplicate { journal_seq } => journal_seq,
        };
        let turn = self.next_turn();
        let (proposal, _outcome) =
            build_verified_proposal(&self.store, &self.plan, &self.fence, turn, Some(seq))
                .expect("verified turn proposal");
        match self
            .store
            .commit_turn(&self.fence, proposal)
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

    /// Like [`Self::admit`] but the reducer is expected to reject the fact
    /// (fail-closed semantic applicability); the journal append itself may
    /// succeed, turn construction must fail. Returns the error text.
    pub fn admit_expecting_turn_failure(&mut self, order: u64) -> String {
        let admission = self
            .store
            .admit_candidate(&self.fence, order)
            .expect("gate admits");
        let seq = match admission {
            af_durability::AppendOutcome::Accepted { journal_seq, .. }
            | af_durability::AppendOutcome::Duplicate { journal_seq } => journal_seq,
        };
        let turn = self.next_turn();
        // The fact is appended but unprocessed: the gate stays closed, so
        // callers must end the scenario on this harness.
        build_verified_proposal(&self.store, &self.plan, &self.fence, turn, Some(seq))
            .expect_err("the reducer must reject this fact")
            .to_string()
    }

    pub fn submit_fact(&mut self, key: &str, payload: EventPayload) -> u64 {
        let candidate = ExternalSemanticCandidate {
            run_id: RUN_ID.to_owned(),
            source: "p7-harness".to_owned(),
            target: String::new(),
            execution_epoch: ExecutionEpoch(0),
            event_key: key.to_owned(),
            payload,
            dedupe: DedupeInput(format!("dedupe/{key}")),
        };
        self.submit_candidate(candidate)
    }

    /// A turn with no new external fact (drives scheduled commands).
    pub fn scheduling_turn(&mut self) {
        let turn = self.next_turn();
        let (proposal, _outcome) =
            build_verified_proposal(&self.store, &self.plan, &self.fence, turn, None)
                .expect("scheduling proposal");
        match self
            .store
            .commit_turn(&self.fence, proposal)
            .expect("scheduling commit")
        {
            TurnCommitOutcome::Committed(_) => {}
            TurnCommitOutcome::IdempotentDuplicate(record) => panic!(
                "scenario expects a fresh commit, got idempotent duplicate of {:?}",
                record.turn
            ),
        }
    }

    /// Dispatches pending outbox commands through the P5 handler.
    pub fn dispatch(
        &mut self,
        kinds: &'static [&'static str],
    ) -> Vec<af_interaction_runtime::AckRecord> {
        let filter = if kinds.is_empty() {
            OutboxDispatchFilter::All
        } else {
            OutboxDispatchFilter::Kinds(kinds)
        };
        let dispatch_generation = self.dispatch_gen;
        dispatch_pending(
            &mut self.store,
            &self.fence,
            dispatch_generation,
            &mut self.handler,
            filter,
        )
    }

    /// Creates a checkpoint at the current turn boundary.
    pub fn checkpoint(&mut self) {
        self.store
            .create_checkpoint(&self.fence, self.plan_pin.clone(), 1)
            .expect("checkpoint at turn boundary");
    }

    pub fn assert_recovery_equivalence(&self) {
        recovery::verify_recovery_equivalence(&self.store, &self.plan, &self.plan_pin)
            .expect("full replay == checkpoint+tail == committed pointer");
    }

    pub fn worker(&mut self, worker: &WorkerId) -> &mut FakeWorker {
        self.workers.get_mut(worker).expect("registered worker")
    }

    pub fn instance_lifecycle(
        &self,
        occurrence: &ComputationOccurrence,
    ) -> Option<af_reference_interpreter::LifecyclePhase> {
        self.store
            .state()
            .instance(occurrence)
            .map(|instance| instance.lifecycle)
    }
}

pub fn run_identity() -> RunIdentity {
    RunIdentity {
        run_id: RUN_ID.to_owned(),
        epoch: ExecutionEpoch(0),
    }
}

/// Boots one scenario: RunStarted turn committed; services ready.
#[must_use]
pub fn boot(scenario: Scenario) -> Harness {
    let (plan_pin, plan) = pinned(scenario.document());
    let mut store = DurabilityStore::new(run_identity());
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
            "bootstrap must be a fresh commit, got idempotent duplicate of {:?}",
            record.turn
        ),
    }
    let workers: BTreeMap<WorkerId, FakeWorker> = ["worker-1", "worker-2"]
        .iter()
        .map(|name| {
            (
                WorkerId((*name).to_owned()),
                FakeWorker::new(WorkerId((*name).to_owned())),
            )
        })
        .collect();
    let mut auth = FakeAuthenticator::new();
    auth.trust(&InteractionId("interaction-1".to_owned()))
        .trust(&InteractionId("interaction-2".to_owned()))
        .trust(&InteractionId("interaction-3".to_owned()));
    let mut validator = FakeSignalValidator::new();
    validator.allow_type("user.signal");
    Harness {
        store,
        fence,
        plan,
        plan_pin,
        handler: SimulatedHandler::default(),
        timer: FakeTimerService::for_run(RUN_ID, ExecutionEpoch(0)),
        children: FakeChildRuntime::default(),
        auth,
        validator,
        dispatch_gen: CommandDispatchGeneration(1),
        turn_no: 1,
        controller: AttemptController::for_run(run_identity(), 4),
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
    }
}

// ---------------------------------------------------------------------------
// Signal helpers
// ---------------------------------------------------------------------------

#[must_use]
pub fn signal_envelope(
    interaction: &str,
    correlation: af_core::Value,
    target: &str,
) -> SignalEnvelope {
    SignalEnvelope {
        run_id: RUN_ID.to_owned(),
        epoch: ExecutionEpoch(0),
        interaction: InteractionId(interaction.to_owned()),
        correlation: CorrelationHandle(format!("corr/{interaction}")),
        correlation_value: correlation,
        signal_type: "user.signal".to_owned(),
        logical_target: target.to_owned(),
        payload_ref: format!("payload-ref/{interaction}"),
    }
}

/// Runs the fake ingress; returns the candidate on success.
pub fn ingest(
    h: &Harness,
    envelope: SignalEnvelope,
) -> Result<ExternalSemanticCandidate, IngressRejection> {
    let mut ingress = af_interaction_runtime::SignalIngress::new();
    ingress.ingest(&h.store, &h.auth, &h.validator, envelope)
}

// ---------------------------------------------------------------------------
// Service synchronization from outbox ACKs
// ---------------------------------------------------------------------------

const DEFAULT_TIMER_DEADLINE: VirtualTime = VirtualTime(100);

/// Feeds P5 handler ACK records into the timer/child side-state services:
/// accepted ScheduleTimer activates the timer; accepted CancelTimer closes
/// it; accepted Start/Cancel child commands move child side phases.
pub fn sync_services(h: &mut Harness, records: &[af_interaction_runtime::AckRecord]) {
    for record in records {
        let entry = h
            .store
            .outbox()
            .entries
            .get(&record.command_id)
            .expect("acked entry exists")
            .clone();
        match (record.command_type, record.ack, &entry.payload) {
            ("ScheduleTimer", AckKind::Accepted, CommandPayload::ScheduleTimer { timer_slot }) => {
                h.timer
                    .register(timer_slot, DEFAULT_TIMER_DEADLINE, h.dispatch_gen)
                    .expect("timer registers");
            }
            (
                "ScheduleTimer",
                AckKind::AlreadySatisfied,
                CommandPayload::ScheduleTimer { timer_slot },
            ) => {
                // Late schedule behind a cancel tombstone: record the
                // tombstone in the volatile service as well.
                let _ = h.timer.cancel(timer_slot, h.dispatch_gen);
            }
            (
                "CancelTimer",
                AckKind::Accepted | AckKind::Duplicate,
                CommandPayload::CancelTimer { timer_slot },
            ) => {
                let _ = h.timer.cancel(timer_slot, h.dispatch_gen);
            }
            (
                "StartChildExecution",
                AckKind::Accepted,
                CommandPayload::StartChildExecution { occurrence },
            ) => {
                let child_run = occurrence.key();
                h.children
                    .on_start_accepted(&h.run(), &child_run, &child_run, h.dispatch_gen)
                    .expect("child start accepted");
            }
            (
                "StartChildExecution",
                AckKind::AlreadySatisfied,
                CommandPayload::StartChildExecution { occurrence },
            ) => {
                let child_run = occurrence.key();
                h.children
                    .record_cancel_tombstone(&h.run(), &child_run, &child_run);
            }
            (
                "CancelChildExecution",
                AckKind::Accepted | AckKind::Duplicate,
                CommandPayload::CancelChildExecution { occurrence },
            ) => {
                let child_run = occurrence.key();
                let _ = h
                    .children
                    .on_cancel_accepted(&h.run(), &child_run, h.dispatch_gen);
            }
            _ => {}
        }
    }
}

/// Dispatches pending commands and synchronizes the services.
pub fn dispatch_and_sync(h: &mut Harness, kinds: &'static [&'static str]) {
    let records = h.dispatch(kinds);
    sync_services(h, &records);
}

// ---------------------------------------------------------------------------
// Child fact helpers
// ---------------------------------------------------------------------------

pub fn child_run_for(occurrence: &ComputationOccurrence) -> String {
    occurrence.key()
}

/// Produces, admits and processes a canonical `ChildStarted` fact.
pub fn submit_child_started(h: &mut Harness, child_run: &str) -> u64 {
    let candidate = h
        .children
        .started_candidate(&h.run(), child_run)
        .expect("child can start");
    let seq = h.submit_candidate(candidate.candidate);
    h.children
        .mark_started(&h.run(), child_run, seq)
        .expect("side phase started");
    seq
}

/// Produces, admits and processes a canonical `ChildTerminal` fact.
pub fn submit_child_terminal(
    h: &mut Harness,
    child_run: &str,
    outcome: TerminalOutcome,
    output: Option<af_core::Value>,
) -> u64 {
    let candidate = h
        .children
        .terminal_candidate(&h.run(), child_run, outcome, output)
        .expect("child can terminate");
    let seq = h.submit_candidate(candidate.candidate);
    h.children
        .mark_terminal(&h.run(), child_run, seq, outcome)
        .expect("side phase terminal");
    seq
}

#[must_use]
pub fn child_side_phase(h: &Harness, child_run: &str) -> Option<ChildSidePhase> {
    h.children.phase_of(&h.run(), child_run)
}

// ---------------------------------------------------------------------------
// P6 worker bridge (live-attempt chains; SPEC P7 §11.4)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct AttemptFlow {
    pub invocation: InvocationId,
    pub attempt: AttemptId,
    pub ordinal: u32,
    pub occurrence_key: String,
}

impl AttemptFlow {
    #[must_use]
    pub fn new_by_key(occurrence_key: &str) -> Self {
        let invocation = InvocationId(format!("{RUN_ID}/invocation/{occurrence_key}"));
        let ordinal = 1;
        Self {
            attempt: AttemptController::attempt_id(&invocation, ordinal),
            invocation,
            ordinal,
            occurrence_key: occurrence_key.to_owned(),
        }
    }

    #[must_use]
    pub fn occurrence(&self) -> ComputationOccurrence {
        occurrence_of_key(&self.occurrence_key)
    }
}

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

#[must_use]
pub fn occurrence_of_key(key: &str) -> ComputationOccurrence {
    let (op, step) = parse_occurrence_key(key);
    ComputationOccurrence::root(ComputationId::from_raw(op)).child(step)
}

/// Drives an invocation to an accepted ScheduleTaskAttempt and registers the
/// P6 ticket (port of the P6 fixture).
#[must_use]
pub fn schedule_attempt(h: &mut Harness, occurrence_key: &str) -> AttemptFlow {
    dispatch_and_sync(h, &[]);
    let occurrence = occurrence_of_key(occurrence_key);
    let invocation = InvocationId(format!("{RUN_ID}/invocation/{occurrence_key}"));
    h.submit_fact(
        &format!("prep/{occurrence_key}"),
        EventPayload::InvocationPreparationOutcome {
            occurrence: occurrence.clone(),
            ready: true,
        },
    );
    h.scheduling_turn();
    let acked = h.dispatch(&[]);
    sync_services(h, &acked);
    assert!(
        acked
            .iter()
            .any(|record| record.command_type == "ScheduleTaskAttempt"),
        "a ScheduleTaskAttempt command must be accepted, got {acked:?}"
    );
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
    let flow = AttemptFlow {
        invocation,
        attempt: AttemptController::attempt_id(
            &InvocationId(format!("{RUN_ID}/invocation/{occurrence_key}")),
            ordinal,
        ),
        ordinal,
        occurrence_key: occurrence_key.to_owned(),
    };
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
        occurrence,
        attempt: ordinal,
    };
    h.controller
        .accept_schedule(command_hex, flow.invocation.clone(), &payload)
        .expect("ticket accepted");
    flow
}

#[must_use]
pub fn worker_view(h: &Harness, flow: &AttemptFlow) -> WorkerView {
    let occurrence = flow.occurrence();
    let attempt_terminal = h
        .store
        .state()
        .instance(&occurrence)
        .is_some_and(|instance| {
            instance.lifecycle == af_reference_interpreter::LifecyclePhase::Terminal
        });
    WorkerView {
        current_generation: h
            .controller
            .current_generation(&flow.attempt)
            .expect("generation allocated"),
        fenced_generations: h.controller.fenced_generations(&flow.attempt),
        cancel_tombstoned: false,
        attempt_terminal,
    }
}

#[must_use]
pub fn build_envelope(
    h: &Harness,
    flow: &AttemptFlow,
    lease: &AttemptExecutionLease,
) -> AttemptEnvelope {
    AttemptEnvelope {
        protocol_version: 1,
        run: h.store.run().clone(),
        binding: AttemptBinding::new(flow.invocation.clone(), flow.attempt.clone()),
        occurrence_key: flow.occurrence_key.clone(),
        attempt_ordinal: flow.ordinal,
        contract: TaskContractRef {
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

pub fn place_and_prepare(h: &mut Harness, flow: &AttemptFlow) -> (WorkerId, AttemptEnvelope) {
    let generation = h
        .controller
        .allocate_generation(&flow.attempt)
        .expect("generation allocated");
    let placement = h
        .scheduler
        .place(
            &AttemptBinding::new(flow.invocation.clone(), flow.attempt.clone()),
            generation,
        )
        .expect("placed");
    let lease = h
        .controller
        .issue_lease(&flow.attempt, placement.worker.clone(), generation)
        .expect("lease issued");
    let envelope = build_envelope(h, flow, &lease);
    let view = worker_view(h, flow);
    let worker = h.worker(&placement.worker);
    let checks = worker.prepare(&envelope, &view).expect("prepare passes");
    assert_eq!(checks.len(), 8, "all eight prepare checks ran");
    (placement.worker.clone(), envelope)
}

/// Full Started Barrier: candidate → canonical fact → permit, plus the
/// unique effect-capable execution entry.
#[must_use]
pub fn run_started_barrier(
    h: &mut Harness,
    flow: &AttemptFlow,
    worker_id: &WorkerId,
    envelope: &AttemptEnvelope,
) -> StartPermit {
    let candidate = h
        .workers
        .get(worker_id)
        .expect("worker")
        .submit_started_candidate(envelope);
    let occurrence = flow.occurrence();
    h.submit_fact(
        &candidate.event_key,
        EventPayload::TaskAttemptStarted {
            occurrence,
            attempt: flow.ordinal,
        },
    );
    let lease = h
        .controller
        .active_lease(&flow.attempt)
        .expect("active lease")
        .clone();
    let generation = lease.generation;
    h.issuer
        .issue(PermitRequest {
            store: &h.store,
            run: &h.store.run().clone(),
            invocation: &flow.invocation,
            attempt: &flow.attempt,
            occurrence_key: Some(&flow.occurrence_key),
            attempt_ordinal: flow.ordinal,
            generation,
            lease: &lease,
        })
        .expect("permit against canonical started fact")
}

/// Enters effect-capable execution exactly once (counter 0 → 1).
pub fn execute_once(
    h: &mut Harness,
    flow: &AttemptFlow,
    worker_id: &WorkerId,
    permit: &StartPermit,
    envelope: &AttemptEnvelope,
) {
    {
        let worker = h.worker(worker_id);
        let handle = worker
            .verify_permit(permit, envelope)
            .expect("permit verifies");
        worker.begin_effect_capable_execution(&handle, &flow.attempt, &flow.occurrence_key);
    }
}

/// Outcome-gated canonical completion (no extra execution; the permit was
/// consumed at start).
pub fn complete_attempt(
    h: &mut Harness,
    flow: &AttemptFlow,
    outcome: TerminalOutcome,
    output: Option<af_core::Value>,
    failure: Option<&str>,
) {
    let digest = OutcomeDigest::of(&outcome, output.as_ref(), failure);
    let presented = h
        .controller
        .current_generation(&flow.attempt)
        .expect("generation");
    let decision = h
        .outcomes
        .submit(&flow.attempt, digest, presented, presented, false);
    assert!(
        matches!(decision, OutcomeDecision::Accept),
        "outcome accepted by the protocol gate, got {decision:?}"
    );
    let occurrence = flow.occurrence();
    h.submit_fact(
        &format!("attempt-outcome/{}", flow.attempt.0),
        EventPayload::TaskAttemptOutcome {
            occurrence,
            attempt: flow.ordinal,
            outcome,
            output,
            failure: failure.map(str::to_owned),
        },
    );
}

/// Convenience: schedule → place → barrier → execute → Succeeded outcome.
pub fn run_attempt_success(h: &mut Harness, occurrence_key: &str) -> i64 {
    let flow = schedule_attempt(h, occurrence_key);
    let (worker_id, envelope) = place_and_prepare(h, &flow);
    let permit = run_started_barrier(h, &flow, &worker_id, &envelope);
    execute_once(h, &flow, &worker_id, &permit, &envelope);
    assert_eq!(h.worker(&worker_id).execution_count(&flow.attempt), 1);
    complete_attempt(
        h,
        &flow,
        TerminalOutcome::Succeeded,
        Some(af_core::Value::Int64(7)),
        None,
    );
    7
}

/// The timeout scenario's child occurrence key (`op2:branch.0`).
pub const TIMEOUT_CHILD_KEY: &str = "op2:branch.0";
/// The timeout timer slot the reducer derives for the root.
pub const TIMEOUT_TIMER_SLOT: &str = "op1:/timer";
/// The subflow child run identity (root occurrence key).
pub const SUBFLOW_CHILD_RUN: &str = "op1:";
