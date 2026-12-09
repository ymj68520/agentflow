//! P24 authority-enforcement / D-A transaction gate tests.
//!
//! Covers the AEV diagnostic family, mandatory store enforcement, the
//! resolver-backed repair issuer, commitment compatibility, the
//! six-entry P23 oracle-independence review, the independent 76-case
//! oracle with tamper negatives and the eight draft projections.

use af_audit_runtime::aev::AuthorityEnforcementError;
use af_spec::runtime_authority_enforcement_transaction::{
    self, p23_oracle_independence_review, validate_authority_enforcement_transaction,
};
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
    let dir = std::env::temp_dir().join(format!("af-spec-p24-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-authority-enforcement-transaction/authority-enforcement-transaction-oracle.json",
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
fn enforcement_model_validates_clean() {
    assert!(validate_authority_enforcement_transaction().is_empty());
}

#[test]
fn aev_vocabulary_covers_26_codes() {
    let codes = [
        AuthorityEnforcementError::StoreAuthorityNotEnforced {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::SharedIdentityWithoutOwnership {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::AuthoritySourceMismatch {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::StaleStoreGeneration {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::LedgerOwnerMismatch {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::StaleOwnerFence {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::TestOnlyAuthorityOverreach {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::RepairSelfIssuance {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::RepairEvidenceNotAuthoritative {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::RepairOperationMismatch {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::RepairProofInvalidatedBeforeExecution {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::CommitmentParserAmbiguity {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::CommitmentRoundTripFailure {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::LegacyVersionUpgradeAttempt {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::OracleExpectationWithoutBasis {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::OracleExpectedBackfitActual {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::TransactionCasConflict {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::TransactionPartialState {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::CommitAckLossMisclassified {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::UntrustedTransactionState {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::UnknownAutoRetry {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::SplitCommitAtomicityOverclaim {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::ProviderIdempotencyMissing {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::ModelTransactionDurableOverclaim {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::UnauthorizedRegistryClaim {
            detail: String::new(),
        }
        .code(),
        AuthorityEnforcementError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 26);
    for index in 1..=26 {
        assert!(unique.contains(format!("AEV-{index:03}").as_str()));
    }
}

#[test]
fn independent_enforcement_oracle_passes() {
    let verdicts =
        runtime_authority_enforcement_transaction::run_authority_enforcement_oracle(&repo_root())
            .expect("corpus loads");
    assert_eq!(verdicts.len(), 76);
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
        if case["case_id"] == "F-03" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_authority_enforcement_transaction::run_authority_enforcement_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-af-spec-authority-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_authority_enforcement_transaction::run_authority_enforcement_oracle(&dir)
        .unwrap_err();
    assert_eq!(error.code(), "AEV-016");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_authority_enforcement_transaction::run_authority_enforcement_oracle(&dir)
        .unwrap_err();
    assert_eq!(error.code(), "AEV-016");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error = runtime_authority_enforcement_transaction::run_authority_enforcement_oracle(&dir)
        .unwrap_err();
    assert_eq!(error.code(), "AEV-015");
}

#[test]
fn p23_oracle_review_documents_six_entries() {
    let review = p23_oracle_independence_review();
    assert_eq!(review.len(), 6);
    assert!(
        review
            .iter()
            .all(|entry| entry.evidence_status == "ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE")
    );
    assert!(
        review
            .iter()
            .all(|entry| !entry.independent_basis.is_empty())
    );
    let ids: std::collections::BTreeSet<&str> =
        review.iter().map(|entry| entry.review_id).collect();
    assert_eq!(ids.len(), 6);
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
    let faults = af_audit_runtime::p24_matrix::p24_fault_matrix();
    let threats = af_audit_runtime::p24_matrix::p24_threat_matrix();
    assert_eq!(faults.len(), 16);
    assert_eq!(threats.len(), 16);
}

#[test]
fn all_eight_enforcement_projections_match_exports() {
    let dir =
        repo_root().join("docs/implementation/drafts/runtime-authority-enforcement-transaction");
    let pairs: [(&str, ProjectionProducer); 8] = [
        (
            "store-enforcement",
            runtime_authority_enforcement_transaction::store_enforcement_json,
        ),
        (
            "repair-issuer-provenance",
            runtime_authority_enforcement_transaction::repair_issuer_provenance_json,
        ),
        (
            "commitment-compatibility",
            runtime_authority_enforcement_transaction::commitment_compatibility_json,
        ),
        (
            "oracle-independence",
            runtime_authority_enforcement_transaction::oracle_independence_json,
        ),
        (
            "transaction-model",
            runtime_authority_enforcement_transaction::transaction_model_json,
        ),
        (
            "crash-recovery",
            runtime_authority_enforcement_transaction::crash_recovery_json,
        ),
        (
            "db-dc-compatibility",
            runtime_authority_enforcement_transaction::db_dc_compatibility_json,
        ),
        (
            "approval-readiness",
            runtime_authority_enforcement_transaction::approval_readiness_json,
        ),
    ];
    for (name, producer) in &pairs {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{name}.draft.json"))).unwrap(),
            producer()
        );
    }
}
