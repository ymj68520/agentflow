//! Round17 extensible model/provider/tool ecosystem (new dedicated target;
//! may run as a whole).
//!
//! Cases:
//! * A — a brand-new local model and tool implementation enter the real
//!   runtime through the public registration APIs only; the handler's core
//!   dispatch, the compiler and the reducer are not modified.
//! * B — two models in one harness bind different profiles with disjoint
//!   tool catalogs and decide independently, without cross-talk.
//! * C — two tools with different parameter and return schemas are validated
//!   by the identity of the tool that actually ran.
//! * D — unknown tools, illegal actions, bad parameters and exhausted budgets
//!   are refused at the legal stage with no extra business call.
//! * E — loop and retry iterations carry distinct invocation identities; a
//!   repeated or conflicting request is refused.
//! * F — model faults, tool failures and rejected results pass through real
//!   runtime recovery or terminal failure with honest budget accounting.
//! * G — after a profile version change the old run keeps its binding and a
//!   new run re-admits.
//! * Memory — an asset-handle conflict on proposal acceptance leaves no
//!   partial commit behind, and the retry acceptance still works.

use std::collections::BTreeMap;
use std::sync::Arc;

use af_composition::adapter::{
    AdapterFault, AdapterIdentity, AdapterKind, AdapterRegistry, AdapterSnapshot, ToolAdapter,
    ToolRequest, ToolResult, adapter_digest, invocation_key, request_digest,
};
use af_composition::execute::{InvocationHandler, InvocationReply, InvocationRequest};
use af_composition::extension::{
    DeterministicLocalTransport, ProviderDefinition, ToolDefinition, TransportModelAdapter,
};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, SessionManager,
    WorkflowDocument, example_adapter_registry,
};
use serde_json::{Value, json};

fn two_model_graph(with_t2: bool) -> String {
    let mut nodes = vec![
        json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
        json!({"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model", "prefix": "search", "version": "1.0.0"}),
        json!({"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0"}),
        json!({"id": "m2", "kind": "model", "component": "model-b", "behavior": "react_model", "prefix": "echo", "version": "1.0.0"}),
    ];
    let mut edges = vec![
        json!({"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}),
        json!({"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"}),
        json!({"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"}),
        json!({"from": "task", "from_port": "out", "to": "m2", "to_port": "in"}),
    ];
    let mut children = vec!["m1", "t1", "m2"];
    if with_t2 {
        nodes.push(json!({"id": "t2", "kind": "tool", "component": "tool-b", "behavior": "echo", "version": "1.0.0"}));
        edges.push(json!({"from": "m2", "from_port": "out", "to": "t2", "to_port": "in"}));
        children.push("t2");
    }
    nodes.push(json!({"id": "main", "kind": "sequence", "children": children}));
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round17-two-models",
        "version": "1.0.0",
        "root": "main",
        "nodes": nodes,
        "edges": edges,
    })
    .to_string()
}

fn direct_tool_graph(id: &str, component: &str, behavior: &str) -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": id,
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "work", "kind": "tool", "component": component, "behavior": behavior, "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["work"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "work", "to_port": "in"}]
    })
    .to_string()
}

fn loop_graph(component: &str) -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round17-loop",
        "version": "1.0.0",
        "root": "iter",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "work", "kind": "tool", "component": component, "behavior": "echo", "version": "1.0.0"},
            {"id": "iter", "kind": "foreach", "items": ["alpha", "beta"], "body": "work"}
        ],
        "edges": [{"from": "iter", "from_port": "item", "to": "work", "to_port": "in"}]
    })
    .to_string()
}

fn retry_graph(component: &str) -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round17-retry",
        "version": "1.0.0",
        "root": "again",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "work", "kind": "tool", "component": component, "behavior": "echo", "version": "1.0.0"},
            {"id": "again", "kind": "retry", "child": "work"}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "work", "to_port": "in"}]
    })
    .to_string()
}

fn memory_graph(id: &str, scope: &str, identity: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental", "id": id, "version": "1.0.0", "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
            {"id": "read", "kind": "context", "component": format!("{id}-read"), "behavior": "memory_read",
             "prefix": format!("key=topic;scope={scope};identity={identity}"), "version": "1.0.0"},
            {"id": "model", "kind": "model", "component": format!("{id}-model"), "behavior": "prefix", "prefix": "decision", "version": "1.0.0"},
            {"id": "proposal", "kind": "context", "component": format!("{id}-proposal"), "behavior": "memory_propose",
             "prefix": format!("key=topic;scope={scope};identity={identity};next_version=2"), "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["read", "model", "proposal"]}
        ],
        "edges": [
            {"from": "snap", "from_port": "out", "to": "read", "to_port": "in"},
            {"from": "read", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "proposal", "to_port": "in"},
            {"from": "snap", "from_port": "out", "to": "proposal", "to_port": "context"}
        ]
    })
}

fn profile_document(
    profile_id: &str,
    version: &str,
    implementation: (&str, &str),
    default_tool: &str,
    catalog: &[&str],
    final_on_observation: bool,
    model_budget: u64,
) -> Value {
    json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": profile_id,
        "profile_version": version,
        "implementation_id": implementation.0,
        "implementation_version": implementation.1,
        "kind": "model",
        "config": {
            "default_tool": default_tool,
            "final_on_observation": if final_on_observation { "true" } else { "false" },
        },
        "tool_catalog": catalog,
        "tool_call_limit": 4,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": model_budget,
        "tool_budget": 8,
    })
}

fn runtime() -> AgentRuntime {
    let registry = example_adapter_registry().expect("registry");
    AgentRuntime::new(CompileWorld::load().expect("world"), registry)
}

fn assemble(text: &str) -> WorkflowDocument {
    let assembled = af_composition::user_harness::assemble_user_harness(text).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("parse")
}

fn bindings(rows: &[(&str, &str, &str)]) -> Vec<AgentAdapterBinding> {
    rows.iter()
        .map(|(component, adapter_id, role)| AgentAdapterBinding {
            component: (*component).to_owned(),
            adapter_id: (*adapter_id).to_owned(),
            role: (*role).to_owned(),
        })
        .collect()
}

fn definition_of(
    id: &str,
    workflow: &WorkflowDocument,
    task_input: &str,
    agent_bindings: Vec<AgentAdapterBinding>,
) -> AgentDefinition {
    AgentDefinition::new(
        id,
        "1.0.0",
        workflow.clone(),
        task_input,
        "answer",
        agent_bindings,
        vec!["worker".to_owned()],
    )
    .expect("definition")
}

fn call_rows(runtime: &AgentRuntime, run_id: &str) -> Vec<Value> {
    runtime
        .adapter_calls_for_run(run_id)
        .iter()
        .map(|call| {
            json!({
                "occurrence": call.occurrence,
                "invocation_id": call.invocation_id,
                "component": call.component,
                "adapter_id": call.adapter_id,
                "kind": call.kind,
                "attempt": call.attempt,
                "request_digest": call.request_digest,
                "profile_digest": call.profile_digest,
                "outcome": call.outcome,
            })
        })
        .collect()
}

fn outcomes(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .map(|row| row["outcome"].as_str().unwrap_or_default().to_owned())
        .collect()
}

// ---------------------------------------------------------------------------
// Case A: a new tool implementation defined entirely outside the core crate.
// ---------------------------------------------------------------------------

/// A test-local deterministic tool with typed `word=<value>` parameters. It is
/// implemented here, outside `af-composition`, to prove that a new tool enters
/// the real runtime through the public [`ToolAdapter`] registration interface
/// alone — no handler branch, no compiler change, no reducer change.
struct ShoutToolAdapter {
    identity: AdapterIdentity,
}

impl ShoutToolAdapter {
    fn new(id: &str, version: &str) -> Self {
        let canonical = json!({
            "adapter": "shout_tool_external",
            "id": id,
            "version": version,
        });
        Self {
            identity: AdapterIdentity {
                id: id.to_owned(),
                version: version.to_owned(),
                contract_pin: AdapterIdentity::pin_for(id, version),
                kind: AdapterKind::Tool,
                implementation_digest: adapter_digest(&canonical),
                capabilities: vec!["tool_invocation".to_owned()],
            },
        }
    }
}

impl ToolAdapter for ShoutToolAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ToolRequest) -> ToolResult {
        let Some((name, value)) = request.args.split_once('=') else {
            return ToolResult::Fault(AdapterFault::BadParameters);
        };
        if name != "word" || value.trim().is_empty() {
            return ToolResult::Fault(AdapterFault::BadParameters);
        }
        ToolResult::Observation {
            observation: format!("SHOUT:{}", value.to_uppercase()),
        }
    }
}

fn shout_definition() -> Value {
    json!({
        "format": "agentflow.tool-definition.experimental",
        "tool_id": "shout",
        "version": "1.0.0",
        "implementation_id": "shout",
        "implementation_version": "1.0.0",
        "params": [
            {"name": "word", "value_type": "string", "required": true, "max_bytes": 64},
        ],
        "returns": {"value_type": "string", "max_bytes": 64},
        "capabilities": ["text_transform"],
        "side_effect": "pure",
        "max_request_bytes": 128,
    })
}

#[test]
fn case_a_new_local_model_and_tool_enter_runtime_without_core_changes() {
    let mut agent = runtime();
    // The test-local tool implementation is registered through the public
    // trait interface, then given a typed definition through the extension
    // API. No handler branch, compiler or reducer is involved.
    agent
        .registry_mut()
        .register_tool(Arc::new(ShoutToolAdapter::new("shout", "1.0.0")))
        .expect("register shout");
    let shout =
        ToolDefinition::from_value(&shout_definition(), agent.registry()).expect("definition");
    agent.register_tool_definition(shout).expect("define");

    // The transport model is built from a model contract and registered like
    // any other implementation; the provider definition that offers it is
    // verified against the live registry afterwards.
    let model = af_composition::extension::ModelDefinition {
        model_id: "route-model".to_owned(),
        version: "2.0.0".to_owned(),
        implementation_id: "route-model".to_owned(),
        implementation_version: "2.0.0".to_owned(),
        implementation_pin: af_composition::adapter::AdapterIdentity::pin_for(
            "route-model",
            "2.0.0",
        ),
        implementation_digest: String::new(),
        params: Vec::new(),
        prompt_template: "task={task}\nobs={observation}".to_owned(),
        context_fields: vec!["task".to_owned(), "observation".to_owned()],
        tool_catalog: vec!["search".to_owned()],
        max_input_bytes: 1024,
        max_output_bytes: 512,
        model_budget: 8,
        tool_budget: 8,
        failure_types: Vec::new(),
        response_type: "action-envelope".to_owned(),
        failure_policy: "fail-closed".to_owned(),
        definition_digest: String::new(),
    };
    let transport_model = TransportModelAdapter::new(model, Arc::new(DeterministicLocalTransport));
    agent
        .registry_mut()
        .register_model(Arc::new(transport_model))
        .expect("register route-model");
    let provider = ProviderDefinition::from_value(&provider_document(), agent.registry())
        .expect("provider verifies the live implementation");
    agent
        .providers_mut()
        .register(provider)
        .expect("register provider");
    let providers = agent.providers();
    assert_eq!(providers.len(), 1);
    assert!(providers.model("route-model", "2.0.0").is_some());

    // Model chain through the new transport model: first turn selects the
    // first catalog tool through the deterministic policy, the tool executes,
    // and the second turn finalizes on the observation.
    let workflow = assemble(&two_model_graph(false));
    let definition = definition_of(
        "round17-chain",
        &workflow,
        "task",
        bindings(&[
            ("model-a", "route-model", "agent"),
            ("tool-a", "search", "tool"),
            ("model-b", "route-model", "agent"),
            ("tool-b", "echo", "tool"),
        ]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round17-chain", "1.0.0", "primary")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "research tides", Some("run-case-a"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 16).expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

    let rows = call_rows(&agent, "run-case-a");
    let model_rows: Vec<&Value> = rows.iter().filter(|row| row["kind"] == "model").collect();
    assert_eq!(model_rows.len(), 2, "{rows:?}");
    assert_eq!(model_rows[0]["adapter_id"], "route-model");
    assert_eq!(outcomes(&rows).iter().filter(|o| *o == "action").count(), 2);
    assert_eq!(
        outcomes(&rows)
            .iter()
            .filter(|o| *o == "observation")
            .count(),
        1,
        "{rows:?}"
    );
    // Full call correlation: run id, occurrence, attempt and request digest.
    for row in &rows {
        assert_eq!(row["attempt"], 1);
        assert!(row["occurrence"].as_str().unwrap_or("").contains("op"));
        assert!(row["request_digest"].as_str().unwrap_or("").len() == 64);
    }
    let first_model = rows
        .iter()
        .find(|row| row["kind"] == "model")
        .expect("model row");
    assert_eq!(first_model["invocation_id"], rows[0]["invocation_id"]);

    // Direct tool node through the new typed tool: the plain argument string
    // is validated against the tool definition, then executed.
    let direct = assemble(&direct_tool_graph("round17-direct", "work", "echo"));
    let direct_definition = definition_of(
        "round17-direct",
        &direct,
        "task",
        bindings(&[("work", "shout", "tool")]),
    );
    agent
        .register_definition(direct_definition)
        .expect("register");
    let instance = agent
        .instantiate("round17-direct", "1.0.0", "shouter")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "word=tides", Some("run-case-a-direct"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 8).expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    let rows = call_rows(&agent, "run-case-a-direct");
    assert_eq!(
        outcomes(&rows),
        vec!["observation"],
        "rows={rows:?} all={:?}",
        agent.adapter_calls()
    );
    assert_eq!(rows[0]["adapter_id"], "shout");
}

fn provider_document() -> Value {
    json!({
        "format": "agentflow.provider-definition.experimental",
        "provider_id": "local-provider",
        "version": "1.0.0",
        "kind": "local-deterministic",
        "models": [
            {
                "model_id": "route-model",
                "version": "2.0.0",
                "implementation_id": "route-model",
                "implementation_version": "2.0.0",
                "tool_catalog": ["search"],
                "max_input_bytes": 1024,
                "max_output_bytes": 512,
            }
        ],
    })
}

// ---------------------------------------------------------------------------
// Direct handler-level identity coverage (case E at the contract boundary).
// ---------------------------------------------------------------------------

#[test]
fn case_e_attempt_identity_conflict_and_duplicate_at_the_handler() {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            af_composition::adapter::EchoToolAdapter::new("echo", "1", "p").expect("echo"),
        ))
        .expect("register");
    let snapshot: AdapterSnapshot = registry
        .bind(&[af_composition::adapter::AdapterBindingRequest {
            component: "echo-c",
            adapter_id: "echo",
            role: "tool",
        }])
        .expect("bind");
    let mut handler =
        af_composition::adapter::AdapterHandler::new(&registry, snapshot).expect("handler");

    let request = InvocationRequest {
        occurrence: "op3:iter.0/iter.0".into(),
        node_id: "loop-work".into(),
        component: "echo-c".into(),
        role: "tool",
        attempt: 1,
        inputs: BTreeMap::from([("in".to_owned(), "action=tool&tool=echo&args=alpha".into())]),
    };
    assert!(matches!(
        handler.complete(&request),
        InvocationReply::Succeeded { .. }
    ));
    // Exact re-delivery: duplicate, refused.
    match handler.complete(&request) {
        InvocationReply::Failed { failure } => assert_eq!(
            failure.as_deref(),
            Some("agentflow.test.semantic@1/AdapterDuplicateCompletion")
        ),
        reply @ InvocationReply::Succeeded { .. } => {
            panic!("re-delivery unexpectedly completed: {reply:?}")
        }
    }
    // Same attempt, different resolved inputs: conflict, refused even though
    // the historical unescaped fingerprint would have treated it as fresh.
    let conflicting = InvocationRequest {
        inputs: BTreeMap::from([("in".to_owned(), "action=tool&tool=echo&args=beta".into())]),
        ..request.clone()
    };
    match handler.complete(&conflicting) {
        InvocationReply::Failed { failure } => assert_eq!(
            failure.as_deref(),
            Some("agentflow.test.semantic@1/AdapterAttemptConflict")
        ),
        reply @ InvocationReply::Succeeded { .. } => {
            panic!("conflicting attempt unexpectedly completed: {reply:?}")
        }
    }
    // The same content on a genuinely new occurrence is a new iteration.
    let next_iteration = InvocationRequest {
        occurrence: "op3:iter.1/iter.0".into(),
        ..request
    };
    assert!(matches!(
        handler.complete(&next_iteration),
        InvocationReply::Succeeded { .. }
    ));
    // Length-prefixed identities cannot alias across separator characters.
    let hostile = invocation_key(&["node#1|extra", "2"]);
    assert_ne!(hostile, invocation_key(&["node", "1|extra2"]));
    assert_eq!(
        request_digest(&BTreeMap::from([
            ("a".to_owned(), "1".to_owned()),
            ("a|b".to_owned(), "c=d".to_owned()),
        ])),
        request_digest(&BTreeMap::from([
            ("a|b".to_owned(), "c=d".to_owned()),
            ("a".to_owned(), "1".to_owned()),
        ])),
        "digest is order-independent but shape-sensitive"
    );
}

// ---------------------------------------------------------------------------
// Case B: two models, different profiles, disjoint catalogs, no cross-talk.
// ---------------------------------------------------------------------------

#[test]
fn case_b_two_models_with_disjoint_profiles_decide_independently() {
    let mut agent = runtime();
    let pa = af_composition::adapter_profile::profile_from_value(
        &profile_document(
            "pa",
            "1.0.0",
            ("react-model", "1.0.0"),
            "search",
            &["search"],
            false,
            8,
        ),
        agent.registry(),
    )
    .expect("profile a");
    let pb = af_composition::adapter_profile::profile_from_value(
        &profile_document(
            "pb",
            "1.0.0",
            ("react-model", "1.0.0"),
            "echo",
            &["echo"],
            false,
            8,
        ),
        agent.registry(),
    )
    .expect("profile b");
    agent
        .profiles_mut()
        .register(pa.clone())
        .expect("register a");
    agent
        .profiles_mut()
        .register(pb.clone())
        .expect("register b");

    let workflow = assemble(&two_model_graph(true));
    let definition = definition_of(
        "round17-two-profiles",
        &workflow,
        "task",
        bindings(&[
            ("model-a", "react-model", "agent"),
            ("tool-a", "search", "tool"),
            ("model-b", "react-model", "agent"),
            ("tool-b", "echo", "tool"),
        ]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round17-two-profiles", "1.0.0", "paired")
        .expect("instance");
    // Disjoint catalogs: the seal succeeds and records per-scope ownership.
    agent
        .seal_instance_profiles(
            &instance,
            &[("model-a", "pa", "1.0.0"), ("model-b", "pb", "1.0.0")],
        )
        .expect("seal disjoint");
    // The same tool claimed by a different profile is refused at the seal.
    let pc = af_composition::adapter_profile::profile_from_value(
        &profile_document(
            "pc",
            "1.0.0",
            ("react-model", "1.0.0"),
            "search",
            &["search"],
            false,
            8,
        ),
        agent.registry(),
    )
    .expect("profile c");
    agent.profiles_mut().register(pc).expect("register c");
    let second = agent
        .instantiate("round17-two-profiles", "1.0.0", "clashing")
        .expect("instance");
    let error = agent
        .seal_instance_profiles(
            &second,
            &[("model-a", "pa", "1.0.0"), ("model-b", "pc", "1.0.0")],
        )
        .expect_err("overlapping catalogs must be refused");
    assert_eq!(error.code(), "profile_tool_catalog_conflict");

    // One profile referenced by two nodes is one explicit shared scope.
    let shared = agent
        .instantiate("round17-two-profiles", "1.0.0", "shared-scope")
        .expect("instance");
    agent
        .seal_instance_profiles(
            &shared,
            &[("model-a", "pa", "1.0.0"), ("model-b", "pa", "1.0.0")],
        )
        .expect("shared profile scope seals");

    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "research tides", Some("run-case-b"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 16).expect("run");
    assert_eq!(
        progress.terminal.as_deref(),
        Some("succeeded"),
        "{progress:?}"
    );

    let rows = call_rows(&agent, "run-case-b");
    let tool_a = rows
        .iter()
        .find(|row| row["component"] == "tool-a")
        .expect("tool-a executed");
    let tool_b = rows
        .iter()
        .find(|row| row["component"] == "tool-b")
        .expect("tool-b executed");
    // The actual tool executions attribute to their owning profile scope.
    assert_eq!(tool_a["profile_digest"], json!(pa.profile_digest));
    assert_eq!(tool_b["profile_digest"], json!(pb.profile_digest));
    assert_eq!(tool_a["outcome"], "observation");
    assert_eq!(tool_b["outcome"], "observation");
    // Each model decided under its own profile digest.
    for row in rows.iter().filter(|row| row["kind"] == "model") {
        assert!(
            row["profile_digest"] == json!(pa.profile_digest)
                || row["profile_digest"] == json!(pb.profile_digest),
            "{row}"
        );
    }
}

// ---------------------------------------------------------------------------
// Case C: per-tool schemas validated by the identity of the tool that ran.
// ---------------------------------------------------------------------------

fn shout_definition_with_return_cap(max_bytes: usize) -> Value {
    let mut document = shout_definition();
    document["returns"]["max_bytes"] = json!(max_bytes);
    document
}

#[test]
fn case_c_tool_schemas_are_validated_by_the_actual_tool_identity() {
    let mut agent = runtime();
    agent
        .registry_mut()
        .register_tool(Arc::new(ShoutToolAdapter::new("shout", "1.0.0")))
        .expect("register shout");
    let search_def = ToolDefinition::from_value(
        &json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "search",
            "version": "1.0.0",
            "implementation_id": "search",
            "implementation_version": "1.0.0",
            "params": [
                {"name": "query", "value_type": "string", "required": true, "max_bytes": 64},
            ],
            "returns": {"value_type": "string", "max_bytes": 256},
            "side_effect": "pure",
        }),
        agent.registry(),
    )
    .expect("search definition");
    let shout_def =
        ToolDefinition::from_value(&shout_definition_with_return_cap(8), agent.registry())
            .expect("shout definition");
    agent
        .register_tool_definition(search_def)
        .expect("define search");
    agent
        .register_tool_definition(shout_def)
        .expect("define shout");

    // search: valid typed parameter, generous return cap.
    let direct = assemble(&direct_tool_graph("round17-c-search", "work", "echo"));
    let definition = definition_of(
        "round17-c-search",
        &direct,
        "task",
        bindings(&[("work", "search", "tool")]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round17-c-search", "1.0.0", "s")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "query=tides", Some("run-c-search"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 8).expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    let rows = call_rows(&agent, "run-c-search");
    assert_eq!(outcomes(&rows), vec!["observation"], "{rows:?}");
    assert_eq!(rows[0]["adapter_id"], "search");

    // shout: the observation exceeds this tool's own 8-byte return cap. The
    // call really executed and stays in the evidence, and the rejection is
    // classified on top of it — the budget-attributed execution is not lost.
    let direct = assemble(&direct_tool_graph("round17-c-shout", "work", "echo"));
    let definition = definition_of(
        "round17-c-shout",
        &direct,
        "task",
        bindings(&[("work", "shout", "tool")]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round17-c-shout", "1.0.0", "s")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "word=tides", Some("run-c-shout-over"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 8).expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("failed"));
    let rows = call_rows(&agent, "run-c-shout-over");
    assert_eq!(
        outcomes(&rows),
        vec!["observation", "adapter_output_limit"],
        "executed call plus classified rejection: {rows:?}"
    );
    assert_eq!(rows[0]["adapter_id"], "shout");

    // shout within its own cap succeeds.
    let instance = agent
        .instantiate("round17-c-shout", "1.0.0", "s2")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "word=hi", Some("run-c-shout-ok"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 8).expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

    // A request fitting one tool's schema but missing another tool's required
    // parameter is refused by the ACTUAL tool's contract, with no execution.
    let direct = assemble(&direct_tool_graph("round17-c-bad", "work", "echo"));
    let definition = definition_of(
        "round17-c-bad",
        &direct,
        "task",
        bindings(&[("work", "search", "tool")]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round17-c-bad", "1.0.0", "s")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "limit=3", Some("run-c-bad"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 8).expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("failed"));
    let rows = call_rows(&agent, "run-c-bad");
    assert_eq!(outcomes(&rows), vec!["adapter_bad_parameters"], "{rows:?}");
}

// ---------------------------------------------------------------------------
// Case D: illegal dispatch refused at the legal stage, no extra business call.
// ---------------------------------------------------------------------------

fn refusal_case(
    agent: &mut AgentRuntime,
    definition_id: &str,
    task: &str,
    run_id: &str,
) -> (Option<String>, Vec<Value>) {
    let direct = assemble(&direct_tool_graph(definition_id, "work", "echo"));
    let definition = definition_of(
        definition_id,
        &direct,
        "task",
        bindings(&[
            ("model-a", "react-model", "agent"),
            ("work", "search", "tool"),
        ]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate(definition_id, "1.0.0", "s")
        .expect("instance");
    agent
        .seal_instance_profiles(&instance, &[("model-a", "pd", "1.0.0")])
        .expect("seal");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, task, Some(run_id))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 8).expect("run");
    (progress.terminal, call_rows(agent, run_id))
}

#[test]
fn case_d_illegal_dispatch_is_refused_before_any_business_call() {
    let mut agent = runtime();
    let search_def = ToolDefinition::from_value(
        &json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "search",
            "version": "1.0.0",
            "implementation_id": "search",
            "implementation_version": "1.0.0",
            "params": [
                {"name": "query", "value_type": "string", "required": true, "max_bytes": 64},
            ],
            "returns": {"value_type": "string", "max_bytes": 256},
            "side_effect": "pure",
        }),
        agent.registry(),
    )
    .expect("search definition");
    agent.register_tool_definition(search_def).expect("define");
    let pd = af_composition::adapter_profile::profile_from_value(
        &profile_document(
            "pd",
            "1.0.0",
            ("react-model", "1.0.0"),
            "search",
            &["search"],
            true,
            8,
        ),
        agent.registry(),
    )
    .expect("profile");
    agent.profiles_mut().register(pd).expect("register");

    // A crafted action envelope naming an unauthorized tool is refused by the
    // sealed catalog with exactly one refusal row and no execution.
    let (terminal, rows) = refusal_case(
        &mut agent,
        "round17-d-ghost",
        "action=tool&tool=ghost&args=x",
        "run-d-ghost",
    );
    assert_eq!(terminal.as_deref(), Some("failed"));
    assert_eq!(
        outcomes(&rows),
        vec!["adapter_capability_refused"],
        "{rows:?}"
    );
    assert_eq!(rows[0]["adapter_id"], "search");

    // An empty tool name never silently falls back to the bound adapter.
    let (terminal, rows) = refusal_case(
        &mut agent,
        "round17-d-empty",
        "action=tool&tool=&args=x",
        "run-d-empty",
    );
    assert_eq!(terminal.as_deref(), Some("failed"));
    assert_eq!(outcomes(&rows), vec!["adapter_bad_parameters"], "{rows:?}");

    // An action envelope of the wrong kind is an illegal action for a tool
    // node: refused, never reinterpreted as arguments.
    let (terminal, rows) = refusal_case(
        &mut agent,
        "round17-d-final",
        "action=final&answer=x",
        "run-d-final",
    );
    assert_eq!(terminal.as_deref(), Some("failed"));
    assert_eq!(outcomes(&rows), vec!["adapter_bad_parameters"], "{rows:?}");

    // Typed parameters missing the required name are refused before dispatch.
    let (terminal, rows) = refusal_case(&mut agent, "round17-d-params", "limit=3", "run-d-params");
    assert_eq!(terminal.as_deref(), Some("failed"));
    assert_eq!(outcomes(&rows), vec!["adapter_bad_parameters"], "{rows:?}");

    // The authorized tool with valid typed parameters executes normally.
    let (terminal, rows) = refusal_case(
        &mut agent,
        "round17-d-ok",
        "action=tool&tool=search&args=query=tides",
        "run-d-ok",
    );
    assert_eq!(terminal.as_deref(), Some("succeeded"), "{terminal:?}");
    assert_eq!(outcomes(&rows), vec!["observation"], "{rows:?}");
}

// ---------------------------------------------------------------------------
// Case E (runtime loops) and Case F (faults and recovery).
// ---------------------------------------------------------------------------

#[test]
fn case_e_loop_iterations_keep_distinct_invocation_identities() {
    let mut agent = runtime();
    let workflow = assemble(&loop_graph("loop-work"));
    let definition = definition_of(
        "round17-loop",
        &workflow,
        "task",
        bindings(&[("loop-work", "search", "tool")]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round17-loop", "1.0.0", "s")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "ignored", Some("run-e-loop"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 16).expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    let rows = call_rows(&agent, "run-e-loop");
    assert_eq!(
        outcomes(&rows),
        vec!["observation", "observation"],
        "{rows:?}"
    );
    // Distinct occurrences and distinct composite identities per item.
    assert_ne!(rows[0]["occurrence"], rows[1]["occurrence"]);
    assert_ne!(rows[0]["invocation_id"], rows[1]["invocation_id"]);
    // No false conflict: each iteration is its own attempt identity.
    assert!(
        !outcomes(&rows)
            .iter()
            .any(|o| o == "adapter_attempt_conflict")
    );
}

#[test]
fn case_f_retry_drives_distinct_occurrences_and_fails_closed_deterministically() {
    let mut agent = runtime();
    let workflow = assemble(&retry_graph("retry-work"));
    let definition = definition_of(
        "round17-retry",
        &workflow,
        "task",
        bindings(&[("retry-work", "flaky", "tool")]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round17-retry", "1.0.0", "s")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "storm", Some("run-f-retry"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 16).expect("run");
    let rows = call_rows(&agent, "run-f-retry");
    // The reducer's one-immediate-retry drives a genuinely new occurrence
    // (occ.1 -> occ.2) with its own attempt ordinal: each retry carries an
    // independent invocation identity, and the deterministic attempt-keyed
    // fault persists on both. The run terminates fail-closed — adapter fault
    // pins are not in the fixture HANDLE universe, so no handle recovery is
    // claimed for them.
    assert_eq!(
        progress.terminal.as_deref(),
        Some("failed"),
        "rows={rows:?}"
    );
    assert_eq!(
        outcomes(&rows),
        vec!["adapter_timeout", "adapter_timeout"],
        "{rows:?}"
    );
    assert_ne!(rows[0]["occurrence"], rows[1]["occurrence"]);
    assert_ne!(rows[0]["invocation_id"], rows[1]["invocation_id"]);
    assert_eq!(rows[0]["attempt"], 1);
    assert_eq!(rows[1]["attempt"], 1);
    // The classified fault pin is preserved through the runtime.
    assert_eq!(rows[0]["outcome"], "adapter_timeout");
}

#[test]
fn case_f_model_budget_refusal_terminates_with_full_correlation() {
    let mut agent = runtime();
    let pb = af_composition::adapter_profile::profile_from_value(
        &profile_document(
            "budget-tight",
            "1.0.0",
            ("react-model", "1.0.0"),
            "search",
            &["search"],
            false,
            1,
        ),
        agent.registry(),
    )
    .expect("profile");
    agent.profiles_mut().register(pb).expect("register");
    let workflow = assemble(&two_model_graph(true));
    let definition = definition_of(
        "round17-budget",
        &workflow,
        "task",
        bindings(&[
            ("model-a", "react-model", "agent"),
            ("tool-a", "search", "tool"),
            ("model-b", "react-model", "agent"),
            ("tool-b", "echo", "tool"),
        ]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round17-budget", "1.0.0", "s")
        .expect("instance");
    agent
        .seal_instance_profiles(
            &instance,
            &[
                ("model-a", "budget-tight", "1.0.0"),
                ("model-b", "budget-tight", "1.0.0"),
            ],
        )
        .expect("seal shared scope");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "research tides", Some("run-f-budget"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 16).expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("failed"));
    let rows = call_rows(&agent, "run-f-budget");
    // Both model nodes share one profile budget of one actual model call.
    let model_rows: Vec<&Value> = rows.iter().filter(|row| row["kind"] == "model").collect();
    let model_outcomes: Vec<String> = model_rows
        .iter()
        .map(|row| row["outcome"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(
        model_outcomes,
        vec!["action", "adapter_capability_refused"],
        "{rows:?}"
    );
    for row in &model_rows {
        assert!(row["profile_digest"].is_string());
    }
    // Exactly one actual model invocation happened; the refusal is not one.
    assert_eq!(
        outcomes(&rows)
            .iter()
            .filter(|o| o.as_str() == "action")
            .count(),
        1
    );
}

#[test]
fn case_f_model_fault_fails_closed_through_the_runtime() {
    let mut agent = runtime();
    // A model whose allowlist excludes its own default tool faults on every
    // turn; the run terminates fail-closed with the classified fault.
    let faulty = af_composition::adapter::ReactiveModelAdapter::with_allowlist(
        "faulty-model",
        "1.0.0",
        "search",
        vec!["echo".to_owned()],
    )
    .expect("faulty model");
    agent
        .registry_mut()
        .register_model(Arc::new(faulty))
        .expect("register");
    let workflow = assemble(&two_model_graph(false));
    let definition = definition_of(
        "round17-faulty",
        &workflow,
        "task",
        bindings(&[
            ("model-a", "faulty-model", "agent"),
            ("tool-a", "search", "tool"),
            ("model-b", "faulty-model", "agent"),
        ]),
    );
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round17-faulty", "1.0.0", "s")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    let run = agent
        .submit_task(&session, "research tides", Some("run-f-fault"))
        .expect("submit");
    let progress = agent.run_task_to_terminal(&session, &run, 16).expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("failed"));
    let rows = call_rows(&agent, "run-f-fault");
    assert_eq!(
        outcomes(&rows),
        vec!["adapter_capability_refused"],
        "{rows:?}"
    );
    assert_eq!(rows[0]["adapter_id"], "faulty-model");
}

// ---------------------------------------------------------------------------
// Case G: profile version change keeps old runs, re-admits new runs.
// ---------------------------------------------------------------------------

#[test]
fn case_g_profile_version_change_keeps_old_runs_and_readmits_new() {
    let mut agent = runtime();
    let v1 = af_composition::adapter_profile::profile_from_value(
        &profile_document(
            "g-profile",
            "1.0.0",
            ("react-model", "1.0.0"),
            "search",
            &["search"],
            false,
            8,
        ),
        agent.registry(),
    )
    .expect("v1");
    let v2 = af_composition::adapter_profile::profile_from_value(
        &profile_document(
            "g-profile",
            "2.0.0",
            ("react-model", "1.0.0"),
            "echo",
            &["echo"],
            false,
            8,
        ),
        agent.registry(),
    )
    .expect("v2");
    assert_ne!(v1.profile_digest, v2.profile_digest);
    agent
        .profiles_mut()
        .register(v1.clone())
        .expect("register v1");

    let workflow = assemble(&two_model_graph(true));
    let definition = definition_of(
        "round17-g",
        &workflow,
        "task",
        bindings(&[
            ("model-a", "react-model", "agent"),
            ("tool-a", "search", "tool"),
            ("model-b", "react-model", "agent"),
            ("tool-b", "echo", "tool"),
        ]),
    );
    agent.register_definition(definition).expect("register");
    let first = agent
        .instantiate("round17-g", "1.0.0", "first")
        .expect("instance");
    agent
        .seal_instance_profiles(
            &first,
            &[
                ("model-a", "g-profile", "1.0.0"),
                ("model-b", "g-profile", "1.0.0"),
            ],
        )
        .expect("seal v1");
    let session = agent.open_session(&first, "conv").expect("session");
    let run1 = agent
        .submit_task(&session, "research tides", Some("run-g-1"))
        .expect("submit");
    let progress = agent
        .run_task_to_terminal(&session, &run1, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

    // A new profile version is registered afterwards; the sealed instance is
    // not rewritten and an overwrite attempt on it is refused.
    agent
        .profiles_mut()
        .register(v2.clone())
        .expect("register v2");
    let error = agent
        .seal_instance_profiles(&first, &[("model-a", "g-profile", "2.0.0")])
        .expect_err("a sealed instance cannot be rewritten to another version");
    assert_eq!(error.code(), "profile_swap_rejected");
    // The old run's evidence still carries the version-1 scope.
    for row in call_rows(&agent, "run-g-1") {
        assert_eq!(row["profile_digest"], json!(v1.profile_digest), "{row}");
    }

    // A follow-up run on the SAME instance re-admits under the original seal.
    let run2 = agent
        .submit_task(&session, "research more", Some("run-g-2"))
        .expect("submit");
    let progress = agent
        .run_task_to_terminal(&session, &run2, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    for row in call_rows(&agent, "run-g-2") {
        assert_eq!(row["profile_digest"], json!(v1.profile_digest), "{row}");
    }

    // A new instance seals the new version and its runs re-admit under it.
    let second = agent
        .instantiate("round17-g", "1.0.0", "second")
        .expect("instance");
    agent
        .seal_instance_profiles(
            &second,
            &[
                ("model-a", "g-profile", "2.0.0"),
                ("model-b", "g-profile", "2.0.0"),
            ],
        )
        .expect("seal v2");
    let session2 = agent.open_session(&second, "conv").expect("session");
    let run3 = agent
        .submit_task(&session2, "research tides", Some("run-g-3"))
        .expect("submit");
    let progress = agent
        .run_task_to_terminal(&session2, &run3, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    for row in call_rows(&agent, "run-g-3") {
        assert_eq!(row["profile_digest"], json!(v2.profile_digest), "{row}");
    }
}

// ---------------------------------------------------------------------------
// Memory: an asset-handle conflict must leave no partial commit behind.
// ---------------------------------------------------------------------------

fn dispatch(manager: &mut SessionManager, op: &str, params: &Value) -> Value {
    let response =
        manager.dispatch(&json!({"request_id": format!("r17-{op}"), "op": op, "params": params}));
    assert_eq!(response["ok"].as_bool(), Some(true), "{op}: {response}");
    response["data"].clone()
}

fn memory_snapshot_document(id: &str, scope: &str, identity: &str) -> Value {
    let workflow = memory_graph(id, scope, identity);
    let assembled = af_composition::user_harness::assemble_user_harness(&workflow.to_string())
        .expect("assemble");
    let document = WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("parse");
    serde_json::from_str(&document.export()).expect("JSON")
}

#[test]
fn memory_asset_conflict_leaves_no_partial_commit_and_retry_accepts() {
    let mut manager = SessionManager::load().expect("manager");
    dispatch(
        &mut manager,
        "session.create",
        &json!({"session_id": "mem17"}),
    );
    // The authoring base asset under the default handle.
    dispatch(
        &mut manager,
        "memory.snapshot.seal",
        &json!({
            "session_id": "mem17", "asset": "mem-base", "source": "run_input",
            "version": "1", "scope": "session:mem17", "capacity": 4,
            "entries": {"topic": "alpha-first"},
        }),
    );
    // A different snapshot under a conflicting handle.
    dispatch(
        &mut manager,
        "memory.snapshot.seal",
        &json!({
            "session_id": "mem17", "asset": "conflict", "source": "run_input",
            "version": "9", "scope": "session:mem17", "capacity": 4,
            "entries": {"topic": "unrelated"},
        }),
    );
    let identity = dispatch(
        &mut manager,
        "memory.snapshot.get",
        &json!({"session_id": "mem17", "asset": "mem-base"}),
    )["identity"]["identity_digest"]
        .as_str()
        .expect("identity digest")
        .to_owned();
    assert!(!identity.is_empty(), "identity={identity}");
    // The sealed base snapshot travels as the admitted run input, exactly as
    // the workbench does.
    let base = af_composition::context_compose::seal_snapshot(
        "run_input",
        "1",
        "session:mem17",
        4,
        BTreeMap::from([("topic".to_owned(), "alpha-first".to_owned())]),
    )
    .expect("base snapshot");
    assert_eq!(
        identity,
        base.identity().identity_digest,
        "session asset and test base must be the same snapshot"
    );
    let document = memory_snapshot_document("mem17-run", "session:mem17", &identity);
    dispatch(
        &mut manager,
        "run.prepare",
        &json!({
            "session_id": "mem17", "document": document, "run_id": "mem-run-1",
            "inputs": {"snap": af_composition::context_compose::snapshot_text(&base), "task": "propose topic"},
        }),
    );
    dispatch(
        &mut manager,
        "run.start",
        &json!({"session_id": "mem17", "run_id": "mem-run-1"}),
    );
    let report = dispatch(
        &mut manager,
        "run.report",
        &json!({"session_id": "mem17", "run_id": "mem-run-1"}),
    );
    assert_eq!(
        report["terminal"],
        json!("succeeded"),
        "report={report} outputs={} errors={}",
        dispatch(
            &mut manager,
            "run.outputs",
            &json!({"session_id": "mem17", "run_id": "mem-run-1"})
        ),
        dispatch(
            &mut manager,
            "run.errors",
            &json!({"session_id": "mem17", "run_id": "mem-run-1"})
        )
    );
    let binding = dispatch(
        &mut manager,
        "memory.proposal.bind",
        &json!({"session_id": "mem17", "run_id": "mem-run-1", "node_id": "proposal"}),
    );
    let binding_id = binding["binding_id"]
        .as_str()
        .expect("binding id")
        .to_owned();

    // Acceptance onto the conflicting handle is refused...
    let response = manager.dispatch(&json!({
        "request_id": "r17-resolve-conflict",
        "op": "memory.proposal.resolve",
        "params": json!({
            "session_id": "mem17", "binding_id": binding_id,
            "decision": "accept", "asset": "conflict",
        }),
    }));
    assert_eq!(response["ok"].as_bool(), Some(false), "{response}");
    assert_eq!(
        response["error"]["code"].as_str(),
        Some("memory_snapshot_conflict")
    );

    // ...and the refused acceptance left NO partial commit: the proposal has
    // no recorded resolution, so no new snapshot version was created.
    let list = dispatch(
        &mut manager,
        "memory.proposal.list",
        &json!({"session_id": "mem17"}),
    );
    let row = list
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["binding_id"] == json!(binding_id))
        .expect("proposal row");
    assert!(
        row["resolution"].is_null(),
        "no resolution must exist: {row}"
    );

    // The same acceptance onto a clean handle now succeeds as a first
    // acceptance — the failed attempt did not burn the proposal.
    let accepted = dispatch(
        &mut manager,
        "memory.proposal.resolve",
        &json!({
            "session_id": "mem17", "binding_id": binding_id,
            "decision": "accept", "asset": "mem-accepted",
        }),
    );
    assert_eq!(accepted["status"], json!("accepted"));
    assert_eq!(accepted["new_snapshot_created"], json!(true));
    // The conflicting handle still names the unrelated snapshot, unchanged.
    let unrelated = dispatch(
        &mut manager,
        "memory.snapshot.get",
        &json!({"session_id": "mem17", "asset": "conflict"}),
    );
    assert_eq!(unrelated["identity"]["version"], json!("9"));
}
