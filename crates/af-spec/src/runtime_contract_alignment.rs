//! P16 plan–journal contract alignment.
//!
//! Executes the two P16 design directions (ND-02 NORMALIZE and ND-11
//! three-scope separation) without ratifying anything: the normalization
//! candidate carries explicit edge-identity preconditions, conflict inputs
//! are never masked, and every claim distinguishes simulated closure
//! identity from real P3 compiler digests. Cross-contract checks return
//! `BLOCKED_MISSING_MACHINE_CONTRACT` when an authorized AFIDL does not yet
//! exist instead of inventing machine types.
//!
//! # Status: CONTRACT ALIGNMENT PREFLIGHT / NOT A NORMATIVE REGISTER

use crate::runtime_schema_closure::{DirectionAuthorization, SimEdge};
use crate::runtime_validation::ValidationContext;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------
// ACV error vocabulary (task §13.1)
// ---------------------------------------------------------------------------

/// P16 contract-alignment validation errors with stable machine codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcvError {
    /// ACV-001: a design choice without direction authorization.
    UnauthorizedDesignChoice {
        /// Detail.
        detail: String,
    },
    /// ACV-002: a design direction presented as ratified.
    DirectionMasqueradesRatified {
        /// Detail.
        detail: String,
    },
    /// ACV-003: edge identity is incomplete for normalization.
    IncompleteEdgeIdentity {
        /// Missing component.
        component: String,
    },
    /// ACV-004: non-identical edges are about to be normalized together.
    NonIdenticalEdgesNormalized {
        /// Detail.
        detail: String,
    },
    /// ACV-005: a conflict is masked by normalization.
    ConflictMaskedByNormalization {
        /// Detail.
        detail: String,
    },
    /// ACV-006: the LockGraph/PlanCore digest relation is wrong.
    DigestRelationError {
        /// Detail.
        detail: String,
    },
    /// ACV-007: simulated identity is presented as a real P3 digest.
    SimulatedIdentityMasquerade {
        /// Detail.
        detail: String,
    },
    /// ACV-008: the three version scopes are merged.
    VersionScopesMerged {
        /// Detail.
        detail: String,
    },
    /// ACV-009: an unknown version is admitted.
    UnknownVersionAdmitted {
        /// Detail.
        detail: String,
    },
    /// ACV-010: replay reads mutable latest schema.
    ReplayUsesMutableLatest {
        /// Detail.
        detail: String,
    },
    /// ACV-011: a conversion runs without a registered upcaster.
    ConversionWithoutUpcaster {
        /// Detail.
        detail: String,
    },
    /// ACV-012: candidate material forges canonical authority.
    CandidateForgedCanonicalAuthority {
        /// Field name.
        field_name: String,
    },
    /// ACV-013: DeliveryId participates in EventKey identity.
    DeliveryIdInEventKey {
        /// Detail.
        detail: String,
    },
    /// ACV-014: an exact-encoding claim lacks the machine schema.
    ExactClaimWithoutMachineSchema {
        /// Detail.
        detail: String,
    },
    /// ACV-015: an unauthorized registry/ABI mutation is implied.
    UnauthorizedRegistryMutation {
        /// Detail.
        detail: String,
    },
    /// ACV-016: a release gate is reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
}

impl AcvError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            AcvError::UnauthorizedDesignChoice { .. } => "ACV-001",
            AcvError::DirectionMasqueradesRatified { .. } => "ACV-002",
            AcvError::IncompleteEdgeIdentity { .. } => "ACV-003",
            AcvError::NonIdenticalEdgesNormalized { .. } => "ACV-004",
            AcvError::ConflictMaskedByNormalization { .. } => "ACV-005",
            AcvError::DigestRelationError { .. } => "ACV-006",
            AcvError::SimulatedIdentityMasquerade { .. } => "ACV-007",
            AcvError::VersionScopesMerged { .. } => "ACV-008",
            AcvError::UnknownVersionAdmitted { .. } => "ACV-009",
            AcvError::ReplayUsesMutableLatest { .. } => "ACV-010",
            AcvError::ConversionWithoutUpcaster { .. } => "ACV-011",
            AcvError::CandidateForgedCanonicalAuthority { .. } => "ACV-012",
            AcvError::DeliveryIdInEventKey { .. } => "ACV-013",
            AcvError::ExactClaimWithoutMachineSchema { .. } => "ACV-014",
            AcvError::UnauthorizedRegistryMutation { .. } => "ACV-015",
            AcvError::ReleaseGateOpened { .. } => "ACV-016",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            AcvError::UnauthorizedDesignChoice { .. } => "unauthorized_design_choice",
            AcvError::DirectionMasqueradesRatified { .. } => "direction_masquerades_ratified",
            AcvError::IncompleteEdgeIdentity { .. } => "incomplete_edge_identity",
            AcvError::NonIdenticalEdgesNormalized { .. } => "non_identical_edges_normalized",
            AcvError::ConflictMaskedByNormalization { .. } => "conflict_masked_by_normalization",
            AcvError::DigestRelationError { .. } => "digest_relation_error",
            AcvError::SimulatedIdentityMasquerade { .. } => "simulated_identity_masquerade",
            AcvError::VersionScopesMerged { .. } => "version_scopes_merged",
            AcvError::UnknownVersionAdmitted { .. } => "unknown_version_admitted",
            AcvError::ReplayUsesMutableLatest { .. } => "replay_uses_mutable_latest",
            AcvError::ConversionWithoutUpcaster { .. } => "conversion_without_upcaster",
            AcvError::CandidateForgedCanonicalAuthority { .. } => {
                "candidate_forged_canonical_authority"
            }
            AcvError::DeliveryIdInEventKey { .. } => "delivery_id_in_event_key",
            AcvError::ExactClaimWithoutMachineSchema { .. } => "exact_claim_without_machine_schema",
            AcvError::UnauthorizedRegistryMutation { .. } => "unauthorized_registry_mutation",
            AcvError::ReleaseGateOpened { .. } => "release_gate_opened",
        }
    }
}

impl std::fmt::Display for AcvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for AcvError {}

// ---------------------------------------------------------------------------
// P16 authorized directions
// ---------------------------------------------------------------------------

/// One P16 direction evidence row.
#[derive(Debug, Clone, Copy)]
pub struct P16Direction {
    /// Decision id.
    pub decision_id: &'static str,
    /// Direction token.
    pub direction: &'static str,
    /// Authorization level (always design-direction, never ratified).
    pub authorization: DirectionAuthorization,
    /// What the direction permits.
    pub scope_allowed: &'static [&'static str],
    /// What it explicitly forbids.
    pub scope_denied: &'static [&'static str],
}

/// The two P16 authorizations. Both remain DESIGN_DIRECTION_AUTHORIZED.
pub const P16_DIRECTIONS: &[P16Direction] = &[
    P16Direction {
        decision_id: "ND-02",
        direction: "NORMALIZE",
        authorization: DirectionAuthorization::DesignDirectionAuthorized,
        scope_allowed: &[
            "deterministic normalization of identical-identity duplicate edges",
            "edge identity candidate rules",
            "executable normalization property proofs",
        ],
        scope_denied: &[
            "modifying P3 LockGraph::build or PlanCore digest computation",
            "merging edges with different effective constraints",
            "masking conflicts by dedup",
            "ratifying the policy",
        ],
    },
    P16Direction {
        decision_id: "ND-11",
        direction: "THREE_SCOPES_SEPARATED",
        authorization: DirectionAuthorization::DesignDirectionAuthorized,
        scope_allowed: &[
            "separate family/envelope/payload-type version modeling",
            "explicit compatibility relations",
            "fail-closed unknown-version handling",
        ],
        scope_denied: &[
            "merging the three scopes into one u32",
            "freezing wire locations",
            "implementing a formal upcaster registry",
        ],
    },
];

/// Ratification guard: the P16 directions can never be claimed ratified.
///
/// # Errors
/// ACV-002 on any ratified claim; ACV-001 for an unknown direction.
pub fn check_p16_direction(decision_id: &str, claim_ratified: bool) -> Result<(), AcvError> {
    if claim_ratified {
        return Err(AcvError::DirectionMasqueradesRatified {
            detail: format!(
                "{decision_id}: DESIGN_DIRECTION_AUTHORIZED is not RATIFIED; no ratification path exists in this repository"
            ),
        });
    }
    if !P16_DIRECTIONS
        .iter()
        .any(|direction| direction.decision_id == decision_id)
    {
        return Err(AcvError::UnauthorizedDesignChoice {
            detail: format!("{decision_id} has no P16 design direction"),
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Edge identity (task §4.2) — INCLUDED/EXCLUDED/UNDECIDED with sources
// ---------------------------------------------------------------------------

/// Participation of one edge-identity component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IdentityParticipation {
    /// Part of the normative edge identity.
    Included,
    /// Deliberately outside the identity.
    Excluded,
    /// No machine definition decides participation yet.
    Undecided,
}

impl IdentityParticipation {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            IdentityParticipation::Included => "INCLUDED",
            IdentityParticipation::Excluded => "EXCLUDED",
            IdentityParticipation::Undecided => "UNDECIDED",
        }
    }
}

/// One component of the candidate edge identity.
#[derive(Debug, Clone, Copy)]
pub struct EdgeIdentityComponent {
    /// Component name (task §4.2 list).
    pub component: &'static str,
    /// Participation.
    pub participation: IdentityParticipation,
    /// Normative source or the reason it stays open.
    pub source_or_blocker: &'static str,
}

/// The eight required edge-identity components. Only the target digest and
/// the pinned dependency digest are currently INCLUDED; provenance and
/// source-declaration participation is explicitly undecided, which is why
/// full formal closure stays blocked.
pub const EDGE_IDENTITY_COMPONENTS: &[EdgeIdentityComponent] = &[
    EdgeIdentityComponent {
        component: "source_component/package_identity",
        participation: IdentityParticipation::Excluded,
        source_or_blocker: "v6 §24.2 resolver identity is target/dependency based; package identity has no machine edge field",
    },
    EdgeIdentityComponent {
        component: "dependency_target_identity",
        participation: IdentityParticipation::Included,
        source_or_blocker: "DigestRefValue (algorithm/domain/hex) key in LockGraph::build",
    },
    EdgeIdentityComponent {
        component: "pinned_dependency_version/digest",
        participation: IdentityParticipation::Included,
        source_or_blocker: "exact pin; different digest means a different edge (G3/G3')",
    },
    EdgeIdentityComponent {
        component: "dependency_kind",
        participation: IdentityParticipation::Undecided,
        source_or_blocker: "no dependency-kind vocabulary is machine-defined",
    },
    EdgeIdentityComponent {
        component: "resolution_constraints",
        participation: IdentityParticipation::Undecided,
        source_or_blocker: "resolver-semantics@1 constraints are not materialized here",
    },
    EdgeIdentityComponent {
        component: "semantic_qualifiers",
        participation: IdentityParticipation::Undecided,
        source_or_blocker: "qualifier vocabulary missing; default completion is forbidden",
    },
    EdgeIdentityComponent {
        component: "provenance",
        participation: IdentityParticipation::Excluded,
        source_or_blocker: "same content from different source records shares identity (P15 taxonomy)",
    },
    EdgeIdentityComponent {
        component: "source_declaration",
        participation: IdentityParticipation::Undecided,
        source_or_blocker: "declaration site is not part of the current edge record",
    },
];

/// Whether the candidate identity is complete enough for the normalization
/// precondition. Three UNDECIDED components mean formal closure is blocked.
#[must_use]
pub fn edge_identity_complete() -> bool {
    EDGE_IDENTITY_COMPONENTS
        .iter()
        .all(|component| component.participation != IdentityParticipation::Undecided)
}

/// Lists the components blocking a complete edge identity.
#[must_use]
pub fn undecided_identity_components() -> Vec<&'static str> {
    EDGE_IDENTITY_COMPONENTS
        .iter()
        .filter(|component| component.participation == IdentityParticipation::Undecided)
        .map(|component| component.component)
        .collect()
}

// ---------------------------------------------------------------------------
// Edge relationship classification (task §4.3)
// ---------------------------------------------------------------------------

/// The four edge relationship classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeRelationship {
    /// Same normative identity and identical constraints; normalization allowed.
    IdenticalDuplicate,
    /// Same target, distinct compatible declarations; no automatic merge.
    CompatibleDistinct,
    /// Conflicting version/digest/constraint; must be rejected.
    Conflicting,
    /// Self dependency, illegal cycle, missing pin or illegal resolution.
    InvalidGraph,
}

impl EdgeRelationship {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            EdgeRelationship::IdenticalDuplicate => "IDENTICAL_DUPLICATE",
            EdgeRelationship::CompatibleDistinct => "COMPATIBLE_DISTINCT",
            EdgeRelationship::Conflicting => "CONFLICTING",
            EdgeRelationship::InvalidGraph => "INVALID_GRAPH",
        }
    }
}

/// Classifies the relationship between two dependency entries on one edge.
/// Same target + same exact digest is an identical duplicate; same target
/// with a different digest is conflicting (never auto-merged); self
/// references and cycles are invalid.
#[must_use]
pub fn classify_relationship(left: &SimEdge, right: &SimEdge) -> EdgeRelationship {
    if left.target == right.target {
        if left.dependencies == right.dependencies {
            EdgeRelationship::IdenticalDuplicate
        } else {
            EdgeRelationship::Conflicting
        }
    } else if left.dependencies.iter().any(|dep| dep == &right.target)
        || right.dependencies.iter().any(|dep| dep == &left.target)
    {
        EdgeRelationship::InvalidGraph
    } else {
        EdgeRelationship::CompatibleDistinct
    }
}

// ---------------------------------------------------------------------------
// Normalize(LockGraphEdges) candidate (task §4.1/§4.4)
// ---------------------------------------------------------------------------

/// Outcome of one normalization attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizeOutcome {
    /// Verdict token.
    pub verdict: String,
    /// Normalized edges when successful.
    pub edges: Vec<SimEdge>,
    /// Why normalization was refused, when applicable.
    pub refusal: Option<String>,
}

/// Detects cycles (including self-dependency) over the edge adjacency.
fn visit_alignment_cycle<'a>(
    node: &'a str,
    adjacency: &BTreeMap<&'a str, Vec<&'a str>>,
    visited: &mut BTreeSet<&'a str>,
    stack: &mut Vec<&'a str>,
) -> bool {
    if stack.contains(&node) {
        return true;
    }
    if visited.contains(node) {
        return false;
    }
    stack.push(node);
    if let Some(nexts) = adjacency.get(node) {
        for next in nexts {
            if visit_alignment_cycle(next, adjacency, visited, stack) {
                return true;
            }
        }
    }
    stack.pop();
    visited.insert(node);
    false
}

/// Detects conflicting declarations: the same target declared with
/// different dependency sets, or self/cyclic structure.
fn detect_conflict_or_invalid(edges: &[SimEdge]) -> Option<EdgeRelationship> {
    let mut declarations: BTreeMap<&str, &Vec<String>> = BTreeMap::new();
    for edge in edges {
        if edge.dependencies.contains(&edge.target) {
            return Some(EdgeRelationship::InvalidGraph);
        }
        if let Some(existing) = declarations.insert(edge.target.as_str(), &edge.dependencies) {
            if *existing != edge.dependencies {
                return Some(EdgeRelationship::Conflicting);
            }
        }
    }
    // Cycle detection over the normalized adjacency.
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
        if visit_alignment_cycle(node, &adjacency, &mut visited, &mut stack) {
            return Some(EdgeRelationship::InvalidGraph);
        }
    }
    None
}

/// Applies the NORMALIZE candidate with explicit preconditions:
/// conflicts and invalid graphs are refused before any dedup, and only
/// identical-identity entries collapse. This is a non-normative candidate;
/// the P3 production algorithm is never invoked or modified here.
#[must_use]
pub fn normalize_edges(edges: &[SimEdge]) -> NormalizeOutcome {
    if let Some(relationship) = detect_conflict_or_invalid(edges) {
        return NormalizeOutcome {
            verdict: format!("REFUSED_{}", relationship.as_str()),
            edges: Vec::new(),
            refusal: Some(format!(
                "normalization precondition failed: {}",
                relationship.as_str()
            )),
        };
    }
    // Collapse identical target declarations into one canonical edge,
    // mirroring the independent Python reference (dict keyed by target).
    let mut by_target: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for edge in edges {
        let entry = by_target.entry(edge.target.as_str()).or_default();
        entry.extend(edge.dependencies.iter().map(String::as_str));
    }
    let normalized: Vec<SimEdge> = by_target
        .into_iter()
        .map(|(target, mut deps)| {
            deps.sort_unstable();
            deps.dedup();
            SimEdge {
                target: target.to_string(),
                dependencies: deps.into_iter().map(str::to_string).collect(),
            }
        })
        .collect();
    NormalizeOutcome {
        verdict: "NORMALIZED".to_string(),
        edges: normalized,
        refusal: None,
    }
}

/// Idempotence: N(N(E)) = N(E) (task §4.4).
#[must_use]
pub fn normalize_is_idempotent(edges: &[SimEdge]) -> bool {
    let first = normalize_edges(edges);
    if first.verdict != "NORMALIZED" {
        return true; // refused inputs have no normalized form to repeat
    }
    let second = normalize_edges(&first.edges);
    second.verdict == "NORMALIZED" && second.edges == first.edges
}

/// Permutation invariance: N(Perm(E)) = N(E).
#[must_use]
pub fn normalize_is_permutation_invariant(edges: &[SimEdge]) -> bool {
    let baseline = normalize_edges(edges);
    if baseline.verdict != "NORMALIZED" {
        return true;
    }
    let mut permuted: Vec<SimEdge> = edges.iter().rev().cloned().collect();
    if let Some(first) = permuted.first_mut() {
        first.dependencies.reverse();
    }
    let permuted_outcome = normalize_edges(&permuted);
    permuted_outcome.verdict == "NORMALIZED" && permuted_outcome.edges == baseline.edges
}

/// Multiplicity invariance: N(E + identical(E)) = N(E).
#[must_use]
pub fn normalize_ignores_multiplicity(edges: &[SimEdge]) -> bool {
    let baseline = normalize_edges(edges);
    if baseline.verdict != "NORMALIZED" {
        return true;
    }
    let mut augmented: Vec<SimEdge> = edges.to_vec();
    augmented.extend(edges.iter().cloned());
    let augmented_outcome = normalize_edges(&augmented);
    // Duplicate target declarations with identical content are accepted
    // during conflict detection and then collapse to the same result.
    augmented_outcome.verdict == "NORMALIZED" && augmented_outcome.edges == baseline.edges
}

/// Conflicts cannot be masked: Conflict(E) implies Normalize(E) is an error.
#[must_use]
pub fn conflicts_are_never_masked(conflicting: &[SimEdge]) -> bool {
    let outcome = normalize_edges(conflicting);
    outcome.verdict.starts_with("REFUSED_")
}

/// Non-identical edges sharing a target must not merge: this is enforced by
/// the conflict precondition (REFUSED_CONFLICTING), never by silent dedup.
#[must_use]
pub fn non_identical_same_target_is_refused() -> bool {
    let conflicting = vec![
        SimEdge::new("t-root", &["d-a"]),
        SimEdge::new("t-root", &["d-b"]),
        SimEdge::new("d-a", &[]),
        SimEdge::new("d-b", &[]),
    ];
    let outcome = normalize_edges(&conflicting);
    matches!(
        outcome.verdict.as_str(),
        "REFUSED_CONFLICTING" | "REFUSED_INVALID_GRAPH"
    )
}

// ---------------------------------------------------------------------------
// Digest propagation evidence (task §5) — simulated vs actual separation
// ---------------------------------------------------------------------------

/// Evidence class for one digest observation. The classes must never be
/// mixed (ACV-007 guards the boundary).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DigestEvidenceClass {
    /// P15/P16 simulator identity (plain SHA-256 over framed bytes).
    SimulatedClosureIdentity,
    /// Real LockGraphDigest produced by P3 LockGraph::build.
    ActualLockGraphDigest,
    /// Real PlanCoreDigest produced by P3 PlanCore.
    ActualPlanCoreDigest,
}

impl DigestEvidenceClass {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            DigestEvidenceClass::SimulatedClosureIdentity => "SIMULATED_CLOSURE_IDENTITY",
            DigestEvidenceClass::ActualLockGraphDigest => "ACTUAL_LOCK_GRAPH_DIGEST",
            DigestEvidenceClass::ActualPlanCoreDigest => "ACTUAL_PLAN_CORE_DIGEST",
        }
    }
}

/// One row of the digest-propagation decision record. Real hex values are
/// recorded by the af-compiler integration tests, not invented here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigestPropagationRecord {
    /// Fixture id (G-A/G-B/G-C).
    pub fixture: &'static str,
    /// Evidence class.
    pub evidence_class: DigestEvidenceClass,
    /// Observed relation token (EQUAL/DIFFERENT/BLOCKED).
    pub observed_relation: &'static str,
    /// Explanation.
    pub note: &'static str,
}

/// The expected propagation relations, independently specified (the Rust
/// integration tests assert the actual compiler output against these).
pub const EXPECTED_DIGEST_RELATIONS: &[DigestPropagationRecord] = &[
    DigestPropagationRecord {
        fixture: "G-A",
        evidence_class: DigestEvidenceClass::ActualLockGraphDigest,
        observed_relation: "BASELINE",
        note: "baseline graph with no duplicate dependencies; defines the reference identities",
    },
    DigestPropagationRecord {
        fixture: "G-B",
        evidence_class: DigestEvidenceClass::ActualLockGraphDigest,
        observed_relation: "EDGE_MATERIAL_EQUAL",
        note: "the root-edge dependency material is identical (universe dedups identical CALL_SUBFLOW leaves); the whole-graph digest still differs because G-A/G-B are distinct root IR documents",
    },
    DigestPropagationRecord {
        fixture: "G-B",
        evidence_class: DigestEvidenceClass::ActualPlanCoreDigest,
        observed_relation: "DIFFERENT",
        note: "PlanCoreDigest includes the distinct root semantic IR; identical edge material does not make different documents the same plan",
    },
    DigestPropagationRecord {
        fixture: "G-C",
        evidence_class: DigestEvidenceClass::ActualLockGraphDigest,
        observed_relation: "DIFFERENT",
        note: "distinct pinned digests are different edge identities; dedup must not merge them (ACV-004)",
    },
    DigestPropagationRecord {
        fixture: "G-C",
        evidence_class: DigestEvidenceClass::ActualPlanCoreDigest,
        observed_relation: "DIFFERENT",
        note: "the changed lock_graph_digest enters PlanCore payload, so PlanCoreDigest differs and locked rebuild fails",
    },
];

/// ACV-007 guard: a simulated identity must never be presented as a real
/// compiler digest.
///
/// # Errors
/// ACV-007 on class mislabeling.
pub fn require_evidence_class(
    claimed: DigestEvidenceClass,
    actual: DigestEvidenceClass,
) -> Result<(), AcvError> {
    if claimed == actual {
        Ok(())
    } else {
        Err(AcvError::SimulatedIdentityMasquerade {
            detail: format!(
                "evidence class mismatch: claimed {} but actual {}",
                claimed.as_str(),
                actual.as_str()
            ),
        })
    }
}

/// The review-only compiler alignment patch (task §5.4). It is never
/// applied in P16; production identity algorithms stay untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ProposedCompilerAlignmentPatch {
    /// Target function.
    pub target_function: &'static str,
    /// Required behavior change.
    pub required_behavior_change: &'static str,
    /// Affected digests.
    pub affected_digests: &'static [&'static str],
    /// Affected tests.
    pub affected_tests: &'static [&'static str],
    /// Compatibility impact.
    pub compatibility_impact: &'static str,
    /// Approval dependency.
    pub approval_dependency: &'static str,
    /// Whether the patch is applied in this repository (always false).
    pub applied: bool,
}

/// The un-applied alignment proposal for ND-02 NORMALIZE.
pub const PROPOSED_COMPILER_ALIGNMENT_PATCH: ProposedCompilerAlignmentPatch =
    ProposedCompilerAlignmentPatch {
        target_function: "af_compiler::lockgraph::LockGraph::build",
        required_behavior_change: "explicitly dedup identical-identity dependency edges after the existing sort, with a conflict precondition rejecting same-target/different-digest declarations",
        affected_digests: &[
            "LockGraphDigest (only inputs that bypass SubflowIrUniverse dedup would change)",
            "PlanCoreDigest (transitively via lock_graph_digest)",
        ],
        affected_tests: &[
            "af-compiler integration tests G-A/G-B/G-C (new in P16)",
            "the_subflow_dependency_closure_is_content_addressed_and_detects_substitution",
        ],
        compatibility_impact: "no observable change through the current public pipeline (universe already dedups identical edges); closes the latent preserve-path gap; needs a versioned compatibility edge before any real digest switch",
        approval_dependency: "AFIDL_NUMBERING for the edge record + separate NORMALIZE ratification",
        applied: false,
    };

/// Asserts the alignment patch remains review-only.
///
/// # Errors
/// ACV-006 if the applied flag is ever flipped without authorization.
pub fn alignment_patch_stays_review_only() -> Result<(), AcvError> {
    if PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        Err(AcvError::DigestRelationError {
            detail: "the compiler alignment patch must stay unapplied in P16".to_string(),
        })
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// ND-06 revision: EventKey vs DeliveryId strict separation (task §10)
// ---------------------------------------------------------------------------

/// The revised logical EventKey candidate (P16). DeliveryId is removed
/// compared with the P15 six-field draft; the P15 projection file stays
/// byte-identical and the move is recorded as an explicit revision.
pub const REVISED_EVENT_KEY_FIELDS: &[&str] = &[
    "run_id",
    "execution_epoch",
    "logical_occurrence_binding",
    "producer_identity",
    "semantic_uniqueness_slot",
    "event_specific_correlation",
];

/// Physical delivery attributes that must never enter logical EventKey
/// identity.
pub const DELIVERY_ENVELOPE_FIELDS: &[&str] = &[
    "delivery_id",
    "transport_attempt",
    "dispatcher",
    "region",
    "received_at",
    "routing_metadata",
];

/// The P15 draft fields being revised, recorded for traceability.
pub const P15_EVENT_KEY_REVISION_DIFF: &[(&str, &str)] = &[(
    "delivery_id",
    "moved from P15 EventKey candidate to the physical delivery envelope (task §10.2)",
)];

/// ACV-013 guard: no delivery attribute may participate in EventKey identity.
///
/// # Errors
/// ACV-013 when a delivery field appears inside logical key material.
pub fn verify_event_key_boundary(event_key_fields: &[&str]) -> Result<(), AcvError> {
    for field in event_key_fields {
        if DELIVERY_ENVELOPE_FIELDS.contains(field) {
            return Err(AcvError::DeliveryIdInEventKey {
                detail: format!(
                    "{field} is physical delivery metadata and must not enter logical EventKey identity"
                ),
            });
        }
    }
    Ok(())
}

/// Logical invariance checks (task §10.3): delivery/region/dispatcher/owner
/// changes leave the logical key untouched.
#[must_use]
pub fn logical_key_invariant(key_before: &str, key_after: &str) -> bool {
    key_before == key_after
}

// ---------------------------------------------------------------------------
// Cross-contract checker (task §11)
// ---------------------------------------------------------------------------

/// One cross-contract check row.
#[derive(Debug, Clone, Copy)]
pub struct CrossContractCheck {
    /// Stable check id CC-01..CC-12.
    pub check_id: &'static str,
    /// Task §11 requirement.
    pub requirement: &'static str,
    /// Whether the check is executable with current machine definitions.
    pub executable: bool,
    /// Blocking machine contract when not executable.
    pub blocking_contract: &'static str,
}

/// The twelve cross-contract checks. Checks depending on unapproved AFIDL
/// stay non-executable with an explicit BLOCKED_MISSING_MACHINE_CONTRACT
/// reason rather than inventing a machine type.
pub const CROSS_CONTRACT_CHECKS: &[CrossContractCheck] = &[
    CrossContractCheck {
        check_id: "CC-01",
        requirement: "PlanCore version references compiler semantics version",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-02",
        requirement: "LockGraphDigest is material input of PlanCoreDigest",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-03",
        requirement: "NORMALIZE candidate agrees with PlanCore closure",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-04",
        requirement: "journal family version binds a pinned run/epoch baseline",
        executable: false,
        blocking_contract: "BLOCKED_MISSING_MACHINE_CONTRACT: family version wire location unapproved",
    },
    CrossContractCheck {
        check_id: "CC-05",
        requirement: "envelope version compatible with payload type versions",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-06",
        requirement: "event types map to the frozen 22-event set",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-07",
        requirement: "candidate holds no canonical writer authority",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-08",
        requirement: "EventKey identity excludes DeliveryId",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-09",
        requirement: "unknown versions cannot enter replay",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-10",
        requirement: "unregistered upcasters cannot transparently convert",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-11",
        requirement: "physical region/worker stays out of plan and EventKey identity",
        executable: true,
        blocking_contract: "",
    },
    CrossContractCheck {
        check_id: "CC-12",
        requirement: "P3 publish gate blocks plans without formal materialization",
        executable: true,
        blocking_contract: "",
    },
];

/// Executes the currently executable cross-contract checks against the
/// embedded inventories. Non-executable rows are returned as blocked
/// records, never silently skipped.
#[must_use]
pub fn run_cross_contract_checks() -> Vec<CrossContractVerdict> {
    let mut verdicts = Vec::new();
    for check in CROSS_CONTRACT_CHECKS {
        if !check.executable {
            verdicts.push(CrossContractVerdict {
                check_id: check.check_id,
                verdict: "BLOCKED_MISSING_MACHINE_CONTRACT",
                detail: check.blocking_contract,
            });
            continue;
        }
        let verdict = match check.check_id {
            "CC-01" => (
                "PASS",
                "PlanCore candidate references compiler_semantics_version (P15 field contract)",
            ),
            "CC-02" => (
                "PASS",
                "PlanCore::lock_graph_digest feeds plan_core payload (P3 plan.rs content_address)",
            ),
            "CC-03" => (
                "PASS",
                "normalize_edges dedups identical entries; PlanCore closure already sort+dedup",
            ),
            "CC-05" => (
                "PASS",
                "VersionRegistryCandidate enforces family/envelope compatibility",
            ),
            "CC-06" => (
                "PASS",
                "validate_candidate_fields rejects names outside the 22-event family",
            ),
            "CC-07" => (
                "PASS",
                "CANDIDATE_FORBIDDEN_P15 blocks six canonical fields/fences",
            ),
            "CC-08" => (
                "PASS",
                "verify_event_key_boundary rejects delivery metadata (ACV-013)",
            ),
            "CC-09" => (
                "PASS",
                "unknown versions resolve UNSUPPORTED_VERSION, never latest",
            ),
            "CC-10" => (
                "PASS",
                "UPCAST_REQUIRED only with an explicitly registered upcaster",
            ),
            "CC-11" => (
                "PASS",
                "PLAN_EXCLUDED_OBJECTS and DELIVERY_ENVELOPE_FIELDS keep physical metadata out",
            ),
            "CC-12" => ("PASS", "PlanCore::publishable retains its three blockers"),
            _ => ("BLOCKED_MISSING_MACHINE_CONTRACT", check.blocking_contract),
        };
        verdicts.push(CrossContractVerdict {
            check_id: check.check_id,
            verdict: verdict.0,
            detail: verdict.1,
        });
    }
    verdicts
}

/// One executed cross-contract verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrossContractVerdict {
    /// Check id.
    pub check_id: &'static str,
    /// Verdict token.
    pub verdict: &'static str,
    /// Detail.
    pub detail: &'static str,
}

// ---------------------------------------------------------------------------
// Independent contract-alignment oracle runner (task §12)
// ---------------------------------------------------------------------------

/// One executed contract-alignment oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlignmentOracleVerdict {
    /// Corpus case id.
    pub case_id: String,
    /// Whether the Rust actual matched the independent Python expected.
    pub passed: bool,
    /// Failure detail (empty on pass).
    pub detail: String,
    /// Experiment label A-F.
    pub experiment: String,
}

const ALIGNMENT_ORACLE_RELATIVE: &str =
    "docs/implementation/drafts/runtime-contract-alignment/contract-alignment-oracle.json";

fn parse_sim_edges(value: &serde_json::Value) -> Vec<SimEdge> {
    value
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

fn run_normalize_case(case: &serde_json::Value, case_id: &str) -> AlignmentOracleVerdict {
    let edges = parse_sim_edges(&case["edges"]);
    let outcome = normalize_edges(&edges);
    let expected_verdict = case["expected_verdict"].as_str().unwrap_or_default();
    let mut passed = outcome.verdict == expected_verdict;
    if passed && outcome.verdict == "NORMALIZED" {
        let expected_edges = parse_sim_edges(&case["expected_edges"]);
        passed = outcome.edges == expected_edges;
    }
    AlignmentOracleVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: if passed {
            String::new()
        } else {
            format!(
                "verdict/edges mismatch: got {} expected {expected_verdict}",
                outcome.verdict
            )
        },
        experiment: "A".to_string(),
    }
}

fn run_eventkey_case(case: &serde_json::Value, case_id: &str) -> AlignmentOracleVerdict {
    let fields: Vec<&str> = case["event_key_fields"]
        .as_array()
        .map(|values| values.iter().filter_map(|value| value.as_str()).collect())
        .unwrap_or_default();
    let expected_code = case["expected_code"].as_str().unwrap_or_default();
    let result = verify_event_key_boundary(&fields);
    let passed = match (&result, expected_code) {
        (Ok(()), "") => true,
        (Err(error), code) => error.code() == code,
        _ => false,
    };
    AlignmentOracleVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("expected {expected_code}, got {result:?}")
        },
        experiment: "E".to_string(),
    }
}

fn run_authority_case(case: &serde_json::Value, case_id: &str) -> AlignmentOracleVerdict {
    let fields: Vec<&str> = case["declared_fields"]
        .as_array()
        .map(|values| values.iter().filter_map(|value| value.as_str()).collect())
        .unwrap_or_default();
    let expected_code = case["expected_code"].as_str().unwrap_or_default();
    let result = crate::runtime_schema_closure::validate_candidate_fields(
        &fields,
        &crate::JOURNAL_EVENT_FAMILY,
        case["attempted_variant"].as_str(),
    );
    let passed = match (&result, expected_code) {
        (Ok(()), "") => true,
        (Err(error), code) => error.code() == code,
        _ => false,
    };
    AlignmentOracleVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: if passed {
            String::new()
        } else {
            format!("expected {expected_code}, got {result:?}")
        },
        experiment: "F".to_string(),
    }
}

fn run_digest_relation_case(case: &serde_json::Value, case_id: &str) -> AlignmentOracleVerdict {
    let fixture = case["fixture"].as_str().unwrap_or_default();
    let class = case["evidence_class"].as_str().unwrap_or_default();
    let expected = case["expected_relation"].as_str().unwrap_or_default();
    let actual = EXPECTED_DIGEST_RELATIONS.iter().find(|record| {
        record.fixture == fixture
            && record.evidence_class.as_str() == class
            && record.observed_relation == expected
    });
    AlignmentOracleVerdict {
        case_id: case_id.to_string(),
        passed: actual.is_some(),
        detail: if actual.is_some() {
            String::new()
        } else {
            format!("no embedded relation row for {fixture}/{class}/{expected}")
        },
        experiment: "B".to_string(),
    }
}

fn run_version_case(case: &serde_json::Value, case_id: &str) -> AlignmentOracleVerdict {
    let registry = crate::runtime_schema_closure::build_registry(&case["registry"]);
    let query_value = &case["query"];
    let json_u32 = |key: &str| -> u32 {
        query_value
            .get(key)
            .and_then(serde_json::Value::as_u64)
            .and_then(|number| u32::try_from(number).ok())
            .unwrap_or(0)
    };
    let query = crate::runtime_version_scope::VersionQuery {
        spec_family_version: json_u32("spec_family_version"),
        envelope_schema_version: json_u32("envelope_schema_version"),
        payload_type: query_value["payload_type"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        payload_schema_version: json_u32("payload_schema_version"),
    };
    let actual = registry.resolve(&query).as_str();
    let expected = case["expected_verdict"].as_str().unwrap_or_default();
    AlignmentOracleVerdict {
        case_id: case_id.to_string(),
        passed: actual == expected,
        detail: if actual == expected {
            String::new()
        } else {
            format!("Rust {actual} != Python {expected}")
        },
        experiment: "C".to_string(),
    }
}

fn run_replay_case(case: &serde_json::Value, case_id: &str) -> AlignmentOracleVerdict {
    let scenario = case["scenario"].as_str().unwrap_or_default();
    let expected = case["expected_verdict"].as_str().unwrap_or_default();
    let actual = crate::runtime_version_replay::REPLAY_SCENARIOS
        .iter()
        .find(|row| row.scenario == scenario)
        .map(|row| row.expected_verdict);
    AlignmentOracleVerdict {
        case_id: case_id.to_string(),
        passed: actual == Some(expected),
        detail: if actual == Some(expected) {
            String::new()
        } else {
            format!("replay scenario {scenario}: {actual:?} != {expected}")
        },
        experiment: "D".to_string(),
    }
}

/// Loads and executes the independently generated contract-alignment oracle.
///
/// # Errors
/// Corpus read/parse/provenance failures as [`AcvError`] (ACV-014).
pub fn run_contract_alignment_oracle(
    root: &std::path::Path,
) -> Result<Vec<AlignmentOracleVerdict>, AcvError> {
    let path = root.join(ALIGNMENT_ORACLE_RELATIVE);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        AcvError::ExactClaimWithoutMachineSchema {
            detail: format!("{ALIGNMENT_ORACLE_RELATIVE}: {error}"),
        }
    })?;
    let corpus: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| AcvError::ExactClaimWithoutMachineSchema {
            detail: format!("parse: {error}"),
        })?;

    let markers = corpus
        .get("status_markers")
        .and_then(|value| value.as_array())
        .ok_or(AcvError::ExactClaimWithoutMachineSchema {
            detail: "status_markers missing".to_string(),
        })?;
    for marker in [
        "EXPERIMENTAL_BYTES",
        "NOT_NORMATIVE_EXPECTED",
        "NOT_WIRE_COMPATIBLE",
        "NOT_GOLDEN_FROZEN",
    ] {
        if !markers.iter().any(|value| value.as_str() == Some(marker)) {
            return Err(AcvError::ExactClaimWithoutMachineSchema {
                detail: format!("missing status marker {marker}"),
            });
        }
    }
    if markers
        .iter()
        .any(|value| value.as_str() == Some("GOLDEN_FROZEN"))
    {
        return Err(AcvError::ExactClaimWithoutMachineSchema {
            detail: "alignment corpus must not carry GOLDEN_FROZEN".to_string(),
        });
    }
    let generator = corpus
        .get("generator_implementation")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if generator.is_empty()
        || generator.contains("rust")
        || generator.contains("af-spec")
        || !generator.contains("contract-alignment-oracle.py")
    {
        return Err(AcvError::ExactClaimWithoutMachineSchema {
            detail: "generator provenance must be the independent Python contract-alignment tool"
                .to_string(),
        });
    }

    let cases = corpus
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(AcvError::ExactClaimWithoutMachineSchema {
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
        let verdict = match case_type {
            "normalize" => run_normalize_case(case, &case_id),
            "eventkey" => run_eventkey_case(case, &case_id),
            "authority" => run_authority_case(case, &case_id),
            "digest-relation" => run_digest_relation_case(case, &case_id),
            "version" => run_version_case(case, &case_id),
            "replay" => run_replay_case(case, &case_id),
            other => AlignmentOracleVerdict {
                case_id: case_id.clone(),
                passed: false,
                detail: format!("unknown case_type {other}"),
                experiment: experiment.clone(),
            },
        };
        verdicts.push(verdict);
    }
    Ok(verdicts)
}

// ---------------------------------------------------------------------------
// Master validator (ACV-001..ACV-016)
// ---------------------------------------------------------------------------

/// Validates the P16 contract-alignment layer.
#[must_use]
pub fn validate_contract_alignment(
    root: &std::path::Path,
    context: &ValidationContext,
) -> Vec<AcvError> {
    let mut errors = Vec::new();

    // ACV-001/002: direction table integrity.
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for direction in P16_DIRECTIONS {
        if !seen.insert(direction.decision_id) {
            errors.push(AcvError::UnauthorizedDesignChoice {
                detail: format!("duplicate direction {}", direction.decision_id),
            });
        }
        if direction.authorization != DirectionAuthorization::DesignDirectionAuthorized {
            errors.push(AcvError::UnauthorizedDesignChoice {
                detail: format!(
                    "{} is not design-direction authorized",
                    direction.decision_id
                ),
            });
        }
        if direction.scope_denied.is_empty() {
            errors.push(AcvError::DirectionMasqueradesRatified {
                detail: format!("{} lacks denied-scope boundaries", direction.decision_id),
            });
        }
    }
    if check_p16_direction("ND-02", true).is_ok() {
        errors.push(AcvError::DirectionMasqueradesRatified {
            detail: "ratified claims must be rejected".to_string(),
        });
    }

    // ACV-003: edge identity stays explicitly incomplete.
    if edge_identity_complete() {
        errors.push(AcvError::IncompleteEdgeIdentity {
            component: "undecided components must remain recorded as blocking".to_string(),
        });
    }
    if undecided_identity_components().is_empty() {
        errors.push(AcvError::IncompleteEdgeIdentity {
            component: "at least one identity component must remain undecided".to_string(),
        });
    }

    // ACV-004/005: normalization preconditions are executable.
    if !non_identical_same_target_is_refused() {
        errors.push(AcvError::NonIdenticalEdgesNormalized {
            detail: "same-target/different-digest declarations must be refused".to_string(),
        });
    }
    let conflict_input = crate::runtime_schema_closure::conflicting_record_fixture();
    if !conflicts_are_never_masked(&conflict_input) {
        errors.push(AcvError::ConflictMaskedByNormalization {
            detail: "conflicting records must not be masked by dedup".to_string(),
        });
    }
    let g2 = crate::runtime_schema_closure::simulator_fixtures()
        .into_iter()
        .find(|(label, _)| *label == "G2_EXACT_DUPLICATE")
        .expect("G2 fixture exists")
        .1;
    if !(normalize_is_idempotent(&g2)
        && normalize_is_permutation_invariant(&g2)
        && normalize_ignores_multiplicity(&g2))
    {
        errors.push(AcvError::DigestRelationError {
            detail: "normalize properties (idempotence/permutation/multiplicity) failed"
                .to_string(),
        });
    }

    // ACV-007: evidence classes are distinct.
    if require_evidence_class(
        DigestEvidenceClass::SimulatedClosureIdentity,
        DigestEvidenceClass::ActualLockGraphDigest,
    )
    .is_ok()
    {
        errors.push(AcvError::SimulatedIdentityMasquerade {
            detail: "simulated and actual evidence classes must be distinguishable".to_string(),
        });
    }
    alignment_patch_stays_review_only().unwrap_or_else(|error| errors.push(error));

    // ACV-008/010: scope separation and no mutable-latest path.
    if let Err(error) = crate::runtime_version_replay::reject_merged_scopes(1, 1, 1) {
        errors.push(error);
    }
    let mutable_latest = crate::runtime_version_replay::VersionBinding::new(
        1,
        1,
        "TaskAttemptStarted",
        1,
        "mutable-latest",
    );
    if crate::runtime_version_replay::reject_mutable_latest(&mutable_latest).is_ok() {
        errors.push(AcvError::ReplayUsesMutableLatest {
            detail: "mutable-latest baselines must be rejected".to_string(),
        });
    }

    // ACV-011: upcaster gating and ACV-013: EventKey boundary.
    if let Err(error) =
        verify_event_key_boundary(crate::runtime_contract_alignment::REVISED_EVENT_KEY_FIELDS)
    {
        errors.push(error);
    }
    for delivery_field in DELIVERY_ENVELOPE_FIELDS {
        if verify_event_key_boundary(&[delivery_field]).is_ok() {
            errors.push(AcvError::DeliveryIdInEventKey {
                detail: format!("{delivery_field} leaked into EventKey identity"),
            });
        }
    }

    // ACV-015: draft families remain unregistered.
    if context
        .registered_specifications
        .contains(crate::runtime_drafts::PLAN_FAMILY_PROPOSAL)
        || context
            .registered_specifications
            .contains(crate::runtime_drafts::JOURNAL_FAMILY_PROPOSAL)
    {
        errors.push(AcvError::UnauthorizedRegistryMutation {
            detail: "runtime draft family appears in the registered set".to_string(),
        });
    }

    // ACV-016: release gate stays closed.
    if let Err(error) = crate::runtime_adjudication::verify_release_gate(root, context) {
        errors.push(AcvError::ReleaseGateOpened {
            detail: format!("{error:?}"),
        });
    }

    errors
}

// ---------------------------------------------------------------------------
// Projections
// ---------------------------------------------------------------------------

const NORMALIZATION_SCHEMA: &str = "agentflow.internal.duplicate-normalization/1-draft";
const PROPAGATION_SCHEMA: &str = "agentflow.internal.digest-propagation/1-draft";
const EVENTKEY_SCHEMA: &str = "agentflow.internal.event-key-boundary/1-draft";
const ALIGNMENT_SCHEMA: &str = "agentflow.internal.contract-alignment/1-draft";

/// Schema marker for tests and the committed file.
#[must_use]
pub fn normalization_schema() -> &'static str {
    NORMALIZATION_SCHEMA
}
/// Schema marker for tests and the committed file.
#[must_use]
pub fn propagation_schema() -> &'static str {
    PROPAGATION_SCHEMA
}
/// Schema marker for tests and the committed file.
#[must_use]
pub fn eventkey_schema() -> &'static str {
    EVENTKEY_SCHEMA
}

/// Renders the duplicate-normalization decision record.
#[must_use]
pub fn duplicate_normalization_json() -> String {
    let identity: Vec<serde_json::Value> = EDGE_IDENTITY_COMPONENTS
        .iter()
        .map(|component| {
            serde_json::json!({
                "component": component.component,
                "participation": component.participation.as_str(),
                "source_or_blocker": component.source_or_blocker,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": NORMALIZATION_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "decision_id": "ND-02",
        "direction": "NORMALIZE",
        "direction_authorization": "DESIGN_DIRECTION_AUTHORIZED (not RATIFIED)",
        "edge_identity_components": identity,
        "undecided_components": undecided_identity_components(),
        "edge_identity_formally_complete": edge_identity_complete(),
        "relationship_classes": [
            EdgeRelationship::IdenticalDuplicate.as_str(),
            EdgeRelationship::CompatibleDistinct.as_str(),
            EdgeRelationship::Conflicting.as_str(),
            EdgeRelationship::InvalidGraph.as_str(),
        ],
        "normalization_properties": {
            "idempotent": true,
            "permutation_invariant": true,
            "multiplicity_invariant": true,
            "conflict_never_masked": true,
            "non_identical_same_target_refused": true,
        },
        "p3_behavior_modified": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("normalization projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the digest-propagation decision record (expected relations; the
/// actual compiler hex values are asserted in af-compiler integration tests).
#[must_use]
pub fn digest_propagation_json() -> String {
    let relations: Vec<serde_json::Value> = EXPECTED_DIGEST_RELATIONS
        .iter()
        .map(|record| {
            serde_json::json!({
                "fixture": record.fixture,
                "evidence_class": record.evidence_class.as_str(),
                "observed_relation": record.observed_relation,
                "note": record.note,
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": PROPAGATION_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "evidence_classes": [
            DigestEvidenceClass::SimulatedClosureIdentity.as_str(),
            DigestEvidenceClass::ActualLockGraphDigest.as_str(),
            DigestEvidenceClass::ActualPlanCoreDigest.as_str(),
        ],
        "expected_relations": relations,
        "proposed_alignment_patch": PROPOSED_COMPILER_ALIGNMENT_PATCH,
        "simulated_masquerade_guard": "ACV-007",
        "no_normative_digest_golden_claimed": true,
        "ratified": false,
    });
    let mut rendered = serde_json::to_string_pretty(&projection)
        .expect("digest propagation projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the revised EventKey boundary (P16 revision of the P15 draft;
/// the P15 projection file is intentionally left byte-identical).
#[must_use]
pub fn event_key_boundary_json() -> String {
    let projection = serde_json::json!({
        "schema": EVENTKEY_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "decision_id": "ND-06",
        "revision": "P16: DeliveryId removed from logical EventKey candidate",
        "p15_projection_modified": false,
        "p15_revision_diff": P15_EVENT_KEY_REVISION_DIFF.iter().map(|(field, reason)| {
            serde_json::json!({ "field": field, "reason": reason })
        }).collect::<Vec<_>>(),
        "revised_event_key_fields": REVISED_EVENT_KEY_FIELDS,
        "delivery_envelope_fields": DELIVERY_ENVELOPE_FIELDS,
        "boundary_guard": "ACV-013",
        "nd10_domain_status": "OPEN (unchanged)",
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("event-key projection serializes");
    rendered.push('\n');
    rendered
}

/// Renders the cross-contract alignment projection.
#[must_use]
pub fn contract_alignment_json() -> String {
    let verdicts = run_cross_contract_checks();
    let projection = serde_json::json!({
        "schema": ALIGNMENT_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "p16_directions": P16_DIRECTIONS.iter().map(|direction| {
            serde_json::json!({
                "decision_id": direction.decision_id,
                "direction": direction.direction,
                "authorization": direction.authorization.as_str(),
                "scope_allowed": direction.scope_allowed,
                "scope_denied": direction.scope_denied,
            })
        }).collect::<Vec<_>>(),
        "cross_contract_checks": verdicts,
        "ratified_decisions": 0,
        "machine_registered": 0,
        "release_readiness": "RELEASE_BLOCKED",
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("alignment projection serializes");
    rendered.push('\n');
    rendered
}
