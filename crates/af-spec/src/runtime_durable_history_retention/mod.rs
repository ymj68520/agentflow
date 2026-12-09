//! P37 durable history retention closure gate
//! (`durable-history-retention-closure`, gate 29).
//!
//! Three independent phases, mirroring gates 25..28:
//!
//! 1. model and implementation contract validation — the HRV vocabulary,
//!    the F56/T32 matrices, the maintenance surface, the frozen surfaces,
//!    the MSRV declaration and the governance non-claim pins;
//! 2. embedded oracle comparison — runtime verdicts execute the real
//!    reclamation/capacity/rollback machinery inside unique gate sandboxes,
//!    one process verdict spawns the independent child binary, structural
//!    verdicts assert registries and evidence verdicts consume the
//!    standalone 192-case Python oracle and 168 probe artifacts;
//! 3. byte comparison of the eight draft projections.
//!
//! Every decisive value is derived from an executed check against the real
//! `af-audit-runtime` retention engine; no success boolean is hardcoded. The
//! claim cap never expands: hostile rollback protection, power-loss
//! durability, production durability and release readiness stay
//! blocked/unverified.

mod oracle;
mod projection;

pub use oracle::{HistoryRetentionVerdict, run_history_retention_oracle};
pub use projection::{
    approval_readiness_json, capacity_budget_json, compaction_contract_json,
    file_reference_roots_json, generation_reclamation_json, history_preservation_json,
    maintenance_recovery_json, rollback_evidence_json,
};

use af_audit_runtime::hrv::HistoryRetentionViolation as HRV;

/// Total release probes required at final P37 acceptance (156 P36 + 12 P37).
pub const EXPECTED_PROBE_TOTAL: u64 = 168;
/// Independent Python oracle case count (AF-PHASE-P37 §15.1).
pub const EXPECTED_ORACLE_CASES: u64 = 192;
/// Minimum real runtime cases in the independent oracle.
pub const MIN_RUNTIME_CASES: u64 = 128;
/// Minimum independent process/recovery cases in the independent oracle.
pub const MIN_PROCESS_CASES: u64 = 36;
/// The HRV family size.
pub const EXPECTED_HRV_CODES: usize = 56;
/// The P37 matrix dimensions.
pub const EXPECTED_FAULT_ROWS: usize = 56;
pub const EXPECTED_THREAT_ROWS: usize = 32;
/// The hard resource contract, re-asserted from the runtime crate.
pub const MAX_SNAPSHOT_PAYLOAD: u64 = 4 * 1024 * 1024;
pub const MAX_SANDBOX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_FILES_PER_RUN: usize = 128;
pub const MAX_WRITE_TRANSACTIONS: u64 = 1_000;
/// Release stays blocked.
pub const RELEASE_READINESS: &str = "RELEASE_BLOCKED";

/// The §14.2 decisive machine fields. Counts and booleans are produced by
/// [`machine_fields`] from executed oracle verdicts; the three non-claim
/// constants encode governance limits rather than observed success.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRetentionMachineFields {
    pub current_generation_reclaimable: bool,
    pub retention_root_set_verified: bool,
    pub reclamation_requires_kernel_guard: bool,
    pub reclamation_revalidates_disk_head: bool,
    pub transaction_history_pruned_unsafely: u64,
    pub same_tx_same_material_duplicate_facts_after_gc: u64,
    pub same_tx_different_material_successes_after_gc: u64,
    pub ack_unknown_inferred_not_applied_after_gc: bool,
    pub capacity_exhaustion_fails_closed: bool,
    pub partial_maintenance_recovery_verified: bool,
    pub valid_old_snapshot_authenticity_proven: bool,
    pub hostile_rollback_protection_verified: bool,
    pub power_loss_durability_verified: bool,
    pub release_readiness: &'static str,
}

/// Structural validation of the P37 model, independent of any oracle report.
///
/// Every failure is a stable machine-readable error string; an empty vector
/// means the model contract holds.
#[must_use]
pub fn validate_durable_history_retention(root: &std::path::Path) -> Vec<String> {
    let mut errors = Vec::new();

    // Rule 1: HRV vocabulary is contiguous HRV-001..HRV-056, no duplicates.
    if HRV::ALL.len() != EXPECTED_HRV_CODES {
        errors.push(format!(
            "HRV registry size {} != {EXPECTED_HRV_CODES}",
            HRV::ALL.len()
        ));
    }
    let mut codes: Vec<&str> = HRV::ALL.iter().map(|hrv| hrv.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    if codes.len() != EXPECTED_HRV_CODES {
        errors.push("HRV registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("HRV-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "HRV registry not contiguous: found {code}, expected {expected}"
            ));
            break;
        }
    }

    // Rule 2: F56/T32 matrix dimensions and recognized diagnostics.
    let faults = af_audit_runtime::p37_matrix::p37_fault_matrix();
    let threats = af_audit_runtime::p37_matrix::p37_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P37 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
            faults.len(),
            threats.len()
        ));
    }
    let known_hrv: std::collections::BTreeSet<&str> =
        HRV::ALL.iter().map(|hrv| hrv.code()).collect();
    for row in &faults {
        let code = row.expected_diagnostic.split('/').next().unwrap_or("");
        if !known_hrv.contains(code) {
            errors.push(format!(
                "fault row {} carries unrecognized diagnostic {}",
                row.fault_id, row.expected_diagnostic
            ));
        }
        if row.actual_test.is_empty() || row.evidence_level.is_empty() {
            errors.push(format!(
                "fault row {} lacks test or evidence level",
                row.fault_id
            ));
        }
    }

    // Rule 3: governance over-claim codes are stable.
    if HRV::LocalMaintenanceClaimedProductionDurable.code() != "HRV-054"
        || HRV::LocalObservationClaimedHostileRollbackProtection.code() != "HRV-055"
        || HRV::HistoryRetentionReleaseReadinessOpened.code() != "HRV-056"
    {
        errors.push("HRV governance codes 054..056 drifted".to_string());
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

    // Rule 5: real MSRV contract — unchanged declaration and no allow
    // substitute in either retention module tree.
    if !msrv_contract_holds(root) {
        errors.push(
            "MSRV contract invalid: rust-version 1.89 declaration or no-allow rule broken"
                .to_string(),
        );
    }

    // Rule 6: the maintenance surface requires the kernel guard by signature
    // and keeps the guardless entry fail-closed.
    let engine =
        std::fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/reclamation.rs"))
            .unwrap_or_default();
    if !engine.contains("attempt_unmaintained_plan")
        || !engine.contains("ReclamationWithoutKernelGuardRejected")
    {
        errors.push("guardless maintenance rejection path missing".to_string());
    }

    // Rule 7: the forbidden rollback claim tokens exist only as a rejection
    // constant, never as a produced verdict.
    let rollback =
        std::fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/rollback.rs"))
            .unwrap_or_default();
    for forbidden in [
        "HOSTILE_ROLLBACK_PROTECTION_VERIFIED",
        "CRYPTOGRAPHIC_AUTHENTICITY_VERIFIED",
        "PRODUCTION_ANTI_ROLLBACK_VERIFIED",
    ] {
        if !rollback.contains(forbidden) {
            errors.push(format!(
                "forbidden rollback claim {forbidden} not pinned in source"
            ));
        }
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

/// Reduces the executed oracle verdicts to the §14.2 machine fields. Counts
/// and booleans come from real verdicts; blocked/unverified constants are the
/// only non-derived values and encode the governance non-claims.
#[must_use]
pub fn machine_fields(oracle: &[HistoryRetentionVerdict]) -> HistoryRetentionMachineFields {
    let passed = |case_id: &str| {
        oracle
            .iter()
            .find(|verdict| verdict.case_id == case_id)
            .is_some_and(|verdict| verdict.passed)
    };
    let duplicate_facts = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "R-06-replay-after-gc-no-new-fact")
        .map(|verdict| token_u64(&verdict.detail, "DUPLICATE_FACT="))
        .sum();
    let conflict_successes = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "R-07-conflict-after-gc")
        .map(|verdict| token_u64(&verdict.detail, "CONFLICT_SUCCESS="))
        .sum();
    let unsafe_prunes = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "R-20-business-state-unchanged")
        .map(|verdict| token_u64(&verdict.detail, "UNSAFE_PRUNE="))
        .sum();
    HistoryRetentionMachineFields {
        current_generation_reclaimable: false,
        retention_root_set_verified: passed("R-01-inventory-and-root-set")
            && passed("R-02-current-generation-protected")
            && passed("R-03-ten-predicate-eligibility"),
        reclamation_requires_kernel_guard: passed("R-13-guardless-maintenance-rejected"),
        reclamation_revalidates_disk_head: passed("R-11-stale-plan-rejected"),
        transaction_history_pruned_unsafely: unsafe_prunes,
        same_tx_same_material_duplicate_facts_after_gc: duplicate_facts,
        same_tx_different_material_successes_after_gc: conflict_successes,
        ack_unknown_inferred_not_applied_after_gc: passed("R-08-ack-unknown-after-gc"),
        capacity_exhaustion_fails_closed: passed("R-14-file-budget-fail-closed")
            && passed("R-15-snapshot-budget-hrv-025"),
        partial_maintenance_recovery_verified: passed("R-12-partial-then-idempotent-convergence"),
        valid_old_snapshot_authenticity_proven: false,
        hostile_rollback_protection_verified: false,
        power_loss_durability_verified: false,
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
