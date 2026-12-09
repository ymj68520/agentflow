//! Authoring project workspace: lifecycle, reference checks, immutable
//! snapshots, bundle import/export and the authoring/runtime separation.

use af_composition::{AuthoringProject, PROJECT_FORMAT};
use std::path::PathBuf;

fn temp_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "af-project-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn create_temp_root(label: &str) -> PathBuf {
    let path = temp_root(label);
    std::fs::create_dir_all(&path).expect("temp root");
    path
}

fn echo_workflow(name: &str) -> String {
    format!(
        r#"{{
  "format": "agentflow.workflow.experimental",
  "format_version": 1,
  "name": "{name}",
  "root": "echo",
  "nodes": [
    {{"id": "topic", "kind": "input", "name": "topic", "value_type": "string"}},
    {{"id": "echo", "kind": "tool", "component": "echo-tool"}},
    {{"id": "summary", "kind": "output", "name": "summary"}}
  ],
  "edges": [
    {{"from": "topic", "from_port": "out", "to": "echo", "to_port": "in"}},
    {{"from": "echo", "from_port": "out", "to": "summary", "to_port": "in"}}
  ],
  "components": [
    {{"name": "echo-tool", "version": "sim-1", "role": "tool", "behavior": "echo",
     "assembly_pin": "experimental-sim/echo-tool@sim-1", "support": "simulated"}}
  ]
}}"#
    )
}

#[test]
fn project_lifecycle_creates_opens_and_keeps_the_manifest() {
    let root = create_temp_root("lifecycle");
    let project = AuthoringProject::create(&root, "team-workflows").expect("create");
    assert_eq!(project.manifest().name, "team-workflows");
    assert_eq!(project.manifest().format_version, 1);
    let manifest_text =
        std::fs::read_to_string(root.join("manifest.json")).expect("manifest written");
    assert!(manifest_text.contains(PROJECT_FORMAT));

    let reopened = AuthoringProject::open(&root).expect("reopen");
    assert_eq!(reopened.manifest().name, "team-workflows");

    // Creating again on a non-empty root is refused.
    assert_eq!(
        AuthoringProject::create(&root, "other")
            .expect_err("exists")
            .code(),
        "project_exists"
    );
    std::fs::remove_dir_all(&root).expect("cleanup");
}

#[test]
fn saving_validates_names_size_and_component_references() {
    let root = create_temp_root("save");
    let mut project = AuthoringProject::create(&root, "save-project").expect("create");

    project
        .save_workflow("echo-one", &echo_workflow("echo-one"))
        .expect("save");
    let report = project.check_references().expect("references");
    assert_eq!(report.workflow_checks.len(), 1);
    assert_eq!(report.workflow_checks[0].1, 1);

    // Path escape and unsafe separators are refused.
    assert_eq!(
        project
            .save_workflow("../escape", &echo_workflow("escape"))
            .expect_err("escape")
            .code(),
        "project_path_rejected"
    );

    // Unknown component references fail at save time.
    let mut broken: serde_json::Value =
        serde_json::from_str(&echo_workflow("broken")).expect("json");
    broken["components"] = serde_json::json!([]);
    let err = project
        .save_workflow("broken", &broken.to_string())
        .expect_err("unknown component");
    assert_eq!(err.code(), "component_unregistered");

    // Over-size files are refused.
    let limit = usize::try_from(af_composition::project::MAX_PROJECT_FILE_BYTES).unwrap();
    let huge = "x".repeat(limit + 1);
    assert_eq!(
        project
            .save_workflow("huge", &huge)
            .expect_err("too large")
            .code(),
        "project_file_too_large"
    );
    std::fs::remove_dir_all(&root).expect("cleanup");
}

#[test]
fn modules_copy_delete_and_reconciliation_work() {
    let root = create_temp_root("modules");
    let mut project = AuthoringProject::create(&root, "module-project").expect("create");
    let module_text = std::fs::read_to_string(format!(
        "{}/examples/modules/research-writer-1.0.0.module.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("module file");
    project
        .save_module("research-writer-1.0.0", &module_text)
        .expect("save module");
    assert!(
        project
            .manifest()
            .modules
            .contains(&"research-writer-1.0.0.module.json".to_owned())
    );
    let report = project.check_references().expect("references");
    assert_eq!(report.module_count, 1);

    project
        .save_workflow("echo-one", &echo_workflow("echo-one"))
        .expect("workflow");
    project.copy_workflow("echo-one", "echo-two").expect("copy");
    assert_eq!(project.manifest().workflows.len(), 2);
    project.delete_workflow("echo-one").expect("delete");
    assert_eq!(project.manifest().workflows, vec!["echo-two.workflow.json"]);

    // Reopening reconciles the on-disk file list.
    let reopened = AuthoringProject::open(&root).expect("reopen");
    assert_eq!(reopened.manifest().workflows.len(), 1);
    assert_eq!(reopened.manifest().modules.len(), 1);
    std::fs::remove_dir_all(&root).expect("cleanup");
}

#[test]
fn snapshots_are_immutable_and_survive_later_edits() {
    let root = create_temp_root("snapshots");
    let mut project = AuthoringProject::create(&root, "snapshot-project").expect("create");
    project
        .save_workflow("echo-one", &echo_workflow("echo-one"))
        .expect("save");
    let snapshot_path = project.snapshot("v1").expect("snapshot");
    assert!(
        snapshot_path
            .join("workflows")
            .join("echo-one.workflow.json")
            .exists()
    );

    // The same snapshot version cannot be overwritten.
    assert_eq!(
        project.snapshot("v1").expect_err("immutable").code(),
        "project_snapshot_exists"
    );

    // Deleting the live workflow leaves the snapshot untouched.
    project.delete_workflow("echo-one").expect("delete");
    assert!(
        snapshot_path
            .join("workflows")
            .join("echo-one.workflow.json")
            .exists()
    );
    project.snapshot("v2").expect("second snapshot");
    assert_eq!(project.manifest().snapshots, vec!["v1", "v2"]);
    std::fs::remove_dir_all(&root).expect("cleanup");
}

#[test]
fn export_and_import_round_trip_the_authoring_tree() {
    let root = create_temp_root("export-src");
    let bundle = temp_root("export-bundle");
    let imported = temp_root("import-dst");
    let mut project = AuthoringProject::create(&root, "bundle-project").expect("create");
    project
        .save_workflow("echo-one", &echo_workflow("echo-one"))
        .expect("save");
    project.export_bundle(&bundle).expect("export");
    let restored = AuthoringProject::import_bundle(&bundle, &imported).expect("import");
    let report = restored.check_references().expect("references");
    assert_eq!(report.workflow_checks.len(), 1);
    assert_eq!(restored.manifest().name, "bundle-project");
    for dir in [root, bundle, imported] {
        std::fs::remove_dir_all(dir).expect("cleanup");
    }
}

#[test]
fn authoring_project_never_contains_runtime_run_data() {
    let root = create_temp_root("separation");
    let mut project = AuthoringProject::create(&root, "separation-project").expect("create");
    project
        .save_workflow("echo-one", &echo_workflow("echo-one"))
        .expect("save");

    // The project tree contains only authoring artifacts. No run store,
    // journal or checkpoint directory is ever created by project APIs.
    let mut all_paths = Vec::new();
    collect_json_files(&root, &mut all_paths);
    assert!(
        all_paths
            .iter()
            .all(|name| name.to_lowercase().ends_with(".json"))
    );
    assert!(!all_paths.iter().any(|name| {
        name.contains("run-record") || name.contains("replay-bundle") || name.contains("journal")
    }));
    std::fs::remove_dir_all(&root).expect("cleanup");
}

fn collect_json_files(dir: &std::path::Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let entry = entry.expect("entry");
        let path = entry.path();
        if path.is_dir() {
            collect_json_files(&path, out);
        } else {
            out.push(path.file_name().unwrap().to_string_lossy().to_string());
        }
    }
}

fn handoff_orchestration(id: &str) -> String {
    format!(
        r#"{{
  "format": "agentflow.orchestration.experimental",
  "format_version": 1,
  "id": "{id}",
  "version": "1.0.0",
  "entry_task": "research tides",
  "agents": [
    {{"node": "researcher", "definition": "researcher", "version": "1.0.0", "instance_name": "researcher-inst", "capabilities": []}},
    {{"node": "writer", "definition": "writer", "version": "1.0.0", "instance_name": "writer-inst", "capabilities": []}}
  ],
  "steps": [
    {{"id": "t1", "kind": "task", "agent": "researcher", "input": "research tides", "max_turns": 8}},
    {{"id": "t2", "kind": "task", "agent": "writer", "input": {{"from": "t1", "port": "result"}}, "max_turns": 8}},
    {{"id": "seq1", "kind": "sequence", "chain": ["t1", "t2"]}}
  ],
  "edges": [
    {{"from_step": "t1", "from_port": "result", "to_step": "t2", "to_port": "task",
      "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}}
  ],
  "budget": {{"max_delegations": 16, "max_depth": 4, "max_tasks": 32,
             "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}}
}}"#
    )
}

#[test]
fn orchestration_assets_save_reopen_validate_and_delete() {
    let root = create_temp_root("orch-assets");
    let mut project = AuthoringProject::create(&root, "team-assets").expect("create");
    let path = project
        .save_orchestration("team-handoff", &handoff_orchestration("team-handoff"))
        .expect("save");
    assert!(path.ends_with("team-handoff.orchestration.json"));
    assert_eq!(project.manifest().orchestrations.len(), 1);

    // Reopen reconciles the orchestrations directory into the manifest.
    let reopened = AuthoringProject::open(&root).expect("reopen");
    assert_eq!(reopened.manifest().orchestrations.len(), 1);
    let references = reopened.check_references().expect("reference check");
    assert_eq!(references.orchestration_count, 1);

    // An invalid document is refused before anything is written.
    let bad = project.save_orchestration("bad", "{\"format\": \"wrong\"}");
    assert!(bad.is_err());

    // Path-escape names are rejected.
    assert!(
        project
            .save_orchestration("../escape", &handoff_orchestration("x"))
            .is_err()
    );

    // Delete removes the file and reconciles the manifest.
    project
        .delete_orchestration("team-handoff")
        .expect("delete");
    assert!(project.manifest().orchestrations.is_empty());
    std::fs::remove_dir_all(&root).expect("cleanup");
}

#[test]
fn orchestration_assets_travel_through_snapshot_and_export() {
    let root = create_temp_root("orch-snapshot");
    let export_root = temp_root("orch-export");
    let mut project = AuthoringProject::create(&root, "team-snap").expect("create");
    project
        .save_orchestration("team-handoff", &handoff_orchestration("team-handoff"))
        .expect("save");

    // An immutable snapshot copies the orchestrations tree.
    let snapshot_path = project.snapshot("v1").expect("snapshot");
    assert!(
        snapshot_path
            .join("orchestrations")
            .join("team-handoff.orchestration.json")
            .exists()
    );

    // Export/import round-trips the orchestration through full validation.
    project.export_bundle(&export_root).expect("export");
    let imported =
        AuthoringProject::import_bundle(&export_root, temp_root("orch-imported")).expect("import");
    assert_eq!(imported.manifest().orchestrations.len(), 1);
    let references = imported.check_references().expect("reference check");
    assert_eq!(references.orchestration_count, 1);

    std::fs::remove_dir_all(&root).expect("cleanup root");
    std::fs::remove_dir_all(&export_root).expect("cleanup export");
}

#[test]
fn saving_an_orchestration_creates_no_runtime_state() {
    let root = create_temp_root("orch-no-runtime");
    let mut project = AuthoringProject::create(&root, "team-static").expect("create");
    project
        .save_orchestration("team-handoff", &handoff_orchestration("team-handoff"))
        .expect("save");
    // The project tree contains only authoring artifacts; no run/store directory.
    let entries: Vec<String> = std::fs::read_dir(&root)
        .expect("read root")
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(entries.contains(&"orchestrations".to_owned()));
    assert!(
        !entries
            .iter()
            .any(|name| name.contains("run") || name.contains("store"))
    );
    std::fs::remove_dir_all(&root).expect("cleanup");
}
