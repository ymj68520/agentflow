//! Representative user workflows A–F from the session objective.
//!
//! Every workflow goes through composition validation → lowering →
//! `compile_static` → sealed admission → the existing durability/reducer path,
//! managed by the in-process [`RunRepository`]. Assertions cover terminal
//! status, harness budgets, bounded-loop isolation, parallel control join
//! without a fabricated value join, fail-closed decisions, read-only evidence
//! export, and multi-run isolation (F).

use std::collections::BTreeMap;
use std::path::PathBuf;

use af_composition::{RunRepository, WorkflowDocument, observe_budget};

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("workflow file");
    WorkflowDocument::parse(&text).expect("parse")
}

fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

fn repo() -> RunRepository {
    RunRepository::new(af_composition::CompileWorld::load().expect("world"))
}

fn export_evidence(letter: &str, name: &str, json: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/user-workflow/harness-cases");
    std::fs::create_dir_all(&dir).expect("create evidence dir");
    let path = dir.join(format!("{letter}-{name}.run-record.json"));
    std::fs::write(&path, json).expect("write evidence");
    // Re-read and confirm the export is stable, parseable evidence.
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("reread")).expect("json");
    assert_eq!(value["cross_process_restore"], false);
    assert_eq!(value["release"], "RELEASE_BLOCKED");
}

fn export_interactive(letter: &str, name: &str, json: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/interactive-runtime/cases");
    std::fs::create_dir_all(&dir).expect("create interactive evidence dir");
    let path = dir.join(format!("{letter}-{name}.json"));
    std::fs::write(&path, json).expect("write interactive evidence");
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("reread")).expect("json");
    assert_eq!(value["cross_process_restore"], false);
}

fn observe<'a>(
    repo: &'a RunRepository,
    run_id: &str,
) -> (af_composition::HarnessBudget, &'a af_composition::RunReport) {
    let report = repo.report(run_id).expect("report");
    let instances = repo.instances(run_id).expect("instances");
    let attempts = repo.attempts(run_id).expect("attempts");
    let snapshot = repo.admission_snapshot(run_id).expect("snapshot");
    let budget = observe_budget(snapshot.max_task_attempts, report, &instances);
    assert!(budget.violations(&instances, &attempts).is_empty());
    (budget, report)
}

#[test]
fn workflow_a_research_tool_writer_collaboration() {
    let document = load("research-tool-writer");
    let mut repo = repo();
    let handle = repo
        .run_document(
            &document,
            &inputs(&[("topic", "tide"), ("brief", "note")]),
            Some("wf-a"),
        )
        .expect("run");
    assert_eq!(
        repo.terminal_of(&handle.run_id).expect("terminal"),
        Some("succeeded".to_owned())
    );
    let (budget, report) = observe(&repo, &handle.run_id);
    assert_eq!(budget.model_calls, 2);
    assert_eq!(budget.tool_calls, 1);
    assert!(report.recovery_matches);
    let replay = repo
        .replay_recorded(&handle.run_id)
        .expect("recorded replay");
    assert!(replay.matches && replay.handler_calls == 0);
    export_evidence(
        "a",
        "research-tool-writer",
        &repo.export_run_record("wf-a").expect("export"),
    );
}

#[test]
fn workflow_b_bounded_agent_loop_with_decision_and_structured_parse() {
    let document = load("agent-loop-bounded");
    let mut repo = repo();
    let handle = repo
        .run_document(&document, &BTreeMap::new(), Some("wf-b"))
        .expect("run");
    let (budget, report) = observe(&repo, &handle.run_id);
    assert_eq!(budget.loop_iterations, 2);
    assert_eq!(budget.model_calls, 4);
    assert_eq!(budget.tool_calls, 6);
    assert_eq!(budget.stop, "succeeded");
    // One reducer decision per bounded iteration.
    let decisions = report
        .journal_events
        .iter()
        .filter(|event| *event == "SelectCaseChosen")
        .count();
    assert_eq!(decisions, 2);
    // The alternative decision route uses the stop branch and skips the act
    // tools, so the total call count drops even though both paths use models.
    let default_calls = report.invocations.len();
    let stop = repo
        .run_document(&document, &inputs(&[("route", "2")]), Some("wf-b-stop"))
        .expect("stop run");
    let stop_report = repo.report(&stop.run_id).expect("stop report");
    assert!(stop_report.invocations.len() < default_calls);
    // An out-of-range structured selector fails closed instead of inventing a case.
    let bad = repo.run_document(&document, &inputs(&[("route", "9")]), Some("wf-b-bad"));
    assert_eq!(bad.expect_err("fail closed").code(), "turn_rejected");
    export_evidence(
        "b",
        "agent-loop-bounded",
        &repo.export_run_record("wf-b").expect("export"),
    );
}

#[test]
fn workflow_c_planner_executor_reviewer_retry_then_handle() {
    let document = load("planner-executor-reviewer");
    let mut repo = repo();
    let handle = repo
        .run_document(&document, &BTreeMap::new(), Some("wf-c"))
        .expect("run");
    let (budget, report) = observe(&repo, &handle.run_id);
    assert_eq!(budget.stop, "succeeded");
    assert_eq!(budget.retry_attempts, 1);
    assert_eq!(budget.model_calls, 2);
    assert_eq!(budget.tool_calls, 3);
    // The HANDLE recovery agent produced the closing output.
    assert!(
        report
            .outputs
            .iter()
            .any(|output| output.node_id == "recovery")
    );
    let errors = repo.errors(&handle.run_id).expect("errors");
    assert!(!errors.failed_attempts.is_empty());
    export_evidence(
        "c",
        "planner-executor-reviewer",
        &repo.export_run_record("wf-c").expect("export"),
    );
}

#[test]
fn workflow_d_foreach_iteration_locals_are_isolated() {
    let document = load("foreach-agent-isolation");
    let mut repo = repo();
    let handle = repo
        .run_document(&document, &BTreeMap::new(), Some("wf-d"))
        .expect("run");
    let (budget, report) = observe(&repo, &handle.run_id);
    assert_eq!(budget.loop_iterations, 3);
    assert_eq!(budget.model_calls, 6);
    // Each worker-b output carries only its own iteration item: no cross-iteration leak.
    let paired = report
        .outputs
        .iter()
        .filter(|output| output.node_id == "worker-b")
        .map(|output| output.value.clone())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        paired,
        [
            "handled:alpha|alpha",
            "handled:beta|beta",
            "handled:gamma|gamma"
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    );
    export_evidence(
        "d",
        "foreach-agent-isolation",
        &repo.export_run_record("wf-d").expect("export"),
    );
}

#[test]
fn workflow_e_parallel_agents_keep_independent_results_without_value_join() {
    let document = load("parallel-agents");
    assert!(
        document
            .composition
            .nodes
            .iter()
            .all(|node| !matches!(node.kind, af_composition::NodeKind::Output { .. })),
        "parallel results must not be merged into one output"
    );
    let mut repo = repo();
    let handle = repo
        .run_document(&document, &BTreeMap::new(), Some("wf-e"))
        .expect("run");
    let (budget, report) = observe(&repo, &handle.run_id);
    assert_eq!(budget.stop, "succeeded");
    assert_eq!(budget.model_calls, 2);
    assert_eq!(budget.tool_calls, 1);
    let nodes = report
        .outputs
        .iter()
        .map(|output| output.node_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        nodes,
        ["agent-one", "agent-two", "scout"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    );
    assert_eq!(report.outputs.len(), 3, "each branch keeps its own result");
    export_evidence(
        "e",
        "parallel-agents",
        &repo.export_run_record("wf-e").expect("export"),
    );
}

#[test]
fn workflow_f_two_runs_same_workflow_different_inputs_are_isolated_history() {
    // The echo workflow binds the topic run parameter straight to its output,
    // so the committed output proves per-run input isolation.
    let document = load("workflow-output");
    let mut repo = repo();
    let first = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("wf-f-1"))
        .expect("first run");
    let second = repo
        .run_document(&document, &inputs(&[("topic", "bay")]), Some("wf-f-2"))
        .expect("second run");

    // Run list / history observes both, in identity order.
    let history = repo.list_runs();
    assert_eq!(history.len(), 2);
    assert!(history.iter().all(|row| row.status == "terminal"));

    let report_one = repo.report(&first.run_id).expect("report one");
    let report_two = repo.report(&second.run_id).expect("report two");
    assert_ne!(
        report_one.live_projection_hex, report_two.live_projection_hex,
        "different inputs must produce isolated committed state"
    );

    // Per-run history queries never cross run boundaries.
    let events_one = repo.journal_all(&first.run_id).expect("journal one");
    let events_two = repo.journal_all(&second.run_id).expect("journal two");
    assert!(!events_one.is_empty() && events_one.len() == events_two.len());
    assert_eq!(
        events_one.first().expect("genesis").event_type,
        "RunStarted"
    );
    let outputs_one: std::collections::BTreeSet<String> = repo
        .outputs(&first.run_id)
        .expect("outputs one")
        .0
        .iter()
        .map(|output| output.value.clone())
        .collect();
    assert!(outputs_one.iter().all(|value| value.contains("tide")));
    assert!(outputs_one.iter().all(|value| !value.contains("bay")));
    // An unknown run id cannot reach either store.
    assert_eq!(
        repo.journal_all("wf-f-unknown").expect_err("scoped").code(),
        "unknown_run"
    );
}

#[test]
fn workflow_b2_model_driven_react_loop_early_termination_and_bundle() {
    // Objective workflow B: the model decides tool vs final from the
    // transcript; unselected rounds never execute, and the run emits both a
    // summary record and a full replay bundle.
    let document = load("react-bounded");
    let mut repo = repo();
    let handle = repo
        .run_document(
            &document,
            &inputs(&[("task", "research tides")]),
            Some("wf-b2"),
        )
        .expect("react run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(report.budget_refusals.is_empty());
    let model_calls = report
        .invocations
        .iter()
        .filter(|call| call.component == "react-model")
        .count();
    assert_eq!(model_calls, 2);
    assert!(
        !report
            .invocations
            .iter()
            .any(|call| call.component == "fail-limit"),
        "the step-budget node must never run on a converging loop"
    );
    let replay = repo
        .replay_recorded(&handle.run_id)
        .expect("recorded replay");
    assert_eq!(replay.handler_calls, 0);
    assert!(replay.matches);
    let bundle = repo
        .export_replay_bundle(&handle.run_id)
        .expect("replay bundle");
    let verification = af_composition::verify_bundle(
        &af_composition::CompileWorld::load().expect("world"),
        &bundle,
    )
    .expect("bundle verifies");
    assert!(verification.all_checks_pass());
    assert_eq!(verification.handler_calls, 0);
    export_evidence(
        "b2",
        "react-bounded",
        &repo.export_run_record("wf-b2").expect("export"),
    );
    export_interactive("b2", "react-bounded.replay-bundle", &bundle);
}

#[test]
fn workflow_e2_session_context_carries_across_turns_and_memory_is_scoped() {
    // Objective workflow E: explicit context value between agents plus the
    // session-scoped experimental memory (read/append/window, never journaled).
    let document = load("session-context");
    let mut manager = af_composition::SessionManager::load().expect("manager");
    let create = manager.dispatch(&serde_json::json!({
        "request_id": "c", "op": "session.create",
        "params": {"session_id": "ctx-session"}
    }));
    assert_eq!(create["ok"], serde_json::json!(true));
    let prepared = manager.dispatch(&serde_json::json!({
        "request_id": "p", "op": "run.prepare",
        "params": {
            "session_id": "ctx-session",
            "document": serde_json::from_str::<serde_json::Value>(&document.export()).expect("doc"),
            "inputs": {"brief": "tide-pools"},
            "run_id": "wf-e2",
        }
    }));
    assert_eq!(prepared["ok"], serde_json::json!(true), "{prepared}");
    let started = manager.dispatch(&serde_json::json!({
        "request_id": "s", "op": "run.start",
        "params": {"session_id": "ctx-session", "run_id": "wf-e2"}
    }));
    assert_eq!(started["data"]["terminal"], serde_json::json!("succeeded"));
    // Session notes are appended and read back through the bounded window.
    for index in 0..3 {
        let put = manager.dispatch(&serde_json::json!({
            "request_id": "m", "op": "memory.put",
            "params": {"session_id": "ctx-session", "key": format!("note-{index:02}"), "value": "v"}
        }));
        assert_eq!(put["ok"], serde_json::json!(true));
    }
    let window = manager.dispatch(&serde_json::json!({
        "request_id": "w", "op": "memory.window",
        "params": {"session_id": "ctx-session", "offset": 1, "limit": 2}
    }));
    assert_eq!(window["data"]["total"], serde_json::json!(3));
    assert_eq!(window["data"]["entries"].as_array().unwrap().len(), 2);
    // A second session cannot read the first session's context.
    let second = manager.dispatch(&serde_json::json!({
        "request_id": "c2", "op": "session.create",
        "params": {"session_id": "other-session"}
    }));
    assert_eq!(second["ok"], serde_json::json!(true));
    let isolated = manager.dispatch(&serde_json::json!({
        "request_id": "g", "op": "memory.window",
        "params": {"session_id": "other-session", "offset": 0, "limit": 8}
    }));
    assert_eq!(isolated["data"]["total"], serde_json::json!(0));
    let record = manager.dispatch(&serde_json::json!({
        "request_id": "r", "op": "run.record",
        "params": {"session_id": "ctx-session", "run_id": "wf-e2"}
    }));
    export_interactive(
        "e2",
        "session-context.run-record",
        &record["data"].to_string(),
    );
}

#[test]
fn workflow_g_interleaved_sessions_advance_independently_and_replay_handler_free() {
    // Objective workflow F/G: multiple sessions, interleaved bounded advances,
    // mid-run cancellation and handler-free replay inside one manager.
    let document = load("workflow-output");
    let doc_value: serde_json::Value =
        serde_json::from_str(&document.export()).expect("document json");
    let mut manager = af_composition::SessionManager::load().expect("manager");
    for session_id in ["g-session-a", "g-session-b"] {
        let response = manager.dispatch(&serde_json::json!({
            "request_id": "c", "op": "session.create",
            "params": {"session_id": session_id}
        }));
        assert_eq!(response["ok"], serde_json::json!(true));
    }
    for (session_id, run_id, topic) in [
        ("g-session-a", "g-run-1", "tide"),
        ("g-session-b", "g-run-2", "reef"),
    ] {
        let prepared = manager.dispatch(&serde_json::json!({
            "request_id": "p", "op": "run.prepare",
            "params": {
                "session_id": session_id, "document": doc_value,
                "inputs": {"topic": topic}, "run_id": run_id,
            }
        }));
        assert_eq!(prepared["ok"], serde_json::json!(true), "{prepared}");
        let driving = manager.dispatch(&serde_json::json!({
            "request_id": "d", "op": "run.start_driver",
            "params": {"session_id": session_id, "run_id": run_id}
        }));
        assert_eq!(driving["data"]["status"], serde_json::json!("running"));
    }
    // Interleave single-turn advances across sessions until both finalize.
    for _ in 0..16 {
        for session_id in ["g-session-a", "g-session-b"] {
            let status = manager.dispatch(&serde_json::json!({
                "request_id": "a", "op": "run.status",
                "params": {"session_id": session_id, "run_id": if session_id == "g-session-a" { "g-run-1" } else { "g-run-2" }}
            }));
            if status["data"]["status"] == serde_json::json!("running") {
                let advanced = manager.dispatch(&serde_json::json!({
                    "request_id": "n", "op": "run.advance",
                    "params": {
                        "session_id": session_id,
                        "run_id": if session_id == "g-session-a" { "g-run-1" } else { "g-run-2" },
                        "max_turns": 1,
                    }
                }));
                assert_eq!(advanced["ok"], serde_json::json!(true));
            }
        }
    }
    for (session_id, run_id) in [("g-session-a", "g-run-1"), ("g-session-b", "g-run-2")] {
        let terminal = manager.dispatch(&serde_json::json!({
            "request_id": "t", "op": "run.terminal",
            "params": {"session_id": session_id, "run_id": run_id}
        }));
        assert_eq!(terminal["data"]["terminal"], serde_json::json!("succeeded"));
        let replay = manager.dispatch(&serde_json::json!({
            "request_id": "x", "op": "run.replay_existing",
            "params": {"session_id": session_id, "run_id": run_id}
        }));
        assert_eq!(replay["ok"], serde_json::json!(true), "{replay}");
        assert_eq!(replay["data"]["handler_calls"], serde_json::json!(0));
        assert_eq!(replay["data"]["matches"], serde_json::json!(true));
    }
    // Mid-run cancellation in a third run reaches the cancelled terminal.
    let prepared3 = manager.dispatch(&serde_json::json!({
        "request_id": "p3", "op": "run.prepare",
        "params": {
            "session_id": "g-session-a", "document": doc_value,
            "inputs": {"topic": "cancel"}, "run_id": "g-run-cancel"
        }
    }));
    assert_eq!(prepared3["ok"], serde_json::json!(true));
    let driving3 = manager.dispatch(&serde_json::json!({
        "request_id": "d3", "op": "run.start_driver",
        "params": {"session_id": "g-session-a", "run_id": "g-run-cancel"}
    }));
    assert_eq!(driving3["ok"], serde_json::json!(true));
    let cancelled = manager.dispatch(&serde_json::json!({
        "request_id": "k3", "op": "run.cancel",
        "params": {"session_id": "g-session-a", "run_id": "g-run-cancel"}
    }));
    assert_eq!(
        cancelled["data"]["terminal"],
        serde_json::json!("cancelled")
    );
}

#[test]
fn workflow_json_round_trips_through_parse_and_export() {
    for name in [
        "research-tool-writer",
        "agent-loop-bounded",
        "planner-executor-reviewer",
        "foreach-agent-isolation",
        "parallel-agents",
        "react-bounded",
        "session-context",
    ] {
        let document = load(name);
        let exported = document.export();
        let reparsed = WorkflowDocument::parse(&exported).expect("reparse");
        assert_eq!(reparsed, document, "{name} must round-trip losslessly");
    }
}
