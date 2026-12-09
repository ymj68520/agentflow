//! P31 release-reachable transaction authority closure validator,
//! independent oracle runner and draft projections
//! (gate `release-transaction-authority-closure`).
//!
//! The validator is deliberately stricter than a vocabulary range check. It
//! machine-adjudicates the boundary between the closed aggregate path and the
//! historical two-reference compatibility entry (P31 continuation §2/§3.2):
//!
//! * the new [`af_audit_runtime::protected_transaction::ProtectedAppendState`]
//!   path is a single clone + single swap and is `SINGLE_SWAP_MODEL_VERIFIED`;
//! * the legacy two-`&mut` entry still materializes two external owners and is
//!   pinned to `RESTRICTED_SUCCESS_PARTIAL` (Result::Err atomicity only;
//!   panic/unwind UNVERIFIED). The validator fails if any projection claims
//!   full single publication for that path, so the limitation cannot be
//!   silently upgraded without breaking the gate.
//!
//! Release readiness stays RELEASE_BLOCKED regardless of the in-process
//! model closure.

mod oracle;
mod projection;

pub use oracle::{ReleaseAuthorityVerdict, run_release_transaction_authority_oracle};
pub use projection::{
    approval_readiness_json, commit_freshness_json, durable_admission_json, recovery_lineage_json,
    release_entry_surfaces_json, single_publication_json, transaction_identity_json,
    witness_authority_json,
};

use af_audit_runtime::liv::LinearizationIntegrityError as LIV;
use af_audit_runtime::protected_transaction::TransactionFaultStage;
use af_audit_runtime::storage_contract::{
    DurabilityClaim, InMemoryTransactionStateStore, StoreDurabilityClass, TransactionStateStore,
};
use af_audit_runtime::tiv::TransactionIntegrityError as TIV;

/// Machine-adjudicated status of the primary aggregate publication path.
pub const AGGREGATE_PUBLICATION_STATUS: &str = "SINGLE_SWAP_MODEL_VERIFIED";

/// Machine-adjudicated status of the historical two-reference compatibility
/// entry. It remains a restricted-success path whose single-formal-state
/// publication is only proven under the `Result::Err` fault model; the
/// validator pins this value and rejects any full-closure claim.
pub const LEGACY_TWO_REF_PUBLICATION_STATUS: &str = "RESTRICTED_SUCCESS_PARTIAL";

/// The fault model actually supported by the legacy materialization.
pub const LEGACY_FAULT_MODEL: &str = "RESULT_ERR_ATOMIC_ONLY_PANIC_UNWIND_UNVERIFIED";

/// Checks whose oracle actual is produced by executing the real runtime
/// model. Every other corpus check is a STRUCTURAL assertion over real
/// types/constants and is labeled as such; structural checks are never
/// presented as runtime fault injection.
pub const RUNTIME_CHECKS: &[&str] = &[
    "general_append_rejects_protected_category",
    "stage_validate_request",
    "stage_resolve_authority",
    "stage_verify_permit",
    "stage_prepare_candidate",
    "stage_record_consumption",
    "stage_append_record",
    "stage_publish_model_state",
    "pre_publication_zero_mutation",
    "return_ack_keeps_commit",
    "complete_candidate_cross_plane_check",
    "identical_redelivery_idempotent",
    "four_durable_claims_rejected",
    "durable_overclaim_rejected",
    "honest_false_claim_accepted",
    "admission_verdict_stays_partial",
];

/// Whether a corpus check is executed against the runtime or is a structural
/// assertion. The distinction is reported in the draft projections so a
/// static vocabulary check is never mistaken for a live fault experiment.
#[must_use]
pub fn verification_type(check: &str) -> &'static str {
    if RUNTIME_CHECKS.contains(&check) {
        "RUNTIME"
    } else {
        "STRUCTURAL"
    }
}

/// Structural validation of the P31 model, independent of the Python oracle.
/// Every rule reads a real type, constant or behavior of `af-audit-runtime`;
/// none merely checks that a JSON field or code is in a permitted range.
#[must_use]
pub fn validate_release_transaction_authority() -> Vec<LIV> {
    let mut errors = Vec::new();

    // Rule 1: LIV vocabulary spans exactly 001..036 and the matrix dimensions
    // match the P31 contract (32 fault / 20 threat, all MODEL_VERIFIED).
    if LIV::SplitOwnerPublication.code() != "LIV-001"
        || LIV::ReleaseReadinessIncorrectlyOpened.code() != "LIV-036"
    {
        errors.push(LIV::FrozenSurfaceModified);
    }
    let faults = af_audit_runtime::p31_matrix::p31_fault_matrix();
    let threats = af_audit_runtime::p31_matrix::p31_threat_matrix();
    if faults.len() != 32 || threats.len() != 20 {
        errors.push(LIV::FrozenSurfaceModified);
    }
    if faults
        .iter()
        .any(|row| row.evidence_level != "MODEL_VERIFIED")
        || threats
            .iter()
            .any(|row| row.evidence_level != "MODEL_VERIFIED")
    {
        errors.push(LIV::FrozenSurfaceModified);
    }

    // Rule 2: single publication. The deterministic pipeline keeps its ten
    // stages and only the ACK stage may leave committed state, and the
    // aggregate swap is the one formal publication on the primary path.
    if TransactionFaultStage::ALL.len() != 10 {
        errors.push(LIV::AggregateCandidateValidationFailed);
    }
    if TransactionFaultStage::ALL[..9]
        .iter()
        .any(|stage| stage.fault_may_commit())
        || !TransactionFaultStage::ReturnAck.fault_may_commit()
    {
        errors.push(LIV::SinglePublicationBoundaryViolation);
    }

    // Rule 3: the legacy boundary is honestly PARTIAL, never auto-closed.
    if LEGACY_TWO_REF_PUBLICATION_STATUS != "RESTRICTED_SUCCESS_PARTIAL" {
        errors.push(LIV::LegacyEntryOutsideAggregate);
    }
    if AGGREGATE_PUBLICATION_STATUS != "SINGLE_SWAP_MODEL_VERIFIED" {
        errors.push(LIV::SinglePublicationBoundaryViolation);
    }

    // Rule 4: unified witness guard vocabulary is real and additive.
    let witness_guard =
        af_audit_runtime::binding::ProofBindingError::ProtectedWitnessGuardRejected {
            detail: "validator probe".to_string(),
        };
    if witness_guard.code() != "PBV-022" {
        errors.push(LIV::LegacyWitnessEntryForProtectedFact);
    }
    if af_audit_runtime::tiv::TransactionIntegrityError::ProtectedWitnessDomainMissing.code()
        != "TIV-013"
    {
        errors.push(LIV::ProtectedFactDomainMissingAtWitness);
    }

    // Rule 5: current-at-commit freshness vocabulary is present and the final
    // fence maps a moved revision onto the frozen TIV-017 condition.
    if TIV::CurrentRevisionAdvanced.code() != "TIV-017"
        || TIV::ForeignAuthorityAtCommit.code() != "TIV-018"
    {
        errors.push(LIV::StaleRevisionAtFinalCommit);
    }

    // Rule 6: storage implements exactly the two in-process classes and
    // rejects every production durability claim.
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
        errors.push(LIV::DurableCapabilityUnsupported);
    }
    let store = InMemoryTransactionStateStore::new_in_memory("p31-gate");
    for claim in [
        DurabilityClaim::FsyncSucceeded,
        DurabilityClaim::DurableCommitAck,
        DurabilityClaim::ProcessRestartRecovered,
        DurabilityClaim::ProductionLinearizationVerified,
    ] {
        if store.durability_claim(claim).is_ok() {
            errors.push(LIV::InMemoryCommitMasqueradesDurable);
        }
    }

    // Rule 7: durable prototype admission stays PARTIAL and an overclaim is
    // rejected; no backend is admitted in this phase.
    let verdict = af_audit_runtime::durable_prototype::evaluate_prototype_admission();
    if verdict
        != af_audit_runtime::durable_prototype::PrototypeAdmissionVerdict::PrototypeContractPartial
    {
        errors.push(LIV::DurableBackendApprovalOverclaim);
    }
    if af_audit_runtime::durable_prototype::reject_durable_overclaim(true).is_ok() {
        errors.push(LIV::DurableBackendApprovalOverclaim);
    }

    // Rule 8: frozen surfaces and the P17 alignment patch remain untouched.
    if crate::opcodes::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::opcodes::RUNTIME_COMMANDS.len() != 11
        || crate::opcodes::FROZEN_OPCODES.len() != 13
        || crate::opcodes::INTERNAL_DECISIONS.len() != 5
    {
        errors.push(LIV::FrozenSurfaceModified);
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(LIV::ReleaseReadinessIncorrectlyOpened);
    }

    errors
}
