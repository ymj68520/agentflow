//! P7 interaction identity kinds (SPEC P7 §5.1): isolated typed internal
//! identifiers, each classified under the frozen P1 five-category system
//! (`af_core::identity`). Every identity is Run-scoped; none is a bare
//! reusable business key. No final public ID ABI is created — byte
//! derivations are not frozen (SPEC P7 §2.1: all four are
//! NORMATIVE_SEMANTICS_ONLY / MISSING at field level).
//!
//! | kind | frozen P1 category | scope |
//! |---|---|---|
//! | [`InteractionId`] | `RuntimeOccurrence` | one external signal interaction |
//! | [`CorrelationHandle`] | `RuntimeOccurrence` | stable target/correlation of a signal |
//! | [`TimerId`] | `RuntimeOccurrence` | one armed timer (deterministic derived id) |
//! | [`ChildExecutionId`] | `RuntimeOccurrence` | one owned child execution |

use af_core::identity::{IdentityCategory, RuntimeOccurrence, category_name, require_category};

macro_rules! interaction_identity {
    ($(#[$doc:meta])* $name:ident, $category:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub String);

        impl IdentityCategory for $name {
            type Category = $category;
        }

        impl $name {
            /// Compile-time category witness: a function requiring this
            /// category refuses every other identity family.
            #[must_use]
            pub fn category_witness(&self) -> &'static str {
                require_category::<$category, $name>(self);
                category_name::<$name>()
            }

            /// The stable string identity (internal representation).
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

// P7 interaction identities are runtime occurrences, never authority leases.
// The `AuthorityLease` import is retained to make the category boundary
// explicit at compile time: a lease id can never stand in for an interaction
// id.
interaction_identity!(
    /// One external interaction: a single typed durable signal a run
    /// observes (v6 §4.4; independent interaction id recommended).
    InteractionId,
    RuntimeOccurrence
);
interaction_identity!(
    /// The stable correlation handle of a signal (v6 §4.4: a reusable
    /// business key alone is insufficient). Internal form; the frozen
    /// machine encoding of correlation is BLOCKED.
    CorrelationHandle,
    RuntimeOccurrence
);
interaction_identity!(
    /// One armed timer (v6 §22.3 subordinate-object derived-id preference;
    /// concrete TimerId derivation is not frozen).
    TimerId,
    RuntimeOccurrence
);
interaction_identity!(
    /// One owned child execution (distinct from the child's own Run
    /// identity; the machine linkage is a documented missing field).
    ChildExecutionId,
    RuntimeOccurrence
);
