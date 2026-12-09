//! Shared P5 test fixtures: the same pinned plan documents the P4 reference
//! interpreter conformance suite uses (typed JSON over the frozen IR
//! model), plus store bootstrapping helpers.
//!
//! Fixture documents are deliberately leaked for the test process lifetime
//! (one bounded set per scenario), which makes the plan input `&'static`
//! without unsafe lifetime transmutes.

// Shared across several test binaries; per-binary dead-code analysis is a
// false positive here.
#![allow(dead_code)]

use af_durability::{
    DedupeInput, DurabilityStore, ExecutionEpoch, ExternalSemanticCandidate, JournalWriterFence,
    PlanPin, RunIdentity, TurnCommitOutcome, build_verified_proposal,
};
use af_ir::SemanticIrDocument;
use af_reference_interpreter::{
    EventPayload, LiveTurnOutcome, ReferenceProfile, plan::ReferencePlanInput,
};
use af_semantic::TypeSchemaUniverse;

pub const SEMANTICS_VERSION: &str = "agentflow.root-export-checker@8";
pub const RUN_ID: &str = "run-p5-1";

/// SEQUENCE(INVOKE A, INVOKE B) — the minimal success chain (P4 fixture).
pub fn sequence_two_invokes_document() -> SemanticIrDocument {
    const INV_A: &str = r#"{"id": 2, "outputs": [{"port_no": 1, "value_slot": 3}], "body": {"invoke": {"contract": 1, "inputs": [], "resources": []}}}"#;
    const INV_B: &str = r#"{"id": 3, "outputs": [], "body": {"invoke": {"contract": 1, "inputs": [], "resources": []}}}"#;
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [
            {{"id": 1, "body": {{"primitive": "int64"}}}},
            {{"id": 2, "body": {{"primitive": "bool"}}}}
          ],
          "values": [
            {{"id": 1, "type": 1}},
            {{"id": 2, "type": 2}},
            {{"id": 3, "type": 1}}
          ],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}}
          ],
          "resources": [],
          "contracts": [
            {{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}
          ],
          "run_parameters": [
            {{"id": 1, "name": "limit", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "flag", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [{{"name": "done", "expression": 2}}],
          "computations": [
            {{"id": 1, "outputs": [], "body": {{"sequence": {{"children": [2, 3]}}}}}},
            {INV_A},
            {INV_B}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
    );
    serde_json::from_str(&source).unwrap()
}

/// `BARE(root_body)` with two invoke leaves — the P4 fixture family for
/// single-control-opcode scenarios. The selector constant evaluates to 2.
pub fn bare_document(root_body: &str) -> SemanticIrDocument {
    let source = format!(
        r#"{{
          "semantic_refs": [],
          "types": [{{"id": 1, "body": {{"primitive": "int64"}}}}, {{"id": 2, "body": {{"primitive": "bool"}}}}],
          "values": [{{"id": 1, "type": 1}}, {{"id": 2, "type": 2}}],
          "expressions": [
            {{"id": 1, "result_type": 1, "body": {{"value_slot": 1}}}},
            {{"id": 2, "result_type": 2, "body": {{"value_slot": 2}}}},
            {{"id": 3, "result_type": 1, "body": {{"constant": {{"int64": 2}}}}}},
            {{"id": 4, "result_type": 2, "body": {{"constant": {{"bool": true}}}}}},
            {{"id": 5, "result_type": 2, "body": {{"constant": {{"bool": false}}}}}},
            {{"id": 6, "result_type": 1, "body": {{"constant": {{"int64": 7}}}}}}
          ],
          "resources": [],
          "contracts": [{{"id": 1, "kind": "component", "digest": {{"algorithm": "sha256", "domain": "component-contract", "hex": "{HEX}"}}}}],
          "run_parameters": [
            {{"id": 1, "name": "p1", "type": 1, "value_slot": 1}},
            {{"id": 2, "name": "p2", "type": 2, "value_slot": 2}}
          ],
          "workflow_outputs": [],
          "computations": [
            {{"id": 1, "outputs": [], "body": {ROOT_BODY}}},
            {{"id": 2, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}},
            {{"id": 3, "outputs": [], "body": {{"invoke": {{"contract": 1, "inputs": [], "resources": []}}}}}}
          ],
          "root": 1
        }}"#,
        HEX = "a".repeat(64),
        ROOT_BODY = root_body,
    );
    serde_json::from_str(&source).unwrap()
}

/// SELECT fixture: the RunStarted turn carries exactly one real internal
/// decision (`SelectCaseChosen` ordinal 2).
pub fn select_document() -> SemanticIrDocument {
    bare_document(
        r#"{"select": {"selector": 3, "cases": [
            {"ordinal": 1, "child": 2}, {"ordinal": 2, "child": 3}]}}"#,
    )
}

/// The pinned plan over a leaked fixture document set (test-scoped).
pub fn pinned_plan(
    document: SemanticIrDocument,
) -> (PlanPin, ReferencePlanInput<'static, 'static>) {
    let document: &'static SemanticIrDocument = Box::leak(Box::new(document));
    let fixture_schema =
        include_str!("../../../../spec/conformance/semantic-core/schema-universe.afidl");
    let compiled = af_idl::compile(fixture_schema).expect("fixture schema compiles");
    let universe: &'static TypeSchemaUniverse = Box::leak({
        let mut universe = TypeSchemaUniverse::new();
        universe
            .insert_compiled(&compiled)
            .expect("fixture registers");
        Box::new(universe)
    });
    let plan = ReferencePlanInput::new(
        document,
        universe,
        ReferenceProfile {
            semantics_version: SEMANTICS_VERSION.to_owned(),
            max_task_attempts: 2,
        },
    )
    .expect("fixture plan validates");
    // The normative module set for the IR digest (same sources the
    // conformance pipelines use).
    let repo_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root");
    let read_normative = |name: &str| {
        std::fs::read_to_string(repo_root.join("spec/idl").join(name))
            .unwrap_or_else(|error| panic!("cannot read spec/idl/{name}: {error}"))
    };
    let module_set: &'static af_idl::CompiledModuleSet = Box::leak(Box::new(
        af_idl::compile_module_set(&[
            (
                "semantic-core.afidl".to_owned(),
                read_normative("semantic-core.afidl"),
            ),
            (
                "semantic-ir.afidl".to_owned(),
                read_normative("semantic-ir.afidl"),
            ),
        ])
        .expect("the normative module set compiles"),
    ));
    let ir_digest = document.digest(module_set).expect("fixture IR digest");
    let pin = PlanPin {
        ir_digest_hex: ir_digest.hex().to_owned(),
        semantics_version: SEMANTICS_VERSION.to_owned(),
        max_task_attempts: 2,
    };
    (pin, plan)
}

/// A booted store: journal initialized, owner acquired, `RunStarted`
/// interpreted by turn 1 — the canonical bootstrap every scenario starts
/// from (over the given plan document).
pub struct Booted {
    pub store: DurabilityStore,
    pub fence: JournalWriterFence,
    pub plan_pin: PlanPin,
    pub plan: ReferencePlanInput<'static, 'static>,
}

/// Boots the canonical scenario over the given document.
pub fn boot_with(document: SemanticIrDocument) -> Booted {
    let (plan_pin, plan) = pinned_plan(document);
    let mut store = DurabilityStore::new(RunIdentity {
        run_id: RUN_ID.to_owned(),
        epoch: ExecutionEpoch(0),
    });
    let seq = store.initialize_run().expect("RunStarted appended");
    assert_eq!(seq, 1, "RunStarted is fixed at seq 1");
    store.acquire_ownership("owner-1").expect("first owner");
    let fence = store.current_fence().expect("owner fence");
    let (proposal, _outcome) =
        build_verified_proposal(&store, &plan, &fence, 1, Some(1)).expect("bootstrap turn");
    match store
        .commit_turn(&fence, proposal)
        .expect("bootstrap commit")
    {
        TurnCommitOutcome::Committed(_) => {}
        TurnCommitOutcome::IdempotentDuplicate(record) => panic!(
            "bootstrap turn must be a fresh commit, got idempotent duplicate of {:?}",
            record.turn
        ),
    }
    Booted {
        store,
        fence,
        plan_pin,
        plan,
    }
}

/// Boots the default SEQUENCE scenario.
pub fn boot() -> Booted {
    boot_with(sequence_two_invokes_document())
}

/// Boots the SELECT scenario (bootstrap turn carries one real decision).
pub fn boot_select() -> Booted {
    boot_with(select_document())
}

/// One external candidate.
pub fn candidate(key: &str, payload: EventPayload) -> ExternalSemanticCandidate {
    ExternalSemanticCandidate {
        run_id: RUN_ID.to_owned(),
        source: "platform".to_owned(),
        target: String::new(),
        execution_epoch: ExecutionEpoch(0),
        event_key: key.to_owned(),
        payload,
        dedupe: DedupeInput(format!("dedupe/{key}")),
    }
}

/// The full owner cycle: durable ingress → gate admission → verified turn
/// proposal → atomic `AppendTurn` commit. Returns the live outcome.
pub fn admit_process_commit(
    booted: &mut Booted,
    turn_no: u64,
    candidate: ExternalSemanticCandidate,
) -> LiveTurnOutcome {
    let order = booted.store.offer_candidate(candidate).expect("ingress");
    let admission = booted
        .store
        .admit_candidate(&booted.fence, order)
        .expect("gate admits");
    let seq = match admission {
        af_durability::AppendOutcome::Accepted { journal_seq, .. } => journal_seq,
        af_durability::AppendOutcome::Duplicate { journal_seq } => {
            panic!("scenario expects a fresh acceptance, got duplicate at {journal_seq}")
        }
    };
    let (proposal, outcome) = build_verified_proposal(
        &booted.store,
        &booted.plan,
        &booted.fence,
        turn_no,
        Some(seq),
    )
    .expect("turn proposal");
    match booted
        .store
        .commit_turn(&booted.fence, proposal)
        .expect("AppendTurn commits")
    {
        TurnCommitOutcome::Committed(_) => {}
        af_durability::TurnCommitOutcome::IdempotentDuplicate(record) => {
            panic!(
                "scenario expects a fresh commit, got idempotent duplicate of turn {:?}",
                record.turn
            )
        }
    }
    outcome
}

/// A no-event scheduling turn (gate open; commands only).
pub fn scheduling_turn(booted: &mut Booted, turn_no: u64) -> LiveTurnOutcome {
    let (proposal, outcome) =
        build_verified_proposal(&booted.store, &booted.plan, &booted.fence, turn_no, None)
            .expect("scheduling proposal");
    match booted
        .store
        .commit_turn(&booted.fence, proposal)
        .expect("scheduling commit")
    {
        TurnCommitOutcome::Committed(_) => {}
        af_durability::TurnCommitOutcome::IdempotentDuplicate(record) => {
            panic!(
                "scenario expects a fresh commit, got idempotent duplicate of turn {:?}",
                record.turn
            )
        }
    }
    outcome
}

/// Commits the turn for the already-admitted head fact (gate closed on it).
pub fn build_and_commit_from_admitted(booted: &mut Booted, turn_no: u64) -> LiveTurnOutcome {
    let head = booted
        .store
        .journal()
        .last()
        .map_or(0, |envelope| envelope.journal_seq);
    let (proposal, outcome) = build_verified_proposal(
        &booted.store,
        &booted.plan,
        &booted.fence,
        turn_no,
        Some(head),
    )
    .expect("turn proposal");
    match booted
        .store
        .commit_turn(&booted.fence, proposal)
        .expect("AppendTurn commits")
    {
        TurnCommitOutcome::Committed(_) => {}
        af_durability::TurnCommitOutcome::IdempotentDuplicate(record) => {
            panic!(
                "scenario expects a fresh commit, got idempotent duplicate of turn {:?}",
                record.turn
            )
        }
    }
    outcome
}
