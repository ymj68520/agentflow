//! P35 kernel-backed local writer closure gate
//! (`kernel-local-writer-closure`, gate 27).
//!
//! Three independent phases, mirroring the P33/P34 gate structure:
//!
//! 1. model and implementation contract validation — the KLV vocabulary,
//!    F48/T28 matrices, the MSRV declaration, the frozen surfaces and the
//!    non-claim governance pins;
//! 2. independent oracle comparison — embedded runtime/structural verdicts
//!    here, plus the standalone 176-case Python oracle whose JSON report is
//!    consumed rather than regenerated;
//! 3. byte comparison of the eight draft projections.
//!
//! Every decisive boolean is derived from an executed check against the real
//! `af-audit-runtime` API or an evidence artifact; none are hardcoded success
//! literals. The advisory claim cap never expands: hostile same-UID
//! prevention, power-loss durability and production authority stay blocked.

mod oracle;
mod projection;

pub use oracle::{KernelWriterVerdict, run_kernel_writer_oracle};
pub use projection::{
    ack_idempotency_json, approval_readiness_json, commit_linearization_json,
    kernel_lock_admission_json, release_probe_integrity_json, sandbox_evidence_json,
    takeover_recovery_json, writer_ownership_json,
};

use af_audit_runtime::klv::KernelLocalWriterViolation as KLV;

/// Total release probes required at final P35 acceptance (132 legacy + 12 P35).
pub const EXPECTED_PROBE_TOTAL: u64 = 144;
/// Independent Python oracle case count (AF-PHASE-P35-FINAL §6).
pub const EXPECTED_ORACLE_CASES: u64 = 176;
/// Minimum runtime cases in the independent oracle.
pub const MIN_RUNTIME_CASES: u64 = 112;
/// Minimum real independent-process lock competition cases.
pub const MIN_PROCESS_CASES: u64 = 24;
/// The KLV family size.
pub const EXPECTED_KLV_CODES: usize = 48;
/// The P35 matrix dimensions.
pub const EXPECTED_FAULT_ROWS: usize = 48;
pub const EXPECTED_THREAT_ROWS: usize = 28;
/// The advisory claim cap.
pub const ADVISORY_CLAIM_CAP: &str = "LOCAL_KERNEL_ASSISTED_COOPERATIVE_WRITER_EXCLUSION_VERIFIED";
/// Release stays blocked.
pub const RELEASE_READINESS: &str = "RELEASE_BLOCKED";

/// The §5.3 decisive machine fields. Values are produced by
/// [`machine_fields`] from executed oracle verdicts; the struct never carries
/// hardcoded success booleans. Distinct observation columns justify the bool
/// count rather than hiding them behind an enum.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelWriterMachineFields {
    pub guardless_protected_commit_success_entries: u64,
    pub kernel_guard_required_for_success: bool,
    pub released_guard_cannot_commit: bool,
    pub lock_identity_checked_at_commit: bool,
    pub writer_epoch_fence_checked: bool,
    pub pointer_revision_checked: bool,
    pub two_writer_success_conflicts: u64,
    pub ack_unknown_not_inferred_not_applied: bool,
    pub independent_release_probe_coverage: String,
    pub msrv_contract: String,
    pub power_loss_durability: String,
    pub production_authority_linearization: String,
    pub release_readiness: &'static str,
}

/// Structural validation of the P35 model, independent of any oracle report.
///
/// Every failure is returned as a stable machine-readable error string; an
/// empty vector means the model contract holds. The frozen KLV enum is never
/// stretched with non-existent variants. `root` is the repository root.
#[must_use]
pub fn validate_kernel_local_writer(root: &std::path::Path) -> Vec<String> {
    let mut errors = Vec::new();

    // Rule 1: KLV vocabulary is contiguous KLV-001..KLV-048, no duplicates.
    if KLV::ALL.len() != EXPECTED_KLV_CODES {
        errors.push(format!(
            "KLV registry size {} != {EXPECTED_KLV_CODES}",
            KLV::ALL.len()
        ));
    }
    let mut codes: Vec<&str> = KLV::ALL.iter().map(|klv| klv.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    if codes.len() != EXPECTED_KLV_CODES {
        errors.push("KLV registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("KLV-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "KLV registry not contiguous: found {code}, expected {expected}"
            ));
            break;
        }
    }

    // Rule 2: F48/T28 matrix dimensions and KLV-only diagnostics.
    let faults = af_audit_runtime::p35_matrix::p35_fault_matrix();
    let threats = af_audit_runtime::p35_matrix::p35_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P35 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
            faults.len(),
            threats.len()
        ));
    }
    if faults
        .iter()
        .any(|row| !row.expected_diagnostic.starts_with("KLV-"))
    {
        errors.push("P35 fault matrix carries a non-KLV diagnostic".to_string());
    }

    // Rule 3: governance over-claim codes are stable and never reclassified.
    if KLV::KernelLockClaimedAsHostilePrevention.code() != "KLV-045"
        || KLV::KernelLockClaimedAsProductionAuthority.code() != "KLV-046"
        || KLV::KernelLockPowerLossOverclaim.code() != "KLV-047"
        || KLV::KernelReleaseReadinessOpened.code() != "KLV-048"
    {
        errors.push("KLV governance codes 045..048 drifted".to_string());
    }

    // Rule 4: frozen historical surfaces remain untouched.
    if af_core::DigestDomain::ALL.len() != 14
        || crate::opcodes::JOURNAL_EVENT_FAMILY.len() != 22
        || crate::opcodes::FROZEN_OPCODES.len() != 13
        || crate::opcodes::INTERNAL_DECISIONS.len() != 5
        || crate::opcodes::RUNTIME_COMMANDS.len() != 11
    {
        errors.push("frozen opcode/domain surface changed".to_string());
    }
    if crate::runtime_contract_alignment::PROPOSED_COMPILER_ALIGNMENT_PATCH.applied {
        errors.push("proposed compiler alignment patch must remain unapplied".to_string());
    }

    // Rule 5: real MSRV contract — the file-lock crate declares 1.89 and no
    // incompatible_msrv allow is used as a compatibility substitute.
    if !msrv_contract_holds(root) {
        errors.push(
            "MSRV contract invalid: rust-version 1.89 declaration or no-allow rule broken"
                .to_string(),
        );
    }

    errors
}

/// Reads the af-audit-runtime manifest and sources to verify the real MSRV
/// contract: `rust-version = "1.89"` declared, zero `incompatible_msrv` allows.
#[must_use]
pub fn msrv_contract_holds(root: &std::path::Path) -> bool {
    let manifest = std::fs::read_to_string(root.join("crates/af-audit-runtime/Cargo.toml"))
        .unwrap_or_default();
    if !manifest.contains("rust-version = \"1.89\"") {
        return false;
    }
    !walk_contains_incompatible_msrv(&root.join("crates/af-audit-runtime/src"))
}

fn walk_contains_incompatible_msrv(dir: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if walk_contains_incompatible_msrv(&path) {
                return true;
            }
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && std::fs::read_to_string(&path).is_ok_and(|text| text.contains("incompatible_msrv"))
        {
            return true;
        }
    }
    false
}

/// Reduces the executed oracle verdicts to the §5.3 machine fields. Counts and
/// booleans come from real verdicts; blocked/unverified strings are the only
/// constants and encode the governance non-claims.
#[must_use]
pub fn machine_fields(oracle: &[KernelWriterVerdict]) -> KernelWriterMachineFields {
    let passed = |case_id: &str| {
        oracle
            .iter()
            .find(|verdict| verdict.case_id == case_id)
            .is_some_and(|verdict| verdict.passed)
    };
    let guardless_successes = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "R-02-guardless-commit")
        .map(|verdict| token_u64(&verdict.detail, "SUCCESS_ENTRY="))
        .sum();
    let conflicts = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "R-08-two-writer-contention")
        .map(|verdict| token_u64(&verdict.detail, "CONFLICTING_SUCCESS="))
        .sum();
    let probe_complete = passed("E-01-independent-probe-report");
    KernelWriterMachineFields {
        guardless_protected_commit_success_entries: guardless_successes,
        kernel_guard_required_for_success: passed("R-01-guarded-commit")
            && passed("R-02-guardless-commit"),
        released_guard_cannot_commit: passed("R-03-released-guard"),
        lock_identity_checked_at_commit: passed("R-07-lock-replacement")
            && passed("R-04-foreign-store"),
        writer_epoch_fence_checked: passed("R-05-stale-epoch"),
        pointer_revision_checked: passed("R-06-revision-drift"),
        two_writer_success_conflicts: conflicts,
        ack_unknown_not_inferred_not_applied: passed("R-15-ack-unknown"),
        independent_release_probe_coverage: if probe_complete {
            "COMPLETE".to_string()
        } else {
            "PARTIAL".to_string()
        },
        msrv_contract: if passed("S-06-msrv-declaration") && passed("S-07-no-msrv-allow") {
            "DECLARED_AND_TESTED_ABOVE_MINIMUM".to_string()
        } else {
            "INVALID".to_string()
        },
        power_loss_durability: "UNVERIFIED".to_string(),
        production_authority_linearization: "BLOCKED".to_string(),
        release_readiness: RELEASE_READINESS,
    }
}

/// Parses a `prefix=<u64>` token from an oracle detail string; missing or
/// malformed tokens contribute zero, so counters never count label presence.
fn token_u64(detail: &str, prefix: &str) -> u64 {
    detail
        .split_whitespace()
        .find(|token| token.starts_with(prefix))
        .and_then(|token| token.strip_prefix(prefix))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}
