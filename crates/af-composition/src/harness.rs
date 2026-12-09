//! Agent Harness minimal componentization over the existing catalog.
//!
//! The original project goal is to split harness patterns (agent loops,
//! plan/execute/review, multi-agent collaboration) into the smallest semantic
//! pieces a user can compose. This module does **not** introduce a fourteenth
//! opcode. Each harness component is realized by one existing composition kind
//! (which already lowers to the frozen 13 opcodes) or by the admitted local
//! simulator behaviors, and every observable call still flows through the
//! existing invocation, journal and state-advance path.
//!
//! The ten harness components and their realizations:
//!
//! | harness component | realized as | frozen opcode / token |
//! |---|---|---|
//! | typed input / output | `input` / `output` kinds | `run_parameter` / `workflow_output` |
//! | model invocation | `agent` role, deterministic `prefix`/`echo` simulator | `invoke` |
//! | tool invocation | `tool` role, deterministic simulator | `invoke` |
//! | prompt/context assembly | `pair`/`join`/`prefix` over the `context` value port | `invoke` |
//! | structured parse/validation | typed `int64`/`list` output, reducer type check | `invoke` (fail-closed) |
//! | decision | `branch` with a reducer-evaluated selector | `select` |
//! | bounded loop | `loop` over a materialized snapshot with one carried local | `iterate` |
//! | retry/recovery | `retry` budget + `handle` failure match | `retry` / `handle` |
//! | context window | scoped `context` port + loop local, dominance-checked values | value scope, not a memory store |
//! | stop condition | terminal outcome, retry budget, fail/cancel fail-closed | lifecycle, not an opcode |
//!
//! Model and tool components are the local deterministic simulator only. No
//! real provider is reachable from this crate. Context is a value port, never a
//! memory subsystem; parallel value join and cross-process memory stay blocked.

use crate::budget::BudgetObservation;
use crate::catalog::SupportStatus;
use crate::execute::RunReport;
use crate::runrepo::{AttemptView, InstanceView};
use std::collections::BTreeSet;

/// One minimal harness component and the existing kind/opcode it is built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HarnessComponent {
    /// Harness component name from the objective's component directory.
    pub name: &'static str,
    /// Existing composition kind or simulator behavior that realizes it.
    pub realized_as: &'static str,
    /// Frozen opcode it lowers to, or a non-opcode token.
    pub opcode: &'static str,
    /// Claim this crate is allowed to make for the realization.
    pub support: SupportStatus,
    /// The explicit non-claim / boundary.
    pub limit: &'static str,
}

/// The closed harness component directory. Every row maps to an existing
/// realization; nothing here is a new opcode or a hidden autonomous loop.
pub static HARNESS_CATALOG: &[HarnessComponent] = &[
    HarnessComponent {
        name: "input_output",
        realized_as: "input + output kinds with typed run parameters and WorkflowOutputDecl",
        opcode: "run_parameter / workflow_output",
        support: SupportStatus::Supported,
        limit: "string/int64/bool typed ports; a run parameter is not a memory store",
    },
    HarnessComponent {
        name: "model_invocation",
        realized_as: "agent role on INVOKE with a deterministic prefix/echo simulator",
        opcode: "invoke",
        support: SupportStatus::Supported,
        limit: "local deterministic simulator only; no provider, no network, no hidden loop",
    },
    HarnessComponent {
        name: "tool_invocation",
        realized_as: "tool role on INVOKE with a deterministic echo/prefix simulator",
        opcode: "invoke",
        support: SupportStatus::Supported,
        limit: "typed in/code/flag/context ports; a failure is reported, never invented as success",
    },
    HarnessComponent {
        name: "prompt_context_assembly",
        realized_as: "pair/join/prefix behaviors assembling the context value port",
        opcode: "invoke",
        support: SupportStatus::Supported,
        limit: "context is an immutable value port, not a memory subsystem or long-term memory",
    },
    HarnessComponent {
        name: "structured_parse",
        realized_as: "int64/list output types validated by the reducer and the adapter",
        opcode: "invoke",
        support: SupportStatus::Supported,
        limit: "a shape or type mismatch fails closed with output_type_mismatch; no silent coercion",
    },
    HarnessComponent {
        name: "decision",
        realized_as: "branch whose selector is a constant or upstream int64 evaluated by the reducer",
        opcode: "select",
        support: SupportStatus::Supported,
        limit: "one SelectCaseChosen; unselected cases are never called; the parent latches once",
    },
    HarnessComponent {
        name: "bounded_loop",
        realized_as: "loop over a once-materialized snapshot carrying one string local",
        opcode: "iterate",
        support: SupportStatus::Supported,
        limit: "bounded FOREACH, not an unbounded while; the local never escapes the body",
    },
    HarnessComponent {
        name: "retry_recovery",
        realized_as: "retry with a declared attempt budget plus handle matching one failure pin",
        opcode: "retry / handle",
        support: SupportStatus::Supported,
        limit: "occurrence budget is 1+len(delays); recovery is explicit, never an infinite re-drive",
    },
    HarnessComponent {
        name: "context_window",
        realized_as: "dominance-checked context ports and the loop carried local",
        opcode: "value scope",
        support: SupportStatus::Partial,
        limit: "explicit bounded value scoping only; no eviction policy or persistent window is claimed",
    },
    HarnessComponent {
        name: "stop_condition",
        realized_as: "workflow terminal outcome, retry budget exhaustion, fail and cancel",
        opcode: "lifecycle",
        support: SupportStatus::Supported,
        limit: "UNKNOWN, over-budget, cancel and unauthorized calls stop or fail closed; no auto infinite retry",
    },
];

/// Observed call and iteration counts for one terminal run.
///
/// Counts are derived from the committed journal/reducer state (the truth),
/// not from handler-side bookkeeping. A handler that is never called — for
/// example an unselected branch or a cancel-before-start run — contributes
/// zero calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessBudget {
    /// Completed agent-role invocations (deterministic simulated model calls).
    pub model_calls: usize,
    /// Completed tool-role invocations.
    pub tool_calls: usize,
    /// Exact loop body entries (full loop occurrence + iteration index)
    /// materialized in the run. Nested loops and reused indices stay distinct.
    pub loop_iterations: usize,
    /// Extra retry occurrences (`occ.N` with `N >= 2`) materialized by RETRY.
    /// The reducer models a retry as a fresh computation occurrence, each
    /// with its own attempt ordinal starting at 1, not as attempt 2 on one
    /// occurrence, so this is the retry-budget observation.
    pub retry_attempts: usize,
    /// Attempt budget pinned at admission.
    pub max_task_attempts: u32,
    /// Terminal workflow outcome token, or `not_terminal`.
    pub stop: String,
}

impl HarnessBudget {
    /// Structural budget checks against the frozen attempt profile and the
    /// observed retry/iteration occurrences. An empty vec means the run stayed
    /// inside every declared limit.
    #[must_use]
    pub fn violations(&self, instances: &[InstanceView], attempts: &[AttemptView]) -> Vec<String> {
        let mut violations = Vec::new();
        for attempt in attempts {
            if attempt.attempt > self.max_task_attempts {
                violations.push(format!(
                    "occurrence {} attempt {} exceeds the pinned budget {}",
                    attempt.occurrence, attempt.attempt, self.max_task_attempts
                ));
            }
        }
        let observed_retries = count_path_segments(instances, "occ.", 2);
        if observed_retries != self.retry_attempts {
            violations.push(format!(
                "retry_attempts {} disagrees with the {} extra retry occurrences",
                self.retry_attempts, observed_retries
            ));
        }
        violations
    }
}

/// Splits an occurrence key `op<id>:<path>` into its path segments.
fn path_segments(occurrence: &str) -> impl Iterator<Item = &str> {
    let path = occurrence
        .split_once(':')
        .map_or(occurrence, |(_, path)| path);
    path.split('/')
}

/// Counts distinct occurrence-key path segments `prefix<N>` whose ordinal `N`
/// is at least `min_ordinal`.
fn count_path_segments(instances: &[InstanceView], prefix: &str, min_ordinal: u32) -> usize {
    instances
        .iter()
        .flat_map(|view| path_segments(&view.occurrence))
        .filter_map(|segment| segment.strip_prefix(prefix))
        .filter_map(|ordinal| ordinal.parse::<u32>().ok())
        .filter(|ordinal| *ordinal >= min_ordinal)
        .collect::<BTreeSet<u32>>()
        .len()
}

/// Computes the harness budget from a terminal run report and the repository's
/// instance views. Attempt-phase limits are checked separately by
/// [`HarnessBudget::violations`].
#[must_use]
pub fn observe_budget(
    max_task_attempts: u32,
    report: &RunReport,
    _instances: &[InstanceView],
) -> HarnessBudget {
    // Handler-local invocation rows deliberately exclude pre-takeover history.
    // The terminal report carries counts derived from the complete committed
    // Reducer state, so recovery cannot reset Model/Tool/loop/retry consumption.
    let observed = report.budget_observation;
    let model_calls = observed.model_calls;
    let tool_calls = observed.tool_calls;
    let loop_iterations = observed.loop_iterations;
    let retry_attempts = observed.retry_occurrences;
    HarnessBudget {
        model_calls,
        tool_calls,
        loop_iterations,
        retry_attempts,
        max_task_attempts,
        stop: report
            .workflow_outcome
            .clone()
            .unwrap_or_else(|| "not_terminal".to_owned()),
    }
}

impl From<HarnessBudget> for BudgetObservation {
    fn from(budget: HarnessBudget) -> Self {
        BudgetObservation {
            model_calls: budget.model_calls,
            tool_calls: budget.tool_calls,
            invocations: budget.model_calls + budget.tool_calls,
            loop_iterations: budget.loop_iterations,
            retry_occurrences: budget.retry_attempts,
        }
    }
}

/// One harness catalog row by component name.
#[must_use]
pub fn harness_component(name: &str) -> Option<&'static HarnessComponent> {
    HARNESS_CATALOG.iter().find(|entry| entry.name == name)
}

/// Stable catalog text for the editor and the CLI. Field order is fixed.
#[must_use]
pub fn harness_catalog_document() -> String {
    let mut lines = Vec::new();
    lines.push("schema\tharness-catalog-v1".to_owned());
    for entry in HARNESS_CATALOG {
        lines.push(format!(
            "harness\t{}\t{}\t{}\t{}\t{}",
            entry.name,
            entry.realized_as,
            entry.opcode,
            entry.support.as_str(),
            entry.limit
        ));
    }
    lines.join("\n")
}
