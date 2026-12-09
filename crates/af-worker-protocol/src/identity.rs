//! Worker-protocol identity kinds (SPEC P6 §4.3): six isolated identity
//! families, each a distinct typed internal identifier classified under the
//! frozen P1 five-category system (`af_core::identity`). No bare string
//! serves all identities, and no final public ID ABI is created (byte
//! derivations are not frozen).
//!
//! | kind | frozen P1 category | scope |
//! |---|---|---|
//! | [`InvocationId`] | `RuntimeOccurrence` | one logical business invocation |
//! | [`AttemptId`] | `RuntimeOccurrence` | one attempt of an invocation |
//! | [`WorkerId`] | `RuntimeOccurrence` | one physical worker instance |
//! | [`LeaseId`] | `AuthorityLease` | one attempt execution lease |
//! | [`StartPermitId`] | `AuthorityLease` | one issued start permit |
//! | run/epoch | `af_durability::RunIdentity` | canonical run scope |
//!
//! `ExecutionGeneration` is intentionally **not** re-declared here: it is
//! `af_durability::AttemptExecutionGeneration`, the same distinct newtype P5
//! fencing uses — structurally incapable of sharing a counter with
//! `RunOwnerGeneration` / `CommandDispatchGeneration` / the writer fence
//! (SPEC P6 §5.2).

use af_core::identity::{
    AuthorityLease, IdentityCategory, RuntimeOccurrence, category_name, require_category,
};

macro_rules! protocol_identity {
    ($(#[$doc:meta])* $name:ident, $category:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub String);

        impl IdentityCategory for $name {
            type Category = $category;
        }

        impl $name {
            /// Compile-time category witness (P1 `require_category`
            /// enforcement pattern): a function requiring this category
            /// refuses every other identity family.
            #[must_use]
            pub fn category_witness(&self) -> &'static str {
                require_category::<$category, $name>(self);
                category_name::<$name>()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

protocol_identity!(
    /// One logical business invocation (retry creates new attempts, never a
    /// new invocation — SPEC P6 §4.1).
    InvocationId,
    RuntimeOccurrence
);
protocol_identity!(
    /// One attempt of an invocation; ordinal contiguous, at most one
    /// non-terminal business attempt per invocation.
    AttemptId,
    RuntimeOccurrence
);
protocol_identity!(
    /// One physical worker instance (placement target; never a logical or
    /// authority identity).
    WorkerId,
    RuntimeOccurrence
);
protocol_identity!(
    /// One attempt execution lease (authority-lifecycle object).
    LeaseId,
    AuthorityLease
);
protocol_identity!(
    /// One issued start permit (authority-lifecycle object).
    StartPermitId,
    AuthorityLease
);

/// The attempt/invocation pair binding carried by every protocol object
/// (never a bare string; the two kinds are distinct types).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttemptBinding {
    pub invocation: InvocationId,
    pub attempt: AttemptId,
}

impl AttemptBinding {
    /// Binds an invocation to one of its attempts.
    #[must_use]
    pub const fn new(invocation: InvocationId, attempt: AttemptId) -> Self {
        Self {
            invocation,
            attempt,
        }
    }
}
