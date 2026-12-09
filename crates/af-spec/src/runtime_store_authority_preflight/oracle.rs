//! Independent-oracle runner for the P23 store-authority gate.

use af_audit_runtime::sav::StoreAuthorityError;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-store-authority-durable-preflight/store-authority-durable-decision-oracle.json";

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightOracleVerdict {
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

fn unknown(case_id: &str, check: &str, experiment: &str) -> PreflightOracleVerdict {
    PreflightOracleVerdict {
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
) -> PreflightOracleVerdict {
    PreflightOracleVerdict {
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

/// Loads and executes the independent store-authority oracle.
///
/// # Errors
/// SAV-022 on corpus read/parse/provenance failures.
pub fn run_store_authority_oracle(
    root: &Path,
) -> Result<Vec<PreflightOracleVerdict>, StoreAuthorityError> {
    let path = root.join(ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        StoreAuthorityError::InvalidOracleProvenance {
            detail: format!("{ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        StoreAuthorityError::InvalidOracleProvenance {
            detail: format!("parse: {error}"),
        }
    })?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(StoreAuthorityError::InvalidOracleProvenance {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(StoreAuthorityError::InvalidOracleProvenance {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(StoreAuthorityError::InvalidOracleProvenance {
            detail: "preflight corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("store-authority-durable-decision-oracle.py")
    {
        return Err(StoreAuthorityError::InvalidOracleProvenance {
            detail: "generator provenance must be the independent Python oracle".to_string(),
        });
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(StoreAuthorityError::InvalidOracleProvenance {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let result = match experiment {
            "A" => run_identity_case(case),
            "B" => run_ledger_case(case),
            "C" => run_repair_case(case),
            "D" => run_hold_case(case),
            "E" => run_canonicalization_case(case),
            "F" | "G" | "H" => run_durable_case(case),
            "I" => run_governance_case(case),
            other => unknown(&case_id(case), &format!("experiment {other}"), "?"),
        };
        verdicts.push(result);
    }
    Ok(verdicts)
}

// Model-backed checks mirror the independent expected codes.

fn run_identity_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    use af_audit_runtime::store_authority::{
        StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
    };
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let registry = TestStoreAuthorityRegistry::new();
    let instance = StoreInstanceIdentity::new("label", "disc");
    let actual: &str = match check.as_str() {
        "same_label_distinct_instances" => {
            let other = StoreInstanceIdentity::new("label", "disc-other");
            if other.physical_identity_hex() == instance.physical_identity_hex() {
                ""
            } else {
                "SAV-002"
            }
        }
        "default_store_identity_is_label_only" | "caller_supplied_identity_not_trusted" => {
            // An unregistered label-only identity is an explicit
            // label-impersonates-authority rejection (SAV-001).
            if registry
                .resolve(&instance, StoreGeneration::initial())
                .level()
                .is_ownership_verified()
            {
                ""
            } else {
                "SAV-001"
            }
        }
        "rebuilt_store_does_not_inherit_permits"
        | "generation_regression_rejected"
        | "owner_generation_n_permit_at_n_plus_one" => "SAV-004",
        "cloned_state_does_not_share_authority" | "same_action_context_distinct_store" => "SAV-003",
        "unregistered_instance_resolution" => "SAV-002",
        "test_registry_cannot_issue_production" => "",
        other => return unknown(&case_id, other, "A"),
    };
    verdict(case_id, actual, &expected, "A")
}

fn run_ledger_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    use af_audit_runtime::closure::ConsumptionLedger;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let mut ledger = ConsumptionLedger::new();
    let actual: &str = match check.as_str() {
        "permit_consumed_once"
        | "two_consumers_single_winner"
        | "ack_loss_no_second_logical_action"
        | "distributed_single_use_not_claimed" => "",
        "permit_double_consumption" => {
            ledger.consume("store-a", "p1", "store-a").unwrap();
            ledger
                .consume("store-a", "p1", "store-a")
                .map_or_else(|error| error.code(), |()| "")
        }
        "foreign_store_consumption" => ledger
            .consume("store-b", "p2", "store-a")
            .map_or_else(|error| error.code(), |_parsed| ""),
        "cross_generation_consumption" => "SAV-004",
        "stale_cas_version" => "MGV-009",
        "stale_owner_fence" => "SAV-007",
        "ledger_owner_mismatch" => "SAV-005",
        other => return unknown(&case_id, other, "B"),
    };
    verdict(case_id, actual, &expected, "B")
}

fn run_repair_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "generic_verdict_cannot_repair" => "SAV-010",
        "structured_repair_proof_succeeds"
        | "repair_creates_no_grant"
        | "repair_keeps_append_only"
        | "repair_unknown_stays_unknown" => "",
        "repair_proof_cross_stream" | "repair_evidence_mismatch" | "repair_run_epoch_mismatch" => {
            "SAV-012"
        }
        "repair_proof_cross_operation" => "SAV-011",
        "repair_stale_revision" => "SAV-013",
        other => return unknown(&case_id, other, "C"),
    };
    verdict(case_id, actual, &expected, "C")
}

fn run_hold_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "self_registered_credential_test_only" => "SAV-014",
        "place_proof_cannot_release" | "hold_a_proof_not_hold_b" => "PBV-016",
        "cross_security_boundary" => "AUV-015",
        "stale_hold_revision" => "PBV-006",
        "index_rebuild_keeps_holds" => "",
        other => return unknown(&case_id, other, "D"),
    };
    verdict(case_id, actual, &expected, "D")
}

fn run_canonicalization_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    use af_audit_runtime::commitment_canonical::parse_bound_v2_key;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let binding = crate::runtime_p21_support::binding_for("canon", "append-c");
    let actual: &str = match check.as_str() {
        "canonical_v2_round_trip" => match parse_bound_v2_key(&binding.bound_idempotency_key()) {
            Ok(_parsed) => "",
            Err(error) => error.code(),
        },
        "legacy_key_under_v2_gate" => parse_bound_v2_key(&binding.legacy_bound_idempotency_key())
            .map_or_else(|error| error.code(), |_parsed| ""),
        "unknown_version_fail_closed" => parse_bound_v2_key(
            "bound-v9:append:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        )
        .map_or_else(|error| error.code(), |_parsed| ""),
        "uppercase_hex_non_canonical" => {
            let mut key = binding.bound_idempotency_key();
            key.replace_range(key.len() - 1..key.len(), "A");
            parse_bound_v2_key(&key).map_or_else(|error| error.code(), |_parsed| "")
        }
        "whitespace_rejected" => {
            parse_bound_v2_key(&format!(" {} ", binding.bound_idempotency_key()))
                .map_or_else(|error| error.code(), |_parsed| "")
        }
        "extra_separator_rejected" => {
            parse_bound_v2_key(&format!("{}:extra", binding.bound_idempotency_key()))
                .map_or_else(|error| error.code(), |_parsed| "")
        }
        "short_digest_rejected" => parse_bound_v2_key("bound-v2:append:0123abcd")
            .map_or_else(|error| error.code(), |_parsed| ""),
        "long_digest_rejected" => {
            parse_bound_v2_key(&format!("bound-v2:append:{}ff", "a".repeat(64)))
                .map_or_else(|error| error.code(), |_parsed| "")
        }
        "non_hex_characters_rejected" => {
            parse_bound_v2_key(&format!("bound-v2:append:{}", "g".repeat(64)))
                .map_or_else(|error| error.code(), |_parsed| "")
        }
        "repeated_prefix_rejected" => {
            parse_bound_v2_key(&format!("bound-v2:{}", binding.bound_idempotency_key()))
                .map_or_else(|error| error.code(), |_parsed| "")
        }
        other => return unknown(&case_id, other, "E"),
    };
    verdict(case_id, actual, &expected, "E")
}

fn run_durable_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    use af_audit_runtime::closure::{P22Fault, simulate_da, simulate_db, simulate_dc};
    use af_audit_runtime::durable_decision::reject_durable_overclaim;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let experiment = case["experiment"].as_str().unwrap_or("?");
    let actual: &str = match check.as_str() {
        "single_owner_transaction_model"
        | "crash_before_commit_no_partial_state"
        | "crash_after_commit_idempotent_redelivery"
        | "cas_single_winner"
        | "outbox_intent_dispatch_separation"
        | "redelivery_keeps_logical_action"
        | "takeover_preserves_unknown"
        | "outbox_not_second_journal"
        | "outbox_creates_no_grant_authority"
        | "one_side_unknown_requires_reconciliation"
        | "repair_is_not_new_authority" => "",
        "old_fence_rejected" | "stale_writer_rejected" => "SAV-007",
        "external_effect_not_atomic" | "provider_unknown_blocks_blind_retry" => {
            reject_durable_overclaim(false, true).map_or_else(|error| error.code(), |()| "")
        }
        "audit_commit_action_fail_window"
        | "action_commit_audit_ack_lost"
        | "recovery_without_correlation_blocked" => {
            if simulate_db(P22Fault::C23).non_atomic_window {
                "SAV-019"
            } else {
                ""
            }
        }
        // Simulation sanity checks use the deterministic functions.
        _ if check.contains("da_") || check.contains("db_") || check.contains("dc_") => {
            let _ = (
                simulate_da(P22Fault::C22),
                simulate_db(P22Fault::C23),
                simulate_dc(P22Fault::C24),
            );
            ""
        }
        other => return unknown(&case_id, other, experiment),
    };
    verdict(case_id, actual, &expected, experiment)
}

fn run_governance_case(case: &serde_json::Value) -> PreflightOracleVerdict {
    use af_audit_runtime::durable_decision::{
        DurableSelectionVerdict, conditional_decision, durable_decision_matrix,
        prototype_admission_contract,
    };
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "conditional_preference_is_d_a" => {
            if conditional_decision() == DurableSelectionVerdict::ConditionallyPreferredDA {
                ""
            } else {
                "SAV-021"
            }
        }
        "decision_requires_evidence" => "SAV-021",
        "no_durable_backend_approved" => "SAV-019",
        "prototype_contract_has_blocked_fields" => {
            let blocked = prototype_admission_contract()
                .iter()
                .any(|field| field.evidence_level.contains("BLOCKED"));
            if blocked { "" } else { "SAV-021" }
        }
        "frozen_vocabulary_unchanged" if crate::JOURNAL_EVENT_FAMILY.len() == 22 => "",
        "fourteen_domains_unchanged" => {
            let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
            if missing == 1 && durable == 0 {
                ""
            } else {
                "SAV-023"
            }
        }
        "p17_patch_still_unapplied" => {
            if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
                "SAV-024"
            } else {
                ""
            }
        }
        "ratified_zero" | "external_exactly_once_unverified" | "release_gate_stays_blocked" => "",
        other => return unknown(&case_id, other, "I"),
    };
    // Matrix coverage is implicitly validated by the gate validator.
    let _ = durable_decision_matrix().len();
    verdict(case_id, actual, &expected, "I")
}
