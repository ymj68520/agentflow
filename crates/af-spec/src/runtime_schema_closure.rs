//! P15 canonical schema decision closure.
//!
//! This module executes the three **design directions** the user authorized
//! for P15 (ND-01/C-B, ND-03/C-B, ND-11/C-A) without ever treating that
//! authorization as a ratification: directions live in an explicit
//! evidence table separated from frozen normative constraints, no field/case
//! numbers are allocated, and every full-schema exact-byte claim stays
//! `NOT_EXECUTABLE_MISSING_SCHEMA`.
//!
//! New responsibilities are kept out of the P14 [`crate::runtime_adjudication`]
//! module: the duplicate-edge simulator, candidate field contracts and the
//! candidate/committed envelope matrix live here; version-scope resolution
//! lives in [`crate::runtime_version_scope`]; P15 packet updates live in
//! [`crate::runtime_approval_evidence`].
//!
//! # Status: SCHEMA CLOSURE PREFLIGHT / NOT A NORMATIVE REGISTER

use crate::runtime_drafts::{CANDIDATE_FORBIDDEN_FIELDS, PLAN_NON_SEMANTIC_OBJECTS};
use crate::runtime_validation::ValidationContext;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------
// SCV error vocabulary (task §13.1)
// ---------------------------------------------------------------------------

/// P15 schema-closure validation errors with stable machine codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScvError {
    /// SCV-001: a candidate without direction authorization claims selection.
    UnauthorizedDirectionClaim {
        /// Candidate id.
        candidate_id: String,
    },
    /// SCV-002: a design direction is presented as RATIFIED.
    DirectionMasqueradesRatified {
        /// Detail.
        detail: String,
    },
    /// SCV-003: a duplicate-edge policy is declared complete without definition.
    DuplicatePolicyUndefined {
        /// Detail.
        detail: String,
    },
    /// SCV-004: LockGraph/PlanCore duplicate semantics diverge unrecorded.
    DuplicateSemanticsInconsistencyUnrecorded {
        /// Detail.
        detail: String,
    },
    /// SCV-005: a candidate field lacks a machine type.
    MissingMachineType {
        /// Field path.
        field_path: String,
    },
    /// SCV-006: a candidate record lacks a canonical ordering rule.
    MissingCanonicalOrdering {
        /// Record name.
        record: String,
    },
    /// SCV-007: candidate material forges a canonical/acceptance field.
    CandidateForgedCanonicalField {
        /// Field or fence name.
        field_name: String,
    },
    /// SCV-008: version scope is undeclared yet claimed frozen.
    VersionScopeFrozenClaim {
        /// Detail.
        detail: String,
    },
    /// SCV-009: an unknown version is accepted by default.
    UnknownVersionAccepted {
        /// Detail.
        detail: String,
    },
    /// SCV-010: a draft version token is promoted to a formal version.
    DraftVersionPromoted {
        /// Detail.
        detail: String,
    },
    /// SCV-011: an exact-byte claim lacks independent oracle evidence.
    ExactClaimWithoutOracle {
        /// Detail.
        detail: String,
    },
    /// SCV-012: an approval dependency is unsatisfied.
    ApprovalDependencyUnsatisfied {
        /// Detail.
        detail: String,
    },
    /// SCV-013: an unauthorized registry/ABI mutation is implied.
    UnauthorizedRegistryMutation {
        /// Detail.
        detail: String,
    },
    /// SCV-014: a release gate is reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
    /// SCV-015: a committed envelope is missing required fields.
    CommittedEnvelopeIncomplete {
        /// Detail.
        detail: String,
    },
    /// SCV-016: a committed payload digest does not match its material.
    PayloadDigestMismatch {
        /// Detail.
        detail: String,
    },
    /// SCV-017: an unknown event variant/durable field appears.
    UnknownEventVariant {
        /// Detail.
        detail: String,
    },
}

impl ScvError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            ScvError::UnauthorizedDirectionClaim { .. } => "SCV-001",
            ScvError::DirectionMasqueradesRatified { .. } => "SCV-002",
            ScvError::DuplicatePolicyUndefined { .. } => "SCV-003",
            ScvError::DuplicateSemanticsInconsistencyUnrecorded { .. } => "SCV-004",
            ScvError::MissingMachineType { .. } => "SCV-005",
            ScvError::MissingCanonicalOrdering { .. } => "SCV-006",
            ScvError::CandidateForgedCanonicalField { .. } => "SCV-007",
            ScvError::VersionScopeFrozenClaim { .. } => "SCV-008",
            ScvError::UnknownVersionAccepted { .. } => "SCV-009",
            ScvError::DraftVersionPromoted { .. } => "SCV-010",
            ScvError::ExactClaimWithoutOracle { .. } => "SCV-011",
            ScvError::ApprovalDependencyUnsatisfied { .. } => "SCV-012",
            ScvError::UnauthorizedRegistryMutation { .. } => "SCV-013",
            ScvError::ReleaseGateOpened { .. } => "SCV-014",
            ScvError::CommittedEnvelopeIncomplete { .. } => "SCV-015",
            ScvError::PayloadDigestMismatch { .. } => "SCV-016",
            ScvError::UnknownEventVariant { .. } => "SCV-017",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            ScvError::UnauthorizedDirectionClaim { .. } => "unauthorized_direction_claim",
            ScvError::DirectionMasqueradesRatified { .. } => "direction_masquerades_ratified",
            ScvError::DuplicatePolicyUndefined { .. } => "duplicate_policy_undefined",
            ScvError::DuplicateSemanticsInconsistencyUnrecorded { .. } => {
                "duplicate_semantics_inconsistency_unrecorded"
            }
            ScvError::MissingMachineType { .. } => "missing_machine_type",
            ScvError::MissingCanonicalOrdering { .. } => "missing_canonical_ordering",
            ScvError::CandidateForgedCanonicalField { .. } => "candidate_forged_canonical_field",
            ScvError::VersionScopeFrozenClaim { .. } => "version_scope_frozen_claim",
            ScvError::UnknownVersionAccepted { .. } => "unknown_version_accepted",
            ScvError::DraftVersionPromoted { .. } => "draft_version_promoted",
            ScvError::ExactClaimWithoutOracle { .. } => "exact_claim_without_oracle",
            ScvError::ApprovalDependencyUnsatisfied { .. } => "approval_dependency_unsatisfied",
            ScvError::UnauthorizedRegistryMutation { .. } => "unauthorized_registry_mutation",
            ScvError::ReleaseGateOpened { .. } => "release_gate_opened",
            ScvError::CommittedEnvelopeIncomplete { .. } => "committed_envelope_incomplete",
            ScvError::PayloadDigestMismatch { .. } => "payload_digest_mismatch",
            ScvError::UnknownEventVariant { .. } => "unknown_event_variant",
        }
    }
}

impl std::fmt::Display for ScvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for ScvError {}

// ---------------------------------------------------------------------------
// Authorized design directions (task §1) — distinct from RATIFIED
// ---------------------------------------------------------------------------

/// Authorization level of a design direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DirectionAuthorization {
    /// User-authorized design direction; not ratified, not numbering approval.
    DesignDirectionAuthorized,
    /// Explicitly held for further verification.
    OnHold,
    /// No direction authorization exists.
    NotAuthorized,
}

impl DirectionAuthorization {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DirectionAuthorization::DesignDirectionAuthorized => "DESIGN_DIRECTION_AUTHORIZED",
            DirectionAuthorization::OnHold => "ON_HOLD",
            DirectionAuthorization::NotAuthorized => "NOT_AUTHORIZED",
        }
    }
}

/// One recorded design-direction evidence row.
#[derive(Debug, Clone, Copy)]
pub struct AuthorizedDirection {
    /// Decision id.
    pub decision_id: &'static str,
    /// Candidate id whose direction was authorized.
    pub candidate_id: &'static str,
    /// Authorization level.
    pub authorization: DirectionAuthorization,
    /// What the direction permits.
    pub scope_allowed: &'static [&'static str],
    /// What it explicitly does not permit.
    pub scope_denied: &'static [&'static str],
    /// Normative status after the direction.
    pub normative_status: &'static str,
}

/// The P15 direction evidence. Only three directions are authorized; ND-02 is
/// explicitly on hold; everything else stays unselected.
pub const AUTHORIZED_DIRECTIONS: &[AuthorizedDirection] = &[
    AuthorizedDirection {
        decision_id: "ND-01",
        candidate_id: "ND-01/C-B",
        authorization: DirectionAuthorization::DesignDirectionAuthorized,
        scope_allowed: &[
            "refine candidate record fields and machine types",
            "verify semantic inclusion/exclusion",
            "unregistered draft shapes",
            "experimental encoding on well-grounded substructures",
        ],
        scope_denied: &[
            "formal field_no allocation",
            "treating candidate payload as frozen canonical bytes",
            "changing P3 digest computation",
            "updating PlanCoreDigest golden",
        ],
        normative_status: "DESIGN_DIRECTION_AUTHORIZED (not RATIFIED, not AFIDL_NUMBERING_APPROVED)",
    },
    AuthorizedDirection {
        decision_id: "ND-02",
        candidate_id: "ND-02/C-B",
        authorization: DirectionAuthorization::OnHold,
        scope_allowed: &[
            "non-normative three-policy simulator",
            "independent expected values",
            "candidate comparison",
        ],
        scope_denied: &[
            "modifying P3 LockGraph::build duplicate semantics",
            "declaring a duplicate policy closed",
        ],
        normative_status: "ON_HOLD (AUTH-HOLD-02)",
    },
    AuthorizedDirection {
        decision_id: "ND-03",
        candidate_id: "ND-03/C-B",
        authorization: DirectionAuthorization::DesignDirectionAuthorized,
        scope_allowed: &[
            "candidate/committed dual-type field constraints",
            "authority matrix",
            "structural validation",
        ],
        scope_denied: &[
            "declaring the P5 candidate struct a formal AFIDL type",
            "formal field_no allocation",
        ],
        normative_status: "DESIGN_DIRECTION_AUTHORIZED (not RATIFIED)",
    },
    AuthorizedDirection {
        decision_id: "ND-11",
        candidate_id: "ND-11/C-A",
        authorization: DirectionAuthorization::DesignDirectionAuthorized,
        scope_allowed: &[
            "u32 version primitive",
            "unknown-version fail-closed behavior",
            "version-scope analysis",
        ],
        scope_denied: &[
            "selecting envelope/payload/family scope",
            "merging the three scopes into one field",
        ],
        normative_status: "DESIGN_DIRECTION_AUTHORIZED; SCOPE UNAPPROVED",
    },
];

/// Looks up the direction record for a candidate.
#[must_use]
pub fn direction_for(candidate_id: &str) -> Option<&'static AuthorizedDirection> {
    AUTHORIZED_DIRECTIONS
        .iter()
        .find(|direction| direction.candidate_id == candidate_id)
}

/// SCV-001/SCV-002 guard: only explicitly authorized candidates may be treated
/// as selected, and an authorization never equals ratification.
///
/// # Errors
/// SCV-001 when the candidate has no direction authorization; SCV-002 when a
/// caller claims ratified status.
pub fn check_direction_claim(
    candidate_id: &str,
    claim_ratified: bool,
) -> Result<&'static AuthorizedDirection, ScvError> {
    if claim_ratified {
        return Err(ScvError::DirectionMasqueradesRatified {
            detail: format!(
                "{candidate_id}: DESIGN_DIRECTION_AUTHORIZED is not RATIFIED; no ratification path exists in this repository"
            ),
        });
    }
    let direction =
        direction_for(candidate_id).ok_or_else(|| ScvError::UnauthorizedDirectionClaim {
            candidate_id: candidate_id.to_string(),
        })?;
    if direction.authorization != DirectionAuthorization::DesignDirectionAuthorized {
        return Err(ScvError::UnauthorizedDirectionClaim {
            candidate_id: candidate_id.to_string(),
        });
    }
    Ok(direction)
}

// ---------------------------------------------------------------------------
// ND-01/C-B PlanCore candidate field contract (task §5.2)
// ---------------------------------------------------------------------------

/// Digest participation of one candidate field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DigestParticipation {
    /// Enters the plan-core HashV1 material.
    Included,
    /// Excluded from semantic identity material.
    Excluded,
    /// Participation itself still undecided.
    Undecided,
}

impl DigestParticipation {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DigestParticipation::Included => "INCLUDED",
            DigestParticipation::Excluded => "EXCLUDED",
            DigestParticipation::Undecided => "UNDECIDED",
        }
    }
}

/// Canonical encoding status of one candidate field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CandidateEncodingStatus {
    /// ACE1-primitive substructure is experimentally encodable today.
    PrimitiveExperimentallyEncodable,
    /// Composite type; exact bytes blocked pending formal schema inputs.
    NotExecutableMissingSchema,
    /// Structural invariant only; no byte encoding claimed.
    StructuralOnly,
}

impl CandidateEncodingStatus {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CandidateEncodingStatus::PrimitiveExperimentallyEncodable => {
                "PRIMITIVE_EXPERIMENTALLY_ENCODABLE"
            }
            CandidateEncodingStatus::NotExecutableMissingSchema => "NOT_EXECUTABLE_MISSING_SCHEMA",
            CandidateEncodingStatus::StructuralOnly => "STRUCTURAL_ONLY",
        }
    }
}

/// One field of the ND-01/C-B PlanCore candidate record (task §5.2: the
/// fourteen required contract attributes).
#[derive(Debug, Clone, Copy)]
pub struct PlanCandidateField {
    /// Field path inside the candidate record.
    pub field_path: &'static str,
    /// Semantic role.
    pub semantic_role: &'static str,
    /// Candidate machine type (ACE1 token or composite description).
    pub candidate_machine_type: &'static str,
    /// Requiredness.
    pub requiredness: &'static str,
    /// Cardinality.
    pub cardinality: &'static str,
    /// Ordering policy.
    pub ordering_policy: &'static str,
    /// Null/missing policy.
    pub null_missing_policy: &'static str,
    /// Digest participation.
    pub digest_participation: DigestParticipation,
    /// Source authority.
    pub source_authority: &'static str,
    /// P3 implementation mapping.
    pub implementation_mapping: &'static str,
    /// Canonical encoding status.
    pub canonical_encoding_status: CandidateEncodingStatus,
    /// Numbering requirement (never allocated here).
    pub numbering_requirement: &'static str,
    /// Oracle status.
    pub oracle_status: &'static str,
    /// Compatibility impact.
    pub compatibility_impact: &'static str,
}

/// The ND-01/C-B PlanCore candidate record. Five semantic fields; no field
/// number is allocated (NUMBERING_REQUIRED markers only).
pub const PLAN_CANDIDATE_FIELDS: &[PlanCandidateField] = &[
    PlanCandidateField {
        field_path: "compiler_semantics_version",
        semantic_role: "compiler semantics contract identity",
        candidate_machine_type: "ACE1 string (SpecificationId text)",
        requiredness: "required",
        cardinality: "single",
        ordering_policy: "NFC-key record ordering (field position is not identity)",
        null_missing_policy: "missing => plan build blocked (P3 PLAN_BLOCKED)",
        digest_participation: DigestParticipation::Included,
        source_authority: "v6 §24.2 + P3 plan_core_payload",
        implementation_mapping: "PlanCore::semantics_version (SpecificationId-validated)",
        canonical_encoding_status: CandidateEncodingStatus::PrimitiveExperimentallyEncodable,
        numbering_requirement: "field_no allocation required; none assigned",
        oracle_status: "structural + mutation oracle (Experiment A)",
        compatibility_impact: "edition-tag bytes replaced by ACE1 record at formalization",
    },
    PlanCandidateField {
        field_path: "canonical_record_version",
        semantic_role: "candidate record schema version (u32, fail-closed)",
        candidate_machine_type: "ACE1 uint32 canonical text",
        requiredness: "required",
        cardinality: "single",
        ordering_policy: "NFC-key record ordering",
        null_missing_policy: "unknown version => fail closed, never silent downgrade",
        digest_participation: DigestParticipation::Included,
        source_authority: "AUTH-DIRECTION-03 (ND-11/C-A); scope unapproved",
        implementation_mapping: "no P3 equivalent today (edition tag carries the version)",
        canonical_encoding_status: CandidateEncodingStatus::PrimitiveExperimentallyEncodable,
        numbering_requirement: "field_no allocation required; none assigned",
        oracle_status: "version oracle (Experiment D)",
        compatibility_impact: "draft 1-draft never silently becomes formal @1",
    },
    PlanCandidateField {
        field_path: "semantic_ir_closure",
        semantic_role: "root document plus reachable subflow semantic IR digests",
        candidate_machine_type: "ACE1 list of digest-ref records (composite)",
        requiredness: "required (non-empty closure starts at the root digest)",
        cardinality: "ordered list",
        ordering_policy: "target digest-key sort; closure dedup is a P3 behavior under ND-02 review",
        null_missing_policy: "unresolved pin => PLAN_BLOCKED",
        digest_participation: DigestParticipation::Included,
        source_authority: "v6 §24.2 + P3 plan closure walk",
        implementation_mapping: "PlanCore::semantic_ir_digests (sorted, deduped today)",
        canonical_encoding_status: CandidateEncodingStatus::NotExecutableMissingSchema,
        numbering_requirement: "list container + digest-ref record field_no required",
        oracle_status: "NOT_EXECUTABLE_MISSING_SCHEMA; mutation invariants only",
        compatibility_impact: "duplicate-edge policy (ND-02) may change list semantics",
    },
    PlanCandidateField {
        field_path: "lock_graph_digest",
        semantic_role: "content-addressed dependency LockGraph identity",
        candidate_machine_type: "ACE1 digest-ref record (sha256/lock-graph/hex composite)",
        requiredness: "required",
        cardinality: "single",
        ordering_policy: "NFC-key record ordering",
        null_missing_policy: "LockGraph build failure blocks the plan",
        digest_participation: DigestParticipation::Included,
        source_authority: "v6 §24.2; lock-graph domain already registered",
        implementation_mapping: "PlanCore::lock_graph_digest (P3 DigestRef)",
        canonical_encoding_status: CandidateEncodingStatus::NotExecutableMissingSchema,
        numbering_requirement: "digest-ref record field_no required",
        oracle_status: "domain-separation corpus (frozen HashV1) + structural oracle",
        compatibility_impact: "digest value changes if ND-02 policy changes the edge set",
    },
    PlanCandidateField {
        field_path: "component_pins",
        semantic_role: "exported component contract pins retained by the resolver",
        candidate_machine_type: "ACE1 list of digest-ref records (composite)",
        requiredness: "required (may be an empty list when no component contract exists)",
        cardinality: "ordered list",
        ordering_policy: "target digest-key sort",
        null_missing_policy: "missing pin => fail closed; empty list is a valid explicit value",
        digest_participation: DigestParticipation::Included,
        source_authority: "v6 §24.2 + P3 component_contract_pins",
        implementation_mapping: "PlanCore::component_pins",
        canonical_encoding_status: CandidateEncodingStatus::NotExecutableMissingSchema,
        numbering_requirement: "list container + digest-ref record field_no required",
        oracle_status: "pin mutation oracle (Experiment A)",
        compatibility_impact: "formalization changes byte layout only; pin semantics unchanged",
    },
];

/// Objects that must never enter PlanCore semantic identity (task §5.3).
/// The first nine reuse the P11 frozen exclusion list; the remainder make
/// the P15 §5.3 enumeration explicit.
pub const PLAN_EXCLUDED_OBJECTS: &[&str] = PLAN_NON_SEMANTIC_OBJECTS;

/// Executable exclusion check (task §5.3: boundaries need tests, not prose).
///
/// # Errors
/// SCV-007 when an excluded object appears in candidate identity material.
pub fn verify_plan_exclusions(material_tokens: &[&str]) -> Result<(), ScvError> {
    for token in material_tokens {
        if PLAN_EXCLUDED_OBJECTS.contains(token) {
            return Err(ScvError::CandidateForgedCanonicalField {
                field_name: (*token).to_string(),
            });
        }
    }
    Ok(())
}

/// Every candidate field carries a machine type and an ordering rule.
///
/// # Errors
/// SCV-005/SCV-006 on any contract gap.
pub fn verify_plan_field_contract() -> Result<(), Vec<ScvError>> {
    let mut errors = Vec::new();
    for field in PLAN_CANDIDATE_FIELDS {
        if field.candidate_machine_type.trim().is_empty() {
            errors.push(ScvError::MissingMachineType {
                field_path: field.field_path.to_string(),
            });
        }
        if field.ordering_policy.trim().is_empty() {
            errors.push(ScvError::MissingCanonicalOrdering {
                record: field.field_path.to_string(),
            });
        }
        if field.numbering_requirement.trim().is_empty() {
            errors.push(ScvError::ExactClaimWithoutOracle {
                detail: format!(
                    "{} has no numbering requirement statement",
                    field.field_path
                ),
            });
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

// ---------------------------------------------------------------------------
// ND-02 duplicate-edge policy simulator (task §6) — non-normative
// ---------------------------------------------------------------------------

/// The three duplicate-dependency policies under adjudication.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DuplicatePolicy {
    /// Duplicate edges make the graph invalid.
    Reject,
    /// Edges with identical normative identity are deduplicated.
    Normalize,
    /// Duplicate edges survive and enter canonical material.
    Preserve,
}

impl DuplicatePolicy {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DuplicatePolicy::Reject => "REJECT",
            DuplicatePolicy::Normalize => "NORMALIZE",
            DuplicatePolicy::Preserve => "PRESERVE",
        }
    }
    /// All three policies in fixed order.
    pub const ALL: [DuplicatePolicy; 3] = [
        DuplicatePolicy::Reject,
        DuplicatePolicy::Normalize,
        DuplicatePolicy::Preserve,
    ];
}

/// One simulated graph edge: a target and its direct dependency keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimEdge {
    /// Target digest-key stand-in (opaque string for simulation only).
    pub target: String,
    /// Direct dependency keys, possibly with duplicates.
    pub dependencies: Vec<String>,
}

impl SimEdge {
    /// Builds a simulated edge.
    pub fn new(target: &str, dependencies: &[&str]) -> Self {
        Self {
            target: target.to_string(),
            dependencies: dependencies
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
        }
    }
}

/// One materialized simulator identity (plain SHA-256 over length-framed
/// bytes; explicitly NOT a HashV1 domain digest).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimMaterial {
    /// Stable verdict token.
    pub verdict: String,
    /// Lowercase SHA-256 hex of the framed material.
    pub identity_hex: String,
    /// Number of edge records.
    pub edge_count: usize,
    /// Per-edge dependency counts in target order.
    pub dependency_counts: Vec<usize>,
}

/// Frames one string with a u64 BE length prefix (no concat ambiguity).
fn frame_string(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(&u64::to_be_bytes(value.len() as u64));
    out.extend_from_slice(value.as_bytes());
}

fn plain_sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        write!(out, "{byte:02x}").expect("hex formatting is infallible");
    }
    out
}

/// Detects cycles (including self-dependency) over the edge adjacency.
fn detect_cycle(edges: &[SimEdge]) -> Option<Vec<String>> {
    let mut adjacency: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for edge in edges {
        adjacency
            .entry(edge.target.as_str())
            .or_default()
            .extend(edge.dependencies.iter().map(String::as_str));
    }
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut stack: Vec<&str> = Vec::new();

    for node in adjacency.keys() {
        if let Some(cycle) = visit_cycle_node(node, &adjacency, &mut visited, &mut stack) {
            return Some(cycle);
        }
    }
    None
}

fn visit_cycle_node<'a>(
    node: &'a str,
    adjacency: &BTreeMap<&'a str, Vec<&'a str>>,
    visited: &mut BTreeSet<&'a str>,
    stack: &mut Vec<&'a str>,
) -> Option<Vec<String>> {
    if let Some(position) = stack.iter().position(|entry| *entry == node) {
        let mut cycle: Vec<String> = stack[position..].iter().map(|s| (*s).to_string()).collect();
        cycle.push(node.to_string());
        return Some(cycle);
    }
    if visited.contains(node) {
        return None;
    }
    stack.push(node);
    if let Some(nexts) = adjacency.get(node) {
        for next in nexts {
            if let Some(cycle) = visit_cycle_node(next, adjacency, visited, stack) {
                return Some(cycle);
            }
        }
    }
    stack.pop();
    visited.insert(node);
    None
}

/// Applies one duplicate policy to a fixed input graph (task §6.3).
#[must_use]
pub fn apply_duplicate_policy(edges: &[SimEdge], policy: DuplicatePolicy) -> SimMaterial {
    // Conflicting edge records: the same target declared twice.
    let mut targets: BTreeSet<&str> = BTreeSet::new();
    for edge in edges {
        if !targets.insert(edge.target.as_str()) {
            return SimMaterial {
                verdict: "REJECTED_CONFLICTING_RECORDS".to_string(),
                identity_hex: String::new(),
                edge_count: 0,
                dependency_counts: Vec::new(),
            };
        }
    }

    // Per-policy dependency handling on sorted copies.
    let mut prepared: Vec<SimEdge> = Vec::new();
    for edge in edges {
        let mut deps: Vec<&str> = edge.dependencies.iter().map(String::as_str).collect();
        deps.sort_unstable();
        if policy == DuplicatePolicy::Normalize {
            deps.dedup();
        }
        if policy == DuplicatePolicy::Reject && deps.windows(2).any(|pair| pair[0] == pair[1]) {
            return SimMaterial {
                verdict: "REJECTED_DUPLICATE_EDGE".to_string(),
                identity_hex: String::new(),
                edge_count: 0,
                dependency_counts: Vec::new(),
            };
        }
        prepared.push(SimEdge {
            target: edge.target.clone(),
            dependencies: deps.into_iter().map(str::to_string).collect(),
        });
    }
    prepared.sort_by(|left, right| left.target.cmp(&right.target));

    if detect_cycle(&prepared).is_some() {
        return SimMaterial {
            verdict: "REJECTED_CYCLE".to_string(),
            identity_hex: String::new(),
            edge_count: 0,
            dependency_counts: Vec::new(),
        };
    }

    let mut material = Vec::new();
    material.extend_from_slice(b"af-sim/lock-graph@1\x00");
    material.extend_from_slice(&u64::to_be_bytes(prepared.len() as u64));
    let mut dependency_counts = Vec::new();
    for edge in &prepared {
        frame_string(&mut material, &edge.target);
        material.extend_from_slice(&u64::to_be_bytes(edge.dependencies.len() as u64));
        dependency_counts.push(edge.dependencies.len());
        for dependency in &edge.dependencies {
            frame_string(&mut material, dependency);
        }
    }
    SimMaterial {
        verdict: "MATERIALIZED".to_string(),
        identity_hex: plain_sha256_hex(&material),
        edge_count: prepared.len(),
        dependency_counts,
    }
}

/// Simulates the P3 PlanCore closure behavior: the reachable node set is
/// sorted and deduplicated, so duplicate dependencies collapse away.
#[must_use]
pub fn simulate_plan_closure(edges: &[SimEdge]) -> SimMaterial {
    let mut nodes: BTreeSet<String> = BTreeSet::new();
    for edge in edges {
        nodes.insert(edge.target.clone());
        for dependency in &edge.dependencies {
            nodes.insert(dependency.clone());
        }
    }
    let mut material = Vec::new();
    material.extend_from_slice(b"af-sim/plan-closure@1\x00");
    material.extend_from_slice(&u64::to_be_bytes(nodes.len() as u64));
    for node in &nodes {
        frame_string(&mut material, node);
    }
    SimMaterial {
        verdict: "MATERIALIZED".to_string(),
        identity_hex: plain_sha256_hex(&material),
        edge_count: edges.len(),
        dependency_counts: vec![nodes.len()],
    }
}

/// The P15 fixed simulator fixtures (task §6.2 edge-identity taxonomy).
#[must_use]
pub fn simulator_fixtures() -> Vec<(&'static str, Vec<SimEdge>)> {
    vec![
        ("G1_EMPTY_GRAPH", vec![]),
        (
            "G2_EXACT_DUPLICATE",
            vec![
                SimEdge::new("t-root", &["d-a", "d-a", "d-b"]),
                SimEdge::new("d-a", &[]),
                SimEdge::new("d-b", &[]),
            ],
        ),
        (
            "G3_SAME_TARGET_DIFFERENT_DIGEST",
            vec![
                SimEdge::new("t-root", &["d-a", "d-b"]),
                SimEdge::new("d-a", &[]),
                SimEdge::new("d-b", &[]),
            ],
        ),
        (
            "G3_PRIME_ALTERNATIVE_DIGEST",
            vec![
                SimEdge::new("t-root", &["d-a", "d-c"]),
                SimEdge::new("d-a", &[]),
                SimEdge::new("d-c", &[]),
            ],
        ),
        (
            "G5_REORDERED_SAME_SET",
            vec![
                SimEdge::new("d-b", &[]),
                SimEdge::new("d-a", &[]),
                SimEdge::new("t-root", &["d-b", "d-a", "d-a"]),
            ],
        ),
        (
            "G6_SELF_DEPENDENCY",
            vec![SimEdge::new("t-root", &["t-root"])],
        ),
        (
            "G7_TWO_NODE_CYCLE",
            vec![SimEdge::new("t-a", &["t-b"]), SimEdge::new("t-b", &["t-a"])],
        ),
    ]
}

/// Conflicting-record fixture: the same target declared twice with
/// different dependencies.
#[must_use]
pub fn conflicting_record_fixture() -> Vec<SimEdge> {
    vec![
        SimEdge::new("t-root", &["d-a"]),
        SimEdge::new("t-root", &["d-b"]),
        SimEdge::new("d-a", &[]),
        SimEdge::new("d-b", &[]),
    ]
}

/// One row of the ten-dimension policy impact matrix (task §6 intro).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyImpactRow {
    /// Impact dimension.
    pub dimension: &'static str,
    /// REJECT consequence.
    pub reject: &'static str,
    /// NORMALIZE consequence.
    pub normalize: &'static str,
    /// PRESERVE consequence (current LockGraph behavior).
    pub preserve: &'static str,
}

/// The ten required impact dimensions.
pub const POLICY_IMPACT_MATRIX: &[PolicyImpactRow] = &[
    PolicyImpactRow {
        dimension: "LockGraph Identity",
        reject: "no digest produced on duplicate input",
        normalize: "multiplicity removed before digest",
        preserve: "multiplicity enters the digest (current behavior)",
    },
    PolicyImpactRow {
        dimension: "PlanCore Identity",
        reject: "plan build blocked",
        normalize: "closure dedup makes duplicates invisible (current PlanCore behavior)",
        preserve: "closure dedup still makes duplicates invisible",
    },
    PolicyImpactRow {
        dimension: "Dependency Resolution",
        reject: "ambiguous resolution surfaced as an error",
        normalize: "first equivalent edge wins deterministically",
        preserve: "resolver must define repeated-edge meaning",
    },
    PolicyImpactRow {
        dimension: "Rebuild Determinism",
        reject: "deterministic failure",
        normalize: "deterministic across rebuilds",
        preserve: "deterministic only if input ordering is itself deterministic",
    },
    PolicyImpactRow {
        dimension: "Static Compiler Validity",
        reject: "validity rule explicit",
        normalize: "validity accepts redundant input",
        preserve: "validity silently retains redundancy",
    },
    PolicyImpactRow {
        dimension: "Canonical Ordering",
        reject: "no canonical output on rejection",
        normalize: "target digest-key sort after dedup",
        preserve: "target digest-key sort retains repeats",
    },
    PolicyImpactRow {
        dimension: "Duplicate Dependency Semantics",
        reject: "duplicate is illegal",
        normalize: "duplicate is redundant",
        preserve: "duplicate is meaningful multiplicity",
    },
    PolicyImpactRow {
        dimension: "Dependency Conflict Detection",
        reject: "conflicts and duplicates share the failure path",
        normalize: "conflicts must be detected before dedup",
        preserve: "conflicts can be hidden by multiplicity",
    },
    PolicyImpactRow {
        dimension: "Compatibility",
        reject: "changes current observed LockGraph outcomes",
        normalize: "changes LockGraph; matches PlanCore closure today",
        preserve: "no change to LockGraph; divergence with PlanCore remains",
    },
    PolicyImpactRow {
        dimension: "Future Runtime Replay",
        reject: "replay rejects historical duplicates",
        normalize: "replay converges duplicates",
        preserve: "replay must reproduce multiplicity exactly",
    },
];

/// Edge-identity taxonomy (task §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeIdentityCase {
    /// Case label.
    pub label: &'static str,
    /// Whether the two edges share a normative identity under current evidence.
    pub same_normative_identity: bool,
    /// Blocking prerequisite when identity is undefined.
    pub prerequisite: &'static str,
}

/// The eight required edge-relationship distinctions.
pub const EDGE_IDENTITY_TAXONOMY: &[EdgeIdentityCase] = &[
    EdgeIdentityCase {
        label: "exact duplicate edge",
        same_normative_identity: true,
        prerequisite: "none for identity; policy choice still open",
    },
    EdgeIdentityCase {
        label: "same target, different dependency digest",
        same_normative_identity: false,
        prerequisite: "edge record field_no allocation",
    },
    EdgeIdentityCase {
        label: "same target, different constraints",
        same_normative_identity: false,
        prerequisite: "constraint vocabulary has no machine definition",
    },
    EdgeIdentityCase {
        label: "same dependency from different source records",
        same_normative_identity: false,
        prerequisite: "provenance field not part of the current edge record",
    },
    EdgeIdentityCase {
        label: "same content, different input ordering",
        same_normative_identity: true,
        prerequisite: "canonical ordering already observed in P3 sort",
    },
    EdgeIdentityCase {
        label: "conflicting dependency declarations",
        same_normative_identity: false,
        prerequisite: "conflict diagnostic code needs normative definition",
    },
    EdgeIdentityCase {
        label: "self dependency",
        same_normative_identity: false,
        prerequisite: "acyclicity rule is frozen; rejection token needs numbering",
    },
    EdgeIdentityCase {
        label: "cyclic dependency",
        same_normative_identity: false,
        prerequisite: "acyclicity rule frozen; cycle path reporting is internal",
    },
];

/// Demonstrates the central P15 consistency risk (task §6.4): on G2 the
/// LockGraph simulator yields different identities under NORMALIZE and
/// PRESERVE while the PlanCore closure identity is identical under both.
#[must_use]
pub fn lockgraph_plancore_divergence_demo() -> DivergenceDemo {
    let fixture = simulator_fixtures()
        .into_iter()
        .find(|(label, _)| *label == "G2_EXACT_DUPLICATE")
        .expect("G2 fixture exists")
        .1;
    let normalized = apply_duplicate_policy(&fixture, DuplicatePolicy::Normalize);
    let preserved = apply_duplicate_policy(&fixture, DuplicatePolicy::Preserve);
    let rejected = apply_duplicate_policy(&fixture, DuplicatePolicy::Reject);
    let closure = simulate_plan_closure(&fixture);
    DivergenceDemo {
        lock_identities_differ: normalized.identity_hex != preserved.identity_hex,
        plan_closure_identity: closure.identity_hex,
        plan_closure_invariant_under_policy: true,
        reject_verdict: rejected.verdict,
        normalized_dependency_counts: normalized.dependency_counts,
        preserved_dependency_counts: preserved.dependency_counts,
    }
}

/// Result of the LockGraph/PlanCore divergence demonstration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DivergenceDemo {
    /// LockGraph identities differ between NORMALIZE and PRESERVE.
    pub lock_identities_differ: bool,
    /// PlanCore closure identity (policy-invariant).
    pub plan_closure_identity: String,
    /// Closure identity does not depend on the duplicate policy.
    pub plan_closure_invariant_under_policy: bool,
    /// REJECT policy verdict on the same input.
    pub reject_verdict: String,
    /// Per-edge dependency counts after normalization.
    pub normalized_dependency_counts: Vec<usize>,
    /// Per-edge dependency counts under preservation.
    pub preserved_dependency_counts: Vec<usize>,
}

// ---------------------------------------------------------------------------
// ND-03/C-B candidate/committed dual-type matrix (task §7)
// ---------------------------------------------------------------------------

/// Placement of one envelope field across the candidate/committed boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FieldPlacement {
    /// Present on the external candidate (untrusted until ingress).
    CandidateOnly,
    /// Present only on the committed envelope.
    CommittedOnly,
    /// Candidate may declare; ingress validates and acceptance rechecks.
    SharedWithValidation,
    /// Derived by the canonical writer during acceptance.
    DerivedDuringAcceptance,
    /// Operational metadata, not semantic identity.
    OperationalMetadata,
    /// Required for deterministic replay interpretation.
    ReplayRelevant,
}

impl FieldPlacement {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FieldPlacement::CandidateOnly => "CANDIDATE_ONLY",
            FieldPlacement::CommittedOnly => "COMMITTED_ONLY",
            FieldPlacement::SharedWithValidation => "SHARED_WITH_VALIDATION",
            FieldPlacement::DerivedDuringAcceptance => "DERIVED_DURING_ACCEPTANCE",
            FieldPlacement::OperationalMetadata => "OPERATIONAL_METADATA",
            FieldPlacement::ReplayRelevant => "REPLAY_RELEVANT",
        }
    }
}

/// One row of the dual-type field matrix (task §7.4). The four authority
/// booleans are independent classifications, so the excessive-bools lint is
/// intentionally allowed rather than hiding them behind an enum.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy)]
pub struct EnvelopeFieldMatrixRow {
    /// v6 §22.5 order, 1-based (the audited 15 fields).
    pub v6_order: u8,
    /// Field name.
    pub field_name: &'static str,
    /// Placement tags.
    pub placements: &'static [FieldPlacement],
    /// Whether an external candidate may carry the value.
    pub candidate_may_declare: bool,
    /// Whether ingress must validate the value.
    pub ingress_validates: bool,
    /// Whether canonical acceptance rechecks the value.
    pub acceptance_rechecks: bool,
    /// Whether the canonical writer assigns the value.
    pub writer_assigns: bool,
}

/// The fifteen-row dual-type matrix. The four acceptance-assigned fields
/// (P11 CANDIDATE_FORBIDDEN_FIELDS) are CommittedOnly/Derived; the P5
/// candidate struct fields are SharedWithValidation.
pub const ENVELOPE_FIELD_MATRIX: &[EnvelopeFieldMatrixRow] = &[
    EnvelopeFieldMatrixRow {
        v6_order: 1,
        field_name: "event_id",
        placements: &[
            FieldPlacement::CommittedOnly,
            FieldPlacement::DerivedDuringAcceptance,
            FieldPlacement::ReplayRelevant,
        ],
        candidate_may_declare: false,
        ingress_validates: false,
        acceptance_rechecks: true,
        writer_assigns: true,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 2,
        field_name: "event_key",
        placements: &[
            FieldPlacement::SharedWithValidation,
            FieldPlacement::ReplayRelevant,
        ],
        candidate_may_declare: true,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: false,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 3,
        field_name: "run_id",
        placements: &[
            FieldPlacement::SharedWithValidation,
            FieldPlacement::ReplayRelevant,
        ],
        candidate_may_declare: true,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: false,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 4,
        field_name: "execution_epoch",
        placements: &[
            FieldPlacement::SharedWithValidation,
            FieldPlacement::ReplayRelevant,
        ],
        candidate_may_declare: true,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: false,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 5,
        field_name: "journal_seq",
        placements: &[
            FieldPlacement::CommittedOnly,
            FieldPlacement::DerivedDuringAcceptance,
            FieldPlacement::ReplayRelevant,
        ],
        candidate_may_declare: false,
        ingress_validates: false,
        acceptance_rechecks: true,
        writer_assigns: true,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 6,
        field_name: "event_type",
        placements: &[
            FieldPlacement::SharedWithValidation,
            FieldPlacement::ReplayRelevant,
        ],
        candidate_may_declare: true,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: false,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 7,
        field_name: "payload_schema_version",
        placements: &[
            FieldPlacement::CommittedOnly,
            FieldPlacement::DerivedDuringAcceptance,
            FieldPlacement::ReplayRelevant,
        ],
        candidate_may_declare: false,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: true,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 8,
        field_name: "logical_time",
        placements: &[
            FieldPlacement::CommittedOnly,
            FieldPlacement::DerivedDuringAcceptance,
        ],
        candidate_may_declare: false,
        ingress_validates: false,
        acceptance_rechecks: true,
        writer_assigns: true,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 9,
        field_name: "source",
        placements: &[FieldPlacement::SharedWithValidation],
        candidate_may_declare: true,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: false,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 10,
        field_name: "target",
        placements: &[FieldPlacement::SharedWithValidation],
        candidate_may_declare: true,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: false,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 11,
        field_name: "causation",
        placements: &[FieldPlacement::SharedWithValidation],
        candidate_may_declare: true,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: false,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 12,
        field_name: "payload",
        placements: &[
            FieldPlacement::SharedWithValidation,
            FieldPlacement::ReplayRelevant,
        ],
        candidate_may_declare: true,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: false,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 13,
        field_name: "payload_digest",
        placements: &[
            FieldPlacement::CommittedOnly,
            FieldPlacement::DerivedDuringAcceptance,
            FieldPlacement::ReplayRelevant,
        ],
        candidate_may_declare: false,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: true,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 14,
        field_name: "dedupe_digest",
        placements: &[
            FieldPlacement::CommittedOnly,
            FieldPlacement::DerivedDuringAcceptance,
        ],
        candidate_may_declare: false,
        ingress_validates: true,
        acceptance_rechecks: true,
        writer_assigns: true,
    },
    EnvelopeFieldMatrixRow {
        v6_order: 15,
        field_name: "committed_at",
        placements: &[
            FieldPlacement::CommittedOnly,
            FieldPlacement::DerivedDuringAcceptance,
            FieldPlacement::OperationalMetadata,
        ],
        candidate_may_declare: false,
        ingress_validates: false,
        acceptance_rechecks: true,
        writer_assigns: true,
    },
];

/// Fields a candidate must never carry: the P11 four plus the writer fence
/// and the committed payload digest (task §7.3 adds the last two).
pub const CANDIDATE_FORBIDDEN_P15: &[&str] = &[
    "event_id",
    "journal_seq",
    "logical_time",
    "committed_at",
    "journal_writer_fence",
    "payload_digest",
];

/// Validates the field set an external candidate attempts to carry.
///
/// # Errors
/// SCV-007 for any canonical/assigned field or fence; SCV-017 for unknown
/// durable fields/event variants.
pub fn validate_candidate_fields(
    declared_fields: &[&str],
    known_event_variants: &[&str],
    attempted_variant: Option<&str>,
) -> Result<(), ScvError> {
    for field in declared_fields {
        if CANDIDATE_FORBIDDEN_P15.contains(field) || CANDIDATE_FORBIDDEN_FIELDS.contains(field) {
            return Err(ScvError::CandidateForgedCanonicalField {
                field_name: (*field).to_string(),
            });
        }
        let known = ENVELOPE_FIELD_MATRIX
            .iter()
            .any(|row| row.field_name == *field);
        if !known {
            return Err(ScvError::UnknownEventVariant {
                detail: format!("unknown durable field {field}"),
            });
        }
    }
    if let Some(variant) = attempted_variant {
        if !known_event_variants.contains(&variant) {
            return Err(ScvError::UnknownEventVariant {
                detail: format!("unknown event variant {variant}"),
            });
        }
    }
    Ok(())
}

/// Validates a committed envelope: all fifteen fields present and the
/// payload digest matching its material.
///
/// # Errors
/// SCV-015 for a missing required field; SCV-016 for a digest mismatch.
pub fn validate_committed_envelope(
    present_fields: &[&str],
    digest_matches: bool,
) -> Result<(), ScvError> {
    let present: BTreeSet<&str> = present_fields.iter().copied().collect();
    for row in ENVELOPE_FIELD_MATRIX {
        if !present.contains(row.field_name) {
            return Err(ScvError::CommittedEnvelopeIncomplete {
                detail: format!("committed envelope missing {}", row.field_name),
            });
        }
    }
    if !digest_matches {
        return Err(ScvError::PayloadDigestMismatch {
            detail: "committed payload_digest does not match the payload material".to_string(),
        });
    }
    Ok(())
}

/// Validates the Run/Epoch binding a candidate claims against the store's
/// current ownership state (task §7.5 negative case 6).
///
/// # Errors
/// SCV-017 when the candidate names a Run or epoch the store does not hold.
pub fn validate_run_epoch_binding(
    candidate_run: &str,
    candidate_epoch: u64,
    store_run: &str,
    store_epoch: u64,
) -> Result<(), ScvError> {
    if candidate_run != store_run || candidate_epoch != store_epoch {
        Err(ScvError::UnknownEventVariant {
            detail: format!(
                "candidate run/epoch {candidate_run}@{candidate_epoch} does not match store {store_run}@{store_epoch}"
            ),
        })
    } else {
        Ok(())
    }
}

/// The ten required bidirectional negative cases (task §7.5), each with the
/// stable rejection code the runner must observe.
pub const ENVELOPE_NEGATIVE_CASES: &[(&str, &str, &str)] = &[
    ("ENV-NEG-01", "candidate forges journal_seq", "SCV-007"),
    ("ENV-NEG-02", "candidate forges event_id", "SCV-007"),
    ("ENV-NEG-03", "candidate forges committed_at", "SCV-007"),
    ("ENV-NEG-04", "candidate forges logical_time", "SCV-007"),
    (
        "ENV-NEG-05",
        "candidate forges journal writer fence",
        "SCV-007",
    ),
    (
        "ENV-NEG-06",
        "candidate presents wrong run/epoch binding",
        "SCV-017",
    ),
    (
        "ENV-NEG-07",
        "candidate carries unknown durable field",
        "SCV-017",
    ),
    (
        "ENV-NEG-08",
        "candidate carries unknown event variant",
        "SCV-017",
    ),
    (
        "ENV-NEG-09",
        "committed envelope missing a required field",
        "SCV-015",
    ),
    ("ENV-NEG-10", "committed payload_digest mismatch", "SCV-016"),
];

// ---------------------------------------------------------------------------
// ND-06 preliminary EventKey review (task §9) — dependency unsatisfied
// ---------------------------------------------------------------------------

/// One field of the structured EventKey candidate.
#[derive(Debug, Clone, Copy)]
pub struct EventKeyCandidateField {
    /// Field name.
    pub field_name: &'static str,
    /// Semantic role.
    pub role: &'static str,
    /// Why the field is needed.
    pub rationale: &'static str,
    /// Current blocking prerequisite.
    pub blocker: &'static str,
}

/// The preliminary structured EventKey candidate. DeliveryId stays a
/// separate concept; none of this is a formal schema.
pub const EVENT_KEY_CANDIDATE_FIELDS: &[EventKeyCandidateField] = &[
    EventKeyCandidateField {
        field_name: "run_id",
        role: "run namespace",
        rationale: "EventKey uniqueness is scoped to one Run",
        blocker: "Run identity wire bytes not frozen",
    },
    EventKeyCandidateField {
        field_name: "execution_epoch",
        role: "epoch namespace",
        rationale: "owner takeover opens a new epoch inside the Run",
        blocker: "epoch manifest AFIDL missing",
    },
    EventKeyCandidateField {
        field_name: "logical_occurrence_binding",
        role: "logical interaction/occurrence identity",
        rationale: "binds the fact to the semantic slot it occupies",
        blocker: "occurrence vocabulary has no wire representation",
    },
    EventKeyCandidateField {
        field_name: "producer_identity",
        role: "candidate producer identity",
        rationale: "distinguishes producers without granting writer authority",
        blocker: "producer identity vocabulary not frozen",
    },
    EventKeyCandidateField {
        field_name: "semantic_uniqueness_slot",
        role: "idempotency slot",
        rationale: "same key + same material is a duplicate delivery",
        blocker: "dedupe material boundary pending ND-10",
    },
    EventKeyCandidateField {
        field_name: "delivery_id",
        role: "delivery attempt identity (separate from EventKey)",
        rationale: "retries get distinct delivery ids but the same EventKey",
        blocker: "delivery id scope not machine-defined",
    },
];

/// ND-06 hard dependency on ND-03 remains unsatisfied because the envelope
/// candidate has no field closure (no allocated field numbers).
pub const ND06_DEPENDENCY: &str = "ND-03 envelope field closure (field_no allocation)";

/// Whether the ND-06 preliminary review can complete formally. It cannot in
/// P15: the ND-03 dependency is intentionally still open.
#[must_use]
pub fn nd06_formal_completion_allowed() -> bool {
    false
}

/// Owner takeover must not change the EventKey of an in-flight fact: the key
/// binds Run/epoch-scoped semantic slots, not the current writer.
#[must_use]
pub fn event_key_stable_under_takeover(key_before: &str, key_after: &str) -> bool {
    key_before == key_after
}

// ---------------------------------------------------------------------------
// Master validator (task §13.1, SCV-001..SCV-017)
// ---------------------------------------------------------------------------

/// Validates the P15 schema-closure layer.
#[must_use]
pub fn validate_schema_closure(
    root: &std::path::Path,
    context: &ValidationContext,
) -> Vec<ScvError> {
    let mut errors = Vec::new();

    // SCV-001/002: direction table integrity.
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for direction in AUTHORIZED_DIRECTIONS {
        if !seen.insert(direction.candidate_id) {
            errors.push(ScvError::UnauthorizedDirectionClaim {
                candidate_id: direction.candidate_id.to_string(),
            });
        }
        if direction.normative_status.contains("RATIFIED")
            && !direction.normative_status.contains("not RATIFIED")
        {
            errors.push(ScvError::DirectionMasqueradesRatified {
                detail: format!("{} presents ratified status", direction.candidate_id),
            });
        }
        if direction.scope_denied.is_empty() {
            errors.push(ScvError::DirectionMasqueradesRatified {
                detail: format!(
                    "{} lacks explicit denied-scope boundaries",
                    direction.candidate_id
                ),
            });
        }
    }
    // The three authorized directions must be exactly the task-§1 set.
    for candidate_id in ["ND-01/C-B", "ND-03/C-B", "ND-11/C-A"] {
        let direction = direction_for(candidate_id).expect("direction row exists");
        if direction.authorization != DirectionAuthorization::DesignDirectionAuthorized {
            errors.push(ScvError::UnauthorizedDirectionClaim {
                candidate_id: candidate_id.to_string(),
            });
        }
    }
    let hold = direction_for("ND-02/C-B").expect("hold row exists");
    if hold.authorization != DirectionAuthorization::OnHold {
        errors.push(ScvError::DuplicatePolicyUndefined {
            detail: "ND-02/C-B must remain ON_HOLD (AUTH-HOLD-02)".to_string(),
        });
    }

    // SCV-003/004: all three policies defined and the divergence recorded.
    if DuplicatePolicy::ALL.len() != 3 {
        errors.push(ScvError::DuplicatePolicyUndefined {
            detail: "the three duplicate policies must all be defined".to_string(),
        });
    }
    let demo = lockgraph_plancore_divergence_demo();
    if !(demo.lock_identities_differ && demo.plan_closure_invariant_under_policy) {
        errors.push(ScvError::DuplicateSemanticsInconsistencyUnrecorded {
            detail: "LockGraph/PlanCore duplicate divergence must be demonstrated".to_string(),
        });
    }

    // SCV-005/006/011: PlanCore field contract completeness.
    if let Err(contract_errors) = verify_plan_field_contract() {
        errors.extend(contract_errors);
    }

    // SCV-007: the exclusion boundary must accept legitimate plan material.
    // The negative side (every excluded object is rejected) is covered by
    // the schema_closure integration tests.
    let plan_identity_material = [
        "compiler_semantics_version",
        "canonical_record_version",
        "semantic_ir_closure",
        "lock_graph_digest",
        "component_pins",
    ];
    if let Err(error) = verify_plan_exclusions(&plan_identity_material) {
        errors.push(error);
    }

    // SCV-012: ND-06 dependency stays unsatisfied.
    if nd06_formal_completion_allowed() {
        errors.push(ScvError::ApprovalDependencyUnsatisfied {
            detail: "ND-06 cannot complete while ND-03 field closure is open".to_string(),
        });
    }

    // SCV-013: draft families remain unregistered.
    if context
        .registered_specifications
        .contains(crate::runtime_drafts::PLAN_FAMILY_PROPOSAL)
        || context
            .registered_specifications
            .contains(crate::runtime_drafts::JOURNAL_FAMILY_PROPOSAL)
    {
        errors.push(ScvError::UnauthorizedRegistryMutation {
            detail: "runtime draft family appears in the registered set".to_string(),
        });
    }

    // SCV-014: release gate stays closed.
    if let Err(error) = crate::runtime_adjudication::verify_release_gate(root, context) {
        errors.push(ScvError::ReleaseGateOpened {
            detail: format!("{error:?}"),
        });
    }

    errors
}

// ---------------------------------------------------------------------------
// Projections
// ---------------------------------------------------------------------------

const PLAN_SCHEMA: &str = "agentflow.internal.plan-candidate-schema/1-draft";
const DUPLICATE_SCHEMA: &str = "agentflow.internal.duplicate-edge-policy/1-draft";
const ENVELOPE_SCHEMA: &str = "agentflow.internal.envelope-dual-type/1-draft";

/// Schema marker for tests and the committed file.
#[must_use]
pub fn plan_schema() -> &'static str {
    PLAN_SCHEMA
}
/// Schema marker for tests and the committed file.
#[must_use]
pub fn duplicate_schema() -> &'static str {
    DUPLICATE_SCHEMA
}
/// Schema marker for tests and the committed file.
#[must_use]
pub fn envelope_schema() -> &'static str {
    ENVELOPE_SCHEMA
}

/// Renders the ND-01/C-B PlanCore candidate field contract projection.
#[must_use]
pub fn plan_candidate_json() -> String {
    let fields: Vec<serde_json::Value> = PLAN_CANDIDATE_FIELDS
        .iter()
        .map(|field| {
            serde_json::json!({
                "field_path": field.field_path,
                "semantic_role": field.semantic_role,
                "candidate_machine_type": field.candidate_machine_type,
                "requiredness": field.requiredness,
                "cardinality": field.cardinality,
                "ordering_policy": field.ordering_policy,
                "null_missing_policy": field.null_missing_policy,
                "digest_participation": field.digest_participation.as_str(),
                "source_authority": field.source_authority,
                "implementation_mapping": field.implementation_mapping,
                "canonical_encoding_status": field.canonical_encoding_status.as_str(),
                "numbering_requirement": field.numbering_requirement,
                "oracle_status": field.oracle_status,
                "compatibility_impact": field.compatibility_impact,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": PLAN_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "direction_authorization": "DESIGN_DIRECTION_AUTHORIZED (not RATIFIED)",
        "decision_id": "ND-01",
        "candidate_id": "ND-01/C-B",
        "field_count": PLAN_CANDIDATE_FIELDS.len(),
        "fields": fields,
        "excluded_objects": PLAN_EXCLUDED_OBJECTS,
        "formal_field_no_allocated": false,
        "exact_wire_bytes_claimed": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("plan candidate projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the ND-02 duplicate-edge policy decision record projection.
#[must_use]
pub fn duplicate_edge_json() -> String {
    let fixture_results: Vec<serde_json::Value> = simulator_fixtures()
        .into_iter()
        .map(|(label, edges)| {
            let policies: Vec<serde_json::Value> = DuplicatePolicy::ALL
                .iter()
                .map(|policy| {
                    let material = apply_duplicate_policy(&edges, *policy);
                    serde_json::json!({
                        "policy": policy.as_str(),
                        "verdict": material.verdict,
                        "identity_hex": material.identity_hex,
                        "edge_count": material.edge_count,
                        "dependency_counts": material.dependency_counts,
                    })
                })
                .collect();
            serde_json::json!({
                "fixture": label,
                "plan_closure": simulate_plan_closure(&edges),
                "policies": policies,
            })
        })
        .collect();
    let conflicting: Vec<serde_json::Value> = DuplicatePolicy::ALL
        .iter()
        .map(|policy| {
            let material = apply_duplicate_policy(&conflicting_record_fixture(), *policy);
            serde_json::json!({
                "policy": policy.as_str(),
                "verdict": material.verdict,
                "identity_hex": material.identity_hex,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": DUPLICATE_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "decision_id": "ND-02",
        "candidate_id": "ND-02/C-B",
        "direction_authorization": "ON_HOLD (AUTH-HOLD-02)",
        "identity_hash_note": "plain simulator SHA-256 over length-framed bytes; not a HashV1 domain digest",
        "impact_matrix": POLICY_IMPACT_MATRIX.iter().map(|row| {
            serde_json::json!({
                "dimension": row.dimension,
                "REJECT": row.reject,
                "NORMALIZE": row.normalize,
                "PRESERVE": row.preserve,
            })
        }).collect::<Vec<_>>(),
        "edge_identity_taxonomy": EDGE_IDENTITY_TAXONOMY,
        "fixtures": fixture_results,
        "conflicting_record_fixture": conflicting,
        "divergence_demo": lockgraph_plancore_divergence_demo(),
        "p3_behavior_modified": false,
        "formal_closure_claimed": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("duplicate edge projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the ND-03/C-B candidate/committed dual-type matrix projection.
#[must_use]
pub fn envelope_matrix_json() -> String {
    let rows: Vec<serde_json::Value> = ENVELOPE_FIELD_MATRIX
        .iter()
        .map(|row| {
            serde_json::json!({
                "v6_order": row.v6_order,
                "field_name": row.field_name,
                "placements": row.placements.iter().map(|placement| placement.as_str()).collect::<Vec<_>>(),
                "candidate_may_declare": row.candidate_may_declare,
                "ingress_validates": row.ingress_validates,
                "acceptance_rechecks": row.acceptance_rechecks,
                "writer_assigns": row.writer_assigns,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": ENVELOPE_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "decision_id": "ND-03",
        "candidate_id": "ND-03/C-B",
        "direction_authorization": "DESIGN_DIRECTION_AUTHORIZED (not RATIFIED)",
        "committed_field_count": ENVELOPE_FIELD_MATRIX.len(),
        "matrix": rows,
        "candidate_forbidden_fields": CANDIDATE_FORBIDDEN_P15,
        "negative_cases": ENVELOPE_NEGATIVE_CASES.iter().map(|(case_id, title, code)| {
            serde_json::json!({
                "case_id": case_id,
                "title": title,
                "expected_code": code,
            })
        }).collect::<Vec<_>>(),
        "p5_struct_promoted_to_afidl": false,
        "formal_field_no_allocated": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("envelope matrix projection serializes");
    rendered.push('\n');
    rendered
}

// ---------------------------------------------------------------------------
// Independent schema-closure oracle runner (task §11)
// ---------------------------------------------------------------------------

/// One executed schema-closure oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaOracleVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matched the independent Python expected.
    pub passed: bool,
    /// Failure detail (empty on pass).
    pub detail: String,
    /// Experiment label A-E.
    pub experiment: String,
}

const SCHEMA_ORACLE_RELATIVE: &str =
    "docs/implementation/drafts/runtime-schema-closure/schema-closure-oracle.json";

/// Loads and executes the independently generated schema-closure oracle.
///
/// # Errors
/// Corpus read/parse/provenance failures as [`ScvError`] (SCV-011/SCV-007).
pub fn run_schema_closure_oracle(
    root: &std::path::Path,
) -> Result<Vec<SchemaOracleVerdict>, ScvError> {
    let path = root.join(SCHEMA_ORACLE_RELATIVE);
    let text =
        std::fs::read_to_string(&path).map_err(|error| ScvError::ExactClaimWithoutOracle {
            detail: format!("{SCHEMA_ORACLE_RELATIVE}: {error}"),
        })?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| ScvError::ExactClaimWithoutOracle {
            detail: format!("parse: {error}"),
        })?;

    // Provenance gate: independent Python generator, draft markers only.
    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(ScvError::ExactClaimWithoutOracle {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(ScvError::ExactClaimWithoutOracle {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(ScvError::ExactClaimWithoutOracle {
            detail: "schema-closure corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("schema-closure-oracle.py")
    {
        return Err(ScvError::ExactClaimWithoutOracle {
            detail: "generator provenance must be the independent Python schema-closure tool"
                .to_string(),
        });
    }

    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(ScvError::ExactClaimWithoutOracle {
            detail: "cases array missing".to_string(),
        })?;

    let mut verdicts = Vec::new();
    for case in cases {
        let case_id = case
            .get("case_id")
            .and_then(|value| value.as_str())
            .unwrap_or("<unknown>")
            .to_string();
        let experiment = case
            .get("experiment")
            .and_then(|value| value.as_str())
            .unwrap_or("?")
            .to_string();
        let case_type = case
            .get("case_type")
            .and_then(|value| value.as_str())
            .unwrap_or("<unknown>");
        let (passed, detail) = match case_type {
            "ace1" => run_ace1(case),
            "duplicate-edge" => run_duplicate_edge(case),
            "envelope" => run_envelope(case),
            "run-epoch" => run_run_epoch(case),
            "committed-envelope" => run_committed(case),
            "version" => run_version(case),
            "version-token" => run_version_token(case),
            "recovery" => run_recovery(case),
            "eventkey" => run_eventkey(case),
            "takeover" => run_takeover(case),
            other => (false, format!("unknown case_type {other}")),
        };
        verdicts.push(SchemaOracleVerdict {
            case_id,
            passed,
            detail,
            experiment,
        });
    }
    Ok(verdicts)
}

fn verdict(passed: bool, detail: String) -> (bool, String) {
    (passed, detail)
}

fn run_ace1(case: &serde_json::Value) -> (bool, String) {
    use crate::runtime_preflight::{ExperimentalDraftShape, encode_experimental};
    let shape: ExperimentalDraftShape = match serde_json::from_value(case["shape"].clone()) {
        Ok(shape) => shape,
        Err(error) => return verdict(false, format!("shape parse: {error}")),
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
                verdict(
                    matches,
                    if matches {
                        String::new()
                    } else {
                        format!("expected {expected_error}, got {}", error.code())
                    },
                )
            }
            Ok(_) => verdict(false, "negative case encoded successfully".to_string()),
        }
    } else {
        let expected = case["expected_ace1_utf8"].as_str().unwrap_or_default();
        match encode_experimental(&shape) {
            Ok(actual) => {
                let actual_text = String::from_utf8(actual.bytes).unwrap_or_default();
                verdict(
                    actual_text == expected,
                    if actual_text == expected {
                        String::new()
                    } else {
                        format!("Rust {actual_text} != Python {expected}")
                    },
                )
            }
            Err(error) => verdict(false, format!("unexpected failure: {error:?}")),
        }
    }
}

fn parse_edges(case: &serde_json::Value) -> Vec<SimEdge> {
    case["edges"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .map(|row| SimEdge {
                    target: row["target"].as_str().unwrap_or_default().to_string(),
                    dependencies: row["dependencies"]
                        .as_array()
                        .map(|deps| {
                            deps.iter()
                                .map(|value| value.as_str().unwrap_or_default().to_string())
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn run_duplicate_edge(case: &serde_json::Value) -> (bool, String) {
    let edges = parse_edges(case);
    let policy = match case["policy"].as_str().unwrap_or_default() {
        "REJECT" => DuplicatePolicy::Reject,
        "NORMALIZE" => DuplicatePolicy::Normalize,
        "PRESERVE" => DuplicatePolicy::Preserve,
        other => return verdict(false, format!("unknown policy {other}")),
    };
    let actual = apply_duplicate_policy(&edges, policy);
    let expected = &case["expected"];
    let mut problems = Vec::new();
    if actual.verdict != expected["verdict"].as_str().unwrap_or_default() {
        problems.push(format!(
            "verdict {} != {}",
            actual.verdict,
            expected["verdict"].as_str().unwrap_or_default()
        ));
    }
    if actual.verdict == "MATERIALIZED" {
        if actual.identity_hex != expected["identity_hex"].as_str().unwrap_or_default() {
            problems.push("identity_hex mismatch".to_string());
        }
        let expected_counts: Vec<usize> = expected["dependency_counts"]
            .as_array()
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| value.as_u64().and_then(|n| usize::try_from(n).ok()))
                    .collect()
            })
            .unwrap_or_default();
        if actual.dependency_counts != expected_counts {
            problems.push(format!(
                "dependency_counts {:?} != {expected_counts:?}",
                actual.dependency_counts
            ));
        }
        let closure = simulate_plan_closure(&edges);
        if closure.identity_hex
            != case["expected_plan_closure"]["identity_hex"]
                .as_str()
                .unwrap_or_default()
        {
            problems.push("plan closure identity mismatch".to_string());
        }
    }
    verdict(problems.is_empty(), problems.join("; "))
}

fn run_envelope(case: &serde_json::Value) -> (bool, String) {
    let fields: Vec<&str> = case["declared_fields"]
        .as_array()
        .map(|values| values.iter().filter_map(|value| value.as_str()).collect())
        .unwrap_or_default();
    let variant = case["attempted_variant"].as_str();
    let result = validate_candidate_fields(&fields, &crate::JOURNAL_EVENT_FAMILY, variant);
    compare_error_code(result, case["expected_code"].as_str().unwrap_or_default())
}

fn run_run_epoch(case: &serde_json::Value) -> (bool, String) {
    let candidate = &case["candidate"];
    let store = &case["store"];
    let result = validate_run_epoch_binding(
        candidate["run_id"].as_str().unwrap_or_default(),
        candidate["epoch"].as_u64().unwrap_or(0),
        store["run_id"].as_str().unwrap_or_default(),
        store["epoch"].as_u64().unwrap_or(0),
    );
    compare_error_code(result, case["expected_code"].as_str().unwrap_or_default())
}

fn run_committed(case: &serde_json::Value) -> (bool, String) {
    let present: Vec<&str> = if case["present_fields"] == "ALL_FIFTEEN" {
        ENVELOPE_FIELD_MATRIX
            .iter()
            .map(|row| row.field_name)
            .collect()
    } else {
        case["present_fields"]
            .as_array()
            .map(|values| values.iter().filter_map(|value| value.as_str()).collect())
            .unwrap_or_default()
    };
    let digest_matches = case["digest_matches"].as_bool().unwrap_or(true);
    let result = validate_committed_envelope(&present, digest_matches);
    compare_error_code(result, case["expected_code"].as_str().unwrap_or_default())
}

fn compare_error_code(result: Result<(), ScvError>, expected_code: &str) -> (bool, String) {
    match (result, expected_code) {
        (Ok(()), "") => verdict(true, String::new()),
        (Err(error), code) if error.code() == code => verdict(true, String::new()),
        (Err(error), code) => verdict(
            false,
            format!("expected {code}, got {} {error:?}", error.code()),
        ),
        (Ok(()), code) => verdict(false, format!("expected {code} but validation accepted")),
    }
}

fn json_u32(value: &serde_json::Value, key: &str) -> u32 {
    value
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .and_then(|number| u32::try_from(number).ok())
        .unwrap_or(0)
}

/// Builds the non-normative registry candidate from independent oracle
/// JSON. Public for reuse by the P16 contract-alignment runner.
#[must_use]
pub fn build_registry(
    value: &serde_json::Value,
) -> crate::runtime_version_scope::VersionRegistryCandidate {
    use crate::runtime_version_scope::VersionRegistryCandidate;
    let mut registry = VersionRegistryCandidate::new();
    for family in value["families"].as_array().into_iter().flatten() {
        if let Some(version) = family.as_u64().and_then(|n| u32::try_from(n).ok()) {
            registry = registry.with_family(version);
        }
    }
    for envelope in value["envelopes"].as_array().into_iter().flatten() {
        if let Some(version) = envelope.as_u64().and_then(|n| u32::try_from(n).ok()) {
            registry = registry.with_envelope(version);
        }
    }
    if let Some(payloads) = value["payloads"].as_object() {
        for (payload_type, versions) in payloads {
            for version in versions.as_array().into_iter().flatten() {
                if let Some(version) = version.as_u64().and_then(|n| u32::try_from(n).ok()) {
                    registry = registry.with_payload(payload_type, version);
                }
            }
        }
    }
    if let Some(compatibility) = value["family_envelope"].as_object() {
        for (family, envelopes) in compatibility {
            for envelope in envelopes.as_array().into_iter().flatten() {
                if let (Ok(family), Some(envelope)) = (
                    family.parse::<u32>(),
                    envelope.as_u64().and_then(|n| u32::try_from(n).ok()),
                ) {
                    registry = registry.with_family_envelope(family, envelope);
                }
            }
        }
    }
    if let Some(upcasters) = value["upcasters"].as_array() {
        for entry in upcasters {
            if let Some(pair) = entry.as_array()
                && let (Some(payload_type), Some(version)) = (
                    pair.first().and_then(serde_json::Value::as_str),
                    pair.get(1)
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok()),
                )
            {
                registry = registry.with_upcaster(payload_type, version);
            }
        }
    }
    registry
}

fn run_version(case: &serde_json::Value) -> (bool, String) {
    use crate::runtime_version_scope::{VersionQuery, VersionRegistryCandidate};
    let registry: VersionRegistryCandidate = build_registry(&case["registry"]);
    let query_value = &case["query"];
    let query = VersionQuery {
        spec_family_version: json_u32(query_value, "spec_family_version"),
        envelope_schema_version: json_u32(query_value, "envelope_schema_version"),
        payload_type: query_value["payload_type"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        payload_schema_version: json_u32(query_value, "payload_schema_version"),
    };
    let actual = registry.resolve(&query).as_str();
    let expected = case["expected_verdict"].as_str().unwrap_or_default();
    verdict(
        actual == expected,
        if actual == expected {
            String::new()
        } else {
            format!("Rust {actual} != Python {expected}")
        },
    )
}

fn run_version_token(case: &serde_json::Value) -> (bool, String) {
    use crate::runtime_version_scope::formal_version_allowed;
    let token = case["token"].as_str().unwrap_or_default();
    let allowed = formal_version_allowed(token);
    let expected_allowed = case["expected_formal_allowed"].as_bool().unwrap_or(false);
    if allowed != expected_allowed {
        return verdict(
            false,
            format!("formal_allowed({token}) = {allowed}, expected {expected_allowed}"),
        );
    }
    let result = crate::runtime_version_scope::reject_draft_promotion(token);
    compare_error_code(result, case["expected_code"].as_str().unwrap_or_default())
}

fn run_recovery(case: &serde_json::Value) -> (bool, String) {
    use crate::runtime_version_scope::{ArtifactKind, classify_recovery};
    let kind = match case["artifact"].as_str().unwrap_or_default() {
        "CHECKPOINT" => ArtifactKind::Checkpoint,
        "JOURNAL_EVENT" => ArtifactKind::JournalEvent,
        other => return verdict(false, format!("unknown artifact {other}")),
    };
    let known = case["version_known"].as_bool().unwrap_or(false);
    let actual = classify_recovery(kind, known).as_str();
    let expected = case["expected_verdict"].as_str().unwrap_or_default();
    verdict(
        actual == expected,
        if actual == expected {
            String::new()
        } else {
            format!("Rust {actual} != Python {expected}")
        },
    )
}

fn run_eventkey(case: &serde_json::Value) -> (bool, String) {
    let same_key = case["inputs"]["same_key"].as_bool().unwrap_or(false);
    let material_equal = case["inputs"]["material_equal"].as_bool().unwrap_or(false);
    let actual = crate::runtime_adjudication::dedupe_verdict(same_key, material_equal).as_str();
    let expected = case["expected_verdict"].as_str().unwrap_or_default();
    verdict(
        actual == expected,
        if actual == expected {
            String::new()
        } else {
            format!("Rust {actual} != Python {expected}")
        },
    )
}

fn run_takeover(case: &serde_json::Value) -> (bool, String) {
    let before = case["key_before"].as_str().unwrap_or_default();
    let after = case["key_after_same_fact"].as_str().unwrap_or_default();
    let invariant = event_key_stable_under_takeover(before, after);
    let expected = case["expected_invariant_holds"].as_bool().unwrap_or(false);
    let dependency_blocked = !nd06_formal_completion_allowed()
        && case["nd06_dependency_satisfied"].as_bool() == Some(false);
    let passed = invariant == expected && dependency_blocked;
    verdict(
        passed,
        if passed {
            String::new()
        } else {
            "takeover invariance or ND-06 dependency marker mismatch".to_string()
        },
    )
}
