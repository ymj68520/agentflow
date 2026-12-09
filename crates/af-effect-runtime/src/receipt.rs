//! EffectReceipt ledger (v6 §3.4, §11.6, §22.10, §24.13; SPEC P8 §12).
//!
//! Receipt ≠ TaskOutcome: a receipt is the immutable external-reality
//! observation (one of four states), serving retry/reconcile/compensation/
//! audit. Late or stale-generation evidence is quarantined, never dropped
//! and never used to overwrite the outcome. Conflicting evidence is an
//! aggregate condition only — no fifth per-receipt status is invented
//! (v6 §24.13: CONFLICTING_EVIDENCE exists in reducer aggregation).

use af_reference_interpreter::EffectReceiptState;
use std::collections::BTreeMap;

/// The four reconcile outcomes / receipt realities (UNKNOWN ≠ NOT_APPLIED).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservedReality {
    Applied,
    NotApplied,
    PartiallyApplied,
    StillUnknown,
}

impl ObservedReality {
    #[must_use]
    pub fn from_receipt(state: EffectReceiptState) -> Self {
        match state {
            EffectReceiptState::Applied => Self::Applied,
            EffectReceiptState::NotApplied => Self::NotApplied,
            EffectReceiptState::PartiallyApplied => Self::PartiallyApplied,
            EffectReceiptState::StillUnknown => Self::StillUnknown,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "APPLIED",
            Self::NotApplied => "NOT_APPLIED",
            Self::PartiallyApplied => "PARTIALLY_APPLIED",
            Self::StillUnknown => "STILL_UNKNOWN",
        }
    }
}

/// Immutable per-effect receipt (primary external-reality evidence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectReceipt {
    pub receipt_id: String,
    pub intent_digest: String,
    pub dispatch_id: String,
    pub state: EffectReceiptState,
    pub generation: u64,
    pub adapter_contract: String,
    pub idempotency_key: String,
    pub observed_state: String,
    pub evidence_refs: Vec<String>,
    pub logical_time: u64,
}

/// Why evidence was quarantined (it is retained, never dropped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuarantineReason {
    /// Trusted evidence arriving from a stale generation (kept as
    /// late evidence; cannot overwrite outcome).
    StaleGeneration { presented: u64, current: u64 },
    /// Two receipts for one dispatch disagree about reality.
    ConflictingEvidence { states: (String, String) },
    /// Lease/attempt already terminal.
    AttemptClosed,
}

#[derive(Debug, Clone)]
pub struct QuarantinedReceipt {
    pub receipt: EffectReceipt,
    pub reason: QuarantineReason,
    pub late: bool,
}

/// The receipt ledger plus the restricted aggregation/quarantine layer.
#[derive(Debug, Clone, Default)]
pub struct ReceiptLedger {
    receipts: Vec<EffectReceipt>,
    quarantine: Vec<QuarantinedReceipt>,
    /// Dispatch id → indices into `receipts` (conflict detection).
    by_dispatch: BTreeMap<String, Vec<usize>>,
}

impl ReceiptLedger {
    /// Records an immutable receipt. Identical redelivery (same dispatch +
    /// same state) is an idempotent no-op; a different state for the same
    /// dispatch becomes conflicting evidence (quarantined, no overwrite).
    /// `attempt_open=false` models late evidence after terminal outcome.
    pub fn record(
        &mut self,
        receipt: EffectReceipt,
        current_generation: u64,
        attempt_open: bool,
    ) -> Result<(), QuarantineReason> {
        if let Some(indices) = self.by_dispatch.get(&receipt.dispatch_id) {
            if indices
                .iter()
                .any(|&i| self.receipts[i].state == receipt.state)
            {
                // Idempotent redelivery: nothing new to record.
                return Ok(());
            }
            if let Some(&index) = indices.first() {
                let prior = &self.receipts[index];
                let reason = QuarantineReason::ConflictingEvidence {
                    states: (format!("{:?}", prior.state), format!("{:?}", receipt.state)),
                };
                self.quarantine.push(QuarantinedReceipt {
                    receipt,
                    reason: reason.clone(),
                    late: true,
                });
                return Err(reason);
            }
        }
        if receipt.generation < current_generation {
            let reason = QuarantineReason::StaleGeneration {
                presented: receipt.generation,
                current: current_generation,
            };
            self.quarantine.push(QuarantinedReceipt {
                receipt,
                reason: reason.clone(),
                late: true,
            });
            return Err(reason);
        }
        if !attempt_open {
            let reason = QuarantineReason::AttemptClosed;
            self.quarantine.push(QuarantinedReceipt {
                receipt,
                reason: reason.clone(),
                late: true,
            });
            return Err(reason);
        }
        let index = self.receipts.len();
        self.by_dispatch
            .entry(receipt.dispatch_id.clone())
            .or_default()
            .push(index);
        self.receipts.push(receipt);
        Ok(())
    }

    pub fn receipts(&self) -> &[EffectReceipt] {
        &self.receipts
    }

    pub fn quarantined(&self) -> &[QuarantinedReceipt] {
        &self.quarantine
    }

    /// Latest receipt state recorded for an intent digest, if any.
    pub fn state_of(&self, intent_digest: &str) -> Option<EffectReceiptState> {
        self.receipts
            .iter()
            .rfind(|r| r.intent_digest == intent_digest)
            .map(|r| r.state)
    }

    /// APPLIED receipts in canonical (logical-time, then receipt-id) order —
    /// the compensation order source (reverse on compensation).
    pub fn applied_in_canonical_order(&self) -> Vec<&EffectReceipt> {
        let mut applied: Vec<&EffectReceipt> = self
            .receipts
            .iter()
            .filter(|r| r.state == EffectReceiptState::Applied)
            .collect();
        applied.sort_by(|a, b| {
            a.logical_time
                .cmp(&b.logical_time)
                .then_with(|| a.receipt_id.cmp(&b.receipt_id))
        });
        applied
    }

    /// Any unresolved UNKNOWN receipt blocks unsafe forward retry.
    pub fn has_unresolved_unknown(&self) -> bool {
        self.receipts
            .iter()
            .any(|r| r.state == EffectReceiptState::StillUnknown)
    }
}
