//! SPEC P8 §7/§8/§17.A: six policy outcomes, unavailable ≠ denied,
//! obligation flow with exact-intent evidence, no default allow.

mod common;

use af_effect_runtime::*;
use common::*;

fn ctx_for(spec: &IntentSpec) -> SecurityCtx {
    let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
    let resource = handle(spec, &[OP_READ], &["customer"]);
    SecurityCtx::new(spec, declared, resource)
}

#[test]
fn deny_and_unavailable_are_distinct() {
    let spec = IntentSpec::default();
    let mut ctx = ctx_for(&spec);
    let intent = intent(spec.clone());

    ctx.evaluator
        .inject(&intent.digest_hex(), Err(SecurityFailure::Denied));
    let evaluation = ctx.authorize_intent(&intent);
    assert!(matches!(
        evaluation,
        GrantEvaluation::Denied(GrantDenial::Policy(SecurityFailure::Denied))
    ));

    ctx.evaluator.make_unavailable(&intent.digest_hex());
    let evaluation = ctx.authorize_intent(&intent);
    assert!(
        matches!(
            evaluation,
            GrantEvaluation::Denied(GrantDenial::Policy(SecurityFailure::PolicyUnavailable))
        ),
        "policy unavailable is a distinct fail-closed case"
    );
}

#[test]
fn no_injection_is_fail_closed_deny() {
    let spec = IntentSpec::default();
    let intent = intent(spec.clone());
    let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
    let resource = handle(&spec, &[OP_READ], &["customer"]);
    // Fresh ctx, then replace the evaluator with an empty one.
    let mut ctx = SecurityCtx::new(&spec, declared, resource);
    ctx.evaluator = RecordingPolicyEvaluator::new(FakePolicyEvaluator::new());
    let evaluation = ctx.authorize_intent(&intent);
    assert!(matches!(
        evaluation,
        GrantEvaluation::Denied(GrantDenial::Policy(SecurityFailure::Denied))
    ));
}

#[test]
fn approval_obligation_flow_with_exact_intent_evidence() {
    let spec = IntentSpec::default();
    let mut ctx = ctx_for(&spec);
    let intent = intent(spec.clone());
    let digest = intent.digest_hex();

    // PDP requires approval first.
    ctx.evaluator
        .inject(&digest, Ok(PolicyDecision::RequireApproval));
    let evaluation = ctx.authorize_intent(&intent);
    assert!(matches!(
        evaluation,
        GrantEvaluation::ObligationRequired(ObligationKind::Approval)
    ));

    // Open the obligation instance and satisfy it with exact evidence.
    let obligation_id = ObligationId("obl-1".to_owned());
    ctx.obligations.open(Obligation {
        id: obligation_id.clone(),
        intent_digest: digest.clone(),
        kind: ObligationKind::Approval,
        state: ObligationState::Pending,
        subject: "approver-1".to_owned(),
        expiry: Some(LogicalInstant(100)),
    });
    let evidence = ObligationEvidence {
        approver: "approver-1".to_owned(),
        intent_digest: digest.clone(),
        one_time: true,
        issued_at: LogicalInstant(11),
        expiry: Some(LogicalInstant(100)),
    };
    ctx.obligations
        .satisfy(&obligation_id, &evidence, ctx.now)
        .expect("exact-intent evidence satisfies");

    // Re-evaluation now allows → grant issued.
    ctx.evaluator.allow(&digest);
    let evaluation = ctx.authorize_intent(&intent);
    assert!(evaluation.is_granted(), "{evaluation:?}");
    assert!(
        ctx.evaluator.query_count(&digest) >= 2,
        "re-evaluated, no cached ALLOW"
    );
}

#[test]
fn approval_bound_to_different_intent_rejected() {
    let spec = IntentSpec::default();
    let mut ctx = ctx_for(&spec);
    let intent = intent(spec.clone());
    let digest = intent.digest_hex();
    ctx.evaluator
        .inject(&digest, Ok(PolicyDecision::RequireApproval));
    let _ = ctx.authorize_intent(&intent);

    let id = ObligationId("obl-x".to_owned());
    ctx.obligations.open(Obligation {
        id: id.clone(),
        intent_digest: digest.clone(),
        kind: ObligationKind::Approval,
        state: ObligationState::Pending,
        subject: "approver-1".to_owned(),
        expiry: Some(LogicalInstant(100)),
    });
    let mut evidence = ObligationEvidence {
        approver: "approver-1".to_owned(),
        intent_digest: "digest-of-other-intent".to_owned(),
        one_time: true,
        issued_at: LogicalInstant(11),
        expiry: Some(LogicalInstant(100)),
    };
    let err = ctx
        .obligations
        .satisfy(&id, &evidence, ctx.now)
        .unwrap_err();
    assert!(matches!(err, SecurityFailure::ProtocolViolation { .. }));

    // Wrong approver subject likewise rejected.
    evidence.intent_digest = digest.clone();
    evidence.approver = "someone-else".to_owned();
    let err = ctx
        .obligations
        .satisfy(&id, &evidence, ctx.now)
        .unwrap_err();
    assert!(matches!(err, SecurityFailure::ProtocolViolation { .. }));
}

#[test]
fn parameter_change_invalidates_approval() {
    let spec_a = IntentSpec::default();
    let mut ctx = ctx_for(&spec_a);
    let intent_a = intent(spec_a.clone());
    let digest_a = intent_a.digest_hex();
    ctx.evaluator.require_approval(&digest_a);
    let _ = ctx.authorize_intent(&intent_a);
    let id = ObligationId("obl-a".to_owned());
    ctx.obligations.open(Obligation {
        id: id.clone(),
        intent_digest: digest_a.clone(),
        kind: ObligationKind::Approval,
        state: ObligationState::Pending,
        subject: "approver-1".to_owned(),
        expiry: Some(LogicalInstant(100)),
    });
    ctx.obligations
        .satisfy(
            &id,
            &ObligationEvidence {
                approver: "approver-1".to_owned(),
                intent_digest: digest_a.clone(),
                one_time: true,
                issued_at: LogicalInstant(11),
                expiry: Some(LogicalInstant(100)),
            },
            ctx.now,
        )
        .unwrap();
    // Intent with changed arguments has a different digest: its obligation
    // set is empty but the old satisfied evidence does not transfer.
    let intent_b = intent(IntentSpec {
        arguments: vec![(
            "id".to_owned(),
            af_semantic::PrimitiveConstant::String("c2".to_owned()),
        )],
        ..spec_a
    });
    ctx.evaluator
        .inject(&intent_b.digest_hex(), Ok(PolicyDecision::RequireApproval));
    let evaluation = ctx.authorize_intent(&intent_b);
    assert!(matches!(
        evaluation,
        GrantEvaluation::ObligationRequired(ObligationKind::Approval)
    ));
}

#[test]
fn one_time_evidence_cannot_be_reused() {
    let spec = IntentSpec::default();
    let mut ctx = ctx_for(&spec);
    let intent = intent(spec.clone());
    let digest = intent.digest_hex();
    // Two obligations sharing one intent; first consumes the one-time
    // evidence, second must reject reuse.
    for id in ["obl-1", "obl-2"] {
        ctx.obligations.open(Obligation {
            id: ObligationId(id.to_owned()),
            intent_digest: digest.clone(),
            kind: ObligationKind::Approval,
            state: ObligationState::Pending,
            subject: "approver-1".to_owned(),
            expiry: Some(LogicalInstant(100)),
        });
    }
    let evidence = ObligationEvidence {
        approver: "approver-1".to_owned(),
        intent_digest: digest.clone(),
        one_time: true,
        issued_at: LogicalInstant(11),
        expiry: Some(LogicalInstant(100)),
    };
    ctx.obligations
        .satisfy(&ObligationId("obl-1".to_owned()), &evidence, ctx.now)
        .unwrap();
    let err = ctx
        .obligations
        .satisfy(&ObligationId("obl-2".to_owned()), &evidence, ctx.now)
        .unwrap_err();
    assert!(matches!(err, SecurityFailure::ProtocolViolation { .. }));
}

#[test]
fn approval_never_widens_authority() {
    // Satisfied approval cannot grant an operation outside the envelope.
    let spec = IntentSpec {
        operation: OP_WRITE.to_owned(),
        idempotency_key: "key/write".to_owned(),
        ..IntentSpec::default()
    };
    let declared = declared_closed(vec![entry(OP_READ, 1, "customer", 5)]);
    let resource = handle(&spec, &[OP_READ, OP_WRITE], &["customer"]);
    let mut ctx = SecurityCtx::new(&spec, declared, resource);
    let intent = intent(spec.clone());
    let digest = intent.digest_hex();
    // Approval granted...
    ctx.evaluator.allow(&digest);
    let evaluation = ctx.authorize_intent(&intent);
    assert!(
        matches!(
            evaluation,
            GrantEvaluation::Denied(GrantDenial::Declaration(_))
        ),
        "...but the declared envelope still refuses: {evaluation:?}"
    );
}

#[test]
fn reauth_and_step_up_kinds_surfaced() {
    let spec = IntentSpec::default();
    let mut ctx = ctx_for(&spec);
    let intent = intent(spec.clone());
    let digest = intent.digest_hex();
    ctx.evaluator
        .inject(&digest, Ok(PolicyDecision::RequireReauth));
    assert!(matches!(
        ctx.authorize_intent(&intent),
        GrantEvaluation::ObligationRequired(ObligationKind::Reauth)
    ));
    ctx.evaluator
        .inject(&digest, Ok(PolicyDecision::RequireStepUp));
    assert!(matches!(
        ctx.authorize_intent(&intent),
        GrantEvaluation::ObligationRequired(ObligationKind::StepUp)
    ));
}

#[test]
fn allow_with_constraints_issues_grant_with_constraints() {
    let spec = IntentSpec::default();
    let mut ctx = ctx_for(&spec);
    let intent = intent(spec.clone());
    ctx.evaluator.inject(
        &intent.digest_hex(),
        Ok(PolicyDecision::AllowWithConstraints {
            constraints: vec!["region=eu".to_owned()],
        }),
    );
    let grant = match ctx.authorize_intent(&intent) {
        GrantEvaluation::Granted(grant) => grant,
        other => panic!("{other:?}"),
    };
    assert_eq!(grant.constraints, vec!["region=eu".to_owned()]);
}
