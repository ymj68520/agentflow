//! P14 normative decision adjudication preflight.
//!
//! This layer turns the P13 decision dossier (ND-01..ND-12) into
//! machine-reviewable adjudication material: structured candidate profiles,
//! semantic (never text-diff) candidate comparison, review-state migration
//! rules, identity/dedupe counterexamples, an approval dependency graph,
//! candidate-by-candidate compatibility proofs and independently approvable
//! approval packets.
//!
//! # Discipline
//!
//! - Nothing here is RATIFIED. A recommendation, a REVIEWABLE packet or an
//!   executable counterexample never allocates a number, never freezes a
//!   golden and never opens the P3/P10 release gates.
//! - The module reuses the P13 [`crate::runtime_decisions`] dossier and the
//!   P11/P12 inventories as its authority inputs; it does not create a second
//!   specification authority.
//! - Candidate bytes stay EXPERIMENTAL. Where a business schema has no
//!   field numbers, the case is marked `NOT_EXECUTABLE_MISSING_SCHEMA` with
//!   the concrete missing inputs listed, never papered over with synthetic
//!   field numbers.
//!
//! # Status: ADJUDICATION PREFLIGHT / NOT A NORMATIVE REGISTER

use crate::runtime_decisions::{DecisionStatus, NORMATIVE_DECISIONS};
use crate::runtime_drafts::{JOURNAL_FAMILY_PROPOSAL, NAMING_ALIASES, PLAN_FAMILY_PROPOSAL};
use crate::runtime_preflight::EXPERIMENTAL_DRAFT_VERSION;
use crate::runtime_validation::ValidationContext;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------
// Authority levels (task §2.1)
// ---------------------------------------------------------------------------

/// The six evidence/authority levels. Ordering ranks evidential weight only;
/// [`DecisionAuthority::Ratified`] is unreachable without external approval
/// evidence that this repository cannot produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DecisionAuthority {
    /// Behavior observed in the implementation; never normative by itself.
    ImplementationObserved,
    /// An unregistered candidate proposal with experimental bytes.
    ExperimentalCandidate,
    /// An internal recommendation awaiting adjudication.
    RecommendedForApproval,
    /// A constraint derived from a frozen normative source citation.
    SourceDerivedConstraint,
    /// A constraint already frozen (ACE1/HashV1/registry/closed vocabularies).
    FrozenNormativeConstraint,
    /// Formally adjudicated with external approval evidence (unused).
    Ratified,
}

impl DecisionAuthority {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DecisionAuthority::ImplementationObserved => "IMPLEMENTATION_OBSERVED",
            DecisionAuthority::ExperimentalCandidate => "EXPERIMENTAL_CANDIDATE",
            DecisionAuthority::RecommendedForApproval => "RECOMMENDED_FOR_APPROVAL",
            DecisionAuthority::SourceDerivedConstraint => "SOURCE_DERIVED_CONSTRAINT",
            DecisionAuthority::FrozenNormativeConstraint => "FROZEN_NORMATIVE_CONSTRAINT",
            DecisionAuthority::Ratified => "RATIFIED",
        }
    }
}

// ---------------------------------------------------------------------------
// Review state machine (task §3.3)
// ---------------------------------------------------------------------------

/// Internal adjudication review states. The normative chain is
/// `OPEN → REVIEWABLE → RECOMMENDED_FOR_APPROVAL → RATIFIED`; the blocked and
/// approval-required states express the internal review situations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewState {
    /// Open; candidates still being gathered.
    Open,
    /// The seven reviewability conditions (task §4.3) all hold.
    Reviewable,
    /// A specific candidate is recommended for approval (not approved).
    RecommendedForApproval,
    /// Formally ratified with external approval evidence (unreachable here).
    Ratified,
    /// Blocked because a normative source for the decision is missing.
    BlockedMissingSource,
    /// Blocked because candidates or sources conflict.
    BlockedConflict,
    /// Review complete; waiting on an external authorization.
    ApprovalRequired,
}

impl ReviewState {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewState::Open => "OPEN",
            ReviewState::Reviewable => "REVIEWABLE",
            ReviewState::RecommendedForApproval => "RECOMMENDED_FOR_APPROVAL",
            ReviewState::Ratified => "RATIFIED",
            ReviewState::BlockedMissingSource => "BLOCKED_MISSING_SOURCE",
            ReviewState::BlockedConflict => "BLOCKED_CONFLICT",
            ReviewState::ApprovalRequired => "APPROVAL_REQUIRED",
        }
    }

    /// Legal state migrations. RATIFIED has no outgoing edge and can only be
    /// entered from an approval state with external evidence.
    #[must_use]
    pub fn legal_transition(from: ReviewState, to: ReviewState) -> bool {
        use ReviewState::{
            ApprovalRequired, BlockedConflict, BlockedMissingSource, Open, Ratified,
            RecommendedForApproval, Reviewable,
        };
        let allowed: &[ReviewState] = match from {
            Open => &[
                Reviewable,
                BlockedMissingSource,
                BlockedConflict,
                ApprovalRequired,
            ],
            Reviewable => &[
                RecommendedForApproval,
                BlockedMissingSource,
                BlockedConflict,
            ],
            RecommendedForApproval => &[ApprovalRequired, Ratified],
            ApprovalRequired => &[Ratified, Reviewable],
            BlockedMissingSource | BlockedConflict => &[Reviewable, Open],
            Ratified => &[],
        };
        allowed.contains(&to)
    }
}

/// Maps a P13 dossier status onto the P14 review-state vocabulary.
#[must_use]
pub fn map_p13_status(status: DecisionStatus) -> ReviewState {
    match status {
        DecisionStatus::Open => ReviewState::Open,
        DecisionStatus::ReadyForNormativeReview => ReviewState::Reviewable,
        DecisionStatus::BlockedMissingSource => ReviewState::BlockedMissingSource,
        DecisionStatus::ApprovalRequired => ReviewState::ApprovalRequired,
    }
}

// ---------------------------------------------------------------------------
// Error vocabulary (task §13, fifteen required checks)
// ---------------------------------------------------------------------------

/// Adjudication validation errors with stable machine codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdjudicationError {
    /// ADV-001: duplicate candidate id.
    DuplicateCandidateId {
        /// Candidate id.
        candidate_id: String,
    },
    /// ADV-002: candidate lacks a normative source or explicit design-option
    /// declaration.
    MissingNormativeSource {
        /// Candidate id.
        candidate_id: String,
    },
    /// ADV-003: a multi-candidate decision has no executed semantic
    /// comparison.
    UnanalyzedCandidateDifference {
        /// Decision id.
        decision_id: String,
    },
    /// ADV-004: something presents itself as RATIFIED without external
    /// approval evidence.
    IllegalRatifiedState {
        /// Detail.
        detail: String,
    },
    /// ADV-005: review state disagrees with the machine projection or with
    /// the reconciled status audit.
    StatusProjectionMismatch {
        /// Decision id.
        decision_id: String,
        /// Detail.
        detail: String,
    },
    /// ADV-006: the inter-decision dependency graph contains a cycle.
    DecisionDependencyCycle {
        /// Detail.
        detail: String,
    },
    /// ADV-007: a required decision is unresolved yet a candidate claims
    /// formal encodability.
    FormalEncodingClaimedWhileBlocked {
        /// Decision id.
        decision_id: String,
    },
    /// ADV-008: digest-domain/identity-slot type confusion.
    DomainConfusion {
        /// Detail.
        detail: String,
    },
    /// ADV-009: time-field semantics promoted from an implementation guess.
    TimeSemanticsGuessed {
        /// Field name.
        field_name: String,
    },
    /// ADV-010: an event alias enters the wire without compatibility
    /// authorization.
    UnauthorizedWireAlias {
        /// Prose alias.
        alias: String,
    },
    /// ADV-011: a candidate has no classified compatibility proof, or a
    /// present-tense production migration burden is overstated.
    MissingCompatibilityProof {
        /// Candidate id.
        candidate_id: String,
    },
    /// ADV-012: an approval packet is incomplete or references an unknown
    /// decision/candidate.
    IncompleteApprovalPacket {
        /// Packet id.
        packet_id: String,
        /// Detail.
        detail: String,
    },
    /// ADV-013: an unauthorized registry mutation is implied by a candidate
    /// or projection.
    UnauthorizedRegistryMutation {
        /// Detail.
        detail: String,
    },
    /// ADV-014: draft expected bytes present themselves as frozen golden.
    DraftExpectedImpersonatingGolden {
        /// Detail.
        detail: String,
    },
    /// ADV-015: a release/publish gate is reported open while its blockers
    /// are still present.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
}

impl AdjudicationError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            AdjudicationError::DuplicateCandidateId { .. } => "ADV-001",
            AdjudicationError::MissingNormativeSource { .. } => "ADV-002",
            AdjudicationError::UnanalyzedCandidateDifference { .. } => "ADV-003",
            AdjudicationError::IllegalRatifiedState { .. } => "ADV-004",
            AdjudicationError::StatusProjectionMismatch { .. } => "ADV-005",
            AdjudicationError::DecisionDependencyCycle { .. } => "ADV-006",
            AdjudicationError::FormalEncodingClaimedWhileBlocked { .. } => "ADV-007",
            AdjudicationError::DomainConfusion { .. } => "ADV-008",
            AdjudicationError::TimeSemanticsGuessed { .. } => "ADV-009",
            AdjudicationError::UnauthorizedWireAlias { .. } => "ADV-010",
            AdjudicationError::MissingCompatibilityProof { .. } => "ADV-011",
            AdjudicationError::IncompleteApprovalPacket { .. } => "ADV-012",
            AdjudicationError::UnauthorizedRegistryMutation { .. } => "ADV-013",
            AdjudicationError::DraftExpectedImpersonatingGolden { .. } => "ADV-014",
            AdjudicationError::ReleaseGateOpened { .. } => "ADV-015",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            AdjudicationError::DuplicateCandidateId { .. } => "duplicate_candidate_id",
            AdjudicationError::MissingNormativeSource { .. } => "missing_normative_source",
            AdjudicationError::UnanalyzedCandidateDifference { .. } => {
                "unanalyzed_candidate_difference"
            }
            AdjudicationError::IllegalRatifiedState { .. } => "illegal_ratified_state",
            AdjudicationError::StatusProjectionMismatch { .. } => "status_projection_mismatch",
            AdjudicationError::DecisionDependencyCycle { .. } => "decision_dependency_cycle",
            AdjudicationError::FormalEncodingClaimedWhileBlocked { .. } => {
                "formal_encoding_claimed_while_blocked"
            }
            AdjudicationError::DomainConfusion { .. } => "domain_confusion",
            AdjudicationError::TimeSemanticsGuessed { .. } => "time_semantics_guessed",
            AdjudicationError::UnauthorizedWireAlias { .. } => "unauthorized_wire_alias",
            AdjudicationError::MissingCompatibilityProof { .. } => "missing_compatibility_proof",
            AdjudicationError::IncompleteApprovalPacket { .. } => "incomplete_approval_packet",
            AdjudicationError::UnauthorizedRegistryMutation { .. } => {
                "unauthorized_registry_mutation"
            }
            AdjudicationError::DraftExpectedImpersonatingGolden { .. } => {
                "draft_expected_impersonating_golden"
            }
            AdjudicationError::ReleaseGateOpened { .. } => "release_gate_opened",
        }
    }
}

impl std::fmt::Display for AdjudicationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for AdjudicationError {}

// ---------------------------------------------------------------------------
// P13 status audit (task §3.1): the ND-08 discrepancy is recorded, not hidden
// ---------------------------------------------------------------------------

/// One row of the P13 dossier status audit. The P13 report section-N table
/// classified ND-08 as READY_FOR_NORMATIVE_REVIEW while both the embedded
/// dossier and the draft JSON projection say BLOCKED_MISSING_SOURCE; the
/// reconciliation keeps the missing-source state and the report row is
/// corrected in P14 rather than editing the state string to hide the gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusAuditEntry {
    /// Decision id.
    pub decision_id: &'static str,
    /// Status token in the P13 draft JSON / embedded dossier.
    pub draft_json_status: &'static str,
    /// Status token claimed by the P13 phase report (section N).
    pub p13_report_status: &'static str,
    /// Reconciled P14 review state.
    pub reconciled: ReviewState,
    /// Whether the two P13 surfaces disagreed.
    pub discrepancy: bool,
    /// Why the reconciliation is legitimate (or "consistent").
    pub resolution_note: &'static str,
}

/// The twelve status-audit rows. Only ND-08 carries a discrepancy.
pub const STATUS_AUDIT: &[StatusAuditEntry] = &[
    StatusAuditEntry {
        decision_id: "ND-01",
        draft_json_status: "APPROVAL_REQUIRED",
        p13_report_status: "APPROVAL_REQUIRED",
        reconciled: ReviewState::ApprovalRequired,
        discrepancy: false,
        resolution_note: "consistent; awaits AFIDL_NUMBERING authorization",
    },
    StatusAuditEntry {
        decision_id: "ND-02",
        draft_json_status: "APPROVAL_REQUIRED",
        p13_report_status: "APPROVAL_REQUIRED",
        reconciled: ReviewState::ApprovalRequired,
        discrepancy: false,
        resolution_note: "consistent; awaits AFIDL_NUMBERING authorization",
    },
    StatusAuditEntry {
        decision_id: "ND-03",
        draft_json_status: "APPROVAL_REQUIRED",
        p13_report_status: "APPROVAL_REQUIRED",
        reconciled: ReviewState::ApprovalRequired,
        discrepancy: false,
        resolution_note: "consistent; awaits AFIDL_NUMBERING authorization",
    },
    StatusAuditEntry {
        decision_id: "ND-04",
        draft_json_status: "BLOCKED_MISSING_SOURCE",
        p13_report_status: "BLOCKED_MISSING_SOURCE",
        reconciled: ReviewState::BlockedMissingSource,
        discrepancy: false,
        resolution_note: "consistent; failure vocabulary and MigrationApplied fields missing",
    },
    StatusAuditEntry {
        decision_id: "ND-05",
        draft_json_status: "BLOCKED_MISSING_SOURCE",
        p13_report_status: "BLOCKED_MISSING_SOURCE",
        reconciled: ReviewState::BlockedMissingSource,
        discrepancy: false,
        resolution_note: "consistent; envelope shape must close first",
    },
    StatusAuditEntry {
        decision_id: "ND-06",
        draft_json_status: "APPROVAL_REQUIRED",
        p13_report_status: "APPROVAL_REQUIRED",
        reconciled: ReviewState::ApprovalRequired,
        discrepancy: false,
        resolution_note: "consistent; awaits AFIDL_NUMBERING authorization",
    },
    StatusAuditEntry {
        decision_id: "ND-07",
        draft_json_status: "BLOCKED_MISSING_SOURCE",
        p13_report_status: "BLOCKED_MISSING_SOURCE",
        reconciled: ReviewState::BlockedMissingSource,
        discrepancy: false,
        resolution_note: "consistent; no source settles logical-clock vs timestamp semantics",
    },
    StatusAuditEntry {
        decision_id: "ND-08",
        draft_json_status: "BLOCKED_MISSING_SOURCE",
        p13_report_status: "READY_FOR_NORMATIVE_REVIEW",
        reconciled: ReviewState::BlockedMissingSource,
        discrepancy: true,
        resolution_note: "no authoritative source settles the committed_at semantic boundary; \
                          the operational-metadata candidate stays a recommendation, so the \
                          missing-source state from the draft projection is retained and the \
                          P13 report section-N row is corrected (not the state string)",
    },
    StatusAuditEntry {
        decision_id: "ND-09",
        draft_json_status: "APPROVAL_REQUIRED",
        p13_report_status: "APPROVAL_REQUIRED",
        reconciled: ReviewState::ApprovalRequired,
        discrepancy: false,
        resolution_note: "consistent; hard-blocked on ND-04",
    },
    StatusAuditEntry {
        decision_id: "ND-10",
        draft_json_status: "OPEN",
        p13_report_status: "OPEN",
        reconciled: ReviewState::Open,
        discrepancy: false,
        resolution_note: "consistent; domain-confusion analysis recorded, no prefix encoding frozen",
    },
    StatusAuditEntry {
        decision_id: "ND-11",
        draft_json_status: "READY_FOR_NORMATIVE_REVIEW",
        p13_report_status: "READY_FOR_NORMATIVE_REVIEW",
        reconciled: ReviewState::Reviewable,
        discrepancy: false,
        resolution_note: "consistent; u32 fail-closed is the sole candidate with complete evidence",
    },
    StatusAuditEntry {
        decision_id: "ND-12",
        draft_json_status: "APPROVAL_REQUIRED",
        p13_report_status: "APPROVAL_REQUIRED",
        reconciled: ReviewState::ApprovalRequired,
        discrepancy: false,
        resolution_note: "consistent; NORMATIVE_RETRIEVAL is an external prerequisite",
    },
];

// ---------------------------------------------------------------------------
// Structured candidate model (task §4.1/§4.2): semantic profiles, not text
// ---------------------------------------------------------------------------

/// Record-shape axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordShape {
    /// The P3 ad-hoc edition-tag / NUL-separated byte layout.
    EditionTagByteLayout,
    /// One schema-directed ACE1 record.
    SingleAce1Record,
    /// Two ACE1 records split by acceptance boundary.
    SplitAce1Records,
    /// ACE1 record containing an ordered list of edge records.
    Ace1ListOfRecords,
    /// Closed tagged union over the frozen 22 events.
    Ace1TaggedUnion22,
    /// Opaque internal string with no machine derivation rule.
    OpaqueInternalString,
    /// Explicit structured key record.
    StructuredKeyRecord,
    /// Composite field structure, no new digest domain.
    CompositeFieldStructure,
    /// Shape not yet machine-defined.
    Unspecified,
}

impl RecordShape {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RecordShape::EditionTagByteLayout => "EDITION_TAG_BYTE_LAYOUT",
            RecordShape::SingleAce1Record => "SINGLE_ACE1_RECORD",
            RecordShape::SplitAce1Records => "SPLIT_ACE1_RECORDS",
            RecordShape::Ace1ListOfRecords => "ACE1_LIST_OF_RECORDS",
            RecordShape::Ace1TaggedUnion22 => "ACE1_TAGGED_UNION_22",
            RecordShape::OpaqueInternalString => "OPAQUE_INTERNAL_STRING",
            RecordShape::StructuredKeyRecord => "STRUCTURED_KEY_RECORD",
            RecordShape::CompositeFieldStructure => "COMPOSITE_FIELD_STRUCTURE",
            RecordShape::Unspecified => "UNSPECIFIED",
        }
    }
}

/// Variant-shape axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VariantShape {
    /// No variant; a unit/fixed record only.
    NoneUnit,
    /// Closed tagged union.
    TaggedUnionClosed,
    /// One fixed record.
    FixedRecordOnly,
    /// Not machine-defined.
    Unspecified,
}

impl VariantShape {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            VariantShape::NoneUnit => "NONE_UNIT",
            VariantShape::TaggedUnionClosed => "TAGGED_UNION_CLOSED",
            VariantShape::FixedRecordOnly => "FIXED_RECORD_ONLY",
            VariantShape::Unspecified => "UNSPECIFIED",
        }
    }
}

/// Field-type policy axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldTypePolicy {
    /// Reference-enum Rust types observed, no wire types frozen.
    AdHocReferenceTypes,
    /// ACE1 primitives only (experimental subset).
    Ace1PrimitivesOnly,
    /// ACE1 with composite types pending formal schema.
    Ace1PendingComposite,
    /// ACE1 int64 timestamp primitive in microseconds.
    Ace1Int64Micros,
    /// ACE1 uint64 monotonic logical counter.
    Ace1Uint64Counter,
    /// Not machine-defined.
    Unspecified,
}

impl FieldTypePolicy {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FieldTypePolicy::AdHocReferenceTypes => "AD_HOC_REFERENCE_TYPES",
            FieldTypePolicy::Ace1PrimitivesOnly => "ACE1_PRIMITIVES_ONLY",
            FieldTypePolicy::Ace1PendingComposite => "ACE1_PENDING_COMPOSITE",
            FieldTypePolicy::Ace1Int64Micros => "ACE1_INT64_MICROS",
            FieldTypePolicy::Ace1Uint64Counter => "ACE1_UINT64_COUNTER",
            FieldTypePolicy::Unspecified => "UNSPECIFIED",
        }
    }
}

/// Requiredness policy axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RequirednessPolicy {
    /// Implicit in the reference Rust enum.
    ImplicitReferenceEnum,
    /// The audited 15-field envelope order/requiredness.
    Explicit15FieldAudit,
    /// Pending a formal schema.
    Pending,
    /// Not machine-defined.
    Unspecified,
}

impl RequirednessPolicy {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RequirednessPolicy::ImplicitReferenceEnum => "IMPLICIT_REFERENCE_ENUM",
            RequirednessPolicy::Explicit15FieldAudit => "EXPLICIT_15_FIELD_AUDIT",
            RequirednessPolicy::Pending => "PENDING",
            RequirednessPolicy::Unspecified => "UNSPECIFIED",
        }
    }
}

/// Ordering policy axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderingPolicy {
    /// Fixed by the edition-tag byte layout.
    FixedByteLayout,
    /// ACE1 NFC-key unsigned UTF-8 byte ordering.
    NfcKeyByteSort,
    /// Target digest-key sorting (LockGraph).
    TargetDigestKeySort,
    /// Not machine-defined.
    Unspecified,
}

impl OrderingPolicy {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            OrderingPolicy::FixedByteLayout => "FIXED_BYTE_LAYOUT",
            OrderingPolicy::NfcKeyByteSort => "NFC_KEY_BYTE_SORT",
            OrderingPolicy::TargetDigestKeySort => "TARGET_DIGEST_KEY_SORT",
            OrderingPolicy::Unspecified => "UNSPECIFIED",
        }
    }
}

/// Version-encoding axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VersionEncoding {
    /// Edition tag string inside the payload.
    EditionTag,
    /// u32 schema version, unknown values fail closed.
    U32FailClosed,
    /// No version encoding defined.
    NoneDefined,
    /// Internal 1-draft constant; not a wire version.
    DraftOneNotWire,
}

impl VersionEncoding {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            VersionEncoding::EditionTag => "EDITION_TAG",
            VersionEncoding::U32FailClosed => "U32_FAIL_CLOSED",
            VersionEncoding::NoneDefined => "NONE_DEFINED",
            VersionEncoding::DraftOneNotWire => "DRAFT_ONE_NOT_WIRE",
        }
    }
}

/// Replay interpretation axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReplayPolicy {
    /// Internal fixture semantics only.
    InternalOnly,
    /// Normative replay binding still pending.
    PendingNormativeBinding,
    /// Deterministic replay expected once formalized.
    DeterministicReplayExpected,
}

impl ReplayPolicy {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ReplayPolicy::InternalOnly => "INTERNAL_ONLY",
            ReplayPolicy::PendingNormativeBinding => "PENDING_NORMATIVE_BINDING",
            ReplayPolicy::DeterministicReplayExpected => "DETERMINISTIC_REPLAY_EXPECTED",
        }
    }
}

/// Upcaster requirement axis. No present-tense production migration is
/// claimed because no wire consumer or durable history exists yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpcasterPolicy {
    /// Internal-only change; no production upcaster.
    NoneInternalOnly,
    /// A future compatibility edge will be required at formalization.
    FutureCompatibilityEdge,
    /// Not machine-defined.
    Unspecified,
}

impl UpcasterPolicy {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            UpcasterPolicy::NoneInternalOnly => "NONE_INTERNAL_ONLY",
            UpcasterPolicy::FutureCompatibilityEdge => "FUTURE_COMPATIBILITY_EDGE",
            UpcasterPolicy::Unspecified => "UNSPECIFIED",
        }
    }
}

/// Unknown-field policy axis. P5 already fails closed internally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnknownFieldPolicy {
    /// Unknown fields/variants are rejected (frozen ACE1 behavior).
    FailClosed,
    /// Not machine-defined.
    Unspecified,
}

impl UnknownFieldPolicy {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            UnknownFieldPolicy::FailClosed => "FAIL_CLOSED",
            UnknownFieldPolicy::Unspecified => "UNSPECIFIED",
        }
    }
}

/// The eleven-axis structured profile compared by the comparison engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ShapeProfile {
    /// Axis 1: record shape.
    pub record_shape: RecordShape,
    /// Axis 2: variant shape.
    pub variant_shape: VariantShape,
    /// Axis 3: field type policy.
    pub field_type_policy: FieldTypePolicy,
    /// Axis 4: requiredness.
    pub requiredness: RequirednessPolicy,
    /// Axis 5: ordering.
    pub ordering: OrderingPolicy,
    /// Axis 6: version encoding.
    pub version_encoding: VersionEncoding,
    /// Axis 7: identity material token set.
    pub identity_material: &'static [&'static str],
    /// Axis 8: digest material token set.
    pub digest_material: &'static [&'static str],
    /// Axis 9: replay interpretation.
    pub replay: ReplayPolicy,
    /// Axis 10: upcaster requirement.
    pub upcaster: UpcasterPolicy,
    /// Axis 11: unknown-field policy.
    pub unknown_field: UnknownFieldPolicy,
}

/// Whether a candidate can produce executable bytes today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Executability {
    /// Executable on the ACE1-primitive experimental subset.
    ExecutablePrimitiveSubset,
    /// Only structural/profile comparison is possible; exact bytes need the
    /// listed formal inputs (never synthetic field numbers).
    NotExecutableMissingSchema {
        /// The concrete missing formal inputs.
        missing: &'static [&'static str],
    },
    /// A pure invariant/counterexample with no byte encoding.
    StructuralOnly,
}

impl Executability {
    /// Machine token.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Executability::ExecutablePrimitiveSubset => "EXECUTABLE_PRIMITIVE_SUBSET",
            Executability::NotExecutableMissingSchema { .. } => "NOT_EXECUTABLE_MISSING_SCHEMA",
            Executability::StructuralOnly => "STRUCTURAL_ONLY",
        }
    }
}

/// One adjudication candidate (task §4.1, fifteen required record fields).
#[derive(Debug, Clone, Copy)]
pub struct AdjudicationCandidate {
    /// Stable candidate id, e.g. `ND-01/C-A`.
    pub candidate_id: &'static str,
    /// Parent decision id.
    pub decision_id: &'static str,
    /// Short label.
    pub label: &'static str,
    /// Evidence authority of this candidate.
    pub authority: DecisionAuthority,
    /// True when explicitly a design option rather than source-derived.
    pub design_option: bool,
    /// Normative source citations (empty only if `design_option`).
    pub normative_sources: &'static [&'static str],
    /// Proposed machine shape, prose.
    pub proposed_machine_shape: &'static str,
    /// Explicit assumptions.
    pub assumptions: &'static [&'static str],
    /// Structured eleven-axis profile.
    pub profile: ShapeProfile,
    /// Byte-level consequences.
    pub byte_consequences: &'static str,
    /// Identity/digest consequences.
    pub identity_digest_consequences: &'static str,
    /// Replay consequences.
    pub replay_consequences: &'static str,
    /// Compatibility consequences.
    pub compatibility_consequences: &'static str,
    /// Security consequences.
    pub security_consequences: &'static str,
    /// Required dependencies (ND ids or external gate tokens).
    pub required_dependencies: &'static [&'static str],
    /// Counterexample case ids backing the candidate.
    pub counterexamples: &'static [&'static str],
    /// Test evidence names.
    pub test_evidence: &'static [&'static str],
    /// Missing evidence explicitly listed.
    pub missing_evidence: &'static [&'static str],
    /// Approval required to adopt.
    pub approval_required: &'static str,
    /// Executability classification.
    pub executability: Executability,
}

// Shared material token sets (semantic component names, not field numbers).
const PLAN_IDENTITY_MATERIAL: &[&str] = &[
    "compiler-semantics-version",
    "component-pins",
    "lock-graph-digest",
    "semantic-ir-closure",
];
const LOCKGRAPH_IDENTITY_MATERIAL: &[&str] = &[
    "edge-target-set",
    "edge-dependency-lists",
    "target-digest-key-order",
];
const ENVELOPE_15_MATERIAL: &[&str] = &[
    "accepted_epoch",
    "committed_at",
    "event_id",
    "event_key",
    "event_type",
    "journal_seq",
    "logical_time",
    "payload",
    "payload_digest",
    "dedupe_digest",
    "producer_attempt",
    "run_id",
    "schema_version",
    "writer_id",
    "writer_epoch",
];
const CANDIDATE_ALLOWED_MATERIAL: &[&str] = &[
    "event_key",
    "event_type",
    "payload",
    "producer_attempt",
    "run_id",
    "schema_version",
    "writer_epoch",
    "writer_id",
    "dedupe_digest",
    "accepted_epoch",
    "payload_digest",
];

/// The adjudication candidate inventory (22 candidates across ND-01..ND-12).
pub const ADJUDICATION_CANDIDATES: &[AdjudicationCandidate] = &[
    // --- ND-01 PlanCore ---------------------------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-01/C-A",
        decision_id: "ND-01",
        label: "freeze current P3 edition-tag layout",
        authority: DecisionAuthority::ImplementationObserved,
        design_option: false,
        normative_sources: &["v6 §24.2", "P3 plan_core_payload", "P13 ND-01"],
        proposed_machine_shape: "af-compiler/plan-core-payload@1 edition tag, NUL-separated count-prefixed digest pins",
        assumptions: &[
            "the un-reviewed internal layout is acceptable as normative",
            "no wire consumer exists today",
        ],
        profile: ShapeProfile {
            record_shape: RecordShape::EditionTagByteLayout,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::AdHocReferenceTypes,
            requiredness: RequirednessPolicy::ImplicitReferenceEnum,
            ordering: OrderingPolicy::FixedByteLayout,
            version_encoding: VersionEncoding::EditionTag,
            identity_material: PLAN_IDENTITY_MATERIAL,
            digest_material: PLAN_IDENTITY_MATERIAL,
            replay: ReplayPolicy::InternalOnly,
            upcaster: UpcasterPolicy::NoneInternalOnly,
            unknown_field: UnknownFieldPolicy::Unspecified,
        },
        byte_consequences: "current draft bytes would become normative; no re-encoding of existing fixtures",
        identity_digest_consequences: "plan-core digest definition freezes by implementation observation",
        replay_consequences: "replay semantics remain internal-only until a normative binding exists",
        compatibility_consequences: "low immediate migration cost but freezes an ad-hoc layout without AFIDL review",
        security_consequences: "no unknown-field rejection rule exists on the ad-hoc layout; parser robustness unstated",
        required_dependencies: &["AFIDL_NUMBERING"],
        counterexamples: &["CE-01", "CE-09"],
        test_evidence: &[
            "table_order_and_source_order_do_not_change_the_plan_digest",
            "p12_semantic_change_moves_the_plan_digest",
        ],
        missing_evidence: &[
            "formal field numbers",
            "normative unknown-field policy",
            "wire schema version policy",
        ],
        approval_required: "AFIDL_NUMBERING",
        executability: Executability::NotExecutableMissingSchema {
            missing: &[
                "plan record field_no allocation",
                "formal schema version token",
            ],
        },
    },
    AdjudicationCandidate {
        candidate_id: "ND-01/C-B",
        decision_id: "ND-01",
        label: "formal AFIDL record encoded with ACE1 into HashV1",
        authority: DecisionAuthority::RecommendedForApproval,
        design_option: true,
        normative_sources: &["v6 §24.1", "v6 §24.2", "P13 ND-01"],
        proposed_machine_shape: "numbered ACE1 record over the same four semantic components",
        assumptions: &[
            "field numbers are allocated only after AFIDL_NUMBERING authorization",
            "SourceMap/BuildReport/Worker/Region/CredentialLease stay excluded",
        ],
        profile: ShapeProfile {
            record_shape: RecordShape::SingleAce1Record,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: PLAN_IDENTITY_MATERIAL,
            digest_material: PLAN_IDENTITY_MATERIAL,
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "canonical bytes differ from the edition-tag layout; no exact bytes before numbering",
        identity_digest_consequences: "plan-core HashV1 recomputed over ACE1 material; digest values change",
        replay_consequences: "schema-directed deterministic replay binding becomes possible",
        compatibility_consequences: "compatibility edge required at formalization; internal-only today, no deployed burden",
        security_consequences: "deny_unknown_fields and ACE1 fail-closed rules carry over from frozen grammar",
        required_dependencies: &["AFIDL_NUMBERING", "ND-11"],
        counterexamples: &["CE-01", "CE-09", "CE-10"],
        test_evidence: &[
            "p12_semantic_change_moves_the_plan_digest",
            "p12_nonsemantic_change_is_absorbed",
            "python_expected_matches_rust_actual_for_every_positive_case",
        ],
        missing_evidence: &[
            "allocated field_no set",
            "exact bytes on the final schema",
            "independent exact-byte recheck",
        ],
        approval_required: "AFIDL_NUMBERING",
        executability: Executability::NotExecutableMissingSchema {
            missing: &[
                "plan record field_no allocation",
                "LockGraph record reference encoding",
            ],
        },
    },
    // --- ND-02 LockGraph --------------------------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-02/C-A",
        decision_id: "ND-02",
        label: "freeze current DigestRef triple/sorted layout",
        authority: DecisionAuthority::ImplementationObserved,
        design_option: false,
        normative_sources: &["v6 §24.2", "P3 lockgraph.rs", "P13 ND-02"],
        proposed_machine_shape: "af-compiler/lock-graph-payload@1 edition tag, per-edge target triple plus count-prefixed dependency triples",
        assumptions: &["duplicate direct dependencies are preserved (current build behavior)"],
        profile: ShapeProfile {
            record_shape: RecordShape::EditionTagByteLayout,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::AdHocReferenceTypes,
            requiredness: RequirednessPolicy::ImplicitReferenceEnum,
            ordering: OrderingPolicy::TargetDigestKeySort,
            version_encoding: VersionEncoding::EditionTag,
            identity_material: LOCKGRAPH_IDENTITY_MATERIAL,
            digest_material: LOCKGRAPH_IDENTITY_MATERIAL,
            replay: ReplayPolicy::InternalOnly,
            upcaster: UpcasterPolicy::NoneInternalOnly,
            unknown_field: UnknownFieldPolicy::Unspecified,
        },
        byte_consequences: "duplicate edges survive into counts and repeated triples; digest reflects repeats",
        identity_digest_consequences: "lock-graph digest identity includes multiplicity as observed",
        replay_consequences: "internal only; no normative replay binding",
        compatibility_consequences: "freezes preserve-duplicates semantics without an explicit rule",
        security_consequences: "duplicate-edge ingestion is not rejected; ambiguity handled silently by retention",
        required_dependencies: &["AFIDL_NUMBERING"],
        counterexamples: &["CE-02"],
        test_evidence: &["p12_domain_separation_holds_for_identical_bytes"],
        missing_evidence: &[
            "normative duplicate-edge rule",
            "formal edge record numbers",
        ],
        approval_required: "AFIDL_NUMBERING",
        executability: Executability::NotExecutableMissingSchema {
            missing: &["edge record field_no allocation"],
        },
    },
    AdjudicationCandidate {
        candidate_id: "ND-02/C-B",
        decision_id: "ND-02",
        label: "ACE1 list-of-records with explicit duplicate rejection",
        authority: DecisionAuthority::RecommendedForApproval,
        design_option: true,
        normative_sources: &["v6 §24.1", "v6 §24.2", "P13 ND-02"],
        proposed_machine_shape: "ACE1 record containing an ordered list of numbered edge records",
        assumptions: &[
            "duplicate dependencies are rejected at acceptance, not normalized (P13 recommendation)",
            "acyclicity and closure stay fail-closed",
        ],
        profile: ShapeProfile {
            record_shape: RecordShape::Ace1ListOfRecords,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: LOCKGRAPH_IDENTITY_MATERIAL,
            digest_material: LOCKGRAPH_IDENTITY_MATERIAL,
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "new canonical bytes; rejection vs current preservation is observably different (CE-02)",
        identity_digest_consequences: "multiplicity becomes an acceptance error instead of digest input",
        replay_consequences: "deterministic edge identity under replay",
        compatibility_consequences: "edge needed; P3 code must not be changed to match before approval",
        security_consequences: "ambiguous duplicate ingestion becomes an explicit rejection",
        required_dependencies: &["AFIDL_NUMBERING", "ND-01"],
        counterexamples: &["CE-02"],
        test_evidence: &["duplicate_edge_policies_are_observably_distinct"],
        missing_evidence: &[
            "allocated edge field_no set",
            "normative duplicate rejection diagnostic code",
        ],
        approval_required: "AFIDL_NUMBERING",
        executability: Executability::NotExecutableMissingSchema {
            missing: &[
                "edge record field_no allocation",
                "list container encoding number",
            ],
        },
    },
    // --- ND-03 envelope ---------------------------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-03/C-A",
        decision_id: "ND-03",
        label: "single 15-field JournalEventEnvelope record",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §22.5", "v6 §24.5", "P11 §6", "P12 §D"],
        proposed_machine_shape: "one flat numbered ACE1 record; assignment authority expressed per field",
        assumptions: &[
            "candidate material is validated before populating acceptance-assigned fields",
        ],
        profile: ShapeProfile {
            record_shape: RecordShape::SingleAce1Record,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Explicit15FieldAudit,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: ENVELOPE_15_MATERIAL,
            digest_material: &["event_type", "payload", "schema_version"],
            replay: ReplayPolicy::PendingNormativeBinding,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "definitive envelope bytes only after numbering; none today",
        identity_digest_consequences: "single record carries all three identities; boundary enforced procedurally",
        replay_consequences: "full-envelope replay binding possible",
        compatibility_consequences: "first publication; internal struct already mirrors the 15 fields",
        security_consequences: "candidate forgery protection relies on procedural checks rather than the type system",
        required_dependencies: &["AFIDL_NUMBERING", "ND-11"],
        counterexamples: &["CE-03"],
        test_evidence: &[
            "envelope_has_exactly_the_15_audited_fields_in_v6_order",
            "candidate_and_committed_authority_do_not_mix",
        ],
        missing_evidence: &["15 field_no allocations", "formal requiredness tokens"],
        approval_required: "AFIDL_NUMBERING",
        executability: Executability::NotExecutableMissingSchema {
            missing: &[
                "envelope field_no allocation",
                "payload variant case_no allocation",
            ],
        },
    },
    AdjudicationCandidate {
        candidate_id: "ND-03/C-B",
        decision_id: "ND-03",
        label: "split ExternalSemanticCandidate / CommittedJournalEventEnvelope",
        authority: DecisionAuthority::RecommendedForApproval,
        design_option: true,
        normative_sources: &["v6 §22.5", "v6 §24.5", "P11 §6", "P12 AM-1..AM-8"],
        proposed_machine_shape: "two numbered ACE1 records; the candidate type cannot name the four assigned fields",
        assumptions: &["committed envelope retains all 15 audited fields without loss"],
        profile: ShapeProfile {
            record_shape: RecordShape::SplitAce1Records,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Explicit15FieldAudit,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: ENVELOPE_15_MATERIAL,
            digest_material: &["event_type", "payload", "schema_version"],
            replay: ReplayPolicy::PendingNormativeBinding,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "two canonical shapes; still no exact bytes before numbering",
        identity_digest_consequences: "type system blocks candidate forgery of event_id/journal_seq/logical_time/committed_at",
        replay_consequences: "candidate replay and committed replay use distinct shapes",
        compatibility_consequences: "stronger boundary; internal candidate struct does not auto-become AFIDL",
        security_consequences: "writer authority and canonical acceptance are unrepresentable on the candidate type",
        required_dependencies: &["AFIDL_NUMBERING", "ND-11"],
        counterexamples: &["CE-03", "CE-04"],
        test_evidence: &[
            "candidate_and_committed_authority_do_not_mix",
            "AM-1..AM-8 authority matrix",
        ],
        missing_evidence: &[
            "two-record field_no allocation",
            "candidate-to-envelope acceptance mapping",
        ],
        approval_required: "AFIDL_NUMBERING",
        executability: Executability::NotExecutableMissingSchema {
            missing: &["candidate record field_no", "envelope record field_no"],
        },
    },
    // --- ND-04 22 payloads (single, blocked) ------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-04/C-A",
        decision_id: "ND-04",
        label: "22 ACE1 variants with per-event records",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §22.5", "v6 §24.21", "P11 §7", "P12 §E"],
        proposed_machine_shape: "closed tagged union, one numbered record per frozen event name",
        assumptions: &[
            "failure vocabulary and MigrationApplied fields get normative sources first",
        ],
        profile: ShapeProfile {
            record_shape: RecordShape::Ace1TaggedUnion22,
            variant_shape: VariantShape::TaggedUnionClosed,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: &["event_type", "payload fields"],
            digest_material: &["event_type", "payload", "schema_version"],
            replay: ReplayPolicy::PendingNormativeBinding,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "consumes 22 case_no and 39+ field_no; no exact bytes while sources are missing",
        identity_digest_consequences: "payload digest material becomes schema-directed",
        replay_consequences: "UNKNOWN recovery implications unsettled for the six safety-critical events",
        compatibility_consequences: "largest numbering batch; failure-vocabulary gap blocks freeze",
        security_consequences: "TaskAttemptLost/EffectReconciliationResolved authority fields lack normative sources",
        required_dependencies: &[
            "AFIDL_NUMBERING",
            "GOLDEN_FREEZE",
            "failure-vocabulary-source",
        ],
        counterexamples: &["CE-07", "CE-08"],
        test_evidence: &["payload_drafts_match_the_frozen_22_family_exactly"],
        missing_evidence: &[
            "TaskAttemptOutcome.failure normative vocabulary",
            "MigrationApplied epoch/rationale fields",
            "UNKNOWN recovery rules",
            "39+ wire field types",
        ],
        approval_required: "AFIDL_NUMBERING + GOLDEN_FREEZE",
        executability: Executability::NotExecutableMissingSchema {
            missing: &["22 case_no", "payload field_no", "failure vocabulary"],
        },
    },
    // --- ND-05 EventId ----------------------------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-05/C-A",
        decision_id: "ND-05",
        label: "content-addressed HashV1 event id",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §24.5", "P5 §C", "P12 §D"],
        proposed_machine_shape: "32-byte digest identity derived from canonical accepted material",
        assumptions: &["envelope shape and payload digest are normative first"],
        profile: ShapeProfile {
            record_shape: RecordShape::Unspecified,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Unspecified,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::Unspecified,
            version_encoding: VersionEncoding::NoneDefined,
            identity_material: &["canonical-envelope-material", "payload-digest"],
            digest_material: &["canonical-envelope-material"],
            replay: ReplayPolicy::PendingNormativeBinding,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::Unspecified,
        },
        byte_consequences: "id bytes commit to canonical content; derivation undefined today",
        identity_digest_consequences: "event id becomes a digest; collision/derivation scope must be specified",
        replay_consequences: "replay must not re-derive a different id; rule currently absent",
        compatibility_consequences: "internal opaque String would migrate; no deployed history",
        security_consequences: "writer takeover and duplicate acceptance behavior unspecified for derived ids",
        required_dependencies: &["ND-03", "ND-09"],
        counterexamples: &["CE-04"],
        test_evidence: &["event_id_event_key_journal_seq_are_distinct_roles"],
        missing_evidence: &[
            "derivation preimage",
            "run/epoch inclusion rule",
            "takeover rule",
        ],
        approval_required: "NORMATIVE_REVIEW",
        executability: Executability::StructuralOnly,
    },
    AdjudicationCandidate {
        candidate_id: "ND-05/C-B",
        decision_id: "ND-05",
        label: "acceptance-assigned opaque id",
        authority: DecisionAuthority::ImplementationObserved,
        design_option: true,
        normative_sources: &["v6 §24.5", "P5 §C"],
        proposed_machine_shape: "opaque identifier minted at canonical acceptance; no content derivation",
        assumptions: &["id namespace (run/epoch scope) is specified separately"],
        profile: ShapeProfile {
            record_shape: RecordShape::OpaqueInternalString,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::AdHocReferenceTypes,
            requiredness: RequirednessPolicy::ImplicitReferenceEnum,
            ordering: OrderingPolicy::Unspecified,
            version_encoding: VersionEncoding::NoneDefined,
            identity_material: &["acceptance-moment"],
            digest_material: &[],
            replay: ReplayPolicy::PendingNormativeBinding,
            upcaster: UpcasterPolicy::NoneInternalOnly,
            unknown_field: UnknownFieldPolicy::Unspecified,
        },
        byte_consequences: "id wire type still undefined (string vs u128)",
        identity_digest_consequences: "id carries no content commitment; EventKey handles idempotency",
        replay_consequences: "stable EventId replay return on same-key retries needs an explicit rule",
        compatibility_consequences: "matches current internal String; no migration when formalized carefully",
        security_consequences: "minting authority must be unique to the canonical writer",
        required_dependencies: &["ND-03"],
        counterexamples: &["CE-04"],
        test_evidence: &["event_id_event_key_journal_seq_are_distinct_roles"],
        missing_evidence: &[
            "id namespace rule",
            "wire type",
            "duplicate acceptance rule",
        ],
        approval_required: "NORMATIVE_REVIEW",
        executability: Executability::StructuralOnly,
    },
    // --- ND-06 EventKey ---------------------------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-06/C-A",
        decision_id: "ND-06",
        label: "normative DedupeInput-derived material",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §22.5", "v6 §24.5", "P5 §C", "P13 §5.3"],
        proposed_machine_shape: "formalized version of the P5 internal dedupe input byte layout",
        assumptions: &[
            "same-key/same-material duplicate and same-key/different-material conflict stay normative",
        ],
        profile: ShapeProfile {
            record_shape: RecordShape::StructuredKeyRecord,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: &[
                "run-epoch",
                "logical-occurrence",
                "producer",
                "semantic-uniqueness-slot",
            ],
            digest_material: &["canonical-dedupe-material"],
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "replaces internal DedupeInput; exact bytes await numbering",
        identity_digest_consequences: "dedupe digest material boundary becomes explicit",
        replay_consequences: "duplicate/conflict verdicts are replay-deterministic",
        compatibility_consequences: "P5 internal encoding migrates at formalization; edge required, no deployed burden",
        security_consequences: "cross-region dedupe and retry delivery share one key semantics",
        required_dependencies: &["ND-03", "AFIDL_NUMBERING"],
        counterexamples: &["CE-05", "CE-06"],
        test_evidence: &["dedupe_verdict_duplicate_conflict_independent"],
        missing_evidence: &["key record field_no", "cross-region namespace rule"],
        approval_required: "AFIDL_NUMBERING",
        executability: Executability::ExecutablePrimitiveSubset,
    },
    AdjudicationCandidate {
        candidate_id: "ND-06/C-B",
        decision_id: "ND-06",
        label: "structured key record plus separate digest domain",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §24.1", "P13 ND-06"],
        proposed_machine_shape: "structured key record; dedupe digest under a new dedicated domain",
        assumptions: &["a 15th digest domain is itself authorized as a normative event"],
        profile: ShapeProfile {
            record_shape: RecordShape::StructuredKeyRecord,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: &["run-epoch", "logical-occurrence", "producer"],
            digest_material: &["canonical-dedupe-material", "dedicated-dedupe-domain"],
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "domain table change drives new corpus and conformance rows",
        identity_digest_consequences: "strongest domain separation; heaviest registration cost",
        replay_consequences: "deterministic once the domain is frozen",
        compatibility_consequences: "15th domain conflicts with the frozen 14-domain table absent separate authorization",
        security_consequences: "eliminates reuse/prefix confusion class by construction",
        required_dependencies: &["ND-03", "domain-registry-authorization"],
        counterexamples: &["CE-06"],
        test_evidence: &["domain_separation_changes_digest"],
        missing_evidence: &[
            "domain registration authorization",
            "corpus extension evidence",
        ],
        approval_required: "NORMATIVE_REVIEW + AFIDL_NUMBERING",
        executability: Executability::StructuralOnly,
    },
    // --- ND-07 logical_time -----------------------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-07/C-A",
        decision_id: "ND-07",
        label: "nominal timestamp in int64 microseconds",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §22.5", "v6 §24.1", "P12 §D"],
        proposed_machine_shape: "ACE1 timestamp primitive (micros); semantics of the clock source unspecified",
        assumptions: &[
            "v6 §24.1 encoding rule does not by itself prove wall-clock business semantics",
        ],
        profile: ShapeProfile {
            record_shape: RecordShape::SingleAce1Record,
            variant_shape: VariantShape::NoneUnit,
            field_type_policy: FieldTypePolicy::Ace1Int64Micros,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::NoneDefined,
            identity_material: &["logical_time"],
            digest_material: &[],
            replay: ReplayPolicy::PendingNormativeBinding,
            upcaster: UpcasterPolicy::NoneInternalOnly,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "canonical integer text once chosen; no bytes while semantics are open",
        identity_digest_consequences: "digest participation stays UNDECIDED",
        replay_consequences: "wall-clock replay determinism is not guaranteed",
        compatibility_consequences: "encoding-only change if semantics later choose counter instead",
        security_consequences: "clock skew/authority cannot be inferred from the encoding rule",
        required_dependencies: &["NORMATIVE_REVIEW"],
        counterexamples: &[],
        test_evidence: &["logical_time_and_committed_at_stay_unspecified_evidence"],
        missing_evidence: &[
            "clock source rule",
            "assignment moment",
            "digest participation decision",
        ],
        approval_required: "NORMATIVE_REVIEW",
        executability: Executability::StructuralOnly,
    },
    AdjudicationCandidate {
        candidate_id: "ND-07/C-B",
        decision_id: "ND-07",
        label: "monotonic logical counter",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §22.5", "P12 §D"],
        proposed_machine_shape: "uint64 logical counter assigned by the canonical writer",
        assumptions: &["counter scope (run/epoch) and takeover behavior are specified"],
        profile: ShapeProfile {
            record_shape: RecordShape::SingleAce1Record,
            variant_shape: VariantShape::NoneUnit,
            field_type_policy: FieldTypePolicy::Ace1Uint64Counter,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::NoneDefined,
            identity_material: &["logical_time"],
            digest_material: &[],
            replay: ReplayPolicy::PendingNormativeBinding,
            upcaster: UpcasterPolicy::NoneInternalOnly,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "uint64 canonical text; no bytes while semantics are open",
        identity_digest_consequences: "digest participation stays UNDECIDED",
        replay_consequences: "deterministic ordering under replay if the counter is semantic",
        compatibility_consequences: "different nominal type from C-A",
        security_consequences: "writer takeover counter continuity has no normative rule yet",
        required_dependencies: &["NORMATIVE_REVIEW"],
        counterexamples: &[],
        test_evidence: &["logical_time_and_committed_at_stay_unspecified_evidence"],
        missing_evidence: &[
            "counter scope",
            "takeover continuity",
            "digest participation decision",
        ],
        approval_required: "NORMATIVE_REVIEW",
        executability: Executability::StructuralOnly,
    },
    // --- ND-08 committed_at -----------------------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-08/C-A",
        decision_id: "ND-08",
        label: "operational metadata excluded from semantic digests",
        authority: DecisionAuthority::RecommendedForApproval,
        design_option: true,
        normative_sources: &["v6 §22.5", "P12 §D"],
        proposed_machine_shape: "encoded field with an explicit digest-exclusion rule",
        assumptions: &["ND-07 settles the time-family semantics first"],
        profile: ShapeProfile {
            record_shape: RecordShape::SingleAce1Record,
            variant_shape: VariantShape::NoneUnit,
            field_type_policy: FieldTypePolicy::Ace1PrimitivesOnly,
            requiredness: RequirednessPolicy::Explicit15FieldAudit,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::NoneDefined,
            identity_material: &["committed_at"],
            digest_material: &[],
            replay: ReplayPolicy::InternalOnly,
            upcaster: UpcasterPolicy::NoneInternalOnly,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "field retained (v6 requires it); exclusion is a material-boundary rule",
        identity_digest_consequences: "explicitly absent from payload digest material",
        replay_consequences: "observability-only; replay does not depend on the wall clock",
        compatibility_consequences: "clean semantic/operational split; no consumer exists today",
        security_consequences: "tampering with operational timestamps cannot alter semantic identity",
        required_dependencies: &["ND-07"],
        counterexamples: &["CE-09"],
        test_evidence: &["logical_time_and_committed_at_stay_unspecified_evidence"],
        missing_evidence: &["authoritative semantic-boundary source", "ND-07 linkage"],
        approval_required: "NORMATIVE_REVIEW",
        executability: Executability::StructuralOnly,
    },
    AdjudicationCandidate {
        candidate_id: "ND-08/C-B",
        decision_id: "ND-08",
        label: "semantic commit-order field participating in replay identity",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §22.5"],
        proposed_machine_shape: "semantic field included in digest material and replay ordering",
        assumptions: &["commit order is genuinely semantic and not operational wall clock"],
        profile: ShapeProfile {
            record_shape: RecordShape::SingleAce1Record,
            variant_shape: VariantShape::NoneUnit,
            field_type_policy: FieldTypePolicy::Ace1PrimitivesOnly,
            requiredness: RequirednessPolicy::Explicit15FieldAudit,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::NoneDefined,
            identity_material: &["committed_at"],
            digest_material: &["committed_at"],
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "digest inclusion changes identity bytes",
        identity_digest_consequences: "couples identity to commit-time material",
        replay_consequences: "replay ordering becomes time-coupled",
        compatibility_consequences: "heavier semantic claim with no supporting source",
        security_consequences: "clock manipulation becomes a semantic identity attack surface",
        required_dependencies: &["ND-07"],
        counterexamples: &["CE-09"],
        test_evidence: &["logical_time_and_committed_at_stay_unspecified_evidence"],
        missing_evidence: &["source proving semantic (not operational) nature"],
        approval_required: "NORMATIVE_REVIEW",
        executability: Executability::StructuralOnly,
    },
    // --- ND-09 payload digest (single) ------------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-09/C-A",
        decision_id: "ND-09",
        label: "HashV1 over ACE1 canonical payload bytes",
        authority: DecisionAuthority::SourceDerivedConstraint,
        design_option: false,
        normative_sources: &["v6 §24.1", "P5 §C", "P11 §8"],
        proposed_machine_shape: "journal-event-payload domain HashV1 over the formal ACE1 payload",
        assumptions: &[
            "ND-04 payload schema, version, variant, requiredness and ordering are settled",
        ],
        profile: ShapeProfile {
            record_shape: RecordShape::SingleAce1Record,
            variant_shape: VariantShape::TaggedUnionClosed,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: &["event_type", "payload", "schema_version"],
            digest_material: &["ACE1(payload)"],
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "digest values differ from the internal bare SHA-256 layout",
        identity_digest_consequences: "domain-separated formal digest; internal layout never silently replaced",
        replay_consequences: "historical journals bind to the versioned migration, not silent rehashing",
        compatibility_consequences: "versioned migration + Upcaster at implementation; listed in DIGEST_MIGRATION_INVENTORY",
        security_consequences: "unknown payload version or variant fails closed before hashing",
        required_dependencies: &["ND-04", "AFIDL_NUMBERING"],
        counterexamples: &["CE-07", "CE-08"],
        test_evidence: &[
            "unregistered_digest_domain_in_a_plan_draft_is_rejected",
            "internal_digest_skipping_migration_is_rejected",
        ],
        missing_evidence: &[
            "formal payload schema (ND-04)",
            "migration upcaster (TODO-ARTIFACT-006)",
        ],
        approval_required: "AFIDL_NUMBERING + compatibility edge",
        executability: Executability::NotExecutableMissingSchema {
            missing: &[
                "payload schema",
                "variant case_no",
                "field_no",
                "domain-binding ruling",
            ],
        },
    },
    // --- ND-10 dedupe digest (three candidates) ---------------------------
    AdjudicationCandidate {
        candidate_id: "ND-10/C-A",
        decision_id: "ND-10",
        label: "reuse journal-event-payload domain with a frozen material prefix",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §22.5", "v6 §24.1", "P5 §C"],
        proposed_machine_shape: "same domain, distinct ACE1-encoded material type prefix",
        assumptions: &[
            "the prefix encoding is itself normative and unambiguous",
            "domain reuse is authorized; the frozen domain count is not an authorization",
        ],
        profile: ShapeProfile {
            record_shape: RecordShape::CompositeFieldStructure,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: &["material-type-prefix", "canonical-dedupe-material"],
            digest_material: &["prefixed-dedupe-material"],
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "no 15th domain; prefix bytes must be frozen (string concatenation is rejected)",
        identity_digest_consequences: "type confusion risk with payload digests unless the prefix rule is unambiguous",
        replay_consequences: "deterministic once the prefix grammar is frozen",
        compatibility_consequences: "avoids domain growth; extends the registered purpose of an existing domain",
        security_consequences: "naive prefixes admit concat collisions (CE-06); length-prefixed ACE1 tagging required",
        required_dependencies: &["ND-06", "AFIDL_NUMBERING"],
        counterexamples: &["CE-05", "CE-06"],
        test_evidence: &[
            "naive_concat_prefix_admits_collision",
            "tagged_material_is_collision_free",
        ],
        missing_evidence: &[
            "normative prefix/tag encoding",
            "domain-purpose extension ruling",
        ],
        approval_required: "NORMATIVE_REVIEW + AFIDL_NUMBERING",
        executability: Executability::ExecutablePrimitiveSubset,
    },
    AdjudicationCandidate {
        candidate_id: "ND-10/C-B",
        decision_id: "ND-10",
        label: "new dedicated dedupe digest domain",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §24.1", "P5 §C"],
        proposed_machine_shape: "15th HashV1 domain dedicated to dedupe material",
        assumptions: &["domain registry change receives separate heavyweight authorization"],
        profile: ShapeProfile {
            record_shape: RecordShape::CompositeFieldStructure,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: &["canonical-dedupe-material"],
            digest_material: &["dedicated-domain-material"],
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "new domain changes the HashV1 preimage and the frozen 14-domain table",
        identity_digest_consequences: "domain separation removes the type-confusion class entirely",
        replay_consequences: "deterministic after freeze",
        compatibility_consequences: "registry, conformance corpus and digest tests all need authorized extension",
        security_consequences: "strongest confusion resistance; cost is a normative registry mutation",
        required_dependencies: &["ND-06", "domain-registry-authorization"],
        counterexamples: &["CE-06"],
        test_evidence: &["domain_separation_changes_digest"],
        missing_evidence: &["domain registration authorization", "corpus extension"],
        approval_required: "NORMATIVE_REVIEW + registry authorization",
        executability: Executability::StructuralOnly,
    },
    AdjudicationCandidate {
        candidate_id: "ND-10/C-C",
        decision_id: "ND-10",
        label: "composite key field structure without a new hash domain",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §22.5", "v6 §24.5", "P13 ND-10"],
        proposed_machine_shape: "structured dedupe record whose tag is a typed field, hashed under existing domains only",
        assumptions: &["the typed tag field is part of the numbered key record (ND-06)"],
        profile: ShapeProfile {
            record_shape: RecordShape::StructuredKeyRecord,
            variant_shape: VariantShape::FixedRecordOnly,
            field_type_policy: FieldTypePolicy::Ace1PendingComposite,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: &["typed-tag-field", "canonical-dedupe-material"],
            digest_material: &["ACE1(dedupe-record)"],
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "no domain growth; ambiguity resolved inside the schema, not by string prefixes",
        identity_digest_consequences: "confusion resistance comes from the typed record; domain stays single-purpose",
        replay_consequences: "deterministic after the key record is numbered",
        compatibility_consequences: "couples ND-10 to the ND-06 key record batch",
        security_consequences: "unknown tag values fail closed via the union type",
        required_dependencies: &["ND-06", "AFIDL_NUMBERING"],
        counterexamples: &["CE-05", "CE-06"],
        test_evidence: &["dedupe_verdict_duplicate_conflict_independent"],
        missing_evidence: &["key record numbering", "tag union definition"],
        approval_required: "NORMATIVE_REVIEW + AFIDL_NUMBERING",
        executability: Executability::ExecutablePrimitiveSubset,
    },
    // --- ND-11 schema version (single, reviewable) ------------------------
    AdjudicationCandidate {
        candidate_id: "ND-11/C-A",
        decision_id: "ND-11",
        label: "u32 schema version with fail-closed unknown values",
        authority: DecisionAuthority::SourceDerivedConstraint,
        design_option: false,
        normative_sources: &[
            "v6 §22.5",
            "P5 journal.rs",
            "P11 §6",
            "ACE1 uint32 primitive",
        ],
        proposed_machine_shape: "uint32 canonical text; unknown versions rejected at decode",
        assumptions: &["the internal 1-draft token never silently becomes wire version 1"],
        profile: ShapeProfile {
            record_shape: RecordShape::SingleAce1Record,
            variant_shape: VariantShape::NoneUnit,
            field_type_policy: FieldTypePolicy::Ace1PrimitivesOnly,
            requiredness: RequirednessPolicy::Pending,
            ordering: OrderingPolicy::NfcKeyByteSort,
            version_encoding: VersionEncoding::U32FailClosed,
            identity_material: &["schema_version"],
            digest_material: &["schema_version"],
            replay: ReplayPolicy::DeterministicReplayExpected,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "uint32 canonical text already covered by the experimental encoder",
        identity_digest_consequences: "version participates in payload material",
        replay_consequences: "historical journals bind to their decoded version; upcaster must be deterministic",
        compatibility_consequences: "version scope (envelope/payload-type/family) still needs an explicit decision",
        security_consequences: "unknown-version rejection is the fail-closed boundary (EPV-005 evidence exists)",
        required_dependencies: &["ND-03"],
        counterexamples: &["CE-07"],
        test_evidence: &[
            "unknown_draft_schema_version_is_rejected",
            "EXP-NEG-VERSION",
        ],
        missing_evidence: &["version scope ruling", "upcaster determinism spec"],
        approval_required: "AFIDL_NUMBERING",
        executability: Executability::ExecutablePrimitiveSubset,
    },
    // --- ND-12 NAMING-1 ---------------------------------------------------
    AdjudicationCandidate {
        candidate_id: "ND-12/C-A",
        decision_id: "ND-12",
        label: "mapping-only; no wire alias (current frozen behavior)",
        authority: DecisionAuthority::FrozenNormativeConstraint,
        design_option: false,
        normative_sources: &["v6 §24.5", "P2 §C", "P10 KNOWN_CONFLICTS", "P11 §7.2"],
        proposed_machine_shape: "seven prose mappings stay documentation; 22 frozen machine names are the wire set",
        assumptions: &["NAMING-1 stays open until normative retrieval"],
        profile: ShapeProfile {
            record_shape: RecordShape::Unspecified,
            variant_shape: VariantShape::NoneUnit,
            field_type_policy: FieldTypePolicy::Unspecified,
            requiredness: RequirednessPolicy::Unspecified,
            ordering: OrderingPolicy::Unspecified,
            version_encoding: VersionEncoding::NoneDefined,
            identity_material: &[],
            digest_material: &[],
            replay: ReplayPolicy::InternalOnly,
            upcaster: UpcasterPolicy::NoneInternalOnly,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "no alias bytes exist",
        identity_digest_consequences: "event identity uses frozen machine names only",
        replay_consequences: "replay recognizes the 22-name closed set",
        compatibility_consequences: "safest; no 23rd event and no alias variant",
        security_consequences: "prose names cannot reach the wire and bypass acceptance rules",
        required_dependencies: &["NORMATIVE_RETRIEVAL"],
        counterexamples: &["CE-03"],
        test_evidence: &[
            "alias_marked_as_wire_authorized_is_rejected",
            "naming1_remains_open_and_explicit",
        ],
        missing_evidence: &["normative retrieval artifact"],
        approval_required: "NORMATIVE_RETRIEVAL then COMPATIBILITY approval",
        executability: Executability::StructuralOnly,
    },
    AdjudicationCandidate {
        candidate_id: "ND-12/C-B",
        decision_id: "ND-12",
        label: "formal compatibility aliases via a future CompatibilityManifest",
        authority: DecisionAuthority::ExperimentalCandidate,
        design_option: true,
        normative_sources: &["v6 §24.5", "TODO-ARTIFACT-006"],
        proposed_machine_shape: "machine-readable alias table gated by a compatibility manifest version",
        assumptions: &["the manifest artifact exists and alias acceptance is versioned"],
        profile: ShapeProfile {
            record_shape: RecordShape::Unspecified,
            variant_shape: VariantShape::NoneUnit,
            field_type_policy: FieldTypePolicy::Unspecified,
            requiredness: RequirednessPolicy::Unspecified,
            ordering: OrderingPolicy::Unspecified,
            version_encoding: VersionEncoding::NoneDefined,
            identity_material: &[],
            digest_material: &[],
            replay: ReplayPolicy::PendingNormativeBinding,
            upcaster: UpcasterPolicy::FutureCompatibilityEdge,
            unknown_field: UnknownFieldPolicy::FailClosed,
        },
        byte_consequences: "alias table becomes machine-readable; not constructible today",
        identity_digest_consequences: "alias acceptance must preserve the frozen identity mapping",
        replay_consequences: "historical journals may carry aliases only through the versioned manifest",
        compatibility_consequences: "requires TODO-ARTIFACT-006; cannot be approved in this phase",
        security_consequences: "an unauthorized alias path would let prose names bypass event acceptance",
        required_dependencies: &["NORMATIVE_RETRIEVAL", "TODO-ARTIFACT-006"],
        counterexamples: &["CE-03"],
        test_evidence: &["alias_marked_as_wire_authorized_is_rejected"],
        missing_evidence: &[
            "compatibility manifest artifact",
            "alias acceptance semantics",
        ],
        approval_required: "NORMATIVE_RETRIEVAL then COMPATIBILITY approval",
        executability: Executability::StructuralOnly,
    },
];

// ---------------------------------------------------------------------------
// Semantic comparison engine (task §4.2)
// ---------------------------------------------------------------------------

/// The eleven comparison axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ComparisonAxis {
    /// Record shape.
    RecordShape,
    /// Variant shape.
    VariantShape,
    /// Field type policy.
    FieldType,
    /// Requiredness.
    Requiredness,
    /// Ordering.
    Ordering,
    /// Version encoding.
    VersionEncoding,
    /// Identity material.
    IdentityMaterial,
    /// Digest material.
    DigestMaterial,
    /// Replay interpretation.
    ReplayInterpretation,
    /// Upcaster requirement.
    UpcasterRequirement,
    /// Unknown-field policy.
    UnknownFieldPolicy,
}

impl ComparisonAxis {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ComparisonAxis::RecordShape => "RECORD_SHAPE",
            ComparisonAxis::VariantShape => "VARIANT_SHAPE",
            ComparisonAxis::FieldType => "FIELD_TYPE",
            ComparisonAxis::Requiredness => "REQUIREDNESS",
            ComparisonAxis::Ordering => "ORDERING",
            ComparisonAxis::VersionEncoding => "VERSION_ENCODING",
            ComparisonAxis::IdentityMaterial => "IDENTITY_MATERIAL",
            ComparisonAxis::DigestMaterial => "DIGEST_MATERIAL",
            ComparisonAxis::ReplayInterpretation => "REPLAY_INTERPRETATION",
            ComparisonAxis::UpcasterRequirement => "UPCASTER_REQUIREMENT",
            ComparisonAxis::UnknownFieldPolicy => "UNKNOWN_FIELD_POLICY",
        }
    }
}

/// Materiality of a candidate difference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DifferenceMateriality {
    /// Changes normative bytes once formalized.
    NormativeByteChange,
    /// Changes semantic interpretation even if bytes could coincide.
    SemanticChange,
    /// Difference recorded but with no normative effect today.
    NoNormativeChangeYet,
}

impl DifferenceMateriality {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DifferenceMateriality::NormativeByteChange => "NORMATIVE_BYTE_CHANGE",
            DifferenceMateriality::SemanticChange => "SEMANTIC_CHANGE",
            DifferenceMateriality::NoNormativeChangeYet => "NO_NORMATIVE_CHANGE_YET",
        }
    }
}

/// One axis-level semantic difference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateDifference {
    /// Axis.
    pub axis: ComparisonAxis,
    /// Candidate A value token.
    pub candidate_a: String,
    /// Candidate B value token.
    pub candidate_b: String,
    /// Materiality.
    pub materiality: DifferenceMateriality,
}

/// A full comparison of two candidates of one decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateComparison {
    /// Parent decision.
    pub decision_id: String,
    /// First candidate id.
    pub candidate_a: String,
    /// Second candidate id.
    pub candidate_b: String,
    /// Semantic axis differences (never JSON text diffs).
    pub differences: Vec<CandidateDifference>,
    /// Risks identified from the difference set.
    pub risks: Vec<String>,
    /// Questions that block normative selection.
    pub blocking_questions: Vec<String>,
}

fn token_set<'a>(slice: &'a [&'a str]) -> BTreeSet<&'a str> {
    slice.iter().copied().collect()
}

/// Compares two candidates structurally over the eleven axes. Text
/// descriptions are never compared: only profile enums and material token
/// sets feed the result.
#[must_use]
pub fn compare_candidates(
    a: &AdjudicationCandidate,
    b: &AdjudicationCandidate,
) -> CandidateComparison {
    let mut differences = Vec::new();
    let pa = &a.profile;
    let pb = &b.profile;

    let mut push_enum =
        |axis: ComparisonAxis, token_a: &str, token_b: &str, materiality: DifferenceMateriality| {
            if token_a != token_b {
                differences.push(CandidateDifference {
                    axis,
                    candidate_a: token_a.to_string(),
                    candidate_b: token_b.to_string(),
                    materiality,
                });
            }
        };

    push_enum(
        ComparisonAxis::RecordShape,
        pa.record_shape.as_str(),
        pb.record_shape.as_str(),
        DifferenceMateriality::NormativeByteChange,
    );
    push_enum(
        ComparisonAxis::VariantShape,
        pa.variant_shape.as_str(),
        pb.variant_shape.as_str(),
        DifferenceMateriality::NormativeByteChange,
    );
    push_enum(
        ComparisonAxis::FieldType,
        pa.field_type_policy.as_str(),
        pb.field_type_policy.as_str(),
        DifferenceMateriality::NormativeByteChange,
    );
    push_enum(
        ComparisonAxis::Requiredness,
        pa.requiredness.as_str(),
        pb.requiredness.as_str(),
        DifferenceMateriality::SemanticChange,
    );
    push_enum(
        ComparisonAxis::Ordering,
        pa.ordering.as_str(),
        pb.ordering.as_str(),
        DifferenceMateriality::NormativeByteChange,
    );
    push_enum(
        ComparisonAxis::VersionEncoding,
        pa.version_encoding.as_str(),
        pb.version_encoding.as_str(),
        DifferenceMateriality::NormativeByteChange,
    );
    push_enum(
        ComparisonAxis::ReplayInterpretation,
        pa.replay.as_str(),
        pb.replay.as_str(),
        DifferenceMateriality::SemanticChange,
    );
    push_enum(
        ComparisonAxis::UpcasterRequirement,
        pa.upcaster.as_str(),
        pb.upcaster.as_str(),
        DifferenceMateriality::NoNormativeChangeYet,
    );
    push_enum(
        ComparisonAxis::UnknownFieldPolicy,
        pa.unknown_field.as_str(),
        pb.unknown_field.as_str(),
        DifferenceMateriality::SemanticChange,
    );

    let identity_a = token_set(pa.identity_material);
    let identity_b = token_set(pb.identity_material);
    if identity_a != identity_b {
        differences.push(CandidateDifference {
            axis: ComparisonAxis::IdentityMaterial,
            candidate_a: format!("{identity_a:?}"),
            candidate_b: format!("{identity_b:?}"),
            materiality: DifferenceMateriality::SemanticChange,
        });
    }
    let digest_a = token_set(pa.digest_material);
    let digest_b = token_set(pb.digest_material);
    if digest_a != digest_b {
        differences.push(CandidateDifference {
            axis: ComparisonAxis::DigestMaterial,
            candidate_a: format!("{digest_a:?}"),
            candidate_b: format!("{digest_b:?}"),
            materiality: DifferenceMateriality::NormativeByteChange,
        });
    }

    // Risks and blocking questions derive from the actual difference set and
    // the candidates' own missing-evidence lists.
    let mut risks = Vec::new();
    let mut blocking_questions = Vec::new();
    for difference in &differences {
        match difference.axis {
            ComparisonAxis::RecordShape | ComparisonAxis::Ordering => {
                risks.push(format!(
                    "{}: byte layouts diverge; exact bytes unavailable before numbering",
                    difference.axis.as_str()
                ));
            }
            ComparisonAxis::IdentityMaterial | ComparisonAxis::DigestMaterial => {
                risks.push(format!(
                    "{}: identity boundaries differ; domain confusion must be ruled out",
                    difference.axis.as_str()
                ));
                blocking_questions.push(format!(
                    "which material set is normative for {}?",
                    a.decision_id
                ));
            }
            ComparisonAxis::ReplayInterpretation => {
                risks.push("replay binding is pending on at least one candidate".to_string());
            }
            ComparisonAxis::UnknownFieldPolicy => {
                blocking_questions
                    .push("fail-closed unknown-field handling must be normative".to_string());
            }
            _ => {}
        }
    }
    for candidate in [a, b] {
        for missing in candidate.missing_evidence {
            blocking_questions.push(format!(
                "{} needs evidence: {missing}",
                candidate.candidate_id
            ));
        }
    }
    risks.sort();
    risks.dedup();
    blocking_questions.sort();
    blocking_questions.dedup();

    CandidateComparison {
        decision_id: a.decision_id.to_string(),
        candidate_a: a.candidate_id.to_string(),
        candidate_b: b.candidate_id.to_string(),
        differences,
        risks,
        blocking_questions,
    }
}

/// Computes comparisons for every multi-candidate decision. Single-candidate
/// decisions (ND-04, ND-09, ND-11) have no intra-decision alternative.
#[must_use]
pub fn comparisons() -> Vec<CandidateComparison> {
    let mut by_decision: BTreeMap<&str, Vec<&AdjudicationCandidate>> = BTreeMap::new();
    for candidate in ADJUDICATION_CANDIDATES {
        by_decision
            .entry(candidate.decision_id)
            .or_default()
            .push(candidate);
    }
    let mut comparisons = Vec::new();
    for (_decision_id, candidates) in by_decision {
        if candidates.len() < 2 {
            continue;
        }
        for index in 0..candidates.len() {
            for other in (index + 1)..candidates.len() {
                comparisons.push(compare_candidates(candidates[index], candidates[other]));
            }
        }
    }
    comparisons
}

// ---------------------------------------------------------------------------
// Reviewability gates (task §4.3)
// ---------------------------------------------------------------------------

/// The seven reviewability gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReviewGate {
    /// G1: every candidate has a source or an explicit design-option flag.
    SourceOrDesignOption,
    /// G2: no frozen constraint is violated.
    FrozenConstraintsRespected,
    /// G3: at least one executable invariant/counterexample exists.
    InvariantOrCounterexample,
    /// G4: compatibility impacts are classified.
    CompatibilityClassified,
    /// G5: security consequences are stated.
    SecurityStated,
    /// G6: missing evidence is listed explicitly.
    MissingEvidenceListed,
    /// G7: no unauthorized formal schema registration happened.
    NoUnauthorizedRegistration,
}

impl ReviewGate {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewGate::SourceOrDesignOption => "G1_SOURCE_OR_DESIGN_OPTION",
            ReviewGate::FrozenConstraintsRespected => "G2_FROZEN_CONSTRAINTS_RESPECTED",
            ReviewGate::InvariantOrCounterexample => "G3_INVARIANT_OR_COUNTEREXAMPLE",
            ReviewGate::CompatibilityClassified => "G4_COMPATIBILITY_CLASSIFIED",
            ReviewGate::SecurityStated => "G5_SECURITY_STATED",
            ReviewGate::MissingEvidenceListed => "G6_MISSING_EVIDENCE_LISTED",
            ReviewGate::NoUnauthorizedRegistration => "G7_NO_UNAUTHORIZED_REGISTRATION",
        }
    }
}

fn candidates_of(decision_id: &str) -> Vec<&'static AdjudicationCandidate> {
    ADJUDICATION_CANDIDATES
        .iter()
        .filter(|candidate| candidate.decision_id == decision_id)
        .collect()
}

/// Evaluates the seven reviewability gates for one decision against the
/// validation context. Blocked-source decisions can still pass every gate;
/// their blocked state is carried by the dossier audit, not hidden here.
#[must_use]
pub fn review_gate_failures(
    decision_id: &str,
    context: &ValidationContext,
) -> Vec<(ReviewGate, String)> {
    let candidates = candidates_of(decision_id);
    let mut failures = Vec::new();

    // G1: source or explicit design option.
    if candidates
        .iter()
        .any(|candidate| candidate.normative_sources.is_empty() && !candidate.design_option)
    {
        failures.push((
            ReviewGate::SourceOrDesignOption,
            format!("{decision_id}: candidate without source or design-option flag"),
        ));
    }

    // G2: frozen constraints — no RATIFIED authority, no 15th-domain claim
    // presented as authorized, no wire alias, fail-closed where a shape exists.
    for candidate in &candidates {
        if candidate.authority == DecisionAuthority::Ratified {
            failures.push((
                ReviewGate::FrozenConstraintsRespected,
                format!(
                    "{} claims RATIFIED without external evidence",
                    candidate.candidate_id
                ),
            ));
        }
        if candidate.candidate_id == "ND-10/C-B"
            && !candidate
                .required_dependencies
                .contains(&"domain-registry-authorization")
        {
            failures.push((
                ReviewGate::FrozenConstraintsRespected,
                "a 15th-domain candidate must carry the registry authorization dependency"
                    .to_string(),
            ));
        }
        if candidate.profile.record_shape != RecordShape::Unspecified
            && candidate.profile.unknown_field == UnknownFieldPolicy::Unspecified
            && candidate.profile.record_shape != RecordShape::EditionTagByteLayout
            && candidate.profile.record_shape != RecordShape::OpaqueInternalString
        {
            failures.push((
                ReviewGate::FrozenConstraintsRespected,
                format!(
                    "{} defines a shape without fail-closed unknown-field policy",
                    candidate.candidate_id
                ),
            ));
        }
    }

    // G3: invariant or counterexample, with missing schema listed when exact
    // bytes are not executable.
    let no_evidence = candidates.iter().all(|candidate| {
        candidate.counterexamples.is_empty()
            && matches!(candidate.executability, Executability::StructuralOnly)
    });
    if no_evidence {
        failures.push((
            ReviewGate::InvariantOrCounterexample,
            format!("{decision_id}: no executable invariant or counterexample"),
        ));
    }
    for candidate in &candidates {
        if let Executability::NotExecutableMissingSchema { missing } = candidate.executability {
            if missing.is_empty() {
                failures.push((
                    ReviewGate::InvariantOrCounterexample,
                    format!(
                        "{}: blocked bytes without listing missing inputs",
                        candidate.candidate_id
                    ),
                ));
            }
        }
    }

    // G4: compatibility proof exists for every candidate.
    for candidate in &candidates {
        if !COMPATIBILITY_ASSESSMENTS
            .iter()
            .any(|assessment| assessment.candidate_id == candidate.candidate_id)
        {
            failures.push((
                ReviewGate::CompatibilityClassified,
                format!("{}: no compatibility assessment", candidate.candidate_id),
            ));
        }
    }

    // G5: security consequences stated.
    for candidate in &candidates {
        if candidate.security_consequences.trim().is_empty() {
            failures.push((
                ReviewGate::SecurityStated,
                format!("{}: empty security consequences", candidate.candidate_id),
            ));
        }
    }

    // G6: missing evidence is an explicit list (empty is allowed when the
    // candidate truly has no open evidence gap; the field is always present).
    for candidate in &candidates {
        let has_gap_phrase = !candidate.missing_evidence.is_empty()
            || candidate.authority == DecisionAuthority::FrozenNormativeConstraint
            || candidate.authority == DecisionAuthority::SourceDerivedConstraint;
        if !has_gap_phrase {
            failures.push((
                ReviewGate::MissingEvidenceListed,
                format!(
                    "{}: missing-evidence list absent without source authority",
                    candidate.candidate_id
                ),
            ));
        }
    }

    // G7: the draft families remain unregistered.
    if context
        .registered_specifications
        .contains(PLAN_FAMILY_PROPOSAL)
        || context
            .registered_specifications
            .contains(JOURNAL_FAMILY_PROPOSAL)
    {
        failures.push((
            ReviewGate::NoUnauthorizedRegistration,
            "runtime draft family appears in the registered specification set".to_string(),
        ));
    }

    failures
}

/// Computes the P14 review state of one decision. The P13 dossier status is
/// never promoted: blocked-missing-source stays blocked, open stays open
/// while blocking questions remain, and approval-required stays an external
/// wait. The gates only certify reviewability, never approval.
#[must_use]
pub fn decision_review_state(decision_id: &str, context: &ValidationContext) -> ReviewState {
    let dossier = NORMATIVE_DECISIONS
        .iter()
        .find(|decision| decision.decision_id == decision_id)
        .expect("decision exists");
    let mapped = map_p13_status(dossier.status);
    if matches!(
        mapped,
        ReviewState::BlockedMissingSource | ReviewState::BlockedConflict
    ) {
        return mapped;
    }
    if !review_gate_failures(decision_id, context).is_empty() {
        return ReviewState::Open;
    }
    match mapped {
        ReviewState::Open => {
            // OPEN only advances when the P14 comparison produced no residual
            // blocking question for this decision.
            let residual = comparisons()
                .iter()
                .filter(|comparison| comparison.decision_id == decision_id)
                .any(|comparison| !comparison.blocking_questions.is_empty());
            if residual {
                ReviewState::Open
            } else {
                ReviewState::Reviewable
            }
        }
        other => other,
    }
}

// ---------------------------------------------------------------------------
// Executable counterexample mechanics (task §9.1)
// ---------------------------------------------------------------------------

/// Deduplication verdict for one acceptance probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DedupeVerdict {
    /// Same key and same canonical material: a duplicate delivery.
    Duplicate,
    /// Same key but different canonical material: a conflict.
    Conflict,
    /// Different valid keys: independently evaluated facts.
    IndependentlyEvaluated,
}

impl DedupeVerdict {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DedupeVerdict::Duplicate => "DUPLICATE",
            DedupeVerdict::Conflict => "CONFLICT",
            DedupeVerdict::IndependentlyEvaluated => "INDEPENDENTLY_EVALUATED",
        }
    }
}

/// Executes the three normative dedupe relationships (task §7.2). Semantic
/// uniqueness rules of individual events still apply on top.
#[must_use]
pub fn dedupe_verdict(same_key: bool, material_equal: bool) -> DedupeVerdict {
    match (same_key, material_equal) {
        (true, true) => DedupeVerdict::Duplicate,
        (true, false) => DedupeVerdict::Conflict,
        (false, _) => DedupeVerdict::IndependentlyEvaluated,
    }
}

/// The three distinct journal identity slots; mixing them is ADV-008.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentitySlot {
    /// Acceptance-assigned event identity.
    EventId,
    /// Idempotency/dedupe key.
    EventKey,
    /// Monotonic journal sequence.
    JournalSeq,
}

impl IdentitySlot {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            IdentitySlot::EventId => "EVENT_ID",
            IdentitySlot::EventKey => "EVENT_KEY",
            IdentitySlot::JournalSeq => "JOURNAL_SEQ",
        }
    }
}

/// Checks that material presented for one identity slot is not silently
/// accepted as another slot.
///
/// # Errors
/// ADV-008 on any slot mismatch.
pub fn identity_slot_guard(
    claimed: IdentitySlot,
    actual: IdentitySlot,
) -> Result<(), AdjudicationError> {
    if claimed == actual {
        Ok(())
    } else {
        Err(AdjudicationError::DomainConfusion {
            detail: format!(
                "identity slot confusion: claimed {} but material is {}",
                claimed.as_str(),
                actual.as_str()
            ),
        })
    }
}

/// The four acceptance-assigned fields an external candidate can never
/// carry (P12 AM-1..AM-4, enforced at parse time by DCV-012).
pub const FORBIDDEN_CANDIDATE_FIELDS: &[&str] = crate::runtime_drafts::CANDIDATE_FORBIDDEN_FIELDS;

/// Checks that external candidate material never names an acceptance-assigned
/// field and only uses tokens from the allowed candidate material set (CE-03).
///
/// # Errors
/// ADV-008 on any boundary violation.
pub fn verify_candidate_material_boundary(material: &[&str]) -> Result<(), AdjudicationError> {
    for field in material {
        if FORBIDDEN_CANDIDATE_FIELDS.contains(field) {
            return Err(AdjudicationError::DomainConfusion {
                detail: format!("candidate material must not carry assigned field {field}"),
            });
        }
        if !CANDIDATE_ALLOWED_MATERIAL.contains(field) {
            return Err(AdjudicationError::DomainConfusion {
                detail: format!("candidate material token {field} is outside the allowed set"),
            });
        }
    }
    Ok(())
}

/// Naive untagged string concatenation — deliberately unsafe as a material
/// boundary.
#[must_use]
pub fn naive_concat(left: &[u8], right: &[u8]) -> Vec<u8> {
    let mut out = left.to_vec();
    out.extend_from_slice(right);
    out
}

/// Length-prefixed tagged material: a u64 BE length before each fragment so
/// distinct `(tag, material)` pairs can never collide.
#[must_use]
pub fn tagged_material(tag: &[u8], material: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&u64::to_be_bytes(tag.len() as u64));
    out.extend_from_slice(tag);
    out.extend_from_slice(&u64::to_be_bytes(material.len() as u64));
    out.extend_from_slice(material);
    out
}

/// The canonical concat-collision pair: `("ab","c")` and `("a","bc")` share
/// one naive concatenation but receive distinct tagged encodings.
#[must_use]
pub fn concat_collision_demo() -> (bool, bool) {
    let naive_collides = naive_concat(b"ab", b"c") == naive_concat(b"a", b"bc");
    let tagged_distinct = tagged_material(b"ab", b"c") != tagged_material(b"a", b"bc");
    (naive_collides, tagged_distinct)
}

/// Observable outcome of one duplicate-edge policy on a dependency list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgePolicyOutcomes {
    /// Reject policy outcome token.
    pub reject_outcome: &'static str,
    /// Dependency count after normalization (dedup).
    pub normalized_count: usize,
    /// Dependency count under preservation (current P3 LockGraph behavior).
    pub preserved_count: usize,
    /// Distinct digest-input bytes per policy.
    pub normalized_bytes: Vec<u8>,
    /// Preserved-policy bytes.
    pub preserved_bytes: Vec<u8>,
    /// Whether reject/normalize/preserve are observably different.
    pub observably_distinct: bool,
}

fn edge_payload(dependencies: &[&str]) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(b"edge-policy-probe\x00");
    payload.extend_from_slice(&u64::to_be_bytes(dependencies.len() as u64));
    for dependency in dependencies {
        payload.extend_from_slice(dependency.as_bytes());
        payload.push(0);
    }
    payload
}

/// Demonstrates that reject / normalize / preserve are three observably
/// different behaviors for one duplicated dependency, so the duplicate-edge
/// rule is a real normative question and P3 must not be changed to suit a
/// candidate before approval.
#[must_use]
pub fn duplicate_edge_policy_outcomes() -> EdgePolicyOutcomes {
    // One edge whose dependency list repeats a target (representable in the
    // plain Vec direct_dependencies model; LockGraph::build sorts but does
    // not dedup).
    let preserved: Vec<&str> = vec!["dep-a", "dep-a", "dep-b"];
    let mut normalized: Vec<&str> = preserved.clone();
    normalized.sort_unstable();
    normalized.dedup();

    let preserved_bytes = edge_payload(&preserved);
    let normalized_bytes = edge_payload(&normalized);
    let observably_distinct =
        normalized.len() != preserved.len() && normalized_bytes != preserved_bytes;
    EdgePolicyOutcomes {
        reject_outcome: "REJECTED_DUPLICATE_EDGE",
        normalized_count: normalized.len(),
        preserved_count: preserved.len(),
        normalized_bytes,
        preserved_bytes,
        observably_distinct,
    }
}

/// Prefix-separation probe under one frozen domain: the same payload under
/// two distinct material prefixes must produce distinct HashV1 digests.
#[must_use]
pub fn prefix_separation_probe() -> PrefixSeparationProbe {
    use af_core::{DigestDomain, hash_v1};
    let payload = b"p14-dedupe-prefix-probe";
    let prefix_a = b"dedupe-v1\x00";
    let prefix_b = b"payload-v1\x00";
    let mut material_a = prefix_a.to_vec();
    material_a.extend_from_slice(payload);
    let mut material_b = prefix_b.to_vec();
    material_b.extend_from_slice(payload);
    let hex_a = HexBuffer::from_bytes(&hash_v1(DigestDomain::JournalEventPayload, &material_a));
    let hex_b = HexBuffer::from_bytes(&hash_v1(DigestDomain::JournalEventPayload, &material_b));
    let distinct = hex_a.0 != hex_b.0;
    PrefixSeparationProbe {
        domain: DigestDomain::JournalEventPayload.as_str().to_string(),
        hex_prefix_a: hex_a.0,
        hex_prefix_b: hex_b.0,
        distinct,
    }
}

/// Nibble table for lowercase hex rendering.
const HEX_NIBBLE_TABLE: &[u8; 16] = b"0123456789abcdef";

/// A small owned-hex wrapper so the projection stays serde-friendly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HexBuffer(pub String);

impl HexBuffer {
    /// Lowercase hex encoding.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            out.push(HEX_NIBBLE_TABLE[(byte >> 4) as usize] as char);
            out.push(HEX_NIBBLE_TABLE[(byte & 0x0f) as usize] as char);
        }
        HexBuffer(out)
    }
}

/// Result of the prefix-separation probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefixSeparationProbe {
    /// Domain used for the probe.
    pub domain: String,
    /// Digest hex under prefix A.
    pub hex_prefix_a: String,
    /// Digest hex under prefix B.
    pub hex_prefix_b: String,
    /// Whether the two digests differ.
    pub distinct: bool,
}

// ---------------------------------------------------------------------------
// Counterexample inventory (task §9.1, ten required comparisons)
// ---------------------------------------------------------------------------

/// One counterexample covering one of the ten required comparisons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Counterexample {
    /// Stable case id CE-01..CE-10.
    pub case_id: &'static str,
    /// The §9.1 required-comparison number (1..10).
    pub required_comparison: u8,
    /// Title.
    pub title: &'static str,
    /// Executability classification.
    pub executability: Executability,
    /// Mechanism summary.
    pub mechanism: &'static str,
    /// Independent oracle case ids (Python corpus) when executable.
    pub oracle_cases: &'static [&'static str],
    /// Rust test evidence.
    pub related_test: &'static str,
}

/// The ten required counterexamples.
pub const COUNTEREXAMPLES: &[Counterexample] = &[
    Counterexample {
        case_id: "CE-01",
        required_comparison: 1,
        title: "Plan candidate shape difference (edition tag vs ACE1 record)",
        executability: Executability::NotExecutableMissingSchema {
            missing: &["plan field_no", "formal schema version"],
        },
        mechanism: "structured profile comparison detects 8+ axis differences; exact bytes blocked",
        oracle_cases: &[],
        related_test: "plan_candidates_differ_on_semantic_axes",
    },
    Counterexample {
        case_id: "CE-02",
        required_comparison: 2,
        title: "LockGraph shape difference and duplicate-edge policy",
        executability: Executability::ExecutablePrimitiveSubset,
        mechanism: "duplicate_edge_policy_outcomes proves reject/normalize/preserve are observably distinct",
        oracle_cases: &["DR-EDGE-01"],
        related_test: "duplicate_edge_policies_are_observably_distinct",
    },
    Counterexample {
        case_id: "CE-03",
        required_comparison: 3,
        title: "journal candidate cannot forge committed-envelope fields",
        executability: Executability::StructuralOnly,
        mechanism: "AM-1..AM-8 and CANDIDATE_FORBIDDEN_FIELDS reject the four assigned fields on candidate material",
        oracle_cases: &[],
        related_test: "candidate_material_cannot_carry_assigned_fields",
    },
    Counterexample {
        case_id: "CE-04",
        required_comparison: 4,
        title: "EventId/EventKey/JournalSeq slot mixing is rejected",
        executability: Executability::StructuralOnly,
        mechanism: "identity_slot_guard returns ADV-008 on any claimed/actual slot mismatch",
        oracle_cases: &["DR-ID-01"],
        related_test: "identity_slot_confusion_is_detected",
    },
    Counterexample {
        case_id: "CE-05",
        required_comparison: 5,
        title: "different dedupe material under the same key is a conflict",
        executability: Executability::ExecutablePrimitiveSubset,
        mechanism: "dedupe_verdict maps same-key/different-material to CONFLICT",
        oracle_cases: &["DR-DEDUP-01", "DR-DEDUP-02", "DR-DEDUP-03"],
        related_test: "dedupe_verdict_duplicate_conflict_independent",
    },
    Counterexample {
        case_id: "CE-06",
        required_comparison: 6,
        title: "dedupe domain/tag confusion and concat collision",
        executability: Executability::ExecutablePrimitiveSubset,
        mechanism: "naive concat collides while length-prefixed tags stay distinct; HashV1 prefix probe stays distinct",
        oracle_cases: &["DR-CONF-01", "DR-HASH-01"],
        related_test: "naive_concat_prefix_admits_collision",
    },
    Counterexample {
        case_id: "CE-07",
        required_comparison: 7,
        title: "unknown payload schema version is rejected",
        executability: Executability::ExecutablePrimitiveSubset,
        mechanism: "experimental encoder EPV-005 fail-closed path",
        oracle_cases: &["DR-VER-01"],
        related_test: "unknown_payload_version_is_rejected",
    },
    Counterexample {
        case_id: "CE-08",
        required_comparison: 8,
        title: "unsupported variant/type is rejected",
        executability: Executability::ExecutablePrimitiveSubset,
        mechanism: "non-primitive composite token hits EPV-003; no placeholder path exists",
        oracle_cases: &["DR-VAR-01"],
        related_test: "unsupported_variant_is_rejected",
    },
    Counterexample {
        case_id: "CE-09",
        required_comparison: 9,
        title: "non-semantic metadata is excluded from plan identity material",
        executability: Executability::StructuralOnly,
        mechanism: "PLAN_NON_SEMANTIC_OBJECTS and the 9-class exclusion list never appear in PLAN_IDENTITY_MATERIAL",
        oracle_cases: &[],
        related_test: "nonsemantic_metadata_is_absent_from_identity_material",
    },
    Counterexample {
        case_id: "CE-10",
        required_comparison: 10,
        title: "mutation of a determined semantic field changes canonical bytes",
        executability: Executability::ExecutablePrimitiveSubset,
        mechanism: "independently generated base/mutant ACE1 bytes differ; cross-implementation verified",
        oracle_cases: &["DR-MUT-01"],
        related_test: "semantic_field_mutation_changes_expected_bytes",
    },
];

// ---------------------------------------------------------------------------
// ND-10 dedupe-domain safety analysis (task §3.2)
// ---------------------------------------------------------------------------

/// Conclusion vocabulary for the ND-10 analysis questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DedupeConclusion {
    /// A concrete risk is identified.
    RiskIdentified,
    /// The current registry/evidence does not authorize the option.
    NotAuthorized,
    /// A formal normative ruling is required either way.
    RequiresNormativeRuling,
    /// No evidence currently establishes safety.
    NoEvidenceOfSafety,
}

impl DedupeConclusion {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DedupeConclusion::RiskIdentified => "RISK_IDENTIFIED",
            DedupeConclusion::NotAuthorized => "NOT_AUTHORIZED",
            DedupeConclusion::RequiresNormativeRuling => "REQUIRES_NORMATIVE_RULING",
            DedupeConclusion::NoEvidenceOfSafety => "NO_EVIDENCE_OF_SAFETY",
        }
    }
}

/// One analyzed question about reusing the payload digest domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DedupeDomainQuestion {
    /// The §3.2 question.
    pub question: &'static str,
    /// Evidence-based finding.
    pub finding: &'static str,
    /// Conclusion.
    pub conclusion: DedupeConclusion,
}

/// The six ND-10 questions with findings.
pub const DEDUPE_DOMAIN_ANALYSIS: &[DedupeDomainQuestion] = &[
    DedupeDomainQuestion {
        question: "type confusion with the normal payload digest",
        finding: "both would hash under journal-event-payload; separation depends entirely on an \
                  unambiguous material boundary that no normative rule currently freezes",
        conclusion: DedupeConclusion::RiskIdentified,
    },
    DedupeDomainQuestion {
        question: "whether the material prefix has a verifiable unambiguous encoding",
        finding: "no prefix grammar is registered; CE-06 proves naive string concatenation admits \
                  collisions and only length-prefixed ACE1 tagging is collision-free in the probe",
        conclusion: DedupeConclusion::NoEvidenceOfSafety,
    },
    DedupeDomainQuestion {
        question: "risk that distinct semantic objects map to the same hash material",
        finding: "concat_collision_demo shows (ab,c) and (a,bc) collide under naive concatenation; \
                  tagged material keeps them distinct",
        conclusion: DedupeConclusion::RiskIdentified,
    },
    DedupeDomainQuestion {
        question: "whether the 14-domain registry currently permits this use",
        finding: "journal-event-payload is registered for canonical Journal event payloads; extending \
                  its purpose to dedupe material is not implied by the registry and needs a ruling",
        conclusion: DedupeConclusion::NotAuthorized,
    },
    DedupeDomainQuestion {
        question: "registration/compatibility impact of an independent dedupe domain",
        finding: "a 15th domain changes the frozen hash-domains table, conformance corpus and digest \
                  tests; it is itself a normative event requiring separate authorization",
        conclusion: DedupeConclusion::RequiresNormativeRuling,
    },
    DedupeDomainQuestion {
        question: "whether a formal specification ruling is mandatory",
        finding: "reuse and new-domain paths both alter normative hash material; the frozen domain \
                  count is not itself a reason to reuse, and no option is auto-selected",
        conclusion: DedupeConclusion::RequiresNormativeRuling,
    },
];

// ---------------------------------------------------------------------------
// Inter-decision dependency graph (task §10)
// ---------------------------------------------------------------------------

/// One directed dependency edge: `from` depends on `to`. Blocking edges must
/// be satisfied before the source decision can be adjudicated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionDependencyEdge {
    /// The dependent decision.
    pub from: &'static str,
    /// The prerequisite decision.
    pub to: &'static str,
    /// Why the edge exists.
    pub reason: &'static str,
    /// Whether the edge blocks adjudication of `from`.
    pub blocking: bool,
}

/// The inter-decision dependency edges. External gates (NORMATIVE_RETRIEVAL,
/// domain-registry authorization) are recorded on candidate dependencies,
/// not faked as machine-satisfied events.
pub const DECISION_DEPENDENCY_EDGES: &[DecisionDependencyEdge] = &[
    DecisionDependencyEdge {
        from: "ND-11",
        to: "ND-03",
        reason: "version scope (envelope vs payload-type vs family) needs the envelope shape first",
        blocking: true,
    },
    DecisionDependencyEdge {
        from: "ND-09",
        to: "ND-04",
        reason: "formal payload digest requires the formal payload schema/variants",
        blocking: true,
    },
    DecisionDependencyEdge {
        from: "ND-05",
        to: "ND-03",
        reason: "event-id derivation rule needs the committed envelope shape",
        blocking: true,
    },
    DecisionDependencyEdge {
        from: "ND-06",
        to: "ND-03",
        reason: "key material lives on the candidate/envelope boundary",
        blocking: true,
    },
    DecisionDependencyEdge {
        from: "ND-10",
        to: "ND-06",
        reason: "dedupe digest material cannot be fixed before the key record decision",
        blocking: true,
    },
    DecisionDependencyEdge {
        from: "ND-08",
        to: "ND-07",
        reason: "committed_at boundary is linked to the logical_time semantics ruling",
        blocking: true,
    },
];

/// Detects a cycle among arbitrary dependency edges via DFS coloring.
#[must_use]
pub fn detect_cycle(edges: &[DecisionDependencyEdge]) -> Option<String> {
    let mut adjacency: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for edge in edges {
        adjacency.entry(edge.from).or_default().push(edge.to);
    }
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut stack: Vec<&str> = Vec::new();

    for node in adjacency.keys() {
        if let Some(cycle) = visit_dependency_node(node, &adjacency, &mut visited, &mut stack) {
            return Some(cycle);
        }
    }
    None
}

fn visit_dependency_node<'a>(
    node: &'a str,
    adjacency: &BTreeMap<&'a str, Vec<&'a str>>,
    visited: &mut BTreeSet<&'a str>,
    stack: &mut Vec<&'a str>,
) -> Option<String> {
    if let Some(position) = stack.iter().position(|entry| *entry == node) {
        let mut cycle = stack[position..].to_vec();
        cycle.push(node);
        return Some(cycle.join(" -> "));
    }
    if visited.contains(node) {
        return None;
    }
    stack.push(node);
    if let Some(nexts) = adjacency.get(node) {
        for next in nexts {
            if let Some(cycle) = visit_dependency_node(next, adjacency, visited, stack) {
                return Some(cycle);
            }
        }
    }
    stack.pop();
    visited.insert(node);
    None
}

/// Detects a cycle among the embedded inter-decision edges.
#[must_use]
pub fn dependency_cycle() -> Option<String> {
    detect_cycle(DECISION_DEPENDENCY_EDGES)
}

/// Verdict vocabulary for approval splittability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplittabilityVerdict {
    /// Can be approved independently of other decisions.
    IndependentlyApprovable,
    /// A joint batch is recommended but not strictly required.
    JointBatchRecommended,
    /// Must wait for the listed prerequisite.
    MustWait,
    /// An external gate must open first.
    ExternalGateFirst,
}

impl SplittabilityVerdict {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            SplittabilityVerdict::IndependentlyApprovable => "INDEPENDENTLY_APPROVABLE",
            SplittabilityVerdict::JointBatchRecommended => "JOINT_BATCH_RECOMMENDED",
            SplittabilityVerdict::MustWait => "MUST_WAIT",
            SplittabilityVerdict::ExternalGateFirst => "EXTERNAL_GATE_FIRST",
        }
    }
}

/// One §10.1 splittability question with its machine verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BatchSplittability {
    /// The question.
    pub question: &'static str,
    /// Decisions involved.
    pub items: &'static [&'static str],
    /// Verdict.
    pub verdict: SplittabilityVerdict,
    /// Basis.
    pub basis: &'static str,
}

/// The six required splittability conclusions.
pub const BATCH_SPLITTABILITY: &[BatchSplittability] = &[
    BatchSplittability {
        question: "can ND-01/ND-02 form a Plan encoding batch",
        items: &["ND-01", "ND-02"],
        verdict: SplittabilityVerdict::JointBatchRecommended,
        basis: "no hard inter-decision edge; shared AFIDL_NUMBERING authorization makes one batch cheaper",
    },
    BatchSplittability {
        question: "can ND-03/ND-11 confirm the schema framework first",
        items: &["ND-03", "ND-11"],
        verdict: SplittabilityVerdict::JointBatchRecommended,
        basis: "ND-11 has a blocking edge to ND-03; joint review or ND-03 first, never ND-11 alone",
    },
    BatchSplittability {
        question: "must ND-09 wait for ND-04",
        items: &["ND-09", "ND-04"],
        verdict: SplittabilityVerdict::MustWait,
        basis: "blocking edge ND-09 -> ND-04; payload digest needs the formal payload schema",
    },
    BatchSplittability {
        question: "must ND-10 wait for ND-06",
        items: &["ND-10", "ND-06"],
        verdict: SplittabilityVerdict::MustWait,
        basis: "blocking edge ND-10 -> ND-06; dedupe material needs the key record decision",
    },
    BatchSplittability {
        question: "must ND-08 wait for ND-07",
        items: &["ND-08", "ND-07"],
        verdict: SplittabilityVerdict::MustWait,
        basis: "blocking edge ND-08 -> ND-07; both stay BLOCKED_MISSING_SOURCE meanwhile",
    },
    BatchSplittability {
        question: "must ND-12 complete NORMATIVE_RETRIEVAL first",
        items: &["ND-12"],
        verdict: SplittabilityVerdict::ExternalGateFirst,
        basis: "NORMATIVE_RETRIEVAL and TODO-ARTIFACT-006 are external prerequisites, not ND edges",
    },
];

// ---------------------------------------------------------------------------
// Candidate-by-candidate compatibility proof (task §11)
// ---------------------------------------------------------------------------

/// Upcaster need for one candidate. No candidate may claim a present-tense
/// production migration while no wire consumer or durable history exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpcasterNeed {
    /// No production upcaster; internal-only change.
    NotRequired,
    /// A compatibility edge will be required at future formalization.
    FutureCompatibilityEdge,
}

impl UpcasterNeed {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            UpcasterNeed::NotRequired => "NOT_REQUIRED",
            UpcasterNeed::FutureCompatibilityEdge => "FUTURE_COMPATIBILITY_EDGE",
        }
    }
}

/// One candidate compatibility assessment across the seven task-§11
/// categories plus consumer facts. The seven categories are independent
/// boolean classifications, so the excessive-bools lint is intentionally
/// allowed rather than hiding them behind an enum.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy)]
pub struct CompatibilityAssessment {
    /// Candidate id.
    pub candidate_id: &'static str,
    /// Internal draft artifact change.
    pub internal_draft_artifact_change: bool,
    /// Formal wire encoding change (false for every candidate: no wire published).
    pub formal_wire_encoding_change: bool,
    /// Semantic identity change.
    pub semantic_identity_change: bool,
    /// Replay semantics change.
    pub replay_semantics_change: bool,
    /// Historical recovery change (false: no real persistent history).
    pub historical_recovery_change: bool,
    /// Published ABI change (always false: no ABI allocation in P14).
    pub published_abi_change: bool,
    /// Frozen golden/corpus change (always false under the freeze protections).
    pub golden_corpus_change: bool,
    /// Upcaster need.
    pub upcaster_need: UpcasterNeed,
    /// Explanatory note.
    pub note: &'static str,
}

/// Consumer facts shared by every assessment.
pub const CONSUMER_FACTS: &[&str] = &[
    "no published wire consumer exists for Plan/Journal machine shapes",
    "P5 has no real durable backend, so no real persistent history exists",
    "current differences affect internal fixtures and draft artifacts only",
    "frozen ACE1/HashV1/digest conformance corpora must never be overwritten",
];

/// One assessment per adjudication candidate (22 rows).
pub const COMPATIBILITY_ASSESSMENTS: &[CompatibilityAssessment] = &[
    CompatibilityAssessment {
        candidate_id: "ND-01/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: false,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::NotRequired,
        note: "ratifies an internal layout; no deployed consumer, but freezes an unreviewed shape",
    },
    CompatibilityAssessment {
        candidate_id: "ND-01/C-B",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "new canonical bytes at formalization; migration burden begins only when a consumer exists",
    },
    CompatibilityAssessment {
        candidate_id: "ND-02/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: false,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::NotRequired,
        note: "freezes observed duplicate-preservation semantics without a normative rule",
    },
    CompatibilityAssessment {
        candidate_id: "ND-02/C-B",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "duplicate rejection changes observable outcomes; P3 stays unchanged until approval",
    },
    CompatibilityAssessment {
        candidate_id: "ND-03/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "first envelope publication; internal struct already mirrors the 15 fields",
    },
    CompatibilityAssessment {
        candidate_id: "ND-03/C-B",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "two-type boundary; candidate struct does not auto-become an AFIDL type",
    },
    CompatibilityAssessment {
        candidate_id: "ND-04/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "largest numbering batch; failure-vocabulary gap blocks any freeze",
    },
    CompatibilityAssessment {
        candidate_id: "ND-05/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "opaque internal String would migrate only once a consumer exists",
    },
    CompatibilityAssessment {
        candidate_id: "ND-05/C-B",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: false,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::NotRequired,
        note: "matches current internal shape; namespace rule still needs a source",
    },
    CompatibilityAssessment {
        candidate_id: "ND-06/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "P5 DedupeInput migrates at formalization; listed in the migration inventory",
    },
    CompatibilityAssessment {
        candidate_id: "ND-06/C-B",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "domain addition is a separate normative event beyond the key record",
    },
    CompatibilityAssessment {
        candidate_id: "ND-07/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: false,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::NotRequired,
        note: "encoding rule exists; clock semantics remain unselected",
    },
    CompatibilityAssessment {
        candidate_id: "ND-07/C-B",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: false,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::NotRequired,
        note: "counter scope and takeover rules are the open evidence gap",
    },
    CompatibilityAssessment {
        candidate_id: "ND-08/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: false,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::NotRequired,
        note: "explicit digest exclusion; field retained per v6",
    },
    CompatibilityAssessment {
        candidate_id: "ND-08/C-B",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "time-coupled identity has no supporting source; kept as candidate only",
    },
    CompatibilityAssessment {
        candidate_id: "ND-09/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "versioned migration replaces internal SHA-256 only after ND-04; silent replacement forbidden",
    },
    CompatibilityAssessment {
        candidate_id: "ND-10/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "prefix grammar must be normative; naive concatenation is rejected",
    },
    CompatibilityAssessment {
        candidate_id: "ND-10/C-B",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "15th domain implies authorized registry/corpus extension, not possible in P14",
    },
    CompatibilityAssessment {
        candidate_id: "ND-10/C-C",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: true,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "couples to the ND-06 key record batch; no domain growth",
    },
    CompatibilityAssessment {
        candidate_id: "ND-11/C-A",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "fail-closed version handling already exists internally; scope ruling remains open",
    },
    CompatibilityAssessment {
        candidate_id: "ND-12/C-A",
        internal_draft_artifact_change: false,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: false,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::NotRequired,
        note: "purely preserves the frozen status quo",
    },
    CompatibilityAssessment {
        candidate_id: "ND-12/C-B",
        internal_draft_artifact_change: true,
        formal_wire_encoding_change: false,
        semantic_identity_change: false,
        replay_semantics_change: true,
        historical_recovery_change: false,
        published_abi_change: false,
        golden_corpus_change: false,
        upcaster_need: UpcasterNeed::FutureCompatibilityEdge,
        note: "alias path constructible only after the compatibility manifest exists",
    },
];

// ---------------------------------------------------------------------------
// Approval packets (task §12)
// ---------------------------------------------------------------------------

/// Packet review status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PacketStatus {
    /// All constituent decisions pass the review gates and can be adjudicated.
    Reviewable,
    /// Blocked on another decision in the dependency graph.
    BlockedOnDecision,
    /// Deferred because normative sources are missing.
    DeferredMissingSource,
    /// An external gate (retrieval/registry authorization) must open first.
    ExternalGateRequired,
}

impl PacketStatus {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            PacketStatus::Reviewable => "REVIEWABLE",
            PacketStatus::BlockedOnDecision => "BLOCKED_ON_DECISION",
            PacketStatus::DeferredMissingSource => "DEFERRED_MISSING_SOURCE",
            PacketStatus::ExternalGateRequired => "EXTERNAL_GATE_REQUIRED",
        }
    }
}

/// One independently adjudicable approval packet.
#[derive(Debug, Clone, Copy)]
pub struct ApprovalPacket {
    /// Stable packet id AP-01..AP-06.
    pub packet_id: &'static str,
    /// Title.
    pub title: &'static str,
    /// Constituent decision ids.
    pub decision_ids: &'static [&'static str],
    /// Recommended candidate ids (never ratified).
    pub recommended_candidates: &'static [&'static str],
    /// Alternative candidate ids.
    pub alternatives: &'static [&'static str],
    /// Source evidence citations.
    pub source_evidence: &'static [&'static str],
    /// Test/oracle evidence.
    pub test_evidence: &'static [&'static str],
    /// Compatibility effect summary.
    pub compatibility_effects: &'static str,
    /// Unresolved blockers.
    pub unresolved_blockers: &'static [&'static str],
    /// Required approval type.
    pub required_approval_type: &'static str,
    /// What approval would permit.
    pub consequences_of_approval: &'static str,
    /// What rejection would mean.
    pub consequences_of_rejection: &'static str,
    /// Implementation tasks unlocked by approval.
    pub subsequent_implementation_tasks: &'static [&'static str],
    /// Packet status.
    pub packet_status: PacketStatus,
}

/// The six approval packets. Every ND belongs to exactly one packet.
pub const APPROVAL_PACKETS: &[ApprovalPacket] = &[
    ApprovalPacket {
        packet_id: "AP-01",
        title: "Plan encoding batch (PlanCore + LockGraph)",
        decision_ids: &["ND-01", "ND-02"],
        recommended_candidates: &["ND-01/C-B", "ND-02/C-B"],
        alternatives: &["ND-01/C-A", "ND-02/C-A"],
        source_evidence: &[
            "v6 §24.1",
            "v6 §24.2",
            "P3 plan.rs/lockgraph.rs",
            "P13 ND-01/ND-02",
        ],
        test_evidence: &[
            "p12_* mutation suite",
            "duplicate_edge_policies_are_observably_distinct",
            "plan_candidates_differ_on_semantic_axes",
        ],
        compatibility_effects: "internal draft artifacts only; no published wire consumer; future compatibility edge at formalization",
        unresolved_blockers: &[
            "AFIDL_NUMBERING authorization",
            "duplicate-edge normative rule (CE-02)",
        ],
        required_approval_type: "AFIDL_NUMBERING",
        consequences_of_approval: "permits numbered plan/edge AFIDL drafts and exact-byte computation; does not itself freeze a golden",
        consequences_of_rejection: "edition-tag layouts remain internal drafts; publish gate stays blocked",
        subsequent_implementation_tasks: &[
            "allocate plan/edge field_no under the authorized batch",
            "compute exact ACE1 bytes and independent recheck",
            "freeze plan/lock golden only after separate GOLDEN_FREEZE authorization",
        ],
        packet_status: PacketStatus::Reviewable,
    },
    ApprovalPacket {
        packet_id: "AP-02",
        title: "Journal schema framework batch (envelope shape + version policy)",
        decision_ids: &["ND-03", "ND-11"],
        recommended_candidates: &["ND-03/C-B", "ND-11/C-A"],
        alternatives: &["ND-03/C-A"],
        source_evidence: &[
            "v6 §22.5",
            "v6 §24.5",
            "P11 §6",
            "P12 AM-1..AM-8",
            "P5 journal.rs",
        ],
        test_evidence: &[
            "envelope_has_exactly_the_15_audited_fields_in_v6_order",
            "candidate_and_committed_authority_do_not_mix",
            "unknown_draft_schema_version_is_rejected",
            "EXP-NEG-VERSION",
        ],
        compatibility_effects: "first envelope publication; internal struct already matches the 15 fields; future compatibility edge",
        unresolved_blockers: &[
            "AFIDL_NUMBERING authorization",
            "version scope ruling (envelope/payload-type/family)",
        ],
        required_approval_type: "AFIDL_NUMBERING",
        consequences_of_approval: "permits two-record candidate/envelope AFIDL drafts and the u32 version rule; no wire deployment",
        consequences_of_rejection: "candidate/envelope boundary stays enforced procedurally only",
        subsequent_implementation_tasks: &[
            "number the two records and the version field",
            "freeze the unknown-version diagnostic mapping",
            "bind historical journal replay to decoded versions",
        ],
        packet_status: PacketStatus::Reviewable,
    },
    ApprovalPacket {
        packet_id: "AP-03",
        title: "Identity and dedupe batch (EventKey + dedupe digest)",
        decision_ids: &["ND-06", "ND-10"],
        recommended_candidates: &["ND-06/C-A"],
        alternatives: &["ND-06/C-B", "ND-10/C-A", "ND-10/C-B", "ND-10/C-C"],
        source_evidence: &[
            "v6 §22.5",
            "v6 §24.1",
            "v6 §24.5",
            "P5 §C",
            "P14 ND-10 domain analysis",
        ],
        test_evidence: &[
            "dedupe_verdict_duplicate_conflict_independent",
            "naive_concat_prefix_admits_collision",
            "tagged_material_is_collision_free",
            "DR-DEDUP-01..03",
            "DR-CONF-01",
        ],
        compatibility_effects: "P5 DedupeInput migrates at formalization; domain reuse vs dedicated domain stays unselected",
        unresolved_blockers: &[
            "ND-10 stays OPEN: prefix grammar or dedicated domain requires a normative ruling",
            "ND-10 hard-blocked on ND-06",
        ],
        required_approval_type: "NORMATIVE_REVIEW + AFIDL_NUMBERING",
        consequences_of_approval: "a partial approval can number the key record (ND-06); ND-10 cannot be closed in the same packet without the domain ruling",
        consequences_of_rejection: "dedupe material stays an internal P5 layout with no production byte claim",
        subsequent_implementation_tasks: &[
            "number the structured key record after ND-06 approval",
            "adjudicate the ND-10 domain question with the CE-06 evidence",
            "extend the independent oracle once a prefix/domain ruling exists",
        ],
        packet_status: PacketStatus::BlockedOnDecision,
    },
    ApprovalPacket {
        packet_id: "AP-04",
        title: "Formal payload digest",
        decision_ids: &["ND-09"],
        recommended_candidates: &["ND-09/C-A"],
        alternatives: &[],
        source_evidence: &["v6 §24.1", "P5 §C", "P11 §8", "DIGEST_MIGRATION_INVENTORY"],
        test_evidence: &[
            "unregistered_digest_domain_in_a_plan_draft_is_rejected",
            "internal_digest_skipping_migration_is_rejected",
        ],
        compatibility_effects: "versioned migration from internal SHA-256 with no silent replacement; future compatibility edge",
        unresolved_blockers: &[
            "ND-04 payload schema not normative",
            "upcaster artifact TODO-ARTIFACT-006",
        ],
        required_approval_type: "AFIDL_NUMBERING + compatibility edge",
        consequences_of_approval: "nothing executable until ND-04 closes; approval records the target formula only",
        consequences_of_rejection: "internal bare SHA-256 remains explicitly non-normative",
        subsequent_implementation_tasks: &[
            "wait for AP-05/ND-04 unblock",
            "build the versioned upcaster",
            "independently recheck exact digest vectors",
        ],
        packet_status: PacketStatus::BlockedOnDecision,
    },
    ApprovalPacket {
        packet_id: "AP-05",
        title: "Missing-source deferral batch",
        decision_ids: &["ND-04", "ND-05", "ND-07", "ND-08"],
        recommended_candidates: &[],
        alternatives: &[
            "ND-04/C-A",
            "ND-05/C-A",
            "ND-05/C-B",
            "ND-07/C-A",
            "ND-07/C-B",
            "ND-08/C-A",
            "ND-08/C-B",
        ],
        source_evidence: &[
            "v6 §22.5",
            "v6 §24.4",
            "v6 §24.5",
            "v6 §24.21",
            "P11 §7",
            "P12 §D/§E",
        ],
        test_evidence: &[
            "payload_drafts_match_the_frozen_22_family_exactly",
            "event_id_event_key_journal_seq_are_distinct_roles",
            "logical_time_and_committed_at_stay_unspecified_evidence",
        ],
        compatibility_effects: "no normative change; candidates remain experimental and blocked-missing-source",
        unresolved_blockers: &[
            "failure vocabulary for TaskAttemptOutcome",
            "MigrationApplied epoch/rationale fields",
            "event-id derivation rule after envelope shape",
            "logical_time clock semantics",
            "committed_at boundary (ND-08 hard-blocked on ND-07)",
        ],
        required_approval_type: "NORMATIVE_REVIEW after source retrieval",
        consequences_of_approval: "not approvable in P14: the packet documents the exact evidence needed to unblock",
        consequences_of_rejection: "status quo; zero field closure, zero machine registration",
        subsequent_implementation_tasks: &[
            "retrieve/author the missing normative sources",
            "re-run the review gates once sources exist",
            "promote candidates only through the legal state transitions",
        ],
        packet_status: PacketStatus::DeferredMissingSource,
    },
    ApprovalPacket {
        packet_id: "AP-06",
        title: "NAMING-1 wire alias question",
        decision_ids: &["ND-12"],
        recommended_candidates: &["ND-12/C-A"],
        alternatives: &["ND-12/C-B"],
        source_evidence: &["v6 §24.5", "P2 §C", "P10 KNOWN_CONFLICTS", "P11 §7.2"],
        test_evidence: &[
            "alias_marked_as_wire_authorized_is_rejected",
            "naming1_remains_open_and_explicit",
        ],
        compatibility_effects: "mapping-only changes nothing; the alias alternative needs a future compatibility manifest",
        unresolved_blockers: &[
            "NORMATIVE_RETRIEVAL",
            "TODO-ARTIFACT-006 compatibility manifest",
        ],
        required_approval_type: "NORMATIVE_RETRIEVAL then COMPATIBILITY approval",
        consequences_of_approval: "mapping-only approval closes nothing new; alias approval is impossible before the external gates",
        consequences_of_rejection: "seven mappings stay documentation; wire_alias_authorized stays false",
        subsequent_implementation_tasks: &[
            "complete normative retrieval",
            "author the compatibility manifest",
            "reopen with versioned alias acceptance semantics",
        ],
        packet_status: PacketStatus::ExternalGateRequired,
    },
];

// ---------------------------------------------------------------------------
// Independent decision-review oracle runner (task §9)
// ---------------------------------------------------------------------------

/// One executed decision-review oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionOracleVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matched the independent Python expected.
    pub passed: bool,
    /// Failure detail (empty on pass).
    pub detail: String,
    /// Whether this is a negative (error) case.
    pub negative: bool,
}

const REVIEW_ORACLE_RELATIVE: &str =
    "docs/implementation/drafts/runtime-decision-review/decision-counterexamples.draft.json";

/// Loads and executes the independently generated decision-review oracle.
///
/// # Errors
/// Corpus read/parse/provenance failures as [`AdjudicationError`] (ADV-014).
pub fn run_decision_review_oracle(
    root: &std::path::Path,
) -> Result<Vec<DecisionOracleVerdict>, AdjudicationError> {
    let path = root.join(REVIEW_ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        AdjudicationError::DraftExpectedImpersonatingGolden {
            detail: format!("{REVIEW_ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value = serde_json::from_str(&text).map_err(|error| {
        AdjudicationError::DraftExpectedImpersonatingGolden {
            detail: format!("parse: {error}"),
        }
    })?;

    // Provenance gate: independent Python generator, draft markers only.
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(AdjudicationError::DraftExpectedImpersonatingGolden {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(AdjudicationError::DraftExpectedImpersonatingGolden {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(AdjudicationError::DraftExpectedImpersonatingGolden {
            detail: "draft corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("decision-review-oracle.py")
    {
        return Err(AdjudicationError::DraftExpectedImpersonatingGolden {
            detail: "generator provenance must be the independent Python decision-review tool"
                .to_string(),
        });
    }

    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(AdjudicationError::DraftExpectedImpersonatingGolden {
            detail: "cases array missing".to_string(),
        })?;

    let mut verdicts = Vec::new();
    for case in cases {
        let case_id = case
            .get("case_id")
            .and_then(|value| value.as_str())
            .unwrap_or("<unknown>")
            .to_string();
        let case_type = case
            .get("case_type")
            .and_then(|value| value.as_str())
            .unwrap_or("<unknown>");
        if case
            .pointer("/provenance/freeze_eligibility")
            .and_then(|value| value.as_str())
            != Some("BLOCKED")
        {
            return Err(AdjudicationError::DraftExpectedImpersonatingGolden {
                detail: format!("{case_id}: freeze eligibility must stay BLOCKED"),
            });
        }

        let verdict = match case_type {
            "ace1" => run_ace1_case(case, &case_id),
            "dedupe" => run_dedupe_case(case, &case_id),
            "concat" => run_concat_case(case, &case_id),
            "identity" => run_identity_case(case, &case_id),
            "edge" => run_edge_case(case, &case_id),
            other => DecisionOracleVerdict {
                case_id: case_id.clone(),
                passed: false,
                detail: format!("unknown case_type {other}"),
                negative: false,
            },
        };
        verdicts.push(verdict);
    }

    // Prefix-separation HashV1 probe: independent hashlib expected vs the
    // frozen Rust primitive over the same prefixed materials.
    if let Some(probe) = corpus.get("hashv1_prefix_probe") {
        let domain_name = probe["domain"].as_str().unwrap_or_default();
        let domain = af_core::DigestDomain::from_registry_name(domain_name).map_err(|error| {
            AdjudicationError::DomainConfusion {
                detail: format!("prefix probe domain: {error:?}"),
            }
        })?;
        let payload = decode_hex(probe["payload_hex"].as_str().unwrap_or_default()).ok_or(
            AdjudicationError::DomainConfusion {
                detail: "prefix probe payload hex invalid".to_string(),
            },
        )?;
        for (key, prefix_hex) in [("prefix_a_hex", "a"), ("prefix_b_hex", "b")] {
            let prefix = decode_hex(probe[key].as_str().unwrap_or_default()).ok_or(
                AdjudicationError::DomainConfusion {
                    detail: format!("{key} hex invalid"),
                },
            )?;
            let mut material = prefix;
            material.extend_from_slice(&payload);
            let actual = HexBuffer::from_bytes(&af_core::hash_v1(domain, &material)).0;
            let expected = probe["expected"][prefix_hex].as_str().unwrap_or_default();
            verdicts.push(DecisionOracleVerdict {
                case_id: format!("DR-HASH-{}", prefix_hex.to_uppercase()),
                passed: actual == expected,
                detail: if actual == expected {
                    String::new()
                } else {
                    format!("Rust {actual} != Python {expected}")
                },
                negative: false,
            });
        }
    }

    Ok(verdicts)
}

fn run_ace1_case(case: &serde_json::Value, case_id: &str) -> DecisionOracleVerdict {
    use crate::runtime_preflight::{ExperimentalDraftShape, encode_experimental};
    let shape: ExperimentalDraftShape = match serde_json::from_value(case["shape"].clone()) {
        Ok(shape) => shape,
        Err(error) => {
            return DecisionOracleVerdict {
                case_id: case_id.to_string(),
                passed: false,
                detail: format!("shape parse: {error}"),
                negative: false,
            };
        }
    };
    let negative = case
        .get("expected_error")
        .and_then(|value| value.as_str())
        .is_some();
    if negative {
        let expected_error = case["expected_error"].as_str().unwrap_or_default();
        match encode_experimental(&shape) {
            Err(error) => {
                let matches = match expected_error {
                    "DRAFT_VERSION_MISMATCH" => error.code() == "EPV-005",
                    "DUPLICATE_FIELD" => error.code() == "EPV-004",
                    "non-primitive/unknown shape token" => error.code() == "EPV-003",
                    "leading zero" => error.code() == "EPV-009",
                    _ => false,
                };
                DecisionOracleVerdict {
                    case_id: case_id.to_string(),
                    passed: matches,
                    detail: if matches {
                        String::new()
                    } else {
                        format!("expected {expected_error}, got {}", error.code())
                    },
                    negative: true,
                }
            }
            Ok(_) => DecisionOracleVerdict {
                case_id: case_id.to_string(),
                passed: false,
                detail: "negative case encoded successfully".to_string(),
                negative: true,
            },
        }
    } else {
        let expected = case["expected_ace1_utf8"].as_str().unwrap_or_default();
        match encode_experimental(&shape) {
            Ok(actual) => {
                let actual_text = String::from_utf8(actual.bytes).unwrap_or_default();
                DecisionOracleVerdict {
                    case_id: case_id.to_string(),
                    passed: actual_text == expected,
                    detail: if actual_text == expected {
                        String::new()
                    } else {
                        format!("Rust {actual_text} != Python {expected}")
                    },
                    negative: false,
                }
            }
            Err(error) => DecisionOracleVerdict {
                case_id: case_id.to_string(),
                passed: false,
                detail: format!("unexpected failure: {error:?}"),
                negative: false,
            },
        }
    }
}

fn run_dedupe_case(case: &serde_json::Value, case_id: &str) -> DecisionOracleVerdict {
    let same_key = case["inputs"]["same_key"].as_bool().unwrap_or(false);
    let material_equal = case["inputs"]["material_equal"].as_bool().unwrap_or(false);
    let expected = case["expected_verdict"].as_str().unwrap_or_default();
    let actual = dedupe_verdict(same_key, material_equal).as_str();
    DecisionOracleVerdict {
        case_id: case_id.to_string(),
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("Rust {actual} != Python {expected}")
        },
        negative: false,
    }
}

fn run_concat_case(case: &serde_json::Value, case_id: &str) -> DecisionOracleVerdict {
    let expected = case["expected_verdict"].as_str().unwrap_or_default();
    let (naive_collides, tagged_distinct) = concat_collision_demo();
    let actual = match expected {
        "CONCAT_COLLISION" => naive_collides,
        "TAGGED_DISTINCT" => tagged_distinct,
        _ => false,
    };
    DecisionOracleVerdict {
        case_id: case_id.to_string(),
        passed: actual,
        detail: if actual {
            String::new()
        } else {
            format!("expected {expected} not reproduced")
        },
        negative: false,
    }
}

fn run_identity_case(case: &serde_json::Value, case_id: &str) -> DecisionOracleVerdict {
    let parse_slot = |token: &str| match token {
        "EVENT_KEY" => IdentitySlot::EventKey,
        "JOURNAL_SEQ" => IdentitySlot::JournalSeq,
        _ => IdentitySlot::EventId,
    };
    let claimed = parse_slot(case["inputs"]["claimed"].as_str().unwrap_or_default());
    let actual_slot = parse_slot(case["inputs"]["actual"].as_str().unwrap_or_default());
    let expected_error = case["expected_error"].as_str();
    match (identity_slot_guard(claimed, actual_slot), expected_error) {
        (Ok(()), None) => DecisionOracleVerdict {
            case_id: case_id.to_string(),
            passed: true,
            detail: String::new(),
            negative: false,
        },
        (Err(error), Some(code)) => DecisionOracleVerdict {
            case_id: case_id.to_string(),
            passed: error.code() == code,
            detail: if error.code() == code {
                String::new()
            } else {
                format!("expected {code}, got {}", error.code())
            },
            negative: true,
        },
        (Err(error), None) => DecisionOracleVerdict {
            case_id: case_id.to_string(),
            passed: false,
            detail: format!("unexpected error: {error:?}"),
            negative: false,
        },
        (Ok(()), Some(code)) => DecisionOracleVerdict {
            case_id: case_id.to_string(),
            passed: false,
            detail: format!("expected {code} but guard accepted"),
            negative: true,
        },
    }
}

fn run_edge_case(case: &serde_json::Value, case_id: &str) -> DecisionOracleVerdict {
    let outcomes = duplicate_edge_policy_outcomes();
    let expected_normalized = case["expected_normalized_count"].as_u64().unwrap_or(0);
    let expected_preserved = case["expected_preserved_count"].as_u64().unwrap_or(0);
    let expected_distinct = case["expected_observably_distinct"]
        .as_bool()
        .unwrap_or(false);
    let passed = outcomes.normalized_count as u64 == expected_normalized
        && outcomes.preserved_count as u64 == expected_preserved
        && outcomes.observably_distinct == expected_distinct;
    DecisionOracleVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: if passed {
            String::new()
        } else {
            format!(
                "normalized {}/preserved {}/distinct {} vs expected {}/{}/{}",
                outcomes.normalized_count,
                outcomes.preserved_count,
                outcomes.observably_distinct,
                expected_normalized,
                expected_preserved,
                expected_distinct
            )
        },
        negative: false,
    }
}

fn decode_hex(input: &str) -> Option<Vec<u8>> {
    if input.len() % 2 != 0 {
        return None;
    }
    (0..input.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&input[index..index + 2], 16).ok())
        .collect()
}

// ---------------------------------------------------------------------------
// Master validator (task §13, ADV-001..ADV-015)
// ---------------------------------------------------------------------------

/// Returns the blocking prerequisite decisions of `decision_id` that are not
/// yet in a reviewable/approval-required state.
#[must_use]
pub fn unresolved_blocking_dependencies(
    decision_id: &str,
    context: &ValidationContext,
) -> Vec<String> {
    DECISION_DEPENDENCY_EDGES
        .iter()
        .filter(|edge| edge.from == decision_id && edge.blocking)
        .map(|edge| edge.to)
        .filter(|prerequisite| {
            let state = decision_review_state(prerequisite, context);
            !matches!(
                state,
                ReviewState::Reviewable | ReviewState::ApprovalRequired
            )
        })
        .map(str::to_string)
        .collect()
}

/// Formal exact-byte encoding is only claimable when the decision itself is
/// in a reviewable/approval state, every blocking dependency is resolved and
/// every review gate passes.
///
/// # Errors
/// ADV-007 when the decision cannot support a formal encoding claim.
pub fn formal_encoding_readiness(
    decision_id: &str,
    context: &ValidationContext,
) -> Result<(), AdjudicationError> {
    let own_state = decision_review_state(decision_id, context);
    if !matches!(
        own_state,
        ReviewState::Reviewable | ReviewState::ApprovalRequired
    ) {
        return Err(AdjudicationError::FormalEncodingClaimedWhileBlocked {
            decision_id: format!("{decision_id} own state is {}", own_state.as_str()),
        });
    }
    let unresolved = unresolved_blocking_dependencies(decision_id, context);
    if !unresolved.is_empty() {
        return Err(AdjudicationError::FormalEncodingClaimedWhileBlocked {
            decision_id: format!("{decision_id} blocked by {unresolved:?}"),
        });
    }
    if !review_gate_failures(decision_id, context).is_empty() {
        return Err(AdjudicationError::FormalEncodingClaimedWhileBlocked {
            decision_id: format!("{decision_id} review gates not satisfied"),
        });
    }
    Ok(())
}

/// G1 predicate: a candidate is source-grounded or explicitly a design option.
#[must_use]
pub fn source_or_design_option(candidate: &AdjudicationCandidate) -> bool {
    !candidate.normative_sources.is_empty() || candidate.design_option
}

/// ADV-011 predicate: a present-tense production change is overstated when an
/// assessment claims wire/ABI/golden/history effects while no consumer exists.
#[must_use]
pub fn overstates_production_change(assessment: &CompatibilityAssessment) -> bool {
    assessment.formal_wire_encoding_change
        || assessment.published_abi_change
        || assessment.golden_corpus_change
        || assessment.historical_recovery_change
}

/// ADV-012 predicate: every mandatory packet field is populated.
#[must_use]
pub fn packet_is_complete(packet: &ApprovalPacket) -> bool {
    !packet.decision_ids.is_empty()
        && !packet.required_approval_type.trim().is_empty()
        && !packet.consequences_of_approval.trim().is_empty()
        && !packet.consequences_of_rejection.trim().is_empty()
        && !packet.source_evidence.is_empty()
        && !packet.test_evidence.is_empty()
}

/// Validates the full P14 adjudication layer.
#[must_use]
pub fn validate_adjudication(context: &ValidationContext) -> Vec<AdjudicationError> {
    let mut errors = Vec::new();

    // ADV-001/002/004: candidate inventory integrity.
    let mut candidate_ids: BTreeSet<&str> = BTreeSet::new();
    for candidate in ADJUDICATION_CANDIDATES {
        if !candidate_ids.insert(candidate.candidate_id) {
            errors.push(AdjudicationError::DuplicateCandidateId {
                candidate_id: candidate.candidate_id.to_string(),
            });
        }
        if candidate.normative_sources.is_empty() && !candidate.design_option {
            errors.push(AdjudicationError::MissingNormativeSource {
                candidate_id: candidate.candidate_id.to_string(),
            });
        }
        if candidate.authority == DecisionAuthority::Ratified {
            errors.push(AdjudicationError::IllegalRatifiedState {
                detail: format!("{} is marked RATIFIED", candidate.candidate_id),
            });
        }
    }

    // ADV-003: every multi-candidate decision has an executed comparison.
    let mut decisions_with_multiple: BTreeSet<&str> = BTreeSet::new();
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for candidate in ADJUDICATION_CANDIDATES {
        *counts.entry(candidate.decision_id).or_default() += 1;
    }
    for (decision_id, count) in counts {
        if count > 1 {
            decisions_with_multiple.insert(decision_id);
        }
    }
    let all_comparisons = comparisons();
    let compared: BTreeSet<&str> = all_comparisons
        .iter()
        .map(|comparison| comparison.decision_id.as_str())
        .collect();
    for decision_id in decisions_with_multiple {
        if !compared.contains(decision_id)
            || !all_comparisons.iter().any(|comparison| {
                comparison.decision_id == decision_id && !comparison.differences.is_empty()
            })
        {
            errors.push(AdjudicationError::UnanalyzedCandidateDifference {
                decision_id: decision_id.to_string(),
            });
        }
    }

    // ADV-005: status audit matches the embedded dossier projection.
    for entry in STATUS_AUDIT {
        let dossier = NORMATIVE_DECISIONS
            .iter()
            .find(|decision| decision.decision_id == entry.decision_id)
            .expect("audit row maps to a dossier entry");
        let mapped = map_p13_status(dossier.status);
        if mapped != entry.reconciled {
            errors.push(AdjudicationError::StatusProjectionMismatch {
                decision_id: entry.decision_id.to_string(),
                detail: format!(
                    "dossier maps to {} but audit reconciles {}",
                    mapped.as_str(),
                    entry.reconciled.as_str()
                ),
            });
        }
        if entry.discrepancy && entry.resolution_note.trim().is_empty() {
            errors.push(AdjudicationError::StatusProjectionMismatch {
                decision_id: entry.decision_id.to_string(),
                detail: "discrepancy without resolution note".to_string(),
            });
        }
    }

    // ADV-006: dependency graph acyclic.
    if let Some(cycle) = dependency_cycle() {
        errors.push(AdjudicationError::DecisionDependencyCycle { detail: cycle });
    }

    // ADV-009: time-field semantics must stay missing-source; an
    // implementation guess may not be promoted to a reviewable state.
    for decision_id in ["ND-07", "ND-08"] {
        let state = decision_review_state(decision_id, context);
        if state != ReviewState::BlockedMissingSource {
            errors.push(AdjudicationError::TimeSemanticsGuessed {
                field_name: if decision_id == "ND-07" {
                    "logical_time"
                } else {
                    "committed_at"
                }
                .to_string(),
            });
        }
    }

    // ADV-010: NAMING-1 aliases never enter the wire.
    for alias in NAMING_ALIASES {
        if alias.wire_alias_authorized {
            errors.push(AdjudicationError::UnauthorizedWireAlias {
                alias: alias.prose_name.to_string(),
            });
        }
    }

    // ADV-008: no candidate may treat a 15th domain as available, and the
    // frozen domain table stays at 14 entries.
    if af_core::DigestDomain::ALL.len() != 14 {
        errors.push(AdjudicationError::DomainConfusion {
            detail: "frozen digest domain table changed size".to_string(),
        });
    }
    if af_core::DigestDomain::from_registry_name("dedupe-material").is_ok() {
        errors.push(AdjudicationError::DomainConfusion {
            detail: "an unregistered dedupe domain resolved successfully".to_string(),
        });
    }
    // CE-03 boundary: the allowed candidate set excludes every assigned field.
    if let Err(error) = verify_candidate_material_boundary(CANDIDATE_ALLOWED_MATERIAL) {
        errors.push(error);
    }
    for forbidden in FORBIDDEN_CANDIDATE_FIELDS {
        if CANDIDATE_ALLOWED_MATERIAL.contains(forbidden) {
            errors.push(AdjudicationError::DomainConfusion {
                detail: format!("candidate allowed set leaks assigned field {forbidden}"),
            });
        }
    }

    // ADV-011: compatibility proof completeness and no overstated migration.
    for candidate in ADJUDICATION_CANDIDATES {
        let Some(assessment) = COMPATIBILITY_ASSESSMENTS
            .iter()
            .find(|assessment| assessment.candidate_id == candidate.candidate_id)
        else {
            errors.push(AdjudicationError::MissingCompatibilityProof {
                candidate_id: candidate.candidate_id.to_string(),
            });
            continue;
        };
        // Nothing is published: these four must be false for every candidate.
        if overstates_production_change(assessment) {
            errors.push(AdjudicationError::MissingCompatibilityProof {
                candidate_id: format!(
                    "{} overstates a present-tense production change",
                    candidate.candidate_id
                ),
            });
        }
    }

    // ADV-012: packet completeness and the one-packet-per-decision rule.
    let mut packet_membership: BTreeMap<&str, usize> = BTreeMap::new();
    let known_candidates: BTreeSet<&str> = candidate_ids;
    for packet in APPROVAL_PACKETS {
        if packet.decision_ids.is_empty()
            || packet.required_approval_type.trim().is_empty()
            || packet.consequences_of_approval.trim().is_empty()
            || packet.consequences_of_rejection.trim().is_empty()
        {
            errors.push(AdjudicationError::IncompleteApprovalPacket {
                packet_id: packet.packet_id.to_string(),
                detail: "mandatory packet field is empty".to_string(),
            });
        }
        for decision_id in packet.decision_ids {
            *packet_membership.entry(decision_id).or_default() += 1;
        }
        for candidate_id in packet
            .recommended_candidates
            .iter()
            .chain(packet.alternatives.iter())
        {
            if !known_candidates.contains(candidate_id) {
                errors.push(AdjudicationError::IncompleteApprovalPacket {
                    packet_id: packet.packet_id.to_string(),
                    detail: format!("unknown candidate {candidate_id}"),
                });
            }
        }
        if packet.packet_status == PacketStatus::Reviewable
            && packet.decision_ids.iter().any(|decision_id| {
                matches!(
                    decision_review_state(decision_id, context),
                    ReviewState::BlockedMissingSource | ReviewState::Open
                )
            })
        {
            errors.push(AdjudicationError::IncompleteApprovalPacket {
                packet_id: packet.packet_id.to_string(),
                detail: "REVIEWABLE packet contains an unresolved decision".to_string(),
            });
        }
    }
    for dossier in NORMATIVE_DECISIONS {
        if packet_membership
            .get(dossier.decision_id)
            .copied()
            .unwrap_or(0)
            != 1
        {
            errors.push(AdjudicationError::IncompleteApprovalPacket {
                packet_id: dossier.decision_id.to_string(),
                detail: "each decision must belong to exactly one packet".to_string(),
            });
        }
    }

    // ADV-013: the draft families remain unregistered.
    if context
        .registered_specifications
        .contains(PLAN_FAMILY_PROPOSAL)
        || context
            .registered_specifications
            .contains(JOURNAL_FAMILY_PROPOSAL)
    {
        errors.push(AdjudicationError::UnauthorizedRegistryMutation {
            detail: "runtime draft family appears in the registered set".to_string(),
        });
    }

    errors
}

/// Verifies the release/publish gates remain closed.
///
/// # Errors
/// ADV-015 if any gate reports open while blockers remain.
pub fn verify_release_gate(
    root: &std::path::Path,
    context: &ValidationContext,
) -> Result<(), AdjudicationError> {
    let summary = crate::runtime_readiness::ReadinessSummary::evaluate(
        crate::runtime_contracts::CONTRACT_INVENTORY,
        context,
    );
    if summary.aggregate != crate::runtime_readiness::MaturityLevel::ReleaseBlocked {
        return Err(AdjudicationError::ReleaseGateOpened {
            detail: format!("readiness aggregate is {}", summary.aggregate.as_str()),
        });
    }
    if summary.count(crate::runtime_readiness::MaturityLevel::MachineRegistered) != 0 {
        return Err(AdjudicationError::ReleaseGateOpened {
            detail: "machine-registered contract count is non-zero".to_string(),
        });
    }
    let closure = crate::runtime_closure::closure_counts();
    if closure
        .get(&crate::runtime_closure::FieldClosureState::FieldClosed)
        .copied()
        .unwrap_or(0)
        != 0
    {
        return Err(AdjudicationError::ReleaseGateOpened {
            detail: "FIELD_CLOSED count changed without normative approval".to_string(),
        });
    }
    crate::runtime_readiness::verify_publish_gate_source(root).map_err(|error| {
        AdjudicationError::ReleaseGateOpened {
            detail: format!("P3 publish gate: {error:?}"),
        }
    })
}

// ---------------------------------------------------------------------------
// Projections
// ---------------------------------------------------------------------------

const COMPARISON_SCHEMA: &str = "agentflow.internal.runtime-decision-comparison/1-draft";
const PACKETS_SCHEMA: &str = "agentflow.internal.runtime-approval-packets/1-draft";
const DEPENDENCY_SCHEMA: &str = "agentflow.internal.runtime-approval-dependency/1-draft";

/// Schema marker for tests and the committed file.
#[must_use]
pub fn comparison_schema() -> &'static str {
    COMPARISON_SCHEMA
}
/// Schema marker for tests and the committed file.
#[must_use]
pub fn packets_schema() -> &'static str {
    PACKETS_SCHEMA
}
/// Schema marker for tests and the committed file.
#[must_use]
pub fn dependency_schema() -> &'static str {
    DEPENDENCY_SCHEMA
}

fn executability_json(value: &Executability) -> serde_json::Value {
    match value {
        Executability::NotExecutableMissingSchema { missing } => serde_json::json!({
            "status": value.as_str(),
            "missing_inputs": missing,
        }),
        other => serde_json::json!({ "status": other.as_str() }),
    }
}

fn profile_json(profile: &ShapeProfile) -> serde_json::Value {
    serde_json::json!({
        "record_shape": profile.record_shape.as_str(),
        "variant_shape": profile.variant_shape.as_str(),
        "field_type_policy": profile.field_type_policy.as_str(),
        "requiredness": profile.requiredness.as_str(),
        "ordering": profile.ordering.as_str(),
        "version_encoding": profile.version_encoding.as_str(),
        "identity_material": profile.identity_material,
        "digest_material": profile.digest_material,
        "replay": profile.replay.as_str(),
        "upcaster": profile.upcaster.as_str(),
        "unknown_field": profile.unknown_field.as_str(),
    })
}

/// Renders the candidate comparison projection.
#[must_use]
pub fn comparison_json(context: &ValidationContext) -> String {
    let audit: Vec<serde_json::Value> = STATUS_AUDIT
        .iter()
        .map(|entry| {
            serde_json::json!({
                "decision_id": entry.decision_id,
                "draft_json_status": entry.draft_json_status,
                "p13_report_status": entry.p13_report_status,
                "reconciled_state": entry.reconciled.as_str(),
                "discrepancy": entry.discrepancy,
                "resolution_note": entry.resolution_note,
            })
        })
        .collect();

    let candidates: Vec<serde_json::Value> = ADJUDICATION_CANDIDATES
        .iter()
        .map(|candidate| {
            serde_json::json!({
                "candidate_id": candidate.candidate_id,
                "decision_id": candidate.decision_id,
                "label": candidate.label,
                "authority": candidate.authority.as_str(),
                "design_option": candidate.design_option,
                "normative_sources": candidate.normative_sources,
                "proposed_machine_shape": candidate.proposed_machine_shape,
                "assumptions": candidate.assumptions,
                "profile": profile_json(&candidate.profile),
                "byte_consequences": candidate.byte_consequences,
                "identity_digest_consequences": candidate.identity_digest_consequences,
                "replay_consequences": candidate.replay_consequences,
                "compatibility_consequences": candidate.compatibility_consequences,
                "security_consequences": candidate.security_consequences,
                "required_dependencies": candidate.required_dependencies,
                "counterexamples": candidate.counterexamples,
                "test_evidence": candidate.test_evidence,
                "missing_evidence": candidate.missing_evidence,
                "approval_required": candidate.approval_required,
                "executability": executability_json(&candidate.executability),
            })
        })
        .collect();

    let review_states: Vec<serde_json::Value> = NORMATIVE_DECISIONS
        .iter()
        .map(|decision| {
            let state = decision_review_state(decision.decision_id, context);
            let gate_failures: Vec<serde_json::Value> = review_gate_failures(
                decision.decision_id,
                context,
            )
            .iter()
            .map(|(gate, detail)| serde_json::json!({ "gate": gate.as_str(), "detail": detail }))
            .collect();
            serde_json::json!({
                "decision_id": decision.decision_id,
                "p13_status": decision.status.as_str(),
                "review_state": state.as_str(),
                "gate_failures": gate_failures,
                "blocking_dependencies": unresolved_blocking_dependencies(
                    decision.decision_id, context
                ),
            })
        })
        .collect();

    let edge_outcomes = duplicate_edge_policy_outcomes();
    let prefix_probe = prefix_separation_probe();
    let (naive_collides, tagged_distinct) = concat_collision_demo();

    let projection = serde_json::json!({
        "schema": COMPARISON_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "experimental_version": EXPERIMENTAL_DRAFT_VERSION,
        "authority_levels": [
            DecisionAuthority::ImplementationObserved.as_str(),
            DecisionAuthority::ExperimentalCandidate.as_str(),
            DecisionAuthority::RecommendedForApproval.as_str(),
            DecisionAuthority::SourceDerivedConstraint.as_str(),
            DecisionAuthority::FrozenNormativeConstraint.as_str(),
            DecisionAuthority::Ratified.as_str(),
        ],
        "ratified_decisions": 0,
        "status_audit": audit,
        "candidate_count": ADJUDICATION_CANDIDATES.len(),
        "candidates": candidates,
        "comparisons": comparisons(),
        "review_states": review_states,
        "dedupe_domain_analysis": DEDUPE_DOMAIN_ANALYSIS.iter().map(|row| {
            serde_json::json!({
                "question": row.question,
                "finding": row.finding,
                "conclusion": row.conclusion.as_str(),
            })
        }).collect::<Vec<_>>(),
        "counterexamples": COUNTEREXAMPLES.iter().map(|ce| {
            serde_json::json!({
                "case_id": ce.case_id,
                "required_comparison": ce.required_comparison,
                "title": ce.title,
                "executability": executability_json(&ce.executability),
                "mechanism": ce.mechanism,
                "oracle_cases": ce.oracle_cases,
                "related_test": ce.related_test,
            })
        }).collect::<Vec<_>>(),
        "executable_probes": {
            "duplicate_edge_policy": {
                "reject_outcome": edge_outcomes.reject_outcome,
                "normalized_count": edge_outcomes.normalized_count,
                "preserved_count": edge_outcomes.preserved_count,
                "observably_distinct": edge_outcomes.observably_distinct,
            },
            "concat_collision": {
                "naive_concat_collides": naive_collides,
                "tagged_material_distinct": tagged_distinct,
            },
            "prefix_separation": prefix_probe,
        },
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("comparison projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the approval packet projection with compatibility proofs.
#[must_use]
pub fn packets_json() -> String {
    let assessments: Vec<serde_json::Value> = COMPATIBILITY_ASSESSMENTS
        .iter()
        .map(|assessment| {
            serde_json::json!({
                "candidate_id": assessment.candidate_id,
                "internal_draft_artifact_change": assessment.internal_draft_artifact_change,
                "formal_wire_encoding_change": assessment.formal_wire_encoding_change,
                "semantic_identity_change": assessment.semantic_identity_change,
                "replay_semantics_change": assessment.replay_semantics_change,
                "historical_recovery_change": assessment.historical_recovery_change,
                "published_abi_change": assessment.published_abi_change,
                "golden_corpus_change": assessment.golden_corpus_change,
                "upcaster_need": assessment.upcaster_need.as_str(),
                "note": assessment.note,
            })
        })
        .collect();

    let packets: Vec<serde_json::Value> = APPROVAL_PACKETS
        .iter()
        .map(|packet| {
            serde_json::json!({
                "packet_id": packet.packet_id,
                "title": packet.title,
                "decision_ids": packet.decision_ids,
                "recommended_candidates": packet.recommended_candidates,
                "alternatives": packet.alternatives,
                "source_evidence": packet.source_evidence,
                "test_evidence": packet.test_evidence,
                "compatibility_effects": packet.compatibility_effects,
                "unresolved_blockers": packet.unresolved_blockers,
                "required_approval_type": packet.required_approval_type,
                "consequences_of_approval": packet.consequences_of_approval,
                "consequences_of_rejection": packet.consequences_of_rejection,
                "subsequent_implementation_tasks": packet.subsequent_implementation_tasks,
                "packet_status": packet.packet_status.as_str(),
                "ratified": false,
            })
        })
        .collect();

    let projection = serde_json::json!({
        "schema": PACKETS_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "consumer_facts": CONSUMER_FACTS,
        "packet_count": APPROVAL_PACKETS.len(),
        "packets": packets,
        "compatibility_assessments": assessments,
        "ratified_packets": 0,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("packets projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the approval dependency graph projection.
#[must_use]
pub fn dependency_json() -> String {
    let edges: Vec<serde_json::Value> = DECISION_DEPENDENCY_EDGES
        .iter()
        .map(|edge| {
            serde_json::json!({
                "from": edge.from,
                "to": edge.to,
                "reason": edge.reason,
                "blocking": edge.blocking,
            })
        })
        .collect();
    let splittability: Vec<serde_json::Value> = BATCH_SPLITTABILITY
        .iter()
        .map(|row| {
            serde_json::json!({
                "question": row.question,
                "items": row.items,
                "verdict": row.verdict.as_str(),
                "basis": row.basis,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": DEPENDENCY_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "edges": edges,
        "dependency_cycle": dependency_cycle(),
        "splittability": splittability,
        "external_gates": [
            "AFIDL_NUMBERING",
            "GOLDEN_FREEZE",
            "NORMATIVE_RETRIEVAL",
            "domain-registry-authorization",
            "TODO-ARTIFACT-006",
        ],
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("dependency projection serializes");
    rendered.push('\n');
    rendered
}
