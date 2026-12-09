//! Terminal Outcome protocol (v6 §11.6; SPEC P6 §10): one attempt has at
//! most one effective terminal outcome.
//!
//! * same attempt + same outcome digest → idempotent ack;
//! * same attempt + different outcome digest → protocol violation;
//! * stale generation outcome → rejected (never overwrites the valid
//!   result) — and this rejection is separate from late *evidence*
//!   handling ([`crate::evidence`]), which must not destroy receipts.
//!
//! The outcome digest is an internal restricted representation (plain
//! SHA-256 over an internal encoding; not a frozen digest, no digest
//! domain). The ledger only decides whether an outcome may become a
//! candidate — canonical truth stays with the P5 journal.

use crate::identity::AttemptId;
use af_durability::{AttemptExecutionGeneration, journal::internal_sha2};
use af_reference_interpreter::TerminalOutcome;
use std::collections::BTreeMap;

/// The internal outcome digest (idempotency/conflict key content).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutcomeDigest(pub [u8; 32]);

impl OutcomeDigest {
    /// Internal digest over the outcome content (outcome name + output
    /// render + failure label). INTERNAL / NOT-WIRE.
    #[must_use]
    pub fn of(
        outcome: &TerminalOutcome,
        output: Option<&af_core::Value>,
        failure: Option<&str>,
    ) -> Self {
        let name = match outcome {
            TerminalOutcome::Succeeded => "succeeded",
            TerminalOutcome::Failed => "failed",
            TerminalOutcome::Cancelled => "cancelled",
            TerminalOutcome::TimedOut => "timed_out",
        };
        let material = format!(
            "outcome\x1f{name}\x1f{}\x1f{}",
            output.map_or("none".to_owned(), |value| format!("{value:?}")),
            failure.unwrap_or("none")
        );
        Self(internal_sha2(material.as_bytes()))
    }
}

/// What the ledger decided about one submitted outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutcomeDecision {
    /// First acceptance: the outcome may become a candidate.
    Accept,
    /// Same attempt + same digest: idempotent ack (no new candidate).
    IdempotentAck,
    /// Same attempt + different digest: protocol violation (fail closed).
    ProtocolViolation,
    /// Stale generation: rejected — never overwrites the valid result.
    StaleOutcomeRejected { presented: u64, valid: u64 },
}

/// The per-attempt outcome ledger (protocol validation gate).
#[derive(Debug, Clone, Default)]
pub struct OutcomeLedger {
    accepted: BTreeMap<AttemptId, (OutcomeDigest, AttemptExecutionGeneration)>,
    decisions: Vec<(AttemptId, OutcomeDecision)>,
}

impl OutcomeLedger {
    /// Submits one terminal outcome for protocol validation.
    /// `valid_generation` is the attempt's current valid execution
    /// generation (from the controller); `presented_generation` is the
    /// generation the reporting worker ran under.
    pub fn submit(
        &mut self,
        attempt: &AttemptId,
        digest: OutcomeDigest,
        presented_generation: AttemptExecutionGeneration,
        valid_generation: AttemptExecutionGeneration,
        attempt_terminal: bool,
    ) -> OutcomeDecision {
        // Stale generation: reject before anything else (and never let it
        // overwrite — nothing is written).
        if presented_generation != valid_generation {
            let decision = OutcomeDecision::StaleOutcomeRejected {
                presented: presented_generation.0,
                valid: valid_generation.0,
            };
            self.decisions.push((attempt.clone(), decision.clone()));
            return decision;
        }
        match self.accepted.get(attempt) {
            None => {
                // A terminal semantic state already reached through another
                // accepted fact leaves no room for a first outcome.
                if attempt_terminal {
                    let decision = OutcomeDecision::ProtocolViolation;
                    self.decisions.push((attempt.clone(), decision.clone()));
                    return decision;
                }
                self.accepted
                    .insert(attempt.clone(), (digest, presented_generation));
                let decision = OutcomeDecision::Accept;
                self.decisions.push((attempt.clone(), decision.clone()));
                decision
            }
            Some(&(existing, _)) => {
                let decision = if existing == digest {
                    OutcomeDecision::IdempotentAck
                } else {
                    OutcomeDecision::ProtocolViolation
                };
                self.decisions.push((attempt.clone(), decision.clone()));
                decision
            }
        }
    }

    /// The accepted outcome of one attempt, if any.
    #[must_use]
    pub fn accepted_of(
        &self,
        attempt: &AttemptId,
    ) -> Option<(OutcomeDigest, AttemptExecutionGeneration)> {
        self.accepted.get(attempt).copied()
    }

    /// All decisions so far (audit trail of the protocol gate).
    #[must_use]
    pub fn decisions(&self) -> &[(AttemptId, OutcomeDecision)] {
        &self.decisions
    }
}
