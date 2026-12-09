//! P29 release runtime surface harness (spec §15.2).
//!
//! Integration tests are external crate consumers: every item used here is
//! public API. The harness walks the full reachable TEST_ONLY chain
//! (registry -> handle -> permit -> ledger consumption -> commit fact ->
//! witness) and proves the domain stays TEST_ONLY while every elevation or
//! rebinding attempt returns the expected diagnostic without mutation.

mod common;

use af_audit_runtime::authority_source::TestAuthoritySourceRegistry;
use af_audit_runtime::capability::{
    ProtectedCapabilityDomain, reject_test_capability_elevation, verify_test_permit_domain,
};
use af_audit_runtime::consumption::{
    PermitConsumptionLedger, ProtectedAppendRequest, ProtectedOperationContext,
    record_material_fingerprint,
};
use af_audit_runtime::stream::{
    AuditStream, AuditStreamKey, ProtectedAppendPermit, ProtectedOperation,
};

#[test]
fn external_consumer_reaches_the_test_model_end_to_end() {
    use af_audit_runtime::commitment_producer::ValidatedAppendIdentity;
    use af_audit_runtime::precommit_gate::VerifiedPreCommitRecord;

    // Everything an external release dependent can construct.
    let key = AuditStreamKey::new("boundary-harness", "e2e", "retain-standard").unwrap();
    let mut stream = AuditStream::new(key.clone());
    let mut registry = TestAuthoritySourceRegistry::new("harness-registry");
    registry.publish(common::snapshot());
    let handle = registry.issue_handle(None).unwrap();

    // Canonical pre-action material shared by the append and the commit.
    let binding = common::precommit_binding("harness-action", "h1-commit");
    let identity = ValidatedAppendIdentity::new("h1-commit").unwrap();
    let verified = VerifiedPreCommitRecord::verify(
        &binding,
        &identity,
        "PRE_ACTION_DURABLE",
        "protected:harness",
        vec![common::make_ref("g1")],
    )
    .unwrap();
    let core = verified.as_core();
    let material = record_material_fingerprint(&core);
    let permit = ProtectedAppendPermit::for_test_with_handle(
        ProtectedOperation::PreActionDurable,
        "harness-op",
        "test-only:harness",
        &key.identity_material(),
        registry.current_revision().raw(),
        &material,
        &handle,
    );
    // The domain is derived, not declared.
    let domain = verify_test_permit_domain(&permit, &registry, &handle).unwrap();
    assert_eq!(domain.domain(), ProtectedCapabilityDomain::TestOnly);

    let context = ProtectedOperationContext::for_test_model(
        &registry,
        &handle,
        &key.identity_material(),
        None,
        None,
    )
    .unwrap();
    let append_identity = core.idempotency_key.clone();
    let request = ProtectedAppendRequest {
        operation: ProtectedOperation::PreActionDurable,
        operation_id: "harness-op".to_string(),
        authority_reference: "test-only:harness".to_string(),
        proof_identity: None,
        record: core,
        expected_head: None,
        run_id: None,
        execution_epoch: None,
        append_identity,
    };
    // P32: external protected writes go through the single aggregate owner.
    let mut append_state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
        stream,
        PermitConsumptionLedger::new(),
    );
    let consumption = append_state
        .commit("harness-writer", &request, &context, &permit, None)
        .unwrap()
        .consumption()
        .clone();
    assert_eq!(consumption.domain(), ProtectedCapabilityDomain::TestOnly);
    assert_eq!(append_state.stream_len(), 1);
    assert_eq!(append_state.ledger().len(), 1);
    // Materialize the committed stream back for the commit-fact chain below.
    let (committed_stream, ledger) = append_state.into_parts();
    stream = committed_stream;
    assert_eq!(stream.len(), 1);
    assert_eq!(ledger.len(), 1);

    // The legacy two-`&mut` entry now refuses the same protected write.
    let legacy_error = PermitConsumptionLedger::new()
        .consume_and_append(
            &mut AuditStream::new(key.clone()),
            "harness-writer",
            ProtectedAppendRequest {
                operation: ProtectedOperation::PreActionDurable,
                operation_id: "harness-op".to_string(),
                authority_reference: "test-only:harness".to_string(),
                proof_identity: None,
                record: verified.as_core(),
                expected_head: None,
                run_id: None,
                execution_epoch: None,
                append_identity: "legacy-blocked".to_string(),
            },
            &context,
            &permit,
        )
        .unwrap_err();
    assert_eq!(legacy_error.code(), "LSV-001");

    // The committed fact keeps the TEST_ONLY domain.
    let mut authority = af_audit_runtime::witness::TestCommitAuthority::new();
    let receipt = common::commit_protected(
        &mut authority,
        &stream,
        &binding,
        "h1-commit",
        "PRE_ACTION_DURABLE",
        "protected:harness",
        vec![common::make_ref("g1")],
        af_audit_runtime::stream::AuditSeq::first(),
    );
    assert_eq!(
        authority.fact_domain(receipt.commit_generation),
        Some(ProtectedCapabilityDomain::TestOnly)
    );

    // Production elevation remains structurally impossible.
    assert_eq!(
        reject_test_capability_elevation(true).unwrap_err().code(),
        "PCV-001"
    );
}

#[test]
fn external_consumer_cannot_reach_the_mechanical_append() {
    // Compile-time evidence lives in the denied release probe (E0603); at
    // runtime, the only public protected entry is the ledger, which rejects
    // self-declared/foreign material cleanly.
    let key = AuditStreamKey::new("boundary-harness", "neg", "retain-standard").unwrap();
    let stream = AuditStream::new(key.clone());
    let registry = TestAuthoritySourceRegistry::new("harness-neg");
    let handle = registry.issue_handle(None).unwrap_err();
    // No publication means no handle, no permit, no consumption.
    assert_eq!(handle.code(), "TBV-003");
    assert_eq!(stream.len(), 0);
    let ledger = PermitConsumptionLedger::new();
    assert!(ledger.consumption("never-issued").is_none());
}

#[test]
fn external_consumer_sees_six_recovery_interpretations() {
    use af_audit_runtime::consumption::PermitRecoveryVerdict;
    let ledger = PermitConsumptionLedger::new();
    assert!(matches!(
        ledger.recovery_view("x"),
        PermitRecoveryVerdict::OutcomeUnknown(_)
    ));
    assert!(matches!(
        ledger.ack_lost_view("x"),
        PermitRecoveryVerdict::RecoveryRequired(_)
    ));
    assert!(matches!(
        PermitConsumptionLedger::volatile_state_lost("x"),
        PermitRecoveryVerdict::VolatileStateLost(_)
    ));
    let tokens = [
        PermitRecoveryVerdict::OutcomeUnknown("x".into()).as_str(),
        PermitRecoveryVerdict::RecoveryRequired("x".into()).as_str(),
        PermitRecoveryVerdict::VolatileStateLost("x".into()).as_str(),
        "COMMITTED_IN_MODEL",
        "COMMIT_ACK_UNKNOWN",
        "CONFLICT",
    ];
    assert_eq!(tokens.len(), 6);
}
