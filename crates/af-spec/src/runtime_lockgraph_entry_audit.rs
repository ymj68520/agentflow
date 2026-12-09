//! P17 LockGraph direct-input safety: entry-surface audit, reachability
//! classification and the deep Edge Identity source review.
//!
//! Every row below is grounded in the real P3 source: the only production
//! caller of `LockGraph::build` is `af_compiler::plan::compile_static`,
//! `SubflowTarget` has a single private constructor inside
//! `SubflowIrUniverse::insert` (the sort+dedup chokepoint), and
//! `LockGraphFailure` exists only inside `af-compiler/src/lockgraph.rs`.
//! Nothing here invents a production failure: inputs that the current type
//! system cannot construct are recorded as `STRUCTURALLY_UNREACHABLE` with
//! their exact blocking point, per P17 task §4.2/§23.
//!
//! # Status: LOCKGRAPH ENTRY AUDIT / NOT A NORMATIVE REGISTER

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// LEV error vocabulary (P17 task §14.2)
// ---------------------------------------------------------------------------

/// P17 LockGraph/version-preflight validation errors with stable codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LevError {
    /// LEV-001: an entry surface whose source cannot be classified.
    EntrySourceUnknown {
        /// Detail.
        detail: String,
    },
    /// LEV-002: an illegal direct-input construction was accepted.
    IllegalDirectInput {
        /// Detail.
        detail: String,
    },
    /// LEV-003: edge identity is incomplete while a formal dedup ABI is claimed.
    IncompleteEdgeIdentity {
        /// Detail.
        detail: String,
    },
    /// LEV-004: a conflict would be masked by normalization.
    ConflictMaskedByNormalization {
        /// Detail.
        detail: String,
    },
    /// LEV-005: simulated digest material is presented as a real P3 digest.
    SimulatedDigestMasquerade {
        /// Detail.
        detail: String,
    },
    /// LEV-006: the alignment patch is marked applied without authorization.
    UnauthorizedPatchApplication {
        /// Detail.
        detail: String,
    },
    /// LEV-007: a version wire location is claimed decided while undecided.
    WireLocationUndecided {
        /// Detail.
        detail: String,
    },
    /// LEV-008: the three version scopes are merged.
    VersionScopesMerged {
        /// Detail.
        detail: String,
    },
    /// LEV-009: a version binding does not match its pinned baseline.
    BaselineBindingMismatch {
        /// Detail.
        detail: String,
    },
    /// LEV-010: replay resolution consults mutable latest configuration.
    ReplayQueriesMutableLatest {
        /// Detail.
        detail: String,
    },
    /// LEV-011: an owner takeover rewrites a historical version binding.
    TakeoverRewritesVersion {
        /// Detail.
        detail: String,
    },
    /// LEV-012: migration attributes journal history to the wrong epoch.
    MigrationVersionAttribution {
        /// Detail.
        detail: String,
    },
    /// LEV-013: candidate material forges canonical version authority.
    CandidateVersionForgery {
        /// Detail.
        detail: String,
    },
    /// LEV-014: physical delivery/coordination material enters the EventKey.
    EventKeyPollution {
        /// Detail.
        detail: String,
    },
    /// LEV-015: an unauthorized RATIFIED / ABI / golden maturity claim.
    UnauthorizedMaturityClaim {
        /// Detail.
        detail: String,
    },
    /// LEV-016: the release gate is reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
}

impl LevError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            LevError::EntrySourceUnknown { .. } => "LEV-001",
            LevError::IllegalDirectInput { .. } => "LEV-002",
            LevError::IncompleteEdgeIdentity { .. } => "LEV-003",
            LevError::ConflictMaskedByNormalization { .. } => "LEV-004",
            LevError::SimulatedDigestMasquerade { .. } => "LEV-005",
            LevError::UnauthorizedPatchApplication { .. } => "LEV-006",
            LevError::WireLocationUndecided { .. } => "LEV-007",
            LevError::VersionScopesMerged { .. } => "LEV-008",
            LevError::BaselineBindingMismatch { .. } => "LEV-009",
            LevError::ReplayQueriesMutableLatest { .. } => "LEV-010",
            LevError::TakeoverRewritesVersion { .. } => "LEV-011",
            LevError::MigrationVersionAttribution { .. } => "LEV-012",
            LevError::CandidateVersionForgery { .. } => "LEV-013",
            LevError::EventKeyPollution { .. } => "LEV-014",
            LevError::UnauthorizedMaturityClaim { .. } => "LEV-015",
            LevError::ReleaseGateOpened { .. } => "LEV-016",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            LevError::EntrySourceUnknown { .. } => "entry_source_unknown",
            LevError::IllegalDirectInput { .. } => "illegal_direct_input",
            LevError::IncompleteEdgeIdentity { .. } => "incomplete_edge_identity",
            LevError::ConflictMaskedByNormalization { .. } => "conflict_masked_by_normalization",
            LevError::SimulatedDigestMasquerade { .. } => "simulated_digest_masquerade",
            LevError::UnauthorizedPatchApplication { .. } => "unauthorized_patch_application",
            LevError::WireLocationUndecided { .. } => "wire_location_undecided",
            LevError::VersionScopesMerged { .. } => "version_scopes_merged",
            LevError::BaselineBindingMismatch { .. } => "baseline_binding_mismatch",
            LevError::ReplayQueriesMutableLatest { .. } => "replay_queries_mutable_latest",
            LevError::TakeoverRewritesVersion { .. } => "takeover_rewrites_version",
            LevError::MigrationVersionAttribution { .. } => "migration_version_attribution",
            LevError::CandidateVersionForgery { .. } => "candidate_version_forgery",
            LevError::EventKeyPollution { .. } => "event_key_pollution",
            LevError::UnauthorizedMaturityClaim { .. } => "unauthorized_maturity_claim",
            LevError::ReleaseGateOpened { .. } => "release_gate_opened",
        }
    }
}

impl std::fmt::Display for LevError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for LevError {}

// ---------------------------------------------------------------------------
// Reachability vocabulary (P17 task §4.2)
// ---------------------------------------------------------------------------

/// How one construction route reaches the LockGraph machinery. The classes
/// are deliberately conservative: a public fixture being unable to trigger a
/// shape does not make every entry unreachable, and a test-only constructor
/// that can build an illegal state does not make it a production failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryReachability {
    /// Reachable through a `pub` API entry of the shipping crates.
    PublicReachable,
    /// Reachable through public types but only as an internal/extension use
    /// (the shipping pipeline itself never calls it that way).
    InternalReachable,
    /// Reachable only from `#[test]` / test-support code.
    TestOnlyReachable,
    /// Cannot be constructed through the current public type system at all.
    StructurallyUnreachable,
    /// Not yet determined; must never be silently upgraded.
    Unverified,
}

impl EntryReachability {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            EntryReachability::PublicReachable => "PUBLIC_REACHABLE",
            EntryReachability::InternalReachable => "INTERNAL_REACHABLE",
            EntryReachability::TestOnlyReachable => "TEST_ONLY_REACHABLE",
            EntryReachability::StructurallyUnreachable => "STRUCTURALLY_UNREACHABLE",
            EntryReachability::Unverified => "UNVERIFIED",
        }
    }
}

/// One audited LockGraph construction entry with the twelve required
/// attributes (P17 task §4.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockGraphEntrySurface {
    /// Stable entry id.
    pub entry_id: &'static str,
    /// Fully qualified function/type symbol.
    pub function_symbol: &'static str,
    /// Rust visibility as written in source.
    pub visibility: &'static str,
    /// The accepted input type.
    pub input_type: &'static str,
    /// Validation the input has already passed at this point.
    pub required_validation: &'static str,
    /// Whether duplicate-edge normalization has already happened upstream.
    pub normalization_already_performed: &'static str,
    /// Reachability classification.
    pub reachability: EntryReachability,
    /// Who actually calls the entry in the shipping crates.
    pub caller: &'static str,
    /// Duplicate shapes this entry could in principle observe.
    pub possible_duplicate_shape: &'static str,
    /// How conflicts/invalid graphs are handled.
    pub conflict_handling: &'static str,
    /// Digest impact of material reaching this entry.
    pub digest_impact: &'static str,
    /// Normative authority backing the behavior.
    pub normative_authority: &'static str,
}

/// The audited entry surfaces. Row order is part of the projection identity.
pub const LOCKGRAPH_ENTRY_SURFACES: &[LockGraphEntrySurface] = &[
    LockGraphEntrySurface {
        entry_id: "E1",
        function_symbol: "af_compiler::plan::compile_static",
        visibility: "pub fn",
        input_type: "CompilerInput (document + universe + snapshot + proof context + sheets + version)",
        required_validation: "six-stage pipeline: semantics pin, Phase 3B, Phase 3C, leaf resolution, opcode sheets, plan identity",
        normalization_already_performed: "yes — universe insert sort+dedup precedes the pipeline",
        reachability: EntryReachability::PublicReachable,
        caller: "no shipping runtime consumer yet; integration tests are the only in-repo callers",
        possible_duplicate_shape: "exact duplicate CALL_SUBFLOW leaves collapse upstream; distinct pins stay distinct",
        conflict_handling: "LockGraphFailure blocks the plan with a stable compiler diagnostic; no silent substitution",
        digest_impact: "drives both LockGraphDigest and PlanCoreDigest through the frozen registered domains",
        normative_authority: "v6 §24.2 resolver/LockGraph freeze; SPEC task §5 pipeline",
    },
    LockGraphEntrySurface {
        entry_id: "E2",
        function_symbol: "af_ir::SubflowIrUniverse::insert",
        visibility: "pub fn",
        input_type: "&CheckedIrDocument + &CompiledModuleSet",
        required_validation: "Phase 3B by the CheckedIrDocument type; Phase 3C re-run inside insert; canonical encoding",
        normalization_already_performed: "this IS the normalization point: dependencies sorted then dedup()",
        reachability: EntryReachability::PublicReachable,
        caller: "test fixtures and any future resolver assembly; af-computation snapshot builder reads the universe",
        possible_duplicate_shape: "identical contract pins from multiple CALL_SUBFLOW leaves collapse to one dependency",
        conflict_handling: "digest/bytes collision rejected as subflow_target_collision; invalid targets are uninsertable",
        digest_impact: "the derived dependency vector feeds every later LockGraph edge",
        normative_authority: "Phase 3D subflow interface derivation; v6 §24.2 exact-pin resolution",
    },
    LockGraphEntrySurface {
        entry_id: "E3",
        function_symbol: "af_compiler::lockgraph::LockGraph::build",
        visibility: "pub fn",
        input_type: "&StaticComputationResolutionSnapshot",
        required_validation: "snapshot assembled only via its builder over a proof context and universe",
        normalization_already_performed: "inherited from the universe; build itself sorts but does NOT dedup",
        reachability: EntryReachability::InternalReachable,
        caller: "exactly one production caller: compile_static (plan.rs); direct calls are extension/test use",
        possible_duplicate_shape: "multiplicity would survive here IF it could arrive, but no builder route delivers duplicates",
        conflict_handling: "MissingDependencies / NotClosed / Cycle fail closed; closure check precedes the cycle DFS",
        digest_impact: "content-addresses the exact edge set under the lock-graph HashV1 domain",
        normative_authority: "v6 §24.2 content-addressed LockGraph; acyclic semantic dependency graph v1",
    },
    LockGraphEntrySurface {
        entry_id: "E4",
        function_symbol: "af_computation::StaticComputationResolutionSnapshotBuilder",
        visibility: "pub struct + pub builder fns",
        input_type: "proof context + &SubflowIrUniverse + checked component contracts + exports",
        required_validation: "proof-context pointer identity, proven contracts, duplicate-pin rejection, exact target pins",
        normalization_already_performed: "no edge API exists; the builder only references the already-normalized universe",
        reachability: EntryReachability::PublicReachable,
        caller: "compiler fixtures; the resolver assembly path",
        possible_duplicate_shape: "duplicate component/export pins are rejected, never coalesced silently",
        conflict_handling: "SnapshotError enum (duplicate pin, unknown target, invalid digest, context mismatch)",
        digest_impact: "its resolver_identity is the sole input of LockGraph::build",
        normative_authority: "v6 §24.2 immutable ResolutionSnapshot",
    },
    LockGraphEntrySurface {
        entry_id: "E5",
        function_symbol: "af_ir::SubflowTarget (constructor)",
        visibility: "private struct fields; single constructor inside SubflowIrUniverse::insert",
        input_type: "derived from a CheckedIrDocument, never supplied by callers",
        required_validation: "same as E2; no external construction path exists",
        normalization_already_performed: "the dedup() call happens before the struct is assembled",
        reachability: EntryReachability::StructurallyUnreachable,
        caller: "SubflowIrUniverse::insert only",
        possible_duplicate_shape: "a duplicate-bearing target cannot be constructed: no public field or constructor",
        conflict_handling: "n/a — illegal states are unrepresentable through the public type system",
        digest_impact: "blocks multiplicity injection at the source of every edge vector",
        normative_authority: "Rust module privacy plus the Phase 3D derivation",
    },
    LockGraphEntrySurface {
        entry_id: "E6",
        function_symbol: "af_compiler::lockgraph::LockGraph (constructor)",
        visibility: "private struct fields; single constructor inside LockGraph::build",
        input_type: "the edges built from resolver identity",
        required_validation: "closure + acyclicity checks run before construction",
        normalization_already_performed: "sorting only; dedup inherited, never re-performed here",
        reachability: EntryReachability::StructurallyUnreachable,
        caller: "LockGraph::build only",
        possible_duplicate_shape: "cannot be minted outside build, so no bypass of the failure arms exists",
        conflict_handling: "the three LockGraphFailure variants are the only construction failures",
        digest_impact: "the digest is computed in the same private constructor",
        normative_authority: "v6 §24.2 content addressing",
    },
    LockGraphEntrySurface {
        entry_id: "E7",
        function_symbol: "af_compiler::plan::PlanCore::verify_locked_rebuild",
        visibility: "pub fn",
        input_type: "&PlanCore rebuilt candidate",
        required_validation: "field-by-field comparison of the frozen plan identity",
        normalization_already_performed: "n/a — pure comparison surface",
        reachability: EntryReachability::PublicReachable,
        caller: "integration tests today; locked-rebuild tooling later",
        possible_duplicate_shape: "any divergence surfaces as a typed PlanCoreMismatch, never a silent swap",
        conflict_handling: "SemanticsVersion/SemanticClosure/ComponentPins/LockGraph/PlanDigest mismatch enum",
        digest_impact: "guards the plan-core and lock-graph digest equality across rebuilds",
        normative_authority: "v6 §24.2 locked rebuild allows no silent substitution",
    },
    LockGraphEntrySurface {
        entry_id: "E8",
        function_symbol: "af-compiler/tests compiler_pipeline fixture helpers",
        visibility: "test-only fns (call_subflow_document, call_subflow_document_n, observe_real_digests)",
        input_type: "hand-authored SemanticIrDocument JSON + real universes",
        required_validation: "every fixture still traverses the real check/insert/builder APIs",
        normalization_already_performed: "yes — tests observe the production dedup, they cannot bypass it",
        reachability: EntryReachability::TestOnlyReachable,
        caller: "P3/P12/P16 integration tests",
        possible_duplicate_shape: "G-B exact duplicates and G-C distinct pins are built through real types",
        conflict_handling: "test expectations pin the real failure/digest-relation behavior",
        digest_impact: "observations only; no digest hex is frozen as a golden in the spec layer",
        normative_authority: "test code carries no normative authority",
    },
    LockGraphEntrySurface {
        entry_id: "E9",
        function_symbol: "af_computation resolver_identity / subflow_closure",
        visibility: "pub read-only derived views",
        input_type: "&StaticComputationResolutionSnapshot / &SubflowIrUniverse",
        required_validation: "derived from validated snapshots; no mutation API",
        normalization_already_performed: "reads the universe-derived dependency vectors",
        reachability: EntryReachability::InternalReachable,
        caller: "leaf resolution, LockGraph::build and test assertions",
        possible_duplicate_shape: "read-only: cannot introduce duplicates, only report the derived set",
        conflict_handling: "subflow_closure reports cycle/missing booleans for leaf proof dimensions",
        digest_impact: "feeds the identity but cannot alter it",
        normative_authority: "v6 §24.2 snapshot content identity",
    },
    LockGraphEntrySurface {
        entry_id: "E10",
        function_symbol: "bypass hunt (any other LockGraph::build caller)",
        visibility: "repository-wide symbol audit",
        input_type: "n/a",
        required_validation: "grep over crates/ plus type-system constructor review",
        normalization_already_performed: "n/a",
        reachability: EntryReachability::StructurallyUnreachable,
        caller: "none found: the sole production call site is plan.rs compile_static",
        possible_duplicate_shape: "no alternate edge-injection API exists on the snapshot or universe",
        conflict_handling: "absence evidence is source/type based; re-audit is required if new crates land",
        digest_impact: "no second semantic identity implementation exists",
        normative_authority: "audit observation (IMPLEMENTATION_OBSERVED), not a normative claim",
    },
];

// ---------------------------------------------------------------------------
// D1-D10 direct-input findings (P17 task §5)
// ---------------------------------------------------------------------------

/// Evidence class for one direct-input observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DirectInputEvidence {
    /// Observed through the real P3 builder/compiler code.
    ActualP3Observation,
    /// Only the draft NORMALIZE simulator can express the shape.
    DraftNormalizeSimulation,
}

impl DirectInputEvidence {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            DirectInputEvidence::ActualP3Observation => "ACTUAL_P3_OBSERVATION",
            DirectInputEvidence::DraftNormalizeSimulation => "DRAFT_NORMALIZE_SIMULATION",
        }
    }
}

/// One D1-D10 direct-input finding. Verdicts are structural tokens; real
/// digest hex lives only in the af-compiler integration tests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectInputFinding {
    /// D1..D10.
    pub test_id: &'static str,
    /// Human-readable input shape.
    pub input_shape: &'static str,
    /// The construction route attempted through real types.
    pub construction_route: &'static str,
    /// Reachability of the shape.
    pub reachability: EntryReachability,
    /// Current P3 verdict token.
    pub current_verdict: &'static str,
    /// What the NORMALIZE candidate would do with the same shape.
    pub normalize_candidate_verdict: &'static str,
    /// Evidence class.
    pub evidence_class: DirectInputEvidence,
    /// The exact blocking point when not freely constructible.
    pub blocking_point: &'static str,
    /// Integration test that pins the observation.
    pub test_reference: &'static str,
}

/// The D1-D10 findings. Every row is pinned by an integration test in
/// `af-compiler/tests/lockgraph_direct_input.rs`.
pub const DIRECT_INPUT_FINDINGS: &[DirectInputFinding] = &[
    DirectInputFinding {
        test_id: "D1",
        input_shape: "empty dependency graph (empty universe)",
        construction_route: "snapshot builder over an empty SubflowIrUniverse, then LockGraph::build directly",
        reachability: EntryReachability::PublicReachable,
        current_verdict: "ACCEPTED_EMPTY",
        normalize_candidate_verdict: "NORMALIZED_EMPTY",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "none",
        test_reference: "lockgraph_direct_input.rs::d1_empty_graph_is_stable",
    },
    DirectInputFinding {
        test_id: "D2",
        input_shape: "single dependency B -> A",
        construction_route: "two real universes targets, direct LockGraph::build",
        reachability: EntryReachability::PublicReachable,
        current_verdict: "ACCEPTED_EDGE_SORTED",
        normalize_candidate_verdict: "NORMALIZED_IDENTICAL",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "none",
        test_reference: "lockgraph_direct_input.rs::d2_single_dependency_builds_sorted_edge",
    },
    DirectInputFinding {
        test_id: "D3",
        input_shape: "exact duplicate dependency (same target, same pin, same constraints)",
        construction_route: "two identical CALL_SUBFLOW leaves under a root SEQUENCE through real documents",
        reachability: EntryReachability::StructurallyUnreachable,
        current_verdict: "DEDUPED_AT_UNIVERSE_INSERT",
        normalize_candidate_verdict: "NORMALIZED_COLLAPSE (simulator-only raw-edge case)",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "SubflowIrUniverse::insert sort+dedup; SubflowTarget has no public constructor",
        test_reference: "lockgraph_direct_input.rs::d3_exact_duplicates_cannot_reach_lockgraph_build",
    },
    DirectInputFinding {
        test_id: "D4",
        input_shape: "same call site, two different pins",
        construction_route: "two distinct contract digest pins through real documents",
        reachability: EntryReachability::PublicReachable,
        current_verdict: "TWO_DISTINCT_DEPENDENCIES_RETAINED",
        normalize_candidate_verdict: "NOT_MERGED_DISTINCT_IDENTITY",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "none — identity is the full DigestRefValue (algorithm/domain/hex), never target-only",
        test_reference: "lockgraph_direct_input.rs::d4_distinct_pins_are_never_target_merged",
    },
    DirectInputFinding {
        test_id: "D5",
        input_shape: "same target/pin with different known constraints",
        construction_route: "attempted against LockGraphEdge, which exposes only target + dependency digests",
        reachability: EntryReachability::StructurallyUnreachable,
        current_verdict: "BLOCKED_MISSING_EDGE_CONTRACT",
        normalize_candidate_verdict: "BLOCKED_MISSING_EDGE_CONTRACT",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "no constraint/qualifier field exists on LockGraphEdge; the machine contract is absent",
        test_reference: "lockgraph_direct_input.rs::d5_constraint_differences_have_no_edge_field",
    },
    DirectInputFinding {
        test_id: "D6",
        input_shape: "same dependency set authored in different orders",
        construction_route: "real documents with swapped leaf order, built in separate universes",
        reachability: EntryReachability::PublicReachable,
        current_verdict: "DETERMINISTIC_SORTED_MATERIAL",
        normalize_candidate_verdict: "PERMUTATION_INVARIANT",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "none — two sort points (universe insert, LockGraph::build)",
        test_reference: "lockgraph_direct_input.rs::d6_input_reorder_cannot_change_edge_material",
    },
    DirectInputFinding {
        test_id: "D7",
        input_shape: "self dependency",
        construction_route: "document pinning its own semantic-ir digest (content-addressing fixed point)",
        reachability: EntryReachability::StructurallyUnreachable,
        current_verdict: "NOT_CLOSED_OBSERVED_CYCLE_ARM_UNREACHABLE",
        normalize_candidate_verdict: "REFUSED_INVALID_GRAPH (simulator-only)",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "a self-pin cannot equal the document's own content hash; the unresolved pin fails NotClosed first",
        test_reference: "lockgraph_direct_input.rs::d7_self_dependency_is_structurally_unreachable",
    },
    DirectInputFinding {
        test_id: "D8",
        input_shape: "two-node / multi-node cycle",
        construction_route: "mutually pinned documents attempted through real universes",
        reachability: EntryReachability::StructurallyUnreachable,
        current_verdict: "NOT_CLOSED_OBSERVED_CYCLE_ARM_UNREACHABLE",
        normalize_candidate_verdict: "REFUSED_INVALID_GRAPH (simulator-only)",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "no construction order satisfies both content-hash pins; closure check precedes the cycle DFS",
        test_reference: "lockgraph_direct_input.rs::d8_multi_node_cycle_is_structurally_unreachable",
    },
    DirectInputFinding {
        test_id: "D9",
        input_shape: "missing pin / unclosed dependency",
        construction_route: "phantom 64-hex pin in a real document, direct LockGraph::build",
        reachability: EntryReachability::PublicReachable,
        current_verdict: "NOT_CLOSED_FAIL_CLOSED",
        normalize_candidate_verdict: "REFUSED_UNCLOSED",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "LockGraphFailure::NotClosed; stable code lock_graph_construction_failed",
        test_reference: "lockgraph_direct_input.rs::d9_missing_pin_fails_closed",
    },
    DirectInputFinding {
        test_id: "D10",
        input_shape: "locked rebuild with equal and divergent inputs",
        construction_route: "real compile_static plans compared through verify_locked_rebuild",
        reachability: EntryReachability::PublicReachable,
        current_verdict: "EQUAL_REBUILD_OK_SUBSTITUTION_REFUSED",
        normalize_candidate_verdict: "n/a — comparison surface, no normalization",
        evidence_class: DirectInputEvidence::ActualP3Observation,
        blocking_point: "typed PlanCoreMismatch names the first divergent field",
        test_reference: "lockgraph_direct_input.rs::d10_locked_rebuild_detects_substitution",
    },
];

/// The `LockGraphFailure::MissingDependencies` arm has no reachable
/// constructor through the snapshot builder: resolver identity always
/// provides `Some(direct_dependencies)` for universe pins. The arm stays in
/// the code as fail-closed defense.
pub const MISSING_DEPENDENCIES_ARM: &str = "STRUCTURALLY_UNREACHABLE: resolver identity targets come from universe digests, which always carry a dependency vector";

/// The `LockGraphFailure::Cycle` arm cannot be reached through universe-built
/// snapshots (see D7/D8); it remains defense-in-depth for future construction
/// routes.
pub const CYCLE_ARM: &str = "DEFENSE_IN_DEPTH: cycle DFS exists but no public construction route produces a closed cyclic snapshot";

// ---------------------------------------------------------------------------
// Edge Identity deep audit (P17 task §6)
// ---------------------------------------------------------------------------

/// Evidence source classes for one identity component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IdentitySourceKind {
    /// Normative prose fixes the component explicitly.
    SourceExplicit,
    /// Derived from an explicit normative rule.
    SourceDerived,
    /// Observed in the current Rust implementation.
    ImplementationObserved,
    /// No normative source located.
    Unspecified,
    /// Sources contradict each other.
    Conflicted,
}

impl IdentitySourceKind {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            IdentitySourceKind::SourceExplicit => "SOURCE_EXPLICIT",
            IdentitySourceKind::SourceDerived => "SOURCE_DERIVED",
            IdentitySourceKind::ImplementationObserved => "IMPLEMENTATION_OBSERVED",
            IdentitySourceKind::Unspecified => "UNSPECIFIED",
            IdentitySourceKind::Conflicted => "CONFLICTED",
        }
    }
}

/// Allowed component review outcomes (P17 task §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ComponentStatus {
    /// Participates in identity, with located evidence.
    IncludedWithEvidence,
    /// Excluded from the edge record identity, with located evidence.
    ExcludedWithEvidence,
    /// Blocked because no normative/machine source exists.
    BlockedMissingSource,
    /// Sources conflict and need adjudication.
    Conflicted,
}

impl ComponentStatus {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ComponentStatus::IncludedWithEvidence => "INCLUDED_WITH_EVIDENCE",
            ComponentStatus::ExcludedWithEvidence => "EXCLUDED_WITH_EVIDENCE",
            ComponentStatus::BlockedMissingSource => "BLOCKED_MISSING_SOURCE",
            ComponentStatus::Conflicted => "CONFLICTED",
        }
    }
}

/// The ten-attribute deep audit of one formerly-undecided edge identity
/// component (P17 task §6.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeIdentityComponentAudit {
    /// Component name.
    pub component: &'static str,
    /// Normative source classification and citation.
    pub normative_source: &'static str,
    /// Where a machine field would live / currently lives.
    pub machine_field_source: &'static str,
    /// Current Rust representation.
    pub current_rust_representation: &'static str,
    /// Semantic effect of the component.
    pub semantic_effect: &'static str,
    /// P16 participation label carried forward.
    pub identity_participation: &'static str,
    /// Conflict semantics if two values differ.
    pub conflict_semantics: &'static str,
    /// What NORMALIZE may assume while the component is open.
    pub normalization_implication: &'static str,
    /// Review outcome.
    pub status: ComponentStatus,
    /// The blocker keeping formal closure open.
    pub blocker: &'static str,
    /// Evidence source kind.
    pub source_kind: IdentitySourceKind,
}

/// The P17 deep audit of the four P16-undecided components. `source_declaration`
/// graduates to evidence-based exclusion from the *edge record* (it still
/// shapes the upstream SemanticIrDigest); the other three stay blocked, so
/// edge identity remains incomplete.
pub const EDGE_IDENTITY_COMPONENT_AUDITS: &[EdgeIdentityComponentAudit] = &[
    EdgeIdentityComponentAudit {
        component: "dependency_kind",
        normative_source: "UNSPECIFIED: v6 §24.2 freezes the resolver shape but names no edge-kind taxonomy for subflow dependencies",
        machine_field_source: "no field on LockGraphEdge (only target: DigestRefValue, dependencies: Vec<DigestRefValue>)",
        current_rust_representation: "edges are produced only from ComputationBody::CallSubflow leaves; the kind is implicit in the single producer",
        semantic_effect: "would distinguish dependency semantics if multiple edge-producing bodies ever exist",
        identity_participation: "UNDECIDED (P16) -> BLOCKED (P17)",
        conflict_semantics: "undefined: no machine vocabulary exists to express a kind conflict",
        normalization_implication: "undecided components must be presumed distinct; no formal dedup across kinds",
        status: ComponentStatus::BlockedMissingSource,
        blocker: "normative edge-kind taxonomy and an edge-record AFIDL field are both absent",
        source_kind: IdentitySourceKind::Unspecified,
    },
    EdgeIdentityComponentAudit {
        component: "resolution_constraints",
        normative_source: "SOURCE_EXPLICIT (prose): v6 §24.2 ties resolution to eligible-version selection, but the package resolver machinery has no materialized machine definition in this repository (see lockgraph.rs module docs)",
        machine_field_source: "no field on LockGraphEdge; only the post-resolution pin survives",
        current_rust_representation: "the chosen DigestRefValue pin is the only resolver output that reaches identity; eligible/yank/revoke inputs are NOT_IMPLEMENTED",
        semantic_effect: "constraints influence resolver selection before pinning; after pinning, the exact digest is the identity, not the constraint",
        identity_participation: "UNDECIDED (P16) -> BLOCKED (P17)",
        conflict_semantics: "two constraint sets resolving to the same pinned digest are observationally equal today; divergent pins are already distinct edges",
        normalization_implication: "input constraints must not be presumed equal merely because outputs match; formal closure needs the resolver contract",
        status: ComponentStatus::BlockedMissingSource,
        blocker: "agentflow.resolver-semantics@1 package machine definition is unmaterialized",
        source_kind: IdentitySourceKind::SourceExplicit,
    },
    EdgeIdentityComponentAudit {
        component: "semantic_qualifiers",
        normative_source: "UNSPECIFIED: no normative qualifier vocabulary for dependency edges was located",
        machine_field_source: "no field on LockGraphEdge or the CALL_SUBFLOW body",
        current_rust_representation: "absent; no qualifier-bearing edge exists in the current IR model",
        semantic_effect: "unknown — cannot claim inclusion or exclusion without a source",
        identity_participation: "UNDECIDED (P16) -> BLOCKED (P17)",
        conflict_semantics: "undefined",
        normalization_implication: "undecided qualifiers block any formal equivalence class beyond exact digest identity",
        status: ComponentStatus::BlockedMissingSource,
        blocker: "normative qualifier source and machine representation both missing",
        source_kind: IdentitySourceKind::Unspecified,
    },
    EdgeIdentityComponentAudit {
        component: "source_declaration",
        normative_source: "SOURCE_DERIVED: Phase 3D derives every edge from a CALL_SUBFLOW computation + ContractRefEntry (af-ir/src/subflow.rs)",
        machine_field_source: "the declaration lives in the SemanticIrDocument; the edge record stores only the resolved pin",
        current_rust_representation: "LockGraph content_address frames digest pins exclusively; the declaration shapes the document's own SemanticIrDigest upstream",
        semantic_effect: "different declarations produce different root IR documents and therefore different digests, even when resolved edge sets match (P16 G-A/G-B)",
        identity_participation: "UNDECIDED (P16) -> EXCLUDED_FROM_EDGE_RECORD (P17)",
        conflict_semantics: "declaration divergence is detected via the semantic-ir digest, not via an edge field",
        normalization_implication: "edge-level NORMALIZE may ignore declaration multiplicity only inside the exact-pin equivalence class",
        status: ComponentStatus::ExcludedWithEvidence,
        blocker: "none for the edge-record exclusion; the upstream IR identity already accounts for the declaration",
        source_kind: IdentitySourceKind::SourceDerived,
    },
];

/// Edge identity stays incomplete: three components remain blocked after the
/// P17 deep audit. Formal NORMALIZE ABI closure is therefore still forbidden.
#[must_use]
pub fn edge_identity_complete() -> bool {
    false
}

/// Components still without a closure path after P17.
#[must_use]
pub fn p17_undecided_components() -> Vec<&'static str> {
    EDGE_IDENTITY_COMPONENT_AUDITS
        .iter()
        .filter(|row| row.status == ComponentStatus::BlockedMissingSource)
        .map(|row| row.component)
        .collect()
}

/// NORMALIZE safety precondition (P17 task §6.3): formal dedup is only
/// defensible when every identity-affecting component is confirmed equal.
/// Undecided components fail closed.
///
/// # Errors
/// LEV-003 when an undecided component is treated as settled.
pub fn normalize_safety_precondition(settled_components: &[&str]) -> Result<(), LevError> {
    for undecided in p17_undecided_components() {
        if !settled_components.contains(&undecided) {
            return Err(LevError::IncompleteEdgeIdentity {
                detail: format!(
                    "{undecided} is not settled; edges may not be formally deduplicated across it"
                ),
            });
        }
    }
    Ok(())
}

/// LEV-005 guard: evidence-class tokens may never cross.
///
/// # Errors
/// LEV-005 when simulated material is labeled as an actual P3 digest.
pub fn require_evidence_class(claimed: &str, allowed: DirectInputEvidence) -> Result<(), LevError> {
    if claimed == allowed.as_str() {
        Ok(())
    } else {
        Err(LevError::SimulatedDigestMasquerade {
            detail: format!(
                "evidence class {claimed} is not allowed here; expected {}",
                allowed.as_str()
            ),
        })
    }
}

// ---------------------------------------------------------------------------
// Projection
// ---------------------------------------------------------------------------

const ENTRY_AUDIT_SCHEMA: &str = "agentflow.internal.lockgraph-entry-audit/1-draft";

/// Schema marker.
#[must_use]
pub fn entry_audit_schema() -> &'static str {
    ENTRY_AUDIT_SCHEMA
}

/// Renders the entry-surface + direct-input + edge-identity projection.
#[must_use]
pub fn entry_surfaces_json() -> String {
    let surfaces: Vec<serde_json::Value> = LOCKGRAPH_ENTRY_SURFACES
        .iter()
        .map(|row| {
            serde_json::json!({
                "entry_id": row.entry_id,
                "function_symbol": row.function_symbol,
                "visibility": row.visibility,
                "input_type": row.input_type,
                "required_validation": row.required_validation,
                "normalization_already_performed": row.normalization_already_performed,
                "reachability": row.reachability.as_str(),
                "caller": row.caller,
                "possible_duplicate_shape": row.possible_duplicate_shape,
                "conflict_handling": row.conflict_handling,
                "digest_impact": row.digest_impact,
                "normative_authority": row.normative_authority,
            })
        })
        .collect();
    let findings: Vec<serde_json::Value> = DIRECT_INPUT_FINDINGS
        .iter()
        .map(|row| {
            serde_json::json!({
                "test_id": row.test_id,
                "input_shape": row.input_shape,
                "construction_route": row.construction_route,
                "reachability": row.reachability.as_str(),
                "current_verdict": row.current_verdict,
                "normalize_candidate_verdict": row.normalize_candidate_verdict,
                "evidence_class": row.evidence_class.as_str(),
                "blocking_point": row.blocking_point,
                "test_reference": row.test_reference,
            })
        })
        .collect();
    let audits: Vec<serde_json::Value> = EDGE_IDENTITY_COMPONENT_AUDITS
        .iter()
        .map(|row| {
            serde_json::json!({
                "component": row.component,
                "normative_source": row.normative_source,
                "machine_field_source": row.machine_field_source,
                "current_rust_representation": row.current_rust_representation,
                "semantic_effect": row.semantic_effect,
                "identity_participation": row.identity_participation,
                "conflict_semantics": row.conflict_semantics,
                "normalization_implication": row.normalization_implication,
                "status": row.status.as_str(),
                "blocker": row.blocker,
                "source_kind": row.source_kind.as_str(),
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": ENTRY_AUDIT_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "reachability_vocabulary": [
            EntryReachability::PublicReachable.as_str(),
            EntryReachability::InternalReachable.as_str(),
            EntryReachability::TestOnlyReachable.as_str(),
            EntryReachability::StructurallyUnreachable.as_str(),
            EntryReachability::Unverified.as_str(),
        ],
        "entry_surfaces": surfaces,
        "direct_input_findings": findings,
        "defense_arms": {
            "missing_dependencies_arm": MISSING_DEPENDENCIES_ARM,
            "cycle_arm": CYCLE_ARM,
        },
        "edge_identity_complete": edge_identity_complete(),
        "p17_undecided_components": p17_undecided_components(),
        "edge_identity_component_audits": audits,
        "production_identity_algorithms_modified": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("entry audit projection serializes");
    rendered.push('\n');
    rendered
}

const EDGE_IDENTITY_SCHEMA: &str = "agentflow.internal.edge-identity-audit/1-draft";

/// Schema marker for the edge-identity projection.
#[must_use]
pub fn edge_identity_schema() -> &'static str {
    EDGE_IDENTITY_SCHEMA
}

/// Renders the edge-identity-only projection (export kind `edge-identity`).
#[must_use]
pub fn edge_identity_json() -> String {
    let audits: Vec<serde_json::Value> = EDGE_IDENTITY_COMPONENT_AUDITS
        .iter()
        .map(|row| {
            serde_json::json!({
                "component": row.component,
                "normative_source": row.normative_source,
                "machine_field_source": row.machine_field_source,
                "current_rust_representation": row.current_rust_representation,
                "semantic_effect": row.semantic_effect,
                "identity_participation": row.identity_participation,
                "conflict_semantics": row.conflict_semantics,
                "normalization_implication": row.normalization_implication,
                "status": row.status.as_str(),
                "blocker": row.blocker,
                "source_kind": row.source_kind.as_str(),
            })
        })
        .collect();
    let projection = serde_json::json!({
        "schema": EDGE_IDENTITY_SCHEMA,
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "edge_identity_complete": edge_identity_complete(),
        "p17_undecided_components": p17_undecided_components(),
        "normalize_safety_precondition": "undecided components must never be presumed equal",
        "edge_identity_component_audits": audits,
        "p16_projection_modified": false,
        "ratified": false,
    });
    let mut rendered =
        serde_json::to_string_pretty(&projection).expect("edge identity projection serializes");
    rendered.push('\n');
    rendered
}
