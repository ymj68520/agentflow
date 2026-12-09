//! SPEC P8 §12/§13/§17.D: immutable receipts, idempotent redelivery,
//! conflicting evidence quarantine, stale-generation late evidence,
//! controlled reconciliation and the 18-point crash matrix.

mod common;

use af_effect_runtime::*;
use af_reference_interpreter::EffectReceiptState;
use common::*;

fn receipt(state: EffectReceiptState, dispatch: &str, generation: u64) -> EffectReceipt {
    EffectReceipt {
        receipt_id: format!("receipt/{dispatch}/{generation}"),
        intent_digest: "digest-1".to_owned(),
        dispatch_id: dispatch.to_owned(),
        state,
        generation,
        adapter_contract: format!("adapter/{RES_DB}"),
        idempotency_key: "key/1".to_owned(),
        observed_state: format!("{state:?}"),
        evidence_refs: vec![format!("evidence/{dispatch}")],
        logical_time: 10 + generation,
    }
}

#[test]
fn identical_redelivery_is_idempotent() {
    let mut ledger = ReceiptLedger::default();
    let first = receipt(EffectReceiptState::Applied, "d1", 1);
    ledger.record(first.clone(), 1, true).unwrap();
    ledger.record(first, 1, true).unwrap();
    assert_eq!(ledger.receipts().len(), 1);
    assert_eq!(
        ledger.state_of("digest-1"),
        Some(EffectReceiptState::Applied)
    );
}

#[test]
fn conflicting_receipts_quarantined_not_overwritten() {
    let mut ledger = ReceiptLedger::default();
    ledger
        .record(receipt(EffectReceiptState::Applied, "d1", 1), 1, true)
        .unwrap();
    // Different state for the same dispatch: no fifth status, quarantine.
    let err = ledger
        .record(receipt(EffectReceiptState::NotApplied, "d1", 1), 1, true)
        .unwrap_err();
    assert!(matches!(err, QuarantineReason::ConflictingEvidence { .. }));
    assert_eq!(ledger.receipts().len(), 1, "original receipt untouched");
    assert_eq!(ledger.quarantined().len(), 1);
    assert_eq!(
        ledger.state_of("digest-1"),
        Some(EffectReceiptState::Applied),
        "conflict never overwrites"
    );
}

#[test]
fn stale_generation_evidence_retained_as_late() {
    let mut ledger = ReceiptLedger::default();
    let err = ledger
        .record(receipt(EffectReceiptState::Applied, "d-late", 1), 3, true)
        .unwrap_err();
    assert!(matches!(
        err,
        QuarantineReason::StaleGeneration {
            presented: 1,
            current: 3
        }
    ));
    assert_eq!(
        ledger.receipts().len(),
        0,
        "not recorded as current evidence"
    );
    assert_eq!(ledger.quarantined().len(), 1);
    assert!(ledger.quarantined()[0].late);
}

#[test]
fn receipt_after_terminal_outcome_quarantined_not_dropped() {
    let mut ledger = ReceiptLedger::default();
    let err = ledger
        .record(receipt(EffectReceiptState::Applied, "d-term", 1), 1, false)
        .unwrap_err();
    assert!(matches!(err, QuarantineReason::AttemptClosed));
    assert_eq!(ledger.quarantined().len(), 1);
}

#[test]
fn unresolved_unknown_blocks_retry() {
    let mut ledger = ReceiptLedger::default();
    ledger
        .record(receipt(EffectReceiptState::StillUnknown, "d-u", 1), 1, true)
        .unwrap();
    assert!(ledger.has_unresolved_unknown());
    assert_eq!(
        retry_decision(ObservedReality::StillUnknown, true),
        RetryDecision::BlockedStillUnknown
    );
    // UNKNOWN is never treated as NOT_APPLIED.
    assert_ne!(ObservedReality::StillUnknown, ObservedReality::NotApplied);
}

#[test]
fn reconciliation_outcomes_drive_retry() {
    assert_eq!(
        retry_decision(ObservedReality::NotApplied, true),
        RetryDecision::SafeAfterNotApplied
    );
    assert_eq!(
        retry_decision(ObservedReality::Applied, true),
        RetryDecision::ReuseIdempotencyKey
    );
    assert_eq!(
        retry_decision(ObservedReality::Applied, false),
        RetryDecision::RecoveryRequired
    );
    assert_eq!(
        retry_decision(ObservedReality::PartiallyApplied, true),
        RetryDecision::RecoveryRequired
    );
}

#[test]
fn reconciler_is_a_controlled_effect_not_a_background_probe() {
    // The controlling intent must be purpose=Reconciliation.
    let forward = intent(IntentSpec::default());
    let mut reconciler = FakeReconciler::new();
    reconciler.inject(&forward.digest_hex(), ObservedReality::Applied);
    let err = reconciler
        .reconcile(&forward, &forward.digest_hex(), "evidence/1")
        .unwrap_err();
    assert!(matches!(err, ReconcileDenial::IntentNotReconciliation));

    let controlling = intent(IntentSpec {
        purpose: Purpose::Reconciliation,
        idempotency_key: "key/reconcile-1".to_owned(),
        ..IntentSpec::default()
    });
    let resolution = reconciler
        .reconcile(&controlling, &forward.digest_hex(), "evidence/1")
        .expect("reconciliation effect granted separately");
    assert_eq!(resolution.reality, ObservedReality::Applied);
    assert_eq!(
        resolution.reconciler_intent_digest,
        controlling.digest_hex()
    );
}

#[test]
fn still_unknown_reconciliation_keeps_blocking() {
    let forward = intent(IntentSpec::default());
    let mut reconciler = FakeReconciler::new();
    reconciler.inject(&forward.digest_hex(), ObservedReality::StillUnknown);
    let controlling = intent(IntentSpec {
        purpose: Purpose::Reconciliation,
        idempotency_key: "key/reconcile-2".to_owned(),
        ..IntentSpec::default()
    });
    let err = reconciler
        .reconcile(&controlling, &forward.digest_hex(), "evidence/2")
        .unwrap_err();
    assert!(matches!(err, ReconcileDenial::StillUnknown));
}

#[test]
fn crash_matrix_has_18_points_and_no_gap_allows_blind_retry() {
    let matrix = crash_matrix();
    assert_eq!(matrix.len(), 18);
    // Every UNKNOWN/record-committed gap forbids blind retry.
    for row in matrix {
        let forbidden_joined = row.action.forbidden.join(",");
        if matches!(
            row.point,
            CrashPoint::P6ProviderExecutedResponseLost
                | CrashPoint::P7ExecutedReceiptNotPersisted
                | CrashPoint::P12ProviderUnknown
                | CrashPoint::P13ReconcileStillUnknown
        ) {
            assert!(
                forbidden_joined.contains("blind retry"),
                "{:?} must forbid blind retry, got {forbidden_joined}",
                row.point
            );
        }
    }
}

#[test]
fn recovery_capsule_decision_table() {
    use CrashPoint as CP;
    // After response loss: reconcile, never NOT_APPLIED.
    let capsule = RecoveryCapsule {
        dispatch_committed: true,
        provider_called: true,
        lease_active: true,
        ..RecoveryCapsule::default()
    };
    let action = capsule.decide();
    assert!(action.allowed.iter().any(|a| a.contains("reconcile")));
    assert!(action.forbidden.contains(&"blind retry"));

    // Receipt persisted + APPLIED: settle and confirm, no re-execution.
    let capsule = RecoveryCapsule {
        receipt_persisted: true,
        observed: Some(ObservedReality::Applied),
        lease_active: true,
        ..RecoveryCapsule::default()
    };
    let action = capsule.decide();
    assert!(action.forbidden.iter().any(|f| f.contains("re-execute")));

    // Receipt persisted but observation absent: settle from receipt, no
    // re-dispatch.
    let capsule = RecoveryCapsule {
        receipt_persisted: true,
        lease_active: true,
        ..RecoveryCapsule::default()
    };
    let action = capsule.decide();
    assert!(action.forbidden.contains(&"re-dispatch"));

    // Revoked grant with possible execution: quarantine late evidence.
    let capsule = RecoveryCapsule {
        grant_issued: true,
        grant_revoked: true,
        lease_active: true,
        provider_called: true,
        ..RecoveryCapsule::default()
    };
    let action = capsule.decide();
    assert!(action.allowed.iter().any(|a| a.contains("reconcile")));
    assert!(action.forbidden.iter().any(|f| f.contains("old grant")));

    // Conflicting evidence: aggregation only.
    let capsule = RecoveryCapsule {
        conflicting: true,
        ..RecoveryCapsule::default()
    };
    let action = capsule.decide();
    assert!(action.allowed.iter().any(|a| a.contains("CONFLICTING")));
    assert!(action.forbidden.contains(&"overwrite either receipt"));

    // Record committed, provider not called: idempotent dispatch safe.
    let capsule = RecoveryCapsule {
        grant_issued: true,
        lease_active: true,
        dispatch_committed: true,
        provider_called: false,
        ..RecoveryCapsule::default()
    };
    let action = capsule.decide();
    assert!(action.allowed.iter().any(|a| a.contains("idempotent")));

    let _ = CP::P1BeforeIntent;
}

#[test]
fn worker_lost_is_not_effect_not_applied() {
    // TaskAttemptLost is an infrastructure fact; an executed-but-unconfirmed
    // effect resolves to reconcile, never to an assumed NOT_APPLIED.
    let capsule = RecoveryCapsule {
        dispatch_committed: true,
        provider_called: true,
        receipt_persisted: false,
        lease_active: true,
        ..RecoveryCapsule::default()
    };
    let action = capsule.decide();
    assert!(
        action
            .forbidden
            .iter()
            .any(|f| f.contains("assume NOT_APPLIED"))
    );
}
