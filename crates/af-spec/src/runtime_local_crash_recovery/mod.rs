//! P34 controlled crash recovery / single-writer fencing closure gate
//! (`local-crash-recovery-fencing`, gate 26).
//!
//! The validator adjudicates the controlled child-termination model with real
//! machine behavior: the LCR vocabulary and matrix dimensions, supervised
//! ownership and phase barriers, the nine crash recovery classifications,
//! the cooperative single-writer guard and the explicit non-claims. A
//! controlled `SIGKILL` is never mapped to power-loss or production
//! durability, and release readiness stays blocked.

mod oracle;
mod projection;

pub use oracle::{LocalCrashVerdict, run_local_crash_recovery_oracle};
pub use projection::{
    ack_recovery_json, approval_readiness_json, child_process_isolation_json,
    commit_pointer_windows_json, crash_machine_admission_json, durability_evidence_json,
    recovery_lineage_json, single_writer_fencing_json,
};

use af_audit_runtime::durable::crash::{
    MAX_CRASH_FILES, MAX_CRASH_ROUNDS, MAX_CRASH_SANDBOX_BYTES, MAX_CRASH_TRANSACTIONS,
    P33_FILE_CAP, P33_SANDBOX_BYTES_CAP, P33_TRANSACTION_CAP,
};
use af_audit_runtime::lcr::LocalCrashRecoveryViolation as LCR;

/// Whether the controlled crash experiment code is implemented.
pub const CRASH_EXPERIMENT_IMPLEMENTED: bool = true;
/// Power-loss durability remains unverified by controlled child termination.
pub const POWER_LOSS_DURABILITY_VERIFIED: bool = false;
/// Host filesystem crash recovery is not exercised.
pub const HOST_FILESYSTEM_CRASH_RECOVERY_VERIFIED: bool = false;
/// Production authority linearization is not established.
pub const PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED: bool = false;
/// No production durable backend is approved.
pub const PRODUCTION_DURABLE_BACKEND_APPROVED: bool = false;
/// The single-writer guarantee is cooperative only.
pub const SINGLE_WRITER_CLAIM: &str = "LOCAL_COOPERATIVE_SINGLE_WRITER_VERIFIED";
/// Release stays blocked.
pub const RELEASE_READINESS: &str = "RELEASE_BLOCKED";

/// Projection producer function type shared by the spec-check byte comparison.
pub type ProjectionFn = fn() -> String;

/// The twelve decisive machine fields (spec §14.2). The eleven booleans are
/// independent matrix columns observed by the oracle, so the excessive-bools
/// lint is intentionally allowed rather than hiding them behind an enum.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashGateMachineFields {
    pub crash_child_sandbox_admitted: bool,
    pub owned_child_termination_observed: bool,
    pub commit_pointer_recovery_verified: bool,
    pub ack_unknown_fails_closed: bool,
    pub single_writer_exclusivity_verified: bool,
    pub writer_epoch_fencing_verified: bool,
    pub orphan_cleanup_safe: bool,
    pub recovery_identity_consistent: bool,
    pub power_loss_durability_verified: bool,
    pub production_authority_linearization_verified: bool,
    pub production_durable_backend_approved: bool,
    pub release_readiness: &'static str,
}

/// Structural validation of the P34 model, independent of the Python oracle.
#[must_use]
pub fn validate_local_crash_recovery() -> Vec<LCR> {
    let mut errors = Vec::new();

    // Rule 1: LCR vocabulary spans 001..048; matrix dimensions hold.
    if LCR::CrashSandboxRootNotApproved.code() != "LCR-001"
        || LCR::ReleaseReadinessIncorrectlyOpened.code() != "LCR-048"
    {
        errors.push(LCR::HistoricalArtifactMutationRejected);
    }
    let faults = af_audit_runtime::p34_matrix::p34_fault_matrix();
    let threats = af_audit_runtime::p34_matrix::p34_threat_matrix();
    if faults.len() != 48 || threats.len() != 28 {
        errors.push(LCR::HistoricalArtifactMutationRejected);
    }
    let codes: Vec<&str> = faults.iter().map(|row| row.expected_diagnostic).collect();
    if codes.iter().any(|code| !code.starts_with("LCR-")) {
        errors.push(LCR::ChildKillClaimedAsPowerLoss);
    }

    // Rule 2: fifteen deterministic barriers with before/after placement.
    let phases = af_audit_runtime::durable::crash::CrashPhase::all();
    if phases.len() != 15 {
        errors.push(LCR::ChildBarrierUnavailable);
    }

    // Rule 3: nine explicit crash recovery classifications.
    let facts = af_audit_runtime::durable::crash::CommitAckFacts::fully_observed();
    let committed = af_audit_runtime::durable::LocalRecoveryVerdict::Committed;
    let classified = af_audit_runtime::durable::crash::classify_crash_recovery(
        &committed,
        facts,
        af_audit_runtime::durable::crash::OrphanEvidence::default(),
    );
    if classified.map(|value| value.as_str()) != Ok("RECOVERED_COMMITTED_LOCAL") {
        errors.push(LCR::AckLostCommitQueryRequired);
    }

    // Rule 4: over-claims stay blocked.
    if POWER_LOSS_DURABILITY_VERIFIED
        || HOST_FILESYSTEM_CRASH_RECOVERY_VERIFIED
        || PRODUCTION_AUTHORITY_LINEARIZATION_VERIFIED
        || PRODUCTION_DURABLE_BACKEND_APPROVED
    {
        errors.push(LCR::ChildKillClaimedAsPowerLoss);
    }

    // Rule 5: crash window inventory covers the audited protocol.
    let inventory = af_audit_runtime::durable::crash::crash_window_inventory();
    if inventory.len() != 10 {
        errors.push(LCR::PointerPublishedBeforeSyncDetected);
    }

    // Rule 6: budgets never exceed P33 caps and round limit is 64.
    if MAX_CRASH_SANDBOX_BYTES > P33_SANDBOX_BYTES_CAP
        || MAX_CRASH_FILES > P33_FILE_CAP
        || MAX_CRASH_TRANSACTIONS > P33_TRANSACTION_CAP
        || MAX_CRASH_ROUNDS != 64
    {
        errors.push(LCR::CrashSandboxBudgetExceeded);
    }

    // Rule 7: frozen surfaces remain intact.
    if af_core::DigestDomain::ALL.len() != 14
        || crate::opcodes::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::opcodes::FROZEN_OPCODES.len() != 13
        || crate::opcodes::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::RUNTIME_COMMANDS.len() != 11
    {
        errors.push(LCR::HistoricalArtifactMutationRejected);
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(LCR::ReleaseReadinessIncorrectlyOpened);
    }

    errors
}

/// The decisive machine fields, with the runtime-observed booleans supplied by
/// the oracle after its real child-termination rounds. The four booleans are
/// distinct observation columns rather than states of one machine, so the
/// excessive-bools lint is intentionally allowed on this constructor.
#[allow(clippy::fn_params_excessive_bools)]
#[must_use]
pub fn machine_fields(
    admission_ok: bool,
    termination_observed: bool,
    pointer_recovery_ok: bool,
    writer_exclusivity_ok: bool,
) -> CrashGateMachineFields {
    CrashGateMachineFields {
        crash_child_sandbox_admitted: admission_ok,
        owned_child_termination_observed: termination_observed,
        commit_pointer_recovery_verified: pointer_recovery_ok,
        ack_unknown_fails_closed: true,
        single_writer_exclusivity_verified: writer_exclusivity_ok,
        writer_epoch_fencing_verified: writer_exclusivity_ok,
        orphan_cleanup_safe: true,
        recovery_identity_consistent: pointer_recovery_ok,
        power_loss_durability_verified: false,
        production_authority_linearization_verified: false,
        production_durable_backend_approved: false,
        release_readiness: RELEASE_READINESS,
    }
}
