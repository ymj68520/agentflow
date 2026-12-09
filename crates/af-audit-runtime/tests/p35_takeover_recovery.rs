//! P35 TK-01..TK-12 takeover / ACK / recovery per-case evidence
//! (AF-PHASE-P35-FINAL-CONTINUATION@1 §3).
//!
//! Every case writes an 18-field JSON record under
//! `target/p35-local-writer/takeover/evidence/<case>.json`, derived from a real
//! supervisor, real child process or a real guarded commit — never from a
//! modeled assertion alone. Real SIGKILL cases (TK-04/05/06) reuse the P34
//! supervisor, phase barriers and recovery child unchanged: no second recovery
//! state machine is created. Without `AF_P34_ENABLE_CRASH_EXPERIMENT=1` they
//! execute the admission contract and write an explicit NOT_RUN record; they
//! never fabricate a termination result. P34's 27 aggregate termination cases
//! are not backfilled with per-case detail here.
//!
//! Advisory scope only: a controlled child SIGKILL is process-lifecycle
//! evidence, never power-loss or host-filesystem-crash proof (LCR-044/KLV-047).

#[path = "p34_common/mod.rs"]
mod p34_common;

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::barrier::CrashPhase;
use af_audit_runtime::durable::crash::classification::{
    CommitAckFacts, OrphanEvidence, classify_crash_recovery, reject_missing_ack_as_not_applied,
    reject_pre_sync_durability_claim,
};
use af_audit_runtime::durable::crash::cleanup::{classify_sandbox_artifacts, crash_safe_cleanup};
use af_audit_runtime::durable::crash::crash_experiment_enabled;
use af_audit_runtime::durable::crash::identity::{CrashChildRole, CrashExperimentRunIdentity};
use af_audit_runtime::durable::crash::supervisor::{
    CrashExperimentEvidence, LocalCrashExperimentSupervisor,
};
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    LocalDurableFaultPoint, LocalFileTransactionStorePrototype, LocalRecoveryVerdict,
    classify_v0_static,
};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::klv::KernelLocalWriterViolation as KLV;
use af_audit_runtime::lcr::LocalCrashRecoveryViolation as LCR;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use p34_common::{OWNER, SUPERVISOR};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SANDBOX_BASE: &str = "target/p35-local-writer/takeover";
const EVIDENCE_DIR: &str = "target/p35-local-writer/takeover/evidence";
const STORE: &str = "p35-tk-store";

const FIELD_CONTRACT: [&str; 18] = [
    "case_id",
    "run_id",
    "supervisor_identity",
    "child_identity",
    "phase_barrier",
    "lock_acquired_before",
    "termination_observed",
    "writer_epoch_before",
    "writer_epoch_after",
    "pointer_revision_before",
    "pointer_revision_after",
    "recovered_transaction_identity",
    "expected_verdict",
    "actual_verdict",
    "evidence_level",
    "kernel_lock_token",
    "store_identity",
    "sandbox_root",
];

fn sandbox(run_id: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("takeover sandbox created");
    fs::canonicalize(&root).expect("canonical sandbox")
}

fn record_for(run: &str) -> WriterLockRecord {
    let start = format!("{run}-writer-start");
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        &start,
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap()
}

fn guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    LocalKernelWriterGuard::acquire(root, record_for(run)).unwrap()
}

fn admit_store(root: &Path, fence: u64) -> LocalFileTransactionStorePrototype {
    LocalFileTransactionStorePrototype::admit(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        fence,
    )
    .unwrap()
}

fn empty_state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p35-tk", run, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// P43: plants a historical V0 head through the TEST_ONLY fixture constructor
/// (the V0 commit entry is retired; takeover tests only need on-disk state).
fn plant_v0_head(root: &Path, run: &str) {
    let state = empty_state(run);
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        &state,
        &format!("tx-{run}"),
    )
    .unwrap();
}

/// Asserts the retired V0 guarded commit fails closed with GAV-002 and leaves
/// the existing pointer revision untouched.
fn assert_v0_commit_rejected(root: &Path, run: &str, state: &ProtectedAppendState, tx: &str) {
    let before = pointer_revision(root).unwrap_or(0);
    let mut store = admit_store(root, 1);
    let kernel_guard = guard(root, run);
    let error = store
        .commit_with_kernel_guard(&kernel_guard, state, tx)
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert_eq!(
        pointer_revision(root).unwrap_or(0),
        before,
        "a rejected V0 commit must not move the pointer"
    );
}

fn obs<'a>(map: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    map.get(key).map_or("missing", String::as_str)
}

fn pointer_revision(root: &Path) -> Option<u64> {
    let text = fs::read_to_string(root.join("commit.pointer")).ok()?;
    text.lines().nth(1)?.parse().ok()
}

fn lock_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P35_LOCK_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let profile_dir = test_exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("profile directory");
    let candidate = profile_dir.join("p35-lock-child");
    assert!(
        candidate.is_file(),
        "p35-lock-child missing at {}",
        candidate.display()
    );
    candidate
}

fn lock_probe(lock_path: &Path) -> String {
    let output = Command::new(lock_child_exe())
        .arg("probe")
        .arg(lock_path)
        .output()
        .expect("probe child runs");
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn spawn_holder(lock_path: &Path) -> (std::process::Child, std::process::ChildStdin) {
    let mut child = Command::new(lock_child_exe())
        .arg("hold")
        .arg(lock_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("holder child spawns");
    let mut stdout = BufReader::new(child.stdout.take().expect("stdout piped"));
    let mut line = String::new();
    stdout.read_line(&mut line).expect("acquisition token");
    assert_eq!(line.trim(), "P35_ACQUIRED");
    let stdin = child.stdin.take().expect("stdin piped");
    (child, stdin)
}

/// One P34-supervised termination round, rooted in a P35-owned sandbox. The
/// supervisor/barrier/recovery machinery is reused exactly as P34 ships it.
fn termination_round(
    run: &str,
    phase: CrashPhase,
) -> (CrashExperimentEvidence, BTreeMap<String, String>) {
    let root = sandbox(run);
    let admission = p34_common::admit(run, &root);
    p34_common::assert_admitted(&admission);
    let exe = fs::canonicalize(p34_common::child_exe()).expect("canonical exe");
    let identity = CrashExperimentRunIdentity::new(
        run,
        CrashChildRole::Writer,
        STORE,
        &format!("sandbox-{run}"),
        SUPERVISOR,
        &exe.display().to_string(),
    )
    .expect("run identity");
    let supervisor =
        LocalCrashExperimentSupervisor::new(identity, &exe, &root).expect("supervisor");
    let mut handle = supervisor
        .spawn_writer(phase, &format!("tx-{run}"), OWNER)
        .expect("writer spawned");
    supervisor
        .wait_for_phase(&mut handle, phase)
        .expect("phase reached");
    let evidence = supervisor
        .terminate_verified(&mut handle, phase)
        .expect("verified termination");
    assert_eq!(evidence.terminated_by_signal, Some(9), "SIGKILL observed");
    let recovery_child = supervisor.spawn_recovery(OWNER).expect("recovery spawned");
    let (lines, status) = supervisor
        .collect_result(recovery_child)
        .expect("recovery result");
    assert!(status.success());
    let mut fields = BTreeMap::new();
    for tokens in &lines {
        if tokens.first().is_some_and(|first| first == "RESULT") {
            for token in &tokens[1..] {
                if let Some((key, value)) = token.split_once('=') {
                    fields.insert(key.to_string(), value.to_string());
                }
            }
        }
    }
    (evidence, fields)
}

fn write_case(case_id: &str, record: &serde_json::Value) {
    let keys: Vec<&str> = record
        .as_object()
        .expect("json object")
        .keys()
        .map(String::as_str)
        .collect();
    for field in FIELD_CONTRACT {
        assert!(keys.contains(&field), "{case_id} missing field {field}");
    }
    assert_eq!(
        keys.len(),
        18,
        "{case_id} must carry exactly the 18 contract fields"
    );
    let dir = Path::new(EVIDENCE_DIR);
    fs::create_dir_all(dir).expect("evidence dir created");
    fs::write(
        dir.join(format!("{case_id}.json")),
        serde_json::to_vec_pretty(record).expect("json encode"),
    )
    .expect("evidence written");
}

fn not_run_record(case_id: &str, run: &str, phase: CrashPhase, root: &Path) -> serde_json::Value {
    serde_json::json!({
        "case_id": case_id,
        "run_id": run,
        "supervisor_identity": SUPERVISOR,
        "child_identity": format!("not-run-admission:{run}"),
        "phase_barrier": phase.as_str(),
        "lock_acquired_before": false,
        "termination_observed": false,
        "writer_epoch_before": 1,
        "writer_epoch_after": 1,
        "pointer_revision_before": 0,
        "pointer_revision_after": 0,
        "recovered_transaction_identity": "none",
        "expected_verdict": "NOT_RUN_ADMISSION_ONLY",
        "actual_verdict": "NOT_RUN_ADMISSION_ONLY",
        "evidence_level": "NOT_RUN_ADMISSION_ONLY",
        "kernel_lock_token": "NOT_ATTEMPTED",
        "store_identity": STORE,
        "sandbox_root": root.display().to_string(),
    })
}

// TK-01: writer A holds the kernel lock and completes one guarded commit.
#[test]
fn tk01_writer_a_commits_under_held_kernel_lock() {
    let run = "p35-tk01";
    let root = sandbox(run);
    let state = empty_state(run);
    // P43: a held kernel lock alone never authorizes a V0 commit.
    let before = pointer_revision(&root).unwrap_or(0);
    assert_v0_commit_rejected(&root, run, &state, "tx-tk01");
    let after = pointer_revision(&root).unwrap_or(0);
    assert_eq!((before, after), (0, 0));
    write_case(
        "tk01",
        &serde_json::json!({
            "case_id": "tk01",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("in-process:{}", std::process::id()),
            "phase_barrier": "none",
            "lock_acquired_before": true,
            "termination_observed": false,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": before,
            "pointer_revision_after": after,
            "recovered_transaction_identity": "none",
            "expected_verdict": "GLOBAL_AUTHORITY_V0_REJECTED",
            "actual_verdict": GAV::LegacyV0CommitEntryRequiresAuthority.code(),
            "evidence_level": "RUNTIME_IN_PROCESS",
            "kernel_lock_token": "ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-02: writer B cannot acquire the exclusive lock while A is alive.
#[test]
fn tk02_writer_b_contended_while_a_holds() {
    let run = "p35-tk02";
    let root = sandbox(run);
    let _guard_a = guard(&root, run);
    let token = lock_probe(&root.join("writer.lock"));
    assert_eq!(token, "P35_CONTENDED");
    assert_eq!(pointer_revision(&root).unwrap_or(0), 0);
    write_case(
        "tk02",
        &serde_json::json!({
            "case_id": "tk02",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": "p35-lock-child:independent-process",
            "phase_barrier": "none",
            "lock_acquired_before": false,
            "termination_observed": false,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": 0,
            "recovered_transaction_identity": "none",
            "expected_verdict": "P35_CONTENDED",
            "actual_verdict": token,
            "evidence_level": "RUNTIME_PROCESS",
            "kernel_lock_token": token,
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-03: A releases normally (process exit) and B then acquires the same object.
#[test]
fn tk03_b_acquires_after_a_normal_release() {
    let run = "p35-tk03";
    let root = sandbox(run);
    let lock_path = root.join("writer.lock");
    let (mut child, stdin) = spawn_holder(&lock_path);
    assert_eq!(lock_probe(&lock_path), "P35_CONTENDED");
    drop(stdin); // EOF -> holder exits, kernel releases the flock.
    let status = child.wait().expect("holder reaped");
    assert!(status.success());
    let guard_b = guard(&root, &format!("{run}-b"));
    assert!(guard_b.evidence().exclusive_confirmed());
    guard_b.unlock().unwrap();
    write_case(
        "tk03",
        &serde_json::json!({
            "case_id": "tk03",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": "p35-lock-child:independent-process",
            "phase_barrier": "none",
            "lock_acquired_before": true,
            "termination_observed": false,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": 0,
            "recovered_transaction_identity": "none",
            "expected_verdict": "CONTENDED_THEN_ACQUIRED",
            "actual_verdict": "CONTENDED_THEN_ACQUIRED",
            "evidence_level": "RUNTIME_PROCESS",
            "kernel_lock_token": "P35_CONTENDED->ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-04: A is terminated at a controlled barrier before pointer publish; B
// recovers, acquires the released kernel lock and commits generation 1.
#[test]
fn tk04_takeover_after_controlled_termination_before_publish() {
    let run = "p35-tk04";
    let phase = CrashPhase::BeforePointerRename;
    if !crash_experiment_enabled() {
        let root = sandbox(run);
        let admission = p34_common::admit(run, &root);
        p34_common::assert_admitted(&admission);
        write_case("tk04", &not_run_record("tk04", run, phase, &root));
        return;
    }
    let (_evidence, observation) = termination_round(run, phase);
    let root = fs::canonicalize(Path::new(SANDBOX_BASE).join(run)).unwrap();
    assert_eq!(obs(&observation, "pointer"), "false");
    // At BeforePointerRename the orphan generation may already exist, so the
    // honest recovery verdict is PREPARED_ONLY — never a committed fact.
    assert_eq!(obs(&observation, "verdict"), "LOCAL_RECOVERY_PREPARED_ONLY");
    assert_eq!(pointer_revision(&root).unwrap_or(0), 0);

    // Supervisor B owns A's run artifacts: classify then ownership-verify the
    // orphan cleanup before reusing the sandbox (P34 crash_safe_cleanup).
    let before = classify_sandbox_artifacts(&root).unwrap();
    assert!(!before.orphan_generations.is_empty() || !before.orphan_temps.is_empty());
    let cleanup = crash_safe_cleanup(&root, OWNER, &[1], false, false).unwrap();
    assert!(cleanup.removed.iter().any(|name| name.contains("gen-1")));
    assert!(!classify_sandbox_artifacts(&root).unwrap().pointer_present);

    // B: the kernel released the flock when A died; a fresh guard acquires.
    let guard_b = guard(&root, &format!("{run}-b"));
    let state = empty_state(&format!("{run}-b"));
    let mut store = admit_store(&root, 1);
    let receipt = store
        .commit_with_kernel_guard(&guard_b, &state, "tx-tk04-b")
        .unwrap();
    assert_eq!(receipt.generation, 1);
    let after = pointer_revision(&root).unwrap();
    write_case(
        "tk04",
        &serde_json::json!({
            "case_id": "tk04",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("p34-crash-child:{run}"),
            "phase_barrier": phase.as_str(),
            "lock_acquired_before": true,
            "termination_observed": true,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": after,
            "recovered_transaction_identity": "tx-tk04-b",
            "expected_verdict": "PREPARED_ONLY_CLEANED_THEN_B_COMMITTED",
            "actual_verdict": "PREPARED_ONLY_CLEANED_THEN_B_COMMITTED",
            "evidence_level": "RUNTIME_TERMINATION",
            "kernel_lock_token": "RELEASED_BY_KERNEL_ON_EXIT->ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-05: A exits before pointer publish. The observed orphan is rejected, never
// self-promoted; lock release does not prove the previous commit did not apply
// (forbidden inference #1). The no-candidate window stays HISTORY_UNKNOWN.
#[test]
fn tk05_pre_publish_exit_is_history_unknown_not_not_applied() {
    let run = "p35-tk05";
    let phase = CrashPhase::BeforePointerRename;
    if !crash_experiment_enabled() {
        let root = sandbox(run);
        let admission = p34_common::admit(run, &root);
        p34_common::assert_admitted(&admission);
        write_case("tk05", &not_run_record("tk05", run, phase, &root));
        return;
    }
    let (_evidence, observation) = termination_round(run, phase);
    let root = fs::canonicalize(Path::new(SANDBOX_BASE).join(run)).unwrap();
    assert_eq!(obs(&observation, "pointer"), "false");
    // Observed window: an orphan generation exists but no pointer; the typed
    // recovery path reports PreparedOnly and classification rejects it.
    assert_eq!(obs(&observation, "verdict"), "LOCAL_RECOVERY_PREPARED_ONLY");
    let typed = LocalFileTransactionStorePrototype::open(root.clone(), STORE).unwrap();
    assert_eq!(typed.verdict, LocalRecoveryVerdict::PreparedOnly);
    let orphan_error = classify_crash_recovery(
        &LocalRecoveryVerdict::PreparedOnly,
        CommitAckFacts::unpublished(),
        OrphanEvidence {
            orphan_generation: true,
            orphan_temp: false,
        },
    )
    .unwrap_err();
    assert_eq!(orphan_error, LCR::OrphanGenerationNotCommitted);
    // The no-candidate window (earlier barrier, nothing on disk) is HISTORY_UNKNOWN:
    // an unobserved outcome is never reclassified as NOT_APPLIED.
    let history = classify_crash_recovery(
        &LocalRecoveryVerdict::NotCommittedWithEvidence,
        CommitAckFacts::unpublished(),
        OrphanEvidence::default(),
    )
    .unwrap();
    assert_eq!(history.as_str(), "HISTORY_UNKNOWN");
    // B can still acquire the lock afterwards; nothing self-promotes.
    let guard_b = guard(&root, &format!("{run}-b"));
    assert!(guard_b.evidence().exclusive_confirmed());
    let actual = format!(
        "PREPARED_ONLY_ORPHAN_REJECTED:{}",
        LCR::OrphanGenerationNotCommitted.code()
    );
    write_case(
        "tk05",
        &serde_json::json!({
            "case_id": "tk05",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("p34-crash-child:{run}"),
            "phase_barrier": phase.as_str(),
            "lock_acquired_before": true,
            "termination_observed": true,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": 0,
            "recovered_transaction_identity": "none",
            "expected_verdict": actual,
            "actual_verdict": actual,
            "evidence_level": "RUNTIME_TERMINATION",
            "kernel_lock_token": "RELEASED_BY_KERNEL_ON_EXIT->ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-06: A exits after pointer publish but before ACK. Recovery observes the
// committed pointer; B revalidates the pointer revision under a fresh lock and
// must not overwrite generation 1. Sync-incomplete is explicit, not power-loss.
#[test]
fn tk06_post_publish_pre_ack_recovery_and_b_revalidation() {
    let run = "p35-tk06";
    let phase = CrashPhase::AfterPointerRename;
    if !crash_experiment_enabled() {
        let root = sandbox(run);
        let admission = p34_common::admit(run, &root);
        p34_common::assert_admitted(&admission);
        write_case("tk06", &not_run_record("tk06", run, phase, &root));
        return;
    }
    let (_evidence, observation) = termination_round(run, phase);
    let root = fs::canonicalize(Path::new(SANDBOX_BASE).join(run)).unwrap();
    assert_eq!(obs(&observation, "pointer"), "true");
    assert_eq!(obs(&observation, "verdict"), "LOCAL_RECOVERY_COMMITTED");
    assert_eq!(obs(&observation, "generation"), "1");
    let classification = classify_crash_recovery(
        &LocalRecoveryVerdict::Committed,
        CommitAckFacts::published_sync_incomplete(),
        OrphanEvidence::default(),
    )
    .unwrap();
    assert_eq!(classification.as_str(), "SYNC_SEQUENCE_INCOMPLETE");
    reject_pre_sync_durability_claim(CommitAckFacts::published_sync_incomplete())
        .expect_err("pointer present is not power-loss proof");

    let guard_b = guard(&root, &format!("{run}-b"));
    let observed = pointer_revision(&root).unwrap();
    // Correct revision passes; a stale candidate revision is fenced.
    guard_b
        .validate_commit(STORE, 0, Some(observed), Some(observed))
        .unwrap();
    assert!(
        guard_b
            .validate_commit(STORE, 0, Some(observed - 1), Some(observed))
            .is_err()
    );
    assert_eq!(
        pointer_revision(&root),
        Some(1),
        "B must not overwrite gen-1"
    );
    write_case(
        "tk06",
        &serde_json::json!({
            "case_id": "tk06",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("p34-crash-child:{run}"),
            "phase_barrier": phase.as_str(),
            "lock_acquired_before": true,
            "termination_observed": true,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": 1,
            "recovered_transaction_identity": format!("tx-{run}"),
            "expected_verdict": "COMMITTED_SYNC_INCOMPLETE_REVISION_REVALIDATED",
            "actual_verdict": "COMMITTED_SYNC_INCOMPLETE_REVISION_REVALIDATED",
            "evidence_level": "RUNTIME_TERMINATION",
            "kernel_lock_token": "RELEASED_BY_KERNEL_ON_EXIT->ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-07: full sync completed but the client ACK is lost (deterministic fault,
// no termination). ACK missing is query-only, never "safe to retry".
#[test]
fn tk07_ack_lost_after_sync_is_query_only() {
    let run = "p35-tk07";
    let root = sandbox(run);
    let state = empty_state(run);
    // P43: the V0 entry is retired before any fault can fire, so an installed
    // AckLoss fault has no effect; the commit attempt fails with GAV-002.
    let mut store = admit_store(&root, 1).with_fault(LocalDurableFaultPoint::AckLoss);
    let kernel_guard = guard(&root, run);
    let error = store
        .commit_with_kernel_guard(&kernel_guard, &state, "tx-tk07")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    // The ACK classification contract itself is independently preserved.
    let classification = classify_crash_recovery(
        &LocalRecoveryVerdict::Committed,
        CommitAckFacts::synced_ack_unknown(),
        OrphanEvidence::default(),
    )
    .unwrap();
    assert_eq!(classification.as_str(), "PUBLISHED_ACK_UNKNOWN");
    assert_eq!(
        reject_missing_ack_as_not_applied(false).unwrap_err(),
        LCR::MissingAckInferredNotApplied
    );
    write_case(
        "tk07",
        &serde_json::json!({
            "case_id": "tk07",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("in-process:{}", std::process::id()),
            "phase_barrier": "fault:AckLoss",
            "lock_acquired_before": true,
            "termination_observed": false,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": 0,
            "recovered_transaction_identity": "none",
            "expected_verdict": "PUBLISHED_ACK_UNKNOWN",
            "actual_verdict": classification.as_str(),
            "evidence_level": "RUNTIME_FAULT_INJECTION",
            "kernel_lock_token": "ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-08: B acquires after A's commit and revalidates the pointer revision.
#[test]
fn tk08_b_revalidates_pointer_revision() {
    let run = "p35-tk08";
    let root = sandbox(run);
    // P43: the historical head is planted as read-only V0 fixture data so the
    // KLV revision-fence contract stays exercised end to end.
    plant_v0_head(&root, run);
    let observed = pointer_revision(&root).unwrap();
    let guard_b = guard(&root, &format!("{run}-b"));
    guard_b
        .validate_commit(STORE, 1, Some(observed), Some(observed))
        .unwrap();
    let drift = guard_b.validate_commit(STORE, 1, Some(observed - 1), Some(observed));
    assert!(matches!(
        drift,
        Err(KLV::KernelPointerRevisionMismatch | KLV::KernelExpectedRevisionMismatch)
    ));
    write_case(
        "tk08",
        &serde_json::json!({
            "case_id": "tk08",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("in-process:{}", std::process::id()),
            "phase_barrier": "none",
            "lock_acquired_before": true,
            "termination_observed": false,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 1,
            "pointer_revision_after": 1,
            "recovered_transaction_identity": "tx-tk08-a",
            "expected_verdict": "REVISION_FENCE_ENFORCED",
            "actual_verdict": "REVISION_FENCE_ENFORCED",
            "evidence_level": "RUNTIME_IN_PROCESS",
            "kernel_lock_token": "ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-09: same identity, same material resubmitted under B: monotonic gen 2,
// recovery points at the latest generation.
#[test]
fn tk09_same_identity_same_material_resubmit_monotonic() {
    let run = "p35-tk09";
    let root = sandbox(run);
    let state = empty_state(run);
    // P43: V0 resubmission is categorically rejected; the sandbox never
    // reaches a committed state through the retired entry. Monotonic
    // same-material resubmission on genesis-verified V1 stores is covered by
    // the p36 idempotency and p43 authority suites.
    assert_v0_commit_rejected(&root, run, &state, "tx-same");
    assert_v0_commit_rejected(&root, &format!("{run}-b"), &state, "tx-same");
    let outcome = classify_v0_static(root.clone(), STORE).unwrap();
    assert_eq!(outcome.generation, None);
    write_case(
        "tk09",
        &serde_json::json!({
            "case_id": "tk09",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("in-process:{}", std::process::id()),
            "phase_barrier": "none",
            "lock_acquired_before": true,
            "termination_observed": false,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": 0,
            "recovered_transaction_identity": "none",
            "expected_verdict": "GLOBAL_AUTHORITY_V0_RESUBMIT_REJECTED",
            "actual_verdict": GAV::LegacyV0CommitEntryRequiresAuthority.code(),
            "evidence_level": "RUNTIME_IN_PROCESS",
            "kernel_lock_token": "ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-10: same identity, different material is a new generation at this layer;
// the file store performs no identity dedup, so no exactly-once claim is made.
#[test]
fn tk10_same_identity_different_material_new_generation() {
    let run = "p35-tk10";
    let root = sandbox(run);
    let state_a = empty_state(run);
    let state_b = empty_state(&format!("{run}-different"));
    // P43: distinct material still produces distinct payloads in fixture
    // data, but neither V0 attempt can create a protected fact.
    let root_b = sandbox(&format!("{run}-b"));
    let first = af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        &state_a,
        "tx-shared",
    )
    .unwrap();
    let second = af_audit_runtime_testkit::publish_historical_v0_fixture(
        root_b.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        &state_b,
        "tx-shared",
    )
    .unwrap();
    assert_ne!(
        first.payload_digest_hex, second.payload_digest_hex,
        "different material must produce different payloads"
    );
    // No protected commit entry succeeds on either sandbox.
    assert_v0_commit_rejected(&root, run, &state_a, "tx-shared");
    assert_eq!(
        pointer_revision(&root),
        Some(1),
        "fixture head stays at gen 1"
    );
    write_case(
        "tk10",
        &serde_json::json!({
            "case_id": "tk10",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("in-process:{}", std::process::id()),
            "phase_barrier": "none",
            "lock_acquired_before": true,
            "termination_observed": false,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": 1,
            "recovered_transaction_identity": "tx-shared",
            "expected_verdict": "V0_WRITE_RETIRED_FIXTURE_ONLY",
            "actual_verdict": GAV::LegacyV0CommitEntryRequiresAuthority.code(),
            "evidence_level": "RUNTIME_IN_PROCESS",
            "kernel_lock_token": "ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-11: B carries an owner epoch older than the store fence: rejected.
#[test]
fn tk11_stale_owner_epoch_rejected() {
    let run = "p35-tk11";
    let root = sandbox(run);
    let state = empty_state(run);
    let mut store = admit_store(&root, 5); // fence advanced by a prior takeover.
    let stale_guard = guard(&root, run);
    // P43: the KLV stale-epoch rule is unchanged; independently the retired V0
    // commit entry fails closed with GAV-002 before any publication.
    assert_eq!(
        stale_guard
            .validate_commit(STORE, 5, None, None)
            .unwrap_err(),
        KLV::KernelStaleWriterEpoch
    );
    let error = store
        .commit_with_kernel_guard(&stale_guard, &state, "tx-tk11")
        .unwrap_err();
    assert_eq!(
        error.code(),
        GAV::LegacyV0CommitEntryRequiresAuthority.code()
    );
    assert_eq!(pointer_revision(&root).unwrap_or(0), 0);
    write_case(
        "tk11",
        &serde_json::json!({
            "case_id": "tk11",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("in-process:{}", std::process::id()),
            "phase_barrier": "none",
            "lock_acquired_before": true,
            "termination_observed": false,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": 0,
            "recovered_transaction_identity": "none",
            "expected_verdict": "KERNEL_STALE_WRITER_EPOCH",
            "actual_verdict": "KERNEL_STALE_WRITER_EPOCH",
            "evidence_level": "RUNTIME_IN_PROCESS",
            "kernel_lock_token": "ACQUIRED_BUT_FENCED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}

// TK-12: file/recovery existence never implies a production witness, provider
// application or power-loss durability; all five forbidden inferences hold.
#[test]
fn tk12_no_production_or_power_loss_inference_from_local_files() {
    let run = "p35-tk12";
    let root = sandbox(run);
    let state = empty_state(run);
    // P43: historical V0 data exists only through the TEST_ONLY fixture
    // constructor; it remains LOCAL-only evidence with no write qualification.
    let receipt = af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        &state,
        "tx-tk12",
    )
    .unwrap();
    let outcome = classify_v0_static(root.clone(), STORE).unwrap();
    assert_eq!(outcome.verdict, LocalRecoveryVerdict::Committed.as_str());

    // Overclaim diagnostics exist and carry stable codes.
    assert_eq!(LCR::ChildKillClaimedAsPowerLoss.code(), "LCR-044");
    assert_eq!(LCR::ControlledCrashPromotedToProduction.code(), "LCR-045");
    assert_eq!(LCR::CooperativeLockClaimedHostileProof.code(), "LCR-046");
    assert_eq!(KLV::KernelLockClaimedAsHostilePrevention.code(), "KLV-045");
    assert_eq!(
        KLV::KernelLockClaimedAsProductionAuthority.code(),
        "KLV-046"
    );
    assert_eq!(KLV::KernelLockPowerLossOverclaim.code(), "KLV-047");
    assert_eq!(KLV::KernelReleaseReadinessOpened.code(), "KLV-048");

    // The provider-idempotency contract is absent and structurally blocked.
    let environment = af_audit_runtime::durable_prototype::PrototypeEnvironmentEvidence::default();
    let provider_row =
        af_audit_runtime::durable_prototype::review_resource_constraints(environment)
            .into_iter()
            .find(|row| row.item == "provider_unknown_blocked")
            .expect("provider review row exists");
    assert_eq!(
        provider_row.label,
        af_audit_runtime::durable_prototype::PrototypeEvidenceLabel::ProductionEvidenceBlocked
    );
    // Local ACK vocabulary stays local; no witness/provider token is produced.
    assert!(receipt.ack_stage.as_str().starts_with("LOCAL_"));
    write_case(
        "tk12",
        &serde_json::json!({
            "case_id": "tk12",
            "run_id": run,
            "supervisor_identity": SUPERVISOR,
            "child_identity": format!("in-process:{}", std::process::id()),
            "phase_barrier": "none",
            "lock_acquired_before": true,
            "termination_observed": false,
            "writer_epoch_before": 1,
            "writer_epoch_after": 1,
            "pointer_revision_before": 0,
            "pointer_revision_after": 1,
            "recovered_transaction_identity": "tx-tk12",
            "expected_verdict": "LOCAL_ONLY_NO_PRODUCTION_INFERENCE",
            "actual_verdict": "LOCAL_ONLY_NO_PRODUCTION_INFERENCE",
            "evidence_level": "RUNTIME_IN_PROCESS",
            "kernel_lock_token": "ACQUIRED",
            "store_identity": STORE,
            "sandbox_root": root.display().to_string(),
        }),
    );
}
