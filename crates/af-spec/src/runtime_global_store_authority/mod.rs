//! Gate 35 — global store authority closure
//! (`global-store-authority-closure`).
//!
//! Three phases:
//! 1. model/implementation validation — GAV vocabulary, the F56/T32 matrix,
//!    frozen opcode/domain surfaces, MSRV contract and source evidence that
//!    protected writes exist only through the sealed
//!    [`VerifiedLocalStoreAuthority`] and that the maintenance engine
//!    protects the generation-1 genesis root;
//! 2. embedded oracle — real RUNTIME verdicts over retired legacy entries,
//!    authority-gated commits, stale-head rejection, the retention root and
//!    cross-process child evidence;
//! 3. byte comparison of the eight draft projections against
//!    `docs/implementation/drafts/runtime-global-store-authority/`.

mod oracle;
mod projection;

pub use oracle::{GlobalAuthorityVerdict, run_global_authority_oracle};
pub use projection::{
    authority_lineage_enforcement_json, cross_process_authority_json, gav_registry_json,
    genesis_retention_boundary_json, global_reclamation_entry_json, legacy_commit_closure_json,
    release_readiness_json, write_entry_inventory_json,
};

use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use af_audit_runtime::p43_matrix::{p43_fault_matrix, p43_threat_matrix};
use std::fs;
use std::path::Path;

/// Release probes expected after P43 (228 P42 + 12 P43).
pub const EXPECTED_PROBE_TOTAL: u64 = 240;
/// Independent Python oracle case target (§15.1, ten groups).
pub const EXPECTED_ORACLE_CASES: u64 = 240;
/// Minimum independent non-process runtime cases (§15.2).
pub const MIN_RUNTIME_CASES: u64 = 152;
/// Minimum independent cross-process cases (§15.2).
pub const MIN_PROCESS_CASES: u64 = 64;
/// The hard resource contract, re-asserted from P33 (§11).
pub const MAX_SANDBOX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_FILES_PER_RUN: usize = 128;
pub const MAX_WRITE_TRANSACTIONS: u64 = 1_000;
/// Registered diagnostic family and matrix sizes.
pub const EXPECTED_GAV_CODES: usize = 56;
pub const EXPECTED_FAULT_ROWS: usize = 56;
pub const EXPECTED_THREAT_ROWS: usize = 32;
const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
const DIAGNOSTIC_PREFIX: &str = "GAV";

/// Frozen historical machine artifacts the gate must not mutate.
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
        "docs/implementation/drafts/runtime-genesis-authority-continuity/genesis-authority-continuity-oracle.json",
    ]
    .iter()
    .map(|relative| root.join(relative))
    .collect()
}

/// Model/implementation contract validation. Returns zero errors only when
/// every gate-35 invariant is satisfied from source-level evidence.
#[must_use]
pub fn validate_global_store_authority(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();

    // GAV registry: contiguous, unique, correctly prefixed, 56 codes.
    let codes: Vec<&str> = GAV::ALL.iter().map(|gav| gav.code()).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if codes.len() != EXPECTED_GAV_CODES {
        errors.push(format!(
            "GAV registry size {} != {EXPECTED_GAV_CODES}",
            codes.len()
        ));
    }
    if sorted.len() != codes.len() {
        errors.push("GAV registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("{DIAGNOSTIC_PREFIX}-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "GAV registry not contiguous: found {code}, expected {expected}"
            ));
        }
    }
    if !GAV::prefix_audit_note().contains("GAV prefix free") {
        errors.push("GAV prefix audit note missing".to_string());
    }

    // F56/T32 matrix dimensions and diagnostic membership.
    let faults = p43_fault_matrix();
    let threats = p43_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P43 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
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
        if row.actual_test.is_empty() || row.oracle_reference.is_empty() {
            errors.push(format!(
                "fault row {} lacks real test/oracle evidence",
                row.fault_id
            ));
        }
    }
    for row in &threats {
        if !known.contains(row.diagnostic) {
            errors.push(format!(
                "threat row {} carries unrecognized diagnostic {}",
                row.threat_id, row.diagnostic
            ));
        }
        if row.test_reference.is_empty() {
            errors.push(format!(
                "threat row {} lacks a test reference",
                row.threat_id
            ));
        }
    }

    // Frozen opcode/domain surface.
    if af_core::DigestDomain::ALL.len() != 14 {
        errors.push("digest domain count changed from 14".to_string());
    }
    if crate::opcodes::JOURNAL_EVENT_FAMILY.len() != 22 {
        errors.push("journal event family changed from 22".to_string());
    }
    if crate::opcodes::RUNTIME_COMMANDS.len() != 11 {
        errors.push("runtime command count changed from 11".to_string());
    }

    // MSRV and dependency contract.
    let runtime_manifest = root.join("crates/af-audit-runtime/Cargo.toml");
    let manifest = fs::read_to_string(&runtime_manifest).unwrap_or_default();
    if !manifest.contains("rust-version = \"1.89\"") {
        errors.push("af-audit-runtime MSRV 1.89 not declared".to_string());
    }
    if manifest.contains("\nserde =") {
        errors.push("af-audit-runtime gained a serde dependency".to_string());
    }

    // Source-level contract: the retired entries fail closed and the only
    // authority-accepting entry is commit_with_local_store_authority.
    let tx_store = root.join("crates/af-audit-runtime/src/durable/tx_store.rs");
    let tx_text = fs::read_to_string(&tx_store).unwrap_or_default();
    if !tx_text.contains("LegacyV1CommitEntryRequiresAuthority") {
        errors.push("V1 legacy entry does not emit GAV-001".to_string());
    }
    if !tx_text.contains("fn commit_with_local_store_authority") {
        errors.push("authority-gated commit entry missing".to_string());
    }
    let v0_store = root.join("crates/af-audit-runtime/src/durable/store.rs");
    let v0_text = fs::read_to_string(&v0_store).unwrap_or_default();
    if !v0_text.contains("LegacyV0CommitEntryRequiresAuthority") {
        errors.push("V0 legacy entry does not emit GAV-002".to_string());
    }
    let maintenance = root.join("crates/af-audit-runtime/src/durable/reclamation.rs");
    let maintenance_text = fs::read_to_string(&maintenance).unwrap_or_default();
    if !maintenance_text.contains("genesis_proof_generation()") {
        errors.push("maintenance engine does not protect the genesis root".to_string());
    }

    // Frozen historical machine artifacts must remain present and unchanged
    // in shape (existence is asserted; byte equality is owned by the
    // historical-corpus MD5 checks in the acceptance driver).
    for path in frozen_surface_paths(root) {
        if !path.exists() {
            errors.push(format!("frozen surface missing: {}", path.display()));
        }
    }

    errors
}

/// Gate-35 release readiness remains blocked.
#[must_use]
pub fn release_readiness() -> &'static str {
    RELEASE_READINESS
}
