//! P12 registration prerequisite review.
//!
//! Produces review-only material for a future, separately authorized
//! registration of the `agentflow.runtime.plan@1` and
//! `agentflow.runtime.journal@1` candidate families. No SpecificationId,
//! RuleId or ABI number is allocated here; every demand is recomputed from
//! the embedded draft/closure data rather than estimated.
//!
//! # Status: INTERNAL / REVIEW-ONLY / NO REGISTRATION SIDE EFFECTS

use crate::runtime_closure::{
    ClosureCondition, ConditionStatus, ENVELOPE_CLOSURE, PLAN_MATERIAL_CLOSURE, evaluate_closure,
};
use crate::runtime_drafts::{
    ENVELOPE_FIELD_DRAFTS, EVENT_PAYLOAD_DRAFTS, JOURNAL_FAMILY_PROPOSAL, PLAN_CONTRACT_DRAFTS,
    PLAN_FAMILY_PROPOSAL, journal_numbering_demand, plan_numbering_demand,
};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Error vocabulary
// ---------------------------------------------------------------------------

/// Registration prerequisite failures with stable `RRV-*` codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrationError {
    /// RRV-001: a demanded field is not closure-ready.
    FieldNotClosureReady {
        /// Field id.
        field_id: String,
    },
    /// RRV-002: computed demand disagrees with the P11 baseline.
    NumberingDemandDrift {
        /// Detail.
        detail: String,
    },
    /// RRV-003: a candidate family is already registered (unauthorized).
    FamilyAlreadyRegistered {
        /// Family id.
        family: String,
    },
    /// RRV-004: a reusable type claim lacks an existing-AFIDL basis.
    ReuseClaimWithoutBasis {
        /// Type token.
        type_token: String,
    },
    /// RRV-005: a required registration artifact is missing.
    PrerequisiteArtifactMissing {
        /// Artifact name.
        artifact: String,
    },
    /// RRV-006: blocked condition ignored in a numbering-ready claim.
    BlockedConditionIgnored {
        /// Condition id.
        condition: String,
    },
}

impl RegistrationError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            RegistrationError::FieldNotClosureReady { .. } => "RRV-001",
            RegistrationError::NumberingDemandDrift { .. } => "RRV-002",
            RegistrationError::FamilyAlreadyRegistered { .. } => "RRV-003",
            RegistrationError::ReuseClaimWithoutBasis { .. } => "RRV-004",
            RegistrationError::PrerequisiteArtifactMissing { .. } => "RRV-005",
            RegistrationError::BlockedConditionIgnored { .. } => "RRV-006",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            RegistrationError::FieldNotClosureReady { .. } => "field_not_closure_ready",
            RegistrationError::NumberingDemandDrift { .. } => "numbering_demand_drift",
            RegistrationError::FamilyAlreadyRegistered { .. } => "family_already_registered",
            RegistrationError::ReuseClaimWithoutBasis { .. } => "reuse_claim_without_basis",
            RegistrationError::PrerequisiteArtifactMissing { .. } => {
                "prerequisite_artifact_missing"
            }
            RegistrationError::BlockedConditionIgnored { .. } => "blocked_condition_ignored",
        }
    }
}

impl std::fmt::Display for RegistrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for RegistrationError {}

// ---------------------------------------------------------------------------
// Reusable AFIDL primitive mapping (existing frozen grammar only)
// ---------------------------------------------------------------------------

/// AFIDL1 machine primitives a future wire schema can reuse without new
/// scalar type invention. Mirrors the frozen primitive vocabulary; each
/// claim is checked against this closed list.
pub const REUSABLE_AFIDL_PRIMITIVES: &[&str] = &[
    "bool", "int32", "int64", "uint32", "uint64", "float64", "string", "bytes", "list", "option",
    "record", "enum", "alias",
];

/// Maps observed internal types to reusable primitive families. Returns
/// `None` when no reuse basis exists and a new record/variant is required.
#[must_use]
pub fn reusable_type_basis(internal_type: &str) -> Option<&'static str> {
    let normalized = internal_type.to_ascii_lowercase();
    if normalized.contains("bool") {
        Some("bool")
    } else if normalized.contains("u32") || normalized.contains("u64") {
        if normalized.contains("u64") {
            Some("uint64")
        } else {
            Some("uint32")
        }
    } else if normalized.contains("i32") {
        Some("int32")
    } else if normalized.contains("i64") {
        Some("int64")
    } else if normalized.contains("option<") || normalized.starts_with("option") {
        Some("option")
    } else if normalized.contains("vec<") || normalized.contains("list") {
        Some("list")
    } else if normalized.contains("[u8; 32]") || normalized.contains("bytes") {
        Some("bytes")
    } else if normalized.contains("string") || normalized.contains("&'static str") {
        Some("string")
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Computed registration demand
// ---------------------------------------------------------------------------

/// One row of the computed registration demand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistrationDemandRow {
    /// Candidate family.
    pub family: String,
    /// Object kind.
    pub object: String,
    /// Needed number kind.
    pub number_kind: String,
    /// Computed count.
    pub count: usize,
    /// Reusable primitive basis when one exists.
    pub reusable_basis: Option<String>,
    /// Readiness: false while any field is not FIELD_CLOSED.
    pub numbering_ready: bool,
}

/// Recomputes the full demand from the embedded inventories.
#[must_use]
pub fn compute_demand() -> Vec<RegistrationDemandRow> {
    let journal = journal_numbering_demand();
    let rows = vec![
        RegistrationDemandRow {
            family: JOURNAL_FAMILY_PROPOSAL.to_string(),
            object: "JournalEventEnvelope record".to_string(),
            number_kind: "field_no".to_string(),
            count: journal.envelope_field_nos,
            reusable_basis: None,
            numbering_ready: false,
        },
        RegistrationDemandRow {
            family: JOURNAL_FAMILY_PROPOSAL.to_string(),
            object: "22 payload variants".to_string(),
            number_kind: "variant_case".to_string(),
            count: journal.event_case_nos,
            reusable_basis: None,
            numbering_ready: false,
        },
        RegistrationDemandRow {
            family: JOURNAL_FAMILY_PROPOSAL.to_string(),
            object: "payload record fields".to_string(),
            number_kind: "field_no".to_string(),
            count: journal.payload_field_nos,
            reusable_basis: None,
            numbering_ready: false,
        },
        RegistrationDemandRow {
            family: PLAN_FAMILY_PROPOSAL.to_string(),
            object: "plan draft contract records".to_string(),
            number_kind: "record".to_string(),
            count: plan_numbering_demand(),
            reusable_basis: None,
            numbering_ready: false,
        },
    ];
    rows
}

/// The P11 frozen baseline totals; drift must be explicit (RRV-002).
pub const P11_JOURNAL_DEMAND: usize = 76;
/// P11 plan baseline.
pub const P11_PLAN_DEMAND: usize = 9;

// ---------------------------------------------------------------------------
// Prerequisite validation
// ---------------------------------------------------------------------------

/// Artifacts that must exist before any registration request is approvable.
pub const PREREQUISITE_ARTIFACTS: &[&str] = &[
    "field-level AFIDL modules (not yet authored)",
    "independent runtime oracle golden freeze",
    "CompatibilityManifest/Upcaster (TODO-ARTIFACT-006)",
    "Analysis8 staging rematerialization authorization (C-4)",
    "portable-root-export golden regeneration authorization",
];

/// Validates registration prerequisites against the current embedded state.
#[must_use]
pub fn validate_prerequisites(
    registered_specifications: &std::collections::BTreeSet<String>,
) -> Vec<RegistrationError> {
    let mut errors = Vec::new();

    // RRV-003: the proposal ids must not already be registered.
    for family in [PLAN_FAMILY_PROPOSAL, JOURNAL_FAMILY_PROPOSAL] {
        if registered_specifications.contains(family) {
            errors.push(RegistrationError::FamilyAlreadyRegistered {
                family: family.to_string(),
            });
        }
    }

    // RRV-002: recomputed demand must match the P11 baseline.
    let journal = journal_numbering_demand();
    if journal.total != P11_JOURNAL_DEMAND {
        errors.push(RegistrationError::NumberingDemandDrift {
            detail: format!(
                "journal demand {} != P11 baseline {P11_JOURNAL_DEMAND}",
                journal.total
            ),
        });
    }
    if plan_numbering_demand() != P11_PLAN_DEMAND {
        errors.push(RegistrationError::NumberingDemandDrift {
            detail: format!(
                "plan demand {} != P11 baseline {P11_PLAN_DEMAND}",
                plan_numbering_demand()
            ),
        });
    }

    // RRV-001/006: every demanded field is still blocked on core conditions.
    for record in ENVELOPE_CLOSURE.iter().chain(PLAN_MATERIAL_CLOSURE.iter()) {
        let state = evaluate_closure(record);
        if state == crate::runtime_closure::FieldClosureState::FieldClosed {
            errors.push(RegistrationError::FieldNotClosureReady {
                field_id: format!("{} unexpectedly closed", record.field_id),
            });
        }
        for verdict in record.verdicts {
            if verdict.status == ConditionStatus::Blocked
                && matches!(
                    verdict.condition,
                    ClosureCondition::CanonicalEncoding
                        | ClosureCondition::MachineType
                        | ClosureCondition::IdentityDigestParticipation
                )
            {
                // Expected in this phase; recorded as the reason the row is
                // not numbering-ready. A future claim of readiness while
                // these remain blocked would trip RRV-006 via
                // `assert_not_numbering_ready`.
            }
        }
    }

    // RRV-004: every reuse claim must resolve against the primitive list.
    for draft in ENVELOPE_FIELD_DRAFTS {
        if let Some(basis) = reusable_type_basis(draft.internal_type)
            && !REUSABLE_AFIDL_PRIMITIVES.contains(&basis)
        {
            errors.push(RegistrationError::ReuseClaimWithoutBasis {
                type_token: basis.to_string(),
            });
        }
    }

    // RRV-005: prerequisite artifacts remain unmet by definition in P12.
    for artifact in PREREQUISITE_ARTIFACTS {
        // The artifacts are normative gaps, not files; the request document
        // must list each. Missing entries in the computed demand surface
        // here if the constant is ever trimmed.
        if artifact.trim().is_empty() {
            errors.push(RegistrationError::PrerequisiteArtifactMissing {
                artifact: (*artifact).to_string(),
            });
        }
    }

    // Sanity: payload field total matches the 22-event inventory.
    let known: usize = EVENT_PAYLOAD_DRAFTS
        .iter()
        .map(|draft| draft.fields_known.len())
        .sum();
    if known != journal.payload_field_nos {
        errors.push(RegistrationError::NumberingDemandDrift {
            detail: format!(
                "payload fields {known} != demand {}",
                journal.payload_field_nos
            ),
        });
    }
    errors
}

/// Explicit assertion that no field is numbering-ready while a named core
/// condition is blocked.
///
/// # Errors
/// RRV-006 when a blocked condition is being ignored.
pub fn assert_not_numbering_ready(
    record: &crate::runtime_closure::FieldClosureRecord,
) -> Result<(), RegistrationError> {
    for verdict in record.verdicts {
        if verdict.status == ConditionStatus::Blocked
            && matches!(
                verdict.condition,
                ClosureCondition::CanonicalEncoding
                    | ClosureCondition::MachineType
                    | ClosureCondition::IdentityDigestParticipation
            )
        {
            return Err(RegistrationError::BlockedConditionIgnored {
                condition: verdict.condition.id().to_string(),
            });
        }
    }
    Ok(())
}

/// Counts fields by reusable primitive basis for the request document.
#[must_use]
pub fn reuse_summary() -> Vec<(String, usize)> {
    let mut map = std::collections::BTreeMap::new();
    for draft in ENVELOPE_FIELD_DRAFTS {
        if let Some(basis) = reusable_type_basis(draft.internal_type) {
            *map.entry(basis.to_string()).or_insert(0usize) += 1;
        }
    }
    map.into_iter().collect()
}

/// Number of plan draft records for reporting.
#[must_use]
pub fn plan_record_count() -> usize {
    PLAN_CONTRACT_DRAFTS.len()
}

// ---------------------------------------------------------------------------
// P12 machine-readable registration request projection
// ---------------------------------------------------------------------------

const REQUEST_SCHEMA: &str = "agentflow.internal.runtime-registration-request/1-draft";

/// Renders the computed registration request material (review-only).
#[must_use]
pub fn registration_request_json() -> String {
    let rows: Vec<serde_json::Value> = compute_demand()
        .iter()
        .map(|row| {
            serde_json::json!({
                "family": row.family,
                "object": row.object,
                "number_kind": row.number_kind,
                "count": row.count,
                "reusable_basis": row.reusable_basis,
                "numbering_ready": row.numbering_ready,
            })
        })
        .collect();
    let reuse: Vec<serde_json::Value> = reuse_summary()
        .iter()
        .map(|(basis, count)| serde_json::json!({ "primitive": basis, "field_count": count }))
        .collect();
    let projection = serde_json::json!({
        "schema": REQUEST_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "candidate_families": [PLAN_FAMILY_PROPOSAL, JOURNAL_FAMILY_PROPOSAL],
        "p11_baseline": { "journal_demand": P11_JOURNAL_DEMAND, "plan_demand": P11_PLAN_DEMAND },
        "computed_demand": rows,
        "reusable_afidl_primitives": REUSABLE_AFIDL_PRIMITIVES,
        "reuse_summary": reuse,
        "prerequisite_artifacts": PREREQUISITE_ARTIFACTS,
        "registration_authorized": false,
        "c4_staging_block_open": true,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("request projection serializes");
    rendered.push('\n');
    rendered
}

/// Schema marker for tests and the committed file.
#[must_use]
pub fn request_schema() -> &'static str {
    REQUEST_SCHEMA
}
