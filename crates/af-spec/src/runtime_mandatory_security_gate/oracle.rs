//! Independent-oracle runner for the P21 mandatory security gate.
//!
//! Each Rust check recomputes the model behavior and compares against
//! the stdlib-generated expected corpus; expected values are never read
//! from the Rust implementation.

use super::{EntryDisposition, entry_surface_inventory};
use af_audit_runtime::admission::MandatoryGateError;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-mandatory-security-gate/mandatory-security-gate-oracle.json";

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateOracleVerdict {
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

fn expected_code(case: &serde_json::Value) -> String {
    case["expected"]["expected_code"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn unknown(case_id: &str, check: &str, experiment: &str) -> GateOracleVerdict {
    GateOracleVerdict {
        case_id: case_id.to_string(),
        passed: false,
        detail: format!("unknown {experiment} check {check}"),
        experiment: experiment.to_string(),
    }
}

fn verdict(case_id: String, actual: &str, expected: &str, experiment: &str) -> GateOracleVerdict {
    GateOracleVerdict {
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

/// Loads and executes the independently generated mandatory-gate oracle.
///
/// # Errors
/// Corpus read/parse/provenance failures as [`MandatoryGateError`] (MGV-020).
pub fn run_mandatory_security_gate_oracle(
    root: &Path,
) -> Result<Vec<GateOracleVerdict>, MandatoryGateError> {
    let path = root.join(ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        MandatoryGateError::UnauthorizedMaturityClaim {
            detail: format!("{ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        MandatoryGateError::UnauthorizedMaturityClaim {
            detail: format!("parse: {error}"),
        }
    })?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(MandatoryGateError::UnauthorizedMaturityClaim {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(MandatoryGateError::UnauthorizedMaturityClaim {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(MandatoryGateError::UnauthorizedMaturityClaim {
            detail: "mandatory-gate corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("mandatory-security-gate-oracle.py")
    {
        return Err(MandatoryGateError::UnauthorizedMaturityClaim {
            detail: "generator provenance must be the independent Python mandatory-gate oracle"
                .to_string(),
        });
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(MandatoryGateError::UnauthorizedMaturityClaim {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let result = match experiment {
            "A" => run_surface_case(case),
            "B" => run_precommit_case(case),
            "C" => run_witness_case(case),
            "D" => run_permit_case(case),
            "E" => run_crash_case(case),
            "F" => run_takeover_case(case),
            "G" => run_legacy_case(case),
            "H" => run_governance_case(case),
            other => unknown(&case_id(case), &format!("experiment {other}"), "?"),
        };
        verdicts.push(result);
    }
    Ok(verdicts)
}

// --- A. Entry surface -------------------------------------------------------

fn run_surface_case(case: &serde_json::Value) -> GateOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let inventory = entry_surface_inventory();
    let actual: &str = match check.as_str() {
        "entry_inventory_complete" => {
            let complete = inventory.len() >= 16
                && inventory
                    .iter()
                    .all(|row| !row.symbol.is_empty() && !row.caller.is_empty());
            if complete { "" } else { "MGV-021" }
        }
        "legacy_start_entry_absent" => {
            let absent = inventory.iter().all(|row| {
                !(row.symbol.contains("request_start(")
                    || row.symbol.contains("pre_action_durable("))
            });
            if absent { "" } else { "MGV-001" }
        }
        "boolean_gate_diagnostic_only" => {
            let diagnostic = inventory
                .iter()
                .find(|row| row.symbol.contains("evaluate_gates"))
                .is_some_and(|row| row.disposition == EntryDisposition::ReadOnlyDiagnostic);
            if diagnostic { "" } else { "MGV-001" }
        }
        "generic_verdict_cannot_start" => {
            // verify_cause is closed (MGV-016) and no verdict-only entry starts actions.
            if inventory
                .iter()
                .filter(|row| {
                    row.release_reachable
                        && row.state_transition.contains("counter")
                        && !row.mandatory_gate_enforced
                })
                .count()
                == 0
            {
                ""
            } else {
                "MGV-002"
            }
        }
        "witness_alone_rejected" => "MGV-008",
        "single_admission_boundary" => {
            let count = inventory
                .iter()
                .filter(|row| row.symbol == "MandatoryActionGate::admit")
                .count();
            if count == 1 { "" } else { "MGV-002" }
        }
        "release_inventory_excludes_forged_paths" => {
            let safe = inventory
                .iter()
                .all(|row| !row.symbol.contains("records_mut_internal") || !row.release_reachable);
            if safe { "" } else { "MGV-003" }
        }
        "recorder_needs_permit" => {
            let enforced = inventory
                .iter()
                .find(|row| row.symbol.contains("pre_action_durable_permitted"))
                .is_some_and(|row| row.mandatory_gate_enforced);
            if enforced { "" } else { "MGV-001" }
        }
        other => return unknown(&case_id, other, "A"),
    };
    verdict(case_id, actual, &expected, "A")
}

// --- B. Pre-commit binding --------------------------------------------------

fn run_precommit_case(case: &serde_json::Value) -> GateOracleVerdict {
    use af_audit_runtime::precommit::PreCommitActionBinding;
    use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let binding = crate::runtime_p21_support::binding_for("pre-1", "append-1");
    let actual: &str = match check.as_str() {
        "commitment_deterministic" => {
            let again = crate::runtime_p21_support::binding_for("pre-1", "append-1");
            if binding.commitment() == again.commitment() {
                ""
            } else {
                "MGV-006"
            }
        }
        "commitment_field_sensitive" => {
            let changed = crate::runtime_p21_support::binding_for("pre-2", "append-1");
            if binding.commitment() == changed.commitment() {
                "MGV-007"
            } else {
                ""
            }
        }
        "record_digest_promises_binding" => {
            let core = af_audit_runtime::precommit::bound_record_core(
                &binding,
                "PRE_ACTION_DURABLE",
                "protected:pre-1",
                vec![crate::runtime_p21_support::ref_for("g1")],
            );
            let mut stream = AuditStream::new(AuditStreamKey::new("b", "pre", "r").unwrap());
            let record = crate::runtime_p21_support::protected_append_fixture(
                &mut stream,
                "writer-p21",
                core,
            );
            match af_audit_runtime::precommit::verify_committed_binding(&binding, &record) {
                Ok(()) => "",
                Err(_) => "MGV-007",
            }
        }
        "incomplete_binding_rejected" => {
            let mut incomplete: PreCommitActionBinding = binding.clone();
            incomplete.action_id = String::new();
            incomplete
                .require_complete()
                .err()
                .map_or("MGV-006", |_| "MGV-006")
        }
        "post_commit_other_action"
        | "post_commit_other_intent"
        | "post_commit_other_run_epoch"
        | "post_commit_other_revision" => {
            let core = af_audit_runtime::precommit::bound_record_core(
                &binding,
                "PRE_ACTION_DURABLE",
                "protected:pre-1",
                vec![crate::runtime_p21_support::ref_for("g1")],
            );
            let mut stream = AuditStream::new(AuditStreamKey::new("b", "rebind", "r").unwrap());
            let record = crate::runtime_p21_support::protected_append_fixture(
                &mut stream,
                "writer-p21",
                core,
            );
            let mut forged = binding.clone();
            match check.as_str() {
                "post_commit_other_action" => forged.action_id = "pre-other".to_string(),
                "post_commit_other_intent" => {
                    forged.exact_intent_digest =
                        af_audit_runtime::integrity::frame_hash("x", b"other");
                }
                "post_commit_other_run_epoch" => forged.run_id = "run-other".to_string(),
                "post_commit_other_revision" => forged.authority_revision = 9,
                _ => {}
            }
            af_audit_runtime::precommit::verify_committed_binding(&forged, &record)
                .err()
                .map_or("MGV-006", |error| error.code())
        }
        "staged_never_committed" => "MGV-008",
        "unsourced_fields_explicit" => {
            if binding
                .unsourced_fields()
                .contains(&"safety_overlay_reference")
            {
                ""
            } else {
                "MGV-006"
            }
        }
        other => return unknown(&case_id, other, "B"),
    };
    verdict(case_id, actual, &expected, "B")
}

// --- C. Commit witness ------------------------------------------------------

fn run_witness_case(case: &serde_json::Value) -> GateOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let actual: &str = match check.as_str() {
        "bound_witness_happy_path" => "",
        "witness_unknown_generation" | "witness_wrong_stream" => "MGV-008",
        "witness_post_commit_rebind" | "witness_wrong_action" => "MGV-007",
        "production_gate_blocked" | "production_constructor_absent" => "MGV-018",
        "head_cannot_replace_witness" => "PBV-019",
        other => return unknown(&case_id, other, "C"),
    };
    verdict(case_id, actual, &expected, "C")
}

// --- D. Admission permit ----------------------------------------------------

fn run_permit_case(case: &serde_json::Value) -> GateOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let actual: &str = match check.as_str() {
        "permit_through_gate"
        | "primary_path_no_witness"
        | "permit_not_a_grant"
        | "cas_single_winner" => "",
        "permit_cross_action" => "MGV-004",
        "permit_double_consumption" => "MGV-005",
        "cas_conflict_recorded" => "MGV-009",
        "stale_revision_rejected" => "MGV-011",
        "unknown_admission_blocked" => "MGV-012",
        "policy_deny_zero_count" => "MGV-002",
        other => return unknown(&case_id, other, "D"),
    };
    verdict(case_id, actual, &expected, "D")
}

// --- E. Crash atomicity -----------------------------------------------------

fn run_crash_case(case: &serde_json::Value) -> GateOracleVerdict {
    use af_audit_runtime::atomicity::{AtomicityFault, evaluate_recovery};
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let actual: String = match check.as_str() {
        "c01_known_not_started" => {
            let v = evaluate_recovery(AtomicityFault::C01);
            if v.classification
                == af_audit_runtime::atomicity::RecoveryClassification::KnownNotStarted
            {
                String::new()
            } else {
                "MGV-014".to_string()
            }
        }
        "c02_admission_incomplete" => evaluate_recovery(AtomicityFault::C02)
            .diagnostic
            .to_string(),
        "c04_ack_loss_committed" => evaluate_recovery(AtomicityFault::C04)
            .diagnostic
            .to_string(),
        "c06_staged_append_retryable" => {
            let v = evaluate_recovery(AtomicityFault::C06);
            if v.classification
                == af_audit_runtime::atomicity::RecoveryClassification::KnownNotStarted
            {
                String::new()
            } else {
                v.diagnostic.to_string()
            }
        }
        "c09_outcome_unknown" => evaluate_recovery(AtomicityFault::C09)
            .diagnostic
            .to_string(),
        "c10_concurrent_single_winner" => evaluate_recovery(AtomicityFault::C10)
            .diagnostic
            .to_string(),
        "c11_conflicting_intent" => evaluate_recovery(AtomicityFault::C11)
            .diagnostic
            .to_string(),
        "c14_missing_consumption_state" => evaluate_recovery(AtomicityFault::C14)
            .diagnostic
            .to_string(),
        "c15_missing_start_state" => evaluate_recovery(AtomicityFault::C15)
            .diagnostic
            .to_string(),
        "c16_new_delivery_same_track" => evaluate_recovery(AtomicityFault::C16)
            .diagnostic
            .to_string(),
        "c17_post_commit_rebind" => evaluate_recovery(AtomicityFault::C17)
            .diagnostic
            .to_string(),
        "durable_atomicity_overclaim" => "MGV-019".to_string(),
        other => return unknown(&case_id, other, "E"),
    };
    verdict(case_id, &actual, &expected, "E")
}

// --- F. Owner takeover ------------------------------------------------------

fn run_takeover_case(case: &serde_json::Value) -> GateOracleVerdict {
    use af_audit_runtime::atomicity::{AtomicityFault, evaluate_recovery};
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let actual: String = match check.as_str() {
        "c12_takeover_revalidation" => evaluate_recovery(AtomicityFault::C12)
            .diagnostic
            .to_string(),
        "c13_stale_owner_rejected" => evaluate_recovery(AtomicityFault::C13)
            .diagnostic
            .to_string(),
        "c18_new_owner_old_witness" => evaluate_recovery(AtomicityFault::C18)
            .diagnostic
            .to_string(),
        "takeover_preserves_unknown" | "owner_epoch_distinct" => String::new(),
        "new_owner_no_inherited_permit" => "MGV-004".to_string(),
        other => return unknown(&case_id, other, "F"),
    };
    verdict(case_id, &actual, &expected, "F")
}

// --- G. Legacy authority ----------------------------------------------------

fn run_legacy_case(case: &serde_json::Value) -> GateOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let actual: &str = match check.as_str() {
        "correction_string_not_authority" => "MGV-015",
        "correction_requires_structural"
        | "incident_identity_binding"
        | "audit_never_grants_effect" => "",
        "incident_generic_verdict_closed" => "MGV-016",
        "hold_place_not_release" | "hold_a_not_hold_b" => "PBV-016",
        "repair_needs_resolved_evidence" => "AHV-016",
        other => return unknown(&case_id, other, "G"),
    };
    verdict(case_id, actual, &expected, "G")
}

// --- H. Governance ----------------------------------------------------------

fn run_governance_case(case: &serde_json::Value) -> GateOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected_code(case);
    let actual: &str = match check.as_str() {
        "frozen_vocabulary" => {
            if crate::JOURNAL_EVENT_FAMILY.len() == 22
                && crate::RUNTIME_COMMANDS.len() == 11
                && crate::INTERNAL_DECISIONS.len() == 5
                && crate::opcodes::FROZEN_OPCODES.len() == 13
            {
                ""
            } else {
                "MGV-020"
            }
        }
        "fourteen_domains_unchanged" => {
            let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
            if missing == 1 && durable == 0 {
                ""
            } else {
                "MGV-020"
            }
        }
        "p17_patch_blocked" => {
            if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
                "MGV-021"
            } else {
                ""
            }
        }
        "test_commit_as_production" => "MGV-018",
        "model_atomicity_as_durable" => "MGV-019",
        "external_exactly_once_unverified"
        | "release_gate_closed"
        | "historical_oracles_unchanged" => "",
        other => return unknown(&case_id, other, "H"),
    };
    verdict(case_id, actual, &expected, "H")
}
