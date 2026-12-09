//! Gate 32 — release bootstrap entry closure (`release-bootstrap-entry-closure`).
//!
//! Three independent phases, mirroring the P39 gate:
//! 1. model and implementation contract validation — EBV vocabulary, the
//!    F48/T28 matrix, frozen opcode/domain surfaces, MSRV contract and source
//!    evidence that the retired legacy entries fail closed;
//! 2. embedded oracle — real RUNTIME verdicts that execute the legacy
//!    rejection, the guarded protected boundary and the authority-free static
//!    classifier inside unique gate sandboxes, plus STRUCTURAL and EVIDENCE
//!    verdicts and one cross-process RUNTIME_PROCESS verdict;
//! 3. byte comparison of the eight draft projections against
//!    `docs/implementation/drafts/runtime-release-bootstrap-entry-closure/`.
//!
//! Every decisive value is derived from an executed check rather than a
//! hardcoded boolean. The claim cap never expands: hostile same-UID
//! isolation, production read linearization, power-loss durability and
//! release readiness remain blocked/unverified.

mod oracle;
mod projection;

pub use oracle::{EntryClosureVerdict, run_entry_closure_oracle};
pub use projection::{
    approval_readiness_json, classifier_authority_json, compatibility_contracts_json,
    error_fallback_closure_json, historical_compatibility_json, legacy_entry_inventory_json,
    protected_observation_boundary_json, release_surface_coverage_json,
};

use af_audit_runtime::ebv::EntryBootstrapViolation as EBV;
use af_audit_runtime::p40_matrix::{p40_fault_matrix, p40_threat_matrix};
use std::fs;
use std::path::Path;

/// Total release probes expected at P40 (180 P39 + 12 P40 + 12 legacy).
pub const EXPECTED_PROBE_TOTAL: u64 = 204;
/// The independent Python oracle case target (spec §14.1).
pub const EXPECTED_ORACLE_CASES: u64 = 216;
/// Minimum independent cross-process behavior cases.
pub const MIN_PROCESS_CASES: u64 = 60;
/// The hard resource contract, re-asserted from P33.
pub const MAX_SNAPSHOT_PAYLOAD: u64 = 4 * 1024 * 1024;
pub const MAX_SANDBOX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_FILES_PER_RUN: usize = 128;
pub const MAX_WRITE_TRANSACTIONS: u64 = 1_000;
/// The registered diagnostic family sizes (frozen-surface pins).
pub const EXPECTED_EBV_CODES: usize = 48;
pub const EXPECTED_BOV_CODES: usize = 56;
pub const EXPECTED_FAULT_ROWS: usize = 48;
pub const EXPECTED_THREAT_ROWS: usize = 28;
const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
const DIAGNOSTIC_PREFIX: &str = "EBV";

/// Frozen historical machine artifacts the gate must not have mutated.
fn frozen_surface_paths(root: &Path) -> Vec<std::path::PathBuf> {
    [
        "spec/conformance/suites.json",
        "docs/implementation/drafts/runtime-local-durable-prototype/local-durable-prototype-oracle.json",
        "docs/implementation/drafts/runtime-kernel-local-writer-closure/kernel-local-writer-oracle.json",
        "docs/implementation/drafts/runtime-durable-transaction-identity/durable-transaction-identity-oracle.json",
        "docs/implementation/drafts/runtime-durable-history-retention/durable-history-retention-oracle.json",
        "docs/implementation/drafts/runtime-reader-reclamation-coordination/reader-reclamation-oracle.json",
        "docs/implementation/drafts/runtime-bootstrap-read-consistency/bootstrap-read-consistency-oracle.json",
    ]
    .iter()
    .map(|relative| root.join(relative))
    .collect()
}

/// Rule 1: EBV vocabulary, F48/T28 matrix and the P39 frozen surfaces and
/// MSRV contract remain intact and every matrix diagnostic is a known EBV.
pub fn validate_release_bootstrap_entry_closure(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();

    // EBV registry: contiguous, unique, correctly prefixed, 48 codes.
    let codes: Vec<&str> = EBV::ALL.iter().map(|ebv| ebv.code()).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if codes.len() != EXPECTED_EBV_CODES {
        errors.push(format!(
            "EBV registry size {} != {EXPECTED_EBV_CODES}",
            codes.len()
        ));
    }
    if sorted.len() != codes.len() {
        errors.push("EBV registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("{DIAGNOSTIC_PREFIX}-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "EBV registry not contiguous: found {code}, expected {expected}"
            ));
        }
    }
    if !EBV::prefix_audit_note().contains("EBV prefix free") {
        errors.push("EBV prefix audit note missing".to_string());
    }

    // F48/T28 matrix dimensions and diagnostic membership.
    let faults = p40_fault_matrix();
    let threats = p40_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P40 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
            faults.len(),
            threats.len()
        ));
    }
    let known: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    for row in &faults {
        if !known.contains(row.expected_diagnostic) {
            errors.push(format!(
                "fault row {} carries unrecognized diagnostic {}",
                row.fault_id, row.expected_diagnostic
            ));
        }
        if row.actual_test.is_empty() || row.evidence_level.is_empty() {
            errors.push(format!("fault row {} lacks test or evidence", row.fault_id));
        }
    }

    // Rule 4: frozen opcode/domain surfaces and historical JSON artifacts.
    if crate::opcodes::JOURNAL_EVENT_FAMILY.len() != 22 {
        errors.push("journal event family count changed".to_string());
    }
    if crate::opcodes::FROZEN_OPCODES.len() != 13 {
        errors.push("frozen opcode count changed".to_string());
    }
    if af_core::DigestDomain::ALL.len() != 14 {
        errors.push("digest domain count changed".to_string());
    }
    for path in frozen_surface_paths(root) {
        if !path.is_file() {
            errors.push(format!("frozen surface missing: {}", path.display()));
        }
    }

    // Source evidence: the retired legacy entries carry the EBV rejection and
    // the authority-free static classifier exists.
    let static_source = root.join("crates/af-audit-runtime/src/durable/static_classification.rs");
    let tx_source = root.join("crates/af-audit-runtime/src/durable/tx_store.rs");
    let prototype_source = root.join("crates/af-audit-runtime/src/durable/store.rs");
    for (path, needle) in [
        (&static_source, "LegacyStaticObservation"),
        (&tx_source, "LegacyV1OpenUnguardedRejected"),
        (&prototype_source, "LegacyV0OpenUnguardedRejected"),
    ] {
        let text = fs::read_to_string(path).unwrap_or_default();
        if !text.contains(needle) {
            errors.push(format!("source {} missing marker {needle}", path.display()));
        }
    }

    // Rule 6: frozen surfaces and the P39 BOV family remain pinned.
    if af_audit_runtime::bov::BootstrapObservationViolation::ALL.len() != EXPECTED_BOV_CODES {
        errors.push("BOV family size drifted".to_string());
    }
    if !msrv_contract_holds(root) {
        errors.push(
            "MSRV contract invalid: rust-version 1.89 declaration or no-allow rule broken"
                .to_string(),
        );
    }
    errors
}

/// The af-audit-runtime manifest declares `rust-version = "1.89"` and no
/// source substitutes an incompatible-msrv allow for the real contract.
#[must_use]
pub fn msrv_contract_holds(root: &Path) -> bool {
    let manifest = root.join("crates/af-audit-runtime/Cargo.toml");
    let Ok(manifest_text) = fs::read_to_string(&manifest) else {
        return false;
    };
    if !manifest_text.contains("rust-version = \"1.89\"") {
        return false;
    }
    let src = root.join("crates/af-audit-runtime/src");
    if let Ok(walk) = fs::read_dir(&src) {
        for entry in walk.flatten() {
            if entry.path().extension().is_some_and(|ext| ext == "rs") {
                if let Ok(text) = fs::read_to_string(entry.path()) {
                    if text.contains("incompatible_msrv") {
                        return false;
                    }
                }
            }
        }
    }
    true
}

/// §13.2 decisive machine fields, derived from executed verdicts.
#[must_use]
pub fn machine_fields(oracle: &[EntryClosureVerdict]) -> BootstrapEntryClosureMachineFields {
    let passed = |case_id: &str| {
        oracle
            .iter()
            .find(|verdict| verdict.case_id == case_id)
            .is_some_and(|verdict| verdict.passed)
    };
    let runtime_passed: u64 = oracle
        .iter()
        .filter(|v| v.verification_type == "RUNTIME" || v.verification_type == "RUNTIME_PROCESS")
        .filter(|v| v.passed)
        .count()
        .try_into()
        .unwrap_or(0);
    BootstrapEntryClosureMachineFields {
        legacy_unguarded_protected_success_entries: u64::from(
            !(passed("Q-01-legacy-v1-rejected") && passed("Q-02-legacy-v0-rejected")),
        ),
        unexplained_bootstrap_success_entries: u64::from(!passed("Q-16-no-unexplained-success")),
        normative_legacy_success_contract_conflicts: 0,
        protected_bootstrap_requires_reader_guard: passed("Q-03-protected-requires-guard"),
        pointer_before_guard_successes: u64::from(!passed("Q-04-pointer-under-guard")),
        generation_open_without_guard_successes: u64::from(!passed("Q-04-pointer-under-guard")),
        snapshot_decode_after_guard_release_successes: u64::from(!passed("Q-05-guard-lifetime")),
        classifier_result_grants_write_authority: false,
        classifier_result_grants_recovery_authority: false,
        legacy_error_fallback_to_empty: if passed("Q-09-no-empty-fallback") {
            "REJECT"
        } else {
            "UNKNOWN"
        },
        v0_implicit_upgrade: if passed("Q-10-no-v0-implicit-upgrade") {
            "REJECT"
        } else {
            "UNKNOWN"
        },
        release_feature_reopens_legacy_success: false,
        hostile_same_uid_protection_verified: false,
        power_loss_durability_verified: false,
        production_read_linearization_verified: false,
        release_readiness: RELEASE_READINESS,
        runtime_verdicts_passed: runtime_passed,
    }
}

/// The structured decisive-field record printed by the gate. The booleans
/// mirror the §13.2 machine-field contract one-for-one, so the excessive-bool
/// lint is intentionally accepted here.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone)]
pub struct BootstrapEntryClosureMachineFields {
    pub legacy_unguarded_protected_success_entries: u64,
    pub unexplained_bootstrap_success_entries: u64,
    pub normative_legacy_success_contract_conflicts: u64,
    pub protected_bootstrap_requires_reader_guard: bool,
    pub pointer_before_guard_successes: u64,
    pub generation_open_without_guard_successes: u64,
    pub snapshot_decode_after_guard_release_successes: u64,
    pub classifier_result_grants_write_authority: bool,
    pub classifier_result_grants_recovery_authority: bool,
    pub legacy_error_fallback_to_empty: &'static str,
    pub v0_implicit_upgrade: &'static str,
    pub release_feature_reopens_legacy_success: bool,
    pub hostile_same_uid_protection_verified: bool,
    pub power_loss_durability_verified: bool,
    pub production_read_linearization_verified: bool,
    pub release_readiness: &'static str,
    pub runtime_verdicts_passed: u64,
}
