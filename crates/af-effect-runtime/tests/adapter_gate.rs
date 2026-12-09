//! SPEC P8 §10/§11/§12/§17.B: single adapter dispatch gate, StartPermit
//! necessary-not-sufficient, committed ProviderDispatchRecord before the
//! provider call, crash points, idempotency, credential broker boundary.

mod common;

use af_effect_runtime::*;
use af_reference_interpreter::EffectReceiptState;
use common::intent as make_intent;
use common::*;

fn granted(ctx: &mut SecurityCtx, spec: &IntentSpec) -> (ExactEffectIntent, EffectGrant) {
    let intent = intent(spec.clone());
    let grant = match ctx.allow_and_authorize(&intent) {
        GrantEvaluation::Granted(grant) => grant,
        other => panic!("expected grant: {other:?}"),
    };
    (intent, grant)
}

fn valid_lease(
    broker: &mut FakeCredentialBroker,
    intent: &ExactEffectIntent,
    now: LogicalInstant,
) -> CredentialLease {
    broker.issue(intent, "adapter/resource/customer-db", 100, now, 0)
}

#[test]
fn full_gate_dispatches_once_and_records_before_call() {
    let spec = IntentSpec::default();
    let mut ctx = {
        let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_READ], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    let (intent, grant) = granted(&mut ctx, &spec);
    let mut broker = FakeCredentialBroker::new();
    let lease = valid_lease(&mut broker, &intent, ctx.now);
    let mut log = DispatchLog::default();
    let mut provider = FakeProvider::new();

    // No dispatch yet → zero calls, zero records.
    assert_eq!(provider.total_calls(), 0);
    assert_eq!(log.committed().len(), 0);

    let outcome = dispatch(DispatchInputs {
        intent: &intent,
        grant: &mut grant.fresh_copy(),
        fence: &TestFence { valid: true },
        handle: &ctx.resource,
        adapter_contract: &format!("adapter/{RES_DB}"),
        broker: Some(&broker),
        lease: Some(&lease),
        audience: Some("adapter/resource/customer-db"),
        log: &mut log,
        provider: &mut provider,
        now: ctx.now,
        crash: None,
    });
    match outcome {
        DispatchOutcome::Executed { record, call } => {
            assert_eq!(call.reality, ObservedReality::Applied);
            // The record exists before any receipt; provider called once.
            assert_eq!(log.committed().len(), 1);
            assert_eq!(record.intent_digest, intent.digest_hex());
        }
        other => panic!("expected executed: {other:?}"),
    }
    assert_eq!(provider.call_count(&intent.idempotency_key), 1);
}

#[test]
fn start_permit_alone_is_not_effect_authorization() {
    // Valid fence, but the grant digest is rebound to a different intent.
    let spec = IntentSpec::default();
    let mut ctx = {
        let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_READ], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    let (_intent, mut grant) = granted(&mut ctx, &spec);
    let other_intent = make_intent(IntentSpec {
        arguments: vec![(
            "id".to_owned(),
            af_semantic::PrimitiveConstant::String("other".to_owned()),
        )],
        ..IntentSpec::default()
    });
    let mut log = DispatchLog::default();
    let mut provider = FakeProvider::new();
    let outcome = dispatch(DispatchInputs {
        intent: &other_intent,
        grant: &mut grant,
        fence: &TestFence { valid: true },
        handle: &ctx.resource,
        adapter_contract: &format!("adapter/{RES_DB}"),
        broker: None,
        lease: None,
        audience: None,
        log: &mut log,
        provider: &mut provider,
        now: ctx.now,
        crash: None,
    });
    assert!(
        matches!(
            outcome,
            DispatchOutcome::Refused(DispatchRefusal::GrantReusedOrRebound(_))
        ),
        "{outcome:?}"
    );
    assert_eq!(provider.total_calls(), 0);
    assert_eq!(log.committed().len(), 0);
}

#[test]
fn invalid_fence_blocks_before_record() {
    let spec = IntentSpec::default();
    let mut ctx = {
        let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_READ], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    let (intent, mut grant) = granted(&mut ctx, &spec);
    let mut log = DispatchLog::default();
    let mut provider = FakeProvider::new();
    let outcome = dispatch(DispatchInputs {
        intent: &intent,
        grant: &mut grant,
        fence: &TestFence { valid: false },
        handle: &ctx.resource,
        adapter_contract: &format!("adapter/{RES_DB}"),
        broker: None,
        lease: None,
        audience: None,
        log: &mut log,
        provider: &mut provider,
        now: ctx.now,
        crash: None,
    });
    assert!(matches!(
        outcome,
        DispatchOutcome::Refused(DispatchRefusal::Fence(_))
    ));
    assert_eq!(provider.total_calls(), 0);
}

#[test]
fn single_use_grant_cannot_be_consumed_twice() {
    let spec = IntentSpec::default();
    let mut ctx = {
        let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_READ], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    let (intent, mut grant) = granted(&mut ctx, &spec);
    let mut log = DispatchLog::default();
    let mut provider = FakeProvider::new();
    grant.consume().unwrap();
    let outcome = dispatch(DispatchInputs {
        intent: &intent,
        grant: &mut grant,
        fence: &TestFence { valid: true },
        handle: &ctx.resource,
        adapter_contract: &format!("adapter/{RES_DB}"),
        broker: None,
        lease: None,
        audience: None,
        log: &mut log,
        provider: &mut provider,
        now: ctx.now,
        crash: None,
    });
    assert!(matches!(
        outcome,
        DispatchOutcome::Refused(DispatchRefusal::GrantReusedOrRebound(_))
    ));
    assert_eq!(provider.total_calls(), 0);
}

#[test]
fn dispatch_record_staged_but_uncommitted_cannot_call() {
    // The crash point after stage/before commit leaves a staged record and
    // zero committed records; a second traversal starts from a clean gate
    // state (the staged record is not evidence).
    let spec = IntentSpec::default();
    let mut ctx = {
        let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_READ], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    let (intent, grant) = granted(&mut ctx, &spec);
    let mut log = DispatchLog::default();
    let mut provider = FakeProvider::new();
    let outcome = dispatch(DispatchInputs {
        intent: &intent,
        grant: &mut grant.fresh_copy(),
        fence: &TestFence { valid: true },
        handle: &ctx.resource,
        adapter_contract: &format!("adapter/{RES_DB}"),
        broker: None,
        lease: None,
        audience: None,
        log: &mut log,
        provider: &mut provider,
        now: ctx.now,
        crash: Some(DispatchCrash::AfterDispatchBeforeProvider),
    });
    assert!(matches!(outcome, DispatchOutcome::CrashAfterRecord));
    assert_eq!(provider.total_calls(), 0);
    assert!(log.staged_is_some(), "record staged but not committed");
    assert_eq!(log.committed().len(), 0);
}

#[test]
fn response_lost_is_unknown_not_not_applied() {
    let spec = IntentSpec::default();
    let mut ctx = {
        let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_READ], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    let (intent, grant) = granted(&mut ctx, &spec);
    let mut log = DispatchLog::default();
    let mut provider = FakeProvider::new();
    provider.lose_response(&intent.idempotency_key);
    let outcome = dispatch(DispatchInputs {
        intent: &intent,
        grant: &mut grant.fresh_copy(),
        fence: &TestFence { valid: true },
        handle: &ctx.resource,
        adapter_contract: &format!("adapter/{RES_DB}"),
        broker: None,
        lease: None,
        audience: None,
        log: &mut log,
        provider: &mut provider,
        now: ctx.now,
        crash: None,
    });
    assert!(matches!(outcome, DispatchOutcome::ResponseLost { .. }));
    // The provider DID execute once — a retry must not assume NOT_APPLIED.
    assert_eq!(provider.call_count(&intent.idempotency_key), 1);
    assert_eq!(log.committed().len(), 1);
}

#[test]
fn duplicate_dispatch_under_stable_key_executes_once() {
    let spec = IntentSpec::default();
    let mut ctx = {
        let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_READ], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    let (intent, grant) = granted(&mut ctx, &spec);
    let mut provider = FakeProvider::new();
    let key = intent.idempotency_key.clone();
    // Two independent records (retry after lost ACK) but one execution.
    for _ in 0..2 {
        let mut log = DispatchLog::default();
        dispatch(DispatchInputs {
            intent: &intent,
            grant: &mut grant.fresh_copy(),
            fence: &TestFence { valid: true },
            handle: &ctx.resource,
            adapter_contract: &format!("adapter/{RES_DB}"),
            broker: None,
            lease: None,
            audience: None,
            log: &mut log,
            provider: &mut provider,
            now: ctx.now,
            crash: None,
        });
    }
    assert_eq!(provider.call_count(&key), 1, "stable key dedups");
    assert_eq!(provider.total_calls(), 1);
}

#[test]
fn credential_lease_bound_to_exact_intent_audience_and_ttl() {
    let spec = IntentSpec::default();
    let mut ctx = {
        let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_READ], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    let (intent, grant) = granted(&mut ctx, &spec);
    let mut broker = FakeCredentialBroker::new();
    let lease = valid_lease(&mut broker, &intent, ctx.now);

    // Wrong audience.
    let outcome = dispatch(DispatchInputs {
        intent: &intent,
        grant: &mut grant.fresh_copy(),
        fence: &TestFence { valid: true },
        handle: &ctx.resource,
        adapter_contract: &format!("adapter/{RES_DB}"),
        broker: Some(&broker),
        lease: Some(&lease),
        audience: Some("adapter/wrong"),
        log: &mut DispatchLog::default(),
        provider: &mut FakeProvider::new(),
        now: ctx.now,
        crash: None,
    });
    assert!(matches!(
        outcome,
        DispatchOutcome::Refused(DispatchRefusal::Credential(_))
    ));

    // Expired lease.
    assert!(matches!(
        broker.verify(
            &lease,
            &intent,
            "adapter/resource/customer-db",
            LogicalInstant(10_000)
        ),
        Err(CredentialDenial::LeaseExpired)
    ));

    // Rebound intent (changed argument) fails verification — checked
    // before revocation so the precise facet is observable.
    let rebound = make_intent(IntentSpec {
        arguments: vec![(
            "id".to_owned(),
            af_semantic::PrimitiveConstant::String("c9".to_owned()),
        )],
        ..IntentSpec::default()
    });
    assert!(matches!(
        broker.verify(&lease, &rebound, "adapter/resource/customer-db", ctx.now),
        Err(CredentialDenial::IntentRebound { .. })
    ));

    // Revoked lease.
    broker.revoke(&lease.id);
    assert!(matches!(
        broker.verify(&lease, &intent, "adapter/resource/customer-db", ctx.now),
        Err(CredentialDenial::LeaseRevoked)
    ));

    // Opaque token never reveals material and is not a workflow value.
    assert_eq!(lease.token.as_redacted(), "<opaque>");
}

#[test]
fn credential_rotation_keeps_binding_without_baseline_change() {
    let spec = IntentSpec::default();
    let mut ctx = {
        let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_READ], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    let (intent, _grant) = granted(&mut ctx, &spec);
    let mut broker = FakeCredentialBroker::new();
    let lease = valid_lease(&mut broker, &intent, ctx.now);
    broker.revoke(&lease.id.clone());
    let rotated = broker.rotate(&lease.id, ctx.now);
    assert_eq!(rotated.rotation, 1);
    broker
        .verify(&rotated, &intent, "adapter/resource/customer-db", ctx.now)
        .expect("rotated lease valid");
    // Old lease stays revoked (no fallback).
    assert!(matches!(
        broker.verify(&lease, &intent, "adapter/resource/customer-db", ctx.now),
        Err(CredentialDenial::LeaseRevoked)
    ));
}

#[test]
fn receipt_state_four_values_distinct() {
    assert_ne!(
        EffectReceiptState::StillUnknown,
        EffectReceiptState::NotApplied
    );
    assert_eq!(
        ObservedReality::from_receipt(EffectReceiptState::StillUnknown),
        ObservedReality::StillUnknown
    );
    assert_eq!(
        ObservedReality::from_receipt(EffectReceiptState::Applied),
        ObservedReality::Applied
    );
}
