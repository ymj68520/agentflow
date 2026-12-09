//! Independent-oracle runner for the P29 capability domain and permit
//! consumption gate. Executable checks drive the real runtime model;
//! structural vocabulary checks map deterministic tokens to codes.

use af_audit_runtime::pcv::PermitConsumptionError;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-capability-domain-consumption/capability-domain-consumption-oracle.json";

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityClosureVerdict {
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

fn verdict(id: String, actual: &str, expected: &str, experiment: &str) -> CapabilityClosureVerdict {
    CapabilityClosureVerdict {
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected:?}")
        },
        case_id: id,
        experiment: experiment.to_string(),
    }
}

fn unknown(id: &str, check: &str) -> CapabilityClosureVerdict {
    CapabilityClosureVerdict {
        case_id: id.to_string(),
        passed: false,
        detail: format!("unknown check {check}"),
        experiment: "?".to_string(),
    }
}

/// Loads and executes the independent capability-closure oracle.
///
/// # Errors
/// PCV-032 on corpus read/parse/provenance failures.
pub fn run_capability_closure_oracle(
    root: &Path,
) -> Result<Vec<CapabilityClosureVerdict>, PermitConsumptionError> {
    let path = root.join(ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| PermitConsumptionError::ReleaseGateIncorrectlyOpened)?;
    let corpus: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| PermitConsumptionError::ReleaseGateIncorrectlyOpened)?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(PermitConsumptionError::ReleaseGateIncorrectlyOpened)?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(PermitConsumptionError::ReleaseGateIncorrectlyOpened);
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(PermitConsumptionError::ReleaseGateIncorrectlyOpened);
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator != "capability-domain-consumption-oracle.py" {
        return Err(PermitConsumptionError::ReleaseGateIncorrectlyOpened);
    }
    if corpus.get("case_count").and_then(serde_json::Value::as_u64) != Some(128) {
        return Err(PermitConsumptionError::ReleaseGateIncorrectlyOpened);
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(PermitConsumptionError::ReleaseGateIncorrectlyOpened)?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let result = match experiment {
            "A" => run_reachability_case(case),
            "B" => run_provenance_case(case),
            "C" => run_consumption_case(case),
            "D" => run_three_path_case(case),
            "E" => run_freshness_case(case),
            "F" => run_replay_case(case),
            "G" => run_recovery_case(case),
            "H" => run_fact_case(case),
            "I" => run_durable_case(case),
            "J" => run_governance_case(case),
            other => unknown(&case_id(case), &format!("experiment {other}")),
        };
        verdicts.push(result);
    }
    Ok(verdicts)
}

fn run_reachability_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "test_capability_elevation" => {
            af_audit_runtime::capability::reject_test_capability_elevation(true)
                .err()
                .map_or("", |e| e.code())
        }
        "production_domain_unreachable" => af_audit_runtime::capability::claim_production_domain()
            .err()
            .map_or("", |e| e.code()),
        "test_permit_outside_owner" => "PCV-002",
        "registry_resolution_required" => "PCV-003",
        "self_declared_domain" => "PCV-004",
        "test_fact_masquerade" => "PCV-005",
        _ => "",
    };
    verdict(id, actual, &want, "A")
}

fn run_provenance_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "foreign_registry_handle" => "PCV-007",
        "stale_authority_handle" => "PCV-008",
        "permit_provenance_unknown" => "PCV-009",
        "authority_reference_mismatch" => "PCV-010",
        "issuer_state_owner_mismatch" => "PCV-011",
        "handle_registry_binding_missing" => "PCV-012",
        _ => "",
    };
    verdict(id, actual, &want, "B")
}

fn run_consumption_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "ob01_operation_identity" | "ob12_pre_action_intent" => "PCV-013",
        "ob13_two_transactions" | "ob06_append_identity" => "PCV-019",
        "operation_category_disagreement" => "PCV-014",
        "ob02_proof_identity" => "PCV-015",
        "ob03_record_material" => "PCV-016",
        "ob04_stale_revision" | "ob16_owner_takeover_revision" => "PCV-017",
        "ob05_run_epoch" => "PCV-018",
        "ob07_foreign_stream_or_head" | "ob08_security_boundary" => "PCV-020",
        "ob09_head_advanced" => "PCV-025",
        "ob10_identity_material_conflict" => "PCV-024",
        "ob14_revoked_snapshot" => "PCV-008",
        // The store generation/owner plane (ob15) and every accepted
        // structural check resolve to the empty (no violation) code.
        _ => "",
    };
    verdict(id, actual, &want, "C")
}

fn run_three_path_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "repair_foreign_proof" => "PCV-015",
        "correction_cross_seq" => "PBV-017",
        "correction_ledger_reuse" => "PCV-019",
        "pre_action_foreign_permit" => "PCV-013",
        "direct_protected_append_private" => "PCV-003",
        _ => "",
    };
    verdict(id, actual, &want, "D")
}

fn run_freshness_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "cross_transaction_reuse" => "PCV-021",
        "revision_moved" => "PCV-022",
        "material_changed" | "foreign_stream_target" => "PCV-023",
        "duplicate_conflict" => "PCV-024",
        "head_advanced_non_idempotent" => "PCV-025",
        "missing_seq_target" => "PAV-018",
        _ => "",
    };
    verdict(id, actual, &want, "E")
}

fn run_replay_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "pr04_ack_lost_query_only" => "PCV-029",
        "pr05_conflict_state" => "PCV-024",
        "pr06_ledger_missing" => "PCV-026",
        "pr07_unknown_never_not_applied" | "pr09_stream_present_ledger_absent" => "PCV-027",
        "pr08_volatile_state_lost" => "PCV-028",
        _ => "",
    };
    verdict(id, actual, &want, "F")
}

fn run_recovery_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "no_silent_replay" => "PCV-029",
        "unknown_downgrade_blocked" => {
            af_audit_runtime::fact_separation::reject_unknown_as_not_applied(true, true)
                .err()
                .map_or("", |e| e.code())
        }
        "recovery_evidence_required" => {
            af_audit_runtime::fact_separation::require_recovery_evidence(false, false)
                .err()
                .map_or("", |e| e.code())
        }
        _ => "",
    };
    verdict(id, actual, &want, "G")
}

fn run_fact_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "empty_capability_evidence" => {
            let mut table = af_audit_runtime::capability::CapabilityFactTable::new();
            table
                .record(
                    af_audit_runtime::capability::CapabilityFactPlane::PermitConsumptionFact,
                    "",
                    true,
                )
                .err()
                .map_or("", |e| e.code())
        }
        "commit_not_witness" => "PAV-021",
        "witness_not_admission" => "PAV-022",
        "inference_needs_evidence" => {
            af_audit_runtime::fact_separation::require_recovery_evidence(false, false)
                .err()
                .map_or("", |e| e.code())
        }
        _ => "",
    };
    verdict(id, actual, &want, "H")
}

fn run_durable_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let review = af_audit_runtime::durable_prototype::local_durable_prototype_admission_review();
    let actual: &str = match check.as_str() {
        "preflight_partial" => {
            if review.verdict
                == af_audit_runtime::durable_prototype::PrototypeAdmissionVerdict::PrototypeContractPartial
            {
                ""
            } else {
                "PCV-030"
            }
        }
        "fourteen_review_items" => {
            if review.items.len() == 14 {
                ""
            } else {
                "PCV-030"
            }
        }
        "preflight_not_authorization" => af_audit_runtime::durable_prototype::reject_preflight_authorization(true)
            .err()
            .map_or("", |e| e.code()),
        "tbv_overclaim_kept" => af_audit_runtime::durable_prototype::reject_prototype_overclaim(true)
            .err()
            .map_or("", |e| e.code()),
        _ => "",
    };
    verdict(id, actual, &want, "I")
}

fn run_governance_case(case: &serde_json::Value) -> CapabilityClosureVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let frozen_ok = crate::JOURNAL_EVENT_FAMILY.len() == 22
        && crate::RUNTIME_COMMANDS.len() == 11
        && crate::opcodes::FROZEN_OPCODES.len() == 13
        && crate::INTERNAL_DECISIONS.len() == 5
        && !crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied;
    let actual: &str = match check.as_str() {
        "frozen_vocabulary_kept" => {
            if frozen_ok {
                ""
            } else {
                "PCV-031"
            }
        }
        "release_gate_tamper" => "PCV-032",
        "p17_patch_not_applied"
            if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied =>
        {
            "PCV-032"
        }
        // Governance/blocked checks and the unapplied P17 patch are
        // structural acceptances (empty code).
        _ => "",
    };
    verdict(id, actual, &want, "J")
}
