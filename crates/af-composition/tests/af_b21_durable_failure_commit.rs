//! AF-B21 Durable Collaboration Failure Commit Closure — dedicated target.
//!
//! Contract under test: when a durable collaboration reaches a decisive
//! business failure (child `pre_dispatch` budget refusal, parent admission
//! refusal, ordinary child failure), the parent collaboration must commit its
//! authoritative terminal control snapshot through the existing Owner/Fence
//! Store before the failing RPC returns. The in-memory phase and the persisted
//! phase must agree at that point, without an implicit Hibernate or repair
//! write. A commit failure must fail closed (no fake terminal, no business
//! re-execution, no silent success).
//!
//! Scenarios:
//! * A: original same-host `cap5` counterexample — Receive succeeds (2 model /
//!   1 tool), Reference exhausts its model allowance at `m2` (1 model / 1 tool
//!   before the refusal); Quarantine/Review never start.
//! * B: child Tool `pre_dispatch` refusal with a two-tool harness.
//! * C: parent admission refusal (zero model allowance).
//! * D: ordinary business failure positive control.
//! * E: ordinary success positive control.
//! * F: injected control-snapshot commit failure fails closed.
//!
//! Evidence is written under `.af-b21-fix/evidence/`.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::SessionManager;
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Harness / project construction
// ---------------------------------------------------------------------------

fn tool_first_harness(
    id: &str,
    component: &str,
    adapter: &str,
    model_budget: u64,
    tool_budget: u64,
) -> Value {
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
        "budgets": {"model_calls": model_budget, "tool_calls": tool_budget,
                    "invocations": 8, "advance_turns": 128}
    })
}

/// Two real tool calls in one child run: `m1 -> t1 -> m2 -> t2 -> m3`.
/// `m1` has no observation and dispatches `t1`; `m2` receives `t1`'s output as
/// its task (no context) and dispatches `t2`; `m3` finalizes from `t2`.
fn two_tool_harness(
    id: &str,
    component: &str,
    adapter: &str,
    model_budget: u64,
    tool_budget: u64,
) -> Value {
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
            {"id": "t2", "kind": "tool", "component": format!("{component}-tool2"),
             "behavior": "echo", "version": "1.0.0", "implementation": adapter,
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m3", "kind": "model", "component": format!("{component}-model"),
             "behavior": "react_model", "version": "1.0.0", "implementation": "react-model",
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "m2", "t2", "m3"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "m2", "from_port": "out", "to": "t2", "to_port": "in"},
            {"from": "t2", "from_port": "out", "to": "m3", "to_port": "context"},
            {"from": "task", "from_port": "out", "to": "m3", "to_port": "in"}
        ],
        "budgets": {"model_calls": model_budget, "tool_calls": tool_budget,
                    "invocations": 8, "advance_turns": 128}
    })
}

fn bindings_of(assembly: &Value) -> Vec<Value> {
    let mut unique = BTreeMap::new();
    for row in assembly["implementation_bindings"]
        .as_array()
        .expect("implementation_bindings")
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

// ---------------------------------------------------------------------------
// RPC host
// ---------------------------------------------------------------------------

/// The worker facility is a single process-global resource. Serialize these
/// tests and close the facility on drop so every test installs its own pool,
/// exactly like the product's one-host-per-process rule.
static TEST_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Host {
    manager: SessionManager,
    session: String,
    _guard: std::sync::MutexGuard<'static, ()>,
}

impl Host {
    fn load(tag: &str) -> Self {
        let guard = TEST_MUTEX
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(facility) = af_composition::ExecutionFacility::global()
            && !facility.is_fully_shutdown()
        {
            let _ = facility.close(1_000);
        }
        Self {
            manager: SessionManager::load().expect("SessionManager"),
            session: format!("af-b21-{tag}-{}", std::process::id()),
            _guard: guard,
        }
    }

    fn ok(&mut self, op: &str, params: Value) -> Value {
        let mut params = params;
        params
            .as_object_mut()
            .unwrap_or_else(|| panic!("{op} params must be an object"))
            .insert("session_id".to_owned(), json!(self.session));
        let response = self.manager.dispatch(&json!({
            "request_id": format!("af-b21-{op}"),
            "op": op,
            "params": params,
        }));
        assert!(
            response["ok"].as_bool().unwrap_or(false),
            "op {op} failed: {response}"
        );
        response["data"].clone()
    }

    fn try_op(&mut self, op: &str, params: Value) -> Value {
        let mut params = params;
        params
            .as_object_mut()
            .unwrap_or_else(|| panic!("{op} params must be an object"))
            .insert("session_id".to_owned(), json!(self.session));
        self.manager.dispatch(&json!({
            "request_id": format!("af-b21-try-{op}"),
            "op": op,
            "params": params,
        }))
    }

    fn setup(&mut self) {
        self.ok("session.create", json!({}));
        self.ok("agent.registry.bootstrap", json!({}));
        for (adapter_id, operation) in [
            ("local-json", "local-json-transform@1"),
            ("local-event-filter", "local-event-filter@1"),
            ("local-forensic-review", "local-forensic-review@1"),
        ] {
            self.ok(
                "studio.tool.local.register",
                json!({"adapter_id": adapter_id, "version": "1.0.0",
                       "operation": operation, "result_cap": 128}),
            );
        }
        self.ok(
            "studio.effect.enable",
            json!({"mode": "automatic", "capacity": 4}),
        );
        self.ok("studio.worker.enable", json!({}));
    }

    fn register_agent(
        &mut self,
        agent_id: &str,
        instance: &str,
        component: &str,
        adapter: &str,
        template: &str,
        harness: &Value,
    ) -> String {
        let assembled = self.ok("studio.harness.assemble", json!({"document": harness}));
        self.ok(
            "agent.definition.register",
            json!({
                "id": agent_id,
                "version": "1.0.0",
                "task_input": "task",
                "result_output": "answer",
                "document": assembled["document"],
                "bindings": bindings_of(&assembled),
                "capabilities": ["local-deterministic", "local_data_read"]
            }),
        );
        let created = self.ok(
            "agent.instantiate",
            json!({"definition": agent_id, "version": "1.0.0", "name": instance}),
        );
        let instance_id = created["instance_id"]
            .as_str()
            .expect("instance_id")
            .to_owned();
        self.ok(
            "studio.profile.register",
            json!({"profile": {
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": format!("{agent_id}-profile"),
                "profile_version": "1.0.0",
                "implementation_id": "react-model",
                "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": adapter, "final_on_observation": "true",
                           "args_template": template},
                "tool_catalog": [adapter],
                "tool_call_limit": 128,
                "prompt_template": "task={task}\nobs={observation}",
                "context_fields": ["task", "observation"],
                "input_type": "string", "output_type": "string",
                "failure_types": ["capability"],
                "model_budget": 256, "tool_budget": 128
            }}),
        );
        self.ok(
            "studio.instance.seal",
            json!({"instance_id": instance_id,
                   "profiles": [{"component": format!("{component}-model"),
                                 "profile_id": format!("{agent_id}-profile"),
                                 "profile_version": "1.0.0"}]}),
        );
        instance_id
    }

    fn register_warehouse_team(&mut self, two_tool_reference: bool) {
        self.register_agent(
            "wh-receive",
            "wh-receive-instance",
            "wh-receive",
            "local-json",
            "document={task};path=/received",
            &tool_first_harness("wh-receive-harness", "wh-receive", "local-json", 4, 4),
        );
        let reference_harness = if two_tool_reference {
            two_tool_harness("wh-reference-harness", "wh-reference", "local-json", 3, 2)
        } else {
            tool_first_harness("wh-reference-harness", "wh-reference", "local-json", 4, 4)
        };
        self.register_agent(
            "wh-reference",
            "wh-reference-instance",
            "wh-reference",
            "local-json",
            "document={task};path=/expected",
            &reference_harness,
        );
        if two_tool_reference {
            // Exactly one declared tool so the two independent steps leave a
            // remaining allowance of one for the second child.
            self.register_agent(
                "wh-receive-one",
                "wh-receive-one-instance",
                "wh-receive-one",
                "local-json",
                "document={task};path=/received",
                &tool_first_harness(
                    "wh-receive-one-harness",
                    "wh-receive-one",
                    "local-json",
                    2,
                    1,
                ),
            );
        }
        self.register_agent(
            "wh-quarantine",
            "wh-quarantine-instance",
            "wh-quarantine",
            "local-event-filter",
            "document={task};field=/status;equals=json:\"HOLD\"",
            &tool_first_harness(
                "wh-quarantine-harness",
                "wh-quarantine",
                "local-event-filter",
                4,
                4,
            ),
        );
        self.register_agent(
            "wh-review",
            "wh-review-instance",
            "wh-review",
            "local-forensic-review",
            "review_id=af-b21-review;left={task};reference={input:reference:json};reference_pointer=/items/0",
            &tool_first_harness(
                "wh-review-harness",
                "wh-review",
                "local-forensic-review",
                4,
                4,
            ),
        );
    }

    fn warehouse_document(model_calls: u64, tool_calls: u64) -> Value {
        json!({
            "format": "agentflow.orchestration.experimental",
            "format_version": 1,
            "id": "warehouse-quality-pipeline",
            "version": "1.0.0",
            "entry_task": "json:{}",
            "agents": [
                {"node": "receive", "definition": "wh-receive", "version": "1.0.0",
                 "instance_name": "wh-receive-instance", "capabilities": []},
                {"node": "reference", "definition": "wh-reference", "version": "1.0.0",
                 "instance_name": "wh-reference-instance", "capabilities": []},
                {"node": "quarantine", "definition": "wh-quarantine", "version": "1.0.0",
                 "instance_name": "wh-quarantine-instance", "capabilities": []},
                {"node": "review", "definition": "wh-review", "version": "1.0.0",
                 "instance_name": "wh-review-instance", "capabilities": []}
            ],
            "steps": [
                {"id": "receive", "kind": "task", "agent": "receive", "input": "entry", "max_turns": 8},
                {"id": "reference", "kind": "task", "agent": "reference", "input": "entry", "max_turns": 8},
                {"id": "quarantine", "kind": "task", "agent": "quarantine",
                 "input": {"from": "receive", "port": "result"}, "max_turns": 8},
                {"id": "review", "kind": "task", "agent": "review",
                 "input": {"from": "quarantine", "port": "result"},
                 "inputs": [{"from": "reference", "port": "result", "name": "reference"}],
                 "max_turns": 8},
                {"id": "seq-receive", "kind": "sequence", "chain": ["receive"]},
                {"id": "seq-reference", "kind": "sequence", "chain": ["reference"]}
            ],
            "edges": [
                {"from_step": "receive", "from_port": "result", "to_step": "quarantine",
                 "to_port": "task", "input_type": "string", "output_type": "string",
                 "on_failure": "abort", "budget_owner": "root"},
                {"from_step": "quarantine", "from_port": "result", "to_step": "review",
                 "to_port": "task", "input_type": "string", "output_type": "string",
                 "on_failure": "abort", "budget_owner": "root"},
                {"from_step": "reference", "from_port": "result", "to_step": "review",
                 "to_port": "input:reference", "input_type": "string",
                 "output_type": "string", "on_failure": "abort", "budget_owner": "root"}
            ],
            "budget": {
                "max_delegations": 8, "max_depth": 4, "max_tasks": 8,
                "max_turns_per_run": 8,
                "model_calls": model_calls, "tool_calls": tool_calls
            }
        })
    }

    fn single_agent_document(definition: &str, instance: &str, model_calls: u64) -> Value {
        json!({
            "format": "agentflow.orchestration.experimental",
            "format_version": 1,
            "id": "af-b21-single",
            "version": "1.0.0",
            "entry_task": "json:{}",
            "agents": [
                {"node": "receive", "definition": definition, "version": "1.0.0",
                 "instance_name": instance, "capabilities": []}
            ],
            "steps": [
                {"id": "receive", "kind": "task", "agent": "receive", "input": "entry", "max_turns": 8},
                {"id": "seq-receive", "kind": "sequence", "chain": ["receive"]}
            ],
            "edges": [],
            "budget": {
                "max_delegations": 8, "max_depth": 4, "max_tasks": 8,
                "max_turns_per_run": 8,
                "model_calls": model_calls, "tool_calls": 24
            }
        })
    }

    fn two_agent_tool_document() -> Value {
        json!({
            "format": "agentflow.orchestration.experimental",
            "format_version": 1,
            "id": "af-b21-tool-refusal",
            "version": "1.0.0",
            "entry_task": "json:{}",
            "agents": [
                {"node": "receive", "definition": "wh-receive-one", "version": "1.0.0",
                 "instance_name": "wh-receive-one-instance", "capabilities": []},
                {"node": "reference", "definition": "wh-reference", "version": "1.0.0",
                 "instance_name": "wh-reference-instance", "capabilities": []}
            ],
            "steps": [
                {"id": "receive", "kind": "task", "agent": "receive", "input": "entry", "max_turns": 8},
                {"id": "reference", "kind": "task", "agent": "reference", "input": "entry", "max_turns": 8},
                {"id": "seq-receive", "kind": "sequence", "chain": ["receive"]},
                {"id": "seq-reference", "kind": "sequence", "chain": ["reference"]}
            ],
            "edges": [],
            "budget": {
                "max_delegations": 8, "max_depth": 4, "max_tasks": 8,
                "max_turns_per_run": 8,
                "model_calls": 32, "tool_calls": 2
            }
        })
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if !self.manager.is_closed() {
            self.manager.shutdown();
        }
    }
}

// ---------------------------------------------------------------------------
// Assertions / evidence
// ---------------------------------------------------------------------------

fn entry_input(records: &[Value]) -> String {
    let expected: Vec<&Value> = records
        .iter()
        .filter(|record| record.get("status").and_then(Value::as_str) == Some("HOLD"))
        .collect();
    format!(
        "json:{}",
        json!({
            "received": records,
            "expected": {
                "count": expected.len(),
                "items": expected,
                "truncated": false,
                "matching": "exact_typed_field_equality",
                "field": "/status",
            }
        })
    )
}

fn standard_records(tag: &str) -> Vec<Value> {
    vec![
        json!({"sku": format!("{tag}-A"), "qty": 11, "status": "HOLD"}),
        json!({"sku": format!("{tag}-B"), "qty": 3, "status": "PASS"}),
    ]
}

fn invocation_rows<'a>(report: &'a Value, role: &str) -> Vec<&'a Value> {
    report["invocation_rows"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|row| row["role"] == json!(role))
                .collect()
        })
        .unwrap_or_default()
}

fn child_report(host: &mut Host, status: &Value, task_id: &str) -> Value {
    let child = status["children"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["task_id"] == json!(task_id)))
        .unwrap_or_else(|| panic!("child {task_id} missing: {status}"));
    assert_eq!(child["settled"], json!(true), "child {task_id}: {status}");
    host.ok("agent.run.report", json!({"run_id": child["child_run_id"]}))
}

fn profile_totals(status: &Value) -> BTreeMap<String, u64> {
    let mut totals = BTreeMap::new();
    let profiles = status["shared_budget"]["state"]["profiles"]
        .as_object()
        .expect("profiles");
    for key in [
        "model_settled",
        "tool_settled",
        "model_reserved",
        "tool_reserved",
        "model_unknown",
        "tool_unknown",
        "model_occupied",
        "tool_occupied",
    ] {
        let value = profiles
            .values()
            .map(|profile| profile[key].as_u64().expect("u64 profile row"))
            .sum();
        totals.insert(key.to_owned(), value);
    }
    totals
}

fn write_evidence(tag: &str, value: &Value) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".af-b21-fix/evidence");
    std::fs::create_dir_all(&dir).expect("evidence dir");
    std::fs::write(
        dir.join(format!("af-b21-rust-{tag}.json")),
        serde_json::to_string_pretty(value).expect("json"),
    )
    .expect("write evidence");
}

/// Drives the durable instance until the first non-OK advance. Returns the
/// failing response, the number of successful advances, and the last committed
/// `snapshot_revision` observed through the read-only status view.
fn drive_to_first_error(
    host: &mut Host,
    instance_id: &str,
    max_actions: u64,
    child_max_turns: u64,
) -> (Value, usize, u64) {
    let mut last_revision = 0;
    for advance in 0..24 {
        let response = host.try_op(
            "agent.orchestration.durable.advance",
            json!({"instance_id": instance_id,
                   "max_actions": max_actions,
                   "child_max_turns": child_max_turns}),
        );
        if response["ok"] != json!(true) {
            return (response, advance, last_revision);
        }
        let phase = response["data"]["phase"].as_str().unwrap_or_default();
        assert!(
            !matches!(phase, "succeeded" | "failed" | "cancelled"),
            "instance reached {phase} without a failing advance: {response}"
        );
        let status = host.ok(
            "agent.orchestration.durable.status",
            json!({"instance_id": instance_id}),
        );
        last_revision = status["snapshot_revision"].as_u64().unwrap_or(0);
    }
    panic!("no failing advance within 24 attempts for {instance_id}");
}

fn assert_no_implicit_change(
    host: &mut Host,
    instance_id: &str,
    expected_code: &str,
    expected_phase: &str,
    revision: u64,
) {
    for _ in 0..3 {
        let response = host.try_op(
            "agent.orchestration.durable.advance",
            json!({"instance_id": instance_id, "max_actions": 2, "child_max_turns": 8}),
        );
        assert_eq!(response["ok"], json!(false), "{response}");
        assert_eq!(
            response["error"]["code"],
            json!(expected_code),
            "{response}"
        );
    }
    // Read-only views must not repair or advance the committed state.
    let first = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance_id}),
    );
    let inspect = host.ok(
        "agent.orchestration.instance.inspect",
        json!({"instance_id": instance_id}),
    );
    let second = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance_id}),
    );
    assert_eq!(first["snapshot_revision"], json!(revision), "{first}");
    assert_eq!(second["snapshot_revision"], json!(revision), "{second}");
    assert_eq!(inspect["phase"], json!(expected_phase), "{inspect}");
}

// ---------------------------------------------------------------------------
// A — original same-host cap5 counterexample
// ---------------------------------------------------------------------------

#[test]
fn model_refusal_commits_failed_parent_phase_before_error_return() {
    let mut host = Host::load("cap5");
    host.setup();
    host.register_warehouse_team(false);
    let instance = format!("af-b21-cap5-{}", std::process::id());
    let entry = entry_input(&standard_records("cap5"));
    let document = Host::warehouse_document(5, 8);
    host.ok(
        "agent.orchestration.durable.prepare",
        json!({"instance_id": instance, "execution_id": format!("{instance}-exec"),
               "document": document, "entry_input": entry}),
    );
    host.ok(
        "agent.orchestration.durable.start",
        json!({"instance_id": instance}),
    );

    let (failure, successful_advances, last_ok_revision) =
        drive_to_first_error(&mut host, &instance, 2, 8);
    assert_eq!(
        failure["error"]["code"],
        json!("orchestration_budget_exhausted"),
        "{failure}"
    );

    // Immediately after the failing advance — no Hibernate, cancel, restore,
    // re-import or manual store write.
    let inspect = host.ok(
        "agent.orchestration.instance.inspect",
        json!({"instance_id": instance}),
    );
    let status = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance}),
    );
    assert_eq!(inspect["phase"], json!("failed"), "{inspect}");
    assert_eq!(status["phase"], json!("failed"), "{status}");
    assert!(
        status["snapshot_revision"].as_u64().unwrap() > last_ok_revision,
        "terminal phase must be committed in a new revision: {status}"
    );
    assert_eq!(status["owner_released"], json!(false), "{status}");
    assert_eq!(
        inspect["terminal_error"]["code"],
        json!("orchestration_budget_exhausted"),
        "{inspect}"
    );

    // Child facts: Receive completed 2 model / 1 tool; Reference executed
    // 1 model / 1 tool before m2 was refused pre-dispatch.
    let receive = child_report(&mut host, &status, "receive");
    let reference = child_report(&mut host, &status, "reference");
    assert_eq!(receive["workflow_outcome"], json!("succeeded"), "{receive}");
    assert_eq!(invocation_rows(&receive, "agent").len(), 2, "{receive}");
    assert_eq!(invocation_rows(&receive, "tool").len(), 1, "{receive}");
    assert_eq!(
        reference["workflow_outcome"],
        json!("failed"),
        "{reference}"
    );
    assert_eq!(invocation_rows(&reference, "agent").len(), 1, "{reference}");
    assert_eq!(invocation_rows(&reference, "tool").len(), 1, "{reference}");
    let refusals = reference["budget_refusal_rows"]
        .as_array()
        .expect("refusal rows");
    assert!(
        refusals
            .iter()
            .any(|row| row["budget"] == json!("model_calls")
                && row["stage"] == json!("pre_dispatch")
                && row["node_id"] == json!("m2")
                && row["limit"] == json!(1)
                && row["observed"] == json!(1)),
        "{reference}"
    );
    // Quarantine/Review were never dispatched.
    let child_ids: Vec<&str> = status["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["task_id"].as_str())
        .collect();
    assert_eq!(child_ids, vec!["receive", "reference"], "{status}");

    // Parent ledger settled from actual consumption, with no open reservation.
    assert_eq!(
        inspect["ledger"]["model_calls_observed"],
        json!(3),
        "{status}"
    );
    assert_eq!(
        inspect["ledger"]["tool_calls_observed"],
        json!(2),
        "{status}"
    );
    assert_eq!(
        inspect["ledger"]["model_calls_reserved"],
        json!(0),
        "{status}"
    );
    assert_eq!(
        inspect["ledger"]["tool_calls_reserved"],
        json!(0),
        "{status}"
    );
    assert_eq!(inspect["ledger"]["integrity"], json!("healthy"), "{status}");
    let totals = profile_totals(&status);
    assert_eq!(totals["model_settled"], 3, "{status}");
    assert_eq!(totals["tool_settled"], 2, "{status}");
    assert_eq!(totals["model_reserved"], 0, "{status}");
    assert_eq!(totals["tool_reserved"], 0, "{status}");

    // Repeated advances are legal terminal rejections and change nothing.
    assert_no_implicit_change(
        &mut host,
        &instance,
        "orchestration_instance_terminal",
        "failed",
        status["snapshot_revision"].as_u64().unwrap(),
    );
    let after = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance}),
    );
    assert_eq!(
        profile_totals(&after),
        totals,
        "repeated rejection must not settle twice"
    );
    assert_eq!(
        after["children"], status["children"],
        "repeated rejection must not create child runs"
    );
    assert_eq!(
        invocation_rows(&child_report(&mut host, &after, "reference"), "agent").len(),
        1,
        "repeated rejection must not re-execute Reference"
    );

    write_evidence(
        "samehost-cap5",
        &json!({
            "instance_id": instance,
            "entry_input": entry,
            "document_budget": {"model_calls": 5, "tool_calls": 8},
            "successful_advances": successful_advances,
            "failure_response": failure,
            "inspect_phase": inspect["phase"],
            "durable_status": status,
            "reports": {"receive": receive, "reference": reference},
        }),
    );
}

// ---------------------------------------------------------------------------
// B — child Tool pre-dispatch refusal
// ---------------------------------------------------------------------------

#[test]
fn tool_refusal_commits_failed_parent_phase_before_error_return() {
    let mut host = Host::load("tool");
    host.setup();
    host.register_warehouse_team(true);
    let instance = format!("af-b21-tool-{}", std::process::id());
    let entry = entry_input(&standard_records("tool"));
    let document = Host::two_agent_tool_document();
    host.ok(
        "agent.orchestration.durable.prepare",
        json!({"instance_id": instance, "execution_id": format!("{instance}-exec"),
               "document": document, "entry_input": entry}),
    );
    host.ok(
        "agent.orchestration.durable.start",
        json!({"instance_id": instance}),
    );

    let (failure, successful_advances, last_ok_revision) =
        drive_to_first_error(&mut host, &instance, 8, 8);
    let code = failure["error"]["code"].as_str().unwrap_or_default();
    assert_eq!(code, "orchestration_budget_exhausted", "{failure}");
    let inspect = host.ok(
        "agent.orchestration.instance.inspect",
        json!({"instance_id": instance}),
    );
    let status = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance}),
    );
    assert_eq!(inspect["phase"], json!("failed"), "{inspect}");
    assert_eq!(status["phase"], json!("failed"), "{status}");
    assert!(
        status["snapshot_revision"].as_u64().unwrap() > last_ok_revision,
        "{status}"
    );

    let reference = child_report(&mut host, &status, "reference");
    let refusals = reference["budget_refusal_rows"]
        .as_array()
        .expect("refusal rows");
    assert!(
        refusals
            .iter()
            .any(|row| row["budget"] == json!("tool_calls")
                && row["stage"] == json!("pre_dispatch")
                && row["node_id"] == json!("t2")
                && row["limit"] == json!(1)
                && row["observed"] == json!(1)),
        "{reference}"
    );
    // The two-tool child really executed one tool call before the refusal.
    assert_eq!(invocation_rows(&reference, "tool").len(), 1, "{reference}");
    assert_eq!(
        inspect["ledger"]["tool_calls_observed"],
        json!(2),
        "{status}"
    );
    assert_eq!(inspect["ledger"]["integrity"], json!("healthy"), "{status}");
    let totals = profile_totals(&status);
    assert_eq!(totals["tool_settled"], 2, "{status}");
    assert_eq!(totals["tool_reserved"], 0, "{status}");
    assert_no_implicit_change(
        &mut host,
        &instance,
        "orchestration_instance_terminal",
        "failed",
        status["snapshot_revision"].as_u64().unwrap(),
    );

    write_evidence(
        "tool-refusal",
        &json!({
            "instance_id": instance,
            "successful_advances": successful_advances,
            "failure_response": failure,
            "durable_status": status,
            "reference_report": reference,
        }),
    );
}

// ---------------------------------------------------------------------------
// C — parent admission refusal
// ---------------------------------------------------------------------------

#[test]
fn parent_admission_refusal_commits_failed_phase_and_rejects_duplicate_prepare() {
    let mut host = Host::load("admission");
    host.setup();
    host.register_warehouse_team(false);
    let instance = format!("af-b21-admission-{}", std::process::id());
    let entry = entry_input(&standard_records("admission"));
    let document = Host::single_agent_document("wh-receive", "wh-receive-instance", 0);
    host.ok(
        "agent.orchestration.durable.prepare",
        json!({"instance_id": instance, "execution_id": format!("{instance}-exec"),
               "document": document.clone(), "entry_input": entry}),
    );
    host.ok(
        "agent.orchestration.durable.start",
        json!({"instance_id": instance}),
    );
    let failure = host.try_op(
        "agent.orchestration.durable.advance",
        json!({"instance_id": instance, "max_actions": 2, "child_max_turns": 8}),
    );
    assert_eq!(
        failure["error"]["code"],
        json!("orchestration_budget_exhausted"),
        "{failure}"
    );
    let status = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance}),
    );
    let inspect = host.ok(
        "agent.orchestration.instance.inspect",
        json!({"instance_id": instance}),
    );
    assert_eq!(inspect["phase"], json!("failed"), "{inspect}");
    assert_eq!(status["phase"], json!("failed"), "{status}");
    let revision = status["snapshot_revision"].as_u64().expect("revision");
    assert!(revision >= 2, "{status}");
    assert_eq!(
        inspect["ledger"]["model_calls_observed"],
        json!(0),
        "{status}"
    );
    assert_eq!(
        inspect["ledger"]["tool_calls_observed"],
        json!(0),
        "{status}"
    );
    assert_eq!(
        inspect["ledger"]["admission_refusals"],
        json!(1),
        "{status}"
    );
    assert_eq!(status["children"], json!([]), "{status}");

    // The committed terminal state cannot be replaced by a second prepare.
    let duplicate = host.try_op(
        "agent.orchestration.durable.prepare",
        json!({"instance_id": instance, "execution_id": format!("{instance}-exec-2"),
               "document": document, "entry_input": entry_input(&standard_records("admission"))}),
    );
    assert_eq!(duplicate["ok"], json!(false), "{duplicate}");
    assert_eq!(
        duplicate["error"]["code"],
        json!("duplicate_orchestration_instance"),
        "{duplicate}"
    );
    assert_no_implicit_change(
        &mut host,
        &instance,
        "orchestration_instance_terminal",
        "failed",
        revision,
    );

    write_evidence(
        "parent-admission",
        &json!({
            "instance_id": instance,
            "failure_response": failure,
            "durable_status": status,
            "duplicate_prepare": duplicate,
        }),
    );
}

// ---------------------------------------------------------------------------
// D — ordinary business failure positive control
// ---------------------------------------------------------------------------

#[test]
fn ordinary_business_failure_keeps_both_phase_views_consistent() {
    let mut host = Host::load("business");
    host.setup();
    host.register_warehouse_team(false);
    let instance = format!("af-b21-business-{}", std::process::id());
    // No `/received` member: the real local-json tool fails the child run.
    let entry = "json:{}".to_owned();
    let document = Host::single_agent_document("wh-receive", "wh-receive-instance", 24);
    host.ok(
        "agent.orchestration.durable.prepare",
        json!({"instance_id": instance, "execution_id": format!("{instance}-exec"),
               "document": document, "entry_input": entry}),
    );
    host.ok(
        "agent.orchestration.durable.start",
        json!({"instance_id": instance}),
    );
    let mut last = Value::Null;
    for _ in 0..16 {
        let response = host.try_op(
            "agent.orchestration.durable.advance",
            json!({"instance_id": instance, "max_actions": 2, "child_max_turns": 8}),
        );
        assert_eq!(response["ok"], json!(true), "{response}");
        last = response["data"].clone();
        if last["phase"] == json!("failed") {
            break;
        }
    }
    assert_eq!(last["phase"], json!("failed"), "{last}");
    let status = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance}),
    );
    let inspect = host.ok(
        "agent.orchestration.instance.inspect",
        json!({"instance_id": instance}),
    );
    assert_eq!(status["phase"], json!("failed"), "{status}");
    assert_eq!(inspect["phase"], json!("failed"), "{inspect}");
    assert_eq!(status["owner_released"], json!(false), "{status}");
    let report = child_report(&mut host, &status, "receive");
    assert_eq!(report["budget_refusals"], json!(0), "{report}");
    assert_eq!(report["workflow_outcome"], json!("failed"), "{report}");
    assert_eq!(
        inspect["ledger"]["integrity"],
        json!("healthy"),
        "{inspect}"
    );
    assert_eq!(profile_totals(&status)["model_reserved"], 0, "{status}");
    assert_eq!(profile_totals(&status)["tool_reserved"], 0, "{status}");

    write_evidence(
        "business-failure",
        &json!({
            "instance_id": instance,
            "failure_response": last,
            "durable_status": status,
            "report": report,
        }),
    );
}

// ---------------------------------------------------------------------------
// E — ordinary success positive control
// ---------------------------------------------------------------------------

#[test]
fn ordinary_success_keeps_both_phase_views_consistent() {
    let mut host = Host::load("success");
    host.setup();
    host.register_warehouse_team(false);
    let instance = format!("af-b21-success-{}", std::process::id());
    let entry = entry_input(&standard_records("success"));
    let document = Host::warehouse_document(24, 24);
    host.ok(
        "agent.orchestration.durable.prepare",
        json!({"instance_id": instance, "execution_id": format!("{instance}-exec"),
               "document": document, "entry_input": entry}),
    );
    host.ok(
        "agent.orchestration.durable.start",
        json!({"instance_id": instance}),
    );
    let mut last = Value::Null;
    for _ in 0..64 {
        let response = host.try_op(
            "agent.orchestration.durable.advance",
            json!({"instance_id": instance, "max_actions": 4, "child_max_turns": 32}),
        );
        assert_eq!(response["ok"], json!(true), "{response}");
        last = response["data"].clone();
        let phase = last["phase"].as_str().unwrap_or_default();
        assert_ne!(phase, "failed", "{last}");
        if phase == "succeeded" {
            break;
        }
    }
    assert_eq!(last["phase"], json!("succeeded"), "{last}");
    let status = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance}),
    );
    let inspect = host.ok(
        "agent.orchestration.instance.inspect",
        json!({"instance_id": instance}),
    );
    assert_eq!(status["phase"], json!("succeeded"), "{status}");
    assert_eq!(inspect["phase"], json!("succeeded"), "{inspect}");
    assert_eq!(
        inspect["ledger"]["integrity"],
        json!("healthy"),
        "{inspect}"
    );
    assert_eq!(
        inspect["ledger"]["model_calls_reserved"],
        json!(0),
        "{inspect}"
    );
    assert_eq!(
        inspect["ledger"]["tool_calls_reserved"],
        json!(0),
        "{inspect}"
    );
    let totals = profile_totals(&status);
    assert_eq!(totals["model_reserved"], 0, "{status}");
    assert_eq!(totals["tool_reserved"], 0, "{status}");
    // The parent observation is exactly the sum of handler-entered rows of the
    // four settled children; the shared profile settled the same actual facts.
    let mut reports = BTreeMap::new();
    let mut model_rows = 0usize;
    let mut tool_rows = 0usize;
    for task in ["receive", "reference", "quarantine", "review"] {
        let report = child_report(&mut host, &status, task);
        assert_eq!(
            report["workflow_outcome"],
            json!("succeeded"),
            "{task}: {report}"
        );
        assert_eq!(report["budget_refusals"], json!(0), "{task}: {report}");
        model_rows += invocation_rows(&report, "agent").len();
        tool_rows += invocation_rows(&report, "tool").len();
        reports.insert(task.to_owned(), report);
    }
    assert!(model_rows > 0 && tool_rows > 0, "{reports:?}");
    assert_eq!(
        inspect["ledger"]["model_calls_observed"],
        json!(model_rows),
        "{inspect}"
    );
    assert_eq!(
        inspect["ledger"]["tool_calls_observed"],
        json!(tool_rows),
        "{inspect}"
    );
    assert_eq!(totals["model_settled"], model_rows as u64, "{status}");
    assert_eq!(totals["tool_settled"], tool_rows as u64, "{status}");
    let child_count = status["children"].as_array().unwrap().len();
    assert_eq!(child_count, 4, "{status}");

    write_evidence(
        "success",
        &json!({
            "instance_id": instance,
            "final_advance": last,
            "durable_status": status,
            "inspect": inspect,
            "reports": reports,
        }),
    );
}

// ---------------------------------------------------------------------------
// F — control-snapshot commit failure fails closed
// ---------------------------------------------------------------------------

#[test]
fn snapshot_commit_failure_is_reported_and_never_fakes_failed_state() {
    let mut host = Host::load("commit");
    host.setup();
    host.register_warehouse_team(false);
    let instance = format!("af-b21-commit-{}", std::process::id());
    let entry = entry_input(&standard_records("commit"));
    let document = Host::single_agent_document("wh-receive", "wh-receive-instance", 0);
    host.ok(
        "agent.orchestration.durable.prepare",
        json!({"instance_id": instance, "execution_id": format!("{instance}-exec"),
               "document": document, "entry_input": entry}),
    );
    host.ok(
        "agent.orchestration.durable.start",
        json!({"instance_id": instance}),
    );
    let prepared = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance}),
    );
    let prepared_revision = prepared["snapshot_revision"].as_u64().expect("revision");
    host.ok(
        "agent.orchestration.durable.arm_fault",
        json!({"instance_id": instance, "fault": "after_ownership_before_snapshot_commit"}),
    );
    let failure = host.try_op(
        "agent.orchestration.durable.advance",
        json!({"instance_id": instance, "max_actions": 2, "child_max_turns": 8}),
    );
    assert_eq!(failure["ok"], json!(false), "{failure}");
    assert_eq!(
        failure["error"]["code"],
        json!("r34_collab_snapshot_commit_failed"),
        "{failure}"
    );
    let inspect = host.ok(
        "agent.orchestration.instance.inspect",
        json!({"instance_id": instance}),
    );
    assert_eq!(inspect["phase"], json!("commit_blocked"), "{inspect}");
    assert_eq!(
        inspect["terminal_error"]["code"],
        json!("orchestration_budget_exhausted"),
        "{inspect}"
    );
    // Fail closed: the disk still carries the last legal snapshot, not a fake
    // failed one and not an optimistic success.
    let status = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance}),
    );
    assert_eq!(status["phase"], json!("prepared"), "{status}");
    assert_eq!(
        status["snapshot_revision"],
        json!(prepared_revision),
        "{status}"
    );
    assert_eq!(status["owner_released"], json!(false), "{status}");
    assert_eq!(status["children"], json!([]), "{status}");

    // No terminal advance is possible; the commit failure is not hidden.
    let terminal = host.try_op(
        "agent.orchestration.durable.advance",
        json!({"instance_id": instance, "max_actions": 2}),
    );
    assert_eq!(
        terminal["error"]["code"],
        json!("orchestration_commit_blocked"),
        "{terminal}"
    );
    // Hibernate cannot bypass the failed commit: it must not release the owner.
    let hibernate = host.try_op(
        "agent.orchestration.durable.hibernate",
        json!({"instance_id": instance}),
    );
    assert_eq!(hibernate["ok"], json!(false), "{hibernate}");
    assert_eq!(
        hibernate["error"]["code"],
        json!("r34_collab_snapshot_commit_failed"),
        "{hibernate}"
    );
    let after = host.ok(
        "agent.orchestration.durable.status",
        json!({"instance_id": instance}),
    );
    assert_eq!(
        after["snapshot_revision"],
        json!(prepared_revision),
        "{after}"
    );
    assert_eq!(after["owner_released"], json!(false), "{after}");

    write_evidence(
        "commit-failure",
        &json!({
            "instance_id": instance,
            "prepared_status": prepared,
            "failure_response": failure,
            "inspect": inspect,
            "durable_status": status,
            "terminal_advance": terminal,
            "hibernate": hibernate,
            "status_after": after,
        }),
    );
}
