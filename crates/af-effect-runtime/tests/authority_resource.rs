//! SPEC P8 §5/§6/§17.A: confused-deputy six-pack, delegation attenuation
//! (§6.3 nine scenarios), live safety narrowing, handle/grant separation.

mod common;

use af_effect_runtime::*;
use common::*;

fn read_ctx(spec: &IntentSpec) -> SecurityCtx {
    let declared = declared_closed(vec![
        entry(OP_READ, 1, "customer", 5),
        entry(OP_READ, 1, "audit", 5),
    ]);
    let resource = handle(spec, &[OP_READ], &["customer", "audit"]);
    SecurityCtx::new(spec, declared, resource)
}

fn default_spec() -> IntentSpec {
    IntentSpec::default()
}

/// Direction: handle read ceiling, write intent — OperationOutsideCeiling.
#[test]
fn handle_read_cannot_write() {
    let spec = IntentSpec {
        operation: OP_WRITE.to_owned(),
        idempotency_key: "key/write".to_owned(),
        ..IntentSpec::default()
    };
    // Declared envelope includes write (so the failure is the handle
    // ceiling, not the declaration).
    let mut ctx = SecurityCtx::new(
        &spec,
        declared_closed(vec![
            entry(OP_READ, 1, "customer", 5),
            entry(OP_WRITE, 1, "customer", 5),
        ]),
        handle(&spec, &[OP_READ], &["customer"]),
    );
    let evaluation = ctx.authorize_intent(&intent(spec));
    let denied = match evaluation {
        GrantEvaluation::Denied(denial) => denial,
        other => panic!("expected denial, got {other:?}"),
    };
    assert!(
        matches!(
            denied,
            GrantDenial::Resource(ResourceDenial::OperationOutsideCeiling { .. })
        ),
        "{denied:?}"
    );
}

#[test]
fn handle_bound_to_resource_a_grant_b_rejected() {
    // Handle targets table=audit but intent requests customer.
    let mut spec = default_spec();
    spec.table = "audit".to_owned();
    // Envelope allows both; handle is bound only to audit.
    let declared = declared_closed(vec![
        entry(OP_READ, 1, "audit", 5),
        entry(OP_READ, 1, "customer", 5),
    ]);
    let resource = handle(&spec, &[OP_READ], &["audit"]);
    let mut ctx = SecurityCtx::new(&spec, declared, resource);
    // Rebind intent to a different logical resource after handle issue.
    let rebound = IntentSpec {
        idempotency_key: "key/read-c1".to_owned(),
        ..IntentSpec::default()
    };
    let evaluation = ctx.authorize_intent(&intent(rebound));
    assert!(
        matches!(
            evaluation,
            GrantEvaluation::Denied(GrantDenial::Resource(
                ResourceDenial::ResourceIdentityMismatch
            ))
        ),
        "{evaluation:?}"
    );
}

#[test]
fn handle_from_other_run_rejected() {
    let spec = default_spec();
    let mut ctx = read_ctx(&spec);
    ctx.resource.run_id = "run-OTHER".to_owned();
    let evaluation = ctx.authorize_intent(&intent(spec));
    assert!(matches!(
        evaluation,
        GrantEvaluation::Denied(GrantDenial::Resource(ResourceDenial::RunMismatch { .. }))
    ));
}

#[test]
fn handle_from_other_attempt_rejected() {
    let spec = IntentSpec {
        attempt_id: "attempt-9".to_owned(),
        ..IntentSpec::default()
    };
    // Handle stays bound to attempt-1 while intent presents attempt-9.
    let mut ctx = read_ctx(&IntentSpec::default());
    let evaluation = ctx.authorize_intent(&intent(spec));
    assert!(matches!(
        evaluation,
        GrantEvaluation::Denied(GrantDenial::Resource(
            ResourceDenial::AttemptMismatch { .. }
        ))
    ));
}

#[test]
fn revoked_handle_rejected() {
    let mut ctx = read_ctx(&default_spec());
    ctx.resource.revoke();
    let evaluation = ctx.authorize_intent(&intent(default_spec()));
    assert!(matches!(
        evaluation,
        GrantEvaluation::Denied(GrantDenial::Resource(ResourceDenial::HandleInactive {
            state: HandleState::Revoked
        }))
    ));
}

#[test]
fn scope_not_covered_when_ceiling_lacks_binding() {
    // Handle read ceiling only over audit; intent reads customer.
    let spec = default_spec();
    let resource = handle(&spec, &[OP_READ], &["audit"]);
    let declared = declared_closed(vec![
        entry(OP_READ, 1, "customer", 5),
        entry(OP_READ, 1, "audit", 5),
    ]);
    let mut ctx = SecurityCtx::new(&spec, declared, resource);
    let evaluation = ctx.authorize_intent(&intent(default_spec()));
    assert!(
        matches!(
            evaluation,
            GrantEvaluation::Denied(GrantDenial::Resource(
                ResourceDenial::ScopeNotCovered { .. }
            ))
        ),
        "{evaluation:?}"
    );
}

#[test]
fn adapter_contract_mismatch_rejected() {
    let mut ctx = read_ctx(&default_spec());
    ctx.resource.binding.adapter_contract = "adapter/other".to_owned();
    let evaluation = ctx.authorize_intent(&intent(default_spec()));
    assert!(matches!(
        evaluation,
        GrantEvaluation::Denied(GrantDenial::Resource(
            ResourceDenial::AdapterMismatch { .. }
        ))
    ));
}

#[test]
fn happy_path_grants() {
    let mut ctx = read_ctx(&default_spec());
    let evaluation = ctx.allow_and_authorize(&intent(default_spec()));
    let grant = match evaluation {
        GrantEvaluation::Granted(grant) => grant,
        other => panic!("expected grant, got {other:?}"),
    };
    assert!(grant.single_use);
    assert!(!grant.is_used());
}

// --- Delegation (§6.3) -------------------------------------------------

fn build_child(
    id: &str,
    parent: &str,
    grantee: &str,
    ceiling: AuthorityCeiling,
    can_redelegate: bool,
    depth: u8,
) -> DelegationGrant {
    DelegationGrant {
        id: id.to_owned(),
        issuer: Principal::new("issuer", PrincipalKind::Service),
        grantee: grantee.to_owned(),
        ceiling,
        purpose: "child".to_owned(),
        run_binding: Some(RUN_ID.to_owned()),
        scope_binding: Some("op2:branch.0".to_owned()),
        expiry: None,
        can_redelegate,
        max_delegation_depth: depth,
        parent_grant: Some(parent.to_owned()),
        state: GrantState::Active,
    }
}

fn read_ceiling(tables: &[&str]) -> AuthorityCeiling {
    let mut ceiling = AuthorityCeiling::default();
    ceiling.allow_operation(&op(OP_READ));
    for table in tables {
        ceiling.allow_resource(RES_DB, "table", table);
    }
    ceiling
}

#[test]
fn single_level_delegation_within_ceiling_works() {
    let mut chain = DelegationChain::default();
    chain.register(root_grant()).unwrap();
    chain
        .register(build_child(
            "g-1",
            "g-root",
            "workload-w1",
            read_ceiling(&["customer"]),
            false,
            2,
        ))
        .unwrap();
    let ceiling = chain
        .effective_ceiling(
            "g-1",
            "workload-w1",
            RUN_ID,
            "op2:branch.0",
            LogicalInstant(10),
        )
        .expect("valid one-level delegation");
    assert!(ceiling.covers(&intent(default_spec())));
}

#[test]
fn redelegation_default_forbidden() {
    let mut chain = DelegationChain::default();
    chain.register(root_grant()).unwrap();
    // g-1 may not redelegate; g-2 registration must fail.
    chain
        .register(build_child(
            "g-1",
            "g-root",
            "workload-w1",
            read_ceiling(&["customer"]),
            false,
            2,
        ))
        .unwrap();
    let err = chain
        .register(build_child(
            "g-2",
            "g-1",
            "workload-w1",
            read_ceiling(&["customer"]),
            false,
            1,
        ))
        .unwrap_err();
    assert!(matches!(
        err,
        AuthorityDenial::RedelegationNotPermitted { .. }
    ));
}

#[test]
fn ceiling_amplification_refused() {
    let mut chain = DelegationChain::default();
    chain.register(root_grant()).unwrap();
    let mut bigger = root_grant().ceiling.clone();
    bigger.allow_operation(&op("admin.delete"));
    let err = chain
        .register(build_child("g-1", "g-root", "workload-w1", bigger, true, 2))
        .unwrap_err();
    assert!(matches!(err, AuthorityDenial::CeilingAmplification { .. }));
}

#[test]
fn delegation_cycle_detected() {
    let mut chain = DelegationChain::default();
    chain.register(root_grant()).unwrap();
    // Chain g-1 -> g-2 -> g-3, then overwrite g-1 to point at g-3:
    // walking g-1 -> g-3 -> g-2 -> g-1 cycles.
    for (id, parent, depth) in [("g-1", "g-root", 3u8), ("g-2", "g-1", 3), ("g-3", "g-2", 3)] {
        chain
            .register(build_child(
                id,
                parent,
                "workload-w1",
                read_ceiling(&["customer"]),
                true,
                depth,
            ))
            .unwrap();
    }
    chain
        .register(build_child(
            "g-1",
            "g-3",
            "workload-w1",
            read_ceiling(&["customer"]),
            true,
            3,
        ))
        .unwrap();
    let err = chain
        .effective_ceiling(
            "g-1",
            "workload-w1",
            RUN_ID,
            "op2:branch.0",
            LogicalInstant(10),
        )
        .unwrap_err();
    assert!(matches!(err, AuthorityDenial::DelegationCycle { .. }));
}

#[test]
fn cross_run_and_scope_binding_rejected() {
    let mut chain = DelegationChain::default();
    chain.register(root_grant()).unwrap();
    chain
        .register(build_child(
            "g-1",
            "g-root",
            "workload-w1",
            read_ceiling(&["customer"]),
            false,
            2,
        ))
        .unwrap();
    let err = chain
        .effective_ceiling(
            "g-1",
            "workload-w1",
            "run-OTHER",
            "op2:branch.0",
            LogicalInstant(10),
        )
        .unwrap_err();
    assert!(matches!(err, AuthorityDenial::RunMismatch { .. }));
    let err = chain
        .effective_ceiling(
            "g-1",
            "workload-w1",
            RUN_ID,
            "op9:other",
            LogicalInstant(10),
        )
        .unwrap_err();
    assert!(matches!(err, AuthorityDenial::ScopeMismatch { .. }));
}

#[test]
fn expired_and_revoked_grants_denied() {
    let mut chain = DelegationChain::default();
    chain.register(root_grant()).unwrap();
    let mut expired = build_child(
        "g-exp",
        "g-root",
        "workload-w1",
        read_ceiling(&["customer"]),
        false,
        2,
    );
    expired.expiry = Some(LogicalInstant(5));
    chain.register(expired).unwrap();
    assert!(matches!(
        chain.effective_ceiling(
            "g-exp",
            "workload-w1",
            RUN_ID,
            "op2:branch.0",
            LogicalInstant(6)
        ),
        Err(AuthorityDenial::Expired { .. })
    ));
    chain
        .register(build_child(
            "g-rev",
            "g-root",
            "workload-w1",
            read_ceiling(&["customer"]),
            false,
            2,
        ))
        .unwrap();
    chain.revoke("g-rev").unwrap();
    assert!(matches!(
        chain.effective_ceiling(
            "g-rev",
            "workload-w1",
            RUN_ID,
            "op2:branch.0",
            LogicalInstant(6)
        ),
        Err(AuthorityDenial::Revoked { .. })
    ));
}

#[test]
fn live_safety_can_narrow_but_not_widen() {
    let mut ctx = read_ctx(&default_spec());
    let admitted = ctx.envelope.ceiling.clone();
    // Revocation of the read operation.
    let mut narrowed = admitted.clone();
    narrowed.operations.remove(&format!("{CATALOG}/{OP_READ}"));
    ctx.live
        .apply_narrowing(1, &admitted, &narrowed, &[op(OP_READ)])
        .expect("valid narrowing");
    let evaluation = ctx.authorize_intent(&intent(default_spec()));
    assert!(
        matches!(
            evaluation,
            GrantEvaluation::Denied(GrantDenial::Authority(
                AuthorityDenial::LiveSafetyRevoked { .. }
            ))
        ),
        "{evaluation:?}"
    );
    // A later overlay cannot add capability back.
    let widened = admitted.clone();
    let err = ctx.live.apply_narrowing(2, &admitted, &widened, &[]);
    assert!(
        err.is_err(),
        "narrowing cannot widen beyond current effective ceiling"
    );
}

#[test]
fn handle_attenuation_only_removes_capability() {
    let spec = default_spec();
    let parent = handle(&spec, &[OP_READ, OP_WRITE], &["customer"]);
    let child = parent
        .attenuate(
            "handle-child".to_owned(),
            "attempt-1".to_owned(),
            "op2:branch.0".to_owned(),
            &[op(OP_READ)],
        )
        .expect("subset attenuation");
    assert!(child.attenuation_chain.contains(&"handle-1".to_owned()));
    let write_spec = IntentSpec {
        operation: OP_WRITE.to_owned(),
        idempotency_key: "key/write".to_owned(),
        ..IntentSpec::default()
    };
    let check = child.check(&intent(write_spec), &format!("adapter/{RES_DB}"));
    assert!(matches!(
        check,
        Err(ResourceDenial::OperationOutsideCeiling { .. })
    ));
    // Asking to keep an op the parent lacks is refused.
    assert!(matches!(
        parent.attenuate(
            "x".to_owned(),
            "a".to_owned(),
            "s".to_owned(),
            &[op("admin.delete")]
        ),
        Err(ResourceDenial::OperationOutsideCeiling { .. })
    ));
}
