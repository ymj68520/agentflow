//! Crash-gap matrix and recovery capsule (v6 §22.10, §24.13; SPEC P8 §13).
//! Each row records committed evidence, possible external reality,
//! allowed/forbidden next actions and the governing invariant. The
//! [`RecoveryCapsule`] evaluates a concrete crashed state against the same
//! rules — there is no universal exactly-once.

use crate::receipt::ObservedReality;

/// The 18 crash points (numbering matches SPEC P8 §13; 8 is skipped in the
/// task list and reserved).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashPoint {
    P1BeforeIntent,
    P2IntentUnauthorized,
    P3GrantedNotDispatched,
    P4DispatchRecordUncommitted,
    P5RecordCommittedProviderNotCalled,
    P6ProviderExecutedResponseLost,
    P7ExecutedReceiptNotPersisted,
    P8ReceiptCommittedOutcomeUnconfirmed,
    P9GrantRevokedOldWorker,
    P10LeaseExpiredLateReceipt,
    P11DuplicateDispatch,
    P12ProviderUnknown,
    P13ReconcileStillUnknown,
    P14ReconcileNotApplied,
    P15ReconcileApplied,
    P16PartialApplied,
    P17CrashDuringCompensation,
    P18ConflictingReceipts,
}

/// Concrete crashed state fed to the decision engine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct RecoveryCapsule {
    pub intent_exists: bool,
    pub grant_issued: bool,
    pub grant_revoked: bool,
    pub dispatch_committed: bool,
    pub provider_called: bool,
    pub receipt_persisted: bool,
    pub outcome_confirmed: bool,
    pub observed: Option<ObservedReality>,
    pub lease_active: bool,
    pub conflicting: bool,
}

/// What recovery may and may not do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryAction {
    pub allowed: &'static [&'static str],
    pub forbidden: &'static [&'static str],
    pub invariant: &'static str,
}

/// One documented matrix row.
#[derive(Debug)]
pub struct CrashMatrixRow {
    pub point: CrashPoint,
    pub committed_evidence: &'static str,
    pub possible_external_reality: &'static str,
    pub action: RecoveryAction,
}

impl RecoveryCapsule {
    /// Evaluates the crashed state into allowed/forbidden recovery actions.
    /// Conservative: whenever the provider may have executed without a
    /// receipt, blind retry is forbidden until reconciliation.
    #[must_use]
    pub fn decide(&self) -> RecoveryAction {
        if self.conflicting {
            return RecoveryAction {
                allowed: &[
                    "aggregate CONFLICTING_EVIDENCE",
                    "quarantine both receipts",
                    "reconcile",
                ],
                forbidden: &[
                    "overwrite either receipt",
                    "retry as new effect",
                    "pick latest",
                ],
                invariant: "receipts are immutable; conflict is aggregate-only",
            };
        }
        if self.grant_revoked || !self.lease_active {
            if self.provider_called || self.receipt_persisted {
                return RecoveryAction {
                    allowed: &["record late trusted evidence in quarantine", "reconcile"],
                    forbidden: &[
                        "dispatch under the old grant/lease",
                        "overwrite the outcome",
                    ],
                    invariant: "stale lease outcome is refused; trusted evidence is retained",
                };
            }
            return RecoveryAction {
                allowed: &["re-authorize under the current generation"],
                forbidden: &["use the revoked grant", "reuse the stale lease"],
                invariant: "revocation is immediate",
            };
        }
        match self.observed {
            Some(ObservedReality::StillUnknown) => RecoveryAction {
                allowed: &["continue reconciliation", "hold budget reservation"],
                forbidden: &["blind retry", "treat as NOT_APPLIED", "settle budget"],
                invariant: "UNKNOWN != NOT_APPLIED; unsafe retry blocked",
            },
            Some(ObservedReality::NotApplied) => RecoveryAction {
                allowed: &["retry with a fresh dispatch", "release held budget"],
                forbidden: &["synthetic APPLIED receipt"],
                invariant: "only proven NOT_APPLIED permits retry",
            },
            Some(ObservedReality::Applied) => RecoveryAction {
                allowed: &[
                    "reuse the idempotency key",
                    "persist receipt",
                    "continue workflow",
                ],
                forbidden: &["re-execute the non-idempotent effect"],
                invariant: "APPLIED is never blindly redone",
            },
            Some(ObservedReality::PartiallyApplied) => RecoveryAction {
                allowed: &["defined repair/compensation", "manual recovery"],
                forbidden: &["report full success", "pretend nothing happened"],
                invariant: "PARTIAL is neither success nor not-applied",
            },
            None => self.decide_without_observation(),
        }
    }

    fn decide_without_observation(&self) -> RecoveryAction {
        if self.receipt_persisted {
            RecoveryAction {
                allowed: &["confirm workflow outcome", "settle budget from receipt"],
                forbidden: &["re-dispatch"],
                invariant: "receipt is the external-reality anchor",
            }
        } else if self.provider_called {
            RecoveryAction {
                allowed: &[
                    "reconcile under a controlled intent",
                    "query idempotency key",
                ],
                forbidden: &["blind retry", "assume NOT_APPLIED"],
                invariant: "record-before-call gap: the effect may have happened",
            }
        } else if self.dispatch_committed {
            RecoveryAction {
                allowed: &["idempotent dispatch under the same key"],
                forbidden: &["dispatch a new non-idempotent effect"],
                invariant: "record committed but provider never called",
            }
        } else if self.grant_issued {
            RecoveryAction {
                allowed: &["dispatch or revoke the unused grant"],
                forbidden: &["count as executed"],
                invariant: "a grant is not an effect",
            }
        } else {
            RecoveryAction {
                allowed: &["restart authorization", "discard partial request"],
                forbidden: &["dispatch without a grant"],
                invariant: "intent/grant are the authorization precondition",
            }
        }
    }
}

/// The full 18-point matrix (documented, executable via [`point_capsule`]).
#[must_use]
pub fn matrix() -> [CrashMatrixRow; 18] {
    [
        row(
            CrashPoint::P1BeforeIntent,
            "none",
            "nothing happened",
            &["rebuild request"],
            &["dispatch"],
            "no intent, no effect",
        ),
        row(
            CrashPoint::P2IntentUnauthorized,
            "intent only",
            "nothing executed",
            &["satisfy obligation or abandon"],
            &["grant via bypass"],
            "denial is not failure-as-success",
        ),
        row(
            CrashPoint::P3GrantedNotDispatched,
            "grant",
            "nothing executed",
            &["dispatch or revoke"],
            &["count as effect"],
            "grant != execution",
        ),
        row(
            CrashPoint::P4DispatchRecordUncommitted,
            "staged record",
            "provider not called",
            &["re-stage transaction"],
            &["provider call"],
            "committed record precedes the call",
        ),
        row(
            CrashPoint::P5RecordCommittedProviderNotCalled,
            "committed record",
            "may have been about to happen",
            &["idempotent dispatch", "reconcile"],
            &["blind duplicate without key"],
            "the same key is safe to reuse",
        ),
        row(
            CrashPoint::P6ProviderExecutedResponseLost,
            "record + execution",
            "APPLIED possible",
            &["reconcile", "query key"],
            &["blind retry"],
            "worker lost != effect didn't happen",
        ),
        row(
            CrashPoint::P7ExecutedReceiptNotPersisted,
            "record + execution",
            "APPLIED possible",
            &["reconcile", "persist late receipt"],
            &["blind retry", "assume NOT_APPLIED"],
            "receipt gap is UNKNOWN",
        ),
        row(
            CrashPoint::P8ReceiptCommittedOutcomeUnconfirmed,
            "receipt",
            "reality known",
            &["confirm outcome"],
            &["change receipt"],
            "receipt != TaskOutcome",
        ),
        row(
            CrashPoint::P9GrantRevokedOldWorker,
            "old grant",
            "maybe executed",
            &["quarantine late evidence", "reconcile"],
            &["old-generation dispatch"],
            "revocation is immediate",
        ),
        row(
            CrashPoint::P10LeaseExpiredLateReceipt,
            "receipt evidence",
            "reality known",
            &["late trusted quarantine"],
            &["overwrite outcome", "drop evidence"],
            "evidence survives the lease",
        ),
        row(
            CrashPoint::P11DuplicateDispatch,
            "record + key",
            "idempotent dedup",
            &["return prior reality"],
            &["second execution"],
            "one key, one execution",
        ),
        row(
            CrashPoint::P12ProviderUnknown,
            "record",
            "UNKNOWN",
            &["reconcile"],
            &["blind retry"],
            "UNKNOWN blocks",
        ),
        row(
            CrashPoint::P13ReconcileStillUnknown,
            "reconcile query",
            "STILL_UNKNOWN",
            &["keep blocking", "hold budget"],
            &["blind retry", "retry as new effect"],
            "STILL_UNKNOWN keeps recovery blocked",
        ),
        row(
            CrashPoint::P14ReconcileNotApplied,
            "resolution",
            "NOT_APPLIED",
            &["safe retry", "release budget"],
            &["fabricate receipt"],
            "proven not-applied is the only retry basis",
        ),
        row(
            CrashPoint::P15ReconcileApplied,
            "resolution",
            "APPLIED",
            &["reuse key", "continue"],
            &["re-execute"],
            "applied is not redone",
        ),
        row(
            CrashPoint::P16PartialApplied,
            "resolution",
            "PARTIAL",
            &["defined recovery"],
            &["report success/full-none"],
            "partial needs recovery",
        ),
        row(
            CrashPoint::P17CrashDuringCompensation,
            "compensation dispatch",
            "counter-effect unknown",
            &["reconcile compensation idempotency key"],
            &["chain another compensation blindly"],
            "compensation is itself an effect",
        ),
        row(
            CrashPoint::P18ConflictingReceipts,
            "two receipts",
            "conflicting reality",
            &["aggregate conflict", "manual/defined resolution"],
            &["choose one silently"],
            "CONFLICTING_EVIDENCE is aggregate-only",
        ),
    ]
}

#[allow(clippy::needless_pass_by_value)]
fn row(
    point: CrashPoint,
    committed_evidence: &'static str,
    possible_external_reality: &'static str,
    allowed: &'static [&'static str],
    forbidden: &'static [&'static str],
    invariant: &'static str,
) -> CrashMatrixRow {
    CrashMatrixRow {
        point,
        committed_evidence,
        possible_external_reality,
        action: RecoveryAction {
            allowed,
            forbidden,
            invariant,
        },
    }
}
