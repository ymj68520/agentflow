//! Drive a compiled composition through the existing durability store.
//!
//! The reducer is `af_reference_interpreter::reducer::step`, reached only
//! through `af_durability::build_verified_proposal` and `commit_turn`. This
//! module does not step opcodes itself. It is the local worker adapter that
//! admits the frozen preparation, attempt, and armed-retry timer facts the
//! reducer already expects.
//!
//! [`RunDriver`] splits the former synchronous run loop at the reducer-turn
//! boundary: [`RunDriver::bootstrap`] creates the store and commits the
//! bootstrap turn, [`RunDriver::advance`] drives a bounded number of
//! additional turns without changing the reducer contract, and
//! [`RunDriver::finalize`] performs the same tail/full-replay evidence work
//! the one-shot path always performed. No new execution state machine is
//! introduced: the durable reducer state is the only state, and every turn is
//! the existing proposal/commit/checkpoint sequence.

use crate::binding::{self, ExecutionAdmission};
use crate::budget::{
    BudgetLimits, BudgetObservation, GateDecision, PreDispatchRefusal, preparation_gate,
};
use crate::compile::CompileWorld;
use crate::error::CompositionError;
use crate::lower::{InvokeSite, LoweredWorkflow};
use af_core::Value;
use af_durability::{
    AppendOutcome, DedupeInput, DurabilityStore, ExecutionEpoch, ExternalSemanticCandidate,
    JournalWriterFence, PlanPin, RunIdentity, SemanticStateProjection, TurnCommitOutcome,
    build_verified_proposal,
    checkpoint::CURRENT_CHECKPOINT_SCHEMA_VERSION,
    recovery::{self, full_replay},
};
use af_reference_interpreter::{
    AttemptPhase, CommandPayload, ComputationOccurrence, EventPayload, InstanceKind,
    InvocationPhase, ReferenceProfile, ReferenceSemanticState, TerminalOutcome, eval,
    plan::ReferencePlanInput,
};
use std::collections::{BTreeMap, BTreeSet};

const MAX_STEPS: u32 = 64;

/// Frozen per-driver step ceiling reused by callers that run to terminal.
pub(crate) const MAX_DRIVER_STEPS: u32 = MAX_STEPS;

/// Bounded batch of the managed effect host's explicit execution step. One
/// advance runs at most this many actual invocations before the polls read
/// the completion inbox; the rest wait for a later step, never a poll.
const HOST_EXECUTION_BATCH: usize = 8;

/// Read access to the facts the budget gate counts. The gate is defined
/// against this trait instead of the concrete driver so it stays testable
/// against committed state alone.
pub(crate) trait DriverState {
    /// The committed reducer state.
    fn state(&self) -> &ReferenceSemanticState;
    /// A value produced by a terminal occurrence, when one owns the slot.
    fn produced_slot(&self, slot: u32) -> Option<Value>;
    /// An admitted run-input value bound to the slot, when present.
    fn admitted_input(&self, slot: u32) -> Option<&str>;
}

/// One local invocation completion. Not a reducer decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvocationRequest {
    /// Reducer occurrence key. Distinct iterations of one node are not duplicates.
    pub occurrence: String,
    /// Composition node id.
    pub node_id: String,
    /// Registered component name.
    pub component: String,
    /// `agent` or `tool`.
    pub role: &'static str,
    /// Attempt ordinal assigned by the reducer.
    pub attempt: u32,
    /// Resolved input ports. Strings only; other value kinds fail closed.
    pub inputs: BTreeMap<String, String>,
}

/// The worker's reply. A failure does not invent a success outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvocationReply {
    /// The attempt succeeded and produced one string output.
    Succeeded {
        /// Output bound by the reducer onto the invoke's output slot.
        output: String,
    },
    /// The attempt failed. `failure` is the pinned schema identity when known.
    Failed {
        /// `<specification_id>/<type_name>`, or `None` for an untyped failure.
        failure: Option<String>,
    },
}

/// The submit answer of one attempt dispatch. A synchronous handler completes
/// inside the call; a deferred handler submits the work to its transport and
/// the completion arrives through a later bounded poll or an owner-delivered
/// completion, never by blocking this call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeferredOutcome {
    /// The attempt completed within the dispatch call (synchronous semantics).
    Ready(InvocationReply),
    /// The attempt was submitted and is pending. `deadline_turns` is the
    /// transport's declared in-flight window in committed reducer turns from
    /// the dispatch turn; the run owner enforces it as a real deadline, and
    /// `None` means the transport does not declare one.
    Pending {
        /// Declared in-flight window in committed turns, if any.
        deadline_turns: Option<u64>,
    },
}

/// One bounded poll of a previously submitted pending attempt. One poll is one
/// transport consult; the caller never waits inside the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollOutcome {
    /// No delivered result yet; the attempt stays pending.
    StillPending,
    /// The transport has a delivered result for this attempt.
    Delivered(InvocationReply),
}

/// What a transport guarantees when a pending attempt is cancelled before its
/// result arrived. The report comes from the transport itself: an in-process
/// queue that has not delivered the job can guarantee non-delivery, while a
/// transport whose side effect may have committed must report `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelDisposition {
    /// The transport guarantees the attempt produced no result and committed
    /// no observable effect; the attempt can close as cooperatively cancelled.
    Cancelled,
    /// Termination is not guaranteed; the attempt stays Unknown and can only
    /// close through the existing lost-attempt recovery contract.
    Unknown,
    /// The transport holds nothing pending for this attempt.
    NotPending,
}

/// Adapter/profile identity captured at dispatch and bound to a completion.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvocationImplementation {
    /// Registered adapter id selected by the sealed binding/catalog.
    pub adapter_id: String,
    /// Exact implementation digest at admission.
    pub implementation_digest: String,
    /// Profile digest that authorized the invocation, when sealed.
    pub profile_digest: Option<String>,
}

/// Local handler for INVOKE attempts. This is not a second runtime.
pub trait InvocationHandler {
    /// Completes one scheduled attempt.
    fn complete(&mut self, request: &InvocationRequest) -> InvocationReply;

    /// Dispatches one scheduled attempt. The default submits synchronously:
    /// the attempt completes inside the call, exactly like [`Self::complete`].
    /// A deferred-capable handler overrides this to submit without waiting.
    fn submit(&mut self, request: &InvocationRequest) -> DeferredOutcome {
        DeferredOutcome::Ready(self.complete(request))
    }

    /// One bounded poll of a pending attempt submitted earlier. The default
    /// never delivers: a synchronous handler has no pending attempts.
    fn poll(&mut self, request: &InvocationRequest) -> PollOutcome {
        let _ = request;
        PollOutcome::StillPending
    }

    /// Cancels a pending attempt before its result arrived. The default
    /// reports nothing pending: a synchronous handler has none.
    fn cancel_pending(&mut self, request: &InvocationRequest) -> CancelDisposition {
        let _ = request;
        CancelDisposition::NotPending
    }

    /// Peeks the transport's cancellation guarantee without changing job state.
    fn pending_cancel_disposition(&self, request: &InvocationRequest) -> CancelDisposition {
        let _ = request;
        CancelDisposition::NotPending
    }

    /// Captures the implementation/profile authority at dispatch. The default
    /// supports the legacy explicit owner contract without adapter metadata.
    fn implementation(&self, request: &InvocationRequest) -> InvocationImplementation {
        let _ = request;
        InvocationImplementation::default()
    }

    /// Whether an explicit owner source is legal for this handler. Manual owner
    /// completion remains the backward-compatible default; test injection must
    /// be enabled explicitly by a Test transport.
    fn accepts_owner_source(&self, source: crate::invocation::OwnerCompletionSource) -> bool {
        source == crate::invocation::OwnerCompletionSource::ManualRecovery
    }

    /// Read-only implementation evidence for Skill effects ceilings. The
    /// handler must not execute anything. A refusal is
    /// `(budget, ceiling_rank, observed_rank)`; unknown evidence uses rank 255.
    fn skill_effect_refusal(
        &self,
        request: &InvocationRequest,
        scopes: &[crate::lower::SkillConstraintScope],
    ) -> Option<(String, u64, u64)> {
        let _ = (request, scopes);
        None
    }

    /// Binds a runtime direct-edge origin proof before the tool dispatch. The
    /// default handler has no shared-profile budget and needs no origin map.
    fn bind_tool_origin(
        &mut self,
        request: &InvocationRequest,
        proof: Option<crate::invocation::ToolOriginProof>,
    ) -> Result<(), CompositionError> {
        let _ = (request, proof);
        Ok(())
    }

    /// Binds a runtime direct Tool→Model observation consumption before the
    /// model dispatch. The default handler has no typed observation view.
    fn bind_observation_consumer(
        &mut self,
        request: &InvocationRequest,
        proof: Option<crate::invocation::ObservationConsumerProof>,
    ) -> Result<(), CompositionError> {
        let _ = (request, proof);
        Ok(())
    }

    /// Records one proven observation completion for a successful tool
    /// attempt with a bound origin proof. The default handler records
    /// nothing: provider conversations then refuse observation continuations
    /// instead of consuming unprovable results.
    fn record_tool_observation(
        &mut self,
        occurrence: &str,
        node_id: &str,
        attempt: u32,
        reply: &InvocationReply,
    ) {
        let _ = (occurrence, node_id, attempt, reply);
    }

    /// Records a pre-execution shared Profile budget refusal before any
    /// business adapter call or durable occupancy takes place.
    fn record_pre_call_budget_refusal(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
    ) {
        let _ = (request, implementation);
    }

    /// Settles a dispatch reservation when an owner completion is consumed.
    /// Synchronous handlers have no reservation; Test transports override this
    /// to avoid presenting injection as real adapter execution.
    fn account_owner_completion(
        &mut self,
        request: &InvocationRequest,
        source: crate::invocation::OwnerCompletionSource,
    ) -> Result<(), CompositionError> {
        let _ = (request, source);
        Ok(())
    }

    /// The managed effect host's explicit bounded execution step. Executes due
    /// queued invocations — explicit settle requests or a deterministic
    /// Automatic readiness threshold — and parks their results in the host's
    /// completion inbox. A result [`Self::poll`] afterwards only reads. The
    /// default executes nothing: a synchronous handler has no queue.
    fn execute_due(&mut self, limit: usize) -> usize {
        let _ = limit;
        0
    }

    /// Whether `submit` only queues this request instead of performing the
    /// business invocation inline. R32 uses this to distinguish durable
    /// occupancy from the later actual-send boundary.
    fn submission_is_deferred(&self, request: &InvocationRequest) -> bool {
        let _ = request;
        false
    }

    /// R32 worker/inline execution entry with a mandatory persistent authority
    /// participant. Handlers that cannot prove their actual-send boundary must
    /// fail closed rather than silently dropping the participant.
    fn execute_due_with_authority(
        &mut self,
        limit: usize,
        commands: &BTreeMap<(String, u32), EffectCommandContext>,
        occupancies: &BTreeMap<(String, u32), EffectOccupancyPermit>,
        authority: &mut dyn EffectExecutionParticipant,
    ) -> Result<EffectExecutionStep, CompositionError> {
        let _ = (limit, commands, occupancies, authority);
        Err(CompositionError::new(
            "effect_execution_authority_unsupported",
            "handler cannot bind its actual execution step to persistent authority",
        ))
    }

    /// Whether this run still owns undelivered deferred work: an undelivered
    /// queue entry, or a facility lease/completion of this run. The driver
    /// keeps a pure wait on such in-flight dispatches from consuming its
    /// finite step budget — waiting for a worker is not work, and charging
    /// it froze runs mid-dispatch (Round24 Finding-1). The default is
    /// `false`: a synchronous handler has nothing in flight.
    fn has_pending_dispatches(&self) -> bool {
        false
    }

    /// Whether the host's execution step has actually started one pending
    /// invocation, and the monotonic instant it did. `None` means the attempt
    /// is still queued; this is how the run owner anchors a dispatch deadline
    /// at the real execution start instead of the dispatch instant.
    fn execution_started_at(&self, request: &InvocationRequest) -> Option<u64> {
        let _ = request;
        None
    }

    /// Whether one pending invocation has actually finished and its result
    /// waits in the host's completion inbox, and the monotonic instant the
    /// transport completed. `None` while the invocation has not executed.
    /// This is how the run owner anchors a completion deadline at the real
    /// completion boundary instead of the dispatch or pickup instant.
    fn transport_completed_at(&self, request: &InvocationRequest) -> Option<u64> {
        let _ = request;
        None
    }
}

pub(crate) fn skill_effect_refusal_for_class(
    request: &InvocationRequest,
    scopes: &[crate::lower::SkillConstraintScope],
    actual: Option<crate::extension::SideEffectClass>,
) -> Option<(String, u64, u64)> {
    if request.role != "tool" {
        return None;
    }
    let rank = |class: crate::extension::SideEffectClass| match class {
        crate::extension::SideEffectClass::Pure => 0,
        crate::extension::SideEffectClass::Observable => 1,
        crate::extension::SideEffectClass::Exclusive => 2,
    };
    let observed = actual.map_or(255, rank);
    for scope in scopes {
        if !scope.node_ids.contains(&request.node_id) {
            continue;
        }
        let Some(effect) = scope.effects.as_deref() else {
            continue;
        };
        let ceiling = match effect {
            "none" => 0,
            "read" => 1,
            "write" => 2,
            _ => 255,
        };
        if observed > ceiling {
            return Some((
                format!("skill_effects:{}", scope.instance_path.join("/")),
                ceiling,
                observed,
            ));
        }
    }
    None
}

impl<Function> InvocationHandler for Function
where
    Function: FnMut(&InvocationRequest) -> InvocationReply,
{
    fn complete(&mut self, request: &InvocationRequest) -> InvocationReply {
        self(request)
    }
}

/// Forwards driver calls to a borrowed handler without a conflicting blanket
/// impl over `&mut H` (the `FnMut` blanket already covers mutable closure
/// references).
struct RefHandler<'a, Handler: InvocationHandler + ?Sized>(&'a mut Handler);

impl<Handler: InvocationHandler + ?Sized> InvocationHandler for RefHandler<'_, Handler> {
    fn complete(&mut self, request: &InvocationRequest) -> InvocationReply {
        self.0.complete(request)
    }

    fn submit(&mut self, request: &InvocationRequest) -> DeferredOutcome {
        self.0.submit(request)
    }

    fn poll(&mut self, request: &InvocationRequest) -> PollOutcome {
        self.0.poll(request)
    }

    fn cancel_pending(&mut self, request: &InvocationRequest) -> CancelDisposition {
        self.0.cancel_pending(request)
    }

    fn pending_cancel_disposition(&self, request: &InvocationRequest) -> CancelDisposition {
        self.0.pending_cancel_disposition(request)
    }

    fn implementation(&self, request: &InvocationRequest) -> InvocationImplementation {
        self.0.implementation(request)
    }

    fn accepts_owner_source(&self, source: crate::invocation::OwnerCompletionSource) -> bool {
        self.0.accepts_owner_source(source)
    }

    fn skill_effect_refusal(
        &self,
        request: &InvocationRequest,
        scopes: &[crate::lower::SkillConstraintScope],
    ) -> Option<(String, u64, u64)> {
        self.0.skill_effect_refusal(request, scopes)
    }

    fn bind_tool_origin(
        &mut self,
        request: &InvocationRequest,
        proof: Option<crate::invocation::ToolOriginProof>,
    ) -> Result<(), CompositionError> {
        self.0.bind_tool_origin(request, proof)
    }

    fn bind_observation_consumer(
        &mut self,
        request: &InvocationRequest,
        proof: Option<crate::invocation::ObservationConsumerProof>,
    ) -> Result<(), CompositionError> {
        self.0.bind_observation_consumer(request, proof)
    }

    fn record_tool_observation(
        &mut self,
        occurrence: &str,
        node_id: &str,
        attempt: u32,
        reply: &InvocationReply,
    ) {
        self.0
            .record_tool_observation(occurrence, node_id, attempt, reply);
    }

    fn account_owner_completion(
        &mut self,
        request: &InvocationRequest,
        source: crate::invocation::OwnerCompletionSource,
    ) -> Result<(), CompositionError> {
        self.0.account_owner_completion(request, source)
    }

    fn execute_due(&mut self, limit: usize) -> usize {
        self.0.execute_due(limit)
    }

    fn submission_is_deferred(&self, request: &InvocationRequest) -> bool {
        self.0.submission_is_deferred(request)
    }

    fn execute_due_with_authority(
        &mut self,
        limit: usize,
        commands: &BTreeMap<(String, u32), EffectCommandContext>,
        occupancies: &BTreeMap<(String, u32), EffectOccupancyPermit>,
        authority: &mut dyn EffectExecutionParticipant,
    ) -> Result<EffectExecutionStep, CompositionError> {
        self.0
            .execute_due_with_authority(limit, commands, occupancies, authority)
    }

    fn has_pending_dispatches(&self) -> bool {
        self.0.has_pending_dispatches()
    }

    fn execution_started_at(&self, request: &InvocationRequest) -> Option<u64> {
        self.0.execution_started_at(request)
    }

    fn transport_completed_at(&self, request: &InvocationRequest) -> Option<u64> {
        self.0.transport_completed_at(request)
    }
}

/// Allows a run to be driven by a type-erased handler. The repository uses this
/// so one owner can drive either the deterministic simulator or the typed
/// adapter handler through the exact same [`RunDriver`]/reducer path; the boxed
/// handler is still the only INVOKE completion entry point, not a second runtime.
/// Every dispatch hook forwards: a boxed deferred handler must keep its
/// deferred behavior instead of falling back to the synchronous default.
impl InvocationHandler for Box<dyn InvocationHandler> {
    fn complete(&mut self, request: &InvocationRequest) -> InvocationReply {
        (**self).complete(request)
    }

    fn submit(&mut self, request: &InvocationRequest) -> DeferredOutcome {
        (**self).submit(request)
    }

    fn poll(&mut self, request: &InvocationRequest) -> PollOutcome {
        (**self).poll(request)
    }

    fn cancel_pending(&mut self, request: &InvocationRequest) -> CancelDisposition {
        (**self).cancel_pending(request)
    }

    fn pending_cancel_disposition(&self, request: &InvocationRequest) -> CancelDisposition {
        (**self).pending_cancel_disposition(request)
    }

    fn implementation(&self, request: &InvocationRequest) -> InvocationImplementation {
        (**self).implementation(request)
    }

    fn accepts_owner_source(&self, source: crate::invocation::OwnerCompletionSource) -> bool {
        (**self).accepts_owner_source(source)
    }

    fn skill_effect_refusal(
        &self,
        request: &InvocationRequest,
        scopes: &[crate::lower::SkillConstraintScope],
    ) -> Option<(String, u64, u64)> {
        (**self).skill_effect_refusal(request, scopes)
    }

    fn record_pre_call_budget_refusal(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
    ) {
        (**self).record_pre_call_budget_refusal(request, implementation);
    }

    fn bind_tool_origin(
        &mut self,
        request: &InvocationRequest,
        proof: Option<crate::invocation::ToolOriginProof>,
    ) -> Result<(), CompositionError> {
        (**self).bind_tool_origin(request, proof)
    }

    fn bind_observation_consumer(
        &mut self,
        request: &InvocationRequest,
        proof: Option<crate::invocation::ObservationConsumerProof>,
    ) -> Result<(), CompositionError> {
        (**self).bind_observation_consumer(request, proof)
    }

    fn record_tool_observation(
        &mut self,
        occurrence: &str,
        node_id: &str,
        attempt: u32,
        reply: &InvocationReply,
    ) {
        (**self).record_tool_observation(occurrence, node_id, attempt, reply);
    }

    fn account_owner_completion(
        &mut self,
        request: &InvocationRequest,
        source: crate::invocation::OwnerCompletionSource,
    ) -> Result<(), CompositionError> {
        (**self).account_owner_completion(request, source)
    }

    fn execute_due(&mut self, limit: usize) -> usize {
        (**self).execute_due(limit)
    }

    fn submission_is_deferred(&self, request: &InvocationRequest) -> bool {
        (**self).submission_is_deferred(request)
    }

    fn execute_due_with_authority(
        &mut self,
        limit: usize,
        commands: &BTreeMap<(String, u32), EffectCommandContext>,
        occupancies: &BTreeMap<(String, u32), EffectOccupancyPermit>,
        authority: &mut dyn EffectExecutionParticipant,
    ) -> Result<EffectExecutionStep, CompositionError> {
        (**self).execute_due_with_authority(limit, commands, occupancies, authority)
    }

    fn has_pending_dispatches(&self) -> bool {
        (**self).has_pending_dispatches()
    }

    fn execution_started_at(&self, request: &InvocationRequest) -> Option<u64> {
        (**self).execution_started_at(request)
    }

    fn transport_completed_at(&self, request: &InvocationRequest) -> Option<u64> {
        (**self).transport_completed_at(request)
    }
}

/// One local handler completion. Recovery does not append to this log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvocationObservation {
    /// Composition node id.
    pub node_id: String,
    /// Registered component name.
    pub component: String,
    /// `agent` or `tool`.
    pub role: &'static str,
    /// Attempt ordinal.
    pub attempt: u32,
    /// Reducer occurrence key observed when the handler completed. Not a second journal.
    pub occurrence: String,
    /// `succeeded` or `failed`.
    pub outcome: &'static str,
    /// Pinned failure identity when the handler reported one.
    pub failure: Option<String>,
    /// Port values actually passed to the handler. Not reconstructed later.
    pub inputs: BTreeMap<String, String>,
    /// Handler reply string, when the attempt succeeded.
    pub handler_output: Option<String>,
}

/// One reducer instance after the live run. Not a second state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceObservation {
    /// Occurrence key assigned by the reducer.
    pub key: String,
    /// `active`, `completing`, or `terminal`.
    pub lifecycle: &'static str,
    /// Latched forward outcome, when the reducer recorded one.
    pub outcome: Option<&'static str>,
}

/// One workflow result evaluated from a `WorkflowOutputDecl` expression.
///
/// The value comes from the committed reducer state. A missing binding is an
/// error, not a value copied from another node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowResult {
    /// Declared result name.
    pub name: String,
    /// String value when the expression evaluated.
    pub value: Option<String>,
    /// Why the live expression did not produce a value.
    pub error: Option<String>,
    /// The same expression evaluated on the full-replay state.
    pub replay_value: Option<String>,
}

/// One reducer-bound string output observed after a successful attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundOutput {
    /// Composition node id.
    pub node_id: String,
    /// Occurrence key assigned by the reducer.
    pub occurrence: String,
    /// Output slot.
    pub slot: u32,
    /// Bound string.
    pub value: String,
}

/// Evidence from one composition run. Not a release claim.
///
/// The booleans are independent observations, not a state machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    /// Run id used by the durability store.
    pub run_id: String,
    /// PlanCore digest from the compiler, when the plan built.
    pub plan_digest_hex: Option<String>,
    /// Publish gate remained closed.
    pub publish_gate_closed: bool,
    /// Publish blockers returned by the existing gate.
    pub publish_blockers: Vec<String>,
    /// Terminal workflow outcome token, if the reducer reached one.
    pub workflow_outcome: Option<String>,
    /// Frozen journal event names, in canonical order.
    pub journal_events: Vec<String>,
    /// Successful string outputs bound by the reducer.
    pub outputs: Vec<BoundOutput>,
    /// Workflow results. Empty when the graph declares no `WorkflowOutputDecl`.
    pub workflow_results: Vec<WorkflowResult>,
    /// Full journal replay reproduced the committed projection.
    pub recovery_matches: bool,
    /// Replay divergence, when the existing recovery path cannot rebuild the run.
    pub recovery_error: Option<String>,
    /// Projection digest of the live committed state, before replay comparison.
    pub live_projection_hex: String,
    /// Projection digest rebuilt from full replay. Empty when replay fails closed.
    pub replay_projection_hex: String,
    /// Committed turns, including bootstrap.
    pub turns: u64,
    /// Handler completions. Tail replay does not add to this log.
    /// After takeover this is explicitly only the current host's local log.
    pub invocations: Vec<InvocationObservation>,
    /// Budget consumption derived from the complete committed Reducer state,
    /// including every legally recovered historical invocation.
    pub budget_observation: crate::budget::BudgetObservation,
    /// Reducer instances at the committed pointer.
    pub instances: Vec<InstanceObservation>,
    /// Every in-process checkpoint tail matched full replay, and a second tail matched the first.
    pub tail_replay_verified: bool,
    /// Why tail replay is not verified. Empty when it is.
    pub tail_replay_error: Option<String>,
    /// Projection of the highest checkpoint tail. Empty when that replay fails.
    pub tail_projection_hex: String,
    /// Checkpoints compared with full replay.
    pub tail_checkpoints_checked: u32,
    /// Checkpoints whose tail projection equalled full replay.
    pub tail_checkpoints_matched: u32,
    /// Two tail replays of the highest checkpoint agreed.
    pub tail_idempotent: bool,
    /// `in_process_store_model` or `not_run`. Never a cross-process restore.
    pub tail_scope: &'static str,
    /// Semantic IR digest bound before the reducer ran.
    pub ir_digest_hex: String,
    /// LockGraph digest bound before the reducer ran.
    pub lock_graph_digest_hex: String,
    /// IR component-contract pins bound before the reducer ran.
    pub component_contract_pins: Vec<String>,
    /// Resolution snapshot token bound before the reducer ran. Not a HashV1 digest.
    pub resolution_snapshot: String,
    /// Reducer revision fixed at admission. Not inferred from journal shape.
    pub reducer_revision: String,
    /// Plan semantics version fixed at admission.
    pub semantics_version: String,
    /// True only after the sealed plan was rechecked before the reducer ran.
    pub binding_verified: bool,
    /// Pre-dispatch envelope pinned for this run.
    pub budget_limits: BudgetLimits,
    /// Every budget refusal observed during the run, in decision order. This is
    /// a worker ledger; the canonical journal only carries the frozen events.
    pub budget_refusals: Vec<PreDispatchRefusal>,
    /// Source-bound completion evidence retained after terminal finalization.
    pub effect_deliveries: Vec<DeliveryRecord>,
    /// Live logical/monotonic timeout decisions retained after finalization.
    pub time_decisions: Vec<TimeDecisionRecord>,
    /// Immutable experimental node policy seal.
    pub invocation_policy_digest: String,
}

/// What one bounded [`RunDriver::advance`] call changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvanceReport {
    /// Reducer turns committed by this call.
    pub turns_driven: u64,
    /// Terminal workflow outcome reached during this call, if any.
    pub terminal: Option<String>,
    /// The run's declared turn budget stopped further progress.
    pub turn_cap_reached: bool,
    /// Exact Skill instance paths whose max_turns cap stopped the next turn.
    pub skill_turn_caps: Vec<String>,
    /// Refusals decided during this call.
    pub refusals: Vec<PreDispatchRefusal>,
}

/// Compiles and executes one lowered workflow.
///
/// # Errors
/// [`CompositionError`] when the plan does not build, a turn is rejected, or
/// an input cannot be resolved from reducer state or admitted run inputs.
pub fn run_workflow(
    world: &CompileWorld,
    lowered: &LoweredWorkflow,
    run_id: &str,
    inputs: &BTreeMap<String, String>,
    handler: &mut impl InvocationHandler,
) -> Result<RunReport, CompositionError> {
    Ok(run_workflow_retained(world, lowered, run_id, inputs, handler)?.report)
}

/// Runs one already admitted workflow and retains its store. The repository
/// path uses this so a prepared admission is executed exactly once.
///
/// # Errors
/// Same as [`run_admitted`].
pub(crate) fn run_admitted_retained_pub(
    world: &CompileWorld,
    admission: &ExecutionAdmission,
    run_id: &str,
    inputs: &BTreeMap<String, String>,
    handler: &mut impl InvocationHandler,
    cancel_before_start: bool,
    budgets: BudgetLimits,
) -> Result<RetainedWorkflow, CompositionError> {
    let driver = RunDriver::bootstrap(
        world,
        admission.clone(),
        run_id,
        inputs,
        RefHandler(handler),
        cancel_before_start,
        budgets,
    )?;
    let mut driver = driver;
    driver.advance(world, MAX_STEPS)?;
    driver.finalize(world)
}

/// Executes one already admitted workflow.
///
/// The reducer sees `admission`'s sealed document. A different graph has no
/// path into this function.
///
/// # Errors
/// [`CompositionError`] when the sealed plan no longer rebuilds, an input is
/// rejected, or a turn is rejected.
pub fn run_admitted(
    world: &CompileWorld,
    admission: &ExecutionAdmission,
    run_id: &str,
    inputs: &BTreeMap<String, String>,
    handler: &mut impl InvocationHandler,
) -> Result<RunReport, CompositionError> {
    Ok(run_admitted_retained(world, admission, run_id, inputs, handler, false)?.report)
}

/// Refuses a lowered graph that was not compiled into an admission.
///
/// The handler is not called and no store is created.
///
/// # Errors
/// Always [`CompositionError`] with code `uncompiled_execution_refused`.
pub fn try_execute_uncompiled(
    lowered: &LoweredWorkflow,
    handler: &mut impl InvocationHandler,
) -> Result<RunReport, CompositionError> {
    let _ = handler;
    Err(binding::refuse_uncompiled(lowered))
}

/// Executes `candidate` only when it is the sealed graph.
///
/// # Errors
/// [`CompositionError`] when the candidate graph, component pins, or rebuilt
/// plan disagree with the admission. The handler is not called in that case.
pub fn try_execute_candidate(
    world: &CompileWorld,
    admission: &ExecutionAdmission,
    candidate: &LoweredWorkflow,
    run_id: &str,
    inputs: &BTreeMap<String, String>,
    handler: &mut impl InvocationHandler,
) -> Result<RunReport, CompositionError> {
    binding::reject_substituted_graph(world, admission, candidate)?;
    run_admitted(world, admission, run_id, inputs, handler)
}

/// Executes only when the caller repeats the sealed version pins.
///
/// # Errors
/// [`CompositionError`] for a missing, unknown, or cross-version binding.
/// The handler is not called in that case.
#[allow(clippy::too_many_arguments)]
pub fn try_execute_with_version(
    world: &CompileWorld,
    admission: &ExecutionAdmission,
    semantics_version: &str,
    reducer_revision: &str,
    max_task_attempts: u32,
    run_id: &str,
    inputs: &BTreeMap<String, String>,
    handler: &mut impl InvocationHandler,
) -> Result<RunReport, CompositionError> {
    binding::reject_version_binding(
        admission,
        semantics_version,
        reducer_revision,
        max_task_attempts,
    )?;
    run_admitted(world, admission, run_id, inputs, handler)
}

/// The committed store after [`run_workflow`], so a test can classify
/// checkpoints and consume commands without a second executor.
pub struct RetainedWorkflow {
    /// The same report `run_workflow` returns.
    pub report: RunReport,
    /// In-process store. Not a storage backend.
    pub store: DurabilityStore,
    /// Plan pin used for checkpoint validation.
    pub pin: PlanPin,
    /// Writer fence for outbox consumption.
    pub fence: JournalWriterFence,
}

/// Runs one workflow and retains the store.
///
/// # Errors
/// Same as [`run_workflow`].
pub fn run_workflow_retained(
    world: &CompileWorld,
    lowered: &LoweredWorkflow,
    run_id: &str,
    inputs: &BTreeMap<String, String>,
    handler: &mut impl InvocationHandler,
) -> Result<RetainedWorkflow, CompositionError> {
    let admission = binding::admit_execution(world, lowered)?;
    run_admitted_retained(world, &admission, run_id, inputs, handler, false)
}

fn run_admitted_retained(
    world: &CompileWorld,
    admission: &ExecutionAdmission,
    run_id: &str,
    inputs: &BTreeMap<String, String>,
    handler: &mut impl InvocationHandler,
    cancel_before_start: bool,
) -> Result<RetainedWorkflow, CompositionError> {
    let mut driver = RunDriver::bootstrap(
        world,
        admission.clone(),
        run_id,
        inputs,
        RefHandler(handler),
        cancel_before_start,
        BudgetLimits::default(),
    )?;
    driver.advance(world, MAX_STEPS)?;
    driver.finalize(world)
}

/// The steppable worker driver. One instance owns one run's store, fence,
/// pinned plan inputs, handler and budget ledger. It is single-threaded and
/// performs no background work: nothing moves between [`RunDriver::advance`]
/// calls except the caller retaining the driver.
#[allow(clippy::struct_excessive_bools)]
/// One dispatched attempt whose completion is pending. The record keeps the
/// resolved inputs and the dispatch turn so the driver can rebuild the exact
/// invocation request for later polls, cancellations and completions without
/// ever re-resolving different inputs for the same attempt.
/// Immutable completion authority captured at dispatch. Invocation-id matching
/// alone is not sufficient: the request and adapter/profile/policy identities
/// must also match the attempt's sealed dispatch record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionIdentity {
    /// Owning run.
    pub run_id: String,
    /// Reducer occurrence.
    pub occurrence: String,
    /// Authoring node.
    pub node_id: String,
    /// Reducer attempt ordinal.
    pub attempt: u32,
    /// Resolved request digest.
    pub request_digest: String,
    /// Selected adapter implementation.
    pub adapter_id: String,
    /// Exact implementation digest.
    pub implementation_digest: String,
    /// Owning profile digest, when sealed.
    pub profile_digest: Option<String>,
    /// Node policy digest, when configured.
    pub policy_digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OwnedCompletion {
    reply: InvocationReply,
    identity: CompletionIdentity,
    source: &'static str,
    received_at_ms: u64,
    digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DeferredDispatch {
    /// Committed-turn count at dispatch time.
    dispatched_turn: u64,
    /// Committed turn at which the declared in-flight window expires, when
    /// the transport declared one.
    deadline_turn: Option<u64>,
    /// Resolved input ports captured at dispatch.
    inputs: BTreeMap<String, String>,
    /// Composition node id captured at dispatch.
    node_id: String,
    /// Registered component name captured at dispatch.
    component: String,
    /// Immutable authority and request binding.
    identity: CompletionIdentity,
    /// Node policy snapshot, when configured.
    policy: Option<crate::invocation::InvocationPolicy>,
    /// Injectable monotonic dispatch instant (queue-phase anchor).
    dispatched_at_ms: u64,
    /// Queue wait window, anchored at the dispatch instant. It binds only the
    /// actual queueing phase: once execution started it can never fire again.
    queue_window_ms: Option<u64>,
    /// Actual transport execution window, anchored at the real execution
    /// start, not at the dispatch instant.
    dispatch_window_ms: Option<u64>,
    /// Completion receive window, anchored at the transport completion.
    completion_window_ms: Option<u64>,
    /// Cooperative cancellation/close window, anchored at the cancel request.
    cancel_window_ms: Option<u64>,
    /// Monotonic instant the host's execution step actually started this
    /// invocation, when observed from the owning handler.
    execution_started_at_ms: Option<u64>,
    /// Monotonic instant the invocation actually finished, when its result
    /// was received from the host's completion inbox.
    transport_completed_at_ms: Option<u64>,
    /// Monotonic instant this run requested cancellation, when it did.
    cancel_requested_at_ms: Option<u64>,
}

impl DeferredDispatch {
    /// Deadline instant of one deadline kind under the phased model. A
    /// deadline whose phase has exited is `None`: it can never fire again.
    fn phase_deadline_ms(&self, kind: &str) -> Option<u64> {
        match kind {
            // Queue: anchored at dispatch, valid until execution started.
            "queue" if self.execution_started_at_ms.is_none() => self
                .queue_window_ms
                .map(|window| self.dispatched_at_ms.saturating_add(window)),
            // Dispatch: anchored at the real execution start, valid until the
            // transport completed.
            "dispatch"
                if self.execution_started_at_ms.is_some()
                    && self.transport_completed_at_ms.is_none() =>
            {
                self.dispatch_window_ms.map(|window| {
                    self.execution_started_at_ms
                        .unwrap_or(self.dispatched_at_ms)
                        .saturating_add(window)
                })
            }
            // Completion: anchored at the transport completion, valid until
            // the result is picked up (the dispatch record is removed then).
            "completion" if self.transport_completed_at_ms.is_some() => {
                self.completion_window_ms.map(|window| {
                    self.transport_completed_at_ms
                        .unwrap_or(self.dispatched_at_ms)
                        .saturating_add(window)
                })
            }
            // Cancel: anchored at the cancel request instant.
            "cancel" => self
                .cancel_requested_at_ms
                .zip(self.cancel_window_ms)
                .map(|(requested, window)| requested.saturating_add(window)),
            _ => None,
        }
    }
}

/// One owner-delivered completion classification. Refused deliveries are
/// retained as evidence: a late, duplicate or wrong-identity completion never
/// reaches the journal and never closes an attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryRecord {
    /// Run that received the delivery attempt.
    pub run_id: String,
    /// Composite invocation id the delivery claimed.
    pub invocation_id: String,
    /// `queued`, `unknown_invocation`, `already_completed`,
    /// `duplicate_inbox` or `not_deferred`.
    pub disposition: &'static str,
    /// `succeeded` / `failed` payload shape when queued.
    pub outcome_shape: Option<&'static str>,
    /// `transport`, `manual_recovery` or `deterministic_test`.
    pub source: &'static str,
    /// Claimed/resolved request digest when the invocation was known.
    pub request_digest: Option<String>,
    /// Immutable digest of the original claimed completion payload.
    pub completion_digest: Option<String>,
    /// Adapter implementation captured at dispatch.
    pub adapter_id: Option<String>,
    /// Profile captured at dispatch.
    pub profile_digest: Option<String>,
    /// Node policy captured at dispatch.
    pub policy_digest: Option<String>,
    /// Monotonic receive time, when the invocation was known.
    pub received_at_ms: Option<u64>,
}

/// One live monotonic/logical timeout decision. The canonical fact remains the
/// existing outcome/loss event; this row is observational evidence only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeDecisionRecord {
    /// Invocation that reached a boundary.
    pub invocation_id: String,
    /// `logical_turn`, `queue`, `dispatch`, `completion`, or `cancel`.
    pub deadline_kind: &'static str,
    /// Observed monotonic instant for real-time decisions.
    pub observed_at_ms: Option<u64>,
    /// Expired boundary.
    pub deadline_ms: Option<u64>,
    /// `cancelled` or `unknown` from the transport's actual guarantee.
    pub disposition: &'static str,
}

/// Read-only view of one pending deferred dispatch. Pending state is derived
/// from the driver's own dispatch records, never from handler bookkeeping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingEffectView {
    /// Composite invocation id over occurrence, node and attempt.
    pub invocation_id: String,
    /// Run-bound authority token. Required by checked Studio completion APIs.
    pub completion_token: String,
    /// Reducer occurrence key.
    pub occurrence: String,
    /// Composition node id.
    pub node_id: String,
    /// Registered component name.
    pub component: String,
    /// Reducer attempt ordinal.
    pub attempt: u32,
    /// Committed turn at dispatch.
    pub dispatched_turn: u64,
    /// Committed turn at which the declared window expires, when declared.
    pub deadline_turn: Option<u64>,
    /// Resolved request digest bound to this attempt.
    pub request_digest: String,
    /// Selected adapter id.
    pub adapter_id: String,
    /// Exact adapter implementation digest.
    pub implementation_digest: String,
    /// Owning profile digest.
    pub profile_digest: Option<String>,
    /// Sealed node policy digest.
    pub policy_digest: Option<String>,
    /// Monotonic dispatch time (queue-phase anchor).
    pub dispatched_at_ms: u64,
    /// Queue wait monotonic deadline. `None` once the phase has exited: a
    /// deadline of an exited phase never takes effect again.
    pub queue_deadline_ms: Option<u64>,
    /// Transport execution monotonic deadline, anchored at the real
    /// execution start. `None` while queued or after completion.
    pub dispatch_deadline_ms: Option<u64>,
    /// Completion receive monotonic boundary, anchored at the actual result
    /// receive. `None` before the transport completed.
    pub completion_deadline_ms: Option<u64>,
    /// Cancellation/close monotonic deadline, anchored at the cancel request.
    /// `None` while no cancel was requested.
    pub cancel_deadline_ms: Option<u64>,
    /// Monotonic instant the host's execution step actually started this
    /// invocation, when observed. `None` while still queued.
    pub execution_started_at_ms: Option<u64>,
    /// Monotonic instant the result was received from the host inbox, when
    /// picked up. `None` until then.
    pub transport_completed_at_ms: Option<u64>,
}

/// The cancel lifecycle of one run: a pending external request, the admitted
/// cooperative cancel fact and the cancellation sweep that must not be
/// stopped by the business-turn cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CancelState {
    /// A cancel was requested externally and is admitted by the next advance.
    external_pending: bool,
    /// The cooperative cancel fact was admitted.
    admitted: bool,
    /// An Unknown attempt must be explicitly recovered before cancellation may proceed.
    recovery_hold: bool,
}

pub struct RunDriver<H> {
    admission: ExecutionAdmission,
    store: DurabilityStore,
    pin: PlanPin,
    fence: JournalWriterFence,
    admitted: BTreeMap<u32, String>,
    replies: BTreeMap<(String, u32), InvocationReply>,
    /// Persisted Receipts reconstructed for Started attempts. Until each has
    /// produced its canonical outcome candidate, the host must not execute any
    /// newer queued business work ahead of that Receipt.
    recovered_receipt_pending: BTreeSet<(String, u32)>,
    invocations: Vec<InvocationObservation>,
    turn_no: u64,
    /// Worker-only aggregate per-Skill committed turn sets for observation.
    /// Never serialized into a run fact or hash domain; replay recomputes
    /// canonical reducer state only.
    skill_turn_usage: BTreeMap<Vec<String>, BTreeSet<u64>>,
    /// Enforcement domain for Skill max_turns: each reducer occurrence in one
    /// exact Skill instance path has its own committed-turn set. Independent
    /// model/tool occurrences must not consume one another's turn allowance.
    skill_occurrence_turn_usage: BTreeMap<(Vec<String>, String), BTreeSet<u64>>,
    cancel_state: CancelState,
    budgets: BudgetLimits,
    refusals: Vec<PreDispatchRefusal>,
    turn_cap_reached: bool,
    /// The cooperative cancel fact was admitted; remaining turns are the
    /// cancellation sweep and must not be stopped by the business-turn cap.
    /// Grouped with the other cancel flags so the driver's cancel lifecycle
    /// stays one coherent piece of state.
    cancel_sweeping: bool,
    run_id: String,
    steps_used: u32,
    handler: H,
    /// Dispatched attempts whose completion is pending, keyed by
    /// (occurrence key, attempt). A pending attempt keeps its reducer attempt
    /// in `Started`; no fact is produced until a completion arrives.
    deferred: BTreeMap<(String, u32), DeferredDispatch>,
    /// R32 durable occupancy permits for submitted but not yet completed work.
    effect_occupancies: BTreeMap<(String, u32), EffectOccupancyPermit>,
    /// R32 actual-send permits used by Worker and receipt boundaries.
    effect_dispatches: BTreeMap<(String, u32), EffectDispatchPermit>,
    /// Owner-delivered completions awaiting the next poll, keyed by
    /// (occurrence key, attempt). Insertion is validated at delivery time.
    completion_inbox: BTreeMap<(String, u32), OwnedCompletion>,
    /// Injectable monotonic time. Only live scheduling reads it; replay reads
    /// the already committed outcome/loss facts and never consults this clock.
    clock: crate::invocation::MonotonicClock,
    /// How each dispatched invocation id closed: `completed`,
    /// `timeout_cancelled` or `timeout_unknown`. Used to classify later
    /// deliveries as already-completed or late instead of unknown.
    invocation_closure: BTreeMap<String, &'static str>,
    /// Classification of every owner delivery attempt, including refusals.
    delivery_log: Vec<DeliveryRecord>,
    /// Live timeout decisions, derived before the canonical close is admitted.
    time_decisions: Vec<TimeDecisionRecord>,
    /// Monotonic instant this run requested cooperative cancellation, when it
    /// did. Anchors the cancel-phase deadlines of every pending dispatch.
    cancel_requested_at_ms: Option<u64>,
}

/// Round31 pre-publication candidate turn handed to a [`TurnCommitParticipant`]
/// AFTER full reducer/proposal/stage validation and BEFORE memory publication.
pub struct CandidateTurnCommit<'a> {
    /// Monotonic per-run turn ordinal (from 1).
    pub turn_no: u64,
    /// Bound execution epoch.
    pub epoch: u64,
    /// Candidate `DurabilityStore` state version (strictly greater than pre-turn).
    pub state_version: u64,
    /// Staged committed-turn record (envelopes, decisions, outbox command ids,
    /// commit digest, projection digest).
    pub committed_turn: &'a af_durability::CommittedTurn,
    /// Staged candidate store snapshot (live `self.store` is untouched!).
    pub candidate_store: &'a DurabilityStore,
    /// Optional checkpoint snapshot created at this turn boundary.
    pub checkpoint: Option<&'a af_durability::CheckpointStateSnapshot>,
    /// Opaque exact final publication used after durable commit succeeds.
    pub publication: &'a af_durability::StagedPublication,
}

/// Exact committed Outbox command authority supplied by `RunDriver` to both
/// direct dispatch and Worker execution. It is cloned from the live committed
/// store; callers cannot substitute a bare Command ID for the payload binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectCommandContext {
    pub command_id_hex: String,
    pub command_payload_digest_hex: String,
    pub outbox_state: String,
}

/// Opaque proof that a full R32 occupancy fact was durably committed.
/// Constructors are crate-private; external callers cannot mint authority
/// from a Command ID or public hash material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectOccupancyPermit {
    occurrence: String,
    attempt: u32,
    digest_hex: String,
}

impl EffectOccupancyPermit {
    pub(crate) fn new(occurrence: String, attempt: u32, digest_hex: String) -> Self {
        Self {
            occurrence,
            attempt,
            digest_hex,
        }
    }

    #[must_use]
    pub fn digest_hex(&self) -> &str {
        &self.digest_hex
    }
}

/// Opaque proof binding one actual-send fact to its durable occupancy.
#[derive(Debug, Clone)]
pub struct EffectDispatchPermit {
    occurrence: String,
    attempt: u32,
    occupancy_digest_hex: String,
    dispatch_digest_hex: String,
    pub(crate) worker_seal: Option<crate::worker::WorkerExecutionAuthoritySeal>,
    pub(crate) worker_authority: Option<std::sync::Arc<dyn crate::worker::JobExecutionAuthority>>,
}

impl EffectDispatchPermit {
    pub(crate) fn new(
        occupancy: &EffectOccupancyPermit,
        dispatch_digest_hex: String,
        worker_seal: Option<crate::worker::WorkerExecutionAuthoritySeal>,
        worker_authority: Option<std::sync::Arc<dyn crate::worker::JobExecutionAuthority>>,
    ) -> Self {
        Self {
            occurrence: occupancy.occurrence.clone(),
            attempt: occupancy.attempt,
            occupancy_digest_hex: occupancy.digest_hex.clone(),
            dispatch_digest_hex,
            worker_seal,
            worker_authority,
        }
    }

    #[must_use]
    pub fn occupancy_digest_hex(&self) -> &str {
        &self.occupancy_digest_hex
    }

    #[must_use]
    pub fn dispatch_digest_hex(&self) -> &str {
        &self.dispatch_digest_hex
    }
}

/// Actual Worker/inline execution outcomes plus the permits picked up by the
/// driver for subsequent receipt binding.
pub struct EffectExecutionStep {
    pub executed: usize,
    pub dispatched: Vec<EffectDispatchPermit>,
}

/// One already-persisted R32 receipt reintroduced to the reducer without any
/// handler/Worker call. Identity is rechecked against the current sealed
/// handler before insertion into `replies`.
#[derive(Debug, Clone)]
pub(crate) struct RecoveredEffectReply {
    pub occurrence: String,
    pub attempt: u32,
    pub implementation: InvocationImplementation,
    pub request_digest: String,
    pub reply: InvocationReply,
}

/// R32 persistent effect-execution authority. Every method is called by the
/// real driver/handler path, never by a post-advance mirror.
///
/// `before_effect_occupancy` precedes queue submission;
/// `before_effect_dispatch` precedes the inline adapter call or Worker lease
/// submission; `effect_send_refused` records a proved no-send refusal; and
/// `after_effect_completion` persists the actual reply before its reducer
/// outcome candidate may be committed.
pub trait EffectExecutionParticipant {
    fn before_effect_occupancy(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
    ) -> Result<EffectOccupancyPermit, CompositionError>;

    fn before_effect_dispatch(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
        occupancy: &EffectOccupancyPermit,
    ) -> Result<EffectDispatchPermit, CompositionError>;

    fn effect_send_refused(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
        dispatch: &EffectDispatchPermit,
        detail: &str,
    ) -> Result<(), CompositionError>;

    fn release_effect_occupancy(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
        occupancy: &EffectOccupancyPermit,
        detail: &str,
    ) -> Result<(), CompositionError>;

    fn after_effect_completion(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
        dispatch: &EffectDispatchPermit,
        reply: &InvocationReply,
        completion_source: &str,
    ) -> Result<(), CompositionError>;

    /// Deterministic fault after the Dispatch fact commits but before the
    /// actual adapter/Worker send. The attempt is conservatively UNKNOWN.
    fn take_post_dispatch_fault(&mut self) -> Option<CompositionError> {
        None
    }

    /// Deterministic fault after the Receipt commits but before its reducer
    /// outcome candidate is built/committed. Recovery must reuse the Receipt.
    fn take_post_receipt_fault(&mut self) -> Option<CompositionError> {
        None
    }
}

pub(crate) fn reborrow_effect_participant<'a>(
    participant: &'a mut Option<&mut dyn EffectExecutionParticipant>,
) -> Option<&'a mut dyn EffectExecutionParticipant> {
    match participant {
        Some(inner) => Some(&mut **inner),
        None => None,
    }
}

/// Real durable-commit participant plugged into the `RunDriver` turn commit
/// boundary:
/// `candidate turn -> full validation -> atomic durable commit -> memory publish -> legal outbox dispatch`.
pub trait TurnCommitParticipant {
    /// Atomically persists the candidate turn (Journal, Decisions, full
    /// Commands/Outbox, state_version, optional Checkpoint) BEFORE memory
    /// publication. Returning `Err` aborts the turn with zero memory advance.
    fn commit_candidate_turn(
        &mut self,
        candidate: &CandidateTurnCommit<'_>,
    ) -> Result<(), CompositionError>;

    /// R32 unified participants expose their effect authority through the same
    /// mutable object, avoiding two aliased `&mut DurableRunStore` handles.
    fn effect_execution(&mut self) -> Option<&mut dyn EffectExecutionParticipant> {
        None
    }

    /// Optional deterministic fault-injection hook checked *after* disk commit
    /// succeeded and *before* `DurabilityStore::publish_staged` swaps memory.
    /// Returning `Some(err)` leaves the committed fact on disk, prevents
    /// memory publication, and transitions the run to reconstruction-blocked
    /// `CommitBlocked`.
    fn take_post_disk_publish_fault(&mut self) -> Option<CompositionError> {
        None
    }
}

/// One conservative resource-reclamation outcome produced while a run is in
/// `CommitBlocked` (no reducer turn advanced, no auto-retry triggered).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitBlockedReclaimEntry {
    /// Dispatched invocation id.
    pub invocation_id: String,
    /// Reducer occurrence key.
    pub occurrence: String,
    /// Attempt ordinal.
    pub attempt: u32,
    /// Conservative disposition (`cancelled_before_result`,
    /// `collected_late_conservative`, or `unknown_side_effect_retained`).
    pub disposition: &'static str,
}

/// The answer to one owner-delivered completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionReceipt {
    /// The completion was queued for the pending attempt and will close it at
    /// the next bounded poll.
    Queued,
    /// The delivery was refused; the reason is recorded in the delivery log.
    Refused {
        /// `unknown_invocation`, `already_completed`, `late_after_close` or
        /// `duplicate_inbox`.
        disposition: &'static str,
    },
}

impl<H: InvocationHandler> RunDriver<H> {
    /// Creates a pre-bootstrap driver (0 committed turns, `RunStarted` at
    /// journal seq 1, owner fence acquired) WITHOUT committing Turn 1 yet.
    /// Call [`Self::bootstrap_turn`] next so durable participants can attach
    /// before Turn 1 is persisted and published.
    ///
    /// # Errors
    /// [`CompositionError`] when the sealed plan no longer rebuilds, the
    /// store rejects initialization/ownership, or the inputs are rejected.
    pub fn new_pre_bootstrap(
        world: &CompileWorld,
        admission: ExecutionAdmission,
        run_id: &str,
        inputs: &BTreeMap<String, String>,
        handler: H,
        cancel_before_start: bool,
        budgets: BudgetLimits,
    ) -> Result<Self, CompositionError> {
        binding::verify_sealed(world, &admission)?;
        let admitted = binding::admit_encoded_inputs(&admission, inputs)?;
        let pin = plan_pin(&admission);
        let mut store = DurabilityStore::new(RunIdentity {
            run_id: run_id.to_owned(),
            epoch: ExecutionEpoch(0),
        });
        store
            .initialize_run()
            .map_err(|error| CompositionError::new("run_init_rejected", error.to_string()))?;
        store
            .acquire_ownership("composition-owner")
            .map_err(|error| CompositionError::new("owner_rejected", error.to_string()))?;
        let fence = store.current_fence().ok_or_else(|| {
            CompositionError::new("missing_fence", "owner acquisition did not yield a fence")
        })?;
        Ok(Self {
            admission,
            store,
            pin,
            fence,
            admitted,
            replies: BTreeMap::new(),
            recovered_receipt_pending: BTreeSet::new(),
            invocations: Vec::new(),
            turn_no: 1,
            skill_turn_usage: BTreeMap::new(),
            skill_occurrence_turn_usage: BTreeMap::new(),
            cancel_state: CancelState {
                external_pending: false,
                admitted: !cancel_before_start,
                recovery_hold: false,
            },
            budgets,
            refusals: Vec::new(),
            turn_cap_reached: false,
            cancel_sweeping: false,
            run_id: run_id.to_owned(),
            steps_used: 0,
            handler,
            deferred: BTreeMap::new(),
            effect_occupancies: BTreeMap::new(),
            effect_dispatches: BTreeMap::new(),
            completion_inbox: BTreeMap::new(),
            clock: crate::invocation::MonotonicClock::system(),
            invocation_closure: BTreeMap::new(),
            delivery_log: Vec::new(),
            time_decisions: Vec::new(),
            cancel_requested_at_ms: None,
        })
    }

    /// Builds a recovered live driver only after R32 durable acquisition and
    /// `DurabilityStore::from_verified_execution_recovery` have succeeded.
    /// No bootstrap fact, handler call, Worker job or new ExecutionEpoch is
    /// created. Historical Skill budgets are reconstructed from replay states.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_verified_execution_recovery(
        world: &CompileWorld,
        admission: ExecutionAdmission,
        inputs: &BTreeMap<String, String>,
        store: DurabilityStore,
        history_states: &[ReferenceSemanticState],
        recovered_replies: Vec<RecoveredEffectReply>,
        handler: H,
        budgets: BudgetLimits,
    ) -> Result<Self, CompositionError> {
        binding::verify_sealed(world, &admission)?;
        let admitted = binding::admit_encoded_inputs(&admission, inputs)?;
        let pin = plan_pin(&admission);
        let run_id = store.run().run_id.clone();
        let fence = store.current_fence().ok_or_else(|| {
            CompositionError::new(
                "r32_recovered_fence_missing",
                "verified recovery store has no current execution owner",
            )
        })?;
        let turn_no = store
            .turn_records()
            .last()
            .map_or(1, |turn| turn.turn.turn_no.saturating_add(1));
        if history_states.len() != usize::try_from(turn_no.saturating_sub(1)).unwrap_or(usize::MAX)
        {
            return Err(CompositionError::new(
                "historical_dependency_missing",
                "per-turn replay states do not match the recovered turn count",
            ));
        }
        let recovery_hold = store.state().instances.values().any(|instance| {
            matches!(
                &instance.kind,
                InstanceKind::Invoke(invocation)
                    if invocation.phase == InvocationPhase::RecoveryBlocked
            )
        });
        let cancel_sweeping = store.state().cancel_requested;
        let mut driver = Self {
            admission,
            store,
            pin,
            fence,
            admitted,
            replies: BTreeMap::new(),
            recovered_receipt_pending: BTreeSet::new(),
            invocations: Vec::new(),
            turn_no: 1,
            skill_turn_usage: BTreeMap::new(),
            skill_occurrence_turn_usage: BTreeMap::new(),
            cancel_state: CancelState {
                external_pending: false,
                admitted: true,
                recovery_hold,
            },
            budgets,
            refusals: Vec::new(),
            turn_cap_reached: false,
            cancel_sweeping,
            run_id,
            steps_used: u32::try_from(turn_no.saturating_sub(1)).unwrap_or(MAX_STEPS),
            handler,
            deferred: BTreeMap::new(),
            effect_occupancies: BTreeMap::new(),
            effect_dispatches: BTreeMap::new(),
            completion_inbox: BTreeMap::new(),
            clock: crate::invocation::MonotonicClock::system(),
            invocation_closure: BTreeMap::new(),
            delivery_log: Vec::new(),
            time_decisions: Vec::new(),
            cancel_requested_at_ms: None,
        };
        let mut before = ReferenceSemanticState::new(af_reference_interpreter::RunContext {
            run_id: driver.run_id.clone(),
            execution_epoch: u32::try_from(driver.store.run().epoch.0).unwrap_or(u32::MAX),
        });
        for (index, after) in history_states.iter().enumerate() {
            let previous = std::mem::replace(&mut before, after.clone());
            driver.attribute_skill_turn(index as u64 + 1, &previous, after);
        }
        driver.turn_no = turn_no;

        for recovered in recovered_replies {
            let key = (recovered.occurrence.clone(), recovered.attempt);
            let occurrence = driver
                .store
                .state()
                .instances
                .get(&recovered.occurrence)
                .map(|instance| instance.occurrence.clone())
                .ok_or_else(|| {
                    CompositionError::new(
                        "r32_receipt_occurrence_missing",
                        "persisted receipt references an unknown historical occurrence",
                    )
                })?;
            let phase = driver
                .store
                .state()
                .instance(&occurrence)
                .and_then(|instance| {
                    let InstanceKind::Invoke(invocation) = &instance.kind else {
                        return None;
                    };
                    invocation
                        .attempts
                        .iter()
                        .find(|(ordinal, _)| *ordinal == recovered.attempt)
                        .map(|(_, phase)| *phase)
                });
            if phase != Some(AttemptPhase::Started) {
                return Err(CompositionError::new(
                    "r32_receipt_without_started_attempt",
                    format!(
                        "receipt for {}/{} does not reference a Started attempt",
                        recovered.occurrence, recovered.attempt
                    ),
                ));
            }
            let request = driver.resolve_attempt_request(&occurrence, recovered.attempt)?;
            let current_implementation = driver.handler.implementation(&request);
            if current_implementation != recovered.implementation
                || crate::adapter::request_digest(&request.inputs) != recovered.request_digest
            {
                return Err(CompositionError::new(
                    "historical_dependency_digest_mismatch",
                    "current handler/request differs from the persisted R32 receipt",
                ));
            }
            if driver.replies.insert(key, recovered.reply).is_some() {
                return Err(CompositionError::new(
                    "r32_duplicate_recovered_receipt",
                    "duplicate recovered receipt for one attempt",
                ));
            }
        }
        driver.rebuild_invocation_observations()?;
        driver.recovered_receipt_pending = driver.replies.keys().cloned().collect();
        Ok(driver)
    }

    /// Executes Turn 1 (`RunStarted`) through the unified candidate → validate
    /// → atomic durable commit → memory publish pipeline. On durable refusal,
    /// `self.store` remains at 0 committed turns (memory never advances ahead
    /// of disk).
    pub fn bootstrap_turn(
        &mut self,
        world: &CompileWorld,
        participant: Option<&mut dyn TurnCommitParticipant>,
    ) -> Result<(), CompositionError> {
        self.commit_candidate_pipeline(world, None, Some(1), participant)?;
        self.turn_no += 1;
        Ok(())
    }

    /// Creates the store and commits the bootstrap turn (non-durable mode).
    /// The handler is not invoked here. On success the run is at turn 2 and
    /// ready to advance.
    ///
    /// # Errors
    /// [`CompositionError`] when the sealed plan no longer rebuilds, the
    /// store rejects initialization/ownership, or the inputs are rejected.
    pub fn bootstrap(
        world: &CompileWorld,
        admission: ExecutionAdmission,
        run_id: &str,
        inputs: &BTreeMap<String, String>,
        handler: H,
        cancel_before_start: bool,
        budgets: BudgetLimits,
    ) -> Result<Self, CompositionError> {
        let mut driver = Self::new_pre_bootstrap(
            world,
            admission,
            run_id,
            inputs,
            handler,
            cancel_before_start,
            budgets,
        )?;
        driver.bootstrap_turn(world, None)?;
        Ok(driver)
    }

    /// Requests cooperative cancellation. The cancel fact is admitted by the
    /// next [`RunDriver::advance`] call through the existing cancel path; the
    /// handler is never invoked for a cancelled attempt. The cancel-phase
    /// deadlines of every pending dispatch are anchored at this instant.
    pub fn request_cancel(&mut self) {
        self.cancel_state.external_pending = true;
        if self.cancel_requested_at_ms.is_none() {
            let requested_at = self.clock.now_ms();
            self.cancel_requested_at_ms = Some(requested_at);
            for dispatch in self.deferred.values_mut() {
                dispatch.cancel_requested_at_ms = Some(requested_at);
            }
        }
    }

    /// Installs the run's monotonic clock before any deferred dispatch. Replay
    /// never calls this and never reinterprets a recorded timeout decision.
    pub fn set_clock(
        &mut self,
        clock: crate::invocation::MonotonicClock,
    ) -> Result<(), CompositionError> {
        if !self.deferred.is_empty() || !self.completion_inbox.is_empty() {
            return Err(CompositionError::new(
                "monotonic_clock_rejected",
                "cannot replace the clock of an active invocation",
            ));
        }
        self.clock = clock;
        Ok(())
    }

    /// Whether the reducer reached a terminal workflow outcome.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        self.store.state().workflow_outcome.is_some()
    }

    /// Whether the declared turn budget stopped the last advance.
    #[must_use]
    pub fn turn_cap_reached(&self) -> bool {
        self.turn_cap_reached
    }

    /// The canonical store backing this run.
    #[must_use]
    pub fn store(&self) -> &DurabilityStore {
        &self.store
    }

    /// The plan pin used for checkpoint validation.
    #[must_use]
    pub fn pin(&self) -> &PlanPin {
        &self.pin
    }

    /// The writer fence for the run.
    #[must_use]
    pub fn fence(&self) -> &JournalWriterFence {
        &self.fence
    }

    /// Handler completions observed so far.
    #[must_use]
    pub fn invocations(&self) -> &[InvocationObservation] {
        &self.invocations
    }

    /// Budget refusals decided so far.
    #[must_use]
    pub fn refusals(&self) -> &[PreDispatchRefusal] {
        &self.refusals
    }

    /// The pinned budget envelope.
    #[must_use]
    pub fn budgets(&self) -> &BudgetLimits {
        &self.budgets
    }

    /// Current committed-turn count, including bootstrap.
    #[must_use]
    pub fn turns_committed(&self) -> u64 {
        self.turn_no.saturating_sub(1)
    }

    /// Read-only aggregate per-Skill committed turn counts keyed by exact
    /// instance path. This is observation, not the max_turns enforcement unit.
    #[must_use]
    pub fn skill_turn_usage(&self) -> BTreeMap<String, usize> {
        self.skill_turn_usage
            .iter()
            .map(|(path, turns)| (path.join("/"), turns.len()))
            .collect()
    }

    /// Read-only committed turn counts for each Skill occurrence, keyed by
    /// `instance/path@reducer-occurrence`. This is the max_turns enforcement
    /// domain and preserves independent nested model/tool allowances.
    #[must_use]
    pub fn skill_occurrence_turn_usage(&self) -> BTreeMap<String, usize> {
        self.skill_occurrence_turn_usage
            .iter()
            .map(|((path, occurrence), turns)| {
                (format!("{}@{occurrence}", path.join("/")), turns.len())
            })
            .collect()
    }

    pub(crate) fn skill_turn_cap_paths(&self) -> Vec<String> {
        let lowered = self.admission.lowered();
        lowered
            .skill_constraints
            .iter()
            .filter(|scope| {
                scope.max_turns.is_some_and(|limit| {
                    self.store.state().instances.iter().any(|(key, instance)| {
                        lowered
                            .computation_nodes
                            .get(&instance.occurrence.plan_op.raw())
                            .is_some_and(|node| scope.node_ids.contains(node))
                            && instance.lifecycle
                                != af_reference_interpreter::LifecyclePhase::Terminal
                            && self
                                .skill_occurrence_turn_usage
                                .get(&(scope.instance_path.clone(), key.clone()))
                                .map_or(0, BTreeSet::len)
                                >= limit as usize
                    })
                })
            })
            .map(|scope| scope.instance_path.join("/"))
            .collect()
    }

    /// Settled call consumption derived from committed state: an invocation
    /// counts only once it obtained execution admission (scheduled at least
    /// one attempt). Pre-dispatch refusals never consumed a call, so a real
    /// handler overrun is still reported without counting unexecuted nodes.
    #[must_use]
    pub fn observation(&self) -> BudgetObservation {
        BudgetObservation::consumed(self, self.admission.lowered())
    }

    /// Drives at most `max_turns` reducer turns (non-durable mode).
    ///
    /// # Errors
    /// [`CompositionError`] when a fact or a turn is rejected.
    pub fn advance(
        &mut self,
        world: &CompileWorld,
        max_turns: u32,
    ) -> Result<AdvanceReport, CompositionError> {
        self.advance_with_participant(world, max_turns, None)
    }

    /// Drives at most `max_turns` reducer turns with an optional pre-publication
    /// [`TurnCommitParticipant`]. When a participant is present, every candidate
    /// turn is staged and validated on a candidate clone, committed atomically
    /// to disk BEFORE memory publication, and published into `self.store` ONLY
    /// after disk commit succeeds.
    ///
    /// # Errors
    /// [`CompositionError`] when a fact, durable commit, or memory publication
    /// is rejected.
    pub fn advance_with_participant(
        &mut self,
        world: &CompileWorld,
        max_turns: u32,
        participant: Option<&mut dyn TurnCommitParticipant>,
    ) -> Result<AdvanceReport, CompositionError> {
        self.advance_internal(world, max_turns, participant, None, false)
    }

    /// Drives R32 through one unified durable participant. Both turn commits
    /// and actual effect boundaries share the same store/owner evidence.
    pub fn advance_with_unified_participant(
        &mut self,
        world: &CompileWorld,
        max_turns: u32,
        participant: &mut dyn TurnCommitParticipant,
    ) -> Result<AdvanceReport, CompositionError> {
        self.advance_internal(world, max_turns, Some(participant), None, true)
    }

    /// R32 extension of the real advance loop. The optional effect participant
    /// is independent of the turn participant so legacy R31 durable execution
    /// keeps its exact historical behavior.
    pub fn advance_with_effect_participant(
        &mut self,
        world: &CompileWorld,
        max_turns: u32,
        participant: Option<&mut dyn TurnCommitParticipant>,
        effect_participant: Option<&mut dyn EffectExecutionParticipant>,
    ) -> Result<AdvanceReport, CompositionError> {
        self.advance_internal(world, max_turns, participant, effect_participant, false)
    }

    fn advance_internal(
        &mut self,
        world: &CompileWorld,
        max_turns: u32,
        mut participant: Option<&mut dyn TurnCommitParticipant>,
        mut effect_participant: Option<&mut dyn EffectExecutionParticipant>,
        unified_effect: bool,
    ) -> Result<AdvanceReport, CompositionError> {
        let mut turns_driven = 0u64;
        let refusals_before = self.refusals.len();
        let max_turns = u32::max(max_turns, 1);
        while turns_driven < u64::from(max_turns) && self.steps_used < MAX_STEPS {
            if self.cancel_state.external_pending {
                if let Some(fact) = self.cancel_unknown_started_attempt()? {
                    self.admit_committed_fact_with(world, fact, participant.as_deref_mut())?;
                    self.cancel_state.recovery_hold = true;
                    self.cancel_state.external_pending = false;
                    self.steps_used += 1;
                    self.turn_no += 1;
                    turns_driven += 1;
                    continue;
                }
            }
            if !self.cancel_state.admitted || self.cancel_state.external_pending {
                // Cancellation is the release path, not business progress, so
                // the advance-turn budget never blocks it.
                self.admit_committed_fact_with(
                    world,
                    candidate(&self.run_id, "cancel", EventPayload::RunCancelRequested),
                    participant.as_deref_mut(),
                )?;
                self.cancel_state.admitted = true;
                self.cancel_state.external_pending = false;
                self.cancel_sweeping = true;
                self.steps_used += 1;
                self.turn_no += 1;
                turns_driven += 1;
                continue;
            }
            if !self.cancel_sweeping && !self.skill_turn_cap_paths().is_empty() {
                self.turn_cap_reached = true;
                break;
            }
            if let Some(cap) = self.budgets.advance_turns {
                if !self.cancel_sweeping && self.turns_committed() >= cap {
                    self.turn_cap_reached = true;
                    break;
                }
            }
            if self.store.state().workflow_outcome.is_some() {
                break;
            }
            // Managed effect host: phase deadlines are observed at the legal
            // scheduling point BEFORE the execution step, so a queue-phase
            // timeout fires before the attempt can begin executing.
            if let Some(fact) = self.expired_dispatch_sweep()? {
                self.admit_committed_fact_with(world, fact, participant.as_deref_mut())?;
                self.steps_used += 1;
                self.turn_no += 1;
                turns_driven += 1;
                continue;
            }
            // One bounded, explicit execution step. Actual adapter executions
            // happen only here — driven by the run owner — and never
            // implicitly at a result poll.
            let effect = if unified_effect {
                participant
                    .as_deref_mut()
                    .and_then(|participant| participant.effect_execution())
            } else {
                reborrow_effect_participant(&mut effect_participant)
            };
            let executed = if !self.recovered_receipt_pending.is_empty() {
                // A recovered persisted Receipt must become the next canonical
                // outcome before any newly queued business work can execute.
                0
            } else if let Some(authority) = effect {
                let commands = self.effect_command_contexts();
                let step = self.handler.execute_due_with_authority(
                    HOST_EXECUTION_BATCH,
                    &commands,
                    &self.effect_occupancies,
                    authority,
                )?;
                for permit in step.dispatched {
                    self.effect_dispatches
                        .insert((permit.occurrence.clone(), permit.attempt), permit);
                }
                step.executed
            } else {
                self.handler.execute_due(HOST_EXECUTION_BATCH)
            };
            let effect = if unified_effect {
                participant
                    .as_deref_mut()
                    .and_then(|participant| participant.effect_execution())
            } else {
                reborrow_effect_participant(&mut effect_participant)
            };
            if let Some(fact) = self.next_fact(effect)? {
                self.admit_committed_fact_with(world, fact, participant.as_deref_mut())?;
                self.steps_used += 1;
                self.turn_no += 1;
                turns_driven += 1;
                continue;
            }
            let before = progress_token(&self.store);
            self.commit_and_checkpoint_with(world, None, participant.as_deref_mut())?;
            self.turn_no += 1;
            turns_driven += 1;
            if progress_token(&self.store) != before {
                self.steps_used += 1;
                continue;
            }
            if executed > 0 || !self.handler.has_pending_dispatches() {
                self.steps_used += 1;
            }
            let Some(slot) = armed_retry_timer(&self.store) else {
                break;
            };
            self.steps_used += 1;
            self.admit_committed_fact_with(
                world,
                candidate(
                    &self.run_id,
                    &format!("timer/{slot}"),
                    EventPayload::TimerFired { timer_slot: slot },
                ),
                participant.as_deref_mut(),
            )?;
            self.turn_no += 1;
        }
        Ok(AdvanceReport {
            turns_driven,
            terminal: self
                .store
                .state()
                .workflow_outcome
                .map(|outcome| outcome.as_str().to_owned()),
            turn_cap_reached: self.turn_cap_reached,
            skill_turn_caps: self.skill_turn_cap_paths(),
            refusals: self.refusals[refusals_before..].to_vec(),
        })
    }

    /// Pre-checks whether [`Self::finalize`] can rebuild the sealed plan
    /// without consuming `self`, so callers never drop the driver (and its
    /// active worker ownership) on a finalize refusal.
    pub fn verify_finalize_ready(&self, world: &CompileWorld) -> Result<(), CompositionError> {
        build_plan(world, &self.admission).map(|_| ())
    }

    /// Builds the same terminal evidence the one-shot path builds: tail
    /// replay, full journal replay, bound outputs and workflow results.
    ///
    /// # Errors
    /// [`CompositionError`] when the sealed plan no longer rebuilds or the
    /// evidence projection fails.
    pub fn finalize(self, world: &CompileWorld) -> Result<RetainedWorkflow, CompositionError> {
        let plan = build_plan(world, &self.admission)?;
        let lowered = self.admission.lowered().clone();
        let instances = instance_observations(self.store.state());
        let tail = observe_tail(&self.store, &plan, &self.pin);
        let live = SemanticStateProjection::of(self.store.state());
        let live_projection_hex = hex_bytes(&live.digest());
        let (recovery_matches, recovery_error, replay_projection_hex, replay_state) =
            match full_replay(&self.store, &plan) {
                Ok(recovered) => {
                    let replayed = SemanticStateProjection::of(&recovered.state);
                    (
                        live == replayed,
                        None,
                        hex_bytes(&replayed.digest()),
                        Some(recovered.state),
                    )
                }
                Err(error) => (false, Some(error.to_string()), String::new(), None),
            };
        let workflow_results = workflow_results(&plan, self.store.state(), replay_state.as_ref());
        let journal_events = self
            .store
            .journal()
            .iter()
            .map(|envelope| envelope.event_type.to_owned())
            .collect();
        let outputs = bound_outputs(self.store.state(), &lowered);
        let budget_observation = self.observation();
        let RunDriver {
            admission,
            store,
            pin,
            fence,
            invocations,
            turn_no,
            budgets,
            refusals,
            run_id,
            delivery_log,
            time_decisions,
            ..
        } = self;
        let report = RunReport {
            run_id: run_id.clone(),
            plan_digest_hex: Some(admission.plan_digest_hex().to_owned()),
            publish_gate_closed: admission.publish_blockers().len() == 3,
            publish_blockers: admission.publish_blockers().to_vec(),
            workflow_outcome: live.workflow_outcome.map(str::to_owned),
            journal_events,
            outputs,
            workflow_results,
            recovery_matches,
            recovery_error,
            live_projection_hex,
            replay_projection_hex,
            turns: turn_no.saturating_sub(1),
            invocations,
            budget_observation,
            instances,
            tail_replay_verified: tail.verified,
            tail_replay_error: tail.error,
            tail_projection_hex: tail.projection_hex,
            tail_checkpoints_checked: tail.checked,
            tail_checkpoints_matched: tail.matched,
            tail_idempotent: tail.idempotent,
            tail_scope: "in_process_store_model",
            ir_digest_hex: admission.ir_digest_hex().to_owned(),
            lock_graph_digest_hex: admission.lock_graph_digest_hex().to_owned(),
            component_contract_pins: admission.component_contract_pins().to_vec(),
            resolution_snapshot: admission.resolution_snapshot().to_owned(),
            reducer_revision: admission.reducer_revision().to_owned(),
            semantics_version: admission.semantics_version().to_owned(),
            binding_verified: true,
            budget_limits: budgets,
            budget_refusals: refusals,
            effect_deliveries: delivery_log,
            time_decisions,
            invocation_policy_digest: admission.invocation_policy_digest().to_owned(),
        };
        Ok(RetainedWorkflow {
            report,
            store,
            pin,
            fence,
        })
    }

    /// A Started attempt whose transport cannot prove cancellation must enter
    /// the frozen lost-attempt recovery path before RunCancelRequested moves
    /// its phase to CancelRequested (where TaskAttemptLost is not legal).
    fn cancel_unknown_started_attempt(
        &mut self,
    ) -> Result<Option<ExternalSemanticCandidate>, CompositionError> {
        for ((occurrence_key, attempt), dispatch) in self.deferred.clone() {
            let Some(occurrence) = self
                .store
                .state()
                .instances
                .get(&occurrence_key)
                .map(|instance| instance.occurrence.clone())
            else {
                continue;
            };
            let request = self.invocation_request(&occurrence, attempt, &dispatch.inputs)?;
            if self.handler.pending_cancel_disposition(&request) != CancelDisposition::Unknown {
                continue;
            }
            let now = self.clock.now_ms();
            return Ok(Some(self.timeout_pending_attempt_at(
                &occurrence,
                attempt,
                &request,
                "cancel",
                Some(now),
                dispatch.phase_deadline_ms("cancel"),
            )));
        }
        Ok(None)
    }

    /// Observes the phased deadlines of every pending dispatch at the legal
    /// scheduling point before the host's execution step. Phase boundaries
    /// are refreshed from the owning handler first, so only the deadline of
    /// the phase the attempt is actually in can fire — and a queued attempt
    /// can never slip into execution past its queue window.
    fn expired_dispatch_sweep(
        &mut self,
    ) -> Result<Option<ExternalSemanticCandidate>, CompositionError> {
        for ((occurrence_key, attempt), dispatch) in self.deferred.clone() {
            let Some(occurrence) = self
                .store
                .state()
                .instances
                .get(&occurrence_key)
                .map(|instance| instance.occurrence.clone())
            else {
                continue;
            };
            let request = self.invocation_request(&occurrence, attempt, &dispatch.inputs)?;
            let started_at = self.handler.execution_started_at(&request);
            let completed_at = self.handler.transport_completed_at(&request);
            let needs_refresh = (dispatch.execution_started_at_ms.is_none()
                && started_at.is_some())
                || (dispatch.transport_completed_at_ms.is_none() && completed_at.is_some());
            let dispatch = if needs_refresh
                && let Some(record) = self.deferred.get_mut(&(occurrence_key.clone(), attempt))
            {
                if record.execution_started_at_ms.is_none() {
                    record.execution_started_at_ms = started_at;
                }
                if record.transport_completed_at_ms.is_none() {
                    record.transport_completed_at_ms = completed_at;
                }
                record.clone()
            } else {
                dispatch
            };
            let now = self.clock.now_ms();
            if let Some((kind, deadline)) = expired_monotonic(&dispatch, now) {
                return Ok(Some(self.timeout_pending_attempt_at(
                    &occurrence,
                    attempt,
                    &request,
                    kind,
                    Some(now),
                    Some(deadline),
                )));
            }
        }
        Ok(None)
    }

    fn effect_command_contexts(&self) -> BTreeMap<(String, u32), EffectCommandContext> {
        self.store
            .outbox()
            .entries
            .values()
            .filter_map(|entry| match &entry.payload {
                CommandPayload::ScheduleTaskAttempt {
                    occurrence,
                    attempt,
                } => Some(((occurrence.key(), *attempt), Self::command_context(entry))),
                _ => None,
            })
            .collect()
    }

    fn command_context(entry: &af_durability::outbox::OutboxEntry) -> EffectCommandContext {
        EffectCommandContext {
            command_id_hex: entry.command_id.hex(),
            command_payload_digest_hex: hex_bytes(&entry.payload_digest),
            outbox_state: format!("{:?}", entry.state),
        }
    }

    fn next_fact(
        &mut self,
        mut effect_participant: Option<&mut dyn EffectExecutionParticipant>,
    ) -> Result<Option<ExternalSemanticCandidate>, CompositionError> {
        // Snapshot the outbox first: the handlers below take `&mut self`.
        let mut pending = self
            .store
            .outbox()
            .entries
            .values()
            .cloned()
            .collect::<Vec<_>>();
        pending.sort_by(|left, right| left.slot.cmp(&right.slot));
        for entry in pending {
            let payload = entry.payload.clone();
            let fact = match payload {
                CommandPayload::ResolveInvocationPreparation { occurrence } => {
                    self.preparation_fact(&occurrence)
                }
                CommandPayload::ScheduleTaskAttempt {
                    occurrence,
                    attempt,
                } => {
                    let command = Self::command_context(&entry);
                    self.attempt_fact(
                        &occurrence,
                        attempt,
                        &command,
                        reborrow_effect_participant(&mut effect_participant),
                    )?
                }
                CommandPayload::CancelTaskAttempt {
                    occurrence,
                    attempt,
                } => {
                    // The outbox keeps the command after the answer is admitted.
                    // A second offer is the same EventKey; the journal keeps the
                    // original. Skipping it is not a new cancel fact. An
                    // unguaranteed transport answers the cancel through the
                    // lost-attempt fact instead, so its key guards too.
                    let key = format!("cancel/{}/{}", occurrence.key(), attempt);
                    let loss_key = format!("loss/{}/{}", occurrence.key(), attempt);
                    if self.journal_has_key(&key) || self.journal_has_key(&loss_key) {
                        continue;
                    }
                    // A pending deferred dispatch answers the cancel through
                    // its transport's own side-effect report. A CancelRequested
                    // attempt closes only through a cooperative outcome in the
                    // frozen reducer (a lost-attempt fact is reserved for
                    // Started attempts), so the canonical close is the
                    // Cancelled outcome either way; the transport's report is
                    // kept as evidence, and an unguaranteed report keeps the
                    // dispatch's allowance conservatively consumed (never
                    // released into over-admission) via the handler's
                    // cancel_pending.
                    let attempt_key = (occurrence.key(), attempt);
                    if let Some(dispatch) = self.deferred.get(&attempt_key).cloned() {
                        let request =
                            self.invocation_request(&occurrence, attempt, &dispatch.inputs)?;
                        let disposition = self.handler.cancel_pending(&request);
                        self.deferred.remove(&attempt_key);
                        let observed_outcome = match disposition {
                            CancelDisposition::Cancelled => "cancelled_before_result",
                            CancelDisposition::Unknown | CancelDisposition::NotPending => {
                                "cancelled_unknown_side_effect"
                            }
                        };
                        self.invocation_closure
                            .entry(crate::adapter::invocation_key(&[
                                occurrence.key().as_str(),
                                request.node_id.as_str(),
                                &attempt.to_string(),
                            ]))
                            .or_insert(observed_outcome);
                        self.invocations.push(InvocationObservation {
                            node_id: request.node_id.clone(),
                            component: request.component.clone(),
                            role: request.role,
                            attempt,
                            occurrence: occurrence.key(),
                            outcome: observed_outcome,
                            failure: None,
                            inputs: request.inputs.clone(),
                            handler_output: None,
                        });
                        return Ok(Some(candidate(
                            &self.run_id,
                            &key,
                            EventPayload::TaskAttemptOutcome {
                                occurrence,
                                attempt,
                                outcome: TerminalOutcome::Cancelled,
                                output: None,
                                failure: None,
                            },
                        )));
                    }
                    Some(candidate(
                        &self.run_id,
                        &key,
                        EventPayload::TaskAttemptOutcome {
                            occurrence,
                            attempt,
                            outcome: TerminalOutcome::Cancelled,
                            output: None,
                            failure: None,
                        },
                    ))
                }
                CommandPayload::ScheduleTimer { .. }
                | CommandPayload::CancelTimer { .. }
                | CommandPayload::ArmWait { .. }
                | CommandPayload::CancelWait { .. }
                | CommandPayload::StartChildExecution { .. }
                | CommandPayload::CancelChildExecution { .. }
                | CommandPayload::EvaluateRuntimeObligation { .. }
                | CommandPayload::CancelRuntimeObligation { .. } => None,
            };
            if fact.is_some() {
                return Ok(fact);
            }
        }
        Ok(None)
    }

    fn journal_has_key(&self, key: &str) -> bool {
        self.store
            .journal()
            .iter()
            .any(|event| event.event_key == key)
    }

    fn preparation_fact(
        &mut self,
        occurrence: &ComputationOccurrence,
    ) -> Option<ExternalSemanticCandidate> {
        let ready = self
            .store
            .state()
            .instance(occurrence)
            .is_some_and(|instance| {
                matches!(
                    &instance.kind,
                    InstanceKind::Invoke(invocation)
                        if invocation.phase == InvocationPhase::Preparing
                            && invocation.preparation_requested
                )
            });
        if !ready {
            return None;
        }
        let lowered = self.admission.lowered().clone();
        let decision = preparation_gate(self, &lowered, occurrence, &self.budgets.clone());
        let mut ready = match decision {
            GateDecision::Ready => true,
            GateDecision::Refuse {
                budget,
                limit,
                observed,
            } => {
                let head = self
                    .store
                    .journal()
                    .last()
                    .map_or(0, |envelope| envelope.journal_seq);
                let (node_id, component, role) = lowered
                    .invokes
                    .get(&occurrence.plan_op.raw())
                    .map_or((String::new(), String::new(), "tool"), |site| {
                        (site.node_id.clone(), site.component.clone(), site.role)
                    });
                self.refusals.push(PreDispatchRefusal {
                    seq: head,
                    occurrence: occurrence.key(),
                    node_id,
                    component,
                    role,
                    budget,
                    limit,
                    observed,
                    stage: "pre_dispatch",
                });
                false
            }
        };
        if ready {
            match self.resolve_attempt_request(occurrence, 1) {
                Ok(request) => {
                    if let Some((budget, limit, observed)) = self
                        .handler
                        .skill_effect_refusal(&request, &lowered.skill_constraints)
                    {
                        let head = self
                            .store
                            .journal()
                            .last()
                            .map_or(0, |envelope| envelope.journal_seq);
                        let (node_id, component, role) = lowered
                            .invokes
                            .get(&occurrence.plan_op.raw())
                            .map_or((String::new(), String::new(), "tool"), |site| {
                                (site.node_id.clone(), site.component.clone(), site.role)
                            });
                        self.refusals.push(PreDispatchRefusal {
                            seq: head,
                            occurrence: occurrence.key(),
                            node_id,
                            component,
                            role,
                            budget,
                            limit,
                            observed,
                            stage: "pre_dispatch",
                        });
                        ready = false;
                    }
                }
                Err(_) => {
                    ready = false;
                }
            }
        }
        Some(candidate(
            &self.run_id,
            &format!("prep/{}", occurrence.key()),
            EventPayload::InvocationPreparationOutcome {
                occurrence: occurrence.clone(),
                ready,
            },
        ))
    }

    fn attempt_fact(
        &mut self,
        occurrence: &ComputationOccurrence,
        attempt: u32,
        command: &EffectCommandContext,
        mut effect_participant: Option<&mut dyn EffectExecutionParticipant>,
    ) -> Result<Option<ExternalSemanticCandidate>, CompositionError> {
        let phase = self
            .store
            .state()
            .instance(occurrence)
            .and_then(|instance| {
                let InstanceKind::Invoke(invocation) = &instance.kind else {
                    return None;
                };
                invocation
                    .attempts
                    .iter()
                    .find(|(ordinal, _)| *ordinal == attempt)
                    .map(|(_, phase)| *phase)
            });
        match phase {
            Some(AttemptPhase::ScheduleRequested) => Ok(Some(candidate(
                &self.run_id,
                &format!("start/{}/{}", occurrence.key(), attempt),
                EventPayload::TaskAttemptStarted {
                    occurrence: occurrence.clone(),
                    attempt,
                },
            ))),
            Some(AttemptPhase::Started) => {
                let key = (occurrence.key(), attempt);
                // 0. A cached reply means the completion was already received;
                //    rebuild the same candidate without re-invoking anyone.
                if let Some(reply) = self.replies.get(&key).cloned()
                    && (self.recovered_receipt_pending.is_empty()
                        || self.recovered_receipt_pending.contains(&key))
                {
                    return self.finish_started_attempt(occurrence, attempt, reply);
                }
                // 1. A source-checked owner completion wins only when its
                //    receive instant precedes every configured real-time
                //    boundary. The original payload remains immutable.
                if let Some(owned) = self.completion_inbox.remove(&key) {
                    let Some(dispatch) = self.deferred.get(&key).cloned() else {
                        return Err(CompositionError::new(
                            "completion_without_dispatch",
                            "completion inbox lost its dispatch authority",
                        ));
                    };
                    let request = self.invocation_request(occurrence, attempt, &dispatch.inputs)?;
                    if owned.identity != dispatch.identity {
                        self.record_transport_delivery(
                            invocation_id_for(occurrence, &request, attempt),
                            &dispatch,
                            &owned.reply,
                            owned.source,
                            "authority_mismatch",
                            owned.received_at_ms,
                        );
                        return Ok(Some(self.timeout_pending_attempt_at(
                            occurrence,
                            attempt,
                            &request,
                            "completion",
                            Some(owned.received_at_ms),
                            None,
                        )));
                    }
                    if let Some(authority) = reborrow_effect_participant(&mut effect_participant) {
                        let implementation = InvocationImplementation {
                            adapter_id: dispatch.identity.adapter_id.clone(),
                            implementation_digest: dispatch.identity.implementation_digest.clone(),
                            profile_digest: dispatch.identity.profile_digest.clone(),
                        };
                        let permit = self.effect_dispatches.get(&key).ok_or_else(|| {
                            CompositionError::new(
                                "effect_dispatch_permit_missing",
                                "owner completion lost its actual-send permit",
                            )
                        })?;
                        authority.after_effect_completion(
                            &request,
                            &implementation,
                            command,
                            permit,
                            &owned.reply,
                            owned.source,
                        )?;
                    }
                    self.effect_occupancies.remove(&key);
                    self.effect_dispatches.remove(&key);
                    // The completion phase of an owner completion anchors at
                    // its explicit submission instant. The acceptance decision
                    // is evaluated at this consumption point: a submitted
                    // completion that waited past its completion window is
                    // late, and a deadline of an earlier phase (the attempt
                    // may never have executed) does not fire.
                    let submitted_dispatch = DeferredDispatch {
                        transport_completed_at_ms: Some(owned.received_at_ms),
                        ..dispatch.clone()
                    };
                    let consumed_at_ms = self.clock.now_ms();
                    if let Some((kind, deadline)) =
                        expired_monotonic(&submitted_dispatch, consumed_at_ms)
                    {
                        self.record_transport_delivery(
                            invocation_id_for(occurrence, &request, attempt),
                            &dispatch,
                            &owned.reply,
                            owned.source,
                            "late_completion",
                            consumed_at_ms,
                        );
                        return Ok(Some(self.timeout_pending_attempt_at(
                            occurrence,
                            attempt,
                            &request,
                            kind,
                            Some(consumed_at_ms),
                            Some(deadline),
                        )));
                    }
                    self.deferred.remove(&key);
                    let source = match owned.source {
                        "manual_recovery" => {
                            crate::invocation::OwnerCompletionSource::ManualRecovery
                        }
                        "deterministic_test" => {
                            crate::invocation::OwnerCompletionSource::DeterministicTest
                        }
                        other => {
                            return Err(CompositionError::new(
                                "completion_source_rejected",
                                format!("unknown inbox source {other}"),
                            ));
                        }
                    };
                    self.handler.account_owner_completion(&request, source)?;
                    return self.finish_started_attempt(occurrence, attempt, owned.reply);
                }
                // 2. A pending deferred dispatch gets at most one bounded poll.
                //    Real time can expire while no run is advanced; the next
                //    legal scheduling point observes it before doing new work.
                if let Some(dispatch) = self.deferred.get(&key).cloned() {
                    let request = self.invocation_request(occurrence, attempt, &dispatch.inputs)?;
                    // The dispatch phase begins when the host's execution step
                    // actually started this invocation, and the completion
                    // phase begins when that invocation actually finished.
                    // The owner observes the real phase boundaries from the
                    // host before any phased deadline decision, so a deadline
                    // of an exited phase can never fire again.
                    let started_at = self.handler.execution_started_at(&request);
                    let completed_at = self.handler.transport_completed_at(&request);
                    let needs_refresh = (dispatch.execution_started_at_ms.is_none()
                        && started_at.is_some())
                        || (dispatch.transport_completed_at_ms.is_none() && completed_at.is_some());
                    if needs_refresh && let Some(record) = self.deferred.get_mut(&key) {
                        if record.execution_started_at_ms.is_none() {
                            record.execution_started_at_ms = started_at;
                        }
                        if record.transport_completed_at_ms.is_none() {
                            record.transport_completed_at_ms = completed_at;
                        }
                    }
                    let dispatch = self.deferred.get(&key).cloned().unwrap_or(dispatch);
                    let now = self.clock.now_ms();
                    if let Some((kind, deadline)) = expired_monotonic(&dispatch, now) {
                        return Ok(Some(self.timeout_pending_attempt_at(
                            occurrence,
                            attempt,
                            &request,
                            kind,
                            Some(now),
                            Some(deadline),
                        )));
                    }
                    match self.handler.poll(&request) {
                        PollOutcome::Delivered(reply) => {
                            let received_at_ms = self.clock.now_ms();
                            let implementation = self.handler.implementation(&request);
                            let invocation_id = invocation_id_for(occurrence, &request, attempt);
                            if implementation.adapter_id != dispatch.identity.adapter_id
                                || implementation.implementation_digest
                                    != dispatch.identity.implementation_digest
                                || implementation.profile_digest != dispatch.identity.profile_digest
                            {
                                self.record_transport_delivery(
                                    invocation_id,
                                    &dispatch,
                                    &reply,
                                    "transport",
                                    "authority_mismatch",
                                    received_at_ms,
                                );
                                return Ok(Some(self.timeout_pending_attempt_at(
                                    occurrence,
                                    attempt,
                                    &request,
                                    "completion",
                                    Some(received_at_ms),
                                    None,
                                )));
                            }
                            if let Some(authority) =
                                reborrow_effect_participant(&mut effect_participant)
                            {
                                if let Some(permit) = self.effect_dispatches.get(&key) {
                                    authority.after_effect_completion(
                                        &request,
                                        &implementation,
                                        command,
                                        permit,
                                        &reply,
                                        "transport",
                                    )?;
                                } else if !self.effect_occupancies.contains_key(&key) {
                                    return Err(CompositionError::new(
                                        "effect_dispatch_permit_missing",
                                        "transport completion has neither a Dispatch Permit nor a retained Occupancy proving no-send",
                                    ));
                                }
                            }
                            if let Some(authority) =
                                reborrow_effect_participant(&mut effect_participant)
                                && let Some(error) = authority.take_post_receipt_fault()
                            {
                                return Err(error);
                            }
                            self.effect_occupancies.remove(&key);
                            self.effect_dispatches.remove(&key);
                            // The completion receive boundary is this pickup:
                            // the completion window runs from the actual
                            // result receive, never from the dispatch.
                            let received_dispatch = DeferredDispatch {
                                transport_completed_at_ms: Some(received_at_ms),
                                ..dispatch.clone()
                            };
                            if let Some((kind, deadline)) =
                                expired_monotonic(&received_dispatch, received_at_ms)
                            {
                                self.record_transport_delivery(
                                    invocation_id,
                                    &dispatch,
                                    &reply,
                                    "transport",
                                    "late_completion",
                                    received_at_ms,
                                );
                                return Ok(Some(self.timeout_pending_attempt_at(
                                    occurrence,
                                    attempt,
                                    &request,
                                    kind,
                                    Some(received_at_ms),
                                    Some(deadline),
                                )));
                            }
                            self.deferred.remove(&key);
                            self.record_transport_delivery(
                                invocation_id,
                                &dispatch,
                                &reply,
                                "transport",
                                "transport_delivered",
                                received_at_ms,
                            );
                            return self.finish_started_attempt(occurrence, attempt, reply);
                        }
                        PollOutcome::StillPending => {
                            if dispatch
                                .deadline_turn
                                .is_some_and(|deadline| self.turns_committed() >= deadline)
                            {
                                return Ok(Some(
                                    self.timeout_pending_attempt(occurrence, attempt, &request),
                                ));
                            }
                            return Ok(None);
                        }
                    }
                }
                // While any recovered Receipt awaits its canonical outcome, a
                // different noncached Started attempt must not submit fresh
                // business work ahead of it (including the synchronous path).
                if !self.recovered_receipt_pending.is_empty() {
                    return Ok(None);
                }
                // 3. Fresh dispatch. A synchronous handler completes inside
                //    the call (the historical path); a deferred handler
                //    records the dispatch and leaves the attempt Started.
                let request = self.resolve_attempt_request(occurrence, attempt)?;
                let origin = self.tool_origin_proof(occurrence, attempt, &request)?;
                self.handler.bind_tool_origin(&request, origin)?;
                let consumer = self.observation_consumer_proof(occurrence, attempt, &request)?;
                self.handler.bind_observation_consumer(&request, consumer)?;
                let implementation = self.handler.implementation(&request);
                let deferred_submission = self.handler.submission_is_deferred(&request);
                if let Some(authority) = reborrow_effect_participant(&mut effect_participant) {
                    let occupancy =
                        match authority.before_effect_occupancy(&request, &implementation, command)
                        {
                            Ok(occupancy) => occupancy,
                            Err(error) if error.code() == "shared_profile_budget_exhausted" => {
                                self.handler
                                    .record_pre_call_budget_refusal(&request, &implementation);
                                let reply = InvocationReply::Failed {
                                    failure: Some(
                                        crate::adapter::AdapterFault::Capability
                                            .failure_pin()
                                            .to_owned(),
                                    ),
                                };
                                return self.finish_started_attempt(occurrence, attempt, reply);
                            }
                            Err(error) => return Err(error),
                        };
                    if deferred_submission {
                        self.effect_occupancies.insert(key.clone(), occupancy);
                    } else {
                        let dispatch = authority.before_effect_dispatch(
                            &request,
                            &implementation,
                            command,
                            &occupancy,
                        )?;
                        self.effect_dispatches.insert(key.clone(), dispatch);
                    }
                }
                if !deferred_submission
                    && let Some(authority) = reborrow_effect_participant(&mut effect_participant)
                    && let Some(error) = authority.take_post_dispatch_fault()
                {
                    return Err(error);
                }
                match self.handler.submit(&request) {
                    DeferredOutcome::Pending { deadline_turns } => {
                        let dispatched_turn = self.turns_committed();
                        let policy = self
                            .admission
                            .invocation_policies()
                            .get(&request.node_id)
                            .cloned();
                        let logical_window = match (
                            deadline_turns,
                            policy
                                .as_ref()
                                .and_then(|policy| policy.logical_deadline_turns),
                        ) {
                            (Some(left), Some(right)) => Some(left.min(right)),
                            (Some(left), None) => Some(left),
                            (None, Some(right)) => Some(right),
                            (None, None) => None,
                        };
                        let dispatched_at_ms = self.clock.now_ms();
                        let identity = CompletionIdentity {
                            run_id: self.run_id.clone(),
                            occurrence: occurrence.key(),
                            node_id: request.node_id.clone(),
                            attempt,
                            request_digest: crate::adapter::request_digest(&request.inputs),
                            adapter_id: implementation.adapter_id,
                            implementation_digest: implementation.implementation_digest,
                            profile_digest: implementation.profile_digest,
                            policy_digest: policy
                                .as_ref()
                                .map(|policy| policy.policy_digest.clone()),
                        };
                        self.deferred.insert(
                            key,
                            DeferredDispatch {
                                dispatched_turn,
                                deadline_turn: logical_window
                                    .map(|window| dispatched_turn.saturating_add(window)),
                                inputs: request.inputs.clone(),
                                node_id: request.node_id.clone(),
                                component: request.component.clone(),
                                identity,
                                dispatched_at_ms,
                                // The queue window binds only the queueing
                                // phase; its absolute deadline is derived
                                // from the dispatch instant on demand.
                                queue_window_ms: policy
                                    .as_ref()
                                    .and_then(|policy| policy.queue_timeout_ms),
                                dispatch_window_ms: policy
                                    .as_ref()
                                    .and_then(|policy| policy.dispatch_timeout_ms),
                                completion_window_ms: policy
                                    .as_ref()
                                    .and_then(|policy| policy.completion_timeout_ms),
                                cancel_window_ms: policy
                                    .as_ref()
                                    .and_then(|policy| policy.cancel_timeout_ms),
                                execution_started_at_ms: None,
                                transport_completed_at_ms: None,
                                cancel_requested_at_ms: self.cancel_requested_at_ms,
                                policy,
                            },
                        );
                        self.invocations.push(InvocationObservation {
                            node_id: request.node_id.clone(),
                            component: request.component.clone(),
                            role: request.role,
                            attempt,
                            occurrence: occurrence.key(),
                            outcome: "deferred_dispatch",
                            failure: None,
                            inputs: request.inputs.clone(),
                            handler_output: None,
                        });
                        Ok(None)
                    }
                    DeferredOutcome::Ready(reply) => {
                        if let Some(authority) =
                            reborrow_effect_participant(&mut effect_participant)
                        {
                            if deferred_submission {
                                let occupancy = self.effect_occupancies.get(&key).ok_or_else(|| {
                                    CompositionError::new(
                                        "effect_occupancy_permit_missing",
                                        "deferred Ready outcome lost its durable occupancy permit",
                                    )
                                })?;
                                authority.release_effect_occupancy(
                                    &request,
                                    &implementation,
                                    command,
                                    occupancy,
                                    "submission_completed_before_actual_send",
                                )?;
                            } else {
                                let dispatch =
                                    self.effect_dispatches.get(&key).ok_or_else(|| {
                                        CompositionError::new(
                                            "effect_dispatch_permit_missing",
                                            "synchronous completion lost its actual-send permit",
                                        )
                                    })?;
                                authority.after_effect_completion(
                                    &request,
                                    &implementation,
                                    command,
                                    dispatch,
                                    &reply,
                                    "synchronous",
                                )?;
                            }
                        }
                        if let Some(authority) =
                            reborrow_effect_participant(&mut effect_participant)
                            && let Some(error) = authority.take_post_receipt_fault()
                        {
                            return Err(error);
                        }
                        self.effect_occupancies.remove(&key);
                        self.effect_dispatches.remove(&key);
                        self.finish_started_attempt(occurrence, attempt, reply)
                    }
                }
            }
            Some(AttemptPhase::CancelRequested | AttemptPhase::Terminal) | None => Ok(None),
        }
    }

    /// Caches one completion, converts it to the declared output type under
    /// the result-acceptance cap and builds the canonical outcome candidate.
    /// Idempotent per attempt: the reply is cached before conversion, so a
    /// rejected conversion never re-invokes the handler.
    fn finish_started_attempt(
        &mut self,
        occurrence: &ComputationOccurrence,
        attempt: u32,
        reply: InvocationReply,
    ) -> Result<Option<ExternalSemanticCandidate>, CompositionError> {
        let key = (occurrence.key(), attempt);
        let request = self.resolve_attempt_request(occurrence, attempt)?;
        self.record_invocation_completion(&request, &reply);
        let Some(site) = self
            .admission
            .lowered()
            .invokes
            .get(&occurrence.plan_op.raw())
        else {
            return Err(CompositionError::new(
                "unknown_invoke",
                format!("occurrence {} is not a lowered invoke", occurrence.key()),
            ));
        };
        // A successful tool attempt with a bound origin proof completes the
        // observation's provenance chain: the provider conversation that
        // opened the call may only consume the result through this record.
        if site.role == "tool" {
            self.handler.record_tool_observation(
                &occurrence.key(),
                &site.node_id.clone(),
                attempt,
                &reply,
            );
        }
        self.invocation_closure
            .entry(crate::adapter::invocation_key(&[
                occurrence.key().as_str(),
                site.node_id.as_str(),
                &attempt.to_string(),
            ]))
            .or_insert("completed");
        let policy_cap = self
            .admission
            .invocation_policies()
            .get(&site.node_id)
            .and_then(|policy| policy.max_response_bytes);
        let (response_cap, response_budget) = match (self.budgets.output_bytes, policy_cap) {
            (Some(run), Some(node)) if node < run => (Some(node), "node_output_bytes"),
            (Some(run), _) => (Some(run), "output_bytes"),
            (None, Some(node)) => (Some(node), "node_output_bytes"),
            (None, None) => (None, "output_bytes"),
        };
        // Normalize both fresh and recovered Replies. A persisted Receipt may
        // already be cached, but it is not exempt from result-acceptance caps.
        // A cached value wins over any later conflicting delivery; normalizing
        // an already-normalized failure is idempotent.
        let mut normalized = self.replies.get(&key).cloned().unwrap_or(reply);
        if let (InvocationReply::Succeeded { output }, Some(cap)) = (&normalized, response_cap) {
            if output.len() > cap {
                let head = self
                    .store
                    .journal()
                    .last()
                    .map_or(0, |envelope| envelope.journal_seq);
                let lowered = self.admission.lowered();
                let (node_id, component, role) = lowered
                    .invokes
                    .get(&occurrence.plan_op.raw())
                    .map_or((String::new(), String::new(), "tool"), |site| {
                        (site.node_id.clone(), site.component.clone(), site.role)
                    });
                self.refusals.push(PreDispatchRefusal {
                    seq: head,
                    occurrence: occurrence.key(),
                    node_id,
                    component,
                    role,
                    budget: response_budget.to_owned(),
                    limit: cap as u64,
                    observed: output.len() as u64,
                    stage: "pre_journal",
                });
                normalized = InvocationReply::Failed { failure: None };
            }
        }
        self.replies.insert(key.clone(), normalized);
        let reply = self.replies.get(&key).expect("normalized reply").clone();
        let output_type = self
            .admission
            .lowered()
            .invokes
            .get(&occurrence.plan_op.raw())
            .map_or("string", |site| site.output_type);
        let (outcome, output, failure) = match reply {
            InvocationReply::Succeeded { output } => {
                let value = match output_type {
                    "int64" => Value::Int64(output.parse::<i64>().map_err(|_| {
                        CompositionError::new(
                            "output_type_mismatch",
                            format!("tool output {output:?} is not the declared int64 code"),
                        )
                    })?),
                    "bool" => Value::Bool(match output.as_str() {
                        "true" => true,
                        "false" => false,
                        _ => {
                            return Err(CompositionError::new(
                                "output_type_mismatch",
                                format!("tool output {output:?} is not the declared bool flag"),
                            ));
                        }
                    }),
                    "list" => Value::List(parse_string_list(&output)?),
                    _ => Value::String(output),
                };
                (TerminalOutcome::Succeeded, Some(value), None)
            }
            InvocationReply::Failed { failure } => (TerminalOutcome::Failed, None, failure),
        };
        self.recovered_receipt_pending.remove(&key);
        Ok(Some(candidate(
            &self.run_id,
            &format!("outcome/{}/{}", occurrence.key(), attempt),
            EventPayload::TaskAttemptOutcome {
                occurrence: occurrence.clone(),
                attempt,
                outcome,
                output,
                failure,
            },
        )))
    }

    /// Resolves the exact invocation request of one attempt from the sealed
    /// plan and the committed state. Used for the fresh dispatch path.
    fn resolve_attempt_request(
        &self,
        occurrence: &ComputationOccurrence,
        attempt: u32,
    ) -> Result<InvocationRequest, CompositionError> {
        let Some(site) = self
            .admission
            .lowered()
            .invokes
            .get(&occurrence.plan_op.raw())
            .cloned()
        else {
            return Err(CompositionError::new(
                "unknown_invoke",
                format!("occurrence {} is not a lowered invoke", occurrence.key()),
            ));
        };
        let inputs = resolve_inputs(self.store.state(), &site, occurrence, &self.admitted)?;
        Ok(InvocationRequest {
            occurrence: occurrence.key(),
            node_id: site.node_id.clone(),
            component: site.component.clone(),
            role: site.role,
            attempt,
            inputs,
        })
    }

    /// Updates one existing deferred observation or appends the final row once.
    /// Called by every path that finishes an attempt, including recovered Receipts.
    fn record_invocation_completion(
        &mut self,
        request: &InvocationRequest,
        reply: &InvocationReply,
    ) {
        let (outcome, failure, handler_output) = match reply {
            InvocationReply::Succeeded { output } => ("succeeded", None, Some(output.clone())),
            InvocationReply::Failed { failure } => ("failed", failure.clone(), None),
        };
        if let Some(row) = self
            .invocations
            .iter_mut()
            .find(|row| row.occurrence == request.occurrence && row.attempt == request.attempt)
        {
            row.outcome = outcome;
            row.failure = failure;
            row.handler_output = handler_output;
            row.inputs = request.inputs.clone();
            return;
        }
        self.invocations.push(InvocationObservation {
            node_id: request.node_id.clone(),
            component: request.component.clone(),
            role: request.role,
            attempt: request.attempt,
            occurrence: request.occurrence.clone(),
            outcome,
            failure,
            inputs: request.inputs.clone(),
            handler_output,
        });
    }

    /// Rebuilds the complete invocation evidence from committed Journal
    /// outcomes after takeover. This is read-only Reducer evidence, not a fresh
    /// Adapter log and never invokes the Handler.
    fn rebuild_invocation_observations(&mut self) -> Result<(), CompositionError> {
        let journal = self.store.journal().to_vec();
        for envelope in journal {
            let EventPayload::TaskAttemptOutcome {
                occurrence,
                attempt,
                outcome,
                output,
                failure,
            } = envelope.payload
            else {
                continue;
            };
            let request = self.resolve_attempt_request(&occurrence, attempt)?;
            let handler_output = output.as_ref().map(handler_output_text).transpose()?;
            self.invocations.push(InvocationObservation {
                node_id: request.node_id,
                component: request.component,
                role: request.role,
                attempt,
                occurrence: occurrence.key(),
                outcome: outcome.as_str(),
                failure,
                inputs: request.inputs,
                handler_output,
            });
        }
        Ok(())
    }

    /// Resolves the exact successful occurrence that produced a directly
    /// consumed value. The consumption-scoped walk is authoritative when it
    /// finds a binding. Otherwise a global candidate is admitted only when the
    /// static producer site, the exact value and the consumer's enclosing
    /// control scope select exactly one occurrence. When several iterations
    /// carry byte-identical values, the nearest enclosing scope wins only if
    /// it contains exactly one candidate; two candidates in that same scope
    /// stay an ambiguity and are refused. Recency is never the selector.
    fn scoped_direct_owner(
        &self,
        consumer: &ComputationOccurrence,
        slot: u32,
        expected_text: &str,
        producer_node_id: &str,
        producer_role: &str,
    ) -> Option<(ComputationOccurrence, Value)> {
        let state = self.store.state();
        if let Some(owner) = lookup_value_owner(state, consumer, slot) {
            return Some(owner);
        }
        let mut candidates: Vec<(ComputationOccurrence, Value)> = Vec::new();
        for (key, slots) in &state.values {
            let Some(candidate_value) = slots.get(&slot) else {
                continue;
            };
            let Ok(text) = string_value(candidate_value) else {
                continue;
            };
            if text != expected_text {
                continue;
            }
            let Some(instance) = state.instances.get(key) else {
                continue;
            };
            if instance.latched_forward_outcome != Some(TerminalOutcome::Succeeded) {
                continue;
            }
            let Some(site) = self
                .admission
                .lowered()
                .invokes
                .get(&instance.occurrence.plan_op.raw())
            else {
                continue;
            };
            if site.role != producer_role
                || site.node_id != producer_node_id
                || site.output_slot != slot
            {
                continue;
            }
            candidates.push((instance.occurrence.clone(), candidate_value.clone()));
        }
        match candidates.len() {
            0 => None,
            1 => candidates.pop(),
            _ => {
                let mut scope = state
                    .instances
                    .get(&consumer.key())
                    .and_then(|instance| instance.parent.clone());
                while let Some(ancestor) = scope {
                    let mut within = candidates
                        .iter()
                        .filter(|(candidate, _)| occurrence_within(state, candidate, &ancestor));
                    let first = within.next();
                    match (first, within.next()) {
                        (Some(candidate), None) => return Some(candidate.clone()),
                        (None, None) => {
                            scope = state
                                .instances
                                .get(&ancestor.key())
                                .and_then(|instance| instance.parent.clone());
                        }
                        _ => return None,
                    }
                }
                None
            }
        }
    }

    /// Proves only a direct, unprojected Model→Tool value consumption. Merge,
    /// copied/transformed values, fallback latest-slot lookup and multiple
    /// candidate producers all return None and cannot authorize shared tools.
    fn tool_origin_proof(
        &self,
        occurrence: &ComputationOccurrence,
        attempt: u32,
        request: &InvocationRequest,
    ) -> Result<Option<crate::invocation::ToolOriginProof>, CompositionError> {
        if request.role != "tool" {
            return Ok(None);
        }
        let Some(tool_site) = self
            .admission
            .lowered()
            .invokes
            .get(&occurrence.plan_op.raw())
        else {
            return Ok(None);
        };
        let Some((_, slot)) = tool_site.inputs.iter().find(|(port, _)| port == "in") else {
            return Ok(None);
        };
        if tool_site.projections.contains_key("in") {
            return Ok(None);
        }
        let producers = self
            .admission
            .lowered()
            .invokes
            .values()
            .filter(|site| site.role == "agent" && site.output_slot == *slot)
            .collect::<Vec<_>>();
        if producers.len() != 1 {
            return Ok(None);
        }
        let model_site = producers[0];
        let action = request.inputs.get("in").cloned().unwrap_or_default();
        if !action.starts_with("action=tool&") {
            return Ok(None);
        }
        let Some((owner, value)) =
            self.scoped_direct_owner(occurrence, *slot, &action, &model_site.node_id, "agent")
        else {
            return Ok(None);
        };
        let Some(owner_site) = self.admission.lowered().invokes.get(&owner.plan_op.raw()) else {
            return Ok(None);
        };
        if owner_site.node_id != model_site.node_id || owner_site.output_slot != *slot {
            return Ok(None);
        }
        if string_value(&value)? != action {
            return Ok(None);
        }
        let model_attempt = self
            .store
            .journal()
            .iter()
            .rev()
            .find_map(|envelope| match &envelope.payload {
                EventPayload::TaskAttemptOutcome {
                    occurrence: candidate,
                    attempt,
                    outcome: TerminalOutcome::Succeeded,
                    output: Some(Value::String(output)),
                    failure: None,
                } if candidate == &owner && output == &action => Some(*attempt),
                _ => None,
            });
        let Some(model_attempt) = model_attempt else {
            return Ok(None);
        };
        Ok(Some(crate::invocation::ToolOriginProof {
            run_id: self.run_id.clone(),
            model_occurrence: owner.key(),
            model_attempt,
            model_node_id: model_site.node_id.clone(),
            model_component: model_site.component.clone(),
            action_digest: crate::adapter::adapter_digest(&serde_json::json!(action)),
            tool_occurrence: occurrence.key(),
            tool_node_id: tool_site.node_id.clone(),
            tool_attempt: attempt,
            input_port: "in".to_owned(),
            input_slot: *slot,
        }))
    }

    /// Proves a direct, unprojected Tool→Model context consumption without
    /// requiring the ordinary observation port to repeat the model ToolCall.
    /// The completed tool Occurrence/Attempt and shared value slot join this
    /// request to the ObservationProvenance recorded at tool completion.
    fn observation_consumer_proof(
        &self,
        occurrence: &ComputationOccurrence,
        attempt: u32,
        request: &InvocationRequest,
    ) -> Result<Option<crate::invocation::ObservationConsumerProof>, CompositionError> {
        if request.role != "agent" {
            return Ok(None);
        }
        let Some(model_site) = self
            .admission
            .lowered()
            .invokes
            .get(&occurrence.plan_op.raw())
        else {
            return Ok(None);
        };
        let Some((_, slot)) = model_site.inputs.iter().find(|(port, _)| port == "context") else {
            return Ok(None);
        };
        if model_site.projections.contains_key("context") {
            return Ok(None);
        }
        let producers = self
            .admission
            .lowered()
            .invokes
            .values()
            .filter(|site| site.role == "tool" && site.output_slot == *slot)
            .collect::<Vec<_>>();
        if producers.len() != 1 {
            return Ok(None);
        }
        let tool_site = producers[0];
        let Some(context) = request.inputs.get("context") else {
            return Ok(None);
        };
        let Some(observation) = context.strip_prefix("obs=") else {
            return Ok(None);
        };
        if observation.is_empty() {
            return Ok(None);
        }
        let Some((owner, value)) =
            self.scoped_direct_owner(occurrence, *slot, context, &tool_site.node_id, "tool")
        else {
            return Ok(None);
        };
        let Some(owner_site) = self.admission.lowered().invokes.get(&owner.plan_op.raw()) else {
            return Ok(None);
        };
        if owner_site.role != "tool"
            || owner_site.node_id != tool_site.node_id
            || owner_site.output_slot != *slot
            || string_value(&value)? != *context
        {
            return Ok(None);
        }
        let attempts = self
            .store
            .journal()
            .iter()
            .filter_map(|envelope| match &envelope.payload {
                EventPayload::TaskAttemptOutcome {
                    occurrence: candidate,
                    attempt,
                    outcome: TerminalOutcome::Succeeded,
                    output: Some(Value::String(output)),
                    failure: None,
                } if candidate == &owner && output == context => Some(*attempt),
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        if attempts.len() != 1 {
            return Ok(None);
        }
        let tool_attempt = attempts.into_iter().next().expect("one tool attempt");
        Ok(Some(crate::invocation::ObservationConsumerProof {
            run_id: self.run_id.clone(),
            model_occurrence: occurrence.key(),
            model_attempt: attempt,
            model_node_id: model_site.node_id.clone(),
            model_component: model_site.component.clone(),
            tool_occurrence: owner.key(),
            tool_node_id: tool_site.node_id.clone(),
            tool_attempt,
            input_port: "context".to_owned(),
            input_slot: *slot,
            observation_digest: crate::adapter::adapter_digest(&serde_json::json!(observation)),
        }))
    }

    /// Rebuilds the invocation request of a previously dispatched attempt from
    /// the dispatch record. The inputs are the dispatch's own captured values,
    /// so a rebuild can never resolve different inputs for the same attempt.
    fn invocation_request(
        &self,
        occurrence: &ComputationOccurrence,
        attempt: u32,
        inputs: &BTreeMap<String, String>,
    ) -> Result<InvocationRequest, CompositionError> {
        let Some(site) = self
            .admission
            .lowered()
            .invokes
            .get(&occurrence.plan_op.raw())
            .cloned()
        else {
            return Err(CompositionError::new(
                "unknown_invoke",
                format!("occurrence {} is not a lowered invoke", occurrence.key()),
            ));
        };
        Ok(InvocationRequest {
            occurrence: occurrence.key(),
            node_id: site.node_id.clone(),
            component: site.component.clone(),
            role: site.role,
            attempt,
            inputs: inputs.clone(),
        })
    }

    /// A declared in-flight window expired with no delivered result. The
    /// transport's own disposition decides the canonical close: a guaranteed
    /// non-delivery closes as a cooperative cancellation through the existing
    /// outcome path; an unguaranteed one closes through the existing
    /// lost-attempt recovery contract, which stays Unknown until the run
    /// owner explicitly resolves the recovery. No retry is ever scheduled
    /// here on the driver's own initiative.
    fn timeout_pending_attempt(
        &mut self,
        occurrence: &ComputationOccurrence,
        attempt: u32,
        request: &InvocationRequest,
    ) -> ExternalSemanticCandidate {
        self.timeout_pending_attempt_at(occurrence, attempt, request, "logical_turn", None, None)
    }

    fn timeout_pending_attempt_at(
        &mut self,
        occurrence: &ComputationOccurrence,
        attempt: u32,
        request: &InvocationRequest,
        deadline_kind: &'static str,
        observed_at_ms: Option<u64>,
        deadline_ms: Option<u64>,
    ) -> ExternalSemanticCandidate {
        let key = (occurrence.key(), attempt);
        self.deferred.remove(&key);
        let disposition = self.handler.cancel_pending(request);
        let invocation_id = crate::adapter::invocation_key(&[
            occurrence.key().as_str(),
            request.node_id.as_str(),
            &attempt.to_string(),
        ]);
        self.invocation_closure
            .entry(invocation_id.clone())
            .or_insert(match disposition {
                CancelDisposition::Cancelled => "timeout_cancelled",
                CancelDisposition::Unknown | CancelDisposition::NotPending => "timeout_unknown",
            });
        self.time_decisions.push(TimeDecisionRecord {
            invocation_id,
            deadline_kind,
            observed_at_ms,
            deadline_ms,
            disposition: if disposition == CancelDisposition::Cancelled {
                "cancelled"
            } else {
                "unknown"
            },
        });
        let (observation_outcome, payload) = match disposition {
            CancelDisposition::Cancelled => (
                "timeout_cancelled",
                candidate(
                    &self.run_id,
                    &format!("outcome/{}/{}", occurrence.key(), attempt),
                    EventPayload::TaskAttemptOutcome {
                        occurrence: occurrence.clone(),
                        attempt,
                        outcome: TerminalOutcome::Cancelled,
                        output: None,
                        failure: None,
                    },
                ),
            ),
            CancelDisposition::Unknown | CancelDisposition::NotPending => (
                "timeout_unknown",
                candidate(
                    &self.run_id,
                    &format!("loss/{}/{}", occurrence.key(), attempt),
                    EventPayload::TaskAttemptLost {
                        occurrence: occurrence.clone(),
                        attempt,
                    },
                ),
            ),
        };
        self.invocations.push(InvocationObservation {
            node_id: request.node_id.clone(),
            component: request.component.clone(),
            role: request.role,
            attempt,
            occurrence: occurrence.key(),
            outcome: observation_outcome,
            failure: None,
            inputs: request.inputs.clone(),
            handler_output: None,
        });
        payload
    }

    /// Legacy explicit owner completion. It remains a ManualRecovery contract,
    /// never a transport claim; checked Studio calls additionally pin the
    /// request digest and Automatic transports reject this public source.
    pub fn deliver_completion(
        &mut self,
        invocation_id: &str,
        reply: InvocationReply,
    ) -> CompletionReceipt {
        let (digest, token) = self
            .deferred
            .iter()
            .find(|((occurrence, attempt), dispatch)| {
                crate::adapter::invocation_key(&[
                    occurrence.as_str(),
                    dispatch.node_id.as_str(),
                    &attempt.to_string(),
                ]) == invocation_id
            })
            .map(|(_, dispatch)| {
                (
                    dispatch.identity.request_digest.clone(),
                    completion_token(&self.run_id, invocation_id, &dispatch.identity),
                )
            })
            .unwrap_or_default();
        self.deliver_completion_checked(
            invocation_id,
            &digest,
            &token,
            reply,
            crate::invocation::OwnerCompletionSource::ManualRecovery,
        )
    }

    /// Explicit deterministic test injection. Only a Test transport accepts it.
    pub fn deliver_test_completion(
        &mut self,
        invocation_id: &str,
        request_digest: &str,
        claimed_token: &str,
        reply: InvocationReply,
    ) -> CompletionReceipt {
        self.deliver_completion_checked(
            invocation_id,
            request_digest,
            claimed_token,
            reply,
            crate::invocation::OwnerCompletionSource::DeterministicTest,
        )
    }

    /// Queues one source-labelled owner completion. The first payload and its
    /// digest are immutable: a duplicate or conflicting second payload cannot
    /// overwrite the inbox, the cached reply, or any committed fact.
    pub fn deliver_completion_checked(
        &mut self,
        invocation_id: &str,
        request_digest: &str,
        claimed_token: &str,
        reply: InvocationReply,
        source: crate::invocation::OwnerCompletionSource,
    ) -> CompletionReceipt {
        let claimed_digest = completion_digest(&reply);
        let pending = self
            .deferred
            .iter()
            .find(|((occurrence, attempt), dispatch)| {
                crate::adapter::invocation_key(&[
                    occurrence.as_str(),
                    dispatch.node_id.as_str(),
                    &attempt.to_string(),
                ]) == invocation_id
            })
            .map(|((occurrence, attempt), dispatch)| {
                ((occurrence.clone(), *attempt), dispatch.clone())
            });
        let Some((key, dispatch)) = pending else {
            let disposition = match self.invocation_closure.get(invocation_id) {
                Some(&"completed") => "already_completed",
                Some(&_) => "late_after_close",
                None => "unknown_invocation",
            };
            self.delivery_log.push(DeliveryRecord {
                run_id: self.run_id.clone(),
                invocation_id: invocation_id.to_owned(),
                disposition,
                outcome_shape: None,
                source: source.as_str(),
                request_digest: Some(request_digest.to_owned()),
                completion_digest: Some(claimed_digest),
                adapter_id: None,
                profile_digest: None,
                policy_digest: None,
                received_at_ms: None,
            });
            return CompletionReceipt::Refused { disposition };
        };
        if !self.handler.accepts_owner_source(source) {
            return self.refuse_delivery(
                invocation_id,
                &dispatch,
                &reply,
                source,
                "wrong_completion_source",
            );
        }
        if claimed_token != completion_token(&self.run_id, invocation_id, &dispatch.identity) {
            return self.refuse_delivery(
                invocation_id,
                &dispatch,
                &reply,
                source,
                "completion_token_mismatch",
            );
        }
        if request_digest != dispatch.identity.request_digest {
            return self.refuse_delivery(
                invocation_id,
                &dispatch,
                &reply,
                source,
                "request_digest_mismatch",
            );
        }
        if let Some(existing) = self.completion_inbox.get(&key) {
            let disposition = if existing.digest == claimed_digest {
                "duplicate_inbox"
            } else {
                "conflicting_completion"
            };
            return self.refuse_delivery(invocation_id, &dispatch, &reply, source, disposition);
        }
        let received_at_ms = self.clock.now_ms();
        let outcome_shape = reply_shape(&reply);
        let owned = OwnedCompletion {
            reply,
            identity: dispatch.identity.clone(),
            source: source.as_str(),
            received_at_ms,
            digest: claimed_digest.clone(),
        };
        self.completion_inbox.insert(key, owned);
        self.delivery_log.push(DeliveryRecord {
            run_id: self.run_id.clone(),
            invocation_id: invocation_id.to_owned(),
            disposition: "queued",
            outcome_shape: Some(outcome_shape),
            source: source.as_str(),
            received_at_ms: Some(received_at_ms),
            request_digest: Some(dispatch.identity.request_digest.clone()),
            completion_digest: Some(claimed_digest),
            adapter_id: Some(dispatch.identity.adapter_id.clone()),
            profile_digest: dispatch.identity.profile_digest.clone(),
            policy_digest: dispatch.identity.policy_digest.clone(),
        });
        CompletionReceipt::Queued
    }

    fn record_transport_delivery(
        &mut self,
        invocation_id: String,
        dispatch: &DeferredDispatch,
        reply: &InvocationReply,
        source: &'static str,
        disposition: &'static str,
        received_at_ms: u64,
    ) {
        self.delivery_log.push(DeliveryRecord {
            run_id: self.run_id.clone(),
            invocation_id,
            disposition,
            outcome_shape: Some(reply_shape(reply)),
            source,
            request_digest: Some(dispatch.identity.request_digest.clone()),
            completion_digest: Some(completion_digest(reply)),
            adapter_id: Some(dispatch.identity.adapter_id.clone()),
            profile_digest: dispatch.identity.profile_digest.clone(),
            policy_digest: dispatch.identity.policy_digest.clone(),
            received_at_ms: Some(received_at_ms),
        });
    }

    fn refuse_delivery(
        &mut self,
        invocation_id: &str,
        dispatch: &DeferredDispatch,
        reply: &InvocationReply,
        source: crate::invocation::OwnerCompletionSource,
        disposition: &'static str,
    ) -> CompletionReceipt {
        self.delivery_log.push(DeliveryRecord {
            run_id: self.run_id.clone(),
            invocation_id: invocation_id.to_owned(),
            disposition,
            outcome_shape: Some(reply_shape(reply)),
            source: source.as_str(),
            request_digest: Some(dispatch.identity.request_digest.clone()),
            completion_digest: Some(completion_digest(reply)),
            adapter_id: Some(dispatch.identity.adapter_id.clone()),
            profile_digest: dispatch.identity.profile_digest.clone(),
            policy_digest: dispatch.identity.policy_digest.clone(),
            received_at_ms: Some(self.clock.now_ms()),
        });
        CompletionReceipt::Refused { disposition }
    }

    /// Explicitly closes the mandatory recovery of one Unknown (lost) attempt.
    /// The run owner resolves recovery through this method only; the driver
    /// never schedules the retry on its own initiative, and the reducer's
    /// attempt budget still governs the follow-up attempt.
    ///
    /// Returns `false` when no occurrence of this run is in the recovery
    /// blocked state for that attempt, in which case nothing is admitted.
    ///
    /// # Errors
    /// [`CompositionError`] when the recovery fact is rejected.
    pub fn resolve_unknown_recovery(
        &mut self,
        world: &CompileWorld,
        occurrence_key: &str,
        attempt: u32,
    ) -> Result<bool, CompositionError> {
        self.resolve_unknown_recovery_inner(world, occurrence_key, attempt, None)
    }

    /// R32 recovery entry: persist the formal TaskAttemptLost boundary for an
    /// Unknown Started attempt before applying ManualRecoveryResolution.
    pub fn resolve_unknown_recovery_with_participant(
        &mut self,
        world: &CompileWorld,
        occurrence_key: &str,
        attempt: u32,
        participant: &mut dyn TurnCommitParticipant,
    ) -> Result<bool, CompositionError> {
        let needs_loss = self.store.state().instances.values().any(|instance| {
            instance.occurrence.key() == occurrence_key
                && matches!(
                    &instance.kind,
                    InstanceKind::Invoke(invocation)
                        if invocation.phase == InvocationPhase::Attempting
                            && invocation.attempts.iter().any(|(ordinal, phase)| {
                                *ordinal == attempt && *phase == AttemptPhase::Started
                            })
                )
        });
        if needs_loss {
            let occurrence = self
                .store
                .state()
                .instances
                .get(occurrence_key)
                .map(|instance| instance.occurrence.clone())
                .ok_or_else(|| {
                    CompositionError::new(
                        "r32_recovery_occurrence_missing",
                        "Unknown recovery occurrence is not present",
                    )
                })?;
            let fact = candidate(
                &self.run_id,
                &format!("loss/{occurrence_key}/{attempt}"),
                EventPayload::TaskAttemptLost {
                    occurrence,
                    attempt,
                },
            );
            self.admit_committed_fact_with(world, fact, Some(participant))?;
            self.turn_no += 1;
            self.cancel_state.recovery_hold = self.store.state().cancel_requested;
        }
        self.resolve_unknown_recovery_inner(world, occurrence_key, attempt, Some(participant))
    }

    fn resolve_unknown_recovery_inner(
        &mut self,
        world: &CompileWorld,
        occurrence_key: &str,
        attempt: u32,
        participant: Option<&mut dyn TurnCommitParticipant>,
    ) -> Result<bool, CompositionError> {
        let target = self
            .store
            .state()
            .instances
            .values()
            .find(|instance| {
                instance.occurrence.key() == occurrence_key
                    && matches!(
                        &instance.kind,
                        InstanceKind::Invoke(invocation)
                            if invocation.phase == InvocationPhase::RecoveryBlocked
                                && invocation.recovery_pending_attempt == Some(attempt)
                    )
            })
            .map(|instance| instance.occurrence.clone());
        let Some(occurrence) = target else {
            return Ok(false);
        };
        if let Some(site) = self
            .admission
            .lowered()
            .invokes
            .get(&occurrence.plan_op.raw())
        {
            if let Some(policy) = self.admission.invocation_policies().get(&site.node_id) {
                if !policy.retry.retry_unknown
                    || attempt.saturating_add(1) > policy.retry.max_attempts
                {
                    return Ok(false);
                }
            }
        }
        let fact = candidate(
            &self.run_id,
            &format!("recovery/{occurrence_key}/{attempt}"),
            EventPayload::ManualRecoveryResolution {
                occurrence,
                attempt,
                closed: true,
            },
        );
        self.admit_committed_fact_with(world, fact, participant)?;
        self.turn_no += 1;
        if self.cancel_state.recovery_hold {
            self.cancel_state.recovery_hold = false;
            self.cancel_state.external_pending = true;
        }
        Ok(true)
    }

    /// Pending deferred dispatches of this run, in dispatch order. Pending
    /// state is derived from the driver's own dispatch records.
    pub fn pending_effects(&self) -> Vec<PendingEffectView> {
        self.deferred
            .iter()
            .map(|((occurrence, attempt), dispatch)| {
                let invocation_id = crate::adapter::invocation_key(&[
                    occurrence.as_str(),
                    dispatch.node_id.as_str(),
                    &attempt.to_string(),
                ]);
                PendingEffectView {
                    completion_token: completion_token(
                        &self.run_id,
                        &invocation_id,
                        &dispatch.identity,
                    ),
                    invocation_id,
                    occurrence: occurrence.clone(),
                    node_id: dispatch.node_id.clone(),
                    component: dispatch.component.clone(),
                    attempt: *attempt,
                    dispatched_turn: dispatch.dispatched_turn,
                    deadline_turn: dispatch.deadline_turn,
                    request_digest: dispatch.identity.request_digest.clone(),
                    adapter_id: dispatch.identity.adapter_id.clone(),
                    implementation_digest: dispatch.identity.implementation_digest.clone(),
                    profile_digest: dispatch.identity.profile_digest.clone(),
                    policy_digest: dispatch.identity.policy_digest.clone(),
                    dispatched_at_ms: dispatch.dispatched_at_ms,
                    queue_deadline_ms: dispatch.phase_deadline_ms("queue"),
                    dispatch_deadline_ms: dispatch.phase_deadline_ms("dispatch"),
                    completion_deadline_ms: dispatch.phase_deadline_ms("completion"),
                    cancel_deadline_ms: dispatch.phase_deadline_ms("cancel"),
                    execution_started_at_ms: dispatch.execution_started_at_ms,
                    transport_completed_at_ms: dispatch.transport_completed_at_ms,
                }
            })
            .collect()
    }

    /// Every owner delivery classification observed so far, including
    /// refusals. This is evidence only; the canonical journal stays the only
    /// semantic truth.
    pub fn delivery_log(&self) -> &[DeliveryRecord] {
        &self.delivery_log
    }

    /// Whether the owning handler accepts one explicit owner completion
    /// source. Used by the repository to keep the legacy completion entry in
    /// its restricted Manual scope.
    pub fn handler_accepts(&self, source: crate::invocation::OwnerCompletionSource) -> bool {
        self.handler.accepts_owner_source(source)
    }

    /// Live timeout decisions. These rows are not journal events; replay uses
    /// the canonical facts admitted after these decisions.
    pub fn time_decisions(&self) -> &[TimeDecisionRecord] {
        &self.time_decisions
    }

    fn attribute_skill_turn(
        &mut self,
        turn_no: u64,
        before: &ReferenceSemanticState,
        after: &ReferenceSemanticState,
    ) {
        let lowered = self.admission.lowered().clone();
        if lowered.skill_constraints.is_empty() {
            return;
        }
        for scope in &lowered.skill_constraints {
            let changed_occurrences = after
                .instances
                .keys()
                .chain(before.instances.keys())
                .filter(|key| {
                    let instance = after
                        .instances
                        .get(*key)
                        .or_else(|| before.instances.get(*key))
                        .expect("a changed occurrence has a before or after state");
                    lowered
                        .computation_nodes
                        .get(&instance.occurrence.plan_op.raw())
                        .is_some_and(|node| scope.node_ids.contains(node))
                        && (before.instances.get(*key) != after.instances.get(*key)
                            || before.values.get(*key) != after.values.get(*key))
                })
                .cloned()
                .collect::<BTreeSet<_>>();
            if changed_occurrences.is_empty() {
                continue;
            }
            self.skill_turn_usage
                .entry(scope.instance_path.clone())
                .or_default()
                .insert(turn_no);
            for occurrence in changed_occurrences {
                self.skill_occurrence_turn_usage
                    .entry((scope.instance_path.clone(), occurrence))
                    .or_default()
                    .insert(turn_no);
            }
        }
    }

    /// Whether this driver still holds active deferred dispatches or worker
    /// leases needing cleanup/reclamation.
    #[must_use]
    pub fn has_active_deferred_dispatches(&self) -> bool {
        !self.deferred.is_empty() || self.handler.has_pending_dispatches()
    }

    /// Round31 CommitBlocked resource closure: conservatively collects any
    /// already-finished worker results and cancels still-running dispatches to
    /// release worker facility leases **without** advancing reducer state,
    /// publishing unauthorized turns, or triggering automatic retries.
    pub fn reclaim_pending_dispatches_conservatively(&mut self) -> Vec<CommitBlockedReclaimEntry> {
        // Drain-only host step: limit zero admits no new execution, but lets
        // already-finished Worker completions reach the conservative inbox or
        // be classified as orphans without losing facility ownership.
        let _ = self.handler.execute_due(0);
        let mut reclaimed = Vec::new();
        let keys: Vec<(String, u32)> = self.deferred.keys().cloned().collect();
        for key in keys {
            let Some(dispatch) = self.deferred.remove(&key) else {
                continue;
            };
            let (occurrence_key, attempt) = &key;
            let invocation_id = crate::adapter::invocation_key(&[
                occurrence_key.as_str(),
                dispatch.node_id.as_str(),
                &attempt.to_string(),
            ]);
            let request = self
                .store
                .state()
                .instances
                .get(occurrence_key)
                .and_then(|inst| {
                    self.invocation_request(&inst.occurrence, *attempt, &dispatch.inputs)
                        .ok()
                });
            let disposition = if let Some(request) = &request {
                // First check if the worker already finished and deposited a
                // completion in its inbox — polling drains the worker lease
                // cleanly without advancing reducer state!
                match self.handler.poll(request) {
                    PollOutcome::Delivered(reply) => {
                        let now = self.clock.now_ms();
                        self.record_transport_delivery(
                            invocation_id.clone(),
                            &dispatch,
                            &reply,
                            "commit_blocked_reclaim",
                            "commit_blocked_conservative_collected",
                            now,
                        );
                        "collected_late_conservative"
                    }
                    PollOutcome::StillPending => match self.handler.cancel_pending(request) {
                        CancelDisposition::Cancelled => "cancelled_before_result",
                        CancelDisposition::Unknown | CancelDisposition::NotPending => {
                            "unknown_side_effect_retained"
                        }
                    },
                }
            } else {
                "unknown_side_effect_retained"
            };
            self.completion_inbox.remove(&key);
            self.invocation_closure
                .entry(invocation_id.clone())
                .or_insert(disposition);
            reclaimed.push(CommitBlockedReclaimEntry {
                invocation_id,
                occurrence: occurrence_key.clone(),
                attempt: *attempt,
                disposition,
            });
        }
        reclaimed
    }

    /// Round31 CommitBlocked late-completion collector: validates the caller's
    /// identity/token/digest and records the late completion conservatively in
    /// the delivery log WITHOUT queuing it into the reducer inbox or
    /// triggering automatic retries.
    pub fn record_late_completion_in_commit_blocked(
        &mut self,
        invocation_id: &str,
        request_digest: &str,
        claimed_token: &str,
        reply: &InvocationReply,
        source: crate::invocation::OwnerCompletionSource,
    ) -> CompletionReceipt {
        let claimed_digest = completion_digest(reply);
        let pending = self
            .deferred
            .iter()
            .find(|((occurrence, attempt), dispatch)| {
                crate::adapter::invocation_key(&[
                    occurrence.as_str(),
                    dispatch.node_id.as_str(),
                    &attempt.to_string(),
                ]) == invocation_id
            })
            .map(|((occurrence, attempt), dispatch)| {
                ((occurrence.clone(), *attempt), dispatch.clone())
            });
        let Some((key, dispatch)) = pending else {
            let disposition = match self.invocation_closure.get(invocation_id) {
                Some(&"completed") => "already_completed",
                Some(&_) => "late_after_close",
                None => "unknown_invocation",
            };
            self.delivery_log.push(DeliveryRecord {
                run_id: self.run_id.clone(),
                invocation_id: invocation_id.to_owned(),
                disposition,
                outcome_shape: None,
                source: source.as_str(),
                request_digest: Some(request_digest.to_owned()),
                completion_digest: Some(claimed_digest),
                adapter_id: None,
                profile_digest: None,
                policy_digest: None,
                received_at_ms: None,
            });
            return CompletionReceipt::Refused { disposition };
        };
        if !self.handler.accepts_owner_source(source) {
            return self.refuse_delivery(
                invocation_id,
                &dispatch,
                reply,
                source,
                "wrong_completion_source",
            );
        }
        if claimed_token != completion_token(&self.run_id, invocation_id, &dispatch.identity) {
            return self.refuse_delivery(
                invocation_id,
                &dispatch,
                reply,
                source,
                "completion_token_mismatch",
            );
        }
        if request_digest != dispatch.identity.request_digest {
            return self.refuse_delivery(
                invocation_id,
                &dispatch,
                reply,
                source,
                "request_digest_mismatch",
            );
        }
        // Conservatively settle the pending dispatch without queuing for
        // reducer state publication or retry!
        self.deferred.remove(&key);
        self.completion_inbox.remove(&key);
        let received_at_ms = self.clock.now_ms();
        self.invocation_closure
            .entry(invocation_id.to_owned())
            .or_insert("commit_blocked_conservative_collected");
        self.record_transport_delivery(
            invocation_id.to_owned(),
            &dispatch,
            reply,
            source.as_str(),
            "commit_blocked_conservative_collected",
            received_at_ms,
        );
        CompletionReceipt::Refused {
            disposition: "commit_blocked_conservative_collected",
        }
    }

    fn admit_committed_fact_with(
        &mut self,
        world: &CompileWorld,
        fact: ExternalSemanticCandidate,
        participant: Option<&mut (dyn TurnCommitParticipant + '_)>,
    ) -> Result<(), CompositionError> {
        self.commit_candidate_pipeline(world, Some(fact), None, participant)
    }

    fn commit_and_checkpoint_with(
        &mut self,
        world: &CompileWorld,
        external_seq: Option<u64>,
        participant: Option<&mut (dyn TurnCommitParticipant + '_)>,
    ) -> Result<(), CompositionError> {
        self.commit_candidate_pipeline(world, None, external_seq, participant)
    }

    /// Unified Round31 atomic turn commit pipeline:
    /// 1. Clone `self.store` into an isolated `candidate` (live `self.store`
    ///    is NOT mutated during validation or disk commit!).
    /// 2. Admit optional external candidate fact on `candidate`.
    /// 3. Build verified proposal (`af_durability::build_verified_proposal`),
    ///    stage & install on `candidate`, and create boundary checkpoint on
    ///    `candidate`.
    /// 4. If a [`TurnCommitParticipant`] is attached, commit atomically to
    ///    disk BEFORE touching `self.store`. On refusal, `self.store` stays
    ///    byte-identical to the pre-turn state (zero projection advance, zero
    ///    uncommitted outbox commands).
    /// 5. If disk succeeded and a deterministic post-disk publish fault fires,
    ///    keep the committed disk fact intact and refuse memory publication
    ///    so the run enters reconstruction-blocked `CommitBlocked`.
    /// 6. Publish `candidate` into `self.store` via version CAS and attribute
    ///    skill turn usage.
    fn commit_candidate_pipeline(
        &mut self,
        world: &CompileWorld,
        external_fact: Option<ExternalSemanticCandidate>,
        explicit_external_seq: Option<u64>,
        participant: Option<&mut (dyn TurnCommitParticipant + '_)>,
    ) -> Result<(), CompositionError> {
        let plan = build_plan(world, &self.admission)?;
        let base_version = self.store.version();
        let before = self.store.state().clone();
        let mut candidate = self.store.clone();
        let external_seq = if let Some(fact) = external_fact {
            let order = candidate
                .offer_candidate(fact)
                .map_err(|error| CompositionError::new("ingress_rejected", error.to_string()))?;
            let seq = match candidate.admit_candidate(&self.fence, order) {
                Ok(AppendOutcome::Accepted { journal_seq, .. }) => journal_seq,
                Ok(AppendOutcome::Duplicate { journal_seq }) => {
                    return Err(CompositionError::new(
                        "duplicate_fact",
                        format!("fact duplicated at journal seq {journal_seq}"),
                    ));
                }
                Err(error) => {
                    return Err(CompositionError::new("admit_rejected", error.to_string()));
                }
            };
            Some(seq)
        } else {
            explicit_external_seq
        };
        let (proposal, _) =
            build_verified_proposal(&candidate, &plan, &self.fence, self.turn_no, external_seq)
                .map_err(|error| CompositionError::new("turn_rejected", error.to_string()))?;
        let staged = candidate
            .stage_turn_commit(&self.fence, proposal)
            .map_err(|error| CompositionError::new("commit_rejected", error.to_string()))?;
        let committed_turn = match candidate.install_turn_commit(staged) {
            Ok(TurnCommitOutcome::Committed(turn)) => *turn,
            Ok(TurnCommitOutcome::IdempotentDuplicate(record)) => {
                return Err(CompositionError::new(
                    "duplicate_turn",
                    format!("turn {:?} was already committed", record.turn),
                ));
            }
            Err(error) => {
                return Err(CompositionError::new("commit_rejected", error.to_string()));
            }
        };
        let checkpoint = if candidate.gate().open {
            Some(
                candidate
                    .create_checkpoint(
                        &self.fence,
                        self.pin.clone(),
                        CURRENT_CHECKPOINT_SCHEMA_VERSION,
                    )
                    .map_err(|error| {
                        CompositionError::new("checkpoint_rejected", error.to_string())
                    })?,
            )
        } else {
            None
        };
        let publication = candidate
            .seal_turn_publication(base_version, &self.fence, &committed_turn)
            .map_err(|error| CompositionError::new("publication_rejected", error.to_string()))?;
        if let Some(participant) = participant {
            let commit_view = CandidateTurnCommit {
                turn_no: self.turn_no,
                epoch: committed_turn.turn.epoch,
                state_version: candidate.version(),
                committed_turn: &committed_turn,
                candidate_store: &candidate,
                checkpoint: checkpoint.as_ref(),
                publication: &publication,
            };
            participant.commit_candidate_turn(&commit_view)?;
            if let Some(publish_fault) = participant.take_post_disk_publish_fault() {
                return Err(publish_fault);
            }
        }
        self.store.publish_staged(publication).map_err(|error| {
            CompositionError::new("disk_committed_memory_publish_failed", error.to_string())
        })?;
        let after = self.store.state().clone();
        self.attribute_skill_turn(self.turn_no, &before, &after);
        Ok(())
    }
}

impl<H> DriverState for RunDriver<H> {
    fn state(&self) -> &ReferenceSemanticState {
        self.store.state()
    }

    fn produced_slot(&self, slot: u32) -> Option<Value> {
        find_produced_slot(self.store.state(), slot)
    }

    fn admitted_input(&self, slot: u32) -> Option<&str> {
        self.admitted.get(&slot).map(String::as_str)
    }
}

fn build_plan<'a>(
    world: &'a CompileWorld,
    admission: &'a ExecutionAdmission,
) -> Result<ReferencePlanInput<'a, 'a>, CompositionError> {
    ReferencePlanInput::new(
        &admission.lowered().document,
        &world.schemas,
        ReferenceProfile {
            semantics_version: admission.semantics_version().to_owned(),
            max_task_attempts: admission.max_task_attempts(),
        },
    )
    .map_err(|error| CompositionError::new("plan_input_rejected", error.to_string()))
}

fn plan_pin(admission: &ExecutionAdmission) -> PlanPin {
    PlanPin {
        ir_digest_hex: admission.ir_digest_hex().to_owned(),
        semantics_version: admission.semantics_version().to_owned(),
        max_task_attempts: admission.max_task_attempts(),
    }
}

struct TailObservation {
    verified: bool,
    error: Option<String>,
    projection_hex: String,
    checked: u32,
    matched: u32,
    idempotent: bool,
}

fn observe_tail(
    store: &DurabilityStore,
    plan: &ReferencePlanInput<'_, '_>,
    pin: &PlanPin,
) -> TailObservation {
    let Ok(full) = full_replay(store, plan) else {
        return TailObservation {
            verified: false,
            error: Some("full replay failed before tail comparison".to_owned()),
            projection_hex: String::new(),
            checked: 0,
            matched: 0,
            idempotent: false,
        };
    };
    let full_projection = SemanticStateProjection::of(&full.state);
    let mut checked = 0_u32;
    let mut matched = 0_u32;
    let mut error = None;
    for index in 0..store.checkpoints().len() {
        checked += 1;
        match recovery::replay_checkpoint(store, plan, pin, index) {
            Ok(recovered) => {
                let projection = SemanticStateProjection::of(&recovered.state);
                if projection == full_projection {
                    matched += 1;
                } else if error.is_none() {
                    error = Some(format!(
                        "checkpoint {index} tail disagrees with full replay"
                    ));
                }
            }
            Err(failure) => {
                if error.is_none() {
                    error = Some(failure.to_string());
                }
            }
        }
    }
    let first = recovery::checkpoint_tail_replay(store, plan, pin);
    let second = recovery::checkpoint_tail_replay(store, plan, pin);
    let (idempotent, projection_hex) = match (first, second) {
        (Ok(left), Ok(right)) => {
            let left_projection = SemanticStateProjection::of(&left.state);
            let right_projection = SemanticStateProjection::of(&right.state);
            (
                left_projection == right_projection && left_projection == full_projection,
                hex_bytes(&left_projection.digest()),
            )
        }
        (Err(failure), _) | (_, Err(failure)) => {
            if error.is_none() {
                error = Some(failure.to_string());
            }
            (false, String::new())
        }
    };
    if checked == 0 && error.is_none() {
        error = Some("no checkpoint was recorded".to_owned());
    }
    TailObservation {
        verified: checked > 0 && matched == checked && error.is_none() && idempotent,
        error,
        projection_hex,
        checked,
        matched,
        idempotent,
    }
}

fn instance_observations(state: &ReferenceSemanticState) -> Vec<InstanceObservation> {
    let mut rows = state
        .instances
        .values()
        .map(|instance| InstanceObservation {
            key: instance.occurrence.key(),
            lifecycle: instance.lifecycle.as_str(),
            outcome: instance
                .latched_forward_outcome
                .map(TerminalOutcome::as_str),
        })
        .collect::<Vec<_>>();
    rows.sort_by(|left, right| left.key.cmp(&right.key));
    rows
}

/// The retry backoff timer the reducer is waiting on, if one is armed and
/// its fire fact is not already in the journal.
fn armed_retry_timer(store: &DurabilityStore) -> Option<String> {
    let mut slots = Vec::new();
    for entry in store.outbox().entries.values() {
        if let CommandPayload::ScheduleTimer { timer_slot } = &entry.payload {
            slots.push(timer_slot.clone());
        }
    }
    slots.sort();
    slots.dedup();
    slots.into_iter().find(|slot| {
        let waiting = store.state().instances.values().any(|instance| {
            let InstanceKind::Retry(retry) = &instance.kind else {
                return false;
            };
            let suffix = format!("/retry-timer.{}", retry.occurrences_started);
            retry.awaiting_timer && slot.ends_with(&suffix)
        });
        waiting && !timer_already_fired(store, slot)
    })
}

fn timer_already_fired(store: &DurabilityStore, slot: &str) -> bool {
    store.journal().iter().any(|envelope| {
        matches!(
            &envelope.payload,
            EventPayload::TimerFired { timer_slot } if timer_slot == slot
        )
    })
}

fn progress_token(store: &DurabilityStore) -> (usize, usize, u64) {
    (
        store.outbox().entries.len(),
        store.state().instances.len(),
        store.state().processed_journal_seq,
    )
}

fn resolve_inputs(
    state: &ReferenceSemanticState,
    site: &InvokeSite,
    occurrence: &ComputationOccurrence,
    admitted: &BTreeMap<u32, String>,
) -> Result<BTreeMap<String, String>, CompositionError> {
    let mut inputs = BTreeMap::new();
    for (port, slot) in &site.inputs {
        let value = if let Some(bound) = state.lookup_value(occurrence, *slot) {
            string_value(&bound)?
        } else if let Some(bound) = find_produced_slot(state, *slot) {
            string_value(&bound)?
        } else if let Some(admitted) = admitted.get(slot) {
            admitted.clone()
        } else {
            return Err(CompositionError::new(
                "unbound_input",
                format!(
                    "node {} port {port} slot {slot} is not bound in the reducer state",
                    site.node_id
                ),
            ));
        };
        let value = if let Some(projection) = site.projections.get(port) {
            crate::structured::project_admitted_string(
                &value,
                projection.field.as_deref(),
                projection.index,
            )?
        } else {
            value
        };
        inputs.insert(port.clone(), value);
    }
    Ok(inputs)
}

fn lookup_value_owner(
    state: &ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    slot: u32,
) -> Option<(ComputationOccurrence, Value)> {
    let mut current = Some(occurrence.clone());
    while let Some(occurrence) = current {
        if let Some(value) = state
            .values
            .get(&occurrence.key())
            .and_then(|slots| slots.get(&slot))
        {
            return state
                .instances
                .get(&occurrence.key())
                .filter(|instance| {
                    instance.latched_forward_outcome == Some(TerminalOutcome::Succeeded)
                })
                .map(|_| (occurrence.clone(), value.clone()));
        }
        current = state
            .instances
            .get(&occurrence.key())
            .and_then(|instance| instance.parent.clone());
    }
    None
}

/// Whether `candidate` is the same occurrence as `ancestor` or descends from
/// it through the committed control tree.
fn occurrence_within(
    state: &ReferenceSemanticState,
    candidate: &ComputationOccurrence,
    ancestor: &ComputationOccurrence,
) -> bool {
    let mut current = Some(candidate.clone());
    while let Some(occurrence) = current {
        if occurrence == *ancestor {
            return true;
        }
        current = state
            .instances
            .get(&occurrence.key())
            .and_then(|instance| instance.parent.clone());
    }
    false
}

fn find_produced_slot(state: &ReferenceSemanticState, slot: u32) -> Option<Value> {
    let mut found = None;
    let mut best = 0_u64;
    for (key, slots) in &state.values {
        let Some(value) = slots.get(&slot) else {
            continue;
        };
        let created = state
            .instances
            .get(key)
            .map_or(0, |instance| instance.created_seq);
        let succeeded = state.instances.get(key).is_some_and(|instance| {
            instance.latched_forward_outcome == Some(TerminalOutcome::Succeeded)
        });
        if succeeded && created >= best {
            best = created;
            found = Some(value.clone());
        }
    }
    found
}

fn parse_string_list(output: &str) -> Result<Vec<Value>, CompositionError> {
    if output.is_empty() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for part in output.split(',') {
        if part.is_empty() || part.chars().any(char::is_whitespace) {
            return Err(CompositionError::new(
                "output_type_mismatch",
                format!("tool output {output:?} is not a comma-separated string list"),
            ));
        }
        items.push(Value::String(part.to_owned()));
    }
    Ok(items)
}

fn handler_output_text(value: &Value) -> Result<String, CompositionError> {
    if let Value::List(items) = value {
        return items
            .iter()
            .map(string_value)
            .collect::<Result<Vec<_>, _>>()
            .map(|items| items.join(","));
    }
    string_value(value)
}

fn string_value(value: &Value) -> Result<String, CompositionError> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Bool(value) => Ok(if *value { "true" } else { "false" }.to_owned()),
        Value::Int64(value) => Ok(value.to_string()),
        _ => Err(CompositionError::new(
            "non_scalar_input",
            "composition handler inputs are string, bool, or int64 scalars",
        )),
    }
}

fn workflow_results(
    plan: &ReferencePlanInput<'_, '_>,
    live: &ReferenceSemanticState,
    replay: Option<&ReferenceSemanticState>,
) -> Vec<WorkflowResult> {
    let root = ComputationOccurrence::root(plan.document.root);
    plan.document
        .workflow_outputs
        .iter()
        .map(|output| {
            let (value, error) = evaluated_string(plan, live, &root, output.expression.raw());
            let replay_value = replay
                .and_then(|state| evaluated_string(plan, state, &root, output.expression.raw()).0);
            WorkflowResult {
                name: output.name.clone(),
                value,
                error,
                replay_value,
            }
        })
        .collect()
}

fn evaluated_string(
    plan: &ReferencePlanInput<'_, '_>,
    state: &ReferenceSemanticState,
    root: &ComputationOccurrence,
    expression: u32,
) -> (Option<String>, Option<String>) {
    let expression = af_semantic::ExpressionId::from_raw(expression);
    match eval::evaluate(plan, state, root, expression) {
        Ok(value) => match string_value(&value) {
            Ok(text) => (Some(text), None),
            Err(error) => (None, Some(error.to_string())),
        },
        Err(error) => (None, Some(error.to_string())),
    }
}

fn bound_outputs(state: &ReferenceSemanticState, lowered: &LoweredWorkflow) -> Vec<BoundOutput> {
    let mut outputs = Vec::new();
    let mut seen = BTreeSet::new();
    for (computation, site) in &lowered.invokes {
        for (key, slots) in &state.values {
            let Some(instance) = state.instances.get(key) else {
                continue;
            };
            if instance.occurrence.plan_op.raw() != *computation {
                continue;
            }
            let Some(Value::String(text)) = slots.get(&site.output_slot) else {
                continue;
            };
            if !seen.insert((key.clone(), site.output_slot)) {
                continue;
            }
            outputs.push(BoundOutput {
                node_id: site.node_id.clone(),
                occurrence: key.clone(),
                slot: site.output_slot,
                value: text.clone(),
            });
        }
    }
    outputs.sort_by(|left, right| {
        (&left.node_id, &left.occurrence).cmp(&(&right.node_id, &right.occurrence))
    });
    outputs
}

fn candidate(run_id: &str, key: &str, payload: EventPayload) -> ExternalSemanticCandidate {
    ExternalSemanticCandidate {
        run_id: run_id.to_owned(),
        source: "platform".to_owned(),
        target: String::new(),
        execution_epoch: ExecutionEpoch(0),
        event_key: key.to_owned(),
        payload,
        dedupe: DedupeInput(format!("dedupe/{key}")),
    }
}

fn completion_token(run_id: &str, invocation_id: &str, identity: &CompletionIdentity) -> String {
    crate::adapter::invocation_key(&[
        run_id,
        invocation_id,
        &identity.request_digest,
        &identity.adapter_id,
        &identity.implementation_digest,
        identity.profile_digest.as_deref().unwrap_or(""),
        identity.policy_digest.as_deref().unwrap_or(""),
    ])
}

fn invocation_id_for(
    occurrence: &ComputationOccurrence,
    request: &InvocationRequest,
    attempt: u32,
) -> String {
    crate::adapter::invocation_key(&[
        occurrence.key().as_str(),
        request.node_id.as_str(),
        &attempt.to_string(),
    ])
}

/// Phased real-time expiry. Only the deadline of the phase the attempt is
/// actually in can fire: a boundary of an already exited phase never takes
/// effect again — except a dispatch-window violation the host stamps prove
/// happened during the execution phase itself. Competing events linearize by
/// phase order — a result that arrives inside its window always wins over an
/// earlier phase boundary.
fn expired_monotonic(dispatch: &DeferredDispatch, at_ms: u64) -> Option<(&'static str, u64)> {
    if dispatch.transport_completed_at_ms.is_some() {
        // A provable dispatch-window violation during execution outranks the
        // pickup: the host stamps show the invocation demonstrably ran past
        // its window before it completed. The close stays Unknown — the
        // window was violated, so the result is evidence, not canonical
        // success, and no Timeout classification claims the provider stopped.
        if let (Some(started), Some(completed)) = (
            dispatch.execution_started_at_ms,
            dispatch.transport_completed_at_ms,
        ) && let Some(window) = dispatch.dispatch_window_ms
            && completed >= started.saturating_add(window)
        {
            return Some(("dispatch", started.saturating_add(window)));
        }
        return dispatch
            .phase_deadline_ms("completion")
            .filter(|deadline| at_ms >= *deadline)
            .map(|deadline| ("completion", deadline));
    }
    if dispatch.execution_started_at_ms.is_some() {
        return dispatch
            .phase_deadline_ms("dispatch")
            .filter(|deadline| at_ms >= *deadline)
            .map(|deadline| ("dispatch", deadline));
    }
    dispatch
        .phase_deadline_ms("queue")
        .filter(|deadline| at_ms >= *deadline)
        .map(|deadline| ("queue", deadline))
}

fn reply_shape(reply: &InvocationReply) -> &'static str {
    match reply {
        InvocationReply::Succeeded { .. } => "succeeded",
        InvocationReply::Failed { .. } => "failed",
    }
}

fn completion_digest(reply: &InvocationReply) -> String {
    let value = match reply {
        InvocationReply::Succeeded { output } => serde_json::json!({
            "shape": "succeeded",
            "output": output,
        }),
        InvocationReply::Failed { failure } => serde_json::json!({
            "shape": "failed",
            "failure": failure,
        }),
    };
    crate::adapter::adapter_digest(&value)
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[usize::from(byte >> 4)] as char);
        encoded.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    encoded
}
