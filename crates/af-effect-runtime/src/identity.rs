//! P8 security identity kinds (SPEC P8 §6.1): isolated typed internal
//! identifiers classified under the frozen P1 five-category system.
//! Identity ≠ Authority ≠ Credential: a principal id is not a grant id, and
//! an opaque credential token is never a workflow identity.
//!
//! | kind | frozen P1 category | scope |
//! |---|---|---|
//! | [`EffectIntentId`] | `RuntimeOccurrence` | one exact resource-operation request |
//! | [`ProviderDispatchId`] | `RuntimeOccurrence` | one committed provider dispatch record |
//! | [`ReservationId`] | `RuntimeOccurrence` | one budget reservation |
//! | [`ObligationId`] | `RuntimeOccurrence` | one policy obligation instance |
//! | [`GrantId`] | `AuthorityLease` | one exact-intent EffectGrant |
//! | [`CredentialLeaseId`] | `AuthorityLease` | one short-lived broker lease |
//! | [`ReconciliationId`] | `RuntimeOccurrence` | one controlled reconciliation effect |
//! | [`ProvenanceNodeId`] | `ContentDigest` | one content-addressed lineage node |

use af_core::identity::{
    AuthorityLease, ContentDigest, IdentityCategory, RuntimeOccurrence, category_name,
    require_category,
};

macro_rules! security_identity {
    ($(#[$doc:meta])* $name:ident, $category:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub String);

        impl IdentityCategory for $name {
            type Category = $category;
        }

        impl $name {
            /// Compile-time category witness.
            #[must_use]
            pub fn category_witness(&self) -> &'static str {
                require_category::<$category, $name>(self);
                category_name::<$name>()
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

security_identity!(
    /// One exact EffectIntent (a single concrete resource operation).
    EffectIntentId,
    RuntimeOccurrence
);
security_identity!(
    /// One committed-before-call provider dispatch record.
    ProviderDispatchId,
    RuntimeOccurrence
);
security_identity!(
    /// One semantic-budget reservation (held/settled/released).
    ReservationId,
    RuntimeOccurrence
);
security_identity!(
    /// One policy obligation instance (PENDING/SATISFIED/DENIED/EXPIRED).
    ObligationId,
    RuntimeOccurrence
);
security_identity!(
    /// One controlled reconciliation effect.
    ReconciliationId,
    RuntimeOccurrence
);
security_identity!(
    /// One exact-intent, default single-use EffectGrant.
    GrantId,
    AuthorityLease
);
security_identity!(
    /// One short-lived, audience/resource/operation-bound credential lease.
    CredentialLeaseId,
    AuthorityLease
);

/// Content-addressed provenance node id (derived from the node's exact
/// content; classification = ContentDigest, like other digest identities).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProvenanceNodeId(pub String);

impl IdentityCategory for ProvenanceNodeId {
    type Category = ContentDigest;
}

impl ProvenanceNodeId {
    #[must_use]
    pub fn category_witness(&self) -> &'static str {
        require_category::<ContentDigest, Self>(self);
        category_name::<Self>()
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ProvenanceNodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
