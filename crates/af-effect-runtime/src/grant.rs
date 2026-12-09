//! Exact EffectGrant and the eight-facet intersection gate
//! (v6 §7.3/§22.10/§24.16; SPEC P8 §7.4):
//!
//! ```text
//! EffectiveGrant = Declared ∩ DelegationAuthority ∩ ScopeAuthority
//!                ∩ ResourceCapability ∩ LiveSafetyPolicy ∩ InfoFlow
//!                ∩ RemainingBudget ∩ ValidExecutionFence
//! ```
//!
//! The PDP is consulted inside this gate; REQUIRE_* decisions open
//! obligations (no grant until re-evaluation with valid evidence). The
//! produced grant is exact-intent-bound and, by default, single-use.

use crate::authority::{
    AuthorityCeiling, AuthorityDenial, DelegationChain, LiveSafetyOverlay, RunAuthorityEnvelope,
};
use crate::budget::{BudgetDenial, SemanticBudget};
use crate::credential::CredentialDenial;
use crate::declared::{DeclarationDenial, DeclaredEnvelope, OccurrenceLedger};
use crate::identity::GrantId;
use crate::intent::ExactEffectIntent;
use crate::policy::{
    ObligationKind, ObligationStore, PolicyDecision, PolicyEvaluator, SecurityFailure,
};
use crate::resource::{ResourceDenial, ResourceHandle};
use crate::time::LogicalInstant;
use af_usage::{UsageMeterRef, UsagePhase};

/// Facet-tagged denial (which intersection member refused).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrantDenial {
    Declaration(DeclarationDenial),
    Authority(AuthorityDenial),
    Resource(ResourceDenial),
    LiveSafety(String),
    InfoFlow(String),
    Budget(BudgetDenial),
    ExecutionFence(String),
    Credential(CredentialDenial),
    Policy(SecurityFailure),
    GrantReused,
}

impl std::fmt::Display for GrantDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

/// The execution-fence facet (P6 Started Barrier): effect-capable execution
/// requires a valid permit over a canonical TaskAttemptStarted fact at the
/// current generation. Implemented by the test harness over P6; the runtime
/// owns only the trait seam.
pub trait ExecutionFence {
    fn valid_for(&self, intent: &ExactEffectIntent) -> Result<(), String>;
}

/// Information-flow facet (egress/influence gate, see `infoflow` module).
pub trait InfoFlowEnforcer {
    fn check(&self, intent: &ExactEffectIntent) -> Result<(), String>;
}

/// The issued exact-intent grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectGrant {
    pub id: GrantId,
    pub intent_digest: String,
    pub constraints: Vec<String>,
    pub single_use: bool,
    used: bool,
    pub issued_at: LogicalInstant,
    pub reservation_id: Option<crate::identity::ReservationId>,
}

impl EffectGrant {
    /// Consumes the grant at the dispatch gate. A single-use grant can be
    /// consumed exactly once; reuse is refused.
    pub fn consume(&mut self) -> Result<(), GrantDenial> {
        if self.single_use && self.used {
            return Err(GrantDenial::GrantReused);
        }
        self.used = true;
        Ok(())
    }

    #[must_use]
    pub fn is_used(&self) -> bool {
        self.used
    }

    /// TEST-ONLY seam: an unconsumed copy of this grant. Real flows issue a
    /// fresh grant for each exact intent rather than reusing one.
    #[must_use]
    pub fn fresh_copy(&self) -> Self {
        Self {
            used: false,
            ..self.clone()
        }
    }

    /// TEST-ONLY seam: a minimal unconsumed grant with no reservation, for
    /// denial-path tests that need to present a grant bound to another
    /// digest.
    #[must_use]
    pub fn test_only(
        id: impl Into<String>,
        intent_digest: impl Into<String>,
        now: LogicalInstant,
    ) -> Self {
        Self {
            id: GrantId(id.into()),
            intent_digest: intent_digest.into(),
            constraints: Vec::new(),
            single_use: true,
            used: false,
            issued_at: now,
            reservation_id: None,
        }
    }
}

/// Grant evaluation outcome: issued, denied (facet-tagged), or a specific
/// obligation the caller must open and satisfy before re-evaluation.
#[derive(Debug)]
pub enum GrantEvaluation {
    Granted(EffectGrant),
    Denied(GrantDenial),
    ObligationRequired(ObligationKind),
}

impl GrantEvaluation {
    #[must_use]
    pub fn is_granted(&self) -> bool {
        matches!(self, Self::Granted(_))
    }

    pub fn grant(self) -> Option<EffectGrant> {
        match self {
            Self::Granted(grant) => Some(grant),
            _ => None,
        }
    }
}

/// Inputs for one authorization evaluation (all facets explicit).
pub struct AuthorizationInputs<'a> {
    pub intent: &'a ExactEffectIntent,
    pub port_inputs: &'a std::collections::BTreeMap<u32, af_semantic::PrimitiveConstant>,
    pub declared: &'a DeclaredEnvelope,
    pub occurrences: &'a OccurrenceLedger,
    pub chain: &'a DelegationChain,
    pub run_envelope: &'a RunAuthorityEnvelope,
    pub scope_ceiling: &'a AuthorityCeiling,
    pub live_safety: &'a LiveSafetyOverlay,
    pub handle: &'a ResourceHandle,
    pub adapter_contract: &'a str,
    pub infoflow: &'a dyn InfoFlowEnforcer,
    pub budget: &'a mut SemanticBudget,
    pub meter: &'a UsageMeterRef,
    pub budget_phase: UsagePhase,
    pub budget_amount: u64,
    pub fence: &'a dyn ExecutionFence,
    pub obligations: &'a mut ObligationStore,
    pub evaluator: &'a dyn PolicyEvaluator,
    pub now: LogicalInstant,
    pub grant_seq: &'a mut u64,
}

/// The authorization gate: one function, one intersection, fail closed.
pub fn authorize(inputs: AuthorizationInputs<'_>) -> GrantEvaluation {
    let AuthorizationInputs {
        intent,
        port_inputs,
        declared,
        occurrences,
        chain,
        run_envelope,
        scope_ceiling,
        live_safety,
        handle,
        adapter_contract,
        infoflow,
        budget,
        meter,
        budget_phase,
        budget_amount,
        fence,
        obligations,
        evaluator,
        now,
        grant_seq,
    } = inputs;

    // 1. Declared envelope (exact atom, guard, occurrence bound).
    if let Err(denial) = declared.check(intent, port_inputs, occurrences) {
        return GrantEvaluation::Denied(GrantDenial::Declaration(denial));
    }

    // 2. Delegation authority chain.
    let chain_ceiling = match chain.effective_ceiling(
        &intent.subject.delegation_root,
        &intent.subject.actor,
        &intent.run.run_id,
        &intent.scope_key,
        now,
    ) {
        Ok(ceiling) => ceiling,
        Err(denial) => return GrantEvaluation::Denied(GrantDenial::Authority(denial)),
    };

    // 3. Scope attenuation: the scope ceiling may not add capability.
    let effective_chain = crate::authority::intersect_ceilings(&chain_ceiling, scope_ceiling);

    // 4+5. Live safety over the attenuated ceiling and run envelope.
    if let Err(denial) = live_safety.check(intent, &effective_chain, run_envelope) {
        return GrantEvaluation::Denied(GrantDenial::Authority(denial));
    }

    // 6. Resource capability (handle ≠ grant; checked independently).
    if let Err(denial) = handle.check(intent, adapter_contract) {
        return GrantEvaluation::Denied(GrantDenial::Resource(denial));
    }

    // 7. Information flow (data egress + decision influence).
    if let Err(reason) = infoflow.check(intent) {
        return GrantEvaluation::Denied(GrantDenial::InfoFlow(reason));
    }

    // 8. Execution fence (canonical Started + valid permit/generation).
    if let Err(reason) = fence.valid_for(intent) {
        return GrantEvaluation::Denied(GrantDenial::ExecutionFence(reason));
    }

    // 9. PDP (distinct unavailable state; REQUIRE_* opens obligations).
    let request = crate::policy::PolicyRequest {
        intent,
        environment_tags: &[],
        authentication_assurance: 2,
        approval_evidence_present: false,
    };
    let decision = match evaluator.evaluate(&request) {
        Ok(decision) => decision,
        Err(failure) => return GrantEvaluation::Denied(GrantDenial::Policy(failure)),
    };
    let constraints = match decision {
        PolicyDecision::Allow => Vec::new(),
        PolicyDecision::AllowWithConstraints { constraints } => constraints,
        PolicyDecision::Deny => {
            return GrantEvaluation::Denied(GrantDenial::Policy(SecurityFailure::Denied));
        }
        PolicyDecision::RequireApproval => {
            return GrantEvaluation::ObligationRequired(ObligationKind::Approval);
        }
        PolicyDecision::RequireReauth => {
            return GrantEvaluation::ObligationRequired(ObligationKind::Reauth);
        }
        PolicyDecision::RequireStepUp => {
            return GrantEvaluation::ObligationRequired(ObligationKind::StepUp);
        }
    };

    // Obligations from earlier REQUIRE_* decisions must be satisfied now.
    let digest = intent.digest_hex();
    if obligations.all_satisfied(&digest, now).is_err() {
        // Caller observes pending obligations via the ObligationStore; no
        // grant is issued and no reservation is held.
        return GrantEvaluation::Denied(GrantDenial::Policy(SecurityFailure::ObligationPending {
            obligations: Vec::new(),
        }));
    }

    // 10. Budget reservation (retries reuse the same digest).
    *grant_seq += 1;
    let reservation_id =
        crate::identity::ReservationId(format!("reservation/{}/{}", intent.run.run_id, *grant_seq));
    let reservation = match budget.reserve(
        reservation_id.clone(),
        &digest,
        meter,
        budget_phase,
        budget_amount,
    ) {
        Ok(reservation) => reservation,
        Err(denial) => return GrantEvaluation::Denied(GrantDenial::Budget(denial)),
    };

    GrantEvaluation::Granted(EffectGrant {
        id: GrantId(format!("grant/{}/{}", intent.run.run_id, *grant_seq)),
        intent_digest: digest,
        constraints,
        single_use: true,
        used: false,
        issued_at: now,
        reservation_id: Some(reservation.id.clone()),
    })
}
