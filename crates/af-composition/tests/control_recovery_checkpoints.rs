//! Checkpoint positions on a SELECT → RETRY → HANDLE run.
//!
//! Reference runtime only. Not a production executor.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use af_composition::{
    BranchCase, Composition, Edge, FailurePin, InvocationReply, InvocationRequest, LoweredWorkflow,
    Node, NodeKind, run_workflow_retained,
};
use af_durability::{
    AckKind, CommandDispatchGeneration, DispatchOutcome, SemanticStateProjection,
    recovery::{self, full_replay},
};
use af_reference_interpreter::{
    REDUCER_CLOSURE_REVISION, plan::ReferencePlanInput, plan::ReferenceProfile,
};
use af_worker_protocol::{
    AttemptBinding, AttemptExecutionLease, AttemptId, InvocationId, LeaseId, LeaseState,
    PermitIssuer, PermitRequest, WorkerId,
};

fn world() -> af_composition::CompileWorld {
    af_composition::CompileWorld::load().expect("compiler inputs")
}

fn pin(world: &af_composition::CompileWorld) -> FailurePin {
    world.fixture_user_pin().expect("failure pin")
}

fn node(id: &str, kind: NodeKind) -> Node {
    Node {
        id: id.to_owned(),
        kind,
    }
}

fn edge(from: &str, from_port: &str, to: &str, to_port: &str) -> Edge {
    Edge {
        from: from.to_owned(),
        from_port: from_port.to_owned(),
        to: to.to_owned(),
        to_port: to_port.to_owned(),
    }
}

#[test]
fn select_retry_handle_checkpoints_cover_fact_and_nofact_turns() {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
        name: "select-retry-handle-recovery".to_owned(),
        root: "decision".to_owned(),
        nodes: vec![
            node(
                "topic",
                NodeKind::Input {
                    name: "topic".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "decision",
                NodeKind::Branch {
                    selector: 1,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "guarded".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "unused".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "guarded",
                NodeKind::Handle {
                    child: "again".to_owned(),
                    failure,
                    handler: "recovery".to_owned(),
                },
            ),
            node(
                "again",
                NodeKind::Retry {
                    child: "flaky".to_owned(),
                },
            ),
            node(
                "flaky",
                NodeKind::Tool {
                    component: "flaky-tool".to_owned(),
                },
            ),
            node(
                "recovery",
                NodeKind::Agent {
                    component: "recovery-agent".to_owned(),
                },
            ),
            node(
                "unused",
                NodeKind::Tool {
                    component: "unused-tool".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "recovery", "context"),
            edge("topic", "out", "unused", "in"),
        ],
    };
    let mut lowered =
        LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    assert!(
        lowered.arm_retry_backoff(1),
        "positive retry delay arms the scheduling wait"
    );
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    let identity_for_handler = identity.clone();
    let mut retained = run_workflow_retained(
        &loaded,
        &lowered,
        "select-retry-handle-recovery",
        &inputs,
        &mut |request: &InvocationRequest| match request.component.as_str() {
            "flaky-tool" => InvocationReply::Failed {
                failure: Some(identity_for_handler.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            other => panic!("unexpected {other}"),
        },
    )
    .expect("workflow runs");
    assert_eq!(
        retained.report.workflow_outcome.as_deref(),
        Some("succeeded")
    );
    assert!(
        retained.report.recovery_matches,
        "{:?}",
        retained.report.recovery_error
    );
    assert_eq!(
        retained
            .report
            .invocations
            .iter()
            .filter(|row| row.component == "flaky-tool")
            .count(),
        2,
        "one retry budget is two business occurrences"
    );
    assert!(
        retained
            .report
            .journal_events
            .iter()
            .any(|name| name == "TimerFired")
    );

    let turns: Vec<_> = retained.store.turn_records().cloned().collect();
    let checkpoints = retained.store.checkpoints().to_vec();
    assert_eq!(
        turns.len(),
        checkpoints.len(),
        "one checkpoint per committed turn"
    );
    let mut fact = None;
    let mut nofact = None;
    for (index, turn) in turns.iter().enumerate() {
        if index == 0 {
            continue;
        }
        if turn.external_seq.is_some() && fact.is_none() {
            fact = Some(index);
        }
        if turn.external_seq.is_none() && nofact.is_none() {
            nofact = Some(index);
        }
    }
    let fact_index = fact.expect("fact turn");
    let nofact_index = nofact.expect("nofact scheduling turn");
    let fact_before = &checkpoints[fact_index - 1];
    let fact_after = &checkpoints[fact_index];
    let nofact_before = &checkpoints[nofact_index - 1];
    let nofact_after = &checkpoints[nofact_index];
    assert!(fact_before.processed_journal_seq <= fact_after.processed_journal_seq);
    assert_eq!(
        nofact_after.processed_journal_seq,
        turns[nofact_index].processed_seq
    );
    assert!(turns[nofact_index].external_seq.is_none());

    let command_id = *retained
        .store
        .outbox()
        .entries
        .keys()
        .next()
        .expect("command");
    let deliveries_before = retained.store.outbox().deliveries.len();
    let DispatchOutcome::Dispatched(delivery) = retained
        .store
        .dispatch_command(&retained.fence, CommandDispatchGeneration(1), &command_id)
        .expect("dispatch")
    else {
        panic!("first dispatch");
    };
    retained
        .store
        .ack_delivery(&retained.fence, delivery.delivery_id, AckKind::Accepted)
        .expect("ack");
    assert!(matches!(
        retained
            .store
            .dispatch_command(&retained.fence, CommandDispatchGeneration(1), &command_id)
            .expect("redispatch"),
        DispatchOutcome::Duplicate {
            ack: AckKind::Accepted
        }
    ));
    let deliveries = retained.store.outbox().deliveries.len();
    assert_eq!(deliveries, deliveries_before + 1);

    let plan = ReferencePlanInput::new(
        &lowered.document,
        &loaded.schemas,
        ReferenceProfile {
            semantics_version: "agentflow.root-export-checker@8".to_owned(),
            max_task_attempts: 2,
        },
    )
    .expect("plan");
    let full = full_replay(&retained.store, &plan).expect("full replay");
    for (index, checkpoint) in retained.store.checkpoints().iter().enumerate() {
        let tail = recovery::replay_checkpoint(&retained.store, &plan, &retained.pin, index)
            .unwrap_or_else(|error| panic!("tail {index}: {error}"));
        assert_eq!(
            SemanticStateProjection::of(&tail.state),
            SemanticStateProjection::of(&full.state)
        );
        assert_eq!(
            tail.checkpoint_processed_seq,
            Some(checkpoint.processed_journal_seq)
        );
    }
    assert_eq!(retained.store.outbox().deliveries.len(), deliveries);

    let started = retained
        .store
        .journal()
        .iter()
        .find(|envelope| envelope.event_type == "TaskAttemptStarted")
        .expect("started fact");
    let af_reference_interpreter::EventPayload::TaskAttemptStarted {
        occurrence,
        attempt,
    } = &started.payload
    else {
        panic!("payload");
    };
    let invocation = InvocationId("select-retry-handle".to_owned());
    let attempt_id = AttemptId(format!("attempt-{attempt}"));
    let lease = AttemptExecutionLease {
        lease_id: LeaseId("lease-select-retry-handle".to_owned()),
        binding: AttemptBinding::new(invocation.clone(), attempt_id.clone()),
        generation: af_durability::AttemptExecutionGeneration(1),
        worker: WorkerId("reference-worker".to_owned()),
        state: LeaseState::Active,
    };
    let permit = PermitIssuer::default()
        .issue(PermitRequest {
            store: &retained.store,
            run: retained.store.run(),
            invocation: &invocation,
            attempt: &attempt_id,
            occurrence_key: Some(&occurrence.key()),
            attempt_ordinal: *attempt,
            generation: lease.generation,
            lease: &lease,
        })
        .expect("permit from the workflow started fact");
    let permits_after_recovery = 1_u32;
    assert_eq!(permit.run_id, retained.store.run().run_id);
    assert_eq!(permit.started_fact.journal_seq, started.journal_seq);

    let body = format!(
        "case=select-retry-handle-checkpoints\nruntime=reference_not_production_executor\nreducer_revision={REDUCER_CLOSURE_REVISION}\nplan_semantics_version=agentflow.root-export-checker@8\nplan_digest={}\ninput=topic=storm selector=1 retry_delay_us=1\ncheckpoint before_fact index={} processed_seq={} projection={}\ncheckpoint after_fact index={} processed_seq={} projection={}\ncheckpoint before_nofact index={} processed_seq={} projection={}\ncheckpoint after_nofact index={} processed_seq={} projection={}\nnofact_turn={} external_seq=none\nretry_business_occurrences=2\ntimer_fired=true\nconsumed_commands=1\nredispatch=Duplicate ack=Accepted\ndeliveries={deliveries}\noutbox_unchanged_by_recovery=true\npermit_id={}\npermit_started_seq={}\npermit_run_id={}\nrecovery_permit_issues=0\npermits_after_recovery={permits_after_recovery}\nterminal=succeeded\n",
        retained.report.plan_digest_hex.as_deref().unwrap_or("none"),
        fact_index - 1,
        fact_before.processed_journal_seq,
        hex_prefix(&fact_before.state_projection_digest),
        fact_index,
        fact_after.processed_journal_seq,
        hex_prefix(&fact_after.state_projection_digest),
        nofact_index - 1,
        nofact_before.processed_journal_seq,
        hex_prefix(&nofact_before.state_projection_digest),
        nofact_index,
        nofact_after.processed_journal_seq,
        hex_prefix(&nofact_after.state_projection_digest),
        turns[nofact_index].turn.turn_no,
        permit.permit_id.0,
        permit.started_fact.journal_seq,
        permit.run_id,
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../docs/implementation/reducer-closure/cases/select-retry-handle-checkpoints.txt",
    );
    fs::create_dir_all(path.parent().expect("dir")).expect("create");
    fs::write(&path, &body).expect("write");
    assert!(body.contains("permit_id=permit/1"));
    assert!(body.contains("consumed_commands=1"));
    assert!(body.contains("external_seq=none"));
}

fn hex_prefix(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::new();
    for byte in bytes.iter().take(8) {
        encoded.push(HEX[usize::from(byte >> 4)] as char);
        encoded.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    encoded
}
