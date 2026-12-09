//! Runtime worker snapshots and registry: the live capability view the
//! placement matcher consumes. Hard-capability fields mirror the frozen
//! static `StaticExecutorProfile`; live load/slots/warm-cache/cost are
//! coordination side state, never workflow semantics.

use crate::identity::RegionId;
use af_execution::model::{
    CapabilityRequirement, ComputeQuantityRequirement, ExecutionRequirements,
    RegionResidencyRequirement, RuntimeProfileRequirement, SandboxRequirement,
};
use af_execution::profile::{
    StaticCapability, StaticExecutorProfile, StaticQuantity, StaticSandbox,
};
use af_execution::universe::ExecutionUniverses;
use af_execution::{MatchRejected, StaticPlacementProof};
use af_worker_protocol::WorkerId;
use std::collections::BTreeMap;

/// Live worker descriptor used by the scheduler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerSnapshot {
    pub worker: WorkerId,
    pub region: RegionId,
    /// Trust domain (`catalog/name`).
    pub trust_domain: (String, String),
    pub profile: StaticExecutorProfile,
    pub total_slots: u32,
    pub used_slots: u32,
    /// Observed load (0..=100), used only as a soft preference.
    pub load_pct: u8,
    /// Warm model/artifact keys (soft locality preferences).
    pub warm: Vec<String>,
    /// Relative cost rank (lower = cheaper); soft preference only.
    pub cost_rank: u32,
    pub available: bool,
}

impl WorkerSnapshot {
    #[must_use]
    pub fn free_slots(&self) -> u32 {
        self.total_slots.saturating_sub(self.used_slots)
    }

    /// Frozen static hard-constraint match (af-execution).
    pub fn hard_match(
        &self,
        requirements: &ExecutionRequirements,
        universes: &ExecutionUniverses,
    ) -> Result<StaticPlacementProof, af_execution::ExecutionError> {
        af_execution::matching::match_execution_requirements(requirements, &self.profile, universes)
    }
}

/// Re-export the static requirement types tests/coordination build.
pub type HardRequirements = ExecutionRequirements;

/// The worker registry: deterministic lookup keyed by worker id.
#[derive(Debug, Clone, Default)]
pub struct WorkerRegistry {
    workers: BTreeMap<String, WorkerSnapshot>,
}

impl WorkerRegistry {
    pub fn register(&mut self, snapshot: WorkerSnapshot) {
        self.workers.insert(snapshot.worker.0.clone(), snapshot);
    }

    pub fn get(&self, worker: &WorkerId) -> Option<&WorkerSnapshot> {
        self.workers.get(&worker.0)
    }

    pub fn set_available(&mut self, worker: &WorkerId, available: bool) -> bool {
        self.workers
            .get_mut(&worker.0)
            .map(|snapshot| {
                snapshot.available = available;
                available
            })
            .is_some()
    }

    pub fn occupy_slot(&mut self, worker: &WorkerId) -> bool {
        self.workers.get_mut(&worker.0).is_some_and(|snapshot| {
            if snapshot.used_slots < snapshot.total_slots {
                snapshot.used_slots += 1;
                true
            } else {
                false
            }
        })
    }

    pub fn release_slot(&mut self, worker: &WorkerId) {
        if let Some(snapshot) = self.workers.get_mut(&worker.0) {
            snapshot.used_slots = snapshot.used_slots.saturating_sub(1);
        }
    }

    pub fn all(&self) -> impl Iterator<Item = &WorkerSnapshot> {
        self.workers.values()
    }

    pub fn available(&self) -> impl Iterator<Item = &WorkerSnapshot> {
        self.workers.values().filter(|snapshot| snapshot.available)
    }
}

/// Hard-rejection reason mapped into operational language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HardRejection {
    Static(MatchRejected),
    NoFreeSlots,
    WorkerUnavailable,
}

/// Soft preference scores (higher = better); never override hard matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftScore {
    pub locality_hits: u32,
    pub warm_hits: u32,
    pub load_rank: u32,
    pub cost_rank: u32,
}

/// Static helper for constructing requirement fixtures/typed requirements
/// in the coordination layer (thin wrappers over the frozen model).
pub fn quantity_requirement(
    kind: af_execution::model::ComputeQuantityKind,
    minimum: u64,
) -> ComputeQuantityRequirement {
    ComputeQuantityRequirement { kind, minimum }
}

pub fn sandbox_requirement(level: af_execution::model::SandboxLevel) -> SandboxRequirement {
    SandboxRequirement { minimum: level }
}

pub fn residency_requirement(
    execution: Vec<af_execution::model::RegionRef>,
    residency: Vec<af_execution::model::RegionRef>,
) -> RegionResidencyRequirement {
    RegionResidencyRequirement {
        execution_regions: execution,
        residency_regions: residency,
    }
}

pub fn runtime_profile_requirement(
    family: impl Into<String>,
    profile_catalog: impl Into<String>,
    profile_name: impl Into<String>,
    features: Vec<String>,
) -> RuntimeProfileRequirement {
    RuntimeProfileRequirement {
        family: family.into(),
        profile: af_execution::model::RuntimeProfileRef {
            catalog: profile_catalog.into(),
            name: profile_name.into(),
        },
        required_features: features,
    }
}

pub fn capability_requirement(
    catalog: impl Into<String>,
    name: impl Into<String>,
    version: impl Into<String>,
    attributes: Vec<af_execution::model::CapabilityAttribute>,
) -> CapabilityRequirement {
    CapabilityRequirement {
        capability: af_execution::model::ExecutionCapabilityRef {
            catalog: catalog.into(),
            name: name.into(),
        },
        exact_version: version.into(),
        required_attributes: attributes,
    }
}

pub fn static_capability(
    catalog: impl Into<String>,
    name: impl Into<String>,
    version: impl Into<String>,
) -> StaticCapability {
    StaticCapability {
        capability: af_execution::model::ExecutionCapabilityRef {
            catalog: catalog.into(),
            name: name.into(),
        },
        exact_version: version.into(),
        attributes: std::collections::BTreeSet::new(),
    }
}

pub fn static_quantity(
    kind: af_execution::model::ComputeQuantityKind,
    amount: u64,
) -> StaticQuantity {
    StaticQuantity { kind, amount }
}

pub fn static_sandbox(level: af_execution::model::SandboxLevel) -> Option<StaticSandbox> {
    Some(StaticSandbox { level })
}
