//! P32 legacy state ownership closure validator, oracle runner and draft
//! projections (gate `legacy-state-ownership-closure`).
//!
//! The validator adjudicates the P31 residual blocker with real model
//! behavior rather than JSON range checks: the historical two-`&mut`
//! protected entry now refuses protected writes (LSV-001, executed at
//! runtime), protected facts carry an authoritative three-state class whose
//! UNKNOWN variant fails closed, and the durable/crash claims remain blocked.

mod oracle;
mod projection;

pub use oracle::{LegacyOwnershipVerdict, run_legacy_state_ownership_oracle};
pub use projection::{
    approval_readiness_json, durable_prototype_admission_json, legacy_entry_migration_json,
    protected_fact_classification_json, protected_state_ownership_json, single_publication_json,
    unwind_recovery_json, witness_fail_closed_json,
};

use af_audit_runtime::lsv::LegacyStateViolation as LSV;
use af_audit_runtime::protected_transaction::TransactionFaultStage;
use af_audit_runtime::storage_contract::{
    DurabilityClaim, InMemoryTransactionStateStore, StoreDurabilityClass, TransactionStateStore,
};

/// Machine-adjudicated count of release-reachable protected SUCCESS entries
/// that still publish to two independent external owners. P32 drives this to
/// zero by making the legacy ledger entry refuse protected writes.
pub const LEGACY_DUAL_OWNER_SUCCESS_ENTRIES: usize = 0;

/// Fail-closed policy for an unclassifiable protected fact.
pub const PROTECTED_FACT_UNKNOWN_FALLBACK: &str = "REJECT";

/// The only unwind guarantee supported by the actual model.
pub const PANIC_UNWIND_EVIDENCE_LEVEL: &str = "PRE_PUBLICATION_UNWIND_MODEL_VERIFIED";

/// Structural validation of the P32 model, independent of the Python oracle.
#[must_use]
pub fn validate_legacy_state_ownership() -> Vec<LSV> {
    use af_audit_runtime::witness::CommitFactProtectionClass;
    let mut errors = Vec::new();

    // Rule 1: LSV vocabulary spans 001..040 and the matrix dimensions hold.
    if LSV::LegacyDualOwnerProtectedWriteRejected.code() != "LSV-001"
        || LSV::ReleaseReadinessIncorrectlyOpened.code() != "LSV-040"
    {
        errors.push(LSV::HistoricalArtifactMutationRejected);
    }
    let faults = af_audit_runtime::p32_matrix::p32_fault_matrix();
    let threats = af_audit_runtime::p32_matrix::p32_threat_matrix();
    if faults.len() != 40 || threats.len() != 24 {
        errors.push(LSV::HistoricalArtifactMutationRejected);
    }
    if faults
        .iter()
        .any(|row| row.evidence_level != "MODEL_VERIFIED")
        || threats
            .iter()
            .any(|row| row.evidence_level != "MODEL_VERIFIED")
    {
        errors.push(LSV::HistoricalArtifactMutationRejected);
    }

    // Rule 2 (runtime): the legacy two-&mut entry cannot create a protected
    // record. A real call returns the cross-family LSV-001 rejection and
    // mutates neither argument.
    {
        use af_audit_runtime::consumption::{
            PermitConsumptionLedger, ProtectedOperationContext, record_material_fingerprint,
        };
        use af_audit_runtime::stream::{
            AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
        };
        let mut source = af_audit_runtime::authority_source::TestAuthoritySourceRegistry::new(
            "p32-gate-validation",
        );
        let mut snapshot = af_audit_runtime::resolver::AuthoritySnapshot::new(1);
        snapshot.register(af_audit_runtime::resolver::AuthorityObject {
            evidence_kind: "EffectGrant".to_string(),
            identity_reference: "g1".to_string(),
            source_crate: "af-effect-runtime".to_string(),
            authority_source: "pdp".to_string(),
            revision: 7,
            material_digest_hex: af_audit_runtime::integrity::frame_hash("p32-gate", b"g1")
                .as_hex()
                .to_string(),
            run_id: "run-h".to_string(),
            execution_epoch: 1,
            grant_scope: "scope-1".to_string(),
            producer: "runtime".to_string(),
            state: af_audit_runtime::resolver::AuthorityObjectState::Active,
        });
        source.publish(snapshot);
        let handle = source.issue_handle(None).unwrap();
        let key =
            AuditStreamKey::new("boundary-p32-gate", "validation", "retain-standard").unwrap();
        let mut stream = AuditStream::new(key.clone());
        let record = AuditRecordCore {
            record_type: "AUDIT_BACKFILL".to_string(),
            primary_evidence_refs: vec![
                af_audit_runtime::evidence::PrimaryEvidenceRef::new(
                    "EffectGrant",
                    "af-effect-runtime",
                    "g1",
                    af_audit_runtime::integrity::frame_hash("p32-gate", b"g1").as_hex(),
                )
                .unwrap(),
            ],
            narrative_category: "backfill".to_string(),
            idempotency_key: "p32-gate-1".to_string(),
        };
        let material = record_material_fingerprint(&record);
        let permit = ProtectedAppendPermit::for_test_with_handle(
            ProtectedOperation::RepairBackfill,
            "p32-gate-op",
            "test-only:p32-gate",
            &key.identity_material(),
            source.current_revision().raw(),
            &material,
            &handle,
        );
        let context = ProtectedOperationContext::for_test_model(
            &source,
            &handle,
            &key.identity_material(),
            None,
            None,
        )
        .unwrap();
        let request = af_audit_runtime::consumption::ProtectedAppendRequest {
            operation: ProtectedOperation::RepairBackfill,
            operation_id: "p32-gate-op".to_string(),
            authority_reference: "test-only:p32-gate".to_string(),
            proof_identity: None,
            record,
            expected_head: None,
            run_id: None,
            execution_epoch: None,
            append_identity: "p32-gate-1".to_string(),
        };
        let mut ledger = PermitConsumptionLedger::new();
        let before_stream = stream.records().len();
        match ledger.consume_and_append(&mut stream, "p32-writer", request, &context, &permit) {
            Err(error) if error.code() == "LSV-001" => {}
            _ => errors.push(LSV::LegacyDualOwnerProtectedWriteRejected),
        }
        if stream.records().len() != before_stream || !ledger.is_empty() {
            errors.push(LSV::LegacyDualOwnerProtectedWriteRejected);
        }
    }

    // Rule 3: protected fact classification is three-state and fails closed.
    if CommitFactProtectionClass::default() != CommitFactProtectionClass::Unknown
        || CommitFactProtectionClass::Unknown.as_str() != "UNKNOWN"
        || CommitFactProtectionClass::Protected.as_str() != "PROTECTED"
        || CommitFactProtectionClass::General.as_str() != "GENERAL"
    {
        errors.push(LSV::ProtectedFactUnknownClassification);
    }
    let authority = af_audit_runtime::witness::TestCommitAuthority::new();
    if authority.classify_fact(4242) != CommitFactProtectionClass::Unknown {
        errors.push(LSV::UnknownFactWitnessRejected);
    }

    // Rule 4: the deterministic pipeline keeps ten stages, only ACK commits.
    if TransactionFaultStage::ALL.len() != 10
        || TransactionFaultStage::ALL[..9]
            .iter()
            .any(|stage| stage.fault_may_commit())
        || !TransactionFaultStage::ReturnAck.fault_may_commit()
    {
        errors.push(LSV::PrePublicationUnwindModelOnly);
    }

    // Rule 5: storage implements two in-process classes and rejects durability.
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
    if !implemented || !blocked {
        errors.push(LSV::InMemoryPromotedToDurableApproval);
    }
    let store = InMemoryTransactionStateStore::new_in_memory("p32-gate");
    for claim in [
        DurabilityClaim::FsyncSucceeded,
        DurabilityClaim::DurableCommitAck,
        DurabilityClaim::ProcessRestartRecovered,
        DurabilityClaim::ProductionLinearizationVerified,
    ] {
        if store.durability_claim(claim).is_ok() {
            errors.push(LSV::RealCrashDurabilityUnverified);
        }
    }

    // Rule 6: durable admission stays PARTIAL (no backend approval).
    if af_audit_runtime::durable_prototype::evaluate_prototype_admission()
        != af_audit_runtime::durable_prototype::PrototypeAdmissionVerdict::PrototypeContractPartial
    {
        errors.push(LSV::DurableBackendApprovedWithoutAuthorization);
    }

    // Rule 7: frozen surfaces and the P17 alignment patch remain intact.
    if crate::opcodes::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::opcodes::RUNTIME_COMMANDS.len() != 11
        || crate::opcodes::FROZEN_OPCODES.len() != 13
        || crate::opcodes::INTERNAL_DECISIONS.len() != 5
        || af_core::DigestDomain::ALL.len() != 14
    {
        errors.push(LSV::HistoricalArtifactMutationRejected);
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(LSV::ReleaseReadinessIncorrectlyOpened);
    }

    errors
}
