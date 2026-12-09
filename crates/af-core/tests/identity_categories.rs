//! Conformance tests for the frozen five-category identity classification
//! (v1 baseline §22.3, consolidated SPEC appendix A).
//!
//! Expectations are fixed by the normative text (the five category names and
//! which category each type carries), never generated from the implementation.

use af_core::identity::{
    AuthorityLease, CATEGORY_NAMES, CategoryMarker, ContentDigest, ImmutableRevision,
    RuntimeOccurrence, StableLogical, category_name, require_category,
};
use af_core::{DigestDomain, DigestRef};

fn assert_category<C, T>(value: &T) -> &T
where
    C: CategoryMarker,
    T: af_core::identity::IdentityCategory<Category = C>,
{
    require_category::<C, T>(value)
}

#[test]
fn the_category_set_is_exactly_the_frozen_five() {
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
    // All five markers are nameable and carry distinct names.
    let names = [
        <StableLogical as CategoryMarker>::NAME,
        <ImmutableRevision as CategoryMarker>::NAME,
        <ContentDigest as CategoryMarker>::NAME,
        <RuntimeOccurrence as CategoryMarker>::NAME,
        <AuthorityLease as CategoryMarker>::NAME,
    ];
    for (i, a) in names.iter().enumerate() {
        for b in names.iter().skip(i + 1) {
            assert_ne!(a, b, "category names must be distinct");
        }
    }
}

#[test]
fn a_digest_is_a_content_digest_and_nothing_else_requires_it() {
    let digest = DigestRef::compute(DigestDomain::Artifact, b"artifact bytes");
    // DigestRef is classified as ContentDigest — this compiles and the value
    // passes through unchanged.
    assert_eq!(assert_category::<ContentDigest, _>(&digest), &digest);
    assert_eq!(category_name::<DigestRef>(), "content-digest");
}

#[test]
fn digest_category_names_are_not_hash_domain_names() {
    // The diagnostic category vocabulary must not collide with, or resolve
    // into, the frozen HashV1 domain registry: category strings are never
    // digest domains.
    for name in CATEGORY_NAMES {
        assert!(
            DigestDomain::from_registry_name(name).is_err(),
            "category name {name:?} must not be a HashV1 domain"
        );
    }
}

#[test]
fn a_digest_ref_never_degrades_into_a_logical_identity_coordinate() {
    // `sha256/<domain>/<hex>` is a convenience display, not an identity that
    // can be reinterpreted as another category's coordinate: parsing it back
    // requires a registry domain, and no category name is one.
    let digest = DigestRef::compute(DigestDomain::Value, b"payload");
    let displayed = digest.to_string();
    let reparsed = DigestRef::from_display(&displayed).expect("convenience form round-trips");
    assert_eq!(reparsed, digest);
    assert_eq!(reparsed.domain(), DigestDomain::Value);
}
