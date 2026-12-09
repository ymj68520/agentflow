//! Incremental graph edits for a future editor. Not a wire ABI and not a
//! second validator. Port checks reuse the catalog types already used by
//! `Composition::validate`.

use crate::catalog::Direction;
use crate::error::CompositionError;
use crate::model::{self, Composition, Edge, Node, NodeKind};

/// Adds a node. An empty or repeated id is rejected before the node is stored.
pub fn add_node(composition: &mut Composition, node: Node) -> Result<(), CompositionError> {
    if node.id.is_empty()
        || composition
            .nodes
            .iter()
            .any(|existing| existing.id == node.id)
    {
        return Err(CompositionError::new(
            "duplicate_node",
            format!("node id {:?} is missing or duplicated", node.id),
        ));
    }
    composition.nodes.push(node);
    Ok(())
}

/// Checks one data edge without inserting it.
pub fn check_connection(composition: &Composition, edge: &Edge) -> Result<(), CompositionError> {
    let from = node_by_id(composition, &edge.from)?;
    let to = node_by_id(composition, &edge.to)?;
    let from_ok = model::port_exists(from, &edge.from_port, Direction::Out);
    let to_ok = model::port_exists(to, &edge.to_port, Direction::In);
    if !from_ok || !to_ok {
        return Err(model::port_error(from, to, edge, from_ok, to_ok));
    }
    let from_type = model::port_type(from, &edge.from_port, Direction::Out)
        .ok_or_else(|| model::port_error(from, to, edge, false, to_ok))?;
    let to_type = model::port_type(to, &edge.to_port, Direction::In)
        .ok_or_else(|| model::port_error(from, to, edge, from_ok, false))?;
    model::reject_type_mismatch(from_type, to_type, &edge.from, &edge.to)
}

/// Inserts a compatible edge. A failed check leaves the graph unchanged.
pub fn connect(composition: &mut Composition, edge: Edge) -> Result<(), CompositionError> {
    check_connection(composition, &edge)?;
    if composition.edges.iter().any(|existing| {
        existing.from == edge.from
            && existing.from_port == edge.from_port
            && existing.to == edge.to
            && existing.to_port == edge.to_port
    }) {
        return Err(CompositionError::new(
            "duplicate_edge",
            format!(
                "edge {}.{} -> {}.{} is already present",
                edge.from, edge.from_port, edge.to, edge.to_port
            ),
        ));
    }
    composition.edges.push(edge);
    Ok(())
}

/// Removes a node, every data edge that touches it, and control-child
/// references to it. The root id is left unchanged when it was the deleted node.
pub fn remove_node(composition: &mut Composition, id: &str) -> Result<usize, CompositionError> {
    if !composition.nodes.iter().any(|node| node.id == id) {
        return Err(CompositionError::new(
            "missing_node",
            format!("node {id} is not in the graph"),
        ));
    }
    composition.nodes.retain(|node| node.id != id);
    let before = composition.edges.len();
    composition
        .edges
        .retain(|edge| edge.from != id && edge.to != id);
    detach_control(composition, id);
    Ok(before - composition.edges.len())
}

/// Removes one exact data edge.
pub fn remove_edge(
    composition: &mut Composition,
    from: &str,
    from_port: &str,
    to: &str,
    to_port: &str,
) -> Result<(), CompositionError> {
    let before = composition.edges.len();
    composition.edges.retain(|edge| {
        !(edge.from == from
            && edge.from_port == from_port
            && edge.to == to
            && edge.to_port == to_port)
    });
    if composition.edges.len() == before {
        return Err(CompositionError::new(
            "missing_edge",
            format!("edge {from}.{from_port} -> {to}.{to_port} is not present"),
        ));
    }
    Ok(())
}

/// Instance event query is not wired. Journal names are not an instance event log.
pub fn instance_event_query() -> Result<(), CompositionError> {
    Err(CompositionError::new(
        "instance_event_query_unwired",
        "instance event query is not wired; a journal name list is not an instance event log",
    ))
}

fn node_by_id<'a>(composition: &'a Composition, id: &str) -> Result<&'a Node, CompositionError> {
    composition
        .nodes
        .iter()
        .find(|node| node.id == id)
        .ok_or_else(|| {
            CompositionError::new("missing_node", format!("node {id} is not in the graph"))
        })
}

fn detach_control(composition: &mut Composition, id: &str) {
    for node in &mut composition.nodes {
        match &mut node.kind {
            NodeKind::Sequence { children } | NodeKind::Parallel { branches: children } => {
                children.retain(|child| child != id);
            }
            NodeKind::Branch { cases, .. } => {
                cases.retain(|case| case.child != id);
            }
            NodeKind::Retry { child }
            | NodeKind::Loop { body: child, .. }
            | NodeKind::BoundedWhile { body: child, .. } => {
                if child == id {
                    child.clear();
                }
            }
            NodeKind::Handle { child, handler, .. } => {
                if child == id {
                    child.clear();
                }
                if handler == id {
                    handler.clear();
                }
            }
            NodeKind::Input { .. }
            | NodeKind::Agent { .. }
            | NodeKind::Tool { .. }
            | NodeKind::Output { .. } => {}
        }
    }
}
