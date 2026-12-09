//! P46 cross-process cleanup/commit race evidence — XP46-01..XP46-18
//! (AF-PHASE-P46-EXECUTION@1 §8/§11, repaired by
//! AF-PHASE-P46-EVIDENCE-REPAIR@1 R1).
//!
//! The independent `p46-mutation-race-child` process exercises the unified
//! `writer.lock` exclusion domain through fixed roles and deterministic
//! phase-barrier files. The v2 ledger keeps the launch fact table
//! (`launches[]`, one row per successful `Command::spawn`) separate from the
//! assertion fact table (`assertions[]`, one row per logical check): multiple
//! assertions may reference one launch, but only through an explicit
//! `shared_execution_group`, and no assertion can mint a launch id. Every
//! launch carries the captured raw stdout/stderr bytes alongside their
//! recomputed SHA-256 digests, so process oracle cases bind to concrete
//! executions rather than binary names. The ledger is rewritten to
//! `P46_LEDGER_OUT` under a global mutex after each observation.
//!
//! SIGKILL stays gated by AF_P34_ENABLE_CRASH_EXPERIMENT and is asserted
//! NOT_RUN without it; no test in this file terminates a child by signal.

#[path = "p42_common/mod.rs"]
mod common;

use common::{
    GEN_DIR, OWNER, TMP_DIR, admitted_sandbox, fresh_sandbox, handoff, initialize, ordinary_commit,
};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// R1 repair: launch facts and assertion facts are separate tables. The
/// v1 ledger stored one mixed row per assertion and minted a fresh run id per
/// row, which let XP46-17's single spawn count twice as an independent start.
static LAUNCHES: OnceLock<Mutex<Vec<LaunchFact>>> = OnceLock::new();
static ASSERTIONS: OnceLock<Mutex<Vec<AssertionFact>>> = OnceLock::new();
/// One spawn event per successful `Command::spawn`, recorded at the only
/// spawn choke point so launches can never be cloned by assertion code.
static SPAWNS: OnceLock<Mutex<Vec<SpawnEvent>>> = OnceLock::new();
/// Per-case assertion counters keep assertion ids stable across runs even
/// though test threads interleave.
static ASSERT_SEQ: OnceLock<Mutex<std::collections::BTreeMap<String, u32>>> = OnceLock::new();
/// Case ids that have recorded at least one assertion. The accounting test
/// waits for the full case set so the parallel harness can never evaluate
/// run-level totals before every observation is in.
static CASES_SEEN: OnceLock<Mutex<std::collections::BTreeSet<String>>> = OnceLock::new();

fn launches() -> &'static Mutex<Vec<LaunchFact>> {
    LAUNCHES.get_or_init(|| Mutex::new(Vec::new()))
}

fn assertions() -> &'static Mutex<Vec<AssertionFact>> {
    ASSERTIONS.get_or_init(|| Mutex::new(Vec::new()))
}

fn spawns() -> &'static Mutex<Vec<SpawnEvent>> {
    SPAWNS.get_or_init(|| Mutex::new(Vec::new()))
}

/// A successful process spawn. Exactly one of these exists per real launch,
/// and every `LaunchFact` resolves to one of them.
#[derive(Debug, Clone)]
struct SpawnEvent {
    launch_id: String,
    child_pid: u32,
    command_role: String,
    command_argv: Vec<String>,
}

/// One row per real independent process start (R1, table 1).
#[derive(Debug, Clone)]
struct LaunchFact {
    launch_id: String,
    case_id: String,
    scenario_id: String,
    child_pid: u32,
    parent_pid: u32,
    command_role: String,
    command_argv: Vec<String>,
    input_digest: String,
    process_start_observed: bool,
    process_end_observed: bool,
    phase_barrier: String,
    exit_status: i32,
    raw_stdout: String,
    raw_stderr: String,
    raw_stdout_digest: String,
    raw_stderr_digest: String,
    file_state_before: Vec<String>,
    file_state_after: Vec<String>,
    evidence_level: &'static str,
    raw_byte_verification: &'static str,
}

/// One row per logical assertion (R1, table 2). It references a launch; it can
/// never create one.
#[derive(Debug, Clone)]
struct AssertionFact {
    assertion_id: String,
    case_id: String,
    scenario_id: String,
    launch_id: String,
    parsed_actual: String,
    expected: String,
    verdict: &'static str,
    cleanup_result: String,
    evidence_level: &'static str,
    shared_execution_group: Option<String>,
}

static SPAWN_SEQ: OnceLock<Mutex<std::collections::BTreeMap<String, u32>>> = OnceLock::new();

/// Group id -> ((scenario, expected, input digest) -> launch ids), used by the
/// accounting test to prove identical observations inside one group cannot
/// split across physical launches.
type GroupConsistency<'a> = std::collections::BTreeMap<
    &'a str,
    std::collections::BTreeMap<(&'a str, &'a str, &'a str), std::collections::BTreeSet<&'a str>>,
>;

fn child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P46_RACE_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p46-mutation-race-child");
    assert!(
        candidate.is_file(),
        "p46-mutation-race-child missing at {}; build it with cargo build --bin p46-mutation-race-child",
        candidate.display()
    );
    candidate
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn input_digest(scenario: &str, material: &[u8]) -> String {
    af_audit_runtime::integrity::frame_hash(&format!("p46.process.input.{scenario}"), material)
        .as_hex()
        .to_string()
}

fn file_state(root: &Path) -> Vec<String> {
    let mut rows = Vec::new();
    for dir in [GEN_DIR, TMP_DIR] {
        if let Ok(entries) = fs::read_dir(root.join(dir)) {
            for entry in entries.flatten() {
                rows.push(format!("{dir}/{}", entry.file_name().to_string_lossy()));
            }
        }
    }
    rows.sort();
    rows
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

struct ChildResult {
    launch_id: String,
    command_argv: Vec<String>,
    exit_status: i32,
    stdout: String,
    stderr: String,
    pid: u32,
}

/// A spawned child paired with the stable launch id minted at spawn time.
/// The id is case/role/sequence based, so it is reproducible across runs;
/// the PID is only a run-local cross-check, never the permanent key.
struct DeferredChild {
    inner: std::process::Child,
    launch_id: String,
    command_argv: Vec<String>,
}

impl DeferredChild {
    fn id(&self) -> u32 {
        self.inner.id()
    }
}

/// The single spawn choke point: every successful `Command::spawn` mints one
/// stable launch id and appends exactly one spawn event. No assertion code can
/// create a launch, and no launch is ever cloned with a different id.
fn spawn_deferred(role: &str, args: &[&str]) -> DeferredChild {
    let inner = Command::new(child_exe())
        .arg(role)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("race child spawns");
    let pid = inner.id();
    let case_id = std::thread::current()
        .name()
        .expect("test harness names the case thread")
        .to_string();
    // Per-case sequence: each case thread spawns its children in a fixed
    // order, so a case-local counter makes launch ids independent of
    // cross-thread scheduling. A process-global counter drifted when the
    // parallel harness interleaved cases differently across runs (found in
    // P47-0 under heavier load), which broke cross-run sidecar binding.
    let mut seq_map = SPAWN_SEQ
        .get_or_init(|| Mutex::new(std::collections::BTreeMap::new()))
        .lock()
        .unwrap();
    let seq = seq_map.entry(case_id.clone()).or_insert(0);
    *seq += 1;
    let seq = *seq;
    drop(seq_map);
    let launch_id = format!("p46-launch-{case_id}-{role}-{seq}");
    let command_argv = std::iter::once(role.to_string())
        .chain(args.iter().map(|arg| (*arg).to_string()))
        .collect::<Vec<_>>();
    spawns().lock().unwrap().push(SpawnEvent {
        launch_id: launch_id.clone(),
        child_pid: pid,
        command_role: role.to_string(),
        command_argv: command_argv.clone(),
    });
    DeferredChild {
        inner,
        launch_id,
        command_argv,
    }
}

fn await_child(child: DeferredChild) -> ChildResult {
    let pid = child.inner.id();
    let output = child.inner.wait_with_output().expect("race child runs");
    ChildResult {
        launch_id: child.launch_id,
        command_argv: child.command_argv,
        exit_status: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8(output.stdout).expect("utf-8 stdout"),
        stderr: String::from_utf8(output.stderr).expect("utf-8 stderr"),
        pid,
    }
}

fn spawn(role: &str, args: &[&str]) -> ChildResult {
    await_child(spawn_deferred(role, args))
}

fn parse_code(stdout: &str) -> String {
    stdout
        .split_whitespace()
        .find_map(|token| token.strip_prefix("code="))
        .unwrap_or("")
        .to_string()
}

fn parse_field(stdout: &str, key: &str) -> String {
    stdout
        .split_whitespace()
        .find_map(|token| token.strip_prefix(&format!("{key}=")))
        .unwrap_or("")
        .to_string()
}

#[allow(clippy::struct_field_names)]
struct Scenario {
    scenario_id: &'static str,
    role: &'static str,
    expected: String,
    input_material: Vec<u8>,
    barrier: String,
    shared_group: Option<String>,
}

/// Deterministic verdict rule shared with the independent Python validator.
/// `NOT_RUN` passes only while the crash experiment gate is absent. An `OK`
/// expectation is status-level: the in-test assertion is `status=OK` on the
/// raw child line, so it passes whenever the captured stdout really carries
/// that token (the precise kind remains in `parsed_actual`). Every other
/// assertion passes iff the parsed child actual equals the expected one.
fn assertion_verdict(expected: &str, parsed_actual: &str, raw_stdout: &str) -> &'static str {
    let passes = if expected == "NOT_RUN" {
        std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").is_err()
    } else if expected == parsed_actual {
        true
    } else {
        expected == "OK" && raw_stdout.contains("status=OK")
    };
    if passes { "PASS" } else { "FAIL" }
}

fn record(
    root: &Path,
    before: Vec<String>,
    scenario: &Scenario,
    result: &ChildResult,
    cleanup_result: String,
) {
    let case_id = std::thread::current()
        .name()
        .expect("test harness names the case thread")
        .to_string();
    assert!(
        case_id.starts_with("xp46_"),
        "case id comes from the test fn"
    );
    // Rejection lines carry `code=`; success lines carry `kind=`; either is a
    // real parsed actual, never an empty placeholder.
    let parsed_actual = {
        let code = parse_code(&result.stdout);
        if code.is_empty() {
            let kind = parse_field(&result.stdout, "kind");
            if kind.is_empty() {
                parse_field(&result.stdout, "status")
            } else {
                kind
            }
        } else {
            code
        }
    };
    assert!(
        !parsed_actual.is_empty(),
        "every assertion has a real actual"
    );
    let input_digest = input_digest(scenario.scenario_id, &scenario.input_material);
    let stdout_digest = sha256_hex(result.stdout.as_bytes());
    let stderr_digest = sha256_hex(result.stderr.as_bytes());

    // Table 1: one launch row per real spawn, keyed by the id minted at the
    // spawn choke point. A second assertion on the same launch (XP46-17) must
    // never clone it; the shared facts are checked for consistency instead.
    let mut launch_rows = launches().lock().unwrap();
    match launch_rows
        .iter()
        .find(|row| row.launch_id == result.launch_id)
    {
        None => launch_rows.push(LaunchFact {
            launch_id: result.launch_id.clone(),
            case_id: case_id.clone(),
            scenario_id: scenario.scenario_id.to_string(),
            child_pid: result.pid,
            parent_pid: std::process::id(),
            command_role: scenario.role.to_string(),
            command_argv: result.command_argv.clone(),
            input_digest: input_digest.clone(),
            process_start_observed: true,
            process_end_observed: true,
            phase_barrier: scenario.barrier.clone(),
            exit_status: result.exit_status,
            raw_stdout: result.stdout.clone(),
            raw_stderr: result.stderr.clone(),
            raw_stdout_digest: stdout_digest.clone(),
            raw_stderr_digest: stderr_digest.clone(),
            file_state_before: before,
            file_state_after: file_state(root),
            evidence_level: "RUNTIME_PROCESS",
            raw_byte_verification: "RAW_VERIFIED",
        }),
        Some(existing) => {
            assert_eq!(
                existing.child_pid, result.pid,
                "shared launch keeps one PID"
            );
            assert_eq!(
                existing.raw_stdout_digest, stdout_digest,
                "shared launch keeps one raw stdout digest"
            );
            assert_eq!(
                existing.raw_stderr_digest, stderr_digest,
                "shared launch keeps one raw stderr digest"
            );
            assert_eq!(
                existing.input_digest, input_digest,
                "shared launch keeps one input digest"
            );
        }
    }
    drop(launch_rows);

    // Table 2: one assertion row per logical check, referencing the launch.
    let mut seq_map = ASSERT_SEQ
        .get_or_init(|| Mutex::new(std::collections::BTreeMap::new()))
        .lock()
        .unwrap();
    let next = seq_map.entry(case_id.clone()).or_insert(0);
    *next += 1;
    let assertion_id = format!("{case_id}#{}", *next);
    drop(seq_map);
    CASES_SEEN
        .get_or_init(|| Mutex::new(std::collections::BTreeSet::new()))
        .lock()
        .unwrap()
        .insert(case_id.clone());
    let verdict = assertion_verdict(&scenario.expected, &parsed_actual, &result.stdout);
    let mut assertion_rows = assertions().lock().unwrap();
    assertion_rows.push(AssertionFact {
        assertion_id,
        case_id: case_id.clone(),
        scenario_id: scenario.scenario_id.to_string(),
        launch_id: result.launch_id.clone(),
        parsed_actual,
        expected: scenario.expected.clone(),
        verdict,
        cleanup_result,
        evidence_level: "RUNTIME_PROCESS",
        shared_execution_group: scenario.shared_group.clone(),
    });
    drop(assertion_rows);

    if let Ok(path) = std::env::var("P46_LEDGER_OUT") {
        let summary = ledger_summary();
        fs::write(path, serde_json::to_string_pretty(&summary).unwrap())
            .expect("ledger rewrite succeeds");
    }
}

/// Records the holder side of a barrier pair as its own real launch, linked
/// to the peer observation through a shared execution group.
#[allow(clippy::too_many_arguments)]
fn record_holder(
    root: &Path,
    before: Vec<String>,
    scenario_id: &'static str,
    role: &'static str,
    expected: &'static str,
    material: &[u8],
    barrier: &Path,
    result: &ChildResult,
    cleanup_result: &str,
    group: &str,
) {
    let scenario = Scenario {
        scenario_id,
        role,
        expected: expected.to_string(),
        input_material: material.to_vec(),
        barrier: barrier.to_string_lossy().into_owned(),
        shared_group: Some(group.to_string()),
    };
    record(root, before, &scenario, result, cleanup_result.to_string());
}

/// Historical v1 overcount facts, preserved for traceability. The archived
/// v1 artifact is append-only evidence; the independent validator recomputes
/// its hash from the archive path named here.
fn legacy_v1_reconciliation() -> serde_json::Value {
    serde_json::json!({
        "v1_schema": "p46-process-observation-ledger-v1",
        "archived_v1_ledger_path":
            "docs/implementation/evidence/p46-repair-logs/archive-pre-repair/process-observation-ledger.v1.json",
        "v1_records": 26,
        "v1_claimed_independent_process_starts": 26,
        "actual_independent_process_starts": 25,
        "v1_unique_child_pids": 25,
        "cloned_launch_rows": 2,
        "defect": "one XP46-17 spawn was recorded twice with distinct run ids; \
                   v1 independent_process_starts counted assertion rows instead of launches",
        "repair_charter": "AF-PHASE-P46-EVIDENCE-REPAIR@1 R1",
        "v1_artifact_is_append_only": true,
    })
}

fn ledger_summary() -> serde_json::Value {
    let launch_rows = launches().lock().unwrap();
    let assertion_rows = assertions().lock().unwrap();
    let spawn_events = spawns().lock().unwrap();
    let launch_ids: std::collections::BTreeSet<&str> =
        launch_rows.iter().map(|l| l.launch_id.as_str()).collect();
    let spawn_ids: std::collections::BTreeSet<&str> =
        spawn_events.iter().map(|s| s.launch_id.as_str()).collect();
    // Full spawn/launch equality is asserted by xp46_ledger_accounting after
    // every test has recorded; mid-suite barrier holders can legitimately be
    // observed after their peer, so serialization only reports both counts.
    debug_assert!(launch_ids.is_subset(&spawn_ids));
    let scenarios: std::collections::BTreeSet<&str> = assertion_rows
        .iter()
        .map(|a| a.scenario_id.as_str())
        .collect();
    let inputs: std::collections::BTreeSet<&str> = launch_rows
        .iter()
        .map(|l| l.input_digest.as_str())
        .collect();
    let actuals: std::collections::BTreeSet<&str> = assertion_rows
        .iter()
        .map(|a| a.parsed_actual.as_str())
        .collect();
    let shared_refs = assertion_rows
        .iter()
        .filter(|a| a.shared_execution_group.is_some())
        .count();
    let shared_groups: std::collections::BTreeSet<&str> = assertion_rows
        .iter()
        .filter_map(|a| a.shared_execution_group.as_deref())
        .collect();
    let crash_gate = if std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").is_ok() {
        "ENABLED"
    } else {
        "ABSENT"
    };
    serde_json::json!({
        "schema": "p46-process-observation-ledger-v2",
        "status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "crash_experiment_gate": crash_gate,
        "raw_byte_verification": "RAW_VERIFIED",
        "independent_process_starts": launch_rows.len(),
        "spawn_event_count": spawn_events.len(),
        "logical_process_assertions": assertion_rows.len(),
        "total_assertion_count": assertion_rows.len(),
        "unique_launch_ids": launch_ids.len(),
        "unique_scenarios": scenarios.len(),
        "unique_inputs": inputs.len(),
        "unique_actual_observations": actuals.len(),
        "shared_execution_reference_count": shared_refs,
        "shared_execution_group_count": shared_groups.len(),
        "thresholds": {
            "min_independent_process_starts": 24,
            "min_scenarios": 16,
            "min_inputs": 16,
            "require_blank_parsed_actuals": 0,
        },
        "legacy_v1_reconciliation": legacy_v1_reconciliation(),
        "launches": launch_rows.iter().map(|l| serde_json::json!({
            "launch_id": l.launch_id,
            "case_id": l.case_id,
            "scenario_id": l.scenario_id,
            "child_pid": l.child_pid,
            "parent_pid": l.parent_pid,
            "command_role": l.command_role,
            "command_argv": l.command_argv,
            "input_digest": l.input_digest,
            "process_start_observed": l.process_start_observed,
            "process_end_observed": l.process_end_observed,
            "phase_barrier": l.phase_barrier,
            "exit_status": l.exit_status,
            "raw_stdout": l.raw_stdout,
            "raw_stderr": l.raw_stderr,
            "raw_stdout_digest": l.raw_stdout_digest,
            "raw_stderr_digest": l.raw_stderr_digest,
            "file_state_before": l.file_state_before,
            "file_state_after": l.file_state_after,
            "evidence_level": l.evidence_level,
            "raw_byte_verification": l.raw_byte_verification,
        })).collect::<Vec<_>>(),
        "assertions": assertion_rows.iter().map(|a| serde_json::json!({
            "assertion_id": a.assertion_id,
            "case_id": a.case_id,
            "scenario_id": a.scenario_id,
            "launch_id": a.launch_id,
            "parsed_actual": a.parsed_actual,
            "expected": a.expected,
            "verdict": a.verdict,
            "cleanup_result": a.cleanup_result,
            "evidence_level": a.evidence_level,
            "shared_execution_group": a.shared_execution_group,
        })).collect::<Vec<_>>(),
    })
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

fn barrier_dir(root: &Path, name: &str) -> PathBuf {
    let dir = root.join("barriers").join(name);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn writer_hold(root: &Path, barrier: &Path) -> DeferredChild {
    spawn_deferred(
        "writer-hold",
        &[root.to_str().unwrap(), OWNER, barrier.to_str().unwrap()],
    )
}

fn cleanup_hold(root: &Path, barrier: &Path) -> DeferredChild {
    spawn_deferred(
        "cleanup-hold",
        &[root.to_str().unwrap(), OWNER, barrier.to_str().unwrap()],
    )
}

fn cleanup_once(root: &Path) -> ChildResult {
    spawn("cleanup-once", &[root.to_str().unwrap(), OWNER])
}

fn release(barrier: &Path, name: &str) {
    fs::write(barrier.join(name), b"release\n").unwrap();
}

// XP46-01 (CL-01): a writer holding the domain forces cleanup to defer.
#[test]
fn xp46_01_cleanup_defers_while_writer_holds_domain() {
    let root = genesis_store("xp4601", 2);
    let barrier = barrier_dir(&root, "xp4601");
    let before = file_state(&root);
    let writer = writer_hold(&root, &barrier);
    wait_for_phase(&barrier.join("writer-held"));
    let cleanup = cleanup_once(&root);
    release(&barrier, "writer-release");
    let writer = await_child(writer);
    assert_eq!(writer.exit_status, 0);
    assert_eq!(cleanup.exit_status, 0);
    assert_eq!(parse_code(&cleanup.stdout), "CMV-017");
    assert_eq!(file_state(&root), before, "zero removals under contention");
    record_holder(
        &root,
        before.clone(),
        "writer-hold-observed",
        "writer-hold",
        "RELEASED",
        b"xp46-01 writer hold",
        &barrier,
        &writer,
        "WRITER_RELEASED",
        "xp4601-pair",
    );
    let scenario = Scenario {
        scenario_id: "writer-hold-cleanup-defer",
        role: "cleanup-once",
        expected: "CMV-017".to_string(),
        input_material: b"xp46-01 contention input".to_vec(),
        barrier: barrier.to_string_lossy().into_owned(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &cleanup,
        "MAINTENANCE_DEFERRED".to_string(),
    );
}

// XP46-02 (CL-02): cleanup holding the domain blocks a writer guard request.
#[test]
fn xp46_02_writer_defers_while_cleanup_holds_domain() {
    let root = genesis_store("xp4602", 1);
    let barrier = barrier_dir(&root, "xp4602");
    let before = file_state(&root);
    let cleanup_hold_child = cleanup_hold(&root, &barrier);
    wait_for_phase(&barrier.join("cleanup-held"));
    let writer = await_child(writer_hold(&root, &barrier));
    assert_eq!(writer.exit_status, 1);
    assert_eq!(parse_code(&writer.stdout), "KLV-001");
    release(&barrier, "cleanup-release");
    let cleanup_hold_child = await_child(cleanup_hold_child);
    assert_eq!(cleanup_hold_child.exit_status, 0);
    record_holder(
        &root,
        before.clone(),
        "cleanup-hold-observed",
        "cleanup-hold",
        "RELEASED",
        b"xp46-02 cleanup hold",
        &barrier,
        &cleanup_hold_child,
        "CLEANUP_HOLD_RELEASED",
        "xp4602-pair",
    );
    let scenario = Scenario {
        scenario_id: "cleanup-hold-writer-defer",
        role: "writer-hold",
        expected: "KLV-001".to_string(),
        input_material: b"xp46-02 reverse contention".to_vec(),
        barrier: barrier.to_string_lossy().into_owned(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &writer,
        "WRITER_REJECTED".to_string(),
    );
}

// XP46-03 (CL-03): in-flight tmp material is protected while the writer holds.
#[test]
fn xp46_03_inflight_tmp_material_protected() {
    let root = genesis_store("xp4603", 1);
    let barrier = barrier_dir(&root, "xp4603");
    let tmp = root.join(TMP_DIR).join("gen-9.tmp");
    fs::write(&tmp, b"in-flight").unwrap();
    let before = file_state(&root);
    let writer = writer_hold(&root, &barrier);
    wait_for_phase(&barrier.join("writer-held"));
    let cleanup = cleanup_once(&root);
    release(&barrier, "writer-release");
    let writer = await_child(writer);
    assert_eq!(parse_code(&cleanup.stdout), "CMV-017");
    assert!(tmp.is_file());
    record_holder(
        &root,
        before.clone(),
        "writer-hold-inflight-observed",
        "writer-hold",
        "RELEASED",
        b"xp46-03 writer hold",
        &barrier,
        &writer,
        "WRITER_RELEASED",
        "xp4603-pair",
    );
    let scenario = Scenario {
        scenario_id: "inflight-tmp-protected",
        role: "cleanup-once",
        expected: "CMV-017".to_string(),
        input_material: b"xp46-03 tmp candidate".to_vec(),
        barrier: barrier.to_string_lossy().into_owned(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &cleanup,
        "MAINTENANCE_DEFERRED".to_string(),
    );
}

// XP46-04 (CL-04): a synced, unpublished generation survives contended cleanup.
#[test]
fn xp46_04_unpublished_generation_survives() {
    let root = genesis_store("xp4604", 1);
    let barrier = barrier_dir(&root, "xp4604");
    let staged = root.join(GEN_DIR).join("gen-9.snap");
    fs::write(&staged, b"synced-unpublished").unwrap();
    let before = file_state(&root);
    let writer = writer_hold(&root, &barrier);
    wait_for_phase(&barrier.join("writer-held"));
    let cleanup = cleanup_once(&root);
    release(&barrier, "writer-release");
    let writer = await_child(writer);
    assert_eq!(parse_code(&cleanup.stdout), "CMV-017");
    assert!(staged.is_file());
    record_holder(
        &root,
        before.clone(),
        "writer-hold-unpublished-observed",
        "writer-hold",
        "RELEASED",
        b"xp46-04 writer hold",
        &barrier,
        &writer,
        "WRITER_RELEASED",
        "xp4604-pair",
    );
    let scenario = Scenario {
        scenario_id: "unpublished-generation-protected",
        role: "cleanup-once",
        expected: "CMV-017".to_string(),
        input_material: b"xp46-04 staged generation".to_vec(),
        barrier: barrier.to_string_lossy().into_owned(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &cleanup,
        "MAINTENANCE_DEFERRED".to_string(),
    );
}

// XP46-05 (CL-05): the published head stays protected while the domain is held.
#[test]
fn xp46_05_published_head_protected_under_hold() {
    let root = genesis_store("xp4605", 2);
    let barrier = barrier_dir(&root, "xp4605");
    let before = file_state(&root);
    let writer = writer_hold(&root, &barrier);
    wait_for_phase(&barrier.join("writer-held"));
    let cleanup = cleanup_once(&root);
    release(&barrier, "writer-release");
    let writer = await_child(writer);
    assert_eq!(parse_code(&cleanup.stdout), "CMV-017");
    assert!(root.join(GEN_DIR).join("gen-3.snap").is_file());
    record_holder(
        &root,
        before.clone(),
        "writer-hold-head-observed",
        "writer-hold",
        "RELEASED",
        b"xp46-05 writer hold",
        &barrier,
        &writer,
        "WRITER_RELEASED",
        "xp4605-pair",
    );
    let scenario = Scenario {
        scenario_id: "published-head-protected",
        role: "cleanup-once",
        expected: "CMV-017".to_string(),
        input_material: b"xp46-05 head protection".to_vec(),
        barrier: barrier.to_string_lossy().into_owned(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &cleanup,
        "MAINTENANCE_DEFERRED".to_string(),
    );
}

// XP46-06 (CL-07): after a controlled writer exit, cleanup is re-admitted.
#[test]
fn xp46_06_cleanup_readmitted_after_writer_exit() {
    let root = genesis_store("xp4606", 1);
    let barrier = barrier_dir(&root, "xp4606");
    let before = file_state(&root);
    let writer = writer_hold(&root, &barrier);
    wait_for_phase(&barrier.join("writer-held"));
    release(&barrier, "writer-release");
    let writer = await_child(writer);
    let cleanup = cleanup_once(&root);
    assert_eq!(cleanup.exit_status, 0);
    assert!(cleanup.stdout.contains("status=OK"));
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
    record_holder(
        &root,
        before.clone(),
        "writer-hold-readmission-observed",
        "writer-hold",
        "RELEASED",
        b"xp46-06 writer hold",
        &barrier,
        &writer,
        "WRITER_RELEASED",
        "xp4606-pair",
    );
    let scenario = Scenario {
        scenario_id: "cleanup-readmission",
        role: "cleanup-once",
        expected: "OK".to_string(),
        input_material: b"xp46-06 re-admission".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &cleanup,
        "CLEANUP_COMPLETED".to_string(),
    );
}

// XP46-07: the race child refuses an out-of-contract role (CMV-048).
#[test]
fn xp46_07_unknown_role_refused() {
    let root = admitted_sandbox("xp4607");
    let before = file_state(&root);
    let result = spawn("shell-exec", &[root.to_str().unwrap(), OWNER]);
    assert_eq!(result.exit_status, 2);
    assert!(result.stdout.contains("P46_ERROR code=USAGE"));
    let scenario = Scenario {
        scenario_id: "role-contract-enforcement",
        role: "shell-exec",
        expected: "USAGE".to_string(),
        input_material: b"xp46-07 role whitelist".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &result,
        "ROLE_REJECTED".to_string(),
    );
}

// XP46-08: missing arguments are a usage failure, never a sandbox mutation.
#[test]
fn xp46_08_missing_arguments_usage_failure() {
    let root = admitted_sandbox("xp4608");
    let before = file_state(&root);
    let result = spawn("cleanup-once", &[root.to_str().unwrap()]);
    assert_eq!(result.exit_status, 2);
    assert!(result.stdout.contains("code=USAGE"));
    let scenario = Scenario {
        scenario_id: "usage-argument-validation",
        role: "cleanup-once",
        expected: "USAGE".to_string(),
        input_material: b"xp46-08 missing arg".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &result,
        "USAGE_FAILURE".to_string(),
    );
}

// XP46-09: a cross-process no-op on an empty store reports NO_CANDIDATES.
#[test]
fn xp46_09_cross_process_no_candidates() {
    let root = admitted_sandbox("xp4609");
    let before = file_state(&root);
    let result = cleanup_once(&root);
    assert_eq!(result.exit_status, 0);
    assert!(result.stdout.contains("kind=NO_CANDIDATES"));
    assert!(result.stdout.contains("candidates=0"));
    let scenario = Scenario {
        scenario_id: "cross-process-noop",
        role: "cleanup-once",
        expected: "NO_CANDIDATES".to_string(),
        input_material: b"xp46-09 empty sandbox".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &result,
        "NO_MUTATION_PERFORMED".to_string(),
    );
}

// XP46-10: a cross-process completed cleanup on a verified V1 store.
#[test]
fn xp46_10_cross_process_completed_cleanup() {
    let root = genesis_store("xp4610", 2);
    let before = file_state(&root);
    let result = cleanup_once(&root);
    assert_eq!(result.exit_status, 0);
    assert!(result.stdout.contains("kind=CLEANUP_COMPLETED"));
    assert!(result.stdout.contains("lock=CLEANUP_EXCLUSION_HELD"));
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
    let scenario = Scenario {
        scenario_id: "cross-process-completed",
        role: "cleanup-once",
        expected: "CLEANUP_COMPLETED".to_string(),
        input_material: b"xp46-10 v1 cleanup".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &result,
        "CLEANUP_COMPLETED".to_string(),
    );
}

// XP46-11: a corrupted genesis fails closed across the process boundary.
#[test]
fn xp46_11_corrupted_genesis_fail_closed() {
    let root = genesis_store("xp4611", 0);
    let proof = root.join(GEN_DIR).join("gen-1.snap");
    let bytes = fs::read(&proof).unwrap();
    fs::write(&proof, &bytes[..30.min(bytes.len())]).unwrap();
    let before = file_state(&root);
    let result = cleanup_once(&root);
    assert_eq!(parse_code(&result.stdout), "CPV-018");
    assert_eq!(file_state(&root), before);
    let scenario = Scenario {
        scenario_id: "cross-process-corrupted-genesis",
        role: "cleanup-once",
        expected: "CPV-018".to_string(),
        input_material: b"xp46-11 corruption".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &result,
        "CLEANUP_REJECTED".to_string(),
    );
}

// XP46-12: a foreign owner is rejected across the process boundary.
#[test]
fn xp46_12_foreign_owner_rejected() {
    let root = genesis_store("xp4612", 1);
    let before = file_state(&root);
    let result = spawn("cleanup-once", &[root.to_str().unwrap(), "foreign-owner"]);
    assert_eq!(parse_code(&result.stdout), "DLV-004");
    assert_eq!(file_state(&root), before);
    let scenario = Scenario {
        scenario_id: "cross-process-foreign-owner",
        role: "cleanup-once",
        expected: "DLV-004".to_string(),
        input_material: b"xp46-12 foreign owner".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &result,
        "CLEANUP_REJECTED".to_string(),
    );
}

// XP46-13: unknown provenance fails closed across the process boundary.
#[test]
fn xp46_13_unknown_provenance_fail_closed() {
    let root = admitted_sandbox("xp4613");
    fs::write(root.join(GEN_DIR).join("gen-1.snap"), b"not a real frame").unwrap();
    let before = file_state(&root);
    let result = cleanup_once(&root);
    assert_eq!(parse_code(&result.stdout), "CPV-020");
    assert_eq!(file_state(&root), before);
    let scenario = Scenario {
        scenario_id: "cross-process-unknown-provenance",
        role: "cleanup-once",
        expected: "CPV-020".to_string(),
        input_material: b"xp46-13 garbage frame".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &result,
        "CLEANUP_REJECTED".to_string(),
    );
}

// XP46-14: a hardlink alias to a protected inode is rejected cross-process.
#[test]
fn xp46_14_hardlink_alias_rejected() {
    let root = genesis_store("xp4614", 2);
    let alias = root.join(GEN_DIR).join("gen-7.snap");
    fs::hard_link(root.join(GEN_DIR).join("gen-1.snap"), &alias).unwrap();
    let before = file_state(&root);
    let result = cleanup_once(&root);
    assert_eq!(parse_code(&result.stdout), "CPV-032");
    assert_eq!(file_state(&root), before);
    let scenario = Scenario {
        scenario_id: "cross-process-hardlink-alias",
        role: "cleanup-once",
        expected: "CPV-032".to_string(),
        input_material: b"xp46-14 hardlink".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &result,
        "CLEANUP_REJECTED".to_string(),
    );
}

// XP46-15 (CL-13): a shared reader lock in this process blocks the child's
// exclusive cleanup attempt because flock is kernel-wide.
#[test]
fn xp46_15_reader_shared_lock_blocks_cleanup() {
    let root = genesis_store("xp4615", 1);
    let canonical = fs::canonicalize(&root).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(false)
        .truncate(false)
        .open(canonical.join("writer.lock"))
        .unwrap();
    lock.try_lock_shared().unwrap();
    let before = file_state(&root);
    let result = cleanup_once(&root);
    assert_eq!(parse_code(&result.stdout), "CMV-017");
    assert_eq!(file_state(&root), before);
    let scenario = Scenario {
        scenario_id: "reader-shared-blocks-cleanup",
        role: "cleanup-once",
        expected: "CMV-017".to_string(),
        input_material: b"xp46-15 reader quiescence".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(
        &root,
        before,
        &scenario,
        &result,
        "MAINTENANCE_DEFERRED".to_string(),
    );
}

// XP46-16 (CL-14): after a completed cleanup, a writer re-enters the domain.
#[test]
fn xp46_16_writer_reenters_after_cleanup() {
    let root = genesis_store("xp4616", 1);
    let first_before = file_state(&root);
    let first = cleanup_once(&root);
    assert!(first.stdout.contains("status=OK"));
    let first_scenario = Scenario {
        scenario_id: "cleanup-before-writer-reentry",
        role: "cleanup-once",
        expected: "OK".to_string(),
        input_material: b"xp46-16 first cleanup".to_vec(),
        barrier: "none".to_string(),
        shared_group: Some("xp4616-pair".to_string()),
    };
    record(
        &root,
        first_before,
        &first_scenario,
        &first,
        "CLEANUP_COMPLETED".to_string(),
    );
    let barrier = barrier_dir(&root, "xp4616");
    let before = file_state(&root);
    let writer = writer_hold(&root, &barrier);
    wait_for_phase(&barrier.join("writer-held"));
    let writer_pid = writer.id();
    assert!(writer_pid > 0, "the writer process really launched");
    release(&barrier, "writer-release");
    let finished = await_child(writer);
    assert_eq!(finished.exit_status, 0);
    assert!(finished.stdout.contains("P46_WRITER status=RELEASED"));
    let scenario = Scenario {
        scenario_id: "writer-reentry-after-cleanup",
        role: "writer-hold",
        expected: "RELEASED".to_string(),
        input_material: b"xp46-16 reentry".to_vec(),
        barrier: barrier.to_string_lossy().into_owned(),
        shared_group: Some("xp4616-pair".to_string()),
    };
    record(
        &root,
        before,
        &scenario,
        &finished,
        "WRITER_READMITTED".to_string(),
    );
}

// XP46-17: one launch supports two distinct assertions through an explicit
// shared execution group (CMV-045 disclosure).
#[test]
fn xp46_17_shared_execution_group_disclosed() {
    let root = admitted_sandbox("xp4617");
    let before = file_state(&root);
    let result = cleanup_once(&root);
    assert!(result.stdout.contains("kind=NO_CANDIDATES"));
    assert_eq!(parse_field(&result.stdout, "removed"), "0");
    for assertion in ["noop-kind", "zero-removal"] {
        let scenario = Scenario {
            scenario_id: "shared-execution-noop",
            role: "cleanup-once",
            expected: "NO_CANDIDATES".to_string(),
            input_material: b"xp46-17 shared launch".to_vec(),
            barrier: "none".to_string(),
            shared_group: Some(format!("xp4617-{assertion}")),
        };
        record(
            &root,
            before.clone(),
            &scenario,
            &result,
            "NO_MUTATION_PERFORMED".to_string(),
        );
    }
}

// XP46-18: SIGKILL stays NOT_RUN without the experiment gate.
#[test]
fn xp46_18_sigkill_not_run_without_gate() {
    assert!(std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").is_err());
    let root = admitted_sandbox("xp4618");
    let before = file_state(&root);
    let result = cleanup_once(&root);
    assert_eq!(result.exit_status, 0);
    let scenario = Scenario {
        scenario_id: "sigkill-gate-not-run",
        role: "cleanup-once",
        expected: "NOT_RUN".to_string(),
        input_material: b"xp46-18 no kill".to_vec(),
        barrier: "none".to_string(),
        shared_group: None,
    };
    record(&root, before, &scenario, &result, "NOT_RUN".to_string());
}

/// The 18 observation case fns whose records make up the run-level ledger.
const OBSERVATION_CASES: [&str; 18] = [
    "xp46_01_cleanup_defers_while_writer_holds_domain",
    "xp46_02_writer_defers_while_cleanup_holds_domain",
    "xp46_03_inflight_tmp_material_protected",
    "xp46_04_unpublished_generation_survives",
    "xp46_05_published_head_protected_under_hold",
    "xp46_06_cleanup_readmitted_after_writer_exit",
    "xp46_07_unknown_role_refused",
    "xp46_08_missing_arguments_usage_failure",
    "xp46_09_cross_process_no_candidates",
    "xp46_10_cross_process_completed_cleanup",
    "xp46_11_corrupted_genesis_fail_closed",
    "xp46_12_foreign_owner_rejected",
    "xp46_13_unknown_provenance_fail_closed",
    "xp46_14_hardlink_alias_rejected",
    "xp46_15_reader_shared_lock_blocks_cleanup",
    "xp46_16_writer_reenters_after_cleanup",
    "xp46_17_shared_execution_group_disclosed",
    "xp46_18_sigkill_not_run_without_gate",
];

/// Structural totals of this suite: 18 observation cases perform 25 real
/// spawns expressed as 26 logical assertions (XP46-17 contributes two
/// assertions on one launch).
const EXPECTED_LAUNCHES: usize = 25;
const EXPECTED_ASSERTIONS: usize = 26;

fn wait_for_all_cases() {
    for _ in 0..400 {
        let seen = CASES_SEEN
            .get_or_init(|| Mutex::new(std::collections::BTreeSet::new()))
            .lock()
            .unwrap();
        let all_cases = OBSERVATION_CASES.iter().all(|case| seen.contains(*case));
        drop(seen);
        // A case becomes visible on its first record while a second spawn can
        // still be awaiting its record in the same thread, so also wait for
        // the spawn/launch tables to converge at the structural totals.
        let launch_count = launches().lock().unwrap().len();
        let spawn_count = spawns().lock().unwrap().len();
        let assertion_count = assertions().lock().unwrap().len();
        if all_cases
            && launch_count == EXPECTED_LAUNCHES
            && spawn_count == EXPECTED_LAUNCHES
            && assertion_count == EXPECTED_ASSERTIONS
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("not every observation case recorded before ledger accounting");
}

// Final ledger accounting (R1 repair): launches and assertions are separate
// tables, every assertion resolves to a real launch, raw digests recompute
// from the captured raw bytes, and the summary counters match the tables.
#[test]
fn xp46_ledger_accounting_is_run_level() {
    wait_for_all_cases();
    let launch_rows = launches().lock().unwrap().clone();
    let assertion_rows = assertions().lock().unwrap().clone();
    let spawn_events = spawns().lock().unwrap().clone();

    // Table 1: one row per real spawn, stable ids, run-local unique PIDs.
    assert_eq!(
        launch_rows.len(),
        EXPECTED_LAUNCHES,
        "the fixed suite performs 25 real spawns; an over/under count means \
         an assertion cloned or lost a launch"
    );
    assert_eq!(
        spawn_events.len(),
        launch_rows.len(),
        "every successful spawn produces exactly one launch row"
    );
    let launch_ids: std::collections::BTreeSet<&str> =
        launch_rows.iter().map(|l| l.launch_id.as_str()).collect();
    let spawn_ids: std::collections::BTreeSet<&str> =
        spawn_events.iter().map(|s| s.launch_id.as_str()).collect();
    assert_eq!(launch_ids, spawn_ids, "launch ids derive only from spawns");
    // Spawn-time role/argv flow verbatim into the launch fact — a launch can
    // never claim a different invocation than the one the OS started.
    for event in &spawn_events {
        let launch = launch_rows
            .iter()
            .find(|l| l.launch_id == event.launch_id)
            .expect("spawn event resolves to a launch row");
        assert_eq!(launch.command_role, event.command_role);
        assert_eq!(launch.command_argv, event.command_argv);
        assert_eq!(launch.child_pid, event.child_pid);
    }
    let pids: std::collections::BTreeSet<u32> = launch_rows.iter().map(|l| l.child_pid).collect();
    assert_eq!(
        pids.len(),
        launch_rows.len(),
        "no PID is shared by launches"
    );
    let inputs: std::collections::BTreeSet<&str> = launch_rows
        .iter()
        .map(|l| l.input_digest.as_str())
        .collect();
    assert!(
        inputs.len() >= 16,
        "need 16 distinct inputs, got {inputs:?}"
    );
    for launch in &launch_rows {
        assert!(launch.process_start_observed && launch.process_end_observed);
        assert_eq!(launch.raw_stdout_digest.len(), 64);
        assert_eq!(launch.raw_stderr_digest.len(), 64);
        // The captured raw bytes really hash to the recorded digests.
        assert_eq!(
            sha256_hex(launch.raw_stdout.as_bytes()),
            launch.raw_stdout_digest
        );
        assert_eq!(
            sha256_hex(launch.raw_stderr.as_bytes()),
            launch.raw_stderr_digest
        );
        assert_eq!(launch.evidence_level, "RUNTIME_PROCESS");
        assert_eq!(launch.raw_byte_verification, "RAW_VERIFIED");
        assert_eq!(launch.parent_pid, std::process::id());
    }

    // Table 2: assertions only reference existing launches (no orphans and no
    // assertion-minted launches).
    let scenarios: std::collections::BTreeSet<&str> = assertion_rows
        .iter()
        .map(|a| a.scenario_id.as_str())
        .collect();
    assert!(
        scenarios.len() >= 16,
        "need 16 scenarios, got {scenarios:?}"
    );
    let assertion_ids: std::collections::BTreeSet<&str> = assertion_rows
        .iter()
        .map(|a| a.assertion_id.as_str())
        .collect();
    assert_eq!(
        assertion_ids.len(),
        assertion_rows.len(),
        "assertion ids unique"
    );
    assert_eq!(
        assertion_rows.len(),
        EXPECTED_ASSERTIONS,
        "the fixed suite records 26 logical assertions over 25 launches"
    );
    for assertion in &assertion_rows {
        assert!(
            launch_ids.contains(assertion.launch_id.as_str()),
            "orphan assertion {} references unknown launch {}",
            assertion.assertion_id,
            assertion.launch_id
        );
        assert!(
            !assertion.parsed_actual.is_empty(),
            "blank actuals stay impossible"
        );
        assert_eq!(assertion.verdict, "PASS", "every recorded assertion passes");
        assert_eq!(assertion.evidence_level, "RUNTIME_PROCESS");
    }

    // Shared-execution rule: inside one group, assertions with identical
    // (scenario, expected, input) must resolve to one physical launch.
    // Distinct barrier-pair observations legitimately use distinct launches.
    let launch_by_id = launch_rows
        .iter()
        .map(|l| (l.launch_id.as_str(), l))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut group_keys: GroupConsistency = std::collections::BTreeMap::new();
    for assertion in assertion_rows
        .iter()
        .filter(|a| a.shared_execution_group.is_some())
    {
        let group = assertion.shared_execution_group.as_deref().unwrap();
        let launch = launch_by_id[assertion.launch_id.as_str()];
        let key = (
            assertion.scenario_id.as_str(),
            assertion.expected.as_str(),
            launch.input_digest.as_str(),
        );
        group_keys
            .entry(group)
            .or_default()
            .entry(key)
            .or_default()
            .insert(assertion.launch_id.as_str());
    }
    for (group, by_key) in &group_keys {
        for (key, launch_ids) in by_key {
            assert_eq!(
                launch_ids.len(),
                1,
                "group {group} splits identical observation {key:?} across physical launches"
            );
        }
    }
    let shared_refs = assertion_rows
        .iter()
        .filter(|a| a.shared_execution_group.is_some())
        .count();
    assert!(shared_refs >= 2, "shared execution groups are disclosed");

    // XP46-17 specifically: two assertions, one launch.
    let xp4617 = assertion_rows
        .iter()
        .filter(|a| a.case_id.starts_with("xp46_17"))
        .collect::<Vec<_>>();
    assert_eq!(xp4617.len(), 2, "XP46-17 keeps its two logical assertions");
    let shared_launch: std::collections::BTreeSet<&str> =
        xp4617.iter().map(|a| a.launch_id.as_str()).collect();
    assert_eq!(
        shared_launch.len(),
        1,
        "XP46-17 binds both assertions to one launch"
    );

    // If the driver configured a ledger path, the accounting test owns the
    // final rewrite (all cases have recorded) so the artifact cannot lag the
    // in-memory tables by one observation.
    if let Ok(path) = std::env::var("P46_LEDGER_OUT") {
        let final_summary = ledger_summary();
        fs::write(&path, serde_json::to_string_pretty(&final_summary).unwrap())
            .expect("final ledger rewrite succeeds");
        let text = fs::read_to_string(path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["schema"], "p46-process-observation-ledger-v2");
        assert_eq!(value["independent_process_starts"], launch_rows.len());
        assert_eq!(value["logical_process_assertions"], assertion_rows.len());
        assert_eq!(
            value["launches"].as_array().unwrap().len(),
            launch_rows.len()
        );
        assert_eq!(
            value["assertions"].as_array().unwrap().len(),
            assertion_rows.len()
        );
        assert!(value["unique_scenarios"].as_u64().unwrap() >= 16);
        assert_eq!(
            value["legacy_v1_reconciliation"]["actual_independent_process_starts"],
            25
        );
    }
}
