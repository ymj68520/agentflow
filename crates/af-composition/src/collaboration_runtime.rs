//! Managed, process-scoped collaboration runtime: the handoff repository that
//! makes the compatibility `execute` facade orphan-safe, and the
//! [`CollaborationSupervisor`] that schedules many retained
//! [`OrchestrationInstance`]s cooperatively inside one process.
//!
//! Nothing here is a second business state machine: every instance owns its
//! own phase machine, ledger, drivers and child runs. This module only (1)
//! retains instances a stateless facade could not finish, and (2) decides the
//! *order* in which retained instances are bounded-advanced. There is no
//! thread, no background task and no cross-process protocol: all progress
//! happens inside an explicit request call.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::{Value, json};

use crate::agent::AgentRuntime;
use crate::error::CompositionError;
use crate::orchestration_instance::{CollaborationPhase, InstanceAdvance, OrchestrationInstance};

// ---------------------------------------------------------------------------
// Handoff repository
// ---------------------------------------------------------------------------

/// Bounded number of retained handoff instances per runtime. Fail-closed:
/// once full, a facade cannot silently drop another active instance.
pub const MAX_ORCH_HANDOFFS: usize = 16;

/// One retained collaboration plus the independent reason it could not finish
/// inside the compatibility facade call.
#[derive(Debug, Clone)]
pub struct HandoffRecord {
    /// The still-owned instance (it may be active, waiting or failed).
    pub instance: OrchestrationInstance,
    /// Stable code of the original failure or stall that triggered the handoff.
    pub reason: String,
    /// Human detail of the original failure or stall.
    pub detail: String,
    /// Advance count reached when the instance was retained.
    pub at_advance: u64,
}

impl HandoffRecord {
    fn to_json(&self) -> Value {
        json!({
            "instance_id": self.instance.instance_id(),
            "execution_id": self.instance.execution_id(),
            "phase": self.instance.phase().as_str(),
            "reason": self.reason,
            "detail": self.detail,
            "at_advance": self.at_advance,
            "active_children": self.instance.active_children().len(),
            "cleanup_state": self.instance.cleanup_state().as_str(),
        })
    }
}

/// A retain that did not take ownership. The instance is returned so a full
/// store or an injected failure cannot drop active child runs.
#[derive(Debug)]
pub struct HandoffRejection {
    /// Why the store refused the handoff.
    pub error: CompositionError,
    /// The instance the caller still owns.
    pub instance: OrchestrationInstance,
}

impl HandoffRejection {
    /// Stable error code of the refusal.
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.error.code()
    }
}

/// Process-scoped, non-durable repository for collaborations the facade could
/// neither complete nor fully drain. A retained instance keeps owning every
/// active child run, so no run becomes orphaned; a caller can later take it
/// back and continue bounded advances or cancellation through the normal
/// instance protocol.
///
/// Capacity is reserved before a facade starts child runs. A retain that
/// fails returns the instance instead of dropping it.
#[derive(Debug, Clone)]
pub struct OrchestrationHandoffStore {
    handoffs: BTreeMap<String, HandoffRecord>,
    /// Slot ids reserved before a facade admits child runs.
    reserved: BTreeSet<String>,
    /// Experimental cap. Production uses [`MAX_ORCH_HANDOFFS`].
    limit: usize,
    /// Next retain fails once and returns the instance. Test injection only.
    fail_next_retain: bool,
}

impl Default for OrchestrationHandoffStore {
    fn default() -> Self {
        Self::with_limit(MAX_ORCH_HANDOFFS)
    }
}

impl OrchestrationHandoffStore {
    /// Creates an empty store at the production cap.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty store with an experimental cap. Tests use this to
    /// hit the real retain-failure path without allocating a full production
    /// set of runs.
    #[must_use]
    pub fn with_limit(limit: usize) -> Self {
        Self {
            handoffs: BTreeMap::new(),
            reserved: BTreeSet::new(),
            limit,
            fail_next_retain: false,
        }
    }

    /// Whether a parked handoff already owns this execution discriminator.
    #[must_use]
    pub fn retains_execution_id(&self, execution_id: &str) -> bool {
        self.handoffs
            .values()
            .any(|record| record.instance.execution_id() == execution_id)
    }

    /// Lowers the cap. Refused when the store already holds more than `limit`
    /// committed or reserved slots, so a live instance is never evicted.
    ///
    /// # Errors
    /// [`CompositionError`] when the new cap is below the occupied count.
    pub fn set_limit(&mut self, limit: usize) -> Result<(), CompositionError> {        if self.handoffs.len() + self.reserved.len() > limit {
            return Err(CompositionError::new(
                "orchestration_handoff_capacity",
                "cannot lower the handoff cap below the occupied slots",
            ));
        }
        self.limit = limit;
        Ok(())
    }

    /// Reserves one slot before a facade starts child runs. A full or
    /// duplicate store fails here, while the caller still owns every instance.
    ///
    /// # Errors
    /// [`CompositionError`] on a duplicate id or a full store.
    pub fn reserve(&mut self, instance_id: &str) -> Result<(), CompositionError> {
        if self.handoffs.contains_key(instance_id) || self.reserved.contains(instance_id) {
            return Err(CompositionError::new(
                "orchestration_handoff_duplicate",
                format!("handoff slot {instance_id} is already reserved or retained"),
            ));
        }
        if self.handoffs.len() + self.reserved.len() >= self.limit {
            return Err(CompositionError::new(
                "orchestration_handoff_capacity",
                format!("at most {} handoff slots can be reserved", self.limit),
            ));
        }
        self.reserved.insert(instance_id.to_owned());
        Ok(())
    }

    /// Drops a reservation that path B drained. A missing id is a no-op so a
    /// successful commit can always release afterwards.
    pub fn release_reservation(&mut self, instance_id: &str) {
        self.reserved.remove(instance_id);
    }

    /// Next [`Self::retain`] fails once and returns the instance. The slot is
    /// not consumed. Used by the facade fault-injection test.
    pub fn fail_next_retain(&mut self) {
        self.fail_next_retain = true;
    }

    /// Retains one instance under its own instance id. The store is bounded and
    /// fail-closed; a duplicate id or a full store is rejected rather than
    /// evicting an existing retained collaboration. On rejection the instance
    /// is returned to the caller.
    pub fn retain(
        &mut self,
        instance: OrchestrationInstance,
        reason: &str,
        detail: String,
    ) -> Result<String, Box<HandoffRejection>> {
        let id = instance.instance_id().to_owned();
        if self.fail_next_retain {
            self.fail_next_retain = false;
            return Err(Box::new(HandoffRejection {
                error: CompositionError::new(
                    "orchestration_handoff_injected",
                    format!("injected retain failure for instance {id}"),
                ),
                instance,
            }));
        }
        if self.handoffs.contains_key(&id) {
            return Err(Box::new(HandoffRejection {
                error: CompositionError::new(
                    "orchestration_handoff_duplicate",
                    format!("handoff store already retains instance {id}"),
                ),
                instance,
            }));
        }
        let reserved = self.reserved.remove(&id);
        if !reserved && self.handoffs.len() + self.reserved.len() >= self.limit {
            return Err(Box::new(HandoffRejection {
                error: CompositionError::new(
                    "orchestration_handoff_capacity",
                    format!("at most {} handoff instances are retained", self.limit),
                ),
                instance,
            }));
        }
        let at_advance = instance
            .inspect()
            .get("advance_count")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        self.handoffs.insert(
            id.clone(),
            HandoffRecord {
                instance,
                reason: reason.to_owned(),
                detail,
                at_advance,
            },
        );
        Ok(id)
    }

    /// Takes a retained instance back for explicit ownership.
    #[must_use]
    pub fn take(&mut self, instance_id: &str) -> Option<HandoffRecord> {
        self.handoffs.remove(instance_id)
    }

    /// Read-only access to one retained record.
    #[must_use]
    pub fn get(&self, instance_id: &str) -> Option<&HandoffRecord> {
        self.handoffs.get(instance_id)
    }

    /// Whether the store retains an instance with this id.
    #[must_use]
    pub fn contains(&self, instance_id: &str) -> bool {
        self.handoffs.contains_key(instance_id)
    }

    /// Number of retained instances.
    #[must_use]
    pub fn len(&self) -> usize {
        self.handoffs.len()
    }

    /// Whether the store is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.handoffs.is_empty()
    }

    /// Whether any retained collaboration still owns this AgentSession.
    #[must_use]
    pub fn owns_session(&self, session_id: &str) -> bool {
        self.handoffs
            .values()
            .any(|record| !record.instance.is_closed() && record.instance.owns_session(session_id))
    }

    /// Stable JSON evidence of every retained instance.
    #[must_use]
    pub fn list(&self) -> Vec<Value> {
        self.handoffs.values().map(HandoffRecord::to_json).collect()
    }
}

// ---------------------------------------------------------------------------
// Multi-collaboration supervisor
// ---------------------------------------------------------------------------

/// Maximum concurrently retained managed collaborations.
pub const SUPERVISED_INSTANCE_CAP: usize = 32;
/// Maximum closed-instance summaries kept for history.
pub const SUPERVISED_HISTORY_CAP: usize = 64;
/// Default per-round total action budget when a caller names none.
pub const SUPERVISOR_DEFAULT_ROUND_ACTIONS: usize = 16;
/// Hard upper bound on one scheduling round, so one request can never drive
/// unbounded work.
pub const SUPERVISOR_MAX_ROUND_ACTIONS: usize = 128;

/// Per-instance scheduling metadata. The business state stays inside the
/// instance; this only tracks queue position and round statistics.
#[derive(Debug, Clone)]
struct ManagedEntry {
    instance: OrchestrationInstance,
    /// Set false while the instance is parked without runnable work, so a
    /// round never busy-polls it; an explicit advance re-admits it.
    runnable: bool,
    /// Actions consumed across all scheduling rounds.
    actions_used: u64,
    /// Last advance result token for evidence.
    last_phase: String,
}

/// One closed-instance summary retained after terminal cleanup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisorHistoryRow {
    /// Closed instance id.
    pub instance_id: String,
    /// Execution discriminator.
    pub execution_id: String,
    /// Terminal phase token.
    pub terminal: String,
    /// Total scheduled actions consumed.
    pub actions_used: u64,
}

impl SupervisorHistoryRow {
    fn to_json(&self) -> Value {
        json!({
            "instance_id": self.instance_id,
            "execution_id": self.execution_id,
            "terminal": self.terminal,
            "actions_used": self.actions_used,
        })
    }
}

/// The report of one fair scheduling round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisorRound {
    /// Total business actions actually performed.
    pub actions: usize,
    /// Ids advanced, in round-robin order (repeats mean a second turn).
    pub advanced: Vec<String>,
    /// Ids that parked without progress during the round.
    pub parked: Vec<String>,
    /// Ids that reached a terminal phase during the round.
    pub terminated: Vec<String>,
    /// Ids whose cancellation drain was prioritized.
    pub cancelled: Vec<String>,
    /// Whether the round stopped because the total action budget was spent
    /// (`false` means no runnable work remained).
    pub budget_spent: bool,
}

impl SupervisorRound {
    /// Stable JSON evidence row.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "actions": self.actions,
            "advanced": self.advanced,
            "parked": self.parked,
            "terminated": self.terminated,
            "cancelled": self.cancelled,
            "budget_spent": self.budget_spent,
        })
    }
}

/// Single-process, cooperative manager for multiple collaboration instances.
///
/// It creates, lists, selects and observes instances, advances one named
/// instance or fairly round-robins several under a per-round total action
/// cap, prioritizes cancellation drains, and bounds both active capacity and
/// retained history. It never runs work between requests and never starts a
/// thread; it is an ordering layer over the existing bounded instance
/// `advance` contract, not a second state machine.
#[derive(Debug, Clone)]
pub struct CollaborationSupervisor {
    entries: BTreeMap<String, ManagedEntry>,
    /// Fair round-robin cursor over instance ids.
    order: VecDeque<String>,
    history: VecDeque<SupervisorHistoryRow>,
    /// Bounded command-id dedupe: command id -> content binding + response
    /// summary. `request_id` stays a pure correlation token; idempotency
    /// additionally requires an explicit command identity and content hash.
    commands: BTreeMap<String, String>,
}

impl Default for CollaborationSupervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl CollaborationSupervisor {
    /// Creates an empty supervisor.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            order: VecDeque::new(),
            history: VecDeque::with_capacity(SUPERVISED_HISTORY_CAP),
            commands: BTreeMap::new(),
        }
    }

    /// Admits a prepared instance under managed scheduling. Ids must be
    /// unique and the active capacity is bounded.
    pub fn admit(&mut self, instance: OrchestrationInstance) -> Result<(), CompositionError> {
        let id = instance.instance_id().to_owned();
        if self.entries.contains_key(&id) {
            return Err(CompositionError::new(
                "duplicate_orchestration_instance",
                format!("supervisor already manages instance {id}"),
            ));
        }
        if self.entries.len() >= SUPERVISED_INSTANCE_CAP {
            return Err(CompositionError::new(
                "orchestration_supervisor_capacity",
                format!("at most {SUPERVISED_INSTANCE_CAP} managed collaborations are retained"),
            ));
        }
        let last_phase = instance.phase().as_str().to_owned();
        self.order.push_back(id.clone());
        self.entries.insert(
            id,
            ManagedEntry {
                instance,
                runnable: true,
                actions_used: 0,
                last_phase,
            },
        );
        Ok(())
    }

    /// Number of active (non-closed) managed instances.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no instance is currently managed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Ids of every managed instance in scheduling order.
    #[must_use]
    pub fn instance_ids(&self) -> Vec<String> {
        self.order.iter().cloned().collect()
    }

    /// Read-only access to one managed instance.
    #[must_use]
    pub fn instance(&self, instance_id: &str) -> Option<&OrchestrationInstance> {
        self.entries.get(instance_id).map(|entry| &entry.instance)
    }

    /// Whether one admitted instance already carries this execution
    /// discriminator. Execution ids name child sessions, so admitting a second
    /// instance with the same discriminator would collide at its first child
    /// run; the supervisor answers the fact instead of discovering it later.
    #[must_use]
    pub fn retains_execution_id(&self, execution_id: &str) -> bool {
        self.entries
            .values()
            .any(|entry| entry.instance.execution_id() == execution_id)
    }

    /// Mutable access to one managed instance for the explicit single-instance
    /// protocol (start/advance/cancel/close/observe).
    pub fn instance_mut(
        &mut self,
        instance_id: &str,
    ) -> Result<&mut OrchestrationInstance, CompositionError> {
        self.entries
            .get_mut(instance_id)
            .map(|entry| &mut entry.instance)
            .ok_or_else(|| unknown_supervised(instance_id))
    }

    /// Starts a prepared managed instance.
    pub fn start(&mut self, instance_id: &str) -> Result<(), CompositionError> {
        let entry = self
            .entries
            .get_mut(instance_id)
            .ok_or_else(|| unknown_supervised(instance_id))?;
        entry.instance.start()?;
        entry
            .instance
            .phase()
            .as_str()
            .clone_into(&mut entry.last_phase);
        entry.runnable = true;
        Ok(())
    }

    /// Bounded advance of one named instance. Re-admits a previously parked
    /// instance to the runnable set because the caller explicitly asked.
    pub fn advance_instance(
        &mut self,
        runtime: &mut AgentRuntime,
        instance_id: &str,
        max_actions: usize,
    ) -> Result<InstanceAdvance, CompositionError> {
        let entry = self
            .entries
            .get_mut(instance_id)
            .ok_or_else(|| unknown_supervised(instance_id))?;
        let view = entry.instance.advance(runtime, max_actions)?;
        entry.runnable = view.progressed || !entry.instance.phase().is_terminal();
        entry.actions_used = entry.actions_used.saturating_add(view.actions as u64);
        view.phase.as_str().clone_into(&mut entry.last_phase);
        Ok(view)
    }

    /// Requests cooperative cancellation for one instance and marks it for
    /// drain priority in subsequent rounds.
    pub fn cancel(&mut self, instance_id: &str) -> Result<Value, CompositionError> {
        let entry = self
            .entries
            .get_mut(instance_id)
            .ok_or_else(|| unknown_supervised(instance_id))?;
        let snapshot = entry.instance.cancel()?;
        entry.runnable = true;
        entry
            .instance
            .phase()
            .as_str()
            .clone_into(&mut entry.last_phase);
        Ok(snapshot)
    }

    /// Fair round-robin advance over every runnable instance, spending at most
    /// `max_total_actions` business actions in this request. Cancellation
    /// drains are visited first. A parked instance leaves the runnable queue
    /// until an explicit [`Self::advance_instance`], so permanently parked
    /// work never causes busy polling; terminal instances are reported but are
    /// not advanced.
    pub fn run_round(
        &mut self,
        runtime: &mut AgentRuntime,
        max_total_actions: usize,
    ) -> Result<SupervisorRound, CompositionError> {
        if max_total_actions == 0 || max_total_actions > SUPERVISOR_MAX_ROUND_ACTIONS {
            return Err(CompositionError::new(
                "orchestration_invalid_work_amount",
                format!(
                    "round action budget must be in 1..={SUPERVISOR_MAX_ROUND_ACTIONS}; got {max_total_actions}"
                ),
            ));
        }
        let mut report = SupervisorRound {
            actions: 0,
            advanced: Vec::new(),
            parked: Vec::new(),
            terminated: Vec::new(),
            cancelled: Vec::new(),
            budget_spent: false,
        };
        let cap = max_total_actions.min(SUPERVISOR_MAX_ROUND_ACTIONS);

        // A new scheduling request re-admits runnable work. A collaboration
        // parked on a child turn cap is not re-polled: same-run input cannot
        // resume it, and only an explicit advance or a cancellation drain
        // puts it back on the queue.
        for entry in self.entries.values_mut() {
            if entry.instance.cancel_requested() {
                entry.runnable = true;
                continue;
            }
            if entry.instance.phase() == CollaborationPhase::Waiting {
                entry.runnable = false;
                continue;
            }
            if !entry.instance.phase().is_terminal() {
                entry.runnable = true;
            }
        }

        // Cancellation drains have priority: reorder `self.order` so every
        // cancel-requested runnable instance sits at the front of the queue
        // before the round-robin loop begins.
        let cancel_first = self
            .order
            .iter()
            .filter(|id| {
                self.entries
                    .get(*id)
                    .is_some_and(|entry| entry.runnable && entry.instance.cancel_requested())
            })
            .cloned()
            .collect::<Vec<_>>();
        for id in &cancel_first {
            report.cancelled.push(id.clone());
        }
        if !cancel_first.is_empty() {
            let mut reordered = VecDeque::with_capacity(self.order.len());
            for id in &cancel_first {
                reordered.push_back(id.clone());
            }
            for id in &self.order {
                if !cancel_first.contains(id) {
                    reordered.push_back(id.clone());
                }
            }
            self.order = reordered;
        }

        let total = self.order.len().max(1);
        let mut idle_rotations = 0usize;
        while report.actions < cap {
            // Rotate the fair cursor to the next still-managed position.
            let Some(id) = self.order.front().cloned() else {
                break;
            };
            self.order.pop_front();
            self.order.push_back(id.clone());
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            if !entry.runnable || entry.instance.phase().is_terminal() {
                if entry.instance.phase().is_terminal() && !report.terminated.contains(&id) {
                    report.terminated.push(id.clone());
                }
                idle_rotations += 1;
                // One full pass over every entry without a single runnable
                // visit means no runnable work remains this round.
                if idle_rotations >= total {
                    break;
                }
                continue;
            }
            idle_rotations = 0;
            let remaining = cap - report.actions;
            let step = remaining.min(crate::orchestration_instance::ORCH_DEFAULT_MAX_ACTIONS);
            let view = entry.instance.advance(runtime, step)?;
            entry.actions_used = entry.actions_used.saturating_add(view.actions as u64);
            view.phase.as_str().clone_into(&mut entry.last_phase);
            report.actions += view.actions;
            report.advanced.push(id.clone());
            if entry.instance.phase().is_terminal() {
                entry.runnable = false;
                report.terminated.push(id.clone());
            } else if !view.progressed {
                // Parked (turn cap or no runnable work): leave the runnable
                // queue instead of polling again next pass.
                entry.runnable = false;
                report.parked.push(id.clone());
            }
        }
        report.budget_spent = report.actions >= cap;
        Ok(report)
    }

    /// Closes a terminal managed instance, releases its agent sessions and
    /// moves a bounded summary into history.
    pub fn close(
        &mut self,
        runtime: &mut AgentRuntime,
        instance_id: &str,
    ) -> Result<(), CompositionError> {
        let entry = self
            .entries
            .get_mut(instance_id)
            .ok_or_else(|| unknown_supervised(instance_id))?;
        entry.instance.close(runtime)?;
        let entry = self
            .entries
            .remove(instance_id)
            .ok_or_else(|| unknown_supervised(instance_id))?;
        self.order.retain(|id| id != instance_id);
        self.push_history(SupervisorHistoryRow {
            instance_id: instance_id.to_owned(),
            execution_id: entry.instance.execution_id().to_owned(),
            terminal: entry.instance.phase().as_str().to_owned(),
            actions_used: entry.actions_used,
        });
        Ok(())
    }

    /// Pending deferred effects across every managed instance's active child
    /// runs. Each row names the owning instance, task, session and run so a
    /// completion or a cancellation can be delivered to exactly one attempt.
    /// Pending state comes from the run owners' dispatch records, never from
    /// supervisor bookkeeping.
    pub fn pending_effects(&self, runtime: &AgentRuntime) -> Vec<Value> {
        let mut rows = Vec::new();
        for (instance_id, entry) in &self.entries {
            for child in entry.instance.active_children() {
                let Ok(pending) = runtime.pending_effects(&child.session_id, &child.run_id) else {
                    continue;
                };
                for view in pending {
                    rows.push(json!({
                        "instance_id": instance_id,
                        "task_id": child.task_id,
                        "session_id": child.session_id,
                        "run_id": child.run_id,
                        "invocation_id": view.invocation_id,
                        "occurrence": view.occurrence,
                        "node_id": view.node_id,
                        "component": view.component,
                        "attempt": view.attempt,
                        "dispatched_turn": view.dispatched_turn,
                        "deadline_turn": view.deadline_turn,
                    }));
                }
            }
        }
        rows
    }

    /// Read-only list of managed instances with scheduling metadata.
    #[must_use]
    pub fn list(&self) -> Vec<Value> {
        self.order
            .iter()
            .filter_map(|id| self.entries.get(id))
            .map(|entry| {
                json!({
                    "instance_id": entry.instance.instance_id(),
                    "execution_id": entry.instance.execution_id(),
                    "phase": entry.instance.phase().as_str(),
                    "runnable": entry.runnable,
                    "cancel_requested": entry.instance.cancel_requested(),
                    "closed": entry.instance.is_closed(),
                    "cleanup_state": entry.instance.cleanup_state().as_str(),
                    "actions_used": entry.actions_used,
                    "active_children": entry.instance.active_children().len(),
                })
            })
            .collect()
    }

    /// Whether any live managed collaboration owns this AgentSession. Ordinary
    /// Session close/cancel paths must leave such Sessions to the coordinator.
    #[must_use]
    pub fn owns_session(&self, session_id: &str) -> bool {
        self.entries
            .values()
            .any(|entry| !entry.instance.is_closed() && entry.instance.owns_session(session_id))
    }

    /// Bounded terminal history, newest first.
    #[must_use]
    pub fn history(&self) -> Vec<Value> {
        self.history
            .iter()
            .rev()
            .map(SupervisorHistoryRow::to_json)
            .collect()
    }

    /// Explicit command idempotency. `request_id` remains a correlation token;
    /// a replayed command must additionally present the same command id and
    /// the same content binding (a caller-computed hash of the request
    /// parameters). A replayed binding returns the recorded response summary;
    /// the same command id with different content is rejected.
    pub fn note_command(
        &mut self,
        command_id: &str,
        content_binding: &str,
    ) -> Result<(), CompositionError> {
        if let Some(recorded) = self.commands.get(command_id) {
            if recorded == content_binding {
                return Ok(());
            }
            return Err(CompositionError::new(
                "orchestration_command_conflict",
                format!("command {command_id} was already recorded with different content"),
            ));
        }
        if self.commands.len() >= SUPERVISED_HISTORY_CAP {
            // Bounded dedupe window; drop the oldest entry rather than grow.
            if let Some(oldest) = self.commands.keys().next().cloned() {
                self.commands.remove(&oldest);
            }
        }
        self.commands
            .insert(command_id.to_owned(), content_binding.to_owned());
        Ok(())
    }

    fn push_history(&mut self, row: SupervisorHistoryRow) {
        self.history.push_back(row);
        while self.history.len() > SUPERVISED_HISTORY_CAP {
            self.history.pop_front();
        }
    }
}

fn unknown_supervised(instance_id: &str) -> CompositionError {
    CompositionError::new(
        "unknown_orchestration_instance",
        format!("supervisor does not manage instance {instance_id}"),
    )
}
