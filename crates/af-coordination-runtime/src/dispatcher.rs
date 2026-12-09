//! Command dispatcher fencing (v6 §24.10–24.12; SPEC P9 §11):
//! the durable outbox/handler FSM stays in P5; this coordination model
//! classifies the four delivery cases explicitly against the current
//! `CommandDispatchGeneration` watermark:
//!
//! * first acceptance under a stale fence → `Rejected`
//! * identical duplicate after durable acceptance → `Duplicate`
//! * same CommandId, different payload → `Conflict`
//! * valid new dispatcher for the same command → `Redelivery`
//!   (re-delivery never re-executes accepted work)
//!
//! CommandId never changes across owner failover; only the delivery
//! identity and dispatch fence do (v6 L3379/L4463).

use af_durability::{CommandDispatchGeneration, CommandId, DeliveryId};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchDecision {
    Accepted {
        delivery: DeliveryId,
        generation: CommandDispatchGeneration,
    },
    /// Stale fence on a never-before-accepted command.
    RejectedStaleFence { presented: u64, watermark: u64 },
    /// Same command already durably accepted; no new work.
    Duplicate { delivery: DeliveryId },
    /// Same CommandId with a different payload digest.
    PayloadConflict,
    /// New valid dispatcher re-delivering an accepted command safely.
    Redelivery {
        new_delivery: DeliveryId,
        generation: CommandDispatchGeneration,
    },
}

/// One accepted-command record inside the dispatcher model.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AcceptedCommand {
    payload_digest: [u8; 32],
    generation: CommandDispatchGeneration,
    delivery: DeliveryId,
}

/// In-process dispatcher coordination state (P5's durable watermark is
/// the authoritative store-side gate; this mirrors it for the
/// single-process distributed simulation).
#[derive(Debug)]
pub struct DispatcherCoordinator {
    watermark: CommandDispatchGeneration,
    accepted: BTreeMap<[u8; 32], AcceptedCommand>,
    next_delivery: u64,
}

impl Default for DispatcherCoordinator {
    fn default() -> Self {
        Self {
            watermark: CommandDispatchGeneration(0),
            accepted: BTreeMap::new(),
            next_delivery: 0,
        }
    }
}

impl DispatcherCoordinator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records the current store watermark (from P5 dispatch_command).
    pub fn sync_watermark(&mut self, watermark: CommandDispatchGeneration) {
        if watermark > self.watermark {
            self.watermark = watermark;
        }
    }

    /// Classifies one delivery attempt. A new delivery id is minted only
    /// for Accepted/Redelivery; stale first acceptance mints nothing.
    pub fn deliver(
        &mut self,
        command_id: &CommandId,
        payload_digest: [u8; 32],
        generation: CommandDispatchGeneration,
    ) -> DispatchDecision {
        if let Some(existing) = self.accepted.get(&command_id.0) {
            if existing.payload_digest != payload_digest {
                return DispatchDecision::PayloadConflict;
            }
            if generation < existing.generation {
                // Stale duplicate of an already-accepted command: safe
                // duplicate ACK (v6 L4479).
                return DispatchDecision::Duplicate {
                    delivery: existing.delivery,
                };
            }
            if generation == existing.generation {
                return DispatchDecision::Duplicate {
                    delivery: existing.delivery,
                };
            }
            // Newer valid dispatcher re-delivers the same command.
            self.next_delivery += 1;
            let new_delivery = DeliveryId(self.next_delivery);
            return DispatchDecision::Redelivery {
                new_delivery,
                generation,
            };
        }
        // First acceptance: the fence must be current.
        if generation < self.watermark {
            return DispatchDecision::RejectedStaleFence {
                presented: generation.0,
                watermark: self.watermark.0,
            };
        }
        self.next_delivery += 1;
        let delivery = DeliveryId(self.next_delivery);
        self.accepted.insert(
            command_id.0,
            AcceptedCommand {
                payload_digest,
                generation,
                delivery,
            },
        );
        if generation > self.watermark {
            self.watermark = generation;
        }
        DispatchDecision::Accepted {
            delivery,
            generation,
        }
    }

    #[must_use]
    pub fn watermark(&self) -> CommandDispatchGeneration {
        self.watermark
    }

    #[must_use]
    pub fn is_accepted(&self, command_id: &CommandId) -> bool {
        self.accepted.contains_key(&command_id.0)
    }

    /// Failover: the logical CommandId stays identical; a new generation
    /// and delivery id are used without re-executing accepted work.
    pub fn failover_redeliver(
        &mut self,
        command_id: &CommandId,
        new_generation: CommandDispatchGeneration,
    ) -> DispatchDecision {
        let Some(existing) = self.accepted.get(&command_id.0).cloned() else {
            return DispatchDecision::RejectedStaleFence {
                presented: new_generation.0,
                watermark: self.watermark.0,
            };
        };
        self.next_delivery += 1;
        let new_delivery = DeliveryId(self.next_delivery);
        if new_generation > self.watermark {
            self.watermark = new_generation;
        }
        DispatchDecision::Redelivery {
            new_delivery,
            generation: new_generation.max(existing.generation),
        }
    }
}
