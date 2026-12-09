//! P37 history retention matrix: 56 fault rows and 32 threat rows
//! (AF-PHASE-P37-EXECUTION@1 §13).
//!
//! Evidence discipline mirrors P35/P36: a row names a real test function only
//! when an executing test reaches the condition at runtime. Conditions the
//! honest API cannot reach (for example "index entries were pruned" when no
//! pruning entry point exists) stay [`STRUCTURAL`] with an explicit residual
//! blocker. Governance rows are structural non-claims: hostile rollback
//! protection, power-loss durability, production durability and release
//! readiness remain blocked/unverified.

use crate::hrv::HistoryRetentionViolation as HRV;

/// One P37 fault row carrying the §13.1 attribute set (16 fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P37FaultRow {
    pub fault_id: &'static str,
    pub maintenance_operation: &'static str,
    pub store_identity: &'static str,
    pub generation: &'static str,
    pub retention_root: &'static str,
    pub referenced_by: &'static str,
    pub transaction_history_dependency: &'static str,
    pub lock_state: &'static str,
    pub disk_head_revision: &'static str,
    pub reclamation_stage: &'static str,
    pub expected_diagnostic: &'static str,
    pub expected_recovery: &'static str,
    pub actual_test: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// One P37 threat row (10 fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P37ThreatRow {
    pub threat_id: &'static str,
    pub threat: &'static str,
    pub attacker_capability: &'static str,
    pub forbidden_behavior: &'static str,
    pub mitigation: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

// Evidence level vocabulary (spec §20.3).
const FILE_IO: &str = "LOCAL_FILE_RECLAMATION_OBSERVED";
const REPLAY_GC: &str = "LOCAL_REPLAY_AFTER_GC_VERIFIED";
const CAPACITY: &str = "LOCAL_CAPACITY_FAILURE_VERIFIED";
const MAINT: &str = "LOCAL_MAINTENANCE_RECOVERY_VERIFIED";
const REGRESSION: &str = "LOCAL_OBSERVED_HEAD_REGRESSION_DETECTED";
const MEMORY: &str = "IN_MEMORY_RUNTIME_VERIFIED";
const STRUCTURAL: &str = "STRUCTURAL_VERIFIED";
const HOSTILE_BLOCKED: &str = "HOSTILE_ROLLBACK_PROTECTION_UNVERIFIED";
const POWER_BLOCKED: &str = "POWER_LOSS_DURABILITY_UNVERIFIED";
const NO_BLOCKER: &str = "none-within-local-cooperative-scope";
const HOSTILE_UID: &str = "same-UID hostile writer needs OS mandatory access control";
const POWER: &str = "no block-device/power-loss experiment authorized";
const PROD: &str = "production durable backend remains BLOCKED";

const STORE_PIN: &str = "p37-store";
const GUARD_HELD: &str = "kernel-flock-held";
const GUARD_ABSENT: &str = "no-guard";
const HEAD_PIN: &str = "pointer-revalidated-under-lock";

/// Per-HRV metadata: (maintenance operation, stage, actual test, oracle group,
/// evidence level, residual blocker, expected recovery).
#[allow(clippy::match_same_arms)]
fn metadata(
    hrv: HRV,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    match hrv {
        // HRV-001..008 file reference / root set.
        HRV::ReclamationUnknownFileEncountered => (
            "plan",
            "root-enumeration",
            "p37_retention::rt04_unknown_file_blocks_reclamation_plan",
            "A",
            FILE_IO,
            NO_BLOCKER,
            "plan refused, unknown file preserved",
        ),
        HRV::ReclamationForeignStoreIdentity => (
            "inspect",
            "pointer-validation",
            "p37_retention::rt05_foreign_store_and_owner_rejected",
            "A",
            FILE_IO,
            NO_BLOCKER,
            "no plan, pointer untouched",
        ),
        HRV::ReclamationForeignOwnerMarker => (
            "admit",
            "ownership-validation",
            "p37_maintenance_faults::mf17_foreign_owner_encountered",
            "A",
            FILE_IO,
            NO_BLOCKER,
            "maintenance admission refused",
        ),
        HRV::RetentionRootSetIncomplete => (
            "plan",
            "head-validation",
            "p37_maintenance_faults::mf19_transaction_index_integrity_failure",
            "A",
            FILE_IO,
            NO_BLOCKER,
            "damaged head blocks every plan",
        ),
        HRV::ReclamationMissingCurrentPointer => (
            "plan",
            "pointer-read",
            "structural: fresh sandbox has no pointer; open reports NotCommittedWithEvidence",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "classified non-committed, no deletion",
        ),
        HRV::ReclamationCurrentGenerationUnresolved => (
            "inspect",
            "head-resolution",
            "p37_rollback::rb02_pointer_snapshot_missing",
            "H",
            REGRESSION,
            NO_BLOCKER,
            "rollback verdict, store handle withheld",
        ),
        HRV::ReclamationReferenceDangling => (
            "plan",
            "reference-graph",
            "structural: generation naming is validated before graph edges are built",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "defensive refusal",
        ),
        HRV::ReclamationPathEscapesSandbox => (
            "any",
            "containment",
            "structural: every path goes through ensure_within before touching the fs",
            "A",
            STRUCTURAL,
            NO_BLOCKER,
            "path refused",
        ),
        // HRV-009..016 eligibility.
        HRV::CurrentGenerationReclamationRejected => (
            "plan",
            "eligibility",
            "p37_retention::rt01_current_generation_never_reclaimable",
            "B",
            FILE_IO,
            NO_BLOCKER,
            "head generation retained",
        ),
        HRV::ReclamationWithoutKernelGuardRejected => (
            "execute",
            "guard-validation",
            "p37_reclamation::gc_unmaintained_plan_always_rejected",
            "B",
            FILE_IO,
            NO_BLOCKER,
            "no mutation entry point without guard",
        ),
        HRV::StaleReclamationPlanRejected => (
            "execute",
            "pointer-revalidation",
            "p37_retention::rt08_stale_plan_rejected_on_disk_head_drift",
            "B",
            FILE_IO,
            NO_BLOCKER,
            "plan invalidated, zero removals",
        ),
        HRV::ReaderPinnedGenerationReclamationRejected => (
            "plan",
            "eligibility",
            "p37_retention::rt03_reader_pinned_generation_rejected",
            "B",
            FILE_IO,
            NO_BLOCKER,
            "pinned generation retained",
        ),
        HRV::UnknownOwnerGenerationReclamationRejected => (
            "plan",
            "eligibility",
            "p37_maintenance_faults::ugc02_unknown_owner_file_is_preserved",
            "B",
            FILE_IO,
            NO_BLOCKER,
            "unknown ownership preserved",
        ),
        HRV::PendingTransactionDependencyRejected => (
            "plan",
            "eligibility",
            "p37_retention::rt06_pending_transaction_dependency_blocks",
            "B",
            FILE_IO,
            NO_BLOCKER,
            "temp candidate preserved",
        ),
        HRV::RecoveryEvidenceGenerationReclamationRejected => (
            "plan",
            "eligibility",
            "p37_retention::rt02_previous_generation_requires_inheritance_proof",
            "B",
            FILE_IO,
            NO_BLOCKER,
            "only proven-inherited gens eligible",
        ),
        HRV::LockIdentityInvalidForMaintenance => (
            "plan",
            "guard-validation",
            "p37_retention::rt07_lock_identity_invalid_for_maintenance",
            "B",
            FILE_IO,
            NO_BLOCKER,
            "KLV-018 foreign guard refused",
        ),
        // HRV-017..024 compaction / logical history.
        HRV::TransactionIndexPruningRejected => (
            "compaction",
            "history-check",
            "structural: no pruning API exists; index is embedded cumulatively in V1 snapshots",
            "C",
            STRUCTURAL,
            NO_BLOCKER,
            "unreachable condition stays named",
        ),
        HRV::TransactionTombstoneForgotten => (
            "plan",
            "inheritance-proof",
            "p37_rollback::rb06_valid_bytes_but_incomplete_history",
            "C",
            REGRESSION,
            NO_BLOCKER,
            "incomplete history verdict",
        ),
        HRV::PermitHistoryPruningRejected => (
            "compaction",
            "history-check",
            "structural: permit identities live inside the same embedded index",
            "C",
            STRUCTURAL,
            NO_BLOCKER,
            "unreachable condition stays named",
        ),
        HRV::ReceiptIdentityPruningRejected => (
            "compaction",
            "history-check",
            "structural: receipt identities are part of cumulative index entries",
            "C",
            STRUCTURAL,
            NO_BLOCKER,
            "unreachable condition stays named",
        ),
        HRV::LogicalHistoryCompactionLossy => (
            "compaction",
            "lossless-check",
            "structural: only deterministic re-encoding of the full index is admitted",
            "C",
            STRUCTURAL,
            NO_BLOCKER,
            "lossy proposal refused",
        ),
        HRV::ProbabilisticDedupRejected => (
            "compaction",
            "authority-check",
            "structural: no bloom/probabilistic structure is wired to identity decisions",
            "C",
            STRUCTURAL,
            NO_BLOCKER,
            "exact-match index only",
        ),
        HRV::CounterOnlyHistoryRejected => (
            "compaction",
            "authority-check",
            "structural: counters are never substituted for transaction facts",
            "C",
            STRUCTURAL,
            NO_BLOCKER,
            "full entries retained",
        ),
        HRV::LogicalCompactionUnavailable => (
            "compaction",
            "availability",
            "structural: current V1 framing needs no logical rewrite, only physical GC",
            "C",
            STRUCTURAL,
            NO_BLOCKER,
            "capacity fails closed instead",
        ),
        // HRV-025..032 budget / capacity.
        HRV::SnapshotByteBudgetExhausted => (
            "commit-precheck",
            "snapshot-budget",
            "p37_capacity::cp04_snapshot_over_limit_rejected",
            "F",
            CAPACITY,
            NO_BLOCKER,
            "no pointer/fact/permit change",
        ),
        HRV::SandboxByteBudgetExhausted => (
            "commit-precheck",
            "sandbox-budget",
            "p37_capacity::cp_sandbox_total_budget_is_hrv_026",
            "F",
            MEMORY,
            "physical 128-file budget binds before 64 MiB in a real run",
            "precheck refusal",
        ),
        HRV::FileCountBudgetExhausted => (
            "commit",
            "file-budget",
            "p37_capacity::cp02_file_budget_exhaustion_fails_closed",
            "F",
            CAPACITY,
            NO_BLOCKER,
            "DLV-039, pointer frozen",
        ),
        HRV::TransactionCountBudgetExhausted => (
            "commit-precheck",
            "transaction-budget",
            "p37_capacity::cp05_cp06_transaction_budget_enforced_in_evaluator",
            "F",
            MEMORY,
            "file budget binds first physically",
            "precheck refusal",
        ),
        HRV::CapacityPrecheckFailed => (
            "commit-precheck",
            "arithmetic",
            "structural: checked arithmetic makes overflow unreachable",
            "F",
            STRUCTURAL,
            NO_BLOCKER,
            "fail closed",
        ),
        HRV::CapacityExhaustedHistoryDeletionRejected => (
            "commit-precheck",
            "forbidden-path",
            "p37_capacity::cp07_no_reclaimable_candidate_fails_closed",
            "F",
            STRUCTURAL,
            NO_BLOCKER,
            "HRV-030 names the forbidden path",
        ),
        HRV::ReclamationBudgetAccountingDrift => (
            "observe",
            "accounting",
            "structural: counters are recomputed from live fs walks each call",
            "F",
            STRUCTURAL,
            NO_BLOCKER,
            "no cached drift source",
        ),
        HRV::NoReclaimableCandidateUnderBudget => (
            "commit-precheck",
            "budget-pressure",
            "p37_capacity::cp07_no_reclaimable_candidate_fails_closed",
            "F",
            CAPACITY,
            NO_BLOCKER,
            "explicit capacity block",
        ),
        // HRV-033..040 recovery / ACK / replay.
        HRV::ReopenAfterReclamationFailed => (
            "reopen",
            "recovery",
            "p37_reclamation::gc08_reopen_after_reclamation_preserves_history",
            "D",
            REPLAY_GC,
            NO_BLOCKER,
            "CommittedV1 after GC",
        ),
        HRV::ReplayAfterGcCreatedNewFact => (
            "replay",
            "idempotency",
            "p37_replay_after_gc::rp01_same_tx_same_material_replays_after_gc",
            "D",
            REPLAY_GC,
            NO_BLOCKER,
            "ReplayedExisting, zero new facts",
        ),
        HRV::ConflictAfterGcForgotten => (
            "replay",
            "conflict",
            "p37_replay_after_gc::rp02_different_material_conflicts_after_gc",
            "D",
            REPLAY_GC,
            NO_BLOCKER,
            "DTI-010 retained",
        ),
        HRV::AckUnknownInferredNotAppliedAfterGc => (
            "query",
            "ack-discipline",
            "p37_replay_after_gc::rp05_ack_unknown_stays_unknown_after_gc",
            "E",
            REPLAY_GC,
            NO_BLOCKER,
            "HistoryUnknown only",
        ),
        HRV::PermitConsumptionResetAfterGc => (
            "replay",
            "permit-single-use",
            "p37_replay_after_gc::rp03_cross_transaction_permit_reuse_rejected_after_gc",
            "D",
            REPLAY_GC,
            NO_BLOCKER,
            "DTI-012 retained",
        ),
        HRV::MaintenancePartialRecoveryRequired => (
            "execute",
            "partial-recovery",
            "p37_maintenance_faults::mf15_recovery_during_partial_maintenance",
            "G",
            MAINT,
            NO_BLOCKER,
            "PARTIAL classified then converged",
        ),
        HRV::MaintenanceOutcomeUnknown => (
            "classify",
            "outcome",
            "structural: classify_outcome returns UNKNOWN only when head evidence moved",
            "G",
            STRUCTURAL,
            NO_BLOCKER,
            "no silent completion",
        ),
        HRV::MaintenanceInterferedWithBusinessCommit => (
            "execute",
            "isolation",
            "p37_maintenance_faults::ugc04_maintenance_does_not_touch_business_state",
            "G",
            FILE_IO,
            NO_BLOCKER,
            "facts/generation unchanged",
        ),
        // HRV-041..048 rollback evidence.
        HRV::ObservedHeadRegressionDetected => (
            "continuity",
            "high-water-compare",
            "p37_rollback::rb03_rb04_observed_head_regression_detected",
            "H",
            REGRESSION,
            HOSTILE_UID,
            "regression verdict within local observation",
        ),
        HRV::RollbackPointerSnapshotMissing => (
            "continuity",
            "pointer-resolution",
            "p37_rollback::rb02_pointer_snapshot_missing",
            "H",
            REGRESSION,
            NO_BLOCKER,
            "explicit missing verdict",
        ),
        HRV::RollbackStoreIdentityMismatch => (
            "continuity",
            "identity-check",
            "p37_rollback::rb08_foreign_store_identity_rejected",
            "H",
            FILE_IO,
            NO_BLOCKER,
            "HRV-002 at pointer layer",
        ),
        HRV::ValidBytesButHistoryIncomplete => (
            "continuity",
            "history-completeness",
            "p37_rollback::rb06_valid_bytes_but_incomplete_history",
            "H",
            REGRESSION,
            NO_BLOCKER,
            "incomplete history verdict",
        ),
        HRV::CompleteStoreReplacementUndetectable => (
            "continuity",
            "trust-root",
            "p37_rollback::rb05_self_consistent_replacement_undetectable_without_trust_root",
            "H",
            HOSTILE_BLOCKED,
            HOSTILE_UID,
            "honest UNDETECTABLE, no claim emitted",
        ),
        HRV::SnapshotValidButNotCurrentHead => (
            "continuity",
            "head-classification",
            "p37_rollback::rb07_pointer_and_index_both_rolled_back",
            "H",
            REGRESSION,
            HOSTILE_UID,
            "valid bytes != authoritative head",
        ),
        HRV::RollbackEvidenceInsufficient => (
            "continuity",
            "evidence-evaluation",
            "p37_rollback::rb12_insufficient_evidence_verdict",
            "H",
            STRUCTURAL,
            NO_BLOCKER,
            "insufficient verdict, not detection",
        ),
        HRV::HashIntegrityClaimedAsAuthentication => (
            "governance",
            "overclaim",
            "p37_rollback::rb10_forbidden_rollback_claims_remain_unreachable",
            "J",
            STRUCTURAL,
            HOSTILE_UID,
            "SHA-256 stays content integrity only",
        ),
        // HRV-049..053 maintenance faults.
        HRV::MaintenanceFaultBeforeRootEnumeration => (
            "plan",
            "fault-1/2",
            "p37_maintenance_faults::mf01_to_04_plan_faults_change_nothing",
            "G",
            MAINT,
            NO_BLOCKER,
            "disk untouched",
        ),
        HRV::MaintenanceFaultAfterPlan => (
            "plan/execute",
            "fault-3/4/5",
            "p37_maintenance_faults::mf01_to_04_plan_faults_change_nothing",
            "G",
            MAINT,
            NO_BLOCKER,
            "plan discarded",
        ),
        HRV::MaintenanceFaultDuringRemoval => (
            "execute",
            "fault-7/8/9",
            "p37_maintenance_faults::mf05_to_09_execution_removal_faults",
            "G",
            MAINT,
            NO_BLOCKER,
            "partial report, rerun converges",
        ),
        HRV::MaintenanceFaultDuringDirectorySync => (
            "execute",
            "fault-10/11/12",
            "p37_maintenance_faults::mf10_to_14_sync_and_ack_faults",
            "G",
            MAINT,
            NO_BLOCKER,
            "head intact, idempotent rerun",
        ),
        HRV::MaintenanceFaultBeforeAck => (
            "execute",
            "fault-13/14",
            "p37_maintenance_faults::mf10_to_14_sync_and_ack_faults",
            "G",
            MAINT,
            NO_BLOCKER,
            "completed state with ACK_LOST",
        ),
        // HRV-054..056 governance.
        HRV::LocalMaintenanceClaimedProductionDurable => (
            "governance",
            "overclaim",
            "structural: no production ACK/witness type exists in the maintenance surface",
            "J",
            STRUCTURAL,
            PROD,
            "RELEASE_BLOCKED",
        ),
        HRV::LocalObservationClaimedHostileRollbackProtection => (
            "governance",
            "overclaim",
            "p37_rollback::rb10_forbidden_rollback_claims_remain_unreachable",
            "J",
            HOSTILE_BLOCKED,
            HOSTILE_UID,
            "advisory/local evidence only",
        ),
        HRV::HistoryRetentionReleaseReadinessOpened => (
            "governance",
            "overclaim",
            "structural: release readiness constant stays RELEASE_BLOCKED",
            "J",
            STRUCTURAL,
            PROD,
            "gate 29 pins the blocker",
        ),
    }
}

/// Static `P37-F01..F56` identifiers so row construction needs no allocation.
const FAULT_IDS: [&str; 56] = [
    "P37-F01", "P37-F02", "P37-F03", "P37-F04", "P37-F05", "P37-F06", "P37-F07", "P37-F08",
    "P37-F09", "P37-F10", "P37-F11", "P37-F12", "P37-F13", "P37-F14", "P37-F15", "P37-F16",
    "P37-F17", "P37-F18", "P37-F19", "P37-F20", "P37-F21", "P37-F22", "P37-F23", "P37-F24",
    "P37-F25", "P37-F26", "P37-F27", "P37-F28", "P37-F29", "P37-F30", "P37-F31", "P37-F32",
    "P37-F33", "P37-F34", "P37-F35", "P37-F36", "P37-F37", "P37-F38", "P37-F39", "P37-F40",
    "P37-F41", "P37-F42", "P37-F43", "P37-F44", "P37-F45", "P37-F46", "P37-F47", "P37-F48",
    "P37-F49", "P37-F50", "P37-F51", "P37-F52", "P37-F53", "P37-F54", "P37-F55", "P37-F56",
];

/// Builds the 56 fault rows, one per HRV code in declaration order.
#[must_use]
pub fn p37_fault_matrix() -> Vec<P37FaultRow> {
    HRV::ALL
        .iter()
        .enumerate()
        .map(|(index, hrv)| {
            let (operation, stage, test, oracle_group, level, blocker, recovery) = metadata(*hrv);
            P37FaultRow {
                fault_id: FAULT_IDS[index],
                maintenance_operation: operation,
                store_identity: STORE_PIN,
                generation: "head-or-historical-per-stage",
                retention_root: "DurableRetentionRootSet",
                referenced_by: "pointer/head/reader/temp",
                transaction_history_dependency: "cumulative-v1-index",
                lock_state: if *hrv == HRV::ReclamationWithoutKernelGuardRejected {
                    GUARD_ABSENT
                } else {
                    GUARD_HELD
                },
                disk_head_revision: HEAD_PIN,
                reclamation_stage: stage,
                expected_diagnostic: hrv.code(),
                expected_recovery: recovery,
                actual_test: test,
                oracle_reference: oracle_group,
                evidence_level: level,
                remaining_blocker: blocker,
            }
        })
        .collect()
}

// The ten arguments are exactly the §13.2 threat-row attribute set; splitting
// them would obscure the table's 1:1 mapping to the spec.
#[allow(clippy::too_many_arguments)]
fn threat(
    id: &'static str,
    name: &'static str,
    capability: &'static str,
    forbidden: &'static str,
    mitigation: &'static str,
    diagnostic: &'static str,
    test: &'static str,
    oracle: &'static str,
    level: &'static str,
    blocker: &'static str,
) -> P37ThreatRow {
    P37ThreatRow {
        threat_id: id,
        threat: name,
        attacker_capability: capability,
        forbidden_behavior: forbidden,
        mitigation,
        diagnostic,
        test_reference: test,
        oracle_reference: oracle,
        evidence_level: level,
        remaining_blocker: blocker,
    }
}

/// Builds the 32 threat rows covering every §13.2 named threat plus seven
/// derived local-surface threats for complete matrix coverage.
#[must_use]
pub fn p37_threat_matrix() -> Vec<P37ThreatRow> {
    vec![
        threat(
            "P37-T01",
            "Current Generation Deletion",
            "cooperating writer bug",
            "remove the authoritative head generation",
            "current gen is always in the retention root; eligibility predicate 5",
            "HRV-009",
            "p37_retention::rt01_current_generation_never_reclaimable",
            "B",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T02",
            "Reader-pinned Generation Deletion",
            "active reader",
            "delete a generation a reader may still open",
            "explicit reader pins feed the root set and eligibility",
            "HRV-012",
            "p37_maintenance_faults::ugc03_reader_pinned_generation_preserved",
            "B",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T03",
            "Unknown Owner Deletion",
            "foreign file in sandbox",
            "reclaim a file whose ownership is unproven",
            "unknown class blocks planning; no regex-based deletion",
            "HRV-001/013",
            "p37_maintenance_faults::ugc02_unknown_owner_file_is_preserved",
            "A",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T04",
            "Transaction Index Pruning",
            "space pressure",
            "drop committed index entries to free bytes",
            "no pruning API; cumulative embedded index; capacity fails closed",
            "HRV-017/030",
            "p37_capacity::cp07_no_reclaimable_candidate_fails_closed",
            "C",
            STRUCTURAL,
            NO_BLOCKER,
        ),
        threat(
            "P37-T05",
            "Replay After Compaction",
            "retried client",
            "treat a replayed identity as new after GC",
            "head inheritance proof keeps every receipt identity",
            "HRV-034",
            "p37_replay_after_gc::rp01_same_tx_same_material_replays_after_gc",
            "D",
            REPLAY_GC,
            NO_BLOCKER,
        ),
        threat(
            "P37-T06",
            "Duplicate Permit Consumption",
            "retried operation",
            "consume one permit under two transactions after GC",
            "permit identities persist in the head index",
            "HRV-037/DTI-012",
            "p37_replay_after_gc::rp03_cross_transaction_permit_reuse_rejected_after_gc",
            "D",
            REPLAY_GC,
            NO_BLOCKER,
        ),
        threat(
            "P37-T07",
            "ACK Unknown After GC",
            "client retry",
            "infer NOT_APPLIED from an unknown identity",
            "query stays Found/HistoryUnknown, never not-applied",
            "HRV-036/DTI-025",
            "p37_replay_after_gc::rp05_ack_unknown_stays_unknown_after_gc",
            "E",
            REPLAY_GC,
            NO_BLOCKER,
        ),
        threat(
            "P37-T08",
            "Crash During Reclamation",
            "process termination",
            "leave a half-deleted generation set",
            "partial classification and idempotent rerun converge",
            "HRV-038",
            "p37_reclamation::gc07_takeover_after_partial_maintenance_converges",
            "G",
            MAINT,
            POWER,
        ),
        threat(
            "P37-T09",
            "Partial File Removal",
            "I/O interruption",
            "silently complete maintenance after partial removal",
            "report distinguishes removed/failed; rerun touches only remaining files",
            "HRV-038/051",
            "p37_reclamation::gc03_partial_removal_is_classified_and_recoverable",
            "G",
            MAINT,
            NO_BLOCKER,
        ),
        threat(
            "P37-T10",
            "Directory Sync Failure",
            "I/O fault",
            "publish removal without persisting directory metadata",
            "sync fault fails closed; head and pointer stay valid",
            "HRV-052",
            "p37_reclamation::gc05_directory_sync_failure_fails_closed",
            "G",
            MAINT,
            NO_BLOCKER,
        ),
        threat(
            "P37-T11",
            "Stale Maintenance Plan",
            "concurrent committer",
            "execute a plan against a moved disk head",
            "second under-lock pointer read and index digest pin invalidate the plan",
            "HRV-011",
            "p37_retention::rt08_stale_plan_rejected_on_disk_head_drift",
            "B",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T12",
            "Writer Epoch Drift",
            "stale guard",
            "maintain with an outdated writer epoch",
            "guard.validate_commit enforces epoch/fence before plan and execute",
            "KLV-017/HRV-016",
            "p37_retention::rt07_lock_identity_invalid_for_maintenance",
            "B",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T13",
            "Disk Head Drift",
            "second writer",
            "remove files based on cached head memory",
            "every plan/execute re-reads the authoritative pointer under the lock",
            "HRV-011/DTI-019",
            "p37_retention::rt08_stale_plan_rejected_on_disk_head_drift",
            "B",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T14",
            "Lock Identity Replacement",
            "same-UID cooperator",
            "replace the lock object and continue maintenance",
            "(dev,inode) revalidation before plan and before each execution",
            "KLV-009/010",
            "p37_retention::rt07_lock_identity_invalid_for_maintenance",
            "B",
            FILE_IO,
            HOSTILE_UID,
        ),
        threat(
            "P37-T15",
            "Capacity Exhaustion",
            "long-running store",
            "delete history to make the next commit fit",
            "precheck refuses; the forbidden deletion path is HRV-030",
            "HRV-025..030",
            "p37_capacity::cp02_file_budget_exhaustion_fails_closed",
            "F",
            CAPACITY,
            NO_BLOCKER,
        ),
        threat(
            "P37-T16",
            "Snapshot Growth",
            "cumulative history",
            "publish an over-limit snapshot silently",
            "encoded length checked against the 4 MiB cap before publish",
            "HRV-025/DLV-037",
            "p37_capacity::cp04_snapshot_over_limit_rejected",
            "F",
            CAPACITY,
            NO_BLOCKER,
        ),
        threat(
            "P37-T17",
            "File Count Exhaustion",
            "generation accumulation",
            "exceed the 128-file run budget",
            "accounting rejects the 129th commit without moving the pointer",
            "HRV-027/DLV-039",
            "p37_capacity::cp02_file_budget_exhaustion_fails_closed",
            "F",
            CAPACITY,
            NO_BLOCKER,
        ),
        threat(
            "P37-T18",
            "Index Corruption",
            "bit damage",
            "trust a damaged index during maintenance",
            "head index/payload cross-validation blocks every plan",
            "HRV-004/DTI-033",
            "p37_maintenance_faults::mf19_transaction_index_integrity_failure",
            "A",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T19",
            "Receipt Identity Loss",
            "aggressive GC",
            "drop receipts needed for later ACK queries",
            "receipt identities are cumulative index facts covered by inheritance proof",
            "HRV-020/034",
            "p37_replay_after_gc::rp04_historical_receipt_query_after_gc",
            "D",
            REPLAY_GC,
            NO_BLOCKER,
        ),
        threat(
            "P37-T20",
            "Unverifiable Legacy V0 History",
            "mixed store",
            "reclaim or upgrade V0 generations implicitly",
            "V0 class is never eligible; no implicit migration path",
            "HRV-015/DTI-039",
            "p37_replay_after_gc::rp08_v0_history_is_not_upgraded_or_reclaimed",
            "I",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T21",
            "Rollback to Older Valid Snapshot",
            "same-UID writer",
            "point the pointer at an older self-consistent generation",
            "local high-water observation detects the regression when present",
            "HRV-041",
            "p37_rollback::rb03_rb04_observed_head_regression_detected",
            "H",
            REGRESSION,
            HOSTILE_UID,
        ),
        threat(
            "P37-T22",
            "Complete Store Replacement",
            "full sandbox writer",
            "swap every local artifact for an older consistent state",
            "no independent trust root exists; undetectability is disclosed, not hidden",
            "HRV-045",
            "p37_rollback::rb05_self_consistent_replacement_undetectable_without_trust_root",
            "H",
            HOSTILE_BLOCKED,
            HOSTILE_UID,
        ),
        threat(
            "P37-T23",
            "Hash Integrity as Authentication",
            "claim inflation",
            "present SHA-256 content checks as writer authentication",
            "forbidden claim tokens are unproduced; HRV-048 names the overclaim",
            "HRV-048",
            "p37_rollback::rb10_forbidden_rollback_claims_remain_unreachable",
            "J",
            STRUCTURAL,
            HOSTILE_UID,
        ),
        threat(
            "P37-T24",
            "Hostile Same-UID Modification",
            "arbitrary same-UID code",
            "bypass flock and rewrite sandbox files",
            "advisory flock coordinates cooperators only; no mandatory control",
            "HRV-055/KLV-045",
            "p37_rollback::rb05_self_consistent_replacement_undetectable_without_trust_root",
            "I",
            HOSTILE_BLOCKED,
            HOSTILE_UID,
        ),
        threat(
            "P37-T25",
            "Production Durability Overclaim",
            "marketing/process",
            "label local maintenance as production durability",
            "no production ACK/witness type; HRV-054 and RELEASE_BLOCKED pin the boundary",
            "HRV-054",
            "structural: maintenance surface exposes only local types",
            "J",
            STRUCTURAL,
            PROD,
        ),
        threat(
            "P37-T26",
            "Pending Temp Candidate Deletion",
            "interrupted commit",
            "reclaim an unknown-outcome temp as garbage",
            "temp presence flips predicate 9 and blocks all eligibility",
            "HRV-014",
            "p37_retention::rt06_pending_transaction_dependency_blocks",
            "B",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T27",
            "Foreign Owner Marker",
            "sandbox mix-up",
            "maintain a sandbox owned by another run",
            "owner marker validated at admission before any enumeration",
            "HRV-003",
            "p37_maintenance_faults::mf17_foreign_owner_encountered",
            "A",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T28",
            "Orphan Regex Deletion",
            "name-based cleanup",
            "delete files merely matching gen-*.snap",
            "classification requires decode + inheritance proof, never name alone",
            "HRV-001/013",
            "p37_maintenance_faults::ugc02_unknown_owner_file_is_preserved",
            "A",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T29",
            "Double Maintenance Execution",
            "duplicated supervisor call",
            "double-delete or double-count reclamation",
            "idempotent execute skips absent paths; repeated runs converge",
            "HRV-038",
            "p37_reclamation::gc04_repeated_maintenance_is_idempotent",
            "G",
            MAINT,
            NO_BLOCKER,
        ),
        threat(
            "P37-T30",
            "Unknown Snapshot Version",
            "future frame",
            "parse an unrecognized frame as reclaimable",
            "unknown magic/version fails decode and stays outside eligibility",
            "HRV-004/DTI-041",
            "p37_replay_after_gc::rp06_damaged_head_fails_closed_after_gc",
            "I",
            FILE_IO,
            NO_BLOCKER,
        ),
        threat(
            "P37-T31",
            "Maintenance ACK Loss",
            "termination after sync",
            "infer failure after a completed removal and roll business state back",
            "completed state is re-derived from disk; ACK_LOST report is idempotent",
            "HRV-053",
            "p37_reclamation::gc06_maintenance_ack_loss_keeps_completed_state",
            "G",
            MAINT,
            POWER,
        ),
        threat(
            "P37-T32",
            "Power-loss Durability Claim",
            "claim inflation",
            "present controlled termination as power-loss evidence",
            "SIGKILL is process-lifecycle evidence only; power loss stays unverified",
            "HRV-054/DTI-046",
            "structural: no block-device experiment is wired into the suite",
            "J",
            POWER_BLOCKED,
            POWER,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_matrix_has_56_unique_rows_matching_hrv() {
        let rows = p37_fault_matrix();
        assert_eq!(rows.len(), 56);
        let ids: std::collections::BTreeSet<&str> = rows.iter().map(|r| r.fault_id).collect();
        assert_eq!(ids.len(), 56);
        let codes: std::collections::BTreeSet<&str> =
            rows.iter().map(|r| r.expected_diagnostic).collect();
        assert_eq!(codes.len(), 56);
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(row.fault_id, format!("P37-F{:02}", index + 1));
            assert_eq!(row.expected_diagnostic, HRV::ALL[index].code());
            assert!(!row.actual_test.is_empty());
            assert!(!row.remaining_blocker.is_empty());
        }
    }

    #[test]
    fn threat_matrix_has_32_unique_rows() {
        let rows = p37_threat_matrix();
        assert_eq!(rows.len(), 32);
        let ids: std::collections::BTreeSet<&str> = rows.iter().map(|r| r.threat_id).collect();
        assert_eq!(ids.len(), 32);
        for row in &rows {
            assert!(!row.diagnostic.is_empty());
            assert!(!row.test_reference.is_empty());
            assert!(!row.evidence_level.is_empty());
        }
    }

    #[test]
    fn dimensions_match_p37_contract() {
        assert_eq!(p37_fault_matrix().len(), HRV::ALL.len());
        assert_eq!(p37_threat_matrix().len(), 32);
    }
}
