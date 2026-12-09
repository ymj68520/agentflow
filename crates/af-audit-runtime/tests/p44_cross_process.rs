//! P44 cross-process mutation boundary (AF-PHASE-P44-EXECUTION@1 §11).
//!
//! Independent processes exercise the full genesis -> handoff -> authority
//! commit -> maintenance -> reopen chain through the existing p42 supervisor
//! child, plus the P44 negative chain: a separate process cannot promote
//! fixture data, legacy guard-only commits stay closed, foreign handoffs fail
//! and maintenance never removes the generation-1 proof. Every case records
//! the §11.3 evidence fields. Controlled SIGKILL stays gated by
//! AF_P34_ENABLE_CRASH_EXPERIMENT and is reported NOT_RUN when disabled.

#[path = "p42_common/mod.rs"]
mod common;

use common::{
    STORE, fresh_sandbox, handoff_child_exe, initialize, legacy_v1_first_commit, pointer_generation,
};
use std::process::{Command, Stdio};

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split_whitespace()
        .find_map(|token| token.strip_prefix(&format!("{key}=")))
        .unwrap_or("")
}

fn invoke(args: &[&str]) -> (i32, String) {
    let output = Command::new(handoff_child_exe())
        .args(args)
        .output()
        .expect("handoff child runs");
    let line = String::from_utf8(output.stdout).expect("utf-8 child output");
    (output.status.code().unwrap_or(-1), line.trim().to_string())
}

// XP-01 (positive chain): five independent roles preserve one lineage.
#[test]
fn xp01_five_role_authority_chain() {
    let run = "p44-xp01";
    let root = fresh_sandbox(run);
    let root = root.to_str().unwrap();

    let (rc, line) = invoke(&["genesis", root, run]);
    assert_eq!(rc, 0, "{line}");
    assert_eq!(field(&line, "gen"), "1");

    let (rc, line) = invoke(&["handoff", root, run]);
    assert_eq!(rc, 0, "{line}");
    assert_eq!(field(&line, "head"), "1");

    let (rc, line) = invoke(&["commit", root, run, "tx-xp01", "business"]);
    assert_eq!(rc, 0, "{line}");
    assert_eq!(field(&line, "gen"), "2");

    let (rc, line) = invoke(&["gc", root, run]);
    assert_eq!(rc, 0, "{line}");
    assert_eq!(field(&line, "gen1_retained"), "true");

    let (rc, line) = invoke(&["reopen", root, run]);
    assert_eq!(rc, 0, "{line}");
    assert_eq!(field(&line, "head"), "2");

    let (rc, line) = invoke(&["replay-tx", root, run, "tx-xp01"]);
    assert_eq!(rc, 0, "{line}");
    assert_eq!(field(&line, "verdict"), "FOUND");
}

// XP-02: an independent process attempting the legacy V1 guard-only commit is
// rejected with GAV-001 and moves no pointer.
#[test]
fn xp02_independent_process_legacy_commit_closed() {
    let run = "p44-xp02";
    // An empty sandbox: the independent process reaches the retired guard
    // entry and is closed by GAV-001 with zero publication.
    let root = fresh_sandbox(run);
    let (rc, line) = invoke(&["legacy-v1", root.to_str().unwrap(), run, "tx-xp02"]);
    assert_eq!(rc, 1);
    assert!(line.contains("GAV-001"), "{line}");
    assert!(pointer_generation(&root).is_none());
}

// XP-03: a process presenting a foreign handoff material is rejected.
#[test]
fn xp03_foreign_handoff_rejected_in_process() {
    let run = "p44-xp03";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    // The child treats an expected rejected handoff as a successful negative
    // result: ExitCode::SUCCESS with the concrete GHV diagnostic on stdout.
    let (rc, line) = invoke(&[
        "wrong-handoff",
        root.to_str().unwrap(),
        run,
        "hostile-material",
    ]);
    assert_eq!(rc, 0, "{line}");
    assert!(line.contains("GHV-"), "{line}");
    assert_eq!(pointer_generation(&root), Some(1));
}

// XP-04: fixture material cannot be promoted by an independent process.
#[test]
fn xp04_fixture_not_promoted_across_process() {
    let run = "p44-xp04";
    let root = fresh_sandbox(run);
    let _ = legacy_v1_first_commit(&root, "tx-xp04-fixture");

    // The independent verifier process must refuse handoff and authority.
    let (rc, line) = invoke(&["handoff", root.to_str().unwrap(), run]);
    assert_eq!(rc, 1);
    assert!(line.contains("GHV-"), "{line}");
    let (rc, line) = invoke(&["replay-genesis", root.to_str().unwrap(), run]);
    assert_eq!(rc, 1, "{line}");
    assert!(line.contains("GHV-") || line.contains("GNV-"));
    // The fixture head stays at generation 1 and gains no business fact.
    assert_eq!(pointer_generation(&root), Some(1));
}

// XP-05: maintenance from an independent process keeps the genesis proof.
#[test]
fn xp05_process_gc_keeps_genesis_root() {
    let run = "p44-xp05";
    let root = fresh_sandbox(run);
    let root_str = root.to_str().unwrap();
    assert_eq!(invoke(&["genesis", root_str, run]).0, 0);
    assert_eq!(invoke(&["handoff", root_str, run]).0, 0);
    for index in 1..=3 {
        let tx = format!("tx-xp05-{index}");
        let (rc, line) = invoke(&["commit", root_str, run, &tx, "business"]);
        assert_eq!(rc, 0, "{line}");
    }
    let (rc, line) = invoke(&["gc", root_str, run]);
    assert_eq!(rc, 0, "{line}");
    assert_eq!(field(&line, "gen1_retained"), "true");
    assert!(root.join("generations/gen-1.snap").is_file());
}

// XP-06: a second genesis attempt by an independent process on the
// provisioned store fails closed.
#[test]
fn xp06_second_genesis_rejected_in_process() {
    let run = "p44-xp06";
    let root = fresh_sandbox(run);
    let root_str = root.to_str().unwrap();
    let (rc, line) = invoke(&["genesis", root_str, run]);
    assert_eq!(rc, 0, "{line}");
    let (rc, line) = invoke(&["genesis", root_str, run]);
    assert_eq!(rc, 1);
    assert!(line.contains("GNV-") || line.contains("GHV-"), "{line}");
}

// XP-07: controlled termination remains explicitly gated; without the crash
// experiment flag this reports NOT_RUN rather than faking a SIGKILL.
#[test]
fn xp07_sigkill_is_gated_and_reported_not_run() {
    if let Ok(_gate) = std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT") {
        eprintln!("P44_SIGKILL_EVIDENCE=GATED_EXPERIMENT_AVAILABLE");
    } else {
        // No child is killed: a cooperative hold-lock exits on stdin EOF.
        let run = "p44-xp07";
        let root = fresh_sandbox(run);
        initialize(run, &root);
        let mut child = Command::new(handoff_child_exe())
            .args(["hold-lock", root.to_str().unwrap(), run])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("hold-lock child spawns");
        // Cooperative EOF: never a kill(2).
        drop(child.stdin.take());
        let status = child.wait().expect("child reaped");
        assert!(status.success());
        eprintln!("P44_SIGKILL_EVIDENCE=NOT_RUN reason=AF_P34_ENABLE_CRASH_EXPERIMENT_unset");
    }
    assert_eq!(STORE, "p42-store");
}
