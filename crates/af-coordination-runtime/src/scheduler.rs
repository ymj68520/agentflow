//! Scheduler governance pipeline (v6 §22.16):
//! `READY → Governance Eligibility → Hierarchical Fair Queue → Priority
//! → Placement → Atomic Admission Reservation → Dispatch`.
//!
//! The scheduler decides WHEN/WHERE only (v6 L1408): it never creates a
//! TaskInvocation, never decides branch/retry/loop, never mutates a
//! SemanticBudget and never writes the journal. Operational conditions
//! (NO_MATCHING_WORKER / WAITING_CAPACITY / waiting quota) are not
//! workflow failures and consume no workflow retry budget.

use crate::admission::{AdmissionController, AdmissionDenial};
use crate::capability::WorkerRegistry;
use crate::fairness::{HierarchicalFairQueue, QueuedWork};
use crate::governance::{EligibilityPolicy, GovernanceDenial, Priority, QuotaLedger};
use crate::identity::{HierarchyNode, TenantId};
use crate::placement::SoftInputs;
use crate::placement::{PlacementCondition, PlacementDecision, PlacementMatcher};
use af_execution::model::ExecutionRequirements;

/// A ready-work request: sourced only from a committed scheduling
/// command (the P6 ticket's command id is carried for traceability).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyWork {
    pub key: String,
    pub command_id_hex: String,
    pub tenant: TenantId,
    pub hierarchy: Vec<HierarchyNode>,
    pub priority: Priority,
    pub requirements: ExecutionRequirements,
    pub soft: SoftInputs,
    pub safety_tags: Vec<String>,
}

/// The scheduler's per-tick decision for one work item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedulingOutcome {
    /// Reservation held; dispatch can hand the item to AttemptController.
    Admitted {
        work_key: String,
        placement: PlacementDecision,
    },
    /// Operational condition (not a workflow failure, no retry spent).
    Waiting(SchedulingCondition),
    /// Governance refused admission.
    Refused(GovernanceDenial),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedulingCondition {
    NoMatchingWorker,
    WaitingCapacity,
    HardRejected {
        worker: String,
        reason: af_execution::MatchRejected,
    },
    WaitingQuota,
    GovernanceUnavailable,
}

/// One deterministic scheduler over the governance/fairness/placement/
/// admission components.
pub struct Scheduler<'a> {
    pub quota: &'a mut QuotaLedger,
    pub eligibility: &'a EligibilityPolicy,
    pub queue: &'a mut HierarchicalFairQueue,
    pub registry: &'a WorkerRegistry,
    pub universes: &'a af_execution::universe::ExecutionUniverses,
    pub admission: &'a mut AdmissionController,
    pending_tenants: std::collections::BTreeSet<String>,
}

impl<'a> Scheduler<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        quota: &'a mut QuotaLedger,
        eligibility: &'a EligibilityPolicy,
        queue: &'a mut HierarchicalFairQueue,
        registry: &'a WorkerRegistry,
        universes: &'a af_execution::universe::ExecutionUniverses,
        admission: &'a mut AdmissionController,
    ) -> Self {
        Self {
            quota,
            eligibility,
            queue,
            registry,
            universes,
            admission,
            pending_tenants: std::collections::BTreeSet::new(),
        }
    }

    /// Enqueues ready work after quota admission (governance stage).
    /// Re-enqueuing the same work key is idempotent (no duplicate queue
    /// entry, no second quota charge).
    pub fn submit(&mut self, work: &ReadyWork) -> Result<(), GovernanceDenial> {
        if self.queue.contains(&work.key) {
            // Idempotent re-submission: no duplicate queue entry, no
            // second quota charge.
            return Ok(());
        }
        self.eligibility.check(&work.tenant, &work.safety_tags)?;
        self.quota.admit_pending(&work.tenant)?;
        self.pending_tenants.insert(work.tenant.0.clone());
        self.queue.enqueue(QueuedWork {
            key: work.key.clone(),
            tenant: work.tenant.clone(),
            hierarchy: work.hierarchy.clone(),
            priority: work.priority,
            sequence: 0,
        });
        Ok(())
    }

    /// Runs one scheduling tick over the fair queue.
    pub fn tick(
        &mut self,
        work_index: &std::collections::BTreeMap<String, ReadyWork>,
    ) -> Vec<SchedulingOutcome> {
        let mut outcomes = Vec::new();
        while let Some(queued) = self.queue.dequeue() {
            let Some(work) = work_index.get(&queued.key) else {
                // Orphaned queue entry (cancelled work): skip without
                // charging any business retry.
                continue;
            };
            outcomes.push(self.schedule_one(work, queued.tenant.clone()));
        }
        outcomes
    }

    #[allow(clippy::needless_pass_by_value)]
    fn schedule_one(&mut self, work: &ReadyWork, tenant: TenantId) -> SchedulingOutcome {
        // Quota promotion (concurrency governance). Priority cannot
        // bypass this gate.
        if let Err(denial) = self.quota.promote(&tenant) {
            return match denial {
                GovernanceDenial::QuotaExceeded { .. } => {
                    SchedulingOutcome::Waiting(SchedulingCondition::WaitingQuota)
                }
                GovernanceDenial::GovernanceUnavailable => {
                    SchedulingOutcome::Waiting(SchedulingCondition::GovernanceUnavailable)
                }
                other => SchedulingOutcome::Refused(other),
            };
        }
        let matcher = PlacementMatcher::new(self.registry, self.universes);
        let decision = matcher.select(&work.key, &work.requirements, &work.soft);
        match decision {
            Ok(placement) => {
                // Atomic admission reservation; over-commit impossible.
                match self.admission.reserve(&work.key, &placement.worker, 1) {
                    Ok(_) => SchedulingOutcome::Admitted {
                        work_key: work.key.clone(),
                        placement,
                    },
                    Err(AdmissionDenial::OverCommit { .. }) => {
                        self.quota.complete_run(&tenant);
                        SchedulingOutcome::Waiting(SchedulingCondition::WaitingCapacity)
                    }
                    Err(_other) => {
                        self.quota.complete_run(&tenant);
                        SchedulingOutcome::Waiting(SchedulingCondition::WaitingCapacity)
                    }
                }
            }
            Err(condition) => {
                self.quota.complete_run(&tenant);
                SchedulingOutcome::Waiting(match condition {
                    PlacementCondition::NoMatchingWorker => SchedulingCondition::NoMatchingWorker,
                    PlacementCondition::WaitingCapacity => SchedulingCondition::WaitingCapacity,
                    PlacementCondition::HardRejected { worker, reason } => {
                        SchedulingCondition::HardRejected { worker, reason }
                    }
                })
            }
        }
    }

    /// Releases quota + admission after cancellation/completion.
    pub fn release(&mut self, work: &ReadyWork) {
        let _ = self.admission.release(&work.key);
        self.quota.complete_run(&work.tenant);
    }
}
