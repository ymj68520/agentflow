//! P17 compiler alignment preflight: the executable application assessment
//! for the P16 `PROPOSED_COMPILER_ALIGNMENT_PATCH` without applying it.
//!
//! The patch stays review-only: production identity algorithms
//! (`LockGraph::build`, `plan_core_payload`, `SubflowIrUniverse::insert`)
//! are unmodified. Safety-protective, identity-semantic and API-behavior
//! changes are classified separately, and the isolated digest-causality
//! limitation of P16 G-A/G-B (different root IR documents) is recorded as
//! `ISOLATED_DIGEST_CAUSALITY_UNVERIFIED` rather than guessed away.
//!
//! # Status: ALIGNMENT PREFLIGHT / PATCH NOT APPLIED

use crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH;
use crate::runtime_lockgraph_entry_audit::{DirectInputEvidence, EntryReachability, LevError};
use serde::{Deserialize, Serialize};

/// The three disjoint change classes (P17 task §7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeClass {
    /// Only rejects inputs already normatively illegal on a path that should
    /// never accept them; no legal-input digest or return value changes.
    SafetyProtective,
    /// Changes canonical material or a digest for legal inputs.
    IdentitySemantic,
    /// Changes caller-observable return values, error categories or the
    /// accepted input set.
    ApiBehavior,
}

impl ChangeClass {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ChangeClass::SafetyProtective => "SAFETY_PROTECTIVE",
            ChangeClass::IdentitySemantic => "IDENTITY_SEMANTIC",
            ChangeClass::ApiBehavior => "API_BEHAVIOR",
        }
    }
}

/// Patch admission verdict (P17 task §7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PatchAdmissionStatus {
    /// All eight admission conditions hold.
    PatchReadyForApproval,
    /// Some conditions hold; the remainder are explicitly blocked.
    PatchPartial,
    /// Admission cannot be considered yet.
    PatchBlocked,
}

impl PatchAdmissionStatus {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            PatchAdmissionStatus::PatchReadyForApproval => "PATCH_READY_FOR_APPROVAL",
            PatchAdmissionStatus::PatchPartial => "PATCH_PARTIAL",
            PatchAdmissionStatus::PatchBlocked => "PATCH_BLOCKED",
        }
    }
}

/// One Current-vs-Proposed matrix row (P17 task §7.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchImpactRow {
    /// Fixture id (D1..D10 / G-A/G-B/G-C).
    pub fixture: &'static str,
    /// Reachability of the input shape.
    pub public_reachability: EntryReachability,
    /// Current P3 verdict token.
    pub current_verdict: &'static str,
    /// Proposed alignment verdict token.
    pub proposed_verdict: &'static str,
    /// Current digest relation vs the baseline (relation token only).
    pub current_digest_relation: &'static str,
    /// Proposed digest relation vs the baseline.
    pub proposed_digest_relation: &'static str,
    /// Compatibility impact narrative.
    pub compatibility_impact: &'static str,
    /// Breaking-change classification.
    pub breaking_change_class: ChangeClass,
    /// What approval would be required.
    pub approval_required: &'static str,
}

/// The Current-vs-Proposed matrix. Relation tokens only — no P3 digest hex
/// is embedded in the spec layer.
pub const PATCH_IMPACT_MATRIX: &[PatchImpactRow] = &[
    PatchImpactRow {
        fixture: "D1",
        public_reachability: EntryReachability::PublicReachable,
        current_verdict: "ACCEPTED_EMPTY",
        proposed_verdict: "ACCEPTED_EMPTY",
        current_digest_relation: "BASELINE",
        proposed_digest_relation: "EQUAL",
        compatibility_impact: "no edges means no material difference",
        breaking_change_class: ChangeClass::SafetyProtective,
        approval_required: "none for this row; gate still needs the package decision",
    },
    PatchImpactRow {
        fixture: "D2",
        public_reachability: EntryReachability::PublicReachable,
        current_verdict: "ACCEPTED_EDGE_SORTED",
        proposed_verdict: "ACCEPTED_EDGE_SORTED",
        current_digest_relation: "BASELINE",
        proposed_digest_relation: "EQUAL",
        compatibility_impact: "single distinct dependency is already normalized",
        breaking_change_class: ChangeClass::SafetyProtective,
        approval_required: "none observable",
    },
    PatchImpactRow {
        fixture: "D3",
        public_reachability: EntryReachability::StructurallyUnreachable,
        current_verdict: "DEDUPED_AT_UNIVERSE_INSERT",
        proposed_verdict: "DEDUP_CONFIRMED_AT_BUILD_BOUNDARY",
        current_digest_relation: "UNREACHABLE_RAW_DUPLICATE",
        proposed_digest_relation: "UNREACHABLE_RAW_DUPLICATE",
        compatibility_impact: "defense in depth at LockGraph::build; no public input reaches the new branch",
        breaking_change_class: ChangeClass::SafetyProtective,
        approval_required: "patch package approval; no legal-input digest change is possible",
    },
    PatchImpactRow {
        fixture: "D4",
        public_reachability: EntryReachability::PublicReachable,
        current_verdict: "TWO_DISTINCT_DEPENDENCIES_RETAINED",
        proposed_verdict: "TWO_DISTINCT_DEPENDENCIES_RETAINED",
        current_digest_relation: "BASELINE",
        proposed_digest_relation: "EQUAL",
        compatibility_impact: "distinct pins never collapse under either semantics",
        breaking_change_class: ChangeClass::SafetyProtective,
        approval_required: "none observable",
    },
    PatchImpactRow {
        fixture: "D5",
        public_reachability: EntryReachability::StructurallyUnreachable,
        current_verdict: "BLOCKED_MISSING_EDGE_CONTRACT",
        proposed_verdict: "BLOCKED_MISSING_EDGE_CONTRACT",
        current_digest_relation: "NOT_EXPRESSIBLE",
        proposed_digest_relation: "NOT_EXPRESSIBLE",
        compatibility_impact: "constraint fields do not exist; the patch must not invent them",
        breaking_change_class: ChangeClass::ApiBehavior,
        approval_required: "edge-record AFIDL decision before any field exists",
    },
    PatchImpactRow {
        fixture: "D6",
        public_reachability: EntryReachability::PublicReachable,
        current_verdict: "DETERMINISTIC_SORTED_MATERIAL",
        proposed_verdict: "DETERMINISTIC_SORTED_MATERIAL",
        current_digest_relation: "BASELINE",
        proposed_digest_relation: "EQUAL",
        compatibility_impact: "sorting already guarantees order independence",
        breaking_change_class: ChangeClass::SafetyProtective,
        approval_required: "none observable",
    },
    PatchImpactRow {
        fixture: "D7",
        public_reachability: EntryReachability::StructurallyUnreachable,
        current_verdict: "NOT_CLOSED_OBSERVED",
        proposed_verdict: "CONFLICT_INVALID_GRAPH_EARLIER",
        current_digest_relation: "NOT_EXPRESSIBLE",
        proposed_digest_relation: "NOT_EXPRESSIBLE",
        compatibility_impact: "earlier, more precise error category on an unreachable shape; no legal-input change",
        breaking_change_class: ChangeClass::ApiBehavior,
        approval_required: "diagnostic-category review if the route ever becomes reachable",
    },
    PatchImpactRow {
        fixture: "D8",
        public_reachability: EntryReachability::StructurallyUnreachable,
        current_verdict: "NOT_CLOSED_OBSERVED",
        proposed_verdict: "CONFLICT_INVALID_GRAPH_EARLIER",
        current_digest_relation: "NOT_EXPRESSIBLE",
        proposed_digest_relation: "NOT_EXPRESSIBLE",
        compatibility_impact: "same as D7; the cycle DFS stays as backstop",
        breaking_change_class: ChangeClass::ApiBehavior,
        approval_required: "diagnostic-category review if the route ever becomes reachable",
    },
    PatchImpactRow {
        fixture: "D9",
        public_reachability: EntryReachability::PublicReachable,
        current_verdict: "NOT_CLOSED_FAIL_CLOSED",
        proposed_verdict: "NOT_CLOSED_FAIL_CLOSED",
        current_digest_relation: "NO_GRAPH_PRODUCED",
        proposed_digest_relation: "NO_GRAPH_PRODUCED",
        compatibility_impact: "identical fail-closed behavior",
        breaking_change_class: ChangeClass::SafetyProtective,
        approval_required: "none observable",
    },
    PatchImpactRow {
        fixture: "D10",
        public_reachability: EntryReachability::PublicReachable,
        current_verdict: "SUBSTITUTION_REFUSED",
        proposed_verdict: "SUBSTITUTION_REFUSED",
        current_digest_relation: "MISMATCH_DETECTED",
        proposed_digest_relation: "MISMATCH_DETECTED",
        compatibility_impact: "locked rebuild comparison is untouched by the patch scope",
        breaking_change_class: ChangeClass::SafetyProtective,
        approval_required: "none observable",
    },
    PatchImpactRow {
        fixture: "G-A/G-B",
        public_reachability: EntryReachability::PublicReachable,
        current_verdict: "EDGE_MATERIAL_EQUAL_WHOLE_DIGEST_DIFFERENT",
        proposed_verdict: "SAME (dedup is already upstream)",
        current_digest_relation: "EDGE_MATERIAL_EQUAL",
        proposed_digest_relation: "EDGE_MATERIAL_EQUAL",
        compatibility_impact: "root IR documents differ by construction; see isolated-causality caveat",
        breaking_change_class: ChangeClass::SafetyProtective,
        approval_required: "isolated causality must be resolved before any identity claim",
    },
    PatchImpactRow {
        fixture: "G-C",
        public_reachability: EntryReachability::PublicReachable,
        current_verdict: "DISTINCT_PINS_RETAINED",
        proposed_verdict: "DISTINCT_PINS_RETAINED",
        current_digest_relation: "DIFFERENT",
        proposed_digest_relation: "DIFFERENT",
        compatibility_impact: "no merge of distinct identities under either semantics",
        breaking_change_class: ChangeClass::SafetyProtective,
        approval_required: "none observable",
    },
];

/// The eight admission conditions (P17 task §7.3) with their current state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionCondition {
    /// Condition id AC1..AC8.
    pub condition_id: &'static str,
    /// What the condition requires.
    pub requirement: &'static str,
    /// Whether it currently holds.
    pub satisfied: bool,
    /// Evidence or blocker detail.
    pub evidence: &'static str,
}

/// The admission condition table. Conditions 1, 5 and 7 remain unsatisfied:
/// edge identity is unclosed, isolated digest causality is unverified and the
/// versioned compatibility edge is only a candidate.
pub const ADMISSION_CONDITIONS: &[AdmissionCondition] = &[
    AdmissionCondition {
        condition_id: "AC1",
        requirement: "edge identity prerequisites are explicit",
        satisfied: false,
        evidence: "three components remain BLOCKED_MISSING_SOURCE (dependency_kind, resolution_constraints, semantic_qualifiers)",
    },
    AdmissionCondition {
        condition_id: "AC2",
        requirement: "conflict rules have a normative basis",
        satisfied: true,
        evidence: "v6 §24.2 acyclic/fail-closed rules plus the DESIGN_DIRECTION_AUTHORIZED NORMALIZE direction",
    },
    AdmissionCondition {
        condition_id: "AC3",
        requirement: "real entry reachability has been audited",
        satisfied: true,
        evidence: "LOCKGRAPH_ENTRY_SURFACES E1-E10 with per-entry reachability classes",
    },
    AdmissionCondition {
        condition_id: "AC4",
        requirement: "public legal-input behavior differences are classified",
        satisfied: true,
        evidence: "PATCH_IMPACT_MATRIX rows carry SAFETY_PROTECTIVE / IDENTITY_SEMANTIC / API_BEHAVIOR classes",
    },
    AdmissionCondition {
        condition_id: "AC5",
        requirement: "real digest change risk has been analyzed",
        satisfied: false,
        evidence: "ISOLATED_DIGEST_CAUSALITY_UNVERIFIED: same-root-IR/multiplicity-only inputs are not constructible",
    },
    AdmissionCondition {
        condition_id: "AC6",
        requirement: "locked rebuild behavior has been analyzed",
        satisfied: true,
        evidence: "D10 + P16 locked-rebuild observations; the patch does not touch verify_locked_rebuild",
    },
    AdmissionCondition {
        condition_id: "AC7",
        requirement: "versioned compatibility strategy is explicit",
        satisfied: false,
        evidence: "a future compatibility edge is required prose; no CompatibilityManifest AFIDL exists",
    },
    AdmissionCondition {
        condition_id: "AC8",
        requirement: "P3 production implementation has not been modified early",
        satisfied: true,
        evidence: "git diff shows test-only af-compiler changes; PROPOSED_COMPILER_ALIGNMENT_PATCH.applied stays false",
    },
];

/// Isolated digest causality cannot be claimed: the P16 G-A/G-B fixtures use
/// different root IR documents, so multiplicity-only causality is confounded.
pub const ISOLATED_DIGEST_CAUSALITY: &str = "ISOLATED_DIGEST_CAUSALITY_UNVERIFIED";

/// No legal public input changes identity semantics under the proposed patch:
/// every observable public-path row is classified SAFETY_PROTECTIVE with
/// equal proposed relations.
pub const IDENTITY_SEMANTIC_CHANGE_ON_PUBLIC_INPUT: bool = false;

/// Computes the current patch admission status from the admission table.
#[must_use]
pub fn assess_patch_admission() -> PatchAdmissionStatus {
    let satisfied = ADMISSION_CONDITIONS
        .iter()
        .filter(|row| row.satisfied)
        .count();
    if satisfied == ADMISSION_CONDITIONS.len() {
        PatchAdmissionStatus::PatchReadyForApproval
    } else if satisfied == 0 {
        PatchAdmissionStatus::PatchBlocked
    } else {
        PatchAdmissionStatus::PatchPartial
    }
}

/// Lists the still-unsatisfied admission conditions.
#[must_use]
pub fn unsatisfied_conditions() -> Vec<&'static AdmissionCondition> {
    ADMISSION_CONDITIONS
        .iter()
        .filter(|row| !row.satisfied)
        .collect()
}

/// LEV-006 guard: the P16 patch must never be reported applied.
///
/// # Errors
/// LEV-006 if an applied claim is encountered.
pub fn patch_stays_review_only(applied_claim: bool) -> Result<(), LevError> {
    if PROPOSED_COMPILER_ALIGNMENT_PATCH.applied || applied_claim {
        Err(LevError::UnauthorizedPatchApplication {
            detail: "the compiler alignment patch is review-only in P17".to_string(),
        })
    } else {
        Ok(())
    }
}

/// LEV-005 guard helper for preflight evidence labels.
///
/// # Errors
/// LEV-005 on a class mismatch.
pub fn require_preflight_evidence_class(
    claimed: &str,
    allowed: DirectInputEvidence,
) -> Result<(), LevError> {
    crate::runtime_lockgraph_entry_audit::require_evidence_class(claimed, allowed)
}

const PATCH_PREFLIGHT_SCHEMA: &str = "agentflow.internal.compiler-alignment-preflight/1-draft";

/// Schema marker.
#[must_use]
pub fn patch_preflight_schema() -> &'static str {
    PATCH_PREFLIGHT_SCHEMA
}

/// Renders the patch-impact projection.
#[must_use]
pub fn patch_impact_json() -> String {
    let rows: Vec<serde_json::Value> = PATCH_IMPACT_MATRIX
        .iter()
        .map(|row| {
            serde_json::json!({
                "fixture": row.fixture,
                "public_reachability": row.public_reachability.as_str(),
                "current_verdict": row.current_verdict,
                "proposed_verdict": row.proposed_verdict,
                "current_digest_relation": row.current_digest_relation,
                "proposed_digest_relation": row.proposed_digest_relation,
                "compatibility_impact": row.compatibility_impact,
                "breaking_change_class": row.breaking_change_class.as_str(),
                "approval_required": row.approval_required,
            })
        })
        .collect();
    let conditions: Vec<serde_json::Value> = ADMISSION_CONDITIONS
        .iter()
        .map(|row| {
            serde_json::json!({
                "condition_id": row.condition_id,
                "requirement": row.requirement,
                "satisfied": row.satisfied,
                "evidence": row.evidence,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": PATCH_PREFLIGHT_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "patch_target": PROPOSED_COMPILER_ALIGNMENT_PATCH.target_function,
        "patch_applied": PROPOSED_COMPILER_ALIGNMENT_PATCH.applied,
        "change_classes": [
            ChangeClass::SafetyProtective.as_str(),
            ChangeClass::IdentitySemantic.as_str(),
            ChangeClass::ApiBehavior.as_str(),
        ],
        "impact_matrix": rows,
        "admission_conditions": conditions,
        "admission_status": assess_patch_admission().as_str(),
        "isolated_digest_causality": ISOLATED_DIGEST_CAUSALITY,
        "identity_semantic_change_on_public_input": false,
        "production_identity_algorithms_modified": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("patch impact projection serializes");
    rendered.push('\n');
    rendered
}
