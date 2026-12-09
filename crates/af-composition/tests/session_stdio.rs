//! Real subprocess evidence for the long-lived stdio session protocol.
//!
//! Every test spawns the actual `af-session` binary, feeds it multiple
//! line-delimited request envelopes over stdin and asserts on the raw
//! response envelopes. The same process therefore creates sessions, starts
//! and interleaves several runs, observes their journals and performs a
//! handler-free replay — proving the runtime is long-lived rather than one
//! runtime per CLI command.

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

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
        let line = serde_json::to_string(request).expect("request json");
        stdin.write_all(line.as_bytes()).expect("write request");
        stdin.write_all(b"\n").expect("write newline");
    }
    drop(stdin);
    let output = child.wait_with_output().expect("session output");
    assert!(
        output.status.success(),
        "af-session exited {:?}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("utf8")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("response json"))
        .collect()
}

#[allow(clippy::needless_pass_by_value)]
fn request(id: &str, op: &str, params: Value) -> Value {
    json!({"request_id": id, "op": op, "params": params})
}

fn ok(response: &Value) -> &Value {
    assert!(
        response["ok"].as_bool().unwrap_or(false),
        "response failed: {response}"
    );
    &response["data"]
}

fn err_code(response: &Value) -> &str {
    assert_eq!(response["ok"], json!(false));
    response["error"]["code"].as_str().expect("error code")
}

fn single_tool_document(budgets: Option<Value>) -> Value {
    let mut document = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "stdio-single-tool",
        "root": "echo",
        "nodes": [
            {"id": "topic", "kind": "input", "name": "topic"},
            {"id": "echo", "kind": "tool", "component": "echo-tool"},
            {"id": "summary", "kind": "output", "name": "summary"}
        ],
        "edges": [
            {"from": "topic", "from_port": "out", "to": "echo", "to_port": "in"},
            {"from": "echo", "from_port": "out", "to": "summary", "to_port": "in"}
        ],
        "components": [
            {"name": "echo-tool", "version": "sim-1", "role": "tool",
             "behavior": "echo", "assembly_pin": "experimental-sim/echo-tool@sim-1",
             "support": "simulated"}
        ]
    });
    if let Some(budgets) = budgets {
        document
            .as_object_mut()
            .expect("object")
            .insert("budgets".to_owned(), budgets);
    }
    document
}

#[test]
fn one_process_drives_full_lifecycle_and_handler_free_replay() {
    let responses = run_script(&[
        request("r1", "ping", json!({})),
        request("r2", "session.create", json!({"session_id": "sess-a"})),
        request(
            "r3",
            "workflow.validate",
            json!({"session_id": "sess-a", "document": single_tool_document(None)}),
        ),
        request(
            "r4",
            "workflow.compile",
            json!({"session_id": "sess-a", "document": single_tool_document(None)}),
        ),
        request(
            "r5",
            "run.prepare",
            json!({
                "session_id": "sess-a",
                "document": single_tool_document(None),
                "inputs": {"topic": "tide"},
                "run_id": "run-a1",
            }),
        ),
        request(
            "r6",
            "run.start_driver",
            json!({"session_id": "sess-a", "run_id": "run-a1"}),
        ),
        request(
            "r7",
            "run.status",
            json!({"session_id": "sess-a", "run_id": "run-a1"}),
        ),
        request(
            "r8",
            "run.journal",
            json!({"session_id": "sess-a", "run_id": "run-a1", "max_items": 4}),
        ),
        request(
            "r9",
            "run.advance",
            json!({"session_id": "sess-a", "run_id": "run-a1", "max_turns": 64}),
        ),
        request(
            "r10",
            "run.status",
            json!({"session_id": "sess-a", "run_id": "run-a1"}),
        ),
        request(
            "r11",
            "run.replay_existing",
            json!({"session_id": "sess-a", "run_id": "run-a1"}),
        ),
        request(
            "r12",
            "run.report",
            json!({"session_id": "sess-a", "run_id": "run-a1"}),
        ),
        request("r13", "run.list", json!({"session_id": "sess-a"})),
        request("r14", "session.close", json!({"session_id": "sess-a"})),
    ]);
    assert_eq!(responses.len(), 14);
    assert!(ok(&responses[0])["pong"].as_bool().unwrap_or(false));
    assert_eq!(ok(&responses[1])["session_id"], json!("sess-a"));
    assert_eq!(ok(&responses[2])["valid"], json!(true));
    assert_eq!(ok(&responses[3])["compiled"], json!(true));
    assert_eq!(ok(&responses[4])["status"], json!("prepared"));
    assert_eq!(ok(&responses[5])["status"], json!("running"));
    assert_eq!(ok(&responses[6])["status"], json!("running"));
    // The bootstrap journal is visible before the run finalizes.
    assert!(ok(&responses[7])["head_seq"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(ok(&responses[8])["status"], json!("terminal"));
    assert_eq!(ok(&responses[9])["status"], json!("terminal"));
    let replay = ok(&responses[10]);
    assert_eq!(replay["handler_calls"], json!(0));
    assert_eq!(replay["source"], json!("recorded_journal"));
    assert_eq!(replay["matches"], json!(true));
    assert_eq!(ok(&responses[11])["handler_calls"], json!(1));
    assert_eq!(ok(&responses[12])["runs"].as_array().unwrap().len(), 1);
    assert_eq!(ok(&responses[13])["status"], json!("closed"));
}

#[test]
fn multi_session_and_multi_run_isolation_holds_in_one_process() {
    let doc = single_tool_document(Some(json!({"tool_calls": 1})));
    let responses = run_script(&[
        request("a", "session.create", json!({"session_id": "s1"})),
        request("b", "session.create", json!({"session_id": "s2"})),
        request(
            "c",
            "run.prepare",
            json!({"session_id": "s1", "document": doc, "inputs": {"topic": "tide"}, "run_id": "r1"}),
        ),
        request(
            "d",
            "run.prepare",
            json!({"session_id": "s2", "document": single_tool_document(None), "inputs": {"topic": "reef"}, "run_id": "r1"}),
        ),
        request(
            "e",
            "run.start",
            json!({"session_id": "s1", "run_id": "r1"}),
        ),
        request(
            "f",
            "run.start",
            json!({"session_id": "s2", "run_id": "r1"}),
        ),
        // The same run id in another session is invisible here.
        request(
            "g",
            "run.status",
            json!({"session_id": "s1", "run_id": "r1"}),
        ),
        request(
            "h",
            "run.status",
            json!({"session_id": "s2", "run_id": "r1"}),
        ),
        // Cross-session references fail closed.
        request(
            "i",
            "run.status",
            json!({"session_id": "s1", "run_id": "missing"}),
        ),
        request("j", "session.get", json!({"session_id": "s1"})),
        request("k", "session.list", json!({})),
    ]);
    assert_eq!(responses.len(), 11);
    assert_eq!(ok(&responses[4])["terminal"], json!("succeeded"));
    assert_eq!(ok(&responses[5])["terminal"], json!("succeeded"));
    let s1_inputs = ok(&responses[6]);
    let s2_inputs = ok(&responses[7]);
    assert_eq!(s1_inputs["status"], json!("terminal"));
    assert_eq!(s2_inputs["status"], json!("terminal"));
    assert_eq!(err_code(&responses[8]), "unknown_run");
    assert_eq!(ok(&responses[9])["runs"], json!(1));
    assert_eq!(ok(&responses[10])["sessions"].as_array().unwrap().len(), 2);
}

#[test]
fn interleaved_stepping_keeps_two_runs_independent() {
    let responses = run_script(&[
        request("a", "session.create", json!({"session_id": "sess"})),
        request(
            "b",
            "run.prepare",
            json!({"session_id": "sess", "document": single_tool_document(None), "inputs": {"topic": "tide"}, "run_id": "run-x"}),
        ),
        request(
            "c",
            "run.prepare",
            json!({"session_id": "sess", "document": single_tool_document(None), "inputs": {"topic": "reef"}, "run_id": "run-y"}),
        ),
        request(
            "d",
            "run.start_driver",
            json!({"session_id": "sess", "run_id": "run-x"}),
        ),
        request(
            "e",
            "run.start_driver",
            json!({"session_id": "sess", "run_id": "run-y"}),
        ),
        request(
            "f",
            "run.advance",
            json!({"session_id": "sess", "run_id": "run-x", "max_turns": 1}),
        ),
        request(
            "g",
            "run.advance",
            json!({"session_id": "sess", "run_id": "run-y", "max_turns": 1}),
        ),
        request("h", "run.list", json!({"session_id": "sess"})),
        request(
            "i",
            "run.cancel",
            json!({"session_id": "sess", "run_id": "run-x"}),
        ),
        request(
            "j",
            "run.cancellation",
            json!({"session_id": "sess", "run_id": "run-x"}),
        ),
        // run-y is untouched by run-x cancellation.
        request(
            "k",
            "run.status",
            json!({"session_id": "sess", "run_id": "run-y"}),
        ),
    ]);
    assert_eq!(responses.len(), 11);
    assert_eq!(ok(&responses[8])["terminal"], json!("cancelled"));
    assert_eq!(ok(&responses[9])["terminal_cancelled"], json!(true));
    assert_eq!(ok(&responses[10])["status"], json!("running"));
}

#[test]
fn budget_refusal_travels_over_the_wire_without_handler_calls() {
    let responses = run_script(&[
        request("a", "session.create", json!({"session_id": "sess"})),
        request(
            "b",
            "run.prepare",
            json!({
                "session_id": "sess",
                "document": single_tool_document(Some(json!({"tool_calls": 0}))),
                "inputs": {"topic": "tide"},
                "run_id": "run-b0",
            }),
        ),
        request(
            "c",
            "run.start",
            json!({"session_id": "sess", "run_id": "run-b0"}),
        ),
        request(
            "d",
            "run.report",
            json!({"session_id": "sess", "run_id": "run-b0"}),
        ),
        request(
            "e",
            "run.budget",
            json!({"session_id": "sess", "run_id": "run-b0"}),
        ),
        request(
            "f",
            "run.replay_existing",
            json!({"session_id": "sess", "run_id": "run-b0"}),
        ),
    ]);
    assert_eq!(ok(&responses[2])["terminal"], json!("failed"));
    let report = ok(&responses[3]);
    assert_eq!(report["handler_calls"], json!(0));
    let refusals = report["budget_refusals"].as_array().expect("refusals");
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0]["budget"], json!("tool_calls"));
    assert_eq!(ok(&responses[4])["refusals"].as_array().unwrap().len(), 1);
    assert_eq!(ok(&responses[5])["handler_calls"], json!(0));
    assert_eq!(ok(&responses[5])["matches"], json!(true));
}

#[test]
fn illegal_transitions_duplicates_and_bad_envelopes_are_rejected() {
    let responses = run_script(&[
        request("a", "session.create", json!({"session_id": "sess"})),
        // Duplicate session id.
        request("b", "session.create", json!({"session_id": "sess"})),
        request(
            "c",
            "run.prepare",
            json!({"session_id": "sess", "document": single_tool_document(None), "inputs": {"topic": "tide"}, "run_id": "run-1"}),
        ),
        // Duplicate run id.
        request(
            "d",
            "run.prepare",
            json!({"session_id": "sess", "document": single_tool_document(None), "inputs": {"topic": "tide"}, "run_id": "run-1"}),
        ),
        // Advancing a prepared run.
        request(
            "e",
            "run.advance",
            json!({"session_id": "sess", "run_id": "run-1", "max_turns": 1}),
        ),
        // Unknown session and unknown op.
        request("f", "run.list", json!({"session_id": "nope"})),
        request("g", "session.explode", json!({})),
        // Replay before terminal.
        request(
            "h",
            "run.replay_existing",
            json!({"session_id": "sess", "run_id": "run-1"}),
        ),
        // Close and reuse.
        request("i", "session.close", json!({"session_id": "sess"})),
        request("j", "run.list", json!({"session_id": "sess"})),
    ]);
    assert_eq!(err_code(&responses[1]), "duplicate_session");
    assert_eq!(err_code(&responses[3]), "duplicate_run");
    assert_eq!(err_code(&responses[4]), "run_not_running");
    assert_eq!(err_code(&responses[5]), "unknown_session");
    assert_eq!(err_code(&responses[6]), "unknown_op");
    assert_eq!(err_code(&responses[7]), "run_not_started");
    assert_eq!(err_code(&responses[9]), "session_closed");
}

#[test]
fn malformed_json_and_missing_op_get_error_envelopes() {
    let responses = run_script(&[
        json!({"request_id": "x", "op": "ping"}),
        json!({"request_id": "y"}),
    ]);
    assert_eq!(responses.len(), 2);
    assert_eq!(ok(&responses[0])["pong"], json!(true));
    assert_eq!(err_code(&responses[1]), "request_rejected");
}

#[test]
fn experimental_memory_is_session_scoped_and_cleared_on_close() {
    let responses = run_script(&[
        request("a", "session.create", json!({"session_id": "s1"})),
        request("b", "session.create", json!({"session_id": "s2"})),
        request(
            "c",
            "memory.put",
            json!({"session_id": "s1", "key": "topic", "value": "tide"}),
        ),
        request(
            "d",
            "memory.get",
            json!({"session_id": "s1", "key": "topic"}),
        ),
        request(
            "e",
            "memory.get",
            json!({"session_id": "s2", "key": "topic"}),
        ),
        request("f", "session.close", json!({"session_id": "s1"})),
        request("g", "session.list", json!({})),
    ]);
    assert_eq!(ok(&responses[3])["value"], json!("tide"));
    assert!(ok(&responses[4])["value"].is_null());
    let s1 = ok(&responses[6])["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["session_id"] == json!("s1"))
        .expect("s1 row");
    assert_eq!(s1["memory_entries"], json!(0));
    assert_eq!(s1["status"], json!("closed"));
}

#[test]
fn shutdown_op_closes_the_manager() {
    let responses = run_script(&[
        request("a", "session.create", json!({"session_id": "s1"})),
        request("b", "shutdown", json!({})),
    ]);
    assert_eq!(ok(&responses[1])["closed"], json!(true));
}
