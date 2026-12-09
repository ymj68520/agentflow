//! P30 transaction integrity and recovery closure gate tests: TIV
//! vocabulary, the independent 136-case oracle, tamper negatives,
//! governance preservation and projection pinning.

use af_audit_runtime::tiv::TransactionIntegrityError as TIV;
use af_spec::runtime_transaction_integrity_recovery::{
    self, validate_transaction_integrity_recovery,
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
    let dir = std::env::temp_dir().join(format!("af-spec-p30-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-transaction-integrity-recovery/\
         transaction-integrity-recovery-oracle.json",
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
    assert!(validate_transaction_integrity_recovery().is_empty());
}

#[test]
fn tiv_vocabulary_covers_36_codes() {
    let codes = [
        TIV::ConsumptionWithoutAppend.code(),
        TIV::AppendWithoutConsumptionIndex.code(),
        TIV::CandidateValidationFailed.code(),
        TIV::ModelStatePublicationRejected.code(),
        TIV::HeadCasConflict.code(),
        TIV::PermitReuseAcrossRecord.code(),
        TIV::PermitReuseAcrossTransaction.code(),
        TIV::AppendWorkingSetCorrupted.code(),
        TIV::CommitFactWithoutDomain.code(),
        TIV::CommitFactWithoutIndex.code(),
        TIV::DomainGenerationMismatch.code(),
        TIV::IndexPointsToMissingFact.code(),
        TIV::ProtectedWitnessDomainMissing.code(),
        TIV::CommitAggregatePublicationRejected.code(),
        TIV::CommitWorkingSetCorrupted.code(),
        TIV::CallerSuppliedCurrentRevision.code(),
        TIV::CurrentRevisionAdvanced.code(),
        TIV::ForeignAuthorityAtCommit.code(),
        TIV::AuthoritySourceReplaced.code(),
        TIV::StoreOwnerTakeover.code(),
        TIV::CurrentAuthorityResolutionMissing.code(),
        TIV::AckLostNotNotApplied.code(),
        TIV::RecoveryLineageBroken.code(),
        TIV::RecoverySnapshotStale.code(),
        TIV::RecoverySnapshotInconsistent.code(),
        TIV::VolatileLossClaimedDurable.code(),
        TIV::BlindRetryOfUnknownOutcome.code(),
        TIV::RecoveryEvidenceInsufficient.code(),
        TIV::DurableCapabilityUnsupported.code(),
        TIV::StoreCandidateCasConflict.code(),
        TIV::StoreOwnerFenceRejected.code(),
        TIV::InMemoryCommitMasqueradesDurable.code(),
        TIV::DuplicateStateMachineRejected.code(),
        TIV::DurableBackendApprovalOverclaim.code(),
        TIV::FrozenSurfaceModified.code(),
        TIV::ReleaseReadinessIncorrectlyOpened.code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 36);
    for index in 1..=36u8 {
        assert!(unique.contains(format!("TIV-{index:03}").as_str()));
    }
}

#[test]
fn independent_closure_oracle_passes() {
    let verdicts =
        runtime_transaction_integrity_recovery::run_transaction_integrity_oracle(&repo_root())
            .expect("corpus loads");
    assert_eq!(verdicts.len(), 136);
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
        if case["case_id"] == "C-01" {
            case["expected"]["expected_code"] = serde_json::json!("TIV-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_transaction_integrity_recovery::run_transaction_integrity_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] = serde_json::json!("rust-transaction-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error =
        runtime_transaction_integrity_recovery::run_transaction_integrity_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "TIV-036");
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
        runtime_transaction_integrity_recovery::run_transaction_integrity_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "TIV-036");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error =
        runtime_transaction_integrity_recovery::run_transaction_integrity_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "TIV-036");
}

#[test]
fn tampered_case_count_is_rejected() {
    let dir = unique_temp_dir("count");
    let mut corpus = load_corpus();
    corpus["case_count"] = serde_json::json!(135);
    write_corpus(&dir, &corpus);
    let error =
        runtime_transaction_integrity_recovery::run_transaction_integrity_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "TIV-036");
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
    let faults = af_audit_runtime::p30_matrix::p30_fault_matrix();
    let threats = af_audit_runtime::p30_matrix::p30_threat_matrix();
    assert_eq!(faults.len(), 32);
    assert_eq!(threats.len(), 20);
    let review = af_audit_runtime::durable_prototype::local_durable_prototype_admission_review();
    assert_eq!(review.items.len(), 14);
    assert!(!review.machine_contract_approved);
    let candidate = af_audit_runtime::durable_prototype::local_durable_test_environment_candidate();
    assert!(candidate.requires_admin_approval);
    assert!(!std::path::Path::new(candidate.candidate_directory).exists());
}

#[test]
fn all_eight_closure_projections_match_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-transaction-integrity-recovery");
    let pairs: [(&str, ProjectionProducer); 8] = [
        (
            "transaction-state-ownership",
            runtime_transaction_integrity_recovery::transaction_state_ownership_json,
        ),
        (
            "protected-append-atomicity",
            runtime_transaction_integrity_recovery::protected_append_atomicity_json,
        ),
        (
            "commit-fact-integrity",
            runtime_transaction_integrity_recovery::commit_fact_integrity_json,
        ),
        (
            "authority-revision-freshness",
            runtime_transaction_integrity_recovery::authority_revision_freshness_json,
        ),
        (
            "recovery-lineage",
            runtime_transaction_integrity_recovery::recovery_lineage_json,
        ),
        (
            "fault-injection",
            runtime_transaction_integrity_recovery::fault_injection_json,
        ),
        (
            "storage-contract",
            runtime_transaction_integrity_recovery::storage_contract_json,
        ),
        (
            "approval-readiness",
            runtime_transaction_integrity_recovery::approval_readiness_json,
        ),
    ];
    for (name, producer) in &pairs {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{name}.draft.json"))).unwrap(),
            producer()
        );
    }
}
