//! Editor mutations over the existing composition graph. Not a new opcode
//! and not an instance event log.

use af_composition::{
    BranchCase, Composition, Edge, Node, NodeKind, add_node, check_connection, connect,
    instance_event_query, remove_edge, remove_node,
};

fn node(id: &str, kind: NodeKind) -> Node {
    Node {
        id: id.to_owned(),
        kind,
    }
}

fn edge(from: &str, from_port: &str, to: &str, to_port: &str) -> Edge {
    Edge {
        from: from.to_owned(),
        from_port: from_port.to_owned(),
        to: to.to_owned(),
        to_port: to_port.to_owned(),
    }
}

fn demo() -> Composition {
    Composition {
        name: "edit-demo".to_owned(),
        root: "flow".to_owned(),
        nodes: Vec::new(),
        edges: Vec::new(),
    }
}

#[test]
fn add_connect_and_delete_keep_only_compatible_edges() {
    let mut graph = demo();
    add_node(
        &mut graph,
        node(
            "topic",
            NodeKind::Input {
                name: "topic".to_owned(),
                value_type: "string".to_owned(),
                default_value: None,
            },
        ),
    )
    .expect("input");
    add_node(
        &mut graph,
        node(
            "echo",
            NodeKind::Tool {
                component: "echo".to_owned(),
            },
        ),
    )
    .expect("tool");
    add_node(
        &mut graph,
        node(
            "flow",
            NodeKind::Sequence {
                children: vec!["echo".to_owned()],
            },
        ),
    )
    .expect("root");
    let link = edge("topic", "out", "echo", "in");
    check_connection(&graph, &link).expect("compatible");
    connect(&mut graph, link).expect("connect");
    graph.validate().expect("edited graph");
    assert_eq!(remove_node(&mut graph, "echo").expect("delete"), 1);
    assert!(!graph.nodes.iter().any(|node| node.id == "echo"));
    assert!(graph.edges.is_empty());
    assert!(graph.nodes.iter().any(|node| {
        matches!(&node.kind, NodeKind::Sequence { children } if children.is_empty())
    }));
}

#[test]
fn duplicate_node_and_missing_edge_are_rejected() {
    let mut graph = demo();
    let input = node(
        "topic",
        NodeKind::Input {
            name: "topic".to_owned(),
            value_type: "string".to_owned(),
            default_value: None,
        },
    );
    add_node(&mut graph, input.clone()).expect("first");
    let duplicate = add_node(&mut graph, input).expect_err("duplicate");
    assert_eq!(duplicate.code(), "duplicate_node");
    let missing = remove_edge(&mut graph, "topic", "out", "echo", "in").expect_err("no edge");
    assert_eq!(missing.code(), "missing_edge");
    assert_eq!(graph.nodes.len(), 1);
}

#[test]
fn incompatible_ports_are_rejected_without_inserting_the_edge() {
    let mut graph = demo();
    add_node(
        &mut graph,
        node(
            "topic",
            NodeKind::Input {
                name: "topic".to_owned(),
                value_type: "string".to_owned(),
                default_value: None,
            },
        ),
    )
    .expect("input");
    add_node(
        &mut graph,
        node(
            "branch",
            NodeKind::Branch {
                selector: 1,
                cases: vec![BranchCase {
                    ordinal: 1,
                    child: "echo".to_owned(),
                }],
            },
        ),
    )
    .expect("branch");
    add_node(
        &mut graph,
        node(
            "flow",
            NodeKind::Sequence {
                children: Vec::new(),
            },
        ),
    )
    .expect("sequence");
    add_node(
        &mut graph,
        node(
            "join",
            NodeKind::Parallel {
                branches: Vec::new(),
            },
        ),
    )
    .expect("parallel");
    let mismatch =
        connect(&mut graph, edge("topic", "out", "branch", "selector")).expect_err("type");
    assert_eq!(mismatch.code(), "port_type_mismatch");
    let control = connect(&mut graph, edge("topic", "out", "flow", "in")).expect_err("control");
    assert_eq!(control.code(), "control_has_no_data_port");
    let join = connect(&mut graph, edge("join", "out", "topic", "in")).expect_err("join");
    assert_eq!(join.code(), "value_join_blocked");
    let absent = connect(&mut graph, edge("missing", "out", "topic", "in")).expect_err("missing");
    assert_eq!(absent.code(), "missing_node");
    assert!(graph.edges.is_empty());
    let deleted = remove_node(&mut graph, "nope").expect_err("delete");
    assert_eq!(deleted.code(), "missing_node");
}

#[test]
fn instance_event_query_stays_unwired() {
    let error = instance_event_query().expect_err("unwired");
    assert_eq!(error.code(), "instance_event_query_unwired");
}
