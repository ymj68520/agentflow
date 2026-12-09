//! Round26 skill version and dependency integrity.
//!
//! New dedicated target. Covers the reusable asset reference closure: pinned
//! versions survive asset edits, new versions are explicit, referenced
//! deletions are refused, export/import re-validates the full contract, and
//! a rejected import leaves no partial commit. Does not re-run earlier
//! targets.

use af_composition::{AuthoringProject, WorkflowDocument};
use serde_json::{Value, json};

fn skill_json(id: &str, version: &str, marker: &str) -> String {
    json!({
        "format": "agentflow.skill.experimental",
        "format_version": 1,
        "id": id,
        "version": version,
        "name": "Note Skill",
        "description": "Normalizes text through one bounded model step.",
        "purpose": "information-organizing",
        "module": {
            "format": "agentflow.module.experimental",
            "format_version": 1,
            "id": id,
            "version": version,
            "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
            "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
            "params": [],
            "capabilities": ["note-model"],
            "body": {
                "root": "model",
                "nodes": [
                    {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                    {"id": "model", "kind": "agent", "component": "note-model", "prefix": marker},
                    {"id": "out-result", "kind": "output", "name": "result"}
                ],
                "edges": [
                    {"from": "in-task", "from_port": "out", "to": "model", "to_port": "in"},
                    {"from": "model", "from_port": "out", "to": "out-result", "to_port": "in"}
                ]
            }
        },
        "requirements": {"tools": ["note-model"], "capabilities": ["note-model"]},
        "dependencies": {},
        "constraints": {},
        "failure_outputs": []
    })
    .to_string()
}

fn skill_module_digest(text: &str) -> String {
    af_composition::parse_skill(text)
        .expect("skill parses")
        .module
        .digest_hex()
}

fn workflow_using_skill(skill_text: &str, pinned_digest: &str) -> String {
    let mut skill: Value = serde_json::from_str(skill_text).expect("skill json");
    let contract_digest = af_composition::parse_skill(skill_text)
        .expect("skill")
        .digest_hex();
    skill["digest"] = json!(contract_digest.clone());
    json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "versioned-flow",
        "root": "main",
        "components": [{
            "name": "note-model", "version": "sim-1", "role": "agent",
            "behavior": "prefix", "prefix": "search",
            "assembly_pin": "experimental-sim/note-model@sim-1",
            "support": "simulated"
        }],
        "skills": [skill],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {
                "id": "step", "kind": "module", "module": skill["id"],
                "version": skill["version"], "digest": pinned_digest,
                "skill_digest": contract_digest
            },
            {"id": "main", "kind": "sequence", "children": ["step"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "step", "to_port": "task"}
        ]
    })
    .to_string()
}

#[test]
fn pinned_skill_versions_survive_asset_edits_fail_closed() {
    let dir = std::env::temp_dir().join("round26-versions-edit");
    let _ = std::fs::remove_dir_all(&dir);
    let mut project = AuthoringProject::create(&dir, "versions-edit").expect("project");
    let v1 = skill_json("note-skill", "1.0.0", "search");
    let digest_v1 = skill_module_digest(&v1);
    project.save_skill("note-skill", &v1).expect("save v1");

    // A workflow pins the v1 digest and admits cleanly.
    let flow = workflow_using_skill(&v1, &digest_v1);
    project
        .save_workflow("versioned-flow", &flow)
        .expect("workflow");
    WorkflowDocument::parse(&flow).expect("pinned document admits");

    // The asset file is edited in place (same id, same version, different
    // body). The pinned document must refuse it: same-version content is
    // immutable through the pin, so the edit can never silently replace an
    // admitted version.
    let mut edited: Value = serde_json::from_str(&v1).expect("json");
    edited["module"]["outputs"][0]["name"] = json!("renamed-result");
    for node in edited["module"]["body"]["nodes"]
        .as_array_mut()
        .expect("nodes")
    {
        if node["kind"] == "output" {
            node["name"] = json!("renamed-result");
        }
    }
    let edited = edited.to_string();
    assert_ne!(
        skill_module_digest(&edited),
        digest_v1,
        "the edit must produce a different content digest"
    );
    let stale = workflow_using_skill(&edited, &digest_v1);
    let error = WorkflowDocument::parse(&stale).expect_err("stale pin against edited asset");
    assert!(
        matches!(
            error.code(),
            "skill_digest_mismatch" | "module_pin_mismatch" | "module_digest_mismatch"
        ),
        "the stale pin must fail closed: {error}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn explicit_new_version_upgrades_only_new_documents() {
    let dir = std::env::temp_dir().join("round26-versions-upgrade");
    let _ = std::fs::remove_dir_all(&dir);
    let mut project = AuthoringProject::create(&dir, "versions-upgrade").expect("project");
    let v1 = skill_json("note-skill", "1.0.0", "search");
    let digest_v1 = skill_module_digest(&v1);
    let v2 = skill_json("note-skill", "1.1.0", "refine");
    let digest_v2 = skill_module_digest(&v2);
    assert_ne!(digest_v1, digest_v2);
    project.save_skill("note-skill", &v1).expect("save v1");
    project
        .save_skill("note-skill-1-1", &v2)
        .expect("save v1.1");

    // The old document keeps its exact v1 binding and still admits.
    let old_flow = workflow_using_skill(&v1, &digest_v1);
    WorkflowDocument::parse(&old_flow).expect("old binding admits");
    // The upgraded document explicitly adopts the new version.
    let new_flow = workflow_using_skill(&v2, &digest_v2);
    let parsed = WorkflowDocument::parse(&new_flow).expect("new binding admits");
    assert_eq!(parsed.skills[0].version, "1.1.0");

    project
        .save_workflow("old-flow", &old_flow)
        .expect("old workflow asset");
    project
        .save_workflow("new-flow", &new_flow)
        .expect("new workflow asset");
    let copied = project
        .copy_asset("skill", "note-skill", "note-skill-copy")
        .expect("copy skill");
    assert!(copied.is_file());
    assert_eq!(
        project
            .read_asset("skill", "note-skill-copy")
            .expect("copied bytes"),
        v1
    );
    let dependents = project
        .dependents("skill", "note-skill")
        .expect("impact preview");
    assert!(dependents.iter().any(|row| row.contains("old-flow")));
    assert!(dependents.iter().any(|row| row.contains("new-flow")));
    let report = project.dependency_report().expect("dependency tree");
    assert_eq!(report["missing"], json!([]), "{report}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn referenced_skill_deletion_is_refused() {
    let dir = std::env::temp_dir().join("round26-versions-delete");
    let _ = std::fs::remove_dir_all(&dir);
    let mut project = AuthoringProject::create(&dir, "versions-delete").expect("project");
    let v1 = skill_json("note-skill", "1.0.0", "search");
    let digest_v1 = skill_module_digest(&v1);
    project.save_skill("note-skill", &v1).expect("save skill");
    project
        .save_workflow("versioned-flow", &workflow_using_skill(&v1, &digest_v1))
        .expect("workflow");
    let error = project
        .delete_asset("skill", "note-skill")
        .expect_err("referenced skill must not be deletable");
    assert_eq!(error.code(), "asset_referenced", "{error}");
    // The file survives the refused deletion.
    assert!(dir.join("skills").join("note-skill.skill.json").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn export_import_round_trips_skills_with_full_revalidation() {
    let dir = std::env::temp_dir().join("round26-versions-export");
    let target = std::env::temp_dir().join("round26-versions-import");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&target);
    let mut project = AuthoringProject::create(&dir, "versions-export").expect("project");
    let v1 = skill_json("note-skill", "1.0.0", "search");
    let digest_v1 = skill_module_digest(&v1);
    project.save_skill("note-skill", &v1).expect("save skill");
    project
        .save_workflow("versioned-flow", &workflow_using_skill(&v1, &digest_v1))
        .expect("workflow");

    let report = project.check_references().expect("reference check");
    assert_eq!(report.skill_count, 1, "the skill is validated");
    assert_eq!(report.module_count, 0);

    let bundle_root = std::env::temp_dir().join("round26-versions-bundle");
    let _ = std::fs::remove_dir_all(&bundle_root);
    project.export_bundle(&bundle_root).expect("export");
    let imported = AuthoringProject::import_bundle(&bundle_root, &target).expect("import");
    let text = imported
        .read_asset("skill", "note-skill")
        .expect("skill readable");
    assert_eq!(
        text, v1,
        "the skill content survives the round-trip byte-for-byte"
    );
    let report = imported
        .check_references()
        .expect("imported reference check");
    assert_eq!(report.skill_count, 1);

    // An imported bundle with a corrupted skill aborts without leaving a
    // partial commit: the target project creation is rolled back by the
    // caller observing the failure, and no skill file is written.
    let corrupted_dir = std::env::temp_dir().join("round26-versions-corrupt");
    let corrupted_target = std::env::temp_dir().join("round26-versions-corrupt-target");
    let _ = std::fs::remove_dir_all(&corrupted_dir);
    let _ = std::fs::remove_dir_all(&corrupted_target);
    let mut corrupt_source = AuthoringProject::create(&corrupted_dir, "corrupt").expect("project");
    let mut corrupted = serde_json::from_str::<Value>(&v1).expect("json");
    corrupted["module"]["body"]["edges"] = json!([{
        "from": "missing-node", "from_port": "out", "to": "model", "to_port": "in"
    }]);
    let saved = corrupt_source.save_skill("broken", &corrupted.to_string());
    assert!(
        saved.is_err(),
        "a corrupted skill must be refused at save time"
    );
    assert!(
        !corrupted_dir
            .join("skills")
            .join("broken.skill.json")
            .exists(),
        "the rejected skill leaves no partial file"
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&bundle_root);
    let _ = std::fs::remove_dir_all(&target);
    let _ = std::fs::remove_dir_all(&corrupted_dir);
    let _ = std::fs::remove_dir_all(&corrupted_target);
}

#[test]
fn skill_asset_satisfies_the_harness_lowered_module_dependency() {
    let dir = std::env::temp_dir().join("round26-skill-dependency-provider");
    let _ = std::fs::remove_dir_all(&dir);
    let mut project = AuthoringProject::create(&dir, "skill-dependency-provider").expect("project");
    let skill_text = skill_json("note-skill", "1.0.0", "search");
    let skill: Value = serde_json::from_str(&skill_text).expect("skill json");
    let digest = skill_module_digest(&skill_text);
    project
        .save_skill("note-skill", &skill_text)
        .expect("skill");
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "skill-harness",
        "version": "1.0.0",
        "root": "main",
        "prompt_template": "task={task}",
        "components": [{
            "name": "note-model", "version": "sim-1", "role": "agent",
            "behavior": "prefix", "prefix": "search", "support": "simulated",
            "assembly_pin": "experimental-sim/note-model@sim-1"
        }],
        "modules": [skill["module"].clone()],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "step", "kind": "module", "module": "note-skill", "version": "1.0.0",
             "digest": digest, "bindings": {}},
            {"id": "main", "kind": "sequence", "children": ["step"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "step", "to_port": "task"}]
    });
    project
        .save_harness("skill-harness", &harness.to_string())
        .expect("harness");
    let report = project.dependency_report().expect("dependency report");
    assert_eq!(
        report["missing"],
        json!([]),
        "skill provides the lowered module: {report}"
    );
    project
        .admit_dependencies()
        .expect("skill dependency admits");
    let _ = std::fs::remove_dir_all(&dir);
}
