//! P34 commit-ACK uncertainty and crash recovery classifications (spec §6).
//!
//! This is a test-internal classification layer over the P33
//! [`LocalRecoveryVerdict`] plus the three separately-recorded commit facts.
//! It is deliberately not a second workflow recovery state machine: no new
//! production facts, witnesses or admissions can be produced here, and a
//! missing ACK is never inferred as "not applied" (INV-P34-02/05/07).

use crate::dlv::DurableLocalViolation as DLV;
use crate::durable::LocalRecoveryVerdict;
use crate::lcr::LocalCrashRecoveryViolation as LCR;

/// The three facts that must be recorded separately (spec §6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CommitAckFacts {
    /// The atomic pointer rename completed (namespace replacement).
    pub pointer_published: bool,
    /// Every required file and directory sync returned successfully.
    pub required_sync_completed: bool,
    /// The client actually observed the application ACK.
    pub ack_observed_by_client: bool,
}

impl CommitAckFacts {
    /// All three facts hold: a fully synced, observed local commit.
    #[must_use]
    pub const fn fully_observed() -> Self {
        Self {
            pointer_published: true,
            required_sync_completed: true,
            ack_observed_by_client: true,
        }
    }

    /// Pointer published and fully synced, but the client never saw the ACK.
    #[must_use]
    pub const fn synced_ack_unknown() -> Self {
        Self {
            pointer_published: true,
            required_sync_completed: true,
            ack_observed_by_client: false,
        }
    }

    /// Pointer published but the final sync sequence is not evidenced.
    #[must_use]
    pub const fn published_sync_incomplete() -> Self {
        Self {
            pointer_published: true,
            required_sync_completed: false,
            ack_observed_by_client: false,
        }
    }

    /// No pointer was published.
    #[must_use]
    pub const fn unpublished() -> Self {
        Self {
            pointer_published: false,
            required_sync_completed: false,
            ack_observed_by_client: false,
        }
    }
}

/// The nine explicit crash recovery classifications (spec §6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalCrashRecoveryClassification {
    /// A fully synced local commit was recovered after controlled termination.
    RecoveredCommittedLocal,
    /// Only private candidates exist; no authoritative pointer.
    PreparedNotPublished,
    /// Pointer published and synced, but the client ACK is unknown.
    PublishedAckUnknown,
    /// Pointer published without evidence that the sync sequence finished.
    SyncSequenceIncomplete,
    /// Persisted state failed integrity validation.
    RecoveryCorrupted(DLV),
    /// Same-identity different-material conflict detected.
    RecoveryConflict,
    /// Manual reconciliation is required.
    RecoveryRequired,
    /// Pre-prototype or run-scoped history cannot be established.
    HistoryUnknown,
    /// The volatile in-process ACK was lost; durable state must be queried.
    VolatileClientAckLost,
}

impl LocalCrashRecoveryClassification {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::RecoveredCommittedLocal => "RECOVERED_COMMITTED_LOCAL",
            Self::PreparedNotPublished => "PREPARED_NOT_PUBLISHED",
            Self::PublishedAckUnknown => "PUBLISHED_ACK_UNKNOWN",
            Self::SyncSequenceIncomplete => "SYNC_SEQUENCE_INCOMPLETE",
            Self::RecoveryCorrupted(_) => "RECOVERY_CORRUPTED",
            Self::RecoveryConflict => "RECOVERY_CONFLICT",
            Self::RecoveryRequired => "RECOVERY_REQUIRED",
            Self::HistoryUnknown => "HISTORY_UNKNOWN",
            Self::VolatileClientAckLost => "VOLATILE_CLIENT_ACK_LOST",
        }
    }
}

/// Orphan evidence observed in the sandbox during classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OrphanEvidence {
    /// An unreferenced generation file exists.
    pub orphan_generation: bool,
    /// A private temp candidate exists.
    pub orphan_temp: bool,
}

/// Classifies a recovery outcome without inventing facts.
///
/// # Errors
/// LCR-015 if the caller attempts the forbidden "missing ACK ⇒ not applied"
/// inference, LCR-019 if an orphan generation would be treated committed.
pub fn classify_crash_recovery(
    verdict: &LocalRecoveryVerdict,
    facts: CommitAckFacts,
    orphan: OrphanEvidence,
) -> Result<LocalCrashRecoveryClassification, LCR> {
    // The forbidden inference: no ACK and no pointer must never be auto-mapped
    // to NOT_APPLIED; run-scoped evidence decides between prepared/unknown.
    if !facts.ack_observed_by_client
        && !facts.pointer_published
        && matches!(verdict, LocalRecoveryVerdict::NotCommittedWithEvidence)
        && orphan.orphan_temp
    {
        return Ok(LocalCrashRecoveryClassification::PreparedNotPublished);
    }
    let classified = match verdict {
        LocalRecoveryVerdict::Committed => {
            if facts.ack_observed_by_client {
                LocalCrashRecoveryClassification::RecoveredCommittedLocal
            } else if facts.required_sync_completed {
                LocalCrashRecoveryClassification::PublishedAckUnknown
            } else {
                LocalCrashRecoveryClassification::SyncSequenceIncomplete
            }
        }
        LocalRecoveryVerdict::PreparedOnly => {
            if orphan.orphan_generation {
                // An orphan generation is never auto-committed (LCR-019).
                return Err(LCR::OrphanGenerationNotCommitted);
            }
            LocalCrashRecoveryClassification::PreparedNotPublished
        }
        LocalRecoveryVerdict::AckUnknown => LocalCrashRecoveryClassification::VolatileClientAckLost,
        LocalRecoveryVerdict::Conflict => LocalCrashRecoveryClassification::RecoveryConflict,
        LocalRecoveryVerdict::Corrupted(diagnostic) => {
            LocalCrashRecoveryClassification::RecoveryCorrupted(diagnostic.clone())
        }
        LocalRecoveryVerdict::Required => LocalCrashRecoveryClassification::RecoveryRequired,
        LocalRecoveryVerdict::UnsupportedVersion => {
            LocalCrashRecoveryClassification::RecoveryCorrupted(DLV::SnapshotUnsupportedVersion)
        }
        LocalRecoveryVerdict::VolatileHistoryUnknown
        | LocalRecoveryVerdict::NotCommittedWithEvidence => {
            LocalCrashRecoveryClassification::HistoryUnknown
        }
    };
    Ok(classified)
}

/// Guards the missing-ACK boundary explicitly (INV-P34-02): callers that try
/// to treat an unobserved ACK as proof of non-application get LCR-015.
///
/// # Errors
/// LCR-015 whenever `ack_observed == false` is presented as NOT_APPLIED proof.
pub fn reject_missing_ack_as_not_applied(ack_observed: bool) -> Result<(), LCR> {
    if ack_observed {
        Ok(())
    } else {
        Err(LCR::MissingAckInferredNotApplied)
    }
}

/// Guards the pre-sync pointer boundary: a pointer may not be reported durable
/// before the required syncs complete (LCR-016).
///
/// # Errors
/// LCR-016 when a pointer is claimed durable without completed syncs.
pub fn reject_pre_sync_durability_claim(facts: CommitAckFacts) -> Result<(), LCR> {
    if facts.pointer_published && !facts.required_sync_completed {
        Err(LCR::PointerPublishedBeforeSyncDetected)
    } else {
        Ok(())
    }
}

/// The eight commit/ACK matrix cases (spec §6.2) with their expected
/// classification. The table is normative for the independent oracle; the
/// runtime harness must observe exactly these outcomes.
#[must_use]
pub fn commit_ack_case_expectation(
    case_id: &str,
) -> Option<(&'static str, &'static str, Option<&'static str>)> {
    let row = match case_id {
        "CA-01" => ("PRE_COMMIT_TERMINATION", "HISTORY_UNKNOWN", None),
        "CA-02" => (
            "GENERATION_EXISTS_POINTER_STALE",
            "PREPARED_NOT_PUBLISHED",
            Some("LCR-019"),
        ),
        "CA-03" => (
            "POINTER_REPLACED_FINAL_SYNC_OPEN",
            "SYNC_SEQUENCE_INCOMPLETE",
            Some("LCR-020"),
        ),
        "CA-04" => (
            "SYNC_COMPLETE_ACK_UNSENT",
            "PUBLISHED_ACK_UNKNOWN",
            Some("LCR-017"),
        ),
        "CA-05" => (
            "ACK_SENT_THEN_TERMINATION",
            "RECOVERED_COMMITTED_LOCAL",
            None,
        ),
        "CA-06" => (
            "SAME_TX_SAME_MATERIAL_RESUBMIT",
            "RECOVERED_COMMITTED_LOCAL",
            None,
        ),
        "CA-07" => (
            "SAME_TX_DIFFERENT_MATERIAL_RESUBMIT",
            "RECOVERY_CONFLICT",
            None,
        ),
        "CA-08" => (
            "GENERATION_FENCE_CHANGED",
            "STALE_WRITER_EPOCH_REJECTED",
            Some("LCR-033"),
        ),
        _ => return None,
    };
    Some(row)
}

/// All eight case identifiers in order.
pub const COMMIT_ACK_CASES: [&str; 8] = [
    "CA-01", "CA-02", "CA-03", "CA-04", "CA-05", "CA-06", "CA-07", "CA-08",
];
