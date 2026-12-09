//! Early-signal mailbox views (v6 §4.4, §22.7, §24.9; SPEC P7 §6).
//!
//! The mailbox itself is canonical P4 state (`ReferenceSemanticState::mailbox`,
//! ordered by `journal_seq`); this module adds only derived read-only views
//! and the journal-only reconstruction proof: "the suspended wait and
//! unconsumed mailbox entries are reconstructable from the canonical Journal
//! alone" (opcode sheets, AWAIT sheet). Nothing here is a second truth.

use af_core::Value;
use af_durability::DurabilityStore;
use af_reference_interpreter::{MailboxSignal, ReferenceSemanticState};

/// One signal reconstructed purely from canonical journal envelopes.
#[derive(Debug, Clone, PartialEq)]
pub struct ReconstructedSignal {
    pub event_key: String,
    pub journal_seq: u64,
    pub correlation: Value,
}

/// Read-only, canonical-order view over one run's mailbox.
#[derive(Debug)]
pub struct MailboxView<'a> {
    state: &'a ReferenceSemanticState,
}

impl<'a> MailboxView<'a> {
    #[must_use]
    pub fn of(state: &'a ReferenceSemanticState) -> Self {
        Self { state }
    }

    /// All mailbox entries in canonical (journal_seq) order.
    pub fn entries(&self) -> impl Iterator<Item = &MailboxSignal> {
        self.state.mailbox.iter()
    }

    /// Unconsumed entries in canonical order.
    pub fn pending(&self) -> impl Iterator<Item = &MailboxSignal> {
        self.state.mailbox.iter().filter(|signal| !signal.consumed)
    }

    /// The first unconsumed signal matching `correlation` in JournalSeq
    /// order (single-consumer: exactly the reducer's match rule).
    #[must_use]
    pub fn first_match(&self, correlation: &Value) -> Option<&MailboxSignal> {
        self.state
            .mailbox
            .iter()
            .find(|signal| !signal.consumed && signal.correlation == *correlation)
    }

    /// Number of signals already consumed (each at most once).
    #[must_use]
    pub fn consumed_count(&self) -> usize {
        self.state
            .mailbox
            .iter()
            .filter(|signal| signal.consumed)
            .count()
    }

    /// `true` when entries are strictly ordered by journal_seq (v6 §24.9).
    #[must_use]
    pub fn is_canonically_ordered(&self) -> bool {
        self.state
            .mailbox
            .windows(2)
            .all(|pair| pair[0].journal_seq < pair[1].journal_seq)
    }

    /// `true` when no accepted EventKey appears twice (P5 key dedupe is the
    /// authoritative mechanism; this re-derives it from semantic state).
    #[must_use]
    pub fn keys_are_unique(&self) -> bool {
        let mut seen: Vec<&str> = Vec::new();
        for signal in &self.state.mailbox {
            if seen.contains(&signal.event_key.as_str()) {
                return false;
            }
            seen.push(&signal.event_key);
        }
        true
    }
}

/// Reconstructs the accepted-signal list from the canonical Journal alone,
/// considering only committed *and processed* envelopes (an appended but
/// unprocessed stimulus is not yet an interpreted mailbox entry).
#[must_use]
pub fn reconstruct_mailbox_from_journal(store: &DurabilityStore) -> Vec<ReconstructedSignal> {
    let processed = store.state().processed_journal_seq;
    let mut out = Vec::new();
    for envelope in store.journal() {
        if envelope.journal_seq > processed {
            continue;
        }
        if let af_reference_interpreter::EventPayload::SignalAccepted { correlation } =
            &envelope.payload
        {
            out.push(ReconstructedSignal {
                event_key: envelope.event_key.clone(),
                journal_seq: envelope.journal_seq,
                correlation: correlation.clone(),
            });
        }
    }
    out
}

/// Journal-only reconstruction agrees with the semantic mailbox: every
/// accepted signal is present exactly once, in the same order with the same
/// correlation (the consumed flags are reducer-derived, themselves
/// reconstructable by replaying the matches — exercised by recovery tests).
#[must_use]
pub fn reconstruction_matches_state(store: &DurabilityStore) -> bool {
    let reconstructed = reconstruct_mailbox_from_journal(store);
    let state = store.state();
    if reconstructed.len() != state.mailbox.len() {
        return false;
    }
    reconstructed
        .iter()
        .zip(state.mailbox.iter())
        .all(|(from_journal, from_state)| {
            from_journal.event_key == from_state.event_key
                && from_journal.journal_seq == from_state.journal_seq
                && from_journal.correlation == from_state.correlation
        })
}
