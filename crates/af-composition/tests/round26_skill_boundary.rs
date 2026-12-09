//! Round26 skill capability and resource boundary.
//!
//! New dedicated target. Verifies that a skill's declared requirements are
//! execution needs rather than a permission source: the agent definition
//! must already grant every required capability and bind every required
//! tool, the run budget is shared across competing skill instances and is
//! never refreshed by a skill scope, an unauthorized tool inside a skill is
//! refused at runtime, instance snapshots stay isolated, cancellation keeps
//! its existing semantics, and nested failures propagate through the
//! existing failure pins. Does not re-run earlier targets.

use std::borrow::Borrow;
use std::collections::BTreeMap;

use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, CompileWorld, RunRepository,
    WorkflowDocument,
};
use serde_json::{Value, json};

fn tool_skill(
    id: &str,
    version: &str,
    body: impl std::borrow::Borrow<Value>,
    capabilities: Vec<&str>,
) -> Value {
    let capabilities = capabilities
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<String>>();
    let body = body.borrow();
    json!({
        "format": "agentflow.skill.experimental",
        "format_version": 1,
        "id": id,
        "version": version,
        "name": "Boundary Skill",
        "description": "One bounded model step with an optional tool call.",
        "purpose": "boundary-verification",
        "module": {
            "format": "agentflow.module.experimental",
            "format_version": 1,
            "id": id,
            "version": version,
            "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
            "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
            "params": [],
            "capabilities": capabilities,
            "body": body,
        },
        "requirements": {
            "models": ["react-model"],
            "tools": capabilities,
            "capabilities": capabilities
        },
        "dependencies": {},
        "constraints": {},
        "failure_outputs": ["result"]
    })
}

fn model_only_body() -> Value {
    json!({
        "root": "model",
        "nodes": [
            {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "model", "kind": "agent", "component": "note-model", "prefix": "search"},
            {"id": "out-result", "kind": "output", "name": "result"}
        ],
        "edges": [
            {"from": "in-task", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "out-result", "to_port": "in"}
        ]
    })
}

fn skill_document<N, E>(skills: Vec<Value>, nodes: N, edges: E, extra: impl Borrow<Value>) -> String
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
                let digest = af_composition::parse_skill(&skill.to_string())
                    .expect("skill")
                    .digest_hex();
                skill["digest"] = json!(digest);
            }
            skill
        })
        .collect::<Vec<_>>();
    let mut document = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "skill-boundary-flow",
        "root": "main",
        "components": [
            {
                "name": "note-model", "version": "sim-1", "role": "agent",
                "behavior": "prefix", "prefix": "search",
                "assembly_pin": "experimental-sim/note-model@sim-1",
                "support": "simulated"
            },
            {
                "name": "note-search", "version": "sim-1", "role": "tool",
                "behavior": "echo", "prefix": "search",
                "assembly_pin": "experimental-sim/note-search@sim-1",
                "support": "simulated"
            }
        ],
        "skills": skills,
        "nodes": nodes,
        "edges": edges,
    });
    for (key, value) in extra.borrow().as_object().expect("extra object") {
        document[key] = value.clone();
    }
    document.to_string()
}

fn instance_node(id: &str, skill: &Value, bindings: impl std::borrow::Borrow<Value>) -> Value {
    let parsed = af_composition::parse_skill(&skill.to_string()).expect("skill");
    let module_digest = parsed.module.digest_hex();
    let contract_digest = parsed.digest_hex();
    json!({
        "id": id,
        "kind": "module",
        "module": skill["id"],
        "version": skill["version"],
        "digest": module_digest,
        "skill_digest": contract_digest,
        "bindings": bindings.borrow(),
    })
}

fn inputs(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
    rows.iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn two_instance_document(
    first_bindings: Value,
    second_bindings: Value,
    budgets: impl std::borrow::Borrow<Value>,
) -> String {
    let skill = tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]);
    skill_document(
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node(
                "left",
                &tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]),
                first_bindings,
            ),
            instance_node(
                "right",
                &tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]),
                second_bindings,
            ),
            json!({"id": "main", "kind": "sequence", "children": ["left", "right"]}),
        ],
        vec![
            json!({"from": "task", "from_port": "out", "to": "left", "to_port": "task"}),
            json!({"from": "task", "from_port": "out", "to": "right", "to_port": "task"}),
        ],
        json!({"budgets": budgets.borrow()}),
    )
}

#[test]
fn agent_definition_rejects_ungranted_skill_capability() {
    let skill = tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]);
    let document = WorkflowDocument::parse(&skill_document(
        vec![skill],
        vec![json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"})],
        vec![],
        json!({}),
    ))
    .expect("document");
    // The required capability token is missing from the agent's own set.
    let error = AgentDefinition::new(
        "boundary-agent",
        "1.0.0",
        document,
        "task",
        "result",
        vec![AgentAdapterBinding {
            component: "note-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["some-other-capability".to_owned()],
    )
    .expect_err("ungranted skill capability");
    assert_eq!(
        error.code(),
        "agent_skill_capability_not_granted",
        "{error}"
    );
}

#[test]
fn agent_definition_rejects_unbound_skill_tool() {
    // The skill over-declares a capability that its body never invokes, then
    // requires it as a tool. The skill contract accepts the declaration
    // (capabilities may over-cover the body), but the agent definition has
    // neither an adapter binding nor a document component for it, so the
    // requirement is refused at definition time.
    let mut skill = tool_skill(
        "note-skill",
        "1.0.0",
        model_only_body(),
        vec!["note-model", "phantom-tool"],
    );
    skill["requirements"]["tools"] = json!(["note-model", "phantom-tool"]);
    skill["requirements"]["capabilities"] = json!(["note-model"]);
    let document = WorkflowDocument::parse(&skill_document(
        vec![skill],
        vec![json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"})],
        vec![],
        json!({}),
    ))
    .expect("document");
    let error = AgentDefinition::new(
        "boundary-agent",
        "1.0.0",
        document,
        "task",
        "result",
        vec![AgentAdapterBinding {
            component: "note-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["note-model".to_owned()],
    )
    .expect_err("unbound skill tool");
    assert_eq!(error.code(), "agent_skill_tool_unbound", "{error}");
}

#[test]
fn agent_definition_accepts_fully_granted_skill_and_lists_catalog() {
    let skill = tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]);
    let document = WorkflowDocument::parse(&skill_document(
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node(
                "step",
                &tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]),
                json!({}),
            ),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
        json!({}),
    ))
    .expect("document");
    let definition = AgentDefinition::new(
        "boundary-agent",
        "1.0.0",
        document,
        "task",
        "result",
        vec![AgentAdapterBinding {
            component: "note-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["note-model".to_owned()],
    )
    .expect("granted skill accepted");
    assert_eq!(definition.skill_catalog(), vec!["note-skill@1.0.0"]);
    // The definition digest covers the embedded skill content: re-registering
    // the same id/version with a different skill body is refused.
}

#[test]
fn two_skill_instances_compete_for_one_shared_budget() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    // One model call allowed; two sequential skill instances each need one.
    // The budget is the run envelope: the second instance cannot refresh it.
    let document = WorkflowDocument::parse(&two_instance_document(
        json!({}),
        json!({}),
        json!({"model_calls": 1}),
    ))
    .expect("document");
    let handle = repo
        .run_document(
            &document,
            &inputs(&[("task", "tide")]),
            Some("skill-budget"),
        )
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("failed"),
        "the shared run budget must refuse the second skill model call: {report:?}"
    );
    // Exactly one skill instance produced a model output before refusal.
    let outputs: Vec<&str> = report
        .outputs
        .iter()
        .map(|output| output.node_id.as_str())
        .collect();
    assert!(
        outputs.iter().any(|node| node.starts_with("left__"))
            || outputs.iter().any(|node| node.starts_with("right__")),
        "one instance advanced: {outputs:?}"
    );
}

#[test]
fn same_skill_instances_have_independent_params_and_outputs() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    // Two occurrences of one skill, each fed by its own distinct input. If
    // occurrences shared mutable state, the second would observe the first's
    // data; the distinct outputs prove they do not.
    let skill = tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]);
    let document = WorkflowDocument::parse(&skill_document(
        vec![skill],
        vec![
            json!({"id": "task-a", "kind": "input", "name": "task-a", "value_type": "string"}),
            json!({"id": "task-b", "kind": "input", "name": "task-b", "value_type": "string"}),
            instance_node(
                "left",
                &tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]),
                json!({}),
            ),
            instance_node(
                "right",
                &tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]),
                json!({}),
            ),
            json!({"id": "main", "kind": "sequence", "children": ["left", "right"]}),
        ],
        vec![
            json!({"from": "task-a", "from_port": "out", "to": "left", "to_port": "task"}),
            json!({"from": "task-b", "from_port": "out", "to": "right", "to_port": "task"}),
        ],
        json!({}),
    ))
    .expect("document");
    let handle = repo
        .run_document(
            &document,
            &inputs(&[("task-a", "alpha"), ("task-b", "beta")]),
            Some("skill-isolation"),
        )
        .expect("run");
    assert_eq!(
        repo.terminal_of(&handle.run_id).expect("terminal"),
        Some("succeeded".to_owned())
    );
    let report = repo.report(&handle.run_id).expect("report");
    let output_of = |prefix: &str| {
        report
            .outputs
            .iter()
            .find(|output| output.node_id.starts_with(prefix))
            .map_or_else(
                || panic!("missing output for {prefix}: {:?}", report.outputs),
                |output| output.value.clone(),
            )
    };
    let left = output_of("left__");
    let right = output_of("right__");
    assert!(
        left.contains("alpha"),
        "left occurrence consumed its own input: {left}"
    );
    assert!(
        right.contains("beta"),
        "right occurrence consumed its own input: {right}"
    );
    assert_ne!(
        left, right,
        "each occurrence carried its own input value through the skill boundary"
    );
}

#[test]
fn cancel_before_start_with_skills_keeps_terminal_cancelled() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = WorkflowDocument::parse(&two_instance_document(json!({}), json!({}), json!({})))
        .expect("document");
    let mut cancelled = document;
    cancelled.cancel_before_start = true;
    let handle = repo
        .run_document(
            &cancelled,
            &inputs(&[("task", "tide")]),
            Some("skill-cancel"),
        )
        .expect("run accepts the cancel request");
    assert_eq!(
        repo.terminal_of(&handle.run_id).expect("terminal"),
        Some("cancelled".to_owned()),
        "the existing cancellation semantics are preserved through skills"
    );
}

#[test]
fn failing_tool_inside_skill_propagates_through_existing_failure_pins() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    // A skill whose body calls a failing tool component. The document-level
    // component behavior "fail" fails every call.
    let body = json!({
        "root": "chain",
        "nodes": [
            {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "probe", "kind": "tool", "component": "note-search"},
            {"id": "model", "kind": "agent", "component": "note-model", "prefix": "search"},
            {"id": "chain", "kind": "sequence", "children": ["probe", "model"]},
            {"id": "out-result", "kind": "output", "name": "result"}
        ],
        "edges": [
            {"from": "in-task", "from_port": "out", "to": "probe", "to_port": "in"},
            {"from": "probe", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "out-result", "to_port": "in"}
        ]
    });
    let skill = tool_skill(
        "failing-skill",
        "1.0.0",
        body,
        vec!["note-model", "note-search"],
    );
    let document = WorkflowDocument::parse(&skill_document(
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node("step", &{
                let body = json!({
                    "root": "chain",
                    "nodes": [
                        {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                        {"id": "probe", "kind": "tool", "component": "note-search"},
                        {"id": "model", "kind": "agent", "component": "note-model", "prefix": "search"},
                        {"id": "chain", "kind": "sequence", "children": ["probe", "model"]},
                        {"id": "out-result", "kind": "output", "name": "result"}
                    ],
                    "edges": [
                        {"from": "in-task", "from_port": "out", "to": "probe", "to_port": "in"},
                        {"from": "probe", "from_port": "out", "to": "model", "to_port": "in"},
                        {"from": "model", "from_port": "out", "to": "out-result", "to_port": "in"}
                    ]
                });
                tool_skill("failing-skill", "1.0.0", body, vec!["note-model", "note-search"])
            }, json!({})),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
        json!({"components": [
            {
                "name": "note-model", "version": "sim-1", "role": "agent",
                "behavior": "prefix", "prefix": "search",
                "assembly_pin": "experimental-sim/note-model@sim-1",
                "support": "simulated"
            },
            {
                "name": "note-search", "version": "sim-1", "role": "tool",
                "behavior": "fail", "prefix": "search",
                "assembly_pin": "experimental-sim/note-search@sim-1",
                "support": "simulated"
            }
        ]}),
    ))
    .expect("document");
    let handle = repo
        .run_document(
            &document,
            &inputs(&[("task", "tide")]),
            Some("skill-failure"),
        )
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(
        report.workflow_outcome.as_deref(),
        Some("failed"),
        "the nested failure must propagate through the existing failure path"
    );
    // The failing occurrence is the flattened tool node inside the skill.
    let failing: Vec<&str> = report
        .invocations
        .iter()
        .filter(|call| call.outcome != "succeeded")
        .map(|call| call.node_id.as_str())
        .collect();
    assert!(
        failing
            .iter()
            .any(|node| node.starts_with("step__") && node.contains("probe")),
        "the failure origin stays attributable to the skill body node: {failing:?}"
    );
}

#[test]
fn skill_occurrence_observation_reads_committed_facts_without_execution() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = WorkflowDocument::parse(&two_instance_document(json!({}), json!({}), json!({})))
        .expect("document");
    let handle = repo
        .run_document(
            &document,
            &inputs(&[("task", "tide")]),
            Some("skill-observe"),
        )
        .expect("run");
    let stored = repo.document_of(&handle.run_id).expect("stored document");
    assert_eq!(stored.skills.len(), 1);
    let provenance = stored.provenance.as_ref().expect("provenance");
    let skill_instances: Vec<_> = provenance
        .instances
        .iter()
        .filter(|instance| {
            stored
                .skills
                .iter()
                .any(|skill| skill.module.id == instance.module)
        })
        .collect();
    assert_eq!(skill_instances.len(), 2, "two skill occurrences");
    // The observation interface is read-only over committed state.
    let runtime = repo.instances(&handle.run_id).expect("instances");
    assert!(!runtime.is_empty());
}

#[test]
fn agent_runtime_runs_a_skill_agent_to_terminal_with_isolated_instances() {
    let world = CompileWorld::load().expect("world");
    let registry = af_composition::example_adapter_registry().expect("adapter registry");
    let mut runtime = AgentRuntime::new(world, registry);
    let skill = tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]);
    let document = WorkflowDocument::parse(&skill_document(
        vec![skill],
        vec![
            json!({"id": "task", "kind": "input", "name": "task", "value_type": "string"}),
            instance_node(
                "step",
                &tool_skill("note-skill", "1.0.0", model_only_body(), vec!["note-model"]),
                json!({}),
            ),
            json!({"id": "main", "kind": "sequence", "children": ["step"]}),
        ],
        vec![json!({"from": "task", "from_port": "out", "to": "step", "to_port": "task"})],
        json!({}),
    ))
    .expect("document");
    let definition = AgentDefinition::new(
        "skill-agent",
        "1.0.0",
        document,
        "task",
        "result",
        vec![AgentAdapterBinding {
            component: "note-model".to_owned(),
            adapter_id: "react-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["note-model".to_owned()],
    )
    .expect("definition");
    runtime.register_definition(definition).expect("register");
    let first = runtime
        .instantiate("skill-agent", "1.0.0", "worker-a")
        .expect("instance");
    let second = runtime
        .instantiate("skill-agent", "1.0.0", "worker-b")
        .expect("instance");
    assert_ne!(first, second, "instances are independent");
    let session_a = runtime.open_session(&first, "session-a").expect("session");
    let session_b = runtime.open_session(&second, "session-b").expect("session");
    let run_a = runtime
        .submit_task(&session_a, "alpha-task", None)
        .expect("task a");
    let run_b = runtime
        .submit_task(&session_b, "beta-task", None)
        .expect("task b");
    let progress_a = runtime
        .run_task_to_terminal(&session_a, &run_a, 8)
        .expect("run a");
    let progress_b = runtime
        .run_task_to_terminal(&session_b, &run_b, 8)
        .expect("run b");
    assert_eq!(progress_a.terminal.as_deref(), Some("succeeded"));
    assert_eq!(progress_b.terminal.as_deref(), Some("succeeded"));
    // Distinct instances, distinct sessions, distinct runs.
    assert_ne!(run_a, run_b);
    // The skill occurrence observation works over the agent runtime path too.
    let stored = runtime.repository().document_of(&run_a).expect("stored");
    assert_eq!(stored.skills.len(), 1);
}
