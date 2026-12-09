//! P30 unified transaction recovery lineage (INV-P30-04).
//!
//! P29 shipped six permit-recovery verdicts and seven independent security
//! fact planes; P30 adds one queryable vocabulary that locates a
//! transaction across the consumption, append, commit-fact, domain and index
//! planes without inventing lost state. The eight
//! [`TransactionRecoveryState`] outcomes deliberately do not collapse into
//! a boolean success/failure, and every verdict carries an explicit
//! [`LineageEvidenceLevel`], so an in-process snapshot can never be reported
//! as a real crash/restart recovery.
//!
//! All types are internal draft evidence: no wire/ABI is allocated and no
//! production durability is implied.

use crate::capability::ProtectedCapabilityDomain;
use crate::protected_transaction::{ProtectedAppendCommitResult, ProtectedAppendRecoveryState};
use crate::witness::ProtectedCommitRecoveryState;

/// The four recovery evidence levels (spec §6.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineageEvidenceLevel {
    /// Observed inside the live single-process model state.
    ProcessLocalModel,
    /// A deterministic in-process test snapshot, not a restart recovery.
    TestOnlySnapshot,
    /// The volatile plane was destroyed; state cannot be rebuilt.
    VolatileStateLost,
    /// A production durable path was claimed but is unverified/blocked.
    ProductionDurableUnverified,
}

impl LineageEvidenceLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProcessLocalModel => "PROCESS_LOCAL_MODEL",
            Self::TestOnlySnapshot => "TEST_ONLY_SNAPSHOT",
            Self::VolatileStateLost => "VOLATILE_STATE_LOST",
            Self::ProductionDurableUnverified => "PRODUCTION_DURABLE_UNVERIFIED",
        }
    }

    /// Whether this level may back a successful recovery verdict. Only live
    /// model state and deterministic test snapshots may; volatile loss and
    /// production claims may not.
    #[must_use]
    pub const fn supports_committed_verdict(self) -> bool {
        matches!(self, Self::ProcessLocalModel | Self::TestOnlySnapshot)
    }
}

/// The eight distinct recovery interpretations (spec §6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransactionRecoveryState {
    /// The transaction never reached preparation.
    NotPrepared,
    /// A candidate was prepared but never published.
    PreparedOnly,
    /// The model holds the full committed transaction.
    CommittedInModel,
    /// The commit landed but its ACK was lost; query only, no re-execution.
    CommitAckUnknown,
    /// The identity exists with conflicting material.
    Conflict(String),
    /// Evidence is incomplete and reconciliation is required.
    RecoveryRequired(String),
    /// Volatile state was destroyed and cannot be rebuilt in process.
    VolatileStateLost(String),
    /// Whether anything ran cannot be determined.
    OutcomeUnknown(String),
}

impl TransactionRecoveryState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::NotPrepared => "NOT_PREPARED",
            Self::PreparedOnly => "PREPARED_ONLY",
            Self::CommittedInModel => "COMMITTED_IN_MODEL",
            Self::CommitAckUnknown => "COMMIT_ACK_UNKNOWN",
            Self::Conflict(_) => "CONFLICT",
            Self::RecoveryRequired(_) => "RECOVERY_REQUIRED",
            Self::VolatileStateLost(_) => "VOLATILE_STATE_LOST",
            Self::OutcomeUnknown(_) => "OUTCOME_UNKNOWN",
        }
    }
}

/// The minimum recovery reference for one transaction (spec §6.2). Fields
/// are internal draft identities; optional planes are explicit rather than
/// defaulted, so a missing fact can never be read as present.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TransactionRecoveryIdentity {
    /// Owning transaction identity.
    pub transaction_identity: String,
    /// Typed operation identity.
    pub operation_identity: String,
    /// Protected record identity (idempotency key).
    pub record_identity: String,
    /// Owning stream identity material.
    pub stream_identity: String,
    /// Sealed permit identity.
    pub permit_identity: String,
    /// Consumption identity.
    pub consumption_identity: String,
    /// Commit fact identity, when the commit plane has one.
    pub commit_fact_identity: Option<String>,
    /// Authority source identity material.
    pub authority_source: String,
    /// Authority revision observed at the transaction.
    pub authority_revision: u64,
    /// Commit state revision, when published.
    pub commit_state_revision: Option<u64>,
    /// Capability domain of a protected transaction, when recorded.
    pub capability_domain: Option<ProtectedCapabilityDomain>,
}

/// One queryable lineage verdict: identity, eight-state classification and
/// the evidence level backing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryLineageView {
    identity: TransactionRecoveryIdentity,
    state: TransactionRecoveryState,
    evidence_level: LineageEvidenceLevel,
}

impl RecoveryLineageView {
    /// Creates a view from explicit classification inputs.
    #[must_use]
    pub fn new(
        identity: TransactionRecoveryIdentity,
        state: TransactionRecoveryState,
        evidence_level: LineageEvidenceLevel,
    ) -> Self {
        Self {
            identity,
            state,
            evidence_level,
        }
    }

    /// The recovery identity reference.
    #[must_use]
    pub fn identity(&self) -> &TransactionRecoveryIdentity {
        &self.identity
    }

    /// Classified recovery state.
    #[must_use]
    pub fn state(&self) -> &TransactionRecoveryState {
        &self.state
    }

    /// Evidence level backing the verdict.
    #[must_use]
    pub const fn evidence_level(&self) -> LineageEvidenceLevel {
        self.evidence_level
    }

    /// Adapts the append-coordinator recovery classification into the
    /// unified eight-state vocabulary.
    #[must_use]
    pub fn from_append_state(
        identity: TransactionRecoveryIdentity,
        state: &ProtectedAppendRecoveryState,
        ack: Option<&ProtectedAppendCommitResult>,
    ) -> Self {
        let mapped = match state {
            ProtectedAppendRecoveryState::Consistent { .. } => match ack {
                Some(ProtectedAppendCommitResult::Committed(_)) | None => {
                    TransactionRecoveryState::CommittedInModel
                }
                Some(ProtectedAppendCommitResult::AckLost(_)) => {
                    TransactionRecoveryState::CommitAckUnknown
                }
            },
            ProtectedAppendRecoveryState::Unknown(detail) => {
                TransactionRecoveryState::OutcomeUnknown(detail.clone())
            }
            ProtectedAppendRecoveryState::VolatileStateLost(detail) => {
                TransactionRecoveryState::VolatileStateLost(detail.clone())
            }
            ProtectedAppendRecoveryState::StreamPlaneLost(detail)
            | ProtectedAppendRecoveryState::IndexInconsistent(detail) => {
                TransactionRecoveryState::RecoveryRequired(detail.clone())
            }
        };
        let level = Self::level_for(&mapped);
        Self::new(identity, mapped, level)
    }

    /// Adapts the commit-authority recovery classification.
    #[must_use]
    pub fn from_commit_state(
        identity: TransactionRecoveryIdentity,
        state: &ProtectedCommitRecoveryState,
    ) -> Self {
        let mapped = match state {
            ProtectedCommitRecoveryState::CommittedInModel { .. } => {
                TransactionRecoveryState::CommittedInModel
            }
            ProtectedCommitRecoveryState::FactWithoutDomain(generation) => {
                TransactionRecoveryState::RecoveryRequired(format!(
                    "generation {generation} has a fact but no capability domain"
                ))
            }
            ProtectedCommitRecoveryState::IndexWithoutFact(generation) => {
                TransactionRecoveryState::VolatileStateLost(format!(
                    "index generation {generation} has no fact"
                ))
            }
            ProtectedCommitRecoveryState::OutcomeUnknown(detail) => {
                TransactionRecoveryState::OutcomeUnknown(detail.clone())
            }
        };
        let level = Self::level_for(&mapped);
        Self::new(identity, mapped, level)
    }

    /// Deterministic evidence-level assignment: volatile loss and production
    /// claims never back a committed verdict.
    #[must_use]
    const fn level_for(state: &TransactionRecoveryState) -> LineageEvidenceLevel {
        match state {
            TransactionRecoveryState::CommittedInModel => LineageEvidenceLevel::ProcessLocalModel,
            TransactionRecoveryState::CommitAckUnknown | TransactionRecoveryState::PreparedOnly => {
                LineageEvidenceLevel::TestOnlySnapshot
            }
            TransactionRecoveryState::VolatileStateLost(_) => {
                LineageEvidenceLevel::VolatileStateLost
            }
            TransactionRecoveryState::Conflict(_)
            | TransactionRecoveryState::RecoveryRequired(_)
            | TransactionRecoveryState::NotPrepared
            | TransactionRecoveryState::OutcomeUnknown(_) => {
                LineageEvidenceLevel::ProductionDurableUnverified
            }
        }
    }
}

/// Observed plane facts for the pure lineage classifier. The caller gathers
/// facts from the model owners; the classifier itself owns no state and
/// performs no I/O, so its verdicts are deterministic and testable. The
/// boolean fields intentionally mirror independent fact planes rather than
/// collapsing them into one status enum.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineageInputs {
    /// A prepare candidate exists.
    pub prepared: bool,
    /// A consumption fact exists.
    pub consumption_present: bool,
    /// The stream record exists.
    pub stream_record_present: bool,
    /// A commit fact exists.
    pub commit_fact_present: bool,
    /// The capability domain entry exists.
    pub domain_present: bool,
    /// The idempotency/transaction index entry exists.
    pub index_present: bool,
    /// The ACK was delivered.
    pub ack_delivered: bool,
    /// Conflicting material was observed for the identity.
    pub conflict: bool,
    /// The volatile consumption plane was destroyed.
    pub volatile_ledger_lost: bool,
    /// The volatile stream plane was destroyed.
    pub volatile_stream_lost: bool,
}

impl LineageInputs {
    /// Pure classification implementing the spec §6.4 implication rules:
    /// ACK loss is not NOT_APPLIED; one plane's fact never implies another
    /// plane; missing evidence stays UNKNOWN or RECOVERY_REQUIRED.
    #[must_use]
    pub fn classify(&self, identity: &str) -> RecoveryLineageView {
        let identity_ref = TransactionRecoveryIdentity {
            transaction_identity: identity.to_string(),
            ..TransactionRecoveryIdentity::default()
        };
        let (state, level) = if self.conflict {
            (
                TransactionRecoveryState::Conflict(identity.to_string()),
                LineageEvidenceLevel::ProductionDurableUnverified,
            )
        } else if self.volatile_ledger_lost {
            (
                TransactionRecoveryState::VolatileStateLost(identity.to_string()),
                LineageEvidenceLevel::VolatileStateLost,
            )
        } else if self.volatile_stream_lost
            || (self.commit_fact_present && !self.domain_present)
            || (self.commit_fact_present && !self.index_present)
        {
            (
                TransactionRecoveryState::RecoveryRequired(identity.to_string()),
                LineageEvidenceLevel::ProductionDurableUnverified,
            )
        } else if !self.prepared {
            (
                TransactionRecoveryState::NotPrepared,
                LineageEvidenceLevel::ProductionDurableUnverified,
            )
        } else if !self.consumption_present || !self.stream_record_present {
            (
                TransactionRecoveryState::PreparedOnly,
                LineageEvidenceLevel::TestOnlySnapshot,
            )
        } else if self.commit_fact_present
            && self.domain_present
            && self.index_present
            && !self.ack_delivered
        {
            (
                TransactionRecoveryState::CommitAckUnknown,
                LineageEvidenceLevel::TestOnlySnapshot,
            )
        } else if self.consumption_present
            && self.stream_record_present
            && self.commit_fact_present
            && self.domain_present
            && self.index_present
            && self.ack_delivered
        {
            (
                TransactionRecoveryState::CommittedInModel,
                LineageEvidenceLevel::ProcessLocalModel,
            )
        } else {
            (
                TransactionRecoveryState::OutcomeUnknown(identity.to_string()),
                LineageEvidenceLevel::ProductionDurableUnverified,
            )
        };
        RecoveryLineageView::new(identity_ref, state, level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> LineageInputs {
        LineageInputs {
            prepared: true,
            consumption_present: true,
            stream_record_present: true,
            commit_fact_present: true,
            domain_present: true,
            index_present: true,
            ack_delivered: true,
            conflict: false,
            volatile_ledger_lost: false,
            volatile_stream_lost: false,
        }
    }

    #[test]
    fn eight_states_have_distinct_machine_tokens() {
        let tokens = [
            TransactionRecoveryState::NotPrepared.as_str(),
            TransactionRecoveryState::PreparedOnly.as_str(),
            TransactionRecoveryState::CommittedInModel.as_str(),
            TransactionRecoveryState::CommitAckUnknown.as_str(),
            TransactionRecoveryState::Conflict("x".into()).as_str(),
            TransactionRecoveryState::RecoveryRequired("x".into()).as_str(),
            TransactionRecoveryState::VolatileStateLost("x".into()).as_str(),
            TransactionRecoveryState::OutcomeUnknown("x".into()).as_str(),
        ];
        let unique: std::collections::BTreeSet<&str> = tokens.iter().copied().collect();
        assert_eq!(unique.len(), 8);
    }

    #[test]
    fn ack_loss_is_commit_ack_unknown_never_not_applied() {
        let mut inputs = base();
        inputs.ack_delivered = false;
        let view = inputs.classify("tx-ack");
        assert_eq!(view.state().as_str(), "COMMIT_ACK_UNKNOWN");
        assert!(view.evidence_level().supports_committed_verdict());
        assert_eq!(view.evidence_level().as_str(), "TEST_ONLY_SNAPSHOT");
    }

    #[test]
    fn record_without_consumption_is_prepared_only() {
        let mut inputs = base();
        inputs.consumption_present = false;
        inputs.commit_fact_present = false;
        inputs.domain_present = false;
        inputs.index_present = false;
        let view = inputs.classify("tx-half");
        assert_eq!(view.state().as_str(), "PREPARED_ONLY");
    }

    #[test]
    fn volatile_ledger_loss_cannot_claim_durable_recovery() {
        let mut inputs = base();
        inputs.volatile_ledger_lost = true;
        let view = inputs.classify("tx-lost");
        assert_eq!(view.state().as_str(), "VOLATILE_STATE_LOST");
        assert_eq!(view.evidence_level().as_str(), "VOLATILE_STATE_LOST");
        assert!(!view.evidence_level().supports_committed_verdict());
    }

    #[test]
    fn fact_without_domain_requires_recovery() {
        let mut inputs = base();
        inputs.domain_present = false;
        let view = inputs.classify("tx-domain");
        assert_eq!(view.state().as_str(), "RECOVERY_REQUIRED");
    }

    #[test]
    fn conflict_takes_precedence_and_unknown_is_explicit() {
        let mut inputs = base();
        inputs.conflict = true;
        assert_eq!(inputs.classify("tx-c").state().as_str(), "CONFLICT");
        let unknown = LineageInputs::default().classify("tx-u");
        assert_eq!(unknown.state().as_str(), "NOT_PREPARED");
        let mut partial = base();
        partial.index_present = false;
        partial.domain_present = false;
        partial.commit_fact_present = false;
        partial.ack_delivered = false;
        // Consumption/append landed but the commit planes are absent: the
        // classifier must not invent an ACK-unknown commit.
        assert_eq!(partial.classify("tx-p").state().as_str(), "OUTCOME_UNKNOWN");
    }
}
