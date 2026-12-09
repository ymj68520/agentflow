//! Checkpoint / Recovery Acceleration (v6 §24.19, §6.6).
//!
//! Authority priority is fixed:
//! `RunManifest + EpochManifest + PlanCore + Canonical Journal + Normative
//! Reducer > Checkpoint`. A checkpoint is a derived acceleration cache tied
//! to one committed turn boundary — never an independent truth, never a new
//! semantic genesis, and never an authorization for journal prefix deletion.
//!
//! A snapshot binds: run identity, `ExecutionEpoch`, plan pin (IR digest +
//! pinned semantics version + attempt bound), processed journal seq, journal
//! anchor, state schema identity, the `SemanticExecutionState` snapshot and
//! its deterministic strong object closure digest.
//!
//! **Forbidden content** (v6 §24.7/§24.19 — enforced structurally: the
//! fields do not exist on this type): `RunOwnershipLease`,
//! `JournalWriterFence`, `AttemptLease`, `WorkerSession`,
//! `CredentialLease`/raw secrets, queue positions, scheduler capacity,
//! trace/audit projections.
//!
//! Validation and fallback: an invalid, stale or unknown-version checkpoint
//! may be rejected and recovery falls back to an earlier checkpoint or to
//! `RunStarted` genesis. Unknown **journal** content, by contrast, is always
//! fail closed — it is never skipped like a cache miss.

use crate::journal::JournalEventEnvelope;
use crate::projection::SemanticStateProjection;
use af_reference_interpreter::ReferenceSemanticState;

/// INTERNAL DRAFT state-schema identity of this model. No
/// `SemanticExecutionState` AFIDL exists; this constant only lets the
/// checkpoint validation distinguish known schemas from unknown ones.
pub const STATE_SCHEMA_IDENTITY: &str = "agentflow.internal.semantic-execution-state-model/0-draft";

/// The only snapshot schema version this model can verify. Snapshots
/// written by any other version are a cache-miss style fallback.
pub const CURRENT_CHECKPOINT_SCHEMA_VERSION: u32 = 1;

/// The pinned plan identity a checkpoint binds to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanPin {
    /// Semantic IR digest hex of the pinned plan document.
    pub ir_digest_hex: String,
    /// The exact pinned semantics version (`SpecificationId`).
    pub semantics_version: String,
    /// The pinned task-attempt bound.
    pub max_task_attempts: u32,
}

/// Journal anchor binding: head seq + chained integrity digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalAnchor {
    pub journal_seq: u64,
    pub anchor_digest: [u8; 32],
}

/// One checkpoint snapshot (internal model of `CheckpointStateSnapshot`).
#[derive(Debug, Clone)]
pub struct CheckpointStateSnapshot {
    /// Snapshot schema version; an unknown version is a cache-miss style
    /// fallback, never a semantic failure.
    pub schema_version: u32,
    pub run_id: String,
    pub execution_epoch: u64,
    pub plan: PlanPin,
    /// The committed turn this checkpoint corresponds to.
    pub processed_journal_seq: u64,
    pub journal_anchor: JournalAnchor,
    pub state_schema_identity: &'static str,
    /// The `SemanticExecutionState` snapshot (internal representation).
    pub state: ReferenceSemanticState,
    /// Strong object closure: digest over the typed projection of `state`.
    pub state_projection_digest: [u8; 32],
}

/// Why a checkpoint was rejected during validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckpointRejection {
    /// Unknown snapshot schema version → fallback to an earlier checkpoint
    /// or genesis (never a fail-closed semantic error).
    UnknownSchemaVersion {
        version: u32,
    },
    RunIdentityMismatch,
    EpochMismatch,
    PlanMismatch,
    /// The anchor claims a journal position beyond the committed head, or
    /// the chained anchor digest does not match the journal at that seq.
    AnchorMismatch,
    /// The strong object closure digest does not match the snapshot state
    /// (torn write / corruption).
    ClosureMismatch,
    /// Unknown state schema identity.
    UnknownStateSchema,
}

impl CheckpointStateSnapshot {
    /// Creates a validated snapshot at a committed turn boundary. The
    /// caller (store) has already verified the boundary and the fence.
    #[must_use]
    pub fn create(
        schema_version: u32,
        run_id: &str,
        execution_epoch: u64,
        plan: PlanPin,
        processed_journal_seq: u64,
        journal_anchor: JournalAnchor,
        state: ReferenceSemanticState,
    ) -> Self {
        let projection = SemanticStateProjection::of(&state);
        Self {
            schema_version,
            run_id: run_id.to_owned(),
            execution_epoch,
            plan,
            processed_journal_seq,
            journal_anchor,
            state_schema_identity: STATE_SCHEMA_IDENTITY,
            state_projection_digest: projection.digest(),
            state,
        }
    }

    /// Validates this snapshot against the current authoritative durable
    /// state: identity, epoch, plan pin, anchor position and chained
    /// digest, schema identity, and the strong object closure.
    ///
    /// # Errors
    /// The matching [`CheckpointRejection`] — checkpoints fail *closed into
    /// fallback* (an earlier checkpoint or genesis), while unknown journal
    /// content fails closed without fallback.
    pub fn validate(
        &self,
        run_id: &str,
        execution_epoch: u64,
        plan: &PlanPin,
        journal: &[JournalEventEnvelope],
    ) -> Result<(), CheckpointRejection> {
        if self.schema_version != CURRENT_CHECKPOINT_SCHEMA_VERSION {
            return Err(CheckpointRejection::UnknownSchemaVersion {
                version: self.schema_version,
            });
        }
        if self.run_id != run_id {
            return Err(CheckpointRejection::RunIdentityMismatch);
        }
        if self.execution_epoch != execution_epoch {
            return Err(CheckpointRejection::EpochMismatch);
        }
        if &self.plan != plan {
            return Err(CheckpointRejection::PlanMismatch);
        }
        if self.state_schema_identity != STATE_SCHEMA_IDENTITY {
            return Err(CheckpointRejection::UnknownStateSchema);
        }
        // Anchor must name a committed journal position whose chained
        // digest matches.
        let position = usize::try_from(self.journal_anchor.journal_seq).unwrap_or(usize::MAX);
        if position > journal.len() {
            return Err(CheckpointRejection::AnchorMismatch);
        }
        if position > 0 {
            let envelope = &journal[position - 1];
            let mut bytes = Vec::new();
            bytes.extend_from_slice(b"anchor");
            bytes.extend_from_slice(&envelope.integrity_digest());
            if crate::journal::internal_sha2(&bytes) != self.journal_anchor.anchor_digest {
                return Err(CheckpointRejection::AnchorMismatch);
            }
        } else if self.journal_anchor.journal_seq == 0
            && self.journal_anchor.anchor_digest != crate::journal::internal_sha2(b"anchor/empty")
        {
            return Err(CheckpointRejection::AnchorMismatch);
        }
        // Strong object closure.
        let projection = SemanticStateProjection::of(&self.state);
        if projection.digest() != self.state_projection_digest {
            return Err(CheckpointRejection::ClosureMismatch);
        }
        Ok(())
    }
}

/// Selects the highest valid checkpoint at or below `max_seq` (K ≤ N, v6
/// §24.19): later checkpoints are tried first; the first valid one wins.
#[must_use]
pub fn select_best(
    checkpoints: &[CheckpointStateSnapshot],
    run_id: &str,
    execution_epoch: u64,
    plan: &PlanPin,
    journal: &[JournalEventEnvelope],
    max_seq: u64,
) -> Option<usize> {
    checkpoints
        .iter()
        .enumerate()
        .filter(|(_, snapshot)| snapshot.processed_journal_seq <= max_seq)
        .rev()
        .find(|(_, snapshot)| {
            snapshot
                .validate(run_id, execution_epoch, plan, journal)
                .is_ok()
        })
        .map(|(index, _)| index)
}
