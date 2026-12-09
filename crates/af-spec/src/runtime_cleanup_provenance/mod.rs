//! Gate 37 — cleanup provenance closure (`cleanup-provenance-closure`).
//!
//! Three phases, mirroring the P44 gate-36 contract:
//! 1. model validation — CPV registry and P45 matrix dimensions, a real
//!    source-scanned production mutation entry registry with canonical
//!    authority classes and no unclassified entries, fail-closed cleanup
//!    classification and unlink-time identity revalidation evidence, the
//!    testkit build-graph boundary, the run-level process observation
//!    ledger, historical projection accounting and the frozen surfaces;
//! 2. embedded oracle — real RUNTIME verdicts over provenance classification
//!    and cleanup fail-closed paths plus RUNTIME_PROCESS verdicts driven by
//!    the independent `p45-cleanup-child`;
//! 3. byte comparison of the eight draft projections against
//!    `docs/implementation/drafts/runtime-cleanup-provenance/`.
//!
//! The decisive rule (AF-PHASE-P45 §14.2): a `CLOSED` disposition is
//! impossible while any entry is unclassified, and every decisive field is
//! derived from scanned source or an emitted artifact — never a constant
//! that contradicts another field (the P44 EA-01 defect).

mod oracle;
mod projection;

pub use oracle::{CleanupProvenanceVerdict, run_cleanup_provenance_oracle};
pub use projection::{
    cleanup_authority_json, evidence_compatibility_json, legacy_genesis_boundary_json,
    mutation_inventory_accounting_json, process_observation_ledger_json, release_readiness_json,
    store_provenance_classification_json, testkit_dependency_graph_json, unlink_revalidation_json,
};

use af_audit_runtime::cpv::CleanupProvenanceViolation as CPV;
use af_audit_runtime::p45_matrix::{p45_fault_matrix, p45_threat_matrix};
use std::fs;
use std::path::Path;

/// Independent Python oracle case target (§15.1, ten groups).
pub const EXPECTED_ORACLE_CASES: u64 = 256;
/// Release probes expected after P45 (252 P44 + 12 P45).
pub const EXPECTED_PROBE_TOTAL: u64 = 264;
/// Registered diagnostic family and matrix sizes.
pub const EXPECTED_CPV_CODES: usize = 56;
pub const EXPECTED_FAULT_ROWS: usize = 56;
pub const EXPECTED_THREAT_ROWS: usize = 32;
const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
const DIAGNOSTIC_PREFIX: &str = "CPV";

/// Canonical authority classes (same vocabulary as gate 36).
const CANONICAL_CLASSES: [&str; 6] = [
    "AUTHORIZED_GENESIS",
    "AUTHORIZED_PROTECTED_COMMIT",
    "AUTHORIZED_MAINTENANCE",
    "AUTHORIZED_OWNED_CLEANUP",
    "NON_MUTATING_OBSERVATION",
    "TEST_ONLY_NON_RELEASE",
];

/// Filesystem mutation tokens scanned in production durable sources. The
/// `fs::symlink(` form deliberately excludes `fs::symlink_metadata`, which is
/// an observation, not a mutation.
const MUTATION_TOKENS: [&str; 12] = [
    "fs::write(",
    "File::create",
    "OpenOptions",
    "fs::rename",
    ".rename(",
    "fs::copy",
    "hard_link",
    "fs::symlink(",
    "remove_file",
    "remove_dir",
    "set_len",
    "set_permissions",
];

/// The explicit production mutation entry registry: every durable source
/// file containing a non-test mutation token must be registered here with a
/// canonical authority class. The scanner fails on both unregistered token
/// sites and stale registry entries with no production token.
const MUTATION_REGISTRY: [(&str, &str); 12] = [
    ("store.rs", "AUTHORIZED_PROTECTED_COMMIT"),
    ("tx_store.rs", "AUTHORIZED_PROTECTED_COMMIT"),
    ("genesis/lock.rs", "AUTHORIZED_GENESIS"),
    ("genesis/publication.rs", "AUTHORIZED_GENESIS"),
    ("reclamation.rs", "AUTHORIZED_MAINTENANCE"),
    ("crash/cleanup.rs", "AUTHORIZED_OWNED_CLEANUP"),
    ("crash/writer.rs", "AUTHORIZED_OWNED_CLEANUP"),
    ("crash/store.rs", "AUTHORIZED_PROTECTED_COMMIT"),
    ("crash/inventory.rs", "NON_MUTATING_OBSERVATION"),
    ("bootstrap.rs", "NON_MUTATING_OBSERVATION"),
    ("quiescence.rs", "NON_MUTATING_OBSERVATION"),
    // P46: advisory flock/identity only; never creates, writes or unlinks.
    ("exclusion.rs", "NON_MUTATING_OBSERVATION"),
];

/// Counts mutation tokens outside the test module. Every durable source in
/// this crate places its single `#[cfg(test)]` module last with no
/// production items following it, so once the attribute is seen all
/// subsequent lines are test code and never inflate the production inventory.
fn production_token_count(source: &str) -> usize {
    let mut count = 0;
    let mut in_test = false;
    for line in source.lines() {
        if line.trim_start().starts_with("#[cfg(test)]") {
            in_test = true;
        }
        if !in_test && MUTATION_TOKENS.iter().any(|token| line.contains(token)) {
            count += 1;
        }
    }
    count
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

/// One scanned production mutation entry, exposed for the projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutationEntryFact {
    pub relative_path: String,
    pub authority_class: String,
    pub production_token_sites: usize,
}

/// Scans the durable source tree and reconciles it against the explicit
/// registry. Returns the classified entries and the unclassified count.
#[must_use]
pub fn scan_mutation_entries(root: &Path) -> (Vec<MutationEntryFact>, usize) {
    let durable_root = root.join("crates/af-audit-runtime/src/durable");
    let mut sources = Vec::new();
    collect_rs(&durable_root, &mut sources);
    let mut entries = Vec::new();
    let mut unclassified = 0usize;
    for (relative, class) in MUTATION_REGISTRY {
        let path = durable_root.join(relative);
        let text = fs::read_to_string(&path).unwrap_or_default();
        let sites = production_token_count(&text);
        entries.push(MutationEntryFact {
            relative_path: relative.to_string(),
            authority_class: class.to_string(),
            production_token_sites: sites,
        });
    }
    let registered: std::collections::BTreeSet<&str> =
        MUTATION_REGISTRY.iter().map(|(path, _)| *path).collect();
    for source in &sources {
        let relative = source
            .strip_prefix(&durable_root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let text = fs::read_to_string(source).unwrap_or_default();
        if production_token_count(&text) > 0 && !registered.contains(relative.as_str()) {
            unclassified += 1;
            entries.push(MutationEntryFact {
                relative_path: relative,
                authority_class: "UNCLASSIFIED".to_string(),
                production_token_sites: production_token_count(&text),
            });
        }
    }
    entries.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    (entries, unclassified)
}

/// Reads and structurally validates the run-level process observation
/// ledger produced by the p45 cross-process suite.
pub fn validate_process_ledger(root: &Path) -> Result<serde_json::Value, String> {
    let path = root.join("docs/implementation/evidence/p45-logs/process-observation-ledger.json");
    let text = fs::read_to_string(&path).map_err(|_| {
        "process observation ledger missing (run the p45 cross-process suite with P45_LEDGER_OUT)"
            .to_string()
    })?;
    let ledger: serde_json::Value =
        serde_json::from_str(&text).map_err(|err| format!("ledger parse failure: {err}"))?;
    let records = ledger
        .get("records")
        .and_then(|value| value.as_array())
        .ok_or("ledger has no records array")?;
    if records.len() < 6 {
        return Err(format!(
            "ledger carries only {} records, need >= 6",
            records.len()
        ));
    }
    let required = [
        "case_id",
        "scenario_id",
        "run_id",
        "child_identity",
        "operation",
        "input_digest",
        "store_identity",
        "lock_identity",
        "target_file_identity",
        "parent_directory_identity",
        "pointer_before",
        "pointer_after",
        "expected",
        "actual",
        "exit_status",
        "evidence_level",
        "cleanup_status",
    ];
    let mut run_ids = std::collections::BTreeSet::new();
    let mut scenarios = std::collections::BTreeSet::new();
    let mut inputs = std::collections::BTreeSet::new();
    for record in records {
        for field in required {
            if record.get(field).is_none_or(serde_json::Value::is_null) {
                return Err(format!("ledger record missing field {field}"));
            }
        }
        run_ids.insert(record["run_id"].as_str().unwrap_or_default().to_string());
        scenarios.insert(
            record["scenario_id"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        );
        inputs.insert(
            record["input_digest"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        );
    }
    if run_ids.len() != records.len() {
        return Err("ledger run_ids are not unique: binary-name counting would overclaim".into());
    }
    if run_ids.len() != scenarios.len() || run_ids.len() != inputs.len() {
        return Err("ledger scenarios/inputs do not match independent run count".into());
    }
    Ok(ledger)
}

/// Model/implementation contract validation. Zero errors only when every
/// gate-37 invariant holds from source-level or artifact-level evidence.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn validate_cleanup_provenance(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();

    // 1. CPV registry: contiguous, unique, correctly prefixed, 56 codes.
    let codes: Vec<&str> = CPV::ALL.iter().map(|cpv| cpv.code()).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if codes.len() != EXPECTED_CPV_CODES || sorted.len() != codes.len() {
        errors.push("CPV registry must be 56 unique codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("{DIAGNOSTIC_PREFIX}-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "CPV registry not contiguous: found {code}, expected {expected}"
            ));
        }
    }
    if !CPV::prefix_audit_note().contains("CPV prefix free") {
        errors.push("CPV prefix audit note missing".to_string());
    }

    // 2. F56/T32 matrix dimensions, diagnostics and evidence channels.
    let faults = p45_fault_matrix();
    let threats = p45_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P45 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
            faults.len(),
            threats.len()
        ));
    }
    let known: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
    let canonical: std::collections::BTreeSet<&str> = CANONICAL_CLASSES.into_iter().collect();
    for row in &faults {
        if !known.contains(row.expected_diagnostic) {
            errors.push(format!(
                "fault row {} carries unrecognized diagnostic {}",
                row.fault_id, row.expected_diagnostic
            ));
        }
        if row.actual_test.is_empty() {
            errors.push(format!(
                "fault row {} lacks an evidence channel",
                row.fault_id
            ));
        }
        if !canonical.contains(row.authority_class) {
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
    }

    // 3. Real source-scanned mutation entry registry (EA-01 closure).
    let (entries, unclassified) = scan_mutation_entries(root);
    if unclassified != 0 {
        errors.push(format!(
            "{unclassified} production mutation source files are not authority-classified"
        ));
    }
    for entry in &entries {
        if entry.authority_class == "UNCLASSIFIED" {
            errors.push(format!(
                "unclassified entry remains: {}",
                entry.relative_path
            ));
        }
        if entry.production_token_sites == 0 && entry.authority_class != "UNCLASSIFIED" {
            errors.push(format!(
                "stale registry entry with no production token: {}",
                entry.relative_path
            ));
        }
    }

    // 4. Fail-closed cleanup classification and identity revalidation in source.
    let store_source = root.join("crates/af-audit-runtime/src/durable/store.rs");
    let store_text = fs::read_to_string(&store_source).unwrap_or_default();
    for required in [
        "classify_store_provenance",
        "CleanupProvenanceEntry",
        "revalidate_candidate",
        "HardlinkAliasDetectedRejected",
        "ParentDirectoryInodeChangedRejected",
    ] {
        if !store_text.contains(required) {
            errors.push(format!(
                "safe_cleanup source missing required token {required}"
            ));
        }
    }
    let provenance_source =
        fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/provenance.rs"))
            .unwrap_or_default();
    for required in [
        "UnknownProvenance",
        "CorruptedProtectedStore",
        "PartialGenesisStore",
        "ConflictingStoreIdentity",
        "cleanup_authorized",
        "is_v0_snapshot",
        "is_v1_snapshot",
    ] {
        if !provenance_source.contains(required) {
            errors.push(format!("provenance classifier missing {required}"));
        }
    }
    let identity_source =
        fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/identity.rs"))
            .unwrap_or_default();
    if !identity_source.contains("symlink_metadata")
        || !identity_source.contains("MetadataExt")
        || !identity_source.contains("TargetInodeChangedRejected")
    {
        errors.push("identity module lacks lstat/inode revalidation evidence".to_string());
    }
    let reclamation_source =
        fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/reclamation.rs"))
            .unwrap_or_default();
    if !reclamation_source.contains("planned_identities")
        || !reclamation_source.contains("revalidate_candidate")
    {
        errors.push("maintenance engine lacks plan-time identity revalidation".to_string());
    }

    // 5. Testkit build-graph boundary (EA-04).
    let runtime_manifest =
        fs::read_to_string(root.join("crates/af-audit-runtime/Cargo.toml")).unwrap_or_default();
    if let Some(dev_section) = runtime_manifest_text_split(&runtime_manifest) {
        if !dev_section.contains("af-audit-runtime-testkit") {
            errors.push("runtime dev-dependencies must name the testkit".to_string());
        }
    } else {
        errors.push("runtime manifest has no dev-dependencies section".to_string());
    }
    if let Some(release_section) = runtime_manifest
        .split("[dependencies]")
        .nth(1)
        .and_then(|section| section.split('[').next())
        && release_section.contains("af-audit-runtime-testkit")
    {
        errors.push("runtime release dependencies must not name the testkit".to_string());
    }
    let testkit_manifest =
        fs::read_to_string(root.join("crates/af-audit-runtime-testkit/Cargo.toml"))
            .unwrap_or_default();
    if !testkit_manifest.contains("publish = false") {
        errors.push("testkit must stay publish = false".to_string());
    }
    let durable_dir = root.join("crates/af-audit-runtime/src/durable");
    let mut durable_sources = Vec::new();
    collect_rs(&durable_dir, &mut durable_sources);
    for source in &durable_sources {
        let text = fs::read_to_string(source).unwrap_or_default();
        if text.contains("af_audit_runtime_testkit") {
            errors.push(format!(
                "release source {} references the testkit",
                source.display()
            ));
        }
    }

    // 6. Run-level process observation ledger (EA-03 closure).
    if let Err(err) = validate_process_ledger(root) {
        errors.push(format!("process ledger: {err}"));
    }

    // 7. Historical projection accounting (EA-02 closure).
    let history = root.join(
        "docs/implementation/evidence/p45-projection-history/runtime-global-store-authority/legacy-commit-closure.p43-generation.json",
    );
    if !history.is_file() {
        errors.push("P43 gate-35 projection generation not preserved".to_string());
    }
    let reconciliation =
        root.join("docs/implementation/P45-HISTORICAL-PROJECTION-RECONCILIATION.md");
    if !reconciliation.is_file() {
        errors.push("historical projection reconciliation document missing".to_string());
    }

    // 8. Frozen opcode/domain surface and MSRV.
    if af_core::DigestDomain::ALL.len() != 14 {
        errors.push("digest domain count changed from 14".to_string());
    }
    if crate::opcodes::JOURNAL_EVENT_FAMILY.len() != 22 {
        errors.push("journal event family changed from 22".to_string());
    }
    if crate::opcodes::RUNTIME_COMMANDS.len() != 11 {
        errors.push("runtime command count changed from 11".to_string());
    }
    if !runtime_manifest.contains("rust-version = \"1.89\"") {
        errors.push("af-audit-runtime MSRV 1.89 not declared".to_string());
    }
    if runtime_manifest.contains("\nserde =") {
        errors.push("af-audit-runtime gained a serde dependency".to_string());
    }

    // 9. Governance non-claims stay honest.
    if CPV::HostileSameUidProtectionUnverified.code() != "CPV-054"
        || CPV::ProductionAuthorityOverclaimBlocked.code() != "CPV-055"
        || CPV::PowerLossDurabilityOverclaimBlocked.code() != "CPV-056"
    {
        errors.push("CPV governance non-claim codes drifted".to_string());
    }

    errors
}

fn runtime_manifest_text_split(manifest: &str) -> Option<&str> {
    manifest.split("[dev-dependencies]").nth(1)
}

/// Gate-37 release readiness remains blocked.
#[must_use]
pub fn release_readiness() -> &'static str {
    RELEASE_READINESS
}
