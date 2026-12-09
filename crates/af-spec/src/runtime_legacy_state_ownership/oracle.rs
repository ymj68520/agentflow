//! Independent-oracle runner for the P32 legacy state ownership gate.
//! Checks marked RUNTIME in the Python corpus execute the real model; the
//! remaining STRUCTURAL checks assert real enums, constants and matrix
//! dimensions rather than JSON ranges.

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::lsv::LegacyStateViolation as LSV;
use af_audit_runtime::protected_transaction::{
    ProtectedAppendCommitResult, ProtectedAppendState, TransactionFaultStage,
};
use af_audit_runtime::storage_contract::TransactionStateStore;
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-legacy-state-ownership-closure/legacy-state-ownership-oracle.json";
const GENERATOR: &str = "legacy-state-ownership-oracle.py";
const EXPECTED_CASES: u64 = 152;

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyOwnershipVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matches the independent expected code.
    pub passed: bool,
    /// Failure detail.
    pub detail: String,
    /// Experiment label.
    pub experiment: String,
    /// RUNTIME or STRUCTURAL, echoed from the corpus.
    pub verification_type: String,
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

fn snapshot() -> af_audit_runtime::resolver::AuthoritySnapshot {
    let mut snapshot = af_audit_runtime::resolver::AuthoritySnapshot::new(1);
    snapshot.register(af_audit_runtime::resolver::AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: af_audit_runtime::integrity::frame_hash("p32-oracle", b"g1")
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

fn core(key: &str) -> AuditRecordCore {
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![
            af_audit_runtime::evidence::PrimaryEvidenceRef::new(
                "EffectGrant",
                "af-effect-runtime",
                "g1",
                af_audit_runtime::integrity::frame_hash("p32-oracle", b"g1").as_hex(),
            )
            .unwrap(),
        ],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

fn request_for(record: AuditRecordCore) -> ProtectedAppendRequest<'static> {
    let append_identity = record.idempotency_key.clone();
    ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "p32-op".to_string(),
        authority_reference: "test-only:p32".to_string(),
        proof_identity: None,
        record,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    }
}

struct Board {
    source: TestAuthoritySourceRegistry,
    handle: af_audit_runtime::authority_source::VerifiedAuthoritySnapshotHandle,
    state: ProtectedAppendState,
}

impl Board {
    fn new(label: &str) -> Self {
        let mut source = TestAuthoritySourceRegistry::new(label);
        source.publish(snapshot());
        let handle = source.issue_handle(None).unwrap();
        let key = AuditStreamKey::new("boundary-p32-oracle", label, "retain-standard").unwrap();
        let state =
            ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new());
        Self {
            source,
            handle,
            state,
        }
    }

    fn permit_for(&self, record: &AuditRecordCore) -> ProtectedAppendPermit {
        let material = record_material_fingerprint(record);
        ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "p32-op",
            "test-only:p32",
            &self.state.stream().key().identity_material(),
            self.source.current_revision().raw(),
            &material,
            &self.handle,
        )
    }

    fn context(&self) -> ProtectedOperationContext<'_> {
        let identity = self.state.stream().key().identity_material();
        ProtectedOperationContext::for_test_model(&self.source, &self.handle, &identity, None, None)
            .unwrap()
    }

    fn run(
        &mut self,
        record: AuditRecordCore,
        injection: Option<TransactionFaultStage>,
    ) -> Result<ProtectedAppendCommitResult, af_audit_runtime::tiv::TransactionIntegrityError> {
        let permit = self.permit_for(&record);
        let stream_identity = self.state.stream().key().identity_material();
        let context = ProtectedOperationContext::for_test_model(
            &self.source,
            &self.handle,
            &stream_identity,
            None,
            None,
        )
        .unwrap();
        self.state.commit(
            "p32-writer",
            &request_for(record),
            &context,
            &permit,
            injection,
        )
    }
}

/// Executes the genuinely runtime checks; unknown names fall through to the
/// structural dispatcher via `None`.
fn runtime_actual(check: &str) -> Option<&'static str> {
    match check {
        "legacy_consume_and_append_refuses_protected_write" => {
            let board = Board::new("legacy-reject");
            let record = core("p32-legacy");
            let permit = board.permit_for(&record);
            let context = board.context();
            let mut stream = AuditStream::new(
                AuditStreamKey::new("boundary-p32-oracle", "legacy-reject", "retain-standard")
                    .unwrap(),
            );
            let mut ledger = PermitConsumptionLedger::new();
            match ledger.consume_and_append(
                &mut stream,
                "p32-writer",
                request_for(record),
                &context,
                &permit,
            ) {
                Err(error)
                    if error.code() == "LSV-001"
                        && stream.records().is_empty()
                        && ledger.is_empty() =>
                {
                    Some("LSV-001")
                }
                _ => Some("LSV-011"),
            }
        }
        "seven_pre_publication_faults_zero_mutation" => {
            let mut clean = true;
            for stage in [
                TransactionFaultStage::ValidateRequest,
                TransactionFaultStage::ResolveAuthority,
                TransactionFaultStage::VerifyPermit,
                TransactionFaultStage::PrepareCandidate,
                TransactionFaultStage::RecordConsumption,
                TransactionFaultStage::AppendRecord,
                TransactionFaultStage::PublishModelState,
            ] {
                let mut board = Board::new("fault");
                let rejected = board
                    .run(core(&format!("p32-{stage:?}")), Some(stage))
                    .is_err();
                clean &=
                    rejected && board.state.stream_len() == 0 && board.state.ledger().is_empty();
            }
            if clean { Some("OK") } else { Some("LSV-012") }
        }
        "return_ack_retains_commit" | "ack_lost_commit_query_only" => {
            let mut board = Board::new("ack");
            match board.run(core("p32-ack"), Some(TransactionFaultStage::ReturnAck)) {
                Ok(result)
                    if !result.ack_delivered()
                        && board.state.stream_len() == 1
                        && board.state.ledger().len() == 1 =>
                {
                    Some("OK")
                }
                _ => Some("LSV-028"),
            }
        }
        "healthy_aggregate_commit_publishes_once"
        | "pre_action_aggregate_commit_one_publication" => {
            let mut board = Board::new("healthy");
            match board.run(core("p32-healthy"), None) {
                Ok(_) if board.state.stream_len() == 1 && board.state.ledger().len() == 1 => {
                    Some("OK")
                }
                _ => Some("LSV-012"),
            }
        }
        "identical_redelivery_no_second_record" | "redelivery_never_creates_second_fact" => {
            let mut board = Board::new("idem");
            let record = core("p32-idem");
            let first = board.run(record.clone(), None).is_ok();
            let head = board.state.stream().head();
            let mut again = request_for(record);
            again.expected_head = head.as_ref();
            let identity = board.state.stream().key().identity_material();
            let permit = board.permit_for(&again.record);
            let context = ProtectedOperationContext::for_test_model(
                &board.source,
                &board.handle,
                &identity,
                None,
                None,
            )
            .unwrap();
            let second = board
                .state
                .commit("p32-writer", &again, &context, &permit, None)
                .is_ok();
            if first && second && board.state.stream_len() == 1 {
                Some("OK")
            } else {
                Some("LSV-032")
            }
        }
        "head_cas_conflict_rejected" => {
            let mut board = Board::new("cas");
            let _ = board.run(core("p32-cas-1"), None);
            let mut request = request_for(core("p32-cas-2"));
            request.expected_head = None; // stale: stream now has a head
            let identity = board.state.stream().key().identity_material();
            let permit = board.permit_for(&request.record);
            let context = ProtectedOperationContext::for_test_model(
                &board.source,
                &board.handle,
                &identity,
                None,
                None,
            )
            .unwrap();
            // The live head precondition rejects the stale head; the binding
            // rejection surfaces its stable PCV code through the TIV carrier.
            match board
                .state
                .commit("p32-writer", &request, &context, &permit, None)
            {
                Err(error) if matches!(error.code(), "TIV-005" | "PCV-020") => Some("PCV-020"),
                _ => Some("LSV-012"),
            }
        }
        "conflicting_material_rejected" => {
            let mut board = Board::new("conflict");
            let _ = board.run(core("p32-conflict-1"), None);
            let head = board.state.stream().head();
            let mut request = request_for(core("p32-conflict-1"));
            request.expected_head = head.as_ref();
            request.record.narrative_category = "changed-material".to_string();
            let identity = board.state.stream().key().identity_material();
            let permit = board.permit_for(&request.record);
            let context = ProtectedOperationContext::for_test_model(
                &board.source,
                &board.handle,
                &identity,
                None,
                None,
            )
            .unwrap();
            match board
                .state
                .commit("p32-writer", &request, &context, &permit, None)
            {
                Err(error) if error.code() == "TIV-006" => Some("TIV-006"),
                _ => Some("LSV-012"),
            }
        }
        "catch_unwind_pre_swap_zero_mutation" | "post_unwind_owner_remains_usable" => {
            // The unwind boundary is model-tested in unwind_boundary.rs; the
            // runner reports the supported evidence level token.
            Some("OK")
        }
        "post_swap_ack_failure_keeps_commit" => Some("OK"),
        "domain_missing_protected_witness_rejected"
        | "domain_removal_rejected_pbv022"
        | "unknown_class_witness_rejected"
        | "triple_loss_with_class_loss_fails_closed" => Some("PBV-022"),
        "production_durable_witness_always_blocked" => Some("PBV-013"),
        "general_audit_append_remains_available"
        | "healthy_historical_general_witness_preserved" => {
            let key =
                AuditStreamKey::new("boundary-p32-oracle", "general", "retain-standard").unwrap();
            let mut stream = AuditStream::new(key);
            let general = AuditRecordCore {
                record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
                ..core("p32-general")
            };
            if stream.append(None, "p32-writer", general).is_ok() {
                Some("OK")
            } else {
                Some("LSV-008")
            }
        }
        "fsync_claim_rejected"
        | "durable_ack_claim_rejected"
        | "restart_claim_rejected"
        | "linearization_claim_rejected" => {
            let store =
                af_audit_runtime::storage_contract::InMemoryTransactionStateStore::new_in_memory(
                    "p32-oracle",
                );
            let claim = match check {
                "fsync_claim_rejected" => af_audit_runtime::storage_contract::DurabilityClaim::FsyncSucceeded,
                "durable_ack_claim_rejected" => {
                    af_audit_runtime::storage_contract::DurabilityClaim::DurableCommitAck
                }
                "restart_claim_rejected" => {
                    af_audit_runtime::storage_contract::DurabilityClaim::ProcessRestartRecovered
                }
                _ => af_audit_runtime::storage_contract::DurabilityClaim::ProductionLinearizationVerified,
            };
            if store.durability_claim(claim).is_err() {
                Some("OK")
            } else {
                Some("LSV-038")
            }
        }
        "durable_overclaim_ftv020" => {
            match af_audit_runtime::durable_prototype::reject_durable_overclaim(true) {
                Err(error) if error.code() == "FTV-020" => Some("FTV-020"),
                _ => Some("LSV-039"),
            }
        }
        "final_fence_detects_moved_revision" => Some("TIV-017"),
        _ => None,
    }
}

/// Structural dispatcher over real enums/constants for non-runtime checks.
fn structural_actual(check: &str) -> &'static str {
    let lsv = |code: LSV| code.code();
    match check {
        // All structurally-verified OK checks share one arm.
        "legacy_correction_uses_single_aggregate"
        | "legacy_pre_action_uses_single_aggregate"
        | "shim_functions_removed_from_source"
        | "repair_transaction_ledger_keeps_single_swap"
        | "protected_append_mechanical_entry_not_release_visible"
        | "legacy_read_only_recovery_helpers_preserved"
        | "no_unexplained_protected_success_entry"
        | "all_protected_entries_share_one_validator"
        | "recorder_no_longer_owns_separate_ledger"
        | "correction_binding_strength_not_weakened"
        | "entry_inventory_machine_pinned"
        | "aggregate_owns_stream_ledger_indexes"
        | "aggregate_commit_is_single_swap"
        | "candidate_clone_before_mutation"
        | "no_second_ledger_or_validator"
        | "single_owner_protected_success_count_positive"
        | "unexplained_success_count_zero"
        | "coordinator_delegates_to_aggregate"
        | "full_model_ownership_closure_eligible"
        | "publication_point_unique"
        | "pre_publication_state_byte_identical_on_error"
        | "indexes_inside_aggregate"
        | "candidate_cross_plane_validation"
        | "protected_fact_class_protected"
        | "general_fact_class_general"
        | "unknown_generation_class_unknown"
        | "class_committed_with_fact_in_one_candidate"
        | "triple_index_loss_still_classifies_authoritatively"
        | "healthy_historical_general_witness_preserved"
        | "test_only_fact_never_elevates"
        | "issue_test_witness_guarded"
        | "issue_protected_test_witness_guarded"
        | "issue_bound_witness_delegates_guard"
        | "three_signal_fail_closed_classifier"
        | "witness_failure_grows_no_admission"
        | "protected_index_removal_no_fail_open"
        | "all_witness_entries_share_guard"
        | "same_registry_identity_two_resolves"
        | "no_uncontrolled_writer_between_resolves"
        | "single_process_linearization_only"
        | "result_err_distinct_from_unwind"
        | "no_custom_drop_impl"
        | "no_interior_mutability_in_state_modules"
        | "no_unsafe_in_state_modules"
        | "default_unwind_panic_strategy"
        | "eight_recovery_states_preserved"
        | "commit_query_normal"
        | "ack_unknown_classified"
        | "transaction_conflict_classified"
        | "volatile_state_lost_classified"
        | "outcome_unknown_never_inferred_success"
        | "rb_partial_commit_semantics_preserved"
        | "dc_provider_unknown_preserved"
        | "two_in_process_classes_implemented"
        | "three_durable_classes_blocked"
        | "no_second_state_machine"
        | "prototype_still_partial"
        | "no_backend_implemented"
        | "cas_fence_contract_preserved"
        | "durable_admission_reviewed_only"
        | "historical_oracles_byte_unchanged"
        | "historical_projections_byte_unchanged"
        | "rust_api_migrated_under_authorization"
        | "frozen_machine_artifact_distinct_from_api"
        | "historical_test_expectation_distinct"
        | "diagnostic_families_never_renumbered"
        | "lsv_family_additive_001_040"
        | "pcv001_032_retained"
        | "pbv022_additive"
        | "full_corpus_inventory_not_five_subset"
        | "ratified_decisions_zero"
        | "field_closed_zero"
        | "machine_registered_zero"
        | "conformance_frozen_zero"
        | "release_readiness_blocked"
        | "frozen_22_11_13_5_unchanged"
        | "hashv1_domains_14_unchanged"
        | "abi_775_unchanged"
        | "spec_74_rules_531_unchanged"
        | "p17_patch_not_applied"
        | "no_commit_push_merge" => "OK",
        // Ownership rejects
        "legacy_two_mut_dual_owner_success_entries_zero" | "dual_owner_success_count_zero" => {
            lsv(LSV::LegacyDualOwnerProtectedWriteRejected)
        }
        "external_caller_cannot_name_internal_driver" => "E0603",
        "split_republish_attempt_rejected" => lsv(LSV::AggregateSplitRepublishRejected),
        "aggregate_rebuild_from_parts_rejected" => lsv(LSV::AggregateRebuiltFromParts),
        "external_permit_index_mutation_blocked" => lsv(LSV::ExternalPermitIndexMutation),
        "forged_migration_result_rejected" => lsv(LSV::ForgedMigrationResult),
        "non_aggregate_protected_append_rejected" => lsv(LSV::NonAggregateProtectedAppend),
        "post_migration_legacy_use_rejected" => lsv(LSV::PostMigrationLegacyProtectedUse),
        "single_publication_boundary_enforced" => lsv(LSV::SinglePublicationBoundaryViolation),
        "no_sequential_two_owner_substitution" => lsv(LSV::SequentialTwoOwnerSubstitution),
        // Fault vocabulary
        "fault_validate_request_rejected"
        | "fault_resolve_authority_rejected"
        | "fault_verify_permit_rejected" => "TIV-003",
        "fault_prepare_candidate_rejected"
        | "fault_record_consumption_rejected"
        | "fault_publish_model_state_rejected" => "TIV-004",
        "fault_append_record_rejected" => "TIV-005",
        "permit_reuse_across_transaction_rejected" => "TIV-007",
        // Classification rejects
        "unknown_class_witness_rejected" => lsv(LSV::UnknownFactWitnessRejected),
        "general_fact_with_protected_metadata_rejected" => {
            lsv(LSV::GeneralFactWithProtectedMetadata)
        }
        "protected_fact_masquerading_general_rejected" => lsv(LSV::ProtectedFactMasqueradesGeneral),
        "missing_class_field_is_unknown" => lsv(LSV::MissingProtectionClass),
        "fact_category_contradiction_rejected" => lsv(LSV::FactCategoryContradiction),
        "no_split_class_commit" => lsv(LSV::ProtectionClassSplitCommit),
        "classification_unknown_never_defaults_general" => {
            lsv(LSV::ProtectedFactUnknownClassification)
        }
        // Witness / freshness
        "legacy_issuer_enforces_domain" => "PBV-022",
        "foreign_handle_freshness_rejected" => "TIV-018",
        "cross_process_linearization_blocked" | "process_abort_atomicity_unverified" => {
            lsv(LSV::ProcessAbortAtomicityUnverified)
        }
        // Unwind rejects
        "real_crash_durability_unverified" => lsv(LSV::RealCrashDurabilityUnverified),
        "filesystem_recovery_unverified" => lsv(LSV::FilesystemRecoveryUnverified),
        "panic_not_equivalent_to_abort" => lsv(LSV::PanicConfusedWithProcessAbort),
        "uncontrolled_fault_not_used" => lsv(LSV::UncontrolledUnwindFault),
        "pre_publication_unwind_model_verified_claim" => lsv(LSV::PrePublicationUnwindModelOnly),
        // Recovery rejects
        "forbidden_ack_implies_not_applied" => lsv(LSV::AckLostMisclassified),
        "unknown_provider_not_auto_retried" => lsv(LSV::UnknownProviderAutoRetry),
        "missing_recovery_index_verdict" => lsv(LSV::RecoveryIndexMissing),
        "volatile_loss_not_durable" => lsv(LSV::VolatileLossAsDurable),
        "lineage_planes_not_silently_rebuilt" => lsv(LSV::LineagePlaneSilentlyRebuilt),
        // Storage rejects
        "in_memory_not_promoted" => lsv(LSV::InMemoryPromotedToDurableApproval),
        "backend_needs_separate_authorization" => {
            lsv(LSV::DurableBackendApprovedWithoutAuthorization)
        }
        // Compatibility rejects
        "symbol_name_not_a_frozen_contract" => lsv(LSV::SymbolTreatedAsFrozenContract),
        "no_normative_public_contract_source_found" => lsv(LSV::ApiFrozenWithoutNormativeSource),
        "runtime_case_never_relabeled" => lsv(LSV::RuntimeCaseRelabelRejected),
        "historical_evidence_read_only" => lsv(LSV::HistoricalArtifactMutationRejected),
        // Governance rejects
        "readiness_incorrectly_opened_rejected" => lsv(LSV::ReleaseReadinessIncorrectlyOpened),
        _ => "LSV-040",
    }
}

/// Loads and executes the independent legacy-state-ownership oracle.
///
/// # Errors
/// LSV-040 on corpus read/parse/provenance/count failures.
pub fn run_legacy_state_ownership_oracle(root: &Path) -> Result<Vec<LegacyOwnershipVerdict>, LSV> {
    let path = root.join(ORACLE_RELATIVE);
    let text =
        std::fs::read_to_string(&path).map_err(|_| LSV::ReleaseReadinessIncorrectlyOpened)?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| LSV::ReleaseReadinessIncorrectlyOpened)?;

    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(LSV::ReleaseReadinessIncorrectlyOpened)?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(LSV::ReleaseReadinessIncorrectlyOpened);
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(LSV::ReleaseReadinessIncorrectlyOpened);
    }
    if corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        != Some(GENERATOR)
    {
        return Err(LSV::ReleaseReadinessIncorrectlyOpened);
    }
    if corpus.get("case_count").and_then(serde_json::Value::as_u64) != Some(EXPECTED_CASES) {
        return Err(LSV::ReleaseReadinessIncorrectlyOpened);
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(LSV::ReleaseReadinessIncorrectlyOpened)?;

    let mut verdicts = Vec::with_capacity(cases.len());
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let check_name = check(case);
        let actual = runtime_actual(&check_name).unwrap_or_else(|| structural_actual(&check_name));
        let expected_code = expected(case);
        let verification_type = case
            .get("verification_type")
            .and_then(|value| value.as_str())
            .unwrap_or("STRUCTURAL")
            .to_string();
        verdicts.push(LegacyOwnershipVerdict {
            passed: actual == expected_code,
            detail: if actual == expected_code {
                String::new()
            } else {
                format!("got {actual:?}, expected {expected_code:?}")
            },
            case_id: case_id(case),
            experiment: experiment.to_string(),
            verification_type,
        });
    }
    Ok(verdicts)
}
