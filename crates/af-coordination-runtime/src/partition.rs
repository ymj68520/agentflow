//! Deterministic partition/split-brain fault injection and RPO safety
//! (v6 §22.16/§24.18; SPEC P9 §13). No real network, no sleeps: faults
//! are explicit typed conditions evaluated against virtual time. When a
//! writer fence cannot be verified, the model fails closed — progress is
//! delayed, but no second canonical history is ever possible.

use crate::identity::RegionId;
use std::collections::BTreeSet;

/// Deterministic fault conditions (single-process simulation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// Owner cannot reach journal storage.
    OwnerStorageIsolated,
    /// Owner cannot reach any worker.
    OwnerWorkerIsolated,
    /// Inter-region routing is down.
    InterRegionRoutingDown { from: RegionId, to: RegionId },
    /// ACK for the given delivery was lost.
    AckLost { delivery_id: u64 },
    /// The delivery was duplicated.
    DuplicateDelivery { delivery_id: u64 },
    /// Candidate arrival order was permuted.
    CandidateReordered,
    /// The owner lease reached its virtual expiry.
    LeaseExpired,
    /// A stale generation attempted a write.
    StaleGeneration { presented: u64, current: u64 },
    /// Storage accepted the write but the response was lost.
    CommitResponseLost,
}

/// Safety/progress classification after a fault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultOutcome {
    /// Invariant preserved; progress continues.
    SafetyPreserved,
    /// Invariant preserved but progress is blocked.
    ProgressDelayed,
    /// Recovery (reconciliation/takeover) is required.
    RecoveryRequired,
    /// The requested runtime profile cannot express this scenario.
    UnsupportedProfile,
}

/// A region's journal replica view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replica {
    pub region: RegionId,
    /// Highest confirmed journal head visible to this replica.
    pub confirmed_head: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartitionDenial {
    FenceUnverifiable,
    RpoLagging {
        canonical_head: u64,
        replica_head: u64,
    },
    RegionIsolated,
}

/// Fault/partition evaluator over two simulated regions.
#[derive(Debug, Clone)]
pub struct FaultInjection {
    active: BTreeSet<usize>,
    regions: [RegionId; 2],
    /// RPO=0 is not claimed: the model only checks whether a replica is
    /// fully caught up (lag == 0).
    pub rpo_zero_claim: bool,
}

#[allow(clippy::cast_possible_truncation)]
fn fault_key(fault: &Fault) -> usize {
    match fault {
        Fault::OwnerStorageIsolated => 0,
        Fault::OwnerWorkerIsolated => 1,
        Fault::InterRegionRoutingDown { .. } => 2,
        Fault::AckLost { delivery_id } => 100 + *delivery_id as usize,
        Fault::DuplicateDelivery { delivery_id } => 200 + *delivery_id as usize,
        Fault::CandidateReordered => 3,
        Fault::LeaseExpired => 4,
        Fault::StaleGeneration { presented, current } => {
            400 + (*presented as usize) * 100 + *current as usize
        }
        Fault::CommitResponseLost => 5,
    }
}

impl FaultInjection {
    #[must_use]
    pub fn two_regions(region_a: RegionId, region_b: RegionId) -> Self {
        Self {
            active: BTreeSet::new(),
            regions: [region_a, region_b],
            rpo_zero_claim: false,
        }
    }

    pub fn inject(&mut self, fault: &Fault) {
        self.active.insert(fault_key(fault));
    }

    pub fn heal(&mut self, fault: &Fault) {
        self.active.remove(&fault_key(fault));
    }

    #[must_use]
    pub fn has(&self, fault: &Fault) -> bool {
        self.active.contains(&fault_key(fault))
    }

    /// Whether region `from` can route to region `to`.
    #[must_use]
    pub fn routing_open(&self, from: &RegionId, to: &RegionId) -> bool {
        if from == to {
            return true;
        }
        !self.has(&Fault::InterRegionRoutingDown {
            from: from.clone(),
            to: to.clone(),
        })
    }

    /// Classifies a write attempt given storage reachability and the
    /// writer fence state.
    #[must_use]
    pub fn classify_write(&self, storage_reachable: bool, fence_verifiable: bool) -> FaultOutcome {
        if self.has(&Fault::OwnerStorageIsolated) || !storage_reachable || !fence_verifiable {
            // Fail closed: the run waits; no split history.
            return FaultOutcome::ProgressDelayed;
        }
        if self.has(&Fault::CommitResponseLost) {
            return FaultOutcome::RecoveryRequired;
        }
        FaultOutcome::SafetyPreserved
    }

    /// RPO safety: a replica missing confirmed facts cannot auto-takeover
    /// the old run (v6 L3650).
    pub fn takeover_allowed(
        &self,
        canonical_head: u64,
        candidate: &Replica,
    ) -> Result<(), PartitionDenial> {
        if candidate.confirmed_head < canonical_head {
            return Err(PartitionDenial::RpoLagging {
                canonical_head,
                replica_head: candidate.confirmed_head,
            });
        }
        if !self.routing_open(&candidate.region, &self.regions[0])
            && candidate.region != self.regions[0]
        {
            return Err(PartitionDenial::RegionIsolated);
        }
        Ok(())
    }

    /// Split-brain assertion: only one of two competing owners may
    /// present a valid current fence.
    #[must_use]
    pub fn exactly_one_writer(&self, first_valid: bool, second_valid: bool) -> bool {
        // A stale generation fault must invalidate one of the two.
        if self.has(&Fault::LeaseExpired) {
            return u8::from(first_valid) + u8::from(second_valid) <= 1;
        }
        u8::from(first_valid) + u8::from(second_valid) == 1
    }

    #[must_use]
    pub fn region(&self, index: usize) -> Option<&RegionId> {
        self.regions.get(index)
    }
}
