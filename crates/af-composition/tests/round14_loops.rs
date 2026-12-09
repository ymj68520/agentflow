//! Round 14 loop closure. New target: may be run as a whole.
//! It does not sweep the workspace.

use af_composition::adapter_profile::{profile_from_value, seal_profiles};
use af_composition::user_harness::assemble_user_harness;
use af_composition::{CompileWorld, RunRepository, WorkflowDocument, example_adapter_registry};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn workflow(document: Value) -> String {
    let assembled = assemble_user_harness(&document.to_string()).expect("assemble");
    assembled.assembly.to_workflow_json()
}

fn drive(document: Value, run_id: &str) -> (Option<String>, Vec<String>, u32) {
    let parsed = WorkflowDocument::parse(&workflow(document)).expect("parse");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .prepare_run(&parsed, &BTreeMap::new(), Some(run_id))
        .expect("prepare");
    repo.start_driver(&handle.run_id).expect("start");
    let mut terminal = None;
    let mut turns = 0u32;
    for _ in 0..48 {
        let view = repo.advance_run(&handle.run_id, 1).expect("advance");
        turns += u32::try_from(view.turns_driven).unwrap_or(u32::MAX);
        if view.terminal.is_some() {
            terminal = view.terminal;
            break;
        }
        if view.turns_driven == 0 {
            break;
        }
    }
    let report = repo.report(&handle.run_id);
    let calls = report
        .ok()
        .map(|report| {
            report
                .invocations
                .iter()
                .filter_map(|call| call.inputs.get("in").cloned())
                .collect()
        })
        .unwrap_or_default();
    (terminal, calls, turns)
}

fn tool(id: &str, behavior: &str, prefix: &str) -> Value {
    json!({
        "id": id,
        "kind": "tool",
        "component": format!("{id}-comp"),
        "behavior": behavior,
        "prefix": prefix,
        "version": "1.0.0"
    })
}

#[test]
fn nested_foreach_reaches_terminal_and_keeps_item_order() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "nested-iterate",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            tool("tool", "echo", ""),
            {"id": "inner", "kind": "foreach", "items": ["1", "2"], "body": "tool"},
            {"id": "outer", "kind": "foreach", "items": ["a", "b"], "body": "inner"}
        ],
        "edges": [
            {"from": "inner", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let (terminal, calls, turns) = drive(document, "nested-iterate");
    assert_eq!(
        terminal.as_deref(),
        Some("succeeded"),
        "turns={turns} calls={calls:?}"
    );
    assert_eq!(
        calls,
        vec!["1", "2", "1", "2"],
        "outer items must not leak into the inner item"
    );
}

#[test]
fn foreach_over_ten_items_calls_each_once_in_index_order() {
    let items: Vec<_> = (0..12).map(|index| index.to_string()).collect();
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "twelve",
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            tool("tool", "echo", ""),
            {"id": "scan", "kind": "foreach", "items": items, "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let (terminal, calls, turns) = drive(document, "twelve-items");
    assert_eq!(
        terminal.as_deref(),
        Some("succeeded"),
        "turns={turns} calls={calls:?}"
    );
    let expected: Vec<_> = (0..12).map(|index| index.to_string()).collect();
    assert_eq!(calls, expected);
}

#[test]
fn empty_foreach_makes_no_business_call() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "empty",
        "version": "1.0.0",
        "root": "scan",
        "nodes": [
            tool("tool", "echo", ""),
            {"id": "scan", "kind": "foreach", "items": [], "body": "tool"}
        ],
        "edges": [
            {"from": "scan", "from_port": "item", "to": "tool", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&document.to_string());
    assert!(
        assembled.is_err(),
        "an empty constant foreach is not a legal loop"
    );
}

#[test]
fn bounded_while_false_guard_makes_no_call_and_prefix_stops_after_one() {
    let stopped = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-false",
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            tool("tool", "echo", ""),
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "tool",
                "max_iterations": 4,
                "initial_carry": "stop",
                "continue_token": "go"
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "tool", "to_port": "in"}
        ]
    });
    let (terminal, calls, turns) = drive(stopped, "while-false");
    assert_eq!(terminal.as_deref(), Some("succeeded"), "turns={turns}");
    assert!(
        calls.is_empty(),
        "false initial guard must not call the body: {calls:?}"
    );

    let once = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-once",
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            tool("tool", "prefix", "pre"),
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "tool",
                "max_iterations": 4,
                "initial_carry": "go",
                "continue_token": "go"
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "tool", "to_port": "in"}
        ]
    });
    let (terminal, calls, turns) = drive(once, "while-once");
    assert_eq!(
        terminal.as_deref(),
        Some("succeeded"),
        "turns={turns} calls={calls:?}"
    );
    assert_eq!(
        calls,
        vec!["go"],
        "the prefixed carry must stop the next guard"
    );
}

#[test]
fn bounded_while_echo_runs_until_the_explicit_cap() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-cap",
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            tool("tool", "echo", ""),
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "tool",
                "max_iterations": 3,
                "initial_carry": "go",
                "continue_token": "go"
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "tool", "to_port": "in"}
        ]
    });
    let (terminal, calls, turns) = drive(document, "while-cap");
    assert_eq!(
        terminal.as_deref(),
        Some("succeeded"),
        "turns={turns} calls={calls:?}"
    );
    assert_eq!(calls, vec!["go", "go", "go"]);
}

#[test]
fn same_profile_id_different_version_is_rejected() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "profile-version",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {
                "id": "left",
                "kind": "model",
                "component": "think",
                "profile": "same",
                "profile_version": "1.0.0",
                "version": "1.0.0"
            },
            {
                "id": "right",
                "kind": "model",
                "component": "think",
                "profile": "same",
                "profile_version": "2.0.0",
                "version": "1.0.0"
            },
            {"id": "main", "kind": "sequence", "children": ["left", "right"]}
        ],
        "edges": []
    });
    let error = assemble_user_harness(&document.to_string()).expect_err("conflict");
    assert_eq!(error.code(), "profile_component_conflict");
}

#[test]
fn identical_profile_binding_is_kept_and_seal_refuses_version_overwrite() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "profile-same",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {
                "id": "left",
                "kind": "model",
                "component": "think",
                "profile": "same",
                "profile_version": "1.0.0",
                "version": "1.0.0"
            },
            {
                "id": "right",
                "kind": "model",
                "component": "think",
                "profile": "same",
                "profile_version": "1.0.0",
                "version": "1.0.0"
            },
            {"id": "main", "kind": "sequence", "children": ["left", "right"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "left", "to_port": "in"},
            {"from": "left", "from_port": "out", "to": "right", "to_port": "in"}
        ]
    });
    let assembled = assemble_user_harness(&document.to_string()).expect("identical binding");
    assert_eq!(assembled.profile_bindings.len(), 1);

    let registry = example_adapter_registry().expect("registry");
    let base = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "same",
        "profile_version": "1.0.0",
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "search"},
        "tool_catalog": ["search", "echo"],
        "tool_call_limit": 1,
        "prompt_template": "task={task}",
        "context_fields": ["task"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": 2,
        "tool_budget": 2
    });
    let mut next = base.clone();
    next["profile_version"] = json!("2.0.0");
    next["config"] = json!({"default_tool": "echo"});
    let mut profiles = af_composition::adapter_profile::ProfileStore::new();
    profiles
        .register(profile_from_value(&base, &registry).expect("v1"))
        .expect("register v1");
    profiles
        .register(profile_from_value(&next, &registry).expect("v2"))
        .expect("register v2");
    let adapters = BTreeMap::from([("think".to_owned(), "react-model".to_owned())]);
    let error = seal_profiles(
        &profiles,
        &registry,
        &[("think", "same", "1.0.0"), ("think", "same", "2.0.0")],
        &adapters,
    )
    .expect_err("overwrite");
    assert_eq!(error.code(), "profile_version_conflict");
}
