//! P36 cross-process disk-head CAS, replay and controlled termination
//! evidence (AF-PHASE-P36-EXECUTION@1 §8; DH-12/DH-13, TI-10/TI-11).
//!
//! Every writer here is a genuinely independent `p36-tx-child` process with
//! its own store handle, kernel guard and memory. No state is shared in
//! process: the second process can only know the disk head through the
//! authoritative pointer read inside the commit path. The SIGKILL case is
//! process-lifecycle evidence, never power-loss evidence (DTI-046).

#[path = "p36_common/mod.rs"]
mod p36_common;

use p36_common::{OWNER, STORE, pointer_generation, sandbox, tx_child_exe};
use std::io::{BufRead, BufReader};
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Command, Stdio};

fn run_child(_run: &str, args: &[&str]) -> (i32, Vec<String>) {
    let output = Command::new(tx_child_exe())
        .args(args)
        .output()
        .expect("p36-tx-child runs");
    let lines = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    (output.status.code().unwrap_or(-1), lines)
}

fn commit_args<'a>(root: &'a str, tx: &'a str, label: &'a str, expected: &'a str) -> Vec<&'a str> {
    vec!["commit", root, STORE, OWNER, "1", tx, label, expected, "1"]
}

fn find(lines: &[String], prefix: &str) -> String {
    lines
        .iter()
        .find(|line| line.starts_with(prefix))
        .cloned()
        .unwrap_or_else(|| panic!("line {prefix} missing in {lines:?}"))
}

// PX-01: two independent processes chain commits through the disk head.
#[test]
fn px01_two_processes_chain_on_disk_head() {
    let root = sandbox("px01");
    let root = root.to_str().unwrap();
    let (rc1, out1) = run_child("px01", &commit_args(root, "tx-a", "px01-a", "none"));
    assert_eq!(rc1, 0, "{out1:?}");
    // P43: the child publishes genesis at gen 1; the first business fact is gen 2.
    assert!(find(&out1, "P36_COMMIT").contains("gen=2"));
    let (rc2, out2) = run_child("px01", &commit_args(root, "tx-b", "px01-b", "2"));
    assert_eq!(rc2, 0, "{out2:?}");
    assert!(find(&out2, "P36_COMMIT").contains("gen=3"));
    assert_eq!(pointer_generation(std::path::Path::new(root)), Some(3));
}

// DH-12: same transaction and same material from two processes returns the
// existing logical commit; the second process publishes nothing.
#[test]
fn px02_dh12_same_tx_same_material_replays_across_processes() {
    let root = sandbox("px02");
    let root = root.to_str().unwrap();
    let (_, out1) = run_child("px02", &commit_args(root, "tx-x", "px02-material", "none"));
    let first = find(&out1, "P36_COMMIT");
    let (rc2, out2) = run_child("px02", &commit_args(root, "tx-x", "px02-material", "2"));
    assert_eq!(rc2, 0, "{out2:?}");
    let second = find(&out2, "P36_COMMIT");
    assert!(second.contains("IDEMPOTENT_REPLAY_EXISTING_COMMIT"));
    assert!(second.contains("gen=2"));
    // The same receipt identity survives the process boundary.
    let receipt = |line: String| {
        line.split_whitespace()
            .find(|token| token.starts_with("receipt="))
            .unwrap()
            .to_string()
    };
    assert_eq!(receipt(first), receipt(second));
    assert_eq!(pointer_generation(std::path::Path::new(root)), Some(2));
}

// DH-13: same transaction with different material across processes conflicts.
#[test]
fn px03_dh13_same_tx_different_material_conflicts() {
    let root = sandbox("px03");
    let root = root.to_str().unwrap();
    let (rc1, _) = run_child("px03", &commit_args(root, "tx-y", "px03-a", "none"));
    assert_eq!(rc1, 0);
    let (rc2, out2) = run_child("px03", &commit_args(root, "tx-y", "px03-b", "2"));
    assert_eq!(rc2, 1);
    let error = find(&out2, "P36_ERROR");
    assert!(error.contains("DTI-010"), "{error}");
    assert_eq!(pointer_generation(std::path::Path::new(root)), Some(2));
}

// PX-04: a process that remembers an old expected revision is rejected by the
// authoritative disk head even though its own open was once current.
#[test]
fn px04_stale_expected_revision_rejected() {
    let root = sandbox("px04");
    let root = root.to_str().unwrap();
    run_child("px04", &commit_args(root, "tx-a", "px04-a", "none"));
    run_child("px04", &commit_args(root, "tx-b", "px04-b", "2"));
    // A third process presents the stale revision 1 after the head moved to 3.
    let (rc3, out3) = run_child("px04", &commit_args(root, "tx-c", "px04-c", "1"));
    assert_eq!(rc3, 1);
    let error = find(&out3, "P36_ERROR");
    assert!(error.contains("DTI-018"), "{error}");
    assert_eq!(pointer_generation(std::path::Path::new(root)), Some(3));
}

// PX-05: a process observing the current disk head starts a legal new
// transaction at the next generation.
#[test]
fn px05_current_revision_commits_next_generation() {
    let root = sandbox("px05");
    let root = root.to_str().unwrap();
    run_child("px05", &commit_args(root, "tx-a", "px05-a", "none"));
    run_child("px05", &commit_args(root, "tx-b", "px05-b", "2"));
    let (rc3, out3) = run_child("px05", &commit_args(root, "tx-c", "px05-c", "3"));
    assert_eq!(rc3, 0, "{out3:?}");
    assert!(find(&out3, "P36_COMMIT").contains("gen=4"));
}

// PX-06: durable queries distinguish found facts from history-unknown.
#[test]
fn px06_query_found_and_unknown() {
    let root = sandbox("px06");
    let root = root.to_str().unwrap();
    run_child("px06", &commit_args(root, "tx-q", "px06-q", "none"));
    let (rc, found) = run_child("px06", &["query", root, STORE, "tx-q"]);
    assert_eq!(rc, 0);
    assert!(find(&found, "P36_QUERY").contains("verdict=FOUND"));
    let (rc2, unknown) = run_child("px06", &["query", root, STORE, "tx-missing"]);
    assert_eq!(rc2, 0);
    assert!(find(&unknown, "P36_QUERY").contains("verdict=HISTORY_UNKNOWN"));
}

// PX-07: SIGKILL after the durable publication leaves a recoverable fact; a
// later process replays instead of creating a second protected fact.
#[test]
fn px07_sigkill_after_publish_is_recoverable_not_power_loss() {
    let root = sandbox("px07");
    let root = root.to_str().unwrap();
    let mut child = Command::new(tx_child_exe())
        .args([
            "commit-wait",
            root,
            STORE,
            OWNER,
            "1",
            "tx-killed",
            "px07-k",
            "none",
            "1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("commit-wait child spawns");
    let stdout = child.stdout.take().expect("stdout piped");
    let mut lines = BufReader::new(stdout);
    let mut commit_line = String::new();
    while lines.read_line(&mut commit_line).unwrap_or(0) > 0 {
        if commit_line.starts_with("P36_PUBLISHED") {
            break;
        }
        commit_line.clear();
    }
    assert!(commit_line.contains("P36_PUBLISHED"), "{commit_line}");
    child.kill().expect("controlled SIGKILL");
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(9), "child must die by SIGKILL");
    // A fresh process observes the durable fact and replays idempotently.
    let (rc, out) = run_child("px07", &commit_args(root, "tx-killed", "px07-k", "2"));
    assert_eq!(rc, 0, "{out:?}");
    let replay = find(&out, "P36_COMMIT");
    assert!(replay.contains("IDEMPOTENT_REPLAY_EXISTING_COMMIT"));
    assert!(replay.contains("gen=2"));
    assert_eq!(pointer_generation(std::path::Path::new(root)), Some(2));
}

// PX-08: the head subcommand reports recovery verdicts for empty and
// committed sandboxes without mutating anything.
#[test]
fn px08_head_reports_verdicts() {
    let root = sandbox("px08");
    let root_s = root.to_str().unwrap();
    // Prepare an empty sandbox first.
    std::fs::create_dir_all(root.join("tmp")).unwrap();
    let (rc0, out0) = run_child("px08", &["head", root_s, STORE]);
    assert_eq!(rc0, 0);
    assert!(find(&out0, "P36_HEAD").contains("NOT_COMMITTED"));
    run_child("px08", &commit_args(root_s, "tx-h", "px08-h", "none"));
    let (rc1, out1) = run_child("px08", &["head", root_s, STORE]);
    assert_eq!(rc1, 0);
    let head = find(&out1, "P36_HEAD");
    assert!(head.contains("DURABLE_COMMITTED_V1"));
    // The genesis proof is gen 1; the first business head is gen 2.
    assert!(head.contains("gen=2"));
}
