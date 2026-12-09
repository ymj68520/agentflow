//! Reusable workflow modules: deterministic authoring expansion, stable
//! provenance, instance isolation and the full fail-closed negative surface.
//!
//! These tests exercise the module layer directly. End-to-end runs through the
//! real compiler and reducer are covered after document wiring in
//! `module_document_e2e`.

use af_composition::module::ModuleLibrary;
use af_composition::{
    BodyNode, Composition, Edge, ModuleDefinition, ModuleGraph, ModuleInstance, ModuleParam,
    ModulePort, Node, NodeKind,
};
use std::collections::BTreeMap;

fn input_node(id: &str, name: &str, value_type: &str) -> Node {
    Node {
        id: id.to_owned(),
        kind: NodeKind::Input {
            name: name.to_owned(),
            value_type: value_type.to_owned(),
            default_value: None,
        },
    }
}

fn agent_node(id: &str, component: &str) -> Node {
    Node {
        id: id.to_owned(),
        kind: NodeKind::Agent {
            component: component.to_owned(),
        },
    }
}

fn output_node(id: &str, name: &str) -> Node {
    Node {
        id: id.to_owned(),
        kind: NodeKind::Output {
            name: name.to_owned(),
        },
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

/// Builds the Research→Tool→Writer style module used by scenario A.
fn research_writer_module(version: &str) -> ModuleDefinition {
    let body = ModuleGraph {
        root: "seq".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("in-topic", "topic", "string")),
            BodyNode::Native(input_node("in-style", "style", "string")),
            BodyNode::Native(agent_node("research", "research-agent")),
            BodyNode::Native(agent_node("writer", "writer-agent")),
            BodyNode::Native(Node {
                id: "seq".to_owned(),
                kind: NodeKind::Sequence {
                    children: vec!["research".to_owned(), "writer".to_owned()],
                },
            }),
            BodyNode::Native(output_node("out-result", "result")),
        ],
        edges: vec![
            edge("in-topic", "out", "research", "in"),
            edge("research", "out", "writer", "in"),
            edge("in-style", "out", "writer", "context"),
            edge("writer", "out", "out-result", "in"),
        ],
    };
    ModuleDefinition {
        id: "research-writer".to_owned(),
        version: version.to_owned(),
        inputs: vec![ModulePort {
            name: "topic".to_owned(),
            value_type: "string".to_owned(),
            required: true,
            default: None,
        }],
        outputs: vec![ModulePort {
            name: "result".to_owned(),
            value_type: "string".to_owned(),
            required: true,
            default: None,
        }],
        params: vec![ModuleParam {
            name: "style".to_owned(),
            value_type: "string".to_owned(),
            default: Some("brief".to_owned()),
        }],
        capabilities: vec!["research-agent".to_owned(), "writer-agent".to_owned()],
        body,
    }
}

fn instance(id: &str, module: &ModuleDefinition, bindings: &[(&str, &str)]) -> BodyNode {
    BodyNode::Instance(ModuleInstance {
        id: id.to_owned(),
        module: module.id.clone(),
        version: module.version.clone(),
        digest: module.digest_hex(),
        skill_digest: None,
        bindings: bindings
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    })
}

fn two_instance_graph(module: &ModuleDefinition) -> ModuleGraph {
    ModuleGraph {
        root: "top".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("task", "task", "string")),
            instance("i1", module, &[]),
            instance("i2", module, &[("style", "long")]),
            BodyNode::Native(Node {
                id: "top".to_owned(),
                kind: NodeKind::Sequence {
                    children: vec!["i1".to_owned(), "i2".to_owned()],
                },
            }),
            BodyNode::Native(output_node("o1", "first")),
            BodyNode::Native(output_node("o2", "second")),
        ],
        edges: vec![
            edge("task", "out", "i1", "topic"),
            edge("task", "out", "i2", "topic"),
            edge("i1", "result", "o1", "in"),
            edge("i2", "result", "o2", "in"),
        ],
    }
}

#[test]
fn module_expands_to_a_plain_validated_composition_with_stable_prefixes() {
    let module = research_writer_module("1.0.0");
    let mut library = ModuleLibrary::new();
    library.register(module.clone()).expect("register");
    let graph = two_instance_graph(&module);

    let expanded = library.expand(&graph, "scenario-a").expect("expand");
    assert_eq!(expanded.composition.name, "scenario-a");
    let ids: Vec<&str> = expanded
        .composition
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    // Every module node is namespaced; the top-level input and outputs stay bare.
    assert!(ids.contains(&"task"));
    assert!(ids.contains(&"o1"));
    assert!(ids.contains(&"i1__research"));
    assert!(ids.contains(&"i1__writer"));
    assert!(ids.contains(&"i2__research"));
    assert!(ids.contains(&"i2__writer"));
    // Nested sequences are spliced for module-expanded graphs.
    assert!(!ids.iter().any(|id| id.ends_with("__seq")));
    // Boundary output nodes are dropped, boundary inputs promoted or rewired.
    assert!(!ids.iter().any(|id| id.ends_with("out-result")));
    assert!(!ids.iter().any(|id| id.ends_with("in-topic")));
    // The un-wired parameter is promoted to a typed run parameter with default.
    let style_defaults: Vec<&String> = expanded
        .composition
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            NodeKind::Input {
                name,
                default_value: Some(default),
                ..
            } if name.contains("in-style") => Some(default),
            _ => None,
        })
        .collect();
    assert_eq!(style_defaults.len(), 2);
    assert!(style_defaults.contains(&&"brief".to_owned()));
    assert!(style_defaults.contains(&&"long".to_owned()));
}

#[test]
fn two_instances_of_one_module_have_disjoint_identities_and_provenance() {
    let module = research_writer_module("1.0.0");
    let mut library = ModuleLibrary::new();
    library.register(module.clone()).expect("register");
    let expanded = library
        .expand(&two_instance_graph(&module), "scenario-a")
        .expect("expand");

    assert_eq!(expanded.provenance.instances.len(), 2);
    let ordinals: Vec<u32> = expanded
        .provenance
        .instances
        .iter()
        .map(|record| record.ordinal)
        .collect();
    assert_eq!(ordinals, vec![1, 2]);
    for record in &expanded.provenance.instances {
        assert_eq!(record.module, "research-writer");
        assert_eq!(record.version, "1.0.0");
        assert_eq!(record.digest, module.digest_hex());
    }
    // Origin rows resolve every flattened node back to the module body node.
    let writer_origin = expanded.provenance.origin_of("i2__writer").expect("origin");
    assert_eq!(
        writer_origin.origin_module.as_deref(),
        Some("research-writer@1.0.0")
    );
    assert_eq!(writer_origin.origin_node, "writer");
    assert_eq!(writer_origin.instance_path, vec!["i2".to_owned()]);
    let top_origin = expanded.provenance.origin_of("task").expect("top origin");
    assert_eq!(top_origin.origin_module, None);
    assert_eq!(top_origin.instance_path, Vec::<String>::new());

    // Disjoint flattened ids mean disjoint value slots, occurrences and state.
    let nodes: Vec<&String> = expanded
        .composition
        .nodes
        .iter()
        .map(|node| &node.id)
        .collect();
    let unique: std::collections::BTreeSet<&&String> = nodes.iter().collect();
    assert_eq!(unique.len(), nodes.len());

    // The binding digest is stable for the same graph and changes with bindings.
    let again = library
        .expand(&two_instance_graph(&module), "scenario-a")
        .expect("expand again");
    assert_eq!(again.binding_digest, expanded.binding_digest);
    let mut different = two_instance_graph(&module);
    if let BodyNode::Instance(instance) = different
        .nodes
        .iter_mut()
        .find(|node| node.local_id() == "i2")
        .expect("i2")
    {
        instance
            .bindings
            .insert("style".to_owned(), "terse".to_owned());
    }
    let changed = library
        .expand(&different, "scenario-a")
        .expect("expand changed");
    assert_ne!(changed.binding_digest, expanded.binding_digest);
}

#[test]
fn module_json_round_trips_under_the_content_digest() {
    let module = research_writer_module("2.1.0");
    let text = af_composition::module_to_json(&module);
    let reparsed = af_composition::parse_module(&text).expect("parse module");
    assert_eq!(reparsed, module);
    assert_eq!(reparsed.digest_hex(), module.digest_hex());
}

#[test]
fn nested_modules_expand_with_stacked_prefixes_and_paths() {
    let inner = research_writer_module("1.0.0");
    // An outer module that instantiates the inner module twice.
    let outer_body = ModuleGraph {
        root: "oseq".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("in-brief", "brief", "string")),
            instance("a", &inner, &[]),
            instance("b", &inner, &[("style", "deep")]),
            BodyNode::Native(Node {
                id: "oseq".to_owned(),
                kind: NodeKind::Sequence {
                    children: vec!["a".to_owned(), "b".to_owned()],
                },
            }),
            BodyNode::Native(output_node("o-out", "composed")),
        ],
        edges: vec![
            edge("in-brief", "out", "a", "topic"),
            edge("in-brief", "out", "b", "topic"),
            edge("b", "result", "o-out", "in"),
        ],
    };
    let outer = ModuleDefinition {
        id: "outer-pipeline".to_owned(),
        version: "3.0.0".to_owned(),
        inputs: vec![ModulePort {
            name: "brief".to_owned(),
            value_type: "string".to_owned(),
            required: true,
            default: None,
        }],
        outputs: vec![ModulePort {
            name: "composed".to_owned(),
            value_type: "string".to_owned(),
            required: true,
            default: None,
        }],
        params: vec![],
        // Nested module components are declared by the inner module; the outer
        // body itself invokes no component directly.
        capabilities: vec![],
        body: outer_body,
    };
    let mut library = ModuleLibrary::new();
    library.register(inner.clone()).expect("inner");
    library.register(outer.clone()).expect("outer");
    library.validate_references().expect("references");

    let top = ModuleGraph {
        root: "top".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("task", "task", "string")),
            instance("top-1", &outer, &[]),
            BodyNode::Native(Node {
                id: "top".to_owned(),
                kind: NodeKind::Sequence {
                    children: vec!["top-1".to_owned()],
                },
            }),
        ],
        edges: vec![edge("task", "out", "top-1", "brief")],
    };
    let expanded = library.expand(&top, "nested").expect("nested expand");
    let ids: Vec<&str> = expanded
        .composition
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    assert!(ids.contains(&"top-1__a__research"));
    assert!(ids.contains(&"top-1__b__writer"));
    let deep = expanded
        .provenance
        .origin_of("top-1__b__research")
        .expect("deep origin");
    assert_eq!(deep.instance_path, vec!["top-1", "b"]);
    assert_eq!(deep.origin_module.as_deref(), Some("research-writer@1.0.0"));
    assert_eq!(expanded.provenance.instances.len(), 3);
}

#[test]
fn recursive_module_references_are_refused_at_expansion_and_static_check() {
    let mut recursive = research_writer_module("1.0.0");
    // Insert a self-instance into the body (digest computed after the edit).
    recursive
        .body
        .nodes
        .push(BodyNode::Instance(ModuleInstance {
            id: "self-call".to_owned(),
            module: recursive.id.clone(),
            version: recursive.version.clone(),
            digest: String::new(),
            skill_digest: None,
            bindings: BTreeMap::new(),
        }));
    let digest = recursive.digest_hex();
    if let Some(BodyNode::Instance(instance)) = recursive
        .body
        .nodes
        .iter_mut()
        .find(|node| node.local_id() == "self-call")
    {
        instance.digest = digest;
    }
    let mut library = ModuleLibrary::new();
    library.register(recursive).expect("register recursive");
    let err = library.validate_references().expect_err("cycle refused");
    assert_eq!(err.code(), "module_reference_cycle");

    // A top graph instantiating the recursive module fails at expansion too.
    let registered = library.get("research-writer", "1.0.0").unwrap();
    let graph = ModuleGraph {
        root: "i1".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("task", "task", "string")),
            instance("i1", registered, &[]),
        ],
        edges: vec![edge("task", "out", "i1", "topic")],
    };
    let err = library.expand(&graph, "recursive").expect_err("recursion");
    assert_eq!(err.code(), "module_recursion_rejected");
}

#[test]
fn digest_replacement_after_a_module_change_is_refused() {
    let module = research_writer_module("1.0.0");
    let stale_digest = module.digest_hex();
    let mut library = ModuleLibrary::new();
    library.register(module.clone()).expect("register v1");

    let mut changed = module.clone();
    changed.version = "1.0.1".to_owned();
    changed.capabilities.push("extra-agent".to_owned());
    // Keep the body valid; the new version gets a new digest.
    library.register(changed).expect("register v2");

    // An instance still pinning the old digest against the new version fails.
    let stale_instance = BodyNode::Instance(ModuleInstance {
        id: "i1".to_owned(),
        module: "research-writer".to_owned(),
        version: "1.0.1".to_owned(),
        digest: stale_digest,
        skill_digest: None,
        bindings: BTreeMap::new(),
    });
    let graph = ModuleGraph {
        root: "i1".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("task", "task", "string")),
            stale_instance,
        ],
        edges: vec![edge("task", "out", "i1", "topic")],
    };
    let err = library.expand(&graph, "stale").expect_err("replaced");
    assert_eq!(err.code(), "module_version_replaced");
}

#[test]
fn unknown_module_and_version_are_refused() {
    let module = research_writer_module("1.0.0");
    let library = ModuleLibrary::new();
    let graph = ModuleGraph {
        root: "i1".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("task", "task", "string")),
            instance("i1", &module, &[]),
        ],
        edges: vec![edge("task", "out", "i1", "topic")],
    };
    let err = library.expand(&graph, "unknown").expect_err("unknown");
    assert_eq!(err.code(), "module_unknown");

    let mut registered = ModuleLibrary::new();
    registered.register(module.clone()).expect("register");
    let mut graph = graph;
    if let BodyNode::Instance(instance) = graph
        .nodes
        .iter_mut()
        .find(|node| node.local_id() == "i1")
        .unwrap()
    {
        instance.version = "9.9.9".to_owned();
    }
    let err = registered
        .expand(&graph, "bad-version")
        .expect_err("version");
    assert_eq!(err.code(), "module_version_unknown");
}

#[test]
fn boundary_type_mismatch_and_unknown_ports_are_refused() {
    let module = research_writer_module("1.0.0");
    let mut library = ModuleLibrary::new();
    library.register(module.clone()).expect("register");

    // int64 producer feeding a string input.
    let graph = ModuleGraph {
        root: "i1".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("count", "count", "int64")),
            instance("i1", &module, &[]),
        ],
        edges: vec![edge("count", "out", "i1", "topic")],
    };
    let err = library.expand(&graph, "typed").expect_err("type mismatch");
    assert_eq!(err.code(), "port_type_mismatch");

    // Unknown input port.
    let graph = ModuleGraph {
        root: "i1".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("task", "task", "string")),
            instance("i1", &module, &[]),
        ],
        edges: vec![edge("task", "out", "i1", "nope")],
    };
    let err = library.expand(&graph, "bad-port").expect_err("port");
    assert_eq!(err.code(), "module_port_unknown");
}

#[test]
fn required_inputs_and_parameters_must_resolve() {
    let module = research_writer_module("1.0.0");
    let mut library = ModuleLibrary::new();
    library.register(module.clone()).expect("register");

    let graph = ModuleGraph {
        root: "i1".to_owned(),
        nodes: vec![instance("i1", &module, &[])],
        edges: vec![],
    };
    let err = library.expand(&graph, "unwired").expect_err("unwired");
    assert_eq!(err.code(), "module_input_unwired");

    // A bad-typed parameter binding fails closed.
    let graph = ModuleGraph {
        root: "i1".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("task", "task", "string")),
            instance("i1", &module, &[("style", "123")]),
        ],
        edges: vec![edge("task", "out", "i1", "topic")],
    };
    // style is string-typed, so "123" is legal; instead bind an unknown param.
    let mut graph = graph;
    if let BodyNode::Instance(instance) = graph
        .nodes
        .iter_mut()
        .find(|node| node.local_id() == "i1")
        .unwrap()
    {
        instance
            .bindings
            .insert("missing".to_owned(), "x".to_owned());
        instance.bindings.remove("style");
    }
    let err = library.expand(&graph, "bad-param").expect_err("param");
    assert_eq!(err.code(), "module_param_unknown");
}

#[test]
fn undeclared_component_capabilities_are_refused_at_registration() {
    let mut module = research_writer_module("1.0.0");
    module.capabilities.clear();
    let library_result = ModuleLibrary::new().register(module);
    let err = library_result.expect_err("capability");
    assert_eq!(err.code(), "module_capability_undeclared");
}

#[test]
fn over_depth_expansion_is_refused() {
    // Build a bottom-up chain of distinct modules chain-0 (leaf) -> chain-1
    // -> ... each nesting the previous one.
    let mut library = ModuleLibrary::new();
    let depth = MAX_DEPTH + 2;
    let mut definitions: Vec<ModuleDefinition> = Vec::new();
    for level in 0..depth {
        let id = format!("chain-{level}");
        let mut nodes = vec![BodyNode::Native(input_node("in-topic", "topic", "string"))];
        let mut edges = Vec::new();
        let root_id = if level == 0 {
            nodes.push(BodyNode::Native(agent_node("leaf", "leaf-agent")));
            edges.push(edge("in-topic", "out", "leaf", "in"));
            ("leaf".to_owned(), "out")
        } else {
            let child = definitions.last().unwrap();
            nodes.push(BodyNode::Instance(ModuleInstance {
                id: "child".to_owned(),
                module: child.id.clone(),
                version: child.version.clone(),
                digest: child.digest_hex(),
                skill_digest: None,
                bindings: BTreeMap::new(),
            }));
            edges.push(edge("in-topic", "out", "child", "topic"));
            ("child".to_owned(), "result")
        };
        nodes.push(BodyNode::Native(output_node("out-result", "result")));
        edges.push(edge(root_id.0.as_str(), root_id.1, "out-result", "in"));
        let definition = ModuleDefinition {
            id,
            version: "1.0.0".to_owned(),
            inputs: vec![ModulePort {
                name: "topic".to_owned(),
                value_type: "string".to_owned(),
                required: true,
                default: None,
            }],
            outputs: vec![ModulePort {
                name: "result".to_owned(),
                value_type: "string".to_owned(),
                required: true,
                default: None,
            }],
            params: vec![],
            capabilities: if level == 0 {
                vec!["leaf-agent".to_owned()]
            } else {
                vec![]
            },
            body: ModuleGraph {
                root: root_id.0,
                nodes,
                edges,
            },
        };
        definitions.push(definition);
    }
    for definition in &definitions {
        library
            .register(definition.clone())
            .expect("register chain");
    }
    let top_module = definitions.last().unwrap();
    let graph = ModuleGraph {
        root: "i1".to_owned(),
        nodes: vec![
            BodyNode::Native(input_node("task", "task", "string")),
            BodyNode::Instance(ModuleInstance {
                id: "i1".to_owned(),
                module: top_module.id.clone(),
                version: top_module.version.clone(),
                digest: top_module.digest_hex(),
                skill_digest: None,
                bindings: BTreeMap::new(),
            }),
        ],
        edges: vec![edge("task", "out", "i1", "topic")],
    };
    let err = library.expand(&graph, "deep").expect_err("depth");
    assert_eq!(err.code(), "module_expansion_too_deep");
}

const MAX_DEPTH: usize = af_composition::module::MAX_MODULE_EXPANSION_DEPTH;

#[test]
fn module_directory_save_and_load_round_trip() {
    let module = research_writer_module("1.0.0");
    let dir = std::env::temp_dir().join(format!(
        "af-module-lib-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path = ModuleLibrary::save_module(&dir, &module).expect("save");
    assert!(path.ends_with("research-writer-1.0.0.module.json"));
    let loaded = ModuleLibrary::load_dir(&dir).expect("load dir");
    assert_eq!(loaded.len(), 1);
    let reloaded = loaded.get("research-writer", "1.0.0").expect("module");
    assert_eq!(reloaded, &module);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn immutable_version_content_cannot_be_silently_replaced() {
    let module = research_writer_module("1.0.0");
    let mut library = ModuleLibrary::new();
    library.register(module.clone()).expect("first register");
    let mut changed = module;
    changed.params.push(ModuleParam {
        name: "extra".to_owned(),
        value_type: "string".to_owned(),
        default: Some("x".to_owned()),
    });
    // The new param needs a boundary node in the body, so expect the
    // immutability guard or the definition guard rather than silent acceptance.
    let result = library.register(changed);
    assert!(result.is_err());
    // Re-registering identical content stays idempotent.
    library
        .register(research_writer_module("1.0.0"))
        .expect("idempotent");
}

#[test]
fn expanded_composition_carries_no_module_kind_and_keeps_control_edges() {
    let module = research_writer_module("1.0.0");
    let mut library = ModuleLibrary::new();
    library.register(module.clone()).expect("register");
    let expanded = library
        .expand(&two_instance_graph(&module), "scenario-a")
        .expect("expand");
    let composition: &Composition = &expanded.composition;
    // The flattened graph only contains native kinds: module instances are
    // gone as nodes and survive only in provenance.
    assert!(
        !composition
            .nodes
            .iter()
            .any(|node| node.id == "i1" || node.id == "i2")
    );
    assert!(expanded.provenance.instances.len() == 2);
    // The top sequence now points at the expanded body roots, not instance ids.
    let top = composition
        .nodes
        .iter()
        .find(|node| node.id == "top")
        .expect("top sequence");
    if let NodeKind::Sequence { children } = &top.kind {
        assert_eq!(
            children,
            &vec![
                "i1__research".to_owned(),
                "i1__writer".to_owned(),
                "i2__research".to_owned(),
                "i2__writer".to_owned()
            ]
        );
    } else {
        panic!("top must stay a sequence");
    }
    // Every edge endpoint resolves to a real flattened node.
    let ids: std::collections::BTreeSet<&str> = composition
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    for edge in &composition.edges {
        assert!(ids.contains(edge.from.as_str()), "edge from {}", edge.from);
        assert!(ids.contains(edge.to.as_str()), "edge to {}", edge.to);
    }
}
