//! Audit recorder with the two v6 §24.20 write paths.
//!
//! - `primary_evidence_sufficient`: the primary security evidence already
//!   exists; the audit record is its history projection and may be repaired
//!   later if projection fails.
//! - `pre_action_durable`: privileged human actions with no equivalent
//!   evidence require a durable audit commit *before* the action; recorder
//!   unavailability fails closed **operationally** (AUV-011), which is a
//!   different failure from a policy denial (AUV-012).
//!
//! Durability here is a test-only in-memory witness; no production durable
//! recorder exists, so real `pre_action_durable` qualification stays blocked.

use crate::AuditError;
use crate::consumption::{
    ProtectedAppendRequest, ProtectedOperationContext, record_material_fingerprint,
};
use crate::evidence::PrimaryEvidenceRef;
use crate::protected_transaction::ProtectedAppendState;
use crate::stream::{
    AuditChainHead, AuditRecordCore, AuditStream, AuditStreamKey, ProtectedAppendPermit,
    ProtectedOperation,
};

/// The two recorder write paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecorderWritePath {
    /// Primary evidence already establishes the action's security truth.
    PrimaryEvidenceSufficient,
    /// Durable audit evidence must commit before the protected action.
    PreActionDurable,
}

impl RecorderWritePath {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            RecorderWritePath::PrimaryEvidenceSufficient => "primary_evidence_sufficient",
            RecorderWritePath::PreActionDurable => "pre_action_durable",
        }
    }
}

/// Deterministic crash injection points (P18 task §5.4/§9.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashPoint {
    /// Crash before the audit commit is recorded.
    BeforeCommit,
    /// Commit recorded, ACK not delivered.
    AfterCommitBeforeAck,
    /// ACK delivered; normal completion.
    AfterAck,
}

impl CrashPoint {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            CrashPoint::BeforeCommit => "CRASH_BEFORE_COMMIT",
            CrashPoint::AfterCommitBeforeAck => "CRASH_AFTER_COMMIT_BEFORE_ACK",
            CrashPoint::AfterAck => "CRASH_AFTER_ACK",
        }
    }
}

/// The policy gate outcome, kept separate from recorder availability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyGateDecision {
    /// The policy permits the action.
    Permit,
    /// The policy denies the action (an authorization failure).
    Deny,
}

/// One committed durable witness entry (test-only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableWitness {
    /// Idempotency key of the commit.
    pub idempotency_key: String,
    /// Record narrative category.
    pub narrative_category: String,
    /// Sequence within the stream.
    pub seq: u64,
}

/// All inputs for one pre-action-durable gate evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreActionRequest<'a> {
    /// Current chain head the caller holds.
    pub expected_head: Option<&'a AuditChainHead>,
    /// Internal writer label.
    pub writer_identity: &'a str,
    /// Protected action name.
    pub protected_action: &'a str,
    /// Idempotency key of the request.
    pub idempotency_key: &'a str,
    /// Policy gate outcome.
    pub policy: PolicyGateDecision,
    /// Primary evidence references attached to the audit commit.
    pub evidence_refs: Vec<PrimaryEvidenceRef>,
    /// Deterministic crash injection point.
    pub crash: CrashPoint,
}

/// The internal recorder. `available == false` models recorder outage without
/// touching the policy plane. P32: the recorder no longer owns a separate
/// consumption ledger; the protected pre-action commit runs through the
/// caller-supplied [`ProtectedAppendState`] aggregate so the audit record and
/// its consumption indexes share one state owner and one publication.
#[derive(Debug, Clone)]
pub struct AuditRecorder {
    available: bool,
    durable_witness: Vec<DurableWitness>,
    /// Count of protected actions actually allowed to start.
    protected_action_count: u64,
}

impl Default for AuditRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl AuditRecorder {
    /// Creates an available recorder.
    #[must_use]
    pub fn new() -> Self {
        Self {
            available: true,
            durable_witness: Vec::new(),
            protected_action_count: 0,
        }
    }

    /// Simulates recorder outage.
    pub fn take_offline(&mut self) {
        self.available = false;
    }

    /// Restores the recorder after outage.
    pub fn bring_online(&mut self) {
        self.available = true;
    }

    /// Whether the recorder is currently available.
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.available
    }

    /// Observed durable commits (test-only witness log).
    #[must_use]
    pub fn durable_witness(&self) -> &[DurableWitness] {
        &self.durable_witness
    }

    /// Number of protected actions allowed past the pre-action gate.
    #[must_use]
    pub fn protected_action_count(&self) -> u64 {
        self.protected_action_count
    }

    /// The `primary_evidence_sufficient` path: projects already-existing
    /// primary evidence into the audit stream. Recorder failure returns
    /// `RepairNeeded`; the primary evidence itself is never modified.
    ///
    /// # Errors
    /// AUV-002 when no evidence is supplied; AUV-005 on append failures.
    pub fn record_projection(
        &mut self,
        stream: &mut AuditStream,
        expected_head: Option<&AuditChainHead>,
        writer_identity: &str,
        narrative_category: &str,
        idempotency_key: &str,
        evidence_refs: Vec<PrimaryEvidenceRef>,
    ) -> Result<ProjectionOutcome, AuditError> {
        if evidence_refs.is_empty() {
            return Err(AuditError::AuditMasqueradesPrimaryEvidence {
                detail: "primary_evidence_sufficient requires existing primary evidence"
                    .to_string(),
            });
        }
        if !self.available {
            return Ok(ProjectionOutcome::RepairNeeded {
                idempotency_key: idempotency_key.to_string(),
            });
        }
        let core = AuditRecordCore {
            record_type: "PRIMARY_EVIDENCE_PROJECTION".to_string(),
            primary_evidence_refs: evidence_refs,
            narrative_category: narrative_category.to_string(),
            idempotency_key: idempotency_key.to_string(),
        };
        let record = stream.append(expected_head, writer_identity, core)?;
        Ok(ProjectionOutcome::Projected {
            seq: record.envelope.seq.raw(),
        })
    }

    /// P21 mandatory-admission version of the privileged-action gate.
    /// The durable audit commit must land first, and the protected
    /// action counter only moves when a sealed admission permit binds
    /// the same action (INV-P21-01). P32: the protected record commits
    /// through the single [`ProtectedAppendState`] owner, so the stream,
    /// consumption ledger and indexes publish together; the recorder only
    /// keeps its separate witness/action planes. Recorder outage still
    /// fails closed operationally and leaves the counter at zero.
    ///
    /// # Errors
    /// AUV-012 on policy denial; AUV-011 on recorder outage; AUV-005 on
    /// append failure; MGV-004 when the permit binds another action.
    pub fn pre_action_durable_permitted(
        &mut self,
        state: &mut ProtectedAppendState,
        request: &PreActionRequest<'_>,
        permit: &crate::admission::ActionAdmissionPermit,
    ) -> Result<ProtectedActionOutcome, AuditError> {
        let PreActionRequest {
            expected_head,
            writer_identity,
            protected_action,
            idempotency_key,
            policy,
            evidence_refs,
            crash,
        } = request;
        if permit.action_id() != *protected_action {
            return Err(AuditError::PolicyDeniedMisclassified {
                detail: format!(
                    "{protected_action}: permit binds {} and cannot authorize this action",
                    permit.action_id()
                ),
            });
        }
        // Policy denial is an authorization outcome, never an outage.
        if *policy == PolicyGateDecision::Deny {
            return Err(AuditError::PolicyDeniedMisclassified {
                detail: format!("{protected_action}: policy denied; recorder state is irrelevant"),
            });
        }
        if !self.available {
            return Err(AuditError::ProtectedActionWithRecorderDown {
                detail: format!(
                    "{protected_action}: fail closed operationally; recorder unavailable"
                ),
            });
        }
        if *crash == CrashPoint::BeforeCommit {
            // Nothing commits and the action must not start.
            return Err(AuditError::ProtectedActionWithRecorderDown {
                detail: format!(
                    "{protected_action}: crash before audit commit; action count stays zero"
                ),
            });
        }

        let core = AuditRecordCore {
            record_type: "PRE_ACTION_DURABLE".to_string(),
            primary_evidence_refs: evidence_refs.clone(),
            narrative_category: format!("protected:{protected_action}"),
            idempotency_key: (*idempotency_key).to_string(),
        };
        // P27/P28/P29: protected-category records require a sealed,
        // operation-bound permit minted from the admission permit and this
        // stream identity, now also bound to the exact record material. The
        // aggregate revalidates the full binding at the consumption point
        // (PCV-013..020); a general append cannot fabricate one.
        let stream_identity = state.stream().key().identity_material();
        let material = record_material_fingerprint(&core);
        let append_permit = ProtectedAppendPermit::for_pre_action(
            permit.permit_id(),
            protected_action,
            &stream_identity,
            1,
            &material,
        );
        let authority_reference = format!("admission-permit:{}", permit.permit_id());
        let context = ProtectedOperationContext::for_authority_issued(
            &stream_identity,
            1,
            None,
            None,
            "recorder-pre-action",
        );
        let append_request = ProtectedAppendRequest {
            operation: ProtectedOperation::PreActionDurable,
            operation_id: (*protected_action).to_string(),
            authority_reference,
            proof_identity: None,
            record: core,
            expected_head: *expected_head,
            run_id: None,
            execution_epoch: None,
            append_identity: (*idempotency_key).to_string(),
        };
        let commit_result = state
            .commit(
                writer_identity,
                &append_request,
                &context,
                &append_permit,
                None,
            )
            .map_err(|error| Self::map_consumption_error(&error))?;
        let consumption = commit_result.consumption();
        let record = state
            .stream()
            .records()
            .iter()
            .find(|candidate| candidate.envelope.seq == consumption.seq())
            .cloned()
            .ok_or_else(|| AuditError::ProtectedAppendRequiresPermit {
                detail: "consumption reported a missing record (PCV-027)".to_string(),
            })?;
        self.durable_witness.push(DurableWitness {
            idempotency_key: (*idempotency_key).to_string(),
            narrative_category: (*protected_action).to_string(),
            seq: record.envelope.seq.raw(),
        });

        if *crash == CrashPoint::AfterCommitBeforeAck {
            // Commit is durable; the caller redelivers and the idempotent
            // append returns the same record without a second action.
            return Ok(ProtectedActionOutcome::CommitLostAck {
                seq: record.envelope.seq.raw(),
            });
        }

        self.protected_action_count += 1;
        Ok(ProtectedActionOutcome::ActionStarted {
            seq: record.envelope.seq.raw(),
        })
    }

    /// Opens a stream through the recorder's owned key.
    #[must_use]
    pub fn stream_for(key: AuditStreamKey) -> AuditStream {
        AuditStream::new(key)
    }

    /// Maps an aggregate commit violation onto the stable AuditError
    /// surface; the underlying TIV (or carried PCV) code stays visible.
    fn map_consumption_error(error: &crate::tiv::TransactionIntegrityError) -> AuditError {
        AuditError::ProtectedAppendRequiresPermit {
            detail: format!("{}: protected consumption rejected", error.code()),
        }
    }
}

/// Outcome of a primary-evidence projection attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionOutcome {
    /// The audit record was appended at this sequence.
    Projected {
        /// Audit sequence.
        seq: u64,
    },
    /// The recorder was unavailable; repair/backfill is required later.
    RepairNeeded {
        /// Idempotency key to retry with.
        idempotency_key: String,
    },
}

/// Outcome of a pre-action-durable protected action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtectedActionOutcome {
    /// Durable audit committed and the action was allowed to start.
    ActionStarted {
        /// Audit sequence of the durable commit.
        seq: u64,
    },
    /// Commit landed but the ACK was lost; redelivery is idempotent.
    CommitLostAck {
        /// Audit sequence of the durable commit.
        seq: u64,
    },
}
