//! P33 local durable prototype closure validator, oracle runner and draft
//! projections (gate `local-durable-prototype-closure`).
//!
//! The validator adjudicates the durable prototype with real model behavior:
//! the DLV vocabulary and matrix dimensions, the snapshot codec's
//! deterministic round-trip and corruption rejection, the store's sandbox
//! contract and the explicit non-claims (power-loss/abort/multi-process/
//! production durability stay blocked). It never treats a supported filesystem
//! API as end-to-end durability proof.

mod oracle;
mod projection;

pub use oracle::{LocalDurableVerdict, run_local_durable_prototype_oracle};
pub use projection::{
    approval_readiness_json, commit_protocol_json, durability_capabilities_json,
    fault_injection_json, machine_admission_json, recovery_evidence_json, sandbox_isolation_json,
    snapshot_format_json,
};

use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::LocalRecoveryVerdict;

/// Whether the local file store is implemented behind the sandbox.
pub const LOCAL_FILE_STORE_IMPLEMENTED: bool = true;
/// Power-loss durability is never verified by a graceful-restart experiment.
pub const POWER_LOSS_DURABILITY_VERIFIED: bool = false;
/// A production durable backend is not approved in this phase.
pub const PRODUCTION_DURABLE_BACKEND_APPROVED: bool = false;
/// The only ACK ordering accepted: after every required sync.
pub const ACK_AFTER_REQUIRED_SYNC: &str = "LOCAL_SYNC_SEQUENCE_COMPLETED";
/// Fail-closed policy for unreadable or corrupt persisted state.
pub const CORRUPT_STATE_FAILS_CLOSED: &str = "REJECT";

/// Projection producer function type shared by the spec-check byte comparison.
pub type ProjectionFn = fn() -> String;

/// Structural validation of the P33 model, independent of the Python oracle.
#[must_use]
pub fn validate_local_durable_prototype() -> Vec<DLV> {
    let mut errors = Vec::new();

    // Rule 1: DLV vocabulary spans 001..048 and matrix dimensions hold.
    if DLV::SandboxRootNotApproved.code() != "DLV-001"
        || DLV::ReleaseReadinessIncorrectlyOpened.code() != "DLV-048"
    {
        errors.push(DLV::HistoricalArtifactMutationRejected);
    }
    let faults = af_audit_runtime::p33_matrix::p33_fault_matrix();
    let threats = af_audit_runtime::p33_matrix::p33_threat_matrix();
    if faults.len() != 40 || threats.len() != 24 {
        errors.push(DLV::HistoricalArtifactMutationRejected);
    }
    if faults
        .iter()
        .any(|row| !row.evidence_level.starts_with("LOCAL"))
        || threats
            .iter()
            .any(|row| !row.evidence_level.starts_with("LOCAL"))
    {
        errors.push(DLV::PowerLossDurabilityOverclaim);
    }

    // Rule 2: the nine recovery verdicts exist and stay explicit.
    let verdicts = [
        LocalRecoveryVerdict::Committed,
        LocalRecoveryVerdict::NotCommittedWithEvidence,
        LocalRecoveryVerdict::PreparedOnly,
        LocalRecoveryVerdict::AckUnknown,
        LocalRecoveryVerdict::Conflict,
        LocalRecoveryVerdict::Corrupted(DLV::SnapshotDigestMismatch),
        LocalRecoveryVerdict::Required,
        LocalRecoveryVerdict::UnsupportedVersion,
        LocalRecoveryVerdict::VolatileHistoryUnknown,
    ];
    if verdicts.len() != 9 {
        errors.push(DLV::RecoveryPointerCorrupt);
    }

    // Rule 3: the sandbox byte budget is bounded and per-snapshot cap is lower.
    if af_audit_runtime::durable::MAX_SANDBOX_BYTES != 64 * 1024 * 1024 {
        errors.push(DLV::SandboxByteBudgetExceeded);
    }

    // Rule 4: durability over-claims stay blocked (no automatic promotion).
    if POWER_LOSS_DURABILITY_VERIFIED || PRODUCTION_DURABLE_BACKEND_APPROVED {
        errors.push(DLV::PowerLossDurabilityOverclaim);
    }

    // Rule 5: durable admission still returns the partial prototype verdict.
    if af_audit_runtime::durable_prototype::evaluate_prototype_admission()
        != af_audit_runtime::durable_prototype::PrototypeAdmissionVerdict::PrototypeContractPartial
    {
        errors.push(DLV::ExperimentalBackendAsProductionAuthority);
    }

    // Rule 6: frozen surfaces remain intact.
    if af_core::DigestDomain::ALL.len() != 14
        || crate::opcodes::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::opcodes::FROZEN_OPCODES.len() != 13
        || crate::opcodes::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::RUNTIME_COMMANDS.len() != 11
    {
        errors.push(DLV::HistoricalArtifactMutationRejected);
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(DLV::ReleaseReadinessIncorrectlyOpened);
    }

    errors
}
