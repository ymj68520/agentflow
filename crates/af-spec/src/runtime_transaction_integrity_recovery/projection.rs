//! Read-only draft projections for the P30 transaction integrity and
//! recovery closure gate (gate `transaction-integrity-recovery-closure`).

use af_audit_runtime::tiv::TransactionIntegrityError;

fn base(title: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": "agentflow.internal.transaction-integrity-recovery/1-draft",
        "status_markers": ["EXPERIMENTAL_BYTES", "NOT_NORMATIVE_EXPECTED", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
        "title": title,
        "ratified": false,
        "previous_draft": {
            "phase": "P29",
            "directory": "docs/implementation/drafts/runtime-capability-domain-consumption",
            "draft_version": "P30 transaction integrity and recovery over P29 capability consumption",
            "semantic_difference": "protected appends and commit facts gain candidate-swap single publication; current revision becomes a sealed registry verdict; recovery gets one eight-state lineage vocabulary",
            "security_rationale": "no half-transaction is observable, caller numbers cannot prove current authority, missing planes are explicit recovery verdicts rather than inferred successes",
            "compatibility_impact": "additive TIV vocabulary; PCV/TBV and all earlier families retained and never renumbered; internal commit/append APIs tightened with migration mapping",
            "evidence_level": "MODEL_VERIFIED",
            "test_reference": "protected_transaction / commit_aggregate / authority_revision / recovery_lineage / storage_contract",
            "approval_status": "INTERNAL_DRAFT"
        }
    })
}

fn render(value: &serde_json::Value) -> String {
    let mut rendered = serde_json::to_string_pretty(value).expect("projection serializes");
    rendered.push('\n');
    rendered
}

/// `transaction-state-ownership`.
#[must_use]
pub fn transaction_state_ownership_json() -> String {
    let mut projection = base("Transaction state ownership inventory");
    projection["entry_count"] = serde_json::json!(17);
    projection["reference_patterns"] = serde_json::json!([
        "RepairTransactionLedger clone-and-swap (single aggregate publication)",
        "InMemoryTransactionBackend TransactionStateSet clone-and-swap"
    ]);
    projection["closed_gaps"] = serde_json::json!([
        "GAP-P30-1 ledger/stream publication boundary",
        "GAP-P30-2 fact/domain/index aggregate",
        "GAP-P30-3 protected witness domain guard",
        "GAP-P30-4 sealed current revision",
        "GAP-P30-5 commit recovery query surface",
        "GAP-P30-6 storage contract and durability honesty"
    ]);
    render(&projection)
}

/// `protected-append-atomicity`.
#[must_use]
pub fn protected_append_atomicity_json() -> String {
    let stages = af_audit_runtime::protected_transaction::TransactionFaultStage::ALL;
    let mut projection = base("Protected append atomicity");
    projection["coordinator"] = serde_json::json!(
        "ProtectedAppendTransactionCoordinator owns stream plus ledger behind one publication"
    );
    projection["pipeline_stages"] = serde_json::json!(
        stages
            .iter()
            .map(|stage| stage.as_str())
            .collect::<Vec<_>>()
    );
    projection["pre_publication_codes"] = serde_json::json!({
        "candidate_invalid": "TIV-003",
        "publication_rejected": "TIV-004",
        "head_cas_conflict": "TIV-005",
        "permit_reuse_record": "TIV-006",
        "permit_reuse_transaction": "TIV-007",
        "working_set_corrupted": "TIV-008"
    });
    projection["atomicity_claim"] = serde_json::json!(
        "SINGLE_PROCESS_MODEL_TRANSACTION_ATOMICITY only; no crash, filesystem or distributed guarantee"
    );
    render(&projection)
}

/// `commit-fact-integrity`.
#[must_use]
pub fn commit_fact_integrity_json() -> String {
    let faults = af_audit_runtime::p30_matrix::p30_fault_matrix();
    let mut projection = base("Commit fact, domain and index aggregate integrity");
    projection["working_set_fields"] = serde_json::json!([
        "facts",
        "generation",
        "staged",
        "fact_domains",
        "protected_index",
        "transaction_index"
    ]);
    projection["fault_matrix_total"] = serde_json::json!(faults.len());
    projection["aggregate_codes"] = serde_json::json!({
        "fact_without_domain": "TIV-009",
        "fact_without_index": "TIV-010",
        "generation_mismatch": "TIV-011",
        "dangling_index": "TIV-012",
        "witness_domain_missing": "TIV-013",
        "publication_rejected": "TIV-014",
        "working_set_corrupted": "TIV-015"
    });
    render(&projection)
}

/// `authority-revision-freshness`.
#[must_use]
pub fn authority_revision_freshness_json() -> String {
    let mut projection = base("Current authority revision provenance");
    projection["sealed_verdict"] = serde_json::json!(
        "CurrentAuthorityRevision minted only by TestAuthoritySourceRegistry::resolve_current_revision"
    );
    projection["rule"] = serde_json::json!(
        "CALLER_EXPECTED_REVISION can never substitute for CURRENT_AUTHORITY_REVISION"
    );
    projection["rejection_codes"] = serde_json::json!({
        "caller_supplied_current": "TIV-016",
        "current_advanced": "TIV-017",
        "foreign_authority": "TIV-018",
        "source_replaced": "TIV-019",
        "store_owner_takeover": "TIV-020",
        "resolution_missing": "TIV-021"
    });
    render(&projection)
}

/// `recovery-lineage`.
#[must_use]
pub fn recovery_lineage_json() -> String {
    let mut projection = base("Unified recovery lineage");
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
    projection["evidence_levels"] = serde_json::json!([
        "PROCESS_LOCAL_MODEL",
        "TEST_ONLY_SNAPSHOT",
        "VOLATILE_STATE_LOST",
        "PRODUCTION_DURABLE_UNVERIFIED"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "ack_lost_not_not_applied": "TIV-022",
        "lineage_broken": "TIV-023",
        "snapshot_stale": "TIV-024",
        "snapshot_inconsistent": "TIV-025",
        "volatile_claimed_durable": "TIV-026",
        "blind_retry_unknown": "TIV-027",
        "evidence_insufficient": "TIV-028"
    });
    render(&projection)
}

/// `fault-injection`.
#[must_use]
pub fn fault_injection_json() -> String {
    let faults = af_audit_runtime::p30_matrix::p30_fault_matrix();
    let threats = af_audit_runtime::p30_matrix::p30_threat_matrix();
    let mut projection = base("Deterministic fault injection model");
    projection["fault_count"] = serde_json::json!(faults.len());
    projection["threat_count"] = serde_json::json!(threats.len());
    projection["discipline"] = serde_json::json!([
        "explicit enum injection, never sleep, thread timing or process kill",
        "every pre-publication fault is asserted to leave all owners unchanged",
        "ACK faults commit state and require query-only recovery",
        "corruption simulations are crate-internal and test-only"
    ]);
    render(&projection)
}

/// `storage-contract`.
#[must_use]
pub fn storage_contract_json() -> String {
    use af_audit_runtime::storage_contract::StoreDurabilityClass;
    let classes = [
        StoreDurabilityClass::PureInMemory,
        StoreDurabilityClass::DeterministicSnapshotSimulation,
        StoreDurabilityClass::LocalFileDurableCandidate,
        StoreDurabilityClass::SqlTransactionCandidate,
        StoreDurabilityClass::MultiProcessAuthorityCandidate,
    ];
    let mut projection = base("Replaceable transaction storage contract");
    projection["capability_matrix"] = serde_json::json!(
        classes
            .iter()
            .map(|class| serde_json::json!({
                "class": class.as_str(),
                "implemented": class.is_implemented()
            }))
            .collect::<Vec<_>>()
    );
    projection["reference_store"] = serde_json::json!("InMemoryTransactionStateStore");
    projection["forbidden_claims"] = serde_json::json!([
        "fsync_succeeded",
        "durable_commit_ack",
        "process_restart_recovered",
        "production_linearization_verified"
    ]);
    projection["rejection_codes"] = serde_json::json!({
        "durable_capability_unsupported": "TIV-029",
        "store_cas_conflict": "TIV-030",
        "owner_fence_rejected": "TIV-031",
        "in_memory_masquerades_durable": "TIV-032",
        "duplicate_state_machine": "TIV-033"
    });
    render(&projection)
}

/// `approval-readiness`.
#[must_use]
pub fn approval_readiness_json() -> String {
    let mut projection = base("P30 approval readiness");
    projection["ratified_decisions"] = serde_json::json!(0);
    projection["field_closed"] = serde_json::json!(0);
    projection["machine_registered"] = serde_json::json!(0);
    projection["conformance_frozen"] = serde_json::json!(0);
    projection["allowed_claims"] = serde_json::json!([
        "PROTECTED_APPEND_TRANSACTION_MODEL_VERIFIED",
        "COMMIT_FACT_AGGREGATE_INTEGRITY_VERIFIED",
        "CURRENT_AUTHORITY_REVISION_MODEL_VERIFIED",
        "TRANSACTION_RECOVERY_LINEAGE_MODEL_VERIFIED",
        "DETERMINISTIC_FAULT_INJECTION_VERIFIED",
        "STORAGE_INTERFACE_CONTRACT_DEFINED",
        "LOCAL_DURABLE_PROTOTYPE_REVIEWED",
        "RELEASE_SECURITY_SURFACE_TESTED"
    ]);
    projection["forbidden_claims"] = serde_json::json!([
        "PRODUCTION_DURABLE_ATOMICITY_VERIFIED",
        "PROCESS_RESTART_RECOVERY_VERIFIED",
        "DURABLE_BACKEND_APPROVED",
        "PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED",
        "RUNTIME_WIRE_FROZEN"
    ]);
    projection["vocabulary_range"] = serde_json::json!({
        "first": TransactionIntegrityError::ConsumptionWithoutAppend.code(),
        "last": TransactionIntegrityError::ReleaseReadinessIncorrectlyOpened.code(),
        "pcv_note": "PCV-001..032 retained; TIV registered after full-repo prefix audit found no collision"
    });
    projection["release_readiness"] = serde_json::json!("RELEASE_BLOCKED");
    render(&projection)
}
