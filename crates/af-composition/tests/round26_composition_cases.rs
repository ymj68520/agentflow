//! Round26 end-to-end composition cases A–H.
//!
//! New dedicated target. Every case is built from the general user graph and
//! asset-reference machinery — embedded skill assets, pinned skill
//! instances, the existing compiler/admission/reducer path, the existing
//! orchestration and project mechanisms — with deterministic local
//! simulators only. No dedicated core dispatch is added and no real network
//! request is made. Does not re-run earlier targets.

use std::collections::BTreeMap;

use af_composition::{CompileWorld, RunRepository, WorkflowDocument, runrepo::RecordedReplay};
use serde_json::{Value, json};

fn inputs(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
    rows.iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

/// One reusable skill: one bounded final-answer model step followed by one
/// verification tool, exposed as typed ports. `marker` lands in the model
/// component prefix so distinct versions produce distinguishable results.
fn note_skill(id: &str, version: &str, marker: &str, tone_default: &str) -> Value {
    json!({
        "format": "agentflow.skill.experimental",
        "format_version": 1,
        "id": id,
        "version": version,
        "name": "Note Skill",
        "description": "Normalizes free text through one bounded model step and verifies the result.",
        "purpose": "information-organizing",
        "module": {
            "format": "agentflow.module.experimental",
            "format_version": 1,
            "id": id,
            "version": version,
            "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
            "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
            "params": [{"name": "tone", "value_type": "string", "default": tone_default}],
            "capabilities": ["note-model", "note-verify"],
            "body": {
                "root": "seq",
                "nodes": [
                    {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                    {"id": "in-tone", "kind": "input", "name": "tone", "value_type": "string"},
                    {"id": "model", "kind": "agent", "component": "note-model", "prefix": marker},
                    {"id": "verify", "kind": "tool", "component": "note-verify", "prefix": marker},
                    {"id": "seq", "kind": "sequence", "children": ["model", "verify"]},
                    {"id": "out-result", "kind": "output", "name": "result"}
                ],
                "edges": [
                    {"from": "in-task", "from_port": "out", "to": "model", "to_port": "in"},
                    {"from": "in-tone", "from_port": "out", "to": "model", "to_port": "context"},
                    {"from": "model", "from_port": "out", "to": "verify", "to_port": "in"},
                    {"from": "verify", "from_port": "out", "to": "out-result", "to_port": "in"}
                ]
            }
        },
        "requirements": {"models": ["note-model"], "tools": ["note-model", "note-verify"], "capabilities": ["note-model", "note-verify"]},
        "dependencies": {"prompt": ["note-template"], "context": ["task"], "memory": []},
        "constraints": {"max_turns": 8, "effects": "read"},
        "failure_outputs": ["result"]
    })
}

fn components() -> Vec<Value> {
    vec![
        json!({
            "name": "note-model", "version": "sim-1", "role": "agent",
            "behavior": "react_model_final", "prefix": "search",
            "assembly_pin": "experimental-sim/note-model@sim-1",
            "support": "simulated"
        }),
        json!({
            "name": "note-verify", "version": "sim-1", "role": "tool",
            "behavior": "echo", "prefix": "verify",
            "assembly_pin": "experimental-sim/note-verify@sim-1",
            "support": "simulated"
        }),
        json!({
            "name": "note-verify-strict", "version": "sim-1", "role": "tool",
            "behavior": "fail", "prefix": "verify",
            "assembly_pin": "experimental-sim/note-verify-strict@sim-1",
            "support": "simulated"
        }),
    ]
}

fn skill_module_digest(skill: &Value) -> String {
    af_composition::parse_skill(&skill.to_string())
        .expect("skill parses")
        .module
        .digest_hex()
}

fn skill_contract_digest(skill: &Value) -> String {
    af_composition::parse_skill(&skill.to_string())
        .expect("skill parses")
        .digest_hex()
}

fn instance_node(id: &str, skill: &Value, bindings: impl std::borrow::Borrow<Value>) -> Value {
    json!({
        "id": id,
        "kind": "module",
        "module": skill["id"],
        "version": skill["version"],
        "digest": skill_module_digest(skill),
        "skill_digest": skill_contract_digest(skill),
        "bindings": bindings.borrow(),
    })
}

fn base_document<N, E>(name: &str, skills: Vec<Value>, nodes: N, edges: E) -> String
where
    N: IntoIterator<Item = Value>,
    E: IntoIterator<Item = Value>,
{
    let nodes = nodes.into_iter().collect::<Vec<_>>();
    let edges = edges.into_iter().collect::<Vec<_>>();
    let skills = skills
        .into_iter()
        .map(|mut skill| {
            if skill["digest"].as_str().unwrap_or("").is_empty() {
                skill["digest"] = json!(skill_contract_digest(&skill));
            }
            skill
        })
        .collect::<Vec<_>>();
    json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": name,
        "root": "main",
        "components": components(),
        "skills": skills,
        "nodes": nodes,
        "edges": edges,
    })
    .to_string()
}

fn run_to_report(
    document: &WorkflowDocument,
    inputs: &BTreeMap<String, String>,
    run_id: &str,
) -> (String, af_composition::RunReport) {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(document, inputs, Some(run_id))
        .expect("run admits");
    let terminal = repo
        .terminal_of(&handle.run_id)
        .expect("terminal")
        .unwrap_or_default();
    let report = repo.report(&handle.run_id).expect("report").clone();
    (terminal, report)
}

fn output_of(report: &af_composition::RunReport, prefix: &str) -> String {
    report
        .outputs
        .iter()
        .find(|output| output.node_id.starts_with(prefix))
        .map_or_else(
            || panic!("missing output {prefix}: {:?}", report.outputs),
            |output| output.value.clone(),
        )
}

/// Case A — information-organizing skill: text in, one bounded model step
/// with a context parameter, a legal verification tool, structured result
/// out.
#[test]
fn case_a_information_organizing_skill_runs_to_verified_result() {
    let skill = note_skill("organize-note", "1.0.0", "search", "concise");
    let document = WorkflowDocument::parse(&base_document(
        "case-a-organize",
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node(
                "step",
                &note_skill("organize-note", "1.0.0", "search", "concise"),
                json!({"tone": "formal"}),
            ),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
    ))
    .expect("document");
    let (terminal, report) = run_to_report(
        &document,
        &inputs(&[("task", "quarterly harbor log")]),
        "r26-case-a",
    );
    assert_eq!(terminal, "succeeded", "{report:?}");
    // The verification tool inside the skill committed its invocation.
    assert!(
        report
            .invocations
            .iter()
            .any(|call| call.node_id.starts_with("step__verify")),
        "the skill's internal verify node ran: {:?}",
        report.invocations
    );
    // The skill's final committed value is its flattened verify node output,
    // read from the run's committed outputs (the sanctioned observation path
    // across an instance boundary).
    let result = output_of(&report, "step__verify");
    assert!(
        !result.is_empty(),
        "the organized result is the skill's committed output: {result}"
    );
    // The expansion provenance attributes every flattened node to the skill.
    let provenance = document.provenance.as_ref().expect("provenance");
    assert_eq!(
        provenance
            .origin_of("step__model")
            .expect("origin")
            .origin_module
            .as_deref(),
        Some("organize-note@1.0.0")
    );
}

/// Case B — analysis-and-verification skill composed with a bounded loop and
/// a conditional sequence, producing a checkable result.
#[test]
fn case_b_analysis_skill_in_bounded_loop_produces_checkable_result() {
    let skill = note_skill("analyze-check", "1.0.0", "analyze", "strict");
    let document = WorkflowDocument::parse(&base_document(
        "case-b-analysis",
        vec![skill],
        vec![
            json!({"id": "scan", "kind": "loop", "items": ["alpha", "beta", "gamma"], "body": "gate"}),
            json!({"id": "gate", "kind": "branch", "selector": 1, "cases": [
                {"ordinal": 1, "child": "check"}, {"ordinal": 2, "child": "skip"}
            ]}),
            instance_node("check", &note_skill("analyze-check", "1.0.0", "analyze", "strict"), json!({})),
            json!({"id": "skip", "kind": "tool", "component": "note-verify", "prefix": "skip"}),
            json!({"id": "main", "kind": "sequence", "children": ["scan"]}),
        ],
        vec![
            json!({"from": "scan", "from_port": "item", "to": "check", "to_port": "task"}),
            json!({"from": "scan", "from_port": "item", "to": "skip", "to_port": "in"}),
        ],
    ))
    .expect("document");
    let (terminal, report) = run_to_report(&document, &inputs(&[]), "r26-case-b");
    assert_eq!(terminal, "succeeded", "{report:?}");
    // Three bounded iterations, each running the skill's internal model and
    // verify nodes as independent occurrences.
    let iterations = report
        .invocations
        .iter()
        .filter(|call| call.node_id.starts_with("check__verify"))
        .count();
    assert_eq!(iterations, 3, "one verify occurrence per bounded iteration");
    assert!(
        report.invocations.iter().all(|call| call.node_id != "skip"),
        "the existing Select control must choose the Skill branch on every iteration"
    );
}

/// Case C — two agents referencing the same skill with independent
/// parameters, bindings and state, completing through the existing
/// collaboration fan-out orchestration.
#[test]
fn case_c_reused_skill_across_two_agents_via_collaboration() {
    use af_composition::{
        AgentAdapterBinding, AgentDefinition, AgentRuntime, Collaboration, FanOutAssignment,
        adapter::{ModelAction, PolicyModelAdapter},
    };
    use std::sync::Arc;

    let world = CompileWorld::load().expect("world");
    let mut runtime = AgentRuntime::new(
        world,
        af_composition::example_adapter_registry().expect("registry"),
    );
    // A distinct, legitimate final-immediately model adapter gives each
    // agent definition its own implementation binding while both embed the
    // exact same pinned skill version.
    runtime
        .registry_mut()
        .register_model(Arc::new(
            PolicyModelAdapter::new(
                "final-model",
                "1.0.0",
                vec![af_composition::adapter::PolicyRule {
                    keyword: "analyze".to_owned(),
                    action: ModelAction::Final {
                        answer: "analyzed".to_owned(),
                    },
                }],
                "search",
            )
            .expect("policy model"),
        ))
        .expect("register final model");

    let mut skill = note_skill("shared-note", "1.0.0", "search", "concise");
    skill["module"]["body"] = json!({
        "root": "model",
        "nodes": [
            {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "in-tone", "kind": "input", "name": "tone", "value_type": "string"},
            {"id": "model", "kind": "agent", "component": "note-model", "prefix": "search"},
            {"id": "out-result", "kind": "output", "name": "result"}
        ],
        "edges": [
            {"from": "in-task", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "in-tone", "from_port": "out", "to": "model", "to_port": "context"},
            {"from": "model", "from_port": "out", "to": "out-result", "to_port": "in"}
        ]
    });
    skill["module"]["capabilities"] = json!(["note-model"]);
    skill["requirements"] =
        json!({"models": ["note-model"], "tools": ["note-model"], "capabilities": ["note-model"]});
    let skill_for_doc = || serde_json::from_str::<Value>(&skill.to_string()).expect("skill");
    let agent_workflow = |instance_id: &str, tone: &str| -> WorkflowDocument {
        WorkflowDocument::parse(&base_document(
            "case-c-agent",
            vec![skill_for_doc()],
            vec![
                json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
                instance_node(instance_id, &skill_for_doc(), json!({"tone": tone})),
                json!({"id": "main", "kind": "sequence", "children": [instance_id]}),
            ],
            vec![json!({"from": "task", "from_port": "out", "to": instance_id, "to_port": "task"})],
        ))
        .expect("agent workflow")
    };

    let formal = AgentDefinition::new(
        "analyst-formal",
        "1.0.0",
        agent_workflow("worker", "formal"),
        "task",
        "summary",
        vec![AgentAdapterBinding {
            component: "note-model".to_owned(),
            adapter_id: "final-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["note-model".to_owned()],
    )
    .expect("formal definition");
    runtime
        .register_definition(formal)
        .expect("register formal");

    let brief = AgentDefinition::new(
        "analyst-brief",
        "1.0.0",
        agent_workflow("worker", "brief"),
        "task",
        "summary",
        vec![AgentAdapterBinding {
            component: "note-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["note-model".to_owned()],
    )
    .expect("brief definition");
    runtime.register_definition(brief).expect("register brief");

    let formal_instance = runtime
        .instantiate("analyst-formal", "1.0.0", "formal-inst")
        .expect("instance");
    let brief_instance = runtime
        .instantiate("analyst-brief", "1.0.0", "brief-inst")
        .expect("instance");
    assert_ne!(formal_instance, brief_instance, "instances are independent");

    // Seal a distinct legal Profile onto each instance. The Profiles pin the
    // actual implementation bound by each definition and carry different
    // task instructions; neither Skill declaration supplies this authority.
    let profile_value = |id: &str, implementation: &str, prompt: &str| {
        json!({
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": id,
            "profile_version": "1.0.0",
            "implementation_id": implementation,
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": "search", "final_on_observation": "true"},
            "tool_catalog": ["search"],
            "tool_call_limit": 1,
            "prompt_template": prompt,
            "context_fields": ["task", "observation"],
            "input_type": "string",
            "output_type": "string",
            "failure_types": ["capability"],
            "model_budget": 4,
            "tool_budget": 4
        })
    };
    let formal_profile = af_composition::adapter_profile::profile_from_value(
        &profile_value(
            "profile-formal",
            "final-model",
            "formal task={task}\nobs={observation}",
        ),
        runtime.registry(),
    )
    .expect("formal profile");
    runtime
        .profiles_mut()
        .register(formal_profile)
        .expect("register formal profile");
    let brief_profile = af_composition::adapter_profile::profile_from_value(
        &profile_value(
            "profile-brief",
            "react-model",
            "brief task={task}\nobs={observation}",
        ),
        runtime.registry(),
    )
    .expect("brief profile");
    runtime
        .profiles_mut()
        .register(brief_profile)
        .expect("register brief profile");
    let formal_profile_digest = runtime
        .seal_instance_profiles(
            &formal_instance,
            &[("note-model", "profile-formal", "1.0.0")],
        )
        .expect("seal formal profile");
    let brief_profile_digest = runtime
        .seal_instance_profiles(&brief_instance, &[("note-model", "profile-brief", "1.0.0")])
        .expect("seal brief profile");
    assert_ne!(
        formal_profile_digest, brief_profile_digest,
        "independent Profile seals"
    );

    // Both definitions carry the identical pinned skill catalog entry.
    let formal_definition = runtime.definition("analyst-formal").expect("definition");
    let brief_definition = runtime.definition("analyst-brief").expect("definition");
    assert_eq!(formal_definition.skill_catalog(), vec!["shared-note@1.0.0"]);
    assert_eq!(brief_definition.skill_catalog(), vec!["shared-note@1.0.0"]);
    assert_ne!(
        formal_definition.definition_digest, brief_definition.definition_digest,
        "the same harness with different legitimate bindings forms two distinct definitions"
    );

    let source = runtime
        .open_session(&formal_instance, "orchestration")
        .expect("session");
    let assignments = vec![
        FanOutAssignment {
            instance: formal_instance.clone(),
            task: "analyze the harbor log".to_owned(),
        },
        FanOutAssignment {
            instance: brief_instance.clone(),
            task: "analyze the tide table".to_owned(),
        },
    ];
    let result = Collaboration::fan_out(&mut runtime, &source, &assignments, 6).expect("fan out");
    assert_eq!(result.items.len(), 2, "{result:?}");
    assert_eq!(
        result.succeeded, 2,
        "both agents completed through orchestration"
    );
    assert_ne!(result.items[0].run, result.items[1].run, "independent runs");
    // Each run keeps its own stored copy of the same pinned skill.
    let mut observed_tones = Vec::new();
    for (index, item) in result.items.iter().enumerate() {
        let stored = runtime.repository().document_of(&item.run).expect("stored");
        assert_eq!(stored.skills.len(), 1);
        assert_eq!(stored.skills[0].ref_token(), "shared-note@1.0.0");
        let provenance = stored.provenance.as_ref().expect("provenance");
        let tone = provenance.instances[0].bindings["tone"].clone();
        observed_tones.push(tone.clone());
        let report = runtime.repository().report(&item.run).expect("report");
        let model = report
            .invocations
            .iter()
            .find(|call| call.role == "agent")
            .expect("model call");
        assert_eq!(
            model.inputs.get("context"),
            Some(&tone),
            "actual model context uses this instance's parameter"
        );
        let expected = if index == 0 { "formal" } else { "brief" };
        assert_eq!(tone, expected);
    }
    assert_eq!(
        observed_tones,
        vec!["formal".to_owned(), "brief".to_owned()]
    );
}

/// Case D — one harness calls the same skill three times with distinct
/// arguments; parameters and results stay independent per call.
#[test]
fn case_d_same_skill_three_calls_distinct_args_and_results() {
    let skill = note_skill("multi-note", "1.0.0", "search", "concise");
    let document = WorkflowDocument::parse(&base_document(
        "case-d-multi-call",
        vec![skill],
        vec![
            json!({"id": "task-a", "kind": "input", "name": "task-a", "value_type": "string"}),
            json!({"id": "task-b", "kind": "input", "name": "task-b", "value_type": "string"}),
            json!({"id": "task-c", "kind": "input", "name": "task-c", "value_type": "string"}),
            instance_node(
                "call-1",
                &note_skill("multi-note", "1.0.0", "search", "concise"),
                json!({"tone": "formal"}),
            ),
            instance_node(
                "call-2",
                &note_skill("multi-note", "1.0.0", "search", "concise"),
                json!({"tone": "brief"}),
            ),
            instance_node(
                "call-3",
                &note_skill("multi-note", "1.0.0", "search", "concise"),
                json!({}),
            ),
            json!({"id": "main", "kind": "sequence", "children": ["call-1", "call-2", "call-3"]}),
        ],
        vec![
            json!({"from": "task-a", "from_port": "out", "to": "call-1", "to_port": "task"}),
            json!({"from": "task-b", "from_port": "out", "to": "call-2", "to_port": "task"}),
            json!({"from": "task-c", "from_port": "out", "to": "call-3", "to_port": "task"}),
        ],
    ))
    .expect("document");
    let (terminal, report) = run_to_report(
        &document,
        &inputs(&[("task-a", "alpha"), ("task-b", "beta"), ("task-c", "gamma")]),
        "r26-case-d",
    );
    assert_eq!(terminal, "succeeded", "{report:?}");
    for (prefix, marker) in [
        ("call-1__", "alpha"),
        ("call-2__", "beta"),
        ("call-3__", "gamma"),
    ] {
        let value = output_of(&report, prefix);
        assert!(
            value.contains(marker),
            "{prefix} carried its own input: {value}"
        );
    }
    // Distinct parameter bindings are recorded per occurrence.
    let provenance = document.provenance.as_ref().expect("provenance");
    let tones: Vec<String> = provenance
        .instances
        .iter()
        .filter_map(|instance| instance.bindings.get("tone").cloned())
        .collect();
    assert_eq!(
        tones,
        vec![
            "formal".to_owned(),
            "brief".to_owned(),
            "concise".to_owned()
        ]
    );
}

/// Case E — nested skill with a tightened budget: the nested call needs more
/// model calls than the enclosing run allows and is refused by the existing
/// envelope, never refreshed by a skill scope.
#[test]
fn case_e_nested_skill_budget_tightening_is_enforced() {
    let inner = note_skill("inner-note", "1.0.0", "search", "concise");
    let mut outer = note_skill("outer-note", "1.0.0", "search", "concise");
    outer["module"]["id"] = json!("outer-note");
    outer["module"]["body"] = json!({
        "root": "seq",
        "nodes": [
            {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "in-tone", "kind": "input", "name": "tone", "value_type": "string"},
            {"id": "model", "kind": "agent", "component": "note-model", "prefix": "outer"},
            {
                "id": "wrapped", "kind": "module", "module": "inner-note",
                "version": "1.0.0", "digest": skill_module_digest(&inner),
                "skill_digest": skill_contract_digest(&inner),
                "bindings": {}
            },
            {"id": "seq", "kind": "sequence", "children": ["model", "wrapped"]},
            {"id": "out-result", "kind": "output", "name": "result"}
        ],
        "edges": [
            {"from": "in-task", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "in-tone", "from_port": "out", "to": "model", "to_port": "context"},
            {"from": "model", "from_port": "out", "to": "wrapped", "to_port": "task"},
            {"from": "wrapped", "from_port": "result", "to": "out-result", "to_port": "in"}
        ]
    });
    let document = WorkflowDocument::parse(&base_document(
        "case-e-nested",
        vec![inner, outer.clone()],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node("step", &outer, json!({})),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
    ))
    .expect("document");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    // Generous envelope: nested run succeeds with two model calls (outer and
    // inner occurrences).
    let mut text = serde_json::from_str::<Value>(&document.export()).expect("json");
    text["budgets"] = json!({"model_calls": 4});
    let generous = WorkflowDocument::parse(&text.to_string()).expect("reparse");
    let handle = repo
        .run_document(
            &generous,
            &inputs(&[("task", "tide")]),
            Some("r26-case-e-ok"),
        )
        .expect("run");
    assert_eq!(
        repo.terminal_of(&handle.run_id).expect("terminal"),
        Some("succeeded".to_owned())
    );
    // Tightened envelope: one model call cannot cover both nested levels and
    // the refusal comes from the shared run budget.
    let mut text = serde_json::from_str::<Value>(&document.export()).expect("json");
    text["budgets"] = json!({"model_calls": 1});
    let tightened = WorkflowDocument::parse(&text.to_string()).expect("reparse");
    let handle = repo
        .run_document(
            &tightened,
            &inputs(&[("task", "tide")]),
            Some("r26-case-e-tight"),
        )
        .expect("run admits");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("failed"),
        "the nested skill cannot refresh the parent run allowance"
    );
}

/// Case E (Memory) — two runs in one repository read only their own sealed
/// MemorySnapshot through a Skill boundary. A cross-scope snapshot is refused.
#[test]
fn case_e_skill_memory_snapshots_are_isolated_by_scope_and_identity() {
    use af_composition::{admit_snapshot, seal_snapshot, snapshot_text};

    fn memory_document(
        scope: &str,
        secret: &str,
    ) -> (WorkflowDocument, af_composition::MemorySnapshot) {
        let snapshot = seal_snapshot(
            "run_input",
            "1",
            scope,
            4,
            BTreeMap::from([("topic".to_owned(), secret.to_owned())]),
        )
        .expect("snapshot");
        let identity = snapshot.identity().identity_digest.clone();
        let skill_id = if scope == "alpha" {
            "memory-alpha"
        } else {
            "memory-beta"
        };
        let mut skill = note_skill(skill_id, "1.0.0", "search", "concise");
        skill["module"]["inputs"] = json!([
            {"name": "task", "value_type": "string", "required": true, "default": null},
            {"name": "snap", "value_type": "string", "required": true, "default": null}
        ]);
        skill["module"]["params"] = json!([]);
        skill["module"]["capabilities"] = json!(["note-memory", "note-model"]);
        skill["requirements"] = json!({
            "tools": ["note-memory", "note-model"],
            "capabilities": ["note-memory", "note-model"]
        });
        skill["dependencies"]["memory"] = json!([scope]);
        skill["module"]["body"] = json!({
            "root": "seq",
            "nodes": [
                {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                {"id": "in-snap", "kind": "input", "name": "snap", "value_type": "string"},
                {"id": "read", "kind": "tool", "component": "note-memory"},
                {"id": "model", "kind": "agent", "component": "note-model", "prefix": "decision"},
                {"id": "seq", "kind": "sequence", "children": ["read", "model"]},
                {"id": "out-result", "kind": "output", "name": "result"}
            ],
            "edges": [
                {"from": "in-snap", "from_port": "out", "to": "read", "to_port": "in"},
                {"from": "read", "from_port": "out", "to": "model", "to_port": "in"},
                {"from": "in-task", "from_port": "out", "to": "model", "to_port": "context"},
                {"from": "model", "from_port": "out", "to": "out-result", "to_port": "in"}
            ]
        });
        let mut components = components();
        components.push(json!({
            "name": "note-memory", "version": "sim-1", "role": "tool",
            "behavior": "memory_read",
            "prefix": format!("key=topic;scope={scope};identity={identity}"),
            "assembly_pin": "experimental-sim/note-memory@sim-1", "support": "simulated"
        }));
        let mut document = json!({
            "format": "agentflow.workflow.experimental",
            "format_version": 1,
            "name": "case-e-memory",
            "root": "main",
            "components": components,
            "skills": [skill.clone()],
            "nodes": [
                {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
                {"id": "snap", "kind": "input", "name": "snap", "value_type": "string", "default": snapshot_text(&snapshot)},
                instance_node("step", &skill, json!({})),
                {"id": "main", "kind": "sequence", "children": ["step"]}
            ],
            "edges": [
                {"from": "task", "from_port": "out", "to": "step", "to_port": "task"},
                {"from": "snap", "from_port": "out", "to": "step", "to_port": "snap"}
            ]
        });
        // The ordinary helper supplies the authoritative contract seal; the
        // instance already carries both deterministic digest values.
        if let Some(row) = document["skills"][0].as_object_mut() {
            let digest = af_composition::parse_skill(&skill.to_string())
                .expect("skill")
                .digest_hex();
            row.insert("digest".to_owned(), json!(digest));
        }
        (
            WorkflowDocument::parse(&document.to_string()).expect("memory document"),
            snapshot,
        )
    }

    let (alpha_document, alpha) = memory_document("alpha", "alpha-memory-secret");
    let (beta_document, beta) = memory_document("beta", "beta-memory-secret");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let alpha_run = repo
        .run_document(
            &alpha_document,
            &inputs(&[("task", "organize")]),
            Some("r26-memory-alpha"),
        )
        .expect("alpha run");
    let beta_run = repo
        .run_document(
            &beta_document,
            &inputs(&[("task", "organize")]),
            Some("r26-memory-beta"),
        )
        .expect("beta run");
    let alpha_report = repo.report(&alpha_run.run_id).expect("alpha report");
    let beta_report = repo.report(&beta_run.run_id).expect("beta report");
    let alpha_values = alpha_report
        .outputs
        .iter()
        .map(|row| row.value.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let beta_values = beta_report
        .outputs
        .iter()
        .map(|row| row.value.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        alpha_values.contains("alpha-memory-secret")
            && !alpha_values.contains("beta-memory-secret")
    );
    assert!(
        beta_values.contains("beta-memory-secret") && !beta_values.contains("alpha-memory-secret")
    );
    let error =
        admit_snapshot(&snapshot_text(&alpha), Some("beta")).expect_err("cross-scope snapshot");
    assert_eq!(error.code(), "memory_scope_rejected");
    assert!(admit_snapshot(&snapshot_text(&beta), Some("beta")).is_ok());
}

/// Case F — after a new skill version is published, an old run keeps its
/// original binding while a new run explicitly adopts the new version.
#[test]
fn case_f_old_run_keeps_binding_new_run_adopts_explicit_version() {
    let v1 = note_skill("versioned-note", "1.0.0", "search", "concise");
    let v2 = note_skill("versioned-note", "1.1.0", "refine", "concise");
    let document_v1 = WorkflowDocument::parse(&base_document(
        "case-f-versioned",
        vec![v1],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node(
                "step",
                &note_skill("versioned-note", "1.0.0", "search", "concise"),
                json!({}),
            ),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
    ))
    .expect("document v1");
    let document_v2 = WorkflowDocument::parse(&base_document(
        "case-f-versioned",
        vec![v2],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node(
                "step",
                &note_skill("versioned-note", "1.1.0", "refine", "concise"),
                json!({}),
            ),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
    ))
    .expect("document v2");

    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let old = repo
        .run_document(
            &document_v1,
            &inputs(&[("task", "tide")]),
            Some("r26-case-f-old"),
        )
        .expect("old run");
    assert_eq!(
        repo.terminal_of(&old.run_id).expect("terminal"),
        Some("succeeded".to_owned())
    );
    // Publish v2, then run a new task with the new document.
    let new = repo
        .run_document(
            &document_v2,
            &inputs(&[("task", "tide")]),
            Some("r26-case-f-new"),
        )
        .expect("new run");
    assert_eq!(
        repo.terminal_of(&new.run_id).expect("terminal"),
        Some("succeeded".to_owned())
    );
    // The old run's stored binding is untouched by the upgrade.
    let stored_old = repo.document_of(&old.run_id).expect("stored old");
    assert_eq!(stored_old.skills[0].version, "1.0.0");
    let stored_new = repo.document_of(&new.run_id).expect("stored new");
    assert_eq!(stored_new.skills[0].version, "1.1.0");
    // The old run replays against its own recorded version.
    let replay = repo.replay_recorded(&old.run_id).expect("replay old");
    assert!(replay.matches, "old run replay matches its recorded facts");
    assert_eq!(replay.handler_calls, 0);
}

/// Case G — project export, close, restore in a fresh repository, and
/// re-admission produce the same execution.
#[test]
fn case_g_project_export_restore_and_re_admission_run_identically() {
    let skill = note_skill("project-note", "1.0.0", "search", "concise");
    let document = WorkflowDocument::parse(&base_document(
        "case-g-project-flow",
        vec![skill.clone()],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node(
                "step",
                &note_skill("project-note", "1.0.0", "search", "concise"),
                json!({"tone": "formal"}),
            ),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
    ))
    .expect("document");

    // Author the project: workflow + skill assets.
    let dir = std::env::temp_dir().join("round26-case-g-project");
    let bundle = std::env::temp_dir().join("round26-case-g-bundle");
    let restored = std::env::temp_dir().join("round26-case-g-restored");
    for path in [&dir, &bundle, &restored] {
        let _ = std::fs::remove_dir_all(path);
    }
    {
        let mut project =
            af_composition::AuthoringProject::create(&dir, "case-g").expect("project");
        project
            .save_skill("project-note", &skill.to_string())
            .expect("skill saved");
        project
            .save_workflow("case-g-project-flow", &document.export())
            .expect("workflow saved");
    } // project dropped = closed

    // Restore through an export/import into a new location (the new-process
    // stand-in: a fresh AuthoringProject over restored bytes).
    {
        let project = af_composition::AuthoringProject::open(&dir).expect("reopen");
        let report = project.check_references().expect("references");
        assert_eq!(report.skill_count, 1);
        project.export_bundle(&bundle).expect("export");
        let _ =
            af_composition::AuthoringProject::import_bundle(&bundle, &restored).expect("import");
    }
    let reopened = af_composition::AuthoringProject::open(&restored).expect("restored project");
    let text = reopened
        .read_asset("workflow", "case-g-project-flow")
        .expect("workflow asset");
    let restored_document = WorkflowDocument::parse(&text).expect("restored document parses");
    assert_eq!(restored_document.skills.len(), 1);

    // Re-admission in a fresh repository executes identically to the
    // original run.
    let (terminal_a, report_a) = run_to_report(
        &document,
        &inputs(&[("task", "tide")]),
        "r26-case-g-original",
    );
    let (terminal_b, report_b) = run_to_report(
        &restored_document,
        &inputs(&[("task", "tide")]),
        "r26-case-g-restored",
    );
    assert_eq!(terminal_a, "succeeded");
    assert_eq!(terminal_b, "succeeded");
    let outputs_a: Vec<(String, String)> = report_a
        .outputs
        .iter()
        .map(|output| (output.node_id.clone(), output.value.clone()))
        .collect();
    let outputs_b: Vec<(String, String)> = report_b
        .outputs
        .iter()
        .map(|output| (output.node_id.clone(), output.value.clone()))
        .collect();
    assert_eq!(outputs_a, outputs_b, "restored project runs identically");
    for path in [&dir, &bundle, &restored] {
        let _ = std::fs::remove_dir_all(path);
    }
}

/// Case H — in-process live and replay projections match, and the replay
/// makes zero additional adapter/simulator handler calls.
#[test]
fn case_h_skill_live_and_replay_projections_match_with_zero_handlers() {
    let skill = note_skill("replay-note", "1.0.0", "search", "concise");
    let document = WorkflowDocument::parse(&base_document(
        "case-h-replay-flow",
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node(
                "step",
                &note_skill("replay-note", "1.0.0", "search", "concise"),
                json!({}),
            ),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
    ))
    .expect("document");
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(&document, &inputs(&[("task", "tide")]), Some("r26-case-h"))
        .expect("run");
    assert_eq!(
        repo.terminal_of(&handle.run_id).expect("terminal"),
        Some("succeeded".to_owned())
    );
    let replay: RecordedReplay = repo.replay_recorded(&handle.run_id).expect("replay");
    assert!(replay.matches, "the replay projection matches the live one");
    assert_eq!(
        replay.handler_calls, 0,
        "replay performs zero handler calls"
    );
    assert_eq!(
        replay.live_projection_hex, replay.replay_projection_hex,
        "live and replay projections are identical"
    );
}
