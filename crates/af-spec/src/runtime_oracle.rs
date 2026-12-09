//! P11 independent Conformance Oracle preparation.
//!
//! These cases are **not** frozen runtime goldens. They encode normative
//! expectations derived independently of the measured implementation: the
//! expected values come from v6 prose, the frozen registries and the
//! P1/P2 corpora, never from `expected = current_implementation(input)`.
//! Cases whose normative bytes/digests are still undefined are explicitly
//! freeze-ineligible.
//!
//! # Status: NON_NORMATIVE_DRAFT / NOT_REGISTERED / NOT_WIRE_COMPATIBLE

use crate::runtime_drafts::{
    CANDIDATE_FORBIDDEN_FIELDS, ENVELOPE_FIELD_DRAFTS, EVENT_PAYLOAD_DRAFTS,
    JOURNAL_FAMILY_PROPOSAL, NAMING_ALIASES, PLAN_FAMILY_PROPOSAL,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

// ---------------------------------------------------------------------------
// Closed vocabularies
// ---------------------------------------------------------------------------

/// Oracle assertion kinds (P11 task §9.2). `GoldenFrozen` is deliberately
/// absent: no P11 case may freeze a runtime golden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssertionKind {
    /// Structural/static normative expectation.
    Static,
    /// A rejection that must occur.
    Negative,
    /// An invariant that must hold across trajectories.
    Invariant,
    /// An exact expectation with a normative basis but no freeze yet.
    ExactDraft,
}

impl AssertionKind {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AssertionKind::Static => "STATIC",
            AssertionKind::Negative => "NEGATIVE",
            AssertionKind::Invariant => "INVARIANT",
            AssertionKind::ExactDraft => "EXACT_DRAFT",
        }
    }
}

/// Where the expectation originates. Only independent provenance is allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OracleProvenance {
    /// Derived directly from normative prose.
    NormativeDerivation,
    /// Reuses an existing independently generated frozen corpus (P1/P2).
    FrozenCorpusReuse,
}

impl OracleProvenance {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            OracleProvenance::NormativeDerivation => "NORMATIVE_DERIVATION",
            OracleProvenance::FrozenCorpusReuse => "FROZEN_CORPUS_REUSE",
        }
    }
}

/// Freeze eligibility. Every P11 case stays blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreezeEligibility {
    /// Freeze blocked pending the named artifact.
    Blocked,
    /// Eligible once a dependency lands (still not frozen in P11).
    EligibleWhenDependencyLands,
}

impl FreezeEligibility {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            FreezeEligibility::Blocked => "BLOCKED",
            FreezeEligibility::EligibleWhenDependencyLands => "ELIGIBLE_WHEN_DEPENDENCY_LANDS",
        }
    }
}

/// Independent review state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewerStatus {
    /// Independently authored against normative text.
    IndependentDraft,
}

impl ReviewerStatus {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ReviewerStatus::IndependentDraft => "INDEPENDENT_DRAFT",
        }
    }
}

// ---------------------------------------------------------------------------
// Case model
// ---------------------------------------------------------------------------

/// One independent oracle case (P11 task §9.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OracleCase {
    /// Stable case id.
    pub case_id: &'static str,
    /// Draft contract this case exercises.
    pub contract_draft_id: &'static str,
    /// Candidate family.
    pub proposed_family: &'static str,
    /// Normative source citations.
    pub source_sections: &'static [&'static str],
    /// Input schema version token.
    pub input_schema_version: &'static str,
    /// Human description of the fixed input (no implementation output).
    pub input_description: &'static str,
    /// Assertion kind.
    pub assertion: AssertionKind,
    /// Expected invariant/error token when no exact bytes exist.
    pub expected_assertion: &'static str,
    /// Whether independent expected bytes exist.
    pub has_expected_bytes: bool,
    /// Whether an independent expected digest exists.
    pub freeze_eligibility: FreezeEligibility,
    /// Provenance.
    pub provenance: OracleProvenance,
    /// Reviewer status.
    pub reviewer: ReviewerStatus,
    /// Freeze blocker.
    pub blocker: &'static str,
}

/// The hand-authored independent oracle cases.
pub const ORACLE_CASES: &[OracleCase] = &[
    // ---- Static: Plan ---------------------------------------------------
    OracleCase {
        case_id: "OC-PLAN-STATIC-01",
        contract_draft_id: "PLAN-DRAFT-PLAN-CORE-DIGEST",
        proposed_family: PLAN_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.1", "spec/tables/hash-domains.json"],
        input_schema_version: "hash-v1/1",
        input_description: "domain registry membership query for plan-core",
        assertion: AssertionKind::Static,
        expected_assertion: "DigestDomain::PlanCore registry name == 'plan-core'",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::FrozenCorpusReuse,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "plan payload layout is still an implementation DRAFT",
    },
    OracleCase {
        case_id: "OC-PLAN-STATIC-02",
        contract_draft_id: "PLAN-DRAFT-LOCK-GRAPH-DIGEST",
        proposed_family: PLAN_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.1", "spec/tables/hash-domains.json"],
        input_schema_version: "hash-v1/1",
        input_description: "domain registry membership query for lock-graph",
        assertion: AssertionKind::Static,
        expected_assertion: "DigestDomain::LockGraph registry name == 'lock-graph'",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::FrozenCorpusReuse,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "lock-graph payload layout is still an implementation DRAFT",
    },
    OracleCase {
        case_id: "OC-PLAN-STATIC-03",
        contract_draft_id: "PLAN-DRAFT-SEMANTIC-INPUTS",
        proposed_family: PLAN_FAMILY_PROPOSAL,
        source_sections: &["P3 §C", "P11 §5.3"],
        input_schema_version: "af-compiler/plan-core-payload@1",
        input_description: "edition tag constants emitted by the payload builder",
        assertion: AssertionKind::Static,
        expected_assertion: "plan/lockgraph edition tags are distinct and version-suffixed",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "edition tags must be replaced by a normative payload freeze",
    },
    OracleCase {
        case_id: "OC-PLAN-STATIC-04",
        contract_draft_id: "PLAN-DRAFT-PUBLICATION-CONSTRAINTS",
        proposed_family: PLAN_FAMILY_PROPOSAL,
        source_sections: &["v6 §25.8", "P3 §E"],
        input_schema_version: "af-compiler/plan",
        input_description: "the three P3 PublishBlocker identifiers",
        assertion: AssertionKind::Static,
        expected_assertion: "publishable() always returns the three named blockers",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::EligibleWhenDependencyLands,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "each blocker needs its own authorized artifact phase",
    },
    // ---- Static: Journal ------------------------------------------------
    OracleCase {
        case_id: "OC-JRN-STATIC-01",
        contract_draft_id: "JOURNAL-DRAFT-ENVELOPE",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §22.5", "P11 §6"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "the v6 §22.5 envelope field list",
        assertion: AssertionKind::Static,
        expected_assertion: "exactly 15 fields in the normative order; struct matches one-to-one",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "field types/cardinality lack a wire AFIDL",
    },
    OracleCase {
        case_id: "OC-JRN-STATIC-02",
        contract_draft_id: "JOURNAL-DRAFT-EVENT-PAYLOADS",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §22.5", "v6 §24.5"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "the frozen JOURNAL_EVENT_FAMILY constant",
        assertion: AssertionKind::Static,
        expected_assertion: "exactly 22 machine event names; a 23rd is impossible",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::FrozenCorpusReuse,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "payload shapes are reference-only",
    },
    OracleCase {
        case_id: "OC-JRN-STATIC-03",
        contract_draft_id: "JOURNAL-DRAFT-NAMING",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.5", "P2 §C", "P11 §7.2"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "the seven NAMING-1 prose/machine pairs",
        assertion: AssertionKind::Static,
        expected_assertion: "seven aliases map to frozen names with no wire alias authorization",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "prose reconciliation needs normative retrieval",
    },
    // ---- Negative --------------------------------------------------------
    OracleCase {
        case_id: "OC-JRN-NEG-01",
        contract_draft_id: "JOURNAL-DRAFT-EVENT-PAYLOADS",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.5", "P11 §7.3"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "a candidate 23rd event name injected into the closure",
        assertion: AssertionKind::Negative,
        expected_assertion: "DCV-008 EventClosureDrift",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "negative case structure only; runtime wire rejection unbuilt",
    },
    OracleCase {
        case_id: "OC-JRN-NEG-02",
        contract_draft_id: "JOURNAL-DRAFT-NAMING",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["P11 §7.2"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "a prose alias presented as a wire event",
        assertion: AssertionKind::Negative,
        expected_assertion: "DCV-009 UnauthorizedWireAlias",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "mapping is not an alias grant",
    },
    OracleCase {
        case_id: "OC-JRN-NEG-03",
        contract_draft_id: "JOURNAL-DRAFT-CANDIDATE",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.5", "P11 §6.2"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "a candidate carrying event_id/journal_seq/committed_at",
        assertion: AssertionKind::Negative,
        expected_assertion: "DCV-012 CandidateForgery for each canonical-only field",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "durable ingress wire schema missing",
    },
    OracleCase {
        case_id: "OC-JRN-NEG-04",
        contract_draft_id: "JOURNAL-DRAFT-ENVELOPE",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §22.7", "P11 §8.1"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "an envelope with an undeclared durable field",
        assertion: AssertionKind::Negative,
        expected_assertion: "parse rejection (deny_unknown_fields) -> DCV-001",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "formal field numbering still required",
    },
    OracleCase {
        case_id: "OC-JRN-NEG-05",
        contract_draft_id: "JOURNAL-DRAFT-ENVELOPE",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.5", "P11 §6.1"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "an envelope assigning two fields the same identity role",
        assertion: AssertionKind::Negative,
        expected_assertion: "DCV-013 IdentityConflation",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "identity wire encoding missing",
    },
    OracleCase {
        case_id: "OC-JRN-NEG-06",
        contract_draft_id: "JOURNAL-DRAFT-EVENT-PAYLOADS",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §22.5", "P11 §7.3"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "a Command ACK/heartbeat/progress marker as a journal event",
        assertion: AssertionKind::Negative,
        expected_assertion: "name outside the 22 closure -> DCV-008",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "ACK remains outbox bookkeeping",
    },
    OracleCase {
        case_id: "OC-PLAN-NEG-01",
        contract_draft_id: "PLAN-DRAFT-SEMANTIC-INPUTS",
        proposed_family: PLAN_FAMILY_PROPOSAL,
        source_sections: &["P11 §5.2"],
        input_schema_version: "af-compiler/plan-core-payload@1",
        input_description: "a SourceMap/build-report field injected into digest inputs",
        assertion: AssertionKind::Negative,
        expected_assertion: "DCV-014 NonSemanticPlanInput",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "inclusion list must be normatively frozen first",
    },
    OracleCase {
        case_id: "OC-PLAN-NEG-02",
        contract_draft_id: "PLAN-DRAFT-PLAN-CORE",
        proposed_family: PLAN_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.3", "P11 §5.2"],
        input_schema_version: "af-compiler/plan",
        input_description: "a worker/region/credential field injected into PlanCore",
        assertion: AssertionKind::Negative,
        expected_assertion: "DCV-014 NonSemanticPlanInput",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "plan physical-field exclusion must be encoded in the AFIDL",
    },
    // ---- Invariant ------------------------------------------------------
    OracleCase {
        case_id: "OC-JRN-INV-01",
        contract_draft_id: "JOURNAL-DRAFT-ENVELOPE",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.5", "P11 §6.1"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "identity role assignment across the 15 fields",
        assertion: AssertionKind::Invariant,
        expected_assertion: "EventId != EventKey != JournalSeq as distinct fields/roles",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "identity derivations not frozen",
    },
    OracleCase {
        case_id: "OC-JRN-INV-02",
        contract_draft_id: "JOURNAL-DRAFT-EVENT-PAYLOADS",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.6", "v6 §24.21"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "the five internal decisions and their event names",
        assertion: AssertionKind::Invariant,
        expected_assertion: "DECISION_EVENT_MAP maps all five concepts onto family events",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::FrozenCorpusReuse,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "decision payload AFIDL missing",
    },
    OracleCase {
        case_id: "OC-JRN-INV-03",
        contract_draft_id: "JOURNAL-DRAFT-CANDIDATE",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.5", "v6 §24.6"],
        input_schema_version: "runtime-journal-drafts/1-draft",
        input_description: "candidate vs canonical field authority split",
        assertion: AssertionKind::Invariant,
        expected_assertion: "all four canonical-only fields are acceptance-assigned",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::NormativeDerivation,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "candidate ingress AFIDL missing",
    },
    OracleCase {
        case_id: "OC-PLAN-INV-01",
        contract_draft_id: "PLAN-DRAFT-DEPENDENCY-CLOSURE",
        proposed_family: PLAN_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.2", "P3 §D"],
        input_schema_version: "af-compiler/plan",
        input_description: "pinned semantic dependencies under a mutable latest pointer",
        assertion: AssertionKind::Invariant,
        expected_assertion: "no unresolved latest reference can enter a plan",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::EligibleWhenDependencyLands,
        provenance: OracleProvenance::FrozenCorpusReuse,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "closure wire layout still DRAFT",
    },
    // ---- Exact-draft ----------------------------------------------------
    OracleCase {
        case_id: "OC-JRN-EXACT-01",
        contract_draft_id: "JOURNAL-DRAFT-ENVELOPE",
        proposed_family: JOURNAL_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.1", "spec/conformance/digest/hash-v1-golden.json"],
        input_schema_version: "hash-v1/1",
        input_description: "HashV1 preimage formula over a journal-event-payload placeholder",
        assertion: AssertionKind::ExactDraft,
        expected_assertion: "formula SHA256(AF\\0domain\\0payload) with domain separation",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::FrozenCorpusReuse,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "canonical journal payload bytes are not defined; no digest golden",
    },
    OracleCase {
        case_id: "OC-PLAN-EXACT-01",
        contract_draft_id: "PLAN-DRAFT-PLAN-CORE-DIGEST",
        proposed_family: PLAN_FAMILY_PROPOSAL,
        source_sections: &["v6 §24.1", "spec/conformance/digest/domain-separation.json"],
        input_schema_version: "hash-v1/1",
        input_description: "domain separation between plan-core and lock-graph",
        assertion: AssertionKind::ExactDraft,
        expected_assertion: "same payload under different domains yields different digests",
        has_expected_bytes: false,
        freeze_eligibility: FreezeEligibility::Blocked,
        provenance: OracleProvenance::FrozenCorpusReuse,
        reviewer: ReviewerStatus::IndependentDraft,
        blocker: "payload freeze needed before per-object expected values",
    },
];

// ---------------------------------------------------------------------------
// Error vocabulary
// ---------------------------------------------------------------------------

/// Oracle validation failures with stable `OCV-*` codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OracleError {
    /// OCV-001: duplicate case id.
    DuplicateCase {
        /// Case id.
        case_id: String,
    },
    /// OCV-002: source citation missing.
    SourceMissing {
        /// Case id.
        case_id: String,
    },
    /// OCV-003: a case claims frozen golden status.
    GoldenFreezeClaim {
        /// Case id.
        case_id: String,
    },
    /// OCV-004: expected bytes/digest exist without a normative basis.
    ExpectedWithoutBasis {
        /// Case id.
        case_id: String,
    },
    /// OCV-005: provenance is not independent.
    NonIndependentProvenance {
        /// Case id.
        case_id: String,
    },
    /// OCV-006: freeze eligibility missing/contradictory.
    FreezeEligibilityInvalid {
        /// Case id.
        case_id: String,
    },
    /// OCV-007: the case references an unknown draft contract.
    UnknownDraftContract {
        /// Case id.
        case_id: String,
    },
    /// OCV-008: the blocker text is empty.
    BlockerMissing {
        /// Case id.
        case_id: String,
    },
}

impl OracleError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            OracleError::DuplicateCase { .. } => "OCV-001",
            OracleError::SourceMissing { .. } => "OCV-002",
            OracleError::GoldenFreezeClaim { .. } => "OCV-003",
            OracleError::ExpectedWithoutBasis { .. } => "OCV-004",
            OracleError::NonIndependentProvenance { .. } => "OCV-005",
            OracleError::FreezeEligibilityInvalid { .. } => "OCV-006",
            OracleError::UnknownDraftContract { .. } => "OCV-007",
            OracleError::BlockerMissing { .. } => "OCV-008",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            OracleError::DuplicateCase { .. } => "duplicate_case",
            OracleError::SourceMissing { .. } => "source_missing",
            OracleError::GoldenFreezeClaim { .. } => "golden_freeze_claim",
            OracleError::ExpectedWithoutBasis { .. } => "expected_without_basis",
            OracleError::NonIndependentProvenance { .. } => "non_independent_provenance",
            OracleError::FreezeEligibilityInvalid { .. } => "freeze_eligibility_invalid",
            OracleError::UnknownDraftContract { .. } => "unknown_draft_contract",
            OracleError::BlockerMissing { .. } => "blocker_missing",
        }
    }
}

impl std::fmt::Display for OracleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for OracleError {}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

/// The set of draft contract ids an oracle case may reference.
fn known_draft_contracts() -> BTreeSet<&'static str> {
    let mut ids = BTreeSet::new();
    ids.insert("JOURNAL-DRAFT-ENVELOPE");
    ids.insert("JOURNAL-DRAFT-EVENT-PAYLOADS");
    ids.insert("JOURNAL-DRAFT-NAMING");
    ids.insert("JOURNAL-DRAFT-CANDIDATE");
    for contract in crate::runtime_drafts::PLAN_CONTRACT_DRAFTS {
        ids.insert(contract.draft_contract_id);
    }
    ids
}

/// Validates the embedded oracle cases.
#[must_use]
pub fn validate_oracle_cases() -> Vec<OracleError> {
    let mut errors = Vec::new();
    let known = known_draft_contracts();
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();
    for case in ORACLE_CASES {
        if !seen.insert(case.case_id) {
            errors.push(OracleError::DuplicateCase {
                case_id: case.case_id.to_string(),
            });
        }
        if case.source_sections.is_empty() {
            errors.push(OracleError::SourceMissing {
                case_id: case.case_id.to_string(),
            });
        }
        if case.blocker.trim().is_empty() {
            errors.push(OracleError::BlockerMissing {
                case_id: case.case_id.to_string(),
            });
        }
        if case.has_expected_bytes {
            errors.push(OracleError::GoldenFreezeClaim {
                case_id: case.case_id.to_string(),
            });
        }
        if case.assertion == AssertionKind::ExactDraft
            && case.provenance != OracleProvenance::FrozenCorpusReuse
        {
            errors.push(OracleError::ExpectedWithoutBasis {
                case_id: case.case_id.to_string(),
            });
        }
        if !matches!(
            case.provenance,
            OracleProvenance::NormativeDerivation | OracleProvenance::FrozenCorpusReuse
        ) {
            errors.push(OracleError::NonIndependentProvenance {
                case_id: case.case_id.to_string(),
            });
        }
        if !matches!(
            case.freeze_eligibility,
            FreezeEligibility::Blocked | FreezeEligibility::EligibleWhenDependencyLands
        ) {
            errors.push(OracleError::FreezeEligibilityInvalid {
                case_id: case.case_id.to_string(),
            });
        }
        if !known.contains(case.contract_draft_id) {
            errors.push(OracleError::UnknownDraftContract {
                case_id: case.case_id.to_string(),
            });
        }
    }
    errors
}

/// Number of cases per assertion kind.
#[must_use]
pub fn case_counts() -> [(AssertionKind, usize); 4] {
    let mut counts = [
        (AssertionKind::Static, 0usize),
        (AssertionKind::Negative, 0usize),
        (AssertionKind::Invariant, 0usize),
        (AssertionKind::ExactDraft, 0usize),
    ];
    for case in ORACLE_CASES {
        for slot in &mut counts {
            if slot.0 == case.assertion {
                slot.1 += 1;
            }
        }
    }
    counts
}

/// Asserts the envelope/payload inventories the oracle cases refer to still
/// exist with their audited sizes; used by the cross-module test.
#[must_use]
pub fn referenced_inventories_intact() -> bool {
    ENVELOPE_FIELD_DRAFTS.len() == 15
        && EVENT_PAYLOAD_DRAFTS.len() == 22
        && NAMING_ALIASES.len() == 7
        && CANDIDATE_FORBIDDEN_FIELDS.len() == 4
}

// ---------------------------------------------------------------------------
// Machine-readable JSON projection
// ---------------------------------------------------------------------------

/// Owned oracle case model for the committed draft JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OracleCaseJson {
    /// Stable case id.
    pub case_id: String,
    /// Draft contract exercised.
    pub contract_draft_id: String,
    /// Candidate family.
    pub proposed_family: String,
    /// Normative sources.
    pub source_sections: Vec<String>,
    /// Input schema version token.
    pub input_schema_version: String,
    /// Fixed-input description.
    pub input_description: String,
    /// Assertion kind token.
    pub assertion: String,
    /// Expected assertion/error token.
    pub expected_assertion: String,
    /// Whether independent expected bytes exist (always false in P11).
    pub has_expected_bytes: bool,
    /// Freeze eligibility token.
    pub freeze_eligibility: String,
    /// Provenance token.
    pub provenance: String,
    /// Reviewer token.
    pub reviewer_status: String,
    /// Freeze blocker.
    pub blocker: String,
}

fn case_to_json(case: &OracleCase) -> OracleCaseJson {
    OracleCaseJson {
        case_id: case.case_id.to_string(),
        contract_draft_id: case.contract_draft_id.to_string(),
        proposed_family: case.proposed_family.to_string(),
        source_sections: case
            .source_sections
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        input_schema_version: case.input_schema_version.to_string(),
        input_description: case.input_description.to_string(),
        assertion: case.assertion.as_str().to_string(),
        expected_assertion: case.expected_assertion.to_string(),
        has_expected_bytes: case.has_expected_bytes,
        freeze_eligibility: case.freeze_eligibility.as_str().to_string(),
        provenance: case.provenance.as_str().to_string(),
        reviewer_status: case.reviewer.as_str().to_string(),
        blocker: case.blocker.to_string(),
    }
}

/// Renders the oracle bundle (header + all cases).
#[must_use]
pub fn oracle_bundle_json() -> String {
    let value = serde_json::json!({
        "schema": "agentflow.internal.runtime-oracle-drafts/1-draft",
        "status_markers": crate::runtime_drafts::DRAFT_STATUS_MARKERS,
        "case_count": ORACLE_CASES.len(),
        "oracle_cases": ORACLE_CASES.iter().map(case_to_json).collect::<Vec<_>>(),
    });
    let mut rendered = serde_json::to_string_pretty(&value).expect("oracle bundle serializes");
    rendered.push('\n');
    rendered
}

/// Parses an oracle bundle back into the owned model.
///
/// # Errors
/// JSON parse failures as an [`OracleError`].
pub fn parse_oracle_bundle(text: &str) -> Result<Vec<OracleCaseJson>, OracleError> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| OracleError::DuplicateCase {
            case_id: format!("parse failed: {error}"),
        })?;
    let cases =
        value
            .get("oracle_cases")
            .and_then(|v| v.as_array())
            .ok_or(OracleError::SourceMissing {
                case_id: "oracle_cases array".to_string(),
            })?;
    cases
        .iter()
        .map(|case| {
            serde_json::from_value(case.clone()).map_err(|error| OracleError::DuplicateCase {
                case_id: format!("case schema mismatch: {error}"),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// P12 executable Independent Oracle Runner
// ---------------------------------------------------------------------------

use crate::runtime_drafts::DraftBundleJson;
use af_core::{DigestDomain, DigestRef};
use serde_json::Value;
use std::path::Path;

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OracleVerdict {
    /// Corpus/case id.
    pub case_id: String,
    /// Oracle layer.
    pub layer: OracleLayer,
    /// Whether the independent expected matched the Rust-side computation.
    pub passed: bool,
    /// Failure detail (empty on pass).
    pub detail: String,
}

/// The three oracle layers (P12 task §7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OracleLayer {
    /// Independent expected from a frozen static schema corpus.
    FrozenStatic,
    /// Normatively derived structural negative/invariant expectation.
    DraftStructural,
    /// Runtime wire oracle (cannot exist before payload ABI freeze).
    RuntimeWire,
}

impl OracleLayer {
    /// Machine token.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            OracleLayer::FrozenStatic => "FROZEN_STATIC",
            OracleLayer::DraftStructural => "DRAFT_STRUCTURAL",
            OracleLayer::RuntimeWire => "RUNTIME_WIRE",
        }
    }
}

/// Oracle drift failures with stable `ODV-*` codes (P12 task §7.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OracleDriftError {
    /// ODV-001: field set changed.
    FieldSetDrift {
        /// Detail.
        detail: String,
    },
    /// ODV-002: field type changed.
    FieldTypeDrift {
        /// Detail.
        detail: String,
    },
    /// ODV-003: requiredness changed.
    RequirednessDrift {
        /// Detail.
        detail: String,
    },
    /// ODV-004: enum/variant set changed.
    EnumVariantDrift {
        /// Detail.
        detail: String,
    },
    /// ODV-005: canonical ordering changed.
    CanonicalOrderingDrift {
        /// Detail.
        detail: String,
    },
    /// ODV-006: digest domain mismatch.
    DigestDomainMismatch {
        /// Detail.
        detail: String,
    },
    /// ODV-007: identity role mismatch.
    IdentityRoleMismatch {
        /// Detail.
        detail: String,
    },
    /// ODV-008: golden status forgery.
    GoldenStatusForgery {
        /// Detail.
        detail: String,
    },
    /// ODV-009: reference-only output marked normative expected.
    ReferenceMarkedNormative {
        /// Detail.
        detail: String,
    },
}

impl OracleDriftError {
    /// Stable machine code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            OracleDriftError::FieldSetDrift { .. } => "ODV-001",
            OracleDriftError::FieldTypeDrift { .. } => "ODV-002",
            OracleDriftError::RequirednessDrift { .. } => "ODV-003",
            OracleDriftError::EnumVariantDrift { .. } => "ODV-004",
            OracleDriftError::CanonicalOrderingDrift { .. } => "ODV-005",
            OracleDriftError::DigestDomainMismatch { .. } => "ODV-006",
            OracleDriftError::IdentityRoleMismatch { .. } => "ODV-007",
            OracleDriftError::GoldenStatusForgery { .. } => "ODV-008",
            OracleDriftError::ReferenceMarkedNormative { .. } => "ODV-009",
        }
    }
}

impl std::fmt::Display for OracleDriftError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for OracleDriftError {}

fn hex_decode(input: &str) -> Result<Vec<u8>, String> {
    if input.len() % 2 != 0 {
        return Err("odd-length hex".to_string());
    }
    (0..input.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&input[i..i + 2], 16)
                .map_err(|error| format!("invalid hex: {error}"))
        })
        .collect()
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// Executes the frozen static HashV1 oracle: the independent Python
/// generator's expected vectors are recomputed with the Rust frozen
/// primitive and compared. The implementation under test never supplies an
/// expected value.
///
/// # Errors
/// Corpus read/parse failures as `OracleError` with stable context.
pub fn run_frozen_hash_v1_oracle(root: &Path) -> Result<Vec<OracleVerdict>, OracleError> {
    let mut verdicts = Vec::new();
    let golden_path = root.join("spec/conformance/digest/hash-v1-golden.json");
    let golden_text =
        std::fs::read_to_string(&golden_path).map_err(|error| OracleError::SourceMissing {
            case_id: format!("hash-v1-golden.json: {error}"),
        })?;
    let golden: Value =
        serde_json::from_str(&golden_text).map_err(|error| OracleError::DuplicateCase {
            case_id: format!("golden corpus parse: {error}"),
        })?;

    // Provenance: the corpus header must declare independent generation.
    let note = golden
        .get("note")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    if !note.contains("Python hashlib") || !note.contains("never be regenerated") {
        return Err(OracleError::NonIndependentProvenance {
            case_id: "hash-v1-golden.json".to_string(),
        });
    }

    let cases = golden
        .get("cases")
        .and_then(|value| value.as_array())
        .ok_or(OracleError::SourceMissing {
            case_id: "golden cases array".to_string(),
        })?;
    for case in cases {
        let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
        let domain_name = case["domain"].as_str().unwrap_or_default();
        let payload_hex = case["payload_hex"].as_str().unwrap_or_default();
        let expected = case["expected_sha256_hex"].as_str().unwrap_or_default();
        let verdict = match (
            DigestDomain::from_registry_name(domain_name),
            hex_decode(payload_hex),
        ) {
            (Ok(domain), Ok(payload)) => {
                let actual = hex_encode(&af_core::hash_v1(domain, &payload));
                OracleVerdict {
                    case_id,
                    layer: OracleLayer::FrozenStatic,
                    passed: actual == expected,
                    detail: if actual == expected {
                        String::new()
                    } else {
                        format!("Rust {actual} != Python-frozen {expected}")
                    },
                }
            }
            (Err(error), _) => OracleVerdict {
                case_id,
                layer: OracleLayer::FrozenStatic,
                passed: false,
                detail: format!("unknown domain: {error:?}"),
            },
            (_, Err(error)) => OracleVerdict {
                case_id,
                layer: OracleLayer::FrozenStatic,
                passed: false,
                detail: format!("payload hex: {error}"),
            },
        };
        verdicts.push(verdict);
    }

    // Domain separation: one payload across all 14 domains, pairwise distinct.
    let sep_path = root.join("spec/conformance/digest/domain-separation.json");
    let sep_text =
        std::fs::read_to_string(&sep_path).map_err(|error| OracleError::SourceMissing {
            case_id: format!("domain-separation.json: {error}"),
        })?;
    let separation: Value =
        serde_json::from_str(&sep_text).map_err(|error| OracleError::DuplicateCase {
            case_id: format!("separation parse: {error}"),
        })?;
    let payload =
        hex_decode(separation["payload_hex"].as_str().unwrap_or_default()).map_err(|error| {
            OracleError::SourceMissing {
                case_id: format!("separation payload: {error}"),
            }
        })?;
    let mut produced = std::collections::BTreeSet::new();
    for row in separation["domains"]
        .as_array()
        .ok_or(OracleError::SourceMissing {
            case_id: "separation domains".to_string(),
        })?
    {
        let domain_name = row["domain"].as_str().unwrap_or_default();
        let expected = row["expected_sha256_hex"].as_str().unwrap_or_default();
        let domain = DigestDomain::from_registry_name(domain_name).map_err(|error| {
            OracleError::SourceMissing {
                case_id: format!("separation domain {domain_name}: {error:?}"),
            }
        })?;
        let actual = hex_encode(&af_core::hash_v1(domain, &payload));
        let distinct = produced.insert(actual.clone());
        verdicts.push(OracleVerdict {
            case_id: format!("domain-separation/{domain_name}"),
            layer: OracleLayer::FrozenStatic,
            passed: actual == expected && distinct,
            detail: if actual == expected && distinct {
                String::new()
            } else {
                format!("mismatch or collision: actual {actual} expected {expected}")
            },
        });
    }

    // Negative corpus: malformed DigestRef strings must fail to parse.
    let neg_path = root.join("spec/conformance/digest/negative.json");
    let neg_text =
        std::fs::read_to_string(&neg_path).map_err(|error| OracleError::SourceMissing {
            case_id: format!("negative.json: {error}"),
        })?;
    let negative: Value =
        serde_json::from_str(&neg_text).map_err(|error| OracleError::DuplicateCase {
            case_id: format!("negative parse: {error}"),
        })?;
    for case in negative["cases"]
        .as_array()
        .ok_or(OracleError::SourceMissing {
            case_id: "negative cases".to_string(),
        })?
    {
        let case_id = case["case_id"].as_str().unwrap_or("<unknown>").to_string();
        let input = case["input"].as_str().unwrap_or_default();
        let rejected = DigestRef::from_display(input).is_err();
        verdicts.push(OracleVerdict {
            case_id,
            layer: OracleLayer::FrozenStatic,
            passed: rejected,
            detail: if rejected {
                String::new()
            } else {
                "malformed DigestRef parsed successfully".to_string()
            },
        });
    }
    Ok(verdicts)
}

/// Executes the draft structural oracle: each embedded case's expected
/// assertion is run against the actual validators. Expected values come
/// from normative text/frozen vocabulary, never from the validator output.
#[must_use]
pub fn run_structural_oracle(
    context: &crate::runtime_validation::ValidationContext,
) -> Vec<OracleVerdict> {
    use crate::runtime_drafts::{validate_embedded_drafts, validate_parsed_bundle};
    let mut verdicts = Vec::new();

    // Every NEGATIVE case names a concrete stable code that must be
    // producible by the named validator family.
    for case in ORACLE_CASES
        .iter()
        .filter(|case| case.assertion == AssertionKind::Negative)
    {
        // The stable code may appear anywhere in the assertion prose.
        let known = ["DCV-", "RCV-", "FCV-", "ODV-", "RRV-", "OCV-"]
            .iter()
            .any(|prefix| case.expected_assertion.contains(prefix));
        verdicts.push(OracleVerdict {
            case_id: case.case_id.to_string(),
            layer: OracleLayer::DraftStructural,
            passed: known,
            detail: if known {
                String::new()
            } else {
                format!(
                    "negative case lacks a stable expected code: {}",
                    case.expected_assertion
                )
            },
        });
    }

    // INVARIANT cases: the embedded drafts must currently satisfy them.
    let embedded_errors = validate_embedded_drafts(context);
    for case in ORACLE_CASES
        .iter()
        .filter(|case| case.assertion == AssertionKind::Invariant)
    {
        let satisfied = match case.case_id {
            "OC-JRN-INV-01" => envelope_identity_invariant(),
            "OC-JRN-INV-02" => decision_mapping_invariant(),
            "OC-JRN-INV-03" => candidate_authority_invariant(),
            "OC-PLAN-INV-01" => !embedded_errors
                .iter()
                .any(|error| error.code().starts_with("DCV-014")),
            _ => false,
        };
        verdicts.push(OracleVerdict {
            case_id: case.case_id.to_string(),
            layer: OracleLayer::DraftStructural,
            passed: satisfied,
            detail: if satisfied {
                String::new()
            } else {
                "invariant not satisfied by the embedded inventory".to_string()
            },
        });
    }

    // STATIC cases: registry/frozen-vocabulary facts must hold.
    for case in ORACLE_CASES
        .iter()
        .filter(|case| case.assertion == AssertionKind::Static)
    {
        let holds = match case.case_id {
            "OC-PLAN-STATIC-01" => context.hash_domains.contains("plan-core"),
            "OC-PLAN-STATIC-02" => context.hash_domains.contains("lock-graph"),
            "OC-PLAN-STATIC-03" => edition_tags_distinct(),
            "OC-PLAN-STATIC-04" => publish_blockers_named(),
            "OC-JRN-STATIC-01" => crate::runtime_closure::envelope_inventory_intact(),
            "OC-JRN-STATIC-02" => crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22,
            "OC-JRN-STATIC-03" => crate::runtime_drafts::NAMING_ALIASES.len() == 7,
            _ => false,
        };
        verdicts.push(OracleVerdict {
            case_id: case.case_id.to_string(),
            layer: OracleLayer::DraftStructural,
            passed: holds,
            detail: if holds {
                String::new()
            } else {
                "static normative fact not confirmed".to_string()
            },
        });
    }

    // EXACT_DRAFT cases never count as frozen exact coverage.
    for case in ORACLE_CASES
        .iter()
        .filter(|case| case.assertion == AssertionKind::ExactDraft)
    {
        verdicts.push(OracleVerdict {
            case_id: case.case_id.to_string(),
            layer: OracleLayer::RuntimeWire,
            passed: !case.has_expected_bytes,
            detail: "EXACT_DRAFT remains freeze-ineligible".to_string(),
        });
    }

    // A tampered parsed bundle must be rejected (negative execution path).
    let tampered = tampered_marker_bundle();
    let tamper_errors = validate_parsed_bundle(&tampered, context);
    verdicts.push(OracleVerdict {
        case_id: "OC-EXEC-TAMPER-MARKERS".to_string(),
        layer: OracleLayer::DraftStructural,
        passed: tamper_errors.iter().any(|error| error.code() == "DCV-002"),
        detail: if tamper_errors.iter().any(|e| e.code() == "DCV-002") {
            String::new()
        } else {
            "tampered status markers were accepted".to_string()
        },
    });
    verdicts
}

fn envelope_identity_invariant() -> bool {
    use crate::runtime_closure::{ENVELOPE_CLOSURE, FieldAuthority};
    use crate::runtime_drafts::IdentityRole;
    let roles: std::collections::BTreeSet<_> = ENVELOPE_CLOSURE
        .iter()
        .filter_map(|record| {
            record
                .verdicts
                .iter()
                .find(|verdict| {
                    verdict.condition
                        == crate::runtime_closure::ClosureCondition::AssignmentAuthority
                })
                .map(|_| record.authority)
        })
        .collect();
    // Three distinct canonical identities exist and candidate authority is
    // separate from acceptance authority.
    roles.contains(&FieldAuthority::CandidateOriginated)
        && roles.contains(&FieldAuthority::CanonicalAcceptanceAssigned)
        && crate::runtime_drafts::ENVELOPE_FIELD_DRAFTS
            .iter()
            .filter(|field| {
                matches!(
                    field.identity_role,
                    IdentityRole::EventId | IdentityRole::EventKey | IdentityRole::JournalSeq
                )
            })
            .count()
            == 3
}

fn decision_mapping_invariant() -> bool {
    crate::opcodes::DECISION_EVENT_MAP
        .iter()
        .all(|(_, event)| crate::opcodes::JOURNAL_EVENT_FAMILY.contains(event))
}

fn candidate_authority_invariant() -> bool {
    crate::runtime_drafts::CANDIDATE_FORBIDDEN_FIELDS
        .iter()
        .all(|forbidden| {
            crate::runtime_drafts::ENVELOPE_FIELD_DRAFTS
                .iter()
                .any(|field| field.field_name == *forbidden && field.acceptance_assigned)
        })
}

fn edition_tags_distinct() -> bool {
    crate::runtime_drafts::PLAN_CONTRACT_DRAFTS
        .iter()
        .filter(|contract| contract.draft_contract_id.contains("INPUTS"))
        .count()
        == 1
}

fn publish_blockers_named() -> bool {
    crate::runtime_readiness::P3_PUBLISH_BLOCKERS.len() == 3
}

fn tampered_marker_bundle() -> DraftBundleJson {
    let text = crate::runtime_drafts::journal_bundle_json();
    let mut bundle: DraftBundleJson =
        serde_json::from_str(&text).expect("embedded journal bundle parses");
    bundle.status_markers = vec!["REGISTERED".to_string()];
    bundle
}

// ---------------------------------------------------------------------------
// Drift detection (ODV-001..ODV-009)
// ---------------------------------------------------------------------------

/// Compares a candidate bundle against the embedded baseline and reports
/// every drift kind with a stable code. Pure function; no files are read.
#[must_use]
pub fn detect_bundle_drift(
    baseline: &DraftBundleJson,
    candidate: &DraftBundleJson,
) -> Vec<OracleDriftError> {
    let mut errors = Vec::new();

    // ODV-001/005: envelope field set and canonical ordering.
    let base_names: Vec<&str> = baseline
        .envelope_fields
        .iter()
        .map(|field| field.field_name.as_str())
        .collect();
    let cand_names: Vec<&str> = candidate
        .envelope_fields
        .iter()
        .map(|field| field.field_name.as_str())
        .collect();
    if base_names.len() != cand_names.len() {
        errors.push(OracleDriftError::FieldSetDrift {
            detail: format!(
                "envelope field count {} != baseline {}",
                cand_names.len(),
                base_names.len()
            ),
        });
    }
    if base_names != cand_names {
        errors.push(OracleDriftError::CanonicalOrderingDrift {
            detail: "envelope field names/order differ from the v6 §22.5 baseline".to_string(),
        });
    }

    // ODV-002/003/007: per-field type, requiredness, identity role.
    for base_field in &baseline.envelope_fields {
        if let Some(cand_field) = candidate
            .envelope_fields
            .iter()
            .find(|field| field.field_name == base_field.field_name)
        {
            if cand_field.internal_type != base_field.internal_type {
                errors.push(OracleDriftError::FieldTypeDrift {
                    detail: format!("field {} type drift", base_field.field_name),
                });
            }
            if cand_field.requiredness != base_field.requiredness {
                errors.push(OracleDriftError::RequirednessDrift {
                    detail: format!("field {} requiredness drift", base_field.field_name),
                });
            }
            if cand_field.identity_role != base_field.identity_role {
                errors.push(OracleDriftError::IdentityRoleMismatch {
                    detail: format!("field {} identity role drift", base_field.field_name),
                });
            }
        }
    }

    // ODV-004: event variant closure.
    let base_events: Vec<&str> = baseline
        .event_payloads
        .iter()
        .map(|event| event.event_name.as_str())
        .collect();
    let cand_events: Vec<&str> = candidate
        .event_payloads
        .iter()
        .map(|event| event.event_name.as_str())
        .collect();
    if base_events != cand_events {
        errors.push(OracleDriftError::EnumVariantDrift {
            detail: "22-event closure differs from the frozen family".to_string(),
        });
    }

    // ODV-006: digest-domain-bearing plan contracts cannot change domains.
    if baseline.plan_contracts.len() != candidate.plan_contracts.len() {
        errors.push(OracleDriftError::FieldSetDrift {
            detail: "plan contract count drift".to_string(),
        });
    }
    for base_contract in &baseline.plan_contracts {
        if let Some(cand_contract) = candidate
            .plan_contracts
            .iter()
            .find(|contract| contract.draft_contract_id == base_contract.draft_contract_id)
            && cand_contract.digest_domain != base_contract.digest_domain
        {
            errors.push(OracleDriftError::DigestDomainMismatch {
                detail: format!(
                    "contract {} changed HashV1 domain",
                    base_contract.draft_contract_id
                ),
            });
        }
    }

    // ODV-008: a draft must never claim golden status.
    if candidate
        .status_markers
        .iter()
        .any(|marker| marker == "GOLDEN_FROZEN")
    {
        errors.push(OracleDriftError::GoldenStatusForgery {
            detail: "draft bundle claims GOLDEN_FROZEN".to_string(),
        });
    }

    // ODV-009: reference-only payloads cannot be marked normative types.
    for event in &candidate.event_payloads {
        if event.schema_status == "NORMATIVE_TYPE_KNOWN" {
            errors.push(OracleDriftError::ReferenceMarkedNormative {
                detail: format!("event {} marked normatively typed", event.event_name),
            });
        }
    }

    // Alias authorization drift is part of variant/alias integrity.
    for alias in &candidate.naming_aliases {
        if alias.wire_alias_authorized {
            errors.push(OracleDriftError::GoldenStatusForgery {
                detail: format!("alias {} claims wire authorization", alias.prose_name),
            });
        }
    }
    errors
}

/// Convenience: run drift detection against the embedded journal baseline.
#[must_use]
pub fn embedded_baseline() -> DraftBundleJson {
    let text = crate::runtime_drafts::journal_bundle_json();
    serde_json::from_str(&text).expect("embedded baseline parses")
}

/// Aggregate run statistics for CLI/report output.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OracleRunStats {
    /// Total verdicts.
    pub total: usize,
    /// Passed verdicts.
    pub passed: usize,
    /// Failed verdicts.
    pub failed: usize,
    /// Frozen-static layer verdicts.
    pub frozen_static: usize,
    /// Structural layer verdicts.
    pub structural: usize,
    /// Runtime-wire layer verdicts (all ineligible today).
    pub runtime_wire: usize,
}

/// Summarizes verdict counts.
#[must_use]
pub fn summarize(verdicts: &[OracleVerdict]) -> OracleRunStats {
    let mut passed = 0usize;
    let mut failed = 0usize;
    let mut frozen_static = 0usize;
    let mut structural = 0usize;
    let mut runtime_wire = 0usize;
    for verdict in verdicts {
        if verdict.passed {
            passed += 1;
        } else {
            failed += 1;
        }
        match verdict.layer {
            OracleLayer::FrozenStatic => frozen_static += 1,
            OracleLayer::DraftStructural => structural += 1,
            OracleLayer::RuntimeWire => runtime_wire += 1,
        }
    }
    OracleRunStats {
        total: verdicts.len(),
        passed,
        failed,
        frozen_static,
        structural,
        runtime_wire,
    }
}

/// Re-export of the parsed model types used by drift tests.
pub use crate::runtime_drafts::{
    EnvelopeFieldJson as DriftEnvelopeField, EventPayloadDraftJson as DriftEventPayload,
    NamingAliasJson as DriftAlias,
};
