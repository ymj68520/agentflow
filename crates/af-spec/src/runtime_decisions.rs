//! P13 normative decision dossier and registration dependency DAG.
//!
//! Twelve open machine-schema decisions (ND-01..ND-12) are recorded with
//! their normative basis, candidate choices and impacts. Nothing here is
//! RATIFIED: a recommendation is never a decision, and multi-candidate
//! questions keep all candidates visible instead of silently selecting one.
//!
//! # Status: REVIEW DOSSIER / NOT A NORMATIVE REGISTER

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

// ---------------------------------------------------------------------------
// Decision vocabulary
// ---------------------------------------------------------------------------

/// Decision lifecycle status (internal review states).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DecisionStatus {
    /// Open; multiple viable candidates may exist.
    Open,
    /// Enough evidence exists for a normative review batch.
    ReadyForNormativeReview,
    /// Blocked on missing normative source.
    BlockedMissingSource,
    /// Blocked on an external authorization.
    ApprovalRequired,
}

impl DecisionStatus {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DecisionStatus::Open => "OPEN",
            DecisionStatus::ReadyForNormativeReview => "READY_FOR_NORMATIVE_REVIEW",
            DecisionStatus::BlockedMissingSource => "BLOCKED_MISSING_SOURCE",
            DecisionStatus::ApprovalRequired => "APPROVAL_REQUIRED",
        }
    }
}

/// One viable candidate for a normative decision.
#[derive(Debug, Clone, Copy)]
pub struct DecisionCandidate {
    /// Candidate label.
    pub label: &'static str,
    /// Semantic difference against alternatives.
    pub semantic_difference: &'static str,
    /// Canonical bytes impact.
    pub bytes_impact: &'static str,
    /// Compatibility impact.
    pub compatibility_impact: &'static str,
}

/// One entry of the ND dossier.
#[derive(Debug, Clone, Copy)]
pub struct NormativeDecision {
    /// Stable id ND-01..ND-12.
    pub decision_id: &'static str,
    /// Title.
    pub title: &'static str,
    /// Normative source citations.
    pub normative_sources: &'static [&'static str],
    /// Constraints already frozen.
    pub frozen_constraints: &'static [&'static str],
    /// The precise open question.
    pub open_question: &'static str,
    /// Viable candidates.
    pub candidates: &'static [DecisionCandidate],
    /// Recommendation (never RATIFIED).
    pub recommendation: &'static str,
    /// Authorization required to close the decision.
    pub authorization: &'static str,
    /// Current review status.
    pub status: DecisionStatus,
    /// Related test/diagnostic evidence.
    pub related_tests: &'static [&'static str],
}

/// The twelve normative decisions (P13 task §8).
pub const NORMATIVE_DECISIONS: &[NormativeDecision] = &[
    NormativeDecision {
        decision_id: "ND-01",
        title: "PlanCore Payload Schema",
        normative_sources: &["v6 §24.2", "P3 §C", "P11 §5"],
        frozen_constraints: &[
            "plan-core domain registered",
            "four semantic components identified",
            "9-class non-semantic exclusion list",
        ],
        open_question: "formal record fields, ordering, version tag and canonical bytes for the plan-core payload",
        candidates: &[
            DecisionCandidate {
                label: "freeze current edition-tag layout",
                semantic_difference: "keeps count-prefixed \\0-separated draft",
                bytes_impact: "implementation DRAFT becomes normative; no migration",
                compatibility_impact: "low, but freezes an un-reviewed ad-hoc layout",
            },
            DecisionCandidate {
                label: "ACE1 record with allocated field_no",
                semantic_difference: "schema-directed canonical JSON record",
                bytes_impact: "different bytes from the current draft",
                compatibility_impact: "requires AFIDL numbering + compatibility edge",
            },
        ],
        recommendation: "ACE1 record after field-level AFIDL; do not ratify the edition tag",
        authorization: "AFIDL_NUMBERING",
        status: DecisionStatus::ApprovalRequired,
        related_tests: &[
            "p12_*",
            "table_order_and_source_order_do_not_change_the_plan_digest",
        ],
    },
    NormativeDecision {
        decision_id: "ND-02",
        title: "LockGraph Payload Schema",
        normative_sources: &["v6 §24.2", "P3 §C"],
        frozen_constraints: &[
            "lock-graph domain registered",
            "edges sorted by target digest key",
        ],
        open_question: "edge record type, dependency ordering and duplicate-edge rule",
        candidates: &[
            DecisionCandidate {
                label: "freeze current edge/dependency digest triples",
                semantic_difference: "count-prefixed digest list",
                bytes_impact: "draft layout becomes normative",
                compatibility_impact: "low but unreviewed",
            },
            DecisionCandidate {
                label: "ACE1 list-of-records with field numbering",
                semantic_difference: "explicit edge record schema",
                bytes_impact: "new canonical bytes",
                compatibility_impact: "edge needed; duplicate rule must be specified",
            },
        ],
        recommendation: "ACE1 list-of-records; specify duplicate dependency rejection explicitly",
        authorization: "AFIDL_NUMBERING",
        status: DecisionStatus::ApprovalRequired,
        related_tests: &["p12_domain_separation_holds_for_identical_bytes"],
    },
    NormativeDecision {
        decision_id: "ND-03",
        title: "Journal Envelope Canonical Shape",
        normative_sources: &["v6 §22.5", "v6 §24.5", "P11 §6", "P12 §D"],
        frozen_constraints: &[
            "15 fields audited one-to-one",
            "three distinct identities",
            "four acceptance-assigned fields",
        ],
        open_question: "formal machine types and requiredness of all 15 fields",
        candidates: &[
            DecisionCandidate {
                label: "single 15-field ACE1 record",
                semantic_difference: "flat normative envelope",
                bytes_impact: "definitive envelope bytes",
                compatibility_impact: "first publication; internal struct already matches",
            },
            DecisionCandidate {
                label: "split candidate/envelope records",
                semantic_difference: "explicit two-type boundary",
                bytes_impact: "two canonical shapes",
                compatibility_impact: "stronger candidate forgery protection; more records",
            },
        ],
        recommendation: "two-type split (candidate material vs committed envelope) per §5.1, envelope keeps 15 fields",
        authorization: "AFIDL_NUMBERING",
        status: DecisionStatus::ApprovalRequired,
        related_tests: &[
            "envelope_has_exactly_the_15_audited_fields_in_v6_order",
            "AM-1..AM-8",
        ],
    },
    NormativeDecision {
        decision_id: "ND-04",
        title: "Journal Event Payload Shape (22)",
        normative_sources: &["v6 §22.5", "v6 §24.21", "P11 §7", "P12 §E"],
        frozen_constraints: &[
            "22-name closure",
            "39 reference fields inventoried",
            "NAMING-1 mapping",
        ],
        open_question: "machine types, variant case numbers and versions for all 22 payloads",
        candidates: &[DecisionCandidate {
            label: "22 ACE1 variants with per-event records",
            semantic_difference: "closed tagged union",
            bytes_impact: "39+ field numbers required",
            compatibility_impact: "consumes 22 case_no; failure vocabulary still open",
        }],
        recommendation: "proceed only after TaskAttemptOutcome.failure and MigrationApplied fields are specified",
        authorization: "AFIDL_NUMBERING + GOLDEN_FREEZE",
        status: DecisionStatus::BlockedMissingSource,
        related_tests: &["payload_drafts_match_the_frozen_22_family_exactly"],
    },
    NormativeDecision {
        decision_id: "ND-05",
        title: "JournalEventId",
        normative_sources: &["v6 §24.5", "P5 §C", "P12 §D"],
        frozen_constraints: &[
            "acceptance-assigned",
            "distinct from EventKey and JournalSeq",
        ],
        open_question: "identity domain, generation responsibility and derivation rule",
        candidates: &[
            DecisionCandidate {
                label: "content-derived HashV1 id",
                semantic_difference: "id commits to canonical bytes",
                bytes_impact: "32-byte digest identity",
                compatibility_impact: "needs canonical payload first (depends on ND-03/04)",
            },
            DecisionCandidate {
                label: "acceptance-sequential opaque id",
                semantic_difference: "id independent of content",
                bytes_impact: "string/u128 identifier",
                compatibility_impact: "simpler; needs id-namespace rule",
            },
        ],
        recommendation: "defer until envelope canonical shape; keep opaque internal String meanwhile",
        authorization: "NORMATIVE_REVIEW",
        status: DecisionStatus::BlockedMissingSource,
        related_tests: &["event_id_event_key_journal_seq_are_distinct_roles"],
    },
    NormativeDecision {
        decision_id: "ND-06",
        title: "JournalEventKey",
        normative_sources: &["v6 §22.5", "v6 §24.5", "P5 §C", "P13 §5.3"],
        frozen_constraints: &[
            "same-key same-material duplicate; same-key different-material conflict",
        ],
        open_question: "idempotency namespace, derivation rule and conflict material bytes",
        candidates: &[
            DecisionCandidate {
                label: "explicit DedupeInput-derived normative material",
                semantic_difference: "freezes production dedupe byte layout",
                bytes_impact: "replaces internal DedupeInput",
                compatibility_impact: "P5 internal encoding migrates; edge required",
            },
            DecisionCandidate {
                label: "structured key record + separate dedupe digest domain",
                semantic_difference: "new domain possibly needed",
                bytes_impact: "may require a 15th digest domain (currently forbidden)",
                compatibility_impact: "domain addition is itself a normative event",
            },
        ],
        recommendation: "structured key record first; do not add a digest domain without separate authorization",
        authorization: "AFIDL_NUMBERING",
        status: DecisionStatus::ApprovalRequired,
        related_tests: &["prose_alias_is_never_an_authorized_wire_event"],
    },
    NormativeDecision {
        decision_id: "ND-07",
        title: "logical_time",
        normative_sources: &["v6 §22.5", "P12 §D"],
        frozen_constraints: &["acceptance-assigned; never wall clock; internal Option<u64>"],
        open_question: "semantic source, assignment moment and encoding unit (logical clock vs timestamp micros)",
        candidates: &[
            DecisionCandidate {
                label: "nominal timestamp (int64 micros)",
                semantic_difference: "aligns with ACE1 timestamp primitive",
                bytes_impact: "canonical integer text",
                compatibility_impact: "time semantics still need a clock source rule",
            },
            DecisionCandidate {
                label: "monotonic logical counter",
                semantic_difference: "no physical-time claim",
                bytes_impact: "uint64 text",
                compatibility_impact: "different nominal type",
            },
        ],
        recommendation: "keep UNSPECIFIED; evidence insufficient to choose clock semantics",
        authorization: "NORMATIVE_REVIEW",
        status: DecisionStatus::BlockedMissingSource,
        related_tests: &["logical_time_and_committed_at_stay_unspecified_evidence"],
    },
    NormativeDecision {
        decision_id: "ND-08",
        title: "committed_at",
        normative_sources: &["v6 §22.5", "P12 §D"],
        frozen_constraints: &["acceptance-assigned; field retained per v6, not deleted"],
        open_question: "operational metadata boundary and encoding rules",
        candidates: &[
            DecisionCandidate {
                label: "operational metadata excluded from semantic digests",
                semantic_difference: "observability-only field",
                bytes_impact: "encoded but excluded from payload digest",
                compatibility_impact: "clean semantic/operational split",
            },
            DecisionCandidate {
                label: "semantic commit-order field",
                semantic_difference: "participates in replay identity",
                bytes_impact: "digest inclusion changes",
                compatibility_impact: "couples ordering to time",
            },
        ],
        recommendation: "operational metadata with explicit digest exclusion, pending ND-07",
        authorization: "NORMATIVE_REVIEW",
        status: DecisionStatus::BlockedMissingSource,
        related_tests: &["logical_time_and_committed_at_stay_unspecified_evidence"],
    },
    NormativeDecision {
        decision_id: "ND-09",
        title: "payload_digest",
        normative_sources: &["v6 §24.1", "P5 §C", "P11 §8"],
        frozen_constraints: &["journal-event-payload domain registered but unused internally"],
        open_question: "formal HashV1 material and domain binding replacing bare internal SHA-256",
        candidates: &[DecisionCandidate {
            label: "HashV1 over ACE1 canonical payload bytes",
            semantic_difference: "domain-separated formal digest",
            bytes_impact: "digest values change vs internal SHA-256",
            compatibility_impact: "versioned migration + Upcaster; no silent replacement",
        }],
        recommendation: "only after ND-04; migration inventory already lists this object",
        authorization: "AFIDL_NUMBERING + compatibility edge",
        status: DecisionStatus::ApprovalRequired,
        related_tests: &["unregistered_digest_domain_in_a_plan_draft_is_rejected"],
    },
    NormativeDecision {
        decision_id: "ND-10",
        title: "dedupe_digest",
        normative_sources: &["v6 §22.5", "P5 §C"],
        frozen_constraints: &["P5 explicitly unclaims production byte layout"],
        open_question: "material scope and whether a dedicated domain/identity rule is needed",
        candidates: &[
            DecisionCandidate {
                label: "reuse journal-event-payload domain with distinct material prefix",
                semantic_difference: "no new domain",
                bytes_impact: "domain-separated via payload shape",
                compatibility_impact: "avoids 15th domain; prefix rule must be frozen",
            },
            DecisionCandidate {
                label: "new dedicated dedupe domain",
                semantic_difference: "stronger separation",
                bytes_impact: "new HashV1 domain",
                compatibility_impact: "domain registry change; heavyweight authorization",
            },
        ],
        recommendation: "reuse existing domain with frozen material prefix; avoid domain growth",
        authorization: "NORMATIVE_REVIEW + AFIDL_NUMBERING",
        status: DecisionStatus::Open,
        related_tests: &["internal_digest_skipping_migration_is_rejected"],
    },
    NormativeDecision {
        decision_id: "ND-11",
        title: "Payload Schema Version",
        normative_sources: &["v6 §22.5", "P5 journal.rs", "P11 §6"],
        frozen_constraints: &["internal const payload schema version 1-draft"],
        open_question: "interpretation of accepted history and unknown-version behavior",
        candidates: &[DecisionCandidate {
            label: "u32 version with fail-closed unknown values",
            semantic_difference: "explicit versioning policy",
            bytes_impact: "uint32 canonical text",
            compatibility_impact: "unknown version rejection must be normative (currently internal)",
        }],
        recommendation: "u32 fail-closed; document that /1-draft never becomes a wire version silently",
        authorization: "AFIDL_NUMBERING",
        status: DecisionStatus::ReadyForNormativeReview,
        related_tests: &["unknown_draft_schema_version_is_rejected"],
    },
    NormativeDecision {
        decision_id: "ND-12",
        title: "NAMING-1 Wire Alias Question",
        normative_sources: &["v6 §24.5", "P2 §C", "P10 KNOWN_CONFLICTS", "P11 §7.2"],
        frozen_constraints: &["seven mappings; wire_alias_authorized=false; no 23rd event"],
        open_question: "relationship between prose names, frozen event names and formal wire aliases",
        candidates: &[
            DecisionCandidate {
                label: "mapping-only, no wire alias (current)",
                semantic_difference: "prose names remain documentation",
                bytes_impact: "no alias bytes",
                compatibility_impact: "safe; NAMING-1 stays open until normative retrieval",
            },
            DecisionCandidate {
                label: "formal compatibility aliases in a future version",
                semantic_difference: "alias acceptance layer",
                bytes_impact: "alias table becomes machine-readable",
                compatibility_impact: "requires compatibility manifest (TODO-ARTIFACT-006)",
            },
        ],
        recommendation: "keep mapping-only; aliases only via future CompatibilityManifest",
        authorization: "NORMATIVE_RETRIEVAL then COMPATIBILITY approval",
        status: DecisionStatus::ApprovalRequired,
        related_tests: &[
            "alias_marked_as_wire_authorized_is_rejected",
            "naming1_remains_open_and_explicit",
        ],
    },
];

// ---------------------------------------------------------------------------
// Registration dependency DAG (P13 task §9)
// ---------------------------------------------------------------------------

/// One stage of the safe approval sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DependencyStage {
    /// Stage number, 1-based execution order.
    pub order: u8,
    /// Stable stage id.
    pub stage_id: &'static str,
    /// What the stage produces/requires.
    pub description: &'static str,
    /// Authorization gate.
    pub gate: &'static str,
}

/// The ten-stage dependency sequence. Edges are implicit in ordering; the
/// circularity check verifies that no later stage is listed as a
/// prerequisite of an earlier one.
pub const DEPENDENCY_STAGES: &[DependencyStage] = &[
    DependencyStage {
        order: 1,
        stage_id: "field-semantics-confirm",
        description: "confirm field semantics and evidence levels",
        gate: "internal review",
    },
    DependencyStage {
        order: 2,
        stage_id: "candidate-schema-confirm",
        description: "candidate schema (draft shapes) confirmed",
        gate: "internal review",
    },
    DependencyStage {
        order: 3,
        stage_id: "independent-structural-expected",
        description: "independent structural expected vectors",
        gate: "oracle review",
    },
    DependencyStage {
        order: 4,
        stage_id: "numbering-authorize",
        description: "authorize AFIDL field/case numbering",
        gate: "AFIDL_NUMBERING",
    },
    DependencyStage {
        order: 5,
        stage_id: "formal-afidl-abi-numbering",
        description: "allocate formal AFIDL/ABI numbers",
        gate: "numbering execution",
    },
    DependencyStage {
        order: 6,
        stage_id: "exact-bytes-on-final-schema",
        description: "compute exact bytes on the final machine schema",
        gate: "frozen schema dependency",
    },
    DependencyStage {
        order: 7,
        stage_id: "independent-expected-recheck",
        description: "independent expected re-check of exact bytes",
        gate: "oracle review",
    },
    DependencyStage {
        order: 8,
        stage_id: "golden-freeze",
        description: "freeze runtime golden corpus",
        gate: "GOLDEN_FREEZE",
    },
    DependencyStage {
        order: 9,
        stage_id: "registry-staging-portable",
        description: "registry/staging/portable compatibility work (C-4 batch)",
        gate: "STAGING_REMATERIALIZATION",
    },
    DependencyStage {
        order: 10,
        stage_id: "specification-release",
        description: "specification release",
        gate: "release approval",
    },
];

/// Error vocabulary for decision/DAG validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecisionError {
    /// NDV-001: duplicate decision id.
    DuplicateDecision {
        /// Decision id.
        decision_id: String,
    },
    /// NDV-002: a decision lacks normative sources.
    MissingNormativeSource {
        /// Decision id.
        decision_id: String,
    },
    /// NDV-003: a decision is marked RATIFIED without authorization.
    RatifiedWithoutAuthorization {
        /// Decision id.
        decision_id: String,
    },
    /// NDV-004: a decision has no impact/candidate analysis.
    MissingImpactAnalysis {
        /// Decision id.
        decision_id: String,
    },
    /// NDV-005: the dependency DAG contains a cycle or order violation.
    DependencyCycle {
        /// Detail.
        detail: String,
    },
    /// NDV-006: a stage references an unknown gate.
    UnknownStage {
        /// Stage id.
        stage_id: String,
    },
}

impl DecisionError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            DecisionError::DuplicateDecision { .. } => "NDV-001",
            DecisionError::MissingNormativeSource { .. } => "NDV-002",
            DecisionError::RatifiedWithoutAuthorization { .. } => "NDV-003",
            DecisionError::MissingImpactAnalysis { .. } => "NDV-004",
            DecisionError::DependencyCycle { .. } => "NDV-005",
            DecisionError::UnknownStage { .. } => "NDV-006",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            DecisionError::DuplicateDecision { .. } => "duplicate_decision",
            DecisionError::MissingNormativeSource { .. } => "missing_normative_source",
            DecisionError::RatifiedWithoutAuthorization { .. } => "ratified_without_authorization",
            DecisionError::MissingImpactAnalysis { .. } => "missing_impact_analysis",
            DecisionError::DependencyCycle { .. } => "dependency_cycle",
            DecisionError::UnknownStage { .. } => "unknown_stage",
        }
    }
}

impl std::fmt::Display for DecisionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for DecisionError {}

/// Validates the dossier and the dependency DAG.
#[must_use]
pub fn validate_decisions() -> Vec<DecisionError> {
    let mut errors = Vec::new();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for decision in NORMATIVE_DECISIONS {
        if !seen.insert(decision.decision_id) {
            errors.push(DecisionError::DuplicateDecision {
                decision_id: decision.decision_id.to_string(),
            });
        }
        if decision.normative_sources.is_empty() {
            errors.push(DecisionError::MissingNormativeSource {
                decision_id: decision.decision_id.to_string(),
            });
        }
        // Nothing may present itself as RATIFIED: the closed status set has
        // no RATIFIED variant; guard against future additions explicitly.
        if matches!(decision.status, DecisionStatus::ReadyForNormativeReview)
            && decision.authorization.trim().is_empty()
        {
            errors.push(DecisionError::RatifiedWithoutAuthorization {
                decision_id: decision.decision_id.to_string(),
            });
        }
        if decision.candidates.is_empty() || decision.open_question.trim().is_empty() {
            errors.push(DecisionError::MissingImpactAnalysis {
                decision_id: decision.decision_id.to_string(),
            });
        }
    }
    errors.extend(validate_dependency_dag());
    errors
}

/// Checks stage ordering: orders must be unique, contiguous and ascending so
/// no backward edge (cycle) can exist.
fn validate_dependency_dag() -> Vec<DecisionError> {
    let mut errors = Vec::new();
    let mut orders = BTreeSet::new();
    for (index, stage) in DEPENDENCY_STAGES.iter().enumerate() {
        let expected = u8::try_from(index + 1).expect("stage count fits u8");
        if stage.order != expected || !orders.insert(stage.order) {
            errors.push(DecisionError::DependencyCycle {
                detail: format!(
                    "stage {} has order {}, expected unique {expected}",
                    stage.stage_id, stage.order
                ),
            });
        }
        if stage.gate.trim().is_empty() {
            errors.push(DecisionError::UnknownStage {
                stage_id: stage.stage_id.to_string(),
            });
        }
    }
    // The golden-before-numbering paradox is resolved structurally: exact
    // bytes (stage 6) depend on allocated numbers (stage 5), while the
    // independent structural expected (stage 3) exists before numbering, so
    // "no golden before numbering" never creates a cycle. Assert the order.
    let position = |id: &str| {
        DEPENDENCY_STAGES
            .iter()
            .position(|stage| stage.stage_id == id)
            .expect("stage exists")
    };
    if !(position("independent-structural-expected") < position("numbering-authorize")
        && position("formal-afidl-abi-numbering") < position("exact-bytes-on-final-schema")
        && position("exact-bytes-on-final-schema") < position("golden-freeze"))
    {
        errors.push(DecisionError::DependencyCycle {
            detail: "golden/numbering safety order violated".to_string(),
        });
    }
    errors
}

// ---------------------------------------------------------------------------
// Projection
// ---------------------------------------------------------------------------

const DECISION_SCHEMA: &str = "agentflow.internal.runtime-normative-decisions/1-draft";

/// Renders the decision dossier and DAG projection.
#[must_use]
pub fn decisions_json() -> String {
    let decisions: Vec<serde_json::Value> = NORMATIVE_DECISIONS
        .iter()
        .map(|decision| {
            serde_json::json!({
                "decision_id": decision.decision_id,
                "title": decision.title,
                "normative_sources": decision.normative_sources,
                "frozen_constraints": decision.frozen_constraints,
                "open_question": decision.open_question,
                "candidates": decision.candidates.iter().map(|candidate| {
                    serde_json::json!({
                        "label": candidate.label,
                        "semantic_difference": candidate.semantic_difference,
                        "bytes_impact": candidate.bytes_impact,
                        "compatibility_impact": candidate.compatibility_impact,
                    })
                }).collect::<Vec<_>>(),
                "recommendation": decision.recommendation,
                "recommendation_ratified": false,
                "authorization": decision.authorization,
                "status": decision.status.as_str(),
                "related_tests": decision.related_tests,
            })
        })
        .collect();
    let stages: Vec<serde_json::Value> = DEPENDENCY_STAGES
        .iter()
        .map(|stage| {
            serde_json::json!({
                "order": stage.order,
                "stage_id": stage.stage_id,
                "description": stage.description,
                "gate": stage.gate,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": DECISION_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "decision_count": NORMATIVE_DECISIONS.len(),
        "decisions": decisions,
        "dependency_dag": stages,
        "ratified_decisions": 0,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("decision projection serializes");
    rendered.push('\n');
    rendered
}

/// Schema marker for tests and the committed file.
#[must_use]
pub fn decision_schema() -> &'static str {
    DECISION_SCHEMA
}
