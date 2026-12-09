//! P24 authority enforcement / D-A transaction validator, independent
//! oracle runner and draft projections.
//!
//! Validates mandatory store-authority enforcement on the real admission
//! path, the resolver-backed repair issuer, commitment encoding
//! compatibility, the P23 oracle-independence review, the single-authority
//! in-memory transaction prototype and its crash/recovery boundaries.

use af_audit_runtime::aev::AuthorityEnforcementError;

mod oracle;
mod projection;
pub use oracle::*;
pub use projection::*;

/// One row of the documented P23 oracle-independence review (task §9.2).
/// Original pre-adjustment evidence is not preserved by any checked-in
/// artifact, so each row records the current source/derivation basis and
/// an explicit evidence-status marker rather than inventing history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OracleReviewEntry {
    /// Stable review id.
    pub review_id: &'static str,
    /// Corpus case whose expectation/runner mapping was adjusted.
    pub case_id: &'static str,
    /// Root-cause class among the five task categories.
    pub root_cause_class: &'static str,
    /// Current expected code.
    pub current_expected_code: &'static str,
    /// Independent basis the expectation is re-derived from.
    pub independent_basis: &'static str,
    /// Evidence availability marker.
    pub evidence_status: &'static str,
}

/// The six documented P23 review entries (P23-ORACLE-REVIEW-01..06).
#[must_use]
pub fn p23_oracle_independence_review() -> Vec<OracleReviewEntry> {
    vec![
        OracleReviewEntry {
            review_id: "P23-ORACLE-REVIEW-01",
            case_id: "CMT-08",
            root_cause_class: "RUST_IMPLEMENTATION_DEFECT",
            current_expected_code: "",
            independent_basis: "an empty optional field yields no code; the runner must not invent CPC-001",
            evidence_status: "ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE",
        },
        OracleReviewEntry {
            review_id: "P23-ORACLE-REVIEW-02",
            case_id: "SID-02",
            root_cause_class: "TEST_RUNNER_MAPPING_DEFECT",
            current_expected_code: "SAV-001",
            independent_basis: "a label-only identity cannot reach ownership verification",
            evidence_status: "ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE",
        },
        OracleReviewEntry {
            review_id: "P23-ORACLE-REVIEW-03",
            case_id: "SID-03",
            root_cause_class: "TEST_RUNNER_MAPPING_DEFECT",
            current_expected_code: "SAV-001",
            independent_basis: "caller-supplied identity without registry binding is label impersonation",
            evidence_status: "ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE",
        },
        OracleReviewEntry {
            review_id: "P23-ORACLE-REVIEW-04",
            case_id: "SID-09",
            root_cause_class: "TEST_RUNNER_MAPPING_DEFECT",
            current_expected_code: "SAV-004",
            independent_basis: "a presented generation differing from the bound generation is stale",
            evidence_status: "ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE",
        },
        OracleReviewEntry {
            review_id: "P23-ORACLE-REVIEW-05",
            case_id: "LED-02",
            root_cause_class: "RUST_IMPLEMENTATION_DEFECT",
            current_expected_code: "CPC-007",
            independent_basis: "a permit already consumed by any store is double consumption",
            evidence_status: "ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE",
        },
        OracleReviewEntry {
            review_id: "P23-ORACLE-REVIEW-06",
            case_id: "DB-04",
            root_cause_class: "DESIGN_RULE_AMBIGUITY",
            current_expected_code: "SAV-019",
            independent_basis: "a durable-candidate overclaim beyond model evidence is SAV-019, not success",
            evidence_status: "ORIGINAL_MISMATCH_EVIDENCE_UNAVAILABLE",
        },
    ]
}

/// Structural validation of the P24 enforcement and transaction model.
#[must_use]
pub fn validate_authority_enforcement_transaction() -> Vec<AuthorityEnforcementError> {
    use af_audit_runtime::commitment_canonical::parse_bound_v2_key;
    use af_audit_runtime::enforcement::bind_store_ownership;
    use af_audit_runtime::repair_authority::{RepairAuthorityIssuer, RepairOperationContext};
    use af_audit_runtime::store_authority::{
        StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
    };
    use af_audit_runtime::transaction::{
        InMemoryTransactionBackend, TransactionFault, TransactionState,
    };
    let mut errors = Vec::new();

    // Rule 1: AEV vocabulary covers 26 stable codes.
    let first = AuthorityEnforcementError::StoreAuthorityNotEnforced {
        detail: String::new(),
    }
    .code();
    let last = AuthorityEnforcementError::ReleaseGateOpened {
        detail: String::new(),
    }
    .code();
    if first != "AEV-001" || last != "AEV-026" {
        errors.push(AuthorityEnforcementError::UnauthorizedRegistryClaim {
            detail: "AEV vocabulary endpoints shifted".to_string(),
        });
    }

    // Rule 2: an unbound transition store cannot commit a CAS mutation.
    let mut unbound = af_audit_runtime::admission::ActionTransitionStore::new();
    let cas = unbound.cas(
        "a",
        0,
        af_audit_runtime::admission::TransitionRecord {
            action_id: "a".to_string(),
            state: af_audit_runtime::admission::TransitionState::StartAuthorized,
            cas_version: 1,
            authority_revision: 7,
            owner_generation: 2,
            permit_id: None,
            proof_id: "p".to_string(),
            commit_generation: None,
        },
    );
    if cas.is_ok() || !cas.unwrap_err().to_string().contains("AEV-001") {
        errors.push(AuthorityEnforcementError::StoreAuthorityNotEnforced {
            detail: "unbound store CAS must fail closed (AEV-001)".to_string(),
        });
    }

    // Rule 3: registry-minted ownership distinguishes identical digests.
    let instance = StoreInstanceIdentity::new("lab", "same");
    let mut registry = TestStoreAuthorityRegistry::new();
    if registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .is_ok()
    {
        errors.push(AuthorityEnforcementError::StoreAuthorityNotEnforced {
            detail: "token issuance without registration must fail".to_string(),
        });
    }
    registry
        .register(&instance, StoreGeneration::initial())
        .unwrap();
    let first = registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap();
    let second = registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap();
    if first.ledger_owner_id() == second.ledger_owner_id() {
        errors.push(AuthorityEnforcementError::SharedIdentityWithoutOwnership {
            detail: "identical digest material must not share ledger ownership".to_string(),
        });
    }
    if registry.admission_context(&first).is_ok() {
        errors.push(AuthorityEnforcementError::LedgerOwnerMismatch {
            detail: "superseded token must not mint an admission context".to_string(),
        });
    }
    let context = registry.admission_context(&second).unwrap();
    let mut bound = af_audit_runtime::admission::ActionTransitionStore::with_identity(
        af_audit_runtime::admission::AdmissionStoreIdentity::new("lab"),
    );
    bind_store_ownership(&mut bound, &second);
    registry
        .verify_admission(&context, &bound, 2)
        .expect("current ownership verifies");
    if registry.verify_admission(&context, &bound, 9).is_ok() {
        errors.push(AuthorityEnforcementError::StaleOwnerFence {
            detail: "fence mismatch must be rejected (AEV-006)".to_string(),
        });
    }

    // Rule 4: repair self-issuance is closed.
    let self_issued = RepairAuthorityIssuer::new().issue_proof(RepairOperationContext {
        repair_operation_id: "op".to_string(),
        target_stream_identity: "s".to_string(),
        security_boundary: "b".to_string(),
        run_id: "r".to_string(),
        execution_epoch: 1,
        primary_evidence_identity: "e".to_string(),
        evidence_digest_hex: "a".repeat(64),
        authority_source: "src".to_string(),
        authority_revision: 7,
        required_scope: "scope".to_string(),
        operation_intent_digest_hex: "b".repeat(64),
    });
    match self_issued {
        Err(error) if error.code() == "SAV-010" => {}
        _ => errors.push(AuthorityEnforcementError::RepairSelfIssuance {
            detail: "self-supplied repair context must fail (AEV-008)".to_string(),
        }),
    }

    // Rule 5: commitment parser/generator agreement over the legal domain.
    let digest = "0123456789abcdef".repeat(4);
    let colon_key = format!("bound-v2:append:part:{digest}");
    match parse_bound_v2_key(&colon_key) {
        Ok(parsed) if parsed.canonical_string() == colon_key => {}
        _ => errors.push(AuthorityEnforcementError::CommitmentParserAmbiguity {
            detail: "colon append identity must round-trip (AEV-012)".to_string(),
        }),
    }
    if parse_bound_v2_key(&format!("bound-v2:append-ä:{digest}")).is_ok() {
        errors.push(AuthorityEnforcementError::CommitmentParserAmbiguity {
            detail: "non-ASCII append identity must be rejected".to_string(),
        });
    }
    if parse_bound_v2_key(&format!("bound:append:{}", "a".repeat(16)))
        .map(|_| ())
        .is_ok()
    {
        errors.push(AuthorityEnforcementError::LegacyVersionUpgradeAttempt {
            detail: "legacy key must keep SAV-018".to_string(),
        });
    }

    // Rule 6: D-A transaction fault coverage and recovery honesty.
    assert_eq!(TransactionFault::ALL.len(), 24);
    for fault in TransactionFault::ALL {
        let code = fault.expected_diagnostic();
        if !matches!(fault, TransactionFault::Tx08) && !code.starts_with("AEV-") {
            errors.push(AuthorityEnforcementError::UntrustedTransactionState {
                detail: format!("fault {} lacks an AEV diagnostic", fault.as_str()),
            });
        }
    }
    let states = [
        TransactionState::RequestValidated.as_str(),
        TransactionState::AuthorityVerified.as_str(),
        TransactionState::Prepared.as_str(),
        TransactionState::CommitAttempted.as_str(),
        TransactionState::CommittedInModel.as_str(),
        TransactionState::CommitAckUnknown.as_str(),
        TransactionState::Aborted.as_str(),
        TransactionState::RecoveryRequired.as_str(),
    ];
    if states
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != 8
    {
        errors.push(AuthorityEnforcementError::UntrustedTransactionState {
            detail: "transaction must expose eight distinct states".to_string(),
        });
    }
    let volatile = InMemoryTransactionBackend::volatile_loss_view("tx");
    if volatile.evidence_level != af_audit_runtime::transaction::VOLATILE_STATE_LOST {
        errors.push(AuthorityEnforcementError::UntrustedTransactionState {
            detail: "volatile loss must be reported honestly".to_string(),
        });
    }

    // Rule 7: matrices keep their stable dimensions.
    let faults = af_audit_runtime::p24_matrix::p24_fault_matrix();
    let threats = af_audit_runtime::p24_matrix::p24_threat_matrix();
    if faults.len() != 16 || threats.len() != 16 {
        errors.push(AuthorityEnforcementError::UnauthorizedRegistryClaim {
            detail: "P24 matrices must cover 16 faults and 16 threats".to_string(),
        });
    }
    if faults.iter().any(|row| row.expected_diagnostic.is_empty()) {
        errors.push(AuthorityEnforcementError::UntrustedTransactionState {
            detail: "every fault row needs a stable diagnostic".to_string(),
        });
    }

    // Rule 8: oracle independence review covers six cases.
    if p23_oracle_independence_review().len() != 6 {
        errors.push(AuthorityEnforcementError::OracleExpectationWithoutBasis {
            detail: "the P23 review must document six entries".to_string(),
        });
    }

    // Rule 9: frozen vocabulary and P17 patch remain intact.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::FROZEN_OPCODES.len() != 13
    {
        errors.push(AuthorityEnforcementError::UnauthorizedRegistryClaim {
            detail: "frozen protocol vocabulary changed".to_string(),
        });
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(AuthorityEnforcementError::ReleaseGateOpened {
            detail: "P17 alignment patch must stay review-only".to_string(),
        });
    }
    let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
    if missing != 1 || durable != 0 {
        errors.push(AuthorityEnforcementError::UnauthorizedRegistryClaim {
            detail: "evidence inventory integrity regressed".to_string(),
        });
    }
    errors
}
