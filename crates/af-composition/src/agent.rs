//! User-defined agents, instances and interaction sessions (INTERNAL / NON-WIRE).
//!
//! This module adds the composition-layer agent taxonomy on top of the existing
//! compiler, admission, [`RunRepository`] and reducer. It deliberately does not
//! introduce a second execution state machine, an opcode, a journal event or a
//! hash domain:
//!
//! | Objective concept | Materialized as |
//! |---|---|
//! | Agent definition | a reusable [`AgentDefinition`]: a bound harness [`WorkflowDocument`] plus sealed adapter bindings, with a content digest |
//! | Agent instance | an [`AgentInstanceRecord`] with its own id, scope and an adapter snapshot sealed at instantiation |
//! | Agent session | an [`AgentSessionRecord`]: an ordered conversation and the set of tasks owned by one instance |
//! | One task / interaction | one [`RunRepository`] run (`WorkflowRun`) over the reducer, driven by an [`crate::AdapterHandler`] |
//! | Agent turn | one reducer turn advanced through [`RunRepository::advance_run`]; the agent never hides a whole loop in one handler |
//!
//! # Cardinality (no assumed 1:1)
//!
//! The consolidated architecture SPEC (§2.4) leaves the exact
//! AgentInstance/AgentSession cardinality under `TODO-RETRIEVE-AGENT-01`. This
//! layer therefore does not hard-wire 1:1: one definition has many instances,
//! one instance opens many bounded sessions, and one session runs many tasks.
//! An agent is never equated with a single INVOKE, and an agent session is not
//! the same as the process-scoped [`crate::SessionManager`] session.
//!
//! # Truth and isolation
//!
//! The canonical journal inside each run's durability store stays the only
//! semantic truth. The conversation is an explicit, bounded, append-only
//! projection that changes only on (a) an explicit user input or (b) a fact
//! committed by a run (its bound outputs). Every task is a separate run/store,
//! and every query is scoped by session → instance, so one agent can never read
//! another agent's session. Everything is in-process, deterministic, offline and
//! non-durable; there are no background threads.

use crate::adapter::{
    AdapterBindingRequest, AdapterHandler, AdapterRegistry, AdapterSnapshot, ModelAdapter,
};
use crate::budget::BudgetLimits;
use crate::conversation::{Conversation, ConversationRole};
use crate::document::WorkflowDocument;
use crate::error::CompositionError;
use crate::execute::{CompletionReceipt, DeliveryRecord, PendingEffectView};
use crate::observe::{RunObservation, lifecycle_vocabulary, observe_run};
use crate::runrepo::RunRepository;
use af_durability::journal::internal_sha2;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Bounded fail-closed resource limits for the in-process agent runtime. These
/// are composition-layer capacity bounds, not frozen runtime constants.
pub const AGENT_MAX_DEFINITIONS: usize = 128;
/// Maximum instances one runtime holds.
pub const AGENT_MAX_INSTANCES: usize = 256;
/// Maximum sessions one agent instance may open at once.
pub const AGENT_MAX_SESSIONS_PER_INSTANCE: usize = 16;
/// Maximum tasks one session may submit.
pub const AGENT_MAX_TASKS_PER_SESSION: usize = 64;
/// Maximum retained conversation messages per session.
pub const AGENT_MAX_CONVERSATION: usize = 256;
/// Format token for agent definition evidence rows.
pub const AGENT_DEFINITION_SCHEMA: &str = "agent-definition-v1";
/// Format token for the explicit, immutable follow-up input snapshot.
pub const AGENT_INPUT_SNAPSHOT_SCHEMA: &str = "agent-input-snapshot-v1";

/// Lifecycle of an agent session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// Accepts new tasks and advances.
    Open,
    /// Has a running task paused at a turn cap, waiting for continuation.
    Waiting,
    /// Closed; no new tasks and stores are released from the session.
    Closed,
}

impl SessionState {
    /// Stable token for JSON evidence.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Waiting => "waiting",
            Self::Closed => "closed",
        }
    }
}

/// Marker for the same-run user-input wait the frozen contracts do not
/// support. The reducer's admitted run input is immutable and digest-bound,
/// so a running run cannot consume newly submitted text. The supported route
/// is the explicit follow-up: a new run with an immutable
/// [`TaskInputSnapshot`]. Conversation appends are never presented as input
/// waits, and a turn-cap pause is not an input wait either.
pub const WAITING_FOR_INPUT_STATUS: &str = "BLOCKED_USE_FOLLOWUP_RUN";

/// Marker for a user-requested pause: no pause contract exists in the frozen
/// reducer. The supported stop is cooperative cancellation through the
/// existing cancel path; a turn-capped run stays observable and resumable.
pub const PAUSED_STATUS: &str = "UNSUPPORTED_USE_COOPERATIVE_CANCEL";

/// Factual reason a task is not currently advancing, derived from repository
/// facts and the run's own turn-cap flag. The runtime never synthesizes a wait
/// state: a turn cap is not an input wait, and a terminal token is not a
/// pause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskWaitReason {
    /// The run is running and can still advance under its turn budget.
    Advancing,
    /// The last advance was stopped by the committed-turn budget
    /// (`TURN_BUDGET_EXHAUSTED`). Bounded no-input advancement continues it;
    /// this is distinct from an input wait, which the contracts do not
    /// support (see [`WAITING_FOR_INPUT_STATUS`]).
    TurnBudgetExhausted,
    /// The run reached a terminal workflow outcome (`succeeded`, `failed`
    /// or `cancelled`).
    Terminal { outcome: String },
}

impl TaskWaitReason {
    /// Stable token for JSON evidence.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Advancing => "advancing",
            Self::TurnBudgetExhausted => "turn_budget_exhausted",
            Self::Terminal { .. } => "terminal",
        }
    }
}

/// Session-level wait vocabulary derived from the session's task rows and the
/// repository. `waiting` on [`SessionState`] is unpacked into the factual
/// reason instead of conflating turn caps, dependency parking and input waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionWaitState {
    /// Open with no tasks; new tasks are accepted.
    OpenIdle,
    /// A non-terminal task is still advancing under its turn budget.
    TaskAdvancing { run_id: String },
    /// A non-terminal task is parked at its turn budget; no-input advance
    /// continues it, while new user input starts a new digest-bound Followup Run.
    TaskTurnBudgetExhausted { run_id: String },
    /// Every task is terminal; the session accepts new tasks.
    AllTasksTerminal,
    /// The session is closed.
    Closed,
}

impl SessionWaitState {
    /// Stable token for JSON evidence.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OpenIdle => "open_idle",
            Self::TaskAdvancing { .. } => "task_advancing",
            Self::TaskTurnBudgetExhausted { .. } => "turn_budget_exhausted",
            Self::AllTasksTerminal => "all_tasks_terminal",
            Self::Closed => "closed",
        }
    }
}

/// One task's unified lifecycle observation: the fact-derived
/// [`RunObservation`] row plus the session ownership and delegation binding.
/// Every field comes from committed facts; this type adds no state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskObservation {
    /// Agent session that owns the task.
    pub agent_session_id: String,
    /// Agent instance the session belongs to.
    pub instance_id: String,
    /// Fact-derived run observation.
    pub run: RunObservation,
    /// Delegation provenance when another agent handed the task over.
    pub delegated_from: Option<String>,
}

impl TaskObservation {
    /// Stable JSON evidence row including the closed vocabulary matrix.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut value = self.run.to_json();
        value["agent_session_id"] = json!(self.agent_session_id);
        value["instance_id"] = json!(self.instance_id);
        value["delegated_from"] = json!(self.delegated_from);
        value["vocabulary"] = lifecycle_vocabulary();
        value
    }
}

/// One owned component→adapter binding declared by an agent definition. It is
/// the owned counterpart of [`AdapterBindingRequest`] so a definition can be
/// stored and re-validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentAdapterBinding {
    /// Composition component name referenced by a harness node.
    pub component: String,
    /// Adapter id to bind.
    pub adapter_id: String,
    /// Composition role: `agent` or `tool`.
    pub role: String,
}

/// One exact prompt/context dependency target. `kind` is a closed vocabulary:
/// `prompt_component`, `model_profile`, `provider_config`, `native_field`, or
/// `memory_snapshot`. Digests and nodes identify the actual execution target,
/// never the token's display name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDependencyTarget {
    pub kind: String,
    pub component: String,
    pub node: String,
    pub consumer_component: String,
    pub consumer_node: String,
    pub version: String,
    pub reference: String,
    pub identity_digest: String,
    pub content_digest: String,
    pub field: String,
}

impl SkillDependencyTarget {
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "component": self.component,
            "node": self.node,
            "consumer_component": self.consumer_component,
            "consumer_node": self.consumer_node,
            "version": self.version,
            "reference": self.reference,
            "identity_digest": self.identity_digest,
            "content_digest": self.content_digest,
            "field": self.field,
        })
    }
}

/// Complete binding of one exact Skill contract's prompt/context tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDependencyBinding {
    pub skill_id: String,
    pub skill_version: String,
    pub skill_digest: String,
    pub prompt: BTreeMap<String, SkillDependencyTarget>,
    pub context: BTreeMap<String, SkillDependencyTarget>,
}

impl SkillDependencyBinding {
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "skill_id": self.skill_id,
            "skill_version": self.skill_version,
            "skill_digest": self.skill_digest,
            "prompt": self.prompt.iter().map(|(token, target)| (token, target.canonical_json())).collect::<BTreeMap<_, _>>(),
            "context": self.context.iter().map(|(token, target)| (token, target.canonical_json())).collect::<BTreeMap<_, _>>(),
        })
    }
}

/// A reusable agent definition: a composite definition, never a Principal. It
/// binds a harness workflow document and the adapter identities that implement
/// its model/tool components, and carries a content digest over both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDefinition {
    /// Agent definition id.
    pub id: String,
    /// Exact immutable version.
    pub version: String,
    /// Internal digest over the workflow export and the adapter bindings.
    pub definition_digest: String,
    /// The bound, already-parsed harness workflow.
    pub workflow: WorkflowDocument,
    /// Input port that carries the task text.
    pub task_input: String,
    /// Declared workflow result/output name read back as the task result.
    pub result_output: String,
    /// Component→adapter bindings sealed for every instance of this agent.
    pub adapter_bindings: Vec<AgentAdapterBinding>,
    /// Declared capability tokens.
    pub capabilities: Vec<String>,
    /// Exact ToolDefinition choices by composition component.
    pub tool_pins: std::collections::BTreeMap<String, crate::extension::ToolDefinitionPin>,
    /// Strict prompt/context bindings keyed by full Skill contract. Empty is
    /// preserved as LEGACY_UNBOUND, never presented as resolved evidence.
    pub skill_dependency_bindings: Vec<SkillDependencyBinding>,
}

impl AgentDefinition {
    /// Creates and validates a definition. The workflow must parse and every
    /// adapter binding role must be `agent` or `tool`.
    ///
    /// # Errors
    /// [`CompositionError`] for an empty identity, an unparsable workflow or an
    /// invalid binding role.
    pub fn new(
        id: &str,
        version: &str,
        workflow: WorkflowDocument,
        task_input: &str,
        result_output: &str,
        adapter_bindings: Vec<AgentAdapterBinding>,
        capabilities: Vec<String>,
    ) -> Result<Self, CompositionError> {
        if id.trim().is_empty() || version.trim().is_empty() {
            return Err(CompositionError::new(
                "agent_identity_rejected",
                "agent id and version must not be empty",
            ));
        }
        if task_input.trim().is_empty() || result_output.trim().is_empty() {
            return Err(CompositionError::new(
                "agent_port_rejected",
                "task input and result output ports must be named",
            ));
        }
        for binding in &adapter_bindings {
            if binding.role != "agent" && binding.role != "tool" {
                return Err(CompositionError::new(
                    "agent_binding_rejected",
                    format!(
                        "component {} binding role {} is not agent or tool",
                        binding.component, binding.role
                    ),
                ));
            }
            if binding.component.trim().is_empty() || binding.adapter_id.trim().is_empty() {
                return Err(CompositionError::new(
                    "agent_binding_rejected",
                    "a binding requires a component and an adapter id",
                ));
            }
            if let Some(component) = workflow.components.get(&binding.component)
                && component.role != binding.role
            {
                return Err(CompositionError::new(
                    "agent_binding_rejected",
                    format!(
                        "component {} role {} does not match binding role {}",
                        binding.component, component.role, binding.role
                    ),
                ));
            }
        }
        // Skill contract boundary: a skill's declared requirements are
        // execution needs the agent must already be able to satisfy. A skill
        // can never widen the agent's capability set, its tool directory or
        // its adapter bindings.
        let bound_components: std::collections::BTreeSet<&str> = adapter_bindings
            .iter()
            .map(|binding| binding.component.as_str())
            .collect();
        let bound_models: std::collections::BTreeSet<&str> = adapter_bindings
            .iter()
            .filter(|binding| binding.role == "agent")
            .flat_map(|binding| [binding.component.as_str(), binding.adapter_id.as_str()])
            .collect();
        for skill in &workflow.skills {
            for model in &skill.requirements.models {
                if !bound_models.contains(model.as_str()) {
                    return Err(CompositionError::new(
                        "agent_skill_model_unbound",
                        format!(
                            "workflow skill {} requires model {model} without an agent-role adapter binding",
                            skill.ref_token()
                        ),
                    ));
                }
            }
            for scope in &skill.dependencies.memory {
                let memory_capability = format!("memory:{scope}");
                if !capabilities.contains(scope) && !capabilities.contains(&memory_capability) {
                    return Err(CompositionError::new(
                        "agent_skill_memory_not_granted",
                        format!(
                            "workflow skill {} requires memory scope {scope} without an explicit grant",
                            skill.ref_token()
                        ),
                    ));
                }
            }
            for capability in &skill.requirements.capabilities {
                if !capabilities.contains(capability) {
                    return Err(CompositionError::new(
                        "agent_skill_capability_not_granted",
                        format!(
                            "workflow skill {} requires capability {capability} that the agent definition does not grant",
                            skill.ref_token()
                        ),
                    ));
                }
            }
            for tool in &skill.requirements.tools {
                if !bound_components.contains(tool.as_str())
                    && workflow
                        .components
                        .get(tool)
                        .is_none_or(|component| component.role != "tool")
                {
                    return Err(CompositionError::new(
                        "agent_skill_tool_unbound",
                        format!(
                            "workflow skill {} requires tool {tool} with no agent adapter binding and no document component",
                            skill.ref_token()
                        ),
                    ));
                }
            }
        }
        let definition_digest = digest_hex(
            canonical_definition(
                id,
                version,
                &workflow,
                task_input,
                result_output,
                DefinitionAuthority {
                    bindings: &adapter_bindings,
                    capabilities: &capabilities,
                    tool_pins: &std::collections::BTreeMap::new(),
                    dependency_bindings: &[],
                },
            )
            .to_string()
            .as_bytes(),
        );
        Ok(Self {
            id: id.to_owned(),
            version: version.to_owned(),
            definition_digest,
            workflow,
            task_input: task_input.to_owned(),
            result_output: result_output.to_owned(),
            adapter_bindings,
            capabilities,
            tool_pins: std::collections::BTreeMap::new(),
            skill_dependency_bindings: Vec::new(),
        })
    }

    /// Adds exact per-component ToolDefinition pins and reseals the definition
    /// digest. Each pin must belong to a declared tool-role adapter binding.
    pub fn with_tool_pins(
        mut self,
        tool_pins: std::collections::BTreeMap<String, crate::extension::ToolDefinitionPin>,
    ) -> Result<Self, CompositionError> {
        for component in tool_pins.keys() {
            if !self
                .adapter_bindings
                .iter()
                .any(|binding| binding.component == *component && binding.role == "tool")
            {
                return Err(CompositionError::new(
                    "agent_binding_rejected",
                    format!("ToolDefinition pin component {component} has no tool adapter binding"),
                ));
            }
        }
        self.definition_digest = digest_hex(
            canonical_definition(
                &self.id,
                &self.version,
                &self.workflow,
                &self.task_input,
                &self.result_output,
                DefinitionAuthority {
                    bindings: &self.adapter_bindings,
                    capabilities: &self.capabilities,
                    tool_pins: &tool_pins,
                    dependency_bindings: &self.skill_dependency_bindings,
                },
            )
            .to_string()
            .as_bytes(),
        );
        self.tool_pins = tool_pins;
        Ok(self)
    }

    /// Installs a complete strict prompt/context binding contract and reseals
    /// the Agent definition. Empty/legacy bindings are not accepted by this path.
    pub fn with_skill_dependency_bindings(
        mut self,
        bindings: Vec<SkillDependencyBinding>,
    ) -> Result<Self, CompositionError> {
        validate_skill_dependency_bindings(&self.workflow, &self.adapter_bindings, &bindings)?;
        self.definition_digest = digest_hex(
            canonical_definition(
                &self.id,
                &self.version,
                &self.workflow,
                &self.task_input,
                &self.result_output,
                DefinitionAuthority {
                    bindings: &self.adapter_bindings,
                    capabilities: &self.capabilities,
                    tool_pins: &self.tool_pins,
                    dependency_bindings: &bindings,
                },
            )
            .to_string()
            .as_bytes(),
        );
        self.skill_dependency_bindings = bindings;
        Ok(self)
    }

    /// Explicit strict or legacy-unbound dependency evidence.
    #[must_use]
    pub fn skill_dependency_evidence(&self) -> Value {
        if self.skill_dependency_bindings.is_empty() {
            return json!({"status": "LEGACY_UNBOUND", "bindings": []});
        }
        json!({
            "status": "STRICT",
            "bindings": self.skill_dependency_bindings.iter().map(SkillDependencyBinding::canonical_json).collect::<Vec<_>>(),
        })
    }

    /// Stable canonical JSON used for the digest and evidence.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        canonical_definition(
            &self.id,
            &self.version,
            &self.workflow,
            &self.task_input,
            &self.result_output,
            DefinitionAuthority {
                bindings: &self.adapter_bindings,
                capabilities: &self.capabilities,
                tool_pins: &self.tool_pins,
                dependency_bindings: &self.skill_dependency_bindings,
            },
        )
    }

    /// The pinned skill catalog this definition carries: every embedded
    /// skill of its workflow, as stable `id@version` tokens. The workflow
    /// export inside the canonical JSON already binds their content digests,
    /// so the definition digest covers the whole catalog.
    #[must_use]
    pub fn skill_catalog(&self) -> Vec<String> {
        self.workflow
            .skills
            .iter()
            .map(crate::skill::SkillDefinition::ref_token)
            .collect()
    }
}

#[derive(Debug, Clone, Copy)]
struct DefinitionAuthority<'a> {
    bindings: &'a [AgentAdapterBinding],
    capabilities: &'a [String],
    tool_pins: &'a std::collections::BTreeMap<String, crate::extension::ToolDefinitionPin>,
    dependency_bindings: &'a [SkillDependencyBinding],
}

/// Builds the full canonical definition JSON. The digest covers every
/// deterministic field — the workflow export, the typed ports, the adapter
/// bindings and the capabilities — so a change to any of them is detected as an
/// implementation replacement rather than silently accepted.
fn canonical_definition(
    id: &str,
    version: &str,
    workflow: &WorkflowDocument,
    task_input: &str,
    result_output: &str,
    authority: DefinitionAuthority<'_>,
) -> Value {
    let binding_rows: Vec<Value> = authority
        .bindings
        .iter()
        .map(|binding| {
            json!({
                "component": binding.component,
                "adapter_id": binding.adapter_id,
                "role": binding.role,
            })
        })
        .collect();
    let tool_pin_rows = authority
        .tool_pins
        .iter()
        .map(|(component, pin)| {
            (
                component.clone(),
                crate::extension::ToolDefinitionPin::canonical_json(pin),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut canonical = json!({
        "schema": AGENT_DEFINITION_SCHEMA,
        "id": id,
        "version": version,
        "workflow": workflow.export(),
        "task_input": task_input,
        "result_output": result_output,
        "adapter_bindings": binding_rows,
        "capabilities": authority.capabilities,
    });
    if !tool_pin_rows.is_empty() {
        canonical
            .as_object_mut()
            .expect("definition object")
            .insert(
                "tool_pins".to_owned(),
                Value::Object(tool_pin_rows.into_iter().collect()),
            );
    }
    if !authority.dependency_bindings.is_empty() {
        canonical
            .as_object_mut()
            .expect("definition object")
            .insert(
                "skill_dependency_bindings".to_owned(),
                Value::Array(
                    authority
                        .dependency_bindings
                        .iter()
                        .map(SkillDependencyBinding::canonical_json)
                        .collect(),
                ),
            );
    }
    canonical
}

fn dependency_error(code: &'static str, message: impl Into<String>) -> CompositionError {
    CompositionError::new(code, message)
}

fn body_data_path(graph: &crate::module::ModuleGraph, source: &str, consumer: &str) -> bool {
    let mut pending = vec![source];
    let mut seen = BTreeSet::new();
    while let Some(current) = pending.pop() {
        if current == consumer {
            return true;
        }
        if !seen.insert(current) {
            continue;
        }
        for edge in graph.edges.iter().filter(|edge| edge.from == current) {
            pending.push(&edge.to);
        }
    }
    false
}

fn native_node<'a>(
    skill: &'a crate::skill::SkillDefinition,
    id: &str,
) -> Option<&'a crate::model::Node> {
    skill.module.body.nodes.iter().find_map(|node| match node {
        crate::module::BodyNode::Native(node) if node.id == id => Some(node),
        _ => None,
    })
}

fn consumer_is_agent(
    skill: &crate::skill::SkillDefinition,
    target: &SkillDependencyTarget,
    bindings: &[AgentAdapterBinding],
) -> bool {
    native_node(skill, &target.consumer_node).is_some_and(|node| {
        matches!(&node.kind, crate::model::NodeKind::Agent { component }
        if component == &target.consumer_component
        && bindings.iter().any(|binding| {
            binding.role == "agent" && binding.component == target.consumer_component
        }))
    })
}

fn validate_prompt_component(
    skill: &crate::skill::SkillDefinition,
    target: &SkillDependencyTarget,
    registry: &crate::ComponentRegistry,
    workflow: &WorkflowDocument,
) -> Result<(), CompositionError> {
    let component = registry.resolve(
        &target.component,
        &target.version,
        &format!("experimental-sim/{}@{}", target.component, target.version),
    )?;
    if !matches!(
        component.implementation.behavior.as_str(),
        "prompt" | "prompt_template"
    ) {
        return Err(dependency_error(
            "skill_prompt_binding_rejected",
            "prompt_component target is not a prompt/prompt_template implementation",
        ));
    }
    if component.implementation.implementation_digest != target.identity_digest {
        return Err(dependency_error(
            "skill_prompt_binding_rejected",
            "prompt component implementation digest does not match the binding",
        ));
    }
    let simulator = workflow.components.get(&target.component).ok_or_else(|| {
        dependency_error(
            "skill_prompt_binding_rejected",
            "prompt component is missing",
        )
    })?;
    if simulator.behavior == "prompt_template" {
        let template = crate::context_compose::compile_template(&simulator.prefix)?;
        if template.digest != target.content_digest || template.version != target.reference {
            return Err(dependency_error(
                "skill_prompt_binding_rejected",
                "compiled prompt template version/digest does not match the binding",
            ));
        }
    } else if target.content_digest != target.identity_digest {
        return Err(dependency_error(
            "skill_prompt_binding_rejected",
            "simple prompt requires content_digest=identity_digest",
        ));
    }
    let source = native_node(skill, &target.node).ok_or_else(|| {
        dependency_error(
            "skill_prompt_binding_rejected",
            "prompt source node is absent from the Skill body",
        )
    })?;
    let crate::model::NodeKind::Tool {
        component: source_component,
    } = &source.kind
    else {
        return Err(dependency_error(
            "skill_prompt_binding_rejected",
            "prompt source must be a tool-role prompt node",
        ));
    };
    if source_component != &target.component {
        return Err(dependency_error(
            "skill_prompt_binding_rejected",
            "prompt source node/component does not match the binding",
        ));
    }
    if !body_data_path(&skill.module.body, &target.node, &target.consumer_node) {
        return Err(dependency_error(
            "skill_prompt_binding_rejected",
            "prompt component has no data path to the consuming model node",
        ));
    }
    Ok(())
}

fn validate_skill_dependency_bindings(
    workflow: &WorkflowDocument,
    adapter_bindings: &[AgentAdapterBinding],
    bindings: &[SkillDependencyBinding],
) -> Result<(), CompositionError> {
    if bindings.len() != workflow.skills.len() {
        return Err(dependency_error(
            "skill_dependency_binding_incomplete",
            "strict mode requires exactly one binding contract per Skill",
        ));
    }
    let registry = crate::ComponentRegistry::from_document(workflow)?;
    for skill in &workflow.skills {
        let matching = bindings
            .iter()
            .filter(|binding| {
                binding.skill_id == skill.id && binding.skill_version == skill.version
            })
            .collect::<Vec<_>>();
        let [binding] = matching.as_slice() else {
            return Err(dependency_error(
                "skill_dependency_binding_incomplete",
                format!("missing or duplicate binding for {}", skill.ref_token()),
            ));
        };
        if binding.skill_digest != skill.digest_hex() {
            return Err(dependency_error(
                "skill_dependency_binding_rejected",
                format!("Skill contract digest changed for {}", skill.ref_token()),
            ));
        }
        if binding.prompt.len() != skill.dependencies.prompt.len()
            || binding.context.len() != skill.dependencies.context.len()
            || skill
                .dependencies
                .prompt
                .iter()
                .any(|token| !binding.prompt.contains_key(token))
            || skill
                .dependencies
                .context
                .iter()
                .any(|token| !binding.context.contains_key(token))
            || binding
                .prompt
                .keys()
                .any(|token| !skill.dependencies.prompt.contains(token))
            || binding
                .context
                .keys()
                .any(|token| !skill.dependencies.context.contains(token))
        {
            return Err(dependency_error(
                "skill_dependency_binding_incomplete",
                format!(
                    "prompt/context token coverage mismatch for {}",
                    skill.ref_token()
                ),
            ));
        }
        for target in binding.prompt.values() {
            if !consumer_is_agent(skill, target, adapter_bindings) {
                return Err(dependency_error(
                    "skill_prompt_binding_rejected",
                    "prompt consumer is not an agent-role model node with an actual adapter binding",
                ));
            }
            match target.kind.as_str() {
                "prompt_component" => {
                    validate_prompt_component(skill, target, &registry, workflow)?;
                }
                "model_profile" | "provider_config" => {
                    if target.identity_digest.is_empty()
                        || target.content_digest.is_empty()
                        || target.reference.is_empty()
                    {
                        return Err(dependency_error(
                            "skill_prompt_binding_rejected",
                            "model/provider prompt binding lacks exact identities",
                        ));
                    }
                }
                other => {
                    return Err(dependency_error(
                        "skill_prompt_binding_rejected",
                        format!("unsupported prompt dependency kind {other}"),
                    ));
                }
            }
        }
        for target in binding.context.values() {
            if !consumer_is_agent(skill, target, adapter_bindings) {
                return Err(dependency_error(
                    "skill_context_binding_rejected",
                    "context consumer is not an agent-role model node with an actual adapter binding",
                ));
            }
            match target.kind.as_str() {
                "native_field" => {
                    if target.field.is_empty()
                        || target.identity_digest.is_empty()
                        || target.content_digest.is_empty()
                        || target.reference.is_empty()
                    {
                        return Err(dependency_error(
                            "skill_context_binding_rejected",
                            "native_field requires field and exact config identities",
                        ));
                    }
                }
                "memory_snapshot" => {
                    if target.field.is_empty()
                        || target.identity_digest.is_empty()
                        || target.content_digest.is_empty()
                        || target.reference.is_empty()
                    {
                        return Err(dependency_error(
                            "skill_context_binding_rejected",
                            "memory_snapshot requires scope, full snapshot and provider config identities",
                        ));
                    }
                }
                other => {
                    return Err(dependency_error(
                        "skill_context_binding_rejected",
                        format!("unsupported context dependency kind {other}"),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn validate_sealed_skill_dependencies(
    bindings: &[SkillDependencyBinding],
    admission: &crate::adapter_profile::ProfileAdmission,
    component_adapters: &BTreeMap<String, String>,
    registry: &AdapterRegistry,
) -> Result<(), CompositionError> {
    for binding in bindings {
        for target in binding.prompt.values() {
            match target.kind.as_str() {
                "prompt_component" => {}
                "model_profile" => {
                    let profile = admission
                        .seals
                        .get(&target.consumer_component)
                        .filter(|profile| {
                            profile.profile_id == target.reference
                                && profile.profile_version == target.version
                                && profile.profile_digest == target.identity_digest
                                && profile.profile_digest == target.content_digest
                                && profile.kind == "model"
                                && !profile.prompt_template.is_empty()
                        })
                        .ok_or_else(|| {
                            dependency_error(
                                "skill_prompt_binding_rejected",
                                format!(
                                    "no sealed model profile {} for dependency",
                                    target.reference
                                ),
                            )
                        })?;
                    if !profile.prompt_template.contains("{task}") {
                        return Err(dependency_error(
                            "skill_prompt_binding_rejected",
                            "sealed prompt template has no task placeholder",
                        ));
                    }
                }
                "provider_config" => {
                    let adapter_id = component_adapters
                        .get(&target.consumer_component)
                        .ok_or_else(|| {
                            dependency_error(
                                "skill_prompt_binding_rejected",
                                "provider prompt consumer has no adapter binding",
                            )
                        })?;
                    let evidence =
                        registry
                            .model_dependency_evidence(adapter_id)
                            .ok_or_else(|| {
                                dependency_error(
                                    "skill_prompt_binding_rejected",
                                    "model adapter has no provider dependency evidence",
                                )
                            })?;
                    let expected_reference = format!(
                        "{}/{}",
                        evidence
                            .get("provider_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                        evidence
                            .get("model_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                    );
                    if evidence.get("kind").and_then(Value::as_str) != Some("provider_model_config")
                        || evidence.get("config_digest").and_then(Value::as_str)
                            != Some(target.identity_digest.as_str())
                        || evidence
                            .get("implementation_digest")
                            .and_then(Value::as_str)
                            != Some(target.content_digest.as_str())
                        || expected_reference != target.reference
                        || evidence.get("model_version").and_then(Value::as_str)
                            != Some(target.version.as_str())
                        || evidence
                            .get("prompt_template")
                            .and_then(Value::as_str)
                            .is_none_or(str::is_empty)
                    {
                        return Err(dependency_error(
                            "skill_prompt_binding_rejected",
                            "provider config identity/prompt does not match the binding",
                        ));
                    }
                }
                _ => unreachable!("validated prompt kind"),
            }
        }
        for target in binding.context.values() {
            match target.kind.as_str() {
                "native_field" => {
                    let placeholder = format!("{{{}}}", target.field);
                    let profile_match = admission
                        .seals
                        .get(&target.consumer_component)
                        .is_some_and(|profile| {
                            profile.profile_id == target.reference
                                && profile.profile_version == target.version
                                && profile.profile_digest == target.identity_digest
                                && profile.profile_digest == target.content_digest
                                && profile.context_fields.contains(&target.field)
                                && profile.prompt_template.contains(&placeholder)
                        });
                    let provider_match = component_adapters
                        .get(&target.consumer_component)
                        .and_then(|adapter_id| registry.model_dependency_evidence(adapter_id))
                        .is_some_and(|evidence| {
                            let expected_reference = format!(
                                "{}/{}",
                                evidence
                                    .get("provider_id")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default(),
                                evidence
                                    .get("model_id")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                            );
                            evidence.get("config_digest").and_then(Value::as_str)
                                == Some(target.identity_digest.as_str())
                                && evidence
                                    .get("implementation_digest")
                                    .and_then(Value::as_str)
                                    == Some(target.content_digest.as_str())
                                && expected_reference == target.reference
                                && evidence.get("model_version").and_then(Value::as_str)
                                    == Some(target.version.as_str())
                                && evidence
                                    .get("context_fields")
                                    .and_then(Value::as_array)
                                    .is_some_and(|fields| {
                                        fields
                                            .iter()
                                            .any(|field| field.as_str() == Some(&target.field))
                                    })
                                && evidence
                                    .get("prompt_template")
                                    .and_then(Value::as_str)
                                    .is_some_and(|template| template.contains(&placeholder))
                        });
                    if !profile_match && !provider_match {
                        return Err(dependency_error(
                            "skill_context_binding_rejected",
                            format!(
                                "native field {} is absent from the sealed context or prompt",
                                target.field
                            ),
                        ));
                    }
                }
                "memory_snapshot" => {
                    let adapter_id = component_adapters
                        .get(&target.consumer_component)
                        .ok_or_else(|| {
                            dependency_error(
                                "skill_context_binding_rejected",
                                "snapshot consumer has no adapter binding",
                            )
                        })?;
                    let evidence =
                        registry
                            .model_dependency_evidence(adapter_id)
                            .ok_or_else(|| {
                                dependency_error(
                                    "skill_context_binding_rejected",
                                    "model adapter has no snapshot evidence",
                                )
                            })?;
                    let expected_reference = format!(
                        "{}/{}",
                        evidence
                            .get("provider_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                        evidence
                            .get("model_id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                    );
                    if evidence.get("config_digest").and_then(Value::as_str)
                        != Some(target.content_digest.as_str())
                        || expected_reference != target.reference
                        || evidence.get("model_version").and_then(Value::as_str)
                            != Some(target.version.as_str())
                        || evidence
                            .get("memory_snapshot")
                            .and_then(Value::as_object)
                            .is_none_or(|snapshot| {
                                snapshot.get("identity_digest").and_then(Value::as_str)
                                    != Some(target.identity_digest.as_str())
                                    || snapshot.get("scope").and_then(Value::as_str)
                                        != Some(target.field.as_str())
                            })
                    {
                        return Err(dependency_error(
                            "skill_context_binding_rejected",
                            "memory snapshot identity/scope does not match the binding",
                        ));
                    }
                }
                _ => unreachable!("validated context kind"),
            }
        }
    }
    Ok(())
}

/// A materialized agent instance: its own scope and an adapter snapshot sealed
/// at instantiation. Two instances of one definition have disjoint ids and
/// independent run stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInstanceRecord {
    /// Deterministic instance identity.
    pub instance_id: String,
    /// Human-friendly instance discriminator supplied at creation.
    pub name: String,
    /// Source definition id.
    pub definition_id: String,
    /// Source definition version.
    pub version: String,
    /// Definition digest bound at instantiation.
    pub definition_digest: String,
    /// Adapter admission snapshot sealed at instantiation.
    pub adapter_snapshot: AdapterSnapshot,
    /// Profile admission sealed onto this instance. Absent until
    /// [`AgentRuntime::seal_instance_profiles`]. Later store edits do not
    /// rewrite this copy.
    pub profile_seal: Option<crate::adapter_profile::ProfileAdmission>,
    /// Creation ordinal within the runtime.
    pub created_seq: u64,
}

/// One task owned by a session. A task is exactly one repository run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRecord {
    /// Repository run id (the `WorkflowRun` identity).
    pub run_id: String,
    /// `prepared`, `running` or `terminal`.
    pub status: &'static str,
    /// Terminal outcome token once reached.
    pub terminal: Option<String>,
    /// Inputs submitted with the task.
    pub submitted_inputs: BTreeMap<String, String>,
    /// The derived task result after a successful terminal run.
    pub result: Option<String>,
    /// The committed failure text, when the run failed.
    pub error: Option<String>,
    /// Delegation provenance when this task was handed over by another agent.
    pub delegated_from: Option<String>,
    /// Explicit, immutable, digest-bound snapshot carried by a follow-up task.
    /// `None` for a first or delegated task. Same-Run user input is rejected.
    pub input_snapshot: Option<TaskInputSnapshot>,
}

/// An explicit, immutable, verifiable binding of prior session facts into a
/// **new** follow-up run. A follow-up never reads mutable global state: every
/// fact it carries (the user input, a prior committed result and a cropped
/// transcript window) is copied here and covered by [`Self::snapshot_digest`].
///
/// # No-input advance vs Followup
///
/// * Bounded `agent.task.advance` keeps one Run id/store and admits no new user
///   input. The legacy resume entry rejects such input with
///   [`WAITING_FOR_INPUT_STATUS`].
/// * A follow-up ([`AgentRuntime::submit_followup_task`]) always creates a new
///   run id and a new store, with this snapshot as its explicit provenance.
///   The two paths never impersonate each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskInputSnapshot {
    /// Schema token.
    pub schema: String,
    /// The explicit new user input.
    pub user_input: String,
    /// The prior run the committed facts were read from.
    pub prior_run_id: String,
    /// The prior run's committed result, copied at binding time.
    pub prior_result: Option<String>,
    /// Cropped transcript copies `(seq, role, content)` retained in the window.
    pub transcript_window: Vec<(u64, String, String)>,
    /// Digest over the retained transcript window alone.
    pub transcript_digest: String,
    /// Digest over the full canonical snapshot row.
    pub snapshot_digest: String,
    /// Retained conversation length at the moment the snapshot was bound.
    pub bound_at_seq: u64,
    /// The exact composite string admitted onto the new run's task port.
    pub bound_input: String,
    /// Confirmed AFMEM1 identity digests bound into this Followup snapshot.
    pub memory_versions: BTreeMap<String, String>,
}

impl TaskInputSnapshot {
    /// Stable canonical JSON used for the digest and evidence.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "schema": self.schema,
            "user_input": self.user_input,
            "prior_run_id": self.prior_run_id,
            "prior_result": self.prior_result,
            "transcript_window": self.transcript_window.iter()
                .map(|(seq, role, content)| json!({
                    "seq": seq, "role": role, "content": content,
                }))
                .collect::<Vec<_>>(),
            "transcript_digest": self.transcript_digest,
            "bound_at_seq": self.bound_at_seq,
            "bound_input": self.bound_input,
            "memory_versions": self.memory_versions,
        })
    }

    /// Stable JSON evidence row.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut value = self.canonical_json();
        value["snapshot_digest"] = json!(self.snapshot_digest);
        value
    }

    /// Parses and revalidates a persisted Followup snapshot, including both its
    /// transcript digest and the full snapshot digest. No field is defaulted.
    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let text = |name: &str| {
            value[name].as_str().map(str::to_owned).ok_or_else(|| {
                CompositionError::new(
                    "persistent_snapshot_rejected",
                    format!("snapshot field {name} must be a string"),
                )
            })
        };
        let schema = text("schema")?;
        if schema != AGENT_INPUT_SNAPSHOT_SCHEMA {
            return Err(CompositionError::new(
                "persistent_snapshot_rejected",
                "unsupported input snapshot schema",
            ));
        }
        let prior_result = if value["prior_result"].is_null() {
            None
        } else {
            Some(text("prior_result")?)
        };
        let transcript_window = value["transcript_window"]
            .as_array()
            .ok_or_else(|| {
                CompositionError::new(
                    "persistent_snapshot_rejected",
                    "transcript_window must be an array",
                )
            })?
            .iter()
            .map(|row| {
                Ok((
                    row["seq"].as_u64().ok_or_else(|| {
                        CompositionError::new(
                            "persistent_snapshot_rejected",
                            "transcript seq must be u64",
                        )
                    })?,
                    row["role"]
                        .as_str()
                        .ok_or_else(|| {
                            CompositionError::new(
                                "persistent_snapshot_rejected",
                                "transcript role must be string",
                            )
                        })?
                        .to_owned(),
                    row["content"]
                        .as_str()
                        .ok_or_else(|| {
                            CompositionError::new(
                                "persistent_snapshot_rejected",
                                "transcript content must be string",
                            )
                        })?
                        .to_owned(),
                ))
            })
            .collect::<Result<Vec<_>, CompositionError>>()?;
        let transcript_digest = text("transcript_digest")?;
        let expected_transcript = digest_hex(
            json!({"schema": AGENT_INPUT_SNAPSHOT_SCHEMA, "window": &transcript_window})
                .to_string()
                .as_bytes(),
        );
        if transcript_digest != expected_transcript {
            return Err(CompositionError::new(
                "persistent_snapshot_rejected",
                "transcript digest mismatch",
            ));
        }
        let memory_versions = value["memory_versions"]
            .as_object()
            .ok_or_else(|| {
                CompositionError::new(
                    "persistent_snapshot_rejected",
                    "memory_versions must be an object",
                )
            })?
            .iter()
            .map(|(handle, value)| {
                value
                    .as_str()
                    .map(|value| (handle.clone(), value.to_owned()))
                    .ok_or_else(|| {
                        CompositionError::new(
                            "persistent_snapshot_rejected",
                            "Memory identity digest must be a string",
                        )
                    })
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let snapshot = Self {
            schema,
            user_input: text("user_input")?,
            prior_run_id: text("prior_run_id")?,
            prior_result,
            transcript_window,
            transcript_digest,
            snapshot_digest: text("snapshot_digest")?,
            bound_at_seq: value["bound_at_seq"].as_u64().ok_or_else(|| {
                CompositionError::new("persistent_snapshot_rejected", "bound_at_seq must be u64")
            })?,
            bound_input: text("bound_input")?,
            memory_versions,
        };
        let expected_snapshot = digest_hex(snapshot.canonical_json().to_string().as_bytes());
        if snapshot.snapshot_digest != expected_snapshot {
            return Err(CompositionError::new(
                "persistent_snapshot_rejected",
                "snapshot digest mismatch",
            ));
        }
        Ok(snapshot)
    }
}

/// An agent interaction session. Owned by exactly one instance; an instance may
/// hold many sessions. Holds the bounded conversation and the task set.
#[derive(Debug, Clone)]
pub struct AgentSessionRecord {
    /// Deterministic session identity.
    pub session_id: String,
    /// Human-friendly session discriminator.
    pub name: String,
    /// Owning instance id.
    pub instance_id: String,
    /// Current lifecycle state.
    pub state: SessionState,
    /// Ordered, bounded conversation projection.
    pub conversation: Conversation,
    /// Tasks keyed by run id.
    pub tasks: BTreeMap<String, TaskRecord>,
    /// Task submission order.
    pub task_order: Vec<String>,
    /// Creation ordinal within the runtime.
    pub created_seq: u64,
    /// Whether this Session uses the authorized persistent projection contract.
    pub persistent: bool,
    /// Whether a closed Session may be reopened from its verified projection.
    pub reopenable: bool,
    /// Latest successfully persisted projection revision (zero before save).
    pub revision: u64,
    /// Verified shared Profile ledger revision bound to this Session projection.
    pub budget_revision: u64,
    /// Current confirmed AFMEM1 versions selected for the next Followup input.
    pub memory_versions: BTreeMap<String, String>,
}

impl AgentSessionRecord {
    /// The bounded conversation buffer for this session.
    #[must_use]
    pub fn conversation(&self) -> &Conversation {
        &self.conversation
    }

    /// The current (most recent) task, if any.
    #[must_use]
    pub fn current_task(&self) -> Option<&TaskRecord> {
        self.task_order
            .last()
            .and_then(|run_id| self.tasks.get(run_id))
    }
}

/// A provenance record of an inter-agent task delegation. Every field is
/// explicit so a handoff has a clear source, target, identities, input, result
/// and budget owner. No agent can create one outside the admission path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationRecord {
    /// Monotonic delegation ordinal within the runtime.
    pub seq: u64,
    /// Source session id.
    pub source_session: String,
    /// Source run id that requested the handoff, when known.
    pub source_run: Option<String>,
    /// Target instance id.
    pub target_instance: String,
    /// Target session id that executed the task.
    pub target_session: String,
    /// Target run id that executed the task.
    pub target_run: String,
    /// The task input handed over.
    pub input: String,
    /// The produced result, when successful.
    pub result: Option<String>,
    /// The committed error, when failed.
    pub error: Option<String>,
    /// Budget envelope (model/tool/invocation limits) attached to the handoff.
    pub budget: Value,
}

/// Handle returned by [`AgentRuntime::submit_delegation`]: the identities of
/// a delegated run that is prepared/bootstrapped but not yet driven to
/// terminal. It is not a second identity — the run still owns its repository
/// run id and admission snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationSubmission {
    /// Monotonic delegation ordinal within the runtime.
    pub seq: u64,
    /// Target session id that executes the task.
    pub target_session: String,
    /// Repository run id of the delegated task.
    pub target_run: String,
}

impl DelegationRecord {
    /// Stable JSON evidence row.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "seq": self.seq,
            "source_session": self.source_session,
            "source_run": self.source_run,
            "target_instance": self.target_instance,
            "target_session": self.target_session,
            "target_run": self.target_run,
            "input": self.input,
            "result": self.result,
            "error": self.error,
            "budget": self.budget,
        })
    }
}

/// Progress returned by a bounded task advance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskProgress {
    /// Repository run id.
    pub run_id: String,
    /// `running`, `waiting` or `terminal`.
    pub status: &'static str,
    /// Reducer turns driven by this call.
    pub turns_driven: u64,
    /// Terminal outcome, when reached.
    pub terminal: Option<String>,
    /// The turn budget paused further progress.
    pub turn_cap_reached: bool,
    /// Exact Skill instance paths whose max_turns cap paused the next turn.
    pub skill_turn_caps: Vec<String>,
    /// Aggregate per-Skill committed turn usage keyed by exact instance path.
    pub skill_turn_usage: BTreeMap<String, usize>,
    /// Per-Occurrence committed turn usage; the max_turns enforcement domain.
    pub skill_occurrence_turn_usage: BTreeMap<String, usize>,
}

/// Bounded round-robin automatic transport drive. No thread, sleep or provider
/// callback is hidden behind this report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomaticDriveReport {
    /// Number of scheduling rounds actually performed.
    pub rounds: u32,
    /// Each real bounded run advance, in scheduling order.
    pub progress: Vec<TaskProgress>,
    /// Pending dispatches after the final round.
    pub pending: Vec<PendingEffectView>,
    /// Whether every selected run is terminal.
    pub finished: bool,
}

/// The in-process agent runtime. It owns the adapter registry, the definitions,
/// instances, sessions and a single [`RunRepository`] that holds every run
/// store. It is an orchestration owner, not a second state machine.
pub struct AgentRuntime {
    repo: RunRepository,
    registry: AdapterRegistry,
    definitions: BTreeMap<String, AgentDefinition>,
    /// Immutable historical definitions keyed by exact `(id, version)`. The
    /// id-only map above remains the authoring directory; execution never uses
    /// its latest entry for an already-materialized Instance.
    definition_versions: BTreeMap<(String, String), AgentDefinition>,
    instances: BTreeMap<String, AgentInstanceRecord>,
    sessions: BTreeMap<String, AgentSessionRecord>,
    delegations: Vec<DelegationRecord>,
    seq_counter: u64,
    closed: bool,
    /// Retained collaborations the stateless facade could not finish in one
    /// call. Process-scoped and non-durable; every retained instance keeps
    /// owning its active child runs.
    orchestration_handoffs: crate::collaboration_runtime::OrchestrationHandoffStore,
    /// User-registered adapter profiles. Distinct from the implementation registry.
    profiles: crate::adapter_profile::ProfileStore,
    /// Decisions emitted by sealed profiles. Shared with handlers after they
    /// move into the repository.
    decision_log: Arc<Mutex<Vec<crate::adapter_profile::DecisionTrace>>>,
    /// Full adapter call facts, shared with handlers so the correlation rows
    /// (run, occurrence, attempt, adapter, profile, request digest) stay
    /// readable after a handler is boxed into a driver.
    call_log: Arc<Mutex<Vec<crate::adapter::AdapterCall>>>,
    /// Exact direct-edge model→tool origin proofs for shared-tool authorization.
    origin_log: Arc<Mutex<Vec<crate::invocation::ToolOriginProof>>>,
    /// Proven observation completions: successful tool attempts with a bound
    /// origin proof. Shared between the executing handlers and the provider
    /// model adapters, so a provider conversation can only consume results
    /// whose producing chain is actually proven.
    observation_log: Arc<Mutex<Vec<crate::provider_adapter::ObservationProvenance>>>,
    /// Shared per-profile allowances and pending reservations across runs.
    profile_ledger: Arc<Mutex<crate::adapter::ProfileBudgetLedger>>,
    /// Registered provider/model definitions, verified against the registry.
    providers: crate::extension::ProviderRegistry,
    /// Verified default tool definitions keyed by implementation adapter id.
    /// The first registered version remains the legacy default; exact Agent
    /// pins select from the all-version catalog below.
    tool_definitions: Arc<BTreeMap<String, Arc<crate::extension::ToolDefinition>>>,
    /// Every immutable ToolDefinition version keyed by `(tool_id, version)`.
    tool_definition_catalog: Arc<BTreeMap<(String, String), Arc<crate::extension::ToolDefinition>>>,
    /// Deferred-effect completion queue and its declared in-flight window.
    /// When present, adapter-bound dispatches of every new run submit into
    /// this queue and complete at a bounded poll instead of blocking.
    deferred_effects: Option<(
        Arc<std::sync::Mutex<crate::adapter::DeferredEffectQueue>>,
        Option<u64>,
    )>,
    /// Instances a retain refused. They stay owned so child runs are not dropped.
    unreleased_handoffs: BTreeMap<String, crate::OrchestrationInstance>,
    /// Collaboration-owned child runs. The owning OrchestrationInstance is the
    /// only legal coordinator for advancing, cancelling and settling these
    /// runs; ordinary Automatic entry points refuse them by name.
    supervised_runs: BTreeMap<String, SupervisedRun>,
    /// Replaceable provider transports. A new provider implementation enters
    /// here without touching the handler dispatch, the compiler or the
    /// reducer. Registration never claims an external service connection.
    provider_transports: crate::provider::ProviderExecutionRegistry,
    /// The Round23-B global bounded worker facility, when enabled. Every new
    /// run's handler hands admitted deferred jobs to facility workers instead
    /// of executing them inline on the driving thread.
    execution_facility: Option<Arc<crate::worker::ExecutionFacility>>,
    /// Host-owned fixed-root context for authorized persistent Agent tasks.
    persistent_context: Option<(crate::durable_takeover::R32HostAuthority, PathBuf)>,
    /// The Round24 live-provider request/cost ledger handle, when a live
    /// transport was registered under grant `AF-R24-LIVE-GRANT-001`. The
    /// transport itself registers through [`Self::provider_transports`]; this
    /// is only the read-only observation handle for the Studio surfaces.
    live_provider_ledger: Option<Arc<crate::provider_live::LiveRequestLedger>>,
}

/// Ownership record of one collaboration-owned child run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisedRun {
    /// Retained OrchestrationInstance that owns the run.
    pub instance_id: String,
    /// Child agent session holding the run.
    pub session_id: String,
}

impl AgentRuntime {
    /// Opens an empty runtime over the loaded compile world.
    ///
    /// # Errors
    /// [`CompositionError`] when the compile world cannot be loaded.
    pub fn load() -> Result<Self, CompositionError> {
        let world = crate::CompileWorld::load()?;
        Ok(Self::new(world, AdapterRegistry::new()))
    }

    /// Creates a runtime over an explicit compile world and adapter registry.
    #[must_use]
    pub fn new(world: crate::CompileWorld, registry: AdapterRegistry) -> Self {
        Self {
            repo: RunRepository::new(world),
            registry,
            definitions: BTreeMap::new(),
            definition_versions: BTreeMap::new(),
            instances: BTreeMap::new(),
            sessions: BTreeMap::new(),
            delegations: Vec::new(),
            seq_counter: 0,
            closed: false,
            orchestration_handoffs: crate::collaboration_runtime::OrchestrationHandoffStore::new(),
            profiles: crate::adapter_profile::ProfileStore::new(),
            decision_log: Arc::new(Mutex::new(Vec::new())),
            call_log: Arc::new(Mutex::new(Vec::new())),
            origin_log: Arc::new(Mutex::new(Vec::new())),
            observation_log: Arc::new(Mutex::new(Vec::new())),
            profile_ledger: Arc::new(Mutex::new(crate::adapter::ProfileBudgetLedger::default())),
            providers: crate::extension::ProviderRegistry::new(),
            tool_definitions: Arc::new(BTreeMap::new()),
            tool_definition_catalog: Arc::new(BTreeMap::new()),
            deferred_effects: None,
            unreleased_handoffs: BTreeMap::new(),
            supervised_runs: BTreeMap::new(),
            provider_transports: crate::provider::ProviderExecutionRegistry::new(),
            execution_facility: None,
            persistent_context: None,
            live_provider_ledger: None,
        }
    }

    /// Enables the Owner-approved persistent Agent task path under the existing
    /// fixed HostAuthority/Store. No caller-selected filesystem root is allowed.
    pub fn enable_persistent_sessions(
        &mut self,
        authority: crate::durable_takeover::R32HostAuthority,
        run_root: PathBuf,
    ) -> Result<(), CompositionError> {
        authority.contain_run_root(&run_root)?;
        self.repo.enable_durable_store(&run_root);
        self.persistent_context = Some((authority, run_root));
        Ok(())
    }

    /// Enables the Round23-B global bounded worker facility for this
    /// runtime's future runs, under grant `AF-R23B-WORKER-GRANT-001`. The
    /// facility is a process-global singleton: installing while a previous
    /// facility is not fully shut down is refused. Present means every new
    /// run's handler hands admitted deferred jobs to facility workers.
    ///
    /// # Errors
    /// [`CompositionError`] when the single-facility ceiling binds.
    pub fn enable_worker_facility(&mut self) -> Result<(), CompositionError> {
        if let Some(facility) = &self.execution_facility {
            if !facility.is_fully_shutdown() {
                return Ok(());
            }
        }
        if let Some(existing) = crate::worker::ExecutionFacility::global_checked()? {
            if !existing.is_fully_shutdown() {
                // A restored runtime attaches to the same authorized facility;
                // project/session switches never create a second Worker pool.
                self.execution_facility = Some(existing);
                return Ok(());
            }
        }
        let facility = crate::worker::ExecutionFacility::install_global(self.clock())?;
        self.execution_facility = Some(facility);
        Ok(())
    }

    /// Read-only observation of the installed worker facility, when present.
    #[must_use]
    pub fn worker_facility_view(&self) -> Option<crate::worker::FacilityView> {
        self.execution_facility
            .as_ref()
            .map(|facility| facility.view())
    }

    /// Enables deferred (non-blocking) adapter effects for every run submitted
    /// after this call. Dispatches submit into the shared queue and complete
    /// at a bounded poll; `deadline_turns` is the declared in-flight window in
    /// committed turns that the run owner enforces as a real deadline.
    #[must_use]
    pub fn with_deferred_effects(
        mut self,
        queue: Arc<std::sync::Mutex<crate::adapter::DeferredEffectQueue>>,
        deadline_turns: Option<u64>,
    ) -> Self {
        self.deferred_effects = Some((queue, deadline_turns));
        self
    }

    /// Enables deferred (non-blocking) adapter effects on an already-built
    /// runtime. Runs submitted after this call dispatch into the shared
    /// queue; existing runs keep the handler they were started with.
    pub fn enable_deferred_effects(
        &mut self,
        queue: Arc<std::sync::Mutex<crate::adapter::DeferredEffectQueue>>,
        deadline_turns: Option<u64>,
    ) {
        self.deferred_effects = Some((queue, deadline_turns));
    }

    /// The shared deferred-effect queue handle, when enabled. Settle requests
    /// and side-effect declarations go through this queue; the actual
    /// invocations execute inside the owning handlers at bounded polls.
    #[must_use]
    pub fn deferred_queue(
        &self,
    ) -> Option<Arc<std::sync::Mutex<crate::adapter::DeferredEffectQueue>>> {
        self.deferred_effects
            .as_ref()
            .map(|(queue, _)| Arc::clone(queue))
    }

    /// Installs deterministic or system monotonic time for subsequently started
    /// runs. Replay remains handler-free and clock-free.
    pub fn set_clock(&mut self, clock: crate::invocation::MonotonicClock) {
        self.repo.set_clock(clock);
    }

    /// The clock inherited by subsequently started runs. The managed effect
    /// host, its handlers and the runs share one instance.
    #[must_use]
    pub fn clock(&self) -> crate::invocation::MonotonicClock {
        self.repo.clock()
    }

    /// Whether the runtime has been shut down.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// The adapter registry, used to register deterministic model/tool adapters.
    pub fn registry_mut(&mut self) -> &mut AdapterRegistry {
        &mut self.registry
    }

    /// Read-only view of the adapter implementation registry.
    #[must_use]
    pub fn registry(&self) -> &AdapterRegistry {
        &self.registry
    }

    /// The user profile store. Editing it does not rewrite an already sealed instance.
    pub fn profiles_mut(&mut self) -> &mut crate::adapter_profile::ProfileStore {
        &mut self.profiles
    }

    /// Read-only registered profiles for canonical project persistence.
    #[must_use]
    pub fn profiles(&self) -> &crate::adapter_profile::ProfileStore {
        &self.profiles
    }

    /// The provider/model definition registry. Definitions are verified
    /// against the live adapter registry at registration.
    pub fn providers_mut(&mut self) -> &mut crate::extension::ProviderRegistry {
        &mut self.providers
    }

    /// Read-only view of the registered providers.
    #[must_use]
    pub fn providers(&self) -> &crate::extension::ProviderRegistry {
        &self.providers
    }

    /// Registers a verified tool definition for one tool implementation.
    /// Registering another definition for the same adapter id replaces the
    /// directory row; the implementation itself stays immutable in the
    /// registry.
    ///
    /// # Errors
    /// [`CompositionError`] when the definition does not bind a live tool
    /// implementation with a matching pin and digest.
    pub fn register_tool_definition(
        &mut self,
        definition: crate::extension::ToolDefinition,
    ) -> Result<(), CompositionError> {
        // Verify against the live registry before storing: a definition must
        // never describe a different implementation body than the one that
        // will actually run.
        let live = self
            .registry
            .tool_identities()
            .find(|row| row.id == definition.implementation_id)
            .ok_or_else(|| {
                CompositionError::new(
                    "tool_implementation_unknown",
                    format!(
                        "tool implementation {} is not registered",
                        definition.implementation_id
                    ),
                )
            })?;
        if live.contract_pin != definition.implementation_pin
            || live.implementation_digest != definition.implementation_digest
            || live.version != definition.implementation_version
        {
            return Err(CompositionError::new(
                "tool_implementation_mismatch",
                "definition pin/digest does not match the live implementation",
            ));
        }
        if definition
            .capabilities
            .iter()
            .filter(|token| token.as_str() != "tool_invocation")
            .any(|token| !live.capabilities.contains(token))
        {
            return Err(CompositionError::new(
                "tool_capability_not_implemented",
                "a ToolDefinition cannot declare capabilities absent from its implementation",
            ));
        }
        let key = (definition.tool_id.clone(), definition.version.clone());
        if let Some(existing) = self.tool_definition_catalog.get(&key) {
            if existing.definition_digest != definition.definition_digest {
                return Err(CompositionError::new(
                    "tool_version_conflict",
                    format!(
                        "tool {} version {} is already registered with different content",
                        definition.tool_id, definition.version
                    ),
                ));
            }
            return Ok(());
        }
        let definition = Arc::new(definition);
        let mut catalog = (*self.tool_definition_catalog).clone();
        catalog.insert(key, Arc::clone(&definition));
        self.tool_definition_catalog = Arc::new(catalog);
        let mut directory = (*self.tool_definitions).clone();
        directory
            .entry(definition.implementation_id.clone())
            .or_insert(definition);
        self.tool_definitions = Arc::new(directory);
        Ok(())
    }

    /// The verified tool definitions keyed by adapter id.
    #[must_use]
    pub fn tool_definitions(
        &self,
    ) -> &Arc<BTreeMap<String, Arc<crate::extension::ToolDefinition>>> {
        &self.tool_definitions
    }

    /// Every registered immutable ToolDefinition version in stable order.
    #[must_use]
    pub fn tool_definition_catalog(
        &self,
    ) -> &Arc<BTreeMap<(String, String), Arc<crate::extension::ToolDefinition>>> {
        &self.tool_definition_catalog
    }

    /// Full adapter call facts observed by this runtime's handlers, in call
    /// order. Rows whose run association is known carry the run id.
    #[must_use]
    pub fn adapter_calls(&self) -> Vec<crate::adapter::AdapterCall> {
        self.call_log
            .lock()
            .map(|log| log.clone())
            .unwrap_or_default()
    }

    /// Adapter call facts filtered to one run.
    #[must_use]
    pub fn adapter_calls_for_run(&self, run_id: &str) -> Vec<crate::adapter::AdapterCall> {
        self.adapter_calls()
            .into_iter()
            .filter(|call| call.run_id.as_deref() == Some(run_id))
            .collect()
    }

    /// Exact shared-tool origins of one run, in proof binding order.
    #[must_use]
    pub fn tool_origins_for_run(&self, run_id: &str) -> Vec<crate::invocation::ToolOriginProof> {
        self.origin_log.lock().map_or_else(
            |_| Vec::new(),
            |log| {
                log.iter()
                    .filter(|origin| origin.run_id == run_id)
                    .cloned()
                    .collect()
            },
        )
    }

    /// Proven observation completions of one run, in completion order.
    #[must_use]
    pub fn observations_for_run(
        &self,
        run_id: &str,
    ) -> Vec<crate::provider_adapter::ObservationProvenance> {
        self.observation_log.lock().map_or_else(
            |_| Vec::new(),
            |log| {
                log.iter()
                    .filter(|row| row.run_id == run_id)
                    .cloned()
                    .collect()
            },
        )
    }

    /// Shared profile budget snapshot across every run of this runtime.
    #[must_use]
    pub fn profile_budget_ledger(&self) -> Option<crate::adapter::ProfileBudgetLedger> {
        self.profile_ledger.lock().ok().map(|ledger| ledger.clone())
    }

    /// Installs a host-verified shared Profile position before any recovered
    /// task can submit business work.
    pub fn restore_profile_budget_ledger(
        &self,
        snapshot: &crate::adapter::ProfileBudgetLedger,
    ) -> Result<(), CompositionError> {
        let mut current = self.profile_ledger.lock().map_err(|_| {
            CompositionError::new(
                "restored_shared_budget_blocked",
                "shared Profile ledger lock is poisoned",
            )
        })?;
        *current = snapshot.clone();
        Ok(())
    }

    /// Decisions recorded by sealed profiles, in call order.
    #[must_use]
    pub fn decision_log(&self) -> Vec<crate::adapter_profile::DecisionTrace> {
        self.decision_log
            .lock()
            .map(|log| log.clone())
            .unwrap_or_default()
    }

    /// Clears recorded profile decisions. Does not touch runs.
    pub fn clear_decision_log(&mut self) {
        if let Ok(mut log) = self.decision_log.lock() {
            log.clear();
        }
    }

    /// Parks an instance whose handoff retain failed. The instance keeps its
    /// child runs and open reservations.
    pub fn hold_rejected_handoff(&mut self, instance: crate::OrchestrationInstance) {
        let id = instance.instance_id().to_owned();
        self.unreleased_handoffs.insert(id, instance);
    }

    /// Instances retained after a failed handoff, in id order.
    #[must_use]
    pub fn unreleased_handoffs(&self) -> &BTreeMap<String, crate::OrchestrationInstance> {
        &self.unreleased_handoffs
    }

    /// Lowers the experimental handoff cap. Does not evict a live instance.
    ///
    /// # Errors
    /// [`CompositionError`] when the cap is below the occupied slots.
    pub fn set_handoff_limit(&mut self, limit: usize) -> Result<(), CompositionError> {
        self.orchestration_handoffs.set_limit(limit)
    }

    /// Next facade retain fails once and returns the instance to
    /// [`Self::hold_rejected_handoff`].
    pub fn fail_next_handoff_retain(&mut self) {
        self.orchestration_handoffs.fail_next_retain();
    }

    /// Seals profile ids onto an existing instance. A second seal with a
    /// different digest is rejected. The store may change afterwards; this
    /// copy does not.
    ///
    /// # Errors
    /// [`CompositionError`] for an unknown instance, an unknown profile, a pin
    /// mismatch, or an attempt to replace an existing seal.
    pub fn seal_instance_profiles(
        &mut self,
        instance_id: &str,
        pairs: &[(&str, &str, &str)],
    ) -> Result<String, CompositionError> {
        let (component_adapters, existing, workflow, dependency_bindings) = {
            let instance = self
                .instances
                .get(instance_id)
                .ok_or_else(|| unknown_instance(instance_id))?;
            let mut adapters = BTreeMap::new();
            for binding in &instance.adapter_snapshot.bindings {
                adapters.insert(binding.component.clone(), binding.adapter_id.clone());
            }
            let definition = self.definition_exact(&instance.definition_id, &instance.version)?;
            let workflow = definition.workflow.clone();
            (
                adapters,
                instance.profile_seal.clone(),
                workflow,
                definition.skill_dependency_bindings.clone(),
            )
        };
        let provenance =
            crate::invocation::ToolProvenanceIndex::from_document(&workflow, &component_adapters);
        let admission = crate::adapter_profile::seal_profiles_with_provenance(
            &self.profiles,
            &self.registry,
            pairs,
            &component_adapters,
            &provenance,
        )?;
        validate_sealed_skill_dependencies(
            &dependency_bindings,
            &admission,
            &component_adapters,
            &self.registry,
        )?;
        if let Some(existing) = existing {
            if existing.digest != admission.digest {
                return Err(CompositionError::new(
                    "profile_swap_rejected",
                    format!(
                        "instance {instance_id} is already sealed to {}",
                        existing.digest
                    ),
                ));
            }
            return Ok(existing.digest);
        }
        let digest = admission.digest.clone();
        self.instances
            .get_mut(instance_id)
            .ok_or_else(|| unknown_instance(instance_id))?
            .profile_seal = Some(admission);
        Ok(digest)
    }

    /// Registers the deterministic built-in local adapter set and returns the
    /// sealed registry digest. Re-running is idempotent because identical
    /// re-registration is accepted by the immutable adapter registry.
    ///
    /// # Errors
    /// [`CompositionError`] when an adapter identity is malformed.
    pub fn bootstrap_builtin_adapters(&mut self) -> Result<String, CompositionError> {
        register_builtin_adapters(&mut self.registry)?;
        Ok(self.registry.adapter_digest())
    }

    /// The sealed adapter registry digest.
    #[must_use]
    pub fn adapter_digest(&self) -> String {
        self.registry.adapter_digest()
    }

    /// Closes every session and releases the underlying run stores.
    pub fn shutdown(&mut self) {
        if self.closed {
            return;
        }
        // Phase 1 — cooperative cancel: every still-running run is driven to
        // its cancelled terminal; the runs that actually reached one are
        // collected.
        let mut cancelled_runs: Vec<String> = Vec::new();
        for session in self.sessions.values_mut() {
            for run_id in &session.task_order {
                if session
                    .tasks
                    .get(run_id)
                    .is_some_and(|task| task.status == "running")
                    && self.repo.cancel_run(run_id).is_ok()
                {
                    cancelled_runs.push(run_id.clone());
                }
            }
            session.state = SessionState::Closed;
        }
        // Phase 2 — terminal cleanup: the same unified entry every other
        // terminal path uses releases each cancelled run's adapter
        // conversations. Committed evidence is never touched.
        for run_id in &cancelled_runs {
            self.release_terminal_run_resources(run_id);
        }
        self.repo.shutdown();
        self.closed = true;
    }

    fn next_seq(&mut self) -> u64 {
        self.seq_counter += 1;
        self.seq_counter
    }

    fn ensure_open(&self) -> Result<(), CompositionError> {
        if self.closed {
            return Err(CompositionError::new(
                "runtime_closed",
                "the agent runtime has been shut down",
            ));
        }
        Ok(())
    }

    fn definition_exact(
        &self,
        id: &str,
        version: &str,
    ) -> Result<&AgentDefinition, CompositionError> {
        self.definition_versions
            .get(&(id.to_owned(), version.to_owned()))
            .ok_or_else(|| {
                CompositionError::new(
                    "agent_definition_unknown",
                    format!("agent {id} {version} is not registered"),
                )
            })
    }

    /// Registers an agent definition. Re-registering the same id/version with a
    /// different digest is refused (immutability, no silent replacement).
    ///
    /// # Errors
    /// [`CompositionError`] on capacity, duplicate id with a changed digest, or
    /// an adapter binding that cannot resolve against the registry.
    pub fn register_definition(
        &mut self,
        definition: AgentDefinition,
    ) -> Result<(), CompositionError> {
        self.ensure_open()?;
        let definition_key = (definition.id.clone(), definition.version.clone());
        if !self.definition_versions.contains_key(&definition_key)
            && self.definition_versions.len() >= AGENT_MAX_DEFINITIONS
        {
            return Err(CompositionError::new(
                "agent_capacity_reached",
                format!("at most {AGENT_MAX_DEFINITIONS} definitions are retained"),
            ));
        }
        // The bindings must resolve now, so an un-admittable definition is never
        // stored. The snapshot is re-sealed per instance at instantiation.
        let requests: Vec<AdapterBindingRequest<'_>> = definition
            .adapter_bindings
            .iter()
            .map(|binding| AdapterBindingRequest {
                component: &binding.component,
                adapter_id: &binding.adapter_id,
                role: &binding.role,
            })
            .collect();
        self.registry.bind(&requests)?;
        for (component, pin) in &definition.tool_pins {
            let binding = definition
                .adapter_bindings
                .iter()
                .find(|binding| binding.component == *component && binding.role == "tool")
                .ok_or_else(|| {
                    CompositionError::new(
                        "agent_binding_rejected",
                        format!("ToolDefinition pin component {component} has no tool binding"),
                    )
                })?;
            let selected = self
                .tool_definition_catalog
                .get(&(pin.tool_id.clone(), pin.version.clone()))
                .ok_or_else(|| {
                    CompositionError::new(
                        "tool_definition_unknown",
                        format!(
                            "ToolDefinition {}@{} is not registered",
                            pin.tool_id, pin.version
                        ),
                    )
                })?;
            pin.verify(selected)?;
            if selected.implementation_id != binding.adapter_id {
                return Err(CompositionError::new(
                    "tool_definition_pin_mismatch",
                    format!(
                        "component {} binds implementation {} but its ToolDefinition uses {}",
                        binding.component, binding.adapter_id, selected.implementation_id
                    ),
                ));
            }
            for capability in selected
                .capabilities
                .iter()
                .filter(|token| token.as_str() != "tool_invocation")
            {
                if !definition.capabilities.contains(capability) {
                    return Err(CompositionError::new(
                        "tool_capability_not_granted",
                        format!(
                            "component {} requires capability {capability} that the Agent did not explicitly grant",
                            binding.component
                        ),
                    ));
                }
            }
        }
        if let Some(existing) = self.definition_versions.get(&definition_key) {
            if existing.definition_digest != definition.definition_digest {
                return Err(CompositionError::new(
                    "agent_definition_replaced",
                    format!(
                        "agent {} {} is already registered with a different digest",
                        definition.id, definition.version
                    ),
                ));
            }
        }
        self.definition_versions
            .insert(definition_key, definition.clone());
        self.definitions.insert(definition.id.clone(), definition);
        Ok(())
    }

    /// Materializes an instance of a registered definition, sealing its adapter
    /// snapshot. The instance name makes the id deterministic and unique.
    ///
    /// # Errors
    /// [`CompositionError`] on capacity, an unknown definition, a duplicate name
    /// or an adapter substitution detected while sealing.
    pub fn instantiate(
        &mut self,
        definition_id: &str,
        version: &str,
        name: &str,
    ) -> Result<String, CompositionError> {
        self.ensure_open()?;
        if self.instances.len() >= AGENT_MAX_INSTANCES {
            return Err(CompositionError::new(
                "agent_capacity_reached",
                format!("at most {AGENT_MAX_INSTANCES} instances are retained"),
            ));
        }
        // Extract everything needed by value so no immutable borrow survives
        // the &mut self calls below (registry seal, sequence allocation).
        let (definition_digest, definition_id_owned, version_owned, binding_specs) = {
            let definition = self.definition_exact(definition_id, version)?;
            (
                definition.definition_digest.clone(),
                definition.id.clone(),
                definition.version.clone(),
                definition.adapter_bindings.clone(),
            )
        };
        if name.trim().is_empty() {
            return Err(CompositionError::new(
                "agent_instance_rejected",
                "an instance name must not be empty",
            ));
        }
        let instance_id = instance_id_of(&definition_digest, name);
        if self.instances.contains_key(&instance_id) {
            return Err(CompositionError::new(
                "agent_instance_exists",
                format!("instance {name} already exists for {definition_id}"),
            ));
        }
        let requests: Vec<AdapterBindingRequest<'_>> = binding_specs
            .iter()
            .map(|binding| AdapterBindingRequest {
                component: &binding.component,
                adapter_id: &binding.adapter_id,
                role: &binding.role,
            })
            .collect();
        // Re-seal against the live registry; a swapped implementation fails here.
        let adapter_snapshot = self.registry.bind(&requests)?;
        let seq = self.next_seq();
        let instance = AgentInstanceRecord {
            instance_id: instance_id.clone(),
            name: name.to_owned(),
            definition_id: definition_id_owned,
            version: version_owned,
            definition_digest,
            adapter_snapshot,
            profile_seal: None,
            created_seq: seq,
        };
        self.instances.insert(instance_id.clone(), instance);
        Ok(instance_id)
    }

    /// Opens a new interaction session on an instance.
    ///
    /// # Errors
    /// [`CompositionError`] on capacity, an unknown instance or a duplicate name.
    pub fn open_session(
        &mut self,
        instance_id: &str,
        name: &str,
    ) -> Result<String, CompositionError> {
        self.ensure_open()?;
        let owned_instance_id = self
            .instances
            .get(instance_id)
            .ok_or_else(|| unknown_instance(instance_id))?
            .instance_id
            .clone();
        if name.trim().is_empty() {
            return Err(CompositionError::new(
                "agent_session_rejected",
                "a session name must not be empty",
            ));
        }
        let open_count = self
            .sessions
            .values()
            .filter(|session| {
                session.instance_id == owned_instance_id && session.state != SessionState::Closed
            })
            .count();
        if open_count >= AGENT_MAX_SESSIONS_PER_INSTANCE {
            return Err(CompositionError::new(
                "agent_capacity_reached",
                format!(
                    "an instance holds at most {AGENT_MAX_SESSIONS_PER_INSTANCE} open sessions"
                ),
            ));
        }
        let session_id = session_id_of(&owned_instance_id, name);
        if self.sessions.contains_key(&session_id) {
            return Err(CompositionError::new(
                "agent_session_exists",
                format!("session {name} already exists on {instance_id}"),
            ));
        }
        let seq = self.next_seq();
        let session = AgentSessionRecord {
            session_id: session_id.clone(),
            name: name.to_owned(),
            instance_id: owned_instance_id,
            state: SessionState::Open,
            conversation: Conversation::new(AGENT_MAX_CONVERSATION),
            tasks: BTreeMap::new(),
            task_order: Vec::new(),
            created_seq: seq,
            persistent: false,
            reopenable: false,
            revision: 0,
            budget_revision: 0,
            memory_versions: BTreeMap::new(),
        };
        self.sessions.insert(session_id.clone(), session);
        Ok(session_id)
    }

    /// Opens a Session that participates in the authorized persistent projection
    /// contract. The projection store is written by SessionManager after this
    /// new identity is admitted.
    pub fn open_persistent_session(
        &mut self,
        instance_id: &str,
        name: &str,
    ) -> Result<String, CompositionError> {
        let session_id = self.open_session(instance_id, name)?;
        let session = self
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| unknown_session(&session_id))?;
        session.persistent = true;
        session.reopenable = true;
        Ok(session_id)
    }

    /// Safely hibernates a persistent Session without cancelling unfinished
    /// business. Every nonterminal task must first have a durable OwnerRelease;
    /// only then is its in-memory Run registration detached for later takeover.
    pub fn hibernate_session(&mut self, session_id: &str) -> Result<(), CompositionError> {
        self.ensure_open()?;
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        if !session.persistent || !session.reopenable {
            return Err(CompositionError::new(
                "agent_session_not_persistent",
                "this Session was not opened under the persistent projection contract",
            ));
        }
        if session.state == SessionState::Closed {
            return Ok(());
        }
        let pending = session
            .task_order
            .iter()
            .filter(|run_id| {
                session
                    .tasks
                    .get(*run_id)
                    .is_some_and(|task| task.terminal.is_none())
            })
            .cloned()
            .collect::<Vec<_>>();
        for run_id in &pending {
            let view = self.repo.r32_recovery_view(run_id)?;
            if view["owner_released"] != true {
                return Err(CompositionError::new(
                    "agent_session_safe_point_required",
                    format!("Run {run_id} needs a durable OwnerRelease before Session hibernation"),
                ));
            }
        }
        for run_id in pending {
            self.repo.detach_released_run(&run_id)?;
        }
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        for task in session.tasks.values_mut() {
            if task.terminal.is_none() {
                task.status = "recovery_required";
            }
        }
        session.state = SessionState::Closed;
        Ok(())
    }

    /// Reopens the exact original Session projection. Terminal task references
    /// remain historical; unfinished tasks require explicit Run takeover before
    /// advance. No Run input or Conversation item is rewritten.
    /// Validates all `reopen_session` preconditions without mutating live
    /// Session records.
    pub(crate) fn validate_reopen_session(
        &self,
        record: &AgentSessionRecord,
    ) -> Result<(), CompositionError> {
        self.ensure_open()?;
        if !record.persistent || !record.reopenable {
            return Err(CompositionError::new(
                "persistent_session_rejected",
                "record is not reopenable persistent Session material",
            ));
        }
        self.instances
            .get(&record.instance_id)
            .ok_or_else(|| unknown_instance(&record.instance_id))?;
        if let Some(existing) = self.sessions.get(&record.session_id) {
            if existing.instance_id != record.instance_id || existing.revision > record.revision {
                return Err(CompositionError::new(
                    "persistent_session_rejected",
                    "Session identity or revision conflicts with the live record",
                ));
            }
            if existing.state != SessionState::Closed {
                return Err(CompositionError::new(
                    "persistent_session_reopen_active",
                    "an active AgentSession cannot be reopened or reset from a projection",
                ));
            }
        }
        if record
            .tasks
            .values()
            .any(|task| task.terminal.is_none() && self.repo.status_of(&task.run_id).is_ok())
        {
            return Err(CompositionError::new(
                "persistent_session_reopen_active_run",
                "unfinished Runs must be detached after OwnerRelease before reopen",
            ));
        }
        Ok(())
    }

    /// Reverts a partially staged `reopen_session` on transactional rollback.
    pub(crate) fn rollback_reopened_session(
        &mut self,
        session_id: &str,
        previous_record: Option<AgentSessionRecord>,
        added_terminal_runs: &[String],
    ) {
        for run_id in added_terminal_runs {
            self.repo.remove_read_only_run(run_id);
        }
        match previous_record {
            Some(previous) => {
                self.sessions.insert(session_id.to_owned(), previous);
            }
            None => {
                self.sessions.remove(session_id);
            }
        }
    }

    pub fn reopen_session(
        &mut self,
        mut record: AgentSessionRecord,
    ) -> Result<(), CompositionError> {
        self.validate_reopen_session(&record)?;
        record.state = SessionState::Open;
        for task in record.tasks.values_mut() {
            if task.terminal.is_none() {
                task.status = "recovery_required";
            }
        }
        self.sessions.insert(record.session_id.clone(), record);
        Ok(())
    }

    /// Updates only the last durable projection revision after a successful save.
    pub(crate) fn set_session_revision(
        &mut self,
        session_id: &str,
        revision: u64,
    ) -> Result<(), CompositionError> {
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        if revision < session.revision {
            return Err(CompositionError::new(
                "persistent_session_rejected",
                "projection revision moved backwards",
            ));
        }
        session.revision = revision;
        Ok(())
    }

    pub(crate) fn set_session_budget_revision(
        &mut self,
        session_id: &str,
        revision: u64,
    ) -> Result<(), CompositionError> {
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        if revision < session.budget_revision {
            return Err(CompositionError::new(
                "persistent_budget_rejected",
                "Profile ledger revision moved backwards",
            ));
        }
        session.budget_revision = revision;
        Ok(())
    }

    pub(crate) fn set_session_memory_versions(
        &mut self,
        session_id: &str,
        versions: BTreeMap<String, String>,
    ) -> Result<(), CompositionError> {
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        session.memory_versions = versions;
        Ok(())
    }

    /// Marks a still-open task as legally recovered into this same Repository.
    pub(crate) fn mark_task_recovered(
        &mut self,
        session_id: &str,
        run_id: &str,
    ) -> Result<(), CompositionError> {
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        let task = session.tasks.get_mut(run_id).ok_or_else(|| {
            CompositionError::new("agent_task_unknown", "recovered Run is not a Session task")
        })?;
        if task.terminal.is_none() {
            task.status = "running";
        }
        session.state = SessionState::Open;
        Ok(())
    }

    /// Submits a task to an open session: appends the explicit user input,
    /// prepares and starts a repository run driven by the instance's sealed
    /// adapter handler. The task is one run; the agent is not one INVOKE.
    ///
    /// # Errors
    /// [`CompositionError`] when the session is closed/unknown, capacity is
    /// reached, or admission/adapter verification rejects the run.
    pub fn submit_task(
        &mut self,
        session_id: &str,
        task_text: &str,
        run_id: Option<&str>,
    ) -> Result<String, CompositionError> {
        self.submit_task_with_budget(session_id, task_text, run_id, None)
    }

    /// Like [`Self::submit_task`] but attaches a shared-envelope budget
    /// override to the prepared run. The override is worker-side and may only
    /// tighten the harness document's own limits, so the sealed admission
    /// digest is unchanged.
    ///
    /// # Errors
    /// [`CompositionError`] under the same conditions as [`Self::submit_task`].
    pub fn submit_task_with_budget(
        &mut self,
        session_id: &str,
        task_text: &str,
        run_id: Option<&str>,
        runtime_budget: Option<BudgetLimits>,
    ) -> Result<String, CompositionError> {
        self.ensure_open()?;
        if task_text.trim().is_empty() {
            return Err(CompositionError::new(
                "agent_task_rejected",
                "a task must not be empty",
            ));
        }
        // Validate and extract everything by value; no borrow may survive the
        // repository calls that follow.
        let (
            instance_id,
            persistent,
            snapshot,
            workflow,
            task_input,
            profile_seal,
            capabilities,
            tool_pins,
        ) = {
            let session = self
                .sessions
                .get(session_id)
                .ok_or_else(|| unknown_session(session_id))?;
            if session.state == SessionState::Closed {
                return Err(CompositionError::new(
                    "agent_session_closed",
                    format!("session {session_id} is closed"),
                ));
            }
            if session.task_order.len() >= AGENT_MAX_TASKS_PER_SESSION {
                return Err(CompositionError::new(
                    "agent_capacity_reached",
                    format!("a session holds at most {AGENT_MAX_TASKS_PER_SESSION} tasks"),
                ));
            }
            let instance_id = session.instance_id.clone();
            let instance = self
                .instances
                .get(&instance_id)
                .ok_or_else(|| unknown_instance(&instance_id))?;
            let snapshot = instance.adapter_snapshot.clone();
            let profile_seal = instance.profile_seal.clone();
            let definition = self.definition_exact(&instance.definition_id, &instance.version)?;
            (
                instance_id.clone(),
                session.persistent,
                snapshot,
                definition.workflow.clone(),
                definition.task_input.clone(),
                profile_seal,
                definition.capabilities.clone(),
                definition.tool_pins.clone(),
            )
        };
        let mut inputs = BTreeMap::new();
        inputs.insert(task_input, task_text.to_owned());

        // Prepare through the normal sealed admission path, then override only
        // the provider-bound components with the verified adapter handler; the
        // deterministic simulator remains as the structural fallback. The
        // shared-envelope override only tightens the document budget gate.
        let run_id = self
            .repo
            .prepare_run_with_budget(&workflow, &inputs, run_id, runtime_budget)?
            .run_id;
        if persistent {
            self.start_persistent_task(&run_id, &instance_id)?;
        } else {
            let components = std::sync::Arc::new(workflow.components.clone());
            let mut handler = if profile_seal.is_some() {
                AdapterHandler::with_fallback_and_profiles(
                    &self.registry,
                    snapshot,
                    components,
                    profile_seal,
                    std::sync::Arc::clone(&self.decision_log),
                )?
            } else {
                AdapterHandler::with_fallback(&self.registry, snapshot, components)?
            };
            handler.set_tool_definitions(std::sync::Arc::clone(&self.tool_definitions));
            handler
                .set_tool_definition_catalog(std::sync::Arc::clone(&self.tool_definition_catalog));
            handler.set_component_tool_pins(tool_pins);
            handler.set_granted_capabilities(capabilities.into_iter().collect());
            handler.set_invocation_policies(&workflow)?;
            handler.attach_evidence(std::sync::Arc::clone(&self.call_log), run_id.clone());
            handler.attach_origin_evidence(std::sync::Arc::clone(&self.origin_log));
            handler.attach_observation_evidence(std::sync::Arc::clone(&self.observation_log));
            handler.attach_profile_ledger(std::sync::Arc::clone(&self.profile_ledger));
            if let Some((queue, deadline)) = &self.deferred_effects {
                handler = handler
                    .with_deferred_effects(std::sync::Arc::clone(queue), *deadline)
                    .with_host_clock(self.repo.clock());
            }
            if let Some(facility) = &self.execution_facility {
                handler = handler.with_execution_facility(std::sync::Arc::clone(facility));
            }
            self.repo
                .start_driver_with_handler(&run_id, Box::new(handler))?;
        }

        // Re-borrow the session only to record the explicit input and task row.
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        let origin = format!("input:{}", session.conversation.len() + 1);
        session
            .conversation
            .push(ConversationRole::User, task_text.to_owned(), origin);
        session.tasks.insert(
            run_id.clone(),
            TaskRecord {
                run_id: run_id.clone(),
                status: "running",
                terminal: None,
                submitted_inputs: inputs,
                result: None,
                error: None,
                delegated_from: None,
                input_snapshot: None,
            },
        );
        session.task_order.push(run_id.clone());
        session.state = SessionState::Open;
        Ok(run_id)
    }

    /// Advances a running task by at most `max_turns` reducer turns. When the
    /// run reaches a terminal outcome, its committed outputs are projected into
    /// the conversation as model/tool/error messages and the task result is set.
    ///
    /// Collaboration-owned child runs are refused here: their only legal
    /// coordinator is the owning [`crate::OrchestrationInstance`], which
    /// advances through [`Self::advance_supervised_task`].
    ///
    /// # Errors
    /// [`CompositionError`] when the task is unknown, not running, owned by a
    /// collaboration, or the repository rejects the advance.
    pub fn advance_task(
        &mut self,
        session_id: &str,
        run_id: &str,
        max_turns: u32,
    ) -> Result<TaskProgress, CompositionError> {
        self.ensure_open()?;
        self.refuse_supervised_run(run_id)?;
        self.advance_any_task(session_id, run_id, max_turns)
    }

    /// The owning collaboration's supervised advance. The named instance must
    /// be the registered owner of the run: identity and ownership are checked
    /// before any reducer turn, so a wrong session or a foreign instance is
    /// refused before execution, not after.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is not collaboration-owned, the
    /// claimed owner differs from the registered owner, or the repository
    /// rejects the advance.
    pub fn advance_supervised_task(
        &mut self,
        session_id: &str,
        run_id: &str,
        instance_id: &str,
        max_turns: u32,
    ) -> Result<TaskProgress, CompositionError> {
        self.ensure_open()?;
        let owner = self.supervised_runs.get(run_id).ok_or_else(|| {
            CompositionError::new(
                "supervised_run_unknown",
                format!("run {run_id} is not owned by any collaboration of this runtime"),
            )
        })?;
        if owner.instance_id != instance_id {
            return Err(CompositionError::new(
                "supervised_run_owner_mismatch",
                format!(
                    "run {run_id} is owned by collaboration {} rather than {instance_id}",
                    owner.instance_id
                ),
            ));
        }
        if owner.session_id != session_id {
            return Err(CompositionError::new(
                "supervised_session_mismatch",
                format!(
                    "run {run_id} lives in session {} rather than {session_id}",
                    owner.session_id
                ),
            ));
        }
        self.advance_any_task(session_id, run_id, max_turns)
    }

    /// Advances any running task of this runtime without the ownership gate.
    /// Only the two explicit entries above may call it.
    fn advance_any_task(
        &mut self,
        session_id: &str,
        run_id: &str,
        max_turns: u32,
    ) -> Result<TaskProgress, CompositionError> {
        self.ensure_task_execution(session_id, run_id)?;
        let view = self.repo.advance_run(run_id, max_turns)?;
        let terminal = view.terminal.clone();
        self.reflect_progress(session_id, run_id, terminal)?;
        Ok(TaskProgress {
            run_id: run_id.to_owned(),
            status: view.status,
            turns_driven: view.turns_driven,
            terminal: view.terminal,
            turn_cap_reached: view.turn_cap_reached,
            skill_turn_caps: view.skill_turn_caps,
            skill_turn_usage: view.skill_turn_usage,
            skill_occurrence_turn_usage: view.skill_occurrence_turn_usage,
        })
    }

    /// Refuses a collaboration-owned run by name before any work happens.
    fn refuse_supervised_run(&self, run_id: &str) -> Result<(), CompositionError> {
        if let Some(owner) = self.supervised_runs.get(run_id) {
            return Err(CompositionError::new(
                "collaboration_owned_run",
                format!(
                    "run {run_id} is owned by collaboration {}; advance it through that \
                     instance's coordinator, not through this entry",
                    owner.instance_id
                ),
            ));
        }
        Ok(())
    }

    /// Registers the collaboration ownership of one submitted child run.
    pub(crate) fn register_supervised_run(
        &mut self,
        run_id: &str,
        instance_id: &str,
        session_id: &str,
    ) {
        self.supervised_runs.insert(
            run_id.to_owned(),
            SupervisedRun {
                instance_id: instance_id.to_owned(),
                session_id: session_id.to_owned(),
            },
        );
    }

    /// The owning collaboration of one run, when collaboration-owned.
    #[must_use]
    pub fn supervisor_of(&self, run_id: &str) -> Option<&str> {
        self.supervised_runs
            .get(run_id)
            .map(|owner| owner.instance_id.as_str())
    }

    /// Registers one replaceable provider transport. This is the future
    /// real-provider access point: the transport joins the registry, and no
    /// core handler, compiler or reducer code changes. Registration is an
    /// offline declaration and never claims an external service connection.
    ///
    /// # Errors
    /// [`crate::provider::ProviderFailure`] when the identity conflicts with
    /// an existing registration under the same provider/model identity.
    pub fn register_provider_transport(
        &mut self,
        transport: std::sync::Arc<dyn crate::provider::ProviderTransport>,
    ) -> Result<(), crate::provider::ProviderFailure> {
        self.provider_transports.register(transport)
    }

    /// Binds one registered provider transport onto a real model adapter and
    /// registers it in the implementation registry. This is the execution
    /// wiring of the provider chain: after this call a user harness component
    /// can bind to `adapter_id` and every model turn of that component runs
    /// through the pinned transport with the selected protocol adapter. No
    /// core handler dispatch branch is added — the provider adapter is an
    /// ordinary [`crate::adapter::ModelAdapter`] to the handler.
    ///
    /// The adapter identity pins the transport implementation, the transport
    /// capability digest, the model version, the protocol name and the full
    /// request-conversion configuration, so admission snapshots bind exactly
    /// what will execute.
    ///
    /// # Errors
    /// [`CompositionError`] with code `provider_unknown` when no registered
    /// transport serves `(provider_id, model_id)`, and the
    /// adapter-construction errors otherwise.
    pub fn bind_provider_model(
        &mut self,
        provider_id: &str,
        model_id: &str,
        adapter_id: &str,
        version: &str,
        protocol: std::sync::Arc<dyn crate::provider_adapter::ModelProtocolAdapter>,
        config: crate::provider_adapter::ProviderModelConfig,
    ) -> Result<crate::adapter::AdapterIdentity, CompositionError> {
        let binding = self
            .provider_transports
            .bind(provider_id, model_id)
            .ok_or_else(|| {
                CompositionError::new(
                    "provider_unknown",
                    format!("no registered provider transport serves {provider_id}/{model_id}"),
                )
            })?;
        let adapter = crate::provider_adapter::ProviderTransportModelAdapter::new(
            binding, protocol, adapter_id, version, config,
        )?
        .with_observation_evidence(std::sync::Arc::clone(&self.observation_log));
        let identity = adapter.identity().clone();
        self.registry.register_model(std::sync::Arc::new(adapter))?;
        Ok(identity)
    }

    /// Read-only view of the registered provider transports.
    #[must_use]
    pub fn provider_transports(&self) -> &crate::provider::ProviderExecutionRegistry {
        &self.provider_transports
    }

    /// Attaches the Round24 live-provider ledger observation handle. The
    /// live transport itself registers through
    /// [`Self::register_provider_transport`]; this call only lets the
    /// read-only status surfaces report grant budget and receipts. No
    /// mutation, credential or endpoint may pass through here.
    pub fn attach_live_provider_ledger(
        &mut self,
        ledger: Arc<crate::provider_live::LiveRequestLedger>,
    ) {
        self.live_provider_ledger = Some(ledger);
    }

    /// Read-only Round24 live-provider status under grant
    /// `AF-R24-LIVE-GRANT-001`: the grant identity, endpoint identity, the
    /// credential *reference* status (presence only — never material), the
    /// request/cost budget and the redacted receipts. `mode` distinguishes
    /// the live grant transport from the offline fixture paths explicitly.
    #[must_use]
    pub fn live_provider_status(&self) -> serde_json::Value {
        use crate::provider_live as live;
        let registered = self
            .provider_transports
            .bind(live::GRANT_PROVIDER_ID, live::GRANT_MODEL_ID)
            .is_some();
        let ledger = self.live_provider_ledger.as_ref();
        let receipts = ledger.map_or(Vec::new(), |ledger| ledger.evidence());
        let unreported = receipts
            .iter()
            .filter(|row| row["settlement"] == "unreported_retained")
            .count();
        serde_json::json!({
            "mode": if registered { "live" } else { "offline-fixture" },
            "mode_note": if registered {
                "real authorized provider transport under the grant; requests consume the real budget"
            } else {
                "offline deterministic fixtures only; no live transport is registered"
            },
            "grant": {
                "id": live::GRANT_ID,
                "file_present": live::grant_document_present(),
                "credential_env_var": live::GRANT_CREDENTIAL_ENV,
                "credential_resolvable": live::grant_credential_present(),
                "credential_material_exposed": false,
            },
            "endpoint": {
                "scheme": "https",
                "host": live::GRANT_HOST,
                "port": live::GRANT_PORT,
                "path": live::GRANT_PATH,
                "pin": "grant constants only; harness text and model output can never set or widen it",
            },
            "provider": live::GRANT_PROVIDER_ID,
            "model": live::GRANT_MODEL_ID,
            "budget": {
                "max_executed_requests": live::GRANT_MAX_REQUESTS,
                "executed": ledger.map_or(0, |ledger| ledger.executed_requests()),
                "reserved": ledger.map_or(0, |ledger| ledger.reserved_requests()),
                "settled": ledger.map_or(0, |ledger| ledger.settled_requests()),
                "settled_cost_micro_usd_estimate": ledger.map_or(0, |ledger| ledger.settled_cost_micro_usd()),
                "unreported_retained": unreported,
            },
            "cost_note": "every cost figure is a conservative estimate against the grant price cap, never a provider bill; unreported/timeout rows keep their full reserve share until manual reconciliation",
            "receipts": receipts,
            "durable": ledger.map_or_else(
                || serde_json::json!({"durable_attachment": "none"}),
                |ledger| ledger.durable_evidence(),
            ),
        })
    }

    /// Drives a task to its terminal outcome, bounded by `max_turns` per call.
    /// This is repeated reducer advancement in the orchestration owner, never a
    /// hidden full agent loop inside one handler. Returns the final progress.
    ///
    /// # Errors
    /// [`CompositionError`] when the task cannot be advanced or the turn cap is
    /// reached before a terminal outcome.
    pub fn run_task_to_terminal(
        &mut self,
        session_id: &str,
        run_id: &str,
        max_turns: u32,
    ) -> Result<TaskProgress, CompositionError> {
        self.ensure_open()?;
        let mut guard = 0usize;
        loop {
            let progress = self.advance_task(session_id, run_id, max_turns)?;
            if progress.terminal.is_some() {
                return Ok(progress);
            }
            guard += 1;
            if guard > AGENT_MAX_TASKS_PER_SESSION {
                return Err(CompositionError::new(
                    "agent_turn_limit",
                    "task did not terminate within the bounded advancement limit",
                ));
            }
        }
    }

    /// Drives selected runs in bounded round-robin order. Automatic mode makes
    /// the local transport ready through ordinary handler polls; no Settle call,
    /// sleep, background thread or external process is involved.
    pub fn drive_runs_automatic(
        &mut self,
        run_ids: &[String],
        max_rounds: u32,
        max_turns: u32,
    ) -> Result<AutomaticDriveReport, CompositionError> {
        self.ensure_open()?;
        if run_ids.is_empty() || run_ids.len() > 64 {
            return Err(CompositionError::new(
                "automatic_drive_rejected",
                "select between one and 64 runs",
            ));
        }
        let queue = self.deferred_queue().ok_or_else(|| {
            CompositionError::new(
                "deferred_effects_disabled",
                "automatic effects are not enabled",
            )
        })?;
        if queue
            .lock()
            .map_err(|_| CompositionError::new("deferred_queue_poisoned", "queue lock poisoned"))?
            .mode()
            != crate::invocation::EffectExecutionMode::Automatic
        {
            return Err(CompositionError::new(
                "deferred_wrong_mode",
                "drive_runs_automatic requires Automatic mode",
            ));
        }
        let mut selected = BTreeSet::new();
        if run_ids.iter().any(|run| !selected.insert(run.clone())) {
            return Err(CompositionError::new(
                "automatic_drive_rejected",
                "a run may appear only once in one schedule",
            ));
        }
        // The ordinary Automatic entry never advances collaboration-owned
        // child runs: their only coordinator is the owning instance.
        for run_id in run_ids {
            if let Some(owner) = self.supervised_runs.get(run_id) {
                return Err(CompositionError::new(
                    "collaboration_owned_run",
                    format!(
                        "run {run_id} is owned by collaboration {}; drive it through that \
                         instance's coordinator, not through the automatic scheduler",
                        owner.instance_id
                    ),
                ));
            }
        }
        let max_rounds = max_rounds.clamp(1, 64);
        let max_turns = max_turns.clamp(1, 32);
        let mut report = AutomaticDriveReport {
            rounds: 0,
            progress: Vec::new(),
            pending: Vec::new(),
            finished: false,
        };
        for _ in 0..max_rounds {
            let mut round_turns = 0u64;
            let mut running = false;
            for run_id in run_ids {
                if self.repo.status_of(run_id)? != "running" {
                    continue;
                }
                running = true;
                let session_id = self
                    .sessions
                    .iter()
                    .find(|(_, session)| session.tasks.contains_key(run_id))
                    .map(|(session_id, _)| session_id.clone())
                    .ok_or_else(|| unknown_session(run_id))?;
                let progress = self.advance_task(&session_id, run_id, max_turns)?;
                round_turns = round_turns.saturating_add(progress.turns_driven);
                report.progress.push(progress);
            }
            report.rounds += 1;
            if !running
                || self
                    .repo
                    .list_runs()
                    .iter()
                    .filter(|run| selected.contains(&run.run_id))
                    .all(|run| run.status == "terminal")
            {
                break;
            }
            if round_turns == 0 {
                break;
            }
        }
        for run_id in run_ids {
            if self.repo.status_of(run_id)? == "running" {
                report.pending.extend(self.repo.pending_effects(run_id)?);
            }
        }
        report.finished = run_ids.iter().all(|run_id| {
            self.repo
                .terminal_of(run_id)
                .is_ok_and(|terminal| terminal.is_some())
        });
        Ok(report)
    }

    /// Drives every task owned by one agent session with the same bounded
    /// automatic scheduler. The tasks retain distinct runs and wakeups.
    pub fn drive_session_automatic(
        &mut self,
        session_id: &str,
        max_rounds: u32,
        max_turns: u32,
    ) -> Result<AutomaticDriveReport, CompositionError> {
        let run_ids = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?
            .task_order
            .clone();
        self.drive_runs_automatic(&run_ids, max_rounds, max_turns)
    }

    /// Compatibility entry for a caller attempting to add user input to an
    /// existing Run. It always refuses with `BLOCKED_USE_FOLLOWUP_RUN`; neither
    /// the Conversation nor the admitted Run input is mutated.
    ///
    /// To start a *new* run that carries prior committed results, use
    /// [`Self::submit_followup_task`] instead. The two paths are never conflated.
    ///
    /// # Errors
    /// [`CompositionError`] when the session is closed, has no task, the current
    /// task already reached a terminal outcome, or the input is empty.
    pub fn continue_with_input(
        &mut self,
        session_id: &str,
        input: &str,
        max_turns: u32,
    ) -> Result<TaskProgress, CompositionError> {
        let run_id = self
            .session(session_id)
            .ok_or_else(|| unknown_session(session_id))?
            .current_task()
            .map(|task| task.run_id.clone())
            .ok_or_else(|| {
                CompositionError::new(
                    "agent_task_unknown",
                    format!("session {session_id} has no task to continue"),
                )
            })?;
        self.resume_waiting_task(session_id, &run_id, input, max_turns)
    }

    /// Explicit rejection of same-Run user input. The task must belong to the
    /// live Session; use bounded `advance_task` for execution or Followup for
    /// new input. No Conversation or Run facts are changed by the refusal.
    ///
    /// # Errors
    /// [`CompositionError`] on a closed session, unknown/foreign/terminal task
    /// or empty input.
    pub fn resume_waiting_task(
        &mut self,
        session_id: &str,
        run_id: &str,
        input: &str,
        _max_turns: u32,
    ) -> Result<TaskProgress, CompositionError> {
        self.ensure_open()?;
        if input.trim().is_empty() {
            return Err(CompositionError::new(
                "agent_task_rejected",
                "continuation input must not be empty",
            ));
        }
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        if session.state == SessionState::Closed {
            return Err(CompositionError::new(
                "agent_session_closed",
                format!("session {session_id} is closed"),
            ));
        }
        let task = session.tasks.get(run_id).ok_or_else(|| {
            CompositionError::new(
                "agent_task_unknown",
                format!("run {run_id} is not owned by session {session_id}"),
            )
        })?;
        let detail = if task.status == "terminal" {
            format!(
                "run {} already reached terminal outcome {:?}; use a Followup Run",
                run_id, task.terminal
            )
        } else {
            format!(
                "run {run_id} admits no new user input; use agent.task.advance for bounded execution or agent.task.followup for new input ({WAITING_FOR_INPUT_STATUS})"
            )
        };
        Err(CompositionError::new("agent_task_not_resumable", detail))
    }

    fn build_followup_snapshot(
        session: &AgentSessionRecord,
        task_text: &str,
        prior_run_id: &str,
        prior: &TaskRecord,
        transcript_window: usize,
    ) -> TaskInputSnapshot {
        let window = session
            .conversation
            .window_view(transcript_window.max(1))
            .iter()
            .map(|message| {
                (
                    message.seq,
                    message.role.as_str().to_owned(),
                    message.content.clone(),
                )
            })
            .collect::<Vec<_>>();
        let transcript_digest = digest_hex(
            json!({
                "schema": AGENT_INPUT_SNAPSHOT_SCHEMA,
                "window": window,
            })
            .to_string()
            .as_bytes(),
        );
        // The composite bound input is self-describing and itself covered by
        // the snapshot digest, so the admitted run input is independently
        // verifiable rather than an implicit global read.
        let transcript_json = json!({
            "schema": "agent-followup-confirmed-transcript-v1",
            "digest": transcript_digest,
            "messages": &window,
        })
        .to_string();
        let bound_input = match &prior.result {
            Some(result) => {
                format!(
                    "{task_text}\n\n[follow-up of {prior_run_id}]\n{result}\n\n[confirmed transcript]\n{transcript_json}"
                )
            }
            None => {
                format!(
                    "{task_text}\n\n[follow-up of {prior_run_id}; no committed result]\n\n[confirmed transcript]\n{transcript_json}"
                )
            }
        };
        let mut snapshot = TaskInputSnapshot {
            schema: AGENT_INPUT_SNAPSHOT_SCHEMA.to_owned(),
            user_input: task_text.to_owned(),
            prior_run_id: prior_run_id.to_owned(),
            prior_result: prior.result.clone(),
            transcript_window: window,
            transcript_digest,
            snapshot_digest: String::new(),
            bound_at_seq: session.conversation.len() as u64,
            bound_input,
            memory_versions: session.memory_versions.clone(),
        };
        snapshot.snapshot_digest = digest_hex(snapshot.canonical_json().to_string().as_bytes());
        snapshot
    }

    /// Starts a **new follow-up run** in the same session. Unlike a same-run
    /// resume, this allocates a fresh run id and store and binds the prior
    /// session facts through an explicit, immutable [`TaskInputSnapshot`]:
    /// the new user input, the prior run's committed result and a cropped
    /// transcript window, all digest-bound. No mutable global state is read.
    ///
    /// The prior run must be terminal: only committed facts are snapshotted, so
    /// a follow-up can never observe a still-mutating run.
    ///
    /// # Errors
    /// [`CompositionError`] on a closed session, unknown/foreign/non-terminal
    /// prior run, an empty task, or session capacity.
    pub fn submit_followup_task(
        &mut self,
        session_id: &str,
        task_text: &str,
        prior_run_id: &str,
        transcript_window: usize,
        run_id: Option<&str>,
    ) -> Result<(String, TaskInputSnapshot), CompositionError> {
        self.ensure_open()?;
        if task_text.trim().is_empty() {
            return Err(CompositionError::new(
                "agent_task_rejected",
                "a follow-up task must not be empty",
            ));
        }
        // Build the snapshot purely from committed session facts, extracting
        // everything by value before any &mut self call.
        let (
            instance_id,
            persistent,
            workflow,
            adapter_snapshot,
            snapshot,
            inputs,
            profile_seal,
            capabilities,
            tool_pins,
        ) = {
            let session = self
                .sessions
                .get(session_id)
                .ok_or_else(|| unknown_session(session_id))?;
            if session.state == SessionState::Closed {
                return Err(CompositionError::new(
                    "agent_session_closed",
                    format!("session {session_id} is closed"),
                ));
            }
            if session.task_order.len() >= AGENT_MAX_TASKS_PER_SESSION {
                return Err(CompositionError::new(
                    "agent_capacity_reached",
                    format!("a session holds at most {AGENT_MAX_TASKS_PER_SESSION} tasks"),
                ));
            }
            let prior = session.tasks.get(prior_run_id).ok_or_else(|| {
                CompositionError::new(
                    "agent_task_unknown",
                    format!(
                        "prior run {prior_run_id} is not owned by session {session_id}; \
                         cross-session snapshot references are rejected"
                    ),
                )
            })?;
            if prior.status != "terminal" {
                return Err(CompositionError::new(
                    "agent_snapshot_rejected",
                    format!(
                        "prior run {prior_run_id} is not terminal; only committed facts \
                         can be bound into a follow-up snapshot"
                    ),
                ));
            }
            let instance_id = session.instance_id.clone();
            let instance = self
                .instances
                .get(&instance_id)
                .ok_or_else(|| unknown_instance(&instance_id))?;
            let adapter_snapshot = instance.adapter_snapshot.clone();
            let profile_seal = instance.profile_seal.clone();
            let definition = self.definition_exact(&instance.definition_id, &instance.version)?;
            let snapshot = Self::build_followup_snapshot(
                session,
                task_text,
                prior_run_id,
                prior,
                transcript_window,
            );
            let mut inputs = BTreeMap::new();
            inputs.insert(definition.task_input.clone(), snapshot.bound_input.clone());
            (
                instance_id.clone(),
                session.persistent,
                definition.workflow.clone(),
                adapter_snapshot,
                snapshot,
                inputs,
                profile_seal,
                definition.capabilities.clone(),
                definition.tool_pins.clone(),
            )
        };

        // Start the new run through the same sealed admission path as a first task.
        let new_run_id = self.repo.prepare_run(&workflow, &inputs, run_id)?.run_id;
        if persistent {
            self.start_persistent_task(&new_run_id, &instance_id)?;
        } else {
            let components = Arc::new(workflow.components.clone());
            let mut handler = if profile_seal.is_some() {
                AdapterHandler::with_fallback_and_profiles(
                    &self.registry,
                    adapter_snapshot,
                    components,
                    profile_seal,
                    Arc::clone(&self.decision_log),
                )?
            } else {
                AdapterHandler::with_fallback(&self.registry, adapter_snapshot, components)?
            };
            handler.set_tool_definitions(Arc::clone(&self.tool_definitions));
            handler.set_tool_definition_catalog(Arc::clone(&self.tool_definition_catalog));
            handler.set_component_tool_pins(tool_pins);
            handler.set_granted_capabilities(capabilities.into_iter().collect());
            handler.set_invocation_policies(&workflow)?;
            handler.attach_evidence(Arc::clone(&self.call_log), new_run_id.clone());
            handler.attach_origin_evidence(Arc::clone(&self.origin_log));
            handler.attach_observation_evidence(Arc::clone(&self.observation_log));
            handler.attach_profile_ledger(Arc::clone(&self.profile_ledger));
            if let Some((queue, deadline)) = &self.deferred_effects {
                handler = handler
                    .with_deferred_effects(Arc::clone(queue), *deadline)
                    .with_host_clock(self.repo.clock());
            }
            if let Some(facility) = &self.execution_facility {
                handler = handler.with_execution_facility(Arc::clone(facility));
            }
            self.repo
                .start_driver_with_handler(&new_run_id, Box::new(handler))?;
        }

        // Record the explicit input, the snapshot and the new task row.
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        let origin = format!("input:{}", session.conversation.len() + 1);
        session
            .conversation
            .push(ConversationRole::User, task_text.to_owned(), origin);
        session.tasks.insert(
            new_run_id.clone(),
            TaskRecord {
                run_id: new_run_id.clone(),
                status: "running",
                terminal: None,
                submitted_inputs: inputs,
                result: None,
                error: None,
                delegated_from: None,
                input_snapshot: Some(snapshot.clone()),
            },
        );
        session.task_order.push(new_run_id.clone());
        session.state = SessionState::Open;
        Ok((new_run_id, snapshot))
    }

    /// Read-only access to a task's bound input snapshot, for evidence and
    /// verification.
    ///
    /// # Errors
    /// [`CompositionError`] when the session or task is unknown.
    pub fn snapshot_of(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<Option<&TaskInputSnapshot>, CompositionError> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        Ok(session
            .tasks
            .get(run_id)
            .and_then(|task| task.input_snapshot.as_ref()))
    }

    /// Recomputes the exact Interaction Followup snapshot from restored source
    /// and Conversation facts. Recovery never generates a new user response.
    pub(crate) fn interaction_followup_snapshot(
        &self,
        session_id: &str,
        response: &str,
        source_run: &str,
        transcript_window: usize,
    ) -> Result<(TaskInputSnapshot, BTreeMap<String, String>), CompositionError> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        if !session.persistent || session.state != SessionState::Open {
            return Err(CompositionError::new(
                "interaction_session_rejected",
                "a persistent open original Session is required",
            ));
        }
        let prior = session
            .tasks
            .get(source_run)
            .ok_or_else(|| CompositionError::new("agent_task_unknown", source_run.to_owned()))?;
        if prior.status != "terminal" || prior.terminal.as_deref() != Some("succeeded") {
            return Err(CompositionError::new(
                "interaction_request_closed",
                "only a successful terminal source can bind an Interaction Followup",
            ));
        }
        let snapshot =
            Self::build_followup_snapshot(session, response, source_run, prior, transcript_window);
        let instance = self
            .instances
            .get(&session.instance_id)
            .ok_or_else(|| unknown_instance(&session.instance_id))?;
        let definition = self.definition_exact(&instance.definition_id, &instance.version)?;
        let inputs =
            BTreeMap::from([(definition.task_input.clone(), snapshot.bound_input.clone())]);
        Ok((snapshot, inputs))
    }

    /// Reattaches a deterministic Interaction Followup whose Store was created
    /// before its Session consumption projection was saved. The caller still
    /// has to perform the ordinary R32 host-exit takeover before any advance.
    pub(crate) fn attach_interaction_followup_recovery(
        &mut self,
        session_id: &str,
        run_id: &str,
        snapshot: TaskInputSnapshot,
        inputs: BTreeMap<String, String>,
    ) -> Result<(), CompositionError> {
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        if !session.persistent || session.state != SessionState::Open {
            return Err(CompositionError::new(
                "interaction_session_rejected",
                "a persistent open original Session is required",
            ));
        }
        if session.tasks.contains_key(run_id) {
            return Err(CompositionError::new(
                "interaction_followup_conflict",
                "the deterministic Followup task is already attached",
            ));
        }
        if snapshot.prior_run_id.is_empty()
            || !session.tasks.contains_key(&snapshot.prior_run_id)
            || session.task_order.len() >= AGENT_MAX_TASKS_PER_SESSION
        {
            return Err(CompositionError::new(
                "interaction_followup_conflict",
                "Followup source or Session capacity is invalid",
            ));
        }
        let origin = format!("input:{}", session.conversation.len() + 1);
        session
            .conversation
            .push(ConversationRole::User, snapshot.user_input.clone(), origin);
        session.tasks.insert(
            run_id.to_owned(),
            TaskRecord {
                run_id: run_id.to_owned(),
                status: "recovery_required",
                terminal: None,
                submitted_inputs: inputs,
                result: None,
                error: None,
                delegated_from: None,
                input_snapshot: Some(snapshot),
            },
        );
        session.task_order.push(run_id.to_owned());
        Ok(())
    }

    /// Restores an already-terminal deterministic Interaction Followup without
    /// issuing a new owner or calling a business handler.
    pub(crate) fn restore_interaction_followup_terminal(
        &mut self,
        session_id: &str,
        run_id: &str,
    ) -> Result<TaskInputSnapshot, CompositionError> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        let snapshot = session
            .tasks
            .get(run_id)
            .and_then(|task| task.input_snapshot.clone())
            .ok_or_else(|| {
                CompositionError::new(
                    "interaction_followup_conflict",
                    "terminal Followup has no bound input snapshot",
                )
            })?;
        let instance_id = session.instance_id.clone();
        let (_, handler) = self.persistent_execution(&instance_id, run_id)?;
        let restored = self.repo.restore_terminal_read_only(run_id, handler)?;
        if restored["handler_calls"] != 0 {
            return Err(CompositionError::new(
                "r32_read_only_replay_mismatch",
                "terminal Interaction restoration invoked a business handler",
            ));
        }
        let terminal = self.repo.terminal_of(run_id)?;
        self.reflect_progress(session_id, run_id, terminal)?;
        Ok(snapshot)
    }

    /// Requests cooperative cancellation of a running task. The reducer cancel
    /// path is used; no new business call starts after the request.
    ///
    /// # Errors
    /// [`CompositionError`] when the task is unknown or cannot be cancelled.
    pub fn cancel_task(
        &mut self,
        session_id: &str,
        run_id: &str,
    ) -> Result<TaskProgress, CompositionError> {
        self.ensure_open()?;
        self.refuse_supervised_run(run_id)?;
        self.cancel_any_task(session_id, run_id)
    }

    /// The owning collaboration's supervised cancel. Only the registered
    /// owner instance may cancel its child run; the cancel request, budget
    /// settlement and cleanup flow through the actual owner.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is not collaboration-owned or the
    /// claimed owner/session does not match the registry.
    pub fn cancel_supervised_task(
        &mut self,
        session_id: &str,
        run_id: &str,
        instance_id: &str,
    ) -> Result<TaskProgress, CompositionError> {
        self.ensure_open()?;
        let owner = self.supervised_runs.get(run_id).ok_or_else(|| {
            CompositionError::new(
                "supervised_run_unknown",
                format!("run {run_id} is not owned by any collaboration of this runtime"),
            )
        })?;
        if owner.instance_id != instance_id {
            return Err(CompositionError::new(
                "supervised_run_owner_mismatch",
                format!(
                    "run {run_id} is owned by collaboration {} rather than {instance_id}",
                    owner.instance_id
                ),
            ));
        }
        if owner.session_id != session_id {
            return Err(CompositionError::new(
                "supervised_session_mismatch",
                format!(
                    "run {run_id} lives in session {} rather than {session_id}",
                    owner.session_id
                ),
            ));
        }
        self.cancel_any_task(session_id, run_id)
    }

    fn cancel_any_task(
        &mut self,
        session_id: &str,
        run_id: &str,
    ) -> Result<TaskProgress, CompositionError> {
        self.ensure_task_execution(session_id, run_id)?;
        let view = self.repo.cancel_run(run_id)?;
        let terminal = view.terminal.clone();
        {
            let session = self
                .sessions
                .get_mut(session_id)
                .ok_or_else(|| unknown_session(session_id))?;
            session.conversation.push(
                ConversationRole::System,
                "task cancelled".to_owned(),
                "system".to_owned(),
            );
        }
        self.reflect_progress(session_id, run_id, terminal)?;
        Ok(TaskProgress {
            run_id: run_id.to_owned(),
            status: view.status,
            turns_driven: view.turns_driven,
            terminal: view.terminal,
            turn_cap_reached: view.turn_cap_reached,
            skill_turn_caps: view.skill_turn_caps,
            skill_turn_usage: view.skill_turn_usage,
            skill_occurrence_turn_usage: view.skill_occurrence_turn_usage,
        })
    }

    /// Queues one owner-delivered completion for a pending deferred effect of
    /// one task. The run must belong to the session; the delivery is validated
    /// against the run's dispatch records, and a refused delivery is recorded
    /// as evidence without touching the journal.
    ///
    /// # Errors
    /// [`CompositionError`] when the session or task is unknown, the run is
    /// foreign to the session, or the repository rejects the delivery.
    pub fn deliver_effect(
        &mut self,
        session_id: &str,
        run_id: &str,
        invocation_id: &str,
        output: Option<String>,
        failure: Option<String>,
    ) -> Result<CompletionReceipt, CompositionError> {
        self.ensure_open()?;
        self.ensure_session_task(session_id, run_id)?;
        let receipt =
            self.repo
                .deliver_effect_completion(run_id, invocation_id, output, failure)?;
        Ok(receipt)
    }

    /// Pending deferred effects of one task, derived from the run's dispatch
    /// records. Pending state is the run owner's own bookkeeping, never
    /// handler-derived.
    ///
    /// # Errors
    /// [`CompositionError`] when the session or task is unknown, the run is
    /// foreign to the session, or the run is not running.
    pub fn pending_effects(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<Vec<PendingEffectView>, CompositionError> {
        self.ensure_open()?;
        self.ensure_session_task(session_id, run_id)?;
        self.repo.pending_effects(run_id)
    }

    /// Every owner delivery classification of one task, including refusals.
    ///
    /// # Errors
    /// Same as [`Self::pending_effects`].
    pub fn effect_delivery_log(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<Vec<DeliveryRecord>, CompositionError> {
        self.ensure_open()?;
        self.ensure_session_task(session_id, run_id)?;
        self.repo.effect_delivery_log(run_id)
    }

    /// Explicitly closes the mandatory recovery of one Unknown (lost) attempt
    /// of one task. The follow-up attempt is then scheduled by the reducer's
    /// own retry decision under its attempt budget, never by this call.
    ///
    /// # Errors
    /// [`CompositionError`] when the session or task is unknown, the run is
    /// foreign to the session, or the recovery fact is rejected.
    pub fn resolve_effect_recovery(
        &mut self,
        session_id: &str,
        run_id: &str,
        occurrence_key: &str,
        attempt: u32,
    ) -> Result<bool, CompositionError> {
        self.ensure_open()?;
        self.ensure_session_task(session_id, run_id)?;
        self.repo
            .resolve_effect_recovery(run_id, occurrence_key, attempt)
    }

    /// Locates the agent session that owns a run. The workbench names only
    /// the run: the run's owning session is looked up, never guessed.
    fn session_owning_run(&self, run_id: &str) -> Result<&AgentSessionRecord, CompositionError> {
        self.sessions
            .values()
            .find(|session| session.tasks.contains_key(run_id))
            .ok_or_else(|| {
                CompositionError::new(
                    "agent_task_unknown",
                    format!("run {run_id} is not owned by any session of this runtime"),
                )
            })
    }

    /// Pending deferred effects of one run, located across sessions.
    ///
    /// # Errors
    /// [`CompositionError`] when no session of this runtime owns the run or
    /// the run is not running.
    pub fn pending_effects_for_run(
        &self,
        run_id: &str,
    ) -> Result<Vec<PendingEffectView>, CompositionError> {
        let session = self.session_owning_run(run_id)?;
        self.repo.pending_effects(run_id)?;
        let _ = session;
        self.repo.pending_effects(run_id)
    }

    /// Queues one owner-delivered completion for one run, located across
    /// sessions.
    ///
    /// # Errors
    /// [`CompositionError`] when no session owns the run or the delivery is
    /// rejected.
    pub fn deliver_effect_for_run(
        &mut self,
        run_id: &str,
        invocation_id: &str,
        output: Option<String>,
        failure: Option<String>,
    ) -> Result<CompletionReceipt, CompositionError> {
        self.session_owning_run(run_id)?;
        self.repo
            .deliver_effect_completion(run_id, invocation_id, output, failure)
    }

    /// Every owner delivery classification of one run, located across
    /// sessions.
    ///
    /// # Errors
    /// [`CompositionError`] when no session owns the run or the run is not
    /// running.
    pub fn effect_delivery_log_for_run(
        &self,
        run_id: &str,
    ) -> Result<Vec<DeliveryRecord>, CompositionError> {
        self.session_owning_run(run_id)?;
        self.repo.effect_delivery_log(run_id)
    }

    /// Checked manual/test source submission for Studio. The caller must pin
    /// the request digest; Automatic transports reject both public sources.
    pub fn deliver_checked_effect_for_run(
        &mut self,
        run_id: &str,
        invocation_id: &str,
        request_digest: &str,
        completion_token: &str,
        completion: crate::invocation::OwnerCompletion,
    ) -> Result<CompletionReceipt, CompositionError> {
        self.ensure_open()?;
        self.session_owning_run(run_id)?;
        self.repo.deliver_effect_completion_checked(
            run_id,
            invocation_id,
            request_digest,
            completion_token,
            completion,
        )
    }

    /// Time decisions remain queryable after terminal finalization.
    pub fn effect_time_decisions_for_run(
        &self,
        run_id: &str,
    ) -> Result<Vec<crate::TimeDecisionRecord>, CompositionError> {
        self.session_owning_run(run_id)?;
        self.repo.effect_time_decisions(run_id)
    }

    /// Explicitly closes the mandatory recovery of one Unknown attempt of one
    /// run, located across sessions.
    ///
    /// # Errors
    /// [`CompositionError`] when no session owns the run or the recovery
    /// fact is rejected.
    pub fn resolve_effect_recovery_for_run(
        &mut self,
        run_id: &str,
        occurrence_key: &str,
        attempt: u32,
    ) -> Result<bool, CompositionError> {
        self.session_owning_run(run_id)?;
        self.repo
            .resolve_effect_recovery(run_id, occurrence_key, attempt)
    }

    /// Validates that the session exists and owns the run.
    fn ensure_session_task(&self, session_id: &str, run_id: &str) -> Result<(), CompositionError> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        if !session.tasks.contains_key(run_id) {
            return Err(CompositionError::new(
                "agent_task_unknown",
                format!("run {run_id} is not owned by session {session_id}"),
            ));
        }
        Ok(())
    }

    /// Execution requires ownership, an open Session and an already-attached
    /// current Owner. A projection reopen never makes recovery optional.
    fn ensure_task_execution(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<(), CompositionError> {
        self.ensure_session_task(session_id, run_id)?;
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        if session.state == SessionState::Closed {
            return Err(CompositionError::new(
                "agent_session_closed",
                format!("session {session_id} is closed"),
            ));
        }
        let task = session.tasks.get(run_id).expect("checked Session task");
        if task.status == "recovery_required" {
            return Err(CompositionError::new(
                "agent_task_recovery_required",
                format!("run {run_id} requires agent.task.recover before advance or cancel"),
            ));
        }
        Ok(())
    }

    /// Closes a session, cancelling any still-running task and rejecting later
    /// submissions. The run stores remain in the repository for replay/evidence;
    /// the session simply releases its references and stops accepting work.
    ///
    /// # Errors
    /// [`CompositionError`] when the session is unknown.
    pub fn close_session(&mut self, session_id: &str) -> Result<(), CompositionError> {
        self.ensure_open()?;
        let (running, persistent, tasks) = {
            let session = self
                .sessions
                .get(session_id)
                .ok_or_else(|| unknown_session(session_id))?;
            if session.persistent
                && session
                    .tasks
                    .values()
                    .any(|task| task.status == "recovery_required")
            {
                return Err(CompositionError::new(
                    "agent_task_recovery_required",
                    "recover or hibernate detached Runs before ordinary Session close",
                ));
            }
            let running = session
                .task_order
                .iter()
                .filter(|run_id| {
                    session
                        .tasks
                        .get(*run_id)
                        .is_some_and(|task| task.status == "running")
                })
                .cloned()
                .collect::<Vec<_>>();
            (running, session.persistent, session.task_order.clone())
        };
        for run_id in running {
            // Project successful cancellation before the persistent Session is
            // saved; a terminal-cancelled Run must not reappear as recoverable.
            if let Ok(view) = self.repo.cancel_run(&run_id) {
                self.reflect_progress(session_id, &run_id, view.terminal.clone())?;
            }
        }
        if persistent {
            for run_id in tasks {
                // Idempotent, single-Run release; no global Worker or Repository
                // shutdown is implied by closing this AgentSession.
                self.repo.close_execution_owner(&run_id)?;
            }
        }
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        session.state = SessionState::Closed;
        Ok(())
    }

    /// Delegates a task from one session to an instance (typically another
    /// agent). The handoff runs through the same admission path and records full
    /// provenance including the budget owner. No agent can bypass the compiler.
    ///
    /// # Errors
    /// [`CompositionError`] when the source/target are unknown or the delegated
    /// run is rejected.
    #[allow(clippy::too_many_arguments)]
    pub fn delegate(
        &mut self,
        source_session: &str,
        source_run: Option<&str>,
        target_instance: &str,
        task_text: &str,
        budget: Value,
        max_turns: u32,
    ) -> Result<DelegationRecord, CompositionError> {
        self.ensure_open()?;
        // Validate the source session exists and is open.
        {
            let source = self
                .sessions
                .get(source_session)
                .ok_or_else(|| unknown_session(source_session))?;
            if source.state == SessionState::Closed {
                return Err(CompositionError::new(
                    "agent_session_closed",
                    format!("source session {source_session} is closed"),
                ));
            }
        }
        let target_session = self.peer_session_for(target_instance)?;
        // The delegation envelope is evidence on the record and a real
        // pre-dispatch constraint: parse it into worker-side limits that can
        // only tighten the harness document's own gate.
        let runtime_budget = Some(BudgetLimits::parse_collaboration_envelope(&budget)?);
        let target_run =
            self.submit_task_with_budget(&target_session, task_text, None, runtime_budget)?;
        let progress = self.run_task_to_terminal(&target_session, &target_run, max_turns)?;
        let (result, error) = self.task_outcome(&target_session, &target_run)?;
        let seq = self.delegations.len() as u64 + 1;
        let record = DelegationRecord {
            seq,
            source_session: source_session.to_owned(),
            source_run: source_run.map(str::to_owned),
            target_instance: target_instance.to_owned(),
            target_session,
            target_run,
            input: task_text.to_owned(),
            result,
            error,
            budget,
        };
        self.delegations.push(record.clone());
        // Surface the terminal status honestly even when the delegated task failed.
        if progress.terminal.is_none() {
            return Err(CompositionError::new(
                "agent_delegation_unterminated",
                "delegated task did not reach a terminal outcome",
            ));
        }
        Ok(record)
    }

    /// Submits a delegated task through the normal admission path but returns
    /// immediately after the run is prepared and bootstrapped, **without**
    /// driving it to a terminal outcome. This is the bounded primitive used by
    /// the steppable orchestration owner: every later reducer turn happens
    /// through explicit [`Self::advance_task`] calls, so no delegation hides a
    /// full agent loop. The delegation provenance record is pushed immediately
    /// with no result/error and is completed later through
    /// [`Self::refresh_delegation`].
    ///
    /// # Errors
    /// [`CompositionError`] under the same conditions as [`Self::delegate`],
    /// except that no unterminated-run error is possible because the caller is
    /// expected to advance the run afterwards.
    pub fn submit_delegation(
        &mut self,
        source_session: &str,
        target_instance: &str,
        task_text: &str,
        budget: Value,
    ) -> Result<DelegationSubmission, CompositionError> {
        self.ensure_open()?;
        {
            let source = self
                .sessions
                .get(source_session)
                .ok_or_else(|| unknown_session(source_session))?;
            if source.state == SessionState::Closed {
                return Err(CompositionError::new(
                    "agent_session_closed",
                    format!("source session {source_session} is closed"),
                ));
            }
        }
        let target_session = self.peer_session_for(target_instance)?;
        self.submit_delegation_to_session(
            source_session,
            target_instance,
            &target_session,
            task_text,
            budget,
        )
    }

    /// Submits to one caller-selected session after proving that it belongs to
    /// the named target instance and is open. Orchestration uses this internal
    /// path so a collaboration cannot accidentally submit into another
    /// collaboration's earlier session on the same agent instance.
    pub(crate) fn submit_delegation_to_session(
        &mut self,
        source_session: &str,
        target_instance: &str,
        target_session: &str,
        task_text: &str,
        budget: Value,
    ) -> Result<DelegationSubmission, CompositionError> {
        self.submit_delegation_to_session_with_run_id(
            source_session,
            target_instance,
            target_session,
            task_text,
            budget,
            None,
        )
    }

    /// Submits a delegation bound to an explicit deterministic `child_run_id`
    /// when durable multi-agent collaboration is active.
    pub(crate) fn submit_delegation_to_session_with_run_id(
        &mut self,
        source_session: &str,
        target_instance: &str,
        target_session: &str,
        task_text: &str,
        budget: Value,
        explicit_run_id: Option<&str>,
    ) -> Result<DelegationSubmission, CompositionError> {
        self.ensure_open()?;
        {
            let source = self
                .sessions
                .get(source_session)
                .ok_or_else(|| unknown_session(source_session))?;
            if source.state == SessionState::Closed {
                return Err(CompositionError::new(
                    "agent_session_closed",
                    format!("source session {source_session} is closed"),
                ));
            }
        }
        if !self.instances.contains_key(target_instance) {
            return Err(unknown_instance(target_instance));
        }
        {
            let target = self
                .sessions
                .get(target_session)
                .ok_or_else(|| unknown_session(target_session))?;
            if target.instance_id != target_instance {
                return Err(CompositionError::new(
                    "agent_delegation_target_rejected",
                    format!(
                        "target session {target_session} belongs to instance {} rather than {target_instance}",
                        target.instance_id
                    ),
                ));
            }
            if target.state != SessionState::Open {
                return Err(CompositionError::new(
                    "agent_delegation_target_unavailable",
                    format!(
                        "target session {target_session} is {} rather than open",
                        target.state.as_str()
                    ),
                ));
            }
        }
        let runtime_budget = Some(BudgetLimits::parse_collaboration_envelope(&budget)?);
        let target_run = self.submit_task_with_budget(
            target_session,
            task_text,
            explicit_run_id,
            runtime_budget,
        )?;
        let seq = self.delegations.len() as u64 + 1;
        self.delegations.push(DelegationRecord {
            seq,
            source_session: source_session.to_owned(),
            source_run: None,
            target_instance: target_instance.to_owned(),
            target_session: target_session.to_owned(),
            target_run: target_run.clone(),
            input: task_text.to_owned(),
            result: None,
            error: None,
            budget,
        });
        Ok(DelegationSubmission {
            seq,
            target_session: target_session.to_owned(),
            target_run,
        })
    }

    /// Ensures a persistent collaboration node session exists with the exact
    /// deterministic `session_id` during cross-process collaboration restore.
    pub(crate) fn ensure_collaboration_node_session(
        &mut self,
        instance_id: &str,
        execution_id: &str,
        node: &str,
        expected_session_id: &str,
    ) -> Result<String, CompositionError> {
        self.ensure_open()?;
        if let Some(existing) = self.sessions.get_mut(expected_session_id) {
            if existing.instance_id != instance_id {
                return Err(CompositionError::new(
                    "r34_collab_session_mismatch",
                    format!(
                        "restored collaboration session {expected_session_id} belongs to wrong instance"
                    ),
                ));
            }
            existing.persistent = true;
            existing.reopenable = true;
            existing.state = SessionState::Open;
            return Ok(expected_session_id.to_owned());
        }
        let name = format!("orch-{execution_id}-{node}");
        let opened = self.open_persistent_session(instance_id, &name)?;
        if opened != expected_session_id {
            return Err(CompositionError::new(
                "r34_collab_session_mismatch",
                format!(
                    "re-derived node session {opened} differs from recorded {expected_session_id}"
                ),
            ));
        }
        Ok(opened)
    }

    /// Attaches one recovered (terminal read-only, active taken-over, or
    /// recovery-blocked) child Run into its collaboration node session and
    /// delegation provenance table without executing any business call.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn attach_recovered_collaboration_task(
        &mut self,
        collab_instance_id: &str,
        target_instance: &str,
        target_session: &str,
        run_id: &str,
        input_text: &str,
        status: &'static str,
        terminal: Option<String>,
        result: Option<String>,
        error: Option<String>,
        delegation_seq: u64,
        budget: Value,
    ) -> Result<(), CompositionError> {
        let instance = self
            .instances
            .get(target_instance)
            .ok_or_else(|| unknown_instance(target_instance))?
            .clone();
        let def = self
            .definitions
            .get(&instance.definition_id)
            .ok_or_else(|| {
                CompositionError::new(
                    "agent_definition_unknown",
                    format!("unknown agent definition {}", instance.definition_id),
                )
            })?
            .clone();
        let mut submitted_inputs = BTreeMap::new();
        submitted_inputs.insert(def.task_input.clone(), input_text.to_owned());
        let session = self
            .sessions
            .get_mut(target_session)
            .ok_or_else(|| unknown_session(target_session))?;
        if !session.task_order.iter().any(|id| id == run_id) {
            session.task_order.push(run_id.to_owned());
        }
        session.tasks.insert(
            run_id.to_owned(),
            TaskRecord {
                run_id: run_id.to_owned(),
                status,
                terminal,
                submitted_inputs,
                result: result.clone(),
                error: error.clone(),
                delegated_from: Some(collab_instance_id.to_owned()),
                input_snapshot: None,
            },
        );
        if !self.delegations.iter().any(|d| d.target_run == run_id) {
            self.delegations.push(DelegationRecord {
                seq: delegation_seq,
                source_session: target_session.to_owned(),
                source_run: None,
                target_instance: target_instance.to_owned(),
                target_session: target_session.to_owned(),
                target_run: run_id.to_owned(),
                input: input_text.to_owned(),
                result,
                error,
                budget,
            });
        }
        self.register_supervised_run(run_id, collab_instance_id, target_session);
        Ok(())
    }

    /// Detaches a hibernated collaboration's node sessions and released child
    /// runs without cancelling unfinished business, closing unrelated sessions,
    /// or shutting down the global Worker facility.
    pub(crate) fn detach_collaboration_resources(
        &mut self,
        sessions: &[String],
        nonterminal_runs: &[String],
    ) -> Result<(), CompositionError> {
        for run_id in nonterminal_runs {
            if self.repo.status_of(run_id).is_ok() {
                self.repo.detach_released_run(run_id)?;
            }
            self.supervised_runs.remove(run_id);
        }
        for session_id in sessions {
            if let Some(session) = self.sessions.get_mut(session_id) {
                for task in session.tasks.values_mut() {
                    if task.terminal.is_none() {
                        task.status = "recovery_required";
                    }
                }
                session.state = SessionState::Closed;
            }
        }
        Ok(())
    }

    /// Completes the delegation provenance record for one terminal target run
    /// by projecting its committed result/error into the record created by
    /// [`Self::submit_delegation`]. The factual outcome still comes from the
    /// session task row, which itself mirrors committed repository facts.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or has not terminated.
    pub fn refresh_delegation(
        &mut self,
        target_session: &str,
        target_run: &str,
    ) -> Result<(), CompositionError> {
        let (result, error) = self.task_outcome(target_session, target_run)?;
        let Some(record) = self
            .delegations
            .iter_mut()
            .find(|record| record.target_run == target_run)
        else {
            return Err(CompositionError::new(
                "agent_delegation_unknown",
                format!("no delegation record for run {target_run}"),
            ));
        };
        record.result = result;
        record.error = error;
        Ok(())
    }

    /// Returns or creates a reusable open session on an instance for delegation.
    fn peer_session_for(&mut self, instance_id: &str) -> Result<String, CompositionError> {
        if !self.instances.contains_key(instance_id) {
            return Err(unknown_instance(instance_id));
        }
        if let Some(session) = self.sessions.values().find(|session| {
            session.instance_id == instance_id && session.state == SessionState::Open
        }) {
            return Ok(session.session_id.clone());
        }
        let name = format!("peer-{}", &instance_id[..instance_id.len().min(8)]);
        self.open_session(instance_id, &name)
    }

    /// The single run-terminal resource cleanup entry. Every path that drives
    /// a run to a terminal outcome — advance, cancel, session close, runtime
    /// shutdown — funnels the adapter-owned per-run release through here, so
    /// no terminal path can forget the release. It only ever touches the
    /// named run's live adapter state: journal facts, committed evidence and
    /// registry identities are never affected.
    fn release_terminal_run_resources(&self, run_id: &str) {
        self.registry.release_run_resources(run_id);
    }

    /// Projects a run's committed facts back into the session after an advance.
    fn reflect_progress(
        &mut self,
        session_id: &str,
        run_id: &str,
        terminal: Option<String>,
    ) -> Result<(), CompositionError> {
        self.ensure_session_task(session_id, run_id)?;
        // Update the task row from repository facts.
        let is_terminal = terminal.is_some();
        let failed = terminal.as_deref() == Some("failed");
        let repository_status = self.repo.status_of(run_id)?;
        let task_status: &'static str = if is_terminal {
            "terminal"
        } else if repository_status == "commit_blocked" {
            "commit_blocked"
        } else {
            "running"
        };
        let result_name = if is_terminal {
            let instance = self
                .instances
                .get(
                    &self
                        .sessions
                        .get(session_id)
                        .ok_or_else(|| unknown_session(session_id))?
                        .instance_id,
                )
                .ok_or_else(|| unknown_instance("task-instance"))?;
            Some(
                self.definition_exact(&instance.definition_id, &instance.version)?
                    .result_output
                    .clone(),
            )
        } else {
            None
        };
        if is_terminal {
            // Terminal resource lifecycle: the run's provider conversations
            // are released. Committed journal facts, call evidence and old
            // run bindings are never touched by this release.
            self.release_terminal_run_resources(run_id);
        }
        let session = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        let task = session
            .tasks
            .get_mut(run_id)
            .ok_or_else(|| CompositionError::new("agent_task_unknown", run_id.to_owned()))?;
        task.status = task_status;
        task.terminal = terminal;
        if !is_terminal {
            session.state = SessionState::Waiting;
            return Ok(());
        }
        session.state = SessionState::Open;

        // Read committed outputs and project them as legal conversation facts.
        let (outputs, results) = self.repo.outputs(run_id)?;

        // The authoritative task result is derived directly from committed
        // repository facts, not from conversation message ordering: prefer the
        // declared workflow result, else the last reducer-bound output.
        let workflow_result_value = result_name.as_ref().and_then(|name| {
            results
                .iter()
                .find(|result| result.name == *name)
                .and_then(|result| result.value.clone())
        });
        let last_bound_value = outputs.last().map(|output| output.value.clone());
        let task_result = workflow_result_value.clone().or(last_bound_value);

        // Project every bound output into the conversation as a model/tool fact.
        let workflow_result_already_projected = workflow_result_value
            .as_ref()
            .is_some_and(|value| outputs.iter().any(|output| output.value == *value));
        for output in outputs {
            let role = if output.value.contains("obs=") {
                ConversationRole::Tool
            } else {
                ConversationRole::Model
            };
            append_message(session, role, output.value.clone(), format!("run:{run_id}"));
        }
        if let Some(value) = &workflow_result_value
            && !workflow_result_already_projected
        {
            append_message(
                session,
                ConversationRole::Model,
                value.clone(),
                format!("run:{run_id}"),
            );
        }
        if let Some(task) = session.tasks.get_mut(run_id) {
            task.result = task_result;
            if failed {
                task.error = Some("run reached a failed terminal outcome".to_owned());
            }
        }
        Ok(())
    }

    fn task_outcome(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<(Option<String>, Option<String>), CompositionError> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        let task = session
            .tasks
            .get(run_id)
            .ok_or_else(|| CompositionError::new("agent_task_unknown", run_id.to_owned()))?;
        Ok((task.result.clone(), task.error.clone()))
    }

    /// A registered definition by id.
    #[must_use]
    pub fn definition(&self, id: &str) -> Option<&AgentDefinition> {
        self.definitions.get(id)
    }

    /// A materialized instance.
    #[must_use]
    pub fn instance(&self, id: &str) -> Option<&AgentInstanceRecord> {
        self.instances.get(id)
    }

    /// Finds an instance by the human-friendly name supplied at instantiation.
    #[must_use]
    pub fn instance_by_name(&self, name: &str) -> Option<&AgentInstanceRecord> {
        self.instances
            .values()
            .find(|instance| instance.name == name)
    }

    /// Exact ToolDefinition Pin selected by one historical Instance component.
    pub fn tool_pin_for_instance(
        &self,
        instance_id: &str,
        component: &str,
    ) -> Result<Option<crate::extension::ToolDefinitionPin>, CompositionError> {
        let instance = self
            .instances
            .get(instance_id)
            .ok_or_else(|| unknown_instance(instance_id))?;
        let definition = self.definition_exact(&instance.definition_id, &instance.version)?;
        Ok(definition.tool_pins.get(component).cloned())
    }

    /// Every instance materialized from one definition id, in stable id order.
    pub fn instances_of_definition(
        &self,
        definition_id: &str,
    ) -> impl Iterator<Item = &AgentInstanceRecord> {
        self.instances
            .values()
            .filter(move |instance| instance.definition_id == definition_id)
    }

    fn start_persistent_task(
        &mut self,
        run_id: &str,
        instance_id: &str,
    ) -> Result<(), CompositionError> {
        let (authority, run_root) = self.persistent_context.clone().ok_or_else(|| {
            CompositionError::new(
                "persistent_session_not_enabled",
                "the host has not enabled the fixed persistent Session Store",
            )
        })?;
        let (_, handler) = self.persistent_execution(instance_id, run_id)?;
        let owner = authority.new_owner_id("agent-initial");
        let grant = authority.issue_grant(
            &run_root,
            run_id,
            self.repo.historical_access_context(),
            "execute_initial",
            &owner,
        )?;
        self.repo
            .start_driver_with_handler_r32(run_id, handler, &authority, &grant)?;
        Ok(())
    }

    /// Builds a strict, recoverable execution closure from the exact historical
    /// definition/version and implementation pins of one reusable Instance.
    /// This is a plain persistent Run builder, not an AgentSession task and not
    /// a second execution authority. Profile-bearing recovery additionally
    /// requires the verified shared-ledger snapshot installed by the host.
    pub fn persistent_execution(
        &self,
        instance_id: &str,
        run_id: &str,
    ) -> Result<(WorkflowDocument, AdapterHandler), CompositionError> {
        self.ensure_open()?;
        let instance = self
            .instances
            .get(instance_id)
            .ok_or_else(|| unknown_instance(instance_id))?;
        let definition = self.definition_exact(&instance.definition_id, &instance.version)?;
        let (registry, snapshot) = self
            .registry
            .exact_subset(&instance.adapter_snapshot.bindings)?;
        let mut selected_tools = definition
            .tool_pins
            .values()
            .map(|pin| (pin.tool_id.clone(), pin.version.clone()))
            .collect::<std::collections::BTreeSet<_>>();
        for binding in snapshot
            .bindings
            .iter()
            .filter(|binding| binding.role == "tool")
        {
            if let Some(definition) = self.tool_definitions.get(&binding.adapter_id) {
                selected_tools.insert((definition.tool_id.clone(), definition.version.clone()));
            }
        }
        let tool_catalog = Arc::new(
            self.tool_definition_catalog
                .iter()
                .filter(|(key, _)| selected_tools.contains(*key))
                .map(|(key, definition)| (key.clone(), Arc::clone(definition)))
                .collect::<BTreeMap<_, _>>(),
        );
        let tool_defaults = Arc::new(
            self.tool_definitions
                .iter()
                .filter(|(adapter_id, _)| {
                    snapshot
                        .bindings
                        .iter()
                        .any(|binding| binding.role == "tool" && binding.adapter_id == **adapter_id)
                })
                .map(|(adapter_id, definition)| (adapter_id.clone(), Arc::clone(definition)))
                .collect::<BTreeMap<_, _>>(),
        );
        let mut handler = if let Some(admission) = instance.profile_seal.clone() {
            AdapterHandler::with_profiles(
                &registry,
                snapshot,
                Some(admission),
                Arc::clone(&self.decision_log),
            )?
        } else {
            AdapterHandler::new(&registry, snapshot)?
        };
        handler.set_tool_definitions(tool_defaults);
        handler.set_tool_definition_catalog(tool_catalog);
        handler.set_component_tool_pins(definition.tool_pins.clone());
        handler.set_granted_capabilities(definition.capabilities.iter().cloned().collect());
        handler.set_invocation_policies(&definition.workflow)?;
        handler.attach_evidence(Arc::clone(&self.call_log), run_id.to_owned());
        handler.attach_origin_evidence(Arc::clone(&self.origin_log));
        handler.attach_observation_evidence(Arc::clone(&self.observation_log));
        handler.attach_profile_ledger(Arc::clone(&self.profile_ledger));
        if let Some((queue, deadline)) = &self.deferred_effects {
            handler = handler
                .with_deferred_effects(Arc::clone(queue), *deadline)
                .with_host_clock(self.repo.clock());
        }
        if let Some(facility) = &self.execution_facility {
            handler = handler.with_execution_facility(Arc::clone(facility));
        }
        Ok((definition.workflow.clone(), handler))
    }

    /// Resolves a historical Run against restored reusable Instances without
    /// consulting a latest definition or manufacturing adapter behavior. Only
    /// an exact document and complete nonsecret closure match is admitted.
    pub fn persistent_handler_for_history(
        &self,
        document_json: &str,
        historical_closure: &Value,
        run_id: &str,
    ) -> Result<AdapterHandler, CompositionError> {
        let mut document_match = false;
        for instance_id in self.instances.keys() {
            let instance = self
                .instances
                .get(instance_id)
                .ok_or_else(|| unknown_instance(instance_id))?;
            let definition = self.definition_exact(&instance.definition_id, &instance.version)?;
            if definition.workflow.export() != document_json {
                continue;
            }
            document_match = true;
            let (_, handler) = self.persistent_execution(instance_id, run_id)?;
            let current = handler.r32_execution_closure()?;
            if &current == historical_closure {
                return Ok(handler);
            }
        }
        if document_match {
            return Err(CompositionError::new(
                "historical_dependency_digest_mismatch",
                "no restored Instance reproduces the historical Adapter/Profile/Tool/Policy closure",
            ));
        }
        Err(CompositionError::new(
            "historical_dependency_missing",
            "no restored reusable Agent Instance carries the historical workflow",
        ))
    }

    /// A session.
    #[must_use]
    pub fn session(&self, id: &str) -> Option<&AgentSessionRecord> {
        self.sessions.get(id)
    }

    /// All delegation records in submission order.
    pub fn delegations(&self) -> &[DelegationRecord] {
        &self.delegations
    }

    /// All instance ids, stable order.
    pub fn instance_ids(&self) -> impl Iterator<Item = &str> {
        self.instances.keys().map(String::as_str)
    }

    /// All session ids, stable order.
    pub fn session_ids(&self) -> impl Iterator<Item = &str> {
        self.sessions.keys().map(String::as_str)
    }

    /// The underlying run repository, for journal/replay/evidence queries.
    pub fn repository(&self) -> &RunRepository {
        &self.repo
    }

    /// SessionManager's authorized persistent-task coordinator uses the same
    /// repository; no alternate Run store is created for recovered Sessions.
    pub(crate) fn repository_mut(&mut self) -> &mut RunRepository {
        &mut self.repo
    }

    /// Read-only access to the managed orchestration handoff store.
    #[must_use]
    pub fn orchestration_handoffs(
        &self,
    ) -> &crate::collaboration_runtime::OrchestrationHandoffStore {
        &self.orchestration_handoffs
    }

    /// Mutable access to the managed orchestration handoff store.
    pub fn orchestration_handoffs_mut(
        &mut self,
    ) -> &mut crate::collaboration_runtime::OrchestrationHandoffStore {
        &mut self.orchestration_handoffs
    }

    /// Whether a collaboration that could not even enter the Handoff Store
    /// still owns this AgentSession. Retention failure must not release ownership.
    #[must_use]
    pub fn owns_unreleased_session(&self, session_id: &str) -> bool {
        self.unreleased_handoffs
            .values()
            .any(|instance| !instance.is_closed() && instance.owns_session(session_id))
    }

    /// Derives the factual wait reason of one task from repository facts.
    /// A turn cap is reported as [`TaskWaitReason::TurnBudgetExhausted`],
    /// never as an input wait: same-run user-input consumption is not a
    /// supported contract (see [`WAITING_FOR_INPUT_STATUS`]); the follow-up
    /// run path is the supported way to feed new user text.
    ///
    /// # Errors
    /// [`CompositionError`] when the session or run is unknown to this runtime.
    pub fn task_wait_reason(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<TaskWaitReason, CompositionError> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        let task = session.tasks.get(run_id).ok_or_else(|| {
            CompositionError::new(
                "agent_task_unknown",
                format!("run {run_id} is not owned by session {session_id}"),
            )
        })?;
        if let Some(outcome) = &task.terminal {
            return Ok(TaskWaitReason::Terminal {
                outcome: outcome.clone(),
            });
        }
        if self.repo.turn_cap_reached(run_id)? {
            Ok(TaskWaitReason::TurnBudgetExhausted)
        } else {
            Ok(TaskWaitReason::Advancing)
        }
    }

    /// Derives the session-level wait state from its task rows and the
    /// repository's turn-cap facts, without conflating turn caps, dependency
    /// parking and (unsupported) input waits.
    ///
    /// # Errors
    /// [`CompositionError`] when the session is unknown.
    pub fn session_wait_state(
        &self,
        session_id: &str,
    ) -> Result<SessionWaitState, CompositionError> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        if session.state == SessionState::Closed {
            return Ok(SessionWaitState::Closed);
        }
        if session.task_order.is_empty() {
            return Ok(SessionWaitState::OpenIdle);
        }
        // The first non-terminal task determines the live state.
        for run_id in &session.task_order {
            let Some(task) = session.tasks.get(run_id) else {
                continue;
            };
            if task.terminal.is_none() {
                return if self.repo.turn_cap_reached(run_id)? {
                    Ok(SessionWaitState::TaskTurnBudgetExhausted {
                        run_id: run_id.clone(),
                    })
                } else {
                    Ok(SessionWaitState::TaskAdvancing {
                        run_id: run_id.clone(),
                    })
                };
            }
        }
        Ok(SessionWaitState::AllTasksTerminal)
    }

    /// Unified fact-derived lifecycle observation for one task owned by this
    /// agent session. The run must be listed in the session's task rows, so a
    /// foreign run id fails closed instead of leaking another session's facts.
    ///
    /// # Errors
    /// [`CompositionError`] when the session is unknown, the run is not owned
    /// by it, or the repository no longer holds the run.
    pub fn task_observation(
        &self,
        session_id: &str,
        run_id: &str,
    ) -> Result<TaskObservation, CompositionError> {
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;
        let task = session.tasks.get(run_id).ok_or_else(|| {
            CompositionError::new(
                "agent_task_unknown",
                format!("run {run_id} is not owned by session {session_id}"),
            )
        })?;
        let run = observe_run(&self.repo, run_id)?;
        Ok(TaskObservation {
            agent_session_id: session.session_id.clone(),
            instance_id: session.instance_id.clone(),
            run,
            delegated_from: task.delegated_from.clone(),
        })
    }
}

fn append_message(
    session: &mut AgentSessionRecord,
    role: ConversationRole,
    content: String,
    origin: String,
) {
    // The bounded Conversation enforces the AGENT_MAX_CONVERSATION window; the
    // canonical run journal is unaffected by any projection cropping.
    session.conversation.push(role, content, origin);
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

fn instance_id_of(definition_digest: &str, name: &str) -> String {
    let hex = digest_hex(format!("{definition_digest}:instance:{name}").as_bytes());
    format!("agent-inst-{hex}")
}

fn session_id_of(instance_id: &str, name: &str) -> String {
    let hex = digest_hex(format!("{instance_id}:session:{name}").as_bytes());
    format!("agent-sess-{hex}")
}

fn unknown_instance(id: &str) -> CompositionError {
    CompositionError::new(
        "agent_instance_unknown",
        format!("unknown agent instance {id}"),
    )
}

fn unknown_session(id: &str) -> CompositionError {
    CompositionError::new(
        "agent_session_unknown",
        format!("unknown agent session {id}"),
    )
}

/// Builds the deterministic two-adapter registry used by the agent examples and
/// tests: one reactive model, one policy model, and echo/lookup/fault tools.
///
/// # Errors
/// [`CompositionError`] only if an adapter identity is malformed.
/// Populates a registry with the deterministic built-in local adapters: two
/// model policies (reactive and keyword policy) and three tools (search echo,
/// plain echo and a deterministic timeout-fault tool).
///
/// # Errors
/// [`CompositionError`] only if an adapter identity is malformed.
pub fn register_builtin_adapters(registry: &mut AdapterRegistry) -> Result<(), CompositionError> {
    use crate::adapter::{
        AdapterFault, EchoToolAdapter, FaultToolAdapter, ModelAction, PolicyModelAdapter,
        PolicyRule, ReactiveModelAdapter,
    };
    use std::sync::Arc;
    registry.register_model(Arc::new(ReactiveModelAdapter::new(
        "react-model",
        "1.0.0",
        "search",
    )?))?;
    let rules = vec![
        PolicyRule {
            keyword: "route".to_owned(),
            action: ModelAction::ToolCall {
                tool: "lookup".to_owned(),
                args: "routed".to_owned(),
            },
        },
        PolicyRule {
            keyword: "answer".to_owned(),
            action: ModelAction::Final {
                answer: "direct".to_owned(),
            },
        },
    ];
    registry.register_model(Arc::new(PolicyModelAdapter::new(
        "policy-model",
        "1.0.0",
        rules,
        "search",
    )?))?;
    registry.register_tool(Arc::new(EchoToolAdapter::new("search", "1.0.0", "found")?))?;
    registry.register_tool(Arc::new(EchoToolAdapter::new("echo", "1.0.0", "echoed")?))?;
    registry.register_tool(Arc::new(FaultToolAdapter::new(
        "flaky",
        "1.0.0",
        AdapterFault::Timeout,
        1,
    )?))?;
    Ok(())
}

/// Builds the deterministic two-model/three-tool registry used by the examples.
///
/// # Errors
/// [`CompositionError`] only if an adapter identity is malformed.
pub fn example_adapter_registry() -> Result<AdapterRegistry, CompositionError> {
    let mut registry = AdapterRegistry::new();
    register_builtin_adapters(&mut registry)?;
    Ok(registry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HarnessConfig;
    use crate::harness_template::react;

    fn react_workflow() -> WorkflowDocument {
        let assembly = react(&HarnessConfig::bounded("agent-react", 2)).expect("harness");
        WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
    }

    fn runtime_with_agent() -> (AgentRuntime, String) {
        let mut runtime = AgentRuntime::new(
            crate::CompileWorld::load().expect("world"),
            example_adapter_registry().expect("registry"),
        );
        // The react harness component names: inspect the document to bind them.
        let workflow = react_workflow();
        let bindings = react_bindings(&workflow);
        let definition = AgentDefinition::new(
            "researcher",
            "1.0.0",
            workflow,
            "task",
            "answer",
            bindings,
            vec!["research".to_owned()],
        )
        .expect("definition");
        runtime.register_definition(definition).expect("register");
        let instance = runtime
            .instantiate("researcher", "1.0.0", "primary")
            .expect("instantiate");
        (runtime, instance)
    }

    fn react_bindings(workflow: &WorkflowDocument) -> Vec<AgentAdapterBinding> {
        // Only the provider boundary is swapped: the model decides via a model
        // adapter and the business tool via a tool adapter; the parser/context/
        // stop/limit scaffolding stays on the deterministic simulator fallback.
        workflow
            .components
            .iter()
            .filter_map(
                |(name, component)| match (name.as_str(), component.role.as_str()) {
                    ("h-model", "agent") => Some(AgentAdapterBinding {
                        component: name.clone(),
                        adapter_id: "react-model".to_owned(),
                        role: "agent".to_owned(),
                    }),
                    ("h-tool", "tool") => Some(AgentAdapterBinding {
                        component: name.clone(),
                        adapter_id: "search".to_owned(),
                        role: "tool".to_owned(),
                    }),
                    _ => None,
                },
            )
            .collect()
    }

    #[test]
    fn one_agent_runs_two_tasks_in_one_session_with_isolation() {
        let (mut runtime, instance) = runtime_with_agent();
        let session = runtime.open_session(&instance, "conv-1").expect("session");

        let first = runtime
            .submit_task(&session, "research tides", Some("task-1"))
            .expect("submit 1");
        let progress = runtime
            .run_task_to_terminal(&session, &first, 8)
            .expect("run 1");
        assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

        let second = runtime
            .submit_task(&session, "research currents", Some("task-2"))
            .expect("submit 2");
        let progress = runtime
            .run_task_to_terminal(&session, &second, 8)
            .expect("run 2");
        assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

        let record = runtime.session(&session).expect("session");
        assert_eq!(record.tasks.len(), 2);
        // Two distinct runs/stores back the two tasks.
        assert_ne!(first, second);
        // The conversation carries the explicit user inputs and model facts.
        assert!(
            record
                .conversation
                .messages()
                .iter()
                .any(|message| message.role == ConversationRole::User
                    && message.content == "research tides")
        );
        assert!(
            record
                .conversation
                .messages()
                .iter()
                .any(|message| message.role == ConversationRole::Model)
        );
    }

    #[test]
    fn instance_and_session_are_not_one_to_one() {
        let (mut runtime, instance) = runtime_with_agent();
        let s1 = runtime.open_session(&instance, "a").expect("s1");
        let s2 = runtime.open_session(&instance, "b").expect("s2");
        assert_ne!(s1, s2);
        // A second instance of the same definition gets an independent scope.
        let instance2 = runtime
            .instantiate("researcher", "1.0.0", "secondary")
            .expect("instance 2");
        assert_ne!(instance, instance2);
        let s3 = runtime.open_session(&instance2, "a").expect("s3");
        assert_ne!(s1, s3);
    }

    #[test]
    fn sessions_are_isolated_and_closed_sessions_reject_work() {
        let (mut runtime, instance) = runtime_with_agent();
        let s1 = runtime.open_session(&instance, "a").expect("s1");
        let s2 = runtime.open_session(&instance, "b").expect("s2");
        let run = runtime
            .submit_task(&s1, "research tides", Some("r1"))
            .expect("submit");
        runtime.run_task_to_terminal(&s1, &run, 8).expect("run");
        // s2 cannot see s1's task.
        assert!(runtime.session(&s2).expect("s2").tasks.is_empty());
        runtime.close_session(&s2).expect("close");
        let error = runtime.submit_task(&s2, "more", None).unwrap_err();
        assert_eq!(error.code(), "agent_session_closed");
    }

    #[test]
    fn task_can_be_cancelled_and_carries_no_handler_result() {
        let (mut runtime, instance) = runtime_with_agent();
        let session = runtime.open_session(&instance, "cancel").expect("session");
        let run = runtime
            .submit_task(&session, "research tides", Some("cancel-run"))
            .expect("submit");
        let progress = runtime.cancel_task(&session, &run).expect("cancel");
        assert_eq!(progress.terminal.as_deref(), Some("cancelled"));
        assert!(
            runtime
                .repository()
                .attempts(&run)
                .expect("attempts")
                .is_empty()
        );
    }

    #[test]
    fn definition_immutability_rejects_a_changed_digest() {
        let (mut runtime, _) = runtime_with_agent();
        let workflow = react_workflow();
        let bindings = react_bindings(&workflow);
        // Same id/version but a different result port changes the digest.
        let changed = AgentDefinition::new(
            "researcher",
            "1.0.0",
            workflow,
            "task",
            "different",
            bindings,
            Vec::new(),
        )
        .expect("definition");
        let error = runtime.register_definition(changed).unwrap_err();
        assert_eq!(error.code(), "agent_definition_replaced");
    }

    #[test]
    fn followup_task_is_a_new_run_with_an_immutable_snapshot() {
        let (mut runtime, instance) = runtime_with_agent();
        let session = runtime.open_session(&instance, "follow").expect("session");
        let first = runtime
            .submit_task(&session, "research tides", Some("first"))
            .expect("submit 1");
        runtime
            .run_task_to_terminal(&session, &first, 8)
            .expect("run 1");
        let first_result = runtime
            .session(&session)
            .expect("session")
            .tasks
            .get(&first)
            .expect("task")
            .result
            .clone()
            .expect("committed result");

        let (second, snapshot) = runtime
            .submit_followup_task(&session, "now refine it", &first, 8, Some("second"))
            .expect("follow-up");
        // A follow-up is always a distinct run/store, never a resumed run.
        assert_ne!(first, second);
        assert_eq!(snapshot.prior_run_id, first);
        assert_eq!(
            snapshot.prior_result.as_deref(),
            Some(first_result.as_str())
        );
        assert!(!snapshot.snapshot_digest.is_empty());
        assert!(!snapshot.transcript_digest.is_empty());
        // The bound run input literally carries the prior committed result.
        assert!(snapshot.bound_input.contains("now refine it"));
        assert!(snapshot.bound_input.contains(&first_result));
        // The task row retains the digest-bound snapshot.
        let stored = runtime
            .snapshot_of(&session, &second)
            .expect("snapshot lookup")
            .expect("snapshot stored");
        assert_eq!(stored, &snapshot);
        let progress = runtime
            .run_task_to_terminal(&session, &second, 8)
            .expect("run 2");
        assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    }

    #[test]
    fn followup_rejects_non_terminal_and_foreign_runs() {
        let (mut runtime, instance) = runtime_with_agent();
        let session = runtime.open_session(&instance, "guard").expect("session");
        let running = runtime
            .submit_task(&session, "research tides", Some("running"))
            .expect("submit");
        // A non-terminal prior run cannot be snapshotted (facts still mutating).
        let error = runtime
            .submit_followup_task(&session, "more", &running, 8, None)
            .unwrap_err();
        assert_eq!(error.code(), "agent_snapshot_rejected");

        // A run id owned by a different session is a cross-session reference.
        let other = runtime
            .open_session(&instance, "other")
            .expect("other session");
        let foreign = runtime
            .submit_task(&other, "research currents", Some("foreign"))
            .expect("foreign submit");
        runtime
            .run_task_to_terminal(&other, &foreign, 8)
            .expect("foreign run");
        let error = runtime
            .submit_followup_task(&session, "more", &foreign, 8, None)
            .unwrap_err();
        assert_eq!(error.code(), "agent_task_unknown");
    }

    #[test]
    fn same_run_resume_is_distinct_from_a_followup_and_guards_terminal_tasks() {
        let (mut runtime, instance) = runtime_with_agent();
        let session = runtime.open_session(&instance, "resume").expect("session");
        let run = runtime
            .submit_task(&session, "research tides", Some("resume-run"))
            .expect("submit");
        // The task is still running: an in-place resume appends a conversation
        // fact and advances the SAME run id.
        let progress = runtime
            .resume_waiting_task(&session, &run, "extra guidance", 8)
            .expect("resume");
        assert_eq!(progress.run_id, run);
        if progress.terminal.is_none() {
            runtime
                .run_task_to_terminal(&session, &run, 8)
                .expect("terminal");
        }
        // Once terminal, the same run can never be resumed in place.
        let error = runtime
            .resume_waiting_task(&session, &run, "again", 8)
            .unwrap_err();
        assert_eq!(error.code(), "agent_task_not_resumable");
        // Empty continuation input is rejected.
        let fresh = runtime
            .submit_task(&session, "another task", Some("fresh"))
            .expect("fresh submit");
        let error = runtime
            .resume_waiting_task(&session, &fresh, "   ", 8)
            .unwrap_err();
        assert_eq!(error.code(), "agent_task_rejected");
    }

    #[test]
    fn closed_session_rejects_resume_and_followup() {
        let (mut runtime, instance) = runtime_with_agent();
        let session = runtime.open_session(&instance, "closing").expect("session");
        let run = runtime
            .submit_task(&session, "research tides", Some("close-run"))
            .expect("submit");
        runtime
            .run_task_to_terminal(&session, &run, 8)
            .expect("terminal");
        runtime.close_session(&session).expect("close");
        assert_eq!(
            runtime
                .resume_waiting_task(&session, &run, "x", 8)
                .unwrap_err()
                .code(),
            "agent_session_closed"
        );
        assert_eq!(
            runtime
                .submit_followup_task(&session, "x", &run, 8, None)
                .unwrap_err()
                .code(),
            "agent_session_closed"
        );
    }

    #[test]
    fn resume_rejects_foreign_and_unknown_runs_and_followup_rejects_duplicate_id() {
        let (mut runtime, instance) = runtime_with_agent();
        let session = runtime.open_session(&instance, "owner").expect("session");
        let other = runtime
            .open_session(&instance, "other")
            .expect("other session");

        // A run owned by another agent session cannot be resumed in place.
        let foreign = runtime
            .submit_task(&other, "research currents", Some("foreign-run"))
            .expect("foreign submit");
        let error = runtime
            .resume_waiting_task(&session, &foreign, "guidance", 8)
            .unwrap_err();
        assert_eq!(error.code(), "agent_task_unknown");

        // An unknown run id fails with the same identity guard.
        let error = runtime
            .resume_waiting_task(&session, "no-such-run", "guidance", 8)
            .unwrap_err();
        assert_eq!(error.code(), "agent_task_unknown");

        // A follow-up that reuses an existing run id collides at the
        // repository identity plane instead of replacing the prior run.
        let first = runtime
            .submit_task(&session, "research tides", Some("first-run"))
            .expect("submit");
        runtime
            .run_task_to_terminal(&session, &first, 8)
            .expect("terminal");
        let error = runtime
            .submit_followup_task(&session, "more", &first, 8, Some("first-run"))
            .unwrap_err();
        assert_eq!(error.code(), "duplicate_run");
    }

    /// A sim-only two-tool workflow with an explicit committed-turn cap, so a
    /// run can deterministically park at `TURN_BUDGET_EXHAUSTED` without any
    /// adapter.
    fn turn_capped_workflow() -> WorkflowDocument {
        let text = r#"{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "turn-capped",
  "root": "chain",
  "nodes": [
    {"id": "topic", "kind": "input", "name": "topic"},
    {"id": "chain", "kind": "sequence", "children": ["alpha", "beta"]},
    {"id": "alpha", "kind": "tool", "component": "alpha-tool"},
    {"id": "beta", "kind": "tool", "component": "beta-tool"}
  ],
  "edges": [
    {"from": "topic", "from_port": "out", "to": "alpha", "to_port": "in"},
    {"from": "alpha", "from_port": "out", "to": "beta", "to_port": "in"}
  ],
  "components": [
    {"name": "alpha-tool", "version": "sim-1", "role": "tool",
     "behavior": "prefix", "prefix": "alpha",
     "assembly_pin": "experimental-sim/alpha-tool@sim-1", "support": "simulated"},
    {"name": "beta-tool", "version": "sim-1", "role": "tool",
     "behavior": "prefix", "prefix": "beta",
     "assembly_pin": "experimental-sim/beta-tool@sim-1", "support": "simulated"}
  ],
  "budgets": {"advance_turns": 3}
}"#;
        WorkflowDocument::parse(text).expect("document")
    }

    #[test]
    fn wait_reason_distinguishes_advancing_turn_cap_and_terminal() {
        let mut runtime = AgentRuntime::new(
            crate::CompileWorld::load().expect("world"),
            example_adapter_registry().expect("registry"),
        );
        let definition = AgentDefinition::new(
            "bounded",
            "1.0.0",
            turn_capped_workflow(),
            "topic",
            "summary",
            Vec::new(),
            vec!["bounded".to_owned()],
        )
        .expect("definition");
        runtime.register_definition(definition).expect("register");
        let instance = runtime
            .instantiate("bounded", "1.0.0", "bounded-inst")
            .expect("instantiate");
        let session = runtime.open_session(&instance, "wait").expect("session");
        // An empty session is idle, not waiting.
        assert_eq!(
            runtime.session_wait_state(&session).expect("state"),
            SessionWaitState::OpenIdle
        );
        let run = runtime
            .submit_task(&session, "research tides", Some("wait-run"))
            .expect("submit");
        // Driver bootstrap only: the run is advancing, never an input wait.
        assert_eq!(
            runtime.task_wait_reason(&session, &run).expect("reason"),
            TaskWaitReason::Advancing
        );
        let state = runtime.session_wait_state(&session).expect("state");
        assert!(
            matches!(state, SessionWaitState::TaskAdvancing { .. }),
            "fresh task is advancing: {state:?}"
        );

        // Advance one reducer turn at a time until the turn cap latches.
        let mut capped = false;
        for _ in 0..16 {
            let view = runtime.advance_task(&session, &run, 1).expect("advance");
            if view.terminal.is_some() {
                break;
            }
            if view.turn_cap_reached {
                capped = true;
                break;
            }
        }
        assert!(capped, "the bounded run must park at a turn cap");
        assert_eq!(
            runtime.task_wait_reason(&session, &run).expect("reason"),
            TaskWaitReason::TurnBudgetExhausted
        );
        let state = runtime.session_wait_state(&session).expect("state");
        assert!(
            matches!(state, SessionWaitState::TaskTurnBudgetExhausted { .. }),
            "turn-capped task is reported explicitly: {state:?}"
        );
        // The distinction is stable in evidence tokens.
        assert_eq!(
            runtime
                .task_wait_reason(&session, &run)
                .expect("reason")
                .as_str(),
            "turn_budget_exhausted"
        );

        // Cancellation is the honest terminal of a turn-capped run.
        runtime.cancel_task(&session, &run).expect("cancel");
        let reason = runtime
            .task_wait_reason(&session, &run)
            .expect("reason after cancel");
        assert_eq!(
            reason,
            TaskWaitReason::Terminal {
                outcome: "cancelled".to_owned()
            }
        );
        assert_eq!(
            runtime.session_wait_state(&session).expect("state"),
            SessionWaitState::AllTasksTerminal
        );
    }

    #[test]
    fn succeeded_task_reports_terminal_reason_and_unknown_runs_are_rejected() {
        let (mut runtime, instance) = runtime_with_agent();
        let session = runtime
            .open_session(&instance, "terminal")
            .expect("session");
        let run = runtime
            .submit_task(&session, "research tides", Some("term-run"))
            .expect("submit");
        runtime
            .run_task_to_terminal(&session, &run, 8)
            .expect("terminal");
        assert_eq!(
            runtime.task_wait_reason(&session, &run).expect("reason"),
            TaskWaitReason::Terminal {
                outcome: "succeeded".to_owned()
            }
        );
        assert_eq!(
            runtime.session_wait_state(&session).expect("state"),
            SessionWaitState::AllTasksTerminal
        );
        // Cross-session and foreign run ids cannot query the reason.
        let other = runtime.open_session(&instance, "other").expect("other");
        assert_eq!(
            runtime.task_wait_reason(&other, &run).unwrap_err().code(),
            "agent_task_unknown"
        );
        assert_eq!(
            runtime
                .task_wait_reason(&session, "missing-run")
                .unwrap_err()
                .code(),
            "agent_task_unknown"
        );
    }
}
