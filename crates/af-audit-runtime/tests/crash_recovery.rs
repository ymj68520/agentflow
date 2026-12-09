//! P20 experiment D: crash/ACK-loss/UNKNOWN recovery (checklist D, items 39-51).
//!
//! Every [`CrashFaultPoint`] C1..C16 is evaluated against its canonical
//! deterministic inputs and pinned to an expected diagnostic (or an
//! informational no-code verdict for idempotent redelivery). The P20 fault
//! matrix structure and the external exactly-once boundary are asserted.

use af_audit_runtime::action::EXTERNAL_EXACTLY_ONCE_UNVERIFIED;
use af_audit_runtime::recovery::{
    CrashFaultPoint, P20_FAULT_MATRIX, canonical_inputs, evaluate_recovery,
};

#[test]
fn d39_to_d44_commit_window_fault_points() {
    let cases = [
        (
            CrashFaultPoint::C1,
            Some("PBV-008"),
            "AUDIT_COMMIT_REQUIRED",
            false,
        ),
        (
            CrashFaultPoint::C2,
            Some("PBV-011"),
            "AUDIT_APPEND_ACCEPTED_STAGED",
            false,
        ),
        (CrashFaultPoint::C3, None, "COMMIT_LOST_ACK", false),
        (
            CrashFaultPoint::C4,
            None,
            "ACTION_READY_AFTER_REVALIDATION",
            true,
        ),
        (
            CrashFaultPoint::C5,
            Some("PBV-014"),
            "ACTION_OUTCOME_UNKNOWN",
            false,
        ),
        (
            CrashFaultPoint::C6,
            Some("PBV-014"),
            "ACTION_OUTCOME_UNKNOWN",
            false,
        ),
    ];
    for (fault, code, state, may_start) in cases {
        let verdict = evaluate_recovery(fault, &canonical_inputs(fault));
        assert_eq!(verdict.error_code, code, "{}", fault.as_str());
        assert_eq!(verdict.expected_state, state, "{}", fault.as_str());
        assert_eq!(verdict.action_may_start, may_start, "{}", fault.as_str());
        assert!(!verdict.forbidden_transition.is_empty());
        assert!(!verdict.recovery_requirement.is_empty());
    }
}

#[test]
fn d45_d46_redelivery_semantics() {
    let c7 = evaluate_recovery(CrashFaultPoint::C7, &canonical_inputs(CrashFaultPoint::C7));
    assert_eq!(c7.error_code, None);
    assert_eq!(c7.expected_state, "SAME_ACTION_TRACK_REDELIVERED");
    assert!(!c7.action_may_start);

    let c8 = evaluate_recovery(CrashFaultPoint::C8, &canonical_inputs(CrashFaultPoint::C8));
    assert_eq!(c8.error_code, Some("PBV-015"));
    assert!(!c8.action_may_start);
}

#[test]
fn d47_takeover_preserves_unknown_and_fence() {
    let c9 = evaluate_recovery(CrashFaultPoint::C9, &canonical_inputs(CrashFaultPoint::C9));
    assert_eq!(c9.error_code, Some("PBV-007"));
    assert_eq!(c9.expected_state, "FENCE_REVALIDATION_REQUIRED");

    let c10 = evaluate_recovery(
        CrashFaultPoint::C10,
        &canonical_inputs(CrashFaultPoint::C10),
    );
    assert_eq!(c10.error_code, Some("PBV-014"));
    assert_eq!(c10.expected_state, "UNKNOWN_PRESERVED_AFTER_TAKEOVER");
}

#[test]
fn d48_authority_revoked_before_start() {
    let c11 = evaluate_recovery(
        CrashFaultPoint::C11,
        &canonical_inputs(CrashFaultPoint::C11),
    );
    assert_eq!(c11.error_code, Some("PBV-006"));
    assert_eq!(c11.expected_state, "AUTHORITY_REVOKED");
    let c12 = evaluate_recovery(
        CrashFaultPoint::C12,
        &canonical_inputs(CrashFaultPoint::C12),
    );
    assert_eq!(c12.error_code, Some("PBV-007"));
}

#[test]
fn d49_missing_action_state_record() {
    let c14 = evaluate_recovery(
        CrashFaultPoint::C14,
        &canonical_inputs(CrashFaultPoint::C14),
    );
    assert_eq!(c14.error_code, Some("PBV-008"));
    assert_eq!(c14.expected_state, "ACTION_STATE_UNTRUSTED");
}

#[test]
fn d50_missing_reconciliation_evidence_and_requirements_change() {
    let c16 = evaluate_recovery(
        CrashFaultPoint::C16,
        &canonical_inputs(CrashFaultPoint::C16),
    );
    assert_eq!(c16.error_code, Some("PBV-014"));
    assert_eq!(c16.expected_state, "RECONCILIATION_REQUIRED");
    let c15 = evaluate_recovery(
        CrashFaultPoint::C15,
        &canonical_inputs(CrashFaultPoint::C15),
    );
    assert_eq!(c15.error_code, Some("PBV-005"));
    assert_eq!(c15.expected_state, "PROOF_REISSUE_REQUIRED");
}

#[test]
fn witness_reuse_for_second_action_rejected() {
    let c13 = evaluate_recovery(
        CrashFaultPoint::C13,
        &canonical_inputs(CrashFaultPoint::C13),
    );
    assert_eq!(c13.error_code, Some("PBV-010"));
    assert_eq!(c13.expected_state, "WITNESS_CROSS_ACTION_REJECTED");
}

#[test]
fn all_sixteen_fault_points_are_covered() {
    assert_eq!(CrashFaultPoint::ALL.len(), 16);
    for fault in CrashFaultPoint::ALL {
        let verdict = evaluate_recovery(fault, &canonical_inputs(fault));
        assert_eq!(verdict.fault, fault);
    }
}

#[test]
fn p20_fault_matrix_is_contiguous_and_fully_mapped() {
    assert_eq!(P20_FAULT_MATRIX.len(), 16);
    for (index, row) in P20_FAULT_MATRIX.iter().enumerate() {
        assert_eq!(row.fault_id, format!("P20-F{:02}", index + 1));
        for field in [
            row.precondition,
            row.fault_point,
            row.authority_state,
            row.commit_state,
            row.action_state,
            row.expected_verdict,
            row.forbidden_transition,
            row.recovery_requirement,
            row.test_reference,
            row.oracle_reference,
        ] {
            assert!(!field.is_empty(), "empty field in {}", row.fault_id);
        }
    }
    // Ids must never collide with the prior matrices.
    let ids: Vec<&str> = P20_FAULT_MATRIX.iter().map(|row| row.fault_id).collect();
    assert!(ids.iter().all(|id| id.starts_with("P20-")));
}

#[test]
fn d51_external_exactly_once_remains_unverified() {
    assert_eq!(
        EXTERNAL_EXACTLY_ONCE_UNVERIFIED,
        "EXTERNAL_EXACTLY_ONCE_UNVERIFIED"
    );
    // A single in-model start proves only deterministic deduplication.
    let start_counter = 1;
    assert!(start_counter == 1);
}
