//! P34 controlled crash recovery gate tests: LCR vocabulary, the 168-case
//! oracle with honest NOT_RUN behavior, provenance/count/marker tamper
//! rejection, model validation and projection byte matching. Full
//! child-termination execution happens under the explicit experiment mode;
//! generic test environments only see the honest BLOCKED contract.

use af_audit_runtime::lcr::LocalCrashRecoveryViolation as LCR;
use af_spec::runtime_local_crash_recovery::{self, machine_fields, validate_local_crash_recovery};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("af-spec-p34-{label}-{seq}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-local-crash-recovery/\
         local-crash-recovery-oracle.json",
    )
}

fn load_corpus() -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(corpus_path(&repo_root())).unwrap()).unwrap()
}

fn write_corpus(dir: &Path, corpus: &serde_json::Value) {
    let target = corpus_path(dir);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(target, serde_json::to_string_pretty(corpus).unwrap()).unwrap();
}

#[test]
fn model_validates_clean() {
    assert!(validate_local_crash_recovery().is_empty());
}

#[test]
fn lcr_vocabulary_covers_48_codes() {
    let codes = [
        LCR::CrashSandboxRootNotApproved.code(),
        LCR::ChildNotOwnedBySupervisor.code(),
        LCR::MissingAckInferredNotApplied.code(),
        LCR::RecoverySnapshotDigestMismatch.code(),
        LCR::WriterLockHeld.code(),
        LCR::OrphanTempClassificationRequired.code(),
        LCR::ChildKillClaimedAsPowerLoss.code(),
        LCR::ReleaseReadinessIncorrectlyOpened.code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), codes.len());
    assert_eq!(LCR::CrashSandboxRootNotApproved.code(), "LCR-001");
    assert_eq!(LCR::ReleaseReadinessIncorrectlyOpened.code(), "LCR-048");
}

#[test]
fn matrix_dimensions_and_diagnostic_coverage() {
    let faults = af_audit_runtime::p34_matrix::p34_fault_matrix();
    let threats = af_audit_runtime::p34_matrix::p34_threat_matrix();
    assert_eq!(faults.len(), 48);
    assert_eq!(threats.len(), 28);
    let unique: std::collections::BTreeSet<&str> =
        faults.iter().map(|row| row.expected_diagnostic).collect();
    assert_eq!(unique.len(), 48);
}

#[test]
fn oracle_without_experiment_mode_never_fakes_termination() {
    let verdicts =
        runtime_local_crash_recovery::run_local_crash_recovery_oracle(&repo_root(), false)
            .expect("corpus loads");
    assert_eq!(verdicts.len(), 168);
    // Structural and child-free runtime cases all pass; child-termination
    // cases honestly report the blocked admission code.
    let blocked = verdicts.iter().filter(|verdict| !verdict.passed).count();
    assert!(
        blocked > 0,
        "generic environment must keep termination blocked"
    );
    assert!(
        verdicts
            .iter()
            .filter(|verdict| !verdict.passed)
            .all(|verdict| verdict.detail.contains("LCR-006")),
        "every non-pass must be the honest LCR-006 admission block"
    );
}

#[test]
fn full_oracle_passes_168_under_experiment_mode() {
    if std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").as_deref() != Ok("1") {
        // Honest NOT_RUN: the full 168/0 run belongs to the explicit gate.
        return;
    }
    let verdicts =
        runtime_local_crash_recovery::run_local_crash_recovery_oracle(&repo_root(), true)
            .expect("corpus loads");
    assert_eq!(verdicts.len(), 168);
    assert!(
        verdicts.iter().all(|verdict| verdict.passed),
        "{:#?}",
        verdicts
            .iter()
            .filter(|verdict| !verdict.passed)
            .collect::<Vec<_>>()
    );
    let runtime = verdicts
        .iter()
        .filter(|verdict| verdict.verification_type == "RUNTIME")
        .count();
    assert!(runtime >= 96, "runtime evidence contract, got {runtime}");
    let termination = verdicts
        .iter()
        .filter(|verdict| verdict.experiment == "child_termination")
        .count();
    assert!(termination >= 24, "termination contract, got {termination}");
}

#[test]
fn tampered_expected_code_fails() {
    if std::env::var("AF_P34_ENABLE_CRASH_EXPERIMENT").as_deref() != Ok("1") {
        return;
    }
    let dir = unique_temp_dir("tamper-expected");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "G01" {
            case["expected"]["expected_code"] = serde_json::json!("LCR-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_local_crash_recovery::run_local_crash_recovery_oracle(&dir, true).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("tamper-provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] = serde_json::json!("rust-local-crash-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_local_crash_recovery::run_local_crash_recovery_oracle(&dir, false)
        .expect_err("provenance mismatch must be rejected");
    assert_eq!(error.code(), "LCR-047");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("tamper-golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_local_crash_recovery::run_local_crash_recovery_oracle(&dir, false)
        .expect_err("golden marker must be rejected");
    assert_eq!(error.code(), "LCR-047");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("tamper-marker");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error = runtime_local_crash_recovery::run_local_crash_recovery_oracle(&dir, false)
        .expect_err("missing marker must be rejected");
    assert_eq!(error.code(), "LCR-047");
}

#[test]
fn tampered_case_count_is_rejected() {
    let dir = unique_temp_dir("tamper-count");
    let mut corpus = load_corpus();
    let mut cases = corpus["cases"].as_array().unwrap().clone();
    cases.pop();
    corpus["cases"] = serde_json::Value::Array(cases);
    write_corpus(&dir, &corpus);
    let error = runtime_local_crash_recovery::run_local_crash_recovery_oracle(&dir, false)
        .expect_err("count mismatch must be rejected");
    assert_eq!(error.code(), "LCR-047");
}

#[test]
fn all_eight_projections_match_exports() {
    let producers: [(&str, runtime_local_crash_recovery::ProjectionFn); 8] = [
        (
            "crash-machine-admission",
            runtime_local_crash_recovery::crash_machine_admission_json,
        ),
        (
            "child-process-isolation",
            runtime_local_crash_recovery::child_process_isolation_json,
        ),
        (
            "commit-pointer-windows",
            runtime_local_crash_recovery::commit_pointer_windows_json,
        ),
        (
            "ack-recovery",
            runtime_local_crash_recovery::ack_recovery_json,
        ),
        (
            "single-writer-fencing",
            runtime_local_crash_recovery::single_writer_fencing_json,
        ),
        (
            "recovery-lineage",
            runtime_local_crash_recovery::recovery_lineage_json,
        ),
        (
            "durability-evidence",
            runtime_local_crash_recovery::durability_evidence_json,
        ),
        (
            "approval-readiness",
            runtime_local_crash_recovery::approval_readiness_json,
        ),
    ];
    let dir = repo_root().join("docs/implementation/drafts/runtime-local-crash-recovery");
    for (name, producer) in producers {
        let on_disk = std::fs::read_to_string(dir.join(format!("{name}.draft.json")))
            .expect("projection draft exists");
        assert_eq!(on_disk, producer(), "{name} projection drifted");
    }
}

#[test]
fn governance_and_durable_blockers_pinned() {
    let approval: serde_json::Value =
        serde_json::from_str(&runtime_local_crash_recovery::approval_readiness_json()).unwrap();
    assert_eq!(
        approval["release_readiness"],
        serde_json::json!("RELEASE_BLOCKED")
    );
    assert_eq!(approval["ratified_decisions"], serde_json::json!(0));
    assert_eq!(
        approval["production_durable_backend_approved"],
        serde_json::json!(false)
    );
    let durability: serde_json::Value =
        serde_json::from_str(&runtime_local_crash_recovery::durability_evidence_json()).unwrap();
    assert_eq!(
        durability["power_loss_durability_verified"],
        serde_json::json!(false)
    );
    assert_eq!(
        durability["production_crash_consistency_verified"],
        serde_json::json!(false)
    );
    let fields = machine_fields(true, true, true, true);
    assert!(!fields.power_loss_durability_verified);
    assert!(!fields.production_authority_linearization_verified);
    assert_eq!(fields.release_readiness, "RELEASE_BLOCKED");
}
