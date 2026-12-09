//! Read-only draft projections for the P29 capability domain and
//! permit consumption closure gate.

use af_audit_runtime::pcv::PermitConsumptionError;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.capability-domain-consumption/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P28",
            "directory": "docs/implementation/drafts/runtime-protected-append-binding-closure",
            "draft_version": "P29 capability domains and operation-bound consumption over P28 permit closure",
            "semantic_difference": "protected appends now require a typed request, live context, single-use ledger and sealed capability domain; commit targets pin revision/transaction/head",
            "security_rationale": "test-only capability cannot elevate, operation binding is enforced at consumption, targets stay fresh and facts become idempotent",
            "compatibility_impact": "additive PCV vocabulary; OCV prefix retained for af-spec oracle validation; mechanical append_protected becomes crate-internal",
            "evidence_level": "MODEL_VERIFIED",
            "test_reference": "capability_domain / operation_consumption / rebind_matrix / commit_freshness",
            "approval_status": "INTERNAL_DRAFT"
        }
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

/// `capability-domain`.
#[must_use]
pub fn capability_domain_json() -> String {
    let faults = af_audit_runtime::p29_matrix::p29_fault_matrix();
    let mut projection = base("Protected capability domain isolation");
    projection["domains"] = serde_json::json!(["TestOnly", "AuthorityIssued"]);
    projection["sealed_types"] = serde_json::json!([
        "VerifiedPermitDomain (private fields, controlled verification)",
        "TestModelAuthorityBoundary (pub(crate) token)",
        "VerifiedOperationConsumption (ledger-minted)"
    ]);
    projection["fault_count"] = serde_json::json!(faults.len());
    projection["rejection_codes"] = serde_json::json!({
        "test_elevation": "PCV-001",
        "outside_test_owner": "PCV-002",
        "registry_resolution_required": "PCV-003",
        "self_declaration": "PCV-004",
        "test_fact_masquerade": "PCV-005",
        "production_unreachable": "PCV-006"
    });
    render(&projection)
}

/// `permit-provenance`.
#[must_use]
pub fn permit_provenance_json() -> String {
    let mut projection = base("Permit source and provenance");
    projection["provenance_levels"] = serde_json::json!(["AuthorityIssued", "TestOnlyHandle"]);
    projection["sealed_binding_fields"] = serde_json::json!([
        "operation_id",
        "authority_reference",
        "stream_identity",
        "authority_revision",
        "record_binding"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "foreign_registry_handle": "PCV-007",
        "stale_authority_handle": "PCV-008",
        "provenance_unknown": "PCV-009",
        "authority_reference_mismatch": "PCV-010",
        "issuer_state_owner_mismatch": "PCV-011",
        "handle_registry_binding_missing": "PCV-012"
    });
    render(&projection)
}

/// `operation-consumption`.
#[must_use]
pub fn operation_consumption_json() -> String {
    let mut projection = base("Operation-bound permit consumption");
    projection["entry"] = serde_json::json!(
        "PermitConsumptionLedger::consume_and_append (the mechanical append is crate-internal)"
    );
    projection["checked_dimensions"] = serde_json::json!([
        "operation enum and id",
        "record category",
        "authority reference and proof",
        "stream identity and head CAS",
        "authority revision freshness",
        "run/epoch scope",
        "record material fingerprint",
        "permit single-use index"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "operation_identity": "PCV-013",
        "category": "PCV-014",
        "proof": "PCV-015",
        "record_material": "PCV-016",
        "stale_revision": "PCV-017",
        "run_epoch": "PCV-018",
        "append_identity": "PCV-019",
        "stream_or_head": "PCV-020"
    });
    render(&projection)
}

/// `protected-entry-surfaces`.
#[must_use]
pub fn protected_entry_surfaces_json() -> String {
    let faults = af_audit_runtime::p29_matrix::p29_fault_matrix();
    let threats = af_audit_runtime::p29_matrix::p29_threat_matrix();
    let mut projection = base("Protected entry surfaces after P29");
    projection["fault_count"] = serde_json::json!(faults.len());
    projection["threat_count"] = serde_json::json!(threats.len());
    projection["closed_surfaces"] = serde_json::json!([
        "AuditStream::append_protected (crate-internal mechanical core)",
        "PermitConsumptionLedger::consume_and_append (mandatory public entry)",
        "RepairTransactionLedger::commit (pure consumption verify plus single swap)",
        "append_correction_authorized (ledger-backed)",
        "AuditRecorder::pre_action_durable_permitted (owned consumption ledger)",
        "TestCommitAuthority::commit_authorization_record (revalidation + idempotency)"
    ]);
    render(&projection)
}

/// `commit-target-freshness`.
#[must_use]
pub fn commit_target_freshness_json() -> String {
    let mut projection = base("Commit target freshness and idempotency");
    projection["pinned_fields"] = serde_json::json!([
        "stream_identity",
        "seq",
        "record_key",
        "record_fingerprint",
        "binding_commitment",
        "authority_revision",
        "transaction_identity",
        "observed_head_seq"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "cross_transaction": "PCV-021",
        "revision_moved": "PCV-022",
        "material_changed": "PCV-023",
        "duplicate_conflict": "PCV-024",
        "head_advanced": "PCV-025"
    });
    projection["idempotency"] = serde_json::json!(
        "identical redelivery returns the same generation; conflicting material fails"
    );
    render(&projection)
}

/// `permit-recovery`.
#[must_use]
pub fn permit_recovery_json() -> String {
    let mut projection = base("Permit recovery and replay discipline");
    projection["verdicts"] = serde_json::json!([
        "COMMITTED_IN_MODEL",
        "COMMIT_ACK_UNKNOWN",
        "CONFLICT",
        "RECOVERY_REQUIRED",
        "RECOVERY_VOLATILE_STATE_LOST",
        "OUTCOME_UNKNOWN"
    ]);
    projection["discipline"] = serde_json::json!([
        "ACK loss is a query, never a re-execution",
        "missing ledger evidence cannot be inferred as NOT_APPLIED",
        "destroyed in-memory ledgers report VOLATILE_STATE_LOST",
        "the repair ledger keeps its R-B partial-commit markers",
        "the D-C outbox never becomes a second journal"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "replay_without_ledger": "PCV-026",
        "unknown_recovery_verdict": "PCV-027",
        "volatile_state_lost": "PCV-028",
        "ack_lost_query_only": "PCV-029"
    });
    render(&projection)
}

/// `durable-preflight`.
#[must_use]
pub fn durable_preflight_json() -> String {
    let review = af_audit_runtime::durable_prototype::local_durable_prototype_admission_review();
    let mut projection = base("Local durable prototype admission review");
    projection["verdict"] = serde_json::json!(review.verdict.as_str());
    projection["review_item_count"] = serde_json::json!(review.items.len());
    projection["blocker_count"] = serde_json::json!(review.blockers.len());
    projection["approvals"] = serde_json::json!({
        "machine_contract_approved": review.machine_contract_approved,
        "dedicated_directory_approved": review.dedicated_directory_approved,
        "resource_budget_approved": review.resource_budget_approved
    });
    projection["environment_history"] =
        serde_json::json!("P25 ext4 emergency_ro remains open environment evidence");
    projection["rejection_codes"] = serde_json::json!({
        "preflight_not_authorization": "PCV-030",
        "tbv_overclaim_still_active": "TBV-027"
    });
    render(&projection)
}

/// `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P29 approval readiness");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["allowed_claims"] = serde_json::json!([
        "TEST_CAPABILITY_DOMAIN_MODEL_VERIFIED",
        "TEST_ONLY_AUTHORITY_BOUNDARY_VERIFIED",
        "PERMIT_ISSUER_PROVENANCE_VERIFIED",
        "OPERATION_BOUND_CONSUMPTION_VERIFIED",
        "PROTECTED_APPEND_CONSUMPTION_MODEL_VERIFIED",
        "COMMIT_TARGET_FRESHNESS_VERIFIED",
        "PERMIT_REPLAY_RECOVERY_MODEL_VERIFIED",
        "SECURITY_FACT_SEPARATION_VERIFIED",
        "DURABLE_PROTOTYPE_PREFLIGHT_REVIEWED",
        "RELEASE_SECURITY_SURFACE_TESTED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_AUTHORITY_ROOT_VERIFIED",
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "DISTRIBUTED_SINGLE_USE_PERMIT_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "CRYPTOGRAPHIC_ANCHOR_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "PRODUCTION_SECURITY_CONFORMANCE_VERIFIED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    projection["vocabulary_range"] = serde_json::json!({
        "first": PermitConsumptionError::TestCapabilityElevation.code(),
        "last": PermitConsumptionError::ReleaseGateIncorrectlyOpened.code(),
        "ocv_note": "OCV retained by af-spec oracle validation; PCV registered after collision check"
    });
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}
