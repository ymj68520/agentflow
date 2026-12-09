//! Round 11 §7 incremental observation and unified snapshots.
//!
//! Covers the derived instance event log: monotonic sequence and event kinds,
//! bounded cursor pagination, idempotent repeat reads, explicit cursor expiry,
//! read-only semantics (observation never starts work), the rule that derived
//! rows are not formal journal events, and the live snapshot of active child
//! runs with actual in-flight consumption and remaining reservation slices.

use af_composition::harness_template::{HarnessConfig, react};
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CollaborationPhase, CompileWorld,
    OrchestrationBinding, OrchestrationDocument, OrchestrationInstance, WorkflowDocument,
};
use serde_json::{Value, json};

fn react_workflow(name: &str) -> WorkflowDocument {
    let assembly = react(&HarnessConfig::bounded(name, 2)).expect("harness");
    WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
}

fn healthy_bindings() -> Vec<AgentAdapterBinding> {
    vec![
        AgentAdapterBinding {
            component: "h-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        },
        AgentAdapterBinding {
            component: "h-tool".to_owned(),
            adapter_id: "search".to_owned(),
            role: "tool".to_owned(),
        },
    ]
}

fn healthy_runtime() -> AgentRuntime {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::example_adapter_registry().expect("registry"),
    );
    for id in ["writer", "researcher"] {
        let definition = AgentDefinition::new(
            id,
            "1.0.0",
            react_workflow(&format!("obs-{id}")),
            "task",
            "answer",
            healthy_bindings(),
            vec![id.to_owned()],
        )
        .expect("definition");
        runtime.register_definition(definition).expect("register");
        runtime
            .instantiate(id, "1.0.0", &format!("{id}-inst"))
            .expect("instantiate");
    }
    runtime
}

fn sequence_doc() -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "obs-seq",
        "version": "1.0.0",
        "entry_task": "research tides",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []},
            {"node": "researcher", "definition": "researcher", "version": "1.0.0",
             "instance_name": "researcher-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "t1", "kind": "task", "agent": "writer", "input": "research tides",
             "max_turns": 8},
            {"id": "t2", "kind": "task", "agent": "researcher",
             "input": {"from": "t1", "port": "result"}, "max_turns": 8},
            {"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}
        ],
        "edges": [
            {"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
             "output_type": "string", "input_type": "string",
             "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    })
}

fn fan_doc(children: usize) -> Value {
    let mut steps = Vec::new();
    let mut assignments = Vec::new();
    for ordinal in 0..children {
        let task = format!("t{ordinal}");
        steps.push(json!({
            "id": task,
            "kind": "task",
            "agent": "writer",
            "input": format!("task {ordinal}"),
            "max_turns": 8
        }));
        assignments.push(json!({"target": task, "task": format!("task {ordinal}")}));
    }
    steps.push(json!({
        "id": "fan1",
        "kind": "fan_out",
        "assignments": assignments
    }));
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "obs-fan",
        "version": "1.0.0",
        "entry_task": "entry",
        "agents": [
            {"node": "writer", "definition": "writer", "version": "1.0.0",
             "instance_name": "writer-inst", "capabilities": []}
        ],
        "steps": steps,
        "edges": [],
        "budget": {"max_delegations": 128, "max_depth": 4, "max_tasks": 128,
                   "max_turns_per_run": 8, "model_calls": 512, "tool_calls": 512}
    })
}

fn prepared(
    runtime: &AgentRuntime,
    doc: &Value,
    execution: &str,
    instance: &str,
) -> OrchestrationInstance {
    let document = OrchestrationDocument::parse(&doc.to_string()).expect("document");
    let binding: OrchestrationBinding = document.bind(runtime).expect("binding");
    OrchestrationInstance::prepare(runtime, document, binding, execution, instance)
        .expect("prepare")
}

// ---------------------------------------------------------------------------
// §7: event kinds, monotonic sequence and derived-not-journal markers
// ---------------------------------------------------------------------------

#[test]
fn event_log_records_lifecycle_with_monotonic_derived_rows() {
    let mut runtime = healthy_runtime();
    let mut instance = prepared(&runtime, &sequence_doc(), "exec-e", "inst-e");
    instance.start().expect("start");
    let mut guard = 0;
    while !instance.phase().is_terminal() {
        instance.advance(&mut runtime, 2).expect("advance");
        guard += 1;
        assert!(guard < 100);
    }
    assert_eq!(instance.phase(), CollaborationPhase::Succeeded);
    instance.close(&mut runtime).expect("close");

    let page = instance.observe_since(0, 128).expect("full page");
    let kinds: Vec<&str> = page.events.iter().map(|event| event.kind).collect();
    assert_eq!(kinds.first().copied(), Some("prepared"));
    assert!(kinds.contains(&"started"));
    assert!(kinds.contains(&"child_submitted"));
    assert!(kinds.contains(&"child_settled"));
    assert!(kinds.contains(&"advance"));
    assert_eq!(kinds.last().copied(), Some("closed"));

    // Strictly monotonic 1-based sequence.
    for pair in page.events.windows(2) {
        assert!(pair[1].seq > pair[0].seq, "sequence must be monotonic");
    }
    assert_eq!(page.events.first().expect("row").seq, 1);

    // Every derived row is explicitly marked as non-journal evidence.
    let json = page.to_json();
    assert_eq!(json["derived"].as_bool(), Some(true));
    assert_eq!(json["journal_event"].as_bool(), Some(false));
    for event in json["events"].as_array().expect("rows") {
        assert_eq!(event["derived"].as_bool(), Some(true));
        assert_eq!(event["journal_event"].as_bool(), Some(false));
        assert!(event["seq"].as_u64().is_some());
    }
}

// ---------------------------------------------------------------------------
// §7: bounded cursor pagination, idempotent reads and expiry
// ---------------------------------------------------------------------------

#[test]
fn cursor_pagination_is_bounded_and_repeat_reads_are_identical() {
    let mut runtime = healthy_runtime();
    let mut instance = prepared(&runtime, &sequence_doc(), "exec-p", "inst-p");
    instance.start().expect("start");
    let mut guard = 0;
    while !instance.phase().is_terminal() {
        instance
            .advance(&mut runtime, 1)
            .expect("single-action advance");
        guard += 1;
        assert!(guard < 100);
    }
    let (_, latest) = instance.event_cursors();
    assert!(
        latest >= 6,
        "a real collaboration emits several events: {latest}"
    );

    // Page through with a tiny limit and stitch the rows back together.
    let mut cursor = 0u64;
    let mut seqs = Vec::new();
    let mut pages = 0;
    loop {
        let page = instance.observe_since(cursor, 2).expect("page");
        assert!(page.events.len() <= 2);
        if page.events.is_empty() {
            assert_eq!(page.next_cursor, cursor);
            break;
        }
        seqs.extend(page.events.iter().map(|event| event.seq));
        cursor = page.next_cursor;
        pages += 1;
        assert!(pages < 100);
    }
    assert_eq!(seqs.len() as u64, latest);
    assert_eq!(seqs, (1..=latest).collect::<Vec<u64>>());

    // A repeated read at the same cursor returns byte-identical evidence.
    let first = instance.observe_since(0, 4).expect("first").to_json();
    let second = instance.observe_since(0, 4).expect("second").to_json();
    assert_eq!(first, second);

    // A cursor ahead of the latest event is an idle poll, not an error.
    let ahead = instance
        .observe_since(latest + 10, 8)
        .expect("ahead cursor idles");
    assert!(ahead.events.is_empty());
    assert_eq!(ahead.next_cursor, latest + 10);
}

#[test]
fn expired_cursor_is_rejected_with_an_explicit_resnapshot_signal() {
    let mut runtime = healthy_runtime();
    // 55 fan children emit well over the 128-row retention window together
    // with the per-advance events, so the oldest sequences age out.
    let mut instance = prepared(&runtime, &fan_doc(55), "exec-x", "inst-x");
    instance.start().expect("start");
    let mut guard = 0;
    while !instance.phase().is_terminal() {
        instance.advance(&mut runtime, 4).expect("advance");
        guard += 1;
        assert!(guard < 200);
    }
    assert_eq!(instance.phase(), CollaborationPhase::Succeeded);
    let (oldest, latest) = instance.event_cursors();
    assert!(
        oldest > 1,
        "retention must have trimmed the oldest rows: {oldest}"
    );
    assert!(latest > oldest);

    let error = instance
        .observe_since(1, 8)
        .expect_err("a cursor before the retained window expires");
    assert_eq!(error.code(), "orchestration_cursor_expired");

    // Reading from the oldest retained cursor still works.
    let page = instance
        .observe_since(oldest - 1, 8)
        .expect("valid window read");
    assert!(!page.events.is_empty());
    assert_eq!(page.oldest_cursor, oldest);
    assert_eq!(page.latest_cursor, latest);
}

// ---------------------------------------------------------------------------
// §7: observation is strictly read-only
// ---------------------------------------------------------------------------

#[test]
fn observation_never_starts_a_run_or_changes_business_state() {
    let mut runtime = healthy_runtime();
    let mut instance = prepared(&runtime, &sequence_doc(), "exec-ro", "inst-ro");
    instance.start().expect("start");
    instance.advance(&mut runtime, 1).expect("one action");
    let runs_before = runtime.repository().len();

    for _ in 0..5 {
        let _ = instance.observe_since(0, 16).expect("observe");
        let _ = instance.live_snapshot(&runtime);
        let _ = instance.inspect();
    }
    assert_eq!(
        runtime.repository().len(),
        runs_before,
        "read-only observation cannot start runs"
    );
    let phase = instance.phase();
    let _ = instance.observe_since(0, 16).expect("another observe");
    assert_eq!(instance.phase(), phase, "observation cannot change phase");
}

// ---------------------------------------------------------------------------
// §7: live snapshot exposes active runs with live consumption and remaining
// reservation slices, not only terminal cumulative counts.
// ---------------------------------------------------------------------------

#[test]
fn live_snapshot_shows_active_child_consumption_and_remaining_slice() {
    let mut runtime = healthy_runtime();
    let mut instance = prepared(&runtime, &fan_doc(4), "exec-live", "inst-live");
    instance.start().expect("start");
    instance
        .advance(&mut runtime, 1)
        .expect("one child submitted");
    let snapshot = instance.live_snapshot(&runtime);
    let active = snapshot["active_children"].as_array().expect("active rows");
    assert!(!active.is_empty());
    let row = &active[0];
    assert!(row["run_id"].is_string());
    assert!(row["reservation_id"].is_string());
    assert!(row["lifecycle"].is_string());
    assert!(row["model_reserved"].as_u64().is_some());
    assert!(row["tool_reserved"].as_u64().is_some());
    assert!(row["model_used_live"].as_u64().is_some());
    assert!(row["tool_used_live"].as_u64().is_some());
    // Remaining slices are computed from live facts against the reservation.
    assert_eq!(
        row["model_remaining"].as_u64(),
        Some(
            row["model_reserved"]
                .as_u64()
                .unwrap()
                .saturating_sub(row["model_used_live"].as_u64().unwrap())
        )
    );
    assert_eq!(
        row["tool_remaining"].as_u64(),
        Some(
            row["tool_reserved"]
                .as_u64()
                .unwrap()
                .saturating_sub(row["tool_used_live"].as_u64().unwrap())
        )
    );
    // Snapshot carries cleanup state and observation cursors alongside the
    // pure inspection fields.
    assert!(snapshot["cleanup_state"].is_string());
    assert!(snapshot["event_cursors"]["latest"].as_u64().is_some());
}
