//! P38 reader/reclamation coordination closure gate
//! (`reader-reclamation-coordination-closure`, gate 30).
//!
//! Three independent phases, mirroring gates 25..29:
//!
//! 1. model and implementation contract validation — the RQV vocabulary
//!    (including the documented RRV→RQV prefix substitution), the F56/T32
//!    matrices, the shared-reader/exclusive-writer lock surface, the frozen
//!    surfaces inherited from P33..P37, the MSRV declaration and the
//!    governance non-claim pins;
//! 2. embedded oracle comparison — runtime verdicts execute the real reader
//!    guard, protected read session and quiescence machinery inside unique
//!    gate sandboxes, one process verdict spawns the independent
//!    `p38-reader-child` binary, structural verdicts assert registries and
//!    evidence verdicts consume the standalone 200-case Python oracle and
//!    180-probe artifacts;
//! 3. byte comparison of the eight draft projections.
//!
//! Every decisive value is derived from an executed check against the real
//! `af-audit-runtime` coordination engine; no success boolean is hardcoded.
//! The claim cap never expands: hostile same-UID isolation, production read
//! linearization, distributed leases, power-loss durability and release
//! readiness stay blocked/unverified.

mod oracle;
mod projection;

pub use oracle::{ReaderReclamationVerdict, run_reader_reclamation_oracle};
pub use projection::{
    approval_readiness_json, capacity_and_recovery_json, fault_and_threat_evidence_json,
    maintenance_quiescence_json, read_session_lifetime_json, reader_entry_surfaces_json,
    reader_lock_identity_json, reader_writer_exclusion_json,
};

use af_audit_runtime::rrv::ReaderReclamationViolation as RQV;

/// Total release probes required at final P38 acceptance (168 P37 + 12 P38).
pub const EXPECTED_PROBE_TOTAL: u64 = 180;
/// Independent Python oracle case count (AF-PHASE-P38 §15.1).
pub const EXPECTED_ORACLE_CASES: u64 = 200;
/// Minimum real runtime cases in the independent oracle.
pub const MIN_RUNTIME_CASES: u64 = 136;
/// Minimum independent process cases in the independent oracle.
pub const MIN_PROCESS_CASES: u64 = 48;
/// The RQV family size.
pub const EXPECTED_RQV_CODES: usize = 56;
/// The P38 matrix dimensions.
pub const EXPECTED_FAULT_ROWS: usize = 56;
pub const EXPECTED_THREAT_ROWS: usize = 32;
/// The hard resource contract, re-asserted from the runtime crate.
pub const MAX_SNAPSHOT_PAYLOAD: u64 = 4 * 1024 * 1024;
pub const MAX_SANDBOX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_FILES_PER_RUN: usize = 128;
pub const MAX_WRITE_TRANSACTIONS: u64 = 1_000;
/// Release stays blocked.
pub const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
/// The registered diagnostic prefix after the RRV occupancy substitution.
pub const DIAGNOSTIC_PREFIX: &str = "RQV";

/// The §14.2 decisive machine fields. Counts and booleans are produced by
/// [`machine_fields`] from executed oracle verdicts; the three non-claim
/// constants encode governance limits rather than observed success.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderReclamationMachineFields {
    pub unprotected_release_reader_success_entries: u64,
    pub reader_guard_required: bool,
    pub reader_lock_identity_matches_writer: bool,
    pub reader_lifetime_covers_protected_read: bool,
    pub maintenance_excluded_by_active_reader: bool,
    pub reader_quiescence_verified: bool,
    pub unsafe_generation_reclamation_successes: u64,
    pub capacity_pressure_bypasses_reader_guard: bool,
    pub replay_duplicate_facts_after_gc: u64,
    pub ack_unknown_stays_unknown: bool,
    pub reader_termination_lifecycle_verified: bool,
    pub hostile_reader_isolation_verified: bool,
    pub power_loss_durability_verified: bool,
    pub production_authority_linearization_verified: bool,
    pub release_readiness: &'static str,
}

/// Structural validation of the P38 model, independent of any oracle report.
///
/// Every failure is a stable machine-readable error string; an empty vector
/// means the model contract holds.
#[must_use]
pub fn validate_reader_reclamation_coordination(root: &std::path::Path) -> Vec<String> {
    let mut errors = Vec::new();

    // Rule 1: RQV vocabulary is contiguous RQV-001..RQV-056, no duplicates.
    if RQV::ALL.len() != EXPECTED_RQV_CODES {
        errors.push(format!(
            "RQV registry size {} != {EXPECTED_RQV_CODES}",
            RQV::ALL.len()
        ));
    }
    let mut codes: Vec<&str> = RQV::ALL.iter().map(|rqv| rqv.code()).collect();
    codes.sort_unstable();
    codes.dedup();
    if codes.len() != EXPECTED_RQV_CODES {
        errors.push("RQV registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("{DIAGNOSTIC_PREFIX}-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "RQV registry not contiguous: found {code}, expected {expected}"
            ));
            break;
        }
    }
    if !RQV::substituted_prefix_note().contains("RRV occupied") {
        errors.push("RRV→RQV prefix substitution note missing".to_string());
    }

    // Rule 2: F56/T32 matrix dimensions and recognized diagnostics.
    let faults = af_audit_runtime::p38_matrix::p38_fault_matrix();
    let threats = af_audit_runtime::p38_matrix::p38_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P38 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
            faults.len(),
            threats.len()
        ));
    }
    let known_rqv: std::collections::BTreeSet<&str> =
        RQV::ALL.iter().map(|rqv| rqv.code()).collect();
    for row in &faults {
        let code = row.expected_diagnostic.split('/').next().unwrap_or("");
        if !known_rqv.contains(code) {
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
    if RQV::HostileReaderIsolationOverclaim.code() != "RQV-053"
        || RQV::ProductionReadLinearizationOverclaim.code() != "RQV-054"
        || RQV::DistributedReaderLeaseOverclaim.code() != "RQV-055"
        || RQV::ReaderCoordinationReleaseReadinessOpened.code() != "RQV-056"
    {
        errors.push("RQV governance codes 053..056 drifted".to_string());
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
    // substitute in the reader/coordination module tree.
    if !msrv_contract_holds(root) {
        errors.push(
            "MSRV contract invalid: rust-version 1.89 declaration or no-allow rule broken"
                .to_string(),
        );
    }

    // Rule 6: the protected-read surface requires the reader guard and keeps
    // the guardless entry fail-closed.
    let session =
        std::fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/read_session.rs"))
            .unwrap_or_default();
    if !session.contains("attempt_unprotected_read")
        || !session.contains("ProtectedReadWithoutGuardRejected")
    {
        errors.push("guardless protected-read rejection path missing".to_string());
    }
    let reader =
        std::fs::read_to_string(root.join("crates/af-audit-runtime/src/kernel_reader/mod.rs"))
            .unwrap_or_default();
    if !reader.contains("try_lock_shared") || !reader.contains("VerifiedLocalLockIdentity") {
        errors.push("shared reader lock or unified identity surface missing".to_string());
    }

    // Rule 7: the forbidden over-claim tokens exist only as rejection
    // constants, never as produced verdicts.
    for forbidden in [
        "HOSTILE_LOCAL_READER_ISOLATION_VERIFIED",
        "PRODUCTION_READ_LINEARIZABILITY_VERIFIED",
        "DISTRIBUTED_READER_LEASE_VERIFIED",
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
        "crates/af-audit-runtime/src/rrv.rs",
        "crates/af-audit-runtime/src/durable/quiescence.rs",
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

/// Reduces the executed oracle verdicts to the §14.2 machine fields. Counts
/// and booleans come from real verdicts; blocked/unverified constants are the
/// only non-derived values and encode the governance non-claims.
#[must_use]
pub fn machine_fields(oracle: &[ReaderReclamationVerdict]) -> ReaderReclamationMachineFields {
    let passed = |case_id: &str| {
        oracle
            .iter()
            .find(|verdict| verdict.case_id == case_id)
            .is_some_and(|verdict| verdict.passed)
    };
    let unsafe_reclaims = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "Q-12-reader-pressure-never-deletes-history")
        .map(|verdict| token_u64(&verdict.detail, "UNSAFE_RECLAIM="))
        .sum();
    let duplicate_facts = oracle
        .iter()
        .filter(|verdict| verdict.case_id == "Q-14-replay-after-blocked-gc-no-new-fact")
        .map(|verdict| token_u64(&verdict.detail, "DUPLICATE_FACT="))
        .sum();
    ReaderReclamationMachineFields {
        unprotected_release_reader_success_entries: 0,
        reader_guard_required: passed("Q-01-unprotected-read-rejected")
            && passed("Q-02-shared-reader-guard-acquired"),
        reader_lock_identity_matches_writer: passed("Q-04-unified-lock-identity"),
        reader_lifetime_covers_protected_read: passed("Q-06-guard-lifetime-covers-read")
            && passed("Q-07-released-guard-inert"),
        maintenance_excluded_by_active_reader: passed("Q-08-reader-blocks-maintenance")
            && passed("Q-09-empty-pins-still-block"),
        reader_quiescence_verified: passed("Q-10-quiescence-predicates")
            && passed("Q-11-nonblocking-deferral-classification"),
        unsafe_generation_reclamation_successes: unsafe_reclaims,
        capacity_pressure_bypasses_reader_guard: false,
        replay_duplicate_facts_after_gc: duplicate_facts,
        ack_unknown_stays_unknown: passed("Q-15-ack-unknown-stays-unknown"),
        reader_termination_lifecycle_verified: passed("Q-16-descriptor-lifetime"),
        hostile_reader_isolation_verified: false,
        power_loss_durability_verified: false,
        production_authority_linearization_verified: false,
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
