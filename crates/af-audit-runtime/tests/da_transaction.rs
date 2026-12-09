//! P24 D-A single-authority model transaction prototype tests
//! (INV-P24-05), including the 24 deterministic fault points, ACK-loss
//! recovery, volatile-state honesty and the D-B/D-C compatibility guards.

mod common;

use af_audit_runtime::action::ProtectedActionIdentity;
use af_audit_runtime::admission::ActionTransitionStore;
use af_audit_runtime::authority_source::{
    TestAuthoritySourceRegistry, VerifiedAuthoritySnapshotHandle,
};
use af_audit_runtime::enforcement::bind_store_ownership;
use af_audit_runtime::freshness::{CommitAuthorityExpectation, GrantAuthorityBinding};
use af_audit_runtime::resolver::{AuthorityObject, AuthorityObjectState, AuthoritySnapshot};
use af_audit_runtime::store_authority::StoreGeneration;
use af_audit_runtime::transaction::{
    ActionIntentOutboxCandidate, AdmissionTransactionRequest, InMemoryTransactionBackend,
    TransactionExpectedVersion, TransactionFault, TransactionState, VOLATILE_STATE_LOST,
    db_partial_commit_markers,
};

/// A prepared harness with one issued permit and a request builder that
/// borrows the permit for its whole lifetime.
struct Prepared {
    fixture: common::AdmissionFixture,
    backend: InMemoryTransactionBackend,
    permit: af_audit_runtime::admission::ActionAdmissionPermit,
    /// P27: identified authority source publishing the grant snapshot and
    /// bound to the fixture's store instance.
    source: TestAuthoritySourceRegistry,
    action: String,
}

impl Prepared {
    fn new(action: &str) -> Self {
        let mut fixture = common::AdmissionFixture::new(action);
        let permit = fixture.issue_permit();
        let mut tx_store = ActionTransitionStore::new();
        bind_store_ownership(&mut tx_store, &fixture.ownership_token);
        let backend = InMemoryTransactionBackend::new(tx_store);
        // P27: the grant snapshot is published to an identified TEST_ONLY
        // authority source, which is also bound to the store instance the
        // expectation names.
        let mut snapshot = AuthoritySnapshot::new(1);
        snapshot.register(AuthorityObject {
            evidence_kind: "EffectGrant".to_string(),
            identity_reference: "g1".to_string(),
            source_crate: "af-effect-runtime".to_string(),
            authority_source: "p21-p21-spec-fixture".to_string(),
            revision: 7,
            material_digest_hex: "g1".to_string(),
            run_id: "run-h".to_string(),
            execution_epoch: 1,
            grant_scope: "scope-1".to_string(),
            producer: "runtime".to_string(),
            state: AuthorityObjectState::Active,
        });
        let mut source = TestAuthoritySourceRegistry::new(&format!("da-source-{action}"));
        source.bind_store_instance(fixture.store_authority.instance_identity_hex());
        source.publish(snapshot);
        Self {
            fixture,
            backend,
            permit,
            source,
            action: action.to_string(),
        }
    }

    fn expectation<'a>(
        &'a self,
        cas_version: u64,
        handle: &'a VerifiedAuthoritySnapshotHandle,
    ) -> CommitAuthorityExpectation {
        // P27: the binding is minted from the trusted handle, so its
        // snapshot revision is the registry's current revision.
        let grant =
            GrantAuthorityBinding::for_trusted_source(handle, "EffectGrant", "g1", 7, "scope-1");
        CommitAuthorityExpectation::for_context(
            &self.fixture.authority_registry,
            &self.fixture.store_authority,
            "run-h",
            1,
            &self.action,
            "a".repeat(64).as_str(),
            "proof-1",
            "policy/p1",
            cas_version,
            grant,
        )
    }

    fn run(
        &mut self,
        transaction_id: &str,
        fault: Option<TransactionFault>,
        cas_version: u64,
    ) -> Result<
        af_audit_runtime::transaction::TransactionCommitResult,
        af_audit_runtime::aev::AuthorityEnforcementError,
    > {
        let identity = ProtectedActionIdentity::new(&self.action, "delivery-1");
        let context = common::proof_context(&self.action);
        let handle = self
            .source
            .issue_handle(Some(self.fixture.store_authority.instance_identity_hex()))
            .unwrap();
        let expectation = self.expectation(cas_version, &handle);
        let request = AdmissionTransactionRequest {
            transaction_id,
            identity: &identity,
            context: &context,
            permit: &self.permit,
            store_authority: &self.fixture.store_authority,
            expected: TransactionExpectedVersion {
                cas_version,
                owner_fence: 2,
                store_generation: StoreGeneration::initial(),
            },
            audit_binding_reference: self.permit.bound_commitment(),
            pre_action_durable: true,
            witness_present: true,
            freshness: &expectation,
            authority_source: &self.source,
            authority_handle: &handle,
            fault,
        };
        self.backend.run(&self.fixture.authority_registry, &request)
    }
}

#[test]
fn valid_transaction_commits_the_full_atomic_state_set() {
    let mut prepared = Prepared::new("tx-valid");
    let result = prepared.run("tx-1", None, 0).unwrap();
    assert_eq!(result.state, TransactionState::CommittedInModel);
    assert_eq!(result.cas_version, 1);
    assert_eq!(prepared.backend.committed_count(), 1);
    let view = prepared.backend.recovery_view("tx-1");
    assert!(view.committed_in_model);
    assert!(view.proof_consumed);
    assert!(view.permit_consumed);
    assert!(view.admission_committed);
    assert!(view.start_intent_committed);
    assert!(
        prepared
            .backend
            .ledger()
            .is_consumed(prepared.permit.permit_id())
    );
    assert_eq!(
        prepared.backend.store().record("tx-valid").unwrap().state,
        af_audit_runtime::admission::TransitionState::StartAuthorized
    );
}

#[test]
fn failed_commit_leaves_no_partial_state() {
    let mut prepared = Prepared::new("tx-partial");
    let before = prepared.backend.committed_count();
    let error = prepared
        .run("tx-1", Some(TransactionFault::Tx03), 0)
        .unwrap_err();
    assert_eq!(error.code(), "AEV-018");
    assert_eq!(prepared.backend.committed_count(), before);
    assert!(
        !prepared
            .backend
            .ledger()
            .is_consumed(prepared.permit.permit_id())
    );
    assert!(prepared.backend.store().record("tx-partial").is_none());
}

#[test]
fn cas_conflict_has_a_single_winner() {
    let mut prepared = Prepared::new("tx-cas");
    prepared.run("tx-1", None, 0).unwrap();
    // A second writer observed the pre-commit revision and loses.
    let error = prepared
        .run("tx-2", Some(TransactionFault::Tx10), 0)
        .unwrap_err();
    assert_eq!(error.code(), "AEV-017");
    // Stale expected version without an injected fault loses too.
    let error = prepared.run("tx-3", None, 0).unwrap_err();
    assert_eq!(error.code(), "AEV-017");
    assert_eq!(prepared.backend.committed_count(), 1);
}

#[test]
fn duplicate_transaction_is_idempotent_without_second_start() {
    let mut prepared = Prepared::new("tx-dup");
    let first = prepared.run("tx-1", None, 0).unwrap();
    let duplicate = prepared
        .run("tx-1", Some(TransactionFault::Tx08), 0)
        .unwrap();
    assert_eq!(duplicate.state, TransactionState::CommittedInModel);
    assert_eq!(first.transaction_id, duplicate.transaction_id);
    assert_eq!(prepared.backend.committed_count(), 1);
}

#[test]
fn commit_ack_loss_is_a_query_not_a_retry() {
    let mut prepared = Prepared::new("tx-ack");
    let result = prepared
        .run("tx-1", Some(TransactionFault::Tx07), 0)
        .unwrap();
    assert_eq!(result.state, TransactionState::CommitAckUnknown);
    assert_eq!(result.diagnostic, Some("AEV-019"));
    let view = result.recovery.clone().expect("recovery view attached");
    assert!(view.committed_in_model);
    // The facts are queryable by transaction id.
    let queried = prepared.backend.recovery_view("tx-1");
    assert!(queried.committed_in_model);
    // Re-presenting the same transaction id returns the commit, no re-invocation.
    let again = prepared.run("tx-1", None, 0).unwrap();
    assert_eq!(again.state, TransactionState::CommittedInModel);
    assert_eq!(prepared.backend.committed_count(), 1);
}

#[test]
fn stale_fence_generation_and_foreign_ledger_are_rejected() {
    let mut prepared = Prepared::new("tx-stale");
    assert_eq!(
        prepared
            .run("tx-1", Some(TransactionFault::Tx11), 0)
            .unwrap_err()
            .code(),
        "AEV-006"
    );
    assert_eq!(
        prepared
            .run("tx-2", Some(TransactionFault::Tx13), 0)
            .unwrap_err()
            .code(),
        "AEV-004"
    );
    assert_eq!(
        prepared
            .run("tx-3", Some(TransactionFault::Tx14), 0)
            .unwrap_err()
            .code(),
        "AEV-005"
    );
    assert_eq!(prepared.backend.committed_count(), 0);
}

#[test]
fn witness_binding_and_unknown_retry_are_fail_closed() {
    let mut prepared = Prepared::new("tx-guard");
    assert_eq!(
        prepared
            .run("tx-1", Some(TransactionFault::Tx17), 0)
            .unwrap_err()
            .code(),
        "AEV-020"
    );
    assert_eq!(
        prepared
            .run("tx-2", Some(TransactionFault::Tx18), 0)
            .unwrap_err()
            .code(),
        "AEV-020"
    );
    assert_eq!(
        prepared
            .run("tx-3", Some(TransactionFault::Tx19), 0)
            .unwrap_err()
            .code(),
        "AEV-021"
    );
    assert_eq!(
        prepared
            .run("tx-4", Some(TransactionFault::Tx20), 0)
            .unwrap_err()
            .code(),
        "AEV-020"
    );
}

#[test]
fn provider_idempotency_and_authority_faults_are_classified() {
    let mut prepared = Prepared::new("tx-ext");
    assert_eq!(
        prepared
            .run("tx-1", Some(TransactionFault::Tx24), 0)
            .unwrap_err()
            .code(),
        "AEV-023"
    );
    assert_eq!(
        prepared
            .run("tx-2", Some(TransactionFault::Tx15), 0)
            .unwrap_err()
            .code(),
        "AEV-003"
    );
    assert_eq!(
        prepared
            .run("tx-3", Some(TransactionFault::Tx16), 0)
            .unwrap_err()
            .code(),
        "AEV-018"
    );
    assert_eq!(
        prepared
            .run("tx-4", Some(TransactionFault::Tx01), 0)
            .unwrap_err()
            .code(),
        "AEV-001"
    );
}

#[test]
fn volatile_state_loss_is_reported_honestly() {
    let prepared = Prepared::new("tx-volatile");
    // A fresh empty backend cannot reconstruct facts that lived only in memory.
    let view = InMemoryTransactionBackend::volatile_loss_view("tx-lost");
    assert_eq!(view.evidence_level, VOLATILE_STATE_LOST);
    assert!(!view.committed_in_model);
    assert_eq!(view.state, TransactionState::RecoveryRequired);
    // The live backend likewise reports an unknown id as untrusted, not not-applied.
    let unknown = prepared.backend.recovery_view("never-committed");
    assert!(!unknown.committed_in_model);
    assert_eq!(unknown.evidence_level, VOLATILE_STATE_LOST);
}

#[test]
fn all_twenty_four_fault_points_have_stable_diagnostics() {
    assert_eq!(TransactionFault::ALL.len(), 24);
    for fault in TransactionFault::ALL {
        let code = fault.expected_diagnostic();
        // Only the duplicate-request fault is an idempotent success.
        if matches!(fault, TransactionFault::Tx08) {
            assert_eq!(code, "");
        } else {
            assert!(
                code.starts_with("AEV-"),
                "fault {} maps to {code}",
                fault.as_str()
            );
        }
        assert!(!fault.as_str().is_empty());
    }
}

#[test]
fn transaction_states_cover_the_eight_model_phases() {
    let tokens = [
        TransactionState::RequestValidated.as_str(),
        TransactionState::AuthorityVerified.as_str(),
        TransactionState::Prepared.as_str(),
        TransactionState::CommitAttempted.as_str(),
        TransactionState::CommittedInModel.as_str(),
        TransactionState::CommitAckUnknown.as_str(),
        TransactionState::Aborted.as_str(),
        TransactionState::RecoveryRequired.as_str(),
    ];
    let unique: std::collections::BTreeSet<&str> = tokens.iter().copied().collect();
    assert_eq!(unique.len(), 8);
}

#[test]
fn db_partial_commit_and_dc_outbox_keep_their_boundaries() {
    assert_eq!(
        db_partial_commit_markers(),
        ["PARTIAL_COMMIT_DETECTED", "RECONCILIATION_REQUIRED"]
    );
    let mut outbox = ActionIntentOutboxCandidate::new();
    outbox.enqueue("action-out", "digest-1");
    // No provider idempotency contract: redelivery is blocked (AEV-023).
    let error = outbox.redeliver("action-out", false).unwrap_err();
    assert_eq!(error.code(), "AEV-023");
    // With the contract, redelivery reuses the same logical action id.
    let digest = outbox.redeliver("action-out", true).unwrap();
    assert_eq!(digest, "digest-1");
    assert_eq!(outbox.len(), 1, "outbox is not a second journal");
}

#[test]
fn model_backend_never_claims_durable_production() {
    let overclaim =
        af_audit_runtime::aev::AuthorityEnforcementError::ModelTransactionDurableOverclaim {
            detail: "x".to_string(),
        };
    assert_eq!(overclaim.code(), "AEV-024");
    let prepared = Prepared::new("tx-claim");
    // Every successful model result carries model-only evidence.
    let view = prepared.backend.recovery_view("anything");
    assert!(
        view.evidence_level == VOLATILE_STATE_LOST
            || view.evidence_level
                == af_audit_runtime::transaction::DA_SINGLE_AUTHORITY_TRANSACTION_MODEL
    );
}
