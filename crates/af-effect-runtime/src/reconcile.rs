//! Controlled reconciliation (v6 §22.10, §24.13; SPEC P8 §13):
//! reconciliation is itself an EffectIntent (`purpose = Reconciliation`)
//! with its own grant path — never an unauthorized background probe. It
//! returns exactly APPLIED / NOT_APPLIED / PARTIALLY_APPLIED /
//! STILL_UNKNOWN; the resolution is appended evidence and never mutates
//! the original immutable receipt. STILL_UNKNOWN keeps unsafe retry
//! blocked.

use crate::identity::ReconciliationId;
use crate::intent::{ExactEffectIntent, Purpose};
use crate::receipt::ObservedReality;
use std::collections::BTreeMap;

/// Appended resolution evidence (new fact, no receipt mutation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconciliationResolution {
    pub id: ReconciliationId,
    pub reconciled_intent_digest: String,
    pub reconciler_intent_digest: String,
    pub reality: ObservedReality,
    pub evidence_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReconcileDenial {
    IntentNotReconciliation,
    UnknownReconcilerResult,
    StillUnknown,
}

/// Injectable fake reconciler: one configured reality per target effect.
#[derive(Default)]
pub struct FakeReconciler {
    injected: BTreeMap<String, ObservedReality>,
    pub query_count: BTreeMap<String, u64>,
}

impl FakeReconciler {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn inject(&mut self, target_intent_digest: &str, reality: ObservedReality) {
        self.injected
            .insert(target_intent_digest.to_owned(), reality);
    }

    /// Runs one controlled reconciliation. The controlling intent must be
    /// purpose-bound to Reconciliation and must be separately granted.
    pub fn reconcile(
        &mut self,
        controlling_intent: &ExactEffectIntent,
        target_intent_digest: &str,
        evidence_ref: impl Into<String>,
    ) -> Result<ReconciliationResolution, ReconcileDenial> {
        if controlling_intent.purpose != Purpose::Reconciliation {
            return Err(ReconcileDenial::IntentNotReconciliation);
        }
        *self
            .query_count
            .entry(target_intent_digest.to_owned())
            .or_insert(0) += 1;
        let reality = self
            .injected
            .get(target_intent_digest)
            .copied()
            .ok_or(ReconcileDenial::UnknownReconcilerResult)?;
        if reality == ObservedReality::StillUnknown {
            return Err(ReconcileDenial::StillUnknown);
        }
        Ok(ReconciliationResolution {
            id: ReconciliationId(format!(
                "reconcile/{}/{}",
                controlling_intent.id, target_intent_digest
            )),
            reconciled_intent_digest: target_intent_digest.to_owned(),
            reconciler_intent_digest: controlling_intent.digest_hex(),
            reality,
            evidence_ref: evidence_ref.into(),
        })
    }
}

/// Retry decision given the external reality (unknown blocks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryDecision {
    /// Proven NOT_APPLIED: a new dispatch is safe.
    SafeAfterNotApplied,
    /// APPLIED under a keyed idempotency contract: reuse the same key,
    /// never blind-redo the non-idempotent operation.
    ReuseIdempotencyKey,
    /// PARTIALLY_APPLIED: human/defined recovery (compensation or repair),
    /// never a false success and never treated as fully not-applied.
    RecoveryRequired,
    /// UNKNOWN: stay RecoveryBlocked.
    BlockedStillUnknown,
}

#[must_use]
pub fn retry_decision(reality: ObservedReality, keyed: bool) -> RetryDecision {
    use ObservedReality::{Applied, NotApplied, PartiallyApplied, StillUnknown};
    match reality {
        NotApplied => RetryDecision::SafeAfterNotApplied,
        Applied => {
            if keyed {
                RetryDecision::ReuseIdempotencyKey
            } else {
                RetryDecision::RecoveryRequired
            }
        }
        PartiallyApplied => RetryDecision::RecoveryRequired,
        StillUnknown => RetryDecision::BlockedStillUnknown,
    }
}
