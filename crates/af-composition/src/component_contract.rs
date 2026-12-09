//! Unified internal component contract (INTERNAL / NON-WIRE).
//!
//! Harness, agent and workflow documents all resolve a node kind through this
//! table before lowering. The table does not register a new behavior, opcode,
//! journal event or hash domain. Ports and opcodes come from the existing
//! catalog; admitted simulator behaviors are the ones
//! [`crate::document`] already parses.

use crate::catalog::{self, Direction, describe};
use crate::error::CompositionError;
use serde_json::{Value, json};

/// Which authoring layer a kind belongs to. Not an opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComponentClass {
    /// Typed data movement that is not an invocation.
    Data,
    /// Model or tool invocation. Lowers to INVOKE.
    Invocation,
    /// Prompt or context assembly over value ports.
    ContextPrompt,
    /// An existing control opcode.
    Control,
    /// A reusable module or harness reference.
    Reusable,
    /// Agent-level run configuration. Not a graph node and not an opcode.
    AgentConfig,
}

impl ComponentClass {
    /// Stable token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Invocation => "invocation",
            Self::ContextPrompt => "context_prompt",
            Self::Control => "control",
            Self::Reusable => "reusable",
            Self::AgentConfig => "agent_config",
        }
    }
}

/// One row of the unified contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContractRow {
    /// Authoring kind, including harness aliases.
    pub kind: &'static str,
    /// Layer.
    pub class: ComponentClass,
    /// Catalog kind whose ports apply, when the kind has ports.
    pub catalog_kind: Option<&'static str>,
    /// Frozen opcode or non-opcode token.
    pub lowers_to: &'static str,
    /// `agent` or `tool` when the kind is an invocation.
    pub role: Option<&'static str>,
    /// Simulator behaviors this kind may name. Empty for control kinds.
    pub behaviors: &'static [&'static str],
    /// What this row does not claim.
    pub limit: &'static str,
}

const MODEL_BEHAVIORS: &[&str] = &[
    "prefix",
    "echo",
    "react_model",
    "react_model_final",
    "prompt",
];
const TOOL_BEHAVIORS: &[&str] = &[
    "echo",
    "prefix",
    "join",
    "pair",
    "fail",
    "prompt",
    "context_window",
    "context_source",
    "context_select",
    "context_merge",
    "memory_read",
    "memory_propose",
    "condition",
    "condition_bool",
    "state_not",
    "interaction_request",
    "react_tool",
];
const PARSER_BEHAVIORS: &[&str] = &["react_parser"];
const CONTEXT_BEHAVIORS: &[&str] = &[
    "join",
    "pair",
    "context_window",
    "prefix",
    "context_source",
    "context_select",
    "context_merge",
    "memory_read",
    "memory_propose",
    "interaction_request",
];

/// Closed contract. Aliases (`model`, `select`, `foreach`, `decision`) lower
/// to the same catalog kind as the composition node they name.
pub static CONTRACTS: &[ContractRow] = &[
    ContractRow {
        kind: "input",
        class: ComponentClass::Data,
        catalog_kind: Some("input"),
        lowers_to: "run_parameter",
        role: None,
        behaviors: &[],
        limit: "a run parameter is not an opcode and is not a memory store",
    },
    ContractRow {
        kind: "output",
        class: ComponentClass::Data,
        catalog_kind: Some("output"),
        lowers_to: "workflow_output",
        role: None,
        behaviors: &[],
        limit: "a workflow output is evaluated after the run; it is not an opcode",
    },
    ContractRow {
        kind: "model",
        class: ComponentClass::Invocation,
        catalog_kind: Some("agent"),
        lowers_to: "invoke",
        role: Some("agent"),
        behaviors: MODEL_BEHAVIORS,
        limit: "local deterministic simulator or a sealed adapter profile; not a provider",
    },
    ContractRow {
        kind: "agent",
        class: ComponentClass::Invocation,
        catalog_kind: Some("agent"),
        lowers_to: "invoke",
        role: Some("agent"),
        behaviors: MODEL_BEHAVIORS,
        limit: "agent is a component role on INVOKE, not an opcode",
    },
    ContractRow {
        kind: "tool",
        class: ComponentClass::Invocation,
        catalog_kind: Some("tool"),
        lowers_to: "invoke",
        role: Some("tool"),
        behaviors: TOOL_BEHAVIORS,
        limit: "tool is a component role on INVOKE, not a provider",
    },
    ContractRow {
        kind: "parser",
        class: ComponentClass::Invocation,
        catalog_kind: Some("tool"),
        lowers_to: "invoke",
        role: Some("tool"),
        behaviors: PARSER_BEHAVIORS,
        limit: "publishes the int64 code port; a JSON string is not a record",
    },
    ContractRow {
        kind: "prompt",
        class: ComponentClass::ContextPrompt,
        catalog_kind: Some("tool"),
        lowers_to: "invoke",
        role: Some("tool"),
        behaviors: &["prompt", "prompt_template"],
        limit: "prompt substitutes {in}/{context}; prompt_template binds declared typed parameters and does not execute them",
    },
    ContractRow {
        kind: "context",
        class: ComponentClass::ContextPrompt,
        catalog_kind: Some("tool"),
        lowers_to: "invoke",
        role: Some("tool"),
        behaviors: CONTEXT_BEHAVIORS,
        limit: "context is a value port, not a memory store",
    },
    ContractRow {
        kind: "sequence",
        class: ComponentClass::Control,
        catalog_kind: Some("sequence"),
        lowers_to: "sequence",
        role: None,
        behaviors: &[],
        limit: "child order is execution order and is never re-sorted",
    },
    ContractRow {
        kind: "branch",
        class: ComponentClass::Control,
        catalog_kind: Some("branch"),
        lowers_to: "select",
        role: None,
        behaviors: &[],
        limit: "reducer-evaluated SELECT; unselected cases are not called",
    },
    ContractRow {
        kind: "select",
        class: ComponentClass::Control,
        catalog_kind: Some("branch"),
        lowers_to: "select",
        role: None,
        behaviors: &[],
        limit: "alias of branch; not a new opcode",
    },
    ContractRow {
        kind: "decision",
        class: ComponentClass::Control,
        catalog_kind: Some("branch"),
        lowers_to: "select",
        role: None,
        behaviors: &[],
        limit: "alias of branch; not a new opcode",
    },
    ContractRow {
        kind: "retry",
        class: ComponentClass::Control,
        catalog_kind: Some("retry"),
        lowers_to: "retry",
        role: None,
        behaviors: &[],
        limit: "one immediate retry; not a production executor",
    },
    ContractRow {
        kind: "handle",
        class: ComponentClass::Control,
        catalog_kind: Some("handle"),
        lowers_to: "handle",
        role: None,
        behaviors: &[],
        limit: "matches one pinned failure schema; not a new failure ABI",
    },
    ContractRow {
        kind: "loop",
        class: ComponentClass::Control,
        catalog_kind: Some("loop"),
        lowers_to: "iterate",
        role: None,
        behaviors: &[],
        limit: "FOREACH over constant items or one upstream list; not an unbounded while",
    },
    ContractRow {
        kind: "foreach",
        class: ComponentClass::Control,
        catalog_kind: Some("loop"),
        lowers_to: "iterate",
        role: None,
        behaviors: &[],
        limit: "alias of loop; not a new opcode",
    },
    ContractRow {
        kind: "bounded_while",
        class: ComponentClass::Control,
        catalog_kind: Some("bounded_while"),
        lowers_to: "iterate",
        role: None,
        behaviors: &[],
        limit: "ITERATE_BOUNDED_WHILE; legacy guard reads carry; optional stop_token is Not(Equals) on that slot; optional typed guard uses the existing closed expression set over explicitly bound typed ports; not compile-time unrolling and not a fourteenth opcode",
    },
    ContractRow {
        kind: "parallel",
        class: ComponentClass::Control,
        catalog_kind: Some("parallel"),
        lowers_to: "parallel",
        role: None,
        behaviors: &[],
        limit: "control join only; value join stays blocked",
    },
    ContractRow {
        kind: "module",
        class: ComponentClass::Reusable,
        catalog_kind: None,
        lowers_to: "module_expansion",
        role: None,
        behaviors: &[],
        limit: "expands through the existing module library; not a new opcode",
    },
    ContractRow {
        kind: "harness",
        class: ComponentClass::Reusable,
        catalog_kind: None,
        lowers_to: "authoring_reference",
        role: None,
        behaviors: &[],
        limit: "a harness reference is an asset pin, not an opcode and not a runtime",
    },
    ContractRow {
        kind: "agent_config",
        class: ComponentClass::AgentConfig,
        catalog_kind: None,
        lowers_to: "run_configuration",
        role: None,
        behaviors: &[],
        limit: "agent run configuration is not a graph node and not a runtime store",
    },
];

/// Resolves one authoring kind.
///
/// # Errors
/// [`CompositionError`] `harness_ir_rejected` when the kind is not in the
/// contract, including `while`.
pub fn contract_for(kind: &str) -> Result<&'static ContractRow, CompositionError> {
    if kind == "while" || kind == "dynamic_while" {
        return Err(CompositionError::new(
            "dynamic_while_unsupported",
            "a dynamic while is not in the frozen opcode set; use foreach (ITERATE) or compile-time bounded unrolling of a declared body",
        ));
    }
    CONTRACTS
        .iter()
        .find(|row| row.kind == kind)
        .ok_or_else(|| {
            CompositionError::new(
                "harness_ir_rejected",
                format!("kind {kind} cannot be expressed on the existing composition IR"),
            )
        })
}

/// Whether a simulator behavior is admitted for this kind.
///
/// # Errors
/// [`CompositionError`] `component_behavior_rejected` for an unknown behavior.
pub fn admit_behavior(row: &ContractRow, behavior: &str) -> Result<(), CompositionError> {
    if row.behaviors.is_empty() {
        return Err(CompositionError::new(
            "component_behavior_rejected",
            format!("kind {} does not take a simulator behavior", row.kind),
        ));
    }
    if row.behaviors.contains(&behavior) {
        Ok(())
    } else {
        Err(CompositionError::new(
            "component_behavior_rejected",
            format!(
                "behavior {behavior} is not admitted for {}; refusing to invent one",
                row.kind
            ),
        ))
    }
}

/// Port value type from the existing catalog, if the port exists.
#[must_use]
pub fn port_value_type(kind: &str, port: &str, outbound: bool) -> Option<&'static str> {
    let row = contract_for(kind).ok()?;
    let catalog_kind = row.catalog_kind?;
    let described = describe(catalog_kind)?;
    let direction = if outbound {
        Direction::Out
    } else {
        Direction::In
    };
    described
        .ports
        .iter()
        .find(|entry| entry.name == port && entry.direction == direction)
        .map(|entry| entry.value_type)
}

/// Stable JSON catalog for the editor and session API.
#[must_use]
pub fn unified_catalog_json() -> Value {
    json!({
        "format": "agentflow.component-contract.experimental",
        "classes": [
            ComponentClass::Data.as_str(),
            ComponentClass::Invocation.as_str(),
            ComponentClass::ContextPrompt.as_str(),
            ComponentClass::Control.as_str(),
            ComponentClass::Reusable.as_str(),
            ComponentClass::AgentConfig.as_str(),
        ],
        "rows": CONTRACTS.iter().map(|row| {
            let ports = row.catalog_kind.and_then(describe).map(|entry| {
                entry.ports.iter().map(|port| json!({
                    "name": port.name,
                    "direction": match port.direction {
                        Direction::In => "in",
                        Direction::Out => "out",
                    },
                    "value_type": port.value_type,
                    "required": port.required,
                })).collect::<Vec<_>>()
            }).unwrap_or_default();
            json!({
                "kind": row.kind,
                "class": row.class.as_str(),
                "lowers_to": row.lowers_to,
                "role": row.role,
                "behaviors": row.behaviors,
                "ports": ports,
                "limit": row.limit,
                "support": row.catalog_kind.and_then(catalog::support_of).map(catalog::SupportStatus::as_str),
            })
        }).collect::<Vec<_>>(),
        "refused": ["while", "dynamic_while", "parallel_value_join", "native_record"],
    })
}
