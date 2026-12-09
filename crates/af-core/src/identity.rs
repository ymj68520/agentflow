//! The frozen five-category identity classification (v1 baseline).
//!
//! The frozen v1 baseline (`docs/agent-workflow-architecture-research-v6.md`
//! §22.3, carried into the consolidated architecture SPEC appendix A) requires
//! object identity to be split into exactly five categories:
//!
//! ```text
//! Stable Logical Identity       (Entity)      mutable logical identity
//! Immutable Revision Identity   (Revision)    immutable version + digest
//! Content Digest                (Artifact)    immutable content-addressed object
//! Runtime Occurrence Identity   (Occurrence)  runtime instance
//! Authority / Lease Identity    (Authority)   grant / lease / permit lifecycle object
//! ```
//!
//! and forbids one hash ID from serving all of those roles: `Name / Stable ID
//! / Content Digest` are distinct fields, and `(name, version)` resolves to an
//! immutable digest rather than being conflated with one.
//!
//! This module materializes that classification as a **closed, type-level**
//! statement:
//!
//! - the five [`CategoryMarker`] markers are uninhabited enums, publicly
//!   nameable but never constructible at the value level, and the marker
//!   trait is sealed — downstream crates cannot invent a sixth category;
//! - identity-bearing types declare exactly one category via
//!   [`IdentityCategory`]; generic code can then *require* a specific
//!   category ([`require_category`]) and the compiler rejects cross-category
//!   substitution. A content digest can never stand in for a logical
//!   identity, and a logical identity can never masquerade as a digest;
//! - [`category_name`] exposes the diagnostic category string. It is not a
//!   wire format and must never be confused with a HashV1 domain name.
//!
//! What this module deliberately does **not** do: allocate IDs, define wire
//! bytes, or add digest domains. The durable runtime is a later phase, so
//! Runtime Occurrence Identity (Run / ExecutionEpoch / ScopeInstance /
//! TaskInvocation / TaskAttempt) and Authority / Lease Identity objects do
//! not exist as types yet; their categories are reserved by the closed marker
//! set so those phases classify their types instead of redefining the
//! taxonomy. `Immutable Revision Identity` is likewise reserved: published
//! revision coordinates are pending the component publishing phase
//! (`docs/implementation/phase-04b0b-identity-decisions.md` is a
//! non-normative design proposal, not a frozen ABI).
//!
//! # Examples
//!
//! The compile-time enforcement pattern: generic code pins the category, and
//! cross-category substitution becomes a type error (machine-checked negative
//! proof — this must not compile, because a content digest is not a logical
//! identity):
//!
//! ```compile_fail
//! use af_core::identity::{IdentityCategory, StableLogical};
//! use af_core::DigestDomain;
//! use af_core::DigestRef;
//!
//! fn only_logical<T: IdentityCategory<Category = StableLogical>>(value: &T) {
//!     let _ = value;
//! }
//!
//! let digest = DigestRef::compute(DigestDomain::Value, b"payload");
//! only_logical(&digest);
//! ```
//!
//! Positive classification:
//!
//! ```
//! use af_core::identity::{category_name, ContentDigest, IdentityCategory};
//!
//! fn assert_content_digest<T: IdentityCategory<Category = ContentDigest>>() {}
//! assert_content_digest::<af_core::DigestRef>();
//! assert_eq!(category_name::<af_core::DigestRef>(), "content-digest");
//! ```

use crate::digest::DigestRef;

/// Sealed: only the five frozen category markers implement this.
mod sealed {
    pub trait Sealed {}
}

/// Type-level marker of one of the five frozen identity categories.
///
/// Sealed: implemented exactly for the five uninhabited marker enums below.
/// The category set can only grow through an explicit normative change to
/// this module (the marker trait cannot be implemented downstream).
pub trait CategoryMarker: sealed::Sealed {
    /// Diagnostic category name. This is not a wire format and not a HashV1
    /// domain string; implementations must never hash, sign, or persist it.
    const NAME: &'static str;
}

/// Stable Logical Identity (Entity) — mutable logical identity, e.g.
/// `(catalog, name)` component identity or a specification namespace. Never a
/// hash, never a physical endpoint.
pub enum StableLogical {}

/// Immutable Revision Identity (Revision) — immutable version coordinate that
/// resolves to a content digest. Reserved until the publishing phase freezes
/// the revision types.
pub enum ImmutableRevision {}

/// Content Digest (Artifact) — immutable content-addressed object identity,
/// carried by [`DigestRef`] (algorithm, domain and hex travel together).
pub enum ContentDigest {}

/// Runtime Occurrence Identity (Occurrence) — identity of a runtime instance
/// (Run / ExecutionEpoch / ScopeInstance / TaskInvocation / TaskAttempt).
/// Reserved for the durable-runtime phase.
pub enum RuntimeOccurrence {}

/// Authority / Lease Identity (Authority) — grant / lease / permit lifecycle
/// object identity. Reserved for the authority phase; physical identities
/// (worker, region, dispatch fence) never mix into [`StableLogical`].
pub enum AuthorityLease {}

impl sealed::Sealed for StableLogical {}
impl sealed::Sealed for ImmutableRevision {}
impl sealed::Sealed for ContentDigest {}
impl sealed::Sealed for RuntimeOccurrence {}
impl sealed::Sealed for AuthorityLease {}

impl CategoryMarker for StableLogical {
    const NAME: &'static str = "stable-logical";
}

impl CategoryMarker for ImmutableRevision {
    const NAME: &'static str = "immutable-revision";
}

impl CategoryMarker for ContentDigest {
    const NAME: &'static str = "content-digest";
}

impl CategoryMarker for RuntimeOccurrence {
    const NAME: &'static str = "runtime-occurrence";
}

impl CategoryMarker for AuthorityLease {
    const NAME: &'static str = "authority-lease";
}

/// The closed set of frozen category names, in normative order.
pub const CATEGORY_NAMES: [&str; 5] = [
    StableLogical::NAME,
    ImmutableRevision::NAME,
    ContentDigest::NAME,
    RuntimeOccurrence::NAME,
    AuthorityLease::NAME,
];

/// Classifies an identity-bearing type into exactly one frozen category.
///
/// Implementations live next to the classified type (orphan rule) and must
/// classify, not transform: an implementation never converts a value into
/// another category's representation. This is a compile-time statement only —
/// it allocates nothing and adds no runtime representation.
pub trait IdentityCategory {
    /// The frozen category of this identity type.
    type Category: CategoryMarker;
}

impl IdentityCategory for DigestRef {
    type Category = ContentDigest;
}

/// Statically requires `T` to carry identity category `C` and returns the
/// value unchanged.
///
/// This is the enforcement pattern for APIs that must reject cross-category
/// substitution at compile time: a function taking "a stable logical
/// identity" is typed `T: IdentityCategory<Category = StableLogical>` and the
/// compiler then refuses every digest, lease, or occurrence type.
pub fn require_category<C, T>(value: &T) -> &T
where
    C: CategoryMarker,
    T: IdentityCategory<Category = C>,
{
    value
}

/// The diagnostic category name of `T`'s identity category.
pub fn category_name<T: IdentityCategory>() -> &'static str {
    <T::Category as CategoryMarker>::NAME
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_names_are_the_frozen_five() {
        assert_eq!(
            CATEGORY_NAMES,
            [
                "stable-logical",
                "immutable-revision",
                "content-digest",
                "runtime-occurrence",
                "authority-lease",
            ]
        );
    }

    #[test]
    fn digest_ref_is_a_content_digest() {
        let digest = DigestRef::compute(crate::DigestDomain::Value, b"payload");
        assert_eq!(require_category::<ContentDigest, _>(&digest), &digest);
        assert_eq!(category_name::<DigestRef>(), "content-digest");
    }
}
