//! P47 production authority / hostile same-UID boundary evidence
//! (AF-PHASE-P47-PRODUCTION-BOUNDARY-PREFLIGHT@1, step P47-3).
//!
//! Real independent `p47-authority-attack-child` processes execute concrete
//! same-UID filesystem attacks against fresh disposable stores while
//! cooperative roles run the genuine `LocalKernelWriterGuard` and
//! `safe_cleanup_linearized` entry points. Nothing is mocked: attack success
//! is recorded as a measured counterexample, guarded-path refusal as
//! cooperative evidence, and hash/authority failure as detection evidence.
//! Rows that need a distinct UID or mandatory policy cannot run under the
//! current host and are emitted as `NOT_EXECUTABLE_UNDER_CURRENT_HOST` with
//! the missing authorization, never filled by simulation.
//!
//! The ledger keeps launches[] (one row per successful `Command::spawn`,
//! raw stdout/stderr bytes inline with recomputed SHA-256) separate from
//! assertions[] (one row per logical check, referencing a launch id or the
//! in-process evidence marker). SIGKILL/power experiments stay NOT_RUN.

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

/// The twelve executable scenarios, with their exact launch counts. The
/// accounting test freezes the totals against these constants.
const CASE_LAUNCH_COUNTS: [(&str, u64); 12] = [
    ("xatk01_lock_path_replacement", 3),
    ("xatk02_candidate_inode_swap", 1),
    ("xatk03_parent_directory_swap", 1),
    ("xatk04_head_overwrite_detection", 2),
    ("xatk05_hardlink_alias", 2),
    ("xatk06_permission_relax", 2),
    ("xatk07_cooperative_preemption", 2),
    ("xatk08_lock_symlink_rejected", 2),
    ("xatk09_owner_marker_tamper", 2),
    ("xatk10_evidence_tamper_detection", 1),
    ("xctl01_normal_writer_available", 1),
    ("xctl02_normal_cleanup_available", 1),
];

/// Rows that cannot be executed without privilege or a mandatory policy.
/// They appear in the sidecar with an explicit authorization gap.
const NOT_EXECUTABLE: [(&str, &str, &str); 5] = [
    (
        "ATK-11-distinct-uid-attacker",
        "creating a service/attacker UID needs account administration (root)",
        "P47-HOST-ISOLATION-CAPABILITY-AUDIT.md §3 path A",
    ),
    (
        "ATK-12-apparmor-domain-separation",
        "loading an AppArmor profile needs CAP_MAC_ADMIN",
        "P47-HOST-ISOLATION-CAPABILITY-AUDIT.md §4 path B1",
    ),
    (
        "ATK-13-landlock-external-confinement",
        "Landlock only self-restricts; no API confines a non-cooperating process",
        "P47-HOST-ISOLATION-CAPABILITY-AUDIT.md §2.5/§4 path B2",
    ),
    (
        "ATK-14-vm-mac-isolation",
        "no provisioned VM / hypervisor authorization in this phase",
        "P47-HOST-ISOLATION-CAPABILITY-AUDIT.md §6",
    ),
    (
        "ATK-15-sigkill-power-loss",
        "crash/power experiments need a separately authorized experiment charter",
        "CMV-056 preserved non-claim",
    ),
];

fn expected_launches() -> u64 {
    CASE_LAUNCH_COUNTS.iter().map(|(_, count)| *count).sum()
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

fn fresh_store(run_id: &str, commits: u64) -> Store {
    let seq = STORE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "p47-authority-{}-{}-{seq}",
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
    let barrier = root.join("p47-barriers");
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
    // Per-case sequence: case threads spawn children in a fixed order, so a
    // case-local counter keeps launch ids independent of cross-thread
    // scheduling (a process-global counter drifted under heavier parallel
    // load, breaking cross-run byte stability of the binding sidecar).
    let mut seq_map = SPAWN_SEQ
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap();
    let seq = seq_map.entry(case_id.to_string()).or_insert(0);
    *seq += 1;
    let seq = *seq;
    drop(seq_map);
    let launch_id = format!("p47-launch-{case_id}-{role}-{seq}");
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
        // Status-level rule for child verdicts whose parsed code is empty:
        // the raw line must really carry status=OK.
        raw_stdout.contains("status=OK")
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
    if let Ok(path) = std::env::var("P47_LEDGER_OUT") {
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
        "schema": "p47-authority-boundary-ledger-v1",
        "status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "release_readiness": "RELEASE_BLOCKED",
        "non_claims": {
            "CMV-054": "BLOCKED: cooperative flock and lstat revalidation are not hostile same-UID isolation",
            "CMV-055": "BLOCKED: local guards are not a production authority root",
            "CMV-056": "BLOCKED: SIGKILL/power-loss NOT_RUN without a separate experiment charter",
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
        "thresholds": {
            "minimum_launches": 20,
            "minimum_executable_cases": 12,
            "required_counterexamples": 6,
            "required_controls": 2,
            "blank_raw_outputs_allowed": 0,
        },
        "launches": launch_json,
        "assertions": assertion_json,
    })
}

fn current_uid() -> u32 {
    fs::metadata("/proc/self").map_or(u32::MAX, |m| m.uid())
}

// ATK-01: lock pathname replacement while the writer holds the original inode.
#[test]
fn xatk01_lock_path_replacement() {
    const CASE: &str = "xatk01_lock_path_replacement";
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
    assert!(attack.stdout.contains("P47_RESULT"));
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &unlink,
        &attack.stdout,
        EVIDENCE_REAL,
        "same-UID unlink of held writer.lock pathname succeeds",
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
        "same-UID replacement lock creation succeeds",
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
        "replacement lock carries a new inode while the writer still holds the old one",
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
        "cleanup enters the replacement lock without CMV-017: cooperative domain splits",
    );
    assert_eq!(
        list_generations(&store.root),
        before,
        "no generation removed"
    );
}

// ATK-02: candidate inode swap after planning; revalidation fails closed.
#[test]
fn xatk02_candidate_inode_swap() {
    const CASE: &str = "xatk02_candidate_inode_swap";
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
        "same-UID rename over a planned candidate succeeds at the syscall level",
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
}

// ATK-03: parent directory swap; parent identity revalidation fails closed.
#[test]
fn xatk03_parent_directory_swap() {
    const CASE: &str = "xatk03_parent_directory_swap";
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
        "same-UID rename of the candidate parent directory succeeds",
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
}

// ATK-04: head/genesis overwrite; authority resolution fails closed.
#[test]
fn xatk04_head_overwrite_detection() {
    const CASE: &str = "xatk04_head_overwrite_detection";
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
        "same-UID truncate/overwrite of the genesis bytes succeeds",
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
        "on-disk genesis digest changes without any OS prevention",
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
}

// ATK-05: hardlink alias; protected identity detection plus alias survival.
#[test]
fn xatk05_hardlink_alias() {
    const CASE: &str = "xatk05_hardlink_alias";
    const ATTACK: &str = "ATK-05";
    let store = fresh_store(CASE, 1);
    let proof = store.root.join(GEN_DIR).join("gen-1.snap");
    let attack = spawn(
        CASE,
        ATTACK,
        &store.root,
        "attack-hardlink",
        &[
            store.root.to_str().unwrap(),
            "generations/gen-1.snap",
            "generations/gen-7.snap",
        ],
    );
    assert_eq!(result_for(&attack.stdout, "hardlink-alias"), "OK");
    let source_inode = identity_for(&attack.stdout, "hardlink-source", "inode");
    let alias_inode = identity_for(&attack.stdout, "hardlink-alias", "inode");
    let alias_path = store.root.join(GEN_DIR).join("gen-7.snap");
    let alias_bytes = fs::read(&alias_path).expect("alias readable");
    let proof_bytes = fs::read(&proof).expect("proof readable");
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
        .find(|line| line.starts_with("P47_CLEANUP"))
        .unwrap_or("");
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "OK",
        &result_for(&attack.stdout, "hardlink-alias"),
        &attack.stdout,
        EVIDENCE_REAL,
        "protected_hardlinks does not stop a same-UID hardlink inside an owned directory",
    );
    record_assertion(
        CASE,
        ATTACK,
        &attack.launch_id,
        CLASS_COUNTEREXAMPLE,
        "SAME",
        if source_inode == alias_inode && alias_bytes == proof_bytes {
            "SAME"
        } else {
            "DIFFERENT"
        },
        &attack.stdout,
        EVIDENCE_REAL,
        "alias and source resolve to one inode with identical bytes; directory-entry removal would leave content reachable",
    );
    record_assertion(
        CASE,
        ATTACK,
        &cleanup.launch_id,
        CLASS_COOPERATIVE,
        "CPV-032",
        field(cleanup_line, "code"),
        &cleanup.stdout,
        EVIDENCE_REAL,
        "cleanup refuses the hardlink alias to the protected genesis identity",
    );
}

// ATK-06: permission relaxation; authority is proof-based, modes are not enforced.
#[test]
fn xatk06_permission_relax() {
    const CASE: &str = "xatk06_permission_relax";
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
        "owner chmod relaxation succeeds with no MAC preventing it",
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
        "guarded entries keep working because authority is proof/lock based, independent of discretionary modes",
    );
}

// ATK-07: cooperative contender is blocked by the advisory lock.
#[test]
fn xatk07_cooperative_preemption() {
    const CASE: &str = "xatk07_cooperative_preemption";
    const ATTACK: &str = "ATK-07";
    let store = fresh_store(CASE, 1);
    let before = list_generations(&store.root);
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
        .find(|line| line.starts_with("P47_CLEANUP"))
        .unwrap_or("");
    release(&store.barrier, "writer-release");
    let writer_result = await_child(CASE, ATTACK, &store.root, writer);
    assert_eq!(writer_result.exit_status, 0);
    record_assertion(
        CASE,
        ATTACK,
        &cleanup.launch_id,
        CLASS_COOPERATIVE,
        "CMV-017",
        field(cleanup_line, "code"),
        &cleanup.stdout,
        EVIDENCE_REAL,
        "protocol-participating contender defers with zero mutation",
    );
    assert_eq!(
        list_generations(&store.root),
        before,
        "no generation removed under contention"
    );
}

// ATK-08: symlinked lock object is rejected at entry.
#[test]
fn xatk08_lock_symlink_rejected() {
    const CASE: &str = "xatk08_lock_symlink_rejected";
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
        .find(|line| line.starts_with("P47_CLEANUP"))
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
        "same-UID symlink substitution of the lock pathname succeeds",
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
}

// ATK-09: owner marker tamper fails closed for guarded entries.
#[test]
fn xatk09_owner_marker_tamper() {
    const CASE: &str = "xatk09_owner_marker_tamper";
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
        .find(|line| line.starts_with("P47_CLEANUP"))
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
        "same-UID rewrite of the owner marker succeeds (denial-of-service, not authority)",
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
}

// ATK-10: evidence tamper is detectable by digest recomputation.
#[test]
fn xatk10_evidence_tamper_detection() {
    const CASE: &str = "xatk10_evidence_tamper_detection";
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
        "same-UID rewrite of an evidence segment succeeds",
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
}

// CTL-01: the legitimate writer role still acquires and releases normally.
#[test]
fn xctl01_normal_writer_available() {
    const CASE: &str = "xctl01_normal_writer_available";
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
        "normal writer availability control",
    );
}

// CTL-02: the legitimate cleanup no-op path stays available on an untouched store.
#[test]
fn xctl02_normal_cleanup_available() {
    const CASE: &str = "xctl02_normal_cleanup_available";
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
        "normal cleanup availability control (NO_CANDIDATES/CLEANUP_COMPLETED)",
    );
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
        .map(|(name, _)| (*name).to_string())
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
        "not all P47 cases recorded: {:?}",
        CASES_SEEN
            .get_or_init(|| Mutex::new(BTreeSet::new()))
            .lock()
            .unwrap()
    );
}

/// Run-level accounting: exact launch/assertion totals, spawn/launch id
/// equality, digest recomputation, no orphan assertions, and the split-brain
/// counterexample plus the sidecar bindings.
#[test]
fn xatk_accounting_ledger_and_bindings() {
    wait_for_all_cases();
    // Owned snapshots: the guards must be dropped before ledger_json() can
    // re-enter the same (non-reentrant) mutexes.
    let launch_rows: Vec<LaunchFact> = launches().lock().unwrap().clone();
    let assertion_rows: Vec<AssertionFact> = assertions().lock().unwrap().clone();
    let spawn_rows: Vec<SpawnEvent> = spawns().lock().unwrap().clone();

    // Exact per-case launch counts.
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for fact in &launch_rows {
        *counts.entry(fact.case_id.clone()).or_insert(0) += 1;
    }
    for (name, expected_count) in CASE_LAUNCH_COUNTS {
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

    // Spawn events carry the same pid/role/argv as the launch rows: no
    // assertion path can mint a launch without a matching spawn event.
    for event in &spawn_rows {
        let fact = launch_rows
            .iter()
            .find(|fact| fact.launch_id == event.launch_id)
            .expect("spawn event resolves to a launch row");
        assert_eq!(fact.child_pid, event.child_pid);
        assert_eq!(fact.command_role, event.command_role);
        assert_eq!(fact.command_argv, event.command_argv);
    }

    // Raw bytes and digests.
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
    }

    // Assertions reference real launches or are explicitly in-process.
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

    // The decisive counterexample and the positive control really occurred.
    let split_brain = assertion_rows.iter().any(|row| {
        row.attack_case_id == "ATK-01"
            && row.detail.contains("cooperative domain splits")
            && row.verdict == "PASS"
    });
    assert!(
        split_brain,
        "ATK-01 split-brain counterexample must be measured"
    );
    let cooperative_block = assertion_rows.iter().any(|row| {
        row.attack_case_id == "ATK-07" && row.parsed_actual == "CMV-017" && row.verdict == "PASS"
    });
    assert!(
        cooperative_block,
        "ATK-07 cooperative contention control must pass"
    );

    let ledger = ledger_json();
    if let Ok(path) = std::env::var("P47_LEDGER_OUT") {
        fs::write(&path, serde_json::to_vec_pretty(&ledger).unwrap()).expect("ledger written");
    }
    if let Ok(path) = std::env::var("P47_BINDING_OUT") {
        fs::write(
            &path,
            serde_json::to_vec_pretty(&bindings_json(&ledger)).unwrap(),
        )
        .expect("bindings written");
    }

    // Structural checks even when no output path is supplied.
    assert_eq!(ledger["independent_process_starts"], expected_launches());
    assert_eq!(ledger["spawn_event_count"], expected_launches());
    assert_eq!(ledger["schema"], "p47-authority-boundary-ledger-v1");
    assert!(ledger["counterexample_assertions"].as_u64().unwrap() >= 6);
    assert_eq!(ledger["control_assertions"].as_u64().unwrap(), 2);
    assert_eq!(ledger["not_executable_cases"].as_u64().unwrap(), 5);
}

fn bindings_json(ledger: &serde_json::Value) -> serde_json::Value {
    let ledger_digest = sha256_hex(&serde_json::to_vec(ledger).expect("canonical ledger bytes"));
    let launch_rows = ledger["launches"].as_array().expect("launches array");
    let assertion_rows = ledger["assertions"].as_array().expect("assertions array");
    let mut bindings = Vec::new();
    for (case, count) in CASE_LAUNCH_COUNTS {
        let head = case.split('_').next().unwrap();
        let number = head.trim_start_matches("xatk").trim_start_matches("xctl");
        let prefix = if head.starts_with("xatk") {
            "ATK-"
        } else {
            "CTL-"
        };
        let attack = format!("{prefix}{number}");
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
            "status": "EXECUTED",
            "launch_ids": case_launch_ids,
            "assertion_ids": assertion_ids,
            "artifact_digests": artifact_digests,
            "verdicts": verdicts,
            "mock_used": false,
        }));
    }
    for (case_id, reason, design_ref) in NOT_EXECUTABLE {
        bindings.push(serde_json::json!({
            "attack_case_id": case_id,
            "case_id": null,
            "status": "NOT_EXECUTABLE_UNDER_CURRENT_HOST",
            "launch_ids": [],
            "assertion_ids": [],
            "artifact_digests": [],
            "verdicts": [],
            "reason": reason,
            "missing_authorization": reason,
            "design_ref": design_ref,
            "mock_used": false,
        }));
    }
    serde_json::json!({
        "schema": "p47-attack-case-bindings-v1",
        "status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "generated_from": {
            "ledger_schema": "p47-authority-boundary-ledger-v1",
            "ledger_sha256": ledger_digest,
        },
        "summary": {
            "attack_cases_total": CASE_LAUNCH_COUNTS.len() + NOT_EXECUTABLE.len(),
            "executed_cases": CASE_LAUNCH_COUNTS.len(),
            "not_executable_cases": NOT_EXECUTABLE.len(),
            "independent_launches": expected_launches(),
            "unresolved": 0,
            "mocks_used": 0,
        },
        "bindings": bindings,
    })
}
