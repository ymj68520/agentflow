//! Deterministic placement matcher (v6 §10 hard vs soft, §22.16
//! pipeline): hard constraints use the frozen `af-execution` matcher and
//! may never be bypassed by soft preferences, priority or cost. Ties are
//! broken by an explicit stable ordering that never enters semantic
//! identity.

use crate::capability::{HardRejection, WorkerRegistry, WorkerSnapshot};
use crate::identity::PlacementId;
use af_execution::model::{ExecutionRequirements, PlacementPreference};
use af_execution::universe::ExecutionUniverses;
use af_execution::{MatchRejected, StaticPlacementProof};
use af_worker_protocol::WorkerId;

/// One placement decision for a ready work item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementDecision {
    pub id: PlacementId,
    pub work_key: String,
    pub worker: WorkerId,
    pub region: crate::identity::RegionId,
    pub hard_proof: StaticPlacementProof,
    pub soft_score: u32,
}

/// Why placement cannot proceed right now (operational condition, not a
/// workflow failure).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlacementCondition {
    NoMatchingWorker,
    WaitingCapacity,
    HardRejected {
        worker: String,
        reason: MatchRejected,
    },
}

/// Soft preference inputs supplied with the ready work.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoftInputs {
    pub preferred_artifact_keys: Vec<String>,
    pub preferred_region: Option<crate::identity::RegionId>,
    pub max_cost_rank: Option<u32>,
}

/// The matcher: pure function over a frozen registry snapshot.
#[derive(Debug)]
pub struct PlacementMatcher<'a> {
    registry: &'a WorkerRegistry,
    universes: &'a ExecutionUniverses,
}

impl<'a> PlacementMatcher<'a> {
    #[must_use]
    pub fn new(registry: &'a WorkerRegistry, universes: &'a ExecutionUniverses) -> Self {
        Self {
            registry,
            universes,
        }
    }

    /// Hard-eligibility filter: frozen static proof must be proven and the
    /// worker must have a free slot.
    fn eligible(
        &self,
        snapshot: &WorkerSnapshot,
        requirements: &ExecutionRequirements,
    ) -> Result<(), HardRejection> {
        if !snapshot.available {
            return Err(HardRejection::WorkerUnavailable);
        }
        if snapshot.free_slots() == 0 {
            return Err(HardRejection::NoFreeSlots);
        }
        match snapshot.hard_match(requirements, self.universes) {
            Ok(StaticPlacementProof::ProvenAgainstDescriptor) => Ok(()),
            Ok(StaticPlacementProof::Rejected(reason)) => Err(HardRejection::Static(reason)),
            // Unproven is not placement evidence; canonicalization errors
            // likewise fail closed.
            Ok(StaticPlacementProof::Unproven(_)) | Err(_) => {
                Err(HardRejection::Static(MatchRejected::CapabilityMissing))
            }
        }
    }

    /// Soft score (higher = better). Soft inputs never remove hard-
    /// eligible workers; they only order them.
    fn soft_score(snapshot: &WorkerSnapshot, soft: &SoftInputs) -> u32 {
        let mut score = 0u32;
        for key in &soft.preferred_artifact_keys {
            if snapshot.warm.contains(key) {
                score += 4;
            }
        }
        if let Some(region) = &soft.preferred_region {
            if &snapshot.region == region {
                score += 2;
            }
        }
        // Lower load is better; invert into bounded points.
        score += u32::from(100u8.saturating_sub(snapshot.load_pct)) / 10;
        if let Some(max_rank) = soft.max_cost_rank {
            // Cost is only a preference; record a small penalty above the
            // preferred rank without excluding the worker.
            if snapshot.cost_rank > max_rank {
                score = score.saturating_sub(1);
            }
        }
        score
    }

    /// Selects exactly one worker deterministically: hard filter, soft
    /// score, then a stable tie-break (`(region, worker id)` byte order).
    pub fn select(
        &self,
        work_key: &str,
        requirements: &ExecutionRequirements,
        soft: &SoftInputs,
    ) -> Result<PlacementDecision, PlacementCondition> {
        let mut candidates: Vec<(&WorkerSnapshot, u32)> = Vec::new();
        let mut saw_capacity_only = false;
        let mut hard_rejection: Option<(String, MatchRejected)> = None;
        for snapshot in self.registry.available() {
            match self.eligible(snapshot, requirements) {
                Ok(()) => {
                    let score = Self::soft_score(snapshot, soft);
                    candidates.push((snapshot, score));
                }
                Err(HardRejection::NoFreeSlots) => saw_capacity_only = true,
                Err(HardRejection::WorkerUnavailable) => {}
                Err(HardRejection::Static(reason)) => {
                    if hard_rejection.is_none() {
                        hard_rejection = Some((snapshot.worker.0.clone(), reason));
                    }
                }
            }
        }
        if candidates.is_empty() {
            return Err(if saw_capacity_only {
                PlacementCondition::WaitingCapacity
            } else if let Some((worker, reason)) = hard_rejection {
                PlacementCondition::HardRejected { worker, reason }
            } else {
                PlacementCondition::NoMatchingWorker
            });
        }
        // Deterministic ordering: score desc, then stable identity.
        candidates.sort_by(|(a, sa), (b, sb)| {
            sb.cmp(sa)
                .then_with(|| a.region.cmp(&b.region))
                .then_with(|| a.worker.0.cmp(&b.worker.0))
        });
        let (chosen, score) = candidates[0];
        Ok(PlacementDecision {
            id: PlacementId(format!("placement/{work_key}")),
            work_key: work_key.to_owned(),
            worker: chosen.worker.clone(),
            region: chosen.region.clone(),
            hard_proof: StaticPlacementProof::ProvenAgainstDescriptor,
            soft_score: score,
        })
    }

    /// Whether any worker is hard-eligible (used by governance to classify
    /// NO_MATCHING_WORKER vs WAITING_CAPACITY).
    pub fn has_eligible(
        &self,
        requirements: &ExecutionRequirements,
    ) -> Result<bool, MatchRejected> {
        for snapshot in self.registry.available() {
            if matches!(
                self.eligible(snapshot, requirements),
                Ok(()) | Err(HardRejection::NoFreeSlots)
            ) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Whether the soft preference list requests a given preference kind
/// (tests assert soft cannot widen hard constraints).
#[must_use]
pub fn requests_preference(soft: &SoftInputs, preference: PlacementPreference) -> bool {
    match preference {
        PlacementPreference::ArtifactLocality | PlacementPreference::WarmModelCache => {
            !soft.preferred_artifact_keys.is_empty()
        }
        PlacementPreference::LowerLoad => true,
        PlacementPreference::LowerCost => soft.max_cost_rank.is_some(),
    }
}
