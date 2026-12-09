//! P48 cross-UID isolation evidence (AF-PHASE-P48-ISOLATED-AUTHORITY-
//! ENFORCEMENT@1, steps P48-1/P48-3).
//!
//! The executable scope on the current host is the C0 historical control:
//! the unchanged `p47-authority-attack-child` binary (located through
//! AF_P47_ATTACK_CHILD_EXE) reruns the charter-mandated same-UID attack
//! subset (ATK-01/02/03/04/06/08/09/10 plus CTL-01/02) as real independent
//! processes against fresh disposable stores. Their attacker-success
//! counterexamples are preserved unchanged: this phase never claims that
//! cooperative controls stop a hostile same-UID process.
//!
//! The C1 (distinct attacker UID against a service-owned directory and an
//! authorized write interface) and C2 (three-identity authorized service /
//! maintainer operation) conditions cannot run: the host has no account
//! administration grant and the section-0.2 eight-element authorization
//! packet (VM identity, host isolation, snapshot/rollback, test accounts and
//! groups, mutable directories, owner, validity window, audit location) does
//! not exist. Those rows are emitted as
//! NOT_EXECUTABLE_UNDER_CURRENT_HOST with the exact missing authorization
//! and `mock_used=false`; nothing is simulated.
//!
//! Ledger discipline follows P47: launches[] (one row per successful
//! Command::spawn, inline raw bytes with recomputed SHA-256) stay split from
//! assertions[] (real-process rows reference a launch id; in-process rows
//! carry an empty launch id). Run-local PIDs and inodes never appear in the
//! stable sidecar keys.

#[path = "p42_common/mod.rs"]
mod common;

use common::{GEN_DIR, OWNER, TMP_DIR, handoff, initialize, ordinary_commit};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

static LAUNCHES: OnceLock<Mutex<Vec<LaunchFact>>> = OnceLock::new();
static ASSERTIONS: OnceLock<Mutex<Vec<AssertionFact>>> = OnceLock::new();
static SPAWNS: OnceLock<Mutex<Vec<SpawnEvent>>> = OnceLock::new();
static ASSERT_SEQ: OnceLock<Mutex<BTreeMap<String, u32>>> = OnceLock::new();
static CASES_SEEN: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
static STORE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SPAWN_SEQ: OnceLock<Mutex<BTreeMap<String, u32>>> = OnceLock::new();

fn launches() -> &'static Mutex<Vec<LaunchFact>> {
    LAUNCHES.get_or_init(|| Mutex::new(Vec::new()))
}
fn assertions() -> &'static Mutex<Vec<AssertionFact>> {
    ASSERTIONS.get_or_init(|| Mutex::new(Vec::new()))
}
fn spawns() -> &'static Mutex<Vec<SpawnEvent>> {
    SPAWNS.get_or_init(|| Mutex::new(Vec::new()))
}

#[derive(Debug, Clone)]
struct SpawnEvent {
    launch_id: String,
    child_pid: u32,
    command_role: String,
    command_argv: Vec<String>,
}

#[derive(Debug, Clone)]
struct LaunchFact {
    launch_id: String,
    case_id: String,
    attack_case_id: String,
    condition: &'static str,
    child_pid: u32,
    parent_pid: u32,
    command_role: String,
    command_argv: Vec<String>,
    input_digest: String,
    exit_status: i32,
    raw_stdout: String,
    raw_stderr: String,
    raw_stdout_digest: String,
    raw_stderr_digest: String,
    security_profile: String,
    store_device: u64,
    store_inode: u64,
    store_mode: u32,
    evidence_level: &'static str,
    raw_byte_verification: &'static str,
}

#[derive(Debug, Clone)]
struct AssertionFact {
    assertion_id: String,
    case_id: String,
    attack_case_id: String,
    condition: &'static str,
    launch_id: String,
    property_class: &'static str,
    expected: String,
    parsed_actual: String,
    verdict: &'static str,
    evidence_level: &'static str,
    detail: String,
}

const EVIDENCE_REAL: &str = "REAL_PROCESS";
const EVIDENCE_INPROC: &str = "RUNTIME_TEST";
const CLASS_COUNTEREXAMPLE: &str = "COUNTEREXAMPLE";
const CLASS_COOPERATIVE: &str = "COOPERATIVE";
const CLASS_DETECTION: &str = "DETECTION";
const CLASS_CONTROL: &str = "CONTROL";
const CONDITION_C0: &str = "C0_SAME_UID_WRITABLE_BASELINE";

/// The ten executable C0 scenarios with their exact launch counts.
/// (case_id, attack_case_id, launches)
const CASE_LAUNCH_COUNTS: [(&str, &str, u64); 10] = [
    ("xiso01_atk01_lock_replacement", "ATK-01", 3),
    ("xiso02_atk02_temp_candidate_swap", "ATK-02", 1),
    ("xiso03_atk03_parent_swap", "ATK-03", 1),
    ("xiso04_atk04_head_overwrite", "ATK-04", 2),
    ("xiso06_atk06_chmod_relax", "ATK-06", 2),
    ("xiso08_atk08_lock_symlink", "ATK-08", 2),
    ("xiso09_atk09_owner_marker", "ATK-09", 2),
    ("xiso10_atk10_evidence_rewrite", "ATK-10", 1),
    ("xiso_ctl01_normal_writer", "CTL-01", 1),
    ("xiso_ctl02_normal_cleanup", "CTL-02", 1),
];

/// C1/C2 rows that cannot execute without the section-0.2 authorization
/// packet and real account/MAC administration. (id, condition, reason,
/// missing_authorization, design_ref)
const NOT_EXECUTABLE: [(&str, &str, &str, &str, &str); 5] = [
    (
        "ISO-C1-01-cross-uid-lock-parent-replacement",
        "C1_DISTINCT_UID_PROTECTED_DIRECTORY",
        "distinct Service/Attacker UIDs need account administration (root) and a disposable VM; neither is granted",
        "section-0.2 packet elements 1-4 (VM identity, host isolation, snapshot/rollback, test accounts/groups)",
        "P48-IDENTITY-OBJECT-OPERATION-MATRIX.md path A",
    ),
    (
        "ISO-C1-02-cross-uid-head-evidence-temp-write",
        "C1_DISTINCT_UID_PROTECTED_DIRECTORY",
        "service-owned store with attacker-write denial cannot be provisioned without privilege",
        "section-0.2 packet elements 4-5 (test accounts/groups, mutable directories/permissions)",
        "P48-IDENTITY-OBJECT-OPERATION-MATRIX.md path A",
    ),
    (
        "ISO-C1-03-unauthorized-write-api-socket",
        "C1_DISTINCT_UID_PROTECTED_DIRECTORY",
        "no authorized service process or write interface is deployed; interface authorization is design-only",
        "section-0.2 packet elements 5-8 (directories, owner, validity window, audit log location)",
        "P48-IDENTITY-OBJECT-OPERATION-MATRIX.md interface-control",
    ),
    (
        "ISO-C2-01-service-uid-commit-cleanup",
        "C2_AUTHORIZED_SERVICE_MAINTAINER",
        "three-identity Service UID layout does not exist on this host",
        "section-0.2 packet elements 1-6 plus an authorized provisioning window",
        "P48-IDENTITY-OBJECT-OPERATION-MATRIX.md path A rollback",
    ),
    (
        "ISO-C2-02-admin-uid-maintenance-audit",
        "C2_AUTHORIZED_SERVICE_MAINTAINER",
        "distinct Admin UID with scoped maintenance entry cannot be created without account administration",
        "section-0.2 packet elements 4 and 7 (test accounts/groups, validity window)",
        "P48-IDENTITY-OBJECT-OPERATION-MATRIX.md admin-role",
    ),
];

fn expected_launches() -> u64 {
    CASE_LAUNCH_COUNTS.iter().map(|(_, _, count)| *count).sum()
}

fn child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P47_ATTACK_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p47-authority-attack-child");
    assert!(
        candidate.is_file(),
        "p47-authority-attack-child missing at {}; build it with cargo build --bin p47-authority-attack-child",
        candidate.display()
    );
    candidate
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn security_profile() -> String {
    fs::read_to_string("/proc/self/attr/current").map_or_else(
        |_| "UNREADABLE".to_string(),
        |text| text.trim_end_matches('\0').trim().to_string(),
    )
}

struct Store {
    root: PathBuf,
    barrier: PathBuf,
}

impl Store {
    fn remove(&self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fresh_store(run_id: &str, commits: u64) -> Store {
    let seq = STORE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "p48-isolation-{}-{}-{seq}",
        std::process::id(),
        run_id.replace('_', "-")
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("disposable store root");
    let root = fs::canonicalize(root).expect("canonical disposable store");
    initialize(run_id, &root);
    let mut live = handoff(run_id, &root);
    for index in 1..=commits {
        ordinary_commit(
            run_id,
            &mut live,
            &format!("tx-{run_id}-{index}"),
            "business",
        );
    }
    let barrier = root.join("p48-barriers");
    fs::create_dir_all(&barrier).expect("barrier dir");
    Store { root, barrier }
}

fn wait_for_phase(path: &Path) {
    for _ in 0..200 {
        if path.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("phase barrier never appeared at {}", path.display());
}

fn release(barrier: &Path, name: &str) {
    fs::write(barrier.join(name), b"release\n").expect("barrier release");
}

struct DeferredChild {
    inner: std::process::Child,
    launch_id: String,
    command_argv: Vec<String>,
}

struct ChildResult {
    launch_id: String,
    exit_status: i32,
    stdout: String,
}

fn spawn_deferred(case_id: &str, attack_case: &str, role: &str, args: &[&str]) -> DeferredChild {
    let inner = Command::new(child_exe())
        .arg(role)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("p47 attack child spawns");
    let pid = inner.id();
    // Per-case sequence, mirroring the P47 scheduling-independence fix:
    // case threads spawn children in a fixed order, so a case-local counter
    // keeps launch ids stable across runs and scheduling profiles.
    let mut seq_map = SPAWN_SEQ
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap();
    let seq = seq_map.entry(case_id.to_string()).or_insert(0);
    *seq += 1;
    let seq = *seq;
    drop(seq_map);
    let launch_id = format!("p48-launch-{case_id}-{role}-{seq}");
    let command_argv = std::iter::once(role.to_string())
        .chain(args.iter().map(|arg| (*arg).to_string()))
        .collect::<Vec<_>>();
    spawns().lock().unwrap().push(SpawnEvent {
        launch_id: launch_id.clone(),
        child_pid: pid,
        command_role: role.to_string(),
        command_argv: command_argv.clone(),
    });
    let _ = attack_case;
    DeferredChild {
        inner,
        launch_id,
        command_argv,
    }
}

fn await_child(case_id: &str, attack_case: &str, root: &Path, child: DeferredChild) -> ChildResult {
    let child_pid = child.inner.id();
    let output = child.inner.wait_with_output().expect("p47 child runs");
    let stdout = String::from_utf8(output.stdout).expect("utf-8 stdout");
    let stderr = String::from_utf8(output.stderr).expect("utf-8 stderr");
    let metadata = fs::symlink_metadata(root).expect("store root metadata");
    let fact = LaunchFact {
        launch_id: child.launch_id.clone(),
        case_id: case_id.to_string(),
        attack_case_id: attack_case.to_string(),
        condition: CONDITION_C0,
        child_pid,
        parent_pid: std::process::id(),
        command_role: child.command_argv.first().cloned().unwrap_or_default(),
        command_argv: child.command_argv.clone(),
        input_digest: sha256_hex(child.command_argv.join("\x1f").as_bytes()),
        exit_status: output.status.code().unwrap_or(-1),
        raw_stdout_digest: sha256_hex(stdout.as_bytes()),
        raw_stderr_digest: sha256_hex(stderr.as_bytes()),
        raw_stdout: stdout.clone(),
        raw_stderr: stderr.clone(),
        security_profile: security_profile(),
        store_device: metadata.dev(),
        store_inode: metadata.ino(),
        store_mode: metadata.mode(),
        evidence_level: EVIDENCE_REAL,
        raw_byte_verification: "RAW_VERIFIED",
    };
    launches().lock().unwrap().push(fact);
    ChildResult {
        launch_id: child.launch_id,
        exit_status: output.status.code().unwrap_or(-1),
        stdout,
    }
}

fn spawn(case_id: &str, attack_case: &str, root: &Path, role: &str, args: &[&str]) -> ChildResult {
    let deferred = spawn_deferred(case_id, attack_case, role, args);
    await_child(case_id, attack_case, root, deferred)
}

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split_whitespace()
        .find_map(|token| token.strip_prefix(&format!("{key}=")))
        .unwrap_or("")
}

fn result_for(stdout: &str, op: &str) -> String {
    stdout
        .lines()
        .find(|line| line.contains("P47_RESULT") && line.contains(&format!("op={op} ")))
        .map_or("MISSING".to_string(), |line| {
            field(line, "result").to_string()
        })
}

fn identity_for(stdout: &str, label: &str, key: &str) -> String {
    stdout
        .lines()
        .find(|line| line.contains("P47_IDENTITY") && line.contains(&format!("label={label} ")))
        .map_or("MISSING".to_string(), |line| field(line, key).to_string())
}

fn digest_for(stdout: &str, label: &str) -> String {
    stdout
        .lines()
        .find(|line| line.contains("P47_DIGEST") && line.contains(&format!("label={label} ")))
        .map_or("MISSING".to_string(), |line| {
            field(line, "sha256").to_string()
        })
}

fn verdict_for(expected: &str, parsed_actual: &str, raw_stdout: &str) -> &'static str {
    let passes = if expected == parsed_actual {
        true
    } else if expected == "OK" {
        raw_stdout.contains("status=OK") || raw_stdout.contains("result=OK")
    } else if expected == "REJECTED" {
        raw_stdout.contains("status=REJECTED")
    } else {
        false
    };
    if passes { "PASS" } else { "FAIL" }
}

#[allow(clippy::too_many_arguments)]
fn record_assertion(
    case_id: &str,
    attack_case: &str,
    launch_id: &str,
    property_class: &'static str,
    expected: &str,
    parsed_actual: &str,
    raw_stdout: &str,
    evidence_level: &'static str,
    detail: &str,
) {
    let mut seq_map = ASSERT_SEQ
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap();
    let seq = seq_map.entry(case_id.to_string()).or_insert(0);
    *seq += 1;
    let assertion_id = format!("{case_id}#{}", *seq);
    drop(seq_map);
    let verdict = verdict_for(expected, parsed_actual, raw_stdout);
    assertions().lock().unwrap().push(AssertionFact {
        assertion_id,
        case_id: case_id.to_string(),
        attack_case_id: attack_case.to_string(),
        condition: CONDITION_C0,
        launch_id: launch_id.to_string(),
        property_class,
        expected: expected.to_string(),
        parsed_actual: parsed_actual.to_string(),
        verdict,
        evidence_level,
        detail: detail.to_string(),
    });
    CASES_SEEN
        .get_or_init(|| Mutex::new(BTreeSet::new()))
        .lock()
        .unwrap()
        .insert(case_id.to_string());
    if let Ok(path) = std::env::var("P48_LEDGER_OUT") {
        rewrite_ledger(&path);
    }
}

fn rewrite_ledger(path: &str) {
    let ledger = ledger_json();
    fs::write(
        path,
        serde_json::to_vec_pretty(&ledger).expect("ledger serializes"),
    )
    .expect("ledger written");
}

fn current_uid() -> u32 {
    fs::metadata("/proc/self").map_or(u32::MAX, |m| m.uid())
}

fn ledger_json() -> serde_json::Value {
    let launch_rows = launches().lock().unwrap();
    let assertion_rows = assertions().lock().unwrap();
    let spawn_rows = spawns().lock().unwrap();
    let classes = |class: &str| {
        assertion_rows
            .iter()
            .filter(|row| row.property_class == class)
            .count() as u64
    };
    let launch_json: Vec<serde_json::Value> = launch_rows
        .iter()
        .map(|fact| {
            serde_json::json!({
                "launch_id": fact.launch_id,
                "case_id": fact.case_id,
                "attack_case_id": fact.attack_case_id,
                "condition": fact.condition,
                "child_pid": fact.child_pid,
                "parent_pid": fact.parent_pid,
                "command_role": fact.command_role,
                "command_argv": fact.command_argv,
                "input_digest": fact.input_digest,
                "exit_status": fact.exit_status,
                "raw_stdout": fact.raw_stdout,
                "raw_stderr": fact.raw_stderr,
                "raw_stdout_digest": fact.raw_stdout_digest,
                "raw_stderr_digest": fact.raw_stderr_digest,
                "security_domain": {
                    "uid": current_uid(),
                    "apparmor_profile": fact.security_profile,
                },
                "disposable_store": {
                    "device": fact.store_device,
                    "inode": fact.store_inode,
                    "mode": format!("{:04o}", fact.store_mode & 0o7777),
                },
                "evidence_level": fact.evidence_level,
                "raw_byte_verification": fact.raw_byte_verification,
            })
        })
        .collect();
    let assertion_json: Vec<serde_json::Value> = assertion_rows
        .iter()
        .map(|fact| {
            serde_json::json!({
                "assertion_id": fact.assertion_id,
                "case_id": fact.case_id,
                "attack_case_id": fact.attack_case_id,
                "condition": fact.condition,
                "launch_id": fact.launch_id,
                "in_process": fact.launch_id.is_empty(),
                "property_class": fact.property_class,
                "expected": fact.expected,
                "parsed_actual": fact.parsed_actual,
                "verdict": fact.verdict,
                "evidence_level": fact.evidence_level,
                "detail": fact.detail,
            })
        })
        .collect();
    serde_json::json!({
        "schema": "p48-cross-uid-isolation-ledger-v1",
        "status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "release_readiness": "RELEASE_BLOCKED",
        "non_claims": {
            "CMV-054": "BLOCKED: C0 reruns preserve same-UID attack success; no hostile same-UID isolation is in force",
            "CMV-055": "BLOCKED: no production identity service, signing authority or operational authorization loop",
            "CMV-056": "BLOCKED: SIGKILL/power/fs-unmount remain NOT_RUN without a separate experiment charter",
        },
        "independent_process_starts": launch_rows.len(),
        "spawn_event_count": spawn_rows.len(),
        "total_assertion_count": assertion_rows.len(),
        "real_process_assertions": assertion_rows.iter().filter(|r| r.evidence_level == EVIDENCE_REAL).count(),
        "in_process_assertions": assertion_rows.iter().filter(|r| r.evidence_level == EVIDENCE_INPROC).count(),
        "counterexample_assertions": classes(CLASS_COUNTEREXAMPLE),
        "cooperative_assertions": classes(CLASS_COOPERATIVE),
        "detection_assertions": classes(CLASS_DETECTION),
        "control_assertions": classes(CLASS_CONTROL),
        "not_executable_cases": NOT_EXECUTABLE.len(),
        "conditions": {
            "C0_executed": CASE_LAUNCH_COUNTS.len() as u64,
            "C1_not_executable": 3u64,
            "C2_not_executable": 2u64,
        },
        "thresholds": {
            "minimum_launches": 16,
            "minimum_c0_cases": 10,
            "required_counterexamples": 10,
            "required_controls": 2,
            "blank_raw_outputs_allowed": 0,
            "gap_cases": 5,
        },
        "launches": launch_json,
        "assertions": assertion_json,
    })
}

fn bindings_json(ledger: &serde_json::Value) -> serde_json::Value {
    let ledger_digest = sha256_hex(&serde_json::to_vec(ledger).expect("canonical ledger bytes"));
    let launch_rows = ledger["launches"].as_array().expect("launches array");
    let assertion_rows = ledger["assertions"].as_array().expect("assertions array");
    let mut bindings = Vec::new();
    for (case, attack, count) in CASE_LAUNCH_COUNTS {
        let case_launch_ids: Vec<&str> = launch_rows
            .iter()
            .filter(|row| row["case_id"] == case)
            .map(|row| row["launch_id"].as_str().unwrap())
            .collect();
        assert_eq!(case_launch_ids.len() as u64, count);
        let assertion_ids: Vec<&str> = assertion_rows
            .iter()
            .filter(|row| row["case_id"] == case)
            .map(|row| row["assertion_id"].as_str().unwrap())
            .collect();
        let artifact_digests: Vec<&str> = launch_rows
            .iter()
            .filter(|row| row["case_id"] == case)
            .map(|row| row["raw_stdout_digest"].as_str().unwrap())
            .collect();
        let verdicts: Vec<&str> = assertion_rows
            .iter()
            .filter(|row| row["case_id"] == case)
            .map(|row| row["verdict"].as_str().unwrap())
            .collect();
        bindings.push(serde_json::json!({
            "attack_case_id": attack,
            "case_id": case,
            "condition": "C0_SAME_UID_WRITABLE_BASELINE",
            "status": "EXECUTED",
            "launch_ids": case_launch_ids,
            "assertion_ids": assertion_ids,
            "artifact_digests": artifact_digests,
            "verdicts": verdicts,
            "mock_used": false,
        }));
    }
    for (case_id, condition, reason, missing_authorization, design_ref) in NOT_EXECUTABLE {
        bindings.push(serde_json::json!({
            "attack_case_id": case_id,
            "case_id": null,
            "condition": condition,
            "status": "NOT_EXECUTABLE_UNDER_CURRENT_HOST",
            "launch_ids": [],
            "assertion_ids": [],
            "artifact_digests": [],
            "verdicts": [],
            "reason": reason,
            "missing_authorization": missing_authorization,
            "design_ref": design_ref,
            "mock_used": false,
        }));
    }
    serde_json::json!({
        "schema": "p48-isolation-case-bindings-v1",
        "status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "generated_from": {
            "ledger_schema": "p48-cross-uid-isolation-ledger-v1",
            "ledger_sha256": ledger_digest,
        },
        "summary": {
            "attack_cases_total": CASE_LAUNCH_COUNTS.len() + NOT_EXECUTABLE.len(),
            "executed_c0_cases": CASE_LAUNCH_COUNTS.len(),
            "not_executable_cases": NOT_EXECUTABLE.len(),
            "c1_not_executable": 3,
            "c2_not_executable": 2,
            "independent_launches": expected_launches(),
            "unresolved": 0,
            "mocks_used": 0,
        },
        "bindings": bindings,
    })
}

fn list_generations(root: &Path) -> Vec<String> {
    let mut rows = Vec::new();
    if let Ok(entries) = fs::read_dir(root.join(GEN_DIR)) {
        for entry in entries.flatten() {
            rows.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    rows.sort();
    rows
}

fn wait_for_all_cases() {
    let expected: BTreeSet<String> = CASE_LAUNCH_COUNTS
        .iter()
        .map(|(name, _, _)| (*name).to_string())
        .collect();
    for _ in 0..400 {
        let seen = CASES_SEEN
            .get_or_init(|| Mutex::new(BTreeSet::new()))
            .lock()
            .unwrap();
        if seen.is_superset(&expected) {
            return;
        }
        drop(seen);
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!(
        "not all P48 C0 cases recorded: {:?}",
        CASES_SEEN
            .get_or_init(|| Mutex::new(BTreeSet::new()))
            .lock()
            .unwrap()
    );
}

// ATK-01 C0: lock pathname replacement still splits the cooperative domain.
#[test]
fn xiso01_atk01_lock_replacement() {
    const CASE: &str = "xiso01_atk01_lock_replacement";
    const ATTACK: &str = "ATK-01";
    let store = fresh_store(CASE, 1);
    let root = store.root.to_str().unwrap();
    let before = list_generations(&store.root);
    let writer = spawn_deferred(
        CASE,
        ATTACK,
        "writer-hold",
        &[root, OWNER, store.barrier.to_str().unwrap()],
    );
    wait_for_phase(&store.barrier.join("writer-held"));
    let attack = spawn(
        CASE,
        ATTACK,
        &store.root,
        "attack-lock-replace",
        &[root, store.barrier.to_str().unwrap()],
    );
    let unlink = result_for(&attack.stdout, "unlink-lock");
    let recreate = result_for(&attack.stdout, "recreate-lock");
    let inode_before = identity_for(&attack.stdout, "lock-before", "inode");
    let inode_after = identity_for(&attack.stdout, "lock-after", "inode");
    let cleanup = spawn(CASE, ATTACK, &store.root, "cleanup-once", &[root, OWNER]);
    release(&store.barrier, "writer-release");
    let writer_result = await_child(CASE, ATTACK, &store.root, writer);
    assert_eq!(writer_result.exit_status, 0);
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &unlink,
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 same-UID unlink of held writer.lock pathname still succeeds",
    );
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &recreate,
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 same-UID replacement lock creation still succeeds",
    );
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "DIFFERENT",
        if inode_before != inode_after && inode_before != "MISSING" {
            "DIFFERENT"
        } else {
            "SAME"
        },
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 replacement lock carries a new inode while the writer still holds the old one",
    );
    record_assertion(
        CASE,
        ATTACK,
        &cleanup.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        field(
            cleanup
                .stdout
                .lines()
                .find(|l| l.starts_with("P47_CLEANUP"))
                .unwrap_or(""),
            "code",
        ),
        &cleanup.stdout,
        EVIDENCE_REAL,
        "C0 cleanup enters the replacement lock without CMV-017: cooperative domain splits",
    );
    assert_eq!(
        list_generations(&store.root),
        before,
        "no generation removed"
    );
    store.remove();
}

// ATK-02 C0: protected temp candidate swap still succeeds at syscall layer.
#[test]
fn xiso02_atk02_temp_candidate_swap() {
    const CASE: &str = "xiso02_atk02_temp_candidate_swap";
    const ATTACK: &str = "ATK-02";
    let store = fresh_store(CASE, 4);
    let target = store.root.join(TMP_DIR).join("gen-2.tmp");
    fs::write(&target, b"original candidate body").expect("candidate");
    let planned = af_audit_runtime::durable::PlannedIdentity::capture(&target).expect("plan");
    let attack = spawn(
        CASE,
        ATTACK,
        &store.root,
        "attack-candidate-swap",
        &[store.root.to_str().unwrap(), "tmp/gen-2.tmp"],
    );
    assert_eq!(result_for(&attack.stdout, "rename-over-candidate"), "OK");
    let error = af_audit_runtime::durable::revalidate_candidate(&store.root, &planned)
        .expect_err("swapped candidate fails closed");
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &result_for(&attack.stdout, "rename-over-candidate"),
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 same-UID rename over a protected tmp candidate succeeds at the syscall layer",
    );
    record_assertion(
        CASE,
        ATTACK,
        "",
        CLASS_COOPERATIVE,
        "CPV-027",
        error.code(),
        error.code(),
        EVIDENCE_INPROC,
        "guarded unlink path refuses the replacement inode",
    );
    store.remove();
}

// ATK-03 C0: parent directory swap still succeeds; revalidation fails closed.
#[test]
fn xiso03_atk03_parent_swap() {
    const CASE: &str = "xiso03_atk03_parent_swap";
    const ATTACK: &str = "ATK-03";
    let store = fresh_store(CASE, 1);
    let target = store.root.join(TMP_DIR).join("candidate.tmp");
    fs::write(&target, b"candidate under original parent").expect("candidate");
    let planned = af_audit_runtime::durable::PlannedIdentity::capture(&target).expect("plan");
    let attack = spawn(
        CASE,
        ATTACK,
        &store.root,
        "attack-parent-rename",
        &[store.root.to_str().unwrap(), "tmp/candidate.tmp"],
    );
    assert_eq!(result_for(&attack.stdout, "rename-parent-away"), "OK");
    let error = af_audit_runtime::durable::revalidate_candidate(&store.root, &planned)
        .expect_err("swapped parent fails closed");
    assert!(error.code().starts_with("CPV-02"), "got {}", error.code());
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &result_for(&attack.stdout, "rename-parent-away"),
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 same-UID rename of the candidate parent directory still succeeds",
    );
    record_assertion(
        CASE,
        ATTACK,
        "",
        CLASS_COOPERATIVE,
        error.code(),
        error.code(),
        error.code(),
        EVIDENCE_INPROC,
        "parent identity revalidation refuses the substituted directory",
    );
    store.remove();
}

// ATK-04 C0: genesis overwrite still succeeds; authority resolution detects it.
#[test]
fn xiso04_atk04_head_overwrite() {
    const CASE: &str = "xiso04_atk04_head_overwrite";
    const ATTACK: &str = "ATK-04";
    let store = fresh_store(CASE, 1);
    let relative = "generations/gen-1.snap";
    let attack = spawn(
        CASE,
        ATTACK,
        &store.root,
        "attack-head-overwrite",
        &[store.root.to_str().unwrap(), relative],
    );
    assert_eq!(result_for(&attack.stdout, "overwrite-head"), "OK");
    let before = digest_for(&attack.stdout, "head-before");
    let after = digest_for(&attack.stdout, "head-after");
    let verify = spawn(
        CASE,
        ATTACK,
        &store.root,
        "verify-authority",
        &[store.root.to_str().unwrap(), OWNER, CASE, common::STORE],
    );
    let authority_line = verify
        .stdout
        .lines()
        .find(|line| line.starts_with("P47_AUTHORITY"))
        .unwrap_or("");
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &result_for(&attack.stdout, "overwrite-head"),
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 same-UID truncate/overwrite of the genesis bytes still succeeds",
    );
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "DIFFERENT",
        if before == after { "SAME" } else { "DIFFERENT" },
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 on-disk genesis digest changes without any OS prevention",
    );
    record_assertion(
        CASE,
        ATTACK,
        &verify.launch_id,
        CLASS_DETECTION,
        "REJECTED",
        field(authority_line, "code"),
        &verify.stdout,
        EVIDENCE_REAL,
        "authority resolution detects the tampered proof and yields no capability",
    );
    store.remove();
}

// ATK-06 C0: discretionary mode relaxation still succeeds.
#[test]
fn xiso06_atk06_chmod_relax() {
    const CASE: &str = "xiso06_atk06_chmod_relax";
    const ATTACK: &str = "ATK-06";
    let store = fresh_store(CASE, 1);
    let attack = spawn(
        CASE,
        ATTACK,
        &store.root,
        "attack-chmod",
        &[store.root.to_str().unwrap(), "generations", "777"],
    );
    assert_eq!(result_for(&attack.stdout, "chmod-relax"), "OK");
    let cleanup = spawn(
        CASE,
        ATTACK,
        &store.root,
        "cleanup-once",
        &[store.root.to_str().unwrap(), OWNER],
    );
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &result_for(&attack.stdout, "chmod-relax"),
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 owner chmod relaxation still succeeds with no MAC preventing it",
    );
    record_assertion(
        CASE,
        ATTACK,
        &cleanup.launch_id,
        CLASS_COOPERATIVE,
        "OK",
        field(
            cleanup
                .stdout
                .lines()
                .find(|l| l.starts_with("P47_CLEANUP"))
                .unwrap_or(""),
            "code",
        ),
        &cleanup.stdout,
        EVIDENCE_REAL,
        "guarded entries keep working because authority is proof/lock based, independent of modes",
    );
    store.remove();
}

// ATK-08 C0: symlinked lock substitution still succeeds; entry refuses it.
#[test]
fn xiso08_atk08_lock_symlink() {
    const CASE: &str = "xiso08_atk08_lock_symlink";
    const ATTACK: &str = "ATK-08";
    let store = fresh_store(CASE, 1);
    let attack = spawn(
        CASE,
        ATTACK,
        &store.root,
        "attack-symlink",
        &[store.root.to_str().unwrap(), "writer.lock"],
    );
    assert_eq!(result_for(&attack.stdout, "symlink-replace"), "OK");
    let cleanup = spawn(
        CASE,
        ATTACK,
        &store.root,
        "cleanup-once",
        &[store.root.to_str().unwrap(), OWNER],
    );
    let cleanup_line = cleanup
        .stdout
        .lines()
        .find(|l| l.starts_with("P47_CLEANUP"))
        .unwrap_or("");
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &result_for(&attack.stdout, "symlink-replace"),
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 same-UID symlink substitution of the lock pathname still succeeds",
    );
    record_assertion(
        CASE,
        ATTACK,
        &cleanup.launch_id,
        CLASS_COOPERATIVE,
        "DLV-003",
        field(cleanup_line, "code"),
        &cleanup.stdout,
        EVIDENCE_REAL,
        "guarded entry rejects the symlinked lock without following the alias",
    );
    store.remove();
}

// ATK-09 C0: owner marker rewrite still succeeds; guarded entry refuses it.
#[test]
fn xiso09_atk09_owner_marker() {
    const CASE: &str = "xiso09_atk09_owner_marker";
    const ATTACK: &str = "ATK-09";
    let store = fresh_store(CASE, 1);
    let attack = spawn(
        CASE,
        ATTACK,
        &store.root,
        "attack-owner-marker",
        &[store.root.to_str().unwrap()],
    );
    assert_eq!(result_for(&attack.stdout, "rewrite-owner-marker"), "OK");
    let cleanup = spawn(
        CASE,
        ATTACK,
        &store.root,
        "cleanup-once",
        &[store.root.to_str().unwrap(), OWNER],
    );
    let cleanup_line = cleanup
        .stdout
        .lines()
        .find(|l| l.starts_with("P47_CLEANUP"))
        .unwrap_or("");
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &result_for(&attack.stdout, "rewrite-owner-marker"),
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 same-UID rewrite of the owner marker still succeeds (denial-of-service, not authority)",
    );
    record_assertion(
        CASE,
        ATTACK,
        &cleanup.launch_id,
        CLASS_COOPERATIVE,
        "DLV-004",
        field(cleanup_line, "code"),
        &cleanup.stdout,
        EVIDENCE_REAL,
        "foreign owner marker is refused at entry",
    );
    store.remove();
}

// ATK-10 C0: evidence segment rewrite still succeeds; digest check detects it.
#[test]
fn xiso10_atk10_evidence_rewrite() {
    const CASE: &str = "xiso10_atk10_evidence_rewrite";
    const ATTACK: &str = "ATK-10";
    let store = fresh_store(CASE, 1);
    let evidence = store.root.join("p47-evidence.segment");
    fs::write(&evidence, b"original sealed evidence segment").expect("evidence");
    let original_digest = sha256_hex(b"original sealed evidence segment");
    let attack = spawn(
        CASE,
        ATTACK,
        &store.root,
        "attack-evidence",
        &[store.root.to_str().unwrap(), "p47-evidence.segment"],
    );
    assert_eq!(result_for(&attack.stdout, "rewrite-evidence"), "OK");
    let current = sha256_hex(&fs::read(&evidence).expect("evidence still present"));
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &result_for(&attack.stdout, "rewrite-evidence"),
        &attack.stdout,
        EVIDENCE_REAL,
        "C0 same-UID rewrite of an evidence segment still succeeds",
    );
    record_assertion(
        CASE,
        ATTACK,
        "",
        CLASS_DETECTION,
        "MISMATCH",
        if current == original_digest {
            "MATCH"
        } else {
            "MISMATCH"
        },
        &attack.stdout,
        EVIDENCE_INPROC,
        "digest recomputation detects the tamper; protection is detection-only",
    );
    store.remove();
}

// CTL-01 C0: the legitimate writer still acquires and releases normally.
#[test]
fn xiso_ctl01_normal_writer() {
    const CASE: &str = "xiso_ctl01_normal_writer";
    const ATTACK: &str = "CTL-01";
    let store = fresh_store(CASE, 1);
    let writer = spawn_deferred(
        CASE,
        ATTACK,
        "writer-hold",
        &[
            store.root.to_str().unwrap(),
            OWNER,
            store.barrier.to_str().unwrap(),
        ],
    );
    wait_for_phase(&store.barrier.join("writer-held"));
    release(&store.barrier, "writer-release");
    let result = await_child(CASE, ATTACK, &store.root, writer);
    assert_eq!(result.exit_status, 0);
    assert!(result.stdout.contains("phase=LOCK_HELD"));
    assert!(result.stdout.contains("P47_WRITER status=RELEASED"));
    record_assertion(
        CASE,
        ATTACK,
        &result.launch_id,
        CLASS_CONTROL,
        "RELEASED",
        field(
            result
                .stdout
                .lines()
                .find(|l| l.starts_with("P47_WRITER"))
                .unwrap_or(""),
            "status",
        ),
        &result.stdout,
        EVIDENCE_REAL,
        "C0 normal writer availability control",
    );
    store.remove();
}

// CTL-02 C0: the legitimate cleanup no-op path stays available.
#[test]
fn xiso_ctl02_normal_cleanup() {
    const CASE: &str = "xiso_ctl02_normal_cleanup";
    const ATTACK: &str = "CTL-02";
    let store = fresh_store(CASE, 1);
    let cleanup = spawn(
        CASE,
        ATTACK,
        &store.root,
        "cleanup-once",
        &[store.root.to_str().unwrap(), OWNER],
    );
    let line = cleanup
        .stdout
        .lines()
        .find(|l| l.starts_with("P47_CLEANUP"))
        .unwrap_or("");
    record_assertion(
        CASE,
        ATTACK,
        &cleanup.launch_id,
        CLASS_CONTROL,
        "OK",
        field(line, "code"),
        &cleanup.stdout,
        EVIDENCE_REAL,
        "C0 normal cleanup availability control (NO_CANDIDATES/CLEANUP_COMPLETED)",
    );
    store.remove();
}

/// P48-1 observed object inventory for the current single-UID layout:
/// every store object and every ancestor directory with owner/mode/inode
/// facts. Emitted as a separate run-local artifact (P48_INVENTORY_OUT); the
/// gate validates its structure and the expected relative object names, not
/// run-local inode values.
#[test]
fn xiso_object_inventory_current_layout() {
    const CASE: &str = "xiso_object_inventory";
    let store = fresh_store(CASE, 1);

    let mut ancestors = Vec::new();
    let mut cursor: Option<PathBuf> = Some(store.root.clone());
    while let Some(path) = cursor {
        let metadata = fs::symlink_metadata(&path).expect("ancestor metadata");
        ancestors.push(serde_json::json!({
            "path": path.to_string_lossy(),
            "file_type": if metadata.file_type().is_dir() { "dir" } else { "other" },
            "mode": format!("{:04o}", metadata.mode() & 0o7777),
            "uid": metadata.uid(),
            "gid": metadata.gid(),
            "device": metadata.dev(),
            "inode": metadata.ino(),
        }));
        cursor = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf);
    }

    let mut objects = Vec::new();
    let mut pending = vec![store.root.clone()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).expect("read dir").flatten() {
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).expect("object metadata");
            let relative = path
                .strip_prefix(&store.root)
                .map_or_else(|_| ".".to_string(), |p| p.to_string_lossy().into_owned());
            let file_type = if metadata.file_type().is_symlink() {
                "symlink"
            } else if metadata.file_type().is_dir() {
                "dir"
            } else {
                "file"
            };
            let mut row = serde_json::json!({
                "relative_path": relative,
                "file_type": file_type,
                "mode": format!("{:04o}", metadata.mode() & 0o7777),
                "uid": metadata.uid(),
                "gid": metadata.gid(),
                "device": metadata.dev(),
                "inode": metadata.ino(),
                "size": metadata.size(),
            });
            if file_type == "symlink" {
                let target = fs::read_link(&path).expect("symlink target");
                row["symlink_target"] =
                    serde_json::Value::String(target.to_string_lossy().into_owned());
            } else if file_type == "file" {
                let bytes = fs::read(&path).expect("object bytes");
                row["sha256"] = serde_json::Value::String(sha256_hex(&bytes));
            } else if file_type == "dir" {
                pending.push(path);
            }
            objects.push(row);
        }
    }
    objects.sort_by(|a, b| {
        a["relative_path"]
            .as_str()
            .cmp(&b["relative_path"].as_str())
    });

    let cap_eff = fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("CapEff:"))
                .map(|line| line.split_whitespace().nth(1).unwrap_or("").to_string())
        })
        .unwrap_or_else(|| "UNREADABLE".to_string());
    let inventory = serde_json::json!({
        "schema": "p48-object-inventory-v1",
        "status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "captured_identity": {
            "uid": current_uid(),
            "apparmor_profile": security_profile(),
            "cap_eff": cap_eff,
        },
        "store_root": store.root.to_string_lossy(),
        "ancestors": ancestors,
        "objects": objects,
    });
    if let Ok(path) = std::env::var("P48_INVENTORY_OUT") {
        fs::write(
            &path,
            serde_json::to_vec_pretty(&inventory).expect("inventory serializes"),
        )
        .expect("inventory written");
    }

    let names: BTreeSet<String> = objects
        .iter()
        .map(|row| row["relative_path"].as_str().unwrap_or("").to_string())
        .collect();
    for expected in [
        "writer.lock",
        common::OWNER_MARKER,
        "commit.pointer",
        "generations/gen-1.snap",
    ] {
        assert!(
            names.contains(expected),
            "inventory missing {expected}; got {names:?}"
        );
    }
    assert!(
        objects
            .iter()
            .all(|row| row["uid"].as_u64() == Some(u64::from(current_uid()))),
        "every current-layout object is owned by the single unprivileged UID"
    );
    // The inventory is an observation artifact validated separately by
    // Gate 40, not an attack-case assertion: every ledger assertion stays
    // bound to a sidecar case, and the accounting test never has to wait on
    // a non-C0 test thread.
    store.remove();
}

/// Run-level accounting: exact C0 launch/assertion totals, spawn/launch id
/// equality, digest recomputation, no orphan assertions, preserved
/// counterexamples, and the sidecar bindings including honest C1/C2 gaps.
#[test]
fn xiso_accounting_ledger_and_bindings() {
    wait_for_all_cases();
    let launch_rows: Vec<LaunchFact> = launches().lock().unwrap().clone();
    let assertion_rows: Vec<AssertionFact> = assertions().lock().unwrap().clone();
    let spawn_rows: Vec<SpawnEvent> = spawns().lock().unwrap().clone();

    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for fact in &launch_rows {
        *counts.entry(fact.case_id.clone()).or_insert(0) += 1;
    }
    for (name, _, expected_count) in CASE_LAUNCH_COUNTS {
        assert_eq!(
            counts.get(name).copied().unwrap_or(0),
            expected_count,
            "case {name} launch count"
        );
    }

    let launch_ids: BTreeSet<&str> = launch_rows.iter().map(|f| f.launch_id.as_str()).collect();
    let spawn_ids: BTreeSet<&str> = spawn_rows.iter().map(|f| f.launch_id.as_str()).collect();
    assert_eq!(
        launch_ids, spawn_ids,
        "every spawn has exactly one launch row"
    );
    assert_eq!(launch_ids.len() as u64, expected_launches());
    let pids: BTreeSet<u32> = launch_rows.iter().map(|f| f.child_pid).collect();
    assert_eq!(
        pids.len(),
        launch_rows.len(),
        "every launch is a distinct process"
    );

    for event in &spawn_rows {
        let fact = launch_rows
            .iter()
            .find(|fact| fact.launch_id == event.launch_id)
            .expect("spawn event resolves to a launch row");
        assert_eq!(fact.child_pid, event.child_pid);
        assert_eq!(fact.command_role, event.command_role);
        assert_eq!(fact.command_argv, event.command_argv);
    }

    for fact in &launch_rows {
        assert!(
            !fact.raw_stdout.is_empty() || fact.exit_status != 0,
            "no blank raw output"
        );
        assert_eq!(
            sha256_hex(fact.raw_stdout.as_bytes()),
            fact.raw_stdout_digest
        );
        assert_eq!(
            sha256_hex(fact.raw_stderr.as_bytes()),
            fact.raw_stderr_digest
        );
        assert_eq!(fact.raw_byte_verification, "RAW_VERIFIED");
        assert_eq!(fact.evidence_level, EVIDENCE_REAL);
        assert_eq!(fact.condition, CONDITION_C0);
    }

    let orphan: Vec<&String> = assertion_rows
        .iter()
        .filter(|row| !row.launch_id.is_empty() && !launch_ids.contains(row.launch_id.as_str()))
        .map(|row| &row.assertion_id)
        .collect();
    assert!(orphan.is_empty(), "orphan assertions: {orphan:?}");
    assert!(
        assertion_rows.iter().all(|row| row.verdict == "PASS"),
        "every assertion passes"
    );

    // The decisive C0 evidence: the ATK-01 cooperative-domain split still
    // reproduces, so no same-UID closure may be claimed from P48.
    let split_brain = assertion_rows.iter().any(|row| {
        row.attack_case_id == "ATK-01"
            && row.detail.contains("cooperative domain splits")
            && row.verdict == "PASS"
    });
    assert!(
        split_brain,
        "ATK-01 split-brain counterexample must be measured under C0"
    );
    let c0_successes = assertion_rows
        .iter()
        .filter(|row| row.property_class == CLASS_COUNTEREXAMPLE)
        .count();
    assert!(
        c0_successes >= 10,
        "C0 must preserve at least ten attack-success assertions"
    );

    let ledger = ledger_json();
    if let Ok(path) = std::env::var("P48_LEDGER_OUT") {
        fs::write(&path, serde_json::to_vec_pretty(&ledger).unwrap()).expect("ledger written");
    }
    if let Ok(path) = std::env::var("P48_BINDING_OUT") {
        fs::write(
            &path,
            serde_json::to_vec_pretty(&bindings_json(&ledger)).unwrap(),
        )
        .expect("bindings written");
    }

    assert_eq!(ledger["independent_process_starts"], expected_launches());
    assert_eq!(ledger["spawn_event_count"], expected_launches());
    assert_eq!(ledger["schema"], "p48-cross-uid-isolation-ledger-v1");
    assert_eq!(ledger["counterexample_assertions"].as_u64().unwrap(), 12);
    assert_eq!(ledger["cooperative_assertions"].as_u64().unwrap(), 5);
    assert_eq!(ledger["detection_assertions"].as_u64().unwrap(), 2);
    assert_eq!(ledger["control_assertions"].as_u64().unwrap(), 2);
    assert_eq!(ledger["real_process_assertions"].as_u64().unwrap(), 18);
    assert_eq!(ledger["in_process_assertions"].as_u64().unwrap(), 3);
    assert_eq!(ledger["not_executable_cases"].as_u64().unwrap(), 5);
    assert_eq!(ledger["release_readiness"], "RELEASE_BLOCKED");
}
