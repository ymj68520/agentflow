//! P25 authority freshness / repair transaction gate tests:
//! FTV vocabulary, independent 90-case oracle, tamper negatives,
//! eight draft projections and governance blockers.

use af_audit_runtime::ftv::FreshnessTransactionError;
use af_spec::runtime_authority_freshness_repair_transaction::{
    self, validate_authority_freshness_repair_transaction,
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
    let dir = std::env::temp_dir().join(format!("af-spec-p25-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-authority-freshness-repair-transaction/authority-freshness-repair-transaction-oracle.json",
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
fn freshness_model_validates_clean() {
    assert!(validate_authority_freshness_repair_transaction().is_empty());
}

#[test]
fn ftv_vocabulary_covers_26_codes() {
    let codes = [
        FreshnessTransactionError::CommitAuthorityRevisionStale {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::StoreGenerationChanged {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::OwnerFenceChanged {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::LedgerOwnerChanged {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::PolicyGrantRevoked {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::PreparedIntentMismatch {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::CasRevisionConflict {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::OldOwnershipToken {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::ProofConsumedWithoutCommit {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::RepairAppendWithoutConsumptionFact {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::RepairAuthorityStale {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::RepairStreamHeadChanged {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::RepairTransactionConflict {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::RepairAppendAckUnknown {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::RepairLedgerStateUntrusted {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::InvalidAppendIdentityAtProducer {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::GeneratorParserDomainMismatch {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::NoncanonicalCommittedKey {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::LegacyCommitmentAuthorization {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::DurableRecoveryOverclaim {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::UnknownAutoRetry {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::SplitStorePartialCommit {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::ProviderIdempotencyMissing {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::OracleProvenanceInvalid {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::UnauthorizedGovernanceChange {
            detail: String::new(),
        }
        .code(),
        FreshnessTransactionError::ReleaseGateIncorrectlyOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 26);
    for index in 1..=26 {
        assert!(unique.contains(format!("FTV-{index:03}").as_str()));
    }
}

#[test]
fn independent_freshness_oracle_passes() {
    let verdicts = runtime_authority_freshness_repair_transaction::run_authority_freshness_oracle(
        &repo_root(),
    )
    .expect("corpus loads");
    assert_eq!(verdicts.len(), 90);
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
            case["expected"]["expected_code"] = serde_json::json!("FTV-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_authority_freshness_repair_transaction::run_authority_freshness_oracle(&dir)
            .unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-af-spec-freshness-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error =
        runtime_authority_freshness_repair_transaction::run_authority_freshness_oracle(&dir)
            .unwrap_err();
    assert_eq!(error.code(), "FTV-024");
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
        runtime_authority_freshness_repair_transaction::run_authority_freshness_oracle(&dir)
            .unwrap_err();
    assert_eq!(error.code(), "FTV-024");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error =
        runtime_authority_freshness_repair_transaction::run_authority_freshness_oracle(&dir)
            .unwrap_err();
    assert_eq!(error.code(), "FTV-024");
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
    let faults = af_audit_runtime::p25_matrix::p25_fault_matrix();
    let threats = af_audit_runtime::p25_matrix::p25_threat_matrix();
    assert_eq!(faults.len(), 18);
    assert_eq!(threats.len(), 16);
}

#[test]
fn all_eight_freshness_projections_match_exports() {
    let dir = repo_root()
        .join("docs/implementation/drafts/runtime-authority-freshness-repair-transaction");
    let pairs: [(&str, ProjectionProducer); 8] = [
        (
            "authority-freshness",
            runtime_authority_freshness_repair_transaction::authority_freshness_json,
        ),
        (
            "commit-preconditions",
            runtime_authority_freshness_repair_transaction::commit_preconditions_json,
        ),
        (
            "repair-transaction",
            runtime_authority_freshness_repair_transaction::repair_transaction_json,
        ),
        (
            "repair-recovery",
            runtime_authority_freshness_repair_transaction::repair_recovery_json,
        ),
        (
            "commitment-producer",
            runtime_authority_freshness_repair_transaction::commitment_producer_json,
        ),
        (
            "transaction-recovery",
            runtime_authority_freshness_repair_transaction::transaction_recovery_json,
        ),
        (
            "durable-prototype-preflight",
            runtime_authority_freshness_repair_transaction::durable_prototype_preflight_json,
        ),
        (
            "approval-readiness",
            runtime_authority_freshness_repair_transaction::approval_readiness_json,
        ),
    ];
    for (name, producer) in &pairs {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{name}.draft.json"))).unwrap(),
            producer()
        );
    }
}
