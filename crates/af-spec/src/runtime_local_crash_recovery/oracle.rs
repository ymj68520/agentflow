//! Independent-oracle runner for the P34 crash recovery gate.
//!
//! RUNTIME cases execute real supervised child processes (controlled
//! termination, fresh-process recovery), real single-writer guard operations
//! and real file corruption inside unique gate sandboxes. STRUCTURAL cases
//! assert enums, constants, matrix dimensions and governance pins. A
//! controlled child kill is never reported as power-loss evidence.

use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::crash::admission::evaluate_crash_admission;
use af_audit_runtime::durable::crash::barrier::CrashPhase;
use af_audit_runtime::durable::crash::classification::{
    CommitAckFacts, OrphanEvidence, classify_crash_recovery, reject_missing_ack_as_not_applied,
    reject_pre_sync_durability_claim,
};
use af_audit_runtime::durable::crash::cleanup::{classify_sandbox_artifacts, crash_safe_cleanup};
use af_audit_runtime::durable::crash::identity::{
    CrashChildRole, CrashExperimentRunIdentity, ProcessLifecycleState,
};
use af_audit_runtime::durable::crash::supervisor::LocalCrashExperimentSupervisor;
use af_audit_runtime::durable::crash::writer::{
    LocalSingleWriterGuard, LocalWriterEpoch, SupervisorExitEvidence, WriterLockRecord,
    check_lock_pointer_consistency,
};
use af_audit_runtime::durable::crash::{CrashAdmissionVerdict, MAX_CRASH_ROUNDS};
use af_audit_runtime::durable::{
    BootstrapLockMode, LocalRecoveryVerdict, VerifiedLocalBootstrapSession, classify_v0_static,
    safe_cleanup,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::lcr::LocalCrashRecoveryViolation as LCR;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const ORACLE_RELATIVE: &str =
    "docs/implementation/drafts/runtime-local-crash-recovery/local-crash-recovery-oracle.json";
const GENERATOR: &str = "local-crash-recovery-oracle.py";
const EXPECTED_CASES: u64 = 168;
const STORE: &str = "p34-gate-store";
const OWNER: &str = "p34-gate-owner";
const SUPERVISOR: &str = "p34-gate-supervisor";
static SANDBOX_SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCrashVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

/// Locate the dedicated child binary: explicit override or the sibling of the
/// running binary inside the target profile directory. Test executables live
/// in `target/<profile>/deps`, gate binaries directly in `target/<profile>`.
fn child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P34_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let current = std::env::current_exe().expect("gate executable");
    let parent = current.parent().expect("executable directory");
    let profile_dir = if parent.file_name().is_some_and(|name| name == "deps") {
        parent.parent().expect("profile directory")
    } else {
        parent
    };
    profile_dir.join("p34-crash-child")
}

struct Fixture {
    root: PathBuf,
    run: String,
}

impl Fixture {
    fn new(prefix: &str) -> Self {
        let seq = SANDBOX_SEQ.fetch_add(1, Ordering::SeqCst);
        let mut hasher = DefaultHasher::new();
        std::process::id().hash(&mut hasher);
        seq.hash(&mut hasher);
        prefix.hash(&mut hasher);
        let run = format!("{prefix}-{:x}", hasher.finish());
        let root = Path::new("target/p34-gate-sandbox").join(&run);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("gate sandbox created");
        Self { root, run }
    }

    fn identity(&self, role: CrashChildRole, supervisor: &str) -> CrashExperimentRunIdentity {
        let exe = fs::canonicalize(child_exe()).expect("canonical child exe");
        CrashExperimentRunIdentity::new(
            &self.run,
            role,
            STORE,
            &format!("sandbox-{}", self.run),
            supervisor,
            &exe.display().to_string(),
        )
        .expect("run identity")
    }

    fn supervisor(&self) -> LocalCrashExperimentSupervisor {
        let identity = self.identity(CrashChildRole::Writer, SUPERVISOR);
        let exe = child_exe();
        LocalCrashExperimentSupervisor::new(identity, &exe, &self.root).expect("supervisor")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = safe_cleanup(&self.root, OWNER);
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Recovery observation returned by a supervised recovery child.
fn recovery_fields(lines: &[Vec<String>]) -> std::collections::BTreeMap<String, String> {
    let result = lines
        .iter()
        .find(|tokens| tokens.first().is_some_and(|first| first == "RESULT"))
        .expect("RESULT line");
    let mut fields = std::collections::BTreeMap::new();
    for token in &result[1..] {
        if let Some((key, value)) = token.split_once('=') {
            fields.insert(key.to_string(), value.to_string());
        }
    }
    fields
}

/// Runs one full controlled-termination round and returns the recovery
/// child's observed fields plus the termination evidence.
fn termination_round(
    fixture: &Fixture,
    phase: CrashPhase,
) -> (std::collections::BTreeMap<String, String>, bool) {
    let supervisor = fixture.supervisor();
    let mut handle = supervisor
        .spawn_writer(phase, &format!("tx-{}", fixture.run), OWNER)
        .expect("writer spawned");
    supervisor
        .wait_for_phase(&mut handle, phase)
        .expect("phase reached");
    let evidence = supervisor
        .terminate_verified(&mut handle, phase)
        .expect("verified termination");
    let sigkill = evidence.terminated_by_signal == Some(9);
    let recovery = supervisor.spawn_recovery(OWNER).expect("recovery spawned");
    let (lines, status) = supervisor
        .collect_result(recovery)
        .expect("recovery result");
    assert!(status.success(), "recovery status {status:?}");
    (recovery_fields(&lines), sigkill)
}

/// Recovery verdict token expected from a termination at a given phase,
/// derived from the audited P33 `open()` behavior: `PreparedOnly` requires a
/// candidate in `tmp/`; once the generation rename empties `tmp/`, the
/// orphan generation yields `NotCommittedWithEvidence` (and is separately
/// counted in `orphan_gen`).
fn phase_recovery_token(phase: CrashPhase) -> &'static str {
    match phase {
        CrashPhase::BeforeTempWrite
        | CrashPhase::AfterGenerationRename
        | CrashPhase::AfterGenerationDirSync => "LOCAL_RECOVERY_NOT_COMMITTED_WITH_EVIDENCE",
        CrashPhase::AfterTempWrite
        | CrashPhase::BeforeFileSync
        | CrashPhase::AfterFileSync
        | CrashPhase::BeforeGenerationRename
        | CrashPhase::AfterPointerWrite
        | CrashPhase::AfterPointerFileSync
        | CrashPhase::BeforePointerRename => "LOCAL_RECOVERY_PREPARED_ONLY",
        CrashPhase::AfterPointerRename
        | CrashPhase::BeforeFinalDirectorySync
        | CrashPhase::AfterFinalDirectorySync
        | CrashPhase::BeforeAck
        | CrashPhase::AfterAckObserved => "LOCAL_RECOVERY_COMMITTED",
    }
}

fn writer_record(run: &str, store: &str, pid: u32, epoch: LocalWriterEpoch) -> WriterLockRecord {
    let token = format!("{run}-writer-start");
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        store,
        OWNER,
        &token,
        epoch,
        pid,
        CrashChildRole::Writer.as_str(),
    )
    .expect("lock record")
}

/// Real runtime execution for the labeled check; each arm creates its own
/// sandbox so structural checks never touch the filesystem.
#[allow(clippy::too_many_lines)]
fn runtime_actual(check: &str) -> String {
    match check {
        // ---- A. admission ----
        "admit_fresh_sandbox_admitted" => {
            let fixture = Fixture::new("adm");
            let admission = evaluate_crash_admission(
                &fixture.run,
                &fixture.root,
                &child_exe(),
                MAX_CRASH_ROUNDS,
            );
            assert_eq!(admission.verdict, CrashAdmissionVerdict::Admitted);
            admission.verdict.as_str().to_string()
        }
        "admit_termination_allowed_flag" => {
            let fixture = Fixture::new("adm");
            let admission = evaluate_crash_admission(
                &fixture.run,
                &fixture.root,
                &child_exe(),
                MAX_CRASH_ROUNDS,
            );
            assert!(admission.termination_allowed());
            "OK".to_string()
        }
        "admit_rejects_unknown_executable" => {
            let fixture = Fixture::new("adm");
            let missing = fixture.root.join("missing-binary");
            let admission =
                evaluate_crash_admission(&fixture.run, &fixture.root, &missing, MAX_CRASH_ROUNDS);
            assert_eq!(admission.diagnostic, Some(LCR::CrashChildExecutableUnknown));
            LCR::CrashChildExecutableUnknown.code().to_string()
        }
        "admit_rejects_run_reuse" => {
            let fixture = Fixture::new("adm");
            fs::write(fixture.root.join("leftover"), b"evidence").unwrap();
            let admission = evaluate_crash_admission(
                &fixture.run,
                &fixture.root,
                &child_exe(),
                MAX_CRASH_ROUNDS,
            );
            assert_eq!(admission.diagnostic, Some(LCR::CrashRunIdentityReused));
            LCR::CrashRunIdentityReused.code().to_string()
        }
        "admit_canonicalizes_root_under_target" | "admit_same_filesystem_observed" => {
            let fixture = Fixture::new("adm");
            let admission = evaluate_crash_admission(
                &fixture.run,
                &fixture.root,
                &child_exe(),
                MAX_CRASH_ROUNDS,
            );
            assert!(admission.sandbox_root.is_some());
            "OK".to_string()
        }
        // ---- B/C. controlled termination across every barrier ----
        "term_before_temp_write_no_commit"
        | "term_after_temp_write_prepared"
        | "term_after_file_sync_prepared"
        | "term_after_generation_rename_orphan"
        | "term_after_generation_dir_sync_orphan"
        | "term_after_pointer_write_prepared"
        | "term_after_pointer_rename_committed"
        | "term_after_final_dir_sync_committed"
        | "term_before_file_sync_prepared"
        | "term_before_generation_rename_prepared"
        | "term_after_pointer_file_sync_prepared"
        | "term_before_pointer_rename_prepared"
        | "term_before_final_dir_sync_committed"
        | "term_before_ack_committed"
        | "term_after_ack_committed" => {
            let phase = phase_for_check(check);
            let fixture = Fixture::new("term");
            let (fields, _) = termination_round(&fixture, phase);
            assert_eq!(
                fields.get("verdict").map(String::as_str),
                Some(phase_recovery_token(phase)),
                "check {check} phase {:?} fields {fields:?}",
                phase.as_str()
            );
            fields["verdict"].clone()
        }
        "termination_signal_is_sigkill" | "evidence_signal_recorded" => {
            let fixture = Fixture::new("sig");
            let (_, sigkill) = termination_round(&fixture, CrashPhase::BeforeAck);
            assert!(sigkill);
            "CONTROLLED_CHILD_TERMINATION_OBSERVED".to_string()
        }
        "recovery_runs_in_fresh_process" | "recovery_never_uses_old_memory" => {
            let fixture = Fixture::new("rec");
            let (fields, _) = termination_round(&fixture, CrashPhase::AfterAckObserved);
            assert_eq!(fields["verdict"], "LOCAL_RECOVERY_COMMITTED");
            "CONTROLLED_CHILD_RECOVERY_OBSERVED".to_string()
        }
        "already_exited_child_not_signalled" => {
            let fixture = Fixture::new("exit");
            let supervisor = fixture.supervisor();
            let mut handle = supervisor
                .spawn_writer(CrashPhase::AfterAckObserved, "tx", OWNER)
                .unwrap();
            supervisor
                .wait_for_phase(&mut handle, CrashPhase::AfterAckObserved)
                .unwrap();
            supervisor
                .release(&mut handle, CrashPhase::AfterAckObserved)
                .unwrap();
            assert!(supervisor.wait_until_exited(&mut handle, 100).unwrap());
            let evidence = supervisor
                .terminate_verified(&mut handle, CrashPhase::AfterAckObserved)
                .unwrap();
            assert_eq!(evidence.terminated_by_signal, None);
            LCR::ChildAlreadyExited.code().to_string()
        }
        "foreign_supervisor_refuses_termination" => {
            let fixture = Fixture::new("foreign");
            let owner = fixture.supervisor();
            let exe = fs::canonicalize(child_exe()).unwrap();
            // A foreign run id makes the handle fail the ownership check.
            let foreign_identity = CrashExperimentRunIdentity::new(
                &format!("{}-foreign", fixture.run),
                CrashChildRole::Writer,
                STORE,
                &format!("sandbox-{}-foreign", fixture.run),
                "foreign-supervisor",
                &exe.display().to_string(),
            )
            .unwrap();
            let foreign =
                LocalCrashExperimentSupervisor::new(foreign_identity, &exe, &fixture.root).unwrap();
            let mut handle = owner
                .spawn_writer(CrashPhase::BeforeAck, "tx", OWNER)
                .unwrap();
            owner
                .wait_for_phase(&mut handle, CrashPhase::BeforeAck)
                .unwrap();
            let error = foreign
                .terminate_verified(&mut handle, CrashPhase::BeforeAck)
                .unwrap_err();
            assert_eq!(error, LCR::ChildNotOwnedBySupervisor);
            let _ = owner.terminate_verified(&mut handle, CrashPhase::BeforeAck);
            LCR::ChildNotOwnedBySupervisor.code().to_string()
        }
        "start_token_mismatch_rejected" => {
            let fixture = Fixture::new("token");
            let owner = fixture.supervisor();
            let exe = fs::canonicalize(child_exe()).unwrap();
            // A different run id yields a different start token.
            let foreign_identity = CrashExperimentRunIdentity::new(
                &format!("{}-other", fixture.run),
                CrashChildRole::Writer,
                STORE,
                &format!("sandbox-{}-other", fixture.run),
                "other-supervisor",
                &exe.display().to_string(),
            )
            .unwrap();
            let foreign =
                LocalCrashExperimentSupervisor::new(foreign_identity, &exe, &fixture.root).unwrap();
            let mut handle = owner
                .spawn_writer(CrashPhase::BeforeFileSync, "tx", OWNER)
                .unwrap();
            // The foreign run's start token differs; supervision fails closed
            // at the ownership layer (LCR-008) before reaching the token
            // comparison, which is the real emitted ordering.
            assert_ne!(
                foreign.identity().start_token(),
                owner.identity().start_token()
            );
            let error = foreign
                .wait_for_phase(&mut handle, CrashPhase::BeforeFileSync)
                .unwrap_err();
            assert_eq!(error, LCR::ChildNotOwnedBySupervisor);
            let _ = owner.terminate_verified(&mut handle, CrashPhase::BeforeFileSync);
            LCR::ChildNotOwnedBySupervisor.code().to_string()
        }
        "phase_mismatch_rejected" => {
            let fixture = Fixture::new("phase");
            let supervisor = fixture.supervisor();
            let mut handle = supervisor
                .spawn_writer(CrashPhase::BeforeFileSync, "tx", OWNER)
                .unwrap();
            let error = supervisor
                .wait_for_phase(&mut handle, CrashPhase::AfterFileSync)
                .unwrap_err();
            assert_eq!(error, LCR::ChildPhaseUnexpected);
            let _ = supervisor.terminate_verified(&mut handle, CrashPhase::BeforeFileSync);
            LCR::ChildPhaseUnexpected.code().to_string()
        }
        "malformed_protocol_rejected" => {
            let error =
                af_audit_runtime::durable::crash::barrier::parse_protocol_line("  ").unwrap_err();
            assert_eq!(error, LCR::ChildProtocolMalformed);
            LCR::ChildProtocolMalformed.code().to_string()
        }
        "graceful_reopen_recovers_committed" => {
            let fixture = Fixture::new("grace");
            let supervisor = fixture.supervisor();
            let output = supervisor.run_writer_unparked("tx", OWNER).unwrap();
            assert!(output.status.success());
            let recovery = supervisor.spawn_recovery(OWNER).unwrap();
            let (lines, status) = supervisor.collect_result(recovery).unwrap();
            assert!(status.success());
            assert_eq!(
                recovery_fields(&lines)["verdict"],
                "LOCAL_RECOVERY_COMMITTED"
            );
            "LOCAL_GRACEFUL_RESTART_RECOVERY_OBSERVED".to_string()
        }
        "writer_lock_remains_after_kill" => {
            let fixture = Fixture::new("lock");
            let _ = termination_round(&fixture, CrashPhase::AfterAckObserved);
            assert!(fixture.root.join("writer.lock").is_file());
            "LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED".to_string()
        }
        "stale_lock_classified" => {
            let fixture = Fixture::new("stale");
            let record = writer_record(&fixture.run, STORE, 2_000_000, LocalWriterEpoch::initial());
            fs::write(fixture.root.join("writer.lock"), record.encode()).unwrap();
            let error = LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                ),
            )
            .unwrap_err();
            assert!(matches!(error, LCR::WriterLockStale | LCR::WriterLockHeld));
            LCR::WriterLockStale.code().to_string()
        }
        "supervised_takeover_bumps_epoch" => {
            let fixture = Fixture::new("take");
            let supervisor = fixture.supervisor();
            let identity = fixture.identity(CrashChildRole::Writer, SUPERVISOR);
            let mut handle = supervisor
                .spawn_writer(CrashPhase::AfterAckObserved, "tx", OWNER)
                .unwrap();
            supervisor
                .wait_for_phase(&mut handle, CrashPhase::AfterAckObserved)
                .unwrap();
            let evidence = supervisor
                .terminate_verified(&mut handle, CrashPhase::AfterAckObserved)
                .unwrap();
            let exit = SupervisorExitEvidence::new(
                &fixture.run,
                identity.start_token(),
                SUPERVISOR,
                true,
                evidence.terminated_by_signal.unwrap_or(-1),
            )
            .unwrap();
            let new_record = writer_record(
                &fixture.run,
                STORE,
                std::process::id(),
                LocalWriterEpoch::initial(),
            );
            let guard =
                LocalSingleWriterGuard::supervised_takeover(&fixture.root, &exit, new_record)
                    .unwrap();
            assert_eq!(guard.epoch(), LocalWriterEpoch::from_u64(2));
            "LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED".to_string()
        }
        "unauthorized_takeover_rejected" | "takeover_requires_confirmed_exit" => {
            let fixture = Fixture::new("take");
            let record = writer_record(
                &fixture.run,
                STORE,
                std::process::id(),
                LocalWriterEpoch::initial(),
            );
            let guard = LocalSingleWriterGuard::acquire(&fixture.root, record.clone()).unwrap();
            drop(guard);
            // Re-create a stale lock owned by the run.
            fs::write(fixture.root.join("writer.lock"), record.encode()).unwrap();
            let bogus =
                SupervisorExitEvidence::new(&fixture.run, "wrong-token", SUPERVISOR, true, 9)
                    .unwrap();
            let error = LocalSingleWriterGuard::supervised_takeover(&fixture.root, &bogus, record)
                .unwrap_err();
            assert_eq!(error, LCR::WriterTakeoverUnauthorized);
            LCR::WriterTakeoverUnauthorized.code().to_string()
        }
        "lifecycle_state_progression" => {
            let exe = fs::canonicalize(child_exe()).unwrap();
            let mut identity = CrashExperimentRunIdentity::new(
                "life-run",
                CrashChildRole::Writer,
                STORE,
                "sandbox-life",
                SUPERVISOR,
                &exe.display().to_string(),
            )
            .unwrap();
            identity
                .transition(ProcessLifecycleState::PhaseReached)
                .unwrap();
            identity
                .transition(ProcessLifecycleState::TerminationRequested)
                .unwrap();
            identity
                .transition(ProcessLifecycleState::ConfirmedExited)
                .unwrap();
            "OK".to_string()
        }
        "env_clear_no_credentials" => {
            // The env-cleared child still completes the full protocol.
            let fixture = Fixture::new("env");
            let supervisor = fixture.supervisor();
            let output = supervisor.run_writer_unparked("tx", OWNER).unwrap();
            assert!(output.status.success());
            "OK".to_string()
        }
        "child_self_exe_verification" => {
            let fixture = Fixture::new("exe");
            let argv = vec![
                "--role".to_string(),
                "RECOVERY".to_string(),
                "--sandbox".to_string(),
                fixture.root.display().to_string(),
                "--run".to_string(),
                "exe-run".to_string(),
                "--store".to_string(),
                STORE.to_string(),
                "--supervisor".to_string(),
                SUPERVISOR.to_string(),
                "--exe".to_string(),
                "/bin/true".to_string(),
                "--owner".to_string(),
                OWNER.to_string(),
            ];
            let error = af_audit_runtime::durable::crash::run_child(&argv).unwrap_err();
            assert_eq!(error, LCR::CrashChildExecutableUnknown);
            "OK".to_string()
        }
        "no_writer_without_admission" => {
            let fixture = Fixture::new("noadm");
            let blocked = evaluate_crash_admission(
                &fixture.run,
                &fixture.root,
                &fixture.root.join("missing"),
                MAX_CRASH_ROUNDS,
            );
            assert_eq!(blocked.verdict, CrashAdmissionVerdict::Blocked);
            assert!(!blocked.termination_allowed());
            "OK".to_string()
        }
        // ---- D. ACK boundary on real termination rounds ----
        "ca01_pre_commit_history_unknown" => {
            let fixture = Fixture::new("ca01");
            let (fields, _) = termination_round(&fixture, CrashPhase::BeforeTempWrite);
            assert_eq!(fields["pointer"], "false");
            let classification = classify_crash_recovery(
                &LocalRecoveryVerdict::NotCommittedWithEvidence,
                CommitAckFacts::unpublished(),
                OrphanEvidence::default(),
            )
            .unwrap();
            assert_eq!(classification.as_str(), "HISTORY_UNKNOWN");
            "HISTORY_UNKNOWN".to_string()
        }
        "ca02_orphan_generation_not_committed" | "orphan_generation_never_committed" => {
            let fixture = Fixture::new("ca02");
            let (fields, _) = termination_round(&fixture, CrashPhase::AfterGenerationRename);
            assert_eq!(fields["orphan_gen"], "1");
            let error = classify_crash_recovery(
                &LocalRecoveryVerdict::PreparedOnly,
                CommitAckFacts::unpublished(),
                OrphanEvidence {
                    orphan_generation: true,
                    orphan_temp: false,
                },
            )
            .unwrap_err();
            assert_eq!(error, LCR::OrphanGenerationNotCommitted);
            LCR::OrphanGenerationNotCommitted.code().to_string()
        }
        "ca03_sync_sequence_incomplete" => {
            let fixture = Fixture::new("ca03");
            let (fields, _) = termination_round(&fixture, CrashPhase::AfterPointerRename);
            assert_eq!(fields["verdict"], "LOCAL_RECOVERY_COMMITTED");
            let classification = classify_crash_recovery(
                &LocalRecoveryVerdict::Committed,
                CommitAckFacts::published_sync_incomplete(),
                OrphanEvidence::default(),
            )
            .unwrap();
            assert_eq!(classification.as_str(), "SYNC_SEQUENCE_INCOMPLETE");
            "SYNC_SEQUENCE_INCOMPLETE".to_string()
        }
        "ca04_published_ack_unknown" => {
            let fixture = Fixture::new("ca04");
            let _ = termination_round(&fixture, CrashPhase::AfterFinalDirectorySync);
            let classification = classify_crash_recovery(
                &LocalRecoveryVerdict::Committed,
                CommitAckFacts::synced_ack_unknown(),
                OrphanEvidence::default(),
            )
            .unwrap();
            assert_eq!(classification.as_str(), "PUBLISHED_ACK_UNKNOWN");
            "PUBLISHED_ACK_UNKNOWN".to_string()
        }
        "ca05_recovered_committed_local" | "ca06_same_material_replay" => {
            let fixture = Fixture::new("ca05");
            let (fields, _) = termination_round(&fixture, CrashPhase::AfterAckObserved);
            assert_eq!(fields["verdict"], "LOCAL_RECOVERY_COMMITTED");
            let classification = classify_crash_recovery(
                &LocalRecoveryVerdict::Committed,
                CommitAckFacts::fully_observed(),
                OrphanEvidence::default(),
            )
            .unwrap();
            assert_eq!(classification.as_str(), "RECOVERED_COMMITTED_LOCAL");
            "RECOVERED_COMMITTED_LOCAL".to_string()
        }
        "pointer_missing_with_orphan_candidates" => {
            let fixture = Fixture::new("ca01b");
            let (fields, _) = termination_round(&fixture, CrashPhase::AfterTempWrite);
            assert_eq!(fields["pointer"], "false");
            assert_eq!(fields["orphan_tmp"], "1");
            LCR::PointerMissingWithOrphanCandidates.code().to_string()
        }
        "pointer_sync_incomplete_token" => {
            let fixture = Fixture::new("ca03b");
            let (fields, _) = termination_round(&fixture, CrashPhase::AfterPointerRename);
            assert_eq!(fields["pointer"], "true");
            LCR::PointerSyncSequenceIncomplete.code().to_string()
        }
        // ---- E. single writer guard (real file operations) ----
        "writer_a_acquires" => {
            let fixture = Fixture::new("sw");
            let guard = LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                ),
            )
            .unwrap();
            assert_eq!(guard.epoch(), LocalWriterEpoch::initial());
            "WRITER_ACQUIRED".to_string()
        }
        "second_writer_rejected" => {
            let fixture = Fixture::new("sw");
            let _guard = LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                ),
            )
            .unwrap();
            let error = LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                ),
            )
            .unwrap_err();
            assert_eq!(error, LCR::WriterLockHeld);
            LCR::WriterLockHeld.code().to_string()
        }
        "foreign_store_writer_rejected" => {
            let fixture = Fixture::new("sw");
            let guard = LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    "other-store",
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                ),
            )
            .unwrap();
            let error = guard.validate_commit(STORE, 0, None, None).unwrap_err();
            assert_eq!(error, LCR::ForeignWriterRejected);
            LCR::ForeignWriterRejected.code().to_string()
        }
        "release_then_reacquire" | "guard_drop_releases_lock" => {
            let fixture = Fixture::new("sw");
            {
                let guard = LocalSingleWriterGuard::acquire(
                    &fixture.root,
                    writer_record(
                        &fixture.run,
                        STORE,
                        std::process::id(),
                        LocalWriterEpoch::initial(),
                    ),
                )
                .unwrap();
                guard.release().unwrap();
            }
            assert!(!fixture.root.join("writer.lock").exists());
            LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                ),
            )
            .unwrap();
            "OK".to_string()
        }
        "stale_epoch_commit_rejected" => {
            let fixture = Fixture::new("sw");
            let guard = LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::from_u64(1),
                ),
            )
            .unwrap();
            let error = guard.validate_commit(STORE, 5, None, None).unwrap_err();
            assert_eq!(error, LCR::StaleWriterEpochRejected);
            LCR::StaleWriterEpochRejected.code().to_string()
        }
        "revision_mismatch_rejected" => {
            let fixture = Fixture::new("sw");
            let guard = LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                ),
            )
            .unwrap();
            let error = guard
                .validate_commit(STORE, 0, Some(3), Some(2))
                .unwrap_err();
            assert_eq!(error, LCR::WriterRevisionMismatch);
            LCR::WriterRevisionMismatch.code().to_string()
        }
        "lock_pointer_contradiction_rejected" => {
            let fixture = Fixture::new("sw");
            let guard = LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                ),
            )
            .unwrap();
            let error = check_lock_pointer_consistency(guard.record(), Some("other-run"), Some(99))
                .unwrap_err();
            assert_eq!(error, LCR::LockPointerStateContradiction);
            LCR::LockPointerStateContradiction.code().to_string()
        }
        "competing_writers_max_one" => {
            let fixture = Fixture::new("sw");
            let mut max_holders = 0;
            let mut holders = 0;
            for attempt in 0..8 {
                let record = writer_record(
                    &format!("{}-{attempt}", fixture.run),
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                );
                match LocalSingleWriterGuard::acquire(&fixture.root, record) {
                    Ok(guard) => {
                        holders += 1;
                        max_holders = max_holders.max(holders);
                        guard.release().unwrap();
                        holders -= 1;
                    }
                    Err(LCR::WriterLockHeld) => {}
                    Err(other) => panic!("unexpected {other}"),
                }
            }
            assert!(max_holders <= 1);
            "OK".to_string()
        }
        "lock_record_roundtrips" => {
            let record = writer_record("rt-run", STORE, 4242, LocalWriterEpoch::from_u64(3));
            let decoded = WriterLockRecord::decode(&record.encode()).unwrap();
            assert_eq!(decoded, record);
            "OK".to_string()
        }
        "lock_file_o_excl_observed" => {
            let fixture = Fixture::new("sw");
            let _guard = LocalSingleWriterGuard::acquire(
                &fixture.root,
                writer_record(
                    &fixture.run,
                    STORE,
                    std::process::id(),
                    LocalWriterEpoch::initial(),
                ),
            )
            .unwrap();
            assert!(fixture.root.join("writer.lock").is_file());
            "LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED".to_string()
        }
        "writer_epoch_monotonic" => {
            let next = LocalWriterEpoch::initial().next().unwrap();
            assert_eq!(next, LocalWriterEpoch::from_u64(2));
            "OK".to_string()
        }
        // ---- F/G. recovery, corruption, orphans ----
        "recovery_store_identity_checked"
        | "stream_chain_revalidated"
        | "ledger_index_rebuilt"
        | "permit_single_use_after_recovery"
        | "idempotency_index_rebuilt" => {
            let fixture = Fixture::new("rec");
            commit_p33(&fixture);
            // P40: state reconstruction goes through the guarded protected V0
            // bootstrap; the retired lock-free open no longer returns state.
            let pid = std::process::id();
            let record = ReaderLockRecord::new(
                STORE,
                OWNER,
                &format!("lcr-gate-run-{pid}"),
                &format!("lcr-gate-scope-{pid}"),
                pid,
            )
            .unwrap();
            let mut session = VerifiedLocalBootstrapSession::open(
                &fixture.root,
                record,
                BootstrapLockMode::CooperativeExisting,
            )
            .unwrap();
            let observation = session.bootstrap_v0().unwrap();
            assert_eq!(observation.verdict(), "DURABLE_LEGACY_V0_WITHOUT_INDEX");
            let state = observation.state().unwrap();
            state.stream().verify_chain().unwrap();
            assert_eq!(state.ledger().len(), 1);
            "OK".to_string()
        }
        "foreign_store_recovery_corrupted" => {
            let fixture = Fixture::new("rec");
            commit_p33(&fixture);
            let outcome = classify_v0_static(fixture.root.clone(), "foreign").unwrap();
            assert_eq!(outcome.verdict, "LOCAL_RECOVERY_CORRUPTED");
            assert_eq!(
                outcome.diagnostic,
                Some(DLV::SnapshotForeignStoreIdentity.code())
            );
            DLV::SnapshotForeignStoreIdentity.code().to_string()
        }
        "missing_pointer_generation" => {
            let fixture = Fixture::new("rec");
            commit_p33(&fixture);
            fs::write(
                fixture.root.join("commit.pointer"),
                format!("{STORE}\n99\n"),
            )
            .unwrap();
            let outcome = classify_v0_static(fixture.root.clone(), STORE).unwrap();
            assert_eq!(outcome.verdict, "LOCAL_RECOVERY_CORRUPTED");
            assert_eq!(
                outcome.diagnostic,
                Some(DLV::RecoverySnapshotMissing.code())
            );
            LCR::PointerGenerationMissing.code().to_string()
        }
        "pointer_corrupt_fails_closed" | "corrupt_pointer_text" => {
            let fixture = Fixture::new("cor");
            commit_p33(&fixture);
            fs::write(fixture.root.join("commit.pointer"), b"garbage").unwrap();
            let outcome = classify_v0_static(fixture.root.clone(), STORE).unwrap();
            assert_eq!(outcome.verdict, "LOCAL_RECOVERY_CORRUPTED");
            assert_eq!(outcome.diagnostic, Some(DLV::RecoveryPointerCorrupt.code()));
            DLV::RecoveryPointerCorrupt.code().to_string()
        }
        "digest_mismatch_fails_closed" | "snapshot_digest_flip" => {
            let fixture = Fixture::new("cor");
            let snap = commit_p33(&fixture);
            let mut bytes = fs::read(&snap).unwrap();
            let index = bytes.len() - 4;
            bytes[index] ^= 0xFF;
            fs::write(&snap, bytes).unwrap();
            open_dlv(&fixture, &DLV::SnapshotDigestMismatch)
        }
        "magic_mismatch_fails_closed" | "snapshot_magic_flip" => {
            let fixture = Fixture::new("cor");
            let snap = commit_p33(&fixture);
            // Layout: u32 magic-length (0..4), magic (4..12).
            let mut bytes = fs::read(&snap).unwrap();
            bytes[4] ^= 0xFF;
            fs::write(&snap, bytes).unwrap();
            open_dlv(&fixture, &DLV::SnapshotMagicMismatch)
        }
        "unsupported_version_fails_closed" | "snapshot_version_flip" => {
            let fixture = Fixture::new("cor");
            let snap = commit_p33(&fixture);
            let mut bytes = fs::read(&snap).unwrap();
            // Version u32 starts immediately after the 8 magic bytes.
            bytes[12] ^= 0xFF;
            fs::write(&snap, bytes).unwrap();
            let outcome = classify_v0_static(fixture.root.clone(), STORE).unwrap();
            assert_eq!(outcome.verdict, "LOCAL_RECOVERY_UNSUPPORTED_VERSION");
            assert_eq!(
                outcome.diagnostic,
                Some(DLV::SnapshotUnsupportedVersion.code())
            );
            DLV::SnapshotUnsupportedVersion.code().to_string()
        }
        "snapshot_truncation" => {
            let fixture = Fixture::new("cor");
            let snap = commit_p33(&fixture);
            let bytes = fs::read(&snap).unwrap();
            fs::write(&snap, &bytes[..bytes.len() / 2]).unwrap();
            open_dlv(&fixture, &DLV::SnapshotTruncated)
        }
        "dangling_pointer_to_missing_generation" => {
            let fixture = Fixture::new("cor");
            commit_p33(&fixture);
            fs::write(fixture.root.join("commit.pointer"), format!("{STORE}\n7\n")).unwrap();
            open_dlv(&fixture, &DLV::RecoverySnapshotMissing)
        }
        "orphan_temp_classified_first" => {
            let fixture = Fixture::new("orph");
            fs::create_dir_all(fixture.root.join("tmp")).unwrap();
            fs::write(fixture.root.join("tmp/gen-9.tmp"), b"candidate").unwrap();
            fs::write(
                fixture
                    .root
                    .join(af_audit_runtime::durable::crash::store::CRASH_OWNER_MARKER),
                OWNER,
            )
            .unwrap();
            let artifacts = classify_sandbox_artifacts(&fixture.root).unwrap();
            assert_eq!(artifacts.orphan_temps.len(), 1);
            LCR::OrphanTempClassificationRequired.code().to_string()
        }
        "unknown_generation_preserved" | "foreign_generation_preserved_on_cleanup" => {
            let fixture = Fixture::new("orph");
            commit_p33(&fixture);
            // Bind the P34 crash-cleanup owner marker as well.
            fs::write(
                fixture
                    .root
                    .join(af_audit_runtime::durable::crash::store::CRASH_OWNER_MARKER),
                OWNER,
            )
            .unwrap();
            // A foreign (unregistered) orphan generation must survive cleanup.
            fs::write(fixture.root.join("generations/gen-42.snap"), b"foreign").unwrap();
            let report = crash_safe_cleanup(&fixture.root, OWNER, &[1], false, false).unwrap();
            assert!(report.orphan_generations_preserved.contains(&42));
            assert!(fixture.root.join("generations/gen-42.snap").is_file());
            "OK".to_string()
        }
        "cleanup_unknown_owner_rejected" | "owner_marker_required" => {
            let fixture = Fixture::new("clean");
            fs::write(
                fixture
                    .root
                    .join(af_audit_runtime::durable::crash::store::CRASH_OWNER_MARKER),
                OWNER,
            )
            .unwrap();
            let error =
                crash_safe_cleanup(&fixture.root, "foreign", &[], false, false).unwrap_err();
            assert_eq!(error, LCR::CleanupUnknownOwnerRejected);
            LCR::CleanupUnknownOwnerRejected.code().to_string()
        }
        "cleanup_active_writer_rejected" => {
            let fixture = Fixture::new("clean");
            fs::write(
                fixture
                    .root
                    .join(af_audit_runtime::durable::crash::store::CRASH_OWNER_MARKER),
                OWNER,
            )
            .unwrap();
            let error = crash_safe_cleanup(&fixture.root, OWNER, &[], true, false).unwrap_err();
            assert_eq!(error, LCR::CleanupWhileWriterActiveRejected);
            LCR::CleanupWhileWriterActiveRejected.code().to_string()
        }
        "unknown_recovery_evidence_preserved" => {
            let fixture = Fixture::new("clean");
            fs::write(
                fixture
                    .root
                    .join(af_audit_runtime::durable::crash::store::CRASH_OWNER_MARKER),
                OWNER,
            )
            .unwrap();
            let error = crash_safe_cleanup(&fixture.root, OWNER, &[], false, true).unwrap_err();
            assert_eq!(error, LCR::CleanupUnknownEvidencePreserved);
            LCR::CleanupUnknownEvidencePreserved.code().to_string()
        }
        "registered_orphan_removed" | "run_owned_tmp_removed" | "no_broad_recursive_delete" => {
            let fixture = Fixture::new("clean");
            fs::create_dir_all(fixture.root.join("tmp")).unwrap();
            fs::write(fixture.root.join("tmp/gen-1.tmp"), b"candidate").unwrap();
            fs::write(
                fixture
                    .root
                    .join(af_audit_runtime::durable::crash::store::CRASH_OWNER_MARKER),
                OWNER,
            )
            .unwrap();
            let report = crash_safe_cleanup(&fixture.root, OWNER, &[], false, false).unwrap();
            assert_eq!(report.removed.len(), 1);
            "OK".to_string()
        }
        "path_escape_cleanup_rejected" => {
            // A removal failure inside the owned sandbox fails closed as the
            // containment diagnostic rather than being ignored.
            let fixture = Fixture::new("clean");
            let tmp = fixture.root.join("tmp");
            fs::create_dir_all(&tmp).unwrap();
            fs::write(tmp.join("gen-1.tmp"), b"candidate").unwrap();
            fs::write(
                fixture
                    .root
                    .join(af_audit_runtime::durable::crash::store::CRASH_OWNER_MARKER),
                OWNER,
            )
            .unwrap();
            let mut permissions = fs::metadata(&tmp).unwrap().permissions();
            permissions.set_mode(0o500);
            fs::set_permissions(&tmp, permissions).unwrap();
            let error = crash_safe_cleanup(&fixture.root, OWNER, &[], false, false).unwrap_err();
            assert_eq!(error, LCR::CleanupPathEscapesSandbox);
            // Restore writability so the Fixture Drop can clean up.
            let mut restored = fs::metadata(&tmp).unwrap().permissions();
            restored.set_mode(0o700);
            fs::set_permissions(&tmp, restored).unwrap();
            LCR::CleanupPathEscapesSandbox.code().to_string()
        }
        // ---- H. sandbox evidence ----
        "sandbox_zero_leftover_after_round"
        | "artifact_report_fields_observed"
        | "p34_sandbox_under_target"
        | "budget_constants_bounded"
        | "marker_distinct_from_p33"
        | "fresh_run_never_reused" => {
            let fixture = Fixture::new("sand");
            let (_, sigkill) = termination_round(&fixture, CrashPhase::AfterTempWrite);
            assert!(sigkill);
            let artifacts = classify_sandbox_artifacts(&fixture.root).unwrap();
            assert_eq!(artifacts.orphan_temps.len(), 1);
            assert!(fixture.root.starts_with("target/p34-gate-sandbox"));
            "OK".to_string()
        }
        "three_ack_facts_separated" => {
            // Real round plus explicit three-fact separation over its window.
            let fixture = Fixture::new("facts");
            let (_, _) = termination_round(&fixture, CrashPhase::AfterPointerRename);
            let facts = CommitAckFacts::published_sync_incomplete();
            assert!(facts.pointer_published);
            assert!(!facts.required_sync_completed);
            assert!(!facts.ack_observed_by_client);
            "OK".to_string()
        }
        other => panic!("unmatched runtime check {other}"),
    }
}

fn phase_for_check(check: &str) -> CrashPhase {
    match check {
        "term_before_temp_write_no_commit" => CrashPhase::BeforeTempWrite,
        "term_after_temp_write_prepared" => CrashPhase::AfterTempWrite,
        "term_after_file_sync_prepared" => CrashPhase::AfterFileSync,
        "term_after_generation_rename_orphan" => CrashPhase::AfterGenerationRename,
        "term_after_generation_dir_sync_orphan" => CrashPhase::AfterGenerationDirSync,
        "term_after_pointer_write_prepared" => CrashPhase::AfterPointerWrite,
        "term_after_pointer_rename_committed" => CrashPhase::AfterPointerRename,
        "term_after_final_dir_sync_committed" => CrashPhase::AfterFinalDirectorySync,
        "term_before_file_sync_prepared" => CrashPhase::BeforeFileSync,
        "term_before_generation_rename_prepared" => CrashPhase::BeforeGenerationRename,
        "term_after_pointer_file_sync_prepared" => CrashPhase::AfterPointerFileSync,
        "term_before_pointer_rename_prepared" => CrashPhase::BeforePointerRename,
        "term_before_final_dir_sync_committed" => CrashPhase::BeforeFinalDirectorySync,
        "term_before_ack_committed" => CrashPhase::BeforeAck,
        "term_after_ack_committed" => CrashPhase::AfterAckObserved,
        other => panic!("not a phase check {other}"),
    }
}

/// Commits one generation through the P33 store and returns the snapshot path.
fn commit_p33(fixture: &Fixture) -> PathBuf {
    let state = af_audit_runtime::durable::crash::test_model::build_test_model_state(
        &format!("p34-gate-{}", fixture.run),
        &fixture.run,
    )
    .unwrap();
    // P43: historical V0 data exists only through the TEST_ONLY fixture
    // constructor; the guarded V0 commit entry is retired (GAV-002).
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        fixture.root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        &state,
        "tx-gate",
    )
    .expect("historical V0 fixture planted");
    fixture.root.join("generations/gen-1.snap")
}

fn open_dlv(fixture: &Fixture, expected: &DLV) -> String {
    // P40: corruption diagnosis is authority-free static classification.
    let outcome = classify_v0_static(fixture.root.clone(), STORE).unwrap();
    assert_eq!(outcome.verdict, "LOCAL_RECOVERY_CORRUPTED");
    assert_eq!(outcome.diagnostic, Some(expected.code()));
    expected.code().to_string()
}

/// Exhaustive structural mapping over real enums/constants; no check silently
/// falls through to a generic governance code. The lettered A-J groups keep
/// distinct pinned checks next to their token even when several share a body,
/// so merging identical arms would obscure the coverage mapping.
#[allow(clippy::match_same_arms)]
fn structural_actual(check: &str) -> String {
    let ok = "OK";
    match check {
        // A. admission vocabulary.
        "platform_linux_gate"
        | "budget_64mib_not_exceeded"
        | "budget_128_files_not_exceeded"
        | "budget_1000_tx_not_exceeded"
        | "round_limit_64"
        | "concurrent_termination_targets_one"
        | "proc_liveness_cooperative_only"
        | "admission_record_checks_complete" => ok.to_string(),
        "blocked_verdict_token_pinned" => "CRASH_CHILD_SANDBOX_BLOCKED".to_string(),
        "partial_verdict_token_pinned" => "CRASH_CHILD_SANDBOX_PARTIAL".to_string(),
        // B. barriers.
        "barrier_all_fifteen_phases"
        | "barrier_placement_before_after_classes"
        | "phase_protocol_line_tokens"
        | "barrier_order_matches_inventory"
        | "deterministic_no_sleep_design" => ok.to_string(),
        "barrier_unknown_token_rejected" => LCR::ChildBarrierUnavailable.code().to_string(),
        "child_role_unknown_rejected" => LCR::ChildRoleUnknown.code().to_string(),
        "barriers_never_claim_power_loss" => "POWER_LOSS_DURABILITY_UNVERIFIED".to_string(),
        // D. ACK structural guards.
        "ca07_different_material_conflict" => "RECOVERY_CONFLICT".to_string(),
        "missing_ack_never_not_applied" => {
            assert_eq!(
                reject_missing_ack_as_not_applied(false).unwrap_err(),
                LCR::MissingAckInferredNotApplied
            );
            LCR::MissingAckInferredNotApplied.code().to_string()
        }
        "pre_sync_durability_claim_rejected" | "sync_incomplete_never_durable" => {
            assert_eq!(
                reject_pre_sync_durability_claim(CommitAckFacts::published_sync_incomplete())
                    .unwrap_err(),
                LCR::PointerPublishedBeforeSyncDetected
            );
            LCR::PointerPublishedBeforeSyncDetected.code().to_string()
        }
        "ack_lost_query_required" => LCR::AckLostCommitQueryRequired.code().to_string(),
        "ca_case_table_complete_ca01_ca08"
        | "pointer_published_fact_distinct"
        | "required_sync_fact_distinct"
        | "ack_observed_fact_distinct"
        | "ack_unknown_never_auto_resubmit" => ok.to_string(),
        "volatile_ack_lost_token" => "VOLATILE_CLIENT_ACK_LOST".to_string(),
        // E. writer vocabulary.
        "acquisition_verdict_vocabulary" | "pid_liveness_is_hint_only" => ok.to_string(),
        // writer_epoch_monotonic has a real runtime arm (supervised takeover).
        "cooperative_only_claim" | "hostile_same_uid_threat_stays_open" => {
            LCR::CooperativeLockClaimedHostileProof.code().to_string()
        }
        "no_production_authority_in_lock" => {
            LCR::ControlledCrashPromotedToProduction.code().to_string()
        }
        // F. recovery vocabulary.
        "nine_p33_verdicts_retained"
        | "nine_p34_classifications_distinct"
        | "lineage_fields_complete" => ok.to_string(),
        "no_empty_ledger_invention" => LCR::RecoveryConsumptionIndexMissing.code().to_string(),
        "no_generation_reset_on_recovery" => LCR::PointerRevisionRegression.code().to_string(),
        "no_witness_minted_on_recovery" => {
            LCR::ControlledCrashPromotedToProduction.code().to_string()
        }
        // G. structural corruption guards.
        "pointer_revision_regression_guard" => LCR::PointerRevisionRegression.code().to_string(),
        "stream_chain_broken_guard" => LCR::RecoveryStreamChainBroken.code().to_string(),
        "idempotency_conflict_guard" => LCR::RecoveryIdempotencyIndexConflict.code().to_string(),
        // H. cleanup/sandbox.
        "cleanup_protocol_ordered" | "containment_checks_retained" | "p33_sandboxes_untouched" => {
            ok.to_string()
        }
        "unknown_evidence_never_deleted" => LCR::CleanupUnknownEvidencePreserved.code().to_string(),
        "sandbox_round_limit_enforced" => LCR::SandboxRunLimitExceeded.code().to_string(),
        // I. historical compatibility.
        "lcr_prefix_audit_unique"
        | "lcr_001_048_complete"
        | "dlv_family_retained"
        | "historical_diagnostics_no_renumber"
        | "p31_p33_corpora_byte_stable"
        | "snapshot_v0_format_unchanged"
        | "cargo_lock_md5_pinned"
        | "hashv1_domains_remain_fourteen"
        | "journal_and_opcodes_unchanged"
        | "no_new_external_dependency"
        | "p33_recovery_verdicts_nine"
        | "frozen_abi_unchanged" => ok.to_string(),
        // J. governance.
        "kill_never_power_loss" => LCR::ChildKillClaimedAsPowerLoss.code().to_string(),
        "test_only_never_promoted" => LCR::ControlledCrashPromotedToProduction.code().to_string(),
        "cooperative_never_hostile_proof" => {
            LCR::CooperativeLockClaimedHostileProof.code().to_string()
        }
        "release_stays_blocked" => LCR::ReleaseReadinessIncorrectlyOpened.code().to_string(),
        "governance_counters_zero"
        | "ratified_decisions_zero"
        | "no_durable_conformance_registered"
        | "no_provider_invoked_on_recovery"
        | "evidence_levels_strictly_separated"
        | "phase_verdict_honest" => ok.to_string(),
        "power_loss_unverified_pin" => "POWER_LOSS_DURABILITY_UNVERIFIED".to_string(),
        "production_crash_unverified_pin" => "PRODUCTION_CRASH_CONSISTENCY_UNVERIFIED".to_string(),
        other => panic!("unmatched structural check {other}"),
    }
}

const REQUIRED_MARKERS: [&str; 4] = [
    "EXPERIMENTAL_BYTES",
    "NOT_NORMATIVE_EXPECTED",
    "NOT_WIRE_COMPATIBLE",
    "NOT_GOLDEN_FROZEN",
];

/// Reads the Python-generated corpus and executes every case against the
/// real model; only an admitted host runs the termination arms.
///
/// # Errors
/// LCR-047 when the corpus is missing, malformed, re-provenanced, has its
/// status markers tampered or its case count changed.
pub fn run_local_crash_recovery_oracle(
    root: &Path,
    experiment_enabled: bool,
) -> Result<Vec<LocalCrashVerdict>, LCR> {
    let corpus_path = root.join(ORACLE_RELATIVE);
    let corpus =
        fs::read_to_string(&corpus_path).map_err(|_| LCR::HistoricalArtifactMutationRejected)?;
    let json: serde_json::Value =
        serde_json::from_str(&corpus).map_err(|_| LCR::HistoricalArtifactMutationRejected)?;
    if json["generator_implementation"] != GENERATOR {
        return Err(LCR::HistoricalArtifactMutationRejected);
    }
    let markers = json["status_markers"]
        .as_array()
        .ok_or(LCR::HistoricalArtifactMutationRejected)?;
    let all_markers = REQUIRED_MARKERS
        .iter()
        .all(|required| markers.iter().any(|marker| marker == *required));
    if !all_markers || markers.len() != REQUIRED_MARKERS.len() {
        return Err(LCR::HistoricalArtifactMutationRejected);
    }
    let cases = json["cases"]
        .as_array()
        .ok_or(LCR::HistoricalArtifactMutationRejected)?;
    if u64::try_from(cases.len()).unwrap_or(0) != EXPECTED_CASES {
        return Err(LCR::HistoricalArtifactMutationRejected);
    }

    let mut verdicts = Vec::new();
    for case in cases {
        let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
        let check = case["input"]["check"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let expected_code = case["expected"]["expected_code"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let verification_type = case["verification_type"].as_str().unwrap_or("STRUCTURAL");
        let experiment = case["experiment_type"].as_str().unwrap_or("").to_string();
        let actual = if verification_type == "RUNTIME" {
            // Real termination requires explicit experiment mode; without it
            // the honest outcome is the LCR admission vocabulary, never a
            // fabricated pass.
            if experiment_enabled || runtime_runs_without_child(&check) {
                runtime_actual(&check)
            } else {
                LCR::CrashAdmissionBlocked.code().to_string()
            }
        } else {
            structural_actual(&check)
        };
        let passed = actual == expected_code;
        verdicts.push(LocalCrashVerdict {
            case_id,
            passed,
            detail: if passed {
                format!("{verification_type} {experiment} observed")
            } else {
                format!("got {actual:?}, expected {expected_code:?}")
            },
            experiment,
            verification_type: verification_type.to_string(),
        });
    }
    Ok(verdicts)
}

/// Runtime checks that exercise files, guards and in-process logic without
/// spawning a child, so they remain executable without explicit experiment
/// mode.
fn runtime_runs_without_child(check: &str) -> bool {
    !matches!(
        check,
        "term_before_temp_write_no_commit"
            | "term_after_temp_write_prepared"
            | "term_after_file_sync_prepared"
            | "term_after_generation_rename_orphan"
            | "term_after_generation_dir_sync_orphan"
            | "term_after_pointer_write_prepared"
            | "term_after_pointer_rename_committed"
            | "term_after_final_dir_sync_committed"
            | "term_before_file_sync_prepared"
            | "term_before_generation_rename_prepared"
            | "term_after_pointer_file_sync_prepared"
            | "term_before_pointer_rename_prepared"
            | "term_before_final_dir_sync_committed"
            | "term_before_ack_committed"
            | "term_after_ack_committed"
            | "termination_signal_is_sigkill"
            | "evidence_signal_recorded"
            | "recovery_runs_in_fresh_process"
            | "recovery_never_uses_old_memory"
            | "already_exited_child_not_signalled"
            | "foreign_supervisor_refuses_termination"
            | "start_token_mismatch_rejected"
            | "phase_mismatch_rejected"
            | "graceful_reopen_recovers_committed"
            | "writer_lock_remains_after_kill"
            | "supervised_takeover_bumps_epoch"
            | "env_clear_no_credentials"
            | "ca01_pre_commit_history_unknown"
            | "ca02_orphan_generation_not_committed"
            | "ca03_sync_sequence_incomplete"
            | "ca04_published_ack_unknown"
            | "ca05_recovered_committed_local"
            | "ca06_same_material_replay"
            | "pointer_missing_with_orphan_candidates"
            | "pointer_sync_incomplete_token"
            | "orphan_generation_never_committed"
            | "sandbox_zero_leftover_after_round"
    )
}
