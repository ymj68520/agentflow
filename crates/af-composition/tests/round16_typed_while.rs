//! Round 16 typed native WHILE guards and exact iteration observation.
//! New target: it may be run as a whole; no existing target is swept.

use std::collections::BTreeMap;

use af_composition::context_compose::{StateExpr, StateValue};
use af_composition::user_harness::assemble_user_harness;
use af_composition::{
    CompileWorld, IterationAccounting, RunReport, RunRepository, WorkflowDocument, observe_budget,
    parse_state_expr_json, state_expr_json,
};
use serde_json::{Value, json};

fn assemble(document: &Value) -> WorkflowDocument {
    let assembled = assemble_user_harness(&document.to_string()).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow")
}

fn run(document: &WorkflowDocument, inputs: &[(&str, &str)], run_id: &str) -> RunReport {
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let inputs = inputs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    let handle = repo
        .run_document(document, &inputs, Some(run_id))
        .unwrap_or_else(|error| panic!("run {run_id}: {error}"));
    repo.report(&handle.run_id).expect("report").clone()
}

fn bool_document(initial: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("typed-bool-{initial}"),
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            {"id": "dummy", "kind": "input", "name": "dummy", "value_type": "string"},
            {"id": "flip", "kind": "tool", "component": "state-not", "behavior": "state_not", "version": "1.0.0"},
            {
                "id": "loop", "kind": "bounded_while", "body": "flip",
                "max_iterations": 4, "initial_carry": initial,
                "continue_token": "unused", "carry_type": "bool",
                "guard": {"port": "local"}
            }
        ],
        "edges": [
            {"from": "dummy", "from_port": "out", "to": "flip", "to_port": "in"},
            {"from": "loop", "from_port": "local", "to": "flip", "to_port": "flag"}
        ]
    })
}

#[test]
fn bool_carry_uses_a_pure_body_and_initial_false_has_zero_calls() {
    let once = assemble(&bool_document("true"));
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(
            &once,
            &BTreeMap::from([("dummy".to_owned(), "unused".to_owned())]),
            Some("typed-bool-once"),
        )
        .expect("typed bool run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(report.invocations.len(), 1, "{:?}", report.invocations);
    assert_eq!(
        report.invocations[0].inputs.get("flag").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        report.invocations[0].handler_output.as_deref(),
        Some("false")
    );
    let accounting = repo
        .iteration_accounting(&handle.run_id)
        .expect("accounting");
    assert_eq!(accounting.mode, "POST_HOC_OBSERVATION");
    assert_eq!(accounting.entered(), 1);
    assert_eq!(accounting.guard_evaluations, 2);
    assert_eq!(accounting.successful_retirements, 1);
    assert_eq!(accounting.terminal_leaf_invocations, 1);
    assert_eq!(accounting.entries[0].iteration, 0);
    assert!(accounting.entries[0].loop_occurrence.starts_with("op"));
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);

    let zero = run(
        &assemble(&bool_document("false")),
        &[("dummy", "unused")],
        "typed-bool-zero",
    );
    assert_eq!(zero.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(zero.invocations.is_empty(), "{:?}", zero.invocations);
}

#[test]
fn observation_and_typed_carry_guard_stop_the_native_while() {
    let guard = json!({"not": {"eq": [
        {"port": "local"},
        {"literal": {"type": "string", "value": "stop"}}
    ]}});
    let document = assemble(&json!({
        "format": "agentflow.user-harness.experimental",
        "id": "typed-observation-loop",
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            {"id": "ctx", "kind": "context", "component": "typed-ctx", "behavior": "join", "prefix": "ctx", "version": "1.0.0"},
            {"id": "model", "kind": "model", "component": "typed-model", "behavior": "react_model", "prefix": "search", "version": "1.0.0"},
            {"id": "parser", "kind": "parser", "component": "typed-parser", "behavior": "react_parser", "version": "1.0.0"},
            {"id": "tool", "kind": "tool", "component": "typed-tool", "behavior": "react_tool", "tool_catalog": ["search"], "version": "1.0.0"},
            {"id": "halt", "kind": "tool", "component": "typed-halt", "behavior": "prompt", "prefix": "stop", "version": "1.0.0"},
            {"id": "action", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "tool"}, {"ordinal": 2, "child": "halt"}
            ]},
            {"id": "round", "kind": "sequence", "children": ["ctx", "model", "parser", "action"]},
            {
                "id": "loop", "kind": "bounded_while", "body": "round",
                "max_iterations": 4, "initial_carry": "go",
                "continue_token": "unused", "guard": guard
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "ctx", "to_port": "in"},
            {"from": "loop", "from_port": "local", "to": "model", "to_port": "in"},
            {"from": "ctx", "from_port": "out", "to": "model", "to_port": "context"},
            {"from": "model", "from_port": "out", "to": "parser", "to_port": "in"},
            {"from": "parser", "from_port": "code", "to": "action", "to_port": "selector"},
            {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "halt", "to_port": "in"}
        ]
    }));
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&document, &BTreeMap::new(), Some("typed-observation-loop"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("succeeded"),
        "{:?}",
        report.invocations
    );
    assert_eq!(report.invocations.len(), 8, "{:?}", report.invocations);
    assert!(report.invocations.iter().any(|call| {
        call.node_id == "model"
            && call
                .handler_output
                .as_deref()
                .is_some_and(|out| out.contains("final"))
    }));
    let trace = repo.iterate_turn(&handle.run_id).expect("trace");
    let frame = trace
        .instances
        .iter()
        .find(|row| row.opcode == "iterate")
        .expect("while");
    assert_eq!(frame.guard_history, vec!["0:true", "1:true", "2:false"]);
    assert!(frame.carry.iter().any(|slot| slot.contains("stop")));
    let accounting = IterationAccounting::from_trace(&trace).expect("accounting");
    assert_eq!(accounting.entered(), 2);
    assert_eq!(accounting.guard_evaluations, 3);
    assert_eq!(accounting.successful_retirements, 2);
    assert_eq!(accounting.terminal_leaf_invocations, 8);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
}

#[test]
fn sibling_and_nested_loops_do_not_merge_iteration_identity() {
    let nested = assemble(&json!({
        "format": "agentflow.user-harness.experimental",
        "id": "typed-nested-accounting",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "step", "kind": "tool", "component": "nested-step", "behavior": "prefix", "prefix": "stop", "version": "1.0.0"},
            {"id": "inner", "kind": "bounded_while", "body": "step", "max_iterations": 2,
             "initial_carry": "go", "continue_token": "unused",
             "guard": {"eq": [{"port": "local"}, {"literal": {"type": "string", "value": "go"}}]}},
            {"id": "outer", "kind": "foreach", "items": ["a", "b"], "body": "inner"}
        ],
        "edges": [{"from": "outer", "from_port": "item", "to": "step", "to_port": "in"}]
    }));
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&nested, &BTreeMap::new(), Some("typed-nested-accounting"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report").clone();
    let budget = observe_budget(
        8,
        &report,
        &repo.instances(&handle.run_id).expect("instances"),
    );
    let accounting = repo
        .iteration_accounting(&handle.run_id)
        .expect("accounting");
    assert_eq!(report.invocations.len(), 2);
    assert_eq!(
        accounting.entered(),
        4,
        "two outer items plus two inner while entries: {accounting:?}"
    );
    assert_eq!(accounting.guard_evaluations, 4);
    // AF-B19: the exact `(loop occurrence, iteration)` set is the budget
    // observation, so nested/sibling identities no longer merge.
    assert_eq!(budget.loop_iterations, accounting.entered());
    let inner: Vec<_> = accounting
        .entries
        .iter()
        .filter(|entry| entry.loop_occurrence.contains("iter."))
        .collect();
    assert_eq!(inner.len(), 2);
    assert_ne!(inner[0].loop_occurrence, inner[1].loop_occurrence);

    let siblings = assemble(&json!({
        "format": "agentflow.user-harness.experimental",
        "id": "typed-sibling-accounting",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "left-step", "kind": "tool", "component": "left-step", "behavior": "prompt", "prefix": "stop", "version": "1.0.0"},
            {"id": "right-step", "kind": "tool", "component": "right-step", "behavior": "prompt", "prefix": "stop", "version": "1.0.0"},
            {"id": "left", "kind": "bounded_while", "body": "left-step", "max_iterations": 2,
             "initial_carry": "go", "continue_token": "go"},
            {"id": "right", "kind": "bounded_while", "body": "right-step", "max_iterations": 2,
             "initial_carry": "go", "continue_token": "go"},
            {"id": "main", "kind": "sequence", "children": ["left", "right"]}
        ],
        "edges": [
            {"from": "left", "from_port": "local", "to": "left-step", "to_port": "in"},
            {"from": "right", "from_port": "local", "to": "right-step", "to_port": "in"}
        ]
    }));
    let mut sibling_repo = RunRepository::new(CompileWorld::load().expect("world"));
    let sibling_handle = sibling_repo
        .run_document(
            &siblings,
            &BTreeMap::new(),
            Some("typed-sibling-accounting"),
        )
        .expect("sibling run");
    assert_eq!(
        sibling_repo
            .report(&sibling_handle.run_id)
            .expect("report")
            .invocations
            .len(),
        2
    );
    let sibling_accounting = sibling_repo
        .iteration_accounting(&sibling_handle.run_id)
        .expect("sibling accounting");
    assert_eq!(sibling_accounting.entered(), 2);
    assert_eq!(sibling_accounting.guard_evaluations, 4);
    assert_ne!(
        sibling_accounting.entries[0].loop_occurrence,
        sibling_accounting.entries[1].loop_occurrence
    );
}

#[test]
fn cap_exhaustion_and_cancel_keep_exact_entered_counts() {
    let document = assemble(&json!({
        "format": "agentflow.user-harness.experimental",
        "id": "typed-cap-cancel",
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            {"id": "echo", "kind": "tool", "component": "typed-echo", "behavior": "echo", "version": "1.0.0"},
            {"id": "loop", "kind": "bounded_while", "body": "echo", "max_iterations": 4,
             "initial_carry": "go", "continue_token": "go",
             "guard": {"eq": [{"port": "local"}, {"literal": {"type": "string", "value": "go"}}]}}
        ],
        "edges": [{"from": "loop", "from_port": "local", "to": "echo", "to_port": "in"}]
    }));
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .prepare_run(&document, &BTreeMap::new(), Some("typed-cap-cancel"))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    for _ in 0..24 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        let done = repo
            .iterate_turn(&handle.run_id)
            .expect("trace")
            .instances
            .iter()
            .any(|row| row.opcode == "invoke" && row.lifecycle == "terminal");
        if done || view.terminal.is_some() {
            break;
        }
    }
    let cancelled = repo.cancel_run(&handle.run_id).expect("cancel");
    assert_eq!(cancelled.terminal.as_deref(), Some("cancelled"));
    let accounting = repo
        .iteration_accounting(&handle.run_id)
        .expect("accounting");
    assert_eq!(
        accounting.entered(),
        2,
        "cancel admitted a second iteration but no second business call: {accounting:?}"
    );
    assert_eq!(
        accounting.terminal_leaf_invocations, 2,
        "the cancelled second INVOKE occurrence is terminal but has no handler completion"
    );
    assert_eq!(accounting.successful_retirements, 1);
    assert_eq!(
        repo.report(&handle.run_id)
            .expect("report")
            .invocations
            .len(),
        1
    );

    let capped = assemble(&json!({
        "format": "agentflow.user-harness.experimental",
        "id": "typed-cap-exhaustion", "version": "1.0.0", "root": "loop",
        "nodes": [
            {"id": "echo", "kind": "tool", "component": "cap-echo", "behavior": "echo", "version": "1.0.0"},
            {"id": "loop", "kind": "bounded_while", "body": "echo", "max_iterations": 2,
             "initial_carry": "go", "continue_token": "unused", "guard": {"literal": {"type": "bool", "value": true}}}
        ],
        "edges": [{"from": "loop", "from_port": "local", "to": "echo", "to_port": "in"}]
    }));
    let mut capped_repo = RunRepository::new(CompileWorld::load().expect("world"));
    let capped_handle = capped_repo
        .run_document(&capped, &BTreeMap::new(), Some("typed-cap-exhaustion"))
        .expect("cap run");
    assert_eq!(
        capped_repo
            .report(&capped_handle.run_id)
            .expect("report")
            .workflow_outcome
            .as_deref(),
        Some("succeeded")
    );
    let accounting = capped_repo
        .iteration_accounting(&capped_handle.run_id)
        .expect("accounting");
    assert_eq!(accounting.entered(), 2);
    assert_eq!(
        accounting.guard_evaluations, 2,
        "cap exhaustion adds no extra guard"
    );
    assert_eq!(accounting.successful_retirements, 2);
}

#[test]
fn wrong_guard_types_and_unsupported_collection_operations_fail_closed() {
    let mut wrong = bool_document("true");
    wrong["nodes"]
        .as_array_mut()
        .expect("nodes")
        .iter_mut()
        .find(|node| node["id"] == "loop")
        .expect("loop")["guard"] = json!({
        "eq": [{"port": "local"}, {"literal": {"type": "string", "value": "true"}}]
    });
    let document = assemble(&wrong);
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let error = repo
        .run_document(
            &document,
            &BTreeMap::from([("dummy".to_owned(), "unused".to_owned())]),
            Some("typed-wrong-types"),
        )
        .expect_err("bool == string must fail");
    assert_eq!(error.code(), "while_guard_type_rejected");

    let field = StateExpr::Field(
        Box::new(StateExpr::Port("local".to_owned())),
        "done".to_owned(),
    );
    let mut unsupported = bool_document("true");
    unsupported["nodes"]
        .as_array_mut()
        .expect("nodes")
        .iter_mut()
        .find(|node| node["id"] == "loop")
        .expect("loop")["guard"] = state_expr_json(&field);
    let error = repo
        .run_document(
            &assemble(&unsupported),
            &BTreeMap::from([("dummy".to_owned(), "unused".to_owned())]),
            Some("typed-unsupported-field"),
        )
        .expect_err("field is not a native guard operation");
    assert_eq!(error.code(), "while_guard_rejected");
}

#[test]
fn guard_json_roundtrip_is_typed_bounded_and_duplicate_free() {
    let expression = StateExpr::And(
        Box::new(StateExpr::Equals(
            Box::new(StateExpr::Port("observation".to_owned())),
            Box::new(StateExpr::Literal(StateValue::String(
                "ready=是\n✓".to_owned(),
            ))),
        )),
        Box::new(StateExpr::Not(Box::new(StateExpr::Port(
            "guard".to_owned(),
        )))),
    );
    let encoded = state_expr_json(&expression);
    assert_eq!(
        parse_state_expr_json(&encoded).expect("roundtrip"),
        expression
    );
    assert!(parse_state_expr_json(&json!({"eq": [{"port": "guard"}], "unknown": true})).is_err());
    assert!(parse_state_expr_json(&json!({"literal": {"type": "bool", "value": "true"}})).is_err());
    let mut nested = json!({"port": "guard"});
    for _ in 0..64 {
        nested = json!({"not": nested});
    }
    assert_eq!(
        parse_state_expr_json(&nested)
            .expect_err("depth cap")
            .code(),
        "state_expr_rejected"
    );

    let zero_business = af_composition::IterateTurnTrace {
        workflow_outcome: None,
        commands: Vec::new(),
        consumed_facts: Vec::new(),
        instances: vec![af_composition::OccurrenceTurnRow {
            occurrence: "op9:branch.1".to_owned(),
            parent: None,
            opcode: "iterate",
            lifecycle: "active",
            outcome: None,
            cancel_requested: false,
            active: vec![0],
            next_index: Some(0),
            retired: Vec::new(),
            source_snapshot: None,
            carry: Vec::new(),
            guard_history: vec!["0:true".to_owned()],
            failure_latched: None,
        }],
    };
    let observed =
        IterationAccounting::from_trace(&zero_business).expect("zero-business projection");
    assert_eq!(observed.entered(), 1);
    assert_eq!(observed.terminal_leaf_invocations, 0);
}

#[test]
fn failed_iteration_is_entered_but_not_successfully_retired() {
    let document = assemble(&json!({
        "format": "agentflow.user-harness.experimental", "id": "typed-failed-iteration", "version": "1.0.0", "root": "loop",
        "nodes": [
            {"id": "fail", "kind": "tool", "component": "typed-fail", "behavior": "fail", "version": "1.0.0"},
            {"id": "loop", "kind": "bounded_while", "body": "fail", "max_iterations": 2,
             "initial_carry": "go", "continue_token": "unused", "guard": {"literal": {"type": "bool", "value": true}}}
        ],
        "edges": [{"from": "loop", "from_port": "local", "to": "fail", "to_port": "in"}]
    }));
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .run_document(&document, &BTreeMap::new(), Some("typed-failed-iteration"))
        .expect("failed terminal run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(report.invocations.len(), 1);
    let accounting = repo
        .iteration_accounting(&handle.run_id)
        .expect("accounting");
    assert_eq!(accounting.entered(), 1);
    assert_eq!(accounting.guard_evaluations, 1);
    assert_eq!(accounting.successful_retirements, 0);
    assert_eq!(accounting.terminal_leaf_invocations, 1);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
}

#[test]
fn real_empty_control_body_enters_once_with_zero_leaf_invocations() {
    let document = assemble(&json!({
        "format": "agentflow.user-harness.experimental", "id": "real-empty-control-body", "version": "1.0.0", "root": "outer",
        "nodes": [
            {"id": "unused", "kind": "tool", "component": "never-called", "behavior": "echo", "version": "1.0.0"},
            {"id": "inner", "kind": "bounded_while", "body": "unused", "max_iterations": 2,
             "initial_carry": "stop", "continue_token": "unused", "guard": {"literal": {"type": "bool", "value": false}}},
            {"id": "outer", "kind": "bounded_while", "body": "inner", "max_iterations": 2,
             "initial_carry": "go", "continue_token": "unused",
             "guard": {"eq": [{"port": "local"}, {"literal": {"type": "string", "value": "go"}}]}}
        ],
        "edges": [{"from": "inner", "from_port": "local", "to": "unused", "to_port": "in"}]
    }));
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    let handle = repo
        .prepare_run(&document, &BTreeMap::new(), Some("real-empty-control-body"))
        .expect("prepare empty control body");
    repo.start_driver(&handle.run_id).expect("start");
    for _ in 0..64 {
        let view = repo.advance_run(&handle.run_id, 1).unwrap_or_else(|error| {
            let trace = repo.iterate_turn(&handle.run_id);
            panic!("empty control advance: {error}; trace={trace:?}");
        });
        if view.terminal.is_some() {
            break;
        }
    }
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.invocations.is_empty(), "{:?}", report.invocations);
    let trace = repo.iterate_turn(&handle.run_id).expect("trace");
    let guards = trace
        .instances
        .iter()
        .filter(|row| row.opcode == "iterate")
        .map(|row| row.guard_history.clone())
        .collect::<Vec<_>>();
    assert!(guards.contains(&vec!["0:true".to_owned(), "1:false".to_owned()]));
    assert!(guards.contains(&vec!["0:false".to_owned()]));
    assert!(trace.instances.iter().all(|row| row.opcode != "invoke"));
    let accounting = IterationAccounting::from_trace(&trace).expect("accounting");
    assert_eq!(accounting.entered(), 1);
    assert_eq!(accounting.guard_evaluations, 3);
    assert_eq!(accounting.terminal_leaf_invocations, 0);
    assert_eq!(accounting.successful_retirements, 1);
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    println!(
        "EMPTY_CONTROL_BODY live={} replay={} entered={} guards={} leaves={} retired={}",
        report.live_projection_hex,
        report.replay_projection_hex,
        accounting.entered(),
        accounting.guard_evaluations,
        accounting.terminal_leaf_invocations,
        accounting.successful_retirements
    );
}
