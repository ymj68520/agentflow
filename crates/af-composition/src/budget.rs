//! Pre-dispatch budget limits and the preparation gate.
//!
//! # Contract basis
//!
//! The frozen reference reducer puts every INVOKE occurrence through a
//! preparation phase: it emits `ResolveInvocationPreparation` and only
//! schedules `TaskAttempt` 1 after the worker admits
//! `InvocationPreparationOutcome { ready: true }`. Answering `ready: false`
//! is an existing reducer path: the occurrence latches `Failed` and reaches
//! terminal **without** a `TaskAttemptStarted`, without a permit, without a
//! handler call and without any external side effect.
//!
//! This module is the worker-side gate that decides `ready` from budgets
//! declared on the experimental workflow document. It adds no journal event,
//! no hash domain and no reducer microstep: the refusal is a worker ledger
//! entry, and the only fact admitted is the existing preparation outcome.
//!
//! # Counting truth
//!
//! Every count is derived from the committed reducer state
//! ([`af_reference_interpreter::ReferenceSemanticState`]) at the preparation
//! boundary, never from handler bookkeeping. An occurrence that is still
//! `Preparing` has not consumed a call budget. Interleaved runs own separate
//! stores, so their counts never share an allowance.
//!
//! # Per-dimension stage contract
//!
//! The five stage names describe *where* an existing check actually fires.
//! They introduce no new ledger and no new gate:
//!
//! * `PRE_ADMISSION` — the worker answers the frozen reducer preparation
//!   request with `ready: false`, before any `TaskAttemptStarted`, permit,
//!   handler call or side effect. The refusal exists only as a worker
//!   [`PreDispatchRefusal`] entry.
//! * `RESERVATION` — the reducer's own preparation outcome / attempt slot is
//!   the reservation mechanism. There is no separate worker-side permit
//!   ledger, and none is claimed: the reference model has no such ledger.
//! * `IN_FLIGHT_LIMIT` — checked while the run is advancing, between
//!   committed turns; reaching the cap pauses the run without a business
//!   call, and cancellation still completes.
//! * `RESULT_ACCEPTANCE` — a result already produced by the simulator is
//!   rejected *before* it is committed to the journal. An output's size is
//!   not knowable before the call, so this is never presented as a
//!   pre-dispatch measurement: the cap is declared up front, collection is
//!   bounded in the worker, and an oversize result is refused at submission.
//! * `POST_HOC_OBSERVATION` — read-only structural counting
//!   ([`BudgetObservation`] / `HarnessBudget`) that never refuses a call.
//!
//! Dimension to stage mapping: see [`DIMENSION_STAGE_CONTRACT`]. Loop entries
//! count exact `(full loop occurrence, iteration index)` identities, including
//! iterations that never open an INVOKE; retry entries count committed `occ.N`
//! occurrences.

use crate::error::CompositionError;
use crate::execute::DriverState;
use crate::lower::LoweredWorkflow;
use af_reference_interpreter::{
    ComputationOccurrence, InstanceKind, InvocationPhase, OccurrenceStep,
};
use std::collections::BTreeSet;

/// Worker refuses before the reducer schedules attempt 1.
pub const STAGE_PRE_ADMISSION: &str = "PRE_ADMISSION";
/// Reducer preparation outcome reserves the attempt slot; no worker ledger.
pub const STAGE_RESERVATION: &str = "RESERVATION";
/// In-flight turn cap checked between committed turns.
pub const STAGE_IN_FLIGHT_LIMIT: &str = "IN_FLIGHT_LIMIT";
/// Produced result rejected before journal commitment.
pub const STAGE_RESULT_ACCEPTANCE: &str = "RESULT_ACCEPTANCE";
/// Read-only observation that never enforces.
pub const STAGE_POST_HOC_OBSERVATION: &str = "POST_HOC_OBSERVATION";

/// Per-dimension minimum of two optional caps. `None` means unbounded, so the
/// result is bounded only when at least one side is bounded.
fn clamp_dim(base: Option<usize>, tighter: Option<usize>) -> Option<usize> {
    match (base, tighter) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

/// Declared, per-run execution allowances. Every field is an upper bound;
/// `None` means that dimension is unbounded for the run. A limit of zero
/// refuses the first matching call.
///
/// The fields are independent closed claims, not a state machine. The
/// reducer's own `max_task_attempts` profile stays the frozen attempt budget;
/// these limits are the worker's pre-dispatch envelope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BudgetLimits {
    /// Maximum agent-role invocations admitted past preparation (model calls).
    pub model_calls: Option<usize>,
    /// Maximum tool-role invocations admitted past preparation.
    pub tool_calls: Option<usize>,
    /// Maximum total invocations (both roles) admitted past preparation.
    pub invocations: Option<usize>,
    /// Maximum loop body entries the run may enter. One unit is the exact
    /// `(full loop Occurrence, iteration index)` identity; nested loops count
    /// separately and the same index under different parents never collapses.
    pub loop_iterations: Option<usize>,
    /// Maximum extra RETRY occurrences (`occ.N` with `N >= 2`).
    pub retry_occurrences: Option<usize>,
    /// Maximum committed reducer turns (including bootstrap) in the run.
    pub advance_turns: Option<u64>,
    /// Maximum total byte length of the input ports visible at one preparation.
    /// This is neither the AFCTX1 body-byte policy nor a full ModelRequest cap.
    pub context_bytes: Option<usize>,
    /// Maximum byte length of one string output admitted into the journal.
    pub output_bytes: Option<usize>,
}

/// Per-dimension enforcement contract: `(field, stage, where the check fires)`.
///
/// Every [`BudgetLimits`] field appears exactly once. `RESERVATION` has no
/// row because reservation is the reducer's preparation/attempt-slot
/// mechanism, not a worker ledger; `POST_HOC_OBSERVATION` is represented by
/// [`BudgetObservation`] and the harness catalog's structural budget, which
/// never refuse a call.
pub const DIMENSION_STAGE_CONTRACT: &[(&str, &str, &str)] = &[
    (
        "model_calls",
        STAGE_PRE_ADMISSION,
        "preparation_gate counts committed agent-role invocations and answers ready=false before TaskAttemptStarted",
    ),
    (
        "tool_calls",
        STAGE_PRE_ADMISSION,
        "preparation_gate counts committed tool-role invocations and answers ready=false before TaskAttemptStarted",
    ),
    (
        "invocations",
        STAGE_PRE_ADMISSION,
        "preparation_gate counts committed invocations of either role and answers ready=false before any handler call",
    ),
    (
        "loop_iterations",
        STAGE_PRE_ADMISSION,
        "exact committed (full loop occurrence, iteration index) body entries including the entering occurrence; guard evaluations are not body entries",
    ),
    (
        "retry_occurrences",
        STAGE_PRE_ADMISSION,
        "distinct committed occ.N business occurrences (N >= 2); worker attempts are the reducer attempt profile, not this budget",
    ),
    (
        "context_bytes",
        STAGE_PRE_ADMISSION,
        "visible context is assembled and measured at the preparation boundary before the call is admitted",
    ),
    (
        "advance_turns",
        STAGE_IN_FLIGHT_LIMIT,
        "RunDriver stops advancing at the committed-turn cap (PAUSED, journal still queryable); cancellation bypasses the cap",
    ),
    (
        "output_bytes",
        STAGE_RESULT_ACCEPTANCE,
        "cap is declared pre-admission but the produced output is measured and refused before journal commit; not measured before the call",
    ),
];

impl BudgetLimits {
    /// Whether every dimension is unbounded. An empty envelope never refuses.
    #[must_use]
    pub fn is_unbounded(&self) -> bool {
        self.model_calls.is_none()
            && self.tool_calls.is_none()
            && self.invocations.is_none()
            && self.loop_iterations.is_none()
            && self.retry_occurrences.is_none()
            && self.advance_turns.is_none()
            && self.context_bytes.is_none()
            && self.output_bytes.is_none()
    }

    /// Parses the experimental `budgets` object of a workflow document.
    ///
    /// # Errors
    /// [`CompositionError`] for an unknown field or a non-integer/negative value.
    pub fn parse(value: &serde_json::Value) -> Result<Self, CompositionError> {
        let object = value
            .as_object()
            .ok_or_else(|| CompositionError::new("budget_rejected", "budgets must be an object"))?;
        let mut limits = BudgetLimits::default();
        for (key, value) in object {
            if value.is_null() {
                continue;
            }
            let number = value.as_u64().ok_or_else(|| {
                CompositionError::new(
                    "budget_rejected",
                    format!("budget {key} must be a non-negative integer"),
                )
            })?;
            let number = usize::try_from(number).unwrap_or(usize::MAX);
            match key.as_str() {
                "model_calls" => limits.model_calls = Some(number),
                "tool_calls" => limits.tool_calls = Some(number),
                "invocations" => limits.invocations = Some(number),
                "loop_iterations" => limits.loop_iterations = Some(number),
                "retry_occurrences" => limits.retry_occurrences = Some(number),
                "advance_turns" => limits.advance_turns = Some(number as u64),
                "context_bytes" => limits.context_bytes = Some(number),
                "output_bytes" => limits.output_bytes = Some(number),
                other => {
                    return Err(CompositionError::new(
                        "budget_rejected",
                        format!("unknown budget dimension {other}"),
                    ));
                }
            }
        }
        Ok(limits)
    }

    /// Stable JSON for evidence exports. Field order is fixed.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "model_calls": self.model_calls,
            "tool_calls": self.tool_calls,
            "invocations": self.invocations,
            "loop_iterations": self.loop_iterations,
            "retry_occurrences": self.retry_occurrences,
            "advance_turns": self.advance_turns,
            "context_bytes": self.context_bytes,
            "output_bytes": self.output_bytes,
        })
    }

    /// Returns the per-dimension minimum of two envelopes. `None` means
    /// unbounded, so an override can only ever *tighten* the limits declared on
    /// the admitted workflow document, never loosen them. This is the mechanism
    /// by which a shared collaboration allowance constrains a child run's
    /// worker-side preparation gate without mutating the sealed document or its
    /// admission digest: the gate already answers `ready: false` from
    /// worker-side ledger facts, and a tighter limit adds no journal event,
    /// hash domain or reducer microstep.
    #[must_use]
    pub fn tightened_by(&self, other: Option<&BudgetLimits>) -> BudgetLimits {
        let Some(other) = other else {
            return self.clone();
        };
        BudgetLimits {
            model_calls: clamp_dim(self.model_calls, other.model_calls),
            tool_calls: clamp_dim(self.tool_calls, other.tool_calls),
            invocations: clamp_dim(self.invocations, other.invocations),
            loop_iterations: clamp_dim(self.loop_iterations, other.loop_iterations),
            retry_occurrences: clamp_dim(self.retry_occurrences, other.retry_occurrences),
            advance_turns: match (self.advance_turns, other.advance_turns) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, None) => a,
                (None, b) => b,
            },
            context_bytes: clamp_dim(self.context_bytes, other.context_bytes),
            output_bytes: clamp_dim(self.output_bytes, other.output_bytes),
        }
    }

    /// Parses the collaboration envelope carried by a delegation record
    /// (`model_calls`, `tool_calls`, `max_turns`, plus the non-normative
    /// `metering` marker). Only `model_calls` and `tool_calls` become
    /// worker-side gate dimensions here: `max_turns` is the per-advance bound
    /// already enforced through the separate `max_turns` delegation parameter,
    /// so mapping it onto the total-run `advance_turns` dimension would cap
    /// the run before it could terminate. Unknown keys are rejected so an
    /// envelope typo can never be silently unenforced.
    ///
    /// # Errors
    /// [`CompositionError`] on a non-object envelope, an unknown key, or a
    /// non-integer/negative value.
    pub fn parse_collaboration_envelope(
        value: &serde_json::Value,
    ) -> Result<BudgetLimits, CompositionError> {
        let object = value
            .as_object()
            .ok_or_else(|| CompositionError::new("budget_rejected", "budget must be an object"))?;
        let mut limits = BudgetLimits::default();
        for (key, value) in object {
            // `metering` is a marker; `max_turns` is enforced via the
            // delegation parameter rather than the preparation gate.
            if key == "metering" || key == "max_turns" {
                if key == "max_turns" && value.as_u64().is_none() {
                    return Err(CompositionError::new(
                        "budget_rejected",
                        "budget max_turns must be a non-negative integer",
                    ));
                }
                continue;
            }
            let number = value.as_u64().ok_or_else(|| {
                CompositionError::new(
                    "budget_rejected",
                    format!("budget {key} must be a non-negative integer"),
                )
            })?;
            let number = usize::try_from(number).unwrap_or(usize::MAX);
            match key.as_str() {
                "model_calls" => limits.model_calls = Some(number),
                "tool_calls" => limits.tool_calls = Some(number),
                other => {
                    return Err(CompositionError::new(
                        "budget_rejected",
                        format!("unknown collaboration budget dimension {other}"),
                    ));
                }
            }
        }
        Ok(limits)
    }
}

/// One budget refusal. It is a worker ledger entry, not a journal event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreDispatchRefusal {
    /// Journal head seq observed when the refusal was decided.
    pub seq: u64,
    /// Occurrence the reducer had put in preparation.
    pub occurrence: String,
    /// Composition node id backing the occurrence.
    pub node_id: String,
    /// Registered component name.
    pub component: String,
    /// `agent` or `tool`.
    pub role: &'static str,
    /// Budget dimension that refused the call.
    pub budget: String,
    /// Declared limit.
    pub limit: u64,
    /// Value observed against the limit when refusing.
    pub observed: u64,
    /// `pre_dispatch` (preparation answered `ready=false`) or `pre_journal`
    /// (an oversized output is refused before its outcome fact is admitted).
    pub stage: &'static str,
}

/// Counts derived from committed state, used for both gating and observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BudgetObservation {
    /// Agent-role invocations already past preparation.
    pub model_calls: usize,
    /// Tool-role invocations already past preparation.
    pub tool_calls: usize,
    /// Total invocations past preparation.
    pub invocations: usize,
    /// Exact loop body entries already entered.
    pub loop_iterations: usize,
    /// Distinct extra retry occurrences materialized so far.
    pub retry_occurrences: usize,
}

impl BudgetObservation {
    /// Gate-side counts: every committed invoke occurrence past preparation.
    ///
    /// A `Ready` occurrence is deliberately counted here even though no
    /// attempt is scheduled yet. The preparation gate is evaluated while
    /// sibling occurrences may sit in that window, and counting them keeps
    /// two interleaved preparations from both taking the last admitted slot.
    /// Settlement must not use this counter: a pre-dispatch refusal latches
    /// an occurrence terminal in this same shape without ever executing.
    pub(crate) fn of<T: DriverState + ?Sized>(driver: &T, lowered: &LoweredWorkflow) -> Self {
        Self::count(driver, lowered, false)
    }

    /// Settlement-grade consumption: only invoke occurrences that obtained
    /// execution admission, i.e. that scheduled at least one attempt.
    ///
    /// The frozen reducer answers `InvocationPreparationOutcome { ready:
    /// false }` by latching the occurrence `Terminal(Failed)` *without* a
    /// `TaskAttemptStarted` and without an attempt record. Such an occurrence
    /// never entered a handler and consumes no call budget. A scheduled
    /// attempt keeps its consumption whatever the attempt outcome — a real
    /// failure still occupied the dimension.
    pub(crate) fn consumed<T: DriverState + ?Sized>(driver: &T, lowered: &LoweredWorkflow) -> Self {
        Self::count(driver, lowered, true)
    }

    fn count<T: DriverState + ?Sized>(
        driver: &T,
        lowered: &LoweredWorkflow,
        admitted_only: bool,
    ) -> Self {
        let mut model_calls = 0usize;
        let mut tool_calls = 0usize;
        for instance in driver.state().instances.values() {
            let InstanceKind::Invoke(invocation) = &instance.kind else {
                continue;
            };
            if invocation.phase == InvocationPhase::Preparing {
                continue;
            }
            if admitted_only && invocation.attempts.is_empty() {
                // Pre-dispatch refusal (or cancellation before admission):
                // no executor was ever entered for this occurrence.
                continue;
            }
            match role_of(lowered, &instance.occurrence) {
                Some("agent") => model_calls += 1,
                Some("tool") => tool_calls += 1,
                _ => {}
            }
        }
        BudgetObservation {
            model_calls,
            tool_calls,
            invocations: model_calls + tool_calls,
            loop_iterations: loop_iteration_entries(driver).len(),
            retry_occurrences: distinct_segments(driver, "occ.", 2),
        }
    }
}

/// The gate decision for one preparation request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GateDecision {
    /// Admit preparation; the reducer may schedule attempt 1.
    Ready,
    /// Refuse preparation with the violating dimension.
    Refuse {
        budget: String,
        limit: u64,
        observed: u64,
    },
}

/// Evaluates the pre-dispatch gate for one occurrence in preparation.
pub(crate) fn preparation_gate<T: DriverState + ?Sized>(
    driver: &T,
    lowered: &LoweredWorkflow,
    occurrence: &ComputationOccurrence,
    limits: &BudgetLimits,
) -> GateDecision {
    let Some(site) = lowered.invokes.get(&occurrence.plan_op.raw()) else {
        return GateDecision::Refuse {
            budget: "unknown_invoke".to_owned(),
            limit: 0,
            observed: 0,
        };
    };
    let role = site.role;
    // Skill limits are checked before the wider run envelope. A scope counts
    // committed invocations whose flattened nodes descend from that exact
    // Skill instance path; the currently preparing occurrence is not counted.
    // Loops therefore aggregate per reference, while sibling and nested Skill
    // references retain independent (and optionally nested) scopes.
    for scope in &lowered.skill_constraints {
        if !scope.node_ids.contains(&site.node_id) {
            continue;
        }
        let mut model_calls = 0usize;
        let mut tool_calls = 0usize;
        for instance in driver.state().instances.values() {
            let InstanceKind::Invoke(invocation) = &instance.kind else {
                continue;
            };
            if invocation.phase == InvocationPhase::Preparing {
                continue;
            }
            let Some(other) = lowered.invokes.get(&instance.occurrence.plan_op.raw()) else {
                continue;
            };
            if !scope.node_ids.contains(&other.node_id) {
                continue;
            }
            match other.role {
                "agent" => model_calls += 1,
                "tool" => tool_calls += 1,
                _ => {}
            }
        }
        if role == "agent"
            && let Some(limit) = scope.max_model_calls
            && model_calls >= limit as usize
        {
            return GateDecision::Refuse {
                budget: format!("skill_model_calls:{}", scope.instance_path.join("/")),
                limit: u64::from(limit),
                observed: model_calls as u64,
            };
        }
        if role == "tool"
            && let Some(limit) = scope.max_tool_calls
            && tool_calls >= limit as usize
        {
            return GateDecision::Refuse {
                budget: format!("skill_tool_calls:{}", scope.instance_path.join("/")),
                limit: u64::from(limit),
                observed: tool_calls as u64,
            };
        }
    }
    let observed = BudgetObservation::of(driver, lowered);
    if let Some(limit) = limits.model_calls {
        if role == "agent" && observed.model_calls >= limit {
            return GateDecision::Refuse {
                budget: "model_calls".to_owned(),
                limit: limit as u64,
                observed: observed.model_calls as u64,
            };
        }
    }
    if let Some(limit) = limits.tool_calls {
        if role == "tool" && observed.tool_calls >= limit {
            return GateDecision::Refuse {
                budget: "tool_calls".to_owned(),
                limit: limit as u64,
                observed: observed.tool_calls as u64,
            };
        }
    }
    if let Some(limit) = limits.invocations {
        if observed.invocations >= limit {
            return GateDecision::Refuse {
                budget: "invocations".to_owned(),
                limit: limit as u64,
                observed: observed.invocations as u64,
            };
        }
    }
    if let Some(limit) = limits.loop_iterations {
        let mut entering = loop_iteration_entries(driver);
        entering.extend(loop_entries_for_occurrence(driver.state(), occurrence));
        let entering = entering.len();
        if entering > limit {
            return GateDecision::Refuse {
                budget: "loop_iterations".to_owned(),
                limit: limit as u64,
                observed: entering as u64,
            };
        }
    }
    if let Some(limit) = limits.retry_occurrences {
        let entering = distinct_segments_including(driver, occurrence, "occ.", 2);
        if entering > limit {
            return GateDecision::Refuse {
                budget: "retry_occurrences".to_owned(),
                limit: limit as u64,
                observed: entering as u64,
            };
        }
    }
    if let Some(limit) = limits.context_bytes {
        let visible = visible_context_bytes(driver, lowered, occurrence);
        if visible > limit {
            return GateDecision::Refuse {
                budget: "context_bytes".to_owned(),
                limit: limit as u64,
                observed: visible as u64,
            };
        }
    }
    GateDecision::Ready
}

/// Distinct path segment ordinals (`prefix<N>`) across committed occurrences.
fn distinct_segments<T: DriverState + ?Sized>(driver: &T, prefix: &str, min_ordinal: u32) -> usize {
    let mut ordinals = BTreeSet::new();
    for instance in driver.state().instances.values() {
        collect_segments(&instance.occurrence, prefix, min_ordinal, &mut ordinals);
    }
    ordinals.len()
}

/// As [`distinct_segments`], but also counts the segment of an occurrence
/// that is still in preparation and therefore not yet committed.
fn distinct_segments_including<T: DriverState + ?Sized>(
    driver: &T,
    occurrence: &ComputationOccurrence,
    prefix: &str,
    min_ordinal: u32,
) -> usize {
    let mut ordinals = BTreeSet::new();
    for instance in driver.state().instances.values() {
        collect_segments(&instance.occurrence, prefix, min_ordinal, &mut ordinals);
    }
    collect_segments(occurrence, prefix, min_ordinal, &mut ordinals);
    ordinals.len()
}

/// One exact loop body entry: the full loop Occurrence plus the iteration
/// index materialized under it.
fn loop_entry_of(
    state: &af_reference_interpreter::ReferenceSemanticState,
    instance: &af_reference_interpreter::ComputationInstanceState,
) -> Option<(String, u64)> {
    let parent = instance.parent.as_ref()?;
    let parent_instance = state.instances.get(&parent.key())?;
    if !matches!(parent_instance.kind, InstanceKind::Iterate(_)) {
        return None;
    }
    let (last, prefix) = instance.occurrence.path.steps().split_last()?;
    if prefix != parent_instance.occurrence.path.steps() {
        return None;
    }
    let OccurrenceStep::Iteration(index) = last else {
        return None;
    };
    Some((parent_instance.occurrence.key(), *index))
}

/// Every committed loop body entry. Only actual iteration children of an
/// ITERATE occurrence count; guard evaluations and ordinary occurrences never
/// become entries.
fn loop_iteration_entries<T: DriverState + ?Sized>(driver: &T) -> BTreeSet<(String, u64)> {
    let state = driver.state();
    let mut entries = BTreeSet::new();
    for instance in state.instances.values() {
        if let Some(entry) = loop_entry_of(state, instance) {
            entries.insert(entry);
        }
    }
    entries
}

/// Entries on the current occurrence's ancestor chain that may not be committed
/// in the snapshot yet. The gate still uses one identity set.
fn loop_entries_for_occurrence(
    state: &af_reference_interpreter::ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
) -> BTreeSet<(String, u64)> {
    let mut entries = BTreeSet::new();
    let mut current = Some(occurrence.clone());
    while let Some(candidate) = current.as_ref() {
        let key = candidate.key();
        let Some(instance) = state.instances.get(&key) else {
            break;
        };
        if let Some(entry) = loop_entry_of(state, instance) {
            entries.insert(entry);
        }
        current.clone_from(&instance.parent);
    }
    entries
}

fn collect_segments(
    occurrence: &ComputationOccurrence,
    prefix: &str,
    min_ordinal: u32,
    ordinals: &mut BTreeSet<u32>,
) {
    let key = occurrence.key();
    let path = key.split_once(':').map_or(key.as_str(), |(_, path)| path);
    for segment in path.split('/') {
        if let Some(ordinal) = segment
            .strip_prefix(prefix)
            .and_then(|raw| raw.parse::<u32>().ok())
        {
            if ordinal >= min_ordinal {
                ordinals.insert(ordinal);
            }
        }
    }
}

/// Total byte length of the values this occurrence's input ports can resolve
/// from committed state and admitted run inputs at preparation time.
fn visible_context_bytes<T: DriverState + ?Sized>(
    driver: &T,
    lowered: &LoweredWorkflow,
    occurrence: &ComputationOccurrence,
) -> usize {
    let Some(site) = lowered.invokes.get(&occurrence.plan_op.raw()) else {
        return 0;
    };
    let state = driver.state();
    let mut total = 0usize;
    for (_, slot) in &site.inputs {
        if let Some(value) = state.lookup_value(occurrence, *slot) {
            total += value_byte_len(&value);
        } else if let Some(value) = driver.produced_slot(*slot) {
            total += value_byte_len(&value);
        } else if let Some(value) = driver.admitted_input(*slot) {
            total += value.len();
        }
    }
    total
}

fn value_byte_len(value: &af_core::Value) -> usize {
    match value {
        af_core::Value::String(text) => text.len(),
        other => format!("{other:?}").len(),
    }
}

/// Role of the invoke site an occurrence lowers to.
fn role_of<'a>(
    lowered: &'a LoweredWorkflow,
    occurrence: &ComputationOccurrence,
) -> Option<&'a str> {
    lowered
        .invokes
        .get(&occurrence.plan_op.raw())
        .map(|site| site.role)
}
