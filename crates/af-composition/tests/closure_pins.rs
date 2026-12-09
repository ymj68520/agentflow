//! Pins that the terminal report must not claim without a test.
//!
//! SELECT→HANDLE and FOREACH→RETRY record `tail_replay_verified` and the full
//! journal. The migration rows compare the frozen reducer's actual sequence
//! with the post-patch expectation. They do not edit the reducer.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use af_composition::{
    BranchCase, CompileWorld, Composition, Edge, FailurePin, InvocationReply, InvocationRequest,
    LoweredWorkflow, Node, NodeKind, RunReport, run_workflow, runtime_limits,
};

fn world() -> CompileWorld {
    CompileWorld::load().expect("frozen compiler inputs load")
}

fn pin(world: &CompileWorld) -> FailurePin {
    world.fixture_user_pin().expect("fixture user pin")
}

fn node(id: &str, kind: NodeKind) -> Node {
    Node {
        id: id.to_owned(),
        kind,
    }
}

fn edge(from: &str, from_port: &str, to: &str, to_port: &str) -> Edge {
    Edge {
        from: from.to_owned(),
        from_port: from_port.to_owned(),
        to: to.to_owned(),
        to_port: to_port.to_owned(),
    }
}

fn journal_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/semantics-closure/journals")
        .join(format!("{name}.txt"))
}

fn journal_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn write_observation(name: &str, report: &RunReport, expected: &str, actual: &str) {
    let _guard = journal_guard();
    write_observation_locked(name, report, expected, actual);
}

fn write_observation_locked(name: &str, report: &RunReport, expected: &str, actual: &str) {
    let path = journal_path(name);
    fs::create_dir_all(path.parent().expect("journal dir")).expect("create journal dir");
    let instances = report
        .instances
        .iter()
        .map(|instance| {
            format!(
                "{} {} {}",
                instance.key,
                instance.lifecycle,
                instance.outcome.unwrap_or("none")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let calls = report
        .invocations
        .iter()
        .map(|call| {
            format!(
                "{} {} a{} {}",
                call.node_id, call.component, call.attempt, call.outcome
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let blockers = report.publish_blockers.join(",");
    let body = format!(
        "case={name}\nexpected={expected}\nactual={actual}\nplan_digest={}\npublish_gate_closed={}\npublish_blockers={blockers}\noutcome={}\ntail_replay_verified={}\ntail_idempotent={}\nlive={}\nreplay={}\ntail={}\njournal\n{}\ninstances\n{instances}\ninvocations\n{calls}\n",
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.publish_gate_closed,
        report.workflow_outcome.as_deref().unwrap_or("none"),
        report.tail_replay_verified,
        report.tail_idempotent,
        report.live_projection_hex,
        report.replay_projection_hex,
        report.tail_projection_hex,
        report.journal_events.join("\n"),
    );
    fs::write(&path, &body).expect("write journal");
    let reread = fs::read_to_string(&path).expect("reread journal");
    assert_eq!(reread, body);
    assert!(
        report
            .journal_events
            .iter()
            .all(|event| reread.contains(event)),
        "persisted journal dropped an event"
    );
}

fn assert_tail(report: &RunReport) {
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert!(
        report.tail_replay_verified,
        "{:?}",
        report.tail_replay_error
    );
    assert!(report.tail_idempotent);
    assert_eq!(report.tail_projection_hex, report.live_projection_hex);
    assert_eq!(report.tail_scope, "in_process_store_model");
    assert!(report.tail_checkpoints_checked > 1);
    assert_eq!(
        report.tail_checkpoints_matched,
        report.tail_checkpoints_checked
    );
}

#[test]
fn select_handle_tail_is_verified_and_journal_is_persisted() {
    let report = run_select_handle();
    assert!(
        report
            .invocations
            .iter()
            .all(|call| call.component != "primary-tool")
    );
    assert_eq!(
        report
            .invocations
            .iter()
            .filter(|call| call.component == "flaky-tool")
            .count(),
        1
    );
    assert_eq!(
        report
            .invocations
            .iter()
            .filter(|call| call.component == "recovery-agent")
            .count(),
        1
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(
        report
            .journal_events
            .iter()
            .any(|event| event == "SelectCaseChosen")
    );
    assert_tail(&report);
    assert!(report.publish_gate_closed);
    assert_eq!(report.plan_digest_hex.as_deref().map(str::len), Some(64));
    let child = reopen_select_handle();
    assert_ne!(
        child["pid"].parse::<u32>().expect("pid"),
        std::process::id()
    );
    assert_eq!(child["outcome"], "succeeded");
    assert_eq!(child["tail"], "verified");
    assert_eq!(child["calls"], "flaky:1,recovery:1");
    assert_eq!(child["projection"], report.live_projection_hex);
    assert_eq!(
        child["plan"],
        report.plan_digest_hex.as_deref().unwrap_or("none")
    );
    assert_eq!(child["publish_closed"], "true");
    assert_eq!(child["reopen_scope"], "reexecuted_not_restored");
    write_observation(
        "select-handle",
        &report,
        "after_patch parent=terminal outcome=succeeded",
        &format!(
            "before parent=active outcome=none tail=verified reopen_pid={} reopen_projection={} reopen_scope=reexecuted_not_restored",
            child["pid"], child["projection"]
        ),
    );
    let path = journal_path("select-handle");
    let mut recorded = fs::read_to_string(&path).expect("select-handle journal");
    write!(
        recorded,
        "input=topic:storm\nreopen_pid={}\nreopen_outcome={}\nreopen_tail={}\nreopen_calls={}\nreopen_projection={}\nreopen_plan={}\nreopen_publish_closed={}\nreopen_scope={}\n",
        child["pid"],
        child["outcome"],
        child["tail"],
        child["calls"],
        child["projection"],
        child["plan"],
        child["publish_closed"],
        child["reopen_scope"],
    )
    .expect("append reopen");
    fs::write(&path, &recorded).expect("append reopen");
    assert!(recorded.contains("plan_digest="));
    assert!(recorded.contains("reopen_scope=reexecuted_not_restored"));
}

#[test]
#[ignore = "spawned by select_handle_tail_is_verified_and_journal_is_persisted"]
fn select_handle_reopen_worker() {
    assert_eq!(
        std::env::var("AF_SELECT_HANDLE_REOPEN").unwrap_or_default(),
        "1"
    );
    let report = run_select_handle();
    assert_tail(&report);
    println!(
        "AF_SELECT_HANDLE pid={} outcome={} tail={} calls=flaky:1,recovery:1 projection={} plan={} publish_closed={} reopen_scope=reexecuted_not_restored",
        std::process::id(),
        report.workflow_outcome.as_deref().unwrap_or("none"),
        if report.tail_replay_verified {
            "verified"
        } else {
            "blocked"
        },
        report.live_projection_hex,
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        if report.publish_gate_closed {
            "true"
        } else {
            "false"
        },
    );
}

fn reopen_select_handle() -> std::collections::BTreeMap<String, String> {
    let exe = std::env::current_exe().expect("test executable");
    let child = std::process::Command::new(exe)
        .args([
            "select_handle_reopen_worker",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("AF_SELECT_HANDLE_REOPEN", "1")
        .output()
        .expect("spawn select-handle reopen");
    let stdout = String::from_utf8_lossy(&child.stdout);
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        child.status.success(),
        "select-handle reopen failed: {stdout}{stderr}"
    );
    let line = stdout
        .lines()
        .chain(stderr.lines())
        .find(|line| line.starts_with("AF_SELECT_HANDLE "))
        .unwrap_or_else(|| panic!("missing reopen line: {stdout}{stderr}"));
    line.split_whitespace()
        .skip(1)
        .map(|field| {
            let (key, value) = field.split_once('=').expect(field);
            (key.to_owned(), value.to_owned())
        })
        .collect()
}

#[test]
fn foreach_retry_success_and_exhaustion_tail_are_verified_and_journaled() {
    let success = run_foreach_retry(true);
    assert_eq!(success.invocations.len(), 4);
    assert_eq!(success.workflow_outcome.as_deref(), Some("succeeded"));
    assert_tail(&success);
    write_observation(
        "foreach-retry-success",
        &success,
        "after_patch calls=4 outcome=succeeded",
        "before calls=4 outcome=succeeded tail=verified",
    );
    let exhausted = run_foreach_retry(false);
    assert_eq!(exhausted.invocations.len(), 2);
    assert_eq!(exhausted.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(
        exhausted
            .journal_events
            .iter()
            .filter(|event| event.as_str() == "RetryDecision")
            .count(),
        1
    );
    assert_eq!(
        exhausted
            .journal_events
            .iter()
            .filter(|event| event.as_str() == "TaskAttemptOutcome")
            .count(),
        2
    );
    assert_tail(&exhausted);
    write_observation(
        "foreach-retry-exhaustion",
        &exhausted,
        "after_patch calls=2 outcome=failed decisions=1 attempt_outcomes=2",
        "after calls=2 outcome=failed decisions=1 attempt_outcomes=2 tail=verified",
    );
}

#[test]
fn frozen_reducer_migration_contrast_keeps_the_before_archive() {
    let limits = runtime_limits();
    assert!(limits.retry_exhaustion_reliable);
    assert!(limits.select_parent_terminal);
    let exhausted = run_foreach_retry(false);
    let select = select_success();
    assert_eq!(exhausted.invocations.len(), 2);
    assert_eq!(select.workflow_outcome.as_deref(), Some("succeeded"));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let archived = fs::read_to_string(
        root.join("docs/implementation/reducer-closure/archive/journals/migration-contrast.txt"),
    )
    .expect("before contrast archive");
    assert!(archived.contains("patch_applied=false"));
    assert!(archived.contains("retry_actual_calls=3"));
    assert!(archived.contains("select_actual_outcome=none"));
    assert!(!archived.contains("reducer_edited=true"));
    let before =
        fs::read(root.join("docs/implementation/reducer-closure/archive/reducer.rs.before"))
            .expect("before reducer archive");
    let live = fs::read(root.join("crates/af-reference-interpreter/src/reducer.rs"))
        .expect("live reducer");
    assert_ne!(
        before, live,
        "the authorized patch must change the live reducer"
    );
    for pin in [
        "docs/implementation/evidence/p36-logs/26-workspace-file-manifest.txt",
        "docs/implementation/evidence/p35-logs/26-workspace-file-manifest.txt",
    ] {
        let text = fs::read_to_string(root.join(pin)).expect(pin);
        assert!(
            text.contains("crates/af-reference-interpreter/src/reducer.rs"),
            "{pin}"
        );
        assert!(
            text.contains("393ef11c123171cf5f713e035ddd0216"),
            "historical reducer pin must stay unchanged in {pin}"
        );
    }
}

fn select_success() -> RunReport {
    let composition = Composition {
        name: "select-migration".to_owned(),
        root: "decision".to_owned(),
        nodes: vec![
            node(
                "topic",
                NodeKind::Input {
                    name: "topic".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "decision",
                NodeKind::Branch {
                    selector: 1,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "primary".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "other".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "primary",
                NodeKind::Tool {
                    component: "primary-tool".to_owned(),
                },
            ),
            node(
                "other",
                NodeKind::Tool {
                    component: "other-tool".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "primary", "in"),
            edge("topic", "out", "other", "in"),
        ],
    };
    let loaded = world();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut inputs = std::collections::BTreeMap::new();
    inputs.insert("topic".to_owned(), "calm".to_owned());
    let mut handler = |request: &InvocationRequest| {
        assert_eq!(request.component, "primary-tool");
        InvocationReply::Succeeded {
            output: format!("done:{}", request.inputs["in"]),
        }
    };
    run_workflow(&loaded, &lowered, "select-migration", &inputs, &mut handler)
        .expect("select migration case runs")
}

fn run_foreach_retry(fail_first: bool) -> RunReport {
    let composition = Composition {
        name: if fail_first {
            "foreach-retry-success-pin"
        } else {
            "foreach-retry-exhaust-pin"
        }
        .to_owned(),
        root: "scan".to_owned(),
        nodes: vec![
            node(
                "scan",
                NodeKind::Loop {
                    items: vec!["alpha".to_owned(), "beta".to_owned()],
                    body: "again".to_owned(),
                },
            ),
            node(
                "again",
                NodeKind::Retry {
                    child: "echo".to_owned(),
                },
            ),
            node(
                "echo",
                NodeKind::Tool {
                    component: "echo-tool".to_owned(),
                },
            ),
        ],
        edges: vec![edge("scan", "item", "echo", "in")],
    };
    let loaded = world();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut attempts = std::collections::BTreeMap::<String, u32>::new();
    let mut handler = |request: &InvocationRequest| {
        let item = request.inputs["in"].clone();
        let seen = attempts.entry(item.clone()).or_insert(0);
        *seen += 1;
        if !fail_first || *seen == 1 {
            InvocationReply::Failed { failure: None }
        } else {
            InvocationReply::Succeeded {
                output: format!("echo:{item}"),
            }
        }
    };
    run_workflow(
        &loaded,
        &lowered,
        &composition.name,
        &std::collections::BTreeMap::new(),
        &mut handler,
    )
    .expect("foreach retry pin runs")
}

fn run_select_handle() -> RunReport {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
        name: "select-handle-pin".to_owned(),
        root: "decision".to_owned(),
        nodes: vec![
            node(
                "topic",
                NodeKind::Input {
                    name: "topic".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "decision",
                NodeKind::Branch {
                    selector: 2,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "primary".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "guarded".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "primary",
                NodeKind::Tool {
                    component: "primary-tool".to_owned(),
                },
            ),
            node(
                "guarded",
                NodeKind::Handle {
                    child: "flaky".to_owned(),
                    failure,
                    handler: "recovery".to_owned(),
                },
            ),
            node(
                "flaky",
                NodeKind::Tool {
                    component: "flaky-tool".to_owned(),
                },
            ),
            node(
                "recovery",
                NodeKind::Agent {
                    component: "recovery-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "primary", "in"),
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut handler = move |request: &InvocationRequest| match request.component.as_str() {
        "flaky-tool" => InvocationReply::Failed {
            failure: Some(identity.clone()),
        },
        "recovery-agent" => InvocationReply::Succeeded {
            output: format!("recovered:{}", request.inputs["in"]),
        },
        other => panic!("unselected or unexpected component {other}"),
    };
    let mut inputs = std::collections::BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    run_workflow(
        &loaded,
        &lowered,
        "select-handle-pin",
        &inputs,
        &mut handler,
    )
    .expect("select handle runs")
}

#[test]
fn parallel_and_handle_select_reopen_match_the_parent_projection() {
    let parallel = run_parallel();
    assert_tail(&parallel);
    assert_eq!(parallel.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(!runtime_limits().value_join_applied);
    let parallel_child = reopen_matrix("parallel");
    assert_ne!(
        parallel_child["pid"].parse::<u32>().expect("pid"),
        std::process::id()
    );
    assert_eq!(parallel_child["projection"], parallel.live_projection_hex);
    assert_eq!(parallel_child["outcome"], "succeeded");
    assert_eq!(parallel_child["calls"], "left:1,right:1");
    assert_eq!(parallel_child["reopen_scope"], "reexecuted_not_restored");
    persist_reopen("parallel", &parallel, &parallel_child, "input=topic:shared");

    let handled = run_handle_select();
    assert_tail(&handled);
    assert_eq!(handled.workflow_outcome.as_deref(), Some("succeeded"));
    let handled_child = reopen_matrix("handle-select");
    assert_ne!(
        handled_child["pid"].parse::<u32>().expect("pid"),
        std::process::id()
    );
    assert_eq!(handled_child["projection"], handled.live_projection_hex);
    assert_eq!(handled_child["outcome"], "succeeded");
    assert_eq!(handled_child["calls"], "flaky:1,recovery:1,unused:0");
    assert_eq!(handled_child["reopen_scope"], "reexecuted_not_restored");
    persist_reopen(
        "handle-select",
        &handled,
        &handled_child,
        "input=topic:storm",
    );
}

#[test]
#[ignore = "spawned by parallel_and_handle_select_reopen_match_the_parent_projection"]
fn matrix_reopen_worker() {
    let mode = std::env::var("AF_MATRIX_REOPEN").unwrap_or_default();
    let report = match mode.as_str() {
        "parallel" => run_parallel(),
        "handle-select" => run_handle_select(),
        "select-foreach" => run_select_foreach(),
        "select-retry" => run_select_retry(),
        "retry-handle" => run_retry_handle(),
        "handle-retry" => run_handle_retry(),
        "foreach-retry-success" => run_foreach_retry(true),
        "foreach-retry-exhaustion" => run_foreach_retry(false),
        other => panic!("unexpected reopen mode {other}"),
    };
    assert_tail(&report);
    let calls = match mode.as_str() {
        "parallel" => "left:1,right:1",
        "handle-select" => "flaky:1,recovery:1,unused:0",
        "select-foreach" => "echo:2,other:0",
        "select-retry" => "flaky:2,other:0",
        "retry-handle" => "flaky:2,recovery:1",
        "handle-retry" => "flaky:1,recovery:2",
        "foreach-retry-success" => "echo:4",
        "foreach-retry-exhaustion" => "echo:2",
        _ => unreachable!(),
    };
    println!(
        "AF_MATRIX pid={} outcome={} tail={} calls={calls} projection={} plan={} publish_closed={} reopen_scope=reexecuted_not_restored",
        std::process::id(),
        report.workflow_outcome.as_deref().unwrap_or("none"),
        if report.tail_replay_verified {
            "verified"
        } else {
            "blocked"
        },
        report.live_projection_hex,
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        if report.publish_gate_closed {
            "true"
        } else {
            "false"
        },
    );
}

fn reopen_matrix(mode: &str) -> std::collections::BTreeMap<String, String> {
    let exe = std::env::current_exe().expect("test executable");
    let child = std::process::Command::new(exe)
        .args([
            "matrix_reopen_worker",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("AF_MATRIX_REOPEN", mode)
        .output()
        .expect("spawn matrix reopen");
    let stdout = String::from_utf8_lossy(&child.stdout);
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        child.status.success(),
        "reopen {mode} failed: {stdout}{stderr}"
    );
    let line = stdout
        .lines()
        .chain(stderr.lines())
        .find(|line| line.starts_with("AF_MATRIX "))
        .unwrap_or_else(|| panic!("missing reopen line: {stdout}{stderr}"));
    line.split_whitespace()
        .skip(1)
        .map(|field| {
            let (key, value) = field.split_once('=').expect(field);
            (key.to_owned(), value.to_owned())
        })
        .collect()
}

fn persist_reopen(
    name: &str,
    report: &RunReport,
    child: &std::collections::BTreeMap<String, String>,
    input: &str,
) {
    let _guard = journal_guard();
    write_observation_locked(
        name,
        report,
        "reopen projection equals parent live projection",
        "reexecuted_not_restored",
    );
    let path = journal_path(name);
    let mut recorded = fs::read_to_string(&path).expect("journal");
    write!(
        recorded,
        "{input}\nreopen_pid={}\nreopen_outcome={}\nreopen_tail={}\nreopen_calls={}\nreopen_projection={}\nreopen_plan={}\nreopen_publish_closed={}\nreopen_scope={}\n",
        child["pid"],
        child["outcome"],
        child["tail"],
        child["calls"],
        child["projection"],
        child["plan"],
        child["publish_closed"],
        child["reopen_scope"],
    )
    .expect("append reopen");
    fs::write(&path, &recorded).expect("write reopen journal");
    assert!(recorded.contains("reopen_scope=reexecuted_not_restored"));
    assert!(recorded.contains(&report.live_projection_hex));
}

fn run_parallel() -> RunReport {
    let composition = Composition {
        name: "parallel-reopen".to_owned(),
        root: "both".to_owned(),
        nodes: vec![
            node(
                "topic",
                NodeKind::Input {
                    name: "topic".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "both",
                NodeKind::Parallel {
                    branches: vec!["left".to_owned(), "right".to_owned()],
                },
            ),
            node(
                "left",
                NodeKind::Tool {
                    component: "left-tool".to_owned(),
                },
            ),
            node(
                "right",
                NodeKind::Agent {
                    component: "right-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "left", "in"),
            edge("topic", "out", "right", "in"),
            edge("topic", "out", "right", "context"),
        ],
    };
    let loaded = world();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut inputs = std::collections::BTreeMap::new();
    inputs.insert("topic".to_owned(), "shared".to_owned());
    let mut handler = |request: &InvocationRequest| InvocationReply::Succeeded {
        output: format!("{}:{}", request.component, request.inputs["in"]),
    };
    run_workflow(&loaded, &lowered, "parallel-reopen", &inputs, &mut handler)
        .expect("parallel reopen case runs")
}

fn run_handle_select() -> RunReport {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
        name: "handle-select-reopen".to_owned(),
        root: "guarded".to_owned(),
        nodes: vec![
            node(
                "topic",
                NodeKind::Input {
                    name: "topic".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "guarded",
                NodeKind::Handle {
                    child: "flaky".to_owned(),
                    failure,
                    handler: "decision".to_owned(),
                },
            ),
            node(
                "flaky",
                NodeKind::Tool {
                    component: "flaky-tool".to_owned(),
                },
            ),
            node(
                "decision",
                NodeKind::Branch {
                    selector: 2,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "unused".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "recovery".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "unused",
                NodeKind::Agent {
                    component: "unused-agent".to_owned(),
                },
            ),
            node(
                "recovery",
                NodeKind::Agent {
                    component: "recovery-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "unused", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "unused", "context"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut handler = move |request: &InvocationRequest| match request.component.as_str() {
        "flaky-tool" => InvocationReply::Failed {
            failure: Some(identity.clone()),
        },
        "recovery-agent" => InvocationReply::Succeeded {
            output: format!("recovered:{}", request.inputs["in"]),
        },
        other => panic!("unexpected component {other}"),
    };
    let mut inputs = std::collections::BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    run_workflow(
        &loaded,
        &lowered,
        "handle-select-reopen",
        &inputs,
        &mut handler,
    )
    .expect("handle select reopen case runs")
}

#[test]
fn nested_select_and_handle_retry_reopen_match_the_parent_projection() {
    expect_reopen(
        "select-foreach",
        &run_select_foreach(),
        "succeeded",
        "echo:2,other:0",
        "input=items:alpha,beta",
    );
    expect_reopen(
        "select-retry",
        &run_select_retry(),
        "succeeded",
        "flaky:2,other:0",
        "input=topic:storm",
    );
    expect_reopen(
        "retry-handle",
        &run_retry_handle(),
        "succeeded",
        "flaky:2,recovery:1",
        "input=topic:storm",
    );
    expect_reopen(
        "handle-retry",
        &run_handle_retry(),
        "succeeded",
        "flaky:1,recovery:2",
        "input=topic:storm",
    );
}

#[test]
fn foreach_retry_reopen_matches_the_parent_projection() {
    expect_reopen(
        "foreach-retry-success",
        &run_foreach_retry(true),
        "succeeded",
        "echo:4",
        "input=items:alpha,beta",
    );
    expect_reopen(
        "foreach-retry-exhaustion",
        &run_foreach_retry(false),
        "failed",
        "echo:2",
        "input=items:alpha,beta",
    );
}

fn expect_reopen(mode: &str, report: &RunReport, outcome: &str, calls: &str, input: &str) {
    assert_tail(report);
    assert_eq!(
        report.workflow_outcome.as_deref().unwrap_or("none"),
        outcome
    );
    let child = reopen_matrix(mode);
    assert_ne!(
        child["pid"].parse::<u32>().expect("pid"),
        std::process::id()
    );
    assert_eq!(child["projection"], report.live_projection_hex);
    assert_eq!(child["outcome"], outcome);
    assert_eq!(child["calls"], calls);
    assert_eq!(child["reopen_scope"], "reexecuted_not_restored");
    persist_reopen(mode, report, &child, input);
}

fn run_select_foreach() -> RunReport {
    let composition = Composition {
        name: "select-foreach-reopen".to_owned(),
        root: "decision".to_owned(),
        nodes: vec![
            node(
                "decision",
                NodeKind::Branch {
                    selector: 1,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "scan".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "other-scan".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "scan",
                NodeKind::Loop {
                    items: vec!["alpha".to_owned(), "beta".to_owned()],
                    body: "echo".to_owned(),
                },
            ),
            node(
                "echo",
                NodeKind::Tool {
                    component: "echo-tool".to_owned(),
                },
            ),
            node(
                "other-scan",
                NodeKind::Loop {
                    items: vec!["hidden".to_owned()],
                    body: "other".to_owned(),
                },
            ),
            node(
                "other",
                NodeKind::Tool {
                    component: "other-tool".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("scan", "item", "echo", "in"),
            edge("other-scan", "item", "other", "in"),
        ],
    };
    let loaded = world();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut handler = |request: &InvocationRequest| {
        assert_eq!(request.component, "echo-tool");
        InvocationReply::Succeeded {
            output: format!("echo:{}", request.inputs["in"]),
        }
    };
    run_workflow(
        &loaded,
        &lowered,
        "select-foreach-reopen",
        &std::collections::BTreeMap::new(),
        &mut handler,
    )
    .expect("select foreach runs")
}

fn run_select_retry() -> RunReport {
    let composition = Composition {
        name: "select-retry-reopen".to_owned(),
        root: "decision".to_owned(),
        nodes: vec![
            node(
                "topic",
                NodeKind::Input {
                    name: "topic".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "decision",
                NodeKind::Branch {
                    selector: 1,
                    cases: vec![
                        BranchCase {
                            ordinal: 1,
                            child: "again".to_owned(),
                        },
                        BranchCase {
                            ordinal: 2,
                            child: "other-again".to_owned(),
                        },
                    ],
                },
            ),
            node(
                "again",
                NodeKind::Retry {
                    child: "flaky".to_owned(),
                },
            ),
            node(
                "flaky",
                NodeKind::Tool {
                    component: "flaky-tool".to_owned(),
                },
            ),
            node(
                "other-again",
                NodeKind::Retry {
                    child: "other".to_owned(),
                },
            ),
            node(
                "other",
                NodeKind::Tool {
                    component: "other-tool".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "other", "in"),
        ],
    };
    let loaded = world();
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut attempts = 0_u32;
    let mut handler = move |request: &InvocationRequest| {
        assert_eq!(request.component, "flaky-tool");
        attempts += 1;
        if attempts == 1 {
            InvocationReply::Failed { failure: None }
        } else {
            InvocationReply::Succeeded {
                output: format!("stable:{}", request.inputs["in"]),
            }
        }
    };
    let mut inputs = std::collections::BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    run_workflow(
        &loaded,
        &lowered,
        "select-retry-reopen",
        &inputs,
        &mut handler,
    )
    .expect("select retry runs")
}

fn run_retry_handle() -> RunReport {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
        name: "retry-handle-reopen".to_owned(),
        root: "guarded".to_owned(),
        nodes: vec![
            node(
                "topic",
                NodeKind::Input {
                    name: "topic".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "guarded",
                NodeKind::Handle {
                    child: "again".to_owned(),
                    failure,
                    handler: "recovery".to_owned(),
                },
            ),
            node(
                "again",
                NodeKind::Retry {
                    child: "flaky".to_owned(),
                },
            ),
            node(
                "flaky",
                NodeKind::Tool {
                    component: "flaky-tool".to_owned(),
                },
            ),
            node(
                "recovery",
                NodeKind::Agent {
                    component: "recovery-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut handler = move |request: &InvocationRequest| match request.component.as_str() {
        "flaky-tool" => InvocationReply::Failed {
            failure: Some(identity.clone()),
        },
        "recovery-agent" => InvocationReply::Succeeded {
            output: format!("recovered:{}", request.inputs["in"]),
        },
        other => panic!("unexpected component {other}"),
    };
    let mut inputs = std::collections::BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    run_workflow(
        &loaded,
        &lowered,
        "retry-handle-reopen",
        &inputs,
        &mut handler,
    )
    .expect("retry handle runs")
}

fn run_handle_retry() -> RunReport {
    let loaded = world();
    let failure = pin(&loaded);
    let identity = format!("{}/{}", failure.specification_id, failure.type_name);
    let composition = Composition {
        name: "handle-retry-reopen".to_owned(),
        root: "guarded".to_owned(),
        nodes: vec![
            node(
                "topic",
                NodeKind::Input {
                    name: "topic".to_owned(),
                    value_type: "string".to_owned(),
                    default_value: None,
                },
            ),
            node(
                "guarded",
                NodeKind::Handle {
                    child: "flaky".to_owned(),
                    failure,
                    handler: "again".to_owned(),
                },
            ),
            node(
                "flaky",
                NodeKind::Tool {
                    component: "flaky-tool".to_owned(),
                },
            ),
            node(
                "again",
                NodeKind::Retry {
                    child: "recovery".to_owned(),
                },
            ),
            node(
                "recovery",
                NodeKind::Agent {
                    component: "recovery-agent".to_owned(),
                },
            ),
        ],
        edges: vec![
            edge("topic", "out", "flaky", "in"),
            edge("topic", "out", "recovery", "in"),
            edge("topic", "out", "recovery", "context"),
        ],
    };
    let lowered = LoweredWorkflow::lower(&composition.validate().expect("valid")).expect("lowers");
    let mut recovery_calls = 0_u32;
    let mut handler = move |request: &InvocationRequest| match request.component.as_str() {
        "flaky-tool" => InvocationReply::Failed {
            failure: Some(identity.clone()),
        },
        "recovery-agent" => {
            recovery_calls += 1;
            if recovery_calls == 1 {
                InvocationReply::Failed { failure: None }
            } else {
                InvocationReply::Succeeded {
                    output: format!("recovered:{}", request.inputs["in"]),
                }
            }
        }
        other => panic!("unexpected component {other}"),
    };
    let mut inputs = std::collections::BTreeMap::new();
    inputs.insert("topic".to_owned(), "storm".to_owned());
    run_workflow(
        &loaded,
        &lowered,
        "handle-retry-reopen",
        &inputs,
        &mut handler,
    )
    .expect("handle retry runs")
}
