//! `af-effect-runtime` — the internal security enforcement model
//! (P8, SPEC §0): exact EffectIntent, the eight-facet EffectGrant gate,
//! ResourceHandle ceilings, delegation attenuation, PDP policy/
//! obligations, provenance/taint/information-flow enforcement, credential
//! broker boundary, the single adapter dispatch gate with
//! committed-before-call ProviderDispatchRecord, immutable
//! EffectReceipt/UNKNOWN reconciliation, compensation and effect budgets.
//!
//! Status: **INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED**
//!
//! Non-claims:
//! * No real external effects: only [`provider::FakeProvider`] with
//!   counters/injection/idempotency; no HTTP/shell/browser/DB/cloud/LLM.
//! * No real credentials: only an opaque fake CredentialBroker token;
//!   raw secrets never appear in workflow values.
//! * The frozen layer is reused, not duplicated: the declared-effect
//!   algebra (`af-effect`), resource rows (`af-resource`), information-flow
//!   judgments (`af-flow`), usage signatures (`af-usage`) and component
//!   contracts (`af-contract`). This crate adds only runtime enforcement.
//! * No new digest domain / HashV1 / ABI number / wire variant: internal
//!   digests reuse the P5 plain-SHA-256 helper.
//! * StartPermit is necessary but not sufficient: the dispatch gate
//!   re-validates grant, handle, lease and fence at every provider call.
//! * PolicyDecision ≠ EffectGrant ≠ EffectReceipt; Policy Unavailable ≠
//!   Denied and always fails closed.
//! * Dispatch-record-before-call is an in-process transaction model, NOT a
//!   durable guarantee (P5 has no real storage backend).
//! * Six/seven authority planes are respected: journal is never a second
//!   security authority; no universal `security_context` blob is added to
//!   semantic state; no new truth plane is introduced.

pub mod authority;
pub mod budget;
pub mod compensation;
pub mod crash;
pub mod credential;
pub mod declared;
pub mod dispatch;
pub mod grant;
pub mod identity;
pub mod infoflow;
pub mod intent;
pub mod invariants;
pub mod lineage;
pub mod policy;
pub mod provider;
pub mod receipt;
pub mod reconcile;
pub mod resource;
pub mod time;

pub use authority::{
    AuthorityCeiling, AuthorityDenial, DelegationChain, DelegationGrant, GrantState,
    LiveSafetyOverlay, Principal, PrincipalKind, RunAuthorityEnvelope, intersect_ceilings,
};
pub use budget::{BudgetDenial, Reservation, ReservationState, SemanticBudget, UsageEvidence};
pub use compensation::{CompensationDenial, CompensationStep, plan as compensation_plan};
pub use crash::{
    CrashMatrixRow, CrashPoint, RecoveryAction, RecoveryCapsule, matrix as crash_matrix,
};
pub use credential::{
    CredentialDenial, CredentialLease, FakeCredentialBroker, LeaseState, OpaqueToken,
};
pub use declared::{DeclarationDenial, DeclaredEnvelope, OccurrenceLedger};
pub use dispatch::{
    DispatchCrash, DispatchInputs, DispatchLog, DispatchOutcome, DispatchRefusal,
    ProviderDispatchRecord, dispatch,
};
pub use grant::{
    AuthorizationInputs, EffectGrant, ExecutionFence, GrantDenial, GrantEvaluation,
    InfoFlowEnforcer, authorize,
};
pub use identity::{
    CredentialLeaseId, EffectIntentId, GrantId, ObligationId, ProvenanceNodeId, ProviderDispatchId,
    ReconciliationId, ReservationId,
};
pub use infoflow::{
    DeclaredFlow, InfoFlowError, InfoFlowGate, TrustedTransforms, validate_instruction_authority,
};
pub use intent::{
    ExactArgument, ExactEffectIntent, LogicalResourceIdentity, Purpose, RecoveryContract, Subject,
};
pub use invariants::{EnforcementSnapshot, EnforcementViolation, check_inclusion};
pub use lineage::{
    LineageClosure, LineageError, LineageKind, ProvenanceNode, ProvenanceStore, ValueEnvelope,
};
pub use policy::{
    FakePolicyEvaluator, Obligation, ObligationEvidence, ObligationKind, ObligationState,
    ObligationStore, PolicyDecision, PolicyEvaluator, PolicyRequest, RecordingPolicyEvaluator,
    SecurityFailure,
};
pub use provider::{FakeProvider, ProviderCallResult, ProviderError, ProviderErrorKind};
pub use receipt::{
    EffectReceipt, ObservedReality, QuarantineReason, QuarantinedReceipt, ReceiptLedger,
};
pub use reconcile::{
    FakeReconciler, ReconcileDenial, ReconciliationResolution, RetryDecision, retry_decision,
};
pub use resource::{
    CapabilityCeiling, FakeResourceAdapter, HandleState, ResourceBinding, ResourceDenial,
    ResourceHandle,
};
pub use time::LogicalInstant;
