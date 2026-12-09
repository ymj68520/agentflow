//! Lower a validated composition onto Canonical Semantic IR.
//!
//! The output uses only the frozen 13 opcodes. No authoring opcode, no new
//! digest domain and no plan wire schema is introduced.

use crate::error::CompositionError;
use crate::model::{Composition, FailurePin, Node, NodeKind, ValidatedComposition};
use af_ir::{
    BranchOrdinal, ComputationBody, ComputationDef, ComputationId, ContractRefEntry, ContractRefId,
    ContractRefKind, FailureMatch, ForeachBody, HandleBody, HandleClause, HandleMatch,
    InputBinding, IterateBody, LoopCarryBinding, ParallelBody, ParallelBranch, ParallelMode,
    PortNo, RetryBody, RunParameterDecl, SelectBody, SelectCase, SemanticIrDocument, SequenceBody,
    WhileBody, WorkflowOutputDecl, model::ComputationOutputBinding,
};
use af_semantic::{
    DigestRefValue, ExpressionBody, ExpressionDef, ExpressionId, PrimitiveConstant,
    SemanticPrimitiveType, SemanticTypeId, SemanticTypeNode, SemanticTypeNodeBody, TypeSchemaRef,
    ValueSlot, ValueSlotId,
};
use std::collections::{BTreeMap, BTreeSet};

/// One lowered invoke and the ports the worker must resolve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvokeSite {
    /// Composition node id.
    pub node_id: String,
    /// Handler component name.
    pub component: String,
    /// `agent` or `tool`.
    pub role: &'static str,
    /// Input port name to value-slot id, in port order.
    pub inputs: Vec<(String, u32)>,
    /// String projections applied when the handler reads a port. Not an IR
    /// expression and not a new value type.
    pub projections: BTreeMap<String, crate::structured::StringProjection>,
    /// Output value-slot id.
    pub output_slot: u32,
    /// `string`, `int64`, `bool`, or `list`. The reducer binds this type; the adapter does not choose a branch.
    pub output_type: &'static str,
}

/// One verified Skill reference's tightening scope. Instance paths distinguish
/// repeated and nested references; every flattened node in the reference body,
/// including nested occurrences, carries the scope into the preparation gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillConstraintScope {
    /// Outer-to-inner module instance path identifying this Skill occurrence.
    pub instance_path: Vec<String>,
    /// Exact Skill id and version.
    pub skill: String,
    /// Verified full contract digest.
    pub contract_digest: String,
    /// Maximum distinct committed reducer turns for each computation
    /// occurrence in this scope, not an aggregate across independent invokes.
    pub max_turns: Option<u32>,
    /// Maximum model calls across all committed occurrences in this scope.
    pub max_model_calls: Option<u32>,
    /// Maximum tool calls across all committed occurrences in this scope.
    pub max_tool_calls: Option<u32>,
    /// Declared effect ceiling: none, read or write.
    pub effects: Option<String>,
    /// Flattened invoke and control nodes belonging to this occurrence.
    pub node_ids: BTreeSet<String>,
}

/// A composition lowered to a checkable Semantic IR document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweredWorkflow {
    /// Canonical IR document. Not a published plan.
    pub document: SemanticIrDocument,
    /// Invoke sites keyed by computation id.
    pub invokes: BTreeMap<u32, InvokeSite>,
    /// Input name to run-parameter slot.
    pub input_slots: BTreeMap<String, u32>,
    /// Encoded defaults keyed by the same name as `input_slots`.
    pub input_defaults: BTreeMap<String, String>,
    /// Node id to output slot for leaves and loop bodies.
    pub output_slots: BTreeMap<String, u32>,
    /// Computation id to authoring node id. Used to join existing journal facts.
    pub computation_nodes: BTreeMap<u32, String>,
    /// Experimental per-node invocation restrictions joined into admission.
    /// They are not Semantic IR values or a formal plan wire field.
    pub invocation_policies: BTreeMap<String, crate::invocation::InvocationPolicy>,
    /// Verified per-Skill-reference constraints used by the existing worker
    /// preparation gate. This is authoring metadata beside the formal IR.
    pub skill_constraints: Vec<SkillConstraintScope>,
}

impl LoweredWorkflow {
    /// Lowers a validated composition.
    ///
    /// # Errors
    /// [`CompositionError`] when a data edge has no legal producer slot.
    pub fn lower(validated: &ValidatedComposition) -> Result<Self, CompositionError> {
        lower(validated.composition())
    }

    /// Attaches verified Skill constraints to their exact expansion paths.
    /// No global minimum is taken across Skills: each reference and each
    /// nested parent scope keeps its own accounting domain.
    pub fn attach_skill_constraints(
        &mut self,
        skills: &[crate::skill::SkillDefinition],
        provenance: Option<&crate::module::ExpansionProvenance>,
    ) -> Result<(), CompositionError> {
        self.skill_constraints.clear();
        let Some(provenance) = provenance else {
            return Ok(());
        };
        for instance in &provenance.instances {
            let Some(contract_digest) = &instance.skill_digest else {
                continue;
            };
            let skill = skills
                .iter()
                .find(|skill| {
                    skill.module.id == instance.module
                        && skill.module.version == instance.version
                        && skill.digest_hex() == *contract_digest
                })
                .ok_or_else(|| {
                    CompositionError::new(
                        "skill_constraint_scope_rejected",
                        format!(
                            "Skill occurrence {} has no verified full contract",
                            instance.path.join("/")
                        ),
                    )
                })?;
            let node_ids = provenance
                .origins
                .iter()
                .filter(|origin| origin.instance_path.starts_with(&instance.path))
                .map(|origin| origin.flattened_node.clone())
                .collect();
            self.skill_constraints.push(SkillConstraintScope {
                instance_path: instance.path.clone(),
                skill: skill.ref_token(),
                contract_digest: contract_digest.clone(),
                max_turns: skill.constraints.max_turns,
                max_model_calls: skill.constraints.max_model_calls,
                max_tool_calls: skill.constraints.max_tool_calls,
                effects: skill.constraints.effects.clone(),
                node_ids,
            });
        }
        if !self.skill_constraints.is_empty() {
            for computation in &self.document.computations {
                if !self.computation_nodes.contains_key(&computation.id.raw()) {
                    return Err(CompositionError::new(
                        "skill_turn_scope_unmapped",
                        format!(
                            "computation {} has no flattened node mapping for constrained Skill accounting",
                            computation.id.raw()
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Attaches authoring string projections onto the invoke sites that read
    /// those ports. A projection that names a missing node or an unbound port
    /// is refused. This does not add an expression, a value type, or a hash
    /// domain.
    ///
    /// # Errors
    /// [`CompositionError`] when a projection has no invoke target or port.
    pub fn attach_projections(
        &mut self,
        rows: &[crate::structured::DataProjection],
    ) -> Result<(), CompositionError> {
        for row in rows {
            let mut found = false;
            for site in self.invokes.values_mut() {
                if site.node_id != row.to {
                    continue;
                }
                if !site.inputs.iter().any(|(port, _)| port == &row.to_port) {
                    return Err(CompositionError::new(
                        "projection_port_unbound",
                        format!("projection {}.{} is not a bound input", row.to, row.to_port),
                    ));
                }
                site.projections
                    .insert(row.to_port.clone(), row.projection.clone());
                found = true;
            }
            if !found {
                return Err(CompositionError::new(
                    "projection_target_missing",
                    format!("projection target {} is not an invoke", row.to),
                ));
            }
        }
        Ok(())
    }

    /// Replaces each RETRY delay schedule with one positive duration.
    ///
    /// Authoring lowers a zero delay, which retries in the same turn. A
    /// reference run can arm a backoff so the reducer waits for `TimerFired`
    /// instead. This does not add an opcode or a wire field.
    pub fn arm_retry_backoff(&mut self, microseconds: i64) -> bool {
        self.set_retry_delays(&[microseconds])
    }

    /// Replaces each RETRY delay schedule. Order is the budget order.
    ///
    /// `1 + delays.len()` is the occurrence budget. This does not add an
    /// opcode or a wire field.
    pub fn set_retry_delays(&mut self, microseconds: &[i64]) -> bool {
        let mut armed = false;
        for computation in &mut self.document.computations {
            if let ComputationBody::Retry(body) = &mut computation.body {
                body.delays = microseconds
                    .iter()
                    .copied()
                    .map(af_core::Duration::new)
                    .collect();
                armed = true;
            }
        }
        armed
    }
}

struct Ids {
    computation: u32,
    slot: u32,
    expression: u32,
    contract: u32,
}

impl Ids {
    fn computation(&mut self) -> ComputationId {
        self.computation += 1;
        ComputationId::from_raw(self.computation)
    }

    fn slot(&mut self) -> ValueSlotId {
        self.slot += 1;
        ValueSlotId::from_raw(self.slot)
    }

    fn expression(&mut self, body: ExpressionBody, result: SemanticTypeId) -> ExpressionDef {
        self.expression += 1;
        ExpressionDef {
            id: ExpressionId::from_raw(self.expression),
            result_type_id: result,
            body,
        }
    }
}

fn lower(composition: &Composition) -> Result<LoweredWorkflow, CompositionError> {
    let nodes = composition
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect::<BTreeMap<_, _>>();
    let mut ids = Ids {
        computation: 0,
        slot: 0,
        expression: 0,
        contract: 0,
    };
    let string_type = SemanticTypeId::from_raw(1);
    let int_type = SemanticTypeId::from_raw(2);
    let list_type = SemanticTypeId::from_raw(3);
    let mut input_slots = BTreeMap::new();
    let mut input_defaults = BTreeMap::new();
    let mut run_parameters = Vec::new();
    let mut input_names = composition
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            NodeKind::Input { name, .. } => Some((node.id.as_str(), name.as_str())),
            _ => None,
        })
        .collect::<Vec<_>>();
    input_names.sort_by_key(|entry| entry.0);
    let mut bool_used = composition
        .nodes
        .iter()
        .any(|node| matches!(node.kind, NodeKind::BoundedWhile { .. }))
        || composition
            .edges
            .iter()
            .any(|edge| edge.from_port == "flag");
    for (index, (node_id, name)) in input_names.iter().enumerate() {
        let slot = ids.slot();
        input_slots.insert((*node_id).to_owned(), slot.raw());
        let declared = composition
            .nodes
            .iter()
            .find(|node| node.id == *node_id)
            .and_then(|node| match &node.kind {
                NodeKind::Input { value_type, .. } => Some(value_type.as_str()),
                _ => None,
            })
            .unwrap_or("string");
        let type_id = match declared {
            "int64" => int_type,
            "bool" => {
                bool_used = true;
                SemanticTypeId::from_raw(4)
            }
            "string" | "" => string_type,
            _ => {
                return Err(CompositionError::new(
                    "unsupported_input_type",
                    format!("input {name} type {declared} is not string, int64, or bool"),
                ));
            }
        };
        if let NodeKind::Input {
            default_value: Some(default_value),
            ..
        } = &composition
            .nodes
            .iter()
            .find(|node| node.id == *node_id)
            .expect("input node")
            .kind
        {
            input_defaults.insert((*node_id).to_owned(), default_value.clone());
        }
        run_parameters.push(RunParameterDecl {
            id: af_ir::RunParameterId::from_raw(u32::try_from(index).unwrap_or(u32::MAX) + 1),
            name: (*name).to_owned(),
            type_id,
            value_slot: slot,
        });
    }
    let mut contracts = BTreeMap::new();
    for node in &composition.nodes {
        if let Some(component) = component_name(&node.kind) {
            if !contracts.contains_key(component) {
                ids.contract += 1;
                contracts.insert(
                    component.to_owned(),
                    ContractRefEntry {
                        id: ContractRefId::from_raw(ids.contract),
                        kind: ContractRefKind::Component,
                        digest: DigestRefValue {
                            algorithm: "sha256".to_owned(),
                            domain: "component-contract".to_owned(),
                            hex: format!("{:064x}", ids.contract),
                        },
                    },
                );
            }
        }
    }
    let mut computations = Vec::new();
    let mut expressions = Vec::new();
    let mut values = Vec::new();
    let mut invokes = BTreeMap::new();
    let mut output_slots = BTreeMap::new();
    let mut node_ids = BTreeMap::new();
    for parameter in &run_parameters {
        values.push(ValueSlot {
            id: parameter.value_slot,
            type_id: parameter.type_id,
        });
    }
    let root = lower_node(
        &composition.root,
        &nodes,
        composition,
        &contracts,
        &input_slots,
        &mut ids,
        string_type,
        int_type,
        list_type,
        &mut computations,
        &mut expressions,
        &mut values,
        &mut invokes,
        &mut output_slots,
        &mut node_ids,
    )?;
    let mut contract_table = contracts.into_values().collect::<Vec<_>>();
    contract_table.sort_by_key(|entry| entry.id.raw());
    let workflow_outputs = workflow_outputs(
        composition,
        &output_slots,
        &mut expressions,
        &mut ids,
        string_type,
    )?;
    let mut types = vec![
        SemanticTypeNode {
            id: string_type,
            body: SemanticTypeNodeBody::Primitive(SemanticPrimitiveType::String),
        },
        SemanticTypeNode {
            id: int_type,
            body: SemanticTypeNodeBody::Primitive(SemanticPrimitiveType::Int64),
        },
        SemanticTypeNode {
            id: list_type,
            body: SemanticTypeNodeBody::List(string_type),
        },
    ];
    if bool_used {
        types.push(SemanticTypeNode {
            id: SemanticTypeId::from_raw(4),
            body: SemanticTypeNodeBody::Primitive(SemanticPrimitiveType::Bool),
        });
    }
    Ok(LoweredWorkflow {
        document: SemanticIrDocument {
            semantic_refs: Vec::new(),
            types,
            values,
            expressions,
            resources: Vec::new(),
            contracts: contract_table,
            run_parameters,
            workflow_outputs,
            computations,
            root,
        },
        invokes,
        input_slots,
        input_defaults,
        output_slots,
        computation_nodes: node_ids
            .into_iter()
            .map(|(node, id)| (id.raw(), node))
            .collect(),
        invocation_policies: BTreeMap::new(),
        skill_constraints: Vec::new(),
    })
}

fn workflow_outputs(
    composition: &Composition,
    output_slots: &BTreeMap<String, u32>,
    expressions: &mut Vec<ExpressionDef>,
    ids: &mut Ids,
    string_type: SemanticTypeId,
) -> Result<Vec<WorkflowOutputDecl>, CompositionError> {
    let mut declared = Vec::new();
    let mut nodes = composition.nodes.clone();
    nodes.sort_by(|left, right| left.id.cmp(&right.id));
    for node in nodes {
        let NodeKind::Output { name } = node.kind else {
            continue;
        };
        let Some((_, producer, producer_port)) = connected_inputs(&node.id, composition)
            .into_iter()
            .find(|entry| entry.0 == "in")
        else {
            return Err(CompositionError::new(
                "output_unwired",
                format!("workflow output {name} has no producer"),
            ));
        };
        let slot = producer_slot(&producer, &producer_port, &BTreeMap::new(), output_slots)?;
        let expression = ids.expression(
            ExpressionBody::ValueSlot(ValueSlotId::from_raw(slot)),
            string_type,
        );
        declared.push(WorkflowOutputDecl {
            name,
            expression: expression.id,
        });
        expressions.push(expression);
    }
    declared.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(declared)
}

fn component_name(kind: &NodeKind) -> Option<&str> {
    match kind {
        NodeKind::Agent { component } | NodeKind::Tool { component } => Some(component.as_str()),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn lower_node(
    id: &str,
    nodes: &BTreeMap<&str, &Node>,
    composition: &Composition,
    contracts: &BTreeMap<String, ContractRefEntry>,
    input_slots: &BTreeMap<String, u32>,
    ids: &mut Ids,
    string_type: SemanticTypeId,
    int_type: SemanticTypeId,
    list_type: SemanticTypeId,
    computations: &mut Vec<ComputationDef>,
    expressions: &mut Vec<ExpressionDef>,
    values: &mut Vec<ValueSlot>,
    invokes: &mut BTreeMap<u32, InvokeSite>,
    output_slots: &mut BTreeMap<String, u32>,
    node_ids: &mut BTreeMap<String, ComputationId>,
) -> Result<ComputationId, CompositionError> {
    if let Some(existing) = node_ids.get(id) {
        return Ok(*existing);
    }
    let node = nodes.get(id).ok_or_else(|| {
        CompositionError::new(
            "missing_node",
            format!("node {id} disappeared after validation"),
        )
    })?;
    let computation = ids.computation();
    node_ids.insert(id.to_owned(), computation);
    let (body, outputs) = match &node.kind {
        NodeKind::Input { .. } | NodeKind::Output { .. } => {
            return Err(CompositionError::new(
                "input_in_control",
                format!("{id} cannot be lowered as a computation"),
            ));
        }
        NodeKind::Agent { component } | NodeKind::Tool { component } => lower_invoke(
            id,
            node,
            component,
            contracts,
            input_slots,
            composition,
            ids,
            string_type,
            int_type,
            list_type,
            expressions,
            values,
            invokes,
            output_slots,
        )?,
        NodeKind::Sequence { children } => {
            let mut lowered = Vec::new();
            for child in children {
                lowered.push(lower_node(
                    child,
                    nodes,
                    composition,
                    contracts,
                    input_slots,
                    ids,
                    string_type,
                    int_type,
                    list_type,
                    computations,
                    expressions,
                    values,
                    invokes,
                    output_slots,
                    node_ids,
                )?);
            }
            let outputs = lowered
                .last()
                .map(|child| mirror_outputs(*child, computations, values, ids))
                .unwrap_or_default();
            (
                ComputationBody::Sequence(SequenceBody { children: lowered }),
                outputs,
            )
        }
        NodeKind::Branch { selector, cases } => {
            let selector_body = match connected_inputs(id, composition)
                .into_iter()
                .find(|entry| entry.0 == "selector")
            {
                Some((_, producer, producer_port)) => {
                    let slot = producer_slot(&producer, &producer_port, input_slots, output_slots)?;
                    ExpressionBody::ValueSlot(ValueSlotId::from_raw(slot))
                }
                None => ExpressionBody::Constant(PrimitiveConstant::Int64(*selector)),
            };
            let selector_expr = ids.expression(selector_body, int_type);
            let selector_id = selector_expr.id;
            expressions.push(selector_expr);
            let mut lowered = Vec::new();
            for case in cases {
                lowered.push(SelectCase {
                    ordinal: BranchOrdinal::from_raw(case.ordinal),
                    child: lower_node(
                        &case.child,
                        nodes,
                        composition,
                        contracts,
                        input_slots,
                        ids,
                        string_type,
                        int_type,
                        list_type,
                        computations,
                        expressions,
                        values,
                        invokes,
                        output_slots,
                        node_ids,
                    )?,
                });
            }
            let outputs = mirror_common(
                &lowered.iter().map(|case| case.child).collect::<Vec<_>>(),
                computations,
                values,
                ids,
            )?;
            (
                ComputationBody::Select(SelectBody {
                    selector: selector_id,
                    cases: lowered,
                }),
                outputs,
            )
        }
        NodeKind::Retry { child } => {
            let child_id = lower_node(
                child,
                nodes,
                composition,
                contracts,
                input_slots,
                ids,
                string_type,
                int_type,
                list_type,
                computations,
                expressions,
                values,
                invokes,
                output_slots,
                node_ids,
            )?;
            (
                ComputationBody::Retry(RetryBody {
                    child: child_id,
                    delays: vec![af_core::Duration::new(0)],
                }),
                mirror_outputs(child_id, computations, values, ids),
            )
        }
        NodeKind::Handle {
            child,
            failure,
            handler,
        } => {
            let child_id = lower_node(
                child,
                nodes,
                composition,
                contracts,
                input_slots,
                ids,
                string_type,
                int_type,
                list_type,
                computations,
                expressions,
                values,
                invokes,
                output_slots,
                node_ids,
            )?;
            let handler_id = lower_node(
                handler,
                nodes,
                composition,
                contracts,
                input_slots,
                ids,
                string_type,
                int_type,
                list_type,
                computations,
                expressions,
                values,
                invokes,
                output_slots,
                node_ids,
            )?;
            (
                ComputationBody::Handle(HandleBody {
                    child: child_id,
                    clauses: vec![HandleClause {
                        ordinal: af_ir::HandlerOrdinal::from_raw(1),
                        matcher: HandleMatch::Failure(FailureMatch {
                            failure_type: schema_ref(failure),
                        }),
                        handler: handler_id,
                    }],
                }),
                mirror_outputs(child_id, computations, values, ids),
            )
        }
        NodeKind::Parallel { branches } => {
            let mut lowered = Vec::new();
            for (index, branch) in branches.iter().enumerate() {
                lowered.push(ParallelBranch {
                    ordinal: BranchOrdinal::from_raw(u32::try_from(index).unwrap_or(u32::MAX) + 1),
                    child: lower_node(
                        branch,
                        nodes,
                        composition,
                        contracts,
                        input_slots,
                        ids,
                        string_type,
                        int_type,
                        list_type,
                        computations,
                        expressions,
                        values,
                        invokes,
                        output_slots,
                        node_ids,
                    )?,
                });
            }
            (
                ComputationBody::Parallel(ParallelBody {
                    mode: ParallelMode::All,
                    branches: lowered,
                    max_inflight: Some(u32::try_from(branches.len()).unwrap_or(u32::MAX)),
                    output_bindings: Vec::new(),
                }),
                Vec::new(),
            )
        }
        NodeKind::BoundedWhile {
            body,
            max_iterations,
            initial_carry,
            continue_token,
            stop_token,
            guard,
            carry_type,
        } => lower_while(
            id,
            body,
            *max_iterations,
            initial_carry,
            continue_token,
            stop_token.as_deref(),
            guard.as_ref(),
            carry_type.as_deref(),
            nodes,
            composition,
            contracts,
            input_slots,
            ids,
            string_type,
            int_type,
            list_type,
            computations,
            expressions,
            values,
            invokes,
            output_slots,
            node_ids,
        )?,
        NodeKind::Loop { items, body } => lower_loop(
            id,
            items,
            body,
            nodes,
            composition,
            contracts,
            input_slots,
            ids,
            string_type,
            int_type,
            list_type,
            computations,
            expressions,
            values,
            invokes,
            output_slots,
            node_ids,
        )?,
    };
    computations.push(ComputationDef {
        id: computation,
        outputs,
        body,
    });
    Ok(computation)
}

#[allow(clippy::too_many_arguments)]
fn lower_invoke(
    id: &str,
    node: &Node,
    component: &str,
    contracts: &BTreeMap<String, ContractRefEntry>,
    input_slots: &BTreeMap<String, u32>,
    composition: &Composition,
    ids: &mut Ids,
    string_type: SemanticTypeId,
    int_type: SemanticTypeId,
    list_type: SemanticTypeId,
    expressions: &mut Vec<ExpressionDef>,
    values: &mut Vec<ValueSlot>,
    invokes: &mut BTreeMap<u32, InvokeSite>,
    output_slots: &mut BTreeMap<String, u32>,
) -> Result<(ComputationBody, Vec<ComputationOutputBinding>), CompositionError> {
    let contract = contracts.get(component).ok_or_else(|| {
        CompositionError::new(
            "missing_contract",
            format!("component {component} has no contract pin"),
        )
    })?;
    let mut ports = connected_inputs(id, composition);
    ports.sort_by_key(|entry| port_ordinal(&entry.0));
    let mut bindings = Vec::new();
    let mut site_inputs = Vec::new();
    for (port, producer, producer_port) in ports {
        let slot = producer_slot(&producer, &producer_port, input_slots, output_slots)?;
        let expression = ids.expression(
            ExpressionBody::ValueSlot(ValueSlotId::from_raw(slot)),
            slot_type(slot, values)?,
        );
        bindings.push(InputBinding {
            port_no: PortNo::from_raw(port_ordinal(&port)),
            expression: expression.id,
        });
        expressions.push(expression);
        site_inputs.push((port, slot));
    }
    let code_output = composition
        .edges
        .iter()
        .any(|edge| edge.from == id && edge.from_port == "code");
    let string_output = composition
        .edges
        .iter()
        .any(|edge| edge.from == id && edge.from_port == "out");
    let bool_output = composition
        .edges
        .iter()
        .any(|edge| edge.from == id && edge.from_port == "flag");
    let list_output = composition
        .edges
        .iter()
        .any(|edge| edge.from == id && edge.from_port == "items");
    let published = usize::from(code_output)
        + usize::from(string_output)
        + usize::from(bool_output)
        + usize::from(list_output);
    if published > 1 {
        return Err(CompositionError::new(
            "output_type_conflict",
            format!("node {id} can publish only one of out, code, flag, or items"),
        ));
    }
    if (code_output || bool_output || list_output) && !matches!(node.kind, NodeKind::Tool { .. }) {
        return Err(CompositionError::new(
            "output_type_rejected",
            format!("node {id} typed output ports are only admitted on a tool"),
        ));
    }
    let output = ids.slot();
    let implicit_carry_type = composition.nodes.iter().find_map(|node| {
        let NodeKind::BoundedWhile {
            body, carry_type, ..
        } = &node.kind
        else {
            return None;
        };
        if body == id {
            carry_type.as_deref()
        } else {
            None
        }
    });
    if matches!(implicit_carry_type, Some("bool" | "int64"))
        && !matches!(node.kind, NodeKind::Tool { .. })
    {
        return Err(CompositionError::new(
            "output_type_rejected",
            format!("node {id} typed while carry output is only admitted on a tool"),
        ));
    }
    let (output_type, type_id, slot_key) = if code_output {
        ("int64", int_type, format!("{id}#code"))
    } else if bool_output {
        ("bool", SemanticTypeId::from_raw(4), format!("{id}#flag"))
    } else if list_output {
        ("list", list_type, format!("{id}#items"))
    } else if implicit_carry_type == Some("bool") && !string_output {
        ("bool", SemanticTypeId::from_raw(4), id.to_owned())
    } else if implicit_carry_type == Some("int64") && !string_output {
        ("int64", int_type, id.to_owned())
    } else {
        ("string", string_type, id.to_owned())
    };
    values.push(ValueSlot {
        id: output,
        type_id,
    });
    output_slots.insert(slot_key, output.raw());
    let role = if matches!(node.kind, NodeKind::Agent { .. }) {
        "agent"
    } else {
        "tool"
    };
    invokes.insert(
        ids.computation,
        InvokeSite {
            node_id: id.to_owned(),
            component: component.to_owned(),
            role,
            inputs: site_inputs,
            projections: BTreeMap::new(),
            output_slot: output.raw(),
            output_type,
        },
    );
    Ok((
        ComputationBody::Invoke(af_ir::InvokeBody {
            contract: contract.id,
            inputs: bindings,
            resources: Vec::new(),
        }),
        vec![ComputationOutputBinding {
            port_no: PortNo::from_raw(1),
            value_slot: output,
        }],
    ))
}

#[allow(clippy::too_many_arguments)]
fn lower_loop(
    id: &str,
    items: &[String],
    body: &str,
    nodes: &BTreeMap<&str, &Node>,
    composition: &Composition,
    contracts: &BTreeMap<String, ContractRefEntry>,
    input_slots: &BTreeMap<String, u32>,
    ids: &mut Ids,
    string_type: SemanticTypeId,
    int_type: SemanticTypeId,
    list_type: SemanticTypeId,
    computations: &mut Vec<ComputationDef>,
    expressions: &mut Vec<ExpressionDef>,
    values: &mut Vec<ValueSlot>,
    invokes: &mut BTreeMap<u32, InvokeSite>,
    output_slots: &mut BTreeMap<String, u32>,
    node_ids: &mut BTreeMap<String, ComputationId>,
) -> Result<(ComputationBody, Vec<ComputationOutputBinding>), CompositionError> {
    let item_slot = ids.slot();
    values.push(ValueSlot {
        id: item_slot,
        type_id: string_type,
    });
    output_slots.insert(format!("{id}#item"), item_slot.raw());
    let local_in = connected_inputs(id, composition)
        .into_iter()
        .find(|entry| entry.0 == "local");
    let carry_slot = if local_in.is_some() {
        let slot = ids.slot();
        values.push(ValueSlot {
            id: slot,
            type_id: string_type,
        });
        output_slots.insert(format!("{id}#local"), slot.raw());
        Some(slot)
    } else {
        None
    };
    let source_body = if let Some((_, producer, producer_port)) = connected_inputs(id, composition)
        .into_iter()
        .find(|entry| entry.0 == "source")
    {
        let slot = producer_slot(&producer, &producer_port, input_slots, output_slots)?;
        ExpressionBody::ValueSlot(ValueSlotId::from_raw(slot))
    } else {
        let mut element_ids = Vec::new();
        for item in items {
            let expression = ids.expression(
                ExpressionBody::Constant(PrimitiveConstant::String(item.clone())),
                string_type,
            );
            element_ids.push(expression.id);
            expressions.push(expression);
        }
        ExpressionBody::ListConstruct {
            element_type: string_type,
            elements: element_ids,
        }
    };
    let source = ids.expression(source_body, list_type);
    let source_id = source.id;
    expressions.push(source);
    let body_id = lower_node(
        body,
        nodes,
        composition,
        contracts,
        input_slots,
        ids,
        string_type,
        int_type,
        list_type,
        computations,
        expressions,
        values,
        invokes,
        output_slots,
        node_ids,
    )?;
    let carry = match (carry_slot, local_in) {
        (Some(slot), Some((_, producer, producer_port))) => {
            let initial_slot = producer_slot(&producer, &producer_port, input_slots, output_slots)?;
            let initial = ids.expression(
                ExpressionBody::ValueSlot(ValueSlotId::from_raw(initial_slot)),
                slot_type(initial_slot, values)?,
            );
            let initial_id = initial.id;
            expressions.push(initial);
            let body_output = computations
                .iter()
                .find(|item| item.id == body_id)
                .and_then(|item| item.outputs.iter().find(|output| output.port_no.raw() == 1))
                .ok_or_else(|| {
                    CompositionError::new(
                        "loop_local_needs_body_output",
                        format!("loop {id} local needs a string output on the body"),
                    )
                })?;
            let next_type = values
                .iter()
                .find(|item| item.id == body_output.value_slot)
                .map(|item| item.type_id);
            if next_type != Some(string_type) {
                return Err(CompositionError::new(
                    "loop_local_type_mismatch",
                    format!("loop {id} local is string, but the body output is not"),
                ));
            }
            vec![LoopCarryBinding {
                slot,
                initial: initial_id,
                body_output_port: PortNo::from_raw(1),
            }]
        }
        _ => Vec::new(),
    };
    Ok((
        ComputationBody::Iterate(IterateBody::Foreach(ForeachBody {
            source: source_id,
            item_slot,
            body: body_id,
            carry,
            max_inflight: Some(1),
        })),
        Vec::new(),
    ))
}

#[allow(clippy::too_many_arguments)]
fn lower_while(
    id: &str,
    body: &str,
    max_iterations: u32,
    initial_carry: &str,
    continue_token: &str,
    stop_token: Option<&str>,
    typed_guard: Option<&crate::context_compose::StateExpr>,
    declared_carry_type: Option<&str>,
    nodes: &BTreeMap<&str, &Node>,
    composition: &Composition,
    contracts: &BTreeMap<String, ContractRefEntry>,
    input_slots: &BTreeMap<String, u32>,
    ids: &mut Ids,
    string_type: SemanticTypeId,
    int_type: SemanticTypeId,
    list_type: SemanticTypeId,
    computations: &mut Vec<ComputationDef>,
    expressions: &mut Vec<ExpressionDef>,
    values: &mut Vec<ValueSlot>,
    invokes: &mut BTreeMap<u32, InvokeSite>,
    output_slots: &mut BTreeMap<String, u32>,
    node_ids: &mut BTreeMap<String, ComputationId>,
) -> Result<(ComputationBody, Vec<ComputationOutputBinding>), CompositionError> {
    if max_iterations == 0 {
        return Err(CompositionError::new(
            "while_bound_rejected",
            format!("bounded while {id} needs max_iterations > 0"),
        ));
    }
    let bool_type = SemanticTypeId::from_raw(4);
    let carry_type = match declared_carry_type {
        None | Some("string") => string_type,
        Some("bool") => bool_type,
        Some("int64") => int_type,
        Some(other) => {
            return Err(CompositionError::new(
                "while_carry_type_rejected",
                format!("carry type {other} is not string, bool, or int64"),
            ));
        }
    };
    if carry_type != string_type && typed_guard.is_none() {
        return Err(CompositionError::new(
            "while_guard_rejected",
            "a non-string carry requires an explicit typed guard",
        ));
    }
    let carry_slot = ids.slot();
    values.push(ValueSlot {
        id: carry_slot,
        type_id: carry_type,
    });
    output_slots.insert(format!("{id}#local"), carry_slot.raw());
    let body_id = lower_node(
        body,
        nodes,
        composition,
        contracts,
        input_slots,
        ids,
        string_type,
        int_type,
        list_type,
        computations,
        expressions,
        values,
        invokes,
        output_slots,
        node_ids,
    )?;
    let body_output = computations
        .iter()
        .find(|item| item.id == body_id)
        .and_then(|item| item.outputs.iter().find(|output| output.port_no.raw() == 1))
        .ok_or_else(|| {
            CompositionError::new(
                "while_body_needs_output",
                format!("bounded while {id} body needs a string output"),
            )
        })?;
    let next_type = values
        .iter()
        .find(|item| item.id == body_output.value_slot)
        .map(|item| item.type_id);
    if next_type != Some(carry_type) {
        return Err(CompositionError::new(
            "while_carry_type_mismatch",
            format!("bounded while {id} body output does not match its declared carry type"),
        ));
    }
    let initial_body = if let Some((_, producer, producer_port)) = connected_inputs(id, composition)
        .into_iter()
        .find(|entry| entry.0 == "local")
    {
        let slot = producer_slot(&producer, &producer_port, input_slots, output_slots)?;
        if slot_type(slot, values)? != carry_type {
            return Err(CompositionError::new(
                "while_carry_type_mismatch",
                format!("bounded while {id} initial local input has the wrong type"),
            ));
        }
        ExpressionBody::ValueSlot(ValueSlotId::from_raw(slot))
    } else {
        match declared_carry_type {
            None | Some("string") => {
                ExpressionBody::Constant(PrimitiveConstant::String(initial_carry.to_owned()))
            }
            Some("bool") => {
                ExpressionBody::Constant(PrimitiveConstant::Bool(match initial_carry {
                    "true" => true,
                    "false" => false,
                    _ => {
                        return Err(CompositionError::new(
                            "while_carry_type_rejected",
                            "an explicit bool carry must be exactly true or false",
                        ));
                    }
                }))
            }
            Some("int64") => ExpressionBody::Constant(PrimitiveConstant::Int64(
                initial_carry.parse::<i64>().map_err(|_| {
                    CompositionError::new(
                        "while_carry_type_rejected",
                        "an explicit int64 carry must contain one int64",
                    )
                })?,
            )),
            Some(_) => unreachable!("carry type validated above"),
        }
    };
    let initial = ids.expression(initial_body, carry_type);
    let initial_id = initial.id;
    expressions.push(initial);
    let guard_id = if let Some(expression) = typed_guard {
        lower_while_guard(
            expression,
            carry_slot,
            composition,
            id,
            input_slots,
            output_slots,
            ids,
            values,
            expressions,
            string_type,
            int_type,
            bool_type,
            0,
        )?
        .0
    } else {
        let carry_read = ids.expression(ExpressionBody::ValueSlot(carry_slot), string_type);
        // Absent stop_token keeps `carry == continue_token`. A present stop_token
        // is the existing Not(Equals) expression on the same slot, not a new opcode.
        let compared = stop_token.unwrap_or(continue_token);
        let token = ids.expression(
            ExpressionBody::Constant(PrimitiveConstant::String(compared.to_owned())),
            string_type,
        );
        let equals = ids.expression(
            ExpressionBody::Equals {
                left: carry_read.id,
                right: token.id,
            },
            bool_type,
        );
        let guard = if stop_token.is_some() {
            ids.expression(ExpressionBody::Not { operand: equals.id }, bool_type)
        } else {
            equals.clone()
        };
        let guard_id = guard.id;
        expressions.push(carry_read);
        expressions.push(token);
        expressions.push(equals);
        if stop_token.is_some() {
            expressions.push(guard);
        }
        guard_id
    };
    // `local` stays the carry slot and must not be read outside the body.
    // `out` is a distinct Iterate output. A parent WHILE body is an implicit
    // consumer through its LoopCarryBinding even without a user data edge.
    let export = composition
        .edges
        .iter()
        .any(|edge| edge.from == id && edge.from_port == "out")
        || composition
            .nodes
            .iter()
            .any(|node| matches!(&node.kind, NodeKind::BoundedWhile { body, .. } if body == id));
    let outputs = if export {
        let slot = ids.slot();
        values.push(ValueSlot {
            id: slot,
            type_id: carry_type,
        });
        output_slots.insert(id.to_owned(), slot.raw());
        vec![ComputationOutputBinding {
            port_no: PortNo::from_raw(1),
            value_slot: slot,
        }]
    } else {
        Vec::new()
    };
    Ok((
        ComputationBody::Iterate(IterateBody::While(WhileBody {
            guard: guard_id,
            body: body_id,
            carry: vec![LoopCarryBinding {
                slot: carry_slot,
                initial: initial_id,
                body_output_port: PortNo::from_raw(1),
            }],
            max_iterations,
        })),
        outputs,
    ))
}

#[allow(clippy::too_many_arguments)]
fn lower_while_guard(
    expression: &crate::context_compose::StateExpr,
    carry_slot: ValueSlotId,
    composition: &Composition,
    while_id: &str,
    input_slots: &BTreeMap<String, u32>,
    output_slots: &BTreeMap<String, u32>,
    ids: &mut Ids,
    values: &mut Vec<ValueSlot>,
    expressions: &mut Vec<ExpressionDef>,
    string_type: SemanticTypeId,
    int_type: SemanticTypeId,
    bool_type: SemanticTypeId,
    depth: usize,
) -> Result<(ExpressionId, SemanticTypeId), CompositionError> {
    use crate::context_compose::{StateExpr, StateValue};

    if depth >= 64 {
        return Err(CompositionError::new(
            "while_guard_rejected",
            "typed while guard exceeds the 64-level authoring bound",
        ));
    }
    let emit = |ids: &mut Ids,
                expressions: &mut Vec<ExpressionDef>,
                body: ExpressionBody,
                result_type: SemanticTypeId| {
        let expression = ids.expression(body, result_type);
        let id = expression.id;
        expressions.push(expression);
        (id, result_type)
    };
    let result = match expression {
        StateExpr::Literal(StateValue::Bool(value)) => emit(
            ids,
            expressions,
            ExpressionBody::Constant(PrimitiveConstant::Bool(*value)),
            bool_type,
        ),
        StateExpr::Literal(StateValue::String(value)) => emit(
            ids,
            expressions,
            ExpressionBody::Constant(PrimitiveConstant::String(value.clone())),
            string_type,
        ),
        StateExpr::Literal(StateValue::Int64(value)) => emit(
            ids,
            expressions,
            ExpressionBody::Constant(PrimitiveConstant::Int64(*value)),
            int_type,
        ),
        StateExpr::Literal(StateValue::List(_)) => {
            return Err(CompositionError::new(
                "while_guard_rejected",
                "list literals are not in the native scalar while guard subset",
            ));
        }
        StateExpr::Port(port) => {
            let (slot, result_type) = if port == "local" {
                (carry_slot.raw(), slot_type(carry_slot.raw(), values)?)
            } else {
                if !matches!(port.as_str(), "guard" | "observation" | "count") {
                    return Err(CompositionError::new(
                        "while_guard_rejected",
                        format!("port {port} is not an explicit typed while input"),
                    ));
                }
                let (_, producer, producer_port) = connected_inputs(while_id, composition)
                    .into_iter()
                    .find(|entry| entry.0 == *port)
                    .ok_or_else(|| {
                        CompositionError::new(
                            "while_guard_unbound",
                            format!("typed while guard port {port} is not bound"),
                        )
                    })?;
                let slot = producer_slot(&producer, &producer_port, input_slots, output_slots)?;
                (slot, slot_type(slot, values)?)
            };
            if !matches!(result_type, value if value == string_type || value == int_type || value == bool_type)
            {
                return Err(CompositionError::new(
                    "while_guard_rejected",
                    "native while guard ports must be bool, string, or int64",
                ));
            }
            emit(
                ids,
                expressions,
                ExpressionBody::ValueSlot(ValueSlotId::from_raw(slot)),
                result_type,
            )
        }
        StateExpr::Equals(left, right) => {
            let (left_id, left_type) = lower_while_guard(
                left,
                carry_slot,
                composition,
                while_id,
                input_slots,
                output_slots,
                ids,
                values,
                expressions,
                string_type,
                int_type,
                bool_type,
                depth + 1,
            )?;
            let (right_id, right_type) = lower_while_guard(
                right,
                carry_slot,
                composition,
                while_id,
                input_slots,
                output_slots,
                ids,
                values,
                expressions,
                string_type,
                int_type,
                bool_type,
                depth + 1,
            )?;
            if left_type != right_type {
                return Err(CompositionError::new(
                    "while_guard_type_rejected",
                    "native while equality requires identical closed scalar types",
                ));
            }
            emit(
                ids,
                expressions,
                ExpressionBody::Equals {
                    left: left_id,
                    right: right_id,
                },
                bool_type,
            )
        }
        StateExpr::Not(inner) => {
            let (operand, operand_type) = lower_while_guard(
                inner,
                carry_slot,
                composition,
                while_id,
                input_slots,
                output_slots,
                ids,
                values,
                expressions,
                string_type,
                int_type,
                bool_type,
                depth + 1,
            )?;
            if operand_type != bool_type {
                return Err(CompositionError::new(
                    "while_guard_type_rejected",
                    "native while not requires a bool operand",
                ));
            }
            emit(ids, expressions, ExpressionBody::Not { operand }, bool_type)
        }
        StateExpr::And(left, right) | StateExpr::Or(left, right) => {
            let (left_id, left_type) = lower_while_guard(
                left,
                carry_slot,
                composition,
                while_id,
                input_slots,
                output_slots,
                ids,
                values,
                expressions,
                string_type,
                int_type,
                bool_type,
                depth + 1,
            )?;
            let (right_id, right_type) = lower_while_guard(
                right,
                carry_slot,
                composition,
                while_id,
                input_slots,
                output_slots,
                ids,
                values,
                expressions,
                string_type,
                int_type,
                bool_type,
                depth + 1,
            )?;
            if left_type != bool_type || right_type != bool_type {
                return Err(CompositionError::new(
                    "while_guard_type_rejected",
                    "native while and/or require bool operands",
                ));
            }
            let body = if matches!(expression, StateExpr::And(_, _)) {
                ExpressionBody::And {
                    left: left_id,
                    right: right_id,
                }
            } else {
                ExpressionBody::Or {
                    left: left_id,
                    right: right_id,
                }
            };
            emit(ids, expressions, body, bool_type)
        }
        StateExpr::Field(_, _) | StateExpr::Index(_, _) => {
            return Err(CompositionError::new(
                "while_guard_rejected",
                "field/index are not native canonical while guard operations",
            ));
        }
    };
    if depth == 0 && result.1 != bool_type {
        return Err(CompositionError::new(
            "while_guard_type_rejected",
            "a native while guard must produce bool without string coercion",
        ));
    }
    Ok(result)
}

fn connected_inputs(node: &str, composition: &Composition) -> Vec<(String, String, String)> {
    composition
        .edges
        .iter()
        .filter(|edge| edge.to == node)
        .map(|edge| {
            (
                edge.to_port.clone(),
                edge.from.clone(),
                edge.from_port.clone(),
            )
        })
        .collect()
}

fn producer_slot(
    producer: &str,
    port: &str,
    input_slots: &BTreeMap<String, u32>,
    output_slots: &BTreeMap<String, u32>,
) -> Result<u32, CompositionError> {
    if port == "out" {
        if let Some(slot) = input_slots.get(producer) {
            return Ok(*slot);
        }
        if let Some(slot) = output_slots.get(producer) {
            return Ok(*slot);
        }
    }
    if port == "item" {
        if let Some(slot) = output_slots.get(&format!("{producer}#item")) {
            return Ok(*slot);
        }
    }
    if port == "code" {
        if let Some(slot) = output_slots.get(&format!("{producer}#code")) {
            return Ok(*slot);
        }
    }
    if port == "items" {
        if let Some(slot) = output_slots.get(&format!("{producer}#items")) {
            return Ok(*slot);
        }
    }
    if port == "local" {
        if let Some(slot) = output_slots.get(&format!("{producer}#local")) {
            return Ok(*slot);
        }
    }
    Err(CompositionError::new(
        "unresolved_producer",
        format!(
            "producer {producer}.{port} has no slot; data edges must come from an input, an earlier leaf, or a loop item"
        ),
    ))
}

fn slot_type(slot: u32, values: &[ValueSlot]) -> Result<SemanticTypeId, CompositionError> {
    values
        .iter()
        .find(|item| item.id.raw() == slot)
        .map(|item| item.type_id)
        .ok_or_else(|| {
            CompositionError::new(
                "unresolved_producer",
                format!("value slot {slot} has no declared type"),
            )
        })
}

fn port_ordinal(port: &str) -> u32 {
    match port {
        "in" | "out" | "item" => 1,
        "context" => 2,
        "code" => 3,
        "flag" => 4,
        _ => u32::MAX,
    }
}

fn mirror_outputs(
    child: ComputationId,
    computations: &[ComputationDef],
    values: &mut Vec<ValueSlot>,
    ids: &mut Ids,
) -> Vec<ComputationOutputBinding> {
    let Some(definition) = computations.iter().find(|item| item.id == child) else {
        return Vec::new();
    };
    definition
        .outputs
        .iter()
        .filter_map(|binding| {
            let type_id = values
                .iter()
                .find(|slot| slot.id == binding.value_slot)
                .map(|slot| slot.type_id)?;
            let slot = ids.slot();
            values.push(ValueSlot { id: slot, type_id });
            Some(ComputationOutputBinding {
                port_no: binding.port_no,
                value_slot: slot,
            })
        })
        .collect()
}

fn mirror_common(
    children: &[ComputationId],
    computations: &[ComputationDef],
    values: &mut Vec<ValueSlot>,
    ids: &mut Ids,
) -> Result<Vec<ComputationOutputBinding>, CompositionError> {
    let Some(first) = children.first() else {
        return Ok(Vec::new());
    };
    let expected = interface_key(*first, computations, values);
    for child in children.iter().skip(1) {
        if interface_key(*child, computations, values) != expected {
            return Err(CompositionError::new(
                "interface_mismatch",
                "branch cases must lower to the same output ports and types",
            ));
        }
    }
    Ok(mirror_outputs(*first, computations, values, ids))
}

fn interface_key(
    child: ComputationId,
    computations: &[ComputationDef],
    values: &[ValueSlot],
) -> Vec<(u32, u32)> {
    computations
        .iter()
        .find(|item| item.id == child)
        .map(|definition| {
            definition
                .outputs
                .iter()
                .filter_map(|binding| {
                    let type_id = values
                        .iter()
                        .find(|slot| slot.id == binding.value_slot)?
                        .type_id
                        .raw();
                    Some((binding.port_no.raw(), type_id))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn schema_ref(failure: &FailurePin) -> TypeSchemaRef {
    TypeSchemaRef {
        specification_id: failure.specification_id.clone(),
        type_name: failure.type_name.clone(),
        schema_digest: DigestRefValue {
            algorithm: "sha256".to_owned(),
            domain: "type-schema".to_owned(),
            hex: failure.digest_hex.clone(),
        },
    }
}
