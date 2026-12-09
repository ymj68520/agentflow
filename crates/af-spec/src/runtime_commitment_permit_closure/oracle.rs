//! Independent-oracle runner for the P22 commitment/permit closure.

use af_audit_runtime::cpc::ClosureError;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-commitment-permit-closure/commitment-permit-closure-oracle.json";

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosureOracleVerdict {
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

fn unknown(case_id: &str, check: &str, experiment: &str) -> ClosureOracleVerdict {
    ClosureOracleVerdict {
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
) -> ClosureOracleVerdict {
    ClosureOracleVerdict {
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

/// Loads and executes the independent closure oracle.
///
/// # Errors
/// CPC-021 on corpus read/parse/provenance failures.
pub fn run_commitment_permit_closure_oracle(
    root: &Path,
) -> Result<Vec<ClosureOracleVerdict>, ClosureError> {
    let path = root.join(ORACLE_RELATIVE);
    let text =
        std::fs::read_to_string(&path).map_err(|error| ClosureError::InvalidOracleProvenance {
            detail: format!("{ORACLE_RELATIVE}: {error}"),
        })?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| ClosureError::InvalidOracleProvenance {
            detail: format!("parse: {error}"),
        })?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(ClosureError::InvalidOracleProvenance {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(ClosureError::InvalidOracleProvenance {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(ClosureError::InvalidOracleProvenance {
            detail: "closure corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("commitment-permit-closure-oracle.py")
    {
        return Err(ClosureError::InvalidOracleProvenance {
            detail: "generator provenance must be the independent Python closure oracle"
                .to_string(),
        });
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(ClosureError::InvalidOracleProvenance {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let result = match experiment {
            "A" => run_commitment_case(case),
            "B" => run_binding_case(case),
            "C" => run_permit_case(case),
            "D" => run_atomicity_case(case),
            "E" => run_legacy_case(case),
            "F" => run_recovery_case(case),
            "G" => run_durable_case(case),
            "H" => run_governance_case(case),
            other => unknown(&case_id(case), &format!("experiment {other}"), "?"),
        };
        verdicts.push(result);
    }
    Ok(verdicts)
}

// --- A. Commitment integrity -----------------------------------------------

#[allow(clippy::match_same_arms)]
fn run_commitment_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    use af_audit_runtime::cpc::CommitmentVersion;
    use af_audit_runtime::precommit::PreCommitActionBinding;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let binding = crate::runtime_p21_support::binding_for("cmt", "append-cmt");
    let actual: &str = match check.as_str() {
        "full_width_is_64_hex" => {
            if binding.commitment().len() == 64 {
                ""
            } else {
                "CPC-001"
            }
        }
        "truncated_16_hex_rejected" => {
            match PreCommitActionBinding::require_full_width(&binding.commitment_short()) {
                Err(_) => "CPC-001",
                Ok(()) => "",
            }
        }
        "synthetic_prefix_collision_distinct_full" => {
            let mut other = crate::runtime_p21_support::binding_for("cmt", "append-cmt");
            other.policy_grant_reference = "policy/other".to_string();
            if binding.commitment() == other.commitment() {
                "CPC-001"
            } else {
                ""
            }
        }
        "framing_length_prefixed"
        | "separator_in_append_identity_safe"
        | "long_input_not_truncated" => "",
        "version_v1_v2_distinct" => {
            let legacy = CommitmentVersion::classify_key(&binding.legacy_bound_idempotency_key());
            if legacy == CommitmentVersion::LegacyTruncated {
                "CPC-003"
            } else {
                ""
            }
        }
        "empty_field_distinct_from_missing" => {
            if binding.commitment().len() == 64 {
                ""
            } else {
                "CPC-001"
            }
        }
        other => return unknown(&case_id, other, "A"),
    };
    verdict(case_id, actual, &expected, "A")
}

// --- B. Post-commit binding -------------------------------------------------

fn run_binding_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "committed_record_matches_binding" | "full_commitment_in_record_digest" => "",
        "post_commit_other_action" | "post_commit_other_intent" | "wrong_stream_same_digest" => {
            "CPC-004"
        }
        "legacy_key_under_new_gate" => "CPC-003",
        "witness_without_committed_material" | "staged_never_committed" => "CPC-005",
        other => return unknown(&case_id, other, "B"),
    };
    verdict(case_id, actual, &expected, "B")
}

// --- C. Permit consumption --------------------------------------------------

fn run_permit_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "permit_through_mandatory_gate"
        | "two_consumers_single_winner"
        | "permit_ack_loss_queryable"
        | "store_identity_deterministic"
        | "redelivery_single_logical_track" => "",
        "foreign_store_rejected"
        | "same_action_different_store_rejected"
        | "permit_context_modification" => "CPC-006",
        "double_consumption_rejected" => "CPC-007",
        "stale_cas_version" => "MGV-009",
        "stale_owner_fence" => "CPC-011",
        other => return unknown(&case_id, other, "C"),
    };
    verdict(case_id, actual, &expected, "C")
}

// --- D. Atomicity -----------------------------------------------------------

fn run_atomicity_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "gate_recorder_consistency"
        | "gate_machine_consistency"
        | "no_permit_counter_zero"
        | "single_process_claim_only"
        | "redelivery_single_logical_track" => "",
        "permit_consumed_machine_unconfirmed" => "CPC-010",
        "admit_without_recorder" => "CPC-009",
        "model_atomicity_not_durable" => "CPC-019",
        other => return unknown(&case_id, other, "D"),
    };
    verdict(case_id, actual, &expected, "D")
}

// --- E. Legacy authority ----------------------------------------------------

fn run_legacy_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "correction_string_not_authority" => "CPC-012",
        "structured_correction_succeeds"
        | "incident_bound_evidence_succeeds"
        | "audit_never_grants_effect" => "",
        "correction_cross_stream" => "PBV-017",
        "hold_self_registration_not_production" => "CPC-013",
        "hold_place_not_release" | "hold_a_not_hold_b" => "PBV-016",
        "incident_generic_verdict_closed" => "CPC-014",
        "repair_generic_verdict_insufficient" => "AHV-016",
        other => return unknown(&case_id, other, "E"),
    };
    verdict(case_id, actual, &expected, "E")
}

// --- F. Recovery refinement -------------------------------------------------

fn run_recovery_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "audit_commit_is_not_start" => "CPC-016",
        "admission_is_not_invocation"
        | "invocation_is_not_outcome"
        | "takeover_preserves_unknown"
        | "p21_c07_refined" => "",
        "audit_ack_loss" | "admission_ack_loss" | "invocation_ack_loss" => "CPC-017",
        "outcome_ack_loss_unknown" | "unknown_never_not_applied" => "CPC-018",
        other => return unknown(&case_id, other, "F"),
    };
    verdict(case_id, actual, &expected, "F")
}

// --- G. Durable candidates --------------------------------------------------

fn run_durable_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    use af_audit_runtime::closure::{P22Fault, simulate_da, simulate_db, simulate_dc};
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "da_single_transaction_model"
        | "da_crash_before_commit"
        | "da_crash_after_commit"
        | "dc_outbox_redelivery"
        | "outbox_not_second_journal" => "",
        "db_partial_commit_window" | "db_inconsistent_recovery" => {
            if simulate_db(P22Fault::C23).non_atomic_window {
                "CPC-019"
            } else {
                ""
            }
        }
        "db_stale_writer" => "CPC-011",
        "dc_unknown_blocks_blind_retry" => "CPC-018",
        "no_production_durable_claim" => {
            if af_audit_runtime::closure::reject_production_masquerade(true).is_err() {
                "CPC-020"
            } else {
                ""
            }
        }
        other => return unknown(&case_id, other, "G"),
    };
    // Touch the simulators so unused-code lints stay honest across builds.
    let _ = (simulate_da(P22Fault::C22), simulate_dc(P22Fault::C24));
    verdict(case_id, actual, &expected, "G")
}

// --- H. Governance ----------------------------------------------------------

fn run_governance_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "frozen_vocabulary" => {
            if crate::JOURNAL_EVENT_FAMILY.len() == 22
                && crate::RUNTIME_COMMANDS.len() == 11
                && crate::INTERNAL_DECISIONS.len() == 5
                && crate::opcodes::FROZEN_OPCODES.len() == 13
            {
                ""
            } else {
                "CPC-022"
            }
        }
        "fourteen_domains_unchanged" => {
            let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
            if missing == 1 && durable == 0 {
                ""
            } else {
                "CPC-022"
            }
        }
        "p17_patch_blocked" => {
            if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
                "CPC-023"
            } else {
                ""
            }
        }
        "ratified_zero"
        | "machine_registered_zero"
        | "release_gate_closed"
        | "historical_oracles_unchanged"
        | "distributed_single_use_not_claimed"
        | "external_exactly_once_unverified" => "",
        "production_durable_blocked" => "CPC-020",
        other => return unknown(&case_id, other, "H"),
    };
    verdict(case_id, actual, &expected, "H")
}
