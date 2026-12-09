//! Experimental user workflow document.
//!
//! `agentflow.workflow.experimental` version 1 is an internal authoring file.
//! It is not a frozen wire ABI, not a plan schema, and not a provider protocol.

use crate::CompileWorld;
use crate::budget::BudgetLimits;
use crate::error::CompositionError;
use crate::execute::{InvocationHandler, InvocationReply, InvocationRequest, RunReport};
use crate::model::{BranchCase, Composition, Edge, FailurePin, Node, NodeKind};
use crate::module::{
    ExpansionProvenance, ModuleDefinition, ModuleGraph, ModuleLibrary, graph_to_value, parse_graph,
    parse_module,
};
use af_durability::journal::internal_sha2;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

/// Format token. A different token is refused.
pub const WORKFLOW_FORMAT: &str = "agentflow.workflow.experimental";
/// Format version. Later versions are refused until separately admitted.
pub const WORKFLOW_FORMAT_VERSION: u64 = 1;

/// Lowering marker for user-configurable agent loops.
///
/// The experimental workflow format has no dynamic `while` opcode and the
/// frozen 13-opcode surface is unchanged, so a configurable agent loop
/// (`react-bounded`, `agent-loop-bounded`) is realized by deterministic
/// **compile-time bounded unrolling**: the authoring tool expands the loop
/// into a fixed maximum number of identical body rounds joined by SELECT
/// latches. The maximum round count is a declared configuration value, not
/// hand-copied `model1`/`model2` nodes; every round still executes through
/// the real runtime, and an unselected round makes zero handler calls.
///
/// This is explicitly not a native dynamic loop: the bound is fixed at
/// compile time, unselected bodies retain stable lowered-op identities, and
/// no runtime-grown call stack exists. Workflow examples carry the marker in
/// their top-level `lowering` field, which the parser treats as an
/// advisory annotation.
pub const COMPILE_TIME_BOUNDED_UNROLLING: &str = "COMPILE_TIME_BOUNDED_UNROLLING";

/// One local simulated component. Not a provider and not a production tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulatedComponent {
    /// Stable component name the INVOKE handler is registered under.
    pub name: String,
    /// Experimental version token. Not a specification id.
    pub version: String,
    /// `agent` or `tool`.
    pub role: String,
    /// `prefix`, `echo`, `join`, `pair`, `fail`, `react_model`,
    /// `react_model_final`, `react_parser`, or `react_tool`.
    pub behavior: String,
    /// Prefix used by `prefix` and `join`; also the default tool name a
    /// `react_model` action selects on its first turn.
    pub prefix: String,
    /// Experimental assembly pin. Not a HashV1 component-contract digest.
    pub assembly_pin: String,
    /// Support token. Only `simulated` is admitted.
    pub support: String,
    /// Pinned failure identity reported by `fail` and by a `react_tool`
    /// call whose requested tool is outside the allowlist, when present.
    pub failure: Option<String>,
    /// Tool names a `react_tool` component is allowed to dispatch. An empty
    /// catalog rejects every tool action fail-closed.
    pub tool_catalog: Vec<String>,
}

/// A parsed experimental workflow file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowDocument {
    /// Composition graph.
    pub composition: Composition,
    /// Local simulators keyed by component name.
    pub components: BTreeMap<String, SimulatedComponent>,
    /// Experimental request to admit `RunCancelRequested` before any handler call.
    /// Not an opcode and not a frozen wire field.
    pub cancel_before_start: bool,
    /// Pre-dispatch budget envelope. Every dimension is an optional upper
    /// bound; the reducer's own attempt profile stays the frozen budget.
    pub budgets: BudgetLimits,
    /// Reusable module definitions embedded in this document, in file order.
    pub modules: Vec<ModuleDefinition>,
    /// Reusable skill assets embedded in this document, in file order. Every
    /// skill is lowered into its module before expansion; the runtime only
    /// ever sees the flattened module nodes.
    pub skills: Vec<crate::skill::SkillDefinition>,
    /// Digest binding every embedded skill version, content digest and the
    /// skill instance pins, when skills are present.
    pub skill_binding_digest: Option<String>,
    /// The raw authoring graph when module instances are present; `None` for
    /// plain native documents. Retained for lossless JSON round-trips.
    pub authoring_graph: Option<ModuleGraph>,
    /// Expansion provenance (module instance → origin node mapping) when the
    /// document was lowered from reusable modules.
    pub provenance: Option<ExpansionProvenance>,
    /// Digest binding every module version, content digest and parameter.
    pub module_binding_digest: Option<String>,
    /// Registry digest sealed at authoring time, when present. Admission
    /// refuses any component implementation whose current digest differs.
    pub declared_registry_digest: Option<String>,
    /// String projections applied when a handler reads a port. Not a value
    /// type, not a wire field, and not a hash domain.
    pub projections: Vec<crate::structured::DataProjection>,
    /// Named mapping of committed node outputs. Not a workflow-output
    /// expression and not a record.
    pub output_map: Vec<crate::structured::OutputMapRow>,
    /// Experimental per-node invocation restrictions, sealed into admission.
    pub invocation_policies: BTreeMap<String, crate::invocation::InvocationPolicy>,
}

impl WorkflowDocument {
    /// Parses one experimental workflow document.
    ///
    /// # Errors
    /// [`CompositionError`] when the format, version, graph, or simulator
    /// declaration is not the admitted experimental shape.
    pub fn parse(text: &str) -> Result<Self, CompositionError> {
        let value: Value = serde_json::from_str(text)
            .map_err(|error| CompositionError::new("workflow_json_rejected", error.to_string()))?;
        let object = object(&value, "workflow")?;
        let format = required_str(object, "format")?;
        if format != WORKFLOW_FORMAT {
            return Err(CompositionError::new(
                "workflow_format_rejected",
                format!("format {format} is not {WORKFLOW_FORMAT}"),
            ));
        }
        let version = required_u64(object, "format_version")?;
        if version != WORKFLOW_FORMAT_VERSION {
            return Err(CompositionError::new(
                "workflow_format_rejected",
                format!("format_version {version} is not {WORKFLOW_FORMAT_VERSION}"),
            ));
        }
        let name = required_str(object, "name")?;
        let root = required_str(object, "root")?;
        let node_values = required_array(object, "nodes")?;
        let edge_values = required_array(object, "edges")?;
        let has_module_nodes = node_values
            .iter()
            .any(|value| value.get("kind").and_then(Value::as_str) == Some("module"));

        // Reusable module library embedded in the document, if any.
        let mut modules = Vec::new();
        let mut library = ModuleLibrary::new();
        if let Some(rows) = object.get("modules") {
            for row in array(rows, "modules")? {
                let module = parse_module(&row.to_string())?;
                library.register(module.clone())?;
                modules.push(module);
            }
        }

        // Reusable skill assets embedded in the document, if any. Each skill
        // lowers into its module and joins the same expansion library, so
        // skill references are ordinary fail-closed module pins.
        let mut skills = Vec::new();
        if let Some(rows) = object.get("skills") {
            for row in array(rows, "skills")? {
                let skill = crate::skill::parse_skill_value(row)?;
                library.register(skill.module.clone())?;
                skills.push(skill);
            }
            let mut skill_library = crate::skill::SkillLibrary::new();
            for skill in &skills {
                skill_library.register(skill.clone())?;
            }
            skill_library.validate_admission()?;
            // Every ordinary-module body is part of the same reference
            // closure. A Skill target always needs both pins; a plain Module
            // target must not carry a contract pin with no verified meaning.
            for definition in library.iter() {
                for node in &definition.body.nodes {
                    if let crate::module::BodyNode::Instance(instance) = node {
                        validate_skill_instance_pin(&skill_library, instance)?;
                    }
                }
            }
            // Skill instance pins are checked against the skill contract with
            // a skill-scoped failure before the ordinary module expansion
            // re-checks the same pin against the lowered module.
            for row in node_values {
                if row.get("kind").and_then(Value::as_str) != Some("module") {
                    continue;
                }
                let Some(instance_object) = row.as_object() else {
                    continue;
                };
                let (Some(module), Some(version)) = (
                    instance_object.get("module").and_then(Value::as_str),
                    instance_object.get("version").and_then(Value::as_str),
                ) else {
                    continue;
                };
                if skill_library.get(module, version).is_some() {
                    let digest = instance_object
                        .get("digest")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let contract_digest = instance_object
                        .get("skill_digest")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    skill_library.resolve_contract_pin(module, version, digest, contract_digest)?;
                } else if instance_object.get("skill_digest").is_some() {
                    return Err(CompositionError::new(
                        "skill_contract_pin_on_plain_module",
                        format!(
                            "plain module reference {module}@{version} carries a skill contract pin"
                        ),
                    ));
                }
            }
        }

        if has_module_nodes && modules.is_empty() && skills.is_empty() {
            return Err(CompositionError::new(
                "module_unknown",
                "a module instance requires an embedded modules library",
            ));
        }
        if !skills.is_empty() {
            // Skill bodies may only reference modules that are embedded in
            // the same document (plain modules or other skills' lowered
            // modules). Static validation refuses dangling or recursive
            // references before any expansion is attempted.
            library.validate_references()?;
        }

        let (composition, authoring_graph, provenance, module_binding_digest) = if has_module_nodes
        {
            let graph_value = serde_json::json!({
                "root": root,
                "nodes": node_values,
                "edges": edge_values,
            });
            let graph = parse_graph(&graph_value)?;
            let expanded = library.expand(&graph, &name)?;
            (
                expanded.composition,
                Some(graph),
                Some(expanded.provenance),
                Some(expanded.binding_digest),
            )
        } else {
            let composition = Composition {
                name: name.clone(),
                root: root.clone(),
                nodes: node_values
                    .iter()
                    .map(parse_native_node)
                    .collect::<Result<Vec<_>, _>>()?,
                edges: edge_values
                    .iter()
                    .map(parse_edge)
                    .collect::<Result<Vec<_>, _>>()?,
            };
            (composition, None, None, None)
        };
        let skill_binding_digest = if skills.is_empty() {
            None
        } else {
            Some(skill_binding_digest(&skills, provenance.as_ref()))
        };
        let cancel_before_start = match optional_str(object, "cancel")?.as_deref() {
            None => false,
            Some("before_start") => true,
            Some(other) => {
                return Err(CompositionError::new(
                    "cancel_rejected",
                    format!("cancel {other} is not before_start"),
                ));
            }
        };
        let mut components = BTreeMap::new();
        if let Some(rows) = object.get("components") {
            for row in array(rows, "components")? {
                let component = parse_component(row)?;
                if components
                    .insert(component.name.clone(), component)
                    .is_some()
                {
                    return Err(CompositionError::new(
                        "duplicate_component",
                        "component names must be unique",
                    ));
                }
            }
        }
        let budgets = match object.get("budgets") {
            Some(value) => BudgetLimits::parse(value)?,
            None => BudgetLimits::default(),
        };
        let declared_registry_digest = optional_str(object, "registry_digest")?;
        let projections = parse_projections(object.get("data_projections"))?;
        let output_map = parse_output_map(object.get("output_map"))?;
        let invocation_policies =
            crate::invocation::parse_policy_map(object.get("invocation_policies"))?;
        crate::invocation::validate_policy_nodes(&composition, &invocation_policies)?;
        Ok(Self {
            composition,
            components,
            cancel_before_start,
            budgets,
            modules,
            skills,
            skill_binding_digest,
            authoring_graph,
            provenance,
            module_binding_digest,
            declared_registry_digest,
            projections,
            output_map,
            invocation_policies,
        })
    }

    /// Stable experimental JSON. Field order is fixed. When the document was
    /// parsed from reusable modules, the raw authoring graph and embedded
    /// module library are emitted so the round-trip is lossless; the flattened
    /// composition remains an internal lowering and is not exported.
    #[must_use]
    pub fn export(&self) -> String {
        let (root, nodes, edges) = match &self.authoring_graph {
            Some(graph) => {
                let value = graph_to_value(graph);
                (
                    value["root"].clone(),
                    value["nodes"].clone(),
                    value["edges"].clone(),
                )
            }
            None => (
                Value::String(self.composition.root.clone()),
                Value::Array(
                    self.composition
                        .nodes
                        .iter()
                        .map(export_authoring_node)
                        .collect(),
                ),
                Value::Array(
                    self.composition
                        .edges
                        .iter()
                        .map(|edge| {
                            serde_json::json!({
                                "from": edge.from,
                                "from_port": edge.from_port,
                                "to": edge.to,
                                "to_port": edge.to_port,
                            })
                        })
                        .collect(),
                ),
            ),
        };
        let components = self
            .components
            .values()
            .map(|component| {
                let mut object = serde_json::json!({
                    "name": component.name,
                    "version": component.version,
                    "role": component.role,
                    "behavior": component.behavior,
                    "prefix": component.prefix,
                    "assembly_pin": component.assembly_pin,
                    "support": component.support,
                });
                if let Some(failure) = &component.failure {
                    object
                        .as_object_mut()
                        .expect("component object")
                        .insert("failure".to_owned(), Value::String(failure.clone()));
                }
                if !component.tool_catalog.is_empty() {
                    object.as_object_mut().expect("component object").insert(
                        "tool_catalog".to_owned(),
                        Value::Array(
                            component
                                .tool_catalog
                                .iter()
                                .map(|name| Value::String(name.clone()))
                                .collect(),
                        ),
                    );
                }
                object
            })
            .collect::<Vec<_>>();
        let mut exported = serde_json::json!({
            "format": WORKFLOW_FORMAT,
            "format_version": WORKFLOW_FORMAT_VERSION,
            "name": self.composition.name,
            "root": root,
            "nodes": nodes,
            "edges": edges,
            "components": components,
        });
        if !self.modules.is_empty() {
            exported.as_object_mut().expect("workflow object").insert(
                "modules".to_owned(),
                Value::Array(
                    self.modules
                        .iter()
                        .map(|module| {
                            serde_json::from_str(&module.canonical_json()).expect("module json")
                        })
                        .collect(),
                ),
            );
        }
        if !self.skills.is_empty() {
            exported.as_object_mut().expect("workflow object").insert(
                "skills".to_owned(),
                Value::Array(
                    self.skills
                        .iter()
                        .map(|skill| {
                            // The canonical skill value excludes the recorded
                            // digest; the export re-attaches the seal result
                            // so the round-trip keeps the version identity.
                            let mut row =
                                serde_json::from_str::<Value>(&crate::skill::skill_to_json(skill))
                                    .expect("skill json");
                            if !skill.digest.is_empty() {
                                row.as_object_mut().expect("skill object").insert(
                                    "digest".to_owned(),
                                    Value::String(skill.digest.clone()),
                                );
                            }
                            row
                        })
                        .collect(),
                ),
            );
            if let Some(digest) = &self.skill_binding_digest {
                exported.as_object_mut().expect("workflow object").insert(
                    "skill_binding_digest".to_owned(),
                    Value::String(digest.clone()),
                );
            }
        }
        if let Some(digest) = &self.declared_registry_digest {
            exported
                .as_object_mut()
                .expect("workflow object")
                .insert("registry_digest".to_owned(), Value::String(digest.clone()));
        }
        if !self.budgets.is_unbounded() {
            exported
                .as_object_mut()
                .expect("workflow object")
                .insert("budgets".to_owned(), self.budgets.to_json());
        }
        if self.cancel_before_start {
            exported.as_object_mut().expect("workflow object").insert(
                "cancel".to_owned(),
                Value::String("before_start".to_owned()),
            );
        }
        if !self.projections.is_empty() {
            exported.as_object_mut().expect("workflow object").insert(
                "data_projections".to_owned(),
                Value::Array(self.projections.iter().map(projection_json).collect()),
            );
        }
        if !self.output_map.is_empty() {
            exported.as_object_mut().expect("workflow object").insert(
                "output_map".to_owned(),
                Value::Array(self.output_map.iter().map(output_map_json).collect()),
            );
        }
        if !self.invocation_policies.is_empty() {
            exported.as_object_mut().expect("workflow object").insert(
                "invocation_policies".to_owned(),
                Value::Array(
                    self.invocation_policies
                        .values()
                        .map(|policy| {
                            let mut row = policy.canonical_json();
                            row.as_object_mut().expect("policy object").insert(
                                "policy_digest".to_owned(),
                                Value::String(policy.policy_digest.clone()),
                            );
                            row
                        })
                        .collect(),
                ),
            );
        }
        exported.to_string()
    }
}

/// Validates, admits, and runs one experimental document through the sealed path.
///
/// # Errors
/// [`CompositionError`] when the graph, component registry, or execution
/// admission rejects the document.
pub fn run_document(
    world: &CompileWorld,
    document: &WorkflowDocument,
    inputs: &BTreeMap<String, String>,
) -> Result<RunReport, CompositionError> {
    let admission = admit_document(world, document)?;
    let mut handler = Simulator {
        components: &document.components,
    };
    Ok(crate::execute::run_admitted_retained_pub(
        world,
        &admission,
        &document.composition.name,
        inputs,
        &mut handler,
        document.cancel_before_start,
        document.budgets.clone(),
    )?
    .report)
}

/// Validates the graph and component registry, then seals one execution
/// admission without calling any handler. This is the run-admission step a
/// run repository uses to separate *admitted* from *started* runs.
///
/// # Errors
/// [`CompositionError`] when the graph, component registry, or compile path
/// rejects the document.
pub(crate) fn admit_document(
    world: &CompileWorld,
    document: &WorkflowDocument,
) -> Result<crate::ExecutionAdmission, CompositionError> {
    document.composition.validate()?;
    check_components(document)?;
    verify_registry_digest(document)?;
    let mut lowered = crate::LoweredWorkflow::lower(&document.composition.validate()?)?;
    lowered.attach_projections(&document.projections)?;
    lowered.invocation_policies = document.invocation_policies.clone();
    lowered.attach_skill_constraints(&document.skills, document.provenance.as_ref())?;
    crate::admit_execution(world, &lowered)
}

/// Resolves the component registry and compares it with the digest sealed at
/// authoring time. A component implementation substituted after compilation
/// changes the digest and fails closed before any handler runs.
fn verify_registry_digest(document: &WorkflowDocument) -> Result<(), CompositionError> {
    let registry = crate::ComponentRegistry::from_document(document)?;
    let assembly = registry.snapshot(document)?;
    if let Some(declared) = &document.declared_registry_digest {
        if declared != &assembly.registry_digest {
            return Err(CompositionError::new(
                "assembly_substituted",
                format!(
                    "component registry digest {declared} no longer matches the admission snapshot {}",
                    assembly.registry_digest
                ),
            ));
        }
    }
    Ok(())
}

/// Builds the component assembly snapshot for one document. The registry
/// digest and per-node bindings are the evidence that the compile-time
/// component identities match what the run is allowed to dispatch.
///
/// # Errors
/// Any registry resolution or binding violation.
pub fn assembly_snapshot(
    document: &WorkflowDocument,
) -> Result<crate::AssemblySnapshot, CompositionError> {
    let registry = crate::ComponentRegistry::from_document(document)?;
    registry.snapshot(document)
}

/// Compiles one document and returns the admission identities without a handler call.
///
/// # Errors
/// Same as [`crate::admit_execution`].
pub fn inspect_document(
    world: &CompileWorld,
    document: &WorkflowDocument,
) -> Result<crate::ExecutionAdmission, CompositionError> {
    document.composition.validate()?;
    check_components(document)?;
    verify_registry_digest(document)?;
    let mut lowered = crate::LoweredWorkflow::lower(&document.composition.validate()?)?;
    lowered.attach_projections(&document.projections)?;
    lowered.invocation_policies = document.invocation_policies.clone();
    lowered.attach_skill_constraints(&document.skills, document.provenance.as_ref())?;
    crate::admit_execution(world, &lowered)
}

impl WorkflowDocument {
    /// Computes and seals the registry digest so later component
    /// substitutions fail admission. Returns the sealed digest.
    ///
    /// # Errors
    /// Any registry resolution violation.
    pub fn seal_registry_digest(&mut self) -> Result<String, CompositionError> {
        let snapshot = assembly_snapshot(self)?;
        self.declared_registry_digest = Some(snapshot.registry_digest.clone());
        Ok(snapshot.registry_digest)
    }
}

struct Simulator<'a> {
    components: &'a BTreeMap<String, SimulatedComponent>,
}

impl InvocationHandler for Simulator<'_> {
    fn complete(&mut self, request: &InvocationRequest) -> InvocationReply {
        simulate(self.components, request)
    }

    fn skill_effect_refusal(
        &self,
        request: &InvocationRequest,
        scopes: &[crate::lower::SkillConstraintScope],
    ) -> Option<(String, u64, u64)> {
        let actual = self
            .components
            .get(&request.component)
            .and_then(|component| simulated_effect_class(&component.behavior));
        crate::execute::skill_effect_refusal_for_class(request, scopes, actual)
    }
}

/// Owned simulator handler used by the long-lived run repository. The
/// component registry is shared through an [`Arc`] so the driver can outlive
/// the parse borrow and still have no global or handler-hidden state.
pub(crate) struct OwnedSimulator {
    components: Arc<BTreeMap<String, SimulatedComponent>>,
}

impl OwnedSimulator {
    /// Wraps a component registry for use inside a stored driver.
    pub(crate) fn new(components: Arc<BTreeMap<String, SimulatedComponent>>) -> Self {
        Self { components }
    }

    pub(crate) fn is_react_model(&self, component: &str) -> bool {
        self.components.get(component).is_some_and(|component| {
            matches!(
                component.behavior.as_str(),
                "react_model" | "react_model_final"
            )
        })
    }

    pub(crate) fn effect_class(
        &self,
        component: &str,
    ) -> Option<crate::extension::SideEffectClass> {
        self.components
            .get(component)
            .and_then(|component| simulated_effect_class(&component.behavior))
    }
}

impl InvocationHandler for OwnedSimulator {
    fn complete(&mut self, request: &InvocationRequest) -> InvocationReply {
        simulate(&self.components, request)
    }

    fn skill_effect_refusal(
        &self,
        request: &InvocationRequest,
        scopes: &[crate::lower::SkillConstraintScope],
    ) -> Option<(String, u64, u64)> {
        crate::execute::skill_effect_refusal_for_class(
            request,
            scopes,
            self.effect_class(&request.component),
        )
    }
}

fn simulated_effect_class(behavior: &str) -> Option<crate::extension::SideEffectClass> {
    match behavior {
        "echo" | "pair" | "prefix" | "join" | "fail" | "prompt" | "prompt_template"
        | "context_source" | "context_window" | "context_select" | "context_merge"
        | "condition" | "condition_bool" | "state_not" | "react_model" | "react_model_final"
        | "react_parser" => Some(crate::extension::SideEffectClass::Pure),
        "memory_read" => Some(crate::extension::SideEffectClass::Observable),
        _ => None,
    }
}

/// The deterministic local simulation. It is a pure function of the declared
/// component behavior and the resolved request ports; it never reads hidden
/// state and never reaches a provider.
fn simulate(
    components: &BTreeMap<String, SimulatedComponent>,
    request: &InvocationRequest,
) -> InvocationReply {
    let Some(component) = components.get(&request.component) else {
        return InvocationReply::Failed { failure: None };
    };
    if component.role != request.role {
        return InvocationReply::Failed { failure: None };
    }
    let input = request.inputs.get("in").cloned().unwrap_or_default();
    let context = request.inputs.get("context").cloned().unwrap_or_default();
    match component.behavior.as_str() {
        "echo" => InvocationReply::Succeeded {
            output: request
                .inputs
                .get("flag")
                .or_else(|| request.inputs.get("code"))
                .cloned()
                .unwrap_or(input),
        },
        "pair" => InvocationReply::Succeeded {
            output: format!("{context}|{input}"),
        },
        "prefix" => InvocationReply::Succeeded {
            output: if context.is_empty() {
                format!("{}:{input}", component.prefix)
            } else {
                format!("{}:{context}:{input}", component.prefix)
            },
        },
        "join" => InvocationReply::Succeeded {
            output: format!("{}:{context}|{input}", component.prefix),
        },
        // Deterministic prompt template: only the literal placeholders
        // `{in}` and `{context}` are substituted. No expression evaluation,
        // no code execution, no provider access.
        "prompt" => InvocationReply::Succeeded {
            output: component
                .prefix
                .replace("{in}", &input)
                .replace("{context}", &context),
        },
        "context_source"
        | "context_window"
        | "context_select"
        | "context_merge"
        | "memory_read"
        | "memory_propose"
        | "prompt_template"
        | "condition"
        | "condition_bool"
        | "interaction_request" => {
            match crate::context_compose::simulate_context(
                component.behavior.as_str(),
                &component.prefix,
                &input,
                &context,
            ) {
                Ok(output) => InvocationReply::Succeeded { output },
                Err(_) => InvocationReply::Failed { failure: None },
            }
        }
        "state_not" => {
            let flag = request.inputs.get("flag").map_or("", String::as_str);
            match crate::context_compose::simulate_context("state_not", &component.prefix, flag, "")
            {
                Ok(output) => InvocationReply::Succeeded { output },
                Err(_) => InvocationReply::Failed { failure: None },
            }
        }
        "react_model" => react_model_action(&component.prefix, &input, &context),
        "react_model_final" => react_model_final_action(&input),
        "react_parser" => InvocationReply::Succeeded {
            output: react_action_code(&input).to_string(),
        },
        "react_tool" => react_tool_call(component, &input),
        _ => InvocationReply::Failed {
            failure: component.failure.clone(),
        },
    }
}

/// Stable failure pin for an action outside the registered tool catalog.
pub(crate) const UNKNOWN_TOOL_FAILURE: &str = "agentflow.test.semantic@1/UnknownTool";
/// Stable failure pin for an unparseable model action envelope.
pub(crate) const BAD_ACTION_FAILURE: &str = "agentflow.test.semantic@1/BadAction";

/// The deterministic local model. It is a pure function of the task input and
/// the transcript assembled on the context port: a prior observation drives a
/// final answer, otherwise the task is dispatched to the configured tool.
/// Tests never specify the per-round branch; the model decides from context.
fn react_model_action(default_tool: &str, input: &str, context: &str) -> InvocationReply {
    let tool = if default_tool.is_empty() {
        "search"
    } else {
        default_tool
    };
    if input.trim().is_empty() {
        return InvocationReply::Succeeded {
            output: "action=unknown&reason=empty_task".to_owned(),
        };
    }
    if let Some(observation) = context.rsplit("obs=").next() {
        if !observation.is_empty() && context.contains("obs=") {
            let answer = observation.split('|').next().unwrap_or(observation);
            return InvocationReply::Succeeded {
                output: format!("action=final&answer={answer}"),
            };
        }
    }
    InvocationReply::Succeeded {
        output: format!("action=tool&tool={tool}&args={input}"),
    }
}

/// The deterministic immediate-final model. Its first and only action is a
/// structured final answer derived from the task input, regardless of the
/// assembled context. It supports the user scenario where a harness finishes
/// with zero business tool calls: the SELECT latch then takes the final
/// branch and no later round can open. An empty task still fails closed with
/// the same unknown envelope as [`react_model_action`].
fn react_model_final_action(input: &str) -> InvocationReply {
    if input.trim().is_empty() {
        return InvocationReply::Succeeded {
            output: "action=unknown&reason=empty_task".to_owned(),
        };
    }
    InvocationReply::Succeeded {
        output: format!("action=final&answer={input}"),
    }
}

/// Maps a model action envelope to the branch ordinal the reducer evaluates:
/// 1 tool, 2 final, 3 unknown.
fn react_action_code(action: &str) -> u8 {
    // Delegates to the typed envelope parser while keeping the historical
    // ordinal mapping (1 tool, 2 final, 3 unknown) byte-for-byte identical.
    crate::envelope::parser_ordinal(action)
}

/// Validates the requested tool against the component catalog and returns a
/// deterministic observation string. An unknown tool fails closed with the
/// pinned unknown-tool failure rather than inventing a result.
fn react_tool_call(component: &SimulatedComponent, action: &str) -> InvocationReply {
    let Some(rest) = action.strip_prefix("action=tool&") else {
        return InvocationReply::Failed {
            failure: Some(BAD_ACTION_FAILURE.to_owned()),
        };
    };
    let mut tool = None;
    let mut args = String::new();
    for field in rest.split('&') {
        if let Some(name) = field.strip_prefix("tool=") {
            tool = Some(name);
        } else if let Some(value) = field.strip_prefix("args=") {
            value.clone_into(&mut args);
        }
    }
    let Some(tool) = tool else {
        return InvocationReply::Failed {
            failure: Some(BAD_ACTION_FAILURE.to_owned()),
        };
    };
    if !component.tool_catalog.iter().any(|name| name == tool) {
        return InvocationReply::Failed {
            failure: Some(
                component
                    .failure
                    .clone()
                    .unwrap_or_else(|| UNKNOWN_TOOL_FAILURE.to_owned()),
            ),
        };
    }
    InvocationReply::Succeeded {
        output: format!("obs={tool}:{args}"),
    }
}

fn check_components(document: &WorkflowDocument) -> Result<(), CompositionError> {
    for node in &document.composition.nodes {
        let Some(name) = component_of(&node.kind) else {
            continue;
        };
        let Some(component) = document.components.get(name) else {
            return Err(CompositionError::new(
                "component_unregistered",
                format!("component {name} is not in the experimental registry"),
            ));
        };
        let expected_role = match &node.kind {
            NodeKind::Agent { .. } => "agent",
            NodeKind::Tool { .. } => "tool",
            _ => "invoke",
        };
        if component.role != expected_role {
            return Err(CompositionError::new(
                "component_role_rejected",
                format!(
                    "component {name} role {} is not {expected_role}",
                    component.role
                ),
            ));
        }
        if component.support != "simulated" {
            return Err(CompositionError::new(
                "component_support_rejected",
                format!(
                    "component {name} support {} is not simulated",
                    component.support
                ),
            ));
        }
        // The experimental assembly pin is the frozen identity format
        // `experimental-sim/{name}@{version}` — the same expectation the
        // component registry applies when it builds definitions from this
        // document, and the form every template and example emits.
        let pin = format!("experimental-sim/{}@{}", component.name, component.version);
        if component.assembly_pin != pin {
            return Err(CompositionError::new(
                "component_pin_rejected",
                format!("component {name} pin is not the experimental assembly pin"),
            ));
        }
    }
    Ok(())
}

fn component_of(kind: &NodeKind) -> Option<&str> {
    match kind {
        NodeKind::Agent { component } | NodeKind::Tool { component } => Some(component),
        _ => None,
    }
}

fn validate_skill_instance_pin(
    skills: &crate::skill::SkillLibrary,
    instance: &crate::module::ModuleInstance,
) -> Result<(), CompositionError> {
    if skills.get(&instance.module, &instance.version).is_some() {
        skills.resolve_contract_pin(
            &instance.module,
            &instance.version,
            &instance.digest,
            instance.skill_digest.as_deref().unwrap_or(""),
        )?;
    } else if instance.skill_digest.is_some() {
        return Err(CompositionError::new(
            "skill_contract_pin_on_plain_module",
            format!(
                "plain module reference {}@{} carries a skill contract pin",
                instance.module, instance.version
            ),
        ));
    }
    Ok(())
}

/// Digest binding every embedded full Skill contract and every verified Skill
/// occurrence, including nested instance paths, both pins and actual parameter
/// bindings. Deterministic authoring evidence only; it is not a new hash domain.
fn skill_binding_digest(
    skills: &[crate::skill::SkillDefinition],
    provenance: Option<&ExpansionProvenance>,
) -> String {
    let contracts = skills
        .iter()
        .map(|skill| {
            serde_json::json!({
                "id": skill.id,
                "version": skill.version,
                "contract_digest": skill.digest_hex(),
                "module_digest": skill.module.digest_hex(),
            })
        })
        .collect::<Vec<_>>();
    let occurrences = provenance
        .into_iter()
        .flat_map(|rows| rows.instances.iter())
        .filter(|record| record.skill_digest.is_some())
        .map(|record| {
            serde_json::json!({
                "instance_id": record.instance_id,
                "path": record.path,
                "module": record.module,
                "version": record.version,
                "module_digest": record.digest,
                "contract_digest": record.skill_digest,
                "bindings": record.bindings,
            })
        })
        .collect::<Vec<_>>();
    let material = serde_json::json!({
        "contracts": contracts,
        "occurrences": occurrences,
    })
    .to_string();
    let mut hex = String::new();
    for byte in internal_sha2(material.as_bytes()) {
        write!(hex, "{byte:02x}").expect("writing to a String cannot fail");
    }
    hex
}

fn parse_component(value: &Value) -> Result<SimulatedComponent, CompositionError> {
    let object = object(value, "component")?;
    let name = required_str(object, "name")?;
    let version = required_str(object, "version")?;
    if version.is_empty() || version == "latest" {
        return Err(CompositionError::new(
            "component_version_rejected",
            format!("component {name} version must be an exact experimental pin"),
        ));
    }
    let behavior = required_str(object, "behavior")?;
    if !matches!(
        behavior.as_str(),
        "prefix"
            | "echo"
            | "join"
            | "pair"
            | "fail"
            | "prompt"
            | "prompt_template"
            | "context_window"
            | "context_source"
            | "context_select"
            | "context_merge"
            | "memory_read"
            | "memory_propose"
            | "condition"
            | "condition_bool"
            | "state_not"
            | "interaction_request"
            | "react_model"
            | "react_model_final"
            | "react_parser"
            | "react_tool"
    ) {
        return Err(CompositionError::new(
            "component_behavior_rejected",
            format!("component {name} behavior {behavior} is not a local simulator"),
        ));
    }
    let support = required_str(object, "support")?;
    if support != "simulated" {
        return Err(CompositionError::new(
            "component_support_rejected",
            "only simulated local components are admitted",
        ));
    }
    let pin = optional_str(object, "assembly_pin")?
        .unwrap_or_else(|| format!("experimental-sim/{name}@{version}"));
    if pin.contains("component-contract") {
        return Err(CompositionError::new(
            "production_pin_refused",
            "an experimental simulator cannot claim a component-contract digest",
        ));
    }
    let tool_catalog = match object.get("tool_catalog") {
        Some(Value::Array(rows)) => rows
            .iter()
            .map(|row| {
                row.as_str().map(str::to_owned).ok_or_else(|| {
                    CompositionError::new(
                        "workflow_field_rejected",
                        "tool_catalog must be an array of strings",
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => {
            return Err(CompositionError::new(
                "workflow_field_rejected",
                "tool_catalog must be an array",
            ));
        }
        None => Vec::new(),
    };
    Ok(SimulatedComponent {
        assembly_pin: pin,
        name,
        version,
        role: required_str(object, "role")?,
        behavior,
        prefix: optional_str(object, "prefix")?.unwrap_or_default(),
        support,
        failure: optional_str(object, "failure")?,
        tool_catalog,
    })
}

fn parse_input(object: &Map<String, Value>) -> Result<NodeKind, CompositionError> {
    let name = required_str(object, "name")?;
    let value_type = optional_str(object, "value_type")?.unwrap_or_else(|| "string".to_owned());
    if !matches!(value_type.as_str(), "string" | "int64" | "bool") {
        return Err(CompositionError::new(
            "unsupported_input_type",
            format!("input {name} type {value_type} is not string, int64, or bool"),
        ));
    }
    let default_value = optional_str(object, "default")?;
    if let Some(default_value) = &default_value {
        let valid = match value_type.as_str() {
            "string" => true,
            "int64" => default_value.parse::<i64>().is_ok(),
            "bool" => matches!(default_value.as_str(), "true" | "false"),
            _ => false,
        };
        if !valid {
            return Err(CompositionError::new(
                "input_type_mismatch",
                format!("default for {name} is not {value_type}"),
            ));
        }
    }
    Ok(NodeKind::Input {
        name,
        value_type,
        default_value,
    })
}

/// Parses one native (non-module) authoring node. Shared by the workflow
/// document and the reusable-module JSON format.
pub(crate) fn parse_native_node(value: &Value) -> Result<Node, CompositionError> {
    let object = object(value, "node")?;
    let id = required_str(object, "id")?;
    let kind = required_str(object, "kind")?;
    let kind = match kind.as_str() {
        "input" => parse_input(object)?,
        "agent" => NodeKind::Agent {
            component: required_str(object, "component")?,
        },
        "tool" => NodeKind::Tool {
            component: required_str(object, "component")?,
        },
        "sequence" => NodeKind::Sequence {
            children: string_list(object, "children")?,
        },
        "branch" => NodeKind::Branch {
            selector: required_i64(object, "selector")?,
            cases: required_array(object, "cases")?
                .iter()
                .map(parse_case)
                .collect::<Result<Vec<_>, _>>()?,
        },
        "retry" => NodeKind::Retry {
            child: required_str(object, "child")?,
        },
        "handle" => NodeKind::Handle {
            child: required_str(object, "child")?,
            handler: required_str(object, "handler")?,
            failure: parse_failure(required_value(object, "failure")?)?,
        },
        "parallel" => NodeKind::Parallel {
            branches: string_list(object, "branches")?,
        },
        "loop" => NodeKind::Loop {
            items: optional_string_list(object, "items")?,
            body: required_str(object, "body")?,
        },
        "bounded_while" => {
            let max_iterations = required_u64(object, "max_iterations")?;
            let max_iterations = u32::try_from(max_iterations).map_err(|_| {
                CompositionError::new("while_bound_rejected", "max_iterations does not fit u32")
            })?;
            let stop_token = optional_str(object, "stop_token")?;
            if stop_token.as_deref() == Some("") {
                return Err(CompositionError::new(
                    "while_bound_rejected",
                    "bounded while stop_token must be non-empty when present",
                ));
            }
            NodeKind::BoundedWhile {
                body: required_str(object, "body")?,
                max_iterations,
                initial_carry: required_str(object, "initial_carry")?,
                continue_token: required_str(object, "continue_token")?,
                stop_token,
                guard: object
                    .get("guard")
                    .map(crate::context_compose::parse_state_expr_json)
                    .transpose()?,
                carry_type: optional_str(object, "carry_type")?,
            }
        }
        "output" => NodeKind::Output {
            name: required_str(object, "name")?,
        },
        other => {
            return Err(CompositionError::new(
                "workflow_kind_rejected",
                format!("node kind {other} is not in the experimental catalog"),
            ));
        }
    };
    Ok(Node { id, kind })
}

fn parse_case(value: &Value) -> Result<BranchCase, CompositionError> {
    let object = object(value, "case")?;
    let ordinal = required_u64(object, "ordinal")?;
    let ordinal = u32::try_from(ordinal).map_err(|_| {
        CompositionError::new("workflow_case_rejected", "case ordinal does not fit u32")
    })?;
    Ok(BranchCase {
        ordinal,
        child: required_str(object, "child")?,
    })
}

fn parse_failure(value: &Value) -> Result<FailurePin, CompositionError> {
    let object = object(value, "failure")?;
    Ok(FailurePin {
        specification_id: required_str(object, "specification_id")?,
        type_name: required_str(object, "type_name")?,
        digest_hex: required_str(object, "digest_hex")?,
    })
}

fn parse_edge(value: &Value) -> Result<Edge, CompositionError> {
    let object = object(value, "edge")?;
    Ok(Edge {
        from: required_str(object, "from")?,
        from_port: required_str(object, "from_port")?,
        to: required_str(object, "to")?,
        to_port: required_str(object, "to_port")?,
    })
}

fn parse_projections(
    value: Option<&Value>,
) -> Result<Vec<crate::structured::DataProjection>, CompositionError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    for row in array(value, "data_projections")? {
        let object = object(row, "data projection")?;
        let field = optional_str(object, "field")?;
        let index = match object.get("index") {
            None => None,
            Some(value) => Some(u32::try_from(required_u64_value(value)?).map_err(|_| {
                CompositionError::new(
                    "collection_index_rejected",
                    "projection index does not fit u32",
                )
            })?),
        };
        if field.is_none() && index.is_none() {
            return Err(CompositionError::new(
                "projection_rejected",
                "a data projection needs a field or an index",
            ));
        }
        rows.push(crate::structured::DataProjection {
            to: required_str(object, "to")?,
            to_port: required_str(object, "to_port")?,
            projection: crate::structured::StringProjection { field, index },
        });
    }
    Ok(rows)
}

fn required_u64_value(value: &Value) -> Result<u64, CompositionError> {
    value.as_u64().ok_or_else(|| {
        CompositionError::new(
            "collection_index_rejected",
            "projection index must be an unsigned integer",
        )
    })
}

fn parse_output_map(
    value: Option<&Value>,
) -> Result<Vec<crate::structured::OutputMapRow>, CompositionError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    for row in array(value, "output_map")? {
        let object = object(row, "output map")?;
        rows.push(crate::structured::OutputMapRow {
            name: required_str(object, "name")?,
            node: required_str(object, "node")?,
            port: required_str(object, "port")?,
        });
    }
    Ok(rows)
}

fn projection_json(row: &crate::structured::DataProjection) -> Value {
    let mut object = serde_json::json!({
        "to": row.to,
        "to_port": row.to_port,
    });
    if let Some(field) = &row.projection.field {
        object
            .as_object_mut()
            .expect("object")
            .insert("field".to_owned(), Value::String(field.clone()));
    }
    if let Some(index) = row.projection.index {
        object
            .as_object_mut()
            .expect("object")
            .insert("index".to_owned(), Value::from(index));
    }
    object
}

fn output_map_json(row: &crate::structured::OutputMapRow) -> Value {
    serde_json::json!({
        "name": row.name,
        "node": row.node,
        "port": row.port,
    })
}

/// Stable JSON for one native authoring node. Shared with module export so a
/// module body and a workflow document use exactly the same node encoding.
pub(crate) fn export_authoring_node(node: &Node) -> Value {
    let mut object = Map::new();
    object.insert("id".to_owned(), Value::String(node.id.clone()));
    match &node.kind {
        NodeKind::Input {
            name,
            value_type,
            default_value,
        } => {
            object.insert("kind".to_owned(), Value::String("input".to_owned()));
            object.insert("name".to_owned(), Value::String(name.clone()));
            object.insert("value_type".to_owned(), Value::String(value_type.clone()));
            if let Some(default_value) = default_value {
                object.insert("default".to_owned(), Value::String(default_value.clone()));
            }
        }
        NodeKind::Agent { component } => {
            object.insert("kind".to_owned(), Value::String("agent".to_owned()));
            object.insert("component".to_owned(), Value::String(component.clone()));
        }
        NodeKind::Tool { component } => {
            object.insert("kind".to_owned(), Value::String("tool".to_owned()));
            object.insert("component".to_owned(), Value::String(component.clone()));
        }
        NodeKind::Sequence { children } => {
            object.insert("kind".to_owned(), Value::String("sequence".to_owned()));
            object.insert("children".to_owned(), string_values(children));
        }
        NodeKind::Branch { selector, cases } => {
            object.insert("kind".to_owned(), Value::String("branch".to_owned()));
            object.insert("selector".to_owned(), Value::from(*selector));
            object.insert(
                "cases".to_owned(),
                Value::Array(
                    cases
                        .iter()
                        .map(|case| {
                            serde_json::json!({
                                "ordinal": case.ordinal,
                                "child": case.child,
                            })
                        })
                        .collect(),
                ),
            );
        }
        NodeKind::Retry { child } => {
            object.insert("kind".to_owned(), Value::String("retry".to_owned()));
            object.insert("child".to_owned(), Value::String(child.clone()));
        }
        NodeKind::Handle {
            child,
            failure,
            handler,
        } => {
            object.insert("kind".to_owned(), Value::String("handle".to_owned()));
            object.insert("child".to_owned(), Value::String(child.clone()));
            object.insert("handler".to_owned(), Value::String(handler.clone()));
            object.insert(
                "failure".to_owned(),
                serde_json::json!({
                    "specification_id": failure.specification_id,
                    "type_name": failure.type_name,
                    "digest_hex": failure.digest_hex,
                }),
            );
        }
        NodeKind::Parallel { branches } => {
            object.insert("kind".to_owned(), Value::String("parallel".to_owned()));
            object.insert("branches".to_owned(), string_values(branches));
        }
        NodeKind::Loop { items, body } => {
            object.insert("kind".to_owned(), Value::String("loop".to_owned()));
            object.insert("items".to_owned(), string_values(items));
            object.insert("body".to_owned(), Value::String(body.clone()));
        }
        NodeKind::BoundedWhile {
            body,
            max_iterations,
            initial_carry,
            continue_token,
            stop_token,
            guard,
            carry_type,
        } => {
            object.insert("kind".to_owned(), Value::String("bounded_while".to_owned()));
            object.insert("body".to_owned(), Value::String(body.clone()));
            object.insert("max_iterations".to_owned(), Value::from(*max_iterations));
            object.insert(
                "initial_carry".to_owned(),
                Value::String(initial_carry.clone()),
            );
            object.insert(
                "continue_token".to_owned(),
                Value::String(continue_token.clone()),
            );
            if let Some(stop_token) = stop_token {
                object.insert("stop_token".to_owned(), Value::String(stop_token.clone()));
            }
            if let Some(guard) = guard {
                object.insert(
                    "guard".to_owned(),
                    crate::context_compose::state_expr_json(guard),
                );
            }
            if let Some(carry_type) = carry_type {
                object.insert("carry_type".to_owned(), Value::String(carry_type.clone()));
            }
        }
        NodeKind::Output { name } => {
            object.insert("kind".to_owned(), Value::String("output".to_owned()));
            object.insert("name".to_owned(), Value::String(name.clone()));
        }
    }
    Value::Object(object)
}

fn string_values(values: &[String]) -> Value {
    Value::Array(values.iter().cloned().map(Value::String).collect())
}

fn object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>, CompositionError> {
    value.as_object().ok_or_else(|| {
        CompositionError::new(
            "workflow_shape_rejected",
            format!("{what} must be an object"),
        )
    })
}

fn required_value<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a Value, CompositionError> {
    object.get(key).ok_or_else(|| {
        CompositionError::new("workflow_field_missing", format!("missing field {key}"))
    })
}

fn required_str(object: &Map<String, Value>, key: &str) -> Result<String, CompositionError> {
    required_value(object, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| {
            CompositionError::new(
                "workflow_field_rejected",
                format!("field {key} must be a string"),
            )
        })
}

fn optional_str(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, CompositionError> {
    match object.get(key) {
        None => Ok(None),
        Some(value) => value
            .as_str()
            .map(|text| Some(text.to_owned()))
            .ok_or_else(|| {
                CompositionError::new(
                    "workflow_field_rejected",
                    format!("field {key} must be a string"),
                )
            }),
    }
}

fn required_u64(object: &Map<String, Value>, key: &str) -> Result<u64, CompositionError> {
    required_value(object, key)?.as_u64().ok_or_else(|| {
        CompositionError::new(
            "workflow_field_rejected",
            format!("field {key} must be an unsigned integer"),
        )
    })
}

fn required_i64(object: &Map<String, Value>, key: &str) -> Result<i64, CompositionError> {
    required_value(object, key)?.as_i64().ok_or_else(|| {
        CompositionError::new(
            "workflow_field_rejected",
            format!("field {key} must be an integer"),
        )
    })
}

fn required_array<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a [Value], CompositionError> {
    array(required_value(object, key)?, key)
}

fn array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], CompositionError> {
    value.as_array().map(Vec::as_slice).ok_or_else(|| {
        CompositionError::new(
            "workflow_field_rejected",
            format!("field {key} must be an array"),
        )
    })
}

fn optional_string_list(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Vec<String>, CompositionError> {
    match object.get(key) {
        None => Ok(Vec::new()),
        Some(_) => string_list(object, key),
    }
}

fn string_list(object: &Map<String, Value>, key: &str) -> Result<Vec<String>, CompositionError> {
    required_array(object, key)?
        .iter()
        .map(|value| {
            value.as_str().map(str::to_owned).ok_or_else(|| {
                CompositionError::new(
                    "workflow_field_rejected",
                    format!("field {key} must be an array of strings"),
                )
            })
        })
        .collect()
}
