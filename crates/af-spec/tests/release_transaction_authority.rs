//! P31 release transaction authority closure gate tests: LIV vocabulary,
//! the independent 144-case oracle, provenance/count/tamper negatives, the
//! honest legacy PARTIAL disclosure, governance preservation and projection
//! pinning.

use af_audit_runtime::liv::LinearizationIntegrityError as LIV;
use af_spec::runtime_release_transaction_authority::{
    self, validate_release_transaction_authority,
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
    let dir = std::env::temp_dir().join(format!("af-spec-p31-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-release-transaction-authority/\
         release-transaction-authority-oracle.json",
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
    assert!(validate_release_transaction_authority().is_empty());
}

#[test]
fn liv_vocabulary_covers_36_codes() {
    let codes = [
        LIV::SplitOwnerPublication.code(),
        LIV::AggregateCandidateValidationFailed.code(),
        LIV::AggregatePublicationRejected.code(),
        LIV::LegacyEntryOutsideAggregate.code(),
        LIV::AggregateStateCorrupted.code(),
        LIV::StreamLedgerOwnerMismatch.code(),
        LIV::CandidateSwapNotLinear.code(),
        LIV::SinglePublicationBoundaryViolation.code(),
        LIV::LegacyWitnessEntryForProtectedFact.code(),
        LIV::ProtectedFactDomainMissingAtWitness.code(),
        LIV::ProtectedIndexForeignFact.code(),
        LIV::WitnessBindingIncomplete.code(),
        LIV::WitnessTransactionMismatch.code(),
        LIV::TestOnlyWitnessMasqueradesProduction.code(),
        LIV::AdmissionWithoutGuardedWitness.code(),
        LIV::StaleRevisionAtFinalCommit.code(),
        LIV::RegistryAdvancedAfterPrepare.code(),
        LIV::ForeignAuthoritySourceAtCommit.code(),
        LIV::AuthoritySourceReplaced.code(),
        LIV::StoreOwnerTakeoverAtCommit.code(),
        LIV::FinalFreshnessFenceFailed.code(),
        LIV::CredentialReusedAcrossTransaction.code(),
        LIV::ConflictingIdempotencyMaterial.code(),
        LIV::RecoveryLineageBroken.code(),
        LIV::RecoveryIndexMissing.code(),
        LIV::FactIndexInconsistent.code(),
        LIV::AckLostMisclassifiedNotApplied.code(),
        LIV::VolatileLossClaimedDurable.code(),
        LIV::DurableCapabilityUnsupported.code(),
        LIV::StoreCasConflict.code(),
        LIV::StoreOwnerFenceRejected.code(),
        LIV::InMemoryCommitMasqueradesDurable.code(),
        LIV::DuplicateStateMachineRejected.code(),
        LIV::DurableBackendApprovalOverclaim.code(),
        LIV::FrozenSurfaceModified.code(),
        LIV::ReleaseReadinessIncorrectlyOpened.code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 36);
    for index in 1..=36u8 {
        assert!(unique.contains(format!("LIV-{index:03}").as_str()));
    }
}

#[test]
fn independent_closure_oracle_passes_144_with_labeled_verification_types() {
    let verdicts = runtime_release_transaction_authority::run_release_transaction_authority_oracle(
        &repo_root(),
    )
    .expect("corpus loads");
    assert_eq!(verdicts.len(), 144);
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
    assert!(
        runtime >= 10,
        "the central atomicity cases must be runtime-driven"
    );
    assert!(
        verdicts
            .iter()
            .all(|verdict| matches!(verdict.verification_type.as_str(), "RUNTIME" | "STRUCTURAL"))
    );
}

#[test]
fn tampered_expected_code_fails() {
    let dir = unique_temp_dir("tamper");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "C-01" {
            case["expected"]["expected_code"] = serde_json::json!("LIV-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_release_transaction_authority::run_release_transaction_authority_oracle(&dir)
            .unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-release-oracle (forbidden independent source)");
    write_corpus(&dir, &corpus);
    let error =
        runtime_release_transaction_authority::run_release_transaction_authority_oracle(&dir)
            .unwrap_err();
    assert_eq!(error.code(), "LIV-036");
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
        runtime_release_transaction_authority::run_release_transaction_authority_oracle(&dir)
            .unwrap_err();
    assert_eq!(error.code(), "LIV-036");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error =
        runtime_release_transaction_authority::run_release_transaction_authority_oracle(&dir)
            .unwrap_err();
    assert_eq!(error.code(), "LIV-036");
}

#[test]
fn tampered_case_count_is_rejected() {
    let dir = unique_temp_dir("count");
    let mut corpus = load_corpus();
    corpus["case_count"] = serde_json::json!(143);
    write_corpus(&dir, &corpus);
    let error =
        runtime_release_transaction_authority::run_release_transaction_authority_oracle(&dir)
            .unwrap_err();
    assert_eq!(error.code(), "LIV-036");
}

#[test]
fn single_publication_discloses_the_legacy_partial_boundary() {
    // The decisive honesty check: the gate must not claim full single
    // publication for the two-reference compatibility entry. Flipping this
    // to a full-closure claim is a reportable residual blocker, not a pass.
    let projection: serde_json::Value =
        serde_json::from_str(&runtime_release_transaction_authority::single_publication_json())
            .unwrap();
    assert_eq!(
        projection["single_publication_fully_closed_across_all_entries"],
        serde_json::json!(false)
    );
    assert_eq!(
        projection["aggregate_path"]["status"],
        serde_json::json!("SINGLE_SWAP_MODEL_VERIFIED")
    );
    assert_eq!(
        projection["legacy_two_ref_path"]["status"],
        serde_json::json!("RESTRICTED_SUCCESS_PARTIAL")
    );
    assert_eq!(
        projection["legacy_two_ref_path"]["panic_unwind_atomicity"],
        serde_json::json!("UNVERIFIED")
    );
    assert_eq!(
        projection["legacy_two_ref_path"]["full_single_publication_claimed"],
        serde_json::json!(false)
    );
}

#[test]
fn all_eight_closure_projections_match_exports() {
    let producers: [(&str, ProjectionProducer); 8] = [
        (
            "release-entry-surfaces",
            runtime_release_transaction_authority::release_entry_surfaces_json,
        ),
        (
            "single-publication",
            runtime_release_transaction_authority::single_publication_json,
        ),
        (
            "witness-authority",
            runtime_release_transaction_authority::witness_authority_json,
        ),
        (
            "commit-freshness",
            runtime_release_transaction_authority::commit_freshness_json,
        ),
        (
            "transaction-identity",
            runtime_release_transaction_authority::transaction_identity_json,
        ),
        (
            "recovery-lineage",
            runtime_release_transaction_authority::recovery_lineage_json,
        ),
        (
            "durable-admission",
            runtime_release_transaction_authority::durable_admission_json,
        ),
        (
            "approval-readiness",
            runtime_release_transaction_authority::approval_readiness_json,
        ),
    ];
    let dir = repo_root().join("docs/implementation/drafts/runtime-release-transaction-authority");
    for (name, producer) in &producers {
        let path = dir.join(format!("{name}.draft.json"));
        let on_disk = std::fs::read_to_string(path).expect("projection draft exists");
        assert_eq!(on_disk, producer(), "{name} projection drifted");
    }
}

#[test]
fn governance_and_frozen_surfaces_are_preserved() {
    let approval: serde_json::Value =
        serde_json::from_str(&runtime_release_transaction_authority::approval_readiness_json())
            .unwrap();
    assert_eq!(
        approval["release_readiness"],
        serde_json::json!("RELEASE_BLOCKED")
    );
    assert_eq!(approval["ratified_decisions"], serde_json::json!(0));
    assert_eq!(approval["field_closed"], serde_json::json!(0));
    assert_eq!(approval["machine_registered"], serde_json::json!(0));
    assert_eq!(approval["conformance_frozen"], serde_json::json!(0));
    assert_eq!(crate_opcodes_journal_events(), 22);
}

fn crate_opcodes_journal_events() -> usize {
    af_spec::opcodes::JOURNAL_EVENT_FAMILY.len()
}
