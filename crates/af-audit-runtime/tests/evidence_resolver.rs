//! Primary Evidence Resolver tests (P19 task §4/§5).

use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::hardening::EvidenceResolutionLevel;
use af_audit_runtime::resolver::{
    AuthorityObject, AuthorityObjectState, AuthoritySnapshot, EvidenceResolutionContext,
    PrimaryEvidenceResolver, SnapshotEvidenceResolver, TEST_ONLY_AUTHORITY_SNAPSHOT,
};

fn digest_hex(seed: &str) -> String {
    af_audit_runtime::integrity::frame_hash("authority", seed.as_bytes())
        .as_hex()
        .to_string()
}

fn reference(kind: &str, seed: &str) -> PrimaryEvidenceRef {
    PrimaryEvidenceRef::new(kind, "af-effect-runtime", seed, &digest_hex(seed)).unwrap()
}

fn context(snapshot_revision: u64) -> EvidenceResolutionContext {
    EvidenceResolutionContext {
        run_id: "run-p19".to_string(),
        execution_epoch: 2,
        owner_generation: 4,
        required_scope: "database.read".to_string(),
        snapshot_revision,
    }
}

fn object(kind: &str, identity: &str, state: AuthorityObjectState) -> AuthorityObject {
    AuthorityObject {
        evidence_kind: kind.to_string(),
        identity_reference: identity.to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "pdp-snapshot".to_string(),
        revision: 7,
        material_digest_hex: digest_hex(identity),
        run_id: "run-p19".to_string(),
        execution_epoch: 2,
        grant_scope: "database.read".to_string(),
        producer: "effect-runtime".to_string(),
        state,
    }
}

#[test]
fn well_formed_but_unregistered_reference_stays_below_authority() {
    let snapshot = AuthoritySnapshot::new(1);
    let resolver = SnapshotEvidenceResolver::new(&snapshot);
    let reference = reference("EffectGrant", "g1");
    let verdict = resolver.resolve(&reference, &context(1));
    assert_eq!(verdict.level, EvidenceResolutionLevel::DigestSelfConsistent);
    assert_eq!(verdict.error_code, Some("AHV-003"));
    assert!(!verdict.level.authority_sufficient());
}

#[test]
fn registered_object_resolves_to_context_verified() {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(object("EffectGrant", "g1", AuthorityObjectState::Active));
    let resolver = SnapshotEvidenceResolver::new(&snapshot);
    let verdict = resolver.resolve(&reference("EffectGrant", "g1"), &context(1));
    assert_eq!(verdict.error_code, None);
    assert_eq!(
        verdict.level,
        EvidenceResolutionLevel::AuthorityAndContextVerified
    );
    assert_eq!(verdict.resolved_identity.as_deref(), Some("g1"));
}

#[test]
fn self_consistent_digest_with_wrong_authority_is_rejected() {
    // The reference digest is self-consistent but no object backs it.
    let snapshot = AuthoritySnapshot::new(1);
    let resolver = SnapshotEvidenceResolver::new(&snapshot);
    let verdict = resolver.resolve(&reference("PolicyDecision", "p1"), &context(1));
    assert_eq!(verdict.error_code, Some("AHV-003"));
}

#[test]
fn digest_mismatch_against_authoritative_object_is_rejected() {
    let mut snapshot = AuthoritySnapshot::new(1);
    let mut registered = object("EffectGrant", "g2", AuthorityObjectState::Active);
    registered.material_digest_hex = digest_hex("different-material");
    snapshot.register(registered);
    let resolver = SnapshotEvidenceResolver::new(&snapshot);
    let verdict = resolver.resolve(&reference("EffectGrant", "g2"), &context(1));
    assert_eq!(verdict.error_code, Some("AHV-005"));
}

#[test]
fn stale_snapshot_revision_is_rejected() {
    let mut snapshot = AuthoritySnapshot::new(3);
    snapshot.register(object("EffectGrant", "g3", AuthorityObjectState::Active));
    let resolver = SnapshotEvidenceResolver::new(&snapshot);
    let verdict = resolver.resolve(&reference("EffectGrant", "g3"), &context(2));
    assert_eq!(verdict.error_code, Some("AHV-007"));
}

#[test]
fn revoked_and_expired_authority_is_unusable() {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(object("EffectGrant", "g4", AuthorityObjectState::Revoked));
    let resolver = SnapshotEvidenceResolver::new(&snapshot);
    let revoked = resolver.resolve(&reference("EffectGrant", "g4"), &context(1));
    assert_eq!(revoked.error_code, Some("AHV-007"));

    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(object("EffectGrant", "g5", AuthorityObjectState::Expired));
    let resolver = SnapshotEvidenceResolver::new(&snapshot);
    let expired = resolver.resolve(&reference("EffectGrant", "g5"), &context(1));
    assert_eq!(expired.error_code, Some("AHV-007"));
}

#[test]
fn run_epoch_and_scope_binding_is_enforced() {
    let mut snapshot = AuthoritySnapshot::new(1);
    snapshot.register(object("EffectGrant", "g6", AuthorityObjectState::Active));
    let resolver = SnapshotEvidenceResolver::new(&snapshot);

    let mut wrong_run = context(1);
    wrong_run.run_id = "run-other".to_string();
    assert_eq!(
        resolver
            .resolve(&reference("EffectGrant", "g6"), &wrong_run)
            .error_code,
        Some("AHV-006")
    );

    let mut wrong_scope = context(1);
    wrong_scope.required_scope = "database.write".to_string();
    assert_eq!(
        resolver
            .resolve(&reference("EffectGrant", "g6"), &wrong_scope)
            .error_code,
        Some("AHV-006")
    );
}

#[test]
fn unknown_evidence_kind_and_missing_run_admission_are_blocked() {
    // Unknown kinds are rejected at reference construction itself.
    let unknown =
        PrimaryEvidenceRef::new("InventedKind", "af-effect-runtime", "x", &digest_hex("x"));
    assert_eq!(unknown.unwrap_err().code(), "AUV-002");

    // RunAdmission stays a missing primary source, even when well formed.
    let snapshot = AuthoritySnapshot::new(1);
    let resolver = SnapshotEvidenceResolver::new(&snapshot);
    let admission =
        PrimaryEvidenceRef::new("RunAdmissionRecord", "(none)", "a1", &digest_hex("a1"))
            .unwrap_err();
    assert_eq!(admission.code(), "AUV-002");

    // A registered-but-unbacked reference reaches the resolver and stays
    // below authority (self-consistent digest alone is insufficient).
    let verdict = resolver.resolve(&reference("EffectGrant", "g9"), &context(1));
    assert_eq!(verdict.error_code, Some("AHV-003"));
}

#[test]
fn snapshot_is_explicitly_test_only() {
    let snapshot = AuthoritySnapshot::new(1);
    assert_eq!(snapshot.marker, TEST_ONLY_AUTHORITY_SNAPSHOT);
}
