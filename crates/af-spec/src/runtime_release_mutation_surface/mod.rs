//! Gate 36 — release mutation surface closure
//! (`release-mutation-surface-closure`).
//!
//! Three phases:
//! 1. model/implementation validation — MSV vocabulary, the F56/T32 matrix,
//!    source-level evidence that no release-reachable persistent writer is
//!    unclassified, the historical fixture constructors live only in the
//!    unpublishable testkit, the frozen opcode/domain surfaces and MSRV
//!    contract hold, and cleanup protects the generation-1 proof and current
//!    head on V1 genesis-lineage stores;
//! 2. embedded oracle — real RUNTIME verdicts over fixture isolation,
//!    cleanup boundaries, provenance classification and the authority-gated
//!    commit path, plus RUNTIME_PROCESS verdicts driven by the independent
//!    p42 supervisor child;
//! 3. byte comparison of the eight draft projections against
//!    `docs/implementation/drafts/runtime-release-mutation-surface/`.

mod oracle;
mod projection;

pub use oracle::{ReleaseMutationVerdict, run_release_mutation_oracle};
pub use projection::{
    cross_process_mutation_json, fixture_compilation_boundary_json,
    genesis_publication_authority_json, maintenance_cleanup_boundary_json,
    protected_commit_authority_json, release_entry_inventory_json, release_readiness_json,
    store_provenance_json,
};

use af_audit_runtime::msv::MutationSurfaceViolation as MSV;
use af_audit_runtime::p44_matrix::{p44_fault_matrix, p44_threat_matrix};
use std::fs;
use std::path::Path;

/// Release probes expected after P44 (240 P43 + 12 P44).
pub const EXPECTED_PROBE_TOTAL: u64 = 264;
/// Independent Python oracle case target (§15.1, ten groups).
pub const EXPECTED_ORACLE_CASES: u64 = 248;
/// Minimum independent non-process runtime cases (§15.2).
pub const MIN_RUNTIME_CASES: u64 = 160;
/// Minimum independent cross-process cases (§15.2).
pub const MIN_PROCESS_CASES: u64 = 64;
/// Registered diagnostic family and matrix sizes.
pub const EXPECTED_MSV_CODES: usize = 56;
pub const EXPECTED_FAULT_ROWS: usize = 56;
pub const EXPECTED_THREAT_ROWS: usize = 32;
const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
const DIAGNOSTIC_PREFIX: &str = "MSV";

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
        "docs/implementation/drafts/runtime-global-store-authority/global-store-authority-oracle.json",
    ]
    .iter()
    .map(|relative| root.join(relative))
    .collect()
}

/// Model/implementation contract validation. Returns zero errors only when
/// every gate-36 invariant is satisfied from source-level evidence.
#[must_use]
pub fn validate_release_mutation_surface(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();

    // MSV registry: contiguous, unique, correctly prefixed, 56 codes.
    let codes: Vec<&str> = MSV::ALL.iter().map(|msv| msv.code()).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if codes.len() != EXPECTED_MSV_CODES {
        errors.push(format!(
            "MSV registry size {} != {EXPECTED_MSV_CODES}",
            codes.len()
        ));
    }
    if sorted.len() != codes.len() {
        errors.push("MSV registry contains duplicate codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("{DIAGNOSTIC_PREFIX}-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "MSV registry not contiguous: found {code}, expected {expected}"
            ));
        }
    }
    if !MSV::prefix_audit_note().contains("MSV prefix free") {
        errors.push("MSV prefix audit note missing".to_string());
    }

    // F56/T32 matrix dimensions, diagnostic membership and evidence channels.
    let faults = p44_fault_matrix();
    let threats = p44_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P44 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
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
        if row.runtime_test.is_empty() && row.compile_test.is_empty() {
            errors.push(format!(
                "fault row {} lacks every evidence channel",
                row.fault_id
            ));
        }
        if row.authority_class.is_empty() || row.mutation_entry.is_empty() {
            errors.push(format!(
                "fault row {} is not authority-classified",
                row.fault_id
            ));
        }
        // P45 EA-01: reject non-canonical authority classes so a matrix label
        // can never again contradict a hardcoded CLOSED disposition.
        let canonical = [
            "AUTHORIZED_GENESIS",
            "AUTHORIZED_PROTECTED_COMMIT",
            "AUTHORIZED_MAINTENANCE",
            "AUTHORIZED_OWNED_CLEANUP",
            "NON_MUTATING_OBSERVATION",
            "TEST_ONLY_NON_RELEASE",
        ];
        if !canonical.contains(&row.authority_class) {
            errors.push(format!(
                "fault row {} carries non-canonical authority class {}",
                row.fault_id, row.authority_class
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

    // Fixture isolation: the release library defines no fixture writer and
    // never references the testkit; the testkit is unpublishable and stays a
    // dev-dependency of the runtime and a plain (non-reexported) dependency
    // of the verification harness only.
    let durable_dir = root.join("crates/af-audit-runtime/src/durable");
    let mut durable_sources = Vec::new();
    collect_rs(&durable_dir, &mut durable_sources);
    for source in &durable_sources {
        let text = fs::read_to_string(source).unwrap_or_default();
        if text.contains("fn publish_historical_v0_fixture")
            || text.contains("fn publish_historical_v1_fixture")
        {
            errors.push(format!(
                "release source {} still defines a fixture writer",
                source.display()
            ));
        }
        if text.contains("af_audit_runtime_testkit") {
            errors.push(format!(
                "release source {} references the testkit",
                source.display()
            ));
        }
    }
    let testkit_manifest = root.join("crates/af-audit-runtime-testkit/Cargo.toml");
    let testkit_text = fs::read_to_string(&testkit_manifest).unwrap_or_default();
    if !testkit_text.contains("publish = false") {
        errors.push("testkit crate must stay publish = false".to_string());
    }
    let runtime_manifest = root.join("crates/af-audit-runtime/Cargo.toml");
    let runtime_manifest_text = fs::read_to_string(&runtime_manifest).unwrap_or_default();
    if let Some(dev_section) = runtime_manifest_text.split("[dev-dependencies]").nth(1) {
        if !dev_section.contains("af-audit-runtime-testkit") {
            errors.push("runtime dev-dependencies must name the testkit".to_string());
        }
    } else {
        errors.push("runtime manifest has no dev-dependencies section".to_string());
    }
    if let Some(release_section) = runtime_manifest_text
        .split("[dependencies]")
        .nth(1)
        .and_then(|section| section.split('[').next())
        && release_section.contains("af-audit-runtime-testkit")
    {
        errors.push("runtime release dependencies must not name the testkit".to_string());
    }

    // Pure legacy frame encoders carry no filesystem API (only owned bytes).
    let legacy_format = root.join("crates/af-audit-runtime/src/durable/legacy_format.rs");
    let legacy_text = fs::read_to_string(&legacy_format).unwrap_or_default();
    if !legacy_text.contains("pub fn encode_historical_v0_frame")
        || !legacy_text.contains("pub fn encode_historical_v1_frame")
    {
        errors.push("pure legacy frame encoders missing".to_string());
    }
    for forbidden in ["fs::write", "fs::create_dir", "fs::rename", "remove_file"] {
        if legacy_text.contains(forbidden) {
            errors.push(format!("legacy_format must not perform {forbidden}"));
        }
    }

    // Cleanup boundary: P45 replaces the P44 magic-only lineage check with
    // the full provenance classifier plus identity revalidation, while V1
    // stores still retain gen-1 and the pointer head.
    let store_source = root.join("crates/af-audit-runtime/src/durable/store.rs");
    let store_text = fs::read_to_string(&store_source).unwrap_or_default();
    if !store_text.contains("classify_store_provenance")
        || !store_text.contains("VerifiedGenesisV1Store")
        || !store_text.contains("revalidate_candidate")
    {
        errors.push("safe_cleanup provenance/retention boundary missing".to_string());
    }
    let crash_cleanup = root.join("crates/af-audit-runtime/src/durable/crash/cleanup.rs");
    let crash_text = fs::read_to_string(&crash_cleanup).unwrap_or_default();
    if !crash_text.contains("is_symlink") {
        errors.push("crash cleanup symlink fail-closed check missing".to_string());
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
    if !runtime_manifest_text.contains("rust-version = \"1.89\"") {
        errors.push("af-audit-runtime MSRV 1.89 not declared".to_string());
    }
    if runtime_manifest_text.contains("\nserde =") {
        errors.push("af-audit-runtime gained a serde dependency".to_string());
    }

    // Frozen historical machine artifacts remain present.
    for path in frozen_surface_paths(root) {
        if !path.exists() {
            errors.push(format!("frozen surface missing: {}", path.display()));
        }
    }

    errors
}

/// Gate-36 release readiness remains blocked.
#[must_use]
pub fn release_readiness() -> &'static str {
    RELEASE_READINESS
}

fn collect_rs(root: &Path, found: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}
