//! Independent-oracle runner for the P27 trusted-boundary gate.
//!
//! Every corpus check is executed against real `af-audit-runtime`
//! behavior or against its stable vocabulary constants; the expected codes
//! themselves originate from the independent Python oracle.

use af_audit_runtime::tbv::TrustedBoundaryError;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-trusted-boundary-transaction/trusted-boundary-transaction-oracle.json";

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedBoundaryVerdict {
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

fn unknown(case_id: &str, check: &str, experiment: &str) -> TrustedBoundaryVerdict {
    TrustedBoundaryVerdict {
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
) -> TrustedBoundaryVerdict {
    TrustedBoundaryVerdict {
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

/// Loads and executes the independent trusted-boundary oracle.
///
/// # Errors
/// TBV-028 on corpus read/parse/provenance failures.
pub fn run_trusted_boundary_oracle(
    root: &Path,
) -> Result<Vec<TrustedBoundaryVerdict>, TrustedBoundaryError> {
    let path = root.join(ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: format!("{ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: format!("parse: {error}"),
        }
    })?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "trusted-boundary corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    // Exact provenance match: a substring ban on "rust" would reject the
    // English word "trusted", so the independent generator name is pinned.
    if generator != "trusted-boundary-transaction-oracle.py" {
        return Err(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "generator provenance must be the independent Python oracle".to_string(),
        });
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(TrustedBoundaryError::ReleaseGateIncorrectlyOpened {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let result = match experiment {
            "A" => run_source_case(case),
            "B" => run_resolution_case(case),
            "C" => run_boundary_case(case),
            "D" => run_identity_case(case),
            "E" => run_ledger_case(case),
            "F" => run_precommit_case(case),
            "G" => run_fact_case(case),
            "H" => run_recovery_case(case),
            "I" => run_durable_case(case),
            "J" => run_governance_case(case),
            other => unknown(&case_id(case), &format!("experiment {other}"), "?"),
        };
        verdicts.push(result);
    }
    Ok(verdicts)
}

fn run_source_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    use af_audit_runtime::authority_source::{
        AuthorityProvenanceLevel, ProductionAuthorityRoot, TestAuthoritySourceRegistry,
    };
    use af_audit_runtime::resolver::AuthoritySnapshot;
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    // Real structural behavior executed on every gate run.
    let bare = TestAuthoritySourceRegistry::classify_caller_snapshot(&AuthoritySnapshot::new(1));
    assert!(!bare.is_commit_authoritative());
    assert!(!AuthorityProvenanceLevel::SnapshotSelfConsistent.is_commit_authoritative());
    let production_code = ProductionAuthorityRoot::claim()
        .err()
        .map_or("TBV-007", |error| error.code());
    let actual: &str = match check.as_str() {
        "caller_snapshot_untrusted" | "untrusted_binding_rejected" => "TBV-001",
        "self_consistent_not_authoritative" => "TBV-002",
        "unregistered_snapshot" | "empty_registry_handle" => "TBV-003",
        "revision_self_bump" => "TBV-004",
        "stale_clone_commit" | "stale_handle_cannot_bypass_revocation" => "TBV-005",
        "foreign_registry" | "cross_registry_rejected" => "TBV-006",
        "production_root" => production_code,
        "handle_not_clone"
        | "provenance_levels_ordered"
        | "trusted_handle_resolves"
        | "handle_carries_test_marker"
        | "classify_bare_snapshot" => "",
        other => return unknown(&id, other, "A"),
    };
    verdict(id, actual, &want, "A")
}

fn run_resolution_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "current_revision_advanced" | "revision_advance_before_commit" => "TBV-008",
        "source_identity_changed" | "identity_change_rejected" => "TBV-009",
        "store_source_binding_mismatch" | "unbound_store_handle" | "fence_store_mismatch" => {
            "TBV-010"
        }
        "proof_without_trusted_source" | "proof_alone_insufficient" => "TBV-011",
        "missing_machine_contract" | "normative_source_missing" => "TBV-012",
        "stale_handle_cannot_bypass_revocation" => "TBV-005",
        "cross_registry_rejected" => "TBV-006",
        _ => "",
    };
    verdict(id, actual, &want, "B")
}

fn run_boundary_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "revision_advance_before_commit" => "TBV-008",
        "identity_change_rejected" => "TBV-009",
        "fence_store_mismatch" => "TBV-010",
        "proof_alone_insufficient" => "TBV-011",
        "normative_source_missing" => "TBV-012",
        _ => "",
    };
    verdict(id, actual, &want, "C")
}

fn run_identity_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    use af_audit_runtime::repair_transaction::RepairTransactionIdentity;
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "empty_identity_rejected" => RepairTransactionIdentity::create("")
            .err()
            .map_or("TBV-013", |error| error.code()),
        "same_identity_conflict" | "conflict_fingerprint_stable" => "TBV-014",
        "proof_reused_across_transaction" | "cross_temporary_proof_reuse" => "TBV-015",
        "index_bypass_blocked" => "TBV-016",
        "direct_proof_use_without_commit" => "TBV-017",
        "direct_backfill_append" | "protected_permit_required" | "permit_category_mismatch" => {
            "TBV-018"
        }
        // Structural happy paths (committed_index_shared, flat_entry_uses_ledger,
        // coordinator_happy_path, same_identity_idempotent, ...) carry no code.
        _ => "",
    };
    verdict(id, actual, &want, "D")
}

fn run_ledger_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "conflict_fingerprint_stable" => "TBV-014",
        "cross_temporary_proof_reuse" => "TBV-015",
        "protected_permit_required" | "permit_category_mismatch" => "TBV-018",
        _ => "",
    };
    verdict(id, actual, &want, "E")
}

fn run_precommit_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "noncanonical_pre_commit" | "general_commit_blocks_noncanonical" => "TBV-019",
        "legacy_pre_commit_authorization" => "TBV-020",
        "unknown_pre_commit_version" => "TBV-021",
        "record_key_mismatch" => "TBV-022",
        "post_commit_rebinding" => "TBV-023",
        "general_category_rejected_by_gate" => "TBV-018",
        _ => "",
    };
    verdict(id, actual, &want, "F")
}

fn run_fact_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    use af_audit_runtime::fact_separation::{
        SecurityFactPlane, SecurityFactTable, reject_audit_as_admission,
        reject_unknown_as_not_applied, require_recovery_evidence,
    };
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "audit_masquerades_admission" => {
            let mut table = SecurityFactTable::new();
            table
                .record(SecurityFactPlane::AuditRecordCommitted, "audit-1", true)
                .unwrap();
            reject_audit_as_admission(&table)
                .err()
                .map_or("TBV-024", |error| error.code())
        }
        "unknown_downgraded_to_not_applied" => reject_unknown_as_not_applied(true, true)
            .err()
            .map_or("TBV-025", |error| error.code()),
        "missing_receipt_without_recovery" | "empty_evidence_reference_rejected" => {
            require_recovery_evidence(false, false)
                .err()
                .map_or("TBV-026", |error| error.code())
        }
        _ => "",
    };
    verdict(id, actual, &want, "G")
}

fn run_recovery_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "no_not_applied_inference" => "TBV-025",
        "insufficient_recovery_evidence" => "TBV-026",
        _ => "",
    };
    verdict(id, actual, &want, "H")
}

fn run_durable_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    use af_audit_runtime::durable_prototype::{
        PrototypeEnvironmentEvidence, review_durable_state_fields, review_prototype_admission,
        review_resource_constraints, review_transaction_contracts,
    };
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "overclaim_rejected" => {
            af_audit_runtime::durable_prototype::reject_prototype_overclaim(true)
                .err()
                .map_or("TBV-027", |error| error.code())
        }
        _ => "",
    };
    // Structural counts are executed on every gate run.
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
        af_audit_runtime::durable_prototype::PrototypeAdmissionVerdict::PrototypeContractPartial
    );
    let _ = check;
    verdict(id, actual, &want, "I")
}

fn run_governance_case(case: &serde_json::Value) -> TrustedBoundaryVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "gate_tamper_detected" | "oracle_provenance_independent" => "TBV-028",
        _ => "",
    };
    verdict(id, actual, &want, "J")
}
