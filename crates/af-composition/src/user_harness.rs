//! User-authored harness graphs (INTERNAL / NON-WIRE).
//!
//! A user harness is the graph the user wrote. Assembly lowers that graph onto
//! the existing composition IR ([`crate::model::NodeKind`], data edges, and the
//! frozen opcodes). It does not call [`crate::harness_template::react`] and it
//! does not rewrite an arbitrary graph into a fixed template.
//!
//! A kind that is not in [`crate::component_contract`] is refused. A dynamic
//! `while` is refused: FOREACH lowers to the existing ITERATE contract, and a
//! declared loop body can be compile-time unrolled up to
//! [`crate::harness_template::HARNESS_MAX_ROUNDS`]. Neither path is a native
//! dynamic loop, and neither is hidden inside a handler.

use crate::component_contract::{self, contract_for};
use crate::document::COMPILE_TIME_BOUNDED_UNROLLING;
use crate::error::CompositionError;
use crate::harness_template::{ComponentSpec, HARNESS_MAX_ROUNDS, HarnessAssembly, HarnessBuilder};
use crate::model::{Composition, Edge};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Format token for a user harness document.
pub const USER_HARNESS_FORMAT: &str = "agentflow.user-harness.experimental";

/// One user node after lowering, and the opcode it realized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceBinding {
    /// Node id in the user document.
    pub user_node: String,
    /// Lowered node ids. A bounded unroll lists one id per step.
    pub lowered: Vec<String>,
    /// Existing opcode or non-opcode token. Not a new opcode.
    pub opcode: String,
}

/// A profile bound to one component. Sealing stays on the agent instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileBinding {
    /// User node that named the profile.
    pub node_id: String,
    /// Component the profile seals.
    pub component: String,
    /// Profile id.
    pub profile_id: String,
    /// Exact profile version.
    pub profile_version: String,
}

/// A parsed user harness. The graph is the user's; lowering does not replace it
/// with a template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserHarness {
    /// Harness id. Also the workflow name.
    pub id: String,
    /// Exact version.
    pub version: String,
    /// Largest compile-time unroll, or 0 when the graph has no bounded unroll.
    pub max_steps: u32,
    /// Prompt template recorded with the asset.
    pub prompt_template: String,
    /// Tools named on the document. Execution uses each component's own catalog.
    pub tool_catalog: Vec<String>,
    /// Optional module id to wrap the lowered graph as.
    pub module_id: Option<String>,
    /// Optional module version for [`Self::module_id`].
    pub module_version: Option<String>,
    /// `compile_time_bounded_unrolling`, `iterate`, or `direct`.
    pub lowering: String,
    /// Control root after lowering.
    pub root: String,
}

/// The lowered harness plus the user document it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct UserHarnessAssembly {
    /// Parsed user document.
    pub harness: UserHarness,
    /// Workflow produced from the user graph.
    pub assembly: HarnessAssembly,
    /// User node → lowered node ids.
    pub source_map: Vec<SourceBinding>,
    /// Profile bindings named on nodes. Not a second admission store.
    pub profile_bindings: Vec<ProfileBinding>,
    /// Per-node implementation bindings named on nodes. Authoritative for
    /// create-agent: a node that names an implementation is bound to exactly
    /// that adapter identity, never to a shared global default.
    pub implementation_bindings: Vec<ImplementationBinding>,
}

impl UserHarnessAssembly {
    /// Stable JSON for the source map.
    #[must_use]
    pub fn source_map_json(&self) -> Value {
        Value::Array(
            self.source_map
                .iter()
                .map(|row| {
                    json!({
                        "user_node": row.user_node,
                        "lowered": row.lowered,
                        "opcode": row.opcode,
                    })
                })
                .collect(),
        )
    }

    /// Stable JSON for profile bindings.
    #[must_use]
    /// Stable JSON for the per-node implementation bindings.
    pub fn implementation_bindings_json(&self) -> Value {
        Value::Array(
            self.implementation_bindings
                .iter()
                .map(|row| {
                    json!({
                        "node_id": row.node_id,
                        "component": row.component,
                        "implementation_id": row.implementation_id,
                        "role": row.role,
                    })
                })
                .collect(),
        )
    }

    pub fn profile_bindings_json(&self) -> Value {
        Value::Array(
            self.profile_bindings
                .iter()
                .map(|row| {
                    json!({
                        "node_id": row.node_id,
                        "component": row.component,
                        "profile_id": row.profile_id,
                        "profile_version": row.profile_version,
                    })
                })
                .collect(),
        )
    }
}

/// One per-node implementation binding: the user node declares exactly which
/// registered adapter identity executes its component. Nothing here guesses
/// from tool names and nothing shares a global default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplementationBinding {
    /// User node that named the implementation.
    pub node_id: String,
    /// Component the implementation executes.
    pub component: String,
    /// Registered adapter id.
    pub implementation_id: String,
    /// `agent` or `tool`.
    pub role: String,
}

/// Joins lowered node ids in `observed` back to the user nodes that produced
/// them. Observations the map does not name are omitted, not invented.
/// Records one per-node implementation binding. Two nodes may share one
/// component only when they name the same implementation identity: a shared
/// component is one identity, so conflicting declarations are rejected instead
/// of silently picking one.
fn keep_implementation_binding(
    bindings: &mut Vec<ImplementationBinding>,
    node_id: &str,
    component: &str,
    implementation_id: &str,
    role: &str,
) -> Result<(), CompositionError> {
    if let Some(existing) = bindings.iter().find(|row| row.component == component) {
        if existing.implementation_id != implementation_id {
            let prior_node = existing.node_id.clone();
            let prior_implementation = existing.implementation_id.clone();
            return Err(CompositionError::new(
                "component_implementation_conflict",
                format!(
                    "component {component} is declared with conflicting implementations \
                     ({prior_implementation} on node {prior_node}, {implementation_id} on node {node_id})"
                ),
            ));
        }
        return Ok(());
    }
    bindings.push(ImplementationBinding {
        node_id: node_id.to_owned(),
        component: component.to_owned(),
        implementation_id: implementation_id.to_owned(),
        role: role.to_owned(),
    });
    Ok(())
}

#[must_use]
pub fn project_source_trace(source_map: &[SourceBinding], observed: &[&str]) -> Vec<Value> {
    let mut rows = Vec::new();
    for binding in source_map {
        let hits: Vec<&str> = observed
            .iter()
            .copied()
            .filter(|node| binding.lowered.iter().any(|lowered| lowered == node))
            .collect();
        if hits.is_empty() {
            continue;
        }
        rows.push(json!({
            "user_node": binding.user_node,
            "opcode": binding.opcode,
            "observed": hits,
        }));
    }
    rows
}

/// Projects a finished run's handler completions onto the harness source map.
///
/// Only invocations whose node id is in the source map are returned. Uninvoked
/// nodes are omitted. Attempt, occurrence, outcome and failure are copied from
/// [`crate::InvocationObservation`]. A bound output is attached only when the
/// same node produced one. Nothing here is synthesized from the terminal report.
#[must_use]
pub fn trace_invocations(
    source_map: &[SourceBinding],
    invocations: &[crate::InvocationObservation],
    outputs: &[crate::BoundOutput],
) -> Vec<Value> {
    let mut rows = Vec::new();
    for invocation in invocations {
        let Some(binding) = source_map.iter().find(|row| {
            row.lowered
                .iter()
                .any(|lowered| lowered == &invocation.node_id)
        }) else {
            continue;
        };
        let output = outputs.iter().find(|row| {
            row.node_id == invocation.node_id && row.occurrence == invocation.occurrence
        });
        rows.push(json!({
            "user_node": binding.user_node,
            "lowered_node": invocation.node_id,
            "opcode": binding.opcode,
            "component": invocation.component,
            "role": invocation.role,
            "attempt": invocation.attempt,
            "occurrence": invocation.occurrence,
            "outcome": invocation.outcome,
            "failure": invocation.failure,
            "inputs": invocation.inputs,
            "handler_output": invocation.handler_output,
            "output": output.map(|row| row.value.clone()),
        }));
    }
    rows
}

/// An empty harness document the editor can fill. It does not assemble.
#[must_use]
pub fn empty_harness(id: &str) -> Value {
    json!({
        "format": USER_HARNESS_FORMAT,
        "id": id,
        "version": "1.0.0",
        "root": "",
        "prompt_template": "task={task}\nobs={observation}",
        "tool_catalog": [],
        "nodes": [],
        "edges": [],
    })
}

/// An explicit ReAct-shaped graph. The nodes are in the document; assembly
/// lowers those nodes and does not call [`crate::harness_template::react`].
#[must_use]
pub fn explicit_react_document(id: &str, max_steps: u32) -> Value {
    if max_steps == 0 || max_steps > HARNESS_MAX_ROUNDS {
        return json!({
            "format": USER_HARNESS_FORMAT,
            "id": id,
            "version": "1.0.0",
            "root": "bad",
            "nodes": [{"id": "bad", "kind": "while"}],
            "edges": [],
        });
    }
    let mut nodes = vec![
        json!({
            "id": "task",
            "kind": "input",
            "name": "task",
            "value_type": "string"
        }),
        json!({
            "id": "limit-stop",
            "kind": "tool",
            "component": "h-limit",
            "behavior": "fail",
            "failure": "agentflow.test.semantic@1/StepBudget",
            "version": "sim-1"
        }),
    ];
    let mut edges = vec![json!({
        "from": "task",
        "from_port": "out",
        "to": "limit-stop",
        "to_port": "in"
    })];
    for step in 1..=max_steps {
        nodes.push(json!({
            "id": format!("model{step}"),
            "kind": "model",
            "component": "h-model",
            "behavior": "react_model",
            "prefix": "search",
            "version": "sim-1"
        }));
        nodes.push(json!({
            "id": format!("parse{step}"),
            "kind": "parser",
            "component": "h-parser",
            "behavior": "react_parser",
            "version": "sim-1"
        }));
        nodes.push(json!({
            "id": format!("finish{step}"),
            "kind": "tool",
            "component": "h-stop",
            "behavior": "echo",
            "version": "sim-1"
        }));
        nodes.push(json!({
            "id": format!("unknown{step}"),
            "kind": "tool",
            "component": "h-unknown",
            "behavior": "fail",
            "failure": "agentflow.test.semantic@1/BadAction",
            "version": "sim-1"
        }));
        let tool_child = if step == max_steps {
            "limit-stop".to_owned()
        } else {
            format!("toolpath{step}")
        };
        nodes.push(json!({
            "id": format!("decide{step}"),
            "kind": "decision",
            "selector": 0,
            "cases": [
                {"ordinal": 1, "child": tool_child},
                {"ordinal": 2, "child": format!("finish{step}")},
                {"ordinal": 3, "child": format!("unknown{step}")}
            ]
        }));
        nodes.push(json!({
            "id": format!("start{step}"),
            "kind": "sequence",
            "children": [format!("model{step}"), format!("parse{step}"), format!("decide{step}")]
        }));
        edges.push(json!({
            "from": "task", "from_port": "out", "to": format!("model{step}"), "to_port": "in"
        }));
        edges.push(json!({
            "from": format!("model{step}"), "from_port": "out",
            "to": format!("parse{step}"), "to_port": "in"
        }));
        edges.push(json!({
            "from": format!("parse{step}"), "from_port": "code",
            "to": format!("decide{step}"), "to_port": "selector"
        }));
        edges.push(json!({
            "from": format!("model{step}"), "from_port": "out",
            "to": format!("finish{step}"), "to_port": "in"
        }));
        edges.push(json!({
            "from": "task", "from_port": "out", "to": format!("unknown{step}"), "to_port": "in"
        }));
        if step < max_steps {
            nodes.push(json!({
                "id": format!("react{step}"),
                "kind": "tool",
                "component": "h-tool",
                "behavior": "react_tool",
                "tool_catalog": ["search", "echo"],
                "failure": "agentflow.test.semantic@1/UnknownTool",
                "version": "sim-1"
            }));
            nodes.push(json!({
                "id": format!("assemble{step}"),
                "kind": "context",
                "component": "h-ctx",
                "behavior": "join",
                "prefix": "ctx",
                "version": "sim-1"
            }));
            nodes.push(json!({
                "id": format!("toolpath{step}"),
                "kind": "sequence",
                "children": [
                    format!("react{step}"),
                    format!("assemble{step}"),
                    format!("start{}", step + 1)
                ]
            }));
            edges.push(json!({
                "from": "model1", "from_port": "out",
                "to": format!("react{step}"), "to_port": "in"
            }));
            edges.push(json!({
                "from": format!("react{step}"), "from_port": "out",
                "to": format!("assemble{step}"), "to_port": "in"
            }));
            edges.push(json!({
                "from": "model1", "from_port": "out",
                "to": format!("assemble{step}"), "to_port": "context"
            }));
            edges.push(json!({
                "from": format!("assemble{step}"), "from_port": "out",
                "to": format!("model{}", step + 1), "to_port": "context"
            }));
        }
    }
    json!({
        "format": USER_HARNESS_FORMAT,
        "id": id,
        "version": "1.0.0",
        "root": "start1",
        "lowering": COMPILE_TIME_BOUNDED_UNROLLING,
        "prompt_template": "task={task}\nobs={observation}",
        "tool_catalog": ["search", "echo"],
        "nodes": nodes,
        "edges": edges,
        "budgets": {
            "model_calls": 8,
            "tool_calls": 16,
            "invocations": 32
        }
    })
}

#[derive(Clone)]
struct RawNode {
    id: String,
    kind: String,
    fields: Map<String, Value>,
}

/// Parses and lowers a user harness.
///
/// # Errors
/// [`CompositionError`] when the document is not a graph, names a template,
/// uses a kind the existing IR cannot express, or fails composition validation.
pub fn assemble_user_harness(text: &str) -> Result<UserHarnessAssembly, CompositionError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| CompositionError::new("harness_rejected", error.to_string()))?;
    let object = value
        .as_object()
        .ok_or_else(|| CompositionError::new("harness_rejected", "harness must be an object"))?
        .clone();
    if object.get("format").and_then(Value::as_str) != Some(USER_HARNESS_FORMAT) {
        return Err(CompositionError::new(
            "harness_rejected",
            "unknown user harness format",
        ));
    }
    if object.get("template").is_some() {
        return Err(CompositionError::new(
            "harness_template_refused",
            "a user harness must name nodes and edges, not a template",
        ));
    }
    let id = required_token(&object, "id")?;
    if !id
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '-')
    {
        return Err(CompositionError::new(
            "invalid_name",
            "harness id must be an ascii token without '_' or '.'",
        ));
    }
    let version = required_token(&object, "version")?;
    let prompt_template = object
        .get("prompt_template")
        .and_then(Value::as_str)
        .unwrap_or("task={task}")
        .to_owned();
    if !prompt_template.contains("{task}") {
        return Err(CompositionError::new(
            "prompt_template_rejected",
            "user harness prompt must bind {task}",
        ));
    }
    let tool_catalog = string_list(&object, "tool_catalog")?;
    let module_id = optional_token(&object, "module_id")?;
    let module_version = optional_token(&object, "module_version")?;
    if module_id.is_some() != module_version.is_some() {
        return Err(CompositionError::new(
            "harness_rejected",
            "module_id and module_version must be set together",
        ));
    }
    let node_rows = object.get("nodes").and_then(Value::as_array).cloned();
    let Some(node_rows) = node_rows else {
        return Err(CompositionError::new(
            "harness_graph_required",
            "a user harness must name nodes; a parts checklist is not compiled",
        ));
    };
    if node_rows.is_empty() {
        return Err(CompositionError::new(
            "harness_graph_required",
            "an empty harness has no nodes to lower",
        ));
    }
    let mut nodes = parse_nodes(&node_rows)?;
    let mut edges = parse_edges(&object)?;
    let mut root = object
        .get("root")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if root.is_empty() {
        return Err(CompositionError::new(
            "harness_rejected",
            "root must name a control node",
        ));
    }
    let mut source_map = Vec::new();
    let expanded = expand_bounded_loops(&mut nodes, &mut edges, &mut root, &mut source_map)?;
    let declared_unrolling =
        object.get("lowering").and_then(Value::as_str) == Some(COMPILE_TIME_BOUNDED_UNROLLING);
    if declared_unrolling && !expanded && !has_latch(&nodes) {
        return Err(CompositionError::new(
            "lowering_marker_rejected",
            "COMPILE_TIME_BOUNDED_UNROLLING requires a bounded_loop or a SELECT latch",
        ));
    }
    let bounded = expanded || declared_unrolling;
    let has_iterate = nodes
        .iter()
        .any(|node| node.kind == "loop" || node.kind == "foreach");
    let lowering = if bounded {
        COMPILE_TIME_BOUNDED_UNROLLING.to_owned()
    } else if has_iterate {
        "iterate".to_owned()
    } else {
        "direct".to_owned()
    };
    let max_steps = nodes
        .iter()
        .filter_map(|node| node.fields.get("max_steps").and_then(Value::as_u64))
        .map(|value| u32::try_from(value).unwrap_or(0))
        .max()
        .unwrap_or(0);
    let cancel_before_start = match object.get("cancel").and_then(Value::as_str) {
        None => false,
        Some("before_start") => true,
        Some(other) => {
            return Err(CompositionError::new(
                "cancel_rejected",
                format!("cancel {other} is not before_start"),
            ));
        }
    };
    let budgets = match object.get("budgets") {
        Some(value) => {
            crate::budget::BudgetLimits::parse(value)?;
            value.clone()
        }
        None => json!({
            "model_calls": 32,
            "tool_calls": 32,
            "invocations": 64,
            "loop_iterations": 32,
            "retry_occurrences": 4
        }),
    };
    let modules = object
        .get("modules")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let EmitGraphOutput {
        mut assembly,
        profiles,
        implementations,
        sources: emitted,
    } = emit_graph(EmitGraphInput {
        name: &id,
        root: &root,
        nodes: &nodes,
        edges: &edges,
        document: &object,
        budgets,
        bounded,
        cancel_before_start,
        modules: modules.clone(),
    })?;
    source_map.extend(emitted);
    source_map.sort_by(|left, right| left.user_node.cmp(&right.user_node));
    let workflow = assembly.to_workflow_json();
    let mut document = crate::document::WorkflowDocument::parse(&workflow)?;
    inherit_module_policies(&document, &modules, &mut assembly.invocation_policies)?;
    if !assembly.invocation_policies.is_empty() {
        document = crate::document::WorkflowDocument::parse(&assembly.to_workflow_json())?;
    }
    document.composition.validate()?;
    Ok(UserHarnessAssembly {
        harness: UserHarness {
            id,
            version,
            max_steps,
            prompt_template,
            tool_catalog,
            module_id,
            module_version,
            lowering,
            root: document.composition.root.clone(),
        },
        assembly,
        source_map,
        profile_bindings: profiles,
        implementation_bindings: implementations,
    })
}

fn has_latch(nodes: &[RawNode]) -> bool {
    nodes.iter().any(|node| {
        matches!(
            node.kind.as_str(),
            "branch" | "select" | "decision" | "loop" | "foreach"
        )
    })
}

fn parse_nodes(rows: &[Value]) -> Result<Vec<RawNode>, CompositionError> {
    let mut nodes = Vec::new();
    let mut seen = BTreeSet::new();
    for row in rows {
        let fields = row
            .as_object()
            .cloned()
            .ok_or_else(|| CompositionError::new("harness_rejected", "node must be an object"))?;
        let id = required_token(&fields, "id")?;
        if id.contains('_') {
            return Err(CompositionError::new(
                "harness_rejected",
                format!("node {id} must not contain '_'"),
            ));
        }
        if !seen.insert(id.clone()) {
            return Err(CompositionError::new(
                "duplicate_node",
                format!("node {id} is duplicated"),
            ));
        }
        let kind = required_token(&fields, "kind")?;
        if fields.get("value_type").and_then(Value::as_str) == Some("record")
            || fields.get("native_record").and_then(Value::as_bool) == Some(true)
        {
            return Err(CompositionError::new(
                "json_string_is_not_record",
                "a JSON string is not a native record; record ports are not admitted",
            ));
        }
        if let Some(caps) = fields.get("capabilities").and_then(Value::as_array) {
            for cap in caps {
                let name = cap.as_str().unwrap_or("");
                if matches!(name, "provider" | "network" | "production" | "unsafe") {
                    return Err(CompositionError::new(
                        "capability_rejected",
                        format!("node {id} capability {name} is not admitted"),
                    ));
                }
            }
        }
        if kind != "bounded_loop" {
            contract_for(&kind)?;
        }
        nodes.push(RawNode { id, kind, fields });
    }
    Ok(nodes)
}

fn parse_edges(object: &Map<String, Value>) -> Result<Vec<Edge>, CompositionError> {
    let Some(rows) = object.get("edges") else {
        return Ok(Vec::new());
    };
    let rows = rows
        .as_array()
        .ok_or_else(|| CompositionError::new("harness_rejected", "edges must be an array"))?;
    let mut edges = Vec::new();
    for row in rows {
        let edge = row.as_object().ok_or_else(|| {
            CompositionError::new("harness_edge_rejected", "edge must be an object")
        })?;
        let from = edge
            .get("from")
            .and_then(Value::as_str)
            .ok_or_else(|| CompositionError::new("harness_edge_rejected", "edge missing from"))?;
        let to = edge
            .get("to")
            .and_then(Value::as_str)
            .ok_or_else(|| CompositionError::new("harness_edge_rejected", "edge missing to"))?;
        let from_port = edge
            .get("from_port")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                CompositionError::new(
                    "harness_edge_rejected",
                    "edge missing from_port; control structure is not a data edge",
                )
            })?;
        let to_port = edge.get("to_port").and_then(Value::as_str).ok_or_else(|| {
            CompositionError::new("harness_edge_rejected", "edge missing to_port")
        })?;
        edges.push(Edge {
            from: from.to_owned(),
            from_port: from_port.to_owned(),
            to: to.to_owned(),
            to_port: to_port.to_owned(),
        });
    }
    Ok(edges)
}

fn expand_bounded_loops(
    nodes: &mut Vec<RawNode>,
    edges: &mut Vec<Edge>,
    root: &mut String,
    sources: &mut Vec<SourceBinding>,
) -> Result<bool, CompositionError> {
    let mut expanded = false;
    loop {
        let Some(index) = nodes.iter().position(|node| node.kind == "bounded_loop") else {
            return Ok(expanded);
        };
        let loop_node = nodes[index].clone();
        let turn = string_list(&loop_node.fields, "turn")?;
        let continue_path = string_list(&loop_node.fields, "continue_path")?;
        if turn.is_empty() {
            return Err(CompositionError::new(
                "bounded_loop_rejected",
                format!("bounded loop {} needs a turn", loop_node.id),
            ));
        }
        let body: BTreeSet<String> = turn.iter().chain(continue_path.iter()).cloned().collect();
        if body.iter().any(|id| {
            nodes
                .iter()
                .any(|node| node.id == *id && node.kind == "bounded_loop")
        }) {
            return Err(CompositionError::new(
                "bounded_loop_nested_rejected",
                "nested compile-time unrolling is refused; nest foreach (ITERATE) loops instead",
            ));
        }
        let max_steps = u32::try_from(
            loop_node
                .fields
                .get("max_steps")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    CompositionError::new("bounded_loop_rejected", "max_steps must be a u64")
                })?,
        )
        .map_err(|_| {
            CompositionError::new("bounded_loop_rejected", "max_steps does not fit u32")
        })?;
        if max_steps == 0 || max_steps > HARNESS_MAX_ROUNDS {
            return Err(CompositionError::new(
                "bounded_loop_rejected",
                format!(
                    "max_steps must be in 1..={HARNESS_MAX_ROUNDS}; zero iterations are an unselected branch, not an empty unroll"
                ),
            ));
        }
        let decision = required_token(&loop_node.fields, "decision")?;
        if !turn.contains(&decision) {
            return Err(CompositionError::new(
                "bounded_loop_rejected",
                format!("decision {decision} must be in the turn"),
            ));
        }
        let continue_ordinal = u32::try_from(
            loop_node
                .fields
                .get("continue_ordinal")
                .and_then(Value::as_u64)
                .unwrap_or(1),
        )
        .unwrap_or(1);
        let limit = required_token(&loop_node.fields, "limit")?;
        let carry = carry_edges(&loop_node.fields)?;
        let terminals = decision_terminals(nodes, &decision, continue_ordinal, &limit, &body)?;
        let mut generated = Vec::new();
        let mut generated_edges = Vec::new();
        let mut lowered_for: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut step_roots = Vec::new();
        for step in 1..=max_steps {
            let mut rewrite = BTreeMap::new();
            let step_ids: Vec<String> = body
                .iter()
                .chain(terminals.iter())
                .filter(|id| step < max_steps || !continue_path.contains(*id))
                .cloned()
                .collect();
            for id in &step_ids {
                rewrite.insert(id.clone(), step_id(id, step));
            }
            for id in &step_ids {
                let original = nodes.iter().find(|node| &node.id == id).ok_or_else(|| {
                    CompositionError::new(
                        "missing_child",
                        format!("bounded loop {} references missing node {id}", loop_node.id),
                    )
                })?;
                let mut clone = clone_node(original, step, &rewrite);
                if id == &decision {
                    set_continue_child(
                        &mut clone,
                        continue_ordinal,
                        &next_continue_target(
                            &loop_node.id,
                            step,
                            max_steps,
                            &limit,
                            &continue_path,
                        ),
                    )?;
                }
                lowered_for
                    .entry(id.clone())
                    .or_default()
                    .push(clone.id.clone());
                generated.push(clone);
            }
            let turn_ids: Vec<String> = turn.iter().map(|id| step_id(id, step)).collect();
            let turn_root = format!("{}-turn-s{step}", loop_node.id);
            generated.push(sequence_node(&turn_root, &turn_ids));
            step_roots.push(turn_root.clone());
            if step < max_steps && !continue_path.is_empty() {
                let mut path_children: Vec<String> =
                    continue_path.iter().map(|id| step_id(id, step)).collect();
                path_children.push(format!("{}-turn-s{}", loop_node.id, step + 1));
                let path_id = format!("{}-path-s{step}", loop_node.id);
                generated.push(sequence_node(&path_id, &path_children));
            }
            for edge in edges.iter() {
                let from_live = rewrite.contains_key(&edge.from)
                    || !body.contains(&edge.from) && !terminals.contains(&edge.from);
                let to_live = rewrite.contains_key(&edge.to);
                if !to_live && (body.contains(&edge.to) || terminals.contains(&edge.to)) {
                    continue;
                }
                if body.contains(&edge.from) && body.contains(&edge.to) && from_live && to_live {
                    generated_edges.push(rewritten(edge, &rewrite));
                } else if !body.contains(&edge.from) && body.contains(&edge.to) && to_live {
                    let carried = carry
                        .iter()
                        .any(|row| row.2 == edge.to && row.3 == edge.to_port);
                    if !carried || step == 1 {
                        let mut copy = edge.clone();
                        copy.to = step_id(&edge.to, step);
                        generated_edges.push(copy);
                    }
                } else if body.contains(&edge.from)
                    && terminals.contains(&edge.to)
                    && from_live
                    && to_live
                {
                    generated_edges.push(rewritten(edge, &rewrite));
                } else if !body.contains(&edge.from) && terminals.contains(&edge.to) && to_live {
                    let mut copy = edge.clone();
                    copy.to = step_id(&edge.to, step);
                    generated_edges.push(copy);
                }
            }
            for (from, from_port, to, to_port) in &carry {
                if step < max_steps {
                    generated_edges.push(Edge {
                        from: step_id(from, step),
                        from_port: from_port.clone(),
                        to: step_id(to, step + 1),
                        to_port: to_port.clone(),
                    });
                }
            }
        }
        let first = step_roots[0].clone();
        for node in nodes.iter_mut() {
            rewrite_control_id(node, &loop_node.id, &first);
        }
        if root == &loop_node.id {
            *root = first;
        }
        let remove: BTreeSet<String> = body
            .iter()
            .chain(terminals.iter())
            .cloned()
            .chain(std::iter::once(loop_node.id.clone()))
            .collect();
        nodes.retain(|node| !remove.contains(&node.id));
        edges.retain(|edge| !remove.contains(&edge.from) && !remove.contains(&edge.to));
        nodes.extend(generated);
        edges.extend(generated_edges);
        for (user_node, lowered) in lowered_for {
            let opcode = nodes
                .iter()
                .find(|node| lowered.first().is_some_and(|id| node.id == *id))
                .and_then(|node| contract_for(&node.kind).ok())
                .map_or_else(|| "sequence".to_owned(), |row| row.lowers_to.to_owned());
            sources.push(SourceBinding {
                user_node,
                lowered,
                opcode,
            });
        }
        sources.push(SourceBinding {
            user_node: loop_node.id,
            lowered: step_roots,
            opcode: COMPILE_TIME_BOUNDED_UNROLLING.to_owned(),
        });
        expanded = true;
    }
}

fn next_continue_target(
    loop_id: &str,
    step: u32,
    max_steps: u32,
    limit: &str,
    continue_path: &[String],
) -> String {
    if step == max_steps {
        limit.to_owned()
    } else if continue_path.is_empty() {
        format!("{loop_id}-turn-s{}", step + 1)
    } else {
        format!("{loop_id}-path-s{step}")
    }
}

fn decision_terminals(
    nodes: &[RawNode],
    decision: &str,
    continue_ordinal: u32,
    limit: &str,
    body: &BTreeSet<String>,
) -> Result<BTreeSet<String>, CompositionError> {
    let node = nodes
        .iter()
        .find(|node| node.id == decision)
        .ok_or_else(|| {
            CompositionError::new(
                "missing_child",
                format!("decision {decision} is not a node"),
            )
        })?;
    let cases = node
        .fields
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| CompositionError::new("bad_branch", "decision needs cases"))?;
    let mut terminals = BTreeSet::new();
    for case in cases {
        let ordinal = case.get("ordinal").and_then(Value::as_u64).unwrap_or(0);
        let child = case.get("child").and_then(Value::as_str).unwrap_or("");
        if u32::try_from(ordinal).unwrap_or(0) == continue_ordinal
            || child == limit
            || child.is_empty()
        {
            continue;
        }
        if body.contains(child) {
            return Err(CompositionError::new(
                "bounded_loop_rejected",
                format!("terminal {child} is inside the loop body"),
            ));
        }
        terminals.insert(child.to_owned());
    }
    Ok(terminals)
}

fn carry_edges(
    fields: &Map<String, Value>,
) -> Result<Vec<(String, String, String, String)>, CompositionError> {
    let Some(rows) = fields.get("carry") else {
        return Ok(Vec::new());
    };
    let rows = rows
        .as_array()
        .ok_or_else(|| CompositionError::new("bounded_loop_rejected", "carry must be an array"))?;
    let mut carry = Vec::new();
    for row in rows {
        let edge = row.as_object().ok_or_else(|| {
            CompositionError::new("bounded_loop_rejected", "carry edge must be an object")
        })?;
        carry.push((
            required_token(edge, "from")?,
            required_token(edge, "from_port")?,
            required_token(edge, "to")?,
            required_token(edge, "to_port")?,
        ));
    }
    Ok(carry)
}

fn clone_node(node: &RawNode, step: u32, rewrite: &BTreeMap<String, String>) -> RawNode {
    let mut fields = node.fields.clone();
    rewrite_control_fields(&mut fields, rewrite);
    fields.insert("id".to_owned(), Value::String(step_id(&node.id, step)));
    RawNode {
        id: step_id(&node.id, step),
        kind: node.kind.clone(),
        fields,
    }
}

fn rewrite_control_fields(fields: &mut Map<String, Value>, rewrite: &BTreeMap<String, String>) {
    for key in ["child", "body", "handler"] {
        if let Some(Value::String(value)) = fields.get_mut(key) {
            if let Some(next) = rewrite.get(value) {
                *value = next.clone();
            }
        }
    }
    if let Some(Value::Array(children)) = fields.get_mut("children") {
        for child in children {
            if let Some(text) = child.as_str() {
                if let Some(next) = rewrite.get(text) {
                    *child = Value::String(next.clone());
                }
            }
        }
    }
    if let Some(Value::Array(cases)) = fields.get_mut("cases") {
        for case in cases {
            if let Some(child) = case.get("child").and_then(Value::as_str) {
                if let Some(next) = rewrite.get(child) {
                    case.as_object_mut()
                        .expect("case")
                        .insert("child".to_owned(), Value::String(next.clone()));
                }
            }
        }
    }
}

fn set_continue_child(
    node: &mut RawNode,
    ordinal: u32,
    target: &str,
) -> Result<(), CompositionError> {
    let cases = node
        .fields
        .get_mut("cases")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| CompositionError::new("bad_branch", "decision needs cases"))?;
    let mut found = false;
    for case in cases.iter_mut() {
        if case.get("ordinal").and_then(Value::as_u64) == Some(u64::from(ordinal)) {
            case.as_object_mut()
                .expect("case")
                .insert("child".to_owned(), Value::String(target.to_owned()));
            found = true;
        }
    }
    if !found {
        return Err(CompositionError::new(
            "bounded_loop_rejected",
            format!("continue ordinal {ordinal} is not a decision case"),
        ));
    }
    Ok(())
}

fn sequence_node(id: &str, children: &[String]) -> RawNode {
    let mut fields = Map::new();
    fields.insert("id".to_owned(), Value::String(id.to_owned()));
    fields.insert("kind".to_owned(), Value::String("sequence".to_owned()));
    fields.insert(
        "children".to_owned(),
        Value::Array(children.iter().cloned().map(Value::String).collect()),
    );
    RawNode {
        id: id.to_owned(),
        kind: "sequence".to_owned(),
        fields,
    }
}

fn rewritten(edge: &Edge, rewrite: &BTreeMap<String, String>) -> Edge {
    Edge {
        from: rewrite
            .get(&edge.from)
            .cloned()
            .unwrap_or_else(|| edge.from.clone()),
        from_port: edge.from_port.clone(),
        to: rewrite
            .get(&edge.to)
            .cloned()
            .unwrap_or_else(|| edge.to.clone()),
        to_port: edge.to_port.clone(),
    }
}

fn rewrite_control_id(node: &mut RawNode, from: &str, to: &str) {
    let mut rewrite = BTreeMap::new();
    rewrite.insert(from.to_owned(), to.to_owned());
    rewrite_control_fields(&mut node.fields, &rewrite);
}

fn step_id(id: &str, step: u32) -> String {
    format!("{id}-s{step}")
}

#[allow(clippy::too_many_arguments)]
/// The four artifacts one user-graph lowering produces.
pub(crate) struct EmitGraphOutput {
    pub assembly: HarnessAssembly,
    pub profiles: Vec<ProfileBinding>,
    pub implementations: Vec<ImplementationBinding>,
    pub sources: Vec<SourceBinding>,
}

/// The user-graph inputs the lowering consumes.
struct EmitGraphInput<'a> {
    name: &'a str,
    root: &'a str,
    nodes: &'a [RawNode],
    edges: &'a [Edge],
    document: &'a Map<String, Value>,
    budgets: Value,
    bounded: bool,
    cancel_before_start: bool,
    modules: Vec<Value>,
}

fn emit_graph(input: EmitGraphInput<'_>) -> Result<EmitGraphOutput, CompositionError> {
    let EmitGraphInput {
        name,
        root,
        nodes,
        edges,
        document,
        budgets,
        bounded,
        cancel_before_start,
        modules,
    } = input;
    let mut builder = HarnessBuilder::new(name);
    if bounded {
        builder.mark_bounded_unrolling();
    }
    let mut specs: BTreeMap<String, ComponentSpec> = BTreeMap::new();
    if let Some(rows) = document.get("components").and_then(Value::as_array) {
        for row in rows {
            let spec = spec_from_object(row.as_object().ok_or_else(|| {
                CompositionError::new("harness_rejected", "component must be an object")
            })?)?;
            specs.insert(spec.name.clone(), spec);
        }
    }
    let mut implementations: Vec<ImplementationBinding> = Vec::new();
    let mut profiles: Vec<ProfileBinding> = Vec::new();
    let mut sources = Vec::new();
    for node in nodes {
        let row = if node.kind == "bounded_loop" {
            return Err(CompositionError::new(
                "harness_ir_rejected",
                "bounded_loop survived expansion",
            ));
        } else {
            contract_for(&node.kind)?
        };
        sources.push(SourceBinding {
            user_node: node.id.clone(),
            lowered: vec![node.id.clone()],
            opcode: row.lowers_to.to_owned(),
        });
        match node.kind.as_str() {
            "input" => {
                builder.input(
                    &node.id,
                    &required_token(&node.fields, "name")?,
                    node.fields
                        .get("value_type")
                        .and_then(Value::as_str)
                        .unwrap_or("string"),
                );
                if let Some(default_value) = node.fields.get("default").and_then(Value::as_str) {
                    if !default_value.is_empty() {
                        builder.set_input_default(&node.id, default_value);
                    }
                }
            }
            "output" => {
                builder.output(&node.id, &required_token(&node.fields, "name")?);
            }
            "sequence" => {
                let children = string_list(&node.fields, "children")?;
                let refs: Vec<&str> = children.iter().map(String::as_str).collect();
                builder.sequence(&node.id, &refs);
            }
            "branch" | "select" | "decision" => {
                let cases = cases_of(&node.fields)?;
                let selector = node
                    .fields
                    .get("selector")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                builder.branch_with_selector(&node.id, selector, &cases);
            }
            "retry" => {
                builder.retry(&node.id, &required_token(&node.fields, "child")?);
            }
            "handle" => {
                let failure = failure_pin(&node.fields)?;
                builder.handle(
                    &node.id,
                    &required_token(&node.fields, "child")?,
                    &required_token(&node.fields, "handler")?,
                    failure,
                );
            }
            "loop" | "foreach" => {
                let items = string_list(&node.fields, "items")?;
                builder.loop_over(&node.id, &items, &required_token(&node.fields, "body")?);
            }
            "bounded_while" => {
                let max_iterations = node
                    .fields
                    .get("max_iterations")
                    .and_then(Value::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or_else(|| {
                        CompositionError::new(
                            "while_bound_rejected",
                            "bounded_while max_iterations must be a positive u32",
                        )
                    })?;
                if max_iterations == 0 {
                    return Err(CompositionError::new(
                        "while_bound_rejected",
                        "bounded_while max_iterations must be > 0",
                    ));
                }
                let stop_token = optional_token(&node.fields, "stop_token")?;
                if stop_token.as_deref() == Some("") {
                    return Err(CompositionError::new(
                        "while_bound_rejected",
                        "bounded_while stop_token must be non-empty when present",
                    ));
                }
                let guard = node
                    .fields
                    .get("guard")
                    .map(crate::context_compose::parse_state_expr_json)
                    .transpose()?;
                let carry_type = optional_token(&node.fields, "carry_type")?;
                builder.bounded_while_state(
                    &node.id,
                    &required_token(&node.fields, "body")?,
                    max_iterations,
                    &required_token(&node.fields, "initial_carry")?,
                    &required_token(&node.fields, "continue_token")?,
                    stop_token.as_deref(),
                    guard,
                    carry_type.as_deref(),
                );
            }
            "parallel" => {
                if node.fields.get("value_join").and_then(Value::as_bool) == Some(true) {
                    return Err(CompositionError::new(
                        "parallel_value_join_refused",
                        "parallel value join is blocked; independent branch results stay separate",
                    ));
                }
                let branches = string_list(&node.fields, "branches")?;
                let refs: Vec<&str> = branches.iter().map(String::as_str).collect();
                builder.parallel(&node.id, &refs);
            }
            "module" => {
                let bindings = module_bindings(&node.fields)?;
                builder.module_instance(
                    &node.id,
                    &required_token(&node.fields, "module")?,
                    &required_token(&node.fields, "version")?,
                    &required_token(&node.fields, "digest")?,
                );
                builder.set_module_bindings(&node.id, bindings)?;
            }
            "model" | "agent" | "tool" | "parser" | "prompt" | "context" => {
                let component = required_token(&node.fields, "component")?;
                let spec = node_spec(node, row, &component, &specs)?;
                if let Some(existing) = specs.get(&component) {
                    if existing.behavior != spec.behavior
                        || existing.version != spec.version
                        || existing.prefix != spec.prefix
                        || existing.role != spec.role
                    {
                        return Err(CompositionError::new(
                            "component_version_rejected",
                            format!("component {component} is declared with conflicting config"),
                        ));
                    }
                } else {
                    specs.insert(component.clone(), spec);
                }
                if let Some(profile) = optional_token(&node.fields, "profile")? {
                    let profile_version = node
                        .fields
                        .get("profile_version")
                        .and_then(Value::as_str)
                        .unwrap_or("1.0.0");
                    keep_profile_binding(
                        &mut profiles,
                        &node.id,
                        &component,
                        &profile,
                        profile_version,
                    )?;
                }
                let role = if row.role == Some("agent") {
                    builder.agent(&node.id, &required_token(&node.fields, "component")?);
                    "agent"
                } else {
                    builder.tool(&node.id, &required_token(&node.fields, "component")?);
                    "tool"
                };
                if let Some(implementation) = optional_token(&node.fields, "implementation")? {
                    keep_implementation_binding(
                        &mut implementations,
                        &node.id,
                        &component,
                        &implementation,
                        role,
                    )?;
                }
            }
            other => {
                return Err(CompositionError::new(
                    "harness_ir_rejected",
                    format!("kind {other} cannot be lowered"),
                ));
            }
        }
    }
    bind_module_profiles(&mut profiles, &modules)?;
    for spec in specs.into_values() {
        builder.component(spec);
    }
    for edge in edges {
        builder.connect(&edge.from, &edge.from_port, &edge.to, &edge.to_port);
    }
    let mut invocation_policies =
        crate::invocation::parse_policy_map(document.get("invocation_policies"))?;
    for node in nodes {
        if !matches!(
            node.kind.as_str(),
            "model" | "agent" | "tool" | "parser" | "prompt" | "context"
        ) {
            continue;
        }
        if let Some(value) = node.fields.get("policy") {
            let policy = crate::invocation::InvocationPolicy::from_value(&node.id, value)?;
            if invocation_policies
                .insert(node.id.clone(), policy)
                .is_some()
            {
                return Err(CompositionError::new(
                    "invocation_policy_rejected",
                    format!("node {} has duplicate policy declarations", node.id),
                ));
            }
        }
    }
    let mut assembly = builder.finish(root, budgets);
    assembly.modules = modules;
    assembly.cancel_before_start = cancel_before_start;
    assembly.projections = projections_of(document)?;
    assembly.output_map = output_map_of(document)?;
    assembly.invocation_policies = invocation_policies;
    Ok(EmitGraphOutput {
        assembly,
        profiles,
        implementations,
        sources,
    })
}

fn projections_of(
    document: &Map<String, Value>,
) -> Result<Vec<crate::structured::DataProjection>, CompositionError> {
    let Some(rows) = document.get("edges").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut projections = Vec::new();
    for row in rows {
        let edge = row.as_object().ok_or_else(|| {
            CompositionError::new("harness_edge_rejected", "edge must be an object")
        })?;
        let field = optional_token(edge, "field")?;
        let index = match edge.get("index") {
            None => None,
            Some(value) => Some(
                u32::try_from(value.as_u64().ok_or_else(|| {
                    CompositionError::new(
                        "collection_index_rejected",
                        "edge index must be an unsigned integer",
                    )
                })?)
                .map_err(|_| {
                    CompositionError::new(
                        "collection_index_rejected",
                        "edge index does not fit u32",
                    )
                })?,
            ),
        };
        if field.is_none() && index.is_none() {
            continue;
        }
        projections.push(crate::structured::DataProjection {
            to: required_token(edge, "to")?,
            to_port: required_token(edge, "to_port")?,
            projection: crate::structured::StringProjection { field, index },
        });
    }
    Ok(projections)
}

fn output_map_of(
    document: &Map<String, Value>,
) -> Result<Vec<crate::structured::OutputMapRow>, CompositionError> {
    let Some(rows) = document.get("output_map") else {
        return Ok(Vec::new());
    };
    let rows = rows.as_array().ok_or_else(|| {
        CompositionError::new("output_map_rejected", "output_map must be an array")
    })?;
    let mut mapped = Vec::new();
    for row in rows {
        let object = row.as_object().ok_or_else(|| {
            CompositionError::new("output_map_rejected", "output map row must be an object")
        })?;
        mapped.push(crate::structured::OutputMapRow {
            name: required_token(object, "name")?,
            node: required_token(object, "node")?,
            port: required_token(object, "port")?,
        });
    }
    Ok(mapped)
}

/// Maps committed node outputs onto the harness output map.
///
/// A missing producer is an error. This does not parse a JSON string into a
/// record and does not invent a value.
///
/// # Errors
/// [`CompositionError`] when a row is not an `out` port, repeats a name, or
/// names a node that did not bind a string output.
pub fn map_bound_outputs(
    outputs: &[crate::execute::BoundOutput],
    rows: &[crate::structured::OutputMapRow],
) -> Result<BTreeMap<String, String>, CompositionError> {
    let mut mapped = BTreeMap::new();
    for row in rows {
        if row.port != "out" {
            return Err(CompositionError::new(
                "output_map_port_rejected",
                format!("output map {} port {} is not out", row.name, row.port),
            ));
        }
        let Some(bound) = outputs.iter().find(|output| output.node_id == row.node) else {
            return Err(CompositionError::new(
                "output_map_unbound",
                format!(
                    "output map {} has no bound output from {}",
                    row.name, row.node
                ),
            ));
        };
        if mapped
            .insert(row.name.clone(), bound.value.clone())
            .is_some()
        {
            return Err(CompositionError::new(
                "output_map_duplicate",
                format!("output map name {} is repeated", row.name),
            ));
        }
    }
    Ok(mapped)
}

fn node_spec(
    node: &RawNode,
    row: &component_contract::ContractRow,
    component: &str,
    table: &BTreeMap<String, ComponentSpec>,
) -> Result<ComponentSpec, CompositionError> {
    if let Some(existing) = table.get(component) {
        if node.fields.get("behavior").is_none() && node.fields.get("version").is_none() {
            return Ok(existing.clone());
        }
    }
    let behavior = node
        .fields
        .get("behavior")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| table.get(component).map(|spec| spec.behavior.clone()))
        .unwrap_or_else(|| default_behavior(&node.kind).to_owned());
    component_contract::admit_behavior(row, &behavior)?;
    if behavior == "prompt" {
        let template = node
            .fields
            .get("prefix")
            .and_then(Value::as_str)
            .unwrap_or("");
        reject_unknown_placeholders(template)?;
    }
    let version = node
        .fields
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("1.0.0");
    if !safe_token(version) || version == "latest" {
        return Err(CompositionError::new(
            "component_version_rejected",
            format!("component {component} version must be an exact pin"),
        ));
    }
    if let Some(existing) = table.get(component) {
        if existing.version != version {
            return Err(CompositionError::new(
                "component_version_rejected",
                format!(
                    "component {component} version {version} does not match {}",
                    existing.version
                ),
            ));
        }
    }
    Ok(ComponentSpec {
        name: component.to_owned(),
        version: version.to_owned(),
        role: row.role.unwrap_or("tool"),
        behavior,
        prefix: node
            .fields
            .get("prefix")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        failure: node
            .fields
            .get("failure")
            .and_then(Value::as_str)
            .map(str::to_owned),
        tool_catalog: string_list(&node.fields, "tool_catalog")?,
    })
}

fn spec_from_object(object: &Map<String, Value>) -> Result<ComponentSpec, CompositionError> {
    let name = required_token(object, "name")?;
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("1.0.0");
    let role = match object.get("role").and_then(Value::as_str).unwrap_or("tool") {
        "agent" => "agent",
        "tool" => "tool",
        other => {
            return Err(CompositionError::new(
                "component_role_rejected",
                format!("component {name} role {other} is not agent or tool"),
            ));
        }
    };
    let behavior = object
        .get("behavior")
        .and_then(Value::as_str)
        .unwrap_or("echo");
    Ok(ComponentSpec {
        name,
        version: version.to_owned(),
        role,
        behavior: behavior.to_owned(),
        prefix: object
            .get("prefix")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        failure: object
            .get("failure")
            .and_then(Value::as_str)
            .map(str::to_owned),
        tool_catalog: string_list(object, "tool_catalog")?,
    })
}

fn default_behavior(kind: &str) -> &'static str {
    match kind {
        "parser" => "react_parser",
        "prompt" => "prompt",
        "context" => "join",
        "model" | "agent" => "prefix",
        _ => "echo",
    }
}

fn reject_unknown_placeholders(template: &str) -> Result<(), CompositionError> {
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                "prompt placeholder is not closed",
            ));
        };
        let name = &after[..end];
        if name != "in" && name != "context" && name != "task" {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                format!("prompt placeholder {{{name}}} is not admitted"),
            ));
        }
        rest = &after[end + 1..];
    }
    Ok(())
}

fn cases_of(fields: &Map<String, Value>) -> Result<Vec<(u32, String)>, CompositionError> {
    let rows = fields
        .get("cases")
        .and_then(Value::as_array)
        .ok_or_else(|| CompositionError::new("bad_branch", "branch needs cases"))?;
    let mut cases = Vec::new();
    for row in rows {
        let case = row
            .as_object()
            .ok_or_else(|| CompositionError::new("bad_branch", "case must be an object"))?;
        let ordinal =
            u32::try_from(case.get("ordinal").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0);
        let child = case
            .get("child")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        cases.push((ordinal, child));
    }
    Ok(cases)
}

fn failure_pin(fields: &Map<String, Value>) -> Result<crate::model::FailurePin, CompositionError> {
    let failure = fields
        .get("failure")
        .ok_or_else(|| CompositionError::new("harness_rejected", "handle needs a failure pin"))?;
    let object = failure.as_object().ok_or_else(|| {
        CompositionError::new("harness_rejected", "failure pin must be an object")
    })?;
    let specification_id = object
        .get("specification_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let type_name = object
        .get("type_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let digest_hex = object
        .get("digest_hex")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if specification_id.is_empty() || type_name.is_empty() || digest_hex.is_empty() {
        return Err(CompositionError::new(
            "harness_rejected",
            "failure pin needs specification_id, type_name and digest_hex",
        ));
    }
    Ok(crate::model::FailurePin {
        specification_id,
        type_name,
        digest_hex,
    })
}

fn required_token(object: &Map<String, Value>, key: &str) -> Result<String, CompositionError> {
    let value = object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| CompositionError::new("harness_rejected", format!("missing {key}")))?;
    if !safe_token(value) {
        return Err(CompositionError::new(
            "harness_rejected",
            format!("{key} must be an ascii token"),
        ));
    }
    Ok(value.to_owned())
}

fn optional_token(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, CompositionError> {
    match object.get(key).and_then(Value::as_str) {
        None => Ok(None),
        Some(value) if safe_token(value) => Ok(Some(value.to_owned())),
        Some(_) => Err(CompositionError::new(
            "harness_rejected",
            format!("{key} must be an ascii token"),
        )),
    }
}

fn module_bindings(
    fields: &Map<String, Value>,
) -> Result<BTreeMap<String, String>, CompositionError> {
    let Some(value) = fields.get("bindings") else {
        return Ok(BTreeMap::new());
    };
    let object = value.as_object().ok_or_else(|| {
        CompositionError::new("harness_rejected", "module bindings must be an object")
    })?;
    let mut bindings = BTreeMap::new();
    for (key, value) in object {
        if !safe_token(key) {
            return Err(CompositionError::new(
                "harness_rejected",
                format!("binding {key} must be an ascii token"),
            ));
        }
        let encoded = value.as_str().ok_or_else(|| {
            CompositionError::new("harness_rejected", "binding values must be strings")
        })?;
        bindings.insert(key.clone(), encoded.to_owned());
    }
    Ok(bindings)
}

fn string_list(object: &Map<String, Value>, key: &str) -> Result<Vec<String>, CompositionError> {
    let Some(value) = object.get(key) else {
        return Ok(Vec::new());
    };
    let rows = value.as_array().ok_or_else(|| {
        CompositionError::new("harness_rejected", format!("{key} must be an array"))
    })?;
    rows.iter()
        .map(|row| {
            row.as_str().map(str::to_owned).ok_or_else(|| {
                CompositionError::new("harness_rejected", format!("{key} must be strings"))
            })
        })
        .collect()
}

fn keep_profile_binding(
    profiles: &mut Vec<ProfileBinding>,
    node_id: &str,
    component: &str,
    profile: &str,
    profile_version: &str,
) -> Result<(), CompositionError> {
    if !safe_token(profile_version) {
        return Err(CompositionError::new(
            "harness_rejected",
            "profile_version must be an ascii token",
        ));
    }
    if let Some(existing) = profiles.iter().find(|row| row.component == component) {
        if existing.profile_id != profile || existing.profile_version != profile_version {
            return Err(CompositionError::new(
                "profile_component_conflict",
                format!(
                    "component {component} cannot take profile {}@{} and {profile}@{profile_version}",
                    existing.profile_id, existing.profile_version
                ),
            ));
        }
        return Ok(());
    }
    profiles.push(ProfileBinding {
        node_id: node_id.to_owned(),
        component: component.to_owned(),
        profile_id: profile.to_owned(),
        profile_version: profile_version.to_owned(),
    });
    Ok(())
}

/// A profile named inside a module body is a component seal, not a per-instance
/// rewrite. Expansion keeps one binding. A different version is refused here,
/// before the body parser drops the authoring field.
fn bind_module_profiles(
    profiles: &mut Vec<ProfileBinding>,
    modules: &[Value],
) -> Result<(), CompositionError> {
    for module in modules {
        let Some(object) = module.as_object() else {
            continue;
        };
        let module_id = object.get("id").and_then(Value::as_str).unwrap_or("module");
        let Some(nodes) = object
            .get("body")
            .and_then(|body| body.get("nodes"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for node in nodes {
            let Some(node) = node.as_object() else {
                continue;
            };
            let kind = node.get("kind").and_then(Value::as_str).unwrap_or("");
            if !matches!(
                kind,
                "model" | "agent" | "tool" | "parser" | "prompt" | "context"
            ) {
                continue;
            }
            let Some(profile) = node.get("profile").and_then(Value::as_str) else {
                continue;
            };
            if !safe_token(profile) {
                return Err(CompositionError::new(
                    "harness_rejected",
                    "module profile id must be an ascii token",
                ));
            }
            let component = node.get("component").and_then(Value::as_str).unwrap_or("");
            if component.is_empty() {
                return Err(CompositionError::new(
                    "harness_rejected",
                    format!("module {module_id} profile {profile} names no component"),
                ));
            }
            let profile_version = node
                .get("profile_version")
                .and_then(Value::as_str)
                .unwrap_or("1.0.0");
            let node_id = node.get("id").and_then(Value::as_str).unwrap_or("node");
            keep_profile_binding(
                profiles,
                &format!("{module_id}:{node_id}"),
                component,
                profile,
                profile_version,
            )?;
        }
    }
    Ok(())
}

/// Module bodies keep policy as authoring metadata. After the ordinary module
/// expander has produced its origin map, clone that policy onto every flattened
/// occurrence node. No module instance can rewrite another instance's policy.
fn inherit_module_policies(
    document: &crate::document::WorkflowDocument,
    modules: &[Value],
    policies: &mut BTreeMap<String, crate::invocation::InvocationPolicy>,
) -> Result<(), CompositionError> {
    let Some(provenance) = &document.provenance else {
        return Ok(());
    };
    for origin in &provenance.origins {
        let Some(module_id) = &origin.origin_module else {
            continue;
        };
        let Some(module) = modules.iter().find(|module| {
            let id = module.get("id").and_then(Value::as_str).unwrap_or("");
            let version = module.get("version").and_then(Value::as_str).unwrap_or("");
            id == module_id || format!("{id}@{version}") == *module_id
        }) else {
            continue;
        };
        let Some(node) = module
            .get("body")
            .and_then(|body| body.get("nodes"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|node| {
                node.get("id").and_then(Value::as_str) == Some(origin.origin_node.as_str())
            })
        else {
            continue;
        };
        let Some(value) = node.get("policy") else {
            continue;
        };
        let policy =
            crate::invocation::InvocationPolicy::from_value(&origin.flattened_node, value)?;
        if let Some(existing) = policies.get(&origin.flattened_node) {
            if existing.policy_digest != policy.policy_digest {
                return Err(CompositionError::new(
                    "invocation_policy_rejected",
                    format!(
                        "module node {} has conflicting policies",
                        origin.flattened_node
                    ),
                ));
            }
        } else {
            policies.insert(origin.flattened_node.clone(), policy);
        }
    }
    Ok(())
}

fn safe_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// Validates the lowered composition. Exposed so a caller can reuse the same
/// gate the assembler already ran.
///
/// # Errors
/// The composition validator's first error.
pub fn validate_lowered(composition: &Composition) -> Result<(), CompositionError> {
    composition.validate().map(|_| ())
}
