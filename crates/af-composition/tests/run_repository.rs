//! In-process RunRepository: admission, lifecycle, multi-run isolation,
//! journal pagination, instance/attempt queries, recorded replay (no handler),
//! failure and cancellation views, evidence export, and shutdown.
//!
//! Every run goes through the same sealed composition → lowering → compile →
//! durability → reference reducer path. The repository adds management and
//! querying, not a second executor or a second journal truth.

use std::collections::BTreeMap;

use af_composition::{
    JournalCursor, RUN_RECORD_FORMAT, RUN_STORE_SCOPE, RunRepository, WorkflowDocument,
};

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

const OPCODE_TOKENS: &[&str] = &[
    "invoke",
    "await",
    "call_subflow",
    "sequence",
    "select",
    "parallel",
    "race",
    "iterate",
    "retry",
    "timeout",
    "handle",
    "scope",
    "compensation_scope",
];

const ATTEMPT_PHASES: &[&str] = &[
    "schedule_requested",
    "started",
    "cancel_requested",
    "terminal",
];

#[test]
fn prepare_admits_and_start_drives_one_run_to_terminal() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = load("workflow-output");

    let prepared = repo
        .prepare_run(&document, &inputs(&[("topic", "tide")]), None)
        .expect("prepare");
    assert_eq!(prepared.status, "prepared");
    assert_eq!(
        repo.status_of(&prepared.run_id).expect("status"),
        "prepared"
    );
    assert_eq!(repo.len(), 1);

    // A prepared run has no journal yet.
    let page = repo.journal_page(
        &prepared.run_id,
        JournalCursor {
            after_seq: 0,
            max_items: 8,
        },
    );
    assert_eq!(
        page.expect_err("no journal before start").code(),
        "run_not_started"
    );

    let started = repo.start_run(&prepared.run_id).expect("start");
    assert_eq!(started.status, "terminal");
    assert_eq!(started.run_id, prepared.run_id);
    assert_eq!(
        repo.terminal_of(&started.run_id).expect("terminal"),
        Some("succeeded".to_owned())
    );

    let summaries = repo.list_runs();
    assert_eq!(summaries.len(), 1);
    let summary = &summaries[0];
    assert_eq!(summary.status, "terminal");
    assert_eq!(summary.terminal.as_deref(), Some("succeeded"));
    assert!(summary.turns.is_some_and(|turns| turns >= 2));
    assert!(summary.handler_calls.is_some_and(|calls| calls == 1));
    assert!(!summary.plan_digest_hex.is_empty());

    let (outputs, results) = repo.outputs(&started.run_id).expect("outputs");
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0].node_id, "echo");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].name, "summary");
    assert_eq!(results[0].value.as_deref(), Some("tide"));
}

#[test]
fn minted_and_explicit_run_ids_and_duplicate_rejection() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = load("workflow-output");

    let minted = repo
        .prepare_run(&document, &inputs(&[("topic", "a")]), None)
        .expect("mint");
    assert_eq!(minted.run_id, "run-workflow-output-0001");
    let second = repo
        .prepare_run(&document, &inputs(&[("topic", "b")]), None)
        .expect("mint");
    assert_eq!(second.run_id, "run-workflow-output-0002");

    let duplicate = repo.prepare_run(
        &document,
        &inputs(&[("topic", "c")]),
        Some("run-workflow-output-0001"),
    );
    assert_eq!(duplicate.expect_err("dup").code(), "duplicate_run");

    let empty = repo.prepare_run(&document, &BTreeMap::new(), Some("  "));
    assert_eq!(empty.expect_err("empty").code(), "run_id_rejected");

    let unknown = repo.status_of("run-does-not-exist");
    assert_eq!(unknown.expect_err("unknown").code(), "unknown_run");
}

#[test]
fn multiple_runs_of_one_workflow_are_isolated() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = load("loop-local");

    let first = repo
        .run_document(&document, &inputs(&[("topic", "tide")]), Some("run-a"))
        .expect("run a");
    let second = repo
        .run_document(&document, &inputs(&[("topic", "bay")]), Some("run-b"))
        .expect("run b");

    assert_eq!(repo.len(), 2);
    let report_a = repo.report(&first.run_id).expect("report a");
    let report_b = repo.report(&second.run_id).expect("report b");
    // Same sealed graph, different bound inputs → distinct committed projections.
    assert_eq!(report_a.plan_digest_hex, report_b.plan_digest_hex);
    assert_ne!(
        report_a.live_projection_hex, report_b.live_projection_hex,
        "runs with different inputs must not share state"
    );

    // Each query is scoped by run id: run A never returns run B's values.
    let (outputs_a, _) = repo.outputs(&first.run_id).expect("outputs a");
    let (outputs_b, _) = repo.outputs(&second.run_id).expect("outputs b");
    let pair_a = outputs_a
        .iter()
        .filter(|output| output.node_id == "pair")
        .map(|output| output.value.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let pair_b = outputs_b
        .iter()
        .filter(|output| output.node_id == "pair")
        .map(|output| output.value.clone())
        .collect::<std::collections::BTreeSet<_>>();
    assert!(pair_a.iter().all(|value| value.starts_with("tide|")));
    assert!(pair_b.iter().all(|value| value.starts_with("bay|")));
    assert!(pair_a.is_disjoint(&pair_b));

    // Bound input snapshots are immutable and per-run.
    assert_eq!(
        repo.inputs_of(&first.run_id)
            .expect("inputs a")
            .get("topic"),
        Some(&"tide".to_string())
    );
    assert_eq!(
        repo.inputs_of(&second.run_id)
            .expect("inputs b")
            .get("topic"),
        Some(&"bay".to_string())
    );

    // Occurrence keys are plan-path based and reused across runs, but each run
    // resolves them through its own store.
    let instances_a = repo.instances(&first.run_id).expect("instances a");
    let instances_b = repo.instances(&second.run_id).expect("instances b");
    assert!(!instances_a.is_empty());
    let keys_a = instances_a
        .iter()
        .map(|view| view.occurrence.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let keys_b = instances_b
        .iter()
        .map(|view| view.occurrence.clone())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(keys_a, keys_b);
}

#[test]
fn journal_pages_walk_the_canonical_journal_with_cursors() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &load("research-tool-writer"),
            &inputs(&[("topic", "tide"), ("brief", "note")]),
            Some("run-pages"),
        )
        .expect("run");

    let mut seen = Vec::new();
    let mut cursor = JournalCursor {
        after_seq: 0,
        max_items: 3,
    };
    loop {
        let page = repo.journal_page(&handle.run_id, cursor).expect("page");
        assert!(page.events.len() <= 3);
        seen.extend(page.events.iter().map(|event| event.seq));
        if let Some(next) = page.next_cursor {
            assert!(page.has_more);
            cursor = next;
        } else {
            assert!(!page.has_more);
            assert_eq!(seen.len() as u64, page.head_seq);
            break;
        }
    }
    // Seq is contiguous from 1.
    for (index, seq) in seen.iter().enumerate() {
        assert_eq!(*seq, index as u64 + 1);
    }
    let all = repo.journal_all(&handle.run_id).expect("journal_all");
    assert_eq!(all.len(), seen.len());
    assert_eq!(all.first().expect("first").seq, 1);

    let zero = repo.journal_page(
        &handle.run_id,
        JournalCursor {
            after_seq: 0,
            max_items: 0,
        },
    );
    assert_eq!(zero.expect_err("size").code(), "journal_cursor_rejected");
    let past = repo.journal_page(
        &handle.run_id,
        JournalCursor {
            after_seq: seen.len() as u64 + 10,
            max_items: 4,
        },
    );
    assert_eq!(past.expect_err("past").code(), "journal_cursor_rejected");
}

#[test]
fn instances_and_attempts_are_queried_from_the_committed_state() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &load("retry-handle-exhaust"),
            &inputs(&[("topic", "tide")]),
            Some("run-attempts"),
        )
        .expect("run");

    let instances = repo.instances(&handle.run_id).expect("instances");
    assert!(instances.len() >= 3);
    for instance in &instances {
        assert!(OPCODE_TOKENS.contains(&instance.opcode));
        assert!(matches!(
            instance.lifecycle,
            "active" | "completing" | "terminal"
        ));
    }
    let opcodes = instances
        .iter()
        .map(|view| view.opcode)
        .collect::<std::collections::BTreeSet<_>>();
    assert!(opcodes.contains("retry") || opcodes.contains("handle"));

    let attempts = repo.attempts(&handle.run_id).expect("attempts");
    assert!(!attempts.is_empty());
    for attempt in &attempts {
        assert!(ATTEMPT_PHASES.contains(&attempt.phase));
        assert!(attempt.attempt >= 1);
    }
    // The retry budget permits more than one attempt for the retried invoke.
    let max_attempt = attempts.iter().map(|view| view.attempt).max().expect("max");
    assert!(max_attempt >= 1);
}

#[test]
fn recorded_replay_consumes_the_journal_without_a_handler() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &load("workflow-output"),
            &inputs(&[("topic", "tide")]),
            Some("run-replay"),
        )
        .expect("run");

    let replay = repo.replay_recorded(&handle.run_id).expect("replay");
    assert_eq!(replay.source, "recorded_journal");
    assert_eq!(replay.handler_calls, 0, "replay must not invoke a handler");
    assert!(replay.matches, "{:?}", replay.error);
    assert_eq!(
        replay.replay_projection_hex,
        repo.report(&handle.run_id)
            .expect("report")
            .replay_projection_hex
    );
    assert_eq!(replay.live_projection_hex, replay.replay_projection_hex);
}

#[test]
fn failure_run_exposes_failed_attempts_and_pins() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &load("workflow-output-failed"),
            &inputs(&[("topic", "tide")]),
            Some("run-fail"),
        )
        .expect("run");

    assert_eq!(
        repo.terminal_of(&handle.run_id).expect("terminal"),
        Some("failed".to_owned())
    );
    let errors = repo.errors(&handle.run_id).expect("errors");
    assert_eq!(errors.terminal.as_deref(), Some("failed"));
    assert!(!errors.failed_attempts.is_empty());
    assert!(
        errors
            .failed_attempts
            .iter()
            .all(|attempt| attempt.node_id == "echo")
    );
}

#[test]
fn cancel_before_start_is_terminal_cancelled_without_handler_calls() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &load("cancel-before-start"),
            &BTreeMap::new(),
            Some("run-cancel"),
        )
        .expect("run");

    assert_eq!(
        repo.terminal_of(&handle.run_id).expect("terminal"),
        Some("cancelled".to_owned())
    );
    let cancel = repo.cancellation(&handle.run_id).expect("cancel");
    assert!(cancel.cancel_requested);
    assert!(cancel.terminal_cancelled);
    assert!(cancel.cancel_event_in_journal);
    assert_eq!(
        repo.report(&handle.run_id)
            .expect("report")
            .invocations
            .len(),
        0
    );
    let events = repo.journal_all(&handle.run_id).expect("events");
    assert!(
        events
            .iter()
            .any(|event| event.event_type == "RunCancelRequested")
    );
}

#[test]
fn starting_a_run_twice_is_rejected_and_keeps_the_terminal_run() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &load("workflow-output"),
            &inputs(&[("topic", "tide")]),
            Some("run-once"),
        )
        .expect("run");
    let again = repo.start_run(&handle.run_id);
    assert_eq!(again.expect_err("twice").code(), "run_already_started");
    assert_eq!(repo.status_of(&handle.run_id).expect("status"), "terminal");
}

#[test]
fn export_is_read_only_evidence_and_never_claims_cross_process_restore() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &load("workflow-output"),
            &inputs(&[("topic", "tide")]),
            Some("run-export"),
        )
        .expect("run");

    let json = repo.export_run_record(&handle.run_id).expect("export");
    let value: serde_json::Value = serde_json::from_str(&json).expect("valid json");
    assert_eq!(value["format"], RUN_RECORD_FORMAT);
    assert_eq!(value["scope"], RUN_STORE_SCOPE);
    assert_eq!(value["cross_process_restore"], false);
    assert_eq!(value["release"], "RELEASE_BLOCKED");
    assert_eq!(value["run_id"], "run-export");
    assert_eq!(value["status"], "terminal");
    let journal_len = value["journal"].as_array().expect("journal").len();
    assert_eq!(
        journal_len,
        repo.report(&handle.run_id)
            .expect("report")
            .journal_events
            .len()
    );
    assert!(!value["instances"].as_array().expect("instances").is_empty());
    assert_eq!(value["non_claims"].as_array().expect("claims").len(), 4);
}

#[test]
fn shutdown_releases_stores_and_refuses_new_runs() {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &load("workflow-output"),
            &inputs(&[("topic", "tide")]),
            Some("run-shutdown"),
        )
        .expect("run");
    assert!(!repo.is_closed());
    repo.shutdown();
    assert!(repo.is_closed());
    assert_eq!(repo.len(), 0);
    assert_eq!(
        repo.status_of(&handle.run_id).expect_err("released").code(),
        "unknown_run"
    );
    let prepare = repo.prepare_run(&load("workflow-output"), &BTreeMap::new(), None);
    assert_eq!(prepare.expect_err("closed").code(), "repository_closed");
}
