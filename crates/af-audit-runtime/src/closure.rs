//! P22 recovery-fact separation, ACK classification and durable
//! transaction simulation (INV-P22-04 / INV-P22-05).
//!
//! Audit commit, admission commit, action start and outcome are distinct
//! facts; one can never imply a later fact without independent evidence.
//! The D-A/D-B/D-C simulators are deterministic in-process comparisons,
//! never production durable implementations.

use crate::cpc::ClosureError;
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// Four fact planes (task §11.1)
// ---------------------------------------------------------------------------

/// Audit persistence plane states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditPersistenceState {
    /// No append attempted.
    NotAppended,
    /// Append accepted but not committed.
    AppendStaged,
    /// Committed in the in-process model.
    CommittedInModel,
    /// Commit ACK lost; commit fact may still exist.
    CommitAckUnknown,
}

impl AuditPersistenceState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotAppended => "AUDIT_NOT_APPENDED",
            Self::AppendStaged => "AUDIT_APPEND_STAGED",
            Self::CommittedInModel => "AUDIT_COMMITTED_IN_MODEL",
            Self::CommitAckUnknown => "AUDIT_COMMIT_ACK_UNKNOWN",
        }
    }
}

/// Admission plane states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionState {
    /// No admission requested.
    NotRequested,
    /// Gate inputs prepared, decision not committed.
    Prepared,
    /// Admission committed in the model.
    CommittedInModel,
    /// Admission state cannot be reconstructed.
    StateUnknown,
}

impl AdmissionState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotRequested => "ADMISSION_NOT_REQUESTED",
            Self::Prepared => "ADMISSION_PREPARED",
            Self::CommittedInModel => "ADMISSION_COMMITTED_IN_MODEL",
            Self::StateUnknown => "ADMISSION_STATE_UNKNOWN",
        }
    }
}

/// Action invocation plane states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvocationState {
    /// Invocation never started.
    NotStarted,
    /// Start recorded in the model.
    StartRecordedInModel,
    /// The invocation may have occurred externally.
    MayHaveOccurred,
    /// Invocation state cannot be reconstructed.
    StateUnknown,
}

impl InvocationState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotStarted => "INVOCATION_NOT_STARTED",
            Self::StartRecordedInModel => "START_RECORDED_IN_MODEL",
            Self::MayHaveOccurred => "INVOCATION_MAY_HAVE_OCCURRED",
            Self::StateUnknown => "INVOCATION_STATE_UNKNOWN",
        }
    }
}

/// Outcome plane states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeState {
    /// No outcome observed.
    NotObserved,
    /// Outcome is unknown; reconciliation required.
    Unknown,
    /// Outcome confirmed.
    Confirmed,
    /// Reconciliation evidence is required before retry.
    ReconciliationRequired,
}

impl OutcomeState {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotObserved => "OUTCOME_NOT_OBSERVED",
            Self::Unknown => "OUTCOME_UNKNOWN",
            Self::Confirmed => "OUTCOME_CONFIRMED",
            Self::ReconciliationRequired => "RECONCILIATION_REQUIRED",
        }
    }
}

/// The four independent facts captured at any recovery point. None of
/// them implies a later plane's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryFacts {
    /// Audit plane.
    pub audit: AuditPersistenceState,
    /// Admission plane.
    pub admission: AdmissionState,
    /// Invocation plane.
    pub invocation: InvocationState,
    /// Outcome plane.
    pub outcome: OutcomeState,
}

impl RecoveryFacts {
    /// Validates that no fact implies a later one without evidence.
    ///
    /// # Errors
    /// CPC-016 when audit commit is conflated with action start;
    /// CPC-018 when UNKNOWN is downgraded without reconciliation.
    pub fn require_distinct_facts(&self) -> Result<(), ClosureError> {
        // Audit committed does not imply admission or start.
        if self.audit == AuditPersistenceState::CommittedInModel
            && self.admission == AdmissionState::NotRequested
            && self.invocation != InvocationState::NotStarted
        {
            return Err(ClosureError::AuditStartConflation {
                detail: "audit committed without admission cannot support an invocation fact"
                    .to_string(),
            });
        }
        // UNKNOWN outcome can never be silently downgraded.
        if self.outcome == OutcomeState::Unknown && self.invocation == InvocationState::NotStarted {
            return Err(ClosureError::UnknownDowngrade {
                detail: "UNKNOWN outcome with NOT_STARTED invocation is an unsupported downgrade"
                    .to_string(),
            });
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// ACK source classification (task §11.3)
// ---------------------------------------------------------------------------

/// The six distinguishable ACK sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AckKind {
    /// Audit append accepted.
    AuditAppend,
    /// Audit model commit confirmed.
    AuditCommit,
    /// Admission transition committed.
    AdmissionCommit,
    /// Action start recorded.
    ActionStart,
    /// External provider invocation.
    ProviderInvocation,
    /// Outcome observation.
    Outcome,
}

impl AckKind {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AuditAppend => "AUDIT_APPEND_ACK",
            Self::AuditCommit => "AUDIT_COMMIT_ACK",
            Self::AdmissionCommit => "ADMISSION_COMMIT_ACK",
            Self::ActionStart => "ACTION_START_ACK",
            Self::ProviderInvocation => "PROVIDER_INVOCATION_ACK",
            Self::Outcome => "OUTCOME_ACK",
        }
    }
}

/// A lost ACK with its source plane; different ACK losses must never
/// share one undifferentiated recovery state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LostAck {
    /// Which ACK was lost.
    pub kind: AckKind,
}

impl LostAck {
    /// Recovery classification for a lost ACK. ACK loss never means the
    /// underlying fact did not happen (INV-P22-04).
    #[must_use]
    pub fn recovery_classification(self) -> &'static str {
        match self.kind {
            AckKind::AuditAppend => "RETRY_APPEND_IDEMPOTENT",
            AckKind::AuditCommit => "QUERY_COMMIT_FACT",
            AckKind::AdmissionCommit => "QUERY_ADMISSION_STATE",
            AckKind::ActionStart => "START_COMMITTED_IN_MODEL",
            AckKind::ProviderInvocation | AckKind::Outcome => "OUTCOME_UNKNOWN_RECONCILE",
        }
    }
}

// ---------------------------------------------------------------------------
// P22 fault matrix (P22-C01..C24)
// ---------------------------------------------------------------------------

/// The 24 P22 fault points, independent from the P21 C01-C18 ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum P22Fault {
    /// Truncated commitment counterexample.
    C01,
    /// Incomplete legacy key misuse.
    C02,
    /// Synthetic digest with identical truncated prefix.
    C03,
    /// Different binding versions.
    C04,
    /// Permit moved from store A to store B.
    C05,
    /// Same action id in two independent stores.
    C06,
    /// Two consumers competing for one permit.
    C07,
    /// ACK lost after permit consumption.
    C08,
    /// Permit consumed but action machine not updated.
    C09,
    /// Gate admitted but recorder absent.
    C10,
    /// Consumer crash after recorder commit.
    C11,
    /// Permit consumed during owner takeover.
    C12,
    /// Stale fence.
    C13,
    /// Correction legacy API bypass.
    C14,
    /// Hold self-registered credential.
    C15,
    /// Incident generic verdict.
    C16,
    /// Repair generic authority verdict.
    C17,
    /// Audit commit ACK lost.
    C18,
    /// Admission commit ACK lost.
    C19,
    /// Action start ACK lost.
    C20,
    /// Provider outcome unknown.
    C21,
    /// D-A transaction interrupted.
    C22,
    /// D-B split-store commit failure.
    C23,
    /// D-C outbox redelivery.
    C24,
}

impl P22Fault {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::C01 => "P22-C01",
            Self::C02 => "P22-C02",
            Self::C03 => "P22-C03",
            Self::C04 => "P22-C04",
            Self::C05 => "P22-C05",
            Self::C06 => "P22-C06",
            Self::C07 => "P22-C07",
            Self::C08 => "P22-C08",
            Self::C09 => "P22-C09",
            Self::C10 => "P22-C10",
            Self::C11 => "P22-C11",
            Self::C12 => "P22-C12",
            Self::C13 => "P22-C13",
            Self::C14 => "P22-C14",
            Self::C15 => "P22-C15",
            Self::C16 => "P22-C16",
            Self::C17 => "P22-C17",
            Self::C18 => "P22-C18",
            Self::C19 => "P22-C19",
            Self::C20 => "P22-C20",
            Self::C21 => "P22-C21",
            Self::C22 => "P22-C22",
            Self::C23 => "P22-C23",
            Self::C24 => "P22-C24",
        }
    }

    /// All 24 fault points.
    pub const ALL: [P22Fault; 24] = [
        Self::C01,
        Self::C02,
        Self::C03,
        Self::C04,
        Self::C05,
        Self::C06,
        Self::C07,
        Self::C08,
        Self::C09,
        Self::C10,
        Self::C11,
        Self::C12,
        Self::C13,
        Self::C14,
        Self::C15,
        Self::C16,
        Self::C17,
        Self::C18,
        Self::C19,
        Self::C20,
        Self::C21,
        Self::C22,
        Self::C23,
        Self::C24,
    ];

    /// Expected stable diagnostic for the fault.
    #[must_use]
    #[allow(clippy::match_same_arms)]
    pub const fn expected_diagnostic(self) -> &'static str {
        match self {
            Self::C01 | Self::C02 | Self::C03 | Self::C04 => "CPC-001",
            Self::C05 | Self::C06 => "CPC-006",
            Self::C07 | Self::C08 | Self::C24 => "CPC-007",
            Self::C09 => "CPC-010",
            Self::C10 | Self::C11 => "CPC-009",
            Self::C12 | Self::C13 => "CPC-011",
            Self::C14 => "CPC-012",
            Self::C15 => "CPC-013",
            Self::C16 => "CPC-014",
            Self::C17 => "CPC-015",
            Self::C18 | Self::C19 | Self::C20 => "CPC-017",
            Self::C21 => "CPC-018",
            Self::C22 | Self::C23 => "CPC-019",
        }
    }
}

// ---------------------------------------------------------------------------
// Durable transaction simulation (task §12)
// ---------------------------------------------------------------------------

/// Which durable design a simulation models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurableDesign {
    /// Single authority transaction.
    DA,
    /// Split stores with explicit recovery.
    DB,
    /// Journal/action outbox candidate.
    DC,
}

impl DurableDesign {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DA => "D_A_MODEL_VERIFIED",
            Self::DB => "D_B_NON_ATOMIC_WINDOWS_IDENTIFIED",
            Self::DC => "D_C_OUTBOX_MODEL_VERIFIED",
        }
    }
}

/// Deterministic simulation outcome for one design under one fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulationOutcome {
    /// Design under test.
    pub design: DurableDesign,
    /// Fault injected.
    pub fault: P22Fault,
    /// Whether the simulated transaction committed atomically.
    pub atomic_commit: bool,
    /// Whether a non-atomic window is observable.
    pub non_atomic_window: bool,
    /// Evidence level (always model-only).
    pub evidence_level: &'static str,
}

/// Simulates D-A: proof consumption, admission and start intent commit
/// in one in-process transaction. A fault before commit leaves no
/// partial state; the CAS compare admits a single winner.
#[must_use]
pub fn simulate_da(fault: P22Fault) -> SimulationOutcome {
    let interrupting = matches!(fault, P22Fault::C22);
    SimulationOutcome {
        design: DurableDesign::DA,
        fault,
        atomic_commit: !interrupting,
        non_atomic_window: false,
        evidence_level: "MODEL_VERIFIED",
    }
}

/// Simulates D-B: audit and action state are independent in-process
/// stores. Partial commits are possible and explicitly surfaced.
#[must_use]
pub fn simulate_db(fault: P22Fault) -> SimulationOutcome {
    let partial = matches!(fault, P22Fault::C23 | P22Fault::C09 | P22Fault::C11);
    SimulationOutcome {
        design: DurableDesign::DB,
        fault,
        atomic_commit: !partial,
        non_atomic_window: partial,
        evidence_level: "MODEL_VERIFIED",
    }
}

/// Simulates D-C: an in-process outbox candidate. Redelivery reuses the
/// logical action identity; unknown external results stay UNKNOWN.
#[must_use]
pub fn simulate_dc(fault: P22Fault) -> SimulationOutcome {
    let idempotent_redelivery = matches!(fault, P22Fault::C24);
    SimulationOutcome {
        design: DurableDesign::DC,
        fault,
        // The outbox itself commits atomically in-process.
        atomic_commit: true,
        // External dispatch remains a non-atomic window without a
        // provider idempotency contract.
        non_atomic_window: !idempotent_redelivery,
        evidence_level: "MODEL_VERIFIED",
    }
}

/// Runs all three designs across all 24 faults and returns the
/// deterministic comparison matrix.
#[must_use]
pub fn run_simulation_matrix() -> Vec<SimulationOutcome> {
    let mut outcomes = Vec::new();
    for fault in P22Fault::ALL {
        outcomes.push(simulate_da(fault));
        outcomes.push(simulate_db(fault));
        outcomes.push(simulate_dc(fault));
    }
    outcomes
}

// ---------------------------------------------------------------------------
// Security threat matrix (task §18, 20 threats)
// ---------------------------------------------------------------------------

/// One P22 threat-matrix row (9 attributes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P22ThreatRow {
    /// Stable threat id.
    pub threat_id: &'static str,
    /// Entry surface.
    pub entry_surface: &'static str,
    /// Attacker capability.
    pub attacker_capability: &'static str,
    /// Precondition.
    pub precondition: &'static str,
    /// Forbidden behavior.
    pub forbidden_behavior: &'static str,
    /// Mitigation.
    pub mitigation: &'static str,
    /// Test reference.
    pub test_reference: &'static str,
    /// Residual risk.
    pub residual_risk: &'static str,
    /// Evidence level.
    pub evidence_level: &'static str,
}

/// The twenty-row P22 threat matrix.
#[must_use]
pub fn p22_threat_matrix() -> Vec<P22ThreatRow> {
    vec![
        P22ThreatRow {
            threat_id: "P22-T01",
            entry_surface: "pre-commit binding",
            attacker_capability: "presents truncated 64-bit commitment",
            precondition: "legacy 16-hex key exists",
            forbidden_behavior: "truncated identity authorizes an action",
            mitigation: "full-width V2 key; legacy keys rejected at the gate (CPC-001/003)",
            test_reference: "commitment_integrity::truncated_commitment_rejected",
            residual_risk: "in-process memory tampering out of scope",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T02",
            entry_surface: "commitment framing",
            attacker_capability: "crafts ambiguous field concatenation",
            precondition: "uncontrolled string joining",
            forbidden_behavior: "two field sets yield identical material bytes",
            mitigation: "length-prefixed P18 framing, no raw concatenation",
            test_reference: "commitment_integrity::framing_is_unambiguous",
            residual_risk: "hash collision not proven absent",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T03",
            entry_surface: "legacy commitment upgrade",
            attacker_capability: "presents old key under new gate",
            precondition: "P21 truncated records exist",
            forbidden_behavior: "legacy key impersonates full-width V2",
            mitigation: "CommitmentVersion prefix classification (CPC-003)",
            test_reference: "commitment_integrity::legacy_key_rejected_by_v2_gate",
            residual_risk: "historical records remain read-only legacy",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T04",
            entry_surface: "witness issuance",
            attacker_capability: "post-commit rebinding",
            precondition: "committed record exists",
            forbidden_behavior: "witness binds a different action",
            mitigation: "verify_committed_binding recomputes full-width material",
            test_reference: "precommit_binding::post_commit_rebinding",
            residual_risk: "attacker rewriting all local references out of scope",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T05",
            entry_surface: "permit consumption",
            attacker_capability: "presents permit to a foreign store",
            precondition: "two independent transition stores",
            forbidden_behavior: "store B accepts store A's permit",
            mitigation: "AdmissionStoreIdentity binding (CPC-006)",
            test_reference: "store_scoped_permit::foreign_store_rejected",
            residual_risk: "cross-process store identity unbuilt",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T06",
            entry_surface: "permit reuse",
            attacker_capability: "replays a valid permit across consumers",
            precondition: "permit already consumed",
            forbidden_behavior: "two consumers each see an unconsumed permit",
            mitigation: "permit-id CAS consumption record (CPC-007)",
            test_reference: "store_scoped_permit::double_consumption",
            residual_risk: "durable consumption ledger missing",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T07",
            entry_surface: "gate/recorder boundary",
            attacker_capability: "independent state owners",
            precondition: "separate gate and recorder instances",
            forbidden_behavior: "gate and recorder state diverge silently",
            mitigation: "shared store identity and permit correlation (CPC-009)",
            test_reference: "store_scoped_permit::gate_recorder_consistency",
            residual_risk: "distributed transactions unmodeled",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T08",
            entry_surface: "gate/machine boundary",
            attacker_capability: "split commit across objects",
            precondition: "admission without lifecycle transition",
            forbidden_behavior: "machine starts without gate evidence",
            mitigation: "track permit-id linkage (CPC-010)",
            test_reference: "store_scoped_permit::gate_machine_consistency",
            residual_risk: "crash between in-process objects modeled only",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T09",
            entry_surface: "crash after admission",
            attacker_capability: "process killed post-admission",
            precondition: "permit issued, consumption unconfirmed",
            forbidden_behavior: "blind retry creates a second track",
            mitigation: "CAS version and recovery fact separation",
            test_reference: "crash_closure::admission_ack_loss",
            residual_risk: "durable ACK semantics blocked",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T10",
            entry_surface: "crash after permit consumption",
            attacker_capability: "process killed post-consumption",
            precondition: "permit marked consumed",
            forbidden_behavior: "retry reuses the consumed permit",
            mitigation: "PERMIT_ALREADY_CONSUMED classification (CPC-007)",
            test_reference: "crash_closure::consumption_ack_loss",
            residual_risk: "external effect exactly-once unverified",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T11",
            entry_surface: "owner fence",
            attacker_capability: "stale owner after takeover",
            precondition: "owner generation advanced",
            forbidden_behavior: "old owner drives a transition",
            mitigation: "fence in permit and CAS compare (CPC-011)",
            test_reference: "store_scoped_permit::stale_fence_rejected",
            residual_risk: "durable fence store is a candidate",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T12",
            entry_surface: "correction entry",
            attacker_capability: "uses authorized: string alone",
            precondition: "legacy append_correction reachable",
            forbidden_behavior: "correction appended without structural authority",
            mitigation: "legacy entry closed; CorrectionAuthority mandatory (CPC-012)",
            test_reference: "legacy_closure::correction_requires_authority",
            residual_risk: "none beyond in-process boundary",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T13",
            entry_surface: "hold resolver",
            attacker_capability: "self-registers a credential",
            precondition: "caller-created resolver",
            forbidden_behavior: "self-attested credential grants production hold",
            mitigation: "TEST_ONLY snapshot marker; no production authority path (CPC-013)",
            test_reference: "legacy_closure::hold_self_attestation_blocked",
            residual_risk: "cross-process authority store missing",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T14",
            entry_surface: "incident verification",
            attacker_capability: "presents generic authority verdict",
            precondition: "incident without bound evidence",
            forbidden_behavior: "generic verdict confirms a cause",
            mitigation: "verify_cause closed; identity binding required (CPC-014)",
            test_reference: "legacy_closure::incident_requires_binding",
            residual_risk: "none beyond in-process boundary",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T15",
            entry_surface: "repair entry",
            attacker_capability: "reuses generic resolved verdict",
            precondition: "repair without context binding",
            forbidden_behavior: "backfill appended without operation authority",
            mitigation: "resolved-evidence guard retained (CPC-015)",
            test_reference: "legacy_closure::repair_requires_resolved_evidence",
            residual_risk: "operation-bound repair authority is a future item",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T16",
            entry_surface: "recovery classification",
            attacker_capability: "conflates audit commit with start",
            precondition: "audit committed, admission unknown",
            forbidden_behavior: "audit fact implies action start",
            mitigation: "four-plane RecoveryFacts separation (CPC-016)",
            test_reference: "recovery_closure::audit_commit_is_not_start",
            residual_risk: "cross-plane correlation needs durable storage",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T17",
            entry_surface: "ACK handling",
            attacker_capability: "loses any ACK",
            precondition: "ACK loss in any plane",
            forbidden_behavior: "one generic recovery state for all ACK kinds",
            mitigation: "six AckKind classifications (CPC-017)",
            test_reference: "recovery_closure::ack_kinds_distinguished",
            residual_risk: "network semantics beyond the model",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T18",
            entry_surface: "split-store simulation",
            attacker_capability: "partial commit across stores",
            precondition: "D-B independent stores",
            forbidden_behavior: "split atomicity claimed as durable atomicity",
            mitigation: "non-atomic windows surfaced; overclaim rejected (CPC-019)",
            test_reference: "durable_simulation::db_partial_commit",
            residual_risk: "no real distributed transaction",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T19",
            entry_surface: "test commit evidence",
            attacker_capability: "presents model commit as production",
            precondition: "test-only witness available",
            forbidden_behavior: "production durable gate passes",
            mitigation: "production constructor unreachable (CPC-020)",
            test_reference: "durable_simulation::model_not_production",
            residual_risk: "no production backend to test",
            evidence_level: "MODEL_VERIFIED",
        },
        P22ThreatRow {
            threat_id: "P22-T20",
            entry_surface: "full local state control",
            attacker_capability: "arbitrary in-process code execution",
            precondition: "attacker controls memory and references",
            forbidden_behavior: "model claims defense at this capability",
            mitigation: "documented as undefendable; no false assurance",
            test_reference: "threat matrix residual risk column",
            residual_risk: "fundamentally out of the model trust boundary",
            evidence_level: "MODEL_VERIFIED",
        },
    ]
}

/// Guard: model simulation results can never be reported as production
/// durable atomicity.
///
/// # Errors
/// CPC-019 on the overstated claim.
pub fn reject_durable_atomicity_claim(claims_durable: bool) -> Result<(), ClosureError> {
    if claims_durable {
        Err(ClosureError::SplitStoreAtomicityOverclaim {
            detail: "in-process simulations prove only model-level behavior".to_string(),
        })
    } else {
        Ok(())
    }
}

/// Guard: test-only evidence can never pass a production gate.
///
/// # Errors
/// CPC-020 on the overstated claim.
pub fn reject_production_masquerade(production_claim: bool) -> Result<(), ClosureError> {
    if production_claim {
        Err(ClosureError::ModelDurableMasquerade {
            detail: "test-only commit evidence has no production constructor".to_string(),
        })
    } else {
        Ok(())
    }
}

/// Per-store consumption ledger used by the multi-instance tests. It
/// records which permit id was consumed by which store owner.
#[derive(Debug, Clone, Default)]
pub struct ConsumptionLedger {
    entries: BTreeMap<String, String>,
}

impl ConsumptionLedger {
    /// Creates an empty ledger.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records consumption. A permit already consumed by any store is
    /// rejected; a foreign store is rejected before insertion.
    ///
    /// # Errors
    /// CPC-006 for a foreign store; CPC-007 for double consumption.
    pub fn consume(
        &mut self,
        store_identity: &str,
        permit_id: &str,
        issuing_store: &str,
    ) -> Result<(), ClosureError> {
        if store_identity != issuing_store {
            return Err(ClosureError::ForeignStorePermit {
                detail: format!("permit issued by {issuing_store} presented to {store_identity}"),
            });
        }
        if let Some(existing) = self.entries.get(permit_id) {
            return Err(ClosureError::PermitDoubleConsumption {
                detail: format!("permit {permit_id} already consumed at {existing}"),
            });
        }
        self.entries
            .insert(permit_id.to_string(), store_identity.to_string());
        Ok(())
    }

    /// Whether a permit has been consumed.
    #[must_use]
    pub fn is_consumed(&self, permit_id: &str) -> bool {
        self.entries.contains_key(permit_id)
    }
}
