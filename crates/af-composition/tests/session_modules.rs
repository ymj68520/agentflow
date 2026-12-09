//! Session protocol coverage for reusable modules, the component registry
//! and harness template instantiation, driven through the real `af-session`
//! stdio subprocess.

use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_af-session");

fn run_script(requests: &[Value]) -> Vec<Value> {
    let mut child = Command::new(BIN)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn af-session");
    let mut stdin = child.stdin.take().expect("stdin");
    for request in requests {
        stdin
            .write_all(serde_json::to_string(request).unwrap().as_bytes())
            .expect("write");
        stdin.write_all(b"\n").expect("newline");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("output");
    assert!(
        output.status.success(),
        "session failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("json"))
        .collect()
}

fn request(id: &str, op: &str, params: &Value) -> Value {
    json!({"request_id": id, "op": op, "params": params})
}

fn module_document() -> Value {
    let path = format!(
        "{}/examples/module-research-writer.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("document json")
}

#[test]
fn harness_templates_catalog_lists_five_templates_and_thirteen_parts() {
    let responses = run_script(&[request("t1", "harness.templates", &json!({}))]);
    assert!(responses[0]["ok"].as_bool().unwrap());
    let data = &responses[0]["data"];
    assert_eq!(data["templates"].as_array().unwrap().len(), 5);
    assert_eq!(data["parts"].as_array().unwrap().len(), 13);
    assert_eq!(
        data["lowering"].as_str(),
        Some("COMPILE_TIME_BOUNDED_UNROLLING")
    );
}

#[test]
fn harness_instantiate_returns_a_runnable_workflow_document() {
    let responses = run_script(&[request(
        "i1",
        "harness.instantiate",
        &json!({"template": "react", "name": "session-react", "rounds": 2}),
    )]);
    assert!(responses[0]["ok"].as_bool().unwrap(), "{responses:?}");
    let document = &responses[0]["data"]["document"];
    assert_eq!(document["format"], "agentflow.workflow.experimental");
    assert!(document["nodes"].is_array());
    assert_eq!(
        document["lowering"],
        json!("COMPILE_TIME_BOUNDED_UNROLLING")
    );
    // The generated document compiles through the authoritative validator.
    let check = run_script(&[request(
        "v1",
        "workflow.validate",
        &json!({"document": document}),
    )]);
    assert!(check[0]["ok"].as_bool().unwrap(), "{check:?}");

    // Unknown templates fail closed.
    let bad = run_script(&[request(
        "i2",
        "harness.instantiate",
        &json!({"template": "nope", "name": "x", "rounds": 1}),
    )]);
    assert_eq!(bad[0]["ok"], json!(false));
    assert_eq!(bad[0]["error"]["code"], json!("unknown_template"));
}

#[test]
fn module_list_expand_and_registry_snapshot_resolve_module_documents() {
    let document = module_document();
    let responses = run_script(&[
        request("m1", "module.list", &json!({"document": document})),
        request("m2", "module.expand", &json!({"document": document})),
        request("r1", "registry.snapshot", &json!({"document": document})),
    ]);
    assert!(responses[0]["ok"].as_bool().unwrap(), "{:?}", responses[0]);
    assert_eq!(
        responses[0]["data"]["modules"][0]["id"],
        json!("research-writer")
    );
    assert_eq!(
        responses[0]["data"]["instances"].as_array().unwrap().len(),
        2
    );

    let expansion = &responses[1]["data"];
    assert_eq!(
        expansion["provenance"]["instances"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(
        expansion["flattened_nodes"]
            .as_u64()
            .is_some_and(|count| count > 0)
    );

    let snapshot = &responses[2]["data"];
    assert!(snapshot["registry_digest"].is_string());
    assert_eq!(snapshot["bindings"].as_array().unwrap().len(), 4);
}
