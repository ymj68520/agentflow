//! Read-only draft projections for the P28 protected append closure gate.

use af_audit_runtime::pav::ProtectedAppendValidationError;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.protected-append-binding-closure/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P27",
            "directory": "docs/implementation/drafts/runtime-trusted-boundary-transaction",
            "draft_version": "P28 protected permit and full-binding closure over P27 trusted boundary",
            "semantic_difference": "string-only permit factory removed; protected model commits require target-bound full binding verification",
            "security_rationale": "self-authorization, cross-category permits and encoding-only protected commits can no longer succeed",
            "compatibility_impact": "additive PAV vocabulary; PAV/TBV/ECV and all earlier families retained; test fixtures route through registry handles",
            "evidence_level": "MODEL_VERIFIED",
            "test_reference": "protected_permit / full_binding_commit / protected_identity_matrix",
            "approval_status": "INTERNAL_DRAFT"
        }
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

/// `protected-permit-provenance`.
#[must_use]
pub fn protected_permit_provenance_json() -> String {
    let mut projection = base("Protected permit provenance");
    projection["removed_factory"] =
        serde_json::json!("ProtectedAppendPermit::explicit (PAV-001 self-authorization)");
    projection["sealed_binding"] = serde_json::json!([
        "operation_id",
        "authority_reference",
        "stream_identity",
        "authority_revision"
    ]);
    projection["provenance_levels"] = serde_json::json!(["AuthorityIssued", "TestOnlyHandle"]);
    projection["rejection_codes"] = serde_json::json!({
        "arbitrary_reference": "PAV-001",
        "test_only_elevation": "PAV-002",
        "literal_forgery": "PAV-003",
        "unrecognized_issuer": "PAV-004",
        "missing_provenance": "PAV-005",
        "provenance_conflation": "PAV-006",
        "missing_operation_binding": "PAV-007"
    });
    render(&projection)
}

/// `protected-entry-surfaces`.
#[must_use]
pub fn protected_entry_surfaces_json() -> String {
    let faults = af_audit_runtime::p28_matrix::p28_fault_matrix();
    let threats = af_audit_runtime::p28_matrix::p28_threat_matrix();
    let mut projection = base("Protected entry surfaces");
    projection["fault_count"] = serde_json::json!(faults.len());
    projection["threat_count"] = serde_json::json!(threats.len());
    projection["closed_surfaces"] = serde_json::json!([
        "AuditStream::append (protected category guard)",
        "AuditStream::append_protected (category + stream binding)",
        "TestCommitAuthority::commit_in_model (protected refusal)",
        "TestCommitAuthority::commit_authorization_record (full binding)",
        "RepairTransactionLedger::commit (single aggregate swap)",
        "append_correction_authorized (structured authority)",
        "AuditRecorder::pre_action_durable_permitted (admission permit)"
    ]);
    render(&projection)
}

/// `operation-binding`.
#[must_use]
pub fn operation_binding_json() -> String {
    let mut projection = base("Operation-scoped append binding");
    projection["operations"] = serde_json::json!([
        "RepairBackfill -> AUDIT_BACKFILL",
        "Correction -> AUDIT_CORRECTION",
        "PreActionDurable -> PRE_ACTION_DURABLE"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "category_mismatch": "PAV-008",
        "foreign_operation": "PAV-009",
        "foreign_stream": "PAV-010",
        "foreign_proof": "PAV-011",
        "foreign_run_epoch": "PAV-012",
        "stale_revision_replay": "PAV-013"
    });
    projection["pc_cases"] = serde_json::json!([
        "PC-01 repair->correction",
        "PC-02 correction->pre-action",
        "PC-03 pre-action->repair",
        "PC-05 foreign stream",
        "PC-09 stale revision",
        "PC-10 ACK-loss idempotent redelivery"
    ]);
    render(&projection)
}

/// `full-binding-commit`.
#[must_use]
pub fn full_binding_commit_json() -> String {
    let mut projection = base("Full binding before model commit");
    projection["two_validation_kinds"] = serde_json::json!({
        "encoding": "version/byte/digest-length/field-boundary validity",
        "authorization_binding": "commitment recomputation, live record core, action/intent/run/epoch, stream/seq/head, operation and proof scope"
    });
    projection["sealed_types"] = serde_json::json!([
        "VerifiedPreCommitRecord (pre-commit material)",
        "VerifiedCommitTarget (target-bound live verification)"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "encoding_without_binding": "PAV-014",
        "commitment_binding_mismatch": "PAV-015",
        "record_core_mismatch": "PAV-016",
        "cross_record_reuse": "PAV-017",
        "commit_target_mismatch": "PAV-018",
        "legacy_commitment": "PAV-019",
        "append_identity_mismatch": "PAV-020"
    });
    render(&projection)
}

/// `commit-witness-admission`.
#[must_use]
pub fn commit_witness_admission_json() -> String {
    let mut projection = base("Commit / witness / admission fact separation");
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
        "commit_masquerades_witness": "PAV-021",
        "witness_masquerades_admission": "PAV-022",
        "general_protected_commit": "PAV-023",
        "staged_without_validation": "PAV-024",
        "replay_without_committed_identity": "PAV-025"
    });
    render(&projection)
}

/// `recovery-facts`.
#[must_use]
pub fn recovery_facts_json() -> String {
    let mut projection = base("Recovery facts and replay discipline");
    projection["discipline"] = serde_json::json!([
        "ACK loss is a query, never a re-execution",
        "UNKNOWN stays UNKNOWN without recovery evidence",
        "VOLATILE_STATE_LOST is reported honestly",
        "R-B partial commits keep reconciliation markers",
        "the D-C outbox is never a second journal"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "unknown_downgrade": "TBV-025",
        "insufficient_recovery": "TBV-026",
        "replay_without_identity": "PAV-025"
    });
    render(&projection)
}

/// `durable-readiness`.
#[must_use]
pub fn durable_readiness_json() -> String {
    let (verdict, rows) = af_audit_runtime::durable_prototype::review_prototype_admission(
        af_audit_runtime::durable_prototype::PrototypeEnvironmentEvidence::default(),
    );
    let mut projection = base("Durable prototype readiness review");
    projection["verdict"] = serde_json::json!(verdict.as_str());
    projection["review_row_count"] = serde_json::json!(rows.len());
    projection["environment_history"] =
        serde_json::json!("P25 ext4 emergency_ro remains open environment evidence");
    projection["rejection_codes"] = serde_json::json!({
        "contract_as_backend": "PAV-026",
        "production_root": "PAV-027",
        "cross_process": "PAV-028"
    });
    render(&projection)
}

/// `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P28 approval readiness");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["allowed_claims"] = serde_json::json!([
        "PROTECTED_APPEND_PERMIT_PROVENANCE_VERIFIED",
        "TEST_ONLY_PERMIT_ISOLATION_VERIFIED",
        "OPERATION_SCOPED_APPEND_BINDING_VERIFIED",
        "FULL_BINDING_PRECOMMIT_MODEL_VERIFIED",
        "ALTERNATIVE_COMMIT_SURFACES_CLOSED",
        "COMMIT_WITNESS_FACT_SEPARATION_VERIFIED",
        "REPAIR_CORRECTION_PREACTION_MODEL_VERIFIED",
        "DURABLE_PROTOTYPE_READINESS_REVIEWED",
        "RELEASE_SECURITY_SURFACE_TESTED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_AUTHORITY_ROOT_VERIFIED",
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "DISTRIBUTED_PERMIT_SINGLE_USE_VERIFIED",
        "EXTERNAL_EXACTLY_ONCE_VERIFIED",
        "CRYPTOGRAPHIC_ANCHOR_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "PRODUCTION_SECURITY_CONFORMANCE_VERIFIED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    projection["vocabulary_range"] = serde_json::json!({
        "first": ProtectedAppendValidationError::ArbitraryReferencePermitRejected.code(),
        "last": ProtectedAppendValidationError::ReleaseGateIncorrectlyOpened.code()
    });
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}
