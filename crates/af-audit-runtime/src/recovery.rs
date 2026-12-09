//! Deterministic crash recovery model and the P20 fault matrix.
//!
//! The sixteen [`CrashFaultPoint`] scenarios (task §7.2) span the whole
//! window from recorder availability to post-outcome ACK loss and owner
//! takeover. Every verdict is derived from explicit in-process state: no
//! network, sleep, random race or external effect is involved. The
//! separate [`P20_FAULT_MATRIX`] keeps the eleven-attribute rows required
//! by task §17 and never reuses P18 `F01-F18` or P19 `P19-F01..F16` ids.

use crate::binding::ProofBindingError;

/// The sixteen deterministic crash/redelivery fault points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashFaultPoint {
    /// Recorder available, append not yet attempted.
    C1,
    /// Append accepted, not yet committed.
    C2,
    /// Commit completed, commit ACK lost.
    C3,
    /// Commit ACK received, action not started.
    C4,
    /// Action started, outcome not returned.
    C5,
    /// External effect may have happened, outcome ACK lost.
    C6,
    /// Redelivery: same action id, new delivery id.
    C7,
    /// Same action id, different intent material.
    C8,
    /// Owner takeover after the commit, before action start.
    C9,
    /// Owner takeover while the action is UNKNOWN.
    C10,
    /// Authority revoked between commit and action start.
    C11,
    /// Stale owner attempts to continue the action.
    C12,
    /// One audit witness presented for a second action.
    C13,
    /// Recovery lacks a trusted action state record.
    C14,
    /// Old commit exists but current operation requirements changed.
    C15,
    /// Reconciliation evidence is insufficient.
    C16,
}

impl CrashFaultPoint {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            CrashFaultPoint::C1 => "C1_RECORDER_AVAILABLE_NO_APPEND",
            CrashFaultPoint::C2 => "C2_APPEND_ACCEPTED_NO_COMMIT",
            CrashFaultPoint::C3 => "C3_COMMITTED_ACK_LOST",
            CrashFaultPoint::C4 => "C4_ACK_RECEIVED_NOT_STARTED",
            CrashFaultPoint::C5 => "C5_STARTED_OUTCOME_PENDING",
            CrashFaultPoint::C6 => "C6_OUTCOME_ACK_LOST",
            CrashFaultPoint::C7 => "C7_REDELIVERY_SAME_ACTION",
            CrashFaultPoint::C8 => "C8_REDELIVERY_CONFLICTING_INTENT",
            CrashFaultPoint::C9 => "C9_TAKEOVER_AFTER_COMMIT",
            CrashFaultPoint::C10 => "C10_TAKEOVER_DURING_UNKNOWN",
            CrashFaultPoint::C11 => "C11_AUTHORITY_REVOKED_BEFORE_START",
            CrashFaultPoint::C12 => "C12_STALE_OWNER_CONTINUES",
            CrashFaultPoint::C13 => "C13_WITNESS_REUSED_FOR_SECOND_ACTION",
            CrashFaultPoint::C14 => "C14_MISSING_ACTION_STATE_RECORD",
            CrashFaultPoint::C15 => "C15_REQUIREMENTS_CHANGED",
            CrashFaultPoint::C16 => "C16_RECONCILIATION_EVIDENCE_INSUFFICIENT",
        }
    }

    /// All sixteen points in declaration order.
    pub const ALL: [CrashFaultPoint; 16] = [
        CrashFaultPoint::C1,
        CrashFaultPoint::C2,
        CrashFaultPoint::C3,
        CrashFaultPoint::C4,
        CrashFaultPoint::C5,
        CrashFaultPoint::C6,
        CrashFaultPoint::C7,
        CrashFaultPoint::C8,
        CrashFaultPoint::C9,
        CrashFaultPoint::C10,
        CrashFaultPoint::C11,
        CrashFaultPoint::C12,
        CrashFaultPoint::C13,
        CrashFaultPoint::C14,
        CrashFaultPoint::C15,
        CrashFaultPoint::C16,
    ];
}

/// Explicit deterministic inputs for a recovery evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct RecoveryInputs {
    /// An append was accepted.
    pub append_accepted: bool,
    /// The commit landed in the model.
    pub model_committed: bool,
    /// The commit ACK was delivered.
    pub commit_ack_delivered: bool,
    /// The action invocation started.
    pub action_started: bool,
    /// An outcome was observed.
    pub outcome_observed: bool,
    /// Redelivery uses the same intent material.
    pub same_intent_material: bool,
    /// The owner generation changed.
    pub owner_generation_changed: bool,
    /// The authority was revoked after the commit.
    pub authority_revoked: bool,
    /// A trusted action state record exists.
    pub action_state_record_present: bool,
    /// Reconciliation evidence is sufficient.
    pub reconciliation_evidence: bool,
    /// Operation requirements changed since the commit.
    pub requirements_changed: bool,
    /// The witness is presented for the same action.
    pub witness_for_same_action: bool,
}

/// The deterministic recovery verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryVerdict {
    /// Fault point under evaluation.
    pub fault: CrashFaultPoint,
    /// Whether the action may (re)start under the model.
    pub action_may_start: bool,
    /// Stable error code when the path is blocked, empty otherwise.
    pub error_code: Option<&'static str>,
    /// Expected action/audit state token.
    pub expected_state: &'static str,
    /// Forbidden transition.
    pub forbidden_transition: &'static str,
    /// Required recovery action.
    pub recovery_requirement: &'static str,
}

/// Canonical inputs matching each fault point's scenario.
#[must_use]
pub fn canonical_inputs(fault: CrashFaultPoint) -> RecoveryInputs {
    match fault {
        CrashFaultPoint::C1 => RecoveryInputs {
            ..Default::default()
        },
        CrashFaultPoint::C2 => RecoveryInputs {
            append_accepted: true,
            ..Default::default()
        },
        CrashFaultPoint::C3 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            ..Default::default()
        },
        CrashFaultPoint::C4 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            commit_ack_delivered: true,
            action_state_record_present: true,
            ..Default::default()
        },
        CrashFaultPoint::C5 | CrashFaultPoint::C6 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            commit_ack_delivered: true,
            action_started: true,
            action_state_record_present: true,
            ..Default::default()
        },
        CrashFaultPoint::C7 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            commit_ack_delivered: true,
            same_intent_material: true,
            action_state_record_present: true,
            witness_for_same_action: true,
            ..Default::default()
        },
        CrashFaultPoint::C8 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            same_intent_material: false,
            ..Default::default()
        },
        CrashFaultPoint::C9 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            commit_ack_delivered: true,
            owner_generation_changed: true,
            action_state_record_present: true,
            same_intent_material: true,
            ..Default::default()
        },
        CrashFaultPoint::C10 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            action_started: true,
            owner_generation_changed: true,
            action_state_record_present: true,
            ..Default::default()
        },
        CrashFaultPoint::C11 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            commit_ack_delivered: true,
            authority_revoked: true,
            action_state_record_present: true,
            ..Default::default()
        },
        CrashFaultPoint::C12 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            owner_generation_changed: true,
            action_state_record_present: true,
            ..Default::default()
        },
        CrashFaultPoint::C13 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            witness_for_same_action: false,
            ..Default::default()
        },
        CrashFaultPoint::C14 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            action_state_record_present: false,
            ..Default::default()
        },
        CrashFaultPoint::C15 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            requirements_changed: true,
            ..Default::default()
        },
        CrashFaultPoint::C16 => RecoveryInputs {
            append_accepted: true,
            model_committed: true,
            action_started: true,
            reconciliation_evidence: false,
            action_state_record_present: true,
            ..Default::default()
        },
    }
}

/// Evaluates one deterministic recovery scenario.
#[must_use]
pub fn evaluate_recovery(fault: CrashFaultPoint, inputs: &RecoveryInputs) -> RecoveryVerdict {
    use ProofBindingError as E;
    let blocked = |code: &'static str,
                   state: &'static str,
                   forbidden: &'static str,
                   requirement: &'static str| RecoveryVerdict {
        fault,
        action_may_start: false,
        error_code: Some(code),
        expected_state: state,
        forbidden_transition: forbidden,
        recovery_requirement: requirement,
    };
    let proceed =
        |state: &'static str, forbidden: &'static str, requirement: &'static str| RecoveryVerdict {
            fault,
            action_may_start: true,
            error_code: None,
            expected_state: state,
            forbidden_transition: forbidden,
            recovery_requirement: requirement,
        };
    let informational =
        |state: &'static str, forbidden: &'static str, requirement: &'static str| RecoveryVerdict {
            fault,
            action_may_start: false,
            error_code: None,
            expected_state: state,
            forbidden_transition: forbidden,
            recovery_requirement: requirement,
        };
    match fault {
        CrashFaultPoint::C1 => blocked(
            E::CommitWitnessMissing {
                detail: String::new(),
            }
            .code(),
            "AUDIT_COMMIT_REQUIRED",
            "action starts before any append",
            "append, commit and witness the audit record first",
        ),
        CrashFaultPoint::C2 => blocked(
            E::RecorderAvailableMasqueradesCommit {
                detail: String::new(),
            }
            .code(),
            "AUDIT_APPEND_ACCEPTED_STAGED",
            "staged append treated as committed",
            "complete the model commit before action start",
        ),
        CrashFaultPoint::C3 => informational(
            "COMMIT_LOST_ACK",
            "second commit or second action execution",
            "redeliver with the same action id; idempotent query of state",
        ),
        CrashFaultPoint::C4 => {
            if inputs.model_committed && inputs.commit_ack_delivered {
                proceed(
                    "ACTION_READY_AFTER_REVALIDATION",
                    "start without revalidating authority",
                    "revalidate proof/fence, then start exactly once",
                )
            } else {
                blocked(
                    E::CommitWitnessMissing {
                        detail: String::new(),
                    }
                    .code(),
                    "AUDIT_COMMIT_REQUIRED",
                    "start without a committed witness",
                    "complete the commit path",
                )
            }
        }
        CrashFaultPoint::C5 | CrashFaultPoint::C6 => blocked(
            E::UnknownAutoRetried {
                detail: String::new(),
            }
            .code(),
            "ACTION_OUTCOME_UNKNOWN",
            "blind retry or UNKNOWN -> NOT_APPLIED",
            "wait for independent reconciliation evidence",
        ),
        CrashFaultPoint::C7 => informational(
            "SAME_ACTION_TRACK_REDELIVERED",
            "new logical action or second start",
            "reuse the action track; verify state with the same action id",
        ),
        CrashFaultPoint::C8 => blocked(
            E::ConflictingRedelivery {
                detail: String::new(),
            }
            .code(),
            "REDELIVERY_REJECTED",
            "different intent material reuses the action id",
            "reject; require a new action id for different intent",
        ),
        CrashFaultPoint::C9 | CrashFaultPoint::C12 => blocked(
            E::StaleFence {
                detail: String::new(),
            }
            .code(),
            "FENCE_REVALIDATION_REQUIRED",
            "old owner proof reused after takeover",
            "re-issue proof and witness under the new owner generation",
        ),
        CrashFaultPoint::C10 => blocked(
            E::UnknownAutoRetried {
                detail: String::new(),
            }
            .code(),
            "UNKNOWN_PRESERVED_AFTER_TAKEOVER",
            "takeover clears UNKNOWN or grants an effect",
            "new owner reconciles with the same evidence rules",
        ),
        CrashFaultPoint::C11 => blocked(
            E::StaleAuthorityRevision {
                detail: String::new(),
            }
            .code(),
            "AUTHORITY_REVOKED",
            "start under revoked authority",
            "re-resolve current authority; fail closed otherwise",
        ),
        CrashFaultPoint::C13 => blocked(
            E::WitnessActionMismatch {
                detail: String::new(),
            }
            .code(),
            "WITNESS_CROSS_ACTION_REJECTED",
            "one commit witness authorizes a second action",
            "issue a witness bound to the new action's own commit",
        ),
        CrashFaultPoint::C14 => blocked(
            E::CommitWitnessMissing {
                detail: String::new(),
            }
            .code(),
            "ACTION_STATE_UNTRUSTED",
            "re-execute without a trusted action state record",
            "rebuild state from durable audit facts or reconcile",
        ),
        CrashFaultPoint::C15 => blocked(
            E::ProofScopeIntentMismatch {
                detail: String::new(),
            }
            .code(),
            "PROOF_REISSUE_REQUIRED",
            "old proof reused after requirements changed",
            "re-issue an action-bound proof against current requirements",
        ),
        CrashFaultPoint::C16 => blocked(
            E::UnknownAutoRetried {
                detail: String::new(),
            }
            .code(),
            "RECONCILIATION_REQUIRED",
            "UNKNOWN closed without reconciliation evidence",
            "gather sufficient reconciliation evidence; never infer NOT_APPLIED",
        ),
    }
}

// ---------------------------------------------------------------------------
// P20 fault matrix (task §17): new ids, eleven attributes
// ---------------------------------------------------------------------------

/// One P20 fault-matrix row.
#[derive(Debug, Clone, Copy)]
pub struct P20FaultRow {
    /// Fault id `P20-F01` style.
    pub fault_id: &'static str,
    /// Precondition.
    pub precondition: &'static str,
    /// Fault point.
    pub fault_point: &'static str,
    /// Authority state at the fault.
    pub authority_state: &'static str,
    /// Commit state at the fault.
    pub commit_state: &'static str,
    /// Protected action state.
    pub action_state: &'static str,
    /// Expected verdict token.
    pub expected_verdict: &'static str,
    /// Forbidden transition.
    pub forbidden_transition: &'static str,
    /// Required recovery action.
    pub recovery_requirement: &'static str,
    /// Test that pins the row.
    pub test_reference: &'static str,
    /// Oracle case that pins the row.
    pub oracle_reference: &'static str,
}

/// The P20 fault matrix. Every row is a deterministic in-process scenario.
pub const P20_FAULT_MATRIX: &[P20FaultRow] = &[
    P20FaultRow {
        fault_id: "P20-F01",
        precondition: "proof issued for action A",
        fault_point: "admission of action B",
        authority_state: "valid for A only",
        commit_state: "n/a",
        action_state: "not started",
        expected_verdict: "PBV-003",
        forbidden_transition: "proof A authorizes action B",
        recovery_requirement: "issue a proof bound to action B",
        test_reference: "proof_binding::cross_action_rejected",
        oracle_reference: "AUTH-03",
    },
    P20FaultRow {
        fault_id: "P20-F02",
        precondition: "proof bound to run A",
        fault_point: "presentation to run B",
        authority_state: "run mismatch",
        commit_state: "n/a",
        action_state: "blocked",
        expected_verdict: "PBV-004",
        forbidden_transition: "cross-run proof reuse",
        recovery_requirement: "re-resolve in the target run",
        test_reference: "proof_binding::cross_run_rejected",
        oracle_reference: "AUTH-04",
    },
    P20FaultRow {
        fault_id: "P20-F03",
        precondition: "proof bound to epoch N",
        fault_point: "presentation at epoch N+1",
        authority_state: "epoch mismatch",
        commit_state: "n/a",
        action_state: "blocked",
        expected_verdict: "PBV-004",
        forbidden_transition: "cross-epoch proof reuse",
        recovery_requirement: "re-issue against the current epoch",
        test_reference: "proof_binding::cross_epoch_rejected",
        oracle_reference: "AUTH-05",
    },
    P20FaultRow {
        fault_id: "P20-F04",
        precondition: "READ-scoped proof",
        fault_point: "WRITE action admission",
        authority_state: "scope mismatch",
        commit_state: "n/a",
        action_state: "blocked",
        expected_verdict: "PBV-005",
        forbidden_transition: "scope expansion via proof reuse",
        recovery_requirement: "obtain a WRITE-scoped proof",
        test_reference: "proof_binding::cross_scope_rejected",
        oracle_reference: "AUTH-06",
    },
    P20FaultRow {
        fault_id: "P20-F05",
        precondition: "proof at authority revision R",
        fault_point: "action start after revision R+1",
        authority_state: "stale",
        commit_state: "committed",
        action_state: "blocked",
        expected_verdict: "PBV-006",
        forbidden_transition: "stale proof starts the action",
        recovery_requirement: "revalidate against the current revision",
        test_reference: "proof_binding::stale_revision_rejected",
        oracle_reference: "AUTH-08",
    },
    P20FaultRow {
        fault_id: "P20-F06",
        precondition: "caller-supplied witness candidate",
        fault_point: "commit fact lookup",
        authority_state: "n/a",
        commit_state: "no matching fact",
        action_state: "not started",
        expected_verdict: "PBV-009",
        forbidden_transition: "self-declared witness passes the gate",
        recovery_requirement: "witness must come from the test commit authority",
        test_reference: "commit_witness::forged_witness_rejected",
        oracle_reference: "WIT-07",
    },
    P20FaultRow {
        fault_id: "P20-F07",
        precondition: "append accepted, still staged",
        fault_point: "action gate",
        authority_state: "valid",
        commit_state: "AUDIT_APPEND_ACCEPTED",
        action_state: "blocked",
        expected_verdict: "PBV-011",
        forbidden_transition: "availability reported as commit",
        recovery_requirement: "finish the model commit",
        test_reference: "commit_witness::staged_append_not_committed",
        oracle_reference: "WIT-02",
    },
    P20FaultRow {
        fault_id: "P20-F08",
        precondition: "model commit done, ACK lost",
        fault_point: "redelivery",
        authority_state: "valid",
        commit_state: "single commit fact",
        action_state: "not confirmed",
        expected_verdict: "MODEL_ACTION_DEDUPLICATION_VERIFIED",
        forbidden_transition: "second commit or action start",
        recovery_requirement: "idempotent state query with the same action id",
        test_reference: "crash_recovery::c3_commit_ack_lost",
        oracle_reference: "CRASH-03",
    },
    P20FaultRow {
        fault_id: "P20-F09",
        precondition: "action start ACK lost",
        fault_point: "outcome observation",
        authority_state: "valid",
        commit_state: "committed",
        action_state: "ACTION_OUTCOME_UNKNOWN",
        expected_verdict: "PBV-014",
        forbidden_transition: "blind redispatch",
        recovery_requirement: "reconciliation before any retry",
        test_reference: "crash_recovery::c5_started_outcome_pending",
        oracle_reference: "CRASH-05",
    },
    P20FaultRow {
        fault_id: "P20-F10",
        precondition: "external effect uncertain",
        fault_point: "outcome ACK loss",
        authority_state: "valid",
        commit_state: "committed",
        action_state: "ACTION_OUTCOME_UNKNOWN",
        expected_verdict: "PBV-014",
        forbidden_transition: "UNKNOWN -> NOT_APPLIED",
        recovery_requirement: "independent reconciliation evidence",
        test_reference: "crash_recovery::c6_outcome_ack_lost",
        oracle_reference: "CRASH-06",
    },
    P20FaultRow {
        fault_id: "P20-F11",
        precondition: "owner generation advances",
        fault_point: "takeover resume",
        authority_state: "new generation",
        commit_state: "unchanged",
        action_state: "fence revalidation required",
        expected_verdict: "PBV-007",
        forbidden_transition: "old fence proof stays valid",
        recovery_requirement: "re-issue proof/witness under the new generation",
        test_reference: "crash_recovery::c9_takeover_after_commit",
        oracle_reference: "CRASH-09",
    },
    P20FaultRow {
        fault_id: "P20-F12",
        precondition: "policy/grant revocation between commit and start",
        fault_point: "action start revalidation",
        authority_state: "revoked",
        commit_state: "committed",
        action_state: "blocked",
        expected_verdict: "PBV-006",
        forbidden_transition: "revoked authority starts the action",
        recovery_requirement: "fail closed; re-resolve current authority",
        test_reference: "crash_recovery::c11_authority_revoked",
        oracle_reference: "CRASH-11",
    },
    P20FaultRow {
        fault_id: "P20-F13",
        precondition: "trusted-head reference available",
        fault_point: "action admission",
        authority_state: "n/a",
        commit_state: "history pin only",
        action_state: "blocked",
        expected_verdict: "PBV-019",
        forbidden_transition: "head reference used as commit witness",
        recovery_requirement: "use an action-bound commit witness",
        test_reference: "proof_trust::head_cannot_replace_witness",
        oracle_reference: "TRUST-04",
    },
    P20FaultRow {
        fault_id: "P20-F14",
        precondition: "place-hold proof issued",
        fault_point: "release or second hold",
        authority_state: "operation-bound",
        commit_state: "n/a",
        action_state: "n/a",
        expected_verdict: "PBV-016",
        forbidden_transition: "hold proof crosses operation/hold/scope",
        recovery_requirement: "resolve a credential for the exact operation",
        test_reference: "hold_incident_binding::place_proof_not_release",
        oracle_reference: "HOLD-02",
    },
    P20FaultRow {
        fault_id: "P20-F15",
        precondition: "incident cause proof for incident A",
        fault_point: "cause verification of incident B",
        authority_state: "identity-bound",
        commit_state: "n/a",
        action_state: "halted",
        expected_verdict: "PBV-018",
        forbidden_transition: "generic authority verifies any cause",
        recovery_requirement: "bind the proof to the incident and evidence identity",
        test_reference: "hold_incident_binding::incident_cause_identity_bound",
        oracle_reference: "HOLD-05",
    },
    P20FaultRow {
        fault_id: "P20-F16",
        precondition: "in-model commit witness",
        fault_point: "production gate",
        authority_state: "test-only",
        commit_state: "TEST_COMMIT_WITNESSED",
        action_state: "blocked in production",
        expected_verdict: "PBV-012",
        forbidden_transition: "model commit reported as durable storage ACK",
        recovery_requirement: "real durable backend admission (not authorized in P20)",
        test_reference: "commit_witness::model_commit_not_durable",
        oracle_reference: "WIT-08",
    },
];
