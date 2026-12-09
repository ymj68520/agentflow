//! P33 restricted local durable prototype matrix (DLV family): 40 fault
//! rows and 24 threat rows. Each row is deterministic, sandbox-confined and
//! carries an explicit evidence level. No row claims power-loss, process
//! abort, multi-process linearization or production durability.

/// One P33 fault row (16 attributes per spec §14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P33FaultRow {
    pub fault_id: &'static str,
    pub filesystem_stage: &'static str,
    pub transaction_identity: &'static str,
    pub store_identity: &'static str,
    pub generation: &'static str,
    pub owner_fence: &'static str,
    pub expected_revision: &'static str,
    pub write_set: &'static str,
    pub commit_pointer_state: &'static str,
    pub sync_state: &'static str,
    pub expected_diagnostic: &'static str,
    pub expected_recovery: &'static str,
    pub test_reference: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub remaining_blocker: &'static str,
}

/// One P33 threat row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P33ThreatRow {
    pub threat_id: &'static str,
    pub attacker_capability: &'static str,
    pub forbidden_behavior: &'static str,
    pub mitigation: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub evidence_level: &'static str,
}

const MODEL: &str = "LOCAL_FILE_IO_OBSERVED";
const TX: &str = "single-writer protected transaction";
const STORE: &str = "p33-test-store";
const BLOCKED: &str = "power-loss/abort/multi-process/production durability BLOCKED";

/// The 40 deterministic P33 fault rows.
#[must_use]
pub fn p33_fault_matrix() -> Vec<P33FaultRow> {
    let rows: &[(&str, &str, &str, &str)] = &[
        // Sandbox admission DLV-001..006.
        ("P33-F01", "admission", "DLV-001", "dl10/path tests"),
        (
            "P33-F02",
            "admission traversal",
            "DLV-002",
            "local_durable_prototype",
        ),
        ("P33-F03", "admission symlink", "DLV-003", "ensure_within"),
        ("P33-F04", "owner marker", "DLV-004", "dl10"),
        ("P33-F05", "capacity check", "DLV-005", "admission contract"),
        ("P33-F06", "single writer", "DLV-006", "store prototype"),
        // Snapshot encode/integrity DLV-007..014.
        ("P33-F07", "magic parse", "DLV-007", "snapshot codec tests"),
        (
            "P33-F08",
            "version parse",
            "DLV-008",
            "snapshot codec tests",
        ),
        ("P33-F09", "store identity", "DLV-009", "dl06"),
        ("P33-F10", "generation monotonicity", "DLV-010", "dl07"),
        (
            "P33-F11",
            "payload length",
            "DLV-011",
            "snapshot codec tests",
        ),
        ("P33-F12", "payload digest", "DLV-012", "dl04"),
        (
            "P33-F13",
            "truncated bytes",
            "DLV-013",
            "snapshot codec tests",
        ),
        (
            "P33-F14",
            "unknown field",
            "DLV-014",
            "snapshot codec tests",
        ),
        // Commit/sync/rename DLV-015..024.
        ("P33-F15", "temp create", "DLV-015", "dl08"),
        ("P33-F16", "temp write", "DLV-016", "dl08"),
        ("P33-F17", "file sync", "DLV-017", "dl08"),
        ("P33-F18", "generation rename", "DLV-018", "dl08"),
        ("P33-F19", "generation dir sync", "DLV-019", "dl08"),
        ("P33-F20", "pointer write", "DLV-020", "dl08"),
        ("P33-F21", "pointer sync", "DLV-021", "dl08"),
        ("P33-F22", "pointer rename", "DLV-022", "dl08"),
        ("P33-F23", "final dir sync", "DLV-023", "dl08"),
        ("P33-F24", "ack ordering", "DLV-024", "dl09"),
        // Recovery/replay/corruption DLV-025..034.
        ("P33-F25", "pointer missing", "DLV-025", "dl03"),
        ("P33-F26", "pointer corrupt", "DLV-026", "dl05"),
        ("P33-F27", "snapshot missing", "DLV-027", "recovery tests"),
        ("P33-F28", "owner fence", "DLV-028", "snapshot header"),
        (
            "P33-F29",
            "transaction index",
            "DLV-029",
            "ledger reconstruction",
        ),
        ("P33-F30", "orphan generation", "DLV-030", "dl08"),
        ("P33-F31", "orphan candidate", "DLV-031", "dl08"),
        (
            "P33-F32",
            "pointer/snapshot mismatch",
            "DLV-032",
            "recovery tests",
        ),
        ("P33-F33", "replay duplicate", "DLV-033", "dl07"),
        (
            "P33-F34",
            "conflicting replay",
            "DLV-034",
            "ledger single-use",
        ),
        // Path/budget/ownership DLV-035..040.
        ("P33-F35", "path escape", "DLV-035", "ensure_within"),
        (
            "P33-F36",
            "unknown overwrite",
            "DLV-036",
            "dl08 fresh sandbox",
        ),
        ("P33-F37", "snapshot size", "DLV-037", "dl11"),
        ("P33-F38", "sandbox bytes", "DLV-038", "account_bytes"),
        ("P33-F39", "file count", "DLV-039", "account_bytes"),
        ("P33-F40", "transaction count", "DLV-040", "write budget"),
    ];
    rows.iter()
        .map(
            |(fault_id, filesystem_stage, expected_diagnostic, test_reference)| P33FaultRow {
                fault_id,
                filesystem_stage,
                transaction_identity: TX,
                store_identity: STORE,
                generation: "monotonic u64 starting at 1",
                owner_fence: "p33-test-owner fence 1",
                expected_revision: "state_revision == generation",
                write_set: "single ProtectedAppendState snapshot",
                commit_pointer_state: "two-line store+generation pointer",
                sync_state: "file + two directory sync_all",
                expected_diagnostic,
                expected_recovery: "explicit LocalRecoveryVerdict, never silent not-applied",
                test_reference,
                oracle_reference: "local-durable-prototype-oracle",
                evidence_level: MODEL,
                remaining_blocker: BLOCKED,
            },
        )
        .collect()
}

/// The 24 P33 threat rows.
#[must_use]
pub fn p33_threat_matrix() -> Vec<P33ThreatRow> {
    let rows: &[(&str, &str, &str, &str, &str, &str)] = &[
        (
            "P33-T01",
            "unapproved directory",
            "write outside target experiment area",
            "admit() canonicalizes and confines to the sandbox",
            "DLV-001",
            "dl01",
        ),
        (
            "P33-T02",
            "path traversal",
            "escape via ../ segment",
            "ensure_within rejects ParentDir components",
            "DLV-002",
            "path safety",
        ),
        (
            "P33-T03",
            "symlink escape",
            "redirect writes through a symlink",
            "symlink_metadata check rejects symlinks",
            "DLV-003",
            "ensure_within",
        ),
        (
            "P33-T04",
            "foreign owner",
            "reuse another run's sandbox",
            "owner marker identity checked before open/cleanup",
            "DLV-004",
            "dl10",
        ),
        (
            "P33-T05",
            "lost ACK",
            "treat an ack-lost commit as not applied",
            "commit stays durable; ACK stage reported explicitly",
            "DLV-024",
            "dl09",
        ),
        (
            "P33-T06",
            "lost commit pointer",
            "recover without a published pointer",
            "missing pointer yields NotCommitted/PreparedOnly verdict",
            "DLV-025",
            "dl03",
        ),
        (
            "P33-T07",
            "corrupted snapshot",
            "load tampered bytes as committed",
            "payload digest verification fails closed",
            "DLV-012",
            "dl04",
        ),
        (
            "P33-T08",
            "torn candidate",
            "read a partial temp file as a generation",
            "only renamed generations are referenced by the pointer",
            "DLV-031",
            "dl08",
        ),
        (
            "P33-T09",
            "incorrect generation",
            "roll the generation backwards",
            "generation regression rejected",
            "DLV-010",
            "dl07",
        ),
        (
            "P33-T10",
            "stale revision",
            "load an older snapshot via the pointer",
            "pointer resolves the exact generation file",
            "DLV-032",
            "recovery",
        ),
        (
            "P33-T11",
            "duplicate transaction",
            "create two facts for one identity",
            "ledger single-use index rebuilt and enforced",
            "DLV-033",
            "dl07",
        ),
        (
            "P33-T12",
            "replay different material",
            "accept same identity new material",
            "idempotency conflict rejected on recovery",
            "DLV-034",
            "ledger",
        ),
        (
            "P33-T13",
            "multi-writer conflict",
            "two writers publish concurrently",
            "single-writer store contract; no coordination protocol",
            "DLV-006",
            "store contract",
        ),
        (
            "P33-T14",
            "sync failure",
            "ACK before data is durable",
            "fault injection blocks before the pointer publish",
            "DLV-017",
            "dl08",
        ),
        (
            "P33-T15",
            "rename failure",
            "leave a half-published generation",
            "modeled rename fault leaves no committed pointer",
            "DLV-018",
            "dl08",
        ),
        (
            "P33-T16",
            "resource exhaustion",
            "exceed byte/file/transaction budget",
            "hard counters reject over-budget writes",
            "DLV-037",
            "dl11",
        ),
        (
            "P33-T17",
            "unknown outcome",
            "guess applied vs not from file presence",
            "nine explicit recovery verdicts classify every state",
            "DLV-026",
            "recovery enum",
        ),
        (
            "P33-T18",
            "durable overclaim",
            "call local persistence power-loss proof",
            "capability matrix pins power-loss/abort as UNVERIFIED",
            "DLV-041",
            "durability projection",
        ),
        (
            "P33-T19",
            "cross-process authority",
            "assume single-process sync is distributed",
            "experimental store exposes no cross-process protocol",
            "DLV-045",
            "claim boundary",
        ),
        (
            "P33-T20",
            "privileged local tampering",
            "trust the content digest against a malicious admin",
            "digest is integrity-only, not a signature or anchor",
            "DLV-012",
            "snapshot doc",
        ),
        (
            "P33-T21",
            "production witness minting",
            "derive a production witness from local state",
            "store returns only LOCAL_PROTOTYPE receipts",
            "DLV-044",
            "dl12",
        ),
        (
            "P33-T22",
            "production durable ACK",
            "promote an in-memory result to durable",
            "ACK follows the full sync sequence, never precedes it",
            "DLV-043",
            "commit protocol",
        ),
        (
            "P33-T23",
            "unsafe cleanup",
            "broad recursive delete of unknown paths",
            "safe_cleanup checks containment and ownership per file",
            "DLV-035",
            "dl10",
        ),
        (
            "P33-T24",
            "historical corpus drift",
            "mutate a frozen P18-P32 artifact",
            "new drafts live in a separate directory; gates pin history",
            "DLV-046",
            "25 gates",
        ),
    ];
    rows.iter()
        .map(
            |(
                threat_id,
                attacker_capability,
                forbidden_behavior,
                mitigation,
                diagnostic,
                test_reference,
            )| {
                P33ThreatRow {
                    threat_id,
                    attacker_capability,
                    forbidden_behavior,
                    mitigation,
                    diagnostic,
                    test_reference,
                    evidence_level: MODEL,
                }
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dlv::DurableLocalViolation as DLV;

    #[test]
    fn matrix_dimensions_and_uniqueness() {
        let faults = p33_fault_matrix();
        let threats = p33_threat_matrix();
        assert_eq!(faults.len(), 40);
        assert_eq!(threats.len(), 24);
        let unique_faults: std::collections::BTreeSet<_> =
            faults.iter().map(|row| row.fault_id).collect();
        assert_eq!(unique_faults.len(), faults.len());
        let unique_threats: std::collections::BTreeSet<_> =
            threats.iter().map(|row| row.threat_id).collect();
        assert_eq!(unique_threats.len(), threats.len());
        assert!(faults.iter().all(|row| row.evidence_level == MODEL));
    }

    #[test]
    fn dlv_family_spans_001_to_048() {
        assert_eq!(DLV::SandboxRootNotApproved.code(), "DLV-001");
        assert_eq!(DLV::ReleaseReadinessIncorrectlyOpened.code(), "DLV-048");
    }
}
