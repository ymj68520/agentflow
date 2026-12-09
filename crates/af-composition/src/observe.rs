//! Unified fact-derived run lifecycle observation.
//!
//! This module is a pure read-only projection over committed
//! [`RunRepository`] facts. It adds no opcode, journal event, runtime command
//! or second state machine: every lifecycle token is derived at read time
//! from existing status, terminal outcome, cooperative cancel, turn-cap and
//! pre-dispatch refusal facts.
//!
//! # Closed lifecycle vocabulary
//!
//! | token | factual derivation |
//! |---|---|
//! | [`LC_PREPARED`] | admitted run that never started |
//! | [`LC_RUNNING`] | started, non-terminal, with no parked gate |
//! | [`LC_WAITING_TURN_BUDGET`] | non-terminal run parked at its committed-turn cap |
//! | [`LC_BUDGET_BLOCKED`] | a pre-dispatch refusal is the decisive fact; no `TaskAttemptStarted` was fabricated for the gated call |
//! | [`LC_SUCCEEDED`] | terminal outcome `succeeded` |
//! | [`LC_FAILED`] | terminal outcome `failed`/`timed_out` without a decisive refusal |
//! | [`LC_CANCELLED`] | terminal outcome `cancelled` |
//!
//! The two distinctions the contract does not support keep their explicit
//! markers in [`lifecycle_vocabulary`]: same-run user input stays
//! `BLOCKED_USE_FOLLOWUP_RUN` and an out-of-band pause stays
//! `UNSUPPORTED_USE_COOPERATIVE_CANCEL`. An orchestration step that never
//! minted a run has no repository row at all and is reported as `skipped` by
//! the orchestration report, i.e. the collaboration-level `not_started`
//! vocabulary.

use serde_json::{Value, json};

use crate::error::CompositionError;
use crate::runrepo::RunRepository;

/// Admitted run that never started.
pub const LC_PREPARED: &str = "prepared";
/// Started, non-terminal, no parked gate.
pub const LC_RUNNING: &str = "running";
/// Non-terminal run parked at its committed-turn cap.
pub const LC_WAITING_TURN_BUDGET: &str = "waiting_turn_budget";
/// A pre-dispatch budget refusal is the decisive fact.
pub const LC_BUDGET_BLOCKED: &str = "budget_blocked";
/// Terminal outcome `succeeded`.
pub const LC_SUCCEEDED: &str = "succeeded";
/// Terminal outcome `failed` or `timed_out` without a decisive refusal.
pub const LC_FAILED: &str = "failed";
/// Terminal outcome `cancelled`.
pub const LC_CANCELLED: &str = "cancelled";

/// The latest pre-dispatch refusal recorded for one run, projected into the
/// observation row. Refusals are worker ledger entries, not journal events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestRefusal {
    /// Journal head seq observed when the refusal was decided.
    pub seq: u64,
    /// Composition node id backing the gated occurrence.
    pub node_id: String,
    /// Registered component name.
    pub component: String,
    /// `agent` or `tool`.
    pub role: &'static str,
    /// Budget dimension that refused the call.
    pub budget: String,
    /// `pre_dispatch` or `pre_journal`.
    pub stage: &'static str,
}

impl LatestRefusal {
    fn to_json(&self) -> Value {
        json!({
            "seq": self.seq,
            "node_id": self.node_id,
            "component": self.component,
            "role": self.role,
            "budget": self.budget,
            "stage": self.stage,
        })
    }
}

/// Cooperative-cancel facts derived from the run store and canonical journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CancelFacts {
    /// Cooperative cancellation was requested (may predate the terminal).
    pub requested: bool,
    /// The run terminated as `cancelled`.
    pub terminal_cancelled: bool,
    /// A `RunCancelRequested` envelope is present in the canonical journal.
    pub event_in_journal: bool,
}

impl CancelFacts {
    fn to_json(self) -> Value {
        json!({
            "requested": self.requested,
            "terminal_cancelled": self.terminal_cancelled,
            "event_in_journal": self.event_in_journal,
        })
    }
}

/// One fact-derived lifecycle row for a repository run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunObservation {
    /// Repository run id.
    pub run_id: String,
    /// Closed lifecycle token; see module docs.
    pub lifecycle: &'static str,
    /// Repository status token (`prepared` / `running` / `terminal`).
    pub status: &'static str,
    /// Raw terminal outcome token, if terminal.
    pub terminal: Option<String>,
    /// The run's last advance was stopped by its committed-turn budget.
    pub turn_cap_reached: bool,
    /// Cooperative cancellation facts.
    pub cancel: CancelFacts,
    /// Agent-role invocations already past preparation.
    pub model_calls: usize,
    /// Tool-role invocations already past preparation.
    pub tool_calls: usize,
    /// Total invocations past preparation.
    pub invocations: usize,
    /// Distinct iteration indices materialized so far.
    pub loop_iterations: usize,
    /// Distinct extra retry occurrences materialized so far.
    pub retry_occurrences: usize,
    /// Number of reducer instances (runtime occurrences) committed.
    pub occurrences: usize,
    /// Number of scheduled INVOKE attempts committed.
    pub attempts: usize,
    /// Number of pre-dispatch / pre-journal refusals recorded.
    pub refusal_count: usize,
    /// The decisive (latest) refusal, if any.
    pub latest_refusal: Option<LatestRefusal>,
    /// Current canonical journal head seq (zero before start).
    pub journal_head_seq: u64,
    /// Number of handler attempts that latched a failed outcome.
    pub failed_attempts: usize,
}

impl RunObservation {
    /// Stable JSON evidence row for the session protocol and workbench.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "run_id": self.run_id,
            "lifecycle": self.lifecycle,
            "status": self.status,
            "terminal": self.terminal,
            "turn_cap_reached": self.turn_cap_reached,
            "cancel": self.cancel.to_json(),
            "model_calls": self.model_calls,
            "tool_calls": self.tool_calls,
            "invocations": self.invocations,
            "loop_iterations": self.loop_iterations,
            "retry_occurrences": self.retry_occurrences,
            "occurrences": self.occurrences,
            "attempts": self.attempts,
            "refusal_count": self.refusal_count,
            "latest_refusal": self.latest_refusal.as_ref().map(LatestRefusal::to_json),
            "journal_head_seq": self.journal_head_seq,
            "failed_attempts": self.failed_attempts,
        })
    }
}

/// The full support matrix behind the lifecycle tokens, including the two
/// unsupported distinctions with their honest contract markers.
#[must_use]
pub fn lifecycle_vocabulary() -> Value {
    json!({
        LC_PREPARED: "admitted run that never started",
        LC_RUNNING: "started, non-terminal, no parked gate",
        LC_WAITING_TURN_BUDGET: "parked at the committed-turn cap (TURN_BUDGET_EXHAUSTED); not an input wait",
        LC_BUDGET_BLOCKED: "a pre-dispatch refusal is the decisive fact; no TaskAttemptStarted for the gated call",
        LC_SUCCEEDED: "terminal outcome succeeded",
        LC_FAILED: "terminal outcome failed or timed_out through committed handler/instance facts",
        LC_CANCELLED: "terminal outcome cancelled through cooperative cancel",
        "waiting_for_input": "BLOCKED_USE_FOLLOWUP_RUN",
        "paused": "UNSUPPORTED_USE_COOPERATIVE_CANCEL",
        "not_started": "orchestration step without a run id; reported as skipped in the orchestration report",
    })
}

/// Derives the closed lifecycle token from committed facts only.
fn derive_lifecycle(
    status: &str,
    terminal: Option<&str>,
    turn_cap_reached: bool,
    has_refusal: bool,
    failed_attempts: usize,
) -> &'static str {
    if let Some(outcome) = terminal {
        return match outcome {
            "succeeded" => LC_SUCCEEDED,
            "cancelled" => LC_CANCELLED,
            // failed / timed_out: attribute to the budget gate only when a
            // refusal is decisive and no handler attempt actually failed.
            _ if has_refusal && failed_attempts == 0 => LC_BUDGET_BLOCKED,
            _ => LC_FAILED,
        };
    }
    // Non-terminal: a parked refusal outranks the turn cap, because the gated
    // invocation can never proceed without a different envelope.
    if status == LC_PREPARED {
        LC_PREPARED
    } else if has_refusal {
        LC_BUDGET_BLOCKED
    } else if turn_cap_reached {
        LC_WAITING_TURN_BUDGET
    } else {
        LC_RUNNING
    }
}

/// Projects one repository run into its unified lifecycle observation row.
///
/// # Errors
/// [`CompositionError`] when the run id is unknown to the repository.
pub fn observe_run(repo: &RunRepository, run_id: &str) -> Result<RunObservation, CompositionError> {
    let status = repo.status_of(run_id)?;
    let terminal = repo.terminal_of(run_id)?;

    // A prepared run has no store: every started-only fact reads as empty.
    if status == LC_PREPARED {
        return Ok(RunObservation {
            run_id: run_id.to_owned(),
            lifecycle: LC_PREPARED,
            status,
            terminal: None,
            turn_cap_reached: false,
            cancel: CancelFacts::default(),
            model_calls: 0,
            tool_calls: 0,
            invocations: 0,
            loop_iterations: 0,
            retry_occurrences: 0,
            occurrences: 0,
            attempts: 0,
            refusal_count: 0,
            latest_refusal: None,
            journal_head_seq: 0,
            failed_attempts: 0,
        });
    }

    let turn_cap_reached = repo.turn_cap_reached(run_id)?;
    let cancel = repo
        .cancellation(run_id)
        .map_or(CancelFacts::default(), |view| CancelFacts {
            requested: view.cancel_requested,
            terminal_cancelled: view.terminal_cancelled,
            event_in_journal: view.cancel_event_in_journal,
        });
    let budget = repo.budget_view(run_id).ok();
    let errors = repo.errors(run_id).ok();
    let occurrences = repo.instances(run_id).map_or(0, |views| views.len());
    let attempts = repo.attempts(run_id).map_or(0, |views| views.len());
    let journal_head_seq = repo
        .journal_all(run_id)
        .ok()
        .and_then(|events| events.last().map(|event| event.seq))
        .unwrap_or(0);

    let observation = budget.as_ref().map(|view| view.observation);
    let refusals = budget.map_or(Vec::new(), |view| view.refusals);
    let refusal_count = refusals.len();
    let latest_refusal = refusals.last().map(|refusal| LatestRefusal {
        seq: refusal.seq,
        node_id: refusal.node_id.clone(),
        component: refusal.component.clone(),
        role: refusal.role,
        budget: refusal.budget.clone(),
        stage: refusal.stage,
    });
    let failed_attempts = errors.map_or(0, |view| view.failed_attempts.len());

    let lifecycle = derive_lifecycle(
        status,
        terminal.as_deref(),
        turn_cap_reached,
        refusal_count > 0,
        failed_attempts,
    );

    Ok(RunObservation {
        run_id: run_id.to_owned(),
        lifecycle,
        status,
        terminal,
        turn_cap_reached,
        cancel,
        model_calls: observation.map_or(0, |obs| obs.model_calls),
        tool_calls: observation.map_or(0, |obs| obs.tool_calls),
        invocations: observation.map_or(0, |obs| obs.invocations),
        loop_iterations: observation.map_or(0, |obs| obs.loop_iterations),
        retry_occurrences: observation.map_or(0, |obs| obs.retry_occurrences),
        occurrences,
        attempts,
        refusal_count,
        latest_refusal,
        journal_head_seq,
        failed_attempts,
    })
}

/// Observes every run currently held by the repository, in repository
/// iteration order. Unknown ids cannot occur because the list is produced by
/// the repository itself, so projection failures are skipped rather than
/// fabricated.
#[must_use]
pub fn observe_all(repo: &RunRepository) -> Vec<RunObservation> {
    repo.list_runs()
        .into_iter()
        .filter_map(|summary| observe_run(repo, &summary.run_id).ok())
        .collect()
}
