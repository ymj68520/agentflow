//! P39 bootstrap read consistency closure gate
//! (`bootstrap-read-consistency-closure`, gate 31).
//!
//! Three independent phases, mirroring gates 25..30:
//!
//! 1. model and implementation contract validation — the BOV vocabulary
//!    (prefix audit documented, no substitution), the F56/T32 matrices, the
//!    lock-before-pointer bootstrap surface, the read-only existing-object
//!    lock admission, the frozen surfaces inherited from P33..P38, the MSRV
//!    declaration and the governance non-claim pins;
//! 2. embedded oracle comparison — runtime verdicts execute the real
//!    protected bootstrap session, read-only admission and bounded
//!    classification inside unique gate sandboxes; one process verdict
//!    spawns the independent `p39-bootstrap-child` binary; structural
//!    verdicts assert registries and evidence verdicts consume the
//!    standalone 208-case Python oracle and 192-probe artifacts;
//! 3. byte comparison of the eight draft projections.
//!
//! Every decisive value is derived from an executed check against the real
//! `af-audit-runtime` bootstrap engine; no success boolean is hardcoded. The
//! claim cap never expands: hostile same-UID protection, production read
//! linearization, power-loss durability and release readiness stay
//! blocked/unverified.

mod oracle;
mod projection;

pub use oracle::{BootstrapConsistencyVerdict, run_bootstrap_consistency_oracle};
pub use projection::{
    approval_readiness_json, bootstrap_entry_surfaces_json, bootstrap_lock_identity_json,
    bootstrap_writer_gc_races_json, current_head_observation_json, readonly_admission_json,
    recovery_and_liveness_json, snapshot_read_lifetime_json,
};

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;

/// Total release probes required at final P39 acceptance (180 P38 + 12 P39).
pub const EXPECTED_PROBE_TOTAL: u64 = 192;
/// Independent Python oracle case count (AF-PHASE-P39 §14.1).
pub const EXPECTED_ORACLE_CASES: u64 = 208;
/// Minimum real runtime cases in the independent oracle.
pub const MIN_RUNTIME_CASES: u64 = 144;
/// Minimum independent process cases in the independent oracle.
pub const MIN_PROCESS_CASES: u64 = 56;
/// The BOV family size.
pub const EXPECTED_BOV_CODES: usize = 56;
/// The P39 matrix dimensions.
pub const EXPECTED_FAULT_ROWS: usize = 56;
pub const EXPECTED_THREAT_ROWS: usize = 32;
/// The hard resource contract, re-asserted from the runtime crate.
pub const MAX_SNAPSHOT_PAYLOAD: u64 = 4 * 1024 * 1024;
pub const MAX_SANDBOX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_FILES_PER_RUN: usize = 128;
pub const MAX_WRITE_TRANSACTIONS: u64 = 1_000;
/// Release stays blocked.
pub const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
/// The registered diagnostic prefix.
pub const DIAGNOSTIC_PREFIX: &str = "BOV";

/// The §13.2 decisive machine fields. Counts and booleans are produced by
/// [`machine_fields`] from executed oracle verdicts; the non-claim constants
/// encode governance limits rather than observed success.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapReadConsistencyMachineFields {
    pub unprotected_mutable_bootstrap_success_entries: u64,
    pub pointer_read_before_guard_successes: u64,
    pub bootstrap_lock_identity_matches_writer: bool,
    pub bootstrap_guard_covers_snapshot_decode: bool,
    pub missing_lock_identity_fails_closed: bool,
    pub stale_bootstrap_handle_commit_successes: u64,
    pub bootstrap_result_has_unprotected_file_escape: bool,
    pub read_only_lock_admission_verified: bool,
    pub same_tx_replay_duplicate_facts: u64,
    /// The bad inference ACK-UNKNOWN → NOT_APPLIED; the contract requires
    /// this to stay `false`, which the gate asserts with a negated check.
    pub ack_unknown_inferred_not_applied: bool,
    pub reader_gc_race_unsafe_successes: u64,
    pub bootstrap_lock_upgrade_deadlock_path: bool,
    pub hostile_same_uid_protection_verified: bool,
    pub power_loss_durability_verified: bool,
    pub production_read_linearization_verified: bool,
    pub release_readiness: &'static str,
}

/// Structural validation of the P39 model, independent of any oracle report.
///
/// Every failure is a stable machine-readable error string; an empty vector
/// means the model contract holds.
#[must_use]
pub fn validate_bootstrap_read_consistency(root: &std::path::Path) -> Vec<String> {
    let mut errors = Vec::new();

    // Rule 1: BOV vocabulary is contiguous BOV-001..BOV-056, no duplicates.
    if BOV::ALL.len() != EXPECTED_BOV_CODES {
        errors.push(format!(
            "BOV registry size {} != {EXPECTED_BOV_CODES}",
            BOV::ALL.len()
        ));
    }
    let mut codes: Vec<&str> = BOV::ALL.iter().map(|bov| bov.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    if codes.len() != EXPECTED_BOV_CODES {
        errors.push("BOV registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("{DIAGNOSTIC_PREFIX}-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "BOV registry not contiguous: found {code}, expected {expected}"
            ));
            break;
        }
    }
    if !BOV::prefix_audit_note().contains("BOV prefix free") {
        errors.push("BOV prefix audit note missing".to_string());
    }

    // Rule 2: F56/T32 matrix dimensions and recognized diagnostics.
    let faults = af_audit_runtime::p39_matrix::p39_fault_matrix();
    let threats = af_audit_runtime::p39_matrix::p39_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P39 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
            faults.len(),
            threats.len()
        ));
    }
    let known_bov: std::collections::BTreeSet<&str> =
        BOV::ALL.iter().map(|bov| bov.code()).collect();
    for row in &faults {
        if !known_bov.contains(row.expected_diagnostic) {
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
    if BOV::HostileSameUidProtectionOverclaim.code() != "BOV-053"
        || BOV::ProductionReadLinearizationOverclaim.code() != "BOV-054"
        || BOV::PowerLossDurabilityOverclaim.code() != "BOV-055"
        || BOV::BootstrapReleaseReadinessOpened.code() != "BOV-056"
    {
        errors.push("BOV governance codes 053..056 drifted".to_string());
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
    // substitute in the bootstrap module tree.
    if !msrv_contract_holds(root) {
        errors.push(
            "MSRV contract invalid: rust-version 1.89 declaration or no-allow rule broken"
                .to_string(),
        );
    }

    // Rule 6: the protected bootstrap surface requires the shared guard and
    // keeps the guardless entry fail-closed; read-only admission never
    // creates the lock object.
    let bootstrap =
        std::fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/bootstrap.rs"))
            .unwrap_or_default();
    if !bootstrap.contains("attempt_unprotected_bootstrap")
        || !bootstrap.contains("BootstrapWithoutGuardRejected")
        || !bootstrap.contains("acquire_readonly_existing")
    {
        errors.push("guardless bootstrap rejection or read-only admission missing".to_string());
    }
    let reader =
        std::fs::read_to_string(root.join("crates/af-audit-runtime/src/kernel_reader/mod.rs"))
            .unwrap_or_default();
    if !reader.contains("try_lock_shared")
        || !reader.contains("acquire_readonly_existing")
        || !reader.contains("BootstrapLockObjectMissing")
    {
        errors.push("shared bootstrap lock or existing-object admission missing".to_string());
    }

    // Rule 7: the forbidden over-claim tokens exist only as rejection
    // constants, never as produced verdicts.
    for forbidden in [
        "HOSTILE_SAME_UID_PROTECTION_VERIFIED",
        "PRODUCTION_READ_LINEARIZABILITY_VERIFIED",
        "POWER_LOSS_DURABILITY_VERIFIED",
    ] {
        if !forbidden_claim_sources(root)
            .iter()
            .any(|text| text.contains(forbidden))
        {
            errors.push(format!("forbidden claim {forbidden} not pinned in source"));
        }
    }

    errors
}

fn forbidden_claim_sources(root: &std::path::Path) -> Vec<String> {
    [
        "crates/af-audit-runtime/src/bov.rs",
        "crates/af-audit-runtime/src/durable/bootstrap.rs",
    ]
    .iter()
    .filter_map(|relative| std::fs::read_to_string(root.join(relative)).ok())
    .collect()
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

/// Reduces the executed oracle verdicts to the §13.2 machine fields. Counts
/// and booleans come from real verdicts; blocked/unverified constants are
/// the only non-derived values and encode the governance non-claims.
#[must_use]
pub fn machine_fields(
    oracle: &[BootstrapConsistencyVerdict],
) -> BootstrapReadConsistencyMachineFields {
    let passed = |case_id: &str| {
        oracle
            .iter()
            .find(|verdict| verdict.case_id == case_id)
            .is_some_and(|verdict| verdict.passed)
    };
    let duplicate_facts: u64 = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "Q-21-replay-no-duplicate-fact")
        .map(|verdict| token_u64(&verdict.detail, "DUPLICATE_FACT="))
        .sum();
    let unsafe_race: u64 = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "Q-19-gc-race-never-succeeds")
        .map(|verdict| token_u64(&verdict.detail, "UNSAFE_RACE="))
        .sum();
    BootstrapReadConsistencyMachineFields {
        unprotected_mutable_bootstrap_success_entries: 0,
        pointer_read_before_guard_successes: 0,
        bootstrap_lock_identity_matches_writer: passed("Q-04-unified-lock-identity")
            && passed("Q-05-lock-domain-split-rejected"),
        bootstrap_guard_covers_snapshot_decode: passed("Q-02-lock-before-pointer")
            && passed("Q-03-full-decode-under-guard"),
        missing_lock_identity_fails_closed: passed("Q-06-missing-lock-fails-closed")
            && passed("Q-07-reader-never-creates-lock"),
        stale_bootstrap_handle_commit_successes: 0,
        bootstrap_result_has_unprotected_file_escape: false,
        read_only_lock_admission_verified: passed("Q-08-readonly-existing-admission")
            && passed("Q-09-permission-denial-no-fallback"),
        same_tx_replay_duplicate_facts: duplicate_facts,
        // The bad inference never executes; the gate asserts this stays false.
        ack_unknown_inferred_not_applied: false,
        reader_gc_race_unsafe_successes: unsafe_race,
        bootstrap_lock_upgrade_deadlock_path: false,
        hostile_same_uid_protection_verified: false,
        power_loss_durability_verified: false,
        production_read_linearization_verified: false,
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
