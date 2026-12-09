//! Round 16 composable interaction requests and explicit follow-up runs.
//! New focused target; no existing test target is swept.

use af_composition::user_harness::assemble_user_harness;
use af_composition::{
    AdapterRegistry, AgentDefinition, AgentRuntime, CompileWorld, InteractionDecision,
    InteractionInput, InteractionInputType, InteractionKind, InteractionManager,
    InteractionRequestState, WAITING_FOR_INPUT_STATUS, WorkflowDocument, parse_interaction_request,
    simulate_interaction,
};
use serde_json::json;

fn workflow(kind: &str, input_type: &str) -> WorkflowDocument {
    let harness = json!({
        "format": "agentflow.user-harness.experimental", "id": "round16-interaction", "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "ask", "kind": "context", "component": "interaction-request", "behavior": "interaction_request",
             "prefix": format!("kind={kind};input={input_type}"), "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["ask"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "ask", "to_port": "in"}]
    });
    let assembled = assemble_user_harness(&harness.to_string()).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow")
}

fn runtime(kind: &str, input_type: &str) -> (AgentRuntime, String) {
    let mut runtime =
        AgentRuntime::new(CompileWorld::load().expect("world"), AdapterRegistry::new());
    runtime
        .register_definition(
            AgentDefinition::new(
                "interaction-agent",
                "1.0.0",
                workflow(kind, input_type),
                "task",
                "answer",
                Vec::new(),
                Vec::new(),
            )
            .expect("definition"),
        )
        .expect("register");
    let instance = runtime
        .instantiate("interaction-agent", "1.0.0", "interactive")
        .expect("instance");
    (runtime, instance)
}

fn source_run(
    runtime: &mut AgentRuntime,
    session: &str,
    prompt: &str,
    run_id: &str,
) -> af_composition::RunReport {
    let run = runtime
        .submit_task(session, prompt, Some(run_id))
        .expect("submit");
    let progress = runtime
        .run_task_to_terminal(session, &run, 8)
        .expect("terminal");
    assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
    runtime.repository().report(&run).expect("report").clone()
}

fn ask_occurrence(report: &af_composition::RunReport) -> String {
    report
        .invocations
        .iter()
        .find(|call| call.node_id == "ask")
        .expect("ask")
        .occurrence
        .clone()
}

#[test]
fn rejection_wrong_identity_and_wrong_type_never_become_approval() {
    let (mut runtime, instance) = runtime("approval_request", "decision");
    let session = runtime
        .open_session(&instance, "approval")
        .expect("session");
    let other = runtime.open_session(&instance, "other").expect("other");
    let report = source_run(
        &mut runtime,
        &session,
        "Approve publication?",
        "interaction-source-reject",
    );
    let occurrence = ask_occurrence(&report);
    let mut manager = InteractionManager::default();
    assert_eq!(
        manager
            .register(&runtime, &other, &report, "ask", &occurrence)
            .expect_err("cross-session source")
            .code(),
        "interaction_session_rejected"
    );
    assert!(
        manager
            .register(&runtime, &session, &report, "ask", "op999:missing")
            .is_err()
    );
    let request = manager
        .register(&runtime, &session, &report, "ask", &occurrence)
        .expect("register");
    let id = request.interaction_id();
    assert_eq!(request.state, InteractionRequestState::Pending);
    assert_eq!(request.source_run.as_deref(), Some(report.run_id.as_str()));
    assert_eq!(
        request.source_occurrence.as_deref(),
        Some(occurrence.as_str())
    );
    assert_eq!(request.required_type, InteractionInputType::Decision);

    assert_eq!(
        manager
            .resolve(
                &runtime,
                &session,
                "wrong-request",
                InteractionInput::Decision(InteractionDecision::Approve)
            )
            .expect_err("wrong id")
            .code(),
        "interaction_request_unknown"
    );
    assert_eq!(
        manager
            .resolve(
                &runtime,
                &other,
                &id,
                InteractionInput::Decision(InteractionDecision::Approve)
            )
            .expect_err("wrong session")
            .code(),
        "interaction_session_rejected"
    );
    assert_eq!(
        manager
            .resolve(&runtime, &session, &id, InteractionInput::Bool(true))
            .expect_err("bool is not decision")
            .code(),
        "interaction_type_rejected"
    );
    let rejected = manager
        .resolve(
            &runtime,
            &session,
            &id,
            InteractionInput::Decision(InteractionDecision::Reject),
        )
        .expect("explicit reject");
    assert_eq!(rejected.approved, Some(false));
    assert_eq!(rejected.request.state, InteractionRequestState::Rejected);
    assert!(rejected.response_text.contains("reject"));
    assert!(!rejected.response_text.contains("approve"));
    assert!(
        manager
            .consume_followup(&mut runtime, &session, &id, 4, Some("rejected-followup"))
            .is_err()
    );
    assert!(
        runtime
            .session(&session)
            .expect("session")
            .tasks
            .contains_key("rejected-followup")
            == false
    );
    assert_eq!(
        manager
            .resolve(
                &runtime,
                &session,
                &id,
                InteractionInput::Decision(InteractionDecision::Approve)
            )
            .expect_err("rejected is closed")
            .code(),
        "interaction_request_closed"
    );
    assert_eq!(
        runtime
            .resume_waiting_task(&session, &report.run_id, "same run input", 8)
            .expect_err("terminal same-run resume")
            .code(),
        "agent_task_not_resumable"
    );
    assert_eq!(WAITING_FOR_INPUT_STATUS, "BLOCKED_USE_FOLLOWUP_RUN");
}

#[test]
fn approval_consumes_once_into_a_new_snapshot_bound_run() {
    let (mut runtime, instance) = runtime("approval_request", "decision");
    let session = runtime
        .open_session(&instance, "approval")
        .expect("session");
    let other = runtime.open_session(&instance, "other").expect("other");
    let report = source_run(
        &mut runtime,
        &session,
        "Approve followup?",
        "interaction-source-approve",
    );
    let occurrence = ask_occurrence(&report);
    let original_projection = report.live_projection_hex.clone();
    let mut manager = InteractionManager::default();
    let request = manager
        .register(&runtime, &session, &report, "ask", &occurrence)
        .expect("register");
    let id = request.interaction_id();
    let approved = manager
        .resolve(
            &runtime,
            &session,
            &id,
            InteractionInput::Decision(InteractionDecision::Approve),
        )
        .expect("approve");
    assert_eq!(approved.approved, Some(true));
    assert!(approved.response_text.starts_with("AFINTRESP1\n"));

    let before = runtime.session(&session).expect("session").task_order.len();
    assert!(
        manager
            .consume_followup(&mut runtime, &other, &id, 4, Some("foreign-followup"))
            .is_err()
    );
    assert_eq!(
        runtime.session(&session).expect("session").task_order.len(),
        before
    );
    let (new_run, snapshot) = manager
        .consume_followup(&mut runtime, &session, &id, 4, Some("approved-followup"))
        .expect("new followup run");
    assert_eq!(new_run, "approved-followup");
    assert_ne!(new_run, report.run_id);
    assert_eq!(snapshot.prior_run_id, report.run_id);
    assert_eq!(snapshot.user_input, approved.response_text);
    assert!(snapshot.bound_input.contains("AFINTRESP1"));
    assert!(!snapshot.snapshot_digest.is_empty());
    assert_eq!(
        manager.request(&id).expect("request").state,
        InteractionRequestState::Consumed
    );
    assert_eq!(
        manager
            .request(&id)
            .expect("request")
            .followup_run
            .as_deref(),
        Some(new_run.as_str())
    );
    assert_eq!(
        runtime.session(&session).expect("session").task_order.len(),
        before + 1
    );
    assert_eq!(
        manager
            .consume_followup(&mut runtime, &session, &id, 4, Some("duplicate-followup"))
            .expect_err("duplicate consume")
            .code(),
        "interaction_request_closed"
    );
    assert!(
        !runtime
            .session(&session)
            .expect("session")
            .tasks
            .contains_key("duplicate-followup")
    );
    let registered_again = manager
        .register(&runtime, &session, &report, "ask", &occurrence)
        .expect("idempotent register");
    assert_eq!(registered_again.state, InteractionRequestState::Consumed);

    runtime
        .run_task_to_terminal(&session, &new_run, 8)
        .expect("followup terminal");
    let followup_report = runtime
        .repository()
        .report(&new_run)
        .expect("followup report");
    let input = followup_report
        .invocations
        .iter()
        .find(|call| call.node_id == "ask")
        .expect("ask")
        .inputs
        .get("in")
        .expect("input");
    assert!(input.contains("AFINTRESP1"), "{input}");
    assert!(input.contains("approve"), "{input}");
    let old = runtime
        .repository()
        .report(&report.run_id)
        .expect("old report");
    assert_eq!(old.live_projection_hex, original_projection);
    assert_eq!(old.live_projection_hex, old.replay_projection_hex);
}

#[test]
fn typed_input_cancellation_and_closed_session_block_continuation() {
    let (mut runtime, instance) = runtime("user_input", "bool");
    let session = runtime.open_session(&instance, "typed").expect("session");
    let report = source_run(
        &mut runtime,
        &session,
        "Continue typed?",
        "interaction-typed",
    );
    let occurrence = ask_occurrence(&report);
    let mut manager = InteractionManager::default();
    let request = manager
        .register(&runtime, &session, &report, "ask", &occurrence)
        .expect("register");
    let id = request.interaction_id();
    assert_eq!(
        manager
            .resolve(
                &runtime,
                &session,
                &id,
                InteractionInput::String("true".to_owned())
            )
            .expect_err("no text bool coercion")
            .code(),
        "interaction_type_rejected"
    );
    manager
        .resolve(&runtime, &session, &id, InteractionInput::Bool(true))
        .expect("typed bool");
    let cancelled = manager.cancel(&session, &id).expect("cancel accepted");
    assert_eq!(cancelled.state, InteractionRequestState::Cancelled);
    assert!(
        manager
            .consume_followup(&mut runtime, &session, &id, 4, Some("cancelled-followup"))
            .is_err()
    );
    assert!(
        !runtime
            .session(&session)
            .expect("session")
            .tasks
            .contains_key("cancelled-followup")
    );

    let second = source_run(
        &mut runtime,
        &session,
        "Close later?",
        "interaction-close-session",
    );
    let second_occurrence = ask_occurrence(&second);
    let second_request = manager
        .register(&runtime, &session, &second, "ask", &second_occurrence)
        .expect("second");
    let second_id = second_request.interaction_id();
    manager
        .resolve(
            &runtime,
            &session,
            &second_id,
            InteractionInput::Bool(false),
        )
        .expect("accept bool");
    runtime.close_session(&session).expect("close");
    assert_eq!(
        manager
            .consume_followup(
                &mut runtime,
                &session,
                &second_id,
                4,
                Some("closed-followup")
            )
            .expect_err("closed session")
            .code(),
        "interaction_session_rejected"
    );
}

#[test]
fn request_encoding_is_pending_only_and_vocabulary_stays_closed() {
    let emitted =
        simulate_interaction("kind=request_clarification;input=string", "What source?\n✓")
            .expect("clarification");
    let parsed = parse_interaction_request(&emitted).expect("parse");
    assert_eq!(parsed.kind, InteractionKind::RequestClarification);
    assert_eq!(parsed.state, InteractionRequestState::Pending);
    let accepted = emitted.replace("state\":\"pending", "state\":\"accepted");
    assert!(parse_interaction_request(&accepted).is_err());
    assert!(simulate_interaction("kind=approval_request;input=string", "Approve?").is_err());
    assert!(simulate_interaction("kind=followup;input=string", "Followup").is_err());
    assert!(simulate_interaction("kind=final_output;input=string", "Final").is_err());
    assert!(
        simulate_interaction("kind=approval_request;input=decision;unknown=x", "Approve?").is_err()
    );
    for token in [
        "user_input",
        "request_clarification",
        "approval_request",
        "human_decision",
        "followup",
        "final_output",
    ] {
        assert_eq!(InteractionKind::parse(token).expect("kind").as_str(), token);
    }
}
