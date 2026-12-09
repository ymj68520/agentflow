//! Round32 Fenced Execution Takeover & Resumable Runs targeted acceptance.
//! Deterministic local adapters only; zero Provider/MCP/network/credentials.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use af_composition::durable_ledger::{GlobalLedgerEntry, GlobalResourceLedgerStore};
use af_composition::durable_run::{DurableRunError, DurableRunStore};
use af_composition::durable_takeover::{
    FACT_KIND_R32_EFFECT_DISPATCH, FACT_KIND_R32_EFFECT_OCCUPANCY, FACT_KIND_R32_EFFECT_RECEIPT,
    FACT_KIND_R32_OWNER_ACQUIRE, R32HostAuthority, R32HostExitReceipt, recovery_view_json,
    verify_r32_facts,
};
use af_composition::invocation::{EffectExecutionMode, MonotonicClock};
use af_composition::{
    AdapterBindingRequest, AdapterHandler, AdapterIdentity, AdapterKind, AdapterRegistry,
    CompileWorld, DeferredEffectQueue, EchoToolAdapter, ExecutionFacility, RunRepository,
    ToolAdapter, ToolRequest, ToolResult, WorkflowDocument,
};
use serde_json::json;

const SANDBOX_BASE: &str = "target/r32-fenced-takeover-tests";

fn save_process_output(approved: &Path, label: &str, output: &std::process::Output) {
    std::fs::write(approved.join(format!("{label}-stdout.log")), &output.stdout)
        .expect("save process stdout");
    std::fs::write(approved.join(format!("{label}-stderr.log")), &output.stderr)
        .expect("save process stderr");
}

fn supervised_output(
    mut command: Command,
    authority: &R32HostAuthority,
    run_root: &Path,
    run_id: &str,
    expected_generation: u64,
) -> Output {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn supervised host");
    let mut owner_release = None;
    for _ in 0..300 {
        if let Ok(view) = DurableRunStore::open_view_from_store(run_root, run_id)
            && let Ok(state) = verify_r32_facts(run_id, view.facts())
            && let Some(owner) = state.current_owner()
        {
            if owner.owner_generation != expected_generation {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            if let Some(release) = state
                .releases
                .iter()
                .find(|release| release.owner_generation == owner.owner_generation)
            {
                owner_release = Some((owner.clone(), release.clone()));
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some((owner, release)) = owner_release else {
        let status = child.wait().expect("wait failed host");
        let mut stdout = String::new();
        let mut stderr = String::new();
        child
            .stdout
            .take()
            .expect("stdout")
            .read_to_string(&mut stdout)
            .expect("stdout text");
        child
            .stderr
            .take()
            .expect("stderr")
            .read_to_string(&mut stderr)
            .expect("stderr text");
        panic!(
            "supervised host must persist OwnerRelease; status={status}; stdout={stdout}; stderr={stderr}"
        );
    };
    authority
        .observe_child_exit(run_root, &owner, &release, &mut child)
        .expect("actual Child::wait exit receipt");
    let status = child.wait().expect("read cached child exit status");
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    child
        .stdout
        .take()
        .expect("child stdout")
        .read_to_end(&mut stdout)
        .expect("stdout bytes");
    child
        .stderr
        .take()
        .expect("child stderr")
        .read_to_end(&mut stderr)
        .expect("stderr bytes");
    Output {
        status,
        stdout,
        stderr,
    }
}

fn unused_exit_receipt() -> R32HostExitReceipt {
    R32HostExitReceipt {
        run_id: String::new(),
        store_identity: String::new(),
        run_root: String::new(),
        owner_generation: 0,
        owner_id: String::new(),
        process_id: 0,
        exit_code: -1,
        previous_release_digest: String::new(),
        observation: "not_used_legacy_owner_missing".to_owned(),
        signature: String::new(),
    }
}

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    WorkflowDocument::parse(&std::fs::read_to_string(path).expect("workflow bytes"))
        .expect("workflow parse")
}

fn inputs(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn sandbox(name: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

fn copy_tree(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("copy target");
    for entry in std::fs::read_dir(source).expect("copy source") {
        let entry = entry.expect("copy entry");
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == ".r32-host-authority.json" || name.starts_with(".r32-host-exit-") {
            continue;
        }
        let destination = target.join(entry.file_name());
        if entry.file_type().expect("copy type").is_dir() {
            copy_tree(&entry.path(), &destination);
        } else {
            std::fs::copy(entry.path(), destination).expect("copy file");
        }
    }
}

fn corrupt_first_file_containing(root: &Path, needle: &[u8]) -> bool {
    for entry in std::fs::read_dir(root).expect("corruption candidates") {
        let entry = entry.expect("corruption entry");
        if entry.file_type().expect("corruption type").is_dir() {
            if corrupt_first_file_containing(&entry.path(), needle) {
                return true;
            }
            continue;
        }
        let mut bytes = std::fs::read(entry.path()).expect("corruption read");
        if let Some(index) = bytes
            .windows(needle.len())
            .position(|window| window == needle)
        {
            bytes[index] ^= 1;
            std::fs::write(entry.path(), bytes).expect("corruption write");
            return true;
        }
    }
    false
}

fn echo_handler() -> (AdapterRegistry, AdapterHandler) {
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(std::sync::Arc::new(
            EchoToolAdapter::new("echo-r32", "v1", "r32").expect("echo adapter"),
        ))
        .expect("register echo");
    let snapshot = registry
        .bind(&[AdapterBindingRequest {
            component: "echo-tool",
            adapter_id: "echo-r32",
            role: "tool",
        }])
        .expect("bind echo");
    let handler = AdapterHandler::new(&registry, snapshot).expect("typed handler");
    (registry, handler)
}

struct FiniteLatch {
    state: Mutex<(bool, bool)>,
    cv: Condvar,
}

impl FiniteLatch {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((false, false)),
            cv: Condvar::new(),
        })
    }

    fn wait_until_entered(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        let mut guard = self.state.lock().expect("latch lock");
        while !guard.0 {
            if start.elapsed() >= timeout {
                return false;
            }
            let (next, _) = self
                .cv
                .wait_timeout(guard, Duration::from_millis(100))
                .expect("latch wait");
            guard = next;
        }
        true
    }

    fn release(&self) {
        let mut guard = self.state.lock().expect("latch lock");
        guard.1 = true;
        self.cv.notify_all();
    }

    fn enter_and_wait(&self, timeout: Duration) {
        let start = Instant::now();
        let mut guard = self.state.lock().expect("latch lock");
        guard.0 = true;
        self.cv.notify_all();
        while !guard.1 {
            if start.elapsed() >= timeout {
                break;
            }
            let (next, _) = self
                .cv
                .wait_timeout(guard, Duration::from_millis(100))
                .expect("latch wait");
            guard = next;
        }
    }
}

struct LatchedToolAdapter {
    identity: AdapterIdentity,
    latch: Arc<FiniteLatch>,
    calls: Arc<AtomicUsize>,
}

impl ToolAdapter for LatchedToolAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, _request: &ToolRequest) -> ToolResult {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.latch.enter_and_wait(Duration::from_secs(60));
        ToolResult::Observation {
            observation: "latched-tool-ok".to_owned(),
        }
    }
}

fn start_echo_run(approved: &Path, run_root: &Path, run_id: &str) -> RunRepository {
    let authority = R32HostAuthority::open(approved).expect("host authority");
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    repo.set_historical_access_context("sess-r32-a", "proj-r32-a");
    repo.enable_durable_store(run_root);
    repo.prepare_run(
        &load("workflow-output"),
        &inputs(&[("topic", "r32-authority")]),
        Some(run_id),
    )
    .expect("prepare");
    let owner_id = authority.new_owner_id("initial");
    let access = repo.historical_access_context().clone();
    let grant = authority
        .issue_grant(run_root, run_id, &access, "execute_initial", &owner_id)
        .expect("initial grant");
    let (_registry, handler) = echo_handler();
    repo.start_driver_with_handler_r32(run_id, handler, &authority, &grant)
        .expect("R32 start");
    repo
}

#[test]
fn r32_typed_start_commits_pre_send_occupancy_dispatch_receipt_and_owned_turns() {
    let approved = sandbox("typed-start/approved");
    let run_root = approved.join("runs");
    let authority = R32HostAuthority::open(&approved).expect("host authority");
    let world = CompileWorld::load().expect("world");
    let document = load("workflow-output");
    let run_inputs = inputs(&[("topic", "fenced-aurora")]);
    let run_id = "r32-typed-start";

    let mut repo = RunRepository::new(world);
    repo.set_historical_access_context("sess-r32-a", "proj-r32-a");
    repo.enable_durable_store(&run_root);
    repo.prepare_run(&document, &run_inputs, Some(run_id))
        .expect("prepare");
    let owner_id = authority.new_owner_id("initial");
    let access = repo.historical_access_context().clone();
    let grant = authority
        .issue_grant(&run_root, run_id, &access, "execute_initial", &owner_id)
        .expect("initial grant");
    let (_registry, handler) = echo_handler();
    repo.start_driver_with_handler_r32(run_id, handler, &authority, &grant)
        .expect("R32 typed start");

    let boot = repo.durable_status(run_id).expect("boot status");
    assert_eq!(boot.mirrored_turns, 1, "bootstrap must be committed");
    let boot_facts = repo.durable_facts(run_id).expect("boot facts");
    assert!(
        boot_facts
            .iter()
            .any(|fact| fact.fact_kind == FACT_KIND_R32_OWNER_ACQUIRE)
    );

    let advanced = repo.advance_run(run_id, 16).expect("drive to terminal");
    assert_eq!(advanced.terminal.as_deref(), Some("succeeded"));
    let facts = repo.durable_facts(run_id).expect("facts");
    for kind in [
        FACT_KIND_R32_EFFECT_OCCUPANCY,
        FACT_KIND_R32_EFFECT_DISPATCH,
        FACT_KIND_R32_EFFECT_RECEIPT,
    ] {
        assert_eq!(
            facts.iter().filter(|fact| fact.fact_kind == kind).count(),
            1,
            "exactly one real Echo effect must have {kind}"
        );
    }
    let state = verify_r32_facts(run_id, &facts).expect("R32 relation verification");
    assert_eq!(
        state.current_owner().map(|owner| owner.owner_generation),
        Some(1)
    );
    assert!(state.unknown_effects().is_empty());
    let view = recovery_view_json(&state);
    assert_eq!(view["effect_fact_counts"]["receipt"], json!(1));
    assert_eq!(view["owner_generation"], json!(1));

    // A fresh read-only open verifies the same full history; no in-memory
    // StoreState copy is used as recovery evidence.
    let disk = DurableRunStore::open_view_from_store(&run_root, run_id).expect("fresh disk open");
    assert_eq!(disk.status().mirrored_turns, boot.mirrored_turns + 3);
    verify_r32_facts(run_id, disk.facts()).expect("fresh disk relation verification");
}

#[test]
fn r32_real_sequential_os_processes_transfer_owner_and_resume_same_run() {
    let approved = sandbox("cross-process/approved");
    let run_root = approved.join("runs");
    let authority = R32HostAuthority::open(&approved).expect("host authority");
    let binary = env!("CARGO_BIN_EXE_af-resume-r32");
    let run_id = "r32-sequential-handoff";
    let common = [
        "--approved-root",
        approved.to_str().unwrap(),
        "--run-root",
        run_root.to_str().unwrap(),
        "--run-id",
        run_id,
    ];

    // `output()` waits and reaps Process A. No kill/crash experiment is used.
    let mut command = Command::new(binary);
    command.arg("process-a").args(common);
    let process_a = supervised_output(command, &authority, &run_root, run_id, 1);
    assert_eq!(
        process_a.status.code(),
        Some(0),
        "Process A failed: stdout={} stderr={}",
        String::from_utf8_lossy(&process_a.stdout),
        String::from_utf8_lossy(&process_a.stderr)
    );
    let a_json: serde_json::Value = serde_json::from_slice(&process_a.stdout).expect("A JSON");
    save_process_output(&approved, "process-a", &process_a);
    assert_eq!(a_json["ok"], true);
    assert_eq!(a_json["receipts_before_handoff"], 1);
    assert_eq!(a_json["model_calls"], 0);
    assert_eq!(a_json["tool_calls"], 1);
    let old_pid: u32 = a_json["pid"]
        .as_u64()
        .unwrap()
        .try_into()
        .expect("pid fits u32");

    let disk = DurableRunStore::open_view_from_store(&run_root, run_id).expect("disk after A");
    let access = disk.history_r31().expect("history").access;
    let new_owner = authority.new_owner_id("process-b");
    let grant = authority
        .issue_grant(&run_root, run_id, &access, "execution_takeover", &new_owner)
        .expect("takeover grant");
    let mut command = Command::new(binary);
    command
        .arg("process-b")
        .args(common)
        .args(["--grant-json", &grant.to_json().to_string()]);
    let process_b = supervised_output(command, &authority, &run_root, run_id, 2);
    if !process_b.status.success() {
        let failed_disk = DurableRunStore::open_view_from_store(&run_root, run_id)
            .expect("open failed handoff store");
        for fact in failed_disk.facts().iter().rev().take(8).rev() {
            eprintln!(
                "failed-fact seq={} kind={} identity={} material-prefix={}",
                fact.stream_seq,
                fact.fact_kind,
                fact.identity,
                fact.material.chars().take(180).collect::<String>()
            );
        }
    }
    assert_eq!(
        process_b.status.code(),
        Some(0),
        "Process B failed: stdout={} stderr={}",
        String::from_utf8_lossy(&process_b.stdout),
        String::from_utf8_lossy(&process_b.stderr)
    );
    let b_json: serde_json::Value = serde_json::from_slice(&process_b.stdout).expect("B JSON");
    save_process_output(&approved, "process-b", &process_b);
    assert_eq!(b_json["ok"], true);
    assert_eq!(b_json["run_id"], a_json["run_id"]);
    assert_ne!(b_json["pid"].as_u64().unwrap(), u64::from(old_pid));
    assert_eq!(b_json["terminal"], "succeeded");
    assert_eq!(b_json["receipts"], 3);
    assert_eq!(
        b_json["model_calls"], 1,
        "B must execute only the final Model call"
    );
    assert_eq!(b_json["tool_calls"], 1);
    assert!(b_json["turns"].as_u64().unwrap() > a_json["turns_before_handoff"].as_u64().unwrap());
    assert_eq!(b_json["final"]["owner_generation"], 2);
    assert_eq!(b_json["replay_turns"], b_json["turns"]);
    assert_eq!(b_json["replay_handler_calls"], 0);
    assert!(
        b_json["replay_outputs"]
            .as_object()
            .expect("replay outputs object")
            .values()
            .any(|value| value
                .as_str()
                .is_some_and(|text| text.contains("model-r32-final"))),
        "final restored output must be continuous with the final Model call"
    );
    assert!(b_json["replay_checkpoints"].as_u64().unwrap() > 0);

    // Replaying the same one-shot takeover grant cannot mint another owner.
    let replayed = Command::new(binary)
        .arg("process-b")
        .args(common)
        .args(["--grant-json", &grant.to_json().to_string()])
        .output()
        .expect("spawn grant-replay counterexample");
    assert!(
        !replayed.status.success(),
        "reused takeover grant was accepted"
    );
    let replayed_text = String::from_utf8(replayed.stdout).expect("replay stdout");
    assert!(
        replayed_text.contains("r32_takeover_grant_replayed"),
        "unexpected replay error: {replayed_text}"
    );
    let after_replay = DurableRunStore::open_view_from_store(&run_root, run_id)
        .expect("store after rejected grant replay");
    assert_eq!(
        verify_r32_facts(run_id, after_replay.facts())
            .expect("facts")
            .current_owner()
            .map(|owner| owner.owner_generation),
        Some(2)
    );

    let evidence = approved.join("handoff-evidence.json");
    std::fs::write(
        &evidence,
        serde_json::to_string_pretty(&serde_json::json!({
            "process_a": a_json,
            "process_b": b_json,
            "process_a_exit_code": process_a.status.code(),
            "process_b_exit_code": process_b.status.code(),
            "real_sequential_os_processes": true,
            "provider_calls": 0,
            "mcp_calls": 0,
        }))
        .expect("evidence JSON"),
    )
    .expect("write handoff evidence");
    assert!(evidence.is_file());
}

#[test]
fn r32_unknown_effect_receipt_restore_and_stale_writer_matrix() {
    let binary = env!("CARGO_BIN_EXE_af-resume-r32");
    for (mode, unknown) in [
        ("unknown-a", true),
        ("receipt-a", false),
        ("disk-ahead-a", false),
    ] {
        let approved = sandbox(&format!("effect-recovery/{mode}/approved"));
        let run_root = approved.join("runs");
        let authority = R32HostAuthority::open(&approved).expect("authority");
        let run_id = "r32-effect-recovery";
        let common = [
            "--approved-root",
            approved.to_str().unwrap(),
            "--run-root",
            run_root.to_str().unwrap(),
            "--run-id",
            run_id,
        ];
        let mut command = Command::new(binary);
        command.arg(mode).args(common);
        let a = supervised_output(command, &authority, &run_root, run_id, 1);
        assert_eq!(
            a.status.code(),
            Some(0),
            "A failed: {} {}",
            String::from_utf8_lossy(&a.stdout),
            String::from_utf8_lossy(&a.stderr)
        );
        let a_json: serde_json::Value = serde_json::from_slice(&a.stdout).expect("A JSON");
        save_process_output(&approved, "process-a", &a);
        assert_eq!(
            a_json["unknown_effects"].as_u64().unwrap(),
            u64::from(unknown)
        );
        assert_eq!(
            a_json["receipts_before_handoff"].as_u64().unwrap(),
            u64::from(mode == "receipt-a")
        );
        if mode == "disk-ahead-a" {
            assert_eq!(a_json["disk_ahead_of_memory"], true);
        }
        let disk = DurableRunStore::open_view_from_store(&run_root, run_id).expect("disk after A");
        let access = disk.history_r31().expect("history").access;
        let owner_id = authority.new_owner_id("recovery-b");
        let grant = authority
            .issue_grant(&run_root, run_id, &access, "execution_takeover", &owner_id)
            .expect("takeover grant");
        let mut command = Command::new(binary);
        command
            .arg("process-b")
            .args(common)
            .args(["--grant-json", &grant.to_json().to_string()]);
        let b = supervised_output(command, &authority, &run_root, run_id, 2);
        assert_eq!(
            b.status.code(),
            Some(0),
            "B failed: {} {}",
            String::from_utf8_lossy(&b.stdout),
            String::from_utf8_lossy(&b.stderr)
        );
        let b_json: serde_json::Value = serde_json::from_slice(&b.stdout).expect("B JSON");
        save_process_output(&approved, "process-b", &b);
        if unknown {
            assert_eq!(b_json["recovery_blocked"], true);
            assert_eq!(b_json["automatic_retry"], false);
            assert_eq!(b_json["model_calls"], 0);
            assert_eq!(b_json["tool_calls"], 0);

            // Process C may act only through the formal ManualRecoveryResolution
            // path after B's controlled release; this is not automatic retry.
            let manual_owner = authority.new_owner_id("manual-recovery-c");
            let manual_grant = authority
                .issue_grant(
                    &run_root,
                    run_id,
                    &access,
                    "execution_takeover",
                    &manual_owner,
                )
                .expect("manual takeover grant");
            let mut command = Command::new(binary);
            command
                .arg("manual-recover-b")
                .args(common)
                .args(["--grant-json", &manual_grant.to_json().to_string()]);
            let c = supervised_output(command, &authority, &run_root, run_id, 3);
            assert_eq!(
                c.status.code(),
                Some(0),
                "manual recovery C failed: {} {}",
                String::from_utf8_lossy(&c.stdout),
                String::from_utf8_lossy(&c.stderr)
            );
            let c_json: serde_json::Value = serde_json::from_slice(&c.stdout).expect("C JSON");
            save_process_output(&approved, "process-c-manual", &c);
            assert_eq!(c_json["manual_recovery"], true);
            assert_eq!(c_json["terminal"], "succeeded");
            assert_eq!(c_json["final"]["owner_generation"], 3);
            assert_eq!(c_json["receipts"], 3);
            assert_eq!(c_json["tool_calls"], 2);
            assert_eq!(c_json["model_calls"], 1);
            assert_eq!(c_json["replay_turns"], c_json["turns"]);
        } else {
            assert_eq!(b_json["terminal"], "succeeded");
            assert_eq!(b_json["receipts"], 3);
            assert_eq!(b_json["model_calls"], 1);
            assert_eq!(
                b_json["tool_calls"].as_u64().unwrap(),
                if mode == "disk-ahead-a" { 2 } else { 1 }
            );
            assert_eq!(b_json["final"]["owner_generation"], 2);

            // A stale owner cannot append even a well-formed old Effect fact.
            if mode == "receipt-a" {
                let binding = disk.binding().clone();
                let mut stale_store =
                    DurableRunStore::open(&run_root, &binding).expect("stale handle");
                let current = verify_r32_facts(run_id, stale_store.facts()).expect("current facts");
                let mut stale = current
                    .effects
                    .iter()
                    .find(|effect| effect.phase == "occupancy" && effect.owner_generation == 1)
                    .expect("old occupancy")
                    .clone();
                stale.occupancy_ordinal = 99;
                stale.detail = "stale-writer-after-takeover".to_owned();
                let generation = stale_store.status().generation;
                let error = stale_store
                    .record_r32_effect(&stale)
                    .expect_err("stale Owner must not append after owner generation 2");
                assert!(error.to_string().contains("owner"), "{error}");
                assert_eq!(stale_store.status().generation, generation);
            }

            // Same Run cannot be restored with a different Adapter closure.
            let other_owner = authority.new_owner_id("wrong-adapter");
            let wrong_grant = authority
                .issue_grant(
                    &run_root,
                    run_id,
                    &access,
                    "execution_takeover",
                    &other_owner,
                )
                .expect("grant for wrong adapter counterexample");
            let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
            repo.enable_durable_store(&run_root);
            let (_registry, wrong_handler) = echo_handler();
            let current_view =
                DurableRunStore::open_view_from_store(&run_root, run_id).expect("current view");
            let current_state = verify_r32_facts(run_id, current_view.facts()).expect("current");
            let current_owner = current_state.current_owner().expect("current owner");
            let current_release = current_state
                .releases
                .iter()
                .find(|release| release.owner_generation == current_owner.owner_generation)
                .expect("current release");
            let exit_receipt = authority
                .load_exit_receipt(&run_root, current_owner, current_release)
                .expect("host-held current exit receipt");
            repo.recover_run_r32(
                run_id,
                wrong_handler,
                &authority,
                &wrong_grant,
                &exit_receipt,
            )
            .expect_err("historical Adapter dependency mismatch must refuse");
            let after = DurableRunStore::open_view_from_store(&run_root, run_id).expect("after");
            assert_eq!(
                verify_r32_facts(run_id, after.facts())
                    .expect("facts")
                    .current_owner()
                    .map(|owner| owner.owner_generation),
                Some(2),
                "failed recovery must not acquire owner generation 3"
            );
            if mode == "receipt-a" {
                let corrupt_root = approved.join("corrupted-store");
                copy_tree(&run_root, &corrupt_root);
                assert!(
                    corrupt_first_file_containing(&corrupt_root, b"r32.turn-authority"),
                    "a real protected fact record must be corrupted for this counterexample"
                );
                DurableRunStore::open_view_from_store(&corrupt_root, run_id)
                    .expect_err("single-byte protected-record corruption must fail fresh open");
            }
        }
    }
}

#[test]
fn r32_access_grant_and_unique_global_ledger_root_reject_forgery() {
    let approved = sandbox("authority-matrix/approved");
    let other = approved.join("other-approved");
    let run_root = approved.join("runs");
    let run_id = "r32-authority-matrix";
    let authority = R32HostAuthority::open(&approved).expect("authority");
    let repo = start_echo_run(&approved, &run_root, run_id);

    // Self-reported CLI/session labels are not authorization, even when exact.
    let self_reported = DurableRunStore::open_view_authorized(
        &run_root,
        run_id,
        Some("sess-r32-a"),
        Some("proj-r32-a"),
        None,
    )
    .expect_err("self-reported Session/Project must not open history");
    assert!(matches!(self_reported, DurableRunError::AccessDenied(_)));

    let grant = repo.issue_historical_grant(run_id).expect("read grant");
    let mut forged = grant.clone();
    forged.host_capability.clear();
    let forged_error =
        DurableRunStore::open_view_authorized(&run_root, run_id, None, None, Some(&forged))
            .expect_err("public correlation token alone is insufficient");
    assert!(matches!(forged_error, DurableRunError::AccessDenied(_)));
    DurableRunStore::open_view_authorized(&run_root, run_id, None, None, Some(&grant))
        .expect("host-authorized read-only grant");

    let owner_id = authority.new_owner_id("matrix");
    let access = repo.historical_access_context().clone();
    let execution = authority
        .issue_grant(&run_root, run_id, &access, "execute_initial", &owner_id)
        .expect("execution grant");
    let mut wrong_access = access.clone();
    wrong_access.project_id = "foreign-project".to_owned();
    authority
        .verify_grant(
            &execution,
            &run_root,
            run_id,
            &wrong_access,
            "execute_initial",
            &owner_id,
        )
        .expect_err("cross-Project grant binding must fail");
    let other_authority = R32HostAuthority::open(&other).expect("other authority");
    other_authority
        .verify_grant(
            &execution,
            &run_root,
            run_id,
            &access,
            "execute_initial",
            &owner_id,
        )
        .expect_err("cross-root host capability must fail");

    let mut ledger = GlobalResourceLedgerStore::open_r32(&approved, &authority)
        .expect("unique approved global ledger");
    GlobalResourceLedgerStore::open_r32(&other, &authority)
        .expect_err("a second root cannot recreate the same grant capacity");
    let owner_grant = GlobalLedgerEntry::OwnerGrant {
        grant_id: "grant-r32-offline".to_owned(),
        owner_authority: "owner:AF-R32-TAKEOVER-GRANT-001".to_owned(),
        limit_units: 2,
        expires_at_ms: 10_000,
        source: "offline_fixture".to_owned(),
    };
    ledger.record(owner_grant.clone()).expect("grant");
    ledger
        .record(GlobalLedgerEntry::OwnerGrant {
            grant_id: "grant-r32-offline".to_owned(),
            owner_authority: "owner:AF-R32-TAKEOVER-GRANT-001".to_owned(),
            limit_units: 99,
            expires_at_ms: 10_000,
            source: "offline_fixture".to_owned(),
        })
        .expect_err("same Grant cannot be expanded");
    ledger
        .record(GlobalLedgerEntry::BatchAllocation {
            grant_id: "grant-r32-offline".to_owned(),
            batch_id: "batch-r32".to_owned(),
            run_id: run_id.to_owned(),
            units: 2,
        })
        .expect("batch within grant");
    ledger
        .record(GlobalLedgerEntry::BatchAllocation {
            grant_id: "grant-r32-offline".to_owned(),
            batch_id: "batch-overflow".to_owned(),
            run_id: "other-run".to_owned(),
            units: 1,
        })
        .expect_err("batch cannot expand grant");

    // Historical R31 stores remain readable, but without the R32 execution
    // closure/owner facts they cannot be promoted into execution takeover.
    let legacy_root = approved.join("legacy-r31-runs");
    let legacy_id = "r32-legacy-readonly";
    let mut legacy = RunRepository::new(CompileWorld::load().expect("world"));
    legacy.set_historical_access_context("sess-r32-a", "proj-r32-a");
    legacy.enable_durable_store(&legacy_root);
    legacy
        .prepare_run(
            &load("workflow-output"),
            &inputs(&[("topic", "legacy")]),
            Some(legacy_id),
        )
        .expect("prepare legacy");
    legacy.start_driver(legacy_id).expect("R31 bootstrap");
    let legacy_access = legacy.historical_access_context().clone();
    let legacy_owner = authority.new_owner_id("legacy-takeover");
    let legacy_grant = authority
        .issue_grant(
            &legacy_root,
            legacy_id,
            &legacy_access,
            "execution_takeover",
            &legacy_owner,
        )
        .expect("legacy grant");
    let mut legacy_recovery = RunRepository::new(CompileWorld::load().expect("world"));
    legacy_recovery.enable_durable_store(&legacy_root);
    let (_registry, handler) = echo_handler();
    let error = legacy_recovery
        .recover_run_r32(
            legacy_id,
            handler,
            &authority,
            &legacy_grant,
            &unused_exit_receipt(),
        )
        .expect_err("legacy R31-only history cannot be promoted to execution");
    assert_eq!(error.code(), "r32_takeover_owner_missing");
}

#[test]
fn r32_active_worker_blocks_release_then_conservatively_closes() {
    if let Some(existing) = ExecutionFacility::global() {
        let _ = existing.close(2_000);
    }
    let approved = sandbox("active-worker/approved");
    let run_root = approved.join("runs");
    let authority = R32HostAuthority::open(&approved).expect("authority");
    let clock = MonotonicClock::system();
    let facility = ExecutionFacility::install_global(clock.clone()).expect("facility");
    let latch = FiniteLatch::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut registry = AdapterRegistry::new();
    registry
        .register_tool(Arc::new(LatchedToolAdapter {
            identity: AdapterIdentity {
                id: "latched-r32".to_owned(),
                version: "v1".to_owned(),
                contract_pin: AdapterIdentity::pin_for("latched-r32", "v1"),
                kind: AdapterKind::Tool,
                implementation_digest: af_composition::adapter_digest(&json!({
                    "adapter": "deterministic-latch",
                    "version": "v1"
                })),
                capabilities: vec!["tool_invocation".to_owned()],
            },
            latch: Arc::clone(&latch),
            calls: Arc::clone(&calls),
        }))
        .expect("register latched tool");
    let snapshot = registry
        .bind(&[AdapterBindingRequest {
            component: "echo-tool",
            adapter_id: "latched-r32",
            role: "tool",
        }])
        .expect("bind");
    let queue = Arc::new(Mutex::new(DeferredEffectQueue::with_mode(
        EffectExecutionMode::Automatic,
    )));
    let handler = AdapterHandler::new(&registry, snapshot)
        .expect("handler")
        .with_host_clock(clock.clone())
        .with_deferred_effects(Arc::clone(&queue), Some(32))
        .with_execution_facility(Arc::clone(&facility));

    let run_id = "r32-active-worker";
    let mut repo = RunRepository::new(CompileWorld::load().expect("world"));
    repo.set_clock(clock);
    repo.set_historical_access_context("sess-r32-a", "proj-r32-a");
    repo.enable_durable_store(&run_root);
    repo.prepare_run(
        &load("workflow-output"),
        &inputs(&[("topic", "active-worker")]),
        Some(run_id),
    )
    .expect("prepare");
    let owner_id = authority.new_owner_id("worker-a");
    let access = repo.historical_access_context().clone();
    let grant = authority
        .issue_grant(&run_root, run_id, &access, "execute_initial", &owner_id)
        .expect("grant");
    repo.start_driver_with_handler_r32(run_id, handler, &authority, &grant)
        .expect("start");
    for _ in 0..32 {
        let _ = repo.advance_run(run_id, 1).expect("advance to Worker");
        if latch.wait_until_entered(Duration::from_millis(20)) {
            break;
        }
    }
    if !latch.wait_until_entered(Duration::from_millis(1)) {
        eprintln!("worker facility view: {:?}", facility.view());
        eprintln!("pending effects: {:?}", repo.pending_effects(run_id));
        eprintln!("run errors: {:?}", repo.errors(run_id));
        eprintln!("run status: {:?}", repo.status_of(run_id));
    }
    assert!(latch.wait_until_entered(Duration::from_secs(1)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let close_error = repo
        .close_execution_owner(run_id)
        .expect_err("active Worker must block owner release");
    assert_eq!(close_error.code(), "r32_owner_close_active_worker");
    let view = repo.r32_recovery_view(run_id).expect("active view");
    assert_eq!(view["owner_released"], false);
    assert!(
        repo.durable_facts(run_id)
            .expect("facts")
            .iter()
            .all(|fact| fact.fact_kind != "r32.owner_release")
    );

    latch.release();
    let closed = repo
        .close_execution_owner(run_id)
        .expect("released Worker drains and closes");
    assert_eq!(closed["owner_released"], true);
    assert_eq!(closed["repository_closed"], false);
    assert_eq!(closed["worker_facility"]["global_close_requested"], false);
    assert_eq!(closed["worker_facility"]["fully_shutdown"], false);
    assert_eq!(closed["worker_facility"]["run_live_work"], false);
    assert_eq!(closed["worker_facility"]["unsettled_jobs"], 0);
    let duplicate = repo
        .close_execution_owner(run_id)
        .expect("duplicate close is idempotent");
    assert_eq!(duplicate["owner_released"], true);
    assert_eq!(calls.load(Ordering::SeqCst), 1, "no repeated business call");
    let _ = facility.close(2_000);
    assert!(facility.is_fully_shutdown());
}
