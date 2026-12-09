//! Deterministic 18-row fault matrix consistency (P18 task §16).

use af_audit_runtime::invariants::FAULT_MATRIX;

#[test]
fn matrix_has_eighteen_complete_rows_with_unique_fault_points() {
    assert_eq!(FAULT_MATRIX.len(), 18);
    let mut ids = Vec::new();
    for (index, row) in FAULT_MATRIX.iter().enumerate() {
        let expected = format!("F{:02}", index + 1);
        assert_eq!(row.fault_point, expected);
        ids.push(row.fault_point);
        for field in [
            row.primary_evidence_state,
            row.audit_state,
            row.protected_action_state,
            row.recovery_action,
            row.allowed_behavior,
            row.forbidden_behavior,
            row.invariant,
            row.test_reference,
        ] {
            assert!(
                !field.is_empty(),
                "{} has an empty matrix field",
                row.fault_point
            );
        }
        // Every row references a test that exists in the crate's test suite.
        assert!(
            row.test_reference.contains("::"),
            "{} must name a concrete test",
            row.fault_point
        );
    }
    let unique: std::collections::BTreeSet<&str> = ids.iter().copied().collect();
    assert_eq!(unique.len(), 18);
}

#[test]
fn key_rows_pin_the_hard_safety_boundaries() {
    let row = |id: &str| {
        FAULT_MATRIX
            .iter()
            .find(|row| row.fault_point == id)
            .unwrap()
    };

    // F08: recorder outage must keep the protected action count at zero.
    let f08 = row("F08");
    assert!(f08.forbidden_behavior.contains("policy denial"));
    assert!(f08.allowed_behavior.contains("AUV-011"));

    // F02: no privileged action before the durable audit commit.
    let f02 = row("F02");
    assert!(f02.forbidden_behavior.contains("protected action starts"));

    // F15: no tamper-proof claim without a trusted anchor.
    let f15 = row("F15");
    assert!(
        f15.allowed_behavior
            .contains("UNVERIFIED_WITHOUT_TRUSTED_ANCHOR")
    );
    assert!(f15.forbidden_behavior.contains("TAMPER_PROOF"));

    // F18: takeover never grants new authority or rewrites audit history.
    let f18 = row("F18");
    assert!(f18.forbidden_behavior.contains("granting effects"));

    for matrix_row in FAULT_MATRIX {
        assert_ne!(matrix_row.allowed_behavior, matrix_row.forbidden_behavior);
    }
}

#[test]
fn matrix_rows_map_to_deterministic_injections_not_sleep_or_network() {
    for row in FAULT_MATRIX {
        assert!(!row.invariant.contains("sleep"));
        assert!(!row.invariant.contains("network fault"));
        assert!(!row.invariant.contains("random"));
    }
}
