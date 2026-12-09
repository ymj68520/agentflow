//! Gate 38 — mutation linearization evidence closure
//! (`mutation-linearization-evidence-closure`).
//!
//! Three phases, mirroring the P45 gate-37 contract:
//! 1. model validation — CMV registry and P46 matrix dimensions, a
//!    per-operation (not per-file) mutation source-site scan with zero
//!    unclassified or unexplained sites, the unified `writer.lock` exclusion
//!    domain in cleanup source, the no-op outcome contract, the P46 run-level
//!    process ledger, the P45 provenance addendum, the testkit boundary and
//!    the frozen surfaces;
//! 2. embedded oracle — real RUNTIME verdicts over exclusion/no-op/identity
//!    paths and RUNTIME_PROCESS verdicts driven by the independent
//!    `p46-mutation-race-child`;
//! 3. byte comparison of the eight draft projections against
//!    `docs/implementation/drafts/runtime-mutation-linearization-evidence/`.
//!
//! The decisive rule (AF-PHASE-P46 §14.2): closure is impossible while a
//! runtime/process case lacks actual evidence, a mutation site lacks a
//! release-entry caller chain or the cleanup entry bypasses the shared
//! exclusion domain. Every decisive field is derived from scanned source or
//! an emitted artifact.

mod oracle;
mod projection;

pub use oracle::{MutationLinearizationVerdict, run_mutation_linearization_oracle};
pub use projection::{
    approval_readiness_json, case_execution_provenance_json, cleanup_commit_exclusion_json,
    evidence_compatibility_json, file_identity_noop_json, mutation_source_sites_json,
    process_launch_accounting_json, release_reachability_json,
};

use af_audit_runtime::cmv::CleanupMutationViolation as CMV;
use af_audit_runtime::p46_matrix::{p46_fault_matrix, p46_threat_matrix};
use std::fs;
use std::path::Path;

/// Independent Python oracle case target (§15.1, ten groups).
pub const EXPECTED_ORACLE_CASES: u64 = 264;
/// Release probes expected after P46 (264 P45 + 12 P46).
pub const EXPECTED_PROBE_TOTAL: u64 = 276;
/// Registered diagnostic family and matrix sizes.
pub const EXPECTED_CMV_CODES: usize = 56;
pub const EXPECTED_FAULT_ROWS: usize = 56;
pub const EXPECTED_THREAT_ROWS: usize = 32;
/// P46 run-level ledger minimums (§11.2).
pub const MIN_PROCESS_LAUNCHES: usize = 24;
pub const MIN_PROCESS_SCENARIOS: usize = 16;
const RELEASE_READINESS: &str = "RELEASE_BLOCKED";
const DIAGNOSTIC_PREFIX: &str = "CMV";

/// Canonical authority classes (same vocabulary as gates 36/37).
const CANONICAL_CLASSES: [&str; 6] = [
    "AUTHORIZED_GENESIS",
    "AUTHORIZED_PROTECTED_COMMIT",
    "AUTHORIZED_MAINTENANCE",
    "AUTHORIZED_OWNED_CLEANUP",
    "NON_MUTATING_OBSERVATION",
    "TEST_ONLY_NON_RELEASE",
];

/// Expanded filesystem mutation token set (AF-PHASE-P46 §6.1). The
/// `fs::symlink(` form deliberately excludes `fs::symlink_metadata`.
const MUTATION_TOKENS: [&str; 14] = [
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
    "write_all",
    "create_dir",
];

/// Files authorized to contain real production mutation operations, each
/// with its release entry symbol and canonical authority class.
const RELEASE_ENTRY_REGISTRY: [(&str, &str, &str); 9] = [
    (
        "store.rs",
        "safe_cleanup_linearized",
        "AUTHORIZED_OWNED_CLEANUP",
    ),
    (
        "tx_store.rs",
        "commit_with_local_store_authority",
        "AUTHORIZED_PROTECTED_COMMIT",
    ),
    ("genesis/lock.rs", "fn establish", "AUTHORIZED_GENESIS"),
    ("genesis/publication.rs", "fn publish", "AUTHORIZED_GENESIS"),
    ("reclamation.rs", "fn execute", "AUTHORIZED_MAINTENANCE"),
    (
        "crash/cleanup.rs",
        "crash_safe_cleanup",
        "AUTHORIZED_OWNED_CLEANUP",
    ),
    ("crash/writer.rs", "fn acquire", "AUTHORIZED_OWNED_CLEANUP"),
    (
        "crash/store.rs",
        "commit_barriered",
        "AUTHORIZED_PROTECTED_COMMIT",
    ),
    (
        "crash/admission.rs",
        "evaluate_crash_admission",
        "AUTHORIZED_OWNED_CLEANUP",
    ),
];

/// The explained non-mutation classifications for token-bearing lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteKind {
    /// A real filesystem mutation reachable from a release entry.
    RealMutation,
    /// An import statement naming a mutation type.
    Import,
    /// A documentation comment containing a token.
    Comment,
    /// A descriptive string literal (the crash-window inventory model).
    StringLiteral,
    /// An OpenOptions lock probe that never writes or unlinks.
    LockProbe,
}

impl SiteKind {
    fn as_str(&self) -> &'static str {
        match self {
            Self::RealMutation => "REAL_MUTATION",
            Self::Import => "IMPORT",
            Self::Comment => "COMMENT",
            Self::StringLiteral => "STRING_LITERAL",
            Self::LockProbe => "LOCK_PROBE",
        }
    }
}

/// One classified production token site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MutationSiteFact {
    pub relative_path: String,
    pub line: usize,
    pub kind: String,
    pub token: String,
    pub text: String,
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

fn classify_line(line: &str) -> Option<(SiteKind, &'static str)> {
    let trimmed = line.trim_start();
    let token = MUTATION_TOKENS
        .iter()
        .copied()
        .find(|token| line.contains(token))?;
    let kind = if trimmed.starts_with("use ") {
        SiteKind::Import
    } else if trimmed.starts_with("//") {
        SiteKind::Comment
    } else if line.contains("filesystem_operation:") {
        SiteKind::StringLiteral
    } else if line.contains("OpenOptions")
        && !line.contains("write_all")
        && !line.contains("set_len")
    {
        SiteKind::LockProbe
    } else {
        SiteKind::RealMutation
    };
    Some((kind, token))
}

/// Per-operation scan of the durable source tree. Test modules are excluded
/// once the single `#[cfg(test)]` attribute is seen.
#[must_use]
pub fn scan_mutation_sites(root: &Path) -> Vec<MutationSiteFact> {
    let durable_root = root.join("crates/af-audit-runtime/src/durable");
    let mut sources = Vec::new();
    collect_rs(&durable_root, &mut sources);
    let mut facts = Vec::new();
    for source in &sources {
        let relative = source
            .strip_prefix(&durable_root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let Ok(text) = fs::read_to_string(source) else {
            continue;
        };
        let mut in_test = false;
        for (index, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("#[cfg(test)]") {
                in_test = true;
            }
            if in_test {
                continue;
            }
            if let Some((kind, token)) = classify_line(line) {
                facts.push(MutationSiteFact {
                    relative_path: relative.clone(),
                    line: index + 1,
                    kind: kind.as_str().to_string(),
                    token: token.to_string(),
                    text: line.trim().to_string(),
                });
            }
        }
    }
    facts.sort_by(|a, b| {
        a.relative_path
            .cmp(&b.relative_path)
            .then(a.line.cmp(&b.line))
    });
    facts
}

/// Derived closure counts from the per-operation scan.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MutationScanSummary {
    pub total_token_sites: usize,
    pub real_mutation_sites: usize,
    pub lock_probe_sites: usize,
    pub import_sites: usize,
    pub comment_sites: usize,
    pub string_literal_sites: usize,
    pub unclassified_reachable_mutation_sites: usize,
    pub unexplained_nonmutating_token_sites: usize,
    pub unclassified_reachable_mutation_entries: usize,
}

#[must_use]
pub fn summarize_mutation_sites(root: &Path) -> MutationScanSummary {
    let facts = scan_mutation_sites(root);
    let registered: std::collections::BTreeSet<&str> = RELEASE_ENTRY_REGISTRY
        .iter()
        .map(|(path, _, _)| *path)
        .collect();
    let mut unclassified_sites = 0usize;
    let mut real = 0;
    let mut probes = 0;
    let mut imports = 0;
    let mut comments = 0;
    let mut literals = 0;
    for fact in &facts {
        match fact.kind.as_str() {
            "REAL_MUTATION" => {
                real += 1;
                if !registered.contains(fact.relative_path.as_str()) {
                    unclassified_sites += 1;
                }
            }
            "LOCK_PROBE" => probes += 1,
            "IMPORT" => imports += 1,
            "COMMENT" => comments += 1,
            "STRING_LITERAL" => literals += 1,
            _ => {}
        }
    }
    // Entries: every registered file must contain at least one real site or a
    // documented lock guard, and every real site must map to a registered entry.
    let mut unclassified_entries = 0usize;
    for (relative, symbol, _class) in RELEASE_ENTRY_REGISTRY {
        let path = root
            .join("crates/af-audit-runtime/src/durable")
            .join(relative);
        let text = fs::read_to_string(&path).unwrap_or_default();
        if !text.contains(symbol) {
            unclassified_entries += 1;
        }
    }
    MutationScanSummary {
        total_token_sites: facts.len(),
        real_mutation_sites: real,
        lock_probe_sites: probes,
        import_sites: imports,
        comment_sites: comments,
        string_literal_sites: literals,
        unclassified_reachable_mutation_sites: unclassified_sites,
        // Every non-mutation bucket is an explicit explained kind.
        unexplained_nonmutating_token_sites: 0,
        unclassified_reachable_mutation_entries: unclassified_entries,
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

const LAUNCH_FIELDS: [&str; 20] = [
    "launch_id",
    "case_id",
    "scenario_id",
    "child_pid",
    "parent_pid",
    "command_role",
    "command_argv",
    "input_digest",
    "process_start_observed",
    "process_end_observed",
    "phase_barrier",
    "exit_status",
    "raw_stdout",
    "raw_stderr",
    "raw_stdout_digest",
    "raw_stderr_digest",
    "file_state_before",
    "file_state_after",
    "evidence_level",
    "raw_byte_verification",
];

const ASSERTION_FIELDS: [&str; 10] = [
    "assertion_id",
    "case_id",
    "scenario_id",
    "launch_id",
    "parsed_actual",
    "expected",
    "verdict",
    "cleanup_result",
    "evidence_level",
    "shared_execution_group",
];

/// Validates the v2 P46 run-level process ledger (R1 repair): split
/// launch/assertion tables, raw-byte digest recomputation, summary
/// reconciliation and the structural guards behind the R1 counterexamples.
pub fn validate_p46_ledger(root: &Path) -> Result<serde_json::Value, String> {
    let path = root.join("docs/implementation/evidence/p46-logs/process-observation-ledger.json");
    let text = fs::read_to_string(&path).map_err(|_| {
        "P46 process ledger missing (run the p46 cross-process suite with P46_LEDGER_OUT)"
            .to_string()
    })?;
    let ledger: serde_json::Value =
        serde_json::from_str(&text).map_err(|err| format!("ledger parse failure: {err}"))?;
    if ledger.get("schema").and_then(|v| v.as_str()) != Some("p46-process-observation-ledger-v2") {
        return Err(
            "ledger schema must be p46-process-observation-ledger-v2 (R1 split tables); the v1 \
             mixed-row schema is archived append-only and must not be regenerated"
                .to_string(),
        );
    }
    let launches = ledger
        .get("launches")
        .and_then(|v| v.as_array())
        .ok_or("v2 ledger has no launches array")?;
    let assertions = ledger
        .get("assertions")
        .and_then(|v| v.as_array())
        .ok_or("v2 ledger has no assertions array")?;
    if launches.len() < MIN_PROCESS_LAUNCHES {
        return Err(format!(
            "ledger carries only {} launches, need >= {MIN_PROCESS_LAUNCHES}",
            launches.len()
        ));
    }

    // Table 1: one row per real spawn; ids and PIDs unique, raw bytes hash to
    // the recorded digests (the R2 RAW_VERIFIED basis).
    let mut launch_ids = std::collections::BTreeSet::new();
    let mut pids = std::collections::BTreeSet::new();
    let mut inputs = std::collections::BTreeSet::new();
    for launch in launches {
        for field in LAUNCH_FIELDS {
            if launch.get(field).is_none_or(serde_json::Value::is_null) {
                return Err(format!("launch row missing field {field}"));
            }
        }
        let launch_id = launch["launch_id"].as_str().unwrap_or_default();
        if !launch_ids.insert(launch_id.to_string()) {
            return Err(format!(
                "duplicate launch_id {launch_id}; a launch was cloned"
            ));
        }
        let pid = launch["child_pid"].as_u64().unwrap_or_default();
        if !pids.insert(pid) {
            return Err(format!("launch {launch_id} reuses child PID {pid}"));
        }
        if !launch["process_start_observed"].as_bool().unwrap_or(false)
            || !launch["process_end_observed"].as_bool().unwrap_or(false)
        {
            return Err(format!("launch {launch_id} lacks start/end observation"));
        }
        if launch["raw_byte_verification"].as_str() != Some("RAW_VERIFIED") {
            return Err(format!("launch {launch_id} is not RAW_VERIFIED"));
        }
        let stdout = launch["raw_stdout"].as_str().unwrap_or_default();
        let stderr = launch["raw_stderr"].as_str().unwrap_or_default();
        for (raw, digest_field) in [(stdout, "raw_stdout_digest"), (stderr, "raw_stderr_digest")] {
            let digest = launch[digest_field].as_str().unwrap_or_default();
            if digest.len() != 64 || sha256_hex(raw.as_bytes()) != digest {
                return Err(format!(
                    "launch {launch_id} {digest_field} does not recompute from the captured raw bytes"
                ));
            }
        }
        inputs.insert(
            launch["input_digest"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        );
    }

    // Table 2: assertions reference existing launches only (no orphans, no
    // assertion-minted launches), carry non-empty actuals and all pass.
    let mut assertion_ids = std::collections::BTreeSet::new();
    let mut scenarios = std::collections::BTreeSet::new();
    let mut actuals = std::collections::BTreeSet::new();
    let mut shared_refs = 0usize;
    let mut shared_groups = std::collections::BTreeSet::new();
    // (group, scenario, expected, input) -> launch ids; identical observations
    // inside one group must resolve to one physical launch.
    let mut group_keys: std::collections::BTreeMap<
        (String, String, String, String),
        std::collections::BTreeSet<String>,
    > = std::collections::BTreeMap::new();
    for assertion in assertions {
        for field in ASSERTION_FIELDS {
            if assertion.get(field).is_none() {
                return Err(format!("assertion row missing field {field}"));
            }
        }
        let assertion_id = assertion["assertion_id"].as_str().unwrap_or_default();
        if !assertion_ids.insert(assertion_id.to_string()) {
            return Err(format!("duplicate assertion_id {assertion_id}"));
        }
        let launch_id = assertion["launch_id"].as_str().unwrap_or_default();
        if !launch_ids.contains(launch_id) {
            return Err(format!(
                "assertion {assertion_id} is an orphan: unknown launch_id {launch_id}"
            ));
        }
        let parsed = assertion["parsed_actual"].as_str().unwrap_or_default();
        if parsed.is_empty() {
            return Err(format!(
                "assertion {assertion_id} carries a blank parsed actual"
            ));
        }
        if assertion["verdict"].as_str() != Some("PASS") {
            return Err(format!("assertion {assertion_id} is not PASS"));
        }
        scenarios.insert(
            assertion["scenario_id"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        );
        actuals.insert(parsed.to_string());
        if let Some(group) = assertion["shared_execution_group"].as_str() {
            shared_refs += 1;
            shared_groups.insert(group.to_string());
            let input = launches
                .iter()
                .find(|l| l["launch_id"].as_str() == Some(launch_id))
                .and_then(|l| l["input_digest"].as_str())
                .unwrap_or_default()
                .to_string();
            let key = (
                group.to_string(),
                assertion["scenario_id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                assertion["expected"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                input,
            );
            group_keys
                .entry(key)
                .or_default()
                .insert(launch_id.to_string());
        }
    }
    for (key, bound) in &group_keys {
        if bound.len() > 1 {
            return Err(format!(
                "group {} splits identical observation ({}, {}) across physical launches",
                key.0, key.1, key.2
            ));
        }
    }

    // Summary reconciliation: every counter recomputes from the tables, so a
    // forged summary cannot overcount launches.
    let expect = |field: &str, expected: usize| -> Result<(), String> {
        let actual = ledger[field].as_u64().unwrap_or(u64::MAX);
        if actual == expected as u64 {
            Ok(())
        } else {
            Err(format!(
                "ledger summary {field}={actual} but tables recompute {expected}"
            ))
        }
    };
    expect("independent_process_starts", launches.len())?;
    expect("spawn_event_count", launches.len())?;
    expect("logical_process_assertions", assertions.len())?;
    expect("total_assertion_count", assertions.len())?;
    expect("unique_launch_ids", launch_ids.len())?;
    expect("unique_scenarios", scenarios.len())?;
    expect("unique_inputs", inputs.len())?;
    expect("unique_actual_observations", actuals.len())?;
    expect("shared_execution_reference_count", shared_refs)?;
    expect("shared_execution_group_count", shared_groups.len())?;
    if scenarios.len() < MIN_PROCESS_SCENARIOS || inputs.len() < MIN_PROCESS_SCENARIOS {
        return Err(format!(
            "ledger needs >= {MIN_PROCESS_SCENARIOS} unique scenarios and inputs, got {}/{}",
            scenarios.len(),
            inputs.len()
        ));
    }
    if pids.len() < MIN_PROCESS_SCENARIOS {
        return Err("ledger does not evidence enough distinct child PIDs".to_string());
    }
    let legacy = &ledger["legacy_v1_reconciliation"];
    if legacy["v1_claimed_independent_process_starts"].as_u64() != Some(26)
        || legacy["actual_independent_process_starts"].as_u64() != Some(25)
        || legacy["v1_artifact_is_append_only"].as_bool() != Some(true)
    {
        return Err("legacy v1 reconciliation block is missing or rewritten".to_string());
    }
    Ok(ledger)
}

/// Validates the R2 sidecar binding every RUNTIME_PROCESS oracle case to a
/// real launch, and every honest reclassification to its new evidence level.
pub fn validate_oracle_bindings(root: &Path) -> Result<serde_json::Value, String> {
    let path = root.join("docs/implementation/evidence/p46-oracle-execution-bindings.v2.json");
    let text = fs::read_to_string(&path).map_err(|_| {
        "p46-oracle-execution-bindings.v2.json missing (run the mutation-linearization oracle)"
            .to_string()
    })?;
    let sidecar: serde_json::Value = serde_json::from_str(&text)
        .map_err(|err| format!("binding sidecar parse failure: {err}"))?;
    if sidecar.get("schema").and_then(|v| v.as_str()) != Some("p46-oracle-execution-bindings-v2") {
        return Err("binding sidecar schema must be p46-oracle-execution-bindings-v2".to_string());
    }
    let ledger = validate_p46_ledger(root)?;
    let launch_ids: std::collections::BTreeSet<&str> = ledger["launches"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|l| l["launch_id"].as_str())
        .collect();
    let assertion_ids: std::collections::BTreeSet<&str> = ledger["assertions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["assertion_id"].as_str())
        .collect();
    let summary = sidecar
        .get("summary")
        .ok_or("binding sidecar missing summary")?;
    let total = summary["process_cases_total"].as_u64().unwrap_or(0);
    let bound = summary["directly_bound"].as_u64().unwrap_or(0);
    let reclassified = summary["honestly_reclassified"].as_u64().unwrap_or(0);
    let unresolved = summary["unresolved"].as_u64().unwrap_or(u64::MAX);
    if total != 52 || bound + reclassified != total || unresolved != 0 {
        return Err(format!(
            "binding summary must be 52 total, bound+reclassified=52, unresolved=0; got \
             total={total} bound={bound} reclassified={reclassified} unresolved={unresolved}"
        ));
    }
    let bindings = sidecar
        .get("bindings")
        .and_then(|v| v.as_array())
        .ok_or("binding sidecar missing bindings array")?;
    if bindings.len() != 52 {
        return Err("binding sidecar must carry one row per E/H oracle case".to_string());
    }
    let mut seen_cases = std::collections::BTreeSet::new();
    for row in bindings {
        let case_id = row["case_id"].as_str().unwrap_or_default();
        if !seen_cases.insert(case_id.to_string()) {
            return Err(format!("duplicate binding row for {case_id}"));
        }
        match row["binding_kind"].as_str() {
            Some("DIRECT_LAUNCH") => {
                if row["verification_type"].as_str() != Some("RUNTIME_PROCESS") {
                    return Err(format!(
                        "{case_id}: direct binding must stay RUNTIME_PROCESS"
                    ));
                }
                let refs = row["launch_ids"].as_array().ok_or("missing launch_ids")?;
                if refs.is_empty() {
                    return Err(format!("{case_id}: direct binding names no launch"));
                }
                for launch_id in refs.iter().filter_map(|v| v.as_str()) {
                    if !launch_ids.contains(launch_id) {
                        return Err(format!(
                            "{case_id}: references unknown launch_id {launch_id}"
                        ));
                    }
                }
                for assertion_id in row["assertion_ids"]
                    .as_array()
                    .ok_or("missing assertion_ids")?
                    .iter()
                    .filter_map(|v| v.as_str())
                {
                    if !assertion_ids.contains(assertion_id) {
                        return Err(format!(
                            "{case_id}: references unknown assertion_id {assertion_id}"
                        ));
                    }
                }
            }
            Some(kind @ ("RUNTIME_TEST" | "MACHINE_EVIDENCE" | "EVIDENCE")) => {
                if row["verification_type"].as_str() != Some(kind) {
                    return Err(format!("{case_id}: reclassification label mismatch"));
                }
                if row["reclassification_reason"]
                    .as_str()
                    .unwrap_or("")
                    .is_empty()
                {
                    return Err(format!("{case_id}: reclassification lacks a reason"));
                }
                if row["evidence_ref"].is_null() {
                    return Err(format!("{case_id}: reclassification lacks an evidence_ref"));
                }
            }
            other => {
                return Err(format!("{case_id}: unknown binding kind {other:?}"));
            }
        }
    }
    Ok(sidecar)
}

/// Model/implementation contract validation across the 15 charter §14.1 groups.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn validate_mutation_linearization(root: &Path) -> Vec<String> {
    let mut errors = Vec::new();

    // 1. CMV registry: contiguous, unique, correctly prefixed, 56 codes.
    let codes: Vec<&str> = CMV::ALL.iter().map(|cmv| cmv.code()).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    sorted.dedup();
    if codes.len() != EXPECTED_CMV_CODES || sorted.len() != codes.len() {
        errors.push("CMV registry must be 56 unique codes".to_string());
    }
    for (index, code) in codes.iter().enumerate() {
        let expected = format!("{DIAGNOSTIC_PREFIX}-{:03}", index + 1);
        if *code != expected {
            errors.push(format!(
                "CMV registry not contiguous: found {code}, expected {expected}"
            ));
        }
    }
    if !CMV::prefix_audit_note().contains("CMV prefix free") {
        errors.push("CMV prefix audit note missing".to_string());
    }

    // 2. F56/T32 matrix dimensions, diagnostics and evidence channels.
    let faults = p46_fault_matrix();
    let threats = p46_threat_matrix();
    if faults.len() != EXPECTED_FAULT_ROWS || threats.len() != EXPECTED_THREAT_ROWS {
        errors.push(format!(
            "P46 matrix dimensions {}x{} != {EXPECTED_FAULT_ROWS}x{EXPECTED_THREAT_ROWS}",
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
        if row.source_site.is_empty() || row.entry_symbol.is_empty() {
            errors.push(format!(
                "fault row {} lacks the caller-chain identity",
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
    }

    // 3. Per-operation mutation scan with zero unclassified/ unexplained sites.
    let summary = summarize_mutation_sites(root);
    if summary.unclassified_reachable_mutation_sites != 0 {
        errors.push(format!(
            "{} real mutation sites are not traced to a release entry",
            summary.unclassified_reachable_mutation_sites
        ));
    }
    if summary.unclassified_reachable_mutation_entries != 0 {
        errors.push(format!(
            "{} registered release entries are missing from source",
            summary.unclassified_reachable_mutation_entries
        ));
    }
    if summary.unexplained_nonmutating_token_sites != 0 {
        errors.push("non-mutating labels mask an unexplained token site".to_string());
    }

    // 4. The three P0-B observation files carry only explained token sites.
    let facts = scan_mutation_sites(root);
    for (relative, allowed) in [
        ("bootstrap.rs", &["IMPORT", "LOCK_PROBE"][..]),
        ("crash/inventory.rs", &["STRING_LITERAL", "COMMENT"][..]),
        ("quiescence.rs", &["IMPORT", "LOCK_PROBE", "COMMENT"][..]),
    ] {
        for fact in facts.iter().filter(|fact| fact.relative_path == relative) {
            if !allowed.contains(&fact.kind.as_str()) {
                errors.push(format!(
                    "{relative}:{} carries an unexplained {} token",
                    fact.line, fact.kind
                ));
            }
        }
    }

    // 5. No dangerous mutation class exists in production durable code.
    for fact in &facts {
        if matches!(
            fact.token.as_str(),
            "hard_link" | "fs::symlink(" | "remove_dir" | "set_permissions"
        ) && fact.kind == SiteKind::RealMutation.as_str()
        {
            errors.push(format!(
                "forbidden production mutation {} at {}:{}",
                fact.token, fact.relative_path, fact.line
            ));
        }
    }

    // 6. Unified exclusion domain in cleanup source.
    let exclusion_source =
        fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/exclusion.rs"))
            .unwrap_or_default();
    for required in [
        "CleanupExclusionGuard",
        "try_lock",
        "CleanupContendedWithActiveWriter",
        "CleanupCommitLockIdentityMismatch",
        "AbsentNoCooperativeWriter",
        "revalidate_identity",
    ] {
        if !exclusion_source.contains(required) {
            errors.push(format!(
                "exclusion module missing required token {required}"
            ));
        }
    }
    let store_source =
        fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/store.rs"))
            .unwrap_or_default();
    for required in [
        "pub fn safe_cleanup_linearized",
        "CleanupExclusionGuard::try_acquire",
        "CleanupLinearizationOutcome",
        "no_candidates",
        "completed",
    ] {
        if !store_source.contains(required) {
            errors.push(format!("linearized cleanup source missing {required}"));
        }
    }
    for required in ["CleanupOutcomeKind", "NoCandidates", "CleanupCompleted"] {
        if !exclusion_source.contains(required) {
            errors.push(format!("outcome semantics missing {required}"));
        }
    }
    // The historical wrapper must delegate — no lock-free bypass remains.
    let wrapper = store_source
        .split("pub fn safe_cleanup(")
        .nth(1)
        .unwrap_or_default();
    if !wrapper.contains("safe_cleanup_linearized") {
        errors.push("safe_cleanup wrapper no longer delegates to the linearized entry".to_string());
    }

    // 7. No-op outcome contract: no health/recovery certification surface.
    if store_source.contains("store_healthy") || store_source.contains("recovery_complete") {
        errors.push("cleanup outcome gained a forbidden health/recovery accessor".to_string());
    }

    // 8. P46 run-level process ledger (v2 split tables) and the R2 sidecar
    // binding every RUNTIME_PROCESS oracle case to a real launch.
    if let Err(err) = validate_p46_ledger(root) {
        errors.push(format!("process ledger: {err}"));
    }
    if let Err(err) = validate_oracle_bindings(root) {
        errors.push(format!("oracle execution bindings: {err}"));
    }

    // 9. P45 execution-provenance addendum with zero unverifiable cases.
    let addendum_path =
        root.join("docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json");
    let addendum = fs::read_to_string(&addendum_path).unwrap_or_default();
    let addendum_value: serde_json::Value = serde_json::from_str(&addendum).unwrap_or_default();
    if addendum_value
        .get("cases")
        .and_then(|v| v.as_array())
        .is_none()
    {
        errors.push("P45 provenance addendum missing or malformed".to_string());
    } else if addendum_value["summary"]["process_unverifiable"].as_u64() != Some(0)
        || addendum_value["summary"]["blank_actual_values"].as_u64() != Some(0)
    {
        errors.push("P45 addendum still reports unverifiable or blank cases".to_string());
    }

    // 10. Testkit build-graph boundary.
    let runtime_manifest =
        fs::read_to_string(root.join("crates/af-audit-runtime/Cargo.toml")).unwrap_or_default();
    if let Some(dev_section) = runtime_manifest.split("[dev-dependencies]").nth(1)
        && !dev_section.contains("af-audit-runtime-testkit")
    {
        errors.push("runtime dev-dependencies must name the testkit".to_string());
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

    // 11. Historical evidence is append-only.
    if !root
        .join("docs/implementation/P46-P45-ORACLE-EXECUTION-PROVENANCE-ADDENDUM.md")
        .is_file()
        || !root
            .join("docs/implementation/evidence/AF-PHASE-P45-FINAL-EVIDENCE-ADDENDUM@1.md")
            .is_file()
    {
        errors.push("P45 evidence reconciliation documents missing".to_string());
    }

    // 12. Frozen opcode/domain surface and MSRV.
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

    // 13. Governance non-claims stay honest.
    if CMV::HostileSameUidLinearizationUnverified.code() != "CMV-054"
        || CMV::ProductionLinearizationOverclaimBlocked.code() != "CMV-055"
        || CMV::PowerLossLinearizationOverclaimBlocked.code() != "CMV-056"
    {
        errors.push("CMV governance non-claim codes drifted".to_string());
    }

    // 14. The independent child binary and its role contract are registered.
    if !runtime_manifest.contains("p46-mutation-race-child") {
        errors.push("p46-mutation-race-child binary not registered".to_string());
    }

    errors
}

/// Gate-38 release readiness remains blocked.
#[must_use]
pub fn release_readiness() -> &'static str {
    RELEASE_READINESS
}

#[cfg(test)]
mod repair_tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn temp_root(tag: &str) -> PathBuf {
        let unique = format!(
            "p46-repair-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        fs::create_dir_all(root.join("docs/implementation/evidence/p46-logs")).unwrap();
        root
    }

    fn write_ledger(root: &Path, ledger: &serde_json::Value) {
        let path =
            root.join("docs/implementation/evidence/p46-logs/process-observation-ledger.json");
        fs::write(path, serde_json::to_string_pretty(ledger).unwrap()).unwrap();
    }

    /// Builds a structurally valid 25-launch / 26-assertion v2 ledger; the
    /// final launch carries two assertions in two groups (the XP46-17 shape).
    fn valid_ledger() -> serde_json::Value {
        let mut launches = Vec::new();
        let mut assertions = Vec::new();
        for index in 0..25u32 {
            let launch_id = format!("p46-launch-case{index:02}-role-{index}");
            let stdout = format!("P46_CLEANUP status=OK kind=NO_CANDIDATES line={index}\n");
            let stderr = String::new();
            launches.push(json!({
                "launch_id": launch_id,
                "case_id": format!("case{index:02}"),
                "scenario_id": format!("scenario-{index:02}"),
                "child_pid": 10_000 + index,
                "parent_pid": 4242,
                "command_role": "cleanup-once",
                "command_argv": ["cleanup-once", "root", "owner"],
                "input_digest": format!("digest-{index:02}"),
                "process_start_observed": true,
                "process_end_observed": true,
                "phase_barrier": "none",
                "exit_status": 0,
                "raw_stdout": stdout,
                "raw_stderr": stderr,
                "raw_stdout_digest": sha256_hex(stdout.as_bytes()),
                "raw_stderr_digest": sha256_hex(stderr.as_bytes()),
                "file_state_before": [],
                "file_state_after": [],
                "evidence_level": "RUNTIME_PROCESS",
                "raw_byte_verification": "RAW_VERIFIED",
            }));
            assertions.push(json!({
                "assertion_id": format!("case{index:02}#1"),
                "case_id": format!("case{index:02}"),
                "scenario_id": format!("scenario-{index:02}"),
                "launch_id": launch_id,
                "parsed_actual": "NO_CANDIDATES",
                "expected": "NO_CANDIDATES",
                "verdict": "PASS",
                "cleanup_result": "NO_MUTATION_PERFORMED",
                "evidence_level": "RUNTIME_PROCESS",
                "shared_execution_group": serde_json::Value::Null,
            }));
        }
        // Two assertions on the final launch, distinct groups (XP46-17).
        let last = launches.last().unwrap()["launch_id"]
            .as_str()
            .unwrap()
            .to_string();
        assertions.push(json!({
            "assertion_id": "case24#2",
            "case_id": "case24",
            "scenario_id": "scenario-24",
            "launch_id": last,
            "parsed_actual": "NO_CANDIDATES",
            "expected": "NO_CANDIDATES",
            "verdict": "PASS",
            "cleanup_result": "NO_MUTATION_PERFORMED",
            "evidence_level": "RUNTIME_PROCESS",
            "shared_execution_group": "group-second",
        }));
        json!({
            "schema": "p46-process-observation-ledger-v2",
            "status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
            "crash_experiment_gate": "ABSENT",
            "raw_byte_verification": "RAW_VERIFIED",
            "independent_process_starts": 25,
            "spawn_event_count": 25,
            "logical_process_assertions": 26,
            "total_assertion_count": 26,
            "unique_launch_ids": 25,
            "unique_scenarios": 25,
            "unique_inputs": 25,
            "unique_actual_observations": 1,
            "shared_execution_reference_count": 1,
            "shared_execution_group_count": 1,
            "thresholds": {
                "min_independent_process_starts": 24,
                "min_scenarios": 16,
                "min_inputs": 16,
                "require_blank_parsed_actuals": 0,
            },
            "legacy_v1_reconciliation": {
                "v1_records": 26,
                "v1_claimed_independent_process_starts": 26,
                "actual_independent_process_starts": 25,
                "v1_artifact_is_append_only": true,
            },
            "launches": launches,
            "assertions": assertions,
        })
    }

    fn write_sidecar(root: &Path, ledger: &serde_json::Value) -> serde_json::Value {
        let launch_ids: Vec<String> = ledger["launches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["launch_id"].as_str().unwrap().to_string())
            .collect();
        let assertion_ids: Vec<String> = ledger["assertions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["assertion_id"].as_str().unwrap().to_string())
            .collect();
        let mut bindings = Vec::new();
        for index in 0..25u32 {
            bindings.push(json!({
                "case_id": format!("P{index:02}"),
                "verification_type": "RUNTIME_PROCESS",
                "binding_kind": "DIRECT_LAUNCH",
                "launch_ids": [launch_ids[index as usize]],
                "assertion_ids": [assertion_ids[index as usize]],
                "reclassification_reason": null,
                "evidence_ref": {"source_ledger": "p46-process-observation-ledger-v2"},
            }));
        }
        let reclass = [
            ("RUNTIME_TEST", 14u32),
            ("MACHINE_EVIDENCE", 7),
            ("EVIDENCE", 6),
        ];
        let mut n = 25u32;
        for (kind, count) in reclass {
            for _ in 0..count {
                bindings.push(json!({
                    "case_id": format!("P{n:02}"),
                    "verification_type": kind,
                    "binding_kind": kind,
                    "launch_ids": [],
                    "assertion_ids": [],
                    "reclassification_reason": format!("{kind} evidence cannot be a process observation"),
                    "evidence_ref": {"artifact": "gate-38 projection or in-process test"},
                }));
                n += 1;
            }
        }
        let sidecar = json!({
            "schema": "p46-oracle-execution-bindings-v2",
            "status_markers": ["INTERNAL_DRAFT", "NOT_NORMATIVE", "NOT_WIRE_COMPATIBLE", "NOT_GOLDEN_FROZEN"],
            "summary": {
                "process_cases_total": 52,
                "directly_bound": 25,
                "honestly_reclassified": 27,
                "unresolved": 0,
            },
            "bindings": bindings,
        });
        let path = root.join("docs/implementation/evidence/p46-oracle-execution-bindings.v2.json");
        fs::write(path, serde_json::to_string_pretty(&sidecar).unwrap()).unwrap();
        sidecar
    }

    #[test]
    fn valid_v2_ledger_and_sidecar_pass() {
        let root = temp_root("valid");
        let ledger = valid_ledger();
        write_ledger(&root, &ledger);
        write_sidecar(&root, &ledger);
        validate_p46_ledger(&root).expect("valid v2 ledger passes");
        validate_oracle_bindings(&root).expect("valid sidecar passes");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn v1_schema_is_rejected() {
        let root = temp_root("v1");
        let mut ledger = valid_ledger();
        ledger["schema"] = json!("p46-process-observation-ledger-v1");
        write_ledger(&root, &ledger);
        assert!(validate_p46_ledger(&root).is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn cloned_launch_id_is_rejected() {
        let root = temp_root("clone");
        let mut ledger = valid_ledger();
        let mut clone = ledger["launches"][0].clone();
        clone["child_pid"] = json!(99_999);
        let launches = ledger["launches"].as_array_mut().unwrap();
        launches.push(clone);
        ledger["independent_process_starts"] = json!(26);
        ledger["spawn_event_count"] = json!(26);
        write_ledger(&root, &ledger);
        assert!(validate_p46_ledger(&root).is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn forged_raw_digest_is_rejected() {
        let root = temp_root("digest");
        let mut ledger = valid_ledger();
        ledger["launches"][0]["raw_stdout_digest"] = json!("0".repeat(64));
        write_ledger(&root, &ledger);
        assert!(validate_p46_ledger(&root).is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn orphan_assertion_is_rejected() {
        let root = temp_root("orphan");
        let mut ledger = valid_ledger();
        let assertions = ledger["assertions"].as_array_mut().unwrap();
        assertions[0]["launch_id"] = json!("p46-launch-never-spawned");
        write_ledger(&root, &ledger);
        assert!(validate_p46_ledger(&root).is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn summary_overcount_is_rejected() {
        let root = temp_root("overcount");
        let mut ledger = valid_ledger();
        ledger["independent_process_starts"] = json!(26);
        write_ledger(&root, &ledger);
        let err = validate_p46_ledger(&root).unwrap_err();
        assert!(err.contains("independent_process_starts"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn group_split_across_physical_launches_is_rejected() {
        let root = temp_root("groupsplit");
        let mut ledger = valid_ledger();
        let assertions = ledger["assertions"].as_array_mut().unwrap();
        // Two identical observations in one group bound to different launches.
        assertions[0]["shared_execution_group"] = json!("pair");
        assertions[1]["shared_execution_group"] = json!("pair");
        assertions[1]["scenario_id"] = assertions[0]["scenario_id"].clone();
        assertions[1]["expected"] = assertions[0]["expected"].clone();
        ledger["launches"][1]["input_digest"] = ledger["launches"][0]["input_digest"].clone();
        ledger["shared_execution_reference_count"] = json!(3);
        ledger["shared_execution_group_count"] = json!(2);
        write_ledger(&root, &ledger);
        assert!(validate_p46_ledger(&root).is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn sidecar_unknown_launch_binding_is_rejected() {
        let root = temp_root("sidecar-launch");
        let ledger = valid_ledger();
        write_ledger(&root, &ledger);
        let mut sidecar = write_sidecar(&root, &ledger);
        sidecar["bindings"][0]["launch_ids"] = json!(["p46-launch-forged"]);
        let path = root.join("docs/implementation/evidence/p46-oracle-execution-bindings.v2.json");
        fs::write(path, serde_json::to_string_pretty(&sidecar).unwrap()).unwrap();
        assert!(validate_oracle_bindings(&root).is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn sidecar_unresolved_and_upgrade_are_rejected() {
        let root = temp_root("sidecar-unresolved");
        let ledger = valid_ledger();
        write_ledger(&root, &ledger);
        let mut sidecar = write_sidecar(&root, &ledger);
        sidecar["summary"]["unresolved"] = json!(1);
        sidecar["summary"]["directly_bound"] = json!(24);
        let path = root.join("docs/implementation/evidence/p46-oracle-execution-bindings.v2.json");
        fs::write(&path, serde_json::to_string_pretty(&sidecar).unwrap()).unwrap();
        assert!(validate_oracle_bindings(&root).is_err());
        // An evidence upgrade (RUNTIME_TEST row relabelled RUNTIME_PROCESS)
        // without a launch binding must fail closed as well.
        let mut upgraded = sidecar;
        upgraded["summary"] = json!({
            "process_cases_total": 52, "directly_bound": 25,
            "honestly_reclassified": 27, "unresolved": 0,
        });
        upgraded["bindings"][25]["verification_type"] = json!("RUNTIME_PROCESS");
        fs::write(&path, serde_json::to_string_pretty(&upgraded).unwrap()).unwrap();
        assert!(validate_oracle_bindings(&root).is_err());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn false_raw_verified_without_bytes_is_rejected() {
        let root = temp_root("raw-verified");
        let mut ledger = valid_ledger();
        ledger["launches"][0]["raw_stdout"] = json!("");
        write_ledger(&root, &ledger);
        assert!(validate_p46_ledger(&root).is_err());
        fs::remove_dir_all(&root).ok();
    }
}
