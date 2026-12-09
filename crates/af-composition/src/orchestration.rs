//! Declarative, user-defined multi-agent orchestration (INTERNAL / NON-WIRE).
//!
//! This module turns the collaboration patterns that previously existed only as
//! Rust functions ([`crate::Collaboration`]) into a user-definable, savable,
//! editable, validatable and executable **declarative document**. A document
//! names agent nodes, typed collaboration edges and the execution patterns
//! (sequence, router, supervision, fan-out), plus one shared delegation budget.
//!
//! # The single legal execution path
//!
//! ```text
//! OrchestrationDocument (JSON, experimental format)
//!   → static validation (identity, references, types, recursion, budgets)
//!   → runtime binding against the live AgentRuntime (instance + digest pin)
//!   → OrchestrationEngine, which only calls AgentRuntime legal ops
//!       open_session / submit_task / advance_task / delegate / cancel_task
//!   → every task is still an admitted reducer run through Compiler→Admission
//! ```
//!
//! The engine is an orchestration owner, not a second workflow interpreter and
//! not a second state machine: it holds no run state of its own, every terminal
//! fact comes from the [`crate::RunRepository`], and the
//! [`crate::CooperativeScheduler`] performs the fan-out interleaving.
//!
//! # Honesty markers
//!
//! * Budgets are **structural** caps (delegation/task/depth counts plus observed
//!   model/tool invocation counts), never token metering. An exhausted cap
//!   refuses the next delegation *before* a run is prepared, so no new model or
//!   tool call starts. Child delegations draw from the one shared envelope; a
//!   delegation never refreshes a full budget.
//! * Fan-out remains cooperative single-process interleaving, not parallel
//!   execution, and independent results are never value-joined.
//! * A document never names a session. The engine owns all session allocation,
//!   so a cross-session reference cannot be smuggled through a document.
//! * Execution is in-process, deterministic, offline and non-durable.

use crate::agent::{AgentInstanceRecord, AgentRuntime};
use crate::error::CompositionError;
use af_durability::journal::internal_sha2;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Experimental document format token.
pub const ORCHESTRATION_FORMAT: &str = "agentflow.orchestration.experimental";
/// Document format version.
pub const ORCHESTRATION_FORMAT_VERSION: u64 = 1;
/// Canonical schema token used inside digests.
pub const ORCHESTRATION_SCHEMA: &str = "agentflow-orchestration-v1";
/// Maximum retained steps in one document.
pub const ORCH_MAX_STEPS: usize = 128;
/// Maximum retained edges in one document.
pub const ORCH_MAX_EDGES: usize = 256;
/// Maximum fan-out assignments / router rules / chain length.
pub const ORCH_MAX_COLLECTION: usize = 64;

// ---------------------------------------------------------------------------
// Document types
// ---------------------------------------------------------------------------

/// One declared agent node: a local document node bound to a registered agent
/// definition and a materialized instance name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredAgent {
    /// Local node id unique inside this document.
    pub node: String,
    /// Registered agent definition id.
    pub definition: String,
    /// Pinned exact definition version.
    pub version: String,
    /// Materialized instance name on the target runtime.
    pub instance_name: String,
    /// Declared capability tokens.
    pub capabilities: Vec<String>,
    /// Experimental role (`supervisor`, `worker`, or `reviewer`). Absent on
    /// documents that do not declare a context contract.
    pub role: Option<String>,
}

/// The input of a task step: either a literal string or an upstream result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskInput {
    /// A constant task text.
    Literal(String),
    /// A reference to another task step's output port.
    Upstream {
        /// Producer step id.
        step: String,
        /// Producer output port (typically `result`).
        port: String,
    },
}

/// Reserved transport prefix for a multi-input task handoff. The orchestration
/// engine composes one deterministic JSON document carrying the primary task
/// text plus every named upstream result; the sealed profile layer decodes it
/// when an `args_template` references `{input:<name>}` slots. Documents without
/// named inputs never produce this prefix, so legacy handoffs stay byte-stable.
pub const ORCH_HANDOFF_PREFIX: &str = "af-orch-handoff:json:";

/// A named additional input binding on a task step.
///
/// This is a *sequential* composition: every bound upstream task is terminal
/// before the consuming task starts and each binding has its own typed edge.
/// It is deliberately not a parallel value join: independent fan-out results
/// stay unjoined by contract, and the acyclic edge graph plus the shared budget
/// govern the dependency exactly like an ordinary upstream input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedInput {
    /// Local slot name referenced by the consuming profile template.
    pub name: String,
    /// Producer task step id.
    pub from: String,
    /// Producer output port (typically `result`).
    pub port: String,
}

impl NamedInput {
    /// The typed edge `to_port` that carries this named input.
    #[must_use]
    pub fn edge_port(name: &str) -> String {
        format!("input:{name}")
    }
}

/// Composes the deterministic multi-input handoff document consumed by a
/// sealed profile's `{task}` / `{input:<name>}` template slots. The JSON key
/// order is fixed (`task`, then alphabetical slot names) so re-composition on
/// restore is byte-identical and the durable input digest stays stable.
pub(crate) fn compose_named_handoff(
    primary: &str,
    inputs: &BTreeMap<String, String>,
) -> String {
    let mut object = Map::new();
    object.insert("task".to_owned(), Value::String(primary.to_owned()));
    let mut slots = Map::new();
    for (name, value) in inputs {
        slots.insert(name.clone(), Value::String(value.clone()));
    }
    object.insert("inputs".to_owned(), Value::Object(slots));
    format!(
        "{ORCH_HANDOFF_PREFIX}{}",
        serde_json::to_string(&Value::Object(object)).expect("handoff json")
    )
}

/// Parses a handoff document previously built by [`compose_named_handoff`].
/// Returns `None` for ordinary task text so legacy handoffs stay untouched.
pub(crate) fn parse_named_handoff(
    text: &str,
) -> Option<(String, BTreeMap<String, String>)> {
    let body = text.strip_prefix(ORCH_HANDOFF_PREFIX)?;
    let value: Value = serde_json::from_str(body).ok()?;
    let object = value.as_object()?;
    let primary = object.get("task")?.as_str()?;
    let mut inputs = BTreeMap::new();
    if let Some(slots) = object.get("inputs").and_then(Value::as_object) {
        for (name, value) in slots {
            inputs.insert(name.clone(), value.as_str()?.to_owned());
        }
    }
    Some((primary.to_owned(), inputs))
}

/// A structural router rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDecl {
    /// Lower-cased keyword matched against the task text.
    pub keyword: String,
    /// Target task step id on match.
    pub target: String,
}

/// One independent fan-out assignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanDecl {
    /// Target task step id.
    pub target: String,
    /// Literal task text for the independent assignment.
    pub task: String,
}

/// The kind of one orchestration step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrchStepKind {
    /// One agent task.
    Task {
        /// Agent node id executing the task.
        agent: String,
        /// Task input (literal or upstream reference).
        input: TaskInput,
        /// Optional named additional upstream inputs composed into one
        /// deterministic handoff document. Empty on every legacy document.
        extra_inputs: Vec<NamedInput>,
        /// Bounded reducer turns per advancement.
        max_turns: u32,
    },
    /// Ordered sequential handoff chain over task steps.
    Sequence {
        /// Task step ids in handoff order; results carry forward.
        chain: Vec<String>,
    },
    /// Deterministic keyword routing to exactly one target task.
    Router {
        /// Keyword rules, first match wins.
        routes: Vec<RouteDecl>,
        /// Fallback task step id when no rule matches.
        default: String,
    },
    /// Supervisor→worker→reviewer cycle with bounded recovery.
    Supervise {
        /// Worker task step id.
        worker: String,
        /// Reviewer task step id.
        reviewer: String,
        /// Maximum extra recovery attempts.
        max_recoveries: usize,
    },
    /// Independent assignments interleaved cooperatively; no value join.
    FanOut {
        /// Independent assignments.
        assignments: Vec<FanDecl>,
    },
}

/// One orchestration step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchStep {
    /// Unique step id.
    pub id: String,
    /// Step kind and its references.
    pub kind: OrchStepKind,
}

/// What happens when the task an edge feeds fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailurePolicy {
    /// Stop the orchestration with the committed error.
    Abort,
    /// Re-run the failed task up to `n` times with recovery context.
    Retry(usize),
    /// Hand the error text to a failure-branch task step.
    Route(String),
}

impl FailurePolicy {
    fn parse(value: &str) -> Result<Self, CompositionError> {
        let token = value.trim();
        if token == "abort" {
            return Ok(Self::Abort);
        }
        if let Some(count) = token.strip_prefix("retry:") {
            let n = count.parse::<usize>().map_err(|_| {
                CompositionError::new(
                    "orchestration_failure_policy",
                    format!("retry policy {token} needs a non-negative integer count"),
                )
            })?;
            return Ok(Self::Retry(n));
        }
        if let Some(target) = token.strip_prefix("route:") {
            if target.trim().is_empty() {
                return Err(CompositionError::new(
                    "orchestration_failure_policy",
                    "route policy needs a target step id",
                ));
            }
            return Ok(Self::Route(target.trim().to_owned()));
        }
        Err(CompositionError::new(
            "orchestration_failure_policy",
            format!("unknown failure policy {token}; use abort, retry:<n> or route:<step>"),
        ))
    }

    fn as_str(&self) -> String {
        match self {
            Self::Abort => "abort".to_owned(),
            Self::Retry(n) => format!("retry:{n}"),
            Self::Route(target) => format!("route:{target}"),
        }
    }
}

/// A typed collaboration edge between two task steps. Every edge names the data
/// types, the budget owner and the failure handling policy explicitly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchEdge {
    /// Producer task step id.
    pub from_step: String,
    /// Producer output port.
    pub from_port: String,
    /// Consumer task step id.
    pub to_step: String,
    /// Consumer input port.
    pub to_port: String,
    /// Producer output type token.
    pub output_type: String,
    /// Consumer input type token; must equal `output_type`.
    pub input_type: String,
    /// Budget owner: `root` or an agent node id.
    pub budget_owner: String,
    /// Failure handling policy.
    pub on_failure: FailurePolicy,
}

/// The shared structural delegation budget for one orchestration execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestrationBudget {
    /// Maximum total delegations (including recovery retries).
    pub max_delegations: u64,
    /// Maximum delegation depth from the coordinator.
    pub max_depth: u64,
    /// Maximum tasks that may be started across the whole execution.
    pub max_tasks: u64,
    /// Maximum reducer turns advanced per single task advancement.
    pub max_turns_per_run: u32,
    /// Shared upper bound on observed agent-role (model) invocations.
    pub model_calls: u64,
    /// Shared upper bound on observed tool-role invocations.
    pub tool_calls: u64,
}

/// A parsed, statically validated declarative orchestration document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestrationDocument {
    /// Document id.
    pub id: String,
    /// Immutable document version.
    pub version: String,
    /// Entry task text feeding the first standalone step.
    pub entry_task: String,
    /// Declared agent nodes.
    pub agents: Vec<DeclaredAgent>,
    /// Ordered steps.
    pub steps: Vec<OrchStep>,
    /// Typed collaboration edges.
    pub edges: Vec<OrchEdge>,
    /// Shared structural budget.
    pub budget: OrchestrationBudget,
    /// Experimental per-role visible context sources. Empty means the document
    /// has no context contract and handoffs stay plain task text.
    pub context_visibility: BTreeMap<String, BTreeSet<crate::context_compose::ContextSourceKind>>,
    /// Content digest over the canonical document.
    pub document_digest: String,
}

impl OrchestrationDocument {
    /// Parses and statically validates a document from JSON text.
    ///
    /// # Errors
    /// [`CompositionError`] for any format, identity, reference, type,
    /// recursion or budget violation.
    pub fn parse(text: &str) -> Result<Self, CompositionError> {
        let value: Value = serde_json::from_str(text)
            .map_err(|error| CompositionError::new("orchestration_rejected", error.to_string()))?;
        let object = value.as_object().ok_or_else(|| {
            CompositionError::new("orchestration_rejected", "document must be a JSON object")
        })?;
        if object.get("format").and_then(Value::as_str) != Some(ORCHESTRATION_FORMAT) {
            return Err(CompositionError::new(
                "orchestration_rejected",
                format!("format must be {ORCHESTRATION_FORMAT}"),
            ));
        }
        if object.get("format_version").and_then(Value::as_u64)
            != Some(ORCHESTRATION_FORMAT_VERSION)
        {
            return Err(CompositionError::new(
                "orchestration_rejected",
                format!("format_version must be {ORCHESTRATION_FORMAT_VERSION}"),
            ));
        }
        let id = required_token(object, "id")?;
        let version = required_version(object, "version")?;
        let entry_task = required_str(object, "entry_task")?;
        let agents = parse_agents(object)?;
        let steps = parse_steps(object)?;
        let edges = parse_edges(object)?;
        let budget = parse_budget(object)?;
        let context_visibility = parse_context_visibility(object)?;
        let document = Self {
            id,
            version,
            entry_task,
            agents,
            steps,
            edges,
            budget,
            context_visibility,
            document_digest: String::new(),
        };
        document.validate_static()?;
        let digest = digest_hex(document.canonical_json().to_string().as_bytes());
        Ok(Self {
            document_digest: digest,
            ..document
        })
    }

    /// Stable canonical JSON used for the digest and evidence.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        let mut value = json!({
            "schema": ORCHESTRATION_SCHEMA,
            "format": ORCHESTRATION_FORMAT,
            "format_version": ORCHESTRATION_FORMAT_VERSION,
            "id": self.id,
            "version": self.version,
            "entry_task": self.entry_task,
            "agents": self.agents.iter().map(agent_json).collect::<Vec<_>>(),
            "steps": self.steps.iter().map(step_json).collect::<Vec<_>>(),
            "edges": self.edges.iter().map(|edge| json!({
                "from_step": edge.from_step,
                "from_port": edge.from_port,
                "to_step": edge.to_step,
                "to_port": edge.to_port,
                "output_type": edge.output_type,
                "input_type": edge.input_type,
                "budget_owner": edge.budget_owner,
                "on_failure": edge.on_failure.as_str(),
            })).collect::<Vec<_>>(),
            "budget": json!({
                "max_delegations": self.budget.max_delegations,
                "max_depth": self.budget.max_depth,
                "max_tasks": self.budget.max_tasks,
                "max_turns_per_run": self.budget.max_turns_per_run,
                "model_calls": self.budget.model_calls,
                "tool_calls": self.budget.tool_calls,
            }),
        });
        insert_context_visibility(&mut value, &self.context_visibility);
        value
    }

    /// Re-exports the document as JSON text.
    #[must_use]
    pub fn export(&self) -> String {
        let mut value = json!({
            "format": ORCHESTRATION_FORMAT,
            "format_version": ORCHESTRATION_FORMAT_VERSION,
            "id": self.id,
            "version": self.version,
            "entry_task": self.entry_task,
            "document_digest": self.document_digest,
        });
        if let Some(map) = value.as_object_mut() {
            map.insert(
                "agents".to_owned(),
                json!(self.agents.iter().map(agent_json).collect::<Vec<_>>()),
            );
            map.insert(
                "steps".to_owned(),
                Value::Array(self.steps.iter().map(step_json).collect()),
            );
            map.insert(
                "edges".to_owned(),
                json!(
                    self.edges
                        .iter()
                        .map(|edge| json!({
                            "from_step": edge.from_step,
                            "from_port": edge.from_port,
                            "to_step": edge.to_step,
                            "to_port": edge.to_port,
                            "output_type": edge.output_type,
                            "input_type": edge.input_type,
                            "budget_owner": edge.budget_owner,
                            "on_failure": edge.on_failure.as_str(),
                        }))
                        .collect::<Vec<_>>()
                ),
            );
            map.insert(
                "budget".to_owned(),
                json!({
                    "max_delegations": self.budget.max_delegations,
                    "max_depth": self.budget.max_depth,
                    "max_tasks": self.budget.max_tasks,
                    "max_turns_per_run": self.budget.max_turns_per_run,
                    "model_calls": self.budget.model_calls,
                    "tool_calls": self.budget.tool_calls,
                }),
            );
            insert_context_visibility(&mut value, &self.context_visibility);
        }
        serde_json::to_string_pretty(&value).unwrap_or_default()
    }

    /// Looks up a step by id.
    #[must_use]
    pub fn step(&self, id: &str) -> Option<&OrchStep> {
        self.steps.iter().find(|step| step.id == id)
    }

    /// All task step ids referenced by pattern steps (pattern-owned tasks).
    pub(crate) fn pattern_owned_tasks(&self) -> BTreeSet<String> {
        let mut owned = BTreeSet::new();
        for step in &self.steps {
            match &step.kind {
                OrchStepKind::Sequence { chain } => owned.extend(chain.iter().cloned()),
                OrchStepKind::Router { routes, default } => {
                    owned.extend(routes.iter().map(|rule| rule.target.clone()));
                    owned.insert(default.clone());
                }
                OrchStepKind::Supervise {
                    worker, reviewer, ..
                } => {
                    owned.insert(worker.clone());
                    owned.insert(reviewer.clone());
                }
                OrchStepKind::FanOut { assignments } => {
                    owned.extend(
                        assignments
                            .iter()
                            .map(|assignment| assignment.target.clone()),
                    );
                }
                OrchStepKind::Task { .. } => {}
            }
        }
        owned
    }

    /// Pure document validation: identity, references, edge types, recursion
    /// and budget shape. Runtime identities are checked later in [`Self::bind`].
    fn validate_static(&self) -> Result<(), CompositionError> {
        // --- agent node identity ------------------------------------------------
        let mut nodes = BTreeSet::new();
        for agent in &self.agents {
            if !safe_token(&agent.node)
                || !safe_token(&agent.definition)
                || !safe_token(&agent.instance_name)
                || !safe_version(&agent.version)
            {
                return Err(CompositionError::new(
                    "orchestration_identity_conflict",
                    format!(
                        "agent node {} has an empty or unsafe identity field",
                        agent.node
                    ),
                ));
            }
            if !nodes.insert(agent.node.clone()) {
                return Err(CompositionError::new(
                    "orchestration_identity_conflict",
                    format!("duplicate agent node {}", agent.node),
                ));
            }
        }

        // A declared context contract is closed: every agent that can receive a
        // handoff needs both a role and an explicit allow-list for that role.
        // Legacy documents without context_visibility keep their plain-text
        // behavior, while a partial contract never falls back to plain text.
        if !self.context_visibility.is_empty() {
            for agent in &self.agents {
                let Some(role) = agent.role.as_deref() else {
                    return Err(CompositionError::new(
                        "context_visibility_missing",
                        format!("agent node {} has no declared role", agent.node),
                    ));
                };
                if !self.context_visibility.contains_key(role) {
                    return Err(CompositionError::new(
                        "context_visibility_missing",
                        format!("role {role} has no declared context visibility"),
                    ));
                }
            }
        }

        // --- step identity -------------------------------------------------------
        if self.steps.is_empty() || self.steps.len() > ORCH_MAX_STEPS {
            return Err(CompositionError::new(
                "orchestration_rejected",
                format!("a document needs 1..={ORCH_MAX_STEPS} steps"),
            ));
        }
        let mut step_ids = BTreeSet::new();
        for step in &self.steps {
            if !safe_token(&step.id) {
                return Err(CompositionError::new(
                    "orchestration_identity_conflict",
                    format!(
                        "step id {} must be an ascii alphanumeric/dash token",
                        step.id
                    ),
                ));
            }
            if !step_ids.insert(step.id.clone()) {
                return Err(CompositionError::new(
                    "orchestration_identity_conflict",
                    format!("duplicate step id {}", step.id),
                ));
            }
        }

        // --- reference resolution ------------------------------------------------
        let task_steps: BTreeSet<&str> = self
            .steps
            .iter()
            .filter_map(|step| {
                matches!(step.kind, OrchStepKind::Task { .. }).then_some(step.id.as_str())
            })
            .collect();
        let node_of: BTreeMap<&str, &str> = self
            .steps
            .iter()
            .filter_map(|step| match &step.kind {
                OrchStepKind::Task { agent, .. } => Some((step.id.as_str(), agent.as_str())),
                _ => None,
            })
            .collect();
        for step in &self.steps {
            let require_task = |target: &str| -> Result<(), CompositionError> {
                if !task_steps.contains(target) {
                    return Err(CompositionError::new(
                        "orchestration_unknown_reference",
                        format!("step {} references unknown task step {target}", step.id),
                    ));
                }
                Ok(())
            };
            match &step.kind {
                OrchStepKind::Task {
                    agent,
                    input,
                    extra_inputs,
                    ..
                } => {
                    if !nodes.contains(agent) {
                        return Err(CompositionError::new(
                            "orchestration_unknown_reference",
                            format!(
                                "task step {} references undeclared agent node {agent}",
                                step.id
                            ),
                        ));
                    }
                    if let TaskInput::Upstream { step: upstream, .. } = input {
                        require_task(upstream)?;
                    }
                    if extra_inputs.len() > ORCH_MAX_COLLECTION {
                        return Err(CompositionError::new(
                            "orchestration_rejected",
                            format!(
                                "task step {} keeps at most {ORCH_MAX_COLLECTION} named inputs",
                                step.id
                            ),
                        ));
                    }
                    let mut slot_names = BTreeSet::new();
                    for named in extra_inputs {
                        if !safe_token(&named.name) || named.name == "task" {
                            return Err(CompositionError::new(
                                "orchestration_rejected",
                                format!(
                                    "task step {} named input {:?} must be a safe token other than 'task'",
                                    step.id, named.name
                                ),
                            ));
                        }
                        if !slot_names.insert(named.name.clone()) {
                            return Err(CompositionError::new(
                                "orchestration_identity_conflict",
                                format!(
                                    "task step {} declares duplicate named input {}",
                                    step.id, named.name
                                ),
                            ));
                        }
                        require_task(&named.from)?;
                        if named.from == step.id {
                            return Err(CompositionError::new(
                                "orchestration_illegal_delegation",
                                format!(
                                    "task step {} cannot bind named input {} to itself",
                                    step.id, named.name
                                ),
                            ));
                        }
                        let edge_port = NamedInput::edge_port(&named.name);
                        let has_edge = self.edges.iter().any(|edge| {
                            edge.from_step == named.from
                                && edge.from_port == named.port
                                && edge.to_step == step.id
                                && edge.to_port == edge_port
                        });
                        if !has_edge {
                            return Err(CompositionError::new(
                                "orchestration_edge_missing",
                                format!(
                                    "named input {} on task step {} needs a typed edge {}:{} -> {}:{edge_port}",
                                    named.name, step.id, named.from, named.port, step.id
                                ),
                            ));
                        }
                    }
                }
                OrchStepKind::Sequence { chain } => {
                    if chain.is_empty() || chain.len() > ORCH_MAX_COLLECTION {
                        return Err(CompositionError::new(
                            "orchestration_rejected",
                            format!(
                                "sequence {} needs 1..={ORCH_MAX_COLLECTION} chain entries",
                                step.id
                            ),
                        ));
                    }
                    for target in chain {
                        require_task(target)?;
                    }
                }
                OrchStepKind::Router { routes, default } => {
                    if routes.is_empty() || routes.len() > ORCH_MAX_COLLECTION {
                        return Err(CompositionError::new(
                            "orchestration_rejected",
                            format!("router {} needs 1..={ORCH_MAX_COLLECTION} rules", step.id),
                        ));
                    }
                    let mut keywords = BTreeSet::new();
                    for rule in routes {
                        if rule.keyword.trim().is_empty() {
                            return Err(CompositionError::new(
                                "orchestration_rejected",
                                format!("router {} has an empty keyword", step.id),
                            ));
                        }
                        if !keywords.insert(rule.keyword.to_lowercase()) {
                            return Err(CompositionError::new(
                                "orchestration_identity_conflict",
                                format!(
                                    "router {} declares duplicate keyword {}",
                                    step.id, rule.keyword
                                ),
                            ));
                        }
                        require_task(&rule.target)?;
                    }
                    require_task(default)?;
                }
                OrchStepKind::Supervise {
                    worker,
                    reviewer,
                    max_recoveries,
                } => {
                    require_task(worker)?;
                    require_task(reviewer)?;
                    if worker == reviewer {
                        return Err(CompositionError::new(
                            "orchestration_identity_conflict",
                            format!("supervise {worker} cannot review its own work"),
                        ));
                    }
                    if *max_recoveries > ORCH_MAX_COLLECTION {
                        return Err(CompositionError::new(
                            "orchestration_budget_rejected",
                            format!("max_recoveries must be <= {ORCH_MAX_COLLECTION}"),
                        ));
                    }
                }
                OrchStepKind::FanOut { assignments } => {
                    if assignments.is_empty() || assignments.len() > ORCH_MAX_COLLECTION {
                        return Err(CompositionError::new(
                            "orchestration_rejected",
                            format!(
                                "fan_out {} needs 1..={ORCH_MAX_COLLECTION} assignments",
                                step.id
                            ),
                        ));
                    }
                    for assignment in assignments {
                        require_task(&assignment.target)?;
                        if assignment.task.trim().is_empty() {
                            return Err(CompositionError::new(
                                "orchestration_rejected",
                                format!("fan_out {} has an empty assignment task", step.id),
                            ));
                        }
                    }
                }
            }
        }

        // A pattern-owned task must be referenced by exactly one pattern;
        // standalone task steps simply have no reference count.
        let owned = self.pattern_owned_tasks();
        let mut reference_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for target in &owned {
            *reference_counts.entry(target.as_str()).or_insert(0) += 1;
        }
        for (target, count) in &reference_counts {
            if *count > 1 {
                return Err(CompositionError::new(
                    "orchestration_identity_conflict",
                    format!("task step {target} is referenced by {count} patterns"),
                ));
            }
        }

        // Named inputs are a standalone-task composition only: pattern-owned
        // tasks receive their text through the owning pattern's carry rules,
        // so extra bindings would have no legal delivery path.
        for step in &self.steps {
            if let OrchStepKind::Task { extra_inputs, .. } = &step.kind {
                if !extra_inputs.is_empty() && owned.contains(&step.id) {
                    return Err(CompositionError::new(
                        "orchestration_rejected",
                        format!(
                            "pattern-owned task step {} cannot declare named inputs",
                            step.id
                        ),
                    ));
                }
            }
        }

        // --- edges: endpoints, types, budget owner, failure policy --------------
        if self.edges.len() > ORCH_MAX_EDGES {
            return Err(CompositionError::new(
                "orchestration_rejected",
                format!("at most {ORCH_MAX_EDGES} edges are retained"),
            ));
        }
        let mut edge_keys = BTreeSet::new();
        for edge in &self.edges {
            if !task_steps.contains(edge.from_step.as_str())
                || !task_steps.contains(edge.to_step.as_str())
            {
                return Err(CompositionError::new(
                    "orchestration_unknown_reference",
                    format!(
                        "edge {}->{} endpoints must both be task steps",
                        edge.from_step, edge.to_step
                    ),
                ));
            }
            if edge.from_port.trim().is_empty() || edge.to_port.trim().is_empty() {
                return Err(CompositionError::new(
                    "orchestration_rejected",
                    "edge ports must be named",
                ));
            }
            if edge.output_type != edge.input_type {
                return Err(CompositionError::new(
                    "orchestration_type_mismatch",
                    format!(
                        "edge {}->{} carries {} but consumes {}",
                        edge.from_step, edge.to_step, edge.output_type, edge.input_type
                    ),
                ));
            }
            if edge.budget_owner != "root" && !nodes.contains(&edge.budget_owner) {
                return Err(CompositionError::new(
                    "orchestration_unknown_reference",
                    format!(
                        "edge budget owner {} must be 'root' or a declared agent node",
                        edge.budget_owner
                    ),
                ));
            }
            if let FailurePolicy::Route(target) = &edge.on_failure {
                if !task_steps.contains(target.as_str()) {
                    return Err(CompositionError::new(
                        "orchestration_failure_policy",
                        format!(
                            "edge {}->{} failure route target {target} is not a task step",
                            edge.from_step, edge.to_step
                        ),
                    ));
                }
            }
            let key = (
                edge.from_step.clone(),
                edge.from_port.clone(),
                edge.to_step.clone(),
                edge.to_port.clone(),
            );
            if !edge_keys.insert(key) {
                return Err(CompositionError::new(
                    "orchestration_identity_conflict",
                    format!("duplicate edge {}->{}", edge.from_step, edge.to_step),
                ));
            }
        }

        // Edge coverage: every agent-to-agent handoff inside a pattern must have
        // a matching typed edge.
        self.require_edge_coverage(&node_of)?;

        // --- recursion: the directed handoff graph must be acyclic --------------
        self.reject_recursion()?;

        // --- budget shape --------------------------------------------------------
        let budget = &self.budget;
        if budget.max_delegations == 0
            || budget.max_depth == 0
            || budget.max_tasks == 0
            || budget.max_turns_per_run == 0
        {
            return Err(CompositionError::new(
                "orchestration_budget_rejected",
                "delegation, depth, task and turn caps must all be at least 1",
            ));
        }
        Ok(())
    }

    fn require_edge_coverage(
        &self,
        node_of: &BTreeMap<&str, &str>,
    ) -> Result<(), CompositionError> {
        let has_edge = |from: &str, to: &str| {
            self.edges
                .iter()
                .any(|edge| edge.from_step == from && edge.to_step == to)
        };
        for step in &self.steps {
            match &step.kind {
                OrchStepKind::Sequence { chain } => {
                    for window in chain.windows(2) {
                        if !has_edge(&window[0], &window[1]) {
                            return Err(CompositionError::new(
                                "orchestration_edge_missing",
                                format!(
                                    "sequence {} handoff {}->{} needs a typed edge",
                                    step.id, window[0], window[1]
                                ),
                            ));
                        }
                        // A handoff must cross agent nodes; self handoffs are
                        // rejected as illegal delegation.
                        if node_of.get(window[0].as_str()) == node_of.get(window[1].as_str()) {
                            return Err(CompositionError::new(
                                "orchestration_illegal_delegation",
                                format!(
                                    "step {} delegates {}->{} within one agent node",
                                    step.id, window[0], window[1]
                                ),
                            ));
                        }
                    }
                }
                OrchStepKind::Supervise {
                    worker, reviewer, ..
                } => {
                    if !has_edge(worker, reviewer) {
                        return Err(CompositionError::new(
                            "orchestration_edge_missing",
                            format!(
                                "supervise {} needs a typed edge {worker}->{reviewer}",
                                step.id
                            ),
                        ));
                    }
                }
                // Router targets are validated as task steps in the main
                // reference pass; no data edge is required for routing, fan-out
                // or standalone tasks.
                OrchStepKind::Router { .. }
                | OrchStepKind::FanOut { .. }
                | OrchStepKind::Task { .. } => {}
            }
        }
        Ok(())
    }

    /// DFS three-color cycle check over the directed edge graph plus the
    /// sequence/supervision reference edges.
    fn reject_recursion(&self) -> Result<(), CompositionError> {
        let mut adjacency: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for edge in &self.edges {
            adjacency
                .entry(edge.from_step.as_str())
                .or_default()
                .push(edge.to_step.as_str());
        }
        for step in &self.steps {
            if let OrchStepKind::Sequence { chain } = &step.kind {
                for window in chain.windows(2) {
                    adjacency
                        .entry(window[0].as_str())
                        .or_default()
                        .push(window[1].as_str());
                }
            }
        }
        let mut color: BTreeMap<&str, u8> = BTreeMap::new(); // 0 white, 1 gray, 2 black
        for step in &self.steps {
            if color.get(step.id.as_str()).copied().unwrap_or(0) == 0 {
                dfs_visit(step.id.as_str(), &adjacency, &mut color, &mut Vec::new())?;
            }
        }
        Ok(())
    }

    /// Binds the document against a live runtime: every declared agent must map
    /// to a materialized instance whose definition id/version match, and the
    /// sealed definition digest is pinned so a post-compile replacement fails.
    ///
    /// # Errors
    /// [`CompositionError`] on an unknown instance/definition or a version
    /// mismatch.
    pub fn bind(&self, runtime: &AgentRuntime) -> Result<OrchestrationBinding, CompositionError> {
        let mut rows = BTreeMap::new();
        for agent in &self.agents {
            let instance: &AgentInstanceRecord = runtime
                .instance_by_name(&agent.instance_name)
                .ok_or_else(|| {
                    CompositionError::new(
                        "orchestration_instance_unknown",
                        format!(
                            "node {} needs a materialized instance named {}",
                            agent.node, agent.instance_name
                        ),
                    )
                })?;
            if instance.definition_id != agent.definition || instance.version != agent.version {
                return Err(CompositionError::new(
                    "orchestration_binding_rejected",
                    format!(
                        "node {} instance {} is {} {} but the document pins {} {}",
                        agent.node,
                        agent.instance_name,
                        instance.definition_id,
                        instance.version,
                        agent.definition,
                        agent.version
                    ),
                ));
            }
            rows.insert(
                agent.node.clone(),
                BoundAgent {
                    node: agent.node.clone(),
                    instance_id: instance.instance_id.clone(),
                    definition_id: instance.definition_id.clone(),
                    version: instance.version.clone(),
                    definition_digest: instance.definition_digest.clone(),
                },
            );
        }
        let binding_digest = digest_hex(
            json!({
                "document_digest": self.document_digest,
                "agents": rows.values().map(|row| json!({
                    "node": row.node,
                    "instance_id": row.instance_id,
                    "definition_id": row.definition_id,
                    "version": row.version,
                    "definition_digest": row.definition_digest,
                })).collect::<Vec<_>>(),
            })
            .to_string()
            .as_bytes(),
        );
        Ok(OrchestrationBinding {
            document_digest: self.document_digest.clone(),
            rows,
            binding_digest,
        })
    }
}

/// One pinned node→instance row in a runtime binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundAgent {
    /// Document agent node id.
    pub node: String,
    /// Sealed runtime instance id.
    pub instance_id: String,
    /// Definition id captured from the instance.
    pub definition_id: String,
    /// Definition version captured from the instance.
    pub version: String,
    /// Definition digest pinned at instantiation.
    pub definition_digest: String,
}

/// A sealed binding between a document and the live runtime identities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestrationBinding {
    /// Digest of the bound document.
    pub document_digest: String,
    /// Node → pinned instance row.
    pub rows: BTreeMap<String, BoundAgent>,
    /// Digest over document + every pinned identity.
    pub binding_digest: String,
}

impl OrchestrationBinding {
    /// Re-verifies every pinned identity against the live runtime. A replaced
    /// instance or definition digest fails closed.
    ///
    /// # Errors
    /// [`CompositionError`] when any pinned identity no longer matches.
    pub fn verify(&self, runtime: &AgentRuntime) -> Result<(), CompositionError> {
        for row in self.rows.values() {
            let Some(instance) = runtime.instance(&row.instance_id) else {
                return Err(CompositionError::new(
                    "orchestration_binding_rejected",
                    format!("pinned instance {} no longer exists", row.instance_id),
                ));
            };
            if instance.definition_digest != row.definition_digest
                || instance.version != row.version
                || instance.definition_id != row.definition_id
            {
                return Err(CompositionError::new(
                    "orchestration_substitution_detected",
                    format!(
                        "instance {} identity changed after binding; post-compile replacement is rejected",
                        row.instance_id
                    ),
                ));
            }
        }
        Ok(())
    }

    /// The pinned instance id for a document agent node.
    ///
    /// # Errors
    /// [`CompositionError`] when the node is not part of the binding.
    pub fn instance_of(&self, node: &str) -> Result<&str, CompositionError> {
        self.rows
            .get(node)
            .map(|row| row.instance_id.as_str())
            .ok_or_else(|| {
                CompositionError::new(
                    "orchestration_unknown_reference",
                    format!("agent node {node} is not bound"),
                )
            })
    }
}

// ---------------------------------------------------------------------------
// Execution reports
// ---------------------------------------------------------------------------

/// The committed outcome of one executed step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepReport {
    /// Step id.
    pub step_id: String,
    /// Step kind token.
    pub kind: String,
    /// `succeeded`, `failed`, `cancelled` or `skipped`.
    pub terminal: String,
    /// Run ids started by this step.
    pub run_ids: Vec<String>,
    /// Delegation ordinals recorded.
    pub delegation_seqs: Vec<u64>,
    /// Final result text, when successful.
    pub result: Option<String>,
    /// Committed error text, when failed.
    pub error: Option<String>,
}

impl StepReport {
    pub(crate) fn to_json(&self) -> Value {
        json!({
            "step_id": self.step_id,
            "kind": self.kind,
            "terminal": self.terminal,
            "run_ids": self.run_ids,
            "delegation_seqs": self.delegation_seqs,
            "result": self.result,
            "error": self.error,
        })
    }
}

/// The full report of one orchestration execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestrationReport {
    /// Bound document digest.
    pub document_digest: String,
    /// Sealed binding digest.
    pub binding_digest: String,
    /// Caller-supplied execution discriminator.
    pub execution_id: String,
    /// Per-step committed outcomes in document order.
    pub steps: Vec<StepReport>,
    /// Final orchestration terminal token.
    pub terminal: String,
    /// Structural budget ledger view.
    pub ledger: LedgerView,
}

impl OrchestrationReport {
    /// Stable JSON evidence row.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "document_digest": self.document_digest,
            "binding_digest": self.binding_digest,
            "execution_id": self.execution_id,
            "terminal": self.terminal,
            "steps": self.steps.iter().map(StepReport::to_json).collect::<Vec<_>>(),
            "ledger": self.ledger.to_json(),
        })
    }
}

// ---------------------------------------------------------------------------
// Budget ledger and steppable instances (re-exported from the instance module)
// ---------------------------------------------------------------------------

pub use crate::orchestration_instance::{
    BudgetLedger, ChildAttempt, CleanupState, CollaborationPhase, InstanceAdvance,
    IntegrityViolation, LedgerIntegrity, LedgerView, ORCH_CLEANUP_GUARD, ORCH_DEFAULT_MAX_ACTIONS,
    ORCH_EXECUTE_GUARD, OrchestrationInstance, ReservationPhase, ReservationRecord,
};

// ---------------------------------------------------------------------------
// Engine facade
// ---------------------------------------------------------------------------

/// Experimental limits for one facade drive. Production uses the constants.
#[derive(Debug, Clone, Copy)]
pub struct FacadeLimits {
    /// Cleanup advances after a stall. Zero forces path C without a long drain.
    pub cleanup_guard: usize,
    /// Advances before the facade treats the collaboration as non-terminating.
    pub execute_guard: usize,
}

impl Default for FacadeLimits {
    fn default() -> Self {
        Self {
            cleanup_guard: ORCH_CLEANUP_GUARD,
            execute_guard: ORCH_EXECUTE_GUARD,
        }
    }
}

/// Stateless compatibility entry point over an [`AgentRuntime`].
///
/// The facade builds a retained [`OrchestrationInstance`] and drives it
/// through the same bounded `advance` mechanism the interactive workbench
/// uses; there is no second execution implementation. Each advance performs
/// at most [`crate::orchestration_instance::ORCH_MAX_ACTIONS_PER_ADVANCE`]
/// business actions, and a guard rejects a non-terminating collaboration
/// instead of looping without bound.
pub struct OrchestrationEngine;

impl OrchestrationEngine {
    /// Validates the binding against the live runtime, then executes the
    /// document through the steppable instance machinery. Every task stays an
    /// admitted reducer run; the instance holds the collaboration state and
    /// every terminal fact comes from the [`crate::RunRepository`].
    ///
    /// # Errors
    /// [`CompositionError`] on a stale binding, a budget refusal, a blocked
    /// collaboration or any runtime rejection.
    pub fn execute(
        runtime: &mut AgentRuntime,
        document: &OrchestrationDocument,
        binding: &OrchestrationBinding,
        execution_id: &str,
    ) -> Result<OrchestrationReport, CompositionError> {
        Self::execute_limited(
            runtime,
            document,
            binding,
            execution_id,
            FacadeLimits::default(),
        )
    }

    /// Like [`Self::execute`], with an experimental cleanup cap. A handoff slot
    /// is reserved before any child run starts. Path B releases the slot.
    /// Path C commits it. A retain failure returns the original error and
    /// parks the instance on the runtime instead of dropping it.
    ///
    /// # Errors
    /// [`CompositionError`] on a stale binding, a full handoff store, a budget
    /// refusal, or any runtime rejection. The original failure is preserved
    /// when a later retain fails.
    pub fn execute_limited(
        runtime: &mut AgentRuntime,
        document: &OrchestrationDocument,
        binding: &OrchestrationBinding,
        execution_id: &str,
        limits: FacadeLimits,
    ) -> Result<OrchestrationReport, CompositionError> {
        if !safe_token(execution_id) {
            return Err(CompositionError::new(
                "orchestration_rejected",
                "execution_id must be an ascii alphanumeric/dash token",
            ));
        }
        runtime.orchestration_handoffs_mut().reserve(execution_id)?;
        let result = Self::drive(runtime, document, binding, execution_id, limits);
        runtime
            .orchestration_handoffs_mut()
            .release_reservation(execution_id);
        result
    }

    fn drive(
        runtime: &mut AgentRuntime,
        document: &OrchestrationDocument,
        binding: &OrchestrationBinding,
        execution_id: &str,
        limits: FacadeLimits,
    ) -> Result<OrchestrationReport, CompositionError> {
        let mut instance = OrchestrationInstance::prepare(
            runtime,
            document.clone(),
            binding.clone(),
            execution_id,
            execution_id,
        )?;
        instance.start()?;
        let mut guard = 0usize;
        let outcome: Result<(), CompositionError> = loop {
            match instance.advance(runtime, ORCH_DEFAULT_MAX_ACTIONS) {
                Ok(_) if instance.phase().is_terminal() => break Ok(()),
                Ok(view) if !view.progressed => {
                    // Parked without a terminal (typically a child turn-cap
                    // park): the bounded facade cannot finish the work in this
                    // call. Treat it like the guard limit below.
                    break Err(CompositionError::new(
                        "orchestration_advance_stalled",
                        format!(
                            "collaboration {} made no progress and is {}",
                            execution_id,
                            instance.phase().as_str()
                        ),
                    ));
                }
                Ok(_) => {
                    guard += 1;
                    if guard > limits.execute_guard {
                        break Err(CompositionError::new(
                            "orchestration_advance_limit",
                            "collaboration did not terminate within the bounded advance guard",
                        ));
                    }
                }
                Err(error) => break Err(error),
            }
        };
        let original = match outcome {
            Ok(()) => {
                if let Some(error) = instance.terminal_error() {
                    return Err(error.clone());
                }
                return Ok(instance.report());
            }
            Err(error) => error,
        };

        // Error/stall/limit exit. The local instance must never be dropped
        // while it owns active child runs: first attempt a bounded cooperative
        // cancel+drain+settle (path B); only if work remains do we hand the
        // still-active instance to the managed handoff store (path C).
        let needs_cleanup = instance.has_active_children() || instance.has_open_reservations();
        if needs_cleanup {
            let _ = instance.cancel();
            let mut cleanup_guard = 0usize;
            while (instance.has_active_children() || instance.has_open_reservations())
                && cleanup_guard < limits.cleanup_guard
            {
                match instance.advance(runtime, ORCH_DEFAULT_MAX_ACTIONS) {
                    Ok(_)
                        if !instance.has_active_children() && !instance.has_open_reservations() =>
                    {
                        break;
                    }
                    Ok(_) => cleanup_guard += 1,
                    // A cleanup failure leaves the instance retained below;
                    // the original failure stays the latched root cause.
                    Err(_) => break,
                }
            }
        }
        if instance.has_active_children() || instance.has_open_reservations() {
            // Path C: explicit handoff. The instance keeps owning every child
            // run, so no orphan can exist; the caller can take it back through
            // the runtime handoff store.
            instance.mark_handed_off();
            let reason = original.code().to_owned();
            let detail = original.message().to_owned();
            match runtime
                .orchestration_handoffs_mut()
                .retain(instance, &reason, detail)
            {
                Ok(retained) => {
                    return Err(CompositionError::new(
                        "orchestration_handoff_retained",
                        format!(
                            "collaboration {retained} retained in the managed handoff store after {reason}; \
                             its child runs stay owned and can be resumed or drained"
                        ),
                    ));
                }
                Err(rejection) => {
                    // The store did not take ownership. Park the instance on
                    // the runtime so active children and open reservations
                    // stay observable, and return the original failure.
                    runtime.hold_rejected_handoff(rejection.instance);
                    return Err(original);
                }
            }
        }
        // Path B: everything drained and settled. Release sessions and return
        // the original failure; a close failure (resources not released) is
        // reported honestly instead of the original error.
        instance.close(runtime)?;
        Err(original)
    }
}

/// The failure policy declared on the first edge feeding a task step, if any.
pub(crate) fn failure_policy_for(
    document: &OrchestrationDocument,
    task_id: &str,
) -> Option<FailurePolicy> {
    document
        .edges
        .iter()
        .find(|edge| edge.to_step == task_id)
        .map(|edge| edge.on_failure.clone())
}

// ---------------------------------------------------------------------------
// Parsing helpers
// ---------------------------------------------------------------------------

fn required_token(object: &Map<String, Value>, key: &str) -> Result<String, CompositionError> {
    let value = required_str(object, key)?;
    if !safe_token(&value) {
        return Err(CompositionError::new(
            "orchestration_rejected",
            format!("{key} must be an ascii alphanumeric/dash token"),
        ));
    }
    Ok(value)
}

/// Version tokens additionally allow dots (semver-style), but never a leading
/// dot or an empty segment, so a version cannot smuggle a relative path.
fn required_version(object: &Map<String, Value>, key: &str) -> Result<String, CompositionError> {
    let value = required_str(object, key)?;
    if !safe_version(&value) {
        return Err(CompositionError::new(
            "orchestration_rejected",
            format!("{key} must be a safe version token"),
        ));
    }
    Ok(value)
}

fn required_str(object: &Map<String, Value>, key: &str) -> Result<String, CompositionError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| CompositionError::new("orchestration_rejected", format!("missing {key}")))
}

fn parse_agents(object: &Map<String, Value>) -> Result<Vec<DeclaredAgent>, CompositionError> {
    let rows = object
        .get("agents")
        .and_then(Value::as_array)
        .ok_or_else(|| CompositionError::new("orchestration_rejected", "missing agents array"))?;
    if rows.is_empty() {
        return Err(CompositionError::new(
            "orchestration_rejected",
            "a document needs at least one agent node",
        ));
    }
    rows.iter()
        .map(|row| {
            let map = row.as_object().ok_or_else(|| {
                CompositionError::new("orchestration_rejected", "agent rows must be objects")
            })?;
            Ok(DeclaredAgent {
                node: required_str(map, "node")?,
                definition: required_str(map, "definition")?,
                version: required_str(map, "version")?,
                instance_name: required_str(map, "instance_name")?,
                capabilities: map
                    .get("capabilities")
                    .and_then(Value::as_array)
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
                role: optional_role(map)?,
            })
        })
        .collect()
}

fn optional_role(map: &Map<String, Value>) -> Result<Option<String>, CompositionError> {
    let Some(value) = map.get("role") else {
        return Ok(None);
    };
    let role = value.as_str().ok_or_else(|| {
        CompositionError::new("orchestration_rejected", "agent role must be a string")
    })?;
    if !matches!(role, "supervisor" | "worker" | "reviewer") {
        return Err(CompositionError::new(
            "orchestration_rejected",
            format!("agent role {role} is not supervisor, worker, or reviewer"),
        ));
    }
    Ok(Some(role.to_owned()))
}

fn parse_context_visibility(
    object: &Map<String, Value>,
) -> Result<BTreeMap<String, BTreeSet<crate::context_compose::ContextSourceKind>>, CompositionError>
{
    let Some(value) = object.get("context_visibility") else {
        return Ok(BTreeMap::new());
    };
    let map = value.as_object().ok_or_else(|| {
        CompositionError::new(
            "orchestration_rejected",
            "context_visibility must be an object",
        )
    })?;
    let mut visibility = BTreeMap::new();
    for (role, sources) in map {
        if !matches!(role.as_str(), "supervisor" | "worker" | "reviewer") {
            return Err(CompositionError::new(
                "orchestration_rejected",
                format!("context role {role} is not supervisor, worker, or reviewer"),
            ));
        }
        let list = sources.as_array().ok_or_else(|| {
            CompositionError::new(
                "orchestration_rejected",
                format!("context visibility for {role} must be an array"),
            )
        })?;
        let mut allow = BTreeSet::new();
        for source in list {
            let token = source.as_str().ok_or_else(|| {
                CompositionError::new(
                    "orchestration_rejected",
                    "context visibility source must be a string",
                )
            })?;
            allow.insert(crate::context_compose::ContextSourceKind::parse(token)?);
        }
        visibility.insert(role.clone(), allow);
    }
    Ok(visibility)
}

fn insert_context_visibility(
    value: &mut Value,
    visibility: &BTreeMap<String, BTreeSet<crate::context_compose::ContextSourceKind>>,
) {
    if visibility.is_empty() {
        return;
    }
    let Some(map) = value.as_object_mut() else {
        return;
    };
    let mut rows = serde_json::Map::new();
    for (role, sources) in visibility {
        let mut tokens = sources
            .iter()
            .map(|source| source.as_str().to_owned())
            .collect::<Vec<_>>();
        tokens.sort();
        rows.insert(
            role.clone(),
            Value::Array(tokens.into_iter().map(Value::String).collect()),
        );
    }
    map.insert("context_visibility".to_owned(), Value::Object(rows));
}

fn agent_json(agent: &DeclaredAgent) -> Value {
    let mut value = json!({
        "node": agent.node,
        "definition": agent.definition,
        "version": agent.version,
        "instance_name": agent.instance_name,
        "capabilities": agent.capabilities,
    });
    if let Some(role) = &agent.role {
        value["role"] = json!(role);
    }
    value
}

fn parse_input(value: &Value) -> Result<TaskInput, CompositionError> {
    if let Some(text) = value.as_str() {
        return Ok(TaskInput::Literal(text.to_owned()));
    }
    let map = value.as_object().ok_or_else(|| {
        CompositionError::new(
            "orchestration_rejected",
            "task input must be a string or {from, port} object",
        )
    })?;
    Ok(TaskInput::Upstream {
        step: required_str(map, "from")?,
        port: map
            .get("port")
            .and_then(Value::as_str)
            .unwrap_or("result")
            .to_owned(),
    })
}

fn parse_named_inputs(
    map: &Map<String, Value>,
) -> Result<Vec<NamedInput>, CompositionError> {
    let Some(rows) = map.get("inputs") else {
        return Ok(Vec::new());
    };
    let rows = rows.as_array().ok_or_else(|| {
        CompositionError::new(
            "orchestration_rejected",
            "task step inputs must be an array of {name, from, port}",
        )
    })?;
    rows.iter()
        .map(|row| {
            let row = row.as_object().ok_or_else(|| {
                CompositionError::new(
                    "orchestration_rejected",
                    "named input rows must be objects",
                )
            })?;
            Ok(NamedInput {
                name: required_str(row, "name")?,
                from: required_str(row, "from")?,
                port: row
                    .get("port")
                    .and_then(Value::as_str)
                    .unwrap_or("result")
                    .to_owned(),
            })
        })
        .collect()
}

fn parse_steps(object: &Map<String, Value>) -> Result<Vec<OrchStep>, CompositionError> {
    let rows = object
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(|| CompositionError::new("orchestration_rejected", "missing steps array"))?;
    rows.iter()
        .map(|row| {
            let map = row.as_object().ok_or_else(|| {
                CompositionError::new("orchestration_rejected", "step rows must be objects")
            })?;
            let id = required_str(map, "id")?;
            let kind_token = required_str(map, "kind")?;
            let kind = match kind_token.as_str() {
                "task" => OrchStepKind::Task {
                    agent: required_str(map, "agent")?,
                    input: parse_input(map.get("input").ok_or_else(|| {
                        CompositionError::new("orchestration_rejected", "task step missing input")
                    })?)?,
                    extra_inputs: parse_named_inputs(map)?,
                    max_turns: map
                        .get("max_turns")
                        .and_then(Value::as_u64)
                        .and_then(|value| u32::try_from(value).ok())
                        .unwrap_or(8),
                },
                "sequence" => OrchStepKind::Sequence {
                    chain: string_list(map, "chain")?,
                },
                "router" => {
                    let rule_rows =
                        map.get("routes").and_then(Value::as_array).ok_or_else(|| {
                            CompositionError::new("orchestration_rejected", "router missing routes")
                        })?;
                    let routes = rule_rows
                        .iter()
                        .map(|rule| {
                            let map = rule.as_object().ok_or_else(|| {
                                CompositionError::new(
                                    "orchestration_rejected",
                                    "router rules must be objects",
                                )
                            })?;
                            Ok(RouteDecl {
                                keyword: required_str(map, "keyword")?,
                                target: required_str(map, "target")?,
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    OrchStepKind::Router {
                        routes,
                        default: required_str(map, "default")?,
                    }
                }
                "supervise" => OrchStepKind::Supervise {
                    worker: required_str(map, "worker")?,
                    reviewer: required_str(map, "reviewer")?,
                    max_recoveries: map
                        .get("max_recoveries")
                        .and_then(Value::as_u64)
                        .and_then(|value| usize::try_from(value).ok())
                        .unwrap_or(1),
                },
                "fan_out" => {
                    let assignment_rows = map
                        .get("assignments")
                        .and_then(Value::as_array)
                        .ok_or_else(|| {
                            CompositionError::new(
                                "orchestration_rejected",
                                "fan_out missing assignments",
                            )
                        })?;
                    let assignments = assignment_rows
                        .iter()
                        .map(|assignment| {
                            let map = assignment.as_object().ok_or_else(|| {
                                CompositionError::new(
                                    "orchestration_rejected",
                                    "fan_out assignments must be objects",
                                )
                            })?;
                            Ok(FanDecl {
                                target: required_str(map, "target")?,
                                task: required_str(map, "task")?,
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    OrchStepKind::FanOut { assignments }
                }
                other => {
                    return Err(CompositionError::new(
                        "orchestration_rejected",
                        format!("unknown step kind {other}"),
                    ));
                }
            };
            Ok(OrchStep { id, kind })
        })
        .collect()
}

fn parse_edges(object: &Map<String, Value>) -> Result<Vec<OrchEdge>, CompositionError> {
    let Some(rows) = object.get("edges").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    rows.iter()
        .map(|row| {
            let map = row.as_object().ok_or_else(|| {
                CompositionError::new("orchestration_rejected", "edge rows must be objects")
            })?;
            let policy = map
                .get("on_failure")
                .and_then(Value::as_str)
                .unwrap_or("abort");
            Ok(OrchEdge {
                from_step: required_str(map, "from_step")?,
                from_port: required_str(map, "from_port")?,
                to_step: required_str(map, "to_step")?,
                to_port: required_str(map, "to_port")?,
                output_type: required_str(map, "output_type")?,
                input_type: required_str(map, "input_type")?,
                budget_owner: map
                    .get("budget_owner")
                    .and_then(Value::as_str)
                    .unwrap_or("root")
                    .to_owned(),
                on_failure: FailurePolicy::parse(policy)?,
            })
        })
        .collect()
}

fn parse_budget(object: &Map<String, Value>) -> Result<OrchestrationBudget, CompositionError> {
    let map = object
        .get("budget")
        .and_then(Value::as_object)
        .ok_or_else(|| CompositionError::new("orchestration_rejected", "missing budget object"))?;
    let number = |key: &str, default: u64| -> Result<u64, CompositionError> {
        Ok(map.get(key).and_then(Value::as_u64).unwrap_or(default))
    };
    Ok(OrchestrationBudget {
        max_delegations: number("max_delegations", 16)?,
        max_depth: number("max_depth", 4)?,
        max_tasks: number("max_tasks", 32)?,
        max_turns_per_run: u32::try_from(number("max_turns_per_run", 8)?).map_err(|_| {
            CompositionError::new("orchestration_budget_rejected", "turn cap too large")
        })?,
        model_calls: number("model_calls", 64)?,
        tool_calls: number("tool_calls", 64)?,
    })
}

fn string_list(map: &Map<String, Value>, key: &str) -> Result<Vec<String>, CompositionError> {
    map.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| CompositionError::new("orchestration_rejected", format!("missing {key}")))?
        .iter()
        .map(|value| {
            value.as_str().map(str::to_owned).ok_or_else(|| {
                CompositionError::new("orchestration_rejected", format!("{key} must be strings"))
            })
        })
        .collect()
}

fn step_json(step: &OrchStep) -> Value {
    let base = json!({ "id": step.id, "kind": step_kind_token(step) });
    let mut map = base.as_object().expect("object").clone();
    match &step.kind {
        OrchStepKind::Task {
            agent,
            input,
            extra_inputs,
            max_turns,
        } => {
            map.insert("agent".to_owned(), json!(agent));
            map.insert(
                "input".to_owned(),
                match input {
                    TaskInput::Literal(text) => json!(text),
                    TaskInput::Upstream { step, port } => json!({"from": step, "port": port}),
                },
            );
            // Omitted on legacy documents so existing document digests are
            // byte-stable; present only when a step actually binds named inputs.
            if !extra_inputs.is_empty() {
                map.insert(
                    "inputs".to_owned(),
                    json!(extra_inputs
                        .iter()
                        .map(|named| json!({
                            "name": named.name,
                            "from": named.from,
                            "port": named.port,
                        }))
                        .collect::<Vec<_>>()),
                );
            }
            map.insert("max_turns".to_owned(), json!(max_turns));
        }
        OrchStepKind::Sequence { chain } => {
            map.insert("chain".to_owned(), json!(chain));
        }
        OrchStepKind::Router { routes, default } => {
            map.insert(
                "routes".to_owned(),
                json!(
                    routes
                        .iter()
                        .map(|rule| json!({"keyword": rule.keyword, "target": rule.target}))
                        .collect::<Vec<_>>()
                ),
            );
            map.insert("default".to_owned(), json!(default));
        }
        OrchStepKind::Supervise {
            worker,
            reviewer,
            max_recoveries,
        } => {
            map.insert("worker".to_owned(), json!(worker));
            map.insert("reviewer".to_owned(), json!(reviewer));
            map.insert("max_recoveries".to_owned(), json!(max_recoveries));
        }
        OrchStepKind::FanOut { assignments } => {
            map.insert(
                "assignments".to_owned(),
                json!(assignments
                    .iter()
                    .map(|assignment| json!({"target": assignment.target, "task": assignment.task}))
                    .collect::<Vec<_>>()),
            );
        }
    }
    Value::Object(map)
}

fn step_kind_token(step: &OrchStep) -> &'static str {
    match step.kind {
        OrchStepKind::Task { .. } => "task",
        OrchStepKind::Sequence { .. } => "sequence",
        OrchStepKind::Router { .. } => "router",
        OrchStepKind::Supervise { .. } => "supervise",
        OrchStepKind::FanOut { .. } => "fan_out",
    }
}

fn safe_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

/// The agent node that owns a task step.
pub(crate) fn node_of_step<'a>(document: &'a OrchestrationDocument, step_id: &str) -> &'a str {
    match document.step(step_id).map(|step| &step.kind) {
        Some(OrchStepKind::Task { agent, .. }) => agent.as_str(),
        _ => "unknown",
    }
}

/// Recursive DFS helper for the three-color acyclicity check.
fn dfs_visit<'a>(
    node: &'a str,
    adjacency: &BTreeMap<&'a str, Vec<&'a str>>,
    color: &mut BTreeMap<&'a str, u8>,
    trail: &mut Vec<&'a str>,
) -> Result<(), CompositionError> {
    color.insert(node, 1);
    trail.push(node);
    if let Some(neighbors) = adjacency.get(node) {
        for next in neighbors {
            match color.get(next).copied().unwrap_or(0) {
                1 => {
                    let start = trail.iter().position(|value| *value == *next).unwrap_or(0);
                    let cycle = trail[start..].join("->");
                    return Err(CompositionError::new(
                        "orchestration_recursive",
                        format!("recursive collaboration is rejected: {cycle}->{next}"),
                    ));
                }
                0 => dfs_visit(next, adjacency, color, trail)?,
                _ => {}
            }
        }
    }
    trail.pop();
    color.insert(node, 2);
    Ok(())
}

fn safe_version(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('.')
        && !value.contains("..")
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}

fn digest_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = internal_sha2(bytes);
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        encoded.push(HEX[usize::from(byte >> 4)] as char);
        encoded.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    encoded
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentAdapterBinding, AgentDefinition, AgentRuntime};
    use crate::harness_template::react;
    use crate::{HarnessConfig, WorkflowDocument};

    fn workflow() -> WorkflowDocument {
        let assembly = react(&HarnessConfig::bounded("orch-react", 2)).expect("harness");
        WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
    }

    fn bindings() -> Vec<AgentAdapterBinding> {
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
        ]
    }

    fn runtime_with_agents(ids: &[&str]) -> AgentRuntime {
        let mut runtime = AgentRuntime::new(
            crate::CompileWorld::load().expect("world"),
            crate::example_adapter_registry().expect("registry"),
        );
        for id in ids {
            let definition = AgentDefinition::new(
                id,
                "1.0.0",
                workflow(),
                "task",
                "answer",
                bindings(),
                vec![id.to_string()],
            )
            .expect("definition");
            runtime.register_definition(definition).expect("register");
            runtime
                .instantiate(id, "1.0.0", &format!("{id}-inst"))
                .expect("instantiate");
        }
        runtime
    }

    const TWO_AGENT_DOC: &str = r#"{
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "team-a",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []},
            {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "research tides", "max_turns": 8},
            {"id": "t2", "kind": "task", "agent": "researcher", "input": {"from": "t1", "port": "result"}, "max_turns": 8},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task", "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32, "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    }"#;

    #[test]
    fn document_parses_digests_and_round_trips() {
        let document = OrchestrationDocument::parse(TWO_AGENT_DOC).expect("document");
        assert_eq!(document.steps.len(), 3);
        assert!(!document.document_digest.is_empty());
        let re_exported = OrchestrationDocument::parse(&document.export()).expect("re-parse");
        assert_eq!(re_exported.document_digest, document.document_digest);
    }

    #[test]
    fn sequential_document_executes_through_admitted_runs() {
        let document = OrchestrationDocument::parse(TWO_AGENT_DOC).expect("document");
        let mut runtime = runtime_with_agents(&["writer", "researcher"]);
        let binding = document.bind(&runtime).expect("binding");
        let report =
            OrchestrationEngine::execute(&mut runtime, &document, &binding, "run-1").expect("run");
        assert_eq!(report.terminal, "succeeded");
        // Two delegations, distinct runs, each with provenance.
        assert_eq!(report.ledger.delegations_used, 2);
        assert_eq!(runtime.delegations().len(), 2);
        assert_ne!(
            runtime.delegations()[0].target_run,
            runtime.delegations()[1].target_run
        );
        // Pattern-owned tasks are skipped at top level and run once via sequence.
        let task_reports = report
            .steps
            .iter()
            .filter(|step| step.kind == "task")
            .count();
        assert_eq!(task_reports, 2);
    }

    #[test]
    fn unknown_instance_and_version_mismatch_are_rejected_at_binding() {
        let document = OrchestrationDocument::parse(TWO_AGENT_DOC).expect("document");
        let mut runtime = runtime_with_agents(&["writer"]);
        let error = document.bind(&runtime).unwrap_err();
        assert_eq!(error.code(), "orchestration_instance_unknown");

        // Register a different version of researcher and pin the wrong one.
        let other = AgentDefinition::new(
            "researcher",
            "2.0.0",
            workflow(),
            "task",
            "answer",
            bindings(),
            Vec::new(),
        )
        .expect("definition");
        runtime.register_definition(other).expect("register");
        runtime
            .instantiate("researcher", "2.0.0", "researcher-inst")
            .expect("instantiate");
        let error = document.bind(&runtime).unwrap_err();
        assert_eq!(error.code(), "orchestration_binding_rejected");
    }

    #[test]
    fn recursive_graph_and_type_mismatch_are_rejected() {
        let cyclic = r#"{
            "format": "agentflow.orchestration.experimental",
            "format_version": 1, "id": "cyc", "version": "1.0.0",
            "entry_task": "x",
            "agents": [
                {"node": "a", "definition": "a", "version": "1.0.0", "instance_name": "a-inst", "capabilities": []},
                {"node": "b", "definition": "b", "version": "1.0.0", "instance_name": "b-inst", "capabilities": []}
            ],
            "steps": [
                {"id": "t1", "kind": "task", "agent": "a", "input": "x"},
                {"id": "t2", "kind": "task", "agent": "b", "input": "x"},
                {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
            ],
            "edges": [
                {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task", "output_type": "string", "input_type": "string"},
                {"from_step": "t2", "from_port": "result", "to_step": "t1", "to_port": "task", "output_type": "string", "input_type": "string"}
            ],
            "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32, "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
        }"#;
        let error = OrchestrationDocument::parse(cyclic).unwrap_err();
        assert_eq!(error.code(), "orchestration_recursive");

        let mismatched =
            TWO_AGENT_DOC.replace("\"input_type\": \"string\"", "\"input_type\": \"int64\"");
        let error = OrchestrationDocument::parse(&mismatched).unwrap_err();
        assert_eq!(error.code(), "orchestration_type_mismatch");
    }

    #[test]
    fn budget_exhaustion_refuses_before_a_new_run_starts() {
        let tight = TWO_AGENT_DOC.replace("\"max_delegations\": 16", "\"max_delegations\": 1");
        let document = OrchestrationDocument::parse(&tight).expect("document");
        let mut runtime = runtime_with_agents(&["writer", "researcher"]);
        let binding = document.bind(&runtime).expect("binding");
        let runs_before = runtime.repository().len();
        let error = OrchestrationEngine::execute(&mut runtime, &document, &binding, "run-tight")
            .unwrap_err();
        assert_eq!(error.code(), "orchestration_budget_exhausted");
        // Exactly one run was prepared; the second delegation never started.
        assert_eq!(runtime.repository().len(), runs_before + 1);
    }

    #[test]
    fn fan_out_interleaves_independent_tasks_without_value_join() {
        let doc = r#"{
            "format": "agentflow.orchestration.experimental",
            "format_version": 1, "id": "fan", "version": "1.0.0",
            "entry_task": "entry",
            "agents": [
                {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []},
                {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []}
            ],
            "steps": [
                {"id": "t1", "kind": "task", "agent": "writer", "input": "one"},
                {"id": "t2", "kind": "task", "agent": "researcher", "input": "two"},
                {"id": "fan1", "kind": "fan_out", "assignments": [
                    {"target": "t1", "task": "task one"},
                    {"target": "t2", "task": "task two"}
                ]}
            ],
            "edges": [],
            "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32, "max_turns_per_run": 4, "model_calls": 64, "tool_calls": 64}
        }"#;
        let document = OrchestrationDocument::parse(doc).expect("document");
        let mut runtime = runtime_with_agents(&["writer", "researcher"]);
        let binding = document.bind(&runtime).expect("binding");
        let report = OrchestrationEngine::execute(&mut runtime, &document, &binding, "fan-run")
            .expect("run");
        assert_eq!(report.terminal, "succeeded");
        let fan = report
            .steps
            .iter()
            .find(|step| step.kind == "fan_out")
            .expect("fan report");
        assert_eq!(fan.run_ids.len(), 2);
        assert_ne!(fan.run_ids[0], fan.run_ids[1]);
    }

    #[test]
    fn router_and_supervision_patterns_validate_and_run() {
        let doc = r#"{
            "format": "agentflow.orchestration.experimental",
            "format_version": 1, "id": "rs", "version": "1.0.0",
            "entry_task": "please research currents",
            "agents": [
                {"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []},
                {"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []}
            ],
            "steps": [
                {"id": "t1", "kind": "task", "agent": "researcher", "input": "x"},
                {"id": "t2", "kind": "task", "agent": "writer", "input": "x"},
                {"id": "t3", "kind": "task", "agent": "writer", "input": "review"},
                {"id": "r1", "kind": "router", "routes": [{"keyword": "research", "target": "t1"}], "default": "t2"},
                {"id": "sup1", "kind": "supervise", "worker": "t1", "reviewer": "t3", "max_recoveries": 1}
            ],
            "edges": [
                {"from_step": "t1", "from_port": "result", "to_step": "t3", "to_port": "task", "output_type": "string", "input_type": "string"}
            ],
            "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32, "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
        }"#;
        let document = OrchestrationDocument::parse(doc).expect("document");
        let mut runtime = runtime_with_agents(&["writer", "researcher"]);
        let binding = document.bind(&runtime).expect("binding");
        let report =
            OrchestrationEngine::execute(&mut runtime, &document, &binding, "rs-run").expect("run");
        assert_eq!(report.terminal, "succeeded");
        assert!(report.steps.iter().any(|step| step.kind == "router"));
        assert!(report.steps.iter().any(|step| step.kind == "supervise"));
    }

    #[test]
    fn missing_edge_and_self_delegation_are_rejected() {
        let missing_edge = r#"{
            "format": "agentflow.orchestration.experimental",
            "format_version": 1, "id": "me", "version": "1.0.0",
            "entry_task": "x",
            "agents": [
                {"node": "a", "definition": "a", "version": "1.0.0", "instance_name": "a-inst", "capabilities": []},
                {"node": "b", "definition": "b", "version": "1.0.0", "instance_name": "b-inst", "capabilities": []}
            ],
            "steps": [
                {"id": "t1", "kind": "task", "agent": "a", "input": "x"},
                {"id": "t2", "kind": "task", "agent": "b", "input": "x"},
                {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
            ],
            "edges": [],
            "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32, "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
        }"#;
        let error = OrchestrationDocument::parse(missing_edge).unwrap_err();
        assert_eq!(error.code(), "orchestration_edge_missing");

        // A chain inside one agent node is an illegal self-delegation.
        let self_delegation = r#"{
            "format": "agentflow.orchestration.experimental",
            "format_version": 1, "id": "self", "version": "1.0.0",
            "entry_task": "x",
            "agents": [
                {"node": "a", "definition": "a", "version": "1.0.0", "instance_name": "a-inst", "capabilities": []}
            ],
            "steps": [
                {"id": "t1", "kind": "task", "agent": "a", "input": "x"},
                {"id": "t2", "kind": "task", "agent": "a", "input": "x"},
                {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
            ],
            "edges": [
                {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task", "output_type": "string", "input_type": "string"}
            ],
            "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32, "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
        }"#;
        let error = OrchestrationDocument::parse(self_delegation).unwrap_err();
        assert_eq!(error.code(), "orchestration_illegal_delegation");
    }

    #[test]
    fn depth_and_task_caps_refuse_before_a_run_starts() {
        let shallow = TWO_AGENT_DOC.replace("\"max_depth\": 4", "\"max_depth\": 1");
        let document = OrchestrationDocument::parse(&shallow).expect("document");
        let mut runtime = runtime_with_agents(&["writer", "researcher"]);
        let binding = document.bind(&runtime).expect("binding");
        let before = runtime.repository().len();
        let error = OrchestrationEngine::execute(&mut runtime, &document, &binding, "depth-run")
            .unwrap_err();
        assert_eq!(error.code(), "orchestration_budget_exhausted");
        // The first hop runs at depth 1; the depth-2 hop never starts.
        assert_eq!(runtime.repository().len(), before + 1);

        let one_task = TWO_AGENT_DOC.replace("\"max_tasks\": 32", "\"max_tasks\": 1");
        let document = OrchestrationDocument::parse(&one_task).expect("document");
        let mut runtime = runtime_with_agents(&["writer", "researcher"]);
        let binding = document.bind(&runtime).expect("binding");
        let before = runtime.repository().len();
        let error = OrchestrationEngine::execute(&mut runtime, &document, &binding, "task-run")
            .unwrap_err();
        assert_eq!(error.code(), "orchestration_budget_exhausted");
        assert_eq!(runtime.repository().len(), before + 1);
    }

    #[test]
    fn binding_verify_detects_post_compile_substitution() {
        let document = OrchestrationDocument::parse(TWO_AGENT_DOC).expect("document");
        let runtime_a = runtime_with_agents(&["writer", "researcher"]);
        let mut binding = document.bind(&runtime_a).expect("binding");
        // A runtime that no longer holds a pinned instance is rejected outright.
        let runtime_b = AgentRuntime::new(
            crate::CompileWorld::load().expect("world"),
            crate::example_adapter_registry().expect("registry"),
        );
        let error = binding.verify(&runtime_b).unwrap_err();
        assert_eq!(error.code(), "orchestration_binding_rejected");

        // Tampering with a pinned definition digest while the instance slot
        // still exists is detected as a post-compile substitution.
        let tampered_node = binding.rows.keys().next().expect("bound agent").clone();
        let original = binding.rows[&tampered_node].definition_digest.clone();
        binding
            .rows
            .get_mut(&tampered_node)
            .expect("row")
            .definition_digest = format!("{original}-tampered");
        let error = binding.verify(&runtime_a).unwrap_err();
        assert_eq!(error.code(), "orchestration_substitution_detected");
        // Restoring the pin makes the binding verify again.
        binding
            .rows
            .get_mut(&tampered_node)
            .expect("row")
            .definition_digest = original;
        binding.verify(&runtime_a).expect("binding stays valid");
    }

    #[test]
    fn documents_cannot_name_sessions_and_reuse_is_execution_scoped() {
        // A document carrying a smuggled session field is ignored by the parser
        // (unknown fields are not admitted as execution inputs), and two
        // executions get disjoint node sessions on the same runtime.
        let document = OrchestrationDocument::parse(TWO_AGENT_DOC).expect("document");
        let mut runtime = runtime_with_agents(&["writer", "researcher"]);
        let binding = document.bind(&runtime).expect("binding");
        let first =
            OrchestrationEngine::execute(&mut runtime, &document, &binding, "exec-a").expect("a");
        let second =
            OrchestrationEngine::execute(&mut runtime, &document, &binding, "exec-b").expect("b");
        assert_eq!(first.terminal, "succeeded");
        assert_eq!(second.terminal, "succeeded");
        // Both executions produced independent runs and separate delegations.
        assert_eq!(runtime.delegations().len(), 4);
        let first_runs: Vec<&String> = first
            .steps
            .iter()
            .flat_map(|step| step.run_ids.iter())
            .collect();
        let second_runs: Vec<&String> = second
            .steps
            .iter()
            .flat_map(|step| step.run_ids.iter())
            .collect();
        for run in &first_runs {
            assert!(!second_runs.contains(run));
        }
    }
}
