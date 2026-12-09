//! Dual-proof action start gate (P20 task §6).
//!
//! A protected action starts only when both proofs bind the *same*
//! action/intent/run/epoch context:
//!
//! 1. an [`crate::binding::ActionBoundAuthorityProof`] revalidated against
//!    the current authority snapshot;
//! 2. an [`crate::witness::AuditCommitWitness`] verified against the real
//!    stream and the queryable commit facts (pre-action-durable path only).
//!
//! The P19 [`crate::action::ProtectedActionMachine`] remains the single
//! lifecycle state machine; this gate only decides admission, so no second
//! execution state machine is introduced. Every rejection path leaves the
//! admitted-start counter at zero and carries a stable diagnostic.

use crate::action::{ActionState, ProtectedActionIdentity};
use crate::binding::{
    ActionBoundAuthorityProof, AuthorityProofContext, ProofBindingError, ProofUseRegistry,
};
use crate::recorder::{PolicyGateDecision, RecorderWritePath};
use crate::resolver::AuthoritySnapshot;
use crate::stream::AuditStream;
use crate::witness::{AuditCommitWitness, TestCommitAuthority, WitnessVerificationContext};

/// One typed gate rejection. The family distinguishes policy/operational
/// audits (`AUV`) from P20 proof-binding failures (`PBV`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRejection {
    /// Stable machine code.
    pub code: &'static str,
    /// Diagnostic family.
    pub family: &'static str,
    /// Human-readable reason.
    pub reason: String,
}

impl GateRejection {
    fn from_binding(error: &ProofBindingError) -> Self {
        Self {
            code: error.code(),
            family: "PBV",
            reason: format!("{error}"),
        }
    }

    fn audit(code: &'static str, reason: impl Into<String>) -> Self {
        Self {
            code,
            family: "AUV",
            reason: reason.into(),
        }
    }
}

/// A successful admission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionStartAdmission {
    /// Logical action id.
    pub action_id: String,
    /// Delivery id of the admitted request.
    pub delivery_id: String,
    /// State the action may enter.
    pub state: ActionState,
    /// Witnessed commit sequence when the durable path was used.
    pub test_commit_seq: Option<u64>,
}

/// All inputs for one admission decision.
#[derive(Debug)]
pub struct ActionStartRequest<'a> {
    /// Logical action identity.
    pub identity: &'a ProtectedActionIdentity,
    /// Recorder write path.
    pub write_path: RecorderWritePath,
    /// Policy gate decision.
    pub policy: PolicyGateDecision,
    /// Operational recorder state.
    pub recorder_available: bool,
    /// Action-bound authority proof (required).
    pub proof: Option<&'a ActionBoundAuthorityProof>,
    /// Commit witness (required on the pre-action-durable path).
    pub witness: Option<&'a AuditCommitWitness>,
    /// Current proof context for revalidation.
    pub proof_context: &'a AuthorityProofContext,
    /// Current authority snapshot.
    pub snapshot: &'a AuthoritySnapshot,
    /// Current witness verification context.
    pub witness_context: &'a WitnessVerificationContext,
    /// Test commit authority holding the queryable facts.
    pub commit_authority: &'a TestCommitAuthority,
    /// Stream the witness belongs to.
    pub stream: &'a AuditStream,
    /// Existing tracked state, if the action was seen before.
    pub current_action_state: Option<ActionState>,
    /// Intent digest seen on a prior delivery (conflict detection).
    pub prior_intent_digest: Option<&'a crate::integrity::DraftAuditDigest>,
    /// Single-use proof registry.
    pub registry: &'a mut ProofUseRegistry,
}

/// The dual-proof admission gate. Rejections are counted separately from
/// admissions and retained for diagnostics.
#[derive(Debug, Clone, Default)]
pub struct ActionStartGate {
    admitted_count: u64,
    rejected_count: u64,
    rejections: Vec<GateRejection>,
}

impl ActionStartGate {
    /// Creates an empty gate.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of admissions; every rejection path leaves this unchanged.
    #[must_use]
    pub const fn admitted_count(&self) -> u64 {
        self.admitted_count
    }

    /// Number of rejections.
    #[must_use]
    pub const fn rejected_count(&self) -> u64 {
        self.rejected_count
    }

    /// Recorded rejections, in order.
    #[must_use]
    pub fn rejections(&self) -> &[GateRejection] {
        &self.rejections
    }

    /// Evaluates one admission request. On success the admitted count
    /// increments exactly once; on failure it never changes.
    pub fn admit(
        &mut self,
        request: &mut ActionStartRequest<'_>,
    ) -> Result<ActionStartAdmission, GateRejection> {
        if let Err(rejection) = Self::evaluate(request) {
            self.rejected_count += 1;
            self.rejections.push(rejection.clone());
            return Err(rejection);
        }
        self.admitted_count += 1;
        let test_commit_seq = request.witness.map(|witness| witness.seq().raw());
        Ok(ActionStartAdmission {
            action_id: request.identity.action_id.clone(),
            delivery_id: request.identity.delivery_id.clone(),
            state: ActionState::ActionReady,
            test_commit_seq,
        })
    }

    fn evaluate(request: &mut ActionStartRequest<'_>) -> Result<(), GateRejection> {
        // UNKNOWN / reconciliation states forbid any new start (INV-P20-04).
        if let Some(state) = request.current_action_state
            && state.retry_forbidden()
        {
            return Err(GateRejection::from_binding(
                &ProofBindingError::UnknownAutoRetried {
                    detail: format!("action is {}; reconciliation first", state.as_str()),
                },
            ));
        }
        // Conflicting redelivery: same action id, different intent material.
        if let Some(prior) = request.prior_intent_digest
            && prior != &request.proof_context.exact_intent_digest
        {
            return Err(GateRejection::from_binding(
                &ProofBindingError::ConflictingRedelivery {
                    detail: "same action id redelivered with different intent material".to_string(),
                },
            ));
        }
        // Policy denial is an authorization outcome, never an outage.
        if request.policy == PolicyGateDecision::Deny {
            return Err(GateRejection::audit(
                "AUV-012",
                "policy denied; recorder and witness state are irrelevant",
            ));
        }
        // Proof is mandatory.
        let Some(proof) = request.proof else {
            return Err(GateRejection::from_binding(
                &ProofBindingError::ProofWithoutSourceAuthority {
                    detail: "action start requires an action-bound authority proof".to_string(),
                },
            ));
        };
        // TOCTOU: the proof must still be valid at action start.
        proof
            .revalidate(request.proof_context, request.snapshot)
            .map_err(|error| GateRejection::from_binding(&error))?;
        // The proof cannot be replayed for another action.
        request
            .registry
            .record_use(proof, &request.identity.action_id)
            .map_err(|error| GateRejection::from_binding(&error))?;

        match request.write_path {
            RecorderWritePath::PrimaryEvidenceSufficient => {
                // Primary evidence already establishes security truth; no
                // pre-action witness is required. Recorder availability
                // affects only the later audit projection.
                Ok(())
            }
            RecorderWritePath::PreActionDurable => {
                if !request.recorder_available {
                    return Err(GateRejection::audit(
                        "AUV-011",
                        "fail closed operationally; recorder unavailable",
                    ));
                }
                let Some(witness) = request.witness else {
                    return Err(GateRejection::from_binding(
                        &ProofBindingError::CommitWitnessMissing {
                            detail: "pre-action-durable start requires a commit witness"
                                .to_string(),
                        },
                    ));
                };
                request
                    .commit_authority
                    .verify_witness(witness, request.stream, request.witness_context)
                    .map_err(|error| GateRejection::from_binding(&error))?;
                Ok(())
            }
        }
    }
}
