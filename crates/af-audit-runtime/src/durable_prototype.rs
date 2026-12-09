//! P25 durable prototype admission preflight (contract only).
//!
//! No storage backend is implemented or connected. This module defines the
//! minimum durable state, the fifteen transaction-contract questions and
//! the constrained local-prototype candidate, then returns one of three
//! admission verdicts. `DURABLE_BACKEND_APPROVED` and
//! `PRODUCTION_DURABILITY_VERIFIED` are intentionally unreachable.

use crate::ftv::FreshnessTransactionError;

/// Admission verdict for a constrained local durable prototype.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrototypeAdmissionVerdict {
    /// The contract is complete enough for human review (no implementation).
    PrototypeContractReadyForReview,
    /// The contract exists but required machine sources are still missing.
    PrototypeContractPartial,
    /// Durable admission is blocked.
    PrototypeBlocked,
}

impl PrototypeAdmissionVerdict {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PrototypeContractReadyForReview => "PROTOTYPE_CONTRACT_READY_FOR_REVIEW",
            Self::PrototypeContractPartial => "PROTOTYPE_CONTRACT_PARTIAL",
            Self::PrototypeBlocked => "PROTOTYPE_BLOCKED",
        }
    }
}

/// Status of one minimum durable state candidate (spec §10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurableFieldStatus {
    /// A model type exists but no durable machine contract.
    ModelOnly,
    /// Blocked on a missing normative/machine source.
    BlockedMissingMachineContract,
}

/// One minimum durable state row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableStateCandidate {
    /// Field name from the twenty-item minimum set.
    pub field: &'static str,
    /// Current evidence status.
    pub status: DurableFieldStatus,
    /// Concrete remaining blocker.
    pub blocker: &'static str,
}

/// The twenty minimum durable state fields, all internal candidates.
#[must_use]
pub fn minimum_durable_state_candidates() -> Vec<DurableStateCandidate> {
    let blocked = DurableFieldStatus::BlockedMissingMachineContract;
    let model = DurableFieldStatus::ModelOnly;
    vec![
        DurableStateCandidate {
            field: "durable_store_identity",
            status: blocked,
            blocker: "cross-process identity store",
        },
        DurableStateCandidate {
            field: "store_authority_provenance",
            status: blocked,
            blocker: "trusted root absent",
        },
        DurableStateCandidate {
            field: "store_generation",
            status: model,
            blocker: "durable generation lineage",
        },
        DurableStateCandidate {
            field: "owner_generation_fence",
            status: model,
            blocker: "cross-process fence authority",
        },
        DurableStateCandidate {
            field: "transaction_identity",
            status: model,
            blocker: "durable transaction log",
        },
        DurableStateCandidate {
            field: "cas_state_revision",
            status: model,
            blocker: "persistent CAS storage",
        },
        DurableStateCandidate {
            field: "protected_action_id",
            status: model,
            blocker: "action state machine contract",
        },
        DurableStateCandidate {
            field: "exact_intent_commitment",
            status: model,
            blocker: "normative encoding",
        },
        DurableStateCandidate {
            field: "primary_evidence_reference",
            status: model,
            blocker: "evidence machine contract",
        },
        DurableStateCandidate {
            field: "authority_revision",
            status: model,
            blocker: "durable authority store",
        },
        DurableStateCandidate {
            field: "proof_consumption_state",
            status: model,
            blocker: "durable consumption ledger",
        },
        DurableStateCandidate {
            field: "permit_consumption_state",
            status: model,
            blocker: "durable permit ledger",
        },
        DurableStateCandidate {
            field: "admission_state",
            status: model,
            blocker: "persistent admission record",
        },
        DurableStateCandidate {
            field: "action_start_intent",
            status: model,
            blocker: "persistent intent store",
        },
        DurableStateCandidate {
            field: "audit_commit_reference",
            status: model,
            blocker: "durable audit stream",
        },
        DurableStateCandidate {
            field: "audit_commit_witness",
            status: blocked,
            blocker: "no production witness",
        },
        DurableStateCandidate {
            field: "outcome_unknown",
            status: blocked,
            blocker: "reconciliation contract",
        },
        DurableStateCandidate {
            field: "reconciliation_reference",
            status: blocked,
            blocker: "provider idempotency contract",
        },
        DurableStateCandidate {
            field: "recovery_lineage",
            status: blocked,
            blocker: "cross-process recovery contract",
        },
        DurableStateCandidate {
            field: "encoding_schema_version",
            status: model,
            blocker: "formal AFIDL/ABI not allocated",
        },
    ]
}

/// The constrained local durable prototype candidate. Describes required
/// capabilities only; P25 must not implement or connect the backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDurablePrototypeAdmissionCandidate {
    /// Allowed storage backend class.
    pub storage_backend_candidate: &'static str,
    /// Whether new external dependencies would be required (none approved).
    pub external_dependency_required: bool,
    /// Allowed on-disk directory scope (test data only).
    pub allowed_directory_scope: &'static str,
    /// Test data lifecycle rule.
    pub test_data_lifecycle: &'static str,
    /// Resource budget.
    pub resource_budget: &'static str,
    /// Required atomic commit capability.
    pub atomic_commit_requirement: &'static str,
    /// Required sync/fsync semantics.
    pub sync_fsync_requirement: &'static str,
    /// Required CAS/fence capability.
    pub cas_fence_requirement: &'static str,
    /// Fault injection method.
    pub fault_injection: &'static str,
    /// Crash/restart experiment scope.
    pub crash_restart_scope: &'static str,
    /// Recovery verification method.
    pub recovery_verification: &'static str,
    /// Cleanup policy.
    pub cleanup_policy: &'static str,
    /// Explicitly forbidden production uses.
    pub forbidden_production_uses: Vec<&'static str>,
}

impl Default for LocalDurablePrototypeAdmissionCandidate {
    fn default() -> Self {
        Self::constrained_candidate()
    }
}

impl LocalDurablePrototypeAdmissionCandidate {
    /// The single constrained candidate P25 may hand to a future phase.
    #[must_use]
    pub fn constrained_candidate() -> Self {
        Self {
            storage_backend_candidate: "local-filesystem-test-backend (not implemented)",
            external_dependency_required: false,
            allowed_directory_scope: "temp dir with TEST_ONLY provenance label",
            test_data_lifecycle: "created and deleted inside one test process",
            resource_budget: "offline, single process, no network",
            atomic_commit_requirement: "rename-based directory swap or equivalent single-fsync commit",
            sync_fsync_requirement: "explicit fsync before commit visibility; no silent buffering",
            cas_fence_requirement: "monotonic revision file plus owner fence token",
            fault_injection: "deterministic crash points; no sleep-based scheduling",
            crash_restart_scope: "process restart against the same temp directory",
            recovery_verification: "replay committed facts; VOLATILE_STATE_LOST outside durable scope",
            cleanup_policy: "remove temp directory at test teardown",
            forbidden_production_uses: vec![
                "production durability claim",
                "cross-process authority",
                "external exactly-once",
                "real provider or KMS connection",
                "formal AFIDL/ABI allocation",
            ],
        }
    }
}

/// One answered transaction-contract question (spec §10.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionContractAnswer {
    /// Question number (1..=15).
    pub question: u8,
    /// Deterministic answer text.
    pub answer: &'static str,
    /// Whether a machine contract is still missing.
    pub machine_contract_missing: bool,
}

/// The fifteen required transaction-contract answers.
#[must_use]
pub fn transaction_contract_answers() -> Vec<TransactionContractAnswer> {
    vec![
        TransactionContractAnswer {
            question: 1,
            answer: "durable prototype must commit proof/permit/admission/intent/CAS/fence in one local transaction",
            machine_contract_missing: true,
        },
        TransactionContractAnswer {
            question: 2,
            answer: "AuditStream should be held by the same transaction owner in R-A",
            machine_contract_missing: false,
        },
        TransactionContractAnswer {
            question: 3,
            answer: "independent AuditStream is R-B: partial-commit markers plus reconciliation, never hidden",
            machine_contract_missing: true,
        },
        TransactionContractAnswer {
            question: 4,
            answer: "authority revision and CAS linearize through the monotonic revision file and registry revision",
            machine_contract_missing: true,
        },
        TransactionContractAnswer {
            question: 5,
            answer: "owner fence validated at commit via CommitAuthorityGuard",
            machine_contract_missing: false,
        },
        TransactionContractAnswer {
            question: 6,
            answer: "real commit ACK requires fsync durability semantics; model ACK is not durable",
            machine_contract_missing: true,
        },
        TransactionContractAnswer {
            question: 7,
            answer: "ACK loss queries the durable commit record by transaction id; never re-executes",
            machine_contract_missing: true,
        },
        TransactionContractAnswer {
            question: 8,
            answer: "permit re-consumption is forbidden; lost ledger requires BLOCKED recovery, not replay",
            machine_contract_missing: true,
        },
        TransactionContractAnswer {
            question: 9,
            answer: "R-A puts repair append and proof consumption in the same clone-and-swap commit",
            machine_contract_missing: false,
        },
        TransactionContractAnswer {
            question: 10,
            answer: "provider invocation stays outside the model transaction; idempotency contract required first",
            machine_contract_missing: true,
        },
        TransactionContractAnswer {
            question: 11,
            answer: "UNKNOWN needs independent reconciliation evidence; no inference from missing receipts",
            machine_contract_missing: true,
        },
        TransactionContractAnswer {
            question: 12,
            answer: "outbox is an internal candidate, never a second canonical journal",
            machine_contract_missing: false,
        },
        TransactionContractAnswer {
            question: 13,
            answer: "draft commitments stay read-only for history; legacy truncated keys never gain authority",
            machine_contract_missing: false,
        },
        TransactionContractAnswer {
            question: 14,
            answer: "fields marked BlockedMissingMachineContract enumerate the missing normative sources",
            machine_contract_missing: false,
        },
        TransactionContractAnswer {
            question: 15,
            answer: "no new dependency or storage interface may be approved inside P25",
            machine_contract_missing: false,
        },
    ]
}

/// Evaluates the admission contract. The candidate is ready for review
/// only as a contract; production verdicts are structurally unreachable.
#[must_use]
pub fn evaluate_prototype_admission() -> PrototypeAdmissionVerdict {
    let fields = minimum_durable_state_candidates();
    let blocked = fields
        .iter()
        .filter(|row| row.status == DurableFieldStatus::BlockedMissingMachineContract)
        .count();
    let open_contracts = transaction_contract_answers()
        .iter()
        .filter(|row| row.machine_contract_missing)
        .count();
    // Contract material is complete, but durable machine sources are absent:
    // the honest verdict is PARTIAL rather than an approval.
    if blocked > 0 || open_contracts > 0 {
        PrototypeAdmissionVerdict::PrototypeContractPartial
    } else {
        PrototypeAdmissionVerdict::PrototypeContractReadyForReview
    }
}

/// Rejects any production durability claim from model evidence.
///
/// # Errors
/// FTV-020 when a durable recovery overclaim is presented.
pub fn reject_durable_overclaim(claimed: bool) -> Result<(), FreshnessTransactionError> {
    if claimed {
        return Err(FreshnessTransactionError::DurableRecoveryOverclaim {
            detail: "model/volatile recovery cannot claim durable production recovery".to_string(),
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// P27 prototype admission review (spec §12): six-state evidence labels,
// environment admission inputs and an unchanged PARTIAL verdict. No backend
// is implemented; the review only prepares approval inputs.
// ---------------------------------------------------------------------------

/// The six evidence labels used by the P27 admission review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrototypeEvidenceLabel {
    /// A model type/test verifies the behavior in-process.
    ModelVerified,
    /// The contract question is answered but no machine source exists.
    ContractDefined,
    /// A normative/machine contract is missing.
    MachineSourceMissing,
    /// Resource budget or isolation approval is missing.
    ResourceApprovalMissing,
    /// Environment evidence (disk/crash/restart) is missing or historically
    /// tainted (the P25 ext4 `emergency_ro` event).
    EnvironmentEvidenceMissing,
    /// Production evidence is structurally blocked in this workspace.
    ProductionEvidenceBlocked,
}

impl PrototypeEvidenceLabel {
    /// Machine token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModelVerified => "MODEL_VERIFIED",
            Self::ContractDefined => "CONTRACT_DEFINED",
            Self::MachineSourceMissing => "MACHINE_SOURCE_MISSING",
            Self::ResourceApprovalMissing => "RESOURCE_APPROVAL_MISSING",
            Self::EnvironmentEvidenceMissing => "ENVIRONMENT_EVIDENCE_MISSING",
            Self::ProductionEvidenceBlocked => "PRODUCTION_EVIDENCE_BLOCKED",
        }
    }
}

/// One reviewed admission item (field, contract or resource constraint).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrototypeReviewRow {
    /// Stable item name.
    pub item: &'static str,
    /// Evidence label assigned in this review.
    pub label: PrototypeEvidenceLabel,
    /// Concrete remaining blocker.
    pub blocker: &'static str,
}

/// Current mount state observed for the prototype target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrototypeMountState {
    /// The target mount is currently writable.
    Writable,
    /// The target mount is not writable.
    NotWritable,
}

/// Filesystem reliability history. A historical fault is never erased by a
/// currently-writable mount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrototypeFilesystemHistory {
    /// An emergency-read-only or equivalent fault was observed.
    EmergencyRoObserved,
    /// No filesystem fault has been recorded.
    Clean,
}

/// Explicit approval flags for crash/restart experimentation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrototypeApprovals {
    /// A dedicated isolated test partition is approved.
    pub dedicated_partition_approved: bool,
    /// fsync/rename fault experiments are authorized.
    pub fsync_rename_experiments_authorized: bool,
    /// Admin approval for crash/restart tests exists.
    pub admin_approval_present: bool,
}

/// Explicit environment inputs for the admission review. The observations
/// are caller-supplied, never auto-derived from a writable mount.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrototypeEnvironmentEvidence {
    /// Current mount state.
    pub mount: PrototypeMountState,
    /// Filesystem reliability history.
    pub history: PrototypeFilesystemHistory,
    /// Explicit experiment approvals.
    pub approvals: PrototypeApprovals,
}

impl Default for PrototypeEnvironmentEvidence {
    /// Default models the documented fwq situation: currently writable, but
    /// the P25 `emergency_ro` history keeps crash/restart evidence missing.
    fn default() -> Self {
        Self {
            mount: PrototypeMountState::Writable,
            history: PrototypeFilesystemHistory::EmergencyRoObserved,
            approvals: PrototypeApprovals::default(),
        }
    }
}

/// Reviews the twenty durable state fields with P27 evidence labels. The
/// model-only rows stay MODEL_VERIFIED; every missing machine source keeps
/// its blocker and is downgraded explicitly.
#[must_use]
pub fn review_durable_state_fields() -> Vec<PrototypeReviewRow> {
    minimum_durable_state_candidates()
        .into_iter()
        .map(|candidate| {
            let label = match candidate.status {
                DurableFieldStatus::ModelOnly => PrototypeEvidenceLabel::ModelVerified,
                DurableFieldStatus::BlockedMissingMachineContract => {
                    PrototypeEvidenceLabel::MachineSourceMissing
                }
            };
            PrototypeReviewRow {
                item: candidate.field,
                label,
                blocker: candidate.blocker,
            }
        })
        .collect()
}

/// Static item names for the fifteen contract questions.
const CONTRACT_QUESTION_ITEMS: [&str; 15] = [
    "transaction-contract-question-01",
    "transaction-contract-question-02",
    "transaction-contract-question-03",
    "transaction-contract-question-04",
    "transaction-contract-question-05",
    "transaction-contract-question-06",
    "transaction-contract-question-07",
    "transaction-contract-question-08",
    "transaction-contract-question-09",
    "transaction-contract-question-10",
    "transaction-contract-question-11",
    "transaction-contract-question-12",
    "transaction-contract-question-13",
    "transaction-contract-question-14",
    "transaction-contract-question-15",
];

/// Reviews the fifteen transaction-contract answers.
#[must_use]
pub fn review_transaction_contracts() -> Vec<PrototypeReviewRow> {
    transaction_contract_answers()
        .into_iter()
        .map(|answer| PrototypeReviewRow {
            item: CONTRACT_QUESTION_ITEMS[(answer.question - 1) as usize],
            label: if answer.machine_contract_missing {
                PrototypeEvidenceLabel::MachineSourceMissing
            } else {
                PrototypeEvidenceLabel::ContractDefined
            },
            blocker: if answer.machine_contract_missing {
                "machine contract still missing"
            } else {
                "contract defined at model level"
            },
        })
        .collect()
}

/// The twelve resource/isolation constraints reviewed against the
/// environment evidence.
#[must_use]
pub fn review_resource_constraints(
    environment: PrototypeEnvironmentEvidence,
) -> Vec<PrototypeReviewRow> {
    let env_label = if environment.history == PrototypeFilesystemHistory::EmergencyRoObserved
        || environment.mount == PrototypeMountState::NotWritable
    {
        PrototypeEvidenceLabel::EnvironmentEvidenceMissing
    } else {
        PrototypeEvidenceLabel::ResourceApprovalMissing
    };
    [
        (
            "dedicated_controlled_test_directory",
            PrototypeEvidenceLabel::ResourceApprovalMissing,
            "directory scope not approved",
        ),
        (
            "explicit_resource_cap",
            PrototypeEvidenceLabel::ResourceApprovalMissing,
            "no separate resource budget approval",
        ),
        (
            "store_authority_owner",
            PrototypeEvidenceLabel::MachineSourceMissing,
            "durable store authority owner undefined",
        ),
        (
            "durable_revision_cas",
            PrototypeEvidenceLabel::MachineSourceMissing,
            "persistent revision/CAS contract missing",
        ),
        (
            "durable_fence",
            PrototypeEvidenceLabel::MachineSourceMissing,
            "persistent fence contract missing",
        ),
        (
            "atomic_proof_permit_consumption",
            PrototypeEvidenceLabel::MachineSourceMissing,
            "durable consumption ledger missing",
        ),
        (
            "atomic_admission_start_intent",
            PrototypeEvidenceLabel::MachineSourceMissing,
            "persistent admission/intent store missing",
        ),
        (
            "repair_append_consumption_consistency",
            PrototypeEvidenceLabel::MachineSourceMissing,
            "durable repair ledger missing",
        ),
        (
            "commit_ack_semantics",
            PrototypeEvidenceLabel::ProductionEvidenceBlocked,
            "real commit ACK requires storage contract",
        ),
        (
            "crash_restart_recovery_basis",
            env_label,
            "emergency_ro history; no crash/restart evidence",
        ),
        (
            "durable_checksum_versioning",
            PrototypeEvidenceLabel::MachineSourceMissing,
            "no durable encoding contract",
        ),
        (
            "provider_unknown_blocked",
            PrototypeEvidenceLabel::ProductionEvidenceBlocked,
            "provider idempotency contract absent",
        ),
    ]
    .into_iter()
    .map(|(item, label, blocker)| PrototypeReviewRow {
        item,
        label,
        blocker,
    })
    .collect()
}

/// Full P27 admission review. The verdict cannot improve beyond PARTIAL:
/// machine contracts, resource approvals and crash/restart environment
/// evidence are all still missing, and production evidence is blocked.
#[must_use]
pub fn review_prototype_admission(
    environment: PrototypeEnvironmentEvidence,
) -> (PrototypeAdmissionVerdict, Vec<PrototypeReviewRow>) {
    let mut rows = review_durable_state_fields();
    rows.extend(review_transaction_contracts());
    rows.extend(review_resource_constraints(environment));
    let blocked = rows.iter().any(|row| {
        matches!(
            row.label,
            PrototypeEvidenceLabel::MachineSourceMissing
                | PrototypeEvidenceLabel::ProductionEvidenceBlocked
                | PrototypeEvidenceLabel::EnvironmentEvidenceMissing
        )
    });
    let verdict = if blocked {
        PrototypeAdmissionVerdict::PrototypeContractPartial
    } else {
        PrototypeAdmissionVerdict::PrototypeContractReadyForReview
    };
    (verdict, rows)
}

/// P27 overclaim guard at the TBV vocabulary level.
///
/// # Errors
/// TBV-027 when model evidence is presented as production durability.
pub fn reject_prototype_overclaim(claimed: bool) -> Result<(), crate::tbv::TrustedBoundaryError> {
    if claimed {
        return Err(
            crate::tbv::TrustedBoundaryError::DurablePrototypeOverclaim {
                detail: "durable prototype review cannot claim production durability (TBV-027)"
                    .to_string(),
            },
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// P29 local durable prototype admission review (spec section 10.3). Still a
// contract review: no backend is implemented or connected, and the verdict
// cannot reach READY_FOR_REVIEW while machine contracts, resource approvals
// or crash/restart evidence remain missing.
// ---------------------------------------------------------------------------

/// One item of the fourteen-part local durable prototype admission review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDurableAdmissionItem {
    /// Review item name (storage candidate, state owner, ...).
    pub item: &'static str,
    /// Current deterministic assessment.
    pub assessment: &'static str,
    /// Evidence label from the six-state vocabulary.
    pub evidence_label: PrototypeEvidenceLabel,
    /// Concrete blocker, or "none" when the item is model-complete.
    pub blocker: &'static str,
}

/// The full P29 admission review: fourteen items, a blocker list and an
/// explicit approval status. No field can be misread as a backend approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDurablePrototypeAdmissionReview {
    /// The fourteen review items.
    pub items: Vec<LocalDurableAdmissionItem>,
    /// Every outstanding blocker.
    pub blockers: Vec<&'static str>,
    /// Machine contract approval status (always false in P29).
    pub machine_contract_approved: bool,
    /// Dedicated test directory approval status.
    pub dedicated_directory_approved: bool,
    /// Resource budget approval status.
    pub resource_budget_approved: bool,
    /// Overall admission verdict.
    pub verdict: PrototypeAdmissionVerdict,
}

/// Produces the deterministic fourteen-part admission review. The P25
/// ext4 `emergency_ro` history and the missing machine contracts keep the
/// verdict at PARTIAL; the review itself never authorizes implementation.
#[must_use]
pub fn local_durable_prototype_admission_review() -> LocalDurablePrototypeAdmissionReview {
    let model = PrototypeEvidenceLabel::ModelVerified;
    let missing = PrototypeEvidenceLabel::MachineSourceMissing;
    let resource = PrototypeEvidenceLabel::ResourceApprovalMissing;
    let env = PrototypeEvidenceLabel::EnvironmentEvidenceMissing;
    let blocked = PrototypeEvidenceLabel::ProductionEvidenceBlocked;
    let items = vec![
        LocalDurableAdmissionItem {
            item: "storage_backend_candidate",
            assessment: "local filesystem test backend documented, not implemented",
            evidence_label: model,
            blocker: "no approved backend implementation",
        },
        LocalDurableAdmissionItem {
            item: "state_ownership",
            assessment: "durable store authority owner undefined",
            evidence_label: missing,
            blocker: "trusted root absent",
        },
        LocalDurableAdmissionItem {
            item: "transaction_boundary",
            assessment: "P30 TransactionStateStore contract plus in-memory reference defined; durable machine source missing",
            evidence_label: missing,
            blocker: "durable transaction log",
        },
        LocalDurableAdmissionItem {
            item: "cas_revision_and_fence",
            assessment: "monotonic revision file plus owner fence specified",
            evidence_label: missing,
            blocker: "persistent CAS/fence contract",
        },
        LocalDurableAdmissionItem {
            item: "commit_ack_semantics",
            assessment: "real ACK requires fsync durability; model ACK is volatile",
            evidence_label: blocked,
            blocker: "storage ACK contract",
        },
        LocalDurableAdmissionItem {
            item: "crash_restart_rules",
            assessment: "deterministic crash points defined; no restart evidence",
            evidence_label: env,
            blocker: "emergency_ro history; no crash/restart experiment",
        },
        LocalDurableAdmissionItem {
            item: "test_directory_scope",
            assessment: "temp directory with TEST_ONLY label proposed, not approved",
            evidence_label: resource,
            blocker: "dedicated directory not approved",
        },
        LocalDurableAdmissionItem {
            item: "resource_budget",
            assessment: "offline single-process budget proposed, not approved",
            evidence_label: resource,
            blocker: "separate resource budget approval",
        },
        LocalDurableAdmissionItem {
            item: "test_data_cleanup",
            assessment: "create/delete inside one test process specified",
            evidence_label: model,
            blocker: "none",
        },
        LocalDurableAdmissionItem {
            item: "dependency_approval",
            assessment: "no new external dependency requested",
            evidence_label: model,
            blocker: "none",
        },
        LocalDurableAdmissionItem {
            item: "machine_contract",
            assessment: "normative machine contracts still missing for durable state",
            evidence_label: missing,
            blocker: "formal AFIDL/ABI not allocated",
        },
        LocalDurableAdmissionItem {
            item: "isolation",
            assessment: "test-only scope, no production network or cross-process access",
            evidence_label: model,
            blocker: "none",
        },
        LocalDurableAdmissionItem {
            item: "recovery_lineage",
            assessment: "replay contracts defined; cross-process recovery blocked",
            evidence_label: blocked,
            blocker: "cross-process recovery contract",
        },
        LocalDurableAdmissionItem {
            item: "approval_status",
            assessment: "no admin/dedicated-partition/fsync authorization present",
            evidence_label: resource,
            blocker: "admin approval absent",
        },
    ];
    let blockers: Vec<&'static str> = items
        .iter()
        .filter(|row| row.blocker != "none")
        .map(|row| row.blocker)
        .collect();
    let verdict = if blockers.is_empty() {
        PrototypeAdmissionVerdict::PrototypeContractReadyForReview
    } else {
        PrototypeAdmissionVerdict::PrototypeContractPartial
    };
    LocalDurablePrototypeAdmissionReview {
        items,
        blockers,
        machine_contract_approved: false,
        dedicated_directory_approved: false,
        resource_budget_approved: false,
        verdict,
    }
}

/// P29 overclaim guard at the PCV vocabulary level.
///
/// # Errors
/// PCV-030 when the preflight review is presented as a backend authorization.
pub fn reject_preflight_authorization(
    claims_backend_authorized: bool,
) -> Result<(), crate::pcv::PermitConsumptionError> {
    if claims_backend_authorized {
        return Err(crate::pcv::PermitConsumptionError::DurablePreflightNotAuthorization);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// P30 single-host durable test environment candidate (spec §9).
// ---------------------------------------------------------------------------

/// The proposed (never created) dedicated test directory and its resource
/// contract. All values are deterministic proposals; the directory does not
/// exist on disk and no fsync/process experiment is performed in P30.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDurableTestEnvironmentCandidate {
    /// Proposed directory, outside the repository and its `target/` tree.
    pub candidate_directory: &'static str,
    /// Owner the directory would be created under.
    pub directory_owner: &'static str,
    /// Isolation rule relative to the repository and build output.
    pub isolation_from_target: &'static str,
    /// Filesystem observed read-only on the P30 host (2026-11-09).
    pub observed_filesystem: &'static str,
    /// Observed free capacity, documented not consumed.
    pub observed_capacity: &'static str,
    /// Observed free inode budget, documented not consumed.
    pub observed_inode_budget: &'static str,
    /// Proposed cap on files created by one test process.
    pub max_files_cap: u64,
    /// Proposed cap on bytes written by one test process.
    pub max_write_bytes: u64,
    /// Cleanup policy inside a single test process.
    pub cleanup_policy: &'static str,
    /// Whether administrator approval is required before creation.
    pub requires_admin_approval: bool,
    /// Real-data exposure while the candidate stays unapproved.
    pub real_data_risk: &'static str,
    /// Admission verdict; always PARTIAL in P30.
    pub approval_status: PrototypeAdmissionVerdict,
}

/// Produces the deterministic single-host environment candidate. The
/// observed values describe `/dev/sda1` (ext4 rw) on the 2026-11-09 host;
/// they are evidence for a future review, not an authorization to write.
#[must_use]
pub fn local_durable_test_environment_candidate() -> LocalDurableTestEnvironmentCandidate {
    LocalDurableTestEnvironmentCandidate {
        candidate_directory: "/tmp/af-runtime-durable-test-candidate",
        directory_owner: "ymj68520:ymj68520",
        isolation_from_target: "outside the repository; never under target/ or any version-controlled path",
        observed_filesystem: "/dev/sda1 ext4 rw,relatime mounted at /",
        observed_capacity: "656 GiB available of 916 GiB (25% used) on 2026-11-09",
        observed_inode_budget: "59,339,836 inodes free of 61,038,592 (3% used)",
        max_files_cap: 10_000,
        max_write_bytes: 1_073_741_824,
        cleanup_policy: "create and delete inside one test process; no residue after exit",
        requires_admin_approval: true,
        real_data_risk: "none while unapproved; the directory is never created in P30",
        approval_status: PrototypeAdmissionVerdict::PrototypeContractPartial,
    }
}

/// P30 guard: an unapproved environment candidate can never be reported as
/// an authorized durable backend.
///
/// # Errors
/// TIV-034 when an approval is claimed without an authorization record.
pub fn reject_environment_candidate_overclaim(
    claims_approved: bool,
) -> Result<(), crate::tiv::TransactionIntegrityError> {
    if claims_approved {
        return Err(crate::tiv::TransactionIntegrityError::DurableBackendApprovalOverclaim);
    }
    Ok(())
}
