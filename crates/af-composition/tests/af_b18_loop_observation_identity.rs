//! AF-B18 Loop Observation Identity Closure — dedicated acceptance target.
//!
//! Drives the real compiler, AgentDefinition, sealed Profile and local
//! `local-text-search` adapter through the SessionManager RPC boundary. The
//! defect: in a FOREACH body `m1 Model → t1 Tool → m2 Model`, a later loop
//! occurrence whose task differs from an earlier occurrence but whose tool
//! Observation bytes are identical made m2 return a ToolCall instead of the
//! current Final, while the Run still reported `succeeded`.
//!
//! Every assertion pairs m1/t1/m2 by their actual Occurrence paths (the shared
//! sequence-body prefix), never by invocation-list position, and compares the
//! real m2 context and Final Answer with the real t1 Observation. A Tool output
//! is never accepted as a Model Final merely because the Run succeeded.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use af_composition::SessionManager;
use serde_json::{Value, json};

const LOCAL_TOOLS: &[(&str, &str)] = &[("local-search", "local-text-search@1")];

struct Host {
    manager: SessionManager,
    sequence: u64,
    session: String,
}

impl Host {
    fn load(root: &Path, tag: &str) -> Self {
        let mut manager = SessionManager::load().expect("SessionManager");
        manager.set_project_root(root).expect("project root");
        Self {
            manager,
            sequence: 0,
            session: format!("af-b18-{tag}-{}", std::process::id()),
        }
    }

    fn call(&mut self, op: &str, mut params: Value) -> Result<Value, String> {
        self.sequence += 1;
        params
            .as_object_mut()
            .unwrap_or_else(|| panic!("{op} params must be an object"))
            .insert("session_id".to_owned(), Value::String(self.session.clone()));
        let request = json!({
            "request_id": format!("af-b18-{op}-{}", self.sequence),
            "op": op,
            "params": params,
        });
        let response = self.manager.dispatch(&request);
        if response["ok"] == true {
            Ok(response["data"].clone())
        } else {
            Err(format!(
                "{op}: {}: {}",
                response["error"]["code"].as_str().unwrap_or("unknown"),
                response["error"]["message"].as_str().unwrap_or("")
            ))
        }
    }

    fn ok(&mut self, op: &str, params: Value) -> Value {
        self.call(op, params)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    fn shutdown(&mut self) {
        self.manager.shutdown();
        assert!(self.manager.is_closed());
        let summary = self
            .manager
            .last_shutdown_summary()
            .expect("shutdown summary");
        let worker = &summary["worker_facility"];
        assert!(
            worker.is_null() || worker["fully_shutdown"] == true,
            "Worker must close cleanly: {worker}"
        );
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if !self.manager.is_closed() {
            self.manager.shutdown();
        }
    }
}

fn sandbox(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("agentflow-af-b18-{}-{tag}", std::process::id()));
    if root.exists() {
        assert!(root.is_dir(), "sandbox path must be a directory: {root:?}");
        std::fs::remove_dir_all(&root).expect("remove this test's old sandbox");
    }
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

fn workspace_evidence() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".af-b18-b19-fix/evidence");
    std::fs::create_dir_all(&dir).expect("evidence dir");
    dir
}

fn record(tag: &str, value: &Value) {
    let path = workspace_evidence().join(format!("af-b18-{tag}.json"));
    std::fs::write(&path, serde_json::to_string_pretty(value).expect("json")).expect("write");
}

fn bootstrap(host: &mut Host) {
    host.ok("session.create", json!({}));
    host.ok("agent.registry.bootstrap", json!({}));
    for (adapter_id, operation) in LOCAL_TOOLS {
        host.ok(
            "studio.tool.local.register",
            json!({"adapter_id": adapter_id, "version": "1.0.0", "operation": operation, "result_cap": 16}),
        );
    }
    host.ok(
        "studio.effect.enable",
        json!({"mode": "automatic", "capacity": 4}),
    );
    host.ok("studio.worker.enable", json!({}));
}

fn bindings_of(assembly: &Value) -> Vec<Value> {
    let mut unique = BTreeMap::new();
    for row in assembly["implementation_bindings"]
        .as_array()
        .expect("implementation bindings")
    {
        let component = row["component"].as_str().expect("component").to_owned();
        unique.insert(
            component.clone(),
            json!({
                "component": component,
                "adapter_id": row["implementation_id"],
                "role": row["role"],
            }),
        );
    }
    unique.into_values().collect()
}

/// The exact trial shape: FOREACH(item → m1 → t1 → m2), with m2 receiving the
/// loop item as its task and the real tool output as its `context` port.
fn loop_harness(tag: &str, items: &[String]) -> Value {
    let model = format!("{tag}-model");
    let tool = format!("{tag}-tool");
    json!({
        "format": "agentflow.user-harness.experimental",
        "format_version": 1,
        "id": format!("{tag}-harness"),
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": model, "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": tool, "behavior": "echo", "version": "1.0.0", "implementation": "local-search", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": format!("{tag}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "m2"]},
            {"id": "outer", "kind": "foreach", "body": "main", "items": items}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "outer", "from_port": "item", "to": "m2", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"}
        ],
        "budgets": {"model_calls": 64, "tool_calls": 32, "invocations": 128, "advance_turns": 256}
    })
}

fn register_agent(host: &mut Host, tag: &str, harness: &Value) -> String {
    let assembled = host.ok("studio.harness.assemble", json!({"document": harness}));
    host.ok(
        "agent.definition.register",
        json!({
            "id": format!("{tag}-agent"),
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings_of(&assembled),
            "capabilities": ["local-deterministic", "local_data_read"],
        }),
    );
    let instance = host.ok(
        "agent.instantiate",
        json!({
            "definition": format!("{tag}-agent"),
            "version": "1.0.0",
            "name": format!("{tag}-inst"),
        }),
    )["instance_id"]
        .as_str()
        .expect("instance")
        .to_owned();
    let profile = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": format!("{tag}-profile"),
        "profile_version": "1.0.0",
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "local-search", "final_on_observation": "true"},
        "tool_catalog": ["local-search"],
        "tool_call_limit": 32,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": 64,
        "tool_budget": 32
    });
    host.ok("studio.profile.register", json!({"profile": profile}));
    host.ok(
        "studio.instance.seal",
        json!({
            "instance_id": instance,
            "profiles": [{
                "component": format!("{tag}-model"),
                "profile_id": format!("{tag}-profile"),
                "profile_version": "1.0.0"
            }]
        }),
    );
    instance
}

fn open_session(host: &mut Host, instance: &str, name: &str) -> String {
    host.ok(
        "agent.session.open",
        json!({"instance": instance, "name": name, "persistent": false}),
    )["agent_session_id"]
        .as_str()
        .expect("agent session")
        .to_owned()
}

fn drive(host: &mut Host, agent_session: &str, run_id: &str) {
    host.ok(
        "agent.task.submit",
        json!({"agent_session": agent_session, "run_id": run_id, "task": "inspection"}),
    );
    let mut last = Value::Null;
    for _ in 0..64 {
        last = host.ok(
            "agent.task.advance",
            json!({"agent_session": agent_session, "run_id": run_id, "max_turns": 8}),
        );
        if last["terminal"].is_string() {
            return;
        }
    }
    panic!("run {run_id} did not reach terminal: {last}");
}

/// The occurrence path with the final control step removed. All three invokes
/// of one sequence body share this prefix; a later iteration has a different
/// prefix even when its Observation bytes are identical.
fn body_scope(occurrence: &str) -> String {
    let path = occurrence
        .split_once(':')
        .map_or(occurrence, |(_, path)| path);
    path.rsplit_once('/')
        .map_or_else(|| path.to_owned(), |(parent, _)| parent.to_owned())
}

fn attempt(row: &Value) -> u64 {
    row["attempt"].as_u64().expect("attempt")
}

fn node_rows<'a>(rows: &'a [Value], scope: &str, node: &str) -> Vec<&'a Value> {
    rows.iter()
        .filter(|row| {
            row["node_id"] == node
                && row["occurrence"]
                    .as_str()
                    .is_some_and(|occurrence| body_scope(occurrence) == scope)
        })
        .collect()
}

/// Structural invocation closure per loop body: exactly one m1/t1/m2 in each
/// scope, each attempt recorded, and the real data edge context equals the
/// current t1 Observation.
fn closure(report: &Value) -> Vec<Value> {
    let rows = report["invocation_rows"]
        .as_array()
        .expect("invocation rows");
    let mut scopes = BTreeMap::new();
    for row in rows {
        let occurrence = row["occurrence"].as_str().expect("occurrence");
        let scope = body_scope(occurrence);
        scopes.entry(scope.clone()).or_insert_with(|| scope);
    }
    let mut out = Vec::new();
    for scope in scopes.keys() {
        let m1 = node_rows(rows, scope, "m1");
        let t1 = node_rows(rows, scope, "t1");
        let m2 = node_rows(rows, scope, "m2");
        assert_eq!(m1.len(), 1, "one m1 per body scope {scope}: {m1:?}");
        assert_eq!(t1.len(), 1, "one t1 per body scope {scope}: {t1:?}");
        assert_eq!(m2.len(), 1, "one m2 per body scope {scope}: {m2:?}");
        let (m1, t1, m2) = (m1[0], t1[0], m2[0]);
        let t1_output = t1["handler_output"].as_str().expect("t1 output");
        let m2_context = m2["inputs"]["context"].as_str().expect("m2 context");
        let m1_output = m1["handler_output"].as_str().expect("m1 output");
        assert_eq!(t1["outcome"], "succeeded", "{t1}");
        assert_eq!(m2["outcome"], "succeeded", "{m2}");
        assert_eq!(
            t1["inputs"]["in"], m1["handler_output"],
            "t1 must consume the current m1 action: {t1}"
        );
        assert!(
            m1_output.starts_with("action=tool&tool=local-search&args="),
            "m1 must emit a real ToolCall: {m1_output:?}"
        );
        assert!(
            t1_output.starts_with("obs=local-search:json:"),
            "t1 must return a real local-search Observation: {t1_output:?}"
        );
        assert_eq!(
            m2_context, t1_output,
            "m2 context must be the current t1 Observation: {m2}"
        );
        out.push(json!({
            "scope": scope,
            "m1": {"occurrence": m1["occurrence"], "attempt": attempt(m1), "output": m1_output},
            "t1": {"occurrence": t1["occurrence"], "attempt": attempt(t1), "output": t1_output},
            "m2": {"occurrence": m2["occurrence"], "attempt": attempt(m2), "context": m2_context, "output": m2["handler_output"]},
        }));
    }
    out
}

fn assert_final_on_current_observation(report: &Value) -> Vec<Value> {
    let rows = closure(report);
    for row in &rows {
        let observation = row["t1"]["output"].as_str().expect("t1 output");
        let answer = observation
            .strip_prefix("obs=")
            .expect("local observation prefix");
        let expected = format!("action=final&answer={answer}");
        assert_eq!(
            row["m2"]["output"], expected,
            "m2 must return the current Observation as Final: {row}"
        );
        assert_eq!(
            row["t1"]["attempt"], 1,
            "normal iterations execute attempt 1: {row}"
        );
    }
    let mut t1_occurrences = rows
        .iter()
        .map(|row| row["t1"]["occurrence"].as_str().expect("occurrence"))
        .collect::<Vec<_>>();
    let unique = t1_occurrences.len();
    t1_occurrences.sort_unstable();
    t1_occurrences.dedup();
    assert_eq!(
        t1_occurrences.len(),
        unique,
        "each iteration owns a distinct t1 Occurrence"
    );
    let mut m2_occurrences = rows
        .iter()
        .map(|row| row["m2"]["occurrence"].as_str().expect("occurrence"))
        .collect::<Vec<_>>();
    m2_occurrences.sort_unstable();
    m2_occurrences.dedup();
    assert_eq!(m2_occurrences.len(), unique, "distinct m2 Occurrences");
    rows
}

fn task_text(text: &str) -> String {
    // The trial encodes only the envelope delimiters; a real newline stays in
    // the parameter value and is split by the real local-search line reader.
    let encoded = text
        .replace('%', "%25")
        .replace(';', "%3B")
        .replace('&', "%26")
        .replace('|', "%7C");
    format!("text={encoded};query=PASS")
}

fn run_scenario(host: &mut Host, tag: &str, harness: &Value, run_id: &str) -> Value {
    let instance = register_agent(host, tag, harness);
    let agent_session = open_session(host, &instance, &format!("{tag}-session"));
    drive(host, &agent_session, run_id);
    let report = host.ok("agent.run.report", json!({"run_id": run_id}));
    assert_eq!(report["workflow_outcome"], "succeeded", "{report}");
    report
}

// A: three different tasks produce three different Observations.
#[test]
fn scenario_a_three_distinct_observations() {
    let mut host = Host::load(&sandbox("a"), "a");
    bootstrap(&mut host);
    let items = vec![task_text("PASS-A"), task_text("HOLD"), task_text("PASS-B")];
    let report = run_scenario(&mut host, "a", &loop_harness("a", &items), "run-a");
    let rows = assert_final_on_current_observation(&report);
    assert_eq!(rows.len(), 3);
    assert_ne!(rows[0]["t1"]["output"], rows[1]["t1"]["output"]);
    assert_ne!(rows[1]["t1"]["output"], rows[2]["t1"]["output"]);
    record(
        "a",
        &json!({"scenario": "distinct-observations", "rows": rows}),
    );
    host.shutdown();
}

// B: three identical tasks produce three identical Observations; each repeat
// still owns its own execution identity and Final.
#[test]
fn scenario_b_repeated_identical_tasks() {
    let mut host = Host::load(&sandbox("b"), "b");
    bootstrap(&mut host);
    let items = vec![task_text("PASS"), task_text("PASS"), task_text("PASS")];
    let report = run_scenario(&mut host, "b", &loop_harness("b", &items), "run-b");
    let rows = assert_final_on_current_observation(&report);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["t1"]["output"], rows[1]["t1"]["output"]);
    assert_eq!(rows[1]["t1"]["output"], rows[2]["t1"]["output"]);
    record("b", &json!({"scenario": "repeat-identical", "rows": rows}));
    host.shutdown();
}

// C: different tasks whose local-search result bytes are identical. Iterations
// 0 and 2 carry byte-identical Observations but different real ToolCalls.
#[test]
fn scenario_c_different_tasks_same_observation() {
    let mut host = Host::load(&sandbox("c"), "c");
    bootstrap(&mut host);
    let items = vec![
        task_text("PASS\nHOLD"),
        task_text("HOLD"),
        task_text("PASS"),
    ];
    let report = run_scenario(&mut host, "c", &loop_harness("c", &items), "run-c");
    record(
        "c-raw",
        &json!({"scenario": "same-observation-different-task", "report": report}),
    );
    let rows = assert_final_on_current_observation(&report);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["t1"]["output"], rows[2]["t1"]["output"]);
    assert_ne!(rows[0]["m1"]["output"], rows[2]["m1"]["output"]);
    record(
        "c",
        &json!({"scenario": "same-observation-different-task", "rows": rows}),
    );
    host.shutdown();
}

// D: the identical-Observation pair is consecutive, not separated by a
// different Observation.
#[test]
fn scenario_d_consecutive_same_observation() {
    let mut host = Host::load(&sandbox("d"), "d");
    bootstrap(&mut host);
    let items = vec![
        task_text("PASS\nHOLD"),
        task_text("PASS\nSKIP"),
        task_text("PASS"),
    ];
    let report = run_scenario(&mut host, "d", &loop_harness("d", &items), "run-d");
    record(
        "d-raw",
        &json!({"scenario": "consecutive-same-observation", "report": report}),
    );
    let rows = assert_final_on_current_observation(&report);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["t1"]["output"], rows[1]["t1"]["output"]);
    assert_ne!(rows[0]["m1"]["output"], rows[1]["m1"]["output"]);
    record(
        "d",
        &json!({"scenario": "consecutive-same-observation", "rows": rows}),
    );
    host.shutdown();
}

/// Nested FOREACH with two inner items per outer item. A pure `compose` tool
/// folds the outer and inner item into one task text, so every ToolCall has a
/// unique Action while every local-search Observation is byte-identical.
/// Different parent Occurrences therefore produce the same Observation bytes.
fn nested_harness(tag: &str, outer: &[String], inner: &[String]) -> Value {
    let model = format!("{tag}-model");
    let tool = format!("{tag}-tool");
    json!({
        "format": "agentflow.user-harness.experimental",
        "format_version": 1,
        "id": format!("{tag}-harness"),
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "compose", "kind": "tool", "component": format!("{tag}-compose"), "behavior": "prompt", "prefix": "text=PASS\n{context}{in};query=PASS", "version": "1.0.0"},
            {"id": "m1", "kind": "model", "component": model, "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": tool, "behavior": "echo", "version": "1.0.0", "implementation": "local-search", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": format!("{tag}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["compose", "m1", "t1", "m2"]},
            {"id": "inner", "kind": "foreach", "body": "main", "items": inner},
            {"id": "outer", "kind": "foreach", "body": "inner", "items": outer}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "compose", "to_port": "context"},
            {"from": "inner", "from_port": "item", "to": "compose", "to_port": "in"},
            {"from": "compose", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "compose", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"}
        ],
        "budgets": {"model_calls": 64, "tool_calls": 32, "invocations": 128, "advance_turns": 256}
    })
}

// E/F: nested FOREACH, same node ids, distinct legal loop paths. Two outer
// items × two inner items, all Observations identical, all Actions unique.
#[test]
fn scenario_e_nested_foreach_distinct_parent_occurrences() {
    let mut host = Host::load(&sandbox("e"), "e");
    bootstrap(&mut host);
    let outer = vec!["O0".to_owned(), "O1".to_owned()];
    let inner = vec!["I0".to_owned(), "I1".to_owned()];
    let harness = nested_harness("e", &outer, &inner);
    let report = run_scenario(&mut host, "e", &harness, "run-e");
    record(
        "e-raw",
        &json!({"scenario": "nested-same-observation", "report": report}),
    );
    let rows = assert_final_on_current_observation(&report);
    assert_eq!(rows.len(), 4, "two outer × two inner iterations");
    let mut outputs = rows
        .iter()
        .map(|row| row["t1"]["output"].as_str().expect("output"))
        .collect::<Vec<_>>();
    outputs.sort_unstable();
    outputs.dedup();
    assert_eq!(outputs.len(), 1, "all four Observations are byte-identical");
    let mut scopes = rows
        .iter()
        .map(|row| row["scope"].as_str().expect("scope"))
        .collect::<Vec<_>>();
    scopes.sort_unstable();
    scopes.dedup();
    assert_eq!(scopes.len(), 4, "four distinct body Occurrence paths");
    record(
        "e",
        &json!({"scenario": "nested-same-observation", "rows": rows}),
    );
    host.shutdown();
}

/// H: a joined transcript carries a wrong Action digest before the real
/// Observation. The observation bytes exist in the log, but the consumer must
/// not bind them to a mismatched Action. m2 legally refuses to finalize.
fn wrong_action_harness(tag: &str, item: &str, wrong_action: &str) -> Value {
    let model = format!("{tag}-model");
    let tool = format!("{tag}-tool");
    let fake = format!("{tag}-fake");
    json!({
        "format": "agentflow.user-harness.experimental",
        "format_version": 1,
        "id": format!("{tag}-harness"),
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "fake-action", "kind": "input", "name": "fake-action", "value_type": "string", "default": wrong_action},
            {"id": "m1", "kind": "model", "component": model, "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": tool, "behavior": "echo", "version": "1.0.0", "implementation": "local-search", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "fake", "kind": "tool", "component": fake, "behavior": "echo", "version": "1.0.0"},
            {"id": "ctx", "kind": "context", "component": format!("{tag}-ctx"), "behavior": "join", "prefix": "ctx", "version": "1.0.0"},
            {"id": "m2", "kind": "model", "component": format!("{tag}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "fake", "ctx", "m2"]},
            {"id": "outer", "kind": "foreach", "body": "main", "items": [item]}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "fake-action", "from_port": "out", "to": "fake", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "ctx", "to_port": "in"},
            {"from": "fake", "from_port": "out", "to": "ctx", "to_port": "context"},
            {"from": "ctx", "from_port": "out", "to": "m2", "to_port": "context"},
            {"from": "outer", "from_port": "item", "to": "m2", "to_port": "in"}
        ],
        "budgets": {"model_calls": 8, "tool_calls": 8, "invocations": 16, "advance_turns": 64}
    })
}

#[test]
fn scenario_h_wrong_action_digest_is_refused() {
    let mut host = Host::load(&sandbox("h"), "h");
    bootstrap(&mut host);
    let item = task_text("PASS");
    let wrong = "action=tool&tool=local-search&args=text=WRONG;query=PASS";
    let harness = wrong_action_harness("h", &item, wrong);
    let report = run_scenario(&mut host, "h", &harness, "run-h");
    let rows = report["invocation_rows"]
        .as_array()
        .expect("invocation rows");
    let m2 = rows
        .iter()
        .find(|row| row["node_id"] == "m2")
        .expect("m2 row");
    let context = m2["inputs"]["context"].as_str().expect("context");
    assert!(
        context.starts_with("ctx:action=tool&tool=local-search&args=text=WRONG"),
        "the wrong Action is really in the joined transcript: {context:?}"
    );
    assert!(
        context.contains("obs=local-search:json:"),
        "the real Observation bytes are present: {context:?}"
    );
    assert!(
        m2["handler_output"]
            .as_str()
            .is_some_and(|output| output.starts_with("action=tool&")),
        "m2 must legally refuse a mismatched Action digest, not Final: {m2}"
    );
    record(
        "h",
        &json!({"scenario": "wrong-action-digest", "m2": m2, "terminal": report["workflow_outcome"]}),
    );
    host.shutdown();
}

/// I: two real tools produce byte-identical Observations under one iteration;
/// the consumer edge is bound to t1b. The tool-origin evidence must join t1b
/// to m1b, never to the byte-identical t1a completion.
#[test]
fn scenario_i_wrong_tool_occurrence_not_accepted() {
    let mut host = Host::load(&sandbox("i"), "i");
    bootstrap(&mut host);
    let tag = "i";
    let task_a = task_text("PASS");
    let task_b = task_text("PASS\nHOLD");
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "format_version": 1,
        "id": "i-harness",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "task-a", "kind": "input", "name": "task-a", "value_type": "string", "default": task_a},
            {"id": "task-b", "kind": "input", "name": "task-b", "value_type": "string", "default": task_b},
            {"id": "m1a", "kind": "model", "component": "i-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m1b", "kind": "model", "component": "i-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1a", "kind": "tool", "component": "i-tool-a", "behavior": "echo", "version": "1.0.0", "implementation": "local-search", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1b", "kind": "tool", "component": "i-tool-b", "behavior": "echo", "version": "1.0.0", "implementation": "local-search", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": "i-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1a", "m1b", "t1a", "t1b", "m2"]},
            {"id": "outer", "kind": "foreach", "body": "main", "items": ["only"]}
        ],
        "edges": [
            {"from": "task-a", "from_port": "out", "to": "m1a", "to_port": "in"},
            {"from": "task-b", "from_port": "out", "to": "m1b", "to_port": "in"},
            {"from": "m1a", "from_port": "out", "to": "t1a", "to_port": "in"},
            {"from": "m1b", "from_port": "out", "to": "t1b", "to_port": "in"},
            {"from": "t1b", "from_port": "out", "to": "m2", "to_port": "context"},
            {"from": "outer", "from_port": "item", "to": "m2", "to_port": "in"}
        ],
        "budgets": {"model_calls": 8, "tool_calls": 8, "invocations": 16, "advance_turns": 64}
    });
    // Two tool components must be bound by the harness assembly; register the
    // additional local-search implementation binding explicitly.
    let _ = tag;
    let report = run_scenario(&mut host, "i", &harness, "run-i");
    let rows = report["invocation_rows"]
        .as_array()
        .expect("invocation rows");
    let t1a = rows
        .iter()
        .find(|row| row["node_id"] == "t1a")
        .expect("t1a");
    let t1b = rows
        .iter()
        .find(|row| row["node_id"] == "t1b")
        .expect("t1b");
    assert_eq!(t1a["handler_output"], t1b["handler_output"]);
    let m2 = rows.iter().find(|row| row["node_id"] == "m2").expect("m2");
    let t1b_output = t1b["handler_output"].as_str().expect("t1b output");
    assert_eq!(m2["inputs"]["context"], t1b["handler_output"]);
    let answer = t1b_output.strip_prefix("obs=").expect("observation prefix");
    assert_eq!(
        m2["handler_output"],
        format!("action=final&answer={answer}")
    );
    let origins = host.ok("studio.effect.origins", json!({"run_id": "run-i"}));
    let origins = origins["origins"].as_array().expect("origins");
    let t1b_origin = origins
        .iter()
        .find(|row| row["tool_occurrence"] == t1b["occurrence"])
        .expect("t1b origin");
    let m1b = rows
        .iter()
        .find(|row| row["node_id"] == "m1b")
        .expect("m1b");
    assert_eq!(
        t1b_origin["model_occurrence"], m1b["occurrence"],
        "t1b must be proven from m1b, not the byte-identical t1a chain"
    );
    let t1a_origin = origins
        .iter()
        .find(|row| row["tool_occurrence"] == t1a["occurrence"])
        .expect("t1a origin");
    let m1a = rows
        .iter()
        .find(|row| row["node_id"] == "m1a")
        .expect("m1a");
    assert_eq!(t1a_origin["model_occurrence"], m1a["occurrence"]);
    record(
        "i",
        &json!({"scenario": "wrong-tool-occurrence", "origins": origins, "m2": m2}),
    );
    host.shutdown();
}

/// L: a tool output that is not an Observation (no `obs=` transport prefix)
/// has no provenance row; m2 legally refuses to finalize on it.
#[test]
fn scenario_l_missing_observation_is_refused() {
    let mut host = Host::load(&sandbox("l"), "l");
    bootstrap(&mut host);
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "format_version": 1,
        "id": "l-harness",
        "version": "1.0.0",
        "root": "outer",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "plain", "kind": "input", "name": "plain", "value_type": "string", "default": "not-an-observation"},
            {"id": "m1", "kind": "model", "component": "l-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": "l-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "m2"]},
            {"id": "outer", "kind": "foreach", "body": "main", "items": ["text=PASS;query=PASS"]}
        ],
        "edges": [
            {"from": "outer", "from_port": "item", "to": "m1", "to_port": "in"},
            {"from": "plain", "from_port": "out", "to": "m2", "to_port": "context"},
            {"from": "outer", "from_port": "item", "to": "m2", "to_port": "in"}
        ],
        "budgets": {"model_calls": 8, "tool_calls": 8, "invocations": 16, "advance_turns": 64}
    });
    let instance = register_agent(&mut host, "l", &harness);
    let agent_session = open_session(&mut host, &instance, "l-session");
    drive(&mut host, &agent_session, "run-l");
    let report = host.ok("agent.run.report", json!({"run_id": "run-l"}));
    assert_eq!(report["workflow_outcome"], "succeeded", "{report}");
    let rows = report["invocation_rows"]
        .as_array()
        .expect("invocation rows");
    let m2 = rows
        .iter()
        .find(|row| row["node_id"] == "m2")
        .expect("m2 row");
    assert_eq!(m2["inputs"]["context"], "not-an-observation");
    assert!(
        m2["handler_output"]
            .as_str()
            .is_some_and(|output| output.starts_with("action=tool&")),
        "a missing Observation proof must keep the legal refusal: {m2}"
    );
    record(
        "l",
        &json!({"scenario": "missing-observation", "m2": m2, "terminal": report["workflow_outcome"]}),
    );
    host.shutdown();
}

/// K: two Runs of the same agent instance share the runtime observation log.
/// The second Run's m2 must bind the second Run's t1 completion, never the
/// byte-identical completed Observation of the first Run.
#[test]
fn scenario_k_cross_run_same_observation_isolated() {
    let mut host = Host::load(&sandbox("k"), "k");
    bootstrap(&mut host);
    let items = vec![task_text("PASS"), task_text("PASS")];
    let harness = loop_harness("k", &items);
    let instance = register_agent(&mut host, "k", &harness);
    for run in ["run-k-0", "run-k-1"] {
        let agent_session = open_session(&mut host, &instance, &format!("{run}-session"));
        drive(&mut host, &agent_session, run);
        let report = host.ok("agent.run.report", json!({"run_id": run}));
        assert_eq!(report["workflow_outcome"], "succeeded", "{report}");
        let rows = assert_final_on_current_observation(&report);
        assert_eq!(rows.len(), 2);
        record(run, &json!({"scenario": "cross-run", "rows": rows}));
    }
    host.shutdown();
}
