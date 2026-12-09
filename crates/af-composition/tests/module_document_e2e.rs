//! End-to-end reusable-module coverage through the real document → expansion
//! → validate → lower → compile_static → durability/reducer path.
//!
//! Every assertion here runs the same sealed pipeline as production-shaped
//! workflows; modules remain an INTERNAL/NON-WIRE authoring layer and no new
//! opcode is introduced.

use af_composition::{RunRepository, WorkflowDocument};
use std::collections::BTreeMap;

fn load_example(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    WorkflowDocument::parse(&std::fs::read_to_string(path).expect("read workflow")).expect("parse")
}

fn run(
    document: &WorkflowDocument,
    inputs: &[(&str, &str)],
    run_id: &str,
) -> af_composition::RunReport {
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let map = inputs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<BTreeMap<_, _>>();
    let handle = repo
        .run_document(document, &map, Some(run_id))
        .expect("run");
    repo.report(&handle.run_id).expect("report").clone()
}

#[test]
fn encapsulated_module_runs_twice_with_independent_values_and_provenance() {
    let document = load_example("module-research-writer");

    // The raw authoring graph retains module instances; the stored
    // composition is the flattened lowering.
    let raw = document.authoring_graph.as_ref().expect("authoring graph");
    assert!(
        raw.nodes
            .iter()
            .any(|node| matches!(node, af_composition::BodyNode::Instance(_)))
    );
    assert_eq!(document.modules.len(), 1);
    assert_eq!(document.provenance.as_ref().unwrap().instances.len(), 2);
    assert!(document.module_binding_digest.is_some());
    assert!(
        document
            .composition
            .nodes
            .iter()
            .all(|node| !node.id.contains("__")
                || node.id.starts_with("i1__")
                || node.id.starts_with("i2__"))
    );

    let report = run(&document, &[("task", "tides")], "module-e2e-1");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    // Four simulator invocations: research+writer inside each of two instances.
    assert_eq!(report.invocations.len(), 4);
    let by_node: BTreeMap<_, _> = report
        .outputs
        .iter()
        .map(|output| (output.node_id.clone(), output.value.clone()))
        .collect();
    assert_eq!(by_node["i1__research"], "research:tides");
    assert_eq!(by_node["i1__writer"], "writer:brief:research:tides");
    // The second instance consumes the first instance's module output, and
    // its own `long` style parameter is independent of the first default.
    assert_eq!(
        by_node["i2__research"],
        "research:writer:brief:research:tides"
    );
    assert_eq!(
        by_node["i2__writer"],
        "writer:long:research:writer:brief:research:tides"
    );

    // Provenance joins each flattened invocation node back to its origin.
    let provenance = document.provenance.as_ref().unwrap();
    let origin = provenance.origin_of("i2__writer").expect("origin");
    assert_eq!(
        origin.origin_module.as_deref(),
        Some("research-writer@1.0.0")
    );
    assert_eq!(origin.origin_node, "writer");
    assert_eq!(origin.instance_path, vec!["i2".to_owned()]);
    for invocation in &report.invocations {
        assert!(
            provenance.origin_of(&invocation.node_id).is_some(),
            "every invocation node has a module origin: {}",
            invocation.node_id
        );
    }
}

#[test]
fn two_runs_of_one_module_workflow_have_independent_run_state() {
    let document = load_example("module-research-writer");
    let first = run(&document, &[("task", "alpha")], "module-iso-a");
    let second = run(&document, &[("task", "beta")], "module-iso-b");
    assert_ne!(first.run_id, second.run_id);
    assert_ne!(first.live_projection_hex, second.live_projection_hex);
    let value = |report: &af_composition::RunReport, node: &str| {
        report
            .outputs
            .iter()
            .find(|output| output.node_id == node)
            .map(|output| output.value.clone())
            .expect("output")
    };
    assert!(value(&first, "i1__research").ends_with("alpha"));
    assert!(value(&second, "i1__research").ends_with("beta"));
    // Each run replays with zero handler calls from its own journal.
    let world = af_composition::CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let map = BTreeMap::from([("task".to_owned(), "gamma".to_owned())]);
    let handle = repo
        .run_document(&document, &map, Some("module-iso-replay"))
        .expect("run");
    let replay = repo.replay_recorded(&handle.run_id).expect("replay");
    assert_eq!(replay.handler_calls, 0);
    assert!(replay.matches);
}

#[test]
fn module_workflow_export_is_a_lossless_round_trip() {
    let document = load_example("module-research-writer");
    let exported = document.export();
    let reparsed = WorkflowDocument::parse(&exported).expect("reparse");
    assert_eq!(reparsed.authoring_graph, document.authoring_graph);
    assert_eq!(reparsed.modules, document.modules);
    assert_eq!(reparsed.components.len(), document.components.len());
    // Re-expansion is deterministic: identical flattened graph and binding.
    assert_eq!(reparsed.composition, document.composition);
    assert_eq!(
        reparsed.module_binding_digest,
        document.module_binding_digest
    );
}

#[test]
fn replaced_module_digest_is_refused_at_document_parse() {
    let path = format!(
        "{}/examples/module-research-writer.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    for node in value["nodes"].as_array_mut().expect("nodes") {
        if node["kind"] == "module" {
            node["digest"] = serde_json::json!("0".repeat(64));
        }
    }
    let err = WorkflowDocument::parse(&value.to_string()).expect_err("stale pin rejected");
    assert_eq!(err.code(), "module_version_replaced");
}

#[test]
fn recursive_module_document_is_refused_before_any_lowering() {
    // A module whose body instantiates itself cannot pin a content digest
    // honestly; the structural recursion check wins.
    let module = r#"{
      "format": "agentflow.module.experimental",
      "format_version": 1,
      "id": "looping",
      "version": "1.0.0",
      "inputs": [{"name":"topic","value_type":"string","required":true,"default":null}],
      "outputs": [{"name":"result","value_type":"string","required":true,"default":null}],
      "params": [],
      "capabilities": [],
      "body": {
        "root": "self-call",
        "nodes": [
          {"id":"in-topic","kind":"input","name":"topic","value_type":"string"},
          {"id":"self-call","kind":"module","module":"looping","version":"1.0.0","digest":"x","bindings":{}},
          {"id":"out-result","kind":"output","name":"result"}
        ],
        "edges": [
          {"from":"in-topic","from_port":"out","to":"self-call","to_port":"topic"},
          {"from":"self-call","from_port":"result","to":"out-result","to_port":"in"}
        ]
      }
    }"#;
    let mut library = af_composition::ModuleLibrary::new();
    let definition = af_composition::parse_module(module).expect("module parses");
    library.register(definition).expect("register");
    let err = library.validate_references().expect_err("cycle");
    assert_eq!(err.code(), "module_reference_cycle");
}

#[test]
fn duplicate_boundary_producer_is_refused() {
    let document = load_example("module-research-writer");
    let mut graph = document.authoring_graph.as_ref().unwrap().clone();
    graph.edges.push(af_composition::Edge {
        from: "task".to_owned(),
        from_port: "out".to_owned(),
        to: "i2".to_owned(),
        to_port: "topic".to_owned(),
    });
    let mut library = af_composition::ModuleLibrary::new();
    for module in &document.modules {
        library.register(module.clone()).expect("register");
    }
    let err = library.expand(&graph, "dup").expect_err("duplicate");
    assert_eq!(err.code(), "duplicate_input");
}

#[test]
fn module_library_directory_loads_and_validates() {
    let dir = format!("{}/examples/modules", env!("CARGO_MANIFEST_DIR"));
    let library =
        af_composition::ModuleLibrary::load_dir(std::path::Path::new(&dir)).expect("load dir");
    assert_eq!(library.len(), 1);
    library.validate_references().expect("references");
    let module = library.get("research-writer", "1.0.0").expect("module");
    assert_eq!(module.digest_hex().len(), 64);
}

#[test]
fn leaf_root_module_output_extracts_to_a_workflow_result() {
    // A module whose body root is a single leaf can legally feed a top-level
    // WorkflowOutputDecl under the frozen scoped-dataflow ownership rule.
    let module = r#"{
      "format": "agentflow.module.experimental",
      "format_version": 1,
      "id": "echo-module",
      "version": "1.0.0",
      "inputs": [{"name":"topic","value_type":"string","required":true,"default":null}],
      "outputs": [{"name":"result","value_type":"string","required":true,"default":null}],
      "params": [],
      "capabilities": ["echo-agent"],
      "body": {
        "root": "echo",
        "nodes": [
          {"id":"in-topic","kind":"input","name":"topic","value_type":"string"},
          {"id":"echo","kind":"agent","component":"echo-agent"},
          {"id":"out-result","kind":"output","name":"result"}
        ],
        "edges": [
          {"from":"in-topic","from_port":"out","to":"echo","to_port":"in"},
          {"from":"echo","from_port":"out","to":"out-result","to_port":"in"}
        ]
      }
    }"#;
    let definition = af_composition::parse_module(module).expect("module");
    let digest = definition.digest_hex();
    let workflow = serde_json::json!({
      "format": "agentflow.workflow.experimental",
      "format_version": 1,
      "name": "leaf-module-output",
      "root": "i1",
      "nodes": [
        {"id":"task","kind":"input","name":"task","value_type":"string"},
        {"id":"i1","kind":"module","module":"echo-module","version":"1.0.0","digest":digest,"bindings":{}},
        {"id":"summary","kind":"output","name":"summary"}
      ],
      "edges": [
        {"from":"task","from_port":"out","to":"i1","to_port":"topic"},
        {"from":"i1","from_port":"result","to":"summary","to_port":"in"}
      ],
      "modules": [serde_json::from_str::<serde_json::Value>(module).unwrap()],
      "components": [
        {"name":"echo-agent","version":"sim-1","role":"agent","behavior":"prefix","prefix":"echoed",
         "assembly_pin":"experimental-sim/echo-agent@sim-1","support":"simulated"}
      ]
    });
    let document = WorkflowDocument::parse(&workflow.to_string()).expect("parse");
    let report = run(&document, &[("task", "hello")], "leaf-module-1");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let result = report
        .workflow_results
        .iter()
        .find(|result| result.name == "summary")
        .expect("workflow result");
    assert_eq!(result.value.as_deref(), Some("echoed:hello"));
    assert_eq!(result.replay_value.as_deref(), Some("echoed:hello"));
}
