//! Round 12 studio integration: profiles, user harnesses, project assets,
//! and handoff ownership. This target is new and may be run as a whole.

use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, AuthoringProject, CompileWorld,
    FacadeLimits, HandoffRejection, OrchestrationDocument, OrchestrationEngine,
    OrchestrationHandoffStore, OrchestrationInstance, WorkflowDocument, example_adapter_registry,
};
use serde_json::{Value, json};

fn harness_text(id: &str, steps: u32) -> String {
    af_composition::user_harness::explicit_react_document(id, steps).to_string()
}

fn profile_text(id: &str, config: &Value) -> Value {
    json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": id,
        "profile_version": "1.0.0",
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": config,
        "tool_catalog": ["search", "echo"],
        "tool_call_limit": 2,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": 8,
        "tool_budget": 8
    })
}

fn bind_and_run(
    task: &str,
    profile_id: &str,
    config: &Value,
) -> (String, Vec<af_composition::adapter_profile::DecisionTrace>) {
    let registry = example_adapter_registry().expect("registry");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    let profile = af_composition::adapter_profile::profile_from_value(
        &profile_text(profile_id, config),
        runtime.registry_mut(),
    )
    .expect("profile");
    let pin = profile.implementation_pin.clone();
    runtime
        .profiles_mut()
        .register(profile)
        .expect("register profile");

    let assembled =
        af_composition::user_harness::assemble_user_harness(&harness_text("lookup-loop", 2))
            .expect("assemble");
    assert!(assembled.assembly.bounded_unrolling);
    let workflow = WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("parse");
    let _ = workflow.composition.name.clone();

    let definition = AgentDefinition::new(
        "worker",
        "1.0.0",
        workflow,
        "task",
        "answer",
        vec![
            AgentAdapterBinding {
                component: "h-model".to_owned(),
                adapter_id: "react-model".to_owned(),
                role: "agent".to_owned(),
            },
            AgentAdapterBinding {
                component: "h-tool".to_owned(),
                adapter_id: "search".to_owned(),
                role: "tool".to_owned(),
            },
        ],
        vec!["worker".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let instance = runtime
        .instantiate("worker", "1.0.0", profile_id)
        .expect("instance");
    let digest = runtime
        .seal_instance_profiles(&instance, &[("h-model", profile_id, "1.0.0")])
        .expect("seal");
    assert!(!digest.is_empty());
    assert!(pin.contains("react-model"));

    let session = runtime.open_session(&instance, "conv").expect("session");
    let run = runtime
        .submit_task(&session, task, Some(&format!("run-{profile_id}")))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(&session, &run, 16)
        .expect("run");
    let traces = runtime.decision_log();
    (progress.terminal.unwrap_or_default(), traces)
}

#[test]
fn user_harness_rejects_template_name_and_empty_parts() {
    let empty = af_composition::user_harness::empty_harness("blank");
    let error =
        af_composition::user_harness::assemble_user_harness(&empty.to_string()).expect_err("empty");
    assert_eq!(error.code(), "harness_graph_required");
    let mut named = serde_json::from_str::<Value>(&harness_text("named", 2)).expect("json");
    named["template"] = json!("react");
    let error = af_composition::user_harness::assemble_user_harness(&named.to_string())
        .expect_err("template");
    assert_eq!(error.code(), "harness_template_refused");
}

#[test]
fn profile_config_changes_tool_selection_and_stops_after_final() {
    let (terminal_search, search_traces) = bind_and_run(
        "tides",
        "search-first",
        &json!({"default_tool": "search", "final_on_observation": "true"}),
    );
    let (terminal_echo, echo_traces) = bind_and_run(
        "weather report",
        "echo-route",
        &json!({
            "default_tool": "search",
            "route_keyword": "weather",
            "route_tool": "echo",
            "final_on_observation": "true"
        }),
    );
    assert_eq!(terminal_search, "succeeded");
    assert_eq!(terminal_echo, "succeeded");
    let search_tool = search_traces.iter().find_map(|trace| trace.tool.clone());
    let echo_tool = echo_traces.iter().find_map(|trace| trace.tool.clone());
    assert_eq!(search_tool.as_deref(), Some("search"));
    assert_eq!(echo_tool.as_deref(), Some("echo"));
    assert_ne!(search_tool, echo_tool);
    assert!(
        search_traces.iter().any(|trace| trace.observation_bound),
        "tool observation must enter the next model input"
    );
    let final_at = echo_traces
        .iter()
        .position(|trace| trace.final_answer.is_some())
        .expect("final");
    assert!(
        echo_traces
            .iter()
            .skip(final_at + 1)
            .all(|trace| trace.tool.is_none()),
        "no tool call after final"
    );
    assert_eq!(
        search_traces[0].implementation_pin,
        echo_traces[0].implementation_pin
    );
    assert_ne!(
        search_traces[0].profile_digest,
        echo_traces[0].profile_digest
    );
}

#[test]
fn same_harness_two_agents_keep_distinct_profile_results() {
    let registry = example_adapter_registry().expect("registry");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    for (id, config) in [
        (
            "search-first",
            json!({"default_tool": "search", "final_on_observation": "true"}),
        ),
        (
            "echo-route",
            json!({
                "default_tool": "search",
                "route_keyword": "weather",
                "route_tool": "echo",
                "final_on_observation": "true"
            }),
        ),
    ] {
        let profile = af_composition::adapter_profile::profile_from_value(
            &profile_text(id, &config),
            runtime.registry_mut(),
        )
        .expect(id);
        runtime.profiles_mut().register(profile).expect(id);
    }
    let assembled = af_composition::user_harness::assemble_user_harness(&harness_text("shared", 2))
        .expect("assemble");
    let workflow = WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("parse");
    for agent_id in ["researcher", "writer"] {
        let definition = AgentDefinition::new(
            agent_id,
            "1.0.0",
            workflow.clone(),
            "task",
            "answer",
            vec![
                AgentAdapterBinding {
                    component: "h-model".to_owned(),
                    adapter_id: "react-model".to_owned(),
                    role: "agent".to_owned(),
                },
                AgentAdapterBinding {
                    component: "h-tool".to_owned(),
                    adapter_id: "search".to_owned(),
                    role: "tool".to_owned(),
                },
            ],
            vec![agent_id.to_owned()],
        )
        .expect(agent_id);
        runtime.register_definition(definition).expect(agent_id);
    }
    let researcher = runtime
        .instantiate("researcher", "1.0.0", "researcher")
        .expect("researcher");
    let writer = runtime
        .instantiate("writer", "1.0.0", "writer")
        .expect("writer");
    runtime
        .seal_instance_profiles(&researcher, &[("h-model", "search-first", "1.0.0")])
        .expect("seal researcher");
    runtime
        .seal_instance_profiles(&writer, &[("h-model", "echo-route", "1.0.0")])
        .expect("seal writer");
    runtime.clear_decision_log();
    let session_a = runtime
        .open_session(&researcher, "conv")
        .expect("session a");
    let run_a = runtime
        .submit_task(&session_a, "tides", Some("run-researcher"))
        .expect("run a");
    runtime
        .run_task_to_terminal(&session_a, &run_a, 16)
        .expect("finish a");
    let search_traces = runtime.decision_log();
    runtime.clear_decision_log();
    let session_b = runtime.open_session(&writer, "conv").expect("session b");
    let run_b = runtime
        .submit_task(&session_b, "weather report", Some("run-writer"))
        .expect("run b");
    runtime
        .run_task_to_terminal(&session_b, &run_b, 16)
        .expect("finish b");
    let echo_traces = runtime.decision_log();
    assert_ne!(run_a, run_b);
    assert_eq!(
        search_traces
            .iter()
            .find_map(|trace| trace.tool.clone())
            .as_deref(),
        Some("search")
    );
    assert_eq!(
        echo_traces
            .iter()
            .find_map(|trace| trace.tool.clone())
            .as_deref(),
        Some("echo")
    );
    assert_ne!(
        researcher_digest(&runtime, &researcher),
        researcher_digest(&runtime, &writer)
    );
}

fn researcher_digest(runtime: &AgentRuntime, instance_id: &str) -> String {
    runtime
        .instance(instance_id)
        .and_then(|instance| instance.profile_seal.as_ref())
        .map(|seal| seal.digest.clone())
        .unwrap_or_default()
}

#[test]
fn sealed_profile_is_stable_when_the_store_gains_a_new_version() {
    let registry = example_adapter_registry().expect("registry");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    let first = af_composition::adapter_profile::profile_from_value(
        &profile_text(
            "search-first",
            &json!({"default_tool": "search", "final_on_observation": "true"}),
        ),
        runtime.registry_mut(),
    )
    .expect("v1");
    runtime.profiles_mut().register(first).expect("v1");
    let assembled = af_composition::user_harness::assemble_user_harness(&harness_text("stable", 2))
        .expect("assemble");
    let workflow = WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("parse");
    let definition = AgentDefinition::new(
        "worker",
        "1.0.0",
        workflow,
        "task",
        "answer",
        vec![AgentAdapterBinding {
            component: "h-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec![],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let old = runtime.instantiate("worker", "1.0.0", "old").expect("old");
    let old_digest = runtime
        .seal_instance_profiles(&old, &[("h-model", "search-first", "1.0.0")])
        .expect("seal old");
    let replacement = af_composition::adapter_profile::profile_from_value(
        &profile_text(
            "search-first",
            &json!({"default_tool": "echo", "final_on_observation": "true"}),
        ),
        runtime.registry_mut(),
    )
    .expect("replacement");
    let error = runtime
        .profiles_mut()
        .register(replacement)
        .expect_err("immutable version");
    assert_eq!(error.code(), "profile_immutable");
    let still = runtime
        .instance(&old)
        .expect("old instance")
        .profile_seal
        .as_ref()
        .expect("seal");
    assert_eq!(still.digest, old_digest);
    let error = runtime
        .seal_instance_profiles(&old, &[("h-model", "search-first", "1.0.0")])
        .expect("idempotent");
    assert_eq!(error, old_digest);
}

#[test]
fn project_round_trip_keeps_asset_references() {
    let root = std::env::temp_dir().join(format!("af-studio-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut project = AuthoringProject::create(&root, "studio-demo").expect("create");
    project
        .save_harness("lookup-loop", &harness_text("lookup-loop", 2))
        .expect("harness");
    project
        .save_profile(
            "search-first",
            &profile_text(
                "search-first",
                &json!({"default_tool": "search", "final_on_observation": "true"}),
            )
            .to_string(),
        )
        .expect("profile");
    let run = json!({
        "format": "agentflow.run-configuration.experimental",
        "id": "run-a",
        "orchestration": "collab",
        "orchestration_digest": "digest-a",
        "entry_input": "weather",
        "profile_id": "search-first",
        "profile_digest": "profile-digest-a",
        "budget": {"model_calls": 4}
    });
    project
        .save_run_config("run-a", &run.to_string())
        .expect("run config");
    let deps = project.dependencies();
    assert_eq!(deps[0].1, "collab");
    assert_eq!(deps[0].2, "search-first");
    drop(project);
    let mut reopened = AuthoringProject::open(&root).expect("reopen");
    let text = reopened.read_asset("harness", "lookup-loop").expect("read");
    assert!(text.contains("lookup-loop"));
    assert!(text.contains("decision"));
    reopened
        .copy_asset("harness", "lookup-loop", "lookup-copy")
        .expect("copy");
    let export_root = std::env::temp_dir().join(format!("af-studio-export-{}", std::process::id()));
    let import_root = std::env::temp_dir().join(format!("af-studio-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&export_root);
    let _ = std::fs::remove_dir_all(&import_root);
    reopened.export_bundle(&export_root).expect("export");
    let imported = AuthoringProject::import_bundle(&export_root, &import_root).expect("import");
    assert!(
        imported
            .read_asset("run_config", "run-a")
            .expect("run")
            .contains("digest-a")
    );
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&export_root);
    let _ = std::fs::remove_dir_all(&import_root);
}

#[test]
fn retain_failure_returns_the_instance_with_children() {
    let registry = example_adapter_registry().expect("registry");
    let runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    let mut store = OrchestrationHandoffStore::with_limit(1);
    let document = single_doc();
    let parsed = OrchestrationDocument::parse(&document.to_string()).expect("doc");
    // No agents registered: prepare still needs a binding. Build a prepared
    // instance only when the runtime has the agent. This test uses the store
    // API directly with a prepared instance from a registered runtime.
    let _ = (runtime, parsed);
    let mut runtime = prepared_runtime();
    let instance = prepare_active(&mut runtime, "keep-me");
    assert!(
        instance.has_active_children() || instance.has_open_reservations(),
        "the prepared instance must still own work after a refused retain"
    );
    store.fail_next_retain();
    let HandoffRejection { error, instance } = *store
        .retain(instance, "stall", "injected".to_owned())
        .expect_err("injected");
    assert_eq!(error.code(), "orchestration_handoff_injected");
    assert_eq!(instance.instance_id(), "keep-me");
    assert!(store.is_empty());
}

#[test]
fn facade_retain_failure_keeps_original_error_and_children() {
    let mut runtime = prepared_runtime();
    runtime.set_handoff_limit(4).expect("limit");
    runtime.fail_next_handoff_retain();
    let document = OrchestrationDocument::parse(&single_doc().to_string()).expect("doc");
    let binding = document.bind(&runtime).expect("bind");
    let error = OrchestrationEngine::execute_limited(
        &mut runtime,
        &document,
        &binding,
        "stall-exec",
        FacadeLimits {
            cleanup_guard: 0,
            execute_guard: 8,
        },
    )
    .expect_err("stall");
    assert_eq!(error.code(), "orchestration_advance_stalled");
    let held = runtime.unreleased_handoffs().get("stall-exec");
    assert!(held.is_some(), "rejected handoff must remain owned");
    let held = held.expect("held");
    assert!(
        held.has_active_children() || held.has_open_reservations(),
        "started children or reservations must survive a failed retain"
    );
    let owned_session = held
        .sessions()
        .values()
        .next()
        .expect("retained collaboration Session")
        .clone();
    assert!(runtime.owns_unreleased_session(&owned_session));
    assert!(!runtime.owns_unreleased_session("foreign-session"));
}

fn prepared_runtime() -> AgentRuntime {
    let registry = example_adapter_registry().expect("registry");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    let workflow = stall_workflow();
    let definition = AgentDefinition::new(
        "writer",
        "1.0.0",
        workflow,
        "topic",
        "summary",
        Vec::new(),
        vec!["writer".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    runtime
        .instantiate("writer", "1.0.0", "writer-inst")
        .expect("instance");
    runtime
}

fn prepare_active(runtime: &mut AgentRuntime, id: &str) -> OrchestrationInstance {
    let document = OrchestrationDocument::parse(&single_doc().to_string()).expect("doc");
    let binding = document.bind(runtime).expect("bind");
    let mut instance =
        OrchestrationInstance::prepare(runtime, document, binding, id, id).expect("prepare");
    instance.start().expect("start");
    let _ = instance.advance(runtime, 1);
    instance
}

fn stall_workflow() -> WorkflowDocument {
    let text = r#"{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "two-tool-stall",
  "root": "chain",
  "nodes": [
    {"id": "topic", "kind": "input", "name": "topic"},
    {"id": "chain", "kind": "sequence", "children": ["alpha", "beta"]},
    {"id": "alpha", "kind": "tool", "component": "alpha-tool"},
    {"id": "beta", "kind": "tool", "component": "beta-tool"}
  ],
  "edges": [
    {"from": "topic", "from_port": "out", "to": "alpha", "to_port": "in"},
    {"from": "alpha", "from_port": "out", "to": "beta", "to_port": "in"}
  ],
  "components": [
    {"name": "alpha-tool", "version": "sim-1", "role": "tool",
     "behavior": "prefix", "prefix": "alpha",
     "assembly_pin": "experimental-sim/alpha-tool@sim-1", "support": "simulated"},
    {"name": "beta-tool", "version": "sim-1", "role": "tool",
     "behavior": "prefix", "prefix": "beta",
     "assembly_pin": "experimental-sim/beta-tool@sim-1", "support": "simulated"}
  ],
  "budgets": {"advance_turns": 1, "model_calls": 0, "tool_calls": 8}
}"#;
    WorkflowDocument::parse(text).expect("workflow")
}

fn single_doc() -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "cu-single",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "research tides",
             "max_turns": 1}
        ],
        "edges": [],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 1, "model_calls": 64, "tool_calls": 64}
    })
}

#[test]
fn json_string_is_not_a_native_record() {
    let error =
        af_composition::structured::native_string(r#"{"tool":"search"}"#).expect_err("json");
    assert_eq!(error.code(), "json_string_is_not_record");
}

#[test]
fn unknown_profile_and_illegal_config_are_rejected() {
    let registry = example_adapter_registry().expect("registry");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    let mut bad = profile_text("bad", &json!({"default_tool": "search"}));
    bad["implementation_id"] = json!("missing-model");
    let error = af_composition::adapter_profile::profile_from_value(&bad, runtime.registry_mut())
        .expect_err("unknown");
    assert_eq!(error.code(), "profile_implementation_unknown");
    let mut illegal = profile_text("illegal", &json!({"default_tool": "search", "nope": "1"}));
    illegal["profile_id"] = json!("illegal");
    let error =
        af_composition::adapter_profile::profile_from_value(&illegal, runtime.registry_mut())
            .expect_err("illegal");
    assert_eq!(error.code(), "profile_config_rejected");
}
