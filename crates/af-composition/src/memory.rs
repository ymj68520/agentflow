//! Experimental, process-local memory interface.
//!
//! # Status: EXPERIMENTAL / IN-PROCESS / NOT A FROZEN CONTRACT
//!
//! The formal composition contract has no long-term memory component yet:
//! context is a value port and the journal is the only workflow semantic
//! truth. This module therefore supplies the smallest useful **process-local
//! scratchpad** so harness experiments have an explicit place to keep
//! session-scoped notes, while making every boundary visible:
//!
//! * it is **not** wired into the reference reducer, the durability store, or
//!   the canonical journal — a write here never appears in a run's journal or
//!   replay and cannot influence a reducer decision;
//! * it is **not durable** and is released when the process (or the owning
//!   session) drops it — cross-process memory is blocked, exactly like
//!   cross-process checkpoint restore;
//! * it is **bounded**: over-capacity writes fail closed instead of growing
//!   without limit;
//! * it stores owned strings only, never [`af_core::Value`] envelopes, so it
//!   cannot masquerade as a typed semantic binding.
//!
//! Nothing here may be described as verified long-term memory or a production
//! memory subsystem.

use crate::error::CompositionError;
use std::collections::BTreeMap;

/// Fixed capacity of one scratchpad, matching the editor's bounded prototype.
pub const EXPERIMENTAL_MEMORY_CAPACITY: usize = 256;
/// Maximum length in bytes of one key or value.
pub const EXPERIMENTAL_ENTRY_LIMIT: usize = 4096;

/// A bounded, process-local scratchpad owned by one session.
///
/// It is deliberately separate from [`crate::RunRepository`]: run state lives in
/// the durability journal, while this scratchpad is non-semantic working memory.
#[derive(Debug, Default)]
pub struct ExperimentalProcessMemory {
    entries: BTreeMap<String, String>,
}

impl ExperimentalProcessMemory {
    /// Creates an empty scratchpad.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores one session-scoped note. Fails closed on an empty key, an
    /// over-sized key/value, or when the bounded capacity is exhausted.
    ///
    /// # Errors
    /// [`CompositionError`] for an invalid entry or a full scratchpad.
    pub fn put(&mut self, key: &str, value: String) -> Result<(), CompositionError> {
        if key.is_empty() {
            return Err(CompositionError::new(
                "memory_key_rejected",
                "an experimental memory key must not be empty",
            ));
        }
        if key.len() > EXPERIMENTAL_ENTRY_LIMIT || value.len() > EXPERIMENTAL_ENTRY_LIMIT {
            return Err(CompositionError::new(
                "memory_entry_too_large",
                "experimental memory entries are size-bounded",
            ));
        }
        if !self.entries.contains_key(key) && self.entries.len() >= EXPERIMENTAL_MEMORY_CAPACITY {
            return Err(CompositionError::new(
                "memory_capacity_exceeded",
                "the experimental process memory is full; no unbounded growth is allowed",
            ));
        }
        self.entries.insert(key.to_owned(), value);
        Ok(())
    }

    /// Reads one note, or `None` when the key was never written.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    /// Number of stored notes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the scratchpad holds no notes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// A bounded, key-sorted window over the notes. `offset` skips that many
    /// keys; a clamped `limit` bounds the page. This is explicit windowing
    /// over an in-process map, not an eviction policy.
    #[must_use]
    pub fn window(&self, offset: usize, limit: usize) -> Vec<(&str, &str)> {
        self.entries
            .iter()
            .skip(offset)
            .take(limit.max(1))
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect()
    }

    /// Releases every note. The scratchpad stays usable afterwards.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_scratchpad_stores_and_clears() {
        let mut memory = ExperimentalProcessMemory::new();
        assert!(memory.is_empty());
        memory.put("topic", "tide".to_owned()).expect("put");
        assert_eq!(memory.get("topic"), Some("tide"));
        assert_eq!(memory.get("missing"), None);
        assert_eq!(memory.len(), 1);
        memory.clear();
        assert!(memory.is_empty());
    }

    #[test]
    fn over_capacity_and_oversized_entries_fail_closed() {
        let mut memory = ExperimentalProcessMemory::new();
        for index in 0..EXPERIMENTAL_MEMORY_CAPACITY {
            memory
                .put(&format!("key-{index}"), "v".to_owned())
                .expect("within capacity");
        }
        let full = memory.put("one-more", "v".to_owned());
        assert_eq!(
            full.expect_err("capacity").code(),
            "memory_capacity_exceeded"
        );
        let empty = memory.put("", "v".to_owned());
        assert_eq!(empty.expect_err("empty key").code(), "memory_key_rejected");
        let large = memory.put("big", "x".repeat(EXPERIMENTAL_ENTRY_LIMIT + 1));
        assert_eq!(large.expect_err("large").code(), "memory_entry_too_large");
    }
}
