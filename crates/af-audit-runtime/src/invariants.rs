//! Cross-plane invariants and the deterministic 18-row fault matrix.
//!
//! Every forbidden authority direction is represented by a guard function
//! and a matrix row. The matrix is test evidence, not a claim of
//! production-grade disaster recovery: all faults are deterministic
//! in-process injections with no sleep, network or random race.

use crate::AuditError;

/// One fault-matrix row (P18 task §16, nine attributes).
#[derive(Debug, Clone, Copy)]
pub struct FaultMatrixRow {
    /// Fault point id F01..F18.
    pub fault_point: &'static str,
    /// Primary evidence state at the fault.
    pub primary_evidence_state: &'static str,
    /// Audit state at the fault.
    pub audit_state: &'static str,
    /// Protected action state.
    pub protected_action_state: &'static str,
    /// Required recovery action.
    pub recovery_action: &'static str,
    /// Allowed behavior.
    pub allowed_behavior: &'static str,
    /// Forbidden behavior.
    pub forbidden_behavior: &'static str,
    /// Invariant asserted.
    pub invariant: &'static str,
    /// Test that pins the row.
    pub test_reference: &'static str,
}

/// The P18 audit fault matrix.
pub const FAULT_MATRIX: &[FaultMatrixRow] = &[
    FaultMatrixRow {
        fault_point: "F01",
        primary_evidence_state: "created",
        audit_state: "projection not yet attempted",
        protected_action_state: "not gated",
        recovery_action: "normal append via primary_evidence_sufficient",
        allowed_behavior: "later projection from existing evidence",
        forbidden_behavior: "evidence loss or narrative fabrication",
        invariant: "primary evidence precedes and outlives projection",
        test_reference: "crash_matrix::f01_evidence_created_before_projection",
    },
    FaultMatrixRow {
        fault_point: "F02",
        primary_evidence_state: "committed in model",
        audit_state: "append prepared, not committed",
        protected_action_state: "blocked on pre_action_durable",
        recovery_action: "retry append with idempotency key",
        allowed_behavior: "no audit record exists",
        forbidden_behavior: "protected action starts",
        invariant: "durable audit commit precedes privileged action",
        test_reference: "recorder_gate::crash_before_commit_blocks_action",
    },
    FaultMatrixRow {
        fault_point: "F03",
        primary_evidence_state: "committed in model",
        audit_state: "append committed",
        protected_action_state: "not started",
        recovery_action: "idempotent redelivery returns same seq",
        allowed_behavior: "single committed record",
        forbidden_behavior: "duplicate record or double action",
        invariant: "commit-then-stage ordering is append-only",
        test_reference: "crash_matrix::f03_commit_after_stage",
    },
    FaultMatrixRow {
        fault_point: "F04",
        primary_evidence_state: "committed in model",
        audit_state: "commit response lost",
        protected_action_state: "allowed once",
        recovery_action: "ACK redelivery; idempotent replay",
        allowed_behavior: "one action, one audit seq",
        forbidden_behavior: "uncontrolled repeated action",
        invariant: "ACK loss does not duplicate history",
        test_reference: "recorder_gate::commit_ack_loss_is_idempotent",
    },
    FaultMatrixRow {
        fault_point: "F05",
        primary_evidence_state: "committed in model",
        audit_state: "duplicate append request",
        protected_action_state: "n/a",
        recovery_action: "idempotency key returns existing record",
        allowed_behavior: "same record returned",
        forbidden_behavior: "second conflicting record",
        invariant: "duplicate append is a redelivery",
        test_reference: "audit_stream::duplicate_append_is_idempotent",
    },
    FaultMatrixRow {
        fault_point: "F06",
        primary_evidence_state: "committed in model",
        audit_state: "concurrent append attempts",
        protected_action_state: "n/a",
        recovery_action: "compare-and-set on expected head",
        allowed_behavior: "one winner, stale attempts rejected",
        forbidden_behavior: "forked chain",
        invariant: "staged CAS linearizes appends",
        test_reference: "audit_stream::stale_head_is_rejected",
    },
    FaultMatrixRow {
        fault_point: "F07",
        primary_evidence_state: "committed in model",
        audit_state: "stale head presented",
        protected_action_state: "n/a",
        recovery_action: "refresh head and retry",
        allowed_behavior: "AUV-005 rejection",
        forbidden_behavior: "overwriting newer records",
        invariant: "stale writers cannot replace the chain",
        test_reference: "audit_stream::stale_head_is_rejected",
    },
    FaultMatrixRow {
        fault_point: "F08",
        primary_evidence_state: "policy evaluated",
        audit_state: "recorder unavailable",
        protected_action_state: "zero actions",
        recovery_action: "operational fail-closed; retry when restored",
        allowed_behavior: "AUV-011, counter stays zero",
        forbidden_behavior: "confusing outage with policy denial",
        invariant: "UNAVAILABLE != DENIED",
        test_reference: "recorder_gate::unavailable_fails_closed",
    },
    FaultMatrixRow {
        fault_point: "F09",
        primary_evidence_state: "missing",
        audit_state: "no refs available",
        protected_action_state: "blocked",
        recovery_action: "block; do not synthesize",
        allowed_behavior: "AUV-002/AUV-013 typed block",
        forbidden_behavior: "audit narrative fills the gap",
        invariant: "missing evidence cannot be invented",
        test_reference: "evidence_boundary::missing_evidence_blocks",
    },
    FaultMatrixRow {
        fault_point: "F10",
        primary_evidence_state: "conflicting",
        audit_state: "projection conflict",
        protected_action_state: "n/a",
        recovery_action: "isolate or block the conflicting input",
        allowed_behavior: "idempotency material conflict error",
        forbidden_behavior: "last-write-wins merge",
        invariant: "conflicting evidence never merges silently",
        test_reference: "audit_stream::same_key_different_material_conflicts",
    },
    FaultMatrixRow {
        fault_point: "F11",
        primary_evidence_state: "preserved",
        audit_state: "repair interrupted",
        protected_action_state: "n/a",
        recovery_action: "restart repair with same backfill key",
        allowed_behavior: "idempotent retry appends once",
        forbidden_behavior: "historical seq rewrite",
        invariant: "repair is append-only",
        test_reference: "repair_retention::backfill_is_idempotent",
    },
    FaultMatrixRow {
        fault_point: "F12",
        primary_evidence_state: "preserved",
        audit_state: "repeated backfill",
        protected_action_state: "n/a",
        recovery_action: "idempotency returns existing backfill",
        allowed_behavior: "single backfill record",
        forbidden_behavior: "parallel repair histories",
        invariant: "no second conflicting history",
        test_reference: "repair_retention::backfill_is_idempotent",
    },
    FaultMatrixRow {
        fault_point: "F13",
        primary_evidence_state: "preserved",
        audit_state: "segment sealing in progress",
        protected_action_state: "n/a",
        recovery_action: "finish seal before publish",
        allowed_behavior: "sealed candidate only",
        forbidden_behavior: "partially sealed root published",
        invariant: "segment root covers a contiguous range",
        test_reference: "segment_seal::discontinuous_range_rejected",
    },
    FaultMatrixRow {
        fault_point: "F14",
        primary_evidence_state: "preserved",
        audit_state: "seal corrupted",
        protected_action_state: "n/a",
        recovery_action: "Merkle verification fails closed",
        allowed_behavior: "AUV-010 detection",
        forbidden_behavior: "trusting a bad root",
        invariant: "Merkle root and proof must verify",
        test_reference: "segment_seal::tampered_leaf_detected",
    },
    FaultMatrixRow {
        fault_point: "F15",
        primary_evidence_state: "preserved",
        audit_state: "no trusted anchor",
        protected_action_state: "n/a",
        recovery_action: "claim chain consistency only",
        allowed_behavior: "UNVERIFIED_WITHOUT_TRUSTED_ANCHOR boundary",
        forbidden_behavior: "TAMPER_PROOF / all-deletion claim",
        invariant: "integrity claims match evidence level",
        test_reference: "integrity_chain::truncation_needs_trusted_head",
    },
    FaultMatrixRow {
        fault_point: "F16",
        primary_evidence_state: "preserved",
        audit_state: "legal hold active",
        protected_action_state: "n/a",
        recovery_action: "block cleanup until independent release",
        allowed_behavior: "AUV-015 block",
        forbidden_behavior: "hold bypassed by projection rebuild",
        invariant: "legal hold is an independent authority",
        test_reference: "repair_retention::legal_hold_blocks_cleanup",
    },
    FaultMatrixRow {
        fault_point: "F17",
        primary_evidence_state: "insufficient",
        audit_state: "incident evidence gap",
        protected_action_state: "halted",
        recovery_action: "record uncertainty; investigate",
        allowed_behavior: "incident with insufficient=false cause",
        forbidden_behavior: "confirmed fabricated cause",
        invariant: "incidents need credible evidence",
        test_reference: "incident_classification::insufficient_evidence_kept_uncertain",
    },
    FaultMatrixRow {
        fault_point: "F18",
        primary_evidence_state: "preserved across takeover",
        audit_state: "projection in flight at takeover",
        protected_action_state: "n/a",
        recovery_action: "new owner verifies against existing evidence",
        allowed_behavior: "audit history unchanged",
        forbidden_behavior: "takeover rewriting audit or granting effects",
        invariant: "ownership change does not grant authority",
        test_reference: "cross_plane::takeover_preserves_audit_history",
    },
];

/// AUV-017/AUV-016 cross-plane guard bundle used by the spec validator.
///
/// # Errors
/// AUV-017 on reducer-input claims, AUV-016 on synthetic failure claims.
pub fn reject_cross_plane_authority(
    claims_reducer_input: bool,
    claims_synthetic_failure: bool,
    claims_grant_issuance: bool,
) -> Result<(), AuditError> {
    crate::incident::reject_reducer_input_claim(claims_reducer_input)?;
    crate::incident::reject_workflow_failure_synthesis(claims_synthetic_failure)?;
    if claims_grant_issuance {
        return Err(AuditError::AuditMasqueradesPrimaryEvidence {
            detail: "audit references cannot issue EffectGrants".to_string(),
        });
    }
    Ok(())
}

/// Compile-time-ish surface guard: the crate exposes no journal writer,
/// policy issuer or reducer entry point. The forbidden-direction constants
/// document the boundary for projections and tests.
pub const FORBIDDEN_DIRECTIONS: &[&str] = &[
    "Audit -> Reducer Semantic Input",
    "Audit -> Policy Authority Replacement",
    "Audit -> EffectGrant Issuer",
    "Audit -> Canonical Journal Writer",
];
