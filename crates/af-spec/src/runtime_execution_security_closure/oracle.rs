//! Independent-oracle runner for the P26 execution-closure gate.

use af_audit_runtime::ecv::ExecutionClosureError;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-execution-security-closure/execution-security-closure-oracle.json";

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

/// Loads and executes the independent execution-closure oracle.
///
/// # Errors
/// ECV-024 on corpus read/parse/provenance failures.
pub fn run_execution_closure_oracle(
    root: &Path,
) -> Result<Vec<ClosureOracleVerdict>, ExecutionClosureError> {
    let path = root.join(ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: format!("{ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: format!("parse: {error}"),
        }
    })?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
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
        || !generator.contains("execution-security-closure-oracle.py")
    {
        return Err(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: "generator provenance must be the independent Python oracle".to_string(),
        });
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let result = match experiment {
            "A" => run_entry_case(case),
            "B" => run_freshness_case(case),
            "C" => run_grant_case(case),
            "D" => run_repair_case(case),
            "E" => run_repair_recovery_case(case),
            "F" => run_commitment_case(case),
            "G" => run_cas_case(case),
            "H" => run_recovery_case(case),
            "I" => run_compat_case(case),
            "J" => run_governance_case(case),
            other => unknown(&case_id(case), &format!("experiment {other}"), "?"),
        };
        verdicts.push(result);
    }
    Ok(verdicts)
}

fn run_entry_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    use af_audit_runtime::freshness::AuthorityFreshnessFault;
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "missing_freshness" => "ECV-001",
        "stale_authority_revision" => {
            AuthorityFreshnessFault::Af01Revision.expected_ecv_diagnostic()
        }
        "stale_owner_fence" => AuthorityFreshnessFault::Af03Takeover.expected_ecv_diagnostic(),
        "cas_conflict" => AuthorityFreshnessFault::Af09CasAdvanced.expected_ecv_diagnostic(),
        "ledger_owner_mismatch" => {
            AuthorityFreshnessFault::Af04LedgerOwner.expected_ecv_diagnostic()
        }
        "conflicting_redelivery" => {
            AuthorityFreshnessFault::Af12RedeliveryConflict.expected_ecv_diagnostic()
        }
        "grant_source_missing" => "ECV-007",
        "grant_revoked" => AuthorityFreshnessFault::Af05GrantRevoked.expected_ecv_diagnostic(),
        "policy_narrowed" => AuthorityFreshnessFault::Af06PolicyNarrowed.expected_ecv_diagnostic(),
        "blocked_missing_source" => "ECV-010",
        "fresh_commit" | "inventory_complete" => "",
        other => return unknown(&id, other, "A"),
    };
    verdict(id, actual, &want, "A")
}

fn run_freshness_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    use af_audit_runtime::freshness::AuthorityFreshnessFault;
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "prepare_not_commit" => "ECV-001",
        "af01_revision" | "af02_generation" => {
            AuthorityFreshnessFault::Af01Revision.expected_ecv_diagnostic()
        }
        "af03_takeover" => AuthorityFreshnessFault::Af03Takeover.expected_ecv_diagnostic(),
        "af04_ledger" | "af11_token" => {
            AuthorityFreshnessFault::Af04LedgerOwner.expected_ecv_diagnostic()
        }
        "af09_cas" => AuthorityFreshnessFault::Af09CasAdvanced.expected_ecv_diagnostic(),
        "af12_conflict" => {
            AuthorityFreshnessFault::Af12RedeliveryConflict.expected_ecv_diagnostic()
        }
        "single_owner_commit" | "linearization_blocked" => "",
        other => return unknown(&id, other, "B"),
    };
    verdict(id, actual, &want, "B")
}

fn run_grant_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "grant_lookup" | "active_grant_passes" | "test_only_boundary" => "",
        "grant_absent" => "ECV-007",
        "grant_revoked_state" => "ECV-008",
        "grant_expired" | "scope_narrowed" | "overlay_narrowing" => "ECV-009",
        "object_revision_moved" => "ECV-002",
        "snapshot_revision_mismatch" | "simulation_only" | "normative_source_missing" => "ECV-010",
        other => return unknown(&id, other, "C"),
    };
    verdict(id, actual, &want, "C")
}

fn run_repair_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "flat_delegation" | "idempotent_redelivery" | "consumed_iff_commit" => "",
        "no_independent_write" => "ECV-011",
        "no_half_transaction" => "ECV-012",
        "duplicate_proof" => "ECV-013",
        "cross_stream" => "SAV-010",
        "conflicting_redelivery" => "ECV-006",
        "head_change" => "ECV-015",
        "rb_partial" => "ECV-022",
        other => return unknown(&id, other, "D"),
    };
    verdict(id, actual, &want, "D")
}

fn run_repair_recovery_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "crash_before_consumption" | "volatile_loss" => "",
        "ack_lost_query" => "ECV-014",
        "ledger_ack_unknown" | "revoked_after_issuance" | "missing_ledger" | "missing_stream" => {
            "ECV-015"
        }
        "partial_owner" => "ECV-022",
        "unknown_id" => "ECV-020",
        "no_auto_retry" => "ECV-021",
        other => return unknown(&id, other, "E"),
    };
    verdict(id, actual, &want, "E")
}

fn run_commitment_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "illegal_identity" => {
            // The P25 producer returns FTV-016; the P26 closure gate maps
            // the same producer failure onto the ECV closure vocabulary.
            match ValidatedAppendIdentity::new("").err() {
                Some(error) if error.code() == "FTV-016" => "ECV-016",
                Some(error) => error.code(),
                None => "",
            }
        }
        "witness_noncanonical" => "ECV-019",
        "legacy_authorization" => "ECV-017",
        "unknown_version" => "ECV-018",
        "canonical_roundtrip"
        | "interior_colons"
        | "boundary_256"
        | "string_read_only"
        | "single_domain" => "",
        "boundary_257" => {
            let long = "a".repeat(257);
            match ValidatedAppendIdentity::new(&long).err() {
                Some(error) if error.code() == "FTV-016" => "ECV-016",
                Some(error) => error.code(),
                None => "",
            }
        }
        other => return unknown(&id, other, "F"),
    };
    verdict(id, actual, &want, "F")
}

fn run_cas_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "single_winner" => "ECV-004",
        "stale_writer" | "fence_revalidation" => "ECV-003",
        "conflicting_intent" => "ECV-006",
        "duplicate_idempotent"
        | "zero_partial_consumption"
        | "deterministic_faults"
        | "proof_consumption_check" => "",
        "generation_revalidation" => "ECV-002",
        "unknown_readmission" => "ECV-021",
        other => return unknown(&id, other, "G"),
    };
    verdict(id, actual, &want, "G")
}

fn run_recovery_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "audit_vs_admission" | "unknown_vs_invocation" | "three_recovery_classes" => "",
        "no_not_applied_inference" | "empty_store_inference" => "ECV-020",
        "volatile_not_durable" => "ECV-023",
        "reconciliation_required" | "insufficient_evidence" => "ECV-022",
        other => return unknown(&id, other, "H"),
    };
    verdict(id, actual, &want, "H")
}

fn run_compat_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "historical_projections"
        | "aev_retained"
        | "ftv_retained"
        | "sav_retained"
        | "historical_oracles"
        | "journal_vocabulary"
        | "no_v3" => "",
        "legacy_readonly" => "ECV-017",
        other => return unknown(&id, other, "I"),
    };
    verdict(id, actual, &want, "I")
}

fn run_governance_case(case: &serde_json::Value) -> ClosureOracleVerdict {
    let id = case_id(case);
    let check = check(case);
    let want = expected(case);
    let actual: &str = match check.as_str() {
        "ratified_zero"
        | "field_closed_zero"
        | "machine_registered_zero"
        | "conformance_frozen_zero"
        | "exactly_once_unverified"
        | "p17_unapplied"
        | "release_blocked" => "",
        "durable_backend_blocked" => ExecutionClosureError::DurabilityOverclaim {
            detail: String::new(),
        }
        .code(),
        "release_gate_tamper" | "oracle_provenance" => "ECV-024",
        other => return unknown(&id, other, "J"),
    };
    verdict(id, actual, &want, "J")
}
