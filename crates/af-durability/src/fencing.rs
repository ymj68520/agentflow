//! Writer fencing and run ownership (v6 §24.18): five distinct generation
//! kinds that must never share one generic counter, a linearized ownership
//! record, and stale-owner write rejection.
//!
//! Distinction matrix (each is its own type; no `type Generation = u64`
//! alias is shared between them):
//!
//! | kind | semantic scope |
//! |---|---|
//! | [`ExecutionEpoch`] | semantic migration (Plan/WorkflowVersion change) |
//! | [`RunOwnerGeneration`] | canonical interpreter ownership transfer |
//! | [`JournalWriterFence`] | the canonical storage write authority derived from ownership |
//! | [`CommandDispatchGeneration`] | outbox dispatcher ownership generation |
//! | [`AttemptExecutionGeneration`] | pre-start physical dispatch generation |
//!
//! `RunStarted(seq=1)` is the only pre-owner canonical event; every seq >= 2
//! append and every `AppendTurn` update requires a fence whose
//! `owner_generation` equals the current `last_owner_generation`. Ownership
//! takeover is linearized through the store's version CAS: an old writer
//! either committed before takeover (visible to the new owner) or is
//! rejected `STALE_OWNER` afterwards — no third outcome.

use crate::error::DurabilityError;
use crate::journal::internal_sha2;

/// Semantic migration generation: a new epoch is created only by a
/// `MigrationApplied` fact on the same Run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExecutionEpoch(pub u64);

/// Canonical interpreter ownership generation: monotonic per Run, never
/// reused (v6 §24.18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RunOwnerGeneration(pub u64);

/// Outbox dispatcher ownership generation (v6 §24.18/§24.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandDispatchGeneration(pub u64);

/// Pre-start physical dispatch generation of one attempt (v6 §24.18/§22.9).
/// Side state only — never part of the canonical semantic state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttemptExecutionGeneration(pub u64);

/// The canonical storage write authority: the current owner presents this
/// fence on every post-`RunStarted` write. It is correctness-critical
/// coordination state and is therefore **forbidden inside checkpoints and
/// the semantic state** (v6 §24.7/§24.19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalWriterFence {
    pub run_id: String,
    pub epoch: ExecutionEpoch,
    pub owner_generation: RunOwnerGeneration,
}

impl JournalWriterFence {
    /// Validates this fence against a run identity and the ownership record.
    ///
    /// # Errors
    /// [`DurabilityError::RunIdentityMismatch`], [`DurabilityError::EpochMismatch`]
    /// or [`DurabilityError::StaleOwner`].
    pub fn validate(
        &self,
        run: &RunIdentity,
        ownership: &RunOwnershipRecord,
    ) -> Result<(), DurabilityError> {
        if self.run_id != run.run_id {
            return Err(DurabilityError::RunIdentityMismatch {
                expected: run.run_id.clone(),
                actual: self.run_id.clone(),
            });
        }
        if self.epoch != run.epoch {
            return Err(DurabilityError::EpochMismatch {
                expected: run.epoch.0,
                actual: self.epoch.0,
            });
        }
        if self.owner_generation != ownership.last_owner_generation || ownership.holder.is_none() {
            return Err(DurabilityError::StaleOwner);
        }
        Ok(())
    }
}

/// Per-Run durable identity (the store is per-Run; cross-Run crosstalk is
/// rejected at every ingress).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunIdentity {
    pub run_id: String,
    pub epoch: ExecutionEpoch,
}

/// Correctness-critical ownership coordination state (v6 §24.18). The
/// generation is monotonic and never reused; `holder` is the current owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOwnershipRecord {
    pub last_owner_generation: RunOwnerGeneration,
    pub holder: Option<String>,
}

impl RunOwnershipRecord {
    /// A fresh record: no owner yet; generation starts at 0 and only
    /// [`RunOwnershipRecord::acquire`] advances it.
    #[must_use]
    pub const fn fresh() -> Self {
        Self {
            last_owner_generation: RunOwnerGeneration(0),
            holder: None,
        }
    }

    /// Linearized acquire: `generation + 1`, never reused. The caller is
    /// responsible for CAS-serializing concurrent acquires (the store does
    /// this through its version check).
    pub fn acquire(&mut self, holder: &str) -> RunOwnerGeneration {
        let next = RunOwnerGeneration(self.last_owner_generation.0 + 1);
        self.last_owner_generation = next;
        self.holder = Some(holder.to_owned());
        next
    }

    /// The fence the current holder would present for `run` (invalid while
    /// `holder` is `None`).
    #[must_use]
    pub fn fence_for(&self, run: &RunIdentity) -> JournalWriterFence {
        JournalWriterFence {
            run_id: run.run_id.clone(),
            epoch: run.epoch,
            owner_generation: self.last_owner_generation,
        }
    }

    /// The digest binding of an ownership generation into fence bookkeeping
    /// (internal representation only).
    #[must_use]
    pub fn generation_binding(&self, run: &RunIdentity) -> [u8; 32] {
        internal_sha2(
            format!(
                "ownership\x1f{}\x1f{}\x1f{}",
                run.run_id, run.epoch.0, self.last_owner_generation.0
            )
            .as_bytes(),
        )
    }
}
