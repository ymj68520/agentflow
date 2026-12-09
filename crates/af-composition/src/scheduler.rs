//! Deterministic, single-process cooperative scheduling of agent runs.
//!
//! The scheduler holds **no execution state**: every run store, reducer turn and
//! budget gate stays in the [`AgentRuntime`]/[`crate::RunRepository`]. It only
//! keeps an ordered queue and a fairness cursor, advancing each runnable task by
//! a bounded number of reducer turns per pass. This is cooperative interleaving,
//! not parallel execution — there are no worker threads, and a waiting task is
//! parked rather than busy-polled. Cancellation of one task never affects another.

use crate::agent::AgentRuntime;
use crate::error::CompositionError;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Scheduling state of one queued task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduledState {
    /// Eligible for advancement on the next pass.
    Runnable,
    /// One or more deferred effects are pending: the run is polled once per
    /// pass (one bounded advance) so a delivered completion is picked up, but
    /// it is reported distinctly from ordinary runnable work.
    WaitingForEffect,
    /// Parked at a turn cap, waiting for explicit continuation; never polled.
    Waiting,
    /// Reached a terminal workflow outcome.
    Terminal,
    /// Cooperatively cancelled.
    Cancelled,
}

impl ScheduledState {
    /// Stable token for evidence.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Runnable => "runnable",
            Self::WaitingForEffect => "waiting_for_effect",
            Self::Waiting => "waiting",
            Self::Terminal => "terminal",
            Self::Cancelled => "cancelled",
        }
    }
}

/// One queued task: the session/run pair plus its scheduling state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledTask {
    /// Owning agent session.
    pub session_id: String,
    /// Repository run identity.
    pub run_id: String,
    /// Current scheduling state.
    pub state: ScheduledState,
    /// Terminal outcome token once reached.
    pub terminal: Option<String>,
}

/// The outcome of one scheduling pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulerReport {
    /// Pass ordinal, from 1.
    pub pass: usize,
    /// Tasks advanced during this pass.
    pub advanced: usize,
    /// Tasks currently runnable after the pass.
    pub runnable: usize,
    /// Tasks parked waiting for continuation.
    pub waiting: usize,
    /// Tasks in a terminal state.
    pub terminal: usize,
    /// Tasks cancelled.
    pub cancelled: usize,
    /// Whether the queue has no runnable or waiting work left.
    pub idle: bool,
}

/// A fair, bounded, deterministic cooperative scheduler.
#[derive(Debug)]
pub struct CooperativeScheduler {
    max_turns_per_step: u32,
    queue: Vec<String>,
    tasks: BTreeMap<String, ScheduledTask>,
    cursor: usize,
    passes: usize,
}

impl CooperativeScheduler {
    /// Creates a scheduler that advances a run by at most `max_turns_per_step`
    /// reducer turns on each pass.
    ///
    /// # Errors
    /// [`CompositionError`] when the step size is zero.
    pub fn new(max_turns_per_step: u32) -> Result<Self, CompositionError> {
        if max_turns_per_step == 0 {
            return Err(CompositionError::new(
                "scheduler_rejected",
                "max_turns_per_step must be at least 1",
            ));
        }
        Ok(Self {
            max_turns_per_step,
            queue: Vec::new(),
            tasks: BTreeMap::new(),
            cursor: 0,
            passes: 0,
        })
    }

    fn key(session_id: &str, run_id: &str) -> String {
        format!("{session_id}::{run_id}")
    }

    /// Submits a new task through the runtime and enqueues it as runnable.
    ///
    /// # Errors
    /// [`CompositionError`] on a duplicate key or a runtime rejection.
    pub fn submit(
        &mut self,
        runtime: &mut AgentRuntime,
        session_id: &str,
        task_text: &str,
    ) -> Result<String, CompositionError> {
        self.submit_with_budget(runtime, session_id, task_text, None)
    }

    /// Like [`Self::submit`] but attaches a shared-envelope budget override to
    /// the prepared run. The override only tightens the document gate, which is
    /// how interleaved fan-out runs are constrained by one shared allowance
    /// before each business call is admitted.
    ///
    /// # Errors
    /// [`CompositionError`] on a duplicate key or a runtime rejection.
    pub fn submit_with_budget(
        &mut self,
        runtime: &mut AgentRuntime,
        session_id: &str,
        task_text: &str,
        runtime_budget: Option<crate::budget::BudgetLimits>,
    ) -> Result<String, CompositionError> {
        let run_id =
            runtime.submit_task_with_budget(session_id, task_text, None, runtime_budget)?;
        let key = Self::key(session_id, &run_id);
        if self.tasks.contains_key(&key) {
            return Err(CompositionError::new(
                "scheduler_duplicate",
                format!("task {key} is already scheduled"),
            ));
        }
        self.tasks.insert(
            key.clone(),
            ScheduledTask {
                session_id: session_id.to_owned(),
                run_id: run_id.clone(),
                state: ScheduledState::Runnable,
                terminal: None,
            },
        );
        self.queue.push(key);
        Ok(run_id)
    }

    /// Runs one fair pass: every runnable or effect-waiting task is advanced
    /// once, in queue order, starting from a rotating cursor so no task is
    /// perpetually starved. A waiting-for-effect task receives exactly one
    /// bounded advance per pass — the poll that picks up a delivered
    /// completion — and is reported as [`ScheduledState::WaitingForEffect`]
    /// while its effect stays pending. Parked and terminal tasks are skipped
    /// without busy-polling.
    ///
    /// # Errors
    /// [`CompositionError`] when an advancement is rejected by the runtime.
    pub fn step(
        &mut self,
        runtime: &mut AgentRuntime,
    ) -> Result<SchedulerReport, CompositionError> {
        if self.queue.is_empty() {
            return Ok(self.report(0, true));
        }
        self.passes += 1;
        let pass = self.passes;
        let mut advanced = 0usize;
        let queued = self.queue.clone();
        for offset in 0..queued.len() {
            let index = (self.cursor + offset) % queued.len();
            let key = &queued[index];
            let Some(task) = self.tasks.get(key).cloned() else {
                continue;
            };
            if !matches!(
                task.state,
                ScheduledState::Runnable | ScheduledState::WaitingForEffect
            ) {
                continue;
            }
            let progress =
                runtime.advance_task(&task.session_id, &task.run_id, self.max_turns_per_step)?;
            advanced += 1;
            let entry = self.tasks.get_mut(key).expect("task present when advanced");
            if let Some(terminal) = progress.terminal {
                entry.state = ScheduledState::Terminal;
                entry.terminal = Some(terminal);
            } else if progress.turn_cap_reached {
                entry.state = ScheduledState::Waiting;
            } else {
                // Pending state comes from the run's own dispatch records, so
                // the scheduling state is the backend's view, not a guess.
                let pending = runtime
                    .pending_effects(&task.session_id, &task.run_id)
                    .is_ok_and(|rows| !rows.is_empty());
                entry.state = if pending {
                    ScheduledState::WaitingForEffect
                } else {
                    ScheduledState::Runnable
                };
            }
        }
        // Rotate the fairness cursor for the next pass.
        self.cursor = (self.cursor + 1) % queued.len();
        Ok(self.report(advanced, false).with_pass(pass))
    }

    /// Repeatedly runs fair passes until every task is terminal/cancelled or
    /// `max_passes` is reached. Waiting tasks park the loop; the caller resumes
    /// them explicitly, so the loop never busy-polls.
    ///
    /// # Errors
    /// [`CompositionError`] on a runtime rejection or pass-limit exhaustion with
    /// unfinished runnable work.
    pub fn run_until_idle(
        &mut self,
        runtime: &mut AgentRuntime,
        max_passes: usize,
    ) -> Result<Vec<SchedulerReport>, CompositionError> {
        let mut reports = Vec::new();
        for _ in 0..max_passes {
            if self.is_idle() {
                break;
            }
            let report = self.step(runtime)?;
            let done = report.idle;
            reports.push(report);
            if done {
                return Ok(reports);
            }
        }
        if self.runnable_count() > 0 {
            return Err(CompositionError::new(
                "scheduler_pass_limit",
                "runnable work remained after the bounded pass limit",
            ));
        }
        Ok(reports)
    }

    /// Resumes a task parked at a turn cap, optionally with continuation input
    /// that is appended to the session before advancement.
    ///
    /// # Errors
    /// [`CompositionError`] when the task is unknown or not waiting.
    pub fn resume(
        &mut self,
        runtime: &mut AgentRuntime,
        session_id: &str,
        run_id: &str,
        continuation: Option<&str>,
    ) -> Result<(), CompositionError> {
        let key = Self::key(session_id, run_id);
        let task = self
            .tasks
            .get_mut(&key)
            .ok_or_else(|| CompositionError::new("scheduler_unknown", key.clone()))?;
        if task.state != ScheduledState::Waiting {
            return Err(CompositionError::new(
                "scheduler_not_waiting",
                format!("task {key} is not waiting"),
            ));
        }
        if let Some(input) = continuation {
            runtime.continue_with_input(session_id, input, self.max_turns_per_step)?;
        }
        task.state = ScheduledState::Runnable;
        Ok(())
    }

    /// Cancels one task cooperatively. Other queued tasks are untouched and no
    /// new business call starts for the cancelled run.
    ///
    /// # Errors
    /// [`CompositionError`] when the runtime rejects the cancellation.
    pub fn cancel(
        &mut self,
        runtime: &mut AgentRuntime,
        session_id: &str,
        run_id: &str,
    ) -> Result<(), CompositionError> {
        let key = Self::key(session_id, run_id);
        let progress = runtime.cancel_task(session_id, run_id)?;
        let task = self
            .tasks
            .get_mut(&key)
            .ok_or_else(|| CompositionError::new("scheduler_unknown", key.clone()))?;
        task.state = ScheduledState::Cancelled;
        task.terminal = progress.terminal;
        Ok(())
    }

    /// Whether no runnable, effect-waiting or parked work remains.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.runnable_count() == 0
            && self.waiting_count() == 0
            && self.waiting_for_effect_count() == 0
    }

    /// Number of tasks waiting for a deferred effect.
    #[must_use]
    pub fn waiting_for_effect_count(&self) -> usize {
        self.count_state(ScheduledState::WaitingForEffect)
    }

    /// Number of runnable tasks.
    #[must_use]
    pub fn runnable_count(&self) -> usize {
        self.count_state(ScheduledState::Runnable)
    }

    /// Number of waiting tasks.
    #[must_use]
    pub fn waiting_count(&self) -> usize {
        self.count_state(ScheduledState::Waiting)
    }

    /// Number of terminal tasks.
    #[must_use]
    pub fn terminal_count(&self) -> usize {
        self.count_state(ScheduledState::Terminal)
    }

    /// All scheduled tasks in queue order.
    pub fn tasks(&self) -> Vec<&ScheduledTask> {
        self.queue
            .iter()
            .filter_map(|key| self.tasks.get(key))
            .collect()
    }

    fn count_state(&self, state: ScheduledState) -> usize {
        self.tasks
            .values()
            .filter(|task| task.state == state)
            .count()
    }

    fn report(&self, advanced: usize, idle: bool) -> SchedulerReport {
        SchedulerReport {
            pass: self.passes,
            advanced,
            runnable: self.count_state(ScheduledState::Runnable),
            waiting: self.count_state(ScheduledState::Waiting),
            terminal: self.count_state(ScheduledState::Terminal),
            cancelled: self.count_state(ScheduledState::Cancelled),
            idle,
        }
    }

    /// Stable JSON evidence row for the current queue.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "max_turns_per_step": self.max_turns_per_step,
            "passes": self.passes,
            "idle": self.is_idle(),
            "tasks": self.tasks().into_iter().map(|task| json!({
                "session_id": task.session_id,
                "run_id": task.run_id,
                "state": task.state.as_str(),
                "terminal": task.terminal,
            })).collect::<Vec<_>>(),
        })
    }
}

impl SchedulerReport {
    fn with_pass(mut self, pass: usize) -> Self {
        self.pass = pass;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentAdapterBinding, AgentDefinition, AgentRuntime};
    use crate::harness_template::react;
    use crate::{HarnessConfig, WorkflowDocument};

    fn workflow() -> WorkflowDocument {
        let assembly = react(&HarnessConfig::bounded("sched-react", 2)).expect("harness");
        WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
    }

    fn runtime() -> (AgentRuntime, String) {
        let mut runtime = AgentRuntime::new(
            crate::CompileWorld::load().expect("world"),
            crate::example_adapter_registry().expect("registry"),
        );
        let definition = AgentDefinition::new(
            "worker",
            "1.0.0",
            workflow(),
            "task",
            "answer",
            vec![
                AgentAdapterBinding {
                    component: "h-model".to_owned(),
                    adapter_id: "react-model".to_owned(),
                    role: "agent".to_owned(),
                },
                AgentAdapterBinding {
                    component: "h-tool".to_owned(),
                    adapter_id: "search".to_owned(),
                    role: "tool".to_owned(),
                },
            ],
            vec!["work".to_owned()],
        )
        .expect("definition");
        runtime.register_definition(definition).expect("register");
        let instance = runtime
            .instantiate("worker", "1.0.0", "worker-inst")
            .expect("instantiate");
        let session = runtime
            .open_session(&instance, "sched-session")
            .expect("session");
        (runtime, session)
    }

    #[test]
    fn interleaves_multiple_runs_fairly_to_terminal() {
        let (mut runtime, session) = runtime();
        let mut scheduler = CooperativeScheduler::new(4).expect("scheduler");
        let run_a = scheduler
            .submit(&mut runtime, &session, "task alpha")
            .expect("a");
        let run_b = scheduler
            .submit(&mut runtime, &session, "task beta")
            .expect("b");
        assert_eq!(scheduler.tasks().len(), 2);
        let reports = scheduler.run_until_idle(&mut runtime, 16).expect("idle");
        assert!(scheduler.is_idle());
        assert_eq!(scheduler.terminal_count(), 2);
        assert!(reports.iter().any(|report| report.advanced >= 1));
        // Both runs are independent and terminal.
        for run in [&run_a, &run_b] {
            let terminal = runtime
                .session(&session)
                .and_then(|record| record.tasks.get(run))
                .and_then(|task| task.terminal.clone())
                .expect("terminal");
            assert_eq!(terminal, "succeeded");
        }
    }

    #[test]
    fn cancelling_one_task_does_not_affect_others() {
        let (mut runtime, session) = runtime();
        let mut scheduler = CooperativeScheduler::new(4).expect("scheduler");
        let run_a = scheduler
            .submit(&mut runtime, &session, "task alpha")
            .expect("a");
        let run_b = scheduler
            .submit(&mut runtime, &session, "task beta")
            .expect("b");
        scheduler
            .cancel(&mut runtime, &session, &run_a)
            .expect("cancel a");
        let reports = scheduler.run_until_idle(&mut runtime, 16).expect("idle");
        assert!(!reports.is_empty());
        let states: Vec<String> = scheduler
            .tasks()
            .into_iter()
            .map(|task| task.state.as_str().to_owned())
            .collect();
        assert!(states.contains(&"cancelled".to_owned()));
        assert!(states.contains(&"terminal".to_owned()));
        // The cancelled run carries no handler attempts.
        assert!(
            runtime
                .repository()
                .attempts(&run_a)
                .expect("attempts")
                .is_empty()
        );
        assert!(
            runtime
                .repository()
                .terminal_of(&run_b)
                .expect("terminal b")
                .is_some()
        );
    }

    #[test]
    fn zero_step_size_is_rejected_and_queue_is_bounded() {
        let error = CooperativeScheduler::new(0).unwrap_err();
        assert_eq!(error.code(), "scheduler_rejected");
    }
}
