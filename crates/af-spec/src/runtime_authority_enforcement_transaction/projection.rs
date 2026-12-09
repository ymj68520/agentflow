//! Read-only draft projections for the P24 authority-enforcement gate.

use af_audit_runtime::aev::AuthorityEnforcementError;
use af_audit_runtime::transaction::TransactionFault;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.authority-enforcement-transaction/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P23",
            "directory": "docs/implementation/drafts/runtime-store-authority-durable-preflight",
            "draft_version": "P24 enforcement over P23 provenance",
            "semantic_difference": "mandatory registry ownership, resolver-backed repair issuer, commitment colon compatibility, D-A model transaction",
            "security_rationale": "identity digest is not ownership; self-supplied repair context is not authority; model transaction is not durable production",
            "compatibility_impact": "issue_proof closed behind resolver; unbound transition stores reject CAS; parser splits at the last colon",
            "evidence_level": "MODEL_VERIFIED",
            "approval_status": "INTERNAL_DRAFT"
        }
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

/// Export `store-enforcement`.
#[must_use]
pub fn store_enforcement_json() -> String {
    let mut projection = base("Mandatory store-authority enforcement");
    projection["sealed_types"] = serde_json::json!([
        "StoreOwnershipToken",
        "VerifiedStoreOwnershipContext",
        "StoreOwnershipBindingView"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "not_enforced": "AEV-001",
        "shared_identity_without_ownership": "AEV-002",
        "stale_generation": "AEV-004",
        "ledger_owner_mismatch": "AEV-005",
        "stale_fence": "AEV-006",
        "test_only_overreach": "AEV-007"
    });
    projection["supported_claim"] =
        serde_json::json!("SINGLE_PROCESS_STORE_OWNED_CONSUMPTION_VERIFIED");
    projection["production_status"] = serde_json::json!("PRODUCTION_STORE_AUTHORITY_BLOCKED");
    render(&projection)
}

/// Export `repair-issuer-provenance`.
#[must_use]
pub fn repair_issuer_provenance_json() -> String {
    let mut projection = base("Resolver-backed repair issuer provenance");
    projection["issuance_stages"] = serde_json::json!([
        "REFERENCE_WELL_FORMED",
        "OBJECT_RESOLVED",
        "AUTHORITY_CONTEXT_VERIFIED",
        "REPAIR_OPERATION_AUTHORIZED"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "self_issuance": "AEV-008",
        "evidence_not_authoritative": "AEV-009",
        "operation_mismatch": "AEV-010",
        "invalidated_before_execution": "AEV-011"
    });
    projection["execution_guards"] = serde_json::json!([
        "stream identity",
        "proof single-use registry",
        "head precondition",
        "snapshot re-resolution",
        "evidence identity/digest",
        "authority revision"
    ]);
    render(&projection)
}

/// Export `commitment-compatibility`.
#[must_use]
pub fn commitment_compatibility_json() -> String {
    let mut projection = base("Commitment encoding compatibility (K-B)");
    projection["canonical_format"] =
        serde_json::json!("bound-v2:<append-identity>:<64-lowercase-hex>");
    projection["parse_boundary"] = serde_json::json!("last colon; fixed-width 64-hex tail");
    projection["append_identity_domain"] = serde_json::json!({
        "min_bytes": 1,
        "max_bytes": af_audit_runtime::commitment_canonical::MAX_APPEND_IDENTITY_BYTES,
        "charset": "printable ASCII 0x21..=0x7E; interior colons legal",
        "non_ascii": "rejected SAV-016"
    });
    projection["v3_decision"] = serde_json::json!({
        "introduced": false,
        "rationale": "the fixed-width tail makes V2 unambiguous within the legal domain"
    });
    projection["rejection_codes"] = serde_json::json!({
        "non_canonical": "SAV-016",
        "unknown_version": "SAV-017",
        "legacy_authorization": "SAV-018",
        "parser_ambiguity_guard": "AEV-012",
        "round_trip_guard": "AEV-013"
    });
    render(&projection)
}

/// Export `oracle-independence`.
#[must_use]
pub fn oracle_independence_json() -> String {
    let review = super::p23_oracle_independence_review();
    let rows: Vec<serde_json::Value> = review
        .iter()
        .map(|entry| {
            serde_json::json!({
                "review_id": entry.review_id,
                "case_id": entry.case_id,
                "root_cause_class": entry.root_cause_class,
                "current_expected_code": entry.current_expected_code,
                "independent_basis": entry.independent_basis,
                "evidence_status": entry.evidence_status
            })
        })
        .collect();
    let mut projection = base("P23 oracle independence review");
    projection["review_entries"] = serde_json::Value::Array(rows);
    projection["root_cause_classes"] = serde_json::json!([
        "RUST_IMPLEMENTATION_DEFECT",
        "ORACLE_EXPECTATION_DEFECT",
        "TEST_RUNNER_MAPPING_DEFECT",
        "DESIGN_RULE_AMBIGUITY",
        "INSUFFICIENT_EVIDENCE"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "expectation_without_basis": "AEV-015",
        "expected_backfit_actual": "AEV-016"
    });
    render(&projection)
}

/// Export `transaction-model`.
#[must_use]
pub fn transaction_model_json() -> String {
    let states = [
        af_audit_runtime::transaction::TransactionState::RequestValidated,
        af_audit_runtime::transaction::TransactionState::AuthorityVerified,
        af_audit_runtime::transaction::TransactionState::Prepared,
        af_audit_runtime::transaction::TransactionState::CommitAttempted,
        af_audit_runtime::transaction::TransactionState::CommittedInModel,
        af_audit_runtime::transaction::TransactionState::CommitAckUnknown,
        af_audit_runtime::transaction::TransactionState::Aborted,
        af_audit_runtime::transaction::TransactionState::RecoveryRequired,
    ];
    let faults: Vec<serde_json::Value> = TransactionFault::ALL
        .iter()
        .map(|fault| {
            serde_json::json!({
                "fault": fault.as_str(),
                "expected_diagnostic": fault.expected_diagnostic()
            })
        })
        .collect();
    let mut projection = base("D-A single-authority model transaction");
    projection["transaction_states"] = serde_json::json!(
        states
            .iter()
            .map(|state| state.as_str())
            .collect::<Vec<_>>()
    );
    projection["fault_points"] = serde_json::Value::Array(faults);
    projection["atomic_state_set"] = serde_json::json!([
        "proof consumption record",
        "permit consumption record",
        "admission state",
        "action start intent",
        "CAS revision",
        "owner fence"
    ]);
    projection["evidence_level"] =
        serde_json::json!(af_audit_runtime::transaction::DA_SINGLE_AUTHORITY_TRANSACTION_MODEL);
    render(&projection)
}

/// Export `crash-recovery`.
#[must_use]
pub fn crash_recovery_json() -> String {
    let mut projection = base("Crash and ACK-loss recovery boundaries");
    projection["ack_loss_code"] = serde_json::json!("AEV-019");
    projection["untrusted_state_code"] = serde_json::json!("AEV-020");
    projection["unknown_auto_retry_code"] = serde_json::json!("AEV-021");
    projection["volatile_loss_marker"] =
        serde_json::json!(af_audit_runtime::transaction::VOLATILE_STATE_LOST);
    projection["test_snapshot_marker"] =
        serde_json::json!(af_audit_runtime::transaction::TEST_ONLY_RECOVERY_SNAPSHOT);
    projection["rule"] = serde_json::json!(
        "commit ACK loss is queried by transaction id; it is never re-executed or downgraded to not-applied"
    );
    render(&projection)
}

/// Export `db-dc-compatibility`.
#[must_use]
pub fn db_dc_compatibility_json() -> String {
    let mut projection = base("D-B split-store and D-C outbox compatibility");
    projection["db_markers"] =
        serde_json::json!(af_audit_runtime::transaction::db_partial_commit_markers());
    projection["split_overclaim_code"] = serde_json::json!("AEV-022");
    projection["provider_idempotency_code"] = serde_json::json!("AEV-023");
    projection["outbox_rules"] = serde_json::json!([
        "not a canonical journal",
        "issues no grant",
        "redelivery reuses the logical action id",
        "redelivery blocked without a provider idempotency contract"
    ]);
    render(&projection)
}

/// Export `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P24 approval readiness");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["allowed_claims"] = serde_json::json!([
        "STORE_AUTHORITY_ENFORCEMENT_MODEL_VERIFIED",
        "LEDGER_OWNER_INTEGRATION_VERIFIED",
        "REPAIR_ISSUER_PROVENANCE_MODEL_VERIFIED",
        "COMMITMENT_COMPATIBILITY_VERIFIED",
        "ORACLE_INDEPENDENCE_REVIEWED",
        "DA_SINGLE_AUTHORITY_TRANSACTION_MODEL_VERIFIED",
        "DA_CRASH_RECOVERY_INVARIANTS_VERIFIED",
        "RELEASE_SECURITY_SURFACE_TESTED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_STORE_AUTHORITY_VERIFIED",
        "PRODUCTION_DURABLE_LEDGER_VERIFIED",
        "DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED",
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    projection["vocabulary_range"] = serde_json::json!({
        "first": AuthorityEnforcementError::StoreAuthorityNotEnforced { detail: String::new() }.code(),
        "last": AuthorityEnforcementError::ReleaseGateOpened { detail: String::new() }.code()
    });
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}
