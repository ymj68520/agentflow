//! Typed semantic state projection (SPEC P5 §11.1).
//!
//! The frozen `StateDigest` rule does not exist, so recovery equivalence is
//! checked against a **typed semantic projection** whose content follows the
//! normative canonical-content list of `SemanticExecutionState`
//! (v6 §22.7/§24.7): continuation state only — lifecycle, latched outcomes,
//! attempt ordinals, mailbox, effect ledger, immutable value bindings,
//! decisions — and none of the excluded objects (leases, fences, worker
//! sessions, credentials, queue positions, trace).
//!
//! The projection is deterministic (`BTreeMap` ordering + fixed field
//! order), so its internal SHA-256 digest is a stable comparison token for
//! this model. It is explicitly **not** a frozen `StateDigest` and must not
//! be promoted to one.

use af_reference_interpreter::{
    ComputationInstanceState, EventPayload, LifecyclePhase, ReferenceSemanticState, TerminalOutcome,
};

/// Parent-key helper (kept out of the impl to stay one concern per fn).
fn parent_key(parent: &af_reference_interpreter::ComputationOccurrence) -> String {
    parent.key()
}

#[must_use]
fn lifecycle_name(phase: LifecyclePhase) -> &'static str {
    match phase {
        LifecyclePhase::Active => "active",
        LifecyclePhase::Completing => "completing",
        LifecyclePhase::Terminal => "terminal",
    }
}

#[must_use]
fn outcome_name(outcome: TerminalOutcome) -> &'static str {
    match outcome {
        TerminalOutcome::Succeeded => "succeeded",
        TerminalOutcome::Failed => "failed",
        TerminalOutcome::Cancelled => "cancelled",
        TerminalOutcome::TimedOut => "timed_out",
    }
}

/// The typed projection of one computation instance (v6 §24.7 identity +
/// §24.8 opcode state, rendered deterministically).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct InstanceProjection {
    pub key: String,
    pub lifecycle: &'static str,
    pub latched_forward_outcome: Option<&'static str>,
    pub parent: Option<String>,
    pub created_seq: u64,
    pub cancel_requested: bool,
    pub failure_type: Option<String>,
    /// Deterministic internal render of the per-opcode state
    /// (`ComputationOpState` ↔ plan opcode, v6 §24.8). INTERNAL encoding.
    pub opcode_state: String,
}

impl InstanceProjection {
    /// Projects one instance.
    #[must_use]
    pub fn of(instance: &ComputationInstanceState) -> Self {
        Self {
            key: instance.occurrence.key(),
            lifecycle: lifecycle_name(instance.lifecycle),
            latched_forward_outcome: instance.latched_forward_outcome.map(outcome_name),
            parent: instance.parent.as_ref().map(parent_key),
            created_seq: instance.created_seq,
            cancel_requested: instance.cancel_requested,
            failure_type: instance.failure_type.clone(),
            opcode_state: format!("{:?}", instance.kind),
        }
    }
}

/// The typed semantic state projection (SPEC P5 §11.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticStateProjection {
    pub run_id: String,
    pub execution_epoch: u64,
    pub journal_head_seq: u64,
    pub processed_journal_seq: u64,
    pub workflow_outcome: Option<&'static str>,
    pub cancel_requested: bool,
    pub root: Option<String>,
    pub instances: Vec<InstanceProjection>,
    /// (occurrence key, slot, value render) — immutable value bindings.
    pub values: Vec<(String, u32, String)>,
    /// Early-signal mailbox in journal-seq order.
    pub mailbox: Vec<(u64, String)>,
    /// Forward effect ledger in commit order.
    pub effects: Vec<(String, String, Option<u64>)>,
    /// Accepted EventKeys → first journal seq.
    pub processed_keys: Vec<(String, u64)>,
    /// Recorded internal decisions (key, seq, payload render).
    pub decisions: Vec<(String, u64, String)>,
}

impl SemanticStateProjection {
    /// Projects the reference semantic state (read-only walk; no mutation
    /// path — the storage side never writes through the projection).
    #[must_use]
    pub fn of(state: &ReferenceSemanticState) -> Self {
        let mut instances: Vec<InstanceProjection> = state
            .instances
            .values()
            .map(InstanceProjection::of)
            .collect();
        instances.sort();
        let mut values = Vec::new();
        for (key, slots) in &state.values {
            for (slot, value) in slots {
                values.push((key.clone(), *slot, format!("{value:?}")));
            }
        }
        values.sort();
        Self {
            run_id: state.run.run_id.clone(),
            execution_epoch: u64::from(state.run.execution_epoch),
            journal_head_seq: state.journal_head_seq,
            processed_journal_seq: state.processed_journal_seq,
            workflow_outcome: state.workflow_outcome.map(outcome_name),
            cancel_requested: state.cancel_requested,
            root: state
                .root
                .as_ref()
                .map(af_reference_interpreter::ComputationOccurrence::key),
            instances,
            values,
            mailbox: state
                .mailbox
                .iter()
                .map(|signal| (signal.journal_seq, format!("{:?}", signal.correlation)))
                .collect(),
            effects: state
                .effects
                .iter()
                .map(|effect| {
                    (
                        effect.effect_id.clone(),
                        format!("{:?}", effect.state),
                        Some(effect.commit_seq).filter(|_| effect.compensation_closed),
                    )
                })
                .collect(),
            processed_keys: state
                .processed_keys
                .iter()
                .map(|(key, seq)| (key.clone(), *seq))
                .collect(),
            decisions: state
                .recorded_decisions
                .iter()
                .map(|decision| {
                    (
                        decision.event_key.clone(),
                        decision.journal_seq,
                        format!("{:?}", decision.payload),
                    )
                })
                .collect(),
        }
    }

    /// Deterministic internal canonical bytes (fixed field order; sorted
    /// collections). INTERNAL / NOT-WIRE.
    #[must_use]
    pub fn canonical_bytes(&self) -> Vec<u8> {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "run\x1f{}\x1f{}\nhead\x1f{}\nprocessed\x1f{}\n",
            self.run_id, self.execution_epoch, self.journal_head_seq, self.processed_journal_seq
        );
        let _ = writeln!(
            out,
            "outcome\x1f{}\ncancel\x1f{}\nroot\x1f{}\n",
            self.workflow_outcome.unwrap_or("none"),
            self.cancel_requested,
            self.root.as_deref().unwrap_or("none")
        );
        for instance in &self.instances {
            let _ = writeln!(
                out,
                "instance\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\n",
                instance.key,
                instance.lifecycle,
                instance.latched_forward_outcome.unwrap_or("none"),
                instance.parent.as_deref().unwrap_or("none"),
                instance.created_seq,
                instance.cancel_requested,
                instance.failure_type.as_deref().unwrap_or("none"),
                instance.opcode_state
            );
        }
        for (key, slot, value) in &self.values {
            let _ = writeln!(out, "value\x1f{key}\x1f{slot}\x1f{value}\n");
        }
        for (seq, correlation) in &self.mailbox {
            let _ = writeln!(out, "signal\x1f{seq}\x1f{correlation}\n");
        }
        for (effect_id, effect_state, compensation) in &self.effects {
            let _ = writeln!(
                out,
                "effect\x1f{effect_id}\x1f{effect_state}\x1f{}\n",
                compensation.map_or("none".to_owned(), |seq| seq.to_string())
            );
        }
        for (key, seq) in &self.processed_keys {
            let _ = writeln!(out, "key\x1f{key}\x1f{seq}\n");
        }
        for (key, seq, payload) in &self.decisions {
            let _ = writeln!(out, "decision\x1f{key}\x1f{seq}\x1f{payload}\n");
        }
        out.into_bytes()
    }

    /// Internal digest of the projection (plain SHA-256; explicitly NOT a
    /// frozen `StateDigest` and not a registered digest domain).
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        crate::journal::internal_sha2(&self.canonical_bytes())
    }
}

/// Payload-family check used by recovery when rebuilding the turn decision
/// segment (internal decisions only enter `recorded_decisions`).
#[must_use]
pub fn is_decision_payload(payload: &EventPayload) -> bool {
    payload.is_internal_decision()
}
