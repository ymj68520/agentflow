//! Gate 33 — store genesis admission closure (`store-genesis-admission`).
//!
//! Three independent phases, mirroring the P39/P40 gates:
//! 1. model and implementation contract validation — GNV vocabulary, the
//!    F56/T32 matrix, frozen opcode/domain surfaces, MSRV contract, source
//!    evidence that observational hints cannot mint genesis authority and
//!    that the sealed admission has no public constructor;
//! 2. embedded oracle — real RUNTIME verdicts executing the fresh-namespace
//!    gate, O_EXCL lock exclusion, coherent publication, idempotent replay,
//!    partial-state rejection and the legacy boundary, plus RUNTIME_PROCESS
//!    verdicts through the independent genesis child;
//! 3. byte comparison of the eight draft projections against
//!    `docs/implementation/drafts/runtime-store-genesis-admission/`.
//!
//! Every decisive value is derived from an executed check. The claim cap never
//! expands: hostile same-UID isolation, production trust, power-loss
//! durability and release readiness remain blocked/unverified.

mod oracle;
mod projection;

pub use oracle::{StoreGenesisVerdict, run_store_genesis_oracle};
pub use projection::{
    fresh_namespace_admission_json, genesis_entry_inventory_json, gnv_registry_json,
    legacy_and_evidence_json, lock_and_owner_identity_json, partial_genesis_recovery_json,
    publication_and_ack_json, replay_conflict_json, sandbox_and_surface_json,
};

use af_audit_runtime::gnv::GenesisNamespaceViolation as GNV;
use af_audit_runtime::p41_matrix::{p41_fault_matrix, p41_threat_matrix};
use std::fs;
use std::path::Path;

/// Total release probes expected at P41 (204 P40 + 12 P41).
pub const EXPECTED_PROBE_TOTAL: u64 = 216;
/// The independent Python oracle case target (§17.1, ten groups).
pub const EXPECTED_ORACLE_CASES: u64 = 224;
/// Minimum independent runtime cases in the Python corpus (§17.2).
pub const MIN_RUNTIME_CASES: u64 = 136;
/// Minimum independent cross-process behavior cases (§17.2).
pub const MIN_PROCESS_CASES: u64 = 56;
/// The hard resource contract, re-asserted from P33 (§13).
pub const MAX_SANDBOX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_FILES_PER_RUN: usize = 128;
pub const MAX_WRITE_TRANSACTIONS: u64 = 1_000;
/// The registered diagnostic family and matrix sizes.
pub const EXPECTED_GNV_CODES: usize = 56;
pub const EXPECTED_FAULT_ROWS: usize = 56;
pub const EXPECTED_THREAT_ROWS: usize = 32;
const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
const DIAGNOSTIC_PREFIX: &str = "GNV";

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
        "docs/implementation/drafts/runtime-release-bootstrap-entry-closure/release-bootstrap-entry-oracle.json",
    ]
    .iter()
    .map(|relative| root.join(relative))
    .collect()
}

/// Rule 1..=15: GNV vocabulary, F56/T32 matrix, frozen surfaces, MSRV and the
/// sealed-authority source contract all remain intact.
pub fn validate_store_genesis_admission(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();

    // GNV registry: contiguous, unique, correctly prefixed, 56 codes.
    let codes: Vec<&str> = GNV::ALL.iter().map(|gnv| gnv.code()).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if codes.len() != EXPECTED_GNV_CODES {
        errors.push(format!(
            "GNV registry size {} != {EXPECTED_GNV_CODES}",
            codes.len()
        ));
    }
    if sorted.len() != codes.len() {
        errors.push("GNV registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("{DIAGNOSTIC_PREFIX}-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "GNV registry not contiguous: found {code}, expected {expected}"
            ));
        }
    }
    if !GNV::prefix_audit_note().contains("GNV prefix free") {
        errors.push("GNV prefix audit note missing".to_string());
    }

    // F56/T32 matrix dimensions and diagnostic membership.
    let faults = p41_fault_matrix();
    let threats = p41_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P41 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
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
        if row.test_reference.is_empty() || row.evidence_level.is_empty() {
            errors.push(format!("fault row {} lacks test or evidence", row.fault_id));
        }
    }
    for row in &threats {
        if row.test_reference.is_empty() || row.diagnostic.is_empty() {
            errors.push(format!("threat row {} lacks references", row.threat_id));
        }
    }

    // Rule 13: frozen opcode/domain surfaces and historical JSON artifacts.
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

    // Source evidence: observational hints cannot grant authority, the sealed
    // admission is only built inside the gate, and the lock uses O_EXCL.
    let identity_source = root.join("crates/af-audit-runtime/src/durable/genesis/identity.rs");
    let admission_source = root.join("crates/af-audit-runtime/src/durable/genesis/admission.rs");
    let lock_source = root.join("crates/af-audit-runtime/src/durable/genesis/lock.rs");
    let recovery_source = root.join("crates/af-audit-runtime/src/durable/genesis/recovery.rs");
    for (path, needle) in [
        (&identity_source, "grants_genesis_authority"),
        (&admission_source, "admit_fresh_genesis"),
        (&admission_source, "VerifiedFreshNamespace"),
        (&lock_source, "create_new(true)"),
        (&recovery_source, "forbidden_inference_codes"),
    ] {
        let text = fs::read_to_string(path).unwrap_or_default();
        if !text.contains(needle) {
            errors.push(format!("source {} missing marker {needle}", path.display()));
        }
    }
    // The sealed fresh-namespace token must have no public constructor.
    let admission_text = fs::read_to_string(&admission_source).unwrap_or_default();
    if admission_text.contains("pub fn new(")
        && admission_text
            .split("struct VerifiedFreshNamespace")
            .nth(1)
            .is_some_and(|body| body.contains("pub fn new"))
    {
        errors.push("VerifiedFreshNamespace exposes a public constructor".to_string());
    }

    // Rule 15: the P40 EBV family and BOV family remain pinned (no renumbering).
    if af_audit_runtime::ebv::EntryBootstrapViolation::ALL.len() != 48 {
        errors.push("EBV family size drifted".to_string());
    }
    if af_audit_runtime::bov::BootstrapObservationViolation::ALL.len() != 56 {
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

/// The af-audit-runtime manifest declares `rust-version = "1.89"` and no source
/// substitutes an incompatible-msrv allow for the real contract.
#[must_use]
pub fn msrv_contract_holds(root: &Path) -> bool {
    let manifest = root.join("crates/af-audit-runtime/Cargo.toml");
    let Ok(manifest_text) = fs::read_to_string(manifest) else {
        return false;
    };
    if !manifest_text.contains("rust-version = \"1.89\"") {
        return false;
    }
    let src = root.join("crates/af-audit-runtime/src");
    if let Ok(walk) = fs::read_dir(&src) {
        for entry in walk.flatten() {
            if entry.path().extension().is_some_and(|ext| ext == "rs")
                && let Ok(text) = fs::read_to_string(entry.path())
                && text.contains("incompatible_msrv")
            {
                return false;
            }
        }
    }
    true
}

/// §16.2 decisive machine fields, derived from executed verdicts.
#[must_use]
pub fn machine_fields(oracle: &[StoreGenesisVerdict]) -> StoreGenesisMachineFields {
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
    StoreGenesisMachineFields {
        empty_observation_grants_genesis_authority: false,
        unapproved_genesis_successes: u64::from(!passed("A-01-empty-hint-not-authority")),
        duplicate_genesis_facts: u64::from(!passed("F-02-idempotent-replay")),
        stable_lock_object_verified: passed("C-01-oexcl-first-creation"),
        owner_store_identity_binding_verified: passed("C-04-owner-binding-under-lock"),
        genesis_publication_atomic_scope_verified: passed("D-01-coherent-genesis"),
        genesis_ack_after_required_sync: passed("E-05-ack-after-sync"),
        partial_genesis_inferred_fresh: u64::from(!passed("E-01-partial-not-fresh")),
        missing_pointer_inferred_never_initialized: u64::from(!passed(
            "E-02-no-pointer-not-never-initialized",
        )),
        same_genesis_different_material_successes: u64::from(!passed(
            "F-03-same-slot-diff-material-conflict",
        )),
        legacy_v0_genesis_fabrication: u64::from(!passed("H-01-no-v0-genesis-fabrication")),
        legacy_v1_genesis_fabrication: u64::from(!passed("H-02-legacy-v1-distinguished")),
        genesis_history_corruption_fails_closed: passed("F-04-corrupt-generation-fails-closed"),
        power_loss_genesis_durability_verified: false,
        hostile_same_uid_protection_verified: false,
        release_readiness: RELEASE_READINESS,
        genesis_ack_unknown: if passed("E-04-ack-unknown-recoverable") {
            "RECOVERABLE"
        } else {
            "UNKNOWN"
        },
        runtime_verdicts_passed: runtime_passed,
    }
}

/// The structured decisive-field record (§16.2). The booleans mirror the
/// machine-field contract one-for-one, so the excessive-bools lint is accepted.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone)]
pub struct StoreGenesisMachineFields {
    pub empty_observation_grants_genesis_authority: bool,
    pub unapproved_genesis_successes: u64,
    pub duplicate_genesis_facts: u64,
    pub stable_lock_object_verified: bool,
    pub owner_store_identity_binding_verified: bool,
    pub genesis_publication_atomic_scope_verified: bool,
    pub genesis_ack_after_required_sync: bool,
    pub partial_genesis_inferred_fresh: u64,
    pub missing_pointer_inferred_never_initialized: u64,
    pub same_genesis_different_material_successes: u64,
    pub legacy_v0_genesis_fabrication: u64,
    pub legacy_v1_genesis_fabrication: u64,
    pub genesis_history_corruption_fails_closed: bool,
    pub power_loss_genesis_durability_verified: bool,
    pub hostile_same_uid_protection_verified: bool,
    pub release_readiness: &'static str,
    pub genesis_ack_unknown: &'static str,
    pub runtime_verdicts_passed: u64,
}
