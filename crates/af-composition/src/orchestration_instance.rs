//! Stateful, steppable orchestration instances.
//!
//! This module is the retained execution owner behind
//! [`crate::OrchestrationEngine`]. Unlike the previous stateless `execute`
//! path, an [`OrchestrationInstance`] is a durable (process-scoped,
//! non-durable) collaboration object that survives across bounded
//! `advance` calls: it holds the collaboration identity, bound document,
//! per-step driver state, every child run identity (including recovered and
//! cancelled attempts), the shared reservation ledger and the committed
//! results. A caller can prepare, start, advance, inspect, list, cancel and
//! close instances without ever driving a hidden run-to-terminal loop.
//!
//! # Bounded work contract
//!
//! Every [`OrchestrationInstance::advance`] performs at most `max_actions`
//! business actions, where one action is exactly one of:
//!
//! * one child run submission ([`AgentRuntime::submit_delegation`]);
//! * one bounded reducer advancement ([`AgentRuntime::advance_task`]);
//! * one cooperative cancellation ([`AgentRuntime::cancel_task`]).
//!
//! There is no `run_to_terminal` call anywhere in this module. A child that
//! parks at its committed-turn cap leaves the collaboration in
//! [`CollaborationPhase::Waiting`] until the next explicit advance; a turn cap
//! is never presented as an input wait.
//!
//! # Reservation lifecycle
//!
//! Shared model/tool allowance moves through an explicit per-run lifecycle:
//! `Reserved → Bound → Settled` (or `Reserved → Released` when the bound run
//! never started). Reservations are identified by unique ids, bound to
//! exactly one child run, and settlement is idempotent. Metering comes from
//! committed run facts: every [`crate::InvocationObservation`] row means a
//! handler was entered, so failed and timed-out handler calls are charged
//! exactly like successful ones, while pre-admission refusals (which never
//! produce a row) are not.
//!
//! # Ownership
//!
//! The instance owns orchestration-layer state only. Every run, reducer turn
//! and business output remains owned by the [`crate::AgentRuntime`],
//! [`crate::RunRepository`] and the durability stores. The instance never
//! mutates a run's business state; it only submits, advances, cancels and
//! reads committed facts.

use crate::agent::AgentRuntime;
use crate::collaboration::collaboration_budget;
use crate::error::CompositionError;
use crate::observe::{LC_BUDGET_BLOCKED, observe_run};
use crate::orchestration::{
    FailurePolicy, OrchStep, OrchStepKind, OrchestrationBinding, OrchestrationBudget,
    OrchestrationDocument, OrchestrationReport, StepReport, TaskInput, failure_policy_for,
    node_of_step,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};

/// Default per-advance action cap when the caller does not name one.
pub const ORCH_DEFAULT_MAX_ACTIONS: usize = 8;
/// Hard backstop on the number of advances one compatibility `execute` loop
/// may perform; each advance is already action-bounded.
pub const ORCH_EXECUTE_GUARD: usize = 512;
/// Hard backstop on the number of bounded cleanup advances the facade may
/// spend cancelling and draining an instance before handing it off.
pub const ORCH_CLEANUP_GUARD: usize = 64;

// ---------------------------------------------------------------------------
// Collaboration and reservation phases
// ---------------------------------------------------------------------------

/// The explicit collaboration state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollaborationPhase {
    /// Binding verified, ledger initialized, no child run started.
    Prepared,
    /// Work is active or activatable.
    Running,
    /// Parked without a decisive refusal (typically a child turn cap); never
    /// an input wait.
    Waiting,
    /// A decisive pre-dispatch refusal blocks the only runnable work.
    Blocked,
    /// Restored collaboration has at least one child blocked by Unknown effects,
    /// missing exit receipt, or dependency mismatch; ownership is retained
    /// without auto-retrying Unknown effects.
    RecoveryBlocked,
    /// At least one child run or coordination commit entered CommitBlocked.
    CommitBlocked,
    /// Cancellation or terminal cleanup is actively draining owned child runs.
    CleanupPending,
    /// Every driver reached an explicit successful terminal.
    Succeeded,
    /// At least one driver reached an explicit failed/cancelled terminal.
    Failed,
    /// Cancellation requested and every child run reached a terminal.
    Cancelled,
}

impl CollaborationPhase {
    /// Stable wire/evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Blocked => "blocked",
            Self::RecoveryBlocked => "recovery_blocked",
            Self::CommitBlocked => "commit_blocked",
            Self::CleanupPending => "cleanup_pending",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Parses one wire/evidence token.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "prepared" => Some(Self::Prepared),
            "running" => Some(Self::Running),
            "waiting" => Some(Self::Waiting),
            "blocked" => Some(Self::Blocked),
            "recovery_blocked" => Some(Self::RecoveryBlocked),
            "commit_blocked" => Some(Self::CommitBlocked),
            "cleanup_pending" => Some(Self::CleanupPending),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }

    /// Whether no further business action is possible.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Cancelled)
    }
}

/// The per-reservation lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservationPhase {
    /// Allowance held before the child run is known.
    Reserved,
    /// Allowance bound to exactly one child run id.
    Bound,
    /// Run terminal; actual consumption reconciled, unused allowance returned.
    Settled,
    /// Reservation released without ever binding a run.
    Released,
}

impl ReservationPhase {
    /// Stable wire/evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reserved => "reserved",
            Self::Bound => "bound",
            Self::Settled => "settled",
            Self::Released => "released",
        }
    }
}

/// One recorded budget-integrity violation. A violation is an observed fact:
/// a child run's committed consumption exceeded the allowance slice its
/// reservation held. It is never clamped away, and while any violation stands
/// the ledger refuses every further allowance allocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityViolation {
    /// Reservation that settled over its reserved slice.
    pub reservation_id: String,
    /// Run that actually consumed more than reserved.
    pub run_id: String,
    /// Budget dimension: `"model"` or `"tool"`.
    pub dimension: String,
    /// Allowance the reservation held.
    pub reserved: u64,
    /// Consumption the run actually committed.
    pub actual: u64,
}

impl IntegrityViolation {
    fn to_json(&self) -> Value {
        json!({
            "reservation_id": self.reservation_id,
            "run_id": self.run_id,
            "dimension": self.dimension,
            "reserved": self.reserved,
            "actual": self.actual,
        })
    }
}

/// Ledger-wide integrity state. The ledger starts [`Self::Healthy`]; the first
/// over-reservation settlement latches [`Self::Violated`] and the state never
/// recovers inside the process (a violated collaboration must fail and clean
/// up rather than continue allocating shared allowance).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LedgerIntegrity {
    /// No over-reservation fact recorded.
    #[default]
    Healthy,
    /// At least one reservation settled over its reserved slice.
    Violated,
}

impl LedgerIntegrity {
    /// Stable wire/evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Violated => "violated",
        }
    }
}

/// One reservation row: a uniquely identified slice of the shared model/tool
/// allowance bound to at most one child run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservationRecord {
    /// Unique reservation id (`<instance>:<task>:a<attempt>`).
    pub id: String,
    /// Bound child run id, once [`ReservationPhase::Bound`].
    pub run_id: Option<String>,
    /// Model allowance held.
    pub model_reserved: u64,
    /// Tool allowance held.
    pub tool_reserved: u64,
    /// Current lifecycle phase.
    pub phase: ReservationPhase,
    /// Reconciled model consumption, once settled. Records the *actual*
    /// committed fact even when it exceeds the reserved slice.
    pub settled_model: Option<u64>,
    /// Reconciled tool consumption, once settled. Records the *actual*
    /// committed fact even when it exceeds the reserved slice.
    pub settled_tool: Option<u64>,
    /// Dimensions this reservation settled over its reserved slice, if any.
    pub violations: Vec<String>,
}

impl ReservationRecord {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "run_id": self.run_id,
            "model_reserved": self.model_reserved,
            "tool_reserved": self.tool_reserved,
            "phase": self.phase.as_str(),
            "settled_model": self.settled_model,
            "settled_tool": self.settled_tool,
            "violations": self.violations,
        })
    }
}

/// Serializable ledger evidence, extending the historical row with the
/// reservation lifecycle without changing any existing field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerView {
    /// Configured delegation cap.
    pub max_delegations: u64,
    /// Delegations that became real child runs (a submitted and bound run).
    pub delegations_used: u64,
    /// Admission attempts entered, including ones refused before any run
    /// started. Refused attempts never increment `delegations_used`.
    pub admission_attempts: u64,
    /// Admission attempts refused by a cap or the integrity gate.
    pub admission_refusals: u64,
    /// Configured depth cap.
    pub max_depth: u64,
    /// Deepest delegation observed.
    pub max_depth_seen: u64,
    /// Configured task cap.
    pub max_tasks: u64,
    /// Tasks that actually started.
    pub tasks_started: u64,
    /// Configured model invocation cap.
    pub model_calls_cap: u64,
    /// Model invocations observed from committed run facts.
    pub model_calls_observed: u64,
    /// Model allowance currently held by open reservations.
    pub model_calls_reserved: u64,
    /// Configured tool invocation cap.
    pub tool_calls_cap: u64,
    /// Tool invocations observed from committed run facts.
    pub tool_calls_observed: u64,
    /// Tool allowance currently held by open reservations.
    pub tool_calls_reserved: u64,
    /// Refusal reasons recorded.
    pub refusals: Vec<String>,
    /// Every reservation row in id order.
    pub reservations: Vec<ReservationRecord>,
    /// Ledger-wide integrity state.
    pub integrity: LedgerIntegrity,
    /// Every over-reservation fact that latched the violated state.
    pub integrity_violations: Vec<IntegrityViolation>,
}

impl LedgerView {
    /// Remaining model allowance under the shared envelope.
    #[must_use]
    pub fn model_remaining(&self) -> u64 {
        self.model_calls_cap
            .saturating_sub(self.model_calls_observed + self.model_calls_reserved)
    }

    /// Remaining tool allowance under the shared envelope.
    #[must_use]
    pub fn tool_remaining(&self) -> u64 {
        self.tool_calls_cap
            .saturating_sub(self.tool_calls_observed + self.tool_calls_reserved)
    }

    /// Stable JSON evidence row.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "max_delegations": self.max_delegations,
            "delegations_used": self.delegations_used,
            "admission_attempts": self.admission_attempts,
            "admission_refusals": self.admission_refusals,
            "max_depth": self.max_depth,
            "max_depth_seen": self.max_depth_seen,
            "max_tasks": self.max_tasks,
            "tasks_started": self.tasks_started,
            "model_calls_cap": self.model_calls_cap,
            "model_calls_observed": self.model_calls_observed,
            "model_calls_reserved": self.model_calls_reserved,
            "model_calls_remaining": self.model_remaining(),
            "tool_calls_cap": self.tool_calls_cap,
            "tool_calls_observed": self.tool_calls_observed,
            "tool_calls_reserved": self.tool_calls_reserved,
            "tool_calls_remaining": self.tool_remaining(),
            "refusals": self.refusals,
            "reservations": self.reservations.iter().map(ReservationRecord::to_json).collect::<Vec<_>>(),
            "integrity": self.integrity.as_str(),
            "integrity_violations": self.integrity_violations
                .iter()
                .map(IntegrityViolation::to_json)
                .collect::<Vec<_>>(),
            "metering": "structural_budget_not_token_usage",
        })
    }
}

/// Mutable structural ledger for one collaboration. It reserves capacity
/// before a delegation and reconciles observed invocation counts through the
/// explicit reservation lifecycle.
#[derive(Debug, Clone)]
pub struct BudgetLedger {
    budget: OrchestrationBudget,
    /// Real child runs that started (submitted and bound).
    delegations_used: u64,
    /// Admission entries processed, including refusals that never started a
    /// run. `admission_attempts >= delegations_used` always holds.
    admission_attempts: u64,
    /// Admission entries refused by a depth/delegation/task cap or the
    /// integrity gate.
    admission_refusals: u64,
    tasks_started: u64,
    max_depth_seen: u64,
    model_calls_observed: u64,
    tool_calls_observed: u64,
    reservations: BTreeMap<String, ReservationRecord>,
    /// Reverse index: bound run id -> reservation id, guaranteeing one run can
    /// never be bound by two reservations (Run→Reservation uniqueness).
    run_binding: BTreeMap<String, String>,
    refusals: Vec<String>,
    integrity: LedgerIntegrity,
    integrity_violations: Vec<IntegrityViolation>,
}

impl BudgetLedger {
    /// Creates an empty ledger for one document budget.
    #[must_use]
    pub fn new(budget: OrchestrationBudget) -> Self {
        Self {
            budget,
            delegations_used: 0,
            admission_attempts: 0,
            admission_refusals: 0,
            tasks_started: 0,
            max_depth_seen: 0,
            model_calls_observed: 0,
            tool_calls_observed: 0,
            reservations: BTreeMap::new(),
            run_binding: BTreeMap::new(),
            refusals: Vec::new(),
            integrity: LedgerIntegrity::Healthy,
            integrity_violations: Vec::new(),
        }
    }

    /// Whether an over-reservation fact has latched the integrity gate.
    #[must_use]
    pub fn is_violated(&self) -> bool {
        self.integrity == LedgerIntegrity::Violated
    }

    /// Current integrity state.
    #[must_use]
    pub fn integrity(&self) -> LedgerIntegrity {
        self.integrity
    }

    fn reserved_model(&self) -> u64 {
        self.reservations
            .values()
            .filter(|row| {
                matches!(
                    row.phase,
                    ReservationPhase::Reserved | ReservationPhase::Bound
                )
            })
            .map(|row| row.model_reserved)
            .sum()
    }

    fn reserved_tool(&self) -> u64 {
        self.reservations
            .values()
            .filter(|row| {
                matches!(
                    row.phase,
                    ReservationPhase::Reserved | ReservationPhase::Bound
                )
            })
            .map(|row| row.tool_reserved)
            .sum()
    }

    /// Enters one admission attempt at `depth` before any run is prepared.
    /// This records the *attempt* only: it never consumes a real delegation or
    /// task slot. A refusal here means no new model or tool call can start and
    /// leaves [`Self::delegations_used`] untouched, so admission attempts stay
    /// distinguishable from real starts. A violated ledger refuses every new
    /// admission, so an over-reservation fact can never be followed by more
    /// shared-allowance allocation.
    pub fn reserve(&mut self, depth: u64) -> Result<(), CompositionError> {
        self.admission_attempts += 1;
        if self.is_violated() {
            self.admission_refusals += 1;
            self.refusals.push("integrity_violation".to_owned());
            return Err(CompositionError::new(
                "orchestration_budget_integrity_violation",
                "the ledger carries an over-reservation violation; no further admission is allowed",
            ));
        }
        if depth > self.budget.max_depth {
            self.admission_refusals += 1;
            self.refusals.push(format!("depth {depth}"));
            return Err(CompositionError::new(
                "orchestration_budget_exhausted",
                format!(
                    "delegation depth {depth} exceeds the shared cap {}",
                    self.budget.max_depth
                ),
            ));
        }
        if self.delegations_used >= self.budget.max_delegations {
            self.admission_refusals += 1;
            self.refusals.push("delegations".to_owned());
            return Err(CompositionError::new(
                "orchestration_budget_exhausted",
                format!(
                    "delegation cap {} reached; no further task may start",
                    self.budget.max_delegations
                ),
            ));
        }
        if self.tasks_started >= self.budget.max_tasks {
            self.admission_refusals += 1;
            self.refusals.push("tasks".to_owned());
            return Err(CompositionError::new(
                "orchestration_budget_exhausted",
                format!(
                    "task cap {} reached; no further task may start",
                    self.budget.max_tasks
                ),
            ));
        }
        Ok(())
    }

    /// Commits a real child-run start after its reservation has been bound to
    /// the run. Only this call consumes a delegation/task slot and updates the
    /// depth high-water mark, so every started run has a bound reservation and
    /// therefore a traceable budget owner.
    pub fn commit_start(&mut self, depth: u64) {
        self.delegations_used += 1;
        self.tasks_started += 1;
        self.max_depth_seen = self.max_depth_seen.max(depth);
    }

    /// Reserves a slice of the shared model/tool allowance under a unique
    /// reservation id before the child run is prepared. `Some(0)` means the
    /// child document admits no calls of that dimension, so the dimension
    /// neither reserves nor gates; `None` means the child is unbounded and
    /// therefore fail-closes on a zero remaining envelope. A zero remaining
    /// allowance for a dimension the child actually wants is a refusal: no
    /// run is prepared, no handler is invoked.
    pub fn reserve_allowance(
        &mut self,
        reservation_id: &str,
        want_model: Option<u64>,
        want_tool: Option<u64>,
    ) -> Result<(u64, u64), CompositionError> {
        if self.is_violated() {
            self.admission_refusals += 1;
            self.refusals.push("integrity_violation".to_owned());
            return Err(CompositionError::new(
                "orchestration_budget_integrity_violation",
                "the ledger carries an over-reservation violation; no further allowance can be allocated",
            ));
        }
        if self.reservations.contains_key(reservation_id) {
            return Err(CompositionError::new(
                "orchestration_reservation_duplicate",
                format!("reservation {reservation_id} already exists"),
            ));
        }
        let model_remaining = self
            .budget
            .model_calls
            .saturating_sub(self.model_calls_observed + self.reserved_model());
        let tool_remaining = self
            .budget
            .tool_calls
            .saturating_sub(self.tool_calls_observed + self.reserved_tool());
        let model_reserve = match self.need_for("model", want_model, model_remaining) {
            Ok(value) => value,
            Err(error) => {
                self.admission_refusals += 1;
                return Err(error);
            }
        };
        let tool_reserve = match self.need_for("tool", want_tool, tool_remaining) {
            Ok(value) => value,
            Err(error) => {
                self.admission_refusals += 1;
                return Err(error);
            }
        };
        self.reservations.insert(
            reservation_id.to_owned(),
            ReservationRecord {
                id: reservation_id.to_owned(),
                run_id: None,
                model_reserved: model_reserve,
                tool_reserved: tool_reserve,
                phase: ReservationPhase::Reserved,
                settled_model: None,
                settled_tool: None,
                violations: Vec::new(),
            },
        );
        Ok((model_reserve, tool_reserve))
    }

    fn need_for(
        &mut self,
        dimension: &str,
        want: Option<u64>,
        remaining: u64,
    ) -> Result<u64, CompositionError> {
        match want {
            Some(0) => Ok(0),
            Some(wanted) => {
                if remaining == 0 {
                    self.refusals
                        .push(format!("invocation_allowance:{dimension}"));
                    return Err(CompositionError::new(
                        "orchestration_budget_exhausted",
                        format!("no shared {dimension} allowance remains for another run"),
                    ));
                }
                Ok(wanted.min(remaining))
            }
            None => {
                if remaining == 0 {
                    self.refusals
                        .push(format!("invocation_allowance:{dimension}"));
                    return Err(CompositionError::new(
                        "orchestration_budget_exhausted",
                        format!("no shared {dimension} allowance remains for another run"),
                    ));
                }
                Ok(remaining)
            }
        }
    }

    /// Binds a reservation to exactly one child run. Binding the same
    /// reservation to a different run is rejected, so a reservation can never
    /// travel across runs. The reverse run index rejects a second reservation
    /// for the same run, so the Reservation↔Run relation is one-to-one in both
    /// directions.
    pub fn bind_reservation(
        &mut self,
        reservation_id: &str,
        run_id: &str,
    ) -> Result<(), CompositionError> {
        if let Some(existing_reservation) = self.run_binding.get(run_id)
            && existing_reservation != reservation_id
        {
            return Err(CompositionError::new(
                "orchestration_run_double_reservation",
                format!(
                    "run {run_id} is already bound to reservation {existing_reservation}; \
                     reservation {reservation_id} rejected"
                ),
            ));
        }
        let Some(row) = self.reservations.get_mut(reservation_id) else {
            return Err(CompositionError::new(
                "orchestration_reservation_unknown",
                format!("reservation {reservation_id} does not exist"),
            ));
        };
        if row.phase != ReservationPhase::Reserved {
            return Err(CompositionError::new(
                "orchestration_reservation_phase",
                format!(
                    "reservation {reservation_id} is {} and cannot be bound",
                    row.phase.as_str()
                ),
            ));
        }
        if let Some(existing) = &row.run_id
            && existing != run_id
        {
            return Err(CompositionError::new(
                "orchestration_reservation_cross_run",
                format!(
                    "reservation {reservation_id} already bound to run {existing}; {run_id} rejected"
                ),
            ));
        }
        row.run_id = Some(run_id.to_owned());
        row.phase = ReservationPhase::Bound;
        self.run_binding
            .insert(run_id.to_owned(), reservation_id.to_owned());
        Ok(())
    }

    /// Reconciles one bound reservation against committed run facts.
    ///
    /// Settlement is fact-strict:
    ///
    /// * the actual committed consumption is always recorded as observed,
    ///   even when it exceeds the reserved slice — it is never truncated;
    /// * over-reservation latches [`LedgerIntegrity::Violated`], records an
    ///   [`IntegrityViolation`] per over-used dimension and returns
    ///   `orchestration_budget_integrity_violation`, after which every further
    ///   admission and allowance allocation is refused;
    /// * a repeated settlement for the same run is idempotent **only when the
    ///   consumption facts match**. The same run presenting different facts is
    ///   rejected with `orchestration_settlement_conflict` and the original
    ///   recorded counts are retained;
    /// * settling under a different run is rejected.
    pub fn settle_reservation(
        &mut self,
        reservation_id: &str,
        run_id: &str,
        model_used: u64,
        tool_used: u64,
    ) -> Result<(u64, u64), CompositionError> {
        let Some(row) = self.reservations.get_mut(reservation_id) else {
            return Err(CompositionError::new(
                "orchestration_reservation_unknown",
                format!("reservation {reservation_id} does not exist"),
            ));
        };
        let Some(bound_run) = row.run_id.clone() else {
            return Err(CompositionError::new(
                "orchestration_reservation_phase",
                format!("reservation {reservation_id} was never bound to a run"),
            ));
        };
        if bound_run != run_id {
            return Err(CompositionError::new(
                "orchestration_reservation_cross_run",
                format!(
                    "reservation {reservation_id} belongs to run {bound_run}; settle by {run_id} rejected"
                ),
            ));
        }
        if row.phase == ReservationPhase::Settled {
            let recorded_model = row.settled_model.unwrap_or_default();
            let recorded_tool = row.settled_tool.unwrap_or_default();
            if recorded_model == model_used && recorded_tool == tool_used {
                // Identical facts: the idempotent replay of the same settlement.
                return Ok((recorded_model, recorded_tool));
            }
            // Conflicting facts for the same run: retain the original record.
            return Err(CompositionError::new(
                "orchestration_settlement_conflict",
                format!(
                    "run {run_id} already settled at model={recorded_model}, tool={recorded_tool}; \
                     conflicting model={model_used}, tool={tool_used} rejected"
                ),
            ));
        }
        if row.phase != ReservationPhase::Bound {
            return Err(CompositionError::new(
                "orchestration_reservation_phase",
                format!(
                    "reservation {reservation_id} is {} and cannot be settled",
                    row.phase.as_str()
                ),
            ));
        }
        // Record the *actual* committed facts. Consumption over the reserved
        // slice is a real fact, not something a clamp may hide.
        row.phase = ReservationPhase::Settled;
        row.settled_model = Some(model_used);
        row.settled_tool = Some(tool_used);
        self.model_calls_observed = self.model_calls_observed.saturating_add(model_used);
        self.tool_calls_observed = self.tool_calls_observed.saturating_add(tool_used);

        let model_over = model_used > row.model_reserved;
        let tool_over = tool_used > row.tool_reserved;
        let model_reserved = row.model_reserved;
        let tool_reserved = row.tool_reserved;
        if model_over {
            row.violations.push("model".to_owned());
        }
        if tool_over {
            row.violations.push("tool".to_owned());
        }
        // The row borrow ends here; the remaining updates touch other fields.
        let mut overage: Option<CompositionError> = None;
        if model_over {
            self.record_violation(reservation_id, run_id, "model", model_reserved, model_used);
            overage = Some(CompositionError::new(
                "orchestration_budget_integrity_violation",
                format!(
                    "run {run_id} consumed {model_used} model calls against a {model_reserved} reservation"
                ),
            ));
        }
        if tool_over {
            self.record_violation(reservation_id, run_id, "tool", tool_reserved, tool_used);
            overage = Some(CompositionError::new(
                "orchestration_budget_integrity_violation",
                format!(
                    "run {run_id} consumed {tool_used} tool calls against a {tool_reserved} reservation"
                ),
            ));
        }
        if let Some(error) = overage {
            return Err(error);
        }
        Ok((model_used, tool_used))
    }

    fn record_violation(
        &mut self,
        reservation_id: &str,
        run_id: &str,
        dimension: &str,
        reserved: u64,
        actual: u64,
    ) {
        self.integrity = LedgerIntegrity::Violated;
        self.integrity_violations.push(IntegrityViolation {
            reservation_id: reservation_id.to_owned(),
            run_id: run_id.to_owned(),
            dimension: dimension.to_owned(),
            reserved,
            actual,
        });
        self.refusals
            .push(format!("integrity:{dimension}:{run_id}"));
    }

    /// Releases a reservation that never bound a run (partial admission
    /// failure or cancellation before submission). Bound reservations must
    /// settle instead.
    pub fn release_reservation(&mut self, reservation_id: &str) -> Result<(), CompositionError> {
        let Some(row) = self.reservations.get_mut(reservation_id) else {
            return Err(CompositionError::new(
                "orchestration_reservation_unknown",
                format!("reservation {reservation_id} does not exist"),
            ));
        };
        match row.phase {
            ReservationPhase::Reserved if row.run_id.is_none() => {
                row.phase = ReservationPhase::Released;
                Ok(())
            }
            other => Err(CompositionError::new(
                "orchestration_reservation_phase",
                format!(
                    "reservation {reservation_id} is {} and cannot be released unbound",
                    other.as_str()
                ),
            )),
        }
    }

    /// Releases every still-unbound reservation. Used when a collaboration is
    /// cancelled or a multi-run preparation partially fails.
    pub fn release_unbound(&mut self) -> Vec<String> {
        let ids = self
            .reservations
            .iter()
            .filter(|(_, row)| row.phase == ReservationPhase::Reserved && row.run_id.is_none())
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in &ids {
            // Infallible given the filter above.
            let _ = self.release_reservation(id);
        }
        ids
    }

    /// Whether any reservation is still open (reserved or bound).
    #[must_use]
    pub fn has_open_reservations(&self) -> bool {
        self.reservations.values().any(|row| {
            matches!(
                row.phase,
                ReservationPhase::Reserved | ReservationPhase::Bound
            )
        })
    }

    /// Read-only evidence view.
    #[must_use]
    pub fn view(&self) -> LedgerView {
        LedgerView {
            max_delegations: self.budget.max_delegations,
            delegations_used: self.delegations_used,
            admission_attempts: self.admission_attempts,
            admission_refusals: self.admission_refusals,
            max_depth: self.budget.max_depth,
            max_depth_seen: self.max_depth_seen,
            max_tasks: self.budget.max_tasks,
            tasks_started: self.tasks_started,
            model_calls_cap: self.budget.model_calls,
            model_calls_observed: self.model_calls_observed,
            model_calls_reserved: self.reserved_model(),
            tool_calls_cap: self.budget.tool_calls,
            tool_calls_observed: self.tool_calls_observed,
            tool_calls_reserved: self.reserved_tool(),
            refusals: self.refusals.clone(),
            reservations: self.reservations.values().cloned().collect(),
            integrity: self.integrity,
            integrity_violations: self.integrity_violations.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Child run records and task controllers
// ---------------------------------------------------------------------------

/// One committed child-run attempt. Every attempt is retained for the full
/// life of the instance, so recovery can never erase a prior failure or a
/// prior run/delegation identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildAttempt {
    /// Logical task step id this attempt executes.
    pub task_id: String,
    /// Semantic role: `task`, `worker`, `reviewer`, `recovery`, `fan`,
    /// `router-branch` or `route-branch`.
    pub role: String,
    /// 1-based attempt ordinal for this logical task.
    pub attempt_no: usize,
    /// Agent session running the attempt.
    pub session_id: String,
    /// Repository run id.
    pub run_id: String,
    /// Shared-allowance reservation id.
    pub reservation_id: String,
    /// Delegation provenance ordinal.
    pub delegation_seq: u64,
    /// Raw terminal token once reached.
    pub terminal: Option<String>,
    /// Committed result when successful.
    pub result: Option<String>,
    /// Committed error when failed.
    pub error: Option<String>,
    /// Model invocations charged at settlement.
    pub model_used: u64,
    /// Tool invocations charged at settlement.
    pub tool_used: u64,
}

/// The active run handle carried while a controller is submitted.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ActiveRun {
    run_id: String,
    session_id: String,
    reservation_id: String,
    delegation_seq: u64,
    attempt_no: usize,
    role: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TaskState {
    Pending,
    Active(ActiveRun),
    Waiting(ActiveRun),
    Done,
}

/// Where a controller's task text comes from.
#[derive(Debug, Clone)]
enum ControllerInput {
    /// Use the task step's own declared literal/upstream input.
    Declared(TaskInput),
    /// Pattern-supplied explicit text (sequence carry, fan assignment, ...).
    Explicit(String),
}

/// Projected child input plus source-only observation evidence. The identity
/// rows contain no source bodies and are attached to `child_submitted`.
#[derive(Debug, Clone)]
struct VisibleHandoff {
    text: String,
    included_sources: Vec<String>,
    omitted_sources: Vec<String>,
}

/// The terminal adjudication of one logical task, distinct from any single
/// attempt: a recovered task ends `succeeded` while its failed attempts stay
/// recorded in [`TaskController::attempts`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct TaskTerminal {
    outcome: String,
    result: Option<String>,
    error: Option<String>,
}

/// A failure-route branch executed when an edge policy is `route:<step>`.
#[derive(Debug, Clone)]
struct RouteBranch {
    controller: Box<TaskController>,
    report_pushed: bool,
}

/// Drives one logical task step, including bounded edge-policy retries and
/// failure routes, across many instance advances.
#[derive(Debug, Clone)]
struct TaskController {
    task_id: String,
    node: String,
    depth: u64,
    role: String,
    input: ControllerInput,
    /// Standalone-task named upstream bindings delivered through the
    /// deterministic handoff envelope. Always empty for pattern-owned tasks.
    extra_inputs: Vec<crate::orchestration::NamedInput>,
    state: TaskState,
    attempts: Vec<ChildAttempt>,
    terminal: Option<TaskTerminal>,
    route: Option<RouteBranch>,
    report_pushed: bool,
    /// Pattern-owned fan children do not emit their own task-level report.
    emits_report: bool,
}

impl TaskController {
    fn new(
        task_id: String,
        node: String,
        depth: u64,
        role: String,
        input: ControllerInput,
        emits_report: bool,
    ) -> Self {
        Self {
            task_id,
            node,
            depth,
            role,
            input,
            extra_inputs: Vec::new(),
            state: TaskState::Pending,
            attempts: Vec::new(),
            terminal: None,
            route: None,
            report_pushed: false,
            emits_report,
        }
    }

    /// Attaches standalone-task named input bindings (builder style so the
    /// many pattern-owned constructors keep their legacy signature).
    fn with_extra_inputs(
        mut self,
        extra_inputs: Vec<crate::orchestration::NamedInput>,
    ) -> Self {
        self.extra_inputs = extra_inputs;
        self
    }

    fn is_done(&self) -> bool {
        matches!(self.state, TaskState::Done)
    }
}

/// What one driver invocation changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drive {
    /// One business action was consumed.
    Progressed,
    /// No action possible right now (turn cap or unresolved dependency).
    Parked,
    /// The driver reached a terminal state without consuming an action.
    Finished,
}

/// Supervision sub-phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SupPhase {
    Worker,
    Reviewer,
    Done,
}

/// Per-top-level-step driver. Pattern-owned task steps never get their own
/// driver; they execute inside the pattern that owns them.
#[derive(Debug, Clone)]
enum StepDriver {
    Task {
        step_id: String,
        controller: TaskController,
    },
    Sequence {
        step_id: String,
        chain: Vec<String>,
        index: usize,
        depth: u64,
        carry: String,
        controllers: Vec<TaskController>,
        terminal: Option<TaskTerminal>,
        report_pushed: bool,
    },
    Router {
        step_id: String,
        routes: Vec<crate::orchestration::RouteDecl>,
        default: String,
        entry: String,
        depth: u64,
        selected: Option<String>,
        controller: Option<TaskController>,
        terminal: Option<TaskTerminal>,
        report_pushed: bool,
    },
    Supervise {
        step_id: String,
        worker: String,
        reviewer: String,
        max_recoveries: usize,
        depth: u64,
        entry: String,
        attempt: usize,
        phase: SupPhase,
        active: Option<TaskController>,
        archive: Vec<TaskController>,
        last_worker: Option<TaskTerminal>,
        terminal: Option<TaskTerminal>,
        report_pushed: bool,
    },
    FanOut {
        step_id: String,
        assignments: Vec<crate::orchestration::FanDecl>,
        children: Vec<TaskController>,
        cursor: usize,
        terminal: Option<TaskTerminal>,
        report_pushed: bool,
    },
    /// Temporary swap placeholder while a driver is driven outside the
    /// instance vector; never observable between calls.
    Empty,
}

impl StepDriver {
    fn step_id(&self) -> &str {
        match self {
            Self::Task { step_id, .. }
            | Self::Sequence { step_id, .. }
            | Self::Router { step_id, .. }
            | Self::Supervise { step_id, .. }
            | Self::FanOut { step_id, .. } => step_id,
            Self::Empty => "empty",
        }
    }

    fn kind_token(&self) -> &'static str {
        match self {
            Self::Task { .. } => "task",
            Self::Sequence { .. } => "sequence",
            Self::Router { .. } => "router",
            Self::Supervise { .. } => "supervise",
            Self::FanOut { .. } => "fan_out",
            Self::Empty => "empty",
        }
    }

    fn is_done(&self) -> bool {
        match self {
            Self::Task { controller, .. } => controller.is_done(),
            Self::Sequence { terminal, .. }
            | Self::Router { terminal, .. }
            | Self::Supervise { terminal, .. }
            | Self::FanOut { terminal, .. } => terminal.is_some(),
            Self::Empty => true,
        }
    }
}

// ---------------------------------------------------------------------------
// Cleanup state and derived observation events
// ---------------------------------------------------------------------------

/// Cleanup lifecycle of an instance's owned child runs and reservations. The
/// original failure reason ([`OrchestrationInstance::terminal_error`]) is
/// stored separately: a later successful cancellation drain never overwrites
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CleanupState {
    /// No cleanup needed yet (normal running or clean terminal).
    #[default]
    NotNeeded,
    /// Cancellation requested; active children are still being drained.
    Draining {
        /// Bounded drain advances performed since the request.
        attempts: u64,
    },
    /// Every child terminated and every reservation settled or released.
    Cleaned,
    /// The still-active instance was handed to a managed repository because
    /// the compatibility facade could not finish it in-process.
    HandedOff,
}

impl CleanupState {
    /// Stable wire/evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotNeeded => "not_needed",
            Self::Draining { .. } => "draining",
            Self::Cleaned => "cleaned",
            Self::HandedOff => "handed_off",
        }
    }
}

/// Maximum derived observation events retained per instance. The monotonic
/// event sequence keeps growing after older rows age out, so a client whose
/// cursor falls behind gets an explicit expiry signal rather than a gap.
pub const ORCH_EVENT_RETENTION: usize = 128;
/// Maximum events returned by one incremental observation page.
pub const ORCH_EVENT_PAGE_MAX: usize = 128;

/// One derived, read-only observation row. These rows are projections of the
/// instance's own state transitions, **not** formal journal events; the
/// payload carries `"derived": true` so no client can mistake one for a
/// canonical [`crate::RunRepository`] event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceEvent {
    /// Monotonic 1-based sequence, unique for the instance's life.
    pub seq: u64,
    /// Stable event kind token.
    pub kind: &'static str,
    /// Advance count when the event was recorded.
    pub at_advance: u64,
    /// Kind-specific factual payload.
    pub payload: Value,
}

impl InstanceEvent {
    fn to_json(&self) -> Value {
        let mut map = match self.payload.as_object() {
            Some(object) => object.clone(),
            None => serde_json::Map::new(),
        };
        map.insert("seq".to_owned(), json!(self.seq));
        map.insert("kind".to_owned(), json!(self.kind));
        map.insert("at_advance".to_owned(), json!(self.at_advance));
        map.insert("derived".to_owned(), json!(true));
        map.insert("journal_event".to_owned(), json!(false));
        Value::Object(map)
    }
}

/// A bounded page of derived observation events plus the cursors needed for
/// finite polling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPage {
    /// Rows with sequence strictly greater than the requested cursor.
    pub events: Vec<InstanceEvent>,
    /// Cursor to pass on the next `observe_since` call.
    pub next_cursor: u64,
    /// Oldest sequence still retained (an earlier cursor has expired).
    pub oldest_cursor: u64,
    /// Newest sequence currently recorded.
    pub latest_cursor: u64,
}

impl EventPage {
    /// Stable JSON evidence row; every event is explicitly marked derived.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "events": self.events.iter().map(InstanceEvent::to_json).collect::<Vec<_>>(),
            "next_cursor": self.next_cursor,
            "oldest_cursor": self.oldest_cursor,
            "latest_cursor": self.latest_cursor,
            "derived": true,
            "journal_event": false,
        })
    }
}

/// Read-only projection of one active child run and its live budget position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveChildView {
    /// Logical task step id.
    pub task_id: String,
    /// Semantic role.
    pub role: String,
    /// Agent session running the child.
    pub session_id: String,
    /// Repository run id.
    pub run_id: String,
    /// Reservation backing the child.
    pub reservation_id: String,
    /// Model allowance held by the reservation.
    pub model_reserved: u64,
    /// Tool allowance held by the reservation.
    pub tool_reserved: u64,
}

// ---------------------------------------------------------------------------
// Orchestration instance
// ---------------------------------------------------------------------------

/// Durable multi-agent collaboration coordination context attached only when
/// explicitly prepared or restored under `AF-R34-DURABLE-COLLABORATION-GRANT-001`.
#[derive(Debug, Clone)]
struct DurableCollabRuntime {
    store:
        std::sync::Arc<std::sync::Mutex<crate::durable_collaboration::DurableCollaborationStore>>,
    authority: crate::durable_takeover::R32HostAuthority,
    run_root: std::path::PathBuf,
    outer_session: String,
    project: String,
    owner_generation: u64,
    owner_id: String,
    fence_digest: String,
    shared_budget_revision: u64,
    shared_env_revision: u64,
    delegation_ids: BTreeMap<String, String>,
    fault_point: Option<crate::durable_collaboration::CollabFaultPoint>,
    recovery_blocked_children: BTreeMap<String, String>,
    pending_delegations: BTreeMap<String, crate::durable_collaboration::CollabDelegationFact>,
    child_max_turns_override: Option<u32>,
    hibernated: bool,
}

/// One retained, steppable collaboration. Owns orchestration-layer state
/// only; every run fact stays in the [`AgentRuntime`]/[`crate::RunRepository`].
#[derive(Debug, Clone)]
pub struct OrchestrationInstance {
    instance_id: String,
    execution_id: String,
    document: OrchestrationDocument,
    binding: OrchestrationBinding,
    phase: CollaborationPhase,
    cancel_requested: bool,
    closed: bool,
    advance_count: u64,
    ledger: BudgetLedger,
    sessions: BTreeMap<String, String>,
    drivers: Vec<StepDriver>,
    results: BTreeMap<String, String>,
    reports: Vec<StepReport>,
    /// Every child run ever started, in submission order.
    history: Vec<ChildAttempt>,
    /// First failure reason. It latches and is never overwritten by a later
    /// successful cancellation drain; subsequent errors go in `extra_errors`.
    terminal_error: Option<CompositionError>,
    /// Failure reasons recorded after the first latched one.
    extra_errors: Vec<CompositionError>,
    blocked: bool,
    /// Monotonic submission ordinal, making every reservation id unique
    /// even when the same task id is driven by several controllers
    /// (recovery attempts, failure-route branches).
    submission_seq: u64,
    /// Independent cleanup state, kept apart from the failure reason.
    cleanup: CleanupState,
    /// Bounded derived observation log with a monotonic sequence.
    events: VecDeque<InstanceEvent>,
    /// Ever-increasing event sequence (retention trims rows, not the counter).
    event_seq: u64,
    /// Round34 durable coordination handle (`None` for non-durable instances).
    durable: Option<Box<DurableCollabRuntime>>,
}

/// The bounded result of one advance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceAdvance {
    /// Actions actually performed.
    pub actions: usize,
    /// Phase after the advance.
    pub phase: CollaborationPhase,
    /// Whether any business action progressed.
    pub progressed: bool,
}

impl OrchestrationInstance {
    /// Validates and re-pins the binding, then creates a `Prepared` instance.
    /// No session is opened and no run is prepared here.
    ///
    /// # Errors
    /// [`CompositionError`] on an unsafe identity, a document/binding digest
    /// mismatch or a stale runtime binding.
    pub fn prepare(
        runtime: &AgentRuntime,
        document: OrchestrationDocument,
        binding: OrchestrationBinding,
        execution_id: &str,
        instance_id: &str,
    ) -> Result<Self, CompositionError> {
        if !safe_token(execution_id) || !safe_token(instance_id) {
            return Err(CompositionError::new(
                "orchestration_rejected",
                "execution_id and instance_id must be ascii alphanumeric/dash tokens",
            ));
        }
        if binding.document_digest != document.document_digest {
            return Err(CompositionError::new(
                "orchestration_binding_rejected",
                "binding was sealed for a different document digest",
            ));
        }
        binding.verify(runtime)?;
        let pattern_owned = document.pattern_owned_tasks();
        let mut drivers = Vec::new();
        for step in &document.steps {
            if pattern_owned.contains(&step.id) {
                continue;
            }
            drivers.push(build_driver(&document, step));
        }
        let mut instance = Self {
            instance_id: instance_id.to_owned(),
            execution_id: execution_id.to_owned(),
            ledger: BudgetLedger::new(document.budget.clone()),
            document,
            binding,
            phase: CollaborationPhase::Prepared,
            cancel_requested: false,
            closed: false,
            advance_count: 0,
            sessions: BTreeMap::new(),
            drivers,
            results: BTreeMap::new(),
            reports: Vec::new(),
            history: Vec::new(),
            terminal_error: None,
            extra_errors: Vec::new(),
            blocked: false,
            submission_seq: 0,
            cleanup: CleanupState::NotNeeded,
            events: VecDeque::with_capacity(ORCH_EVENT_RETENTION),
            event_seq: 0,
            durable: None,
        };
        instance.record_event(
            "prepared",
            json!({
                "instance_id": instance_id,
                "execution_id": execution_id,
                "document_digest": instance.document.document_digest,
                "binding_digest": instance.binding.binding_digest,
            }),
        );
        Ok(instance)
    }

    /// Moves a prepared instance into the running phase. Starting opens no
    /// run itself; the first [`Self::advance`] performs the first action.
    /// Re-starting any non-`prepared` instance (including a repeated start) is
    /// rejected.
    pub fn start(&mut self) -> Result<(), CompositionError> {
        self.ensure_open()?;
        if self.phase != CollaborationPhase::Prepared {
            return Err(CompositionError::new(
                "orchestration_instance_phase",
                format!("instance is {} and cannot be started", self.phase.as_str()),
            ));
        }
        self.phase = CollaborationPhase::Running;
        self.record_event("started", json!({}));
        Ok(())
    }

    /// Current collaboration phase.
    #[must_use]
    pub fn phase(&self) -> CollaborationPhase {
        self.phase
    }

    /// Instance id.
    #[must_use]
    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    /// Execution discriminator.
    #[must_use]
    pub fn execution_id(&self) -> &str {
        &self.execution_id
    }

    /// Whether cancellation has been requested (may predate the terminal).
    #[must_use]
    pub fn cancel_requested(&self) -> bool {
        self.cancel_requested
    }

    /// Whether the instance has been closed and released its sessions.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Read-only ledger evidence. No runtime call.
    #[must_use]
    pub fn ledger_view(&self) -> LedgerView {
        self.ledger.view()
    }

    /// Whether any reservation is still open (reserved or bound). Close and
    /// shutdown treat an open reservation like an active child run.
    #[must_use]
    pub fn has_open_reservations(&self) -> bool {
        self.ledger.has_open_reservations()
    }

    /// Committed per-step reports so far.
    pub fn reports(&self) -> &[StepReport] {
        &self.reports
    }

    /// Every child run started by this instance, including recovered and
    /// cancelled attempts.
    pub fn history(&self) -> &[ChildAttempt] {
        &self.history
    }

    /// Terminal failure reason, when the instance failed. The first failure
    /// latches and is never overwritten by later cancellation or cleanup.
    #[must_use]
    pub fn terminal_error(&self) -> Option<&CompositionError> {
        self.terminal_error.as_ref()
    }

    /// Failure reasons recorded after the first latched one.
    pub fn extra_errors(&self) -> &[CompositionError] {
        &self.extra_errors
    }

    /// Independent cleanup state, kept separate from the failure reason.
    #[must_use]
    pub fn cleanup_state(&self) -> CleanupState {
        self.cleanup
    }

    /// Marks the instance as retained by a managed handoff repository. The
    /// instance keeps owning every active child run; the marker only records
    /// that the compatibility facade transferred ownership rather than
    /// dropping local state.
    pub fn mark_handed_off(&mut self) {
        self.cleanup = CleanupState::HandedOff;
        self.record_event("handed_off", json!({}));
    }

    /// Every currently active child run with its reservation slice. Walks the
    /// same controller tree as cancellation and close so no pattern can hide
    /// an owned run.
    #[must_use]
    pub fn active_children(&self) -> Vec<ActiveChildView> {
        fn collect(ctl: &TaskController, out: &mut Vec<ActiveChildView>, ledger: &BudgetLedger) {
            if let Some(branch) = &ctl.route {
                collect(&branch.controller, out, ledger);
            }
            if let TaskState::Active(run) | TaskState::Waiting(run) = &ctl.state {
                let (model_reserved, tool_reserved) = ledger
                    .reservations
                    .get(&run.reservation_id)
                    .map_or((0, 0), |row| (row.model_reserved, row.tool_reserved));
                out.push(ActiveChildView {
                    task_id: ctl.task_id.clone(),
                    role: run.role.clone(),
                    session_id: run.session_id.clone(),
                    run_id: run.run_id.clone(),
                    reservation_id: run.reservation_id.clone(),
                    model_reserved,
                    tool_reserved,
                });
            }
        }
        let mut out = Vec::new();
        for driver in &self.drivers {
            match driver {
                StepDriver::Task { controller, .. } => collect(controller, &mut out, &self.ledger),
                StepDriver::Sequence { controllers, .. } => {
                    for controller in controllers {
                        collect(controller, &mut out, &self.ledger);
                    }
                }
                StepDriver::Router { controller, .. } => {
                    if let Some(controller) = controller {
                        collect(controller, &mut out, &self.ledger);
                    }
                }
                StepDriver::Supervise {
                    active, archive, ..
                } => {
                    for controller in active.iter().chain(archive.iter()) {
                        collect(controller, &mut out, &self.ledger);
                    }
                }
                StepDriver::FanOut { children, .. } => {
                    for controller in children {
                        collect(controller, &mut out, &self.ledger);
                    }
                }
                StepDriver::Empty => {}
            }
        }
        out
    }

    /// Whether this collaboration owns (submitted and retained) the run.
    /// Ownership covers active, settled, recovered and cancelled attempts.
    #[must_use]
    pub fn owns_run(&self, run_id: &str) -> bool {
        self.history.iter().any(|attempt| attempt.run_id == run_id)
    }

    /// Whether this collaboration owns the agent session (opened it for one of
    /// its agent nodes). Observation of another instance's session stays
    /// allowed through read-only run/journal ops.
    #[must_use]
    pub fn owns_session(&self, session_id: &str) -> bool {
        self.sessions.values().any(|id| id == session_id)
            || self
                .history
                .iter()
                .any(|attempt| attempt.session_id == session_id)
    }

    /// The agent sessions this instance opened, keyed by collaboration node.
    #[must_use]
    pub fn sessions(&self) -> &BTreeMap<String, String> {
        &self.sessions
    }

    /// Oldest and newest retained event sequence numbers.
    #[must_use]
    pub fn event_cursors(&self) -> (u64, u64) {
        let oldest = self.events.front().map_or(0, |event| event.seq);
        (oldest, self.event_seq)
    }

    /// Bounded, read-only incremental observation. Returns derived events
    /// whose sequence is strictly greater than `cursor`, at most `limit`
    /// rows. A cursor older than the retained window is an explicit expiry
    /// (the client must re-snapshot); a cursor ahead of the latest returns an
    /// empty page with the same next cursor, so finite polling never blocks.
    /// The call touches no runtime and starts no business action.
    pub fn observe_since(&self, cursor: u64, limit: usize) -> Result<EventPage, CompositionError> {
        let (oldest, latest) = self.event_cursors();
        if cursor > latest {
            return Ok(EventPage {
                events: Vec::new(),
                next_cursor: cursor,
                oldest_cursor: oldest,
                latest_cursor: latest,
            });
        }
        // Expired when at least one trimmed event would have followed the
        // cursor. A cursor immediately before the oldest retained row is still
        // valid: its next event is the window's first row, with no gap.
        if oldest > 0 && cursor + 1 < oldest {
            return Err(CompositionError::new(
                "orchestration_cursor_expired",
                format!(
                    "cursor {cursor} predates the retained event window starting at {oldest}; re-snapshot the instance"
                ),
            ));
        }
        let page_limit = if limit == 0 {
            ORCH_EVENT_PAGE_MAX
        } else {
            limit.min(ORCH_EVENT_PAGE_MAX)
        };
        let events = self
            .events
            .iter()
            .filter(|event| event.seq > cursor)
            .take(page_limit)
            .cloned()
            .collect::<Vec<_>>();
        let next_cursor = events.last().map_or(cursor, |event| event.seq);
        Ok(EventPage {
            events,
            next_cursor,
            oldest_cursor: oldest,
            latest_cursor: latest,
        })
    }

    /// Unified read-only snapshot combining the pure instance inspection
    /// with live, fact-derived run observations from the repository. Every
    /// runtime row is read-only: this method submits nothing and advances
    /// nothing. Active runs expose live consumption and the remaining slice of
    /// their reservation, not only terminal cumulative counts.
    #[must_use]
    pub fn live_snapshot(&self, runtime: &AgentRuntime) -> Value {
        let mut snapshot = self.inspect();
        let active = self.active_children();
        let rows = active
            .iter()
            .map(|child| {
                let observation = observe_run(runtime.repository(), &child.run_id).ok();
                let (live_model, live_tool) = observation
                    .as_ref()
                    .map_or((0u64, 0u64), |obs| {
                        (obs.model_calls as u64, obs.tool_calls as u64)
                    });
                json!({
                    "task_id": child.task_id,
                    "role": child.role,
                    "session_id": child.session_id,
                    "run_id": child.run_id,
                    "reservation_id": child.reservation_id,
                    "lifecycle": observation.as_ref().map(|obs| obs.lifecycle),
                    "status": observation.as_ref().map(|obs| obs.status),
                    "turn_cap_reached": observation.as_ref().is_some_and(|obs| obs.turn_cap_reached),
                    "model_reserved": child.model_reserved,
                    "tool_reserved": child.tool_reserved,
                    "model_used_live": live_model,
                    "tool_used_live": live_tool,
                    "model_remaining": child.model_reserved.saturating_sub(live_model),
                    "tool_remaining": child.tool_reserved.saturating_sub(live_tool),
                })
            })
            .collect::<Vec<_>>();
        if let Some(object) = snapshot.as_object_mut() {
            object.insert("active_children".to_owned(), json!(rows));
            object.insert("cleanup_state".to_owned(), json!(self.cleanup.as_str()));
            object.insert(
                "event_cursors".to_owned(),
                json!({"oldest": self.event_cursors().0, "latest": self.event_cursors().1}),
            );
        }
        snapshot
    }

    /// Performs at most `max_actions` bounded business actions. The argument
    /// must be in `1..=ORCH_MAX_ACTIONS_PER_ADVANCE`: zero would smuggle
    /// implicit work through a clamp and an over-cap value is an illegal work
    /// request, so both are rejected explicitly. Only `running` and `waiting`
    /// instances may advance; a `prepared` instance must be started first, a
    /// `blocked` instance can only be cancelled, and a terminal instance
    /// rejects every further advance. There is no hidden run-to-terminal loop.
    pub fn advance(
        &mut self,
        runtime: &mut AgentRuntime,
        max_actions: usize,
    ) -> Result<InstanceAdvance, CompositionError> {
        self.ensure_open()?;
        if max_actions == 0 || max_actions > ORCH_MAX_ACTIONS_PER_ADVANCE {
            return Err(CompositionError::new(
                "orchestration_invalid_work_amount",
                format!(
                    "max_actions must be in 1..={ORCH_MAX_ACTIONS_PER_ADVANCE}; got {max_actions}"
                ),
            ));
        }
        match self.phase {
            CollaborationPhase::Prepared => {
                return Err(CompositionError::new(
                    "orchestration_instance_not_started",
                    "a prepared instance must be started before it can advance",
                ));
            }
            CollaborationPhase::Blocked => {
                return Err(CompositionError::new(
                    "orchestration_instance_blocked",
                    "the collaboration is blocked by a decisive refusal; cancel it before any further advance",
                ));
            }
            CollaborationPhase::RecoveryBlocked => {
                return Err(CompositionError::new(
                    "orchestration_recovery_blocked",
                    "the collaboration has child runs blocked by Unknown effects or missing recovery authority; resolve explicitly before advancing",
                ));
            }
            CollaborationPhase::CommitBlocked => {
                return Err(CompositionError::new(
                    "orchestration_commit_blocked",
                    "the collaboration entered CommitBlocked; re-derive authority from disk before advancing",
                ));
            }
            phase if phase.is_terminal() => {
                return Err(CompositionError::new(
                    "orchestration_instance_terminal",
                    format!("instance is already {}", phase.as_str()),
                ));
            }
            CollaborationPhase::Running
            | CollaborationPhase::Waiting
            | CollaborationPhase::CleanupPending => {}
            CollaborationPhase::Succeeded
            | CollaborationPhase::Failed
            | CollaborationPhase::Cancelled => unreachable!("terminal phases handled above"),
        }
        let cap = max_actions;
        self.advance_count += 1;
        if self.cancel_requested
            && let CleanupState::Draining { .. } = self.cleanup
        {
            if let CleanupState::Draining { attempts } = self.cleanup {
                self.cleanup = CleanupState::Draining {
                    attempts: attempts.saturating_add(1),
                };
            }
        }
        let mut actions = 0usize;
        let mut progressed = false;
        'outer: while actions < cap {
            let mut pass_progress = false;
            for index in 0..self.drivers.len() {
                if actions >= cap {
                    break 'outer;
                }
                if self.drivers[index].is_done() {
                    continue;
                }
                // Take the driver out so driving it never aliases a mutable
                // borrow of the instance fields it needs to update.
                let mut driver = std::mem::replace(&mut self.drivers[index], StepDriver::Empty);
                let outcome = self.drive_driver(runtime, &mut driver);
                self.drivers[index] = driver;
                match outcome {
                    Ok(Drive::Progressed) => {
                        actions += 1;
                        pass_progress = true;
                        progressed = true;
                    }
                    Ok(Drive::Parked | Drive::Finished) => {}
                    Err(error)
                        if error.code().starts_with("r34_injected_")
                            || error.code().starts_with("r32_injected_") =>
                    {
                        return Err(error);
                    }
                    Err(error) => {
                        let failure = self.fail_latched(error);
                        // A decisive business failure is already fully decided
                        // here: every terminal child was settled, the refusal
                        // fact was latched, and no further business action is
                        // legal. Commit the authoritative failure snapshot
                        // through the current Owner/Fence before returning the
                        // failure, so the persisted phase can never remain at
                        // the previous non-terminal revision.
                        match self.persist_durable_control_snapshot(None) {
                            Ok(()) => return Err(failure),
                            Err(commit_error) => {
                                // The business failure is real but its commit
                                // is not. Fail closed: expose CommitBlocked and
                                // the commit error instead of publishing a
                                // terminal phase that the store rejected.
                                self.phase = CollaborationPhase::CommitBlocked;
                                let _ = self
                                    .persist_durable_control_snapshot(Some(commit_error.code()));
                                return Err(commit_error);
                            }
                        }
                    }
                }
            }
            if !pass_progress {
                break;
            }
        }
        self.recompute_phase(progressed);
        self.record_event(
            "advance",
            json!({
                "actions": actions,
                "progressed": progressed,
                "phase": self.phase.as_str(),
                "advance_count": self.advance_count,
            }),
        );
        self.persist_durable_control_snapshot(None)?;
        Ok(InstanceAdvance {
            actions,
            phase: self.phase,
            progressed,
        })
    }

    /// Requests cooperative cancellation. Already-terminal instances return
    /// their current state unchanged (idempotent). Unbound reservations are
    /// released immediately; active child runs are cancelled on the next
    /// advance, and no new step or child run is activated afterwards. A closed
    /// instance rejects cancellation explicitly. The independent cleanup state
    /// moves to `draining`; any previously latched failure reason is retained.
    pub fn cancel(&mut self) -> Result<Value, CompositionError> {
        self.ensure_open()?;
        // A failed collaboration may still own active child runs (for example
        // a partial fan-out preparation refusal): the owner may cancel that
        // outstanding work, distinguishing the earlier failure fact from the
        // cancellation terminal. Succeeded and already-cancelled instances
        // are stable no-ops.
        let drainable_failure = self.phase == CollaborationPhase::Failed
            && !self.cancel_requested
            && self.has_active_children();
        if !self.phase.is_terminal() || drainable_failure {
            self.cancel_requested = true;
            self.ledger.release_unbound();
            self.phase = if self.durable.is_some() && self.has_active_children() {
                CollaborationPhase::CleanupPending
            } else {
                CollaborationPhase::Waiting
            };
            if !matches!(self.cleanup, CleanupState::HandedOff) {
                self.cleanup = CleanupState::Draining { attempts: 0 };
            }
            self.record_event(
                "cancel_requested",
                json!({
                    "drainable_failure": drainable_failure,
                    "active_children": self.active_children().len(),
                }),
            );
            self.persist_durable_control_snapshot(Some("cancel_requested"))?;
        }
        Ok(self.inspect())
    }

    /// Closes a terminal instance and releases its owned agent sessions.
    /// Closing is rejected unless every child run has terminated **and**
    /// every reservation is settled or released: the top-level phase alone is
    /// never treated as proof that the owned resources are gone.
    pub fn close(&mut self, runtime: &mut AgentRuntime) -> Result<(), CompositionError> {
        self.ensure_open()?;
        if !self.phase.is_terminal() {
            return Err(CompositionError::new(
                "orchestration_not_terminal",
                "only a terminal collaboration can be closed",
            ));
        }
        if self.has_active_children() {
            return Err(CompositionError::new(
                "orchestration_active_children",
                "cannot close while active child runs remain; cancel and drain them first",
            ));
        }
        if self.ledger.has_open_reservations() {
            return Err(CompositionError::new(
                "orchestration_open_reservations",
                "cannot close while reservations remain open; settle or release them first",
            ));
        }
        let sessions = self.sessions.values().cloned().collect::<Vec<_>>();
        for session_id in sessions {
            // Terminal instances hold no running task; close_session still
            // cancels defensively and rejects later submissions.
            runtime.close_session(&session_id)?;
        }
        self.closed = true;
        if matches!(self.cleanup, CleanupState::Draining { .. }) {
            self.cleanup = CleanupState::Cleaned;
        }
        self.record_event("closed", json!({}));
        if self.durable.is_some() {
            let reason = if self.phase == CollaborationPhase::Cancelled {
                "cancelled_close"
            } else {
                "terminal_close"
            };
            let _ = self.persist_durable_control_snapshot(None);
            let _ = self.record_durable_owner_release(reason, json!([]));
        }
        Ok(())
    }

    /// Builds the compatibility report consumed by the legacy `execute` path.
    #[must_use]
    pub fn report(&self) -> OrchestrationReport {
        let terminal = match self.phase {
            CollaborationPhase::Succeeded => "succeeded",
            CollaborationPhase::Failed => "failed",
            CollaborationPhase::Cancelled => "cancelled",
            CollaborationPhase::Blocked => "blocked",
            CollaborationPhase::RecoveryBlocked => "recovery_blocked",
            CollaborationPhase::CommitBlocked => "commit_blocked",
            CollaborationPhase::CleanupPending => "cleanup_pending",
            CollaborationPhase::Waiting | CollaborationPhase::Running => "running",
            CollaborationPhase::Prepared => "prepared",
        };
        OrchestrationReport {
            document_digest: self.document.document_digest.clone(),
            binding_digest: self.binding.binding_digest.clone(),
            execution_id: self.execution_id.clone(),
            steps: self.reports.clone(),
            terminal: terminal.to_owned(),
            ledger: self.ledger.view(),
        }
    }

    fn ensure_open(&self) -> Result<(), CompositionError> {
        if self.closed {
            return Err(CompositionError::new(
                "orchestration_instance_closed",
                "the collaboration instance has been closed",
            ));
        }
        Ok(())
    }

    fn fail(&mut self, error: CompositionError) -> CompositionError {
        self.fail_latched(error)
    }

    /// Moves the instance to `failed` while latching the *first* failure
    /// reason. Later failures are retained in `extra_errors` instead of
    /// overwriting the original, so a subsequent cancellation drain can never
    /// erase the root-cause fact.
    fn fail_latched(&mut self, error: CompositionError) -> CompositionError {
        self.phase = CollaborationPhase::Failed;
        if self.terminal_error.is_none() {
            self.terminal_error = Some(error.clone());
        } else if Some(&error) != self.terminal_error.as_ref() {
            self.extra_errors.push(error.clone());
        }
        self.record_event(
            "failure",
            json!({
                "code": error.code(),
                "message": error.message(),
            }),
        );
        error
    }

    /// Appends a derived observation row, trimming the oldest retained rows to
    /// the bounded retention window. The monotonic sequence never resets.
    fn record_event(&mut self, kind: &'static str, payload: Value) {
        self.event_seq += 1;
        self.events.push_back(InstanceEvent {
            seq: self.event_seq,
            kind,
            at_advance: self.advance_count,
            payload,
        });
        while self.events.len() > ORCH_EVENT_RETENTION {
            self.events.pop_front();
        }
    }

    // -- driver dispatch ----------------------------------------------------

    fn drive_driver(
        &mut self,
        runtime: &mut AgentRuntime,
        driver: &mut StepDriver,
    ) -> Result<Drive, CompositionError> {
        match driver {
            StepDriver::Task { controller, .. } => self.drive_task_driver(runtime, controller),
            StepDriver::Sequence {
                step_id,
                chain,
                index,
                depth,
                carry,
                controllers,
                terminal,
                report_pushed,
                ..
            } => self.drive_sequence(
                runtime,
                chain,
                index,
                *depth,
                carry,
                controllers,
                terminal,
                report_pushed,
                step_id,
            ),
            StepDriver::Router {
                step_id,
                routes,
                default,
                entry,
                depth,
                selected,
                controller,
                terminal,
                report_pushed,
                ..
            } => self.drive_router(
                runtime,
                routes,
                default,
                entry.clone(),
                *depth,
                selected,
                controller,
                terminal,
                report_pushed,
                step_id,
            ),
            StepDriver::Supervise {
                step_id,
                worker,
                reviewer,
                max_recoveries,
                depth,
                entry,
                attempt,
                phase,
                active,
                archive,
                last_worker,
                terminal,
                report_pushed,
                ..
            } => self.drive_supervise(
                runtime,
                worker.clone(),
                reviewer.clone(),
                *max_recoveries,
                *depth,
                entry.clone(),
                attempt,
                phase,
                active,
                archive,
                last_worker,
                terminal,
                report_pushed,
                step_id,
            ),
            StepDriver::FanOut {
                step_id,
                assignments,
                children,
                cursor,
                terminal,
                report_pushed,
                ..
            } => self.drive_fanout(
                runtime,
                assignments,
                children,
                cursor,
                terminal,
                report_pushed,
                step_id,
            ),
            StepDriver::Empty => Ok(Drive::Finished),
        }
    }

    // -- task controller ----------------------------------------------------

    fn drive_task_driver(
        &mut self,
        runtime: &mut AgentRuntime,
        ctl: &mut TaskController,
    ) -> Result<Drive, CompositionError> {
        // A failure-route branch owns the controller until it terminates.
        if let Some(branch) = ctl.route.as_mut() {
            let drive = self.drive_task_driver(runtime, &mut branch.controller)?;
            if branch.controller.is_done() && !branch.report_pushed {
                self.push_task_report(&mut branch.controller);
                branch.report_pushed = true;
                let branch_terminal = branch
                    .controller
                    .terminal
                    .clone()
                    .expect("branch terminal present");
                ctl.terminal = Some(branch_terminal);
                ctl.state = TaskState::Done;
                self.push_task_report(ctl);
                return Ok(Drive::Finished);
            }
            return Ok(drive);
        }
        match &ctl.state {
            TaskState::Done => Ok(Drive::Finished),
            TaskState::Pending => self.submit_child(runtime, ctl),
            TaskState::Active(_) | TaskState::Waiting(_) => self.advance_child(runtime, ctl),
        }
    }

    fn submit_child(
        &mut self,
        runtime: &mut AgentRuntime,
        ctl: &mut TaskController,
    ) -> Result<Drive, CompositionError> {
        if self.cancel_requested {
            ctl.terminal = Some(cancelled_terminal());
            ctl.state = TaskState::Done;
            self.push_task_report(ctl);
            return Ok(Drive::Finished);
        }
        // Resolve input with no entry-input fallback.
        let mut text = match self.resolve_input(&ctl.input) {
            Ok(text) => text,
            Err(missing) => {
                // A still-active upstream parks; a terminal/unknown upstream
                // is an explicit dependency failure.
                return match self.upstream_outcome(&missing) {
                    Some(outcome) if matches!(outcome.as_str(), "succeeded") => Ok(Drive::Parked),
                    Some(_) => {
                        ctl.terminal = Some(TaskTerminal {
                            outcome: "failed".to_owned(),
                            result: None,
                            error: Some(format!(
                                "required upstream output {missing} is unavailable; entry input is not a substitute"
                            )),
                        });
                        ctl.state = TaskState::Done;
                        self.push_task_report(ctl);
                        Ok(Drive::Finished)
                    }
                    None => Ok(Drive::Parked),
                };
            }
        };
        // Named upstream bindings are composed into one deterministic handoff
        // document. Every bound producer must be terminal with a result; an
        // active producer parks the task and a failed one fails it through the
        // same dependency rules as the primary input.
        if !ctl.extra_inputs.is_empty() {
            let mut inputs = std::collections::BTreeMap::new();
            for named in &ctl.extra_inputs {
                let Some(value) = self.results.get(&named.from) else {
                    return match self.upstream_outcome(&named.from) {
                        Some(outcome) if matches!(outcome.as_str(), "succeeded") => {
                            Ok(Drive::Parked)
                        }
                        Some(_) => {
                            ctl.terminal = Some(TaskTerminal {
                                outcome: "failed".to_owned(),
                                result: None,
                                error: Some(format!(
                                    "required named input {} from {} is unavailable",
                                    named.name, named.from
                                )),
                            });
                            ctl.state = TaskState::Done;
                            self.push_task_report(ctl);
                            Ok(Drive::Finished)
                        }
                        None => Ok(Drive::Parked),
                    };
                };
                inputs.insert(named.name.clone(), value.clone());
            }
            text = crate::orchestration::compose_named_handoff(&text, &inputs);
        }
        let text = if ctl.attempts.is_empty() {
            text
        } else {
            format!("{text} [edge recovery {}]", ctl.attempts.len())
        };
        let handoff = self.project_visible_handoff(runtime, ctl, &text)?;
        // Admission attempt only: cap refusals here consume no real
        // delegation/task slot, so admission attempts stay distinguishable
        // from started runs.
        if self.durable.is_some()
            && self.history.len() >= crate::durable_collaboration::MAX_DURABLE_COLLAB_CHILD_RUNS
        {
            return Err(self.fail(CompositionError::new(
                "r34_collab_resource_limit",
                format!(
                    "durable collaboration reached max {} child runs",
                    crate::durable_collaboration::MAX_DURABLE_COLLAB_CHILD_RUNS
                ),
            )));
        }
        self.ledger.reserve(ctl.depth).map_err(|e| self.fail(e))?;
        let attempt_no = ctl.attempts.len() + 1;
        let resumed_delegation = self
            .durable
            .as_mut()
            .and_then(|dur| dur.pending_delegations.remove(&ctl.task_id));
        let (reservation_id, model_allowance, tool_allowance, reused_seq) =
            if let Some(del) = &resumed_delegation {
                self.submission_seq = self.submission_seq.max(del.submission_seq);
                let (m, t) = if self.ledger.reservations.contains_key(&del.reservation_id) {
                    let row = &self.ledger.reservations[&del.reservation_id];
                    (row.model_reserved, row.tool_reserved)
                } else {
                    self.ledger
                        .reserve_allowance(
                            &del.reservation_id,
                            Some(del.model_allowance),
                            Some(del.tool_allowance),
                        )
                        .map_err(|e| self.fail(e))?
                };
                (del.reservation_id.clone(), m, t, del.submission_seq)
            } else {
                self.submission_seq += 1;
                let res_id = format!(
                    "{}:{}:a{}:s{}",
                    self.instance_id, ctl.task_id, attempt_no, self.submission_seq
                );
                let (want_model, want_tool) =
                    Self::child_budget_wants(runtime, &self.binding, &ctl.node);
                let (m, t) = self
                    .ledger
                    .reserve_allowance(&res_id, want_model, want_tool)
                    .map_err(|e| self.fail(e))?;
                (res_id, m, t, self.submission_seq)
            };
        let max_turns = self.document.budget.max_turns_per_run;
        let session_id = match self.session_for(runtime, &ctl.node) {
            Ok(id) => id,
            Err(error) => {
                let _ = self.ledger.release_reservation(&reservation_id);
                return Err(self.fail(error));
            }
        };
        let target_instance = match self.binding.instance_of(&ctl.node) {
            Ok(id) => id.to_owned(),
            Err(error) => {
                let _ = self.ledger.release_reservation(&reservation_id);
                return Err(self.fail(error));
            }
        };
        let mut durable_delegation_id: Option<String> = None;
        let mut explicit_run_id: Option<String> = None;
        if let Some(dur) = self.durable.as_mut() {
            let (del_id, child_run_id) = if let Some(del) = &resumed_delegation {
                (del.delegation_id.clone(), del.child_run_id.clone())
            } else {
                let del_id = crate::durable_collaboration::deterministic_delegation_id(
                    &self.instance_id,
                    &self.execution_id,
                    &ctl.task_id,
                    attempt_no,
                    reused_seq,
                );
                let child_run_id = crate::durable_collaboration::deterministic_child_run_id(
                    &dur.outer_session,
                    &dur.project,
                    &self.instance_id,
                    &self.execution_id,
                    &del_id,
                );
                (del_id, child_run_id)
            };
            let input_digest = crate::durable_run::fact_digest(&handoff.text);
            let content_digest =
                crate::durable_collaboration::CollabDelegationFact::compute_content_digest(
                    &self.instance_id,
                    &ctl.task_id,
                    &ctl.task_id,
                    &ctl.node,
                    &ctl.role,
                    attempt_no,
                    &target_instance,
                    &child_run_id,
                    &reservation_id,
                    &input_digest,
                    model_allowance,
                    tool_allowance,
                    max_turns,
                );
            let fact = crate::durable_collaboration::CollabFact::DelegationRecord(
                crate::durable_collaboration::CollabDelegationFact {
                    delegation_id: del_id.clone(),
                    instance_id: self.instance_id.clone(),
                    parent_run_id: None,
                    step_id: ctl.task_id.clone(),
                    task_id: ctl.task_id.clone(),
                    node: ctl.node.clone(),
                    role: ctl.role.clone(),
                    attempt_no,
                    submission_seq: reused_seq,
                    target_instance_id: target_instance.clone(),
                    target_session_id: session_id.clone(),
                    child_run_id: child_run_id.clone(),
                    reservation_id: reservation_id.clone(),
                    depth: ctl.depth,
                    input_text: handoff.text.clone(),
                    input_digest,
                    model_allowance,
                    tool_allowance,
                    max_turns,
                    content_digest,
                },
            );
            let record_res = dur
                .store
                .lock()
                .map_err(|_| {
                    CompositionError::new(
                        "r34_collab_store_poisoned",
                        "collaboration store poisoned",
                    )
                })
                .and_then(|mut store| store.record(fact));
            if let Err(error) = record_res {
                let _ = self.ledger.release_reservation(&reservation_id);
                return Err(self.fail(error));
            }
            if dur.fault_point
                == Some(crate::durable_collaboration::CollabFaultPoint::BeforeChildCreate)
            {
                dur.fault_point = None;
                return Err(CompositionError::new(
                    "r34_injected_before_child_create",
                    format!(
                        "injected fault after recording delegation {del_id} and before creating child run {child_run_id}"
                    ),
                ));
            }
            durable_delegation_id = Some(del_id);
            explicit_run_id = Some(child_run_id);
        }
        let budget = collaboration_budget(model_allowance, tool_allowance, u64::from(max_turns));
        let submit = runtime.submit_delegation_to_session_with_run_id(
            &session_id,
            &target_instance,
            &session_id,
            &handoff.text,
            budget,
            explicit_run_id.as_deref(),
        );
        let submission = match submit {
            Ok(submission) => submission,
            Err(error) => {
                // The run never started: release the held slice safely. The
                // admission attempt is recorded but no start slot was used.
                let _ = self.ledger.release_reservation(&reservation_id);
                return Err(self.fail(error));
            }
        };
        if let Some(dur) = self.durable.as_mut()
            && dur.fault_point
                == Some(crate::durable_collaboration::CollabFaultPoint::AfterChildCreateBeforeBind)
        {
            dur.fault_point = None;
            return Err(CompositionError::new(
                "r34_injected_after_child_create_before_bind",
                format!(
                    "injected fault after creating child run {} and before binding coordination projection",
                    submission.target_run
                ),
            ));
        }
        // The run exists in the runtime from here on. A bind failure must not
        // orphan it: cancel cooperatively before failing the collaboration.
        if let Err(error) = self
            .ledger
            .bind_reservation(&reservation_id, &submission.target_run)
        {
            let _ = runtime.cancel_supervised_task(
                &submission.target_session,
                &submission.target_run,
                &self.instance_id,
            );
            let _ = self.ledger.release_reservation(&reservation_id);
            return Err(self.fail(error));
        }
        // From this point the run is collaboration-owned: this instance is its
        // only legal coordinator for advancement, cancellation and cleanup.
        runtime.register_supervised_run(
            &submission.target_run,
            &self.instance_id,
            &submission.target_session,
        );
        // Bound run: this is the real start, the only point a delegation/task
        // slot is consumed. Every started run now has a budget owner.
        self.ledger.commit_start(ctl.depth);
        if let (Some(dur), Some(del_id)) = (self.durable.as_mut(), durable_delegation_id) {
            let bound = crate::durable_collaboration::CollabFact::DelegationBound(
                crate::durable_collaboration::CollabDelegationBoundFact {
                    delegation_id: del_id.clone(),
                    instance_id: self.instance_id.clone(),
                    child_run_id: submission.target_run.clone(),
                    child_store_identity: crate::durable_run::store_identity_for(
                        &submission.target_run,
                    ),
                    child_owner_generation: 1,
                    reservation_id: reservation_id.clone(),
                },
            );
            dur.delegation_ids
                .insert(submission.target_run.clone(), del_id);
            let record_res = dur
                .store
                .lock()
                .map_err(|_| {
                    CompositionError::new(
                        "r34_collab_store_poisoned",
                        "collaboration store poisoned",
                    )
                })
                .and_then(|mut store| store.record(bound));
            if let Err(error) = record_res {
                return Err(self.fail(error));
            }
        }
        let active = ActiveRun {
            run_id: submission.target_run.clone(),
            session_id: submission.target_session.clone(),
            reservation_id: reservation_id.clone(),
            delegation_seq: submission.seq,
            attempt_no,
            role: ctl.role.clone(),
        };
        self.record_event(
            "child_submitted",
            json!({
                "task_id": ctl.task_id,
                "role": ctl.role,
                "attempt_no": attempt_no,
                "session_id": active.session_id,
                "run_id": active.run_id,
                "reservation_id": reservation_id,
                "delegation_seq": active.delegation_seq,
                "model_allowance": model_allowance,
                "tool_allowance": tool_allowance,
                "context_projection": {
                    "included_sources": handoff.included_sources,
                    "omitted_sources": handoff.omitted_sources,
                },
            }),
        );
        self.history.push(ChildAttempt {
            task_id: ctl.task_id.clone(),
            role: ctl.role.clone(),
            attempt_no,
            session_id: active.session_id.clone(),
            run_id: active.run_id.clone(),
            reservation_id,
            delegation_seq: active.delegation_seq,
            terminal: None,
            result: None,
            error: None,
            model_used: 0,
            tool_used: 0,
        });
        ctl.attempts.push(ChildAttempt {
            task_id: ctl.task_id.clone(),
            role: ctl.role.clone(),
            attempt_no,
            session_id: active.session_id.clone(),
            run_id: active.run_id.clone(),
            reservation_id: active.reservation_id.clone(),
            delegation_seq: active.delegation_seq,
            terminal: None,
            result: None,
            error: None,
            model_used: 0,
            tool_used: 0,
        });
        ctl.state = TaskState::Active(active);
        Ok(Drive::Progressed)
    }

    fn advance_child(
        &mut self,
        runtime: &mut AgentRuntime,
        ctl: &mut TaskController,
    ) -> Result<Drive, CompositionError> {
        let active = match &ctl.state {
            TaskState::Active(active) | TaskState::Waiting(active) => active.clone(),
            _ => return Ok(Drive::Finished),
        };
        let max_turns = self
            .durable
            .as_ref()
            .and_then(|d| d.child_max_turns_override)
            .unwrap_or(self.document.budget.max_turns_per_run)
            .min(self.document.budget.max_turns_per_run);
        // Supervised advancement: this instance is the run's registered owner,
        // so the plain Automatic entries refuse it and the coordinator path
        // below is the only legal advancement route.
        let progress = if self.cancel_requested {
            runtime
                .cancel_supervised_task(&active.session_id, &active.run_id, &self.instance_id)
                .map_err(|e| self.fail(e))?
        } else {
            match runtime.advance_supervised_task(
                &active.session_id,
                &active.run_id,
                &self.instance_id,
                max_turns,
            ) {
                Ok(progress) => progress,
                Err(error) if error.code().starts_with("r32_injected_") => {
                    return Err(error);
                }
                Err(error)
                    if error.code().contains("commit_blocked")
                        || error.code() == "disk_committed_memory_publish_failed" =>
                {
                    self.phase = CollaborationPhase::CommitBlocked;
                    let _ = self.persist_durable_control_snapshot(Some(error.code()));
                    return Err(error);
                }
                Err(error) => return Err(self.fail(error)),
            }
        };
        let Some(terminal) = progress.terminal else {
            if progress.turn_cap_reached {
                // Genuinely parked at the run's committed-turn cap. No busy
                // polling: the next explicit advance resumes it. A decisive
                // pre-dispatch refusal blocks rather than waits.
                ctl.state = TaskState::Waiting(active.clone());
                if let Ok(observation) = observe_run(runtime.repository(), &active.run_id)
                    && observation.lifecycle == LC_BUDGET_BLOCKED
                {
                    self.blocked = true;
                }
                return Ok(Drive::Parked);
            }
            // The bounded batch ended without a terminal and without a turn
            // cap: another bounded advance is productive work, so the batch
            // counts as one action and the run stays active.
            ctl.state = TaskState::Active(active);
            return Ok(Drive::Progressed);
        };
        self.settle_attempt(runtime, ctl, &active, &terminal)?;
        Ok(Drive::Progressed)
    }

    fn settle_attempt(
        &mut self,
        runtime: &mut AgentRuntime,
        ctl: &mut TaskController,
        active: &ActiveRun,
        terminal: &str,
    ) -> Result<(), CompositionError> {
        if let Some(dur) = self.durable.as_mut()
            && dur.fault_point
                == Some(
                    crate::durable_collaboration::CollabFaultPoint::AfterChildTerminalBeforeSettlement,
                )
        {
            dur.fault_point = None;
            return Err(CompositionError::new(
                "r34_injected_after_child_terminal_before_settlement",
                format!(
                    "injected fault after child run {} reached terminal ({terminal}) and before settlement",
                    active.run_id
                ),
            ));
        }
        // Metering basis: every InvocationObservation row means a handler was
        // entered, whatever its outcome. Pre-admission refusals have no row.
        let (model_used, tool_used, budget_refused, child_journal_turns) = {
            let report = runtime
                .repository()
                .report(&active.run_id)
                .map_err(|e| self.fail(e))?;
            let model = (report
                .invocations
                .iter()
                .filter(|invocation| invocation.role == "agent")
                .count() as u64)
                .max(report.budget_observation.model_calls as u64);
            let tool = (report
                .invocations
                .iter()
                .filter(|invocation| invocation.role == "tool")
                .count() as u64)
                .max(report.budget_observation.tool_calls as u64);
            (
                model,
                tool,
                !report.budget_refusals.is_empty(),
                report.turns,
            )
        };
        // Settlement records the actual committed facts. An over-reservation
        // violation is retained rather than returned early: the run is already
        // terminal, so its bookkeeping still completes below before the
        // latched violation fails the collaboration.
        let settlement = self.ledger.settle_reservation(
            &active.reservation_id,
            &active.run_id,
            model_used,
            tool_used,
        );
        if let Err(error) = &settlement
            && error.code() == "orchestration_budget_integrity_violation"
        {
            self.record_event(
                "integrity_violation",
                json!({
                    "run_id": active.run_id,
                    "reservation_id": active.reservation_id,
                    "model_used": model_used,
                    "tool_used": tool_used,
                    "message": error.message(),
                }),
            );
        }
        runtime
            .refresh_delegation(&active.session_id, &active.run_id)
            .map_err(|e| self.fail(e))?;
        let (result, error) = {
            let session = runtime.session(&active.session_id).ok_or_else(|| {
                self.fail(CompositionError::new(
                    "agent_session_unknown",
                    active.session_id.clone(),
                ))
            })?;
            let task = session.tasks.get(&active.run_id).ok_or_else(|| {
                self.fail(CompositionError::new(
                    "agent_task_unknown",
                    active.run_id.clone(),
                ))
            })?;
            (task.result.clone(), task.error.clone())
        };
        for attempt in self.history.iter_mut().chain(ctl.attempts.iter_mut()) {
            if attempt.run_id == active.run_id {
                attempt.terminal = Some(terminal.to_owned());
                attempt.result.clone_from(&result);
                attempt.error.clone_from(&error);
                attempt.model_used = model_used;
                attempt.tool_used = tool_used;
            }
        }
        self.record_event(
            "child_settled",
            json!({
                "task_id": ctl.task_id,
                "run_id": active.run_id,
                "reservation_id": active.reservation_id,
                "terminal": terminal,
                "model_used": model_used,
                "tool_used": tool_used,
            }),
        );
        let late_after_cancel = self.cancel_requested && terminal != "cancelled";
        if let Some(dur) = self.durable.as_mut() {
            let del_id = dur
                .delegation_ids
                .get(&active.run_id)
                .cloned()
                .unwrap_or_else(|| {
                    crate::durable_collaboration::deterministic_delegation_id(
                        &self.instance_id,
                        &self.execution_id,
                        &ctl.task_id,
                        active.attempt_no,
                        self.submission_seq,
                    )
                });
            let result_digest = crate::durable_run::fact_digest(result.as_deref().unwrap_or(""));
            let shared_rev = crate::durable_budget::DurableSharedBudgetStore::open(
                &dur.authority,
                &dur.outer_session,
                &dur.project,
            )
            .map_or(dur.shared_budget_revision, |s| s.revision());
            dur.shared_budget_revision = shared_rev;
            let fact = crate::durable_collaboration::CollabFact::Settlement(
                crate::durable_collaboration::CollabSettlementFact {
                    delegation_id: del_id,
                    instance_id: self.instance_id.clone(),
                    child_run_id: active.run_id.clone(),
                    reservation_id: active.reservation_id.clone(),
                    terminal_outcome: terminal.to_owned(),
                    result_text: result.clone(),
                    result_digest,
                    error: error.clone(),
                    model_used,
                    tool_used,
                    child_journal_turns,
                    shared_budget_revision: shared_rev,
                    late_after_cancel,
                },
            );
            let record_res = dur
                .store
                .lock()
                .map_err(|_| {
                    CompositionError::new(
                        "r34_collab_store_poisoned",
                        "collaboration store poisoned",
                    )
                })
                .and_then(|mut store| store.record(fact));
            if let Err(err) = record_res {
                return Err(self.fail(err));
            }
            if dur.fault_point
                == Some(
                    crate::durable_collaboration::CollabFaultPoint::AfterSettlementBeforeStepPublish,
                )
            {
                dur.fault_point = None;
                return Err(CompositionError::new(
                    "r34_injected_after_settlement_before_step_publish",
                    format!(
                        "injected fault after settling child run {} and before publishing coordination step",
                        active.run_id
                    ),
                ));
            }
        }
        if late_after_cancel {
            ctl.terminal = Some(TaskTerminal {
                outcome: "cancelled".to_owned(),
                result: None,
                error: Some("late completion observed after cancellation requested".to_owned()),
            });
            ctl.state = TaskState::Done;
            self.push_task_report(ctl);
        } else {
            match terminal {
                "succeeded" => {
                    if let Some(value) = &result {
                        self.results.insert(ctl.task_id.clone(), value.clone());
                    }
                    ctl.terminal = Some(TaskTerminal {
                        outcome: "succeeded".to_owned(),
                        result,
                        error: None,
                    });
                    ctl.state = TaskState::Done;
                    self.push_task_report(ctl);
                }
                "cancelled" => {
                    ctl.terminal = Some(TaskTerminal {
                        outcome: "cancelled".to_owned(),
                        result,
                        error,
                    });
                    ctl.state = TaskState::Done;
                    self.push_task_report(ctl);
                }
                _ => {
                    // A pre-dispatch refusal against the shared envelope is the
                    // decisive root cause: surface it explicitly instead of
                    // continuing as though a later delegation might succeed.
                    if budget_refused && !self.cancel_requested {
                        // The child run itself is already terminal and settled:
                        // finalize the controller so no terminal child is ever
                        // mistaken for still-active owned work, then fail the
                        // collaboration with the refusal as the root cause.
                        ctl.terminal = Some(TaskTerminal {
                            outcome: "failed".to_owned(),
                            result,
                            error: Some(format!(
                                "child run {} was refused by the shared invocation envelope",
                                active.run_id
                            )),
                        });
                        ctl.state = TaskState::Done;
                        self.push_task_report(ctl);
                        let error = self.fail(CompositionError::new(
                            "orchestration_budget_exhausted",
                            format!(
                                "child run {} was refused by the shared invocation envelope",
                                active.run_id
                            ),
                        ));
                        return Err(error);
                    }
                    self.apply_failure_policy(
                        ctl,
                        error.unwrap_or_else(|| format!("run reached terminal outcome {terminal}")),
                    );
                }
            }
        }
        // A latched integrity violation fails the collaboration after all
        // terminal bookkeeping is committed; the actual overage fact stays on
        // the reservation row and the ledger integrity state.
        settlement.map_err(|e| self.fail_latched(e))?;
        Ok(())
    }

    fn apply_failure_policy(&mut self, ctl: &mut TaskController, error: String) {
        let Some(policy) = failure_policy_for(&self.document, &ctl.task_id) else {
            ctl.terminal = Some(TaskTerminal {
                outcome: "failed".to_owned(),
                result: None,
                error: Some(error),
            });
            ctl.state = TaskState::Done;
            self.push_task_report(ctl);
            return;
        };
        match policy {
            FailurePolicy::Retry(limit) if ctl.attempts.len() <= limit => {
                // A bounded retry: a fresh run and reservation next advance,
                // while the failed attempt identity stays in the history.
                ctl.state = TaskState::Pending;
            }
            FailurePolicy::Route(branch_step) => {
                let node = node_of_step(&self.document, &branch_step).to_owned();
                let branch = TaskController::new(
                    branch_step,
                    node,
                    ctl.depth + 1,
                    "route-branch".to_owned(),
                    ControllerInput::Explicit(error),
                    true,
                );
                ctl.route = Some(RouteBranch {
                    controller: Box::new(branch),
                    report_pushed: false,
                });
            }
            FailurePolicy::Abort | FailurePolicy::Retry(_) => {
                ctl.terminal = Some(TaskTerminal {
                    outcome: "failed".to_owned(),
                    result: None,
                    error: Some(error),
                });
                ctl.state = TaskState::Done;
                self.push_task_report(ctl);
            }
        }
    }

    fn push_task_report(&mut self, ctl: &mut TaskController) {
        if !ctl.emits_report || ctl.report_pushed {
            return;
        }
        let Some(terminal) = ctl.terminal.clone() else {
            return;
        };
        let run_ids = ctl
            .attempts
            .iter()
            .map(|attempt| attempt.run_id.clone())
            .collect::<Vec<_>>();
        let delegation_seqs = ctl
            .attempts
            .iter()
            .map(|attempt| attempt.delegation_seq)
            .collect::<Vec<_>>();
        self.reports.push(StepReport {
            step_id: ctl.task_id.clone(),
            kind: "task".to_owned(),
            terminal: terminal.outcome,
            run_ids,
            delegation_seqs,
            result: terminal.result,
            error: terminal.error,
        });
        ctl.report_pushed = true;
    }

    // -- pattern drivers ----------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn drive_sequence(
        &mut self,
        runtime: &mut AgentRuntime,
        chain: &[String],
        index: &mut usize,
        depth: u64,
        carry: &mut String,
        controllers: &mut Vec<TaskController>,
        terminal: &mut Option<TaskTerminal>,
        report_pushed: &mut bool,
        step_id: &str,
    ) -> Result<Drive, CompositionError> {
        if terminal.is_some() {
            return Ok(Drive::Finished);
        }
        if controllers.len() <= *index {
            let task_id = chain[*index].clone();
            let node = node_of_step(&self.document, &task_id).to_owned();
            controllers.push(TaskController::new(
                task_id,
                node,
                depth + *index as u64,
                "sequence".to_owned(),
                ControllerInput::Explicit(carry.clone()),
                true,
            ));
        }
        let controller = controllers
            .last_mut()
            .expect("sequence controller exists for the active index");
        let drive = self.drive_task_driver(runtime, controller)?;
        if controller.is_done() {
            let outcome = controller
                .terminal
                .clone()
                .expect("finished controller carries a terminal");
            if outcome.outcome == "succeeded" {
                match outcome.result {
                    Some(result) => {
                        *carry = result;
                        *index += 1;
                        if *index == chain.len() {
                            *terminal = Some(TaskTerminal {
                                outcome: "succeeded".to_owned(),
                                result: Some(carry.clone()),
                                error: None,
                            });
                        }
                    }
                    None => {
                        *terminal = Some(TaskTerminal {
                            outcome: "failed".to_owned(),
                            result: None,
                            error: Some(
                                "sequence step succeeded without a result output".to_owned(),
                            ),
                        });
                    }
                }
            } else {
                *terminal = Some(outcome);
            }
        }
        if let Some(outcome) = terminal.clone()
            && !*report_pushed
        {
            self.reports.push(StepReport {
                step_id: step_id.to_owned(),
                kind: "sequence".to_owned(),
                terminal: outcome.outcome,
                run_ids: Vec::new(),
                delegation_seqs: Vec::new(),
                result: outcome.result,
                error: outcome.error,
            });
            *report_pushed = true;
        }
        Ok(drive)
    }

    #[allow(clippy::too_many_arguments)]
    fn drive_router(
        &mut self,
        runtime: &mut AgentRuntime,
        routes: &[crate::orchestration::RouteDecl],
        default: &str,
        entry: String,
        depth: u64,
        selected: &mut Option<String>,
        controller: &mut Option<TaskController>,
        terminal: &mut Option<TaskTerminal>,
        report_pushed: &mut bool,
        step_id: &str,
    ) -> Result<Drive, CompositionError> {
        if terminal.is_some() {
            return Ok(Drive::Finished);
        }
        if selected.is_none() {
            let lowered = entry.to_lowercase();
            let target = routes
                .iter()
                .find(|rule| lowered.contains(&rule.keyword.to_lowercase()))
                .map_or(default, |rule| rule.target.as_str());
            *selected = Some(target.to_owned());
            let node = node_of_step(&self.document, target).to_owned();
            *controller = Some(TaskController::new(
                target.to_owned(),
                node,
                depth,
                "router-branch".to_owned(),
                ControllerInput::Explicit(entry),
                true,
            ));
        }
        let branch = controller.as_mut().expect("router branch selected");
        let drive = self.drive_task_driver(runtime, branch)?;
        if branch.is_done() {
            // The router terminal is the real branch terminal: a failing
            // selected branch fails the router, and unselected branches never
            // receive a run.
            let outcome = branch
                .terminal
                .clone()
                .expect("router branch carries a terminal");
            *terminal = Some(outcome.clone());
            if !*report_pushed {
                self.reports.push(StepReport {
                    step_id: step_id.to_owned(),
                    kind: "router".to_owned(),
                    terminal: outcome.outcome,
                    run_ids: Vec::new(),
                    delegation_seqs: Vec::new(),
                    result: outcome.result,
                    error: outcome.error,
                });
                *report_pushed = true;
            }
        }
        Ok(drive)
    }

    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)]
    fn drive_supervise(
        &mut self,
        runtime: &mut AgentRuntime,
        worker: String,
        reviewer: String,
        max_recoveries: usize,
        depth: u64,
        entry: String,
        attempt: &mut usize,
        phase: &mut SupPhase,
        active: &mut Option<TaskController>,
        archive: &mut Vec<TaskController>,
        last_worker: &mut Option<TaskTerminal>,
        terminal: &mut Option<TaskTerminal>,
        report_pushed: &mut bool,
        step_id: &str,
    ) -> Result<Drive, CompositionError> {
        if terminal.is_some() {
            return Ok(Drive::Finished);
        }
        let drive = match phase {
            SupPhase::Worker => {
                if active.is_none() {
                    let input = if *attempt == 0 {
                        entry.clone()
                    } else {
                        format!("{entry} [recovery attempt {}]", *attempt + 1)
                    };
                    let role = if *attempt == 0 { "worker" } else { "recovery" };
                    let node = node_of_step(&self.document, &worker).to_owned();
                    *active = Some(TaskController::new(
                        worker.clone(),
                        node,
                        depth,
                        role.to_owned(),
                        ControllerInput::Explicit(input),
                        true,
                    ));
                }
                let controller = active.as_mut().expect("worker controller");
                let drive = self.drive_task_driver(runtime, controller)?;
                if controller.is_done() {
                    let outcome = controller
                        .terminal
                        .clone()
                        .expect("worker carries a terminal");
                    if outcome.outcome == "cancelled" {
                        *terminal = Some(outcome);
                    } else {
                        *last_worker = Some(outcome);
                        archive.push(active.take().expect("worker archived"));
                        *phase = SupPhase::Reviewer;
                    }
                }
                Ok(drive)
            }
            SupPhase::Reviewer => {
                if active.is_none() {
                    let worker_failed = last_worker
                        .as_ref()
                        .is_some_and(|outcome| outcome.outcome != "succeeded");
                    let input = if worker_failed {
                        "REVIEW:worker_failed".to_owned()
                    } else {
                        "REVIEW:accept".to_owned()
                    };
                    let node = node_of_step(&self.document, &reviewer).to_owned();
                    *active = Some(TaskController::new(
                        reviewer.clone(),
                        node,
                        depth + 1,
                        "reviewer".to_owned(),
                        ControllerInput::Explicit(input),
                        true,
                    ));
                }
                let controller = active.as_mut().expect("reviewer controller");
                let drive = self.drive_task_driver(runtime, controller)?;
                if controller.is_done() {
                    let review = controller
                        .terminal
                        .clone()
                        .expect("reviewer carries a terminal");
                    archive.push(active.take().expect("reviewer archived"));
                    if review.outcome == "cancelled" {
                        *terminal = Some(review);
                    } else {
                        let accepted = review
                            .result
                            .as_deref()
                            .is_some_and(|value| value.to_lowercase().contains("accept"));
                        if accepted {
                            let worker_outcome =
                                last_worker.clone().expect("worker outcome retained");
                            *terminal = Some(TaskTerminal {
                                outcome: "succeeded".to_owned(),
                                result: worker_outcome.result,
                                error: None,
                            });
                        } else if *attempt < max_recoveries {
                            *attempt += 1;
                            *phase = SupPhase::Worker;
                        } else {
                            *terminal = Some(TaskTerminal {
                                outcome: "failed".to_owned(),
                                result: None,
                                error: Some("reviewer rejected after bounded recovery".to_owned()),
                            });
                        }
                    }
                }
                Ok(drive)
            }
            SupPhase::Done => Ok(Drive::Finished),
        };
        if let Some(outcome) = terminal.clone()
            && !*report_pushed
        {
            self.reports.push(StepReport {
                step_id: step_id.to_owned(),
                kind: "supervise".to_owned(),
                terminal: outcome.outcome,
                run_ids: Vec::new(),
                delegation_seqs: Vec::new(),
                result: outcome.result,
                error: outcome.error,
            });
            *report_pushed = true;
            *phase = SupPhase::Done;
        }
        drive
    }

    #[allow(clippy::too_many_arguments)]
    fn drive_fanout(
        &mut self,
        runtime: &mut AgentRuntime,
        assignments: &[crate::orchestration::FanDecl],
        children: &mut [TaskController],
        cursor: &mut usize,
        terminal: &mut Option<TaskTerminal>,
        report_pushed: &mut bool,
        step_id: &str,
    ) -> Result<Drive, CompositionError> {
        // Assignment texts were materialized into the child controllers at
        // build time; the slice stays as provenance for the pattern.
        let _ = assignments;
        if terminal.is_some() {
            return Ok(Drive::Finished);
        }
        let total = children.len();
        for offset in 0..total {
            let index = (*cursor + offset) % total;
            if children[index].is_done() {
                continue;
            }
            let drive = self.drive_task_driver(runtime, &mut children[index])?;
            if drive == Drive::Progressed {
                // Fair round-robin: the next pass starts after this child.
                *cursor = (index + 1) % total;
                return Ok(Drive::Progressed);
            }
        }
        if children.iter().all(TaskController::is_done) {
            let cancelled = children.iter().any(|child| {
                child
                    .terminal
                    .as_ref()
                    .is_some_and(|t| t.outcome == "cancelled")
            });
            let failed = children.iter().any(|child| {
                child
                    .terminal
                    .as_ref()
                    .is_some_and(|t| t.outcome == "failed")
            });
            let outcome = if cancelled {
                "cancelled"
            } else if failed {
                "failed"
            } else {
                "succeeded"
            };
            let run_ids = children
                .iter()
                .flat_map(|child| child.attempts.iter().map(|attempt| attempt.run_id.clone()))
                .collect::<Vec<_>>();
            *terminal = Some(TaskTerminal {
                outcome: outcome.to_owned(),
                result: None,
                error: None,
            });
            if !*report_pushed {
                self.reports.push(StepReport {
                    step_id: step_id.to_owned(),
                    kind: "fan_out".to_owned(),
                    terminal: outcome.to_owned(),
                    run_ids,
                    delegation_seqs: Vec::new(),
                    result: None,
                    error: None,
                });
                *report_pushed = true;
            }
            return Ok(Drive::Finished);
        }
        Ok(Drive::Parked)
    }

    // -- helpers ------------------------------------------------------------

    /// Applies the document's per-role context contract to an upstream handoff.
    /// Literal entry tasks stay plain text when no contract is declared. With a
    /// contract, candidates come only from sessions owned by this execution;
    /// another collaboration's sessions are excluded even when they belong to
    /// the same bound agent instances.
    fn project_visible_handoff(
        &self,
        runtime: &AgentRuntime,
        ctl: &TaskController,
        text: &str,
    ) -> Result<VisibleHandoff, CompositionError> {
        let run_input = crate::context_compose::ContextSegment {
            source: crate::context_compose::ContextSourceKind::RunInput,
            reference: ctl.task_id.clone(),
            role: self
                .document
                .agents
                .iter()
                .find(|agent| agent.node == ctl.node)
                .and_then(|agent| agent.role.as_deref())
                .unwrap_or("")
                .to_owned(),
            body: text.to_owned(),
        };
        if self.document.context_visibility.is_empty() {
            return Ok(VisibleHandoff {
                text: text.to_owned(),
                included_sources: vec![format!("run_input:{}", ctl.task_id)],
                omitted_sources: Vec::new(),
            });
        }
        let Some(role) = self
            .document
            .agents
            .iter()
            .find(|agent| agent.node == ctl.node)
            .and_then(|agent| agent.role.as_deref())
        else {
            return Err(CompositionError::new(
                "context_visibility_missing",
                format!("agent node {} has no declared role", ctl.node),
            ));
        };
        let Some(allow) = self.document.context_visibility.get(role) else {
            return Err(CompositionError::new(
                "context_visibility_missing",
                format!("role {role} has no declared context visibility"),
            ));
        };
        let run_input = crate::context_compose::ContextSegment {
            role: role.to_owned(),
            ..run_input
        };
        // Explicit child handoff text is RunInput only. It is not also a tool
        // observation. A tool observation must come from an actual Tool-role
        // conversation fact produced by the runtime.
        let mut segments = vec![run_input];
        let target_session = self.sessions.get(&ctl.node).map(String::as_str);
        for session_id in runtime.session_ids() {
            // Source labels are declarations, not ownership proof. The trusted
            // admission check is this execution's owns_session relation over
            // its opened sessions and retained child history; message.origin,
            // instance id, and ContextSourceKind never authorize a candidate.
            if !self.owns_session(session_id) || Some(session_id) == target_session {
                continue;
            }
            let Some(session) = runtime.session(session_id) else {
                continue;
            };
            for message in session.conversation().messages() {
                let source = if message.role == crate::conversation::ConversationRole::Tool {
                    crate::context_compose::ContextSourceKind::ToolObservation
                } else {
                    crate::context_compose::ContextSourceKind::Conversation
                };
                segments.push(crate::context_compose::ContextSegment {
                    source,
                    reference: format!("{session_id}#{}", message.seq),
                    role: message.role.as_str().to_owned(),
                    body: message.content.clone(),
                });
            }
        }
        let included_sources = segments
            .iter()
            .filter(|segment| allow.contains(&segment.source))
            .map(|segment| format!("{}:{}", segment.source.as_str(), segment.reference))
            .collect::<Vec<_>>();
        let allow = allow.iter().copied().collect::<Vec<_>>();
        let (projected, omitted_sources) =
            crate::context_compose::project_role_handoff(&segments, &allow);
        if included_sources.is_empty() {
            return Err(CompositionError::new(
                "context_visibility_empty",
                format!("role {role} allow-list admitted no handoff text"),
            ));
        }
        Ok(VisibleHandoff {
            text: projected,
            included_sources,
            omitted_sources,
        })
    }

    fn resolve_input(&self, input: &ControllerInput) -> Result<String, String> {
        match input {
            ControllerInput::Explicit(text)
            | ControllerInput::Declared(TaskInput::Literal(text)) => Ok(text.clone()),
            ControllerInput::Declared(TaskInput::Upstream { step, .. }) => {
                self.results.get(step).cloned().ok_or_else(|| step.clone())
            }
        }
    }

    /// Finds the terminal outcome of any controller owning `task_id`,
    /// recursively across every pattern and failure-route branch.
    fn upstream_outcome(&self, task_id: &str) -> Option<String> {
        fn controller_outcome(ctl: &TaskController, task_id: &str) -> Option<String> {
            if ctl.task_id == task_id {
                return ctl.terminal.as_ref().map(|t| t.outcome.clone());
            }
            ctl.route
                .as_ref()
                .and_then(|branch| controller_outcome(&branch.controller, task_id))
        }
        for driver in &self.drivers {
            let found = match driver {
                StepDriver::Task { controller, .. } => controller_outcome(controller, task_id),
                StepDriver::Sequence { controllers, .. } => controllers
                    .iter()
                    .find_map(|ctl| controller_outcome(ctl, task_id)),
                StepDriver::Router { controller, .. } => controller
                    .as_ref()
                    .and_then(|ctl| controller_outcome(ctl, task_id)),
                StepDriver::Supervise {
                    active, archive, ..
                } => active
                    .iter()
                    .chain(archive.iter())
                    .find_map(|ctl| controller_outcome(ctl, task_id)),
                StepDriver::FanOut { children, .. } => children
                    .iter()
                    .find_map(|ctl| controller_outcome(ctl, task_id)),
                StepDriver::Empty => None,
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// Whether any controller still owns an active or waiting child run.
    /// Public so the facade, supervisor and shutdown paths share one
    /// definition of "work remains".
    #[must_use]
    pub fn has_active_children(&self) -> bool {
        fn controller_active(ctl: &TaskController) -> bool {
            matches!(ctl.state, TaskState::Active(_) | TaskState::Waiting(_))
                || ctl
                    .route
                    .as_ref()
                    .is_some_and(|branch| controller_active(&branch.controller))
        }
        self.drivers.iter().any(|driver| match driver {
            StepDriver::Task { controller, .. } => controller_active(controller),
            StepDriver::Sequence { controllers, .. } => controllers.iter().any(controller_active),
            StepDriver::Router { controller, .. } => {
                controller.as_ref().is_some_and(controller_active)
            }
            StepDriver::Supervise { active, .. } => active.as_ref().is_some_and(controller_active),
            StepDriver::FanOut { children, .. } => children.iter().any(controller_active),
            StepDriver::Empty => false,
        })
    }

    fn recompute_phase(&mut self, progressed: bool) {
        if matches!(
            self.phase,
            CollaborationPhase::RecoveryBlocked | CollaborationPhase::CommitBlocked
        ) && !self.cancel_requested
        {
            return;
        }
        if self.cancel_requested {
            self.phase = if self.has_active_children() {
                if self.durable.is_some() {
                    CollaborationPhase::CleanupPending
                } else {
                    CollaborationPhase::Waiting
                }
            } else {
                if matches!(self.cleanup, CleanupState::Draining { .. }) {
                    self.cleanup = CleanupState::Cleaned;
                }
                CollaborationPhase::Cancelled
            };
            return;
        }
        for driver in &self.drivers {
            let failure = match driver {
                StepDriver::Task { controller, .. } => controller
                    .terminal
                    .as_ref()
                    .filter(|t| t.outcome != "succeeded"),
                StepDriver::Sequence { terminal, .. }
                | StepDriver::Router { terminal, .. }
                | StepDriver::Supervise { terminal, .. }
                | StepDriver::FanOut { terminal, .. } => {
                    terminal.as_ref().filter(|t| t.outcome != "succeeded")
                }
                StepDriver::Empty => None,
            };
            if let Some(terminal) = failure {
                self.phase = CollaborationPhase::Failed;
                if self.terminal_error.is_none() {
                    self.terminal_error = Some(CompositionError::new(
                        "orchestration_step_failed",
                        format!(
                            "step {} terminated as {}: {}",
                            driver.step_id(),
                            terminal.outcome,
                            terminal
                                .error
                                .clone()
                                .unwrap_or_else(|| "no error text".to_owned())
                        ),
                    ));
                }
                return;
            }
        }
        if self.drivers.iter().all(StepDriver::is_done) {
            self.phase = CollaborationPhase::Succeeded;
        } else if self.blocked {
            self.phase = CollaborationPhase::Blocked;
        } else if progressed {
            self.phase = CollaborationPhase::Running;
        } else {
            self.phase = CollaborationPhase::Waiting;
        }
    }

    fn session_for(
        &mut self,
        runtime: &mut AgentRuntime,
        node: &str,
    ) -> Result<String, CompositionError> {
        if let Some(session_id) = self.sessions.get(node) {
            return Ok(session_id.clone());
        }
        let instance_id = self.binding.instance_of(node)?.to_owned();
        let name = format!("orch-{}-{}", self.execution_id, node);
        let session_id = if self.durable.is_some() {
            runtime.open_persistent_session(&instance_id, &name)?
        } else {
            runtime.open_session(&instance_id, &name)?
        };
        self.sessions.insert(node.to_owned(), session_id.clone());
        Ok(session_id)
    }

    /// Reads the child harness document's own per-run model/tool caps for an
    /// agent node, used as the reservation "want". An unbounded document
    /// yields `None` so the shared remainder is reserved fail-closed.
    fn child_budget_wants(
        runtime: &AgentRuntime,
        binding: &OrchestrationBinding,
        node: &str,
    ) -> (Option<u64>, Option<u64>) {
        let Ok(instance_id) = binding.instance_of(node) else {
            return (None, None);
        };
        let Some(instance) = runtime.instance(instance_id) else {
            return (None, None);
        };
        let Some(definition) = runtime.definition(&instance.definition_id) else {
            return (None, None);
        };
        let budgets = &definition.workflow.budgets;
        (
            budgets
                .model_calls
                .map(|value| u64::try_from(value).unwrap_or(u64::MAX)),
            budgets
                .tool_calls
                .map(|value| u64::try_from(value).unwrap_or(u64::MAX)),
        )
    }

    /// Read-only inspection snapshot. This touches only instance state; it
    /// never calls the runtime and therefore cannot start a business call.
    #[must_use]
    pub fn inspect(&self) -> Value {
        let drivers = self
            .drivers
            .iter()
            .map(Self::driver_json)
            .collect::<Vec<_>>();
        let history = self
            .history
            .iter()
            .map(|attempt| {
                json!({
                    "task_id": attempt.task_id,
                    "role": attempt.role,
                    "attempt_no": attempt.attempt_no,
                    "session_id": attempt.session_id,
                    "run_id": attempt.run_id,
                    "reservation_id": attempt.reservation_id,
                    "delegation_seq": attempt.delegation_seq,
                    "terminal": attempt.terminal,
                    "result": attempt.result,
                    "error": attempt.error,
                    "model_used": attempt.model_used,
                    "tool_used": attempt.tool_used,
                })
            })
            .collect::<Vec<_>>();
        let durable_meta = self.durable.as_ref().map(|dur| {
            json!({
                "enabled": true,
                "owner_generation": dur.owner_generation,
                "owner_id": dur.owner_id,
                "run_root_digest": crate::durable_run::fact_digest(&dur.run_root.to_string_lossy()),
                "hibernated": dur.hibernated,
                "shared_budget_revision": dur.shared_budget_revision,
                "shared_env_revision": dur.shared_env_revision,
                "delegation_ids": dur.delegation_ids,
                "recovery_blocked_children": dur.recovery_blocked_children,
            })
        });
        json!({
            "instance_id": self.instance_id,
            "execution_id": self.execution_id,
            "document_digest": self.document.document_digest,
            "binding_digest": self.binding.binding_digest,
            "phase": self.phase.as_str(),
            "cancel_requested": self.cancel_requested,
            "closed": self.closed,
            "cleanup_state": self.cleanup.as_str(),
            "advance_count": self.advance_count,
            "event_cursor": self.event_seq,
            "drivers": drivers,
            "results": self.results,
            "history": history,
            "reports": self.reports.iter().map(StepReport::to_json).collect::<Vec<_>>(),
            "ledger": self.ledger.view().to_json(),
            "durable": durable_meta,
            "child_categories": self.child_categories_json(),
            "terminal_error": self.terminal_error.as_ref().map(|e| json!({
                "code": e.code(),
                "message": e.message(),
            })),
            "extra_errors": self.extra_errors.iter().map(|e| json!({
                "code": e.code(),
                "message": e.message(),
            })).collect::<Vec<_>>(),
        })
    }

    fn driver_json(driver: &StepDriver) -> Value {
        let base = json!({
            "step_id": driver.step_id(),
            "kind": driver.kind_token(),
            "done": driver.is_done(),
        });
        let mut map = base.as_object().expect("json object").clone();
        match driver {
            StepDriver::Task { controller, .. } => {
                map.insert("controller".to_owned(), Self::controller_json(controller));
            }
            StepDriver::Sequence {
                chain,
                index,
                controllers,
                terminal,
                ..
            } => {
                map.insert("chain".to_owned(), json!(chain));
                map.insert("index".to_owned(), json!(index));
                map.insert(
                    "controllers".to_owned(),
                    json!(
                        controllers
                            .iter()
                            .map(Self::controller_json)
                            .collect::<Vec<_>>()
                    ),
                );
                map.insert("terminal".to_owned(), terminal_json(terminal.as_ref()));
            }
            StepDriver::Router {
                selected,
                controller,
                terminal,
                ..
            } => {
                map.insert("selected".to_owned(), json!(selected));
                map.insert(
                    "controller".to_owned(),
                    controller
                        .as_ref()
                        .map_or(Value::Null, Self::controller_json),
                );
                map.insert("terminal".to_owned(), terminal_json(terminal.as_ref()));
            }
            StepDriver::Supervise {
                attempt,
                phase,
                active,
                archive,
                last_worker,
                terminal,
                ..
            } => {
                map.insert("attempt".to_owned(), json!(attempt));
                map.insert(
                    "phase".to_owned(),
                    json!(format!("{phase:?}").to_lowercase()),
                );
                map.insert(
                    "active".to_owned(),
                    active.as_ref().map_or(Value::Null, Self::controller_json),
                );
                map.insert(
                    "archive".to_owned(),
                    json!(
                        archive
                            .iter()
                            .map(Self::controller_json)
                            .collect::<Vec<_>>()
                    ),
                );
                map.insert(
                    "last_worker".to_owned(),
                    terminal_json(last_worker.as_ref()),
                );
                map.insert("terminal".to_owned(), terminal_json(terminal.as_ref()));
            }
            StepDriver::FanOut {
                children,
                cursor,
                terminal,
                ..
            } => {
                map.insert("cursor".to_owned(), json!(cursor));
                map.insert(
                    "children".to_owned(),
                    json!(
                        children
                            .iter()
                            .map(Self::controller_json)
                            .collect::<Vec<_>>()
                    ),
                );
                map.insert("terminal".to_owned(), terminal_json(terminal.as_ref()));
            }
            StepDriver::Empty => {
                map.insert("state".to_owned(), json!("swap_placeholder"));
            }
        }
        Value::Object(map)
    }

    fn controller_json(ctl: &TaskController) -> Value {
        let state = match &ctl.state {
            TaskState::Pending => "pending",
            TaskState::Active(_) => "active",
            TaskState::Waiting(_) => "waiting",
            TaskState::Done => "done",
        };
        let active = match &ctl.state {
            TaskState::Active(run) | TaskState::Waiting(run) => Some(json!({
                "session_id": run.session_id,
                "run_id": run.run_id,
                "reservation_id": run.reservation_id,
                "delegation_seq": run.delegation_seq,
                "attempt_no": run.attempt_no,
                "role": run.role,
            })),
            TaskState::Pending | TaskState::Done => None,
        };
        json!({
            "task_id": ctl.task_id,
            "node": ctl.node,
            "role": ctl.role,
            "depth": ctl.depth,
            "state": state,
            "active": active,
            "attempts": ctl.attempts.len(),
            "terminal": ctl.terminal.as_ref().map(|t| json!({
                "outcome": t.outcome,
                "result": t.result,
                "error": t.error,
            })),
        })
    }
}

/// Maximum business actions one advance may perform. The cap is explicit and
/// small; a caller that needs more work issues more advances.
pub const ORCH_MAX_ACTIONS_PER_ADVANCE: usize = 32;

fn terminal_json(terminal: Option<&TaskTerminal>) -> Value {
    match terminal {
        Some(t) => json!({"outcome": t.outcome, "result": t.result, "error": t.error}),
        None => Value::Null,
    }
}

fn cancelled_terminal() -> TaskTerminal {
    TaskTerminal {
        outcome: "cancelled".to_owned(),
        result: None,
        error: None,
    }
}

fn safe_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

/// Builds the top-level driver for one non-pattern-owned document step.
fn build_driver(document: &OrchestrationDocument, step: &OrchStep) -> StepDriver {
    match &step.kind {
        OrchStepKind::Task {
            agent,
            input,
            extra_inputs,
            ..
        } => StepDriver::Task {
            step_id: step.id.clone(),
            controller: TaskController::new(
                step.id.clone(),
                agent.clone(),
                1,
                "task".to_owned(),
                ControllerInput::Declared(input.clone()),
                true,
            )
            .with_extra_inputs(extra_inputs.clone()),
        },
        OrchStepKind::Sequence { chain } => StepDriver::Sequence {
            step_id: step.id.clone(),
            chain: chain.clone(),
            index: 0,
            depth: 1,
            carry: document.entry_task.clone(),
            controllers: Vec::new(),
            terminal: None,
            report_pushed: false,
        },
        OrchStepKind::Router { routes, default } => StepDriver::Router {
            step_id: step.id.clone(),
            routes: routes.clone(),
            default: default.clone(),
            entry: document.entry_task.clone(),
            depth: 2,
            selected: None,
            controller: None,
            terminal: None,
            report_pushed: false,
        },
        OrchStepKind::Supervise {
            worker,
            reviewer,
            max_recoveries,
        } => StepDriver::Supervise {
            step_id: step.id.clone(),
            worker: worker.clone(),
            reviewer: reviewer.clone(),
            max_recoveries: *max_recoveries,
            depth: 2,
            entry: document.entry_task.clone(),
            attempt: 0,
            phase: SupPhase::Worker,
            active: None,
            archive: Vec::new(),
            last_worker: None,
            terminal: None,
            report_pushed: false,
        },
        OrchStepKind::FanOut { assignments } => StepDriver::FanOut {
            step_id: step.id.clone(),
            assignments: assignments.clone(),
            children: assignments
                .iter()
                .map(|assignment| {
                    let node = node_of_step(document, &assignment.target).to_owned();
                    TaskController::new(
                        assignment.target.clone(),
                        node,
                        2,
                        "fan".to_owned(),
                        ControllerInput::Explicit(assignment.task.clone()),
                        false,
                    )
                })
                .collect(),
            cursor: 0,
            terminal: None,
            report_pushed: false,
        },
    }
}

// ---------------------------------------------------------------------------
// Round34 Durable Multi-Agent Collaboration: serialization, safe-point
// hibernation, 5-case reconciliation, and cross-process restore
// ---------------------------------------------------------------------------

fn parse_str(value: &Value, key: &str) -> Result<String, CompositionError> {
    value[key].as_str().map(str::to_owned).ok_or_else(|| {
        CompositionError::new("r34_collab_snapshot_invalid", format!("missing {key}"))
    })
}

fn parse_opt_str(value: &Value, key: &str) -> Result<Option<String>, CompositionError> {
    if value[key].is_null() {
        Ok(None)
    } else {
        parse_str(value, key).map(Some)
    }
}

fn parse_u64(value: &Value, key: &str) -> Result<u64, CompositionError> {
    value[key].as_u64().ok_or_else(|| {
        CompositionError::new("r34_collab_snapshot_invalid", format!("missing {key}"))
    })
}

fn parse_usize(value: &Value, key: &str) -> Result<usize, CompositionError> {
    usize::try_from(parse_u64(value, key)?).map_err(|_| {
        CompositionError::new("r34_collab_snapshot_invalid", format!("{key} overflow"))
    })
}

fn parse_bool(value: &Value, key: &str) -> Result<bool, CompositionError> {
    value[key].as_bool().ok_or_else(|| {
        CompositionError::new("r34_collab_snapshot_invalid", format!("missing {key}"))
    })
}

fn parse_string_vec(value: &Value, key: &str) -> Result<Vec<String>, CompositionError> {
    value[key]
        .as_array()
        .ok_or_else(|| {
            CompositionError::new("r34_collab_snapshot_invalid", format!("{key} array"))
        })?
        .iter()
        .map(|row| {
            row.as_str().map(str::to_owned).ok_or_else(|| {
                CompositionError::new("r34_collab_snapshot_invalid", format!("{key} string item"))
            })
        })
        .collect()
}

impl ChildAttempt {
    fn to_state_json(&self) -> Value {
        json!({
            "task_id": self.task_id,
            "role": self.role,
            "attempt_no": self.attempt_no,
            "session_id": self.session_id,
            "run_id": self.run_id,
            "reservation_id": self.reservation_id,
            "delegation_seq": self.delegation_seq,
            "terminal": self.terminal,
            "result": self.result,
            "error": self.error,
            "model_used": self.model_used,
            "tool_used": self.tool_used,
        })
    }

    fn from_state_json(value: &Value) -> Result<Self, CompositionError> {
        Ok(Self {
            task_id: parse_str(value, "task_id")?,
            role: parse_str(value, "role")?,
            attempt_no: parse_usize(value, "attempt_no")?,
            session_id: parse_str(value, "session_id")?,
            run_id: parse_str(value, "run_id")?,
            reservation_id: parse_str(value, "reservation_id")?,
            delegation_seq: parse_u64(value, "delegation_seq")?,
            terminal: parse_opt_str(value, "terminal")?,
            result: parse_opt_str(value, "result")?,
            error: parse_opt_str(value, "error")?,
            model_used: parse_u64(value, "model_used")?,
            tool_used: parse_u64(value, "tool_used")?,
        })
    }
}

impl ActiveRun {
    fn to_state_json(&self) -> Value {
        json!({
            "run_id": self.run_id,
            "session_id": self.session_id,
            "reservation_id": self.reservation_id,
            "delegation_seq": self.delegation_seq,
            "attempt_no": self.attempt_no,
            "role": self.role,
        })
    }

    fn from_state_json(value: &Value) -> Result<Self, CompositionError> {
        Ok(Self {
            run_id: parse_str(value, "run_id")?,
            session_id: parse_str(value, "session_id")?,
            reservation_id: parse_str(value, "reservation_id")?,
            delegation_seq: parse_u64(value, "delegation_seq")?,
            attempt_no: parse_usize(value, "attempt_no")?,
            role: parse_str(value, "role")?,
        })
    }
}

impl TaskTerminal {
    fn to_state_json(&self) -> Value {
        json!({
            "outcome": self.outcome,
            "result": self.result,
            "error": self.error,
        })
    }

    fn from_state_json(value: &Value) -> Result<Self, CompositionError> {
        Ok(Self {
            outcome: parse_str(value, "outcome")?,
            result: parse_opt_str(value, "result")?,
            error: parse_opt_str(value, "error")?,
        })
    }
}

impl ControllerInput {
    fn to_state_json(&self) -> Value {
        match self {
            Self::Declared(TaskInput::Literal(text)) => {
                json!({"kind": "declared_literal", "text": text})
            }
            Self::Declared(TaskInput::Upstream { step, port }) => {
                json!({"kind": "declared_upstream", "step": step, "port": port})
            }
            Self::Explicit(text) => json!({"kind": "explicit", "text": text}),
        }
    }

    fn from_state_json(value: &Value) -> Result<Self, CompositionError> {
        match parse_str(value, "kind")?.as_str() {
            "declared_literal" => Ok(Self::Declared(TaskInput::Literal(parse_str(
                value, "text",
            )?))),
            "declared_upstream" => Ok(Self::Declared(TaskInput::Upstream {
                step: parse_str(value, "step")?,
                port: parse_str(value, "port")?,
            })),
            "explicit" => Ok(Self::Explicit(parse_str(value, "text")?)),
            other => Err(CompositionError::new(
                "r34_collab_snapshot_invalid",
                format!("unknown ControllerInput kind {other:?}"),
            )),
        }
    }
}

impl TaskController {
    fn to_state_json(&self) -> Value {
        let state = match &self.state {
            TaskState::Pending => json!({"kind": "pending"}),
            TaskState::Active(active) => {
                json!({"kind": "active", "active": active.to_state_json()})
            }
            TaskState::Waiting(active) => {
                json!({"kind": "waiting", "active": active.to_state_json()})
            }
            TaskState::Done => json!({"kind": "done"}),
        };
        json!({
            "task_id": self.task_id,
            "node": self.node,
            "depth": self.depth,
            "role": self.role,
            "input": self.input.to_state_json(),
            "extra_inputs": self.extra_inputs.iter().map(|named| json!({
                "name": named.name,
                "from": named.from,
                "port": named.port,
            })).collect::<Vec<_>>(),
            "state": state,
            "attempts": self.attempts.iter().map(ChildAttempt::to_state_json).collect::<Vec<_>>(),
            "terminal": self.terminal.as_ref().map(TaskTerminal::to_state_json),
            "route": self.route.as_ref().map(|branch| json!({
                "controller": branch.controller.to_state_json(),
                "report_pushed": branch.report_pushed,
            })),
            "report_pushed": self.report_pushed,
            "emits_report": self.emits_report,
        })
    }

    fn from_state_json(value: &Value) -> Result<Self, CompositionError> {
        let state_val = &value["state"];
        let state = match parse_str(state_val, "kind")?.as_str() {
            "pending" => TaskState::Pending,
            "active" => TaskState::Active(ActiveRun::from_state_json(&state_val["active"])?),
            "waiting" => TaskState::Waiting(ActiveRun::from_state_json(&state_val["active"])?),
            "done" => TaskState::Done,
            other => {
                return Err(CompositionError::new(
                    "r34_collab_snapshot_invalid",
                    format!("unknown TaskState {other:?}"),
                ));
            }
        };
        let attempts = value["attempts"]
            .as_array()
            .ok_or_else(|| CompositionError::new("r34_collab_snapshot_invalid", "attempts array"))?
            .iter()
            .map(ChildAttempt::from_state_json)
            .collect::<Result<Vec<_>, _>>()?;
        let terminal = if value["terminal"].is_null() {
            None
        } else {
            Some(TaskTerminal::from_state_json(&value["terminal"])?)
        };
        let route = if value["route"].is_null() {
            None
        } else {
            Some(RouteBranch {
                controller: Box::new(Self::from_state_json(&value["route"]["controller"])?),
                report_pushed: parse_bool(&value["route"], "report_pushed")?,
            })
        };
        let mut extra_inputs = Vec::new();
        if let Some(rows) = value.get("extra_inputs").and_then(Value::as_array) {
            for row in rows {
                extra_inputs.push(crate::orchestration::NamedInput {
                    name: parse_str(row, "name")?,
                    from: parse_str(row, "from")?,
                    port: row
                        .get("port")
                        .and_then(Value::as_str)
                        .unwrap_or("result")
                        .to_owned(),
                });
            }
        }
        Ok(Self {
            task_id: parse_str(value, "task_id")?,
            node: parse_str(value, "node")?,
            depth: parse_u64(value, "depth")?,
            role: parse_str(value, "role")?,
            input: ControllerInput::from_state_json(&value["input"])?,
            extra_inputs,
            state,
            attempts,
            terminal,
            route,
            report_pushed: parse_bool(value, "report_pushed")?,
            emits_report: parse_bool(value, "emits_report")?,
        })
    }
}

impl StepDriver {
    fn to_state_json(&self) -> Value {
        match self {
            Self::Task {
                step_id,
                controller,
            } => json!({
                "kind": "task",
                "step_id": step_id,
                "controller": controller.to_state_json(),
            }),
            Self::Sequence {
                step_id,
                chain,
                index,
                depth,
                carry,
                controllers,
                terminal,
                report_pushed,
            } => json!({
                "kind": "sequence",
                "step_id": step_id,
                "chain": chain,
                "index": index,
                "depth": depth,
                "carry": carry,
                "controllers": controllers.iter().map(TaskController::to_state_json).collect::<Vec<_>>(),
                "terminal": terminal.as_ref().map(TaskTerminal::to_state_json),
                "report_pushed": report_pushed,
            }),
            Self::Router {
                step_id,
                routes,
                default,
                entry,
                depth,
                selected,
                controller,
                terminal,
                report_pushed,
            } => json!({
                "kind": "router",
                "step_id": step_id,
                "routes": routes.iter().map(|r| json!({"keyword": r.keyword, "target": r.target})).collect::<Vec<_>>(),
                "default": default,
                "entry": entry,
                "depth": depth,
                "selected": selected,
                "controller": controller.as_ref().map(TaskController::to_state_json),
                "terminal": terminal.as_ref().map(TaskTerminal::to_state_json),
                "report_pushed": report_pushed,
            }),
            Self::Supervise {
                step_id,
                worker,
                reviewer,
                max_recoveries,
                depth,
                entry,
                attempt,
                phase,
                active,
                archive,
                last_worker,
                terminal,
                report_pushed,
            } => json!({
                "kind": "supervise",
                "step_id": step_id,
                "worker": worker,
                "reviewer": reviewer,
                "max_recoveries": max_recoveries,
                "depth": depth,
                "entry": entry,
                "attempt": attempt,
                "phase": match phase { SupPhase::Worker => "worker", SupPhase::Reviewer => "reviewer", SupPhase::Done => "done" },
                "active": active.as_ref().map(TaskController::to_state_json),
                "archive": archive.iter().map(TaskController::to_state_json).collect::<Vec<_>>(),
                "last_worker": last_worker.as_ref().map(TaskTerminal::to_state_json),
                "terminal": terminal.as_ref().map(TaskTerminal::to_state_json),
                "report_pushed": report_pushed,
            }),
            Self::FanOut {
                step_id,
                assignments,
                children,
                cursor,
                terminal,
                report_pushed,
            } => json!({
                "kind": "fan_out",
                "step_id": step_id,
                "assignments": assignments.iter().map(|a| json!({"target": a.target, "task": a.task})).collect::<Vec<_>>(),
                "children": children.iter().map(TaskController::to_state_json).collect::<Vec<_>>(),
                "cursor": cursor,
                "terminal": terminal.as_ref().map(TaskTerminal::to_state_json),
                "report_pushed": report_pushed,
            }),
            Self::Empty => json!({"kind": "empty"}),
        }
    }

    fn from_state_json(value: &Value) -> Result<Self, CompositionError> {
        let step_id = parse_str(value, "step_id")?;
        match parse_str(value, "kind")?.as_str() {
            "task" => Ok(Self::Task {
                step_id,
                controller: TaskController::from_state_json(&value["controller"])?,
            }),
            "sequence" => {
                let controllers = value["controllers"]
                    .as_array()
                    .ok_or_else(|| {
                        CompositionError::new("r34_collab_snapshot_invalid", "controllers array")
                    })?
                    .iter()
                    .map(TaskController::from_state_json)
                    .collect::<Result<Vec<_>, _>>()?;
                let terminal = if value["terminal"].is_null() {
                    None
                } else {
                    Some(TaskTerminal::from_state_json(&value["terminal"])?)
                };
                Ok(Self::Sequence {
                    step_id,
                    chain: parse_string_vec(value, "chain")?,
                    index: parse_usize(value, "index")?,
                    depth: parse_u64(value, "depth")?,
                    carry: parse_str(value, "carry")?,
                    controllers,
                    terminal,
                    report_pushed: parse_bool(value, "report_pushed")?,
                })
            }
            "router" => {
                let routes = value["routes"]
                    .as_array()
                    .ok_or_else(|| {
                        CompositionError::new("r34_collab_snapshot_invalid", "routes array")
                    })?
                    .iter()
                    .map(|r| {
                        Ok(crate::orchestration::RouteDecl {
                            keyword: parse_str(r, "keyword")?,
                            target: parse_str(r, "target")?,
                        })
                    })
                    .collect::<Result<Vec<_>, CompositionError>>()?;
                let controller = if value["controller"].is_null() {
                    None
                } else {
                    Some(TaskController::from_state_json(&value["controller"])?)
                };
                let terminal = if value["terminal"].is_null() {
                    None
                } else {
                    Some(TaskTerminal::from_state_json(&value["terminal"])?)
                };
                Ok(Self::Router {
                    step_id,
                    routes,
                    default: parse_str(value, "default")?,
                    entry: parse_str(value, "entry")?,
                    depth: parse_u64(value, "depth")?,
                    selected: parse_opt_str(value, "selected")?,
                    controller,
                    terminal,
                    report_pushed: parse_bool(value, "report_pushed")?,
                })
            }
            "supervise" => {
                let phase = match parse_str(value, "phase")?.as_str() {
                    "worker" => SupPhase::Worker,
                    "reviewer" => SupPhase::Reviewer,
                    "done" => SupPhase::Done,
                    other => {
                        return Err(CompositionError::new(
                            "r34_collab_snapshot_invalid",
                            format!("invalid SupPhase {other:?}"),
                        ));
                    }
                };
                let active = if value["active"].is_null() {
                    None
                } else {
                    Some(TaskController::from_state_json(&value["active"])?)
                };
                let archive = value["archive"]
                    .as_array()
                    .ok_or_else(|| {
                        CompositionError::new("r34_collab_snapshot_invalid", "archive array")
                    })?
                    .iter()
                    .map(TaskController::from_state_json)
                    .collect::<Result<Vec<_>, _>>()?;
                let last_worker = if value["last_worker"].is_null() {
                    None
                } else {
                    Some(TaskTerminal::from_state_json(&value["last_worker"])?)
                };
                let terminal = if value["terminal"].is_null() {
                    None
                } else {
                    Some(TaskTerminal::from_state_json(&value["terminal"])?)
                };
                Ok(Self::Supervise {
                    step_id,
                    worker: parse_str(value, "worker")?,
                    reviewer: parse_str(value, "reviewer")?,
                    max_recoveries: parse_usize(value, "max_recoveries")?,
                    depth: parse_u64(value, "depth")?,
                    entry: parse_str(value, "entry")?,
                    attempt: parse_usize(value, "attempt")?,
                    phase,
                    active,
                    archive,
                    last_worker,
                    terminal,
                    report_pushed: parse_bool(value, "report_pushed")?,
                })
            }
            "fan_out" => {
                let assignments = value["assignments"]
                    .as_array()
                    .ok_or_else(|| {
                        CompositionError::new("r34_collab_snapshot_invalid", "assignments array")
                    })?
                    .iter()
                    .map(|a| {
                        Ok(crate::orchestration::FanDecl {
                            target: parse_str(a, "target")?,
                            task: parse_str(a, "task")?,
                        })
                    })
                    .collect::<Result<Vec<_>, CompositionError>>()?;
                let children = value["children"]
                    .as_array()
                    .ok_or_else(|| {
                        CompositionError::new("r34_collab_snapshot_invalid", "children array")
                    })?
                    .iter()
                    .map(TaskController::from_state_json)
                    .collect::<Result<Vec<_>, _>>()?;
                let terminal = if value["terminal"].is_null() {
                    None
                } else {
                    Some(TaskTerminal::from_state_json(&value["terminal"])?)
                };
                Ok(Self::FanOut {
                    step_id,
                    assignments,
                    children,
                    cursor: parse_usize(value, "cursor")?,
                    terminal,
                    report_pushed: parse_bool(value, "report_pushed")?,
                })
            }
            other => Err(CompositionError::new(
                "r34_collab_snapshot_invalid",
                format!("unknown StepDriver kind {other:?}"),
            )),
        }
    }
}

impl BudgetLedger {
    fn to_state_json(&self) -> Value {
        json!({
            "delegations_used": self.delegations_used,
            "admission_attempts": self.admission_attempts,
            "admission_refusals": self.admission_refusals,
            "tasks_started": self.tasks_started,
            "max_depth_seen": self.max_depth_seen,
            "model_calls_observed": self.model_calls_observed,
            "tool_calls_observed": self.tool_calls_observed,
            "reservations": self.reservations.values().map(ReservationRecord::to_json).collect::<Vec<_>>(),
            "run_binding": self.run_binding,
            "refusals": self.refusals,
            "integrity": self.integrity.as_str(),
            "integrity_violations": self.integrity_violations.iter().map(IntegrityViolation::to_json).collect::<Vec<_>>(),
        })
    }

    fn from_state_json(
        budget: OrchestrationBudget,
        value: &Value,
    ) -> Result<Self, CompositionError> {
        let mut reservations = BTreeMap::new();
        for row in value["reservations"]
            .as_array()
            .ok_or_else(|| CompositionError::new("r34_collab_snapshot_invalid", "reservations"))?
        {
            let phase = match parse_str(row, "phase")?.as_str() {
                "reserved" => ReservationPhase::Reserved,
                "bound" => ReservationPhase::Bound,
                "settled" => ReservationPhase::Settled,
                "released" => ReservationPhase::Released,
                other => {
                    return Err(CompositionError::new(
                        "r34_collab_snapshot_invalid",
                        format!("invalid ReservationPhase {other:?}"),
                    ));
                }
            };
            let id = parse_str(row, "id")?;
            reservations.insert(
                id.clone(),
                ReservationRecord {
                    id,
                    run_id: parse_opt_str(row, "run_id")?,
                    model_reserved: parse_u64(row, "model_reserved")?,
                    tool_reserved: parse_u64(row, "tool_reserved")?,
                    phase,
                    settled_model: row["settled_model"].as_u64(),
                    settled_tool: row["settled_tool"].as_u64(),
                    violations: parse_string_vec(row, "violations")?,
                },
            );
        }
        let mut run_binding = BTreeMap::new();
        if let Some(map) = value["run_binding"].as_object() {
            for (k, v) in map {
                let target = v.as_str().ok_or_else(|| {
                    CompositionError::new("r34_collab_snapshot_invalid", "run_binding string")
                })?;
                run_binding.insert(k.clone(), target.to_owned());
            }
        }
        let integrity = match parse_str(value, "integrity")?.as_str() {
            "healthy" => LedgerIntegrity::Healthy,
            "violated" => LedgerIntegrity::Violated,
            other => {
                return Err(CompositionError::new(
                    "r34_collab_snapshot_invalid",
                    format!("invalid LedgerIntegrity {other:?}"),
                ));
            }
        };
        let mut integrity_violations = Vec::new();
        for row in value["integrity_violations"].as_array().ok_or_else(|| {
            CompositionError::new("r34_collab_snapshot_invalid", "integrity_violations")
        })? {
            integrity_violations.push(IntegrityViolation {
                reservation_id: parse_str(row, "reservation_id")?,
                run_id: parse_str(row, "run_id")?,
                dimension: parse_str(row, "dimension")?,
                reserved: parse_u64(row, "reserved")?,
                actual: parse_u64(row, "actual")?,
            });
        }
        Ok(Self {
            budget,
            delegations_used: parse_u64(value, "delegations_used")?,
            admission_attempts: parse_u64(value, "admission_attempts")?,
            admission_refusals: parse_u64(value, "admission_refusals")?,
            tasks_started: parse_u64(value, "tasks_started")?,
            max_depth_seen: parse_u64(value, "max_depth_seen")?,
            model_calls_observed: parse_u64(value, "model_calls_observed")?,
            tool_calls_observed: parse_u64(value, "tool_calls_observed")?,
            reservations,
            run_binding,
            refusals: parse_string_vec(value, "refusals")?,
            integrity,
            integrity_violations,
        })
    }
}

fn step_report_from_json(value: &Value) -> Result<StepReport, CompositionError> {
    let delegation_seqs = value["delegation_seqs"]
        .as_array()
        .ok_or_else(|| CompositionError::new("r34_collab_snapshot_invalid", "delegation_seqs"))?
        .iter()
        .map(|v| {
            v.as_u64()
                .ok_or_else(|| CompositionError::new("r34_collab_snapshot_invalid", "seq u64"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(StepReport {
        step_id: parse_str(value, "step_id")?,
        kind: parse_str(value, "kind")?,
        terminal: parse_str(value, "terminal")?,
        run_ids: parse_string_vec(value, "run_ids")?,
        delegation_seqs,
        result: parse_opt_str(value, "result")?,
        error: parse_opt_str(value, "error")?,
    })
}

fn cleanup_from_str(token: &str) -> CleanupState {
    match token {
        "draining" => CleanupState::Draining { attempts: 0 },
        "cleaned" => CleanupState::Cleaned,
        "handed_off" => CleanupState::HandedOff,
        _ => CleanupState::NotNeeded,
    }
}

impl OrchestrationInstance {
    /// Whether this instance is backed by `DurableCollaborationStore`.
    #[must_use]
    pub fn is_durable(&self) -> bool {
        self.durable.is_some()
    }

    /// Whether this durable instance was safely hibernated for sequential host
    /// handoff.
    #[must_use]
    pub fn is_hibernated(&self) -> bool {
        self.durable.as_ref().is_some_and(|d| d.hibernated)
    }

    /// Current durable owner generation, if durable.
    #[must_use]
    pub fn durable_owner_generation(&self) -> Option<u64> {
        self.durable.as_ref().map(|d| d.owner_generation)
    }

    /// Arms a deterministic persistence-boundary fault for Round34 verification.
    pub fn arm_durable_fault(
        &mut self,
        fault: crate::durable_collaboration::CollabFaultPoint,
    ) -> Result<(), CompositionError> {
        let dur = self.durable.as_mut().ok_or_else(|| {
            CompositionError::new(
                "r34_collab_not_durable",
                "fault injection requires a durable collaboration instance",
            )
        })?;
        dur.fault_point = Some(fault);
        Ok(())
    }

    /// Categorizes child tasks into `completed`, `active`, `pending`,
    /// `pending_recovery`, and `blocked` for Studio workbench observation.
    #[must_use]
    pub fn child_categories_json(&self) -> Value {
        let mut completed = Vec::new();
        let mut active = Vec::new();
        let mut pending = Vec::new();
        let mut pending_recovery = Vec::new();
        let mut blocked = Vec::new();
        let blocked_map = self.durable.as_ref().map(|d| &d.recovery_blocked_children);
        let hibernated = self.is_hibernated();

        let mut seen_steps = std::collections::BTreeSet::new();
        for attempt in &self.history {
            seen_steps.insert(attempt.task_id.clone());
            let row = json!({
                "task_id": attempt.task_id,
                "role": attempt.role,
                "run_id": attempt.run_id,
                "reservation_id": attempt.reservation_id,
                "attempt_no": attempt.attempt_no,
                "terminal": attempt.terminal,
                "result": attempt.result,
                "error": attempt.error,
                "model_used": attempt.model_used,
                "tool_used": attempt.tool_used,
            });
            if let Some(reason) = blocked_map.and_then(|m| m.get(&attempt.run_id)) {
                let mut b = row;
                b["block_reason"] = json!(reason);
                blocked.push(b);
            } else if attempt.terminal.is_some() {
                completed.push(row);
            } else if hibernated {
                pending_recovery.push(row);
            } else {
                active.push(row);
            }
        }
        for step in &self.document.steps {
            if matches!(step.kind, crate::orchestration::OrchStepKind::Task { .. })
                && !seen_steps.contains(&step.id)
            {
                pending.push(json!({
                    "task_id": step.id,
                    "status": "pending",
                }));
            }
        }
        json!({
            "completed": completed,
            "active": active,
            "pending": pending,
            "pending_recovery": pending_recovery,
            "blocked": blocked,
        })
    }

    /// Prepares a durable multi-agent collaboration under
    /// `AF-R34-DURABLE-COLLABORATION-GRANT-001` (at most 4 Agents and 8 child
    /// Runs). Commits `CollabSealFact`, `CollabOwnerFact(gen=1)`, and initial
    /// `CollabControlSnapshotFact(rev=1)` via P41/P35/P43/P36 Store Authority.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_durable(
        runtime: &AgentRuntime,
        document: OrchestrationDocument,
        binding: OrchestrationBinding,
        execution_id: &str,
        instance_id: &str,
        authority: crate::durable_takeover::R32HostAuthority,
        run_root: std::path::PathBuf,
        outer_session: &str,
        project: &str,
    ) -> Result<Self, CompositionError> {
        crate::durable_takeover::verify_round34_owner_grant()?;
        if document.agents.len() > crate::durable_collaboration::MAX_DURABLE_COLLAB_AGENTS {
            return Err(CompositionError::new(
                "r34_collab_resource_limit",
                format!(
                    "Round34 grant permits at most {} agents per collaboration (got {})",
                    crate::durable_collaboration::MAX_DURABLE_COLLAB_AGENTS,
                    document.agents.len()
                ),
            ));
        }
        authority.contain_run_root(&run_root)?;
        let mut instance = Self::prepare(runtime, document, binding, execution_id, instance_id)?;
        let mut pinned_agents = Vec::new();
        for bound in instance.binding.rows.values() {
            let inst = runtime.instance(&bound.instance_id).ok_or_else(|| {
                CompositionError::new("orchestration_binding_rejected", "bound instance missing")
            })?;
            let def = runtime.definition(&inst.definition_id).ok_or_else(|| {
                CompositionError::new("orchestration_binding_rejected", "bound definition missing")
            })?;
            let adapter_snapshot_digest = crate::durable_run::fact_digest(
                &json!(
                    def.adapter_bindings
                        .iter()
                        .map(|b| (&b.component, &b.adapter_id, &b.role))
                        .collect::<Vec<_>>()
                )
                .to_string(),
            );
            pinned_agents.push(crate::durable_collaboration::PinnedCollabAgent {
                node: bound.node.clone(),
                definition_id: bound.definition_id.clone(),
                definition_version: bound.version.clone(),
                definition_digest: bound.definition_digest.clone(),
                instance_id: bound.instance_id.clone(),
                adapter_snapshot_digest,
                capabilities: def.capabilities.clone(),
            });
        }
        let mut store = crate::durable_collaboration::DurableCollaborationStore::open_or_create(
            &authority,
            outer_session,
            project,
            instance_id,
        )?;
        if store.state().seal.is_some() {
            return Err(CompositionError::new(
                "duplicate_orchestration_instance",
                format!("durable collaboration {instance_id} already exists on disk; use restore"),
            ));
        }
        let approved_root_digest =
            crate::durable_run::fact_digest(&authority.approved_root().to_string_lossy());
        let seal = crate::durable_collaboration::CollabSealFact {
            instance_id: instance_id.to_owned(),
            execution_id: execution_id.to_owned(),
            outer_session: outer_session.to_owned(),
            project: project.to_owned(),
            approved_root_digest,
            grant_id: crate::durable_takeover::R34_GRANT_ID.to_owned(),
            document_canonical_json: instance.document.export(),
            document_digest: instance.document.document_digest.clone(),
            binding_digest: instance.binding.binding_digest.clone(),
            bound_agents: pinned_agents,
            max_agents: crate::durable_collaboration::MAX_DURABLE_COLLAB_AGENTS,
            max_child_runs: crate::durable_collaboration::MAX_DURABLE_COLLAB_CHILD_RUNS,
        };
        store.record(crate::durable_collaboration::CollabFact::Seal(seal))?;
        let owner_id = authority.new_owner_id("r34-collab");
        let pid = std::process::id();
        let fence_digest = crate::durable_collaboration::CollabOwnerFact::compute_fence(
            instance_id,
            1,
            &owner_id,
            pid,
            None,
        );
        let owner = crate::durable_collaboration::CollabOwnerFact {
            instance_id: instance_id.to_owned(),
            owner_generation: 1,
            owner_id: owner_id.clone(),
            process_id: pid,
            previous_owner_generation: 0,
            previous_owner_id: None,
            previous_release_digest: None,
            old_exit_pid: None,
            old_exit_code: None,
            fence_digest: fence_digest.clone(),
        };
        store.record(crate::durable_collaboration::CollabFact::OwnerAcquire(
            owner,
        ))?;
        let shared_budget_rev = crate::durable_budget::DurableSharedBudgetStore::open(
            &authority,
            outer_session,
            project,
        )
        .map_or(0, |s| s.revision());
        instance.durable = Some(Box::new(DurableCollabRuntime {
            store: std::sync::Arc::new(std::sync::Mutex::new(store)),
            authority,
            run_root,
            outer_session: outer_session.to_owned(),
            project: project.to_owned(),
            owner_generation: 1,
            owner_id,
            fence_digest,
            shared_budget_revision: shared_budget_rev,
            shared_env_revision: 0,
            delegation_ids: BTreeMap::new(),
            fault_point: None,
            recovery_blocked_children: BTreeMap::new(),
            pending_delegations: BTreeMap::new(),
            child_max_turns_override: None,
            hibernated: false,
        }));
        instance.persist_durable_control_snapshot(None)?;
        Ok(instance)
    }

    /// Bounded advance for a durable collaboration with an optional per-child
    /// turn cap override (allowing clean deterministic mid-run pause points).
    pub fn advance_durable(
        &mut self,
        runtime: &mut AgentRuntime,
        max_actions: usize,
        child_max_turns_override: Option<u32>,
    ) -> Result<InstanceAdvance, CompositionError> {
        if let Some(dur) = self.durable.as_mut() {
            dur.child_max_turns_override = child_max_turns_override;
        }
        let outcome = self.advance(runtime, max_actions);
        if let Some(dur) = self.durable.as_mut() {
            dur.child_max_turns_override = None;
        }
        outcome
    }

    fn export_control_snapshot_json(&self) -> Value {
        let delegation_ids = self
            .durable
            .as_ref()
            .map(|d| d.delegation_ids.clone())
            .unwrap_or_default();
        let recovery_blocked_children = self
            .durable
            .as_ref()
            .map(|d| d.recovery_blocked_children.clone())
            .unwrap_or_default();
        json!({
            "phase": self.phase.as_str(),
            "cancel_requested": self.cancel_requested,
            "closed": self.closed,
            "advance_count": self.advance_count,
            "submission_seq": self.submission_seq,
            "blocked": self.blocked,
            "cleanup": self.cleanup.as_str(),
            "sessions": self.sessions,
            "results": self.results,
            "reports": self.reports.iter().map(StepReport::to_json).collect::<Vec<_>>(),
            "history": self.history.iter().map(ChildAttempt::to_state_json).collect::<Vec<_>>(),
            "drivers": self.drivers.iter().map(StepDriver::to_state_json).collect::<Vec<_>>(),
            "ledger": self.ledger.to_state_json(),
            "delegation_ids": delegation_ids,
            "recovery_blocked_children": recovery_blocked_children,
            "terminal_error": self.terminal_error.as_ref().map(|e| json!({"code": e.code(), "message": e.message()})),
        })
    }

    fn persist_durable_control_snapshot(
        &self,
        blocked_reason: Option<&str>,
    ) -> Result<(), CompositionError> {
        let Some(dur) = self.durable.as_ref() else {
            return Ok(());
        };
        if dur.fault_point
            == Some(
                crate::durable_collaboration::CollabFaultPoint::AfterOwnershipBeforeSnapshotCommit,
            )
        {
            return Err(CompositionError::new(
                "r34_collab_snapshot_commit_failed",
                "injected control snapshot commit failure after ownership acquisition",
            ));
        }
        let mut store = dur.store.lock().map_err(|_| {
            CompositionError::new("r34_collab_store_poisoned", "collaboration store poisoned")
        })?;
        store.reload()?;
        let revision = store.state().next_snapshot_revision();
        let snapshot_json = self.export_control_snapshot_json();
        let snapshot_digest = crate::durable_run::fact_digest(&snapshot_json.to_string());
        let fact = crate::durable_collaboration::CollabFact::ControlSnapshot(
            crate::durable_collaboration::CollabControlSnapshotFact {
                instance_id: self.instance_id.clone(),
                revision,
                owner_generation: dur.owner_generation,
                owner_id: dur.owner_id.clone(),
                fence_digest: dur.fence_digest.clone(),
                phase: self.phase.as_str().to_owned(),
                cancel_requested: self.cancel_requested,
                closed: self.closed,
                advance_count: self.advance_count,
                submission_seq: self.submission_seq,
                cleanup_state: self.cleanup.as_str().to_owned(),
                blocked_reason: blocked_reason.map(str::to_owned),
                shared_budget_revision: dur.shared_budget_revision,
                shared_env_revision: dur.shared_env_revision,
                snapshot_json,
                snapshot_digest,
            },
        );
        let _ = store.record(fact)?;
        Ok(())
    }

    fn record_durable_owner_release(
        &self,
        reason: &str,
        child_run_states: Value,
    ) -> Result<(), CompositionError> {
        let Some(dur) = self.durable.as_ref() else {
            return Ok(());
        };
        let mut store = dur.store.lock().map_err(|_| {
            CompositionError::new("r34_collab_store_poisoned", "collaboration store poisoned")
        })?;
        store.reload()?;
        if store.state().current_owner_released() {
            return Ok(());
        }
        let safe_point_revision = store
            .state()
            .latest_snapshot()
            .map_or(0, |snap| snap.revision);
        let fact = crate::durable_collaboration::CollabFact::OwnerRelease(
            crate::durable_collaboration::CollabOwnerReleaseFact {
                instance_id: self.instance_id.clone(),
                owner_generation: dur.owner_generation,
                owner_id: dur.owner_id.clone(),
                release_reason: reason.to_owned(),
                safe_point_revision,
                child_run_states,
            },
        );
        let _ = store.record(fact)?;
        Ok(())
    }

    /// Safely pauses and releases ownership of a durable collaboration at a
    /// persistent safe point without cancelling unfinished child Runs, without
    /// touching unrelated Runs/Sessions, and without shutting down the global
    /// Worker facility.
    pub fn hibernate_durable(
        &mut self,
        runtime: &mut AgentRuntime,
    ) -> Result<Value, CompositionError> {
        self.ensure_open()?;
        if self.durable.is_none() {
            return Err(CompositionError::new(
                "r34_collab_not_durable",
                "only durable collaboration instances support safe hibernation",
            ));
        }
        // Check every active child Run has no active/undisposed pending effects
        // before releasing its execution owner.
        let active = self.active_children();
        let inject_child_close_failure = self.durable.as_mut().is_some_and(|dur| {
            if dur.fault_point
                == Some(crate::durable_collaboration::CollabFaultPoint::BeforeChildClose)
            {
                dur.fault_point = None;
                true
            } else {
                false
            }
        });
        if inject_child_close_failure && !active.is_empty() {
            return Err(CompositionError::new(
                "r34_collab_child_close_failed",
                format!(
                    "injected close failure for child run {}; collaboration identity and owner are retained",
                    active[0].run_id
                ),
            ));
        }
        let mut child_states = Vec::new();
        let mut nonterminal_runs = Vec::new();
        for child in &active {
            let is_commit_blocked =
                runtime.repository().status_of(&child.run_id).ok() == Some("commit_blocked");
            if !is_commit_blocked
                && let Ok(pending) = runtime.pending_effects(&child.session_id, &child.run_id)
                && !pending.is_empty()
            {
                return Err(CompositionError::new(
                    "r34_collab_unsafe_pause_point",
                    format!(
                        "child run {} still has {} pending in-flight effect(s); pause only at a persistent safe point",
                        child.run_id,
                        pending.len()
                    ),
                ));
            }
            let view = runtime.repository().r32_recovery_view(&child.run_id)?;
            if !view["terminal"].is_null() {
                // Child Run already committed terminal on disk (e.g. interrupted
                // before coordination settlement); no OwnerRelease or nonterminal
                // detach is needed and recovery will reconcile it read-only.
                child_states.push(json!({
                    "task_id": child.task_id,
                    "run_id": child.run_id,
                    "owner_generation": view["owner_generation"],
                    "owner_released": view["owner_released"],
                    "terminal": view["terminal"],
                }));
                continue;
            }
            if view["owner_released"] != true {
                runtime
                    .repository_mut()
                    .close_execution_owner(&child.run_id)?;
            }
            let after = runtime.repository().r32_recovery_view(&child.run_id)?;
            child_states.push(json!({
                "task_id": child.task_id,
                "run_id": child.run_id,
                "owner_generation": after["owner_generation"],
                "owner_released": after["owner_released"],
                "terminal": after["terminal"],
            }));
            nonterminal_runs.push(child.run_id.clone());
        }
        for attempt in &self.history {
            if attempt.terminal.is_some() {
                child_states.push(json!({
                    "task_id": attempt.task_id,
                    "run_id": attempt.run_id,
                    "terminal": attempt.terminal,
                }));
            }
        }
        // Also safely release any child Run that was created on disk during a
        // fault-injection before bind (not yet tracked in `active_children`).
        let extra_delegation_runs: Vec<String> = if let Some(dur) = self.durable.as_ref() {
            let store = dur.store.lock().map_err(|_| {
                CompositionError::new(
                    "r34_collab_store_poisoned",
                    "durable collaboration store lock poisoned during hibernate",
                )
            })?;
            store
                .state()
                .delegations
                .values()
                .map(|del| del.child_run_id.clone())
                .filter(|run_id| !nonterminal_runs.contains(run_id))
                .collect()
        } else {
            Vec::new()
        };
        for child_run_id in extra_delegation_runs {
            if runtime.repository().status_of(&child_run_id).is_ok() {
                let view = runtime.repository().r32_recovery_view(&child_run_id)?;
                if view["terminal"].is_null() && view["owner_released"] != true {
                    runtime
                        .repository_mut()
                        .close_execution_owner(&child_run_id)
                        .map_err(|error| {
                            CompositionError::new(
                                "r34_collab_child_close_failed",
                                format!(
                                    "failed to close child run {child_run_id} during hibernate: {error}"
                                ),
                            )
                        })?;
                    let after = runtime.repository().r32_recovery_view(&child_run_id)?;
                    if after["owner_released"] != true {
                        return Err(CompositionError::new(
                            "r34_collab_child_close_failed",
                            format!(
                                "child run {child_run_id} did not durably release owner during hibernate"
                            ),
                        ));
                    }
                    nonterminal_runs.push(child_run_id);
                }
            }
        }
        // Verify every active non-terminal child run durably released its owner
        // before claiming safe hibernation.
        for run_id in &nonterminal_runs {
            let verify = runtime.repository().r32_recovery_view(run_id)?;
            if verify["terminal"].is_null() && verify["owner_released"] != true {
                return Err(CompositionError::new(
                    "r34_collab_child_close_failed",
                    format!(
                        "child run {run_id} owner_released is not true; refusing to claim safe hibernate"
                    ),
                ));
            }
        }
        self.persist_durable_control_snapshot(None)?;
        self.record_durable_owner_release("safe_hibernate", Value::Array(child_states.clone()))?;
        let sessions = self.sessions.values().cloned().collect::<Vec<_>>();
        runtime.detach_collaboration_resources(&sessions, &nonterminal_runs)?;
        if let Some(dur) = self.durable.as_mut() {
            dur.hibernated = true;
        }
        self.closed = true;
        Ok(json!({
            "instance_id": self.instance_id,
            "hibernated": true,
            "cancelled": false,
            "owner_generation": self.durable_owner_generation(),
            "released_nonterminal_runs": nonterminal_runs,
            "child_states": child_states,
            "safe_point": "committed_collab_and_child_owner_release",
        }))
    }

    /// Round38 shutdown supervision fact: everything the supervising launcher
    /// needs to mint this collaboration's exit receipt after REALLY reaping
    /// the host process. The facts carry no authority by themselves — the
    /// supervisor re-verifies the disk owner/release digests and the PID
    /// binding before recording, so a stale or forged manifest entry can
    /// never mint a receipt. `None` for non-durable instances or when the
    /// committed owner/release pair is incomplete (the safe-point contract
    /// of a legal hibernation).
    #[must_use]
    pub fn collab_supervision_fact(&self) -> Option<Value> {
        let dur = self.durable.as_ref()?;
        let store = dur.store.lock().ok()?;
        let state = store.state();
        let owner = state.current_owner()?;
        let release = state.current_release()?;
        Some(serde_json::json!({
            "outer_session": dur.outer_session,
            "project": dur.project,
            "instance_id": self.instance_id,
            "owner_generation": owner.owner_generation,
            "owner_id": owner.owner_id,
            "owner_process_id": owner.process_id,
            "owner_fact_digest": owner.digest(),
            "previous_release_digest": release.digest(),
        }))
    }

    /// Read-only inspection of a durable collaboration on disk: verifies seal,
    /// owner generation/release, exit receipt readiness, child run statuses,
    /// unknown effects, and shared Profile budget WITHOUT executing any call.
    pub fn durable_status(
        authority: &crate::durable_takeover::R32HostAuthority,
        run_root: &std::path::Path,
        outer_session: &str,
        project: &str,
        instance_id: &str,
    ) -> Result<Value, CompositionError> {
        let store = crate::durable_collaboration::DurableCollaborationStore::open_existing(
            authority,
            outer_session,
            project,
            instance_id,
        )?;
        let state = store.state();
        let seal = state.seal.as_ref().ok_or_else(|| {
            CompositionError::new("r34_collab_seal_missing", "collaboration seal missing")
        })?;
        let owner = state.current_owner().ok_or_else(|| {
            CompositionError::new("r34_collab_owner_missing", "collaboration owner missing")
        })?;
        let release = state.current_release();
        let collab_exit_ready = release.is_some_and(|rel| {
            authority
                .load_collab_exit_receipt(
                    outer_session,
                    project,
                    instance_id,
                    owner.owner_generation,
                    &owner.owner_id,
                    owner.process_id,
                    &owner.digest(),
                    &rel.digest(),
                )
                .is_ok()
        });
        let mut children = Vec::new();
        for del_id in &state.delegation_order {
            let del = &state.delegations[del_id];
            let bound = state.bounds.contains_key(del_id);
            let settled = state.settlements.get(del_id);
            let disk_view = crate::durable_run::DurableRunStore::open_view_from_store(
                run_root,
                &del.child_run_id,
            )
            .ok();
            let (disk_exists, unknown_count, child_released, child_exit_ready, disk_owner_gen) =
                if let Some(view) = &disk_view {
                    if let Ok(r32) =
                        crate::durable_takeover::verify_r32_facts(&del.child_run_id, view.facts())
                    {
                        let unk = r32.unknown_effects().len();
                        let cur_owner = r32.current_owner();
                        let cur_rel = cur_owner.and_then(|o| {
                            r32.releases
                                .iter()
                                .find(|r| r.owner_generation == o.owner_generation)
                        });
                        let exit_ok = match (cur_owner, cur_rel) {
                            (Some(o), Some(r)) => {
                                authority.load_exit_receipt(run_root, o, r).is_ok()
                            }
                            _ => false,
                        };
                        (
                            true,
                            unk,
                            r32.current_owner_released(),
                            exit_ok,
                            cur_owner.map(|o| o.owner_generation),
                        )
                    } else {
                        (true, 0, false, false, None)
                    }
                } else {
                    (false, 0, false, false, None)
                };
            children.push(json!({
                "delegation_id": del_id,
                "task_id": del.task_id,
                "node": del.node,
                "child_run_id": del.child_run_id,
                "reservation_id": del.reservation_id,
                "bound": bound,
                "settled": settled.is_some(),
                "settled_outcome": settled.map(|s| s.terminal_outcome.clone()),
                "disk_run_exists": disk_exists,
                "disk_owner_generation": disk_owner_gen,
                "child_owner_released": child_released,
                "child_exit_receipt_ready": child_exit_ready,
                "unknown_effects": unknown_count,
            }));
        }
        let shared_budget = crate::durable_budget::DurableSharedBudgetStore::open(
            authority,
            outer_session,
            project,
        )
        .ok()
        .map(|s| json!({"revision": s.revision(), "state": s.state().to_json()}));
        let snap = state.latest_snapshot();
        Ok(json!({
            "instance_id": instance_id,
            "execution_id": seal.execution_id,
            "document_digest": seal.document_digest,
            "binding_digest": seal.binding_digest,
            "grant_id": seal.grant_id,
            "owner_generation": owner.owner_generation,
            "owner_id": owner.owner_id,
            "owner_released": release.is_some(),
            "collab_exit_receipt_ready": collab_exit_ready,
            "snapshot_revision": snap.map(|s| s.revision),
            "phase": snap.map(|s| s.phase.clone()),
            "cancel_requested": snap.is_some_and(|s| s.cancel_requested),
            "children": children,
            "shared_budget": shared_budget,
        }))
    }

    /// Verifies grant, HostAuthority, exact binding pins, signed collaboration
    /// exit receipt, and shared Profile budget; acquires the next collaboration
    /// OwnerGeneration; reconciles all 5 delegation/settlement persistence
    /// boundaries against authoritative on-disk child `DurableRunStore`s;
    /// restores completed child Runs read-only (`handler_calls == 0`) and takes
    /// over unfinished child Runs via R32.
    ///
    /// If any child Run has Unknown effects or fails takeover while another
    /// child succeeded, the collaboration instance and all acquired ownership
    /// are RETAINED in `CollaborationPhase::RecoveryBlocked` (never dropped or
    /// auto-retried).
    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)]
    pub fn restore_durable(
        runtime: &mut AgentRuntime,
        authority: crate::durable_takeover::R32HostAuthority,
        run_root: std::path::PathBuf,
        outer_session: &str,
        project: &str,
        instance_id: &str,
        profile_budget_snapshot: Option<&crate::persistent_session::ProfileBudgetSnapshot>,
        snapshot_commit_fault: bool,
    ) -> Result<(Self, Value), CompositionError> {
        crate::durable_takeover::verify_round34_owner_grant()?;
        authority.contain_run_root(&run_root)?;
        let mut store = crate::durable_collaboration::DurableCollaborationStore::open_existing(
            &authority,
            outer_session,
            project,
            instance_id,
        )?;
        let state = store.state().clone();
        let seal = state.seal.as_ref().ok_or_else(|| {
            CompositionError::new(
                "r34_collab_seal_missing",
                "collaboration genesis seal missing",
            )
        })?;
        let previous_owner = state.current_owner().ok_or_else(|| {
            CompositionError::new("r34_collab_owner_missing", "collaboration owner missing")
        })?;
        let previous_release = state.current_release().ok_or_else(|| {
            CompositionError::new(
                "r34_collab_active_owner",
                "previous collaboration owner has not legally released ownership",
            )
        })?;
        let collab_exit = authority.load_collab_exit_receipt(
            outer_session,
            project,
            instance_id,
            previous_owner.owner_generation,
            &previous_owner.owner_id,
            previous_owner.process_id,
            &previous_owner.digest(),
            &previous_release.digest(),
        )?;

        // Re-verify exact historical document and pinned Agent definitions &
        // adapters (fail closed on missing or altered dependency; never latest).
        let document = OrchestrationDocument::parse(&seal.document_canonical_json)?;
        if document.document_digest != seal.document_digest {
            return Err(CompositionError::new(
                "historical_dependency_missing",
                "collaboration document digest does not match genesis seal",
            ));
        }
        let binding = document.bind(runtime).map_err(|e| {
            CompositionError::new(
                "historical_dependency_missing",
                format!("cannot bind pinned collaboration agents: {e}"),
            )
        })?;
        if binding.binding_digest != seal.binding_digest {
            return Err(CompositionError::new(
                "historical_dependency_missing",
                "current Agent definitions/instances do not match pinned collaboration binding digest",
            ));
        }
        for pinned in &seal.bound_agents {
            let inst = runtime.instance(&pinned.instance_id).ok_or_else(|| {
                CompositionError::new(
                    "historical_dependency_missing",
                    format!("pinned agent instance {} is missing", pinned.instance_id),
                )
            })?;
            let def = runtime.definition(&inst.definition_id).ok_or_else(|| {
                CompositionError::new(
                    "historical_dependency_missing",
                    format!(
                        "pinned agent definition {} is missing",
                        pinned.definition_id
                    ),
                )
            })?;
            let current_adapter_digest = crate::durable_run::fact_digest(
                &json!(
                    def.adapter_bindings
                        .iter()
                        .map(|b| (&b.component, &b.adapter_id, &b.role))
                        .collect::<Vec<_>>()
                )
                .to_string(),
            );
            if def.definition_digest != pinned.definition_digest
                || current_adapter_digest != pinned.adapter_snapshot_digest
            {
                return Err(CompositionError::new(
                    "historical_dependency_missing",
                    format!(
                        "pinned agent {} definition/adapter digest differs from sealed collaboration history",
                        pinned.node
                    ),
                ));
            }
        }

        // Reconcile shared Profile budget against ALL real child Run stores so
        // historical consumption can never refresh or disappear.
        let child_run_ids: Vec<String> = state
            .delegation_order
            .iter()
            .map(|id| state.delegations[id].child_run_id.clone())
            .collect();
        let mut shared_budget = crate::durable_budget::DurableSharedBudgetStore::open(
            &authority,
            outer_session,
            project,
        )?;
        let mut all_ceilings = BTreeMap::new();
        for pinned in &seal.bound_agents {
            if let Ok((_, handler)) = runtime.persistent_execution(&pinned.instance_id, instance_id)
            {
                all_ceilings.extend(handler.sealed_profile_ceilings());
            }
        }
        shared_budget.reconcile_from_run_facts(&run_root, &child_run_ids, &all_ceilings)?;
        let durable_ledger = shared_budget.state().to_profile_budget_ledger();
        if let Some(live_ledger) = runtime.profile_budget_ledger() {
            let mut merged = live_ledger;
            for (k, v) in &durable_ledger.model_calls {
                let row = merged.model_calls.entry(k.clone()).or_insert(0);
                *row = (*row).max(*v);
            }
            for (k, v) in &durable_ledger.tool_executions {
                let row = merged.tool_executions.entry(k.clone()).or_insert(0);
                *row = (*row).max(*v);
            }
            runtime.restore_profile_budget_ledger(&merged)?;
        }

        // Acquire the new collaboration OwnerGeneration atomically via P35+P36 CAS.
        let new_gen = previous_owner.owner_generation.saturating_add(1);
        let new_owner_id = authority.new_owner_id("r34-collab-takeover");
        let pid = std::process::id();
        let prev_release_digest = previous_release.digest();
        let fence_digest = crate::durable_collaboration::CollabOwnerFact::compute_fence(
            instance_id,
            new_gen,
            &new_owner_id,
            pid,
            Some(&prev_release_digest),
        );
        let new_owner = crate::durable_collaboration::CollabOwnerFact {
            instance_id: instance_id.to_owned(),
            owner_generation: new_gen,
            owner_id: new_owner_id.clone(),
            process_id: pid,
            previous_owner_generation: previous_owner.owner_generation,
            previous_owner_id: Some(previous_owner.owner_id.clone()),
            previous_release_digest: Some(prev_release_digest),
            old_exit_pid: Some(collab_exit.process_id),
            old_exit_code: Some(collab_exit.exit_code),
            fence_digest: fence_digest.clone(),
        };
        store.record(crate::durable_collaboration::CollabFact::OwnerAcquire(
            new_owner,
        ))?;

        // Reconstruct OrchestrationInstance from the latest verified control snapshot.
        let latest_snap = state.latest_snapshot().ok_or_else(|| {
            CompositionError::new(
                "r34_collab_snapshot_missing",
                "collaboration has no committed control snapshot",
            )
        })?;
        let snap = &latest_snap.snapshot_json;
        let phase = CollaborationPhase::parse(&parse_str(snap, "phase")?).ok_or_else(|| {
            CompositionError::new("r34_collab_snapshot_invalid", "invalid collaboration phase")
        })?;
        let mut sessions = BTreeMap::new();
        if let Some(obj) = snap["sessions"].as_object() {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    sessions.insert(k.clone(), s.to_owned());
                }
            }
        }
        let mut results = BTreeMap::new();
        if let Some(obj) = snap["results"].as_object() {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    results.insert(k.clone(), s.to_owned());
                }
            }
        }
        let reports = snap["reports"]
            .as_array()
            .ok_or_else(|| CompositionError::new("r34_collab_snapshot_invalid", "reports array"))?
            .iter()
            .map(step_report_from_json)
            .collect::<Result<Vec<_>, _>>()?;
        let history = snap["history"]
            .as_array()
            .ok_or_else(|| CompositionError::new("r34_collab_snapshot_invalid", "history array"))?
            .iter()
            .map(ChildAttempt::from_state_json)
            .collect::<Result<Vec<_>, _>>()?;
        let drivers = snap["drivers"]
            .as_array()
            .ok_or_else(|| CompositionError::new("r34_collab_snapshot_invalid", "drivers array"))?
            .iter()
            .map(StepDriver::from_state_json)
            .collect::<Result<Vec<_>, _>>()?;
        let ledger = BudgetLedger::from_state_json(document.budget.clone(), &snap["ledger"])?;
        let mut delegation_ids = BTreeMap::new();
        for (del_id, del) in &state.delegations {
            delegation_ids.insert(del.child_run_id.clone(), del_id.clone());
        }
        let terminal_error = if snap["terminal_error"].is_null() {
            None
        } else {
            let msg = parse_str(&snap["terminal_error"], "message")?;
            Some(CompositionError::new("r34_collab_restored_error", msg))
        };

        let mut instance = Self {
            instance_id: instance_id.to_owned(),
            execution_id: seal.execution_id.clone(),
            document,
            binding,
            phase,
            cancel_requested: parse_bool(snap, "cancel_requested")?,
            closed: false,
            advance_count: parse_u64(snap, "advance_count")?,
            ledger,
            sessions,
            drivers,
            results,
            reports,
            history,
            terminal_error,
            extra_errors: Vec::new(),
            blocked: parse_bool(snap, "blocked")?,
            submission_seq: parse_u64(snap, "submission_seq")?,
            cleanup: cleanup_from_str(&parse_str(snap, "cleanup")?),
            events: VecDeque::with_capacity(ORCH_EVENT_RETENTION),
            event_seq: 0,
            durable: Some(Box::new(DurableCollabRuntime {
                store: std::sync::Arc::new(std::sync::Mutex::new(store)),
                authority: authority.clone(),
                run_root: run_root.clone(),
                outer_session: outer_session.to_owned(),
                project: project.to_owned(),
                owner_generation: new_gen,
                owner_id: new_owner_id.clone(),
                fence_digest,
                shared_budget_revision: shared_budget.revision(),
                shared_env_revision: latest_snap.shared_env_revision,
                delegation_ids,
                fault_point: None,
                recovery_blocked_children: BTreeMap::new(),
                pending_delegations: BTreeMap::new(),
                child_max_turns_override: None,
                hibernated: false,
            })),
        };

        // Ensure every recorded node session exists with exact deterministic ID.
        let session_nodes: Vec<(String, String)> = instance
            .sessions
            .iter()
            .map(|(n, s)| (n.clone(), s.clone()))
            .collect();
        for (node, expected_session_id) in session_nodes {
            let target_instance = instance.binding.instance_of(&node)?.to_owned();
            runtime.ensure_collaboration_node_session(
                &target_instance,
                &instance.execution_id,
                &node,
                &expected_session_id,
            )?;
        }

        // Reconcile ALL 5 delegation/settlement boundaries against real on-disk
        // child `DurableRunStore`s and take over unfinished child Runs.
        let mut terminal_restored = Vec::new();
        let mut nonterminal_taken_over = Vec::new();
        let mut uncreated_pending = Vec::new();
        let mut reconciled_boundaries = Vec::new();
        let mut blocked_children = BTreeMap::new();

        for del_id in &state.delegation_order {
            let del = &state.delegations[del_id];
            instance.submission_seq = instance.submission_seq.max(del.submission_seq);
            // Ensure node session exists for this delegation.
            if !instance.sessions.contains_key(&del.node) {
                runtime.ensure_collaboration_node_session(
                    &del.target_instance_id,
                    &instance.execution_id,
                    &del.node,
                    &del.target_session_id,
                )?;
                instance
                    .sessions
                    .insert(del.node.clone(), del.target_session_id.clone());
            }
            let disk_view = crate::durable_run::DurableRunStore::open_view_from_store(
                &run_root,
                &del.child_run_id,
            );
            let Ok(view) = disk_view else {
                // Case 1: Delegation recorded, child Run NOT yet created on disk.
                if instance.cancel_requested {
                    let _ = instance.ledger.release_reservation(&del.reservation_id);
                    reconciled_boundaries.push(json!({
                        "case": "delegation_recorded_not_created_cancelled",
                        "delegation_id": del_id,
                        "child_run_id": del.child_run_id,
                    }));
                } else {
                    if let Some(dur) = instance.durable.as_mut() {
                        dur.pending_delegations
                            .insert(del.task_id.clone(), del.clone());
                    }
                    uncreated_pending.push(del.child_run_id.clone());
                    reconciled_boundaries.push(json!({
                        "case": "delegation_recorded_child_not_created",
                        "delegation_id": del_id,
                        "child_run_id": del.child_run_id,
                    }));
                }
                continue;
            };

            let r32_state =
                crate::durable_takeover::verify_r32_facts(&del.child_run_id, view.facts())
                    .map_err(crate::durable_run::DurableRunError::into_composition_error)?;
            let history_r31 = view.history_r31().ok_or_else(|| {
                CompositionError::new("historical_dependency_missing", "child missing r31 history")
            })?;
            let child_seal = r32_state.execution_seal.as_ref().ok_or_else(|| {
                CompositionError::new(
                    "takeover_execution_closure_missing",
                    "child missing R32 seal",
                )
            })?;

            // Case 2 check: Child Run exists on disk, but DelegationBound was not written.
            if !state.bounds.contains_key(del_id) {
                if !instance
                    .ledger
                    .reservations
                    .contains_key(&del.reservation_id)
                {
                    let _ = instance.ledger.reserve(del.depth);
                    let _ = instance.ledger.reserve_allowance(
                        &del.reservation_id,
                        Some(del.model_allowance),
                        Some(del.tool_allowance),
                    );
                }
                if instance
                    .ledger
                    .reservations
                    .get(&del.reservation_id)
                    .is_some_and(|r| r.phase == ReservationPhase::Reserved)
                {
                    instance
                        .ledger
                        .bind_reservation(&del.reservation_id, &del.child_run_id)?;
                    instance.ledger.commit_start(del.depth);
                }
                if let Some(dur) = instance.durable.as_ref()
                    && let Ok(mut s) = dur.store.lock()
                {
                    let _ = s.record(crate::durable_collaboration::CollabFact::DelegationBound(
                        crate::durable_collaboration::CollabDelegationBoundFact {
                            delegation_id: del_id.clone(),
                            instance_id: instance.instance_id.clone(),
                            child_run_id: del.child_run_id.clone(),
                            child_store_identity: crate::durable_run::store_identity_for(
                                &del.child_run_id,
                            ),
                            child_owner_generation: r32_state
                                .current_owner()
                                .map_or(1, |o| o.owner_generation),
                            reservation_id: del.reservation_id.clone(),
                        },
                    ));
                }
                reconciled_boundaries.push(json!({
                    "case": "child_created_projection_not_updated",
                    "delegation_id": del_id,
                    "child_run_id": del.child_run_id,
                }));
            }

            // Inspect whether this child Run reached terminal on disk via read-only replay.
            let replay_artifact = crate::durable_replay::recover_execution_artifact(
                runtime.repository().compile_world(),
                &view,
            )?;
            let budget_val = collaboration_budget(
                del.model_allowance,
                del.tool_allowance,
                u64::from(del.max_turns),
            );
            if let Some(outcome) = replay_artifact.state.workflow_outcome {
                // Terminal child Run: restore strictly read-only (zero business calls!).
                let (_, handler) =
                    runtime.persistent_execution(&del.target_instance_id, &del.child_run_id)?;
                let read_only = runtime
                    .repository_mut()
                    .restore_terminal_read_only(&del.child_run_id, handler)?;
                if read_only["handler_calls"] != 0 {
                    return Err(CompositionError::new(
                        "r32_read_only_replay_mismatch",
                        "completed collaboration child restoration invoked a business handler",
                    ));
                }
                let report = runtime.repository().report(&del.child_run_id)?;
                let model_used = (report
                    .invocations
                    .iter()
                    .filter(|i| i.role == "agent")
                    .count() as u64)
                    .max(report.budget_observation.model_calls as u64);
                let tool_used = (report
                    .invocations
                    .iter()
                    .filter(|i| i.role == "tool")
                    .count() as u64)
                    .max(report.budget_observation.tool_calls as u64);
                let result_text = report.outputs.last().map(|o| o.value.clone()).or_else(|| {
                    report
                        .workflow_results
                        .iter()
                        .rev()
                        .find_map(|r| r.value.clone())
                });
                let error_text = report.recovery_error.clone();
                let report_turns = report.turns;
                let terminal_str = outcome.as_str().to_owned();
                let result_digest =
                    crate::durable_run::fact_digest(result_text.as_deref().unwrap_or(""));
                let late_after_cancel = instance.cancel_requested && terminal_str != "cancelled";

                runtime.attach_recovered_collaboration_task(
                    &instance.instance_id,
                    &del.target_instance_id,
                    &del.target_session_id,
                    &del.child_run_id,
                    &del.input_text,
                    "terminal",
                    Some(terminal_str.clone()),
                    result_text.clone(),
                    error_text.clone(),
                    del.submission_seq,
                    budget_val,
                )?;

                // Case 3 & Case 4: Ensure CollabSettlementFact exists & matches,
                // settle BudgetLedger idempotently, and ensure StepDriver & results
                // reflect the settled terminal child without re-executing!
                let settlement_fact = crate::durable_collaboration::CollabSettlementFact {
                    delegation_id: del_id.clone(),
                    instance_id: instance.instance_id.clone(),
                    child_run_id: del.child_run_id.clone(),
                    reservation_id: del.reservation_id.clone(),
                    terminal_outcome: terminal_str.clone(),
                    result_text: result_text.clone(),
                    result_digest,
                    error: error_text.clone(),
                    model_used,
                    tool_used,
                    child_journal_turns: report_turns,
                    shared_budget_revision: shared_budget.revision(),
                    late_after_cancel,
                };
                if let Some(existing_settlement) = state.settlements.get(del_id) {
                    if existing_settlement.material_digest() != settlement_fact.material_digest() {
                        return Err(CompositionError::new(
                            "settlement_material_conflict",
                            format!(
                                "recorded settlement for {} conflicts with authoritative child Run facts",
                                del.child_run_id
                            ),
                        ));
                    }
                    if !instance.is_child_published_terminal(&del.task_id, &del.child_run_id) {
                        reconciled_boundaries.push(json!({
                            "case": "budget_settled_step_not_published",
                            "delegation_id": del_id,
                            "child_run_id": del.child_run_id,
                        }));
                    }
                } else {
                    if let Some(dur) = instance.durable.as_ref()
                        && let Ok(mut s) = dur.store.lock()
                    {
                        s.record(crate::durable_collaboration::CollabFact::Settlement(
                            settlement_fact,
                        ))?;
                    }
                    reconciled_boundaries.push(json!({
                        "case": "child_completed_result_not_consumed",
                        "delegation_id": del_id,
                        "child_run_id": del.child_run_id,
                    }));
                }
                if instance
                    .ledger
                    .reservations
                    .get(&del.reservation_id)
                    .is_some_and(|r| r.phase != ReservationPhase::Settled)
                {
                    let _ = instance.ledger.settle_reservation(
                        &del.reservation_id,
                        &del.child_run_id,
                        model_used,
                        tool_used,
                    );
                }
                instance.reconcile_terminal_child_into_drivers(
                    del,
                    &terminal_str,
                    result_text.clone(),
                    error_text.clone(),
                    model_used,
                    tool_used,
                    late_after_cancel,
                );
                terminal_restored.push(del.child_run_id.clone());
                continue;
            }

            // Nonterminal child Run on disk: ensure it is wired as Active in its
            // StepDriver, check Unknown effects (NO auto-retry!), and attempt R32
            // fenced takeover via the existing Run takeover mechanism.
            instance.reconcile_active_child_into_drivers(del);
            if !r32_state.unknown_effects().is_empty() {
                let reason = "r32_unknown_effect_recovery_blocked: child Run has Unknown dispatched effects; automatic retry is forbidden".to_owned();
                blocked_children.insert(del.child_run_id.clone(), reason.clone());
                runtime.attach_recovered_collaboration_task(
                    &instance.instance_id,
                    &del.target_instance_id,
                    &del.target_session_id,
                    &del.child_run_id,
                    &del.input_text,
                    "commit_blocked",
                    None,
                    None,
                    Some(reason),
                    del.submission_seq,
                    budget_val,
                )?;
                continue;
            }

            let child_takeover = (|| -> Result<(), CompositionError> {
                let child_prev = r32_state.current_owner().cloned().ok_or_else(|| {
                    CompositionError::new("r32_takeover_owner_missing", "child missing R32 owner")
                })?;
                let child_rel = r32_state
                    .releases
                    .iter()
                    .find(|r| r.owner_generation == child_prev.owner_generation)
                    .cloned()
                    .ok_or_else(|| {
                        CompositionError::new(
                            "r32_takeover_active_owner",
                            "child Run has no OwnerRelease",
                        )
                    })?;
                let child_exit = authority.load_exit_receipt(&run_root, &child_prev, &child_rel)?;
                let child_new_owner = authority.new_owner_id("r34-child-takeover");
                let child_grant = authority.issue_grant(
                    &run_root,
                    &del.child_run_id,
                    &history_r31.access,
                    "execution_takeover",
                    &child_new_owner,
                )?;
                let handler = runtime.persistent_handler_for_history(
                    &history_r31.document_json,
                    &child_seal.handler_closure,
                    &del.child_run_id,
                )?;
                if child_seal.handler_closure["profiles"].is_null() {
                    let _ = runtime.repository_mut().recover_run_r32(
                        &del.child_run_id,
                        handler,
                        &authority,
                        &child_grant,
                        &child_exit,
                    )?;
                } else {
                    let snapshot = profile_budget_snapshot.ok_or_else(|| {
                        CompositionError::new(
                            "restored_shared_budget_blocked",
                            "profile-bearing collaboration child takeover requires verified shared Profile budget snapshot",
                        )
                    })?;
                    let _ = runtime
                        .repository_mut()
                        .recover_run_r32_with_profile_budget(
                            &del.child_run_id,
                            handler,
                            &authority,
                            &child_grant,
                            &child_exit,
                            snapshot,
                        )?;
                }
                Ok(())
            })();

            match child_takeover {
                Ok(()) => {
                    runtime.attach_recovered_collaboration_task(
                        &instance.instance_id,
                        &del.target_instance_id,
                        &del.target_session_id,
                        &del.child_run_id,
                        &del.input_text,
                        "running",
                        None,
                        None,
                        None,
                        del.submission_seq,
                        budget_val,
                    )?;
                    nonterminal_taken_over.push(del.child_run_id.clone());
                }
                Err(error) => {
                    // Partial child takeover failure: retain collaboration
                    // instance AND all already-acquired child ownership in
                    // `RecoveryBlocked` so zero resources are lost.
                    let reason = format!("{}: {}", error.code(), error.message());
                    blocked_children.insert(del.child_run_id.clone(), reason.clone());
                    runtime.attach_recovered_collaboration_task(
                        &instance.instance_id,
                        &del.target_instance_id,
                        &del.target_session_id,
                        &del.child_run_id,
                        &del.input_text,
                        "recovery_required",
                        None,
                        None,
                        Some(reason),
                        del.submission_seq,
                        budget_val,
                    )?;
                }
            }
        }

        if let Some(dur) = instance.durable.as_mut() {
            dur.recovery_blocked_children = blocked_children.clone();
        }
        if blocked_children.is_empty() {
            instance.recompute_phase(false);
            if !instance.phase.is_terminal() && !instance.cancel_requested {
                instance.phase = CollaborationPhase::Running;
            }
        } else {
            instance.phase = CollaborationPhase::RecoveryBlocked;
        }
        if snapshot_commit_fault && let Some(dur) = instance.durable.as_mut() {
            dur.fault_point = Some(
                crate::durable_collaboration::CollabFaultPoint::AfterOwnershipBeforeSnapshotCommit,
            );
        }
        let mut snapshot_commit_error: Option<String> = None;
        if let Err(snap_err) =
            instance.persist_durable_control_snapshot(if blocked_children.is_empty() {
                None
            } else {
                Some("recovery_blocked_children_present")
            })
        {
            // Ownership of the collaboration and/or child runs has already been
            // acquired; retain the instance in `RecoveryBlocked` so collaboration
            // identity, child runs, and cleanup responsibility are never lost.
            let msg = format!("{}: {}", snap_err.code(), snap_err.message());
            instance.phase = CollaborationPhase::RecoveryBlocked;
            instance.blocked = true;
            if let Some(dur) = instance.durable.as_mut() {
                // The injected fault is one-shot; the same retained Store may
                // retry through a legal owner release/reopen, never a rebuild.
                dur.fault_point = None;
            }
            instance.extra_errors.push(snap_err);
            snapshot_commit_error = Some(msg);
        }
        let report = json!({
            "instance_id": instance.instance_id,
            "execution_id": instance.execution_id,
            "restored": true,
            "owner_generation": new_gen,
            "phase": instance.phase.as_str(),
            "recovery_blocked": !blocked_children.is_empty() || snapshot_commit_error.is_some(),
            "snapshot_commit_failed": snapshot_commit_error.is_some(),
            "snapshot_commit_error": snapshot_commit_error,
            "cleanup_responsibility_retained": true,
            "terminal_children_restored_read_only": terminal_restored,
            "nonterminal_children_taken_over": nonterminal_taken_over,
            "uncreated_pending_delegations": uncreated_pending,
            "blocked_children": blocked_children,
            "reconciled_boundaries": reconciled_boundaries,
            "shared_budget_revision": shared_budget.revision(),
        });
        Ok((instance, report))
    }

    fn is_child_published_terminal(&self, task_id: &str, child_run_id: &str) -> bool {
        fn ctl_done_for(ctl: &TaskController, task_id: &str, run_id: &str) -> bool {
            (ctl.task_id == task_id
                && ctl.is_done()
                && ctl.attempts.iter().any(|a| a.run_id == run_id))
                || ctl
                    .route
                    .as_ref()
                    .is_some_and(|b| ctl_done_for(&b.controller, task_id, run_id))
        }
        self.drivers.iter().any(|driver| match driver {
            StepDriver::Task { controller, .. } => ctl_done_for(controller, task_id, child_run_id),
            StepDriver::Sequence { controllers, .. } => controllers
                .iter()
                .any(|c| ctl_done_for(c, task_id, child_run_id)),
            StepDriver::Router { controller, .. } => controller
                .as_ref()
                .is_some_and(|c| ctl_done_for(c, task_id, child_run_id)),
            StepDriver::Supervise {
                active, archive, ..
            } => {
                active
                    .as_ref()
                    .is_some_and(|c| ctl_done_for(c, task_id, child_run_id))
                    || archive
                        .iter()
                        .any(|c| ctl_done_for(c, task_id, child_run_id))
            }
            StepDriver::FanOut { children, .. } => children
                .iter()
                .any(|c| ctl_done_for(c, task_id, child_run_id)),
            StepDriver::Empty => false,
        })
    }

    fn ensure_controller_for_delegation(
        &mut self,
        del: &crate::durable_collaboration::CollabDelegationFact,
    ) -> Option<&mut TaskController> {
        for driver in &mut self.drivers {
            match driver {
                StepDriver::Task { controller, .. } if controller.task_id == del.task_id => {
                    return Some(controller);
                }
                StepDriver::Sequence {
                    chain,
                    index,
                    depth,
                    carry,
                    controllers,
                    ..
                } => {
                    if let Some(pos) = controllers.iter().position(|c| c.task_id == del.task_id) {
                        return Some(&mut controllers[pos]);
                    }
                    if let Some(pos) = chain.iter().position(|s| s == &del.task_id) {
                        while controllers.len() <= pos {
                            let step_name = &chain[controllers.len()];
                            let node = node_of_step(&self.document, step_name).to_owned();
                            let input_text = if step_name == &del.task_id {
                                del.input_text.clone()
                            } else {
                                carry.clone()
                            };
                            controllers.push(TaskController::new(
                                step_name.clone(),
                                node,
                                *depth + 1,
                                "task".to_owned(),
                                ControllerInput::Explicit(input_text),
                                true,
                            ));
                        }
                        *index = (*index).max(pos);
                        return Some(&mut controllers[pos]);
                    }
                }
                StepDriver::Router {
                    selected,
                    controller,
                    depth,
                    ..
                } => {
                    if controller
                        .as_ref()
                        .is_some_and(|ctl| ctl.task_id == del.task_id)
                    {
                        return controller.as_mut();
                    }
                    if selected.as_deref() == Some(del.task_id.as_str()) {
                        let node = node_of_step(&self.document, &del.task_id).to_owned();
                        *controller = Some(TaskController::new(
                            del.task_id.clone(),
                            node,
                            *depth,
                            "router-branch".to_owned(),
                            ControllerInput::Explicit(del.input_text.clone()),
                            true,
                        ));
                        return controller.as_mut();
                    }
                }
                StepDriver::Supervise {
                    active,
                    worker,
                    reviewer,
                    depth,
                    ..
                } => {
                    if active
                        .as_ref()
                        .is_some_and(|ctl| ctl.task_id == del.task_id)
                    {
                        return active.as_mut();
                    }
                    if del.task_id == *worker || del.task_id == *reviewer {
                        let node = node_of_step(&self.document, &del.task_id).to_owned();
                        *active = Some(TaskController::new(
                            del.task_id.clone(),
                            node,
                            *depth,
                            del.role.clone(),
                            ControllerInput::Explicit(del.input_text.clone()),
                            true,
                        ));
                        return active.as_mut();
                    }
                }
                StepDriver::FanOut { children, .. } => {
                    if let Some(pos) = children.iter().position(|c| c.task_id == del.task_id) {
                        return Some(&mut children[pos]);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn reconcile_active_child_into_drivers(
        &mut self,
        del: &crate::durable_collaboration::CollabDelegationFact,
    ) {
        if !self.history.iter().any(|a| a.run_id == del.child_run_id) {
            self.history.push(ChildAttempt {
                task_id: del.task_id.clone(),
                role: del.role.clone(),
                attempt_no: del.attempt_no,
                session_id: del.target_session_id.clone(),
                run_id: del.child_run_id.clone(),
                reservation_id: del.reservation_id.clone(),
                delegation_seq: del.submission_seq,
                terminal: None,
                result: None,
                error: None,
                model_used: 0,
                tool_used: 0,
            });
        }
        if let Some(ctl) = self.ensure_controller_for_delegation(del) {
            if !ctl.attempts.iter().any(|a| a.run_id == del.child_run_id) {
                ctl.attempts.push(ChildAttempt {
                    task_id: del.task_id.clone(),
                    role: del.role.clone(),
                    attempt_no: del.attempt_no,
                    session_id: del.target_session_id.clone(),
                    run_id: del.child_run_id.clone(),
                    reservation_id: del.reservation_id.clone(),
                    delegation_seq: del.submission_seq,
                    terminal: None,
                    result: None,
                    error: None,
                    model_used: 0,
                    tool_used: 0,
                });
            }
            if matches!(ctl.state, TaskState::Pending) {
                ctl.state = TaskState::Active(ActiveRun {
                    run_id: del.child_run_id.clone(),
                    session_id: del.target_session_id.clone(),
                    reservation_id: del.reservation_id.clone(),
                    delegation_seq: del.submission_seq,
                    attempt_no: del.attempt_no,
                    role: del.role.clone(),
                });
            }
        }
    }

    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)]
    fn reconcile_terminal_child_into_drivers(
        &mut self,
        del: &crate::durable_collaboration::CollabDelegationFact,
        terminal: &str,
        result: Option<String>,
        error: Option<String>,
        model_used: u64,
        tool_used: u64,
        late_after_cancel: bool,
    ) {
        self.reconcile_active_child_into_drivers(del);
        for attempt in &mut self.history {
            if attempt.run_id == del.child_run_id {
                attempt.terminal = Some(terminal.to_owned());
                attempt.result.clone_from(&result);
                attempt.error.clone_from(&error);
                attempt.model_used = model_used;
                attempt.tool_used = tool_used;
            }
        }
        let effective_outcome = if late_after_cancel {
            "cancelled".to_owned()
        } else {
            terminal.to_owned()
        };
        if !late_after_cancel
            && terminal == "succeeded"
            && let Some(text) = &result
        {
            self.results.insert(del.task_id.clone(), text.clone());
        }
        let mut report_to_push = None;
        if let Some(ctl) = self.ensure_controller_for_delegation(del) {
            for attempt in &mut ctl.attempts {
                if attempt.run_id == del.child_run_id {
                    attempt.terminal = Some(terminal.to_owned());
                    attempt.result.clone_from(&result);
                    attempt.error.clone_from(&error);
                    attempt.model_used = model_used;
                    attempt.tool_used = tool_used;
                }
            }
            ctl.terminal = Some(TaskTerminal {
                outcome: effective_outcome.clone(),
                result: if late_after_cancel {
                    None
                } else {
                    result.clone()
                },
                error: error.clone(),
            });
            ctl.state = TaskState::Done;
            if ctl.emits_report && !ctl.report_pushed {
                ctl.report_pushed = true;
                report_to_push = Some(StepReport {
                    step_id: ctl.task_id.clone(),
                    kind: "task".to_owned(),
                    terminal: effective_outcome.clone(),
                    run_ids: ctl.attempts.iter().map(|a| a.run_id.clone()).collect(),
                    delegation_seqs: ctl.attempts.iter().map(|a| a.delegation_seq).collect(),
                    result: if late_after_cancel {
                        None
                    } else {
                        result.clone()
                    },
                    error: error.clone(),
                });
            }
        }
        if let Some(report) = report_to_push
            && !self.reports.iter().any(|r| r.step_id == report.step_id)
        {
            self.reports.push(report);
        }
        // Advance sequence index/carry cleanly if this completed task is the
        // current element of a Sequence driver.
        for driver in &mut self.drivers {
            if let StepDriver::Sequence {
                chain,
                index,
                carry,
                controllers,
                terminal: seq_terminal,
                ..
            } = driver
                && *index < chain.len()
                && chain[*index] == del.task_id
                && controllers.get(*index).is_some_and(TaskController::is_done)
            {
                if effective_outcome == "succeeded" {
                    if let Some(text) = &result {
                        carry.clone_from(text);
                    }
                    *index += 1;
                    if *index >= chain.len() {
                        *seq_terminal = Some(TaskTerminal {
                            outcome: "succeeded".to_owned(),
                            result: result.clone(),
                            error: None,
                        });
                    }
                } else {
                    *seq_terminal = Some(TaskTerminal {
                        outcome: effective_outcome.clone(),
                        result: None,
                        error: error.clone(),
                    });
                }
            }
        }
    }
}
