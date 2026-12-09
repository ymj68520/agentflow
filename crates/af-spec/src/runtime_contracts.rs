//! P10 Runtime Machine Contract closure register.
//!
//! This module is **spec tooling**, not a runtime: it records the
//! machine-definition maturity of the P1–P9 runtime contracts and is the
//! single hand-authored data source for the validator
//! ([`crate::runtime_validation`]) and the fail-closed release-readiness
//! evaluator ([`crate::runtime_readiness`]).
//!
//! # Status: INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED
//!
//! * This register allocates no SpecificationId, no RuleId, no ABI number and
//!   no digest domain. It never writes to `spec/registry/**` or
//!   `spec/tables/rule-areas.json` and cannot register a normative AFIDL.
//! * Every draft record below is `NON_NORMATIVE_DRAFT / NOT_REGISTERED /
//!   NOT_WIRE_COMPATIBLE`: an internal Rust type is never recorded as a
//!   frozen machine definition, and the internal plain-SHA-256 encodings of
//!   P5–P9 are never recorded as formal HashV1 digests.
//! * DESIGN FROZEN ≠ ARTIFACT FROZEN: the v6 normative prose (cited per
//!   record) may be frozen while the field-level machine artifact is still
//!   `MISSING` or `INTERNAL_ENCODING_ONLY`.
//! * The register is deliberately fail-closed: gaps must be acknowledged in
//!   `blocking_reason`, known conflicts stay explicit, and nothing here can
//!   promote an internal model to production-ready by itself.

use std::fmt;

// ---------------------------------------------------------------------------
// Closed vocabularies of the register itself
// ---------------------------------------------------------------------------

/// The five first-batch contract groups (P10 task §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContractGroup {
    /// Run Baseline / Plan.
    M1,
    /// Canonical Journal.
    M2,
    /// SemanticExecutionState.
    M3,
    /// AppendTurn / Command / Outbox.
    M4,
    /// Recovery / Authority dependencies.
    M5,
}

impl ContractGroup {
    /// Stable machine token used in the JSON projection.
    pub fn as_str(self) -> &'static str {
        match self {
            ContractGroup::M1 => "M1",
            ContractGroup::M2 => "M2",
            ContractGroup::M3 => "M3",
            ContractGroup::M4 => "M4",
            ContractGroup::M5 => "M5",
        }
    }
}

/// Normative maturity of a contract (P10 task §3.1). The six levels are
/// closed; the validator rejects anything outside them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NormativeStatus {
    /// Field-level machine definition exists in a registered AFIDL/ABI.
    FrozenMachineDefined,
    /// Normative prose freezes the semantics; no field-level machine schema.
    NormativeSemanticsOnly,
    /// Rust-side internal model only (P4–P9 crates); no AFIDL, no wire.
    InternalModel,
    /// Reference implementation artifact, explicitly not a machine authority.
    ReferenceOnly,
    /// Normatively named but no Rust type and no machine artifact.
    Missing,
    /// Normative sources disagree or an explicit compatibility conflict is open.
    Conflicted,
}

impl NormativeStatus {
    /// The exact §3.1 machine tokens.
    pub fn as_str(self) -> &'static str {
        match self {
            NormativeStatus::FrozenMachineDefined => "FROZEN_MACHINE_DEFINED",
            NormativeStatus::NormativeSemanticsOnly => "NORMATIVE_SEMANTICS_ONLY",
            NormativeStatus::InternalModel => "INTERNAL_MODEL",
            NormativeStatus::ReferenceOnly => "REFERENCE_ONLY",
            NormativeStatus::Missing => "MISSING",
            NormativeStatus::Conflicted => "CONFLICTED",
        }
    }
}

/// Field-level definition maturity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldStatus {
    /// Every field has a registered AFIDL field number.
    FieldLevelAfidlFrozen,
    /// Some machine fields exist; the remainder is prose or internal.
    PartialMachineFields,
    /// Fields exist only as internal Rust encoding (no field numbers).
    InternalEncodingOnly,
    /// Field names appear in normative prose only.
    SemanticDescriptionOnly,
    /// No field-level definition.
    Missing,
}

impl FieldStatus {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            FieldStatus::FieldLevelAfidlFrozen => "FIELD_AFIDL_FROZEN",
            FieldStatus::PartialMachineFields => "PARTIAL_MACHINE_FIELDS",
            FieldStatus::InternalEncodingOnly => "INTERNAL_ENCODING_ONLY",
            FieldStatus::SemanticDescriptionOnly => "SEMANTIC_DESCRIPTION_ONLY",
            FieldStatus::Missing => "MISSING",
        }
    }
}

/// Identity-definition maturity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentityStatus {
    /// Identity derivation is part of a frozen machine definition.
    FormalIdentityFrozen,
    /// Internal newtype / string / byte-array identity only.
    InternalNewtypeOnly,
    /// Identity described in prose only.
    SemanticDescriptionOnly,
    /// No identity definition.
    Missing,
    /// The contract has no identity concept.
    NotApplicable,
}

impl IdentityStatus {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            IdentityStatus::FormalIdentityFrozen => "FORMAL_IDENTITY_FROZEN",
            IdentityStatus::InternalNewtypeOnly => "INTERNAL_NEWTYPE_ONLY",
            IdentityStatus::SemanticDescriptionOnly => "SEMANTIC_DESCRIPTION_ONLY",
            IdentityStatus::Missing => "MISSING",
            IdentityStatus::NotApplicable => "NOT_APPLICABLE",
        }
    }
}

/// Digest maturity. The internal P5–P9 plain-SHA-256 encodings are a
/// distinct level from formal HashV1 domain digests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigestStatus {
    /// Formal `af_core::hash_v1` under a registered [`af_core::DigestDomain`].
    FormalHashV1,
    /// Bare internal SHA-256 over an internal encoding (no domain, no ABI).
    InternalSha256Only,
    /// No digest materialization at all.
    None,
    /// The contract has no digest concept.
    NotApplicable,
}

impl DigestStatus {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            DigestStatus::FormalHashV1 => "FORMAL_HASH_V1",
            DigestStatus::InternalSha256Only => "INTERNAL_SHA256_ONLY",
            DigestStatus::None => "NONE",
            DigestStatus::NotApplicable => "NOT_APPLICABLE",
        }
    }
}

/// Compatibility-evidence maturity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompatibilityStatus {
    /// Frozen compatibility evidence exists (upcaster/edge registered).
    FrozenCompatible,
    /// Internal model only; no wire compatibility surface exists yet.
    InternalOnlyNoWire,
    /// A conflict/mapping is tracked in [`KNOWN_CONFLICTS`].
    ConflictTracked,
    /// No compatibility basis.
    Missing,
}

impl CompatibilityStatus {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            CompatibilityStatus::FrozenCompatible => "FROZEN_COMPATIBLE",
            CompatibilityStatus::InternalOnlyNoWire => "INTERNAL_ONLY_NO_WIRE",
            CompatibilityStatus::ConflictTracked => "CONFLICT_TRACKED",
            CompatibilityStatus::Missing => "MISSING",
        }
    }
}

/// Golden-oracle maturity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoldenStatus {
    /// An independent frozen oracle exists in the conformance corpus.
    GoldenFrozen,
    /// The manifest exists but is explicitly `draft_blocked`.
    DraftBlocked,
    /// In-process test expectations only; no independent oracle.
    InternalExpectationsOnly,
    /// No oracle of any kind.
    NoOracle,
}

impl GoldenStatus {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            GoldenStatus::GoldenFrozen => "GOLDEN_FROZEN",
            GoldenStatus::DraftBlocked => "DRAFT_BLOCKED",
            GoldenStatus::InternalExpectationsOnly => "INTERNAL_EXPECTATIONS_ONLY",
            GoldenStatus::NoOracle => "NO_ORACLE",
        }
    }
}

/// Where the schema (if any) comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaSource {
    /// A registered normative AFIDL family (id must resolve in the registry).
    RegisteredAfidl(&'static str),
    /// A non-normative draft projection; never wire-compatible.
    NonNormativeDraft,
    /// No schema artifact.
    None,
}

impl SchemaSource {
    /// Machine token / registered family id.
    pub fn as_str(self) -> &'static str {
        match self {
            SchemaSource::RegisteredAfidl(id) => id,
            SchemaSource::NonNormativeDraft => "NON_NORMATIVE_DRAFT",
            SchemaSource::None => "NONE",
        }
    }
}

/// The authorization required before the next action may execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// No authorization beyond ordinary phase work.
    None,
    /// Formal SpecificationId / field_no / case_no allocation is required.
    AfidlNumbering,
    /// Authorized Analysis8 staging / portable golden rematerialization.
    StagingRematerialization,
    /// An approved durable storage backend / production service.
    DurableBackend,
    /// Retrieval of the missing source conversation text (TODO-RETRIEVE).
    NormativeRetrieval,
}

impl Approval {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            Approval::None => "NONE",
            Approval::AfidlNumbering => "AFIDL_NUMBERING_REQUIRED",
            Approval::StagingRematerialization => "STAGING_REMATERIALIZATION_REQUIRED",
            Approval::DurableBackend => "DURABLE_BACKEND_REQUIRED",
            Approval::NormativeRetrieval => "NORMATIVE_RETRIEVAL_REQUIRED",
        }
    }
}

/// v6 §25.6 authority planes, plus a cross-cutting marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityPlane {
    /// RunManifest / Plan / Journal / Reducer semantics.
    CanonicalWorkflowTruth,
    /// Delegation / Policy / Grant / ResourceHandle.
    SecurityAuthority,
    /// RunOwnership / AttemptLease / CommandDispatchFence.
    CoordinationAuthority,
    /// EffectIntent / ProviderDispatch / EffectReceipt.
    ExternalRealityEvidence,
    /// Budget / Usage ledgers.
    Accounting,
    /// Audit history.
    SecurityHistory,
    /// Provenance / data lineage.
    DataLineage,
    /// Spans more than one plane or is purely tooling.
    CrossCutting,
}

impl AuthorityPlane {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            AuthorityPlane::CanonicalWorkflowTruth => "CANONICAL_WORKFLOW_TRUTH",
            AuthorityPlane::SecurityAuthority => "SECURITY_AUTHORITY",
            AuthorityPlane::CoordinationAuthority => "COORDINATION_AUTHORITY",
            AuthorityPlane::ExternalRealityEvidence => "EXTERNAL_REALITY_EVIDENCE",
            AuthorityPlane::Accounting => "ACCOUNTING",
            AuthorityPlane::SecurityHistory => "SECURITY_HISTORY",
            AuthorityPlane::DataLineage => "DATA_LINEAGE",
            AuthorityPlane::CrossCutting => "CROSS_CUTTING",
        }
    }
}

impl fmt::Display for AuthorityPlane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

// ---------------------------------------------------------------------------
// The contract record
// ---------------------------------------------------------------------------

/// One row of the runtime machine closure register (P10 task §5). All
/// fields are static: the register is hand-authored evidence, never generated
/// from the code it describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContractRecord {
    /// Stable register id, e.g. `M2-JOURNAL-ENVELOPE`.
    pub contract_id: &'static str,
    /// §4 group.
    pub group: ContractGroup,
    /// Human title.
    pub title: &'static str,
    /// v6 §25.6 plane.
    pub plane: AuthorityPlane,
    /// Normative source citations (`v6 §..`, `SPEC §..`, `P<n> §..`).
    pub source_sections: &'static [&'static str],
    /// §3.1 normative maturity.
    pub normative_status: NormativeStatus,
    /// Schema provenance.
    pub schema_source: SchemaSource,
    /// Schema version token (`none`, `draft@1`, `1`, ...).
    pub schema_version: &'static str,
    /// Field-level maturity.
    pub field_status: FieldStatus,
    /// Identity maturity.
    pub identity_status: IdentityStatus,
    /// Digest maturity.
    pub digest_status: DigestStatus,
    /// Formal HashV1 domain name when one is registered (even if unused).
    pub formal_digest_domain: Option<&'static str>,
    /// Compatibility evidence maturity.
    pub compatibility_status: CompatibilityStatus,
    /// Implementing symbols (`crate::Symbol`).
    pub code_symbols: &'static [&'static str],
    /// Repo-relative test files carrying the evidence.
    pub tests: &'static [&'static str],
    /// Optional references into the frozen RuleId registry.
    pub rule_refs: &'static [&'static str],
    /// Oracle maturity.
    pub golden_status: GoldenStatus,
    /// Other contract ids this one depends on.
    pub runtime_dependencies: &'static [&'static str],
    /// Explicit gap/blocker text; empty only for frozen contracts.
    pub blocking_reason: &'static str,
    /// Authorization required for `next_action`.
    pub approval_required: Approval,
    /// Next concrete step.
    pub next_action: &'static str,
}

/// Default scaffold; every record overrides the meaningful fields.
const fn template(
    group: ContractGroup,
    contract_id: &'static str,
    title: &'static str,
    plane: AuthorityPlane,
    source_sections: &'static [&'static str],
    normative_status: NormativeStatus,
) -> ContractRecord {
    ContractRecord {
        contract_id,
        group,
        title,
        plane,
        source_sections,
        normative_status,
        schema_source: SchemaSource::None,
        schema_version: "none",
        field_status: FieldStatus::Missing,
        identity_status: IdentityStatus::Missing,
        digest_status: DigestStatus::None,
        formal_digest_domain: None,
        compatibility_status: CompatibilityStatus::Missing,
        code_symbols: &[],
        tests: &[],
        rule_refs: &[],
        golden_status: GoldenStatus::NoOracle,
        runtime_dependencies: &[],
        blocking_reason: "",
        approval_required: Approval::None,
        next_action: "materialize the normative machine artifact",
    }
}

// ---------------------------------------------------------------------------
// The inventory — 52 contracts across M1..M5
// ---------------------------------------------------------------------------

/// The hand-authored first-batch runtime machine contract inventory.
pub const CONTRACT_INVENTORY: &[ContractRecord] = &[
    // =================================================================== M1
    ContractRecord {
        contract_id: "M1-WORKFLOW-VERSION",
        title: "WorkflowVersion / DeploymentRevision / Deployment",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.3", "SPEC §3.6"],
        normative_status: NormativeStatus::Missing,
        schema_version: "none",
        field_status: FieldStatus::SemanticDescriptionOnly,
        identity_status: IdentityStatus::SemanticDescriptionOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::Missing,
        blocking_reason: "no WorkflowVersion/DeploymentRevision Rust type or AFIDL; \
                          existing-run immutability and latest-pointer rejection are prose only",
        approval_required: Approval::AfidlNumbering,
        next_action: "materialize WorkflowVersion AFIDL and the DeploymentRevision pin set",
        ..template(
            ContractGroup::M1,
            "M1-WORKFLOW-VERSION",
            "WorkflowVersion / DeploymentRevision / Deployment",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.3", "SPEC §3.6"],
            NormativeStatus::Missing,
        )
    },
    ContractRecord {
        contract_id: "M1-PLAN-CORE",
        title: "PlanCore and PlanCoreDigest",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.2", "v6 §24.2", "P3 §B"],
        normative_status: NormativeStatus::NormativeSemanticsOnly,
        schema_source: SchemaSource::NonNormativeDraft,
        schema_version: "draft@1",
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::FormalHashV1,
        formal_digest_domain: Some("plan-core"),
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_compiler::PlanCore", "af_compiler::compile_static"],
        tests: &[
            "crates/af-compiler/tests/compiler_pipeline.rs",
            "crates/af-compiler/tests/static_surface.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M1-PLAN-LOCKGRAPH", "M1-PUBLISH-GATE"],
        blocking_reason: "HashV1 plan-core domain is registered but the payload encoding is an \
                          implementation DRAFT (af-compiler/plan-core-payload@1), never serialized; \
                          PlanCore wire AFIDL missing; publishable() stays closed (3 blockers)",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze the plan-core wire AFIDL and payload encoding under a new SpecificationId",
        ..template(
            ContractGroup::M1,
            "M1-PLAN-CORE",
            "PlanCore and PlanCoreDigest",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.2", "v6 §24.2", "P3 §B"],
            NormativeStatus::NormativeSemanticsOnly,
        )
    },
    ContractRecord {
        contract_id: "M1-PLAN-LOCKGRAPH",
        title: "Resolver LockGraph and LockGraphDigest",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.2", "P3 §C"],
        normative_status: NormativeStatus::NormativeSemanticsOnly,
        schema_source: SchemaSource::NonNormativeDraft,
        schema_version: "draft@1",
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::FormalHashV1,
        formal_digest_domain: Some("lock-graph"),
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_compiler::LockGraph", "af_compiler::LockGraphEdge"],
        tests: &["crates/af-compiler/tests/compiler_pipeline.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &[],
        blocking_reason: "lock-graph domain registered; payload tag af-compiler/lock-graph-payload@1 \
                          is implementation DRAFT; no wire schema or independent golden",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze LockGraph AFIDL alongside PlanCore",
        ..template(
            ContractGroup::M1,
            "M1-PLAN-LOCKGRAPH",
            "Resolver LockGraph and LockGraphDigest",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.2", "P3 §C"],
            NormativeStatus::NormativeSemanticsOnly,
        )
    },
    ContractRecord {
        contract_id: "M1-RUN-MANIFEST",
        title: "RunManifest (per-Run admission root)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.4", "v6 §25.2", "SPEC §3.6"],
        normative_status: NormativeStatus::Missing,
        field_status: FieldStatus::SemanticDescriptionOnly,
        identity_status: IdentityStatus::SemanticDescriptionOnly,
        digest_status: DigestStatus::None,
        formal_digest_domain: Some("run-manifest"),
        compatibility_status: CompatibilityStatus::Missing,
        golden_status: GoldenStatus::NoOracle,
        blocking_reason: "run-manifest HashV1 domain registered but no RunManifest type or digest \
                          materialization exists; the eight v6 §24.4 root fields are prose only",
        approval_required: Approval::AfidlNumbering,
        next_action: "materialize RunManifest/RunAdmissionRecord AFIDL and digest over the frozen domain",
        ..template(
            ContractGroup::M1,
            "M1-RUN-MANIFEST",
            "RunManifest (per-Run admission root)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.4", "v6 §25.2", "SPEC §3.6"],
            NormativeStatus::Missing,
        )
    },
    ContractRecord {
        contract_id: "M1-EPOCH-MANIFEST",
        title: "ExecutionEpochManifest and ExecutionEpoch",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.4", "v6 §24.18", "P5 §B"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_durability::ExecutionEpoch",
            "af_durability::RunIdentity",
        ],
        tests: &["crates/af-durability/tests/fencing.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "ExecutionEpoch is an internal u64 newtype; the epoch manifest object and \
                          MigrationApplied activation schema are not materialized",
        approval_required: Approval::AfidlNumbering,
        next_action: "materialize ExecutionEpochManifest AFIDL; keep migration-only epoch transitions",
        ..template(
            ContractGroup::M1,
            "M1-EPOCH-MANIFEST",
            "ExecutionEpochManifest and ExecutionEpoch",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.4", "v6 §24.18", "P5 §B"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M1-SEMANTICS-PROFILE",
        title: "RuntimeSemanticsProfile",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.4", "P4 §B"],
        normative_status: NormativeStatus::ReferenceOnly,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_reference_interpreter::ReferenceProfile"],
        tests: &["crates/af-reference-interpreter/tests/reference_semantics.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "ReferenceProfile is the reference interpreter's test-only adapter, not a \
                          machine RuntimeSemanticsProfile; profile pinning AFIDL missing",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze the runtime semantics profile schema used by RunManifest",
        ..template(
            ContractGroup::M1,
            "M1-SEMANTICS-PROFILE",
            "RuntimeSemanticsProfile",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.4", "P4 §B"],
            NormativeStatus::ReferenceOnly,
        )
    },
    ContractRecord {
        contract_id: "M1-BINDING-SNAPSHOT",
        title: "Pinned BindingSnapshot",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.3", "P5 §H"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::PlanPin"],
        tests: &["crates/af-durability/tests/checkpoint_recovery.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "PlanPin is an internal triple (ir digest hex, semantics version, max \
                          attempts); the closed/minimal reachable binding closure of v6 §24.3 is \
                          not machine-defined and carries no HashV1 digest",
        approval_required: Approval::AfidlNumbering,
        next_action: "materialize BindingSnapshot AFIDL with the v6 §24.3 exclusion list",
        ..template(
            ContractGroup::M1,
            "M1-BINDING-SNAPSHOT",
            "Pinned BindingSnapshot",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.3", "P5 §H"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M1-RUN-ADMISSION",
        title: "Run admission and the RunStarted seq=1 rule",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.4", "v6 §24.5", "v6 §24.6", "P5 §D"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_durability::DurabilityStore",
            "af_durability::AcceptanceGate",
        ],
        tests: &[
            "crates/af-durability/tests/journal_gate.rs",
            "crates/af-durability/tests/fencing.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M2-RUN-STARTED", "M2-ACCEPTANCE-GATE"],
        blocking_reason: "initialize_run models seq=1 and the pre-owner rule in-process; the \
                          CanonicalStartRunRequest, StartRunIdempotencyKey and StartRequestDigest \
                          of v6 §24.4 are not materialized",
        approval_required: Approval::AfidlNumbering,
        next_action: "materialize the start-run request/idempotency AFIDL on top of the internal gate",
        ..template(
            ContractGroup::M1,
            "M1-RUN-ADMISSION",
            "Run admission and the RunStarted seq=1 rule",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.4", "v6 §24.5", "v6 §24.6", "P5 §D"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M1-PUBLISH-GATE",
        title: "PlanCore publishable() gate (three frozen blockers)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §25.8", "P3 §E", "P10 §4.M1"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::ConflictTracked,
        code_symbols: &["af_compiler::PlanCore", "af_compiler::PublishBlocker"],
        tests: &[
            "crates/af-compiler/tests/static_surface.rs",
            "crates/af-spec/tests/runtime_contracts.rs",
        ],
        golden_status: GoldenStatus::NoOracle,
        runtime_dependencies: &["M1-PLAN-CORE"],
        blocking_reason: "publishable() unconditionally returns the three blockers: \
                          runtime_obligation_template_idl_not_frozen, \
                          opcode_runtime_golden_draft_blocked (TODO-ARTIFACT-003), \
                          plan_core_wire_schema_not_frozen; P10 must not open this gate",
        approval_required: Approval::AfidlNumbering,
        next_action: "keep closed; each blocker closes through its own authorized artifact phase",
        ..template(
            ContractGroup::M1,
            "M1-PUBLISH-GATE",
            "PlanCore publishable() gate (three frozen blockers)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §25.8", "P3 §E", "P10 §4.M1"],
            NormativeStatus::InternalModel,
        )
    },
    // =================================================================== M2
    ContractRecord {
        contract_id: "M2-JOURNAL-ENVELOPE",
        title: "JournalEventEnvelope (15 fields; P11-audited)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.5", "v6 §24.5", "P5 §C", "P11 §6"],
        normative_status: NormativeStatus::InternalModel,
        schema_source: SchemaSource::NonNormativeDraft,
        schema_version: "draft@1",
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        formal_digest_domain: Some("journal-event-payload"),
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::JournalEventEnvelope"],
        tests: &[
            "crates/af-durability/tests/journal_gate.rs",
            "crates/af-durability/tests/crash_matrix.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M2-EVENT-ID", "M2-EVENT-KEY", "M2-JOURNAL-SEQ"],
        blocking_reason: "all 15 prose fields of v6 §22.5 are mirrored one-to-one by the internal \
                          struct (P11 §6 audit corrected the earlier 14-field prose defect); no AFIDL \
                          field numbers exist; payload/integrity/dedupe digests are bare internal \
                          SHA-256; journal-event-payload HashV1 domain is registered but unused",
        approval_required: Approval::AfidlNumbering,
        next_action: "author the journal envelope AFIDL and migrate internal encodings to HashV1",
        ..template(
            ContractGroup::M2,
            "M2-JOURNAL-ENVELOPE",
            "JournalEventEnvelope (15 fields; P11-audited)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.5", "v6 §24.5", "P5 §C", "P11 §6"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M2-EVENT-ID",
        title: "JournalEventId (committed record identity)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.5", "P5 §C"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::JournalEventEnvelope"],
        tests: &["crates/af-durability/tests/journal_gate.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "no JournalEventId type: event_id is a String field; derivation algorithm \
                          and wire form are not frozen",
        approval_required: Approval::AfidlNumbering,
        next_action: "define the event-id derivation as part of the envelope AFIDL",
        ..template(
            ContractGroup::M2,
            "M2-EVENT-ID",
            "JournalEventId (committed record identity)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.5", "P5 §C"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M2-EVENT-KEY",
        title: "JournalEventKey (semantic uniqueness/conflict slot)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.5", "v6 §24.5", "P5 §D"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::DedupeInput", "af_durability::KeyBinding"],
        tests: &[
            "crates/af-durability/tests/journal_gate.rs",
            "crates/af-interaction-runtime/tests/signal_await.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "event_key is a String and dedupe_digest an internal SHA-256; the key \
                          construction vocabulary is per-service (signal/, timer-fire/, ...) and \
                          not a frozen derivation",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze EventKey/DedupeInput derivation inside the journal AFIDL",
        ..template(
            ContractGroup::M2,
            "M2-EVENT-KEY",
            "JournalEventKey (semantic uniqueness/conflict slot)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.5", "v6 §24.5", "P5 §D"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M2-JOURNAL-SEQ",
        title: "JournalSeq (per-Run contiguous canonical order)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.5", "P5 §C"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::JournalState"],
        tests: &["crates/af-durability/tests/crash_matrix.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "no JournalSeq type: journal_seq is a u64 field; per-run (never global) \
                          ordering and continuity are enforced internally, wire encoding missing",
        approval_required: Approval::AfidlNumbering,
        next_action: "include the seq rules in the envelope AFIDL conformance vectors",
        ..template(
            ContractGroup::M2,
            "M2-JOURNAL-SEQ",
            "JournalSeq (per-Run contiguous canonical order)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.5", "P5 §C"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M2-RUN-STARTED",
        title: "RunStarted fixed at seq 1",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.5", "v6 §24.18", "P5 §D"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::JournalState"],
        tests: &[
            "crates/af-durability/tests/journal_gate.rs",
            "crates/af-durability/tests/fencing.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "the seq=1/pre-owner rule is enforced in-process; no independent golden \
                          journal fixture freezes the canonical bytes",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze a RunStarted golden vector with the envelope AFIDL",
        ..template(
            ContractGroup::M2,
            "M2-RUN-STARTED",
            "RunStarted fixed at seq 1",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.5", "v6 §24.18", "P5 §D"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M2-EVENT-PAYLOADS",
        title: "The 22 journal event payload variants",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.5", "v6 §24.5", "v6 §24.21", "P2 §C", "P4 §C"],
        normative_status: NormativeStatus::InternalModel,
        schema_source: SchemaSource::NonNormativeDraft,
        schema_version: "draft@1",
        field_status: FieldStatus::PartialMachineFields,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        formal_digest_domain: Some("journal-event-payload"),
        compatibility_status: CompatibilityStatus::ConflictTracked,
        code_symbols: &["af_reference_interpreter::EventPayload"],
        tests: &[
            "crates/af-durability/tests/crash_matrix.rs",
            "crates/af-interaction-runtime/tests/recovery_consistency.rs",
            "crates/af-spec/tests/opcode_sheets.rs",
        ],
        golden_status: GoldenStatus::DraftBlocked,
        runtime_dependencies: &["M2-EVENT-NAMING-MAP"],
        blocking_reason: "the 22-name family is frozen via af-spec and normative sheets, but payload \
                          field schemas are an internal enum with no AFIDL; runtime golden manifest \
                          is draft_blocked (TODO-ARTIFACT-003); unknown variants fail closed",
        approval_required: Approval::AfidlNumbering,
        next_action: "materialize one AFIDL per payload family and independent golden vectors",
        ..template(
            ContractGroup::M2,
            "M2-EVENT-PAYLOADS",
            "The 22 journal event payload variants",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.5", "v6 §24.5", "v6 §24.21", "P2 §C", "P4 §C"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M2-CANDIDATE",
        title: "ExternalSemanticCandidate and PendingFact ingress",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.5", "v6 §24.6", "P5 §D", "P9 §H"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_durability::ExternalSemanticCandidate",
            "af_durability::PendingFactStore",
        ],
        tests: &[
            "crates/af-durability/tests/journal_gate.rs",
            "crates/af-coordination-runtime/tests/dispatcher_ingress.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "candidates carry no EventId/Seq/logical time by construction, but the \
                          durable cross-region ingress wire schema is not materialized (P9 is \
                          single-process)",
        approval_required: Approval::DurableBackend,
        next_action: "define the durable ingress AFIDL when a storage backend is approved",
        ..template(
            ContractGroup::M2,
            "M2-CANDIDATE",
            "ExternalSemanticCandidate and PendingFact ingress",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.5", "v6 §24.6", "P5 §D", "P9 §H"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M2-ACCEPTANCE-GATE",
        title: "Canonical Acceptance Gate (head - processed ∈ {0,1})",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.5", "v6 §24.6", "P5 §D"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::NotApplicable,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::AcceptanceGate"],
        tests: &["crates/af-durability/tests/journal_gate.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M4-PROCESSED-SEQ"],
        blocking_reason: "the window predicate and closed-gate rejection are internal behavior; the \
                          durable gate lease concept is explicitly cancelled by v6 §24.18 and must \
                          not be reintroduced",
        approval_required: Approval::None,
        next_action: "carry the predicate into the journal AFIDL invariants section",
        ..template(
            ContractGroup::M2,
            "M2-ACCEPTANCE-GATE",
            "Canonical Acceptance Gate (head - processed ∈ {0,1})",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.5", "v6 §24.6", "P5 §D"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M2-DEDUPE",
        title: "EventKey dedupe/conflict digest",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.5", "v6 §24.5", "P5 §C"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::DedupeInput"],
        tests: &["crates/af-durability/tests/journal_gate.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "dedupe_digest is internal SHA-256 over (event_type, DedupeInput); same-key \
                          different-payload conflict fail-closed is implemented but has no frozen \
                          oracle bytes",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze the dedupe material as a HashV1 journal-event-payload construction",
        ..template(
            ContractGroup::M2,
            "M2-DEDUPE",
            "EventKey dedupe/conflict digest",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.5", "v6 §24.5", "P5 §C"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M2-EVENT-NAMING-MAP",
        title: "v6 §24.5 prose names vs the frozen 22-event machine family",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.5", "v6 §22.5", "P2 §C", "P4 §G"],
        normative_status: NormativeStatus::Conflicted,
        field_status: FieldStatus::PartialMachineFields,
        identity_status: IdentityStatus::SemanticDescriptionOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::ConflictTracked,
        code_symbols: &["af_spec::opcodes::JOURNAL_EVENT_FAMILY"],
        tests: &["crates/af-spec/tests/opcode_sheets.rs"],
        golden_status: GoldenStatus::DraftBlocked,
        blocking_reason: "KNOWN-CONFLICT-NAMING-1: prose PauseRequested/InvocationPreparationResolved/\
                          ChildExecutionStarted/ChildExecutionTerminal/ComputationRetryDecision map \
                          to the frozen machine names RunPauseRequested/InvocationPreparationOutcome/\
                          ChildStarted/ChildTerminal/RetryDecision; mapping only, no new event category",
        approval_required: Approval::NormativeRetrieval,
        next_action: "reconcile prose wording when the normative source revision is authorized; \
                      keep the frozen machine family authoritative",
        ..template(
            ContractGroup::M2,
            "M2-EVENT-NAMING-MAP",
            "v6 §24.5 prose names vs the frozen 22-event machine family",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.5", "v6 §22.5", "P2 §C", "P4 §G"],
            NormativeStatus::Conflicted,
        )
    },
    // =================================================================== M3
    ContractRecord {
        contract_id: "M3-SEMANTIC-STATE",
        title: "SemanticExecutionState (materialize(Plan, Baseline, Journal))",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.7", "v6 §24.7", "P4 §C", "P5 §F"],
        normative_status: NormativeStatus::ReferenceOnly,
        schema_source: SchemaSource::NonNormativeDraft,
        schema_version: "draft@0",
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::None,
        formal_digest_domain: Some("semantic-execution-state"),
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_reference_interpreter::ReferenceSemanticState"],
        tests: &[
            "crates/af-reference-interpreter/tests/reference_semantics.rs",
            "crates/af-durability/tests/cross_validation.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M3-STATE-DIGEST", "M3-STATE-SCHEMA-VERSION"],
        blocking_reason: "ReferenceSemanticState is explicitly reference-only and never a machine \
                          state authority; the SemanticExecutionState AFIDL is missing and the \
                          registered HashV1 domain is unused",
        approval_required: Approval::AfidlNumbering,
        next_action: "author the state AFIDL from the v6 §22.7 canonical-state content list",
        ..template(
            ContractGroup::M3,
            "M3-SEMANTIC-STATE",
            "SemanticExecutionState (materialize(Plan, Baseline, Journal))",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.7", "v6 §24.7", "P4 §C", "P5 §F"],
            NormativeStatus::ReferenceOnly,
        )
    },
    ContractRecord {
        contract_id: "M3-INSTANCE-STATE",
        title: "ComputationInstanceState and the 13 InstanceKind shapes",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.7", "v6 §24.8", "P4 §C"],
        normative_status: NormativeStatus::ReferenceOnly,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_reference_interpreter::ComputationInstanceState"],
        tests: &["crates/af-reference-interpreter/tests/invariant_groups.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "per-opcode durable state shapes are internal enums/structs; the normative \
                          sheets mark several machine fields blocked",
        approval_required: Approval::AfidlNumbering,
        next_action: "convert the opcode sheet durable_state_shape sections into AFIDL records",
        ..template(
            ContractGroup::M3,
            "M3-INSTANCE-STATE",
            "ComputationInstanceState and the 13 InstanceKind shapes",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.7", "v6 §24.8", "P4 §C"],
            NormativeStatus::ReferenceOnly,
        )
    },
    ContractRecord {
        contract_id: "M3-SCOPE-TREE",
        title: "Scope tree ownership (acyclic, no detached child)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.7", "v6 §25.7", "P4 §E"],
        normative_status: NormativeStatus::ReferenceOnly,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_reference_interpreter::OccurrencePath"],
        tests: &["crates/af-reference-interpreter/tests/invariant_groups.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "scope acyclicity and parent/owning-scope links are reference invariants; \
                          owning_scope_id wire field not frozen",
        approval_required: Approval::AfidlNumbering,
        next_action: "include scope-link fields in the state AFIDL",
        ..template(
            ContractGroup::M3,
            "M3-SCOPE-TREE",
            "Scope tree ownership (acyclic, no detached child)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.7", "v6 §25.7", "P4 §E"],
            NormativeStatus::ReferenceOnly,
        )
    },
    ContractRecord {
        contract_id: "M3-OCCURRENCE-IDENTITY",
        title: "ComputationInstanceId / occurrence identity",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.3", "v6 §22.7", "P1 §2", "P4 §B"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_reference_interpreter::ComputationOccurrence"],
        tests: &["crates/af-core/tests/identity_categories.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "deterministic string keys (op{id}:{path}) classify as RuntimeOccurrence but \
                          the identity derivation has no frozen wire representation",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze occurrence id derivation rules in the state AFIDL",
        ..template(
            ContractGroup::M3,
            "M3-OCCURRENCE-IDENTITY",
            "ComputationInstanceId / occurrence identity",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.3", "v6 §22.7", "P1 §2", "P4 §B"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M3-LIFECYCLE-LATCH",
        title: "Lifecycle phases and the forward-outcome completion latch",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.21", "P4 §D"],
        normative_status: NormativeStatus::ReferenceOnly,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_reference_interpreter::LifecyclePhase"],
        tests: &["crates/af-reference-interpreter/tests/invariant_groups.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "latched forward outcome ≠ lifecycle terminal is enforced in reference code \
                          only; terminal vocabulary wire encoding missing",
        approval_required: Approval::AfidlNumbering,
        next_action: "encode lifecycle/latch states in the state AFIDL",
        ..template(
            ContractGroup::M3,
            "M3-LIFECYCLE-LATCH",
            "Lifecycle phases and the forward-outcome completion latch",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.21", "P4 §D"],
            NormativeStatus::ReferenceOnly,
        )
    },
    ContractRecord {
        contract_id: "M3-INVOCATION-ATTEMPT",
        title: "Invocation/Attempt logical states and ordinals",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.9", "v6 §24.9", "P6 §B"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_reference_interpreter::InvocationState",
            "af_worker_protocol::AttemptController",
        ],
        tests: &[
            "crates/af-worker-protocol/tests/conformance.rs",
            "crates/af-worker-protocol/tests/replacement_recovery.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "phase enums and contiguous ordinals are internal models; attempt/invocation \
                          wire schema and cross-run identity bytes missing",
        approval_required: Approval::AfidlNumbering,
        next_action: "materialize invocation/attempt AFIDL alongside the worker protocol",
        ..template(
            ContractGroup::M3,
            "M3-INVOCATION-ATTEMPT",
            "Invocation/Attempt logical states and ordinals",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.9", "v6 §24.9", "P6 §B"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M3-WAIT-TIMER-CHILD",
        title: "Wait / Timer / Child durable state shapes",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.9", "P4 §C", "P7 §E"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_reference_interpreter::AwaitState",
            "af_reference_interpreter::TimeoutState",
            "af_reference_interpreter::CallSubflowState",
        ],
        tests: &["crates/af-interaction-runtime/tests/timer_virtual.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "AwaitState/TimeoutState/CallSubflowState are reference-internal; timer and \
                          child service state in P7 is simulated, not durable",
        approval_required: Approval::DurableBackend,
        next_action: "freeze state shapes and service durability once a backend exists",
        ..template(
            ContractGroup::M3,
            "M3-WAIT-TIMER-CHILD",
            "Wait / Timer / Child durable state shapes",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.9", "P4 §C", "P7 §E"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M3-MAILBOX",
        title: "Signal mailbox (single-consumption, journal order)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §3.5", "v6 §24.9", "P7 §D"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_reference_interpreter::MailboxSignal",
            "af_interaction_runtime::MailboxView",
        ],
        tests: &["crates/af-interaction-runtime/tests/signal_await.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "mailbox is reconstructable from journal facts but has no independent wire \
                          schema; cross-epoch correlation rules remain blocked",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze the SignalAccepted payload and correlation derivation",
        ..template(
            ContractGroup::M3,
            "M3-MAILBOX",
            "Signal mailbox (single-consumption, journal order)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §3.5", "v6 §24.9", "P7 §D"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M3-COMPENSATION-RECOVERY",
        title: "Compensation and recovery state",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.10", "v6 §24.21", "P4 §C", "P8 §L"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_reference_interpreter::CompensationState",
            "af_reference_interpreter::EffectReceiptState",
        ],
        tests: &["crates/af-effect-runtime/tests/compensation_budget.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "compensation ledger and UNKNOWN blocking are internal; recovery outcome \
                          golden vectors do not exist",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze recovery-state fields with the effect receipt AFIDL",
        ..template(
            ContractGroup::M3,
            "M3-COMPENSATION-RECOVERY",
            "Compensation and recovery state",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.10", "v6 §24.21", "P4 §C", "P8 §L"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M3-DECISION-RECORD",
        title: "Internal Decision Record (the closed five)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.8", "v6 §24.6", "v6 §24.21", "P5 §E"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::ConflictTracked,
        code_symbols: &["af_reference_interpreter::RecordedDecision"],
        tests: &[
            "crates/af-reference-interpreter/tests/reference_semantics.rs",
            "crates/af-durability/tests/append_turn.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "the five concepts are frozen and live/replay exact-compare is implemented, \
                          but decision record wire fields and the RetryDecision naming asymmetry are \
                          only machine-tracked via the normative sheets",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze the five decision payloads inside the journal AFIDL",
        ..template(
            ContractGroup::M3,
            "M3-DECISION-RECORD",
            "Internal Decision Record (the closed five)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.8", "v6 §24.6", "v6 §24.21", "P5 §E"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M3-STATE-DIGEST",
        title: "StateDigest",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.7", "v6 §24.19", "v6 §25.8", "P5 §G"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        formal_digest_domain: Some("semantic-execution-state"),
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::SemanticStateProjection"],
        tests: &["crates/af-durability/tests/checkpoint_recovery.rs"],
        golden_status: GoldenStatus::NoOracle,
        blocking_reason: "the typed projection digest is bare internal SHA-256 over a draft text \
                          encoding and must not be presented as the formal StateDigest; the \
                          semantic-execution-state domain is registered but unused",
        approval_required: Approval::AfidlNumbering,
        next_action: "define the canonical state bytes and compute HashV1 over the registered domain",
        ..template(
            ContractGroup::M3,
            "M3-STATE-DIGEST",
            "StateDigest",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.7", "v6 §24.19", "v6 §25.8", "P5 §G"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M3-STATE-SCHEMA-VERSION",
        title: "SemanticExecutionState schema versioning",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.19", "P5 §H"],
        normative_status: NormativeStatus::InternalModel,
        schema_source: SchemaSource::NonNormativeDraft,
        schema_version: "agentflow.internal.semantic-execution-state-model/0-draft",
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::NotApplicable,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::CheckpointStateSnapshot"],
        tests: &["crates/af-durability/tests/checkpoint_recovery.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "the state schema identity is an explicit /0-draft internal constant; unknown \
                          versions fall back (cache miss) while unknown journal variants fail closed",
        approval_required: Approval::AfidlNumbering,
        next_action: "allocate the formal state schema family and version policy",
        ..template(
            ContractGroup::M3,
            "M3-STATE-SCHEMA-VERSION",
            "SemanticExecutionState schema versioning",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.19", "P5 §H"],
            NormativeStatus::InternalModel,
        )
    },
    // =================================================================== M4
    ContractRecord {
        contract_id: "M4-TURN-ID",
        title: "TurnId",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.6", "P5 §E"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::TurnKey"],
        tests: &["crates/af-durability/tests/append_turn.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "no TurnId type: TurnKey is an internal (run, epoch, turn_no) triple; the \
                          wire identity and label derivation are not frozen",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze TurnId in the append-turn AFIDL",
        ..template(
            ContractGroup::M4,
            "M4-TURN-ID",
            "TurnId",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.6", "P5 §E"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-TURN-COMMIT-DIGEST",
        title: "TurnCommitDigest",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.6", "P5 §E"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::TurnCommitDigest"],
        tests: &["crates/af-durability/tests/append_turn.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "the five-part turn material is hashed with bare internal SHA-256; no HashV1 \
                          domain, no canonical-byte oracle, no independent golden",
        approval_required: Approval::AfidlNumbering,
        next_action: "register/freeze the turn commit material and migrate to a formal digest construction",
        ..template(
            ContractGroup::M4,
            "M4-TURN-COMMIT-DIGEST",
            "TurnCommitDigest",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.6", "P5 §E"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-APPEND-TURN",
        title: "AppendTurn five-component atomic commit",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.8", "v6 §24.6", "P5 §E"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_durability::TurnProposal",
            "af_durability::CommittedTurn",
            "af_durability::DurabilityStore",
        ],
        tests: &[
            "crates/af-durability/tests/append_turn.rs",
            "crates/af-durability/tests/crash_matrix.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &[
            "M4-TURN-ID",
            "M4-TURN-COMMIT-DIGEST",
            "M4-PROCESSED-SEQ",
            "M4-TURN-DECISIONS",
            "M4-OUTBOX-ENTRY",
        ],
        blocking_reason: "the v6 §24.6 five-tuple atomicity (decisions, state pointer, processed seq, \
                          outbox, TurnCommitDigest) is modeled in-process via clone-and-swap; durable \
                          transaction bytes and the wire turn envelope are missing",
        approval_required: Approval::DurableBackend,
        next_action: "map the five components one-to-one onto the future durable transaction schema",
        ..template(
            ContractGroup::M4,
            "M4-APPEND-TURN",
            "AppendTurn five-component atomic commit",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.8", "v6 §24.6", "P5 §E"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-PROCESSED-SEQ",
        title: "Processed journal seq and the journal-derived state pointer",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.6", "v6 §24.7", "P5 §E"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::NotApplicable,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_reference_interpreter::ReferenceSemanticState"],
        tests: &["crates/af-durability/tests/append_turn.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "head/processed pointers are internal u64 fields; the rule that the state \
                          pointer is a committed derivative of the journal is enforced only in-process",
        approval_required: Approval::AfidlNumbering,
        next_action: "include pointer fields in the turn/state AFIDL",
        ..template(
            ContractGroup::M4,
            "M4-PROCESSED-SEQ",
            "Processed journal seq and the journal-derived state pointer",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.6", "v6 §24.7", "P5 §E"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-TURN-DECISIONS",
        title: "In-turn internal decision events",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.6", "P5 §E"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::TurnProposal"],
        tests: &["crates/af-durability/tests/append_turn.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M3-DECISION-RECORD"],
        blocking_reason: "turn decisions are restricted to the frozen five payloads; decision journal \
                          bytes are internal and have no golden oracle",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze decision payloads with the journal AFIDL",
        ..template(
            ContractGroup::M4,
            "M4-TURN-DECISIONS",
            "In-turn internal decision events",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.6", "P5 §E"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-COMMAND-ENVELOPE",
        title: "RuntimeCommandEnvelope (10 prose fields) and the 11 commands",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.6", "v6 §24.10", "P5 §I"],
        normative_status: NormativeStatus::InternalModel,
        schema_source: SchemaSource::NonNormativeDraft,
        schema_version: "draft@1",
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        formal_digest_domain: Some("runtime-command-payload"),
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_reference_interpreter::CommandPayload"],
        tests: &[
            "crates/af-durability/tests/outbox_tests.rs",
            "crates/af-spec/tests/opcode_sheets.rs",
        ],
        golden_status: GoldenStatus::DraftBlocked,
        blocking_reason: "the 11-command family is frozen but the v6 §22.6 envelope is mirrored only \
                          by an internal enum; payload digests are internal SHA-256 and the registered \
                          runtime-command-payload domain is unused; unknown commands fail closed",
        approval_required: Approval::AfidlNumbering,
        next_action: "materialize the command envelope AFIDL and golden vectors",
        ..template(
            ContractGroup::M4,
            "M4-COMMAND-ENVELOPE",
            "RuntimeCommandEnvelope (10 prose fields) and the 11 commands",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.6", "v6 §24.10", "P5 §I"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-COMMAND-ID",
        title: "CommandId (logical action identity)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.6", "v6 §24.10", "P5 §I", "P9 §H"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::CommandId"],
        tests: &[
            "crates/af-durability/tests/outbox_tests.rs",
            "crates/af-coordination-runtime/tests/dispatcher_ingress.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "derive material (command-id\\x1f run/epoch/slot) is internal SHA-256 and \
                          excludes region/dispatcher/delivery by construction; no frozen derivation bytes",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze CommandId derivation in the command AFIDL",
        ..template(
            ContractGroup::M4,
            "M4-COMMAND-ID",
            "CommandId (logical action identity)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.6", "v6 §24.10", "P5 §I", "P9 §H"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-SLOT-KEY",
        title: "CommandSlotKey",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.6", "v6 §24.10", "P5 §I"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::CommandSlotKey"],
        tests: &["crates/af-durability/tests/outbox_tests.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "slot key is an internal String; slot allocation vocabulary and wire form \
                          are not frozen",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze slot-key construction with the command envelope",
        ..template(
            ContractGroup::M4,
            "M4-SLOT-KEY",
            "CommandSlotKey",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.6", "v6 §24.10", "P5 §I"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-OUTBOX-ENTRY",
        title: "Transactional Outbox entries and state machine",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §22.6", "v6 §24.10", "P5 §I"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::OutboxEntry", "af_durability::OutboxState"],
        tests: &["crates/af-durability/tests/outbox_tests.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M4-DELIVERY", "M4-HANDLER"],
        blocking_reason: "outbox states/ACK FSM are internal and only created inside committed turns; \
                          the durable outbox storage schema is missing",
        approval_required: Approval::DurableBackend,
        next_action: "materialize the durable outbox schema with the storage backend",
        ..template(
            ContractGroup::M4,
            "M4-OUTBOX-ENTRY",
            "Transactional Outbox entries and state machine",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §22.6", "v6 §24.10", "P5 §I"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-DELIVERY",
        title: "DeliveryId and delivery records (many-to-one)",
        plane: AuthorityPlane::CoordinationAuthority,
        source_sections: &["v6 §22.6", "v6 §24.10", "P5 §I", "P9 §G"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::DeliveryId", "af_durability::Delivery"],
        tests: &["crates/af-durability/tests/outbox_tests.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "delivery ids are internal u64; the physical delivery envelope/wire schema \
                          and transport observability are not materialized",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze delivery envelope when the dispatcher protocol is authored",
        ..template(
            ContractGroup::M4,
            "M4-DELIVERY",
            "DeliveryId and delivery records (many-to-one)",
            AuthorityPlane::CoordinationAuthority,
            &["v6 §22.6", "v6 §24.10", "P5 §I", "P9 §G"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-DISPATCH-FENCE",
        title: "CommandDispatchGeneration / CommandDispatchFence",
        plane: AuthorityPlane::CoordinationAuthority,
        source_sections: &["v6 §24.18", "P5 §I", "P9 §G"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::CommandDispatchGeneration"],
        tests: &["crates/af-coordination-runtime/tests/dispatcher_ingress.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "generation newtype exists; the normative CommandDispatchFence wire schema \
                          named by v6 §25.2 is not materialized and the P9 fencing model is \
                          single-process only",
        approval_required: Approval::DurableBackend,
        next_action: "author the dispatch fence protocol with the distributed profile work",
        ..template(
            ContractGroup::M4,
            "M4-DISPATCH-FENCE",
            "CommandDispatchGeneration / CommandDispatchFence",
            AuthorityPlane::CoordinationAuthority,
            &["v6 §24.18", "P5 §I", "P9 §G"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M4-HANDLER",
        title: "Handler durable acceptance and cancel tombstones",
        plane: AuthorityPlane::CoordinationAuthority,
        source_sections: &["v6 §22.6", "v6 §24.11", "P5 §I", "P6 §C"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_durability::SimulatedHandler",
            "af_durability::HandlerTargetState",
        ],
        tests: &[
            "crates/af-durability/tests/outbox_tests.rs",
            "crates/af-worker-protocol/tests/cancellation_outcome.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "the handler is explicitly simulated; durable-before-ACK behavior and the five \
                          start/cancel pairs are internal models, not a production handler protocol",
        approval_required: Approval::DurableBackend,
        next_action: "define the handler acceptance AFIDL for real transports",
        ..template(
            ContractGroup::M4,
            "M4-HANDLER",
            "Handler durable acceptance and cancel tombstones",
            AuthorityPlane::CoordinationAuthority,
            &["v6 §22.6", "v6 §24.11", "P5 §I", "P6 §C"],
            NormativeStatus::InternalModel,
        )
    },
    // =================================================================== M5
    ContractRecord {
        contract_id: "M5-CHECKPOINT",
        title: "CheckpointStateSnapshot (replay cache, never authority)",
        plane: AuthorityPlane::CanonicalWorkflowTruth,
        source_sections: &["v6 §24.19", "v6 §25.5", "P5 §H"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_durability::CheckpointStateSnapshot",
            "af_durability::JournalAnchor",
        ],
        tests: &["crates/af-durability/tests/checkpoint_recovery.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M3-STATE-SCHEMA-VERSION", "M3-STATE-DIGEST"],
        blocking_reason: "snapshots validate against plan pin and journal anchor internally; the v6 \
                          §24.19 field set (durable refs, strong object closure) is not machine-frozen; \
                          unknown versions cache-miss, unknown journal variants fail closed",
        approval_required: Approval::DurableBackend,
        next_action: "freeze the checkpoint AFIDL when durable storage exists; keep authority order",
        ..template(
            ContractGroup::M5,
            "M5-CHECKPOINT",
            "CheckpointStateSnapshot (replay cache, never authority)",
            AuthorityPlane::CanonicalWorkflowTruth,
            &["v6 §24.19", "v6 §25.5", "P5 §H"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M5-WRITER-FENCE",
        title: "JournalWriterFence",
        plane: AuthorityPlane::CoordinationAuthority,
        source_sections: &["v6 §24.18", "P5 §B", "P9 §F"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_durability::JournalWriterFence"],
        tests: &[
            "crates/af-durability/tests/fencing.rs",
            "crates/af-coordination-runtime/tests/ownership_fencing.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M5-OWNER-GENERATION"],
        blocking_reason: "fence validation and STALE_OWNER are in-process CAS semantics; the cross-\
                          process wire fence schema is not materialized",
        approval_required: Approval::DurableBackend,
        next_action: "author the writer-fence protocol for the distributed profile",
        ..template(
            ContractGroup::M5,
            "M5-WRITER-FENCE",
            "JournalWriterFence",
            AuthorityPlane::CoordinationAuthority,
            &["v6 §24.18", "P5 §B", "P9 §F"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M5-OWNER-GENERATION",
        title: "RunOwnershipRecord and RunOwnerGeneration",
        plane: AuthorityPlane::CoordinationAuthority,
        source_sections: &["v6 §24.18", "P5 §B", "P9 §F"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_durability::RunOwnershipRecord",
            "af_durability::RunOwnerGeneration",
        ],
        tests: &["crates/af-coordination-runtime/tests/ownership_fencing.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "monotonic non-reused generations are proven over clone-and-swap CAS; no \
                          durable ownership record schema or cross-process linearization guarantee",
        approval_required: Approval::DurableBackend,
        next_action: "materialize durable ownership storage behind the same CAS semantics",
        ..template(
            ContractGroup::M5,
            "M5-OWNER-GENERATION",
            "RunOwnershipRecord and RunOwnerGeneration",
            AuthorityPlane::CoordinationAuthority,
            &["v6 §24.18", "P5 §B", "P9 §F"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M5-OWNERSHIP-LEASE",
        title: "RunOwnershipLease (coordination-only, not distributed)",
        plane: AuthorityPlane::CoordinationAuthority,
        source_sections: &["v6 §24.18", "v6 §25.2", "P9 §F"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &["af_coordination_runtime::RunOwnershipLease"],
        tests: &["crates/af-coordination-runtime/tests/ownership_fencing.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M5-OWNER-GENERATION", "M5-WRITER-FENCE"],
        blocking_reason: "the P9 lease is a single-process virtual-tick model; it must never be claimed \
                          as the normative distributed RunOwnershipLease (no RPO=0, no real replication)",
        approval_required: Approval::DurableBackend,
        next_action: "implement the distributed lease service under distributed-runtime@1 scope",
        ..template(
            ContractGroup::M5,
            "M5-OWNERSHIP-LEASE",
            "RunOwnershipLease (coordination-only, not distributed)",
            AuthorityPlane::CoordinationAuthority,
            &["v6 §24.18", "v6 §25.2", "P9 §F"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M5-ATTEMPT-LEASE",
        title: "AttemptExecutionLease and the Started Barrier",
        plane: AuthorityPlane::CoordinationAuthority,
        source_sections: &["v6 §22.9", "v6 §24.12", "P6 §E"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_worker_protocol::AttemptExecutionLease",
            "af_worker_protocol::StartPermit",
        ],
        tests: &["crates/af-worker-protocol/tests/started_barrier.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "leases/permits are internal fakes over simulated workers; the worker wire \
                          protocol and permit schema are not materialized",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze the worker protocol AFIDL including permit/lease envelopes",
        ..template(
            ContractGroup::M5,
            "M5-ATTEMPT-LEASE",
            "AttemptExecutionLease and the Started Barrier",
            AuthorityPlane::CoordinationAuthority,
            &["v6 §22.9", "v6 §24.12", "P6 §E"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M5-EFFECT-RECEIPT",
        title: "EffectReceipt and the immutable receipt ledger",
        plane: AuthorityPlane::ExternalRealityEvidence,
        source_sections: &["v6 §22.10", "v6 §24.13", "v6 §25.6", "P8 §H"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_effect_runtime::EffectReceipt",
            "af_effect_runtime::ReceiptLedger",
        ],
        tests: &["crates/af-effect-runtime/tests/receipt_recovery.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "receipts/quarantine are in-process evidence models; the receipt AFIDL and \
                          cross-service evidence chain are missing",
        approval_required: Approval::AfidlNumbering,
        next_action: "materialize the effect receipt AFIDL in the secure-runtime scope",
        ..template(
            ContractGroup::M5,
            "M5-EFFECT-RECEIPT",
            "EffectReceipt and the immutable receipt ledger",
            AuthorityPlane::ExternalRealityEvidence,
            &["v6 §22.10", "v6 §24.13", "v6 §25.6", "P8 §H"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M5-DISPATCH-RECORD",
        title: "ProviderDispatchRecord (committed-before-call)",
        plane: AuthorityPlane::ExternalRealityEvidence,
        source_sections: &["v6 §22.10", "v6 §24.13", "P8 §G"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::InternalSha256Only,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_effect_runtime::ProviderDispatchRecord",
            "af_effect_runtime::DispatchLog",
        ],
        tests: &["crates/af-effect-runtime/tests/adapter_gate.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        runtime_dependencies: &["M5-EFFECT-RECEIPT"],
        blocking_reason: "record-before-call is an in-process transaction model, explicitly not a \
                          durable guarantee; dispatch record wire schema missing",
        approval_required: Approval::DurableBackend,
        next_action: "bind the dispatch log to durable storage before any real provider connection",
        ..template(
            ContractGroup::M5,
            "M5-DISPATCH-RECORD",
            "ProviderDispatchRecord (committed-before-call)",
            AuthorityPlane::ExternalRealityEvidence,
            &["v6 §22.10", "v6 §24.13", "P8 §G"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M5-OBLIGATION",
        title: "RuntimeObligation and the obligation store",
        plane: AuthorityPlane::SecurityAuthority,
        source_sections: &["v6 §22.14", "v6 §24.16", "P3 §E", "P8 §E"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::ConflictTracked,
        code_symbols: &[
            "af_effect_runtime::ObligationStore",
            "af_effect_runtime::Obligation",
        ],
        tests: &["crates/af-effect-runtime/tests/policy_obligation.rs"],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "obligation lifecycle is internal; the compiler RuntimeObligationTemplate AFIDL \
                          is itself a frozen PlanCore publish blocker \
                          (runtime_obligation_template_idl_not_frozen)",
        approval_required: Approval::AfidlNumbering,
        next_action: "freeze obligation template + runtime obligation schemas together",
        ..template(
            ContractGroup::M5,
            "M5-OBLIGATION",
            "RuntimeObligation and the obligation store",
            AuthorityPlane::SecurityAuthority,
            &["v6 §22.14", "v6 §24.16", "P3 §E", "P8 §E"],
            NormativeStatus::InternalModel,
        )
    },
    ContractRecord {
        contract_id: "M5-RECONCILE-UNKNOWN",
        title: "Reconciliation and UNKNOWN effect handling",
        plane: AuthorityPlane::ExternalRealityEvidence,
        source_sections: &["v6 §22.10", "v6 §24.13", "P8 §I", "P9 §G"],
        normative_status: NormativeStatus::InternalModel,
        field_status: FieldStatus::InternalEncodingOnly,
        identity_status: IdentityStatus::InternalNewtypeOnly,
        digest_status: DigestStatus::NotApplicable,
        compatibility_status: CompatibilityStatus::InternalOnlyNoWire,
        code_symbols: &[
            "af_effect_runtime::RecoveryCapsule",
            "af_effect_runtime::RetryDecision",
        ],
        tests: &[
            "crates/af-effect-runtime/tests/receipt_recovery.rs",
            "crates/af-coordination-runtime/tests/e2e_coordination.rs",
        ],
        golden_status: GoldenStatus::InternalExpectationsOnly,
        blocking_reason: "UNKNOWN ≠ NOT_APPLIED and blind-retry blocking are model behavior; recovery \
                          outcome golden vectors and real provider reconciliation are missing",
        approval_required: Approval::DurableBackend,
        next_action: "freeze reconciliation intent/result AFIDL and recovery oracle vectors",
        ..template(
            ContractGroup::M5,
            "M5-RECONCILE-UNKNOWN",
            "Reconciliation and UNKNOWN effect handling",
            AuthorityPlane::ExternalRealityEvidence,
            &["v6 §22.10", "v6 §24.13", "P8 §I", "P9 §G"],
            NormativeStatus::InternalModel,
        )
    },
];

// ---------------------------------------------------------------------------
// Closed-vocabulary bindings (drift guards)
// ---------------------------------------------------------------------------

/// Which frozen closed vocabulary a contract owns. The validator asserts the
/// member list is byte-identical to the corresponding `af-spec` constant, so
/// the 13/22/11/5 sets cannot drift in either direction.
#[derive(Debug, Clone, Copy)]
pub struct VocabularyBinding {
    /// Owning contract id.
    pub contract_id: &'static str,
    /// Vocabulary kind.
    pub kind: VocabularyKind,
    /// Members, which must equal the frozen constant.
    pub members: &'static [&'static str],
}

/// The four frozen runtime vocabularies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum VocabularyKind {
    /// 13 kernel opcodes.
    Opcode,
    /// 22 journal events.
    JournalEvent,
    /// 11 runtime commands.
    RuntimeCommand,
    /// 5 internal decisions.
    InternalDecision,
}

impl VocabularyKind {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            VocabularyKind::Opcode => "OPCODE_13",
            VocabularyKind::JournalEvent => "JOURNAL_EVENT_22",
            VocabularyKind::RuntimeCommand => "RUNTIME_COMMAND_11",
            VocabularyKind::InternalDecision => "INTERNAL_DECISION_5",
        }
    }
}

/// Frozen vocabulary ownership. One owner per vocabulary, exact equality.
pub const VOCABULARY_BINDINGS: &[VocabularyBinding] = &[
    VocabularyBinding {
        contract_id: "M3-INSTANCE-STATE",
        kind: VocabularyKind::Opcode,
        members: &crate::opcodes::FROZEN_OPCODES,
    },
    VocabularyBinding {
        contract_id: "M2-EVENT-PAYLOADS",
        kind: VocabularyKind::JournalEvent,
        members: &crate::opcodes::JOURNAL_EVENT_FAMILY,
    },
    VocabularyBinding {
        contract_id: "M4-COMMAND-ENVELOPE",
        kind: VocabularyKind::RuntimeCommand,
        members: &crate::opcodes::RUNTIME_COMMANDS,
    },
    VocabularyBinding {
        contract_id: "M3-DECISION-RECORD",
        kind: VocabularyKind::InternalDecision,
        members: &crate::opcodes::INTERNAL_DECISIONS,
    },
];

// ---------------------------------------------------------------------------
// Invariant chains (P10 task §6.2)
// ---------------------------------------------------------------------------

/// A machine-traced invariant chain across contracts. Every link must resolve
/// to an inventory contract id and every evidence test must exist on disk.
#[derive(Debug, Clone, Copy)]
pub struct InvariantChain {
    /// Chain id, e.g. `IC-1`.
    pub chain_id: &'static str,
    /// The normative statement being traced.
    pub statement: &'static str,
    /// Contract ids in flow order.
    pub links: &'static [&'static str],
    /// Repo-relative evidence tests.
    pub evidence_tests: &'static [&'static str],
}

/// The six §6.2 chains.
pub const INVARIANT_CHAINS: &[InvariantChain] = &[
    InvariantChain {
        chain_id: "IC-1",
        statement: "Journal -> Reducer -> State -> Command",
        links: &[
            "M2-JOURNAL-ENVELOPE",
            "M3-SEMANTIC-STATE",
            "M4-APPEND-TURN",
            "M4-OUTBOX-ENTRY",
        ],
        evidence_tests: &[
            "crates/af-durability/tests/cross_validation.rs",
            "crates/af-durability/tests/append_turn.rs",
        ],
    },
    InvariantChain {
        chain_id: "IC-2",
        statement: "Command -> Handler -> Candidate -> Journal",
        links: &[
            "M4-OUTBOX-ENTRY",
            "M4-HANDLER",
            "M2-CANDIDATE",
            "M2-ACCEPTANCE-GATE",
        ],
        evidence_tests: &[
            "crates/af-durability/tests/outbox_tests.rs",
            "crates/af-durability/tests/journal_gate.rs",
        ],
    },
    InvariantChain {
        chain_id: "IC-3",
        statement: "Started Fact -> StartPermit -> effect-capable execution",
        links: &[
            "M2-EVENT-PAYLOADS",
            "M5-ATTEMPT-LEASE",
            "M5-DISPATCH-RECORD",
        ],
        evidence_tests: &["crates/af-worker-protocol/tests/started_barrier.rs"],
    },
    InvariantChain {
        chain_id: "IC-4",
        statement: "Intent -> Grant -> Dispatch -> Receipt",
        links: &[
            "M5-DISPATCH-RECORD",
            "M5-EFFECT-RECEIPT",
            "M5-RECONCILE-UNKNOWN",
        ],
        evidence_tests: &[
            "crates/af-effect-runtime/tests/adapter_gate.rs",
            "crates/af-effect-runtime/tests/e2e_security.rs",
        ],
    },
    InvariantChain {
        chain_id: "IC-5",
        statement: "Owner Generation -> Writer Fence -> Canonical Commit",
        links: &["M5-OWNER-GENERATION", "M5-WRITER-FENCE", "M4-APPEND-TURN"],
        evidence_tests: &[
            "crates/af-durability/tests/fencing.rs",
            "crates/af-coordination-runtime/tests/ownership_fencing.rs",
        ],
    },
    InvariantChain {
        chain_id: "IC-6",
        statement: "Checkpoint is a replay cache, never canonical authority",
        links: &["M5-CHECKPOINT", "M3-SEMANTIC-STATE", "M2-JOURNAL-ENVELOPE"],
        evidence_tests: &["crates/af-durability/tests/checkpoint_recovery.rs"],
    },
];

// ---------------------------------------------------------------------------
// Explicit conflicts (never silently resolved)
// ---------------------------------------------------------------------------

/// Conflict status vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictStatus {
    /// Hard block; an authorized rematerialization is required.
    Blocked,
    /// Tracked naming/mapping resolution; no new machine category introduced.
    Mapped,
}

impl ConflictStatus {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            ConflictStatus::Blocked => "BLOCKED",
            ConflictStatus::Mapped => "MAPPED",
        }
    }
}

/// A known normative/compatibility conflict that must stay explicit.
#[derive(Debug, Clone, Copy)]
pub struct KnownConflict {
    /// Conflict id, e.g. `C-4`.
    pub conflict_id: &'static str,
    /// Status.
    pub status: ConflictStatus,
    /// One-line description.
    pub description: &'static str,
    /// Authorization required to close it.
    pub approval_required: Approval,
}

/// The frozen open-conflict register.
pub const KNOWN_CONFLICTS: &[KnownConflict] = &[
    KnownConflict {
        conflict_id: "C-4",
        status: ConflictStatus::Blocked,
        description: "OPCODE rule area / AF-OPCODE-* / agentflow.kernel.opcode-sheets@1 \
                      registration is blocked by the pinned Analysis8 staging snapshot and the \
                      portable-root-export golden embedding the old registry digest",
        approval_required: Approval::StagingRematerialization,
    },
    KnownConflict {
        conflict_id: "NAMING-1",
        status: ConflictStatus::Mapped,
        description: "v6 §24.5 prose event names differ from the frozen 22-event machine family; \
                      the normative-sheet mapping is authoritative and no sixth/new event is added",
        approval_required: Approval::NormativeRetrieval,
    },
];

// ---------------------------------------------------------------------------
// Oracle gap matrix (P10 task §8.1)
// ---------------------------------------------------------------------------

/// Oracle status for a missing expected artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OracleStatus {
    /// Independent frozen oracle exists.
    Frozen,
    /// In-process expectations only.
    InternalOnly,
    /// Blocked: no independent oracle can exist yet.
    Blocked,
}

impl OracleStatus {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            OracleStatus::Frozen => "FROZEN",
            OracleStatus::InternalOnly => "INTERNAL_ONLY",
            OracleStatus::Blocked => "BLOCKED",
        }
    }
}

/// One row of the oracle gap matrix.
#[derive(Debug, Clone, Copy)]
pub struct OracleGap {
    /// What kind of expected artifact is missing.
    pub expected_artifact: &'static str,
    /// Contract most affected.
    pub contract_id: &'static str,
    /// Current oracle status.
    pub status: OracleStatus,
    /// Why the oracle cannot be frozen yet.
    pub reason: &'static str,
}

/// The nine §8.1 oracle families for the runtime core.
pub const ORACLE_GAPS: &[OracleGap] = &[
    OracleGap {
        expected_artifact: "Expected ACE1 bytes for runtime wire objects",
        contract_id: "M2-JOURNAL-ENVELOPE",
        status: OracleStatus::Blocked,
        reason: "no runtime AFIDL exists; ACE1 golden exists only for the frozen static schemas",
    },
    OracleGap {
        expected_artifact: "Expected canonical digests (journal/turn/state)",
        contract_id: "M3-STATE-DIGEST",
        status: OracleStatus::Blocked,
        reason: "internal SHA-256 encodings are not HashV1; canonical bytes are not frozen",
    },
    OracleGap {
        expected_artifact: "Expected identities (event/command/turn derivation)",
        contract_id: "M4-COMMAND-ID",
        status: OracleStatus::InternalOnly,
        reason: "derivation rules exist in code but have no frozen expected-id vectors",
    },
    OracleGap {
        expected_artifact: "Expected canonical journal histories",
        contract_id: "M2-EVENT-PAYLOADS",
        status: OracleStatus::InternalOnly,
        reason: "P5 journals are in-process fixtures; runtime golden manifest stays draft_blocked",
    },
    OracleGap {
        expected_artifact: "Expected internal decisions",
        contract_id: "M3-DECISION-RECORD",
        status: OracleStatus::InternalOnly,
        reason: "scenario corpus asserts decision semantics but no independent decision golden exists",
    },
    OracleGap {
        expected_artifact: "Expected runtime commands",
        contract_id: "M4-COMMAND-ENVELOPE",
        status: OracleStatus::Blocked,
        reason: "command envelope AFIDL and golden command vectors are both missing",
    },
    OracleGap {
        expected_artifact: "Expected semantic state snapshots",
        contract_id: "M3-SEMANTIC-STATE",
        status: OracleStatus::Blocked,
        reason: "reference interpreter output is not a frozen state oracle (v6 §24.22)",
    },
    OracleGap {
        expected_artifact: "Expected StateDigest values",
        contract_id: "M3-STATE-DIGEST",
        status: OracleStatus::Blocked,
        reason: "no formal StateDigest construction exists; projection digest is internal",
    },
    OracleGap {
        expected_artifact: "Expected recovery outcomes",
        contract_id: "M5-CHECKPOINT",
        status: OracleStatus::InternalOnly,
        reason: "crash-matrix coverage is in-process invariant evidence, not a frozen recovery oracle",
    },
];

// ---------------------------------------------------------------------------
// E2E coverage classification (P10 task §9)
// ---------------------------------------------------------------------------

/// Conformance evidence classes (v6 §24.22 + P10 segment class).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eClass {
    /// Static schema/table verification.
    StaticVerified,
    /// Executable reference behavior, not a frozen oracle.
    ReferenceExecutable,
    /// In-process invariant/model verification.
    InvariantVerified,
    /// Coordination segment only; not a full P4–P9 chain.
    CoordinationSegmentVerified,
    /// Independent frozen golden.
    GoldenFrozen,
    /// Real durable backend verification (must stay absent today).
    DurableVerified,
    /// Production runtime verification (must stay absent today).
    ProductionVerified,
}

impl E2eClass {
    /// Machine token.
    pub fn as_str(self) -> &'static str {
        match self {
            E2eClass::StaticVerified => "STATIC_VERIFIED",
            E2eClass::ReferenceExecutable => "REFERENCE_EXECUTABLE",
            E2eClass::InvariantVerified => "INVARIANT_VERIFIED",
            E2eClass::CoordinationSegmentVerified => "COORDINATION_SEGMENT_VERIFIED",
            E2eClass::GoldenFrozen => "GOLDEN_FROZEN",
            E2eClass::DurableVerified => "DURABLE_VERIFIED",
            E2eClass::ProductionVerified => "PRODUCTION_VERIFIED",
        }
    }
}

/// One classified E2E evidence chain.
#[derive(Debug, Clone, Copy)]
pub struct E2eCoverage {
    /// Chain id.
    pub chain_id: &'static str,
    /// Evidence class.
    pub class: E2eClass,
    /// What is actually covered.
    pub scope: &'static str,
    /// Evidence test.
    pub evidence_test: &'static str,
}

/// The P4–P9 E2E coverage register. P9 Chain A is deliberately recorded as a
/// coordination segment, never as a full P4–P9 E2E.
pub const E2E_COVERAGE: &[E2eCoverage] = &[
    E2eCoverage {
        chain_id: "P2-OPCODE-SCENARIO-65",
        class: E2eClass::ReferenceExecutable,
        scope: "33 executable / 32 draft-blocked opcode scenarios over the reference interpreter",
        evidence_test: "crates/af-reference-interpreter/tests/scenario_registry.rs",
    },
    E2eCoverage {
        chain_id: "P5-CRASH-MATRIX",
        class: E2eClass::InvariantVerified,
        scope: "14 in-process crash points plus failpoint inventory; no durable backend",
        evidence_test: "crates/af-durability/tests/crash_matrix.rs",
    },
    E2eCoverage {
        chain_id: "P6-E2E-A-B",
        class: E2eClass::InvariantVerified,
        scope: "P4->P5->P6 success and lost-worker/UNKNOWN chains through the Started Barrier",
        evidence_test: "crates/af-worker-protocol/tests/e2e_chain.rs",
    },
    E2eCoverage {
        chain_id: "P7-CHAINS-1-4",
        class: E2eClass::InvariantVerified,
        scope: "signal/timer/child/tombstone chains with replay == checkpoint+tail equivalence",
        evidence_test: "crates/af-interaction-runtime/tests/e2e_chains.rs",
    },
    E2eCoverage {
        chain_id: "P8-CHAINS-1-4",
        class: E2eClass::InvariantVerified,
        scope: "inclusion formula, grant/dispatch/receipt, UNKNOWN and compensation security chains",
        evidence_test: "crates/af-effect-runtime/tests/e2e_security.rs",
    },
    E2eCoverage {
        chain_id: "P9-CHAIN-A",
        class: E2eClass::CoordinationSegmentVerified,
        scope: "governance->fairness->placement->capacity reservation only; stops before worker/effect/journal",
        evidence_test: "crates/af-coordination-runtime/tests/e2e_coordination.rs",
    },
    E2eCoverage {
        chain_id: "P9-CHAINS-B-E",
        class: E2eClass::InvariantVerified,
        scope: "operational blocks, owner takeover, split-brain safety and failover-with-UNKNOWN",
        evidence_test: "crates/af-coordination-runtime/tests/e2e_coordination.rs",
    },
    E2eCoverage {
        chain_id: "STATIC-CORPUS",
        class: E2eClass::GoldenFrozen,
        scope: "ACE1/digest/IR/registry/opcode static corpora frozen under spec/conformance",
        evidence_test: "crates/af-spec/tests/repo_check.rs",
    },
];

/// Contracts that own durable closed-variant vocabularies and therefore must
/// carry fail-closed unknown-variant evidence (P10 task §6.1 item 7). The
/// named test file must exist and mention an unknown-variant guard.
pub const FAIL_CLOSED_DUTY: &[(&str, &str)] = &[
    (
        "M2-EVENT-PAYLOADS",
        "crates/af-durability/tests/crash_matrix.rs",
    ),
    (
        "M4-COMMAND-ENVELOPE",
        "crates/af-durability/tests/outbox_tests.rs",
    ),
    (
        "M3-DECISION-RECORD",
        "crates/af-reference-interpreter/tests/reference_semantics.rs",
    ),
    (
        "M5-CHECKPOINT",
        "crates/af-durability/tests/checkpoint_recovery.rs",
    ),
];

/// Total contract count, pinned by tests so silent additions are reviewed.
pub const EXPECTED_CONTRACT_COUNT: usize = 52;

/// Asserts basic compile-time properties of the inventory.
#[must_use]
pub fn inventory_groups() -> [(ContractGroup, usize); 5] {
    let mut counts = [(ContractGroup::M1, 0usize); 5];
    for record in CONTRACT_INVENTORY {
        let slot = match record.group {
            ContractGroup::M1 => 0,
            ContractGroup::M2 => 1,
            ContractGroup::M3 => 2,
            ContractGroup::M4 => 3,
            ContractGroup::M5 => 4,
        };
        counts[slot].1 += 1;
    }
    counts
}
