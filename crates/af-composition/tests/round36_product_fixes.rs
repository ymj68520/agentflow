//! Round36 focused product-affecting runtime counterexamples.
//! New small dedicated target; deterministic local adapters only.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use af_composition::adapter_profile::{ProfileStore, profile_from_value, seal_profiles};
use af_composition::durable_takeover::{
    FACT_KIND_R32_EFFECT_OCCUPANCY, R32HostAuthority, verify_round34_owner_grant,
};
use af_composition::{
    AdapterBindingRequest, AdapterHandler, AdapterIdentity, AdapterKind, AdapterRegistry,
    CompileWorld, DeferredEffectQueue, EchoToolAdapter, LocalDataOperation, LocalDataToolAdapter,
    ModelAction, ModelAdapter, ModelRequest, ModelResponse, RunRepository, ToolDefinition,
    WorkflowDocument, adapter_digest, local_data::validate_compare,
};
use serde_json::json;

struct CountingModel {
    identity: AdapterIdentity,
    calls: Arc<AtomicUsize>,
}

impl CountingModel {
    fn answer(&self, request: &ModelRequest) -> ModelResponse {
        self.calls.fetch_add(1, Ordering::SeqCst);
        ModelResponse::Action(ModelAction::Final {
            answer: format!("round36-local-answer={}", request.task),
        })
    }
}

impl ModelAdapter for CountingModel {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ModelRequest) -> ModelResponse {
        self.answer(request)
    }

    fn invoke_with_profile(
        &self,
        request: &ModelRequest,
        _profile: &af_composition::adapter_profile::AdapterProfile,
        _tool_executions: u32,
    ) -> Option<ModelResponse> {
        Some(self.answer(request))
    }
}

fn sandbox(name: &str) -> PathBuf {
    let root = std::env::temp_dir()
        .join(format!(
            "agentflow-r36-product-fixes-{}",
            std::process::id()
        ))
        .join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

fn model_workflow() -> WorkflowDocument {
    WorkflowDocument::parse(
        &json!({
            "format": "agentflow.workflow.experimental",
            "format_version": 1,
            "name": "round36-missing-material",
            "root": "m1",
            "nodes": [
                {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
                {"id": "m1", "kind": "agent", "component": "model-a"},
                {"id": "answer", "kind": "output", "name": "answer"}
            ],
            "edges": [
                {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
                {"from": "m1", "from_port": "out", "to": "answer", "to_port": "in"}
            ],
            "components": [{
                "name": "model-a", "version": "1.0.0", "role": "agent",
                "behavior": "react_model", "prefix": "search",
                "assembly_pin": "experimental-sim/model-a@1.0.0",
                "support": "simulated"
            }]
        })
        .to_string(),
    )
    .expect("model workflow")
}

fn sealed_counting_handler(calls: Arc<AtomicUsize>) -> (AdapterRegistry, AdapterHandler, String) {
    let mut registry = AdapterRegistry::new();
    let identity = AdapterIdentity {
        id: "model-r36".to_owned(),
        version: "1.0.0".to_owned(),
        contract_pin: AdapterIdentity::pin_for("model-r36", "1.0.0"),
        kind: AdapterKind::Model,
        implementation_digest: adapter_digest(&json!({"adapter": "round36-counting-model"})),
        capabilities: vec!["pure".to_owned()],
    };
    registry
        .register_model(Arc::new(CountingModel { identity, calls }))
        .expect("register counting model");
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("search", "v1", "r36-profile-catalog").expect("catalog tool"),
        ))
        .expect("register catalog tool");
    let snapshot = registry
        .bind(&[AdapterBindingRequest {
            component: "model-a",
            adapter_id: "model-r36",
            role: "agent",
        }])
        .expect("bind");
    let profile = profile_from_value(
        &json!({
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": "shared-r36-model",
            "profile_version": "1.0.0",
            "implementation_id": "model-r36",
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": "search", "final_on_observation": "true"},
            "tool_catalog": ["search"],
            "tool_call_limit": 1,
            "prompt_template": "task={task}\nobs={observation}",
            "context_fields": ["task", "observation"],
            "input_type": "string",
            "output_type": "string",
            "failure_types": ["capability"],
            "model_budget": 1,
            "tool_budget": 1
        }),
        &registry,
    )
    .expect("profile");
    let profile_digest = profile.profile_digest.clone();
    let mut store = ProfileStore::new();
    store.register(profile).expect("register profile");
    let admission = seal_profiles(
        &store,
        &registry,
        &[("model-a", "shared-r36-model", "1.0.0")],
        &BTreeMap::from([("model-a".to_owned(), "model-r36".to_owned())]),
    )
    .expect("seal");
    let handler = AdapterHandler::with_profiles(
        &registry,
        snapshot,
        Some(admission),
        Arc::new(Mutex::new(Vec::new())),
    )
    .expect("handler")
    .with_deferred_effects(
        Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
            af_composition::EffectExecutionMode::Automatic,
        ))),
        None,
    );
    (registry, handler, profile_digest)
}

fn start_run(
    approved: &Path,
    run_root: &Path,
    run_id: &str,
    handler: AdapterHandler,
) -> RunRepository {
    let authority = R32HostAuthority::open(approved).expect("authority");
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    repo.set_historical_access_context("sess-r36-fixes", "proj-r36-fixes");
    repo.enable_durable_store(run_root);
    repo.prepare_run(
        &model_workflow(),
        &BTreeMap::from([("task".to_owned(), "missing-material".to_owned())]),
        Some(run_id),
    )
    .expect("prepare");
    let owner_id = authority.new_owner_id("round36-initial");
    let access = repo.historical_access_context().clone();
    let grant = authority
        .issue_grant(run_root, run_id, &access, "execute_initial", &owner_id)
        .expect("grant");
    repo.start_driver_with_handler_r32(run_id, handler, &authority, &grant)
        .expect("R32 start");
    repo
}

#[test]
fn shared_profile_material_missing_refuses_before_occupancy_or_business() {
    verify_round34_owner_grant().expect("Round34 owner grant");
    let approved = sandbox("missing-profile-material/approved");
    let run_root = approved.join("runs");
    let calls = Arc::new(AtomicUsize::new(0));
    let (_registry, handler, profile_digest) = sealed_counting_handler(Arc::clone(&calls));
    let mut repo = start_run(&approved, &run_root, "r36-missing-material", handler);
    repo.arm_r32_effect_fault("missing_profile_material")
        .expect("arm exact material loss");
    let error = repo
        .advance_run("r36-missing-material", 8)
        .expect_err("missing ceiling material must fail closed");
    assert_eq!(
        error.code(),
        "shared_profile_budget_material_missing",
        "{error}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0, "zero business calls");
    let facts = repo.durable_facts("r36-missing-material").expect("facts");
    assert!(
        facts
            .iter()
            .all(|fact| fact.fact_kind != FACT_KIND_R32_EFFECT_OCCUPANCY),
        "no occupancy may be published before the missing-material refusal"
    );
    assert!(
        !profile_digest.is_empty(),
        "the counterexample must use a genuinely sealed shared Profile"
    );
    repo.shutdown();

    // Positive control with the same adapter and intact Profile material: the
    // refusal above is caused by missing material, not by a broken model or by
    // substituting ordinary cumulative budget consumption.
    let (_registry, handler, _) = sealed_counting_handler(Arc::clone(&calls));
    let mut control = start_run(&approved, &run_root, "r36-material-intact", handler);
    let progress = control
        .advance_run("r36-material-intact", 16)
        .expect("intact material executes");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "exactly one control business call"
    );
    let control_facts = control
        .durable_facts("r36-material-intact")
        .expect("control facts");
    assert_eq!(
        control_facts
            .iter()
            .filter(|fact| fact.fact_kind == FACT_KIND_R32_EFFECT_OCCUPANCY)
            .count(),
        1
    );
    control.shutdown();
}

#[test]
fn independent_validation_rules_accept_correct_data_and_reject_wrong_count() {
    let correct =
        json!({"count": 2, "items": [{"line": 1, "text": "ERROR alpha"}], "truncated": false});
    let params = |left: serde_json::Value| {
        json!({
            "left": left,
            "right": {},
            "required": [
                {"path": "/count", "type": "number", "value": 2},
                {"path": "/items", "type": "array"},
                {"path": "/items/0/line", "type": "number"},
                {"path": "/items/0/text", "type": "string"},
                {"path": "/truncated", "type": "boolean"}
            ],
            "expect_equal": false
        })
    };
    let accepted = validate_compare(&params(correct.clone())).expect("validate correct data");
    assert_eq!(accepted["valid"], true, "{accepted}");
    assert_eq!(
        accepted["equal"], false,
        "validation does not compare B with itself"
    );
    let rejected = validate_compare(&params(
        json!({"count": 3, "items": [], "truncated": false}),
    ))
    .expect("wrong data is a validation result, not a directive");
    assert_eq!(rejected["valid"], false, "{rejected}");
    assert!(
        rejected["errors"]
            .as_array()
            .expect("errors")
            .iter()
            .any(|error| error["error"] == "value_mismatch" && error["path"] == "/count"),
        "the independent expected count must explicitly reject wrong data: {rejected}"
    );
}

#[test]
fn typed_local_validate_accepts_transport_envelope_and_independent_rules() {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            LocalDataToolAdapter::with_result_cap(
                "local-validate",
                "1.0.0",
                LocalDataOperation::ValidateCompare,
                128,
            )
            .expect("local adapter"),
        ))
        .expect("register local validate");
    let definition = ToolDefinition::from_value(
        &serde_json::from_str(include_str!(
            "../editor/apps/app-b-team/profiles/local-validate-f1b9f157733c.profile.json"
        ))
        .expect("definition JSON"),
        &registry,
    )
    .expect("canonical ToolDefinition");
    let args = "left=obs=local-json:json:{\"count\":2,\"items\":[{\"line\":2,\"text\":\"ERROR disk full on node7\"},{\"line\":4,\"text\":\"ERROR timeout on node9\"}],\"truncated\":false};right=json:%7B%7D;parse_json=true;required=json:[%7B\"path\":\"/count\",\"type\":\"number\"%7D,%7B\"path\":\"/items\",\"type\":\"array\"%7D,%7B\"path\":\"/items/0/line\",\"type\":\"number\"%7D,%7B\"path\":\"/items/0/text\",\"type\":\"string\"%7D,%7B\"path\":\"/truncated\",\"type\":\"boolean\"%7D];expect_equal=false";
    definition
        .validate_params(args)
        .expect("typed parameters must accept the real orchestration envelope");
    let validated = validate_compare(&json!({
        "left": "obs=local-json:json:{\"count\":2,\"items\":[{\"line\":2,\"text\":\"ERROR disk full on node7\"},{\"line\":4,\"text\":\"ERROR timeout on node9\"}],\"truncated\":false}",
        "right": {},
        "parse_json": true,
        "required": [
            {"path": "/count", "type": "number"},
            {"path": "/items", "type": "array"},
            {"path": "/items/0/line", "type": "number"},
            {"path": "/items/0/text", "type": "string"},
            {"path": "/truncated", "type": "boolean"}
        ],
        "expect_equal": false
    }))
    .expect("independent validation");
    assert_eq!(validated["valid"], true, "{validated}");
}
