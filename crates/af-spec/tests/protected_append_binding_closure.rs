//! P28 protected append binding closure gate tests: PAV vocabulary,
//! the independent 120-case oracle, tamper negatives and projection
//! pinning.

use af_audit_runtime::pav::ProtectedAppendValidationError;
use af_spec::runtime_protected_append_binding_closure::{self, validate_protected_append_closure};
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
    let dir = std::env::temp_dir().join(format!("af-spec-p28-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-protected-append-binding-closure/\
         protected-append-binding-closure-oracle.json",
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
    assert!(validate_protected_append_closure().is_empty());
}

#[test]
fn pav_vocabulary_covers_30_codes() {
    let codes = [
        ProtectedAppendValidationError::ArbitraryReferencePermitRejected.code(),
        ProtectedAppendValidationError::TestOnlyPermitCannotElevate.code(),
        ProtectedAppendValidationError::PermitLiteralConstructionRefused.code(),
        ProtectedAppendValidationError::UnrecognizedPermitIssuer.code(),
        ProtectedAppendValidationError::PermitProvenanceMissing.code(),
        ProtectedAppendValidationError::PermitProvenanceConflated.code(),
        ProtectedAppendValidationError::PermitOperationBindingMissing.code(),
        ProtectedAppendValidationError::PermitCategoryMismatch.code(),
        ProtectedAppendValidationError::ForeignOperationPermit.code(),
        ProtectedAppendValidationError::ForeignStreamPermit.code(),
        ProtectedAppendValidationError::ForeignProofPermit.code(),
        ProtectedAppendValidationError::ForeignRunEpochPermit.code(),
        ProtectedAppendValidationError::StaleRevisionPermitReplay.code(),
        ProtectedAppendValidationError::EncodingWithoutBinding.code(),
        ProtectedAppendValidationError::CommitmentBindingMismatch.code(),
        ProtectedAppendValidationError::RecordCoreMismatch.code(),
        ProtectedAppendValidationError::VerifiedObjectCrossRecordReuse.code(),
        ProtectedAppendValidationError::CommitTargetMismatch.code(),
        ProtectedAppendValidationError::LegacyCommitmentAtProtectedCommit.code(),
        ProtectedAppendValidationError::AppendIdentityBindingMismatch.code(),
        ProtectedAppendValidationError::CommitFactMasqueradesWitness.code(),
        ProtectedAppendValidationError::WitnessMasqueradesAdmission.code(),
        ProtectedAppendValidationError::GeneralEntryProtectedCommitRejected.code(),
        ProtectedAppendValidationError::StagedRecordWithoutFullValidation.code(),
        ProtectedAppendValidationError::ReplayWithoutCommittedIdentity.code(),
        ProtectedAppendValidationError::DurableContractMasqueradesBackend.code(),
        ProtectedAppendValidationError::ProductionAuthorityRootRequested.code(),
        ProtectedAppendValidationError::CrossProcessAuthorityUnsupported.code(),
        ProtectedAppendValidationError::FrozenGovernanceTamper.code(),
        ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened.code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 30);
    for index in 1..=30u8 {
        assert!(unique.contains(format!("PAV-{index:03}").as_str()));
    }
}

#[test]
fn independent_closure_oracle_passes() {
    let verdicts =
        runtime_protected_append_binding_closure::run_protected_closure_oracle(&repo_root())
            .expect("corpus loads");
    assert_eq!(verdicts.len(), 120);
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
        if case["case_id"] == "E-02" {
            case["expected"]["expected_code"] = serde_json::json!("PAV-999");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_protected_append_binding_closure::run_protected_closure_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-af-spec-closure-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error =
        runtime_protected_append_binding_closure::run_protected_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "PAV-030");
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
        runtime_protected_append_binding_closure::run_protected_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "PAV-030");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error =
        runtime_protected_append_binding_closure::run_protected_closure_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "PAV-030");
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
    let faults = af_audit_runtime::p28_matrix::p28_fault_matrix();
    let threats = af_audit_runtime::p28_matrix::p28_threat_matrix();
    assert_eq!(faults.len(), 28);
    assert_eq!(threats.len(), 20);
}

#[test]
fn all_eight_closure_projections_match_exports() {
    let dir =
        repo_root().join("docs/implementation/drafts/runtime-protected-append-binding-closure");
    let pairs: [(&str, ProjectionProducer); 8] = [
        (
            "protected-permit-provenance",
            runtime_protected_append_binding_closure::protected_permit_provenance_json,
        ),
        (
            "protected-entry-surfaces",
            runtime_protected_append_binding_closure::protected_entry_surfaces_json,
        ),
        (
            "operation-binding",
            runtime_protected_append_binding_closure::operation_binding_json,
        ),
        (
            "full-binding-commit",
            runtime_protected_append_binding_closure::full_binding_commit_json,
        ),
        (
            "commit-witness-admission",
            runtime_protected_append_binding_closure::commit_witness_admission_json,
        ),
        (
            "recovery-facts",
            runtime_protected_append_binding_closure::recovery_facts_json,
        ),
        (
            "durable-readiness",
            runtime_protected_append_binding_closure::durable_readiness_json,
        ),
        (
            "approval-readiness",
            runtime_protected_append_binding_closure::approval_readiness_json,
        ),
    ];
    for (name, producer) in &pairs {
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{name}.draft.json"))).unwrap(),
            producer()
        );
    }
}
