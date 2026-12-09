//! P27 trusted-boundary gate tests: TBV vocabulary, the independent
//! 112-case oracle, tamper negatives and projection pinning.

use af_audit_runtime::tbv::TrustedBoundaryError;
use af_spec::runtime_trusted_boundary_transaction::{self, validate_trusted_boundary};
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
    let dir = std::env::temp_dir().join(format!("af-spec-p27-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-trusted-boundary-transaction/\
         trusted-boundary-transaction-oracle.json",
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
fn trusted_boundary_model_validates_clean() {
    assert!(validate_trusted_boundary().is_empty());
}

#[test]
fn tbv_vocabulary_covers_28_codes() {
    let codes = [
        TrustedBoundaryError::CallerSuppliedSnapshotNotTrusted {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::SelfConsistentNotAuthoritative {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::SnapshotNotRegistered {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::RevisionSelfBumped {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::StaleSnapshotHandle {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::ForeignAuthoritySource {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::ProductionAuthorityRootUnreachable {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::CurrentRevisionAdvanced {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::SourceIdentityChanged {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::StoreSourceBindingMismatch {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::ProofWithoutTrustedSource {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::BlockedMissingMachineContract {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::RepairWithoutTransactionIdentity {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::RepairIdentityConflict {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::ProofReusedAcrossTransaction {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::RepairCommittedIndexBypassed {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::DirectProofUseWithoutCommit {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::DirectProtectedAppend {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::NoncanonicalPreCommit {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::LegacyPreCommitAuthorization {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::UnknownPreCommitVersion {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::PreCommitRecordKeyMismatch {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::PostCommitRebindingAttempt {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::AuditCommitMasqueradesAdmission {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::UnknownDowngradedToNotApplied {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::RecoveryFactInsufficient {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::DurablePrototypeOverclaim {
            detail: String::new(),
        }
        .code(),
        TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 28);
    for index in 1..=28u8 {
        assert!(unique.contains(format!("TBV-{index:03}").as_str()));
    }
}

#[test]
fn independent_trusted_boundary_oracle_passes() {
    let verdicts = runtime_trusted_boundary_transaction::run_trusted_boundary_oracle(&repo_root())
        .expect("corpus loads");
    assert_eq!(verdicts.len(), 112);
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
        if case["case_id"] == "F-02" {
            case["expected"]["expected_code"] = serde_json::json!("TBV-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_trusted_boundary_transaction::run_trusted_boundary_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] = serde_json::json!("af-spec-rust-generator (forbidden)");
    write_corpus(&dir, &corpus);
    let error =
        runtime_trusted_boundary_transaction::run_trusted_boundary_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "TBV-028");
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
        runtime_trusted_boundary_transaction::run_trusted_boundary_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "TBV-028");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error =
        runtime_trusted_boundary_transaction::run_trusted_boundary_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "TBV-028");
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
    let faults = af_audit_runtime::p27_matrix::p27_fault_matrix();
    let threats = af_audit_runtime::p27_matrix::p27_threat_matrix();
    assert_eq!(faults.len(), 24);
    assert_eq!(threats.len(), 18);
}

#[test]
fn all_eight_trusted_boundary_projections_match_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-trusted-boundary-transaction");
    let pairs: [(&str, ProjectionProducer); 8] = [
        (
            "authority-provenance",
            runtime_trusted_boundary_transaction::authority_provenance_json,
        ),
        (
            "commit-authority-boundary",
            runtime_trusted_boundary_transaction::commit_authority_boundary_json,
        ),
        (
            "repair-transaction-identity",
            runtime_trusted_boundary_transaction::repair_transaction_identity_json,
        ),
        (
            "repair-ledger-ownership",
            runtime_trusted_boundary_transaction::repair_ledger_ownership_json,
        ),
        (
            "canonical-precommit",
            runtime_trusted_boundary_transaction::canonical_precommit_json,
        ),
        (
            "security-fact-separation",
            runtime_trusted_boundary_transaction::security_fact_separation_json,
        ),
        (
            "durable-prototype-admission",
            runtime_trusted_boundary_transaction::durable_prototype_admission_json,
        ),
        (
            "approval-readiness",
            runtime_trusted_boundary_transaction::approval_readiness_json,
        ),
    ];
    for (name, producer) in &pairs {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{name}.draft.json"))).unwrap(),
            producer()
        );
    }
}
