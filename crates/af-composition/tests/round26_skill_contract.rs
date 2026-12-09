//! Round26 reusable skill contract and composition lowering.
//!
//! New dedicated target. Covers the unified asset model (stable id, version,
//! content digest, typed ports, parameters, requirements, dependencies,
//! constraints, failure contract, origin map), the lowering of skills into
//! the existing module expansion, multi-reference and nested references with
//! distinct occurrences, and the fail-closed rejections (recursion, unknown
//! references, digest pins, version conflicts). Does not re-run earlier
//! targets.

use af_composition::{
    CompileWorld, SkillDefinition, SkillLibrary, WorkflowDocument, inspect_document, parse_skill,
    skill_to_json,
};
use serde_json::{Value, json};

fn skill_body(component: &str, extra_instance: Option<Value>) -> Value {
    let mut nodes = vec![
        json!({"id": "in-task", "kind": "input", "name": "task", "value_type": "string"}),
        json!({"id": "in-tone", "kind": "input", "name": "tone", "value_type": "string"}),
        json!({"id": "model", "kind": "agent", "component": component, "prefix": "search"}),
        json!({"id": "out-result", "kind": "output", "name": "result"}),
    ];
    let mut edges = vec![
        json!({"from": "in-task", "from_port": "out", "to": "model", "to_port": "in"}),
        json!({"from": "in-tone", "from_port": "out", "to": "model", "to_port": "context"}),
        json!({"from": "model", "from_port": "out", "to": "out-result", "to_port": "in"}),
    ];
    if let Some(instance) = extra_instance {
        let instance_id = instance["id"].as_str().expect("instance id").to_owned();
        nodes.insert(3, instance);
        edges.insert(
            2,
            json!({"from": "model", "from_port": "out", "to": instance_id, "to_port": "task"}),
        );
        edges.insert(
            3,
            json!({"from": instance_id, "from_port": "result", "to": "out-result", "to_port": "in"}),
        );
        // The control tree must reach every node: wrap the linear chain in a
        // sequence root.
        nodes.push(json!({
            "id": "body-root", "kind": "sequence", "children": ["model", instance_id]
        }));
        return json!({
            "root": "body-root",
            "nodes": nodes,
            "edges": edges,
        });
    }
    json!({
        "root": "model",
        "nodes": nodes,
        "edges": edges,
    })
}

fn organize_skill(id: &str, version: &str) -> Value {
    json!({
        "format": "agentflow.skill.experimental",
        "format_version": 1,
        "id": id,
        "version": version,
        "name": "Organize Text",
        "description": "Normalizes free text into a structured note through one bounded model step.",
        "purpose": "information-organizing",
        "module": {
            "format": "agentflow.module.experimental",
            "format_version": 1,
            "id": id,
            "version": version,
            "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
            "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
            "params": [{"name": "tone", "value_type": "string", "default": "concise"}],
            "capabilities": ["note-model"],
            "body": skill_body("note-model", None),
        },
        "requirements": {
            "models": ["react-model"],
            "tools": ["note-model"],
            "capabilities": ["note-model"]
        },
        "dependencies": {
            "prompt": ["task-note"],
            "context": ["task"],
            "memory": ["session-notes"]
        },
        "constraints": {
            "max_turns": 8,
            "max_model_calls": 2,
            "max_tool_calls": 2,
            "effects": "read"
        },
        "failure_outputs": ["result"],
        "origin": {
            "document": "notes-flow",
            "nodes": ["model", "out-result"]
        }
    })
}

fn skill_module_digest(skill: &Value) -> String {
    let parsed: SkillDefinition = parse_skill(&skill.to_string()).expect("skill parses");
    parsed.module.digest_hex()
}

fn workflow_document<N, E>(skills: Vec<Value>, nodes: N, edges: E) -> String
where
    N: IntoIterator<Item = Value>,
    E: IntoIterator<Item = Value>,
{
    let nodes = nodes.into_iter().collect::<Vec<_>>();
    let edges = edges.into_iter().collect::<Vec<_>>();
    // Authoring tests seal through the same deterministic contract identity,
    // then attach both pins to each reference. The stale-pin negative tests
    // deliberately overwrite one digest afterwards/inline and keep the other.
    let mut skills = skills;
    // Nested pins are authoring content and therefore precede the outer
    // contract seal. One pass is sufficient for the acyclic fixtures; cyclic
    // fixtures are rejected before seal validation.
    let pin_targets = skills.clone();
    for skill in &mut skills {
        for node in skill["module"]["body"]["nodes"]
            .as_array_mut()
            .expect("body nodes")
        {
            if node["kind"] != "module" || node.get("skill_digest").is_some() {
                continue;
            }
            if let Some(target) = pin_targets.iter().find(|target| {
                target["id"] == node["module"] && target["version"] == node["version"]
            }) {
                let digest = parse_skill(&target.to_string())
                    .expect("target")
                    .digest_hex();
                node["skill_digest"] = json!(digest);
            }
        }
    }
    for skill in &mut skills {
        if skill["digest"].as_str().unwrap_or("").is_empty() {
            let digest = parse_skill(&skill.to_string()).expect("skill").digest_hex();
            skill["digest"] = json!(digest);
        }
    }
    let mut document = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "skill-contract-flow",
        "root": "main",
        "components": [{
            "name": "note-model",
            "version": "sim-1",
            "role": "agent",
            "behavior": "prefix",
            "support": "simulated",
            "prefix": "search",
            "assembly_pin": "experimental-sim/note-model@sim-1"
        }],
        "skills": skills,
        "nodes": nodes,
        "edges": edges,
    });
    let skill_rows = document["skills"].as_array().expect("skills").clone();
    let pin_nodes = |nodes: &mut Vec<Value>| {
        for node in nodes {
            if node["kind"] != "module" {
                continue;
            }
            if let Some(skill) = skill_rows
                .iter()
                .find(|skill| skill["id"] == node["module"] && skill["version"] == node["version"])
            {
                if node.get("skill_digest").is_none() {
                    node["skill_digest"] = skill["digest"].clone();
                }
            }
        }
    };
    pin_nodes(document["nodes"].as_array_mut().expect("nodes"));
    for skill in document["skills"].as_array_mut().expect("skills") {
        pin_nodes(
            skill["module"]["body"]["nodes"]
                .as_array_mut()
                .expect("body nodes"),
        );
    }
    document.to_string()
}

fn digest_env() -> (Value, String) {
    let skill = organize_skill("organize-text", "1.0.0");
    let digest = skill_module_digest(&skill);
    (skill, digest)
}

#[test]
fn skill_contract_identity_is_stable_and_content_sensitive() {
    let skill: SkillDefinition =
        parse_skill(&organize_skill("organize-text", "1.0.0").to_string()).expect("valid skill");
    let digest = skill.digest_hex();
    assert_eq!(digest, skill.digest_hex(), "digest must be deterministic");
    assert_eq!(skill.ref_token(), "organize-text@1.0.0");
    assert_eq!(skill.module.digest_hex().len(), 64);

    let reparsed = parse_skill(&skill_to_json(&skill)).expect("canonical round-trip");
    assert_eq!(
        reparsed.digest_hex(),
        digest,
        "canonical text must reparse identically"
    );

    let mut changed_body = organize_skill("organize-text", "1.0.0");
    changed_body["module"]["capabilities"] = json!(["note-model", "extra"]);
    let changed: SkillDefinition = parse_skill(&changed_body.to_string()).expect("still valid");
    assert_ne!(
        changed.digest_hex(),
        digest,
        "a body change must produce a different content digest"
    );

    let mut changed_text = organize_skill("organize-text", "1.0.0");
    changed_text["description"] = json!("Different description.");
    let changed: SkillDefinition = parse_skill(&changed_text.to_string()).expect("still valid");
    assert_ne!(
        changed.digest_hex(),
        digest,
        "a contract field change must produce a different content digest"
    );
}

#[test]
fn skill_rejects_unsafe_contract_fields_fail_closed() {
    // A required tool that is not a module capability is a permission claim
    // and must be refused at authoring time.
    let mut skill = organize_skill("organize-text", "1.0.0");
    skill["requirements"]["tools"] = json!(["search", "network-send"]);
    let error = parse_skill(&skill.to_string()).expect_err("undeclared capability");
    assert_eq!(error.code(), "skill_capability_undeclared", "{error}");

    // A failure output must be a declared module output port.
    let mut skill = organize_skill("organize-text", "1.0.0");
    skill["failure_outputs"] = json!(["result", "missing-port"]);
    let error = parse_skill(&skill.to_string()).expect_err("unknown failure port");
    assert_eq!(error.code(), "skill_failure_port_unknown", "{error}");

    // Constraint bounds are validated, not trusted.
    let mut skill = organize_skill("organize-text", "1.0.0");
    skill["constraints"]["max_turns"] = json!(0);
    let error = parse_skill(&skill.to_string()).expect_err("zero turn bound");
    assert_eq!(error.code(), "skill_constraint_rejected", "{error}");

    // The reserved version token is refused.
    let skill = organize_skill("organize-text", "latest");
    let error = parse_skill(&skill.to_string()).expect_err("latest version");
    assert_eq!(error.code(), "skill_version_rejected", "{error}");

    // Effects declarations outside the closed vocabulary are refused.
    let mut skill = organize_skill("organize-text", "1.0.0");
    skill["constraints"]["effects"] = json!("admin");
    let error = parse_skill(&skill.to_string()).expect_err("unknown effects token");
    assert_eq!(error.code(), "skill_constraint_rejected", "{error}");
}

#[test]
fn skill_library_refuses_version_conflicts_and_resolves_pins() {
    let mut library = SkillLibrary::new();
    let first: SkillDefinition =
        parse_skill(&organize_skill("organize-text", "1.0.0").to_string()).expect("skill");
    library.register(first.clone()).expect("first register");
    // Idempotent identical re-registration is accepted.
    library
        .register(first.clone())
        .expect("identical re-register");

    let mut conflicting = first.clone();
    conflicting.description = "Different content, same version.".to_owned();
    let error = library.register(conflicting).expect_err("content conflict");
    assert_eq!(error.code(), "skill_version_conflict", "{error}");

    // A new version of the same id is a separate asset.
    let next: SkillDefinition =
        parse_skill(&organize_skill("organize-text", "2.0.0").to_string()).expect("skill v2");
    library.register(next).expect("new version");
    assert_eq!(library.len(), 2);

    let pinned = library
        .resolve_pin("organize-text", "1.0.0", &first.module.digest_hex())
        .expect("pin resolves");
    assert_eq!(pinned.id, "organize-text");
    let error = library
        .resolve_pin("organize-text", "1.0.0", "deadbeef")
        .expect_err("wrong digest");
    assert_eq!(error.code(), "skill_digest_mismatch", "{error}");
    let error = library
        .resolve_pin("unknown-skill", "1.0.0", &first.module.digest_hex())
        .expect_err("unknown skill");
    assert_eq!(error.code(), "skill_unknown", "{error}");
}

#[test]
fn document_with_skill_reference_expands_and_compiles() {
    let (skill, digest) = digest_env();
    let document = workflow_document(
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            json!({
                "id": "step-1",
                "kind": "module",
                "module": "organize-text",
                "version": "1.0.0",
                "digest": digest,
                "bindings": {"tone": "formal"}
            }),
            json!({"id": "main", "kind": "sequence", "children": ["step-1"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step-1", "to_port": "task"})],
    );
    let parsed = WorkflowDocument::parse(&document).expect("document parses");
    assert_eq!(parsed.skills.len(), 1);
    assert_eq!(parsed.skills[0].ref_token(), "organize-text@1.0.0");
    let skill_binding = parsed
        .skill_binding_digest
        .as_ref()
        .expect("skill binding digest present");
    assert_eq!(skill_binding.len(), 64);

    let provenance = parsed.provenance.as_ref().expect("expansion provenance");
    assert_eq!(provenance.instances.len(), 1, "one skill occurrence");
    let instance = &provenance.instances[0];
    assert_eq!(instance.instance_id, "step-1");
    assert_eq!(instance.module, "organize-text");
    assert_eq!(
        instance.bindings.get("tone").map(String::as_str),
        Some("formal"),
        "the skill instance parameter must reach the expansion record"
    );

    let world = CompileWorld::load().expect("compile world");
    let admission = inspect_document(&world, &parsed).expect("skill document compiles");
    assert!(
        !admission.plan_digest_hex().is_empty(),
        "the lowered plan must be published through the existing compiler"
    );
}

#[test]
fn same_skill_two_instances_keep_distinct_occurrences_and_parameters() {
    let (skill, digest) = digest_env();
    let document = workflow_document(
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            json!({
                "id": "left",
                "kind": "module",
                "module": "organize-text",
                "version": "1.0.0",
                "digest": digest,
                "bindings": {"tone": "formal"}
            }),
            json!({
                "id": "right",
                "kind": "module",
                "module": "organize-text",
                "version": "1.0.0",
                "digest": digest,
                "bindings": {"tone": "playful"}
            }),
            json!({"id": "main", "kind": "sequence", "children": ["left", "right"]}),
        ],
        vec![
            json!({"from": "task", "from_port": "out", "to": "left", "to_port": "task"}),
            json!({"from": "task", "from_port": "out", "to": "right", "to_port": "task"}),
        ],
    );
    let parsed = WorkflowDocument::parse(&document).expect("document parses");
    let provenance = parsed.provenance.as_ref().expect("expansion provenance");
    assert_eq!(provenance.instances.len(), 2, "two independent occurrences");
    let left = provenance
        .instances
        .iter()
        .find(|instance| instance.instance_id == "left")
        .expect("left occurrence");
    let right = provenance
        .instances
        .iter()
        .find(|instance| instance.instance_id == "right")
        .expect("right occurrence");
    assert_ne!(
        left.ordinal, right.ordinal,
        "occurrence ordinals are independent"
    );
    assert_eq!(
        left.bindings.get("tone").map(String::as_str),
        Some("formal")
    );
    assert_eq!(
        right.bindings.get("tone").map(String::as_str),
        Some("playful")
    );
    // Distinct parameters must produce a different authoring binding digest
    // than the single-instance document.
    assert_ne!(
        parsed.module_binding_digest, parsed.skill_binding_digest,
        "module and skill binding digests are distinct evidence artifacts"
    );
}

#[test]
fn nested_skill_reference_expands_through_the_module_machinery() {
    let inner = organize_skill("inner-step", "1.0.0");
    let inner_digest = skill_module_digest(&inner);
    let outer = organize_skill("outer-flow", "1.0.0");
    let mut outer = outer;
    outer["module"]["id"] = json!("outer-flow");
    outer["module"]["body"] = skill_body(
        "note-model",
        Some(json!({
            "id": "wrapped",
            "kind": "module",
            "module": "inner-step",
            "version": "1.0.0",
            "digest": inner_digest,
            "bindings": {"tone": "brief"}
        })),
    );
    // Seal the inner contract pin into the outer body before computing the
    // outer module digest, exactly as the authoritative authoring path does.
    for node in outer["module"]["body"]["nodes"]
        .as_array_mut()
        .expect("nodes")
    {
        if node["id"] == "wrapped" {
            node["skill_digest"] =
                json!(parse_skill(&inner.to_string()).expect("inner").digest_hex());
        }
    }
    let outer_digest = skill_module_digest(&outer);

    let document = workflow_document(
        vec![inner, outer],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            json!({
                "id": "flow",
                "kind": "module",
                "module": "outer-flow",
                "version": "1.0.0",
                "digest": outer_digest
            }),
            json!({"id": "main", "kind": "sequence", "children": ["flow"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "flow", "to_port": "task"})],
    );
    let parsed = WorkflowDocument::parse(&document).expect("nested skills parse");
    assert_eq!(parsed.skills.len(), 2);
    let provenance = parsed.provenance.as_ref().expect("expansion provenance");
    assert_eq!(
        provenance.instances.len(),
        2,
        "outer occurrence plus its inner occurrence"
    );
    let inner_record = provenance
        .instances
        .iter()
        .find(|instance| instance.module == "inner-step")
        .expect("inner occurrence");
    assert_eq!(
        inner_record.path,
        vec!["flow".to_owned(), "wrapped".to_owned()],
        "the inner occurrence keeps its outer→inner instance path"
    );
    let world = CompileWorld::load().expect("compile world");
    inspect_document(&world, &parsed).expect("nested skill document compiles");
}

#[test]
fn recursive_and_unknown_skill_references_are_rejected() {
    // Direct recursion: the body references its own id.
    let recursive = organize_skill("self-loop", "1.0.0");
    let mut recursive = recursive;
    recursive["module"]["id"] = json!("self-loop");
    recursive["module"]["body"] = skill_body(
        "note-model",
        Some(json!({
            "id": "again",
            "kind": "module",
            "module": "self-loop",
            "version": "1.0.0",
            "digest": "0000"
        })),
    );
    let document = workflow_document(
        vec![recursive],
        vec![json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"})],
        vec![],
    );
    let error = WorkflowDocument::parse(&document).expect_err("recursion must be refused");
    assert_eq!(error.code(), "skill_reference_cycle", "{error}");

    // Mutual recursion a -> b -> a.
    let mut a = organize_skill("cycle-a", "1.0.0");
    a["module"]["id"] = json!("cycle-a");
    a["module"]["body"] = skill_body(
        "note-model",
        Some(json!({
            "id": "to-b", "kind": "module", "module": "cycle-b",
            "version": "1.0.0", "digest": "0000"
        })),
    );
    let mut b = organize_skill("cycle-b", "1.0.0");
    b["module"]["id"] = json!("cycle-b");
    b["module"]["body"] = skill_body(
        "note-model",
        Some(json!({
            "id": "to-a", "kind": "module", "module": "cycle-a",
            "version": "1.0.0", "digest": "0000"
        })),
    );
    let document = workflow_document(
        vec![a, b],
        vec![json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"})],
        vec![],
    );
    let error = WorkflowDocument::parse(&document).expect_err("mutual recursion refused");
    assert_eq!(error.code(), "skill_reference_cycle", "{error}");

    // A body reference to an unregistered skill is refused before expansion.
    let mut dangling = organize_skill("dangling-ref", "1.0.0");
    dangling["module"]["id"] = json!("dangling-ref");
    dangling["module"]["body"] = skill_body(
        "note-model",
        Some(json!({
            "id": "ghost", "kind": "module", "module": "ghost-skill",
            "version": "1.0.0", "digest": "0000"
        })),
    );
    let document = workflow_document(
        vec![dangling],
        vec![json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"})],
        vec![],
    );
    let error = WorkflowDocument::parse(&document).expect_err("unknown skill reference");
    assert_eq!(
        error.code(),
        "module_unknown",
        "a dangling skill-body reference must be refused before expansion: {error}"
    );
}

#[test]
fn skill_instance_with_wrong_digest_is_refused_before_expansion() {
    let (skill, _digest) = digest_env();
    let document = workflow_document(
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            json!({
                "id": "step-1",
                "kind": "module",
                "module": "organize-text",
                "version": "1.0.0",
                "digest": "stale-digest-value"
            }),
            json!({"id": "main", "kind": "sequence", "children": ["step-1"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step-1", "to_port": "task"})],
    );
    let error = WorkflowDocument::parse(&document).expect_err("stale skill pin");
    assert_eq!(error.code(), "skill_digest_mismatch", "{error}");
}

#[test]
fn skill_conflicting_with_same_id_module_version_is_refused() {
    let (skill, digest) = digest_env();
    // A plain module with the same (id, version) but different content is a
    // silent-override attempt and must be refused.
    let plain_module = json!({
        "format": "agentflow.module.experimental",
        "format_version": 1,
        "id": "organize-text",
        "version": "1.0.0",
        "inputs": [],
        "outputs": [],
        "params": [],
        "capabilities": ["note-model"],
        "body": {"root": "noop", "nodes": [
            {"id": "noop", "kind": "agent", "component": "note-model", "prefix": "search"}
        ], "edges": []}
    });
    let document = workflow_document(
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            json!({
                "id": "step-1", "kind": "module", "module": "organize-text",
                "version": "1.0.0", "digest": digest
            }),
            json!({"id": "main", "kind": "sequence", "children": ["step-1"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step-1", "to_port": "task"})],
    );
    let mut value: Value = serde_json::from_str(&document).expect("json");
    value["modules"] = json!([plain_module]);
    let error =
        WorkflowDocument::parse(&value.to_string()).expect_err("same id/version, different body");
    assert_eq!(error.code(), "module_version_exists", "{error}");
}

#[test]
fn skill_document_export_round_trips_the_asset_library() {
    let (skill, digest) = digest_env();
    let document = workflow_document(
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            json!({
                "id": "step-1", "kind": "module", "module": "organize-text",
                "version": "1.0.0", "digest": digest, "bindings": {"tone": "formal"}
            }),
            json!({"id": "main", "kind": "sequence", "children": ["step-1"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step-1", "to_port": "task"})],
    );
    let parsed = WorkflowDocument::parse(&document).expect("document parses");
    let mut with_seal = parsed.clone();
    with_seal.skills[0].digest = with_seal.skills[0].digest_hex();
    let exported = with_seal.export();
    let reparsed = WorkflowDocument::parse(&exported).expect("export reparses");
    assert_eq!(reparsed.skills.len(), 1);
    assert_eq!(reparsed.skills[0].ref_token(), "organize-text@1.0.0");
    assert_eq!(
        reparsed.skills[0].digest, with_seal.skills[0].digest,
        "the sealed skill digest must survive the export round-trip"
    );
    assert_eq!(
        reparsed.skill_binding_digest, with_seal.skill_binding_digest,
        "the skill binding digest must survive the export round-trip"
    );
    // Documents without skills keep the exact legacy export shape.
    let plain = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "plain",
        "root": "main",
        "components": [{
            "name": "note-model",
            "version": "sim-1",
            "role": "agent",
            "behavior": "prefix",
            "support": "simulated",
            "prefix": "search",
            "assembly_pin": "experimental-sim/note-model@sim-1"
        }],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "model", "kind": "agent", "component": "note-model", "prefix": "search"},
            {"id": "main", "kind": "sequence", "children": ["model"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "model", "to_port": "in"}
        ]
    });
    let plain_document = WorkflowDocument::parse(&plain.to_string()).expect("plain document");
    let exported = plain_document.export();
    assert!(
        !exported.contains("\"skills\""),
        "legacy documents must not gain a skills field"
    );
}

#[test]
fn same_version_contract_edit_cannot_reuse_an_old_reference_pin() {
    let (skill, module_digest) = digest_env();
    let original = workflow_document(
        vec![skill.clone()],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            json!({
                "id": "step", "kind": "module", "module": "organize-text",
                "version": "1.0.0", "digest": module_digest
            }),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
    );
    WorkflowDocument::parse(&original).expect("original sealed document");

    let mut edited = skill;
    edited["description"] = json!("Same version and body, changed capability contract text.");
    // Re-sealing the edited contract produces a new digest, but the old
    // reference still pins the original one and must fail closed.
    let edited_digest = parse_skill(&edited.to_string())
        .expect("edited skill")
        .digest_hex();
    edited["digest"] = json!(edited_digest);
    let edited_document = workflow_document(
        vec![edited],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            json!({
                "id": "step", "kind": "module", "module": "organize-text",
                "version": "1.0.0", "digest": module_digest
            }),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
    );
    // The helper pins the new edited contract; replace it with the original
    // contract pin to model an old project snapshot meeting a replaced asset.
    let mut value: Value = serde_json::from_str(&edited_document).expect("json");
    let original_skill = organize_skill("organize-text", "1.0.0");
    let original_contract = parse_skill(&original_skill.to_string())
        .expect("original")
        .digest_hex();
    value["nodes"][1]["skill_digest"] = json!(original_contract);
    let error = WorkflowDocument::parse(&value.to_string()).expect_err("contract substitution");
    assert_eq!(error.code(), "skill_contract_digest_mismatch", "{error}");
}

#[test]
fn unsealed_skill_draft_can_be_saved_but_cannot_compile() {
    let draft = organize_skill("organize-text", "1.0.0");
    let module_digest = skill_module_digest(&draft);
    let contract_digest = parse_skill(&draft.to_string()).expect("draft").digest_hex();
    let document = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "unsealed-skill-flow",
        "root": "main",
        "components": [{
            "name": "note-model", "version": "sim-1", "role": "agent",
            "behavior": "prefix", "support": "simulated", "prefix": "search",
            "assembly_pin": "experimental-sim/note-model@sim-1"
        }],
        "skills": [draft],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "step", "kind": "module", "module": "organize-text", "version": "1.0.0",
             "digest": module_digest, "skill_digest": contract_digest},
            {"id": "main", "kind": "sequence", "children": ["step"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "step", "to_port": "task"}]
    });
    let error = WorkflowDocument::parse(&document.to_string()).expect_err("unsealed draft");
    assert_eq!(error.code(), "skill_unsealed", "{error}");
}
