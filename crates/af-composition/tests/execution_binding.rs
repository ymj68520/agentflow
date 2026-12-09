//! The reducer may run only a sealed compile. These cases reject a substituted
//! graph, a replaced component pin, a wrong version, a mistyped input, and an
//! uncompiled graph before any handler call.

use std::collections::BTreeMap;

use af_composition::{
    Composition, Edge, InvocationReply, InvocationRequest, LoweredWorkflow, Node, NodeKind,
    RunValue, admit_execution, admit_run_inputs, run_admitted, try_execute_candidate,
    try_execute_uncompiled, try_execute_with_version,
};
use af_reference_interpreter::REDUCER_CLOSURE_REVISION;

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

fn echo() -> (
    af_composition::CompileWorld,
    LoweredWorkflow,
    BTreeMap<String, String>,
) {
    let composition = Composition {
        name: "binding-echo".to_owned(),
        root: "echo".to_owned(),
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
                "echo",
                NodeKind::Tool {
                    component: "echo-tool".to_owned(),
                },
            ),
        ],
        edges: vec![edge("topic", "out", "echo", "in")],
    };
    let world = world();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("echo validates"))
        .expect("echo lowers");
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "tide".to_owned());
    (world, lowered, inputs)
}

fn echo_handler(request: &InvocationRequest) -> InvocationReply {
    InvocationReply::Succeeded {
        output: request
            .inputs
            .get("in")
            .cloned()
            .unwrap_or_else(|| "missing".to_owned()),
    }
}

#[test]
fn admitted_run_is_bound_to_the_compiled_plan() {
    let (world, lowered, inputs) = echo();
    let admission = admit_execution(&world, &lowered).expect("echo admits");
    assert_eq!(admission.reducer_revision(), REDUCER_CLOSURE_REVISION);
    assert_eq!(
        admission.semantics_version(),
        "agentflow.root-export-checker@8"
    );
    assert_eq!(admission.publish_blockers().len(), 3);
    assert!(admission.plan_digest_hex().len() == 64);
    assert!(admission.ir_digest_hex().len() == 64);
    assert!(admission.lock_graph_digest_hex().len() == 64);
    assert!(!admission.component_contract_pins().is_empty());
    assert!(admission.resolution_snapshot().starts_with("components="));
    assert!(!admission.resolution_snapshot().contains("latest"));
    let mut calls = 0_u32;
    let mut handler = |request: &InvocationRequest| {
        calls += 1;
        echo_handler(request)
    };
    let report = run_admitted(&world, &admission, "binding-echo", &inputs, &mut handler)
        .expect("admitted echo runs");
    assert!(report.binding_verified);
    assert_eq!(report.reducer_revision, REDUCER_CLOSURE_REVISION);
    assert_eq!(
        report.plan_digest_hex.as_deref(),
        Some(admission.plan_digest_hex())
    );
    assert_eq!(report.ir_digest_hex, admission.ir_digest_hex());
    assert!(report.publish_gate_closed);
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(calls, 1);
    assert_eq!(
        report
            .outputs
            .iter()
            .find(|output| output.node_id == "echo")
            .map(|output| output.value.as_str()),
        Some("tide")
    );
}

#[test]
fn substituted_graph_is_rejected_before_the_handler() {
    let (world, lowered, inputs) = echo();
    let admission = admit_execution(&world, &lowered).expect("echo admits");
    let mut tampered = lowered.clone();
    tampered.document.run_parameters[0].name = "other".to_owned();
    let mut calls = 0_u32;
    let mut handler = |_: &InvocationRequest| {
        calls += 1;
        InvocationReply::Succeeded {
            output: "should-not-run".to_owned(),
        }
    };
    let error = try_execute_candidate(
        &world,
        &admission,
        &tampered,
        "binding-echo",
        &inputs,
        &mut handler,
    )
    .expect_err("tampered graph");
    assert_eq!(error.code(), "graph_tampered");
    assert_eq!(calls, 0);
}

#[test]
fn replaced_component_pin_is_rejected_before_the_handler() {
    let (world, lowered, inputs) = echo();
    let admission = admit_execution(&world, &lowered).expect("echo admits");
    let mut replaced = lowered.clone();
    replaced.document.contracts[0].digest.hex = "f".repeat(64);
    let mut calls = 0_u32;
    let mut handler = |_: &InvocationRequest| {
        calls += 1;
        InvocationReply::Succeeded {
            output: "should-not-run".to_owned(),
        }
    };
    let error = try_execute_candidate(
        &world,
        &admission,
        &replaced,
        "binding-echo",
        &inputs,
        &mut handler,
    )
    .expect_err("replaced component");
    assert_eq!(error.code(), "component_replaced");
    assert_eq!(calls, 0);
}

#[test]
fn wrong_missing_and_latest_versions_are_rejected() {
    let (world, lowered, inputs) = echo();
    let admission = admit_execution(&world, &lowered).expect("echo admits");
    let mut calls = 0_u32;
    let mut handler = |_: &InvocationRequest| {
        calls += 1;
        InvocationReply::Succeeded {
            output: "should-not-run".to_owned(),
        }
    };
    let mut reject = |semantics: &str, reducer: &str, attempts: u32| {
        try_execute_with_version(
            &world,
            &admission,
            semantics,
            reducer,
            attempts,
            "binding-echo",
            &inputs,
            &mut handler,
        )
        .expect_err("version")
        .code()
        .to_owned()
    };
    assert_eq!(
        reject("latest", REDUCER_CLOSURE_REVISION, 2),
        "semantics_version_rejected"
    );
    assert_eq!(
        reject("", REDUCER_CLOSURE_REVISION, 2),
        "semantics_version_rejected"
    );
    assert_eq!(
        reject(
            "agentflow.root-export-checker@7",
            REDUCER_CLOSURE_REVISION,
            2
        ),
        "semantics_version_rejected"
    );
    assert_eq!(
        reject(admission.semantics_version(), "latest", 2),
        "reducer_revision_rejected"
    );
    assert_eq!(
        reject(admission.semantics_version(), "", 2),
        "reducer_revision_rejected"
    );
    assert_eq!(
        reject(
            admission.semantics_version(),
            "reference-reducer-closure@2",
            2
        ),
        "reducer_revision_rejected"
    );
    assert_eq!(
        reject(admission.semantics_version(), REDUCER_CLOSURE_REVISION, 1),
        "execution_profile_rejected"
    );
    assert_eq!(calls, 0);
    let report = try_execute_with_version(
        &world,
        &admission,
        admission.semantics_version(),
        REDUCER_CLOSURE_REVISION,
        admission.max_task_attempts(),
        "binding-echo",
        &inputs,
        &mut echo_handler,
    )
    .expect("sealed version still runs");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
}

#[test]
fn mistyped_and_undeclared_inputs_are_rejected() {
    let (world, lowered, _) = echo();
    let admission = admit_execution(&world, &lowered).expect("echo admits");
    let mut typed = BTreeMap::new();
    typed.insert("topic".to_owned(), RunValue::Integer(7));
    let error = admit_run_inputs(&admission, &typed).expect_err("integer topic");
    assert_eq!(error.code(), "input_type_mismatch");
    typed.insert("topic".to_owned(), RunValue::Boolean(true));
    assert_eq!(
        admit_run_inputs(&admission, &typed)
            .expect_err("bool topic")
            .code(),
        "input_type_mismatch"
    );
    typed.insert("topic".to_owned(), RunValue::String("tide".to_owned()));
    typed.insert("extra".to_owned(), RunValue::String("no".to_owned()));
    assert_eq!(
        admit_run_inputs(&admission, &typed)
            .expect_err("extra input")
            .code(),
        "undeclared_run_input"
    );
    typed.remove("topic");
    typed.remove("extra");
    assert_eq!(
        admit_run_inputs(&admission, &typed)
            .expect_err("missing topic")
            .code(),
        "missing_run_input"
    );
}

#[test]
fn uncompiled_graph_never_reaches_the_handler() {
    let (_, lowered, _) = echo();
    let mut calls = 0_u32;
    let mut handler = |_: &InvocationRequest| {
        calls += 1;
        InvocationReply::Succeeded {
            output: "should-not-run".to_owned(),
        }
    };
    let error = try_execute_uncompiled(&lowered, &mut handler).expect_err("uncompiled");
    assert_eq!(error.code(), "uncompiled_execution_refused");
    assert_eq!(calls, 0);
}
