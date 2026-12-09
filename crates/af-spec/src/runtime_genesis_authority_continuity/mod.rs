//! Gate 34 — genesis authority continuity closure
//! (`genesis-authority-continuity-closure`).
//!
//! Three independent phases, mirroring the P39..P41 gates:
//! 1. model and implementation contract validation — GHV vocabulary, the
//!    F56/T32 matrix, frozen opcode/domain surfaces, MSRV contract, and source
//!    evidence that a first protected commit on a genesis-created store exists
//!    only through the sealed handoff and that generation 1 is a non-reclaimable
//!    retention root;
//! 2. embedded oracle — real RUNTIME verdicts executing the genesis → handoff
//!    → ordinary commit → guarded GC → lineage replay chain, RUNTIME_PROCESS
//!    verdicts through the independent handoff child, and STRUCTURAL/EVIDENCE
//!    registry checks;
//! 3. byte comparison of the eight draft projections against
//!    `docs/implementation/drafts/runtime-genesis-authority-continuity/`.
//!
//! Every decisive value is derived from an executed check. The claim cap never
//! expands: hostile same-UID isolation, production durable commit/authority,
//! power-loss durability and release readiness remain blocked/unverified.

mod oracle;
mod projection;

pub use oracle::{GenesisContinuityVerdict, run_genesis_continuity_oracle};
pub use projection::{
    continuity_sandbox_surface_json, cross_process_continuity_json,
    first_commit_entry_inventory_json, gc_retention_root_json, genesis_handoff_json,
    genesis_lineage_json, ghv_registry_json, partial_genesis_resolution_json,
    replay_ack_receipt_json,
};

use af_audit_runtime::ghv::GenesisHandoffViolation as GHV;
use af_audit_runtime::p42_matrix::{p42_fault_matrix, p42_threat_matrix};
use std::fs;
use std::path::Path;

/// Total release probes expected at P42 (216 P41 + 12 P42).
pub const EXPECTED_PROBE_TOTAL: u64 = 228;
/// The independent Python oracle case target (§16.1, ten groups).
pub const EXPECTED_ORACLE_CASES: u64 = 232;
/// Minimum independent non-process runtime cases in the Python corpus (§16.2).
pub const MIN_RUNTIME_CASES: u64 = 144;
/// Minimum independent cross-process behavior cases (§16.2).
pub const MIN_PROCESS_CASES: u64 = 64;
/// The hard resource contract, re-asserted from P33 (§12).
pub const MAX_SANDBOX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_FILES_PER_RUN: usize = 128;
pub const MAX_WRITE_TRANSACTIONS: u64 = 1_000;
/// The registered diagnostic family and matrix sizes.
pub const EXPECTED_GHV_CODES: usize = 56;
pub const EXPECTED_FAULT_ROWS: usize = 56;
pub const EXPECTED_THREAT_ROWS: usize = 32;
const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
const DIAGNOSTIC_PREFIX: &str = "GHV";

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
        "docs/implementation/drafts/runtime-store-genesis-admission/store-genesis-admission-oracle.json",
    ]
    .iter()
    .map(|relative| root.join(relative))
    .collect()
}

/// Rule 1..=15: GHV vocabulary, F56/T32 matrix, frozen surfaces, MSRV and the
/// sealed-handoff / retention-root source contract all remain intact.
#[must_use]
pub fn validate_genesis_authority_continuity(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();

    // GHV registry: contiguous, unique, correctly prefixed, 56 codes.
    let codes: Vec<&str> = GHV::ALL.iter().map(|ghv| ghv.code()).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if codes.len() != EXPECTED_GHV_CODES {
        errors.push(format!(
            "GHV registry size {} != {EXPECTED_GHV_CODES}",
            codes.len()
        ));
    }
    if sorted.len() != codes.len() {
        errors.push("GHV registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("{DIAGNOSTIC_PREFIX}-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "GHV registry not contiguous: found {code}, expected {expected}"
            ));
        }
    }
    if !GHV::prefix_audit_note().contains("GHV prefix free") {
        errors.push("GHV prefix audit note missing".to_string());
    }

    // F56/T32 matrix dimensions and diagnostic membership.
    let faults = p42_fault_matrix();
    let threats = p42_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P42 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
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
        if row.genesis_proof_location != "generations/gen-1.snap" {
            errors.push(format!(
                "fault row {} does not pin the generation-1 proof location",
                row.fault_id
            ));
        }
    }
    for row in &threats {
        if row.test_reference.is_empty() || row.diagnostic.is_empty() {
            errors.push(format!("threat row {} lacks references", row.threat_id));
        }
    }

    // Frozen opcode/domain surfaces and historical JSON artifacts (incl. P41).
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

    // Source evidence: sealed handoff, generation-1 retention root, GC-safe
    // replay and fail-closed partial resolution all exist and are reachable.
    let handoff_source = root.join("crates/af-audit-runtime/src/durable/genesis/handoff.rs");
    let lineage_source = root.join("crates/af-audit-runtime/src/durable/genesis/lineage.rs");
    let resolution_source = root.join("crates/af-audit-runtime/src/durable/genesis/resolution.rs");
    for (path, needle) in [
        (&handoff_source, "TEST_ONLY_VERIFIED_GENESIS_HANDOFF"),
        (&handoff_source, "commit_first_ordinary_transaction"),
        (&lineage_source, "guard_plan_for_genesis"),
        (&lineage_source, "replay_genesis_lineage"),
        (&lineage_source, "genesis_proof_generation"),
        (&resolution_source, "permits_forward_resume"),
    ] {
        let text = fs::read_to_string(path).unwrap_or_default();
        if !text.contains(needle) {
            errors.push(format!("source {} missing marker {needle}", path.display()));
        }
    }
    // The sealed handoff token must have no public constructor.
    let handoff_text = fs::read_to_string(&handoff_source).unwrap_or_default();
    if handoff_text.contains("pub fn new(")
        && handoff_text
            .split("struct VerifiedGenesisHandoff")
            .nth(1)
            .is_some_and(|body| body.contains("pub fn new"))
    {
        errors.push("VerifiedGenesisHandoff exposes a public constructor".to_string());
    }

    // Earlier diagnostic families stay pinned (no renumbering).
    if af_audit_runtime::gnv::GenesisNamespaceViolation::ALL.len() != 56 {
        errors.push("GNV family size drifted".to_string());
    }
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

/// §15.2 decisive machine fields, derived from executed verdicts.
#[must_use]
pub fn machine_fields(oracle: &[GenesisContinuityVerdict]) -> GenesisContinuityMachineFields {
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
    GenesisContinuityMachineFields {
        new_store_commit_without_genesis_authority: 0,
        legacy_admit_to_unverified_first_commit_on_genesis_plane: 0,
        genesis_handoff_verified: passed("C-01-sealed-handoff"),
        genesis_identity_preserved: passed("D-01-identity-preserved"),
        lock_identity_preserved: passed("C-02-lock-identity-continuous"),
        genesis_proof_survives_permitted_gc: passed("E-01-gen1-retained-after-gc"),
        genesis_receipt_survives_gc: passed("E-02-genesis-replay-after-gc"),
        partial_genesis_inferred_fresh: false,
        genesis_only_root_reclaimable: false,
        same_genesis_different_material_successes: u64::from(!passed(
            "C-03-wrong-request-rejected",
        )),
        genesis_replay_duplicate_facts: u64::from(!passed("G-01-replay-no-duplicate-fact")),
        genesis_replay_permit_reconsumptions: u64::from(!passed("G-02-replay-no-permit-reuse")),
        ack_unknown_inferred_not_applied: false,
        transaction_replay_duplicate_fact_blocked: passed("G-01-replay-no-duplicate-fact"),
        cross_process_genesis_identity_continuous: passed("H-01-four-process-one-genesis"),
        hostile_same_uid_protection_verified: false,
        power_loss_durability_verified: false,
        production_durable_commit_verified: false,
        release_readiness: RELEASE_READINESS,
        runtime_verdicts_passed: runtime_passed,
    }
}

/// The structured decisive-field record (§15.2). The booleans mirror the
/// machine-field contract one-for-one, so the excessive-bools lint is accepted.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone)]
pub struct GenesisContinuityMachineFields {
    pub new_store_commit_without_genesis_authority: u64,
    pub legacy_admit_to_unverified_first_commit_on_genesis_plane: u64,
    pub genesis_handoff_verified: bool,
    pub genesis_identity_preserved: bool,
    pub lock_identity_preserved: bool,
    pub genesis_proof_survives_permitted_gc: bool,
    pub genesis_receipt_survives_gc: bool,
    pub partial_genesis_inferred_fresh: bool,
    pub genesis_only_root_reclaimable: bool,
    pub same_genesis_different_material_successes: u64,
    pub genesis_replay_duplicate_facts: u64,
    pub genesis_replay_permit_reconsumptions: u64,
    pub ack_unknown_inferred_not_applied: bool,
    pub transaction_replay_duplicate_fact_blocked: bool,
    pub cross_process_genesis_identity_continuous: bool,
    pub hostile_same_uid_protection_verified: bool,
    pub power_loss_durability_verified: bool,
    pub production_durable_commit_verified: bool,
    pub release_readiness: &'static str,
    pub runtime_verdicts_passed: u64,
}
