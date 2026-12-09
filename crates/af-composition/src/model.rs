//! The user composition graph.
//!
//! This is an authoring document, not Canonical IR, not a plan ABI, and not
//! a runtime state machine. Validation rejects graphs that cannot lower onto
//! the frozen opcodes.

use crate::catalog::{self, Direction};
use crate::context_compose::StateExpr;
use crate::error::CompositionError;
use std::collections::{BTreeMap, BTreeSet};

/// A pinned failure schema the HANDLE clause may match.
///
/// The digest must be the exact pin already present in the type-schema
/// universe used at compile time. This type does not allocate a new schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailurePin {
    /// Specification id, for example `agentflow.test.semantic@1`.
    pub specification_id: String,
    /// Type name inside that specification.
    pub type_name: String,
    /// Lowercase sha256 hex of the `type-schema` domain pin.
    pub digest_hex: String,
}

/// One branch case. The ordinal is the SELECT case ordinal the reducer matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchCase {
    /// Case ordinal, greater than zero.
    pub ordinal: u32,
    /// Child node id.
    pub child: String,
}

/// A composition node. Control children live here; data movement lives on edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    /// A workflow input. Lowers to a run parameter, not an opcode.
    Input {
        /// Parameter name.
        name: String,
        /// `string`, `int64`, or `bool`.
        value_type: String,
        /// Encoded default used only when the run omits this parameter.
        default_value: Option<String>,
    },
    /// An agent leaf. Lowers to INVOKE.
    Agent {
        /// Component name the local handler is registered under.
        component: String,
    },
    /// A tool leaf. Lowers to INVOKE.
    Tool {
        /// Component name the local handler is registered under.
        component: String,
    },
    /// Sequential composition. Child order is execution order.
    Sequence {
        /// Child node ids, in execution order.
        children: Vec<String>,
    },
    /// Exclusive branch. The selector is the case ordinal to run.
    Branch {
        /// Admitted case ordinal, lowered to a constant int64 expression.
        selector: i64,
        /// Declared cases.
        cases: Vec<BranchCase>,
    },
    /// One immediate retry. The child may fail once and run again.
    Retry {
        /// Protected child node id.
        child: String,
    },
    /// Failure handler. The handler runs only when the child fails with `failure`.
    Handle {
        /// Protected child node id.
        child: String,
        /// Exact failure pin the clause matches.
        failure: FailurePin,
        /// Handler node id.
        handler: String,
    },
    /// Parallel control. Value join is not lowered.
    Parallel {
        /// Branch node ids. Ordinals are assigned in this order, starting at 1.
        branches: Vec<String>,
    },
    /// Bounded foreach. `items` are lowered to a constant list.
    Loop {
        /// Admitted item strings.
        items: Vec<String>,
        /// Body node id. It may read this loop's `item` port.
        body: String,
    },
    /// Bounded while. Lowers to `IterateBody::While`, not a fourteenth opcode.
    BoundedWhile {
        /// Body node id. Its string output updates the carry slot.
        body: String,
        /// Explicit iteration cap. Zero is rejected; v1 has no unbounded while.
        max_iterations: u32,
        /// Carry value bound before the first guard.
        initial_carry: String,
        /// Guard is `carry == continue_token` when `stop_token` is absent.
        continue_token: String,
        /// When set, the guard is `carry != stop_token` on the same slot.
        /// Absent keeps the equality guard. Not a new opcode.
        stop_token: Option<String>,
        /// Optional typed guard over `local`, `guard`, `observation`, `count`,
        /// and closed literals. Lowered only onto existing canonical expressions.
        /// `None` preserves the token comparison above.
        guard: Option<StateExpr>,
        /// Explicit experimental carry type: `string`, `bool`, or `int64`.
        /// Absent preserves the legacy string carry. No textual type guessing.
        carry_type: Option<String>,
    },
    /// A workflow result. Not an opcode. Its expression is evaluated after the run.
    Output {
        /// Result name. Not a node id.
        name: String,
    },
}

/// One node of the composition graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Unique node id.
    pub id: String,
    /// Kind and its control children.
    pub kind: NodeKind,
}

/// A data edge. Control structure is not expressed as edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    /// Producer node id.
    pub from: String,
    /// Producer port name.
    pub from_port: String,
    /// Consumer node id.
    pub to: String,
    /// Consumer port name.
    pub to_port: String,
}

/// A user-defined composition, before validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composition {
    /// Stable composition name. Used as the run id token.
    pub name: String,
    /// Nodes.
    pub nodes: Vec<Node>,
    /// Data edges.
    pub edges: Vec<Edge>,
    /// Control root. Must not be an input.
    pub root: String,
}

/// A composition that passed connection and lowering constraints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedComposition {
    composition: Composition,
}

impl ValidatedComposition {
    /// The validated graph.
    #[must_use]
    pub fn composition(&self) -> &Composition {
        &self.composition
    }
}

impl Composition {
    /// Checks identity, ports, control-tree shape and data edges.
    ///
    /// # Errors
    /// [`CompositionError`] naming the first violated constraint.
    pub fn validate(&self) -> Result<ValidatedComposition, CompositionError> {
        validate(self)?;
        Ok(ValidatedComposition {
            composition: self.clone(),
        })
    }
}

fn validate(composition: &Composition) -> Result<(), CompositionError> {
    if composition.name.is_empty()
        || !composition
            .name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-')
    {
        return Err(CompositionError::new(
            "invalid_name",
            "composition name must be a non-empty ascii token",
        ));
    }
    let mut nodes: BTreeMap<&str, &Node> = BTreeMap::new();
    for node in &composition.nodes {
        if node.id.is_empty() || nodes.insert(node.id.as_str(), node).is_some() {
            return Err(CompositionError::new(
                "duplicate_node",
                format!("node id {:?} is missing or duplicated", node.id),
            ));
        }
        validate_kind(node, composition)?;
    }
    let Some(root) = nodes.get(composition.root.as_str()) else {
        return Err(CompositionError::new(
            "missing_root",
            format!("root {:?} is not a node", composition.root),
        ));
    };
    if matches!(root.kind, NodeKind::Input { .. } | NodeKind::Output { .. }) {
        return Err(CompositionError::new(
            "input_root",
            "an input or workflow output cannot be the control root",
        ));
    }
    let mut parents: BTreeMap<&str, &str> = BTreeMap::new();
    for node in &composition.nodes {
        for child in control_children(node) {
            if !nodes.contains_key(child) {
                return Err(CompositionError::new(
                    "missing_child",
                    format!("node {} references missing child {child}", node.id),
                ));
            }
            if parents.insert(child, node.id.as_str()).is_some() {
                return Err(CompositionError::new(
                    "multiple_parents",
                    format!("node {child} has more than one control parent"),
                ));
            }
        }
    }
    if parents.contains_key(composition.root.as_str()) {
        return Err(CompositionError::new(
            "rooted_cycle",
            "the control root is also a child",
        ));
    }
    for node in &composition.nodes {
        if node.id != composition.root
            && !matches!(node.kind, NodeKind::Input { .. } | NodeKind::Output { .. })
            && !parents.contains_key(node.id.as_str())
        {
            return Err(CompositionError::new(
                "unreachable",
                format!("node {} is not reachable from the control root", node.id),
            ));
        }
    }
    if control_cycle(&composition.root, &nodes) {
        return Err(CompositionError::new(
            "control_cycle",
            "the control tree contains a cycle",
        ));
    }
    let edge_errors = edge_diagnostics(composition, &nodes);
    if let Some(error) = edge_errors.into_iter().next() {
        return Err(error);
    }
    reject_item_escape(composition, &nodes)
}

/// Every connection problem an editor can show. Structural failures stop the
/// scan, because later port checks would only repeat a missing node.
#[must_use]
pub fn diagnose(composition: &Composition) -> Vec<CompositionError> {
    if let Err(error) = validate_structure(composition) {
        return vec![error];
    }
    let nodes = node_index(composition);
    edge_diagnostics(composition, &nodes)
}

fn validate_structure(composition: &Composition) -> Result<(), CompositionError> {
    validate(composition).or_else(|error| {
        if is_edge_code(error.code()) {
            Ok(())
        } else {
            Err(error)
        }
    })
}

fn is_edge_code(code: &str) -> bool {
    matches!(
        code,
        "bad_edge"
            | "bad_port"
            | "control_has_no_data_port"
            | "port_type_mismatch"
            | "duplicate_input"
            | "data_cycle"
            | "missing_input"
            | "value_join_blocked"
    )
}

fn node_index(composition: &Composition) -> BTreeMap<&str, &Node> {
    composition
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect()
}

fn validate_kind(node: &Node, composition: &Composition) -> Result<(), CompositionError> {
    match &node.kind {
        NodeKind::Input { name, .. }
        | NodeKind::Agent { component: name }
        | NodeKind::Tool { component: name }
            if name.is_empty() =>
        {
            Err(CompositionError::new(
                "empty_component",
                format!("node {} has an empty name", node.id),
            ))
        }
        NodeKind::Sequence { children } if children.is_empty() || has_duplicate(children) => {
            Err(CompositionError::new(
                "bad_sequence",
                format!("sequence {} needs distinct children", node.id),
            ))
        }
        NodeKind::Branch { selector, cases } => {
            let dynamic = composition
                .edges
                .iter()
                .any(|edge| edge.to == node.id && edge.to_port == "selector");
            validate_branch(&node.id, *selector, cases, dynamic)
        }
        NodeKind::Retry { child }
        | NodeKind::Loop { body: child, .. }
        | NodeKind::BoundedWhile { body: child, .. }
            if child.is_empty() =>
        {
            Err(CompositionError::new(
                "missing_child",
                format!("node {} has an empty child", node.id),
            ))
        }
        NodeKind::BoundedWhile { max_iterations, .. } if *max_iterations == 0 => {
            Err(CompositionError::new(
                "while_bound_rejected",
                format!("bounded while {} needs max_iterations > 0", node.id),
            ))
        }
        NodeKind::Loop { items, .. } => validate_loop(&node.id, items, composition),
        NodeKind::Handle {
            child,
            handler,
            failure,
        } => validate_handle(&node.id, child, handler, failure),
        NodeKind::Parallel { branches } if branches.len() < 2 || has_duplicate(branches) => {
            Err(CompositionError::new(
                "bad_parallel",
                format!("parallel {} needs at least two distinct branches", node.id),
            ))
        }
        NodeKind::Output { name } if name.is_empty() => Err(CompositionError::new(
            "empty_output",
            format!("output {} needs a result name", node.id),
        )),
        NodeKind::Input { .. }
        | NodeKind::Agent { .. }
        | NodeKind::Tool { .. }
        | NodeKind::Sequence { .. }
        | NodeKind::Retry { .. }
        | NodeKind::BoundedWhile { .. }
        | NodeKind::Parallel { .. }
        | NodeKind::Output { .. } => Ok(()),
    }
}

fn validate_branch(
    node: &str,
    selector: i64,
    cases: &[BranchCase],
    dynamic: bool,
) -> Result<(), CompositionError> {
    if cases.len() < 2 {
        return Err(CompositionError::new(
            "bad_branch",
            format!("branch {node} needs at least two cases"),
        ));
    }
    let mut ordinals = BTreeSet::new();
    for case in cases {
        if case.ordinal == 0 || !ordinals.insert(case.ordinal) || case.child.is_empty() {
            return Err(CompositionError::new(
                "bad_branch",
                format!("branch {node} has a duplicate or zero ordinal"),
            ));
        }
    }
    if !dynamic && !cases.iter().any(|case| i64::from(case.ordinal) == selector) {
        return Err(CompositionError::new(
            "selector_outside_cases",
            format!("branch {node} selector {selector} matches no case"),
        ));
    }
    Ok(())
}

fn validate_loop(
    node: &str,
    items: &[String],
    composition: &Composition,
) -> Result<(), CompositionError> {
    let dynamic = composition
        .edges
        .iter()
        .any(|edge| edge.to == node && edge.to_port == "source");
    if dynamic && !items.is_empty() {
        return Err(CompositionError::new(
            "loop_source_conflict",
            format!("loop {node} cannot have both constant items and a source edge"),
        ));
    }
    if !dynamic && items.is_empty() {
        return Err(CompositionError::new(
            "empty_loop",
            format!("loop {node} needs at least one admitted item"),
        ));
    }
    Ok(())
}

fn reject_item_escape(
    composition: &Composition,
    nodes: &BTreeMap<&str, &Node>,
) -> Result<(), CompositionError> {
    for edge in &composition.edges {
        if edge.from_port != "item" && edge.from_port != "local" {
            continue;
        }
        let Some(producer) = nodes.get(edge.from.as_str()) else {
            continue;
        };
        let NodeKind::Loop { body, .. } = &producer.kind else {
            continue;
        };
        if !under_control(body, &edge.to, nodes) {
            let (code, what) = if edge.from_port == "item" {
                ("loop_item_escape", "item")
            } else {
                ("loop_local_escape", "local")
            };
            return Err(CompositionError::new(
                code,
                format!(
                    "loop {} {what} is not visible to {}; it stays inside the body",
                    edge.from, edge.to
                ),
            ));
        }
    }
    Ok(())
}

fn under_control(root: &str, node: &str, nodes: &BTreeMap<&str, &Node>) -> bool {
    if root == node {
        return true;
    }
    let Some(start) = nodes.get(root) else {
        return false;
    };
    let mut stack = control_children(start);
    let mut seen = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if id == node {
            return true;
        }
        if let Some(child) = nodes.get(id) {
            stack.extend(control_children(child));
        }
    }
    false
}

fn validate_handle(
    node: &str,
    child: &str,
    handler: &str,
    failure: &FailurePin,
) -> Result<(), CompositionError> {
    if child.is_empty() || handler.is_empty() || child == handler {
        return Err(CompositionError::new(
            "bad_handle",
            format!("handle {node} needs a distinct child and handler"),
        ));
    }
    if failure.specification_id.is_empty()
        || failure.type_name.is_empty()
        || failure.digest_hex.len() != 64
        || !failure
            .digest_hex
            .chars()
            .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_uppercase())
    {
        return Err(CompositionError::new(
            "bad_failure_pin",
            format!("handle {node} failure pin is not an exact lowercase sha256 pin"),
        ));
    }
    Ok(())
}

fn edge_diagnostics(
    composition: &Composition,
    nodes: &BTreeMap<&str, &Node>,
) -> Vec<CompositionError> {
    let mut errors = Vec::new();
    let mut incoming: BTreeSet<(String, String)> = BTreeSet::new();
    let mut consumers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for edge in &composition.edges {
        let Some(from) = nodes.get(edge.from.as_str()) else {
            errors.push(CompositionError::new(
                "bad_edge",
                format!("edge source {} is not a node", edge.from),
            ));
            continue;
        };
        let Some(to) = nodes.get(edge.to.as_str()) else {
            errors.push(CompositionError::new(
                "bad_edge",
                format!("edge target {} is not a node", edge.to),
            ));
            continue;
        };
        let from_ok = port_exists(from, &edge.from_port, Direction::Out);
        let to_ok = port_exists(to, &edge.to_port, Direction::In);
        if !from_ok || !to_ok {
            errors.push(port_error(from, to, edge, from_ok, to_ok));
            continue;
        }
        if let Err(error) = reject_type_mismatch(
            port_type(from, &edge.from_port, Direction::Out).unwrap_or("unknown"),
            port_type(to, &edge.to_port, Direction::In).unwrap_or("unknown"),
            &format!("{}.{}", edge.from, edge.from_port),
            &format!("{}.{}", edge.to, edge.to_port),
        ) {
            errors.push(error);
            continue;
        }
        if !incoming.insert((edge.to.clone(), edge.to_port.clone())) {
            errors.push(CompositionError::new(
                "duplicate_input",
                format!("node {} port {} has two producers", edge.to, edge.to_port),
            ));
            continue;
        }
        consumers
            .entry(edge.to.clone())
            .or_default()
            .insert(edge.to_port.clone());
        if data_cycle(edge, &composition.edges) {
            errors.push(CompositionError::new(
                "data_cycle",
                format!("data edge {}.{} starts a cycle", edge.from, edge.from_port),
            ));
        }
    }
    for node in composition.nodes.iter().filter(|node| is_leaf(&node.kind)) {
        let kind = kind_name(&node.kind);
        let Some(described) = catalog::describe(kind) else {
            continue;
        };
        for port in described.ports {
            if port.required && port.direction == Direction::In {
                let connected = consumers
                    .get(&node.id)
                    .is_some_and(|ports| ports.contains(port.name));
                if !connected {
                    errors.push(CompositionError::new(
                        "missing_input",
                        format!("node {} is missing required port {}", node.id, port.name),
                    ));
                }
            }
        }
    }
    errors
}

pub(crate) fn port_error(
    from: &Node,
    to: &Node,
    edge: &Edge,
    from_ok: bool,
    _to_ok: bool,
) -> CompositionError {
    let offender = if from_ok { to } else { from };
    let code = match &offender.kind {
        NodeKind::Parallel { .. } => "value_join_blocked",
        NodeKind::Sequence { .. }
        | NodeKind::Branch { .. }
        | NodeKind::Retry { .. }
        | NodeKind::Handle { .. } => "control_has_no_data_port",
        _ => "bad_port",
    };
    CompositionError::new(
        code,
        format!(
            "edge {}.{} -> {}.{} does not match the catalog",
            edge.from, edge.from_port, edge.to, edge.to_port
        ),
    )
}

/// Rejects a connection whose declared value types differ.
pub(crate) fn reject_type_mismatch(
    from_type: &str,
    to_type: &str,
    from: &str,
    to: &str,
) -> Result<(), CompositionError> {
    if from_type == to_type {
        Ok(())
    } else {
        Err(CompositionError::new(
            "port_type_mismatch",
            format!("edge {from} -> {to} connects {from_type} to {to_type}"),
        ))
    }
}

pub(crate) fn port_type(node: &Node, port: &str, direction: Direction) -> Option<&'static str> {
    if let NodeKind::Input { value_type, .. } = &node.kind {
        if port == "out" && direction == Direction::Out {
            return match value_type.as_str() {
                "int64" => Some("int64"),
                "bool" => Some("bool"),
                _ => Some("string"),
            };
        }
    }
    if let NodeKind::BoundedWhile { carry_type, .. } = &node.kind {
        if matches!(port, "local" | "out") {
            return match carry_type.as_deref() {
                Some("bool") => Some("bool"),
                Some("int64") => Some("int64"),
                _ => Some("string"),
            };
        }
    }
    catalog::describe(kind_name(&node.kind)).and_then(|described| {
        described
            .ports
            .iter()
            .find(|candidate| candidate.name == port && candidate.direction == direction)
            .map(|candidate| candidate.value_type)
    })
}

pub(crate) fn port_exists(node: &Node, port: &str, direction: Direction) -> bool {
    catalog::describe(kind_name(&node.kind)).is_some_and(|described| {
        described
            .ports
            .iter()
            .any(|candidate| candidate.name == port && candidate.direction == direction)
    })
}

fn control_children(node: &Node) -> Vec<&str> {
    match &node.kind {
        NodeKind::Sequence { children } => children.iter().map(String::as_str).collect(),
        NodeKind::Branch { cases, .. } => cases.iter().map(|case| case.child.as_str()).collect(),
        NodeKind::Retry { child }
        | NodeKind::Loop { body: child, .. }
        | NodeKind::BoundedWhile { body: child, .. } => vec![child.as_str()],
        NodeKind::Handle { child, handler, .. } => vec![child.as_str(), handler.as_str()],
        NodeKind::Parallel { branches } => branches.iter().map(String::as_str).collect(),
        NodeKind::Input { .. }
        | NodeKind::Agent { .. }
        | NodeKind::Tool { .. }
        | NodeKind::Output { .. } => Vec::new(),
    }
}

fn control_cycle(root: &str, nodes: &BTreeMap<&str, &Node>) -> bool {
    fn walk<'a>(
        id: &'a str,
        nodes: &'a BTreeMap<&str, &Node>,
        stack: &mut BTreeSet<&'a str>,
    ) -> bool {
        if !stack.insert(id) {
            return true;
        }
        if let Some(node) = nodes.get(id) {
            for child in control_children(node) {
                if walk(child, nodes, stack) {
                    return true;
                }
            }
        }
        stack.remove(id);
        false
    }
    walk(root, nodes, &mut BTreeSet::new())
}

fn data_cycle(start: &Edge, edges: &[Edge]) -> bool {
    let mut seen = BTreeSet::new();
    let mut cursor = start.to.as_str();
    seen.insert(start.from.as_str());
    loop {
        if !seen.insert(cursor) {
            return true;
        }
        let Some(next) = edges.iter().find(|edge| edge.from == cursor) else {
            return false;
        };
        cursor = next.to.as_str();
    }
}

fn has_duplicate(ids: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    ids.iter().any(|id| !seen.insert(id.as_str()))
}

fn is_leaf(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Agent { .. } | NodeKind::Tool { .. })
}

pub(crate) fn kind_name(kind: &NodeKind) -> &'static str {
    match kind {
        NodeKind::Input { .. } => "input",
        NodeKind::Agent { .. } => "agent",
        NodeKind::Tool { .. } => "tool",
        NodeKind::Sequence { .. } => "sequence",
        NodeKind::Branch { .. } => "branch",
        NodeKind::Retry { .. } => "retry",
        NodeKind::Handle { .. } => "handle",
        NodeKind::Parallel { .. } => "parallel",
        NodeKind::Loop { .. } => "loop",
        NodeKind::BoundedWhile { .. } => "bounded_while",
        NodeKind::Output { .. } => "output",
    }
}

#[cfg(test)]
mod tests {
    use super::reject_type_mismatch;

    #[test]
    fn mismatched_port_types_are_rejected() {
        let error =
            reject_type_mismatch("string", "int64", "a.out", "b.in").expect_err("type mismatch");
        assert_eq!(error.code(), "port_type_mismatch");
        assert!(reject_type_mismatch("string", "string", "a.out", "b.in").is_ok());
    }
}
