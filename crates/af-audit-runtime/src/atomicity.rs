//! Single-process crash atomicity model, recovery classification and
//! the durable-contract preflight (P21, INV-P21-03).
//!
//! The eighteen fault points describe every window between proof
//! validation and outcome observation. Each point has a deterministic
//! recovery classification: no fault ever defaults to NOT_APPLIED, and
//! an unconfirmed start routes to UNKNOWN/reconciliation.
//!
//! Atomicity claims stop at [`SINGLE_PROCESS_MODEL_ATOMICITY`]; durable
//! cross-process atomicity and external exactly-once are explicit blocks.

use crate::admission::{MandatoryGateError, SINGLE_PROCESS_MODEL_ATOMICITY};

/// Recovery classifications (task §10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryClassification {
    /// Evidence proves the action never started.
    KnownNotStarted,
    /// Admission did not reach a committed transition.
    AdmissionIncomplete,
    /// The start transition is committed in the model.
    StartCommittedInModel,
    /// The external outcome is unknown; reconciliation is required.
    OutcomeUnknown,
    /// Independent reconciliation evidence is required before any retry.
    ReconciliationRequired,
    /// Authority/fence must be revalidated before recovery proceeds.
    AuthorityRevalidationRequired,
    /// Recovery state cannot be trusted; fail closed.
    BlockedUntrustedRecoveryState,
}

impl RecoveryClassification {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            RecoveryClassification::KnownNotStarted => "KNOWN_NOT_STARTED",
            RecoveryClassification::AdmissionIncomplete => "ADMISSION_INCOMPLETE",
            RecoveryClassification::StartCommittedInModel => "START_COMMITTED_IN_MODEL",
            RecoveryClassification::OutcomeUnknown => "OUTCOME_UNKNOWN",
            RecoveryClassification::ReconciliationRequired => "RECONCILIATION_REQUIRED",
            RecoveryClassification::AuthorityRevalidationRequired => {
                "AUTHORITY_REVALIDATION_REQUIRED"
            }
            RecoveryClassification::BlockedUntrustedRecoveryState => {
                "BLOCKED_UNTRUSTED_RECOVERY_STATE"
            }
        }
    }

    /// Whether a blind retry is permitted (only when the action is
    /// proven not to have started).
    #[must_use]
    pub const fn blind_retry_allowed(self) -> bool {
        matches!(self, RecoveryClassification::KnownNotStarted)
    }
}

/// The eighteen P21 fault points (task §10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtomicityFault {
    /// Proof passed, consumption not yet reserved.
    C01,
    /// Consumption reserved, admission incomplete.
    C02,
    /// Admission granted, action state not yet updated.
    C03,
    /// Action state updated, ACK lost.
    C04,
    /// Binding established, append not finished.
    C05,
    /// Append finished, crash before commit.
    C06,
    /// Commit finished, witness not issued.
    C07,
    /// Witness issued, action not admitted.
    C08,
    /// Start confirmed, external outcome unknown.
    C09,
    /// Two concurrent requests for the same action id.
    C10,
    /// Same action id, conflicting intents, concurrently.
    C11,
    /// Owner takeover during admission.
    C12,
    /// Stale owner attempts a transition.
    C13,
    /// Recovery lacks proof-consumption state.
    C14,
    /// Recovery lacks the action-start state.
    C15,
    /// New delivery id arrives while the action is UNKNOWN.
    C16,
    /// A committed record is re-bound after commit.
    C17,
    /// A new owner presents an old commit witness.
    C18,
}

impl AtomicityFault {
    /// Stable machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            AtomicityFault::C01 => "P21-C01",
            AtomicityFault::C02 => "P21-C02",
            AtomicityFault::C03 => "P21-C03",
            AtomicityFault::C04 => "P21-C04",
            AtomicityFault::C05 => "P21-C05",
            AtomicityFault::C06 => "P21-C06",
            AtomicityFault::C07 => "P21-C07",
            AtomicityFault::C08 => "P21-C08",
            AtomicityFault::C09 => "P21-C09",
            AtomicityFault::C10 => "P21-C10",
            AtomicityFault::C11 => "P21-C11",
            AtomicityFault::C12 => "P21-C12",
            AtomicityFault::C13 => "P21-C13",
            AtomicityFault::C14 => "P21-C14",
            AtomicityFault::C15 => "P21-C15",
            AtomicityFault::C16 => "P21-C16",
            AtomicityFault::C17 => "P21-C17",
            AtomicityFault::C18 => "P21-C18",
        }
    }

    /// All eighteen fault points in declaration order.
    pub const ALL: [AtomicityFault; 18] = [
        AtomicityFault::C01,
        AtomicityFault::C02,
        AtomicityFault::C03,
        AtomicityFault::C04,
        AtomicityFault::C05,
        AtomicityFault::C06,
        AtomicityFault::C07,
        AtomicityFault::C08,
        AtomicityFault::C09,
        AtomicityFault::C10,
        AtomicityFault::C11,
        AtomicityFault::C12,
        AtomicityFault::C13,
        AtomicityFault::C14,
        AtomicityFault::C15,
        AtomicityFault::C16,
        AtomicityFault::C17,
        AtomicityFault::C18,
    ];
}

/// Deterministic recovery verdict for one fault point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryVerdict {
    /// The fault point.
    pub fault: AtomicityFault,
    /// Recovery classification.
    pub classification: RecoveryClassification,
    /// Stable diagnostic code for the blocking condition.
    pub diagnostic: &'static str,
    /// Whether idempotent redelivery is safe.
    pub idempotent_redelivery_safe: bool,
    /// Human-readable recovery requirement.
    pub recovery_requirement: &'static str,
}

/// Evaluates the deterministic recovery verdict for a fault point.
#[must_use]
#[allow(clippy::enum_glob_use)]
pub fn evaluate_recovery(fault: AtomicityFault) -> RecoveryVerdict {
    use AtomicityFault::*;
    use RecoveryClassification::*;
    let (classification, diagnostic, safe, requirement) = match fault {
        C01 => (
            KnownNotStarted,
            "MGV-002",
            true,
            "re-run mandatory admission; no consumption was reserved",
        ),
        C02 => (
            AdmissionIncomplete,
            "MGV-009",
            false,
            "re-admit through the gate with the same proof; CAS rejects double reservation",
        ),
        C03 => (
            AdmissionIncomplete,
            "MGV-010",
            false,
            "reconcile the transition store before any retry",
        ),
        C04 => (
            StartCommittedInModel,
            "MGV-013",
            true,
            "query the committed state; ACK loss must not be read as not-started",
        ),
        C05 => (
            KnownNotStarted,
            "MGV-006",
            true,
            "rebuild the pre-commit binding and append again",
        ),
        C06 => (
            KnownNotStarted,
            "MGV-013",
            true,
            "the staged append is not a commit; idempotent re-append is safe",
        ),
        C07 => (
            StartCommittedInModel,
            "MGV-008",
            true,
            "re-derive the witness from the committed fact; do not re-run the action",
        ),
        C08 => (
            AdmissionIncomplete,
            "MGV-010",
            false,
            "a witness alone never authorizes; complete mandatory admission",
        ),
        C09 => (
            OutcomeUnknown,
            "MGV-012",
            false,
            "reconcile against the executor; never infer NOT_APPLIED",
        ),
        C10 => (
            ReconciliationRequired,
            "MGV-009",
            false,
            "CAS version compare admits exactly one winner",
        ),
        C11 => (
            BlockedUntrustedRecoveryState,
            "MGV-007",
            false,
            "conflicting intents for one action id are rejected",
        ),
        C12 => (
            AuthorityRevalidationRequired,
            "MGV-011",
            false,
            "the new owner revalidates revision and fence before admission",
        ),
        C13 => (
            AuthorityRevalidationRequired,
            "MGV-011",
            false,
            "stale owner fence fails the CAS compare",
        ),
        C14 => (
            BlockedUntrustedRecoveryState,
            "MGV-014",
            false,
            "without consumption state the recovery is untrusted; fail closed",
        ),
        C15 => (
            BlockedUntrustedRecoveryState,
            "MGV-014",
            false,
            "without the start state no safe retry decision exists",
        ),
        C16 => (
            OutcomeUnknown,
            "MGV-012",
            false,
            "a new delivery id never creates a second logical action",
        ),
        C17 => (
            BlockedUntrustedRecoveryState,
            "MGV-007",
            false,
            "post-commit rebinding is rejected against the committed material",
        ),
        C18 => (
            AuthorityRevalidationRequired,
            "MGV-011",
            false,
            "the new owner needs a freshly bound witness for its revision",
        ),
    };
    RecoveryVerdict {
        fault,
        classification,
        diagnostic,
        idempotent_redelivery_safe: safe,
        recovery_requirement: requirement,
    }
}

// ---------------------------------------------------------------------------
// Durable contract preflight (task §11): candidates only, never production
// ---------------------------------------------------------------------------

/// Evidence status for one durable-contract element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContractStatus {
    /// Proven by the in-process model.
    ModelVerified,
    /// A valid candidate for a future durable contract.
    DurableContractCandidate,
    /// Blocked: the machine contract does not exist yet.
    BlockedMissingMachineContract,
}

impl ContractStatus {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ContractStatus::ModelVerified => "MODEL_VERIFIED",
            ContractStatus::DurableContractCandidate => "DURABLE_CONTRACT_CANDIDATE",
            ContractStatus::BlockedMissingMachineContract => "BLOCKED_MISSING_MACHINE_CONTRACT",
        }
    }
}

/// One durable-state field required by a future cross-process contract
/// (task §11.1). All entries are candidates; none enters a formal AFIDL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableFieldCandidate {
    /// Field name.
    pub field: &'static str,
    /// Current evidence status.
    pub status: ContractStatus,
    /// Why the field has this status.
    pub rationale: &'static str,
}

/// The fifteen durable field candidates with honest status labels.
#[must_use]
#[allow(clippy::enum_glob_use)]
pub fn durable_field_candidates() -> Vec<DurableFieldCandidate> {
    use ContractStatus::*;
    vec![
        DurableFieldCandidate {
            field: "run_id",
            status: ModelVerified,
            rationale: "bound in proof, witness and pre-commit material",
        },
        DurableFieldCandidate {
            field: "execution_epoch",
            status: ModelVerified,
            rationale: "bound across the full admission chain",
        },
        DurableFieldCandidate {
            field: "owner_generation_fence",
            status: DurableContractCandidate,
            rationale: "model fence exists; cross-process fencing needs a durable owner store",
        },
        DurableFieldCandidate {
            field: "protected_action_id",
            status: ModelVerified,
            rationale: "single logical track in the transition store",
        },
        DurableFieldCandidate {
            field: "exact_intent_digest",
            status: ModelVerified,
            rationale: "committed through the pre-commit binding",
        },
        DurableFieldCandidate {
            field: "authority_proof_reference",
            status: ModelVerified,
            rationale: "proof id recorded on the transition record",
        },
        DurableFieldCandidate {
            field: "authority_revision",
            status: ModelVerified,
            rationale: "revalidated at admission and recovery",
        },
        DurableFieldCandidate {
            field: "audit_binding_reference",
            status: DurableContractCandidate,
            rationale: "in-memory commitment; durable persistence is unbuilt",
        },
        DurableFieldCandidate {
            field: "stream_seq_record_digest",
            status: DurableContractCandidate,
            rationale: "committed in the model stream only",
        },
        DurableFieldCandidate {
            field: "commit_generation",
            status: DurableContractCandidate,
            rationale: "monotonic in-process; no durable transaction log",
        },
        DurableFieldCandidate {
            field: "admission_state",
            status: DurableContractCandidate,
            rationale: "CAS store is single-process; durable admission ledger missing",
        },
        DurableFieldCandidate {
            field: "action_start_state",
            status: DurableContractCandidate,
            rationale: "lifecycle state has no durable snapshot contract",
        },
        DurableFieldCandidate {
            field: "outcome_or_unknown",
            status: BlockedMissingMachineContract,
            rationale: "external outcome reconciliation contract does not exist",
        },
        DurableFieldCandidate {
            field: "reconciliation_reference",
            status: BlockedMissingMachineContract,
            rationale: "no provider idempotency contract exists",
        },
        DurableFieldCandidate {
            field: "state_revision_cas_version",
            status: DurableContractCandidate,
            rationale: "CAS semantics proven in-process; durable linearizability unproven",
        },
    ]
}

/// Atomicity design options compared in the preflight (task §11.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableAtomicityOption {
    /// Option label.
    pub option: &'static str,
    /// Short description.
    pub description: &'static str,
    /// Candidate status.
    pub status: ContractStatus,
}

/// The three candidate designs; none is implemented as production state.
#[must_use]
#[allow(clippy::enum_glob_use)]
pub fn durable_atomicity_options() -> Vec<DurableAtomicityOption> {
    use ContractStatus::*;
    vec![
        DurableAtomicityOption {
            option: "D-A",
            description: "single durable transaction commits admission and action state atomically",
            status: DurableContractCandidate,
        },
        DurableAtomicityOption {
            option: "D-B",
            description: "separate audit and action stores with immutable correlation, idempotency and fail-closed recovery",
            status: DurableContractCandidate,
        },
        DurableAtomicityOption {
            option: "D-C",
            description: "journal/action outbox with explicit intent, transitions and reconciliation; never a second canonical journal",
            status: DurableContractCandidate,
        },
    ]
}

/// Guard: the model must never claim durable atomicity.
///
/// # Errors
/// MGV-019 on the overstated claim.
pub fn reject_durable_atomicity_claim(claims_durable: bool) -> Result<(), MandatoryGateError> {
    crate::admission::reject_durable_atomicity_claim(claims_durable)
}

/// The only atomicity claim this model supports.
#[must_use]
pub fn supported_atomicity_claim() -> &'static str {
    SINGLE_PROCESS_MODEL_ATOMICITY
}

// ---------------------------------------------------------------------------
// Security threat matrix (task §17, 16 threats x 10 attributes)
// ---------------------------------------------------------------------------

/// One row of the P21 security threat matrix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreatRow {
    /// Stable threat id.
    pub threat_id: &'static str,
    /// Entry surface under attack.
    pub entry_surface: &'static str,
    /// Attacker capability assumed.
    pub attacker_capability: &'static str,
    /// Precondition for the attack.
    pub precondition: &'static str,
    /// Security boundary relied on.
    pub security_boundary: &'static str,
    /// Forbidden behavior.
    pub forbidden_behavior: &'static str,
    /// Mitigation in the model.
    pub mitigation: &'static str,
    /// Test reference.
    pub test_reference: &'static str,
    /// Residual risk honestly stated.
    pub residual_risk: &'static str,
    /// Evidence level achieved.
    pub evidence_level: &'static str,
}

/// The sixteen-row threat matrix.
#[must_use]
pub fn threat_matrix() -> Vec<ThreatRow> {
    vec![
        ThreatRow {
            threat_id: "P21-T01",
            entry_surface: "release dependent calling protected start",
            attacker_capability: "arbitrary release API calls",
            precondition: "no sealed permit presented",
            security_boundary: "MandatoryActionGate single admission boundary",
            forbidden_behavior: "start counter increases without proof/witness",
            mitigation: "request_start free form removed; permit-only transition API",
            test_reference: "mandatory_gate::legacy_start_entry_is_absent",
            residual_risk: "in-process arbitrary code execution can still mutate memory",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T02",
            entry_surface: "legacy request_start / boolean gate",
            attacker_capability: "calls retained legacy helpers",
            precondition: "a parallel start judge exists",
            security_boundary: "one transition state machine",
            forbidden_behavior: "DualGateVerdict alone authorizes a start",
            mitigation: "gates reduced to diagnostics; permit type required at the transition",
            test_reference: "action_machine::dual_gates_remain_pure_diagnostics",
            residual_risk: "none beyond the documented in-process boundary",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T03",
            entry_surface: "witness issuance",
            attacker_capability: "presents a post-commit action context",
            precondition: "an unrelated committed record exists",
            security_boundary: "pre-commit commitment in record digest",
            forbidden_behavior: "witness binds action B to record committed for action A",
            mitigation: "issue_bound_test_witness verifies the committed idempotency key",
            test_reference: "precommit_binding::post_commit_rebinding_rejected",
            residual_risk: "an attacker rewriting all local state and references is out of scope",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T04",
            entry_surface: "proof consumption",
            attacker_capability: "replays a valid proof",
            precondition: "proof already consumed by action A",
            security_boundary: "ProofUseRegistry + CAS store",
            forbidden_behavior: "one proof authorizes two actions",
            mitigation: "single-use registry rejects cross-action consumption (MGV-004)",
            test_reference: "admission_atomicity::proof_single_use",
            residual_risk: "durable consumption ledger still missing",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T05",
            entry_surface: "permit handling",
            attacker_capability: "copies or delays a permit",
            precondition: "a valid permit was issued",
            security_boundary: "permit/action/context binding + transition record",
            forbidden_behavior: "permit reused for another action or double-consumed",
            mitigation: "require_binding plus permit-id CAS consumption (MGV-004/MGV-005)",
            test_reference: "mandatory_gate::permit_cannot_cross_action",
            residual_risk: "in-process memory tampering remains out of scope",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T06",
            entry_surface: "authority snapshot",
            attacker_capability: "presents a stale revision",
            precondition: "authority moved after proof issuance",
            security_boundary: "revalidate at action start",
            forbidden_behavior: "stale authority starts an action",
            mitigation: "proof revalidation compares revision and object state (MGV-011)",
            test_reference: "mandatory_gate::stale_revision_rejected",
            residual_risk: "cross-process linearization is not provable in memory",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T07",
            entry_surface: "owner fence",
            attacker_capability: "stale owner after takeover",
            precondition: "owner generation advanced",
            security_boundary: "owner generation in proof and permit",
            forbidden_behavior: "old owner drives a transition",
            mitigation: "fence mismatch fails the gate and the CAS compare (C12/C13)",
            test_reference: "admission_atomicity::stale_owner_rejected",
            residual_risk: "durable fence store is a candidate, not built",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T08",
            entry_surface: "concurrent admission",
            attacker_capability: "two threads racing one action id",
            precondition: "same expected CAS version observed",
            security_boundary: "monotonic CAS version",
            forbidden_behavior: "two conflicting transitions commit",
            mitigation: "exactly one CAS compare succeeds; conflict counter records the loser",
            test_reference: "admission_atomicity::cas_single_winner",
            residual_risk: "true parallelism is modeled deterministically, not scheduled",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T09",
            entry_surface: "crash before commit",
            attacker_capability: "process killed in any fault window",
            precondition: "fault points C01/C05/C06",
            security_boundary: "staged vs committed state separation",
            forbidden_behavior: "uncommitted state treated as a start",
            mitigation: "classification KNOWN_NOT_STARTED; idempotent re-admission",
            test_reference: "crash_atomicity::pre_commit_faults",
            residual_risk: "only single-process crash semantics are modeled",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T10",
            entry_surface: "crash after commit",
            attacker_capability: "process killed after the transition",
            precondition: "fault points C04/C07",
            security_boundary: "committed transition record",
            forbidden_behavior: "ACK loss read as not-started causing double execution",
            mitigation: "START_COMMITTED_IN_MODEL classification (MGV-013)",
            test_reference: "crash_atomicity::post_commit_faults",
            residual_risk: "durable ACK semantics require the future backend",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T11",
            entry_surface: "crash after action start",
            attacker_capability: "external effect uncertainty",
            precondition: "fault point C09",
            security_boundary: "UNKNOWN terminal state",
            forbidden_behavior: "automatic retry without reconciliation",
            mitigation: "OUTCOME_UNKNOWN + blind-retry forbidden (MGV-012)",
            test_reference: "crash_atomicity::unknown_blocks_retry",
            residual_risk: "external exactly-once stays unverified",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T12",
            entry_surface: "ACK loss handling",
            attacker_capability: "lost commit ACK",
            precondition: "redelivery after C04",
            security_boundary: "idempotent keys and single action track",
            forbidden_behavior: "a second commit/start on redelivery",
            mitigation: "idempotent redelivery returns the committed track",
            test_reference: "crash_atomicity::ack_loss_redelivery",
            residual_risk: "network semantics beyond the model are unmodeled",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T13",
            entry_surface: "UNKNOWN redelivery",
            attacker_capability: "new delivery id for an UNKNOWN action",
            precondition: "fault point C16",
            security_boundary: "logical action id dedup",
            forbidden_behavior: "new delivery creates a second logical action",
            mitigation: "same action id reuses one track; UNKNOWN blocks retry",
            test_reference: "crash_atomicity::new_delivery_same_track",
            residual_risk: "reconciliation contract remains missing",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T14",
            entry_surface: "owner takeover",
            attacker_capability: "new owner inherits old permits",
            precondition: "generation advanced mid-admission",
            security_boundary: "fence-bound permits and witnesses",
            mitigation: "takeover preserves UNKNOWN and requires revalidation (C12/C18)",
            forbidden_behavior: "takeover clears UNKNOWN or grants old authority",
            test_reference: "crash_atomicity::takeover_requires_revalidation",
            residual_risk: "durable owner store not implemented",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T15",
            entry_surface: "test-only commit evidence",
            attacker_capability: "presents TEST_COMMIT_WITNESSED as durable",
            precondition: "production gate evaluation",
            security_boundary: "unreachable production commit level",
            forbidden_behavior: "test evidence passes a production gate",
            mitigation: "production_durable_witness always errors (MGV-018)",
            test_reference: "commit_witness::production_constructor_blocked",
            residual_risk: "no real durable backend exists to test against",
            evidence_level: "MODEL_VERIFIED",
        },
        ThreatRow {
            threat_id: "P21-T16",
            entry_surface: "audit record as authority",
            attacker_capability: "uses an audit record as effect authority",
            precondition: "a committed audit record exists",
            security_boundary: "separation of audit, grant and journal planes",
            forbidden_behavior: "audit mints grants, drives the reducer or synthesizes failures",
            mitigation: "cross-plane guards retained (AUV-016/AUV-017/AUV-002)",
            test_reference: "cross_plane and static_surface suites",
            residual_risk: "none beyond the in-process trust boundary",
            evidence_level: "MODEL_VERIFIED",
        },
    ]
}
