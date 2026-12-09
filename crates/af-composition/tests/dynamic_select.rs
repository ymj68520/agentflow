//! SELECT reads an upstream int64 slot. The composition adapter does not choose
//! the case; the reference reducer evaluates the selector expression.

use std::collections::BTreeMap;

use af_composition::{
    BranchCase, Composition, Edge, InvocationReply, InvocationRequest, LoweredWorkflow, Node,
    NodeKind, run_workflow,
};

fn world() -> af_composition::CompileWorld {
    af_composition::CompileWorld::load().expect("frozen compiler inputs load")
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

fn graph() -> Composition {
    Composition {
        name: "dynamic-select".to_owned(),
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
                    children: vec!["chooser".to_owned(), "branch".to_owned()],
                },
            ),
            node(
                "chooser",
                NodeKind::Tool {
                    component: "chooser".to_owned(),
                },
            ),
            node(
                "branch",
                NodeKind::Branch {
                    selector: 0,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "left".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "right".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "left",
                NodeKind::Tool {
                    component: "left".to_owned(),
                },
            ),
            node(
                "right",
                NodeKind::Tool {
                    component: "right".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "chooser", "in"),
            edge("chooser", "code", "branch", "selector"),
            edge("topic", "out", "left", "in"),
            edge("topic", "out", "right", "in"),
        ],
    }
}

fn run(code: &str) -> (Vec<String>, af_composition::RunReport) {
    let composition = graph();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lower");
    let mut calls = Vec::new();
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "tide".to_owned());
    let code = code.to_owned();
    let report = run_workflow(
        &world(),
        &lowered,
        "dynamic-select",
        &inputs,
        &mut |request: &InvocationRequest| {
            calls.push(request.component.clone());
            let output = if request.component == "chooser" {
                code.clone()
            } else {
                request.component.clone()
            };
            InvocationReply::Succeeded { output }
        },
    )
    .expect("run");
    (calls, report)
}

#[test]
fn upstream_int64_selects_only_the_matching_case() {
    let (calls, report) = run("2");
    assert_eq!(calls, vec!["chooser".to_owned(), "right".to_owned()]);
    assert!(!calls.iter().any(|call| call == "left"));
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(report.binding_verified);
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "SelectCaseChosen")
    );
    let (other, other_report) = run("1");
    assert_eq!(other, vec!["chooser".to_owned(), "left".to_owned()]);
    assert!(other_report.recovery_matches);
}

#[test]
fn a_non_integer_code_is_rejected_before_either_case() {
    let composition = graph();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lower");
    let mut calls = Vec::new();
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "tide".to_owned());
    let error = run_workflow(
        &world(),
        &lowered,
        "dynamic-select",
        &inputs,
        &mut |request: &InvocationRequest| {
            calls.push(request.component.clone());
            InvocationReply::Succeeded {
                output: "nope".to_owned(),
            }
        },
    )
    .expect_err("bad code");
    assert_eq!(error.code(), "output_type_mismatch");
    assert_eq!(calls, vec!["chooser".to_owned()]);
}

#[test]
fn a_string_output_cannot_feed_the_selector_port() {
    let mut composition = graph();
    composition.edges[1].from_port = "out".to_owned();
    let error = composition.validate().expect_err("string selector");
    assert_eq!(error.code(), "port_type_mismatch");
}
