//! Mandatory action admission, sealed permits and single-process CAS
//! transition store (P21).
//!
//! INV-P21-01 (mandatory admission): every release-reachable path that
//! starts a protected action must pass through [`MandatoryActionGate`],
//! which verifies the P20 action-bound proof and commit witness together
//! and then issues a sealed [`ActionAdmissionPermit`]. Legacy boolean
//! gates and free-form start calls cannot produce a permit and therefore
//! cannot drive a state transition.
//!
//! INV-P21-03 (crash-safe transition): proof consumption, admission and
//! the action-state transition happen inside one `&mut` boundary on the
//! [`ActionTransitionStore`], guarded by a monotonic CAS version. A crash
//! that leaves the start unconfirmed routes to UNKNOWN/reconciliation,
//! never to a blind retry.
//!
//! The only atomicity claim is [`SINGLE_PROCESS_MODEL_ATOMICITY`];
//! cross-process durable atomicity and external exactly-once stay
//! explicitly blocked.

use crate::action::ProtectedActionIdentity;
use crate::binding::{
    ActionBoundAuthorityProof, AuthorityProofContext, ProofBindingError, ProofUseRegistry,
};
use crate::precommit::PreCommitActionBinding;
use crate::recorder::{PolicyGateDecision, RecorderWritePath};
use crate::resolver::AuthoritySnapshot;
use crate::stream::AuditStream;
use crate::witness::{AuditCommitWitness, TestCommitAuthority, WitnessVerificationContext};
use std::collections::BTreeMap;
use std::fmt;

/// The only atomicity claim supported by this in-process model.
pub const SINGLE_PROCESS_MODEL_ATOMICITY: &str = "SINGLE_PROCESS_MODEL_ATOMICITY";
/// Blocked claim: no cross-process durable transaction exists.
pub const CROSS_PROCESS_DURABLE_ATOMICITY_BLOCKED: &str = "CROSS_PROCESS_DURABLE_ATOMICITY_BLOCKED";
/// Blocked claim: external effect atomic commit is not provable in memory.
pub const EXTERNAL_EFFECT_ATOMIC_COMMIT_BLOCKED: &str = "EXTERNAL_EFFECT_ATOMIC_COMMIT_BLOCKED";
/// Fixed provenance marker for P21 permits.
pub const TEST_ONLY_ADMISSION_PERMIT_PROVENANCE: &str = "TEST_ONLY_ACTION_ADMISSION_PERMIT";

// ---------------------------------------------------------------------------
// MGV stable diagnostic vocabulary (task §14, 21 codes)
// ---------------------------------------------------------------------------

/// All P21 mandatory-gate errors. Stable machine tokens shared by the
/// spec validator, the independent oracle and the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MandatoryGateError {
    /// MGV-001: a legacy start entry is used without mandatory admission.
    LegacyStartBypass {
        /// Detail.
        detail: String,
    },
    /// MGV-002: admission requested without a valid authority proof.
    UnauthorizedAdmission {
        /// Detail.
        detail: String,
    },
    /// MGV-003: a permit is forged outside the mandatory gate.
    PermitForged {
        /// Detail.
        detail: String,
    },
    /// MGV-004: a permit is replayed for another action.
    PermitCrossAction {
        /// Detail.
        detail: String,
    },
    /// MGV-005: a permit is consumed more than once.
    PermitDoubleConsumption {
        /// Detail.
        detail: String,
    },
    /// MGV-006: the pre-commit binding is incomplete or missing.
    IncompletePreCommitBinding {
        /// Detail.
        detail: String,
    },
    /// MGV-007: a committed record is re-bound to another action after commit.
    PostCommitRebinding {
        /// Detail.
        detail: String,
    },
    /// MGV-008: the commit record and witness bindings disagree.
    CommitWitnessBindingMismatch {
        /// Detail.
        detail: String,
    },
    /// MGV-009: proof consumption and admission state diverged.
    ConsumptionAdmissionInconsistency {
        /// Detail.
        detail: String,
    },
    /// MGV-010: admission and the action machine diverged.
    AdmissionMachineInconsistency {
        /// Detail.
        detail: String,
    },
    /// MGV-011: stale owner/fence at transition time.
    StaleOwnerFence {
        /// Detail.
        detail: String,
    },
    /// MGV-012: an UNKNOWN action is automatically retried.
    UnknownAutoRetried {
        /// Detail.
        detail: String,
    },
    /// MGV-013: a commit ACK loss is misread as "not committed".
    CommitAckLossMisclassified {
        /// Detail.
        detail: String,
    },
    /// MGV-014: recovery lacks a trustworthy state record.
    UntrustedRecoveryState {
        /// Detail.
        detail: String,
    },
    /// MGV-015: the legacy correction string is used as sufficient authority.
    LegacyCorrectionBypass {
        /// Detail.
        detail: String,
    },
    /// MGV-016: the legacy generic incident verdict bypasses identity binding.
    LegacyIncidentBypass {
        /// Detail.
        detail: String,
    },
    /// MGV-017: a legacy legal-hold path bypasses the operation proof.
    LegacyHoldBypass {
        /// Detail.
        detail: String,
    },
    /// MGV-018: a test commit is presented as production durability.
    TestCommitMasqueradesDurable {
        /// Detail.
        detail: String,
    },
    /// MGV-019: model atomicity is reported as durable atomicity.
    ModelAtomicityMasqueradesDurable {
        /// Detail.
        detail: String,
    },
    /// MGV-020: an unauthorized RATIFIED/ABI/golden claim is made.
    UnauthorizedMaturityClaim {
        /// Detail.
        detail: String,
    },
    /// MGV-021: the release gate is reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
}

impl MandatoryGateError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            MandatoryGateError::LegacyStartBypass { .. } => "MGV-001",
            MandatoryGateError::UnauthorizedAdmission { .. } => "MGV-002",
            MandatoryGateError::PermitForged { .. } => "MGV-003",
            MandatoryGateError::PermitCrossAction { .. } => "MGV-004",
            MandatoryGateError::PermitDoubleConsumption { .. } => "MGV-005",
            MandatoryGateError::IncompletePreCommitBinding { .. } => "MGV-006",
            MandatoryGateError::PostCommitRebinding { .. } => "MGV-007",
            MandatoryGateError::CommitWitnessBindingMismatch { .. } => "MGV-008",
            MandatoryGateError::ConsumptionAdmissionInconsistency { .. } => "MGV-009",
            MandatoryGateError::AdmissionMachineInconsistency { .. } => "MGV-010",
            MandatoryGateError::StaleOwnerFence { .. } => "MGV-011",
            MandatoryGateError::UnknownAutoRetried { .. } => "MGV-012",
            MandatoryGateError::CommitAckLossMisclassified { .. } => "MGV-013",
            MandatoryGateError::UntrustedRecoveryState { .. } => "MGV-014",
            MandatoryGateError::LegacyCorrectionBypass { .. } => "MGV-015",
            MandatoryGateError::LegacyIncidentBypass { .. } => "MGV-016",
            MandatoryGateError::LegacyHoldBypass { .. } => "MGV-017",
            MandatoryGateError::TestCommitMasqueradesDurable { .. } => "MGV-018",
            MandatoryGateError::ModelAtomicityMasqueradesDurable { .. } => "MGV-019",
            MandatoryGateError::UnauthorizedMaturityClaim { .. } => "MGV-020",
            MandatoryGateError::ReleaseGateOpened { .. } => "MGV-021",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            MandatoryGateError::LegacyStartBypass { .. } => "legacy_start_bypass",
            MandatoryGateError::UnauthorizedAdmission { .. } => "unauthorized_admission",
            MandatoryGateError::PermitForged { .. } => "permit_forged",
            MandatoryGateError::PermitCrossAction { .. } => "permit_cross_action",
            MandatoryGateError::PermitDoubleConsumption { .. } => "permit_double_consumption",
            MandatoryGateError::IncompletePreCommitBinding { .. } => {
                "incomplete_pre_commit_binding"
            }
            MandatoryGateError::PostCommitRebinding { .. } => "post_commit_rebinding",
            MandatoryGateError::CommitWitnessBindingMismatch { .. } => {
                "commit_witness_binding_mismatch"
            }
            MandatoryGateError::ConsumptionAdmissionInconsistency { .. } => {
                "consumption_admission_inconsistency"
            }
            MandatoryGateError::AdmissionMachineInconsistency { .. } => {
                "admission_machine_inconsistency"
            }
            MandatoryGateError::StaleOwnerFence { .. } => "stale_owner_fence",
            MandatoryGateError::UnknownAutoRetried { .. } => "unknown_auto_retried",
            MandatoryGateError::CommitAckLossMisclassified { .. } => {
                "commit_ack_loss_misclassified"
            }
            MandatoryGateError::UntrustedRecoveryState { .. } => "untrusted_recovery_state",
            MandatoryGateError::LegacyCorrectionBypass { .. } => "legacy_correction_bypass",
            MandatoryGateError::LegacyIncidentBypass { .. } => "legacy_incident_bypass",
            MandatoryGateError::LegacyHoldBypass { .. } => "legacy_hold_bypass",
            MandatoryGateError::TestCommitMasqueradesDurable { .. } => {
                "test_commit_masquerades_durable"
            }
            MandatoryGateError::ModelAtomicityMasqueradesDurable { .. } => {
                "model_atomicity_masquerades_durable"
            }
            MandatoryGateError::UnauthorizedMaturityClaim { .. } => "unauthorized_maturity_claim",
            MandatoryGateError::ReleaseGateOpened { .. } => "release_gate_opened",
        }
    }
}

impl fmt::Display for MandatoryGateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for MandatoryGateError {}

// ---------------------------------------------------------------------------
// Transition state chain (task §8.1)
// ---------------------------------------------------------------------------

/// The single logical transition chain for one protected action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TransitionState {
    /// The authority proof passed revalidation.
    ProofValidated,
    /// Proof consumption was reserved on the transition store.
    ConsumptionReserved,
    /// The mandatory gate granted admission.
    AdmissionGranted,
    /// The action-state transition was committed in the model.
    TransitionCommitted,
    /// The action start is authorized (permit issued).
    StartAuthorized,
    /// The deterministic model invocation started.
    InvocationStarted,
    /// An outcome was observed and recorded.
    OutcomeObserved,
    /// The outcome is unknown; reconciliation is required.
    OutcomeUnknown,
}

impl TransitionState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            TransitionState::ProofValidated => "PROOF_VALIDATED",
            TransitionState::ConsumptionReserved => "CONSUMPTION_RESERVED",
            TransitionState::AdmissionGranted => "ADMISSION_GRANTED",
            TransitionState::TransitionCommitted => "TRANSITION_COMMITTED",
            TransitionState::StartAuthorized => "START_AUTHORIZED",
            TransitionState::InvocationStarted => "INVOCATION_STARTED",
            TransitionState::OutcomeObserved => "OUTCOME_OBSERVED",
            TransitionState::OutcomeUnknown => "OUTCOME_UNKNOWN",
        }
    }

    /// Whether the state forbids a new start (UNKNOWN and later).
    #[must_use]
    pub const fn blocks_new_start(self) -> bool {
        matches!(self, TransitionState::OutcomeUnknown)
    }
}

/// One immutable transition record held by the CAS store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionRecord {
    /// Logical action id.
    pub action_id: String,
    /// Current transition state.
    pub state: TransitionState,
    /// Monotonic CAS version, starting at 1.
    pub cas_version: u64,
    /// Authority revision bound at admission.
    pub authority_revision: u64,
    /// Owner generation bound at admission.
    pub owner_generation: u64,
    /// Id of the permit that authorized the start, if issued.
    pub permit_id: Option<String>,
    /// Proof id consumed for this action.
    pub proof_id: String,
    /// Bound commit generation, if a witness was required.
    pub commit_generation: Option<u64>,
}

/// Deterministic identity of the state owner that issues and consumes
/// permits. Derived from a stable label, never from randomness; it scopes
/// permit consumption so a foreign store cannot accept a permit (INV-P22-02).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AdmissionStoreIdentity {
    /// Stable deterministic label.
    pub label: String,
}

impl AdmissionStoreIdentity {
    /// Creates a deterministic store identity from a stable label.
    #[must_use]
    pub fn new(label: &str) -> Self {
        Self {
            label: label.to_string(),
        }
    }

    /// The default in-process store identity (backward compatible).
    #[must_use]
    pub fn default_in_process() -> Self {
        Self::new("in-process-default-store")
    }
}

impl fmt::Display for AdmissionStoreIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// Deterministic single-process transition store. One logical action has
/// exactly one track; conflicting transitions lose the CAS compare.
/// Every permit is scoped to this store's identity (INV-P22-02).
///
/// P24 (INV-P24-01): a freshly constructed store carries no registry
/// ownership. [`crate::enforcement::bind_store_ownership`] is the only way
/// to attach a sealed ownership view, and every CAS mutation fails closed
/// until the store is bound.
#[derive(Debug, Clone)]
pub struct ActionTransitionStore {
    identity: AdmissionStoreIdentity,
    tracks: BTreeMap<String, TransitionRecord>,
    /// Monotonic counter of committed transitions (not starts).
    transition_count: u64,
    /// Count of rejected CAS conflicts.
    conflict_count: u64,
    /// Sealed registry ownership bound to this store (P24); `None` means
    /// the store cannot commit security-sensitive transitions.
    ownership: Option<crate::enforcement::StoreOwnershipBindingView>,
}

impl Default for ActionTransitionStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ActionTransitionStore {
    /// Creates an empty store with the default in-process identity.
    #[must_use]
    pub fn new() -> Self {
        Self::with_identity(AdmissionStoreIdentity::default_in_process())
    }

    /// Creates an empty store with an explicit state-owner identity.
    #[must_use]
    pub fn with_identity(identity: AdmissionStoreIdentity) -> Self {
        Self {
            identity,
            tracks: BTreeMap::new(),
            transition_count: 0,
            conflict_count: 0,
            ownership: None,
        }
    }

    /// The identity of this state owner.
    #[must_use]
    pub fn identity(&self) -> &AdmissionStoreIdentity {
        &self.identity
    }

    /// Attaches a sealed registry ownership view. Only the enforcement
    /// layer calls this, via the token-bound helper.
    pub(crate) fn bind_ownership(&mut self, view: crate::enforcement::StoreOwnershipBindingView) {
        self.ownership = Some(view);
    }

    /// The sealed ownership view currently bound, if any.
    #[must_use]
    pub fn ownership_view(&self) -> Option<&crate::enforcement::StoreOwnershipBindingView> {
        self.ownership.as_ref()
    }

    /// Whether the store was bound to registry-verified ownership.
    #[must_use]
    pub const fn is_ownership_bound(&self) -> bool {
        self.ownership.is_some()
    }

    /// Looks up the track for an action.
    #[must_use]
    pub fn record(&self, action_id: &str) -> Option<&TransitionRecord> {
        self.tracks.get(action_id)
    }

    /// Number of distinct action tracks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether the store holds no track.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Total committed transitions.
    #[must_use]
    pub const fn transition_count(&self) -> u64 {
        self.transition_count
    }

    /// Observed CAS conflicts.
    #[must_use]
    pub const fn conflict_count(&self) -> u64 {
        self.conflict_count
    }

    /// CAS compare-and-swap. The expected version must match the current
    /// track version (or 0 for a new action). On success the version
    /// advances and the transition counter increments. Clone-and-swap
    /// semantics: a failed compare never mutates state.
    pub fn cas(
        &mut self,
        action_id: &str,
        expected_version: u64,
        next: TransitionRecord,
    ) -> Result<u64, MandatoryGateError> {
        // INV-P24-01: an unowned store can never commit a security-
        // sensitive transition, regardless of the CAS version presented.
        if self.ownership.is_none() {
            return Err(MandatoryGateError::UnauthorizedAdmission {
                detail:
                    "CAS refused: transition store has no registry-verified ownership (AEV-001)"
                        .to_string(),
            });
        }
        let current_version = self
            .tracks
            .get(action_id)
            .map_or(0, |record| record.cas_version);
        if current_version != expected_version {
            self.conflict_count += 1;
            return Err(MandatoryGateError::ConsumptionAdmissionInconsistency {
                detail: format!(
                    "CAS conflict for {action_id}: expected v{expected_version}, found v{current_version}"
                ),
            });
        }
        if next.action_id != action_id {
            return Err(MandatoryGateError::AdmissionMachineInconsistency {
                detail: "transition record binds a different action id".to_string(),
            });
        }
        let new_version = expected_version + 1;
        if next.cas_version != new_version {
            return Err(MandatoryGateError::AdmissionMachineInconsistency {
                detail: "transition record must carry the successor CAS version".to_string(),
            });
        }
        self.tracks.insert(action_id.to_string(), next);
        self.transition_count += 1;
        Ok(new_version)
    }
}

// ---------------------------------------------------------------------------
// Sealed admission permit (task §9)
// ---------------------------------------------------------------------------

/// A sealed permit proving one action-state transition passed the
/// mandatory gate. Private fields, no public constructor: only
/// [`MandatoryActionGate::admit`] can produce one. A permit never mints
/// grant authority and never becomes a journal fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionAdmissionPermit {
    permit_id: String,
    /// State owner that issued this permit (INV-P22-02 store scoping).
    store_identity: AdmissionStoreIdentity,
    action_id: String,
    delivery_id: String,
    exact_intent_digest: crate::integrity::DraftAuditDigest,
    run_id: String,
    execution_epoch: u64,
    required_scope: String,
    authority_revision: u64,
    owner_generation: u64,
    proof_id: String,
    commit_generation: Option<u64>,
    bound_commitment: String,
    cas_version: u64,
    provenance: &'static str,
}

impl ActionAdmissionPermit {
    /// Deterministic permit id.
    #[must_use]
    pub fn permit_id(&self) -> &str {
        &self.permit_id
    }
    /// State owner that issued this permit.
    #[must_use]
    pub fn store_identity(&self) -> &AdmissionStoreIdentity {
        &self.store_identity
    }
    /// Bound action id.
    #[must_use]
    pub fn action_id(&self) -> &str {
        &self.action_id
    }
    /// Bound delivery id.
    #[must_use]
    pub fn delivery_id(&self) -> &str {
        &self.delivery_id
    }
    /// Bound intent digest.
    #[must_use]
    pub fn exact_intent_digest(&self) -> &crate::integrity::DraftAuditDigest {
        &self.exact_intent_digest
    }
    /// Bound run.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }
    /// Bound epoch.
    #[must_use]
    pub const fn execution_epoch(&self) -> u64 {
        self.execution_epoch
    }
    /// Bound scope.
    #[must_use]
    pub fn required_scope(&self) -> &str {
        &self.required_scope
    }
    /// Bound authority revision.
    #[must_use]
    pub const fn authority_revision(&self) -> u64 {
        self.authority_revision
    }
    /// Bound owner generation.
    #[must_use]
    pub const fn owner_generation(&self) -> u64 {
        self.owner_generation
    }
    /// Consumed proof id.
    #[must_use]
    pub fn proof_id(&self) -> &str {
        &self.proof_id
    }
    /// Witnessed commit generation when the durable path was used.
    #[must_use]
    pub const fn commit_generation(&self) -> Option<u64> {
        self.commit_generation
    }
    /// Pre-commit binding commitment carried by the permit.
    #[must_use]
    pub fn bound_commitment(&self) -> &str {
        &self.bound_commitment
    }
    /// CAS version the transition was committed at.
    #[must_use]
    pub const fn cas_version(&self) -> u64 {
        self.cas_version
    }
    /// Fixed test-only provenance.
    #[must_use]
    pub const fn provenance(&self) -> &'static str {
        self.provenance
    }

    /// Permit-to-action binding check used by every consuming state
    /// transition. A permit can never serve another action/intent/run.
    ///
    /// # Errors
    /// MGV-004 on any binding mismatch.
    pub fn require_binding(
        &self,
        identity: &ProtectedActionIdentity,
        context: &AuthorityProofContext,
    ) -> Result<(), MandatoryGateError> {
        if identity.action_id != self.action_id {
            return Err(MandatoryGateError::PermitCrossAction {
                detail: format!(
                    "permit for {} cannot serve {}",
                    self.action_id, identity.action_id
                ),
            });
        }
        if context.run_id != self.run_id
            || context.execution_epoch != self.execution_epoch
            || context.required_scope != self.required_scope
            || context.exact_intent_digest != self.exact_intent_digest
            || context.authority_revision != self.authority_revision
            || context.owner_generation != self.owner_generation
        {
            return Err(MandatoryGateError::PermitCrossAction {
                detail: "permit context differs from the current action context".to_string(),
            });
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Mandatory gate: the single admission boundary (INV-P21-01)
// ---------------------------------------------------------------------------

/// All inputs for one mandatory admission decision.
#[derive(Debug)]
pub struct MandatoryAdmissionRequest<'a> {
    /// Logical action identity.
    pub identity: &'a ProtectedActionIdentity,
    /// Recorder write path.
    pub write_path: RecorderWritePath,
    /// Policy gate decision.
    pub policy: PolicyGateDecision,
    /// Operational recorder availability.
    pub recorder_available: bool,
    /// Action-bound authority proof (mandatory).
    pub proof: &'a ActionBoundAuthorityProof,
    /// Commit witness (mandatory on the pre-action-durable path).
    pub witness: Option<&'a AuditCommitWitness>,
    /// Current proof context.
    pub proof_context: &'a AuthorityProofContext,
    /// Current authority snapshot.
    pub snapshot: &'a AuthoritySnapshot,
    /// Witness verification context.
    pub witness_context: &'a WitnessVerificationContext,
    /// Commit authority holding the queryable facts.
    pub commit_authority: &'a TestCommitAuthority,
    /// Stream the witness belongs to.
    pub stream: &'a AuditStream,
    /// Pre-commit action binding.
    pub binding: &'a PreCommitActionBinding,
    /// Single-use proof registry.
    pub registry: &'a mut ProofUseRegistry,
    /// CAS transition store.
    pub store: &'a mut ActionTransitionStore,
    /// P24: test registry that minted the sealed ownership context.
    pub authority_registry: &'a crate::store_authority::TestStoreAuthorityRegistry,
    /// P24: sealed, current store-ownership context (INV-P24-01).
    pub store_authority: &'a crate::enforcement::VerifiedStoreOwnershipContext,
}

/// The unique mandatory admission gate. Admission, proof consumption and
/// the CAS transition commit happen in one `&mut self` call, so no
/// independent mutation window exists between them (INV-P21-03).
#[derive(Debug, Clone, Default)]
pub struct MandatoryActionGate {
    admitted_count: u64,
    rejected_count: u64,
    rejections: Vec<MandatoryGateError>,
}

impl MandatoryActionGate {
    /// Creates an empty gate.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of admissions; rejections never move this counter.
    #[must_use]
    pub const fn admitted_count(&self) -> u64 {
        self.admitted_count
    }

    /// Number of rejections.
    #[must_use]
    pub const fn rejected_count(&self) -> u64 {
        self.rejected_count
    }

    /// Recorded rejection errors in order.
    #[must_use]
    pub fn rejections(&self) -> &[MandatoryGateError] {
        &self.rejections
    }

    /// Performs the mandatory admission. On success returns a sealed
    /// permit; the transition store already holds the committed
    /// START_AUTHORIZED track, so a later crash can never observe
    /// "admitted but no state".
    pub fn admit(
        &mut self,
        request: &mut MandatoryAdmissionRequest<'_>,
    ) -> Result<ActionAdmissionPermit, MandatoryGateError> {
        match Self::evaluate(request) {
            Ok(permit) => {
                self.admitted_count += 1;
                Ok(permit)
            }
            Err(error) => {
                self.rejected_count += 1;
                self.rejections.push(error.clone());
                Err(error)
            }
        }
    }

    fn evaluate(
        request: &mut MandatoryAdmissionRequest<'_>,
    ) -> Result<ActionAdmissionPermit, MandatoryGateError> {
        // 0. INV-P24-01: registry-verified store ownership is mandatory.
        //    The sealed context is checked against the concrete transition
        //    store and the current run-owner fence before any other step.
        request
            .authority_registry
            .verify_admission(
                request.store_authority,
                request.store,
                request.proof_context.owner_generation,
            )
            .map_err(|error| crate::enforcement::map_enforcement_error(&error))?;
        // 1. UNKNOWN tracks forbid any new admission (INV-P21-04).
        if let Some(record) = request.store.record(&request.identity.action_id)
            && record.state.blocks_new_start()
        {
            return Err(MandatoryGateError::UnknownAutoRetried {
                detail: format!(
                    "action {} is {}; reconciliation first",
                    request.identity.action_id,
                    record.state.as_str()
                ),
            });
        }
        // 2. Policy denial is an authorization outcome.
        if request.policy == PolicyGateDecision::Deny {
            return Err(MandatoryGateError::UnauthorizedAdmission {
                detail: "policy denied the action".to_string(),
            });
        }
        // 3. The pre-commit binding must be complete and match the context.
        request.binding.require_complete().map_err(|error| {
            MandatoryGateError::IncompletePreCommitBinding {
                detail: error.to_string(),
            }
        })?;
        if request.binding.action_id != request.identity.action_id
            || request.binding.exact_intent_digest != request.proof_context.exact_intent_digest
            || request.binding.run_id != request.proof_context.run_id
            || request.binding.execution_epoch != request.proof_context.execution_epoch
        {
            return Err(MandatoryGateError::IncompletePreCommitBinding {
                detail: "pre-commit binding does not match the action context".to_string(),
            });
        }
        // 4. Proof revalidation (TOCTOU) and single-use consumption.
        request
            .proof
            .revalidate(request.proof_context, request.snapshot)
            .map_err(|e| map_binding_error(&e))?;
        request
            .registry
            .record_use(request.proof, &request.identity.action_id)
            .map_err(|e| map_binding_error(&e))?;

        // 5. Witness requirement on the durable path, including post-commit
        //    rebinding rejection (the witness must match the committed record).
        let commit_generation = match request.write_path {
            RecorderWritePath::PrimaryEvidenceSufficient => {
                if !request.recorder_available {
                    // Only the later audit projection is affected; admission proceeds.
                }
                None
            }
            RecorderWritePath::PreActionDurable => {
                if !request.recorder_available {
                    return Err(MandatoryGateError::UnauthorizedAdmission {
                        detail: "recorder unavailable; fail closed on the durable path".to_string(),
                    });
                }
                let witness =
                    request
                        .witness
                        .ok_or(MandatoryGateError::CommitWitnessBindingMismatch {
                            detail: "pre-action-durable admission requires a commit witness"
                                .to_string(),
                        })?;
                request
                    .commit_authority
                    .verify_witness(witness, request.stream, request.witness_context)
                    .map_err(|e| map_binding_error(&e))?;
                // The witness must attest the same pre-commit commitment.
                if witness.action_id() != request.binding.action_id
                    || *witness.exact_intent_digest() != request.binding.exact_intent_digest
                {
                    return Err(MandatoryGateError::PostCommitRebinding {
                        detail: "witness binds a different action/intent than the committed record"
                            .to_string(),
                    });
                }
                Some(witness.commit_generation())
            }
        };

        // 6. Atomic CAS transition: reserve consumption and commit the
        //    START_AUTHORIZED track in one mutation.
        let action_id = request.identity.action_id.clone();
        let expected_version = request
            .store
            .record(&action_id)
            .map_or(0, |record| record.cas_version);
        let new_version = expected_version + 1;
        let record = TransitionRecord {
            action_id: action_id.clone(),
            state: TransitionState::StartAuthorized,
            cas_version: new_version,
            authority_revision: request.proof_context.authority_revision,
            owner_generation: request.proof_context.owner_generation,
            permit_id: None,
            proof_id: request.proof.proof_id().to_string(),
            commit_generation,
        };
        request.store.cas(&action_id, expected_version, record)?;

        let permit = ActionAdmissionPermit {
            permit_id: crate::integrity::frame_hash(
                "af-audit-runtime/admission-permit/1-draft",
                request.binding.commitment().as_bytes(),
            )
            .as_hex()
            .to_string(),
            store_identity: request.store.identity().clone(),
            action_id: request.identity.action_id.clone(),
            delivery_id: request.identity.delivery_id.clone(),
            exact_intent_digest: request.proof_context.exact_intent_digest.clone(),
            run_id: request.proof_context.run_id.clone(),
            execution_epoch: request.proof_context.execution_epoch,
            required_scope: request.proof_context.required_scope.clone(),
            authority_revision: request.proof_context.authority_revision,
            owner_generation: request.proof_context.owner_generation,
            proof_id: request.proof.proof_id().to_string(),
            commit_generation,
            bound_commitment: request.binding.commitment(),
            cas_version: new_version,
            provenance: TEST_ONLY_ADMISSION_PERMIT_PROVENANCE,
        };
        // Record the permit id on the committed track.
        if let Some(track) = request.store.tracks.get_mut(&action_id) {
            track.permit_id = Some(permit.permit_id.clone());
        }
        Ok(permit)
    }
}

/// Maps P20 binding failures onto the P21 mandatory-gate vocabulary.
#[must_use]
fn map_binding_error(error: &ProofBindingError) -> MandatoryGateError {
    let detail = error.to_string();
    match error.code() {
        "PBV-006" | "PBV-007" => MandatoryGateError::StaleOwnerFence { detail },
        "PBV-008" | "PBV-009" => MandatoryGateError::CommitWitnessBindingMismatch { detail },
        "PBV-010" | "PBV-013" => MandatoryGateError::PostCommitRebinding { detail },
        "PBV-014" => MandatoryGateError::UnknownAutoRetried { detail },
        "PBV-015" => MandatoryGateError::LegacyStartBypass { detail },
        _ => MandatoryGateError::UnauthorizedAdmission { detail },
    }
}

// ---------------------------------------------------------------------------
// Permit consumption driving the single lifecycle state machine (task §4.1)
// ---------------------------------------------------------------------------

/// Consumes a permit to drive one [`ProtectedActionMachine`]-style
/// transition. Double consumption is impossible: the transition store
/// records the permit id and a second consume fails MGV-005.
pub fn consume_permit_for_start(
    permit: &ActionAdmissionPermit,
    identity: &ProtectedActionIdentity,
    context: &AuthorityProofContext,
    store: &mut ActionTransitionStore,
) -> Result<TransitionState, MandatoryGateError> {
    permit.require_binding(identity, context)?;
    // INV-P24-01: permit consumption also requires registry-verified
    // ownership; an unbound store fails closed even with a valid permit.
    if store.ownership_view().is_none() {
        return Err(MandatoryGateError::UnauthorizedAdmission {
            detail: "permit consumption refused: store has no registry ownership (AEV-001)"
                .to_string(),
        });
    }
    // INV-P22-02: a permit is only valid at its issuing state owner.
    if permit.store_identity() != store.identity() {
        return Err(MandatoryGateError::UnauthorizedAdmission {
            detail: format!(
                "foreign store permit rejected (CPC-006): permit issued by {}, presented to {}",
                permit.store_identity(),
                store.identity()
            ),
        });
    }
    let Some(record) = store.record(&identity.action_id) else {
        return Err(MandatoryGateError::AdmissionMachineInconsistency {
            detail: "no transition track exists for the permitted action".to_string(),
        });
    };
    match &record.permit_id {
        Some(existing)
            if existing == &permit.permit_id
                && record.state == TransitionState::InvocationStarted =>
        {
            return Err(MandatoryGateError::PermitDoubleConsumption {
                detail: format!("permit {} already consumed", permit.permit_id),
            });
        }
        Some(existing) if existing != &permit.permit_id => {
            return Err(MandatoryGateError::PermitCrossAction {
                detail: "track holds a different permit".to_string(),
            });
        }
        _ => {}
    }
    let next = TransitionRecord {
        state: TransitionState::InvocationStarted,
        cas_version: record.cas_version + 1,
        ..record.clone()
    };
    store.cas(&identity.action_id, record.cas_version, next)?;
    Ok(TransitionState::InvocationStarted)
}

/// Records an observed outcome on the action track. UNKNOWN is terminal
/// until reconciliation evidence arrives.
pub fn record_outcome(
    identity: &ProtectedActionIdentity,
    unknown: bool,
    store: &mut ActionTransitionStore,
) -> Result<TransitionState, MandatoryGateError> {
    let Some(record) = store.record(&identity.action_id) else {
        return Err(MandatoryGateError::UntrustedRecoveryState {
            detail: "cannot record an outcome without a transition track".to_string(),
        });
    };
    let state = if unknown {
        TransitionState::OutcomeUnknown
    } else {
        TransitionState::OutcomeObserved
    };
    let next = TransitionRecord {
        state,
        cas_version: record.cas_version + 1,
        ..record.clone()
    };
    store.cas(&identity.action_id, record.cas_version, next)?;
    Ok(state)
}

/// Guard: model atomicity can never be reported as durable atomicity.
///
/// # Errors
/// MGV-019 on the overstated claim.
pub fn reject_durable_atomicity_claim(claims_durable: bool) -> Result<(), MandatoryGateError> {
    if claims_durable {
        Err(MandatoryGateError::ModelAtomicityMasqueradesDurable {
            detail: "in-process CAS proves only SINGLE_PROCESS_MODEL_ATOMICITY".to_string(),
        })
    } else {
        Ok(())
    }
}

/// Guard: test-only commit evidence can never pass a production gate.
///
/// # Errors
/// MGV-018 on the overstated claim.
pub fn reject_test_commit_as_production(production_claim: bool) -> Result<(), MandatoryGateError> {
    if production_claim {
        Err(MandatoryGateError::TestCommitMasqueradesDurable {
            detail: "test commit witnesses have no production constructor".to_string(),
        })
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod state_smoke {
    use super::*;
    use crate::action::ActionState;
    #[test]
    fn state_ordering_and_blocking() {
        assert!(TransitionState::ProofValidated < TransitionState::StartAuthorized);
        assert!(TransitionState::OutcomeUnknown.blocks_new_start());
        assert!(!TransitionState::InvocationStarted.blocks_new_start());
        assert_eq!(
            ActionState::ActionOutcomeUnknown.as_str(),
            "ACTION_OUTCOME_UNKNOWN"
        );
    }
}
