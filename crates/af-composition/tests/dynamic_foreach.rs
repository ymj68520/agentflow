//! An upstream list drives FOREACH. The file stores no items; the reducer
//! materializes the snapshot from the tool output. A constant empty loop is
//! still rejected before execution.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use af_composition::{Composition, Edge, Node, NodeKind, WorkflowDocument, run_document};

fn world() -> af_composition::CompileWorld {
    af_composition::CompileWorld::load().expect("world")
}

fn load(name: &str) -> WorkflowDocument {
    let text = fs::read_to_string(format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect(name);
    WorkflowDocument::parse(&text).expect(name)
}

fn topic(value: &str) -> BTreeMap<String, String> {
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), value.to_owned());
    inputs
}

fn record(name: &str, input: &str, report: &af_composition::RunReport) {
    let calls = report
        .invocations
        .iter()
        .map(|call| format!("{}:{}:a{}", call.component, call.outcome, call.attempt))
        .collect::<Vec<_>>()
        .join(",");
    let outputs = report
        .outputs
        .iter()
        .map(|output| format!("{}={}", output.node_id, output.value))
        .collect::<Vec<_>>()
        .join(",");
    let body = format!(
        "case={name}\nruntime=reference_not_production_executor\ninput={input}\nplan_digest={}\nir_digest={}\nlock_graph={}\nreducer_revision={}\ncomponents={}\njournal={}\nhandler_calls={}\ncalls={}\nterminal={}\noutputs={}\nrecovery_matches={}\nrecovery_error={}\nlive_projection={}\nreplay_projection={}\ntail_projection={}\ntail_verified={}\ntail_scope={}\n",
        report.plan_digest_hex.as_deref().unwrap_or("none"),
        report.ir_digest_hex,
        report.lock_graph_digest_hex,
        report.reducer_revision,
        report.component_contract_pins.join(","),
        report.journal_events.join(","),
        report.invocations.len(),
        if calls.is_empty() { "none" } else { &calls },
        report.workflow_outcome.as_deref().unwrap_or("none"),
        if outputs.is_empty() { "none" } else { &outputs },
        report.recovery_matches,
        report.recovery_error.as_deref().unwrap_or("none"),
        report.live_projection_hex,
        report.replay_projection_hex,
        report.tail_projection_hex,
        report.tail_replay_verified,
        report.tail_scope,
    );
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/implementation/user-workflow/cases")
        .join(format!("{name}.txt"));
    fs::create_dir_all(path.parent().expect("case dir")).expect("create case dir");
    fs::write(&path, &body).expect("write case");
    let reread = fs::read_to_string(&path).expect("reread case");
    assert_eq!(reread, body);
    assert!(reread.contains("plan_digest="));
    assert!(reread.contains("reducer_revision=reference-reducer-closure@2"));
    assert!(reread.contains("recovery_matches="));
}

#[test]
fn upstream_list_iteration_count_follows_the_runtime_value() {
    let document = load("dynamic-foreach");
    assert!(document.composition.nodes.iter().any(|node| matches!(
        &node.kind,
        NodeKind::Loop { items, .. } if items.is_empty()
    )));
    let world = world();
    let two = run_document(&world, &document, &topic("alpha,beta")).expect("two");
    assert_eq!(two.workflow_outcome.as_deref(), Some("succeeded"));
    assert!(two.recovery_matches, "{:?}", two.recovery_error);
    assert!(two.binding_verified);
    assert_eq!(two.live_projection_hex, two.replay_projection_hex);
    let calls = two
        .invocations
        .iter()
        .map(|call| call.component.as_str())
        .collect::<Vec<_>>();
    assert_eq!(calls, vec!["splitter", "echo-tool", "echo-tool"]);
    let echoed = two
        .outputs
        .iter()
        .filter(|output| output.node_id == "echo")
        .map(|output| output.value.as_str())
        .collect::<Vec<_>>();
    assert_eq!(echoed, vec!["alpha", "beta"]);
    record("dynamic-foreach-success", "topic=alpha,beta", &two);

    let one = run_document(&world, &document, &topic("alpha")).expect("one");
    assert_eq!(one.invocations.len(), 2);
    record("dynamic-foreach-one", "topic=alpha", &one);

    let empty = run_document(&world, &document, &topic("")).expect("empty");
    assert_eq!(empty.workflow_outcome.as_deref(), Some("succeeded"));
    assert_eq!(
        empty
            .invocations
            .iter()
            .map(|call| call.component.as_str())
            .collect::<Vec<_>>(),
        vec!["splitter"]
    );
    assert!(empty.recovery_matches, "{:?}", empty.recovery_error);
    record("dynamic-foreach-empty", "topic=", &empty);
}

#[test]
fn upstream_list_failure_does_not_start_the_next_item() {
    let document = load("dynamic-foreach-fail");
    let report = run_document(&world(), &document, &topic("alpha,beta")).expect("fail");
    assert_eq!(report.workflow_outcome.as_deref(), Some("failed"));
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    let calls = report
        .invocations
        .iter()
        .map(|call| format!("{}:{}", call.component, call.outcome))
        .collect::<Vec<_>>();
    assert_eq!(calls, vec!["splitter:succeeded", "failing-echo:failed"]);
    assert!(!calls.iter().any(|call| call.contains("beta")));
    record("dynamic-foreach-fail", "topic=alpha,beta", &report);
}

#[test]
fn constant_empty_loop_string_source_and_item_escape_are_rejected() {
    let mut composition = Composition {
        name: "bad-loop".to_owned(),
        root: "scan".to_owned(),
        nodes: vec![Node {
            id: "scan".to_owned(),
            kind: NodeKind::Loop {
                items: Vec::new(),
                body: "echo".to_owned(),
            },
        }],
        edges: Vec::new(),
    };
    assert_eq!(
        composition.validate().expect_err("empty").code(),
        "empty_loop"
    );
    composition.nodes.push(Node {
        id: "echo".to_owned(),
        kind: NodeKind::Tool {
            component: "echo".to_owned(),
        },
    });
    assert_eq!(
        composition.validate().expect_err("empty items").code(),
        "empty_loop"
    );
    composition.nodes.push(Node {
        id: "topic".to_owned(),
        kind: NodeKind::Input {
            name: "topic".to_owned(),
            value_type: "string".to_owned(),
            default_value: None,
        },
    });
    composition.nodes.push(Node {
        id: "splitter".to_owned(),
        kind: NodeKind::Tool {
            component: "splitter".to_owned(),
        },
    });
    composition.root = "flow".to_owned();
    composition.nodes.push(Node {
        id: "flow".to_owned(),
        kind: NodeKind::Sequence {
            children: vec!["splitter".to_owned(), "scan".to_owned()],
        },
    });
    composition.edges = vec![
        Edge {
            from: "topic".to_owned(),
            from_port: "out".to_owned(),
            to: "splitter".to_owned(),
            to_port: "in".to_owned(),
        },
        Edge {
            from: "splitter".to_owned(),
            from_port: "out".to_owned(),
            to: "scan".to_owned(),
            to_port: "source".to_owned(),
        },
        Edge {
            from: "scan".to_owned(),
            from_port: "item".to_owned(),
            to: "echo".to_owned(),
            to_port: "in".to_owned(),
        },
    ];
    assert_eq!(
        composition.validate().expect_err("string source").code(),
        "port_type_mismatch"
    );
    composition.edges[1].from_port = "items".to_owned();
    composition.nodes.push(Node {
        id: "outside".to_owned(),
        kind: NodeKind::Tool {
            component: "outside".to_owned(),
        },
    });
    if let NodeKind::Sequence { children } = &mut composition
        .nodes
        .iter_mut()
        .find(|node| node.id == "flow")
        .expect("flow")
        .kind
    {
        children.push("outside".to_owned());
    }
    composition.edges.push(Edge {
        from: "scan".to_owned(),
        from_port: "item".to_owned(),
        to: "outside".to_owned(),
        to_port: "in".to_owned(),
    });
    assert_eq!(
        composition.validate().expect_err("escape").code(),
        "loop_item_escape"
    );
}
