//! SPEC P8 §14/§15: semantic budget reserve/execute/settle, UNKNOWN holds
//! the reservation, compensation is a separate intent in reverse canonical
//! order and never refunds forward occurrences.

mod common;

use af_effect_runtime::compensation::recovery_contract;
use af_effect_runtime::*;
use af_reference_interpreter::EffectReceiptState;
use af_usage::{UsageMeterRef, UsagePhase};
use common::*;

#[test]
fn reserve_blocks_when_limit_unknown_or_exceeded() {
    let mut budget = SemanticBudget::new(vec![(meter(), UsagePhase::Forward, 2)]);
    budget
        .reserve(
            ReservationId("r1".into()),
            "digest-a",
            &meter(),
            UsagePhase::Forward,
            1,
        )
        .unwrap();
    budget
        .reserve(
            ReservationId("r2".into()),
            "digest-b",
            &meter(),
            UsagePhase::Forward,
            1,
        )
        .unwrap();
    let err = budget
        .reserve(
            ReservationId("r3".into()),
            "digest-c",
            &meter(),
            UsagePhase::Forward,
            1,
        )
        .unwrap_err();
    assert!(matches!(err, BudgetDenial::WouldExceed { limit: 2, .. }));

    // No limit declared for a meter ⇒ fail closed, not zero budget.
    let other = UsageMeterRef {
        catalog: "usage.test@1".into(),
        name: "other.meter".into(),
    };
    let err = budget
        .reserve(
            ReservationId("r4".into()),
            "digest-d",
            &other,
            UsagePhase::Forward,
            1,
        )
        .unwrap_err();
    assert!(matches!(err, BudgetDenial::NoLimit { .. }));
}

#[test]
fn retry_reuses_reservation_without_double_count() {
    let mut budget = SemanticBudget::new(vec![(meter(), UsagePhase::Forward, 2)]);
    budget
        .reserve(
            ReservationId("r1".into()),
            "digest-a",
            &meter(),
            UsagePhase::Forward,
            2,
        )
        .unwrap();
    // Same digest: same held reservation, no second charge.
    budget
        .reserve(
            ReservationId("r2".into()),
            "digest-a",
            &meter(),
            UsagePhase::Forward,
            2,
        )
        .unwrap();
    assert_eq!(budget.remaining(&meter(), UsagePhase::Forward), Some(0));
}

#[test]
fn settle_follows_reality_unknown_keeps_held() {
    let mut budget = SemanticBudget::new(vec![(meter(), UsagePhase::Forward, 3)]);
    budget
        .reserve(
            ReservationId("r1".into()),
            "digest-a",
            &meter(),
            UsagePhase::Forward,
            2,
        )
        .unwrap();
    // UNKNOWN stays held.
    budget
        .settle("digest-a", ObservedReality::StillUnknown, 0, String::new())
        .unwrap();
    assert_eq!(budget.held_for_unknown().len(), 1);
    assert_eq!(budget.remaining(&meter(), UsagePhase::Forward), Some(1));
    // Reconcile proves NOT_APPLIED → release, budget returns.
    budget
        .settle("digest-a", ObservedReality::NotApplied, 0, String::new())
        .unwrap();
    assert_eq!(budget.remaining(&meter(), UsagePhase::Forward), Some(3));
}

#[test]
fn applied_and_partial_settlement_record_usage_evidence() {
    let mut budget = SemanticBudget::new(vec![(meter(), UsagePhase::Forward, 5)]);
    budget
        .reserve(
            ReservationId("r1".into()),
            "digest-a",
            &meter(),
            UsagePhase::Forward,
            3,
        )
        .unwrap();
    budget
        .settle("digest-a", ObservedReality::Applied, 3, "usage-1".into())
        .unwrap();
    assert_eq!(budget.usage_evidence().len(), 1);
    assert_eq!(budget.remaining(&meter(), UsagePhase::Forward), Some(2));

    let mut budget2 = SemanticBudget::new(vec![(meter(), UsagePhase::Forward, 5)]);
    budget2
        .reserve(
            ReservationId("r2".into()),
            "digest-b",
            &meter(),
            UsagePhase::Forward,
            3,
        )
        .unwrap();
    budget2
        .settle(
            "digest-b",
            ObservedReality::PartiallyApplied,
            1,
            "usage-2".into(),
        )
        .unwrap();
    let evidence = &budget2.usage_evidence()[0];
    assert_eq!(evidence.observed, 1);
}

#[test]
fn settle_requires_reservation() {
    let mut budget = SemanticBudget::new(vec![(meter(), UsagePhase::Forward, 5)]);
    let err = budget
        .settle("never-reserved", ObservedReality::Applied, 1, "x".into())
        .unwrap_err();
    assert!(matches!(err, BudgetDenial::NotReserved { .. }));
}

#[test]
fn forward_and_recovery_budget_are_separate() {
    let mut budget = SemanticBudget::new(vec![
        (meter(), UsagePhase::Forward, 1),
        (meter(), UsagePhase::Recovery, 2),
    ]);
    budget
        .reserve(
            ReservationId("rf".into()),
            "f",
            &meter(),
            UsagePhase::Forward,
            1,
        )
        .unwrap();
    // Forward exhausted does not consume recovery capacity.
    assert_eq!(budget.remaining(&meter(), UsagePhase::Forward), Some(0));
    assert_eq!(budget.remaining(&meter(), UsagePhase::Recovery), Some(2));
    budget
        .reserve(
            ReservationId("rr".into()),
            "r",
            &meter(),
            UsagePhase::Recovery,
            2,
        )
        .unwrap();
}

// --- Compensation -------------------------------------------------------

fn applied_receipt(id: &str, time: u64) -> EffectReceipt {
    EffectReceipt {
        receipt_id: format!("receipt/{id}"),
        intent_digest: format!("digest-{id}"),
        dispatch_id: format!("dispatch-{id}"),
        state: EffectReceiptState::Applied,
        generation: 1,
        adapter_contract: format!("adapter/{RES_DB}"),
        idempotency_key: format!("key/{id}"),
        observed_state: "applied".into(),
        evidence_refs: vec![],
        logical_time: time,
    }
}

fn compensation_contract(id: &str) -> (af_effect::EffectOperationRef, LogicalResourceIdentity) {
    (
        af_effect::EffectOperationRef {
            catalog: CATALOG.into(),
            name: format!("compensate.{id}"),
        },
        logical_resource(1, "customer"),
    )
}

#[test]
fn compensation_reverses_canonical_order_only_for_applied() {
    let a = applied_receipt("a", 1);
    let b = applied_receipt("b", 2);
    let mut contracts = std::collections::BTreeMap::new();
    contracts.insert("digest-a".to_owned(), compensation_contract("a"));
    contracts.insert("digest-b".to_owned(), compensation_contract("b"));
    let plan = compensation_plan(&[a.clone(), b.clone()], &contracts, &[]).unwrap();
    assert_eq!(plan.len(), 2);
    // Reverse order: b before a.
    assert_eq!(plan[0].forward_dispatch_id, "dispatch-b");
    assert_eq!(plan[1].forward_dispatch_id, "dispatch-a");
    // Compensation uses a stable key derived from the forward dispatch.
    assert_eq!(plan[0].idempotency_key, "compensate/dispatch-b");
}

#[test]
fn unknown_or_partial_must_be_reconciled_before_compensation() {
    let known = applied_receipt("a", 1);
    let mut unknown_receipt = applied_receipt("u", 2);
    unknown_receipt.state = EffectReceiptState::StillUnknown;
    let contracts = std::collections::BTreeMap::new();
    let err = compensation_plan(
        &[known.clone(), unknown_receipt],
        &contracts,
        &["digest-u".to_owned()],
    )
    .unwrap_err();
    assert!(matches!(
        err,
        CompensationDenial::UnknownOrPartialFirst { .. }
    ));
}

#[test]
fn missing_compensation_contract_blocks() {
    let a = applied_receipt("a", 1);
    let contracts = std::collections::BTreeMap::new();
    let err = compensation_plan(&[a], &contracts, &[]).unwrap_err();
    assert!(matches!(
        err,
        CompensationDenial::NoCompensationContract { .. }
    ));
}

#[test]
fn empty_plan_rejected() {
    let contracts = std::collections::BTreeMap::new();
    let err = compensation_plan(&[], &contracts, &[]).unwrap_err();
    assert!(matches!(err, CompensationDenial::Empty));
}

#[test]
fn compensation_is_its_own_intent_purpose_and_contract() {
    let controlling = intent(IntentSpec {
        purpose: Purpose::Compensation,
        idempotency_key: "compensate/dispatch-a".into(),
        ..IntentSpec::default()
    });
    assert_eq!(controlling.purpose, Purpose::Compensation);
    assert_eq!(recovery_contract(), RecoveryContract::Compensatable);
    // It does NOT modify the forward receipt (ledger append-only by type
    // construction: receipts carry no mutation API).
    let _ = applied_receipt("a", 1);
}

#[test]
fn compensation_does_not_refund_forward_budget() {
    // Settle a forward effect, then hold a separate recovery reservation:
    // the forward consumed amount stays consumed.
    let mut budget = SemanticBudget::new(vec![
        (meter(), UsagePhase::Forward, 3),
        (meter(), UsagePhase::Recovery, 3),
    ]);
    budget
        .reserve(
            ReservationId("rf".into()),
            "f",
            &meter(),
            UsagePhase::Forward,
            2,
        )
        .unwrap();
    budget
        .settle("f", ObservedReality::Applied, 2, "usage-f".into())
        .unwrap();
    assert_eq!(budget.remaining(&meter(), UsagePhase::Forward), Some(1));
    budget
        .reserve(
            ReservationId("rc".into()),
            "c",
            &meter(),
            UsagePhase::Recovery,
            1,
        )
        .unwrap();
    // Compensation consumes recovery, never refunds forward.
    assert_eq!(budget.remaining(&meter(), UsagePhase::Forward), Some(1));
    assert_eq!(budget.remaining(&meter(), UsagePhase::Recovery), Some(2));
}
