//! P9 coordination identities under the frozen P1 category system.
//! Region/tenant/placement/reservation/ingress are coordination-plane
//! identities; they never enter workflow semantic identity (v6 §25.6
//! Coordination Authority; region excluded from CommandId/IR/state).

use af_core::identity::{IdentityCategory, RuntimeOccurrence, category_name, require_category};

/// Physical coordination region (operational, never semantic).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionId(pub String);

/// Platform tenant (multi-tenant scheduling hierarchy).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TenantId(pub String);

/// Hierarchy node under a tenant (project/workflow path).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HierarchyNode(pub String);

/// One placement decision identity (internal; not a semantic id).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlacementId(pub String);

/// Atomic admission capacity reservation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReservationId(pub String);

/// Durable ingress entry for an external candidate.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IngressId(pub String);

macro_rules! coord_identity {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub String);

        impl IdentityCategory for $name {
            type Category = RuntimeOccurrence;
        }

        impl $name {
            #[must_use]
            pub fn category_witness(&self) -> &'static str {
                require_category::<RuntimeOccurrence, _>(self);
                category_name::<Self>()
            }

            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

coord_identity!(
    /// Coordination-plane lease for run ownership (spec-named
    /// `RunOwnershipLease`; distinct from JournalWriterFence).
    RunOwnershipLeaseId
);
coord_identity!(
    /// One scheduled work item handled by the fair queue.
    ReadyWorkId
);
