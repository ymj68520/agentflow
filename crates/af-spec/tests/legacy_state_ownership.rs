//! P32 legacy state ownership closure gate tests: LSV vocabulary, the
//! independent 152-case oracle, provenance/count/marker tamper rejection, the
//! machine-pinned dual-owner closure and projection byte matching.

use af_audit_runtime::lsv::LegacyStateViolation as LSV;
use af_spec::runtime_legacy_state_ownership::{self, validate_legacy_state_ownership};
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
    let dir = std::env::temp_dir().join(format!("af-spec-p32-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-legacy-state-ownership-closure/\
         legacy-state-ownership-oracle.json",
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
    assert!(validate_legacy_state_ownership().is_empty());
}

#[test]
fn lsv_vocabulary_covers_40_codes() {
    let codes = [
        LSV::LegacyDualOwnerProtectedWriteRejected.code(),
        LSV::AggregateSplitRepublishRejected.code(),
        LSV::LegacyCorrectionOffAggregateRejected.code(),
        LSV::LegacyPreActionOffAggregateRejected.code(),
        LSV::ForgedMigrationResult.code(),
        LSV::ProtectedEntryWithoutOwner.code(),
        LSV::SequentialTwoOwnerSubstitution.code(),
        LSV::NonAggregateProtectedAppend.code(),
        LSV::ExternalPermitIndexMutation.code(),
        LSV::AggregateRebuiltFromParts.code(),
        LSV::PostMigrationLegacyProtectedUse.code(),
        LSV::SinglePublicationBoundaryViolation.code(),
        LSV::ProtectedFactUnknownClassification.code(),
        LSV::UnknownFactWitnessRejected.code(),
        LSV::GeneralFactWithProtectedMetadata.code(),
        LSV::ProtectedFactMasqueradesGeneral.code(),
        LSV::MissingProtectionClass.code(),
        LSV::FactCategoryContradiction.code(),
        LSV::ProtectionClassSplitCommit.code(),
        LSV::TripleMetadataLossFailClosed.code(),
        LSV::PrePublicationUnwindModelOnly.code(),
        LSV::PanicConfusedWithProcessAbort.code(),
        LSV::ProcessAbortAtomicityUnverified.code(),
        LSV::RealCrashDurabilityUnverified.code(),
        LSV::PostPublicationDropPanicRisk.code(),
        LSV::UncontrolledUnwindFault.code(),
        LSV::FilesystemRecoveryUnverified.code(),
        LSV::AckLostMisclassified.code(),
        LSV::UnknownProviderAutoRetry.code(),
        LSV::RecoveryIndexMissing.code(),
        LSV::VolatileLossAsDurable.code(),
        LSV::RedeliveryCreatedSecondFact.code(),
        LSV::LineagePlaneSilentlyRebuilt.code(),
        LSV::HistoricalArtifactMutationRejected.code(),
        LSV::SymbolTreatedAsFrozenContract.code(),
        LSV::RuntimeCaseRelabelRejected.code(),
        LSV::ApiFrozenWithoutNormativeSource.code(),
        LSV::InMemoryPromotedToDurableApproval.code(),
        LSV::DurableBackendApprovedWithoutAuthorization.code(),
        LSV::ReleaseReadinessIncorrectlyOpened.code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 40);
    for index in 1..=40u8 {
        assert!(unique.contains(format!("LSV-{index:03}").as_str()));
    }
}

#[test]
fn independent_oracle_passes_152_with_labeled_types() {
    let verdicts = runtime_legacy_state_ownership::run_legacy_state_ownership_oracle(&repo_root())
        .expect("corpus loads");
    assert_eq!(verdicts.len(), 152);
    assert!(
        verdicts.iter().all(|v| v.passed),
        "{:#?}",
        verdicts.iter().filter(|v| !v.passed).collect::<Vec<_>>()
    );
    let runtime = verdicts
        .iter()
        .filter(|v| v.verification_type == "RUNTIME")
        .count();
    assert!(runtime >= 20);
    assert!(
        verdicts
            .iter()
            .all(|v| matches!(v.verification_type.as_str(), "RUNTIME" | "STRUCTURAL"))
    );
}

#[test]
fn tampered_expected_code_fails() {
    let dir = unique_temp_dir("tamper");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "A-01" {
            case["expected"]["expected_code"] = serde_json::json!("LSV-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts = runtime_legacy_state_ownership::run_legacy_state_ownership_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|v| !v.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-legacy-oracle (forbidden independent source)");
    write_corpus(&dir, &corpus);
    let error =
        runtime_legacy_state_ownership::run_legacy_state_ownership_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "LSV-040");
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
        runtime_legacy_state_ownership::run_legacy_state_ownership_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "LSV-040");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error =
        runtime_legacy_state_ownership::run_legacy_state_ownership_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "LSV-040");
}

#[test]
fn tampered_case_count_is_rejected() {
    let dir = unique_temp_dir("count");
    let mut corpus = load_corpus();
    corpus["case_count"] = serde_json::json!(151);
    write_corpus(&dir, &corpus);
    let error =
        runtime_legacy_state_ownership::run_legacy_state_ownership_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "LSV-040");
}

#[test]
fn dual_owner_success_is_pinned_to_zero_and_fully_closed() {
    let projection: serde_json::Value =
        serde_json::from_str(&runtime_legacy_state_ownership::single_publication_json()).unwrap();
    assert_eq!(
        projection["legacy_dual_owner_success_entries"],
        serde_json::json!(0)
    );
    assert_eq!(
        projection["single_publication_fully_closed_across_all_entries"],
        serde_json::json!(true)
    );
    let migration: serde_json::Value =
        serde_json::from_str(&runtime_legacy_state_ownership::legacy_entry_migration_json())
            .unwrap();
    assert_eq!(
        migration["legacy_dual_owner_success_entries"],
        serde_json::json!(0)
    );
    assert_eq!(
        migration["historical_contract_conflicts"],
        serde_json::json!(0)
    );
    let classification: serde_json::Value =
        serde_json::from_str(&runtime_legacy_state_ownership::protected_fact_classification_json())
            .unwrap();
    assert_eq!(
        classification["protected_fact_unknown_fallback"],
        serde_json::json!("REJECT")
    );
}

#[test]
fn all_eight_projections_match_exports() {
    let producers: [(&str, ProjectionProducer); 8] = [
        (
            "legacy-entry-migration",
            runtime_legacy_state_ownership::legacy_entry_migration_json,
        ),
        (
            "protected-state-ownership",
            runtime_legacy_state_ownership::protected_state_ownership_json,
        ),
        (
            "single-publication",
            runtime_legacy_state_ownership::single_publication_json,
        ),
        (
            "protected-fact-classification",
            runtime_legacy_state_ownership::protected_fact_classification_json,
        ),
        (
            "witness-fail-closed",
            runtime_legacy_state_ownership::witness_fail_closed_json,
        ),
        (
            "unwind-recovery",
            runtime_legacy_state_ownership::unwind_recovery_json,
        ),
        (
            "durable-prototype-admission",
            runtime_legacy_state_ownership::durable_prototype_admission_json,
        ),
        (
            "approval-readiness",
            runtime_legacy_state_ownership::approval_readiness_json,
        ),
    ];
    let dir = repo_root().join("docs/implementation/drafts/runtime-legacy-state-ownership-closure");
    for (name, producer) in &producers {
        let path = dir.join(format!("{name}.draft.json"));
        let on_disk = std::fs::read_to_string(path).expect("projection draft exists");
        assert_eq!(on_disk, producer(), "{name} projection drifted");
    }
}

#[test]
fn governance_and_frozen_surfaces_preserved() {
    let approval: serde_json::Value =
        serde_json::from_str(&runtime_legacy_state_ownership::approval_readiness_json()).unwrap();
    assert_eq!(
        approval["release_readiness"],
        serde_json::json!("RELEASE_BLOCKED")
    );
    assert_eq!(approval["ratified_decisions"], serde_json::json!(0));
    assert_eq!(approval["field_closed"], serde_json::json!(0));
    assert_eq!(approval["machine_registered"], serde_json::json!(0));
    assert_eq!(approval["conformance_frozen"], serde_json::json!(0));
    assert_eq!(af_spec::opcodes::JOURNAL_EVENT_FAMILY.len(), 22);
}
