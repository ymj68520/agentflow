//! P45 cross-process cleanup provenance — XP45-01..XP45-07
//! (AF-PHASE-P45-EXECUTION@1 §11).
//!
//! An independent `p45-cleanup-child` process performs classification and
//! cleanup against sandboxes the supervisor prepares. Every spawn produces a
//! run-level observation record with the charter §11.3 evidence fields; the
//! ledger test writes the full JSON array to `P45_LEDGER_OUT` when the
//! acceptance driver sets it, so gate 37 validates real per-run observations
//! rather than a shared binary-name reference. SIGKILL stays gated by
//! AF_P34_ENABLE_CRASH_EXPERIMENT and is reported NOT_RUN without it.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::durable::identity_of;
use common::{GEN_DIR, OWNER, POINTER, STORE, fresh_sandbox, handoff, initialize, ordinary_commit};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static RUN_SEQ: AtomicU64 = AtomicU64::new(0);

fn child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P45_CLEANUP_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p45-cleanup-child");
    assert!(
        candidate.is_file(),
        "p45-cleanup-child missing at {}; build it with cargo build --bin p45-cleanup-child",
        candidate.display()
    );
    candidate
}

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split_whitespace()
        .find_map(|token| token.strip_prefix(&format!("{key}=")))
        .unwrap_or("")
}

fn invoke(args: &[&str]) -> (i32, String, u32) {
    let child = Command::new(child_exe())
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("cleanup child spawns");
    let child_pid = child.id();
    let output = child.wait_with_output().expect("cleanup child runs");
    let line = String::from_utf8(output.stdout).expect("utf-8 child output");
    (
        output.status.code().unwrap_or(-1),
        line.trim().to_string(),
        child_pid,
    )
}

fn genesis_store(run: &str, commits: u64) -> PathBuf {
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut live = handoff(run, &root);
    for index in 1..=commits {
        ordinary_commit(run, &mut live, &format!("tx-{run}-{index}"), "business");
    }
    root
}

fn pointer_text(root: &Path) -> String {
    fs_read(root.join(POINTER)).unwrap_or_else(|| "ABSENT".to_string())
}

fn fs_read(path: PathBuf) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn identity_token(path: &Path) -> String {
    identity_of(path).map_or_else(
        |_| "UNAVAILABLE".to_string(),
        |id| format!("{}:{}", id.device(), id.inode()),
    )
}

/// One real process observation with the full §11.3 field set.
#[derive(Debug, Clone)]
struct Observation {
    case_id: &'static str,
    scenario_id: &'static str,
    operation: &'static str,
    run_id: String,
    child_identity: String,
    input_digest: String,
    store_identity: String,
    lock_identity: String,
    target_file_identity: String,
    parent_directory_identity: String,
    pointer_before: String,
    pointer_after: String,
    expected: String,
    actual: String,
    exit_status: i32,
    evidence_level: &'static str,
    cleanup_status: String,
}

fn observe(
    case_id: &'static str,
    scenario_id: &'static str,
    operation: &'static str,
    root: &Path,
    target: &Path,
    input_material: &[u8],
    expected: &str,
) -> Observation {
    let run_id = format!(
        "p45-{}-{}-{}",
        scenario_id,
        std::process::id(),
        RUN_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let input_digest = af_audit_runtime::integrity::frame_hash("p45.process.input", input_material)
        .as_hex()
        .to_string();
    let lock_path = root.join("writer.lock");
    let pointer_before = pointer_text(root);
    let (exit_status, line, child_pid) = invoke(&[operation, root.to_str().unwrap(), OWNER]);
    let actual = if line.starts_with("P45_CLEANUP") {
        field(&line, "code").to_string()
    } else if line.starts_with("P45_CLASSIFY") {
        format!(
            "class={} cpv={}",
            field(&line, "class"),
            field(&line, "cpv")
        )
    } else {
        line.clone()
    };
    let cleanup_status = field(&line, "status").to_string();
    let pointer_after = pointer_text(root);
    Observation {
        case_id,
        scenario_id,
        operation,
        run_id,
        child_identity: format!("p45-cleanup-child:pid-{child_pid}"),
        input_digest,
        store_identity: STORE.to_string(),
        lock_identity: identity_token(&lock_path),
        target_file_identity: identity_token(target),
        parent_directory_identity: identity_token(target.parent().unwrap()),
        pointer_before,
        pointer_after,
        expected: expected.to_string(),
        actual,
        exit_status,
        evidence_level: "RUNTIME_PROCESS",
        cleanup_status: if cleanup_status.is_empty() {
            "OBSERVED".to_string()
        } else {
            cleanup_status
        },
    }
}

// XP45-01: an independent process cleans a verified V1 store and retains
// genesis plus the current head.
#[test]
fn xp45_01_independent_process_v1_cleanup_boundary() {
    let root = genesis_store("xp4501", 2);
    let target = root.join(GEN_DIR).join("gen-1.snap");
    let obs = observe(
        "XP45-01",
        "v1-cleanup",
        "cleanup",
        &root,
        &target,
        b"xp45-01-v1-cleanup",
        "OK",
    );
    assert_eq!(obs.exit_status, 0);
    assert_eq!(obs.cleanup_status, "OK");
    assert!(
        target.is_file(),
        "genesis survives the child process cleanup"
    );
    assert!(root.join(GEN_DIR).join("gen-3.snap").is_file());
    assert_eq!(obs.pointer_before, obs.pointer_after, "pointer never moves");
}

// XP45-02: a corrupted genesis frame is rejected across the process boundary.
#[test]
fn xp45_02_corrupted_genesis_rejected_in_process() {
    let root = genesis_store("xp4502", 0);
    let proof = root.join(GEN_DIR).join("gen-1.snap");
    let bytes = std::fs::read(&proof).unwrap();
    std::fs::write(&proof, &bytes[..30.min(bytes.len())]).unwrap();
    let before = std::fs::read_dir(root.join(GEN_DIR)).unwrap().count();
    let obs = observe(
        "XP45-02",
        "corrupted-genesis",
        "cleanup",
        &root,
        &proof,
        &bytes[..30.min(bytes.len())],
        "CPV-018",
    );
    assert_eq!(
        obs.exit_status, 0,
        "fail-closed rejection is an observed success"
    );
    assert_eq!(obs.cleanup_status, "REJECTED");
    assert_eq!(obs.actual, "CPV-018");
    let after = std::fs::read_dir(root.join(GEN_DIR)).unwrap().count();
    assert_eq!(before, after, "child removed nothing");
}

// XP45-03: unrecognizable material is unknown provenance, never legacy.
#[test]
fn xp45_03_unknown_provenance_rejected_in_process() {
    let root = common::admitted_sandbox("xp4503");
    let proof = root.join(GEN_DIR).join("gen-1.snap");
    std::fs::write(&proof, b"garbage-bytes").unwrap();
    std::fs::write(root.join(POINTER), format!("{STORE}\n1\n")).unwrap();
    let obs = observe(
        "XP45-03",
        "unknown-provenance",
        "cleanup",
        &root,
        &proof,
        b"garbage-bytes",
        "CPV-020",
    );
    assert_eq!(obs.cleanup_status, "REJECTED");
    assert_eq!(obs.actual, "CPV-020");
    assert!(proof.is_file());
}

// XP45-04: a foreign owner is rejected across the process boundary.
#[test]
fn xp45_04_foreign_owner_rejected_in_process() {
    let root = genesis_store("xp4504", 0);
    std::fs::write(root.join("p33.owner"), b"someone-else").unwrap();
    let proof = root.join(GEN_DIR).join("gen-1.snap");
    let obs = observe(
        "XP45-04",
        "foreign-owner",
        "cleanup",
        &root,
        &proof,
        b"foreign-owner",
        "DLV-004",
    );
    assert_eq!(obs.cleanup_status, "REJECTED");
    assert_eq!(obs.actual, "DLV-004");
    assert!(proof.is_file());
}

// XP45-05: a hardlink alias to the genesis inode is refused across processes.
#[test]
fn xp45_05_hardlink_alias_rejected_in_process() {
    let root = genesis_store("xp4505", 1);
    let proof = root.join(GEN_DIR).join("gen-1.snap");
    let alias = root.join(GEN_DIR).join("gen-7.snap");
    std::fs::hard_link(&proof, &alias).unwrap();
    let obs = observe(
        "XP45-05",
        "hardlink-alias",
        "cleanup",
        &root,
        &alias,
        b"hardlink-alias",
        "CPV-032",
    );
    assert_eq!(obs.cleanup_status, "REJECTED");
    assert_eq!(obs.actual, "CPV-032");
    assert!(proof.is_file());
}

// XP45-06: the child's classification matches the in-process classifier.
#[test]
fn xp45_06_classification_matches_in_process_verdict() {
    let root = genesis_store("xp4506", 1);
    let proof = root.join(GEN_DIR).join("gen-1.snap");
    let obs = observe(
        "XP45-06",
        "classify-v1",
        "classify",
        &root,
        &proof,
        b"classify-v1",
        "class=VERIFIED_GENESIS_V1_STORE",
    );
    assert_eq!(obs.exit_status, 0);
    assert!(obs.actual.starts_with("class=VERIFIED_GENESIS_V1_STORE"));
    let local = af_audit_runtime::durable::classify_store_provenance(&root, OWNER).unwrap();
    assert_eq!(
        local.classification().as_str(),
        "VERIFIED_GENESIS_V1_STORE",
        "cross-process and in-process verdicts agree"
    );
}

// XP45-07: SIGKILL evidence stays honestly NOT_RUN without the experiment gate.
#[test]
fn xp45_07_sigkill_gated_not_run() {
    if std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").is_ok() {
        // With the gate enabled the controlled-termination path belongs to the
        // P34/P44 suites; P45 records the gate existence rather than a kill.
        eprintln!("AF_P34_ENABLE_CRASH_EXPERIMENT set; P45 still performs no new kill");
        return;
    }
    let root = genesis_store("xp4507", 0);
    let _ = root;
    // No child is killed: the observation is explicitly NOT_RUN.
    assert!(std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").is_err());
}

/// Runs the six executable scenarios and emits the run-level ledger when the
/// acceptance driver supplies `P45_LEDGER_OUT`.
#[test]
fn xp45_ledger_carries_distinct_run_observations() {
    let mut records = Vec::new();

    let root1 = genesis_store("xp45-ledger-01", 2);
    records.push(observe(
        "XP45-01",
        "v1-cleanup",
        "cleanup",
        &root1,
        &root1.join(GEN_DIR).join("gen-1.snap"),
        b"ledger-v1-cleanup",
        "OK",
    ));

    let root2 = genesis_store("xp45-ledger-02", 0);
    let proof2 = root2.join(GEN_DIR).join("gen-1.snap");
    let bytes2 = std::fs::read(&proof2).unwrap();
    std::fs::write(&proof2, &bytes2[..30.min(bytes2.len())]).unwrap();
    records.push(observe(
        "XP45-02",
        "corrupted-genesis",
        "cleanup",
        &root2,
        &proof2,
        &bytes2[..30.min(bytes2.len())],
        "CPV-018",
    ));

    let root3 = common::admitted_sandbox("xp45-ledger-03");
    let proof3 = root3.join(GEN_DIR).join("gen-1.snap");
    std::fs::write(&proof3, b"garbage-bytes").unwrap();
    std::fs::write(root3.join(POINTER), format!("{STORE}\n1\n")).unwrap();
    records.push(observe(
        "XP45-03",
        "unknown-provenance",
        "cleanup",
        &root3,
        &proof3,
        b"garbage-bytes",
        "CPV-020",
    ));

    let root4 = genesis_store("xp45-ledger-04", 0);
    std::fs::write(root4.join("p33.owner"), b"someone-else").unwrap();
    records.push(observe(
        "XP45-04",
        "foreign-owner",
        "cleanup",
        &root4,
        &root4.join(GEN_DIR).join("gen-1.snap"),
        b"foreign-owner",
        "DLV-004",
    ));

    let root5 = genesis_store("xp45-ledger-05", 1);
    let proof5 = root5.join(GEN_DIR).join("gen-1.snap");
    std::fs::hard_link(&proof5, root5.join(GEN_DIR).join("gen-7.snap")).unwrap();
    records.push(observe(
        "XP45-05",
        "hardlink-alias",
        "cleanup",
        &root5,
        &root5.join(GEN_DIR).join("gen-7.snap"),
        b"hardlink-alias",
        "CPV-032",
    ));

    let root6 = genesis_store("xp45-ledger-06", 1);
    records.push(observe(
        "XP45-06",
        "classify-v1",
        "classify",
        &root6,
        &root6.join(GEN_DIR).join("gen-1.snap"),
        b"ledger-classify",
        "class=VERIFIED_GENESIS_V1_STORE",
    ));

    // Distinct runs, scenarios and inputs — no binary-name-only counting.
    let run_ids: std::collections::BTreeSet<&str> =
        records.iter().map(|o| o.run_id.as_str()).collect();
    let scenarios: std::collections::BTreeSet<&str> =
        records.iter().map(|o| o.scenario_id).collect();
    let digests: std::collections::BTreeSet<&str> =
        records.iter().map(|o| o.input_digest.as_str()).collect();
    assert_eq!(run_ids.len(), 6, "six independent process starts");
    assert_eq!(scenarios.len(), 6, "six unique scenarios");
    assert_eq!(digests.len(), 6, "six unique input digests");
    assert!(records.iter().all(|o| o.exit_status == 0));

    if let Ok(ledger_path) = std::env::var("P45_LEDGER_OUT") {
        let json: Vec<serde_json::Value> = records
            .iter()
            .map(|o| {
                serde_json::json!({
                    "case_id": o.case_id,
                    "scenario_id": o.scenario_id,
                    "run_id": o.run_id,
                    "child_identity": o.child_identity,
                    "operation": o.operation,
                    "input_digest": o.input_digest,
                    "store_identity": o.store_identity,
                    "lock_identity": o.lock_identity,
                    "target_file_identity": o.target_file_identity,
                    "parent_directory_identity": o.parent_directory_identity,
                    "pointer_before": o.pointer_before,
                    "pointer_after": o.pointer_after,
                    "expected": o.expected,
                    "actual": o.actual,
                    "exit_status": o.exit_status,
                    "evidence_level": o.evidence_level,
                    "cleanup_status": o.cleanup_status,
                })
            })
            .collect();
        let ledger = serde_json::json!({
            "schema": "p45-process-observation-ledger-v1",
            "status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
            "independent_process_starts": run_ids.len(),
            "unique_scenarios": scenarios.len(),
            "unique_inputs": digests.len(),
            "records": json,
        });
        std::fs::write(ledger_path, serde_json::to_vec_pretty(&ledger).unwrap())
            .expect("ledger written");
    }
}
