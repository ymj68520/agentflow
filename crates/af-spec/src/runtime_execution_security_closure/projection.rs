//! Read-only draft projections for the P26 execution-closure gate.

use af_audit_runtime::ecv::ExecutionClosureError;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.execution-security-closure/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P25",
            "directory": "docs/implementation/drafts/runtime-authority-freshness-repair-transaction",
            "draft_version": "P26 mandatory closure over P25 optional freshness",
            "semantic_difference": "freshness becomes mandatory, repair has one write path, commitment is canonical, grant/policy checked at commit",
            "security_rationale": "no release-reachable protected commit can bypass freshness, the transactional repair core or canonical commitment",
            "compatibility_impact": "additive ECV vocabulary; historical String/flat APIs retained read-only or as delegating shims",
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

/// Export `execution-entry-surfaces`.
#[must_use]
pub fn execution_entry_surfaces_json() -> String {
    let faults = af_audit_runtime::p26_matrix::p26_fault_matrix();
    let mut projection = base("Release execution surface closure");
    projection["protected_entry_inventory"] = serde_json::json!([
        {"entry": "InMemoryTransactionBackend::run", "freshness": "mandatory sealed expectation", "diagnostic": "ECV-001"},
        {"entry": "RepairTransactionCoordinator / execute_repair_authorized", "path": "single delegated transactional core", "diagnostic": "ECV-011"},
        {"entry": "TestCommitAuthority::issue_bound_test_witness", "canonical_key": "strict parser gate", "diagnostic": "ECV-019"},
        {"entry": "CommitAuthorityGuard::check", "grant_source": "live authority snapshot", "diagnostic": "ECV-007"}
    ]);
    projection["fault_count"] = serde_json::json!(faults.len());
    render(&projection)
}

/// Export `mandatory-commit-freshness`.
#[must_use]
pub fn mandatory_commit_freshness_json() -> String {
    let mut projection = base("Mandatory commit freshness");
    projection["freshness_field"] = serde_json::json!(
        "AdmissionTransactionRequest.freshness: &CommitAuthorityExpectation (not Option)"
    );
    projection["rejection_codes"] = serde_json::json!({
        "missing": "ECV-001",
        "stale_revision": "ECV-002",
        "stale_fence": "ECV-003",
        "cas_conflict": "ECV-004",
        "ledger_owner": "ECV-005",
        "conflicting_redelivery": "ECV-006"
    });
    render(&projection)
}

/// Export `grant-policy-authority`.
#[must_use]
pub fn grant_policy_authority_json() -> String {
    let mut projection = base("Commit-time grant/policy authority");
    projection["binding"] =
        serde_json::json!("GrantAuthorityBinding is a mandatory expectation field");
    projection["live_checks"] = serde_json::json!([
        "snapshot revision match",
        "object presence",
        "Active/Revoked/Expired state",
        "object revision match",
        "required scope coverage"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "source_missing": "ECV-007",
        "revoked": "ECV-008",
        "narrowed_or_expired": "ECV-009",
        "machine_source_missing": "ECV-010"
    });
    render(&projection)
}

/// Export `repair-path-closure`.
#[must_use]
pub fn repair_path_closure_json() -> String {
    let mut projection = base("Single transactional repair path");
    projection["shared_core"] = serde_json::json!(
        "RepairTransactionCoordinator::execute_borrowed is the only proof-consume + audit-append write core"
    );
    projection["flat_entry"] =
        serde_json::json!("execute_repair_authorized delegates to the shared core");
    projection["rejection_codes"] = serde_json::json!({
        "legacy_independent_write": "ECV-011",
        "half_transaction": "ECV-012",
        "duplicate_proof": "ECV-013"
    });
    render(&projection)
}

/// Export `crash-recovery`.
#[must_use]
pub fn crash_recovery_json() -> String {
    let mut projection = base("Repair and transaction crash recovery");
    projection["four_planes"] =
        serde_json::json!(["Audit Persistence", "Admission", "Invocation", "Outcome"]);
    projection["rejection_codes"] = serde_json::json!({
        "ack_unknown": "ECV-014",
        "recovery_untrusted": "ECV-015",
        "illegal_inference": "ECV-020",
        "auto_retry": "ECV-021",
        "insufficient_evidence": "ECV-022"
    });
    projection["volatile_marker"] =
        serde_json::json!(af_audit_runtime::transaction::VOLATILE_STATE_LOST);
    render(&projection)
}

/// Export `canonical-commitment-enforcement`.
#[must_use]
pub fn canonical_commitment_enforcement_json() -> String {
    let mut projection = base("Canonical commitment enforcement");
    projection["sealed_types"] = serde_json::json!([
        "ValidatedAppendIdentity",
        "CanonicalBoundCommitmentKey",
        "bound_record_core_canonical"
    ]);
    projection["witness_gate"] =
        serde_json::json!("issue_bound_test_witness rejects any key failing parse_bound_v2_key");
    projection["rejection_codes"] = serde_json::json!({
        "illegal_producer_input": "ECV-016",
        "legacy_authorization": "ECV-017",
        "unknown_version": "ECV-018",
        "witness_without_canonical_key": "ECV-019"
    });
    render(&projection)
}

/// Export `security-threats`.
#[must_use]
pub fn security_threats_json() -> String {
    let threats = af_audit_runtime::p26_matrix::p26_threat_matrix();
    let rows: Vec<serde_json::Value> = threats
        .iter()
        .map(|threat| {
            serde_json::json!({
                "threat_id": threat.threat_id,
                "entry_surface": threat.entry_surface,
                "forbidden_behavior": threat.forbidden_behavior,
                "mitigation": threat.mitigation,
                "residual_risk": threat.residual_risk,
                "evidence_level": threat.evidence_level
            })
        })
        .collect();
    let mut projection = base("P26 security threat matrix");
    projection["threats"] = serde_json::Value::Array(rows);
    render(&projection)
}

/// Export `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P26 approval readiness");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["allowed_claims"] = serde_json::json!([
        "COMMIT_FRESHNESS_MANDATORY_MODEL_VERIFIED",
        "REPAIR_SINGLE_TRANSACTION_PATH_VERIFIED",
        "COMMITMENT_PRODUCER_PARSER_CLOSED",
        "GRANT_POLICY_COMMIT_AUTHORITY_MODEL_VERIFIED",
        "EXECUTION_RECOVERY_INVARIANTS_VERIFIED",
        "RELEASE_SECURITY_SURFACE_TESTED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_STORE_AUTHORITY_VERIFIED",
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    projection["vocabulary_range"] = serde_json::json!({
        "first": ExecutionClosureError::MissingCommitFreshness { detail: String::new() }.code(),
        "last": ExecutionClosureError::ReleaseGateIncorrectlyOpened { detail: String::new() }.code()
    });
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}
