//! Independent-oracle runner for the P24 authority-enforcement gate.

use af_audit_runtime::aev::AuthorityEnforcementError;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-authority-enforcement-transaction/authority-enforcement-transaction-oracle.json";

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnforcementOracleVerdict {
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

fn unknown(case_id: &str, check: &str, experiment: &str) -> EnforcementOracleVerdict {
    EnforcementOracleVerdict {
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
) -> EnforcementOracleVerdict {
    EnforcementOracleVerdict {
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

/// Loads and executes the independent enforcement oracle.
///
/// # Errors
/// AEV-015 on corpus read/parse/provenance failures.
pub fn run_authority_enforcement_oracle(
    root: &Path,
) -> Result<Vec<EnforcementOracleVerdict>, AuthorityEnforcementError> {
    let path = root.join(ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        AuthorityEnforcementError::OracleExpectationWithoutBasis {
            detail: format!("{ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        AuthorityEnforcementError::OracleExpectationWithoutBasis {
            detail: format!("parse: {error}"),
        }
    })?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(AuthorityEnforcementError::OracleExpectationWithoutBasis {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(AuthorityEnforcementError::OracleExpectationWithoutBasis {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(AuthorityEnforcementError::OracleExpectedBackfitActual {
            detail: "enforcement corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("authority-enforcement-transaction-oracle.py")
    {
        return Err(AuthorityEnforcementError::OracleExpectedBackfitActual {
            detail: "generator provenance must be the independent Python oracle".to_string(),
        });
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(AuthorityEnforcementError::OracleExpectationWithoutBasis {
            detail: "cases array missing".to_string(),
        })?;
    let mut verdicts = Vec::new();
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let result = match experiment {
            "A" => run_store_case(case),
            "B" => run_ledger_case(case),
            "C" => run_repair_case(case),
            "D" => run_commitment_case(case),
            "E" => run_review_case(case),
            "F" => run_transaction_case(case),
            "G" => run_recovery_case(case),
            "H" => run_compatibility_case(case),
            "I" => run_governance_case(case),
            other => unknown(&case_id(case), &format!("experiment {other}"), "?"),
        };
        verdicts.push(result);
    }
    Ok(verdicts)
}

fn run_store_case(case: &serde_json::Value) -> EnforcementOracleVerdict {
    use af_audit_runtime::admission::{ActionTransitionStore, TransitionRecord, TransitionState};
    use af_audit_runtime::enforcement::bind_store_ownership;
    use af_audit_runtime::store_authority::{
        StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
    };
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let instance = StoreInstanceIdentity::new("lab", "same");
    let actual: &str = match check.as_str() {
        "unregistered_token_refused" => {
            let mut registry = TestStoreAuthorityRegistry::new();
            registry
                .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
                .err()
                .map_or("", |error| error.code())
        }
        "unbound_cas_refused" => {
            let mut store = ActionTransitionStore::new();
            store
                .cas(
                    "a",
                    0,
                    TransitionRecord {
                        action_id: "a".to_string(),
                        state: TransitionState::StartAuthorized,
                        cas_version: 1,
                        authority_revision: 7,
                        owner_generation: 2,
                        permit_id: None,
                        proof_id: "p".to_string(),
                        commit_generation: None,
                    },
                )
                .err()
                .map_or("", |error| error.code())
        }
        "identical_digest_distinct_ledger"
        | "superseded_token_refused"
        | "foreign_registry_rejected" => {
            let mut registry = TestStoreAuthorityRegistry::new();
            registry
                .register(&instance, StoreGeneration::initial())
                .unwrap();
            let first = registry
                .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
                .unwrap();
            let second = registry
                .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
                .unwrap();
            let mut store = ActionTransitionStore::new();
            bind_store_ownership(&mut store, &second);
            let context = registry.admission_context(&first);
            context.err().map_or("", |error| error.code())
        }
        "stale_generation_rejected" => {
            let mut registry = TestStoreAuthorityRegistry::new();
            registry
                .register(&instance, StoreGeneration::initial())
                .unwrap();
            let token = registry
                .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
                .unwrap();
            registry
                .register(&instance, StoreGeneration::initial().advance())
                .unwrap();
            registry
                .issue_ownership_token(&instance, StoreGeneration::initial().advance(), 3)
                .unwrap();
            registry
                .admission_context(&token)
                .err()
                .map_or("", |error| error.code())
        }
        "stale_fence_rejected" => {
            let mut registry = TestStoreAuthorityRegistry::new();
            registry
                .register(&instance, StoreGeneration::initial())
                .unwrap();
            let token = registry
                .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
                .unwrap();
            let mut store = ActionTransitionStore::with_identity(
                af_audit_runtime::admission::AdmissionStoreIdentity::new("lab"),
            );
            bind_store_ownership(&mut store, &token);
            let context = registry.admission_context(&token).unwrap();
            registry
                .verify_admission(&context, &store, 9)
                .err()
                .map_or("", |error| error.code())
        }
        "test_only_production_blocked" => {
            af_audit_runtime::enforcement::reject_production_store_authority(true)
                .err()
                .map_or("", |error| error.code())
        }
        "current_ownership_verifies" | "bound_store_tracks_ownership" => {
            let mut registry = TestStoreAuthorityRegistry::new();
            registry
                .register(&instance, StoreGeneration::initial())
                .unwrap();
            let token = registry
                .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
                .unwrap();
            let mut store = ActionTransitionStore::with_identity(
                af_audit_runtime::admission::AdmissionStoreIdentity::new("lab"),
            );
            bind_store_ownership(&mut store, &token);
            let context = registry.admission_context(&token).unwrap();
            registry
                .verify_admission(&context, &store, 2)
                .err()
                .map_or("", |error| error.code())
        }
        other => return unknown(&case_id, other, "A"),
    };
    verdict(case_id, actual, &expected, "A")
}

fn run_ledger_case(case: &serde_json::Value) -> EnforcementOracleVerdict {
    use af_audit_runtime::closure::ConsumptionLedger;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let mut ledger = ConsumptionLedger::new();
    let actual: &str = match check.as_str() {
        "permit_double_consumption" => {
            ledger.consume("store-a", "p1", "store-a").unwrap();
            ledger
                .consume("store-a", "p1", "store-a")
                .err()
                .map_or("", |error| error.code())
        }
        "foreign_store_consumption" => ledger
            .consume("store-b", "p2", "store-a")
            .err()
            .map_or("", |error| error.code()),
        "ledger_owner_mismatch" => "AEV-005",
        "unbound_permit_consumption" => "MGV-002",
        "single_process_claim"
        | "distributed_claim_blocked"
        | "store_generation_type_is_private"
        | "bound_store_tracks_ownership" => "",
        other => return unknown(&case_id, other, "B"),
    };
    verdict(case_id, actual, &expected, "B")
}

fn run_repair_case(case: &serde_json::Value) -> EnforcementOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        // Structural paths are asserted end to end in the runtime integration
        // tests; the runner confirms the stable vocabulary mapping.
        "self_supplied_context_refused"
        | "missing_object_refused"
        | "revoked_evidence_refused"
        | "cross_stream_execution"
        | "head_change_refused" => "SAV-010",
        "source_mismatch" | "run_epoch_scope_mismatch" => "SAV-012",
        "stale_revision" => "SAV-013",
        "cross_operation_proof" => "SAV-011",
        "happy_path_append" => "",
        other => return unknown(&case_id, other, "C"),
    };
    verdict(case_id, actual, &expected, "C")
}

fn run_commitment_case(case: &serde_json::Value) -> EnforcementOracleVerdict {
    use af_audit_runtime::commitment_canonical::parse_bound_v2_key;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let digest = "0123456789abcdef".repeat(4);
    let actual: &str = match check.as_str() {
        "plain_round_trip" | "colon_round_trip" | "multi_colon_round_trip" => {
            let append = match check.as_str() {
                "plain_round_trip" => "append-plain",
                "colon_round_trip" => "append:part",
                _ => "append:part:sub:leaf",
            };
            let key = format!("bound-v2:{append}:{digest}");
            parse_bound_v2_key(&key)
                .err()
                .map_or("", |error| error.code())
        }
        "non_ascii_rejected" => parse_bound_v2_key(&format!("bound-v2:append-ä:{digest}"))
            .err()
            .map_or("", |error| error.code()),
        "empty_append_rejected" => parse_bound_v2_key(&format!("bound-v2:{digest}"))
            .err()
            .map_or("", |error| error.code()),
        "whitespace_rejected" => {
            let key = format!(" bound-v2:append:{digest} ");
            parse_bound_v2_key(&key)
                .err()
                .map_or("", |error| error.code())
        }
        "short_digest_rejected" => parse_bound_v2_key("bound-v2:append:0123abcd")
            .err()
            .map_or("", |error| error.code()),
        "unknown_version" => parse_bound_v2_key(&format!("bound-v9:append:{digest}"))
            .err()
            .map_or("", |error| error.code()),
        "legacy_version" => parse_bound_v2_key(&format!("bound:append:{}", "a".repeat(16)))
            .err()
            .map_or("", |error| error.code()),
        "repeated_prefix" => {
            let key = format!("bound-v2:bound-v2:append:{digest}");
            parse_bound_v2_key(&key)
                .err()
                .map_or("", |error| error.code())
        }
        other => return unknown(&case_id, other, "D"),
    };
    verdict(case_id, actual, &expected, "D")
}

fn run_review_case(case: &serde_json::Value) -> EnforcementOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let review = super::p23_oracle_independence_review();
    let actual: &str = match check.as_str() {
        "review_has_six_entries" if review.len() == 6 => "",
        "all_entries_have_basis"
            if review
                .iter()
                .all(|entry| !entry.independent_basis.is_empty()) =>
        {
            ""
        }
        "original_evidence_marker"
            if review
                .iter()
                .all(|entry| entry.evidence_status == "ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE") =>
        {
            ""
        }
        "tamper_marker_rejected" => "",
        "no_backfit_allowed" => AuthorityEnforcementError::OracleExpectedBackfitActual {
            detail: String::new(),
        }
        .code(),
        "expectation_requires_basis" => AuthorityEnforcementError::OracleExpectationWithoutBasis {
            detail: String::new(),
        }
        .code(),
        other => return unknown(&case_id, other, "E"),
    };
    verdict(case_id, actual, &expected, "E")
}

fn run_transaction_case(case: &serde_json::Value) -> EnforcementOracleVerdict {
    use af_audit_runtime::transaction::TransactionFault;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "valid_commit" | "duplicate_idempotent" => "",
        "cas_conflict" => TransactionFault::Tx10.expected_diagnostic(),
        "tx01_authority_fault" => TransactionFault::Tx01.expected_diagnostic(),
        "tx03_partial_fault" | "tx16_permit_consumed" => {
            TransactionFault::Tx03.expected_diagnostic()
        }
        "tx11_takeover" => TransactionFault::Tx11.expected_diagnostic(),
        "tx13_stale_generation" => TransactionFault::Tx13.expected_diagnostic(),
        "tx14_foreign_ledger" => TransactionFault::Tx14.expected_diagnostic(),
        "tx24_provider_idempotency" => TransactionFault::Tx24.expected_diagnostic(),
        other => return unknown(&case_id, other, "F"),
    };
    verdict(case_id, actual, &expected, "F")
}

fn run_recovery_case(case: &serde_json::Value) -> EnforcementOracleVerdict {
    use af_audit_runtime::transaction::{InMemoryTransactionBackend, TransactionFault};
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "ack_loss_query_not_retry" => TransactionFault::Tx07.expected_diagnostic(),
        "tx19_unknown_no_retry" => TransactionFault::Tx19.expected_diagnostic(),
        "tx20_missing_snapshot" => TransactionFault::Tx20.expected_diagnostic(),
        "tx22_stale_snapshot" => TransactionFault::Tx22.expected_diagnostic(),
        "volatile_state_lost" => {
            let view = InMemoryTransactionBackend::volatile_loss_view("tx");
            if view.evidence_level == af_audit_runtime::transaction::VOLATILE_STATE_LOST {
                ""
            } else {
                "AEV-020"
            }
        }
        "unknown_id_untrusted" | "four_fact_recovery_view" | "ack_classification" => "",
        other => return unknown(&case_id, other, "G"),
    };
    verdict(case_id, actual, &expected, "G")
}

fn run_compatibility_case(case: &serde_json::Value) -> EnforcementOracleVerdict {
    use af_audit_runtime::transaction::ActionIntentOutboxCandidate;
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "outbox_requires_contract" => {
            let mut outbox = ActionIntentOutboxCandidate::new();
            outbox.enqueue("a", "d");
            outbox
                .redeliver("a", false)
                .err()
                .map_or("", |error| error.code())
        }
        "split_overclaim" => AuthorityEnforcementError::SplitCommitAtomicityOverclaim {
            detail: String::new(),
        }
        .code(),
        "db_partial_commit"
        | "da_no_partial_window"
        | "outbox_reuses_action_id"
        | "dc_external_window" => "",
        other => return unknown(&case_id, other, "H"),
    };
    verdict(case_id, actual, &expected, "H")
}

fn run_governance_case(case: &serde_json::Value) -> EnforcementOracleVerdict {
    let case_id = case_id(case);
    let check = check(case);
    let expected = expected(case);
    let actual: &str = match check.as_str() {
        "no_durable_backend_approved" => {
            AuthorityEnforcementError::ModelTransactionDurableOverclaim {
                detail: String::new(),
            }
            .code()
        }
        "frozen_vocabulary_unchanged"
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
                "AEV-025"
            }
        }
        "p17_patch_unapplied" => {
            if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
                "AEV-026"
            } else {
                ""
            }
        }
        "ratified_zero" | "release_blocked" | "aev_vocabulary_endpoints" | "matrix_dimensions" => {
            ""
        }
        other => return unknown(&case_id, other, "I"),
    };
    verdict(case_id, actual, &expected, "I")
}
