//! Read-only draft projections for the P23 store-authority gate.

use af_audit_runtime::durable_decision::{
    conditional_decision, durable_decision_matrix, prototype_admission_contract,
};
use af_audit_runtime::sav::StoreAuthorityError;
use af_audit_runtime::store_authority::{
    RecoveryEvidenceLevel, StoreLifecycleState, StoreTrustLevel,
};

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.store-authority-durable-preflight/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P22",
            "directory": "docs/implementation/drafts/runtime-commitment-permit-closure",
            "draft_version": "P23 provenance over P22 closure",
            "semantic_difference": "store identity provenance, operation repair proofs, canonical commitment parsing, conditional durable decision",
            "security_rationale": "label is not authority; generic verdict is not repair authority; model is not durable production",
            "compatibility_impact": "execute_repair closed behind RepairAuthorityProof; store registry is test-only",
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

/// Export `store-authority`.
#[must_use]
pub fn store_authority_json() -> String {
    let levels: Vec<serde_json::Value> = [
        StoreTrustLevel::LabelWellFormed,
        StoreTrustLevel::InstanceIdentified,
        StoreTrustLevel::OwnershipResolved,
        StoreTrustLevel::AuthorityAndGenerationVerified,
        StoreTrustLevel::ProductionBlocked,
    ]
    .iter()
    .map(|level| serde_json::json!({"level": level.as_str(), "ownership_verified": level.is_ownership_verified()}))
    .collect();
    let mut projection = base("Store identity provenance levels");
    projection["trust_levels"] = serde_json::Value::Array(levels);
    projection["label_is_not_authority_code"] = serde_json::json!("SAV-001");
    render(&projection)
}

/// Export `store-lifecycle`.
#[must_use]
pub fn store_lifecycle_json() -> String {
    let states: Vec<&str> = [
        StoreLifecycleState::Created,
        StoreLifecycleState::AuthorityBound,
        StoreLifecycleState::Active,
        StoreLifecycleState::HandoffPrepared,
        StoreLifecycleState::OwnerChanged,
        StoreLifecycleState::Recovering,
        StoreLifecycleState::Recovered,
        StoreLifecycleState::Retired,
    ]
    .iter()
    .map(|state| state.as_str())
    .collect();
    let recovery: Vec<&str> = [
        RecoveryEvidenceLevel::ModelStatePresent,
        RecoveryEvidenceLevel::ModelLineageVerified,
        RecoveryEvidenceLevel::TrustedRecoverySnapshotAvailable,
        RecoveryEvidenceLevel::DurableRecoveryBlocked,
    ]
    .iter()
    .map(|level| level.as_str())
    .collect();
    let mut projection = base("Store ownership lifecycle and recovery evidence");
    projection["lifecycle_states"] = serde_json::json!(states);
    projection["recovery_evidence_levels"] = serde_json::json!(recovery);
    render(&projection)
}

/// Export `consumption-ownership`.
#[must_use]
pub fn consumption_ownership_json() -> String {
    let mut projection = base("Store-owned consumption ledger");
    projection["rejection_codes"] = serde_json::json!({
        "foreign_store": "SAV-003",
        "stale_generation": "SAV-004",
        "ledger_owner_mismatch": "SAV-005",
        "ledger_lost_fail_closed": "SAV-006",
        "double_consumption": "SAV-008",
        "consumption_transition_inconsistency": "SAV-009"
    });
    projection["supported_claim"] =
        serde_json::json!("SINGLE_PROCESS_CONSUMPTION_CONSISTENCY_VERIFIED");
    projection["blocked_claim"] = serde_json::json!("DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED");
    render(&projection)
}

/// Export `repair-authorization`.
#[must_use]
pub fn repair_authorization_json() -> String {
    let mut projection = base("Operation-scoped repair authority");
    projection["generic_verdict_closed_code"] = serde_json::json!("SAV-010");
    projection["proof_binding_fields"] = serde_json::json!([
        "repair_operation_id",
        "target_stream_identity",
        "security_boundary",
        "run_id",
        "execution_epoch",
        "primary_evidence_identity",
        "evidence_digest_hex",
        "authority_source",
        "authority_revision",
        "required_scope",
        "operation_intent_digest_hex"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "cross_operation": "SAV-011",
        "evidence_stream_mismatch": "SAV-012",
        "stale_revision": "SAV-013"
    });
    render(&projection)
}

/// Export `legal-hold-trust`.
#[must_use]
pub fn legal_hold_trust_json() -> String {
    let mut projection = base("Legal hold trust origin");
    projection["trust_layers"] = serde_json::json!([
        "CALLER_SUPPLIED_HOLD_CREDENTIAL",
        "TEST_REGISTRY_RESOLVED",
        "TRUSTED_AUTHORITY_SOURCE_RESOLVED",
        "HOLD_OPERATION_AUTHORIZED"
    ]);
    projection["self_attestation_overreach_code"] = serde_json::json!("SAV-014");
    projection["cross_scope_code"] = serde_json::json!("SAV-015");
    projection["production_hold_status"] = serde_json::json!("BLOCKED");
    render(&projection)
}

/// Export `commitment-canonicalization`.
#[must_use]
pub fn commitment_canonicalization_json() -> String {
    let mut projection = base("Commitment key canonicalization (K-B)");
    projection["canonical_format"] =
        serde_json::json!("bound-v2:<append-identity>:<64-lowercase-hex>");
    projection["rejection_codes"] = serde_json::json!({
        "non_canonical_encoding": "SAV-016",
        "unknown_version": "SAV-017",
        "legacy_authorization": "SAV-018"
    });
    projection["hex_requirement"] = serde_json::json!({
        "length": 64,
        "case": "lowercase",
        "alphabet": "0-9a-f"
    });
    render(&projection)
}

/// Export `durable-decision`.
#[must_use]
pub fn durable_decision_json() -> String {
    let rows: Vec<serde_json::Value> = durable_decision_matrix()
        .iter()
        .map(|row| {
            serde_json::json!({
                "candidate": row.candidate.as_str(),
                "transaction_authority": row.transaction_authority,
                "atomic_state_set": row.atomic_state_set,
                "provider_idempotency_dependency": row.provider_idempotency_dependency,
                "missing_machine_contracts": row.missing_machine_contracts,
                "complexity_residual_risk": row.complexity_residual_risk
            })
        })
        .collect();
    let mut projection = base("D-A/D-B/D-C conditional durable decision");
    projection["decision_matrix"] = serde_json::Value::Array(rows);
    projection["conditional_verdict"] = serde_json::json!(conditional_decision().as_str());
    projection["overclaim_code"] = serde_json::json!("SAV-019");
    projection["provider_idempotency_code"] = serde_json::json!("SAV-020");
    render(&projection)
}

/// Export `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P23 approval readiness");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["prototype_contract_fields"] =
        serde_json::json!(prototype_admission_contract().len());
    projection["allowed_claims"] = serde_json::json!([
        "STORE_AUTHORITY_PROVENANCE_MODEL_VERIFIED",
        "LEDGER_OWNERSHIP_MODEL_VERIFIED",
        "STORE_LIFECYCLE_INVARIANTS_VERIFIED",
        "REPAIR_OPERATION_AUTHORIZATION_MODEL_VERIFIED",
        "LEGAL_HOLD_TRUST_BOUNDARY_TESTED",
        "COMMITMENT_CANONICALIZATION_MODEL_VERIFIED",
        "DURABLE_CANDIDATES_COMPARATIVELY_ASSESSED",
        "RELEASE_SECURITY_SURFACE_TESTED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_STORE_AUTHORITY_VERIFIED",
        "PRODUCTION_DURABLE_LEDGER_VERIFIED",
        "DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED",
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    // Reference the SAV vocabulary without constructing every variant.
    projection["vocabulary_range"] = serde_json::json!({
        "first": StoreAuthorityError::LabelImpersonatesAuthority { detail: String::new() }.code(),
        "last": StoreAuthorityError::ReleaseGateOpened { detail: String::new() }.code()
    });
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}
