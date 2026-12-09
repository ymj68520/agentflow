//! Internal execution admission.
//!
//! `PlanCore` is an identity, not an executable plan ABI. This module is the
//! one adapter that may hand a compiled document to the reference reducer.
//! It keeps the publish gate closed, pins the reducer revision, and refuses
//! a graph, component pin, version, or input that was not part of that compile.

use crate::compile::CompileWorld;
use crate::error::CompositionError;
use crate::lower::LoweredWorkflow;
use af_compiler::{PlanCore, PlanCoreMismatch};
use af_ir::SemanticIrDocument;
use af_reference_interpreter::REDUCER_CLOSURE_REVISION;
use af_semantic::SemanticTypeNodeBody;
use std::collections::BTreeMap;

const MAX_TASK_ATTEMPTS: u32 = 2;
const EXPECTED_PUBLISH_BLOCKERS: &[&str] = &[
    "runtime_obligation_template_idl_not_frozen",
    "opcode_runtime_golden_draft_blocked",
    "plan_core_wire_schema_not_frozen",
];

/// One admitted run input. Strings are the only kind the reference handler binds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunValue {
    /// A string matching a declared `string` run parameter.
    String(String),
    /// An integer. Rejected unless the sealed parameter is `int64`.
    Integer(i64),
    /// A boolean. Rejected unless the sealed parameter is `bool`.
    Boolean(bool),
}

/// One sealed compile. Execution reads this document, not a later graph.
#[derive(Debug, Clone)]
pub struct ExecutionAdmission {
    lowered: LoweredWorkflow,
    plan: PlanCore,
    ir_digest_hex: String,
    ir_digest_token: String,
    lock_graph_digest_hex: String,
    plan_digest_hex: String,
    semantic_closure: Vec<String>,
    component_contract_pins: Vec<String>,
    resolver_component_pins: Vec<String>,
    resolver_subflow_pins: Vec<String>,
    resolution_snapshot: String,
    semantics_version: String,
    reducer_revision: String,
    max_task_attempts: u32,
    publish_blockers: Vec<String>,
    input_types: BTreeMap<String, String>,
    input_defaults: BTreeMap<String, String>,
    input_slots: BTreeMap<String, u32>,
    invocation_policy_digest: String,
}

impl ExecutionAdmission {
    /// Semantic IR digest hex bound at admission.
    #[must_use]
    pub fn ir_digest_hex(&self) -> &str {
        &self.ir_digest_hex
    }

    /// LockGraph digest hex bound at admission.
    #[must_use]
    pub fn lock_graph_digest_hex(&self) -> &str {
        &self.lock_graph_digest_hex
    }

    /// PlanCore digest hex. Not a publishable plan id.
    #[must_use]
    pub fn plan_digest_hex(&self) -> &str {
        &self.plan_digest_hex
    }

    /// IR component-contract pins, in table order.
    #[must_use]
    pub fn component_contract_pins(&self) -> &[String] {
        &self.component_contract_pins
    }

    /// Process-local resolution snapshot token. Not a HashV1 digest.
    #[must_use]
    pub fn resolution_snapshot(&self) -> &str {
        &self.resolution_snapshot
    }

    /// Plan semantics version fixed at admission.
    #[must_use]
    pub fn semantics_version(&self) -> &str {
        &self.semantics_version
    }

    /// Reducer revision fixed at admission. Not `latest`.
    #[must_use]
    pub fn reducer_revision(&self) -> &str {
        &self.reducer_revision
    }

    /// Reference attempt budget pinned with the profile.
    #[must_use]
    pub const fn max_task_attempts(&self) -> u32 {
        self.max_task_attempts
    }

    /// Publish blockers returned by `PlanCore::publishable`.
    #[must_use]
    pub fn publish_blockers(&self) -> &[String] {
        &self.publish_blockers
    }

    /// The document the reducer is allowed to interpret.
    #[must_use]
    pub(crate) fn lowered(&self) -> &LoweredWorkflow {
        &self.lowered
    }

    /// Digest of the immutable per-node invocation policy seal.
    #[must_use]
    pub fn invocation_policy_digest(&self) -> &str {
        &self.invocation_policy_digest
    }

    /// Sealed node policies used by dispatch. Editing an authoring document
    /// after admission cannot mutate this owned map.
    #[must_use]
    pub(crate) fn invocation_policies(
        &self,
    ) -> &BTreeMap<String, crate::invocation::InvocationPolicy> {
        &self.lowered.invocation_policies
    }

    fn resolution_token(components: &[String], subflows: &[String]) -> String {
        format!(
            "components=[{}];subflows=[{}]",
            components.join(","),
            subflows.join(",")
        )
    }
}

/// Compiles `lowered` and seals the identities the reducer must keep.
///
/// # Errors
/// [`CompositionError`] when the plan does not build, the publish gate opens,
/// the IR digest is outside the plan closure, or the reducer revision is not
/// the pinned reference revision.
pub fn admit_execution(
    world: &CompileWorld,
    lowered: &LoweredWorkflow,
) -> Result<ExecutionAdmission, CompositionError> {
    let sealed = world.compile_sealed(&lowered.document);
    if !sealed.outcome.built {
        return Err(CompositionError::new(
            "plan_blocked",
            sealed.outcome.diagnostics.join("; "),
        ));
    }
    if sealed.publishable_opened {
        return Err(CompositionError::new(
            "publish_gate_bypass_refused",
            "PlanCore::publishable opened; reference execution must not treat that as authorization",
        ));
    }
    if sealed.outcome.publish_blockers != expected_blockers() {
        return Err(CompositionError::new(
            "publish_gate_drift",
            format!(
                "publish blockers {:?}, expected {:?}",
                sealed.outcome.publish_blockers,
                expected_blockers()
            ),
        ));
    }
    let plan = sealed.plan.ok_or_else(|| {
        CompositionError::new("plan_missing", "compile reported built without a PlanCore")
    })?;
    let ir_digest_hex = sealed.ir_digest_hex.ok_or_else(|| {
        CompositionError::new(
            "ir_digest_rejected",
            "compiled document has no semantic-ir digest",
        )
    })?;
    let ir_digest_token = sealed.ir_digest_token.ok_or_else(|| {
        CompositionError::new(
            "ir_digest_rejected",
            "compiled document has no semantic-ir token",
        )
    })?;
    if !sealed
        .semantic_closure
        .iter()
        .any(|pin| pin == &ir_digest_token)
    {
        return Err(CompositionError::new(
            "ir_not_in_plan_closure",
            "compiled document digest is not in the PlanCore semantic closure",
        ));
    }
    if plan.semantics_version() != af_computation::ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION {
        return Err(CompositionError::new(
            "semantics_version_unbound",
            format!(
                "plan semantics version {} is not the pinned reference profile",
                plan.semantics_version()
            ),
        ));
    }
    if REDUCER_CLOSURE_REVISION.is_empty() || REDUCER_CLOSURE_REVISION == "latest" {
        return Err(CompositionError::new(
            "reducer_revision_unbound",
            "reference reducer revision must be an exact pin, not latest",
        ));
    }
    let lock_graph_digest_hex = sealed.lock_graph_digest_hex.ok_or_else(|| {
        CompositionError::new("lock_graph_missing", "built plan has no LockGraph digest")
    })?;
    let declared = declared_inputs(lowered)?;
    let input_types = declared.types;
    let input_slots = declared.slots;
    Ok(ExecutionAdmission {
        lowered: lowered.clone(),
        plan,
        ir_digest_hex,
        ir_digest_token,
        lock_graph_digest_hex,
        plan_digest_hex: sealed.outcome.plan_digest_hex.ok_or_else(|| {
            CompositionError::new("plan_digest_missing", "built plan has no digest")
        })?,
        semantic_closure: sealed.semantic_closure,
        component_contract_pins: sealed.ir_contract_pins,
        resolver_component_pins: sealed.resolver_component_pins.clone(),
        resolver_subflow_pins: sealed.resolver_subflow_pins.clone(),
        resolution_snapshot: ExecutionAdmission::resolution_token(
            &sealed.resolver_component_pins,
            &sealed.resolver_subflow_pins,
        ),
        semantics_version: af_computation::ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION.to_owned(),
        reducer_revision: REDUCER_CLOSURE_REVISION.to_owned(),
        max_task_attempts: MAX_TASK_ATTEMPTS,
        publish_blockers: sealed.outcome.publish_blockers,
        input_types,
        input_defaults: lowered.input_defaults.clone(),
        input_slots,
        invocation_policy_digest: crate::invocation::policy_map_digest(
            &lowered.invocation_policies,
        ),
    })
}

/// Recompiles the sealed document and requires the rebuilt plan to match.
///
/// # Errors
/// [`CompositionError`] when the world no longer rebuilds the sealed plan.
pub fn verify_sealed(
    world: &CompileWorld,
    admission: &ExecutionAdmission,
) -> Result<(), CompositionError> {
    let rebuilt = world.compile_sealed(&admission.lowered.document);
    if !rebuilt.outcome.built {
        return Err(CompositionError::new(
            "sealed_plan_diverged",
            rebuilt.outcome.diagnostics.join("; "),
        ));
    }
    let plan = rebuilt.plan.ok_or_else(|| {
        CompositionError::new("sealed_plan_diverged", "rebuild did not return a PlanCore")
    })?;
    admission
        .plan
        .verify_locked_rebuild(&plan)
        .map_err(|mismatch| {
            CompositionError::new(mismatch_code(mismatch), format!("{mismatch:?}"))
        })?;
    if rebuilt.ir_contract_pins != admission.component_contract_pins {
        return Err(CompositionError::new(
            "component_replaced",
            "rebuilt IR contract pins do not match the sealed admission",
        ));
    }
    if rebuilt.semantic_closure != admission.semantic_closure
        || rebuilt.resolver_component_pins != admission.resolver_component_pins
        || rebuilt.resolver_subflow_pins != admission.resolver_subflow_pins
    {
        return Err(CompositionError::new(
            "graph_tampered",
            "rebuilt plan closure does not match the sealed admission",
        ));
    }
    let token = ExecutionAdmission::resolution_token(
        &rebuilt.resolver_component_pins,
        &rebuilt.resolver_subflow_pins,
    );
    if token != admission.resolution_snapshot {
        return Err(CompositionError::new(
            "resolution_snapshot_substituted",
            "rebuilt resolution snapshot does not match the sealed admission",
        ));
    }
    if rebuilt.ir_digest_token.as_deref() != Some(admission.ir_digest_token.as_str()) {
        return Err(CompositionError::new(
            "graph_tampered",
            "rebuilt IR digest does not match the sealed admission",
        ));
    }
    if crate::invocation::policy_map_digest(&admission.lowered.invocation_policies)
        != admission.invocation_policy_digest
        || admission
            .lowered
            .invocation_policies
            .values()
            .any(|policy| crate::invocation::policy_digest(policy) != policy.policy_digest)
    {
        return Err(CompositionError::new(
            "invocation_policy_seal_diverged",
            "the immutable invocation policy seal no longer matches admission",
        ));
    }
    Ok(())
}

/// Refuses to execute a lowered graph that has not been admitted.
#[must_use]
pub fn refuse_uncompiled(lowered: &LoweredWorkflow) -> CompositionError {
    let _ = lowered;
    CompositionError::new(
        "uncompiled_execution_refused",
        "a lowered graph cannot enter the reducer without an execution admission",
    )
}

/// Rejects `candidate` when it is not the sealed graph.
///
/// Contract-pin substitution is reported before a general graph mismatch so a
/// component replacement is not hidden behind a digest change.
///
/// # Errors
/// [`CompositionError`] naming the substitution. `Ok(())` only when `candidate`
/// is the sealed document.
pub fn reject_substituted_graph(
    world: &CompileWorld,
    admission: &ExecutionAdmission,
    candidate: &LoweredWorkflow,
) -> Result<(), CompositionError> {
    let candidate_pins = contract_pins(&candidate.document);
    if candidate_pins != admission.component_contract_pins {
        return Err(CompositionError::new(
            "component_replaced",
            "candidate component contract pins do not match the sealed admission",
        ));
    }
    if candidate.document != admission.lowered.document {
        return Err(CompositionError::new(
            "graph_tampered",
            "candidate graph is not the document sealed at admission",
        ));
    }
    let rebuilt = world.compile_sealed(&candidate.document);
    let Some(plan) = rebuilt.plan else {
        return Err(CompositionError::new(
            "graph_tampered",
            rebuilt.outcome.diagnostics.join("; "),
        ));
    };
    admission
        .plan
        .verify_locked_rebuild(&plan)
        .map_err(|mismatch| CompositionError::new(mismatch_code(mismatch), format!("{mismatch:?}")))
}

/// Rejects a caller-supplied version that is not the sealed pin.
///
/// # Errors
/// [`CompositionError`] for an unknown, missing, or cross-version binding.
/// `latest` is never accepted.
pub fn reject_version_binding(
    admission: &ExecutionAdmission,
    semantics_version: &str,
    reducer_revision: &str,
    max_task_attempts: u32,
) -> Result<(), CompositionError> {
    if semantics_version.is_empty() || semantics_version == "latest" {
        return Err(CompositionError::new(
            "semantics_version_rejected",
            "semantics version must be the sealed pin, not latest or empty",
        ));
    }
    if semantics_version != admission.semantics_version {
        return Err(CompositionError::new(
            "semantics_version_rejected",
            format!(
                "semantics version {semantics_version} is not {}",
                admission.semantics_version
            ),
        ));
    }
    if reducer_revision.is_empty() || reducer_revision == "latest" {
        return Err(CompositionError::new(
            "reducer_revision_rejected",
            "reducer revision must be the sealed pin, not latest or empty",
        ));
    }
    if reducer_revision != admission.reducer_revision {
        return Err(CompositionError::new(
            "reducer_revision_rejected",
            format!(
                "reducer revision {reducer_revision} is not {}",
                admission.reducer_revision
            ),
        ));
    }
    if max_task_attempts != admission.max_task_attempts {
        return Err(CompositionError::new(
            "execution_profile_rejected",
            format!(
                "attempt budget {max_task_attempts} is not the sealed profile {}",
                admission.max_task_attempts
            ),
        ));
    }
    Ok(())
}

/// Checks run inputs against the sealed parameter types.
///
/// # Errors
/// [`CompositionError`] for a missing, undeclared, or mistyped input.
pub fn admit_run_inputs(
    admission: &ExecutionAdmission,
    inputs: &BTreeMap<String, RunValue>,
) -> Result<BTreeMap<u32, String>, CompositionError> {
    for name in inputs.keys() {
        if !admission.input_types.contains_key(name) {
            return Err(CompositionError::new(
                "undeclared_run_input",
                format!("run input {name} is not in the sealed parameter set"),
            ));
        }
    }
    let mut admitted = BTreeMap::new();
    for (name, slot) in &admission.input_slots {
        let declared = admission
            .input_types
            .get(name)
            .map_or("string", String::as_str);
        let value = if let Some(value) = inputs.get(name) {
            value.clone()
        } else if let Some(default) = admission.input_defaults.get(name) {
            decode_default(name, declared, default)?
        } else {
            return Err(CompositionError::new(
                "missing_run_input",
                format!("run input {name} was not admitted"),
            ));
        };
        let text = match (declared, &value) {
            ("string", RunValue::String(text)) => text.clone(),
            ("int64", RunValue::Integer(value)) => value.to_string(),
            ("bool", RunValue::Boolean(true)) => "true".to_owned(),
            ("bool", RunValue::Boolean(false)) => "false".to_owned(),
            _ => {
                return Err(CompositionError::new(
                    "input_type_mismatch",
                    format!("run input {name} is not the sealed type {declared}"),
                ));
            }
        };
        admitted.insert(*slot, text);
    }
    Ok(admitted)
}

fn decode_default(name: &str, declared: &str, default: &str) -> Result<RunValue, CompositionError> {
    match declared {
        "string" => Ok(RunValue::String(default.to_owned())),
        "int64" => default.parse::<i64>().map(RunValue::Integer).map_err(|_| {
            CompositionError::new(
                "input_type_mismatch",
                format!("default for {name} is not int64"),
            )
        }),
        "bool" => parse_bool(default).map(RunValue::Boolean).map_err(|()| {
            CompositionError::new(
                "input_type_mismatch",
                format!("default for {name} is not bool"),
            )
        }),
        _ => Err(CompositionError::new(
            "unsupported_input_type",
            format!("input {name} type {declared} is not admitted"),
        )),
    }
}

fn parse_bool(text: &str) -> Result<bool, ()> {
    match text {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(()),
    }
}

/// Admits string-encoded run inputs, applying sealed defaults and declared types.
///
/// # Errors
/// [`CompositionError`] for a missing, undeclared, or mistyped input.
pub fn admit_encoded_inputs(
    admission: &ExecutionAdmission,
    inputs: &BTreeMap<String, String>,
) -> Result<BTreeMap<u32, String>, CompositionError> {
    let mut typed = BTreeMap::new();
    for name in inputs.keys() {
        if !admission.input_types.contains_key(name) {
            return Err(CompositionError::new(
                "undeclared_run_input",
                format!("run input {name} is not in the sealed parameter set"),
            ));
        }
    }
    for name in admission.input_types.keys() {
        let Some(raw) = inputs
            .get(name)
            .or_else(|| admission.input_defaults.get(name))
        else {
            continue;
        };
        let declared = admission
            .input_types
            .get(name)
            .map_or("string", String::as_str);
        typed.insert(name.clone(), decode_default(name, declared, raw)?);
    }
    admit_run_inputs(admission, &typed)
}

fn expected_blockers() -> Vec<String> {
    EXPECTED_PUBLISH_BLOCKERS
        .iter()
        .map(|token| (*token).to_owned())
        .collect()
}

fn contract_pins(document: &SemanticIrDocument) -> Vec<String> {
    document
        .contracts
        .iter()
        .map(|entry| {
            format!(
                "{}/{}/{}",
                entry.digest.algorithm, entry.digest.domain, entry.digest.hex
            )
        })
        .collect()
}

struct DeclaredInputs {
    types: BTreeMap<String, String>,
    slots: BTreeMap<String, u32>,
}

fn declared_inputs(lowered: &LoweredWorkflow) -> Result<DeclaredInputs, CompositionError> {
    let mut types = BTreeMap::new();
    for (name, slot) in &lowered.input_slots {
        let parameter = lowered
            .document
            .run_parameters
            .iter()
            .find(|parameter| parameter.value_slot.raw() == *slot)
            .ok_or_else(|| {
                CompositionError::new(
                    "missing_run_parameter",
                    format!("input slot {name} has no sealed run parameter"),
                )
            })?;
        let body = lowered
            .document
            .types
            .iter()
            .find(|node| node.id == parameter.type_id)
            .map(|node| &node.body)
            .ok_or_else(|| {
                CompositionError::new(
                    "missing_input_type",
                    format!("run parameter {name} has no type node"),
                )
            })?;
        types.insert(name.clone(), type_keyword(body)?.to_owned());
    }
    Ok(DeclaredInputs {
        types,
        slots: lowered.input_slots.clone(),
    })
}

fn type_keyword(body: &SemanticTypeNodeBody) -> Result<&'static str, CompositionError> {
    match body {
        SemanticTypeNodeBody::Primitive(af_semantic::SemanticPrimitiveType::String) => Ok("string"),
        SemanticTypeNodeBody::Primitive(af_semantic::SemanticPrimitiveType::Int64) => Ok("int64"),
        SemanticTypeNodeBody::Primitive(af_semantic::SemanticPrimitiveType::Bool) => Ok("bool"),
        SemanticTypeNodeBody::List(_) => Ok("list"),
        _ => Err(CompositionError::new(
            "unsupported_input_type",
            "run input type is not in the admitted reference set",
        )),
    }
}

fn mismatch_code(mismatch: PlanCoreMismatch) -> &'static str {
    match mismatch {
        PlanCoreMismatch::SemanticsVersion => "semantics_version_substituted",
        PlanCoreMismatch::SemanticClosure => "graph_tampered",
        PlanCoreMismatch::ComponentPins => "component_replaced",
        PlanCoreMismatch::LockGraph => "lock_graph_substituted",
        PlanCoreMismatch::PlanDigest => "plan_digest_substituted",
    }
}
