//! Effect / Usage evidence separation (v6 §11.6, §22.10, §24.13; SPEC P6
//! §11): the worker's Terminal Outcome and the `EffectReceipt` are
//! different objects on different paths.
//!
//! Evidence flow (SPEC P6 §11):
//! `Worker Evidence → Validation → Evidence Acceptance / Quarantine →
//! ExternalSemanticCandidate → Canonical Acceptance`.
//!
//! Late trusted evidence (lease expired / generation fenced) is **not**
//! silently dropped, does not overwrite the TaskOutcome and is not
//! destroyed by the stale-outcome path — it is quarantined with explicit
//! pending-reconciliation semantics.
//!
//! `FakeEffectAdapter` (SPEC P6 §11.2): observable start counts,
//! injectable APPLIED/UNKNOWN/PARTIALLY_APPLIED results, controlled crash
//! positions, receipts independent of the TaskOutcome, no external I/O.
//! No real `EffectGrant`, no real `CredentialLease`.
//!
//! Worker channels (v6 §11.4; SPEC P6 §12): Control / Progress / Data are
//! distinct types; heartbeat and progress can never become journal facts.

use crate::identity::AttemptId;
use af_durability::journal::internal_sha2;
use af_reference_interpreter::EffectReceiptState;

/// One internal `EffectReceipt` (model of §22.10; the receipt is immutable
/// evidence independent of the Task Outcome).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectReceiptModel {
    pub effect_id: String,
    pub attempt: AttemptId,
    pub state: EffectReceiptState,
    /// The execution generation that produced it (side-state metadata;
    /// never part of receipt identity).
    pub producing_generation: u64,
}

/// One `UsageReceipt` (model; usage evidence is separate from effects and
/// from the outcome).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageReceipt {
    pub usage_id: String,
    pub attempt: AttemptId,
    pub quantity_label: String,
}

/// `ProviderDispatchRecord` (v6 §24.13): durably recorded before the
/// (simulated) provider call — the crash-gap anchor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDispatchRecord {
    pub dispatch_id: String,
    pub effect_id: String,
    pub attempt: AttemptId,
    /// The intent digest bound at dispatch (TOCTOU guard shape).
    pub intent_digest_hex: String,
}

/// Where a controlled crash happens inside the fake adapter (§11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectCrashPoint {
    /// Crash before the provider dispatch record exists.
    BeforeDispatchRecord,
    /// Crash after the dispatch record, before the provider effect.
    AfterDispatchBeforeProvider,
    /// Crash after the provider effect, before the receipt exists
    /// (the §6.5 atomicity gap: effect happened, evidence missing →
    /// UNKNOWN).
    AfterProviderBeforeReceipt,
    /// Crash after the receipt, before outcome submission.
    AfterReceiptBeforeOutcome,
}

/// The fake effect adapter.
#[derive(Debug, Clone, Default)]
pub struct FakeEffectAdapter {
    /// Observable provider-dispatch records (§24.13: durable before call).
    pub dispatches: Vec<ProviderDispatchRecord>,
    /// Immutable receipts in creation order.
    pub receipts: Vec<EffectReceiptModel>,
    /// Observable start count per effect id (§7.4/§11.2).
    pub effect_start_counter: std::collections::BTreeMap<String, u64>,
    /// Injected result state for the next effect (`None` = APPLIED).
    pub inject_next_state: Option<EffectReceiptState>,
    /// Injected crash point for the next effect.
    pub crash_next_at: Option<EffectCrashPoint>,
    /// Attempts whose execution loop received a cooperative cancel notice.
    cancelled: std::collections::BTreeSet<AttemptId>,
    /// Per-attempt cancelled flags already surfaced.
    cancel_noticed: std::collections::BTreeSet<AttemptId>,
}

impl FakeEffectAdapter {
    /// Requests cooperative cancellation of one attempt's execution loop
    /// (§9.2: notice does not terminal anything).
    pub fn request_cancel(&mut self, attempt: &AttemptId) {
        self.cancelled.insert(attempt.clone());
    }

    /// Whether the cancel notice has been surfaced to the worker loop.
    #[must_use]
    pub fn cancel_noticed(&self, attempt: &AttemptId) -> bool {
        self.cancel_noticed.contains(attempt) && self.cancelled.contains(attempt)
    }

    /// Whether the cancel notice is pending (loop not yet surfaced it).
    #[must_use]
    pub fn cancel_pending(&self, attempt: &AttemptId) -> bool {
        self.cancelled.contains(attempt) && !self.cancel_noticed.contains(attempt)
    }

    /// Marks the notice surfaced.
    pub fn surface_cancel(&mut self, attempt: &AttemptId) {
        self.cancel_noticed.insert(attempt.clone());
    }

    /// Executes one simulated effect for an attempt (the only effect
    /// path; no external I/O). Honors injected crash points and result
    /// states; produces an immutable receipt.
    pub fn execute_effect(
        &mut self,
        intent_key: &str,
        effect_id: &str,
        attempt: &AttemptId,
    ) -> EffectReceiptModel {
        let counter = self
            .effect_start_counter
            .entry(effect_id.to_owned())
            .or_insert(0);
        *counter += 1;
        let producing_generation = self
            .receipts
            .last()
            .map_or(0, |receipt| receipt.producing_generation);
        let intent_digest = hex::encode(internal_sha2(
            format!("intent\x1f{intent_key}\x1f{effect_id}").as_bytes(),
        ));
        // Controlled crash points (modeled process death; nothing further
        // happens in this call).
        match self.crash_next_at {
            Some(EffectCrashPoint::BeforeDispatchRecord) => {
                return self.unknown_receipt(effect_id, attempt, producing_generation);
            }
            Some(EffectCrashPoint::AfterProviderBeforeReceipt) => {
                // Dispatch record exists; the provider effect happened but
                // no receipt: the recovery truth is UNKNOWN (never
                // silently NOT_APPLIED).
                self.push_dispatch(effect_id, attempt, &intent_digest);
                return self.unknown_receipt(effect_id, attempt, producing_generation);
            }
            _ => {}
        }
        self.push_dispatch(effect_id, attempt, &intent_digest);
        let state = self
            .inject_next_state
            .take()
            .unwrap_or(EffectReceiptState::Applied);
        let receipt = EffectReceiptModel {
            effect_id: effect_id.to_owned(),
            attempt: attempt.clone(),
            state,
            producing_generation,
        };
        self.receipts.push(receipt.clone());
        receipt
    }

    /// Whether an unresolved UNKNOWN receipt exists for one attempt — the
    /// blind-retry blocker (§8.3: UNKNOWN is never interpreted as
    /// NOT_APPLIED without a reconciliation protocol).
    #[must_use]
    pub fn has_unresolved_unknown(&self, attempt: &AttemptId) -> bool {
        self.receipts.iter().any(|receipt| {
            &receipt.attempt == attempt && receipt.state == EffectReceiptState::StillUnknown
        })
    }

    /// All receipts of one attempt.
    #[must_use]
    pub fn receipts_of(&self, attempt: &AttemptId) -> Vec<EffectReceiptModel> {
        self.receipts
            .iter()
            .filter(|receipt| &receipt.attempt == attempt)
            .cloned()
            .collect()
    }

    fn push_dispatch(&mut self, effect_id: &str, attempt: &AttemptId, intent_digest: &str) {
        self.dispatches.push(ProviderDispatchRecord {
            dispatch_id: format!("dispatch/{}", self.dispatches.len() + 1),
            effect_id: effect_id.to_owned(),
            attempt: attempt.clone(),
            intent_digest_hex: intent_digest.to_owned(),
        });
    }

    fn unknown_receipt(
        &mut self,
        effect_id: &str,
        attempt: &AttemptId,
        producing_generation: u64,
    ) -> EffectReceiptModel {
        let receipt = EffectReceiptModel {
            effect_id: effect_id.to_owned(),
            attempt: attempt.clone(),
            state: EffectReceiptState::StillUnknown,
            producing_generation,
        };
        self.receipts.push(receipt.clone());
        receipt
    }
}

/// What evidence validation decided (SPEC P6 §11 flow).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvidenceDecision {
    /// Evidence accepted; it may become an `ExternalSemanticCandidate`.
    Accept,
    /// Late trusted evidence (stale lease/generation): quarantined — kept,
    /// pending reconciliation, never silently dropped, never
    /// outcome-overwriting.
    Quarantine { reason: &'static str },
}

/// The evidence validation + quarantine store.
#[derive(Debug, Clone, Default)]
pub struct EvidenceQuarantine {
    pub accepted: Vec<(EvidenceKind, bool)>,
    pub quarantined: Vec<(EvidenceKind, &'static str)>,
}

/// One piece of worker evidence awaiting validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvidenceKind {
    Effect(EffectReceiptModel),
    Usage(UsageReceipt),
}

impl EvidenceQuarantine {
    /// Validates one piece of worker evidence (SPEC P6 §11 flow step 2):
    /// current-generation evidence is accepted; late evidence from an
    /// expired/fenced generation is quarantined — never dropped, never
    /// outcome-overwriting (SPEC P6 §11.1).
    pub fn validate(
        &mut self,
        evidence: EvidenceKind,
        evidence_generation: u64,
        current_generation: u64,
        lease_active: bool,
    ) -> EvidenceDecision {
        let trusted = lease_active || evidence_generation <= current_generation;
        if trusted {
            let late = !lease_active;
            self.accepted.push((evidence, late));
            return EvidenceDecision::Accept;
        }
        // Evidence from a *future*/unknown generation is not trusted and
        // also not destroyed: quarantine with explicit reason.
        let decision = EvidenceDecision::Quarantine {
            reason: "stale-lease-late-evidence",
        };
        if let EvidenceDecision::Quarantine { reason } = decision.clone() {
            self.quarantined.push((evidence, reason));
        }
        decision
    }
}

/// Worker channel kinds (v6 §11.4; SPEC P6 §12). `ProgressMessage` and
/// `DataChunk` have **no** conversion path to a journal fact — heartbeat
/// only refreshes physical/operational state, progress never terminals an
/// invocation, stream data is never a durable outcome substitute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerChannel {
    Control(ControlMessage),
    Progress(ProgressMessage),
    Data(DataChunk),
}

/// Control-channel messages (lifecycle).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlMessage {
    LeaseAccepted,
    PrepareValidated,
    StartedCandidate,
    CancelNotice,
    TerminalOutcome,
}

/// Progress-channel message (best effort; never canonical).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressMessage {
    pub attempt: AttemptId,
    /// Virtual heartbeat tick (lease/operational refresh only).
    pub heartbeat_tick: u64,
    /// Progress label (never a semantic fact).
    pub label: String,
}

/// Data-stream chunk (best effort; never a durable outcome substitute).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataChunk {
    pub attempt: AttemptId,
    pub bytes_label: String,
}
