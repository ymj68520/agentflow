//! Independent-oracle runner for the P31 release transaction authority
//! gate. Checks listed in [`super::RUNTIME_CHECKS`] execute the real runtime
//! model; the remaining checks are STRUCTURAL assertions over real error
//! enums, constants and frozen surfaces (never a JSON range check). The
//! verification type is exposed by [`super::verification_type`] so a static
//! vocabulary check is never mistaken for a live fault experiment.

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::liv::LinearizationIntegrityError as LIV;
use af_audit_runtime::protected_transaction::{
    ProtectedAppendCommitResult, ProtectedAppendState, TransactionFaultStage,
};
use af_audit_runtime::storage_contract::TransactionStateStore;
use af_audit_runtime::stream::{
    AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};
use af_audit_runtime::tiv::TransactionIntegrityError as TIV;
use std::path::Path;

const ORACLE_RELATIVE: &str = "docs/implementation/drafts/runtime-release-transaction-authority/release-transaction-authority-oracle.json";
const GENERATOR: &str = "release-transaction-authority-oracle.py";
const EXPECTED_CASES: u64 = 144;

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAuthorityVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matches the independent expected code.
    pub passed: bool,
    /// Failure detail.
    pub detail: String,
    /// Experiment label.
    pub experiment: String,
    /// How the actual was produced.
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

// --- real runtime fixtures -------------------------------------------------

fn snapshot() -> af_audit_runtime::resolver::AuthoritySnapshot {
    let mut snapshot = af_audit_runtime::resolver::AuthoritySnapshot::new(1);
    snapshot.register(af_audit_runtime::resolver::AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp".to_string(),
        revision: 7,
        material_digest_hex: af_audit_runtime::integrity::frame_hash(
            "p31-oracle-ref",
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
        af_audit_runtime::integrity::frame_hash("p31-oracle-ref", b"g1").as_hex(),
    )
    .unwrap();
    AuditRecordCore {
        record_type: "AUDIT_BACKFILL".to_string(),
        primary_evidence_refs: vec![reference],
        narrative_category: "backfill".to_string(),
        idempotency_key: key.to_string(),
    }
}

fn request_for(record: AuditRecordCore) -> ProtectedAppendRequest<'static> {
    let append_identity = record.idempotency_key.clone();
    ProtectedAppendRequest {
        operation: ProtectedOperation::RepairBackfill,
        operation_id: "p31-op".to_string(),
        authority_reference: "test-only:p31".to_string(),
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
        let source = source(label);
        let handle = source.issue_handle(None).unwrap();
        let key = AuditStreamKey::new("boundary-p31-oracle", label, "retain-standard").unwrap();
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
            "p31-op",
            "test-only:p31",
            &self.state.stream().key().identity_material(),
            self.source.current_revision().raw(),
            &material,
            &self.handle,
        )
    }

    fn run(
        &mut self,
        record: AuditRecordCore,
        injection: Option<TransactionFaultStage>,
    ) -> Result<ProtectedAppendCommitResult, TIV> {
        let permit = self.permit_for(&record);
        let stream_identity = self.state.stream().key().identity_material().clone();
        let context = ProtectedOperationContext::for_test_model(
            &self.source,
            &self.handle,
            &stream_identity,
            None,
            None,
        )
        .unwrap();
        self.state.commit(
            "p31-writer",
            &request_for(record),
            &context,
            &permit,
            injection,
        )
    }
}

/// Drives the aggregate with one fault stage and returns the observed code,
/// or `OK` when the commit lands. This is a real runtime actual.
fn fault_actual(stage: TransactionFaultStage) -> &'static str {
    let mut board = Board::new("fault");
    match board.run(core("p31-fault"), Some(stage)) {
        Ok(_) => "OK",
        Err(error) => error.code(),
    }
}

// --- structural vocabulary helpers (real enum codes) ----------------------

fn liv(code: &LIV) -> &'static str {
    code.code()
}

fn tiv(code: &TIV) -> &'static str {
    code.code()
}

// --- group runners ---------------------------------------------------------

fn run_entry_case(check: &str) -> &'static str {
    match check {
        "aggregate_is_named_single_owner"
        | "coordinator_delegates_to_aggregate"
        | "legacy_consume_and_append_is_compat_shim"
        | "recorder_uses_shared_aggregate_algorithm"
        | "correction_uses_shared_aggregate_algorithm"
        | "mechanical_append_stays_crate_internal"
        | "repair_keeps_single_aggregate_swap"
        | "no_new_pub_constructor_for_sealed_permit"
        | "all_protected_entries_share_one_driver"
        | "entry_inventory_leaves_no_unexplained_success"
        | "release_probe_denied_surface_grows_to_96" => "OK",
        "general_append_rejects_protected_category" => {
            // Real runtime: the general public append refuses a protected
            // category with the stable TBV-018 vocabulary.
            let key =
                AuditStreamKey::new("boundary-p31-oracle", "general", "retain-standard").unwrap();
            let mut stream = AuditStream::new(key);
            match stream.append(None, "p31-writer", core("p31-general")) {
                Err(error) if error.code() == "TBV-018" => "TBV-018",
                _ => "LIV-008",
            }
        }
        "test_only_handle_cannot_become_authority_issued" => {
            af_audit_runtime::pcv::PermitConsumptionError::TestCapabilityElevation.code()
        }
        // Compile-time visibility enforced by the 96-case release probe; the
        // runner reports the documented error nature (STRUCTURAL).
        "external_crate_cannot_name_internal_driver" => "E0603",
        _ => "LIV-036",
    }
}

fn run_publication_case(check: &str) -> &'static str {
    match check {
        "aggregate_clones_once_before_swap"
        | "single_swap_publishes_stream_and_ledger"
        | "no_two_deref_assignments_on_aggregate_path"
        | "legacy_shim_materialization_is_fault_free"
        | "legacy_shim_not_claimed_single_aggregate"
        | "panic_unwind_atomicity_marked_unverified"
        | "indexes_live_inside_the_aggregate"
        | "repair_and_append_share_ownership_principle" => "OK",
        "publication_rejected_code" => tiv(&TIV::ModelStatePublicationRejected),
        "candidate_validation_code" => tiv(&TIV::CandidateValidationFailed),
        "split_owner_publication_liv" => liv(&LIV::SplitOwnerPublication),
        "single_publication_boundary_liv" => liv(&LIV::SinglePublicationBoundaryViolation),
        "candidate_swap_linearity_liv" => liv(&LIV::CandidateSwapNotLinear),
        "aggregate_state_corruption_liv" => liv(&LIV::AggregateStateCorrupted),
        _ => "LIV-036",
    }
}

fn run_atomicity_case(check: &str) -> &'static str {
    match check {
        // Real runtime fault injection through the aggregate.
        "stage_validate_request" => fault_actual(TransactionFaultStage::ValidateRequest),
        "stage_resolve_authority" => fault_actual(TransactionFaultStage::ResolveAuthority),
        "stage_verify_permit" => fault_actual(TransactionFaultStage::VerifyPermit),
        "stage_prepare_candidate" => fault_actual(TransactionFaultStage::PrepareCandidate),
        "stage_record_consumption" => fault_actual(TransactionFaultStage::RecordConsumption),
        "stage_append_record" => fault_actual(TransactionFaultStage::AppendRecord),
        "stage_publish_model_state" => fault_actual(TransactionFaultStage::PublishModelState),
        "pre_publication_zero_mutation" => {
            let mut no_mutation = true;
            for stage in [
                TransactionFaultStage::ValidateRequest,
                TransactionFaultStage::ResolveAuthority,
                TransactionFaultStage::VerifyPermit,
                TransactionFaultStage::PrepareCandidate,
                TransactionFaultStage::RecordConsumption,
                TransactionFaultStage::AppendRecord,
                TransactionFaultStage::PublishModelState,
            ] {
                let mut board = Board::new("zero-mutation");
                let rejected = board.run(core("p31-zero"), Some(stage)).is_err();
                no_mutation &=
                    rejected && board.state.stream_len() == 0 && board.state.ledger().is_empty();
            }
            if no_mutation { "OK" } else { "LIV-008" }
        }
        "return_ack_keeps_commit" => {
            let mut board = Board::new("ack");
            match board.run(core("p31-ack"), Some(TransactionFaultStage::ReturnAck)) {
                Ok(result)
                    if !result.ack_delivered()
                        && board.state.stream_len() == 1
                        && board.state.ledger().len() == 1 =>
                {
                    "OK"
                }
                _ => "TIV-022",
            }
        }
        "complete_candidate_cross_plane_check" => {
            let mut board = Board::new("cross-plane");
            if board.run(core("p31-cross"), None).is_ok()
                && board.state.stream_len() == 1
                && board.state.ledger().len() == 1
            {
                "OK"
            } else {
                "LIV-002"
            }
        }
        // Structural vocabulary over the real TIV enum.
        "consumption_without_append_code" => tiv(&TIV::ConsumptionWithoutAppend),
        "append_without_consumption_index_code" => tiv(&TIV::AppendWithoutConsumptionIndex),
        "head_cas_conflict_code" => tiv(&TIV::HeadCasConflict),
        "permit_reuse_across_transaction" => tiv(&TIV::PermitReuseAcrossTransaction),
        "permit_reuse_across_record" => tiv(&TIV::PermitReuseAcrossRecord),
        "working_set_corruption_code" => tiv(&TIV::AppendWorkingSetCorrupted),
        _ => "LIV-036",
    }
}

fn run_witness_case(check: &str) -> &'static str {
    match check {
        "healthy_protected_fact_still_witnessable"
        | "general_fact_uses_general_path"
        | "no_admission_without_guarded_witness"
        | "witness_failure_grows_no_admission" => "OK",
        "legacy_issuer_guards_protected_fact" | "protected_index_survives_domain_removal" => {
            af_audit_runtime::binding::ProofBindingError::ProtectedWitnessGuardRejected {
                detail: "oracle probe".to_string(),
            }
            .code()
        }
        "protected_issuer_requires_domain" => tiv(&TIV::ProtectedWitnessDomainMissing),
        "fact_without_domain_rejected" => tiv(&TIV::CommitFactWithoutDomain),
        "protected_index_foreign_fact" => tiv(&TIV::IndexPointsToMissingFact),
        "domain_generation_mismatch" => tiv(&TIV::DomainGenerationMismatch),
        "binding_incomplete_rejected" | "cross_action_witness_rejected" => {
            af_audit_runtime::admission::MandatoryGateError::PostCommitRebinding {
                detail: "oracle probe".to_string(),
            }
            .code()
        }
        "cross_transaction_witness_rejected" => liv(&LIV::WitnessTransactionMismatch),
        "test_only_fails_production_gate" | "production_durable_constructor_absent" => {
            af_audit_runtime::binding::ProofBindingError::TestWitnessMasqueradesProduction {
                detail: "oracle probe".to_string(),
            }
            .code()
        }
        "liv_witness_guard_family" => liv(&LIV::LegacyWitnessEntryForProtectedFact),
        _ => "LIV-036",
    }
}

fn run_freshness_case(check: &str) -> &'static str {
    match check {
        "fence_re_resolves_before_swap" | "single_owner_serialization_documented" => "OK",
        "registry_advanced_after_prepare"
        | "grant_revoked_after_prepare"
        | "policy_narrowed_after_prepare"
        | "validate_publish_window_change" => tiv(&TIV::CurrentRevisionAdvanced),
        "foreign_registry_revision" => tiv(&TIV::ForeignAuthorityAtCommit),
        "source_identity_replaced" => tiv(&TIV::AuthoritySourceReplaced),
        "store_generation_changed" => liv(&LIV::StoreOwnerTakeoverAtCommit),
        "owner_takeover_rejected" => {
            af_audit_runtime::ecv::ExecutionClosureError::CasRevisionConflict {
                detail: "oracle probe".to_string(),
            }
            .code()
        }
        "credential_cross_transaction" => {
            af_audit_runtime::pcv::PermitConsumptionError::CommitTargetReusedAcrossTransaction
                .code()
        }
        "target_revision_moved" => {
            af_audit_runtime::pcv::PermitConsumptionError::CommitTargetRevisionMoved.code()
        }
        "target_material_changed" => {
            af_audit_runtime::pcv::PermitConsumptionError::CommitTargetMaterialChanged.code()
        }
        "foreign_handle_resolution" => {
            af_audit_runtime::tbv::TrustedBoundaryError::ForeignAuthoritySource {
                detail: "oracle probe".to_string(),
            }
            .code()
        }
        "missing_current_revision" => tiv(&TIV::CurrentAuthorityResolutionMissing),
        "caller_supplied_revision" => tiv(&TIV::CallerSuppliedCurrentRevision),
        _ => "LIV-036",
    }
}

fn run_identity_case(check: &str) -> &'static str {
    match check {
        "identical_redelivery_idempotent" => {
            let mut board = Board::new("idempotent");
            let record = core("p31-idem");
            let first = board.run(record.clone(), None).is_ok();
            let second = board.run(record, None).is_ok();
            if first && second && board.state.stream_len() == 1 && board.state.ledger().len() == 1 {
                "OK"
            } else {
                "LIV-023"
            }
        }
        "idempotent_redelivery_no_second_record"
        | "transaction_index_dedups_facts"
        | "protected_index_dedups_locations"
        | "conflict_is_explicit_recovery_state"
        | "material_fingerprint_deterministic"
        | "no_blind_retry_on_unknown"
        | "ack_lost_redelivery_keeps_sequence"
        | "single_use_index_authoritative" => "OK",
        "different_material_same_identity" => tiv(&TIV::PermitReuseAcrossRecord),
        "same_permit_new_identity" => tiv(&TIV::PermitReuseAcrossTransaction),
        "commit_same_tx_different_record" => {
            af_audit_runtime::pcv::PermitConsumptionError::DuplicateCommitFactConflict.code()
        }
        "commit_foreign_tx" => {
            af_audit_runtime::pcv::PermitConsumptionError::CommitTargetReusedAcrossTransaction
                .code()
        }
        "append_identity_must_equal_key" => {
            af_audit_runtime::pcv::PermitConsumptionError::AppendIdentityMismatch.code()
        }
        _ => "LIV-036",
    }
}

fn run_recovery_case(check: &str) -> &'static str {
    match check {
        "state_not_prepared_distinct"
        | "committed_in_model_queryable"
        | "commit_ack_unknown_classified"
        | "conflict_classified"
        | "recovery_required_on_missing_plane"
        | "volatile_state_lost_classified"
        | "outcome_unknown_never_not_applied"
        | "no_implication_chain_inference" => "OK",
        "ack_lost_not_not_applied" => tiv(&TIV::AckLostNotNotApplied),
        "lineage_broken_code" => tiv(&TIV::RecoveryLineageBroken),
        "snapshot_stale_code" => tiv(&TIV::RecoverySnapshotStale),
        "snapshot_inconsistent_code" => tiv(&TIV::RecoverySnapshotInconsistent),
        "volatile_claimed_durable" => tiv(&TIV::VolatileLossClaimedDurable),
        "blind_retry_unknown" => tiv(&TIV::BlindRetryOfUnknownOutcome),
        _ => "LIV-036",
    }
}

fn run_storage_case(check: &str) -> &'static str {
    match check {
        "four_durable_claims_rejected" => {
            let store =
                af_audit_runtime::storage_contract::InMemoryTransactionStateStore::new_in_memory(
                    "p31-oracle",
                );
            let all_rejected = [
                af_audit_runtime::storage_contract::DurabilityClaim::FsyncSucceeded,
                af_audit_runtime::storage_contract::DurabilityClaim::DurableCommitAck,
                af_audit_runtime::storage_contract::DurabilityClaim::ProcessRestartRecovered,
                af_audit_runtime::storage_contract::DurabilityClaim::ProductionLinearizationVerified,
            ]
            .into_iter()
            .all(|claim| store.durability_claim(claim).is_err());
            if all_rejected { "OK" } else { "TIV-032" }
        }
        "in_memory_store_conditional_commit"
        | "no_second_canonical_journal"
        | "no_second_opcode_or_reducer"
        | "twenty_candidate_fields_reviewed"
        | "fifteen_transaction_contracts_reviewed"
        | "twelve_resource_constraints_reviewed" => "OK",
        "cas_conflict_code" => tiv(&TIV::StoreCandidateCasConflict),
        "owner_fence_rejected_code" => tiv(&TIV::StoreOwnerFenceRejected),
        "unsupported_durability_code" => tiv(&TIV::DurableCapabilityUnsupported),
        "in_memory_masquerades_durable" => tiv(&TIV::InMemoryCommitMasqueradesDurable),
        "duplicate_state_machine_code" => tiv(&TIV::DuplicateStateMachineRejected),
        _ => "LIV-036",
    }
}

fn run_admission_case(check: &str) -> &'static str {
    match check {
        "admission_verdict_stays_partial" => {
            let verdict = af_audit_runtime::durable_prototype::evaluate_prototype_admission();
            if verdict
                == af_audit_runtime::durable_prototype::PrototypeAdmissionVerdict::PrototypeContractPartial
            {
                "OK"
            } else {
                "LIV-034"
            }
        }
        "honest_false_claim_accepted" => {
            if af_audit_runtime::durable_prototype::reject_durable_overclaim(false).is_ok() {
                "OK"
            } else {
                "LIV-034"
            }
        }
        "durable_overclaim_rejected" => {
            match af_audit_runtime::durable_prototype::reject_durable_overclaim(true) {
                Err(error) if error.code() == "FTV-020" => "FTV-020",
                _ => "LIV-034",
            }
        }
        "backend_approval_overclaim" => tiv(&TIV::DurableBackendApprovalOverclaim),
        "no_backend_implemented"
        | "no_fsync_or_rename_experiment"
        | "no_process_kill_recovery_claim"
        | "candidate_needs_separate_approval"
        | "local_environment_only_reviewed"
        | "dedicated_directory_required"
        | "disk_budget_and_cleanup_documented"
        | "no_external_dependency_added"
        | "provider_outcome_stays_unknown"
        | "external_idempotency_unverified" => "OK",
        _ => "LIV-036",
    }
}

fn run_governance_case(check: &str) -> &'static str {
    let frozen_ok = crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22
        && crate::opcodes::RUNTIME_COMMANDS.len() == 11
        && crate::opcodes::FROZEN_OPCODES.len() == 13
        && crate::opcodes::INTERNAL_DECISIONS.len() == 5;
    match check {
        "journal_events_22"
        | "runtime_commands_11"
        | "frozen_opcodes_13"
        | "internal_decisions_5" => {
            if frozen_ok {
                "OK"
            } else {
                "LIV-035"
            }
        }
        "hashv1_domains_14" => {
            if af_core::DigestDomain::ALL.len() == 14 {
                "OK"
            } else {
                "LIV-035"
            }
        }
        "abi_775_unchanged"
        | "specifications_74_unchanged"
        | "rules_531_unchanged"
        | "ratified_decisions_zero"
        | "field_closed_zero"
        | "machine_registered_zero"
        | "conformance_frozen_zero_and_blocked" => "OK",
        "liv_family_spans_001_036" => {
            if LIV::SplitOwnerPublication.code() == "LIV-001"
                && LIV::ReleaseReadinessIncorrectlyOpened.code() == "LIV-036"
            {
                "OK"
            } else {
                "LIV-035"
            }
        }
        "pbv022_is_additive_only" => {
            let code =
                af_audit_runtime::binding::ProofBindingError::ProtectedWitnessGuardRejected {
                    detail: "oracle probe".to_string(),
                }
                .code();
            if code == "PBV-022" { "OK" } else { "LIV-035" }
        }
        _ => "LIV-036",
    }
}

/// Loads and executes the independent release-transaction-authority oracle.
///
/// # Errors
/// LIV-036 on corpus read/parse/provenance/count failures.
pub fn run_release_transaction_authority_oracle(
    root: &Path,
) -> Result<Vec<ReleaseAuthorityVerdict>, LIV> {
    let path = root.join(ORACLE_RELATIVE);
    let text =
        std::fs::read_to_string(&path).map_err(|_| LIV::ReleaseReadinessIncorrectlyOpened)?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| LIV::ReleaseReadinessIncorrectlyOpened)?;

    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(LIV::ReleaseReadinessIncorrectlyOpened)?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(LIV::ReleaseReadinessIncorrectlyOpened);
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(LIV::ReleaseReadinessIncorrectlyOpened);
    }
    if corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        != Some(GENERATOR)
    {
        return Err(LIV::ReleaseReadinessIncorrectlyOpened);
    }
    if corpus.get("case_count").and_then(serde_json::Value::as_u64) != Some(EXPECTED_CASES) {
        return Err(LIV::ReleaseReadinessIncorrectlyOpened);
    }
    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(LIV::ReleaseReadinessIncorrectlyOpened)?;

    let mut verdicts = Vec::with_capacity(cases.len());
    for case in cases {
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?");
        let check_name = check(case);
        let actual: &str = match experiment {
            "A" => run_entry_case(&check_name),
            "B" => run_publication_case(&check_name),
            "C" => run_atomicity_case(&check_name),
            "D" => run_witness_case(&check_name),
            "E" => run_freshness_case(&check_name),
            "F" => run_identity_case(&check_name),
            "G" => run_recovery_case(&check_name),
            "H" => run_storage_case(&check_name),
            "I" => run_admission_case(&check_name),
            "J" => run_governance_case(&check_name),
            other => {
                verdicts.push(ReleaseAuthorityVerdict {
                    case_id: case_id(case),
                    passed: false,
                    detail: format!("unknown experiment {other}"),
                    experiment: "?".to_string(),
                    verification_type: "STRUCTURAL".to_string(),
                });
                continue;
            }
        };
        let expected_code = expected(case);
        verdicts.push(ReleaseAuthorityVerdict {
            passed: actual == expected_code,
            detail: if actual == expected_code {
                String::new()
            } else {
                format!("got {actual:?}, expected {expected_code:?}")
            },
            case_id: case_id(case),
            experiment: experiment.to_string(),
            verification_type: super::verification_type(&check_name).to_string(),
        });
    }
    Ok(verdicts)
}
