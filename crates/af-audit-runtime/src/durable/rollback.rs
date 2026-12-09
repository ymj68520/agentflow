//! P37 rollback evidence boundaries (AF-PHASE-P37-EXECUTION@1 §10).
//!
//! This module separates four concepts that must never be conflated:
//!
//! - `VALID_BYTES`: a snapshot passes its local SHA-256 content digest;
//! - `VALID_TRANSACTION_HISTORY`: the carried index covers the expected facts;
//! - `CURRENT_AUTHORITATIVE_HEAD`: the pointer names this generation now;
//! - `ROLLBACK_DETECTABLE_WITH_AVAILABLE_EVIDENCE`: an independent high-water
//!   mark exists that predates and contradicts the observed state.
//!
//! A same-UID attacker that can replace the whole local store can also replace
//! every local high-water mark, so complete self-consistent store replacement
//! is honestly classified as undetectable without an independent trust root
//! (HRV-045). Nothing here produces or claims `HOSTILE_ROLLBACK_PROTECTION`,
//! cryptographic authenticity or production anti-rollback evidence.

use crate::durable::retention::{load_v1_snapshot, read_validated_pointer};
use crate::hrv::HistoryRetentionViolation as HRV;
use std::path::{Path, PathBuf};

/// The evidence level behind one continuity adjudication.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RollbackEvidenceLevel {
    /// Content digest validates; accidental modification would be detected.
    ContentDigestValid,
    /// A local observer held a higher generation than the current head.
    LocallyObservedHighWater,
    /// The bytes validate but the transaction history is incomplete.
    ValidBytesIncompleteHistory,
    /// No independent trust root exists; a full replacement cannot be ruled out.
    NoIndependentTrustRoot,
    /// The store identity does not match the observer.
    ForeignStore,
}

impl RollbackEvidenceLevel {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ContentDigestValid => "CONTENT_DIGEST_VALID",
            Self::LocallyObservedHighWater => "LOCALLY_OBSERVED_HIGH_WATER",
            Self::ValidBytesIncompleteHistory => "VALID_BYTES_INCOMPLETE_HISTORY",
            Self::NoIndependentTrustRoot => "NO_INDEPENDENT_TRUST_ROOT",
            Self::ForeignStore => "FOREIGN_STORE",
        }
    }
}

/// A locally observed high-water mark. This is ordinary process memory or a
/// local file, explicitly NOT a production anchor, KMS key or signed witness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalObservedHeadEvidence {
    pub(crate) store_identity: String,
    pub(crate) observed_generation: u64,
    pub(crate) observed_revision: u64,
    pub(crate) observed_index_digest: String,
    pub(crate) observation_seq: u64,
}

impl LocalObservedHeadEvidence {
    /// Captures the current head as a local observation.
    ///
    /// # Errors
    /// HRV when the pointer/head cannot be validated.
    pub fn observe(
        root: impl Into<PathBuf>,
        store_identity: &str,
        observation_seq: u64,
    ) -> Result<Self, HRV> {
        let root = root.into();
        let pointer = read_validated_pointer(&root, store_identity)?
            .ok_or(HRV::ReclamationMissingCurrentPointer)?;
        let snapshot = load_v1_snapshot(&root, pointer.generation, store_identity)?;
        Ok(Self {
            store_identity: store_identity.to_string(),
            observed_generation: snapshot.generation,
            observed_revision: snapshot.state_revision,
            observed_index_digest: snapshot.index.integrity_digest_hex(),
            observation_seq,
        })
    }

    /// Observed generation high-water mark.
    #[must_use]
    pub const fn observed_generation(&self) -> u64 {
        self.observed_generation
    }
    /// Observed state revision.
    #[must_use]
    pub const fn observed_revision(&self) -> u64 {
        self.observed_revision
    }
    /// Observed index digest.
    #[must_use]
    pub fn observed_index_digest(&self) -> &str {
        &self.observed_index_digest
    }
    /// Observation sequence number.
    #[must_use]
    pub const fn observation_seq(&self) -> u64 {
        self.observation_seq
    }
}

/// The continuity verdict for a store against available evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryContinuityVerdict {
    /// RB-01: a snapshot failed its content digest.
    CorruptedSnapshotRejected { code: HRV },
    /// RB-02: the pointer names a missing generation.
    PointerSnapshotMissing,
    /// RB-03/04: a trusted local observation saw generation N, disk shows N-1.
    LocalObservedHeadRegressionDetected {
        observed_generation: u64,
        current_generation: u64,
    },
    /// RB-06: valid bytes that miss transaction identities the observer knew.
    ValidBytesButHistoryIncomplete { missing_transactions: Vec<String> },
    /// RB-07: pointer and index both rolled back, no contradicting observation.
    SelfConsistentRollbackUndetectable,
    /// RB-08: the store identity no longer matches.
    ForeignStoreIdentity,
    /// RB-12: insufficient high-water evidence to adjudicate.
    EvidenceInsufficient,
    /// Healthy continuity: observation and head agree.
    Continuous,
}

impl HistoryContinuityVerdict {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::CorruptedSnapshotRejected { .. } => "CORRUPTED_SNAPSHOT_REJECTED",
            Self::PointerSnapshotMissing => "ROLLBACK_POINTER_SNAPSHOT_MISSING",
            Self::LocalObservedHeadRegressionDetected { .. } => {
                "LOCAL_OBSERVED_HEAD_REGRESSION_DETECTED"
            }
            Self::ValidBytesButHistoryIncomplete { .. } => "VALID_BYTES_BUT_HISTORY_INCOMPLETE",
            Self::SelfConsistentRollbackUndetectable => "COMPLETE_STORE_REPLACEMENT_UNDETECTABLE",
            Self::ForeignStoreIdentity => "ROLLBACK_FOREIGN_STORE_IDENTITY",
            Self::EvidenceInsufficient => "ROLLBACK_EVIDENCE_INSUFFICIENT",
            Self::Continuous => "HISTORY_CONTINUOUS",
        }
    }

    /// HRV code backing the verdict, when one exists.
    #[must_use]
    pub const fn code(&self) -> Option<HRV> {
        match self {
            Self::CorruptedSnapshotRejected { code } => Some(*code),
            Self::PointerSnapshotMissing => Some(HRV::RollbackPointerSnapshotMissing),
            Self::LocalObservedHeadRegressionDetected { .. } => {
                Some(HRV::ObservedHeadRegressionDetected)
            }
            Self::ValidBytesButHistoryIncomplete { .. } => {
                Some(HRV::ValidBytesButHistoryIncomplete)
            }
            Self::SelfConsistentRollbackUndetectable => {
                Some(HRV::CompleteStoreReplacementUndetectable)
            }
            Self::ForeignStoreIdentity => Some(HRV::RollbackStoreIdentityMismatch),
            Self::EvidenceInsufficient => Some(HRV::RollbackEvidenceInsufficient),
            Self::Continuous => None,
        }
    }
}

/// Adjudicates continuity using an optional local observation and the live
/// store. `known_transactions` lists identities the observer expects to remain
/// queryable; an empty slice skips the history-completeness check.
///
/// # Errors
/// Only sandbox containment HRV codes; modeled rollback states are verdicts.
pub fn evaluate_continuity(
    root: &Path,
    store_identity: &str,
    observation: Option<&LocalObservedHeadEvidence>,
    known_transactions: &[String],
) -> Result<HistoryContinuityVerdict, HRV> {
    let Some(pointer) = read_validated_pointer(root, store_identity)? else {
        return Ok(HistoryContinuityVerdict::EvidenceInsufficient);
    };
    let snapshot = match load_v1_snapshot(root, pointer.generation, store_identity) {
        Ok(snapshot) => snapshot,
        Err(HRV::ReclamationCurrentGenerationUnresolved) => {
            return Ok(HistoryContinuityVerdict::PointerSnapshotMissing);
        }
        Err(HRV::ReclamationForeignStoreIdentity) => {
            return Ok(HistoryContinuityVerdict::ForeignStoreIdentity);
        }
        Err(other) => {
            return Ok(HistoryContinuityVerdict::CorruptedSnapshotRejected { code: other });
        }
    };
    if snapshot.store_identity != store_identity {
        return Ok(HistoryContinuityVerdict::ForeignStoreIdentity);
    }

    if let Some(observed) = observation {
        if observed.store_identity != store_identity {
            return Ok(HistoryContinuityVerdict::ForeignStoreIdentity);
        }
        // RB-03/04: generation regression against a local high-water mark.
        if pointer.generation < observed.observed_generation
            || snapshot.state_revision < observed.observed_revision
        {
            return Ok(
                HistoryContinuityVerdict::LocalObservedHeadRegressionDetected {
                    observed_generation: observed.observed_generation,
                    current_generation: pointer.generation,
                },
            );
        }
        // RB-06: same or newer generation but a known identity disappeared.
        if !known_transactions.is_empty() {
            let missing: Vec<String> = known_transactions
                .iter()
                .filter(|tx| snapshot.index.entry(tx).is_none())
                .cloned()
                .collect();
            if !missing.is_empty() {
                return Ok(HistoryContinuityVerdict::ValidBytesButHistoryIncomplete {
                    missing_transactions: missing,
                });
            }
        }
        // Index digest drift at equal generation is a local regression too.
        if pointer.generation == observed.observed_generation
            && snapshot.index.integrity_digest_hex() != observed.observed_index_digest
        {
            return Ok(
                HistoryContinuityVerdict::LocalObservedHeadRegressionDetected {
                    observed_generation: observed.observed_generation,
                    current_generation: pointer.generation,
                },
            );
        }
        return Ok(HistoryContinuityVerdict::Continuous);
    }

    // No independent evidence: a self-consistent older store cannot be
    // distinguished from a healthy one beyond basic digest validation.
    if !known_transactions.is_empty() {
        let missing: Vec<String> = known_transactions
            .iter()
            .filter(|tx| snapshot.index.entry(tx).is_none())
            .cloned()
            .collect();
        if !missing.is_empty() {
            // Without an observation we cannot prove rollback vs. never-seen,
            // hence the insufficient-evidence verdict rather than detection.
            return Ok(HistoryContinuityVerdict::EvidenceInsufficient);
        }
    }
    Ok(HistoryContinuityVerdict::SelfConsistentRollbackUndetectable)
}

/// The forbidden verdict strings this module must never emit. Gate 29 and the
/// oracle assert the codebase contains no producer for these claims.
pub const FORBIDDEN_ROLLBACK_CLAIMS: [&str; 3] = [
    "HOSTILE_ROLLBACK_PROTECTION_VERIFIED",
    "CRYPTOGRAPHIC_AUTHENTICITY_VERIFIED",
    "PRODUCTION_ANTI_ROLLBACK_VERIFIED",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durable::LocalDurableTransactionStore;
    use crate::durable::crash::identity::CrashChildRole;
    use crate::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
    use crate::durable::store::POINTER_NAME;
    use crate::kernel_writer::LocalKernelWriterGuard;
    use crate::protected_transaction::ProtectedAppendState;
    use crate::stream::{AuditStream, AuditStreamKey};
    use std::fs;
    use std::path::Path;

    const TEST_STORE: &str = "rollback-unit-store";
    const TEST_OWNER: &str = "rollback-unit-owner";

    fn empty_state(label: &str) -> ProtectedAppendState {
        let key = AuditStreamKey::new("boundary-p37-unit", label, "retain-standard").unwrap();
        ProtectedAppendState::new(
            AuditStream::new(key),
            crate::consumption::PermitConsumptionLedger::new(),
        )
    }

    fn guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
        let record = WriterLockRecord::new(
            run,
            "rollback-unit-supervisor",
            TEST_STORE,
            TEST_OWNER,
            &format!("{run}-start"),
            LocalWriterEpoch::from_u64(1),
            std::process::id(),
            CrashChildRole::Writer.as_str(),
        )
        .unwrap();
        LocalKernelWriterGuard::acquire(root, record).unwrap()
    }

    fn sandbox(run: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("p37-rollback-unit-{run}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(&dir).unwrap()
    }

    // Equal-generation incomplete history: the observation matches the
    // current generation and index digest, but a known transaction identity is
    // absent from the carried index (RB-06 branch unreachable from integration
    // tests because pointer rollback trips the regression check first).
    #[test]
    fn valid_bytes_with_missing_known_transaction_is_incomplete() {
        let root = sandbox("rb06");
        let mut store = LocalDurableTransactionStore::admit(
            root.clone(),
            TEST_STORE.to_string(),
            TEST_OWNER.to_string(),
            1,
        )
        .unwrap();
        for index in 1..=3u64 {
            let state = empty_state(&format!("rb06-{index}"));
            let g = guard(&root, &format!("rb06-g{index}"));
            // P43: in-crate unit fixtures use the crate-internal commit
            // algorithm directly; the public guard-only entry is retired.
            store
                .commit_idempotent_locked(&g, &state, &format!("tx-rb06-{index}"), None, 1)
                .unwrap();
        }
        // Build an observation pinned to generation 2 using gen-2's real digest.
        let gen_two = load_v1_snapshot(&root, 2, TEST_STORE).unwrap();
        let observed = LocalObservedHeadEvidence {
            store_identity: TEST_STORE.to_string(),
            observed_generation: 2,
            observed_revision: gen_two.state_revision,
            observed_index_digest: gen_two.index.integrity_digest_hex(),
            observation_seq: 1,
        };
        // Point the pointer back at gen 2 while the observer stays at gen 2.
        fs::write(root.join(POINTER_NAME), format!("{TEST_STORE}\n2\n")).unwrap();
        let verdict = evaluate_continuity(
            &root,
            TEST_STORE,
            Some(&observed),
            &["tx-rb06-3".to_string()],
        )
        .unwrap();
        assert_eq!(verdict.code(), Some(HRV::ValidBytesButHistoryIncomplete));
        match verdict {
            HistoryContinuityVerdict::ValidBytesButHistoryIncomplete {
                missing_transactions,
            } => {
                assert_eq!(missing_transactions, vec!["tx-rb06-3".to_string()]);
            }
            other => panic!("expected incomplete history, got {other:?}"),
        }
    }

    #[test]
    fn forbidden_claims_remain_unreachable_tokens() {
        // The constants exist only so tests/gates can assert rejection.
        assert_eq!(FORBIDDEN_ROLLBACK_CLAIMS.len(), 3);
        for token in FORBIDDEN_ROLLBACK_CLAIMS {
            assert!(HistoryContinuityVerdict::Continuous.as_str() != token);
        }
    }

    #[test]
    fn evidence_level_tokens_are_stable() {
        assert_eq!(
            RollbackEvidenceLevel::NoIndependentTrustRoot.as_str(),
            "NO_INDEPENDENT_TRUST_ROOT"
        );
        assert_eq!(
            RollbackEvidenceLevel::LocallyObservedHighWater.as_str(),
            "LOCALLY_OBSERVED_HIGH_WATER"
        );
    }
}
