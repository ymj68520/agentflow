//! Versioned workspace-extension admission for Gate 41.
//!
//! Historical generation `eev-gen-final0001` still verifies its own pinned
//! bytes, including `Cargo.lock`. Paths that legally changed are read from
//! the archived historical file, never from the live workspace and never by
//! rewriting the pin. The current generation fingerprints the live inputs.

use af_audit_runtime::evidence_epoch::{
    EvidencePublisher, GenerationSpec, PublishedGeneration, sha256_hex, source_tree_identity,
};
use std::fs;
use std::path::Path;

pub const CURRENT_GENERATION_ID: &str = "eev-gen-workspace0019";
const ADMISSION_NAME: &str = "workspace-extension-admission.json";
const ARCHIVE_LOCK: &str = "archives/eev-gen-final0001/Cargo.lock";
const HISTORICAL_LOCK_SHA256: &str =
    "5568b37d835cff1263c592dbc408d3ab812f03d618f78cb61be3749687362b09";
const SOURCE_REVISION: &str = "af141eaa3b3c45cb7aad2b683792efc5c79cc327";

const EXTENSIONS: &[(&str, &str, &str)] = &[
    ("Cargo.lock", HISTORICAL_LOCK_SHA256, ARCHIVE_LOCK),
    (
        "crates/af-spec/src/runtime_evidence_epoch_publication/mod.rs",
        "fd760dfa761487b59aaca32c31a03759f893b171b82b33787f233895592c38ad",
        "archives/eev-gen-final0001/runtime_evidence_epoch_publication-mod.rs",
    ),
    (
        "tools/evidence-epoch-publication-oracle.py",
        "4fbec68441af07443f4431ebc27119eb4c87c9cba3dcd05dbedf486bc96487dc",
        "archives/eev-gen-final0001/evidence-epoch-publication-oracle.py",
    ),
];

const CURRENT_INPUTS: &[&str] = &[
    "Cargo.lock",
    "crates/af-audit-runtime/Cargo.toml",
    "crates/af-audit-runtime/src/bin/eev_observation_child.rs",
    "crates/af-audit-runtime/src/eev.rs",
    "crates/af-audit-runtime/src/evidence_epoch.rs",
    "crates/af-audit-runtime/src/evidence_epoch_matrix.rs",
    "crates/af-audit-runtime/tests/evidence_epoch_publication.rs",
    "crates/af-compiler/src/plan.rs",
    "crates/af-composition/Cargo.toml",
    "crates/af-composition/src/bin/af-bridge.rs",
    "crates/af-composition/src/bin/af-compose.rs",
    "crates/af-composition/src/bin/af-session.rs",
    "crates/af-composition/src/adapter.rs",
    "crates/af-composition/src/agent.rs",
    "crates/af-composition/src/binding.rs",
    "crates/af-composition/src/budget.rs",
    "crates/af-composition/src/bundle.rs",
    "crates/af-composition/src/catalog.rs",
    "crates/af-composition/src/collaboration.rs",
    "crates/af-composition/src/compile.rs",
    "crates/af-composition/src/conversation.rs",
    "crates/af-composition/src/descriptor.rs",
    "crates/af-composition/src/document.rs",
    "crates/af-composition/src/edit.rs",
    "crates/af-composition/src/envelope.rs",
    "crates/af-composition/src/error.rs",
    "crates/af-composition/src/execute.rs",
    "crates/af-composition/src/harness.rs",
    "crates/af-composition/src/harness_template.rs",
    "crates/af-composition/src/lib.rs",
    "crates/af-composition/src/lower.rs",
    "crates/af-composition/src/memory.rs",
    "crates/af-composition/src/model.rs",
    "crates/af-composition/src/module.rs",
    "crates/af-composition/src/orchestration.rs",
    "crates/af-composition/src/project.rs",
    "crates/af-composition/src/registry.rs",
    "crates/af-composition/src/runrepo.rs",
    "crates/af-composition/src/scheduler.rs",
    "crates/af-composition/src/session.rs",
    "crates/af-composition/editor/README.md",
    "crates/af-composition/editor/agents.js",
    "crates/af-composition/editor/app.js",
    "crates/af-composition/editor/headless-agent-check.mjs",
    "crates/af-composition/editor/headless-agent-workflow.mjs",
    "crates/af-composition/editor/headless-check.mjs",
    "crates/af-composition/editor/index.html",
    "crates/af-composition/editor/modules.js",
    "crates/af-composition/editor/orchestration.js",
    "crates/af-composition/editor/headless-orchestration.mjs",
    "crates/af-composition/editor/headless-orchestration-check.mjs",
    "crates/af-composition/editor/headless-orchestration-browser.mjs",
    "crates/af-composition/editor/styles.css",
    "crates/af-composition/examples/agent-loop-bounded.workflow.json",
    "crates/af-composition/examples/bool-input.workflow.json",
    "crates/af-composition/examples/cancel-before-start.workflow.json",
    "crates/af-composition/examples/dynamic-foreach-fail.workflow.json",
    "crates/af-composition/examples/dynamic-foreach.workflow.json",
    "crates/af-composition/examples/dynamic-select.workflow.json",
    "crates/af-composition/examples/foreach-agent-isolation.workflow.json",
    "crates/af-composition/examples/module-research-writer.workflow.json",
    "crates/af-composition/examples/modules/research-writer-1.0.0.module.json",
    "crates/af-composition/examples/loop-local-escape.workflow.json",
    "crates/af-composition/examples/loop-local.workflow.json",
    "crates/af-composition/examples/nested-select-retry-handle.workflow.json",
    "crates/af-composition/examples/orchestration-team.orchestration.json",
    "crates/af-composition/examples/parallel-agents.workflow.json",
    "crates/af-composition/examples/parallel-control-join.workflow.json",
    "crates/af-composition/examples/planner-executor-reviewer.workflow.json",
    "crates/af-composition/examples/react-bounded.workflow.json",
    "crates/af-composition/examples/react-immediate-final.workflow.json",
    "crates/af-composition/examples/research-tool-writer.workflow.json",
    "crates/af-composition/examples/retry-handle-exhaust.workflow.json",
    "crates/af-composition/examples/session-context.workflow.json",
    "crates/af-composition/examples/typed-input.workflow.json",
    "crates/af-composition/examples/workflow-output-failed.workflow.json",
    "crates/af-composition/examples/workflow-output-unwired.workflow.json",
    "crates/af-composition/examples/workflow-output.workflow.json",
    "crates/af-composition/tests/bool_input.rs",
    "crates/af-composition/tests/bridge_http.rs",
    "crates/af-composition/tests/budget_enforcement.rs",
    "crates/af-composition/tests/closure_pins.rs",
    "crates/af-composition/tests/component_descriptor.rs",
    "crates/af-composition/tests/component_registry.rs",
    "crates/af-composition/tests/composed_workflows.rs",
    "crates/af-composition/tests/control_recovery_checkpoints.rs",
    "crates/af-composition/tests/dynamic_foreach.rs",
    "crates/af-composition/tests/dynamic_select.rs",
    "crates/af-composition/tests/e2e_case_records.rs",
    "crates/af-composition/tests/e2e_scenarios.rs",
    "crates/af-composition/tests/agent_collaboration_e2e.rs",
    "crates/af-composition/tests/agent_session_ops.rs",
    "crates/af-composition/tests/execution_binding.rs",
    "crates/af-composition/tests/graph_edit.rs",
    "crates/af-composition/tests/harness_catalog.rs",
    "crates/af-composition/tests/harness_templates.rs",
    "crates/af-composition/tests/loop_local.rs",
    "crates/af-composition/tests/module_document_e2e.rs",
    "crates/af-composition/tests/nested_file.rs",
    "crates/af-composition/tests/orchestration_e2e.rs",
    "crates/af-composition/tests/orchestration_session.rs",
    "crates/af-composition/tests/parallel_file.rs",
    "crates/af-composition/tests/project_workspace.rs",
    "crates/af-composition/tests/react_loop.rs",
    "crates/af-composition/tests/replay_audit.rs",
    "crates/af-composition/tests/replay_bundle.rs",
    "crates/af-composition/tests/representative_workflows.rs",
    "crates/af-composition/tests/retry_handle_file.rs",
    "crates/af-composition/tests/run_repository.rs",
    "crates/af-composition/tests/semantics_closure.rs",
    "crates/af-composition/tests/scheduler_hardening.rs",
    "crates/af-composition/tests/session_modules.rs",
    "crates/af-composition/tests/session_stdio.rs",
    "crates/af-composition/tests/structured_dataflow.rs",
    "crates/af-composition/tests/typed_input.rs",
    "crates/af-composition/tests/user_workflow.rs",
    "crates/af-composition/tests/workflow_modules.rs",
    "crates/af-composition/tests/workflow_output.rs",
    "crates/af-durability/src/error.rs",
    "crates/af-durability/src/recovery.rs",
    "crates/af-durability/src/store.rs",
    "crates/af-durability/tests/reducer_revision.rs",
    "crates/af-durability/tests/checkpoint_recovery.rs",
    "crates/af-reference-interpreter/src/lib.rs",
    "crates/af-reference-interpreter/src/reducer.rs",
    "crates/af-reference-interpreter/tests/reference_semantics.rs",
    "crates/af-spec/Cargo.toml",
    "crates/af-spec/src/bin/spec-check.rs",
    "crates/af-spec/src/runtime_evidence_epoch_publication/admission.rs",
    "crates/af-spec/src/runtime_evidence_epoch_publication/mod.rs",
    "crates/af-spec/src/runtime_evidence_epoch_publication/projection.rs",
    "docs/implementation/composition-epoch/MODULE-HARNESS-WORKBENCH-TERMINAL-REPORT.md",
    "docs/implementation/declarative-orchestration/DECLARATIVE-ORCHESTRATION-TERMINAL-REPORT.md",
    "docs/implementation/agent-collaboration/AGENT-COLLABORATION-TERMINAL-REPORT.md",
    "docs/implementation/agent-collaboration/WORKSPACE0011-IDENTITY-CORRECTION.md",
    "docs/implementation/interactive-runtime/SESSION-PROTOCOL.md",
    "docs/implementation/interactive-runtime/process-evidence/assertions.jsonl",
    "docs/implementation/interactive-runtime/process-evidence/h01-request.txt",
    "docs/implementation/interactive-runtime/process-evidence/h01-response.txt",
    "docs/implementation/interactive-runtime/process-evidence/h02-session-create-request.json",
    "docs/implementation/interactive-runtime/process-evidence/h02-response.txt",
    "docs/implementation/interactive-runtime/process-evidence/h03-session-prepare-b1-request.json",
    "docs/implementation/interactive-runtime/process-evidence/h03-response.txt",
    "docs/implementation/interactive-runtime/process-evidence/h04-session-prepare-b3-request.json",
    "docs/implementation/interactive-runtime/process-evidence/h04-response.txt",
    "docs/implementation/interactive-runtime/process-evidence/h05-session-start-request.json",
    "docs/implementation/interactive-runtime/process-evidence/h05-response.txt",
    "docs/implementation/interactive-runtime/process-evidence/h06-session-replay-request.json",
    "docs/implementation/interactive-runtime/process-evidence/h06-response.txt",
    "docs/implementation/interactive-runtime/process-evidence/h07-shutdown-request.json",
    "docs/implementation/interactive-runtime/process-evidence/h07-response.txt",
    "docs/implementation/interactive-runtime/process-evidence/http-exchanges.jsonl",
    "docs/implementation/interactive-runtime/process-evidence/p01-session-lifecycle.jsonl",
    "docs/implementation/interactive-runtime/process-evidence/p01-session-requests.jsonl",
    "docs/implementation/interactive-runtime/process-evidence/p02-compose-run.txt",
    "docs/implementation/interactive-runtime/process-evidence/p03-compose-replay-demo.txt",
    "docs/implementation/interactive-runtime/process-evidence/p04-compose-bundle-export.txt",
    "docs/implementation/interactive-runtime/process-evidence/p04-replay-bundle.json",
    "docs/implementation/interactive-runtime/process-evidence/p05-compose-replay-existing.txt",
    "docs/implementation/interactive-runtime/process-evidence/p06-compose-react-run.txt",
    "docs/implementation/interactive-runtime/process-evidence/p07-bridge.log",
    "docs/implementation/interactive-runtime/process-evidence/process-evidence-manifest.json",
    "docs/implementation/interactive-runtime/process-evidence/process-launches.jsonl",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/README.md",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l01-session-lifecycle.jsonl",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l02-compose-run.txt",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l03-replay-demo.txt",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l04-bundle-export.txt",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l04-replay-bundle.json",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l05-replay-existing.txt",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l06-react-run.txt",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l07-bridge.log",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l08-bridge-unauthorized.txt",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l09-bridge-prepare.json",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l09-session-request.json",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l10-bridge-create.json",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l11-bridge-start.json",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l12-bridge-replay.json",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/l13-bridge-shutdown.txt",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/process-evidence-manifest.json",
    "docs/implementation/interactive-runtime/process-evidence/archive-l09-drift/process-observation-ledger.jsonl",
    "tools/evidence-epoch-publication-oracle.py",
    "tools/evidence-epoch-publication-validator.py",
    "tools/publish-interactive-runtime-generation.py",
    "tools/run-interactive-runtime-evidence.sh",
    "tools/workspace-extension-admission.py",
];

/// Bytes used to recompute the historical generation.
///
/// An admitted path is read from its archive. Every other path is the live
/// file. The caller still compares the hash to the unchanged pin.
pub fn historical_bytes(evidence: &Path, repo: &Path, relative: &str) -> Result<Vec<u8>, String> {
    if let Some((_, expected, archive)) = extension(relative) {
        let path = evidence.join(archive);
        let bytes =
            fs::read(&path).map_err(|error| format!("historical archive {archive}: {error}"))?;
        let actual = sha256_hex(&bytes);
        if actual != expected {
            return Err(format!(
                "historical archive hash mismatch for {relative}: {actual}"
            ));
        }
        return Ok(bytes);
    }
    fs::read(repo.join(relative)).map_err(|error| format!("{relative}: {error}"))
}

/// Checks the admission record, the lock diff, and the current generation.
pub fn validate_extension(repo: &Path, evidence: &Path) -> Result<(), String> {
    let admission = fs::read_to_string(evidence.join(ADMISSION_NAME))
        .map_err(|error| format!("workspace extension admission missing: {error}"))?;
    if !admission.contains("\"schema\": \"workspace-extension-admission-v1\"")
        && !admission.contains("\"schema\":\"workspace-extension-admission-v1\"")
    {
        return Err("workspace extension admission schema mismatch".to_string());
    }
    if !admission.contains(super::GENERATION_ID) || !admission.contains(CURRENT_GENERATION_ID) {
        return Err("workspace extension admission names the wrong generations".to_string());
    }
    if !admission.contains("RELEASE_BLOCKED") {
        return Err("workspace extension admission opened release readiness".to_string());
    }
    for (relative, expected, archive) in EXTENSIONS {
        if !admission.contains(relative)
            || !admission.contains(expected)
            || !admission.contains(archive)
        {
            return Err(format!("admission does not pin {relative}"));
        }
        let bytes = fs::read(evidence.join(archive))
            .map_err(|error| format!("missing archive {archive}: {error}"))?;
        if sha256_hex(&bytes) != *expected {
            return Err(format!(
                "archive {archive} does not match the historical pin"
            ));
        }
    }
    verify_lock_diff(evidence, repo)?;
    ensure_current_generation(repo, evidence)?;
    recompute_current(repo, evidence)?;
    Ok(())
}

/// Reads one historical input. Admitted paths never follow the live file.
pub fn extension(relative: &str) -> Option<(&'static str, &'static str, &'static str)> {
    EXTENSIONS
        .iter()
        .copied()
        .find(|(path, _, _)| *path == relative)
}

fn verify_lock_diff(evidence: &Path, repo: &Path) -> Result<(), String> {
    let historical = fs::read_to_string(evidence.join(ARCHIVE_LOCK))
        .map_err(|error| format!("historical lock: {error}"))?;
    let current = fs::read_to_string(repo.join("Cargo.lock"))
        .map_err(|error| format!("current lock: {error}"))?;
    if sha256_hex(historical.as_bytes()) != HISTORICAL_LOCK_SHA256 {
        return Err("historical Cargo.lock archive is not the pinned generation input".to_string());
    }
    if sha256_hex(current.as_bytes()) == HISTORICAL_LOCK_SHA256 {
        return Err("current Cargo.lock was substituted for the historical pin".to_string());
    }
    let old = packages(&historical);
    let new = packages(&current);
    let added = new
        .iter()
        .filter(|(name, _)| !old.iter().any(|(old_name, _)| old_name == name))
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
    if added != ["af-composition"] {
        return Err(format!("unauthorized lockfile package change: {added:?}"));
    }
    if old
        .iter()
        .any(|(name, _)| !new.iter().any(|(new_name, _)| new_name == name))
    {
        return Err("lockfile removed a historical package".to_string());
    }
    for (name, block) in &old {
        let Some((_, current_block)) = new.iter().find(|(new_name, _)| new_name == name) else {
            continue;
        };
        if block != current_block {
            return Err(format!("third-party or internal package changed: {name}"));
        }
    }
    let composition = new
        .iter()
        .find(|(name, _)| name == "af-composition")
        .map_or("", |(_, block)| block.as_str());
    if composition.contains("registry+") {
        return Err("af-composition declares a registry dependency".to_string());
    }
    Ok(())
}

fn packages(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let lines = text.lines().collect::<Vec<_>>();
    let mut index = 0;
    while index < lines.len() {
        if lines[index].trim() != "[[package]]" {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        while index < lines.len() && lines[index].trim() != "[[package]]" {
            index += 1;
        }
        let block = lines[start..index].join("\n");
        let name = block
            .lines()
            .find_map(|line| {
                line.strip_prefix("name = ")
                    .map(|value| value.trim_matches('"'))
            })
            .unwrap_or("")
            .to_string();
        found.push((name, block));
    }
    found
}

fn ensure_current_generation(repo: &Path, evidence: &Path) -> Result<(), String> {
    let published = evidence
        .join("runs")
        .join(format!("{CURRENT_GENERATION_ID}.published"));
    if published.is_dir() {
        return Ok(());
    }
    publish_current(repo, evidence)
}

fn publish_current(repo: &Path, evidence: &Path) -> Result<(), String> {
    let (body, identity) = input_manifest(repo)?;
    let spec = GenerationSpec::try_new(
        CURRENT_GENERATION_ID,
        SOURCE_REVISION,
        &identity,
        "rustc-1.96.1",
        "workspace-extension-0019",
        &identity,
    )
    .map_err(|error| error.to_string())?;
    let mut publisher =
        EvidencePublisher::open(evidence, spec).map_err(|error| error.to_string())?;
    publisher
        .stage_input_manifest(&body)
        .map_err(|error| error.to_string())?;
    publisher.publish().map_err(|error| error.to_string())?;
    Ok(())
}

fn input_manifest(repo: &Path) -> Result<(String, String), String> {
    let mut owned = Vec::new();
    for relative in CURRENT_INPUTS {
        let bytes =
            fs::read(repo.join(relative)).map_err(|error| format!("{relative}: {error}"))?;
        owned.push((*relative, bytes));
    }
    let entries = owned
        .iter()
        .map(|(path, bytes)| (*path, bytes.as_slice()))
        .collect::<Vec<_>>();
    let identity = source_tree_identity(&entries).map_err(|error| error.to_string())?;
    let mut lines = entries
        .iter()
        .map(|(path, bytes)| format!("{path}\t{}\t{}", sha256_hex(bytes), bytes.len()))
        .collect::<Vec<_>>();
    lines.sort();
    let body = lines.join("\n");
    if sha256_hex(body.as_bytes()) != identity {
        return Err("current input manifest is not the sorted source-tree identity".to_string());
    }
    Ok((body, identity))
}

fn recompute_current(repo: &Path, evidence: &Path) -> Result<(), String> {
    let loaded = PublishedGeneration::load(evidence, CURRENT_GENERATION_ID)
        .map_err(|error| error.to_string())?;
    if loaded.release_readiness() != "RELEASE_BLOCKED" {
        return Err("current generation release readiness drifted".to_string());
    }
    if loaded.generation_id() == super::GENERATION_ID {
        return Err("current generation reused the historical id".to_string());
    }
    let published = evidence
        .join("runs")
        .join(format!("{CURRENT_GENERATION_ID}.published"));
    let body = fs::read_to_string(published.join("input-manifest.json"))
        .map_err(|error| error.to_string())?;
    if sha256_hex(body.as_bytes()) != loaded.input_manifest_digest() {
        return Err("current input manifest digest drifted".to_string());
    }
    let sidecar =
        fs::read_to_string(published.join("sidecar.json")).map_err(|error| error.to_string())?;
    if sidecar.contains(super::GENERATION_ID) {
        return Err("old sidecar mixed into the current generation".to_string());
    }
    if !sidecar.contains(CURRENT_GENERATION_ID) {
        return Err("current sidecar generation mismatch".to_string());
    }
    let mut required = [
        "Cargo.lock",
        "crates/af-composition/src/lib.rs",
        "crates/af-composition/tests/composed_workflows.rs",
        "crates/af-composition/tests/semantics_closure.rs",
        "crates/af-compiler/src/plan.rs",
        "crates/af-spec/src/bin/spec-check.rs",
        "crates/af-durability/src/recovery.rs",
        "crates/af-reference-interpreter/src/reducer.rs",
    ];
    required.sort_unstable();
    for path in required {
        if !body
            .lines()
            .any(|line| line.starts_with(&format!("{path}\t")))
        {
            return Err(format!(
                "current generation shrank coverage by omitting {path}"
            ));
        }
    }
    let mut owned = Vec::new();
    for line in body.lines() {
        let path = line.split('\t').next().unwrap_or("");
        if path.is_empty() {
            return Err("blank current input manifest line".to_string());
        }
        let bytes = fs::read(repo.join(path)).map_err(|error| format!("{path}: {error}"))?;
        owned.push((path.to_string(), bytes));
    }
    let entries = owned
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect::<Vec<_>>();
    let recomputed = source_tree_identity(&entries).map_err(|error| error.to_string())?;
    if recomputed != loaded.source_tree_identity() {
        return Err("current source tree identity does not match live inputs".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        ARCHIVE_LOCK, CURRENT_GENERATION_ID, HISTORICAL_LOCK_SHA256, historical_bytes,
        verify_lock_diff,
    };
    use af_audit_runtime::evidence_epoch::sha256_hex;
    use std::fs;
    use std::path::PathBuf;

    fn repo() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn historical_lock_archive_matches_the_unmodified_pin() {
        let root = repo();
        let evidence = root.join("docs/implementation/evidence/evidence-epoch-logs");
        let bytes = historical_bytes(&evidence, &root, "Cargo.lock").expect("archive");
        assert_eq!(sha256_hex(&bytes), HISTORICAL_LOCK_SHA256);
        assert_ne!(
            sha256_hex(&fs::read(root.join("Cargo.lock")).expect("live lock")),
            HISTORICAL_LOCK_SHA256
        );
        let archived = fs::read(evidence.join(ARCHIVE_LOCK)).expect("archive file");
        assert_eq!(archived, bytes);
    }

    #[test]
    fn live_lock_adds_only_the_composition_path_package() {
        let root = repo();
        let evidence = root.join("docs/implementation/evidence/evidence-epoch-logs");
        verify_lock_diff(&evidence, &root).expect("path package only");
    }

    #[test]
    fn unauthorized_registry_package_is_rejected() {
        let root = repo();
        let evidence = root.join("docs/implementation/evidence/evidence-epoch-logs");
        let historical = fs::read_to_string(evidence.join(ARCHIVE_LOCK)).expect("archive");
        let mut tampered = historical.clone();
        tampered.push_str(
            "\n[[package]]\nname = \"unauthorized-registry\"\nversion = \"9.9.9\"\nsource = \"registry+https://example.invalid\"\n",
        );
        let temp = std::env::temp_dir().join(format!("af-lock-tamper-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(temp.join("archives/eev-gen-final0001")).expect("temp");
        fs::write(temp.join(ARCHIVE_LOCK), &historical).expect("copy archive");
        fs::write(temp.join("Cargo.lock"), tampered).expect("tampered lock");
        let error = verify_lock_diff(&temp, &temp).expect_err("registry addition");
        assert!(
            error.contains("unauthorized") || error.contains("third-party"),
            "{error}"
        );
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn current_generation_matches_live_inputs() {
        let root = repo();
        let evidence = root.join("docs/implementation/evidence/evidence-epoch-logs");
        super::validate_extension(&root, &evidence).expect("current generation");
        let published = evidence
            .join("runs")
            .join(format!("{CURRENT_GENERATION_ID}.published"));
        assert!(published.is_dir());
    }
}
