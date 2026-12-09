//! Round20 completion authority closure: every public completion entry obeys
//! its source contract. The legacy completion stays in the explicitly
//! restricted Manual recovery scope; Test injection is accepted only by an
//! explicit Test queue with a declared source; an Automatic transport refuses
//! every public owner source. A run-bound token correlates, it never
//! authorizes. New dedicated target: it may run as a whole; no legacy target
//! is included.

use std::sync::{Arc, Mutex};

use af_composition::adapter::DeferredEffectQueue;
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, EffectExecutionMode,
    OwnerCompletion, OwnerCompletionSource, WorkflowDocument, example_adapter_registry,
};
use serde_json::json;

fn model_tool_graph() -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round20-authority",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model",
             "prefix": "search", "version": "1.0.0", "implementation": "react-model"},
            {"id": "main", "kind": "sequence", "children": ["m1"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}],
        "budgets": {"model_calls": 8, "tool_calls": 8, "invocations": 16, "advance_turns": 128}
    })
    .to_string()
}

fn assemble(text: &str) -> WorkflowDocument {
    let assembled = af_composition::user_harness::assemble_user_harness(text).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow")
}

fn runtime_in_mode(
    mode: EffectExecutionMode,
) -> (AgentRuntime, String, Arc<Mutex<DeferredEffectQueue>>) {
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(mode)));
    let workflow = assemble(&model_tool_graph());
    let mut agent = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        example_adapter_registry().expect("registry"),
    )
    .with_deferred_effects(Arc::clone(&queue), None);
    let definition = AgentDefinition::new(
        "round20-authority-worker",
        "1.0.0",
        workflow,
        "task",
        "answer",
        vec![AgentAdapterBinding {
            component: "model-a".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["round20".to_owned()],
    )
    .expect("definition");
    agent.register_definition(definition).expect("register");
    let instance = agent
        .instantiate("round20-authority-worker", "1.0.0", "primary")
        .expect("instance");
    let session = agent.open_session(&instance, "conv").expect("session");
    (agent, session, queue)
}

fn pending_of(agent: &AgentRuntime, run: &str) -> af_composition::PendingEffectView {
    let pending = agent.pending_effects_for_run(run).expect("pending");
    assert_eq!(pending.len(), 1, "exactly one pending effect: {pending:?}");
    pending[0].clone()
}

fn advance_until_pending(agent: &mut AgentRuntime, session: &str, run: &str) {
    for _ in 0..24 {
        if agent
            .pending_effects_for_run(run)
            .is_ok_and(|rows| !rows.is_empty())
        {
            let _ = pending_of(agent, run);
            return;
        }
        let progress = agent.advance_task(session, run, 1).expect("advance");
        assert!(
            progress.terminal.is_none(),
            "unexpected terminal: {progress:?}"
        );
    }
    panic!("no pending effect within 24 bounded advances");
}

#[test]
fn legacy_completion_is_restricted_to_the_manual_scope_and_checked_entries_rule_elsewhere() {
    // Manual queue: the legacy entry stays legal as explicit Manual recovery.
    {
        let (mut agent, session, _queue) = runtime_in_mode(EffectExecutionMode::Manual);
        agent
            .submit_task(&session, "research tides", Some("manual-run"))
            .expect("submit");
        advance_until_pending(&mut agent, &session, "manual-run");
        let pending = pending_of(&agent, "manual-run");
        let receipt = agent
            .deliver_effect_for_run(
                "manual-run",
                &pending.invocation_id,
                Some("manual output".to_owned()),
                None,
            )
            .expect("legacy delivery in the Manual scope");
        assert!(matches!(receipt, af_composition::CompletionReceipt::Queued));
        agent
            .advance_task(&session, "manual-run", 8)
            .expect("consume manual recovery");
        assert_eq!(
            agent
                .repository()
                .report("manual-run")
                .expect("report")
                .workflow_outcome
                .as_deref(),
            Some("succeeded")
        );
    }

    // Test queue: the legacy entry is refused — a Test transport must declare
    // its source explicitly through the checked contract.
    {
        let (mut agent, session, _queue) = runtime_in_mode(EffectExecutionMode::Test);
        agent
            .submit_task(&session, "research tides", Some("test-run"))
            .expect("submit");
        advance_until_pending(&mut agent, &session, "test-run");
        let pending = pending_of(&agent, "test-run");
        let error = agent.deliver_effect_for_run(
            "test-run",
            &pending.invocation_id,
            Some("undeclared".to_owned()),
            None,
        );
        let error = error.expect_err("legacy delivery is refused in the Test scope");
        assert_eq!(error.code(), "completion_source_rejected");

        // The explicit checked Test entry with the full identity is accepted.
        let receipt = agent
            .deliver_checked_effect_for_run(
                "test-run",
                &pending.invocation_id,
                &pending.request_digest,
                &pending.completion_token,
                OwnerCompletion::test(Some("declared injection".to_owned()), None),
            )
            .expect("checked test injection");
        assert!(matches!(receipt, af_composition::CompletionReceipt::Queued));
        agent
            .advance_task(&session, "test-run", 8)
            .expect("consume declared injection");
        let report = agent.repository().report("test-run").expect("report");
        assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
        assert!(
            report
                .effect_deliveries
                .iter()
                .any(|row| row.source == "deterministic_test" && row.disposition == "queued"),
            "the injection is visibly labelled as a test source"
        );
        assert!(
            agent
                .adapter_calls_for_run("test-run")
                .iter()
                .all(|call| call.outcome != "observation"),
            "an injected completion never pretends to be a real adapter execution"
        );
    }

    // Automatic queue: every public owner source is refused.
    {
        let (mut agent, session, _queue) = runtime_in_mode(EffectExecutionMode::Automatic);
        agent
            .submit_task(&session, "research tides", Some("auto-run"))
            .expect("submit");
        advance_until_pending(&mut agent, &session, "auto-run");
        let pending = pending_of(&agent, "auto-run");
        for source in ["manual_recovery", "deterministic_test"] {
            let error = agent.deliver_checked_effect_for_run(
                "auto-run",
                &pending.invocation_id,
                &pending.request_digest,
                &pending.completion_token,
                OwnerCompletion {
                    output: Some("injected".to_owned()),
                    failure: None,
                    source: if source == "manual_recovery" {
                        OwnerCompletionSource::ManualRecovery
                    } else {
                        OwnerCompletionSource::DeterministicTest
                    },
                },
            );
            let receipt = error.expect("the checked entry answers, it does not error");
            match receipt {
                af_composition::CompletionReceipt::Refused { disposition } => {
                    assert_eq!(disposition, "wrong_completion_source");
                }
                af_composition::CompletionReceipt::Queued => {
                    panic!("an Automatic transport must refuse {source}");
                }
            }
        }
    }
}

#[test]
fn checked_contract_rejects_wrong_identity_and_late_and_conflicting_deliveries() {
    let (mut agent, session, _queue) = runtime_in_mode(EffectExecutionMode::Manual);
    agent
        .submit_task(&session, "research tides", Some("checked-run"))
        .expect("submit");
    advance_until_pending(&mut agent, &session, "checked-run");
    let pending = pending_of(&agent, "checked-run");

    // Wrong request digest: refused as evidence.
    let receipt = agent
        .deliver_checked_effect_for_run(
            "checked-run",
            &pending.invocation_id,
            "wrong-digest",
            &pending.completion_token,
            OwnerCompletion::manual(Some("x".to_owned()), None),
        )
        .expect("answered");
    assert!(matches!(
        receipt,
        af_composition::CompletionReceipt::Refused {
            disposition: "request_digest_mismatch"
        }
    ));

    // Wrong token: refused as evidence. The token correlates the run-bound
    // dispatch; guessing one for another run never authorizes anything.
    let receipt = agent
        .deliver_checked_effect_for_run(
            "checked-run",
            &pending.invocation_id,
            &pending.request_digest,
            "forged-token",
            OwnerCompletion::manual(Some("x".to_owned()), None),
        )
        .expect("answered");
    assert!(matches!(
        receipt,
        af_composition::CompletionReceipt::Refused {
            disposition: "completion_token_mismatch"
        }
    ));

    // A second run cannot complete this run's invocation: the derived
    // identity of the foreign run does not match this run's dispatch.
    agent
        .submit_task(&session, "other task", Some("other-run"))
        .expect("submit other");
    advance_until_pending(&mut agent, &session, "other-run");
    let receipt = agent
        .deliver_checked_effect_for_run(
            "other-run",
            &pending.invocation_id,
            &pending.request_digest,
            &pending.completion_token,
            OwnerCompletion::manual(Some("cross".to_owned()), None),
        )
        .expect("answered");
    assert!(matches!(
        receipt,
        af_composition::CompletionReceipt::Refused {
            disposition: "unknown_invocation" | "completion_token_mismatch"
        }
    ));

    // The lawful completion queues; a different second submission is a
    // conflict, an identical one a duplicate.
    let receipt = agent
        .deliver_checked_effect_for_run(
            "checked-run",
            &pending.invocation_id,
            &pending.request_digest,
            &pending.completion_token,
            OwnerCompletion::manual(Some("lawful".to_owned()), None),
        )
        .expect("lawful completion");
    assert!(matches!(receipt, af_composition::CompletionReceipt::Queued));
    let receipt = agent
        .deliver_checked_effect_for_run(
            "checked-run",
            &pending.invocation_id,
            &pending.request_digest,
            &pending.completion_token,
            OwnerCompletion::manual(Some("different".to_owned()), None),
        )
        .expect("answered");
    assert!(matches!(
        receipt,
        af_composition::CompletionReceipt::Refused {
            disposition: "conflicting_completion"
        }
    ));
    let receipt = agent
        .deliver_checked_effect_for_run(
            "checked-run",
            &pending.invocation_id,
            &pending.request_digest,
            &pending.completion_token,
            OwnerCompletion::manual(Some("lawful".to_owned()), None),
        )
        .expect("answered");
    assert!(matches!(
        receipt,
        af_composition::CompletionReceipt::Refused {
            disposition: "duplicate_inbox"
        }
    ));

    // The delivery log keeps every refusal as evidence with the original
    // payload digests; the run consumes exactly the lawful completion.
    agent
        .advance_task(&session, "checked-run", 8)
        .expect("consume");
    assert_eq!(
        agent
            .repository()
            .report("checked-run")
            .expect("report")
            .workflow_outcome
            .as_deref(),
        Some("succeeded")
    );
    let log = agent
        .effect_delivery_log_for_run("checked-run")
        .expect("log");
    assert!(log.iter().any(|row| row.disposition == "queued"));
    assert!(
        log.iter()
            .any(|row| row.disposition == "request_digest_mismatch")
    );
    assert!(
        log.iter()
            .any(|row| row.disposition == "completion_token_mismatch")
    );

    // A delivery naming a completed invocation after its terminal is refused.
    let late = agent.deliver_effect_for_run(
        "checked-run",
        &pending.invocation_id,
        Some("late".to_owned()),
        None,
    );
    assert!(late.is_err(), "a terminal run accepts no completion");
}
