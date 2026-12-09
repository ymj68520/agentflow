//! The static compiler pipeline and the PlanCore builder (SPEC task §5, §7, §8).
//!
//! The pipeline consumes only explicit frozen inputs — `CanonicalIR +
//! ResolutionSnapshot + semantics version` plus the type/contract universes
//! they were resolved against (v6 §14.5). It never re-reads a mutable
//! registry pointer, never touches the filesystem, and never derives a
//! semantic decision from presentation data.
//!
//! [`PlanCore`] represents the frozen-defensible core of the immutable
//! Executable Plan: the content-addressed semantic closure (root document +
//! reachable subflow targets), the LockGraph digest, the exact semantics
//! version pin and the exported component contract pins. Its digest is
//! computed under the pre-registered `plan-core` HashV1 domain over those
//! frozen inputs only. The payload byte layout is an implementation-defined
//! DRAFT (no plan-core wire IDL is frozen), never serialized to callers,
//! and never treated as a golden format.
//!
//! Non-semantic material is kept out of the identity by construction:
//! SourceMap coordinates live in [`crate::diagnostic::SemanticLocation`],
//! build diagnostics live in [`CompileReport`], and neither has any field
//! that enters the PlanCore payload (v6 §24.2: SourceMap and build reports
//! do not change `plan_core_digest`).
//!
//! Building a PlanCore is **not** publishing one: [`PlanCore::publishable`]
//! stays closed while the machine definitions it would need (obligation
//! template IDL, opcode runtime golden corpus, plan-core wire schema) are
//! unmaterialized.

use crate::diagnostic::{CompilerDiagnostic, SemanticLocation, Severity, code};
use crate::lockgraph::LockGraph;
use crate::sheets::{VerifiedOpcodeBinding, opcode_sheet_closure};
use crate::verdict::{RuntimeObligationTemplate, StaticVerdict, VerdictTable};
use af_computation::{
    StaticComputationResolutionSnapshot, derive_workflow_contract_summary, resolve_computation_leaf,
};
use af_contract::StaticContractProofContext;
use af_idl::CompiledModuleSet;
use af_ir::error::kind;
use af_ir::{ComputationBody, SemanticIrDocument, SubflowIrUniverse};
use af_semantic::{DigestRefValue, TypeSchemaUniverse};
use af_spec::opcodes::SheetsFile;

/// Explicit frozen semantic inputs — the entire world the pure compiler core
/// may read (v6 §14.5). No field is optional, none is read from ambient
/// state, and none carries presentation data.
pub struct CompilerInput<'d, 'context, 'universe> {
    /// The compiled AFIDL module set providing the wire shapes for canonical
    /// encoding (`agentflow.semantic.ir@1` et al.).
    pub module_set: &'d CompiledModuleSet,
    /// The exact type schema universe the document was authored against.
    pub schema_universe: &'d TypeSchemaUniverse,
    /// The root Canonical Semantic IR document.
    pub document: &'d SemanticIrDocument,
    /// The closed universe of exact SemanticIrDigest subflow targets.
    pub subflows: &'d SubflowIrUniverse,
    /// The immutable contract proof context the resolution snapshot belongs
    /// to (pointer identity is re-verified by the derivation).
    pub proof_context: &'context StaticContractProofContext<'universe>,
    /// The immutable resolution snapshot (fresh resolution already done by
    /// the caller; the compiler core only reads it).
    pub resolution: &'d StaticComputationResolutionSnapshot<'d, 'context, 'universe>,
    /// The exact compiler semantics version pin. Must parse as a canonical
    /// `SpecificationId`; `latest` and unpinned strings fail closed.
    pub semantics_version: &'d str,
    /// The P2 opcode normative sheets — the single machine opcode authority,
    /// validated by `af-spec` on every spec-check run.
    pub sheets: &'d SheetsFile,
}

/// Why the plan could not be built. Every reason names the owning stage so
/// the blocking is machine-traceable, never a bare "failed".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanBlocked {
    reasons: Vec<String>,
}

impl PlanBlocked {
    fn from_stage(stage: crate::Stage) -> Self {
        Self {
            reasons: vec![format!("stage_failed:{}", stage.as_str())],
        }
    }

    /// The blocking reasons, each stable and machine-matchable.
    #[must_use]
    pub fn reasons(&self) -> &[String] {
        &self.reasons
    }
}

/// The plan build outcome. There is no fake `Ready`: an incomplete or
/// failed closure is `Blocked` with explicit reasons.
#[derive(Debug, Clone)]
pub enum PlanBuild {
    Built(PlanCore),
    Blocked(PlanBlocked),
}

/// A machine-defined reason the publish gate stays closed. Compiler success
/// (`PlanBuild::Built`) is explicitly not publishability and not runtime
/// authorization (v6 §14.7; SPEC task §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishBlocker {
    /// The RuntimeObligationTemplate machine schema is not frozen, so a
    /// published plan could not carry its obligations as a normative object.
    RuntimeObligationTemplatesNotFrozen,
    /// The opcode runtime golden corpus is `draft_blocked`
    /// (TODO-ARTIFACT-003); no Reference Interpreter oracle exists yet.
    OpcodeRuntimeGoldenDraftBlocked,
    /// The plan-core wire schema (AFIDL module) is not materialized, so the
    /// builder refuses to claim a stable public ExecutablePlan ABI.
    PlanCoreWireSchemaNotFrozen,
}

impl PublishBlocker {
    /// Stable blocker token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RuntimeObligationTemplatesNotFrozen => {
                "runtime_obligation_template_idl_not_frozen"
            }
            Self::OpcodeRuntimeGoldenDraftBlocked => "opcode_runtime_golden_draft_blocked",
            Self::PlanCoreWireSchemaNotFrozen => "plan_core_wire_schema_not_frozen",
        }
    }
}

/// The immutable, content-addressed core identity of an Executable Plan.
///
/// Construction only through [`compile_static`]. The digest payload is
/// composed exclusively from frozen semantic inputs: the semantic closure
/// digests, the LockGraph digest, the exact semantics version and the
/// component contract pins. SourceMap, diagnostics, build reports and any
/// execution-environment information have no path into it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanCore {
    semantics_version: String,
    semantic_ir_digests: Vec<DigestRefValue>,
    component_pins: Vec<DigestRefValue>,
    lock_graph_digest: af_core::DigestRef,
    digest: af_core::DigestRef,
}

/// Which part of a locked rebuild comparison disagreed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanCoreMismatch {
    SemanticsVersion,
    SemanticClosure,
    ComponentPins,
    LockGraph,
    PlanDigest,
}

impl PlanCore {
    /// The `plan-core` domain digest of the canonical semantic payload.
    #[must_use]
    pub fn digest(&self) -> &af_core::DigestRef {
        &self.digest
    }

    /// The exact semantics version pin the plan was built under.
    #[must_use]
    pub fn semantics_version(&self) -> &str {
        &self.semantics_version
    }

    /// The closed semantic identity: the root document digest plus every
    /// reachable subflow target digest, sorted by digest key.
    #[must_use]
    pub fn semantic_closure(&self) -> &[DigestRefValue] {
        &self.semantic_ir_digests
    }

    /// The exported component contract pins retained by the resolver.
    #[must_use]
    pub fn component_pins(&self) -> &[DigestRefValue] {
        &self.component_pins
    }

    /// The LockGraph digest of the resolved dependency closure.
    #[must_use]
    pub fn lock_graph_digest(&self) -> &af_core::DigestRef {
        &self.lock_graph_digest
    }

    /// The publish gate. Stays closed for every machine-defined reason
    /// listed in [`PublishBlocker`]; there is currently no input that opens
    /// it, because none of the blockers has a frozen machine definition.
    ///
    /// # Errors
    /// Always returns the current blocker list in this phase.
    pub fn publishable(&self) -> Result<(), Vec<PublishBlocker>> {
        Err(vec![
            PublishBlocker::RuntimeObligationTemplatesNotFrozen,
            PublishBlocker::OpcodeRuntimeGoldenDraftBlocked,
            PublishBlocker::PlanCoreWireSchemaNotFrozen,
        ])
    }

    /// Locked rebuild verification: the rebuilt plan must be the exact same
    /// plan. No silent substitution of the semantics version, the semantic
    /// closure, the component pins or the dependency closure is allowed
    /// (v6 §24.2).
    ///
    /// # Errors
    /// [`PlanCoreMismatch`] naming the first differing part.
    pub fn verify_locked_rebuild(&self, rebuilt: &PlanCore) -> Result<(), PlanCoreMismatch> {
        if self.semantics_version != rebuilt.semantics_version {
            return Err(PlanCoreMismatch::SemanticsVersion);
        }
        if self.semantic_ir_digests != rebuilt.semantic_ir_digests {
            return Err(PlanCoreMismatch::SemanticClosure);
        }
        if self.component_pins != rebuilt.component_pins {
            return Err(PlanCoreMismatch::ComponentPins);
        }
        if self.lock_graph_digest != rebuilt.lock_graph_digest {
            return Err(PlanCoreMismatch::LockGraph);
        }
        if self.digest != rebuilt.digest {
            return Err(PlanCoreMismatch::PlanDigest);
        }
        Ok(())
    }
}

/// The deterministic plan-core payload over frozen semantic inputs only.
/// Implementation-defined DRAFT layout (`af-compiler/plan-core-payload@1`
/// edition tag, `\0`-separated digest pins with a count prefix); never
/// serialized to callers and never frozen as a golden format.
fn plan_core_payload(
    semantics_version: &str,
    semantic_ir_digests: &[DigestRefValue],
    lock_graph_digest: &af_core::DigestRef,
    component_pins: &[DigestRefValue],
) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"af-compiler/plan-core-payload@1\x00");
    payload.extend_from_slice(semantics_version.as_bytes());
    payload.push(0);
    payload.extend_from_slice(&u64::to_be_bytes(semantic_ir_digests.len() as u64));
    for digest in semantic_ir_digests {
        push_digest_value(&mut payload, digest);
    }
    payload.extend_from_slice(b"lock-graph\x00");
    payload.extend_from_slice(lock_graph_digest.hex().as_bytes());
    payload.push(0);
    payload.extend_from_slice(&u64::to_be_bytes(component_pins.len() as u64));
    for pin in component_pins {
        push_digest_value(&mut payload, pin);
    }
    payload
}

fn push_digest_value(payload: &mut Vec<u8>, value: &DigestRefValue) {
    payload.extend_from_slice(value.algorithm.as_bytes());
    payload.push(0);
    payload.extend_from_slice(value.domain.as_bytes());
    payload.push(0);
    payload.extend_from_slice(value.hex.as_bytes());
    payload.push(0);
}

/// One plan closure condition (SPEC task §8.1) and the frozen enforcement
/// point its verification rests on. The full table is evaluated on every
/// compile; a condition whose enforcement stage did not run clean blocks
/// the plan instead of being assumed.
#[derive(Debug, Clone, Copy)]
pub struct PlanClosureCondition {
    pub id: &'static str,
    pub requirement: &'static str,
    pub evidence: ClosureEvidence,
}

/// The frozen enforcement-point evidence for a closure condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosureEvidence {
    /// Rejected by the named af-ir Phase 3B validation kind.
    AfIrKind(&'static str),
    /// Rejected by the named af-ir Phase 3C dataflow analysis kind.
    DataflowKind(&'static str),
    /// Structurally inexpressible in the typed Canonical IR model.
    ModelStructure(&'static str),
}

/// The §8.1 plan closure conditions. Each row is machine-checked per
/// compile; the evidence names where the rejection actually lives. The
/// `AfIrKind`/`DataflowKind` rows are only reached when their stages ran
/// clean (the pipeline blocks earlier otherwise); the `ModelStructure` rows
/// hold by typed-model construction on any decoded `SemanticIrDocument`.
pub static PLAN_CLOSURE_CONDITIONS: &[PlanClosureCondition] = &[
    PlanClosureCondition {
        id: "no_unresolved_latest",
        requirement: "no unresolved `latest` semantic reference",
        evidence: ClosureEvidence::AfIrKind(kind::INVALID_SEMANTIC_REF),
    },
    PlanClosureCondition {
        id: "no_unlowered_authoring_block",
        requirement: "no un-lowered authoring block (CallComposite is not expressible)",
        evidence: ClosureEvidence::ModelStructure(
            "closed_13_variant_computation_body_denies_unknown_variants",
        ),
    },
    PlanClosureCondition {
        id: "no_unresolved_semantic_hole",
        requirement: "no unresolved semantic hole (every value slot produced, every schema pinned)",
        evidence: ClosureEvidence::AfIrKind(kind::UNBOUND_VALUE_SLOT),
    },
    PlanClosureCondition {
        id: "no_raw_credential_or_secret",
        requirement: "no raw credential/secret value",
        evidence: ClosureEvidence::ModelStructure("no_secret_or_credential_model_in_canonical_ir"),
    },
    PlanClosureCondition {
        id: "no_worker_or_region_identity",
        requirement: "no worker id / region identity object",
        evidence: ClosureEvidence::ModelStructure(
            "af_ir_static_surface_pins_runtime_object_absence",
        ),
    },
    PlanClosureCondition {
        id: "no_attempt_lease_or_dispatch_fence",
        requirement: "no attempt lease / dispatch fence object",
        evidence: ClosureEvidence::ModelStructure(
            "af_ir_static_surface_pins_runtime_object_absence",
        ),
    },
    PlanClosureCondition {
        id: "no_physical_endpoint_instance",
        requirement: "no physical endpoint instance",
        evidence: ClosureEvidence::ModelStructure(
            "af_ir_static_surface_pins_runtime_object_absence",
        ),
    },
    PlanClosureCondition {
        id: "no_unconstrained_any",
        requirement: "no unconstrained Map<String, Any> escape hatch",
        evidence: ClosureEvidence::ModelStructure("closed_9_primitive_workflow_type_universe"),
    },
    PlanClosureCondition {
        id: "no_presentation_control_influence",
        requirement: "no UI presentation field can influence control semantics",
        evidence: ClosureEvidence::ModelStructure("no_presentation_fields_in_canonical_ir"),
    },
];

/// The full static compile report: every stage's outcome, the diagnostics,
/// the three-state verdicts, the explicit runtime obligations, the verified
/// opcode sheet bindings, the LockGraph and the plan build result.
#[derive(Debug, Clone)]
pub struct CompileReport {
    pub semantics_version: String,
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub verdicts: VerdictTable,
    pub overall: Option<StaticVerdict>,
    pub obligations: Vec<RuntimeObligationTemplate>,
    pub verified_bindings: Vec<VerifiedOpcodeBinding>,
    pub lock_graph: Option<LockGraph>,
    pub plan: PlanBuild,
    pub stages_completed: Vec<crate::Stage>,
}

impl CompileReport {
    /// `true` when every closure condition held and the plan core was built.
    #[must_use]
    pub const fn plan_built(&self) -> bool {
        matches!(self.plan, PlanBuild::Built(_))
    }
}

fn digest_value(reference: &af_core::DigestRef) -> DigestRefValue {
    DigestRefValue {
        algorithm: reference.alg().as_str().to_owned(),
        domain: reference.domain().as_str().to_owned(),
        hex: reference.hex().to_owned(),
    }
}

fn digest_key(value: &DigestRefValue) -> (&str, &str, &str) {
    (&value.algorithm, &value.domain, &value.hex)
}

/// Runs the full static pipeline over the explicit frozen inputs.
#[allow(clippy::too_many_lines)]
pub fn compile_static(input: &CompilerInput<'_, '_, '_>) -> CompileReport {
    let mut diagnostics = Vec::new();
    let mut obligations = Vec::new();
    let mut verified_bindings = Vec::new();
    let mut verdicts = VerdictTable::new();
    let mut overall = None;
    let mut stages_completed = Vec::new();

    // ---- Stage: semantics identity (fail closed) ------------------------
    let semantics_ok = !input.semantics_version.is_empty()
        && af_idl::SpecificationId::parse(input.semantics_version).is_ok();
    if !semantics_ok {
        diagnostics.push(
            CompilerDiagnostic::error(
                code::SEMANTICS_VERSION_REJECTED,
                SemanticLocation::DOCUMENT_ROOT,
                format!(
                    "semantics version {:?} is not an exact pinned SpecificationId",
                    input.semantics_version
                ),
            )
            .with_note("unpinned or `latest` semantics fail closed (v6 §24.2)"),
        );
        return blocked_report(
            input.semantics_version,
            diagnostics,
            verdicts,
            overall,
            obligations,
            verified_bindings,
            None,
            crate::Stage::SemanticsIdentity,
            stages_completed,
        );
    }
    stages_completed.push(crate::Stage::SemanticsIdentity);

    // ---- Stage: canonical validation (authoritative af-ir check) --------
    let checked = match input.document.check(input.schema_universe) {
        Ok(checked) => checked,
        Err(error) => {
            diagnostics.push(CompilerDiagnostic::error(
                code::IR_VALIDATION_FAILED,
                SemanticLocation::DOCUMENT_ROOT,
                format!("{}: {}", error.kind(), error),
            ));
            return blocked_report(
                input.semantics_version,
                diagnostics,
                verdicts,
                overall,
                obligations,
                verified_bindings,
                None,
                crate::Stage::CanonicalValidation,
                stages_completed,
            );
        }
    };
    stages_completed.push(crate::Stage::CanonicalValidation);

    // ---- Stage: scoped typed dataflow (Phase 3C) ------------------------
    if let Err(error) = checked.analyze_dataflow() {
        diagnostics.push(CompilerDiagnostic::error(
            code::DATAFLOW_FAILED,
            SemanticLocation::DOCUMENT_ROOT,
            format!("{}: {}", error.kind(), error),
        ));
        return blocked_report(
            input.semantics_version,
            diagnostics,
            verdicts,
            overall,
            obligations,
            verified_bindings,
            None,
            crate::Stage::ScopedDataflow,
            stages_completed,
        );
    }
    stages_completed.push(crate::Stage::ScopedDataflow);

    // ---- Stage: resolution (leaves + control derivation) ----------------
    let mut resolution_failed = false;
    for computation in &input.document.computations {
        if !matches!(
            &computation.body,
            ComputationBody::Invoke(_)
                | ComputationBody::Await(_)
                | ComputationBody::CallSubflow(_)
        ) {
            continue;
        }
        match resolve_computation_leaf(&checked, computation.id, input.resolution) {
            Ok(leaf) => {
                verdicts.push((
                    computation.id,
                    StaticVerdict::from_leaf_verdict(leaf.proof().overall()),
                ));
                let location =
                    SemanticLocation::computation(computation.id, computation.body.case_name());
                for dimension in leaf.proof().dimensions() {
                    if let Some(template) =
                        RuntimeObligationTemplate::from_leaf_dimension(dimension, location)
                    {
                        obligations.push(template);
                    }
                }
            }
            Err(error) => {
                resolution_failed = true;
                diagnostics.push(CompilerDiagnostic::error(
                    code::LEAF_RESOLUTION_FAILED,
                    SemanticLocation::computation(computation.id, computation.body.case_name()),
                    error.to_string(),
                ));
            }
        }
    }
    match derive_workflow_contract_summary(&checked, input.resolution, input.proof_context) {
        Ok(summary) => {
            overall = Some(StaticVerdict::from_leaf_verdict(summary.overall()));
            for inherited in summary.root().inherited_obligations() {
                let opcode = input
                    .document
                    .computations
                    .iter()
                    .find(|computation| computation.id == inherited.source_node())
                    .map(|computation| computation.body.case_name());
                let location = SemanticLocation {
                    computation: Some(inherited.source_node()),
                    opcode,
                };
                obligations.push(RuntimeObligationTemplate::from_inherited_control(
                    inherited, location,
                ));
            }
        }
        Err(error) => {
            resolution_failed = true;
            diagnostics.push(CompilerDiagnostic::error(
                code::CONTROL_DERIVATION_FAILED,
                SemanticLocation::DOCUMENT_ROOT,
                error.to_string(),
            ));
        }
    }
    if resolution_failed {
        return blocked_report(
            input.semantics_version,
            diagnostics,
            verdicts,
            overall,
            obligations,
            verified_bindings,
            None,
            crate::Stage::Resolution,
            stages_completed,
        );
    }
    stages_completed.push(crate::Stage::Resolution);

    // ---- Stage: opcode sheet closure (P2 machine authority) -------------
    let sheet_outcome = opcode_sheet_closure(input.document, input.sheets, true);
    let sheet_errors = sheet_outcome
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error);
    diagnostics.extend(sheet_outcome.diagnostics);
    obligations.extend(sheet_outcome.obligations);
    verified_bindings.extend(sheet_outcome.verified);
    if sheet_errors {
        return blocked_report(
            input.semantics_version,
            diagnostics,
            verdicts,
            overall,
            obligations,
            verified_bindings,
            None,
            crate::Stage::OpcodeSheets,
            stages_completed,
        );
    }
    if !obligations.is_empty() {
        diagnostics.push(CompilerDiagnostic::obligation(
            code::RUNTIME_OBLIGATIONS_PRESENT,
            SemanticLocation::DOCUMENT_ROOT,
            format!(
                "{} explicit runtime obligation(s); compiler success is not runtime authorization",
                obligations.len()
            ),
        ));
    }
    stages_completed.push(crate::Stage::OpcodeSheets);

    // ---- Stage: plan identity (LockGraph + PlanCore) --------------------
    let graph = match LockGraph::build(input.resolution) {
        Ok(graph) => graph,
        Err(failure) => {
            diagnostics.push(CompilerDiagnostic::error(
                failure.code(),
                SemanticLocation::DOCUMENT_ROOT,
                format!("{failure:?}"),
            ));
            return blocked_report(
                input.semantics_version,
                diagnostics,
                verdicts,
                overall,
                obligations,
                verified_bindings,
                None,
                crate::Stage::PlanIdentity,
                stages_completed,
            );
        }
    };

    // Plan closure: the root document digest plus exactly the subflow
    // targets reachable from the document's own CALL_SUBFLOW contract pins.
    let root_digest = match input.document.digest(input.module_set) {
        Ok(digest) => digest_value(&digest),
        Err(error) => {
            diagnostics.push(CompilerDiagnostic::error(
                code::PLAN_BLOCKED,
                SemanticLocation::DOCUMENT_ROOT,
                format!("root document digest failed: {error}"),
            ));
            return blocked_report(
                input.semantics_version,
                diagnostics,
                verdicts,
                overall,
                obligations,
                verified_bindings,
                Some(graph),
                crate::Stage::PlanIdentity,
                stages_completed,
            );
        }
    };
    let mut closure = vec![root_digest];
    let mut queue = declared_subflow_pins(input.document);
    let mut seen: Vec<DigestRefValue> = Vec::new();
    while let Some(pin) = queue.pop() {
        if seen
            .iter()
            .any(|entry| digest_key(entry) == digest_key(&pin))
        {
            continue;
        }
        let Some(edge) = graph
            .edges()
            .iter()
            .find(|edge| digest_key(&edge.target) == digest_key(&pin))
        else {
            diagnostics.push(CompilerDiagnostic::error(
                code::LOCK_GRAPH_FAILED,
                SemanticLocation::DOCUMENT_ROOT,
                format!("declared subflow pin {} is not a resolved target", pin.hex),
            ));
            return blocked_report(
                input.semantics_version,
                diagnostics,
                verdicts,
                overall,
                obligations,
                verified_bindings,
                Some(graph),
                crate::Stage::PlanIdentity,
                stages_completed,
            );
        };
        seen.push(pin);
        closure.push(edge.target.clone());
        queue.extend(edge.dependencies.iter().cloned());
    }
    closure.sort_by(|left, right| digest_key(left).cmp(&digest_key(right)));
    closure.dedup_by(|left, right| digest_key(left) == digest_key(right));

    // Every plan closure condition must hold with its named evidence. A
    // kind-backed row is verified only when its enforcement stage actually
    // ran clean in this compile; structural rows hold by typed-model
    // construction on any decoded document.
    for condition in PLAN_CLOSURE_CONDITIONS {
        let verified = match condition.evidence {
            ClosureEvidence::ModelStructure(_) => true,
            ClosureEvidence::AfIrKind(_) => {
                stages_completed.contains(&crate::Stage::CanonicalValidation)
            }
            ClosureEvidence::DataflowKind(_) => {
                stages_completed.contains(&crate::Stage::ScopedDataflow)
            }
        };
        if !verified {
            diagnostics.push(CompilerDiagnostic::error(
                code::PLAN_BLOCKED,
                SemanticLocation::DOCUMENT_ROOT,
                format!("closure condition {} not proven", condition.id),
            ));
            return blocked_report(
                input.semantics_version,
                diagnostics,
                verdicts,
                overall,
                obligations,
                verified_bindings,
                Some(graph),
                crate::Stage::PlanIdentity,
                stages_completed,
            );
        }
    }

    let component_pins = input.resolution.component_contract_pins();
    let plan_core_digest = af_core::DigestRef::compute(
        af_core::DigestDomain::PlanCore,
        &plan_core_payload(
            input.semantics_version,
            &closure,
            graph.digest(),
            &component_pins,
        ),
    );
    let plan_core = PlanCore {
        semantics_version: input.semantics_version.to_owned(),
        semantic_ir_digests: closure,
        component_pins,
        lock_graph_digest: graph.digest().clone(),
        digest: plan_core_digest,
    };
    stages_completed.push(crate::Stage::PlanIdentity);

    CompileReport {
        semantics_version: input.semantics_version.to_owned(),
        diagnostics,
        verdicts,
        overall,
        obligations,
        verified_bindings,
        lock_graph: Some(graph),
        plan: PlanBuild::Built(plan_core),
        stages_completed,
    }
}

/// The digests of the subflow-kind contract pins this document actually
/// uses in CALL_SUBFLOW computations — the plan closure starts here, not
/// from the whole contract table.
fn declared_subflow_pins(document: &SemanticIrDocument) -> Vec<DigestRefValue> {
    let mut pins = Vec::new();
    for computation in &document.computations {
        if let ComputationBody::CallSubflow(body) = &computation.body {
            if let Some(entry) = document
                .contracts
                .iter()
                .find(|entry| entry.id == body.contract)
            {
                pins.push(entry.digest.clone());
            }
        }
    }
    pins
}

#[allow(clippy::too_many_arguments)]
fn blocked_report(
    semantics_version: &str,
    mut diagnostics: Vec<CompilerDiagnostic>,
    verdicts: VerdictTable,
    overall: Option<StaticVerdict>,
    obligations: Vec<RuntimeObligationTemplate>,
    verified_bindings: Vec<VerifiedOpcodeBinding>,
    lock_graph: Option<LockGraph>,
    failed_stage: crate::Stage,
    stages_completed: Vec<crate::Stage>,
) -> CompileReport {
    diagnostics.push(CompilerDiagnostic::error(
        code::PLAN_BLOCKED,
        SemanticLocation::DOCUMENT_ROOT,
        format!("plan blocked at stage {}", failed_stage.as_str()),
    ));
    CompileReport {
        semantics_version: semantics_version.to_owned(),
        diagnostics,
        verdicts,
        overall,
        obligations,
        verified_bindings,
        lock_graph,
        plan: PlanBuild::Blocked(PlanBlocked::from_stage(failed_stage)),
        stages_completed,
    }
}
