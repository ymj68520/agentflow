//! User-defined agent harness templates assembled from minimal components.
//!
//! A harness is not a fifteenth opcode and not a fixed JSON fixture. The
//! [`HarnessBuilder`] lets a user compose the thirteen minimal harness
//! components — Input, Output, Model, Tool, Prompt, Context, Parse, Validate,
//! Decision, Loop, Retry, Recovery, Stop — into an authoring graph that lowers
//! onto the frozen 13 opcodes through the unchanged composition path. The four
//! named templates ([`react`], [`plan_execute_review`],
//! [`generate_critique_refine`], [`router_specialist`]) are *generated* from
//! user configuration, and [`HarnessBuilder`] itself is the fifth harness: a
//! user-assembled pattern with no pre-written graph.
//!
//! The agent loop stays compile-time bounded unrolling
//! ([`crate::document::COMPILE_TIME_BOUNDED_UNROLLING`]): the round count is a
//! declared configuration value, every round gets a stable identity
//! (`round{n}` / `model{n}` / `decide{n}`), the size is capped, and each round
//! closes through a reducer-evaluated SELECT latch so an unselected round
//! makes zero handler calls. A native dynamic `while` is not in the frozen
//! opcode set and is deliberately not invented here.
//!
//! Every model decision is real: the deterministic local model emits a
//! structured envelope, the parser turns it into an int64 branch ordinal, the
//! reducer evaluates the selector, and the tool observation re-enters the next
//! model turn through the context port. After a Final latch no later business
//! component is reachable.

use crate::error::CompositionError;
use crate::model::{BranchCase, Edge, FailurePin, Node, NodeKind};
use crate::module::{BodyNode, ModuleDefinition, ModuleGraph, ModulePort};
use serde_json::{Value, json};

/// Upper bound on unrolled harness rounds. Together with the module expansion
/// cap this keeps an authoring mistake from materializing a huge graph.
pub const HARNESS_MAX_ROUNDS: u32 = 16;

/// The thirteen minimal harness components a user may assemble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HarnessPart {
    /// Typed run parameter.
    Input,
    /// Workflow result extraction.
    Output,
    /// Model INVOKE (deterministic local simulator).
    Model,
    /// Tool INVOKE (deterministic local simulator).
    Tool,
    /// Prompt string assembly over value ports.
    Prompt,
    /// Context/transcript assembly on the context port.
    Context,
    /// Structured envelope → int64 parse.
    Parse,
    /// Typed validation that fails closed.
    Validate,
    /// Reducer-evaluated SELECT decision.
    Decision,
    /// Bounded compile-time unrolled loop.
    Loop,
    /// Finite retry budget.
    Retry,
    /// Pinned-failure recovery handler.
    Recovery,
    /// Terminal stop (final answer or fail-closed stop).
    Stop,
}

impl HarnessPart {
    /// The existing composition kind/opcode that realizes the part.
    #[must_use]
    pub fn realization(self) -> (&'static str, &'static str) {
        match self {
            HarnessPart::Input => ("input", "run_parameter"),
            HarnessPart::Output => ("output", "workflow_output"),
            HarnessPart::Model | HarnessPart::Tool => ("agent/tool", "invoke"),
            HarnessPart::Prompt | HarnessPart::Context => ("invoke(pair/join)", "invoke"),
            HarnessPart::Parse | HarnessPart::Validate => ("tool(int64 output)", "invoke"),
            HarnessPart::Decision => ("branch", "select"),
            HarnessPart::Loop => ("bounded unroll", "iterate/compile_time_unroll"),
            HarnessPart::Retry => ("retry", "retry"),
            HarnessPart::Recovery => ("handle", "handle"),
            HarnessPart::Stop => ("terminal lifecycle", "lifecycle"),
        }
    }
}

/// One local simulator component the builder needs to register in a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentSpec {
    /// Component name.
    pub name: String,
    /// Exact version token.
    pub version: String,
    /// `agent` or `tool`.
    pub role: &'static str,
    /// Admitted simulator behavior.
    pub behavior: String,
    /// Prefix for prefix/join behaviors.
    pub prefix: String,
    /// Pinned failure identity when the behavior can fail.
    pub failure: Option<String>,
    /// Allowed tool names for `react_tool`.
    pub tool_catalog: Vec<String>,
}

impl ComponentSpec {
    fn pin(&self) -> String {
        format!("experimental-sim/{}@{}", self.name, self.version)
    }

    fn json(&self) -> Value {
        let mut object = json!({
            "name": self.name,
            "version": self.version,
            "role": self.role,
            "behavior": self.behavior,
            "prefix": self.prefix,
            "assembly_pin": self.pin(),
            "support": "simulated",
        });
        if let Some(failure) = &self.failure {
            object
                .as_object_mut()
                .expect("object")
                .insert("failure".to_owned(), Value::String(failure.clone()));
        }
        if !self.tool_catalog.is_empty() {
            object.as_object_mut().expect("object").insert(
                "tool_catalog".to_owned(),
                Value::Array(
                    self.tool_catalog
                        .iter()
                        .map(|name| Value::String(name.clone()))
                        .collect(),
                ),
            );
        }
        object
    }
}

/// User configuration for a generated harness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessConfig {
    /// Workflow name.
    pub name: String,
    /// Maximum unrolled model rounds (1..=[`HARNESS_MAX_ROUNDS`]).
    pub max_rounds: u32,
    /// Tool names the simulated tool component may dispatch.
    pub tool_catalog: Vec<String>,
    /// Tool a first-round model action selects.
    pub default_tool: String,
}

impl HarnessConfig {
    /// A bounded default config used by tests and examples.
    #[must_use]
    pub fn bounded(name: &str, max_rounds: u32) -> Self {
        Self {
            name: name.to_owned(),
            max_rounds,
            tool_catalog: vec!["search".to_owned()],
            default_tool: "search".to_owned(),
        }
    }
}

/// A fully assembled harness: native authoring graph plus the simulator
/// components, budget envelope and lowering marker it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessAssembly {
    /// Workflow name.
    pub name: String,
    /// Authoring graph. Module instances are allowed; they are not opcodes.
    pub graph: ModuleGraph,
    /// Simulator component declarations.
    pub components: Vec<ComponentSpec>,
    /// Embedded module documents, when the graph instances a module.
    pub modules: Vec<Value>,
    /// Pre-dispatch budget envelope as a workflow JSON fragment.
    pub budgets: Value,
    /// Whether the graph uses compile-time bounded unrolling.
    pub bounded_unrolling: bool,
    /// Admit `RunCancelRequested` before any handler call. Not an opcode.
    pub cancel_before_start: bool,
    /// String projections emitted as `data_projections`. Empty for templates.
    pub projections: Vec<crate::structured::DataProjection>,
    /// Named mapping of node outputs. Empty for templates.
    pub output_map: Vec<crate::structured::OutputMapRow>,
    /// Per-node invocation restrictions. Empty preserves the historical path.
    pub invocation_policies:
        std::collections::BTreeMap<String, crate::invocation::InvocationPolicy>,
}

impl HarnessAssembly {
    /// Renders the complete `agentflow.workflow.experimental` document text.
    #[must_use]
    pub fn to_workflow_json(&self) -> String {
        let graph = crate::module::graph_to_value(&self.graph);
        let mut document = json!({
            "format": crate::document::WORKFLOW_FORMAT,
            "format_version": crate::document::WORKFLOW_FORMAT_VERSION,
            "name": self.name,
            "root": graph["root"],
            "nodes": graph["nodes"],
            "edges": graph["edges"],
            "components": self.components.iter().map(ComponentSpec::json).collect::<Vec<_>>(),
            "budgets": self.budgets,
        });
        if !self.modules.is_empty() {
            document
                .as_object_mut()
                .expect("object")
                .insert("modules".to_owned(), Value::Array(self.modules.clone()));
        }
        if self.bounded_unrolling {
            document.as_object_mut().expect("object").insert(
                "lowering".to_owned(),
                Value::String(crate::document::COMPILE_TIME_BOUNDED_UNROLLING.to_owned()),
            );
        }
        if self.cancel_before_start {
            document.as_object_mut().expect("object").insert(
                "cancel".to_owned(),
                Value::String("before_start".to_owned()),
            );
        }
        if !self.projections.is_empty() {
            document.as_object_mut().expect("object").insert(
                "data_projections".to_owned(),
                Value::Array(
                    self.projections
                        .iter()
                        .map(|row| {
                            let mut object = json!({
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
                        })
                        .collect(),
                ),
            );
        }
        if !self.output_map.is_empty() {
            document.as_object_mut().expect("object").insert(
                "output_map".to_owned(),
                Value::Array(
                    self.output_map
                        .iter()
                        .map(|row| {
                            json!({
                                "name": row.name,
                                "node": row.node,
                                "port": row.port,
                            })
                        })
                        .collect(),
                ),
            );
        }
        if !self.invocation_policies.is_empty() {
            document.as_object_mut().expect("workflow object").insert(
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
        document.to_string()
    }

    /// Wraps the harness graph as a reusable module with a `task` input and
    /// `result` output port. The harness components stay declared by the
    /// consuming workflow document; the module owns only the graph shape.
    ///
    /// # Errors
    /// [`CompositionError`] when module validation rejects the wrapper.
    pub fn as_module(&self, id: &str, version: &str) -> Result<ModuleDefinition, CompositionError> {
        // The terminal stop component feeds the module result port. The
        // builder convention names stop components `h-stop`; take the last
        // authored stop so the final round's answer is exposed.
        let stop_id = self
            .graph
            .nodes
            .iter()
            .rev()
            .find_map(|node| match node {
                BodyNode::Native(node) => match &node.kind {
                    NodeKind::Tool { component } | NodeKind::Agent { component }
                        if component == "h-stop" =>
                    {
                        Some(node.id.clone())
                    }
                    _ => None,
                },
                BodyNode::Instance(_) => None,
            })
            .ok_or_else(|| {
                CompositionError::new(
                    "harness_module_rejected",
                    "harness has no h-stop component to expose as a module output",
                )
            })?;
        let mut nodes = self.graph.nodes.clone();
        let mut edges = self.graph.edges.clone();
        let out_id = "mod-out-result";
        nodes.push(BodyNode::Native(Node {
            id: out_id.to_owned(),
            kind: NodeKind::Output {
                name: "result".to_owned(),
            },
        }));
        edges.push(Edge {
            from: stop_id,
            from_port: "out".to_owned(),
            to: out_id.to_owned(),
            to_port: "in".to_owned(),
        });
        let body = ModuleGraph {
            root: self.graph.root.clone(),
            nodes,
            edges,
        };
        let capabilities = self
            .components
            .iter()
            .map(|component| component.name.clone())
            .collect();
        Ok(ModuleDefinition {
            id: id.to_owned(),
            version: version.to_owned(),
            inputs: vec![ModulePort {
                name: "task".to_owned(),
                value_type: "string".to_owned(),
                required: true,
                default: None,
            }],
            outputs: vec![ModulePort {
                name: "result".to_owned(),
                value_type: "string".to_owned(),
                required: true,
                default: None,
            }],
            // Round count is compile-time builder configuration, not a
            // runtime module parameter.
            params: vec![],
            capabilities,
            body,
        })
    }
}

/// Fluent builder for user-assembled harnesses. Every emitted node is a
/// native composition kind; the builder never invents an opcode.
pub struct HarnessBuilder {
    name: String,
    nodes: Vec<BodyNode>,
    edges: Vec<Edge>,
    components: Vec<ComponentSpec>,
    bounded_unrolling: bool,
}

impl HarnessBuilder {
    /// Creates an empty builder for one workflow name.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            nodes: Vec::new(),
            edges: Vec::new(),
            components: Vec::new(),
            bounded_unrolling: false,
        }
    }

    /// Adds a typed input node.
    pub fn input(&mut self, id: &str, name: &str, value_type: &str) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Input {
                name: name.to_owned(),
                value_type: value_type.to_owned(),
                default_value: None,
            },
        });
        self
    }

    /// Seals an omitted run input. Existing callers that do not set a default
    /// keep `default_value: None`.
    pub fn set_input_default(&mut self, id: &str, default_value: &str) {
        for node in &mut self.nodes {
            let BodyNode::Native(node) = node else {
                continue;
            };
            if node.id != id {
                continue;
            }
            if let NodeKind::Input {
                default_value: slot,
                ..
            } = &mut node.kind
            {
                *slot = Some(default_value.to_owned());
            }
        }
    }

    /// Adds an agent (model/prompt) node.
    pub fn agent(&mut self, id: &str, component: &str) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Agent {
                component: component.to_owned(),
            },
        });
        self
    }

    /// Adds a tool (tool/parse/validate/stop) node.
    pub fn tool(&mut self, id: &str, component: &str) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Tool {
                component: component.to_owned(),
            },
        });
        self
    }

    /// Adds a sequence of child ids.
    pub fn sequence(&mut self, id: &str, children: &[&str]) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Sequence {
                children: children.iter().map(|child| (*child).to_owned()).collect(),
            },
        });
        self
    }

    /// Adds a SELECT branch with `(ordinal, child)` cases and a dynamic selector.
    pub fn branch(&mut self, id: &str, cases: &[(u32, String)]) -> &mut Self {
        self.branch_with_selector(id, 0, cases)
    }

    /// Adds a SELECT branch. Selector `0` is dynamic when a `selector` edge exists.
    pub fn branch_with_selector(
        &mut self,
        id: &str,
        selector: i64,
        cases: &[(u32, String)],
    ) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Branch {
                selector,
                cases: cases
                    .iter()
                    .map(|(ordinal, child)| BranchCase {
                        ordinal: *ordinal,
                        child: child.clone(),
                    })
                    .collect(),
            },
        });
        self
    }

    /// Adds a retry node around one child.
    pub fn retry(&mut self, id: &str, child: &str) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Retry {
                child: child.to_owned(),
            },
        });
        self
    }

    /// Adds a handle node matching one pinned failure.
    pub fn handle(
        &mut self,
        id: &str,
        child: &str,
        handler: &str,
        failure: FailurePin,
    ) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Handle {
                child: child.to_owned(),
                handler: handler.to_owned(),
                failure,
            },
        });
        self
    }

    /// Adds a bounded WHILE. The default guard is `carry == continue_token`.
    /// `stop_token` lowers to `carry != stop_token` on the same slot. Both
    /// stay on `IterateBody::While`, not a fourteenth opcode.
    pub fn bounded_while(
        &mut self,
        id: &str,
        body: &str,
        max_iterations: u32,
        initial_carry: &str,
        continue_token: &str,
        stop_token: Option<&str>,
    ) -> &mut Self {
        self.bounded_while_typed(
            id,
            body,
            max_iterations,
            initial_carry,
            continue_token,
            stop_token,
            None,
        )
    }

    /// Adds a bounded WHILE with an optional typed guard. The guard uses the
    /// existing experimental `StateExpr` and lowers to canonical expressions.
    #[allow(clippy::too_many_arguments)]
    pub fn bounded_while_typed(
        &mut self,
        id: &str,
        body: &str,
        max_iterations: u32,
        initial_carry: &str,
        continue_token: &str,
        stop_token: Option<&str>,
        guard: Option<crate::context_compose::StateExpr>,
    ) -> &mut Self {
        self.bounded_while_state(
            id,
            body,
            max_iterations,
            initial_carry,
            continue_token,
            stop_token,
            guard,
            None,
        )
    }

    /// Adds a bounded WHILE with an explicit scalar carry type. The initial
    /// value is parsed only according to that declaration, never by appearance.
    #[allow(clippy::too_many_arguments)]
    pub fn bounded_while_state(
        &mut self,
        id: &str,
        body: &str,
        max_iterations: u32,
        initial_carry: &str,
        continue_token: &str,
        stop_token: Option<&str>,
        guard: Option<crate::context_compose::StateExpr>,
        carry_type: Option<&str>,
    ) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::BoundedWhile {
                body: body.to_owned(),
                max_iterations,
                initial_carry: initial_carry.to_owned(),
                continue_token: continue_token.to_owned(),
                stop_token: stop_token.map(str::to_owned),
                guard,
                carry_type: carry_type.map(str::to_owned),
            },
        });
        self
    }

    /// Adds a bounded FOREACH. Items are constant strings; this is ITERATE,
    /// not a dynamic while.
    pub fn loop_over(&mut self, id: &str, items: &[String], body: &str) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Loop {
                items: items.to_vec(),
                body: body.to_owned(),
            },
        });
        self
    }

    /// Adds a parallel control node. Value join is not lowered.
    pub fn parallel(&mut self, id: &str, branches: &[&str]) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Parallel {
                branches: branches.iter().map(|branch| (*branch).to_owned()).collect(),
            },
        });
        self
    }

    /// Adds a module instance. The definition is embedded separately.
    pub fn module_instance(
        &mut self,
        id: &str,
        module: &str,
        version: &str,
        digest: &str,
    ) -> &mut Self {
        self.nodes
            .push(BodyNode::Instance(crate::module::ModuleInstance {
                id: id.to_owned(),
                module: module.to_owned(),
                version: version.to_owned(),
                digest: digest.to_owned(),
                skill_digest: None,
                bindings: std::collections::BTreeMap::new(),
            }));
        self
    }

    /// Sets parameter bindings on an instance already added by [`Self::module_instance`].
    ///
    /// Bindings are the existing module parameter map. They do not create a value
    /// type or a second scope store.
    ///
    /// # Errors
    /// [`CompositionError`] when `id` is not a module instance in this builder.
    pub fn set_module_bindings(
        &mut self,
        id: &str,
        bindings: std::collections::BTreeMap<String, String>,
    ) -> Result<&mut Self, crate::error::CompositionError> {
        let Some(BodyNode::Instance(instance)) =
            self.nodes.iter_mut().find(|node| node.local_id() == id)
        else {
            return Err(crate::error::CompositionError::new(
                "missing_node",
                format!("module instance {id} is not in this harness"),
            ));
        };
        instance.bindings = bindings;
        Ok(self)
    }

    /// Adds a workflow output node.
    pub fn output(&mut self, id: &str, name: &str) -> &mut Self {
        self.native(Node {
            id: id.to_owned(),
            kind: NodeKind::Output {
                name: name.to_owned(),
            },
        });
        self
    }

    /// Connects two ports.
    pub fn connect(&mut self, from: &str, from_port: &str, to: &str, to_port: &str) -> &mut Self {
        self.edges.push(Edge {
            from: from.to_owned(),
            from_port: from_port.to_owned(),
            to: to.to_owned(),
            to_port: to_port.to_owned(),
        });
        self
    }

    /// Registers one simulator component.
    pub fn component(&mut self, spec: ComponentSpec) -> &mut Self {
        self.components.push(spec);
        self
    }

    /// Marks the harness as using compile-time bounded unrolling.
    pub fn mark_bounded_unrolling(&mut self) -> &mut Self {
        self.bounded_unrolling = true;
        self
    }

    fn native(&mut self, node: Node) {
        self.nodes.push(BodyNode::Native(node));
    }

    /// Finalizes the assembly with a control root and budget envelope.
    #[must_use]
    pub fn finish(self, root: &str, budgets: Value) -> HarnessAssembly {
        HarnessAssembly {
            name: self.name,
            graph: ModuleGraph {
                root: root.to_owned(),
                nodes: self.nodes,
                edges: self.edges,
            },
            components: self.components,
            modules: Vec::new(),
            budgets,
            bounded_unrolling: self.bounded_unrolling,
            cancel_before_start: false,
            projections: Vec::new(),
            output_map: Vec::new(),
            invocation_policies: std::collections::BTreeMap::new(),
        }
    }
}

const UNKNOWN_TOOL: &str = "agentflow.test.semantic@1/UnknownTool";
const BAD_ACTION: &str = "agentflow.test.semantic@1/BadAction";
const STEP_BUDGET: &str = "agentflow.test.semantic@1/StepBudget";
const USER_FAILURE: &str = "agentflow.test.semantic@1/User";

fn user_failure_pin() -> FailurePin {
    FailurePin {
        specification_id: "agentflow.test.semantic@1".to_owned(),
        type_name: "User".to_owned(),
        digest_hex: fixture_user_digest(),
    }
}

/// The fixture `User` failure digest used across the composition examples. It
/// is a test-semantics pin, not a production component-contract digest.
fn fixture_user_digest() -> String {
    // Mirror the exact pinned digest shipped in the workflow examples; the
    // HANDLE matcher compares this exact string.
    "4db8cdf6ac53afcb0b011496db71d941304ebe57e2a6c1529bc27af754b40e5c".to_owned()
}

fn react_components(config: &HarnessConfig) -> Vec<ComponentSpec> {
    vec![
        ComponentSpec {
            name: "h-model".to_owned(),
            version: "sim-1".to_owned(),
            role: "agent",
            behavior: "react_model".to_owned(),
            prefix: config.default_tool.clone(),
            failure: None,
            tool_catalog: Vec::new(),
        },
        ComponentSpec {
            name: "h-parser".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "react_parser".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        },
        ComponentSpec {
            name: "h-tool".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "react_tool".to_owned(),
            prefix: String::new(),
            failure: Some(UNKNOWN_TOOL.to_owned()),
            tool_catalog: config.tool_catalog.clone(),
        },
        ComponentSpec {
            name: "h-ctx".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "join".to_owned(),
            prefix: "ctx".to_owned(),
            failure: None,
            tool_catalog: Vec::new(),
        },
        ComponentSpec {
            name: "h-stop".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "echo".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        },
        ComponentSpec {
            name: "h-unknown".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "fail".to_owned(),
            prefix: String::new(),
            failure: Some(BAD_ACTION.to_owned()),
            tool_catalog: Vec::new(),
        },
        ComponentSpec {
            name: "h-limit".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "fail".to_owned(),
            prefix: String::new(),
            failure: Some(STEP_BUDGET.to_owned()),
            tool_catalog: Vec::new(),
        },
    ]
}

/// Generates the bounded ReAct harness: real model envelopes drive SELECT
/// latches across `max_rounds`, tool observations re-enter via context, and an
/// over-budget run terminates at the limit stop.
///
/// # Errors
/// [`CompositionError`] when the round configuration is outside the cap.
pub fn react(config: &HarnessConfig) -> Result<HarnessAssembly, CompositionError> {
    if config.max_rounds == 0 || config.max_rounds > HARNESS_MAX_ROUNDS {
        return Err(CompositionError::new(
            "harness_config_rejected",
            format!(
                "max_rounds must be in 1..={HARNESS_MAX_ROUNDS}, got {}",
                config.max_rounds
            ),
        ));
    }
    let mut builder = HarnessBuilder::new(&config.name);
    builder.mark_bounded_unrolling();
    builder.input("task", "task", "string");
    for spec in react_components(config) {
        builder.component(spec);
    }

    // Round 1: model → parser → decision.
    builder
        .agent("model1", "h-model")
        .tool("parse1", "h-parser")
        .branch(
            "decide1",
            &[
                (
                    1,
                    if config.max_rounds == 1 {
                        "limit-stop".to_owned()
                    } else {
                        "toolpath1".to_owned()
                    },
                ),
                (2, "finish1".to_owned()),
                (3, "unknown1".to_owned()),
            ],
        )
        .sequence("start1", &["model1", "parse1", "decide1"])
        .tool("finish1", "h-stop")
        .tool("unknown1", "h-unknown")
        .connect("task", "out", "model1", "in")
        .connect("model1", "out", "parse1", "in")
        .connect("parse1", "code", "decide1", "selector")
        .connect("model1", "out", "finish1", "in")
        .connect("task", "out", "unknown1", "in");

    for round in 1..config.max_rounds {
        let next = round + 1;
        let path = format!("toolpath{round}");
        builder
            .tool(&format!("react{round}"), "h-tool")
            .tool(&format!("assemble{round}"), "h-ctx")
            .agent(&format!("model{next}"), "h-model")
            .tool(&format!("parse{next}"), "h-parser")
            .tool(&format!("finish{next}"), "h-stop")
            .tool(&format!("unknown{next}"), "h-unknown");
        builder.sequence(
            &path,
            &[
                &format!("react{round}"),
                &format!("assemble{round}"),
                &format!("model{next}"),
                &format!("parse{next}"),
                &format!("decide{next}"),
            ],
        );
        // The last round's tool branch is the over-budget stop.
        let tool_ordinal_child = if next == config.max_rounds {
            "limit-stop".to_owned()
        } else {
            format!("toolpath{next}")
        };
        builder.branch(
            &format!("decide{next}"),
            &[
                (1, tool_ordinal_child),
                (2, format!("finish{next}")),
                (3, format!("unknown{next}")),
            ],
        );
        builder
            .connect("model1", "out", &format!("react{round}"), "in")
            .connect(
                &format!("react{round}"),
                "out",
                &format!("assemble{round}"),
                "in",
            )
            .connect("model1", "out", &format!("assemble{round}"), "context")
            .connect("task", "out", &format!("model{next}"), "in")
            .connect(
                &format!("assemble{round}"),
                "out",
                &format!("model{next}"),
                "context",
            )
            .connect(
                &format!("model{next}"),
                "out",
                &format!("parse{next}"),
                "in",
            )
            .connect(
                &format!("parse{next}"),
                "code",
                &format!("decide{next}"),
                "selector",
            )
            .connect(
                &format!("model{next}"),
                "out",
                &format!("finish{next}"),
                "in",
            )
            .connect("task", "out", &format!("unknown{next}"), "in");
    }
    builder.tool("limit-stop", "h-limit");
    builder.connect("task", "out", "limit-stop", "in");

    let budgets = json!({
        "model_calls": 2 * config.max_rounds,
        "tool_calls": 3 * config.max_rounds,
        "invocations": 5 * config.max_rounds,
    });
    Ok(builder.finish("start1", budgets))
}

/// Generates the Plan→Execute→Review harness. The executor sits behind a
/// finite RETRY budget with a pinned HANDLE recovery; the reviewer's int64
/// verdict drives the final accept/rework SELECT.
///
/// `flaky` makes the executor fail every attempt so the recovery path runs;
/// otherwise the executor succeeds and the reviewer accepts on the first pass.
#[must_use]
pub fn plan_execute_review(config: &HarnessConfig, flaky: bool) -> HarnessAssembly {
    let mut builder = HarnessBuilder::new(&config.name);
    builder
        .input("task", "task", "string")
        .agent("planner", "h-planner")
        .tool("executor", if flaky { "h-flaky" } else { "h-exec" })
        .retry("exec-retry", "executor")
        .handle("guarded", "exec-retry", "recovery", user_failure_pin())
        .agent("recovery", "h-recovery")
        .tool("reviewer", "h-parser")
        .branch(
            "review-decide",
            &[
                (1, "rework-stop".to_owned()),
                (2, "accept-stop".to_owned()),
                (3, "unknown-stop".to_owned()),
            ],
        )
        .sequence("flow", &["planner", "guarded", "reviewer", "review-decide"])
        .tool("rework-stop", "h-limit")
        .tool("accept-stop", "h-stop")
        .tool("unknown-stop", "h-unknown")
        .connect("task", "out", "planner", "in")
        .connect("planner", "out", "executor", "in")
        .connect("planner", "out", "recovery", "in")
        // Handle has no composition-level data port; the reviewer reads the
        // planner's structured envelope, while retry/recovery execute inside
        // the guarded control subtree.
        .connect("planner", "out", "reviewer", "in")
        .connect("reviewer", "code", "review-decide", "selector")
        .connect("planner", "out", "accept-stop", "in")
        .connect("task", "out", "rework-stop", "in")
        .connect("task", "out", "unknown-stop", "in");

    builder
        .component(ComponentSpec {
            // The planner emits a structured final envelope the reviewer parses.
            name: "h-planner".to_owned(),
            version: "sim-1".to_owned(),
            role: "agent",
            behavior: "react_model_final".to_owned(),
            prefix: "plan".to_owned(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            // The successful executor emits the same structured final
            // envelope a model would, so the reviewer parser has a
            // deterministic accept ordinal.
            name: "h-exec".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "react_model_final".to_owned(),
            prefix: "exec".to_owned(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-flaky".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "fail".to_owned(),
            prefix: String::new(),
            failure: Some(USER_FAILURE.to_owned()),
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            // Recovery emits a parseable final envelope so the review decision
            // closes successfully after the retry budget exhausts.
            name: "h-recovery".to_owned(),
            version: "sim-1".to_owned(),
            role: "agent",
            behavior: "react_model_final".to_owned(),
            prefix: "recovered".to_owned(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-parser".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "react_parser".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-stop".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "echo".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-limit".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "fail".to_owned(),
            prefix: String::new(),
            failure: Some(STEP_BUDGET.to_owned()),
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-unknown".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "fail".to_owned(),
            prefix: String::new(),
            failure: Some(BAD_ACTION.to_owned()),
            tool_catalog: Vec::new(),
        });

    let budgets = json!({
        "model_calls": 4,
        "tool_calls": 6,
        "invocations": 10,
        "retry_occurrences": 1,
    });
    builder.finish("flow", budgets)
}

/// Generates the Generate→Critique→Refine harness. The model's structured
/// envelope is parsed into an ordinal: refine runs a second generation pass,
/// final accepts the draft, unknown fails closed.
#[must_use]
pub fn generate_critique_refine(config: &HarnessConfig, immediate_final: bool) -> HarnessAssembly {
    let model_behavior = if immediate_final {
        "react_model_final"
    } else {
        "react_model"
    };
    let mut builder = HarnessBuilder::new(&config.name);
    builder
        .input("task", "task", "string")
        .agent("generator", "h-generator")
        .tool("critic", "h-critic")
        .branch(
            "critique-decide",
            &[
                (1, "refine-path".to_owned()),
                (2, "accept-stop".to_owned()),
                (3, "unknown-stop".to_owned()),
            ],
        )
        .agent("refiner", "h-refiner")
        .tool("refine-stop", "h-stop")
        .sequence("refine-path", &["refiner", "refine-stop"])
        .tool("accept-stop", "h-stop")
        .tool("unknown-stop", "h-unknown")
        .sequence("flow", &["generator", "critic", "critique-decide"])
        .connect("task", "out", "generator", "in")
        .connect("generator", "out", "critic", "in")
        .connect("critic", "code", "critique-decide", "selector")
        .connect("task", "out", "refiner", "in")
        .connect("refiner", "out", "refine-stop", "in")
        .connect("generator", "out", "accept-stop", "in")
        .connect("task", "out", "unknown-stop", "in");

    builder
        .component(ComponentSpec {
            name: "h-generator".to_owned(),
            version: "sim-1".to_owned(),
            role: "agent",
            behavior: model_behavior.to_owned(),
            prefix: config.default_tool.clone(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-critic".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "react_parser".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-refiner".to_owned(),
            version: "sim-1".to_owned(),
            role: "agent",
            behavior: "prefix".to_owned(),
            prefix: "refine".to_owned(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-stop".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "echo".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-unknown".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "fail".to_owned(),
            prefix: String::new(),
            failure: Some(BAD_ACTION.to_owned()),
            tool_catalog: Vec::new(),
        });
    builder.finish(
        "flow",
        json!({ "model_calls": 3, "tool_calls": 3, "invocations": 6 }),
    )
}

/// Generates the Router→Specialist harness. The router model envelope is
/// parsed to an ordinal and the reducer selects exactly one specialist;
/// unselected specialists make zero handler calls.
#[must_use]
pub fn router_specialist(config: &HarnessConfig, specialist_count: u32) -> HarnessAssembly {
    let mut builder = HarnessBuilder::new(&config.name);
    builder
        .input("task", "task", "string")
        .agent("router", "h-router")
        .tool("router-parse", "h-parser");
    let mut cases = Vec::new();
    for ordinal in 1..=specialist_count {
        let specialist = format!("specialist{ordinal}");
        let stop = format!("specialist-stop{ordinal}");
        builder
            .agent(&specialist, "h-specialist")
            .tool(&stop, "h-stop")
            .sequence(&format!("specialist-path{ordinal}"), &[&specialist, &stop])
            .connect("task", "out", &specialist, "in")
            .connect(&specialist, "out", &stop, "in");
        cases.push((ordinal, format!("specialist-path{ordinal}")));
    }
    builder.branch("route-decide", &cases);
    builder
        .sequence("flow", &["router", "router-parse", "route-decide"])
        .connect("task", "out", "router", "in")
        .connect("router", "out", "router-parse", "in")
        .connect("router-parse", "code", "route-decide", "selector");

    builder
        .component(ComponentSpec {
            name: "h-router".to_owned(),
            version: "sim-1".to_owned(),
            role: "agent",
            behavior: "react_model".to_owned(),
            prefix: config.default_tool.clone(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-parser".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "react_parser".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-specialist".to_owned(),
            version: "sim-1".to_owned(),
            role: "agent",
            behavior: "prefix".to_owned(),
            prefix: "specialist".to_owned(),
            failure: None,
            tool_catalog: Vec::new(),
        })
        .component(ComponentSpec {
            name: "h-stop".to_owned(),
            version: "sim-1".to_owned(),
            role: "tool",
            behavior: "echo".to_owned(),
            prefix: String::new(),
            failure: None,
            tool_catalog: Vec::new(),
        });
    builder.finish(
        "flow",
        json!({
            "model_calls": specialist_count + 1,
            "tool_calls": specialist_count + 1,
            "invocations": 2 * (specialist_count + 1),
        }),
    )
}

/// The fixture failure digest exposed for tests that construct HANDLE nodes.
#[must_use]
pub fn fixture_failure_digest() -> String {
    fixture_user_digest()
}

/// Static catalog describing the five user-facing harness templates and the
/// thirteen minimal assembly components, for the session/editor surface.
#[must_use]
pub fn harness_template_catalog() -> Value {
    let templates = [
        ("react", "bounded model/tool loop with SELECT latches"),
        (
            "plan-execute-review",
            "planner, retried executor and reviewer decision",
        ),
        (
            "generate-critique-refine",
            "generator, critic verdict and refinement pass",
        ),
        (
            "router-specialist",
            "model-driven router selecting one specialist",
        ),
        (
            "free-composition",
            "user assembly of the minimal components with no template",
        ),
    ];
    let parts: Vec<Value> = [
        HarnessPart::Input,
        HarnessPart::Output,
        HarnessPart::Model,
        HarnessPart::Tool,
        HarnessPart::Prompt,
        HarnessPart::Context,
        HarnessPart::Parse,
        HarnessPart::Validate,
        HarnessPart::Decision,
        HarnessPart::Loop,
        HarnessPart::Retry,
        HarnessPart::Recovery,
        HarnessPart::Stop,
    ]
    .iter()
    .map(|part| {
        let (kind, opcode) = part.realization();
        json!({
            "part": format!("{part:?}"),
            "composition_kind": kind,
            "opcode": opcode,
        })
    })
    .collect();
    json!({
        "schema": "harness-template-catalog-v1",
        "lowering": crate::document::COMPILE_TIME_BOUNDED_UNROLLING,
        "max_rounds": HARNESS_MAX_ROUNDS,
        "templates": templates.iter().map(|(name, description)| json!({
            "name": name, "description": description,
        })).collect::<Vec<_>>(),
        "parts": parts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_realizes_on_existing_primitives() {
        for part in [
            HarnessPart::Input,
            HarnessPart::Output,
            HarnessPart::Model,
            HarnessPart::Tool,
            HarnessPart::Prompt,
            HarnessPart::Context,
            HarnessPart::Parse,
            HarnessPart::Validate,
            HarnessPart::Decision,
            HarnessPart::Loop,
            HarnessPart::Retry,
            HarnessPart::Recovery,
            HarnessPart::Stop,
        ] {
            let (kind, opcode) = part.realization();
            assert!(!kind.is_empty() && !opcode.is_empty());
        }
    }

    #[test]
    fn round_cap_is_enforced() {
        let err = react(&HarnessConfig::bounded("bad", 0)).expect_err("zero rounds");
        assert_eq!(err.code(), "harness_config_rejected");
        let err = react(&HarnessConfig::bounded("bad", HARNESS_MAX_ROUNDS + 1))
            .expect_err("too many rounds");
        assert_eq!(err.code(), "harness_config_rejected");
    }
}
