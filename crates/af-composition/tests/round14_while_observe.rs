//! Read-only observation of one committed while store.
//! New target. Does not re-run `round14_while_chain`.

use std::path::PathBuf;

use serde_json::{Value, json};

#[test]
fn committed_while_store_shows_true_guard_then_false_after_observation() {
    let document = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "while-observe",
        "version": "1.0.0",
        "root": "loop",
        "nodes": [
            {"id": "model", "kind": "model", "component": "observe-model", "behavior": "prefix", "prefix": "thought", "version": "1.0.0"},
            {"id": "tool", "kind": "tool", "component": "observe-tool", "behavior": "prefix", "prefix": "obs", "version": "1.0.0"},
            {"id": "steps", "kind": "sequence", "children": ["model", "tool"]},
            {
                "id": "loop",
                "kind": "bounded_while",
                "body": "steps",
                "max_iterations": 4,
                "initial_carry": "go",
                "continue_token": "go"
            }
        ],
        "edges": [
            {"from": "loop", "from_port": "local", "to": "model", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"}
        ],
        "budgets": {
            "model_calls": 2,
            "tool_calls": 2,
            "invocations": 4
        }
    });
    let assembled = af_composition::user_harness::assemble_user_harness(&document.to_string())
        .expect("assemble");
    let workflow: Value =
        serde_json::from_str(&assembled.assembly.to_workflow_json()).expect("workflow json");
    assert!(
        assembled.assembly.to_workflow_json().contains("while"),
        "observation target must be IterateBody::While"
    );

    let mut manager = af_composition::SessionManager::load().expect("manager");
    let created = manager.dispatch(&json!({
        "request_id": "c",
        "op": "session.create",
        "params": {"session_id": "while-observe"}
    }));
    assert_eq!(created["ok"], true, "{created}");
    let prepared = manager.dispatch(&json!({
        "request_id": "p",
        "op": "run.prepare",
        "params": {
            "session_id": "while-observe",
            "run_id": "while-observe-run",
            "document": workflow,
            "inputs": {}
        }
    }));
    assert_eq!(prepared["ok"], true, "{prepared}");
    let started = manager.dispatch(&json!({
        "request_id": "s",
        "op": "run.start",
        "params": {"session_id": "while-observe", "run_id": "while-observe-run"}
    }));
    assert_eq!(started["ok"], true, "{started}");
    assert_eq!(started["data"]["terminal"], "succeeded", "{started}");

    let trace = read_trace(&mut manager, &document);
    let again = read_trace(&mut manager, &document);
    assert_eq!(
        again, trace,
        "a second trace must not change the committed store"
    );

    let data = &trace["data"];
    let loops = data["loops"].as_array().expect("loops");
    assert_eq!(loops.len(), 1, "one while frame: {loops:?}");
    let frame = &loops[0];
    let guards = frame["guards"].as_array().expect("guards");
    assert_eq!(
        guards,
        &vec![json!("0:true"), json!("1:false")],
        "first guard must proceed, and the guard after the observation must stop: {frame}"
    );
    let carry = frame["carry"].to_string();
    assert!(
        carry.contains("obs:thought:go"),
        "tool observation must be the committed carry: {carry}"
    );
    assert!(
        !carry.contains("String(\"go\")"),
        "initial carry must not remain after the observation: {carry}"
    );
    assert_eq!(frame["level"], 1, "{frame}");
    let nodes = data["nodes"].as_array().expect("nodes");
    assert_eq!(
        nodes.len(),
        2,
        "stop must not schedule another call: {nodes:?}"
    );
    assert_eq!(nodes[0]["user_node"], "model");
    assert_eq!(nodes[0]["inputs"]["in"], "go");
    assert_eq!(nodes[0]["handler_output"], "thought:go");
    assert_eq!(nodes[1]["user_node"], "tool");
    assert_eq!(nodes[1]["inputs"]["in"], "thought:go");
    assert_eq!(nodes[1]["handler_output"], "obs:thought:go");
    assert_eq!(nodes[1]["attempt"], 1);
    let limits = &data["budget"]["limits"];
    let observed = &data["budget"]["observed"];
    assert_eq!(limits["model_calls"], 2);
    assert_eq!(limits["tool_calls"], 2);
    assert_eq!(limits["invocations"], 4);
    assert_eq!(observed["model_calls"], 1);
    assert_eq!(observed["tool_calls"], 1);
    assert_eq!(observed["invocations"], 2);

    let record = json!({
        "source": "studio.harness.trace",
        "read_only": true,
        "run_id": data["run_id"],
        "terminal": data["terminal"],
        "occurrence": frame["occurrence"],
        "level": frame["level"],
        "iteration_index": [0, 1],
        "guards": frame["guards"],
        "carry": frame["carry"],
        "carries": data["carries"],
        "budget": data["budget"],
        "nodes": data["nodes"],
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/sustainable-collaboration/round14-logs")
        .join("while-observe.json");
    std::fs::write(&path, serde_json::to_string_pretty(&record).expect("json")).expect("write");
    println!("WHILE_OBSERVE {}", record);
}

fn read_trace(manager: &mut af_composition::SessionManager, document: &Value) -> Value {
    let traced = manager.dispatch(&json!({
        "request_id": "t",
        "op": "studio.harness.trace",
        "params": {
            "session_id": "while-observe",
            "run_id": "while-observe-run",
            "document": document
        }
    }));
    assert_eq!(traced["ok"], true, "{traced}");
    traced
}
