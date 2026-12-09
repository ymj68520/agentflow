//! P19 hardening diagnostics, assurance-level vocabulary and the P19
//! deterministic fault matrix.
//!
//! The `AHV-###` family is distinct from the P18 `AUV-###` family: AUV
//! covers audit-model behavior, AHV covers authority/isolation failures
//! discovered during hardening. Nothing here grants production capability.

use std::fmt;

/// All P19 hardening errors. Codes are stable machine tokens reused by the
/// `af-spec` draft validator and the independent oracle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HardeningError {
    /// AHV-001: a fault hook is reachable from a release build.
    FaultHookReachableInRelease {
        /// Detail.
        detail: String,
    },
    /// AHV-002: a mutable audit-history API is publicly reachable.
    MutableAuditHistoryPublic {
        /// Detail.
        detail: String,
    },
    /// AHV-003: an EvidenceRef has no resolvable authoritative object.
    EvidenceRefWithoutAuthority {
        /// Detail.
        detail: String,
    },
    /// AHV-004: the claimed authority source does not match the object.
    AuthoritySourceMismatch {
        /// Detail.
        detail: String,
    },
    /// AHV-005: the evidence digest does not match the authoritative object.
    AuthorityDigestMismatch {
        /// Detail.
        detail: String,
    },
    /// AHV-006: run/epoch/scope context binding does not match.
    ContextBindingMismatch {
        /// Detail.
        detail: String,
    },
    /// AHV-007: the authority snapshot is stale or revoked.
    StaleAuthoritySnapshot {
        /// Detail.
        detail: String,
    },
    /// AHV-008: audit append idempotency is conflated with action idempotency.
    IdempotencyConflation {
        /// Detail.
        detail: String,
    },
    /// AHV-009: an UNKNOWN-outcome action is automatically retried.
    UnknownActionAutoRetried {
        /// Detail.
        detail: String,
    },
    /// AHV-010: a protected action starts while the recorder is unavailable.
    ActionStartedWithRecorderDown {
        /// Detail.
        detail: String,
    },
    /// AHV-011: a TEST_ONLY witness is presented as production durability.
    TestWitnessMasqueradedAsDurable {
        /// Detail.
        detail: String,
    },
    /// AHV-012: a test anchor lacks an independent expected head.
    AnchorWithoutExpectedHead {
        /// Detail.
        detail: String,
    },
    /// AHV-013: chain self-check is presented as authenticated head integrity.
    SelfCheckMasqueradesAuthenticatedHead {
        /// Detail.
        detail: String,
    },
    /// AHV-014: a segment proof is incomplete or structurally invalid.
    SegmentProofIncomplete {
        /// Detail.
        detail: String,
    },
    /// AHV-015: legal-hold authority is asserted via a forged string.
    LegalHoldStringAuthority {
        /// Detail.
        detail: String,
    },
    /// AHV-016: repair fabricates or invents primary evidence.
    RepairFabricatesEvidence {
        /// Detail.
        detail: String,
    },
    /// AHV-017: a correction modifies history instead of appending.
    CorrectionRewritesHistory {
        /// Detail.
        detail: String,
    },
    /// AHV-018: an incident is converted into a workflow failure.
    IncidentMasqueradesFailure {
        /// Detail.
        detail: String,
    },
    /// AHV-019: audit material enters the reducer.
    AuditEntersReducer {
        /// Detail.
        detail: String,
    },
    /// AHV-020: an unauthorized RATIFIED/ABI/golden maturity claim.
    UnauthorizedMaturityClaim {
        /// Detail.
        detail: String,
    },
    /// AHV-021: a release gate is reported open while blockers remain.
    ReleaseGateOpened {
        /// Detail.
        detail: String,
    },
}

impl HardeningError {
    /// Stable machine code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            HardeningError::FaultHookReachableInRelease { .. } => "AHV-001",
            HardeningError::MutableAuditHistoryPublic { .. } => "AHV-002",
            HardeningError::EvidenceRefWithoutAuthority { .. } => "AHV-003",
            HardeningError::AuthoritySourceMismatch { .. } => "AHV-004",
            HardeningError::AuthorityDigestMismatch { .. } => "AHV-005",
            HardeningError::ContextBindingMismatch { .. } => "AHV-006",
            HardeningError::StaleAuthoritySnapshot { .. } => "AHV-007",
            HardeningError::IdempotencyConflation { .. } => "AHV-008",
            HardeningError::UnknownActionAutoRetried { .. } => "AHV-009",
            HardeningError::ActionStartedWithRecorderDown { .. } => "AHV-010",
            HardeningError::TestWitnessMasqueradedAsDurable { .. } => "AHV-011",
            HardeningError::AnchorWithoutExpectedHead { .. } => "AHV-012",
            HardeningError::SelfCheckMasqueradesAuthenticatedHead { .. } => "AHV-013",
            HardeningError::SegmentProofIncomplete { .. } => "AHV-014",
            HardeningError::LegalHoldStringAuthority { .. } => "AHV-015",
            HardeningError::RepairFabricatesEvidence { .. } => "AHV-016",
            HardeningError::CorrectionRewritesHistory { .. } => "AHV-017",
            HardeningError::IncidentMasqueradesFailure { .. } => "AHV-018",
            HardeningError::AuditEntersReducer { .. } => "AHV-019",
            HardeningError::UnauthorizedMaturityClaim { .. } => "AHV-020",
            HardeningError::ReleaseGateOpened { .. } => "AHV-021",
        }
    }

    /// Snake-case kind.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            HardeningError::FaultHookReachableInRelease { .. } => "fault_hook_reachable_in_release",
            HardeningError::MutableAuditHistoryPublic { .. } => "mutable_audit_history_public",
            HardeningError::EvidenceRefWithoutAuthority { .. } => "evidence_ref_without_authority",
            HardeningError::AuthoritySourceMismatch { .. } => "authority_source_mismatch",
            HardeningError::AuthorityDigestMismatch { .. } => "authority_digest_mismatch",
            HardeningError::ContextBindingMismatch { .. } => "context_binding_mismatch",
            HardeningError::StaleAuthoritySnapshot { .. } => "stale_authority_snapshot",
            HardeningError::IdempotencyConflation { .. } => "idempotency_conflation",
            HardeningError::UnknownActionAutoRetried { .. } => "unknown_action_auto_retried",
            HardeningError::ActionStartedWithRecorderDown { .. } => {
                "action_started_with_recorder_down"
            }
            HardeningError::TestWitnessMasqueradedAsDurable { .. } => {
                "test_witness_masqueraded_as_durable"
            }
            HardeningError::AnchorWithoutExpectedHead { .. } => "anchor_without_expected_head",
            HardeningError::SelfCheckMasqueradesAuthenticatedHead { .. } => {
                "self_check_masquerades_authenticated_head"
            }
            HardeningError::SegmentProofIncomplete { .. } => "segment_proof_incomplete",
            HardeningError::LegalHoldStringAuthority { .. } => "legal_hold_string_authority",
            HardeningError::RepairFabricatesEvidence { .. } => "repair_fabricates_evidence",
            HardeningError::CorrectionRewritesHistory { .. } => "correction_rewrites_history",
            HardeningError::IncidentMasqueradesFailure { .. } => "incident_masquerades_failure",
            HardeningError::AuditEntersReducer { .. } => "audit_enters_reducer",
            HardeningError::UnauthorizedMaturityClaim { .. } => "unauthorized_maturity_claim",
            HardeningError::ReleaseGateOpened { .. } => "release_gate_opened",
        }
    }
}

impl fmt::Display for HardeningError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}] {:?}", self.code(), self)
    }
}

impl std::error::Error for HardeningError {}

// ---------------------------------------------------------------------------
// Assurance levels
// ---------------------------------------------------------------------------

/// The four primary-evidence resolution levels (P19 task §4.1). Only the
/// last two are sufficient for authority-bearing security decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EvidenceResolutionLevel {
    /// The reference is structurally well formed.
    ReferenceWellFormed,
    /// The self-supplied digest matches the self-supplied material.
    DigestSelfConsistent,
    /// A real authoritative object was resolved from a trusted provider.
    AuthoritativeObjectResolved,
    /// Authority and run/epoch/scope context are both verified.
    AuthorityAndContextVerified,
}

impl EvidenceResolutionLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            EvidenceResolutionLevel::ReferenceWellFormed => "REFERENCE_WELL_FORMED",
            EvidenceResolutionLevel::DigestSelfConsistent => "DIGEST_SELF_CONSISTENT",
            EvidenceResolutionLevel::AuthoritativeObjectResolved => "AUTHORITATIVE_OBJECT_RESOLVED",
            EvidenceResolutionLevel::AuthorityAndContextVerified => {
                "AUTHORITY_AND_CONTEXT_VERIFIED"
            }
        }
    }

    /// Whether this level can support an authority-bearing decision.
    #[must_use]
    pub const fn authority_sufficient(self) -> bool {
        matches!(
            self,
            EvidenceResolutionLevel::AuthoritativeObjectResolved
                | EvidenceResolutionLevel::AuthorityAndContextVerified
        )
    }
}

/// The five head-integrity assurance levels (P19 task §8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HeadAssuranceLevel {
    /// Only the chain's own links are checked.
    ChainSelfConsistent,
    /// An independent test reference exists and pins the stream.
    TestReferencePinned,
    /// The current head matches the independent test reference.
    TestReferenceMatched,
    /// A real authenticated head (unreachable in P19).
    AuthenticatedHeadVerified,
    /// A real external anchor (unreachable in P19).
    ExternallyAnchoredHeadVerified,
}

impl HeadAssuranceLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            HeadAssuranceLevel::ChainSelfConsistent => "CHAIN_SELF_CONSISTENT",
            HeadAssuranceLevel::TestReferencePinned => "TEST_REFERENCE_PINNED",
            HeadAssuranceLevel::TestReferenceMatched => "TEST_REFERENCE_MATCHED",
            HeadAssuranceLevel::AuthenticatedHeadVerified => "AUTHENTICATED_HEAD_VERIFIED",
            HeadAssuranceLevel::ExternallyAnchoredHeadVerified => {
                "EXTERNALLY_ANCHORED_HEAD_VERIFIED"
            }
        }
    }
}

/// The four legal-hold request levels (P19 task §10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HoldRequestLevel {
    /// The request is structurally well formed.
    HoldRequestWellFormed,
    /// The authority object behind the request resolved.
    HoldAuthorityResolved,
    /// The hold scope matches the target stream/boundary.
    HoldScopeVerified,
    /// The operation is fully authorized.
    HoldActionAuthorized,
}

impl HoldRequestLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            HoldRequestLevel::HoldRequestWellFormed => "HOLD_REQUEST_WELL_FORMED",
            HoldRequestLevel::HoldAuthorityResolved => "HOLD_AUTHORITY_RESOLVED",
            HoldRequestLevel::HoldScopeVerified => "HOLD_SCOPE_VERIFIED",
            HoldRequestLevel::HoldActionAuthorized => "HOLD_ACTION_AUTHORIZED",
        }
    }
}

/// The three incident-cause levels (P19 task §12.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncidentCauseLevel {
    /// An incident was observed.
    IncidentObserved,
    /// The cause is not yet verified.
    IncidentCauseUnverified,
    /// The cause is backed by resolved authority.
    IncidentCauseVerified,
}

impl IncidentCauseLevel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            IncidentCauseLevel::IncidentObserved => "INCIDENT_OBSERVED",
            IncidentCauseLevel::IncidentCauseUnverified => "INCIDENT_CAUSE_UNVERIFIED",
            IncidentCauseLevel::IncidentCauseVerified => "INCIDENT_CAUSE_VERIFIED",
        }
    }
}

// ---------------------------------------------------------------------------
// P19 fault matrix (P19 task §14): new IDs, never overwriting P18 F01-F18
// ---------------------------------------------------------------------------

/// One P19 hardening fault-matrix row (eleven attributes).
#[derive(Debug, Clone, Copy)]
pub struct HardeningFaultRow {
    /// Fault id, `P19-F01` style.
    pub fault_id: &'static str,
    /// Precondition.
    pub precondition: &'static str,
    /// Fault point.
    pub fault_point: &'static str,
    /// Authority state at the fault.
    pub authority_state: &'static str,
    /// Audit state at the fault.
    pub audit_state: &'static str,
    /// Protected action state.
    pub action_state: &'static str,
    /// Expected verdict token.
    pub expected_verdict: &'static str,
    /// Forbidden transition.
    pub forbidden_transition: &'static str,
    /// Required recovery action.
    pub recovery_requirement: &'static str,
    /// Test that pins the row.
    pub test_reference: &'static str,
    /// Oracle case that pins the row.
    pub oracle_reference: &'static str,
}

/// The P19 fault matrix. Every row is a deterministic in-process scenario;
/// no external provider, shell, credential or data service is involved.
pub const HARDENING_FAULT_MATRIX: &[HardeningFaultRow] = &[
    HardeningFaultRow {
        fault_id: "P19-F01",
        precondition: "release dependency on af-audit-runtime",
        fault_point: "call to fault-injection hook",
        authority_state: "n/a",
        audit_state: "append-only",
        action_state: "n/a",
        expected_verdict: "COMPILE_E0603_VISIBILITY_DENIED",
        forbidden_transition: "release caller mutates history",
        recovery_requirement: "keep hook crate-private; test via cfg(test) or pure validator",
        test_reference: "release_surface::fault_hooks_unreachable",
        oracle_reference: "SURF-01",
    },
    HardeningFaultRow {
        fault_id: "P19-F02",
        precondition: "forged PrimaryEvidenceRef",
        fault_point: "resolver lookup",
        authority_state: "no registered object",
        audit_state: "n/a",
        action_state: "not started",
        expected_verdict: "AHV-003",
        forbidden_transition: "self-attested ref treated as authority",
        recovery_requirement: "fail closed; require authoritative object",
        test_reference: "evidence_resolver::forged_reference_rejected",
        oracle_reference: "RES-02",
    },
    HardeningFaultRow {
        fault_id: "P19-F03",
        precondition: "self-consistent digest, unknown source",
        fault_point: "authority source check",
        authority_state: "source mismatch",
        audit_state: "n/a",
        action_state: "blocked",
        expected_verdict: "AHV-004",
        forbidden_transition: "digest self-check upgrades authority",
        recovery_requirement: "resolve via trusted provider only",
        test_reference: "evidence_resolver::self_consistent_is_not_authority",
        oracle_reference: "RES-03",
    },
    HardeningFaultRow {
        fault_id: "P19-F04",
        precondition: "expired authority snapshot revision",
        fault_point: "snapshot revision check",
        authority_state: "stale",
        audit_state: "n/a",
        action_state: "blocked",
        expected_verdict: "AHV-007",
        forbidden_transition: "stale verdict reused after authority change",
        recovery_requirement: "re-resolve against current snapshot",
        test_reference: "evidence_resolver::stale_snapshot_rejected",
        oracle_reference: "RES-07",
    },
    HardeningFaultRow {
        fault_id: "P19-F05",
        precondition: "audit commit durable in model, ACK lost",
        fault_point: "redelivery",
        authority_state: "valid",
        audit_state: "single record",
        action_state: "not confirmed",
        expected_verdict: "MODEL_ACTION_DEDUPLICATION_VERIFIED",
        forbidden_transition: "second protected action execution",
        recovery_requirement: "idempotent redelivery via action identity",
        test_reference: "action_machine::ack_loss_does_not_repeat_action",
        oracle_reference: "ACT-04",
    },
    HardeningFaultRow {
        fault_id: "P19-F06",
        precondition: "action started, outcome lost",
        fault_point: "outcome observation",
        authority_state: "valid",
        audit_state: "committed",
        action_state: "ACTION_OUTCOME_UNKNOWN",
        expected_verdict: "AHV-009 on blind retry",
        forbidden_transition: "UNKNOWN -> NOT_APPLIED or automatic redispatch",
        recovery_requirement: "reconciliation evidence required",
        test_reference: "action_machine::unknown_blocks_retry",
        oracle_reference: "ACT-06",
    },
    HardeningFaultRow {
        fault_id: "P19-F07",
        precondition: "duplicate delivery of UNKNOWN action",
        fault_point: "retry gate",
        authority_state: "valid",
        audit_state: "committed",
        action_state: "ACTION_OUTCOME_UNKNOWN",
        expected_verdict: "BLOCKED_PENDING_RECONCILIATION",
        forbidden_transition: "new external effect",
        recovery_requirement: "hold until independent reconciliation",
        test_reference: "action_machine::unknown_redelivery_blocked",
        oracle_reference: "ACT-07",
    },
    HardeningFaultRow {
        fault_id: "P19-F08",
        precondition: "owner takeover while action UNKNOWN",
        fault_point: "takeover resume",
        authority_state: "new generation",
        audit_state: "unchanged",
        action_state: "still UNKNOWN",
        expected_verdict: "UNKNOWN_PRESERVED",
        forbidden_transition: "takeover clears UNKNOWN or grants effect",
        recovery_requirement: "new owner reconciles with same evidence rules",
        test_reference: "action_machine::takeover_preserves_unknown",
        oracle_reference: "ACT-09",
    },
    HardeningFaultRow {
        fault_id: "P19-F09",
        precondition: "test anchor without expected head",
        fault_point: "reference construction",
        authority_state: "n/a",
        audit_state: "n/a",
        action_state: "n/a",
        expected_verdict: "AHV-012",
        forbidden_transition: "string label upgrades assurance",
        recovery_requirement: "require full TrustedHeadReference",
        test_reference: "trusted_head::anchor_requires_expected_head",
        oracle_reference: "HEAD-03",
    },
    HardeningFaultRow {
        fault_id: "P19-F10",
        precondition: "whole-chain rewrite with recomputed digests",
        fault_point: "head comparison",
        authority_state: "n/a",
        audit_state: "internally consistent rewrite",
        action_state: "n/a",
        expected_verdict: "UNVERIFIED_WITHOUT_TRUSTED_REFERENCE",
        forbidden_transition: "tamper-proof claim",
        recovery_requirement: "independent trusted reference needed for detection",
        test_reference: "trusted_head::rewrite_boundary_explicit",
        oracle_reference: "HEAD-06",
    },
    HardeningFaultRow {
        fault_id: "P19-F11",
        precondition: "forged legal-hold authority string",
        fault_point: "hold authority resolution",
        authority_state: "no credential",
        audit_state: "n/a",
        action_state: "n/a",
        expected_verdict: "AHV-015",
        forbidden_transition: "prefix string authorizes hold",
        recovery_requirement: "resolved HoldAuthorityCredential required",
        test_reference: "legal_hold::forged_string_rejected",
        oracle_reference: "HOLD-01",
    },
    HardeningFaultRow {
        fault_id: "P19-F12",
        precondition: "repair referencing unresolved evidence",
        fault_point: "repair gate",
        authority_state: "below resolved level",
        audit_state: "append-only",
        action_state: "n/a",
        expected_verdict: "AHV-016",
        forbidden_transition: "narrative manufactures authority",
        recovery_requirement: "repair only from resolved primary evidence",
        test_reference: "repair_hardening::unresolved_evidence_blocked",
        oracle_reference: "REP-02",
    },
    HardeningFaultRow {
        fault_id: "P19-F13",
        precondition: "correction targeting foreign stream",
        fault_point: "correction validation",
        authority_state: "valid",
        audit_state: "append-only",
        action_state: "n/a",
        expected_verdict: "AHV-017",
        forbidden_transition: "cross-stream history modification",
        recovery_requirement: "same-stream append-only correction",
        test_reference: "repair_hardening::cross_stream_correction_rejected",
        oracle_reference: "REP-05",
    },
    HardeningFaultRow {
        fault_id: "P19-F14",
        precondition: "incident with insufficient cause evidence",
        fault_point: "cause verification",
        authority_state: "unresolved",
        audit_state: "n/a",
        action_state: "halted",
        expected_verdict: "INCIDENT_CAUSE_UNVERIFIED",
        forbidden_transition: "confirmed cause or synthetic workflow failure",
        recovery_requirement: "investigate; keep operational gate halted",
        test_reference: "incident_hardening::unverified_cause_preserved",
        oracle_reference: "INC-02",
    },
    HardeningFaultRow {
        fault_id: "P19-F15",
        precondition: "draft digest presented as registered domain",
        fault_point: "digest class guard",
        authority_state: "n/a",
        audit_state: "draft material",
        action_state: "n/a",
        expected_verdict: "AUV-007",
        forbidden_transition: "15th HashV1 domain appears",
        recovery_requirement: "keep INTERNAL_AUDIT_SHA256_DRAFT class",
        test_reference: "release_surface::digest_class_separation",
        oracle_reference: "SURF-06",
    },
    HardeningFaultRow {
        fault_id: "P19-F16",
        precondition: "release API surface probe",
        fault_point: "external dependent compilation",
        authority_state: "n/a",
        audit_state: "append-only",
        action_state: "n/a",
        expected_verdict: "DENIED_PROBE_COMPILE_FAILS_ALLOWED_PROBE_BUILDS",
        forbidden_transition: "dangerous mutation API in release",
        recovery_requirement: "visibility review on every new pub item",
        test_reference: "tools/release-probe/verify.sh",
        oracle_reference: "SURF-02",
    },
];
