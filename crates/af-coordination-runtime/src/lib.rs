//! `af-coordination-runtime` — single-process distributed coordination
//! simulation (P9): scheduler governance pipeline, deterministic
//! placement over the frozen static execution-requirements matcher,
//! atomic capacity admission, run-ownership lease/fencing over P5 CAS,
//! command dispatcher fencing, regional candidate ingress and
//! partition/RPO safety.
//!
//! Status: **INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED**
//!
//! Non-claims:
//! * Not a production distributed runtime: no real scheduler, lease
//!   service, multi-region storage or cross-process recovery.
//! * No RPO=0 claim: replica-takeover safety is proven for the in-process
//!   model only; real replication/auto-failover stays BLOCKED.
//! * Reuse, never duplication: run ownership/writer fence live in P5
//!   (`af-durability`), attempt generation/leases in P6
//!   (`af-worker-protocol`), hard placement matching in `af-execution`,
//!   security enforcement in P8 (`af-effect-runtime`). This crate adds
//!   only the missing coordination governance/region/partition layer.
//! * Scheduler decides WHEN/WHERE only: it never creates invocations,
//!   decides branch/retry/loop, writes the journal or mutates a
//!   SemanticBudget. Operational conditions (no matching worker /
//!   waiting capacity/quota) are not workflow failures.
//! * Coordination state is side state (Coordination Authority plane,
//!   v6 §25.6): no new Workflow Truth plane, no journal facts, no
//!   serde wire on internal types, no wall clock (virtual ticks only).

pub mod admission;
pub mod capability;
pub mod dispatcher;
pub mod fairness;
pub mod governance;
pub mod identity;
pub mod invariants;
pub mod ownership;
pub mod partition;
pub mod placement;
pub mod region;
pub mod scheduler;
pub mod time;

pub use admission::{AdmissionController, AdmissionDenial, CapacityReservation, ReservationState};
pub use capability::{HardRejection, HardRequirements, SoftScore, WorkerRegistry, WorkerSnapshot};
pub use dispatcher::{DispatchDecision, DispatcherCoordinator};
pub use fairness::{HierarchicalFairQueue, QueuedWork};
pub use governance::{EligibilityPolicy, GovernanceDenial, Priority, QuotaLedger, QuotaLimit};
pub use identity::{
    HierarchyNode, IngressId, PlacementId, RegionId, ReservationId, RunOwnershipLeaseId, TenantId,
};
pub use invariants::{CoordinationViolation, OwnershipHistory};
pub use ownership::{OwnershipCoordinator, OwnershipDenial, RunOwnershipLease, Takeover};
pub use partition::{Fault, FaultInjection, FaultOutcome, PartitionDenial, Replica};
pub use placement::{PlacementCondition, PlacementDecision, PlacementMatcher, SoftInputs};
pub use region::{IngressDenial, IngressState, PendingCandidate, RegionalIngress};
pub use scheduler::{ReadyWork, Scheduler, SchedulingCondition, SchedulingOutcome};
pub use time::VirtualTick;
