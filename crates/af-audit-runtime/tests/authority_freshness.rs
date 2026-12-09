//! P26 mandatory commit freshness tests (INV-P26-01/04), covering the
//! AF-01..AF-12 prepare→commit changes, live grant/policy revocation and
//! missing authority sources with deterministic faults.

mod common;

use af_audit_runtime::admission::{ActionTransitionStore, AdmissionStoreIdentity};
use af_audit_runtime::ecv::ExecutionClosureError;
use af_audit_runtime::enforcement::{VerifiedStoreOwnershipContext, bind_store_ownership};
use af_audit_runtime::freshness::{
    AuthorityFreshnessFault, CommitAuthorityExpectation, CommitAuthorityGuard,
    CommitFreshnessStage, GrantAuthorityBinding,
};
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::store_authority::{
    StoreGeneration, StoreInstanceIdentity, TestStoreAuthorityRegistry,
};

fn active_grant() -> AuthorityObject {
    AuthorityObject {
        evidence_kind: "EffectGrant".to_string(),
        identity_reference: "g1".to_string(),
        source_crate: "af-effect-runtime".to_string(),
        authority_source: "p26-fixture".to_string(),
        revision: 7,
        material_digest_hex: "g1".to_string(),
        run_id: "run-1".to_string(),
        execution_epoch: 1,
        grant_scope: "scope-1".to_string(),
        producer: "runtime".to_string(),
        state: AuthorityObjectState::Active,
    }
}

fn grant_binding() -> GrantAuthorityBinding {
    // P27: struct literals are sealed; the freshness guard tests exercise the
    // P26 ECV checks directly, so the binding uses the explicit untrusted
    // constructor. The trusted path is tested separately in trusted_authority.
    GrantAuthorityBinding::untrusted_caller_supplied("EffectGrant", "g1", 7, "scope-1", 1)
}

struct FreshnessHarness {
    registry: TestStoreAuthorityRegistry,
    context: VerifiedStoreOwnershipContext,
    store: ActionTransitionStore,
    snapshot: AuthoritySnapshot,
}

impl FreshnessHarness {
    fn new(discriminator: &str) -> Self {
        let identity = AdmissionStoreIdentity::default_in_process();
        let instance = StoreInstanceIdentity::new(&identity.label, discriminator);
        let mut registry = TestStoreAuthorityRegistry::new();
        registry
            .register(&instance, StoreGeneration::initial())
            .unwrap();
        let token = registry
            .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
            .unwrap();
        let mut store = ActionTransitionStore::new();
        bind_store_ownership(&mut store, &token);
        let context = registry.admission_context(&token).unwrap();
        let mut snapshot = AuthoritySnapshot::new(1);
        snapshot.register(active_grant());
        Self {
            registry,
            context,
            store,
            snapshot,
        }
    }

    fn expectation(&self, action: &str, revision: u64) -> CommitAuthorityExpectation {
        CommitAuthorityExpectation::for_context(
            &self.registry,
            &self.context,
            "run-1",
            1,
            action,
            "a".repeat(64).as_str(),
            "proof-1",
            "policy/p1",
            revision,
            grant_binding(),
        )
    }

    fn check(
        &self,
        expectation: &CommitAuthorityExpectation,
        fence: u64,
    ) -> Result<af_audit_runtime::freshness::CommitFreshnessVerdict, ExecutionClosureError> {
        CommitAuthorityGuard::check(
            &self.registry,
            &self.store,
            expectation,
            fence,
            &self.snapshot,
        )
    }
}

#[test]
fn fresh_expectation_with_active_grant_passes_at_commit() {
    let harness = FreshnessHarness::new("fresh-ok");
    let expectation = harness.expectation("action-fresh", 0);
    let verdict = harness.check(&expectation, 2).unwrap();
    assert_eq!(verdict.stage, CommitFreshnessStage::CommitAuthorityVerified);
    assert_eq!(
        verdict.observed.authority_revision,
        harness.registry.authority_revision()
    );
    assert_eq!(verdict.observed.grant_state, AuthorityObjectState::Active);
}

#[test]
fn af01_authority_revision_stale_after_register() {
    let mut harness = FreshnessHarness::new("af01");
    let expectation = harness.expectation("action-af01", 0);
    let other = StoreInstanceIdentity::new("other-label", "other-disc");
    harness
        .registry
        .register(&other, StoreGeneration::initial())
        .unwrap();
    let error = harness.check(&expectation, 2).unwrap_err();
    assert_eq!(error.code(), "ECV-002");
    assert!(error.to_string().contains("AF-01"));
}

#[test]
fn af02_generation_change_rejects_commit() {
    let mut harness = FreshnessHarness::new("af02");
    let identity = AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&identity.label, "af02");
    let expectation = harness.expectation("action-af02", 0);
    harness
        .registry
        .register(&instance, StoreGeneration::initial().advance())
        .unwrap();
    let new_token = harness
        .registry
        .issue_ownership_token(&instance, StoreGeneration::initial().advance(), 2)
        .unwrap();
    let mut new_store = ActionTransitionStore::new();
    bind_store_ownership(&mut new_store, &new_token);
    let error = CommitAuthorityGuard::check(
        &harness.registry,
        &new_store,
        &expectation,
        2,
        &harness.snapshot,
    )
    .unwrap_err();
    assert_eq!(error.code(), "ECV-002");
    assert!(error.to_string().contains("AF-02"));
}

#[test]
fn af03_owner_fence_change_rejects_commit() {
    let harness = FreshnessHarness::new("af03");
    let expectation = harness.expectation("action-af03", 0);
    let error = harness.check(&expectation, 9).unwrap_err();
    assert_eq!(error.code(), "ECV-003");
    assert!(error.to_string().contains("AF-03"));
}

#[test]
fn af04_ledger_owner_changes_on_re_issuance() {
    let mut harness = FreshnessHarness::new("af04");
    let identity = AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&identity.label, "af04");
    let expectation = harness.expectation("action-af04", 0);
    let _new_token = harness
        .registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap();
    let error = harness.check(&expectation, 2).unwrap_err();
    assert_eq!(error.code(), "ECV-005");
    assert!(error.to_string().contains("AF-04"));
}

#[test]
fn af09_cas_revision_conflict_rejects_commit() {
    let harness = FreshnessHarness::new("af09");
    let expectation = harness.expectation("action-af09", 3);
    let error = harness.check(&expectation, 2).unwrap_err();
    assert_eq!(error.code(), "ECV-004");
    assert!(error.to_string().contains("AF-09"));
}

#[test]
fn af11_superseded_token_is_rejected() {
    let mut harness = FreshnessHarness::new("af11");
    let identity = AdmissionStoreIdentity::default_in_process();
    let instance = StoreInstanceIdentity::new(&identity.label, "af11");
    let expectation = harness.expectation("action-af11", 0);
    let new_token = harness
        .registry
        .issue_ownership_token(&instance, StoreGeneration::initial(), 2)
        .unwrap();
    let mut rebound = ActionTransitionStore::new();
    bind_store_ownership(&mut rebound, &new_token);
    let error = CommitAuthorityGuard::check(
        &harness.registry,
        &rebound,
        &expectation,
        2,
        &harness.snapshot,
    )
    .unwrap_err();
    assert_eq!(error.code(), "ECV-005");
}

#[test]
fn af12_duplicate_transaction_with_conflicting_context_is_distinct() {
    let harness = FreshnessHarness::new("af12");
    let one = harness.expectation("action-af12", 0);
    let other = CommitAuthorityExpectation::for_context(
        &harness.registry,
        &harness.context,
        "run-1",
        1,
        "action-af12",
        "b".repeat(64).as_str(),
        "proof-1",
        "policy/p1",
        0,
        grant_binding(),
    );
    assert_ne!(one.exact_intent_hex(), other.exact_intent_hex());
    assert_eq!(
        AuthorityFreshnessFault::Af12RedeliveryConflict.expected_ecv_diagnostic(),
        "ECV-006"
    );
}

#[test]
fn grant_revoked_before_commit_is_rejected() {
    let mut harness = FreshnessHarness::new("grant-revoked");
    let expectation = harness.expectation("action-grant", 0);
    let mut revoked = active_grant();
    revoked.state = AuthorityObjectState::Revoked;
    harness.snapshot = AuthoritySnapshot::new(1);
    harness.snapshot.register(revoked);
    let error = harness.check(&expectation, 2).unwrap_err();
    assert_eq!(error.code(), "ECV-008");
}

#[test]
fn grant_expired_before_commit_is_policy_narrowing() {
    let mut harness = FreshnessHarness::new("grant-expired");
    let expectation = harness.expectation("action-expired", 0);
    let mut expired = active_grant();
    expired.state = AuthorityObjectState::Expired;
    harness.snapshot = AuthoritySnapshot::new(1);
    harness.snapshot.register(expired);
    let error = harness.check(&expectation, 2).unwrap_err();
    assert_eq!(error.code(), "ECV-009");
}

#[test]
fn policy_scope_narrowing_is_rejected() {
    let mut harness = FreshnessHarness::new("scope-narrow");
    let expectation = harness.expectation("action-scope", 0);
    let mut narrowed = active_grant();
    narrowed.grant_scope = "scope-other".to_string();
    harness.snapshot = AuthoritySnapshot::new(1);
    harness.snapshot.register(narrowed);
    let error = harness.check(&expectation, 2).unwrap_err();
    assert_eq!(error.code(), "ECV-009");
    assert!(error.to_string().contains("AF-06"));
}

#[test]
fn missing_grant_object_fails_closed() {
    let harness = FreshnessHarness::new("grant-missing");
    let expectation = harness.expectation("action-missing", 0);
    let empty = AuthoritySnapshot::new(1);
    let error =
        CommitAuthorityGuard::check(&harness.registry, &harness.store, &expectation, 2, &empty)
            .unwrap_err();
    assert_eq!(error.code(), "ECV-007");
}

#[test]
fn snapshot_revision_mismatch_is_blocked_authority_source() {
    let harness = FreshnessHarness::new("snapshot-rev");
    let expectation = harness.expectation("action-snaprev", 0);
    let moved = AuthoritySnapshot::new(2);
    let error =
        CommitAuthorityGuard::check(&harness.registry, &harness.store, &expectation, 2, &moved)
            .unwrap_err();
    assert_eq!(error.code(), "ECV-010");
}

#[test]
fn all_twelve_freshness_faults_map_to_ecv_codes() {
    assert_eq!(
        AuthorityFreshnessFault::Af01Revision.expected_ecv_diagnostic(),
        "ECV-002"
    );
    let codes: std::collections::BTreeSet<&str> = [
        AuthorityFreshnessFault::Af01Revision,
        AuthorityFreshnessFault::Af02Generation,
        AuthorityFreshnessFault::Af03Takeover,
        AuthorityFreshnessFault::Af04LedgerOwner,
        AuthorityFreshnessFault::Af05GrantRevoked,
        AuthorityFreshnessFault::Af06PolicyNarrowed,
        AuthorityFreshnessFault::Af07IntentChanged,
        AuthorityFreshnessFault::Af08BindingChanged,
        AuthorityFreshnessFault::Af09CasAdvanced,
        AuthorityFreshnessFault::Af10EvidenceRevoked,
        AuthorityFreshnessFault::Af11TokenSuperseded,
        AuthorityFreshnessFault::Af12RedeliveryConflict,
    ]
    .iter()
    .map(|fault| fault.expected_ecv_diagnostic())
    .collect();
    assert!(codes.iter().all(|code| code.starts_with("ECV-")));
}

#[test]
fn three_commit_facts_are_distinct_stages() {
    let stages = [
        CommitFreshnessStage::PrepareAuthorityVerified,
        CommitFreshnessStage::CommitAuthorityVerified,
        CommitFreshnessStage::CommitStateCommittedInModel,
    ];
    let unique: std::collections::BTreeSet<&str> =
        stages.iter().map(|stage| stage.as_str()).collect();
    assert_eq!(unique.len(), 3);
}

#[test]
fn expectation_carries_mandatory_grant_binding() {
    let harness = FreshnessHarness::new("grant-field");
    let expectation = harness.expectation("action-binding", 0);
    assert_eq!(expectation.grant().object_identity(), "g1");
    assert_eq!(expectation.policy_grant_reference(), "policy/p1");
    assert_eq!(expectation.owner_fence(), 2);
    assert_eq!(expectation.instance_identity_hex().len(), 64);
}
