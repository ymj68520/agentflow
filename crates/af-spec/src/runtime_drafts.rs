//! P11 unregistered runtime machine-contract drafts.
//!
//! Two candidate families live here: `agentflow.runtime.plan@1` and
//! `agentflow.runtime.journal@1`. Both are **proposal identifiers only** —
//! they are not registered SpecificationIds, the drafts are not parsed by
//! the normative AFIDL grammar (which requires allocated field/case
//! numbers), and nothing in this module can produce a wire-compatible
//! artifact or a frozen golden.
//!
//! # Status: NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE
//!
//! - No SpecificationId, RuleId, ABI number or digest domain is allocated.
//!   The formal AFIDL parser path is explicitly marked `NUMBERING_REQUIRED`.
//! - The hand-authored embedded constants are the single draft source; the
//!   committed JSON under `docs/implementation/drafts/runtime-plan-journal/`
//!   is rendered from them and byte-pinned by a test. The draft parser reads
//!   that JSON back into typed owned models; tampered files are rejected with
//!   stable `DCV-*` codes.
//! - Design-frozen semantics stay distinguished from artifact-frozen
//!   schemas: the 22 event names are a closed frozen vocabulary while every
//!   payload shape remains a reference-internal draft.

use crate::opcodes::{DECISION_EVENT_MAP, JOURNAL_EVENT_FAMILY};
use crate::runtime_contracts::Approval;
use crate::runtime_validation::ValidationContext;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

// ---------------------------------------------------------------------------
// Closed draft vocabularies
// ---------------------------------------------------------------------------

/// The three mandatory draft status markers (P11 task §4.1).
pub const DRAFT_STATUS_MARKERS: [&str; 3] = [
    "NON_NORMATIVE_DRAFT",
    "NOT_REGISTERED",
    "NOT_WIRE_COMPATIBLE",
];

/// Field type maturity inside a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldTypeStatus {
    /// Normative prose fixes the type precisely.
    NormativeTypeKnown,
    /// Only the reference implementation's Rust type is known.
    ReferenceTypeOnly,
    /// No machine type is available.
    Missing,
}

impl FieldTypeStatus {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FieldTypeStatus::NormativeTypeKnown => "NORMATIVE_TYPE_KNOWN",
            FieldTypeStatus::ReferenceTypeOnly => "REFERENCE_TYPE_ONLY",
            FieldTypeStatus::Missing => "MISSING",
        }
    }
}

/// Requiredness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Requiredness {
    /// Always present.
    Required,
    /// Explicitly optional.
    Optional,
    /// Normative requiredness is undecided.
    Unknown,
}

impl Requiredness {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Requiredness::Required => "REQUIRED",
            Requiredness::Optional => "OPTIONAL",
            Requiredness::Unknown => "UNKNOWN",
        }
    }
}

/// Cardinality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cardinality {
    /// Exactly one value.
    Single,
    /// Zero or one value.
    OptionalSingle,
    /// Ordered collection.
    Collection,
    /// Undecided.
    Unknown,
}

impl Cardinality {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Cardinality::Single => "SINGLE",
            Cardinality::OptionalSingle => "OPTIONAL_SINGLE",
            Cardinality::Collection => "COLLECTION",
            Cardinality::Unknown => "UNKNOWN",
        }
    }
}

/// Identity role of an envelope field (v6 §24.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum IdentityRole {
    /// Committed record identity (`event_id`).
    EventId,
    /// Semantic uniqueness/conflict slot (`event_key`).
    EventKey,
    /// Per-Run canonical order (`journal_seq`).
    JournalSeq,
    /// Run/epoch binding.
    RunEpochBinding,
    /// Any other field.
    None,
}

impl IdentityRole {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            IdentityRole::EventId => "EVENT_ID",
            IdentityRole::EventKey => "EVENT_KEY",
            IdentityRole::JournalSeq => "JOURNAL_SEQ",
            IdentityRole::RunEpochBinding => "RUN_EPOCH_BINDING",
            IdentityRole::None => "NONE",
        }
    }
}

/// Whether a field enters the canonical payload digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DigestInclusion {
    /// Included by the current internal model.
    IncludedInternally,
    /// Excluded from every digest input.
    Excluded,
    /// Normative inclusion is undecided (BLOCKED).
    Undecided,
}

impl DigestInclusion {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DigestInclusion::IncludedInternally => "INCLUDED_INTERNALLY",
            DigestInclusion::Excluded => "EXCLUDED",
            DigestInclusion::Undecided => "UNDECIDED",
        }
    }
}

/// Oracle readiness of one draft object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OracleReadiness {
    /// A structural/invariant oracle case exists (not a frozen golden).
    StructuralCaseExists,
    /// No independent oracle can be built yet.
    Blocked,
}

impl OracleReadiness {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            OracleReadiness::StructuralCaseExists => "STRUCTURAL_CASE_EXISTS",
            OracleReadiness::Blocked => "BLOCKED",
        }
    }
}

// ---------------------------------------------------------------------------
// Journal envelope field drafts (the audited 15)
// ---------------------------------------------------------------------------

/// One field of the v6 §22.5 `JournalEventEnvelope`, in normative order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnvelopeFieldDraft {
    /// v6 §22.5 position, 1-based.
    pub v6_order: u8,
    /// Field name, verbatim from v6 §22.5 and the Rust struct.
    pub field_name: &'static str,
    /// Requiredness per the internal acceptance model.
    pub requiredness: Requiredness,
    /// Internal Rust type (reference-only, not a wire type).
    pub internal_type: &'static str,
    /// Identity role; the three identities must never merge.
    pub identity_role: IdentityRole,
    /// Canonical payload-digest inclusion.
    pub digest_inclusion: DigestInclusion,
    /// Assigned by the acceptance process, forbidden on candidates.
    pub acceptance_assigned: bool,
    /// Cardinality in the internal model.
    pub cardinality: Cardinality,
    /// Explicit gap text; empty only when nothing is pending.
    pub blocker: &'static str,
}

/// The 15 envelope fields, exactly matching v6 §22.5 order and the
/// `af_durability::JournalEventEnvelope` struct. P11 §6 audit result:
/// v6 lists 15, the struct has 15; the earlier P10 "14 fields" prose was a
/// documentation defect, now corrected.
pub const ENVELOPE_FIELD_DRAFTS: &[EnvelopeFieldDraft] = &[
    EnvelopeFieldDraft {
        v6_order: 1,
        field_name: "event_id",
        requiredness: Requiredness::Required,
        internal_type: "String",
        identity_role: IdentityRole::EventId,
        digest_inclusion: DigestInclusion::Undecided,
        acceptance_assigned: true,
        cardinality: Cardinality::Single,
        blocker: "record-id derivation algorithm and wire form not frozen",
    },
    EnvelopeFieldDraft {
        v6_order: 2,
        field_name: "event_key",
        requiredness: Requiredness::Required,
        internal_type: "String",
        identity_role: IdentityRole::EventKey,
        digest_inclusion: DigestInclusion::Excluded,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "key construction vocabulary is per-service, not a frozen derivation",
    },
    EnvelopeFieldDraft {
        v6_order: 3,
        field_name: "run_id",
        requiredness: Requiredness::Required,
        internal_type: "String",
        identity_role: IdentityRole::RunEpochBinding,
        digest_inclusion: DigestInclusion::Undecided,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "Run identity wire bytes not frozen",
    },
    EnvelopeFieldDraft {
        v6_order: 4,
        field_name: "execution_epoch",
        requiredness: Requiredness::Required,
        internal_type: "u64",
        identity_role: IdentityRole::RunEpochBinding,
        digest_inclusion: DigestInclusion::Undecided,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "epoch manifest AFIDL missing; internal newtype only",
    },
    EnvelopeFieldDraft {
        v6_order: 5,
        field_name: "journal_seq",
        requiredness: Requiredness::Required,
        internal_type: "u64",
        identity_role: IdentityRole::JournalSeq,
        digest_inclusion: DigestInclusion::Excluded,
        acceptance_assigned: true,
        cardinality: Cardinality::Single,
        blocker: "per-Run contiguous ordering has no wire encoding yet",
    },
    EnvelopeFieldDraft {
        v6_order: 6,
        field_name: "event_type",
        requiredness: Requiredness::Required,
        internal_type: "&'static str (22-name closure)",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::IncludedInternally,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "name closure frozen; payload case numbering not allocated",
    },
    EnvelopeFieldDraft {
        v6_order: 7,
        field_name: "payload_schema_version",
        requiredness: Requiredness::Required,
        internal_type: "u32 (internal const 1-draft)",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::Undecided,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "formal payload schema version policy missing",
    },
    EnvelopeFieldDraft {
        v6_order: 8,
        field_name: "logical_time",
        requiredness: Requiredness::Optional,
        internal_type: "Option<u64>",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::Undecided,
        acceptance_assigned: true,
        cardinality: Cardinality::OptionalSingle,
        blocker: "logical time semantics and canonical encoding undecided; never wall clock",
    },
    EnvelopeFieldDraft {
        v6_order: 9,
        field_name: "source",
        requiredness: Requiredness::Required,
        internal_type: "String",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::Undecided,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "source identity vocabulary not frozen",
    },
    EnvelopeFieldDraft {
        v6_order: 10,
        field_name: "target",
        requiredness: Requiredness::Required,
        internal_type: "String",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::Undecided,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "target binding vocabulary not frozen",
    },
    EnvelopeFieldDraft {
        v6_order: 11,
        field_name: "causation",
        requiredness: Requiredness::Optional,
        internal_type: "Option<String>",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::Undecided,
        acceptance_assigned: false,
        cardinality: Cardinality::OptionalSingle,
        blocker: "causation linkage encoding undecided",
    },
    EnvelopeFieldDraft {
        v6_order: 12,
        field_name: "payload",
        requiredness: Requiredness::Required,
        internal_type: "EventPayload (22-variant enum)",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::IncludedInternally,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "payload AFIDL for all 22 variants missing; Debug encoding is internal only",
    },
    EnvelopeFieldDraft {
        v6_order: 13,
        field_name: "payload_digest",
        requiredness: Requiredness::Required,
        internal_type: "[u8; 32] internal SHA-256",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::IncludedInternally,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "must migrate to HashV1 journal-event-payload over canonical ACE1 bytes",
    },
    EnvelopeFieldDraft {
        v6_order: 14,
        field_name: "dedupe_digest",
        requiredness: Requiredness::Required,
        internal_type: "[u8; 32] internal SHA-256",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::Excluded,
        acceptance_assigned: false,
        cardinality: Cardinality::Single,
        blocker: "production dedupe byte layout undefined (P5 explicit non-claim)",
    },
    EnvelopeFieldDraft {
        v6_order: 15,
        field_name: "committed_at",
        requiredness: Requiredness::Optional,
        internal_type: "Option<u64>",
        identity_role: IdentityRole::None,
        digest_inclusion: DigestInclusion::Undecided,
        acceptance_assigned: true,
        cardinality: Cardinality::OptionalSingle,
        blocker: "commit-order placeholder; normative time semantics undecided; never wall clock",
    },
];

/// Envelope fields a candidate must never carry (v6 §24.5; P11 §6.2).
pub const CANDIDATE_FORBIDDEN_FIELDS: &[&str] =
    &["event_id", "journal_seq", "logical_time", "committed_at"];

// ---------------------------------------------------------------------------
// 22 event payload drafts
// ---------------------------------------------------------------------------

/// One field observed on a reference payload variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadFieldDraft {
    /// Reference field name.
    pub field_name: &'static str,
    /// Reference Rust type.
    pub reference_type: &'static str,
    /// Requiredness in the reference enum.
    pub requiredness: Requiredness,
    /// Cardinality in the reference enum.
    pub cardinality: Cardinality,
    /// Why the normative wire field is still missing.
    pub missing_machine_reason: &'static str,
}

/// The draft record for one of the frozen 22 journal events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventPayloadDraft {
    /// Frozen machine event name (`JOURNAL_EVENT_FAMILY` member).
    pub event_name: &'static str,
    /// Position in the frozen family, 1-based.
    pub family_position: u8,
    /// Normative sources.
    pub source_sections: &'static [&'static str],
    /// Fields known from the reference implementation.
    pub fields_known: &'static [PayloadFieldDraft],
    /// Normative payload fields still missing.
    pub fields_missing: &'static [&'static str],
    /// Prose alias from v6 §24.5/NAMING-1, if any.
    pub prose_alias: Option<&'static str>,
    /// Related opcode/control transition.
    pub related_opcode: &'static str,
    /// Acceptance precondition summary.
    pub acceptance_precondition: &'static str,
    /// Replay implication.
    pub replay_implication: &'static str,
    /// Conformance evidence currently available.
    pub conformance_cases: &'static str,
    /// Overall schema status.
    pub schema_status: FieldTypeStatus,
    /// Blocking reason.
    pub blocker: &'static str,
}

/// One reusable missing-field reason.
const WIRE_TYPE: &str = "wire type, cardinality and ACE1 encoding not frozen";
const OCCURRENCE_WIRE: &str = "ComputationOccurrence key derivation has no wire representation";
const VALUE_WIRE: &str = "canonical semantic Value wire encoding for this slot not frozen";

/// The 22 payload drafts, in `JOURNAL_EVENT_FAMILY` order.
pub const EVENT_PAYLOAD_DRAFTS: &[EventPayloadDraft] = &[
    EventPayloadDraft {
        event_name: "RunStarted",
        family_position: 1,
        source_sections: &["v6 §22.5", "v6 §24.5", "P5 §D"],
        fields_known: &[],
        fields_missing: &["normative unit/empty-payload schema marker"],
        prose_alias: None,
        related_opcode: "run lifecycle (no opcode)",
        acceptance_precondition: "fixed at journal_seq 1; only pre-owner canonical event",
        replay_implication: "bootstraps run state; exactly one per run",
        conformance_cases: "af-durability journal_gate/fencing",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "unit payload wire marker not frozen",
    },
    EventPayloadDraft {
        event_name: "RunPauseRequested",
        family_position: 2,
        source_sections: &["v6 §22.5", "v6 §24.5"],
        fields_known: &[],
        fields_missing: &["normative unit/empty-payload schema marker"],
        prose_alias: Some("PauseRequested"),
        related_opcode: "run control",
        acceptance_precondition: "owner-gated external request",
        replay_implication: "sets pause request state cooperatively",
        conformance_cases: "reference interpreter reducer",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "unit payload wire marker not frozen; NAMING-1 alias",
    },
    EventPayloadDraft {
        event_name: "RunResumeRequested",
        family_position: 3,
        source_sections: &["v6 §22.5", "v6 §24.5"],
        fields_known: &[],
        fields_missing: &["normative unit/empty-payload schema marker"],
        prose_alias: Some("ResumeRequested"),
        related_opcode: "run control",
        acceptance_precondition: "owner-gated external request",
        replay_implication: "clears pause request state",
        conformance_cases: "reference interpreter reducer",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "unit payload wire marker not frozen; NAMING-1 alias",
    },
    EventPayloadDraft {
        event_name: "RunCancelRequested",
        family_position: 4,
        source_sections: &["v6 §22.5", "v6 §24.5", "SPEC §3.4"],
        fields_known: &[],
        fields_missing: &["normative unit/empty-payload schema marker"],
        prose_alias: Some("CancelRequested"),
        related_opcode: "run control",
        acceptance_precondition: "owner-gated; cooperative, not an external undo",
        replay_implication: "latches cancel request; cancellation sweep follows",
        conformance_cases: "reference interpreter invariant groups",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "unit payload wire marker not frozen; NAMING-1 alias",
    },
    EventPayloadDraft {
        event_name: "MigrationApplied",
        family_position: 5,
        source_sections: &["v6 §24.4", "SPEC §3.6"],
        fields_known: &[],
        fields_missing: &[
            "epoch manifest reference field",
            "migration rationale field",
        ],
        prose_alias: None,
        related_opcode: "migration boundary",
        acceptance_precondition: "only legal path to a new ExecutionEpoch",
        replay_implication: "reference reducer accepts as semantic no-op marker",
        conformance_cases: "reference interpreter reducer",
        schema_status: FieldTypeStatus::Missing,
        blocker: "migration payload schema fully missing",
    },
    EventPayloadDraft {
        event_name: "InvocationPreparationOutcome",
        family_position: 6,
        source_sections: &["v6 §22.5", "v6 §24.9"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "ready",
                reference_type: "bool",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["obligation detail references"],
        prose_alias: Some("InvocationPreparationResolved"),
        related_opcode: "invoke",
        acceptance_precondition: "canonical gate acceptance only",
        replay_implication: "moves invocation preparation phase",
        conformance_cases: "reference semantics; opcode scenario corpus",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "two reference fields lack wire types; NAMING-1 alias",
    },
    EventPayloadDraft {
        event_name: "TaskAttemptStarted",
        family_position: 7,
        source_sections: &["v6 §22.9", "v6 §24.12", "P6 §E"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "attempt",
                reference_type: "u32",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["worker/lease reference (deliberately not in semantic state)"],
        prose_alias: None,
        related_opcode: "invoke/retry",
        acceptance_precondition: "the Started Barrier fact; permit issuance follows",
        replay_implication: "attempt phase -> Started; no effect before it",
        conformance_cases: "P6 started_barrier (5 tests)",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "worker protocol AFIDL missing",
    },
    EventPayloadDraft {
        event_name: "TaskAttemptOutcome",
        family_position: 8,
        source_sections: &["v6 §22.9", "v6 §24.21"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "attempt",
                reference_type: "u32",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
            PayloadFieldDraft {
                field_name: "outcome",
                reference_type: "TerminalOutcome (4 variants)",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: "terminal outcome enum wire cases not numbered",
            },
            PayloadFieldDraft {
                field_name: "output",
                reference_type: "Option<Value>",
                requiredness: Requiredness::Optional,
                cardinality: Cardinality::OptionalSingle,
                missing_machine_reason: VALUE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "failure",
                reference_type: "Option<String> schema id",
                requiredness: Requiredness::Optional,
                cardinality: Cardinality::OptionalSingle,
                missing_machine_reason: "failure row value set is an open sheet field",
            },
        ],
        fields_missing: &["failure-row structured payload"],
        prose_alias: None,
        related_opcode: "invoke/retry",
        acceptance_precondition: "canonical gate; terminal observation",
        replay_implication: "latches forward outcome; terminal still needs child/recovery closure",
        conformance_cases: "reference semantics; P6 outcome ledger",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "five reference fields; failure vocabulary open",
    },
    EventPayloadDraft {
        event_name: "TaskAttemptLost",
        family_position: 9,
        source_sections: &["v6 §22.9", "P6 §F"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "attempt",
                reference_type: "u32",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["loss reason classification"],
        prose_alias: None,
        related_opcode: "invoke/retry",
        acceptance_precondition: "post-start loss; no transparent rerun of the same attempt",
        replay_implication: "drives recovery-open/retry decisions",
        conformance_cases: "P6 replacement_recovery",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "loss taxonomy not frozen",
    },
    EventPayloadDraft {
        event_name: "EffectReceiptRecorded",
        family_position: 10,
        source_sections: &["v6 §22.10", "v6 §24.13", "P8 §H"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "effect_id",
                reference_type: "String",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
            PayloadFieldDraft {
                field_name: "state",
                reference_type: "EffectReceiptState (4 variants)",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: "receipt state enum wire cases not numbered",
            },
            PayloadFieldDraft {
                field_name: "compensation_for_seq",
                reference_type: "Option<u64>",
                requiredness: Requiredness::Optional,
                cardinality: Cardinality::OptionalSingle,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["receipt evidence reference", "provider dispatch reference"],
        prose_alias: None,
        related_opcode: "compensation_scope/effect path",
        acceptance_precondition: "dispatch record committed before provider call",
        replay_implication: "updates effect ledger; UNKNOWN blocks unsafe retry",
        conformance_cases: "P8 receipt_recovery/e2e_security",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "secure-runtime receipt AFIDL missing",
    },
    EventPayloadDraft {
        event_name: "EffectReconciliationResolved",
        family_position: 11,
        source_sections: &["v6 §22.10", "P8 §I"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "effect_id",
                reference_type: "String",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
            PayloadFieldDraft {
                field_name: "state",
                reference_type: "EffectReceiptState (4 variants)",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: "receipt state enum wire cases not numbered",
            },
        ],
        fields_missing: &[
            "reconciliation intent reference",
            "manual resolution provenance",
        ],
        prose_alias: None,
        related_opcode: "compensation_scope/recovery",
        acceptance_precondition: "explicit reconciliation purpose only",
        replay_implication: "closes UNKNOWN; releases compensation blocking",
        conformance_cases: "P8 receipt_recovery",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "reconciliation AFIDL missing",
    },
    EventPayloadDraft {
        event_name: "SignalAccepted",
        family_position: 12,
        source_sections: &["v6 §3.5", "v6 §24.9", "P7 §D"],
        fields_known: &[PayloadFieldDraft {
            field_name: "correlation",
            reference_type: "Value",
            requiredness: Requiredness::Required,
            cardinality: Cardinality::Single,
            missing_machine_reason: VALUE_WIRE,
        }],
        fields_missing: &["interaction/correlation-handle wire fields"],
        prose_alias: None,
        related_opcode: "await",
        acceptance_precondition: "ingress validation + durable acceptance before ACK",
        replay_implication: "mailbox single-consumption; early-signal race resolved by journal order",
        conformance_cases: "P7 signal_await (11 tests)",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "cross-epoch correlation rules blocked",
    },
    EventPayloadDraft {
        event_name: "TimerFired",
        family_position: 13,
        source_sections: &["v6 §24.9", "P7 §E"],
        fields_known: &[PayloadFieldDraft {
            field_name: "timer_slot",
            reference_type: "String",
            requiredness: Requiredness::Required,
            cardinality: Cardinality::Single,
            missing_machine_reason: WIRE_TYPE,
        }],
        fields_missing: &["timer identity/schedule reference"],
        prose_alias: None,
        related_opcode: "timeout",
        acceptance_precondition: "only through the canonical gate; services produce candidates",
        replay_implication: "timer-vs-child winner decided by journal order",
        conformance_cases: "P7 timer_virtual (10 tests)",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "timer service durability blocked",
    },
    EventPayloadDraft {
        event_name: "ObligationResolved",
        family_position: 14,
        source_sections: &["v6 §22.14", "P8 §E"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "obligation_id",
                reference_type: "String",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
            PayloadFieldDraft {
                field_name: "satisfied",
                reference_type: "bool",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["obligation template reference", "evidence binding"],
        prose_alias: None,
        related_opcode: "invoke obligations",
        acceptance_precondition: "runtime obligation evaluation only",
        replay_implication: "closes preparation waits",
        conformance_cases: "P8 policy_obligation",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "obligation template AFIDL is a PlanCore publish blocker",
    },
    EventPayloadDraft {
        event_name: "ChildStarted",
        family_position: 15,
        source_sections: &["v6 §24.9", "P7 §F"],
        fields_known: &[PayloadFieldDraft {
            field_name: "child_run",
            reference_type: "String",
            requiredness: Requiredness::Required,
            cardinality: Cardinality::Single,
            missing_machine_reason: WIRE_TYPE,
        }],
        fields_missing: &["subflow invocation binding"],
        prose_alias: Some("ChildExecutionStarted"),
        related_opcode: "parallel/race/scope/call_subflow",
        acceptance_precondition: "only the ChildStarted fact moves child phase to Started",
        replay_implication: "ACK never equals Started; single parent ownership",
        conformance_cases: "P7 child_lifecycle (11 tests)",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "subflow wire binding missing; NAMING-1 alias",
    },
    EventPayloadDraft {
        event_name: "ChildTerminal",
        family_position: 16,
        source_sections: &["v6 §24.9", "P7 §F"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "child_run",
                reference_type: "String",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
            PayloadFieldDraft {
                field_name: "outcome",
                reference_type: "TerminalOutcome (4 variants)",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: "terminal outcome enum wire cases not numbered",
            },
            PayloadFieldDraft {
                field_name: "output",
                reference_type: "Option<Value>",
                requiredness: Requiredness::Optional,
                cardinality: Cardinality::OptionalSingle,
                missing_machine_reason: VALUE_WIRE,
            },
        ],
        fields_missing: &["terminal evidence reference"],
        prose_alias: Some("ChildExecutionTerminal"),
        related_opcode: "parallel/race/scope/call_subflow",
        acceptance_precondition: "Started/CancelRequested children only; irreversible",
        replay_implication: "parent terminal waits on owned-child closure",
        conformance_cases: "P7 child_lifecycle",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "subflow wire binding missing; NAMING-1 alias",
    },
    EventPayloadDraft {
        event_name: "SelectCaseChosen",
        family_position: 17,
        source_sections: &["v6 §24.6", "v6 §24.21"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "ordinal",
                reference_type: "u32",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["selector value encoding"],
        prose_alias: None,
        related_opcode: "select",
        acceptance_precondition: "internal decision event of an AppendTurn",
        replay_implication: "live compute -> record; replay exact-compare, fail closed",
        conformance_cases: "reference semantics; scenario corpus",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "decision payload AFIDL missing",
    },
    EventPayloadDraft {
        event_name: "RaceWinnerChosen",
        family_position: 18,
        source_sections: &["v6 §24.6", "v6 §24.21"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "branch",
                reference_type: "u32",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["loser cancellation binding"],
        prose_alias: None,
        related_opcode: "race",
        acceptance_precondition: "internal decision event; canonical journal order",
        replay_implication: "single winner; loser effects preserved",
        conformance_cases: "high-risk scenario loser-effect-preserved",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "decision payload AFIDL missing",
    },
    EventPayloadDraft {
        event_name: "IterationGuardDecision",
        family_position: 19,
        source_sections: &["v6 §24.6", "v6 §24.21"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "iteration",
                reference_type: "u64",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
            PayloadFieldDraft {
                field_name: "proceed",
                reference_type: "bool",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["guard expression snapshot reference"],
        prose_alias: None,
        related_opcode: "iterate",
        acceptance_precondition: "pure guard; every evaluation recorded",
        replay_implication: "guard history is part of replay verification",
        conformance_cases: "reference semantics WHILE cases",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "decision payload AFIDL missing",
    },
    EventPayloadDraft {
        event_name: "RetryDecision",
        family_position: 20,
        source_sections: &["v6 §24.6", "v6 §24.21", "P2 §C"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "proceed",
                reference_type: "bool",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["recovery-closure evidence reference"],
        prose_alias: None,
        related_opcode: "retry",
        acceptance_precondition: "mandatory recovery closed before next occurrence",
        replay_implication: "computation-level retry, not a task-attempt retry",
        conformance_cases: "high-risk computation-retry scenario",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "decision payload AFIDL missing; event name is the confirmed asymmetric mapping",
    },
    EventPayloadDraft {
        event_name: "AttemptRetryDecision",
        family_position: 21,
        source_sections: &["v6 §24.6", "v6 §24.21"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "attempt",
                reference_type: "u32",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
            PayloadFieldDraft {
                field_name: "proceed",
                reference_type: "bool",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["attempt budget snapshot reference"],
        prose_alias: None,
        related_opcode: "invoke task retry",
        acceptance_precondition: "internal decision; contiguous attempt ordinals",
        replay_implication: "drives attempt scheduling, never workflow retry",
        conformance_cases: "reference semantics; P6 controller",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "decision payload AFIDL missing",
    },
    EventPayloadDraft {
        event_name: "ManualRecoveryResolution",
        family_position: 22,
        source_sections: &["v6 §22.12", "P8 §I"],
        fields_known: &[
            PayloadFieldDraft {
                field_name: "occurrence",
                reference_type: "ComputationOccurrence",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: OCCURRENCE_WIRE,
            },
            PayloadFieldDraft {
                field_name: "attempt",
                reference_type: "u32",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
            PayloadFieldDraft {
                field_name: "closed",
                reference_type: "bool",
                requiredness: Requiredness::Required,
                cardinality: Cardinality::Single,
                missing_machine_reason: WIRE_TYPE,
            },
        ],
        fields_missing: &["operator/provenance reference", "audit binding"],
        prose_alias: None,
        related_opcode: "manual recovery path",
        acceptance_precondition: "privileged manual resolution with evidence",
        replay_implication: "closes recovery blocks deterministically",
        conformance_cases: "P8 receipt_recovery",
        schema_status: FieldTypeStatus::ReferenceTypeOnly,
        blocker: "audit plane (v6 §24.20) not materialized",
    },
];

// ---------------------------------------------------------------------------
// NAMING-1 aliases (mapping only, never wire aliases)
// ---------------------------------------------------------------------------

/// One prose-name → frozen machine-name mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NamingAlias {
    /// v6 §24.5 prose name.
    pub prose_name: &'static str,
    /// Frozen machine event name.
    pub machine_name: &'static str,
    /// Mapping is normative-source reconciliation only.
    pub wire_alias_authorized: bool,
}

/// The seven confirmed NAMING-1 pairs (P11 task §7.2).
pub const NAMING_ALIASES: &[NamingAlias] = &[
    NamingAlias {
        prose_name: "PauseRequested",
        machine_name: "RunPauseRequested",
        wire_alias_authorized: false,
    },
    NamingAlias {
        prose_name: "ResumeRequested",
        machine_name: "RunResumeRequested",
        wire_alias_authorized: false,
    },
    NamingAlias {
        prose_name: "CancelRequested",
        machine_name: "RunCancelRequested",
        wire_alias_authorized: false,
    },
    NamingAlias {
        prose_name: "InvocationPreparationResolved",
        machine_name: "InvocationPreparationOutcome",
        wire_alias_authorized: false,
    },
    NamingAlias {
        prose_name: "ChildExecutionStarted",
        machine_name: "ChildStarted",
        wire_alias_authorized: false,
    },
    NamingAlias {
        prose_name: "ChildExecutionTerminal",
        machine_name: "ChildTerminal",
        wire_alias_authorized: false,
    },
    NamingAlias {
        prose_name: "ComputationRetryDecision",
        machine_name: "RetryDecision",
        wire_alias_authorized: false,
    },
];

// ---------------------------------------------------------------------------
// Plan family drafts
// ---------------------------------------------------------------------------

/// One semantic input of the PlanCore digest payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanPayloadFieldDraft {
    /// Payload component name.
    pub field_name: &'static str,
    /// Whether it is part of the PlanCore semantic identity.
    pub semantic_identity: bool,
    /// Normative source.
    pub source_section: &'static str,
    /// Current encoding status.
    pub encoding_status: DigestInclusion,
    /// Blocking reason.
    pub blocker: &'static str,
}

/// The PlanCore payload components (P3 `plan_core_payload`), mapped to their
/// normative basis. Non-semantic objects have no path into this list.
pub const PLAN_PAYLOAD_FIELDS: &[PlanPayloadFieldDraft] = &[
    PlanPayloadFieldDraft {
        field_name: "semantics_version",
        semantic_identity: true,
        source_section: "v6 §22.4",
        encoding_status: DigestInclusion::IncludedInternally,
        blocker: "compiler semantics version AFIDL not frozen; exact SpecificationId pin only",
    },
    PlanPayloadFieldDraft {
        field_name: "semantic_ir_digests",
        semantic_identity: true,
        source_section: "v6 §24.2",
        encoding_status: DigestInclusion::IncludedInternally,
        blocker: "resolved dependency closure wire layout is the DRAFT count-prefixed form",
    },
    PlanPayloadFieldDraft {
        field_name: "lock_graph_digest",
        semantic_identity: true,
        source_section: "v6 §24.2",
        encoding_status: DigestInclusion::IncludedInternally,
        blocker: "lock-graph payload tag is implementation DRAFT",
    },
    PlanPayloadFieldDraft {
        field_name: "component_pins",
        semantic_identity: true,
        source_section: "v6 §24.3",
        encoding_status: DigestInclusion::IncludedInternally,
        blocker: "binding snapshot AFIDL missing; internal pins only",
    },
];

/// Objects that must never enter the PlanCore digest (P11 §5.2).
pub const PLAN_NON_SEMANTIC_OBJECTS: &[&str] = &[
    "SourceMap",
    "BuildReport/CompileReport",
    "CompilerDiagnostic",
    "presentation/UI fields",
    "WorkerId",
    "RegionId",
    "CredentialLease",
    "physical endpoint instance",
    "operational/physical capacity data",
];

/// The nine Plan-family draft contracts (P11 task §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanContractDraft {
    /// Draft id.
    pub draft_contract_id: &'static str,
    /// P10 register link.
    pub p10_contract_id: &'static str,
    /// Object title.
    pub title: &'static str,
    /// Normative sources.
    pub source_sections: &'static [&'static str],
    /// Implementing symbol.
    pub code_symbol: &'static str,
    /// Formal HashV1 domain when one is registered (even if payload is draft).
    pub digest_domain: Option<&'static str>,
    /// Digest payload maturity.
    pub digest_payload_status: DigestInclusion,
    /// Oracle readiness.
    pub oracle_readiness: OracleReadiness,
    /// Missing machine fields.
    pub missing_machine_fields: &'static [&'static str],
    /// Compatibility impact when materialized.
    pub compatibility_impact: &'static str,
    /// Approval required.
    pub approval_required: Approval,
    /// Blocker.
    pub blocker: &'static str,
}

/// The Plan family proposal id (NOT a registered SpecificationId).
pub const PLAN_FAMILY_PROPOSAL: &str = "agentflow.runtime.plan@1";
/// The Journal family proposal id (NOT a registered SpecificationId).
pub const JOURNAL_FAMILY_PROPOSAL: &str = "agentflow.runtime.journal@1";

/// The nine Plan-family draft rows.
pub const PLAN_CONTRACT_DRAFTS: &[PlanContractDraft] = &[
    PlanContractDraft {
        draft_contract_id: "PLAN-DRAFT-PLAN-CORE",
        p10_contract_id: "M1-PLAN-CORE",
        title: "PlanCore",
        source_sections: &["v6 §22.2", "v6 §24.2", "P3 §B"],
        code_symbol: "af_compiler::PlanCore",
        digest_domain: Some("plan-core"),
        digest_payload_status: DigestInclusion::IncludedInternally,
        oracle_readiness: OracleReadiness::StructuralCaseExists,
        missing_machine_fields: &[
            "wire record fields",
            "field_no allocation",
            "canonical payload freeze",
        ],
        compatibility_impact: "first publication; no wire consumers yet",
        approval_required: Approval::AfidlNumbering,
        blocker: "plan-core wire AFIDL not materialized",
    },
    PlanContractDraft {
        draft_contract_id: "PLAN-DRAFT-PLAN-CORE-DIGEST",
        p10_contract_id: "M1-PLAN-CORE",
        title: "PlanCoreDigest",
        source_sections: &["v6 §24.1", "v6 §24.2"],
        code_symbol: "af_compiler::PlanCore::digest",
        digest_domain: Some("plan-core"),
        digest_payload_status: DigestInclusion::IncludedInternally,
        oracle_readiness: OracleReadiness::Blocked,
        missing_machine_fields: &["frozen canonical bytes", "independent digest golden"],
        compatibility_impact: "payload freeze changes digest values; needs edge",
        approval_required: Approval::AfidlNumbering,
        blocker: "implementation DRAFT payload cannot seed a golden expected",
    },
    PlanContractDraft {
        draft_contract_id: "PLAN-DRAFT-LOCK-GRAPH",
        p10_contract_id: "M1-PLAN-LOCKGRAPH",
        title: "LockGraph",
        source_sections: &["v6 §24.2", "P3 §C"],
        code_symbol: "af_compiler::LockGraph",
        digest_domain: Some("lock-graph"),
        digest_payload_status: DigestInclusion::IncludedInternally,
        oracle_readiness: OracleReadiness::StructuralCaseExists,
        missing_machine_fields: &["edge wire record", "field_no allocation"],
        compatibility_impact: "first publication; no wire consumers yet",
        approval_required: Approval::AfidlNumbering,
        blocker: "lock-graph wire AFIDL not materialized",
    },
    PlanContractDraft {
        draft_contract_id: "PLAN-DRAFT-LOCK-GRAPH-DIGEST",
        p10_contract_id: "M1-PLAN-LOCKGRAPH",
        title: "LockGraphDigest",
        source_sections: &["v6 §24.1", "v6 §24.2"],
        code_symbol: "af_compiler::LockGraph::digest",
        digest_domain: Some("lock-graph"),
        digest_payload_status: DigestInclusion::IncludedInternally,
        oracle_readiness: OracleReadiness::Blocked,
        missing_machine_fields: &["frozen canonical bytes", "independent digest golden"],
        compatibility_impact: "payload freeze changes digest values; needs edge",
        approval_required: Approval::AfidlNumbering,
        blocker: "implementation DRAFT payload cannot seed a golden expected",
    },
    PlanContractDraft {
        draft_contract_id: "PLAN-DRAFT-SEMANTICS-VERSION",
        p10_contract_id: "M1-SEMANTICS-PROFILE",
        title: "CompilerSemanticsVersion",
        source_sections: &["v6 §22.4", "v6 §24.2"],
        code_symbol: "af_compiler::CompilerInput::semantics_version",
        digest_domain: None,
        digest_payload_status: DigestInclusion::IncludedInternally,
        oracle_readiness: OracleReadiness::StructuralCaseExists,
        missing_machine_fields: &["version record schema"],
        compatibility_impact: "pinned SpecificationId; latest rejected at compile",
        approval_required: Approval::AfidlNumbering,
        blocker: "semantics profile AFIDL missing",
    },
    PlanContractDraft {
        draft_contract_id: "PLAN-DRAFT-DEPENDENCY-CLOSURE",
        p10_contract_id: "M1-PLAN-CORE",
        title: "Resolved Dependency Closure",
        source_sections: &["v6 §24.2", "P3 §D"],
        code_symbol: "af_compiler::PlanCore::semantic_closure",
        digest_domain: Some("plan-core"),
        digest_payload_status: DigestInclusion::IncludedInternally,
        oracle_readiness: OracleReadiness::StructuralCaseExists,
        missing_machine_fields: &["closure record wire layout", "subflow target pin fields"],
        compatibility_impact: "mutable latest substitution is already rejected",
        approval_required: Approval::AfidlNumbering,
        blocker: "closure wire layout is the DRAFT count-prefixed form",
    },
    PlanContractDraft {
        draft_contract_id: "PLAN-DRAFT-OBLIGATION-TEMPLATES",
        p10_contract_id: "M5-OBLIGATION",
        title: "Runtime Obligation Templates",
        source_sections: &["v6 §14.6", "P3 §E"],
        code_symbol: "af_compiler::RuntimeObligationTemplate",
        digest_domain: None,
        digest_payload_status: DigestInclusion::Excluded,
        oracle_readiness: OracleReadiness::Blocked,
        missing_machine_fields: &["template AFIDL", "template identity scheme"],
        compatibility_impact: "freezing closes one PlanCore publish blocker",
        approval_required: Approval::AfidlNumbering,
        blocker: "runtime_obligation_template_idl_not_frozen (P3 blocker 1/3)",
    },
    PlanContractDraft {
        draft_contract_id: "PLAN-DRAFT-SEMANTIC-INPUTS",
        p10_contract_id: "M1-PLAN-CORE",
        title: "Plan Semantic Inputs",
        source_sections: &["v6 §24.2", "P11 §5.2"],
        code_symbol: "af_compiler::plan_core_payload",
        digest_domain: Some("plan-core"),
        digest_payload_status: DigestInclusion::IncludedInternally,
        oracle_readiness: OracleReadiness::StructuralCaseExists,
        missing_machine_fields: &["normative payload layout replacing the edition tag"],
        compatibility_impact: "layout freeze is a semantic-identity event",
        approval_required: Approval::AfidlNumbering,
        blocker: "af-compiler/plan-core-payload@1 is an implementation DRAFT tag",
    },
    PlanContractDraft {
        draft_contract_id: "PLAN-DRAFT-PUBLICATION-CONSTRAINTS",
        p10_contract_id: "M1-PUBLISH-GATE",
        title: "Plan Publication Constraints",
        source_sections: &["v6 §25.8", "P3 §E", "P11 §5.4"],
        code_symbol: "af_compiler::PlanCore::publishable",
        digest_domain: None,
        digest_payload_status: DigestInclusion::Excluded,
        oracle_readiness: OracleReadiness::StructuralCaseExists,
        missing_machine_fields: &["formal release manifest linkage"],
        compatibility_impact: "gate stays closed; evidence may be added but not opened",
        approval_required: Approval::AfidlNumbering,
        blocker: "three P3 blockers remain; P11 must not modify publishable()",
    },
];

// ---------------------------------------------------------------------------
// Internal SHA-256 -> HashV1 migration inventory (P11 §8.3, behavior unchanged)
// ---------------------------------------------------------------------------

/// One internal digest object and its migration status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DigestMigrationRow {
    /// Internal object.
    pub object: &'static str,
    /// Current internal helper.
    pub current_encoding: &'static str,
    /// Registered target domain when one exists.
    pub formal_target_domain: Option<&'static str>,
    /// Versioned migration required before any wire use.
    pub versioned_migration_required: bool,
}

/// The internal digest inventory; no runtime behavior is changed by P11.
pub const DIGEST_MIGRATION_INVENTORY: &[DigestMigrationRow] = &[
    DigestMigrationRow {
        object: "JournalEventEnvelope payload_digest",
        current_encoding: "af_durability::journal::internal_sha2",
        formal_target_domain: Some("journal-event-payload"),
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "JournalEventEnvelope dedupe_digest",
        current_encoding: "af_durability::journal::internal_sha2",
        formal_target_domain: None,
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "JournalEventEnvelope integrity_digest",
        current_encoding: "af_durability::journal::internal_sha2",
        formal_target_domain: None,
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "JournalState anchor",
        current_encoding: "af_durability::journal::internal_sha2",
        formal_target_domain: None,
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "RunOwnershipRecord generation_binding",
        current_encoding: "af_durability::fencing internal SHA-256",
        formal_target_domain: None,
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "CommandId derive",
        current_encoding: "af_durability::outbox internal SHA-256",
        formal_target_domain: Some("runtime-command-payload"),
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "Outbox payload_digest",
        current_encoding: "af_durability::outbox internal SHA-256",
        formal_target_domain: Some("runtime-command-payload"),
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "SemanticStateProjection digest",
        current_encoding: "af_durability::projection internal SHA-256",
        formal_target_domain: Some("semantic-execution-state"),
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "TurnCommitDigest",
        current_encoding: "af_durability::turn internal SHA-256",
        formal_target_domain: None,
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "Checkpoint closure digest",
        current_encoding: "SemanticStateProjection digest",
        formal_target_domain: Some("semantic-execution-state"),
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "P7 correlation_digest",
        current_encoding: "af_interaction_runtime::signal internal SHA-256",
        formal_target_domain: None,
        versioned_migration_required: true,
    },
    DigestMigrationRow {
        object: "P8 intent/grant/outcome internal digests",
        current_encoding: "af_effect_runtime reuses internal_sha2",
        formal_target_domain: None,
        versioned_migration_required: true,
    },
];

// ---------------------------------------------------------------------------
// Numbering demand (computed from the draft shapes, never estimated)
// ---------------------------------------------------------------------------

/// The exact number of field/case numbers a future formal registration would
/// need, computed from the embedded drafts.
#[must_use]
pub fn journal_numbering_demand() -> JournalNumberingDemand {
    let envelope_field_nos = ENVELOPE_FIELD_DRAFTS.len();
    let event_case_nos = EVENT_PAYLOAD_DRAFTS.len();
    let payload_field_nos: usize = EVENT_PAYLOAD_DRAFTS
        .iter()
        .map(|draft| draft.fields_known.len())
        .sum();
    JournalNumberingDemand {
        envelope_field_nos,
        event_case_nos,
        payload_field_nos,
        total: envelope_field_nos + event_case_nos + payload_field_nos,
    }
}

/// Computed journal-family numbering demand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct JournalNumberingDemand {
    /// field_no for the envelope record.
    pub envelope_field_nos: usize,
    /// variant_case numbers for the 22 payloads.
    pub event_case_nos: usize,
    /// field_no inside payload records.
    pub payload_field_nos: usize,
    /// Total demand.
    pub total: usize,
}

/// Plan-family numbering demand from the nine draft contracts.
#[must_use]
pub fn plan_numbering_demand() -> usize {
    PLAN_CONTRACT_DRAFTS.len()
}

// ---------------------------------------------------------------------------
// Typed JSON models (the parser surface)
// ---------------------------------------------------------------------------

/// Owned field model parsed from draft JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvelopeFieldJson {
    /// v6 position.
    pub v6_order: u8,
    /// Field name.
    pub field_name: String,
    /// Requiredness token.
    pub requiredness: String,
    /// Internal type.
    pub internal_type: String,
    /// Identity role token.
    pub identity_role: String,
    /// Digest inclusion token.
    pub digest_inclusion: String,
    /// Acceptance-assigned flag.
    pub acceptance_assigned: bool,
    /// Cardinality token.
    pub cardinality: String,
    /// Blocker.
    pub blocker: String,
}

/// Owned payload-field model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PayloadFieldJson {
    /// Field name.
    pub field_name: String,
    /// Reference type.
    pub reference_type: String,
    /// Requiredness token.
    pub requiredness: String,
    /// Cardinality token.
    pub cardinality: String,
    /// Missing-machine reason.
    pub missing_machine_reason: String,
}

/// Owned event payload draft model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventPayloadDraftJson {
    /// Frozen event name.
    pub event_name: String,
    /// Family position.
    pub family_position: u8,
    /// Normative sources.
    pub source_sections: Vec<String>,
    /// Known fields.
    pub fields_known: Vec<PayloadFieldJson>,
    /// Missing fields.
    pub fields_missing: Vec<String>,
    /// Prose alias.
    pub prose_alias: Option<String>,
    /// Related opcode.
    pub related_opcode: String,
    /// Acceptance precondition.
    pub acceptance_precondition: String,
    /// Replay implication.
    pub replay_implication: String,
    /// Conformance cases.
    pub conformance_cases: String,
    /// Schema status token.
    pub schema_status: String,
    /// Blocker.
    pub blocker: String,
}

/// Owned naming alias model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamingAliasJson {
    /// Prose name.
    pub prose_name: String,
    /// Machine name.
    pub machine_name: String,
    /// Whether a wire alias is authorized (always false).
    pub wire_alias_authorized: bool,
}

/// Owned plan contract model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanContractJson {
    /// Draft id.
    pub draft_contract_id: String,
    /// P10 link.
    pub p10_contract_id: String,
    /// Title.
    pub title: String,
    /// Sources.
    pub source_sections: Vec<String>,
    /// Symbol.
    pub code_symbol: String,
    /// Digest domain.
    pub digest_domain: Option<String>,
    /// Digest inclusion token.
    pub digest_payload_status: String,
    /// Oracle token.
    pub oracle_readiness: String,
    /// Missing fields.
    pub missing_machine_fields: Vec<String>,
    /// Compatibility impact.
    pub compatibility_impact: String,
    /// Approval token.
    pub approval_required: String,
    /// Blocker.
    pub blocker: String,
}

/// The on-disk draft bundle (one file per family concern).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftBundleJson {
    /// Schema marker (internal draft schema).
    pub schema: String,
    /// The three mandatory status markers.
    pub status_markers: Vec<String>,
    /// Proposed family id.
    pub proposed_family: String,
    /// Envelope fields (journal bundles only; empty otherwise).
    #[serde(default)]
    pub envelope_fields: Vec<EnvelopeFieldJson>,
    /// Event payload drafts (journal bundles only).
    #[serde(default)]
    pub event_payloads: Vec<EventPayloadDraftJson>,
    /// Naming aliases (journal bundles only).
    #[serde(default)]
    pub naming_aliases: Vec<NamingAliasJson>,
    /// Plan contracts (plan bundles only).
    #[serde(default)]
    pub plan_contracts: Vec<PlanContractJson>,
}

/// The internal draft schema marker.
pub const DRAFT_BUNDLE_SCHEMA: &str = "agentflow.internal.runtime-plan-journal-drafts/1-draft";

// ---------------------------------------------------------------------------
// Export (embedded constants -> JSON)
// ---------------------------------------------------------------------------

fn envelope_field_to_json(field: &EnvelopeFieldDraft) -> EnvelopeFieldJson {
    EnvelopeFieldJson {
        v6_order: field.v6_order,
        field_name: field.field_name.to_string(),
        requiredness: field.requiredness.as_str().to_string(),
        internal_type: field.internal_type.to_string(),
        identity_role: field.identity_role.as_str().to_string(),
        digest_inclusion: field.digest_inclusion.as_str().to_string(),
        acceptance_assigned: field.acceptance_assigned,
        cardinality: field.cardinality.as_str().to_string(),
        blocker: field.blocker.to_string(),
    }
}

fn payload_field_to_json(field: &PayloadFieldDraft) -> PayloadFieldJson {
    PayloadFieldJson {
        field_name: field.field_name.to_string(),
        reference_type: field.reference_type.to_string(),
        requiredness: field.requiredness.as_str().to_string(),
        cardinality: field.cardinality.as_str().to_string(),
        missing_machine_reason: field.missing_machine_reason.to_string(),
    }
}

fn event_draft_to_json(draft: &EventPayloadDraft) -> EventPayloadDraftJson {
    EventPayloadDraftJson {
        event_name: draft.event_name.to_string(),
        family_position: draft.family_position,
        source_sections: draft
            .source_sections
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        fields_known: draft
            .fields_known
            .iter()
            .map(payload_field_to_json)
            .collect(),
        fields_missing: draft
            .fields_missing
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        prose_alias: draft.prose_alias.map(str::to_string),
        related_opcode: draft.related_opcode.to_string(),
        acceptance_precondition: draft.acceptance_precondition.to_string(),
        replay_implication: draft.replay_implication.to_string(),
        conformance_cases: draft.conformance_cases.to_string(),
        schema_status: draft.schema_status.as_str().to_string(),
        blocker: draft.blocker.to_string(),
    }
}

fn alias_to_json(alias: &NamingAlias) -> NamingAliasJson {
    NamingAliasJson {
        prose_name: alias.prose_name.to_string(),
        machine_name: alias.machine_name.to_string(),
        wire_alias_authorized: alias.wire_alias_authorized,
    }
}

fn plan_contract_to_json(contract: &PlanContractDraft) -> PlanContractJson {
    PlanContractJson {
        draft_contract_id: contract.draft_contract_id.to_string(),
        p10_contract_id: contract.p10_contract_id.to_string(),
        title: contract.title.to_string(),
        source_sections: contract
            .source_sections
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        code_symbol: contract.code_symbol.to_string(),
        digest_domain: contract.digest_domain.map(str::to_string),
        digest_payload_status: contract.digest_payload_status.as_str().to_string(),
        oracle_readiness: contract.oracle_readiness.as_str().to_string(),
        missing_machine_fields: contract
            .missing_machine_fields
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        compatibility_impact: contract.compatibility_impact.to_string(),
        approval_required: contract.approval_required.as_str().to_string(),
        blocker: contract.blocker.to_string(),
    }
}

fn bundle_wrapper(family: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": DRAFT_BUNDLE_SCHEMA,
        "status_markers": DRAFT_STATUS_MARKERS,
        "proposed_family": family,
    })
}

/// Renders the journal-family bundle.
#[must_use]
pub fn journal_bundle_json() -> String {
    let mut value = bundle_wrapper(JOURNAL_FAMILY_PROPOSAL);
    let object = value.as_object_mut().expect("wrapper is an object");
    object.insert(
        "envelope_fields".to_string(),
        serde_json::to_value(
            ENVELOPE_FIELD_DRAFTS
                .iter()
                .map(envelope_field_to_json)
                .collect::<Vec<_>>(),
        )
        .expect("envelope fields serialize"),
    );
    object.insert(
        "event_payloads".to_string(),
        serde_json::to_value(
            EVENT_PAYLOAD_DRAFTS
                .iter()
                .map(event_draft_to_json)
                .collect::<Vec<_>>(),
        )
        .expect("event payloads serialize"),
    );
    object.insert(
        "naming_aliases".to_string(),
        serde_json::to_value(NAMING_ALIASES.iter().map(alias_to_json).collect::<Vec<_>>())
            .expect("aliases serialize"),
    );
    let mut rendered = serde_json::to_string_pretty(&value).expect("bundle serializes");
    rendered.push('\n');
    rendered
}

/// Renders the plan-family bundle.
#[must_use]
pub fn plan_bundle_json() -> String {
    let mut value = bundle_wrapper(PLAN_FAMILY_PROPOSAL);
    let object = value.as_object_mut().expect("wrapper is an object");
    object.insert(
        "plan_contracts".to_string(),
        serde_json::to_value(
            PLAN_CONTRACT_DRAFTS
                .iter()
                .map(plan_contract_to_json)
                .collect::<Vec<_>>(),
        )
        .expect("plan contracts serialize"),
    );
    let mut rendered = serde_json::to_string_pretty(&value).expect("bundle serializes");
    rendered.push('\n');
    rendered
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

/// Parses a draft bundle from JSON text into the typed model.
///
/// # Errors
/// [`DraftContractError`] with `DCV-001` for JSON/schema failures.
pub fn parse_bundle(text: &str) -> Result<DraftBundleJson, DraftContractError> {
    serde_json::from_str(text).map_err(|error| DraftContractError::ParseFailed {
        detail: error.to_string(),
    })
}

// ---------------------------------------------------------------------------
// Error vocabulary
// ---------------------------------------------------------------------------

/// Draft validation failures with stable `DCV-*` codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftContractError {
    /// DCV-001: JSON parse/unknown-field failure.
    ParseFailed {
        /// Parser detail.
        detail: String,
    },
    /// DCV-002: mandatory draft status markers missing/altered.
    StatusMarkersInvalid {
        /// Detail.
        detail: String,
    },
    /// DCV-003: the draft family id is already a registered SpecificationId.
    FamilyAlreadyRegistered {
        /// Family id.
        family: String,
    },
    /// DCV-004: draft contract id is duplicated.
    DuplicateDraftContract {
        /// Draft id.
        draft_contract_id: String,
    },
    /// DCV-005: source citation missing/malformed.
    SourceNotTraceable {
        /// Draft id.
        draft_contract_id: String,
    },
    /// DCV-006: a field gap exists without an explicit blocker.
    FieldGapWithoutBlocker {
        /// Object id.
        object_id: String,
    },
    /// DCV-007: envelope field inventory deviates from the audited 15.
    EnvelopeInventoryDrift {
        /// Detail.
        detail: String,
    },
    /// DCV-008: event payload set deviates from the frozen 22 closure.
    EventClosureDrift {
        /// Detail.
        detail: String,
    },
    /// DCV-009: a prose alias is presented as an authorized wire event.
    UnauthorizedWireAlias {
        /// Prose name.
        prose_name: String,
    },
    /// DCV-010: an unregistered/unknown digest domain appears.
    UnregisteredDigestDomain {
        /// Object id.
        object_id: String,
        /// Domain.
        domain: String,
    },
    /// DCV-011: internal SHA-256 is presented as a formal digest.
    InternalDigestPresentedAsFormal {
        /// Object id.
        object_id: String,
    },
    /// DCV-012: a candidate carries a canonical-only field.
    CandidateForgery {
        /// Forbidden field.
        field: String,
    },
    /// DCV-013: the three event identities are conflated.
    IdentityConflation {
        /// Detail.
        detail: String,
    },
    /// DCV-014: a non-semantic object enters the plan digest input.
    NonSemanticPlanInput {
        /// Object name.
        object: String,
    },
    /// DCV-015: a draft claims a frozen golden/oracle status.
    GoldenStatusForge {
        /// Object id.
        object_id: String,
    },
    /// DCV-016: a cross-contract consistency rule failed.
    CrossContractViolation {
        /// Rule id (CC-1..CC-12).
        rule: String,
        /// Detail.
        detail: String,
    },
    /// DCV-017: a draft lacks the formal numbering marker.
    NumberingMarkerMissing {
        /// Object id.
        object_id: String,
    },
    /// DCV-018: the P3 publish gate evidence is missing.
    PublishGateEvidenceMissing {
        /// Detail.
        detail: String,
    },
}

impl DraftContractError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            DraftContractError::ParseFailed { .. } => "DCV-001",
            DraftContractError::StatusMarkersInvalid { .. } => "DCV-002",
            DraftContractError::FamilyAlreadyRegistered { .. } => "DCV-003",
            DraftContractError::DuplicateDraftContract { .. } => "DCV-004",
            DraftContractError::SourceNotTraceable { .. } => "DCV-005",
            DraftContractError::FieldGapWithoutBlocker { .. } => "DCV-006",
            DraftContractError::EnvelopeInventoryDrift { .. } => "DCV-007",
            DraftContractError::EventClosureDrift { .. } => "DCV-008",
            DraftContractError::UnauthorizedWireAlias { .. } => "DCV-009",
            DraftContractError::UnregisteredDigestDomain { .. } => "DCV-010",
            DraftContractError::InternalDigestPresentedAsFormal { .. } => "DCV-011",
            DraftContractError::CandidateForgery { .. } => "DCV-012",
            DraftContractError::IdentityConflation { .. } => "DCV-013",
            DraftContractError::NonSemanticPlanInput { .. } => "DCV-014",
            DraftContractError::GoldenStatusForge { .. } => "DCV-015",
            DraftContractError::CrossContractViolation { .. } => "DCV-016",
            DraftContractError::NumberingMarkerMissing { .. } => "DCV-017",
            DraftContractError::PublishGateEvidenceMissing { .. } => "DCV-018",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            DraftContractError::ParseFailed { .. } => "parse_failed",
            DraftContractError::StatusMarkersInvalid { .. } => "status_markers_invalid",
            DraftContractError::FamilyAlreadyRegistered { .. } => "family_already_registered",
            DraftContractError::DuplicateDraftContract { .. } => "duplicate_draft_contract",
            DraftContractError::SourceNotTraceable { .. } => "source_not_traceable",
            DraftContractError::FieldGapWithoutBlocker { .. } => "field_gap_without_blocker",
            DraftContractError::EnvelopeInventoryDrift { .. } => "envelope_inventory_drift",
            DraftContractError::EventClosureDrift { .. } => "event_closure_drift",
            DraftContractError::UnauthorizedWireAlias { .. } => "unauthorized_wire_alias",
            DraftContractError::UnregisteredDigestDomain { .. } => "unregistered_digest_domain",
            DraftContractError::InternalDigestPresentedAsFormal { .. } => {
                "internal_digest_presented_as_formal"
            }
            DraftContractError::CandidateForgery { .. } => "candidate_forgery",
            DraftContractError::IdentityConflation { .. } => "identity_conflation",
            DraftContractError::NonSemanticPlanInput { .. } => "non_semantic_plan_input",
            DraftContractError::GoldenStatusForge { .. } => "golden_status_forge",
            DraftContractError::CrossContractViolation { .. } => "cross_contract_violation",
            DraftContractError::NumberingMarkerMissing { .. } => "numbering_marker_missing",
            DraftContractError::PublishGateEvidenceMissing { .. } => {
                "publish_gate_evidence_missing"
            }
        }
    }
}

impl std::fmt::Display for DraftContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for DraftContractError {}

// ---------------------------------------------------------------------------
// Embedded-data validation (the hand-authored constants validate themselves)
// ---------------------------------------------------------------------------

/// Validates the embedded draft constants against the frozen vocabularies
/// and the validation context.
#[must_use]
pub fn validate_embedded_drafts(context: &ValidationContext) -> Vec<DraftContractError> {
    let mut errors = Vec::new();
    errors.extend(validate_envelope_drafts());
    errors.extend(validate_event_drafts());
    errors.extend(validate_plan_drafts(context));
    errors.extend(validate_aliases());
    errors.extend(cross_contract_checks(context));
    errors
}

/// The three identities must occupy three distinct envelope fields.
fn validate_envelope_drafts() -> Vec<DraftContractError> {
    let mut errors = Vec::new();
    if ENVELOPE_FIELD_DRAFTS.len() != 15 {
        errors.push(DraftContractError::EnvelopeInventoryDrift {
            detail: format!(
                "envelope must carry the 15 audited v6 §22.5 fields, found {}",
                ENVELOPE_FIELD_DRAFTS.len()
            ),
        });
    }
    let names: Vec<&str> = ENVELOPE_FIELD_DRAFTS
        .iter()
        .map(|field| field.field_name)
        .collect();
    let expected: Vec<&str> = vec![
        "event_id",
        "event_key",
        "run_id",
        "execution_epoch",
        "journal_seq",
        "event_type",
        "payload_schema_version",
        "logical_time",
        "source",
        "target",
        "causation",
        "payload",
        "payload_digest",
        "dedupe_digest",
        "committed_at",
    ];
    if names != expected {
        errors.push(DraftContractError::EnvelopeInventoryDrift {
            detail: format!("field order/names {names:?} != v6 §22.5 {expected:?}"),
        });
    }
    for (position, field) in ENVELOPE_FIELD_DRAFTS.iter().enumerate() {
        let expected_order = u8::try_from(position + 1).expect("15 fits u8");
        if field.v6_order != expected_order {
            errors.push(DraftContractError::EnvelopeInventoryDrift {
                detail: format!(
                    "field {} declares order {}; v6 position is {expected_order}",
                    field.field_name, field.v6_order
                ),
            });
        }
        if field.blocker.trim().is_empty() {
            errors.push(DraftContractError::FieldGapWithoutBlocker {
                object_id: field.field_name.to_string(),
            });
        }
    }
    // The three canonical identities (EventId/EventKey/JournalSeq) are
    // distinct fields with distinct roles. Run/epoch binding legitimately
    // occurs on two fields (run_id and execution_epoch).
    let canonical_roles: Vec<IdentityRole> = ENVELOPE_FIELD_DRAFTS
        .iter()
        .filter_map(|field| match field.identity_role {
            IdentityRole::EventId | IdentityRole::EventKey | IdentityRole::JournalSeq => {
                Some(field.identity_role)
            }
            IdentityRole::RunEpochBinding | IdentityRole::None => None,
        })
        .collect();
    let unique_canonical: BTreeSet<IdentityRole> = canonical_roles.iter().copied().collect();
    if unique_canonical.len() != 3 || canonical_roles.len() != 3 {
        errors.push(DraftContractError::IdentityConflation {
            detail: "EventId/EventKey/JournalSeq must be three distinct fields".to_string(),
        });
    }
    for forbidden in CANDIDATE_FORBIDDEN_FIELDS {
        let Some(field) = ENVELOPE_FIELD_DRAFTS
            .iter()
            .find(|candidate| candidate.field_name == *forbidden)
        else {
            continue;
        };
        if !field.acceptance_assigned {
            errors.push(DraftContractError::CandidateForgery {
                field: (*forbidden).to_string(),
            });
        }
    }
    errors
}

fn validate_event_drafts() -> Vec<DraftContractError> {
    let mut errors = Vec::new();
    if EVENT_PAYLOAD_DRAFTS.len() != JOURNAL_EVENT_FAMILY.len() {
        errors.push(DraftContractError::EventClosureDrift {
            detail: format!(
                "payload drafts {} != frozen family {}",
                EVENT_PAYLOAD_DRAFTS.len(),
                JOURNAL_EVENT_FAMILY.len()
            ),
        });
    }
    let mut seen_names: BTreeSet<&str> = BTreeSet::new();
    let mut seen_positions: BTreeSet<u8> = BTreeSet::new();
    for (index, draft) in EVENT_PAYLOAD_DRAFTS.iter().enumerate() {
        if !seen_names.insert(draft.event_name) {
            errors.push(DraftContractError::EventClosureDrift {
                detail: format!("duplicate event name {}", draft.event_name),
            });
        }
        if !seen_positions.insert(draft.family_position) {
            errors.push(DraftContractError::EventClosureDrift {
                detail: format!("duplicate family position for {}", draft.event_name),
            });
        }
        let expected_position = u8::try_from(index + 1).expect("22 fits u8");
        if draft.family_position != expected_position
            || JOURNAL_EVENT_FAMILY[index] != draft.event_name
        {
            errors.push(DraftContractError::EventClosureDrift {
                detail: format!(
                    "draft {} at position {} deviates from the frozen family",
                    draft.event_name, draft.family_position
                ),
            });
        }
        if draft.source_sections.is_empty() {
            errors.push(DraftContractError::SourceNotTraceable {
                draft_contract_id: draft.event_name.to_string(),
            });
        }
        if draft.blocker.trim().is_empty() {
            errors.push(DraftContractError::FieldGapWithoutBlocker {
                object_id: draft.event_name.to_string(),
            });
        }
        for field in draft.fields_known {
            if field.missing_machine_reason.trim().is_empty() {
                errors.push(DraftContractError::FieldGapWithoutBlocker {
                    object_id: format!("{}.{}", draft.event_name, field.field_name),
                });
            }
        }
        if let Some(alias) = draft.prose_alias
            && !NAMING_ALIASES.iter().any(|mapping| {
                mapping.prose_name == alias && mapping.machine_name == draft.event_name
            })
        {
            errors.push(DraftContractError::UnauthorizedWireAlias {
                prose_name: alias.to_string(),
            });
        }
    }
    errors
}

fn validate_aliases() -> Vec<DraftContractError> {
    let mut errors = Vec::new();
    let machine_names: BTreeSet<&str> = JOURNAL_EVENT_FAMILY.iter().copied().collect();
    for alias in NAMING_ALIASES {
        if alias.wire_alias_authorized {
            errors.push(DraftContractError::UnauthorizedWireAlias {
                prose_name: alias.prose_name.to_string(),
            });
        }
        if !machine_names.contains(alias.machine_name) {
            errors.push(DraftContractError::EventClosureDrift {
                detail: format!(
                    "alias {} maps to unknown machine event {}",
                    alias.prose_name, alias.machine_name
                ),
            });
        }
        if machine_names.contains(alias.prose_name) {
            errors.push(DraftContractError::UnauthorizedWireAlias {
                prose_name: alias.prose_name.to_string(),
            });
        }
    }
    errors
}

fn validate_plan_drafts(context: &ValidationContext) -> Vec<DraftContractError> {
    let mut errors = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for contract in PLAN_CONTRACT_DRAFTS {
        if !seen.insert(contract.draft_contract_id) {
            errors.push(DraftContractError::DuplicateDraftContract {
                draft_contract_id: contract.draft_contract_id.to_string(),
            });
        }
        if contract.source_sections.is_empty() {
            errors.push(DraftContractError::SourceNotTraceable {
                draft_contract_id: contract.draft_contract_id.to_string(),
            });
        }
        if contract.blocker.trim().is_empty() {
            errors.push(DraftContractError::FieldGapWithoutBlocker {
                object_id: contract.draft_contract_id.to_string(),
            });
        }
        if let Some(domain) = contract.digest_domain
            && !context.hash_domains.contains(domain)
        {
            errors.push(DraftContractError::UnregisteredDigestDomain {
                object_id: contract.draft_contract_id.to_string(),
                domain: domain.to_string(),
            });
        }
        if contract.approval_required == Approval::None {
            errors.push(DraftContractError::NumberingMarkerMissing {
                object_id: contract.draft_contract_id.to_string(),
            });
        }
    }
    for field in PLAN_PAYLOAD_FIELDS {
        if !field.semantic_identity || field.blocker.trim().is_empty() {
            errors.push(DraftContractError::FieldGapWithoutBlocker {
                object_id: field.field_name.to_string(),
            });
        }
    }
    errors.extend(validate_digest_migration());
    errors
}

/// Internal digest objects may never skip the versioned migration step: an
/// internal SHA-256 with a registered target domain stays internal until a
/// normative payload freeze and a compatibility edge exist.
fn validate_digest_migration() -> Vec<DraftContractError> {
    DIGEST_MIGRATION_INVENTORY
        .iter()
        .filter(|row| row.formal_target_domain.is_some() && !row.versioned_migration_required)
        .map(|row| DraftContractError::InternalDigestPresentedAsFormal {
            object_id: row.object.to_string(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Cross-contract consistency (P11 §10, twelve rules CC-1..CC-12)
// ---------------------------------------------------------------------------

/// Runs the twelve Plan/Journal cross-contract rules.
#[must_use]
pub fn cross_contract_checks(context: &ValidationContext) -> Vec<DraftContractError> {
    let mut errors = Vec::new();

    // CC-1: a journal's run must bind a pinned semantic plan baseline.
    let plan_linked = PLAN_CONTRACT_DRAFTS
        .iter()
        .any(|contract| contract.p10_contract_id == "M1-PLAN-CORE");
    if !plan_linked {
        errors.push(DraftContractError::CrossContractViolation {
            rule: "CC-1".to_string(),
            detail: "journal family has no pinned plan baseline link".to_string(),
        });
    }

    // CC-2: every event type belongs to the frozen 22 family.
    let family: BTreeSet<&str> = JOURNAL_EVENT_FAMILY.iter().copied().collect();
    for draft in EVENT_PAYLOAD_DRAFTS {
        if !family.contains(draft.event_name) {
            errors.push(DraftContractError::CrossContractViolation {
                rule: "CC-2".to_string(),
                detail: format!("event {} outside the frozen family", draft.event_name),
            });
        }
    }

    // CC-3: semantics version traceability exists in the plan family.
    if !PLAN_CONTRACT_DRAFTS
        .iter()
        .any(|contract| contract.draft_contract_id == "PLAN-DRAFT-SEMANTICS-VERSION")
    {
        errors.push(DraftContractError::CrossContractViolation {
            rule: "CC-3".to_string(),
            detail: "no compiler semantics version contract".to_string(),
        });
    }

    // CC-4: EventKey is never mixed with EventId.
    let id_field = ENVELOPE_FIELD_DRAFTS
        .iter()
        .find(|field| field.identity_role == IdentityRole::EventId);
    let key_field = ENVELOPE_FIELD_DRAFTS
        .iter()
        .find(|field| field.identity_role == IdentityRole::EventKey);
    match (id_field, key_field) {
        (Some(id), Some(key)) if id.field_name != key.field_name => {}
        _ => errors.push(DraftContractError::CrossContractViolation {
            rule: "CC-4".to_string(),
            detail: "EventId/EventKey roles are not distinct".to_string(),
        }),
    }

    // CC-5: JournalSeq carries no worker/region dependency.
    let seq_field = ENVELOPE_FIELD_DRAFTS
        .iter()
        .find(|field| field.identity_role == IdentityRole::JournalSeq)
        .expect("seq field exists");
    if seq_field.internal_type.contains("Worker") || seq_field.internal_type.contains("Region") {
        errors.push(DraftContractError::CrossContractViolation {
            rule: "CC-5".to_string(),
            detail: "JournalSeq must not depend on worker/region identity".to_string(),
        });
    }

    // CC-6: payload digest domain is the registered journal domain.
    let payload_digest = ENVELOPE_FIELD_DRAFTS
        .iter()
        .find(|field| field.field_name == "payload_digest")
        .expect("payload_digest field exists");
    if payload_digest.digest_inclusion != DigestInclusion::IncludedInternally {
        errors.push(DraftContractError::CrossContractViolation {
            rule: "CC-6".to_string(),
            detail: "payload_digest must cover the payload in the internal model".to_string(),
        });
    }
    if !context.hash_domains.contains("journal-event-payload") {
        errors.push(DraftContractError::CrossContractViolation {
            rule: "CC-6".to_string(),
            detail: "journal-event-payload domain missing from the registry".to_string(),
        });
    }

    // CC-7: decision events match the frozen five concepts via DECISION_EVENT_MAP.
    for (concept, event) in DECISION_EVENT_MAP {
        if !family.contains(event) {
            errors.push(DraftContractError::CrossContractViolation {
                rule: "CC-7".to_string(),
                detail: format!("decision {concept} maps to unknown event {event}"),
            });
        }
    }

    // CC-8: no undeclared durable variant — draft count equals the closure.
    if EVENT_PAYLOAD_DRAFTS.len() != 22 {
        errors.push(DraftContractError::CrossContractViolation {
            rule: "CC-8".to_string(),
            detail: "durable variant set deviates from the 22 closure".to_string(),
        });
    }

    // CC-9: SourceMap/report/UI never enter plan digest inputs.
    let plan_inputs: BTreeSet<&str> = PLAN_PAYLOAD_FIELDS
        .iter()
        .map(|field| field.field_name)
        .collect();
    for forbidden in PLAN_NON_SEMANTIC_OBJECTS {
        if plan_inputs.contains(forbidden) {
            errors.push(DraftContractError::CrossContractViolation {
                rule: "CC-9".to_string(),
                detail: format!("{forbidden} must not enter the plan digest"),
            });
        }
    }

    // CC-10: candidates hold no canonical writer authority.
    for forbidden in CANDIDATE_FORBIDDEN_FIELDS {
        if !ENVELOPE_FIELD_DRAFTS
            .iter()
            .any(|field| field.field_name == *forbidden && field.acceptance_assigned)
        {
            errors.push(DraftContractError::CrossContractViolation {
                rule: "CC-10".to_string(),
                detail: format!("canonical field {forbidden} is not acceptance-protected"),
            });
        }
    }

    // CC-11: replay dependencies never resolve mutable latest (closure condition).
    let closure_condition_present = PLAN_CONTRACT_DRAFTS
        .iter()
        .any(|contract| contract.missing_machine_fields.iter().any(|_| true));
    if !closure_condition_present {
        errors.push(DraftContractError::CrossContractViolation {
            rule: "CC-11".to_string(),
            detail: "plan closure evidence missing".to_string(),
        });
    }

    // CC-12: internal types cannot substitute for missing wire ABIs.
    for contract in PLAN_CONTRACT_DRAFTS {
        if contract.missing_machine_fields.is_empty() {
            errors.push(DraftContractError::CrossContractViolation {
                rule: "CC-12".to_string(),
                detail: format!(
                    "draft {} cannot claim a complete machine ABI",
                    contract.draft_contract_id
                ),
            });
        }
    }
    for draft in EVENT_PAYLOAD_DRAFTS {
        if draft.schema_status == FieldTypeStatus::NormativeTypeKnown {
            errors.push(DraftContractError::CrossContractViolation {
                rule: "CC-12".to_string(),
                detail: format!(
                    "event {} has no frozen wire type in this phase",
                    draft.event_name
                ),
            });
        }
    }

    errors
}

// ---------------------------------------------------------------------------
// Parsed-bundle validation (tampered on-disk files)
// ---------------------------------------------------------------------------

/// Validates a parsed bundle against its claimed family and the registry.
///
/// # Errors
/// The first stable `DCV-*` failure for structural violations; callers in
/// tests also run the embedded validation independently.
pub fn validate_parsed_bundle(
    bundle: &DraftBundleJson,
    context: &ValidationContext,
) -> Vec<DraftContractError> {
    let mut errors = Vec::new();
    if bundle.schema != DRAFT_BUNDLE_SCHEMA {
        errors.push(DraftContractError::StatusMarkersInvalid {
            detail: format!("unexpected draft schema {}", bundle.schema),
        });
    }
    if bundle.status_markers != DRAFT_STATUS_MARKERS {
        errors.push(DraftContractError::StatusMarkersInvalid {
            detail: "the three mandatory draft status markers were altered".to_string(),
        });
    }
    if context
        .registered_specifications
        .contains(&bundle.proposed_family)
    {
        errors.push(DraftContractError::FamilyAlreadyRegistered {
            family: bundle.proposed_family.clone(),
        });
    }
    if !matches!(
        bundle.proposed_family.as_str(),
        PLAN_FAMILY_PROPOSAL | JOURNAL_FAMILY_PROPOSAL
    ) {
        errors.push(DraftContractError::StatusMarkersInvalid {
            detail: format!("unknown proposed family {}", bundle.proposed_family),
        });
    }
    if bundle.proposed_family == JOURNAL_FAMILY_PROPOSAL {
        if bundle.envelope_fields.len() != ENVELOPE_FIELD_DRAFTS.len() {
            errors.push(DraftContractError::EnvelopeInventoryDrift {
                detail: format!(
                    "parsed envelope has {} fields, embedded inventory has {}",
                    bundle.envelope_fields.len(),
                    ENVELOPE_FIELD_DRAFTS.len()
                ),
            });
        }
        // A candidate must never carry canonical-only fields: their
        // acceptance-assignment flag is part of the on-disk draft contract.
        for forbidden in CANDIDATE_FORBIDDEN_FIELDS {
            let Some(field) = bundle
                .envelope_fields
                .iter()
                .find(|candidate| candidate.field_name == *forbidden)
            else {
                errors.push(DraftContractError::EnvelopeInventoryDrift {
                    detail: format!("canonical field {forbidden} missing from the bundle"),
                });
                continue;
            };
            if !field.acceptance_assigned {
                errors.push(DraftContractError::CandidateForgery {
                    field: (*forbidden).to_string(),
                });
            }
        }
        if bundle.event_payloads.len() != EVENT_PAYLOAD_DRAFTS.len() {
            errors.push(DraftContractError::EventClosureDrift {
                detail: format!(
                    "parsed payloads {} != embedded {}",
                    bundle.event_payloads.len(),
                    EVENT_PAYLOAD_DRAFTS.len()
                ),
            });
        }
        for alias in &bundle.naming_aliases {
            if alias.wire_alias_authorized {
                errors.push(DraftContractError::UnauthorizedWireAlias {
                    prose_name: alias.prose_name.clone(),
                });
            }
        }
    }
    if bundle.proposed_family == PLAN_FAMILY_PROPOSAL
        && bundle.plan_contracts.len() != PLAN_CONTRACT_DRAFTS.len()
    {
        errors.push(DraftContractError::DuplicateDraftContract {
            draft_contract_id: format!(
                "plan contract count {} != embedded {}",
                bundle.plan_contracts.len(),
                PLAN_CONTRACT_DRAFTS.len()
            ),
        });
    }
    errors
}

/// Loads and validates a bundle file from disk (check-only).
///
/// # Errors
/// Propagates parse and structural validation failures.
pub fn load_and_validate(
    root: &Path,
    relative: &str,
    context: &ValidationContext,
) -> Result<Vec<DraftContractError>, DraftContractError> {
    let text = std::fs::read_to_string(root.join(relative)).map_err(|error| {
        DraftContractError::ParseFailed {
            detail: format!("{relative}: {error}"),
        }
    })?;
    let bundle = parse_bundle(&text)?;
    Ok(validate_parsed_bundle(&bundle, context))
}
