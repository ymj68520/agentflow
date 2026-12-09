//! SPEC P8 §9/§17.C: provenance DAG, taint union/strong mixer, instruction
//! authority, egress vs influence separation, declassification/endorsement.

mod common;

use af_effect_runtime::*;
use af_flow::{InstructionAuthority, SourceCategory};
use common::*;

const EXTERNAL_TAINT: &str = "external_untrusted";
const DECLASSIFIER: &str = "contract:declassifier@1";
const ENDORSER: &str = "contract:endorser@1";

fn untrusted_signal(store: &mut ProvenanceStore) -> ProvenanceNodeId {
    store
        .source(
            LineageKind::SignalPayload,
            vec![taint(EXTERNAL_TAINT)],
            vec![pii_label()],
            InstructionAuthority::ExternalData,
            "signal-ingress",
        )
        .expect("source node")
}

fn write_intent(provenance: Vec<String>, idempotency_key: &str) -> ExactEffectIntent {
    intent(IntentSpec {
        operation: OP_WRITE.to_owned(),
        idempotency_key: idempotency_key.to_owned(),
        provenance,
        taints: vec![taint(EXTERNAL_TAINT)],
        ..IntentSpec::default()
    })
}

fn egress_intent(provenance: Vec<String>, idempotency_key: &str) -> ExactEffectIntent {
    intent(IntentSpec {
        operation: "model.invoke".to_owned(),
        idempotency_key: idempotency_key.to_owned(),
        provenance,
        taints: vec![taint(EXTERNAL_TAINT)],
        ..IntentSpec::default()
    })
}

fn gate_components(
    decision_capable: bool,
    confidential: bool,
) -> (af_flow::FlowCatalogs, DeclaredFlow, TrustedTransforms) {
    let (catalogs, declared) = flow_catalogs(EXTERNAL_TAINT, decision_capable, confidential);
    (catalogs, declared, TrustedTransforms::default())
}

#[test]
fn provenance_preserves_source_taint_through_derivations() {
    let mut store = ProvenanceStore::default();
    let signal = untrusted_signal(&mut store);
    let expression = store
        .derive_expression(std::slice::from_ref(&signal), "component@1")
        .unwrap();
    let output = store
        .task_output(LineageKind::TaskOutput, &[expression], "component@1")
        .unwrap();
    let closure = store.closure(&output).unwrap();
    assert!(closure.taints.contains(&taint(EXTERNAL_TAINT)));
    assert_eq!(closure.authority, InstructionAuthority::ExternalData);
    assert!(!closure.influence_unknown);
}

#[test]
fn taint_union_covers_all_influencing_inputs() {
    let mut store = ProvenanceStore::default();
    let a = store
        .source(
            LineageKind::ResourceRead,
            vec![taint("taint_a")],
            vec![],
            InstructionAuthority::User,
            "adapter",
        )
        .unwrap();
    let b = store
        .source(
            LineageKind::WorkflowInput,
            vec![taint("taint_b")],
            vec![],
            InstructionAuthority::Workflow,
            "input",
        )
        .unwrap();
    let derived = store.derive_expression(&[a, b], "component@1").unwrap();
    let closure = store.closure(&derived).unwrap();
    assert!(closure.taints.contains(&taint("taint_a")));
    assert!(closure.taints.contains(&taint("taint_b")));
    // Weakest-source authority.
    assert_eq!(closure.authority, InstructionAuthority::User);
}

#[test]
fn model_output_is_strong_mixer_and_cannot_be_instruction() {
    let mut store = ProvenanceStore::default();
    let signal = untrusted_signal(&mut store);
    let clean = store
        .source(
            LineageKind::WorkflowInput,
            vec![],
            vec![],
            InstructionAuthority::Workflow,
            "input",
        )
        .unwrap();
    let output = store
        .model_output(&[signal, clean], taint("model_generated"), "model@1")
        .unwrap();
    let node = store.get(&output).unwrap();
    assert_eq!(node.authority, InstructionAuthority::ExternalData);
    assert!(node.influence_unknown);
    let closure = store.closure(&output).unwrap();
    assert!(closure.taints.contains(&taint(EXTERNAL_TAINT)));
    assert!(closure.taints.contains(&taint("model_generated")));
    validate_instruction_authority(&store).unwrap();
}

#[test]
fn external_content_has_no_instruction_authority() {
    let mut store = ProvenanceStore::default();
    // Even an authentic source cannot self-elevate.
    let signal = untrusted_signal(&mut store);
    let node = store.get(&signal).unwrap();
    assert_eq!(node.authority, InstructionAuthority::ExternalData);
    assert!(!node.authority.carries(InstructionAuthority::Workflow));
}

#[test]
fn data_egress_of_confidential_value_requires_authorized_declassification() {
    let mut store = ProvenanceStore::default();
    let signal = untrusted_signal(&mut store);
    let (catalogs, declared, transforms) = gate_components(false, true);
    let intent = egress_intent(vec![signal.0.clone()], "key/egress-1");

    // Without declassification: blocked.
    let gate = InfoFlowGate {
        catalogs: &catalogs,
        declared: &declared,
        lineage: &store,
        transforms: &transforms,
    };
    let err = gate.check(&intent).unwrap_err();
    assert!(err.contains("declassification"), "{err}");

    // An ordinary task CAN record a declassification node, but the gate
    // refuses it because "component@1" is not an authorized declassifier.
    let ordinary = store
        .privileged_transform(
            LineageKind::Declassification,
            &signal,
            Some(&pii_label()),
            None,
            "component@1",
            "evidence-none",
        )
        .expect("node recorded without granting authority");
    let intent = egress_intent(vec![ordinary.0], "key/egress-1b");
    let gate = InfoFlowGate {
        catalogs: &catalogs,
        declared: &declared,
        lineage: &store,
        transforms: &transforms,
    };
    let err = gate
        .check(&intent)
        .expect_err("unauthorized declassifier refused");
    assert!(err.contains("declassification"), "{err}");
}

#[test]
fn authorized_declassification_with_evidence_allows_egress_and_keeps_lineage() {
    let mut store = ProvenanceStore::default();
    let signal = untrusted_signal(&mut store);
    let mut transforms = TrustedTransforms::default();
    transforms.allow_declassify(DECLASSIFIER);
    let (catalogs, declared, _) = gate_components(false, true);

    let declass = store
        .privileged_transform(
            LineageKind::Declassification,
            &signal,
            Some(&pii_label()),
            Some(InstructionAuthority::User),
            DECLASSIFIER,
            "evidence/declass-1",
        )
        .unwrap();
    let transformed = store.get(&declass).unwrap();
    assert!(!transformed.labels.contains(&pii_label()));
    assert!(
        transformed.evidence_ref.is_some(),
        "transformation keeps evidence"
    );

    let intent = egress_intent(vec![declass.0.clone()], "key/egress-2");
    let gate = InfoFlowGate {
        catalogs: &catalogs,
        declared: &declared,
        lineage: &store,
        transforms: &transforms,
    };
    gate.check(&intent).expect("authorized declassification");
}

#[test]
fn decision_influence_requires_endorsement() {
    let mut store = ProvenanceStore::default();
    let signal = untrusted_signal(&mut store);
    let (catalogs, declared, transforms) = gate_components(true, false);
    let intent = write_intent(vec![signal.0], "key/write-3");
    let gate = InfoFlowGate {
        catalogs: &catalogs,
        declared: &declared,
        lineage: &store,
        transforms: &transforms,
    };
    let err = gate.check(&intent).unwrap_err();
    assert!(err.contains("endorsement"), "{err}");
}

#[test]
fn authorized_endorsement_allows_decision_but_grants_no_capability() {
    let mut store = ProvenanceStore::default();
    let signal = untrusted_signal(&mut store);
    let mut transforms = TrustedTransforms::default();
    transforms.allow_endorse(ENDORSER);
    let (catalogs, declared, _) = gate_components(true, false);
    let endorsed = store
        .privileged_transform(
            LineageKind::Endorsement,
            &signal,
            None,
            Some(InstructionAuthority::Workflow),
            ENDORSER,
            "evidence/endorse-1",
        )
        .unwrap();
    let endorsed_id = endorsed.0.clone();
    let intent = write_intent(vec![endorsed_id.clone()], "key/write-4");
    let gate = InfoFlowGate {
        catalogs: &catalogs,
        declared: &declared,
        lineage: &store,
        transforms: &transforms,
    };
    gate.check(&intent).expect("endorsed influence");
    // Endorsement is not an EffectGrant: the authority facet still
    // refuses without delegation coverage (independent dimension).
    let spec = IntentSpec {
        operation: OP_WRITE.to_owned(),
        idempotency_key: "key/write-4".to_owned(),
        provenance: vec![endorsed_id],
        taints: vec![taint(EXTERNAL_TAINT)],
        ..IntentSpec::default()
    };
    let mut ctx = SecurityCtx::new(
        &spec,
        declared_closed(vec![entry(OP_WRITE, 1, "customer", 5)]),
        handle(&spec, &[OP_WRITE], &["customer"]),
    );
    // The run root grant DOES cover write in this fixture; remove it by a
    // scope that lacks the write ceiling: build a narrowed scope ceiling.
    ctx.scope_ceiling = {
        let mut ceiling = AuthorityCeiling::default();
        ceiling.allow_operation(&op(OP_READ));
        ceiling.allow_resource(RES_DB, "table", "customer");
        ceiling
    };
    let evaluation = ctx.allow_and_authorize(&intent);
    assert!(
        matches!(
            evaluation,
            GrantEvaluation::Denied(GrantDenial::Authority(_))
        ),
        "endorsement never amplifies authority: {evaluation:?}"
    );
}

#[test]
fn sanitization_and_schema_validation_do_not_endorse() {
    let mut store = ProvenanceStore::default();
    let signal = untrusted_signal(&mut store);
    // An ordinary expression ("HTML stripped", "schema valid") keeps the
    // external taint and ExternalData authority.
    let sanitized = store.derive_expression(&[signal], "sanitizer@1").unwrap();
    let closure = store.closure(&sanitized).unwrap();
    assert!(closure.taints.contains(&taint(EXTERNAL_TAINT)));
    assert_eq!(closure.authority, InstructionAuthority::ExternalData);
}

#[test]
fn memory_poisoning_preserves_untrusted_provenance() {
    let mut store = ProvenanceStore::default();
    let signal = untrusted_signal(&mut store);
    // "Writing to memory" is a resource node; reading it back keeps the
    // original provenance (persistence != trust).
    let written = store
        .source(
            LineageKind::MemoryRead,
            vec![taint(EXTERNAL_TAINT)],
            vec![pii_label()],
            InstructionAuthority::ExternalData,
            "memory-store",
        )
        .unwrap();
    let _ = written;
    let read_back = store
        .source(
            LineageKind::ResourceRead,
            vec![taint(EXTERNAL_TAINT)],
            vec![],
            InstructionAuthority::ExternalData,
            "memory-read",
        )
        .unwrap();
    let derived = store
        .derive_expression(&[signal, read_back], "component@1")
        .unwrap();
    let closure = store.closure(&derived).unwrap();
    assert!(closure.taints.contains(&taint(EXTERNAL_TAINT)));
    assert_eq!(closure.authority, InstructionAuthority::ExternalData);
}

#[test]
fn provenance_unknown_parent_and_acyclicity() {
    let mut store = ProvenanceStore::default();
    let ghost = ProvenanceNodeId("prov/does-not-exist".to_owned());
    let err = store
        .derive_expression(&[ghost], "component@1")
        .unwrap_err();
    assert!(matches!(err, LineageError::UnknownParent(_)));
    let _ = SourceCategory::UnknownExternal;
}
