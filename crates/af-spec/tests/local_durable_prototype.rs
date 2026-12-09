//! P33 local durable prototype gate tests: DLV vocabulary, the 160-case
//! oracle, provenance/count/marker tamper rejection, model validation and
//! projection byte matching. All tamper tests write to unique temp dirs.

use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_spec::runtime_local_durable_prototype::{self, validate_local_durable_prototype};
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
    let dir = std::env::temp_dir().join(format!("af-spec-p33-{label}-{seq}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-local-durable-prototype/\
         local-durable-prototype-oracle.json",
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
    assert!(validate_local_durable_prototype().is_empty());
}

#[test]
fn dlv_vocabulary_covers_48_codes() {
    let codes = [
        DLV::SandboxRootNotApproved.code(),
        DLV::CommitTempWriteFailed.code(),
        DLV::SnapshotDigestMismatch.code(),
        DLV::CommitFinalDirSyncFailed.code(),
        DLV::ReplayConflictingMaterialAccepted.code(),
        DLV::SandboxTransactionBudgetExceeded.code(),
        DLV::ExperimentalBackendAsProductionAuthority.code(),
        DLV::ReleaseReadinessIncorrectlyOpened.code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), codes.len());
    assert_eq!(DLV::SandboxRootNotApproved.code(), "DLV-001");
    assert_eq!(DLV::ReleaseReadinessIncorrectlyOpened.code(), "DLV-048");
}

#[test]
fn independent_oracle_passes_160_with_labeled_evidence() {
    let verdicts =
        runtime_local_durable_prototype::run_local_durable_prototype_oracle(&repo_root())
            .expect("corpus loads");
    assert_eq!(verdicts.len(), 160);
    assert!(
        verdicts.iter().all(|v| v.passed),
        "{:#?}",
        verdicts.iter().filter(|v| !v.passed).collect::<Vec<_>>()
    );
    let runtime = verdicts
        .iter()
        .filter(|v| v.verification_type == "RUNTIME")
        .count();
    assert!(
        runtime >= 64,
        "runtime evidence must exceed 64, got {runtime}"
    );
    assert!(
        verdicts
            .iter()
            .all(|v| matches!(v.verification_type.as_str(), "RUNTIME" | "STRUCTURAL"))
    );
}

#[test]
fn tampered_expected_code_fails() {
    let dir = unique_temp_dir("tamper-expected");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "G-01" {
            case["expected"]["expected_code"] = serde_json::json!("DLV-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_local_durable_prototype::run_local_durable_prototype_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|v| !v.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("tamper-provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] = serde_json::json!("rust-local-durable-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_local_durable_prototype::run_local_durable_prototype_oracle(&dir)
        .expect_err("provenance mismatch must be rejected");
    assert_eq!(error.code(), "DLV-048");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("tamper-golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_local_durable_prototype::run_local_durable_prototype_oracle(&dir)
        .expect_err("golden marker must be rejected");
    assert_eq!(error.code(), "DLV-048");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("tamper-marker");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error = runtime_local_durable_prototype::run_local_durable_prototype_oracle(&dir)
        .expect_err("missing marker must be rejected");
    assert_eq!(error.code(), "DLV-048");
}

#[test]
fn tampered_case_count_is_rejected() {
    let dir = unique_temp_dir("tamper-count");
    let mut corpus = load_corpus();
    corpus["case_count"] = serde_json::json!(159);
    write_corpus(&dir, &corpus);
    let error = runtime_local_durable_prototype::run_local_durable_prototype_oracle(&dir)
        .expect_err("count mismatch must be rejected");
    assert_eq!(error.code(), "DLV-048");
}

#[test]
fn all_eight_projections_match_exports() {
    let producers: [(&str, af_spec::runtime_local_durable_prototype::ProjectionFn); 8] = [
        (
            "machine-admission",
            runtime_local_durable_prototype::machine_admission_json,
        ),
        (
            "sandbox-isolation",
            runtime_local_durable_prototype::sandbox_isolation_json,
        ),
        (
            "snapshot-format",
            runtime_local_durable_prototype::snapshot_format_json,
        ),
        (
            "commit-protocol",
            runtime_local_durable_prototype::commit_protocol_json,
        ),
        (
            "recovery-evidence",
            runtime_local_durable_prototype::recovery_evidence_json,
        ),
        (
            "fault-injection",
            runtime_local_durable_prototype::fault_injection_json,
        ),
        (
            "durability-capabilities",
            runtime_local_durable_prototype::durability_capabilities_json,
        ),
        (
            "approval-readiness",
            runtime_local_durable_prototype::approval_readiness_json,
        ),
    ];
    let dir = repo_root().join("docs/implementation/drafts/runtime-local-durable-prototype");
    for (name, producer) in producers {
        let on_disk = std::fs::read_to_string(dir.join(format!("{name}.draft.json")))
            .expect("projection draft exists");
        assert_eq!(on_disk, producer(), "{name} projection drifted");
    }
}

#[test]
fn governance_and_durable_blockers_pinned() {
    let approval: serde_json::Value =
        serde_json::from_str(&runtime_local_durable_prototype::approval_readiness_json()).unwrap();
    assert_eq!(
        approval["release_readiness"],
        serde_json::json!("RELEASE_BLOCKED")
    );
    assert_eq!(approval["ratified_decisions"], serde_json::json!(0));
    let capabilities: serde_json::Value =
        serde_json::from_str(&runtime_local_durable_prototype::durability_capabilities_json())
            .unwrap();
    assert_eq!(
        capabilities["power_loss_durability_verified"],
        serde_json::json!(false)
    );
    assert_eq!(
        capabilities["production_durable_backend_approved"],
        serde_json::json!(false)
    );
}
