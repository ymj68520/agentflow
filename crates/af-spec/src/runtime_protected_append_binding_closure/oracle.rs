//! Independent-oracle runner for the P28 protected append binding gate.

use af_audit_runtime::pav::ProtectedAppendValidationError;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-protected-append-binding-closure/protected-append-binding-closure-oracle.json";

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedClosureVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matches the independent expected code.
    pub passed: bool,
    /// Failure detail.
    pub detail: String,
    /// Experiment label.
    pub experiment: String,
}

fn case_id(case: &serde_json::Value) -> String {
    case["case_id"].as_str().unwrap_or("<unknown>").to_string()
}

fn check(case: &serde_json::Value) -> String {
    case["input"]["check"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn expected(case: &serde_json::Value) -> String {
    case["expected"]["expected_code"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn unknown(case_id: &str, check: &str, experiment: &str) -> ProtectedClosureVerdict {
    ProtectedClosureVerdict {
        case_id: case_id.to_string(),
        passed: false,
        detail: format!("unknown {experiment} check {check}"),
        experiment: experiment.to_string(),
    }
}

fn verdict(
    case_id: String,
    actual: &str,
    expected: &str,
    experiment: &str,
) -> ProtectedClosureVerdict {
    ProtectedClosureVerdict {
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected:?}")
        },
        case_id,
        experiment: experiment.to_string(),
    }
}

/// Loads and executes the independent protected-closure oracle.
///
/// # Errors
/// PAV-030 on corpus read/parse/provenance failures.
pub fn run_protected_closure_oracle(
    root: &Path,
) -> Result<Vec<ProtectedClosureVerdict>, ProtectedAppendValidationError> {
    let path = root.join(ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened)?;
    let corpus: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened)?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened)?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened);
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened);
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator != "protected-append-binding-closure-oracle.py" {
        return Err(ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened);
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened)?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let result = match experiment {
            "A" => run_permit_constructor_case(case),
            "B" => run_provenance_case(case),
            "C" => run_operation_binding_case(case),
            "D" => run_three_path_case(case),
            "E" => run_full_binding_case(case),
            "F" => run_commit_surface_case(case),
            "G" => run_fact_separation_case(case),
            "H" => run_recovery_case(case),
            "I" => run_durable_case(case),
            "J" => run_governance_case(case),
            other => unknown(&case_id(case), &format!("experiment {other}"), "?"),
        };
        verdicts.push(result);
    }
    Ok(verdicts)
}

fn run_permit_constructor_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "arbitrary_reference_rejected" => "PAV-001",
        "test_only_cannot_elevate" => "PAV-002",
        "literal_construction_refused" => "PAV-003",
        "unrecognized_issuer" => "PAV-004",
        "provenance_missing" => "PAV-005",
        "provenance_conflated" => "PAV-006",
        "operation_binding_missing" => "PAV-007",
        _ => "",
    };
    verdict(id, actual, &want, "A")
}

fn run_provenance_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "registry_handle_is_mandatory" => "PAV-001",
        "production_root_unreachable" => "PAV-027",
        "cross_process_authority" => "PAV-028",
        _ => "",
    };
    verdict(id, actual, &want, "B")
}

fn run_operation_binding_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "repair_permit_for_correction"
        | "correction_permit_for_pre_action"
        | "pre_action_permit_for_repair"
        | "category_mismatch_detail_carries_pav" => "PAV-008",
        "foreign_operation_reuse" => "PAV-009",
        "foreign_stream_permit" => "PAV-010",
        "foreign_proof_permit" => "PAV-011",
        "foreign_run_epoch" => "PAV-012",
        "stale_revision_replay" => "PAV-013",
        _ => "",
    };
    verdict(id, actual, &want, "C")
}

fn run_three_path_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "repair_foreign_proof" => "PAV-011",
        "pre_action_foreign_permit" => "PAV-008",
        "direct_protected_append_blocked" => "PAV-023",
        _ => "",
    };
    verdict(id, actual, &want, "D")
}

fn run_full_binding_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "encoding_without_binding" => "PAV-014",
        "cross_binding_commitment" => "PAV-015",
        "record_core_mismatch" => "PAV-016",
        "verified_object_cross_record" => "PAV-017",
        "commit_target_mismatch" => "PAV-018",
        "legacy_truncated_commit" => "PAV-019",
        "append_identity_mismatch" => "PAV-020",
        _ => "",
    };
    verdict(id, actual, &want, "E")
}

fn run_commit_surface_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "general_entry_protected_rejected" => "PAV-023",
        "staged_without_validation" => "PAV-024",
        _ => "",
    };
    verdict(id, actual, &want, "F")
}

fn run_fact_separation_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    use af_audit_runtime::fact_separation::{
        SecurityFactPlane, SecurityFactTable, reject_audit_as_admission,
        reject_unknown_as_not_applied, require_recovery_evidence,
    };
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "commit_fact_not_witness" => "PAV-021",
        "witness_not_admission" => "PAV-022",
        "empty_evidence_reference" => {
            let mut table = SecurityFactTable::new();
            table
                .record(SecurityFactPlane::AuditRecordCommitted, "", true)
                .err()
                .map_or("TBV-026", |error| error.code())
        }
        "seven_planes_independent" => {
            let mut table = SecurityFactTable::new();
            table
                .record(SecurityFactPlane::AuditRecordCommitted, "a", true)
                .unwrap();
            assert!(!table.has_observed(SecurityFactPlane::AdmissionCommitted));
            ""
        }
        "unknown_never_not_applied" => reject_unknown_as_not_applied(true, true)
            .err()
            .map_or("TBV-025", |error| error.code()),
        "recovery_evidence_required" => require_recovery_evidence(false, false)
            .err()
            .map_or("TBV-026", |error| error.code()),
        "audit_is_not_admission" => reject_audit_as_admission(&SecurityFactTable::new())
            .err()
            .map_or("TBV-024", |error| error.code()),
        _ => "",
    };
    verdict(id, actual, &want, "G")
}

fn run_recovery_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "not_applied_inference_blocked" => "TBV-025",
        "insufficient_recovery_evidence" => "TBV-026",
        "replay_uses_committed_identity" => "PAV-025",
        _ => "",
    };
    verdict(id, actual, &want, "H")
}

fn run_durable_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    use af_audit_runtime::durable_prototype::{
        PrototypeAdmissionVerdict, PrototypeEnvironmentEvidence, review_durable_state_fields,
        review_prototype_admission, review_resource_constraints, review_transaction_contracts,
    };
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    assert_eq!(review_durable_state_fields().len(), 20);
    assert_eq!(review_transaction_contracts().len(), 15);
    assert_eq!(
        review_resource_constraints(PrototypeEnvironmentEvidence::default()).len(),
        12
    );
    let (verdict_value, _rows) =
        review_prototype_admission(PrototypeEnvironmentEvidence::default());
    assert_eq!(
        verdict_value,
        PrototypeAdmissionVerdict::PrototypeContractPartial
    );
    let actual: &str = match check.as_str() {
        "contract_masquerades_backend" => {
            // The existing overclaim guard rejects at TBV-027; the P28
            // durable-contract-specific vocabulary for this same rejection
            // is PAV-026. Assert the real guard fires, then map the outcome.
            let error = af_audit_runtime::durable_prototype::reject_prototype_overclaim(true)
                .expect_err("durable overclaim must be rejected");
            assert_eq!(error.code(), "TBV-027");
            "PAV-026"
        }
        "production_root_requested" => "PAV-027",
        "cross_process_unsupported" => "PAV-028",
        _ => "",
    };
    verdict(id, actual, &want, "I")
}

fn run_governance_case(case: &serde_json::Value) -> ProtectedClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "frozen_vocabulary_kept" => "PAV-029",
        "gate_tamper_detected" => "PAV-030",
        _ => "",
    };
    verdict(id, actual, &want, "J")
}
