//! P26 execution security closure gate tests: ECV vocabulary, the
//! independent 100-case oracle, tamper negatives and projection pinning.

use af_audit_runtime::ecv::ExecutionClosureError;
use af_spec::runtime_execution_security_closure::{self, validate_execution_security_closure};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

type ProjectionProducer = fn() -> String;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("af-spec-p26-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-execution-security-closure/execution-security-closure-oracle.json",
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
fn closure_model_validates_clean() {
    assert!(validate_execution_security_closure().is_empty());
}

#[test]
fn ecv_vocabulary_covers_24_codes() {
    let codes = [
        ExecutionClosureError::MissingCommitFreshness {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::StaleAuthorityRevision {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::StaleOwnerFence {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::CasRevisionConflict {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::LedgerOwnerMismatch {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::ConflictingRedelivery {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::GrantPolicySourceMissing {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::GrantRevokedAtCommit {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::PolicyNarrowedAtCommit {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::BlockedMissingAuthoritySource {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::LegacyRepairEntryUsed {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::RepairHalfTransaction {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::DuplicateProofConsumption {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::RepairAckUnknown {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::RepairRecoveryUntrusted {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::NoncanonicalCommitmentProducer {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::LegacyCommitmentAuthorization {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::UnknownCommitmentVersion {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::WitnessWithoutCanonicalKey {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::IllegalStateInference {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::UnknownAutoRetry {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::RecoveryEvidenceInsufficient {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::DurabilityOverclaim {
            detail: String::new(),
        }
        .code(),
        ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 24);
    for index in 1..=24u8 {
        assert!(unique.contains(format!("ECV-{index:03}").as_str()));
    }
}

#[test]
fn independent_closure_oracle_passes() {
    let verdicts = runtime_execution_security_closure::run_execution_closure_oracle(&repo_root())
        .expect("corpus loads");
    assert_eq!(verdicts.len(), 100);
    assert!(
        verdicts.iter().all(|verdict| verdict.passed),
        "{:#?}",
        verdicts
            .iter()
            .filter(|verdict| !verdict.passed)
            .collect::<Vec<_>>()
    );
}

#[test]
fn tampered_expected_code_fails() {
    let dir = unique_temp_dir("tamper");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "F-01" {
            case["expected"]["expected_code"] = serde_json::json!("ECV-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_execution_security_closure::run_execution_closure_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-af-spec-closure-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_execution_security_closure::run_execution_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "ECV-024");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_execution_security_closure::run_execution_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "ECV-024");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error = runtime_execution_security_closure::run_execution_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "ECV-024");
}

#[test]
fn governance_blockers_are_preserved() {
    assert_eq!(af_spec::JOURNAL_EVENT_FAMILY.len(), 22);
    assert_eq!(af_spec::RUNTIME_COMMANDS.len(), 11);
    assert_eq!(af_spec::INTERNAL_DECISIONS.len(), 5);
    assert_eq!(af_spec::opcodes::FROZEN_OPCODES.len(), 13);
    const {
        assert!(!af_spec::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied);
    }
    let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
    assert_eq!((missing, durable), (1, 0));
    let faults = af_audit_runtime::p26_matrix::p26_fault_matrix();
    let threats = af_audit_runtime::p26_matrix::p26_threat_matrix();
    assert_eq!(faults.len(), 24);
    assert_eq!(threats.len(), 16);
}

#[test]
fn all_eight_closure_projections_match_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-execution-security-closure");
    let pairs: [(&str, ProjectionProducer); 8] = [
        (
            "execution-entry-surfaces",
            runtime_execution_security_closure::execution_entry_surfaces_json,
        ),
        (
            "mandatory-commit-freshness",
            runtime_execution_security_closure::mandatory_commit_freshness_json,
        ),
        (
            "grant-policy-authority",
            runtime_execution_security_closure::grant_policy_authority_json,
        ),
        (
            "repair-path-closure",
            runtime_execution_security_closure::repair_path_closure_json,
        ),
        (
            "crash-recovery",
            runtime_execution_security_closure::crash_recovery_json,
        ),
        (
            "canonical-commitment-enforcement",
            runtime_execution_security_closure::canonical_commitment_enforcement_json,
        ),
        (
            "security-threats",
            runtime_execution_security_closure::security_threats_json,
        ),
        (
            "approval-readiness",
            runtime_execution_security_closure::approval_readiness_json,
        ),
    ];
    for (name, producer) in &pairs {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{name}.draft.json"))).unwrap(),
            producer()
        );
    }
}
