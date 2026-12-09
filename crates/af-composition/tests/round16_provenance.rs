//! Round 16 orchestration provenance and collaboration-isolation regressions.
//! This target is focused and does not sweep the crate.

use std::collections::BTreeSet;

use af_composition::context_compose::parse_segments;
use af_composition::user_harness::assemble_user_harness;
use af_composition::{
    AgentDefinition, AgentRuntime, CollaborationPhase, CompileWorld, ContextSourceKind,
    ConversationRole, InstanceEvent, OrchestrationDocument, OrchestrationInstance,
    WorkflowDocument,
};
use serde_json::{Value, json};

fn echo_workflow() -> WorkflowDocument {
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round16-echo",
        "version": "1.0.0",
        "root": "main",
        "prompt_template": "task={task}",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "echo", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["echo"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "echo", "to_port": "in"}
        ],
    });
    let assembled = assemble_user_harness(&harness.to_string()).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow")
}

fn runtime() -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::AdapterRegistry::new(),
    );
    runtime
        .register_definition(
            AgentDefinition::new(
                "round16-echo",
                "1.0.0",
                echo_workflow(),
                "task",
                "answer",
                Vec::new(),
                vec!["review".to_owned()],
            )
            .expect("definition"),
        )
        .expect("register");
    for name in ["shared-agent", "worker-inst", "supervisor-inst"] {
        runtime
            .instantiate("round16-echo", "1.0.0", name)
            .unwrap_or_else(|error| panic!("instantiate {name}: {error}"));
    }
    runtime
}

/// `shared == true` binds both logical nodes to the same materialized agent
/// instance. Otherwise the worker and supervisor use distinct instances. Both
/// modes reuse the named instances across executions.
fn collaboration_doc(task: &str, supervisor_sources: Value, shared: bool) -> Value {
    let (worker_instance, supervisor_instance) = if shared {
        ("shared-agent", "shared-agent")
    } else {
        ("worker-inst", "supervisor-inst")
    };
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "round16-provenance",
        "version": "1.0.0",
        "entry_task": task,
        "agents": [
            {"node": "worker", "definition": "round16-echo", "version": "1.0.0",
             "instance_name": worker_instance, "capabilities": [], "role": "worker"},
            {"node": "supervisor", "definition": "round16-echo", "version": "1.0.0",
             "instance_name": supervisor_instance, "capabilities": [], "role": "supervisor"}
        ],
        "context_visibility": {
            "worker": ["run_input"],
            "supervisor": supervisor_sources
        },
        "steps": [
            {"id": "work", "kind": "task", "agent": "worker", "input": task, "max_turns": 8},
            {"id": "watch", "kind": "task", "agent": "supervisor",
             "input": {"from": "work", "port": "result"}, "max_turns": 8},
            {"id": "chain", "kind": "sequence", "chain": ["work", "watch"]}
        ],
        "edges": [
            {"from_step": "work", "from_port": "result", "to_step": "watch", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root",
             "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 16,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    })
}

fn drive(runtime: &mut AgentRuntime, document: Value, execution: &str) -> OrchestrationInstance {
    let document = OrchestrationDocument::parse(&document.to_string()).expect("orchestration");
    let binding = document.bind(runtime).expect("binding");
    let mut instance = OrchestrationInstance::prepare(
        runtime,
        document,
        binding,
        execution,
        &format!("{execution}-instance"),
    )
    .expect("prepare");
    instance.start().expect("start");
    for _ in 0..64 {
        if instance.phase().is_terminal() {
            break;
        }
        instance.advance(runtime, 4).expect("advance");
    }
    assert_eq!(instance.phase(), CollaborationPhase::Succeeded);
    instance
}

fn submitted(instance: &OrchestrationInstance, task_id: &str) -> InstanceEvent {
    instance
        .observe_since(0, 128)
        .expect("events")
        .events
        .into_iter()
        .find(|event| {
            event.kind == "child_submitted" && event.payload["task_id"].as_str() == Some(task_id)
        })
        .unwrap_or_else(|| panic!("missing child_submitted for {task_id}"))
}

fn task_input(runtime: &AgentRuntime, instance: &OrchestrationInstance, task_id: &str) -> String {
    let run_id = &instance
        .history()
        .iter()
        .find(|attempt| attempt.task_id == task_id)
        .unwrap_or_else(|| panic!("missing attempt {task_id}"))
        .run_id;
    runtime
        .repository()
        .report(run_id)
        .expect("run report")
        .invocations
        .iter()
        .find(|invocation| invocation.node_id == "echo")
        .expect("echo invocation")
        .inputs
        .get("in")
        .expect("echo input")
        .clone()
}

fn source_for_role(role: ConversationRole) -> ContextSourceKind {
    if role == ConversationRole::Tool {
        ContextSourceKind::ToolObservation
    } else {
        ContextSourceKind::Conversation
    }
}

#[test]
fn shared_instance_two_collaborations_are_isolated_and_use_exact_sessions() {
    let mut runtime = runtime();
    let visibility = json!(["run_input", "conversation", "tool_observation"]);
    let alpha = drive(
        &mut runtime,
        collaboration_doc("alpha-owned-body", visibility.clone(), true),
        "alpha-exec",
    );
    let beta = drive(
        &mut runtime,
        collaboration_doc("beta-owned-body", visibility, true),
        "beta-exec",
    );

    let alpha_input = task_input(&runtime, &alpha, "watch");
    let beta_input = task_input(&runtime, &beta, "watch");
    let alpha_worker = alpha.sessions().get("worker").expect("alpha worker");
    let beta_worker = beta.sessions().get("worker").expect("beta worker");
    let alpha_segments = parse_segments(&alpha_input, ContextSourceKind::RunInput, "fallback", "")
        .expect("alpha AFCTX1");
    let beta_segments = parse_segments(&beta_input, ContextSourceKind::RunInput, "fallback", "")
        .expect("beta AFCTX1");
    assert!(alpha_input.contains("alpha-owned-body"), "{alpha_input}");
    assert!(
        alpha_segments
            .iter()
            .any(|row| row.reference.starts_with(&format!("{alpha_worker}#"))),
        "{alpha_input}"
    );
    assert!(beta_input.contains("beta-owned-body"), "{beta_input}");
    assert!(
        beta_segments
            .iter()
            .any(|row| row.reference.starts_with(&format!("{beta_worker}#"))),
        "{beta_input}"
    );
    assert!(!beta_input.contains("alpha-owned-body"), "{beta_input}");
    assert!(
        beta_segments
            .iter()
            .all(|row| !row.reference.starts_with(&format!("{alpha_worker}#"))),
        "{beta_input}"
    );
    assert!(!alpha_input.contains("beta-owned-body"), "{alpha_input}");

    // Every message is projected independently with its real role and stable
    // session/sequence identity, including messages on the same agent instance.
    let worker_session = runtime.session(beta_worker).expect("beta worker session");
    for message in worker_session.conversation().messages() {
        let source = source_for_role(message.role);
        let reference = format!("{beta_worker}#{}", message.seq);
        assert!(
            beta_segments.iter().any(|row| {
                row.source == source
                    && row.reference == reference
                    && row.role == message.role.as_str()
                    && row.body == message.content
            }),
            "missing {source:?} {reference} with real role/body: {beta_input}"
        );
    }

    // The exact execution-owned session is both the run owner and the recorded
    // delegation target; an earlier open session on the same instance is never
    // selected as a substitute.
    for instance in [&alpha, &beta] {
        for attempt in instance.history() {
            let node = match attempt.task_id.as_str() {
                "work" => "worker",
                "watch" => "supervisor",
                other => panic!("unexpected task {other}"),
            };
            let expected = instance.sessions().get(node).expect("owned session");
            assert_eq!(&attempt.session_id, expected);
            let delegation = runtime
                .delegations()
                .iter()
                .find(|record| record.seq == attempt.delegation_seq)
                .expect("delegation record");
            assert_eq!(&delegation.target_session, expected);
            assert_eq!(delegation.target_run, attempt.run_id);
        }
    }
}

#[test]
fn unowned_old_session_is_not_a_context_or_submission_candidate() {
    let mut runtime = runtime();
    let worker = runtime
        .instance_by_name("worker-inst")
        .expect("worker instance")
        .instance_id
        .clone();
    let old_session = runtime
        .open_session(&worker, "unowned-old")
        .expect("old session");
    let old_run = runtime
        .submit_task(&old_session, "unowned-old-secret", Some("round16-old-run"))
        .expect("old task");
    runtime
        .run_task_to_terminal(&old_session, &old_run, 16)
        .expect("old terminal");

    let instance = drive(
        &mut runtime,
        collaboration_doc(
            "owned-current-body",
            json!(["run_input", "conversation", "tool_observation"]),
            false,
        ),
        "owned-exec",
    );
    let input = task_input(&runtime, &instance, "watch");
    assert!(input.contains("owned-current-body"), "{input}");
    assert!(!input.contains("unowned-old-secret"), "{input}");
    assert!(
        instance
            .history()
            .iter()
            .all(|attempt| attempt.session_id != old_session)
    );
    let event = submitted(&instance, "watch");
    let evidence = event.payload.to_string();
    assert!(!evidence.contains(&old_session), "{evidence}");
    assert!(!evidence.contains("unowned-old-secret"), "{evidence}");
}

#[test]
fn declared_visibility_requires_role_and_complete_coverage() {
    let mut missing_role = collaboration_doc("task", json!(["run_input"]), false);
    missing_role["agents"][1]
        .as_object_mut()
        .expect("agent object")
        .remove("role");
    let error = OrchestrationDocument::parse(&missing_role.to_string())
        .expect_err("missing role must fail closed");
    assert_eq!(error.code(), "context_visibility_missing");

    let mut missing_coverage = collaboration_doc("task", json!(["run_input"]), false);
    missing_coverage["context_visibility"]
        .as_object_mut()
        .expect("visibility object")
        .remove("worker");
    let error = OrchestrationDocument::parse(&missing_coverage.to_string())
        .expect_err("missing role coverage must fail closed");
    assert_eq!(error.code(), "context_visibility_missing");

    // The closed rule applies only when a context contract is declared.
    let mut legacy = collaboration_doc("legacy", json!(["run_input"]), false);
    legacy
        .as_object_mut()
        .expect("document object")
        .remove("context_visibility");
    for agent in legacy["agents"].as_array_mut().expect("agents") {
        agent.as_object_mut().expect("agent").remove("role");
    }
    OrchestrationDocument::parse(&legacy.to_string()).expect("legacy plain-text document");
}

#[test]
fn foreign_collaboration_step_reference_fails_closed() {
    let mut beta = collaboration_doc("beta", json!(["run_input"]), false);
    beta["steps"][1]["input"] = json!({"from": "alpha-only-work", "port": "result"});
    let error = OrchestrationDocument::parse(&beta.to_string())
        .expect_err("another collaboration's step is not a local input binding");
    assert_eq!(error.code(), "orchestration_unknown_reference");
}

#[test]
fn child_submitted_records_actual_source_identities_without_omitted_bodies() {
    let mut runtime = runtime();
    let instance = drive(
        &mut runtime,
        collaboration_doc("sensitive-omitted-body", json!(["run_input"]), false),
        "evidence-exec",
    );
    let event = submitted(&instance, "watch");
    let projection = &event.payload["context_projection"];
    let included = projection["included_sources"]
        .as_array()
        .expect("included sources")
        .iter()
        .map(|row| row.as_str().expect("source identity").to_owned())
        .collect::<Vec<_>>();
    let omitted = projection["omitted_sources"]
        .as_array()
        .expect("omitted sources")
        .iter()
        .map(|row| row.as_str().expect("source identity").to_owned())
        .collect::<BTreeSet<_>>();

    assert_eq!(included, vec!["run_input:watch".to_owned()]);
    assert!(!omitted.contains("run_input:watch"));
    assert!(!omitted.contains("tool_observation:watch"));
    let watch_input = task_input(&runtime, &instance, "watch");
    let watch_segments = parse_segments(&watch_input, ContextSourceKind::RunInput, "fallback", "")
        .expect("watch AFCTX1");
    assert!(
        watch_segments.iter().all(|row| {
            !(row.source == ContextSourceKind::ToolObservation && row.reference == "watch")
        }),
        "{watch_input}"
    );

    let worker_session = instance.sessions().get("worker").expect("worker session");
    let expected_omitted = runtime
        .session(worker_session)
        .expect("worker")
        .conversation()
        .messages()
        .iter()
        .map(|message| {
            format!(
                "{}:{worker_session}#{}",
                source_for_role(message.role).as_str(),
                message.seq
            )
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(omitted, expected_omitted);
    assert!(omitted.iter().all(|identity| identity.contains('#')));

    let evidence = event.payload.to_string();
    assert!(!evidence.contains("sensitive-omitted-body"), "{evidence}");
    let page = instance
        .observe_since(0, 128)
        .expect("event page")
        .to_json();
    let row = page["events"]
        .as_array()
        .expect("events")
        .iter()
        .find(|row| {
            row["kind"].as_str() == Some("child_submitted")
                && row["task_id"].as_str() == Some("watch")
        })
        .expect("submitted row");
    assert_eq!(row["derived"].as_bool(), Some(true));
    assert_eq!(row["journal_event"].as_bool(), Some(false));
}
