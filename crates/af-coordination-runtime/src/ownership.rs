//! Run ownership coordination (v6 §24.18; SPEC P9 §8–§10): the P5
//! `DurabilityStore` already linearizes ownership via clone-swap CAS
//! (`stage_ownership_acquire`/`install_staged`, `StaleBase`) and fences
//! every canonical write (`JournalWriterFence::validate`, `StaleOwner`).
//! This module adds the missing `RunOwnershipLease` (temporary
//! coordination authority distinct from the final writer fence),
//! dormant-run lifecycle and the deterministic linearization scenarios,
//! without creating a second ownership record or writer counter.

use crate::identity::{RegionId, RunOwnershipLeaseId};
use crate::time::VirtualTick;
use af_durability::DurabilityStore;
use af_durability::{RunIdentity, RunOwnerGeneration};
use std::collections::BTreeMap;

/// Temporary coordination lease (spec-named `RunOwnershipLease`; not a
/// writer authority — the JournalWriterFence remains the final gate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOwnershipLease {
    pub id: RunOwnershipLeaseId,
    pub holder: String,
    pub region: RegionId,
    pub owner_generation: RunOwnerGeneration,
    pub issued_at: VirtualTick,
    pub expiry: Option<VirtualTick>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnershipDenial {
    StaleBase,
    StaleOwner,
    LeaseExpired,
    LeaseUnknown,
    Dormant,
    Terminal,
    ReplicaLagging,
}

/// Coordination-side lease bookkeeping over one P5 store (side state;
/// never part of the canonical journal or semantic state).
#[derive(Debug, Default)]
pub struct OwnershipCoordinator {
    leases: BTreeMap<String, RunOwnershipLease>,
    /// Runs that released their owner (dormant/terminal).
    dormant: BTreeMap<String, bool>,
    /// Highest confirmed journal head each holder has observed (used to
    /// block RPO>0 replica takeover; see partition module).
    observed_head: BTreeMap<String, u64>,
    seq: u64,
}

/// Result of an ownership acquisition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Takeover {
    pub generation: RunOwnerGeneration,
    pub lease: RunOwnershipLease,
    pub fence_holder: String,
}

impl OwnershipCoordinator {
    /// Linearized acquire: delegates the CAS to the P5 store. Only one
    /// of two competing staged acquires can install (the other gets
    /// `StaleBase`), proving single-writer semantics without a mutex.
    pub fn acquire(
        &mut self,
        store: &mut DurabilityStore,
        holder: impl Into<String>,
        region: RegionId,
        now: VirtualTick,
        ttl: Option<u64>,
    ) -> Result<Takeover, OwnershipDenial> {
        let holder = holder.into();
        let run = store.run().clone();
        if self.dormant.get(&run.run_id).copied().unwrap_or(false) {
            // Dormant runs may be re-acquired (wakeup): clear the flag.
            self.dormant.insert(run.run_id.clone(), false);
        }
        let staged = store
            .stage_ownership_acquire(&holder)
            .map_err(|_| OwnershipDenial::StaleBase)?;
        let generation = staged.staged_state().ownership.last_owner_generation;
        store
            .install_staged(staged)
            .map_err(|_| OwnershipDenial::StaleBase)?;
        self.seq += 1;
        let lease = RunOwnershipLease {
            id: RunOwnershipLeaseId(format!("owner-lease/{}/{}", run.run_id, self.seq)),
            holder: holder.clone(),
            region,
            owner_generation: generation,
            issued_at: now,
            expiry: ttl.map(|ttl| VirtualTick(now.0.saturating_add(ttl))),
            active: true,
        };
        self.leases.insert(run.run_id.clone(), lease.clone());
        Ok(Takeover {
            generation,
            lease,
            fence_holder: holder,
        })
    }

    /// Validates a lease is live at `now`.
    pub fn validate_lease(
        &self,
        run: &RunIdentity,
        now: VirtualTick,
    ) -> Result<&RunOwnershipLease, OwnershipDenial> {
        let lease = self
            .leases
            .get(&run.run_id)
            .ok_or(OwnershipDenial::LeaseUnknown)?;
        if !lease.active || now.is_expired(lease.expiry) {
            return Err(OwnershipDenial::LeaseExpired);
        }
        Ok(lease)
    }

    /// Releases ownership for a dormant/terminal run without changing
    /// the semantic epoch, journal seq, command ids or attempt ordinals
    /// (verified by tests).
    pub fn release(
        &mut self,
        store: &DurabilityStore,
        terminal: bool,
    ) -> Result<(), OwnershipDenial> {
        let run = store.run();
        if let Some(lease) = self.leases.get_mut(&run.run_id) {
            lease.active = false;
        }
        self.dormant.insert(run.run_id.clone(), !terminal);
        Ok(())
    }

    /// Records the highest confirmed journal head observed by a holder.
    pub fn observe_head(&mut self, run_id: &str, head: u64) {
        self.observed_head
            .entry(run_id.to_owned())
            .and_modify(|current| *current = (*current).max(head))
            .or_insert(head);
    }

    #[must_use]
    pub fn observed_head_of(&self, run_id: &str) -> u64 {
        self.observed_head.get(run_id).copied().unwrap_or(0)
    }

    /// Takeover precondition: the candidate's observed journal must
    /// contain every confirmed fact (replica lag > 0 blocks takeover).
    pub fn ensure_caught_up(
        &mut self,
        run_id: &str,
        canonical_head: u64,
        candidate_observed: u64,
    ) -> Result<(), OwnershipDenial> {
        if candidate_observed < canonical_head {
            return Err(OwnershipDenial::ReplicaLagging);
        }
        self.observe_head(run_id, candidate_observed);
        Ok(())
    }

    #[must_use]
    pub fn lease_of(&self, run_id: &str) -> Option<&RunOwnershipLease> {
        self.leases.get(run_id)
    }
}
