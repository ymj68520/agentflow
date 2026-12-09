//! Read-only draft projections for the P27 trusted-boundary gate.

use af_audit_runtime::tbv::TrustedBoundaryError;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.trusted-boundary-transaction/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P26",
            "directory": "docs/implementation/drafts/runtime-execution-security-closure",
            "draft_version": "P27 trusted provenance over P26 mandatory closure",
            "semantic_difference": "snapshots require registry handles, repair has one identity/index, canonical verification precedes the model commit fact",
            "security_rationale": "self-attestation, repair identity divergence and post-commit-only canonical checks can no longer succeed",
            "compatibility_impact": "additive TBV vocabulary; historical snapshot/flat APIs retained as untrusted material or delegating shims",
            "evidence_level": "MODEL_VERIFIED",
            "test_reference": "trusted_authority / repair_identity / canonical_precommit",
            "approval_status": "INTERNAL_DRAFT"
        }
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

/// Export `authority-provenance`.
#[must_use]
pub fn authority_provenance_json() -> String {
    let faults = af_audit_runtime::p27_matrix::p27_fault_matrix();
    let mut projection = base("Trusted authority source provenance");
    projection["four_levels"] = serde_json::json!([
        "CALLER_SUPPLIED_SNAPSHOT",
        "SNAPSHOT_SELF_CONSISTENT",
        "TEST_AUTHORITY_SOURCE_RESOLVED",
        "CURRENT_AUTHORITY_REVISION_VERIFIED"
    ]);
    projection["sealed_types"] = serde_json::json!([
        "AuthoritySourceIdentity",
        "AuthoritySourceRevision",
        "VerifiedAuthoritySnapshotHandle",
        "ProductionAuthorityRoot (uninhabited)"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "caller_supplied": "TBV-001",
        "self_consistent": "TBV-002",
        "not_registered": "TBV-003",
        "self_bumped_revision": "TBV-004",
        "stale_handle": "TBV-005",
        "foreign_source": "TBV-006",
        "production_root": "TBV-007"
    });
    projection["fault_count"] = serde_json::json!(faults.len());
    render(&projection)
}

/// Export `commit-authority-boundary`.
#[must_use]
pub fn commit_authority_boundary_json() -> String {
    let mut projection = base("Commit-time authority boundary");
    projection["guard_order"] = serde_json::json!([
        "verify_source (TBV provenance)",
        "CommitAuthorityGuard::check (ECV freshness/grant)",
        "single clone-and-swap commit"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "revision_advanced": "TBV-008",
        "source_identity_changed": "TBV-009",
        "store_source_mismatch": "TBV-010",
        "proof_without_source": "TBV-011",
        "missing_machine_contract": "TBV-012"
    });
    render(&projection)
}

/// Export `repair-transaction-identity`.
#[must_use]
pub fn repair_transaction_identity_json() -> String {
    let mut projection = base("Repair transaction identity unification");
    projection["aggregate_owner"] = serde_json::json!("RepairTransactionLedger");
    projection["shared_entries"] = serde_json::json!([
        "RepairTransactionCoordinator::commit",
        "execute_repair_authorized (flat delegating entry)"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "missing_identity": "TBV-013",
        "identity_conflict": "TBV-014",
        "proof_reuse": "TBV-015",
        "index_bypass": "TBV-016",
        "direct_proof_use": "TBV-017",
        "direct_protected_append": "TBV-018"
    });
    render(&projection)
}

/// Export `repair-ledger-ownership`.
#[must_use]
pub fn repair_ledger_ownership_json() -> String {
    let mut projection = base("Repair ledger ownership and write permits");
    projection["single_swap"] = serde_json::json!(
        "one aggregate ledger clone-and-swap replaces the P25/P26 two-assignment core"
    );
    projection["protected_categories"] =
        serde_json::json!(["AUDIT_BACKFILL", "AUDIT_CORRECTION", "PRE_ACTION_DURABLE"]);
    projection["permit"] =
        serde_json::json!("ProtectedAppendPermit is sealed and category-checked");
    projection["general_append_guard"] = serde_json::json!("TBV-018");
    render(&projection)
}

/// Export `canonical-precommit`.
#[must_use]
pub fn canonical_precommit_json() -> String {
    let mut projection = base("Canonical pre-commit enforcement");
    projection["sealed_type"] = serde_json::json!("VerifiedPreCommitRecord");
    projection["order"] = serde_json::json!([
        "canonical producer + strict parser",
        "full-width commitment comparison",
        "protected append",
        "commit_authorization_record (model fact)",
        "issue_bound_test_witness (second layer)"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "noncanonical": "TBV-019",
        "legacy": "TBV-020",
        "unknown_version": "TBV-021",
        "record_key_mismatch": "TBV-022",
        "post_commit_rebinding": "TBV-023"
    });
    render(&projection)
}

/// Export `security-fact-separation`.
#[must_use]
pub fn security_fact_separation_json() -> String {
    let mut projection = base("Seven independent security fact planes");
    projection["planes"] = serde_json::json!([
        "AUDIT_RECORD_COMMITTED",
        "AUTHORIZATION_BINDING_VERIFIED",
        "COMMIT_WITNESS_ISSUED",
        "ADMISSION_COMMITTED",
        "ACTION_START_RECORDED",
        "PROVIDER_INVOCATION",
        "OUTCOME_OBSERVED_OR_UNKNOWN"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "audit_as_admission": "TBV-024",
        "unknown_as_not_applied": "TBV-025",
        "insufficient_recovery": "TBV-026"
    });
    render(&projection)
}

/// Export `durable-prototype-admission`.
#[must_use]
pub fn durable_prototype_admission_json() -> String {
    let mut projection = base("Durable prototype admission review");
    let (verdict, rows) = af_audit_runtime::durable_prototype::review_prototype_admission(
        af_audit_runtime::durable_prototype::PrototypeEnvironmentEvidence::default(),
    );
    projection["verdict"] = serde_json::json!(verdict.as_str());
    projection["review_row_count"] = serde_json::json!(rows.len());
    projection["evidence_labels"] = serde_json::json!([
        "MODEL_VERIFIED",
        "CONTRACT_DEFINED",
        "MACHINE_SOURCE_MISSING",
        "RESOURCE_APPROVAL_MISSING",
        "ENVIRONMENT_EVIDENCE_MISSING",
        "PRODUCTION_EVIDENCE_BLOCKED"
    ]);
    projection["environment_history"] =
        serde_json::json!("P25 ext4 emergency_ro remains an open environment risk");
    projection["overclaim_code"] = serde_json::json!("TBV-027");
    render(&projection)
}

/// Export `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P27 approval readiness");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["allowed_claims"] = serde_json::json!([
        "TRUSTED_AUTHORITY_SOURCE_MODEL_VERIFIED",
        "AUTHORITY_SNAPSHOT_PROVENANCE_VERIFIED",
        "COMMIT_AUTHORITY_REVISION_MODEL_VERIFIED",
        "REPAIR_TRANSACTION_IDENTITY_CLOSED",
        "REPAIR_LEDGER_COMMIT_FACT_VERIFIED",
        "CANONICAL_PRECOMMIT_ENFORCEMENT_VERIFIED",
        "SECURITY_FACT_SEPARATION_VERIFIED",
        "DURABLE_PROTOTYPE_CONTRACT_REVIEWED",
        "RELEASE_SECURITY_SURFACE_TESTED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_AUTHORITY_ROOT_VERIFIED",
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "DISTRIBUTED_PERMIT_SINGLE_USE_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    projection["vocabulary_range"] = serde_json::json!({
        "first": TrustedBoundaryError::CallerSuppliedSnapshotNotTrusted { detail: String::new() }.code(),
        "last": TrustedBoundaryError::ReleaseGateIncorrectlyOpened { detail: String::new() }.code()
    });
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}
