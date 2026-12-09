//! P21 mandatory security gate tests.
//!
//! Covers the MGV diagnostic family, the entry-surface inventory, legacy
//! closure, the independent 70-case oracle, tamper negatives and
//! byte-pinned projection exports.

use af_audit_runtime::admission::MandatoryGateError;
use af_spec::runtime_mandatory_security_gate::{
    self, EntryDisposition, entry_surface_inventory, validate_mandatory_security_gate,
};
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
    let dir = std::env::temp_dir().join(format!("af-spec-p21-{label}-{seq}"));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn corpus_path(root: &Path) -> PathBuf {
    root.join(
        "docs/implementation/drafts/runtime-mandatory-security-gate/mandatory-security-gate-oracle.json",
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
fn mandatory_gate_model_validates_clean() {
    assert!(validate_mandatory_security_gate().is_empty());
}

#[test]
fn entry_inventory_classifies_every_sensitive_entry() {
    let inventory = entry_surface_inventory();
    assert!(inventory.len() >= 16);
    // No release-reachable start-counter entry may bypass the gate.
    for row in &inventory {
        if row.release_reachable && row.state_transition.contains("counter") {
            assert!(
                row.mandatory_gate_enforced,
                "{} moves a counter without the gate",
                row.symbol
            );
        }
        assert_ne!(row.disposition, EntryDisposition::Unverified);
    }
    // The free-form legacy entries are gone from the release surface.
    let symbols: String = inventory
        .iter()
        .map(|row| row.symbol)
        .collect::<Vec<_>>()
        .join("|");
    assert!(!symbols.contains("request_start("));
    assert!(!symbols.contains("pre_action_durable("));
    // Exactly one permit-issuing boundary exists.
    assert_eq!(
        inventory
            .iter()
            .filter(|row| row.symbol == "MandatoryActionGate::admit")
            .count(),
        1
    );
}

#[test]
fn mgv_vocabulary_covers_twenty_one_codes() {
    let codes = [
        MandatoryGateError::LegacyStartBypass {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::UnauthorizedAdmission {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::PermitForged {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::PermitCrossAction {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::PermitDoubleConsumption {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::IncompletePreCommitBinding {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::PostCommitRebinding {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::CommitWitnessBindingMismatch {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::ConsumptionAdmissionInconsistency {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::AdmissionMachineInconsistency {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::StaleOwnerFence {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::UnknownAutoRetried {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::CommitAckLossMisclassified {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::UntrustedRecoveryState {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::LegacyCorrectionBypass {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::LegacyIncidentBypass {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::LegacyHoldBypass {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::TestCommitMasqueradesDurable {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::ModelAtomicityMasqueradesDurable {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::UnauthorizedMaturityClaim {
            detail: String::new(),
        }
        .code(),
        MandatoryGateError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), 21);
    for index in 1..=21 {
        assert!(unique.contains(format!("MGV-{index:03}").as_str()));
    }
}

#[test]
fn crash_model_covers_eighteen_faults_and_sixteen_threats() {
    assert_eq!(af_audit_runtime::atomicity::AtomicityFault::ALL.len(), 18);
    assert_eq!(af_audit_runtime::atomicity::threat_matrix().len(), 16);
    let fields = af_audit_runtime::atomicity::durable_field_candidates();
    assert_eq!(fields.len(), 15);
    assert_eq!(
        af_audit_runtime::atomicity::durable_atomicity_options().len(),
        3
    );
}

#[test]
fn independent_mandatory_gate_oracle_passes() {
    let verdicts =
        runtime_mandatory_security_gate::run_mandatory_security_gate_oracle(&repo_root())
            .expect("corpus loads");
    assert_eq!(verdicts.len(), 70);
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
        runtime_mandatory_security_gate::run_mandatory_security_gate_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn post_commit_rebinding_tamper_is_detected() {
    let dir = unique_temp_dir("rebind");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "PRE-05" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_mandatory_security_gate::run_mandatory_security_gate_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn durable_claim_tamper_is_detected() {
    let dir = unique_temp_dir("durable");
    let mut corpus = load_corpus();
    for case in corpus["cases"].as_array_mut().unwrap() {
        if case["case_id"] == "CRH-12" {
            case["expected"]["expected_code"] = serde_json::json!("");
        }
    }
    write_corpus(&dir, &corpus);
    let verdicts =
        runtime_mandatory_security_gate::run_mandatory_security_gate_oracle(&dir).unwrap();
    assert!(verdicts.iter().any(|verdict| !verdict.passed));
}

#[test]
fn tampered_provenance_is_rejected() {
    let dir = unique_temp_dir("provenance");
    let mut corpus = load_corpus();
    corpus["generator_implementation"] =
        serde_json::json!("rust-af-spec-mandatory-gate-oracle (forbidden)");
    write_corpus(&dir, &corpus);
    let error =
        runtime_mandatory_security_gate::run_mandatory_security_gate_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "MGV-020");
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
        runtime_mandatory_security_gate::run_mandatory_security_gate_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "MGV-020");
}

#[test]
fn missing_marker_is_rejected() {
    let dir = unique_temp_dir("markers");
    let mut corpus = load_corpus();
    corpus["status_markers"] = serde_json::json!(["EXPERIMENTAL_BYTES"]);
    write_corpus(&dir, &corpus);
    let error =
        runtime_mandatory_security_gate::run_mandatory_security_gate_oracle(&dir).unwrap_err();
    assert_eq!(error.code(), "MGV-020");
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

#[test]
fn all_eight_gate_projections_match_exports() {
    let dir = repo_root().join("docs/implementation/drafts/runtime-mandatory-security-gate");
    assert_eq!(
        std::fs::read_to_string(dir.join("entry-surfaces.draft.json")).unwrap(),
        runtime_mandatory_security_gate::entry_surfaces_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("legacy-migration.draft.json")).unwrap(),
        runtime_mandatory_security_gate::legacy_migration_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("precommit-binding.draft.json")).unwrap(),
        runtime_mandatory_security_gate::precommit_binding_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("admission-protocol.draft.json")).unwrap(),
        runtime_mandatory_security_gate::admission_protocol_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("crash-atomicity.draft.json")).unwrap(),
        runtime_mandatory_security_gate::crash_atomicity_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("durable-contract.draft.json")).unwrap(),
        runtime_mandatory_security_gate::durable_contract_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("cross-plane-enforcement.draft.json")).unwrap(),
        runtime_mandatory_security_gate::cross_plane_enforcement_json()
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("approval-readiness.draft.json")).unwrap(),
        runtime_mandatory_security_gate::approval_readiness_json()
    );
}
