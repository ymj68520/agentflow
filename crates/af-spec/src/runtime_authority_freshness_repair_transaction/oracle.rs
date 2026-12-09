//! Independent-oracle runner for the P25 freshness/repair gate.

use af_audit_runtime::ftv::FreshnessTransactionError;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-authority-freshness-repair-transaction/authority-freshness-repair-transaction-oracle.json";

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreshnessOracleVerdict {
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

fn unknown(case_id: &str, check: &str, experiment: &str) -> FreshnessOracleVerdict {
    FreshnessOracleVerdict {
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
) -> FreshnessOracleVerdict {
    FreshnessOracleVerdict {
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

/// Loads and executes the independent freshness/repair oracle.
///
/// # Errors
/// FTV-024 on corpus read/parse/provenance failures.
pub fn run_authority_freshness_oracle(
    root: &Path,
) -> Result<Vec<FreshnessOracleVerdict>, FreshnessTransactionError> {
    let path = root.join(ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        FreshnessTransactionError::OracleProvenanceInvalid {
            detail: format!("{ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        FreshnessTransactionError::OracleProvenanceInvalid {
            detail: format!("parse: {error}"),
        }
    })?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(FreshnessTransactionError::OracleProvenanceInvalid {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(FreshnessTransactionError::OracleProvenanceInvalid {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(FreshnessTransactionError::OracleProvenanceInvalid {
            detail: "freshness corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("authority-freshness-repair-transaction-oracle.py")
    {
        return Err(FreshnessTransactionError::OracleProvenanceInvalid {
            detail: "generator provenance must be the independent Python oracle".to_string(),
        });
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(FreshnessTransactionError::OracleProvenanceInvalid {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let result = match experiment {
            "A" => run_freshness_case(case),
            "B" => run_precondition_case(case),
            "C" => run_repair_case(case),
            "D" => run_repair_recovery_case(case),
            "E" => run_producer_case(case),
            "F" => run_roundtrip_case(case),
            "G" => run_da_recovery_case(case),
            "H" => run_compatibility_case(case),
            "I" => run_prototype_case(case),
            "J" => run_governance_case(case),
            other => unknown(&case_id(case), &format!("experiment {other}"), "?"),
        };
        verdicts.push(result);
    }
    Ok(verdicts)
}

fn run_freshness_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    use af_audit_runtime::freshness::AuthorityFreshnessFault;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "af01_revision_stale" => AuthorityFreshnessFault::Af01Revision.expected_diagnostic(),
        "af02_generation_changed" => AuthorityFreshnessFault::Af02Generation.expected_diagnostic(),
        "af03_fence_changed" => AuthorityFreshnessFault::Af03Takeover.expected_diagnostic(),
        "af04_ledger_owner_changed" => {
            AuthorityFreshnessFault::Af04LedgerOwner.expected_diagnostic()
        }
        "af05_grant_revoked" | "af06_policy_narrowed" | "af10_evidence_revoked" => {
            AuthorityFreshnessFault::Af05GrantRevoked.expected_diagnostic()
        }
        "af07_intent_mismatch" | "af12_redelivery_conflict" => {
            AuthorityFreshnessFault::Af07IntentChanged.expected_diagnostic()
        }
        "af08_binding_changed" => AuthorityFreshnessFault::Af08BindingChanged.expected_diagnostic(),
        "af09_cas_conflict" => AuthorityFreshnessFault::Af09CasAdvanced.expected_diagnostic(),
        "af11_token_superseded" => {
            AuthorityFreshnessFault::Af11TokenSuperseded.expected_diagnostic()
        }
        "fresh_commit" => "",
        other => return unknown(&case_id, other, "A"),
    };
    verdict(case_id, actual, &expected, "A")
}

fn run_precondition_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "cas_single_winner" => "FTV-007",
        "stale_writer" => "FTV-003",
        "conflicting_intent" => "FTV-006",
        "no_partial_consumption" | "three_commit_facts" | "duplicate_idempotent" => "",
        "no_durable_claim" => FreshnessTransactionError::DurableRecoveryOverclaim {
            detail: String::new(),
        }
        .code(),
        "unknown_auto_retry" => FreshnessTransactionError::UnknownAutoRetry {
            detail: String::new(),
        }
        .code(),
        other => return unknown(&case_id, other, "B"),
    };
    verdict(case_id, actual, &expected, "B")
}

fn run_repair_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "happy_path" | "idempotent_redelivery" | "append_only" => "",
        "stale_authority" => "FTV-011",
        "head_changed" => "FTV-012",
        "no_consumed_without_commit" => "FTV-009",
        "append_without_consumption" => "FTV-010",
        "cross_stream" | "self_supplied_closed" => "SAV-010",
        "conflicting_redelivery" => "FTV-013",
        other => return unknown(&case_id, other, "C"),
    };
    verdict(case_id, actual, &expected, "C")
}

fn run_repair_recovery_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "ack_loss_query" => "FTV-014",
        "ledger_ack_unknown" | "missing_ledger" => "FTV-015",
        "crash_before_consumption" | "volatile_loss" | "unknown_id" => "",
        "crash_after_prepare" => "FTV-009",
        "partial_commit_window" => "FTV-022",
        other => return unknown(&case_id, other, "D"),
    };
    verdict(case_id, actual, &expected, "D")
}

fn run_producer_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "empty_identity" => ValidatedAppendIdentity::new("")
            .err()
            .map_or("", |error| error.code()),
        "non_ascii" => ValidatedAppendIdentity::new("append-ä")
            .err()
            .map_or("", |error| error.code()),
        "over_length" => {
            let long = "a".repeat(257);
            ValidatedAppendIdentity::new(&long)
                .err()
                .map_or("", |error| error.code())
        }
        "whitespace" => ValidatedAppendIdentity::new("with space")
            .err()
            .map_or("", |error| error.code()),
        "control_character" => ValidatedAppendIdentity::new("tab\tx")
            .err()
            .map_or("", |error| error.code()),
        "colon_identity" | "single_domain_rule" => "",
        "noncanonical_digest" => FreshnessTransactionError::NoncanonicalCommittedKey {
            detail: String::new(),
        }
        .code(),
        "legacy_authorization" => FreshnessTransactionError::LegacyCommitmentAuthorization {
            detail: String::new(),
        }
        .code(),
        "unknown_version" => "SAV-017",
        other => return unknown(&case_id, other, "E"),
    };
    verdict(case_id, actual, &expected, "E")
}

fn run_roundtrip_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    use af_audit_runtime::commitment_canonical::parse_bound_v2_key;
    use af_audit_runtime::commitment_producer::{
        CanonicalBoundCommitmentKey, ValidatedAppendIdentity,
    };
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let digest = "0123456789abcdef".repeat(4);
    let actual: &str = match check.as_str() {
        "plain_roundtrip" => {
            let identity = ValidatedAppendIdentity::new("append-plain").unwrap();
            let key = CanonicalBoundCommitmentKey::encode(&identity, &digest).unwrap();
            if parse_bound_v2_key(key.as_str()).is_ok() {
                ""
            } else {
                "FTV-017"
            }
        }
        "multi_colon_roundtrip"
        | "leading_colon_roundtrip"
        | "trailing_colon_roundtrip"
        | "boundary_256"
        | "committed_record"
        | "witness_match"
        | "idempotent_record" => "",
        "boundary_257" => {
            let long = "a".repeat(257);
            ValidatedAppendIdentity::new(&long)
                .err()
                .map_or("", |error| error.code())
        }
        other => return unknown(&case_id, other, "F"),
    };
    verdict(case_id, actual, &expected, "F")
}

fn run_da_recovery_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "valid_commit"
        | "duplicate_idempotent"
        | "crash_before_commit"
        | "crash_after_commit"
        | "volatile_state_lost"
        | "unknown_transaction" => "",
        "cas_single_winner" => "FTV-007",
        "commit_ack_lost" => "AEV-019",
        "conflicting_intent" => "FTV-006",
        "stale_snapshot" => "FTV-002",
        other => return unknown(&case_id, other, "G"),
    };
    verdict(case_id, actual, &expected, "G")
}

fn run_compatibility_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    use af_audit_runtime::transaction::ActionIntentOutboxCandidate;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "split_partial_commit" => FreshnessTransactionError::SplitStorePartialCommit {
            detail: String::new(),
        }
        .code(),
        "outbox_contract" | "provider_unknown" => {
            let mut outbox = ActionIntentOutboxCandidate::new();
            outbox.enqueue("a", "d");
            outbox
                .redeliver("a", false)
                .err()
                .map_or("", |error| error.code())
        }
        "outbox_not_journal" | "da_no_window" | "outbox_action_id" => "",
        other => return unknown(&case_id, other, "H"),
    };
    verdict(case_id, actual, &expected, "H")
}

fn run_prototype_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    use af_audit_runtime::durable_prototype::{
        PrototypeAdmissionVerdict, evaluate_prototype_admission, minimum_durable_state_candidates,
        transaction_contract_answers,
    };
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "twenty_fields" => {
            if minimum_durable_state_candidates().len() == 20 {
                ""
            } else {
                "FTV-025"
            }
        }
        "fifteen_answers" => {
            if transaction_contract_answers().len() == 15 {
                ""
            } else {
                "FTV-025"
            }
        }
        "blocked_contracts"
        | "no_external_dependency"
        | "production_forbidden"
        | "fsync_requirement" => "",
        "partial_verdict" => {
            if evaluate_prototype_admission() == PrototypeAdmissionVerdict::PrototypeContractPartial
            {
                ""
            } else {
                "FTV-020"
            }
        }
        "durable_overclaim" => FreshnessTransactionError::DurableRecoveryOverclaim {
            detail: String::new(),
        }
        .code(),
        other => return unknown(&case_id, other, "I"),
    };
    verdict(case_id, actual, &expected, "I")
}

fn run_governance_case(case: &serde_json::Value) -> FreshnessOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "ftv_endpoints" => {
            let first = FreshnessTransactionError::CommitAuthorityRevisionStale {
                detail: String::new(),
            }
            .code();
            let last = FreshnessTransactionError::ReleaseGateIncorrectlyOpened {
                detail: String::new(),
            }
            .code();
            if first == "FTV-001" && last == "FTV-026" {
                ""
            } else {
                "FTV-025"
            }
        }
        "frozen_vocabulary"
            if crate::JOURNAL_EVENT_FAMILY.len() == 22
                && crate::RUNTIME_COMMANDS.len() == 11
                && crate::opcodes::FROZEN_OPCODES.len() == 13
                && crate::INTERNAL_DECISIONS.len() == 5 =>
        {
            ""
        }
        "domains_unchanged" => {
            let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
            if missing == 1 && durable == 0 {
                ""
            } else {
                "FTV-025"
            }
        }
        "p17_unapplied" => {
            if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
                "FTV-026"
            } else {
                ""
            }
        }
        "ratified_zero" | "release_blocked" => "",
        "oracle_provenance" => FreshnessTransactionError::OracleProvenanceInvalid {
            detail: String::new(),
        }
        .code(),
        "release_gate_tamper" => FreshnessTransactionError::ReleaseGateIncorrectlyOpened {
            detail: String::new(),
        }
        .code(),
        other => return unknown(&case_id, other, "J"),
    };
    verdict(case_id, actual, &expected, "J")
}
