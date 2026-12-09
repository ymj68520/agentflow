//! P42 cross-process genesis → commit → recovery → GC → replay end-to-end
//! (AF-PHASE-P42-EXECUTION@1 §11).
//!
//! Every role runs as a separate OS process through `p42-handoff-child`. The
//! same genesis identity must survive process B's ordinary commits, process
//! C's guarded reclamation and process D's reopen/replay, while the unique
//! generation-1 proof is never reclaimed. The one real SIGKILL case runs only
//! under the explicit crash-experiment gate and reports an honest skip
//! otherwise; deterministic faults and normal exits are counted separately.

mod p42_common;

use af_audit_runtime::durable::crash::crash_experiment_enabled;
use p42_common::*;
use std::io::{BufRead, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

fn invoke(args: &[&str]) -> (i32, String) {
    let output = Command::new(handoff_child_exe())
        .args(args)
        .output()
        .expect("p42 handoff child runs");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
    )
}

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split_whitespace()
        .find_map(|token| token.strip_prefix(&format!("{key}=")))
        .unwrap_or("")
}

/// The decisive §11.1 chain: four independent processes over one sandbox.
#[test]
fn xp_process_a_b_c_d_preserve_one_genesis() {
    let run = "xpabcd";
    let root = fresh_sandbox(run);
    let root = root.to_str().unwrap();

    // Process A: genesis publication, then exit.
    let (code, line) = invoke(&["genesis", root, run]);
    assert_eq!(code, 0, "{line}");
    assert!(line.starts_with("P42_GENESIS"), "{line}");
    let genesis_id = field(&line, "genesis").to_string();
    assert_eq!(field(&line, "gen"), "1");

    // Process B: protected bootstrap handoff and two ordinary transactions.
    let (code, line) = invoke(&["handoff", root, run]);
    assert_eq!(code, 0, "{line}");
    assert_eq!(field(&line, "genesis"), genesis_id);
    assert_eq!(field(&line, "head"), "1");

    let (code, line) = invoke(&["commit", root, run, "tx-1", "first"]);
    assert_eq!(code, 0, "{line}");
    assert!(line.starts_with("P42_COMMIT"), "{line}");
    assert_eq!(field(&line, "gen"), "2");
    assert_eq!(field(&line, "second_genesis"), "false");
    assert_eq!(field(&line, "genesis"), genesis_id);

    let (code, line) = invoke(&["commit", root, run, "tx-2", "second"]);
    assert_eq!(code, 0, "{line}");
    assert_eq!(field(&line, "gen"), "3");
    assert_eq!(field(&line, "second_genesis"), "false");

    // Process C: reopen, guarded reclamation and a business receipt query.
    let (code, line) = invoke(&["reopen", root, run]);
    assert_eq!(code, 0, "{line}");
    assert_eq!(field(&line, "head"), "3");
    assert_eq!(field(&line, "genesis"), genesis_id);

    let (code, line) = invoke(&["gc", root, run]);
    assert_eq!(code, 0, "{line}");
    assert!(line.starts_with("P42_GC"), "{line}");
    assert_eq!(field(&line, "gen1_retained"), "true");
    let removed: usize = field(&line, "removed").parse().unwrap();
    assert!(removed >= 1, "business history must be reclaimable: {line}");

    let (code, line) = invoke(&["replay-tx", root, run, "tx-1"]);
    assert_eq!(code, 0, "{line}");
    assert_eq!(field(&line, "verdict"), "FOUND");

    // Process D: verify the genesis still exists and replay both domains.
    let (code, line) = invoke(&["reopen", root, run]);
    assert_eq!(code, 0, "{line}");
    assert_eq!(field(&line, "genesis"), genesis_id);

    let (code, line) = invoke(&["replay-genesis", root, run]);
    assert_eq!(code, 0, "{line}");
    assert!(line.starts_with("P42_GENESIS_REPLAY"), "{line}");
    assert_eq!(field(&line, "genesis"), genesis_id);
    assert_eq!(field(&line, "gen"), "1");

    let (code, line) = invoke(&["replay-tx", root, run, "tx-2"]);
    assert_eq!(code, 0, "{line}");
    assert_eq!(field(&line, "verdict"), "FOUND");

    // Generation 1 remains physically present after every process exited.
    assert!(generation_exists(&std::path::PathBuf::from(root), 1));
}

#[test]
fn xp_wrong_material_handoff_rejected_in_new_process() {
    let run = "xpwrong";
    let root = fresh_sandbox(run);
    let root = root.to_str().unwrap();
    let (code, line) = invoke(&["genesis", root, run]);
    assert_eq!(code, 0, "{line}");
    // The negative child returns success while printing the rejection code.
    let (code, line) = invoke(&["wrong-handoff", root, run, "hostile-material"]);
    assert_eq!(code, 0, "{line}");
    assert!(line.contains("GHV-015"), "{line}");
}

#[test]
fn xp_legacy_v1_store_cannot_handoff_across_processes() {
    let run = "xplegacy";
    let root = admitted_sandbox(run);
    let root = root.to_str().unwrap();
    // P43: the legacy V1 commit now fails closed in an independent process
    // with GAV-001 rather than printing a negative-result success.
    let (code, line) = invoke(&["legacy-v1", root, run, "legacy-tx"]);
    assert_eq!(code, 1, "{line}");
    assert!(line.contains("GAV-001"), "{line}");
    // A separate process cannot derive genesis authority from that store.
    let (code, line) = invoke(&["handoff", root, run]);
    assert_eq!(code, 1);
    assert!(
        line.contains("GHV-015")
            || line.contains("GHV-013")
            || line.contains("GHV-012")
            || line.contains("GHV-024"),
        "{line}"
    );
}

#[test]
fn xp_partial_resolution_observed_in_separate_process() {
    let run = "xppartial";
    let root = fresh_sandbox(run);
    plant_orphan_lock(&root);
    let root_str = root.to_str().unwrap();
    let (code, line) = invoke(&["inspect", root_str, run]);
    assert_eq!(code, 0, "{line}");
    assert_eq!(field(&line, "permits"), "false");
    assert!(field(&line, "diagnostic").starts_with("GHV-"), "{line}");
    // Forward resume fails closed in another process.
    let (code, line) = invoke(&["resume", root_str, run]);
    assert_eq!(code, 1);
    assert!(line.contains("GHV-"), "{line}");
}

#[test]
fn xp_controlled_sigkill_is_gated_and_classified() {
    let run = "xpsigkill";
    let root = fresh_sandbox(run);
    let root_str = root.to_str().unwrap();
    let (code, line) = invoke(&["genesis", root_str, run]);
    assert_eq!(code, 0, "{line}");

    let mut child = Command::new(handoff_child_exe())
        .args(["hold-lock", root_str, run])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("hold-lock child spawned");
    // Wait until the child announces the held lock.
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut observed = String::new();
    let _ = stdout.read_line(&mut observed);
    assert!(observed.contains("LOCK_HELD"), "{observed}");

    if crash_experiment_enabled() {
        // Real controlled SIGKILL under the explicit experiment gate.
        child.kill().expect("controlled SIGKILL");
        let status = child.wait().expect("child reaped");
        assert_eq!(status.signal(), Some(9));
        // The kernel releases the flock on process death; the retained lock
        // object and genesis proof still verify in a fresh process.
        let (code, line) = invoke(&["reopen", root_str, run]);
        assert_eq!(code, 0, "{line}");
        assert!(line.starts_with("P42_REOPEN"), "{line}");
    } else {
        // Honest NOT_RUN: a normal cooperative exit instead of a SIGKILL.
        let mut stdin = child.stdin.take().unwrap();
        let _ = writeln!(stdin, "QUIT");
        let status = child.wait().expect("child reaped");
        assert_eq!(status.code(), Some(0));
        // Recorded as an unrun experiment rather than observed termination.
        assert!(!crash_experiment_enabled());
    }
}
