//! P30 replaceable storage interface contract (INV-P30-05/06).
//!
//! This module defines the shape a future durable backend would have to
//! implement for protected transactions, plus one pure in-memory reference
//! implementation that validates the interface semantics. It deliberately
//! does **not** implement a second workflow/authority state machine: the
//! reference store only holds transaction commit records with a CAS
//! revision and an owner fence, reusing the same single-publication
//! discipline as the P24/P25 [`crate::transaction::InMemoryTransactionBackend`].
//!
//! Durability honesty (§8.3): the four production-grade concepts
//! (`fsync_succeeded`, `durable_commit_ack`, `process_restart_recovered`,
//! `production_linearization_verified`) exist only as rejected claims. The
//! in-memory and deterministic-snapshot classes can never report them as
//! successful.

use std::collections::BTreeMap;

use crate::tiv::TransactionIntegrityError as TIV;

/// The five backend classes in the durability capability matrix (§8.4).
/// Only the first two have any implementation in this workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreDurabilityClass {
    /// Volatile in-memory store; process death loses everything.
    PureInMemory,
    /// Deterministic in-process snapshot simulation, no real restart.
    DeterministicSnapshotSimulation,
    /// Local file-backed durable candidate; contract only, not implemented.
    LocalFileDurableCandidate,
    /// SQL transaction candidate; contract only, not implemented.
    SqlTransactionCandidate,
    /// Multi-process authority candidate; contract only, not implemented.
    MultiProcessAuthorityCandidate,
}

impl StoreDurabilityClass {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PureInMemory => "PURE_IN_MEMORY",
            Self::DeterministicSnapshotSimulation => "DETERMINISTIC_SNAPSHOT_SIMULATION",
            Self::LocalFileDurableCandidate => "LOCAL_FILE_DURABLE_CANDIDATE",
            Self::SqlTransactionCandidate => "SQL_TRANSACTION_CANDIDATE",
            Self::MultiProcessAuthorityCandidate => "MULTI_PROCESS_AUTHORITY_CANDIDATE",
        }
    }

    /// Whether any implementation exists in this workspace.
    #[must_use]
    pub const fn is_implemented(self) -> bool {
        matches!(
            self,
            Self::PureInMemory | Self::DeterministicSnapshotSimulation
        )
    }
}

/// Monotonic store revision used by CAS checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StoreRevision(u64);

impl StoreRevision {
    /// The initial revision of an empty store.
    #[must_use]
    pub const fn initial() -> Self {
        Self(0)
    }

    /// Numeric value.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Owner fence: one admitted writer identity at one ownership generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerFence {
    owner_id: String,
    generation: u64,
}

impl OwnerFence {
    /// Creates a fence for an owner at one generation.
    #[must_use]
    pub fn new(owner_id: &str, generation: u64) -> Self {
        Self {
            owner_id: owner_id.to_string(),
            generation,
        }
    }

    /// Bound owner id.
    #[must_use]
    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }

    /// Ownership generation.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

/// One proposed transactional write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionCommitCandidate {
    /// Idempotent transaction identity.
    pub transaction_identity: String,
    /// Revision the writer observed; CAS precondition.
    pub expected_revision: StoreRevision,
    /// Owner fence the writer was admitted under.
    pub owner_fence: OwnerFence,
    /// Deterministic digest of the committed payload.
    pub payload_digest: String,
}

/// Recovery query for one transaction identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionRecoveryQuery {
    /// Transaction identity to locate.
    pub transaction_identity: String,
}

/// The outcome of one commit attempt against a store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransactionCommitOutcome {
    /// The candidate was published at one revision.
    Committed {
        /// Transaction identity.
        transaction_identity: String,
        /// Store revision after the commit.
        revision: StoreRevision,
        /// Deterministic commit identity.
        commit_identity: String,
    },
    /// The expected revision no longer matches the current revision.
    CasConflict {
        /// Revision the writer observed.
        expected: StoreRevision,
        /// Revision currently held.
        current: StoreRevision,
    },
    /// The owner fence was superseded by a takeover.
    FenceRejected {
        /// Rejected owner id.
        owner_id: String,
    },
    /// The identity already exists with different payload material.
    IdentityConflict {
        /// Conflicting transaction identity.
        transaction_identity: String,
    },
    /// The durability class cannot serve the request yet.
    UnsupportedDurability {
        /// Class that would be required.
        capability: StoreDurabilityClass,
    },
}

impl TransactionCommitOutcome {
    /// Machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Committed { .. } => "COMMITTED",
            Self::CasConflict { .. } => "CAS_CONFLICT",
            Self::FenceRejected { .. } => "FENCE_REJECTED",
            Self::IdentityConflict { .. } => "IDENTITY_CONFLICT",
            Self::UnsupportedDurability { .. } => "UNSUPPORTED_DURABILITY",
        }
    }
}

/// Recovery classification returned by a store query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreRecoveryClassification {
    /// The store holds a committed record for the identity.
    CommittedInModel {
        /// Commit identity recorded at publication.
        commit_identity: String,
    },
    /// The identity is unknown; NOT_APPLIED cannot be inferred.
    UnknownTransaction,
    /// Volatile store state was destroyed.
    VolatileStateLost,
    /// A durable answer was requested but cannot be produced.
    ProductionDurableUnverified,
}

impl StoreRecoveryClassification {
    /// Machine token.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::CommittedInModel { .. } => "COMMITTED_IN_MODEL",
            Self::UnknownTransaction => "OUTCOME_UNKNOWN",
            Self::VolatileStateLost => "VOLATILE_STATE_LOST",
            Self::ProductionDurableUnverified => "PRODUCTION_DURABLE_UNVERIFIED",
        }
    }
}

/// Production durability claims that no implemented class may accept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurabilityClaim {
    /// An fsync was claimed successful.
    FsyncSucceeded,
    /// A durable commit ACK was claimed.
    DurableCommitAck,
    /// A process restart recovery was claimed.
    ProcessRestartRecovered,
    /// Production linearization was claimed verified.
    ProductionLinearizationVerified,
}

impl DurabilityClaim {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FsyncSucceeded => "fsync_succeeded",
            Self::DurableCommitAck => "durable_commit_ack",
            Self::ProcessRestartRecovered => "process_restart_recovered",
            Self::ProductionLinearizationVerified => "production_linearization_verified",
        }
    }
}

/// The storage contract a transaction backend must satisfy. The trait is
/// safe to implement outside the crate for testing, but every implemented
/// method must keep the single-publication and unsupported-durability
/// rules of the reference store.
pub trait TransactionStateStore {
    /// Durability class of the implementation.
    fn durability_class(&self) -> StoreDurabilityClass;

    /// Current store revision.
    fn current_revision(&self) -> StoreRevision;

    /// Current owner fence.
    fn current_owner_fence(&self) -> &OwnerFence;

    /// Validates a candidate without mutating state (CAS + fence checks).
    ///
    /// # Errors
    /// TIV-030 on a CAS mismatch, TIV-031 on a rejected owner fence.
    fn prepare(&self, candidate: &TransactionCommitCandidate) -> Result<(), TIV>;

    /// Validates and publishes a candidate in one step. Rejected
    /// candidates mutate nothing.
    fn commit(&mut self, candidate: TransactionCommitCandidate) -> TransactionCommitOutcome;

    /// Query-only recovery lookup; never triggers re-execution.
    fn query(&self, query: &TransactionRecoveryQuery) -> StoreRecoveryClassification;

    /// Evaluates a production durability claim. Implemented classes must
    /// reject every claim (TIV-029/TIV-032).
    ///
    /// # Errors
    /// Always an unsupported-durability error in this workspace.
    fn durability_claim(&self, claim: DurabilityClaim) -> Result<(), TIV>;
}

/// One stored commit record inside the reference store.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredCommit {
    revision: StoreRevision,
    payload_digest: String,
    commit_identity: String,
}

/// The deterministic in-memory reference implementation. It owns only
/// transaction records plus their CAS/fence state: no workflow state, no
/// journal, no second authority machine.
#[derive(Debug, Clone)]
pub struct InMemoryTransactionStateStore {
    class: StoreDurabilityClass,
    revision: StoreRevision,
    fence: OwnerFence,
    committed: BTreeMap<String, StoredCommit>,
    volatile_lost: bool,
}

impl InMemoryTransactionStateStore {
    /// Creates a pure in-memory store for one initial owner.
    #[must_use]
    pub fn new_in_memory(initial_owner: &str) -> Self {
        Self {
            class: StoreDurabilityClass::PureInMemory,
            revision: StoreRevision::initial(),
            fence: OwnerFence::new(initial_owner, 1),
            committed: BTreeMap::new(),
            volatile_lost: false,
        }
    }

    /// Creates a store classified as deterministic snapshot simulation;
    /// behavior stays in-process, only the evidence label differs.
    #[must_use]
    pub fn new_snapshot_simulation(initial_owner: &str) -> Self {
        let mut store = Self::new_in_memory(initial_owner);
        store.class = StoreDurabilityClass::DeterministicSnapshotSimulation;
        store
    }

    /// Test-model ownership takeover: supersedes the current fence so every
    /// older writer is rejected afterwards (AR-09).
    #[cfg(test)]
    pub(crate) fn simulate_owner_takeover(&mut self, new_owner: &str) -> OwnerFence {
        let next = self.fence.generation + 1;
        self.fence = OwnerFence::new(new_owner, next);
        self.fence.clone()
    }

    /// Marks the volatile plane as destroyed (AT-10/AT-11 style recovery).
    #[cfg(test)]
    pub(crate) fn simulate_volatile_loss(&mut self) {
        self.volatile_lost = true;
    }

    fn commit_identity(transaction_identity: &str, revision: StoreRevision) -> String {
        crate::integrity::hash_frames(
            "af-audit-runtime/transaction-store-commit/1-draft",
            &[
                transaction_identity.as_bytes(),
                revision.raw().to_string().as_bytes(),
            ],
        )
        .as_hex()
        .to_string()
    }
}

impl TransactionStateStore for InMemoryTransactionStateStore {
    fn durability_class(&self) -> StoreDurabilityClass {
        self.class
    }

    fn current_revision(&self) -> StoreRevision {
        self.revision
    }

    fn current_owner_fence(&self) -> &OwnerFence {
        &self.fence
    }

    fn prepare(&self, candidate: &TransactionCommitCandidate) -> Result<(), TIV> {
        if candidate.owner_fence != self.fence {
            return Err(TIV::StoreOwnerFenceRejected);
        }
        if candidate.expected_revision != self.revision {
            return Err(TIV::StoreCandidateCasConflict);
        }
        Ok(())
    }

    fn commit(&mut self, candidate: TransactionCommitCandidate) -> TransactionCommitOutcome {
        // Idempotent redelivery: same identity with the same payload returns
        // the stored record without advancing the revision.
        if let Some(existing) = self.committed.get(&candidate.transaction_identity) {
            if existing.payload_digest == candidate.payload_digest {
                return TransactionCommitOutcome::Committed {
                    transaction_identity: candidate.transaction_identity,
                    revision: existing.revision,
                    commit_identity: existing.commit_identity.clone(),
                };
            }
            return TransactionCommitOutcome::IdentityConflict {
                transaction_identity: candidate.transaction_identity,
            };
        }
        if let Err(error) = self.prepare(&candidate) {
            return match error {
                TIV::StoreCandidateCasConflict => TransactionCommitOutcome::CasConflict {
                    expected: candidate.expected_revision,
                    current: self.revision,
                },
                TIV::StoreOwnerFenceRejected => TransactionCommitOutcome::FenceRejected {
                    owner_id: candidate.owner_fence.owner_id().to_string(),
                },
                // `prepare` only produces the two structural codes above.
                _ => TransactionCommitOutcome::UnsupportedDurability {
                    capability: StoreDurabilityClass::MultiProcessAuthorityCandidate,
                },
            };
        }
        let next = StoreRevision(self.revision.0 + 1);
        let commit_identity = Self::commit_identity(&candidate.transaction_identity, next);
        self.committed.insert(
            candidate.transaction_identity.clone(),
            StoredCommit {
                revision: next,
                payload_digest: candidate.payload_digest,
                commit_identity: commit_identity.clone(),
            },
        );
        self.revision = next;
        TransactionCommitOutcome::Committed {
            transaction_identity: candidate.transaction_identity,
            revision: next,
            commit_identity,
        }
    }

    fn query(&self, query: &TransactionRecoveryQuery) -> StoreRecoveryClassification {
        if self.volatile_lost {
            return StoreRecoveryClassification::VolatileStateLost;
        }
        match self.committed.get(&query.transaction_identity) {
            Some(record) => StoreRecoveryClassification::CommittedInModel {
                commit_identity: record.commit_identity.clone(),
            },
            None => StoreRecoveryClassification::UnknownTransaction,
        }
    }

    fn durability_claim(&self, claim: DurabilityClaim) -> Result<(), TIV> {
        // No implemented class can make any of these claims truthfully.
        match claim {
            DurabilityClaim::DurableCommitAck
            | DurabilityClaim::FsyncSucceeded
            | DurabilityClaim::ProcessRestartRecovered => Err(TIV::DurableCapabilityUnsupported),
            DurabilityClaim::ProductionLinearizationVerified => {
                Err(TIV::InMemoryCommitMasqueradesDurable)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(
        store: &InMemoryTransactionStateStore,
        id: &str,
        digest: &str,
    ) -> TransactionCommitCandidate {
        TransactionCommitCandidate {
            transaction_identity: id.to_string(),
            expected_revision: store.current_revision(),
            owner_fence: store.current_owner_fence().clone(),
            payload_digest: digest.to_string(),
        }
    }

    #[test]
    fn capability_matrix_implements_only_two_classes() {
        assert!(StoreDurabilityClass::PureInMemory.is_implemented());
        assert!(StoreDurabilityClass::DeterministicSnapshotSimulation.is_implemented());
        assert!(!StoreDurabilityClass::LocalFileDurableCandidate.is_implemented());
        assert!(!StoreDurabilityClass::SqlTransactionCandidate.is_implemented());
        assert!(!StoreDurabilityClass::MultiProcessAuthorityCandidate.is_implemented());
    }

    #[test]
    fn commit_advances_revision_and_redelivery_is_idempotent() {
        let mut store = InMemoryTransactionStateStore::new_in_memory("owner-1");
        let first = store.commit(candidate(&store, "tx-1", "digest-a"));
        match first {
            TransactionCommitOutcome::Committed { revision, .. } => {
                assert_eq!(revision.raw(), 1);
            }
            other => panic!("expected commit, got {other:?}"),
        }
        assert_eq!(store.current_revision().raw(), 1);
        let redelivered = store.commit(candidate(&store, "tx-1", "digest-a"));
        // Redelivery carries the now-current revision and stays idempotent.
        assert!(matches!(
            redelivered,
            TransactionCommitOutcome::Committed { .. }
        ));
        assert_eq!(store.current_revision().raw(), 1);
    }

    #[test]
    fn conflicting_payload_same_identity_is_rejected() {
        let mut store = InMemoryTransactionStateStore::new_in_memory("owner-1");
        store.commit(candidate(&store, "tx-2", "digest-a"));
        let outcome = store.commit(candidate(&store, "tx-2", "digest-b"));
        assert_eq!(outcome.as_str(), "IDENTITY_CONFLICT");
        assert_eq!(store.current_revision().raw(), 1);
    }

    #[test]
    fn ar09_owner_takeover_rejects_the_old_fence() {
        let mut store = InMemoryTransactionStateStore::new_in_memory("owner-1");
        let stale = store.current_owner_fence().clone();
        store.simulate_owner_takeover("owner-2");
        let mut stale_candidate = candidate(&store, "tx-3", "digest-c");
        stale_candidate.owner_fence = stale;
        let outcome = store.commit(stale_candidate);
        assert_eq!(outcome.as_str(), "FENCE_REJECTED");
        assert_eq!(store.current_revision().raw(), 0);
    }

    #[test]
    fn ar10_stale_expected_revision_is_a_cas_conflict() {
        let mut store = InMemoryTransactionStateStore::new_in_memory("owner-1");
        store.commit(candidate(&store, "tx-4", "digest-d"));
        let mut stale = candidate(&store, "tx-5", "digest-e");
        stale.expected_revision = StoreRevision::initial();
        let outcome = store.commit(stale);
        assert_eq!(outcome.as_str(), "CAS_CONFLICT");
    }

    #[test]
    fn recovery_query_distinguishes_unknown_and_volatile_loss() {
        let mut store = InMemoryTransactionStateStore::new_in_memory("owner-1");
        store.commit(candidate(&store, "tx-6", "digest-f"));
        let query = TransactionRecoveryQuery {
            transaction_identity: "tx-6".to_string(),
        };
        assert_eq!(store.query(&query).as_str(), "COMMITTED_IN_MODEL");
        let missing = TransactionRecoveryQuery {
            transaction_identity: "nope".to_string(),
        };
        assert_eq!(store.query(&missing).as_str(), "OUTCOME_UNKNOWN");
        store.simulate_volatile_loss();
        assert_eq!(store.query(&query).as_str(), "VOLATILE_STATE_LOST");
    }

    #[test]
    fn all_four_durability_claims_are_rejected() {
        let store = InMemoryTransactionStateStore::new_in_memory("owner-1");
        for claim in [
            DurabilityClaim::FsyncSucceeded,
            DurabilityClaim::DurableCommitAck,
            DurabilityClaim::ProcessRestartRecovered,
            DurabilityClaim::ProductionLinearizationVerified,
        ] {
            let error = store.durability_claim(claim).unwrap_err();
            assert!(
                matches!(
                    error,
                    TIV::DurableCapabilityUnsupported | TIV::InMemoryCommitMasqueradesDurable
                ),
                "claim {} rejected with {}",
                claim.as_str(),
                error.code()
            );
        }
    }
}
