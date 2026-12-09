//! Regional candidate ingress (v6 §24.18 L4622, §22.5 L3348;
//! SPEC P9 §12): external gateways submit `ExternalSemanticCandidate`
//! only — never a journal write. Pending candidates can durably exist
//! while no run owner is held; routing is best-effort and canonical
//! ordering is decided by the acceptance gate, not network arrival.
//! Region stays physical: it never enters EventKey/CommandId/semantic
//! identity.

use crate::identity::{IngressId, RegionId};
use af_durability::{DedupeInput, ExecutionEpoch, RunIdentity};
use std::collections::BTreeMap;

/// Routing state of an ingressed candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngressState {
    Pending,
    Routed {
        region: usize,
    },
    /// Routing failed; the candidate remains pending, never accepted.
    RoutingFailed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCandidate {
    pub id: IngressId,
    pub run_id: String,
    pub epoch: u64,
    pub origin_region: RegionId,
    pub event_key: String,
    pub dedupe: DedupeInput,
    pub state: IngressState,
    pub ingress_sequence: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngressDenial {
    RunMismatch { expected: String, actual: String },
    EpochMismatch { expected: u64, actual: u64 },
    Duplicate { existing: IngressId },
    UnknownRegion,
}

/// In-process durable-ingress model (cross-region durable ingress is
/// BLOCKED: no real storage backend exists).
#[derive(Debug, Default)]
pub struct RegionalIngress {
    candidates: BTreeMap<String, PendingCandidate>,
    /// EventKey → ingress id for duplicate routing detection.
    by_event_key: BTreeMap<String, String>,
    regions: Vec<RegionId>,
    sequence: u64,
}

impl RegionalIngress {
    #[must_use]
    pub fn with_regions(regions: Vec<RegionId>) -> Self {
        Self {
            regions,
            ..Default::default()
        }
    }

    /// Durable ingress of an external candidate. Rejects cross-run/epoch
    /// routing and duplicate event keys (idempotent: same key returns the
    /// existing ingress id rather than creating a second fact).
    pub fn ingress(
        &mut self,
        run: &RunIdentity,
        origin: RegionId,
        event_key: &str,
    ) -> Result<IngressId, IngressDenial> {
        if !self.regions.contains(&origin) {
            return Err(IngressDenial::UnknownRegion);
        }
        if let Some(existing) = self.by_event_key.get(event_key) {
            return Err(IngressDenial::Duplicate {
                existing: IngressId(existing.clone()),
            });
        }
        self.sequence += 1;
        let id = IngressId(format!("ingress/{}/{}", run.run_id, self.sequence));
        let candidate = PendingCandidate {
            id: id.clone(),
            run_id: run.run_id.clone(),
            epoch: run.epoch.0,
            origin_region: origin,
            event_key: event_key.to_owned(),
            // P5 dedupe digest material (single internal string).
            dedupe: DedupeInput(format!(
                "dedupe/{}/{}/{}",
                run.run_id, run.epoch.0, event_key
            )),
            state: IngressState::Pending,
            ingress_sequence: self.sequence,
        };
        self.by_event_key.insert(event_key.to_owned(), id.0.clone());
        self.candidates.insert(id.0.clone(), candidate);
        Ok(id)
    }

    /// Explicit run/epoch validation used before ingress (the two
    /// identity-facet checks the spec calls out separately).
    pub fn validate_target(
        &self,
        run: &RunIdentity,
        candidate_run: &str,
        candidate_epoch: ExecutionEpoch,
    ) -> Result<(), IngressDenial> {
        if candidate_run != run.run_id {
            return Err(IngressDenial::RunMismatch {
                expected: run.run_id.clone(),
                actual: candidate_run.to_owned(),
            });
        }
        if candidate_epoch.0 != run.epoch.0 {
            return Err(IngressDenial::EpochMismatch {
                expected: run.epoch.0,
                actual: candidate_epoch.0,
            });
        }
        Ok(())
    }

    /// Best-effort routing to the current owner's region. A failed route
    /// leaves the candidate pending (it is not canonically accepted).
    pub fn route(
        &mut self,
        id: &IngressId,
        owner_region: Option<&RegionId>,
    ) -> Result<(), IngressDenial> {
        let Some(candidate) = self.candidates.get_mut(&id.0) else {
            return Err(IngressDenial::UnknownRegion);
        };
        let Some(region) = owner_region else {
            candidate.state = IngressState::RoutingFailed;
            return Ok(());
        };
        let Some(index) = self.regions.iter().position(|r| r == region) else {
            candidate.state = IngressState::RoutingFailed;
            return Ok(());
        };
        candidate.state = IngressState::Routed { region: index };
        Ok(())
    }

    /// Removes a candidate after canonical acceptance (the owner consumes
    /// it through the P5 gate; this only clears the ingress staging).
    pub fn mark_accepted(&mut self, id: &IngressId) -> bool {
        if let Some(candidate) = self.candidates.remove(&id.0) {
            self.by_event_key.remove(&candidate.event_key);
            true
        } else {
            false
        }
    }

    pub fn pending(&self) -> impl Iterator<Item = &PendingCandidate> {
        self.candidates
            .values()
            .filter(|c| c.state == IngressState::Pending || c.state == IngressState::RoutingFailed)
    }

    #[must_use]
    pub fn get(&self, id: &IngressId) -> Option<&PendingCandidate> {
        self.candidates.get(&id.0)
    }

    /// Canonical ordering: by ingress sequence (durable arrival), never
    /// by region or wall-clock arrival.
    #[must_use]
    pub fn canonical_order(&self) -> Vec<&IngressId> {
        let mut items: Vec<&PendingCandidate> = self.candidates.values().collect();
        items.sort_by_key(|c| c.ingress_sequence);
        items.iter().map(|c| &c.id).collect()
    }
}
