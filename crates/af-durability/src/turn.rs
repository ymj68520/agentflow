//! `AppendTurn` — the core durable transaction (v6 §24.6, SPEC P5 §6).
//!
//! One runtime turn atomically commits exactly five components:
//!
//! 1. internal decision journal events (the frozen five-decision closure);
//! 2. the new materialized semantic state pointer;
//! 3. the processed journal sequence;
//! 4. runtime command outbox entries;
//! 5. the `TurnCommitDigest`.
//!
//! All-or-nothing is enforced structurally: the store builds a full staged
//! clone and swaps it in a single commit step; no partial component is ever
//! visible.
//!
//! Turn idempotency: `same TurnId + same TurnCommitDigest → idempotent
//! duplicate` (the original result is returned, nothing is committed
//! twice); `same TurnId + different TurnCommitDigest → determinism
//! violation` (fail closed). Stale base versions, stale fences, wrong
//! processed sequences and cross-Run/epoch mixing are rejected.
//!
//! **INTERNAL representations:** `TurnId` (`TurnKey`) and
//! `TurnCommitDigest` derivations are not frozen; they are plain internal
//! encodings — no new public digest domain is registered and no wire
//! schema is claimed.
//!
//! The reducer boundary (SPEC P5 §6.2): this transaction layer only enforces
//! consistency and persistence semantics — it never decides workflow
//! branch/retry/loop. Turn proposals are built *outside* the store by the
//! independently verifiable reference path and injected through the
//! restricted proposal interface; the P4 reference interpreter is used for
//! proposal verification, never as a production reducer.

use crate::fencing::RunOwnerGeneration;
use crate::journal::internal_sha2;
use crate::outbox::{CommandId, CommandSlotKey};
use crate::projection::SemanticStateProjection;
use af_reference_interpreter::{CommandPayload, EventPayload, ReferenceSemanticState};

/// INTERNAL `TurnId` representation: `(run, epoch, turn_no)` with a
/// monotonic per-Run turn number. Not a wire identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TurnKey {
    pub run_id: String,
    pub epoch: u64,
    pub turn_no: u64,
}

impl TurnKey {
    #[must_use]
    pub fn label(&self) -> String {
        format!("{}/{}/{}", self.run_id, self.epoch, self.turn_no)
    }
}

/// INTERNAL `TurnCommitDigest`: plain SHA-256 over the canonical encoding of
/// the five committed components plus their base references. Not a frozen
/// digest and not a registered domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnCommitDigest(pub [u8; 32]);

impl TurnCommitDigest {
    #[must_use]
    pub fn hex(&self) -> String {
        hex::encode(self.0)
    }
}

/// One proposed turn, injected through the restricted internal interface
/// (SPEC P5 §6.2). The store validates it structurally; its semantic
/// correctness is established outside the store by the independently
/// verified reference path (P4 reducer/replay) before injection.
#[derive(Debug, Clone)]
pub struct TurnProposal {
    pub turn: TurnKey,
    /// Store version the proposal was computed on (CAS base).
    pub base_version: u64,
    /// The writer fence generation used for this commit.
    pub fence_generation: RunOwnerGeneration,
    /// The accepted external fact this turn interprets (`None` for
    /// no-event scheduling turns).
    pub external_seq: Option<u64>,
    /// Internal decision events `(event_key, payload)` — only the frozen
    /// five-decision closure is legal.
    pub decisions: Vec<(String, EventPayload)>,
    /// The proposed new materialized semantic state (opaque to the store;
    /// never mutated through the storage side).
    pub state_after: ReferenceSemanticState,
    /// Proposed processed journal seq (= head after this turn's decisions).
    pub processed_seq_after: u64,
    /// Runtime commands `(slot, payload)` — only the frozen 11-command
    /// closure is legal.
    pub commands: Vec<(CommandSlotKey, CommandPayload)>,
}

impl TurnProposal {
    /// INTERNAL digest over the full proposal content (idempotency key
    /// content).
    #[must_use]
    pub fn commit_digest(&self) -> TurnCommitDigest {
        use std::fmt::Write as _;
        let projection = SemanticStateProjection::of(&self.state_after);
        let mut material = String::new();
        let _ = writeln!(
            material,
            "turn\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\n",
            self.turn.run_id,
            self.turn.epoch,
            self.turn.turn_no,
            self.base_version,
            self.fence_generation.0,
            self.external_seq
                .map_or("none".to_owned(), |seq| seq.to_string())
        );
        for (key, payload) in &self.decisions {
            let _ = writeln!(material, "decision\x1f{key}\x1f{payload:?}\n");
        }
        let _ = writeln!(material, "state\x1f{}\n", hex::encode(projection.digest()));
        let _ = writeln!(material, "processed\x1f{}\n", self.processed_seq_after);
        for (slot, payload) in &self.commands {
            let _ = writeln!(
                material,
                "command\x1f{}\x1f{}\x1f{:?}\n",
                slot.0,
                payload.command(),
                payload
            );
        }
        TurnCommitDigest(internal_sha2(material.as_bytes()))
    }
}

/// The durable record of one committed turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedTurn {
    pub turn: TurnKey,
    pub digest: TurnCommitDigest,
    pub external_seq: Option<u64>,
    /// `(journal_seq, event_key)` of this turn's internal decisions.
    pub decision_events: Vec<(u64, String)>,
    pub processed_seq: u64,
    pub command_ids: Vec<CommandId>,
    /// Projection digest of the committed state pointer.
    pub state_projection_digest: [u8; 32],
}

/// Outcome of a commit attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnCommitOutcome {
    /// The turn committed atomically.
    Committed(Box<CommittedTurn>),
    /// Same `TurnId` + same digest: idempotent duplicate — the original
    /// record is returned, nothing is committed twice.
    IdempotentDuplicate(Box<CommittedTurn>),
}
