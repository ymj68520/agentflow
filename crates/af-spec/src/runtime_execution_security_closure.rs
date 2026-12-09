//! P26 execution security closure validator, independent oracle runner
//! and draft projections for the eighteenth spec-check gate.
//!
//! Proves the four mandatory closures: commit freshness cannot be
//! omitted, repair has one transactional write path, commitment
//! production is canonical, and grant/policy authority is checked at
//! commit against a live snapshot.

use af_audit_runtime::ecv::ExecutionClosureError;

mod oracle;
mod projection;
pub use oracle::*;
pub use projection::*;

/// Structural validation of the P26 execution-closure model.
#[must_use]
pub fn validate_execution_security_closure() -> Vec<ExecutionClosureError> {
    use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
    use af_audit_runtime::freshness::CommitAuthorityExpectation;
    let mut errors = Vec::new();

    // Rule 1: ECV vocabulary covers 24 stable codes.
    let first = ExecutionClosureError::MissingCommitFreshness {
        detail: String::new(),
    }
    .code();
    let last = ExecutionClosureError::ReleaseGateIncorrectlyOpened {
        detail: String::new(),
    }
    .code();
    if first != "ECV-001" || last != "ECV-024" {
        errors.push(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: "ECV vocabulary endpoints shifted".to_string(),
        });
    }

    // Rule 2: P26 matrices keep stable dimensions and ECV diagnostics.
    let faults = af_audit_runtime::p26_matrix::p26_fault_matrix();
    let threats = af_audit_runtime::p26_matrix::p26_threat_matrix();
    if faults.len() != 24 || threats.len() != 16 {
        errors.push(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: "P26 matrix dimensions regressed".to_string(),
        });
    }
    if faults
        .iter()
        .any(|row| !row.expected_diagnostic.starts_with("ECV-"))
    {
        errors.push(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: "every P26 fault needs an ECV diagnostic".to_string(),
        });
    }

    // Rule 3: mandatory freshness — the sealed expectation exposes a
    // required grant binding (INV-P26-04). The runner asserts the live
    // guard behavior; this type-level reference proves the accessor exists.
    let _: fn(&CommitAuthorityExpectation) -> &af_audit_runtime::freshness::GrantAuthorityBinding =
        CommitAuthorityExpectation::grant;

    // Rule 4: canonical commitment producer closure.
    if ValidatedAppendIdentity::new("").is_ok()
        || ValidatedAppendIdentity::new("non-ascii-ä").is_ok()
        || ValidatedAppendIdentity::new("with space").is_ok()
    {
        errors.push(ExecutionClosureError::NoncanonicalCommitmentProducer {
            detail: "illegal identity was sealed".to_string(),
        });
    }

    // Rule 5: durable overclaim stays rejected.
    if af_audit_runtime::durable_prototype::reject_durable_overclaim(true).is_ok() {
        errors.push(ExecutionClosureError::DurabilityOverclaim {
            detail: "durable overclaim was accepted".to_string(),
        });
    }

    // Rule 6: frozen vocabulary and P17 patch remain intact.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::FROZEN_OPCODES.len() != 13
    {
        errors.push(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: "frozen protocol vocabulary changed".to_string(),
        });
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: "P17 alignment patch must stay review-only".to_string(),
        });
    }
    let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
    if missing != 1 || durable != 0 {
        errors.push(ExecutionClosureError::ReleaseGateIncorrectlyOpened {
            detail: "evidence inventory integrity regressed".to_string(),
        });
    }
    errors
}
