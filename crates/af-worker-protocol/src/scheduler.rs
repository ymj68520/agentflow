//! `FakeScheduler` / placement provider (SPEC P6 §5.3): selects a
//! `FakeWorker` target and assigns an attempt. Deterministic by
//! construction (round-robin over a fixed worker registry); failures are
//! injectable (worker unavailable, lease expiry, controlled races through
//! explicit call ordering) — no production scheduler, no load balancing,
//! no cross-region placement.

use crate::identity::{AttemptBinding, WorkerId};
use af_durability::AttemptExecutionGeneration;

/// Why a placement could not be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlacementFailure {
    /// No worker is registered.
    NoWorkers,
    /// The injected resource-unavailable condition denies the placement.
    ResourceUnavailable,
    /// The scheduler has no placement budget left for this attempt.
    BudgetExhausted,
}

/// One placement decision (attempt → worker under one generation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub binding: AttemptBinding,
    pub worker: WorkerId,
    pub generation: AttemptExecutionGeneration,
}

/// Deterministic placement policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlacementPolicy {
    /// Round-robin over the registration order (deterministic).
    #[default]
    RoundRobin,
}

/// The fake scheduler: fixed worker registry, deterministic policy,
/// injectable failure conditions.
#[derive(Debug, Clone, Default)]
pub struct FakeScheduler {
    workers: Vec<WorkerId>,
    /// `Some(worker)` denies placement to that worker (resource
    /// unavailable simulation).
    unavailable: std::collections::BTreeSet<WorkerId>,
    /// Per-attempt placement counter (budget guard).
    placements: std::collections::BTreeMap<String, u32>,
    placement_budget: u32,
    round_robin_cursor: usize,
    policy: PlacementPolicy,
}

impl FakeScheduler {
    /// A scheduler over a fixed worker registry.
    #[must_use]
    pub fn over(workers: Vec<WorkerId>, placement_budget: u32) -> Self {
        Self {
            workers,
            unavailable: std::collections::BTreeSet::new(),
            placements: std::collections::BTreeMap::new(),
            placement_budget: placement_budget.max(1),
            round_robin_cursor: 0,
            policy: PlacementPolicy::RoundRobin,
        }
    }

    /// Marks one worker resource-unavailable (placement denial).
    pub fn mark_unavailable(&mut self, worker: &WorkerId) {
        self.unavailable.insert(worker.clone());
    }

    /// Clears the unavailable marker (recovery simulation).
    pub fn mark_available(&mut self, worker: &WorkerId) {
        self.unavailable.remove(worker);
    }

    /// Places one attempt on a worker for one generation. Fails closed on
    /// empty registry, injected unavailability or budget exhaustion.
    ///
    /// # Errors
    /// [`PlacementFailure::NoWorkers`],
    /// [`PlacementFailure::ResourceUnavailable`],
    /// [`PlacementFailure::BudgetExhausted`].
    pub fn place(
        &mut self,
        binding: &AttemptBinding,
        generation: AttemptExecutionGeneration,
    ) -> Result<Placement, PlacementFailure> {
        if self.workers.is_empty() {
            return Err(PlacementFailure::NoWorkers);
        }
        let used = self
            .placements
            .entry(binding.attempt.0.clone())
            .or_insert(0);
        if *used >= self.placement_budget {
            return Err(PlacementFailure::BudgetExhausted);
        }
        // Deterministic scan: next registered worker that is available.
        for _ in 0..self.workers.len() {
            let candidate = &self.workers[self.round_robin_cursor % self.workers.len()];
            self.round_robin_cursor = (self.round_robin_cursor + 1) % self.workers.len();
            if !self.unavailable.contains(candidate) {
                *used += 1;
                return Ok(Placement {
                    binding: binding.clone(),
                    worker: candidate.clone(),
                    generation,
                });
            }
        }
        Err(PlacementFailure::ResourceUnavailable)
    }

    /// The registered workers (diagnostics).
    #[must_use]
    pub fn workers(&self) -> &[WorkerId] {
        &self.workers
    }

    /// The active policy.
    #[must_use]
    pub const fn policy(&self) -> PlacementPolicy {
        self.policy
    }
}
