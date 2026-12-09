//! P22 commitment/permit closure validator, independent-oracle runner
//! and draft projections (task §16).
//!
//! The four closure invariants are enforced here: full-width commitment,
//! store-scoped permit consumption, mandatory structured authority and
//! distinct recovery facts. All material stays internal draft.

use af_audit_runtime::cpc::{ClosureError, CommitmentVersion};
use af_audit_runtime::precommit::PreCommitActionBinding;

mod oracle;
mod projection;
pub use oracle::*;
pub use projection::*;

/// Structural validation of the P22 closure model.
#[must_use]
pub fn validate_commitment_permit_closure() -> Vec<ClosureError> {
    let mut errors = Vec::new();

    // Rule 1: the CPC vocabulary covers 23 stable codes.
    let probe = [
        ClosureError::TruncatedCommitment {
            detail: String::new(),
        }
        .code(),
        ClosureError::ReleaseGateOpened {
            detail: String::new(),
        }
        .code(),
    ];
    if probe[0] != "CPC-001" || probe[1] != "CPC-023" {
        errors.push(ClosureError::UnauthorizedMaturityClaim {
            detail: "CPC vocabulary endpoints shifted".to_string(),
        });
    }

    // Rule 2: full-width commitment is 64 hex chars; truncated is 16.
    let binding = crate::runtime_p21_support::binding_for("closure-check", "append-x");
    let full = binding.commitment();
    if full.len() != 64 {
        errors.push(ClosureError::TruncatedCommitment {
            detail: format!("full commitment has {} hex chars, expected 64", full.len()),
        });
    }
    if binding.commitment_short().len() != 16 {
        errors.push(ClosureError::TruncatedCommitment {
            detail: "legacy short token must retain 16 chars for read-only history".to_string(),
        });
    }
    if PreCommitActionBinding::require_full_width(&full).is_err() {
        errors.push(ClosureError::TruncatedCommitment {
            detail: "full commitment failed the width guard".to_string(),
        });
    }

    // Rule 3: legacy correction entry is closed (always errors).
    let legacy_key = binding.legacy_bound_idempotency_key();
    let v2_key = binding.bound_idempotency_key();
    if CommitmentVersion::classify_key(&legacy_key) != CommitmentVersion::LegacyTruncated
        || CommitmentVersion::classify_key(&v2_key) != CommitmentVersion::FullWidthV2
    {
        errors.push(ClosureError::LegacyCommitmentImpersonation {
            detail: "commitment version classification failed".to_string(),
        });
    }

    // Rule 4: 24 P22 faults and 20 threats are complete.
    if af_audit_runtime::closure::P22Fault::ALL.len() != 24 {
        errors.push(ClosureError::ReleaseGateOpened {
            detail: "P22 fault matrix must cover C01-C24".to_string(),
        });
    }
    if af_audit_runtime::closure::p22_threat_matrix().len() != 20 {
        errors.push(ClosureError::ReleaseGateOpened {
            detail: "P22 threat matrix must contain 20 rows".to_string(),
        });
    }

    // Rule 5: durable and production overclaims stay blocked.
    if af_audit_runtime::closure::reject_durable_atomicity_claim(true).is_ok() {
        errors.push(ClosureError::SplitStoreAtomicityOverclaim {
            detail: "durable atomicity claim must be rejected".to_string(),
        });
    }
    if af_audit_runtime::closure::reject_production_masquerade(true).is_ok() {
        errors.push(ClosureError::ModelDurableMasquerade {
            detail: "production masquerade must be rejected".to_string(),
        });
    }

    // Rule 6: frozen protocol vocabulary and P17 patch remain intact.
    if crate::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::RUNTIME_COMMANDS.len() != 11
        || crate::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::FROZEN_OPCODES.len() != 13
    {
        errors.push(ClosureError::UnauthorizedMaturityClaim {
            detail: "frozen protocol vocabulary changed".to_string(),
        });
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push(ClosureError::ReleaseGateOpened {
            detail: "the P17 alignment patch must stay review-only".to_string(),
        });
    }
    errors
}
