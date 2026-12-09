//! Signal ingress: the simulated trusted entry path (v6 §4.4, §24.9;
//! SPEC P7 §5).
//!
//! ```text
//! External Signal
//! → Authenticate (Fake)
//! → Validate Schema/Target
//! → Normalize
//! → ExternalSemanticCandidate
//! → (owner) PendingSemanticFact → Canonical Acceptance → SignalAccepted
//! → Mailbox / Await matching
//! ```
//!
//! The ingress is a **pure candidate producer**: it reads the P5 store to
//! validate target/epoch/state but never offers, admits or commits. The
//! run owner owns every write. The authenticator and schema validator are
//! explicit fakes marked `TEST`; their decisions must never be presented as
//! production PolicyDecisions (SPEC P7 §5.2), and the frozen SignalAccepted
//! payload schema is missing (SHEETS: "SignalAccepted payload schema"), so
//! the candidate carries the P4 reference payload only.

use crate::identity::{CorrelationHandle, InteractionId};
use af_durability::journal::internal_sha2;
use af_durability::{DurabilityStore, ExecutionEpoch, ExternalSemanticCandidate, RunIdentity};
use af_reference_interpreter::EventPayload;
use std::collections::BTreeSet;

/// One external signal presented to the (fake) ingress. The wire envelope
/// schema is MISSING (SPEC P7 §2.1 `SignalEnvelope` = MISSING); this is the
/// internal restricted representation carrying exactly the bindings v6 §4.4
/// requires (run, epoch, interaction/correlation identity, signal type,
/// logical target, dedupe identity, payload reference).
#[derive(Debug, Clone, PartialEq)]
pub struct SignalEnvelope {
    pub run_id: String,
    pub epoch: ExecutionEpoch,
    pub interaction: InteractionId,
    pub correlation: CorrelationHandle,
    /// The correlation value the AWAIT expression matches. The frozen
    /// correlation-match predicate over payloads is NOT machine-frozen; this
    /// model matches the whole value (REFERENCE semantics).
    pub correlation_value: af_core::Value,
    /// The typed signal schema name (fake registry; production admission
    /// rules are BLOCKED).
    pub signal_type: String,
    pub logical_target: String,
    /// Immutable payload reference (no payload inlining in this model).
    pub payload_ref: String,
}

/// Why a signal failed the (fake) trusted ingress — every branch fails
/// closed (SPEC P7 §5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngressRejection {
    /// TEST authenticator refused the interaction.
    Unauthenticated {
        interaction: String,
    },
    /// Target Run does not exist in this store.
    UnknownRun {
        presented: String,
    },
    /// The signal was produced under a different ExecutionEpoch.
    EpochMismatch {
        presented: u64,
        expected: u64,
    },
    /// A correlation handle must be present and non-empty (a reusable
    /// business key alone is insufficient, v6 §4.4).
    EmptyCorrelation,
    EmptyLogicalTarget,
    /// Signal type is not in the (fake) allowed-type registry.
    SignalTypeNotAllowed {
        signal_type: String,
    },
    /// Fake payload/schema validation refused the correlation value.
    PayloadSchemaRejected,
    /// The Run already reached a terminal workflow outcome: no Await can
    /// still consume the signal.
    RunAlreadyTerminal,
}

/// TEST-only authenticator. An interaction is admitted only if its id was
/// explicitly registered. This is NOT a production PolicyDecision
/// (SPEC P7 §5.2).
#[derive(Debug, Clone, Default)]
pub struct FakeAuthenticator {
    trusted: BTreeSet<String>,
}

impl FakeAuthenticator {
    /// Creates an empty authenticator (everything unauthenticated).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one interaction id as TEST-trusted.
    pub fn trust(&mut self, interaction: &InteractionId) -> &mut Self {
        self.trusted.insert(interaction.0.clone());
        self
    }

    #[must_use]
    fn authenticate(&self, interaction: &InteractionId) -> bool {
        self.trusted.contains(&interaction.0)
    }
}

/// TEST-only signal-type/schema validator over a tiny fake registry. The
/// frozen payload schema and subscription/admission rules are BLOCKED; this
/// validator only checks that the type was registered and the correlation
/// value is a non-null scalar (the shapes the reference AWAIT matches).
#[derive(Debug, Clone, Default)]
pub struct FakeSignalValidator {
    allowed_types: BTreeSet<String>,
}

impl FakeSignalValidator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one signal type as TEST-allowed.
    pub fn allow_type(&mut self, signal_type: &str) -> &mut Self {
        self.allowed_types.insert(signal_type.to_owned());
        self
    }

    #[must_use]
    fn has_type(&self, signal_type: &str) -> bool {
        self.allowed_types.contains(signal_type)
    }

    fn validate(&self, envelope: &SignalEnvelope) -> bool {
        if !self.allowed_types.contains(&envelope.signal_type) {
            return false;
        }
        if envelope.payload_ref.is_empty() {
            return false;
        }
        matches!(
            envelope.correlation_value,
            af_core::Value::String(_) | af_core::Value::Int64(_) | af_core::Value::Bool(_)
        )
    }
}

/// The ingress itself: stateless apart from an ingested-counter for tests.
/// It produces [`ExternalSemanticCandidate`] values; canonical admission is
/// the owner's job.
#[derive(Debug, Default)]
pub struct SignalIngress {
    /// Number of candidates produced (never the number accepted: the
    /// ingress cannot see the gate).
    pub candidates_produced: u64,
}

impl SignalIngress {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs the full simulated ingress pipeline for one signal.
    ///
    /// # Errors
    /// Every [`IngressRejection`] — the path is fail closed.
    pub fn ingest(
        &mut self,
        store: &DurabilityStore,
        authenticator: &FakeAuthenticator,
        validator: &FakeSignalValidator,
        envelope: SignalEnvelope,
    ) -> Result<ExternalSemanticCandidate, IngressRejection> {
        // 1. Authenticate (Fake).
        if !authenticator.authenticate(&envelope.interaction) {
            return Err(IngressRejection::Unauthenticated {
                interaction: envelope.interaction.0.clone(),
            });
        }
        // 2. Target run exists.
        let run: RunIdentity = store.run().clone();
        if envelope.run_id != run.run_id {
            return Err(IngressRejection::UnknownRun {
                presented: envelope.run_id,
            });
        }
        // 3. Run/Epoch match (old-epoch signals cannot wake a migrated run;
        // the precise cross-epoch mailbox retention rule is BLOCKED, so the
        // safe behavior is rejection — SPEC P7 §6.4 gap).
        if envelope.epoch != run.epoch {
            return Err(IngressRejection::EpochMismatch {
                presented: envelope.epoch.0,
                expected: run.epoch.0,
            });
        }
        // 4. Correlation/identity legal.
        if envelope.correlation.0.is_empty() || envelope.interaction.0.is_empty() {
            return Err(IngressRejection::EmptyCorrelation);
        }
        if envelope.logical_target.is_empty() {
            return Err(IngressRejection::EmptyLogicalTarget);
        }
        // 5. Signal type + payload schema (Fake validation).
        if !validator.has_type(&envelope.signal_type) {
            return Err(IngressRejection::SignalTypeNotAllowed {
                signal_type: envelope.signal_type,
            });
        }
        if !validator.validate(&envelope) {
            return Err(IngressRejection::PayloadSchemaRejected);
        }
        // 6. Current state allows the semantic fact: a terminal run has no
        // Await left to match.
        if store.state().workflow_outcome.is_some() {
            return Err(IngressRejection::RunAlreadyTerminal);
        }
        // 7. Normalize → candidate. The candidate carries no journal seq,
        // event id, logical time or writer identity (structurally absent).
        let event_key = format!("signal/{}/{}", run.run_id, envelope.interaction.0);
        let dedupe_material = format!(
            "signal-dedupe/{}/{}/{:?}",
            run.run_id, envelope.interaction.0, envelope.correlation_value
        );
        let candidate = ExternalSemanticCandidate {
            run_id: run.run_id,
            source: "fake-signal-ingress".to_owned(),
            target: envelope.logical_target,
            execution_epoch: run.epoch,
            event_key,
            payload: EventPayload::SignalAccepted {
                correlation: envelope.correlation_value.clone(),
            },
            dedupe: af_durability::DedupeInput(dedupe_material),
        };
        self.candidates_produced += 1;
        Ok(candidate)
    }
}

/// Deterministic internal correlation digest helper (plain SHA-256 via the
/// P5 helper; no digest domain, not wire-frozen).
#[must_use]
pub fn correlation_digest(handle: &CorrelationHandle, value: &af_core::Value) -> [u8; 32] {
    internal_sha2(format!("correlation/{}/{value:?}", handle.0).as_bytes())
}
