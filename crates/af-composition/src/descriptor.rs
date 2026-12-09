//! Component descriptors: the assemblable identity of one local simulator.
//!
//! A descriptor binds the experimental component declaration (identity,
//! exact version and assembly pin, implementation behavior, role, failure
//! pin and tool catalog) to the composition catalog's frozen port and opcode
//! description. It is read-only evidence for the editor and the session API;
//! it introduces no component-contract digest and no production identity.

use crate::catalog::{CATALOG, Direction, describe};
use crate::document::{SimulatedComponent, WorkflowDocument};
use crate::error::CompositionError;
use crate::model::NodeKind;
use serde_json::{Value, json};

/// The composition kind one component is bound to, found by scanning the
/// document's nodes. A component may be reused by several nodes of the same
/// role; the first matching node determines the catalog description.
fn kind_for(document: &WorkflowDocument, component: &str) -> Option<&'static str> {
    document.composition.nodes.iter().find_map(|node| {
        let bound = match &node.kind {
            NodeKind::Agent { component: name } | NodeKind::Tool { component: name } => {
                Some(name.as_str())
            }
            _ => None,
        };
        bound
            .filter(|name| *name == component)
            .map(|_| match &node.kind {
                NodeKind::Agent { .. } => "agent",
                NodeKind::Tool { .. } => "tool",
                _ => unreachable!("filtered to agent/tool"),
            })
    })
}

/// Builds the descriptor of one registered component.
///
/// # Errors
/// [`CompositionError`] when the component is not registered in the document.
pub fn component_descriptor(
    document: &WorkflowDocument,
    name: &str,
) -> Result<Value, CompositionError> {
    let component = document.components.get(name).ok_or_else(|| {
        CompositionError::new(
            "component_unknown",
            format!("component {name} is not registered in the document"),
        )
    })?;
    Ok(descriptor_json(document, component))
}

/// Builds descriptors for every registered component, in name order.
#[must_use]
pub fn component_descriptors(document: &WorkflowDocument) -> Vec<Value> {
    document
        .components
        .values()
        .map(|component| descriptor_json(document, component))
        .collect()
}

fn descriptor_json(document: &WorkflowDocument, component: &SimulatedComponent) -> Value {
    let kind = kind_for(document, &component.name);
    let catalog = kind.and_then(describe);
    let ports = catalog.map_or(Vec::new(), |entry| {
        entry
            .ports
            .iter()
            .map(|port| {
                json!({
                    "name": port.name,
                    "direction": match port.direction {
                        Direction::In => "in",
                        Direction::Out => "out",
                    },
                    "value_type": port.value_type,
                    "required": port.required,
                })
            })
            .collect::<Vec<_>>()
    });
    json!({
        "identity": {
            "name": component.name,
            "version": component.version,
        },
        "assembly_pin": component.assembly_pin,
        "implementation": {
            "binding": "local_simulator",
            "behavior": component.behavior,
            "support": component.support,
        },
        "role": component.role,
        "kind": kind,
        "lowers_to": catalog.map_or("not_bound", |entry| entry.lowers_to),
        "ports": ports,
        "failure_pin": component.failure,
        "resources": {
            "tool_catalog": component.tool_catalog,
        },
        "capability": "simulated_local_invocation",
        "non_claims": [
            "not a component-contract digest",
            "not a provider or production implementation",
        ],
    })
}

/// The closed catalog of composition kinds as JSON rows for the editor.
#[must_use]
pub fn catalog_descriptor() -> Vec<Value> {
    CATALOG
        .iter()
        .map(|entry| {
            json!({
                "kind": entry.kind,
                "role": entry.role,
                "lowers_to": entry.lowers_to,
                "support": entry.support.as_str(),
                "limit": entry.limit,
                "ports": entry.ports.iter().map(|port| json!({
                    "name": port.name,
                    "direction": match port.direction {
                        Direction::In => "in",
                        Direction::Out => "out",
                    },
                    "value_type": port.value_type,
                    "required": port.required,
                })).collect::<Vec<_>>(),
            })
        })
        .collect()
}
