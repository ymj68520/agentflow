//! Read-only draft projections for the P32 legacy state ownership closure
//! gate. The single-publication projection records that the dual-owner
//! success path is now closed (counts pinned to zero by the validator).

use af_audit_runtime::lsv::LegacyStateViolation;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.legacy-state-ownership/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P31",
            "directory": "docs/implementation/drafts/runtime-release-transaction-authority",
            "draft_version": "P32 legacy state ownership over P31 release transaction authority",
            "semantic_difference": "the historical two-&mut protected entry now refuses protected writes (LSV-001); all protected success publishes through the single ProtectedAppendState owner; facts carry an authoritative three-state class with UNKNOWN fail-closed; unwind safety bounded to the pre-publication model",
            "security_rationale": "no dual-owner protected success remains reachable; unclassifiable facts never default to general; in-process unwind cannot leave a half-published aggregate",
            "compatibility_impact": "additive LSV-001..040; all earlier diagnostic families retained and never renumbered; general audit appends and read-only recovery helpers are unchanged",
            "evidence_level": "MODEL_VERIFIED",
            "test_reference": "release_p31_surface / unwind_boundary / witness FC tests / p32_matrix",
            "approval_status": "INTERNAL_DRAFT"
        }
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

/// `legacy-entry-migration`.
#[must_use]
pub fn legacy_entry_migration_json() -> String {
    let mut projection = base("Legacy protected entry migration inventory");
    projection["legacy_dual_owner_success_entries"] = serde_json::json!(0);
    projection["unexplained_protected_success_entries"] = serde_json::json!(0);
    projection["historical_contract_conflicts"] = serde_json::json!(0);
    projection["constraint_classes"] = serde_json::json!({
        "FROZEN_MACHINE_ARTIFACT": "on-disk oracle/projection JSON, kept byte-identical (not executed Rust)",
        "HISTORICAL_TEST_EXPECTATION": "migrated call sites, no oracle expected code changed",
        "UNFROZEN_RUST_API": "internal two-&mut entry tightened under current authorization",
        "NORMATIVE_PUBLIC_CONTRACT": "none found that mandates dual-owner protected success"
    });
    projection["entries"] = serde_json::json!([
        {"symbol": "PermitConsumptionLedger::consume_and_append", "before": "two-&mut protected success", "after": "rejects protected writes", "diagnostic": "LSV-001"},
        {"symbol": "AuditRecorder::pre_action_durable_permitted", "before": "external stream + owned ledger", "after": "takes ProtectedAppendState", "diagnostic": null},
        {"symbol": "repair::append_correction_authorized", "before": "stream + ledger refs", "after": "takes ProtectedAppendState", "diagnostic": null},
        {"symbol": "publish_protected_append/legacy_consume_and_append", "before": "compat shim", "after": "deleted", "diagnostic": null}
    ]);
    render(&projection)
}

/// `protected-state-ownership`.
#[must_use]
pub fn protected_state_ownership_json() -> String {
    let mut projection = base("Protected state ownership");
    projection["single_owner_protected_success_entries"] = serde_json::json!(3);
    projection["legacy_dual_owner_success_entries"] = serde_json::json!(0);
    projection["owner"] = serde_json::json!(
        "ProtectedAppendState { stream, ledger, permit index, idempotency index, recovery identity }"
    );
    projection["repair_owner"] =
        serde_json::json!("RepairTransactionLedger (unchanged single swap)");
    projection["commit_fact_owner"] =
        serde_json::json!("TestCommitAuthority CommitAuthorityWorkingSet (single swap)");
    render(&projection)
}

/// `single-publication`.
#[must_use]
pub fn single_publication_json() -> String {
    let faults = af_audit_runtime::p32_matrix::p32_fault_matrix();
    let mut projection = base("Single authoritative publication");
    projection["publication_statement"] =
        serde_json::json!("*state = ProtectedAppendState { stream, ledger } (one clone, one swap)");
    projection["legacy_dual_owner_success_entries"] = serde_json::json!(0);
    projection["single_publication_fully_closed_across_all_entries"] = serde_json::json!(true);
    projection["p32_fault_rows"] = serde_json::json!(faults.len());
    projection["residual_boundary"] = serde_json::json!({
        "ownership_closure": "MODEL_CLOSED",
        "panic_unwind": "PRE_PUBLICATION_UNWIND_MODEL_VERIFIED only",
        "process_abort": "UNVERIFIED",
        "durable_crash": "BLOCKED"
    });
    render(&projection)
}

/// `protected-fact-classification`.
#[must_use]
pub fn protected_fact_classification_json() -> String {
    let mut projection = base("Protected fact three-state classification");
    projection["enum"] = serde_json::json!(["PROTECTED", "GENERAL", "UNKNOWN"]);
    projection["authoritative_source"] = serde_json::json!(
        "CommitAuthorityWorkingSet.protection_class committed with the fact from the immutable record category"
    );
    projection["unknown_fallback"] = serde_json::json!("REJECT");
    projection["protected_fact_unknown_fallback"] = serde_json::json!("REJECT");
    projection["triple_index_loss_behavior"] = serde_json::json!(
        "class field still authoritative; only class loss yields UNKNOWN, which fails closed"
    );
    projection["diagnostics"] = serde_json::json!({
        "unknown_classification": LegacyStateViolation::ProtectedFactUnknownClassification.code(),
        "unknown_witness": LegacyStateViolation::UnknownFactWitnessRejected.code(),
        "triple_loss_fail_closed": LegacyStateViolation::TripleMetadataLossFailClosed.code()
    });
    render(&projection)
}

/// `witness-fail-closed`.
#[must_use]
pub fn witness_fail_closed_json() -> String {
    let mut projection = base("Witness fail-closed authority");
    projection["entries"] = serde_json::json!([
        {"symbol": "issue_test_witness", "class_driven": true, "rejection": "PBV-022"},
        {"symbol": "issue_protected_test_witness", "class_driven": true, "rejection": "TIV-013"},
        {"symbol": "issue_bound_test_witness", "class_driven": true, "rejection": "delegates"},
        {"symbol": "production_durable_witness", "class_driven": true, "rejection": "always PBV-013"}
    ]);
    projection["unknown_defaults_to_general"] = serde_json::json!(false);
    projection["admission_grows_on_rejection"] = serde_json::json!(false);
    render(&projection)
}

/// `unwind-recovery`.
#[must_use]
pub fn unwind_recovery_json() -> String {
    let mut projection = base("Unwind evidence boundary and recovery");
    projection["panic_unwind_evidence_level"] =
        serde_json::json!("PRE_PUBLICATION_UNWIND_MODEL_VERIFIED");
    projection["custom_drop_impls"] = serde_json::json!(0);
    projection["interior_mutability_in_state_modules"] = serde_json::json!(0);
    projection["unsafe_in_state_modules"] = serde_json::json!(0);
    projection["four_fault_classes"] = serde_json::json!({
        "Result::Err": "modeled by seven deterministic stages",
        "panic_unwind": "catch_unwind proves pre-swap zero mutation",
        "process_abort": "UNVERIFIED",
        "durable_crash": "BLOCKED"
    });
    projection["forbidden_inferences"] = serde_json::json!([
        "ACK_LOST => NOT_APPLIED",
        "AUDIT_COMMITTED => ADMISSION_COMMITTED",
        "WITNESS_ISSUED => ACTION_STARTED",
        "PROVIDER_UNKNOWN => SAFE_TO_RETRY"
    ]);
    render(&projection)
}

/// `durable-prototype-admission`.
#[must_use]
pub fn durable_prototype_admission_json() -> String {
    let verdict = af_audit_runtime::durable_prototype::evaluate_prototype_admission();
    let mut projection = base("Durable prototype approval boundary");
    projection["prototype_verdict"] = serde_json::json!(verdict.as_str());
    projection["backend_implemented"] = serde_json::json!(false);
    projection["approval_input_ready_for_separate_authorization"] = serde_json::json!(true);
    projection["candidate_backends_compared_only"] = serde_json::json!([
        "append-only file store",
        "local transactional database",
        "storage adapter extension"
    ]);
    projection["ready_for_review_is_not_approval"] = serde_json::json!(true);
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
        "first": "LSV-001",
        "last": "LSV-040",
        "additive": "PBV-022 retained; LSV-001 emitted via PCV cross-family code",
        "retained": "AUV/AHV/PBV/MGV/CPC/SAV/AEV/FTV/ECV/TBV/PAV/PCV/TIV/LIV/OCV"
    });
    projection["forbidden_production_claims"] = serde_json::json!([
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "DISTRIBUTED_PERMIT_SINGLE_USE_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "RUNTIME_WIRE_FROZEN",
        "PROCESS_CRASH_DURABILITY_VERIFIED"
    ]);
    render(&projection)
}
