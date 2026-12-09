//! External semantic candidates and durable pending ingress (v6 §24.5,
//! §24.11).
//!
//! An [`ExternalSemanticCandidate`] is what an external service may submit.
//! It **structurally cannot** carry the acceptance-owned fields
//! `JournalEventId`, `JournalSeq`, canonical `logical_time`, `committed_at`
//! or a canonical writer identity — those fields do not exist on the type
//! and are assigned only by the acceptance process. A candidate never
//! becomes workflow truth directly: it must pass source / target / epoch /
//! EventKey / fence / gate validation at admission, and its semantic
//! applicability is fail-closed checked by the reducer at turn execution.
//!
//! The [`PendingFactStore`] is the durable ingress (v6 §24.11: immutable
//! evidence → durable `ExternalSemanticCandidate` → PendingSemanticFact
//! store → run-owner canonical acceptance). Ingress survives crashes; only
//! acceptance at the gate assigns canonical order.

use crate::fencing::ExecutionEpoch;
use crate::journal::DedupeInput;
use af_reference_interpreter::EventPayload;

/// One externally submitted semantic candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct ExternalSemanticCandidate {
    /// The Run the candidate is directed at (untrusted routing scope:
    /// cross-Run ingress is rejected; the acceptance-assigned fields
    /// (`JournalEventId`, `JournalSeq`, `logical_time`, `committed_at`,
    /// writer identity) do not exist on this type at all).
    pub run_id: String,
    /// Submitter identity (e.g. `timer-service`); validated at admission.
    pub source: String,
    /// The run-scoped target this fact is directed at.
    pub target: String,
    /// The epoch the candidate was produced under (must match the store).
    pub execution_epoch: ExecutionEpoch,
    /// The logical dedupe identity (EventKey).
    pub event_key: String,
    /// The semantic payload (closed reference vocabulary of the frozen
    /// 22-name family).
    pub payload: EventPayload,
    /// Explicit internal dedupe material (SPEC P5 §4.2: comparison
    /// mechanism separated from the unfrozen production byte layout).
    pub dedupe: DedupeInput,
}

/// Durable ingress order of one pending candidate. This is NOT a
/// `JournalSeq`: canonical order is assigned only at gate acceptance.
pub type IngressOrder = u64;

/// One durably ingressed candidate awaiting canonical acceptance.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingFact {
    pub ingress_order: IngressOrder,
    pub candidate: ExternalSemanticCandidate,
}

/// The per-Run pending fact store (part of the committed durable state, so
/// ingress survives crashes).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PendingFactStore {
    pub pending: Vec<PendingFact>,
}

impl PendingFactStore {
    /// Durable ingress of one candidate; returns its ingress order.
    pub fn offer(&mut self, candidate: ExternalSemanticCandidate) -> IngressOrder {
        let ingress_order = self.pending.last().map_or(1, |fact| fact.ingress_order + 1);
        self.pending.push(PendingFact {
            ingress_order,
            candidate,
        });
        ingress_order
    }

    /// Removes the fact at `ingress_order` (after acceptance or duplicate
    /// classification); returns the candidate.
    pub fn take(&mut self, ingress_order: IngressOrder) -> Option<ExternalSemanticCandidate> {
        let position = self
            .pending
            .iter()
            .position(|fact| fact.ingress_order == ingress_order)?;
        Some(self.pending.remove(position).candidate)
    }

    /// The fact at `ingress_order`, if still pending.
    #[must_use]
    pub fn get(&self, ingress_order: IngressOrder) -> Option<&PendingFact> {
        self.pending
            .iter()
            .find(|fact| fact.ingress_order == ingress_order)
    }
}
