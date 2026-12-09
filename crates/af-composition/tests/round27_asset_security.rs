//! Round27 immutable authoring assets, dual Skill pins and atomic import.
//! New dedicated target; no legacy test is included.

use af_composition::{AuthoringProject, WorkflowDocument};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("round27-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    path
}

fn skill_json(id: &str, description: &str) -> Value {
    json!({
        "format": "agentflow.skill.experimental",
        "format_version": 1,
        "id": id,
        "version": "1.0.0",
        "name": "Local Data Skill",
        "description": description,
        "purpose": "bounded-local-data",
        "module": {
            "format": "agentflow.module.experimental",
            "format_version": 1,
            "id": id,
            "version": "1.0.0",
            "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
            "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
            "params": [{"name": "tone", "value_type": "string", "default": "concise"}],
            "capabilities": ["note-model"],
            "body": {
                "root": "model",
                "nodes": [
                    {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                    {"id": "in-tone", "kind": "input", "name": "tone", "value_type": "string"},
                    {"id": "model", "kind": "agent", "component": "note-model", "prefix": "thought"},
                    {"id": "out-result", "kind": "output", "name": "result"}
                ],
                "edges": [
                    {"from": "in-task", "from_port": "out", "to": "model", "to_port": "in"},
                    {"from": "in-tone", "from_port": "out", "to": "model", "to_port": "context"},
                    {"from": "model", "from_port": "out", "to": "out-result", "to_port": "in"}
                ]
            }
        },
        "requirements": {"models": [], "tools": ["note-model"], "capabilities": ["note-model"]},
        "dependencies": {},
        "constraints": {},
        "failure_outputs": []
    })
}

fn contract_digest(skill: &Value) -> String {
    af_composition::parse_skill(&skill.to_string())
        .expect("skill")
        .digest_hex()
}

fn module_digest(skill: &Value) -> String {
    af_composition::parse_skill(&skill.to_string())
        .expect("skill")
        .module
        .digest_hex()
}

fn sealed(mut skill: Value) -> Value {
    let digest = contract_digest(&skill);
    skill["digest"] = json!(digest);
    skill
}

fn components() -> Value {
    json!([{
        "name": "note-model", "version": "sim-1", "role": "agent",
        "behavior": "prefix", "prefix": "thought",
        "assembly_pin": "experimental-sim/note-model@sim-1", "support": "simulated"
    }])
}

fn instance(id: &str, skill: &Value, tone: &str) -> Value {
    json!({
        "id": id,
        "kind": "module",
        "module": skill["id"],
        "version": skill["version"],
        "digest": module_digest(skill),
        "skill_digest": contract_digest(skill),
        "bindings": {"tone": tone}
    })
}

fn direct_workflow(skill: &Value, tone: &str) -> Value {
    json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "round27-dual-pin",
        "root": "main",
        "components": components(),
        "skills": [sealed(skill.clone())],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            instance("step", skill, tone),
            {"id": "main", "kind": "sequence", "children": ["step"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "step", "to_port": "task"}]
    })
}

fn tool_json() -> Value {
    json!({
        "format": "agentflow.tool-definition.experimental",
        "tool_id": "local-search",
        "version": "1.0.0",
        "implementation_id": "local-search",
        "implementation_version": "1.0.0",
        "implementation_pin": "experimental-adapter/local-search@1.0.0",
        "implementation_digest": "a".repeat(64),
        "params": [{"name": "text", "value_type": "string", "required": true, "max_bytes": 1024}],
        "returns": {"value_type": "string", "max_bytes": 2048},
        "capabilities": ["local_data_read"],
        "side_effect": "pure",
        "max_request_bytes": 4096,
        "host_binding": "in-process-worker",
        "failure_types": ["adapter_bad_parameters"],
        "max_execution_ms": 1000
    })
}

fn tree_bytes(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, rows: &mut Vec<(String, Vec<u8>)>) {
        let mut entries = std::fs::read_dir(dir)
            .expect("directory")
            .map(|entry| entry.expect("entry").path())
            .collect::<Vec<_>>();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(root, &path, rows);
            } else {
                rows.push((
                    path.strip_prefix(root)
                        .expect("relative")
                        .to_string_lossy()
                        .into_owned(),
                    std::fs::read(&path).expect("bytes"),
                ));
            }
        }
    }
    let mut rows = Vec::new();
    walk(root, root, &mut rows);
    rows
}

#[test]
fn sealed_same_version_skill_module_and_tool_assets_are_immutable() {
    let root = temp("immutable");
    let mut project = AuthoringProject::create(&root, "immutable").expect("project");
    let skill = skill_json("local-skill", "original");
    let text = skill.to_string();
    project
        .save_skill("local-skill", &text)
        .expect("save skill");
    project
        .save_skill("local-skill", &text)
        .expect("idempotent save");
    let original = project
        .read_asset("skill", "local-skill")
        .expect("original");
    let changed = skill_json("local-skill", "changed").to_string();
    assert_eq!(
        project
            .save_skill("local-skill", &changed)
            .expect_err("same-version overwrite")
            .code(),
        "skill_version_conflict"
    );
    assert_eq!(
        project
            .read_asset("skill", "local-skill")
            .expect("preserved"),
        original
    );

    let module = skill["module"].clone().to_string();
    project
        .save_module("local-skill-1.0.0", &module)
        .expect("module");
    let mut edited_module = skill["module"].clone();
    edited_module["capabilities"] = json!(["note-model", "changed-capability"]);
    assert_eq!(
        project
            .save_module("local-skill-1.0.0", &edited_module.to_string())
            .expect_err("module overwrite")
            .code(),
        "module_version_conflict"
    );

    let tool = tool_json().to_string();
    project.save_tool("local-search-v1", &tool).expect("tool");
    project
        .save_tool("local-search-v1", &tool)
        .expect("tool idempotent");
    let mut changed_tool = tool_json();
    changed_tool["max_request_bytes"] = json!(8192);
    assert_eq!(
        project
            .save_tool("local-search-v1", &changed_tool.to_string())
            .expect_err("tool overwrite")
            .code(),
        "tool_version_conflict"
    );
    assert_eq!(
        project
            .read_asset("tool", "local-search-v1")
            .expect("tool preserved"),
        tool
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn sealed_agent_profile_and_harness_versions_are_immutable_but_drafts_remain_editable() {
    let root = temp("sealed-other-assets");
    let mut project = AuthoringProject::create(&root, "sealed-other-assets").expect("project");
    let agent = json!({
        "format": "agentflow.agent-asset.experimental",
        "id": "agent-a",
        "version": "1.0.0",
        "definition_digest": "a".repeat(64)
    });
    project
        .save_agent("agent-a", &agent.to_string())
        .expect("agent");
    let mut changed_agent = agent.clone();
    changed_agent["definition_digest"] = json!("b".repeat(64));
    assert_eq!(
        project
            .save_agent("agent-a", &changed_agent.to_string())
            .expect_err("sealed Agent replacement")
            .code(),
        "agent_version_conflict"
    );
    assert_eq!(
        project
            .read_asset("agent", "agent-a")
            .expect("agent preserved"),
        agent.to_string()
    );

    let profile = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "profile-a",
        "profile_version": "1.0.0",
        "profile_digest": "c".repeat(64)
    });
    project
        .save_profile("profile-a", &profile.to_string())
        .expect("profile");
    let mut changed_profile = profile.clone();
    changed_profile["profile_digest"] = json!("d".repeat(64));
    assert_eq!(
        project
            .save_profile("profile-a", &changed_profile.to_string())
            .expect_err("sealed Profile replacement")
            .code(),
        "profile_version_conflict"
    );

    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "harness-a",
        "version": "1.0.0",
        "seal_digest": "e".repeat(64)
    });
    project
        .save_harness("harness-a", &harness.to_string())
        .expect("harness");
    let mut changed_harness = harness.clone();
    changed_harness["seal_digest"] = json!("f".repeat(64));
    assert_eq!(
        project
            .save_harness("harness-a", &changed_harness.to_string())
            .expect_err("sealed Harness replacement")
            .code(),
        "harness_version_conflict"
    );

    let draft = json!({
        "format": "agentflow.user-harness.experimental",
        "id": "draft-a",
        "version": "1.0.0",
        "nodes": []
    });
    project
        .save_harness("draft-a", &draft.to_string())
        .expect("draft");
    let mut edited_draft = draft.clone();
    edited_draft["description"] = json!("draft edit, not a sealed replacement");
    project
        .save_harness("draft-a", &edited_draft.to_string())
        .expect("drafts remain separately editable");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn import_publishes_atomically_and_corrupt_last_asset_changes_neither_project() {
    let source = temp("import-source");
    let bundle = temp("import-bundle");
    let target = temp("import-target");
    let mut project = AuthoringProject::create(&source, "import-source").expect("source");
    project
        .save_skill(
            "local-skill",
            &skill_json("local-skill", "original").to_string(),
        )
        .expect("valid early skill");
    project
        .save_tool("local-search-v1", &tool_json().to_string())
        .expect("valid tool");
    let source_before = tree_bytes(&source);
    project.export_bundle(&bundle).expect("export typed assets");
    let bundle_before = tree_bytes(&bundle);

    let manifest_path = bundle.join("manifest.json");
    let mut manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).expect("manifest"))
            .expect("manifest json");
    manifest["run_configs"] = json!(["broken.runconfig.json"]);
    std::fs::write(&manifest_path, manifest.to_string()).expect("corrupt manifest");
    std::fs::write(
        bundle.join("run-configs/broken.runconfig.json"),
        "{not-json",
    )
    .expect("corrupt last asset");
    let error =
        AuthoringProject::import_bundle(&bundle, &target).expect_err("last asset must fail");
    assert!(
        matches!(
            error.code(),
            "project_asset_rejected" | "project_json_rejected" | "run_config_rejected"
        ),
        "{error}"
    );
    assert!(
        !target.exists(),
        "failed import created a partial target: {target:?}"
    );
    assert_eq!(
        tree_bytes(&source),
        source_before,
        "original project changed"
    );

    // A clean exported bundle, including its ToolDefinition, imports successfully.
    let clean_target = temp("import-clean-target");
    let clean_bundle = bundle_before_path(&bundle, &bundle_before);
    let clean = AuthoringProject::import_bundle(&clean_bundle, &clean_target)
        .expect("clean typed-asset bundle imports");
    assert_eq!(
        clean
            .read_asset("tool", "local-search-v1")
            .expect("restored tool"),
        tool_json().to_string()
    );
    let _ = std::fs::remove_dir_all(source);
    let _ = std::fs::remove_dir_all(bundle);
    let _ = std::fs::remove_dir_all(target);
    let _ = std::fs::remove_dir_all(clean_target);
    let _ = std::fs::remove_dir_all(clean_bundle);
}

// Restore only the files changed by the negative case into a separate clean
// directory, without running any interpreter/build tool from that directory.
fn bundle_before_path(bundle: &Path, before: &[(String, Vec<u8>)]) -> PathBuf {
    let clean = temp("import-clean-bundle");
    for (relative, bytes) in before {
        let path = clean.join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("parent");
        std::fs::write(path, bytes).expect("restore bundle bytes");
    }
    let _ = bundle;
    clean
}

fn wrapper_module(skill: &Value, pin: Option<&str>) -> Value {
    let mut nested = instance("nested", skill, "formal");
    match pin {
        Some(pin) => nested["skill_digest"] = json!(pin),
        None => {
            nested
                .as_object_mut()
                .expect("instance")
                .remove("skill_digest");
        }
    }
    json!({
        "format": "agentflow.module.experimental",
        "format_version": 1,
        "id": "ordinary-wrapper",
        "version": "1.0.0",
        "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
        "outputs": [],
        "params": [],
        "capabilities": ["note-model"],
        "body": {
            "root": "nested",
            "nodes": [
                {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                nested
            ],
            "edges": [{"from": "in-task", "from_port": "out", "to": "nested", "to_port": "task"}]
        }
    })
}

fn wrapper_workflow(skill: &Value, wrapper: &Value) -> Value {
    let wrapper_digest = af_composition::parse_module(&wrapper.to_string())
        .expect("wrapper")
        .digest_hex();
    json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "round27-ordinary-wrapper",
        "root": "top",
        "components": components(),
        "modules": [wrapper],
        "skills": [sealed(skill.clone())],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "top", "kind": "module", "module": "ordinary-wrapper", "version": "1.0.0", "digest": wrapper_digest}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "top", "to_port": "task"}]
    })
}

#[test]
fn ordinary_module_skill_references_require_dual_pins_and_plain_pins_are_rejected() {
    let skill = skill_json("inner-skill", "original");
    let valid = wrapper_workflow(
        &skill,
        &wrapper_module(&skill, Some(&contract_digest(&skill))),
    );
    WorkflowDocument::parse(&valid.to_string()).expect("dual-pinned nested Skill");
    let missing = wrapper_workflow(&skill, &wrapper_module(&skill, None));
    assert_eq!(
        WorkflowDocument::parse(&missing.to_string())
            .expect_err("missing contract pin")
            .code(),
        "skill_contract_pin_missing"
    );
    let wrong = wrapper_workflow(&skill, &wrapper_module(&skill, Some(&"0".repeat(64))));
    assert_eq!(
        WorkflowDocument::parse(&wrong.to_string())
            .expect_err("wrong contract pin")
            .code(),
        "skill_contract_digest_mismatch"
    );
    let mut top = wrapper_workflow(
        &skill,
        &wrapper_module(&skill, Some(&contract_digest(&skill))),
    );
    top["nodes"][1]["skill_digest"] = json!(contract_digest(&skill));
    assert_eq!(
        WorkflowDocument::parse(&top.to_string())
            .expect_err("plain module cannot carry skill pin")
            .code(),
        "skill_contract_pin_on_plain_module"
    );
}

#[test]
fn skill_binding_digest_covers_full_contract_nested_occurrences_and_parameters() {
    let original = skill_json("local-skill", "original");
    let formal = WorkflowDocument::parse(&direct_workflow(&original, "formal").to_string())
        .expect("formal document");
    let brief = WorkflowDocument::parse(&direct_workflow(&original, "brief").to_string())
        .expect("brief document");
    assert_ne!(formal.skill_binding_digest, brief.skill_binding_digest);
    let mut edited = original.clone();
    edited["description"] = json!("contract-only edit");
    let edited_doc = WorkflowDocument::parse(&direct_workflow(&edited, "formal").to_string())
        .expect("edited contract document");
    assert_ne!(formal.skill_binding_digest, edited_doc.skill_binding_digest);
    assert_eq!(module_digest(&original), module_digest(&edited));
}
