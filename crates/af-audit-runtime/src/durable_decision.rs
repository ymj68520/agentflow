//! P23 durable transaction decision matrix and prototype admission
//! contract (INV-P23-05).
//!
//! D-A/D-B/D-C are compared under identical deterministic scenarios.
//! The outcome is a *conditional* design assessment, never a production
//! durable approval: no real storage, linearization or provider
//! idempotency contract exists in this workspace.

use crate::closure::{P22Fault, SimulationOutcome};
use crate::sav::StoreAuthorityError;

/// The three durable designs under comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurableDesignCandidate {
    /// Single authority transaction.
    DA,
    /// Split stores with explicit recovery.
    DB,
    /// Action intent outbox.
    DC,
}

impl DurableDesignCandidate {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DA => "D_A_SINGLE_AUTHORITY_TRANSACTION",
            Self::DB => "D_B_SPLIT_STORE_RECOVERY",
            Self::DC => "D_C_ACTION_INTENT_OUTBOX",
        }
    }
}

/// One row of the 14-dimension decision matrix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableDecisionRow {
    /// Candidate design.
    pub candidate: DurableDesignCandidate,
    /// Transaction authority owner.
    pub transaction_authority: &'static str,
    /// State set covered atomically in the model.
    pub atomic_state_set: &'static str,
    /// Audit commit boundary.
    pub audit_commit_boundary: &'static str,
    /// Action state commit boundary.
    pub action_state_commit_boundary: &'static str,
    /// Owner fence enforcement.
    pub owner_fence_enforcement: &'static str,
    /// Proof consumption ownership.
    pub proof_consumption_ownership: &'static str,
    /// Permit recovery behavior.
    pub permit_recovery: &'static str,
    /// Commit ACK loss behavior.
    pub commit_ack_loss: &'static str,
    /// Action start UNKNOWN behavior.
    pub action_start_unknown: &'static str,
    /// Provider idempotency dependency.
    pub provider_idempotency_dependency: &'static str,
    /// Reconciliation requirement.
    pub reconciliation_requirement: &'static str,
    /// P5/P8/P9 compatibility.
    pub p5_p8_p9_compatibility: &'static str,
    /// Missing machine contracts.
    pub missing_machine_contracts: &'static str,
    /// Complexity and residual risk summary.
    pub complexity_residual_risk: &'static str,
}

/// The full 14-dimension comparison matrix, one row per design.
#[must_use]
pub fn durable_decision_matrix() -> Vec<DurableDecisionRow> {
    vec![
        DurableDecisionRow {
            candidate: DurableDesignCandidate::DA,
            transaction_authority: "single durable transaction owner",
            atomic_state_set: "admission + consumption + action start",
            audit_commit_boundary: "inside the authority transaction",
            action_state_commit_boundary: "same transaction as admission",
            owner_fence_enforcement: "fence checked at commit",
            proof_consumption_ownership: "unified owner",
            permit_recovery: "query committed transaction state",
            commit_ack_loss: "idempotent re-query, no second start",
            action_start_unknown: "only external effect stays UNKNOWN",
            provider_idempotency_dependency: "still required for external effects",
            reconciliation_requirement: "external effect reconciliation only",
            p5_p8_p9_compatibility: "fits single-owner P9 fence model",
            missing_machine_contracts: "durable ACK, cross-process owner identity",
            complexity_residual_risk: "lowest internal complexity; cannot atomically include external provider",
        },
        DurableDecisionRow {
            candidate: DurableDesignCandidate::DB,
            transaction_authority: "two independent store owners",
            atomic_state_set: "partial: audit and action stores separate",
            audit_commit_boundary: "audit store transaction",
            action_state_commit_boundary: "action store transaction",
            owner_fence_enforcement: "each store fences independently",
            proof_consumption_ownership: "cross-store correlation required",
            permit_recovery: "blocked until correlation verified",
            commit_ack_loss: "non-atomic window observable",
            action_start_unknown: "UNKNOWN until stores reconcile",
            provider_idempotency_dependency: "required for both stores and external",
            reconciliation_requirement: "explicit reconciliation protocol mandatory",
            p5_p8_p9_compatibility: "needs cross-store lineage mapping",
            missing_machine_contracts: "correlation contract, dual ACK semantics, stale writer rule",
            complexity_residual_risk: "highest coordination complexity; partial commits inherent",
        },
        DurableDecisionRow {
            candidate: DurableDesignCandidate::DC,
            transaction_authority: "outbox owner + dispatcher",
            atomic_state_set: "intent write atomic; dispatch separate",
            audit_commit_boundary: "outbox append in model transaction",
            action_state_commit_boundary: "dispatch advances state asynchronously",
            owner_fence_enforcement: "fence at dispatch time",
            proof_consumption_ownership: "outbox tracks logical action id",
            permit_recovery: "redelivery reuses the same intent",
            commit_ack_loss: "idempotent outbox redelivery",
            action_start_unknown: "stays UNKNOWN without provider idempotency",
            provider_idempotency_dependency: "hard dependency for safe dispatch",
            reconciliation_requirement: "dispatcher reconciliation ledger",
            p5_p8_p9_compatibility: "composable with P9 takeover rules",
            missing_machine_contracts: "provider idempotency, dispatch ACK, outbox retention",
            complexity_residual_risk: "medium complexity; safe only with provider contract",
        },
    ]
}

/// Conditional selection verdict. Only D-A reaches a conditional
/// preference, and only because it has the clearest single-owner
/// transaction boundary; it still carries explicit open contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurableSelectionVerdict {
    /// Conditionally preferred as the next prototype candidate.
    ConditionallyPreferredDA,
    /// Conditionally preferred split-store design.
    ConditionallyPreferredDB,
    /// Conditionally preferred outbox design.
    ConditionallyPreferredDC,
    /// No candidate can be admitted without missing contracts.
    NoAdmissibleCandidate,
}

impl DurableSelectionVerdict {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ConditionallyPreferredDA => "CONDITIONALLY_PREFERRED_D_A",
            Self::ConditionallyPreferredDB => "CONDITIONALLY_PREFERRED_D_B",
            Self::ConditionallyPreferredDC => "CONDITIONALLY_PREFERRED_D_C",
            Self::NoAdmissibleCandidate => "NO_ADMISSIBLE_CANDIDATE",
        }
    }
}

/// Deterministic conditional decision derived from the matrix and
/// simulation evidence. It never promotes a candidate to production.
#[must_use]
pub fn conditional_decision() -> DurableSelectionVerdict {
    // D-A has a single owner and the smallest non-atomic surface inside
    // the model; the external provider effect stays explicitly outside
    // atomicity for every design, so it does not cancel this advantage.
    DurableSelectionVerdict::ConditionallyPreferredDA
}

/// Guards against overclaiming durable simulation results.
///
/// # Errors
/// SAV-019 when a production durable claim is made; SAV-020 when a
/// blind retry assumes provider idempotency.
pub fn reject_durable_overclaim(
    claims_production: bool,
    assumes_provider_idempotency: bool,
) -> Result<(), StoreAuthorityError> {
    if claims_production {
        return Err(StoreAuthorityError::DurableCandidateOverclaim {
            detail: "in-process simulations are not production durable atomicity".to_string(),
        });
    }
    if assumes_provider_idempotency {
        return Err(StoreAuthorityError::ProviderIdempotencyMissing {
            detail: "no provider idempotency contract exists; blind retry blocked".to_string(),
        });
    }
    Ok(())
}

/// The minimum admission contract a future restricted durable
/// prototype must satisfy. Each field carries a model evidence level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrototypeAdmissionField {
    /// Required state/authority field.
    pub field: &'static str,
    /// Current evidence level.
    pub evidence_level: &'static str,
}

/// The 15-field prototype admission contract (task §13.1).
#[must_use]
pub fn prototype_admission_contract() -> Vec<PrototypeAdmissionField> {
    vec![
        PrototypeAdmissionField {
            field: "state_authority_owner",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "store_identity_provenance",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "owner_generation_fence",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "cas_revision",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "proof_consumption_state",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "admission_state",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "protected_action_identity",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "exact_intent_commitment",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "audit_commit_reference",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "commit_witness_requirement",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "action_start_state",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "outcome_unknown",
            evidence_level: "MODEL_VERIFIED",
        },
        PrototypeAdmissionField {
            field: "reconciliation_reference",
            evidence_level: "BLOCKED_MISSING_MACHINE_CONTRACT",
        },
        PrototypeAdmissionField {
            field: "recovery_lineage",
            evidence_level: "DURABLE_CONTRACT_CANDIDATE",
        },
        PrototypeAdmissionField {
            field: "version_compatibility",
            evidence_level: "MODEL_VERIFIED",
        },
    ]
}

/// Aggregates the P22 simulation outcomes into comparable scenario
/// summaries so the decision uses one shared fault vocabulary.
#[must_use]
pub fn comparable_simulation_summary() -> Vec<SimulationOutcome> {
    crate::closure::run_simulation_matrix()
}

/// Confirms a P22 fault reference is inside the shared scenario set.
#[must_use]
pub fn is_known_fault(fault: P22Fault) -> bool {
    P22Fault::ALL.contains(&fault)
}
