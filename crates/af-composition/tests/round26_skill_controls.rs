//! Round26 Skill composition through every existing control family.
//!
//! New dedicated target. Uses the delivered reusable Skill and a small
//! general pair Skill to verify Select, Parallel, Foreach Carry and Bounded
//! While composition plus fail-closed wiring. No control-flow-specific core
//! dispatch is added. Does not re-run earlier targets.

use std::collections::BTreeMap;

use af_composition::{CompileWorld, RunReport, RunRepository, WorkflowDocument};
use serde_json::{Value, json};

fn delivered_skill() -> Value {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/skills/organize-note-1.0.0.skill.json"
    ))
    .expect("delivered skill");
    serde_json::from_str(&text).expect("skill json")
}

fn components() -> Vec<Value> {
    vec![
        json!({
            "name": "note-model", "version": "sim-1", "role": "agent",
            "behavior": "prefix", "prefix": "thought",
            "assembly_pin": "experimental-sim/note-model@sim-1", "support": "simulated"
        }),
        json!({
            "name": "note-verify", "version": "sim-1", "role": "tool",
            "behavior": "echo", "prefix": "verify",
            "assembly_pin": "experimental-sim/note-verify@sim-1", "support": "simulated"
        }),
        json!({
            "name": "pair-tool", "version": "sim-1", "role": "tool",
            "behavior": "pair", "prefix": "",
            "assembly_pin": "experimental-sim/pair-tool@sim-1", "support": "simulated"
        }),
    ]
}

fn seal(skill: &mut Value) {
    let parsed = af_composition::parse_skill(&skill.to_string()).expect("skill");
    skill["digest"] = json!(parsed.digest_hex());
    skill["module"]["digest"] = json!(parsed.module.digest_hex());
}

fn reference(id: &str, skill: &Value, tone: Option<&str>) -> Value {
    let bindings = tone.map_or_else(|| json!({}), |tone| json!({"tone": tone}));
    json!({
        "id": id,
        "kind": "module",
        "module": skill["id"],
        "version": skill["version"],
        "digest": skill["module"]["digest"],
        "skill_digest": skill["digest"],
        "bindings": bindings,
    })
}

fn document<S, N, E>(root: &str, skills: S, nodes: N, edges: E) -> WorkflowDocument
where
    S: IntoIterator<Item = Value>,
    N: IntoIterator<Item = Value>,
    E: IntoIterator<Item = Value>,
{
    let skills = skills.into_iter().collect::<Vec<_>>();
    let nodes = nodes.into_iter().collect::<Vec<_>>();
    let edges = edges.into_iter().collect::<Vec<_>>();
    WorkflowDocument::parse(
        &json!({
            "format": "agentflow.workflow.experimental",
            "format_version": 1,
            "name": "round26-skill-controls",
            "root": root,
            "components": components(),
            "skills": skills,
            "nodes": nodes,
            "edges": edges,
        })
        .to_string(),
    )
    .expect("control document")
}

fn run(document: &WorkflowDocument, inputs: &[(&str, &str)], run_id: &str) -> RunReport {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let inputs = inputs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect::<BTreeMap<_, _>>();
    let handle = repo
        .run_document(document, &inputs, Some(run_id))
        .expect("run");
    assert_eq!(
        repo.terminal_of(&handle.run_id).expect("terminal"),
        Some("succeeded".to_owned())
    );
    repo.report(&handle.run_id).expect("report").clone()
}

fn pair_skill() -> Value {
    let mut skill = json!({
        "format": "agentflow.skill.experimental",
        "format_version": 1,
        "id": "carry-pair",
        "version": "1.0.0",
        "name": "Carry Pair",
        "description": "Joins the current item with the loop-local carry.",
        "purpose": "control-composition",
        "module": {
            "format": "agentflow.module.experimental",
            "format_version": 1,
            "id": "carry-pair",
            "version": "1.0.0",
            "inputs": [
                {"name": "task", "value_type": "string", "required": true, "default": null},
                {"name": "carry", "value_type": "string", "required": true, "default": null}
            ],
            "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
            "params": [],
            "capabilities": ["pair-tool"],
            "body": {
                "root": "pair",
                "nodes": [
                    {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                    {"id": "in-carry", "kind": "input", "name": "carry", "value_type": "string"},
                    {"id": "pair", "kind": "tool", "component": "pair-tool"},
                    {"id": "out-result", "kind": "output", "name": "result"}
                ],
                "edges": [
                    {"from": "in-task", "from_port": "out", "to": "pair", "to_port": "in"},
                    {"from": "in-carry", "from_port": "out", "to": "pair", "to_port": "context"},
                    {"from": "pair", "from_port": "out", "to": "out-result", "to_port": "in"}
                ]
            }
        },
        "requirements": {"tools": ["pair-tool"], "capabilities": ["pair-tool"]},
        "dependencies": {},
        "constraints": {"max_turns": 4},
        "failure_outputs": ["result"]
    });
    seal(&mut skill);
    skill
}

#[test]
fn select_executes_only_the_selected_skill_reference() {
    let skill = delivered_skill();
    let report = run(
        &document(
            "gate",
            vec![skill.clone()],
            vec![
                json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
                reference("left", &skill, Some("formal")),
                reference("right", &skill, Some("brief")),
                json!({"id": "gate", "kind": "branch", "selector": 2, "cases": [
                    {"ordinal": 1, "child": "left"}, {"ordinal": 2, "child": "right"}
                ]}),
            ],
            vec![
                json!({"from": "task", "from_port": "out", "to": "left", "to_port": "task"}),
                json!({"from": "task", "from_port": "out", "to": "right", "to_port": "task"}),
            ],
        ),
        &[("task", "harbor log")],
        "r26-control-select",
    );
    assert!(
        report
            .invocations
            .iter()
            .all(|call| call.node_id.starts_with("right__"))
    );
    assert_eq!(report.invocations.len(), 2);
    assert!(
        report
            .outputs
            .iter()
            .all(|output| output.value.contains("brief"))
    );
}

#[test]
fn parallel_skill_references_have_independent_occurrences_and_results() {
    let skill = delivered_skill();
    let report = run(
        &document(
            "both",
            vec![skill.clone()],
            vec![
                json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
                reference("left", &skill, Some("formal")),
                reference("right", &skill, Some("brief")),
                json!({"id": "both", "kind": "parallel", "branches": ["left", "right"]}),
            ],
            vec![
                json!({"from": "task", "from_port": "out", "to": "left", "to_port": "task"}),
                json!({"from": "task", "from_port": "out", "to": "right", "to_port": "task"}),
            ],
        ),
        &[("task", "harbor log")],
        "r26-control-parallel",
    );
    assert_eq!(report.invocations.len(), 4);
    assert!(
        report
            .outputs
            .iter()
            .any(|output| output.value.contains("formal"))
    );
    assert!(
        report
            .outputs
            .iter()
            .any(|output| output.value.contains("brief"))
    );
}

#[test]
fn two_foreach_loops_keep_independent_carries_through_the_same_skill() {
    let skill = pair_skill();
    let report = run(
        &document(
            "main",
            vec![skill.clone()],
            vec![
                json!({"id": "left-seed", "kind": "input", "name": "left-seed", "value_type": "string"}),
                json!({"id": "right-seed", "kind": "input", "name": "right-seed", "value_type": "string"}),
                json!({"id": "left-marker", "kind": "tool", "component": "note-verify"}),
                json!({"id": "right-marker", "kind": "tool", "component": "note-verify"}),
                json!({"id": "left-scan", "kind": "loop", "items": ["alpha", "beta"], "body": "left-step"}),
                json!({"id": "right-scan", "kind": "loop", "items": ["alpha", "beta"], "body": "right-step"}),
                reference("left-step", &skill, None),
                reference("right-step", &skill, None),
                json!({"id": "main", "kind": "sequence", "children": ["left-marker", "left-scan", "right-marker", "right-scan"]}),
            ],
            vec![
                json!({"from": "left-seed", "from_port": "out", "to": "left-marker", "to_port": "in"}),
                json!({"from": "left-marker", "from_port": "out", "to": "left-scan", "to_port": "local"}),
                json!({"from": "left-scan", "from_port": "item", "to": "left-step", "to_port": "task"}),
                json!({"from": "left-scan", "from_port": "local", "to": "left-step", "to_port": "carry"}),
                json!({"from": "right-seed", "from_port": "out", "to": "right-marker", "to_port": "in"}),
                json!({"from": "right-marker", "from_port": "out", "to": "right-scan", "to_port": "local"}),
                json!({"from": "right-scan", "from_port": "item", "to": "right-step", "to_port": "task"}),
                json!({"from": "right-scan", "from_port": "local", "to": "right-step", "to_port": "carry"}),
            ],
        ),
        &[("left-seed", "tide"), ("right-seed", "bay")],
        "r26-control-foreach",
    );
    let values = |prefix: &str| {
        report
            .outputs
            .iter()
            .filter(|output| output.node_id == prefix)
            .map(|output| output.value.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        values("left-step__pair"),
        vec!["tide|alpha", "tide|alpha|beta"]
    );
    assert_eq!(
        values("right-step__pair"),
        vec!["bay|alpha", "bay|alpha|beta"]
    );
}

#[test]
fn bounded_while_calls_a_skill_only_until_its_existing_guard_stops() {
    let skill = delivered_skill();
    let report = run(
        &document(
            "loop",
            vec![skill.clone()],
            vec![
                reference("step", &skill, Some("formal")),
                json!({
                    "id": "loop", "kind": "bounded_while", "body": "step",
                    "max_iterations": 4, "initial_carry": "go", "continue_token": "go"
                }),
            ],
            vec![json!({"from": "loop", "from_port": "local", "to": "step", "to_port": "task"})],
        ),
        &[],
        "r26-control-while",
    );
    assert_eq!(
        report.invocations.len(),
        2,
        "one model/tool round before the carry stops the loop"
    );
    assert!(
        report
            .outputs
            .iter()
            .all(|output| output.value.contains("formal:go"))
    );
}

#[test]
fn illegal_skill_wiring_fails_closed_before_execution() {
    let skill = delivered_skill();
    let mismatch = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "bad-skill-wire",
        "root": "step",
        "components": components(),
        "skills": [skill.clone()],
        "nodes": [
            {"id": "route", "kind": "input", "name": "route", "value_type": "int64"},
            {"id": "step", "kind": "module", "module": skill["id"], "version": skill["version"],
             "digest": skill["module"]["digest"], "skill_digest": skill["digest"], "bindings": {}}
        ],
        "edges": [{"from": "route", "from_port": "out", "to": "step", "to_port": "task"}]
    });
    let error = WorkflowDocument::parse(&mismatch.to_string()).expect_err("type mismatch");
    assert_eq!(error.code(), "port_type_mismatch", "{error}");

    let unwired = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "unwired-skill",
        "root": "step",
        "components": components(),
        "skills": [skill.clone()],
        "nodes": [{"id": "step", "kind": "module", "module": skill["id"], "version": skill["version"],
             "digest": skill["module"]["digest"], "skill_digest": skill["digest"], "bindings": {}}],
        "edges": []
    });
    let error = WorkflowDocument::parse(&unwired.to_string()).expect_err("required input");
    assert_eq!(error.code(), "module_input_unwired", "{error}");
}
