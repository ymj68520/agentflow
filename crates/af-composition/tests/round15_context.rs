//! Round 15: composable context, prompt binding, memory snapshots, and typed
//! conditions. This target is new and may be run as a whole. It does not sweep
//! the crate.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use af_composition::context_compose::{
    ContextSegment, ContextSourceKind, MissingPolicy, SelectPolicy, StateExpr, TransferContract,
    TrimPolicy, accept_proposal, admit_snapshot, compile_template, compose, eval_state,
    instantiate_template, loop_accounting_limit, parse_condition, project_transfer, propose,
    seal_snapshot, snapshot_text,
};
use af_composition::user_harness::assemble_user_harness;
use af_composition::{
    AgentAdapterBinding, AgentDefinition, AgentRuntime, BudgetLimits, CompileWorld,
    ExperimentalProcessMemory, ModelAction, NodeKind, OrchestrationDocument, OrchestrationEngine,
    PolicyModelAdapter, PolicyRule, RunRepository, WorkflowDocument, observe_budget, read_key,
};
use serde_json::{Value, json};

fn harness(id: &str, nodes: Value, edges: Value) -> String {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": id,
        "version": "1.0.0",
        "root": "main",
        "prompt_template": "task={task}",
        "nodes": nodes,
        "edges": edges,
    })
    .to_string()
}

fn assemble(text: &str) -> WorkflowDocument {
    let assembled = assemble_user_harness(text).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow")
}

fn run(
    document: &WorkflowDocument,
    inputs: &[(&str, &str)],
    run_id: &str,
) -> af_composition::RunReport {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let map = inputs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect::<BTreeMap<_, _>>();
    let handle = repo
        .run_document(document, &map, Some(run_id))
        .unwrap_or_else(|error| panic!("run {run_id}: {error}"));
    repo.report(&handle.run_id).expect("report").clone()
}

fn invocation<'a>(
    report: &'a af_composition::RunReport,
    node: &str,
) -> &'a af_composition::InvocationObservation {
    report
        .invocations
        .iter()
        .find(|call| call.node_id == node)
        .unwrap_or_else(|| panic!("missing invocation {node}"))
}

fn segment(source: ContextSourceKind, reference: &str, role: &str, body: &str) -> ContextSegment {
    ContextSegment {
        source,
        reference: reference.to_owned(),
        role: role.to_owned(),
        body: body.to_owned(),
    }
}

#[test]
fn order_and_role_filter_change_the_admitted_model_input() {
    let nodes = json!([
        {"id": "alpha", "kind": "input", "name": "alpha", "value_type": "string"},
        {"id": "beta", "kind": "input", "name": "beta", "value_type": "string"},
        {"id": "src-a", "kind": "context", "component": "src-a", "behavior": "context_source", "prefix": "source=run_input;ref=alpha;role=user", "version": "1.0.0"},
        {"id": "src-b", "kind": "context", "component": "src-b", "behavior": "context_source", "prefix": "source=run_input;ref=beta;role=tool", "version": "1.0.0"},
        {"id": "merge", "kind": "context", "component": "merge-ab", "behavior": "context_merge", "prefix": "order=context,in", "version": "1.0.0"},
        {"id": "model", "kind": "model", "component": "decider", "behavior": "prefix", "prefix": "seen", "version": "1.0.0"},
        {"id": "main", "kind": "sequence", "children": ["src-a", "src-b", "merge", "model"]}
    ]);
    let edges = json!([
        {"from": "alpha", "from_port": "out", "to": "src-a", "to_port": "in"},
        {"from": "beta", "from_port": "out", "to": "src-b", "to_port": "in"},
        {"from": "src-a", "from_port": "out", "to": "merge", "to_port": "context"},
        {"from": "src-b", "from_port": "out", "to": "merge", "to_port": "in"},
        {"from": "merge", "from_port": "out", "to": "model", "to_port": "in"}
    ]);
    let first = assemble(&harness("order-ab", nodes.clone(), edges.clone()));
    let report = run(
        &first,
        &[("alpha", "alpha-first"), ("beta", "answer")],
        "order-ab",
    );
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let merged = invocation(&report, "merge")
        .handler_output
        .clone()
        .expect("merge");
    let model_in = invocation(&report, "model")
        .inputs
        .get("in")
        .expect("model in");
    assert_eq!(model_in, &merged);
    assert!(model_in.find("alpha-first").unwrap() < model_in.find("answer").unwrap());

    let mut reversed = nodes;
    reversed
        .as_array_mut()
        .expect("nodes")
        .iter_mut()
        .find(|node| node["id"] == "merge")
        .expect("merge")["prefix"] = json!("order=in,context");
    let second = assemble(&harness("order-ba", reversed, edges));
    let other = run(
        &second,
        &[("alpha", "alpha-first"), ("beta", "answer")],
        "order-ba",
    );
    let reversed_in = invocation(&other, "model").inputs.get("in").expect("in");
    assert_ne!(reversed_in, model_in);
    assert!(reversed_in.find("answer").unwrap() < reversed_in.find("alpha-first").unwrap());

    let filtered = json!([
        {"id": "alpha", "kind": "input", "name": "alpha", "value_type": "string"},
        {"id": "beta", "kind": "input", "name": "beta", "value_type": "string"},
        {"id": "src-a", "kind": "context", "component": "src-a", "behavior": "context_source", "prefix": "source=run_input;ref=alpha;role=user", "version": "1.0.0"},
        {"id": "src-b", "kind": "context", "component": "src-b", "behavior": "context_source", "prefix": "source=run_input;ref=beta;role=tool", "version": "1.0.0"},
        {"id": "kept", "kind": "context", "component": "kept", "behavior": "context_select", "prefix": "order=context,in;roles=user;missing=empty", "version": "1.0.0"},
        {"id": "model", "kind": "model", "component": "decider", "behavior": "prefix", "prefix": "seen", "version": "1.0.0"},
        {"id": "main", "kind": "sequence", "children": ["src-a", "src-b", "kept", "model"]}
    ]);
    let filtered_edges = json!([
        {"from": "alpha", "from_port": "out", "to": "src-a", "to_port": "in"},
        {"from": "beta", "from_port": "out", "to": "src-b", "to_port": "in"},
        {"from": "src-a", "from_port": "out", "to": "kept", "to_port": "context"},
        {"from": "src-b", "from_port": "out", "to": "kept", "to_port": "in"},
        {"from": "kept", "from_port": "out", "to": "model", "to_port": "in"}
    ]);
    let selected = run(
        &assemble(&harness("role-user", filtered, filtered_edges)),
        &[("alpha", "alpha-first"), ("beta", "answer")],
        "role-user",
    );
    let selected_in = invocation(&selected, "model").inputs.get("in").expect("in");
    assert!(selected_in.contains("alpha-first"));
    assert!(!selected_in.contains("answer"));
}

#[test]
fn policy_model_decides_from_the_filtered_model_request() {
    let nodes = json!([
        {"id": "note", "kind": "input", "name": "note", "value_type": "string"},
        {"id": "src", "kind": "context", "component": "src", "behavior": "context_source", "prefix": "source=run_input;ref=note;role=user", "version": "1.0.0"},
        {"id": "model", "kind": "model", "component": "decider", "behavior": "prefix", "prefix": "unused", "version": "1.0.0"},
        {"id": "main", "kind": "sequence", "children": ["src", "model"]}
    ]);
    let edges = json!([
        {"from": "note", "from_port": "out", "to": "src", "to_port": "in"},
        {"from": "src", "from_port": "out", "to": "model", "to_port": "in"}
    ]);
    let document = assemble(&harness("policy-filter", nodes, edges));
    let mut registry = af_composition::AdapterRegistry::new();
    registry
        .register_model(Arc::new(
            PolicyModelAdapter::new(
                "policy-model",
                "1.0.0",
                vec![PolicyRule {
                    keyword: "answer".to_owned(),
                    action: ModelAction::Final {
                        answer: "saw-answer".to_owned(),
                    },
                }],
                "search",
            )
            .expect("policy"),
        ))
        .expect("register");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    let definition = AgentDefinition::new(
        "reviewer",
        "1.0.0",
        document,
        "note",
        "answer",
        vec![AgentAdapterBinding {
            component: "decider".to_owned(),
            adapter_id: "policy-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["review".to_owned()],
    )
    .expect("definition");
    runtime
        .register_definition(definition)
        .expect("register definition");
    let left = runtime
        .instantiate("reviewer", "1.0.0", "left")
        .expect("left");
    let right = runtime
        .instantiate("reviewer", "1.0.0", "right")
        .expect("right");
    let left_session = runtime.open_session(&left, "left").expect("left session");
    let right_session = runtime
        .open_session(&right, "right")
        .expect("right session");
    let left_run = runtime
        .submit_task(&left_session, "answer", Some("left-run"))
        .expect("left task");
    let right_run = runtime
        .submit_task(&right_session, "keep", Some("right-run"))
        .expect("right task");
    runtime
        .run_task_to_terminal(&left_session, &left_run, 32)
        .expect("left terminal");
    runtime
        .run_task_to_terminal(&right_session, &right_run, 32)
        .expect("right terminal");
    let left_report = runtime.repository().report(&left_run).expect("left report");
    let right_report = runtime
        .repository()
        .report(&right_run)
        .expect("right report");
    let left_model = invocation(left_report, "model");
    let right_model = invocation(right_report, "model");
    assert!(left_model.inputs.get("in").expect("in").contains("answer"));
    assert_eq!(
        left_model.handler_output.as_deref(),
        Some("action=final&answer=saw-answer")
    );
    assert!(!right_model.inputs.get("in").expect("in").contains("answer"));
    let right_action = right_model.handler_output.as_deref().expect("right action");
    assert!(right_action.starts_with("action=tool&tool=search&args=AFCTX1\n"));
    assert!(right_action.contains("\"body\":\"keep\""));
    assert_ne!(left_run, right_run);
    assert_ne!(left_session, right_session);
    let left_history = runtime
        .session(&left_session)
        .expect("left")
        .conversation()
        .render_transcript();
    let right_history = runtime
        .session(&right_session)
        .expect("right")
        .conversation()
        .render_transcript();
    assert!(left_history.contains("answer"));
    assert!(!left_history.contains("keep"));
    assert!(right_history.contains("keep"));
    assert!(!right_history.contains("answer"));
}

#[test]
fn one_template_two_agents_keep_independent_inputs() {
    let template = "@@pt version=1.0.0 params=topic:string:required\nDecide {topic}";
    let compiled = compile_template(template).expect("template");
    let nodes = json!([
        {"id": "topic", "kind": "input", "name": "topic", "value_type": "string"},
        {"id": "prompt", "kind": "prompt", "component": "shared-prompt", "behavior": "prompt_template", "prefix": template, "version": "1.0.0"},
        {"id": "model", "kind": "model", "component": "decider", "behavior": "prefix", "prefix": "seen", "version": "1.0.0"},
        {"id": "main", "kind": "sequence", "children": ["prompt", "model"]}
    ]);
    let edges = json!([
        {"from": "topic", "from_port": "out", "to": "prompt", "to_port": "in"},
        {"from": "prompt", "from_port": "out", "to": "model", "to_port": "in"}
    ]);
    let document = assemble(&harness("shared-prompt", nodes, edges));
    let tides = run(&document, &[("topic", "topic=tides")], "tides");
    let harbor = run(&document, &[("topic", "topic=harbor")], "harbor");
    assert_eq!(
        invocation(&tides, "model")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("Decide tides")
    );
    assert_eq!(
        invocation(&harbor, "model")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("Decide harbor")
    );
    assert_eq!(
        compiled.digest,
        compile_template(template).expect("again").digest
    );
    let missing = run(&document, &[("topic", "")], "missing");
    assert_eq!(missing.workflow_outcome.as_deref(), Some("failed"));
    assert!(
        missing
            .invocations
            .iter()
            .all(|call| call.node_id != "model")
    );
    let mistyped = compile_template("@@pt version=1.0.0 params=n:int64:required\nN={n}")
        .expect("int template");
    let error = instantiate_template(&mistyped, "n=nope").expect_err("type");
    assert_eq!(error.code(), "prompt_type_rejected");
    let object = instantiate_template(&compiled, r#"{"topic":"tides"}"#).expect_err("json");
    assert_eq!(object.code(), "json_string_is_not_record");
}

#[test]
fn snapshot_drives_the_decision_and_a_proposal_is_not_committed() {
    let mut entries = BTreeMap::new();
    entries.insert("topic".to_owned(), "alpha-first".to_owned());
    let snapshot = seal_snapshot("run_input", "1", "session:s1", 4, entries).expect("seal");
    let text = snapshot_text(&snapshot);
    let admitted = admit_snapshot(&text, Some("session:s1")).expect("admit");
    assert_eq!(admitted.digest, snapshot.digest);
    let mut scratch = ExperimentalProcessMemory::new();
    scratch
        .put("topic", "live-memory".to_owned())
        .expect("scratch");
    let nodes = json!([
        {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
        {"id": "read", "kind": "context", "component": "mem-read", "behavior": "memory_read", "prefix": format!("key=topic;scope=session:s1;identity={}", snapshot.identity().identity_digest), "version": "1.0.0"},
        {"id": "model", "kind": "model", "component": "decider", "behavior": "prefix", "prefix": "mem", "version": "1.0.0"},
        {"id": "proposal", "kind": "context", "component": "mem-proposal", "behavior": "memory_propose", "prefix": format!("key=topic;scope=session:s1;identity={};next_version=2", snapshot.identity().identity_digest), "version": "1.0.0"},
        {"id": "main", "kind": "sequence", "children": ["read", "model", "proposal"]}
    ]);
    let edges = json!([
        {"from": "snap", "from_port": "out", "to": "read", "to_port": "in"},
        {"from": "read", "from_port": "out", "to": "model", "to_port": "in"},
        {"from": "read", "from_port": "out", "to": "proposal", "to_port": "in"},
        {"from": "snap", "from_port": "out", "to": "proposal", "to_port": "context"}
    ]);
    let document = assemble(&harness("snapshot-run", nodes, edges));
    let report = run(&document, &[("snap", text.as_str())], "snap-a");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(
        invocation(&report, "model")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("alpha-first")
    );
    assert_ne!(scratch.get("topic"), Some("alpha-first"));
    let proposal = invocation(&report, "proposal")
        .handler_output
        .clone()
        .expect("proposal");
    assert!(proposal.contains("\"accepted\":false"));
    assert!(proposal.contains("\"kind\":\"memory_proposal\""));
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);

    let unchanged = accept_proposal(
        &snapshot,
        &propose("topic", "beta-first", "session:s1").expect("propose"),
        false,
    )
    .expect("ignore");
    assert_eq!(unchanged.digest, snapshot.digest);
    let next = accept_proposal(
        &snapshot,
        &propose("topic", "beta-first", "session:s1").expect("propose"),
        true,
    )
    .expect("accept");
    assert_ne!(next.digest, snapshot.digest);
    assert_eq!(read_key(&next, "topic").expect("key"), "beta-first");
    let next_text = snapshot_text(&next);
    let mut next_document = document.clone();
    next_document
        .components
        .get_mut("mem-read")
        .expect("read")
        .prefix = format!(
        "key=topic;scope=session:s1;identity={}",
        next.identity().identity_digest
    );
    next_document
        .components
        .get_mut("mem-proposal")
        .expect("proposal")
        .prefix = format!(
        "key=topic;scope=session:s1;identity={};next_version=3",
        next.identity().identity_digest
    );
    next_document.seal_registry_digest().expect("re-seal next");
    let second = run(&next_document, &[("snap", next_text.as_str())], "snap-b");
    assert_eq!(
        invocation(&second, "model")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("beta-first")
    );
    let replaced = text.replace("alpha-first", "tampered");
    let error = admit_snapshot(&replaced, Some("session:s1")).expect_err("digest");
    assert_eq!(error.code(), "memory_snapshot_replaced");
    let foreign = admit_snapshot(&text, Some("session:s2")).expect_err("scope");
    assert_eq!(foreign.code(), "memory_scope_rejected");
    let blocked_doc = assemble(&harness(
        "proposal-output",
        json!([
            {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
            {"id": "proposal", "kind": "context", "component": "mem-proposal", "behavior": "memory_propose", "prefix": "key=topic;scope=session:s1", "version": "1.0.0"},
            {"id": "out", "kind": "output", "name": "proposal"},
            {"id": "main", "kind": "sequence", "children": ["proposal"]}
        ]),
        json!([
            {"from": "snap", "from_port": "out", "to": "proposal", "to_port": "in"},
            {"from": "proposal", "from_port": "out", "to": "out", "to_port": "in"}
        ]),
    ));
    let blocked = RunRepository::new(CompileWorld::load().expect("world")).run_document(
        &blocked_doc,
        &BTreeMap::from([("snap".to_owned(), text.clone())]),
        Some("proposal-output"),
    );
    let blocked = blocked.expect_err("workflow output cannot see an invoke slot");
    assert!(
        blocked.message().contains("outside_owner_boundary"),
        "{}",
        blocked.message()
    );
    let failed = run(&document, &[("snap", replaced.as_str())], "tampered");
    assert_eq!(failed.workflow_outcome.as_deref(), Some("failed"));
    assert!(
        failed
            .invocations
            .iter()
            .all(|call| call.node_id != "model")
    );
}

#[test]
fn typed_condition_selects_a_branch_and_refuses_unsupported_ops() {
    let nodes = json!([
        {"id": "carry", "kind": "input", "name": "carry", "value_type": "string"},
        {"id": "guard", "kind": "tool", "component": "guard", "behavior": "condition", "prefix": "op=eq;type=string;literal=go", "version": "1.0.0"},
        {"id": "yes", "kind": "tool", "component": "yes-tool", "behavior": "prefix", "prefix": "yes", "version": "1.0.0"},
        {"id": "no", "kind": "tool", "component": "no-tool", "behavior": "prefix", "prefix": "no", "version": "1.0.0"},
        {"id": "gate", "kind": "branch", "selector": 0, "cases": [{"ordinal": 1, "child": "yes"}, {"ordinal": 2, "child": "no"}]},
        {"id": "main", "kind": "sequence", "children": ["guard", "gate"]}
    ]);
    let edges = json!([
        {"from": "carry", "from_port": "out", "to": "guard", "to_port": "in"},
        {"from": "guard", "from_port": "code", "to": "gate", "to_port": "selector"},
        {"from": "carry", "from_port": "out", "to": "yes", "to_port": "in"},
        {"from": "carry", "from_port": "out", "to": "no", "to_port": "in"}
    ]);
    let document = assemble(&harness("typed-guard", nodes, edges));
    let go = run(&document, &[("carry", "go")], "guard-go");
    assert_eq!(go.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(go.invocations.iter().any(|call| call.node_id == "yes"));
    assert!(go.invocations.iter().all(|call| call.node_id != "no"));
    let stop = run(&document, &[("carry", "stop")], "guard-stop");
    assert!(stop.invocations.iter().any(|call| call.node_id == "no"));
    assert!(stop.invocations.iter().all(|call| call.node_id != "yes"));
    let unsupported = parse_condition("op=lt;type=int64;literal=1").expect_err("lt");
    assert_eq!(unsupported.code(), "state_expr_rejected");
    let mut ports = BTreeMap::new();
    ports.insert("in".to_owned(), "topic=alpha&note=beta".to_owned());
    let expr = StateExpr::Field(
        Box::new(StateExpr::Port("in".to_owned())),
        "topic".to_owned(),
    );
    assert_eq!(
        eval_state(&expr, &ports).expect("field"),
        af_composition::StateValue::String("alpha".to_owned())
    );
    let bare = eval_state(
        &StateExpr::Equals(
            Box::new(StateExpr::Literal(af_composition::StateValue::String(
                "1".to_owned(),
            ))),
            Box::new(StateExpr::Literal(af_composition::StateValue::Int64(1))),
        ),
        &ports,
    )
    .expect_err("types");
    assert_eq!(bare.code(), "state_type_rejected");
}

#[test]
fn reviewer_transfer_omits_conversation_and_sessions_stay_isolated() {
    let segments = vec![
        segment(ContextSourceKind::RunInput, "task", "user", "tides"),
        segment(
            ContextSourceKind::Conversation,
            "session:s1",
            "user",
            "private-history",
        ),
        segment(
            ContextSourceKind::ToolObservation,
            "search",
            "tool",
            "obs=search:tides",
        ),
        segment(
            ContextSourceKind::MemorySnapshot,
            "snap-1",
            "",
            "topic=alpha-first",
        ),
    ];
    let reviewer = TransferContract {
        allow: BTreeSet::from([
            ContextSourceKind::RunInput,
            ContextSourceKind::ToolObservation,
            ContextSourceKind::MemorySnapshot,
        ]),
    };
    let (visible, omitted) = project_transfer(&segments, &reviewer);
    assert!(omitted.iter().any(|row| row.starts_with("conversation:")));
    assert!(
        visible
            .iter()
            .all(|row| row.source != ContextSourceKind::Conversation)
    );
    let other = TransferContract {
        allow: BTreeSet::from([ContextSourceKind::RunInput]),
    };
    let (narrow, _) = project_transfer(&segments, &other);
    assert_ne!(visible, narrow);
    let policy = SelectPolicy {
        roles: vec!["user".to_owned()],
        missing: MissingPolicy::Empty,
        trim: TrimPolicy::DropOldest,
        ..SelectPolicy::default()
    };
    let (text, binding) = compose(&visible, &policy).expect("compose");
    assert!(!text.contains("private-history"));
    assert_eq!(binding.encoding, "AFCTX1_JSON_UTF8");
    assert!(!binding.digest.is_empty());
}

#[test]
fn nested_loop_accounting_is_exact_iteration_identity() {
    // The experimental `loop_iterations` contract was strengthened by
    // AF-B19: one unit is now `(full loop occurrence, iteration index)`.
    // The historical `distinct_iter_path_segments` descriptor stays exported
    // as an explicitly labelled legacy diagnostic; it is not the budget.
    let limit = loop_accounting_limit();
    assert_eq!(limit.metric, "distinct_iter_path_segments");
    assert!(!limit.counts_guard_evaluations);
    assert!(!limit.counts_each_nested_body_entry);
    assert!(!limit.frozen);
    let document = assemble(&harness(
        "nested-account",
        json!([
            {"id": "step", "kind": "tool", "component": "step", "behavior": "prefix", "prefix": "stop", "version": "1.0.0"},
            {"id": "inner", "kind": "bounded_while", "body": "step", "max_iterations": 2, "initial_carry": "go", "continue_token": "go"},
            {"id": "outer", "kind": "foreach", "items": ["a", "b"], "body": "inner"},
            {"id": "main", "kind": "sequence", "children": ["outer"]}
        ]),
        json!([
            {"from": "outer", "from_port": "item", "to": "step", "to_port": "in"}
        ]),
    ));
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(&document, &BTreeMap::new(), Some("nested-account"))
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report").clone();
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let views = repo.instances(&handle.run_id).expect("instances");
    let budget = observe_budget(8, &report, &views);
    let legacy = views
        .iter()
        .flat_map(|view| {
            let path = view
                .occurrence
                .split_once(':')
                .map_or(view.occurrence.as_str(), |(_, path)| path);
            path.split('/')
                .filter(|segment| segment.starts_with("iter."))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect::<BTreeSet<_>>()
        .len();
    let accounting = repo
        .iteration_accounting(&handle.run_id)
        .expect("accounting");
    assert_eq!(
        budget.loop_iterations,
        accounting.entered(),
        "the budget observation is the exact entered-entry set"
    );
    assert_eq!(accounting.entered(), 4, "two outer plus two inner entries");
    assert_eq!(
        legacy, 2,
        "the legacy distinct-segment diagnostic still collapses reused iter indices"
    );
    assert!(
        budget.loop_iterations > legacy,
        "nested body entries are not the legacy segment diagnostic"
    );
    assert_eq!(budget.tool_calls, 2);
}

fn seal_input_default(document: &mut WorkflowDocument, node_id: &str, value: &str) {
    let node = document
        .composition
        .nodes
        .iter_mut()
        .find(|node| node.id == node_id)
        .unwrap_or_else(|| panic!("missing input {node_id}"));
    match &mut node.kind {
        NodeKind::Input { default_value, .. } => *default_value = Some(value.to_owned()),
        _ => panic!("{node_id} is not an input"),
    }
}

fn sealed_note(note: &str) -> String {
    let mut entries = BTreeMap::new();
    entries.insert("note".to_owned(), note.to_owned());
    let snapshot = seal_snapshot("run_input", "1", "run", 4, entries).expect("seal");
    snapshot_text(&snapshot)
}

/// One prompt template, two agent definitions. `submit_task` admits only the
/// task port, so each definition seals its own memory snapshot as the `snap`
/// input default. A third instance of that same template is submitted with
/// `model_calls: 0`; preparation must refuse the model before any agent-role
/// handler runs.
#[test]
fn two_agents_share_one_template_with_distinct_snapshots_and_refuse_over_budget_before_model() {
    let template = "@@pt version=1.0.0 params=topic:string:required\nDecide {topic}";
    let compiled = compile_template(template).expect("template");
    let nodes = json!([
        {"id": "topic", "kind": "input", "name": "topic", "value_type": "string"},
        {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
        {"id": "read", "kind": "context", "component": "mem-read", "behavior": "memory_read", "prefix": "key=note;scope=run", "version": "1.0.0"},
        {"id": "prompt", "kind": "prompt", "component": "shared-prompt", "behavior": "prompt_template", "prefix": template, "version": "1.0.0"},
        {"id": "model", "kind": "model", "component": "decider", "behavior": "prefix", "prefix": "unused", "version": "1.0.0"},
        {"id": "main", "kind": "sequence", "children": ["read", "prompt", "model"]}
    ]);
    let edges = json!([
        {"from": "topic", "from_port": "out", "to": "prompt", "to_port": "in"},
        {"from": "snap", "from_port": "out", "to": "read", "to_port": "in"},
        {"from": "read", "from_port": "out", "to": "model", "to_port": "context"},
        {"from": "prompt", "from_port": "out", "to": "model", "to_port": "in"}
    ]);
    let shared = assemble(&harness("shared-template", nodes, edges));
    let alpha = sealed_note("alpha-snap");
    let beta = sealed_note("beta-snap");
    assert_ne!(alpha, beta);
    let mut tide_document = shared.clone();
    let mut harbor_document = shared;
    seal_input_default(&mut tide_document, "snap", &alpha);
    seal_input_default(&mut harbor_document, "snap", &beta);
    for (document, text) in [(&mut tide_document, &alpha), (&mut harbor_document, &beta)] {
        let identity = admit_snapshot(text, Some("run"))
            .expect("snapshot identity")
            .identity();
        document
            .components
            .get_mut("mem-read")
            .expect("read")
            .prefix = format!("key=note;scope=run;identity={}", identity.identity_digest);
        document
            .seal_registry_digest()
            .expect("seal identity binding");
    }
    assert_eq!(
        tide_document.components["shared-prompt"].prefix,
        harbor_document.components["shared-prompt"].prefix
    );
    assert_eq!(tide_document.components["shared-prompt"].prefix, template);
    assert_eq!(
        compiled.digest,
        compile_template(&tide_document.components["shared-prompt"].prefix)
            .expect("left template")
            .digest
    );

    let tide_agent = AgentDefinition::new(
        "tide-agent",
        "1.0.0",
        tide_document,
        "topic",
        "answer",
        vec![AgentAdapterBinding {
            component: "decider".to_owned(),
            adapter_id: "policy-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["review".to_owned()],
    )
    .expect("tide definition");
    let harbor_agent = AgentDefinition::new(
        "harbor-agent",
        "1.0.0",
        harbor_document,
        "topic",
        "answer",
        vec![AgentAdapterBinding {
            component: "decider".to_owned(),
            adapter_id: "policy-model".to_owned(),
            role: "agent".to_owned(),
        }],
        vec!["review".to_owned()],
    )
    .expect("harbor definition");
    assert_ne!(
        tide_agent.definition_digest, harbor_agent.definition_digest,
        "snapshot defaults must change the sealed agent, not only the task string"
    );

    let mut registry = af_composition::AdapterRegistry::new();
    registry
        .register_model(Arc::new(
            PolicyModelAdapter::new(
                "policy-model",
                "1.0.0",
                vec![
                    PolicyRule {
                        keyword: "tides".to_owned(),
                        action: ModelAction::Final {
                            answer: "saw-tides".to_owned(),
                        },
                    },
                    PolicyRule {
                        keyword: "harbor".to_owned(),
                        action: ModelAction::Final {
                            answer: "saw-harbor".to_owned(),
                        },
                    },
                ],
                "search",
            )
            .expect("policy"),
        ))
        .expect("register");
    let mut runtime = AgentRuntime::new(CompileWorld::load().expect("world"), registry);
    runtime
        .register_definition(tide_agent)
        .expect("register tide");
    runtime
        .register_definition(harbor_agent)
        .expect("register harbor");
    let left = runtime
        .instantiate("tide-agent", "1.0.0", "left")
        .expect("left");
    let right = runtime
        .instantiate("harbor-agent", "1.0.0", "right")
        .expect("right");
    let capped = runtime
        .instantiate("tide-agent", "1.0.0", "capped")
        .expect("capped");
    assert_ne!(left, right);
    assert_ne!(left, capped);
    let left_session = runtime.open_session(&left, "left").expect("left session");
    let right_session = runtime
        .open_session(&right, "right")
        .expect("right session");
    let capped_session = runtime
        .open_session(&capped, "capped")
        .expect("capped session");
    let left_run = runtime
        .submit_task(&left_session, "topic=tides", Some("left-run"))
        .expect("left task");
    let right_run = runtime
        .submit_task(&right_session, "topic=harbor", Some("right-run"))
        .expect("right task");
    let mut refused = BudgetLimits::default();
    refused.model_calls = Some(0);
    let capped_run = runtime
        .submit_task_with_budget(
            &capped_session,
            "topic=tides",
            Some("capped-run"),
            Some(refused),
        )
        .expect("capped task");
    runtime
        .run_task_to_terminal(&left_session, &left_run, 32)
        .expect("left terminal");
    runtime
        .run_task_to_terminal(&right_session, &right_run, 32)
        .expect("right terminal");
    let capped_progress = runtime
        .run_task_to_terminal(&capped_session, &capped_run, 32)
        .expect("capped terminal");
    assert_eq!(capped_progress.terminal.as_deref(), Some("failed"));

    let left_report = runtime.repository().report(&left_run).expect("left report");
    let right_report = runtime
        .repository()
        .report(&right_run)
        .expect("right report");
    assert_eq!(left_report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(right_report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(
        invocation(left_report, "read")
            .inputs
            .get("in")
            .map(String::as_str),
        Some(alpha.as_str())
    );
    assert_eq!(
        invocation(right_report, "read")
            .inputs
            .get("in")
            .map(String::as_str),
        Some(beta.as_str())
    );
    assert_eq!(
        invocation(left_report, "model")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("Decide tides")
    );
    assert_eq!(
        invocation(left_report, "model")
            .inputs
            .get("context")
            .map(String::as_str),
        Some("alpha-snap")
    );
    assert_eq!(
        invocation(left_report, "model").handler_output.as_deref(),
        Some("action=final&answer=saw-tides")
    );
    assert_eq!(
        invocation(right_report, "model")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("Decide harbor")
    );
    assert_eq!(
        invocation(right_report, "model")
            .inputs
            .get("context")
            .map(String::as_str),
        Some("beta-snap")
    );
    assert_eq!(
        invocation(right_report, "model").handler_output.as_deref(),
        Some("action=final&answer=saw-harbor")
    );
    assert_eq!(invocation(left_report, "model").role, "agent");
    assert_eq!(invocation(right_report, "model").role, "agent");
    assert!(left_report.budget_refusals.is_empty());
    assert!(right_report.budget_refusals.is_empty());
    assert_ne!(left_run, right_run);
    assert_ne!(left_session, right_session);
    let left_history = runtime
        .session(&left_session)
        .expect("left")
        .conversation()
        .render_transcript();
    let right_history = runtime
        .session(&right_session)
        .expect("right")
        .conversation()
        .render_transcript();
    assert!(left_history.contains("topic=tides"));
    assert!(!left_history.contains("topic=harbor"));
    assert!(!left_history.contains("beta-snap"));
    assert!(right_history.contains("topic=harbor"));
    assert!(!right_history.contains("topic=tides"));
    assert!(!right_history.contains("alpha-snap"));
    assert_eq!(
        left_report.live_projection_hex,
        left_report.replay_projection_hex
    );
    assert_eq!(
        right_report.live_projection_hex,
        right_report.replay_projection_hex
    );
    println!(
        "TWO_AGENT_PROJECTION left_run={} live={} replay={} equal=true",
        left_run, left_report.live_projection_hex, left_report.replay_projection_hex
    );
    println!(
        "TWO_AGENT_PROJECTION right_run={} live={} replay={} equal=true",
        right_run, right_report.live_projection_hex, right_report.replay_projection_hex
    );

    let capped_report = runtime
        .repository()
        .report(&capped_run)
        .expect("capped report");
    assert_eq!(capped_report.workflow_outcome.as_deref(), Some("failed"));
    assert_eq!(
        invocation(capped_report, "read")
            .inputs
            .get("in")
            .map(String::as_str),
        Some(alpha.as_str())
    );
    assert_eq!(
        invocation(capped_report, "prompt")
            .handler_output
            .as_deref(),
        Some("Decide tides")
    );
    assert!(
        capped_report
            .invocations
            .iter()
            .all(|call| call.node_id != "model" && call.role != "agent"),
        "model handler must not run: {:?}",
        capped_report.invocations
    );
    let refusal = capped_report
        .budget_refusals
        .iter()
        .find(|row| row.budget == "model_calls")
        .expect("model_calls refusal");
    assert_eq!(refusal.node_id, "model");
    assert_eq!(refusal.component, "decider");
    assert_eq!(refusal.role, "agent");
    assert_eq!(refusal.stage, "pre_dispatch");
    assert_eq!(refusal.limit, 0);
    assert_eq!(refusal.observed, 0);
    assert!(
        capped_report
            .journal_events
            .iter()
            .any(|event| event == "InvocationPreparationOutcome"),
        "preparation outcome must be journaled: {:?}",
        capped_report.journal_events
    );
}

/// Sequence and SELECT output ports are not user data edges. A parent while
/// carries port 1, so this run observes the last sequence child, the chosen
/// select child, and an outer input that ancestor slot copies must not replace.
#[test]
fn control_ports_bind_the_chosen_child_and_do_not_replace_outer_slots() {
    let document = assemble(&harness(
        "control-ports",
        json!([
            {"id": "outer", "kind": "input", "name": "outer", "value_type": "string"},
            {"id": "flag", "kind": "input", "name": "flag", "value_type": "string"},
            {"id": "early", "kind": "tool", "component": "early-tool", "behavior": "prefix", "prefix": "early", "version": "1.0.0"},
            {"id": "late", "kind": "tool", "component": "late-tool", "behavior": "prefix", "prefix": "late", "version": "1.0.0"},
            {"id": "steps", "kind": "sequence", "children": ["early", "late"]},
            {"id": "loop", "kind": "bounded_while", "body": "steps", "max_iterations": 2, "initial_carry": "go", "continue_token": "go"},
            {"id": "witness", "kind": "tool", "component": "witness-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "pick", "kind": "tool", "component": "pick-tool", "behavior": "condition", "prefix": "op=eq;type=string;literal=go", "version": "1.0.0"},
            {"id": "chosen", "kind": "tool", "component": "chosen-tool", "behavior": "prefix", "prefix": "chosen", "version": "1.0.0"},
            {"id": "other", "kind": "tool", "component": "other-tool", "behavior": "prefix", "prefix": "other", "version": "1.0.0"},
            {"id": "gate", "kind": "branch", "selector": 0, "cases": [{"ordinal": 1, "child": "chosen"}, {"ordinal": 2, "child": "other"}]},
            {"id": "gloop", "kind": "bounded_while", "body": "gate", "max_iterations": 2, "initial_carry": "go", "continue_token": "go"},
            {"id": "gsee", "kind": "tool", "component": "gsee-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "keep", "kind": "tool", "component": "keep-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["pick", "loop", "witness", "gloop", "gsee", "keep"]}
        ]),
        json!([
            {"from": "outer", "from_port": "out", "to": "early", "to_port": "in"},
            {"from": "outer", "from_port": "out", "to": "late", "to_port": "in"},
            {"from": "outer", "from_port": "out", "to": "chosen", "to_port": "in"},
            {"from": "outer", "from_port": "out", "to": "other", "to_port": "in"},
            {"from": "outer", "from_port": "out", "to": "keep", "to_port": "in"},
            {"from": "flag", "from_port": "out", "to": "pick", "to_port": "in"},
            {"from": "pick", "from_port": "code", "to": "gate", "to_port": "selector"},
            {"from": "loop", "from_port": "out", "to": "witness", "to_port": "in"},
            {"from": "gloop", "from_port": "out", "to": "gsee", "to_port": "in"}
        ]),
    ));
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let handle = repo
        .run_document(
            &document,
            &BTreeMap::from([
                ("outer".to_owned(), "outer-kept".to_owned()),
                ("flag".to_owned(), "go".to_owned()),
            ]),
            Some("control-ports"),
        )
        .expect("run");
    let report = repo.report(&handle.run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(
        invocation(report, "witness")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("late:outer-kept")
    );
    assert_ne!(
        invocation(report, "witness")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("early:outer-kept")
    );
    assert_eq!(
        invocation(report, "gsee")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("chosen:outer-kept")
    );
    assert!(
        report
            .invocations
            .iter()
            .all(|call| call.node_id != "other"),
        "unselected branch must not run: {:?}",
        report.invocations
    );
    assert_eq!(
        invocation(report, "keep")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("outer-kept")
    );
    assert_eq!(
        invocation(report, "pick")
            .inputs
            .get("in")
            .map(String::as_str),
        Some("go")
    );
    let facts = repo.control_facts(&handle.run_id).expect("facts");
    assert!(
        facts.branches.iter().any(|row| {
            row.node_id == "gate" && row.ordinal == 1 && row.child.as_deref() == Some("chosen")
        }),
        "select must latch the chosen child: {:?}",
        facts.branches
    );
    assert_eq!(
        facts
            .carries
            .iter()
            .find(|row| row.node_id == "loop" && row.port == "local")
            .map(|row| row.value.as_str()),
        Some("late:outer-kept")
    );
    assert_eq!(
        facts
            .carries
            .iter()
            .find(|row| row.node_id == "gloop" && row.port == "local")
            .map(|row| row.value.as_str()),
        Some("chosen:outer-kept")
    );
    let trace = repo.iterate_turn(&handle.run_id).expect("trace");
    let loops: Vec<_> = trace
        .instances
        .iter()
        .filter(|row| row.opcode == "iterate")
        .collect();
    assert_eq!(loops.len(), 2, "two while occurrences: {loops:?}");
    for row in &loops {
        assert_eq!(row.retired, vec![0], "retire once: {row:?}");
        assert!(
            row.active.is_empty(),
            "retired index leaves active: {row:?}"
        );
        assert_eq!(
            row.guard_history,
            vec!["0:true".to_owned(), "1:false".to_owned()]
        );
    }
}

fn logic_graph(op: &str) -> WorkflowDocument {
    let prefix = format!("op={op};left=string:go;right=int64:1");
    assemble(&harness(
        &format!("logic-{op}"),
        json!([
            {"id": "left", "kind": "input", "name": "left", "value_type": "string"},
            {"id": "right", "kind": "input", "name": "right", "value_type": "string"},
            {"id": "guard", "kind": "tool", "component": "logic-guard", "behavior": "condition", "prefix": prefix, "version": "1.0.0"},
            {"id": "yes", "kind": "tool", "component": "yes-tool", "behavior": "prefix", "prefix": "yes", "version": "1.0.0"},
            {"id": "no", "kind": "tool", "component": "no-tool", "behavior": "prefix", "prefix": "no", "version": "1.0.0"},
            {"id": "gate", "kind": "branch", "selector": 0, "cases": [{"ordinal": 1, "child": "yes"}, {"ordinal": 2, "child": "no"}]},
            {"id": "main", "kind": "sequence", "children": ["guard", "gate"]}
        ]),
        json!([
            {"from": "left", "from_port": "out", "to": "guard", "to_port": "in"},
            {"from": "right", "from_port": "out", "to": "guard", "to_port": "context"},
            {"from": "guard", "from_port": "code", "to": "gate", "to_port": "selector"},
            {"from": "left", "from_port": "out", "to": "yes", "to_port": "in"},
            {"from": "left", "from_port": "out", "to": "no", "to_port": "in"}
        ]),
    ))
}

fn expect_logic_branch(report: &af_composition::RunReport, chosen: &str, other: &str, code: &str) {
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(
        invocation(report, "guard").handler_output.as_deref(),
        Some(code)
    );
    assert!(report.invocations.iter().any(|call| call.node_id == chosen));
    assert!(
        report.invocations.iter().all(|call| call.node_id != other),
        "unselected branch ran: {:?}",
        report.invocations
    );
}

/// `and` and `or` run as graph condition nodes. This is not a parse-only check.
#[test]
fn and_or_conditions_select_a_graph_branch() {
    let and_doc = logic_graph("and");
    let both = run(&and_doc, &[("left", "go"), ("right", "int:1")], "and-both");
    expect_logic_branch(&both, "yes", "no", "1");
    let left_only = run(
        &and_doc,
        &[("left", "go"), ("right", "int:2")],
        "and-left-only",
    );
    expect_logic_branch(&left_only, "no", "yes", "2");

    let or_doc = logic_graph("or");
    let right_only = run(
        &or_doc,
        &[("left", "stop"), ("right", "int:1")],
        "or-right-only",
    );
    expect_logic_branch(&right_only, "yes", "no", "1");
    let neither = run(
        &or_doc,
        &[("left", "stop"), ("right", "int:2")],
        "or-neither",
    );
    expect_logic_branch(&neither, "no", "yes", "2");
}

/// Prints the in-process live and replay projections. Cross-process replay is
/// not run. This is an AgentRuntime submit, not `run.prepare`.
#[test]
fn snapshot_run_prints_live_and_replay_projection() {
    let mut entries = BTreeMap::new();
    entries.insert("note".to_owned(), "alpha-snap".to_owned());
    let snapshot = seal_snapshot("run_input", "1", "run", 4, entries).expect("seal");
    let text = snapshot_text(&snapshot);
    let document = assemble(&harness(
        "projection-snap",
        json!([
            {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
            {"id": "read", "kind": "context", "component": "mem-read", "behavior": "memory_read", "prefix": format!("key=note;scope=run;identity={}", snapshot.identity().identity_digest), "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["read"]}
        ]),
        json!([
            {"from": "snap", "from_port": "out", "to": "read", "to_port": "in"}
        ]),
    ));
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::AdapterRegistry::new(),
    );
    runtime
        .register_definition(
            AgentDefinition::new(
                "projection-agent",
                "1.0.0",
                document,
                "snap",
                "answer",
                Vec::new(),
                vec!["review".to_owned()],
            )
            .expect("definition"),
        )
        .expect("register");
    let instance = runtime
        .instantiate("projection-agent", "1.0.0", "only")
        .expect("instance");
    let session = runtime.open_session(&instance, "only").expect("session");
    let run_id = runtime
        .submit_task(&session, &text, Some("projection-run"))
        .expect("task");
    runtime
        .run_task_to_terminal(&session, &run_id, 32)
        .expect("terminal");
    let report = runtime.repository().report(&run_id).expect("report");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(
        invocation(report, "read")
            .inputs
            .get("in")
            .map(String::as_str),
        Some(text.as_str())
    );
    assert!(!report.live_projection_hex.is_empty());
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    assert_ne!(report.tail_scope, "cross_process");
    println!(
        "PROJECTION live={} replay={} equal=true tail={} tail_scope={} tail_verified={} cross_process=not_run",
        report.live_projection_hex,
        report.replay_projection_hex,
        report.tail_projection_hex,
        report.tail_scope,
        report.tail_replay_verified
    );
}

/// The orchestration document names each role's visible sources. Reviewer does
/// not include conversation, so a foreign session transcript is not submitted.
#[test]
fn reviewer_orchestration_omits_unauthorized_conversation() {
    let document = assemble(&harness(
        "role-echo",
        json!([
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "echo", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["echo"]}
        ]),
        json!([
            {"from": "task", "from_port": "out", "to": "echo", "to_port": "in"}
        ]),
    ));
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::AdapterRegistry::new(),
    );
    runtime
        .register_definition(
            AgentDefinition::new(
                "role-echo",
                "1.0.0",
                document,
                "task",
                "answer",
                Vec::new(),
                vec!["review".to_owned()],
            )
            .expect("definition"),
        )
        .expect("register");
    for name in ["supervisor-inst", "worker-inst", "reviewer-inst"] {
        runtime
            .instantiate("role-echo", "1.0.0", name)
            .unwrap_or_else(|error| panic!("instantiate {name}: {error}"));
    }
    let worker = runtime
        .instance_by_name("worker-inst")
        .expect("worker")
        .instance_id
        .clone();
    let private_session = runtime
        .open_session(&worker, "worker-private")
        .expect("private session");
    let private_run = runtime
        .submit_task(&private_session, "private-history", Some("private-run"))
        .expect("private task");
    runtime
        .run_task_to_terminal(&private_session, &private_run, 16)
        .expect("private terminal");
    let orchestration = OrchestrationDocument::parse(
        r#"{
            "format": "agentflow.orchestration.experimental",
            "format_version": 1,
            "id": "role-context",
            "version": "1.0.0",
            "entry_task": "do-work",
            "agents": [
                {"node": "supervisor", "definition": "role-echo", "version": "1.0.0", "instance_name": "supervisor-inst", "capabilities": [], "role": "supervisor"},
                {"node": "worker", "definition": "role-echo", "version": "1.0.0", "instance_name": "worker-inst", "capabilities": [], "role": "worker"},
                {"node": "reviewer", "definition": "role-echo", "version": "1.0.0", "instance_name": "reviewer-inst", "capabilities": [], "role": "reviewer"}
            ],
            "context_visibility": {
                "supervisor": ["run_input", "conversation", "tool_observation"],
                "worker": ["run_input", "conversation"],
                "reviewer": ["run_input", "tool_observation"]
            },
            "steps": [
                {"id": "work", "kind": "task", "agent": "worker", "input": "do-work", "max_turns": 8},
                {"id": "review", "kind": "task", "agent": "reviewer", "input": {"from": "work", "port": "result"}, "max_turns": 8},
                {"id": "watch", "kind": "task", "agent": "supervisor", "input": {"from": "work", "port": "result"}, "max_turns": 8},
                {"id": "chain", "kind": "sequence", "chain": ["work", "review", "watch"]}
            ],
            "edges": [
                {"from_step": "work", "from_port": "result", "to_step": "review", "to_port": "task", "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"},
                {"from_step": "review", "from_port": "result", "to_step": "watch", "to_port": "task", "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
            ],
            "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8, "max_turns_per_run": 8, "model_calls": 8, "tool_calls": 8}
        }"#,
    )
    .expect("orchestration");
    assert!(
        orchestration
            .context_visibility
            .get("reviewer")
            .is_some_and(|allow| !allow.contains(&af_composition::ContextSourceKind::Conversation))
    );
    let binding = orchestration.bind(&runtime).expect("bind");
    let report = OrchestrationEngine::execute(&mut runtime, &orchestration, &binding, "role-ctx")
        .unwrap_or_else(|error| panic!("execute: {error}"));
    assert_eq!(report.terminal, "succeeded");
    let reviewer_run = report
        .steps
        .iter()
        .find(|step| step.step_id == "review")
        .and_then(|step| step.run_ids.first())
        .expect("reviewer run");
    let supervisor_run = report
        .steps
        .iter()
        .find(|step| step.step_id == "watch")
        .and_then(|step| step.run_ids.first())
        .expect("supervisor run");
    let reviewer_report = runtime.repository().report(reviewer_run).expect("reviewer");
    let supervisor_report = runtime
        .repository()
        .report(supervisor_run)
        .expect("supervisor");
    let reviewer_in = invocation(reviewer_report, "echo")
        .inputs
        .get("in")
        .expect("reviewer in")
        .clone();
    let supervisor_in = invocation(supervisor_report, "echo")
        .inputs
        .get("in")
        .expect("supervisor in")
        .clone();
    assert!(!reviewer_in.contains("private-history"), "{reviewer_in}");
    assert!(reviewer_in.contains("do-work"), "{reviewer_in}");
    assert!(
        !supervisor_in.contains("private-history"),
        "{supervisor_in}"
    );
    assert!(supervisor_in.contains("do-work"), "{supervisor_in}");
    let reviewer_instance = runtime
        .instance_by_name("reviewer-inst")
        .expect("reviewer instance")
        .instance_id
        .clone();
    for session_id in runtime.session_ids() {
        let Some(session) = runtime.session(session_id) else {
            continue;
        };
        if session.instance_id != reviewer_instance {
            continue;
        }
        let transcript = session.conversation().render_transcript();
        assert!(!transcript.contains("private-history"), "{transcript}");
    }
    println!(
        "ROLE_CONTEXT reviewer_has_private=false supervisor_has_private=false unowned_session_excluded=true reviewer_in={reviewer_in}"
    );
}

fn two_collab_document(worker_name: &str, supervisor_name: &str, task: &str) -> String {
    format!(
        r#"{{
            "format": "agentflow.orchestration.experimental",
            "format_version": 1,
            "id": "split-{worker_name}",
            "version": "1.0.0",
            "entry_task": "{task}",
            "agents": [
                {{"node": "worker", "definition": "split-echo", "version": "1.0.0", "instance_name": "{worker_name}", "capabilities": [], "role": "worker"}},
                {{"node": "supervisor", "definition": "split-echo", "version": "1.0.0", "instance_name": "{supervisor_name}", "capabilities": [], "role": "supervisor"}}
            ],
            "context_visibility": {{
                "worker": ["run_input"],
                "supervisor": ["run_input", "conversation", "tool_observation"]
            }},
            "steps": [
                {{"id": "work", "kind": "task", "agent": "worker", "input": "{task}", "max_turns": 8}},
                {{"id": "watch", "kind": "task", "agent": "supervisor", "input": {{"from": "work", "port": "result"}}, "max_turns": 8}},
                {{"id": "chain", "kind": "sequence", "chain": ["work", "watch"]}}
            ],
            "edges": [
                {{"from_step": "work", "from_port": "result", "to_step": "watch", "to_port": "task", "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}}
            ],
            "budget": {{"max_delegations": 8, "max_depth": 4, "max_tasks": 8, "max_turns_per_run": 8, "model_calls": 8, "tool_calls": 8}}
        }}"#
    )
}

/// One definition, two collaboration instances. Each supervisor may see its own
/// worker conversation and must not see the other collaboration's text.
#[test]
fn same_definition_two_collaborations_do_not_share_context() {
    let workflow = assemble(&harness(
        "split-echo",
        json!([
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "echo", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["echo"]}
        ]),
        json!([
            {"from": "task", "from_port": "out", "to": "echo", "to_port": "in"}
        ]),
    ));
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::AdapterRegistry::new(),
    );
    runtime
        .register_definition(
            AgentDefinition::new(
                "split-echo",
                "1.0.0",
                workflow,
                "task",
                "answer",
                Vec::new(),
                vec!["review".to_owned()],
            )
            .expect("definition"),
        )
        .expect("register");
    for name in ["alpha-worker", "alpha-super", "beta-worker", "beta-super"] {
        runtime
            .instantiate("split-echo", "1.0.0", name)
            .unwrap_or_else(|error| panic!("instantiate {name}: {error}"));
    }
    for (name, secret, run_id) in [
        ("alpha-worker", "alpha-private", "alpha-private-run"),
        ("beta-worker", "beta-private", "beta-private-run"),
    ] {
        let instance = runtime
            .instance_by_name(name)
            .expect(name)
            .instance_id
            .clone();
        let session = runtime
            .open_session(&instance, &format!("{name}-private"))
            .expect("session");
        let run = runtime
            .submit_task(&session, secret, Some(run_id))
            .expect("secret task");
        runtime
            .run_task_to_terminal(&session, &run, 16)
            .expect("secret terminal");
    }
    let mut seen = BTreeMap::new();
    for (worker, supervisor, task, execution) in [
        ("alpha-worker", "alpha-super", "alpha-work", "alpha-ctx"),
        ("beta-worker", "beta-super", "beta-work", "beta-ctx"),
    ] {
        let orchestration =
            OrchestrationDocument::parse(&two_collab_document(worker, supervisor, task))
                .unwrap_or_else(|error| panic!("parse {execution}: {error}"));
        let binding = orchestration
            .bind(&runtime)
            .unwrap_or_else(|error| panic!("bind {execution}: {error}"));
        let report =
            OrchestrationEngine::execute(&mut runtime, &orchestration, &binding, execution)
                .unwrap_or_else(|error| panic!("execute {execution}: {error}"));
        assert_eq!(report.terminal, "succeeded", "{execution}");
        let watch = report
            .steps
            .iter()
            .find(|step| step.step_id == "watch")
            .and_then(|step| step.run_ids.first())
            .unwrap_or_else(|| panic!("missing watch run {execution}"));
        let input = invocation(
            runtime.repository().report(watch).expect("watch report"),
            "echo",
        )
        .inputs
        .get("in")
        .expect("watch in")
        .clone();
        seen.insert(execution.to_owned(), input);
    }
    let alpha = seen.get("alpha-ctx").expect("alpha");
    let beta = seen.get("beta-ctx").expect("beta");
    assert!(alpha.contains("alpha-work"), "{alpha}");
    assert!(!alpha.contains("beta-work"), "{alpha}");
    assert!(!alpha.contains("alpha-private"), "{alpha}");
    assert!(!alpha.contains("beta-private"), "{alpha}");
    assert!(beta.contains("beta-work"), "{beta}");
    assert!(!beta.contains("alpha-work"), "{beta}");
    assert!(!beta.contains("beta-private"), "{beta}");
    assert!(!beta.contains("alpha-private"), "{beta}");
    println!("COLLISION alpha_sees_beta=false beta_sees_alpha=false unowned_private_excluded=true");
}
