//! Structured component descriptions for a future editor.
//!
//! This is data, not a UI framework and not a fourteenth opcode. Every kind
//! names the frozen opcode it lowers to, or states that it is not an opcode.

/// What this crate is allowed to claim for one kind or capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportStatus {
    /// Tested on the existing reducer path, within the stated limit.
    Supported,
    /// The path runs, but a named frozen gap remains.
    Partial,
    /// The frozen reducer does not implement the stated budget or latch.
    Unreliable,
    /// Not implemented. A caller must not invent the missing result.
    Blocked,
}

impl SupportStatus {
    /// Stable token for an editor catalog.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Partial => "partial",
            Self::Unreliable => "unreliable",
            Self::Blocked => "blocked",
        }
    }
}

/// Port direction on a composition node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// A value this node produces.
    Out,
    /// A value this node consumes.
    In,
}

/// One port a future drag-and-drop editor can render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortDesc {
    /// Stable port name.
    pub name: &'static str,
    /// Whether the port produces or consumes a value.
    pub direction: Direction,
    /// `true` when validation rejects a missing connection.
    pub required: bool,
    /// Workflow value type this port carries. Not a new type system.
    pub value_type: &'static str,
}

/// One composable kind and the frozen opcode it must lower to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentDesc {
    /// Composition kind name.
    pub kind: &'static str,
    /// Editor-facing role. Not an opcode.
    pub role: &'static str,
    /// Frozen opcode this kind lowers to, or a non-opcode token.
    pub lowers_to: &'static str,
    /// Ports the kind exposes.
    pub ports: &'static [PortDesc],
    /// Support this crate claims. The limit text is the non-claim.
    pub support: SupportStatus,
    /// What this description does not claim.
    pub limit: &'static str,
}

const INPUT_PORTS: &[PortDesc] = &[PortDesc {
    name: "out",
    direction: Direction::Out,
    required: false,
    value_type: "string",
}];

const CALL_PORTS: &[PortDesc] = &[
    PortDesc {
        name: "in",
        direction: Direction::In,
        required: true,
        value_type: "string",
    },
    PortDesc {
        name: "context",
        direction: Direction::In,
        required: false,
        value_type: "string",
    },
    PortDesc {
        name: "out",
        direction: Direction::Out,
        required: false,
        value_type: "string",
    },
];

const TOOL_PORTS: &[PortDesc] = &[
    PortDesc {
        name: "in",
        direction: Direction::In,
        required: true,
        value_type: "string",
    },
    PortDesc {
        name: "code",
        direction: Direction::In,
        required: false,
        value_type: "int64",
    },
    PortDesc {
        name: "flag",
        direction: Direction::In,
        required: false,
        value_type: "bool",
    },
    PortDesc {
        name: "context",
        direction: Direction::In,
        required: false,
        value_type: "string",
    },
    PortDesc {
        name: "out",
        direction: Direction::Out,
        required: false,
        value_type: "string",
    },
    PortDesc {
        name: "flag",
        direction: Direction::Out,
        required: false,
        value_type: "bool",
    },
    PortDesc {
        name: "code",
        direction: Direction::Out,
        required: false,
        value_type: "int64",
    },
    PortDesc {
        name: "items",
        direction: Direction::Out,
        required: false,
        value_type: "list",
    },
];

const WHILE_PORTS: &[PortDesc] = &[
    PortDesc {
        name: "guard",
        direction: Direction::In,
        required: false,
        value_type: "bool",
    },
    PortDesc {
        name: "observation",
        direction: Direction::In,
        required: false,
        value_type: "string",
    },
    PortDesc {
        name: "count",
        direction: Direction::In,
        required: false,
        value_type: "int64",
    },
    PortDesc {
        name: "local",
        direction: Direction::In,
        required: false,
        value_type: "string",
    },
    PortDesc {
        name: "local",
        direction: Direction::Out,
        required: false,
        value_type: "string",
    },
    PortDesc {
        name: "out",
        direction: Direction::Out,
        required: false,
        value_type: "string",
    },
];

const LOOP_PORTS: &[PortDesc] = &[
    PortDesc {
        name: "source",
        direction: Direction::In,
        required: false,
        value_type: "list",
    },
    PortDesc {
        name: "local",
        direction: Direction::In,
        required: false,
        value_type: "string",
    },
    PortDesc {
        name: "item",
        direction: Direction::Out,
        required: false,
        value_type: "string",
    },
    PortDesc {
        name: "local",
        direction: Direction::Out,
        required: false,
        value_type: "string",
    },
];

const OUTPUT_PORTS: &[PortDesc] = &[PortDesc {
    name: "in",
    direction: Direction::In,
    required: true,
    value_type: "string",
}];

const BRANCH_PORTS: &[PortDesc] = &[PortDesc {
    name: "selector",
    direction: Direction::In,
    required: false,
    value_type: "int64",
}];

/// The closed composition catalog. Control kinds have no data ports: data
/// edges connect leaves, and control structure is the child list.
pub static CATALOG: &[ComponentDesc] = &[
    ComponentDesc {
        kind: "input",
        role: "workflow_input",
        lowers_to: "run_parameter",
        ports: INPUT_PORTS,
        support: SupportStatus::Supported,
        limit: "a run parameter is not an opcode and is not a memory store",
    },
    ComponentDesc {
        kind: "agent",
        role: "agent",
        lowers_to: "invoke",
        ports: CALL_PORTS,
        support: SupportStatus::Supported,
        limit: "agent is a component role on INVOKE, not an opcode or a production executor",
    },
    ComponentDesc {
        kind: "tool",
        role: "tool",
        lowers_to: "invoke",
        ports: TOOL_PORTS,
        support: SupportStatus::Supported,
        limit: "tool is a component role on INVOKE, not an opcode or a provider",
    },
    ComponentDesc {
        kind: "sequence",
        role: "sequence",
        lowers_to: "sequence",
        ports: &[],
        support: SupportStatus::Supported,
        limit: "child order is the semantic order and is never re-sorted",
    },
    ComponentDesc {
        kind: "branch",
        role: "branch",
        lowers_to: "select",
        ports: BRANCH_PORTS,
        support: SupportStatus::Supported,
        limit: "one SelectCaseChosen; a constant selector or an upstream int64 slot is evaluated by the reducer; the parent latches the chosen child's forward outcome after that child closes; unselected cases are not called; SELECT does not copy a failure pin",
    },
    ComponentDesc {
        kind: "retry",
        role: "retry",
        lowers_to: "retry",
        ports: &[],
        support: SupportStatus::Supported,
        limit: "occurrence count is 1+len(delays); the last failed occurrence's failure pin is copied so a direct HANDLE can match; not a production executor",
    },
    ComponentDesc {
        kind: "handle",
        role: "failure_handler",
        lowers_to: "handle",
        ports: &[],
        support: SupportStatus::Supported,
        limit: "matches one pinned failure schema; it is not a new failure ABI",
    },
    ComponentDesc {
        kind: "parallel",
        role: "parallel",
        lowers_to: "parallel",
        ports: &[],
        support: SupportStatus::Partial,
        limit: "control join only; value join stays blocked because the reducer does not apply output_bindings",
    },
    ComponentDesc {
        kind: "loop",
        role: "loop",
        lowers_to: "iterate",
        ports: LOOP_PORTS,
        support: SupportStatus::Supported,
        limit: "constant items or one upstream list slot; the reducer materializes the snapshot and carries one string local from the body output; item and local stay inside the body and are not a post-loop value join; not an unbounded while and not a memory store",
    },
    ComponentDesc {
        kind: "bounded_while",
        role: "loop",
        lowers_to: "iterate",
        ports: WHILE_PORTS,
        support: SupportStatus::Supported,
        limit: "IterateBody::While on the existing reducer; legacy guards remain carry token equality/negation; optional typed guard uses existing Constant/ValueSlot/Equals/Not/And/Or over local, bool guard, string observation, int64 count and closed literals; local stays inside the body; out is the iterate export of the final carry; max_iterations > 0; not a fourteenth opcode and not an unbounded while",
    },
    ComponentDesc {
        kind: "output",
        role: "workflow_output",
        lowers_to: "workflow_output",
        ports: OUTPUT_PORTS,
        support: SupportStatus::Supported,
        limit: "a WorkflowOutputDecl expression evaluated after the run; not an opcode and not a precomputed result",
    },
];

/// One capability the editor can show without treating it as an opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capability {
    /// Stable capability name.
    pub name: &'static str,
    /// Claim this crate is allowed to make.
    pub status: SupportStatus,
    /// Why the status is not a stronger claim.
    pub detail: &'static str,
}

/// Closed capability table. Not a second runtime and not a new opcode.
pub static CAPABILITIES: &[Capability] = &[
    Capability {
        name: "select_parent_terminal",
        status: SupportStatus::Supported,
        detail: "SELECT records one SelectCaseChosen and latches the parent after the chosen child closes",
    },
    Capability {
        name: "retry_budget",
        status: SupportStatus::Supported,
        detail: "a declared one-retry budget executes at most two business occurrences",
    },
    Capability {
        name: "parallel_value_join",
        status: SupportStatus::Blocked,
        detail: "control join of sibling terminals is supported; merged output values are not invented",
    },
    Capability {
        name: "checkpoint_tail_in_process",
        status: SupportStatus::Partial,
        detail: "an in-process store can reconstruct a scheduling cursor from committed turn projection digests; a digest cycle fails closed",
    },
    Capability {
        name: "checkpoint_tail_cross_process",
        status: SupportStatus::Blocked,
        detail: "this model has no durable storage backend, so a fresh process cannot restore a checkpoint",
    },
    Capability {
        name: "full_replay_tested_workflows",
        status: SupportStatus::Supported,
        detail: "full replay re-executes committed no-fact scheduling turns and does not dispatch commands",
    },
    Capability {
        name: "production_executor",
        status: SupportStatus::Blocked,
        detail: "the local handler and the reference reducer are not a production agent executor",
    },
];

/// One catalog row by kind.
#[must_use]
pub fn describe(kind: &str) -> Option<&'static ComponentDesc> {
    CATALOG.iter().find(|entry| entry.kind == kind)
}

/// Support claimed for one kind.
#[must_use]
pub fn support_of(kind: &str) -> Option<SupportStatus> {
    describe(kind).map(|entry| entry.support)
}

/// Stable catalog text for a future editor. Field order is fixed; no clock.
#[must_use]
pub fn catalog_document() -> String {
    let mut lines = Vec::new();
    lines.push("schema\tcomposition-catalog-v1".to_owned());
    for entry in CATALOG {
        let ports = entry
            .ports
            .iter()
            .map(|port| {
                format!(
                    "{}:{}:{}:{}",
                    port.name,
                    match port.direction {
                        Direction::In => "in",
                        Direction::Out => "out",
                    },
                    port.value_type,
                    if port.required {
                        "required"
                    } else {
                        "optional"
                    }
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        lines.push(format!(
            "kind\t{}\t{}\t{}\t{}\t{}\t{}",
            entry.kind,
            entry.role,
            entry.lowers_to,
            entry.support.as_str(),
            ports,
            entry.limit
        ));
    }
    for capability in CAPABILITIES {
        lines.push(format!(
            "capability\t{}\t{}\t{}",
            capability.name,
            capability.status.as_str(),
            capability.detail
        ));
    }
    lines.join("\n")
}

/// Non-claims this crate must not upgrade.
///
/// The fields are independent closed claims, not a state machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeLimits {
    /// `PlanCore::publishable` stays closed.
    pub publish_gate_open: bool,
    /// No production reducer is introduced here.
    pub production_reducer: bool,
    /// Parallel value join is not applied.
    pub value_join_applied: bool,
    /// Context is a value port, not a memory subsystem.
    pub memory_store: bool,
    /// Release readiness is unchanged.
    pub release_ready: bool,
    /// Second-failure retry exhaustion is not a claimed capability.
    pub retry_exhaustion_reliable: bool,
    /// SELECT parent terminal latch is not claimed.
    pub select_parent_terminal: bool,
    /// A fresh process cannot restore a checkpoint; persistence is blocked.
    pub checkpoint_tail_cross_process: bool,
}

/// The limits this crate is allowed to claim.
#[must_use]
pub const fn runtime_limits() -> RuntimeLimits {
    RuntimeLimits {
        publish_gate_open: false,
        production_reducer: false,
        value_join_applied: false,
        memory_store: false,
        release_ready: false,
        retry_exhaustion_reliable: true,
        select_parent_terminal: true,
        checkpoint_tail_cross_process: false,
    }
}
