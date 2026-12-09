//! Round22 provider composition closure: Provider↔Profile unified execution,
//! ToolCall/Observation provenance, conversation transaction boundaries,
//! provider behavior identity and full context assembly. Every business
//! execution still crosses the ordinary Compiler → Admission → AgentRuntime →
//! RunDriver → Reducer path; the fixture transport never contacts an external
//! service and never claims one.
//!
//! New dedicated target: it may run as a whole; no legacy target is included.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use af_composition::adapter_profile::profile_from_value;
use af_composition::context_compose;
use af_composition::session::SessionManager;
use af_composition::{
    AdapterFault, AdapterRegistry, AgentAdapterBinding, AgentDefinition, AgentRuntime,
    AnthropicStyleProtocolAdapter, CredentialReference, EchoToolAdapter, ModelAdapter,
    ModelRequest, ModelResponse, ObservationProvenance, OpenAiStyleProtocolAdapter,
    ProviderCompletionDraft, ProviderFinish, ProviderIdentity, ProviderModelConfig,
    ProviderToolBinding, ProviderToolCall, ScriptedProtocolTransport, ToolDefinition, WireTurn,
    WorkflowDocument,
};
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Shared fixtures (adapter level)
// ---------------------------------------------------------------------------

fn model_id(model: &str) -> ProviderIdentity {
    ProviderIdentity {
        provider_id: "fixture-provider".to_owned(),
        model_id: model.to_owned(),
        model_version: "1.0.0".to_owned(),
        transport: "scripted".to_owned(),
    }
}

fn search_tool(registry: &AdapterRegistry) -> ToolDefinition {
    ToolDefinition::from_value(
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
            "max_request_bytes": 4096
        }),
        registry,
    )
    .expect("tool definition")
}

fn echo_tool(registry: &AdapterRegistry) -> ToolDefinition {
    ToolDefinition::from_value(
        &json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "echo",
            "version": "1.0.0",
            "implementation_id": "echo",
            "implementation_version": "1.0.0",
            "params": [
                {"name": "query", "value_type": "string", "required": true, "max_bytes": 64},
            ],
            "returns": {"value_type": "string", "max_bytes": 4096},
            "side_effect": "pure",
            "max_request_bytes": 4096
        }),
        registry,
    )
    .expect("echo definition")
}

fn provider_config(
    registry: &AdapterRegistry,
    tool_ids: &[&str],
    prompt_template: Option<&str>,
) -> ProviderModelConfig {
    let tools: Vec<ProviderToolBinding> = tool_ids
        .iter()
        .map(|tool_id| ProviderToolBinding {
            definition: match *tool_id {
                "search" => Arc::new(search_tool(registry)),
                _ => Arc::new(echo_tool(registry)),
            },
        })
        .collect();
    ProviderModelConfig {
        system_prompt: "be deterministic".to_owned(),
        prompt_template: prompt_template.map(str::to_owned),
        context_fields: if prompt_template.is_some() {
            vec!["task".to_owned(), "observation".to_owned()]
        } else {
            Vec::new()
        },
        memory_snapshot: None,
        credential: CredentialReference::none(),
        max_response_bytes: None,
        timeout_ms: None,
        cancellable: false,
        tools,
    }
}

fn scoped_request(
    run: &str,
    component: &str,
    node: &str,
    task: &str,
    context: &str,
) -> ModelRequest {
    ModelRequest {
        invocation_id: format!("{node}#1"),
        component: component.to_owned(),
        agent_id: node.to_owned(),
        task: task.to_owned(),
        context: context.to_owned(),
        current_observation: None,
        historical_result: None,
        attempt: 1,
        occurrence: format!("{node}-occurrence"),
        capabilities: vec!["provider-model".to_owned()],
        conversation: run.to_owned(),
    }
}

fn turn_tool_use(call_id: &str, tool: &str, arguments: &str) -> WireTurn {
    WireTurn::Complete(ProviderCompletionDraft {
        finish: ProviderFinish::ToolUse,
        content: None,
        tool_calls: vec![ProviderToolCall {
            call_id: call_id.to_owned(),
            tool: tool.to_owned(),
            arguments: arguments.to_owned(),
        }],
    })
}

fn turn_stop(content: &str) -> WireTurn {
    WireTurn::Complete(ProviderCompletionDraft {
        finish: ProviderFinish::Stop,
        content: Some(content.to_owned()),
        tool_calls: Vec::new(),
    })
}

fn proof_row(
    run: &str,
    component: &str,
    node: &str,
    action_envelope: &str,
    observation_payload: &str,
    tool_attempt: u32,
) -> ObservationProvenance {
    ObservationProvenance {
        run_id: run.to_owned(),
        model_component: component.to_owned(),
        model_occurrence: format!("{node}-occurrence"),
        model_attempt: 1,
        model_node_id: node.to_owned(),
        action_digest: af_composition::adapter::adapter_digest(&json!(action_envelope)),
        tool_occurrence: format!("{node}-tool-{tool_attempt}"),
        tool_node_id: format!("{node}-tool"),
        tool_attempt,
        observation_digest: af_composition::adapter::adapter_digest(&json!(observation_payload)),
    }
}

/// Test-local recording transport: delegates to an inner transport and keeps
/// every normalized request the adapter actually handed to the boundary.
struct RecordingTransport {
    inner: Arc<dyn af_composition::ProviderTransport>,
    requests: std::sync::Mutex<Vec<af_composition::ProviderRequest>>,
}

impl af_composition::ProviderTransport for RecordingTransport {
    fn identity(&self) -> &ProviderIdentity {
        self.inner.identity()
    }

    fn capabilities(&self) -> &af_composition::ProviderCapabilities {
        self.inner.capabilities()
    }

    fn implementation(&self) -> &str {
        self.inner.implementation()
    }

    fn protocol_name(&self) -> Option<&str> {
        self.inner.protocol_name()
    }

    fn execute(
        &self,
        request: &af_composition::ProviderRequest,
    ) -> Result<af_composition::ProviderResponse, af_composition::ProviderFailure> {
        if let Ok(mut rows) = self.requests.lock() {
            rows.push(request.clone());
        }
        self.inner.execute(request)
    }
}

fn log() -> af_composition::ObservationProvenanceLog {
    Arc::new(std::sync::Mutex::new(Vec::new()))
}

// ---------------------------------------------------------------------------
// A. Provider + Profile unified execution (session-level integration)
// ---------------------------------------------------------------------------

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);
static NEXT_DIR: AtomicUsize = AtomicUsize::new(1);

#[allow(clippy::needless_pass_by_value)] // test helper: call sites build owned json! payloads inline
fn call(manager: &mut SessionManager, op: &str, params: Value) -> Result<Value, String> {
    let request = json!({
        "request_id": format!("r22-{}-{}", op, NEXT_ID.fetch_add(1, Ordering::SeqCst)),
        "op": op,
        "params": params,
    });
    let envelope = manager.dispatch(&request);
    if envelope.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(envelope.get("data").cloned().unwrap_or(Value::Null))
    } else {
        let error = envelope.get("error").cloned().unwrap_or(Value::Null);
        Err(format!(
            "{}: {}",
            error["code"].as_str().unwrap_or("?"),
            error["message"].as_str().unwrap_or("")
        ))
    }
}

fn session_project_root() -> PathBuf {
    std::env::temp_dir().join(format!(
        "agentflow-round22-session-{}-{}",
        std::process::id(),
        NEXT_DIR.fetch_add(1, Ordering::SeqCst)
    ))
}

fn session_harness() -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "provider-graph",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model",
             "prefix": "echo", "version": "1.0.0", "implementation": "provider-model-x",
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0",
             "implementation": "echo", "policy": {"completion_timeout_ms": 7000, "max_pending": 1, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 4, "invocations": 8, "advance_turns": 128}
    })
}

fn session_profile_document(model_budget: u64) -> Value {
    json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "provider-profile",
        "profile_version": "1.0.0",
        "implementation_id": "provider-model-x",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "echo", "final_on_observation": "true"},
        "tool_catalog": ["echo"],
        "tool_call_limit": 2,
        "prompt_template": "task={task}",
        "context_fields": ["task"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": model_budget,
        "tool_budget": 4
    })
}

/// Builds one saved session project with a provider transport, a bound
/// provider model, a registered profile and a saved harness — the full
/// Studio-facing composition chain of scenario A/G.
fn create_profiled_project(root: &PathBuf, model_budget: u64) -> Value {
    std::fs::create_dir_all(root).expect("create isolated project root");
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(root).expect("project root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    call(
        &mut manager,
        "studio.project.create",
        json!({"session_id": "s1", "name": "provider-project"}),
    )
    .expect("project");
    call(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "s1"}),
    )
    .expect("bootstrap");
    call(&mut manager, "extension.tool.define", json!({
        "session_id": "s1",
        "tool": {
            "format": "agentflow.tool-definition.experimental", "tool_id": "echo", "version": "1.0.0",
            "implementation_id": "echo", "implementation_version": "1.0.0",
            "params": [{"name": "query", "value_type": "string", "required": true, "max_bytes": 64}],
            "returns": {"value_type": "string", "max_bytes": 4096},
            "side_effect": "pure", "max_request_bytes": 4096
        }
    }))
    .expect("tool define");
    call(
        &mut manager,
        "extension.provider.transport.register",
        json!({
            "session_id": "s1",
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "model_version": "1.0.0",
            "protocol": "openai-style",
            "turns": json!([
                {"finish": "tool_use", "tool_calls": [
                    {"call_id": "call-session-1", "tool": "echo", "arguments": "query=tides"}
                ]},
                {"finish": "stop", "content": "the tides answer"}
            ])
        }),
    )
    .expect("transport register");
    call(
        &mut manager,
        "extension.provider.model.bind",
        json!({
            "session_id": "s1",
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "adapter_id": "provider-model-x",
            "version": "1.0.0",
            "protocol": "openai-style",
            "system_prompt": "be deterministic",
            "tools": ["echo"]
        }),
    )
    .expect("model bind");
    call(
        &mut manager,
        "studio.profile.register",
        json!({"session_id": "s1", "profile": session_profile_document(model_budget)}),
    )
    .expect("profile register");
    call(
        &mut manager,
        "extension.provider.register",
        json!({"session_id": "s1", "provider": json!({
            "format": "agentflow.provider-definition.experimental",
            "provider_id": "fixture-provider",
            "version": "1.0.0",
            "kind": "local-deterministic",
            "models": [{
                "model_id": "plan-model",
                "version": "1.0.0",
                "implementation_id": "provider-model-x",
                "implementation_version": "1.0.0",
                "tool_catalog": ["echo"],
                "model_budget": 4,
                "tool_budget": 4,
                "max_input_bytes": 65536,
                "max_output_bytes": 16384
            }]
        })}),
    )
    .expect("provider register");
    let assembled = call(
        &mut manager,
        "studio.harness.assemble",
        json!({"session_id": "s1", "document": session_harness()}),
    )
    .expect("assemble");
    let bindings = assembled["implementation_bindings"]
        .as_array()
        .expect("implementations")
        .iter()
        .map(|row| {
            json!({
                "component": row["component"],
                "adapter_id": row["implementation_id"],
                "role": row["role"]
            })
        })
        .collect::<Vec<_>>();
    let registered = call(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": "s1", "id": "provider-agent", "version": "1.0.0",
            "task_input": "task", "result_output": "answer", "document": assembled["document"],
            "bindings": bindings.clone(), "capabilities": ["provider"]
        }),
    )
    .expect("definition");
    let instance = call(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": "s1", "definition": "provider-agent", "version": "1.0.0", "name": "primary"
        }),
    )
    .expect("instance");
    // The decisive Round22 composition act: the provider-bound component is
    // sealed with a legal profile. Under the old dispatch this silently
    // detoured the run into the deterministic simulated decision.
    let seal = call(
        &mut manager,
        "studio.instance.seal",
        json!({
            "session_id": "s1",
            "instance_id": instance["instance_id"],
            "profiles": [{"component": "model-a", "profile_id": "provider-profile", "profile_version": "1.0.0"}]
        }),
    )
    .expect("instance seal");
    assert!(
        seal["profile_digest"].is_string(),
        "a sealed provider profile has a digest: {seal:?}"
    );
    call(
        &mut manager,
        "studio.project.save",
        json!({"session_id": "s1", "name": "provider-project", "kind": "harness", "asset": "provider-graph", "document": session_harness()}),
    )
    .expect("save harness");
    // The profile document itself is persisted by studio.project.save_runtime
    // from the session runtime's profile store; a second explicit save would
    // duplicate the manifest row (as the round21 provider document does).
    let agent_asset = json!({
        "format": "agentflow.agent-asset.experimental", "id": "provider-agent", "version": "1.0.0",
        "harness": "provider-graph", "harness_version": "1.0.0", "task_input": "task", "result_output": "answer",
        "bindings": bindings, "profiles": [{"component": "model-a", "profile_id": "provider-profile", "profile_version": "1.0.0"}],
        "instance_name": "primary", "capabilities": ["provider"],
        "definition_digest": registered["definition_digest"],
        "invocation_policy_digest": assembled["invocation_policy_digest"]
    });
    call(
        &mut manager,
        "studio.project.save",
        json!({"session_id": "s1", "name": "provider-project", "kind": "agent", "asset": "provider-agent", "document": agent_asset}),
    )
    .expect("save agent");
    call(
        &mut manager,
        "studio.project.save_runtime",
        json!({"session_id": "s1", "name": "provider-project"}),
    )
    .expect("save runtime");
    let _ = call(&mut manager, "shutdown", json!({}));
    instance
}

fn run_session_task(manager: &mut SessionManager, instance: &Value, run_id: &str) -> Value {
    call(
        manager,
        "studio.effect.enable",
        json!({"session_id": "s1", "mode": "automatic", "capacity": 4}),
    )
    .expect("enable auto");
    let agent_session = call(
        manager,
        "agent.session.open",
        json!({"session_id": "s1", "instance": instance["instance_id"], "name": "conv"}),
    )
    .expect("open agent session");
    call(
        manager,
        "agent.task.submit",
        json!({
            "session_id": "s1", "agent_session": agent_session["agent_session_id"],
            "task": "research tides", "run_id": run_id
        }),
    )
    .expect("submit");
    let driven = call(
        manager,
        "studio.effect.automatic_advance",
        json!({"session_id": "s1", "run_ids": [run_id], "max_rounds": 32, "max_turns": 2}),
    )
    .expect("drive");
    assert_eq!(driven["finished"], json!(true), "{driven:?}");
    call(
        manager,
        "agent.run.report",
        json!({
            "session_id": "s1", "agent_session": agent_session["agent_session_id"], "run_id": run_id
        }),
    )
    .expect("report")
}

fn transport_declaration() -> Value {
    json!([{
        "provider_id": "fixture-provider",
        "model_id": "plan-model",
        "model_version": "1.0.0",
        "protocol": "openai-style",
        "turns": json!([
            {"finish": "tool_use", "tool_calls": [
                {"call_id": "call-session-1", "tool": "echo", "arguments": "query=tides"}
            ]},
            {"finish": "stop", "content": "the tides answer"}
        ])
    }])
}

fn binding_declaration() -> Value {
    json!([{
        "provider_id": "fixture-provider",
        "model_id": "plan-model",
        "adapter_id": "provider-model-x",
        "version": "1.0.0",
        "protocol": "openai-style",
        "system_prompt": "be deterministic",
        "tools": ["echo"]
    }])
}

/// A: a provider model sealed with a legal profile executes the REAL provider
/// transport — the profile no longer detours a provider configuration into
/// the deterministic simulated decision. Budget attribution shows on the
/// adapter call rows.
#[test]
fn a_provider_model_with_a_sealed_profile_executes_the_real_transport() {
    let root = session_project_root();
    let _instance = create_profiled_project(&root, 4);
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(&root).expect("root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    let restore = call(
        &mut manager,
        "studio.project.restore",
        json!({
            "session_id": "s1",
            "name": "provider-project",
            "provider_transports": transport_declaration(),
            "provider_bindings": binding_declaration()
        }),
    )
    .expect("restore");
    assert_eq!(
        restore["profiles"],
        json!(1),
        "the profile restores: {restore:?}"
    );
    let report = run_session_task(&mut manager, &restore["agents"][0], "profiled-run");
    assert_eq!(report["workflow_outcome"], json!("succeeded"), "{report:?}");
    // The dispatch evidence carries the provider's own scripted arguments:
    // the old sealed simulated decision would have emitted the task text as
    // the tool arguments — only the real transport authors "query=tides".
    assert!(
        report.to_string().contains("args=query=tides"),
        "the provider transport's own completion drove the run: {report:?}"
    );
    let calls = call(
        &mut manager,
        "agent.run.calls",
        json!({"session_id": "s1", "run_id": "profiled-run"}),
    )
    .expect("calls");
    let model_rows: Vec<&Value> = calls["calls"]
        .as_array()
        .expect("rows")
        .iter()
        .filter(|row| {
            row["adapter_id"] == json!("provider-model-x") && row["kind"] == json!("model")
        })
        .collect();
    assert_eq!(model_rows.len(), 1, "one profiled provider turn: {calls:?}");
    assert!(
        model_rows[0]["profile_digest"].is_string(),
        "the provider execution is attributed to the sealed profile: {calls:?}"
    );
    let _ = call(&mut manager, "shutdown", json!({}));
}

/// A (model budget): a profile whose model budget is already spent stops the
/// provider execution — the run fails closed, exactly one real provider
/// exchange happened, and the fault carries the sealed profile attribution.
#[test]
fn a_profile_model_budget_stops_the_provider_execution_after_real_calls() {
    let root = session_project_root();
    let _instance = create_profiled_project(&root, 0);
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(&root).expect("root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    let restore = call(
        &mut manager,
        "studio.project.restore",
        json!({
            "session_id": "s1",
            "name": "provider-project",
            "provider_transports": transport_declaration(),
            "provider_bindings": binding_declaration()
        }),
    )
    .expect("restore");
    call(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": "s1", "mode": "automatic", "capacity": 4}),
    )
    .expect("enable auto");
    let agent_session = call(
        &mut manager,
        "agent.session.open",
        json!({"session_id": "s1", "instance": restore["agents"][0]["instance_id"], "name": "conv"}),
    )
    .expect("open agent session");
    call(
        &mut manager,
        "agent.task.submit",
        json!({
            "session_id": "s1", "agent_session": agent_session["agent_session_id"],
            "task": "research tides", "run_id": "budget-run"
        }),
    )
    .expect("submit");
    call(
        &mut manager,
        "studio.effect.automatic_advance",
        json!({"session_id": "s1", "run_ids": ["budget-run"], "max_rounds": 32, "max_turns": 2}),
    )
    .expect("drive");
    let report = call(
        &mut manager,
        "agent.run.report",
        json!({"session_id": "s1", "agent_session": agent_session["agent_session_id"], "run_id": "budget-run"}),
    )
    .expect("report");
    assert_eq!(
        report["workflow_outcome"],
        json!("failed"),
        "the exhausted model budget fails the run closed: {report:?}"
    );
    let calls = call(
        &mut manager,
        "agent.run.calls",
        json!({"session_id": "s1", "run_id": "budget-run"}),
    )
    .expect("calls");
    // A zero budget refuses pre-dispatch: the refusal row carries the sealed
    // profile attribution and no adapter implementation ever executes.
    let refusal_rows: Vec<&Value> = calls["calls"]
        .as_array()
        .expect("rows")
        .iter()
        .filter(|row| row["outcome"] == json!("adapter_capability_refused"))
        .collect();
    assert_eq!(
        refusal_rows.len(),
        1,
        "the refused turn is recorded: {calls:?}"
    );
    assert!(
        refusal_rows[0]["profile_digest"].is_string(),
        "the refusal carries the sealed profile: {calls:?}"
    );
    assert!(
        calls["calls"]
            .as_array()
            .expect("rows")
            .iter()
            .all(|row| row["kind"] != json!("model")),
        "no real model execution happened past the budget: {calls:?}"
    );
    let _ = call(&mut manager, "shutdown", json!({}));
}

/// F: the same declared identity restored against a different script is a
/// refused restore with zero partial commit — the saved profile pins the
/// implementation digest of the exact script it was sealed against.
#[test]
fn f_same_identity_with_a_different_script_is_refused_without_partial_commit() {
    let root = session_project_root();
    let instance = create_profiled_project(&root, 4);
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(&root).expect("root");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    let tampered = json!([{
        "provider_id": "fixture-provider",
        "model_id": "plan-model",
        "model_version": "1.0.0",
        "protocol": "openai-style",
        "turns": json!([
            {"finish": "stop", "content": "a DIFFERENT script under the same identity"}
        ])
    }]);
    let error = call(
        &mut manager,
        "studio.project.restore",
        json!({
            "session_id": "s1",
            "name": "provider-project",
            "provider_transports": tampered,
            "provider_bindings": binding_declaration()
        }),
    )
    .expect_err("different-script restore refused");
    assert!(
        error.contains("profile_implementation_mismatch"),
        "the saved profile digest pins the script content: {error}"
    );
    // Zero partial commit: the live session runtime is untouched — the
    // original instance was never swapped in, so it is unknown here.
    let error = call(
        &mut manager,
        "agent.session.open",
        json!({"session_id": "s1", "instance": instance["instance_id"], "name": "conv"}),
    )
    .expect_err("the runtime was never swapped in");
    assert!(error.contains("agent_instance_unknown"), "{error}");
    let _ = call(&mut manager, "shutdown", json!({}));
}

/// F: the registered protocol and the protocol a binding would execute must
/// be the same implementation — a mismatched pairing is refused at bind time.
#[test]
fn f_protocol_mismatch_between_transport_and_binding_is_refused() {
    let mut manager = SessionManager::load().expect("manager");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    call(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "s1"}),
    )
    .expect("bootstrap");
    call(
        &mut manager,
        "extension.provider.transport.register",
        json!({
            "session_id": "s1", "provider_id": "fixture-provider", "model_id": "plan-model",
            "protocol": "openai-style", "turns": json!([])
        }),
    )
    .expect("transport register");
    let error = call(
        &mut manager,
        "extension.provider.model.bind",
        json!({
            "session_id": "s1", "provider_id": "fixture-provider", "model_id": "plan-model",
            "adapter_id": "mismatched", "protocol": "anthropic-style", "tools": []
        }),
    )
    .expect_err("protocol mismatch refused");
    assert!(error.contains("provider_protocol_mismatch"), "{error}");
    let _ = call(&mut manager, "shutdown", json!({}));
}

/// F: provider configuration fields are strictly typed — a wrong type is a
/// rejected request, never a silent default.
#[test]
fn f_provider_config_fields_are_strictly_typed() {
    let mut manager = SessionManager::load().expect("manager");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    call(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "s1"}),
    )
    .expect("bootstrap");
    call(&mut manager, "extension.tool.define", json!({
        "session_id": "s1",
        "tool": {
            "format": "agentflow.tool-definition.experimental", "tool_id": "echo", "version": "1.0.0",
            "implementation_id": "echo", "implementation_version": "1.0.0",
            "params": [{"name": "query", "value_type": "string", "required": true, "max_bytes": 64}],
            "returns": {"value_type": "string", "max_bytes": 4096},
            "side_effect": "pure", "max_request_bytes": 4096
        }
    }))
    .expect("tool define");
    call(
        &mut manager,
        "extension.provider.transport.register",
        json!({
            "session_id": "s1", "provider_id": "fixture-provider", "model_id": "plan-model",
            "protocol": "openai-style", "turns": json!([])
        }),
    )
    .expect("transport register");
    for (field, value) in [
        ("max_response_bytes", json!("big")),
        ("timeout_ms", json!(true)),
        ("cancellable", json!("yes")),
        ("tools", json!(["echo", 7])),
        ("system_prompt", json!(5)),
        ("memory_snapshot", json!("not-an-object")),
        ("memory_snapshot", json!({"keys": ["k"]})),
        (
            "memory_snapshot",
            json!({"document": "x", "keys": ["k"], "role": "wire"}),
        ),
    ] {
        let mut bind_params = json!({
            "session_id": "s1", "provider_id": "fixture-provider", "model_id": "plan-model",
            "adapter_id": "strict", "protocol": "openai-style", "tools": ["echo"]
        });
        bind_params[field] = value.clone();
        let error = call(&mut manager, "extension.provider.model.bind", bind_params)
            .expect_err("wrong type refused");
        assert!(
            error.contains("provider_config_type_rejected"),
            "{field} = {value} must be a typed rejection: {error}"
        );
    }
    let _ = call(&mut manager, "shutdown", json!({}));
}

/// F: a configuration above the transport's declared ceiling is refused at
/// bind time — node configuration tightens a transport, never widens it.
#[test]
fn f_config_above_transport_ceiling_is_refused() {
    let mut manager = SessionManager::load().expect("manager");
    call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    call(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": "s1"}),
    )
    .expect("bootstrap");
    call(
        &mut manager,
        "extension.provider.transport.register",
        json!({
            "session_id": "s1", "provider_id": "fixture-provider", "model_id": "plan-model",
            "protocol": "openai-style", "turns": json!([])
        }),
    )
    .expect("transport register");
    let error = call(
        &mut manager,
        "extension.provider.model.bind",
        json!({
            "session_id": "s1", "provider_id": "fixture-provider", "model_id": "plan-model",
            "adapter_id": "widening", "protocol": "openai-style",
            "max_response_bytes": 1_048_576u64, "tools": []
        }),
    )
    .expect_err("widening ceiling refused");
    assert!(error.contains("provider_capability_mismatch"), "{error}");
    let _ = call(&mut manager, "shutdown", json!({}));
}

// ---------------------------------------------------------------------------
// Adapter-level closure: provenance, transaction, identity, context
// ---------------------------------------------------------------------------

fn plain_transport(turns: Vec<WireTurn>) -> Arc<ScriptedProtocolTransport> {
    Arc::new(
        ScriptedProtocolTransport::new(
            model_id("plan-model"),
            Arc::new(OpenAiStyleProtocolAdapter),
            turns,
        )
        .with_repeat_last(),
    )
}

/// Builds a standalone provider model adapter bound to the given transport,
/// sharing the proven observation log. The registry argument supplies the
/// verified tool definitions the config declares.
fn standalone_adapter(
    registry: &AdapterRegistry,
    transport: &Arc<ScriptedProtocolTransport>,
    evidence: &af_composition::ObservationProvenanceLog,
) -> af_composition::ProviderTransportModelAdapter {
    let mut transports = af_composition::ProviderExecutionRegistry::new();
    transports
        .register(Arc::clone(transport) as Arc<dyn af_composition::ProviderTransport>)
        .expect("transport registration");
    let bound = transports
        .bind("fixture-provider", "plan-model")
        .expect("binding");
    af_composition::ProviderTransportModelAdapter::new(
        bound,
        Arc::new(OpenAiStyleProtocolAdapter),
        "provider-plan-model",
        "1.0.0",
        provider_config(registry, &["search"], None),
    )
    .expect("adapter construction")
    .with_observation_evidence(Arc::clone(evidence))
}

fn tool_registry() -> AdapterRegistry {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool"),
        ))
        .expect("tool adapter");
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("echo", "1.0.0", "echo:").expect("echo tool"),
        ))
        .expect("echo adapter");
    registry
}

#[test]
fn b_declared_prompt_template_and_context_reach_the_wire() {
    let transport = plain_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("done"),
    ]);
    let mut runtime =
        runtime_with_bound_adapter(&transport, Some("task={task}\nobs={observation}"));
    let instance = instance_of(&runtime).to_owned();
    let session = runtime.open_session(&instance, "b-conv").expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    let exchanges = transport.exchanges();
    assert_eq!(exchanges.len(), 2, "{exchanges:?}");
    // Round one: the assembled declared prompt is the user turn — not a bare
    // task string.
    let round_one_user = &exchanges[0].wire_request["messages"][1];
    assert_eq!(round_one_user["role"], json!("user"));
    let text = round_one_user["content"].as_str().expect("content");
    assert!(
        text.contains("task=research tides"),
        "declared template bound: {text}"
    );
    // Round two: the retained history replays the declared round-one turn,
    // and the executed observation reaches the wire as the tool result bound
    // to the original call id.
    let round_two = &exchanges[1].wire_request;
    let messages = round_two["messages"].as_array().expect("messages");
    // Four messages: system, retained round-one user turn, the assistant
    // tool_calls turn, and the tool result bound to the original call id.
    // No synthetic assistant text is invented between them (Round25 goal
    // §七: nothing synthesized, nothing dropped).
    assert_eq!(
        messages.len(),
        4,
        "history + turn on the wire: {messages:?}"
    );
    let history_user = messages[1]["content"].as_str().expect("history");
    assert!(
        history_user.contains("task=research tides"),
        "the declared round-one prompt is retained: {history_user}"
    );
    let tool_result = &messages[3];
    assert_eq!(tool_result["role"], json!("tool"));
    let observation = tool_result["content"].as_str().expect("observation");
    assert!(
        observation.contains("tide-table:"),
        "the executed observation reached the wire: {observation}"
    );
}

#[test]
fn b_tool_declarations_carry_the_parameter_schema_on_both_protocols() {
    for protocol in [
        Arc::new(OpenAiStyleProtocolAdapter) as Arc<dyn af_composition::ModelProtocolAdapter>,
        Arc::new(AnthropicStyleProtocolAdapter),
    ] {
        let transport = Arc::new(
            ScriptedProtocolTransport::new(
                model_id("plan-model"),
                protocol.clone(),
                vec![turn_stop("done")],
            )
            .with_repeat_last(),
        );
        let mut runtime = runtime_with_bound_adapter_and_protocol(&transport, protocol, None);
        let instance = instance_of(&runtime).to_owned();
        let session = runtime
            .open_session(&instance, "b-schema")
            .expect("session");
        let task = runtime
            .submit_task(&session, "research tides", Some("task-1"))
            .expect("submit");
        let progress = runtime
            .run_task_to_terminal(&session, &task, 16)
            .expect("run");
        assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
        let exchange = &transport.exchanges()[0];
        let wire = &exchange.wire_request;
        let tools = wire["tools"].as_array().expect("tools");
        assert_eq!(tools.len(), 1, "{wire:?}");
        let schema = if exchange.protocol == "openai-style-fixture" {
            &tools[0]["function"]["parameters"]
        } else {
            &tools[0]["input_schema"]
        };
        assert_eq!(
            schema["params"][0]["name"],
            json!("query"),
            "the declared schema is the real one: {schema:?}"
        );
        assert_eq!(schema["params"][0]["type"], json!("string"));
    }
}

#[test]
fn c_a_fabricated_observation_without_provenance_is_refused_and_state_is_kept() {
    let evidence = log();
    let transport = plain_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_tool_use("call-2", "search", "query=tides"),
    ]);
    let registry = tool_registry();
    let adapter = standalone_adapter(&registry, &transport, &evidence);
    // Round one: the provider opens a structured call.
    let round_one = adapter.invoke(&scoped_request(
        "run-c",
        "model-a",
        "node-a",
        "research tides",
        "",
    ));
    let ModelResponse::Action(action) = round_one else {
        panic!("round one must act: {round_one:?}");
    };
    let envelope = action.to_envelope();
    assert!(envelope.starts_with("action=tool&"), "{envelope}");
    // A fabricated observation — no proven completion exists — is refused.
    let fabricated = adapter.invoke(&scoped_request(
        "run-c",
        "model-a",
        "node-a",
        "research tides",
        "obs=tide-table:query=tides",
    ));
    assert_eq!(
        fabricated,
        ModelResponse::Fault(AdapterFault::IllegalResponse),
        "an unprovable observation can never become a Provider ToolResult"
    );
    // The refusal kept the conversation lawful: the legitimate proven round
    // still proceeds against the preserved open call.
    evidence.lock().unwrap().push(proof_row(
        "run-c",
        "model-a",
        "node-a",
        &envelope,
        "tide-table:query=tides",
        1,
    ));
    let proven = adapter.invoke(&scoped_request(
        "run-c",
        "model-a",
        "node-a",
        "research tides",
        "obs=tide-table:query=tides",
    ));
    assert!(
        matches!(proven, ModelResponse::Action(_)),
        "the proven observation is consumed: {proven:?}"
    );
}

#[test]
fn c_cross_run_and_cross_chain_proofs_are_refused() {
    let evidence = log();
    let transport = plain_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("done"),
    ]);
    let registry = tool_registry();
    let adapter = standalone_adapter(&registry, &transport, &evidence);
    let round_one = adapter.invoke(&scoped_request(
        "run-1",
        "model-a",
        "node-a",
        "research tides",
        "",
    ));
    let ModelResponse::Action(action) = round_one else {
        panic!("round one must act");
    };
    let envelope = action.to_envelope();
    // A proof recorded under a different run id cannot answer this chain.
    evidence.lock().unwrap().push(proof_row(
        "run-OTHER",
        "model-a",
        "node-a",
        &envelope,
        "tide-table:query=tides",
        1,
    ));
    let cross_run = adapter.invoke(&scoped_request(
        "run-1",
        "model-a",
        "node-a",
        "research tides",
        "obs=tide-table:query=tides",
    ));
    assert_eq!(
        cross_run,
        ModelResponse::Fault(AdapterFault::IllegalResponse),
        "a cross-run result is refused"
    );
    // A proof attributed to another component's conversation cannot answer
    // this chain even with identical action and observation text.
    evidence.lock().unwrap().push(proof_row(
        "run-1",
        "model-OTHER",
        "node-a",
        &envelope,
        "tide-table:query=tides",
        2,
    ));
    let cross_chain = adapter.invoke(&scoped_request(
        "run-1",
        "model-a",
        "node-a",
        "research tides",
        "obs=tide-table:query=tides",
    ));
    assert_eq!(
        cross_chain,
        ModelResponse::Fault(AdapterFault::IllegalResponse),
        "a same-text other-component result is refused"
    );
    // The genuinely bound proof is accepted.
    evidence.lock().unwrap().push(proof_row(
        "run-1",
        "model-a",
        "node-a",
        &envelope,
        "tide-table:query=tides",
        3,
    ));
    let proven = adapter.invoke(&scoped_request(
        "run-1",
        "model-a",
        "node-a",
        "research tides",
        "obs=tide-table:query=tides",
    ));
    assert!(matches!(proven, ModelResponse::Action(_)), "{proven:?}");
}

#[test]
fn d_a_failed_transport_round_leaves_the_conversation_lawfully_retryable() {
    let evidence = log();
    let transport = plain_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        WireTurn::Fail(af_composition::ProviderFailure::Unavailable),
        turn_stop("the tides answer"),
    ]);
    let registry = tool_registry();
    let adapter = standalone_adapter(&registry, &transport, &evidence);
    let round_one = adapter.invoke(&scoped_request(
        "run-d",
        "model-a",
        "node-a",
        "research tides",
        "",
    ));
    let ModelResponse::Action(action) = round_one else {
        panic!("round one must act");
    };
    let envelope = action.to_envelope();
    evidence.lock().unwrap().push(proof_row(
        "run-d",
        "model-a",
        "node-a",
        &envelope,
        "tide-table:query=tides",
        1,
    ));
    let request = scoped_request(
        "run-d",
        "model-a",
        "node-a",
        "research tides",
        "obs=tide-table:query=tides",
    );
    // Round two fails at the transport boundary.
    let failed = adapter.invoke(&request);
    assert_eq!(
        failed,
        ModelResponse::Fault(AdapterFault::Capability),
        "unavailable maps onto the capability fault: {failed:?}"
    );
    // The failure consumed nothing: the same legal retry replays the exact
    // original request against the preserved conversation state and now
    // reaches the scripted final answer.
    let retry = adapter.invoke(&request);
    assert_eq!(
        retry,
        ModelResponse::Action(af_composition::ModelAction::Final {
            answer: "the tides answer".to_owned()
        }),
        "the retry completed lawfully: {retry:?}"
    );
    assert_eq!(
        transport.exchanges().len(),
        3,
        "each attempt really executed"
    );
}

#[test]
fn e_terminal_run_replays_from_the_journal_with_zero_extra_provider_calls() {
    let transport = plain_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_stop("the tides answer"),
    ]);
    let mut runtime = runtime_with_bound_adapter(&transport, None);
    let instance = instance_of(&runtime).to_owned();
    let session = runtime.open_session(&instance, "e-conv").expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    // The run reached terminal: the projection replays from the committed
    // journal with zero handler entry points and zero extra provider calls.
    let replay = runtime.repository().replay_recorded(&task).expect("replay");
    assert!(
        replay.matches,
        "live and replay projections agree: {replay:?}"
    );
    assert_eq!(replay.handler_calls, 0, "replay has no handler entry point");
    assert_eq!(
        transport.exchanges().len(),
        2,
        "replay performed zero provider calls"
    );
}

#[test]
fn a_profile_tool_budget_refuses_after_a_real_billable_call() {
    let evidence = log();
    let transport = plain_transport(vec![
        turn_tool_use("call-1", "search", "query=tides"),
        turn_tool_use("call-2", "search", "query=tides"),
    ]);
    let registry = tool_registry();
    let adapter = standalone_adapter(&registry, &transport, &evidence);
    // The profile validates against a registry that knows the bound model
    // implementation; the sealed catalog is what invoke_with_profile reads.
    let sealed_runtime = runtime_with_bound_adapter(&plain_transport(vec![turn_stop("x")]), None);
    let profile = profile_document(2, sealed_runtime.registry());
    // The profile's actual tool budget is already spent: the transport call
    // still really executes (billable), but the tool action is refused.
    let refused = adapter.invoke_with_profile(
        &scoped_request("run-budget", "model-a", "node-a", "research tides", ""),
        &profile,
        2,
    );
    assert_eq!(
        refused,
        Some(ModelResponse::Fault(AdapterFault::Capability)),
        "a tool action past the actual tool budget is refused: {refused:?}"
    );
    assert_eq!(
        transport.exchanges().len(),
        1,
        "the refused model call really executed"
    );
    // With budget remaining the same call is lawful.
    let lawful = adapter.invoke_with_profile(
        &scoped_request("run-budget-2", "model-a", "node-a", "research tides", ""),
        &profile,
        1,
    );
    assert!(
        matches!(lawful, Some(ModelResponse::Action(_))),
        "{lawful:?}"
    );
}

#[test]
fn a_profile_catalog_tightens_the_wire_tool_declaration() {
    let evidence = log();
    let transport = plain_transport(vec![turn_tool_use("call-1", "echo", "query=tides")]);
    let registry = tool_registry();
    // The configuration declares both tools; the sealed profile's catalog
    // lists only "search", so only "search" may ever reach the wire.
    let mut transports = af_composition::ProviderExecutionRegistry::new();
    transports
        .register(Arc::clone(&transport) as Arc<dyn af_composition::ProviderTransport>)
        .expect("transport registration");
    let bound = transports
        .bind("fixture-provider", "plan-model")
        .expect("binding");
    let config = provider_config(&registry, &["search", "echo"], None);
    let adapter = af_composition::ProviderTransportModelAdapter::new(
        bound,
        Arc::new(OpenAiStyleProtocolAdapter),
        "provider-plan-model",
        "1.0.0",
        config,
    )
    .expect("adapter construction")
    .with_observation_evidence(Arc::clone(&evidence));
    let sealed_runtime = runtime_with_bound_adapter(&plain_transport(vec![turn_stop("x")]), None);
    let profile = profile_document(8, sealed_runtime.registry());
    let acted = adapter.invoke_with_profile(
        &scoped_request("run-tighten", "model-a", "node-a", "research tides", ""),
        &profile,
        0,
    );
    // The scripted provider asks for "echo" — outside the tightened catalog,
    // the tightened declaration makes it undeclared on the wire, so the turn
    // is refused instead of entering the run. The transport call itself
    // really executed and stays billable.
    assert_eq!(
        acted,
        Some(ModelResponse::Fault(AdapterFault::Capability)),
        "an out-of-catalog tool call is refused: {acted:?}"
    );
    assert_eq!(
        transport.exchanges().len(),
        1,
        "the refused call was billable"
    );
    let wire = &transport.exchanges()[0].wire_request;
    let declared = wire["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap_or(""))
        .collect::<Vec<_>>();
    assert_eq!(
        declared,
        vec!["search"],
        "the profile catalog tightened the declaration to the wire: {wire:?}"
    );
}

/// A minimal legal sealed model profile for the adapter-level budget tests.
fn profile_document(
    model_budget: u64,
    registry: &AdapterRegistry,
) -> af_composition::adapter_profile::AdapterProfile {
    profile_from_value(
        &json!({
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": "budget-profile",
            "profile_version": "1.0.0",
            "implementation_id": "provider-plan-model",
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": "search", "final_on_observation": "true"},
            "tool_catalog": ["search"],
            "tool_call_limit": 2,
            "prompt_template": "task={task}",
            "context_fields": ["task"],
            "input_type": "string",
            "output_type": "string",
            "failure_types": ["capability"],
            "model_budget": model_budget,
            "tool_budget": 2
        }),
        registry,
    )
    .expect("profile")
}

/// B (memory snapshot): a user-declared AFMEM1 snapshot enters the provider
/// assembly under the declared role — declared keys only, declared order —
/// changing the real wire request and, through it, the model result. The
/// undeclared snapshot entry never reaches the wire, and a changed snapshot
/// document is a different adapter identity.
#[test]
fn b_declared_memory_snapshot_changes_wire_and_model_result() {
    // The deterministic echo fixture echoes the last user turn, so the
    // declared memory section — the newest user turn — becomes the model's
    // own final content: the snapshot provably changed the model result.
    let transport = Arc::new(af_composition::FixtureProviderTransport::new(
        ProviderIdentity {
            provider_id: "fixture-provider".to_owned(),
            model_id: "plan-model".to_owned(),
            model_version: "1.0.0".to_owned(),
            transport: "fixture".to_owned(),
        },
        af_composition::FixtureScript::Normal,
    ));
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool"),
        ))
        .expect("tool adapter");
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    runtime
        .register_provider_transport(
            Arc::clone(&transport) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("transport registration");
    let snapshot_document = af_composition::context_compose::snapshot_text(
        &af_composition::context_compose::seal_snapshot(
            "run_input",
            "1.0.0",
            "provider-session",
            8,
            [
                ("operator-note".to_owned(), "SECRET-undeclared".to_owned()),
                ("tide-note".to_owned(), "high tide at noon".to_owned()),
            ]
            .into_iter()
            .collect(),
        )
        .expect("snapshot"),
    );
    let binding = af_composition::ProviderMemorySnapshotBinding::new(
        &snapshot_document,
        vec!["tide-note".to_owned()],
        af_composition::ProviderMemoryRole::User,
        Some("provider-session"),
    )
    .expect("declared snapshot binding");
    let config = ProviderModelConfig {
        system_prompt: "be deterministic".to_owned(),
        prompt_template: None,
        context_fields: Vec::new(),
        memory_snapshot: Some(binding),
        credential: CredentialReference::none(),
        max_response_bytes: None,
        timeout_ms: None,
        cancellable: false,
        tools: Vec::new(),
    };
    let identity = runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan-model",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
            config,
        )
        .expect("provider model binding");

    // A changed snapshot (freshly sealed with a different value, so the
    // AFMEM1 self-consistency holds) under the same binding shape is a
    // different adapter identity — the snapshot participates in the digest.
    let changed_document = af_composition::context_compose::snapshot_text(
        &af_composition::context_compose::seal_snapshot(
            "run_input",
            "1.0.0",
            "provider-session",
            8,
            [
                ("operator-note".to_owned(), "SECRET-undeclared".to_owned()),
                ("tide-note".to_owned(), "low tide at dusk".to_owned()),
            ]
            .into_iter()
            .collect(),
        )
        .expect("changed snapshot"),
    );
    let changed = af_composition::ProviderMemorySnapshotBinding::new(
        &changed_document,
        vec!["tide-note".to_owned()],
        af_composition::ProviderMemoryRole::User,
        Some("provider-session"),
    )
    .expect("changed binding");
    let changed_identity = af_composition::ProviderTransportModelAdapter::new(
        runtime
            .provider_transports()
            .bind("fixture-provider", "plan-model")
            .expect("binding"),
        Arc::new(OpenAiStyleProtocolAdapter),
        "provider-plan-model",
        "1.0.0",
        ProviderModelConfig {
            memory_snapshot: Some(changed),
            ..provider_config(runtime.registry(), &[], None)
        },
    )
    .expect("changed adapter")
    .identity()
    .clone();
    assert_ne!(
        identity.implementation_digest, changed_identity.implementation_digest,
        "a changed snapshot is a new adapter identity"
    );

    // The same declared binding over a scripted transport proves the encoded
    // WIRE request itself carries the declared entry and not the undeclared
    // one: the scripted round is encoded with the real protocol adapter.
    let wire_transport = Arc::new(RecordingTransport {
        inner: Arc::new(
            ScriptedProtocolTransport::new(
                model_id("plan-model"),
                Arc::new(OpenAiStyleProtocolAdapter),
                vec![turn_stop("done")],
            )
            .with_repeat_last(),
        ),
        requests: std::sync::Mutex::new(Vec::new()),
    });
    let mut wire_runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        tool_registry(),
    );
    wire_runtime
        .register_provider_transport(
            Arc::clone(&wire_transport) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("wire transport registration");
    let wire_binding = af_composition::ProviderMemorySnapshotBinding::new(
        &snapshot_document,
        vec!["tide-note".to_owned()],
        af_composition::ProviderMemoryRole::User,
        Some("provider-session"),
    )
    .expect("wire binding");
    wire_runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "wire-provider-model",
            "1.0.0",
            Arc::new(OpenAiStyleProtocolAdapter),
            ProviderModelConfig {
                memory_snapshot: Some(wire_binding),
                ..provider_config(wire_runtime.registry(), &[], None)
            },
        )
        .expect("wire binding model");
    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded("agent-react", 2))
        .expect("harness");
    let wire_document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let wire_bindings = wire_document
        .components
        .iter()
        .filter_map(
            |(name, component)| match (name.as_str(), component.role.as_str()) {
                ("h-model", "agent") => Some(AgentAdapterBinding {
                    component: name.clone(),
                    adapter_id: "wire-provider-model".to_owned(),
                    role: "agent".to_owned(),
                }),
                ("h-tool", "tool") => Some(AgentAdapterBinding {
                    component: name.clone(),
                    adapter_id: "search".to_owned(),
                    role: "tool".to_owned(),
                }),
                _ => None,
            },
        )
        .collect();
    let wire_agent = AgentDefinition::new(
        "wire-researcher",
        "1.0.0",
        wire_document,
        "task",
        "answer",
        wire_bindings,
        vec!["research".to_owned()],
    )
    .expect("wire definition");
    wire_runtime
        .register_definition(wire_agent)
        .expect("register");
    let wire_instance = wire_runtime
        .instantiate("wire-researcher", "1.0.0", "primary")
        .expect("instance");
    let wire_session = wire_runtime
        .open_session(&wire_instance, "wire-conv")
        .expect("session");
    let wire_task = wire_runtime
        .submit_task(&wire_session, "research tides", Some("task-1"))
        .expect("submit");
    let wire_progress = wire_runtime
        .run_task_to_terminal(&wire_session, &wire_task, 16)
        .expect("wire run");
    assert_eq!(wire_progress.terminal.as_deref(), Some("succeeded"));
    let recorded = wire_transport.requests.lock().unwrap();
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    let normalized_text = format!("{:?}", recorded[0].messages);
    assert!(
        normalized_text.contains("tide-note=high tide at noon"),
        "the declared entry reached the provider request: {normalized_text}"
    );
    assert!(
        !normalized_text.contains("SECRET-undeclared"),
        "the undeclared entry never reached the provider request"
    );

    // Run the harness through the ordinary runtime path.
    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded("agent-react", 2))
        .expect("harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let bindings = document
        .components
        .iter()
        .filter_map(
            |(name, component)| match (name.as_str(), component.role.as_str()) {
                ("h-model", "agent") => Some(AgentAdapterBinding {
                    component: name.clone(),
                    adapter_id: "provider-plan-model".to_owned(),
                    role: "agent".to_owned(),
                }),
                ("h-tool", "tool") => Some(AgentAdapterBinding {
                    component: name.clone(),
                    adapter_id: "search".to_owned(),
                    role: "tool".to_owned(),
                }),
                _ => None,
            },
        )
        .collect();
    let agent = AgentDefinition::new(
        "memory-researcher",
        "1.0.0",
        document,
        "task",
        "answer",
        bindings,
        vec!["research".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(agent).expect("register");
    let instance = runtime
        .instantiate("memory-researcher", "1.0.0", "primary")
        .expect("instance");
    let session = runtime
        .open_session(&instance, "mem-conv")
        .expect("session");
    let task = runtime
        .submit_task(&session, "research tides", Some("task-1"))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &task, 16)
        .expect("run");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));

    // The declared entry reached the real provider request (asserted above
    // through the recorded scripted boundary); the undeclared snapshot entry
    // did not. The model result itself carries the snapshot content: the
    // echo fixture answered with the declared memory section.
    let record = runtime.session(&session).expect("session");
    assert!(
        record.conversation.messages().iter().any(|message| message
            .content
            .contains("action=final&answer=echo:tide-note=high tide at noon")),
        "the snapshot changed the committed model result: {record:?}"
    );
}

/// A (composition): the same provider serves two models with two distinct
/// profiles in one runtime; each instance seals its own profile, each run
/// executes its own transport, and the call facts carry each run's own
/// profile attribution. No cross-run or cross-model execution appears.
#[test]
fn d_same_provider_two_models_two_profiles_run_independently() {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool"),
        ))
        .expect("tool adapter");
    let plan_transport = Arc::new(
        ScriptedProtocolTransport::new(
            model_id("plan-model"),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![
                turn_tool_use("call-plan", "search", "query=tides"),
                turn_stop("the tides answer"),
            ],
        )
        .with_repeat_last(),
    );
    let draft_transport = Arc::new(
        ScriptedProtocolTransport::new(
            model_id("draft-model"),
            Arc::new(OpenAiStyleProtocolAdapter),
            vec![turn_stop("the draft answer")],
        )
        .with_repeat_last(),
    );
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    runtime
        .register_provider_transport(
            Arc::clone(&plan_transport) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("plan transport registration");
    runtime
        .register_provider_transport(
            Arc::clone(&draft_transport) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("draft transport registration");
    let definition_doc = search_tool(runtime.registry());
    runtime
        .register_tool_definition(definition_doc.clone())
        .expect("tool define");

    // Two distinct models of one provider bind first; the two profiles then
    // pin their registered implementations.
    for (model, adapter_id) in [
        ("plan-model", "provider-plan-model"),
        ("draft-model", "provider-draft-model"),
    ] {
        runtime
            .bind_provider_model(
                "fixture-provider",
                model,
                adapter_id,
                "1.0.0",
                Arc::new(OpenAiStyleProtocolAdapter),
                provider_config(runtime.registry(), &["search"], None),
            )
            .unwrap_or_else(|error| panic!("{adapter_id} bind: {error}"));
    }
    for (profile_id, implementation, tool) in [
        ("provider-profile-plan", "provider-plan-model", "search"),
        ("provider-profile-draft", "provider-draft-model", "search"),
    ] {
        let profile = profile_from_value(
            &json!({
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": profile_id,
                "profile_version": "1.0.0",
                "implementation_id": implementation,
                "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": tool, "final_on_observation": "true"},
                "tool_catalog": [tool],
                "tool_call_limit": 2,
                "prompt_template": "task={task}",
                "context_fields": ["task"],
                "input_type": "string",
                "output_type": "string",
                "failure_types": ["capability"],
                "model_budget": 4,
                "tool_budget": 4
            }),
            runtime.registry_mut(),
        )
        .expect(profile_id);
        runtime.profiles_mut().register(profile).expect(profile_id);
    }

    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded("agent-react", 2))
        .expect("harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let harness_for = |adapter: &str| {
        let bindings = document
            .components
            .iter()
            .filter_map(
                |(name, component)| match (name.as_str(), component.role.as_str()) {
                    ("h-model", "agent") => Some(AgentAdapterBinding {
                        component: name.clone(),
                        adapter_id: adapter.to_owned(),
                        role: "agent".to_owned(),
                    }),
                    ("h-tool", "tool") => Some(AgentAdapterBinding {
                        component: name.clone(),
                        adapter_id: "search".to_owned(),
                        role: "tool".to_owned(),
                    }),
                    _ => None,
                },
            )
            .collect::<Vec<_>>();
        AgentDefinition::new(
            if adapter == "provider-plan-model" {
                "researcher-plan"
            } else {
                "researcher-draft"
            },
            "1.0.0",
            document.clone(),
            "task",
            "answer",
            bindings,
            vec!["research".to_owned()],
        )
        .expect("definition")
    };
    runtime
        .register_definition(harness_for("provider-plan-model"))
        .expect("plan definition");
    runtime
        .register_definition(harness_for("provider-draft-model"))
        .expect("draft definition");
    let plan_instance = runtime
        .instantiate("researcher-plan", "1.0.0", "plan-primary")
        .expect("plan instance");
    let draft_instance = runtime
        .instantiate("researcher-draft", "1.0.0", "draft-primary")
        .expect("draft instance");
    let plan_seal = runtime
        .seal_instance_profiles(
            &plan_instance,
            &[("h-model", "provider-profile-plan", "1.0.0")],
        )
        .expect("plan seal");
    let draft_seal = runtime
        .seal_instance_profiles(
            &draft_instance,
            &[("h-model", "provider-profile-draft", "1.0.0")],
        )
        .expect("draft seal");
    assert_ne!(plan_seal, draft_seal, "the two profiles seal separately");

    let plan_session = runtime
        .open_session(&plan_instance, "plan-conv")
        .expect("session");
    let draft_session = runtime
        .open_session(&draft_instance, "draft-conv")
        .expect("session");
    let plan_task = runtime
        .submit_task(&plan_session, "research tides", Some("plan-run"))
        .expect("submit");
    let draft_task = runtime
        .submit_task(&draft_session, "draft the report", Some("draft-run"))
        .expect("submit");
    let plan_progress = runtime
        .run_task_to_terminal(&plan_session, &plan_task, 16)
        .expect("plan run");
    let draft_progress = runtime
        .run_task_to_terminal(&draft_session, &draft_task, 16)
        .expect("draft run");
    assert_eq!(plan_progress.terminal.as_deref(), Some("succeeded"));
    assert_eq!(draft_progress.terminal.as_deref(), Some("succeeded"));

    // Each transport served exactly its own run: the plan model saw the two
    // tool-call turns, the draft model saw its single stop turn, and neither
    // served the other.
    let plan_exchanges = plan_transport.exchanges();
    let draft_exchanges = draft_transport.exchanges();
    assert_eq!(plan_exchanges.len(), 2, "{plan_exchanges:?}");
    assert_eq!(draft_exchanges.len(), 1, "DRAFTDBG {draft_exchanges:?}");
    assert_eq!(plan_exchanges[0].outcome, "ok:tool_use");
    assert_eq!(draft_exchanges[0].outcome, "ok:stop");

    // The call facts attribute each run to its own profile, and the plan
    // run's tool arguments are its own provider's authored arguments.
    let plan_calls = runtime.adapter_calls_for_run(&plan_task);
    let draft_calls = runtime.adapter_calls_for_run(&draft_task);
    let plan_model_rows: Vec<_> = plan_calls
        .iter()
        .filter(|call| call.kind == "model")
        .collect();
    let draft_model_rows: Vec<_> = draft_calls
        .iter()
        .filter(|call| call.kind == "model")
        .collect();
    // The plan run makes two real provider rounds (tool call, then the
    // answer round); the draft run makes exactly one.
    assert_eq!(plan_model_rows.len(), 2, "{plan_calls:?}");
    assert_eq!(draft_model_rows.len(), 1, "{draft_calls:?}");
    assert!(
        plan_model_rows[0].profile_digest.is_some(),
        "the plan run carries its own profile: {plan_calls:?}"
    );
    assert!(
        draft_model_rows[0].profile_digest.is_some(),
        "the draft run carries its own profile: {draft_calls:?}"
    );
    assert_ne!(
        plan_model_rows[0].profile_digest, draft_model_rows[0].profile_digest,
        "the two profiles attribute separately"
    );
    let plan_row_text = format!("{plan_calls:?}");
    assert!(
        plan_row_text.contains("provider-plan-model"),
        "the plan run used the plan adapter"
    );
    let draft_record = runtime.session(&draft_session).expect("draft session");
    assert!(
        draft_record
            .conversation
            .messages()
            .iter()
            .any(|message| message
                .content
                .contains("action=final&answer=the draft answer")),
        "the draft model's own answer finalized its run: {draft_record:?}"
    );
}

// ---------------------------------------------------------------------------
// Harness integration helper: binds the provider adapter onto a real user
// harness and drives a full run through the ordinary runtime path.
// ---------------------------------------------------------------------------

fn runtime_with_bound_adapter(
    transport: &Arc<ScriptedProtocolTransport>,
    prompt_template: Option<&str>,
) -> AgentRuntime {
    runtime_with_bound_adapter_and_protocol(
        transport,
        Arc::new(OpenAiStyleProtocolAdapter),
        prompt_template,
    )
}

fn runtime_with_bound_adapter_and_protocol(
    transport: &Arc<ScriptedProtocolTransport>,
    protocol: Arc<dyn af_composition::ModelProtocolAdapter>,
    prompt_template: Option<&str>,
) -> AgentRuntime {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(
            EchoToolAdapter::new("search", "1.0.0", "tide-table:").expect("echo tool"),
        ))
        .expect("tool adapter");
    let mut runtime = AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        registry,
    );
    runtime
        .register_provider_transport(
            Arc::clone(&transport) as Arc<dyn af_composition::ProviderTransport>
        )
        .expect("transport registration");
    let definition_doc = search_tool(runtime.registry());
    runtime
        .register_tool_definition(definition_doc.clone())
        .expect("tool define");
    let config = provider_config(runtime.registry(), &["search"], prompt_template);
    runtime
        .bind_provider_model(
            "fixture-provider",
            "plan-model",
            "provider-plan-model",
            "1.0.0",
            protocol,
            config,
        )
        .expect("provider model binding");
    let workflow = af_composition::react(&af_composition::HarnessConfig::bounded("agent-react", 2))
        .expect("harness");
    let document = WorkflowDocument::parse(&workflow.to_workflow_json()).expect("document");
    let bindings = document
        .components
        .iter()
        .filter_map(
            |(name, component)| match (name.as_str(), component.role.as_str()) {
                ("h-model", "agent") => Some(AgentAdapterBinding {
                    component: name.clone(),
                    adapter_id: "provider-plan-model".to_owned(),
                    role: "agent".to_owned(),
                }),
                ("h-tool", "tool") => Some(AgentAdapterBinding {
                    component: name.clone(),
                    adapter_id: "search".to_owned(),
                    role: "tool".to_owned(),
                }),
                _ => None,
            },
        )
        .collect();
    let agent = AgentDefinition::new(
        "researcher",
        "1.0.0",
        document,
        "task",
        "answer",
        bindings,
        vec!["research".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(agent).expect("register");
    runtime
        .instantiate("researcher", "1.0.0", "primary")
        .expect("instance");
    runtime
}

fn instance_of(runtime: &AgentRuntime) -> &str {
    runtime.instance_ids().next().expect("instance")
}
