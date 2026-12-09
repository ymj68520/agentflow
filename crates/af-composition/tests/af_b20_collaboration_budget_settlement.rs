//! AF-B20 Collaboration Budget Settlement Integrity Closure — dedicated target.
//!
//! Contract under test: the parent collaboration settles each child
//! reservation from the child's **authoritative executed consumption**, never
//! from structured occurrence counts. A `pre_dispatch` refusal latches the
//! reducer occurrence terminal without scheduling any attempt, so it consumes
//! no model/tool call and must not fabricate an integrity violation. A call
//! that really entered its handler keeps its consumption even when the attempt
//! fails. Structural (non-invoke) occurrences are never call consumption.
//!
//! The scenarios reproduce the original independent-trial counterexamples with
//! the real SessionManager RPC surface, user-harness assembly, agent
//! definitions, sealed profiles, orchestration binding and collaboration
//! runtime:
//!
//! * A: four-agent mixed collaboration, model cap 9 — review `m2` refused
//!   pre-dispatch with `limit=1 observed=1`; actual model = 9.
//! * B: single source agent, model cap 1 — `m2` refused pre-dispatch; actual
//!   model = 1; cap-2 control succeeds with actual 2.
//! * C: four-agent mixed collaboration, tool cap 5 — inspect `skip` refused
//!   pre-dispatch; actual tool-class calls = 5.
//!
//! Every assertion reads real child invocation rows, the real refusal ledger
//! and the parent ledger; the parent's reported total is never used to infer
//! the number of handler calls.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::SessionManager;
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Harness / project construction (same authoring documents as the trial)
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

/// The trial's loop harness: a three-item FOREACH over `[inspect, skip,
/// inspect]`; the condition tool `choose` routes item 0/2 to the real
/// `m1 -> t1 -> m2` chain and item 1 to the `skip` tool. `retry` wraps the
/// real chain with the original bounded RETRY (`retry_occurrences: 2`).
fn loop_harness(id: &str, component: &str, adapter: &str, with_retry: bool) -> Value {
    let mut document = tool_first_harness(id, component, adapter);
    document["root"] = json!("outer");
    let nodes = document["nodes"].as_array_mut().expect("nodes");
    nodes.push(
        json!({"id": "choose", "kind": "tool", "component": "mix-choose",
        "behavior": "condition", "prefix": "op=eq;type=string;literal=inspect",
        "version": "1.0.0"}),
    );
    nodes.push(
        json!({"id": "skip", "kind": "tool", "component": "mix-skip",
        "behavior": "prefix", "prefix": "skipped", "version": "1.0.0"}),
    );
    let case_child = if with_retry { "retry" } else { "main" };
    nodes.push(
        json!({"id": "gate", "kind": "branch", "selector": 0, "cases": [
            {"ordinal": 1, "child": case_child},
            {"ordinal": 2, "child": "skip"}
        ]}),
    );
    nodes.push(json!({"id": "per", "kind": "sequence", "children": ["choose", "gate"]}));
    nodes.push(json!({"id": "outer", "kind": "foreach", "body": "per",
        "items": ["inspect", "skip", "inspect"]}));
    if with_retry {
        nodes.push(json!({"id": "retry", "kind": "retry", "child": "main"}));
    }
    let edges = document["edges"].as_array_mut().expect("edges");
    edges.push(json!({"from": "outer", "from_port": "item", "to": "choose", "to_port": "in"}));
    edges.push(json!({"from": "choose", "from_port": "code", "to": "gate", "to_port": "selector"}));
    edges.push(json!({"from": "outer", "from_port": "item", "to": "skip", "to_port": "in"}));
    document["budgets"] = json!({
        "model_calls": 16, "tool_calls": 16, "invocations": 32,
        "advance_turns": 256, "loop_iterations": 3,
        "retry_occurrences": if with_retry { json!(2) } else { json!(null) }
    });
    if !with_retry {
        document["budgets"]
            .as_object_mut()
            .expect("budgets")
            .remove("retry_occurrences");
    }
    document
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
    fn load() -> Self {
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
            session: format!("af-b20-{}", std::process::id()),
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
            "request_id": format!("af-b20-{op}"),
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
            "request_id": format!("af-b20-try-{op}"),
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

    #[allow(clippy::too_many_arguments)]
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

    fn mixed_document(model_calls: u64, tool_calls: u64) -> Value {
        json!({
            "format": "agentflow.orchestration.experimental",
            "format_version": 1,
            "id": "mixed-pipeline",
            "version": "1.0.0",
            "entry_task": "json:{}",
            "agents": [
                {"node": "source", "definition": "mix-source", "version": "1.0.0",
                 "instance_name": "mix-source-inst", "capabilities": []},
                {"node": "inspect", "definition": "mix-inspect", "version": "1.0.0",
                 "instance_name": "mix-inspect-inst", "capabilities": []},
                {"node": "reference", "definition": "mix-reference", "version": "1.0.0",
                 "instance_name": "mix-reference-inst", "capabilities": []},
                {"node": "review", "definition": "mix-review", "version": "1.0.0",
                 "instance_name": "mix-review-inst", "capabilities": []}
            ],
            "steps": [
                {"id": "source", "kind": "task", "agent": "source", "input": "entry", "max_turns": 8},
                {"id": "reference", "kind": "task", "agent": "reference", "input": "entry", "max_turns": 8},
                {"id": "inspect", "kind": "task", "agent": "inspect",
                 "input": {"from": "source", "port": "result"}, "max_turns": 64},
                {"id": "review", "kind": "task", "agent": "review",
                 "input": {"from": "inspect", "port": "result"},
                 "inputs": [{"from": "reference", "port": "result", "name": "reference"}],
                 "max_turns": 8},
                {"id": "seq-source", "kind": "sequence", "chain": ["source"]},
                {"id": "seq-reference", "kind": "sequence", "chain": ["reference"]}
            ],
            "edges": [
                {"from_step": "source", "from_port": "result", "to_step": "inspect",
                 "to_port": "task", "input_type": "string", "output_type": "string",
                 "on_failure": "abort", "budget_owner": "root"},
                {"from_step": "inspect", "from_port": "result", "to_step": "review",
                 "to_port": "task", "input_type": "string", "output_type": "string",
                 "on_failure": "abort", "budget_owner": "root"},
                {"from_step": "reference", "from_port": "result", "to_step": "review",
                 "to_port": "input:reference", "input_type": "string",
                 "output_type": "string", "on_failure": "abort", "budget_owner": "root"}
            ],
            "budget": {
                "max_delegations": 8, "max_depth": 4, "max_tasks": 8,
                "max_turns_per_run": 64,
                "model_calls": model_calls, "tool_calls": tool_calls
            }
        })
    }

    fn single_source_document(model_calls: u64, tool_calls: u64) -> Value {
        let mut document = Self::mixed_document(model_calls, tool_calls);
        document["id"] = json!("single-source-cap");
        document["agents"] = json!([
            {"node": "source", "definition": "mix-source", "version": "1.0.0",
             "instance_name": "mix-source-inst", "capabilities": []}
        ]);
        document["steps"] = json!([
            {"id": "source", "kind": "task", "agent": "source", "input": "entry", "max_turns": 8},
            {"id": "seq-source", "kind": "sequence", "chain": ["source"]}
        ]);
        document["edges"] = json!([]);
        document
    }

    fn drive(&mut self, instance_id: &str) -> Value {
        self.ok(
            "agent.orchestration.instance.start",
            json!({"instance_id": instance_id}),
        );
        let mut last_advance = Value::Null;
        for _ in 0..200 {
            let view = self.try_op(
                "agent.orchestration.instance.advance",
                json!({"instance_id": instance_id, "max_actions": 2}),
            );
            last_advance = view["data"].clone();
            // A decisive shared-envelope refusal is a legal terminal advance
            // error: the collaboration fails with that root cause. It is not
            // a test failure; inspect the settled state below.
            if view["ok"] != json!(true) {
                break;
            }
            let phase = view["data"]["phase"].as_str().unwrap_or_default();
            if matches!(phase, "succeeded" | "failed" | "cancelled" | "closed") {
                break;
            }
        }
        let mut snapshot = self.ok(
            "agent.orchestration.instance.inspect",
            json!({"instance_id": instance_id}),
        );
        snapshot["last_advance"] = last_advance;
        snapshot
    }

    fn child_reports(&mut self, snapshot: &Value) -> BTreeMap<String, Value> {
        let mut reports = BTreeMap::new();
        for attempt in snapshot["history"].as_array().cloned().unwrap_or_default() {
            let Some(run_id) = attempt["run_id"].as_str() else {
                continue;
            };
            let task_id = attempt["task_id"].as_str().expect("task_id").to_owned();
            let report = self.ok("agent.run.report", json!({"run_id": run_id}));
            reports.insert(task_id, report);
        }
        reports
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if !self.manager.is_closed() {
            self.manager.shutdown();
        }
    }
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

/// Every invocation row is an attempt that actually entered its handler
/// (succeeded, failed, cancelled after dispatch or unknown). Pre-dispatch
/// refusals never produce a row; that absence is asserted separately through
/// the refusal ledger.
fn handler_entered_rows(report: &Value, role: &str) -> usize {
    invocation_rows(report, role).len()
}

fn reservation<'a>(snapshot: &'a Value, id_suffix: &str) -> &'a Value {
    snapshot["ledger"]["reservations"]
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|row| row["id"].as_str().is_some_and(|id| id.ends_with(id_suffix)))
        })
        .unwrap_or_else(|| panic!("reservation {id_suffix} missing: {snapshot}"))
}

fn attempt_row<'a>(snapshot: &'a Value, task_id: &str) -> &'a Value {
    snapshot["history"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["task_id"] == json!(task_id)))
        .unwrap_or_else(|| panic!("history row {task_id} missing: {snapshot}"))
}

fn refusal<'a>(report: &'a Value, dimension: &str) -> &'a Value {
    report["budget_refusal_rows"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["budget"] == json!(dimension)))
        .unwrap_or_else(|| panic!("refusal {dimension} missing: {report}"))
}

fn write_evidence(tag: &str, value: &Value) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".af-b20-fix/evidence");
    std::fs::create_dir_all(&dir).expect("evidence dir");
    std::fs::write(
        dir.join(format!("af-b20-rust-{tag}.json")),
        serde_json::to_string_pretty(value).expect("json"),
    )
    .expect("write evidence");
}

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

fn register_mixed_agents(host: &mut Host, with_retry: bool) {
    host.register_agent(
        "mix-source",
        "mix-source-inst",
        "mix-source",
        "local-json",
        "document={task};path=/received",
        &tool_first_harness("mix-source-harness", "mix-source", "local-json"),
    );
    host.register_agent(
        "mix-inspect",
        "mix-inspect-inst",
        "mix-inspect",
        "local-event-filter",
        "document={task};field=/status;equals=json:\"HOLD\"",
        &loop_harness(
            "mix-inspect-harness",
            "mix-inspect",
            "local-event-filter",
            with_retry,
        ),
    );
    host.register_agent(
        "mix-reference",
        "mix-reference-inst",
        "mix-reference",
        "local-json",
        "document={task};path=/expected",
        &tool_first_harness("mix-reference-harness", "mix-reference", "local-json"),
    );
    host.register_agent(
        "mix-review",
        "mix-review-inst",
        "mix-review",
        "local-forensic-review",
        "review_id=mixed-review;left={task};reference={input:reference:json};reference_pointer=/items/0",
        &tool_first_harness("mix-review-harness", "mix-review", "local-forensic-review"),
    );
}

fn prepare_and_drive(host: &mut Host, instance_id: &str, document: &Value, entry: &str) -> Value {
    let prepared = host.ok(
        "agent.orchestration.instance.prepare",
        json!({
            "instance_id": instance_id,
            "execution_id": format!("{instance_id}-exec"),
            "document": document,
            "entry_input": entry,
        }),
    );
    assert_eq!(prepared["phase"], json!("prepared"), "{prepared}");
    host.drive(instance_id)
}

fn standard_records(tag: &str) -> Vec<Value> {
    vec![
        json!({"sku": tag, "qty": 7, "status": "HOLD"}),
        json!({"sku": format!("{tag}-pass"), "qty": 19, "status": "PASS"}),
    ]
}

// ---------------------------------------------------------------------------
// §6.1 counterexample B: single agent, model cap 1 vs 2
// ---------------------------------------------------------------------------

#[test]
fn single_agent_model_cap_one_settles_one_and_stays_healthy() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, false);
    let entry = entry_input(&standard_records("single"));
    // Cap 1: m1 executes, t1 executes, m2 is refused pre-dispatch.
    let document = Host::single_source_document(1, 24);
    let snapshot = prepare_and_drive(&mut host, "single-cap-1", &document, &entry);
    let reports = host.child_reports(&snapshot);
    let source = reports.get("source").expect("source report");
    let ledger = &snapshot["ledger"];

    assert_eq!(snapshot["phase"], json!("failed"), "{snapshot}");
    assert_eq!(
        attempt_row(&snapshot, "source")["terminal"],
        json!("failed")
    );
    // Authoritative child facts: exactly one executed model call, one tool.
    assert_eq!(handler_entered_rows(source, "agent"), 1, "{source}");
    assert_eq!(handler_entered_rows(source, "tool"), 1, "{source}");
    assert_eq!(source["workflow_outcome"], json!("failed"));
    // The refusal is preserved and identifies the unexecuted node.
    let refused = refusal(source, "model_calls");
    assert_eq!(refused["node_id"], json!("m2"));
    assert_eq!(refused["stage"], json!("pre_dispatch"));
    assert_eq!(refused["limit"], json!(1));
    assert_eq!(refused["observed"], json!(1));
    // Settlement is the actual consumption, not the refused occurrence.
    let row = reservation(&snapshot, ":source:a1:s1");
    assert_eq!(row["phase"], json!("settled"), "{row}");
    assert_eq!(row["model_reserved"], json!(1));
    assert_eq!(row["settled_model"], json!(1), "{snapshot}");
    assert_eq!(row["settled_tool"], json!(1));
    assert_eq!(row["violations"], json!([]));
    assert_eq!(ledger["model_calls_observed"], json!(1), "{snapshot}");
    assert_eq!(ledger["tool_calls_observed"], json!(1));
    assert_eq!(ledger["integrity"], json!("healthy"), "{snapshot}");
    assert_eq!(ledger["integrity_violations"], json!([]));
    assert_eq!(ledger["model_calls_reserved"], json!(0));
    write_evidence(
        "single-cap-1",
        &json!({"snapshot": snapshot, "reports": reports}),
    );
}

#[test]
fn single_agent_model_cap_two_succeeds_at_actual_two() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, false);
    let entry = entry_input(&standard_records("single2"));
    let document = Host::single_source_document(2, 24);
    let snapshot = prepare_and_drive(&mut host, "single-cap-2", &document, &entry);
    let reports = host.child_reports(&snapshot);
    let source = reports.get("source").expect("source report");
    assert_eq!(snapshot["phase"], json!("succeeded"), "{snapshot}");
    assert_eq!(handler_entered_rows(source, "agent"), 2);
    assert_eq!(handler_entered_rows(source, "tool"), 1);
    assert_eq!(source["budget_refusals"], json!(0));
    let row = reservation(&snapshot, ":source:a1:s1");
    assert_eq!(row["settled_model"], json!(2));
    assert_eq!(row["settled_tool"], json!(1));
    assert_eq!(snapshot["ledger"]["model_calls_observed"], json!(2));
    assert_eq!(snapshot["ledger"]["integrity"], json!("healthy"));
    write_evidence(
        "single-cap-2",
        &json!({"snapshot": snapshot, "reports": reports}),
    );
}

// ---------------------------------------------------------------------------
// §6.1 counterexample A: full mixed collaboration, model cap 9
// ---------------------------------------------------------------------------

#[test]
fn mixed_model_cap_nine_settles_actual_nine() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, false);
    let entry = entry_input(&standard_records("model9"));
    let document = Host::mixed_document(9, 24);
    let snapshot = prepare_and_drive(&mut host, "mixed-model-9", &document, &entry);
    let reports = host.child_reports(&snapshot);
    let review = reports.get("review").expect("review report");
    let ledger = &snapshot["ledger"];

    assert_eq!(snapshot["phase"], json!("failed"), "{snapshot}");
    assert_eq!(snapshot["ledger"]["model_calls_cap"], json!(9));
    // Per-child authoritative facts: source 2, reference 2, inspect 4, review 1.
    for (task, model) in [
        ("source", 2),
        ("reference", 2),
        ("inspect", 4),
        ("review", 1),
    ] {
        let report = reports.get(task).expect("child report");
        assert_eq!(
            handler_entered_rows(report, "agent"),
            model,
            "{task}: {report}"
        );
    }
    // Review's m2 never entered a handler; its pre-dispatch refusal remains.
    let refused = refusal(review, "model_calls");
    assert_eq!(refused["node_id"], json!("m2"));
    assert_eq!(refused["limit"], json!(1));
    assert_eq!(refused["observed"], json!(1));
    assert_eq!(refused["stage"], json!("pre_dispatch"));
    assert_eq!(
        attempt_row(&snapshot, "review")["terminal"],
        json!("failed")
    );
    // Review reserved the reduced remaining slice (1) and settles the real 1.
    let row = reservation(&snapshot, ":review:a1:s4");
    assert_eq!(row["model_reserved"], json!(1));
    assert_eq!(row["settled_model"], json!(1), "{snapshot}");
    assert_eq!(row["settled_tool"], json!(1));
    assert_eq!(row["violations"], json!([]));
    // Parent actual is the sum of real handler entries (9), not 10.
    assert_eq!(ledger["model_calls_observed"], json!(9), "{snapshot}");
    assert_eq!(ledger["tool_calls_observed"], json!(9));
    assert_eq!(ledger["integrity"], json!("healthy"), "{snapshot}");
    assert_eq!(ledger["integrity_violations"], json!([]));
    assert_eq!(ledger["model_calls_reserved"], json!(0));
    for suffix in [":source:a1:s1", ":reference:a1:s2", ":inspect:a1:s3"] {
        let row = reservation(&snapshot, suffix);
        assert_eq!(row["phase"], json!("settled"), "{suffix}: {row}");
        assert_eq!(row["violations"], json!([]));
    }
    write_evidence(
        "mixed-model-9",
        &json!({"snapshot": snapshot, "reports": reports}),
    );
}

// ---------------------------------------------------------------------------
// §6.1 counterexample C: full mixed collaboration, tool cap 5
// ---------------------------------------------------------------------------

#[test]
fn mixed_tool_cap_five_settles_actual_five() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, false);
    let entry = entry_input(&standard_records("tool5"));
    let document = Host::mixed_document(24, 5);
    let snapshot = prepare_and_drive(&mut host, "mixed-tool-5", &document, &entry);
    let reports = host.child_reports(&snapshot);
    let inspect = reports.get("inspect").expect("inspect report");
    let ledger = &snapshot["ledger"];

    assert_eq!(snapshot["phase"], json!("failed"), "{snapshot}");
    assert!(
        !reports.contains_key("review"),
        "review must not start from a failed inspect: {reports:?}"
    );
    // Executed tool-class calls: source 1 + reference 1 + inspect 3 = 5.
    assert_eq!(handler_entered_rows(inspect, "tool"), 3, "{inspect}");
    let refused = refusal(inspect, "tool_calls");
    assert_eq!(refused["node_id"], json!("skip"));
    assert_eq!(refused["limit"], json!(3));
    assert_eq!(refused["observed"], json!(3));
    assert_eq!(refused["stage"], json!("pre_dispatch"));
    assert_eq!(
        attempt_row(&snapshot, "inspect")["terminal"],
        json!("failed")
    );
    let row = reservation(&snapshot, ":inspect:a1:s3");
    assert_eq!(row["tool_reserved"], json!(3));
    assert_eq!(row["settled_tool"], json!(3), "{snapshot}");
    assert_eq!(row["violations"], json!([]));
    assert_eq!(ledger["tool_calls_observed"], json!(5), "{snapshot}");
    assert_eq!(ledger["model_calls_observed"], json!(6));
    assert_eq!(ledger["integrity"], json!("healthy"), "{snapshot}");
    assert_eq!(ledger["integrity_violations"], json!([]));
    assert_eq!(ledger["tool_calls_reserved"], json!(0));
    write_evidence(
        "mixed-tool-5",
        &json!({"snapshot": snapshot, "reports": reports}),
    );
}

// ---------------------------------------------------------------------------
// §6.2 normal and boundary budgets
// ---------------------------------------------------------------------------

#[test]
fn mixed_normal_batch_consumes_ten_model_and_nine_tool() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, false);
    let entry = entry_input(&standard_records("normal"));
    let document = Host::mixed_document(24, 24);
    let snapshot = prepare_and_drive(&mut host, "mixed-normal", &document, &entry);
    let reports = host.child_reports(&snapshot);
    assert_eq!(snapshot["phase"], json!("succeeded"), "{snapshot}");
    for task in ["source", "reference", "inspect", "review"] {
        let report = reports.get(task).expect("child report");
        assert_eq!(
            report["workflow_outcome"],
            json!("succeeded"),
            "{task}: {report}"
        );
        assert_eq!(report["budget_refusals"], json!(0), "{task}");
    }
    // Every model node really produced a Final from the current observation.
    let review = reports.get("review").expect("review report");
    let review_model_rows = invocation_rows(review, "agent");
    assert_eq!(review_model_rows.len(), 2);
    let final_row = review_model_rows
        .iter()
        .find(|row| row["node_id"] == json!("m2"))
        .expect("m2 final");
    let final_output = final_row["handler_output"].as_str().expect("m2 output");
    assert!(
        final_output.starts_with("action=final&answer="),
        "m2 must be a real model final, not a tool echo: {final_output}"
    );
    assert_eq!(
        snapshot["ledger"]["model_calls_observed"],
        json!(10),
        "{snapshot}"
    );
    assert_eq!(snapshot["ledger"]["tool_calls_observed"], json!(9));
    assert_eq!(snapshot["ledger"]["integrity"], json!("healthy"));
    for suffix in [
        ":source:a1:s1",
        ":reference:a1:s2",
        ":inspect:a1:s3",
        ":review:a1:s4",
    ] {
        let row = reservation(&snapshot, suffix);
        assert_eq!(row["phase"], json!("settled"), "{suffix}: {row}");
        assert_eq!(row["violations"], json!([]));
    }
    assert_eq!(snapshot["ledger"]["model_calls_reserved"], json!(0));
    assert_eq!(snapshot["ledger"]["tool_calls_reserved"], json!(0));
    write_evidence(
        "mixed-normal",
        &json!({"snapshot": snapshot, "reports": reports}),
    );
}

#[test]
fn parent_zero_model_budget_refuses_before_any_child_run() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, false);
    let document = Host::single_source_document(0, 24);
    let prepared = host.try_op(
        "agent.orchestration.instance.prepare",
        json!({
            "instance_id": "mixed-zero",
            "execution_id": "mixed-zero-exec",
            "document": document,
            "entry_input": entry_input(&standard_records("zero")),
        }),
    );
    assert_eq!(prepared["ok"], json!(true), "{prepared}");
    assert_eq!(prepared["data"]["phase"], json!("prepared"));
    host.ok(
        "agent.orchestration.instance.start",
        json!({"instance_id": "mixed-zero"}),
    );
    // The zero shared allowance is refused at the first admission; no child
    // Run is prepared, no handler is invoked and no consumption is recorded.
    let advance = host.try_op(
        "agent.orchestration.instance.advance",
        json!({"instance_id": "mixed-zero", "max_actions": 2}),
    );
    assert_eq!(advance["ok"], json!(false), "{advance}");
    assert_eq!(
        advance["error"]["code"],
        json!("orchestration_budget_exhausted"),
        "{advance}"
    );
    let snapshot = host.ok(
        "agent.orchestration.instance.inspect",
        json!({"instance_id": "mixed-zero"}),
    );
    assert_eq!(snapshot["phase"], json!("failed"), "{snapshot}");
    assert_eq!(snapshot["history"], json!([]), "{snapshot}");
    assert_eq!(snapshot["ledger"]["admission_attempts"], json!(1));
    assert_eq!(snapshot["ledger"]["admission_refusals"], json!(1));
    assert_eq!(snapshot["ledger"]["delegations_used"], json!(0));
    assert_eq!(snapshot["ledger"]["tasks_started"], json!(0));
    assert_eq!(snapshot["ledger"]["model_calls_observed"], json!(0));
    assert_eq!(snapshot["ledger"]["tool_calls_observed"], json!(0));
    assert_eq!(snapshot["ledger"]["reservations"], json!([]));
    assert_eq!(snapshot["ledger"]["integrity"], json!("healthy"));
    write_evidence(
        "parent-zero",
        &json!({"prepared": prepared, "advance": advance, "snapshot": snapshot}),
    );
}

#[test]
fn mixed_tool_cap_eight_exhausts_exactly_and_refuses_review_before_prepare() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, false);
    let entry = entry_input(&standard_records("tool8"));
    let document = Host::mixed_document(24, 8);
    let snapshot = prepare_and_drive(&mut host, "mixed-tool-8", &document, &entry);
    let reports = host.child_reports(&snapshot);
    assert_eq!(snapshot["phase"], json!("failed"), "{snapshot}");
    // source 1 + reference 1 + inspect 6 = 8 exactly; review is refused
    // before its run is prepared.
    assert!(!reports.contains_key("review"), "{reports:?}");
    assert_eq!(
        snapshot["ledger"]["tool_calls_observed"],
        json!(8),
        "{snapshot}"
    );
    assert_eq!(snapshot["ledger"]["integrity"], json!("healthy"));
    assert_eq!(snapshot["ledger"]["admission_refusals"], json!(1));
    assert_eq!(snapshot["ledger"]["tasks_started"], json!(3));
    assert_eq!(snapshot["ledger"]["tool_calls_remaining"], json!(0));
    write_evidence(
        "mixed-tool-8",
        &json!({"snapshot": snapshot, "reports": reports}),
    );
}

#[test]
fn mixed_model_cap_ten_reduced_reservation_still_succeeds() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, false);
    let entry = entry_input(&standard_records("model10"));
    // Review's own harness wants 4 model calls; only 2 remain. The reduced
    // reservation (2) still covers the real consumption (2), so the whole
    // collaboration must succeed without an integrity claim.
    let document = Host::mixed_document(10, 24);
    let snapshot = prepare_and_drive(&mut host, "mixed-model-10", &document, &entry);
    let reports = host.child_reports(&snapshot);
    assert_eq!(snapshot["phase"], json!("succeeded"), "{snapshot}");
    let row = reservation(&snapshot, ":review:a1:s4");
    assert_eq!(row["model_reserved"], json!(2), "{snapshot}");
    assert_eq!(row["settled_model"], json!(2));
    assert_eq!(row["violations"], json!([]));
    assert_eq!(snapshot["ledger"]["model_calls_observed"], json!(10));
    assert_eq!(snapshot["ledger"]["integrity"], json!("healthy"));
    write_evidence(
        "mixed-model-10",
        &json!({"snapshot": snapshot, "reports": reports}),
    );
}

// ---------------------------------------------------------------------------
// §6.3 failure / retry metering
// ---------------------------------------------------------------------------

#[test]
fn retry_failure_consumes_real_attempts_and_skips_unexecuted_nodes() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, true);
    let records = vec![
        json!({"sku": "retry-bad", "qty": 7, "status": "HOLD"}),
        json!({"sku": "unknown"}),
    ];
    let document = Host::mixed_document(24, 24);
    let entry = entry_input(&records);
    let snapshot = prepare_and_drive(&mut host, "mixed-retry-failure", &document, &entry);
    let reports = host.child_reports(&snapshot);
    let inspect = reports.get("inspect").expect("inspect report");
    assert_eq!(snapshot["phase"], json!("failed"), "{snapshot}");
    // Two real attempts of the wrapped chain: both t1 attempts really ran and
    // failed, so both consume their dimension.
    let tool_rows = invocation_rows(inspect, "tool");
    let t1_rows: Vec<&&Value> = tool_rows
        .iter()
        .filter(|row| row["node_id"] == json!("t1"))
        .collect();
    assert_eq!(t1_rows.len(), 2, "{inspect}");
    assert!(t1_rows.iter().all(|row| row["outcome"] == json!("failed")));
    assert_eq!(handler_entered_rows(inspect, "agent"), 2);
    assert_eq!(handler_entered_rows(inspect, "tool"), 3);
    // The retry never duplicated the upstream agents, and review never ran.
    assert!(!reports.contains_key("review"), "{reports:?}");
    assert_eq!(
        reports.get("source").expect("source")["workflow_outcome"],
        json!("succeeded")
    );
    assert_eq!(
        reports.get("reference").expect("reference")["workflow_outcome"],
        json!("succeeded")
    );
    let row = reservation(&snapshot, ":inspect:a1:s3");
    assert_eq!(row["settled_model"], json!(2), "{snapshot}");
    assert_eq!(row["settled_tool"], json!(3));
    assert_eq!(row["violations"], json!([]));
    // Parent totals equal the real child facts: 2+2+2 model, 1+1+3 tool.
    assert_eq!(
        snapshot["ledger"]["model_calls_observed"],
        json!(6),
        "{snapshot}"
    );
    assert_eq!(snapshot["ledger"]["tool_calls_observed"], json!(5));
    assert_eq!(snapshot["ledger"]["integrity"], json!("healthy"));
    assert_eq!(snapshot["ledger"]["model_calls_reserved"], json!(0));
    assert_eq!(snapshot["ledger"]["tool_calls_reserved"], json!(0));
    write_evidence(
        "retry-failure",
        &json!({"snapshot": snapshot, "reports": reports}),
    );
}

// ---------------------------------------------------------------------------
// §6.4 dimension independence
// ---------------------------------------------------------------------------

#[test]
fn dimension_refusals_do_not_charge_the_other_dimension() {
    let mut host = Host::load();
    host.setup();
    register_mixed_agents(&mut host, false);
    // A model refusal must not add tool consumption.
    let document = Host::single_source_document(1, 24);
    let entry = entry_input(&standard_records("dim-model"));
    let snapshot = prepare_and_drive(&mut host, "dim-model-1", &document, &entry);
    assert_eq!(snapshot["ledger"]["model_calls_observed"], json!(1));
    assert_eq!(snapshot["ledger"]["tool_calls_observed"], json!(1));
    assert_eq!(snapshot["ledger"]["integrity"], json!("healthy"));
    // A tool refusal must not add model consumption. The mixed tool cap 5
    // run refuses inspect's `skip` before dispatch; the real model usage is
    // still source 2 + reference 2 + inspect 2 = 6.
    let document = Host::mixed_document(24, 5);
    let entry = entry_input(&standard_records("dim-tool"));
    let snapshot = prepare_and_drive(&mut host, "dim-tool-0", &document, &entry);
    let reports = host.child_reports(&snapshot);
    let inspect = reports.get("inspect").expect("inspect report");
    assert_eq!(snapshot["phase"], json!("failed"), "{snapshot}");
    assert_eq!(handler_entered_rows(inspect, "agent"), 2, "{inspect}");
    assert_eq!(handler_entered_rows(inspect, "tool"), 3, "{inspect}");
    let refused = refusal(inspect, "tool_calls");
    assert_eq!(refused["node_id"], json!("skip"));
    assert_eq!(refused["stage"], json!("pre_dispatch"));
    assert_eq!(snapshot["ledger"]["model_calls_observed"], json!(6));
    assert_eq!(snapshot["ledger"]["tool_calls_observed"], json!(5));
    assert_eq!(snapshot["ledger"]["integrity"], json!("healthy"));
    write_evidence(
        "dimension-independence",
        &json!({"snapshot": snapshot, "reports": reports}),
    );
}

// ---------------------------------------------------------------------------
// §6.5 true integrity violations remain detected
// ---------------------------------------------------------------------------

#[test]
fn true_over_consumption_still_latches_integrity_violation() {
    use af_composition::OrchestrationBudget;
    // A real handler overrun (2 executed calls against a 1-unit slice) must
    // keep the violation and the non-truncated actual count.
    let mut ledger = af_composition::BudgetLedger::new(OrchestrationBudget {
        max_delegations: 4,
        max_depth: 4,
        max_tasks: 4,
        max_turns_per_run: 8,
        model_calls: 8,
        tool_calls: 8,
    });
    ledger
        .reserve_allowance("inst:t:a1:s1", Some(1), Some(4))
        .expect("reserve");
    ledger
        .bind_reservation("inst:t:a1:s1", "run-1")
        .expect("bind");
    let error = ledger
        .settle_reservation("inst:t:a1:s1", "run-1", 2, 1)
        .expect_err("real over-consumption must be rejected");
    assert_eq!(error.code(), "orchestration_budget_integrity_violation");
    let view = ledger.view();
    assert_eq!(view.integrity.as_str(), "violated");
    assert_eq!(view.integrity_violations.len(), 1);
    assert_eq!(view.integrity_violations[0].actual, 2);
    assert_eq!(view.integrity_violations[0].reserved, 1);
    assert_eq!(view.model_calls_observed, 2);
    let row = &view.reservations[0];
    assert_eq!(row.settled_model, Some(2));
    assert_eq!(row.violations, vec!["model".to_owned()]);
    // Idempotent replay of identical facts is accepted; a conflicting
    // re-settlement is rejected and keeps the original counts.
    let replay = ledger
        .settle_reservation("inst:t:a1:s1", "run-1", 2, 1)
        .expect("identical replay");
    assert_eq!(replay, (2, 1));
    let conflict = ledger
        .settle_reservation("inst:t:a1:s1", "run-1", 1, 1)
        .expect_err("conflicting facts rejected");
    assert_eq!(conflict.code(), "orchestration_settlement_conflict");
    // Cross-run settlement is rejected by the bound identity.
    let mut ledger = af_composition::BudgetLedger::new(OrchestrationBudget {
        max_delegations: 4,
        max_depth: 4,
        max_tasks: 4,
        max_turns_per_run: 8,
        model_calls: 8,
        tool_calls: 8,
    });
    ledger
        .reserve_allowance("inst:t:a1:s1", Some(1), Some(1))
        .expect("reserve");
    ledger
        .bind_reservation("inst:t:a1:s1", "run-1")
        .expect("bind");
    let error = ledger
        .settle_reservation("inst:t:a1:s1", "run-2", 1, 1)
        .expect_err("cross-run settlement rejected");
    assert_eq!(error.code(), "orchestration_reservation_cross_run");
}

// ---------------------------------------------------------------------------
// §6.3 control: a real model attempt that fails still consumes its dimension
// ---------------------------------------------------------------------------

#[test]
fn executed_model_failure_consumes_the_reserved_unit() {
    use af_composition::{
        AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, HarnessConfig,
        OrchestrationDocument, OrchestrationInstance, ReactiveModelAdapter, WorkflowDocument,
        harness_template::react,
    };
    use std::sync::Arc;

    let mut registry = af_composition::example_adapter_registry().expect("registry");
    // The builtin reactive model faults before choosing a tool when its
    // default tool is outside its own allowlist. The attempt still starts and
    // the model call really executes, so the failed attempt consumes the
    // dimension — unlike a pre-dispatch refusal.
    registry
        .register_model(Arc::new(
            ReactiveModelAdapter::with_allowlist(
                "b20-fault-model",
                "1.0.0",
                "search",
                vec!["never-admitted".to_owned()],
            )
            .expect("adapter"),
        ))
        .expect("register model");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    let assembly = react(&HarnessConfig::bounded("b20-fault-harness", 1)).expect("harness");
    let workflow = WorkflowDocument::parse(&assembly.to_workflow_json()).expect("workflow");
    let definition = AgentDefinition::new(
        "b20-fault-agent",
        "1.0.0",
        workflow,
        "task",
        "answer",
        vec![AgentAdapterBinding {
            component: "h-model".to_owned(),
            adapter_id: "b20-fault-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["local-deterministic".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    runtime
        .instantiate("b20-fault-agent", "1.0.0", "b20-fault-inst")
        .expect("instantiate");
    let document = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "b20-fault-doc",
        "version": "1.0.0",
        "entry_task": "fault task",
        "agents": [
            {"node": "worker", "definition": "b20-fault-agent", "version": "1.0.0",
             "instance_name": "b20-fault-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "worker", "kind": "task", "agent": "worker", "input": "entry", "max_turns": 8},
            {"id": "seq", "kind": "sequence", "chain": ["worker"]}
        ],
        "edges": [],
        "budget": {"max_delegations": 2, "max_depth": 2, "max_tasks": 2,
                   "max_turns_per_run": 8, "model_calls": 1, "tool_calls": 8}
    });
    let document = OrchestrationDocument::parse(&document.to_string()).expect("orchestration");
    let binding = document.bind(&runtime).expect("binding");
    let mut instance = OrchestrationInstance::prepare(
        &runtime,
        document,
        binding,
        "b20-fault-exec",
        "b20-fault-instance",
    )
    .expect("prepare");
    instance.start().expect("start");
    for _ in 0..20 {
        if instance.phase().is_terminal() {
            break;
        }
        if instance.advance(&mut runtime, 2).is_err() {
            break;
        }
    }
    let snapshot = instance.inspect();
    assert_eq!(snapshot["phase"], json!("failed"), "{snapshot}");
    let history = snapshot["history"].as_array().expect("history");
    assert_eq!(history.len(), 1, "{snapshot}");
    assert_eq!(history[0]["terminal"], json!("failed"));
    // The failed attempt really ran, so it is consumed exactly once.
    assert_eq!(history[0]["model_used"], json!(1), "{snapshot}");
    let row = &snapshot["ledger"]["reservations"][0];
    assert_eq!(row["model_reserved"], json!(1), "{snapshot}");
    assert_eq!(row["settled_model"], json!(1));
    assert_eq!(row["violations"], json!([]));
    assert_eq!(snapshot["ledger"]["model_calls_observed"], json!(1));
    assert_eq!(snapshot["ledger"]["integrity"], json!("healthy"));
    write_evidence("executed-model-failure", &snapshot);
}
