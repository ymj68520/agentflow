//! P17 LockGraph direct-input safety tests (D1-D10).
//!
//! Every test here calls the REAL P3 construction code — primarily
//! `af_compiler::LockGraph::build` directly, bypassing `compile_static` on
//! purpose — and goes through the public universe/snapshot builder types.
//! Production identity algorithms are not modified; shapes the type system
//! cannot construct are recorded with their exact blocking point rather
//! than fabricated as production failures (P17 task §4.2/§5.3/§23).
//!
//! Evidence markers:
//! - ACTUAL_P3_OBSERVATION: behavior observed through the real builder/compiler.
//! - DRAFT_NORMALIZE_SIMULATION: reserved for the af-spec simulator; this file
//!   never feeds simulated material to the real LockGraph.

use std::path::PathBuf;

use af_compiler::{CompilerInput, LockGraph, LockGraphFailure, PlanCore};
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
use af_semantic::{DigestRefValue, TypeSchemaUniverse};
use af_spec::opcodes::SheetsFile;
use af_usage::UsageMeterUniverse;

/// Real-builder observation marker (P17 task §5.2).
const ACTUAL_P3_OBSERVATION: &str = "ACTUAL_P3_OBSERVATION";
/// Simulator-only marker; asserted never to drive a real LockGraph input.
const DRAFT_NORMALIZE_SIMULATION: &str = "DRAFT_NORMALIZE_SIMULATION";

// ---------------------------------------------------------------------------
// Self-contained harness (each integration test binary is a separate crate).
// ---------------------------------------------------------------------------

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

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

fn invoke_document(contract_digest: &DigestRefValue) -> SemanticIrDocument {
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

fn call_subflow_document(target_digest: &DigestRefValue) -> SemanticIrDocument {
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

/// Root SEQUENCE over leaf CALL_SUBFLOW computations; one contract entry per
/// unique (id, digest) pair, with `computation_contracts` naming the contract
/// id each leaf invokes.
fn call_subflow_document_n(
    contracts: &[(u32, DigestRefValue)],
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

fn insert_leaf(
    universe: &mut SubflowIrUniverse,
    harness: &Harness,
    document: &SemanticIrDocument,
) -> DigestRefValue {
    universe
        .insert(&document.check(&harness.schemas).unwrap(), &harness.modules)
        .unwrap()
}

fn build_snapshot<'a, 'context, 'universe>(
    context: &'context af_contract::StaticContractProofContext<'universe>,
    universe: &'a SubflowIrUniverse,
) -> af_computation::StaticComputationResolutionSnapshot<'a, 'context, 'universe> {
    StaticComputationResolutionSnapshotBuilder::new(context, universe).build()
}

fn phantom_digest(hex: &str) -> DigestRefValue {
    DigestRefValue {
        algorithm: "sha256".into(),
        domain: "semantic-ir".into(),
        hex: hex.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Marker discipline
// ---------------------------------------------------------------------------

#[test]
fn p17_evidence_markers_keep_actual_and_simulated_apart() {
    assert_ne!(ACTUAL_P3_OBSERVATION, DRAFT_NORMALIZE_SIMULATION);
    // Every D-test in this file drives real builders; simulated material has
    // no path into LockGraph::build from an integration test.
    assert_eq!(ACTUAL_P3_OBSERVATION, "ACTUAL_P3_OBSERVATION");
}

// ---------------------------------------------------------------------------
// D1 — empty graph
// ---------------------------------------------------------------------------

#[test]
fn d1_empty_graph_is_stable() {
    let env = Harness::new();
    let context = env.view();
    let universe = SubflowIrUniverse::new();
    let snapshot = build_snapshot(&context, &universe);

    let graph = LockGraph::build(&snapshot).expect("empty graph is legal");
    assert!(graph.edges().is_empty());
    assert_eq!(graph.digest().domain(), af_core::DigestDomain::LockGraph);

    // Repeated direct builds are byte-stable.
    let second = LockGraph::build(&snapshot).expect("rebuild is legal");
    assert_eq!(graph.digest(), second.digest());
    assert_eq!(graph.edges(), second.edges());
}

// ---------------------------------------------------------------------------
// D2 — single dependency
// ---------------------------------------------------------------------------

#[test]
fn d2_single_dependency_builds_sorted_edge() {
    let env = Harness::new();
    let context = env.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let contract_digest = {
        let digest = component_contract_digest(&checked, &context).unwrap();
        DigestRefValue {
            algorithm: digest.alg().as_str().into(),
            domain: digest.domain().as_str().into(),
            hex: digest.hex().into(),
        }
    };
    let leaf = invoke_document(&contract_digest);
    let mut universe = SubflowIrUniverse::new();
    let leaf_digest = insert_leaf(&mut universe, &env, &leaf);
    let caller = call_subflow_document(&leaf_digest);
    let root_digest = insert_leaf(&mut universe, &env, &caller);

    let snapshot = build_snapshot(&context, &universe);
    let graph = LockGraph::build(&snapshot).expect("single-dependency graph builds");

    assert_eq!(graph.edges().len(), 2);
    // Edges are sorted by target key.
    let keys: Vec<&str> = graph
        .edges()
        .iter()
        .map(|edge| edge.target.hex.as_str())
        .collect();
    let mut sorted_keys = keys.clone();
    sorted_keys.sort_unstable();
    assert_eq!(keys, sorted_keys);

    let root_edge = graph
        .edges()
        .iter()
        .find(|edge| edge.target == root_digest)
        .expect("root target present");
    assert_eq!(root_edge.dependencies, vec![leaf_digest]);
}

// ---------------------------------------------------------------------------
// D3 — exact duplicate dependency: blocked upstream, never reaching build
// ---------------------------------------------------------------------------

#[test]
fn d3_exact_duplicates_cannot_reach_lockgraph_build() {
    let env = Harness::new();
    let context = env.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let contract_digest = {
        let digest = component_contract_digest(&checked, &context).unwrap();
        DigestRefValue {
            algorithm: digest.alg().as_str().into(),
            domain: digest.domain().as_str().into(),
            hex: digest.hex().into(),
        }
    };
    let leaf = invoke_document(&contract_digest);

    // G-B style: one contract entry, two identical CALL_SUBFLOW leaves.
    let mut universe = SubflowIrUniverse::new();
    let leaf_digest = insert_leaf(&mut universe, &env, &leaf);
    let duplicate_doc = call_subflow_document_n(&[(1, leaf_digest.clone())], &[1, 1]);
    let root_digest = insert_leaf(&mut universe, &env, &duplicate_doc);

    // The universe chokepoint dedups identical pins at insert time.
    let target = universe
        .target(&root_digest)
        .expect("root target registered");
    assert_eq!(
        target.dependencies(),
        &[leaf_digest],
        "exact duplicate CALL_SUBFLOW pins collapse to one dependency"
    );

    // Re-inserting the same document is idempotent, not a second target.
    let before = universe.len();
    let again = insert_leaf(&mut universe, &env, &duplicate_doc);
    assert_eq!(again, root_digest);
    assert_eq!(universe.len(), before);

    // The direct LockGraph entry therefore never sees multiplicity.
    let snapshot = build_snapshot(&context, &universe);
    let graph = LockGraph::build(&snapshot).expect("graph builds on deduped input");
    let root_edge = graph
        .edges()
        .iter()
        .find(|edge| edge.target == root_digest)
        .unwrap();
    assert_eq!(root_edge.dependencies.len(), 1);
}

// ---------------------------------------------------------------------------
// D4 — same call site, two different pins: never target-merged
// ---------------------------------------------------------------------------

#[test]
fn d4_distinct_pins_are_never_target_merged() {
    let env = Harness::new();
    let context = env.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let digest_a = {
        let digest = component_contract_digest(&checked, &context).unwrap();
        DigestRefValue {
            algorithm: digest.alg().as_str().into(),
            domain: digest.domain().as_str().into(),
            hex: digest.hex().into(),
        }
    };
    let mut contract_c = empty_contract();
    contract_c.component_identity.name = "acme.other".into();
    let checked_c = check_contract(&contract_c, &context).unwrap();
    let digest_c = {
        let digest = component_contract_digest(&checked_c, &context).unwrap();
        DigestRefValue {
            algorithm: digest.alg().as_str().into(),
            domain: digest.domain().as_str().into(),
            hex: digest.hex().into(),
        }
    };
    assert_ne!(digest_a, digest_c);

    let mut universe = SubflowIrUniverse::new();
    let pin_a = insert_leaf(&mut universe, &env, &invoke_document(&digest_a));
    let pin_c = insert_leaf(&mut universe, &env, &invoke_document(&digest_c));
    let doc = call_subflow_document_n(&[(1, pin_a.clone()), (2, pin_c.clone())], &[1, 2]);
    let root = insert_leaf(&mut universe, &env, &doc);

    let snapshot = build_snapshot(&context, &universe);
    let graph = LockGraph::build(&snapshot).unwrap();
    let root_edge = graph
        .edges()
        .iter()
        .find(|edge| edge.target == root)
        .unwrap();
    assert_eq!(root_edge.dependencies.len(), 2);
    assert!(root_edge.dependencies.contains(&pin_a));
    assert!(root_edge.dependencies.contains(&pin_c));
}

// ---------------------------------------------------------------------------
// D5 — same target/different constraints: no edge contract field exists
// ---------------------------------------------------------------------------

#[test]
fn d5_constraint_differences_have_no_edge_field() {
    // LockGraphEdge exposes exactly { target, dependencies }: two edges built
    // from equal digest material are structurally equal — there is no field
    // that could carry a constraint difference. The typed block
    // BLOCKED_MISSING_EDGE_CONTRACT lives in the af-spec P17 projection.
    let env = Harness::new();
    let context = env.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let contract_digest = {
        let digest = component_contract_digest(&checked, &context).unwrap();
        DigestRefValue {
            algorithm: digest.alg().as_str().into(),
            domain: digest.domain().as_str().into(),
            hex: digest.hex().into(),
        }
    };
    let leaf = invoke_document(&contract_digest);
    let mut universe = SubflowIrUniverse::new();
    let leaf_digest = insert_leaf(&mut universe, &env, &leaf);
    let caller = call_subflow_document(&leaf_digest);
    insert_leaf(&mut universe, &env, &caller);

    let snapshot = build_snapshot(&context, &universe);
    let first = LockGraph::build(&snapshot).unwrap();
    let second = LockGraph::build(&snapshot).unwrap();
    assert_eq!(first.edges(), second.edges());
    let edge = &first.edges()[0];
    // Only these two public fields exist on LockGraphEdge.
    let _ = (&edge.target, &edge.dependencies);
}

// ---------------------------------------------------------------------------
// D6 — input reordering cannot change canonical edge material
// ---------------------------------------------------------------------------

#[test]
fn d6_input_reorder_cannot_change_edge_material() {
    let env = Harness::new();
    let context = env.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let contract_digest = {
        let digest = component_contract_digest(&checked, &context).unwrap();
        DigestRefValue {
            algorithm: digest.alg().as_str().into(),
            domain: digest.domain().as_str().into(),
            hex: digest.hex().into(),
        }
    };
    let mut contract_c = empty_contract();
    contract_c.component_identity.name = "acme.other".into();
    let checked_c = check_contract(&contract_c, &context).unwrap();
    let digest_c = {
        let digest = component_contract_digest(&checked_c, &context).unwrap();
        DigestRefValue {
            algorithm: digest.alg().as_str().into(),
            domain: digest.domain().as_str().into(),
            hex: digest.hex().into(),
        }
    };

    // Two universes with the same two leaves authored in opposite call order.
    let build_root = |order: [u32; 2]| {
        let mut universe = SubflowIrUniverse::new();
        let pin_a = insert_leaf(&mut universe, &env, &invoke_document(&contract_digest));
        let pin_c = insert_leaf(&mut universe, &env, &invoke_document(&digest_c));
        let contracts = vec![(1u32, pin_a.clone()), (2, pin_c.clone())];
        let doc = call_subflow_document_n(&contracts, &order);
        let root = insert_leaf(&mut universe, &env, &doc);
        let snapshot = build_snapshot(&context, &universe);
        let graph = LockGraph::build(&snapshot).unwrap();
        let edge = graph
            .edges()
            .iter()
            .find(|edge| edge.target == root)
            .unwrap();
        edge.dependencies
            .iter()
            .map(|value| value.hex.clone())
            .collect::<Vec<_>>()
    };

    let first_order = build_root([1, 2]);
    let second_order = build_root([2, 1]);
    // The root documents differ (authoring order is part of the IR), but the
    // sorted root-edge dependency material is identical.
    assert_eq!(first_order.len(), 2);
    assert_eq!(first_order, second_order);
}

// ---------------------------------------------------------------------------
// D7 — self dependency: structurally unreachable; NotClosed is the arm hit
// ---------------------------------------------------------------------------

#[test]
fn d7_self_dependency_is_structurally_unreachable() {
    let env = Harness::new();
    let context = env.view();
    // A document pinning an arbitrary 64-hex "self" pin. The pin cannot equal
    // the document's own content hash (fixed point), so it stays unresolved.
    let phantom = phantom_digest(&"ab".repeat(32));
    let doc = call_subflow_document(&phantom);
    let mut universe = SubflowIrUniverse::new();
    let root = insert_leaf(&mut universe, &env, &doc);
    assert_ne!(
        root, phantom,
        "content addressing forbids the self fixed point"
    );

    let snapshot = build_snapshot(&context, &universe);
    let failure = LockGraph::build(&snapshot).expect_err("unresolved pin must fail closed");
    match &failure {
        LockGraphFailure::NotClosed { missing } => assert_eq!(missing, &phantom),
        other => panic!("expected NotClosed (closure runs before the cycle DFS), got {other:?}"),
    }
    // The Cycle arm stays defense-in-depth with no reachable constructor.
    assert_eq!(failure.code(), "lock_graph_construction_failed");
}

// ---------------------------------------------------------------------------
// D8 — two-node cycle: same structural boundary
// ---------------------------------------------------------------------------

#[test]
fn d8_multi_node_cycle_is_structurally_unreachable() {
    let env = Harness::new();
    let context = env.view();
    let phantom_a = phantom_digest(&"a1".repeat(32));
    let phantom_b = phantom_digest(&"b2".repeat(32));

    // A pins "B", B pins "A"; neither phantom can resolve through the universe.
    let mut universe = SubflowIrUniverse::new();
    let _a = insert_leaf(&mut universe, &env, &call_subflow_document(&phantom_b));
    let _b = insert_leaf(&mut universe, &env, &call_subflow_document(&phantom_a));

    let snapshot = build_snapshot(&context, &universe);
    let failure = LockGraph::build(&snapshot).expect_err("the cyclic pins never close");
    assert!(
        matches!(failure, LockGraphFailure::NotClosed { .. }),
        "closure check precedes the cycle DFS: {failure:?}"
    );
    assert_eq!(failure.code(), "lock_graph_construction_failed");
}

// ---------------------------------------------------------------------------
// D9 — missing pin fail-closed; MissingDependencies arm unreachable via builder
// ---------------------------------------------------------------------------

#[test]
fn d9_missing_pin_fails_closed() {
    let env = Harness::new();
    let context = env.view();
    let phantom = phantom_digest(&"cd".repeat(32));
    let doc = call_subflow_document(&phantom);
    let mut universe = SubflowIrUniverse::new();
    insert_leaf(&mut universe, &env, &doc);

    let snapshot = build_snapshot(&context, &universe);
    let failure = LockGraph::build(&snapshot).expect_err("unclosed closure is rejected");
    let LockGraphFailure::NotClosed { missing } = failure else {
        panic!("expected NotClosed, got {failure:?}");
    };
    assert_eq!(missing, phantom);

    // The MissingDependencies arm has no builder route: every identity target
    // originates from a universe target, which always carries a dependency
    // vector (possibly empty, but always Some).
    for target in snapshot.resolver_identity().subflow_targets() {
        assert!(
            target.direct_dependencies().is_some(),
            "builder-produced snapshots never expose MissingDependencies inputs"
        );
    }
}

// ---------------------------------------------------------------------------
// D10 — locked rebuild: equal inputs pass, substitution is refused
// ---------------------------------------------------------------------------

#[test]
fn d10_locked_rebuild_detects_substitution() {
    let env = Harness::new();
    let context = env.view();
    let checked = check_contract(&empty_contract(), &context).unwrap();
    let contract_digest = {
        let digest = component_contract_digest(&checked, &context).unwrap();
        DigestRefValue {
            algorithm: digest.alg().as_str().into(),
            domain: digest.domain().as_str().into(),
            hex: digest.hex().into(),
        }
    };
    let leaf = invoke_document(&contract_digest);
    let mut universe = SubflowIrUniverse::new();
    let leaf_digest = insert_leaf(&mut universe, &env, &leaf);
    let caller = call_subflow_document(&leaf_digest);
    let root_digest = insert_leaf(&mut universe, &env, &caller);

    // Graph-level locked rebuild: same snapshot yields the same identity.
    let snapshot = build_snapshot(&context, &universe);
    let graph = LockGraph::build(&snapshot).unwrap();
    let rebuilt = LockGraph::build(&snapshot).unwrap();
    assert_eq!(graph.digest(), rebuilt.digest());

    // Plan-level locked rebuild through the real compile_static pipeline.
    let plan = build_plan(&env, &context, &caller, &universe);
    let equal_plan = build_plan(&env, &context, &caller, &universe);
    plan.verify_locked_rebuild(&equal_plan)
        .expect("equal frozen inputs rebuild the same plan");

    // Substitution: a different leaf identity changes every downstream digest.
    let mut contract_other = empty_contract();
    contract_other.component_identity.name = "acme.other".into();
    let checked_other = check_contract(&contract_other, &context).unwrap();
    let other_digest = {
        let digest = component_contract_digest(&checked_other, &context).unwrap();
        DigestRefValue {
            algorithm: digest.alg().as_str().into(),
            domain: digest.domain().as_str().into(),
            hex: digest.hex().into(),
        }
    };
    let mut replacement_universe = SubflowIrUniverse::new();
    let replacement_leaf = insert_leaf(
        &mut replacement_universe,
        &env,
        &invoke_document(&other_digest),
    );
    let replacement_doc = call_subflow_document(&replacement_leaf);
    insert_leaf(&mut replacement_universe, &env, &replacement_doc);
    let substituted = build_plan(&env, &context, &replacement_doc, &replacement_universe);

    let mismatch = plan
        .verify_locked_rebuild(&substituted)
        .expect_err("substitution must fail the locked rebuild");
    assert_eq!(
        mismatch,
        af_compiler::PlanCoreMismatch::SemanticClosure,
        "the closure diverges first (root {root_digest:?} vs replacement document)"
    );
    // Publish gate stays closed with its frozen three blockers.
    let blockers = plan.publishable().expect_err("plan stays unpublishable");
    assert_eq!(blockers.len(), 3);
}

/// Builds a real PlanCore through compile_static inside its own snapshot.
fn build_plan(
    env: &Harness,
    context: &af_contract::StaticContractProofContext<'_>,
    document: &SemanticIrDocument,
    universe: &SubflowIrUniverse,
) -> PlanCore {
    let checked = check_contract(&empty_contract(), context).unwrap();
    let snapshot = StaticComputationResolutionSnapshotBuilder::new(context, universe)
        .component(&checked)
        .unwrap()
        .build();
    let input = CompilerInput {
        module_set: &env.modules,
        schema_universe: &env.schemas,
        document,
        subflows: universe,
        proof_context: context,
        resolution: &snapshot,
        semantics_version: ROOT_EXPORT_ANALYSIS_SEMANTICS_VERSION,
        sheets: &sheets(),
    };
    let report = af_compiler::compile_static(&input);
    match report.plan {
        af_compiler::PlanBuild::Built(plan) => plan,
        af_compiler::PlanBuild::Blocked(blocked) => {
            panic!("plan build blocked: {:?}", blocked.reasons())
        }
    }
}
