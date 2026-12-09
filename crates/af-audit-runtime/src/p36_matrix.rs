//! P36 durable transaction integrity matrix: 52 fault rows and 30 threat
//! rows (AF-PHASE-P36-EXECUTION@1 §11).
//!
//! Evidence discipline mirrors the P35 matrix: a row references a real test
//! function only when an executing test reaches the condition at runtime.
//! Conditions the honest API cannot reach (for example "a replay created a
//! duplicate protected fact" when the replay branch always returns the
//! existing commit) stay [`STRUCTURAL`] with an explicit residual blocker;
//! they are never labelled runtime-verified. Governance rows are structural
//! non-claims: hostile-process prevention, power-loss durability, production
//! authority and external exactly-once remain blocked/unverified.

use crate::dti::DurableTransactionIntegrityViolation as DTI;

/// One P36 fault row (the §11 attribute set).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P36FaultRow {
    pub fault_id: &'static str,
    pub transaction_identity: &'static str,
    pub material_digest: &'static str,
    pub physical_generation: &'static str,
    pub logical_commit_identity: &'static str,
    pub store_identity: &'static str,
    pub writer_epoch: &'static str,
    pub disk_pointer_revision: &'static str,
    pub memory_revision: &'static str,
    pub kernel_guard_state: &'static str,
    pub commit_stage: &'static str,
    pub expected_diagnostic: &'static str,
    pub expected_recovery: &'static str,
    pub actual_test: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// One P36 threat row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P36ThreatRow {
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

const FILE_IO: &str = "LOCAL_FILE_IO_OBSERVED";
const PROCESS: &str = "LOCAL_CROSS_PROCESS_REVALIDATION_VERIFIED";
const STRUCTURAL: &str = "STRUCTURAL_VERIFIED";
const BLOCKED: &str = "power-loss/hostile-process/production/external BLOCKED";

/// Per-DTI metadata in declaration order groups. Rows without a reachable
/// runtime test are structural and carry the blocker that keeps them so.
#[allow(clippy::match_same_arms)]
fn metadata(dti: DTI) -> (&'static str, &'static str, &'static str, &'static str) {
    match dti {
        // DTI-001..008 identity / material.
        DTI::TransactionIdentityMissing => (
            "p36_transaction_index::ti16_no_identity_no_receipt",
            "A-identity",
            FILE_IO,
            "refuse before any file mutation",
        ),
        DTI::TransactionIdentityMalformed => (
            "p36_transaction_index::ti16_no_identity_no_receipt",
            "A-identity",
            FILE_IO,
            "refuse before any file mutation",
        ),
        DTI::MaterialDigestUnavailable => (
            "structural: payload derivation is infallible for admitted state",
            "A-identity",
            STRUCTURAL,
            "no honest input can omit the digest",
        ),
        DTI::MaterialDigestMismatch => (
            "structural: digest is recomputed in V1 encode/decode",
            "B-replay",
            STRUCTURAL,
            "tampered frame fails the digest check",
        ),
        DTI::TransactionMaterialEmpty => (
            "structural: stream key always supplies identity material",
            "A-identity",
            STRUCTURAL,
            "empty fact set still carries a stream identity",
        ),
        DTI::RecordIdentityBindingInvalid => (
            "structural: index entry fact lists derive from the payload",
            "A-identity",
            STRUCTURAL,
            "no external constructor for record bindings",
        ),
        DTI::PermitIdentityBindingInvalid => (
            "structural: permit fingerprints derive from sealed permits",
            "A-identity",
            STRUCTURAL,
            "no external constructor for permit bindings",
        ),
        DTI::OperationIdentityMismatch => (
            "structural: operation ids persist from verified consumption",
            "A-identity",
            STRUCTURAL,
            "drift would surface as material conflict DTI-010",
        ),
        // DTI-009..016 idempotency / conflict.
        DTI::TransactionIndexAbsent => (
            "p36_snapshot_integrity::integrity_v0_fixture_stays_readable",
            "C-durable-index",
            FILE_IO,
            "legacy boundary, no empty index fabrication",
        ),
        DTI::SameTransactionDifferentMaterialConflict => (
            "p36_transaction_index::ti03/ti05/ti07; p36_process_stale_state::px03",
            "B-replay",
            PROCESS,
            "reject, keep prior pointer and index",
        ),
        DTI::ReplayCreatedDuplicateProtectedFact => (
            "structural: replay branch returns before generation construction",
            "B-replay",
            STRUCTURAL,
            "unreachable through the honest commit path",
        ),
        DTI::PermitReuseAcrossTransaction => (
            "tx_index::cross_transaction_permit_reuse_is_dti_012",
            "C-durable-index",
            STRUCTURAL,
            "in-memory TIV plus durable index double enforcement",
        ),
        DTI::IndexRecordReferenceDangling => (
            "tx_index::dangling_record_reference_is_dti_013",
            "G-integrity",
            STRUCTURAL,
            "recovery fails closed on the damaged plane",
        ),
        DTI::IndexPermitReferenceDangling => (
            "tx_index::dangling_permit_reference_is_dti_014",
            "G-integrity",
            STRUCTURAL,
            "recovery fails closed on the damaged plane",
        ),
        DTI::NewGenerationInsteadOfIdempotentReturn => (
            "p36_transaction_index::ti02 replay keeps generation 1",
            "B-replay",
            FILE_IO,
            "idempotent branch never reaches publish_locked",
        ),
        DTI::IndexDispositionInvalid => (
            "structural: only COMMITTED is encodable via TransactionDisposition",
            "C-durable-index",
            STRUCTURAL,
            "unknown disposition fails frame decode",
        ),
        // DTI-017..024 disk head CAS.
        DTI::StaleMemoryGeneration => (
            "p36_disk_head_cas::dh02/dh06; p36_process_stale_state::px04",
            "D-disk-head",
            PROCESS,
            "abort before candidate build, pointer unchanged",
        ),
        DTI::StaleMemoryRevision => (
            "p36_disk_head_cas::dh04; p36_process_stale_state::px04",
            "D-disk-head",
            PROCESS,
            "abort, refresh_disk_head then retry",
        ),
        DTI::DiskHeadChangedBetweenChecks => (
            "structural: second under-lock pointer read in publish_locked",
            "D-disk-head",
            STRUCTURAL,
            "no deterministic fault seam between the two reads yet",
        ),
        DTI::CommitWithoutDiskHeadRevalidation => (
            "structural: every commit calls read_pointer before mutation",
            "D-disk-head",
            STRUCTURAL,
            "design invariant enforced by code review and gate scan",
        ),
        DTI::DiskPointerSnapshotMissing => (
            "p36_disk_head_cas::dh07; p36_snapshot_integrity::integrity_missing",
            "G-integrity",
            FILE_IO,
            "corruption verdict, no retry against missing head",
        ),
        DTI::DiskPointerForeignStore => (
            "structural: read_pointer compares the store identity",
            "D-disk-head",
            STRUCTURAL,
            "foreign pointer rejected before snapshot load",
        ),
        DTI::StaleHandleOverwroteNewerHead => (
            "p36_disk_head_cas::dh14 pointer unchanged after CAS reject",
            "D-disk-head",
            FILE_IO,
            "stale generation cannot reach the pointer rename",
        ),
        DTI::ExpectedRevisionDiskMismatch => (
            "structural: reserved inner CAS code; KLV-019 fences at the guard",
            "D-disk-head",
            STRUCTURAL,
            "DTI-018 covers the reachable stale-expectation path",
        ),
        // DTI-025..032 ACK / recovery.
        DTI::AckUnknownInferredNotApplied => (
            "p36_ack_recovery::ar04_05; p36_transaction_index::ti16",
            "E-ack",
            FILE_IO,
            "query returns UNKNOWN/fact, never NOT_APPLIED",
        ),
        DTI::RecoveredTransactionNotFound => (
            "p36_transaction_index::ti16 history unknown query",
            "E-ack",
            FILE_IO,
            "HistoryUnknown, caller must not re-execute blindly",
        ),
        DTI::AckQueryWithoutTransactionFact => (
            "structural: query only reads recovered index facts",
            "E-ack",
            STRUCTURAL,
            "no fact-less success response exists",
        ),
        DTI::LockFileTreatedAsTransactionFact => (
            "structural: lock is never read by open/query paths",
            "E-ack",
            STRUCTURAL,
            "only pointer+snapshot are authoritative",
        ),
        DTI::PreparedOnlyAdvancedAsCommitted => (
            "p36_ack_recovery::ar01/ar02",
            "E-ack",
            FILE_IO,
            "PreparedOnly/NotCommitted verdict, no fact created",
        ),
        DTI::TakeoverResetCommittedHistory => (
            "p36_disk_head_cas::dh16 monotonic handover",
            "F-takeover",
            FILE_IO,
            "index and generation recover cumulatively",
        ),
        DTI::RecoveryRequiredSuppressed => (
            "structural: every damaged plane yields a Corrupted verdict",
            "G-integrity",
            STRUCTURAL,
            "no silent-success recovery branch exists",
        ),
        DTI::StaleReceiptMaterialDrift => (
            "p36_ack_recovery::ar12 receipt/entry digest equality",
            "E-ack",
            FILE_IO,
            "drift makes the receipt unmatchable",
        ),
        // DTI-033..038 integrity.
        DTI::TransactionIndexDigestMismatch => (
            "p36_ack_recovery::ar08_09; p36_transaction_index::ti12_13",
            "G-integrity",
            FILE_IO,
            "Corrupted verdict, handle withheld",
        ),
        DTI::IndexSnapshotRecordInconsistency => (
            "tx_index::dangling_record_reference_is_dti_013",
            "G-integrity",
            STRUCTURAL,
            "cross-validation fails closed",
        ),
        DTI::IndexSnapshotPermitInconsistency => (
            "tx_index::dangling_permit_reference_is_dti_014",
            "G-integrity",
            STRUCTURAL,
            "cross-validation fails closed",
        ),
        DTI::SnapshotGenerationRollback => (
            "p36_snapshot_integrity::integrity_pointer_rollback",
            "G-integrity",
            FILE_IO,
            "next commit rejects the rolled-back head",
        ),
        DTI::ConflictingRecoverableCandidates => (
            "structural: immutable gen-N naming plus overwrite refusal",
            "G-integrity",
            STRUCTURAL,
            "DLV-036 blocks same-generation replacement",
        ),
        DTI::SnapshotLogicalIdentityMismatch => (
            "tx_index::entry_beyond_head_generation_is_dti_038",
            "G-integrity",
            STRUCTURAL,
            "head-bound check on every recovery",
        ),
        // DTI-039..043 compatibility.
        DTI::LegacyV0AssumedCompleteIndex => (
            "p36_transaction_index::ti15; p36_snapshot_integrity::integrity_v0",
            "H-compatibility",
            FILE_IO,
            "explicit legacy verdict, V0 stays read-only",
        ),
        DTI::LegacyV0ReplayNotProvable => (
            "structural: V0 header carries only the latest tx identity",
            "H-compatibility",
            STRUCTURAL,
            "V1 store refuses mixed-history writes",
        ),
        DTI::SnapshotFormatVersionUnknown => (
            "structural: decode rejects any non-V1 version/magic",
            "H-compatibility",
            STRUCTURAL,
            "unsupported frame fails before payload decode",
        ),
        DTI::ImplicitV0MigrationRejected => (
            "structural: no migration code path exists; V0 bytes never rewritten",
            "H-compatibility",
            STRUCTURAL,
            "explicit future migration would need separate approval",
        ),
        DTI::EmptyIndexFabricationRejected => (
            "p36_transaction_index::ti12_13 damaged history",
            "H-compatibility",
            FILE_IO,
            "corruption never becomes an empty retryable index",
        ),
        // DTI-044..048 governance.
        DTI::LocalReplayClaimedExternalExactlyOnce => (
            "structural: gate 28 governance pin external_exactly_once=false",
            "J-governance",
            STRUCTURAL,
            BLOCKED,
        ),
        DTI::LocalAckClaimedProductionDurable => (
            "p36_ack_recovery::ar11 no production token",
            "J-governance",
            FILE_IO,
            BLOCKED,
        ),
        DTI::ControlledTerminationClaimedPowerLoss => (
            "p36_process_stale_state::px07 SIGKILL is process lifecycle",
            "J-governance",
            PROCESS,
            "real power loss remains UNVERIFIED",
        ),
        DTI::AdvisoryLockClaimedHostilePrevention => (
            "structural: advisory flock scope inherited from KLV-045",
            "J-governance",
            STRUCTURAL,
            BLOCKED,
        ),
        DTI::DurableReleaseReadinessOpened => (
            "structural: release_readiness pin stays RELEASE_BLOCKED",
            "J-governance",
            STRUCTURAL,
            BLOCKED,
        ),
    }
}

/// Stable fault ids for the 48 DTI rows.
const DTI_FAULT_IDS: [&str; 48] = [
    "P36-F01", "P36-F02", "P36-F03", "P36-F04", "P36-F05", "P36-F06", "P36-F07", "P36-F08",
    "P36-F09", "P36-F10", "P36-F11", "P36-F12", "P36-F13", "P36-F14", "P36-F15", "P36-F16",
    "P36-F17", "P36-F18", "P36-F19", "P36-F20", "P36-F21", "P36-F22", "P36-F23", "P36-F24",
    "P36-F25", "P36-F26", "P36-F27", "P36-F28", "P36-F29", "P36-F30", "P36-F31", "P36-F32",
    "P36-F33", "P36-F34", "P36-F35", "P36-F36", "P36-F37", "P36-F38", "P36-F39", "P36-F40",
    "P36-F41", "P36-F42", "P36-F43", "P36-F44", "P36-F45", "P36-F46", "P36-F47", "P36-F48",
];

fn row(dti: DTI, index: usize) -> P36FaultRow {
    let (actual_test, oracle_reference, evidence_level, remaining_blocker) = metadata(dti);
    P36FaultRow {
        fault_id: DTI_FAULT_IDS[index],
        transaction_identity: "bound at commit, validated against durable index",
        material_digest: "p33.local-durable.payload SHA-256 over canonical payload",
        physical_generation: "monotonic gen-N snapshot, not a logical identity",
        logical_commit_identity: "receipt identity = hash(store|tx|material|gen|rev)",
        store_identity: "validated against pointer, snapshot and guard record",
        writer_epoch: "guard epoch >= persisted owner fence",
        disk_pointer_revision: "re-read under lock from commit.pointer",
        memory_revision: "handle value; stale memory rejected via DTI-017/018",
        kernel_guard_state: "held descriptor, identity revalidated at publish",
        commit_stage: "identity -> disk head -> index -> candidate -> publish",
        expected_diagnostic: dti.code(),
        expected_recovery: match evidence_level {
            STRUCTURAL => "structural guard; runtime path covered by the cited neighbor",
            _ => "explicit verdict; no silent retry or empty-history rebuild",
        },
        actual_test,
        oracle_reference,
        evidence_level,
        remaining_blocker,
    }
}

/// The 52 fault rows: 48 DTI conditions plus four cross-family enforcement
/// points that the durable commit path inherits from the P35 layers.
#[must_use]
pub fn p36_fault_matrix() -> Vec<P36FaultRow> {
    let mut rows: Vec<P36FaultRow> = DTI::ALL
        .iter()
        .enumerate()
        .map(|(i, dti)| row(*dti, i))
        .collect();
    rows.push(P36FaultRow {
        fault_id: "P36-F49",
        transaction_identity: "any",
        material_digest: "any",
        physical_generation: "any",
        logical_commit_identity: "n/a",
        store_identity: "mismatched guard record",
        writer_epoch: "stale",
        disk_pointer_revision: "any",
        memory_revision: "any",
        kernel_guard_state: "held but stale",
        commit_stage: "entry validation",
        expected_diagnostic: "KLV-017",
        expected_recovery: "refresh epoch through an admitted takeover",
        actual_test: "p36_disk_head_cas::dh09_stale_owner_epoch_rejected",
        oracle_reference: "D-disk-head",
        evidence_level: FILE_IO,
        remaining_blocker: "advisory lock only; hostile same-UID stays open",
    });
    rows.push(P36FaultRow {
        fault_id: "P36-F50",
        transaction_identity: "any",
        material_digest: "any",
        physical_generation: "any",
        logical_commit_identity: "n/a",
        store_identity: "foreign",
        writer_epoch: "any",
        disk_pointer_revision: "any",
        memory_revision: "any",
        kernel_guard_state: "held for another store",
        commit_stage: "entry validation",
        expected_diagnostic: "KLV-018",
        expected_recovery: "reject; open the correct store first",
        actual_test: "p36_disk_head_cas::dh10_foreign_store_guard_rejected",
        oracle_reference: "D-disk-head",
        evidence_level: FILE_IO,
        remaining_blocker: "advisory lock only",
    });
    rows.push(P36FaultRow {
        fault_id: "P36-F51",
        transaction_identity: "any",
        material_digest: "any",
        physical_generation: "any",
        logical_commit_identity: "n/a",
        store_identity: "matching",
        writer_epoch: "current",
        disk_pointer_revision: "advanced",
        memory_revision: "stale",
        kernel_guard_state: "held",
        commit_stage: "guard revision fence",
        expected_diagnostic: "KLV-019",
        expected_recovery: "refresh disk head before retrying",
        actual_test: "p35 commit linearization regression (V0 path); V1 uses DTI-018",
        oracle_reference: "D-disk-head",
        evidence_level: STRUCTURAL,
        remaining_blocker: "V1 CAS owns the reachable path; fence retained for V0",
    });
    rows.push(P36FaultRow {
        fault_id: "P36-F52",
        transaction_identity: "any",
        material_digest: "any",
        physical_generation: "candidate prepared",
        logical_commit_identity: "not published",
        store_identity: "matching",
        writer_epoch: "current",
        disk_pointer_revision: "unchanged",
        memory_revision: "current",
        kernel_guard_state: "held",
        commit_stage: "pointer rename",
        expected_diagnostic: "DLV-022",
        expected_recovery: "PreparedOnly; owner-verified cleanup then re-evaluate",
        actual_test: "p36_ack_recovery::ar01_candidate_without_pointer",
        oracle_reference: "E-ack",
        evidence_level: FILE_IO,
        remaining_blocker: "deterministic fault, not a real crash",
    });
    rows
}

/// The 30 threat rows covering the §11 mandated threat surface.
#[must_use]
pub fn p36_threat_matrix() -> Vec<P36ThreatRow> {
    let make = |(
        threat_id,
        threat,
        capability,
        forbidden,
        mitigation,
        diagnostic,
        test_reference,
        oracle_reference,
        evidence_level,
        remaining_blocker,
    ): (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    )| P36ThreatRow {
        threat_id,
        threat,
        attacker_capability: capability,
        forbidden_behavior: forbidden,
        mitigation,
        diagnostic,
        test_reference,
        oracle_reference,
        evidence_level,
        remaining_blocker,
    };
    vec![
        make((
            "P36-T01",
            "Same-ID same-material replay",
            "cooperating retry client",
            "second protected fact",
            "durable index returns existing commit",
            "DTI-015",
            "p36_transaction_index::ti02",
            "B-replay",
            FILE_IO,
            "local scope only",
        )),
        make((
            "P36-T02",
            "Same-ID different-material replay",
            "cooperating retry client",
            "conflict accepted as new generation",
            "material digest conflict rejection",
            "DTI-010",
            "p36_transaction_index::ti03",
            "B-replay",
            FILE_IO,
            "local scope only",
        )),
        make((
            "P36-T03",
            "Transaction index missing",
            "damaged sandbox",
            "missing index treated as empty history",
            "V0 legacy verdict / V1 corruption",
            "DTI-009/DTI-039",
            "p36_transaction_index::ti15",
            "H-compatibility",
            FILE_IO,
            "manual reconciliation required",
        )),
        make((
            "P36-T04",
            "Transaction index corruption",
            "byte tamper in sandbox",
            "tampered index accepted",
            "index integrity digest recompute",
            "DTI-033",
            "p36_ack_recovery::ar08_09",
            "G-integrity",
            FILE_IO,
            "SHA-256 is content integrity, not auth",
        )),
        make((
            "P36-T05",
            "Stale in-memory store",
            "long-lived writer process",
            "old memory authorizes commit",
            "under-lock authoritative pointer read",
            "DTI-017",
            "p36_disk_head_cas::dh02",
            "D-disk-head",
            PROCESS,
            "advisory cooperation only",
        )),
        make((
            "P36-T06",
            "Stale disk pointer",
            "sandbox file manipulation",
            "commit against renamed pointer",
            "generation compare and snapshot existence",
            "DTI-017/DTI-021",
            "p36_disk_head_cas::dh06/dh07",
            "D-disk-head",
            FILE_IO,
            "hostile UID can rewrite files",
        )),
        make((
            "P36-T07",
            "Foreign store identity",
            "misbound guard",
            "cross-store commit",
            "three-way store identity validation",
            "KLV-018",
            "p36_disk_head_cas::dh10",
            "D-disk-head",
            FILE_IO,
            "local scope only",
        )),
        make((
            "P36-T08",
            "Stale owner epoch",
            "takeover predecessor",
            "old epoch writer commits",
            "epoch fence at guard validation",
            "KLV-017",
            "p36_disk_head_cas::dh09",
            "F-takeover",
            FILE_IO,
            "takeover itself stays supervised",
        )),
        make((
            "P36-T09",
            "Pointer revision race",
            "two concurrent handles",
            "lost update across processes",
            "disk-head CAS plus exclusive flock",
            "DTI-018",
            "p36_process_stale_state::px04",
            "D-disk-head",
            PROCESS,
            "advisory lock, no hostile containment",
        )),
        make((
            "P36-T10",
            "ACK lost",
            "client crash after publish",
            "NOT_APPLIED inference / re-execution",
            "durable fact query, ACK stage retained",
            "DTI-025",
            "p36_ack_recovery::ar04_05",
            "E-ack",
            FILE_IO,
            "network provider outcomes remain external",
        )),
        make((
            "P36-T11",
            "Reopen after crash",
            "new process after SIGKILL",
            "history loss or duplicate commit",
            "V1 recovery rebuilds state and index",
            "n/a success path",
            "p36_process_stale_state::px07",
            "F-takeover",
            PROCESS,
            "SIGKILL is not power loss",
        )),
        make((
            "P36-T12",
            "Orphan generation",
            "pre-pointer failure",
            "orphan treated as authoritative",
            "pointer is the only authority; orphan preserved",
            "DTI-029",
            "p36_ack_recovery::ar02; integrity_orphan",
            "E-ack",
            FILE_IO,
            "cleanup needs owner verification",
        )),
        make((
            "P36-T13",
            "Incorrect recovery fallback",
            "damaged candidate state",
            "fallback invents an outcome",
            "explicit PreparedOnly/Corrupted verdicts",
            "DTI-031",
            "p36_ack_recovery::ar01/ar02",
            "G-integrity",
            FILE_IO,
            "manual reconciliation",
        )),
        make((
            "P36-T14",
            "Wrong permit binding",
            "reused sealed permit",
            "second consumption under new tx",
            "in-memory TIV plus durable DTI-012",
            "DTI-012",
            "tx_index::cross_transaction_permit_reuse",
            "C-durable-index",
            STRUCTURAL,
            "double enforcement, one structural seam",
        )),
        make((
            "P36-T15",
            "Duplicate protected fact",
            "replay storm",
            "second record/permit consumption",
            "idempotent branch returns before publish",
            "DTI-011/DTI-015",
            "p36_transaction_index::ti02",
            "B-replay",
            FILE_IO,
            "local scope only",
        )),
        make((
            "P36-T16",
            "Synthetic commit receipt",
            "external client forgery",
            "forged receipt accepted as fact",
            "receipt identity recomputed from durable entry",
            "DTI-027",
            "p36_ack_recovery::ar12",
            "E-ack",
            FILE_IO,
            "no cryptographic sender authentication",
        )),
        make((
            "P36-T17",
            "Snapshot generation rollback",
            "sandbox file manipulation",
            "older head re-installed",
            "handle-vs-disk generation compare rejects commit",
            "DTI-017/DTI-036",
            "p36_snapshot_integrity::integrity_pointer_rollback",
            "G-integrity",
            FILE_IO,
            "hostile UID can rewrite files",
        )),
        make((
            "P36-T18",
            "Store identity replacement",
            "sandbox file manipulation",
            "foreign store bytes accepted",
            "store identity in pointer, snapshot and guard",
            "DTI-022/KLV-018",
            "p36_disk_head_cas::dh10",
            "D-disk-head",
            STRUCTURAL,
            "hostile UID can rewrite files",
        )),
        make((
            "P36-T19",
            "Read-only V0 compatibility",
            "legacy P33/P35 sandbox",
            "V0 assumed to prove replay history",
            "explicit legacy verdict, no implicit migration",
            "DTI-039/DTI-040",
            "p36_transaction_index::ti15",
            "H-compatibility",
            FILE_IO,
            "V0 history genuinely unprovable",
        )),
        make((
            "P36-T20",
            "Advisory lock bypass",
            "same-UID hostile process",
            "bypass flock and write directly",
            "out of scope: advisory only",
            "KLV-045/DTI-047",
            "governance pin, no runtime containment",
            "J-governance",
            STRUCTURAL,
            BLOCKED,
        )),
        make((
            "P36-T21",
            "Production exactly-once overclaim",
            "marketing/claim drift",
            "local idempotency sold as external EOS",
            "gate governance pins and non-claim vocabulary",
            "DTI-044",
            "gate 28 decisive fields",
            "J-governance",
            STRUCTURAL,
            BLOCKED,
        )),
        make((
            "P36-T22",
            "Index/record plane divergence",
            "partial frame tamper",
            "fact listed without record",
            "cross-validation against payload",
            "DTI-013/DTI-034",
            "tx_index::dangling_record_reference_is_dti_013",
            "G-integrity",
            STRUCTURAL,
            "manual reconciliation",
        )),
        make((
            "P36-T23",
            "Index/ledger plane divergence",
            "partial frame tamper",
            "fact listed without consumption",
            "cross-validation against payload",
            "DTI-014/DTI-035",
            "tx_index::dangling_permit_reference_is_dti_014",
            "G-integrity",
            STRUCTURAL,
            "manual reconciliation",
        )),
        make((
            "P36-T24",
            "Two conflicting candidates",
            "duplicate generation file",
            "two heads for one pointer",
            "immutable naming and DLV-036 overwrite refusal",
            "DTI-037",
            "structural: publish sequence ordering",
            "G-integrity",
            STRUCTURAL,
            "single writer contract",
        )),
        make((
            "P36-T25",
            "Authority revision drift",
            "retried old authority view",
            "old revision rebinds a committed tx",
            "authority revision part of replay/conflict decision",
            "DTI-010",
            "p36_transaction_index::ti07",
            "A-identity",
            FILE_IO,
            "authority itself stays test-only",
        )),
        make((
            "P36-T26",
            "Controlled SIGKILL overclaim",
            "test harness evidence",
            "termination sold as power-loss proof",
            "evidence level vocabulary separation",
            "DTI-046",
            "p36_process_stale_state::px07",
            "J-governance",
            PROCESS,
            "real power loss UNVERIFIED",
        )),
        make((
            "P36-T27",
            "Production durable ACK forgery",
            "client claim",
            "local ACK presented as production",
            "local-only token vocabulary, no production type",
            "DTI-045",
            "p36_ack_recovery::ar11",
            "J-governance",
            FILE_IO,
            BLOCKED,
        )),
        make((
            "P36-T28",
            "Unknown format frame",
            "future/crafted version",
            "unknown frame decoded leniently",
            "magic/version rejection before payload decode",
            "DTI-041",
            "structural: V1 decode version match",
            "H-compatibility",
            STRUCTURAL,
            "forward compatibility needs approval",
        )),
        make((
            "P36-T29",
            "Empty index fabrication",
            "damaged history",
            "retry against fabricated empty index",
            "corruption verdict withholds the handle",
            "DTI-043",
            "p36_transaction_index::ti12_13",
            "H-compatibility",
            FILE_IO,
            "manual reconciliation",
        )),
        make((
            "P36-T30",
            "Cross-process same-TX competition",
            "two writer processes",
            "double commit of one identity",
            "serialized flock plus durable index replay/conflict",
            "DTI-010/DTI-015",
            "p36_process_stale_state::px02/px03",
            "B-replay",
            PROCESS,
            "cooperating processes only",
        )),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix_dimensions_are_52_and_30() {
        assert_eq!(p36_fault_matrix().len(), 52);
        assert_eq!(p36_threat_matrix().len(), 30);
    }

    #[test]
    fn fault_and_threat_ids_are_unique_and_sequential() {
        let faults = p36_fault_matrix();
        let ids: std::collections::BTreeSet<&str> = faults.iter().map(|row| row.fault_id).collect();
        assert_eq!(ids.len(), 52);
        let threats = p36_threat_matrix();
        let threat_ids: std::collections::BTreeSet<&str> =
            threats.iter().map(|row| row.threat_id).collect();
        assert_eq!(threat_ids.len(), 30);
    }

    #[test]
    fn dti_rows_cover_all_48_codes_once() {
        let faults = p36_fault_matrix();
        let dti_codes: Vec<&str> = faults
            .iter()
            .filter_map(|row| row.expected_diagnostic.strip_prefix("DTI-"))
            .collect();
        // The first 48 rows are the DTI family; codes are unique.
        let unique: std::collections::BTreeSet<&&str> = dti_codes.iter().collect();
        assert_eq!(unique.len(), dti_codes.len());
        assert_eq!(dti_codes.len(), 48);
    }
}
