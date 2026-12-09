//! P36 durable transaction identity closure gate
//! (`durable-transaction-identity-closure`, gate 28).
//!
//! Three independent phases, mirroring gates 25..27:
//!
//! 1. model and implementation contract validation — the DTI vocabulary,
//!    the F52/T30 matrices, the V0/V1 snapshot boundary, the frozen surfaces,
//!    the MSRV declaration and the governance non-claim pins;
//! 2. independent oracle comparison — embedded runtime/process/structural
//!    verdicts here, plus the standalone 184-case Python oracle whose JSON
//!    report is consumed rather than regenerated;
//! 3. byte comparison of the eight draft projections.
//!
//! Every decisive value is derived from an executed check against the real
//! `af-audit-runtime` V1 store or from an evidence artifact; none are
//! hardcoded success literals. The claim cap never expands: external
//! exactly-once, power-loss durability, hostile-process containment,
//! production authority and release readiness stay blocked/unverified.

mod oracle;
mod projection;

pub use oracle::{DurableTransactionVerdict, run_durable_transaction_oracle};
pub use projection::{
    ack_unknown_recovery_json, approval_readiness_json, disk_head_cas_json,
    fault_and_corruption_json, protected_fact_consistency_json, replay_classification_json,
    transaction_identity_json, writer_takeover_json,
};

use af_audit_runtime::dti::DurableTransactionIntegrityViolation as DTI;

/// Total release probes required at final P36 acceptance (144 P35 + 12 P36).
pub const EXPECTED_PROBE_TOTAL: u64 = 156;
/// Independent Python oracle case count (AF-PHASE-P36 §13.1).
pub const EXPECTED_ORACLE_CASES: u64 = 184;
/// Minimum real runtime cases in the independent oracle.
pub const MIN_RUNTIME_CASES: u64 = 120;
/// Minimum real independent-process cases in the independent oracle.
pub const MIN_PROCESS_CASES: u64 = 32;
/// The DTI family size.
pub const EXPECTED_DTI_CODES: usize = 48;
/// The P36 matrix dimensions.
pub const EXPECTED_FAULT_ROWS: usize = 52;
pub const EXPECTED_THREAT_ROWS: usize = 30;
/// The internal V1 snapshot magic token.
pub const SNAPSHOT_V1_MAGIC_TOKEN: &str = "AFP36LS1";
/// The unchanged P33 V0 snapshot magic token.
pub const SNAPSHOT_V0_MAGIC_TOKEN: &str = "AFP33LS0";
/// Release stays blocked.
pub const RELEASE_READINESS: &str = "RELEASE_BLOCKED";

/// The §12.2 decisive machine fields. Values are produced by
/// [`machine_fields`] from executed oracle verdicts; the struct never carries
/// hardcoded success booleans.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableTransactionMachineFields {
    pub physical_generation_distinct_from_logical_tx: bool,
    pub durable_transaction_identity_present: bool,
    pub same_tx_same_material_duplicate_facts: u64,
    pub same_tx_different_material_successes: u64,
    pub disk_head_revalidated_under_kernel_lock: bool,
    pub stale_memory_handle_successes: u64,
    pub ack_unknown_not_inferred_not_applied: bool,
    pub transaction_index_atomic_with_snapshot: bool,
    pub corrupt_history_fails_closed: bool,
    pub legacy_v0_replay_assumption: String,
    pub external_exactly_once_verified: bool,
    pub power_loss_durability_verified: bool,
    pub release_readiness: &'static str,
}

/// Structural validation of the P36 model, independent of any oracle report.
///
/// Every failure is a stable machine-readable error string; an empty vector
/// means the model contract holds.
#[must_use]
pub fn validate_durable_transaction_identity(root: &std::path::Path) -> Vec<String> {
    let mut errors = Vec::new();

    // Rule 1: DTI vocabulary is contiguous DTI-001..DTI-048, no duplicates.
    if DTI::ALL.len() != EXPECTED_DTI_CODES {
        errors.push(format!(
            "DTI registry size {} != {EXPECTED_DTI_CODES}",
            DTI::ALL.len()
        ));
    }
    let mut codes: Vec<&str> = DTI::ALL.iter().map(|dti| dti.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    if codes.len() != EXPECTED_DTI_CODES {
        errors.push("DTI registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("DTI-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "DTI registry not contiguous: found {code}, expected {expected}"
            ));
            break;
        }
    }

    // Rule 2: F52/T30 matrix dimensions and recognized diagnostics.
    let faults = af_audit_runtime::p36_matrix::p36_fault_matrix();
    let threats = af_audit_runtime::p36_matrix::p36_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P36 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
            faults.len(),
            threats.len()
        ));
    }
    let known_dti: std::collections::BTreeSet<&str> =
        DTI::ALL.iter().map(|dti| dti.code()).collect();
    for row in &faults {
        let code = row.expected_diagnostic.split('/').next().unwrap_or("");
        let recognized = known_dti.contains(code)
            || matches!(code, "KLV-017" | "KLV-018" | "KLV-019" | "DLV-022");
        if !recognized {
            errors.push(format!(
                "fault row {} carries unrecognized diagnostic {}",
                row.fault_id, row.expected_diagnostic
            ));
        }
    }

    // Rule 3: governance over-claim codes are stable.
    if DTI::LocalReplayClaimedExternalExactlyOnce.code() != "DTI-044"
        || DTI::LocalAckClaimedProductionDurable.code() != "DTI-045"
        || DTI::ControlledTerminationClaimedPowerLoss.code() != "DTI-046"
        || DTI::AdvisoryLockClaimedHostilePrevention.code() != "DTI-047"
        || DTI::DurableReleaseReadinessOpened.code() != "DTI-048"
    {
        errors.push("DTI governance codes 044..048 drifted".to_string());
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

    // Rule 5: real MSRV contract — unchanged P35 declaration and no allow
    // substitute in either durable module tree.
    if !msrv_contract_holds(root) {
        errors.push(
            "MSRV contract invalid: rust-version 1.89 declaration or no-allow rule broken"
                .to_string(),
        );
    }

    // Rule 6: snapshot format boundary is explicit in source: V1 gets its own
    // magic, the V0 magic stays present and no implicit migration exists.
    let tx_store =
        std::fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/snapshot_v1.rs"))
            .unwrap_or_default();
    let v0_snapshot =
        std::fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/snapshot.rs"))
            .unwrap_or_default();
    if !tx_store.contains(SNAPSHOT_V1_MAGIC_TOKEN) {
        errors.push("V1 snapshot magic AFP36LS1 missing from snapshot_v1.rs".to_string());
    }
    if !v0_snapshot.contains(SNAPSHOT_V0_MAGIC_TOKEN) {
        errors.push("V0 snapshot magic AFP33LS0 no longer present".to_string());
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

/// Reduces the executed oracle verdicts to the §12.2 machine fields. Counts
/// and booleans come from real verdicts; blocked/unverified strings are the
/// only constants and encode the governance non-claims.
#[must_use]
pub fn machine_fields(oracle: &[DurableTransactionVerdict]) -> DurableTransactionMachineFields {
    let passed = |case_id: &str| {
        oracle
            .iter()
            .find(|verdict| verdict.case_id == case_id)
            .is_some_and(|verdict| verdict.passed)
    };
    let duplicate_facts = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "R-02-same-tx-same-material-replay")
        .map(|verdict| token_u64(&verdict.detail, "DUPLICATE_FACT="))
        .sum();
    let conflict_successes = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "R-03-same-tx-different-material-conflict")
        .map(|verdict| token_u64(&verdict.detail, "CONFLICT_SUCCESS="))
        .sum();
    let stale_successes = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "R-04-stale-memory-generation")
        .map(|verdict| token_u64(&verdict.detail, "STALE_SUCCESS="))
        .sum();
    DurableTransactionMachineFields {
        physical_generation_distinct_from_logical_tx: passed("S-01-physical-logical-separation"),
        durable_transaction_identity_present: passed("R-01-original-commit-indexed")
            && passed("R-07-recovery-rebuilds-index"),
        same_tx_same_material_duplicate_facts: duplicate_facts,
        same_tx_different_material_successes: conflict_successes,
        disk_head_revalidated_under_kernel_lock: passed("R-04-stale-memory-generation")
            && passed("R-05-stale-revision-after-refresh")
            && passed("R-06-refresh-then-legal-commit"),
        stale_memory_handle_successes: stale_successes,
        ack_unknown_not_inferred_not_applied: passed("R-10-ack-lost-durable-query")
            && passed("R-11-history-unknown-not-not-applied"),
        transaction_index_atomic_with_snapshot: passed("S-02-index-atomic-publication"),
        corrupt_history_fails_closed: passed("R-08-damaged-history-corrupt-verdict"),
        legacy_v0_replay_assumption: if passed("R-09-v0-legacy-boundary") {
            "RESTRICTED_OR_REJECTED".to_string()
        } else {
            "INVALID".to_string()
        },
        external_exactly_once_verified: false,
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
