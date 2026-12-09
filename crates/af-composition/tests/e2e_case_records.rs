//! Persisted evidence for the six reference-runtime end-to-end cases.
//!
//! These records are not a production executor claim and not a wire ABI.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use af_composition::{
    BranchCase, Composition, Edge, FailurePin, InvocationReply, InvocationRequest, LoweredWorkflow,
    Node, NodeKind, RunReport, run_workflow,
};
use af_reference_interpreter::REDUCER_CLOSURE_REVISION;

fn world() -> af_composition::CompileWorld {
    af_composition::CompileWorld::load().expect("frozen compiler inputs load")
}

fn pin(world: &af_composition::CompileWorld) -> FailurePin {
    world.fixture_user_pin().expect("fixture user pin")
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

fn case_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/reducer-closure/cases")
        .join(format!("{name}.txt"))
}

fn record(name: &str, input: &str, report: &RunReport) {
    let calls = report
        .invocations
        .iter()
        .map(|call| format!("{}:{}:a{}", call.component, call.outcome, call.attempt))
        .collect::<Vec<_>>()
        .join(",");
    let outputs = report
        .outputs
        .iter()
        .map(|output| format!("{}={}", output.node_id, output.value))
        .collect::<Vec<_>>()
        .join(",");
    let body = format!(
        "case={name}\nruntime=reference_not_production_executor\ninput={input}\nplan_digest={}\nplan_semantics_version=agentflow.root-export-checker@8\nreducer_revision={REDUCER_CLOSURE_REVISION}\nversion_note=plan semantics version is not the reducer revision\njournal={}\noccurrences={}\nhandler_calls={}\ncalls={}\nterminal={}\noutputs={}\nrecovery_matches={}\nrecovery_error={}\nlive_projection={}\nreplay_projection={}\ntail_projection={}\ntail_verified={}\ntail_checkpoints_checked={}\ntail_checkpoints_matched={}\ntail_scope={}\n",
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.journal_events.join(","),
        report.instances.len(),
        report.invocations.len(),
        if calls.is_empty() { "none" } else { &calls },
        report.workflow_outcome.as_deref().unwrap_or("none"),
        if outputs.is_empty() { "none" } else { &outputs },
        report.recovery_matches,
        report.recovery_error.as_deref().unwrap_or("none"),
        report.live_projection_hex,
        report.replay_projection_hex,
        report.tail_projection_hex,
        report.tail_replay_verified,
        report.tail_checkpoints_checked,
        report.tail_checkpoints_matched,
        report.tail_scope,
    );
    let path = case_path(name);
    fs::create_dir_all(path.parent().expect("case dir")).expect("create case dir");
    fs::write(&path, &body).expect("write case");
    let reread = fs::read_to_string(&path).expect("reread case");
    for required in [
        "input=",
        "plan_digest=",
        "reducer_revision=reference-reducer-closure@2",
        "journal=",
        "occurrences=",
        "handler_calls=",
        "terminal=",
        "outputs=",
        "live_projection=",
        "replay_projection=",
        "tail_projection=",
    ] {
        assert!(reread.contains(required), "{name} missing {required}");
    }
}

fn run(
    composition: &Composition,
    inputs: &BTreeMap<String, String>,
    handler: impl FnMut(&InvocationRequest) -> InvocationReply,
) -> RunReport {
    let loaded = world();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut handler = handler;
    run_workflow(&loaded, &lowered, &composition.name, inputs, &mut handler).expect("case runs")
}

#[test]
fn six_reference_cases_are_persisted_with_plan_journal_and_recovery() {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);

    let research = Composition {
        name: "research-tool-writer".to_owned(),
        root: "flow".to_owned(),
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
                "flow",
                NodeKind::Sequence {
                    children: vec![
                        "research".to_owned(),
                        "lookup".to_owned(),
                        "writer".to_owned(),
                    ],
                },
            ),
            node(
                "research",
                NodeKind::Agent {
                    component: "research-agent".to_owned(),
                },
            ),
            node(
                "lookup",
                NodeKind::Tool {
                    component: "source-lookup".to_owned(),
                },
            ),
            node(
                "writer",
                NodeKind::Agent {
                    component: "writer-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "research", "in"),
            edge("research", "out", "lookup", "in"),
            edge("lookup", "out", "writer", "in"),
            edge("research", "out", "writer", "context"),
        ],
    };
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    let report = run(&research, &inputs, |request| InvocationReply::Succeeded {
        output: format!("{}:{}", request.component, request.inputs["in"]),
    });
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
    record("research-tool-writer", "topic=storm", &report);

    let select = Composition {
        name: "select-branches".to_owned(),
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
                            child: "primary".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "other".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "primary",
                NodeKind::Tool {
                    component: "primary-tool".to_owned(),
                },
            ),
            node(
                "other",
                NodeKind::Tool {
                    component: "other-tool".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "primary", "in"),
            edge("topic", "out", "other", "in"),
        ],
    };
    let success = run(&select, &inputs, |_| InvocationReply::Succeeded {
        output: "done:storm".to_owned(),
    });
    assert_eq!(success.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(success.invocations.len(), 1);
    record("select-success", "topic=storm selector=1", &success);
    let failed = run(&select, &inputs, |_| InvocationReply::Failed {
        failure: None,
    });
    assert_eq!(failed.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(failed.invocations.len(), 1);
    record(
        "select-failure",
        "topic=storm selector=1 failure=none",
        &failed,
    );

    let retry_handle = Composition {
        name: "retry-handle".to_owned(),
        root: "guarded".to_owned(),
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
                "guarded",
                NodeKind::Handle {
                    child: "again".to_owned(),
                    failure: failure.clone(),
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
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let identity_for_retry = identity.clone();
    let recovered = run(&retry_handle, &inputs, move |request| {
        match request.component.as_str() {
            "flaky-tool" => InvocationReply::Failed {
                failure: Some(identity_for_retry.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            other => panic!("unexpected {other}"),
        }
    });
    assert_eq!(
        recovered
            .invocations
            .iter()
            .filter(|call| call.component == "flaky-tool")
            .count(),
        2
    );
    assert_eq!(
        recovered
            .invocations
            .iter()
            .filter(|call| call.component == "recovery-agent")
            .count(),
        1
    );
    assert_eq!(recovered.workflow_outcome.as_deref(), Some("succeeded"));
    record(
        "retry-exhaustion-handle",
        "topic=storm budget=2",
        &recovered,
    );

    let foreach = Composition {
        name: "foreach-retry-handle".to_owned(),
        root: "scan".to_owned(),
        nodes: vec![
            node(
                "scan",
                NodeKind::Loop {
                    items: vec!["alpha".to_owned(), "beta".to_owned()],
                    body: "guarded".to_owned(),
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
                    child: "echo".to_owned(),
                },
            ),
            node(
                "echo",
                NodeKind::Tool {
                    component: "echo-tool".to_owned(),
                },
            ),
            node(
                "recovery",
                NodeKind::Agent {
                    component: "recovery-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("scan", "item", "echo", "in"),
            edge("scan", "item", "recovery", "in"),
            edge("scan", "item", "recovery", "context"),
        ],
    };
    let identity_for_loop = identity.clone();
    let looped = run(&foreach, &BTreeMap::new(), move |request| {
        match request.component.as_str() {
            "echo-tool" => InvocationReply::Failed {
                failure: Some(identity_for_loop.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            other => panic!("unexpected {other}"),
        }
    });
    assert_eq!(looped.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        looped.tail_replay_verified,
        "{:?}",
        looped.tail_replay_error
    );
    record("foreach-retry-handle", "items=alpha,beta", &looped);

    let joined = Composition {
        name: "foreach-parallel".to_owned(),
        root: "flow".to_owned(),
        nodes: vec![
            node(
                "flow",
                NodeKind::Sequence {
                    children: vec!["scan".to_owned(), "join".to_owned()],
                },
            ),
            node(
                "scan",
                NodeKind::Loop {
                    items: vec!["alpha".to_owned(), "beta".to_owned()],
                    body: "echo".to_owned(),
                },
            ),
            node(
                "echo",
                NodeKind::Tool {
                    component: "echo-tool".to_owned(),
                },
            ),
            node(
                "join",
                NodeKind::Parallel {
                    branches: vec!["left".to_owned(), "right".to_owned()],
                },
            ),
            node(
                "seed",
                NodeKind::Input {
                    name: "seed".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "left",
                NodeKind::Tool {
                    component: "left-tool".to_owned(),
                },
            ),
            node(
                "right",
                NodeKind::Agent {
                    component: "right-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("scan", "item", "echo", "in"),
            edge("seed", "out", "left", "in"),
            edge("seed", "out", "right", "in"),
        ],
    };
    let mut seed = BTreeMap::new();
    seed.insert("seed".to_owned(), "shared".to_owned());
    let parallel = run(&joined, &seed, |request| InvocationReply::Succeeded {
        output: format!("{}:{}", request.component, request.inputs["in"]),
    });
    assert_eq!(parallel.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(parallel.recovery_matches, "{:?}", parallel.recovery_error);
    record(
        "foreach-parallel",
        "items=alpha,beta seed=shared value_join=blocked",
        &parallel,
    );

    let nested = Composition {
        name: "nested-select-retry-handle".to_owned(),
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
                    failure: pin(&loaded),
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
    let nested_report = run(&nested, &inputs, move |request| {
        match request.component.as_str() {
            "flaky-tool" => InvocationReply::Failed {
                failure: Some(identity.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            other => panic!("unexpected {other}"),
        }
    });
    assert_eq!(nested_report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        nested_report.recovery_matches,
        "{:?}",
        nested_report.recovery_error
    );
    assert!(
        nested_report.tail_replay_verified,
        "{:?}",
        nested_report.tail_replay_error
    );
    assert_eq!(
        nested_report.live_projection_hex,
        nested_report.replay_projection_hex
    );
    assert_eq!(
        nested_report.tail_projection_hex,
        nested_report.live_projection_hex
    );
    record(
        "nested-replay-tail",
        "topic=storm selector=1",
        &nested_report,
    );
}

fn topic_input() -> BTreeMap<String, String> {
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    inputs
}

fn persist_closed(name: &str, input: &str, report: &RunReport) {
    assert!(
        report.recovery_matches,
        "{name} full replay: {:?}",
        report.recovery_error
    );
    assert!(
        report.tail_replay_verified,
        "{name} checkpoint-tail: {:?}",
        report.tail_replay_error
    );
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    assert_eq!(report.tail_projection_hex, report.live_projection_hex);
    assert!(report.tail_checkpoints_checked > 0);
    assert_eq!(
        report.tail_checkpoints_matched,
        report.tail_checkpoints_checked
    );
    record(name, input, report);
}

fn calls_for(report: &RunReport, component: &str) -> usize {
    report
        .invocations
        .iter()
        .filter(|call| call.component == component)
        .count()
}

/// Persists the control nestings that the closure tests already execute, plus
/// the SELECT→HANDLE tail that those tests did not record.
#[test]
fn nesting_cases_persist_live_replay_and_tail() {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let topic = topic_input();

    let select_handle = Composition {
        name: "select-handle".to_owned(),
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
                    selector: 2,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "primary".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "guarded".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "primary",
                NodeKind::Tool {
                    component: "primary-tool".to_owned(),
                },
            ),
            node(
                "guarded",
                NodeKind::Handle {
                    child: "flaky".to_owned(),
                    failure: failure.clone(),
                    handler: "recovery".to_owned(),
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
        ],
        edges: vec![
            edge("topic", "out", "primary", "in"),
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let select_handle_report = run(&select_handle, &topic, |request| {
        match request.component.as_str() {
            "flaky-tool" => InvocationReply::Failed {
                failure: Some(identity.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            other => panic!("select-handle unexpected {other}"),
        }
    });
    assert_eq!(calls_for(&select_handle_report, "primary-tool"), 0);
    assert_eq!(calls_for(&select_handle_report, "flaky-tool"), 1);
    assert_eq!(calls_for(&select_handle_report, "recovery-agent"), 1);
    assert_eq!(
        select_handle_report.workflow_outcome.as_deref(),
        Some("succeeded")
    );
    persist_closed(
        "select-handle",
        "graph=SELECT→HANDLE selector=2 topic=storm",
        &select_handle_report,
    );

    let handle_select = Composition {
        name: "handle-select".to_owned(),
        root: "guarded".to_owned(),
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
                "guarded",
                NodeKind::Handle {
                    child: "flaky".to_owned(),
                    failure: failure.clone(),
                    handler: "decision".to_owned(),
                },
            ),
            node(
                "flaky",
                NodeKind::Tool {
                    component: "flaky-tool".to_owned(),
                },
            ),
            node(
                "decision",
                NodeKind::Branch {
                    selector: 2,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "unused".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "recovery".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "unused",
                NodeKind::Agent {
                    component: "unused-agent".to_owned(),
                },
            ),
            node(
                "recovery",
                NodeKind::Agent {
                    component: "recovery-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "unused", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "unused", "context"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let handle_select_report = run(&handle_select, &topic, |request| {
        match request.component.as_str() {
            "flaky-tool" => InvocationReply::Failed {
                failure: Some(identity.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            other => panic!("handle-select unexpected {other}"),
        }
    });
    assert_eq!(calls_for(&handle_select_report, "unused-agent"), 0);
    assert_eq!(calls_for(&handle_select_report, "recovery-agent"), 1);
    assert_eq!(
        handle_select_report.workflow_outcome.as_deref(),
        Some("succeeded")
    );
    persist_closed(
        "handle-select",
        "graph=HANDLE→SELECT selector=2 topic=storm",
        &handle_select_report,
    );

    let select_foreach = Composition {
        name: "select-foreach".to_owned(),
        root: "decision".to_owned(),
        nodes: vec![
            node(
                "decision",
                NodeKind::Branch {
                    selector: 1,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "scan".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "other-scan".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "scan",
                NodeKind::Loop {
                    items: vec!["alpha".to_owned(), "beta".to_owned()],
                    body: "echo".to_owned(),
                },
            ),
            node(
                "echo",
                NodeKind::Tool {
                    component: "echo-tool".to_owned(),
                },
            ),
            node(
                "other-scan",
                NodeKind::Loop {
                    items: vec!["hidden".to_owned()],
                    body: "other".to_owned(),
                },
            ),
            node(
                "other",
                NodeKind::Tool {
                    component: "other-tool".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("scan", "item", "echo", "in"),
            edge("other-scan", "item", "other", "in"),
        ],
    };
    let select_foreach_report = run(&select_foreach, &BTreeMap::new(), |request| {
        InvocationReply::Succeeded {
            output: format!("echo:{}", request.inputs["in"]),
        }
    });
    assert_eq!(calls_for(&select_foreach_report, "echo-tool"), 2);
    assert_eq!(calls_for(&select_foreach_report, "other-tool"), 0);
    assert_eq!(
        select_foreach_report.workflow_outcome.as_deref(),
        Some("succeeded")
    );
    persist_closed(
        "select-foreach",
        "graph=SELECT→FOREACH selector=1 items=alpha,beta",
        &select_foreach_report,
    );

    let select_retry = Composition {
        name: "select-retry".to_owned(),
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
                            child: "again".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "other-again".to_owned(),
                        },
                    ],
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
                "other-again",
                NodeKind::Retry {
                    child: "other".to_owned(),
                },
            ),
            node(
                "other",
                NodeKind::Tool {
                    component: "other-tool".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "other", "in"),
        ],
    };
    let mut select_retry_calls = 0_u32;
    let select_retry_report = run(&select_retry, &topic, |request| {
        assert_eq!(request.component, "flaky-tool");
        select_retry_calls += 1;
        if select_retry_calls == 1 {
            InvocationReply::Failed { failure: None }
        } else {
            InvocationReply::Succeeded {
                output: format!("stable:{}", request.inputs["in"]),
            }
        }
    });
    assert_eq!(calls_for(&select_retry_report, "flaky-tool"), 2);
    assert_eq!(calls_for(&select_retry_report, "other-tool"), 0);
    assert_eq!(
        select_retry_report.workflow_outcome.as_deref(),
        Some("succeeded")
    );
    persist_closed(
        "select-retry",
        "graph=SELECT→RETRY selector=1 one zero delay then success",
        &select_retry_report,
    );

    let handle_retry = Composition {
        name: "handle-retry".to_owned(),
        root: "guarded".to_owned(),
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
                "guarded",
                NodeKind::Handle {
                    child: "flaky".to_owned(),
                    failure: failure.clone(),
                    handler: "again".to_owned(),
                },
            ),
            node(
                "flaky",
                NodeKind::Tool {
                    component: "flaky-tool".to_owned(),
                },
            ),
            node(
                "again",
                NodeKind::Retry {
                    child: "recovery".to_owned(),
                },
            ),
            node(
                "recovery",
                NodeKind::Agent {
                    component: "recovery-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let mut recovery_calls = 0_u32;
    let handle_retry_report = run(&handle_retry, &topic, |request| {
        match request.component.as_str() {
            "flaky-tool" => InvocationReply::Failed {
                failure: Some(identity.clone()),
            },
            "recovery-agent" => {
                recovery_calls += 1;
                if recovery_calls == 1 {
                    InvocationReply::Failed { failure: None }
                } else {
                    InvocationReply::Succeeded {
                        output: format!("recovered:{}", request.inputs["in"]),
                    }
                }
            }
            other => panic!("handle-retry unexpected {other}"),
        }
    });
    assert_eq!(calls_for(&handle_retry_report, "flaky-tool"), 1);
    assert_eq!(calls_for(&handle_retry_report, "recovery-agent"), 2);
    assert_eq!(
        handle_retry_report.workflow_outcome.as_deref(),
        Some("succeeded")
    );
    persist_closed(
        "handle-retry",
        "graph=HANDLE→RETRY handler fails once then succeeds",
        &handle_retry_report,
    );

    let mismatch = Composition {
        name: "retry-handle-mismatch".to_owned(),
        root: "guarded".to_owned(),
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
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let mismatch_report = run(&mismatch, &topic, |_| InvocationReply::Failed {
        failure: Some("agentflow.test/other-failure".to_owned()),
    });
    assert_eq!(calls_for(&mismatch_report, "flaky-tool"), 2);
    assert_eq!(calls_for(&mismatch_report, "recovery-agent"), 0);
    assert_eq!(mismatch_report.workflow_outcome.as_deref(), Some("failed"));
    persist_closed(
        "retry-handle-mismatch",
        "graph=RETRY→HANDLE failure_type=other-failure unmatched",
        &mismatch_report,
    );
}

/// Two declared delays means budget 3. Exhaustion must stop at three business
/// occurrences and two `RetryDecision` events, then the handler runs once.
#[test]
fn many_retry_delays_persist_budget_and_tail() {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
        name: "retry-many-delays".to_owned(),
        root: "guarded".to_owned(),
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
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let mut lowered =
        LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    assert!(
        lowered.set_retry_delays(&[1, 1]),
        "two positive delays arm two backoff waits"
    );
    let mut handler = |request: &InvocationRequest| match request.component.as_str() {
        "flaky-tool" => InvocationReply::Failed {
            failure: Some(identity.clone()),
        },
        "recovery-agent" => InvocationReply::Succeeded {
            output: format!("recovered:{}", request.inputs["in"]),
        },
        other => panic!("retry-many unexpected {other}"),
    };
    let report = run_workflow(
        &loaded,
        &lowered,
        &composition.name,
        &topic_input(),
        &mut handler,
    )
    .expect("many retries run");
    let business = calls_for(&report, "flaky-tool");
    let handler_calls = calls_for(&report, "recovery-agent");
    let retry_decisions = report
        .journal_events
        .iter()
        .filter(|event| event.as_str() == "RetryDecision")
        .count();
    let timers = report
        .journal_events
        .iter()
        .filter(|event| event.as_str() == "TimerFired")
        .count();
    assert_eq!(business, 3, "budget is 1 + 2 delays, not a fourth call");
    assert_eq!(retry_decisions, 2);
    assert_eq!(handler_calls, 1);
    assert_eq!(timers, 2);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    persist_closed(
        "retry-many-delays",
        "graph=RETRY→HANDLE delays_us=1,1 budget=3",
        &report,
    );
    let path = case_path("retry-many-delays");
    let mut body = fs::read_to_string(&path).expect("read many-retry case");
    {
        use std::fmt::Write as _;
        let _ = write!(
            body,
            "delay_count=2\nbudget=3\nbusiness_occurrences={business}\nretry_decisions={retry_decisions}\nhandler_component_calls={handler_calls}\ntimer_fired={timers}\n"
        );
    }
    fs::write(&path, &body).expect("append many-retry counts");
    let reread = fs::read_to_string(&path).expect("reread many-retry case");
    assert!(reread.contains("business_occurrences=3"));
    assert!(reread.contains("retry_decisions=2"));
    assert!(reread.contains("handler_component_calls=1"));
    assert!(reread.contains("tail_verified=true"));
}
