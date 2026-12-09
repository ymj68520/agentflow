//! DFIR-01A WP1: generic named-input composition mechanism.
//!
//! The declarative orchestration historically delivered exactly one task text
//! per child run (a literal or one upstream result) and an `args_template`
//! bound a single `{task}` slot. A forensic review/sealing stage genuinely
//! needs several *terminal* upstream facts in one tool call (actual analysis
//! vs independent expected reference; records vs validation). This target
//! pins the minimal generic extension:
//!
//! * task steps may declare named additional inputs, each backed by its own
//!   typed edge (`to_port` = `input:<name>`), validated like every upstream;
//! * the engine composes one deterministic `af-orch-handoff:json:` document
//!   only when named inputs exist, so legacy handoffs are byte-identical;
//! * sealed profile templates may bind `{input:<name>}` slots and fail closed
//!   when the handoff document or a slot is missing;
//! * the mechanism is sequential and acyclic (every producer is terminal),
//!   not a parallel value join: fan-out results stay unjoined by contract.
#![forbid(unsafe_code)]

use af_composition::SessionManager;
use serde_json::{Value, json};

fn dispatch(manager: &mut SessionManager, op: &str, params: Value) -> Value {
    let response = manager.dispatch(&json!({
        "request_id": format!("req-{op}"),
        "op": op,
        "params": params,
    }));
    assert!(
        response["ok"].as_bool().unwrap_or(false),
        "op {op} failed: {response}"
    );
    response["data"].clone()
}

/// Drive an orchestration through the steppable instance API. The one-shot
/// `execute` facade bounds total actions and can stall on deep joins; the
/// Studio/durable panels and the product runner use prepare/start/advance,
/// which is the steady, backpressure-safe path. Returns an execute-shaped
/// step report built from the settled history.
fn run_steppable(manager: &mut SessionManager, session: &str, document: Value) -> Value {
    let exec = format!("exec-{}", document["id"].as_str().unwrap());
    let inst = format!("inst-{}", document["id"].as_str().unwrap());
    dispatch(
        manager,
        "agent.orchestration.instance.prepare",
        json!({"session_id": session, "instance_id": inst,
               "execution_id": exec, "document": document}),
    );
    dispatch(
        manager,
        "agent.orchestration.instance.start",
        json!({"session_id": session, "instance_id": inst}),
    );
    let mut phase = String::new();
    for _ in 0..120 {
        let view = dispatch(
            manager,
            "agent.orchestration.instance.advance",
            json!({"session_id": session, "instance_id": inst, "max_actions": 1}),
        );
        if let Some(p) = view["phase"].as_str() {
            phase = p.to_owned();
            if matches!(p, "succeeded" | "failed" | "cancelled" | "closed") {
                break;
            }
        }
    }
    let snap = dispatch(
        manager,
        "agent.orchestration.instance.inspect",
        json!({"session_id": session, "instance_id": inst}),
    );
    let steps: Vec<Value> = snap["history"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|attempt| {
            let run_ids = attempt
                .get("run_id")
                .map(|id| json!([id]))
                .unwrap_or_else(|| json!([]));
            Some(json!({
                "step_id": attempt["task_id"],
                "kind": "task",
                "terminal": attempt["terminal"],
                "run_ids": run_ids,
            }))
        })
        .collect();
    json!({"terminal": phase, "steps": steps})
}

fn join_document() -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "dfir01a-join",
        "version": "1.0.0",
        "entry_task": "unused",
        "agents": [
            {"node": "pa", "definition": "pa-def", "version": "1.0.0", "instance_name": "pa-inst", "capabilities": []},
            {"node": "pb", "definition": "pb-def", "version": "1.0.0", "instance_name": "pb-inst", "capabilities": []},
            {"node": "join", "definition": "join-def", "version": "1.0.0", "instance_name": "join-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_a", "kind": "task", "agent": "pa", "input": "json:{\"k\":1}", "max_turns": 8},
            {"id": "step_b", "kind": "task", "agent": "pb", "input": "json:{\"k\":1}", "max_turns": 8},
            {
                "id": "step_c", "kind": "task", "agent": "join",
                "input": {"from": "step_a", "port": "result"},
                "inputs": [{"name": "reference", "from": "step_b", "port": "result"}],
                "max_turns": 8
            }
        ],
        "edges": [
            {"from_step": "step_a", "from_port": "result", "to_step": "step_c", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"},
            {"from_step": "step_b", "from_port": "result", "to_step": "step_c", "to_port": "input:reference",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 16,
                   "max_turns_per_run": 8, "model_calls": 32, "tool_calls": 32}
    })
}

#[test]
fn named_input_document_parses_with_typed_edges_and_stable_digest() {
    let document = af_composition::OrchestrationDocument::parse(
        &join_document().to_string(),
    )
    .expect("join document must validate");
    let step_c = document.step("step_c").expect("step_c");
    match &step_c.kind {
        af_composition::OrchStepKind::Task { extra_inputs, .. } => {
            assert_eq!(extra_inputs.len(), 1);
            assert_eq!(extra_inputs[0].name, "reference");
            assert_eq!(extra_inputs[0].from, "step_b");
            assert_eq!(
                af_composition::NamedInput::edge_port(&extra_inputs[0].name),
                "input:reference",
                "edge port convention is stable"
            );
        }
        other => panic!("expected task step, got {other:?}"),
    }
    // The canonical JSON carries the named binding and survives a re-parse.
    let canonical = document.canonical_json();
    let binding = &canonical["steps"][2]["inputs"][0];
    assert_eq!(binding["name"], json!("reference"));
    let reparsed = af_composition::OrchestrationDocument::parse(&document.export())
        .expect("export re-parses");
    assert_eq!(reparsed.document_digest, document.document_digest);
    assert_eq!(reparsed, document);
}

#[test]
fn named_input_validation_covers_edges_identity_and_recursion() {
    // Missing the typed edge for the named input.
    let mut missing_edge = join_document();
    missing_edge["edges"] = json!([missing_edge["edges"][0].clone()]);
    let code = af_composition::OrchestrationDocument::parse(&missing_edge.to_string())
        .expect_err("must reject a named input without its edge")
        .code()
        .to_owned();
    assert_eq!(code, "orchestration_edge_missing");

    // Unknown upstream producer.
    let mut unknown = join_document();
    unknown["steps"][2]["inputs"][0]["from"] = json!("step_x");
    let code = af_composition::OrchestrationDocument::parse(&unknown.to_string())
        .expect_err("must reject an unknown producer")
        .code()
        .to_owned();
    assert_eq!(code, "orchestration_unknown_reference");

    // Duplicate slot name on one step.
    let mut duplicate = join_document();
    duplicate["steps"][2]["inputs"] = json!([
        {"name": "reference", "from": "step_b", "port": "result"},
        {"name": "reference", "from": "step_a", "port": "result"}
    ]);
    duplicate["edges"].as_array_mut().unwrap().push(json!({
        "from_step": "step_a", "from_port": "result", "to_step": "step_c",
        "to_port": "input:reference", "output_type": "string", "input_type": "string",
        "budget_owner": "root", "on_failure": "abort"
    }));
    let code = af_composition::OrchestrationDocument::parse(&duplicate.to_string())
        .expect_err("must reject a duplicate slot name")
        .code()
        .to_owned();
    assert_eq!(code, "orchestration_identity_conflict");

    // The reserved primary slot name cannot be shadowed.
    let mut reserved = join_document();
    reserved["steps"][2]["inputs"][0]["name"] = json!("task");
    reserved["edges"][1]["to_port"] = json!("input:task");
    let code = af_composition::OrchestrationDocument::parse(&reserved.to_string())
        .expect_err("must reject the reserved task slot")
        .code()
        .to_owned();
    assert_eq!(code, "orchestration_rejected");

    // A self binding is an illegal delegation.
    let mut self_bind = join_document();
    self_bind["steps"][2]["inputs"][0]["from"] = json!("step_c");
    self_bind["edges"][1]["from_step"] = json!("step_c");
    let code = af_composition::OrchestrationDocument::parse(&self_bind.to_string())
        .expect_err("must reject a self named input")
        .code()
        .to_owned();
    assert_eq!(code, "orchestration_illegal_delegation");

    // A named-input edge participates in the acyclicity check.
    let mut cyclic = join_document();
    cyclic["steps"][0]["input"] = json!({"from": "step_c", "port": "result"});
    cyclic["edges"].as_array_mut().unwrap().push(json!({
        "from_step": "step_c", "from_port": "result", "to_step": "step_a",
        "to_port": "task", "output_type": "string", "input_type": "string",
        "budget_owner": "root", "on_failure": "abort"
    }));
    let code = af_composition::OrchestrationDocument::parse(&cyclic.to_string())
        .expect_err("must reject a named-input cycle")
        .code()
        .to_owned();
    assert_eq!(code, "orchestration_recursive");

    // Pattern-owned (sequence) tasks cannot carry named inputs.
    let pattern_owned = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "pattern-owned",
        "version": "1.0.0",
        "entry_task": "go",
        "agents": [
            {"node": "w", "definition": "w-def", "version": "1.0.0",
             "instance_name": "w-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_b", "kind": "task", "agent": "w", "input": "go", "max_turns": 8},
            {"id": "step_a", "kind": "task", "agent": "w", "input": "go",
             "inputs": [{"name": "reference", "from": "step_b", "port": "result"}],
             "max_turns": 8},
            {"id": "seq", "kind": "sequence", "chain": ["step_b", "step_a"]}
        ],
        "edges": [
            {"from_step": "step_b", "from_port": "result", "to_step": "step_a",
             "to_port": "task", "output_type": "string", "input_type": "string",
             "budget_owner": "root", "on_failure": "abort"},
            {"from_step": "step_b", "from_port": "result", "to_step": "step_a",
             "to_port": "input:reference", "output_type": "string", "input_type": "string",
             "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 16,
                   "max_turns_per_run": 8, "model_calls": 32, "tool_calls": 32}
    });
    let code = af_composition::OrchestrationDocument::parse(&pattern_owned.to_string())
        .expect_err("must reject named inputs on a pattern-owned task")
        .code()
        .to_owned();
    assert_eq!(code, "orchestration_rejected");
}

#[test]
fn legacy_documents_keep_byte_stable_handoff_contract() {
    let legacy = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "legacy",
        "version": "1.0.0",
        "entry_task": "go",
        "agents": [
            {"node": "w", "definition": "w-def", "version": "1.0.0", "instance_name": "w-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "w", "input": "go", "max_turns": 8}
        ],
        "edges": [],
        "budget": {"max_delegations": 4, "max_depth": 2, "max_tasks": 4,
                   "max_turns_per_run": 8, "model_calls": 8, "tool_calls": 8}
    });
    let document = af_composition::OrchestrationDocument::parse(&legacy.to_string())
        .expect("legacy document parses");
    let step_json = document.canonical_json()["steps"][0].clone();
    assert!(
        step_json.get("inputs").is_none(),
        "legacy documents must not gain an inputs key: {step_json}"
    );
}

fn handoff(primary: &str, reference: &str) -> String {
    format!(
        "{}{}",
        af_composition::ORCH_HANDOFF_PREFIX,
        json!({"task": primary, "inputs": {"reference": reference}})
    )
}

fn slot_profile(template: &str) -> af_composition::adapter_profile::AdapterProfile {
    let mut registry = af_composition::adapter::AdapterRegistry::new();
    af_composition::agent::register_builtin_adapters(&mut registry)
        .expect("builtin adapters");
    registry
        .register_tool(std::sync::Arc::new(
            af_composition::local_data::LocalDataToolAdapter::new(
                "local-validate",
                "1.0.0",
                af_composition::local_data::LocalDataOperation::ValidateCompare,
            )
            .expect("local validate adapter"),
        ))
        .expect("register local validate");
    af_composition::adapter_profile::profile_from_value(
        &json!({
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": "dfir01a-slot-profile",
            "profile_version": "1.0.0",
            "implementation_id": "react-model",
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {
                "default_tool": "local-validate",
                "final_on_observation": "true",
                "args_template": template
            },
            "tool_catalog": ["local-validate"],
            "tool_call_limit": 8,
            "prompt_template": "task={task}\nobs={observation}",
            "context_fields": ["task", "observation"],
            "input_type": "string",
            "output_type": "string",
            "failure_types": ["capability"],
            "model_budget": 8,
            "tool_budget": 8
        }),
        &registry,
    )
    .expect("slot profile")
}

fn model_request(task: String) -> af_composition::adapter::ModelRequest {
    af_composition::adapter::ModelRequest {
        invocation_id: "m#1".to_owned(),
        component: "join-model".to_owned(),
        agent_id: "join".to_owned(),
        task,
        context: String::new(),
        current_observation: None,
        historical_result: None,
        attempt: 1,
        occurrence: "m-1".to_owned(),
        capabilities: Vec::new(),
        conversation: String::new(),
    }
}

#[test]
fn profile_slots_compose_real_handoff_and_validator_detects_tamper() {
    use af_composition::adapter::{ModelAction, ModelResponse, ToolAdapter, ToolRequest, ToolResult};
    use af_composition::local_data::{LocalDataOperation, LocalDataToolAdapter};

    let template = "left={task};right={input:reference};parse_json=true;expect_equal=true";
    let profile = slot_profile(template);
    let validator = LocalDataToolAdapter::new(
        "local-validate",
        "1.0.0",
        LocalDataOperation::ValidateCompare,
    )
    .expect("validator");

    // Equal facts: the real compare tool computes valid=true from both slots.
    let ok_task = handoff("json:{\"k\":1}", "json:{\"k\":1}");
    let (response, _trace) =
        af_composition::adapter_profile::decide_with_profile(&profile, &model_request(ok_task), 0)
            .expect("decision");
    let args = match response {
        ModelResponse::Action(ModelAction::ToolCall { tool, args }) => {
            assert_eq!(tool, "local-validate");
            args
        }
        other => panic!("expected tool call, got {other:?}"),
    };
    let observation = match validator.invoke(&ToolRequest {
        invocation_id: "t#1".to_owned(),
        component: "join-tool".to_owned(),
        tool: "local-validate".to_owned(),
        args,
        context: String::new(),
        attempt: 1,
    }) {
        ToolResult::Observation { observation } => observation,
        ToolResult::Fault(fault) => panic!("validator fault: {fault:?}"),
    };
    let fact: Value = serde_json::from_str(
        observation
            .strip_prefix("json:")
            .expect("local json prefix"),
    )
    .expect("validator fact json");
    assert_eq!(fact["valid"], json!(true));
    assert_eq!(fact["equal"], json!(true));

    // Tampered independent reference: the same tool reports real differences.
    let tampered_task = handoff("json:{\"k\":1}", "json:{\"k\":2}");
    let (response, _trace) = af_composition::adapter_profile::decide_with_profile(
        &profile,
        &model_request(tampered_task),
        0,
    )
    .expect("decision");
    let args = match response {
        ModelResponse::Action(ModelAction::ToolCall { args, .. }) => args,
        other => panic!("expected tool call, got {other:?}"),
    };
    let observation = match validator.invoke(&ToolRequest {
        invocation_id: "t#2".to_owned(),
        component: "join-tool".to_owned(),
        tool: "local-validate".to_owned(),
        args,
        context: String::new(),
        attempt: 1,
    }) {
        ToolResult::Observation { observation } => observation,
        ToolResult::Fault(fault) => panic!("validator fault: {fault:?}"),
    };
    let fact: Value = serde_json::from_str(observation.strip_prefix("json:").unwrap()).unwrap();
    assert_eq!(fact["valid"], json!(false), "{fact}");
    assert_eq!(fact["equal"], json!(false));
    assert!(
        fact["errors"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["error"] == json!("not_equal"))),
        "tamper must surface a concrete error: {fact}"
    );
}

#[test]
fn profile_slot_templates_fail_closed() {
    let template = "left={task};right={input:reference};parse_json=true";
    let profile = slot_profile(template);

    // A slot template receiving ordinary task text cannot invent the binding.
    let err = af_composition::adapter_profile::decide_with_profile(
        &profile,
        &model_request("json:{\"k\":1}".to_owned()),
        0,
    )
    .expect_err("non-handoff task must fail");
    assert_eq!(err.code(), "args_template_rejected");

    // A handoff lacking the requested slot fails rather than substituting empty.
    let partial = format!(
        "{}{}",
        af_composition::ORCH_HANDOFF_PREFIX,
        json!({"task": "json:{\"k\":1}", "inputs": {"other": "json:{\"k\":1}"}})
    );
    let err =
        af_composition::adapter_profile::decide_with_profile(&profile, &model_request(partial), 0)
            .expect_err("missing slot must fail");
    assert_eq!(err.code(), "args_template_rejected");

    // Registration rejects malformed placeholders and constant-only templates.
    let mut registry = af_composition::adapter::AdapterRegistry::new();
    af_composition::agent::register_builtin_adapters(&mut registry)
        .expect("builtin adapters");
    registry
        .register_tool(std::sync::Arc::new(
            af_composition::local_data::LocalDataToolAdapter::new(
                "local-validate",
                "1.0.0",
                af_composition::local_data::LocalDataOperation::ValidateCompare,
            )
            .expect("local validate adapter"),
        ))
        .expect("register local validate");
    let malformed = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "bad", "profile_version": "1.0.0",
        "implementation_id": "react-model", "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "local-validate", "args_template": "left={task};right={bogus}"},
        "tool_catalog": ["local-validate"], "tool_call_limit": 8,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string", "output_type": "string",
        "failure_types": ["capability"], "model_budget": 8, "tool_budget": 8
    });
    let err = af_composition::adapter_profile::profile_from_value(&malformed, &registry)
        .expect_err("unknown placeholder rejected");
    assert_eq!(err.code(), "args_template_rejected");

    let constant = malformed.clone();
    let mut constant = constant;
    constant["config"]["args_template"] = json!("left=json:%7B%7D;right=json:%7B%7D");
    let err = af_composition::adapter_profile::profile_from_value(&constant, &registry)
        .expect_err("constant template rejected");
    assert_eq!(err.code(), "args_template_rejected");
}

#[test]
fn legacy_single_slot_template_is_unchanged() {
    let mut registry = af_composition::adapter::AdapterRegistry::new();
    af_composition::agent::register_builtin_adapters(&mut registry)
        .expect("builtin adapters");
    registry
        .register_tool(std::sync::Arc::new(
            af_composition::local_data::LocalDataToolAdapter::new(
                "local-json",
                "1.0.0",
                af_composition::local_data::LocalDataOperation::JsonTransform,
            )
            .expect("local json adapter"),
        ))
        .expect("register local json");
    let profile = af_composition::adapter_profile::profile_from_value(
        &json!({
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": "legacy-template", "profile_version": "1.0.0",
            "implementation_id": "react-model", "implementation_version": "1.0.0",
            "kind": "model",
            "config": {
                "default_tool": "local-json",
                "args_template": "document={task};path=/matches"
            },
            "tool_catalog": ["local-json"], "tool_call_limit": 8,
            "prompt_template": "task={task}\nobs={observation}",
            "context_fields": ["task", "observation"],
            "input_type": "string", "output_type": "string",
            "failure_types": ["capability"], "model_budget": 8, "tool_budget": 8
        }),
        &registry,
    )
    .expect("legacy profile");
    // Ordinary task text (no handoff prefix) keeps the Round37 substitution.
    let (response, _) = af_composition::adapter_profile::decide_with_profile(
        &profile,
        &model_request("raw;task&text".to_owned()),
        0,
    )
    .expect("decision");
    if let af_composition::adapter::ModelResponse::Action(
        af_composition::adapter::ModelAction::ToolCall { args, .. },
    ) = response
    {
        assert!(
            args.starts_with("document=raw%3Btask%26text;path=/matches"),
            "unexpected legacy composition: {args}"
        );
    } else {
        panic!("expected tool call");
    }
}

// ---------------------------------------------------------------------------
// Full engine path: two real local-tool producers joined into one compare run
// through typed data edges, driven via the same SessionManager dispatch used
// by the stdio binary and loopback bridge.
// ---------------------------------------------------------------------------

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
) {
    let harness = tool_first_harness(&format!("{agent_id}-harness"), component, adapter);
    let assembled = dispatch(
        manager,
        "studio.harness.assemble",
        json!({"session_id": session, "document": harness}),
    );
    dispatch(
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
    let created = dispatch(
        manager,
        "agent.instantiate",
        json!({"session_id": session, "definition": agent_id, "version": "1.0.0", "name": instance}),
    );
    let instance_id = created["instance_id"].as_str().unwrap().to_owned();
    dispatch(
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
    dispatch(
        manager,
        "studio.instance.seal",
        json!({"session_id": session, "instance_id": instance_id,
               "profiles": [{"component": format!("{component}-model"),
                             "profile_id": format!("{agent_id}-profile"),
                             "profile_version": "1.0.0"}]}),
    );
}

#[test]
fn engine_joins_two_terminal_upstreams_through_real_data_edges() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "dfir01a-join-engine";
    dispatch(&mut manager, "session.create", json!({"session_id": session}));
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": session}),
    );
    for (adapter, operation) in [
        ("local-json", "local-json-transform@1"),
        ("local-validate", "local-validate-compare@1"),
    ] {
        dispatch(
            &mut manager,
            "studio.tool.local.register",
            json!({"session_id": session, "adapter_id": adapter, "version": "1.0.0",
                   "operation": operation, "result_cap": 128}),
        );
    }
    dispatch(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    dispatch(&mut manager, "studio.worker.enable", json!({"session_id": session}));

    register_agent(
        &mut manager, session, "pa-def", "pa-inst", "pa-c", "local-json",
        "document={task}",
    );
    register_agent(
        &mut manager, session, "pb-def", "pb-inst", "pb-c", "local-json",
        "document={task}",
    );
    register_agent(
        &mut manager,
        session,
        "join-def",
        "join-inst",
        "join-c",
        "local-validate",
        "left={task};right={input:reference};parse_json=true;expect_equal=true",
    );

    let report = run_steppable(&mut manager, session, join_document());
    assert_eq!(report["terminal"].as_str(), Some("succeeded"), "{report}");
    let task_runs: Vec<&Value> = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["kind"] == "task")
        .collect();
    assert_eq!(task_runs.len(), 3, "all three task steps ran");
    let join_step = task_runs
        .iter()
        .find(|step| step["step_id"] == json!("step_c"))
        .expect("join step report");
    assert!(
        join_step["terminal"].as_str() == Some("succeeded"),
        "join step must succeed: {join_step}"
    );

    // The join run's final answer is the REAL compare fact computed from both
    // upstream facts, not an externally supplied valid flag.
    let join_run_id = join_step["run_ids"][0].as_str().unwrap();
    let run_report = dispatch(
        &mut manager,
        "agent.run.report",
        json!({"session_id": session, "run_id": join_run_id}),
    );
    let final_answer = run_report["invocation_rows"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|row| row["role"] == json!("agent"))
        .and_then(|row| row["handler_output"].as_str())
        .expect("agent final answer");
    assert!(final_answer.contains("\"valid\":true"), "{final_answer}");
    assert!(final_answer.contains("\"equal\":true"), "{final_answer}");
    dispatch(&mut manager, "shutdown", json!({}));
}

fn envelope(evidence_id: &str, completeness: &str, validation: Option<Value>) -> Value {
    let mut object = json!({
        "schema": "agentflow.evidence-envelope-v1",
        "case_id": "case-x",
        "evidence_id": evidence_id,
        "source_id": "local-event-filter",
        "source_digest": null,
        "source_locator": format!("task://case-x/{evidence_id}"),
        "records": [{"evidence_id": evidence_id}],
        "returned_count": 1,
        "total_count_if_known": 1,
        "local_truncated": false,
        "upstream_incomplete": false,
        "upstream_invalid": false,
        "recollection": false,
        "recollection_of": [],
        "completeness": completeness,
        "transform_lineage": [],
        "validation": Value::Null,
        "diagnostics": []
    });
    if let Some(validation) = validation {
        object["validation"] = validation;
    }
    object
}

fn run_gate(evidence: Value) -> Value {
    use af_composition::adapter::{ToolAdapter, ToolRequest, ToolResult};
    use af_composition::local_data::{LocalDataOperation, LocalDataToolAdapter};
    let gate = LocalDataToolAdapter::new(
        "local-acceptance-gate",
        "1.0.0",
        LocalDataOperation::AcceptanceGate,
    )
    .expect("gate adapter");
    let encoded = af_composition::extension::encode_param_value_segment(
        &serde_json::to_string(&evidence).unwrap(),
    );
    let observation = match gate.invoke(&ToolRequest {
        invocation_id: "g#1".to_owned(),
        component: "gate-tool".to_owned(),
        tool: "local-acceptance-gate".to_owned(),
        args: format!("evidence={encoded}"),
        context: String::new(),
        attempt: 1,
    }) {
        ToolResult::Observation { observation } => observation,
        ToolResult::Fault(fault) => panic!("gate fault: {fault:?}"),
    };
    serde_json::from_str(observation.strip_prefix("json:").unwrap()).unwrap()
}

#[test]
fn gate_walks_envelope_parents_before_accepting() {
    // Fully complete, fully valid lineage is ACCEPTED from the final envelope.
    let parent_ok = envelope("E-parent", "COMPLETE", Some(json!({"valid": true, "errors": []})));
    let mut child_ok = envelope("E-child", "COMPLETE", Some(json!({"valid": true, "errors": []})));
    child_ok["parents"] = json!([parent_ok]);
    let fact = run_gate(child_ok);
    assert_eq!(fact["verdict"], json!("ACCEPTED"), "{fact}");

    // A complete child cannot cure an INCOMPLETE parent reached via lineage.
    let incomplete_parent = envelope("E-incomplete", "INCOMPLETE", None);
    let mut child = envelope("E-child-2", "COMPLETE", Some(json!({"valid": true, "errors": []})));
    child["parents"] = json!([incomplete_parent]);
    let fact = run_gate(child);
    assert_eq!(fact["verdict"], json!("INCOMPLETE"), "{fact}");
    assert!(
        fact["reasons"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row.as_str().unwrap_or("").contains("E-incomplete"))),
        "the parent evidence id must appear in reasons: {fact}"
    );

    // A parent validation failure forces REJECTED through the real edge.
    let rejected_parent =
        envelope("E-rejected", "COMPLETE", Some(json!({"valid": false, "errors": ["/items"]})));
    let mut child = envelope("E-child-3", "COMPLETE", Some(json!({"valid": true, "errors": []})));
    child["parents"] = json!([rejected_parent]);
    let fact = run_gate(child);
    assert_eq!(fact["verdict"], json!("REJECTED"), "{fact}");
}

#[test]
fn bare_slot_modifier_strips_local_transport_only() {
    use af_composition::adapter::{ModelAction, ModelResponse};
    use af_composition::local_data::{LocalDataOperation, LocalDataToolAdapter};

    let template = "document={task};expected_total={input:total:bare};case_id={input:caseid:bare}";
    let profile = slot_profile(template);
    let task = format!(
        "{}{}",
        af_composition::ORCH_HANDOFF_PREFIX,
        json!({
            "task": "json:{\"records\":[]}",
            "inputs": {
                "total": "obs=local-field-text:3",
                "caseid": "action=final&answer=local-field-text:case-a"
            }
        })
    );
    let (response, _) =
        af_composition::adapter_profile::decide_with_profile(&profile, &model_request(task), 0)
            .expect("decision");
    let args = match response {
        ModelResponse::Action(ModelAction::ToolCall { args, .. }) => args,
        other => panic!("expected tool call, got {other:?}"),
    };
    assert!(args.contains("expected_total=3"), "{args}");
    assert!(args.contains("case_id=case-a"), "{args}");
    // A normal business value containing a colon is returned untouched.
    let ordinary = format!(
        "{}{}",
        af_composition::ORCH_HANDOFF_PREFIX,
        json!({"task": "x", "inputs": {"total": "obs=local-field-text:host:8080"}})
    );
    let profile2 = {
        let mut registry = af_composition::adapter::AdapterRegistry::new();
        af_composition::agent::register_builtin_adapters(&mut registry).expect("builtin");
        registry
            .register_tool(std::sync::Arc::new(
                LocalDataToolAdapter::new(
                    "local-validate",
                    "1.0.0",
                    LocalDataOperation::ValidateCompare,
                )
                .expect("adapter"),
            ))
            .expect("register");
        af_composition::adapter_profile::profile_from_value(
            &json!({
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": "bare-ordinary", "profile_version": "1.0.0",
                "implementation_id": "react-model", "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": "local-validate",
                           "args_template": "left={task};right={input:total:bare}"},
                "tool_catalog": ["local-validate"], "tool_call_limit": 8,
                "prompt_template": "task={task}\nobs={observation}",
                "context_fields": ["task", "observation"],
                "input_type": "string", "output_type": "string",
                "failure_types": ["capability"], "model_budget": 8, "tool_budget": 8
            }),
            &registry,
        )
        .expect("profile")
    };
    let (response, _) = af_composition::adapter_profile::decide_with_profile(
        &profile2,
        &model_request(ordinary),
        0,
    )
    .expect("decision");
    if let ModelResponse::Action(ModelAction::ToolCall { args, .. }) = response {
        assert!(
            args.ends_with("right=host:8080"),
            "non-adapter colon content must survive (colons are not segment-encoded): {args}"
        );
    } else {
        panic!("expected tool call");
    }
    // Registration still rejects malformed slot grammar.
    let mut registry = af_composition::adapter::AdapterRegistry::new();
    af_composition::agent::register_builtin_adapters(&mut registry).expect("builtin");
    registry
        .register_tool(std::sync::Arc::new(
            LocalDataToolAdapter::new(
                "local-validate",
                "1.0.0",
                LocalDataOperation::ValidateCompare,
            )
            .expect("adapter"),
        ))
        .expect("register");
    let malformed = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "bare-bad", "profile_version": "1.0.0",
        "implementation_id": "react-model", "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "local-validate",
                   "args_template": "left={task};right={input:total:naked}"},
        "tool_catalog": ["local-validate"], "tool_call_limit": 8,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string", "output_type": "string",
        "failure_types": ["capability"], "model_budget": 8, "tool_budget": 8
    });
    let err = af_composition::adapter_profile::profile_from_value(&malformed, &registry)
        .expect_err("unknown modifier rejected");
    assert_eq!(err.code(), "args_template_rejected");
}

#[test]
fn failed_named_upstream_fails_the_joining_task_without_substitute() {
    let mut manager = SessionManager::load().expect("manager");
    let session = "dfir01a-join-fail";
    dispatch(&mut manager, "session.create", json!({"session_id": session}));
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": session}),
    );
    dispatch(
        &mut manager,
        "studio.tool.local.register",
        json!({"session_id": session, "adapter_id": "local-json", "version": "1.0.0",
               "operation": "local-json-transform@1", "result_cap": 128}),
    );
    dispatch(
        &mut manager,
        "studio.tool.local.register",
        json!({"session_id": session, "adapter_id": "local-validate", "version": "1.0.0",
               "operation": "local-validate-compare@1", "result_cap": 128}),
    );
    dispatch(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    dispatch(&mut manager, "studio.worker.enable", json!({"session_id": session}));

    register_agent(
        &mut manager, session, "pa-def", "pa-inst", "pa-c", "local-json",
        "document={task}",
    );
    register_agent(
        &mut manager, session, "pb-def", "pb-inst", "pb-c", "local-json",
        "document={task}",
    );
    register_agent(
        &mut manager,
        session,
        "join-def",
        "join-inst",
        "join-c",
        "local-validate",
        "left={task};right={input:reference};parse_json=true;expect_equal=true",
    );

    // Point the named producer at a malformed task so its child run fails.
    let mut document = join_document();
    document["steps"][1]["input"] = json!("not-json-at-all");
    document["id"] = json!("dfir01a-join-fail-doc");
    let report = run_steppable(&mut manager, session, document);
    // The failed producer aborts the collaboration; the joining task never
    // receives a fabricated reference (no substitute is synthesized).
    assert_eq!(
        report["terminal"].as_str(),
        Some("failed"),
        "a failed named upstream must fail the collaboration: {report}"
    );
    dispatch(&mut manager, "shutdown", json!({}));
}
