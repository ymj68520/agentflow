//! Semantic Effect Budget (v6 §22.13/§24.17; SPEC P8 §15):
//! `Reserve → Execute → Settle`, strictly separate from immutable
//! UsageReceipt evidence and from platform Quota (not implemented here).
//! UNKNOWN occurrences keep their reservation held until reconciliation
//! proves NOT_APPLIED; compensation never refunds forward occurrences.

use crate::identity::ReservationId;
use crate::receipt::ObservedReality;
use af_usage::{UsageMeterRef, UsagePhase};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReservationState {
    Held,
    Settled,
    Released,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reservation {
    pub id: ReservationId,
    pub intent_digest: String,
    pub meter: (String, String, UsagePhase),
    pub amount: u64,
    pub state: ReservationState,
}

/// One observed usage fact (Accounting Authority evidence); immutable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageEvidence {
    pub usage_id: String,
    pub intent_digest: String,
    pub meter: (String, String, UsagePhase),
    pub observed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BudgetDenial {
    NoLimit {
        meter: String,
    },
    WouldExceed {
        meter: String,
        limit: u64,
        requested: u64,
        held: u64,
    },
    NotReserved {
        intent_digest: String,
    },
    AlreadySettled {
        intent_digest: String,
    },
}

/// Run-local semantic consumption envelope with per-meter finite limits.
#[derive(Debug, Clone, Default)]
pub struct SemanticBudget {
    limits: BTreeMap<(String, String, UsagePhase), u64>,
    reservations: Vec<Reservation>,
    /// Immutable usage evidence (separate ledger semantics).
    usage: Vec<UsageEvidence>,
}

fn meter_key(meter: &UsageMeterRef, phase: UsagePhase) -> (String, String, UsagePhase) {
    (meter.catalog.clone(), meter.name.clone(), phase)
}

impl SemanticBudget {
    #[must_use]
    pub fn new(limits: Vec<(UsageMeterRef, UsagePhase, u64)>) -> Self {
        let mut map = BTreeMap::new();
        for (meter, phase, limit) in limits {
            map.insert(meter_key(&meter, phase), limit);
        }
        Self {
            limits: map,
            reservations: Vec::new(),
            usage: Vec::new(),
        }
    }

    fn held(&self, key: &(String, String, UsagePhase)) -> u64 {
        self.reservations
            .iter()
            .filter(|r| &r.meter == key && r.state == ReservationState::Held)
            .map(|r| r.amount)
            .sum()
    }

    fn settled(&self, key: &(String, String, UsagePhase)) -> u64 {
        self.reservations
            .iter()
            .filter(|r| &r.meter == key && r.state == ReservationState::Settled)
            .map(|r| r.amount)
            .sum()
    }

    /// Reserve: unknown-meter effects fail closed; held+requested must not
    /// exceed the limit; retries reuse the same intent digest.
    pub fn reserve(
        &mut self,
        id: ReservationId,
        intent_digest: &str,
        meter: &UsageMeterRef,
        phase: UsagePhase,
        amount: u64,
    ) -> Result<Reservation, BudgetDenial> {
        let key = meter_key(meter, phase);
        let Some(limit) = self.limits.get(&key).copied() else {
            return Err(BudgetDenial::NoLimit {
                meter: format!("{}/{}", meter.catalog, meter.name),
            });
        };
        if let Some(existing) = self
            .reservations
            .iter()
            .find(|r| r.intent_digest == intent_digest && r.meter == key)
        {
            // Retry reuses the reservation (no double counting).
            return Ok(existing.clone());
        }
        let used = self.settled(&key) + self.held(&key);
        if used.saturating_add(amount) > limit {
            return Err(BudgetDenial::WouldExceed {
                meter: format!("{}/{}", meter.catalog, meter.name),
                limit,
                requested: amount,
                held: used,
            });
        }
        self.reservations.push(Reservation {
            id,
            intent_digest: intent_digest.to_owned(),
            meter: key,
            amount,
            state: ReservationState::Held,
        });
        Ok(self.reservations.last().unwrap().clone())
    }

    /// Settle a reservation given the externally observed reality.
    /// APPLIED settles the full reserved amount; PARTIALLY_APPLIED settles
    /// the confirmed actual; NOT_APPLIED releases; UNKNOWN keeps it held.
    pub fn settle(
        &mut self,
        intent_digest: &str,
        reality: crate::receipt::ObservedReality,
        actual: u64,
        evidence_id: String,
    ) -> Result<(), BudgetDenial> {
        let Some(index) = self
            .reservations
            .iter()
            .position(|r| r.intent_digest == intent_digest && r.state == ReservationState::Held)
        else {
            return if self
                .reservations
                .iter()
                .any(|r| r.intent_digest == intent_digest)
            {
                Err(BudgetDenial::AlreadySettled {
                    intent_digest: intent_digest.to_owned(),
                })
            } else {
                Err(BudgetDenial::NotReserved {
                    intent_digest: intent_digest.to_owned(),
                })
            };
        };
        match reality {
            ObservedReality::Applied => {
                self.reservations[index].state = ReservationState::Settled;
                let reservation = self.reservations[index].clone();
                self.usage.push(UsageEvidence {
                    usage_id: evidence_id,
                    intent_digest: intent_digest.to_owned(),
                    meter: reservation.meter.clone(),
                    observed: reservation.amount,
                });
            }
            ObservedReality::PartiallyApplied => {
                let actual = actual.min(self.reservations[index].amount);
                self.reservations[index].amount = actual;
                self.reservations[index].state = ReservationState::Settled;
                let reservation = self.reservations[index].clone();
                self.usage.push(UsageEvidence {
                    usage_id: evidence_id,
                    intent_digest: intent_digest.to_owned(),
                    meter: reservation.meter.clone(),
                    observed: actual,
                });
            }
            ObservedReality::NotApplied => {
                self.reservations[index].state = ReservationState::Released;
            }
            ObservedReality::StillUnknown => {
                // Deliberately stays Held (v6 §24.17).
            }
        }
        Ok(())
    }

    pub fn remaining(&self, meter: &UsageMeterRef, phase: UsagePhase) -> Option<u64> {
        let key = meter_key(meter, phase);
        self.limits
            .get(&key)
            .map(|limit| limit - self.settled(&key) - self.held(&key))
    }

    /// Held UNKNOWN reservations (reconciliation must resolve these).
    pub fn held_for_unknown(&self) -> Vec<&Reservation> {
        self.reservations
            .iter()
            .filter(|r| r.state == ReservationState::Held)
            .collect()
    }

    pub fn usage_evidence(&self) -> &[UsageEvidence] {
        &self.usage
    }
}
