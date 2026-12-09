//! P22 commitment/permit closure tests.
//!
//! Covers the CPC diagnostic family, full-width commitment, store-scoped
//! permits, the independent 74-case oracle, tamper negatives and
//! byte-pinned projections.

use af_audit_runtime::cpc::ClosureError;
use af_spec::runtime_commitment_permit_closure::{self, validate_commitment_permit_closure};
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
    let dir = std::env::temp_dir().join(format!("af-spec-p22-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-commitment-permit-closure/commitment-permit-closure-oracle.json",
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
    assert!(validate_commitment_permit_closure().is_empty());
}

#[test]
fn cpc_vocabulary_covers_23_codes() {
    let codes = [
        ClosureError::TruncatedCommitment {
            detail: String::new(),
        }
        .code(),
        ClosureError::CommitmentEncodingAmbiguity {
            detail: String::new(),
        }
        .code(),
        ClosureError::LegacyCommitmentImpersonation {
            detail: String::new(),
        }
        .code(),
        ClosureError::PostCommitRebinding {
            detail: String::new(),
        }
        .code(),
        ClosureError::WitnessWithoutCommittedMaterial {
            detail: String::new(),
        }
        .code(),
        ClosureError::ForeignStorePermit {
            detail: String::new(),
        }
        .code(),
        ClosureError::PermitDoubleConsumption {
            detail: String::new(),
        }
        .code(),
        ClosureError::InconsistentConsumptionLedger {
            detail: String::new(),
        }
        .code(),
        ClosureError::GateRecorderInconsistency {
            detail: String::new(),
        }
        .code(),
        ClosureError::GateMachineInconsistency {
            detail: String::new(),
        }
        .code(),
        ClosureError::StaleOwnerFence {
            detail: String::new(),
        }
        .code(),
        ClosureError::LegacyCorrectionBypass {
            detail: String::new(),
        }
        .code(),
        ClosureError::HoldSelfAttestation {
            detail: String::new(),
        }
        .code(),
        ClosureError::IncidentGenericVerdict {
            detail: String::new(),
        }
        .code(),
        ClosureError::RepairContextAuthorizationMissing {
            detail: String::new(),
        }
        .code(),
        ClosureError::AuditStartConflation {
            detail: String::new(),
        }
        .code(),
        ClosureError::AckTypeConflation {
            detail: String::new(),
        }
        .code(),
        ClosureError::UnknownDowngrade {
            detail: String::new(),
        }
        .code(),
        ClosureError::SplitStoreAtomicityOverclaim {
            detail: String::new(),
        }
        .code(),
        ClosureError::ModelDurableMasquerade {
            detail: String::new(),
        }
        .code(),
        ClosureError::InvalidOracleProvenance {
            detail: String::new(),
        }
        .code(),
        ClosureError::UnauthorizedMaturityClaim {
            detail: String::new(),
        }
        .code(),
        ClosureError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 23);
    for index in 1..=23 {
        assert!(unique.contains(format!("CPC-{index:03}").as_str()));
    }
}

#[test]
fn fault_and_threet_matrices_are_complete() {
    assert_eq!(af_audit_runtime::closure::P22Fault::ALL.len(), 24);
    assert_eq!(af_audit_runtime::closure::p22_threat_matrix().len(), 20);
    assert_eq!(
        af_audit_runtime::closure::run_simulation_matrix().len(),
        24 * 3
    );
}

#[test]
fn independent_closure_oracle_passes() {
    let verdicts =
        runtime_commitment_permit_closure::run_commitment_permit_closure_oracle(&repo_root())
            .expect("corpus loads");
    assert_eq!(verdicts.len(), 74);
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
        if case["case_id"] == "PER-02" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_commitment_permit_closure::run_commitment_permit_closure_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn truncated_commitment_tamper_is_detected() {
    let dir = unique_temp_dir("truncated");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "CMT-02" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_commitment_permit_closure::run_commitment_permit_closure_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn durable_claim_tamper_is_detected() {
    let dir = unique_temp_dir("durable");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "GOV-06" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_commitment_permit_closure::run_commitment_permit_closure_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-af-spec-commitment-closure-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error =
        runtime_commitment_permit_closure::run_commitment_permit_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "CPC-021");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error =
        runtime_commitment_permit_closure::run_commitment_permit_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "CPC-021");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error =
        runtime_commitment_permit_closure::run_commitment_permit_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "CPC-021");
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

type ProjectionProducer = fn() -> String;

#[test]
fn all_eight_closure_projections_match_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-commitment-permit-closure");
    let pairs: [(&str, ProjectionProducer); 8] = [
        (
            "commitment-integrity",
            runtime_commitment_permit_closure::commitment_integrity_json,
        ),
        (
            "commitment-compatibility",
            runtime_commitment_permit_closure::commitment_compatibility_json,
        ),
        (
            "permit-consumption",
            runtime_commitment_permit_closure::permit_consumption_json,
        ),
        (
            "legacy-authority",
            runtime_commitment_permit_closure::legacy_authority_json,
        ),
        (
            "recovery-classification",
            runtime_commitment_permit_closure::recovery_classification_json,
        ),
        (
            "durable-candidates",
            runtime_commitment_permit_closure::durable_candidates_json,
        ),
        (
            "security-threats",
            runtime_commitment_permit_closure::security_threats_json,
        ),
        (
            "approval-readiness",
            runtime_commitment_permit_closure::approval_readiness_json,
        ),
    ];
    for (name, producer) in &pairs {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{name}.draft.json"))).unwrap(),
            producer()
        );
    }
}
