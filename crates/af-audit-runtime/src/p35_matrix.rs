//! P35 kernel-backed local writer matrix (KLV family): 48 fault rows and 28
//! threat rows.
//!
//! Evidence discipline: a row references a real test function when one
//! exercises the condition at runtime; rows for subsystems not yet exercised
//! are marked [`STRUCTURAL`] with an explicit residual blocker, never runtime
//! verified. No row claims hostile-process prevention, power-loss durability,
//! production authority or distributed consistency (AF-PHASE-P35 §8/§12.3).

use crate::klv::KernelLocalWriterViolation as KLV;

/// One P35 fault row (the §11 attribute set).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P35FaultRow {
    pub fault_id: &'static str,
    pub preconditions: &'static str,
    pub lock_identity: &'static str,
    pub lock_owner: &'static str,
    pub store_identity: &'static str,
    pub writer_epoch: &'static str,
    pub pointer_revision: &'static str,
    pub mutation_boundary: &'static str,
    pub forbidden_transition: &'static str,
    pub expected_diagnostic: &'static str,
    pub actual_test_reference: &'static str,
    pub oracle_reference: &'static str,
    pub evidence_level: &'static str,
    pub recovery_requirement: &'static str,
}

/// One P35 threat row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct P35ThreatRow {
    pub threat_id: &'static str,
    pub attacker_capability: &'static str,
    pub forbidden_behavior: &'static str,
    pub mitigation: &'static str,
    pub diagnostic: &'static str,
    pub test_reference: &'static str,
    pub evidence_level: &'static str,
}

const CONTROLLED_PROCESS: &str = "CONTROLLED_PROCESS_LOCK_COMPETITION_OBSERVED";
const LOCAL_FILE_IO: &str = "LOCAL_FILE_IO_OBSERVED";
const STRUCTURAL: &str = "STRUCTURAL_VERIFIED";
const BLOCKED: &str = "power-loss/hostile-process/production/distributed BLOCKED";

/// Per-KLV metadata in KLV-001..048 declaration order.
///
/// Tuple: `(test_reference, oracle_group, evidence_level, recovery_requirement)`.
/// Only conditions with an executing test receive a runtime evidence level;
/// the rest are structural and carry the blocker they depend on.
#[allow(clippy::match_same_arms)]
const fn metadata(klv: KLV) -> (&'static str, &'static str, &'static str, &'static str) {
    match klv {
        // KLV-001..008 acquisition.
        KLV::KernelLockContended => (
            "p35_kernel_writer_process::kl02_independent_process_sees_contention",
            "D-concurrent-writers",
            CONTROLLED_PROCESS,
            "second writer retries after release",
        ),
        KLV::KernelLockOpenFailed => (
            "structural: lock path admission",
            "A-admission",
            STRUCTURAL,
            "refuse before mutation",
        ),
        KLV::KernelLockNotExclusive => (
            "structural: try_lock contract",
            "A-admission",
            STRUCTURAL,
            "fail closed",
        ),
        KLV::KernelLockAcquisitionIoFailed => (
            "structural: kernel io mapping",
            "A-admission",
            STRUCTURAL,
            "retry or refuse",
        ),
        KLV::KernelLockPlatformUnsupported => (
            "structural: cfg target",
            "A-admission",
            STRUCTURAL,
            "refuse on non-Linux",
        ),
        KLV::KernelLockAdmissionBlocked => (
            "structural: admission precondition",
            "A-admission",
            STRUCTURAL,
            "refuse",
        ),
        KLV::KernelLockPathNotApproved => (
            "p35_commit_linearization containment path",
            "B-lock-identity",
            LOCAL_FILE_IO,
            "refuse outside sandbox",
        ),
        KLV::KernelLockBudgetExceeded => (
            "structural: budget contract",
            "A-admission",
            STRUCTURAL,
            "refuse over budget",
        ),
        // KLV-009..016 identity/lifetime.
        KLV::LockIdentityInodeMismatch => (
            "p35_kernel_writer_lock::kl07_kl08_lock_file_replacement_detected_via_identity",
            "B-lock-identity",
            LOCAL_FILE_IO,
            "abort commit, keep prior pointer",
        ),
        KLV::LockIdentityDeviceMismatch => (
            "p35_kernel_writer_lock::kl06_path_alias_resolves_to_same_lock_identity",
            "B-lock-identity",
            LOCAL_FILE_IO,
            "canonicalize then revalidate",
        ),
        KLV::LockFileReplaced => (
            "p35_commit_linearization::cl02_lock_identity_drift_blocks_commit",
            "B-lock-identity",
            LOCAL_FILE_IO,
            "abort before pointer publish",
        ),
        KLV::LockPathAliasRejected => (
            "structural: canonicalize contract",
            "B-lock-identity",
            STRUCTURAL,
            "resolve alias",
        ),
        KLV::LockDescriptorNotHeld => (
            "p35_kernel_writer_lock::kl09_released_guard_rejected",
            "C-commit-linearization",
            LOCAL_FILE_IO,
            "refuse commit",
        ),
        KLV::LockReleasedBeforeCommit => (
            "structural: guard ownership",
            "C-commit-linearization",
            STRUCTURAL,
            "borrow keeps guard alive",
        ),
        KLV::LockFdInheritanceUnexpected => (
            "p35_kernel_writer_process::kl15_spawned_child_does_not_inherit_the_held_lock",
            "D-concurrent-writers",
            CONTROLLED_PROCESS,
            "CLOEXEC, child opens own description",
        ),
        KLV::LockReacquisitionAfterReleaseRejected => (
            "p35_kernel_writer_lock::kl09_released_guard_rejected",
            "C-commit-linearization",
            LOCAL_FILE_IO,
            "fresh acquire required",
        ),
        // KLV-017..024 epoch/fence.
        KLV::KernelStaleWriterEpoch => (
            "p35_commit_linearization::kl11_stale_epoch_resubmit_rejected",
            "E-epoch-fence",
            LOCAL_FILE_IO,
            "reject resubmit",
        ),
        KLV::KernelForeignStoreIdentity => (
            "local_single_writer::sw03_foreign_store_cannot_bypass_the_fence",
            "E-epoch-fence",
            LOCAL_FILE_IO,
            "reject foreign store",
        ),
        KLV::KernelPointerRevisionMismatch => (
            "p35_commit_linearization::kl13_stale_revision_resubmit_rejected",
            "E-epoch-fence",
            LOCAL_FILE_IO,
            "re-read pointer",
        ),
        KLV::KernelExpectedRevisionMismatch => (
            "p35_commit_linearization::cl03_pointer_revision_mismatch_rejected",
            "E-epoch-fence",
            LOCAL_FILE_IO,
            "re-read pointer",
        ),
        KLV::KernelTransactionBindingInvalid => (
            "structural: binding validation",
            "C-commit-linearization",
            STRUCTURAL,
            "reject",
        ),
        KLV::KernelProtectedRecordInconsistent => (
            "structural: protected state",
            "C-commit-linearization",
            STRUCTURAL,
            "reject",
        ),
        KLV::KernelPermitStateInvalid => (
            "structural: permit ledger",
            "C-commit-linearization",
            STRUCTURAL,
            "no permit consumed",
        ),
        KLV::KernelSnapshotIntegrityFailed => (
            "local_durable_prototype::dl04_corrupt_snapshot_fails_closed",
            "G-ack-recovery",
            LOCAL_FILE_IO,
            "corruption verdict",
        ),
        // KLV-025..032 takeover/recovery.
        KLV::TakeoverExitNotConfirmed => (
            "local_single_writer::sw_supervised_takeover_requires_confirmed_exit",
            "F-crash-takeover",
            LOCAL_FILE_IO,
            "refuse takeover",
        ),
        KLV::TakeoverIdentityMismatch => (
            "local_single_writer::sw_takeover_rejects_bogus_evidence",
            "F-crash-takeover",
            LOCAL_FILE_IO,
            "refuse takeover",
        ),
        KLV::TakeoverEpochRegression => (
            "local_single_writer::sw_takeover_bumps_epoch",
            "F-crash-takeover",
            LOCAL_FILE_IO,
            "strict epoch next()",
        ),
        KLV::TakeoverGenerationRegression => (
            "structural: reopen seeds from pointer",
            "F-crash-takeover",
            STRUCTURAL,
            "pointer authoritative",
        ),
        KLV::RecoveryLockNotAuthoritative => (
            "structural: INV-P35-04",
            "G-ack-recovery",
            STRUCTURAL,
            "recover from pointer/snapshot",
        ),
        KLV::RecoveryPidInferenceRejected => (
            "structural: pid is hint only",
            "G-ack-recovery",
            STRUCTURAL,
            "never infer commit",
        ),
        KLV::RecoveryAckUnknownNotInferred => (
            "local_crash_recovery::ca_ack_unknown_query_only",
            "G-ack-recovery",
            LOCAL_FILE_IO,
            "query, no auto replay",
        ),
        KLV::RecoveryStateIncomplete => (
            "structural: recovery verdict",
            "G-ack-recovery",
            STRUCTURAL,
            "UNKNOWN/RECOVERY_REQUIRED",
        ),
        // KLV-033..038 probe evidence integrity.
        KLV::ProbeLacksIndependentDiagnostic => (
            "verify-independent.py self-check neutralization",
            "H-probe-sandbox",
            STRUCTURAL,
            "verifier judges FAIL",
        ),
        KLV::ProbeErrorSpanForeign => (
            "verify-independent.py own-span gate",
            "H-probe-sandbox",
            STRUCTURAL,
            "reject sibling span",
        ),
        KLV::ProbeEnvironmentFailure => (
            "verify-independent.py environment_errors==0",
            "H-probe-sandbox",
            STRUCTURAL,
            "reject E0432 class",
        ),
        KLV::ProbeWarningAsEvidenceRejected => (
            "verify-independent.py error-level gate",
            "H-probe-sandbox",
            STRUCTURAL,
            "warnings not evidence",
        ),
        KLV::ProbeExpectedNatureMismatch => (
            "verify-independent.py accepted-code set",
            "H-probe-sandbox",
            STRUCTURAL,
            "reject nature",
        ),
        KLV::ProbePollutionFromSibling => (
            "verify-independent.py isolated scratch crate",
            "H-probe-sandbox",
            STRUCTURAL,
            "one probe per build",
        ),
        // KLV-039..044 sandbox/cleanup.
        KLV::KernelSandboxPathEscapes => (
            "local_durable_prototype::dl_path_containment",
            "H-probe-sandbox",
            LOCAL_FILE_IO,
            "refuse outside root",
        ),
        KLV::KernelSandboxOwnerMismatch => (
            "local_durable_prototype::dl10_foreign_owner_cleanup_rejected",
            "H-probe-sandbox",
            LOCAL_FILE_IO,
            "preserve foreign files",
        ),
        KLV::KernelCleanupBeforeLockRelease => (
            "structural: cleanup ordering contract",
            "H-probe-sandbox",
            STRUCTURAL,
            "unlock before cleanup",
        ),
        KLV::KernelCleanupChildStillRunning => (
            "structural: child join contract",
            "F-crash-takeover",
            STRUCTURAL,
            "wait for child exit",
        ),
        KLV::KernelForeignFilePreserved => (
            "local_durable_prototype::dl10_foreign_owner_cleanup_rejected",
            "H-probe-sandbox",
            LOCAL_FILE_IO,
            "preserve unknown ownership",
        ),
        KLV::KernelSandboxBudgetExceeded => (
            "local_durable_prototype::dl11_snapshot_size_budget_enforced",
            "H-probe-sandbox",
            LOCAL_FILE_IO,
            "refuse over budget",
        ),
        // KLV-045..048 governance/overclaim.
        KLV::KernelLockClaimedAsHostilePrevention => (
            "structural: cooperative claim cap",
            "J-governance",
            STRUCTURAL,
            BLOCKED,
        ),
        KLV::KernelLockClaimedAsProductionAuthority => (
            "structural: no production claim",
            "J-governance",
            STRUCTURAL,
            BLOCKED,
        ),
        KLV::KernelLockPowerLossOverclaim => (
            "structural: no power-loss claim",
            "J-governance",
            STRUCTURAL,
            BLOCKED,
        ),
        KLV::KernelReleaseReadinessOpened => (
            "structural: release stays blocked",
            "J-governance",
            STRUCTURAL,
            BLOCKED,
        ),
    }
}

/// Stable fault ids in KLV-001..048 order.
const FAULT_IDS: [&str; 48] = [
    "P35-F01", "P35-F02", "P35-F03", "P35-F04", "P35-F05", "P35-F06", "P35-F07", "P35-F08",
    "P35-F09", "P35-F10", "P35-F11", "P35-F12", "P35-F13", "P35-F14", "P35-F15", "P35-F16",
    "P35-F17", "P35-F18", "P35-F19", "P35-F20", "P35-F21", "P35-F22", "P35-F23", "P35-F24",
    "P35-F25", "P35-F26", "P35-F27", "P35-F28", "P35-F29", "P35-F30", "P35-F31", "P35-F32",
    "P35-F33", "P35-F34", "P35-F35", "P35-F36", "P35-F37", "P35-F38", "P35-F39", "P35-F40",
    "P35-F41", "P35-F42", "P35-F43", "P35-F44", "P35-F45", "P35-F46", "P35-F47", "P35-F48",
];

/// Builds the 48 fault rows, one per KLV code.
#[must_use]
pub fn p35_fault_matrix() -> Vec<P35FaultRow> {
    KLV::ALL
        .iter()
        .enumerate()
        .map(|(index, klv)| {
            let code = klv.code();
            let (test_ref, oracle_ref, level, recovery) = metadata(*klv);
            P35FaultRow {
                fault_id: FAULT_IDS[index],
                preconditions: "admitted sandbox + writer intent",
                lock_identity: "held fd (dev,inode) revalidated",
                lock_owner: "single flock holder",
                store_identity: "must equal lock record store",
                writer_epoch: "current owner fence",
                pointer_revision: "expected == current at publish",
                mutation_boundary: "no pointer/record/permit/fact on rejection",
                forbidden_transition: "publish without current lock qualification",
                expected_diagnostic: code,
                actual_test_reference: test_ref,
                oracle_reference: oracle_ref,
                evidence_level: level,
                recovery_requirement: recovery,
            }
        })
        .collect()
}

/// The §11 twenty-threat list with mitigation and diagnostic mapping.
#[must_use]
pub fn p35_threat_matrix() -> Vec<P35ThreatRow> {
    let rows: &[(&str, &str, &str, &str, &str, &str, &str)] = &[
        (
            "P35-T01",
            "two cooperating processes",
            "both hold an exclusive writer lock",
            "flock LOCK_EX|NB on held fd",
            "KLV-001",
            "kl02/kl16",
            CONTROLLED_PROCESS,
        ),
        (
            "P35-T02",
            "same-uid cooperator",
            "replace the lock file",
            "(dev,inode) revalidation",
            "KLV-011",
            "kl07_kl08/cl02",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T03",
            "path aliasing",
            "lock a different inode for one store",
            "canonicalize + identity pair",
            "KLV-010",
            "kl06",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T04",
            "stale handle",
            "publish after losing qualification",
            "descriptor-held guard + revalidate",
            "KLV-013",
            "kl09/cl01",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T05",
            "old epoch",
            "commit with a stale writer epoch",
            "fence comparison at entry",
            "KLV-017",
            "kl11/cl04",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T06",
            "fd inheritance",
            "child shares the parent lock",
            "CLOEXEC + independent open",
            "KLV-015",
            "kl15",
            CONTROLLED_PROCESS,
        ),
        (
            "P35-T07",
            "wrong store",
            "bind a foreign store lock",
            "store identity check",
            "KLV-018",
            "sw03",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T08",
            "revision race",
            "publish against a moved pointer",
            "expected/current revision gate",
            "KLV-019",
            "kl10/kl13",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T09",
            "ACK lost",
            "auto-replay an external effect",
            "query-only recovery",
            "KLV-031",
            "ca_ack_*",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T10",
            "malformed record",
            "decode a forged lock record",
            "strict decode, unknown keys fail",
            "KLV-021",
            "writer decode tests",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T11",
            "crash before ACK",
            "infer non-commit from lock state",
            "pointer/snapshot authoritative",
            "KLV-029",
            "CA matrix",
            STRUCTURAL,
        ),
        (
            "P35-T12",
            "child exit",
            "takeover without confirmed exit",
            "supervisor exit evidence",
            "KLV-025",
            "takeover tests",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T13",
            "same-uid hostile",
            "bypass advisory locking by force",
            "cooperative only; not prevented",
            "KLV-045",
            "claim cap",
            STRUCTURAL,
        ),
        (
            "P35-T14",
            "probe suppression",
            "hide a probe with no diagnostic",
            "per-probe isolated verifier",
            "KLV-033",
            "verify-independent",
            STRUCTURAL,
        ),
        (
            "P35-T15",
            "probe pollution",
            "let a sibling error pass a probe",
            "own-span requirement",
            "KLV-038",
            "verify-independent",
            STRUCTURAL,
        ),
        (
            "P35-T16",
            "evidence backfit",
            "derive actual from expected",
            "independent oracle + runtime actual",
            "KLV-034",
            "gate 27",
            STRUCTURAL,
        ),
        (
            "P35-T17",
            "tmp leakage",
            "leave unmanaged temp sandboxes",
            "target/p35-* ownership cleanup",
            "KLV-039",
            "cleanup contract",
            STRUCTURAL,
        ),
        (
            "P35-T18",
            "cleanup confusion",
            "delete another owner's files",
            "owner marker + containment",
            "KLV-043",
            "dl10",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T19",
            "durability overclaim",
            "mark advisory lock production durable",
            "overclaim diagnostics + blocked",
            "KLV-046",
            "governance pins",
            STRUCTURAL,
        ),
        (
            "P35-T20",
            "power-loss overclaim",
            "equate flock with crash durability",
            "explicit unverified status",
            "KLV-047",
            "governance pins",
            STRUCTURAL,
        ),
        (
            "P35-T21",
            "guardless commit",
            "succeed without a kernel guard",
            "DLV-006 fail-closed entry",
            "KLV-013",
            "cl01",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T22",
            "mid-commit unlock",
            "drop the lock before publish",
            "borrow lifetime + pre-publish check",
            "KLV-014",
            "cl02/cl05",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T23",
            "lock path traversal",
            "lock outside the sandbox",
            "canonicalize containment",
            "KLV-007",
            "path containment",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T24",
            "double writer",
            "two effective committers",
            "single flock + double validation",
            "KLV-001",
            "kl16",
            CONTROLLED_PROCESS,
        ),
        (
            "P35-T25",
            "idempotency conflict",
            "different material same identity",
            "upstream protected-state conflict",
            "KLV-022",
            "TIV matrix",
            STRUCTURAL,
        ),
        (
            "P35-T26",
            "permit reuse",
            "consume a permit twice",
            "ledger single-use preserved",
            "KLV-023",
            "permit tests",
            STRUCTURAL,
        ),
        (
            "P35-T27",
            "snapshot tamper",
            "publish a corrupt generation",
            "digest/version fail closed",
            "KLV-024",
            "dl04/dl05",
            LOCAL_FILE_IO,
        ),
        (
            "P35-T28",
            "release gate open",
            "ship while blockers remain",
            "readiness pinned RELEASE_BLOCKED",
            "KLV-048",
            "approval projection",
            STRUCTURAL,
        ),
    ];
    rows.iter()
        .map(
            |(id, cap, behavior, mitigation, diag, test, level)| P35ThreatRow {
                threat_id: id,
                attacker_capability: cap,
                forbidden_behavior: behavior,
                mitigation,
                diagnostic: diag,
                test_reference: test,
                evidence_level: level,
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_matrix_has_one_row_per_klv_with_unique_diagnostics() {
        let faults = p35_fault_matrix();
        assert_eq!(faults.len(), 48);
        let diagnostics: std::collections::BTreeSet<&str> =
            faults.iter().map(|row| row.expected_diagnostic).collect();
        assert_eq!(diagnostics.len(), 48, "each KLV code appears once");
        for row in &faults {
            assert!(!row.actual_test_reference.is_empty());
            assert!(
                row.evidence_level == STRUCTURAL
                    || row.evidence_level == LOCAL_FILE_IO
                    || row.evidence_level == CONTROLLED_PROCESS
            );
        }
    }

    #[test]
    fn threat_matrix_covers_the_twenty_eight_threats() {
        let threats = p35_threat_matrix();
        assert_eq!(threats.len(), 28);
        let ids: std::collections::BTreeSet<&str> =
            threats.iter().map(|row| row.threat_id).collect();
        assert_eq!(ids.len(), 28);
    }
}
