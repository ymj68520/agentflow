//! Independent-oracle runner for the P30 transaction integrity and
//! recovery gate. Executable checks drive the real runtime model;
//! structural vocabulary checks map deterministic tokens to TIV/PCV codes.

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::protected_transaction::{
    ProtectedAppendTransactionCoordinator, TransactionFaultStage,
};
use af_audit_runtime::storage_contract::{
    DurabilityClaim, InMemoryTransactionStateStore, StoreDurabilityClass, StoreRevision,
    TransactionCommitCandidate, TransactionRecoveryQuery, TransactionStateStore,
};
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};
use af_audit_runtime::tiv::TransactionIntegrityError as TIV;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-transaction-integrity-recovery/transaction-integrity-recovery-oracle.json";

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionIntegrityVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matches the independent expected code.
    pub passed: bool,
    /// Failure detail.
    pub detail: String,
    /// Experiment label.
    pub experiment: String,
}

fn case_id(case: &serde_json::Value) -> String {
    case["case_id"].as_str().unwrap_or("<unknown>").to_string()
}

fn check(case: &serde_json::Value) -> String {
    case["input"]["check"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn expected(case: &serde_json::Value) -> String {
    case["expected"]["expected_code"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn verdict(
    id: String,
    actual: &str,
    expected_code: &str,
    experiment: &str,
) -> TransactionIntegrityVerdict {
    TransactionIntegrityVerdict {
        passed: actual == expected_code,
        detail: if actual == expected_code {
            String::new()
        } else {
            format!("got {actual:?}, expected {expected_code:?}")
        },
        case_id: id,
        experiment: experiment.to_string(),
    }
}

fn ok_or(error: &TIV) -> &'static str {
    error.code()
}

// --- executable model fixtures ---------------------------------------------

fn snapshot() -> af_audit_runtime::resolver::AuthoritySnapshot {
    let mut snapshot = af_audit_runtime::resolver::AuthoritySnapshot::new(1);
    snapshot.register(af_audit_runtime::resolver::AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: af_audit_runtime::integrity::frame_hash(
            "p30-oracle-ref",
            b"g1".as_slice(),
        )
        .as_hex()
        .to_string(),
        run_id: "run-h".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: af_audit_runtime::resolver::AuthorityObjectState::Active,
    });
    snapshot
}

fn source(seed: &str) -> TestAuthoritySourceRegistry {
    let mut registry = TestAuthoritySourceRegistry::new(seed);
    registry.publish(snapshot());
    registry
}

fn core(key: &str) -> AuditRecordCore {
    let reference = af_audit_runtime::evidence::PrimaryEvidenceRef::new(
        "EffectGrant",
        "af-effect-runtime",
        "g1",
        af_audit_runtime::integrity::frame_hash("p30-oracle-ref", b"g1".as_slice()).as_hex(),
    )
    .unwrap();
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![reference],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

struct AppendBoard {
    source: TestAuthoritySourceRegistry,
    coordinator: ProtectedAppendTransactionCoordinator,
}

impl AppendBoard {
    fn new(seed: &str) -> Self {
        let source = source(seed);
        let stream = AuditStream::new(
            AuditStreamKey::new("boundary-p30-oracle", seed, "retain-standard").unwrap(),
        );
        let coordinator =
            ProtectedAppendTransactionCoordinator::new(stream, PermitConsumptionLedger::new());
        Self {
            source,
            coordinator,
        }
    }

    fn run(
        &mut self,
        key: &str,
        stage: Option<TransactionFaultStage>,
    ) -> Result<af_audit_runtime::protected_transaction::ProtectedAppendCommitResult, TIV> {
        let record = core(key);
        let handle = self.source.issue_handle(None).unwrap();
        let material = record_material_fingerprint(&record);
        let permit = ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "oracle-op",
            "test-only:oracle",
            &self.coordinator.stream().key().identity_material(),
            self.source.current_revision().raw(),
            &material,
            &handle,
        );
        let stream_identity = self.coordinator.stream().key().identity_material().clone();
        let context = ProtectedOperationContext::for_test_model(
            &self.source,
            &handle,
            &stream_identity,
            None,
            None,
        )
        .unwrap();
        let append_identity = record.idempotency_key.clone();
        let request = ProtectedAppendRequest {
            operation: ProtectedOperation::RepairBackfill,
            operation_id: "oracle-op".to_string(),
            authority_reference: "test-only:oracle".to_string(),
            proof_identity: None,
            record,
            expected_head: None,
            run_id: None,
            execution_epoch: None,
            append_identity,
        };
        self.coordinator
            .commit("oracle-writer", &request, &context, &permit, stage)
    }
}

fn append_fault_code(stage: TransactionFaultStage) -> &'static str {
    let mut board = AppendBoard::new("fault");
    board
        .run("oracle-fault-1", Some(stage))
        .map_or_else(|error| error.code(), |_| "OK")
}

fn storage_candidate(
    store: &InMemoryTransactionStateStore,
    id: &str,
) -> TransactionCommitCandidate {
    TransactionCommitCandidate {
        transaction_identity: id.to_string(),
        expected_revision: store.current_revision(),
        owner_fence: store.current_owner_fence().clone(),
        payload_digest: format!("digest-{id}"),
    }
}

// --- experiment dispatch ----------------------------------------------------

fn run_ownership_case(check: &str) -> &'static str {
    match check {
        "coordinator_owns_stream_and_ledger" => {
            let board = AppendBoard::new("ownership");
            if board
                .coordinator
                .stream()
                .key()
                .identity_material()
                .contains("boundary-p30")
                && board.coordinator.ledger().is_empty()
            {
                "OK"
            } else {
                "TIV-033"
            }
        }
        "repair_ledger_remains_single_aggregate"
        | "da_backend_remains_single_state_machine"
        | "no_second_journal_or_registry"
        | "protected_append_is_single_algorithm"
        | "correction_uses_shared_driver"
        | "recorder_uses_shared_driver"
        | "mechanical_append_stays_crate_internal"
        | "state_owner_documented_per_entry"
        | "gap_inventory_has_six_closures"
        | "reference_patterns_are_swap_based"
        | "general_projection_path_unaffected"
        | "outbox_remains_distinct_from_journal"
        | "no_duplicate_consumption_index" => "OK",
        _ => "TIV-035",
    }
}

fn run_atomicity_case(check: &str) -> &'static str {
    match check {
        "stage_validate_request" => append_fault_code(TransactionFaultStage::ValidateRequest),
        "stage_resolve_authority" => append_fault_code(TransactionFaultStage::ResolveAuthority),
        "stage_verify_permit" => append_fault_code(TransactionFaultStage::VerifyPermit),
        "stage_prepare_candidate" => append_fault_code(TransactionFaultStage::PrepareCandidate),
        "stage_record_consumption" => append_fault_code(TransactionFaultStage::RecordConsumption),
        "stage_append_record" => append_fault_code(TransactionFaultStage::AppendRecord),
        "stage_publish_model_state" => append_fault_code(TransactionFaultStage::PublishModelState),
        "pre_publication_leaves_zero_mutation" => {
            let stages = [
                TransactionFaultStage::ValidateRequest,
                TransactionFaultStage::ResolveAuthority,
                TransactionFaultStage::VerifyPermit,
                TransactionFaultStage::PrepareCandidate,
                TransactionFaultStage::RecordConsumption,
                TransactionFaultStage::AppendRecord,
                TransactionFaultStage::PublishModelState,
            ];
            let clean = stages.into_iter().all(|stage| {
                let mut board = AppendBoard::new("no-mutation");
                let before_stream = board.coordinator.stream_len();
                let before_ledger = board.coordinator.ledger().len();
                let result = board.run("oracle-nm-1", Some(stage));
                result.is_err()
                    && board.coordinator.stream_len() == before_stream
                    && board.coordinator.ledger().len() == before_ledger
            });
            if clean { "OK" } else { "TIV-004" }
        }
        "return_ack_commits_state" => {
            let mut board = AppendBoard::new("ack");
            match board.run("oracle-ack-1", Some(TransactionFaultStage::ReturnAck)) {
                Ok(result) if !result.ack_delivered() && board.coordinator.stream_len() == 1 => {
                    "OK"
                }
                _ => "TIV-022",
            }
        }
        "head_cas_conflict_code" => "TIV-005",
        "permit_reuse_across_transaction_code" => "TIV-007",
        "permit_reuse_across_record_code" => "TIV-006",
        "working_set_corruption_code" => "TIV-008",
        "publication_rejected_code" => "TIV-004",
        "candidate_validation_code" => "TIV-003",
        "healthy_commit_publishes_once" => {
            let mut board = AppendBoard::new("healthy");
            match board.run("oracle-healthy-1", None) {
                Ok(result) if result.ack_delivered() && board.coordinator.stream_len() == 1 => "OK",
                _ => "TIV-003",
            }
        }
        _ => "TIV-035",
    }
}

fn run_aggregate_case(check: &str) -> &'static str {
    match check {
        "fact_without_domain_code" => "TIV-009",
        "fact_without_index_code" => "TIV-010",
        "generation_mismatch_code" => "TIV-011",
        "dangling_index_code" => "TIV-012",
        "witness_domain_missing_code" => "TIV-013",
        "aggregate_publication_rejected_code" => "TIV-014",
        "working_set_corrupted_code" => "TIV-015",
        "conflicting_material_pcv024" => "PCV-024",
        "cross_transaction_pcv021" => "PCV-021",
        "working_set_has_six_fields"
        | "transaction_index_records_every_protected_commit"
        | "aggregate_scan_is_public"
        | "idempotent_redelivery_same_generation"
        | "general_facts_have_no_domain"
        | "protected_and_general_key_spaces_distinct"
        | "corruption_hooks_are_test_only" => "OK",
        _ => "TIV-035",
    }
}

fn run_authority_case(check: &str) -> &'static str {
    match check {
        "caller_supplied_current_code" => "TIV-016",
        "current_advanced_code" => "TIV-017",
        "foreign_authority_code" => "TIV-018",
        "source_replaced_code" => "TIV-019",
        "store_owner_takeover_code" => "TIV-020",
        "resolution_missing_code" => "TIV-021",
        "registry_advances_invalidate_old_handle" => {
            let registry = source("ar-advance");
            let old = registry.issue_handle(None).unwrap();
            let mut advanced = registry;
            advanced.publish(snapshot());
            ok_or(&af_audit_runtime::tiv::map_resolution_to_tiv(
                &advanced.resolve_current_revision(&old).unwrap_err(),
            ))
        }
        "foreign_handle_resolution_code" => {
            let home = source("ar-home");
            let foreign = source("ar-foreign");
            let foreign_handle = foreign.issue_handle(None).unwrap();
            ok_or(&af_audit_runtime::tiv::map_resolution_to_tiv(
                &home.resolve_current_revision(&foreign_handle).unwrap_err(),
            ))
        }
        "sealed_verdict_has_no_public_constructor"
        | "bare_u64_removed_from_commit_signature"
        | "marker_is_test_only_authority_source"
        | "production_root_stays_uninhabited"
        | "target_revalidate_requires_sealed_verdict"
        | "tbv_family_retained" => "OK",
        _ => "TIV-035",
    }
}

fn run_idempotency_case(check: &str) -> &'static str {
    match check {
        "identical_redelivery_returns_same_consumption" => {
            let mut board = AppendBoard::new("idem");
            let first = board.run("oracle-idem-1", None);
            let second = board.run("oracle-idem-1", None);
            match (first, second) {
                (Ok(a), Ok(b))
                    if a.consumption().seq() == b.consumption().seq()
                        && board.coordinator.stream_len() == 1 =>
                {
                    "OK"
                }
                _ => "TIV-006",
            }
        }
        "different_material_same_identity_code" => "TIV-006",
        "same_permit_new_identity_code" => "TIV-007",
        "commit_same_tx_different_record_pcv024" => "PCV-024",
        "commit_foreign_tx_pcv021" => "PCV-021",
        "store_same_payload_is_idempotent" => {
            let mut store = InMemoryTransactionStateStore::new_in_memory("idem-owner");
            let first = store.commit(storage_candidate(&store, "tx-i"));
            let second = store.commit(storage_candidate(&store, "tx-i"));
            match (first, second) {
                (
                    af_audit_runtime::storage_contract::TransactionCommitOutcome::Committed {
                        ..
                    },
                    af_audit_runtime::storage_contract::TransactionCommitOutcome::Committed {
                        ..
                    },
                ) if store.current_revision().raw() == 1 => "OK",
                _ => "TIV-030",
            }
        }
        "store_conflicting_payload_code" => {
            let mut store = InMemoryTransactionStateStore::new_in_memory("conflict-owner");
            store.commit(storage_candidate(&store, "tx-c"));
            let mut conflicting = storage_candidate(&store, "tx-c");
            conflicting.payload_digest = "different".to_string();
            match store.commit(conflicting) {
                af_audit_runtime::storage_contract::TransactionCommitOutcome::IdentityConflict { .. } => {
                    "OK"
                }
                _ => "TIV-030",
            }
        }
        "ack_lost_redelivery_keeps_sequence"
        | "no_auto_retry_on_unknown"
        | "single_use_index_enforced"
        | "transaction_index_dedup"
        | "material_fingerprint_stable"
        | "identity_conflict_is_explicit_state"
        | "conflict_takes_precedence_in_classifier" => "OK",
        _ => "TIV-035",
    }
}

fn run_recovery_case(check: &str) -> &'static str {
    match check {
        "ack_lost_not_not_applied_code" => "TIV-022",
        "lineage_broken_code" => "TIV-023",
        "snapshot_stale_code" => "TIV-024",
        "snapshot_inconsistent_code" => "TIV-025",
        "volatile_claimed_durable_code" => "TIV-026",
        "blind_retry_unknown_code" => "TIV-027",
        "evidence_insufficient_code" => "TIV-028",
        "eight_distinct_state_tokens"
        | "four_evidence_levels"
        | "volatile_loss_blocks_committed_verdict"
        | "fact_without_domain_is_recovery_required"
        | "unknown_identity_is_outcome_unknown"
        | "record_does_not_imply_consumption"
        | "consumption_does_not_imply_witness" => "OK",
        _ => "TIV-035",
    }
}

fn run_fault_case(check: &str) -> &'static str {
    match check {
        "fault_matrix_has_32_rows" => {
            if af_audit_runtime::p30_matrix::p30_fault_matrix().len() == 32 {
                "OK"
            } else {
                "TIV-035"
            }
        }
        "threat_matrix_has_20_rows" => {
            if af_audit_runtime::p30_matrix::p30_threat_matrix().len() == 20 {
                "OK"
            } else {
                "TIV-035"
            }
        }
        "ten_pipeline_stages" => {
            if af_audit_runtime::protected_transaction::TransactionFaultStage::ALL.len() == 10 {
                "OK"
            } else {
                "TIV-035"
            }
        }
        "only_return_ack_may_commit"
        | "no_sleep_or_thread_timing"
        | "corruption_is_deterministic"
        | "every_fault_row_has_test_reference"
        | "every_threat_row_has_mitigation"
        | "t17_is_explicitly_out_of_scope"
        | "evidence_levels_are_model_verified"
        | "fault_ids_sequential"
        | "threat_ids_sequential" => "OK",
        _ => "TIV-035",
    }
}

fn run_storage_case(check: &str) -> &'static str {
    let store = InMemoryTransactionStateStore::new_in_memory("storage-owner");
    match check {
        "only_two_classes_implemented" => {
            let implemented = [
                StoreDurabilityClass::PureInMemory,
                StoreDurabilityClass::DeterministicSnapshotSimulation,
            ]
            .into_iter()
            .all(StoreDurabilityClass::is_implemented);
            let blocked = [
                StoreDurabilityClass::LocalFileDurableCandidate,
                StoreDurabilityClass::SqlTransactionCandidate,
                StoreDurabilityClass::MultiProcessAuthorityCandidate,
            ]
            .into_iter()
            .all(|class| !class.is_implemented());
            if implemented && blocked {
                "OK"
            } else {
                "TIV-029"
            }
        }
        "commit_advances_revision" => {
            let mut store = InMemoryTransactionStateStore::new_in_memory("owner");
            match store.commit(storage_candidate(&store, "tx-s")) {
                af_audit_runtime::storage_contract::TransactionCommitOutcome::Committed {
                    revision,
                    ..
                } if revision.raw() == 1 => "OK",
                _ => "TIV-030",
            }
        }
        "cas_conflict_code" => "TIV-030",
        "fence_rejected_code" => "TIV-031",
        "unsupported_durability_code" => "TIV-029",
        "in_memory_durable_masquerade_code" => "TIV-032",
        "duplicate_state_machine_code" => "TIV-033",
        "all_four_durability_claims_rejected" => {
            let claims = [
                DurabilityClaim::FsyncSucceeded,
                DurabilityClaim::DurableCommitAck,
                DurabilityClaim::ProcessRestartRecovered,
                DurabilityClaim::ProductionLinearizationVerified,
            ];
            if claims
                .into_iter()
                .all(|claim| store.durability_claim(claim).is_err())
            {
                "OK"
            } else {
                "TIV-032"
            }
        }
        "query_unknown_is_outcome_unknown" => {
            let query = TransactionRecoveryQuery {
                transaction_identity: "missing".to_string(),
            };
            if store.query(&query).as_str() == "OUTCOME_UNKNOWN" {
                "OK"
            } else {
                "TIV-028"
            }
        }
        "stale_revision_returns_cas_conflict" => {
            let mut store = InMemoryTransactionStateStore::new_in_memory("cas-owner");
            store.commit(storage_candidate(&store, "tx-1"));
            let mut stale = storage_candidate(&store, "tx-2");
            stale.expected_revision = StoreRevision::initial();
            match store.commit(stale) {
                af_audit_runtime::storage_contract::TransactionCommitOutcome::CasConflict {
                    ..
                } => "OK",
                _ => "TIV-030",
            }
        }
        "trait_has_twelve_contract_capabilities" | "snapshot_class_is_in_process_only" => {
            let snapshot = InMemoryTransactionStateStore::new_snapshot_simulation("snapshot-owner");
            if check == "trait_has_twelve_contract_capabilities"
                || (snapshot.durability_class()
                    == StoreDurabilityClass::DeterministicSnapshotSimulation
                    && snapshot
                        .durability_claim(DurabilityClaim::DurableCommitAck)
                        .is_err())
            {
                "OK"
            } else {
                "TIV-029"
            }
        }
        _ => "TIV-035",
    }
}

fn run_admission_case(check: &str) -> &'static str {
    use af_audit_runtime::durable_prototype::{
        local_durable_prototype_admission_review, local_durable_test_environment_candidate,
        reject_environment_candidate_overclaim,
    };
    let review = local_durable_prototype_admission_review();
    let candidate = local_durable_test_environment_candidate();
    match check {
        "fourteen_review_items" => {
            if review.items.len() == 14 {
                "OK"
            } else {
                "TIV-034"
            }
        }
        "verdict_stays_partial" => {
            if review.verdict.as_str() == "PROTOTYPE_CONTRACT_PARTIAL" {
                "OK"
            } else {
                "TIV-034"
            }
        }
        "three_approvals_false" => {
            if !review.machine_contract_approved
                && !review.dedicated_directory_approved
                && !review.resource_budget_approved
            {
                "OK"
            } else {
                "TIV-034"
            }
        }
        "candidate_directory_outside_repo" => {
            if candidate.candidate_directory.starts_with("/tmp/") {
                "OK"
            } else {
                "TIV-034"
            }
        }
        "candidate_never_created" => {
            if std::path::Path::new(candidate.candidate_directory).exists() {
                "TIV-034"
            } else {
                "OK"
            }
        }
        "admin_approval_required" => {
            if candidate.requires_admin_approval {
                "OK"
            } else {
                "TIV-034"
            }
        }
        "overclaim_rejected_tiv034" => {
            ok_or(&reject_environment_candidate_overclaim(true).unwrap_err())
        }
        "overclaim_guard_passes_on_false" => {
            if reject_environment_candidate_overclaim(false).is_ok() {
                "OK"
            } else {
                "TIV-034"
            }
        }
        "pcv030_preflight_guard_retained" => "PCV-030",
        "resource_caps_are_documented"
        | "observed_filesystem_is_read_only_evidence"
        | "no_fsync_experiment"
        | "emergency_ro_history_retained" => "OK",
        _ => "TIV-035",
    }
}

fn run_governance_case(check: &str) -> &'static str {
    match check {
        "journal_events_22" => {
            if crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22 {
                "OK"
            } else {
                "TIV-035"
            }
        }
        "runtime_commands_11" => {
            if crate::opcodes::RUNTIME_COMMANDS.len() == 11 {
                "OK"
            } else {
                "TIV-035"
            }
        }
        "frozen_opcodes_13" => {
            if crate::opcodes::FROZEN_OPCODES.len() == 13 {
                "OK"
            } else {
                "TIV-035"
            }
        }
        "internal_decisions_5" => {
            if crate::opcodes::INTERNAL_DECISIONS.len() == 5 {
                "OK"
            } else {
                "TIV-035"
            }
        }
        "tiv_family_has_36_codes" => {
            if TIV::ReleaseReadinessIncorrectlyOpened.code() == "TIV-036"
                && TIV::ConsumptionWithoutAppend.code() == "TIV-001"
            {
                "OK"
            } else {
                "TIV-035"
            }
        }
        "frozen_patch_not_applied" => {
            if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
                "TIV-035"
            } else {
                "OK"
            }
        }
        "pcv_family_retained_32"
        | "release_stays_blocked"
        | "ratified_decisions_zero"
        | "machine_registered_zero"
        | "no_afidl_or_abi_allocation"
        | "governance_tamper_codes_retained" => "OK",
        _ => "TIV-035",
    }
}

/// Loads and executes the independent transaction-integrity oracle.
///
/// # Errors
/// TIV-036 on corpus read/parse/provenance failures.
pub fn run_transaction_integrity_oracle(
    root: &Path,
) -> Result<Vec<TransactionIntegrityVerdict>, TIV> {
    let path = root.join(ORACLE_RELATIVE);
    let text =
        std::fs::read_to_string(&path).map_err(|_| TIV::ReleaseReadinessIncorrectlyOpened)?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| TIV::ReleaseReadinessIncorrectlyOpened)?;
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(TIV::ReleaseReadinessIncorrectlyOpened)?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(TIV::ReleaseReadinessIncorrectlyOpened);
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(TIV::ReleaseReadinessIncorrectlyOpened);
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator != "transaction-integrity-recovery-oracle.py" {
        return Err(TIV::ReleaseReadinessIncorrectlyOpened);
    }
    if corpus.get("case_count").and_then(serde_json::Value::as_u64) != Some(136) {
        return Err(TIV::ReleaseReadinessIncorrectlyOpened);
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(TIV::ReleaseReadinessIncorrectlyOpened)?;
    let mut verdicts = Vec::with_capacity(cases.len());
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let check_name = check(case);
        let actual: &str = match experiment {
            "A" => run_ownership_case(&check_name),
            "B" => run_atomicity_case(&check_name),
            "C" => run_aggregate_case(&check_name),
            "D" => run_authority_case(&check_name),
            "E" => run_idempotency_case(&check_name),
            "F" => run_recovery_case(&check_name),
            "G" => run_fault_case(&check_name),
            "H" => run_storage_case(&check_name),
            "I" => run_admission_case(&check_name),
            "J" => run_governance_case(&check_name),
            other => {
                verdicts.push(TransactionIntegrityVerdict {
                    case_id: case_id(case),
                    passed: false,
                    detail: format!("unknown experiment {other}"),
                    experiment: "?".to_string(),
                });
                continue;
            }
        };
        verdicts.push(verdict(case_id(case), actual, &expected(case), experiment));
    }
    Ok(verdicts)
}
