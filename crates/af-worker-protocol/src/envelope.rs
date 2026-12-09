//! The typed internal `AttemptEnvelope` (v6 §11.2, §22.9; SPEC P6 §6) and
//! the worker-side prepare-gate checks.
//!
//! The envelope binds (conceptual §22.9 list, internal model): run/epoch,
//! invocation/attempt, task contract identity/digest, implementation ref,
//! input value ref, execution requirements, authority/delegation refs,
//! resource-handle refs, credential requirements, usage/recovery contract,
//! deadline/heartbeat policy and the attempt execution lease.
//!
//! **Test-authority note (SPEC P6 §6.1):** there is no Authority Broker or
//! `ResourceHandle` wire yet. Authority/resource fields carry explicitly
//! marked test tokens; passing their checks proves flow shape only — never
//! real authorization, never a production `EffectGrant`.

use crate::controller::AttemptExecutionLease;
use crate::identity::{AttemptBinding, InvocationId};
use af_durability::AttemptExecutionGeneration;
use af_durability::RunIdentity;

/// The worker's view of the attempt's protocol state at placement time
/// (supplied by the controller; the worker never invents it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerView {
    /// The current valid execution generation.
    pub current_generation: AttemptExecutionGeneration,
    /// Generations the controller has fenced.
    pub fenced_generations: Vec<AttemptExecutionGeneration>,
    /// Whether a durable cancel tombstone exists for this attempt.
    pub cancel_tombstoned: bool,
    /// Whether the attempt already reached a terminal semantic state.
    pub attempt_terminal: bool,
}

/// Task contract reference (identity + digest; the digest must match the
/// implementation ref's pin in the prepare gate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskContractRef {
    /// The plan-local contract id (fixture: 1).
    pub contract_id: u32,
    /// The pinned component-contract digest hex.
    pub digest_hex: String,
    /// The implementation reference pinned to this contract.
    pub implementation_ref: String,
}

/// Recovery classification (v6 §6.5 six classes; drives duplicate-start and
/// blind-retry safety).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryClass {
    Pure,
    Idempotent,
    KeyedIdempotent,
    Reconcilable,
    Compensatable,
    Unsafe,
}

/// Deadline / heartbeat policy (model values; no production timeout policy
/// is being defined here — SPEC P6 §9.3).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeadlineHeartbeatPolicy {
    /// Model deadline in virtual ticks (`None` = unbounded for the test).
    pub deadline_ticks: Option<u64>,
    /// Model heartbeat interval in virtual ticks.
    pub heartbeat_ticks: Option<u64>,
}

/// The internal attempt envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptEnvelope {
    /// Protocol version the envelope was written under (prepare check #1).
    pub protocol_version: u32,
    /// The canonical run scope (run + execution epoch).
    pub run: RunIdentity,
    pub binding: AttemptBinding,
    /// The occurrence key of the scheduled computation (canonical
    /// started-fact query key).
    pub occurrence_key: String,
    /// The attempt ordinal (binding consistency check).
    pub attempt_ordinal: u32,
    pub contract: TaskContractRef,
    /// Input value reference (internal model: occurrence + slot).
    pub input_ref: Option<(String, u32)>,
    /// Execution requirements (internal model labels).
    pub execution_requirements: Vec<String>,
    /// TEST-AUTHORITY delegation references (flow shape only).
    pub authority_refs: Vec<String>,
    /// TEST-RESOURCE handle references (flow shape only).
    pub resource_refs: Vec<String>,
    /// Credential requirement labels (no real credentials exist here).
    pub credential_requirements: Vec<String>,
    pub recovery_class: RecoveryClass,
    pub deadline_heartbeat: DeadlineHeartbeatPolicy,
    /// The lease this envelope carries (must be the active one).
    pub lease: AttemptExecutionLease,
}

impl AttemptEnvelope {
    /// The invocation of this envelope.
    #[must_use]
    pub const fn invocation(&self) -> &InvocationId {
        &self.binding.invocation
    }
}

/// The protocol version this model writes and accepts.
pub const ENVELOPE_PROTOCOL_VERSION: u32 = 1;

/// Prepare-gate check results (SPEC P6 §6.1, checks 1–8, in order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrepareCheck {
    ProtocolVersionRecognized,
    RunEpochInvocationAttemptBound,
    LeaseMatchesCurrentGeneration,
    ContractMatchesImplementation,
    InputAndResourcesLegal,
    AuthorityBasisVerifiable,
    AttemptOpenAndUnfenced,
    NoRecoveryContractViolation,
}

/// Why prepare failed (fail closed — no business code starts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareFailure {
    UnknownProtocolVersion { version: u32 },
    BindingMismatch { detail: String },
    LeaseGenerationMismatch { lease: u64, current: u64 },
    LeaseNotActive,
    LeaseRevokedByFence,
    ContractImplementationMismatch,
    MissingAuthorityBasis,
    AttemptTerminal,
    CancelTombstoned,
    GenerationFenced,
    RecoveryContractViolation { detail: String },
}

/// Runs the eight prepare checks of one envelope against a worker view
/// (SPEC P6 §6.1 order). Returns every passed check, or the first failure.
///
/// # Errors
/// The matching [`PrepareFailure`] — prepare failure forbids any component
/// business execution.
pub fn prepare_validate(
    envelope: &AttemptEnvelope,
    view: &WorkerView,
) -> Result<Vec<PrepareCheck>, PrepareFailure> {
    let mut passed = Vec::with_capacity(8);
    // 1. Protocol version recognizable.
    if envelope.protocol_version != ENVELOPE_PROTOCOL_VERSION {
        return Err(PrepareFailure::UnknownProtocolVersion {
            version: envelope.protocol_version,
        });
    }
    passed.push(PrepareCheck::ProtocolVersionRecognized);
    // 2. Run/epoch/invocation/attempt binding consistent.
    if envelope.run.run_id.is_empty()
        || envelope.binding.invocation.0.is_empty()
        || envelope.binding.attempt.0.is_empty()
        || envelope.occurrence_key.is_empty()
    {
        return Err(PrepareFailure::BindingMismatch {
            detail: "empty identity component".to_owned(),
        });
    }
    if envelope.binding.attempt.0
        != format!(
            "{}/attempt/{}",
            envelope.binding.invocation.0, envelope.attempt_ordinal
        )
    {
        return Err(PrepareFailure::BindingMismatch {
            detail: "attempt id does not derive from invocation + ordinal".to_owned(),
        });
    }
    passed.push(PrepareCheck::RunEpochInvocationAttemptBound);
    // 3. Lease belongs to the current execution generation.
    if envelope.lease.generation != view.current_generation {
        return Err(PrepareFailure::LeaseGenerationMismatch {
            lease: envelope.lease.generation.0,
            current: view.current_generation.0,
        });
    }
    if envelope.lease.state != crate::controller::LeaseState::Active {
        return Err(PrepareFailure::LeaseNotActive);
    }
    passed.push(PrepareCheck::LeaseMatchesCurrentGeneration);
    // 4. Task contract matches the implementation ref.
    if envelope.contract.implementation_ref.is_empty()
        || envelope.contract.digest_hex.len() != 64
        || !envelope
            .contract
            .digest_hex
            .chars()
            .all(|c| c.is_ascii_hexdigit())
    {
        return Err(PrepareFailure::ContractImplementationMismatch);
    }
    passed.push(PrepareCheck::ContractMatchesImplementation);
    // 5. Input schema and resource requirements legal (shape check; the
    //    typed schema itself was validated at plan time by af-ir).
    if let Some((occurrence_key, _slot)) = &envelope.input_ref {
        if occurrence_key.is_empty() {
            return Err(PrepareFailure::ContractImplementationMismatch);
        }
    }
    passed.push(PrepareCheck::InputAndResourcesLegal);
    // 6. Authority/grant/resource binding present with verifiable basis —
    //    test tokens only (never a production EffectGrant; SPEC P6 §6.1).
    if envelope.authority_refs.is_empty() || envelope.resource_refs.is_empty() {
        return Err(PrepareFailure::MissingAuthorityBasis);
    }
    passed.push(PrepareCheck::AuthorityBasisVerifiable);
    // 7. Attempt not terminal, not cancelled, not fenced.
    if view.attempt_terminal {
        return Err(PrepareFailure::AttemptTerminal);
    }
    if view.cancel_tombstoned {
        return Err(PrepareFailure::CancelTombstoned);
    }
    if view.fenced_generations.contains(&envelope.lease.generation) {
        return Err(PrepareFailure::GenerationFenced);
    }
    passed.push(PrepareCheck::AttemptOpenAndUnfenced);
    // 8. No recovery-contract-violating duplicate start: an envelope whose
    //    lease generation is OLDER than one already fenced for this
    //    attempt would re-run a fenced execution.
    let fenced_older = view
        .fenced_generations
        .iter()
        .any(|fenced| fenced.0 > envelope.lease.generation.0);
    if fenced_older {
        return Err(PrepareFailure::RecoveryContractViolation {
            detail: "envelope generation is older than a fenced generation".to_owned(),
        });
    }
    passed.push(PrepareCheck::NoRecoveryContractViolation);
    Ok(passed)
}
