//! Privileged action lifecycle and crash-safety model (P19 task §6/§7).
//!
//! Two identities are deliberately distinct:
//! - the **Audit Append Identity** decides whether an audit record is
//!   duplicated (P18 stream idempotency);
//! - the [`ProtectedActionIdentity`] decides whether the logical privileged
//!   action itself has started, completed, failed or is unknown.
//!
//! A deduplicated audit record never proves external exactly-once
//! execution: the strongest available claim is
//! [`MODEL_ACTION_DEDUPLICATION_VERIFIED`].

use crate::hardening::HardeningError;
use crate::recorder::RecorderWritePath;
use std::collections::BTreeMap;

/// Claim marker for in-model action deduplication (never external exactly-once).
pub const MODEL_ACTION_DEDUPLICATION_VERIFIED: &str = "MODEL_ACTION_DEDUPLICATION_VERIFIED";
/// Marker showing external exactly-once is intentionally unavailable.
pub const EXTERNAL_EXACTLY_ONCE_UNVERIFIED: &str = "EXTERNAL_EXACTLY_ONCE_UNVERIFIED";

/// The logical identity of one protected action. It is a distinct newtype
/// and cannot be built from a bare audit idempotency string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProtectedActionIdentity {
    /// Stable action identifier.
    pub action_id: String,
    /// Delivery attempt identifier; redelivery changes this without
    /// changing the logical action.
    pub delivery_id: String,
}

impl ProtectedActionIdentity {
    /// Constructs an identity from explicit parts.
    #[must_use]
    pub fn new(action_id: &str, delivery_id: &str) -> Self {
        Self {
            action_id: action_id.to_string(),
            delivery_id: delivery_id.to_string(),
        }
    }
}

/// The privileged action lifecycle states (P19 task §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ActionState {
    /// Request passed structural validation.
    RequestValidated,
    /// Primary evidence resolved to an authoritative level.
    AuthorityVerified,
    /// Durable audit commit is required before start.
    AuditCommitRequired,
    /// Audit commit landed in the in-model witness.
    AuditCommittedInModel,
    /// All start gates passed.
    ActionReady,
    /// The external invocation was started.
    ActionInvocationStarted,
    /// An outcome was observed.
    ActionOutcomeObserved,
    /// The outcome may have happened but cannot be confirmed.
    ActionOutcomeUnknown,
    /// Independent reconciliation is required.
    ReconciliationRequired,
    /// Terminal confirmation after reconciliation.
    TerminalConfirmed,
    /// Rejected by policy/authority.
    Rejected,
    /// Blocked operationally (e.g. recorder unavailable).
    Blocked,
}

impl ActionState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ActionState::RequestValidated => "REQUEST_VALIDATED",
            ActionState::AuthorityVerified => "AUTHORITY_VERIFIED",
            ActionState::AuditCommitRequired => "AUDIT_COMMIT_REQUIRED",
            ActionState::AuditCommittedInModel => "AUDIT_COMMITTED_IN_MODEL",
            ActionState::ActionReady => "ACTION_READY",
            ActionState::ActionInvocationStarted => "ACTION_INVOCATION_STARTED",
            ActionState::ActionOutcomeObserved => "ACTION_OUTCOME_OBSERVED",
            ActionState::ActionOutcomeUnknown => "ACTION_OUTCOME_UNKNOWN",
            ActionState::ReconciliationRequired => "RECONCILIATION_REQUIRED",
            ActionState::TerminalConfirmed => "TERMINAL_CONFIRMED",
            ActionState::Rejected => "REJECTED",
            ActionState::Blocked => "BLOCKED",
        }
    }

    /// Whether the state is terminal.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            ActionState::TerminalConfirmed | ActionState::Rejected | ActionState::Blocked
        )
    }

    /// Whether a blind retry is forbidden.
    #[must_use]
    pub const fn retry_forbidden(self) -> bool {
        matches!(
            self,
            ActionState::ActionOutcomeUnknown | ActionState::ReconciliationRequired
        )
    }
}

/// The two independent gate results; they must never be merged into one
/// `audit_ok` boolean (P19 task §7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DualGateVerdict {
    /// Primary evidence resolved to authority-sufficient level.
    pub authority_sufficient: bool,
    /// Pre-action durability requirement satisfied in the model.
    pub pre_action_durability_satisfied: bool,
}

impl DualGateVerdict {
    /// Whether a pre-action-durable action may start.
    #[must_use]
    pub const fn permits_protected_action(&self) -> bool {
        self.authority_sufficient && self.pre_action_durability_satisfied
    }
}

/// One tracked action in the deterministic model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedAction {
    /// Logical action id (the redelivery-stable key).
    pub action_id: String,
    /// Last seen delivery id (redelivery changes this).
    pub delivery_id: String,
    /// Current state.
    pub state: ActionState,
    /// Audit idempotency key used for its durable commit.
    pub audit_idempotency_key: String,
    /// Recorded audit sequence once committed.
    pub audit_seq: Option<u64>,
    /// Number of start attempts; stays at one across redelivery.
    pub start_attempts: u64,
    /// Claim level the model can support.
    pub claim: &'static str,
}

/// Deterministic in-model protected action machine. No external provider
/// is invoked; the "execution" is a test-only counter.
#[derive(Debug, Clone, Default)]
pub struct ProtectedActionMachine {
    // Keyed by the logical action id so redelivery with a new delivery id
    // reaches the same tracked action.
    actions: BTreeMap<String, TrackedAction>,
    /// Test-only count of action starts.
    start_counter: u64,
}

impl ProtectedActionMachine {
    /// Creates an empty machine.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Observed start count; rejection paths must keep this unchanged.
    #[must_use]
    pub fn start_counter(&self) -> u64 {
        self.start_counter
    }

    /// Looks up a tracked action by its logical identity. Redelivery with
    /// a new delivery id reaches the same entry.
    #[must_use]
    pub fn state_of(&self, identity: &ProtectedActionIdentity) -> Option<ActionState> {
        self.actions
            .get(&identity.action_id)
            .map(|action| action.state)
    }

    /// Number of tracked actions.
    #[must_use]
    pub fn tracked_count(&self) -> usize {
        self.actions.len()
    }

    /// Evaluates the two independent start gates.
    ///
    /// `policy_permit` is the PDP decision; `recorder_available` models the
    /// operational recorder state; `authority_resolved` comes from the
    /// evidence resolver.
    #[must_use]
    pub fn evaluate_gates(
        policy_permit: bool,
        recorder_available: bool,
        authority_resolved: bool,
        write_path: RecorderWritePath,
    ) -> DualGateVerdict {
        let authority_sufficient = policy_permit && authority_resolved;
        let pre_action_durability_satisfied = match write_path {
            // Primary-evidence-sufficient actions do not require a
            // pre-action durable audit commit.
            RecorderWritePath::PrimaryEvidenceSufficient => true,
            RecorderWritePath::PreActionDurable => recorder_available,
        };
        DualGateVerdict {
            authority_sufficient,
            pre_action_durability_satisfied,
        }
    }

    /// P21 mandatory-admission transition. The free-form
    /// `request_start` entry was removed: a protected action can only
    /// reach a startable state with a sealed
    /// [`crate::admission::ActionAdmissionPermit`] produced by
    /// [`crate::admission::MandatoryActionGate`]. The P19
    /// [`DualGateVerdict`] is accepted only as diagnostic evidence; it
    /// cannot authorize the transition by itself.
    ///
    /// # Errors
    /// MGV-001 on identity conflation, MGV-004 when the permit binds
    /// another action/context, MGV-012 on retry of an UNKNOWN action.
    pub fn request_start_with_permit(
        &mut self,
        identity: ProtectedActionIdentity,
        audit_idempotency_key: &str,
        gates: DualGateVerdict,
        audit_seq: Option<u64>,
        permit: &crate::admission::ActionAdmissionPermit,
        context: &crate::binding::AuthorityProofContext,
    ) -> Result<ActionState, crate::admission::MandatoryGateError> {
        use crate::admission::MandatoryGateError;
        permit.require_binding(&identity, context)?;
        // Identity separation guard.
        if audit_idempotency_key == identity.action_id {
            return Err(MandatoryGateError::LegacyStartBypass {
                detail: "audit append identity must differ from protected action identity"
                    .to_string(),
            });
        }

        // Redelivery of an existing tracked action (same logical action id).
        if let Some(existing) = self.actions.get(&identity.action_id) {
            if existing.state.retry_forbidden() {
                return Err(MandatoryGateError::UnknownAutoRetried {
                    detail: format!(
                        "action {} is {}; reconciliation required before any retry",
                        identity.action_id,
                        existing.state.as_str()
                    ),
                });
            }
            // Same logical action redelivery: no second start.
            return Ok(existing.state);
        }

        // The permit is the authorization; the boolean gate is recorded
        // for diagnostics but cannot open the transition on its own.
        let _ = &gates;
        let state = match audit_seq {
            Some(_) => ActionState::ActionReady,
            None => ActionState::AuditCommitRequired,
        };
        self.actions.insert(
            identity.action_id.clone(),
            TrackedAction {
                action_id: identity.action_id,
                delivery_id: identity.delivery_id,
                state,
                audit_idempotency_key: audit_idempotency_key.to_string(),
                audit_seq,
                start_attempts: 0,
                claim: MODEL_ACTION_DEDUPLICATION_VERIFIED,
            },
        );
        Ok(state)
    }

    /// Marks an action as invocation-started; increments the start
    /// counter exactly once per logical action.
    ///
    /// # Errors
    /// AHV-009 when the action is not in a startable state.
    pub fn mark_started(
        &mut self,
        identity: &ProtectedActionIdentity,
    ) -> Result<ActionState, HardeningError> {
        let Some(action) = self.actions.get_mut(&identity.action_id) else {
            return Err(HardeningError::UnknownActionAutoRetried {
                detail: "unknown action cannot be started".to_string(),
            });
        };
        if action.state != ActionState::ActionReady {
            return Err(HardeningError::UnknownActionAutoRetried {
                detail: format!("action in state {} cannot start", action.state.as_str()),
            });
        }
        action.state = ActionState::ActionInvocationStarted;
        action.start_attempts += 1;
        self.start_counter += 1;
        Ok(action.state)
    }

    /// Records an observed outcome.
    pub fn mark_outcome(
        &mut self,
        identity: &ProtectedActionIdentity,
        observed: bool,
    ) -> ActionState {
        let next = if observed {
            ActionState::ActionOutcomeObserved
        } else {
            ActionState::ActionOutcomeUnknown
        };
        if let Some(action) = self.actions.get_mut(&identity.action_id) {
            action.state = next;
            if next == ActionState::ActionOutcomeUnknown {
                action.claim = EXTERNAL_EXACTLY_ONCE_UNVERIFIED;
            }
        }
        next
    }

    /// Moves an UNKNOWN action to explicit reconciliation; blind retry
    /// stays forbidden.
    ///
    /// # Errors
    /// AHV-009 if the action is not currently UNKNOWN.
    pub fn require_reconciliation(
        &mut self,
        identity: &ProtectedActionIdentity,
    ) -> Result<ActionState, HardeningError> {
        let Some(action) = self.actions.get_mut(&identity.action_id) else {
            return Err(HardeningError::UnknownActionAutoRetried {
                detail: "unknown action cannot enter reconciliation".to_string(),
            });
        };
        if action.state != ActionState::ActionOutcomeUnknown {
            return Err(HardeningError::UnknownActionAutoRetried {
                detail: format!(
                    "only UNKNOWN actions require reconciliation, got {}",
                    action.state.as_str()
                ),
            });
        }
        action.state = ActionState::ReconciliationRequired;
        Ok(action.state)
    }

    /// Terminal confirmation only after reconciliation evidence.
    pub fn confirm_terminal(&mut self, identity: &ProtectedActionIdentity) -> ActionState {
        if let Some(action) = self.actions.get_mut(&identity.action_id)
            && (action.state == ActionState::ReconciliationRequired
                || action.state == ActionState::ActionOutcomeObserved)
        {
            action.state = ActionState::TerminalConfirmed;
        }
        self.actions
            .get(&identity.action_id)
            .map_or(ActionState::Blocked, |action| action.state)
    }
}
