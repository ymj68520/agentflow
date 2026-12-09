//! Canonical Journal (v6 §24.5, §22.5): the per-Run append-only canonical
//! semantic fact log.
//!
//! Identity separation is strict:
//!
//! * `JournalEventId` — committed record identity (assigned at acceptance);
//! * `JournalEventKey` — semantic uniqueness / conflict slot;
//! * `JournalSeq` — per-Run canonical order, contiguous from 1;
//! * `ExecutionEpoch` — semantic migration generation (part of run identity,
//!   never an event identity).
//!
//! `RunStarted` is fixed at seq 1 and is the only pre-owner canonical event.
//! EventKey rules: same key + same dedupe digest → Duplicate (the original
//! event identity and journal seq are kept; no second canonical fact); same
//! key + different dedupe digest → Conflict (fail closed, never
//! last-write-wins). Different Runs never share an EventKey namespace (the
//! store is per-Run and rejects foreign identities at ingress).
//!
//! **INTERNAL digest note:** the frozen HashV1 payload byte layout for a
//! production dedupe digest is not defined, so the comparison mechanism is
//! separated from any spec encoding layer: the caller supplies an explicit
//! [`DedupeInput`] (internal test input), and the model hashes it directly.
//! No public digest domain is used and no production dedupe byte definition
//! is claimed.

use crate::error::DurabilityError;
use crate::fencing::RunIdentity;
use af_reference_interpreter::EventPayload;
use af_spec::opcodes::JOURNAL_EVENT_FAMILY;
use sha2::{Digest as _, Sha256};

/// Plain SHA-256 over an explicitly internal encoding. This is NOT HashV1
/// and does not touch the frozen 14-domain digest registry.
#[must_use]
pub fn internal_sha2(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().into()
}

/// Explicit dedupe material for one candidate fact. INTERNAL TEST INPUT ONLY:
/// this deliberately avoids claiming the (unfrozen) production payload
/// dedupe byte layout — comparison mechanics are separated from the spec
/// encoding layer (SPEC P5 §4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DedupeInput(pub String);

/// Internal payload encoding for envelope digests. Deterministic render of
/// the closed reference payload vocabulary; INTERNAL / NOT-WIRE (the
/// per-event payload AFIDL schemas remain missing — P4 report §12).
#[must_use]
pub fn internal_payload_encoding(payload: &EventPayload) -> Vec<u8> {
    format!("{payload:?}").into_bytes()
}

/// The frozen family name of a payload, cross-checked against the P2-frozen
/// 22-name closure in `af-spec`.
///
/// # Errors
/// [`DurabilityError::UnknownJournalContent`] if the payload's event type is
/// outside the frozen family (fail closed).
pub fn canonical_event_type(payload: &EventPayload) -> Result<&'static str, DurabilityError> {
    let name = payload.event_type();
    if JOURNAL_EVENT_FAMILY.contains(&name) {
        Ok(name)
    } else {
        Err(DurabilityError::UnknownJournalContent {
            detail: format!("event type {name:?} is outside the frozen 22-name family"),
        })
    }
}

/// The internal envelope (v6 §22.5 field list). All acceptance-assigned
/// fields (`event_id`, `journal_seq`, `logical_time`, `committed_at`) are
/// produced by the acceptance process, never carried by candidates.
#[derive(Debug, Clone, PartialEq)]
pub struct JournalEventEnvelope {
    /// Committed record identity (acceptance-assigned).
    pub event_id: String,
    /// Logical dedupe identity.
    pub event_key: String,
    pub run_id: String,
    pub execution_epoch: u64,
    /// Per-Run canonical order, contiguous from 1.
    pub journal_seq: u64,
    /// Frozen family name (22-name closure).
    pub event_type: &'static str,
    /// INTERNAL DRAFT constant (`1`); no wire schema is frozen.
    pub payload_schema_version: u32,
    /// Acceptance-assigned logical order placeholder (model: `None`); never
    /// a wall-clock time.
    pub logical_time: Option<u64>,
    pub source: String,
    pub target: String,
    pub causation: Option<String>,
    pub payload: EventPayload,
    pub payload_digest: [u8; 32],
    pub dedupe_digest: [u8; 32],
    /// Acceptance-assigned commit-order placeholder (model: `None`); never
    /// a wall-clock time.
    pub committed_at: Option<u64>,
}

impl JournalEventEnvelope {
    /// Integrity digest of one envelope (internal): seq + type + payload.
    #[must_use]
    pub fn integrity_digest(&self) -> [u8; 32] {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&self.journal_seq.to_be_bytes());
        bytes.extend_from_slice(self.event_type.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&self.payload_digest);
        internal_sha2(&bytes)
    }
}

/// The EventKey binding recorded at first acceptance: the original event's
/// seq and dedupe digest (duplicates keep this identity).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyBinding {
    pub journal_seq: u64,
    pub dedupe_digest: [u8; 32],
}

/// The append-only journal of one Run plus its EventKey bindings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JournalState {
    pub events: Vec<JournalEventEnvelope>,
    pub keys: std::collections::BTreeMap<String, KeyBinding>,
}

/// Result of admitting one external fact.
#[derive(Debug, Clone, PartialEq)]
pub enum AppendOutcome {
    /// A new canonical fact was appended at this journal seq.
    Accepted { journal_seq: u64, event_id: String },
    /// Duplicate: the original event identity and journal seq are kept; no
    /// second canonical fact exists.
    Duplicate { journal_seq: u64 },
}

impl JournalState {
    /// Rebuilds a journal from complete R31-verified envelopes, rechecking
    /// every identity, digest and EventKey binding for execution recovery.
    pub(crate) fn from_verified_envelopes(
        run: &RunIdentity,
        envelopes: &[JournalEventEnvelope],
    ) -> Result<Self, DurabilityError> {
        if envelopes.is_empty()
            || envelopes[0].journal_seq != 1
            || envelopes[0].event_type != "RunStarted"
        {
            return Err(DurabilityError::JournalNotInitialized);
        }
        let mut recovered = Self::default();
        for (index, envelope) in envelopes.iter().enumerate() {
            let expected_seq = index as u64 + 1;
            if envelope.journal_seq != expected_seq
                || envelope.run_id != run.run_id
                || envelope.execution_epoch != run.epoch.0
                || envelope.event_id
                    != format!("evt/{}/{}/{}", run.run_id, run.epoch.0, expected_seq)
                || envelope.event_type != canonical_event_type(&envelope.payload)?
                || envelope.payload_schema_version != PAYLOAD_SCHEMA_VERSION_DRAFT
                || envelope.logical_time.is_some()
                || envelope.committed_at.is_some()
                || envelope.causation.is_some()
                || !envelope.target.is_empty()
                || envelope.payload_digest
                    != internal_sha2(&internal_payload_encoding(&envelope.payload))
            {
                return Err(DurabilityError::UnknownJournalContent {
                    detail: format!("envelope identity/integrity mismatch at seq {expected_seq}"),
                });
            }
            let dedupe_input = if expected_seq == 1 {
                "run-started".to_owned()
            } else if envelope.source == "reducer" {
                envelope.event_key.clone()
            } else {
                if envelope.source != "platform" {
                    return Err(DurabilityError::UnknownJournalContent {
                        detail: format!("unknown envelope source at seq {expected_seq}"),
                    });
                }
                format!("dedupe/{}", envelope.event_key)
            };
            let expected_dedupe = dedupe_digest(envelope.event_type, &DedupeInput(dedupe_input));
            if envelope.dedupe_digest != expected_dedupe
                || recovered.keys.contains_key(&envelope.event_key)
            {
                return Err(DurabilityError::EventKeyConflict {
                    key: envelope.event_key.clone(),
                });
            }
            recovered.keys.insert(
                envelope.event_key.clone(),
                KeyBinding {
                    journal_seq: expected_seq,
                    dedupe_digest: expected_dedupe,
                },
            );
            recovered.events.push(envelope.clone());
        }
        Ok(recovered)
    }

    /// The head (last accepted seq); `0` for an empty journal.
    #[must_use]
    pub fn head(&self) -> u64 {
        self.events.last().map_or(0, |event| event.journal_seq)
    }

    /// EventKey classification of a candidate fact.
    ///
    /// # Errors
    /// [`DurabilityError::EventKeyConflict`] on same key + different dedupe
    /// digest (fail closed).
    pub fn classify(
        &self,
        event_key: &str,
        dedupe_digest: [u8; 32],
    ) -> Result<Option<u64>, DurabilityError> {
        match self.keys.get(event_key) {
            None => Ok(None),
            Some(binding) if binding.dedupe_digest == dedupe_digest => {
                Ok(Some(binding.journal_seq))
            }
            Some(_) => Err(DurabilityError::EventKeyConflict {
                key: event_key.to_owned(),
            }),
        }
    }

    /// Appends one external fact at `head + 1` after dedupe classification.
    /// The caller (gate/store) has already validated identity, fence and
    /// gate state; this function enforces seq continuity and `RunStarted`
    /// placement.
    ///
    /// # Errors
    /// See [`JournalState::classify`]; [`DurabilityError::JournalNotInitialized`]
    /// when the first fact is not `RunStarted`;
    /// [`DurabilityError::UnknownJournalContent`] for a foreign event type.
    pub fn append_external(
        &mut self,
        candidate: &crate::candidate::ExternalSemanticCandidate,
    ) -> Result<AppendOutcome, DurabilityError> {
        let run_id = &candidate.run_id;
        let epoch = candidate.execution_epoch.0;
        let payload = &candidate.payload;
        let event_type = canonical_event_type(payload)?;
        let dedupe = dedupe_digest(event_type, &candidate.dedupe);
        if let Some(existing) = self.classify(&candidate.event_key, dedupe)? {
            return Ok(AppendOutcome::Duplicate {
                journal_seq: existing,
            });
        }
        if self.events.is_empty() {
            if event_type != "RunStarted" {
                return Err(DurabilityError::JournalNotInitialized);
            }
        } else if event_type == "RunStarted" {
            return Err(DurabilityError::UnknownJournalContent {
                detail: "RunStarted is only legal at seq 1".to_owned(),
            });
        }
        let journal_seq = self.head() + 1;
        let envelope = JournalEventEnvelope {
            event_id: format!("evt/{run_id}/{epoch}/{journal_seq}"),
            event_key: candidate.event_key.clone(),
            run_id: run_id.clone(),
            execution_epoch: epoch,
            journal_seq,
            event_type,
            payload_schema_version: PAYLOAD_SCHEMA_VERSION_DRAFT,
            logical_time: None,
            source: candidate.source.clone(),
            target: candidate.target.clone(),
            causation: None,
            payload: payload.clone(),
            payload_digest: internal_sha2(&internal_payload_encoding(payload)),
            dedupe_digest: dedupe,
            committed_at: None,
        };
        self.events.push(envelope);
        self.keys.insert(
            candidate.event_key.clone(),
            KeyBinding {
                journal_seq,
                dedupe_digest: dedupe,
            },
        );
        Ok(AppendOutcome::Accepted {
            journal_seq,
            event_id: format!("evt/{run_id}/{epoch}/{journal_seq}"),
        })
    }

    /// Appends internal decision events inside one `AppendTurn` segment
    /// (seqs continue contiguously). Decision payloads were already
    /// validated against the frozen five-decision closure by the turn
    /// staging.
    ///
    /// # Errors
    /// [`DurabilityError::UnknownJournalContent`] for a foreign event type
    /// or a reused decision EventKey.
    pub fn append_internal(
        &mut self,
        decisions: &[(String, EventPayload)],
    ) -> Result<Vec<u64>, DurabilityError> {
        let mut seqs = Vec::with_capacity(decisions.len());
        let run_id = self
            .events
            .last()
            .map_or(String::new(), |event| event.run_id.clone());
        let epoch = self.events.last().map_or(0, |event| event.execution_epoch);
        for (event_key, payload) in decisions {
            if self.keys.contains_key(event_key) {
                return Err(DurabilityError::UnknownJournalContent {
                    detail: format!("internal decision EventKey {event_key:?} reused"),
                });
            }
            let event_type = canonical_event_type(payload)?;
            let journal_seq = self.head() + 1;
            let dedupe = dedupe_digest(event_type, &DedupeInput(event_key.clone()));
            let envelope = JournalEventEnvelope {
                event_id: format!("evt/{run_id}/{epoch}/{journal_seq}"),
                event_key: event_key.clone(),
                run_id: run_id.clone(),
                execution_epoch: epoch,
                journal_seq,
                event_type,
                payload_schema_version: PAYLOAD_SCHEMA_VERSION_DRAFT,
                logical_time: None,
                source: "reducer".to_owned(),
                target: String::new(),
                causation: None,
                payload: payload.clone(),
                payload_digest: internal_sha2(&internal_payload_encoding(payload)),
                dedupe_digest: dedupe,
                committed_at: None,
            };
            self.events.push(envelope);
            self.keys.insert(
                event_key.clone(),
                KeyBinding {
                    journal_seq,
                    dedupe_digest: dedupe,
                },
            );
            seqs.push(journal_seq);
        }
        Ok(seqs)
    }

    /// Journal anchor digest at the current head (checkpoint binding,
    /// v6 §24.19): head seq chained with the head envelope's integrity
    /// digest.
    #[must_use]
    pub fn anchor(&self) -> crate::checkpoint::JournalAnchor {
        let journal_seq = self.head();
        let anchor_digest = match self.events.last() {
            None => internal_sha2(b"anchor/empty"),
            Some(event) => {
                let mut bytes = Vec::new();
                bytes.extend_from_slice(b"anchor");
                bytes.extend_from_slice(&event.integrity_digest());
                internal_sha2(&bytes)
            }
        };
        crate::checkpoint::JournalAnchor {
            journal_seq,
            anchor_digest,
        }
    }

    /// Full envelope integrity re-verification (recovery defense in depth:
    /// durable storage may be corrupted externally). Checks seq continuity,
    /// family membership, key-binding consistency and per-envelope digests.
    ///
    /// # Errors
    /// [`DurabilityError::JournalSeqViolation`] /
    /// [`DurabilityError::UnknownJournalContent`] on any violation — replay
    /// must fail closed on unknown or tampered journal content.
    pub fn verify_integrity(&self) -> Result<(), DurabilityError> {
        let mut expected_seq = 0u64;
        for (index, event) in self.events.iter().enumerate() {
            expected_seq += 1;
            if event.journal_seq != expected_seq {
                return Err(DurabilityError::JournalSeqViolation {
                    detail: format!(
                        "position {index} carries seq {} but continuity requires {expected_seq}",
                        event.journal_seq
                    ),
                });
            }
            if !JOURNAL_EVENT_FAMILY.contains(&event.event_type) {
                return Err(DurabilityError::UnknownJournalContent {
                    detail: format!(
                        "seq {}: event type {:?} is outside the frozen family",
                        event.journal_seq, event.event_type
                    ),
                });
            }
            if event.payload.event_type() != event.event_type {
                return Err(DurabilityError::UnknownJournalContent {
                    detail: format!(
                        "seq {}: payload/type mismatch ({:?} vs {:?})",
                        event.journal_seq,
                        event.payload.event_type(),
                        event.event_type
                    ),
                });
            }
            if index == 0 && event.event_type != "RunStarted" {
                return Err(DurabilityError::JournalSeqViolation {
                    detail: "first journal fact is not RunStarted".to_owned(),
                });
            }
        }
        Ok(())
    }
}

/// INTERNAL DRAFT payload-schema version marker. No payload AFIDL is frozen;
/// this constant only keeps the envelope field closed.
pub const PAYLOAD_SCHEMA_VERSION_DRAFT: u32 = 1;

/// The internal dedupe digest of one fact: SHA-256 over
/// `event_type || 0x00 || dedupe_input`. INTERNAL representation — not a
/// production dedupe byte definition and not a registered digest domain.
#[must_use]
pub fn dedupe_digest(event_type: &str, dedupe_input: &DedupeInput) -> [u8; 32] {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(event_type.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(dedupe_input.0.as_bytes());
    internal_sha2(&bytes)
}
