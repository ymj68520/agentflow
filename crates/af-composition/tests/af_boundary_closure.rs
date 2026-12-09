//! AF Boundary Closure (AF-BC1..AF-BC4) dedicated acceptance target.
//!
//! One focused test per defect, each driving the real product components
//! (SessionManager dispatch, registered local adapters and orchestration
//! instances). Legacy targets are not widened here.
#![forbid(unsafe_code)]

use af_composition::SessionManager;
use af_composition::adapter::{ToolAdapter, ToolRequest, ToolResult};
use af_composition::local_data::{LocalDataOperation, LocalDataToolAdapter};
use serde_json::{Value, json};

fn enc(value: &str) -> String {
    value
        .replace('%', "%25")
        .replace(';', "%3B")
        .replace('&', "%26")
        .replace('|', "%7C")
}

fn tool_args(pairs: &[(&str, Value)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| {
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                other => format!("json:{other}"),
            };
            format!("{name}={}", enc(&text))
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn decode_tool_observation(observation: &str) -> Value {
    let body = observation
        .split_once(":json:")
        .map_or(observation, |(_, rest)| rest);
    let body = body.strip_prefix("json:").unwrap_or(body);
    serde_json::from_str(body).expect("json observation")
}

fn invoke_tool(
    operation: LocalDataOperation,
    pairs: &[(&str, Value)],
) -> ToolResult {
    let adapter =
        LocalDataToolAdapter::new("af-boundary", "1.0.0", operation).expect("adapter");
    adapter.invoke(&ToolRequest {
        invocation_id: "af-boundary#1".to_owned(),
        component: "af-boundary".to_owned(),
        tool: "af-boundary".to_owned(),
        args: tool_args(pairs),
        context: String::new(),
        attempt: 1,
    })
}

fn run_tool(operation: LocalDataOperation, pairs: &[(&str, Value)]) -> Value {
    match invoke_tool(operation, pairs) {
        ToolResult::Observation { observation } => decode_tool_observation(&observation),
        ToolResult::Fault(fault) => panic!("unexpected fault: {fault:?}"),
    }
}

fn try_tool(
    operation: LocalDataOperation,
    pairs: &[(&str, Value)],
) -> Result<Value, af_composition::adapter::AdapterFault> {
    match invoke_tool(operation, pairs) {
        ToolResult::Observation { observation } => {
            Ok(decode_tool_observation(&observation))
        }
        ToolResult::Fault(fault) => Err(fault),
    }
}

fn dispatch(manager: &mut SessionManager, op: &str, params: Value) -> Value {
    let response = manager.dispatch(&json!({
        "request_id": format!("req-{op}"),
        "op": op,
        "params": params,
    }));
    response
}

fn ok(manager: &mut SessionManager, op: &str, params: Value) -> Value {
    let response = dispatch(manager, op, params);
    assert!(
        response["ok"].as_bool().unwrap_or(false),
        "op {op} failed: {response}"
    );
    response["data"].clone()
}

fn tool_first_harness(id: &str, component: &str, adapter: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "format_version": 1,
        "id": id,
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": format!("{component}-model"),
             "behavior": "react_model", "version": "1.0.0", "implementation": "react-model",
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": format!("{component}-tool"),
             "behavior": "echo", "version": "1.0.0", "implementation": adapter,
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": format!("{component}-model"),
             "behavior": "react_model", "version": "1.0.0", "implementation": "react-model",
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "m2"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 4, "invocations": 8, "advance_turns": 64}
    })
}

fn bindings_of(assembly: &Value) -> Vec<Value> {
    let mut unique = std::collections::BTreeMap::new();
    for row in assembly["implementation_bindings"].as_array().unwrap() {
        let comp = row["component"].as_str().unwrap().to_owned();
        unique.insert(
            comp.clone(),
            json!({"component": comp, "adapter_id": row["implementation_id"], "role": row["role"]}),
        );
    }
    unique.into_values().collect()
}

fn register_agent(
    manager: &mut SessionManager,
    session: &str,
    agent_id: &str,
    instance: &str,
    component: &str,
    adapter: &str,
    template: &str,
) -> String {
    let harness = tool_first_harness(&format!("{agent_id}-harness"), component, adapter);
    let assembled = ok(
        manager,
        "studio.harness.assemble",
        json!({"session_id": session, "document": harness}),
    );
    ok(
        manager,
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": agent_id,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings_of(&assembled),
            "capabilities": ["local-deterministic", "local_data_read"]
        }),
    );
    let created = ok(
        manager,
        "agent.instantiate",
        json!({"session_id": session, "definition": agent_id, "version": "1.0.0", "name": instance}),
    );
    let instance_id = created["instance_id"].as_str().unwrap().to_owned();
    ok(
        manager,
        "studio.profile.register",
        json!({"session_id": session, "profile": {
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": format!("{agent_id}-profile"),
            "profile_version": "1.0.0",
            "implementation_id": "react-model",
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": adapter, "final_on_observation": "true",
                       "args_template": template},
            "tool_catalog": [adapter],
            "tool_call_limit": 64,
            "prompt_template": "task={task}\nobs={observation}",
            "context_fields": ["task", "observation"],
            "input_type": "string", "output_type": "string",
            "failure_types": ["capability"],
            "model_budget": 64, "tool_budget": 64
        }}),
    );
    ok(
        manager,
        "studio.instance.seal",
        json!({"session_id": session, "instance_id": instance_id,
               "profiles": [{"component": format!("{component}-model"),
                             "profile_id": format!("{agent_id}-profile"),
                             "profile_version": "1.0.0"}]}),
    );
    instance_id
}

fn session_with_search(manager: &mut SessionManager, session: &str) {
    ok(manager, "session.create", json!({"session_id": session}));
    ok(
        manager,
        "agent.registry.bootstrap",
        json!({"session_id": session}),
    );
    ok(
        manager,
        "studio.tool.local.register",
        json!({"session_id": session, "adapter_id": "b14-search", "version": "1.0.0",
               "operation": "local-text-search@1", "result_cap": 128}),
    );
    ok(
        manager,
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    ok(
        manager,
        "studio.worker.enable",
        json!({"session_id": session}),
    );
    register_agent(
        manager,
        session,
        "b14-def",
        "b14-inst",
        "b14-c",
        "b14-search",
        "text={task};query=BETA",
    );
}

fn sequence_document(entry_task: &str) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "b14-doc",
        "version": "1.0.0",
        "entry_task": entry_task,
        "agents": [
            {"node": "search", "definition": "b14-def", "version": "1.0.0",
             "instance_name": "b14-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "s-search", "kind": "task", "agent": "search", "input": "entry", "max_turns": 8},
            {"id": "seq", "kind": "sequence", "chain": ["s-search"]}
        ],
        "edges": [],
        "budget": {"max_delegations": 4, "max_depth": 4, "max_tasks": 4,
                   "max_turns_per_run": 8, "model_calls": 8, "tool_calls": 8}
    })
}

fn literal_document(entry_task: &str, literal: &str) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "b14-literal-doc",
        "version": "1.0.0",
        "entry_task": entry_task,
        "agents": [
            {"node": "search", "definition": "b14-def", "version": "1.0.0",
             "instance_name": "b14-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "s-search", "kind": "task", "agent": "search", "input": literal, "max_turns": 8}
        ],
        "edges": [],
        "budget": {"max_delegations": 4, "max_depth": 4, "max_tasks": 4,
                   "max_turns_per_run": 8, "model_calls": 8, "tool_calls": 8}
    })
}

fn drive_instance(manager: &mut SessionManager, session: &str, instance_id: &str) -> Value {
    ok(
        manager,
        "agent.orchestration.instance.start",
        json!({"session_id": session, "instance_id": instance_id}),
    );
    for _ in 0..64 {
        let view = ok(
            manager,
            "agent.orchestration.instance.advance",
            json!({"session_id": session, "instance_id": instance_id, "max_actions": 1}),
        );
        let phase = view["phase"].as_str().unwrap_or_default();
        if matches!(phase, "succeeded" | "failed" | "cancelled" | "closed") {
            break;
        }
    }
    ok(
        manager,
        "agent.orchestration.instance.inspect",
        json!({"session_id": session, "instance_id": instance_id}),
    )
}

fn tool_outputs(manager: &mut SessionManager, session: &str, snapshot: &Value) -> Vec<String> {
    let mut outputs = Vec::new();
    for attempt in snapshot["history"].as_array().cloned().unwrap_or_default() {
        let Some(run_id) = attempt["run_id"].as_str() else {
            continue;
        };
        let report = ok(
            manager,
            "agent.run.report",
            json!({"session_id": session, "run_id": run_id}),
        );
        for row in report["invocation_rows"]
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            if row["node_id"] == json!("t1") {
                if let Some(output) = row["handler_output"].as_str() {
                    outputs.push(output.to_owned());
                }
            }
        }
    }
    outputs
}

// ---------------------------------------------------------------------------
// AF-B14: an invalid supplied entry input is rejected, never silently replaced
// by the definition's default task.
// ---------------------------------------------------------------------------

#[test]
fn b14_non_string_entry_input_is_rejected_without_retaining_an_instance() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "af-bc1-b14-types";
    session_with_search(&mut manager, session);
    for (index, value) in [
        json!({"text": "ALPHA", "query": "BETA"}),
        json!(["ALPHA", "BETA"]),
        json!(""),
        json!("   "),
        json!(7),
        json!(true),
        Value::Null,
    ]
    .into_iter()
    .enumerate()
    {
        let response = dispatch(
            &mut manager,
            "agent.orchestration.instance.prepare",
            json!({
                "session_id": session,
                "instance_id": format!("b14-instance-{index}"),
                "execution_id": format!("b14-exec-{index}"),
                "document": sequence_document("text=ALPHA\nBETA;query=ALPHA"),
                "entry_input": value,
            }),
        );
        assert!(
            !response["ok"].as_bool().unwrap_or(false),
            "invalid entry input must be rejected: {response}"
        );
        assert_eq!(
            response["error"]["code"].as_str(),
            Some("orchestration_entry_input_rejected"),
            "{response}"
        );
        let list = ok(
            &mut manager,
            "agent.orchestration.instance.list",
            json!({"session_id": session}),
        );
        assert!(
            list["instances"].as_array().is_none_or(Vec::is_empty),
            "a rejected prepare must leave no retained instance: {list}"
        );
    }
    ok(&mut manager, "shutdown", json!({}));
}

#[test]
fn b14_valid_entry_input_is_consumed_and_literal_inputs_stay_fixed() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "af-bc1-b14-binding";
    session_with_search(&mut manager, session);
    let prepared = ok(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": session,
            "instance_id": "b14-valid",
            "execution_id": "b14-valid-exec",
            "document": sequence_document("text=ALPHA\nBETA;query=ALPHA"),
            "entry_input": "text=ALPHA\nBETA;query=BETA",
        }),
    );
    let binding = &prepared["run_input_binding"];
    assert_eq!(binding["entry_input_supplied"], json!(true), "{prepared}");
    assert_eq!(binding["entry_input_consumed"], json!(true), "{prepared}");
    assert_eq!(binding["entry_input_unconsumed"], json!(false), "{prepared}");
    assert_eq!(
        binding["literal_step_inputs_overridden"],
        json!(false),
        "{prepared}"
    );
    let snapshot = drive_instance(&mut manager, session, "b14-valid");
    assert_eq!(snapshot["phase"], json!("succeeded"), "{snapshot}");
    let outputs = tool_outputs(&mut manager, session, &snapshot);
    assert!(
        outputs.iter().any(|output| output.contains("BETA")),
        "the legal override must reach the real tool call: {outputs:?}"
    );

    // A legal entry input that the document never consumes is reported as
    // unconsumed instead of being counted as a real binding.
    let prepared = ok(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": session,
            "instance_id": "b14-literal",
            "execution_id": "b14-literal-exec",
            "document": literal_document("unused entry", "text=ALPHA\nGAMMA;query=ALPHA"),
            "entry_input": "text=ALPHA\nBETA;query=BETA",
        }),
    );
    let binding = &prepared["run_input_binding"];
    assert_eq!(binding["entry_input_supplied"], json!(true), "{prepared}");
    assert_eq!(binding["entry_input_consumed"], json!(false), "{prepared}");
    assert_eq!(binding["entry_input_unconsumed"], json!(true), "{prepared}");
    let snapshot = drive_instance(&mut manager, session, "b14-literal");
    assert_eq!(snapshot["phase"], json!("succeeded"), "{snapshot}");
    let outputs = tool_outputs(&mut manager, session, &snapshot);
    assert!(
        outputs.iter().all(|output| !output.contains("BETA")),
        "a literal step input must never be overridden by the entry input: {outputs:?}"
    );
    ok(&mut manager, "shutdown", json!({}));
}

// ---------------------------------------------------------------------------
// AF-B01: args templates are interpreted exactly once. An inserted upstream
// value containing a placeholder token is opaque data.
// ---------------------------------------------------------------------------

fn b01_document() -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "b01-literal-doc",
        "version": "1.0.0",
        "entry_task": "unused",
        "agents": [
            {"node": "prod", "definition": "b01-prod-def", "version": "1.0.0",
             "instance_name": "b01-prod-inst", "capabilities": []},
            {"node": "cons", "definition": "b01-cons-def", "version": "1.0.0",
             "instance_name": "b01-cons-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "p-step", "kind": "task", "agent": "prod",
             "input": "b01-case:json:{\"note\":\"literal {task}\"}", "max_turns": 8},
            {"id": "c-step", "kind": "task", "agent": "cons",
             "input": "literal {task}",
             "inputs": [{"name": "reference", "from": "p-step", "port": "result"}],
             "max_turns": 8}
        ],
        "edges": [
            {"from_step": "p-step", "from_port": "result", "to_step": "c-step",
             "to_port": "input:reference", "output_type": "string",
             "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8,
                   "max_turns_per_run": 8, "model_calls": 16, "tool_calls": 16}
    })
}

#[test]
fn b01_inserted_named_input_is_never_reinterpreted_as_a_placeholder() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "af-bc1-b01-template";
    ok(&mut manager, "session.create", json!({"session_id": session}));
    ok(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": session}),
    );
    for (adapter, operation) in [
        ("b01-field", "local-field-text@1"),
        ("b01-validate", "local-validate-compare@1"),
    ] {
        ok(
            &mut manager,
            "studio.tool.local.register",
            json!({"session_id": session, "adapter_id": adapter, "version": "1.0.0",
                   "operation": operation, "result_cap": 128}),
        );
    }
    ok(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    ok(
        &mut manager,
        "studio.worker.enable",
        json!({"session_id": session}),
    );
    register_agent(
        &mut manager,
        session,
        "b01-prod-def",
        "b01-prod-inst",
        "b01-prod-c",
        "b01-field",
        "document={task};field=/note",
    );
    register_agent(
        &mut manager,
        session,
        "b01-cons-def",
        "b01-cons-inst",
        "b01-cons-c",
        "b01-validate",
        "left={task};right={input:reference:bare};parse_json=false;expect_equal=true",
    );
    ok(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({"session_id": session, "instance_id": "b01", "execution_id": "b01-exec",
               "document": b01_document()}),
    );
    let snapshot = drive_instance(&mut manager, session, "b01");
    assert_eq!(snapshot["phase"], json!("succeeded"), "{snapshot}");
    let consumer = snapshot["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|attempt| attempt["task_id"] == json!("c-step"))
        .expect("consumer attempt");
    let result = consumer["result"].as_str().expect("consumer result");
    assert!(
        result.contains("\"valid\":true") && result.contains("\"equal\":true"),
        "the inserted literal must stay opaque on both sides: {result}"
    );
    let run_id = consumer["run_id"].as_str().expect("consumer run id");
    let report = ok(
        &mut manager,
        "agent.run.report",
        json!({"session_id": session, "run_id": run_id}),
    );
    let tool_input = report["invocation_rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["node_id"] == json!("t1"))
        .and_then(|row| row["inputs"]["in"].as_str())
        .expect("tool input");
    assert!(
        tool_input.contains("left=literal {task}")
            && tool_input.contains("right=literal {task}")
            && !tool_input.contains("literal literal"),
        "the original literal text must reach the tool unchanged: {tool_input}"
    );
    ok(&mut manager, "shutdown", json!({}));
}

// ---------------------------------------------------------------------------
// AF-B01: repeated slots and two slots whose values contain each other's
// placeholder text all stay opaque, including quotes, backslashes, pipes and
// Unicode.
// ---------------------------------------------------------------------------

#[test]
fn b01_cross_referencing_slots_stay_opaque() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "af-bc1-b01-cross";
    ok(&mut manager, "session.create", json!({"session_id": session}));
    ok(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": session}),
    );
    for (adapter, operation) in [
        ("b01x-field", "local-field-text@1"),
        ("b01x-validate", "local-validate-compare@1"),
    ] {
        ok(
            &mut manager,
            "studio.tool.local.register",
            json!({"session_id": session, "adapter_id": adapter, "version": "1.0.0",
                   "operation": operation, "result_cap": 128}),
        );
    }
    ok(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    ok(
        &mut manager,
        "studio.worker.enable",
        json!({"session_id": session}),
    );
    register_agent(
        &mut manager,
        session,
        "b01x-a-def",
        "b01x-a-inst",
        "b01x-a-c",
        "b01x-field",
        "document={task};field=/note",
    );
    register_agent(
        &mut manager,
        session,
        "b01x-b-def",
        "b01x-b-inst",
        "b01x-b-c",
        "b01x-field",
        "document={task};field=/note",
    );
    register_agent(
        &mut manager,
        session,
        "b01x-c-def",
        "b01x-c-inst",
        "b01x-c-c",
        "b01x-validate",
        "task={task};left={input:alpha:bare};right={input:alpha:bare};\
         witness={input:beta:bare};parse_json=false;expect_equal=true",
    );
    let alpha = "alpha {input:beta} \"quoted\" C:\\path | 取证";
    let beta = "beta {input:alpha} \\\\ end | 数据";
    let document = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "b01x-doc",
        "version": "1.0.0",
        "entry_task": "literal {task}",
        "agents": [
            {"node": "a", "definition": "b01x-a-def", "version": "1.0.0",
             "instance_name": "b01x-a-inst", "capabilities": []},
            {"node": "b", "definition": "b01x-b-def", "version": "1.0.0",
             "instance_name": "b01x-b-inst", "capabilities": []},
            {"node": "c", "definition": "b01x-c-def", "version": "1.0.0",
             "instance_name": "b01x-c-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "a-step", "kind": "task", "agent": "a",
             "input": format!("b01-case:json:{}", json!({"note": alpha})), "max_turns": 8},
            {"id": "b-step", "kind": "task", "agent": "b",
             "input": format!("b01-case:json:{}", json!({"note": beta})), "max_turns": 8},
            {"id": "c-step", "kind": "task", "agent": "c",
             "input": "literal {task}",
             "inputs": [
                 {"name": "alpha", "from": "a-step", "port": "result"},
                 {"name": "beta", "from": "b-step", "port": "result"}
             ],
             "max_turns": 8}
        ],
        "edges": [
            {"from_step": "a-step", "from_port": "result", "to_step": "c-step",
             "to_port": "input:alpha", "output_type": "string",
             "input_type": "string", "budget_owner": "root", "on_failure": "abort"},
            {"from_step": "b-step", "from_port": "result", "to_step": "c-step",
             "to_port": "input:beta", "output_type": "string",
             "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 12, "max_depth": 4, "max_tasks": 12,
                   "max_turns_per_run": 8, "model_calls": 24, "tool_calls": 24}
    });
    ok(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({"session_id": session, "instance_id": "b01x", "execution_id": "b01x-exec",
               "document": document}),
    );
    let snapshot = drive_instance(&mut manager, session, "b01x");
    if snapshot["phase"] != json!("succeeded") {
        for attempt in snapshot["history"].as_array().cloned().unwrap_or_default() {
            if let Some(run_id) = attempt["run_id"].as_str() {
                let report = ok(
                    &mut manager,
                    "agent.run.report",
                    json!({"session_id": session, "run_id": run_id}),
                );
                eprintln!("B01X DEBUG {}: {report}", attempt["task_id"]);
            }
        }
    }
    assert_eq!(snapshot["phase"], json!("succeeded"), "{snapshot}");
    let consumer = snapshot["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|attempt| attempt["task_id"] == json!("c-step"))
        .expect("consumer attempt");
    let result = consumer["result"].as_str().expect("consumer result");
    assert!(
        result.contains("\"valid\":true") && result.contains("\"equal\":true"),
        "{result}"
    );
    let run_id = consumer["run_id"].as_str().expect("consumer run id");
    let report = ok(
        &mut manager,
        "agent.run.report",
        json!({"session_id": session, "run_id": run_id}),
    );
    let tool_input = report["invocation_rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["node_id"] == json!("t1"))
        .and_then(|row| row["inputs"]["in"].as_str())
        .expect("tool input");
    let alpha_twice = tool_input.matches(alpha).count();
    assert_eq!(
        alpha_twice, 2,
        "the repeated alpha slot must carry the exact original twice: {tool_input}"
    );
    assert!(
        tool_input.contains(beta) && !tool_input.contains("alpha beta") && !tool_input.contains("beta alpha"),
        "each inserted value must remain opaque: {tool_input}"
    );
    ok(&mut manager, "shutdown", json!({}));
}

// ---------------------------------------------------------------------------
// AF-B09: the registered result ceiling bounds actual result production and
// preserves the truncation fact.
// ---------------------------------------------------------------------------

fn decode_observation(output: &str) -> Value {
    let body = output
        .split_once(":json:")
        .map_or(output, |(_, rest)| rest);
    serde_json::from_str(body).expect("observation json")
}

#[test]
fn b09_registered_result_cap_bounds_correlation_groups() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "af-bc1-b09-cap";
    let mut capped_instance = String::new();
    let mut explicit_instance = String::new();
    ok(&mut manager, "session.create", json!({"session_id": session}));
    ok(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": session}),
    );
    for (adapter, cap) in [("b09-capped", 1u64), ("b09-explicit", 1u64)] {
        ok(
            &mut manager,
            "studio.tool.local.register",
            json!({"session_id": session, "adapter_id": adapter, "version": "1.0.0",
                   "operation": "local-correlate@1", "result_cap": cap}),
        );
    }
    for (adapter, template) in [
        ("b09-capped", "document={task};window_seconds=600"),
        (
            "b09-explicit",
            "document={task};window_seconds=600;max_results=2",
        ),
    ] {
        let instance_id = register_agent(
            &mut manager,
            session,
            &format!("{adapter}-def"),
            &format!("{adapter}-inst"),
            &format!("{adapter}-c"),
            adapter,
            template,
        );
        if adapter == "b09-capped" {
            capped_instance = instance_id;
        } else {
            explicit_instance = instance_id;
        }
    }
    ok(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    ok(
        &mut manager,
        "studio.worker.enable",
        json!({"session_id": session}),
    );

    // Two logon anchors with unrelated identities produce two groups; the
    // registered cap one may emit only one of them and must say so.
    let two_groups = json!({
        "events": [
            {"evidence_id": "a", "host": "ws01", "user": "alice", "event_id": 4624,
             "ts_valid": true, "ts_epoch_seconds": 100, "ts_utc": "1970-01-01T00:01:40Z"},
            {"evidence_id": "b", "host": "ws02", "user": "bob", "event_id": 4624,
             "ts_valid": true, "ts_epoch_seconds": 1000, "ts_utc": "1970-01-01T00:16:40Z"}
        ]
    });
    let opened = ok(
        &mut manager,
        "agent.session.open",
        json!({"session_id": session, "instance": capped_instance, "name": "capped",
               "persistent": false}),
    );
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();
    ok(
        &mut manager,
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session,
               "task": format!("json:{}", two_groups), "run_id": "b09-capped"}),
    );
    let mut terminal = None;
    for _ in 0..16 {
        let view = ok(
            &mut manager,
            "agent.task.advance",
            json!({"session_id": session, "agent_session": agent_session,
                   "run_id": "b09-capped", "max_turns": 8}),
        );
        if let Some(value) = view["terminal"].as_str() {
            terminal = Some(value.to_owned());
            break;
        }
    }
    assert_eq!(terminal.as_deref(), Some("succeeded"));
    let report = ok(
        &mut manager,
        "agent.run.report",
        json!({"session_id": session, "run_id": "b09-capped"}),
    );
    let output = report["invocation_rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["node_id"] == json!("t1"))
        .and_then(|row| row["handler_output"].as_str())
        .expect("correlate output");
    let fact = decode_observation(output);
    assert_eq!(fact["count"], json!(1), "{fact}");
    assert_eq!(fact["total_groups"], json!(2), "{fact}");
    assert_eq!(fact["truncated"], json!(true), "{fact}");
    assert_eq!(fact["groups"].as_array().unwrap().len(), 1, "{fact}");

    // The same registered adapter refuses an explicit limit above its cap.
    let opened = ok(
        &mut manager,
        "agent.session.open",
        json!({"session_id": session, "instance": explicit_instance,
               "name": "explicit", "persistent": false}),
    );
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();
    ok(
        &mut manager,
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session,
               "task": format!("json:{}", two_groups), "run_id": "b09-explicit"}),
    );
    let mut terminal = None;
    for _ in 0..16 {
        let view = ok(
            &mut manager,
            "agent.task.advance",
            json!({"session_id": session, "agent_session": agent_session,
                   "run_id": "b09-explicit", "max_turns": 8}),
        );
        if let Some(value) = view["terminal"].as_str() {
            terminal = Some(value.to_owned());
            break;
        }
    }
    assert_eq!(
        terminal.as_deref(),
        Some("failed"),
        "an explicit limit above the registered cap must be refused"
    );
    ok(&mut manager, "shutdown", json!({}));
}

fn run_plain_task(
    manager: &mut SessionManager,
    session: &str,
    instance_id: &str,
    label: &str,
    task: &str,
) -> (Option<String>, Value, Value) {
    let opened = ok(
        manager,
        "agent.session.open",
        json!({"session_id": session, "instance": instance_id, "name": label,
               "persistent": false}),
    );
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();
    let run_id = format!("b02-{label}");
    let submitted = dispatch(
        manager,
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session,
               "task": task, "run_id": run_id}),
    );
    assert!(
        submitted["ok"].as_bool().unwrap_or(false),
        "submission must be admitted: {submitted}"
    );
    let mut terminal = None;
    for _ in 0..64 {
        let view = dispatch(
            manager,
            "agent.task.advance",
            json!({"session_id": session, "agent_session": agent_session,
                   "run_id": run_id, "max_turns": 8}),
        );
        assert!(view["ok"].as_bool().unwrap_or(false), "{view}");
        if let Some(value) = view["data"]["terminal"].as_str() {
            terminal = Some(value.to_owned());
            break;
        }
        if view["data"]["status"].as_str() == Some("failed") {
            terminal = Some("failed".to_owned());
            break;
        }
    }
    let report = ok(
        manager,
        "agent.run.report",
        json!({"session_id": session, "run_id": run_id}),
    );
    let worker = ok(
        manager,
        "studio.effect.host",
        json!({"session_id": session}),
    );
    (terminal, report, worker)
}

fn facility(worker: &Value) -> &Value {
    &worker["worker_facility"]
}

fn refused_count(worker: &Value, code: &str) -> u64 {
    facility(worker)["totals"]["refused"][code]
        .as_u64()
        .unwrap_or(0)
}

fn assert_no_stuck_work(worker: &Value) {
    let facility = facility(worker);
    assert_eq!(facility["executing_leases"], json!(0), "{worker}");
    assert_eq!(facility["queued_leases"], json!(0), "{worker}");
    assert_eq!(facility["unsettled_jobs"], json!(0), "{worker}");
    for job in worker["jobs"].as_array().cloned().unwrap_or_default() {
        assert!(
            !matches!(job["phase"].as_str(), Some("queued") | Some("executing")),
            "no job may remain queued or executing: {worker}"
        );
    }
    if let Some(pending) = worker["profile_budget"]["model_pending"].as_object() {
        assert!(
            pending.values().all(|value| value.as_u64() == Some(0)),
            "no model reservation may remain pending: {worker}"
        );
    }
}

#[test]
fn b02_permanent_request_size_refusal_fails_closed_and_releases_resources() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "af-bc1-b02-size";
    ok(&mut manager, "session.create", json!({"session_id": session}));
    ok(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": session}),
    );
    ok(
        &mut manager,
        "studio.tool.local.register",
        json!({"session_id": session, "adapter_id": "b02-search", "version": "1.0.0",
               "operation": "local-text-search@1", "result_cap": 128}),
    );
    ok(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    ok(
        &mut manager,
        "studio.worker.enable",
        json!({"session_id": session}),
    );
    let instance = register_agent(
        &mut manager,
        session,
        "b02-def",
        "b02-inst",
        "b02-c",
        "b02-search",
        "text={task};query=ALPHA",
    );

    // `{"in":"<task>"}` adds nine bytes: 65527 is exactly the 64 KiB ceiling,
    // 65528 is one byte above it, 60000 is safely below it.
    let exact = "A".repeat(65536 - 9);
    let (terminal, report, worker) =
        run_plain_task(&mut manager, session, &instance, "at-limit", &exact);
    assert_eq!(terminal.as_deref(), Some("failed"), "{report}");
    assert!(
        facility(&worker)["totals"]["issued"].as_u64().unwrap_or(0) >= 1,
        "a request exactly at the per-job ceiling must still be admitted: {worker}"
    );
    assert_no_stuck_work(&worker);

    let above = "A".repeat(65536 - 9 + 1);
    let (terminal, report, worker) =
        run_plain_task(&mut manager, session, &instance, "above-limit", &above);
    assert_eq!(terminal.as_deref(), Some("failed"), "{report}");
    assert_eq!(report["workflow_outcome"], json!("failed"), "{report}");
    assert!(
        report["invocation_rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["failure"]
                .as_str()
                .is_some_and(|pin| pin.ends_with("/AdapterCapability"))),
        "the refusal must close the real attempt as a classified failure: {report}"
    );
    assert!(
        refused_count(&worker, "worker_lease_refused_request_bytes") >= 1,
        "the permanent refusal must be recorded: {worker}"
    );
    assert_no_stuck_work(&worker);

    let below = "A".repeat(60000);
    let (terminal, report, worker) =
        run_plain_task(&mut manager, session, &instance, "below-limit", &below);
    assert_eq!(terminal.as_deref(), Some("succeeded"), "{report}");
    assert_no_stuck_work(&worker);

    let (terminal, report, worker) =
        run_plain_task(&mut manager, session, &instance, "small", "ALPHA");
    assert_eq!(terminal.as_deref(), Some("succeeded"), "{report}");
    assert_no_stuck_work(&worker);
    ok(&mut manager, "shutdown", json!({}));
}

// ---------------------------------------------------------------------------
// AF-B05/AF-B03/AF-B04: strict business proof contract.
// ---------------------------------------------------------------------------

fn sha_hex(bytes: &[u8]) -> String {
    af_durability::journal::internal_sha2(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn gate_quality() -> Value {
    json!({
        "attested_total": 1,
        "collected_count": 1,
        "collection_state": "COMPLETE",
        "digest_state": "VERIFIED",
        "source_authenticity": "KNOWN",
        "attested_source_id": "local-collection",
        "attested_source_locator": "task://case-a/collection",
        "attested_source_digest": "a".repeat(64),
    })
}

fn gate_envelope(
    evidence_id: &str,
    case_id: &str,
    completeness: &str,
    records: Value,
    parents: Vec<Value>,
) -> Value {
    let count = records.as_array().map_or(0, Vec::len);
    json!({
        "schema": "agentflow.evidence-envelope-v1",
        "case_id": case_id,
        "evidence_id": evidence_id,
        "source_id": "local-stage",
        "source_digest": null,
        "source_locator": "task://case-a/stage",
        "records": records,
        "returned_count": count,
        "total_count_if_known": count,
        "local_truncated": false,
        "upstream_incomplete": false,
        "upstream_invalid": false,
        "recollection": false,
        "parents": parents,
        "completeness": completeness,
        "source_quality": gate_quality(),
        "validation": {"valid": true, "errors": []},
        "diagnostics": [],
    })
}

fn gate_contract(case_id: &str) -> Value {
    json!({
        "case_id": case_id,
        "required_evidence": ["E1"],
        "required_reviews": ["review-1"],
        "source_scope": {"source_ids": ["local-collection"],
                          "locator_prefixes": ["task://"]},
    })
}

fn produced_review(records: &Value, case_id: &str, evidence_id: &str) -> Value {
    run_tool(
        LocalDataOperation::ForensicReview,
        &[
            ("review_id", json!("review-1")),
            ("case_id", json!(case_id)),
            ("evidence_id", json!(evidence_id)),
            ("left", records.clone()),
            ("reference", records.clone()),
        ],
    )
}

fn strict_gate(evidence: Value, reviews: Value, contract: Value) -> Value {
    run_tool(
        LocalDataOperation::AcceptanceGate,
        &[
            ("mode", json!("strict")),
            ("evidence", evidence),
            ("reviews", reviews),
            ("contract", contract),
        ],
    )
}

#[test]
fn b05_case_identity_conflict_is_not_valid_and_expectations_do_not_choose_a_side() {
    let events = json!([{"id": "record-1"}]);
    let digest = sha_hex(&serde_json::to_vec(&events).unwrap());
    let source = json!({
        "case_id": "case-a",
        "source_id": "local-collection",
        "source_locator": "task://case-a",
        "source_digest": digest,
        "attested_total": 1,
        "collection_truncated": false,
    });
    let conflict = run_tool(
        LocalDataOperation::SourceAttestation,
        &[
            ("document", json!({"case_id": "different-case", "source": source,
                                 "events": events})),
            ("allowed_source_ids", json!(["local-collection"])),
            ("allowed_locator_prefixes", json!(["task://"])),
        ],
    );
    assert_eq!(conflict["valid"], json!(false), "{conflict}");
    assert_eq!(conflict["case_id"], Value::Null, "{conflict}");
    assert_eq!(conflict["case_id_state"], json!("CONFLICT"), "{conflict}");
    assert!(
        conflict["errors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["code"] == json!("case_id_conflict")),
        "{conflict}"
    );

    let consistent = run_tool(
        LocalDataOperation::SourceAttestation,
        &[
            ("document", json!({"case_id": "case-a", "source": source,
                                 "events": events})),
            ("allowed_source_ids", json!(["local-collection"])),
            ("allowed_locator_prefixes", json!(["task://"])),
        ],
    );
    assert_eq!(consistent["valid"], json!(true), "{consistent}");
    assert_eq!(consistent["case_id"], json!("case-a"), "{consistent}");

    let missing_outer = run_tool(
        LocalDataOperation::SourceAttestation,
        &[
            ("document", json!({"source": source, "events": events})),
            ("allowed_source_ids", json!(["local-collection"])),
            ("allowed_locator_prefixes", json!(["task://"])),
        ],
    );
    assert_ne!(missing_outer["valid"], json!(true), "{missing_outer}");
    assert_eq!(
        missing_outer["case_id_state"],
        json!("DOCUMENT_CASE_MISSING"),
        "{missing_outer}"
    );

    let expected = run_tool(
        LocalDataOperation::CaseExpectations,
        &[(
            "document",
            json!({"case_id": "different-case",
                    "source": {"case_id": "case-a"},
                    "expected": {"exact_items": [], "timeline_items": [],
                                 "invalid_items": [], "correlation_groups": []}}),
        )],
    );
    assert_eq!(expected["case_id"], Value::Null, "{expected}");
    assert_eq!(expected["case_id_conflict"], json!(true), "{expected}");
}

#[test]
fn b03_strict_reviews_require_consistent_complete_bindings() {
    let records = json!([{"id": "r1", "value": 7}]);
    let envelope = gate_envelope("E1", "case-a", "COMPLETE", records.clone(), Vec::new());
    let review = produced_review(&records, "case-a", "E1");
    assert_eq!(review["status"], json!("PASS"), "{review}");
    assert_eq!(review["case_id"], json!("case-a"), "{review}");

    let control = strict_gate(
        json!([envelope.clone()]),
        json!([review.clone()]),
        gate_contract("case-a"),
    );
    assert_eq!(control["verdict"], json!("ACCEPTED"), "{control}");

    let mutate = |change: Value| -> Value {
        let mut object = review.as_object().unwrap().clone();
        for (key, value) in change.as_object().unwrap() {
            object.insert(key.clone(), value.clone());
        }
        Value::Object(object)
    };
    for (label, changed, expected) in [
        (
            "null-valid-pass",
            mutate(json!({"valid": null})),
            json!("REVIEW_REQUIRED"),
        ),
        (
            "true-valid-missing",
            mutate(json!({"status": "MISSING", "valid": true, "equal": null})),
            json!("REJECTED"),
        ),
        (
            "equal-false",
            mutate(json!({"equal": false})),
            json!("REJECTED"),
        ),
        (
            "wrong-schema",
            mutate(json!({"schema": "unrelated-schema"})),
            json!("REJECTED"),
        ),
        (
            "different-case",
            mutate(json!({"case_id": "case-other"})),
            json!("REJECTED"),
        ),
        (
            "pass-with-errors",
            mutate(json!({"errors": [{"code": "unexpected"}]})),
            json!("REJECTED"),
        ),
    ] {
        let verdict = strict_gate(
            json!([envelope.clone()]),
            json!([changed.clone()]),
            gate_contract("case-a"),
        );
        assert_eq!(verdict["verdict"], expected, "{label}: {verdict}");
        assert_eq!(verdict["accepted"], json!(false), "{label}: {verdict}");
    }

    // Missing and duplicated reviews.
    let missing = strict_gate(
        json!([envelope.clone()]),
        json!([]),
        gate_contract("case-a"),
    );
    assert_eq!(missing["verdict"], json!("REVIEW_REQUIRED"), "{missing}");
    let duplicate = strict_gate(
        json!([envelope.clone()]),
        json!([review.clone(), mutate(json!({"equal": false, "valid": false,
                                             "status": "FAIL"}))]),
        gate_contract("case-a"),
    );
    assert_eq!(duplicate["verdict"], json!("REJECTED"), "{duplicate}");

    // A review of different records cannot pass by claiming the same ids.
    let stale_records = json!([{"id": "r1", "value": 8}]);
    let stale_envelope =
        gate_envelope("E1", "case-a", "COMPLETE", stale_records, Vec::new());
    let stale = strict_gate(
        json!([stale_envelope]),
        json!([review.clone()]),
        gate_contract("case-a"),
    );
    assert_eq!(stale["verdict"], json!("REJECTED"), "{stale}");
    assert!(
        stale["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "review_subject_mismatch"),
        "{stale}"
    );

    // A review bound to evidence outside this gate is not accepted.
    let wrong_evidence = strict_gate(
        json!([envelope.clone()]),
        json!([mutate(json!({"evidence_id": "E2"}))]),
        gate_contract("case-a"),
    );
    assert_ne!(wrong_evidence["verdict"], json!("ACCEPTED"), "{wrong_evidence}");
}

#[test]
fn b04_envelope_contradictions_are_rejected_not_trusted() {
    let records = json!([{"id": "r1"}]);
    let envelope = gate_envelope("E1", "case-a", "COMPLETE", records.clone(), Vec::new());
    let review = produced_review(&records, "case-a", "E1");
    for (label, changed) in [
        ("count-mismatch", json!({"returned_count": 999})),
        ("local-truncated", json!({"local_truncated": true})),
        ("upstream-invalid", json!({"upstream_invalid": true})),
        ("negative-count", json!({"returned_count": -1})),
        ("total-mismatch", json!({"total_count_if_known": 999})),
        ("complete-without-total", json!({"total_count_if_known": null})),
    ] {
        let mut candidate = envelope.as_object().unwrap().clone();
        for (key, value) in changed.as_object().unwrap() {
            candidate.insert(key.clone(), value.clone());
        }
        let verdict = strict_gate(
            json!([Value::Object(candidate)]),
            json!([review.clone()]),
            gate_contract("case-a"),
        );
        assert_eq!(verdict["verdict"], json!("REJECTED"), "{label}: {verdict}");
    }
    let parent = gate_envelope(
        "E0",
        "case-a",
        "INCOMPLETE",
        json!([{"id": "r0"}]),
        Vec::new(),
    );
    let child = gate_envelope("E1", "case-a", "COMPLETE", records.clone(), vec![parent]);
    let verdict = strict_gate(
        json!([child]),
        json!([review.clone()]),
        gate_contract("case-a"),
    );
    assert_eq!(verdict["verdict"], json!("REJECTED"), "{verdict}");
    assert!(
        verdict["reason_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "evidence_parent_state_conflict"),
        "{verdict}"
    );
    let case_conflict = strict_gate(
        json!([envelope]),
        json!([review]),
        gate_contract("case-b"),
    );
    assert_eq!(case_conflict["verdict"], json!("REJECTED"), "{case_conflict}");
}

// ---------------------------------------------------------------------------
// AF-B16: UNKNOWN parent completeness survives local projection unless a
// legally attested re-collection establishes a new complete source.
// ---------------------------------------------------------------------------

#[test]
fn b16_unknown_parent_is_never_promoted_by_a_local_stage() {
    let parent = json!({
        "schema": "agentflow.evidence-envelope-v1",
        "case_id": "case-a",
        "evidence_id": "E-unknown",
        "records": [{"id": "r1"}],
        "returned_count": 1,
        "completeness": "UNKNOWN",
        "validation": null,
        "parents": [],
    });
    let document = json!({"items": [{"id": "r1"}], "truncated": false});
    let child = run_tool(
        LocalDataOperation::EvidenceEnvelope,
        &[
            ("case_id", json!("case-a")),
            ("evidence_id", json!("E-child")),
            ("source_id", json!("local-stage")),
            ("source_locator", json!("task://case-a/stage")),
            ("stage", json!("project")),
            ("document", document.clone()),
            ("expected_total", json!(1)),
            ("parents", json!([parent.clone()])),
        ],
    );
    assert_ne!(child["completeness"], json!("COMPLETE"), "{child}");
    assert_eq!(child["upstream_unknown"], json!(true), "{child}");
    assert_eq!(child["completeness"], json!("UNKNOWN"), "{child}");

    // A second projection cannot clear the inherited unknown fact either.
    let grandchild = run_tool(
        LocalDataOperation::EvidenceEnvelope,
        &[
            ("case_id", json!("case-a")),
            ("evidence_id", json!("E-grandchild")),
            ("source_id", json!("local-stage")),
            ("source_locator", json!("task://case-a/stage2")),
            ("stage", json!("project-2")),
            ("document", child.clone()),
            ("expected_total", json!(1)),
        ],
    );
    assert_ne!(grandchild["completeness"], json!("COMPLETE"), "{grandchild}");
    assert_eq!(grandchild["upstream_unknown"], json!(true), "{grandchild}");

    // A legal re-collection carries its own positive collection attestation;
    // the old unknown fact stays in the lineage.
    let attestation = json!({
        "attested_total": 1,
        "collected_count": 1,
        "collection_state": "COMPLETE",
        "digest_state": "VERIFIED",
        "source_authenticity": "KNOWN",
        "source_id": "local-collection",
        "source_locator": "task://case-a/collection",
        "source_digest": "a".repeat(64),
    });
    let recollected = run_tool(
        LocalDataOperation::EvidenceEnvelope,
        &[
            ("case_id", json!("case-a")),
            ("evidence_id", json!("E-recollected")),
            ("source_id", json!("local-collection")),
            ("source_locator", json!("task://case-a/collection")),
            ("stage", json!("recollect")),
            ("document", document),
            ("expected_total", json!(1)),
            ("parents", json!([parent])),
            ("recollection", json!(true)),
            ("attestation", attestation),
        ],
    );
    assert_eq!(recollected["completeness"], json!("COMPLETE"), "{recollected}");
    assert_eq!(recollected["recollection"], json!(true), "{recollected}");
    assert!(
        recollected["recollection_of"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "E-unknown"),
        "{recollected}"
    );

    // A strict gate cannot accept an UNKNOWN child, and a forged COMPLETE
    // child over an unknown parent is an explicit contradiction.
    let records = json!([{"id": "r1"}]);
    let review = produced_review(&records, "case-a", "E1");
    let unknown_child =
        gate_envelope("E1", "case-a", "UNKNOWN", records.clone(), Vec::new());
    let verdict = strict_gate(
        json!([unknown_child]),
        json!([review.clone()]),
        gate_contract("case-a"),
    );
    assert_eq!(verdict["verdict"], json!("REVIEW_REQUIRED"), "{verdict}");
    let unknown_parent = gate_envelope(
        "E0",
        "case-a",
        "UNKNOWN",
        json!([{"id": "r0"}]),
        Vec::new(),
    );
    let forged = gate_envelope("E1", "case-a", "COMPLETE", records, vec![unknown_parent]);
    let verdict = strict_gate(
        json!([forged]),
        json!([review]),
        gate_contract("case-a"),
    );
    assert_eq!(verdict["verdict"], json!("REJECTED"), "{verdict}");
}

// ---------------------------------------------------------------------------
// AF-B06/B07: calendar validity, missing timestamps, -00:00 semantics and
// exact sub-second ordering.
// ---------------------------------------------------------------------------

fn timeline(records: Value) -> Value {
    run_tool(
        LocalDataOperation::Timeline,
        &[("document", records)],
    )
}

#[test]
fn b06_calendar_dates_are_validated_and_missing_timestamps_are_isolated() {
    let fact = timeline(json!([
        {"evidence_id": "bad-feb", "ts": "2025-02-29T12:00:00Z"},
        {"evidence_id": "bad-apr", "ts": "2026-04-31T00:00:00Z"},
        {"evidence_id": "bad-1900", "ts": "1900-02-29T00:00:00Z"},
        {"evidence_id": "leap-2024", "ts": "2024-02-29T12:00:00Z"},
        {"evidence_id": "leap-2000", "ts": "2000-02-29T12:00:00Z"},
        {"evidence_id": "month-end", "ts": "2026-04-30T00:00:00Z"},
        {"evidence_id": "offset-cross", "ts": "2026-05-01T00:30:00+01:00"},
        {"evidence_id": "minus-zero", "ts": "2026-12-01T00:00:00-00:00"}
    ]));
    assert_eq!(fact["invalid_count"], json!(3), "{fact}");
    let invalid: Vec<&str> = fact["invalid_ts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["evidence_id"].as_str().unwrap())
        .collect();
    assert_eq!(invalid, vec!["bad-feb", "bad-apr", "bad-1900"], "{fact}");
    assert_eq!(fact["count"], json!(5), "{fact}");
    let items = fact["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .all(|row| row["ts_valid"] == json!(true)),
        "{fact}"
    );
    let minus_zero = items
        .iter()
        .find(|row| row["evidence_id"] == json!("minus-zero"))
        .expect("minus zero");
    assert_eq!(minus_zero["ts_valid"], json!(true), "{minus_zero}");
    assert_eq!(minus_zero["tz_offset"], json!("-00:00"), "{minus_zero}");
    assert_eq!(minus_zero["tz_offset_known"], json!(false), "{minus_zero}");
    assert_eq!(minus_zero["ts_utc"], json!("2026-12-01T00:00:00Z"));
    let offset = items
        .iter()
        .find(|row| row["evidence_id"] == json!("offset-cross"))
        .expect("offset cross");
    assert_eq!(offset["ts_utc"], json!("2026-04-30T23:30:00Z"));
    assert_eq!(offset["tz_offset_known"], json!(true));

    let missing = timeline(json!([
        {"evidence_id": "valid", "ts": "2026-12-01T00:00:00Z"},
        {"evidence_id": "missing"}
    ]));
    assert_eq!(missing["count"], json!(1), "{missing}");
    assert_eq!(missing["invalid_count"], json!(1), "{missing}");
    assert_eq!(
        missing["invalid_ts"][0]["evidence_id"],
        json!("missing"),
        "{missing}"
    );
    assert_eq!(
        missing["invalid_ts"][0]["ts_original"],
        Value::Null,
        "{missing}"
    );
}

#[test]
fn b07_subsecond_order_and_correlate_boundaries_use_exact_time() {
    let fact = timeline(json!([
        {"evidence_id": "late", "ts": "2026-12-01T00:00:00.999Z"},
        {"evidence_id": "early", "ts": "2026-12-01T00:00:00.001Z"},
        {"evidence_id": "micro", "ts": "2026-12-01T00:00:00.000500Z"},
        {"evidence_id": "nano", "ts": "2026-12-01T00:00:00.000000001Z"}
    ]));
    let ids: Vec<&str> = fact["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["evidence_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["nano", "micro", "early", "late"], "{fact}");
    assert_eq!(
        fact["items"][0]["ts_fraction_nanos"],
        json!(1),
        "{fact}"
    );
    assert_eq!(
        fact["items"][1]["ts_fraction_nanos"],
        json!(500_000),
        "{fact}"
    );

    let too_precise = timeline(json!([
        {"evidence_id": "too-precise", "ts": "2026-12-01T00:00:00.1234567890Z"}
    ]));
    assert_eq!(too_precise["invalid_count"], json!(1), "{too_precise}");
    assert!(
        too_precise["invalid_ts"][0]["ts_parse_error"]
            .as_str()
            .unwrap()
            .contains("nanosecond"),
        "{too_precise}"
    );

    // Same instant with different offsets: exact equality and stable order.
    let same = timeline(json!([
        {"evidence_id": "plus-one", "ts": "2026-12-01T00:30:00+01:00"},
        {"evidence_id": "utc", "ts": "2026-11-30T23:30:00Z"}
    ]));
    assert_eq!(same["items"][0]["evidence_id"], json!("plus-one"), "{same}");
    assert_eq!(same["items"][1]["evidence_id"], json!("utc"), "{same}");
    assert_eq!(same["items"][0]["ts_utc"], same["items"][1]["ts_utc"]);

    // Correlate compares nanoseconds: exactly one second matches, one
    // nanosecond more does not.
    let rows = json!([
        {"evidence_id": "anchor", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 100, "ts_fraction_nanos": 0},
        {"evidence_id": "edge", "host": "ws", "user": "alice", "event_id": 4688,
         "ts_valid": true, "ts_epoch_seconds": 101, "ts_fraction_nanos": 0},
        {"evidence_id": "over", "host": "ws", "user": "alice", "event_id": 4688,
         "ts_valid": true, "ts_epoch_seconds": 101, "ts_fraction_nanos": 1}
    ]);
    let window = run_tool(
        LocalDataOperation::Correlate,
        &[("document", rows), ("window_seconds", json!(1))],
    );
    let members: Vec<&str> = window["groups"][0]["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["evidence_id"].as_str().unwrap())
        .collect();
    assert_eq!(members, vec!["anchor", "edge"], "{window}");
}

// ---------------------------------------------------------------------------
// AF-B08/B10/B11/B12/B13: typed identity, non-empty identity declaration,
// non-negative windows, exclusive groups and collision-free group ids.
// ---------------------------------------------------------------------------

fn correlation_rows(left_user: Value, right_user: Value) -> Value {
    json!([
        {"evidence_id": "anchor", "host": "ws", "user": left_user,
         "event_id": 4624, "ts_valid": true, "ts_epoch_seconds": 100},
        {"evidence_id": "other", "host": "ws", "user": right_user,
         "event_id": 4688, "ts_valid": true, "ts_epoch_seconds": 101}
    ])
}

#[test]
fn b08_identity_values_are_typed_and_missing_subjects_are_not_a_bucket() {
    for (left, right, label) in [
        (Value::Null, Value::Null, "null"),
        (json!(""), json!(""), "empty"),
        (json!(123), json!("123"), "typed"),
    ] {
        let fact = run_tool(
            LocalDataOperation::Correlate,
            &[("document", correlation_rows(left, right)), ("window_seconds", json!(600))],
        );
        let max_members = fact["groups"]
            .as_array()
            .map(|groups| {
                groups
                    .iter()
                    .map(|group| group["events"].as_array().map_or(0, Vec::len))
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        assert!(
            max_members < 2,
            "{label} identities must not associate: {fact}"
        );
    }
    let missing = try_tool(
        LocalDataOperation::Correlate,
        &[(
            "document",
            json!([
                {"evidence_id": "anchor", "host": "ws", "event_id": 4624,
                 "ts_valid": true, "ts_epoch_seconds": 100},
                {"evidence_id": "other", "host": "ws", "event_id": 4688,
                 "ts_valid": true, "ts_epoch_seconds": 101}
            ]),
        ), ("window_seconds", json!(600))],
    );
    assert!(
        missing.is_err(),
        "a missing identity field is an explicit malformed request"
    );

    for (left, right, expected_members) in [
        (json!("alice"), json!("alice"), 2),
        (json!("alice"), json!("bob"), 1),
        (json!("<alice|测试\\\">"), json!("<alice|测试\\\">"), 2),
        (json!(123), json!(123), 2),
    ] {
        let fact = run_tool(
            LocalDataOperation::Correlate,
            &[("document", correlation_rows(left, right)), ("window_seconds", json!(600))],
        );
        assert_eq!(fact["count"], json!(1), "{fact}");
        assert_eq!(
            fact["groups"][0]["events"].as_array().unwrap().len(),
            expected_members,
            "{fact}"
        );
    }
}

#[test]
fn b10_and_b11_identity_and_window_parameters_fail_closed() {
    let rows = correlation_rows(json!("alice"), json!("alice"));
    for identity in [json!([]), json!("host")] {
        assert!(
            try_tool(
                LocalDataOperation::Correlate,
                &[("document", rows.clone()), ("identity", identity)]
            )
            .is_err(),
            "empty/invalid identity must be refused"
        );
    }
    for window in [
        json!(-1),
        json!("-1"),
        json!(1.5),
        json!("999999999999999999999999"),
        json!(true),
    ] {
        assert!(
            try_tool(
                LocalDataOperation::Correlate,
                &[("document", rows.clone()), ("window_seconds", window.clone())]
            )
            .is_err(),
            "window {window} must be refused"
        );
    }
    for window in [json!(0), json!("0"), json!(600), json!("600")] {
        assert!(
            try_tool(
                LocalDataOperation::Correlate,
                &[("document", rows.clone()), ("window_seconds", window.clone())]
            )
            .is_ok(),
            "window {window} must be legal"
        );
    }
}

#[test]
fn b12_b13_exclusive_groups_and_repeatable_group_identity() {
    let overlapping = run_tool(
        LocalDataOperation::Correlate,
        &[(
            "document",
            json!([
                {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
                 "ts_valid": true, "ts_epoch_seconds": 100},
                {"evidence_id": "b", "host": "ws", "user": "alice", "event_id": 4624,
                 "ts_valid": true, "ts_epoch_seconds": 101},
                {"evidence_id": "c", "host": "ws", "user": "alice", "event_id": 4688,
                 "ts_valid": true, "ts_epoch_seconds": 102}
            ]),
        ), ("window_seconds", json!(600))],
    );
    let members: Vec<&str> = overlapping["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["events"].as_array().unwrap())
        .map(|row| row["evidence_id"].as_str().unwrap())
        .collect();
    assert_eq!(members, vec!["a", "b", "c"], "{overlapping}");
    assert_eq!(
        overlapping["assigned_anchors_skipped"],
        json!(1),
        "{overlapping}"
    );
    assert_eq!(overlapping["count"], json!(1), "{overlapping}");

    let duplicate_id = json!([
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 100, "note": "first"},
        {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
         "ts_valid": true, "ts_epoch_seconds": 1000, "note": "second"}
    ]);
    let first = run_tool(
        LocalDataOperation::Correlate,
        &[("document", duplicate_id.clone()), ("window_seconds", json!(10))],
    );
    let ids: Vec<&str> = first["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["group_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2, "{first}");
    assert_eq!(ids[0].is_empty(), false);
    assert_ne!(ids[0], ids[1], "distinct anchors need distinct group ids: {first}");
    assert_eq!(
        first["identity_conflicts"].as_array().unwrap().len(),
        1,
        "{first}"
    );

    // Identical repeat: one record is never duplicated across groups.
    let identical = run_tool(
        LocalDataOperation::Correlate,
        &[(
            "document",
            json!([
                {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
                 "ts_valid": true, "ts_epoch_seconds": 100},
                {"evidence_id": "a", "host": "ws", "user": "alice", "event_id": 4624,
                 "ts_valid": true, "ts_epoch_seconds": 100}
            ]),
        ), ("window_seconds", json!(10))],
    );
    let repeated: Vec<&str> = identical["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["events"].as_array().unwrap())
        .map(|row| row["evidence_id"].as_str().unwrap())
        .collect();
    assert_eq!(repeated, vec!["a", "a"], "{identical}");
    assert!(
        identical["identity_conflicts"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{identical}"
    );

    // Ordering the same distinct records differently keeps the group id set
    // and replaying the same input is byte-identical.
    let left = correlation_rows(json!("alice"), json!("bob"));
    let mut right = left.as_array().unwrap().clone();
    right.reverse();
    let a = run_tool(
        LocalDataOperation::Correlate,
        &[("document", left.clone()), ("window_seconds", json!(600))],
    );
    let b = run_tool(
        LocalDataOperation::Correlate,
        &[("document", Value::Array(right)), ("window_seconds", json!(600))],
    );
    let mut a_ids: Vec<String> = a["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["group_id"].as_str().unwrap().to_owned())
        .collect();
    let mut b_ids: Vec<String> = b["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["group_id"].as_str().unwrap().to_owned())
        .collect();
    a_ids.sort();
    b_ids.sort();
    assert_eq!(a_ids, b_ids, "{a} {b}");
    let replay = run_tool(
        LocalDataOperation::Correlate,
        &[("document", left), ("window_seconds", json!(600))],
    );
    assert_eq!(a, replay);
}

#[test]
fn b01_unknown_placeholder_and_missing_slot_fail_closed() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "af-bc1-b01-fail-closed";
    ok(&mut manager, "session.create", json!({"session_id": session}));
    ok(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": session}),
    );
    for (adapter, operation) in [
        ("b01m-field", "local-field-text@1"),
        ("b01m-validate", "local-validate-compare@1"),
    ] {
        ok(
            &mut manager,
            "studio.tool.local.register",
            json!({"session_id": session, "adapter_id": adapter, "version": "1.0.0",
                   "operation": operation, "result_cap": 128}),
        );
    }
    let rejected = dispatch(
        &mut manager,
        "studio.profile.register",
        json!({"session_id": session, "profile": {
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": "b01m-bad", "profile_version": "1.0.0",
            "implementation_id": "react-model", "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": "b01m-validate", "final_on_observation": "true",
                       "args_template": "text={task};unknown={bogus}"},
            "tool_catalog": ["b01m-validate"], "tool_call_limit": 8,
            "prompt_template": "task={task}\nobs={observation}",
            "context_fields": ["task", "observation"],
            "input_type": "string", "output_type": "string",
            "failure_types": ["capability"], "model_budget": 8, "tool_budget": 8
        }}),
    );
    assert!(
        !rejected["ok"].as_bool().unwrap_or(false),
        "unknown placeholder must be refused at profile admission: {rejected}"
    );
    assert_eq!(
        rejected["error"]["code"].as_str(),
        Some("args_template_rejected"),
        "{rejected}"
    );

    ok(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    ok(
        &mut manager,
        "studio.worker.enable",
        json!({"session_id": session}),
    );
    register_agent(
        &mut manager,
        session,
        "b01m-prod-def",
        "b01m-prod-inst",
        "b01m-prod-c",
        "b01m-field",
        "document={task};field=/note",
    );
    register_agent(
        &mut manager,
        session,
        "b01m-cons-def",
        "b01m-cons-inst",
        "b01m-cons-c",
        "b01m-validate",
        "left={task};right={input:missing:bare};parse_json=false;expect_equal=true",
    );
    let document = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "b01m-doc",
        "version": "1.0.0",
        "entry_task": "unused",
        "agents": [
            {"node": "prod", "definition": "b01m-prod-def", "version": "1.0.0",
             "instance_name": "b01m-prod-inst", "capabilities": []},
            {"node": "cons", "definition": "b01m-cons-def", "version": "1.0.0",
             "instance_name": "b01m-cons-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "p-step", "kind": "task", "agent": "prod",
             "input": "b01m:json:{\"note\":\"x\"}", "max_turns": 8},
            {"id": "c-step", "kind": "task", "agent": "cons",
             "input": "literal",
             "inputs": [{"name": "reference", "from": "p-step", "port": "result"}],
             "max_turns": 8}
        ],
        "edges": [
            {"from_step": "p-step", "from_port": "result", "to_step": "c-step",
             "to_port": "input:reference", "output_type": "string",
             "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8,
                   "max_turns_per_run": 8, "model_calls": 16, "tool_calls": 16}
    });
    ok(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({"session_id": session, "instance_id": "b01m",
               "execution_id": "b01m-exec", "document": document}),
    );
    let snapshot = drive_instance(&mut manager, session, "b01m");
    assert_eq!(snapshot["phase"], json!("failed"), "{snapshot}");
    let consumer = snapshot["history"]
        .as_array()
        .unwrap()
        .iter()
        .find(|attempt| attempt["task_id"] == json!("c-step"))
        .expect("consumer attempt");
    assert_eq!(consumer["terminal"], json!("failed"), "{consumer}");
    assert_eq!(consumer["tool_used"], json!(0), "{consumer}");
    ok(&mut manager, "shutdown", json!({}));
}

// ---------------------------------------------------------------------------
// AF-B15: one session execution discriminator names one collaboration.
// ---------------------------------------------------------------------------

#[test]
fn b15_duplicate_execution_id_is_rejected_at_prepare_and_leaves_first_intact() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "af-bc3-b15-execution";
    session_with_search(&mut manager, session);
    let first = ok(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": session,
            "instance_id": "b15-first",
            "execution_id": "b15-shared-exec",
            "document": sequence_document("text=ALPHA;query=ALPHA"),
        }),
    );
    assert_eq!(first["execution_id"], json!("b15-shared-exec"), "{first}");

    let second = dispatch(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": session,
            "instance_id": "b15-second",
            "execution_id": "b15-shared-exec",
            "document": sequence_document("text=ALPHA;query=ALPHA"),
        }),
    );
    assert!(
        !second["ok"].as_bool().unwrap_or(false),
        "a duplicate execution id must be refused at admission: {second}"
    );
    assert_eq!(
        second["error"]["code"].as_str(),
        Some("duplicate_orchestration_execution"),
        "{second}"
    );

    // The first instance is unchanged and still the only retained one.
    let list = ok(
        &mut manager,
        "agent.orchestration.instance.list",
        json!({"session_id": session}),
    );
    let instances = list["instances"].as_array().unwrap();
    assert_eq!(instances.len(), 1, "{list}");
    assert_eq!(instances[0]["instance_id"], json!("b15-first"), "{list}");
    let snapshot = ok(
        &mut manager,
        "agent.orchestration.instance.inspect",
        json!({"session_id": session, "instance_id": "b15-first"}),
    );
    assert_eq!(snapshot["phase"], json!("prepared"), "{snapshot}");

    // A distinct execution id is legal and the first instance still runs.
    ok(
        &mut manager,
        "agent.orchestration.instance.prepare",
        json!({
            "session_id": session,
            "instance_id": "b15-third",
            "execution_id": "b15-distinct-exec",
            "document": sequence_document("text=ALPHA;query=ALPHA"),
        }),
    );
    let snapshot = drive_instance(&mut manager, session, "b15-first");
    assert_eq!(snapshot["phase"], json!("succeeded"), "{snapshot}");
    ok(&mut manager, "shutdown", json!({}));
}

