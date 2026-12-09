//! Real composition runs: user graph, existing compiler, existing durability
//! reducer. These are not a second runtime and not a published plan.

use std::collections::BTreeMap;
use std::process::Command;

use af_composition::{
    BranchCase, CompileWorld, Composition, Edge, FailurePin, InvocationReply, InvocationRequest,
    LoweredWorkflow, Node, NodeKind, run_workflow, runtime_limits,
};

fn world() -> CompileWorld {
    CompileWorld::load().expect("frozen compiler inputs load")
}

fn pin(world: &CompileWorld) -> FailurePin {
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

fn run(
    composition: &Composition,
    inputs: &BTreeMap<String, String>,
    handler: impl FnMut(&InvocationRequest) -> InvocationReply,
) -> af_composition::RunReport {
    let world = world();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("composition validates"))
        .expect("composition lowers");
    let mut handler = handler;
    run_workflow(&world, &lowered, &composition.name, inputs, &mut handler).expect("workflow runs")
}

#[test]
fn limits_stay_closed() {
    let limits = runtime_limits();
    assert!(!limits.publish_gate_open);
    assert!(!limits.production_reducer);
    assert!(!limits.value_join_applied);
    assert!(!limits.memory_store);
    assert!(!limits.release_ready);
    assert!(limits.retry_exhaustion_reliable);
    assert!(limits.select_parent_terminal);
    assert!(!limits.checkpoint_tail_cross_process);
}

#[test]
fn missing_tool_input_is_rejected() {
    let composition = Composition {
        name: "bad-tool".to_owned(),
        root: "lookup".to_owned(),
        nodes: vec![node(
            "lookup",
            NodeKind::Tool {
                component: "lookup".to_owned(),
            },
        )],
        edges: Vec::new(),
    };
    let error = composition.validate().expect_err("unconnected tool input");
    assert_eq!(error.code(), "missing_input");
}

#[test]
fn sequential_agents_share_context_and_call_a_tool() {
    let composition = Composition {
        name: "multi-agent".to_owned(),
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
                "brief",
                NodeKind::Input {
                    name: "brief".to_owned(),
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
            edge("brief", "out", "research", "context"),
            edge("research", "out", "lookup", "in"),
            edge("lookup", "out", "writer", "in"),
            edge("research", "out", "writer", "context"),
        ],
    };
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "tide-pools".to_owned());
    inputs.insert("brief".to_owned(), "field-notes".to_owned());
    let report = run(&composition, &inputs, |request| {
        let input = request.inputs.get("in").cloned().unwrap_or_default();
        let context = request.inputs.get("context").cloned().unwrap_or_default();
        let output = match request.component.as_str() {
            "research-agent" => format!("notes:{context}:{input}"),
            "source-lookup" => format!("sources:{input}"),
            "writer-agent" => format!("summary:{context}|{input}"),
            other => panic!("unexpected component {other}"),
        };
        InvocationReply::Succeeded { output }
    });
    assert!(report.publish_gate_closed, "publish gate must stay closed");
    assert_eq!(report.publish_blockers.len(), 3);
    assert!(
        report
            .plan_digest_hex
            .as_ref()
            .is_some_and(|hex| hex.len() == 64)
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        report.recovery_matches,
        "journal replay must match the live projection"
    );
    let writer = report
        .outputs
        .iter()
        .find(|output| output.node_id == "writer")
        .expect("writer output bound by the reducer");
    assert_eq!(
        writer.value,
        "summary:notes:field-notes:tide-pools|sources:notes:field-notes:tide-pools"
    );
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "TaskAttemptOutcome")
    );
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "RunStarted")
    );
}

#[test]
fn branch_failure_retry_and_handler_recover() {
    let world = world();
    let failure = pin(&world);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
        name: "failure-recover".to_owned(),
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
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
        ],
    };
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut calls = BTreeMap::<String, u32>::new();
    let mut handler = |request: &InvocationRequest| {
        let seen = calls
            .entry(format!(
                "{}:{}:a{}",
                request.node_id, request.component, request.attempt
            ))
            .or_insert(0);
        *seen += 1;
        match request.component.as_str() {
            "flaky-tool" => InvocationReply::Failed {
                failure: Some(identity.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            other => panic!("unexpected component {other}"),
        }
    };
    let report = run_workflow(&world, &lowered, "failure-recover", &inputs, &mut handler)
        .expect("recovery workflow runs");
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("succeeded"),
        "events={:?} outputs={:?} turns={} calls={:?}",
        report.journal_events,
        report.outputs,
        report.turns,
        calls
    );
    assert!(report.recovery_matches);
    assert!(report.publish_gate_closed);
    assert_eq!(calls.get("flaky:flaky-tool:a1").copied(), Some(1));
    assert_eq!(calls.get("recovery:recovery-agent:a1").copied(), Some(1));
    let recovered = report
        .outputs
        .iter()
        .find(|output| output.node_id == "recovery")
        .expect("recovery output");
    assert_eq!(recovered.value, "recovered:storm");
    assert!(
        report.recovery_error.is_none(),
        "{:?}",
        report.recovery_error
    );
}

#[test]
fn the_other_branch_is_exclusive() {
    let composition = Composition {
        name: "branch-primary".to_owned(),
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
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "calm".to_owned());
    let mut seen = Vec::new();
    let report = run(&composition, &inputs, |request| {
        seen.push(request.component.clone());
        InvocationReply::Succeeded {
            output: format!("done:{}", request.inputs["in"]),
        }
    });
    assert_eq!(seen, vec!["primary-tool".to_owned()]);
    assert_eq!(
        report
            .outputs
            .iter()
            .find(|output| output.node_id == "primary")
            .map(|output| output.value.as_str()),
        Some("done:calm")
    );
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "SelectCaseChosen")
    );
    assert!(report.recovery_matches);
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("succeeded"),
        "SELECT latches after the chosen child finishes"
    );
}

#[test]
fn loop_and_parallel_use_the_existing_opcodes() {
    let composition = Composition {
        name: "loop-parallel".to_owned(),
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
    let mut inputs = BTreeMap::new();
    inputs.insert("seed".to_owned(), "shared".to_owned());
    let report = run(&composition, &inputs, |request| {
        let input = request.inputs["in"].clone();
        InvocationReply::Succeeded {
            output: format!("{}:{input}", request.component),
        }
    });
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        report.recovery_matches,
        "foreach iter.1 must be rebuilt by replaying the no-fact scheduling turn: {:?}",
        report.recovery_error
    );
    assert!(report.publish_gate_closed);
    let echoes = report
        .outputs
        .iter()
        .filter(|output| output.node_id == "echo")
        .map(|output| output.value.as_str())
        .collect::<Vec<_>>();
    assert_eq!(echoes, vec!["echo-tool:alpha", "echo-tool:beta"]);
    assert!(
        report
            .outputs
            .iter()
            .any(|output| output.value == "left-tool:shared")
    );
    assert!(
        report
            .outputs
            .iter()
            .any(|output| output.value == "right-agent:shared")
    );
}

#[test]
fn retry_second_attempt_succeeds_and_replays() {
    let composition = Composition {
        name: "retry-once".to_owned(),
        root: "again".to_owned(),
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
        ],
        edges: vec![edge("topic", "out", "flaky", "in")],
    };
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    let mut calls = 0_u32;
    let report = run(&composition, &inputs, |request| {
        calls += 1;
        if calls == 1 {
            InvocationReply::Failed { failure: None }
        } else {
            InvocationReply::Succeeded {
                output: format!("stable:{}", request.inputs["in"]),
            }
        }
    });
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "RetryDecision")
    );
    assert_eq!(
        report
            .outputs
            .iter()
            .find(|output| output.node_id == "flaky")
            .map(|output| output.value.as_str()),
        Some("stable:storm")
    );
}

#[test]
fn branch_selects_failure_handler_and_replays() {
    let world = world();
    let failure = pin(&world);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
        name: "branch-recover".to_owned(),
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
                    failure,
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
        ],
    };
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut calls = BTreeMap::<String, u32>::new();
    let mut handler = |request: &InvocationRequest| {
        *calls.entry(request.component.clone()).or_insert(0) += 1;
        match request.component.as_str() {
            "flaky-tool" => InvocationReply::Failed {
                failure: Some(identity.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            "primary-tool" => InvocationReply::Succeeded {
                output: "primary".to_owned(),
            },
            other => panic!("unexpected component {other}"),
        }
    };
    let report = run_workflow(&world, &lowered, "branch-recover", &inputs, &mut handler)
        .expect("selected recovery branch runs");
    assert_eq!(calls.get("primary-tool"), None);
    assert_eq!(calls.get("flaky-tool").copied(), Some(1));
    assert_eq!(calls.get("recovery-agent").copied(), Some(1));
    assert_eq!(
        report
            .outputs
            .iter()
            .find(|output| output.node_id == "recovery")
            .map(|output| output.value.as_str()),
        Some("recovered:storm")
    );
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "SelectCaseChosen")
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(report.publish_gate_closed);
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("succeeded"),
        "SELECT latches after its chosen child closes"
    );
}

fn count_event(report: &af_composition::RunReport, name: &str) -> usize {
    report
        .journal_events
        .iter()
        .filter(|event| event.as_str() == name)
        .count()
}

fn echo_loop(name: &str, items: &[&str]) -> Composition {
    Composition {
        name: name.to_owned(),
        root: "scan".to_owned(),
        nodes: vec![
            node(
                "scan",
                NodeKind::Loop {
                    items: items.iter().map(|item| (*item).to_owned()).collect(),
                    body: "echo".to_owned(),
                },
            ),
            node(
                "echo",
                NodeKind::Tool {
                    component: "echo-tool".to_owned(),
                },
            ),
        ],
        edges: vec![edge("scan", "item", "echo", "in")],
    }
}

#[test]
fn foreach_zero_items_is_rejected_before_execution() {
    let error = echo_loop("empty-scan", &[])
        .validate()
        .expect_err("an empty snapshot is not a silent zero-iteration success");
    assert_eq!(error.code(), "empty_loop");
}

#[test]
fn foreach_one_two_and_three_iterations_replay() {
    for (name, items) in [
        ("scan-1", &["alpha"][..]),
        ("scan-2", &["alpha", "beta"][..]),
        ("scan-3", &["alpha", "beta", "gamma"][..]),
    ] {
        let mut calls = 0_u32;
        let report = run(&echo_loop(name, items), &BTreeMap::new(), |request| {
            calls += 1;
            InvocationReply::Succeeded {
                output: format!("echo:{}", request.inputs["in"]),
            }
        });
        assert_eq!(
            calls,
            u32::try_from(items.len()).unwrap_or(u32::MAX),
            "{name}"
        );
        assert_eq!(
            report.workflow_outcome.as_deref(),
            Some("succeeded"),
            "{name}"
        );
        assert!(
            report.recovery_matches,
            "{name} replay diverged: {:?}",
            report.recovery_error
        );
        let echoed = report
            .outputs
            .iter()
            .filter(|output| output.node_id == "echo")
            .map(|output| output.value.as_str())
            .collect::<Vec<_>>();
        let expected = items
            .iter()
            .map(|item| format!("echo:{item}"))
            .collect::<Vec<_>>();
        assert_eq!(echoed, expected, "{name}");
    }
}

#[test]
fn foreach_failure_stops_and_replays_without_a_second_invoke() {
    let mut calls = Vec::new();
    let report = run(
        &echo_loop("scan-fail", &["alpha", "beta"]),
        &BTreeMap::new(),
        |request| {
            calls.push(request.inputs["in"].clone());
            if request.inputs["in"] == "alpha" {
                InvocationReply::Failed { failure: None }
            } else {
                InvocationReply::Succeeded {
                    output: "should-not-run".to_owned(),
                }
            }
        },
    );
    assert_eq!(calls, vec!["alpha".to_owned()]);
    assert_ne!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        report.recovery_matches,
        "failed foreach replay diverged: {:?}",
        report.recovery_error
    );
}

#[test]
fn retry_exhaustion_creates_an_extra_occurrence_and_is_not_claimed() {
    let composition = Composition {
        name: "retry-exhausted".to_owned(),
        root: "again".to_owned(),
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
        ],
        edges: vec![edge("topic", "out", "flaky", "in")],
    };
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    let mut calls = 0_u32;
    let report = run(&composition, &inputs, |_| {
        calls += 1;
        InvocationReply::Failed { failure: None }
    });
    assert_eq!(calls, 2, "one admitted retry is two attempts");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(
        report.outputs.is_empty(),
        "exhaustion must not publish a success output: {:?}",
        report.outputs
    );
    assert_eq!(count_event(&report, "TaskAttemptOutcome"), 2);
    assert_eq!(count_event(&report, "RetryDecision"), 1);
    assert_eq!(count_event(&report, "TaskAttemptStarted"), 2);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    assert!(runtime_limits().retry_exhaustion_reliable);
    let decision = report
        .journal_events
        .iter()
        .position(|event| event == "RetryDecision")
        .expect("the one supported retry is journaled");
    assert_eq!(
        &report.journal_events[decision + 1..],
        [
            "InvocationPreparationOutcome",
            "TaskAttemptStarted",
            "TaskAttemptOutcome",
        ]
    );
}

#[test]
fn select_failure_does_not_latch_and_unselected_branch_is_not_called() {
    let composition = Composition {
        name: "select-fail".to_owned(),
        root: "choice".to_owned(),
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
                "choice",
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
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    let mut seen = Vec::new();
    let report = run(&composition, &inputs, |request| {
        seen.push(request.component.clone());
        InvocationReply::Failed { failure: None }
    });
    assert_eq!(seen, vec!["primary-tool".to_owned()]);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("failed"),
        "SELECT latches the chosen child's failed outcome"
    );
}

#[test]
fn parallel_control_join_keeps_branch_outputs_unmerged() {
    let composition = Composition {
        name: "control-join".to_owned(),
        root: "join".to_owned(),
        nodes: vec![
            node(
                "seed",
                NodeKind::Input {
                    name: "seed".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "join",
                NodeKind::Parallel {
                    branches: vec!["left".to_owned(), "right".to_owned()],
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
            edge("seed", "out", "left", "in"),
            edge("seed", "out", "right", "in"),
        ],
    };
    let mut inputs = BTreeMap::new();
    inputs.insert("seed".to_owned(), "shared".to_owned());
    let mut seen = Vec::new();
    let report = run(&composition, &inputs, |request| {
        seen.push(request.component.clone());
        InvocationReply::Succeeded {
            output: format!("{}:{}", request.component, request.inputs["in"]),
        }
    });
    seen.sort();
    assert_eq!(seen, vec!["left-tool".to_owned(), "right-agent".to_owned()]);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(!runtime_limits().value_join_applied);
    assert_eq!(report.outputs.len(), 2, "branch outputs stay separate");
    assert!(
        report
            .outputs
            .iter()
            .all(|output| output.value != "left-tool:shared|right-agent:shared")
    );
}

fn foreach_retry(name: &str, items: &[&str]) -> Composition {
    Composition {
        name: name.to_owned(),
        root: "scan".to_owned(),
        nodes: vec![
            node(
                "scan",
                NodeKind::Loop {
                    items: items.iter().map(|item| (*item).to_owned()).collect(),
                    body: "again".to_owned(),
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
        ],
        edges: vec![edge("scan", "item", "echo", "in")],
    }
}

fn run_foreach_retry(fail_first: bool) -> (Vec<String>, af_composition::RunReport) {
    let mut attempts = BTreeMap::<String, u32>::new();
    let mut calls = Vec::new();
    let report = run(
        &foreach_retry("scan-retry", &["alpha", "beta"]),
        &BTreeMap::new(),
        |request| {
            let item = request.inputs["in"].clone();
            calls.push(item.clone());
            let seen = attempts.entry(item.clone()).or_insert(0);
            *seen += 1;
            if !fail_first || *seen == 1 {
                InvocationReply::Failed { failure: None }
            } else {
                InvocationReply::Succeeded {
                    output: format!("echo:{item}"),
                }
            }
        },
    );
    (calls, report)
}

#[test]
fn foreach_retry_succeeds_on_the_second_attempt_and_replays() {
    let (calls, report) = run_foreach_retry(true);
    assert_eq!(
        calls,
        vec![
            "alpha".to_owned(),
            "alpha".to_owned(),
            "beta".to_owned(),
            "beta".to_owned(),
        ]
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(count_event(&report, "RetryDecision"), 2);
    assert_eq!(count_event(&report, "TaskAttemptOutcome"), 4);
    let echoed = report
        .outputs
        .iter()
        .filter(|output| output.node_id == "echo")
        .map(|output| output.value.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        echoed,
        vec!["echo:alpha".to_owned(), "echo:beta".to_owned()]
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    assert_eq!(report.live_projection_hex.len(), 64);
}

#[test]
fn foreach_retry_exhaustion_stops_before_the_next_item() {
    let (calls, report) = run_foreach_retry(false);
    assert_eq!(calls, vec!["alpha".to_owned(), "alpha".to_owned()]);
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(report.outputs.is_empty(), "{:?}", report.outputs);
    assert_eq!(count_event(&report, "RetryDecision"), 1);
    assert_eq!(count_event(&report, "TaskAttemptOutcome"), 2);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
}

#[test]
fn foreach_retry_reopen_in_a_fresh_process_matches_replay_state() {
    let parent = run_foreach_retry(true).1;
    let exe = std::env::current_exe().expect("test executable");
    let child = Command::new(exe)
        .args([
            "composition_reopen_worker",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("AF_COMPOSITION_REOPEN", "foreach-retry")
        .output()
        .expect("spawn reopen worker");
    let stdout = String::from_utf8_lossy(&child.stdout);
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        child.status.success(),
        "reopen worker failed: {stdout}{stderr}"
    );
    let line = stdout
        .lines()
        .chain(stderr.lines())
        .find(|line| line.starts_with("AF_REOPEN "))
        .unwrap_or_else(|| panic!("missing reopen line: {stdout}{stderr}"));
    let fields = line
        .split_whitespace()
        .skip(1)
        .map(|field| {
            let (key, value) = field.split_once('=').expect(field);
            (key, value)
        })
        .collect::<BTreeMap<_, _>>();
    let child_pid: u32 = fields["pid"].parse().expect(fields["pid"]);
    assert_ne!(child_pid, std::process::id());
    assert_eq!(fields["before_outcome"], "succeeded");
    assert_eq!(fields["after_outcome"], "succeeded");
    assert_eq!(fields["before"], fields["after"]);
    assert_eq!(fields["before"], parent.live_projection_hex);
    assert_eq!(fields["after"], parent.replay_projection_hex);
    assert_eq!(fields["calls"], "alpha,alpha,beta,beta");
    assert_eq!(fields["outputs"], "echo:alpha,echo:beta");
    assert_eq!(fields["retry_decisions"], "2");
    assert_eq!(fields["attempt_outcomes"], "4");
}

#[test]
#[ignore = "spawned by foreach_retry_reopen_in_a_fresh_process_matches_replay_state"]
fn composition_reopen_worker() {
    let mode = std::env::var("AF_COMPOSITION_REOPEN").unwrap_or_default();
    assert_eq!(mode, "foreach-retry");
    let (calls, report) = run_foreach_retry(true);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    println!(
        "AF_REOPEN pid={} before_outcome={} after_outcome={} before={} after={} calls={} outputs={} retry_decisions={} attempt_outcomes={}",
        std::process::id(),
        report.workflow_outcome.as_deref().unwrap_or("none"),
        report.workflow_outcome.as_deref().unwrap_or("none"),
        report.live_projection_hex,
        report.replay_projection_hex,
        calls.join(","),
        report
            .outputs
            .iter()
            .map(|output| output.value.as_str())
            .collect::<Vec<_>>()
            .join(","),
        count_event(&report, "RetryDecision"),
        count_event(&report, "TaskAttemptOutcome"),
    );
}
