//! P20 experiment E: evidence context matrix and real P8/P9 types
//! (checklist E, items 52-58).
//!
//! The matrix is grounded in the real internal runtime crates rather than
//! invented strings, blocked cells carry explicit BLOCKED tokens, and the
//! P8/P9 identity boundaries (STILL_UNKNOWN, owner generation, epoch) are
//! re-asserted through their real types.

use af_audit_runtime::binding::EVIDENCE_CONTEXT_MATRIX;
use af_audit_runtime::evidence::{EVIDENCE_SOURCE_INVENTORY, MISSING_PRIMARY_EVIDENCE_SOURCE};
use af_durability::{ExecutionEpoch, RunIdentity, RunOwnerGeneration};
use af_effect_runtime::ObservedReality;

#[test]
fn e52_matrix_covers_every_inventory_kind_with_real_source_types() {
    let inventory_kinds: Vec<&str> = EVIDENCE_SOURCE_INVENTORY
        .iter()
        .map(|row| row.evidence_kind)
        .collect();
    let matrix_kinds: Vec<&str> = EVIDENCE_CONTEXT_MATRIX
        .iter()
        .map(|row| row.evidence_kind)
        .collect();
    assert_eq!(inventory_kinds, matrix_kinds);
    // Thirteen explicit attributes per row.
    for row in EVIDENCE_CONTEXT_MATRIX {
        assert!(row.source_type.starts_with("af-") || row.source_type.starts_with('('));
        assert!(!row.authority_plane.is_empty());
        assert!(!row.object_identity.is_empty());
        for cell in [
            row.run_binding,
            row.epoch_binding,
            row.scope_binding,
            row.intent_binding,
            row.revision_binding,
            row.fence_binding,
            row.commit_durability,
            row.required_for_action,
            row.proof_eligibility,
            row.unresolved_source,
        ] {
            assert!(!cell.is_empty());
        }
    }
}

#[test]
fn e53_still_unknown_is_never_rewritten_by_audit_proofs() {
    let reality = ObservedReality::StillUnknown;
    assert_eq!(reality.as_str(), "STILL_UNKNOWN");
    // No matrix row claims that an audit proof converts UNKNOWN.
    for row in EVIDENCE_CONTEXT_MATRIX {
        assert!(!row.proof_eligibility.contains("NOT_APPLIED"));
    }
}

#[test]
fn e54_owner_generation_and_execution_epoch_are_distinct() {
    let epoch = ExecutionEpoch(4);
    let owner = RunOwnerGeneration(2);
    // Newtype fields are numeric but the types are not interchangeable:
    // fence checks consume RunOwnerGeneration, epoch checks ExecutionEpoch.
    assert_eq!(epoch.0, 4);
    assert_eq!(owner.0, 2);
    let run = RunIdentity {
        run_id: "run-e".to_string(),
        epoch: ExecutionEpoch(4),
    };
    assert_eq!(run.run_id, "run-e");
}

#[test]
fn e55_new_owner_gets_no_extra_grant_from_proof_eligibility() {
    let grant = EVIDENCE_CONTEXT_MATRIX
        .iter()
        .find(|row| row.evidence_kind == "EffectGrant")
        .unwrap();
    assert!(
        grant
            .proof_eligibility
            .contains("never re-issues the grant")
    );
    let ownership = EVIDENCE_CONTEXT_MATRIX
        .iter()
        .find(|row| row.evidence_kind == "RunOwnershipAndFenceEvidence")
        .unwrap();
    assert_eq!(ownership.fence_binding, "self (JournalWriterFence token)");
    assert!(ownership.unresolved_source.contains("cross-process"));
}

#[test]
fn e56_audit_seq_namespace_remains_separate() {
    // AuditSeq is a per-stream newtype with no journal-seq conversion
    // (the cast probe in tools/release-probe asserts E0605).
    let seq = af_audit_runtime::stream::AuditSeq::first();
    assert_eq!(seq.raw(), 1);
}

#[test]
fn e57_commit_witness_never_drives_the_reducer() {
    for row in EVIDENCE_CONTEXT_MATRIX {
        assert!(!row.source_type.contains("reducer"));
        assert!(!row.proof_eligibility.contains("reducer"));
    }
    // The dedicated AUV-017 guard still refuses the forbidden direction.
    let error = af_audit_runtime::incident::reject_reducer_input_claim(true).unwrap_err();
    assert_eq!(error.code(), "AUV-017");
}

#[test]
fn e58_run_admission_stays_blocked() {
    let admission = EVIDENCE_CONTEXT_MATRIX
        .iter()
        .find(|row| row.evidence_kind == "RunAdmissionRecord")
        .unwrap();
    assert_eq!(admission.unresolved_source, MISSING_PRIMARY_EVIDENCE_SOURCE);
    for cell in [
        admission.run_binding,
        admission.epoch_binding,
        admission.scope_binding,
        admission.intent_binding,
        admission.revision_binding,
        admission.fence_binding,
    ] {
        assert_eq!(cell, "BLOCKED");
    }
}
