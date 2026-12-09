//! P38 cross-process reader/writer/GC coordination tests
//! (AF-PHASE-P38-EXECUTION@1 §7.4, sixteen scenarios).
//!
//! Every scenario runs the independent `p38-reader-child` binary as a real
//! process with piped stdin/stdout barriers; there are no sleeps or timing
//! assumptions. Controlled termination cases honor the inherited
//! `AF_P34_ENABLE_CRASH_EXPERIMENT=1` gate and skip honestly without it.

#[path = "p38_common/mod.rs"]
mod common;

use common::{
    OWNER, STORE, admit, any_line, authority, child_run, commit_distinct, crash_enabled,
    genesis_store, reader_child_exe, reap, run_gc, sandbox, spawn_holder,
};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, ChildStdin, Command, Stdio};

fn root_str(root: &std::path::Path) -> &str {
    root.to_str().unwrap()
}

/// Spawns a holder with both pipes retained for interactive commands.
fn spawn_session(
    root: &std::path::Path,
    scope: &str,
) -> (Child, ChildStdin, BufReader<std::process::ChildStdout>) {
    let mut child: Child = Command::new(reader_child_exe())
        .arg("shared-hold")
        .arg(root)
        .arg(STORE)
        .arg(OWNER)
        .arg(scope)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("session child spawns");
    let stdin = child.stdin.take().expect("stdin piped");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout piped"));
    let mut lines = stdout.by_ref().lines();
    let acquired = loop {
        let line = lines.next().expect("output").expect("line");
        if line.contains("P38_SHARED_ACQUIRED") || line.contains("P38_ERROR") {
            break line;
        }
    };
    assert!(acquired.contains("P38_SHARED_ACQUIRED"), "{acquired}");
    (child, stdin, stdout)
}

fn command_line(
    stdin: &mut ChildStdin,
    stdout: &mut BufReader<std::process::ChildStdout>,
    command: &str,
) -> String {
    writeln!(stdin, "{command}").unwrap();
    stdin.flush().unwrap();
    // The child may emit phase lines before its result line; read until a
    // non-PHASE answer arrives.
    loop {
        let mut line = String::new();
        stdout.read_line(&mut line).expect("child responds");
        let line = line.trim().to_string();
        if !line.starts_with("P38_PHASE") {
            return line;
        }
    }
}

// 1. Two independent reader processes acquire shared locks concurrently.
#[test]
fn xp01_two_reader_processes_coexist() {
    let root = sandbox("xp01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp01", 2);
    let mut holder_a = spawn_holder(&root, "xp01-a");
    let mut holder_b = spawn_holder(&root, "xp01-b");
    let (rc, lines) = child_run(&["exclusive-probe", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 1);
    assert!(any_line(&lines, "KERNEL_WRITER_LOCK_CONTENDED"));
    drop(holder_a.stdin.take());
    drop(holder_b.stdin.take());
    holder_a.wait().unwrap();
    holder_b.wait().unwrap();
}

// 2. A reader process blocks a writer process.
#[test]
fn xp02_reader_blocks_writer_process() {
    let root = sandbox("xp02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp02", 1);
    let holder = spawn_holder(&root, "xp02-reader");
    let (rc, lines) = child_run(&["exclusive-probe", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 1);
    assert!(any_line(&lines, "code=KLV-001"));
    reap(holder);
}

// 3. Two reader processes block a maintenance process.
#[test]
fn xp03_readers_block_maintenance_process() {
    let root = sandbox("xp03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp03", 3);
    let holder_a = spawn_holder(&root, "xp03-a");
    let holder_b = spawn_holder(&root, "xp03-b");
    let (rc, lines) = child_run(&["gc", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 1);
    assert!(any_line(&lines, "KLV-001"));
    assert!(common::generation_exists(&root, 1));
    reap(holder_a);
    reap(holder_b);
}

// 4. Releasing one reader while another stays keeps maintenance blocked.
#[test]
fn xp04_partial_reader_release_keeps_blocking() {
    let root = sandbox("xp04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp04", 2);
    let (mut child_a, mut stdin_a, mut stdout_a) = spawn_session(&root, "xp04-a");
    let holder_b = spawn_holder(&root, "xp04-b");
    let reply = command_line(&mut stdin_a, &mut stdout_a, "RELEASE");
    assert!(reply.contains("P38_RELEASED"));
    let (rc, lines) = child_run(&["exclusive-probe", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 1);
    assert!(any_line(&lines, "KERNEL_WRITER_LOCK_CONTENDED"));
    // Closing stdin ends the parked child; wait() would otherwise block.
    command_line(&mut stdin_a, &mut stdout_a, "QUIT");
    let status = child_a.wait().unwrap();
    assert!(status.success());
    reap(holder_b);
}

// 5. A reader process exiting normally frees the lock for a writer process.
#[test]
fn xp05_reader_exit_admits_writer() {
    let root = sandbox("xp05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp05", 1);
    let mut child = spawn_holder(&root, "xp05-reader");
    drop(child.stdin.take());
    let status = child.wait().unwrap();
    assert!(status.success());
    let (rc, lines) = child_run(&["exclusive-probe", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "KERNEL_WRITER_LOCK_ACQUIRED"));
}

// 6. Controlled SIGKILL of a reader process releases the shared lock.
#[test]
fn xp06_controlled_sigkill_releases_lock() {
    let root = sandbox("xp06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp06", 1);
    let mut child = spawn_holder(&root, "xp06-reader");
    if !crash_enabled() {
        eprintln!("xp06 skipped SIGKILL: AF_P34_ENABLE_CRASH_EXPERIMENT not set");
        reap(child);
        return;
    }
    child.kill().unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(9));
    let (rc, lines) = child_run(&["exclusive-probe", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "KERNEL_WRITER_LOCK_ACQUIRED"));
}

// 7. Maintenance is re-admitted as a process after a reader crash.
#[test]
fn xp07_gc_process_after_reader_crash() {
    let root = sandbox("xp07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp07", 3);
    let mut child = spawn_holder(&root, "xp07-reader");
    if !crash_enabled() {
        eprintln!("xp07 skipped SIGKILL: AF_P34_ENABLE_CRASH_EXPERIMENT not set");
        reap(child);
        return;
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let (rc, lines) = child_run(&["gc", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "outcome=MAINTENANCE_COMPLETED"));
}

// 8. A duplicated descriptor keeps the lock alive across the original close.
#[test]
fn xp08_duplicated_descriptor_lifecycle() {
    let root = sandbox("xp08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp08", 1);
    let (rc, lines) = child_run(&["dup-hold", root_str(&root)]);
    assert_eq!(rc, 0);
    assert!(any_line(
        &lines,
        "shared_lock_retained_after_original_close=true"
    ));
    assert!(any_line(
        &lines,
        "lock_released_after_all_descriptors_close=true"
    ));
}

// 9. Reader and writer on different lock inodes are independent domains.
#[test]
fn xp09_foreign_lock_domain_is_independent() {
    let root_a = sandbox("xp09-a");
    let root_b = sandbox("xp09-b");
    let mut store = genesis_store(&root_a);
    commit_distinct(&mut store, &root_a, "xp09", 1);
    let _foreign_store = admit(&root_b);
    let holder_b = spawn_holder(&root_b, "xp09-foreign");
    // Store A is unaffected by a reader on store B's lock object.
    let (rc, lines) = child_run(&["exclusive-probe", root_str(&root_a), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "KERNEL_WRITER_LOCK_ACQUIRED"));
    let (rc, lines) = child_run(&["classify", root_str(&root_a), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "MAINTENANCE_ACCESS_QUIESCENT"));
    reap(holder_b);
}

// 10. Deterministic simultaneous entry: GC first blocked, then admitted after
// the reader releases.
#[test]
fn xp10_gc_blocked_then_admitted_in_one_sequence() {
    let root = sandbox("xp10");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp10", 3);
    let (mut child, mut stdin, mut stdout) = spawn_session(&root, "xp10-reader");
    let (rc, lines) = child_run(&["gc", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 1);
    assert!(any_line(&lines, "KLV-001"));
    let reply = command_line(&mut stdin, &mut stdout, "QUIT");
    assert!(reply.contains("P38_BYE"));
    child.wait().unwrap();
    let (rc, lines) = child_run(&["gc", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "outcome=MAINTENANCE_COMPLETED"));
}

// 11. After GC a reader process reads the surviving current head.
#[test]
fn xp11_reader_head_after_gc() {
    let root = sandbox("xp11");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp11", 3);
    run_gc(&root);
    let (rc, lines) = child_run(&["head", root_str(&root), STORE, OWNER, "xp11-reader"]);
    assert_eq!(rc, 0);
    // Three business facts on top of the permanent genesis root -> head gen 4.
    assert!(any_line(&lines, "P38_HEAD gen=4"));
    assert!(any_line(&lines, "current=true"));
}

// 12. After GC a reader process cannot reopen a reclaimed generation.
#[test]
fn xp12_reader_old_generation_unavailable_after_gc() {
    let root = sandbox("xp12");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp12", 3);
    run_gc(&root);
    let (rc, lines) = child_run(&[
        "read-gen",
        root_str(&root),
        STORE,
        OWNER,
        "xp12-reader",
        "2",
    ]);
    assert_eq!(rc, 1);
    assert!(any_line(&lines, "code=RQV-022"));
}

// 13. Historical transaction receipts stay queryable after GC.
#[test]
fn xp13_historical_receipt_query_after_gc() {
    let root = sandbox("xp13");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "xp13", 3);
    run_gc(&root);
    let (rc, lines) = child_run(&[
        "query",
        root_str(&root),
        STORE,
        OWNER,
        "xp13-reader",
        identities[0].as_str(),
    ]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "verdict=FOUND"));
}

// 14. An unknown identity stays explicitly unknown after GC.
#[test]
fn xp14_unknown_identity_stays_unknown() {
    let root = sandbox("xp14");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp14", 2);
    run_gc(&root);
    let (rc, lines) = child_run(&[
        "query",
        root_str(&root),
        STORE,
        OWNER,
        "xp14-reader",
        "tx-never-seen",
    ]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "verdict=HISTORY_UNKNOWN"));
}

// 15. Replay idempotency and conflict rejection survive reader-blocked GC.
#[test]
fn xp15_replay_and_conflict_preserved() {
    let root = sandbox("xp15");
    let mut store = genesis_store(&root);
    let (_, identities) = commit_distinct(&mut store, &root, "xp15", 2);
    // A reader blocks maintenance, then leaves; GC completes.
    {
        let mut holder = spawn_holder(&root, "xp15-reader");
        let (rc, _) = child_run(&["gc", root_str(&root), STORE, OWNER]);
        assert_eq!(rc, 1);
        // Close stdin and wait for the child's descriptor close to release
        // the kernel lock before the in-process GC tries to acquire it.
        drop(holder.stdin.take());
        let status = holder.wait().unwrap();
        assert!(status.success());
    }
    run_gc(&root);
    let g = common::writer_guard(&root, "xp15-replay", 1);
    let same_material = common::empty_state("xp15-material-1");
    let replay = store
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &same_material,
            &identities[0],
            None,
            1,
        )
        .unwrap();
    assert_eq!(replay.outcome.as_str(), "IDEMPOTENT_REPLAY_EXISTING_COMMIT");
    let different = common::empty_state("xp15-conflict-material");
    let conflict = store
        .commit_with_local_store_authority(
            &authority(&root),
            &g,
            &different,
            &identities[0],
            None,
            1,
        )
        .unwrap_err();
    assert_eq!(conflict.code(), "DTI-010");
}

// 16. Final cleanup state: no temp candidates and a quiescent classification.
#[test]
fn xp16_final_sandbox_is_clean_and_quiescent() {
    let root = sandbox("xp16");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "xp16", 3);
    run_gc(&root);
    let tmp_entries = std::fs::read_dir(root.join("tmp")).unwrap().count();
    assert_eq!(tmp_entries, 0);
    let (rc, lines) = child_run(&["classify", root_str(&root), STORE, OWNER]);
    assert_eq!(rc, 0);
    assert!(any_line(&lines, "MAINTENANCE_ACCESS_QUIESCENT"));
    af_audit_runtime::durable::safe_cleanup(&root, OWNER).expect("owned cleanup");
    // P44 (DL-01/DL-02): owned cleanup on a V1 genesis-lineage store preserves
    // the permanent generation-1 proof and the current pointer-referenced
    // head; only owned superseded material is removable. The quiescent state
    // is "clean of removable material", not an empty generations directory.
    let generations = root.join("generations");
    let remaining: Vec<String> = std::fs::read_dir(&generations)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        remaining.contains(&"gen-1.snap".to_string()),
        "genesis proof preserved"
    );
    let head = common::pointer_generation(&root).expect("pointer still present");
    assert!(
        remaining.contains(&format!("gen-{head}.snap")),
        "current head {head} preserved; remaining={remaining:?}"
    );
    assert!(
        remaining
            .iter()
            .all(|name| name == "gen-1.snap" || name == &format!("gen-{head}.snap")),
        "no unclassified file survives cleanup: {remaining:?}"
    );
}
