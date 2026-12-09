//! SPEC P8 §16 cross-module chains:
//! A. Authorized effect success (16 steps).
//! B. Insufficient authority: valid permit, zero provider calls.
//! C. Untrusted influence → protected effect: obligation + no authority
//!    amplification through endorsement.
//! D. Crash gap / UNKNOWN / reconciliation / recovery blocked.

mod common;

use af_effect_runtime::*;
use af_reference_interpreter::EffectReceiptState;
use common::intent as make_intent;
use common::*;

fn full_ctx(spec: &IntentSpec) -> SecurityCtx {
    let declared = declared_closed(vec![
        entry(OP_READ, 1, "customer", 5),
        entry(OP_WRITE, 1, "customer", 5),
    ]);
    let resource = handle(spec, &[OP_READ, OP_WRITE], &["customer"]);
    SecurityCtx::new(spec, declared, resource)
}

/// Chain A — authorized effect success through every facet.
#[test]
fn chain_a_authorized_effect_success() {
    let spec = IntentSpec::default();
    let mut ctx = full_ctx(&spec);
    let intent = intent(spec.clone());

    // 6–8. Exact intent → every facet → grant.
    let grant = match ctx.allow_and_authorize(&intent) {
        GrantEvaluation::Granted(grant) => grant,
        other => panic!("expected grant: {other:?}"),
    };
    // Reservation is held.
    assert!(matches!(
        ctx.budget
            .remaining(&meter(), af_usage::UsagePhase::Forward),
        Some(99)
    ));

    // 9–11. Credential lease + dispatch gate.
    let mut broker = FakeCredentialBroker::new();
    let lease = broker.issue(&intent, "adapter/resource/customer-db", 100, ctx.now, 0);
    let mut log = DispatchLog::default();
    let mut provider = FakeProvider::new();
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

    // 11. FakeProvider executes exactly once.
    let (record, reality) = match outcome {
        DispatchOutcome::Executed { record, call } => (record, call.reality),
        other => panic!("expected executed: {other:?}"),
    };
    assert_eq!(provider.call_count(&intent.idempotency_key), 1);
    assert!(log.committed().len() == 1 && record.idempotency_key == intent.idempotency_key);

    // 12. APPLIED receipt (separate from the task outcome).
    let mut ledger = ReceiptLedger::default();
    let receipt = EffectReceipt {
        receipt_id: "receipt-1".into(),
        intent_digest: intent.digest_hex(),
        dispatch_id: record.id.0.clone(),
        state: EffectReceiptState::Applied,
        generation: intent.attempt_generation,
        adapter_contract: intent.adapter_contract(),
        idempotency_key: intent.idempotency_key.clone(),
        observed_state: "applied".into(),
        evidence_refs: vec!["ev-1".into()],
        logical_time: 11,
    };
    ledger
        .record(receipt.clone(), intent.attempt_generation, true)
        .unwrap();
    assert_eq!(
        ledger.state_of(&intent.digest_hex()),
        Some(EffectReceiptState::Applied)
    );

    // 13. Settle budget against the receipt.
    ctx.budget
        .settle(&intent.digest_hex(), reality, 1, "usage-1".into())
        .unwrap();
    assert_eq!(ctx.budget.usage_evidence().len(), 1);

    // 14. Post-hoc inclusion Actual ⊆ Granted ⊆ Declared.
    let grants = vec![grant.clone()];
    let intents = vec![intent.clone()];
    let mut occurrences = OccurrenceLedger::default();
    occurrences.record(&DeclaredEnvelope::atom_of(&intent));
    let snapshot = EnforcementSnapshot {
        declared: &ctx.declared,
        occurrences: &occurrences,
        grants: &grants,
        intents: &intents,
        receipts: ledger.receipts(),
        reconciled_not_applied: &std::collections::BTreeSet::new(),
        port_inputs: &std::collections::BTreeMap::new(),
    };
    check_inclusion(&snapshot).expect("Actual ⊆ Granted ⊆ Declared");
}

/// Chain B — valid permit but no authority: the provider is never called.
#[test]
fn chain_b_insufficient_authority_zero_provider_calls() {
    let spec = IntentSpec {
        operation: OP_WRITE.to_owned(),
        idempotency_key: "key/write".to_owned(),
        ..IntentSpec::default()
    };
    let mut ctx = {
        // Declared envelope allows the write; fence/handle valid.
        let declared = declared_closed(vec![entry(OP_WRITE, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_WRITE], &["customer"]);
        SecurityCtx::new(&spec, declared, resource)
    };
    // But the delegated run authority lacks write (scope narrowed).
    ctx.scope_ceiling = {
        let mut ceiling = AuthorityCeiling::default();
        ceiling.allow_operation(&op(OP_READ));
        ceiling.allow_resource(RES_DB, "table", "customer");
        ceiling
    };
    let intent = intent(spec.clone());
    ctx.evaluator.allow(&intent.digest_hex());

    let evaluation = ctx.authorize_intent(&intent);
    assert!(
        matches!(
            evaluation,
            GrantEvaluation::Denied(GrantDenial::Authority(_))
        ),
        "delegation authority facet refuses: {evaluation:?}"
    );

    // Attempting dispatch with no grant at all cannot reach the provider.
    let mut log = DispatchLog::default();
    let mut provider = FakeProvider::new();
    // Even with a valid fence + handle, a grant bound to a different
    // intent digest cannot be presented.
    let mut forged = EffectGrant::test_only("grant/forged", "other-digest", ctx.now);
    let outcome = dispatch(DispatchInputs {
        intent: &intent,
        grant: &mut forged,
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
    assert!(
        matches!(
            ctx.budget
                .remaining(&meter(), af_usage::UsagePhase::Forward),
            Some(100)
        ),
        "no reservation consumed on denial"
    );
}

/// Chain C — untrusted signal taint → protected write; endorsement gate.
#[test]
fn chain_c_untrusted_influence_requires_endorsement_and_cannot_amplify() {
    let mut store = ProvenanceStore::default();
    let signal = store
        .source(
            LineageKind::SignalPayload,
            vec![taint("external_untrusted")],
            vec![],
            af_flow::InstructionAuthority::ExternalData,
            "signal-ingress",
        )
        .unwrap();
    let (catalogs, declared) = flow_catalogs("external_untrusted", true, false);
    let mut transforms = TrustedTransforms::default();

    let spec = IntentSpec {
        operation: OP_WRITE.to_owned(),
        idempotency_key: "key/write".to_owned(),
        provenance: vec![signal.0.clone()],
        taints: vec![taint("external_untrusted")],
        ..IntentSpec::default()
    };
    let intent = intent(spec.clone());

    // Without an endorser: decision influence blocked.
    let gate = InfoFlowGate {
        catalogs: &catalogs,
        declared: &declared,
        lineage: &store,
        transforms: &transforms,
    };
    let err = gate.check(&intent).unwrap_err();
    assert!(err.contains("endorsement"), "{err}");

    // An approval-like endorsement alone does not help: only an authorized
    // endorser contract with evidence does.
    let endorsed = store
        .privileged_transform(
            LineageKind::Endorsement,
            &signal,
            None,
            Some(af_flow::InstructionAuthority::Workflow),
            "contract:endorser@1",
            "evidence/endorse-1",
        )
        .unwrap();
    // The endorser is not registered yet → still blocked.
    let gate = InfoFlowGate {
        catalogs: &catalogs,
        declared: &declared,
        lineage: &store,
        transforms: &transforms,
    };
    let endorsed_intent = make_intent(IntentSpec {
        operation: OP_WRITE.to_owned(),
        idempotency_key: "key/write".to_owned(),
        provenance: vec![endorsed.0.clone()],
        taints: vec![taint("external_untrusted")],
        ..IntentSpec::default()
    });
    assert!(gate.check(&endorsed_intent).is_err());

    // Register the endorser: information-flow facet now passes.
    transforms.allow_endorse("contract:endorser@1");
    let gate = InfoFlowGate {
        catalogs: &catalogs,
        declared: &declared,
        lineage: &store,
        transforms: &transforms,
    };
    gate.check(&endorsed_intent).expect("endorsed influence");

    // ...but endorsement is still not an EffectGrant: the authority facet
    // refuses when delegation lacks write.
    let mut ctx = {
        let envelope = declared_closed(vec![entry(OP_WRITE, 1, "customer", 5)]);
        let resource = handle(&spec, &[OP_WRITE], &["customer"]);
        SecurityCtx::new(&spec, envelope, resource)
    };
    ctx.scope_ceiling = {
        let mut ceiling = AuthorityCeiling::default();
        ceiling.allow_operation(&op(OP_READ));
        ceiling.allow_resource(RES_DB, "table", "customer");
        ceiling
    };
    ctx.evaluator.allow(&endorsed_intent.digest_hex());
    // Wire the InfoFlow gate into the ctx.
    ctx.flow = FixedFlow(Ok(()));
    let evaluation = ctx.authorize_intent(&endorsed_intent);
    assert!(
        matches!(
            evaluation,
            GrantEvaluation::Denied(GrantDenial::Authority(_))
        ),
        "endorsement never amplifies delegation authority: {evaluation:?}"
    );
}

/// Chain D — response lost → UNKNOWN; no blind retry; reconciliation
/// decides the safe next action; ledger stays blocked until then.
#[test]
fn chain_d_unknown_reconciliation() {
    let spec = IntentSpec::default();
    let mut ctx = full_ctx(&spec);
    let intent = intent(spec.clone());
    let grant = match ctx.allow_and_authorize(&intent) {
        GrantEvaluation::Granted(grant) => grant,
        other => panic!("{other:?}"),
    };
    let mut provider = FakeProvider::new();
    provider.lose_response(&intent.idempotency_key);
    let mut log = DispatchLog::default();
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
    assert_eq!(provider.call_count(&intent.idempotency_key), 1);

    // Recovery state: executed, no receipt → gap capsule forbids blind
    // retry and mandates reconciliation.
    let capsule = RecoveryCapsule {
        dispatch_committed: true,
        provider_called: true,
        lease_active: true,
        ..RecoveryCapsule::default()
    };
    let action = capsule.decide();
    assert!(action.forbidden.contains(&"blind retry"));

    // UNKNOWN receipt recorded post-recovery observation.
    let mut ledger = ReceiptLedger::default();
    let dispatch_id = log.committed()[0].id.0.clone();
    ledger
        .record(
            EffectReceipt {
                receipt_id: "r-unknown".into(),
                intent_digest: intent.digest_hex(),
                dispatch_id,
                state: EffectReceiptState::StillUnknown,
                generation: 1,
                adapter_contract: intent.adapter_contract(),
                idempotency_key: intent.idempotency_key.clone(),
                observed_state: "unknown".into(),
                evidence_refs: vec![],
                logical_time: 12,
            },
            1,
            true,
        )
        .unwrap();
    assert!(ledger.has_unresolved_unknown());
    assert_eq!(
        retry_decision(ObservedReality::StillUnknown, true),
        RetryDecision::BlockedStillUnknown
    );
    // Budget stays held across the UNKNOWN gap.
    assert!(matches!(
        ctx.budget
            .remaining(&meter(), af_usage::UsagePhase::Forward),
        Some(99)
    ));

    // Reconciliation proves NOT_APPLIED → safe retry and budget release.
    let mut reconciler = FakeReconciler::new();
    reconciler.inject(&intent.digest_hex(), ObservedReality::NotApplied);
    let controlling = make_intent(IntentSpec {
        purpose: Purpose::Reconciliation,
        idempotency_key: "key/reconcile".to_owned(),
        ..spec
    });
    let resolution = reconciler
        .reconcile(&controlling, &intent.digest_hex(), "evidence/reconcile-1")
        .expect("controlled reconciliation");
    assert_eq!(resolution.reality, ObservedReality::NotApplied);
    ctx.budget
        .settle(
            &intent.digest_hex(),
            ObservedReality::NotApplied,
            0,
            String::new(),
        )
        .unwrap();
    assert_eq!(
        retry_decision(ObservedReality::NotApplied, true),
        RetryDecision::SafeAfterNotApplied
    );
    assert!(matches!(
        ctx.budget
            .remaining(&meter(), af_usage::UsagePhase::Forward),
        Some(100)
    ));
}
