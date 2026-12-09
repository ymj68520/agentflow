//! Structured, bounded conversation and context-window dataflow (INTERNAL).
//!
//! The conversation is an explicit, ordered, append-only projection of the
//! facts that feed a model's context port. It is not a memory store and it is
//! not durable: every message originates from an explicit user input or a
//! committed run output. The buffer is bounded by both a message window and an
//! optional byte budget, supports explicit read/append/crop, and keeps typed
//! model-action and tool-observation values distinguishable by role.

use crate::error::CompositionError;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The role of one conversation message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationRole {
    /// An explicit user-supplied task or continuation input.
    User,
    /// A model action/answer derived from a committed run output.
    Model,
    /// A tool observation derived from a committed run output.
    Tool,
    /// A lifecycle/system note (cancel, close, recovery).
    System,
    /// A failure derived from a run's committed error outcome.
    Error,
}

impl ConversationRole {
    /// Stable token for JSON evidence.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Model => "model",
            Self::Tool => "tool",
            Self::System => "system",
            Self::Error => "error",
        }
    }
}

/// One ordered conversation message with provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationMessage {
    /// Monotonic sequence within the conversation, from 1. Sequence values are
    /// stable even after the oldest retained message is cropped.
    pub seq: u64,
    /// Message role.
    pub role: ConversationRole,
    /// Admitted string content.
    pub content: String,
    /// Provenance: `input:<n>`, `run:<run_id>` or `system`.
    pub origin: String,
}

/// Default retained-message window when none is supplied.
pub const DEFAULT_CONVERSATION_WINDOW: usize = 64;

/// A bounded, ordered conversation buffer. One instance belongs to exactly one
/// agent session; two sessions never share a buffer, which gives structural
/// cross-session isolation without any global state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    messages: Vec<ConversationMessage>,
    /// Maximum retained messages; the oldest is dropped past this size.
    window: usize,
    /// Optional total byte budget for retained content.
    byte_budget: Option<usize>,
}

impl Conversation {
    /// Creates an empty conversation with the given message window.
    ///
    /// # Panics
    /// When `window` is zero.
    #[must_use]
    pub fn new(window: usize) -> Self {
        assert!(window > 0, "conversation window must be at least 1");
        Self {
            messages: Vec::new(),
            window,
            byte_budget: None,
        }
    }

    /// Creates an empty conversation with the default window.
    #[must_use]
    pub fn default_window() -> Self {
        Self::new(DEFAULT_CONVERSATION_WINDOW)
    }

    /// Sets a total retained-content byte budget and crops immediately.
    #[must_use]
    pub fn with_byte_budget(mut self, byte_budget: usize) -> Self {
        self.byte_budget = Some(byte_budget);
        self.enforce_bounds();
        self
    }

    /// Appends a message, assigning the next stable sequence. Oldest messages
    /// are dropped to respect the window and byte budget; the canonical run
    /// journal is never affected.
    pub fn push(&mut self, role: ConversationRole, content: String, origin: String) {
        let seq = self.messages.last().map_or(1, |message| message.seq + 1);
        self.messages.push(ConversationMessage {
            seq,
            role,
            content,
            origin,
        });
        self.enforce_bounds();
    }

    /// Every retained message in order.
    pub fn messages(&self) -> &[ConversationMessage] {
        &self.messages
    }

    /// Number of retained messages.
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Whether the buffer is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// Reads a message by its stable sequence, if still retained.
    #[must_use]
    pub fn read(&self, seq: u64) -> Option<&ConversationMessage> {
        self.messages.iter().find(|message| message.seq == seq)
    }

    /// The last `n` retained messages (the context window). Returns everything
    /// when `n` is at least the retained length.
    #[must_use]
    pub fn window_view(&self, n: usize) -> &[ConversationMessage] {
        let start = self.messages.len().saturating_sub(n);
        &self.messages[start..]
    }

    /// Explicitly crops the buffer to its newest `n` messages.
    pub fn crop_to_window(&mut self, n: usize) {
        if n < self.messages.len() {
            let start = self.messages.len() - n;
            self.messages.drain(0..start);
        }
    }

    /// Retains the newest messages whose cumulative content length fits within
    /// `byte_budget`, always keeping at least the newest message.
    pub fn crop_to_bytes(&mut self, byte_budget: usize) {
        let mut total = 0usize;
        let mut keep_from = self.messages.len();
        for index in (0..self.messages.len()).rev() {
            let length = self.messages[index].content.len();
            if total + length > byte_budget && keep_from < self.messages.len() {
                break;
            }
            total += length;
            keep_from = index;
        }
        if keep_from > 0 {
            self.messages.drain(0..keep_from);
        }
    }

    /// All messages of one role, in order.
    pub fn by_role(&self, role: ConversationRole) -> impl Iterator<Item = &ConversationMessage> {
        self.messages
            .iter()
            .filter(move |message| message.role == role)
    }

    /// Renders the retained messages onto the `|`-separated transcript the
    /// existing context-port simulators consume. Tool observations keep their
    /// `obs=` transport prefix so a model adapter can react to them.
    #[must_use]
    pub fn render_transcript(&self) -> String {
        self.messages
            .iter()
            .map(|message| message.content.as_str())
            .collect::<Vec<_>>()
            .join("|")
    }

    /// Stable JSON evidence for the full retained conversation.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "window": self.window,
            "byte_budget": self.byte_budget,
            "messages": self.messages.iter().map(|message| json!({
                "seq": message.seq,
                "role": message.role.as_str(),
                "content": message.content,
                "origin": message.origin,
            })).collect::<Vec<_>>(),
        })
    }

    /// Strictly restores the versioned Session projection without cropping or
    /// renumbering. Invalid role/order/window/byte evidence fails closed.
    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            CompositionError::new("persistent_conversation_rejected", "expected object")
        })?;
        if object
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>()
            != ["window", "byte_budget", "messages"].into_iter().collect()
        {
            return Err(CompositionError::new(
                "persistent_conversation_rejected",
                "unknown or missing Conversation fields",
            ));
        }
        let window = value["window"]
            .as_u64()
            .and_then(|number| usize::try_from(number).ok())
            .filter(|window| *window > 0)
            .ok_or_else(|| {
                CompositionError::new("persistent_conversation_rejected", "invalid window")
            })?;
        let byte_budget = if value["byte_budget"].is_null() {
            None
        } else {
            Some(
                value["byte_budget"]
                    .as_u64()
                    .and_then(|number| usize::try_from(number).ok())
                    .ok_or_else(|| {
                        CompositionError::new(
                            "persistent_conversation_rejected",
                            "invalid byte budget",
                        )
                    })?,
            )
        };
        let rows = value["messages"].as_array().ok_or_else(|| {
            CompositionError::new(
                "persistent_conversation_rejected",
                "messages must be an array",
            )
        })?;
        if rows.len() > window {
            return Err(CompositionError::new(
                "persistent_conversation_rejected",
                "retained messages exceed the declared window",
            ));
        }
        let mut messages = Vec::with_capacity(rows.len());
        let mut previous_seq = 0u64;
        for row in rows {
            let message = row.as_object().ok_or_else(|| {
                CompositionError::new("persistent_conversation_rejected", "message must be object")
            })?;
            if message
                .keys()
                .map(String::as_str)
                .collect::<std::collections::BTreeSet<_>>()
                != ["seq", "role", "content", "origin"].into_iter().collect()
            {
                return Err(CompositionError::new(
                    "persistent_conversation_rejected",
                    "unknown or missing message fields",
                ));
            }
            let seq = row["seq"]
                .as_u64()
                .filter(|seq| *seq > previous_seq)
                .ok_or_else(|| {
                    CompositionError::new(
                        "persistent_conversation_rejected",
                        "message sequence must be strictly increasing and nonzero",
                    )
                })?;
            let role = match row["role"].as_str() {
                Some("user") => ConversationRole::User,
                Some("model") => ConversationRole::Model,
                Some("tool") => ConversationRole::Tool,
                Some("system") => ConversationRole::System,
                Some("error") => ConversationRole::Error,
                _ => {
                    return Err(CompositionError::new(
                        "persistent_conversation_rejected",
                        "unknown message role",
                    ));
                }
            };
            let content = row["content"].as_str().ok_or_else(|| {
                CompositionError::new("persistent_conversation_rejected", "content must be string")
            })?;
            let origin = row["origin"]
                .as_str()
                .filter(|origin| !origin.is_empty())
                .ok_or_else(|| {
                    CompositionError::new(
                        "persistent_conversation_rejected",
                        "origin must be nonempty",
                    )
                })?;
            messages.push(ConversationMessage {
                seq,
                role,
                content: content.to_owned(),
                origin: origin.to_owned(),
            });
            previous_seq = seq;
        }
        let conversation = Self {
            messages,
            window,
            byte_budget,
        };
        let mut bounded = conversation.clone();
        bounded.enforce_bounds();
        if bounded != conversation {
            return Err(CompositionError::new(
                "persistent_conversation_rejected",
                "stored Conversation exceeds its declared bounds",
            ));
        }
        Ok(conversation)
    }

    /// Counts messages by role, used in evidence and tests.
    #[must_use]
    pub fn role_counts(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for message in &self.messages {
            *counts.entry(message.role.as_str()).or_insert(0) += 1;
        }
        counts
    }

    fn enforce_bounds(&mut self) {
        if self.messages.len() > self.window {
            let overflow = self.messages.len() - self.window;
            self.messages.drain(0..overflow);
        }
        if let Some(budget) = self.byte_budget {
            self.crop_to_bytes(budget);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_read_and_window_are_explicit_and_ordered() {
        let mut conversation = Conversation::new(4);
        for index in 1..=6 {
            conversation.push(
                ConversationRole::User,
                format!("task-{index}"),
                format!("input:{index}"),
            );
        }
        // Window keeps the newest four, but sequence numbers stay stable.
        assert_eq!(conversation.len(), 4);
        assert_eq!(conversation.messages().first().unwrap().seq, 3);
        assert_eq!(conversation.read(6).unwrap().content, "task-6");
        assert!(conversation.read(2).is_none(), "cropped message is gone");
        let last_two: Vec<u64> = conversation.window_view(2).iter().map(|m| m.seq).collect();
        assert_eq!(last_two, vec![5, 6]);
    }

    #[test]
    fn byte_budget_keeps_newest_and_never_empties_the_buffer() {
        let mut conversation = Conversation::default_window().with_byte_budget(10);
        conversation.push(
            ConversationRole::Tool,
            "obs=abcdefghij".to_owned(),
            "run:1".into(),
        );
        conversation.push(
            ConversationRole::Tool,
            "obs=short".to_owned(),
            "run:2".into(),
        );
        // The newest message is always retained even after the older is cropped.
        assert_eq!(conversation.len(), 1);
        assert_eq!(conversation.messages()[0].content, "obs=short");
    }

    #[test]
    fn role_filtering_and_transcript_rendering() {
        let mut conversation = Conversation::default_window();
        conversation.push(ConversationRole::User, "question".into(), "input:1".into());
        conversation.push(
            ConversationRole::Tool,
            "obs=search:data".into(),
            "run:1".into(),
        );
        conversation.push(
            ConversationRole::Model,
            "action=final&answer=data".into(),
            "run:1".into(),
        );
        assert_eq!(conversation.by_role(ConversationRole::Tool).count(), 1);
        let transcript = conversation.render_transcript();
        assert!(transcript.starts_with("question|obs=search:data|"));
        let counts = conversation.role_counts();
        assert_eq!(counts.get("user"), Some(&1));
        assert_eq!(counts.get("tool"), Some(&1));
        assert_eq!(counts.get("model"), Some(&1));
    }

    #[test]
    fn separate_conversations_are_isolated_buffers() {
        let mut first = Conversation::default_window();
        let mut second = Conversation::default_window();
        first.push(ConversationRole::User, "a".into(), "input:1".into());
        second.push(ConversationRole::User, "b".into(), "input:1".into());
        assert_ne!(first.messages(), second.messages());
        // Mutating one never reaches the other.
        first.crop_to_window(0);
        assert!(first.is_empty());
        assert_eq!(second.len(), 1);
    }
}
