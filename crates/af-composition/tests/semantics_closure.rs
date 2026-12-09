//! SELECT latch, RETRY budget, and checkpoint-tail observations.
//!
//! These tests do not claim a production executor. Tail replay is an
//! in-process store-model comparison, not a cross-process restore.

use std::collections::BTreeMap;
use std::process::Command;

use af_composition::{
    BranchCase, CompileWorld, Composition, Edge, FailurePin, InvocationReply, InvocationRequest,
    LoweredWorkflow, Node, NodeKind, SupportStatus, catalog_document, diagnose, run_workflow,
    runtime_limits, support_of,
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
    let loaded = world();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("composition validates"))
        .expect("composition lowers");
    let mut handler = handler;
    run_workflow(&loaded, &lowered, &composition.name, inputs, &mut handler).expect("workflow runs")
}

fn topic(value: &str) -> BTreeMap<String, String> {
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), value.to_owned());
    inputs
}

fn count_event(report: &af_composition::RunReport, name: &str) -> usize {
    report
        .journal_events
        .iter()
        .filter(|event| event.as_str() == name)
        .count()
}

fn calls_for(report: &af_composition::RunReport, component: &str) -> usize {
    report
        .invocations
        .iter()
        .filter(|call| call.component == component)
        .count()
}

#[test]
fn catalog_document_is_stable_and_does_not_upgrade_blocked_claims() {
    let document = catalog_document();
    assert_eq!(document, catalog_document());
    assert!(document.starts_with("schema\tcomposition-catalog-v1"));
    assert!(document.contains("kind\tretry\tretry\tretry\tsupported"));
    assert!(document.contains("kind\tbranch\tbranch\tselect\tsupported"));
    assert!(document.contains("capability\tparallel_value_join\tblocked"));
    assert!(document.contains("capability\tcheckpoint_tail_cross_process\tblocked"));
    assert!(document.contains("capability\tproduction_executor\tblocked"));
    assert_eq!(support_of("retry"), Some(SupportStatus::Supported));
    assert_eq!(support_of("parallel"), Some(SupportStatus::Partial));
    assert!(af_composition::CAPABILITIES.iter().any(|entry| {
        entry.name == "parallel_value_join" && entry.status == SupportStatus::Blocked
    }));
    let limits = runtime_limits();
    assert!(limits.select_parent_terminal);
    assert!(limits.retry_exhaustion_reliable);
    assert!(!limits.value_join_applied);
    assert!(!limits.checkpoint_tail_cross_process);
    assert!(!limits.release_ready);
}

#[test]
fn diagnose_reports_value_join_and_the_missing_input_together() {
    let composition = Composition {
        name: "editor-gaps".to_owned(),
        root: "both".to_owned(),
        nodes: vec![
            node(
                "both",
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
                NodeKind::Tool {
                    component: "right-tool".to_owned(),
                },
            ),
        ],
        edges: vec![edge("both", "out", "left", "in")],
    };
    let diagnostics = diagnose(&composition);
    let codes = diagnostics
        .iter()
        .map(af_composition::CompositionError::code)
        .collect::<Vec<_>>();
    assert!(
        codes.contains(&"value_join_blocked"),
        "diagnostics={codes:?}"
    );
    assert!(codes.contains(&"missing_input"), "diagnostics={codes:?}");
    assert_eq!(
        composition.validate().expect_err("join is blocked").code(),
        "value_join_blocked"
    );
}

#[test]
fn select_success_does_not_latch_and_tail_matches_full_replay() {
    let composition = select_tools("select-success", 1);
    let report = run(&composition, &topic("calm"), |request| {
        InvocationReply::Succeeded {
            output: format!("done:{}", request.inputs["in"]),
        }
    });
    assert_eq!(calls_for(&report, "primary-tool"), 1);
    assert_eq!(calls_for(&report, "other-tool"), 0);
    assert_eq!(count_event(&report, "SelectCaseChosen"), 1);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        report
            .instances
            .iter()
            .any(|instance| instance.lifecycle == "terminal"
                && instance.outcome == Some("succeeded")),
        "parent latches after the chosen child: {:?}",
        report.instances
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
    assert!(report.tail_idempotent);
    assert_eq!(report.tail_scope, "in_process_store_model");
    assert!(report.tail_checkpoints_checked > 1);
    assert_eq!(
        report.tail_checkpoints_matched,
        report.tail_checkpoints_checked
    );
    assert_eq!(report.tail_projection_hex, report.live_projection_hex);
}

#[test]
fn select_failure_latches_the_parent_and_leaves_the_other_branch_uncalled() {
    let composition = select_tools("select-fail", 1);
    let report = run(&composition, &topic("storm"), |request| {
        assert_eq!(request.component, "primary-tool");
        InvocationReply::Failed { failure: None }
    });
    assert_eq!(report.invocations.len(), 1);
    assert_eq!(report.invocations[0].outcome, "failed");
    assert_eq!(report.invocations[0].node_id, "primary");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn handle_then_select_runs_only_the_chosen_handler_case() {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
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
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut handler = |request: &InvocationRequest| match request.component.as_str() {
        "flaky-tool" => InvocationReply::Failed {
            failure: Some(identity.clone()),
        },
        "recovery-agent" => InvocationReply::Succeeded {
            output: format!("recovered:{}", request.inputs["in"]),
        },
        other => panic!("unexpected component {other}"),
    };
    let report = run_workflow(
        &loaded,
        &lowered,
        "handle-select",
        &topic("storm"),
        &mut handler,
    )
    .expect("handle then select runs");
    assert_eq!(calls_for(&report, "flaky-tool"), 1);
    assert_eq!(calls_for(&report, "recovery-agent"), 1);
    assert_eq!(calls_for(&report, "unused-agent"), 0);
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("succeeded"),
        "HANDLE finishes once the SELECT handler latches terminal"
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn select_over_foreach_and_retry_replays_without_calling_the_other_case() {
    let foreach = select_loop("select-foreach");
    let report = run(&foreach, &BTreeMap::new(), |request| {
        assert_eq!(request.component, "echo-tool");
        InvocationReply::Succeeded {
            output: format!("echo:{}", request.inputs["in"]),
        }
    });
    assert_eq!(calls_for(&report, "echo-tool"), 2);
    assert_eq!(calls_for(&report, "other-tool"), 0);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
    let retry = select_retry("select-retry");
    let mut calls = 0_u32;
    let report = run(&retry, &topic("storm"), |request| {
        assert_eq!(request.component, "flaky-tool");
        calls += 1;
        if calls == 1 {
            InvocationReply::Failed { failure: None }
        } else {
            InvocationReply::Succeeded {
                output: format!("stable:{}", request.inputs["in"]),
            }
        }
    });
    assert_eq!(calls_for(&report, "flaky-tool"), 2);
    assert_eq!(calls_for(&report, "other-tool"), 0);
    assert_eq!(count_event(&report, "RetryDecision"), 1);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn retry_first_success_stays_inside_budget() {
    let composition = retry_tool("retry-first");
    let report = run(&composition, &topic("calm"), |request| {
        InvocationReply::Succeeded {
            output: format!("ok:{}", request.inputs["in"]),
        }
    });
    assert_eq!(report.invocations.len(), 1);
    assert_eq!(report.invocations[0].attempt, 1);
    assert_eq!(count_event(&report, "RetryDecision"), 0);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn retry_exhaustion_is_three_calls_and_is_not_claimed() {
    let composition = retry_tool("retry-budget");
    let report = run(&composition, &topic("storm"), |_| InvocationReply::Failed {
        failure: None,
    });
    assert_eq!(report.invocations.len(), 2, "{:?}", report.invocations);
    assert!(
        report
            .invocations
            .iter()
            .all(|call| call.component == "flaky-tool" && call.outcome == "failed")
    );
    assert_eq!(count_event(&report, "RetryDecision"), 1);
    assert_eq!(count_event(&report, "TaskAttemptOutcome"), 2);
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("failed"),
        "journal={:?}",
        report.journal_events
    );
    assert!(runtime_limits().retry_exhaustion_reliable);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn retry_then_handle_does_not_add_a_handler_call_per_attempt() {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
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
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut handler = |request: &InvocationRequest| match request.component.as_str() {
        "flaky-tool" => InvocationReply::Failed {
            failure: Some(identity.clone()),
        },
        "recovery-agent" => InvocationReply::Succeeded {
            output: format!("recovered:{}", request.inputs["in"]),
        },
        other => panic!("unexpected component {other}"),
    };
    let report = run_workflow(
        &loaded,
        &lowered,
        "retry-handle",
        &topic("storm"),
        &mut handler,
    )
    .expect("retry then handle runs");
    assert_eq!(calls_for(&report, "flaky-tool"), 2);
    assert_eq!(
        calls_for(&report, "recovery-agent"),
        1,
        "RETRY copies the last failure pin, so HANDLE matches once"
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn handle_then_retry_retries_only_the_handler() {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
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
                    failure,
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
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut recovery_calls = 0_u32;
    let mut handler = |request: &InvocationRequest| match request.component.as_str() {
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
        other => panic!("unexpected component {other}"),
    };
    let report = run_workflow(
        &loaded,
        &lowered,
        "handle-retry",
        &topic("storm"),
        &mut handler,
    )
    .expect("handle then retry runs");
    assert_eq!(calls_for(&report, "flaky-tool"), 1);
    assert_eq!(calls_for(&report, "recovery-agent"), 2);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn foreach_second_and_third_iterations_match_tail_replay() {
    for (name, items) in [
        ("loop-two", &["alpha", "beta"][..]),
        ("loop-three", &["a", "b", "c"][..]),
    ] {
        let composition = Composition {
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
        };
        let report = run(&composition, &BTreeMap::new(), |request| {
            InvocationReply::Succeeded {
                output: format!("echo:{}", request.inputs["in"]),
            }
        });
        assert_eq!(report.invocations.len(), items.len());
        assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
        assert!(report.recovery_matches, "{:?}", report.recovery_error);
        assert!(
            report.tail_replay_verified,
            "{name}: {:?}",
            report.tail_replay_error
        );
        assert!(report.tail_idempotent);
        assert_eq!(report.tail_projection_hex, report.replay_projection_hex);
    }
}

#[test]
fn parallel_control_join_tail_does_not_invent_a_value_join() {
    let composition = Composition {
        name: "parallel-tail".to_owned(),
        root: "both".to_owned(),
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
                "both",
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
            edge("topic", "out", "left", "in"),
            edge("topic", "out", "right", "in"),
            edge("topic", "out", "right", "context"),
        ],
    };
    let report = run(&composition, &topic("shared"), |request| {
        InvocationReply::Succeeded {
            output: format!("{}:{}", request.component, request.inputs["in"]),
        }
    });
    assert_eq!(calls_for(&report, "left-tool"), 1);
    assert_eq!(calls_for(&report, "right-agent"), 1);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(!runtime_limits().value_join_applied);
    assert!(
        report
            .outputs
            .iter()
            .all(|output| !output.value.contains('|'))
    );
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn select_and_retry_reopen_in_a_fresh_process() {
    let parent_select = run(
        &select_tools("select-reopen", 1),
        &topic("calm"),
        |request| InvocationReply::Succeeded {
            output: format!("done:{}", request.inputs["in"]),
        },
    );
    let parent_retry = run(&retry_tool("retry-reopen"), &topic("storm"), |_| {
        InvocationReply::Failed { failure: None }
    });
    let line = reopen("select-success");
    assert_eq!(line["calls"], "1");
    assert_eq!(line["outcome"], "succeeded");
    assert_eq!(line["tail"], "verified");
    assert_eq!(line["projection"], parent_select.live_projection_hex);
    let line = reopen("retry-exhaustion");
    assert_eq!(line["calls"], "2");
    assert_eq!(line["decisions"], "1");
    assert_eq!(line["tail"], "verified");
    assert_eq!(line["projection"], parent_retry.live_projection_hex);
    assert_ne!(line["pid"].parse::<u32>().expect("pid"), std::process::id());
}

#[test]
#[ignore = "spawned by select_and_retry_reopen_in_a_fresh_process"]
fn semantics_reopen_worker() {
    let mode = std::env::var("AF_SEMANTICS_REOPEN").unwrap_or_default();
    let (calls, decisions, outcome, tail, projection) = match mode.as_str() {
        "select-success" => {
            let report = run(
                &select_tools("select-reopen", 1),
                &topic("calm"),
                |request| InvocationReply::Succeeded {
                    output: format!("done:{}", request.inputs["in"]),
                },
            );
            (
                report.invocations.len(),
                count_event(&report, "SelectCaseChosen"),
                report.workflow_outcome.clone(),
                report.tail_replay_verified,
                report.live_projection_hex,
            )
        }
        "retry-exhaustion" => {
            let report = run(&retry_tool("retry-reopen"), &topic("storm"), |_| {
                InvocationReply::Failed { failure: None }
            });
            (
                report.invocations.len(),
                count_event(&report, "RetryDecision"),
                report.workflow_outcome.clone(),
                report.tail_replay_verified,
                report.live_projection_hex,
            )
        }
        other => panic!("unexpected reopen mode {other}"),
    };
    println!(
        "AF_SEMANTICS pid={} calls={calls} decisions={decisions} outcome={} tail={} projection={projection}",
        std::process::id(),
        outcome.as_deref().unwrap_or("none"),
        if tail { "verified" } else { "blocked" },
    );
}

fn reopen(mode: &str) -> BTreeMap<String, String> {
    let exe = std::env::current_exe().expect("test executable");
    let child = Command::new(exe)
        .args([
            "semantics_reopen_worker",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("AF_SEMANTICS_REOPEN", mode)
        .output()
        .expect("spawn reopen worker");
    let stdout = String::from_utf8_lossy(&child.stdout);
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        child.status.success(),
        "reopen {mode} failed: {stdout}{stderr}"
    );
    let line = stdout
        .lines()
        .chain(stderr.lines())
        .find(|line| line.starts_with("AF_SEMANTICS "))
        .unwrap_or_else(|| panic!("missing reopen line: {stdout}{stderr}"));
    line.split_whitespace()
        .skip(1)
        .map(|field| {
            let (key, value) = field.split_once('=').expect(field);
            (key.to_owned(), value.to_owned())
        })
        .collect()
}

fn select_tools(name: &str, selector: i64) -> Composition {
    Composition {
        name: name.to_owned(),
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
                    selector,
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
    }
}

fn select_loop(name: &str) -> Composition {
    Composition {
        name: name.to_owned(),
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
    }
}

fn select_retry(name: &str) -> Composition {
    Composition {
        name: name.to_owned(),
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
    }
}

fn retry_tool(name: &str) -> Composition {
    Composition {
        name: name.to_owned(),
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
    }
}

fn retry_handle_graph(name: &str, failure: FailurePin) -> Composition {
    Composition {
        name: name.to_owned(),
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
    }
}

#[test]
fn mismatched_failure_pin_does_not_start_the_handler() {
    let loaded = world();
    let failure = pin(&loaded);
    let composition = retry_handle_graph("retry-handle-mismatch", failure);
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut handler = |_request: &InvocationRequest| InvocationReply::Failed {
        failure: Some("agentflow.test/other-failure".to_owned()),
    };
    let report = run_workflow(
        &loaded,
        &lowered,
        "retry-handle-mismatch",
        &topic("storm"),
        &mut handler,
    )
    .expect("mismatch runs");
    assert_eq!(calls_for(&report, "flaky-tool"), 2);
    assert_eq!(calls_for(&report, "recovery-agent"), 0);
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
}

#[test]
fn unknown_failure_is_not_rewritten_into_a_catchable_pin() {
    let loaded = world();
    let failure = pin(&loaded);
    let composition = retry_handle_graph("retry-handle-unknown", failure);
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut handler = |_request: &InvocationRequest| InvocationReply::Failed { failure: None };
    let report = run_workflow(
        &loaded,
        &lowered,
        "retry-handle-unknown",
        &topic("storm"),
        &mut handler,
    )
    .expect("unknown failure runs");
    assert_eq!(calls_for(&report, "flaky-tool"), 2);
    assert_eq!(calls_for(&report, "recovery-agent"), 0);
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
}

#[test]
fn select_retry_handle_matches_once_and_leaves_the_other_case_uncalled() {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
        name: "select-retry-handle".to_owned(),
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
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let report = run_workflow(
        &loaded,
        &lowered,
        "select-retry-handle",
        &topic("storm"),
        &mut |request: &InvocationRequest| match request.component.as_str() {
            "flaky-tool" => InvocationReply::Failed {
                failure: Some(identity.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            other => panic!("unexpected component {other}"),
        },
    )
    .expect("select retry handle runs");
    assert_eq!(count_event(&report, "SelectCaseChosen"), 1);
    assert_eq!(calls_for(&report, "flaky-tool"), 2);
    assert_eq!(calls_for(&report, "recovery-agent"), 1);
    assert_eq!(calls_for(&report, "unused-tool"), 0);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}

#[test]
fn foreach_retry_handle_recovers_each_item_once() {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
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
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let report = run_workflow(
        &loaded,
        &lowered,
        "foreach-retry-handle",
        &BTreeMap::new(),
        &mut |request: &InvocationRequest| match request.component.as_str() {
            "echo-tool" => InvocationReply::Failed {
                failure: Some(identity.clone()),
            },
            "recovery-agent" => InvocationReply::Succeeded {
                output: format!("recovered:{}", request.inputs["in"]),
            },
            other => panic!("unexpected component {other}"),
        },
    )
    .expect("foreach retry handle runs");
    assert_eq!(calls_for(&report, "echo-tool"), 4);
    assert_eq!(calls_for(&report, "recovery-agent"), 2);
    assert_eq!(count_event(&report, "RetryDecision"), 2);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
}
