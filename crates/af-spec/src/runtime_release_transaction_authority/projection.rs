//! Read-only draft projections for the P31 release transaction authority
//! closure gate (gate `release-transaction-authority-closure`). The single
//! publication projection discloses the historical two-reference entry's
//! restricted-success status rather than claiming full closure.

use af_audit_runtime::liv::LinearizationIntegrityError;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.release-transaction-authority/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P30",
            "directory": "docs/implementation/drafts/runtime-transaction-integrity-recovery",
            "draft_version": "P31 release transaction authority closure over P30 transaction integrity",
            "semantic_difference": "a single ProtectedAppendState aggregate replaces the two-reference writeback on the primary path; witness issuance is unified behind one fail-closed guard; a final current-revision fence runs immediately before the working-set swap",
            "security_rationale": "one formal state publication on the aggregate path; protected facts cannot witness without a capability domain through any entry; stale authority cannot cross the final commit fence",
            "compatibility_impact": "additive LIV-001..036 and PBV-022; TIV/PCV/PBV/TBV and all earlier families retained and never renumbered; the historical two-&mut append entry is retained as a restricted-success compatibility shim, not removed",
            "evidence_level": "MODEL_VERIFIED",
            "test_reference": "release_p31_surface / witness cf11 cf12 / authority_revision / p31_matrix",
            "approval_status": "INTERNAL_DRAFT"
        }
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

/// `release-entry-surfaces`.
#[must_use]
pub fn release_entry_surfaces_json() -> String {
    let mut projection = base("Release-reachable protected entry surface inventory");
    projection["entry_count"] = serde_json::json!(17);
    projection["single_aggregate_owner"] =
        serde_json::json!("ProtectedAppendState (stream, ledger, both indexes)");
    projection["entries"] = serde_json::json!([
        {"symbol": "ProtectedAppendState::commit", "visibility": "pub", "publication": "single aggregate swap", "disposition": "SINGLE_SWAP_MODEL_VERIFIED"},
        {"symbol": "ProtectedAppendTransactionCoordinator::commit", "visibility": "pub", "publication": "delegates to ProtectedAppendState", "disposition": "SINGLE_SWAP_MODEL_VERIFIED"},
        {"symbol": "PermitConsumptionLedger::consume_and_append", "visibility": "pub", "publication": "compat shim -> transient aggregate -> two external owners", "disposition": "RESTRICTED_SUCCESS_PARTIAL"},
        {"symbol": "AuditRecorder::pre_action_durable_permitted", "visibility": "pub", "publication": "via consume_and_append shim", "disposition": "RESTRICTED_SUCCESS_PARTIAL"},
        {"symbol": "repair::append_correction_authorized", "visibility": "pub", "publication": "via consume_and_append shim", "disposition": "RESTRICTED_SUCCESS_PARTIAL"},
        {"symbol": "publish_protected_append", "visibility": "pub(crate)", "publication": "compatibility shim, not a release-visible symbol", "disposition": "RESTRICTED_SUCCESS_PARTIAL"},
        {"symbol": "RepairTransactionLedger::commit", "visibility": "pub", "publication": "single self clone-and-swap", "disposition": "SINGLE_SWAP_MODEL_VERIFIED"},
        {"symbol": "AuditStream::append_protected", "visibility": "pub(crate)", "publication": "candidate-only at every call site", "disposition": "NOT_RELEASE_REACHABLE"}
    ]);
    projection["unexplained_protected_success_entries"] = serde_json::json!(0);
    render(&projection)
}

/// `single-publication` — carries the honest legacy limitation.
#[must_use]
pub fn single_publication_json() -> String {
    let faults = af_audit_runtime::p31_matrix::p31_fault_matrix();
    let mut projection = base("Single authoritative publication boundary");
    projection["aggregate_path"] = serde_json::json!({
        "owner": "ProtectedAppendState",
        "clone_count": 1,
        "publication_statement": "*state = ProtectedAppendState { stream, ledger }",
        "status": super::AGGREGATE_PUBLICATION_STATUS,
        "indexes_inside_aggregate": ["permit_index", "idempotency consumed map", "stream idempotency maps"],
        "fault_model": "Result::Err pre-publication leaves the formal aggregate byte-identical"
    });
    projection["legacy_two_ref_path"] = serde_json::json!({
        "entry": "publish_protected_append / consume_and_append / recorder / correction",
        "status": super::LEGACY_TWO_REF_PUBLICATION_STATUS,
        "fault_model": super::LEGACY_FAULT_MODEL,
        "materialization": "committed aggregate split into two external owners through infallible moves after the swap",
        "panic_unwind_atomicity": "UNVERIFIED",
        "full_single_publication_claimed": false,
        "frozen_contract_conflict": "removing the entry breaks P18-P30 gates that successfully call consume_and_append; retained under a documented restricted-success disposition"
    });
    projection["single_publication_fully_closed_across_all_entries"] = serde_json::json!(false);
    projection["p31_fault_rows"] = serde_json::json!(faults.len());
    projection["livilation_boundary_codes"] = serde_json::json!({
        "split_owner": LinearizationIntegrityError::SplitOwnerPublication.code(),
        "boundary_violation": LinearizationIntegrityError::SinglePublicationBoundaryViolation.code()
    });
    render(&projection)
}

/// `witness-authority`.
#[must_use]
pub fn witness_authority_json() -> String {
    let mut projection = base("Unified witness entry authority");
    projection["guard"] = serde_json::json!({
        "classifier": "TestCommitAuthority::is_protected_fact",
        "signals": ["protected_index", "fact_domains", "transaction_index"],
        "fail_closed": true,
        "missing_index_cannot_reclassify": true,
        "legacy_issuer_rejection": "PBV-022",
        "protected_issuer_rejection": "TIV-013",
        "production_elevation_block": "PBV-013"
    });
    projection["entries"] = serde_json::json!([
        {"symbol": "issue_test_witness", "protected_fact_guarded": true, "code": "PBV-022"},
        {"symbol": "issue_protected_test_witness", "protected_fact_guarded": true, "code": "TIV-013"},
        {"symbol": "issue_bound_test_witness", "protected_fact_guarded": true, "code": "delegates to issue_test_witness"},
        {"symbol": "production_durable_witness", "protected_fact_guarded": true, "code": "always PBV-013"}
    ]);
    projection["historical_general_witness_preserved"] = serde_json::json!(true);
    render(&projection)
}

/// `commit-freshness`.
#[must_use]
pub fn commit_freshness_json() -> String {
    let mut projection = base("Current-at-commit authority freshness");
    projection["fence"] = serde_json::json!({
        "first_resolve": "resolve_current_revision plus VerifiedCommitTarget::revalidate before candidate build",
        "final_resolve": "resolve_current_revision again immediately before the working-set swap",
        "comparison": "sealed CurrentAuthorityRevision PartialEq, mismatch -> TIV-017",
        "single_owner_coordination": "registry is &-borrowed during the call; the commit authority is the sole mutable owner of the working set",
        "scope": "in-process single-owner linearization only",
        "cross_process_or_distributed": "NOT_CLAIMED"
    });
    projection["credential_fields"] =
        serde_json::json!(["source_identity", "revision", "TEST_ONLY marker"]);
    projection["properties_verified_via_other_owners"] = serde_json::json!([
        "store generation / owner fence (CommitAuthorityGuard)",
        "transaction identity (VerifiedCommitTarget + transaction_index)",
        "grant scope (CommitAuthorityGuard)"
    ]);
    render(&projection)
}

/// `transaction-identity`.
#[must_use]
pub fn transaction_identity_json() -> String {
    let mut projection = base("Transaction identity and idempotency");
    projection["indexes"] = serde_json::json!([
        {"name": "protected_index", "key": "(stream, seq, append_identity)", "purpose": "one fact per protected location"},
        {"name": "transaction_index", "key": "transaction_identity", "purpose": "one protected fact per transaction"},
        {"name": "ledger permit_index", "key": "permit fingerprint", "purpose": "single-use permit enforcement"}
    ]);
    projection["conflict_rules"] = serde_json::json!({
        "identical_redelivery": "idempotent, no second record",
        "same_identity_new_material": "TIV-006 / PCV-024 rejected",
        "same_permit_new_identity": "TIV-007 rejected",
        "cross_transaction_target": "PCV-021 rejected"
    });
    render(&projection)
}

/// `recovery-lineage`.
#[must_use]
pub fn recovery_lineage_json() -> String {
    let mut projection = base("Recovery lineage and forbidden inferences");
    projection["states"] = serde_json::json!([
        "NOT_PREPARED",
        "PREPARED_ONLY",
        "COMMITTED_IN_MODEL",
        "COMMIT_ACK_UNKNOWN",
        "CONFLICT",
        "RECOVERY_REQUIRED",
        "VOLATILE_STATE_LOST",
        "OUTCOME_UNKNOWN"
    ]);
    projection["forbidden_implications"] = serde_json::json!([
        "Audit Append => Permit Consumed",
        "Permit Consumed => Commit Fact Exists",
        "Commit Fact Exists => Witness Issued",
        "Witness Issued => Admission Committed",
        "Missing ACK => NOT_APPLIED"
    ]);
    projection["durable_recovery"] = serde_json::json!("UNVERIFIED");
    render(&projection)
}

/// `durable-admission`.
#[must_use]
pub fn durable_admission_json() -> String {
    let verdict = af_audit_runtime::durable_prototype::evaluate_prototype_admission();
    let mut projection = base("Storage contract and durable prototype admission");
    projection["implemented_classes"] =
        serde_json::json!(["PureInMemory", "DeterministicSnapshotSimulation"]);
    projection["blocked_classes"] = serde_json::json!([
        "LocalFileDurableCandidate",
        "SqlTransactionCandidate",
        "MultiProcessAuthorityCandidate"
    ]);
    projection["prototype_verdict"] = serde_json::json!(verdict.as_str());
    projection["no_second_state_machine"] = serde_json::json!(true);
    projection["backend_implemented"] = serde_json::json!(false);
    projection["durable_claims_rejected"] = serde_json::json!([
        "fsync",
        "durable ACK",
        "restart recovery",
        "production linearization"
    ]);
    render(&projection)
}

/// `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("Approval readiness and governance");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    projection["vocabulary_range"] = serde_json::json!({
        "first": "LIV-001",
        "last": "LIV-036",
        "additive": "PBV-022",
        "retained": "AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV/PCV/TIV/OCV"
    });
    projection["allowed_claims"] = serde_json::json!([
        "SINGLE_PUBLICATION_MODEL_VERIFIED (aggregate path only)",
        "WITNESS_AUTHORITY_UNIFIED",
        "COMMIT_TIME_AUTHORITY_FRESHNESS_MODEL_VERIFIED",
        "RECOVERY_LINEAGE_MODEL_VERIFIED",
        "LOCAL_DURABLE_PROTOTYPE_ADMISSION_REVIEWED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "DISTRIBUTED_PERMIT_SINGLE_USE_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "RUNTIME_WIRE_FROZEN",
        "FULL_SINGLE_PUBLICATION_ACROSS_THE_LEGACY_TWO_REF_ENTRY"
    ]);
    render(&projection)
}
