//! End-to-end tests for the static compiler pipeline (`af_compiler::
//! compile_static`): positive builds, negative rejections with independent
//! frozen expectations, metamorphic digest relations and corpus sweeps.
//!
//! Expectations come from frozen artifacts only — the af-ir negative
//! corpora (independently generated), the P2 opcode sheets, and the frozen
//! semantics version — never from the compiler under test.

use std::path::PathBuf;

use af_compiler::{CompileReport, CompilerInput, PlanBuild, PublishBlocker, Severity};
use af_computation::{
    ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION, StaticComputationResolutionSnapshotBuilder,
};
use af_contract::{
    ComponentContract, ComponentIdentity, EffectFlowPartition, RecoveryActionBinding,
    RecoveryUsageBinding, RelationSnapshots, StaticContractProofContext, check_contract,
    component_contract_digest,
};
use af_effect::{EffectCatalogUniverse, EffectRow, EffectSignature};
use af_execution::ExecutionUniverses;
use af_failure::FailureRow;
use af_flow::{
    FlowCatalogs, InformationFlowContract, InstructionAuthority, StaticInformationSummary,
};
use af_idl::{CompiledModuleSet, compile_module_set};
use af_ir::{SemanticIrDocument, SubflowIrUniverse};
use af_recovery::{RecoveryContract, RecoveryOperationUniverse, ReplaySemantics};
use af_resource::ResourceTypeUniverse;
use af_semantic::TypeSchemaUniverse;
use af_spec::opcodes::SheetsFile;
use af_usage::UsageMeterUniverse;

// ---------------------------------------------------------------------------
// Frozen-input harness (mirrors the af-computation test context assembly).
// ---------------------------------------------------------------------------

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The frozen corpus fixture data schema (`agentflow.test.semantic@1`) that
/// the negative corpora pin with exact TypeSchemaDigests.
fn fixture_schema_module() -> String {
    std::fs::read_to_string(
        repo_root().join("spec/conformance/semantic-core/schema-universe.afidl"),
    )
    .unwrap()
}

fn modules() -> CompiledModuleSet {
    let sources = [
        "core/machine-primitives.afidl",
        "specification-registry.afidl",
        "semantic-core.afidl",
        "semantic-ir.afidl",
        "effect-signature.afidl",
        "failure-row.afidl",
        "resource-requirement.afidl",
        "information-flow.afidl",
        "usage-signature.afidl",
        "cost-projection.afidl",
        "recovery-contract.afidl",
        "execution-requirements.afidl",
        "component-contract.afidl",
        "effect-resource-compatibility.afidl",
        "recovery-usage-coverage.afidl",
        "flow-execution-relation.afidl",
    ]
    .into_iter()
    .map(|relative| {
        let path = format!("spec/idl/{relative}");
        let source = std::fs::read_to_string(repo_root().join(&path))
            .unwrap_or_else(|error| panic!("missing module {path}: {error}"));
        (path, source)
    })
    .collect::<Vec<_>>();
    compile_module_set(&sources).unwrap()
}

struct Harness {
    modules: CompiledModuleSet,
    schemas: TypeSchemaUniverse,
    effects: EffectCatalogUniverse,
    resources: ResourceTypeUniverse,
    flow: FlowCatalogs,
    usage: UsageMeterUniverse,
    recovery: RecoveryOperationUniverse,
    execution: ExecutionUniverses,
    relations: RelationSnapshots,
}

impl Harness {
    fn new() -> Self {
        let modules = modules();
        let mut schemas = TypeSchemaUniverse::new();
        let mut resources = ResourceTypeUniverse::new();
        for module in modules.modules() {
            schemas.insert_compiled(module).unwrap();
            resources.insert_compiled(module).unwrap();
        }
        let fixture = af_idl::compile(&fixture_schema_module()).unwrap();
        schemas.insert_compiled(&fixture).unwrap();
        resources.insert_compiled(&fixture).unwrap();
        Self {
            modules,
            schemas,
            effects: EffectCatalogUniverse::new(),
            resources,
            flow: FlowCatalogs::new(),
            usage: UsageMeterUniverse::new(),
            recovery: RecoveryOperationUniverse::new(),
            execution: ExecutionUniverses::default(),
            relations: RelationSnapshots::default(),
        }
    }

    fn view(&self) -> StaticContractProofContext<'_> {
        StaticContractProofContext {
            modules: &self.modules,
            schema_universe: &self.schemas,
            effects: &self.effects,
            resources: &self.resources,
            flow: &self.flow,
            usage_meters: &self.usage,
            recovery: &self.recovery,
            execution: &self.execution,
            relations: &self.relations,
        }
    }

    /// The exact `TypeSchemaRef` of a schema materialized in the frozen
    /// AFIDL modules or the corpus fixture universe.
    fn core_schema_ref(&self, qualified: &str) -> af_semantic::TypeSchemaRef {
        self.schemas
            .get(qualified)
            .unwrap_or_else(|| panic!("schema {qualified} not in the frozen modules"))
            .reference()
    }
}

fn empty_contract() -> ComponentContract {
    ComponentContract {
        component_identity: ComponentIdentity {
            catalog: "agentflow.components@1".into(),
            name: "acme.transform".into(),
        },
        inputs: vec![],
        outputs: vec![],
        failures: FailureRow::empty(),
        effects: EffectSignature {
            row: EffectRow::Closed(vec![]),
        },
        resources: af_resource::ResourceRequirementRow::empty(),
        information_flow: InformationFlowContract {
            confidentiality_restrictions: vec![],
            summary: StaticInformationSummary {
                sources: vec![],
                taints: vec![],
                instruction_authority: InstructionAuthority::None,
                influence_unknown: false,
            },
            flow_constraints: vec![],
        },
        usage: af_usage::UsageSignature::empty(),
        recovery: RecoveryContract {
            replay_semantics: ReplaySemantics::Recompute,
            effect_recovery_clauses: vec![],
        },
        execution: af_execution::ExecutionRequirements::empty(),
        effect_flow_partitions: Vec::<EffectFlowPartition>::new(),
        recovery_action_bindings: Vec::<RecoveryActionBinding>::new(),
        recovery_usage_bindings: Vec::<RecoveryUsageBinding>::new(),
    }
}

fn sheets() -> SheetsFile {
    let path = repo_root().join("spec/tables/opcode-normative-sheets.json");
    let text = std::fs::read_to_string(path).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// The minimal valid workflow: SEQUENCE → SCOPE → COMPENSATION_SCOPE → AWAIT.
fn minimal_document(signal: &af_semantic::TypeSchemaRef) -> SemanticIrDocument {
    let user_ref_json = format!(
        r#"{{"specification_id": {:?}, "type_name": {:?}, "schema_digest":
           {{"algorithm": "sha256", "domain": "type-schema", "hex": {:?}}}}}"#,
        signal.specification_id, signal.type_name, signal.schema_digest.hex
    );
    let template = r#"
        {
          "semantic_refs": [],
          "types": [
            {"id": 1, "body": {"primitive": "int64"}},
            {"id": 2, "body": {"primitive": "bool"}}
          ],
          "values": [
            {"id": 1, "type": 1},
            {"id": 2, "type": 2}
          ],
          "expressions": [
            {"id": 1, "result_type": 1, "body": {"value_slot": 1}},
            {"id": 2, "result_type": 2, "body": {"value_slot": 2}}
          ],
          "resources": [],
          "contracts": [],
          "run_parameters": [
            {"id": 1, "name": "limit", "type": 1, "value_slot": 1},
            {"id": 2, "name": "flag", "type": 2, "value_slot": 2}
          ],
          "workflow_outputs": [
            {"name": "done", "expression": 2}
          ],
          "computations": [
            {"id": 1, "outputs": [], "body": {"sequence": {"children": [2]}}},
            {"id": 2, "outputs": [], "body": {"scope": {"child": 3, "resources": []}}},
            {"id": 3, "outputs": [], "body": {"compensation_scope": {"child": 4}}},
            {"id": 4, "outputs": [], "body": {"await": {
                "signal_type": USER_REF_PLACEHOLDER,
                "correlation": 1}}}
          ],
          "root": 1
        }
        "#;
    let source = template.replace("USER_REF_PLACEHOLDER", &user_ref_json);
    serde_json::from_str(&source).expect("minimal document deserializes")
}

/// The per-test environment. The proof context, the resolution snapshot and
/// the compiler input must be built from ONE context object per compile:
/// the derivation re-verifies pointer identity, so a helper that minted a
/// second view would fail every compile by construction.
struct Env {
    harness: Harness,
    sheet_file: SheetsFile,
}

impl Env {
    fn new() -> Self {
        Self {
            harness: Harness::new(),
            sheet_file: sheets(),
        }
    }

    /// Runs the pipeline over `document` with an empty subflow universe and
    /// the frozen semantics version, all tied to one proof context.
    fn run(&self, document: &SemanticIrDocument) -> CompileReport {
        self.run_full(
            document,
            &SubflowIrUniverse::new(),
            &self.sheet_file,
            ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION,
        )
    }

    /// Runs the pipeline with an explicit subflow universe, sheet file and
    /// semantics version — all tied to one freshly minted proof context.
    fn run_full(
        &self,
        document: &SemanticIrDocument,
        subflows: &SubflowIrUniverse,
        sheet_file: &SheetsFile,
        semantics_version: &str,
    ) -> CompileReport {
        let context = self.harness.view();
        let snapshot = StaticComputationResolutionSnapshotBuilder::new(&context, subflows).build();
        let input = CompilerInput {
            module_set: &self.harness.modules,
            schema_universe: &self.harness.schemas,
            document,
            subflows,
            proof_context: &context,
            resolution: &snapshot,
            semantics_version,
            sheets: sheet_file,
        };
        af_compiler::compile_static(&input)
    }
}

fn report_has_code(report: &CompileReport, token: &str) -> bool {
    report
        .diagnostics
        .iter()
        .any(|diagnostic| diagnostic.message.contains(token) || diagnostic.code == token)
}

fn built_plan(report: &CompileReport) -> &af_compiler::PlanCore {
    let PlanBuild::Built(plan) = &report.plan else {
        panic!(
            "plan must build; diagnostics: {:?}",
            report
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.clone())
                .collect::<Vec<_>>()
        );
    };
    plan
}

// ---------------------------------------------------------------------------
// Positive pipeline.
// ---------------------------------------------------------------------------

#[test]
fn the_minimal_document_builds_a_plan_core() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let document = minimal_document(&signal);

    let report = env.run(&document);

    let plan = built_plan(&report);
    assert_eq!(
        plan.semantics_version(),
        ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION
    );
    assert_eq!(plan.digest().hex().len(), 64);
    assert_eq!(plan.digest().domain().as_str(), "plan-core");
    assert_eq!(plan.semantic_closure().len(), 1, "no subflow targets");
    assert!(plan.component_pins().is_empty());
    let lock_graph = report.lock_graph.as_ref().unwrap();
    assert!(lock_graph.edges().is_empty());

    // All six identifiable stages ran, in order.
    let expected_stages = [
        af_compiler::Stage::SemanticsIdentity,
        af_compiler::Stage::CanonicalValidation,
        af_compiler::Stage::ScopedDataflow,
        af_compiler::Stage::Resolution,
        af_compiler::Stage::OpcodeSheets,
        af_compiler::Stage::PlanIdentity,
    ];
    assert_eq!(report.stages_completed, expected_stages);

    // The AWAIT leaf got a three-state verdict.
    assert_eq!(report.verdicts.len(), 1);
    assert!(report.overall.is_some());

    // Runtime obligations are explicit and the RUNTIME_OBLIGATION severity
    // is used (v6 §14.8).
    assert!(
        !report.obligations.is_empty(),
        "await/scope/sequence runtime invariants must surface as obligations"
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::RuntimeObligation)
    );

    // Static sheet bindings for the used opcodes were verified.
    let verified_ids: Vec<&str> = report
        .verified_bindings
        .iter()
        .map(|binding| binding.invariant_id)
        .collect();
    assert!(verified_ids.contains(&"await.inv.no-implicit-timeout"));
    assert!(verified_ids.contains(&"scope.inv.no-detach"));
    assert!(verified_ids.contains(&"sequence.inv.order-not-resorted"));

    // Compiler success is not publishability: the gate stays closed.
    let blockers = plan.publishable().unwrap_err();
    assert_eq!(blockers.len(), 3);
    assert!(blockers.contains(&PublishBlocker::RuntimeObligationTemplatesNotFrozen));
    assert!(blockers.contains(&PublishBlocker::OpcodeRuntimeGoldenDraftBlocked));
    assert!(blockers.contains(&PublishBlocker::PlanCoreWireSchemaNotFrozen));
}

#[test]
fn recompiling_the_same_frozen_inputs_rebuilds_the_same_plan() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let document = minimal_document(&signal);

    let first = env.run(&document);
    let second = env.run(&document);

    let first_plan = built_plan(&first);
    let second_plan = built_plan(&second);
    assert_eq!(first_plan.digest(), second_plan.digest());
    first_plan
        .verify_locked_rebuild(second_plan)
        .expect("locked rebuild of identical inputs must verify");
}

// ---------------------------------------------------------------------------
// Metamorphic relations (v6 §14.3; SPEC task §10.3).
// ---------------------------------------------------------------------------

#[test]
fn table_order_and_source_order_do_not_change_the_plan_digest() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let document = minimal_document(&signal);
    // Presentation-only permutation: the same tables in a different source
    // order. Canonical ordering (af-ir) is the semantic identity, so the
    // digest must not move.
    let mut permuted = minimal_document(&signal);
    permuted.types.reverse();
    permuted.values.reverse();
    permuted.expressions.reverse();
    permuted.computations.reverse();
    assert_ne!(document.types, permuted.types);

    let direct = env.run(&document);
    let reordered = env.run(&permuted);

    let direct_plan = built_plan(&direct);
    let reordered_plan = built_plan(&reordered);
    assert_eq!(
        direct_plan.digest(),
        reordered_plan.digest(),
        "presentation-only reordering changed the semantic digest"
    );
}

#[test]
fn a_semantic_field_change_changes_the_plan_digest() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let document = minimal_document(&signal);
    // Semantic change: the AWAIT correlation expression (a frozen typed
    // dataflow field) is moved from the int64 parameter expression to the
    // bool one.
    let mut changed = minimal_document(&signal);
    let computation = changed
        .computations
        .iter_mut()
        .find(|computation| computation.id.raw() == 4)
        .unwrap();
    let af_ir::ComputationBody::Await(await_body) = &mut computation.body else {
        panic!("computation 4 is the await");
    };
    await_body.correlation = af_semantic::ExpressionId::from_raw(2);

    let direct = env.run(&document);
    let changed_report = env.run(&changed);

    let direct_plan = built_plan(&direct);
    let changed_plan = built_plan(&changed_report);
    assert_ne!(
        direct_plan.digest(),
        changed_plan.digest(),
        "a frozen semantic field changed without changing the digest"
    );
    direct_plan
        .verify_locked_rebuild(changed_plan)
        .expect_err("a substituted semantic closure must fail the locked rebuild");
}

// ---------------------------------------------------------------------------
// Negative: unrepresentable non-semantic objects (entry gate).
// ---------------------------------------------------------------------------

#[test]
fn authoring_and_runtime_opcodes_are_unrepresentable() {
    // call_composite is authoring-only and must be lowered before this
    // layer; there is no 14th opcode. The typed model denies both.
    for body in [r#"{"call_composite": {}}"#, r#"{"trigger": {}}"#] {
        let parsed: Result<af_ir::ComputationBody, _> = serde_json::from_str(body);
        assert!(parsed.is_err(), "{body} must not be representable");
    }
}

#[test]
fn presentation_and_runtime_fields_are_unrepresentable() {
    // An extra top-level field (mutable editor state) is denied.
    let with_state: Result<SemanticIrDocument, _> =
        serde_json::from_str(r#"{"semantic_refs": [], "editor_state": {}, "root": 1}"#);
    assert!(with_state.is_err());
    // An AWAIT body cannot carry an implicit timeout.
    let with_timeout: Result<af_ir::ComputationBody, _> = serde_json::from_str(
        r#"{"await": {"signal_type": {"specification_id": "x@1", "type_name": "T",
           "schema_digest": {"algorithm": "sha256", "domain": "type-schema", "hex": "0"}},
           "correlation": 1, "timeout": {"micros": 5}}}"#,
    );
    assert!(with_timeout.is_err());
}

// ---------------------------------------------------------------------------
// Negative: frozen rejections through the full pipeline.
// ---------------------------------------------------------------------------

#[test]
fn an_unresolved_latest_semantic_reference_fails_closed() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let mut document = minimal_document(&signal);
    document.semantic_refs = vec![af_ir::SemanticVersionRef {
        specification_id: "agentflow.kernel@latest".into(),
    }];

    let report = env.run(&document);
    assert!(!report.plan_built());
    assert!(report_has_code(&report, "invalid_semantic_ref"));
    let PlanBuild::Blocked(blocked) = &report.plan else {
        panic!("plan must be blocked");
    };
    assert!(
        blocked
            .reasons()
            .iter()
            .any(|reason| reason == "stage_failed:canonical_validation"),
        "blocking must name its stage: {:?}",
        blocked.reasons()
    );
}

#[test]
fn an_unresolvable_schema_pin_fails_closed() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let mut document = minimal_document(&signal);
    let computation = document
        .computations
        .iter_mut()
        .find(|computation| computation.id.raw() == 4)
        .unwrap();
    let af_ir::ComputationBody::Await(await_body) = &mut computation.body else {
        panic!("computation 4 is the await");
    };
    await_body.signal_type.schema_digest.hex = "1".repeat(64);

    let report = env.run(&document);
    assert!(!report.plan_built());
    assert!(report_has_code(&report, "type_schema_digest_mismatch"));
}

#[test]
fn an_unsupported_semantics_version_fails_closed() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let document = minimal_document(&signal);

    for bad in ["", "latest", "agentflow.kernel@latest", "not-a-version"] {
        let report = env.run_full(&document, &SubflowIrUniverse::new(), &env.sheet_file, bad);
        assert!(
            !report.plan_built(),
            "semantics version {bad:?} must fail closed"
        );
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == af_compiler::code::SEMANTICS_VERSION_REJECTED)
        );
    }
}

#[test]
fn opcode_sheet_identity_drift_is_detected() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let document = minimal_document(&signal);

    // Machine-spec fault: the AWAIT sheet claims the wrong frozen case
    // number. The compiler must catch the drift against the compiled
    // object, not trust either side.
    let path = repo_root().join("spec/tables/opcode-normative-sheets.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for sheet in value["sheets"].as_array_mut().unwrap() {
        if sheet["opcode"] == "await" {
            sheet["case_no"] = serde_json::json!(9);
        }
    }
    let drifted: SheetsFile = serde_json::from_value(value).unwrap();

    let report = env.run_full(
        &document,
        &SubflowIrUniverse::new(),
        &drifted,
        ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION,
    );
    assert!(!report.plan_built());
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == af_compiler::code::OPCODE_SHEET_IDENTITY_MISMATCH)
    );
}

#[test]
fn every_static_sheet_binding_resolves_in_the_real_artifact() {
    let env = Env::new();
    let bindings = af_compiler::sheets::static_invariant_bindings();
    assert_eq!(bindings.len(), 12);
    for binding in bindings {
        let sheet = env
            .sheet_file
            .sheets
            .iter()
            .find(|sheet| sheet.opcode == binding.opcode)
            .unwrap_or_else(|| panic!("binding opcode {} has no sheet", binding.opcode));
        assert!(
            sheet
                .invariants
                .iter()
                .any(|invariant| invariant.invariant_id == binding.invariant_id),
            "binding {} does not resolve in the sheets artifact",
            binding.invariant_id
        );
    }
    // And the partition is total: every sheet invariant is either statically
    // bound here or constructible as a runtime obligation from the artifact
    // itself — nothing is silently dropped.
    for sheet in &env.sheet_file.sheets {
        for invariant in &sheet.invariants {
            let bound = bindings.iter().any(|binding| {
                binding.opcode == sheet.opcode && binding.invariant_id == invariant.invariant_id
            });
            if !bound {
                let template = af_compiler::RuntimeObligationTemplate::from_sheet_invariant(
                    af_compiler::SemanticLocation::DOCUMENT_ROOT,
                    &sheet.opcode,
                    &invariant.invariant_id,
                    &invariant.source,
                    &invariant.statement,
                );
                assert!(matches!(
                    template.source,
                    af_compiler::ObligationSource::OpcodeSheetInvariant { .. }
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Negative corpus sweeps (independent frozen expectations).
// ---------------------------------------------------------------------------

#[test]
fn every_semantic_ir_negative_corpus_case_is_blocked_with_its_frozen_kind() {
    let env = Env::new();
    let corpus_path =
        repo_root().join("spec/conformance/semantic-ir/negative/semantic-ir-negative.json");
    let corpus: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(corpus_path).unwrap()).unwrap();

    let cases = corpus["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let mut checked = 0usize;
    for case in cases {
        let case_id = case["case_id"].as_str().unwrap();
        if case["rejected_at"].as_str() == Some("deserialize") {
            // The typed model itself must deny the document (e.g. a parent
            // Cancelled matcher): decode failure IS the expected outcome.
            assert!(
                serde_json::from_value::<SemanticIrDocument>(case["document"].clone()).is_err(),
                "case {case_id} was expected to fail deserialization"
            );
            continue;
        }
        let document: SemanticIrDocument = serde_json::from_value(case["document"].clone())
            .unwrap_or_else(|error| {
                panic!("corpus case {case_id} no longer decodes against the typed model: {error}")
            });
        let report = env.run(&document);
        let expected_kind = case["error_kind"].as_str().unwrap_or_default();
        if expected_kind.is_empty() {
            continue;
        }
        assert!(
            !report.plan_built(),
            "case {case_id} must not produce a plan"
        );
        assert!(
            report_has_code(&report, expected_kind),
            "case {case_id}: expected kind {expected_kind} in diagnostics, got {:?}",
            report
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.message.clone())
                .collect::<Vec<_>>()
        );
        checked += 1;
    }
    assert!(checked > 50, "the sweep must actually exercise the corpus");
}

#[test]
fn every_dataflow_negative_corpus_case_is_blocked_at_the_dataflow_stage() {
    let env = Env::new();
    let corpus_path = repo_root()
        .join("spec/conformance/semantic-dataflow/negative/semantic-dataflow-negative.json");
    let corpus: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(corpus_path).unwrap()).unwrap();

    let cases = corpus["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for case in cases {
        let case_id = case["case_id"].as_str().unwrap();
        if case["rejected_at"].as_str() == Some("deserialize") {
            assert!(
                serde_json::from_value::<SemanticIrDocument>(case["document"].clone()).is_err(),
                "case {case_id} was expected to fail deserialization"
            );
            continue;
        }
        let document: SemanticIrDocument = serde_json::from_value(case["document"].clone())
            .unwrap_or_else(|error| panic!("corpus case {case_id} does not decode: {error}"));
        let report = env.run(&document);
        assert!(
            !report.plan_built(),
            "case {case_id} must not produce a plan"
        );
        let expected_kind = case["error_kind"].as_str().unwrap_or_default();
        if case["rejected_at"].as_str() == Some("dataflow") {
            assert!(
                report
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.code == af_compiler::code::DATAFLOW_FAILED),
                "case {case_id}: expected a dataflow-stage diagnostic"
            );
            if !expected_kind.is_empty() {
                assert!(
                    report_has_code(&report, expected_kind),
                    "case {case_id}: expected kind {expected_kind}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Subflow dependency closure: content addressing and substitution.
// ---------------------------------------------------------------------------

fn invoke_document(contract_digest: &af_semantic::DigestRefValue) -> SemanticIrDocument {
    let digest_json = serde_json::to_string(contract_digest).unwrap();
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [],
          "values": [],
          "expressions": [],
          "resources": [],
          "contracts": [
            {{"id": 1, "kind": "component", "digest": {digest_json}}}
          ],
          "run_parameters": [],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"invoke": {{
                "contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#
    );
    serde_json::from_str(&source).unwrap()
}

fn call_subflow_document(target_digest: &af_semantic::DigestRefValue) -> SemanticIrDocument {
    let digest_json = serde_json::to_string(target_digest).unwrap();
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [],
          "values": [],
          "expressions": [],
          "resources": [],
          "contracts": [
            {{"id": 1, "kind": "subflow", "digest": {digest_json}}}
          ],
          "run_parameters": [],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"call_subflow": {{
                "contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#
    );
    serde_json::from_str(&source).unwrap()
}

fn digest_of_checked(
    checked: &af_contract::CheckedComponentContract<'_, '_>,
    context: &StaticContractProofContext<'_>,
) -> af_semantic::DigestRefValue {
    let digest = component_contract_digest(checked, context).unwrap();
    af_semantic::DigestRefValue {
        algorithm: digest.alg().as_str().into(),
        domain: digest.domain().as_str().into(),
        hex: digest.hex().into(),
    }
}

#[test]
fn the_subflow_dependency_closure_is_content_addressed_and_detects_substitution() {
    let env = Env::new();
    let context = env.harness.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let contract_digest = digest_of_checked(&checked, &context);

    // Target A: a single INVOKE leaf against the empty contract.
    let document_a = invoke_document(&contract_digest);
    let mut universe = SubflowIrUniverse::new();
    let digest_a = universe
        .insert(
            &document_a.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();

    // The dependent plan document B: one CALL_SUBFLOW to A.
    let document_b = call_subflow_document(&digest_a);
    let digest_b = universe
        .insert(
            &document_b.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();

    let snapshot = StaticComputationResolutionSnapshotBuilder::new(&context, &universe)
        .component(&checked)
        .unwrap()
        .subflow_export(&digest_a, &checked)
        .unwrap()
        .build();
    let input = CompilerInput {
        module_set: &env.harness.modules,
        schema_universe: &env.harness.schemas,
        document: &document_b,
        subflows: &universe,
        proof_context: &context,
        resolution: &snapshot,
        semantics_version: ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION,
        sheets: &env.sheet_file,
    };
    let report_b = af_compiler::compile_static(&input);
    let duplicate_plan = built_plan(&report_b);
    // The plan closure is exactly {B, A}; the lock graph resolves both
    // universe targets: B depends on A, A has no dependencies.
    assert_eq!(duplicate_plan.semantic_closure().len(), 2);
    let graph = report_b.lock_graph.as_ref().unwrap();
    assert_eq!(graph.edges().len(), 2);
    let edge_b = graph
        .edges()
        .iter()
        .find(|edge| edge.target == digest_b)
        .expect("B must be a resolved target in the graph");
    assert_eq!(edge_b.dependencies.len(), 1);
    assert_eq!(edge_b.dependencies[0], digest_a);

    // Substitution: point B at a different target (A') and the plan
    // identity must move and the locked check must fail.
    let replacement_target = {
        let mut contract = empty_contract();
        contract.component_identity.name = "acme.other".into();
        let checked2 = check_contract(&contract, &context).unwrap();
        let digest2 = digest_of_checked(&checked2, &context);
        invoke_document(&digest2)
    };
    let mut replacement_universe = SubflowIrUniverse::new();
    let replacement_target_digest = replacement_universe
        .insert(
            &replacement_target.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();
    let replacement_document = call_subflow_document(&replacement_target_digest);
    let replacement_checked = replacement_document.check(&env.harness.schemas).unwrap();
    let replacement_document_digest = replacement_universe
        .insert(&replacement_checked, &env.harness.modules)
        .unwrap();
    assert_ne!(digest_a, replacement_target_digest);
    assert_ne!(digest_b, replacement_document_digest);
    let replacement_snapshot =
        StaticComputationResolutionSnapshotBuilder::new(&context, &replacement_universe)
            .component(&checked)
            .unwrap()
            .subflow_export(&replacement_target_digest, &checked)
            .unwrap()
            .build();
    let replacement_input = CompilerInput {
        module_set: &env.harness.modules,
        schema_universe: &env.harness.schemas,
        document: &replacement_document,
        subflows: &replacement_universe,
        proof_context: &context,
        resolution: &replacement_snapshot,
        semantics_version: ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION,
        sheets: &env.sheet_file,
    };
    let replacement_report = af_compiler::compile_static(&replacement_input);
    let replacement_plan = built_plan(&replacement_report);
    assert_ne!(duplicate_plan.digest(), replacement_plan.digest());
    duplicate_plan
        .verify_locked_rebuild(replacement_plan)
        .expect_err("a substituted dependency closure must fail the locked rebuild");
}

#[test]
fn a_declared_subflow_pin_missing_from_the_closure_blocks_the_plan() {
    // A document whose CALL_SUBFLOW pin is not a resolved target cannot be
    // closed: the plan must be blocked, never guessed.
    let env = Env::new();
    let phantom = af_semantic::DigestRefValue {
        algorithm: "sha256".into(),
        domain: "semantic-ir".into(),
        hex: "ab".repeat(32),
    };
    let document = call_subflow_document(&phantom);
    let report = env.run(&document);
    assert!(!report.plan_built());
}

// ===========================================================================
// P12 Digest Material closure: semantic-preserving vs semantic-changing
// mutations and plan-core/lock-graph identity separation. These tests reuse
// the harness above and assert the DigestMaterialManifest invariants
// recorded in af_spec::runtime_closure.
// ===========================================================================

#[test]
fn p12_baseline_plannd_lockgraph_digests_use_distinct_registered_domains() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let document = minimal_document(&signal);
    let report = env.run(&document);
    let plan = built_plan(&report);

    assert_eq!(plan.digest().domain(), af_core::DigestDomain::PlanCore);
    assert_eq!(
        plan.lock_graph_digest().domain(),
        af_core::DigestDomain::LockGraph
    );
    // Two identities, two digest values even when derived from one build.
    assert_ne!(
        plan.digest().raw_bytes(),
        plan.lock_graph_digest().raw_bytes()
    );
}

#[test]
fn p12_domain_separation_holds_for_identical_bytes() {
    // Cross-check against the frozen HashV1 formula itself: same payload
    // under plan-core vs lock-graph must differ.
    let payload = b"p12-digest-material-probe";
    let plan = af_core::hash_v1(af_core::DigestDomain::PlanCore, payload);
    let graph = af_core::hash_v1(af_core::DigestDomain::LockGraph, payload);
    assert_ne!(plan, graph);
}

#[test]
fn p12_semantic_preserving_rebuild_keeps_both_digests() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let document = minimal_document(&signal);
    let first_report = env.run(&document);
    let first = built_plan(&first_report);
    let second_report = env.run(&document);
    let second = built_plan(&second_report);

    assert_eq!(first.digest(), second.digest());
    assert_eq!(first.lock_graph_digest(), second.lock_graph_digest());
    first.verify_locked_rebuild(second).expect("locked rebuild");
}

#[test]
fn p12_semantic_changing_mutation_moves_the_plan_identity() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let document = minimal_document(&signal);
    let mut changed = minimal_document(&signal);
    let computation = changed
        .computations
        .iter_mut()
        .find(|computation| computation.id.raw() == 4)
        .unwrap();
    let af_ir::ComputationBody::Await(await_body) = &mut computation.body else {
        panic!("computation 4 is the await");
    };
    await_body.correlation = af_semantic::ExpressionId::from_raw(2);

    let direct_report = env.run(&document);
    let direct = built_plan(&direct_report);
    let changed_report = env.run(&changed);
    let changed_plan = built_plan(&changed_report);
    assert_ne!(direct.digest(), changed_plan.digest());
    assert!(direct.verify_locked_rebuild(changed_plan).is_err());
}

#[test]
fn p12_plan_core_public_surface_excludes_non_semantic_objects() {
    // The PlanCore type exposes only semantic identity and the publish
    // gate: no SourceMap, BuildReport, Worker, Region, CredentialLease or
    // physical endpoint accessor exists. This static surface is the
    // executable form of the DigestMaterialManifest exclusion list.
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let report = env.run(&minimal_document(&signal));
    let plan = built_plan(&report);

    // Allowed semantic surface compiles and returns pinned data.
    let _ = plan.digest();
    let _ = plan.semantics_version();
    let _ = plan.semantic_closure();
    let _ = plan.component_pins();
    let _ = plan.lock_graph_digest();
    let _ = plan.publishable();

    // The four digest material components named by the manifest are all
    // reachable through the semantic surface (component pins may be empty
    // for a minimal plan, but the accessor itself must exist and type-check).
    let material = [
        !plan.semantics_version().is_empty(),
        !plan.semantic_closure().is_empty(),
        plan.lock_graph_digest().domain() == af_core::DigestDomain::LockGraph,
        plan.component_pins().iter().all(|_| true),
    ];
    assert!(material.iter().all(|present| *present));
}

#[test]
fn p12_publish_gate_still_returns_the_three_frozen_blockers() {
    let env = Env::new();
    let signal = env
        .harness
        .core_schema_ref("agentflow.test.semantic@1/User");
    let report = env.run(&minimal_document(&signal));
    let plan = built_plan(&report);
    let blockers = plan.publishable().expect_err("gate stays closed");
    let tokens: Vec<&str> = blockers
        .iter()
        .copied()
        .map(PublishBlocker::as_str)
        .collect();
    assert_eq!(
        tokens,
        vec![
            "runtime_obligation_template_idl_not_frozen",
            "opcode_runtime_golden_draft_blocked",
            "plan_core_wire_schema_not_frozen",
        ]
    );
}

// ---------------------------------------------------------------------------
// P16: real P3 digest propagation (G-A/G-B/G-C) — actual compiler digests,
// not simulated identities. Production identity algorithms are not modified;
// these tests observe the existing pipeline.
// ---------------------------------------------------------------------------

/// Builds a CALL_SUBFLOW document. `contracts` lists unique contract
/// entries (id/digest); `computation_contracts` lists the contract id each
/// leaf invokes, so duplicate targets (G-B) use one contract entry with
/// two leaves, while distinct targets (G-C) use two entries. The leaves are
/// composed under a root SEQUENCE so every computation stays reachable.
fn call_subflow_document_n(
    contracts: &[(u32, af_semantic::DigestRefValue)],
    computation_contracts: &[u32],
) -> SemanticIrDocument {
    let contract_entries = contracts
        .iter()
        .map(|(id, digest)| {
            let digest_json = serde_json::to_string(digest).unwrap();
            format!(r#"{{"id": {id}, "kind": "subflow", "digest": {digest_json}}}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    let leaf_ids: Vec<u32> = (2..).take(computation_contracts.len()).collect();
    let leaf_entries = computation_contracts
        .iter()
        .zip(leaf_ids.iter())
        .map(|(contract_id, computation_id)| {
            format!(
                r#"{{"id": {computation_id}, "outputs": [], "body": {{"call_subflow": {{
                    "contract": {contract_id}, "inputs": [], "resources": []}}}}}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let children = leaf_ids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let root = format!(
        r#"{{"id": 1, "outputs": [], "body": {{"sequence": {{"children": [{children}]}}}}}}"#
    );
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [],
          "values": [],
          "expressions": [],
          "resources": [],
          "contracts": [{contract_entries}],
          "run_parameters": [],
          "workflow_outputs": [],
          "computations": [{root},{leaf_entries}],
          "root": 1
        }}"#
    );
    serde_json::from_str(&source).unwrap()
}

/// One observed real compiler digest pair.
/// One observed real compiler digest pair.
struct RealDigestObservation {
    lock_graph_digest: String,
    plan_core_digest: String,
    root_edge_dependencies: Vec<String>,
    semantic_closure_len: usize,
}

fn observe_real_digests(
    env: &Env,
    document: &SemanticIrDocument,
    root_digest: &af_semantic::DigestRefValue,
    universe: &SubflowIrUniverse,
) -> RealDigestObservation {
    let context = env.harness.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let snapshot = StaticComputationResolutionSnapshotBuilder::new(&context, universe)
        .component(&checked)
        .unwrap()
        .build();
    let input = CompilerInput {
        module_set: &env.harness.modules,
        schema_universe: &env.harness.schemas,
        document,
        subflows: universe,
        proof_context: &context,
        resolution: &snapshot,
        semantics_version: ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION,
        sheets: &env.sheet_file,
    };
    let report = af_compiler::compile_static(&input);
    let plan = built_plan(&report);
    let graph = report
        .lock_graph
        .as_ref()
        .expect("real lock graph must be produced");
    // Propagation chain: PlanCore.lock_graph_digest is exactly the graph digest.
    assert_eq!(plan.lock_graph_digest(), graph.digest());
    let root_edge = graph
        .edges()
        .iter()
        .find(|edge| &edge.target == root_digest)
        .expect("the compiled document's root must be a graph edge");
    RealDigestObservation {
        lock_graph_digest: graph.digest().hex().to_string(),
        plan_core_digest: plan.digest().hex().to_string(),
        root_edge_dependencies: root_edge
            .dependencies
            .iter()
            .map(|value| value.hex.clone())
            .collect(),
        semantic_closure_len: plan.semantic_closure().len(),
    }
}

#[test]
fn p16_real_digest_propagation_g_a_g_b_identical_duplicates_collapse_upstream() {
    let env = Env::new();
    let context = env.harness.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let contract_digest = digest_of_checked(&checked, &context);
    let document_a = invoke_document(&contract_digest);

    // G-A universe: leaf A plus B calling A once.
    let mut universe_a = SubflowIrUniverse::new();
    let leaf_in_first = universe_a
        .insert(
            &document_a.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();
    let baseline_doc = call_subflow_document(&leaf_in_first);
    let baseline_root = universe_a
        .insert(
            &baseline_doc.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();

    // G-B universe: leaf A plus B calling A twice through a SEQUENCE of two
    // identical CALL_SUBFLOW leaves.
    let mut universe_b = SubflowIrUniverse::new();
    let leaf_in_second = universe_b
        .insert(
            &document_a.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();
    let duplicate_doc = call_subflow_document_n(&[(1, leaf_in_second.clone())], &[1, 1]);
    let duplicate_root = universe_b
        .insert(
            &duplicate_doc.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();

    let observation_a = observe_real_digests(&env, &baseline_doc, &baseline_root, &universe_a);
    let observation_b = observe_real_digests(&env, &duplicate_doc, &duplicate_root, &universe_b);

    // The exact duplicate is deduplicated inside SubflowIrUniverse::insert:
    // the real root edge carries ONE dependency in both fixtures, and the
    // dependency material (digest sets) is identical. This answers P16 Q1:
    // identical duplicate edges do not survive into the real LockGraph.
    assert_eq!(observation_a.root_edge_dependencies.len(), 1);
    assert_eq!(observation_b.root_edge_dependencies.len(), 1);
    assert_eq!(
        observation_a.root_edge_dependencies, observation_b.root_edge_dependencies,
        "deduped root-edge dependency material must be identical"
    );
    assert_eq!(observation_a.semantic_closure_len, 2);
    assert_eq!(observation_b.semantic_closure_len, 2);

    // The documents themselves are different IR structures (single leaf vs
    // sequence of two), so their whole-graph and plan digests correctly
    // differ: content addressing distinguishes the documents even though
    // the duplicate edge changed nothing about the resolved dependency set.
    assert_ne!(baseline_root, duplicate_root);
    assert_ne!(
        observation_a.lock_graph_digest, observation_b.lock_graph_digest,
        "root IR identity differs, so whole-graph digests differ"
    );
    assert_ne!(
        observation_a.plan_core_digest, observation_b.plan_core_digest,
        "PlanCoreDigest includes the distinct root IR"
    );
    // Cross-universe locked rebuild must therefore fail.
    let baseline_plan = build_observed_plan(&env, &baseline_doc, &universe_a);
    let duplicate_plan = build_observed_plan(&env, &duplicate_doc, &universe_b);
    baseline_plan
        .verify_locked_rebuild(&duplicate_plan)
        .expect_err("baseline and duplicate plans are distinct content identities");
}

#[test]
fn p16_real_digest_propagation_g_c_distinct_pins_change_both_digests() {
    let env = Env::new();
    let context = env.harness.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let contract_a = digest_of_checked(&checked, &context);
    let mut contract_c = empty_contract();
    contract_c.component_identity.name = "acme.other".into();
    let checked_c = check_contract(&contract_c, &context).unwrap();
    let contract_c_digest = digest_of_checked(&checked_c, &context);
    assert_ne!(contract_a, contract_c_digest);

    // G-A universe.
    let leaf_a = invoke_document(&contract_a);
    let mut universe_a = SubflowIrUniverse::new();
    let digest_a = universe_a
        .insert(
            &leaf_a.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();
    let baseline_doc = call_subflow_document(&digest_a);
    let baseline_root = universe_a
        .insert(
            &baseline_doc.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();

    // G-C universe: two distinct pinned dependencies A and C, never merged.
    let leaf_c = invoke_document(&contract_c_digest);
    let mut universe_c = SubflowIrUniverse::new();
    let first_leaf_pin = universe_c
        .insert(
            &leaf_a.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();
    let digest_c = universe_c
        .insert(
            &leaf_c.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();
    let distinct_doc = call_subflow_document_n(
        &[(1, first_leaf_pin.clone()), (2, digest_c.clone())],
        &[1, 2],
    );
    let distinct_root = universe_c
        .insert(
            &distinct_doc.check(&env.harness.schemas).unwrap(),
            &env.harness.modules,
        )
        .unwrap();

    let observation_a = observe_real_digests(&env, &baseline_doc, &baseline_root, &universe_a);
    let observation_c = observe_real_digests(&env, &distinct_doc, &distinct_root, &universe_c);

    assert_eq!(observation_a.root_edge_dependencies.len(), 1);
    assert_eq!(observation_c.root_edge_dependencies.len(), 2);
    assert!(
        observation_c
            .root_edge_dependencies
            .contains(&first_leaf_pin.hex)
    );
    assert!(observation_c.root_edge_dependencies.contains(&digest_c.hex));
    assert_ne!(
        observation_a.lock_graph_digest, observation_c.lock_graph_digest,
        "distinct pinned digests are different edge identities (ACV-004)"
    );
    assert_ne!(
        observation_a.plan_core_digest, observation_c.plan_core_digest,
        "the changed LockGraphDigest propagates into PlanCoreDigest"
    );

    let baseline_plan = build_observed_plan(&env, &baseline_doc, &universe_a);
    let distinct_plan = build_observed_plan(&env, &distinct_doc, &universe_c);
    baseline_plan
        .verify_locked_rebuild(&distinct_plan)
        .expect_err("distinct-pin plan cannot pass a baseline locked rebuild");
    // The publish gate stays blocked with its three frozen blockers.
    let blockers = distinct_plan
        .publishable()
        .expect_err("plan stays unpublishable");
    assert_eq!(blockers.len(), 3);
}

/// Compiles a document inside its own universe and returns the built plan.
fn build_observed_plan(
    env: &Env,
    document: &SemanticIrDocument,
    universe: &SubflowIrUniverse,
) -> af_compiler::PlanCore {
    let context = env.harness.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let snapshot = StaticComputationResolutionSnapshotBuilder::new(&context, universe)
        .component(&checked)
        .unwrap()
        .build();
    let input = CompilerInput {
        module_set: &env.harness.modules,
        schema_universe: &env.harness.schemas,
        document,
        subflows: universe,
        proof_context: &context,
        resolution: &snapshot,
        semantics_version: ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION,
        sheets: &env.sheet_file,
    };
    built_plan(&af_compiler::compile_static(&input)).clone()
}
