//! P23 store-authority preflight tests.
//!
//! Covers the SAV diagnostic family, store provenance, repair closure,
//! canonicalization, the independent 74-case oracle and tamper negatives.

use af_audit_runtime::sav::StoreAuthorityError;
use af_spec::runtime_store_authority_preflight::{self, validate_store_authority_preflight};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

type ProjectionProducer = fn() -> String;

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
    let dir = std::env::temp_dir().join(format!("af-spec-p23-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-store-authority-durable-preflight/store-authority-durable-decision-oracle.json",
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
fn preflight_model_validates_clean() {
    assert!(validate_store_authority_preflight().is_empty());
}

#[test]
fn sav_vocabulary_covers_24_codes() {
    let codes = [
        StoreAuthorityError::LabelImpersonatesAuthority {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::DuplicateLogicalStoreIdentity {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::ForeignStorePermit {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::StaleStoreGeneration {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::LedgerOwnerMismatch {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::LedgerLostFailClosed {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::StaleOwnerFence {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::PermitDoubleConsumption {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::ConsumptionTransitionInconsistency {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::RepairProofMissing {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::RepairProofCrossOperation {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::RepairEvidenceStreamMismatch {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::RepairRevisionStale {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::LegalHoldSelfAttestationOverreach {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::LegalHoldCrossScope {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::CommitmentNonCanonicalEncoding {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::CommitmentUnknownVersion {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::LegacyCommitmentAuthorization {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::DurableCandidateOverclaim {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::ProviderIdempotencyMissing {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::ConditionalDecisionMissingEvidence {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::InvalidOracleProvenance {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::UnauthorizedMaturityClaim {
            detail: String::new(),
        }
        .code(),
        StoreAuthorityError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 24);
    for index in 1..=24 {
        assert!(unique.contains(format!("SAV-{index:03}").as_str()));
    }
}

#[test]
fn independent_preflight_oracle_passes() {
    let verdicts = runtime_store_authority_preflight::run_store_authority_oracle(&repo_root())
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
        if case["case_id"] == "REP-01" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_store_authority_preflight::run_store_authority_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn store_label_tamper_is_detected() {
    let dir = unique_temp_dir("label");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "SID-02" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_store_authority_preflight::run_store_authority_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn durable_overclaim_tamper_is_detected() {
    let dir = unique_temp_dir("durable");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "GOV-03" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_store_authority_preflight::run_store_authority_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-af-spec-store-authority-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error = runtime_store_authority_preflight::run_store_authority_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "SAV-022");
}

#[test]
fn golden_impersonation_is_rejected() {
    let dir = unique_temp_dir("golden");
    let mut corpus = load_corpus();
    let mut markers = corpus["status_markers"].as_array().unwrap().clone();
    markers.push(serde_json::json!("GOLDEN_FROZEN"));
    corpus["status_markers"] = serde_json::Value::Array(markers);
    write_corpus(&dir, &corpus);
    let error = runtime_store_authority_preflight::run_store_authority_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "SAV-022");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error = runtime_store_authority_preflight::run_store_authority_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "SAV-022");
}

#[test]
fn governance_and_p17_blockers_are_preserved() {
    assert_eq!(af_spec::JOURNAL_EVENT_FAMILY.len(), 22);
    assert_eq!(af_spec::RUNTIME_COMMANDS.len(), 11);
    assert_eq!(af_spec::INTERNAL_DECISIONS.len(), 5);
    assert_eq!(af_spec::opcodes::FROZEN_OPCODES.len(), 13);
    const {
        assert!(!af_spec::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied);
    }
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
fn all_eight_preflight_projections_match_exports() {
    let dir =
        repo_root().join("docs/implementation/drafts/runtime-store-authority-durable-preflight");
    let pairs: [(&str, ProjectionProducer); 8] = [
        (
            "store-authority",
            runtime_store_authority_preflight::store_authority_json,
        ),
        (
            "store-lifecycle",
            runtime_store_authority_preflight::store_lifecycle_json,
        ),
        (
            "consumption-ownership",
            runtime_store_authority_preflight::consumption_ownership_json,
        ),
        (
            "repair-authorization",
            runtime_store_authority_preflight::repair_authorization_json,
        ),
        (
            "legal-hold-trust",
            runtime_store_authority_preflight::legal_hold_trust_json,
        ),
        (
            "commitment-canonicalization",
            runtime_store_authority_preflight::commitment_canonicalization_json,
        ),
        (
            "durable-decision",
            runtime_store_authority_preflight::durable_decision_json,
        ),
        (
            "approval-readiness",
            runtime_store_authority_preflight::approval_readiness_json,
        ),
    ];
    for (name, producer) in &pairs {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{name}.draft.json"))).unwrap(),
            producer()
        );
    }
}
