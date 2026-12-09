//! P20 authority proof binding tests.
//!
//! Covers the PBV diagnostic family, the operation-level and commit-status
//! orderings, release-surface isolation, the independent 68-case oracle,
//! tamper negatives and byte-pinned projection exports.

use af_audit_runtime::binding::ProofBindingError;
use af_spec::runtime_audit_proof_binding::{
    self, release_proof_api_inventory, validate_audit_proof_binding,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn context() -> af_spec::runtime_validation::ValidationContext {
    af_spec::runtime_validation::ValidationContext::repo(&repo_root()).expect("repo context")
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_temp_dir(label: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("af-spec-p20-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-audit-proof-binding/audit-proof-binding-oracle.json",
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
fn proof_binding_model_validates_clean() {
    assert!(validate_audit_proof_binding().is_empty());
}

#[test]
fn release_inventory_excludes_forged_construction_paths() {
    let inventory = release_proof_api_inventory();
    let joined = inventory.join("|");
    assert!(!joined.contains("records_mut"));
    assert!(!joined.contains("fault_injection"));
    assert!(!joined.contains("production_durable_witness"));
    assert!(joined.contains("AuthorityProofIssuer::issue"));
    assert!(joined.contains("ActionStartGate::admit"));
    assert!(joined.contains("verify_witness"));
}

#[test]
fn pbv_vocabulary_covers_twenty_one_codes() {
    let codes = [
        ProofBindingError::ProofWithoutSourceAuthority {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::ProofConstructionUnrestricted {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::ProofActionMismatch {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::ProofRunEpochMismatch {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::ProofScopeIntentMismatch {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::StaleAuthorityRevision {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::StaleFence {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::CommitWitnessMissing {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::WitnessStreamSeqDigestMismatch {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::WitnessActionMismatch {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::RecorderAvailableMasqueradesCommit {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::ModelCommitMasqueradesDurable {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::TestWitnessMasqueradesProduction {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::UnknownAutoRetried {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::ConflictingRedelivery {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::HoldProofCrossOperation {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::CorrectionProofCrossStream {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::IncidentCauseProofMismatch {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::TrustedHeadMasqueradesCommit {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::ProvenanceOrGoldenMasquerade {
            detail: String::new(),
        }
        .code(),
        ProofBindingError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 21);
    for index in 1..=21 {
        assert!(unique.contains(format!("PBV-{index:03}").as_str()));
    }
}

#[test]
fn operation_and_commit_level_orderings_are_strict() {
    use af_audit_runtime::binding::OperationAuthorizationLevel;
    use af_audit_runtime::witness::CommitStatusLevel;
    assert!(
        OperationAuthorizationLevel::ObjectExistenceVerified
            < OperationAuthorizationLevel::ObjectIntegrityVerified
            && OperationAuthorizationLevel::ObjectIntegrityVerified
                < OperationAuthorizationLevel::AuthorityContextVerified
            && OperationAuthorizationLevel::AuthorityContextVerified
                < OperationAuthorizationLevel::ActionAuthorizationVerified
    );
    assert!(!OperationAuthorizationLevel::AuthorityContextVerified.action_authorized());
    assert!(OperationAuthorizationLevel::ActionAuthorizationVerified.action_authorized());
    assert!(
        CommitStatusLevel::RecorderAvailable < CommitStatusLevel::AuditAppendAccepted
            && CommitStatusLevel::AuditAppendAccepted < CommitStatusLevel::AuditCommittedInModel
            && CommitStatusLevel::AuditCommittedInModel < CommitStatusLevel::TestCommitWitnessed
            && CommitStatusLevel::TestCommitWitnessed
                < CommitStatusLevel::ProductionDurableCommitVerified
    );
    assert!(CommitStatusLevel::ProductionDurableCommitVerified.is_production_durable());
}

#[test]
fn fault_matrix_is_contiguous_and_fully_mapped() {
    use af_audit_runtime::recovery::P20_FAULT_MATRIX;
    assert_eq!(P20_FAULT_MATRIX.len(), 16);
    for (index, row) in P20_FAULT_MATRIX.iter().enumerate() {
        assert_eq!(row.fault_id, format!("P20-F{:02}", index + 1));
        assert!(!row.test_reference.is_empty());
        assert!(!row.oracle_reference.is_empty());
    }
}

#[test]
fn independent_proof_binding_oracle_passes() {
    let verdicts = runtime_audit_proof_binding::run_audit_proof_binding_oracle(&repo_root())
        .expect("corpus loads");
    assert_eq!(verdicts.len(), 68);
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
        if case["case_id"] == "AUTH-03" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_audit_proof_binding::run_audit_proof_binding_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn cross_action_proof_replacement_is_detected() {
    let dir = unique_temp_dir("cross-action");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "GATE-07" {
            // Forging the expectation hides the witness/action mismatch.
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_audit_proof_binding::run_audit_proof_binding_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn production_claim_tamper_is_detected() {
    let dir = unique_temp_dir("production");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "WIT-08" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_audit_proof_binding::run_audit_proof_binding_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-af-spec-proof-binding-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_audit_proof_binding::run_audit_proof_binding_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "PBV-020");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_audit_proof_binding::run_audit_proof_binding_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "PBV-020");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error = runtime_audit_proof_binding::run_audit_proof_binding_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "PBV-020");
}

#[test]
fn governance_and_p17_blockers_are_preserved() {
    assert_eq!(af_spec::JOURNAL_EVENT_FAMILY.len(), 22);
    assert_eq!(af_spec::RUNTIME_COMMANDS.len(), 11);
    assert_eq!(af_spec::INTERNAL_DECISIONS.len(), 5);
    assert_eq!(af_spec::opcodes::FROZEN_OPCODES.len(), 13);
    const { assert!(!af_spec::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied) };
    let summary = af_spec::runtime_readiness::ReadinessSummary::evaluate(
        af_spec::runtime_contracts::CONTRACT_INVENTORY,
        &context(),
    );
    assert_eq!(
        summary.aggregate,
        af_spec::runtime_readiness::MaturityLevel::ReleaseBlocked
    );
}

#[test]
fn all_eight_proof_binding_projections_match_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-audit-proof-binding");
    assert_eq!(
        std::fs::read_to_string(dir.join("authority-proof.draft.json")).unwrap(),
        runtime_audit_proof_binding::authority_proof_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("evidence-context.draft.json")).unwrap(),
        runtime_audit_proof_binding::evidence_context_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("commit-witness.draft.json")).unwrap(),
        runtime_audit_proof_binding::commit_witness_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("action-gate.draft.json")).unwrap(),
        runtime_audit_proof_binding::action_gate_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("crash-recovery.draft.json")).unwrap(),
        runtime_audit_proof_binding::crash_recovery_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("trust-boundary.draft.json")).unwrap(),
        runtime_audit_proof_binding::trust_boundary_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("cross-plane-proof.draft.json")).unwrap(),
        runtime_audit_proof_binding::cross_plane_proof_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("approval-readiness.draft.json")).unwrap(),
        runtime_audit_proof_binding::approval_readiness_json()
    );
}
