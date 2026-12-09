//! Read-only draft projections for the P25 freshness/repair gate.

use af_audit_runtime::ftv::FreshnessTransactionError;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.authority-freshness-repair-transaction/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P24",
            "directory": "docs/implementation/drafts/runtime-authority-enforcement-transaction",
            "draft_version": "P25 freshness over P24 enforcement",
            "semantic_difference": "commit-time revalidation, transactional repair, producer-validated commitment keys, durable prototype contract",
            "security_rationale": "prepare evidence cannot authorize a later commit; repair consumption and append commit together; model never implies durability",
            "compatibility_impact": "additive FTV vocabulary; unvalidated String binding constructor retained for migration",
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

/// Export `authority-freshness`.
#[must_use]
pub fn authority_freshness_json() -> String {
    let mut projection = base("Commit-time authority freshness");
    projection["sealed_types"] = serde_json::json!([
        "CommitAuthorityExpectation",
        "AuthorityVersionSnapshot",
        "CommitFreshnessVerdict",
        "CommitAuthorityGuard"
    ]);
    projection["commit_facts"] = serde_json::json!([
        "PREPARE_AUTHORITY_VERIFIED",
        "COMMIT_AUTHORITY_VERIFIED",
        "COMMIT_STATE_COMMITTED_IN_MODEL"
    ]);
    projection["af_faults"] = serde_json::json!([
        {"fault": "AF-01", "diagnostic": "FTV-001"},
        {"fault": "AF-02", "diagnostic": "FTV-002"},
        {"fault": "AF-03", "diagnostic": "FTV-003"},
        {"fault": "AF-04", "diagnostic": "FTV-004"},
        {"fault": "AF-05", "diagnostic": "FTV-005"},
        {"fault": "AF-07", "diagnostic": "FTV-006"},
        {"fault": "AF-09", "diagnostic": "FTV-007"},
        {"fault": "AF-11", "diagnostic": "FTV-008"},
        {"fault": "AF-12", "diagnostic": "FTV-006"}
    ]);
    render(&projection)
}

/// Export `commit-preconditions`.
#[must_use]
pub fn commit_preconditions_json() -> String {
    let mut projection = base("Single controlled commit preconditions");
    projection["atomic_state_set"] = serde_json::json!([
        "proof consumption",
        "permit consumption",
        "admission state",
        "action start intent",
        "CAS revision",
        "owner fence / store generation",
        "authority revision"
    ]);
    projection["failure_semantics"] = serde_json::json!([
        "no permit consumed",
        "no proof consumed",
        "no admission advanced",
        "no start intent",
        "UNKNOWN preserved",
        "journal untouched"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "cas_conflict": "FTV-007",
        "fence_changed": "FTV-003",
        "intent_mismatch": "FTV-006",
        "durable_overclaim": "FTV-020"
    });
    render(&projection)
}

/// Export `repair-transaction`.
#[must_use]
pub fn repair_transaction_json() -> String {
    let mut projection = base("Transactional repair (R-A single owner)");
    projection["stages"] = serde_json::json!([
        "CHECKED",
        "CONSUMPTION_RESERVED",
        "APPEND_ATTEMPTED",
        "APPEND_COMMITTED_IN_MODEL",
        "REPAIR_TERMINAL_CONFIRMED"
    ]);
    projection["boundary"] = serde_json::json!(
        "clone-and-swap over stream plus proof ledger; failed candidate is dropped"
    );
    projection["rejection_codes"] = serde_json::json!({
        "consumed_without_commit": "FTV-009",
        "append_without_consumption": "FTV-010",
        "authority_stale": "FTV-011",
        "head_changed": "FTV-012",
        "transaction_conflict": "FTV-013"
    });
    render(&projection)
}

/// Export `repair-recovery`.
#[must_use]
pub fn repair_recovery_json() -> String {
    let mut projection = base("Repair crash and ACK recovery");
    projection["ack_unknown"] = serde_json::json!("FTV-014");
    projection["ledger_untrusted"] = serde_json::json!("FTV-015");
    projection["rb_markers"] =
        serde_json::json!(af_audit_runtime::repair_transaction::repair_partial_commit_markers());
    projection["rules"] = serde_json::json!([
        "ACK loss is queried by repair transaction id",
        "no second backfill without reconciliation",
        "volatile loss is VOLATILE_STATE_LOST, never durable recovery",
        "conflicting redelivery is rejected"
    ]);
    render(&projection)
}

/// Export `commitment-producer`.
#[must_use]
pub fn commitment_producer_json() -> String {
    let mut projection = base("Commitment producer/parser closure");
    projection["sealed_types"] =
        serde_json::json!(["ValidatedAppendIdentity", "CanonicalBoundCommitmentKey"]);
    projection["legal_domain"] = serde_json::json!({
        "min_bytes": 1,
        "max_bytes": af_audit_runtime::commitment_canonical::MAX_APPEND_IDENTITY_BYTES,
        "charset": "printable ASCII 0x21..=0x7E; interior colons legal",
        "shared_rule": "commitment_canonical::is_legal_append_identity"
    });
    projection["rejection_codes"] = serde_json::json!({
        "illegal_identity": "FTV-016",
        "domain_mismatch": "FTV-017",
        "noncanonical_key": "FTV-018",
        "legacy_authorization": "FTV-019"
    });
    render(&projection)
}

/// Export `transaction-recovery`.
#[must_use]
pub fn transaction_recovery_json() -> String {
    let mut projection = base("D-A transaction recovery boundaries");
    projection["three_recovery_classes"] = serde_json::json!([
        "PROCESS_LOCAL_MODEL_RECOVERY",
        "TEST_SNAPSHOT_RECOVERY",
        "PRODUCTION_DURABLE_RECOVERY (unreachable in P25)"
    ]);
    projection["volatile_marker"] =
        serde_json::json!(af_audit_runtime::transaction::VOLATILE_STATE_LOST);
    projection["commit_ack"] = serde_json::json!("AEV-019 stays the ACK-loss model code");
    projection["unknown_rule"] = serde_json::json!("missing receipts never imply not-executed");
    render(&projection)
}

/// Export `durable-prototype-preflight`.
#[must_use]
pub fn durable_prototype_preflight_json() -> String {
    use af_audit_runtime::durable_prototype::{
        evaluate_prototype_admission, minimum_durable_state_candidates,
        transaction_contract_answers,
    };
    let fields: Vec<serde_json::Value> = minimum_durable_state_candidates()
        .iter()
        .map(|row| {
            serde_json::json!({
                "field": row.field,
                "status": format!("{:?}", row.status),
                "blocker": row.blocker
            })
        })
        .collect();
    let answers: Vec<serde_json::Value> = transaction_contract_answers()
        .iter()
        .map(|row| {
            serde_json::json!({
                "question": row.question,
                "machine_contract_missing": row.machine_contract_missing
            })
        })
        .collect();
    let mut projection = base("Durable prototype admission (contract only)");
    projection["verdict"] = serde_json::json!(evaluate_prototype_admission().as_str());
    projection["minimum_durable_state"] = serde_json::Value::Array(fields);
    projection["contract_answers"] = serde_json::Value::Array(answers);
    projection["implementation_authorization"] =
        serde_json::json!("not granted; no backend, dependency, fsync or network use");
    render(&projection)
}

/// Export `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P25 approval readiness");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["allowed_claims"] = serde_json::json!([
        "COMMIT_AUTHORITY_FRESHNESS_MODEL_VERIFIED",
        "AUTHORITY_CAS_FENCE_INVARIANTS_VERIFIED",
        "REPAIR_TRANSACTION_CONSISTENCY_MODEL_VERIFIED",
        "REPAIR_ACK_RECOVERY_MODEL_VERIFIED",
        "COMMITMENT_PRODUCER_PARSER_CLOSED",
        "DA_TRANSACTION_COMMIT_PRECONDITIONS_VERIFIED",
        "CRASH_RECOVERY_INVARIANTS_VERIFIED",
        "RELEASE_SECURITY_SURFACE_TESTED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_STORE_AUTHORITY_VERIFIED",
        "PRODUCTION_DURABLE_LEDGER_VERIFIED",
        "DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED",
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "CRYPTOGRAPHIC_ANCHOR_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    projection["vocabulary_range"] = serde_json::json!({
        "first": FreshnessTransactionError::CommitAuthorityRevisionStale { detail: String::new() }.code(),
        "last": FreshnessTransactionError::ReleaseGateIncorrectlyOpened { detail: String::new() }.code()
    });
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}
