//! P25 authority freshness / repair transaction validator, independent
//! oracle runner and draft projections.
//!
//! Validates commit-time authority freshness, the transactional repair
//! boundary, commitment producer/parser closure, D-A recovery honesty,
//! D-B/D-C compatibility and the contract-only durable prototype.

use af_audit_runtime::ftv::FreshnessTransactionError;

mod oracle;
mod projection;
pub use oracle::*;
pub use projection::*;

/// Structural validation of the P25 freshness/transaction model.
#[must_use]
pub fn validate_authority_freshness_repair_transaction() -> Vec<FreshnessTransactionError> {
    use af_audit_runtime::commitment_canonical::{is_legal_append_identity, parse_bound_v2_key};
    use af_audit_runtime::commitment_producer::{
        CanonicalBoundCommitmentKey, ValidatedAppendIdentity,
    };
    use af_audit_runtime::durable_prototype::{
        PrototypeAdmissionVerdict, evaluate_prototype_admission, minimum_durable_state_candidates,
        transaction_contract_answers,
    };
    use af_audit_runtime::freshness::AuthorityFreshnessFault;
    use af_audit_runtime::repair_transaction::{
        RepairTransactionStage, repair_partial_commit_markers,
    };
    let mut errors = Vec::new();

    // Rule 1: FTV vocabulary covers 26 stable codes.
    let first = FreshnessTransactionError::CommitAuthorityRevisionStale {
        detail: String::new(),
    }
    .code();
    let last = FreshnessTransactionError::ReleaseGateIncorrectlyOpened {
        detail: String::new(),
    }
    .code();
    if first != "FTV-001" || last != "FTV-026" {
        errors.push(FreshnessTransactionError::UnauthorizedGovernanceChange {
            detail: "FTV vocabulary endpoints shifted".to_string(),
        });
    }

    // Rule 2: the twelve AF faults map to FTV codes.
    if AuthorityFreshnessFault::Af01Revision.expected_diagnostic() != "FTV-001"
        || AuthorityFreshnessFault::Af12RedeliveryConflict.expected_diagnostic() != "FTV-006"
    {
        errors.push(FreshnessTransactionError::CommitAuthorityRevisionStale {
            detail: "AF fault mapping regressed".to_string(),
        });
    }

    // Rule 3: producer/parser share one legal-domain rule.
    if ValidatedAppendIdentity::new("").is_ok()
        || ValidatedAppendIdentity::new("non-ascii-ä").is_ok()
        || ValidatedAppendIdentity::new("with space").is_ok()
    {
        errors.push(FreshnessTransactionError::InvalidAppendIdentityAtProducer {
            detail: "illegal identity was sealed".to_string(),
        });
    }
    let identity = ValidatedAppendIdentity::new("append:with:colon").expect("legal identity seals");
    let digest = "0123456789abcdef".repeat(4);
    let canonical =
        CanonicalBoundCommitmentKey::encode(&identity, &digest).expect("canonical key encodes");
    if parse_bound_v2_key(canonical.as_str()).is_err() {
        errors.push(FreshnessTransactionError::GeneratorParserDomainMismatch {
            detail: "canonical key failed the parser".to_string(),
        });
    }
    assert!(is_legal_append_identity(identity.as_str()));

    // Rule 4: transactional repair five-stage vocabulary and R-B markers.
    let stages = [
        RepairTransactionStage::Checked.as_str(),
        RepairTransactionStage::ConsumptionReserved.as_str(),
        RepairTransactionStage::AppendAttempted.as_str(),
        RepairTransactionStage::AppendCommittedInModel.as_str(),
        RepairTransactionStage::RepairTerminalConfirmed.as_str(),
    ];
    if stages
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != 5
    {
        errors.push(FreshnessTransactionError::RepairTransactionConflict {
            detail: "repair must expose five distinct stages".to_string(),
        });
    }
    if repair_partial_commit_markers()[0] != "REPAIR_PARTIAL_COMMIT_DETECTED" {
        errors.push(FreshnessTransactionError::SplitStorePartialCommit {
            detail: "R-B markers regressed".to_string(),
        });
    }

    // Rule 5: durable prototype stays contract-only.
    if minimum_durable_state_candidates().len() != 20 || transaction_contract_answers().len() != 15
    {
        errors.push(FreshnessTransactionError::DurableRecoveryOverclaim {
            detail: "durable contract dimensions regressed".to_string(),
        });
    }
    if evaluate_prototype_admission() != PrototypeAdmissionVerdict::PrototypeContractPartial {
        errors.push(FreshnessTransactionError::DurableRecoveryOverclaim {
            detail: "prototype must not reach an approval verdict".to_string(),
        });
    }
    if af_audit_runtime::durable_prototype::reject_durable_overclaim(true).is_ok() {
        errors.push(FreshnessTransactionError::DurableRecoveryOverclaim {
            detail: "durable overclaim must be rejected".to_string(),
        });
    }

    // Rule 6: matrices keep stable dimensions.
    let faults = af_audit_runtime::p25_matrix::p25_fault_matrix();
    let threats = af_audit_runtime::p25_matrix::p25_threat_matrix();
    if faults.len() != 18 || threats.len() != 16 {
        errors.push(FreshnessTransactionError::UnauthorizedGovernanceChange {
            detail: "P25 matrices must cover 18 faults and 16 threats".to_string(),
        });
    }
    if faults
        .iter()
        .any(|row| !row.expected_diagnostic.starts_with("FTV-"))
    {
        errors.push(FreshnessTransactionError::UnauthorizedGovernanceChange {
            detail: "every P25 fault needs an FTV diagnostic".to_string(),
        });
    }

    // Rule 7: frozen vocabulary and P17 patch remain intact.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::FROZEN_OPCODES.len() != 13
    {
        errors.push(FreshnessTransactionError::UnauthorizedGovernanceChange {
            detail: "frozen protocol vocabulary changed".to_string(),
        });
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(FreshnessTransactionError::ReleaseGateIncorrectlyOpened {
            detail: "P17 alignment patch must stay review-only".to_string(),
        });
    }
    let (missing, durable) = af_audit_runtime::evidence::inventory_integrity();
    if missing != 1 || durable != 0 {
        errors.push(FreshnessTransactionError::UnauthorizedGovernanceChange {
            detail: "evidence inventory integrity regressed".to_string(),
        });
    }
    errors
}
