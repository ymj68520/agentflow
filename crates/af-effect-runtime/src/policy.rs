//! PDP policy decisions and runtime obligations (v6 §8.6/§8.7,
//! §22.14, §24.16; SPEC P8 §7–§8).
//!
//! The PDP only decides; enforcement (PEP) lives at the adapter dispatch
//! gate. `PolicyDecision::ALLOW` is not an EffectReceipt and never executes
//! anything. REQUIRE_* decisions open obligations; an approval only
//! satisfies an obligation on its exact intent digest and never widens
//! authority. Policy unavailable is distinct from denial and always fails
//! closed (v6 §24.20 L4661).

use crate::identity::ObligationId;
use crate::intent::ExactEffectIntent;
use crate::time::LogicalInstant;
use std::collections::{BTreeMap, BTreeSet};

/// The six frozen policy outcomes (v6 §8.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Allow,
    Deny,
    RequireApproval,
    RequireReauth,
    RequireStepUp,
    AllowWithConstraints { constraints: Vec<String> },
}

/// Security failure vocabulary (SPEC P8 §8.2): these stay distinct — never
/// collapsed into an ordinary workflow failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityFailure {
    Denied,
    ObligationPending { obligations: Vec<ObligationId> },
    ReauthRequired,
    PolicyUnavailable,
    ProtocolViolation { reason: String },
}

/// One obligation raised against an exact intent digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obligation {
    pub id: ObligationId,
    pub intent_digest: String,
    pub kind: ObligationKind,
    pub state: ObligationState,
    pub subject: String,
    pub expiry: Option<LogicalInstant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObligationKind {
    Approval,
    Reauth,
    StepUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObligationState {
    Pending,
    Satisfied,
    Denied,
    Expired,
}

/// Evidence satisfying an obligation: approver, exact intent digest,
/// one-time marker, expiry. Reusable only for the same digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObligationEvidence {
    pub approver: String,
    pub intent_digest: String,
    pub one_time: bool,
    pub issued_at: LogicalInstant,
    pub expiry: Option<LogicalInstant>,
}

/// The policy request: everything the PDP may read.
#[derive(Debug)]
pub struct PolicyRequest<'a> {
    pub intent: &'a ExactEffectIntent,
    pub environment_tags: &'a [String],
    pub authentication_assurance: u8,
    pub approval_evidence_present: bool,
}

/// PDP trait. A production evaluator is out of scope (BLOCKED); the internal
/// model only requires the decision interface.
pub trait PolicyEvaluator {
    fn evaluate(&self, request: &PolicyRequest<'_>) -> Result<PolicyDecision, SecurityFailure>;
}

/// Injectable fake PDP. Returns an injected decision per intent digest; a
/// digest without an injection is fail-closed deny. `unavailable` simulates
/// evaluator outage distinctly from Deny.
#[derive(Default)]
pub struct FakePolicyEvaluator {
    decisions: BTreeMap<String, Result<PolicyDecision, SecurityFailure>>,
}

impl FakePolicyEvaluator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the decision for one exact intent digest.
    pub fn inject(&mut self, digest: &str, decision: Result<PolicyDecision, SecurityFailure>) {
        self.decisions.insert(digest.to_owned(), decision);
    }

    pub fn allow(&mut self, digest: &str) {
        self.inject(digest, Ok(PolicyDecision::Allow));
    }

    pub fn require_approval(&mut self, digest: &str) {
        self.inject(digest, Ok(PolicyDecision::RequireApproval));
    }

    pub fn make_unavailable(&mut self, digest: &str) {
        self.inject(digest, Err(SecurityFailure::PolicyUnavailable));
    }
}

impl PolicyEvaluator for FakePolicyEvaluator {
    fn evaluate(&self, request: &PolicyRequest<'_>) -> Result<PolicyDecision, SecurityFailure> {
        let digest = request.intent.digest_hex();
        // No injection ⇒ fail closed (never a production default allow).
        self.decisions
            .get(&digest)
            .cloned()
            .unwrap_or(Err(SecurityFailure::Denied))
    }
}

/// Recording variant: wraps a fake evaluator and counts evaluations
/// (tests assert re-evaluation after evidence, never cached ALLOW).
pub struct RecordingPolicyEvaluator {
    inner: FakePolicyEvaluator,
    queries: std::cell::RefCell<Vec<String>>,
}

impl RecordingPolicyEvaluator {
    #[must_use]
    pub fn new(inner: FakePolicyEvaluator) -> Self {
        Self {
            inner,
            queries: std::cell::RefCell::new(Vec::new()),
        }
    }

    pub fn inject(&mut self, digest: &str, decision: Result<PolicyDecision, SecurityFailure>) {
        self.inner.inject(digest, decision);
    }

    pub fn allow(&mut self, digest: &str) {
        self.inner.allow(digest);
    }

    pub fn require_approval(&mut self, digest: &str) {
        self.inner.require_approval(digest);
    }

    pub fn make_unavailable(&mut self, digest: &str) {
        self.inner.make_unavailable(digest);
    }

    #[must_use]
    pub fn query_count(&self, digest: &str) -> usize {
        self.queries
            .borrow()
            .iter()
            .filter(|q| q.as_str() == digest)
            .count()
    }

    fn evaluate_recorded(
        &self,
        request: &PolicyRequest<'_>,
    ) -> Result<PolicyDecision, SecurityFailure> {
        let digest = request.intent.digest_hex();
        self.queries.borrow_mut().push(digest.clone());
        self.inner.evaluate(request)
    }
}

impl PolicyEvaluator for RecordingPolicyEvaluator {
    fn evaluate(&self, request: &PolicyRequest<'_>) -> Result<PolicyDecision, SecurityFailure> {
        self.evaluate_recorded(request)
    }
}

/// Obligation store: PENDING/SATISFIED/DENIED/EXPIRED instances keyed by
/// exact intent digest (v6 §15.7 state names).
#[derive(Debug, Clone, Default)]
pub struct ObligationStore {
    obligations: BTreeMap<String, Vec<Obligation>>,
    /// Digests with one-time evidence already consumed.
    consumed: BTreeSet<String>,
}

impl ObligationStore {
    pub fn open(&mut self, obligation: Obligation) {
        self.obligations
            .entry(obligation.intent_digest.clone())
            .or_default()
            .push(obligation);
    }

    fn expire(&mut self, now: LogicalInstant) {
        for obligations in self.obligations.values_mut() {
            for obligation in obligations.iter_mut() {
                if obligation.state == ObligationState::Pending && now.is_expired(obligation.expiry)
                {
                    obligation.state = ObligationState::Expired;
                }
            }
        }
    }

    /// Satisfies a pending obligation with evidence. Fail-closed: wrong
    /// digest, wrong subject, expired evidence, reused one-time evidence,
    /// already-denied obligation.
    pub fn satisfy(
        &mut self,
        id: &ObligationId,
        evidence: &ObligationEvidence,
        now: LogicalInstant,
    ) -> Result<(), SecurityFailure> {
        let obligations = self
            .obligations
            .values_mut()
            .flatten()
            .find(|o| &o.id == id)
            .ok_or(SecurityFailure::ProtocolViolation {
                reason: "unknown obligation".to_owned(),
            })?;
        if obligations.intent_digest != evidence.intent_digest {
            return Err(SecurityFailure::ProtocolViolation {
                reason: "approval evidence bound to a different intent".to_owned(),
            });
        }
        if obligations.subject != evidence.approver {
            return Err(SecurityFailure::ProtocolViolation {
                reason: "wrong approver subject".to_owned(),
            });
        }
        if now.is_expired(evidence.expiry) {
            return Err(SecurityFailure::ObligationPending {
                obligations: vec![id.clone()],
            });
        }
        if evidence.one_time && self.consumed.contains(&evidence.intent_digest) {
            return Err(SecurityFailure::ProtocolViolation {
                reason: "one-time approval evidence reused".to_owned(),
            });
        }
        if obligations.state == ObligationState::Denied
            || obligations.state == ObligationState::Expired
        {
            return Err(SecurityFailure::ProtocolViolation {
                reason: format!("obligation already {:?}", obligations.state),
            });
        }
        obligations.state = ObligationState::Satisfied;
        if evidence.one_time {
            self.consumed.insert(evidence.intent_digest.clone());
        }
        Ok(())
    }

    /// All obligations for an intent are satisfied (after expiry sweep).
    /// Pending/expired/denied produce explicit failure reasons.
    pub fn all_satisfied(
        &mut self,
        intent_digest: &str,
        now: LogicalInstant,
    ) -> Result<(), SecurityFailure> {
        self.expire(now);
        let obligations = match self.obligations.get(intent_digest) {
            Some(list) if !list.is_empty() => list,
            _ => return Ok(()),
        };
        let mut pending = Vec::new();
        for obligation in obligations {
            match obligation.state {
                ObligationState::Satisfied => {}
                ObligationState::Denied => {
                    return Err(SecurityFailure::Denied);
                }
                ObligationState::Expired => {
                    return Err(SecurityFailure::ObligationPending {
                        obligations: vec![obligation.id.clone()],
                    });
                }
                ObligationState::Pending => pending.push(obligation.id.clone()),
            }
        }
        if pending.is_empty() {
            Ok(())
        } else {
            Err(SecurityFailure::ObligationPending {
                obligations: pending,
            })
        }
    }
}
