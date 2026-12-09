//! P13 canonical payload encoding preflight.
//!
//! Splits the P12 C10/C11 blockers into machine-checkable sub-issues,
//! records per-field encoding participation, and provides an executable
//! **experimental** draft encoder built on frozen ACE1 primitives.
//!
//! # Status: EXPERIMENTAL_BYTES / NOT_NORMATIVE_EXPECTED /
//! NOT_WIRE_COMPATIBLE / NOT_GOLDEN_FROZEN
//!
//! An executable draft encoding is never a normative canonical encoding.
//! Incomplete shapes fail closed with [`PreflightError::DraftEncodingBlocked`];
//! placeholders, `Any`, default nulls, field deletion and Debug-format
//! encoding are all forbidden as completeness substitutes.

use crate::runtime_closure::{ENVELOPE_CLOSURE, PLAN_MATERIAL_CLOSURE, evaluate_closure};
use crate::runtime_drafts::{
    ENVELOPE_FIELD_DRAFTS, EVENT_PAYLOAD_DRAFTS, JOURNAL_FAMILY_PROPOSAL, PLAN_FAMILY_PROPOSAL,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

// ---------------------------------------------------------------------------
// C10/C11 sub-issue taxonomy (P13 task §3.1)
// ---------------------------------------------------------------------------

/// The eight C10 (canonical encoding) sub-issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum C10SubIssue {
    /// Machine type undecided.
    MachineType,
    /// Record shape undecided.
    RecordShape,
    /// Variant tag/case undecided.
    VariantTagCase,
    /// Optional/null/missing distinction undecided.
    OptionalNullMissing,
    /// Collection ordering undecided.
    CollectionOrdering,
    /// Canonical byte encoding undecided.
    CanonicalByteEncoding,
    /// Version tag undecided.
    VersionTag,
    /// Unknown-field policy undecided.
    UnknownFieldPolicy,
}

impl C10SubIssue {
    /// Stable sub-issue id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            C10SubIssue::MachineType => "C10-01",
            C10SubIssue::RecordShape => "C10-02",
            C10SubIssue::VariantTagCase => "C10-03",
            C10SubIssue::OptionalNullMissing => "C10-04",
            C10SubIssue::CollectionOrdering => "C10-05",
            C10SubIssue::CanonicalByteEncoding => "C10-06",
            C10SubIssue::VersionTag => "C10-07",
            C10SubIssue::UnknownFieldPolicy => "C10-08",
        }
    }

    /// The full closed list.
    #[must_use]
    pub fn all() -> [C10SubIssue; 8] {
        [
            C10SubIssue::MachineType,
            C10SubIssue::RecordShape,
            C10SubIssue::VariantTagCase,
            C10SubIssue::OptionalNullMissing,
            C10SubIssue::CollectionOrdering,
            C10SubIssue::CanonicalByteEncoding,
            C10SubIssue::VersionTag,
            C10SubIssue::UnknownFieldPolicy,
        ]
    }
}

/// The seven C11 (identity/digest participation) sub-issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum C11SubIssue {
    /// Whether the field participates in a digest is undecided.
    DigestParticipation,
    /// Digest material ordering undecided.
    MaterialOrdering,
    /// Digest domain undecided.
    DigestDomain,
    /// Identity derivation rule undecided.
    IdentityDerivation,
    /// Derived ID namespace undecided.
    DerivedIdNamespace,
    /// Payload vs dedupe material distinction undecided.
    PayloadVsDedupeMaterial,
    /// Semantic identity vs operational metadata boundary undecided.
    SemanticVsOperationalBoundary,
}

impl C11SubIssue {
    /// Stable sub-issue id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            C11SubIssue::DigestParticipation => "C11-01",
            C11SubIssue::MaterialOrdering => "C11-02",
            C11SubIssue::DigestDomain => "C11-03",
            C11SubIssue::IdentityDerivation => "C11-04",
            C11SubIssue::DerivedIdNamespace => "C11-05",
            C11SubIssue::PayloadVsDedupeMaterial => "C11-06",
            C11SubIssue::SemanticVsOperationalBoundary => "C11-07",
        }
    }

    /// The full closed list.
    #[must_use]
    pub fn all() -> [C11SubIssue; 7] {
        [
            C11SubIssue::DigestParticipation,
            C11SubIssue::MaterialOrdering,
            C11SubIssue::DigestDomain,
            C11SubIssue::IdentityDerivation,
            C11SubIssue::DerivedIdNamespace,
            C11SubIssue::PayloadVsDedupeMaterial,
            C11SubIssue::SemanticVsOperationalBoundary,
        ]
    }
}

/// Tri-state participation (P13 task §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Participation {
    /// Normatively included.
    Included,
    /// Normatively excluded.
    Excluded,
    /// No authoritative basis; stays blocked.
    Undecided,
}

impl Participation {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Participation::Included => "INCLUDED",
            Participation::Excluded => "EXCLUDED",
            Participation::Undecided => "UNDECIDED",
        }
    }
}

/// The seven participation axes (P13 task §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipationAxis {
    /// Participates in deterministic replay.
    Replay,
    /// Participates in the event payload digest.
    EventPayloadDigest,
    /// Participates in EventKey dedupe.
    EventKeyDedupe,
    /// Participates in journal record identity.
    JournalRecordIdentity,
    /// Assigned by the canonical writer.
    CanonicalWriterAssignment,
    /// Non-semantic operational metadata.
    OperationalMetadata,
    /// Governed by a payload schema version.
    SchemaVersionGoverned,
}

impl ParticipationAxis {
    /// Stable axis id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            ParticipationAxis::Replay => "REPLAY",
            ParticipationAxis::EventPayloadDigest => "PAYLOAD_DIGEST",
            ParticipationAxis::EventKeyDedupe => "EVENT_KEY_DEDUPE",
            ParticipationAxis::JournalRecordIdentity => "RECORD_IDENTITY",
            ParticipationAxis::CanonicalWriterAssignment => "WRITER_ASSIGNMENT",
            ParticipationAxis::OperationalMetadata => "OPERATIONAL_METADATA",
            ParticipationAxis::SchemaVersionGoverned => "SCHEMA_VERSION_GOVERNED",
        }
    }

    /// The full closed list.
    #[must_use]
    pub fn all() -> [ParticipationAxis; 7] {
        [
            ParticipationAxis::Replay,
            ParticipationAxis::EventPayloadDigest,
            ParticipationAxis::EventKeyDedupe,
            ParticipationAxis::JournalRecordIdentity,
            ParticipationAxis::CanonicalWriterAssignment,
            ParticipationAxis::OperationalMetadata,
            ParticipationAxis::SchemaVersionGoverned,
        ]
    }
}

// ---------------------------------------------------------------------------
// Error vocabulary
// ---------------------------------------------------------------------------

/// Preflight failures with stable `EPV-*` codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreflightError {
    /// EPV-001: a required sub-issue has no recorded verdict.
    MissingSubIssue {
        /// Field id.
        field_id: String,
        /// Sub-issue id.
        sub_issue: String,
    },
    /// EPV-002: a blocked sub-issue is being treated as resolved.
    BlockedSubIssueIgnored {
        /// Field id.
        field_id: String,
        /// Sub-issue id.
        sub_issue: String,
    },
    /// EPV-003: the shape lacks the machine type needed to encode.
    DraftEncodingBlocked {
        /// Shape id.
        shape_id: String,
        /// Detail.
        detail: String,
    },
    /// EPV-004: an unknown field appears in a declared draft shape.
    UnknownDraftField {
        /// Shape id.
        shape_id: String,
        /// Field name.
        field_name: String,
    },
    /// EPV-005: an unsupported/unknown schema version.
    UnknownDraftVersion {
        /// Shape id.
        shape_id: String,
        /// Version token.
        version: String,
    },
    /// EPV-006: a placeholder/Any/Debug value substitutes for a real shape.
    PlaceholderSubstitution {
        /// Shape id.
        shape_id: String,
    },
    /// EPV-007: an experimental result is marked normative/frozen.
    ExperimentalMarkedNormative {
        /// Shape id.
        shape_id: String,
    },
    /// EPV-008: an undecided participation blocks a full byte claim.
    UndecidedParticipation {
        /// Field id.
        field_id: String,
        /// Axis id.
        axis: String,
    },
    /// EPV-009: an ACE1 encoding call failed on a declared shape.
    Ace1EncodingFailed {
        /// Shape id.
        shape_id: String,
        /// Detail.
        detail: String,
    },
    /// EPV-010: candidate and committed material are mixed.
    CandidateCanonicalMix {
        /// Detail.
        detail: String,
    },
}

impl PreflightError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            PreflightError::MissingSubIssue { .. } => "EPV-001",
            PreflightError::BlockedSubIssueIgnored { .. } => "EPV-002",
            PreflightError::DraftEncodingBlocked { .. } => "EPV-003",
            PreflightError::UnknownDraftField { .. } => "EPV-004",
            PreflightError::UnknownDraftVersion { .. } => "EPV-005",
            PreflightError::PlaceholderSubstitution { .. } => "EPV-006",
            PreflightError::ExperimentalMarkedNormative { .. } => "EPV-007",
            PreflightError::UndecidedParticipation { .. } => "EPV-008",
            PreflightError::Ace1EncodingFailed { .. } => "EPV-009",
            PreflightError::CandidateCanonicalMix { .. } => "EPV-010",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            PreflightError::MissingSubIssue { .. } => "missing_sub_issue",
            PreflightError::BlockedSubIssueIgnored { .. } => "blocked_sub_issue_ignored",
            PreflightError::DraftEncodingBlocked { .. } => "draft_encoding_blocked",
            PreflightError::UnknownDraftField { .. } => "unknown_draft_field",
            PreflightError::UnknownDraftVersion { .. } => "unknown_draft_version",
            PreflightError::PlaceholderSubstitution { .. } => "placeholder_substitution",
            PreflightError::ExperimentalMarkedNormative { .. } => "experimental_marked_normative",
            PreflightError::UndecidedParticipation { .. } => "undecided_participation",
            PreflightError::Ace1EncodingFailed { .. } => "ace1_encoding_failed",
            PreflightError::CandidateCanonicalMix { .. } => "candidate_canonical_mix",
        }
    }
}

impl std::fmt::Display for PreflightError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for PreflightError {}

// ---------------------------------------------------------------------------
// Sub-issue verdicts over the 41 closure records
// ---------------------------------------------------------------------------

/// One sub-issue verdict attached to a closure field.
#[derive(Debug, Clone, Copy)]
pub struct SubIssueVerdict {
    /// C10 sub-issue.
    pub c10: C10SubIssue,
    /// Whether frozen evidence confirms this sub-issue.
    pub c10_confirmed: bool,
    /// C11 sub-issue.
    pub c11: C11SubIssue,
    /// Whether frozen evidence confirms this sub-issue.
    pub c11_confirmed: bool,
    /// Reason when not confirmed.
    pub reason: &'static str,
}

/// Per-field preflight record.
#[derive(Debug, Clone, Copy)]
pub struct FieldPreflightRecord {
    /// P12 field id.
    pub field_id: &'static str,
    /// Owning candidate family.
    pub owner: &'static str,
    /// Field name.
    pub field_name: &'static str,
    /// Sub-issue verdicts.
    pub sub_issues: &'static [SubIssueVerdict],
    /// Participation across the seven axes.
    pub participation: &'static [(ParticipationAxis, Participation)],
}

const BLOCKED_ENCODING: &str = "no field-level AFIDL; canonical bytes undefined";
const IDENTITY_DERIVATION_BLOCKED: &str = "derivation algorithm has no normative rule";

/// The 15 envelope field preflight records.
pub const ENVELOPE_PREFLIGHT: &[FieldPreflightRecord] = &[
    FieldPreflightRecord {
        field_id: "ENV-01",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "event_id",
        sub_issues: &[
            SubIssueVerdict {
                c10: C10SubIssue::MachineType,
                c10_confirmed: false,
                c11: C11SubIssue::IdentityDerivation,
                c11_confirmed: false,
                reason: IDENTITY_DERIVATION_BLOCKED,
            },
            SubIssueVerdict {
                c10: C10SubIssue::CanonicalByteEncoding,
                c10_confirmed: false,
                c11: C11SubIssue::DerivedIdNamespace,
                c11_confirmed: false,
                reason: BLOCKED_ENCODING,
            },
        ],
        participation: &[
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Included,
            ),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Included,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Undecided,
            ),
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-02",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "event_key",
        sub_issues: &[
            SubIssueVerdict {
                c10: C10SubIssue::MachineType,
                c10_confirmed: false,
                c11: C11SubIssue::IdentityDerivation,
                c11_confirmed: false,
                reason: "per-service key vocabulary not frozen",
            },
            SubIssueVerdict {
                c10: C10SubIssue::CollectionOrdering,
                c10_confirmed: true,
                c11: C11SubIssue::PayloadVsDedupeMaterial,
                c11_confirmed: false,
                reason: "dedupe production byte layout explicitly unclaimed in P5",
            },
        ],
        participation: &[
            (ParticipationAxis::EventKeyDedupe, Participation::Included),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Excluded,
            ),
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-03",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "run_id",
        sub_issues: &[SubIssueVerdict {
            c10: C10SubIssue::MachineType,
            c10_confirmed: false,
            c11: C11SubIssue::DerivedIdNamespace,
            c11_confirmed: false,
            reason: "Run identity wire bytes missing",
        }],
        participation: &[
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Included,
            ),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Undecided),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Undecided,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-04",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "execution_epoch",
        sub_issues: &[SubIssueVerdict {
            c10: C10SubIssue::VersionTag,
            c10_confirmed: false,
            c11: C11SubIssue::SemanticVsOperationalBoundary,
            c11_confirmed: true,
            reason: "epoch manifest AFIDL missing but migration semantics are normative",
        }],
        participation: &[
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Included,
            ),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Undecided,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Included,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-05",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "journal_seq",
        sub_issues: &[SubIssueVerdict {
            c10: C10SubIssue::CanonicalByteEncoding,
            c10_confirmed: false,
            c11: C11SubIssue::IdentityDerivation,
            c11_confirmed: true,
            reason: "per-Run contiguous order normative; wire type unallocated",
        }],
        participation: &[
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Included,
            ),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Included,
            ),
            (ParticipationAxis::Replay, Participation::Included),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-06",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "event_type",
        sub_issues: &[
            SubIssueVerdict {
                c10: C10SubIssue::VariantTagCase,
                c10_confirmed: false,
                c11: C11SubIssue::DigestParticipation,
                c11_confirmed: true,
                reason: "22-name closure frozen; case numbers unallocated",
            },
            SubIssueVerdict {
                c10: C10SubIssue::UnknownFieldPolicy,
                c10_confirmed: true,
                c11: C11SubIssue::DigestDomain,
                c11_confirmed: true,
                reason: "unknown variants fail closed in P5",
            },
        ],
        participation: &[
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Included,
            ),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Included,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-07",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "payload_schema_version",
        sub_issues: &[SubIssueVerdict {
            c10: C10SubIssue::VersionTag,
            c10_confirmed: false,
            c11: C11SubIssue::SemanticVsOperationalBoundary,
            c11_confirmed: false,
            reason: "internal 1-draft; version policy undefined",
        }],
        participation: &[
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Included,
            ),
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Included,
            ),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Undecided,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-08",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "logical_time",
        sub_issues: &[SubIssueVerdict {
            c10: C10SubIssue::MachineType,
            c10_confirmed: false,
            c11: C11SubIssue::DigestParticipation,
            c11_confirmed: false,
            reason: "normative time semantics absent; never wall clock",
        }],
        participation: &[
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Included,
            ),
            (ParticipationAxis::Replay, Participation::Undecided),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Undecided,
            ),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Undecided,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-09",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "source",
        sub_issues: &[SubIssueVerdict {
            c10: C10SubIssue::RecordShape,
            c10_confirmed: false,
            c11: C11SubIssue::SemanticVsOperationalBoundary,
            c11_confirmed: false,
            reason: "source identity vocabulary missing",
        }],
        participation: &[
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Undecided,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Undecided),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-10",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "target",
        sub_issues: &[SubIssueVerdict {
            c10: C10SubIssue::RecordShape,
            c10_confirmed: false,
            c11: C11SubIssue::SemanticVsOperationalBoundary,
            c11_confirmed: false,
            reason: "target binding vocabulary missing",
        }],
        participation: &[
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Undecided,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-11",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "causation",
        sub_issues: &[SubIssueVerdict {
            c10: C10SubIssue::OptionalNullMissing,
            c10_confirmed: false,
            c11: C11SubIssue::MaterialOrdering,
            c11_confirmed: false,
            reason: "linkage encoding and None semantics undecided",
        }],
        participation: &[
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Undecided,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-12",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "payload",
        sub_issues: &[
            SubIssueVerdict {
                c10: C10SubIssue::RecordShape,
                c10_confirmed: false,
                c11: C11SubIssue::MaterialOrdering,
                c11_confirmed: false,
                reason: "22 payload AFIDLs missing; Debug encoding internal only",
            },
            SubIssueVerdict {
                c10: C10SubIssue::VariantTagCase,
                c10_confirmed: false,
                c11: C11SubIssue::PayloadVsDedupeMaterial,
                c11_confirmed: true,
                reason: "variant names frozen; payload vs dedupe distinction enforced in P5",
            },
        ],
        participation: &[
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Included,
            ),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Included,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-13",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "payload_digest",
        sub_issues: &[
            SubIssueVerdict {
                c10: C10SubIssue::CanonicalByteEncoding,
                c10_confirmed: false,
                c11: C11SubIssue::DigestDomain,
                c11_confirmed: true,
                reason: "journal-event-payload registered; current bytes are bare internal SHA-256",
            },
            SubIssueVerdict {
                c10: C10SubIssue::MachineType,
                c10_confirmed: false,
                c11: C11SubIssue::DigestParticipation,
                c11_confirmed: false,
                reason: "HashV1 migration and canonical input undefined",
            },
        ],
        participation: &[
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Included,
            ),
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-14",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "dedupe_digest",
        sub_issues: &[
            SubIssueVerdict {
                c10: C10SubIssue::CanonicalByteEncoding,
                c10_confirmed: false,
                c11: C11SubIssue::DigestDomain,
                c11_confirmed: false,
                reason: "no registered domain for dedupe material",
            },
            SubIssueVerdict {
                c10: C10SubIssue::MachineType,
                c10_confirmed: false,
                c11: C11SubIssue::PayloadVsDedupeMaterial,
                c11_confirmed: false,
                reason: "production dedupe byte layout unclaimed (P5)",
            },
        ],
        participation: &[
            (ParticipationAxis::EventKeyDedupe, Participation::Included),
            (ParticipationAxis::Replay, Participation::Included),
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
    FieldPreflightRecord {
        field_id: "ENV-15",
        owner: JOURNAL_FAMILY_PROPOSAL,
        field_name: "committed_at",
        sub_issues: &[SubIssueVerdict {
            c10: C10SubIssue::MachineType,
            c10_confirmed: false,
            c11: C11SubIssue::SemanticVsOperationalBoundary,
            c11_confirmed: false,
            reason: "commit time semantics undefined; field retained per v6, not deleted",
        }],
        participation: &[
            (
                ParticipationAxis::CanonicalWriterAssignment,
                Participation::Included,
            ),
            (
                ParticipationAxis::OperationalMetadata,
                Participation::Undecided,
            ),
            (ParticipationAxis::Replay, Participation::Undecided),
            (
                ParticipationAxis::EventPayloadDigest,
                Participation::Undecided,
            ),
            (ParticipationAxis::EventKeyDedupe, Participation::Excluded),
            (
                ParticipationAxis::JournalRecordIdentity,
                Participation::Excluded,
            ),
            (
                ParticipationAxis::SchemaVersionGoverned,
                Participation::Undecided,
            ),
        ],
    },
];

// ---------------------------------------------------------------------------
// Experimental draft encoding (ACE1-grounded substructures only)
// ---------------------------------------------------------------------------

/// The only draft schema version the experimental encoder accepts.
pub const EXPERIMENTAL_DRAFT_VERSION: &str = "experimental-draft/1";

/// A field inside an experimental draft shape (primitive ACE1 types only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperimentalField {
    /// Field name (NFC; ordering is by unsigned UTF-8 byte sequence).
    pub name: String,
    /// Primitive ACE1 shape token.
    pub shape_token: String,
    /// JSON-formatted value validated against the shape token.
    pub value: serde_json::Value,
}

/// An explicitly declared experimental draft shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperimentalDraftShape {
    /// Shape id.
    pub shape_id: String,
    /// Must equal [`EXPERIMENTAL_DRAFT_VERSION`].
    pub version: String,
    /// Declared fields; no other field may appear.
    pub fields: Vec<ExperimentalField>,
}

/// The result of one experimental encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentalBytes {
    /// Shape id.
    pub shape_id: String,
    /// Canonical ACE1 bytes (experimental, not normative).
    pub bytes: Vec<u8>,
    /// Undecided fields that prevented a fuller payload claim.
    pub undecided: Vec<String>,
}

fn primitive_shape(token: &str) -> Option<af_core::Shape> {
    match token {
        "bool" => Some(af_core::Shape::Bool),
        "int32" => Some(af_core::Shape::Int32),
        "uint32" => Some(af_core::Shape::UInt32),
        "int64" => Some(af_core::Shape::Int64),
        "uint64" => Some(af_core::Shape::UInt64),
        "string" => Some(af_core::Shape::String),
        "bytes" => Some(af_core::Shape::Bytes),
        _ => None,
    }
}

/// Validates canonical machine-integer text independently of the host
/// parser (ACE1 §3): optional single `-`, ASCII digits, no leading zeros,
/// `-0` rejected. Mirrors the Python oracle's `canonical_integer`.
fn canonical_integer_text(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let (neg, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return false;
    }
    if neg && digits == "0" {
        return false;
    }
    true
}

fn json_to_value(shape: &af_core::Shape, value: &serde_json::Value) -> Option<af_core::Value> {
    match (shape, value) {
        (af_core::Shape::Bool, serde_json::Value::Bool(b)) => Some(af_core::Value::Bool(*b)),
        (af_core::Shape::String, serde_json::Value::String(s)) => {
            Some(af_core::Value::String(s.clone()))
        }
        (af_core::Shape::Int32, serde_json::Value::String(text))
            if canonical_integer_text(text) =>
        {
            text.parse::<i32>().ok().map(af_core::Value::Int32)
        }
        (af_core::Shape::UInt32, serde_json::Value::String(text))
            if canonical_integer_text(text) =>
        {
            text.parse::<u32>().ok().map(af_core::Value::UInt32)
        }
        (af_core::Shape::Int64, serde_json::Value::String(text))
            if canonical_integer_text(text) =>
        {
            text.parse::<i64>().ok().map(af_core::Value::Int64)
        }
        (af_core::Shape::UInt64, serde_json::Value::String(text))
            if canonical_integer_text(text) =>
        {
            text.parse::<u64>().ok().map(af_core::Value::UInt64)
        }
        (af_core::Shape::Bytes, serde_json::Value::String(b64)) => af_core::base64url::decode(b64)
            .ok()
            .map(af_core::Value::Bytes),
        _ => None,
    }
}

/// Encodes an explicitly declared draft shape using frozen ACE1 rules.
///
/// # Errors
/// EPV-003..EPV-009 for every blocked/undecided/unknown condition; never
/// substitutes placeholders or Debug formatting.
pub fn encode_experimental(
    shape: &ExperimentalDraftShape,
) -> Result<ExperimentalBytes, PreflightError> {
    if shape.version != EXPERIMENTAL_DRAFT_VERSION {
        return Err(PreflightError::UnknownDraftVersion {
            shape_id: shape.shape_id.clone(),
            version: shape.version.clone(),
        });
    }
    let mut field_shapes = Vec::new();
    let mut values = Vec::new();
    let mut undecided = Vec::new();
    let mut names: BTreeSet<String> = BTreeSet::new();

    for field in &shape.fields {
        if !names.insert(field.name.clone()) {
            return Err(PreflightError::UnknownDraftField {
                shape_id: shape.shape_id.clone(),
                field_name: field.name.clone(),
            });
        }
        let Some(primitive) = primitive_shape(&field.shape_token) else {
            // Composite/business types are not experimentally encodable yet.
            undecided.push(field.name.clone());
            return Err(PreflightError::DraftEncodingBlocked {
                shape_id: shape.shape_id.clone(),
                detail: format!(
                    "field {} has no ACE1-primitive shape token (got {})",
                    field.name, field.shape_token
                ),
            });
        };
        // Non-canonical machine-integer text is an ACE1 rule violation
        // (leading zero/-0), not a placeholder substitution.
        if matches!(
            primitive,
            af_core::Shape::Int32
                | af_core::Shape::UInt32
                | af_core::Shape::Int64
                | af_core::Shape::UInt64
        ) && let serde_json::Value::String(text) = &field.value
            && !canonical_integer_text(text)
        {
            return Err(PreflightError::Ace1EncodingFailed {
                shape_id: shape.shape_id.clone(),
                detail: format!(
                    "field {} carries non-canonical integer text {text:?}",
                    field.name
                ),
            });
        }
        let Some(value) = json_to_value(&primitive, &field.value) else {
            return Err(PreflightError::PlaceholderSubstitution {
                shape_id: shape.shape_id.clone(),
            });
        };
        field_shapes.push(af_core::shape::FieldShape {
            name: field.name.clone(),
            shape: primitive,
        });
        values.push((field.name.clone(), value));
    }

    let record_shape = af_core::Shape::Record(af_core::shape::RecordShape {
        name: shape.shape_id.clone(),
        fields: field_shapes,
    });
    let record_value = af_core::Value::Record(values);
    let bytes = af_core::encode(&record_shape, &record_value).map_err(|error| {
        PreflightError::Ace1EncodingFailed {
            shape_id: shape.shape_id.clone(),
            detail: format!("{error:?}"),
        }
    })?;
    Ok(ExperimentalBytes {
        shape_id: shape.shape_id.clone(),
        bytes,
        undecided,
    })
}

// ---------------------------------------------------------------------------
// Preflight validation over embedded inventories
// ---------------------------------------------------------------------------

/// Validates the embedded preflight records and participation matrix.
#[must_use]
pub fn validate_preflight() -> Vec<PreflightError> {
    let mut errors = Vec::new();

    // Every envelope field has a preflight record covering all seven axes.
    for draft in ENVELOPE_FIELD_DRAFTS {
        let Some(record) = ENVELOPE_PREFLIGHT
            .iter()
            .find(|record| record.field_name == draft.field_name)
        else {
            errors.push(PreflightError::MissingSubIssue {
                field_id: draft.field_name.to_string(),
                sub_issue: "preflight-record".to_string(),
            });
            continue;
        };
        let axes: BTreeSet<&str> = record
            .participation
            .iter()
            .map(|(axis, _)| axis.id())
            .collect();
        for axis in ParticipationAxis::all() {
            if !axes.contains(axis.id()) {
                errors.push(PreflightError::UndecidedParticipation {
                    field_id: record.field_id.to_string(),
                    axis: axis.id().to_string(),
                });
            }
        }
        if record.sub_issues.is_empty() {
            errors.push(PreflightError::MissingSubIssue {
                field_id: record.field_id.to_string(),
                sub_issue: "C10/C11".to_string(),
            });
        }
        for verdict in record.sub_issues {
            if !verdict.c10_confirmed && verdict.reason.trim().is_empty() {
                errors.push(PreflightError::BlockedSubIssueIgnored {
                    field_id: record.field_id.to_string(),
                    sub_issue: verdict.c10.id().to_string(),
                });
            }
        }
    }

    // No envelope field may claim full canonical bytes while C10 stays open
    // in the P12 closure table.
    for record in ENVELOPE_CLOSURE {
        let state = evaluate_closure(record);
        if state == crate::runtime_closure::FieldClosureState::FieldClosed {
            errors.push(PreflightError::ExperimentalMarkedNormative {
                shape_id: record.field_id.to_string(),
            });
        }
    }
    for record in PLAN_MATERIAL_CLOSURE {
        if evaluate_closure(record) == crate::runtime_closure::FieldClosureState::FieldClosed {
            errors.push(PreflightError::ExperimentalMarkedNormative {
                shape_id: record.field_id.to_string(),
            });
        }
    }

    // Candidate/canonical separation: acceptance-assigned fields stay
    // outside candidate authority (cross-check with P11).
    for forbidden in crate::runtime_drafts::CANDIDATE_FORBIDDEN_FIELDS {
        let envelope_field = ENVELOPE_FIELD_DRAFTS
            .iter()
            .find(|field| field.field_name == *forbidden)
            .expect("forbidden field exists");
        if !envelope_field.acceptance_assigned {
            errors.push(PreflightError::CandidateCanonicalMix {
                detail: format!("candidate may carry canonical-only field {forbidden}"),
            });
        }
    }

    // The 22 payloads remain reference-only; none is experimentally complete.
    if EVENT_PAYLOAD_DRAFTS.len() != 22 {
        errors.push(PreflightError::DraftEncodingBlocked {
            shape_id: "event-payloads".to_string(),
            detail: "payload closure drifted from the frozen 22".to_string(),
        });
    }
    errors
}

/// Counts participation states for reporting.
#[must_use]
pub fn participation_counts() -> std::collections::BTreeMap<&'static str, (usize, usize, usize)> {
    let mut counts = std::collections::BTreeMap::new();
    for axis in ParticipationAxis::all() {
        let mut included = 0usize;
        let mut excluded = 0usize;
        let mut undecided = 0usize;
        for record in ENVELOPE_PREFLIGHT {
            for (candidate, state) in record.participation {
                if *candidate == axis {
                    match state {
                        Participation::Included => included += 1,
                        Participation::Excluded => excluded += 1,
                        Participation::Undecided => undecided += 1,
                    }
                }
            }
        }
        counts.insert(axis.id(), (included, excluded, undecided));
    }
    counts
}

// ---------------------------------------------------------------------------
// JSON projection
// ---------------------------------------------------------------------------

const PREFLIGHT_SCHEMA: &str = "agentflow.internal.runtime-canonical-preflight/1-draft";

/// Renders the preflight projection (C10/C11 + participation matrix).
#[must_use]
pub fn preflight_json() -> String {
    let records: Vec<serde_json::Value> = ENVELOPE_PREFLIGHT
        .iter()
        .map(|record| {
            serde_json::json!({
                "field_id": record.field_id,
                "owner": record.owner,
                "field_name": record.field_name,
                "sub_issues": record.sub_issues.iter().map(|verdict| {
                    serde_json::json!({
                        "c10": verdict.c10.id(),
                        "c10_confirmed": verdict.c10_confirmed,
                        "c11": verdict.c11.id(),
                        "c11_confirmed": verdict.c11_confirmed,
                        "reason": verdict.reason,
                    })
                }).collect::<Vec<_>>(),
                "participation": record.participation.iter().map(|(axis, state)| {
                    serde_json::json!({ "axis": axis.id(), "state": state.as_str() })
                }).collect::<Vec<_>>(),
            })
        })
        .collect();
    let participation: Vec<serde_json::Value> = participation_counts()
        .into_iter()
        .map(|(axis, (included, excluded, undecided))| {
            serde_json::json!({
                "axis": axis,
                "included": included,
                "excluded": excluded,
                "undecided": undecided,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": PREFLIGHT_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "experimental_version": EXPERIMENTAL_DRAFT_VERSION,
        "c10_sub_issues": C10SubIssue::all().iter().map(|issue| issue.id()).collect::<Vec<_>>(),
        "c11_sub_issues": C11SubIssue::all().iter().map(|issue| issue.id()).collect::<Vec<_>>(),
        "envelope_preflight": records,
        "participation_counts": participation,
        "plan_family": PLAN_FAMILY_PROPOSAL,
        "journal_family": JOURNAL_FAMILY_PROPOSAL,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("preflight projection serializes");
    rendered.push('\n');
    rendered
}

/// Schema marker for tests and the committed file.
#[must_use]
pub fn preflight_schema() -> &'static str {
    PREFLIGHT_SCHEMA
}

// ---------------------------------------------------------------------------
// Independent cross-implementation draft oracle runner (P13 §7)
// ---------------------------------------------------------------------------

/// One executed cross-implementation verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftOracleVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matched the independent Python expected.
    pub passed: bool,
    /// Failure detail (empty on pass).
    pub detail: String,
    /// Whether this is a negative (error) case.
    pub negative: bool,
}

const ORACLE_RELATIVE: &str =
    "docs/implementation/drafts/runtime-canonical-material/draft-encoding-oracle.json";

/// Loads and executes the independently generated draft encoding oracle.
///
/// # Errors
/// Corpus read/parse failures as [`PreflightError`].
pub fn run_draft_encoding_oracle(
    root: &std::path::Path,
) -> Result<Vec<DraftOracleVerdict>, PreflightError> {
    let path = root.join(ORACLE_RELATIVE);
    let text =
        std::fs::read_to_string(&path).map_err(|error| PreflightError::DraftEncodingBlocked {
            shape_id: "draft-encoding-oracle".to_string(),
            detail: format!("{ORACLE_RELATIVE}: {error}"),
        })?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| PreflightError::PlaceholderSubstitution {
            shape_id: format!("draft-encoding-oracle parse: {error}"),
        })?;

    // Provenance gate (P13 §7.3): the corpus must declare independent
    // generation and non-frozen status.
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(PreflightError::ExperimentalMarkedNormative {
            shape_id: "draft-encoding-oracle".to_string(),
        })?;
    let required = [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ];
    for marker in required {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(PreflightError::ExperimentalMarkedNormative {
                shape_id: format!("missing status marker {marker}"),
            });
        }
    }
    if corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .is_none_or(|generator| generator.contains("af-spec") || generator.contains("rust"))
    {
        return Err(PreflightError::ExperimentalMarkedNormative {
            shape_id: "generator provenance must be the independent Python tool".to_string(),
        });
    }

    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(PreflightError::DraftEncodingBlocked {
            shape_id: "draft-encoding-oracle".to_string(),
            detail: "cases array missing".to_string(),
        })?;

    let mut verdicts = Vec::new();
    for case in cases {
        let case_id = case
            .get("case_id")
            .and_then(|value| value.as_str())
            .unwrap_or("<unknown>")
            .to_string();
        let shape_value =
            case.get("shape")
                .cloned()
                .ok_or(PreflightError::DraftEncodingBlocked {
                    shape_id: case_id.clone(),
                    detail: "shape missing".to_string(),
                })?;
        let shape: ExperimentalDraftShape =
            serde_json::from_value(shape_value).map_err(|error| {
                PreflightError::UnknownDraftField {
                    shape_id: case_id.clone(),
                    field_name: format!("shape parse: {error}"),
                }
            })?;
        let negative = case
            .get("expected_error")
            .and_then(|value| value.as_str())
            .is_some();

        let verdict = if negative {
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
                    DraftOracleVerdict {
                        case_id,
                        passed: matches,
                        detail: if matches {
                            String::new()
                        } else {
                            format!("expected {expected_error}, got {} {error:?}", error.code())
                        },
                        negative: true,
                    }
                }
                Ok(_) => DraftOracleVerdict {
                    case_id,
                    passed: false,
                    detail: "negative case encoded successfully".to_string(),
                    negative: true,
                },
            }
        } else {
            let expected = case
                .get("expected_ace1_utf8")
                .and_then(|value| value.as_str())
                .unwrap_or_default();
            match encode_experimental(&shape) {
                Ok(actual) => {
                    let actual_text = String::from_utf8(actual.bytes).map_err(|error| {
                        PreflightError::Ace1EncodingFailed {
                            shape_id: case_id.clone(),
                            detail: error.to_string(),
                        }
                    })?;
                    DraftOracleVerdict {
                        case_id: case_id.clone(),
                        passed: actual_text == expected,
                        detail: if actual_text == expected {
                            String::new()
                        } else {
                            format!("Rust {actual_text} != Python {expected}")
                        },
                        negative: false,
                    }
                }
                Err(error) => DraftOracleVerdict {
                    case_id,
                    passed: false,
                    detail: format!("unexpected failure: {error:?}"),
                    negative: false,
                },
            }
        };
        verdicts.push(verdict);
    }

    // HashV1 domain probe: Python hashlib expected vs the Rust frozen
    // primitive (independent cross-implementation comparison).
    if let Some(probe) = corpus.get("hashv1_domain_probe") {
        let payload_hex = probe
            .get("payload_hex")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let payload = decode_hex(payload_hex).ok_or(PreflightError::Ace1EncodingFailed {
            shape_id: "hashv1-domain-probe".to_string(),
            detail: "payload hex invalid".to_string(),
        })?;
        let expected_map = probe
            .get("expected_sha256_hex")
            .and_then(|value| value.as_object())
            .ok_or(PreflightError::Ace1EncodingFailed {
                shape_id: "hashv1-domain-probe".to_string(),
                detail: "expected map missing".to_string(),
            })?;
        for (domain_name, expected_value) in expected_map {
            let expected = expected_value.as_str().unwrap_or_default();
            let domain =
                af_core::DigestDomain::from_registry_name(domain_name).map_err(|error| {
                    PreflightError::Ace1EncodingFailed {
                        shape_id: format!("hashv1/{domain_name}"),
                        detail: format!("{error:?}"),
                    }
                })?;
            let actual = af_core::hash_v1(domain, &payload);
            let mut actual_hex = String::with_capacity(actual.len() * 2);
            for byte in actual {
                actual_hex.push(hex_nibble(byte >> 4));
                actual_hex.push(hex_nibble(byte & 0x0f));
            }
            verdicts.push(DraftOracleVerdict {
                case_id: format!("HASHPROBE-{domain_name}"),
                passed: actual_hex == expected,
                detail: if actual_hex == expected {
                    String::new()
                } else {
                    format!("Rust {actual_hex} != Python {expected}")
                },
                negative: false,
            });
        }
    }
    Ok(verdicts)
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

const HEX_TABLE: &[u8; 16] = b"0123456789abcdef";

fn hex_nibble(value: u8) -> char {
    HEX_TABLE[value as usize] as char
}
