//! Canonical Acceptance Gate (v6 §24.6, §22.5).
//!
//! A Run accepts a new external canonical stimulus only when
//! `journal_head_seq == processed_journal_seq`. After an external fact is
//! appended the gate closes (`head == processed + 1`); the fact must be
//! interpreted to quiescence and committed by an `AppendTurn` before the
//! next external fact. Legal runtime windows are therefore
//! `head - processed ∈ {0,1}` — the only exception being internal decision
//! events that an `AppendTurn` appends atomically inside the same turn (the
//! gate invariant is checked at every commit boundary, so the window always
//! holds on committed state).
//!
//! The gate is **derived, never stored**: after any crash its state is
//! recomputed from the authoritative journal and processed sequence.

/// The derived gate state of one Run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AcceptanceGate {
    /// Gate open means no unprocessed external canonical stimulus exists.
    pub open: bool,
    pub head: u64,
    pub processed: u64,
}

impl AcceptanceGate {
    /// Derives the gate from authoritative data (journal head + committed
    /// processed sequence). The internal-decision exception is visible only
    /// inside a staged (uncommitted) turn, so the committed window is always
    /// `{0,1}`.
    #[must_use]
    pub fn derive(journal_head_seq: u64, processed_journal_seq: u64) -> Self {
        let lag = journal_head_seq.saturating_sub(processed_journal_seq);
        Self {
            open: lag == 0,
            head: journal_head_seq,
            processed: processed_journal_seq,
        }
    }

    /// The legal-window invariant `head - processed ∈ {0,1}`.
    #[must_use]
    pub const fn window_legal(&self) -> bool {
        let lag = self.head.saturating_sub(self.processed);
        lag == 0 || lag == 1
    }
}
