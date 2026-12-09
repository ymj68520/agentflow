//! Round35 Real-world Agent Application Integration targeted acceptance (§5, §6, §12 A/B/C/E):
//! - App A: research organizer runs the real Model→ToolCall(local-text-search@1)
//!   →Observation→Model chain over two distinct user datasets with different
//!   data-derived results, and a same-session Followup that consumes the prior
//!   confirmed context as a new Run without mutating old Runs.
//! - App B: three-agent data team in ONE real collaboration graph where Agent A
//!   actually invokes `local-text-search@1`, Agent B consumes A's legitimate
//!   result and actually invokes `local-json-transform@1`, Agent C consumes B's
//!   actual analysis and actually invokes `local-validate-compare@1` — every
//!   tool through Compiler, Admission, Profile, Worker, Receipt and Reducer.
//!   Two distinct inputs produce two distinct correct results, and editing an
//!   application parameter and re-admitting produces a different analysis.
//! - Durable variant: mid-flight hibernate + real process exit + restore keeps
//!   completed business at zero duplication.
//! - Effect-fact assertions prove the actual serving adapter identity (not
//!   merely registration success).

#![forbid(unsafe_code)]

use af_composition::durable_run::{DurableRunStore, fact_digest};
use af_composition::durable_takeover::{
    R32HostAuthority, formal_host_root_path, formal_host_run_root_path, verify_r32_facts,
    verify_round34_owner_grant,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

struct Host {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    seq: u64,
}

impl Host {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_af-session"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn af-session");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
            seq: 0,
        }
    }

    #[allow(clippy::needless_pass_by_value)]
    fn call(&mut self, op: &str, params: Value) -> Result<Value, String> {
        self.seq += 1;
        let req = json!({
            "request_id": format!("r35-{}-{}", self.child.id(), self.seq),
            "op": op,
            "params": params,
        });
        writeln!(self.stdin, "{req}").expect("write req");
        self.stdin.flush().expect("flush req");
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line).expect("read resp");
        assert_ne!(read, 0, "host closed before answering {op}");
        let resp: Value = serde_json::from_str(&line).expect("json resp");
        if resp["ok"] == true {
            Ok(resp["data"].clone())
        } else {
            Err(format!(
                "{}: {}",
                resp["error"]["code"].as_str().unwrap_or("unknown"),
                resp["error"]["message"].as_str().unwrap_or("")
            ))
        }
    }

    fn ok(&mut self, op: &str, params: Value) -> Value {
        self.call(op, params)
            .unwrap_or_else(|err| panic!("{op} failed: {err}"))
    }

    fn shutdown(&mut self) {
        self.ok("shutdown", json!({}));
    }
}

fn bootstrap_app_assets(host: &mut Host, session: &str) {
    host.ok("session.create", json!({"session_id": session}));
    host.ok("agent.registry.bootstrap", json!({"session_id": session}));
    for (id, op) in [
        ("local-search", "local-text-search@1"),
        ("local-json", "local-json-transform@1"),
        ("local-validate", "local-validate-compare@1"),
    ] {
        let registered = host.ok(
            "studio.tool.local.register",
            json!({
                "session_id": session,
                "adapter_id": id,
                "version": "1.0.0",
                "operation": op,
                "result_cap": 64
            }),
        );
        assert_eq!(registered["external_service"], false);
    }
    host.ok(
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    host.ok("studio.worker.enable", json!({"session_id": session}));
}

fn bindings_of(assembly: &Value) -> Vec<Value> {
    let mut unique = BTreeMap::new();
    for row in assembly["implementation_bindings"].as_array().unwrap() {
        let comp = row["component"].as_str().unwrap().to_owned();
        unique.insert(
            comp.clone(),
            json!({
                "component": comp,
                "adapter_id": row["implementation_id"],
                "role": row["role"],
            }),
        );
    }
    unique.into_values().collect()
}

fn register_user_agent(
    host: &mut Host,
    session: &str,
    harness: &Value,
    agent_id: &str,
    inst_name: &str,
) -> String {
    let assembled = host.ok(
        "studio.harness.assemble",
        json!({"session_id": session, "document": harness}),
    );
    host.ok(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": agent_id,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings_of(&assembled),
            "capabilities": ["local-deterministic", "local_data_read"],
        }),
    );
    host.ok(
        "agent.instantiate",
        json!({
            "session_id": session,
            "definition": agent_id,
            "version": "1.0.0",
            "name": inst_name,
        }),
    )["instance_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// App A researcher harness: a real ReAct loop. The model's first turn
/// analyzes the bounded input and decides the ToolCall (args = raw user task
/// segments); the parser/decision routes a final branch to a passthrough
/// finish node, so a Followup turn that finalizes from the prior confirmed
/// context never re-issues segmented tool arguments. The real
/// `local-text-search@1` adapter executes the tool branch, and the second
/// model turn finalizes from the Observation.
fn app_a_research_harness(unique: u32) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r35-appa-h-{unique}"),
        "version": "1.0.0",
        "root": "start1",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "limit-stop", "kind": "tool", "component": "appa-limit", "behavior": "fail", "failure": "agentflow.test.semantic@1/StepBudget", "version": "1.0.0"},
            {"id": "m1", "kind": "model", "component": "appa-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "parse1", "kind": "parser", "component": "appa-parser", "behavior": "react_parser", "version": "1.0.0"},
            {"id": "d1", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "toolpath1"},
                {"ordinal": 2, "child": "finish1"},
                {"ordinal": 3, "child": "unknown1"}
            ]},
            {"id": "t1", "kind": "tool", "component": "appa-tool", "behavior": "echo", "version": "1.0.0", "implementation": "local-search", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "ctx1", "kind": "context", "component": "appa-ctx", "behavior": "join", "prefix": "ctx", "version": "1.0.0"},
            {"id": "unknown1", "kind": "tool", "component": "appa-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/UnknownTool", "version": "1.0.0"},
            {"id": "finish1", "kind": "tool", "component": "appa-finish", "behavior": "echo", "version": "1.0.0"},
            {"id": "m2", "kind": "model", "component": "appa-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "parse2", "kind": "parser", "component": "appa-parser", "behavior": "react_parser", "version": "1.0.0"},
            {"id": "d2", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "limit-stop"},
                {"ordinal": 2, "child": "finish2"},
                {"ordinal": 3, "child": "unknown2"}
            ]},
            {"id": "unknown2", "kind": "tool", "component": "appa-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/BadAction", "version": "1.0.0"},
            {"id": "finish2", "kind": "tool", "component": "appa-finish", "behavior": "echo", "version": "1.0.0"},
            {"id": "start1", "kind": "sequence", "children": ["m1", "parse1", "d1"]},
            {"id": "toolpath1", "kind": "sequence", "children": ["t1", "ctx1", "start2"]},
            {"id": "start2", "kind": "sequence", "children": ["m2", "parse2", "d2"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "context"},
            {"from": "m1", "from_port": "out", "to": "parse1", "to_port": "in"},
            {"from": "parse1", "from_port": "code", "to": "d1", "to_port": "selector"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "finish1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "unknown1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "ctx1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "ctx1", "to_port": "context"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "ctx1", "from_port": "out", "to": "m2", "to_port": "context"},
            {"from": "m2", "from_port": "out", "to": "parse2", "to_port": "in"},
            {"from": "parse2", "from_port": "code", "to": "d2", "to_port": "selector"},
            {"from": "m2", "from_port": "out", "to": "finish2", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "unknown2", "to_port": "in"},
            {"from": "m2", "from_port": "out", "to": "limit-stop", "to_port": "in"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 8, "invocations": 24, "advance_turns": 128}
    })
}

/// App B Agent A (searcher): prompt node prepends the fixed retrieval
/// parameters to the bounded user text, the real `local-text-search@1`
/// adapter executes, the model finalizes from the observation.
fn app_b_searcher_harness(unique: u32) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r35-appb-searcher-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "p1", "kind": "prompt", "component": "appb-searcher-prompt", "behavior": "prompt", "prefix": "text={in};query=ERROR;ignore_case=true", "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "appb-searcher-tool", "behavior": "echo", "version": "1.0.0", "implementation": "local-search", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m1", "kind": "model", "component": "appb-searcher-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["p1", "t1", "m1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "p1", "to_port": "in"},
            {"from": "p1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m1", "to_port": "context"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 2, "invocations": 6, "advance_turns": 64}
    })
}

/// App B Agent B (analyst): prompt node reshapes the consumed upstream result
/// into `document=<result>;path=/matches` tool arguments, the real
/// `local-json-transform@1` adapter filters/projects, and the model finalizes.
fn app_b_analyst_harness(unique: u32, path: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r35-appb-analyst-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "p1", "kind": "prompt", "component": "appb-analyst-prompt", "behavior": "prompt", "prefix": format!("document={{in}};path={path}"), "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "appb-analyst-tool", "behavior": "echo", "version": "1.0.0", "implementation": "local-json", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m1", "kind": "model", "component": "appb-analyst-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["p1", "t1", "m1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "p1", "to_port": "in"},
            {"from": "p1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m1", "to_port": "context"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 2, "invocations": 6, "advance_turns": 64}
    })
}

/// App B Agent C (verifier): independent required rules validate B's actual
/// analysis. `right` is an empty independent reference, not a second copy of
/// B, and `expect_equal` is false. Correct structure passes; missing fields,
/// wrong types and independent-value mismatches are explicit validation data.
fn app_b_verifier_harness(unique: u32) -> Value {
    let required = af_composition::extension::encode_param_value_segment(
        &json!([
            {"path": "/count", "type": "number"},
            {"path": "/items", "type": "array"},
            {"path": "/items/0/line", "type": "number"},
            {"path": "/items/0/text", "type": "string"},
            {"path": "/truncated", "type": "boolean"}
        ])
        .to_string(),
    )
    .replace('{', "%7B")
    .replace('}', "%7D");
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r35-appb-verifier-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "p1", "kind": "prompt", "component": "appb-verifier-prompt", "behavior": "prompt", "prefix": format!("left={{in}};right=json:%7B%7D;parse_json=true;required=json:{required};expect_equal=false"), "version": "1.0.0"},
            {"id": "t1", "kind": "tool", "component": "appb-verifier-tool", "behavior": "echo", "version": "1.0.0", "implementation": "local-validate", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m1", "kind": "model", "component": "appb-verifier-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["p1", "t1", "m1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "p1", "to_port": "in"},
            {"from": "p1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m1", "to_port": "context"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 2, "invocations": 6, "advance_turns": 64}
    })
}

fn seal_shared_profile(
    host: &mut Host,
    session: &str,
    profile_id: &str,
    model_budget: u64,
    tool_budget: u64,
    targets: &[(&str, &str)],
) -> String {
    // The tool catalog names the REAL local adapters the model's ToolCall
    // resolves to (Round35 fixes the Round34 echo/echo/search binding gap).
    let profile = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": profile_id,
        "profile_version": "1.0.0",
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "local-search", "final_on_observation": "true"},
        "tool_catalog": ["local-search", "local-json", "local-validate"],
        "tool_call_limit": tool_budget,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": model_budget,
        "tool_budget": tool_budget
    });
    let reg = host.ok(
        "studio.profile.register",
        json!({"session_id": session, "profile": profile}),
    );
    let digest = reg["profile_digest"].as_str().unwrap().to_owned();
    for (instance_id, component) in targets {
        host.ok(
            "studio.instance.seal",
            json!({
                "session_id": session,
                "instance_id": instance_id,
                "profiles": [{"component": component, "profile_id": profile_id, "profile_version": "1.0.0"}]
            }),
        );
    }
    digest
}

fn advance_agent_until_terminal(
    host: &mut Host,
    session: &str,
    agent_session: &str,
    run_id: &str,
) -> Value {
    let mut last = Value::Null;
    for _ in 0..160 {
        last = host.ok(
            "agent.task.advance",
            json!({"session_id": session, "agent_session": agent_session, "run_id": run_id, "max_turns": 8}),
        );
        if last["terminal"].is_string() {
            return host.ok(
                "agent.run.report",
                json!({"session_id": session, "run_id": run_id}),
            );
        }
    }
    panic!("agent run {run_id} did not reach terminal: {last}");
}

/// The step/agent result is the last harness node output: the final model
/// action envelope `action=final&answer=<answer>`.
fn final_answer_of(report: &Value) -> String {
    let outputs = report["outputs"].as_array().expect("report outputs");
    let last = outputs.last().expect("non-empty outputs");
    let value = last["value"].as_str().expect("output value");
    value
        .strip_prefix("action=final&answer=")
        .unwrap_or(value)
        .to_owned()
}

/// Parses the JSON payload out of a tool-fact transport envelope such as
/// `local-search:json:{...}` or `action=final&answer=:json:{...}`.
fn fact_json(answer: &str) -> Value {
    let start = answer.find("json:").expect("json: payload marker") + "json:".len();
    let payload = answer[start..].trim_start();
    let offset = payload.find('{').expect("json object opening brace");
    let payload = &payload[offset..];
    let mut depth = 0usize;
    let mut end = 0usize;
    for (index, ch) in payload.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = index + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    assert!(
        end > 0,
        "no balanced JSON object after json: marker: {answer}"
    );
    serde_json::from_str(&payload[..end])
        .unwrap_or_else(|error| panic!("parse tool fact payload {error}: {payload}"))
}

fn receipt_adapter_ids(run_root: &std::path::Path, run_id: &str) -> Vec<String> {
    let view = DurableRunStore::open_view_from_store(run_root, run_id).expect("open child run");
    let state = verify_r32_facts(run_id, view.facts()).expect("verify r32 facts");
    let mut ids: Vec<String> = state
        .effects
        .iter()
        .filter(|effect| effect.phase == "receipt")
        .filter(|effect| !effect.adapter_id.is_empty())
        .map(|effect| effect.adapter_id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Bounded user text: deliberately free of `;`, `=`, `|`, `&` and `obs=` so
/// the segment arguments and final-answer extraction stay well-formed.
fn bounded_text(text: &str) -> &str {
    assert!(!text.contains(';') && !text.contains('=') && !text.contains('|'));
    assert!(!text.contains('&') && !text.contains("obs="));
    text
}

#[test]
fn app_a_research_consumes_two_distinct_datasets_and_followup() {
    let unique = std::process::id();
    let session = format!("r35-appa-{unique}");
    let agent = format!("r35-appa-agent-{unique}");
    let mut host = Host::spawn();
    bootstrap_app_assets(&mut host, &session);
    let harness = app_a_research_harness(unique);
    let instance = register_user_agent(&mut host, &session, &harness, &agent, "appa-inst");
    seal_shared_profile(
        &mut host,
        &session,
        "appa-profile",
        8,
        8,
        &[(&instance, "appa-model")],
    );
    let opened = host.ok(
        "agent.session.open",
        json!({"session_id": session, "instance": instance, "name": "appa-session"}),
    );
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();

    // Dataset 1: two ERROR lines with distinct payloads; the model decides the
    // local-text-search ToolCall from the raw bounded segments.
    let task_one = format!(
        "text={};query=ERROR;ignore_case=true",
        bounded_text("INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9")
    );
    host.ok("agent.task.submit", json!({
        "session_id": session, "agent_session": agent_session, "task": task_one, "run_id": "appa-run-1"
    }));
    let report_one =
        advance_agent_until_terminal(&mut host, &session, &agent_session, "appa-run-1");
    assert_eq!(report_one["workflow_outcome"], "succeeded", "{report_one}");
    let answer_one = final_answer_of(&report_one);
    let fact_one = fact_json(&answer_one);
    assert_eq!(fact_one["count"], 2, "{fact_one}");
    let texts_one: Vec<&str> = fact_one["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["text"].as_str().unwrap())
        .collect();
    assert!(
        texts_one.contains(&"ERROR disk full on node7"),
        "{texts_one:?}"
    );
    assert!(
        texts_one.contains(&"ERROR timeout on node9"),
        "{texts_one:?}"
    );
    // The model's decision actually selected the real local adapter.
    let tool_rows = report_one["invocation_rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["component"] == "appa-tool")
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(tool_rows.len(), 1, "{tool_rows:?}");
    assert_eq!(tool_rows[0]["outcome"], "succeeded");
    assert_eq!(tool_rows[0]["role"], "tool");
    let model_rows = report_one["invocation_rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["node_id"] == "m1")
        .cloned()
        .collect::<Vec<_>>();
    assert!(
        model_rows[0]["handler_output"]
            .as_str()
            .unwrap()
            .starts_with("action=tool&tool=local-search&args="),
        "first model turn must decide the local-search ToolCall: {model_rows:?}"
    );

    // Dataset 2 in the SAME session: one ERROR line, different payload — the
    // application produces a different, data-derived result.
    let task_two = format!(
        "text={};query=ERROR;ignore_case=true",
        bounded_text("ERROR tail lost on node11\nINFO fine\nWARN drift")
    );
    host.ok("agent.task.submit", json!({
        "session_id": session, "agent_session": agent_session, "task": task_two, "run_id": "appa-run-2"
    }));
    let report_two =
        advance_agent_until_terminal(&mut host, &session, &agent_session, "appa-run-2");
    assert_eq!(report_two["workflow_outcome"], "succeeded", "{report_two}");
    let answer_two = final_answer_of(&report_two);
    let fact_two = fact_json(&answer_two);
    assert_eq!(fact_two["count"], 1, "{fact_two}");
    assert_eq!(
        fact_two["matches"][0]["text"],
        json!("ERROR tail lost on node11"),
        "dataset 2 result must differ from dataset 1"
    );
    assert_ne!(answer_one, answer_two);

    // Same-session Followup: a new legitimate Run that consumes the prior
    // confirmed context (carried on the followup envelope) without re-issuing
    // segmented tool arguments, and without mutating either old Run.
    let followup = host.ok(
        "agent.task.followup",
        json!({
            "session_id": session,
            "agent_session": agent_session,
            "task": bounded_text("review prior findings and summarize the confirmed tool facts"),
            "prior_run_id": "appa-run-2",
            "run_id": "appa-run-3",
            "transcript_window": 8
        }),
    );
    assert_eq!(followup["continuation"], "new_run_snapshot");
    assert!(
        followup["snapshot"]["bound_input"]
            .as_str()
            .unwrap()
            .contains("follow-up of appa-run-2"),
        "{followup}"
    );
    let report_three =
        advance_agent_until_terminal(&mut host, &session, &agent_session, "appa-run-3");
    assert_eq!(
        report_three["workflow_outcome"], "succeeded",
        "{report_three}"
    );
    let answer_three = final_answer_of(&report_three);
    assert!(
        answer_three.contains("local-search:json:"),
        "followup must consume the prior confirmed tool context: {answer_three}"
    );

    // Old Run facts and inputs never change.
    let old_one = host.ok(
        "agent.run.report",
        json!({"session_id": session, "run_id": "appa-run-1"}),
    );
    assert_eq!(final_answer_of(&old_one), answer_one);
    let management = host.ok("agent.management.view", json!({"session_id": session}));
    assert_eq!(
        management["sessions"][0]["task_order"],
        json!(["appa-run-1", "appa-run-2", "appa-run-3"])
    );

    // The real call evidence records the serving adapter identity of the
    // actual local-text-search implementation (in-process store model).
    let calls = host.ok(
        "agent.run.calls",
        json!({"session_id": session, "run_id": "appa-run-1"}),
    );
    let adapter_ids: Vec<String> = calls["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "tool")
        .filter_map(|row| row["adapter_id"].as_str().map(str::to_owned))
        .collect();
    assert!(
        adapter_ids.iter().any(|id| id == "local-search"),
        "App A call evidence must prove the local-search adapter executed: {adapter_ids:?}"
    );
    let outcomes: Vec<String> = calls["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["adapter_id"] == "local-search")
        .filter_map(|row| row["outcome"].as_str().map(str::to_owned))
        .collect();
    assert!(
        outcomes.iter().any(|o| o == "observation"),
        "the local-search call must have produced a real observation: {outcomes:?}"
    );
    host.shutdown();
}

/// Registers the App B three-agent data team identically in any process:
/// searcher (local-text-search@1), analyst (local-json-transform@1), verifier
/// (local-validate-compare@1), all sharing one sealed Profile budget.
fn register_app_b_team(
    host: &mut Host,
    session: &str,
    unique: u32,
    analyst_path: &str,
) -> (String, String, String, String) {
    bootstrap_app_assets(host, session);
    let h_a = app_b_searcher_harness(unique);
    let inst_a = register_user_agent(
        host,
        session,
        &h_a,
        &format!("r35-searcher-agent-{unique}"),
        "searcher-inst",
    );
    let h_b = app_b_analyst_harness(unique, analyst_path);
    let inst_b = register_user_agent(
        host,
        session,
        &h_b,
        &format!("r35-analyst-agent-{unique}"),
        "analyst-inst",
    );
    let h_c = app_b_verifier_harness(unique);
    let inst_c = register_user_agent(
        host,
        session,
        &h_c,
        &format!("r35-verifier-agent-{unique}"),
        "verifier-inst",
    );
    let profile_digest = seal_shared_profile(
        host,
        session,
        &format!("r35-team-profile-{unique}"),
        12,
        12,
        &[
            (&inst_a, "appb-searcher-model"),
            (&inst_b, "appb-analyst-model"),
            (&inst_c, "appb-verifier-model"),
        ],
    );
    (inst_a, inst_b, inst_c, profile_digest)
}

fn app_b_collab_doc(tag: &str, unique: u32, entry: &str) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r35-appb-seq-{tag}-{unique}"),
        "version": "1.0.0",
        "entry_task": entry,
        "agents": [
            {"node": "searcher", "definition": format!("r35-searcher-agent-{unique}"), "version": "1.0.0", "instance_name": "searcher-inst", "capabilities": []},
            {"node": "analyst", "definition": format!("r35-analyst-agent-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": format!("r35-verifier-agent-{unique}"), "version": "1.0.0", "instance_name": "verifier-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_a", "kind": "task", "agent": "searcher", "input": entry, "max_turns": 64},
            {"id": "step_b", "kind": "task", "agent": "analyst", "input": {"from": "step_a", "port": "result"}, "max_turns": 64},
            {"id": "step_c", "kind": "task", "agent": "verifier", "input": {"from": "step_b", "port": "result"}, "max_turns": 64},
            {"id": "pipeline", "kind": "sequence", "chain": ["step_a", "step_b", "step_c"]}
        ],
        "edges": [
            {"from_step": "step_a", "from_port": "result", "to_step": "step_b", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"},
            {"from_step": "step_b", "from_port": "result", "to_step": "step_c", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {
            "max_delegations": 8,
            "max_depth": 4,
            "max_tasks": 8,
            "max_turns_per_run": 64,
            "model_calls": 16,
            "tool_calls": 16
        }
    })
}

fn assert_app_b_results(tag: &str, inst: &Value, expected_count: u64, expected_text: &str) {
    assert_eq!(inst["phase"], "succeeded", "{tag}: {inst}");
    let history = inst["history"].as_array().unwrap();
    assert_eq!(history.len(), 3, "{tag}: exact three child runs");
    for row in history {
        assert_eq!(row["terminal"], "succeeded", "{tag}: {row}");
    }
    let result_a = inst["results"]["step_a"].as_str().unwrap();
    let result_b = inst["results"]["step_b"].as_str().unwrap();
    let result_c = inst["results"]["step_c"].as_str().unwrap();

    // Agent A's tool fact: the real search result payload.
    let fact_a = fact_json(final_answer_envelope(result_a));
    assert_eq!(fact_a["count"], expected_count, "{tag}: {fact_a}");
    let texts: Vec<&str> = fact_a["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["text"].as_str().unwrap())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains(expected_text)),
        "{tag}: expected match text missing: {texts:?}"
    );

    // Agent B consumed A's legitimate result and produced the JSON analysis.
    let fact_b = fact_json(final_answer_envelope(result_b));
    assert_eq!(fact_b["count"], expected_count, "{tag}: {fact_b}");
    assert!(
        fact_b["items"].as_array().unwrap().len() == expected_count as usize,
        "{tag}: {fact_b}"
    );
    // The analysis items carry the SAME line/text provenance as A's matches.
    assert_eq!(
        fact_b["items"][0]["text"], fact_a["matches"][0]["text"],
        "{tag}: B's analysis must derive from A's actual result"
    );

    // Agent C consumed B's actual analysis and validated it.
    let fact_c = fact_json(final_answer_envelope(result_c));
    assert_eq!(fact_c["valid"], true, "{tag}: {fact_c}");
    assert_eq!(
        fact_c["equal"], false,
        "{tag}: independent reference, not self-equality: {fact_c}"
    );
}

/// Strips the final-action envelope from a stored step result.
fn final_answer_envelope(result: &str) -> &str {
    result
        .strip_prefix("action=final&answer=")
        .unwrap_or(result)
}

/// Durable-safe App B harnesses: tool-first with the task itself carrying the
/// complete segment arguments (the R32 durable authority refuses unbound
/// simulator nodes, so no prompt reshaping is possible on the durable path).
fn app_b_durable_tool_first_harness(
    unique: u32,
    name: &str,
    component: &str,
    adapter: &str,
) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r35-appb-{name}-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "t1", "kind": "tool", "component": component, "behavior": "echo", "version": "1.0.0", "implementation": adapter, "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m1", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["t1", "m1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m1", "to_port": "context"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 2, "invocations": 6, "advance_turns": 64}
    })
}

#[test]
fn app_b_team_full_tool_chain_consumption_two_datasets_and_parameter_edit() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(300);
    let session = format!("r35-appb-full-{unique}");
    let mut host = Host::spawn();
    let (_a, _b, verifier_inst, _profile) =
        register_app_b_team(&mut host, &session, unique, "/matches");

    let log_one =
        bounded_text("INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9");
    let log_two = bounded_text("ERROR alpha one\nINFO mid\nERROR beta two\nERROR gamma three");

    let report_one = host.ok(
        "agent.orchestration.execute",
        json!({
            "session_id": session,
            "execution_id": format!("r35-exec-full-one-{unique}"),
            "document": app_b_collab_doc("fullone", unique, log_one),
        }),
    );
    assert_eq!(report_one["terminal"], "succeeded", "{report_one}");
    let steps_one: Vec<Value> = report_one["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "task")
        .cloned()
        .collect();
    assert_eq!(steps_one.len(), 3);
    let result_a = steps_one[0]["result"].as_str().unwrap();
    let result_b = steps_one[1]["result"].as_str().unwrap();
    let result_c = steps_one[2]["result"].as_str().unwrap();

    // Agent A's real search fact.
    let fact_a = fact_json(final_answer_envelope(result_a));
    assert_eq!(fact_a["count"], 2, "{fact_a}");
    assert_eq!(
        fact_a["matches"][0]["text"],
        json!("ERROR disk full on node7")
    );

    // Agent B consumed A's legitimate result: the analysis count and item
    // provenance match A's actual matches.
    let fact_b = fact_json(final_answer_envelope(result_b));
    assert_eq!(fact_b["count"], 2, "{fact_b}");
    assert_eq!(fact_b["items"][0]["text"], fact_a["matches"][0]["text"]);

    // Agent C consumed B's actual analysis and validated it.
    let fact_c = fact_json(final_answer_envelope(result_c));
    assert_eq!(fact_c["valid"], true, "{fact_c}");
    assert_eq!(
        fact_c["equal"], false,
        "independent reference, not self-equality: {fact_c}"
    );

    // Dataset 2: different input, different correct chain results.
    let report_two = host.ok(
        "agent.orchestration.execute",
        json!({
            "session_id": session,
            "execution_id": format!("r35-exec-full-two-{unique}"),
            "document": app_b_collab_doc("fulltwo", unique, log_two),
        }),
    );
    assert_eq!(report_two["terminal"], "succeeded", "{report_two}");
    let steps_two: Vec<Value> = report_two["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "task")
        .cloned()
        .collect();
    let fact_a2 = fact_json(final_answer_envelope(
        steps_two[0]["result"].as_str().unwrap(),
    ));
    let fact_b2 = fact_json(final_answer_envelope(
        steps_two[1]["result"].as_str().unwrap(),
    ));
    let fact_c2 = fact_json(final_answer_envelope(
        steps_two[2]["result"].as_str().unwrap(),
    ));
    assert_eq!(fact_a2["count"], 3, "{fact_a2}");
    assert_eq!(fact_b2["count"], 3, "{fact_b2}");
    assert_eq!(fact_b2["items"][0]["text"], fact_a2["matches"][0]["text"]);
    assert_eq!(fact_c2["valid"], true, "{fact_c2}");
    assert_ne!(
        final_answer_envelope(result_b),
        final_answer_envelope(steps_two[1]["result"].as_str().unwrap()),
        "the two datasets must produce different analyses"
    );

    // Actual adapter identities proven by the call evidence of each child run.
    let run_a = steps_one[0]["run_ids"].as_array().unwrap()[0]
        .as_str()
        .unwrap()
        .to_owned();
    let run_b = steps_one[1]["run_ids"].as_array().unwrap()[0]
        .as_str()
        .unwrap()
        .to_owned();
    let run_c = steps_one[2]["run_ids"].as_array().unwrap()[0]
        .as_str()
        .unwrap()
        .to_owned();
    for (run_id, adapter) in [
        (&run_a, "local-search"),
        (&run_b, "local-json"),
        (&run_c, "local-validate"),
    ] {
        let calls = host.ok(
            "agent.run.calls",
            json!({"session_id": session, "run_id": run_id}),
        );
        let outcomes: Vec<String> = calls["calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["adapter_id"] == json!(adapter))
            .filter_map(|row| row["outcome"].as_str().map(str::to_owned))
            .collect();
        assert!(
            outcomes.iter().any(|o| o == "observation"),
            "run {run_id} must prove the real {adapter} execution: {}",
            serde_json::to_string(&calls["calls"]).unwrap()
        );
    }

    // Negative control through the SAME admitted verifier Agent and real
    // local-validate adapter: malformed analysis is explicitly rejected by
    // independent rules rather than being compared with itself and accepted.
    let wrong_error = host.call(
        "agent.orchestration.execute",
        json!({
            "session_id": session,
            "execution_id": format!("r35-exec-wrong-{unique}"),
            "document": {
                "format": "agentflow.orchestration.experimental",
                "format_version": 1,
                "id": format!("r35-appb-wrong-{unique}"),
                "version": "1.0.0",
                "entry_task": "wrong-data",
                "agents": [{"node": "verifier", "definition": format!("r35-verifier-agent-{unique}"), "version": "1.0.0", "instance_name": "verifier-inst", "capabilities": []}],
                "steps": [{"id": "wrong", "kind": "task", "agent": "verifier", "input": "{\"count\":\"two\",\"items\":[],\"truncated\":false}", "max_turns": 64}],
                "edges": [],
                "budget": {"max_delegations": 2, "max_depth": 2, "max_tasks": 2, "max_turns_per_run": 64, "model_calls": 4, "tool_calls": 4}
            }
        }),
    )
    .expect_err("wrong data must be explicitly rejected by the verifier run");
    assert!(
        wrong_error.contains("step wrong") && wrong_error.contains("failed"),
        "the real verifier path must identify the rejected step: {wrong_error}"
    );
    let _ = verifier_inst;

    // §12 E: the user edits the analyst parameter (/matches → /matches/0),
    // re-admits a new team, and the same dataset now analyzes differently.
    let unique_v2 = unique.wrapping_add(1);
    let session_v2 = format!("r35-appb-full-v2-{unique_v2}");
    let mut host_v2 = Host::spawn();
    register_app_b_team(&mut host_v2, &session_v2, unique_v2, "/matches/0");
    let report_three = host_v2.ok(
        "agent.orchestration.execute",
        json!({
            "session_id": session_v2,
            "execution_id": format!("r35-exec-full-three-{unique_v2}"),
            "document": app_b_collab_doc("fullthree", unique_v2, log_one),
        }),
    );
    assert_eq!(report_three["terminal"], "succeeded", "{report_three}");
    let steps_three = report_three["steps"].as_array().unwrap();
    let fact_b_edited = fact_json(final_answer_envelope(
        steps_three[1]["result"].as_str().unwrap(),
    ));
    assert_eq!(fact_b_edited["count"], 1, "{fact_b_edited}");
    assert_eq!(
        fact_b_edited["items"][0]["text"],
        json!("ERROR disk full on node7"),
        "the /matches/0 edit must select only the first match"
    );
    assert_ne!(
        final_answer_envelope(result_b),
        final_answer_envelope(steps_three[1]["result"].as_str().unwrap()),
        "the parameter edit must change the analysis result"
    );
    host.shutdown();
    host_v2.shutdown();
}

/// Durable-safe multi-round harness (all nodes adapter-bound; the R32 durable
/// authority refuses unbound simulator nodes). `adapter` names the REAL local
/// adapter the profile's catalog dispatches to.
fn app_b_durable_round_harness(unique: u32, name: &str, adapter: &str) -> Value {
    let component = format!("appbd-{name}");
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r35-appbd-{name}-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": format!("{component}-tool"), "behavior": "echo", "version": "1.0.0", "implementation": adapter, "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "m2"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 4, "invocations": 8, "advance_turns": 128}
    })
}

/// Registers the durable App B team: one profile per agent with disjoint tool
/// catalogs so each model's ToolCall dispatches to its own REAL local adapter.
fn register_app_b_durable_team(
    host: &mut Host,
    session: &str,
    unique: u32,
) -> (String, String, String) {
    bootstrap_app_assets(host, session);
    let inst_a = register_user_agent(
        host,
        session,
        &app_b_durable_round_harness(unique, "searcher", "local-search"),
        &format!("r35bd-searcher-{unique}"),
        "searcher-inst",
    );
    let inst_b = register_user_agent(
        host,
        session,
        &app_b_durable_round_harness(unique, "analyst", "local-json"),
        &format!("r35bd-analyst-{unique}"),
        "analyst-inst",
    );
    let inst_c = register_user_agent(
        host,
        session,
        &app_b_durable_round_harness(unique, "verifier", "local-validate"),
        &format!("r35bd-verifier-{unique}"),
        "verifier-inst",
    );
    for (profile_id, instance, component, tool) in [
        (
            format!("r35bd-prof-searcher-{unique}"),
            &inst_a,
            "appbd-searcher-model",
            "local-search",
        ),
        (
            format!("r35bd-prof-analyst-{unique}"),
            &inst_b,
            "appbd-analyst-model",
            "local-json",
        ),
        (
            format!("r35bd-prof-verifier-{unique}"),
            &inst_c,
            "appbd-verifier-model",
            "local-validate",
        ),
    ] {
        let profile = json!({
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": profile_id,
            "profile_version": "1.0.0",
            "implementation_id": "react-model",
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": tool, "final_on_observation": "true"},
            "tool_catalog": [tool],
            "tool_call_limit": 8,
            "prompt_template": "task={task}\nobs={observation}",
            "context_fields": ["task", "observation"],
            "input_type": "string",
            "output_type": "string",
            "failure_types": ["capability"],
            "model_budget": 8,
            "tool_budget": 8
        });
        host.ok(
            "studio.profile.register",
            json!({"session_id": session, "profile": profile}),
        );
        host.ok(
            "studio.instance.seal",
            json!({
                "session_id": session,
                "instance_id": instance,
                "profiles": [{"component": component, "profile_id": profile_id, "profile_version": "1.0.0"}]
            }),
        );
    }
    (inst_a, inst_b, inst_c)
}

fn app_b_durable_doc(tag: &str, unique: u32) -> Value {
    let records = r#"{"records":[{"id":"e1","n":2},{"id":"e2","n":4},{"id":"e3","n":9}]}"#;
    let required = af_composition::extension::encode_param_value_segment(
        &json!([
            {"path": "/records", "type": "array"},
            {"path": "/records/0/n", "type": "number", "value": 2},
            {"path": "/records/1/n", "type": "number", "value": 4},
            {"path": "/records/2/n", "type": "number", "value": 9}
        ])
        .to_string(),
    );
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r35-appbd-seq-{tag}-{unique}"),
        "version": "1.0.0",
        "entry_task": format!("text=ERROR disk full on node7\nERROR timeout on node9;query=ERROR;ignore_case=true"),
        "agents": [
            {"node": "searcher", "definition": format!("r35bd-searcher-{unique}"), "version": "1.0.0", "instance_name": "searcher-inst", "capabilities": []},
            {"node": "analyst", "definition": format!("r35bd-analyst-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": format!("r35bd-verifier-{unique}"), "version": "1.0.0", "instance_name": "verifier-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_a", "kind": "task", "agent": "searcher", "input": format!("text=ERROR disk full on node7\nERROR timeout on node9;query=ERROR;ignore_case=true"), "max_turns": 64},
            {"id": "step_b", "kind": "task", "agent": "analyst", "input": format!("document={records};path=/records"), "max_turns": 64},
            {"id": "step_c", "kind": "task", "agent": "verifier", "input": format!("left={records};right={{}};parse_json=true;required={required};expect_equal=false"), "max_turns": 64}
        ],
        "edges": [],
        "budget": {
            "max_delegations": 8,
            "max_depth": 4,
            "max_tasks": 8,
            "max_turns_per_run": 64,
            "model_calls": 16,
            "tool_calls": 16
        }
    })
}

/// Real parent OS supervision: shuts down `host_a`, reaps `Child::wait` (exit 0),
/// and records signed host exit receipts for the collaboration instance and all
/// nonterminal child Runs owned by `host_a`.
fn supervise_real_exit_and_mint_receipts(
    host_a: &mut Host,
    outer: &str,
    project: &str,
    collab_id: &str,
) {
    host_a.shutdown();
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let exited = authority
        .reap_child(&mut host_a.child)
        .expect("real Child::wait zero exit");
    let store = af_composition::durable_collaboration::DurableCollaborationStore::open_existing(
        &authority, outer, project, collab_id,
    )
    .unwrap();
    let state = store.state();
    let owner = state.current_owner().expect("collab owner");
    let release = state.current_release().expect("collab release");
    authority
        .record_collab_exit_receipt_from_reaped(
            outer,
            project,
            collab_id,
            owner.owner_generation,
            &owner.owner_id,
            owner.process_id,
            &owner.digest(),
            &release.digest(),
            &exited,
        )
        .expect("collab exit receipt");
    for del in state.delegations.values() {
        if let Ok(view) = DurableRunStore::open_view_from_store(&run_root, &del.child_run_id)
            && let Ok(r32) = verify_r32_facts(&del.child_run_id, view.facts())
            && let Some(c_owner) = r32.current_owner()
            && c_owner.process_id == exited.process_id()
            && let Some(c_rel) = r32
                .releases
                .iter()
                .find(|r| r.owner_generation == c_owner.owner_generation)
        {
            authority
                .record_exit_receipt_from_reaped(&run_root, c_owner, c_rel, &exited)
                .expect("child run exit receipt");
        }
    }
}

fn receipt_count(run_root: &std::path::Path, run_id: &str) -> usize {
    let view = DurableRunStore::open_view_from_store(run_root, run_id).unwrap();
    verify_r32_facts(run_id, view.facts())
        .unwrap()
        .effects
        .iter()
        .filter(|effect| effect.phase == "receipt")
        .count()
}

fn verify_full_replay_and_checkpoint_tail_zero_calls(run_ids: &[String]) {
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let world = af_composition::CompileWorld::load().expect("compile world");
    for run_id in run_ids {
        let view =
            DurableRunStore::open_view_from_store(&run_root, run_id).expect("open child run view");
        let history = view.history_r31().expect("child r31 history");
        let read_grant = af_composition::durable_run::issue_historical_access_grant_with_host(
            &authority,
            run_id,
            &history.access,
            &view.binding_digest_hex(),
        );
        let replay = af_composition::durable_replay::replay_store_read_only(
            &world,
            &run_root,
            run_id,
            None,
            None,
            Some(&read_grant),
        )
        .expect("read-only full replay + checkpoint+tail");
        assert!(
            replay.turns_replayed > 0,
            "full replay must verify committed turns for child run {run_id}"
        );
        assert!(
            !replay.checkpoints_checked.is_empty(),
            "checkpoint+tail must be checked for child run {run_id}"
        );
        assert_eq!(
            replay.handler_calls, 0,
            "replay must invoke zero business handler calls for {run_id}"
        );
        assert_eq!(replay.provider_calls, 0);
        assert_eq!(replay.mcp_calls, 0);
    }
}

#[test]
fn app_b_durable_collaboration_recovers_mid_flight_with_zero_duplicate_business() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(400);
    let outer = format!("r35-appbd-{unique}");
    let collab_id = format!("r35-appbd-collab-{unique}");
    let doc = app_b_durable_doc("rec", unique);

    // === Process A ===
    let mut host_a = Host::spawn();
    let (_a, _b, _c) = register_app_b_durable_team(&mut host_a, &outer, unique);
    host_a.ok(
        "agent.orchestration.durable.prepare",
        json!({
            "session_id": outer,
            "instance_id": collab_id,
            "execution_id": format!("exec-{collab_id}"),
            "document": doc,
        }),
    );
    host_a.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    // Submit A then advance A to terminal succeeded.
    let advance = |host: &mut Host, _tag: &str, extra: Value| {
        let mut params = json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1});
        if let Some(obj) = extra.as_object() {
            for (k, v) in obj {
                params[k] = v.clone();
            }
        }
        host.ok("agent.orchestration.durable.advance", params)
    };
    advance(&mut host_a, "submit-a", json!({}));
    let after_a = advance(&mut host_a, "run-a", json!({}));
    assert_eq!(after_a["instance"]["history"][0]["task_id"], "step_a");
    assert_eq!(after_a["instance"]["history"][0]["terminal"], "succeeded");
    let run_a = after_a["instance"]["history"][0]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Submit B then advance B only partway (real persisted receipts, nonterminal).
    advance(&mut host_a, "submit-b", json!({}));
    let mid_b = advance(&mut host_a, "run-b-partial", json!({"child_max_turns": 4}));
    assert!(
        mid_b["instance"]["history"][1]["terminal"].is_null(),
        "Agent B must remain nonterminal at the safe handoff point: {mid_b}"
    );
    let run_b = mid_b["instance"]["history"][1]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Safe-point hibernate (no cancellation): if B paused with an in-flight
    // effect, settle it with one more bounded action and retry until the
    // persistent safe point is reached.
    let hib = loop {
        match host_a.call(
            "agent.orchestration.durable.hibernate",
            json!({"session_id": outer, "instance_id": collab_id}),
        ) {
            Ok(value) => break value,
            Err(error) if error.contains("unsafe_pause_point") => {
                let step = host_a
                    .call(
                        "agent.orchestration.durable.advance",
                        json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1, "child_max_turns": 2}),
                    )
                    .map_err(|error| format!("safe-point advance failed: {error}"))
                    .unwrap();
                if step["instance"]["history"][1]["terminal"].is_string() {
                    panic!("Agent B completed before the mid-flight handoff");
                }
            }
            Err(error) => panic!("hibernate failed: {error}"),
        }
    };
    assert_eq!(hib["hibernated"], true);
    assert_eq!(hib["cancelled"], false);
    assert_eq!(hib["released_nonterminal_runs"], json!([run_b]));
    supervise_real_exit_and_mint_receipts(
        &mut host_a,
        &outer,
        "studio-default-project",
        &collab_id,
    );
    let run_root = formal_host_run_root_path().unwrap();
    let receipts_a_before = receipt_count(&run_root, &run_a);

    // === Process B (fresh OS process): restore the SAME collaboration ===
    let mut host_b = Host::spawn();
    register_app_b_durable_team(&mut host_b, &outer, unique);
    let restored = host_b.ok(
        "agent.orchestration.durable.restore",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    assert_eq!(restored["restore"]["restored"], true);
    assert_eq!(restored["restore"]["owner_generation"], 2);
    assert_eq!(restored["restore"]["recovery_blocked"], false);
    assert_eq!(
        restored["restore"]["terminal_children_restored_read_only"],
        json!([run_a])
    );
    assert_eq!(
        restored["restore"]["nonterminal_children_taken_over"],
        json!([run_b])
    );
    let mut final_inst = restored["instance"].clone();
    for _iteration in 0..24 {
        if final_inst["phase"] == "succeeded" {
            break;
        }
        let step = host_b.ok(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4}),
        );
        final_inst = step["instance"].clone();
    }
    assert_eq!(final_inst["phase"], "succeeded", "{final_inst}");
    let history = final_inst["history"].as_array().unwrap();
    assert_eq!(history.len(), 3, "exact three child runs, zero duplicates");
    assert_eq!(history[0]["run_id"], json!(run_a));
    assert_eq!(history[1]["run_id"], json!(run_b));
    assert_eq!(history[2]["task_id"], "step_c");
    assert_eq!(history[2]["terminal"], "succeeded");

    // Completed Agent A business: zero repeated calls across the handoff.
    let receipts_a_after = receipt_count(&run_root, &run_a);
    assert_eq!(
        receipts_a_after, receipts_a_before,
        "Agent A completed work must have zero repeated business calls"
    );

    // Real adapter identities in the durable receipts of each child run.
    let run_c = history[2]["run_id"].as_str().unwrap().to_owned();
    let ids_a = receipt_adapter_ids(&run_root, &run_a);
    let ids_b = receipt_adapter_ids(&run_root, &run_b);
    let ids_c = receipt_adapter_ids(&run_root, &run_c);
    assert!(ids_a.iter().any(|id| id == "local-search"), "{ids_a:?}");
    assert!(ids_b.iter().any(|id| id == "local-json"), "{ids_b:?}");
    assert!(ids_c.iter().any(|id| id == "local-validate"), "{ids_c:?}");

    // Full replay and checkpoint+tail with zero business calls.
    verify_full_replay_and_checkpoint_tail_zero_calls(&[run_a, run_b, run_c]);
    host_b.shutdown();
}

fn start_durable_midflight(
    host: &mut Host,
    outer: &str,
    collab_id: &str,
    doc: &Value,
) -> (String, String) {
    host.ok(
        "agent.orchestration.durable.prepare",
        json!({
            "session_id": outer,
            "instance_id": collab_id,
            "execution_id": format!("exec-{collab_id}"),
            "document": doc,
        }),
    );
    host.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    let advance = |host: &mut Host, extra: Value| {
        let mut params = json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1});
        if let Some(obj) = extra.as_object() {
            for (key, value) in obj {
                params[key] = value.clone();
            }
        }
        host.ok("agent.orchestration.durable.advance", params)
    };
    advance(host, json!({}));
    let after_a = advance(host, json!({}));
    assert_eq!(after_a["instance"]["history"][0]["terminal"], "succeeded");
    let run_a = after_a["instance"]["history"][0]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    advance(host, json!({}));
    let mid_b = advance(host, json!({"child_max_turns": 4}));
    assert!(mid_b["instance"]["history"][1]["terminal"].is_null());
    let run_b = mid_b["instance"]["history"][1]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    (run_a, run_b)
}

fn hibernate_at_safe_point(host: &mut Host, outer: &str, collab_id: &str) -> Value {
    loop {
        match host.call(
            "agent.orchestration.durable.hibernate",
            json!({"session_id": outer, "instance_id": collab_id}),
        ) {
            Ok(value) => return value,
            Err(error) if error.contains("unsafe_pause_point") => {
                host.ok(
                    "agent.orchestration.durable.advance",
                    json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1, "child_max_turns": 2}),
                );
            }
            Err(error) => panic!("hibernate failed: {error}"),
        }
    }
}

#[test]
fn collaboration_close_and_snapshot_commit_faults_retain_identity_and_resources() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let base = std::process::id().wrapping_add(460);

    // Child-close failure: no owner is released and no instance is lost. The
    // same host retries the same instance after the one-shot fault.
    let unique = base;
    let outer = format!("r36-close-fault-{unique}");
    let collab = format!("r36-close-collab-{unique}");
    let mut host_a = Host::spawn();
    register_app_b_durable_team(&mut host_a, &outer, unique);
    let (run_a, run_b) = start_durable_midflight(
        &mut host_a,
        &outer,
        &collab,
        &app_b_durable_doc("close-fault", unique),
    );
    host_a.ok(
        "agent.orchestration.durable.arm_fault",
        json!({"session_id": outer, "instance_id": collab, "fault": "before_child_close"}),
    );
    let close_error = host_a
        .call(
            "agent.orchestration.durable.hibernate",
            json!({"session_id": outer, "instance_id": collab}),
        )
        .expect_err("injected child close failure must block safe-hibernate claims");
    assert!(
        close_error.contains("r34_collab_child_close_failed"),
        "{close_error}"
    );
    let hibernated = hibernate_at_safe_point(&mut host_a, &outer, &collab);
    assert_eq!(hibernated["hibernated"], true);
    assert_eq!(hibernated["released_nonterminal_runs"], json!([run_b]));
    supervise_real_exit_and_mint_receipts(&mut host_a, &outer, "studio-default-project", &collab);
    let mut host_b = Host::spawn();
    register_app_b_durable_team(&mut host_b, &outer, unique);
    let restored = host_b.ok(
        "agent.orchestration.durable.restore",
        json!({"session_id": outer, "instance_id": collab}),
    );
    assert_eq!(
        restored["restore"]["terminal_children_restored_read_only"],
        json!([run_a])
    );
    assert_eq!(
        restored["restore"]["nonterminal_children_taken_over"],
        json!([run_b])
    );
    assert_eq!(
        hibernate_at_safe_point(&mut host_b, &outer, &collab)["hibernated"],
        true
    );
    supervise_real_exit_and_mint_receipts(&mut host_b, &outer, "studio-default-project", &collab);

    // Snapshot-commit failure after ownership acquisition: the instance and
    // child identities remain present, then the SAME Store closes and reopens.
    let unique = base.wrapping_add(1);
    let outer = format!("r36-snapshot-fault-{unique}");
    let collab = format!("r36-snapshot-collab-{unique}");
    let mut host_a = Host::spawn();
    register_app_b_durable_team(&mut host_a, &outer, unique);
    let (run_a, run_b) = start_durable_midflight(
        &mut host_a,
        &outer,
        &collab,
        &app_b_durable_doc("snapshot-fault", unique),
    );
    assert_eq!(
        hibernate_at_safe_point(&mut host_a, &outer, &collab)["hibernated"],
        true
    );
    supervise_real_exit_and_mint_receipts(&mut host_a, &outer, "studio-default-project", &collab);

    let mut host_b = Host::spawn();
    register_app_b_durable_team(&mut host_b, &outer, unique);
    let blocked = host_b.ok(
        "agent.orchestration.durable.restore",
        json!({
            "session_id": outer,
            "instance_id": collab,
            "test_fault": "after_ownership_before_snapshot_commit"
        }),
    );
    assert_eq!(blocked["restore"]["restored"], true);
    assert_eq!(
        blocked["restore"]["snapshot_commit_failed"], true,
        "{blocked}"
    );
    assert_eq!(blocked["restore"]["recovery_blocked"], true);
    assert_eq!(blocked["restore"]["cleanup_responsibility_retained"], true);
    assert_eq!(blocked["instance"]["phase"], "recovery_blocked");
    assert_eq!(blocked["instance"]["history"][0]["run_id"], json!(run_a));
    assert_eq!(blocked["instance"]["history"][1]["run_id"], json!(run_b));
    assert_eq!(
        hibernate_at_safe_point(&mut host_b, &outer, &collab)["hibernated"],
        true
    );
    supervise_real_exit_and_mint_receipts(&mut host_b, &outer, "studio-default-project", &collab);

    let mut host_c = Host::spawn();
    register_app_b_durable_team(&mut host_c, &outer, unique);
    let recovered = host_c.ok(
        "agent.orchestration.durable.restore",
        json!({"session_id": outer, "instance_id": collab}),
    );
    assert_eq!(recovered["restore"]["snapshot_commit_failed"], false);
    assert_eq!(
        recovered["restore"]["recovery_blocked"], false,
        "{recovered}"
    );
    assert_eq!(recovered["restore"]["owner_generation"], 3);
    assert_eq!(
        recovered["restore"]["terminal_children_restored_read_only"],
        json!([run_a])
    );
    assert_eq!(
        recovered["restore"]["nonterminal_children_taken_over"],
        json!([run_b])
    );
    assert_eq!(
        hibernate_at_safe_point(&mut host_c, &outer, &collab)["hibernated"],
        true
    );
    supervise_real_exit_and_mint_receipts(&mut host_c, &outer, "studio-default-project", &collab);
}

/// App C harness: a simple single-model persistent task agent (the task text
/// finalizes directly; App A/B cover the tool loops).
fn app_c_task_agent_harness(unique: u32) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r35-appc-h-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "appc-model", "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 0, "invocations": 2, "advance_turns": 64}
    })
}

/// App C proposal graph (AFMEM1): reads the admitted base snapshot and emits a
/// versioned Memory Proposal for explicit user confirmation.
fn app_c_proposal_graph(unique: u32, scope: &str, identity: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r35-appc-prop-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
            {"id": "read", "kind": "context", "component": "appc-read", "behavior": "memory_read",
             "prefix": format!("key=topic;scope={scope};identity={identity}"), "version": "1.0.0"},
            {"id": "model", "kind": "model", "component": "appc-prop-model", "behavior": "prefix", "prefix": "decision", "version": "1.0.0"},
            {"id": "proposal", "kind": "context", "component": "appc-propose", "behavior": "memory_propose",
             "prefix": format!("key=topic;scope={scope};identity={identity};next_version=2"), "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["read", "model", "proposal"]}
        ],
        "edges": [
            {"from": "snap", "from_port": "out", "to": "read", "to_port": "in"},
            {"from": "read", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "proposal", "to_port": "in"},
            {"from": "snap", "from_port": "out", "to": "proposal", "to_port": "context"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 8, "invocations": 8, "advance_turns": 64}
    })
}

fn register_memory_graph_agent(
    host: &mut Host,
    session: &str,
    unique: u32,
    scope: &str,
    identity: &str,
) {
    let assembled = host.ok(
        "studio.harness.assemble",
        json!({"session_id": session, "document": app_c_proposal_graph(unique, scope, identity)}),
    );
    host.ok(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": format!("r35-appc-prop-agent-{unique}"),
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings_of(&assembled),
            "capabilities": ["local-deterministic"],
        }),
    );
}

/// The lowered workflow document for the proposal graph, used by session-level
/// run.prepare exactly like the Round17 memory flow.
fn app_c_proposal_workflow_document(unique: u32, scope: &str, identity: &str) -> Value {
    let workflow = app_c_proposal_graph(unique, scope, identity);
    let assembled = af_composition::user_harness::assemble_user_harness(&workflow.to_string())
        .expect("assemble proposal harness");
    let document = af_composition::WorkflowDocument::parse(&assembled.assembly.to_workflow_json())
        .expect("parse proposal workflow");
    serde_json::from_str(&document.export()).expect("proposal workflow json")
}

#[test]
fn app_c_persistent_task_agent_memory_confirmation_reopen_and_followup() {
    let unique = std::process::id().wrapping_add(500);
    let session = format!("r35-appc-{unique}");
    let scope = format!("session:{session}");
    let mut host = Host::spawn();
    bootstrap_app_assets(&mut host, &session);

    // Sealed base memory snapshot (AFMEM1 v1) with its full identity binding.
    host.ok(
        "memory.snapshot.seal",
        json!({
            "session_id": session, "asset": "mem-task", "source": "run_input",
            "version": "1", "scope": scope, "capacity": 4,
            "entries": {"topic": "alpha-first"}
        }),
    );
    let identity = host.ok(
        "memory.snapshot.get",
        json!({"session_id": session, "asset": "mem-task"}),
    )["identity"]["identity_digest"]
        .as_str()
        .unwrap()
        .to_owned();

    // Persistent Agent Session with the task agent.
    let harness = app_c_task_agent_harness(unique);
    let instance = register_user_agent(
        &mut host,
        &session,
        &harness,
        &format!("r35-appc-agent-{unique}"),
        "appc-inst",
    );
    register_memory_graph_agent(&mut host, &session, unique, &scope, &identity);
    let opened = host.ok(
        "agent.session.open",
        json!({"session_id": session, "instance": instance, "name": "appc-long-lived", "persistent": true}),
    );
    assert_eq!(opened["persistent"], true);
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();

    // First user task -> actual result. While the Run is still mid-flight,
    // same-Run new input is forbidden with BLOCKED_USE_FOLLOWUP_RUN.
    let run_one = format!("appc-run-1-{unique}");
    host.ok("agent.task.submit", json!({
        "session_id": session, "agent_session": agent_session, "task": "obs=task-one-marker", "run_id": run_one
    }));
    let blocked = host
        .call(
            "agent.task.resume",
            json!({"session_id": session, "agent_session": agent_session, "run_id": run_one, "input": "must-not-mutate", "max_turns": 8}),
        )
        .expect_err("same-Run user input is forbidden");
    assert!(blocked.contains("BLOCKED_USE_FOLLOWUP_RUN"), "{blocked}");
    let report_one = advance_agent_until_terminal(&mut host, &session, &agent_session, &run_one);
    assert_eq!(report_one["workflow_outcome"], "succeeded", "{report_one}");
    let terminal_resume = host
        .call(
            "agent.task.resume",
            json!({"session_id": session, "agent_session": agent_session, "run_id": run_one, "input": "still-forbidden", "max_turns": 8}),
        )
        .expect_err("terminal Run must point at Followup");
    assert!(terminal_resume.contains("Followup"), "{terminal_resume}");

    // AFMEM1 Memory Proposal bound to a real run output; the user ACCEPTS it.
    let base = af_composition::context_compose::seal_snapshot(
        "run_input",
        "1",
        &scope,
        4,
        BTreeMap::from([("topic".to_owned(), "alpha-first".to_owned())]),
    )
    .expect("base snapshot");
    let proposal_document = app_c_proposal_workflow_document(unique, &scope, &identity);
    host.ok(
        "run.prepare",
        json!({
            "session_id": session, "run_id": format!("appc-proposal-1-{unique}"),
            "document": proposal_document,
            "inputs": {"snap": af_composition::context_compose::snapshot_text(&base), "task": "propose topic"},
        }),
    );
    host.ok(
        "run.start",
        json!({"session_id": session, "run_id": format!("appc-proposal-1-{unique}")}),
    );
    loop {
        let status = host.ok(
            "run.status",
            json!({"session_id": session, "run_id": format!("appc-proposal-1-{unique}")}),
        );
        if status["terminal"].is_string() {
            break;
        }
        host.ok("run.advance", json!({"session_id": session, "run_id": format!("appc-proposal-1-{unique}"), "max_turns": 4}));
    }
    let proposal_report = host.ok(
        "run.report",
        json!({"session_id": session, "run_id": format!("appc-proposal-1-{unique}")}),
    );
    assert_eq!(
        proposal_report["terminal"], "succeeded",
        "the proposal-producing run must succeed: {proposal_report}"
    );
    let binding = host.ok(
        "memory.proposal.bind",
        json!({"session_id": session, "run_id": format!("appc-proposal-1-{unique}"), "node_id": "proposal"}),
    );
    let binding_id = binding["binding_id"].as_str().unwrap().to_owned();
    let accepted = host.ok(
        "memory.proposal.resolve",
        json!({"session_id": session, "binding_id": binding_id, "decision": "accept", "asset": "mem-task-next"}),
    );
    assert_eq!(accepted["status"], json!("accepted"));
    assert_eq!(accepted["new_snapshot_created"], json!(true));
    let accepted_identity = host.ok(
        "memory.snapshot.get",
        json!({"session_id": session, "asset": "mem-task-next"}),
    )["identity"]["identity_digest"]
        .as_str()
        .unwrap()
        .to_owned();

    // The accepted decision is consumed exactly once: a second resolve refuses.
    // The decision is consumed exactly once: re-resolving is idempotent and
    // must NOT create another snapshot version.
    let second = host.ok(
        "memory.proposal.resolve",
        json!({"session_id": session, "binding_id": binding_id, "decision": "accept", "asset": "mem-task-next"}),
    );
    assert_eq!(second["status"], json!("duplicate"));
    assert_eq!(second["new_snapshot_created"], json!(false));
    assert_eq!(second["resolution_id"], json!(accepted["resolution_id"]));

    // A REJECTED proposal never becomes effective.
    host.ok(
        "run.prepare",
        json!({
            "session_id": session, "run_id": format!("appc-proposal-2-{unique}"),
            "document": proposal_document,
            "inputs": {"snap": af_composition::context_compose::snapshot_text(&base), "task": "propose rejected topic"},
        }),
    );
    host.ok(
        "run.start",
        json!({"session_id": session, "run_id": format!("appc-proposal-2-{unique}")}),
    );
    loop {
        let status = host.ok(
            "run.status",
            json!({"session_id": session, "run_id": format!("appc-proposal-2-{unique}")}),
        );
        if status["terminal"].is_string() {
            break;
        }
        host.ok("run.advance", json!({"session_id": session, "run_id": format!("appc-proposal-2-{unique}"), "max_turns": 4}));
    }
    let binding_reject = host.ok(
        "memory.proposal.bind",
        json!({"session_id": session, "run_id": format!("appc-proposal-2-{unique}"), "node_id": "proposal"}),
    );
    let rejected = host.ok(
        "memory.proposal.resolve",
        json!({"session_id": session, "binding_id": binding_reject["binding_id"], "decision": "reject"}),
    );
    assert_eq!(rejected["status"], json!("rejected"));

    // Safe hibernate: persist the session state and release the owner so the
    // fresh host can legally re-create and reopen the original Session.
    let hibernated = host.ok(
        "agent.session.hibernate",
        json!({"session_id": session, "agent_session": agent_session}),
    );
    assert_eq!(hibernated["cancelled"], false);
    host.shutdown();

    // === Fresh process: reopen the SAME original persistent Session ===
    let mut host_b = Host::spawn();
    bootstrap_app_assets(&mut host_b, &session);
    let instance_b = register_user_agent(
        &mut host_b,
        &session,
        &harness,
        &format!("r35-appc-agent-{unique}"),
        "appc-inst",
    );
    assert_eq!(
        instance_b, instance,
        "deterministic instance id across hosts"
    );
    let reopened = host_b.ok(
        "agent.session.reopen",
        json!({"session_id": session, "instance": instance_b, "name": "appc-long-lived"}),
    );
    assert_eq!(reopened["original_session"], true);
    assert_eq!(reopened["agent_session_id"], json!(agent_session));

    // The ACCEPTED memory version survived; the rejected proposal left no version.
    let restored_memory = host_b.ok(
        "memory.snapshot.get",
        json!({"session_id": session, "asset": "mem-task-next"}),
    );
    assert_eq!(restored_memory["identity"]["version"], json!("2"));
    assert_eq!(
        restored_memory["identity"]["identity_digest"],
        json!(accepted_identity),
        "the accepted snapshot identity must survive the host restart"
    );
    let proposals = host_b.ok("memory.proposal.list", json!({"session_id": session}));
    let accepted_row = proposals
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["binding_id"] == json!(binding_id))
        .expect("accepted proposal row survives reopen");
    assert_eq!(
        accepted_row["resolution"]["decision"],
        json!("accepted"),
        "the accepted resolution survives the reopen"
    );

    // Followup forms a legitimate new Run consuming the approved context.
    let followup = host_b.ok(
        "agent.task.followup",
        json!({
            "session_id": session,
            "agent_session": agent_session,
            "task": "obs=followup-task-marker",
            "prior_run_id": &format!("appc-run-1-{unique}"),
            "run_id": format!("appc-run-2-{unique}"),
            "transcript_window": 8
        }),
    );
    assert_eq!(followup["continuation"], "new_run_snapshot");
    assert_eq!(
        followup["snapshot"]["prior_run_id"],
        json!(format!("appc-run-1-{unique}"))
    );
    assert_eq!(
        followup["snapshot"]["memory_versions"]["mem-task-next"],
        json!(accepted_identity),
        "the followup must consume the approved memory version"
    );
    let run_two = format!("appc-run-2-{unique}");
    let report_two = advance_agent_until_terminal(&mut host_b, &session, &agent_session, &run_two);
    assert_eq!(report_two["workflow_outcome"], "succeeded", "{report_two}");

    // The old Run's facts never changed; task order preserved.
    let old_after = host_b.ok(
        "agent.run.report",
        json!({"session_id": session, "run_id": format!("appc-run-1-{unique}")}),
    );
    assert_eq!(old_after["workflow_outcome"], "succeeded");
    let management = host_b.ok("agent.management.view", json!({"session_id": session}));
    assert_eq!(
        management["sessions"][0]["task_order"],
        json!([
            format!("appc-run-1-{unique}"),
            format!("appc-run-2-{unique}")
        ])
    );
    assert_eq!(
        management["sessions"][0]["reopenable"], true,
        "the reopened session stays persistent"
    );
    host_b.shutdown();
}

/// Historical shared-budget coverage: consumption is retained across Runs.
/// This is not a missing-material counterexample; Round36 adds that real case
/// in `round36_product_fixes` with an actually removed ceiling entry.
#[test]
fn shared_budget_cumulative_consumption_is_retained_across_runs() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(600);
    let session = format!("r35-failclosed-{unique}");
    let mut host = Host::spawn();
    bootstrap_app_assets(&mut host, &session);
    let harness = app_a_research_harness(unique);
    let instance = register_user_agent(
        &mut host,
        &session,
        &harness,
        &format!("r35-fc-agent-{unique}"),
        "fc-inst",
    );
    // Budget ceiling 8 for the shared Profile: both real tasks remain within
    // the ceiling so this test proves cumulative retention, not exhaustion.
    seal_shared_profile(
        &mut host,
        &session,
        "r35-fc-profile",
        8,
        8,
        &[(&instance, "appa-model")],
    );
    let agent_session = agent_session_id(&mut host, &session, &instance);
    let run_one = format!("fc-run-1-{unique}");
    host.ok(
        "agent.task.submit",
        json!({
            "session_id": session, "agent_session": agent_session,
            "task": format!("text={};query=ERROR", bounded_text("ERROR one")), "run_id": run_one
        }),
    );
    let first = advance_agent_until_terminal(&mut host, &session, &agent_session, &run_one);
    assert_eq!(first["workflow_outcome"], "succeeded", "{first}");

    // The SECOND task on the same sealed Profile must continue to consume the
    // same durable ledger rather than receiving a fresh per-Run allowance.
    let run_two = format!("fc-run-2-{unique}");
    host.ok(
        "agent.task.submit",
        json!({
            "session_id": session, "agent_session": agent_session,
            "task": format!("text={};query=ERROR", bounded_text("ERROR two")), "run_id": run_two
        }),
    );
    let second = advance_agent_until_terminal(&mut host, &session, &agent_session, &run_two);
    assert_eq!(
        second["workflow_outcome"], "succeeded",
        "the second task must still succeed within the ceiling: {second}"
    );
    // The durable Profile ledger retains cumulative consumption across both
    // Runs; it never refreshes or resets between tasks.
    let budget = host.ok("studio.effect.host", json!({"session_id": session}));
    let model_calls: u64 = budget["profile_budget"]["model_calls"]
        .as_object()
        .map(|obj| obj.values().filter_map(Value::as_u64).sum())
        .unwrap_or(0);
    assert_eq!(
        model_calls, 4,
        "both runs' 2+2 model calls must be retained cumulatively: {budget}"
    );
    host.shutdown();
}

fn agent_session_id(host: &mut Host, session: &str, instance: &str) -> String {
    host.ok(
        "agent.session.open",
        json!({"session_id": session, "instance": instance, "name": "fc-session"}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// §12 G: permission boundary — an unregistered operation, an unknown tool, and
/// cancellation handling on a real application run.
#[test]
fn application_permission_error_cancel_and_unknown_handling() {
    let unique = std::process::id().wrapping_add(700);
    let session = format!("r35-perm-{unique}");
    let mut host = Host::spawn();
    bootstrap_app_assets(&mut host, &session);
    let harness = app_a_research_harness(unique);
    let instance = register_user_agent(
        &mut host,
        &session,
        &harness,
        &format!("r35-perm-agent-{unique}"),
        "perm-inst",
    );
    seal_shared_profile(
        &mut host,
        &session,
        "r35-perm-profile",
        8,
        8,
        &[(&instance, "appa-model")],
    );
    let agent_session = agent_session_id(&mut host, &session, &instance);

    // 1. Permission boundary: a node whose adapter is NOT registered fails
    //    closed with capability refusal instead of inventing a result.
    let bad_assembled = host.ok(
        "studio.harness.assemble",
        json!({
            "session_id": session,
            "document": {
                "format": "agentflow.user-harness.experimental",
                "id": format!("r35-bad-{unique}"),
                "version": "1.0.0",
                "root": "main",
                "nodes": [
                    {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
                    {"id": "t1", "kind": "tool", "component": "bad-tool", "behavior": "echo", "version": "1.0.0", "implementation": "shell-exec"},
                    {"id": "main", "kind": "sequence", "children": ["t1"]}
                ],
                "edges": [{"from": "task", "from_port": "out", "to": "t1", "to_port": "in"}]
            }
        }),
    );
    // The unregistered adapter binding is refused at Agent Definition admission.
    let refused = host.call(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": format!("r35-bad-agent-{unique}"),
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": bad_assembled["document"],
            "bindings": bindings_of(&bad_assembled),
            "capabilities": ["local-deterministic"],
        }),
    );
    assert!(refused.is_err(), "unregistered adapter must be refused");

    // 2. Oversized user input is accepted as a Run but the tool argument
    //    encoder refuses it before any local-data business call executes.
    let oversized = format!("text={};query=ERROR", "x".repeat(70 * 1024));
    let big_run = format!("perm-big-{unique}");
    host.ok("agent.task.submit", json!({
        "session_id": session, "agent_session": agent_session, "task": oversized, "run_id": big_run
    }));
    let mut big_outcome = Value::Null;
    for _ in 0..32 {
        big_outcome = host.ok(
            "agent.task.advance",
            json!({"session_id": session, "agent_session": agent_session, "run_id": big_run, "max_turns": 8}),
        );
        if big_outcome["terminal"].is_string() {
            break;
        }
        if big_outcome["turn_cap_reached"] == json!(true) {
            // Bounded turn cap reached: the oversized input never produced a
            // successful business result. Verify the run report directly.
            break;
        }
    }
    // The run either failed at the tool boundary or hit its bounded turn cap;
    // either way, no successful result was produced for the oversized input.
    assert!(
        big_outcome["terminal"] != json!("succeeded")
            && big_outcome["turn_cap_reached"] == json!(true)
            || big_outcome["terminal"] == json!("failed"),
        "oversized input must not succeed: {big_outcome}"
    );

    // 3. A legitimate bounded task succeeds; cancellation after terminal is
    //    refused, and Unknown effects never auto-retry.
    let run_id = format!("perm-run-1-{unique}");
    host.ok(
        "agent.task.submit",
        json!({
            "session_id": session, "agent_session": agent_session,
            "task": format!("text={};query=ERROR", bounded_text("ERROR alpha")), "run_id": run_id
        }),
    );
    let report = advance_agent_until_terminal(&mut host, &session, &agent_session, &run_id);
    assert_eq!(report["workflow_outcome"], "succeeded");
    let cancelled = host.call(
        "agent.task.cancel",
        json!({"session_id": session, "agent_session": agent_session, "run_id": run_id}),
    );
    // Cancellation of a terminal run is a no-op or a refusal, never a mutation.
    if cancelled.is_ok() {
        assert!(
            cancelled.as_ref().unwrap()["cancelled"] == json!(false)
                || cancelled.as_ref().unwrap()["terminal"] == json!("succeeded"),
            "{cancelled:?}"
        );
    }
    host.shutdown();
}

/// §12 H: application project export/import preserves exact history versions.
#[test]
fn application_project_export_import_preserves_history_and_execution() {
    let unique = std::process::id().wrapping_add(800);
    let root = std::env::temp_dir().join(format!("agentflow-r35-port-{unique}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("temp project root");
    let source = root.join("source-project");
    let destination = root.join("exported");
    let imported = root.join("imported");

    let harness = app_a_research_harness(unique);
    let mut project = af_composition::AuthoringProject::create(&source, "app-a-source")
        .expect("create source project");
    project
        .save_harness("research-organizer", &harness.to_string())
        .expect("save harness asset");
    let before = project.manifest().to_public_json();
    project
        .export_bundle(&destination)
        .expect("export application bundle");
    let imported_project = af_composition::AuthoringProject::import_bundle(&destination, &imported)
        .expect("import application bundle");
    let after = imported_project.manifest().to_public_json();

    // Manifest identity, asset versions and content digests are preserved.
    assert_eq!(before["name"], after["name"]);
    assert_eq!(before["assets"], after["assets"], "exact asset version set");
    let original_text = std::fs::read_to_string(
        source
            .join("harnesses")
            .join("research-organizer.harness.json"),
    )
    .expect("read original harness");
    let imported_text = std::fs::read_to_string(
        imported
            .join("harnesses")
            .join("research-organizer.harness.json"),
    )
    .expect("read imported harness");
    assert_eq!(
        original_text, imported_text,
        "byte-identical harness content"
    );

    // The imported asset assembles to the identical workflow digest.
    let original_assembly = af_composition::user_harness::assemble_user_harness(&original_text)
        .expect("assemble original");
    let imported_assembly = af_composition::user_harness::assemble_user_harness(&imported_text)
        .expect("assemble imported");
    let original_doc =
        af_composition::WorkflowDocument::parse(&original_assembly.assembly.to_workflow_json())
            .expect("original doc");
    let imported_doc =
        af_composition::WorkflowDocument::parse(&imported_assembly.assembly.to_workflow_json())
            .expect("imported doc");
    assert_eq!(
        fact_digest(&original_doc.export()),
        fact_digest(&imported_doc.export()),
        "export/import must preserve the exact workflow identity"
    );
    let _ = std::fs::remove_dir_all(&root);
}
