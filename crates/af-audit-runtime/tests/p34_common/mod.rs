//! Shared P34 crash-harness helpers for integration tests.
//!
//! Real child termination runs only when `AF_P34_ENABLE_CRASH_EXPERIMENT=1`
//! is set explicitly. Without it, tests exercise the admission/NOT_RUN
//! contract and never fake a termination result.

#![allow(dead_code)]

use af_audit_runtime::durable::crash::admission::evaluate_crash_admission;
use af_audit_runtime::durable::crash::barrier::CrashPhase;
use af_audit_runtime::durable::crash::identity::{CrashChildRole, CrashExperimentRunIdentity};
use af_audit_runtime::durable::crash::supervisor::{
    CrashExperimentEvidence, LocalCrashExperimentSupervisor,
};
use af_audit_runtime::durable::crash::{
    CrashAdmissionVerdict, CrashExperimentAdmission, MAX_CRASH_ROUNDS, crash_experiment_enabled,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const SANDBOX_BASE: &str = "target/p34-local-crash";
pub const STORE: &str = "p34-test-store";
pub const OWNER: &str = "p34-test-owner";
pub const SUPERVISOR: &str = "p34-supervisor";

/// The dedicated supervised child binary.
///
/// Resolver 3 does not place the extra package bin into a filtered test
/// target's unit graph, so the child path is derived at runtime: the test
/// executable lives in `target/<profile>/deps`, and the sibling binary is
/// `target/<profile>/p34-crash-child`. An explicit `AF_P34_CHILD_EXE`
/// override takes precedence for the spec gate harness.
pub fn child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P34_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let test_exe = std::env::current_exe().expect("test executable path");
    let deps_dir = test_exe.parent().expect("deps directory").to_path_buf();
    let profile_dir = deps_dir.parent().expect("profile directory").to_path_buf();
    let candidate = profile_dir.join("p34-crash-child");
    assert!(
        candidate.is_file(),
        "p34-crash-child missing at {}; build it with cargo build --bin p34-crash-child",
        candidate.display()
    );
    candidate
}

/// Creates a fresh per-run sandbox; reusing a run id removes its directory.
pub fn sandbox_root(run_id: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(run_id);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("p34 sandbox created");
    fs::canonicalize(&root).expect("canonical sandbox")
}

/// Canonical path of an existing run sandbox without mutating it.
pub fn sandbox_root_for(run_id: &str) -> PathBuf {
    let root = Path::new(SANDBOX_BASE).join(run_id);
    fs::canonicalize(&root).expect("existing run sandbox")
}

/// Evaluates P34-A admission for the run.
pub fn admit(run_id: &str, root: &Path) -> CrashExperimentAdmission {
    evaluate_crash_admission(run_id, root, &child_exe(), MAX_CRASH_ROUNDS)
}

/// Asserts the standard admitted-record shape on this Linux host.
pub fn assert_admitted(admission: &CrashExperimentAdmission) {
    assert_eq!(
        admission.verdict,
        CrashAdmissionVerdict::Admitted,
        "admission checks: {:?}",
        admission.checks
    );
    assert!(admission.termination_allowed());
    assert!(admission.sandbox_root.is_some());
    assert!(admission.executable.is_some());
}

/// Parsed RESULT observation from a recovery child.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryObservation {
    pub fields: BTreeMap<String, String>,
}

impl RecoveryObservation {
    #[must_use]
    pub fn get(&self, key: &str) -> &str {
        self.fields.get(key).map_or("missing", String::as_str)
    }
}

fn parse_result_lines(lines: &[Vec<String>]) -> RecoveryObservation {
    let result = lines
        .iter()
        .find(|tokens| tokens.first().is_some_and(|first| first == "RESULT"))
        .expect("RESULT line");
    let mut fields = BTreeMap::new();
    for token in &result[1..] {
        if let Some((key, value)) = token.split_once('=') {
            fields.insert(key.to_string(), value.to_string());
        }
    }
    RecoveryObservation { fields }
}

/// One full controlled-termination round: spawn writer, park at `phase`,
/// verify and kill the owned child, then recover in a fresh child process.
///
/// # Panics
/// On any supervision/protocol failure (the test itself is the authority).
pub fn run_termination_round(
    run_id: &str,
    phase: CrashPhase,
) -> (CrashExperimentEvidence, RecoveryObservation) {
    assert!(
        crash_experiment_enabled(),
        "real termination requires AF_P34_ENABLE_CRASH_EXPERIMENT=1"
    );
    let root = sandbox_root(run_id);
    let admission = admit(run_id, &root);
    assert_admitted(&admission);
    let exe = child_exe();
    let exe = fs::canonicalize(&exe).expect("canonical exe");
    let identity = CrashExperimentRunIdentity::new(
        run_id,
        CrashChildRole::Writer,
        STORE,
        &format!("sandbox-{run_id}"),
        SUPERVISOR,
        &exe.display().to_string(),
    )
    .expect("run identity");
    let supervisor =
        LocalCrashExperimentSupervisor::new(identity, &exe, &root).expect("supervisor");
    let mut handle = supervisor
        .spawn_writer(phase, &format!("tx-{run_id}"), OWNER)
        .expect("writer spawned");
    supervisor
        .wait_for_phase(&mut handle, phase)
        .expect("phase reached");
    let evidence = supervisor
        .terminate_verified(&mut handle, phase)
        .expect("verified termination");
    assert_eq!(evidence.terminated_by_signal, Some(9), "SIGKILL observed");
    assert_eq!(evidence.lifecycle, "CONFIRMED_EXITED");

    // A brand-new process performs recovery; no in-memory state is shared.
    let recovery_child = supervisor.spawn_recovery(OWNER).expect("recovery spawned");
    let (lines, status) = supervisor
        .collect_result(recovery_child)
        .expect("recovery result");
    assert!(status.success(), "recovery child status {status:?}");
    let observation = parse_result_lines(&lines);
    (evidence, observation)
}

/// Runs a writer child to completion without a parking barrier and then
/// recovers in a second fresh child process.
pub fn run_full_commit_then_reopen(run_id: &str) -> RecoveryObservation {
    assert!(crash_experiment_enabled());
    let root = sandbox_root(run_id);
    assert_admitted(&admit(run_id, &root));
    let exe = fs::canonicalize(child_exe()).expect("canonical exe");
    let identity = CrashExperimentRunIdentity::new(
        run_id,
        CrashChildRole::Writer,
        STORE,
        &format!("sandbox-{run_id}"),
        SUPERVISOR,
        &exe.display().to_string(),
    )
    .expect("run identity");
    let supervisor =
        LocalCrashExperimentSupervisor::new(identity, &exe, &root).expect("supervisor");
    let output = supervisor
        .run_writer_unparked(&format!("tx-{run_id}"), OWNER)
        .expect("writer completed");
    assert!(output.status.success(), "writer status {:?}", output.status);
    let recovery_child = supervisor.spawn_recovery(OWNER).expect("recovery spawned");
    let (lines, status) = supervisor
        .collect_result(recovery_child)
        .expect("recovery result");
    assert!(status.success());
    parse_result_lines(&lines)
}
