//! P12 field-level normative closure evaluator.
//!
//! Closure is a **field-evidence** mechanism, not a registration:
//! `FIELD_CLOSED != MACHINE_REGISTERED`. A field can only close when its
//! evidence is normative (explicit or derived) and every applicable one of
//! the 15 closure conditions is confirmed. In this phase no draft field
//! reaches `FIELD_CLOSED`, because canonical wire encoding and digest
//! inclusion remain undefined; that outcome is recorded honestly instead of
//! being inferred from the existing Rust implementation.
//!
//! # Status: INTERNAL / NON-NORMATIVE / NOT A REGISTRATION SURFACE

use crate::runtime_drafts::{
    CANDIDATE_FORBIDDEN_FIELDS, DigestInclusion, ENVELOPE_FIELD_DRAFTS, EVENT_PAYLOAD_DRAFTS,
    PLAN_PAYLOAD_FIELDS,
};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------
// Evidence and closure vocabularies (P12 task §3)
// ---------------------------------------------------------------------------

/// Field evidence levels. Internal validation states; they never modify the
/// normative status registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FieldEvidence {
    /// Directly locatable in authoritative normative text, a frozen machine
    /// artifact or a RATIFIED decision.
    SourceExplicit,
    /// Jointly implied by multiple confirmed norms; derivation premises
    /// must be listed.
    SourceDerived,
    /// Only proven by the current Rust type/runtime model.
    ImplementationObserved,
    /// No basis for type/requiredness/cardinality/order/identity behavior.
    Unspecified,
    /// Two applicable authoritative sources conflict.
    Conflicted,
}

impl FieldEvidence {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FieldEvidence::SourceExplicit => "SOURCE_EXPLICIT",
            FieldEvidence::SourceDerived => "SOURCE_DERIVED",
            FieldEvidence::ImplementationObserved => "IMPLEMENTATION_OBSERVED",
            FieldEvidence::Unspecified => "UNSPECIFIED",
            FieldEvidence::Conflicted => "CONFLICTED",
        }
    }
}

/// The 15 machine closure conditions (P12 task §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ClosureCondition {
    /// 1. Name.
    Name,
    /// 2. Semantic meaning.
    SemanticMeaning,
    /// 3. Machine type.
    MachineType,
    /// 4. Required / optional.
    RequiredOptional,
    /// 5. Cardinality.
    Cardinality,
    /// 6. Default / missing / null behavior.
    DefaultMissingNull,
    /// 7. Version applicability.
    VersionApplicability,
    /// 8. Validation constraints.
    ValidationConstraints,
    /// 9. Authority of assignment.
    AssignmentAuthority,
    /// 10. Canonical encoding semantics.
    CanonicalEncoding,
    /// 11. Identity / digest participation.
    IdentityDigestParticipation,
    /// 12. Unknown-field handling.
    UnknownFieldHandling,
    /// 13. Compatibility implications.
    CompatibilityImplications,
    /// 14. Normative source.
    NormativeSource,
    /// 15. Independent oracle eligibility.
    IndependentOracleEligibility,
}

impl ClosureCondition {
    /// Stable condition id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            ClosureCondition::Name => "C01",
            ClosureCondition::SemanticMeaning => "C02",
            ClosureCondition::MachineType => "C03",
            ClosureCondition::RequiredOptional => "C04",
            ClosureCondition::Cardinality => "C05",
            ClosureCondition::DefaultMissingNull => "C06",
            ClosureCondition::VersionApplicability => "C07",
            ClosureCondition::ValidationConstraints => "C08",
            ClosureCondition::AssignmentAuthority => "C09",
            ClosureCondition::CanonicalEncoding => "C10",
            ClosureCondition::IdentityDigestParticipation => "C11",
            ClosureCondition::UnknownFieldHandling => "C12",
            ClosureCondition::CompatibilityImplications => "C13",
            ClosureCondition::NormativeSource => "C14",
            ClosureCondition::IndependentOracleEligibility => "C15",
        }
    }

    /// The full closed condition list.
    #[must_use]
    pub fn all() -> [ClosureCondition; 15] {
        [
            ClosureCondition::Name,
            ClosureCondition::SemanticMeaning,
            ClosureCondition::MachineType,
            ClosureCondition::RequiredOptional,
            ClosureCondition::Cardinality,
            ClosureCondition::DefaultMissingNull,
            ClosureCondition::VersionApplicability,
            ClosureCondition::ValidationConstraints,
            ClosureCondition::AssignmentAuthority,
            ClosureCondition::CanonicalEncoding,
            ClosureCondition::IdentityDigestParticipation,
            ClosureCondition::UnknownFieldHandling,
            ClosureCondition::CompatibilityImplications,
            ClosureCondition::NormativeSource,
            ClosureCondition::IndependentOracleEligibility,
        ]
    }
}

/// Per-condition status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionStatus {
    /// Confirmed by the cited evidence.
    Confirmed,
    /// Cannot be confirmed yet; reason required.
    Blocked,
    /// Condition does not apply to this field; reason required.
    NotApplicable,
}

impl ConditionStatus {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ConditionStatus::Confirmed => "CONFIRMED",
            ConditionStatus::Blocked => "BLOCKED",
            ConditionStatus::NotApplicable => "NOT_APPLICABLE",
        }
    }
}

/// Field closure state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FieldClosureState {
    /// All applicable conditions confirmed on normative evidence.
    FieldClosed,
    /// Some conditions confirmed; the rest explicitly blocked.
    FieldPartial,
    /// Core semantic conditions (type/identity/encoding) are unspecified.
    FieldBlocked,
    /// Evidence sources conflict.
    FieldConflicted,
}

impl FieldClosureState {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FieldClosureState::FieldClosed => "FIELD_CLOSED",
            FieldClosureState::FieldPartial => "FIELD_PARTIAL",
            FieldClosureState::FieldBlocked => "FIELD_BLOCKED",
            FieldClosureState::FieldConflicted => "FIELD_CONFLICTED",
        }
    }
}

/// Field authority categories (P12 task §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FieldAuthority {
    /// Supplied by the external candidate (untrusted).
    CandidateOriginated,
    /// Assigned by the canonical acceptance process.
    CanonicalAcceptanceAssigned,
    /// Platform operational metadata.
    PlatformOperational,
    /// Material consumed by deterministic replay.
    SemanticReplay,
    /// Digest/dedupe material.
    DigestDedupe,
    /// No authority classification applies.
    NotApplicable,
}

impl FieldAuthority {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FieldAuthority::CandidateOriginated => "CANDIDATE_ORIGINATED",
            FieldAuthority::CanonicalAcceptanceAssigned => "CANONICAL_ACCEPTANCE_ASSIGNED",
            FieldAuthority::PlatformOperational => "PLATFORM_OPERATIONAL",
            FieldAuthority::SemanticReplay => "SEMANTIC_REPLAY",
            FieldAuthority::DigestDedupe => "DIGEST_DEDUPE",
            FieldAuthority::NotApplicable => "NOT_APPLICABLE",
        }
    }
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

/// One condition verdict with an explicit reason (empty only for Confirmed).
#[derive(Debug, Clone, Copy)]
pub struct ConditionVerdict {
    /// Condition.
    pub condition: ClosureCondition,
    /// Status.
    pub status: ConditionStatus,
    /// Reason for Blocked/NotApplicable; empty when Confirmed.
    pub reason: &'static str,
}

/// A field-level closure record.
#[derive(Debug, Clone, Copy)]
pub struct FieldClosureRecord {
    /// Stable field id.
    pub field_id: &'static str,
    /// Owning draft family.
    pub owner: &'static str,
    /// Field name.
    pub field_name: &'static str,
    /// Evidence level.
    pub evidence: FieldEvidence,
    /// Derivation premises (non-empty only for SOURCE_DERIVED).
    pub derivation_premises: &'static [&'static str],
    /// Authority classification.
    pub authority: FieldAuthority,
    /// All 15 condition verdicts.
    pub verdicts: &'static [ConditionVerdict],
    /// Normative source citations.
    pub normative_sources: &'static [&'static str],
    /// Explicit blocker; empty only when fully closed.
    pub blocker: &'static str,
}

// Shorthand verdict constructors keep the inventory readable.
const fn ok(condition: ClosureCondition) -> ConditionVerdict {
    ConditionVerdict {
        condition,
        status: ConditionStatus::Confirmed,
        reason: "",
    }
}
const fn blocked(condition: ClosureCondition, reason: &'static str) -> ConditionVerdict {
    ConditionVerdict {
        condition,
        status: ConditionStatus::Blocked,
        reason,
    }
}
const fn na(condition: ClosureCondition, reason: &'static str) -> ConditionVerdict {
    ConditionVerdict {
        condition,
        status: ConditionStatus::NotApplicable,
        reason,
    }
}

// ---------------------------------------------------------------------------
// Envelope closure records (15)
// ---------------------------------------------------------------------------

const ENVELOPE_SOURCES: &[&str] = &["v6 §22.5", "v6 §24.5", "P5 §C", "P11 §6"];

/// The 15 envelope field closure records, in v6 §22.5 order.
pub const ENVELOPE_CLOSURE: &[FieldClosureRecord] = &[
    FieldClosureRecord {
        field_id: "ENV-01",
        owner: "agentflow.runtime.journal@1",
        field_name: "event_id",
        evidence: FieldEvidence::ImplementationObserved,
        derivation_premises: &[],
        authority: FieldAuthority::CanonicalAcceptanceAssigned,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal String; wire type/format unallocated",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "id generation algorithm not frozen",
            ),
            blocked(
                ClosureCondition::VersionApplicability,
                "payload schema version is internal /1-draft",
            ),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "record-id digest inclusion undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "no compatibility manifest",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent expected id",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "record-id derivation and wire form not frozen",
    },
    FieldClosureRecord {
        field_id: "ENV-02",
        owner: "agentflow.runtime.journal@1",
        field_name: "event_key",
        evidence: FieldEvidence::SourceDerived,
        derivation_premises: &[
            "v6 §22.5 EventKey dedupe/conflict semantics",
            "P5 DedupeInput implementation of same-key same/different digest behavior",
        ],
        authority: FieldAuthority::CandidateOriginated,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal String; per-service key vocabulary not frozen",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "missing-key rejection wire rule undefined",
            ),
            blocked(
                ClosureCondition::VersionApplicability,
                "internal /1-draft only",
            ),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "dedupe material is internal SHA-256",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "no compatibility manifest",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent expected key",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "key construction vocabulary and production dedupe bytes undefined",
    },
    FieldClosureRecord {
        field_id: "ENV-03",
        owner: "agentflow.runtime.journal@1",
        field_name: "run_id",
        evidence: FieldEvidence::ImplementationObserved,
        derivation_premises: &[],
        authority: FieldAuthority::CandidateOriginated,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal String; Run identity wire bytes missing",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "foreign run rejection wire form undefined",
            ),
            blocked(
                ClosureCondition::VersionApplicability,
                "run manifest AFIDL missing",
            ),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "run binding digest inclusion undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "no compatibility manifest",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent expected run id",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "Run identity AFIDL and wire encoding missing",
    },
    FieldClosureRecord {
        field_id: "ENV-04",
        owner: "agentflow.runtime.journal@1",
        field_name: "execution_epoch",
        evidence: FieldEvidence::SourceDerived,
        derivation_premises: &[
            "v6 §24.4 migration-only epoch transitions",
            "P5 ExecutionEpoch newtype and run identity binding",
        ],
        authority: FieldAuthority::CandidateOriginated,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal u64 newtype; epoch manifest AFIDL missing",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "epoch zero/start semantics not wire-frozen",
            ),
            blocked(
                ClosureCondition::VersionApplicability,
                "epoch manifest schema missing",
            ),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "epoch binding inclusion undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "migration compatibility edge undefined",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent epoch vector",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "ExecutionEpochManifest AFIDL missing",
    },
    FieldClosureRecord {
        field_id: "ENV-05",
        owner: "agentflow.runtime.journal@1",
        field_name: "journal_seq",
        evidence: FieldEvidence::SourceExplicit,
        derivation_premises: &[],
        authority: FieldAuthority::CanonicalAcceptanceAssigned,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal u64; per-Run seq wire type unallocated",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            ok(ClosureCondition::DefaultMissingNull),
            blocked(
                ClosureCondition::VersionApplicability,
                "internal /1-draft only",
            ),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "ordering field excluded from payload digest internally; normative rule undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "no compatibility manifest",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent journal fixture",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "per-Run seq wire encoding not frozen",
    },
    FieldClosureRecord {
        field_id: "ENV-06",
        owner: "agentflow.runtime.journal@1",
        field_name: "event_type",
        evidence: FieldEvidence::SourceExplicit,
        derivation_premises: &[],
        authority: FieldAuthority::SemanticReplay,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            ok(ClosureCondition::MachineType),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            ok(ClosureCondition::DefaultMissingNull),
            blocked(
                ClosureCondition::VersionApplicability,
                "payload schema version internal",
            ),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(
                ClosureCondition::CanonicalEncoding,
                "enum case numbers unallocated",
            ),
            ok(ClosureCondition::IdentityDigestParticipation),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "NAMING-1 prose mapping unresolved",
            ),
            ok(ClosureCondition::NormativeSource),
            ok(ClosureCondition::IndependentOracleEligibility),
        ],
        normative_sources: &["v6 §22.5", "v6 §24.5", "P2 normative sheets"],
        blocker: "22-name closure frozen; variant case numbering and NAMING-1 remain open",
    },
    FieldClosureRecord {
        field_id: "ENV-07",
        owner: "agentflow.runtime.journal@1",
        field_name: "payload_schema_version",
        evidence: FieldEvidence::ImplementationObserved,
        derivation_premises: &[],
        authority: FieldAuthority::PlatformOperational,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(ClosureCondition::MachineType, "internal u32 const 1-draft"),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "unknown version fallback policy not frozen",
            ),
            blocked(
                ClosureCondition::VersionApplicability,
                "version line itself is the unresolved object",
            ),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "inclusion undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "version migration needs Upcaster",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no version oracle",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "formal payload schema version policy missing",
    },
    FieldClosureRecord {
        field_id: "ENV-08",
        owner: "agentflow.runtime.journal@1",
        field_name: "logical_time",
        evidence: FieldEvidence::Unspecified,
        derivation_premises: &[],
        authority: FieldAuthority::CanonicalAcceptanceAssigned,
        verdicts: &[
            ok(ClosureCondition::Name),
            blocked(
                ClosureCondition::SemanticMeaning,
                "logical time semantics not defined in normative text",
            ),
            blocked(
                ClosureCondition::MachineType,
                "internal Option<u64> placeholder, never wall clock",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "None semantics not frozen",
            ),
            blocked(ClosureCondition::VersionApplicability, "no version policy"),
            blocked(
                ClosureCondition::ValidationConstraints,
                "no time-domain validation rule",
            ),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "inclusion undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(ClosureCondition::CompatibilityImplications, "undefined"),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no time oracle",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "logical time semantics and canonical encoding entirely undecided",
    },
    FieldClosureRecord {
        field_id: "ENV-09",
        owner: "agentflow.runtime.journal@1",
        field_name: "source",
        evidence: FieldEvidence::ImplementationObserved,
        derivation_premises: &[],
        authority: FieldAuthority::CandidateOriginated,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal String; source identity vocabulary missing",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "empty-source rule undefined",
            ),
            blocked(ClosureCondition::VersionApplicability, "internal draft"),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "inclusion undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(ClosureCondition::CompatibilityImplications, "undefined"),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no source oracle",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "source identity vocabulary not frozen",
    },
    FieldClosureRecord {
        field_id: "ENV-10",
        owner: "agentflow.runtime.journal@1",
        field_name: "target",
        evidence: FieldEvidence::ImplementationObserved,
        derivation_premises: &[],
        authority: FieldAuthority::CandidateOriginated,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal String; target binding vocabulary missing",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "empty-target rule undefined",
            ),
            blocked(ClosureCondition::VersionApplicability, "internal draft"),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "inclusion undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(ClosureCondition::CompatibilityImplications, "undefined"),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no target oracle",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "target binding vocabulary not frozen",
    },
    FieldClosureRecord {
        field_id: "ENV-11",
        owner: "agentflow.runtime.journal@1",
        field_name: "causation",
        evidence: FieldEvidence::ImplementationObserved,
        derivation_premises: &[],
        authority: FieldAuthority::CandidateOriginated,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal Option<String>; linkage encoding missing",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "None vs missing semantics undecided",
            ),
            blocked(ClosureCondition::VersionApplicability, "internal draft"),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "inclusion undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(ClosureCondition::CompatibilityImplications, "undefined"),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no causation oracle",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "causation linkage encoding undecided",
    },
    FieldClosureRecord {
        field_id: "ENV-12",
        owner: "agentflow.runtime.journal@1",
        field_name: "payload",
        evidence: FieldEvidence::SourceDerived,
        derivation_premises: &[
            "v6 §22.5/§24.5 22-event family",
            "P4 EventPayload closed enum with reducer transitions",
        ],
        authority: FieldAuthority::SemanticReplay,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal 22-variant enum; payload AFIDL missing",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "unit-variant marker not frozen",
            ),
            blocked(ClosureCondition::VersionApplicability, "internal /1-draft"),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(
                ClosureCondition::CanonicalEncoding,
                "Debug encoding is internal; ACE1 payload bytes undefined",
            ),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "payload_digest uses internal SHA-256 over Debug bytes",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "39 reference fields have no wire ABI",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "runtime golden remains draft_blocked",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "22 payload AFIDLs and canonical bytes missing (39 reference fields)",
    },
    FieldClosureRecord {
        field_id: "ENV-13",
        owner: "agentflow.runtime.journal@1",
        field_name: "payload_digest",
        evidence: FieldEvidence::ImplementationObserved,
        derivation_premises: &[],
        authority: FieldAuthority::DigestDedupe,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal [u8;32] bare SHA-256; formal HashV1 wire missing",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            ok(ClosureCondition::DefaultMissingNull),
            blocked(
                ClosureCondition::VersionApplicability,
                "migration from internal SHA-256 needs versioning",
            ),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(
                ClosureCondition::CanonicalEncoding,
                "canonical payload bytes undefined",
            ),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "journal-event-payload domain registered but unused",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "digest algorithm change is a breaking edge",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent payload digest expected",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "must migrate to HashV1 over canonical ACE1 bytes",
    },
    FieldClosureRecord {
        field_id: "ENV-14",
        owner: "agentflow.runtime.journal@1",
        field_name: "dedupe_digest",
        evidence: FieldEvidence::ImplementationObserved,
        derivation_premises: &[],
        authority: FieldAuthority::DigestDedupe,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal [u8;32]; production dedupe byte layout explicitly unclaimed",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            ok(ClosureCondition::DefaultMissingNull),
            blocked(
                ClosureCondition::VersionApplicability,
                "no domain; versioning path undefined",
            ),
            ok(ClosureCondition::ValidationConstraints),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(
                ClosureCondition::CanonicalEncoding,
                "dedupe material not frozen",
            ),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "no registered HashV1 domain for dedupe",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(ClosureCondition::CompatibilityImplications, "undefined"),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no dedupe oracle",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "production dedupe byte layout undefined (P5 explicit non-claim)",
    },
    FieldClosureRecord {
        field_id: "ENV-15",
        owner: "agentflow.runtime.journal@1",
        field_name: "committed_at",
        evidence: FieldEvidence::Unspecified,
        derivation_premises: &[],
        authority: FieldAuthority::CanonicalAcceptanceAssigned,
        verdicts: &[
            ok(ClosureCondition::Name),
            blocked(
                ClosureCondition::SemanticMeaning,
                "commit-order time semantics not normatively defined",
            ),
            blocked(
                ClosureCondition::MachineType,
                "internal Option<u64> placeholder, never wall clock",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            blocked(
                ClosureCondition::DefaultMissingNull,
                "None semantics not frozen",
            ),
            blocked(ClosureCondition::VersionApplicability, "no version policy"),
            blocked(
                ClosureCondition::ValidationConstraints,
                "no time validation rule",
            ),
            ok(ClosureCondition::AssignmentAuthority),
            blocked(ClosureCondition::CanonicalEncoding, "wire bytes undefined"),
            blocked(
                ClosureCondition::IdentityDigestParticipation,
                "inclusion undecided",
            ),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(ClosureCondition::CompatibilityImplications, "undefined"),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no commit-time oracle",
            ),
        ],
        normative_sources: ENVELOPE_SOURCES,
        blocker: "commit time semantics entirely undecided; field retained per v6, not deleted",
    },
];

// ---------------------------------------------------------------------------
// Plan digest material closure records (4)
// ---------------------------------------------------------------------------

const PLAN_SOURCES: &[&str] = &["v6 §24.1", "v6 §24.2", "P3 §C", "P11 §5"];

/// The four PlanCore semantic digest-material components.
pub const PLAN_MATERIAL_CLOSURE: &[FieldClosureRecord] = &[
    FieldClosureRecord {
        field_id: "PLAN-DM-01",
        owner: "agentflow.runtime.plan@1",
        field_name: "semantics_version",
        evidence: FieldEvidence::SourceExplicit,
        derivation_premises: &[],
        authority: FieldAuthority::NotApplicable,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            ok(ClosureCondition::MachineType),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            ok(ClosureCondition::DefaultMissingNull),
            ok(ClosureCondition::VersionApplicability),
            ok(ClosureCondition::ValidationConstraints),
            na(
                ClosureCondition::AssignmentAuthority,
                "digest material is compiler-derived, not acceptance-assigned",
            ),
            blocked(
                ClosureCondition::CanonicalEncoding,
                "plan-core payload edition tag is implementation DRAFT",
            ),
            ok(ClosureCondition::IdentityDigestParticipation),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "payload freeze changes digest values; edge needed",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent plan digest golden",
            ),
        ],
        normative_sources: PLAN_SOURCES,
        blocker: "plan payload layout not normatively frozen",
    },
    FieldClosureRecord {
        field_id: "PLAN-DM-02",
        owner: "agentflow.runtime.plan@1",
        field_name: "semantic_ir_digests",
        evidence: FieldEvidence::SourceDerived,
        derivation_premises: &[
            "v6 §24.2 resolved dependency closure",
            "P3 count-prefixed digest pin ordering in plan_core_payload",
        ],
        authority: FieldAuthority::NotApplicable,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal DigestRefValue list; closure record wire layout draft",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            ok(ClosureCondition::DefaultMissingNull),
            blocked(ClosureCondition::VersionApplicability, "edition tag DRAFT"),
            ok(ClosureCondition::ValidationConstraints),
            na(
                ClosureCondition::AssignmentAuthority,
                "digest material is compiler-derived, not acceptance-assigned",
            ),
            blocked(
                ClosureCondition::CanonicalEncoding,
                "count-prefixed form is implementation-defined",
            ),
            ok(ClosureCondition::IdentityDigestParticipation),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "layout freeze is an identity event",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent closure golden",
            ),
        ],
        normative_sources: PLAN_SOURCES,
        blocker: "closure wire layout remains the DRAFT count-prefixed form",
    },
    FieldClosureRecord {
        field_id: "PLAN-DM-03",
        owner: "agentflow.runtime.plan@1",
        field_name: "lock_graph_digest",
        evidence: FieldEvidence::SourceExplicit,
        derivation_premises: &[],
        authority: FieldAuthority::NotApplicable,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            ok(ClosureCondition::MachineType),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            ok(ClosureCondition::DefaultMissingNull),
            blocked(
                ClosureCondition::VersionApplicability,
                "lock-graph edition tag DRAFT",
            ),
            ok(ClosureCondition::ValidationConstraints),
            na(
                ClosureCondition::AssignmentAuthority,
                "digest material is compiler-derived, not acceptance-assigned",
            ),
            blocked(
                ClosureCondition::CanonicalEncoding,
                "lock-graph payload tag implementation-defined",
            ),
            ok(ClosureCondition::IdentityDigestParticipation),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "distinct domain; freeze edge needed",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent lock-graph golden",
            ),
        ],
        normative_sources: PLAN_SOURCES,
        blocker: "lock-graph payload layout not normatively frozen",
    },
    FieldClosureRecord {
        field_id: "PLAN-DM-04",
        owner: "agentflow.runtime.plan@1",
        field_name: "component_pins",
        evidence: FieldEvidence::SourceDerived,
        derivation_premises: &[
            "v6 §24.3 pinned binding snapshot",
            "P3 resolver component contract pins",
        ],
        authority: FieldAuthority::NotApplicable,
        verdicts: &[
            ok(ClosureCondition::Name),
            ok(ClosureCondition::SemanticMeaning),
            blocked(
                ClosureCondition::MachineType,
                "internal pin list; BindingSnapshot AFIDL missing",
            ),
            ok(ClosureCondition::RequiredOptional),
            ok(ClosureCondition::Cardinality),
            ok(ClosureCondition::DefaultMissingNull),
            blocked(ClosureCondition::VersionApplicability, "edition tag DRAFT"),
            ok(ClosureCondition::ValidationConstraints),
            na(
                ClosureCondition::AssignmentAuthority,
                "digest material is compiler-derived, not acceptance-assigned",
            ),
            blocked(
                ClosureCondition::CanonicalEncoding,
                "pin wire encoding undefined",
            ),
            ok(ClosureCondition::IdentityDigestParticipation),
            ok(ClosureCondition::UnknownFieldHandling),
            blocked(
                ClosureCondition::CompatibilityImplications,
                "snapshot freeze needed",
            ),
            ok(ClosureCondition::NormativeSource),
            blocked(
                ClosureCondition::IndependentOracleEligibility,
                "no independent pin golden",
            ),
        ],
        normative_sources: PLAN_SOURCES,
        blocker: "BindingSnapshot AFIDL missing",
    },
];

// ---------------------------------------------------------------------------
// Per-event closure summary (22)
// ---------------------------------------------------------------------------

/// Machine closure summary for one journal event.
#[derive(Debug, Clone, Copy)]
pub struct EventClosureRecord {
    /// Frozen event name.
    pub event_name: &'static str,
    /// Family position.
    pub family_position: u8,
    /// Number of reference fields currently known.
    pub known_fields: usize,
    /// Number of normative payload fields still missing.
    pub unresolved_fields: usize,
    /// Producer authority description.
    pub producer_authority: &'static str,
    /// Evaluated closure state.
    pub state: FieldClosureState,
    /// Main blocker.
    pub blocker: &'static str,
}

/// The 22 per-event closure summaries.
#[must_use]
pub const fn event_closure_records() -> &'static [EventClosureRecord] {
    // Built from EVENT_PAYLOAD_DRAFTS via the evaluator at first access is
    // not possible in const; the table is therefore explicit and pinned by
    // tests against the P11 draft inventory.
    &[
        EventClosureRecord {
            event_name: "RunStarted",
            family_position: 1,
            known_fields: 0,
            unresolved_fields: 1,
            producer_authority: "run bootstrap, pre-owner",
            state: FieldClosureState::FieldBlocked,
            blocker: "unit payload wire marker undefined",
        },
        EventClosureRecord {
            event_name: "RunPauseRequested",
            family_position: 2,
            known_fields: 0,
            unresolved_fields: 1,
            producer_authority: "owner-gated external request",
            state: FieldClosureState::FieldBlocked,
            blocker: "unit payload marker and NAMING-1 alias",
        },
        EventClosureRecord {
            event_name: "RunResumeRequested",
            family_position: 3,
            known_fields: 0,
            unresolved_fields: 1,
            producer_authority: "owner-gated external request",
            state: FieldClosureState::FieldBlocked,
            blocker: "unit payload marker and NAMING-1 alias",
        },
        EventClosureRecord {
            event_name: "RunCancelRequested",
            family_position: 4,
            known_fields: 0,
            unresolved_fields: 1,
            producer_authority: "owner-gated cooperative cancel",
            state: FieldClosureState::FieldBlocked,
            blocker: "unit payload marker and NAMING-1 alias",
        },
        EventClosureRecord {
            event_name: "MigrationApplied",
            family_position: 5,
            known_fields: 0,
            unresolved_fields: 2,
            producer_authority: "migration boundary",
            state: FieldClosureState::FieldBlocked,
            blocker: "payload schema fully missing",
        },
        EventClosureRecord {
            event_name: "InvocationPreparationOutcome",
            family_position: 6,
            known_fields: 2,
            unresolved_fields: 1,
            producer_authority: "canonical gate acceptance",
            state: FieldClosureState::FieldPartial,
            blocker: "two reference fields lack wire types",
        },
        EventClosureRecord {
            event_name: "TaskAttemptStarted",
            family_position: 7,
            known_fields: 2,
            unresolved_fields: 1,
            producer_authority: "Started Barrier fact",
            state: FieldClosureState::FieldPartial,
            blocker: "worker protocol AFIDL missing",
        },
        EventClosureRecord {
            event_name: "TaskAttemptOutcome",
            family_position: 8,
            known_fields: 5,
            unresolved_fields: 1,
            producer_authority: "canonical terminal observation",
            state: FieldClosureState::FieldPartial,
            blocker: "failure-row vocabulary open",
        },
        EventClosureRecord {
            event_name: "TaskAttemptLost",
            family_position: 9,
            known_fields: 2,
            unresolved_fields: 1,
            producer_authority: "post-start loss path",
            state: FieldClosureState::FieldPartial,
            blocker: "loss taxonomy not frozen",
        },
        EventClosureRecord {
            event_name: "EffectReceiptRecorded",
            family_position: 10,
            known_fields: 3,
            unresolved_fields: 2,
            producer_authority: "dispatch record before provider call",
            state: FieldClosureState::FieldPartial,
            blocker: "secure-runtime receipt AFIDL missing",
        },
        EventClosureRecord {
            event_name: "EffectReconciliationResolved",
            family_position: 11,
            known_fields: 2,
            unresolved_fields: 2,
            producer_authority: "explicit reconciliation",
            state: FieldClosureState::FieldPartial,
            blocker: "reconciliation AFIDL missing",
        },
        EventClosureRecord {
            event_name: "SignalAccepted",
            family_position: 12,
            known_fields: 1,
            unresolved_fields: 1,
            producer_authority: "validated durable ingress",
            state: FieldClosureState::FieldPartial,
            blocker: "cross-epoch correlation rules blocked",
        },
        EventClosureRecord {
            event_name: "TimerFired",
            family_position: 13,
            known_fields: 1,
            unresolved_fields: 1,
            producer_authority: "timer service candidate via gate",
            state: FieldClosureState::FieldPartial,
            blocker: "timer service durability blocked",
        },
        EventClosureRecord {
            event_name: "ObligationResolved",
            family_position: 14,
            known_fields: 2,
            unresolved_fields: 2,
            producer_authority: "runtime obligation evaluation",
            state: FieldClosureState::FieldPartial,
            blocker: "obligation template is a PlanCore publish blocker",
        },
        EventClosureRecord {
            event_name: "ChildStarted",
            family_position: 15,
            known_fields: 1,
            unresolved_fields: 1,
            producer_authority: "single-parent child lifecycle",
            state: FieldClosureState::FieldPartial,
            blocker: "subflow wire binding missing",
        },
        EventClosureRecord {
            event_name: "ChildTerminal",
            family_position: 16,
            known_fields: 3,
            unresolved_fields: 1,
            producer_authority: "single-parent child terminal",
            state: FieldClosureState::FieldPartial,
            blocker: "subflow wire binding missing",
        },
        EventClosureRecord {
            event_name: "SelectCaseChosen",
            family_position: 17,
            known_fields: 2,
            unresolved_fields: 1,
            producer_authority: "in-turn internal decision",
            state: FieldClosureState::FieldPartial,
            blocker: "decision payload AFIDL missing",
        },
        EventClosureRecord {
            event_name: "RaceWinnerChosen",
            family_position: 18,
            known_fields: 2,
            unresolved_fields: 1,
            producer_authority: "in-turn internal decision",
            state: FieldClosureState::FieldPartial,
            blocker: "decision payload AFIDL missing",
        },
        EventClosureRecord {
            event_name: "IterationGuardDecision",
            family_position: 19,
            known_fields: 3,
            unresolved_fields: 1,
            producer_authority: "pure guard evaluation",
            state: FieldClosureState::FieldPartial,
            blocker: "decision payload AFIDL missing",
        },
        EventClosureRecord {
            event_name: "RetryDecision",
            family_position: 20,
            known_fields: 2,
            unresolved_fields: 1,
            producer_authority: "in-turn computation retry decision",
            state: FieldClosureState::FieldPartial,
            blocker: "asymmetric naming mapping; payload AFIDL missing",
        },
        EventClosureRecord {
            event_name: "AttemptRetryDecision",
            family_position: 21,
            known_fields: 3,
            unresolved_fields: 1,
            producer_authority: "in-turn attempt retry decision",
            state: FieldClosureState::FieldPartial,
            blocker: "decision payload AFIDL missing",
        },
        EventClosureRecord {
            event_name: "ManualRecoveryResolution",
            family_position: 22,
            known_fields: 3,
            unresolved_fields: 2,
            producer_authority: "privileged manual resolution",
            state: FieldClosureState::FieldPartial,
            blocker: "audit plane not materialized",
        },
    ]
}

// ---------------------------------------------------------------------------
// Digest Material Manifest
// ---------------------------------------------------------------------------

/// One digest material manifest (P12 task §4.2).
#[derive(Debug, Clone, Copy)]
pub struct DigestMaterialManifest {
    /// HashV1 domain (already registered).
    pub domain: &'static str,
    /// Owning candidate family.
    pub owner: &'static str,
    /// Internal payload schema version tag.
    pub payload_schema_version: &'static str,
    /// Included semantic components, in deterministic order.
    pub included_components: &'static [&'static str],
    /// Excluded non-semantic objects.
    pub excluded_objects: &'static [&'static str],
    /// Whether canonical shape is normatively frozen.
    pub canonical_shape_frozen: bool,
    /// Golden eligibility.
    pub golden_eligible: bool,
    /// Blocker.
    pub blocker: &'static str,
}

/// The two manifests; no new domain is introduced.
pub const DIGEST_MATERIAL_MANIFESTS: &[DigestMaterialManifest] = &[
    DigestMaterialManifest {
        domain: "plan-core",
        owner: "agentflow.runtime.plan@1",
        payload_schema_version: "af-compiler/plan-core-payload@1 (implementation DRAFT)",
        included_components: &[
            "semantics_version",
            "semantic_ir_digests",
            "lock_graph_digest",
            "component_pins",
        ],
        excluded_objects: &[
            "SourceMap",
            "BuildReport/CompileReport",
            "CompilerDiagnostic",
            "presentation/UI fields",
            "WorkerId",
            "RegionId",
            "CredentialLease",
            "physical endpoint instance",
            "operational/physical capacity data",
        ],
        canonical_shape_frozen: false,
        golden_eligible: false,
        blocker: "edition tag must be replaced by a normative payload freeze before any golden",
    },
    DigestMaterialManifest {
        domain: "lock-graph",
        owner: "agentflow.runtime.plan@1",
        payload_schema_version: "af-compiler/lock-graph-payload@1 (implementation DRAFT)",
        included_components: &["edge target digests", "edge dependency digests (sorted)"],
        excluded_objects: &[
            "SourceMap",
            "BuildReport/CompileReport",
            "CompilerDiagnostic",
            "presentation/UI fields",
            "WorkerId",
            "RegionId",
            "CredentialLease",
            "physical endpoint instance",
            "operational/physical capacity data",
        ],
        canonical_shape_frozen: false,
        golden_eligible: false,
        blocker: "lock-graph canonical bytes must be frozen independently of PlanCore",
    },
];

// ---------------------------------------------------------------------------
// Candidate / Canonical authority matrix (P12 task §5.3, 8 rules)
// ---------------------------------------------------------------------------

/// Rejection outcome of one authority matrix rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityRejection {
    /// Rejected with the named stable code.
    Rejected(&'static str),
    /// Enforced structurally (the candidate type cannot represent the field).
    Structural,
}

/// One candidate-authority rule.
#[derive(Debug, Clone, Copy)]
pub struct AuthorityRule {
    /// Rule id AM-1..AM-8.
    pub rule_id: &'static str,
    /// Forbidden candidate behavior.
    pub forbidden_behavior: &'static str,
    /// Rejection mechanism.
    pub rejection: AuthorityRejection,
}

/// The eight authority matrix rules.
pub const CANDIDATE_AUTHORITY_MATRIX: &[AuthorityRule] = &[
    AuthorityRule {
        rule_id: "AM-1",
        forbidden_behavior: "candidate self-assigns canonical journal_seq",
        rejection: AuthorityRejection::Rejected("DCV-012"),
    },
    AuthorityRule {
        rule_id: "AM-2",
        forbidden_behavior: "candidate forges committed event_id",
        rejection: AuthorityRejection::Rejected("DCV-012"),
    },
    AuthorityRule {
        rule_id: "AM-3",
        forbidden_behavior: "candidate forges canonical logical_time",
        rejection: AuthorityRejection::Rejected("DCV-012"),
    },
    AuthorityRule {
        rule_id: "AM-4",
        forbidden_behavior: "candidate forges committed_at",
        rejection: AuthorityRejection::Rejected("DCV-012"),
    },
    AuthorityRule {
        rule_id: "AM-5",
        forbidden_behavior: "candidate declares writer fence authority",
        rejection: AuthorityRejection::Structural,
    },
    AuthorityRule {
        rule_id: "AM-6",
        forbidden_behavior: "candidate carries conflicting run/epoch binding",
        rejection: AuthorityRejection::Rejected("DurabilityError::RunIdentityMismatch"),
    },
    AuthorityRule {
        rule_id: "AM-7",
        forbidden_behavior: "candidate adds an undeclared field to bypass the schema",
        rejection: AuthorityRejection::Rejected("DCV-001"),
    },
    AuthorityRule {
        rule_id: "AM-8",
        forbidden_behavior: "candidate uses an unknown payload variant",
        rejection: AuthorityRejection::Rejected("DurabilityError::UnknownJournalContent"),
    },
];

// ---------------------------------------------------------------------------
// Evaluator and error vocabulary
// ---------------------------------------------------------------------------

/// Field closure validation failures with stable `FCV-*` codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldClosureError {
    /// FCV-001: duplicate field id.
    DuplicateFieldId {
        /// Field id.
        field_id: String,
    },
    /// FCV-002: normative source missing.
    MissingNormativeSource {
        /// Field id.
        field_id: String,
    },
    /// FCV-003: FIELD_CLOSED claimed with a blocked condition.
    ClosedWithBlockedCondition {
        /// Field id.
        field_id: String,
        /// Condition id.
        condition: String,
    },
    /// FCV-004: implementation-only evidence presented as normative.
    EvidenceOverclaim {
        /// Field id.
        field_id: String,
    },
    /// FCV-005: a conflicted field is marked closed.
    ConflictedFieldClosed {
        /// Field id.
        field_id: String,
    },
    /// FCV-006: machine type undecided on a closed field.
    MachineTypeMissing {
        /// Field id.
        field_id: String,
    },
    /// FCV-007: requiredness undecided.
    RequirednessMissing {
        /// Field id.
        field_id: String,
    },
    /// FCV-008: cardinality undecided.
    CardinalityMissing {
        /// Field id.
        field_id: String,
    },
    /// FCV-009: digest inclusion undecided for an applicable field.
    DigestInclusionUndecided {
        /// Field id.
        field_id: String,
    },
    /// FCV-010: field closure presented as machine registration.
    ClosurePresentedAsRegistration {
        /// Field id.
        field_id: String,
    },
    /// FCV-011: NotApplicable/Blocked verdict without a reason.
    VerdictWithoutReason {
        /// Field id.
        field_id: String,
        /// Condition id.
        condition: String,
    },
    /// FCV-012: candidate authority matrix violation.
    AuthorityMatrixViolation {
        /// Rule id.
        rule_id: String,
    },
    /// FCV-013: evaluated state disagrees with the record's evidence.
    StateMismatch {
        /// Field id.
        field_id: String,
    },
    /// FCV-014: SOURCE_DERIVED without derivation premises.
    DerivationWithoutPremises {
        /// Field id.
        field_id: String,
    },
}

impl FieldClosureError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            FieldClosureError::DuplicateFieldId { .. } => "FCV-001",
            FieldClosureError::MissingNormativeSource { .. } => "FCV-002",
            FieldClosureError::ClosedWithBlockedCondition { .. } => "FCV-003",
            FieldClosureError::EvidenceOverclaim { .. } => "FCV-004",
            FieldClosureError::ConflictedFieldClosed { .. } => "FCV-005",
            FieldClosureError::MachineTypeMissing { .. } => "FCV-006",
            FieldClosureError::RequirednessMissing { .. } => "FCV-007",
            FieldClosureError::CardinalityMissing { .. } => "FCV-008",
            FieldClosureError::DigestInclusionUndecided { .. } => "FCV-009",
            FieldClosureError::ClosurePresentedAsRegistration { .. } => "FCV-010",
            FieldClosureError::VerdictWithoutReason { .. } => "FCV-011",
            FieldClosureError::AuthorityMatrixViolation { .. } => "FCV-012",
            FieldClosureError::StateMismatch { .. } => "FCV-013",
            FieldClosureError::DerivationWithoutPremises { .. } => "FCV-014",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            FieldClosureError::DuplicateFieldId { .. } => "duplicate_field_id",
            FieldClosureError::MissingNormativeSource { .. } => "missing_normative_source",
            FieldClosureError::ClosedWithBlockedCondition { .. } => "closed_with_blocked_condition",
            FieldClosureError::EvidenceOverclaim { .. } => "evidence_overclaim",
            FieldClosureError::ConflictedFieldClosed { .. } => "conflicted_field_closed",
            FieldClosureError::MachineTypeMissing { .. } => "machine_type_missing",
            FieldClosureError::RequirednessMissing { .. } => "requiredness_missing",
            FieldClosureError::CardinalityMissing { .. } => "cardinality_missing",
            FieldClosureError::DigestInclusionUndecided { .. } => "digest_inclusion_undecided",
            FieldClosureError::ClosurePresentedAsRegistration { .. } => {
                "closure_presented_as_registration"
            }
            FieldClosureError::VerdictWithoutReason { .. } => "verdict_without_reason",
            FieldClosureError::AuthorityMatrixViolation { .. } => "authority_matrix_violation",
            FieldClosureError::StateMismatch { .. } => "state_mismatch",
            FieldClosureError::DerivationWithoutPremises { .. } => "derivation_without_premises",
        }
    }
}

impl std::fmt::Display for FieldClosureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for FieldClosureError {}

/// Evaluates the closure state of one record from its evidence and verdicts.
#[must_use]
pub fn evaluate_closure(record: &FieldClosureRecord) -> FieldClosureState {
    if record.evidence == FieldEvidence::Conflicted {
        return FieldClosureState::FieldConflicted;
    }
    let has_blocked_core = record.verdicts.iter().any(|verdict| {
        matches!(verdict.status, ConditionStatus::Blocked)
            && matches!(
                verdict.condition,
                ClosureCondition::MachineType
                    | ClosureCondition::CanonicalEncoding
                    | ClosureCondition::IdentityDigestParticipation
                    | ClosureCondition::SemanticMeaning
            )
    });
    let any_blocked = record
        .verdicts
        .iter()
        .any(|verdict| verdict.status == ConditionStatus::Blocked);
    let normative_evidence = matches!(
        record.evidence,
        FieldEvidence::SourceExplicit | FieldEvidence::SourceDerived
    );
    if normative_evidence && !any_blocked {
        FieldClosureState::FieldClosed
    } else if has_blocked_core {
        FieldClosureState::FieldBlocked
    } else {
        FieldClosureState::FieldPartial
    }
}

/// Validates the full embedded closure inventory.
#[must_use]
pub fn validate_closure_inventory() -> Vec<FieldClosureError> {
    let mut errors = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let all_records: Vec<&FieldClosureRecord> = ENVELOPE_CLOSURE
        .iter()
        .chain(PLAN_MATERIAL_CLOSURE.iter())
        .collect();
    for record in &all_records {
        if !seen.insert(record.field_id) {
            errors.push(FieldClosureError::DuplicateFieldId {
                field_id: record.field_id.to_string(),
            });
        }
        if record.normative_sources.is_empty() {
            errors.push(FieldClosureError::MissingNormativeSource {
                field_id: record.field_id.to_string(),
            });
        }
        if record.evidence == FieldEvidence::SourceDerived && record.derivation_premises.is_empty()
        {
            errors.push(FieldClosureError::DerivationWithoutPremises {
                field_id: record.field_id.to_string(),
            });
        }
        if record.evidence == FieldEvidence::Conflicted
            && evaluate_closure(record) != FieldClosureState::FieldConflicted
        {
            errors.push(FieldClosureError::ConflictedFieldClosed {
                field_id: record.field_id.to_string(),
            });
        }
        if record.verdicts.len() != ClosureCondition::all().len() {
            errors.push(FieldClosureError::StateMismatch {
                field_id: format!("{}: expected 15 verdicts", record.field_id),
            });
        }
        for verdict in record.verdicts {
            if verdict.status != ConditionStatus::Confirmed && verdict.reason.trim().is_empty() {
                errors.push(FieldClosureError::VerdictWithoutReason {
                    field_id: record.field_id.to_string(),
                    condition: verdict.condition.id().to_string(),
                });
            }
        }
        // No embedded record may claim FIELD_CLOSED in this phase.
        if evaluate_closure(record) == FieldClosureState::FieldClosed {
            errors.push(FieldClosureError::ClosurePresentedAsRegistration {
                field_id: record.field_id.to_string(),
            });
        }
    }
    errors.extend(validate_event_closure_table());
    errors.extend(validate_authority_matrix());
    errors
}

/// Cross-checks the 22-event table against the P11 draft inventory.
fn validate_event_closure_table() -> Vec<FieldClosureError> {
    let mut errors = Vec::new();
    let records = event_closure_records();
    if records.len() != EVENT_PAYLOAD_DRAFTS.len() {
        errors.push(FieldClosureError::StateMismatch {
            field_id: format!(
                "event table {} != draft inventory {}",
                records.len(),
                EVENT_PAYLOAD_DRAFTS.len()
            ),
        });
    }
    let mut names: BTreeSet<&str> = BTreeSet::new();
    for (draft, summary) in EVENT_PAYLOAD_DRAFTS.iter().zip(records.iter()) {
        if draft.event_name != summary.event_name
            || draft.family_position != summary.family_position
            || draft.fields_known.len() != summary.known_fields
        {
            errors.push(FieldClosureError::StateMismatch {
                field_id: summary.event_name.to_string(),
            });
        }
        if !names.insert(summary.event_name) {
            errors.push(FieldClosureError::DuplicateFieldId {
                field_id: summary.event_name.to_string(),
            });
        }
        // No event can be FIELD_CLOSED while its payload AFIDL is missing.
        if summary.state == FieldClosureState::FieldClosed {
            errors.push(FieldClosureError::ClosurePresentedAsRegistration {
                field_id: summary.event_name.to_string(),
            });
        }
        if summary.blocker.trim().is_empty() {
            errors.push(FieldClosureError::MissingNormativeSource {
                field_id: summary.event_name.to_string(),
            });
        }
    }
    errors
}

/// Verifies the authority matrix against the P11 candidate forbidden list.
fn validate_authority_matrix() -> Vec<FieldClosureError> {
    let mut errors = Vec::new();
    if CANDIDATE_AUTHORITY_MATRIX.len() != 8 {
        errors.push(FieldClosureError::AuthorityMatrixViolation {
            rule_id: "matrix-size".to_string(),
        });
    }
    // AM-1..AM-4 must cover exactly the four P11 forbidden fields.
    let covered: Vec<&str> = CANDIDATE_AUTHORITY_MATRIX
        .iter()
        .filter_map(|rule| match rule.rejection {
            AuthorityRejection::Rejected("DCV-012") => Some(rule.rule_id),
            _ => None,
        })
        .collect();
    if covered.len() != CANDIDATE_FORBIDDEN_FIELDS.len() {
        errors.push(FieldClosureError::AuthorityMatrixViolation {
            rule_id: "AM-1..AM-4 coverage".to_string(),
        });
    }
    for rule in CANDIDATE_AUTHORITY_MATRIX {
        if rule.forbidden_behavior.trim().is_empty() {
            errors.push(FieldClosureError::AuthorityMatrixViolation {
                rule_id: rule.rule_id.to_string(),
            });
        }
    }
    errors
}

/// Closure counts for reporting and readiness integration.
#[must_use]
pub fn closure_counts() -> BTreeMap<FieldClosureState, usize> {
    let mut counts = BTreeMap::new();
    for state in [
        FieldClosureState::FieldClosed,
        FieldClosureState::FieldPartial,
        FieldClosureState::FieldBlocked,
        FieldClosureState::FieldConflicted,
    ] {
        counts.insert(state, 0usize);
    }
    for record in ENVELOPE_CLOSURE.iter().chain(PLAN_MATERIAL_CLOSURE.iter()) {
        *counts.entry(evaluate_closure(record)).or_insert(0) += 1;
    }
    for summary in event_closure_records() {
        *counts.entry(summary.state).or_insert(0) += 1;
    }
    counts
}

/// Asserts the P11 draft envelope inventory still has 15 fields; used by the
/// cross-module consistency test.
#[must_use]
pub fn envelope_inventory_intact() -> bool {
    ENVELOPE_FIELD_DRAFTS.len() == ENVELOPE_CLOSURE.len()
        && ENVELOPE_CLOSURE.len() == 15
        && PLAN_MATERIAL_CLOSURE.len() == PLAN_PAYLOAD_FIELDS.len()
        && event_closure_records().len() == 22
}

/// Re-exports the digest inclusion status for the readiness integration.
#[must_use]
pub fn plan_digest_inclusions() -> [(String, DigestInclusion); 4] {
    let mut out: [(String, DigestInclusion); 4] =
        std::array::from_fn(|_| (String::new(), DigestInclusion::Excluded));
    for (index, field) in PLAN_PAYLOAD_FIELDS.iter().enumerate() {
        out[index] = (field.field_name.to_string(), field.encoding_status);
    }
    out
}

// ---------------------------------------------------------------------------
// P12 machine-readable projection
// ---------------------------------------------------------------------------

const CLOSURE_PROJECTION_SCHEMA: &str = "agentflow.internal.runtime-field-closure/1-draft";

/// Renders the field-closure projection from the embedded records.
#[must_use]
pub fn field_closure_json() -> String {
    let envelope: Vec<serde_json::Value> = ENVELOPE_CLOSURE
        .iter()
        .map(|record| {
            serde_json::json!({
                "field_id": record.field_id,
                "owner": record.owner,
                "field_name": record.field_name,
                "evidence": record.evidence.as_str(),
                "derivation_premises": record.derivation_premises,
                "authority": record.authority.as_str(),
                "evaluated_state": evaluate_closure(record).as_str(),
                "verdicts": record.verdicts.iter().map(|verdict| {
                    serde_json::json!({
                        "condition": verdict.condition.id(),
                        "status": verdict.status.as_str(),
                        "reason": verdict.reason,
                    })
                }).collect::<Vec<_>>(),
                "normative_sources": record.normative_sources,
                "blocker": record.blocker,
            })
        })
        .collect();
    let plan: Vec<serde_json::Value> = PLAN_MATERIAL_CLOSURE
        .iter()
        .map(|record| {
            serde_json::json!({
                "field_id": record.field_id,
                "owner": record.owner,
                "field_name": record.field_name,
                "evidence": record.evidence.as_str(),
                "derivation_premises": record.derivation_premises,
                "authority": record.authority.as_str(),
                "evaluated_state": evaluate_closure(record).as_str(),
                "verdicts": record.verdicts.iter().map(|verdict| {
                    serde_json::json!({
                        "condition": verdict.condition.id(),
                        "status": verdict.status.as_str(),
                        "reason": verdict.reason,
                    })
                }).collect::<Vec<_>>(),
                "normative_sources": record.normative_sources,
                "blocker": record.blocker,
            })
        })
        .collect();
    let events: Vec<serde_json::Value> = event_closure_records()
        .iter()
        .map(|record| {
            serde_json::json!({
                "event_name": record.event_name,
                "family_position": record.family_position,
                "known_fields": record.known_fields,
                "unresolved_fields": record.unresolved_fields,
                "producer_authority": record.producer_authority,
                "state": record.state.as_str(),
                "blocker": record.blocker,
            })
        })
        .collect();
    let manifests: Vec<serde_json::Value> = DIGEST_MATERIAL_MANIFESTS
        .iter()
        .map(|manifest| {
            serde_json::json!({
                "domain": manifest.domain,
                "owner": manifest.owner,
                "payload_schema_version": manifest.payload_schema_version,
                "included_components": manifest.included_components,
                "excluded_objects": manifest.excluded_objects,
                "canonical_shape_frozen": manifest.canonical_shape_frozen,
                "golden_eligible": manifest.golden_eligible,
                "blocker": manifest.blocker,
            })
        })
        .collect();
    let authority: Vec<serde_json::Value> = CANDIDATE_AUTHORITY_MATRIX
        .iter()
        .map(|rule| {
            serde_json::json!({
                "rule_id": rule.rule_id,
                "forbidden_behavior": rule.forbidden_behavior,
                "rejection": match rule.rejection {
                    AuthorityRejection::Rejected(code) => serde_json::json!({ "code": code }),
                    AuthorityRejection::Structural => serde_json::json!({ "structural": true }),
                },
            })
        })
        .collect();
    let counts: serde_json::Map<String, serde_json::Value> = closure_counts()
        .iter()
        .map(|(state, count)| (state.as_str().to_string(), serde_json::Value::from(*count)))
        .collect();
    let projection = serde_json::json!({
        "schema": CLOSURE_PROJECTION_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "field_closure_counts": counts,
        "envelope_fields": envelope,
        "plan_digest_material": plan,
        "event_closure": events,
        "digest_material_manifests": manifests,
        "candidate_authority_matrix": authority,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("closure projection serializes");
    rendered.push('\n');
    rendered
}

/// Schema marker for tests and the committed file.
#[must_use]
pub fn closure_projection_schema() -> &'static str {
    CLOSURE_PROJECTION_SCHEMA
}
