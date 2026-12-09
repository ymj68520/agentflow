//! P29 capability domain and consumption closure gate tests: PCV
//! vocabulary, the independent 128-case oracle, tamper negatives and
//! projection pinning.

use af_audit_runtime::pcv::PermitConsumptionError;
use af_spec::runtime_capability_domain_consumption::{
    self, validate_capability_domain_consumption,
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
    let dir = std::env::temp_dir().join(format!("af-spec-p29-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-capability-domain-consumption/\
         capability-domain-consumption-oracle.json",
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
    assert!(validate_capability_domain_consumption().is_empty());
}

#[test]
fn pcv_vocabulary_covers_32_codes() {
    let codes = [
        PermitConsumptionError::TestCapabilityElevation.code(),
        PermitConsumptionError::TestPermitOutsideTestOwner.code(),
        PermitConsumptionError::TestRegistryResolutionRequired.code(),
        PermitConsumptionError::CapabilityDomainSelfDeclaration.code(),
        PermitConsumptionError::TestFactMasqueradesAuthority.code(),
        PermitConsumptionError::ProductionDomainUnreachable.code(),
        PermitConsumptionError::ForeignRegistryHandle.code(),
        PermitConsumptionError::StaleAuthorityHandle.code(),
        PermitConsumptionError::PermitProvenanceUnknown.code(),
        PermitConsumptionError::AuthorityReferenceMismatch.code(),
        PermitConsumptionError::IssuerStateOwnerMismatch.code(),
        PermitConsumptionError::HandleRegistryBindingMissing.code(),
        PermitConsumptionError::OperationIdentityMismatch.code(),
        PermitConsumptionError::OperationCategoryMismatch.code(),
        PermitConsumptionError::ForeignProofIdentity.code(),
        PermitConsumptionError::RecordMaterialMismatch.code(),
        PermitConsumptionError::StaleAuthorityRevision.code(),
        PermitConsumptionError::RunEpochMismatch.code(),
        PermitConsumptionError::AppendIdentityMismatch.code(),
        PermitConsumptionError::ForeignStreamOrHead.code(),
        PermitConsumptionError::CommitTargetReusedAcrossTransaction.code(),
        PermitConsumptionError::CommitTargetRevisionMoved.code(),
        PermitConsumptionError::CommitTargetMaterialChanged.code(),
        PermitConsumptionError::DuplicateCommitFactConflict.code(),
        PermitConsumptionError::CommitTargetHeadAdvanced.code(),
        PermitConsumptionError::PermitReplayWithoutLedger.code(),
        PermitConsumptionError::UnknownRecoveryVerdictRequired.code(),
        PermitConsumptionError::VolatileStateLost.code(),
        PermitConsumptionError::AckLostQueryOnly.code(),
        PermitConsumptionError::DurablePreflightNotAuthorization.code(),
        PermitConsumptionError::FrozenGovernanceTamper.code(),
        PermitConsumptionError::ReleaseGateIncorrectlyOpened.code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 32);
    for index in 1..=32u8 {
        assert!(unique.contains(format!("PCV-{index:03}").as_str()));
    }
}

#[test]
fn independent_closure_oracle_passes() {
    let verdicts =
        runtime_capability_domain_consumption::run_capability_closure_oracle(&repo_root())
            .expect("corpus loads");
    assert_eq!(verdicts.len(), 128);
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
            case["expected"]["expected_code"] = serde_json::json!("PCV-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_capability_domain_consumption::run_capability_closure_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-capability-closure-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error =
        runtime_capability_domain_consumption::run_capability_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "PCV-032");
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
        runtime_capability_domain_consumption::run_capability_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "PCV-032");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error =
        runtime_capability_domain_consumption::run_capability_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "PCV-032");
}

#[test]
fn test_only_elevation_to_production_is_blocked() {
    assert_eq!(
        af_audit_runtime::capability::reject_test_capability_elevation(true)
            .unwrap_err()
            .code(),
        "PCV-001"
    );
    assert_eq!(
        af_audit_runtime::capability::claim_production_domain()
            .unwrap_err()
            .code(),
        "PCV-006"
    );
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
    let faults = af_audit_runtime::p29_matrix::p29_fault_matrix();
    let threats = af_audit_runtime::p29_matrix::p29_threat_matrix();
    assert_eq!(faults.len(), 28);
    assert_eq!(threats.len(), 20);
    let review = af_audit_runtime::durable_prototype::local_durable_prototype_admission_review();
    assert_eq!(review.items.len(), 14);
    assert!(!review.machine_contract_approved);
}

#[test]
fn all_eight_closure_projections_match_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-capability-domain-consumption");
    let pairs: [(&str, ProjectionProducer); 8] = [
        (
            "capability-domain",
            runtime_capability_domain_consumption::capability_domain_json,
        ),
        (
            "permit-provenance",
            runtime_capability_domain_consumption::permit_provenance_json,
        ),
        (
            "operation-consumption",
            runtime_capability_domain_consumption::operation_consumption_json,
        ),
        (
            "protected-entry-surfaces",
            runtime_capability_domain_consumption::protected_entry_surfaces_json,
        ),
        (
            "commit-target-freshness",
            runtime_capability_domain_consumption::commit_target_freshness_json,
        ),
        (
            "permit-recovery",
            runtime_capability_domain_consumption::permit_recovery_json,
        ),
        (
            "durable-preflight",
            runtime_capability_domain_consumption::durable_preflight_json,
        ),
        (
            "approval-readiness",
            runtime_capability_domain_consumption::approval_readiness_json,
        ),
    ];
    for (name, producer) in &pairs {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{name}.draft.json"))).unwrap(),
            producer()
        );
    }
}
