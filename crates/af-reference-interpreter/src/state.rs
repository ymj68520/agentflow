//! The reference semantic state: occurrence identity, computation lifecycle,
//! per-opcode instance state, the accepted-event fixture model and the
//! closed decision/command vocabularies.
//!
//! Everything here is a **reference/test-only internal representation**
//! (SPEC task §4.1/§5): no field of these types is a frozen durable wire
//! format, nothing here is serialized as an ABI, and the payload shapes are
//! the minimum the frozen control semantics consume. `JournalEventEnvelope`
//! field-level AFIDL is not materialized, so [`ReferenceEvent`] models only
//! already-canonical-accepted facts with `event_key`, `journal_seq` and
//! `event_type` kept strictly separate (v6 §24.5).

use af_core::Value;
use af_core::identity::{IdentityCategory, RuntimeOccurrence};
use af_ir::ComputationId;
use af_spec::opcodes::{DECISION_EVENT_MAP, INTERNAL_DECISIONS, RUNTIME_COMMANDS};

// ---------------------------------------------------------------------------
// Occurrence identity (v6 §24.7)
// ---------------------------------------------------------------------------

/// The opaque per-Run context the tests provide. No run/epoch id bytes are
/// derived here: the exact ID derivation algorithm is not frozen, so this
/// crate implements type boundaries and uniqueness only (SPEC task §5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunContext {
    pub run_id: String,
    pub execution_epoch: u32,
}

/// One deterministic ordinal segment of an [`OccurrencePath`]. The frozen
/// expansion orders (v6 §22.8) are the only permitted dimensions:
/// canonical branch ordinal (SELECT/PARALLEL/RACE), loop iteration index
/// (FOREACH/WHILE) and retry occurrence ordinal (RETRY). No UUID, no
/// timestamp, no worker identity (v6 §24.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OccurrenceStep {
    Branch(u32),
    Iteration(u64),
    Occurrence(u32),
}

impl OccurrenceStep {
    /// The stable path token for this step (`branch.N` / `iter.N` / `occ.N`).
    #[must_use]
    pub fn token(self) -> String {
        match self {
            Self::Branch(no) => format!("branch.{no}"),
            Self::Iteration(no) => format!("iter.{no}"),
            Self::Occurrence(no) => format!("occ.{no}"),
        }
    }
}

/// The structured-control path from the plan root to one runtime occurrence.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct OccurrencePath(Vec<OccurrenceStep>);

impl OccurrencePath {
    #[must_use]
    pub const fn root() -> Self {
        Self(Vec::new())
    }

    #[must_use]
    pub fn child(&self, step: OccurrenceStep) -> Self {
        let mut steps = self.0.clone();
        steps.push(step);
        Self(steps)
    }

    #[must_use]
    pub fn steps(&self) -> &[OccurrenceStep] {
        &self.0
    }

    /// The deterministic canonical key of this path (path tokens joined by
    /// `/`). Ordering over these keys is the reference iteration order.
    #[must_use]
    pub fn key(&self) -> String {
        self.0
            .iter()
            .map(|step| step.token())
            .collect::<Vec<_>>()
            .join("/")
    }
}

/// One runtime occurrence of a plan computation:
/// `RunId + ExecutionEpoch + PlanOpId + OccurrencePath` (v6 §24.7), with the
/// run/epoch carried by the enclosing state's [`RunContext`]. This is a
/// Runtime Occurrence identity — never a Stable Logical or Content Digest
/// coordinate (P1 classification, v6 §22.3).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ComputationOccurrence {
    pub plan_op: ComputationId,
    pub path: OccurrencePath,
}

impl ComputationOccurrence {
    #[must_use]
    pub fn root(plan_op: ComputationId) -> Self {
        Self {
            plan_op,
            path: OccurrencePath::root(),
        }
    }

    /// Extends the path while keeping this occurrence's plan op — for
    /// derived local coordinates only. A control-tree child occurrence must
    /// be built with [`ComputationOccurrence::child_of`] so its `plan_op` is
    /// the child computation, not the parent's.
    #[must_use]
    pub fn child(&self, step: OccurrenceStep) -> Self {
        Self {
            plan_op: self.plan_op,
            path: self.path.child(step),
        }
    }

    /// A control-tree child occurrence: the child plan op plus the extended
    /// path. This is the only correct way to create a child instance.
    #[must_use]
    pub fn child_of(&self, plan_op: af_ir::ComputationId, step: OccurrenceStep) -> Self {
        Self {
            plan_op,
            path: self.path.child(step),
        }
    }

    /// The deterministic canonical key (run/epoch are fixed per state and
    /// are not repeated into every key).
    #[must_use]
    pub fn key(&self) -> String {
        format!("op{}:{}", self.plan_op.raw(), self.path.key())
    }
}

impl IdentityCategory for ComputationOccurrence {
    type Category = RuntimeOccurrence;
}

/// Compile-time pin: the occurrence identity classifies as RuntimeOccurrence
/// and never as any other category.
#[test]
fn occurrence_identity_is_runtime_occurrence() {
    use af_core::identity::category_name;
    let occurrence = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
    assert_eq!(
        category_name::<ComputationOccurrence>(),
        "runtime-occurrence"
    );
    assert_eq!(occurrence.key(), "op1:");
}

// ---------------------------------------------------------------------------
// Computation lifecycle (v6 §24.7)
// ---------------------------------------------------------------------------

/// The frozen three-phase computation lifecycle. `Completing` means the
/// forward outcome is already determined while owned children, cancellation
/// or recovery are still open — the latched outcome is NOT lifecycle
/// terminal (v6 §24.21 shared rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecyclePhase {
    Active,
    Completing,
    Terminal,
}

impl LifecyclePhase {
    /// Stable token (`active` / `completing` / `terminal`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Completing => "completing",
            Self::Terminal => "terminal",
        }
    }
}

/// The closed reference terminal-outcome set. `TimedOut` is the explicit
/// condition produced by a TIMEOUT timer win (v6 §22.4); parent cancellation
/// is `Cancelled` and is never an ordinary failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalOutcome {
    Succeeded,
    Failed,
    Cancelled,
    TimedOut,
}

impl TerminalOutcome {
    /// Stable token (`succeeded` / `failed` / `cancelled` / `timed_out`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::TimedOut => "timed_out",
        }
    }
}

// ---------------------------------------------------------------------------
// Per-opcode instance state
// ---------------------------------------------------------------------------

/// Invocation phase, frozen at v6 §24.9.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvocationPhase {
    Preparing,
    WaitingObligations,
    Ready,
    Attempting,
    RetryWait,
    RecoveryBlocked,
    Terminal,
}

/// Durable attempt phase, frozen at v6 §24.9.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptPhase {
    ScheduleRequested,
    Started,
    CancelRequested,
    Terminal,
}

/// Child-execution phase, frozen at v6 §24.9. Only the
/// `ChildExecutionStarted` journal fact enters `Started`; a command ACK is
/// not representable here at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildPhase {
    StartRequested,
    Started,
    CancelRequested,
    Terminal,
}

/// Effect receipt states the reference semantics distinguish (v6 §22.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectReceiptState {
    Applied,
    NotApplied,
    PartiallyApplied,
    StillUnknown,
}

impl EffectReceiptState {
    /// Stable token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::NotApplied => "not_applied",
            Self::PartiallyApplied => "partially_applied",
            Self::StillUnknown => "still_unknown",
        }
    }
}

/// The per-opcode extra state of one occurrence, exactly one variant per
/// frozen opcode (`ComputationOpState` ↔ plan opcode, v6 §24.8).
#[derive(Debug, Clone, PartialEq)]
pub enum InstanceKind {
    Invoke(InvocationState),
    Await(AwaitState),
    CallSubflow(CallSubflowState),
    Sequence(SequenceState),
    Select(SelectState),
    Parallel(ParallelState),
    Race(RaceState),
    Iterate(IterateState),
    Retry(RetryState),
    Timeout(TimeoutState),
    Handle(HandleState),
    Scope,
    CompensationScope(CompensationState),
}

#[derive(Debug, Clone, PartialEq)]
pub struct InvocationState {
    pub phase: InvocationPhase,
    /// Attempt ordinals are contiguous `1..n` (v6 §24.9).
    pub attempts: Vec<(u32, AttemptPhase)>,
    pub preparation_requested: bool,
    /// Recoveries that have been closed for lost attempts (reference model:
    /// closed by a `ManualRecoveryResolution` fact).
    pub recovery_closed_through: u32,
    /// The lost attempt whose mandatory recovery is still open (v6 §24.12).
    pub recovery_pending_attempt: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AwaitState {
    /// A durable WaitState exists only while armed (v6 §24.9).
    pub armed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CallSubflowState {
    pub phase: ChildPhase,
    /// The child run identity, recorded only from `ChildExecutionStarted`.
    pub child_run: Option<String>,
    /// The command slot key this occurrence started its child under.
    pub requested_slot: String,
    /// Whether this occurrence already emitted its StartChildExecution
    /// intent (one command per start, v6 §24.10).
    pub start_requested: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SequenceState {
    /// Index into the plan body's children of the next child to start.
    pub next_child: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SelectState {
    /// The chosen case ordinal, latched from the decision.
    pub chosen: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParallelState {
    /// Branch ordinals already started (canonical order).
    pub started: Vec<u32>,
    /// Fail-fast latch: first canonical non-success is the primary cause.
    pub fail_fast_latched: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RaceState {
    /// The unique winner branch ordinal, decided by canonical Journal order.
    pub winner: Option<u32>,
    pub cancellation_requested: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IterateState {
    /// FOREACH source snapshot, materialized exactly once (v6 §24.21).
    pub source_snapshot: Option<Value>,
    /// Next FOREACH index to start (ascending).
    pub next_index: u64,
    /// WHILE guard decisions already made, in order.
    pub guard_history: Vec<(u64, bool)>,
    /// Active body iteration indexes (FOREACH and WHILE).
    pub active: Vec<u64>,
    /// Iteration indexes whose body output has already been applied to carry.
    /// Retirement is once, in ascending index order, not string-key order.
    pub retired: Vec<u64>,
    /// First canonical body failure (fail-fast: no new iterations start).
    pub failure_latched: Option<TerminalOutcome>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RetryState {
    /// Occurrences started so far (`1 + len(delays)` is the budget).
    pub occurrences_started: u32,
    /// Whether the next occurrence waits for its backoff timer.
    pub awaiting_timer: bool,
    /// Whether the retry decision for the current failed occurrence was
    /// already computed (each occurrence decides once, v6 §24.21).
    pub decision_made: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimeoutState {
    /// The `CommandSlotKey` of the armed timer.
    pub timer_slot: String,
    /// Winner, once latched from canonical Journal order, is immutable.
    pub timer_won: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HandleState {
    /// The matched clause ordinal, if a clause matched.
    pub matched: Option<u32>,
    /// The handler occurrence whose outcome defines the forward outcome.
    pub handler_occurrence: Option<ComputationOccurrence>,
}

/// Compensation phase (reference form of the frozen lifecycle, v6 §22.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompensationPhase {
    Forward,
    StoppingForward,
    Compensating,
    RecoveryBlocked,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompensationEntry {
    /// The forward effect-commit journal_seq this entry reverses.
    pub commit_seq: u64,
    pub effect_id: String,
    /// Whether the original effect still needs reconciliation first.
    pub needs_reconciliation: bool,
    /// Whether the compensation receipt has closed this entry.
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompensationState {
    pub phase: CompensationPhase,
    pub ledger: Vec<CompensationEntry>,
    /// The preserved original forward outcome (never rewritten).
    pub forward_outcome: Option<TerminalOutcome>,
}

// ---------------------------------------------------------------------------
// Whole-run state
// ---------------------------------------------------------------------------

/// One accepted canonical fact in the reference input model. `event_key`
/// (semantic uniqueness), `journal_seq` (canonical per-Run order) and
/// `event_type` are separate fields; the fixture never carries a physical
/// arrival time (SPEC task §9.1). Only already-accepted facts are input —
/// candidates are not expressible.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceEvent {
    pub event_key: String,
    pub journal_seq: u64,
    pub event_type: &'static str,
    pub payload: EventPayload,
}

/// The internal typed event payload set: exactly the frozen 22-event family
/// member names, with the minimum fields the frozen control semantics
/// consume. Decision events double as recorded decisions for replay
/// verification (v6 §24.6).
#[derive(Debug, Clone, PartialEq)]
pub enum EventPayload {
    RunStarted,
    RunPauseRequested,
    RunResumeRequested,
    RunCancelRequested,
    MigrationApplied,
    InvocationPreparationOutcome {
        occurrence: ComputationOccurrence,
        ready: bool,
    },
    TaskAttemptStarted {
        occurrence: ComputationOccurrence,
        attempt: u32,
    },
    TaskAttemptOutcome {
        occurrence: ComputationOccurrence,
        attempt: u32,
        outcome: TerminalOutcome,
        output: Option<Value>,
        /// The pinned failure schema identity (`<spec>/<type>`) when the
        /// outcome is a failure (reference form; the frozen TaskAttemptOutcome
        /// value set is an open sheet field).
        failure: Option<String>,
    },
    TaskAttemptLost {
        occurrence: ComputationOccurrence,
        attempt: u32,
    },
    EffectReceiptRecorded {
        effect_id: String,
        state: EffectReceiptState,
        /// `Some(seq)` marks a compensation-purpose receipt reversing the
        /// forward commit at that journal_seq.
        compensation_for_seq: Option<u64>,
    },
    EffectReconciliationResolved {
        effect_id: String,
        state: EffectReceiptState,
    },
    SignalAccepted {
        correlation: Value,
    },
    TimerFired {
        timer_slot: String,
    },
    ObligationResolved {
        obligation_id: String,
        satisfied: bool,
    },
    ChildStarted {
        child_run: String,
    },
    ChildTerminal {
        child_run: String,
        outcome: TerminalOutcome,
        output: Option<Value>,
    },
    SelectCaseChosen {
        occurrence: ComputationOccurrence,
        ordinal: u32,
    },
    RaceWinnerChosen {
        occurrence: ComputationOccurrence,
        branch: u32,
    },
    IterationGuardDecision {
        occurrence: ComputationOccurrence,
        iteration: u64,
        proceed: bool,
    },
    RetryDecision {
        occurrence: ComputationOccurrence,
        proceed: bool,
    },
    AttemptRetryDecision {
        occurrence: ComputationOccurrence,
        attempt: u32,
        proceed: bool,
    },
    ManualRecoveryResolution {
        occurrence: ComputationOccurrence,
        attempt: u32,
        closed: bool,
    },
}

impl EventPayload {
    /// The frozen event-family name for this payload (v6 §22.5 family).
    #[must_use]
    pub fn event_type(&self) -> &'static str {
        match self {
            Self::RunStarted => "RunStarted",
            Self::RunPauseRequested => "RunPauseRequested",
            Self::RunResumeRequested => "RunResumeRequested",
            Self::RunCancelRequested => "RunCancelRequested",
            Self::MigrationApplied => "MigrationApplied",
            Self::InvocationPreparationOutcome { .. } => "InvocationPreparationOutcome",
            Self::TaskAttemptStarted { .. } => "TaskAttemptStarted",
            Self::TaskAttemptOutcome { .. } => "TaskAttemptOutcome",
            Self::TaskAttemptLost { .. } => "TaskAttemptLost",
            Self::EffectReceiptRecorded { .. } => "EffectReceiptRecorded",
            Self::EffectReconciliationResolved { .. } => "EffectReconciliationResolved",
            Self::SignalAccepted { .. } => "SignalAccepted",
            Self::TimerFired { .. } => "TimerFired",
            Self::ObligationResolved { .. } => "ObligationResolved",
            Self::ChildStarted { .. } => "ChildStarted",
            Self::ChildTerminal { .. } => "ChildTerminal",
            Self::SelectCaseChosen { .. } => "SelectCaseChosen",
            Self::RaceWinnerChosen { .. } => "RaceWinnerChosen",
            Self::IterationGuardDecision { .. } => "IterationGuardDecision",
            Self::RetryDecision { .. } => "RetryDecision",
            Self::AttemptRetryDecision { .. } => "AttemptRetryDecision",
            Self::ManualRecoveryResolution { .. } => "ManualRecoveryResolution",
        }
    }

    /// Whether this payload is one of the five internal decisions.
    #[must_use]
    pub const fn is_internal_decision(&self) -> bool {
        matches!(
            self,
            Self::SelectCaseChosen { .. }
                | Self::RaceWinnerChosen { .. }
                | Self::IterationGuardDecision { .. }
                | Self::RetryDecision { .. }
                | Self::AttemptRetryDecision { .. }
        )
    }
}

/// One early signal in the per-Run mailbox, ordered by journal_seq (v6
/// §24.9). Consumption is single-shot.
#[derive(Debug, Clone, PartialEq)]
pub struct MailboxSignal {
    pub event_key: String,
    pub journal_seq: u64,
    pub correlation: Value,
    pub consumed: bool,
}

/// One effect ledger entry (reference form; only APPLIED-family states the
/// frozen compensation semantics consume).
#[derive(Debug, Clone, PartialEq)]
pub struct EffectLedgerEntry {
    pub commit_seq: u64,
    pub effect_id: String,
    pub state: EffectReceiptState,
    /// Forward-ledger effects only; compensation receipts close entries and
    /// are never added here (v6 §22.10).
    pub compensation_closed: bool,
}

/// The reference `SemanticExecutionState`: exactly the continuation state
/// the frozen semantics require (v6 §22.7 canonical list). It contains no
/// worker objects, leases, queue positions, quotas, credentials, ACKs,
/// logs, threads, futures or network handles — the type system admits none.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceSemanticState {
    pub run: RunContext,
    /// Last accepted journal_seq (`head`); `head - processed ∈ {0,1}` (v6 §24.6).
    pub journal_head_seq: u64,
    /// Last journal_seq processed to quiescence.
    pub processed_journal_seq: u64,
    /// All computation occurrences, keyed by [`ComputationOccurrence::key`].
    pub instances: std::collections::BTreeMap<String, ComputationInstanceState>,
    /// Immutable value bindings, keyed by owning occurrence then slot.
    pub values: std::collections::BTreeMap<String, std::collections::BTreeMap<u32, Value>>,
    /// Early-signal mailbox, kept ordered by journal_seq (v6 §24.9).
    pub mailbox: Vec<MailboxSignal>,
    /// Forward effect ledger in commit order.
    pub effects: Vec<EffectLedgerEntry>,
    /// The root occurrence (created by the first microstep).
    pub root: Option<ComputationOccurrence>,
    /// The workflow outcome once the root is terminal.
    pub workflow_outcome: Option<TerminalOutcome>,
    /// Set by an accepted `RunCancelRequested` fact; cancellation is
    /// cooperative and never revokes already-dispatched effects (SPEC §3.4).
    pub cancel_requested: bool,
    /// Accepted EventKeys → first journal_seq (dedupe identity separation;
    /// key reuse with an incompatible payload is a conflict, v6 §24.5).
    pub processed_keys: std::collections::BTreeMap<String, u64>,
    /// Recorded internal decisions accepted so far (replay verification
    /// inputs), in journal order.
    pub recorded_decisions: Vec<RecordedDecision>,
}

/// One occurrence's full state.
#[derive(Debug, Clone, PartialEq)]
pub struct ComputationInstanceState {
    pub occurrence: ComputationOccurrence,
    pub lifecycle: LifecyclePhase,
    /// Forward outcome latch — latched is NOT lifecycle terminal.
    pub latched_forward_outcome: Option<TerminalOutcome>,
    /// Control-tree parent (`parent_instance_id`, v6 §22.7).
    pub parent: Option<ComputationOccurrence>,
    /// The journal_seq at which this occurrence was created (expansion-order
    /// evidence; never a wall-clock time).
    pub created_seq: u64,
    /// Cooperative cancellation has been requested for this occurrence.
    pub cancel_requested: bool,
    /// The pinned failure schema identity of the terminal failure, when the
    /// completing fact carried one (reference form of the failure evidence;
    /// the frozen TaskAttemptOutcome value set is an open sheet field).
    pub failure_type: Option<String>,
    pub kind: InstanceKind,
}

/// A recorded decision accepted from the journal (replay verification).
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedDecision {
    pub event_key: String,
    pub journal_seq: u64,
    pub payload: EventPayload,
}

impl ReferenceSemanticState {
    /// A fresh state for one run; `RunStarted` at seq 1 is implied by the
    /// fixture contract (the reducer validates it on the first turn).
    #[must_use]
    pub fn new(run: RunContext) -> Self {
        Self {
            run,
            journal_head_seq: 0,
            processed_journal_seq: 0,
            instances: std::collections::BTreeMap::new(),
            values: std::collections::BTreeMap::new(),
            mailbox: Vec::new(),
            effects: Vec::new(),
            root: None,
            workflow_outcome: None,
            cancel_requested: false,
            processed_keys: std::collections::BTreeMap::new(),
            recorded_decisions: Vec::new(),
        }
    }

    /// The instance of an occurrence, if present.
    #[must_use]
    pub fn instance(
        &self,
        occurrence: &ComputationOccurrence,
    ) -> Option<&ComputationInstanceState> {
        self.instances.get(&occurrence.key())
    }

    /// Mutable instance access.
    pub fn instance_mut(
        &mut self,
        occurrence: &ComputationOccurrence,
    ) -> Option<&mut ComputationInstanceState> {
        self.instances.get_mut(&occurrence.key())
    }

    /// Binds one immutable value slot for an occurrence.
    pub fn bind_value(&mut self, occurrence: &ComputationOccurrence, slot: u32, value: Value) {
        self.values
            .entry(occurrence.key())
            .or_default()
            .insert(slot, value);
    }

    /// Looks up a slot in the occurrence's own bindings, then walks up the
    /// parent chain. Legal documents are dominance-checked by the compiler
    /// (P3), so the parent-chain walk is sound for checked inputs.
    #[must_use]
    pub fn lookup_value(&self, occurrence: &ComputationOccurrence, slot: u32) -> Option<Value> {
        let mut current = Some(occurrence.clone());
        while let Some(occ) = current {
            if let Some(binding) = self.values.get(&occ.key()).and_then(|map| map.get(&slot)) {
                return Some(binding.clone());
            }
            current = self
                .instances
                .get(&occ.key())
                .and_then(|instance| instance.parent.clone());
        }
        None
    }
}

// ---------------------------------------------------------------------------
// Decisions and command intents (v6 §24.6 / §24.10)
// ---------------------------------------------------------------------------

/// A computed internal decision proposal (live mode) — one of exactly the
/// five frozen decision concepts, carried with its canonical journal event
/// name from the frozen `DECISION_EVENT_MAP`.
#[derive(Debug, Clone, PartialEq)]
pub struct InternalDecisionProposal {
    pub decision: &'static str,
    pub journal_event_name: &'static str,
    pub payload: EventPayload,
}

impl InternalDecisionProposal {
    /// Builds a proposal after validating the decision/event mapping
    /// against the frozen closed sets (fail closed otherwise).
    ///
    /// # Errors
    /// [`ReducerError::UnknownDecision`] when the decision is not one of
    /// the five frozen concepts or the mapping does not match.
    pub fn new(decision: &'static str, payload: EventPayload) -> Result<Self, ReducerError> {
        if !INTERNAL_DECISIONS.contains(&decision) {
            return Err(ReducerError::UnknownDecision(decision));
        }
        let Some((_, event_name)) = DECISION_EVENT_MAP
            .iter()
            .find(|(concept, _)| *concept == decision)
        else {
            return Err(ReducerError::UnknownDecision(decision));
        };
        if payload.event_type() != *event_name {
            return Err(ReducerError::UnknownDecision(decision));
        }
        Ok(Self {
            decision,
            journal_event_name: event_name,
            payload,
        })
    }
}

/// A reference runtime command intent: one of exactly the frozen 11 kernel
/// commands (v6 §24.10). A command is a requested action — never a fact —
/// and its `command_slot_key` is the logical slot identity the frozen
/// `CommandId = derive(RunId, ExecutionEpoch, CommandSlotKey)` pins (the
/// ID bytes are not derived here; the slot key is the semantic part).
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeCommandIntent {
    pub command: &'static str,
    pub command_slot_key: String,
    pub payload: CommandPayload,
}

impl RuntimeCommandIntent {
    /// Builds a command intent after validating against the frozen closed
    /// 11-command set (fail closed on anything else — there is no 12th
    /// command, no `RunTask`/`CallModel`/`WriteJournal` escape hatch).
    ///
    /// # Errors
    /// [`ReducerError::UnknownCommand`] for a non-kernel command.
    pub fn new(
        command: &'static str,
        command_slot_key: String,
        payload: CommandPayload,
    ) -> Result<Self, ReducerError> {
        if !RUNTIME_COMMANDS.contains(&command) {
            return Err(ReducerError::UnknownCommand(command));
        }
        Ok(Self {
            command,
            command_slot_key,
            payload,
        })
    }
}

/// The typed command payload set (reference form of the frozen command
/// vocabulary; field-level AFIDL is not materialized).
#[derive(Debug, Clone, PartialEq)]
pub enum CommandPayload {
    ResolveInvocationPreparation {
        occurrence: ComputationOccurrence,
    },
    ScheduleTaskAttempt {
        occurrence: ComputationOccurrence,
        attempt: u32,
    },
    CancelTaskAttempt {
        occurrence: ComputationOccurrence,
        attempt: u32,
    },
    ScheduleTimer {
        timer_slot: String,
    },
    CancelTimer {
        timer_slot: String,
    },
    ArmWait {
        occurrence: ComputationOccurrence,
    },
    CancelWait {
        occurrence: ComputationOccurrence,
    },
    StartChildExecution {
        occurrence: ComputationOccurrence,
    },
    CancelChildExecution {
        occurrence: ComputationOccurrence,
    },
    EvaluateRuntimeObligation {
        obligation_slot: String,
    },
    CancelRuntimeObligation {
        obligation_slot: String,
    },
}

impl CommandPayload {
    /// The frozen command name for this payload.
    #[must_use]
    pub fn command(&self) -> &'static str {
        match self {
            Self::ResolveInvocationPreparation { .. } => "ResolveInvocationPreparation",
            Self::ScheduleTaskAttempt { .. } => "ScheduleTaskAttempt",
            Self::CancelTaskAttempt { .. } => "CancelTaskAttempt",
            Self::ScheduleTimer { .. } => "ScheduleTimer",
            Self::CancelTimer { .. } => "CancelTimer",
            Self::ArmWait { .. } => "ArmWait",
            Self::CancelWait { .. } => "CancelWait",
            Self::StartChildExecution { .. } => "StartChildExecution",
            Self::CancelChildExecution { .. } => "CancelChildExecution",
            Self::EvaluateRuntimeObligation { .. } => "EvaluateRuntimeObligation",
            Self::CancelRuntimeObligation { .. } => "CancelRuntimeObligation",
        }
    }
}

/// The reducer failure vocabulary. Every variant is a fail-closed
/// diagnostic; the `REDUCER_DECISION_*` family is the frozen replay-mismatch
/// incident naming (v6 §24.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReducerError {
    /// An event outside the frozen 22-event family.
    UnknownEventType(String),
    /// An event whose payload does not match its declared type.
    EventPayloadMismatch(String),
    /// The event's journal_seq does not continue the per-Run canonical order.
    JournalSeqViolation(String),
    /// The same EventKey was reused with an incompatible payload.
    EventKeyConflict(String),
    /// A decision outside the frozen five, or a broken decision→event map.
    UnknownDecision(&'static str),
    /// A command outside the frozen eleven.
    UnknownCommand(&'static str),
    /// Quiescence could not be reached: zero-progress microsteps persisted.
    NonTerminating(String),
    /// The plan asked for a semantic reference the plan does not resolve.
    UnresolvedPlanReference(String),
    /// A value operation violated the closed expression semantics.
    Evaluation(String),
    /// A fail-closed control condition (e.g. selector outside case set).
    FailClosed(String),
    /// Replay: a recorded decision is missing / extra / different
    /// (`REDUCER_DECISION_*` incident family, v6 §24.6).
    ReducerDecisionMismatch(String),
}

impl std::fmt::Display for ReducerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownEventType(name) => write!(formatter, "unknown_event_type: {name}"),
            Self::EventPayloadMismatch(detail) => {
                write!(formatter, "event_payload_mismatch: {detail}")
            }
            Self::JournalSeqViolation(detail) => {
                write!(formatter, "journal_seq_violation: {detail}")
            }
            Self::EventKeyConflict(key) => write!(formatter, "event_key_conflict: {key}"),
            Self::UnknownDecision(decision) => write!(formatter, "unknown_decision: {decision}"),
            Self::UnknownCommand(command) => write!(formatter, "unknown_command: {command}"),
            Self::NonTerminating(detail) => write!(formatter, "non_terminating: {detail}"),
            Self::UnresolvedPlanReference(detail) => {
                write!(formatter, "unresolved_plan_reference: {detail}")
            }
            Self::Evaluation(detail) => write!(formatter, "evaluation_failed: {detail}"),
            Self::FailClosed(detail) => write!(formatter, "fail_closed: {detail}"),
            Self::ReducerDecisionMismatch(detail) => {
                write!(formatter, "REDUCER_DECISION_MISMATCH: {detail}")
            }
        }
    }
}

impl std::error::Error for ReducerError {}

/// The result of one Live Turn: the mutated state plus the decision
/// proposals and command intents the reducer derived (v6 §22.8). Decisions
/// are proposals — the test driver collects them; this round never commits
/// an AppendTurn (SPEC task §7.1).
#[derive(Debug, Clone, Default)]
pub struct LiveTurnOutcome {
    pub decisions: Vec<InternalDecisionProposal>,
    pub commands: Vec<RuntimeCommandIntent>,
}

#[cfg(test)]
mod state_tests {
    use super::*;

    /// The frozen five-decision / eleven-command / 22-event vocabularies are
    /// the only ones this crate can emit (fail closed elsewhere).
    #[test]
    fn closed_vocabularies_are_consumed_from_af_spec() {
        assert_eq!(INTERNAL_DECISIONS.len(), 5);
        assert_eq!(RUNTIME_COMMANDS.len(), 11);
        // The event family lives in af-spec; payloads always carry their
        // frozen family name.
        let payload = EventPayload::RunStarted;
        assert_eq!(payload.event_type(), "RunStarted");
        assert!(!payload.is_internal_decision());
        let decision = EventPayload::SelectCaseChosen {
            occurrence: ComputationOccurrence::root(af_ir::ComputationId::from_raw(1)),
            ordinal: 1,
        };
        assert!(decision.is_internal_decision());
    }

    #[test]
    fn decision_proposal_validates_against_the_frozen_map() {
        let occurrence = ComputationOccurrence::root(af_ir::ComputationId::from_raw(1));
        // The asymmetric frozen mapping: ComputationRetryDecision's journal
        // event name is RetryDecision (v6 §24.21 + §22.5).
        let proposal = InternalDecisionProposal::new(
            "ComputationRetryDecision",
            EventPayload::RetryDecision {
                occurrence: occurrence.clone(),
                proceed: true,
            },
        )
        .unwrap();
        assert_eq!(proposal.journal_event_name, "RetryDecision");
        assert!(InternalDecisionProposal::new("SixthDecision", EventPayload::RunStarted).is_err());
    }
}
