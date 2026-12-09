//! Unified component registry: identity separation, immutable versions,
//! no-silent-swap guarantees and admission snapshot binding.

use af_composition::{ComponentDefinition, ComponentRegistry, ConfigField, WorkflowDocument};
use std::collections::BTreeMap;

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    WorkflowDocument::parse(&std::fs::read_to_string(path).expect("read")).expect("parse")
}

#[test]
fn registry_resolves_every_invoke_binding_and_is_deterministic() {
    let document = load("react-bounded");
    let registry = ComponentRegistry::from_document(&document).expect("registry");
    assert!(registry.len() >= 5);
    let snapshot = registry.snapshot(&document).expect("snapshot");
    assert_eq!(
        snapshot.bindings.len(),
        document
            .composition
            .nodes
            .iter()
            .filter(|node| matches!(
                node.kind,
                af_composition::NodeKind::Agent { .. } | af_composition::NodeKind::Tool { .. }
            ))
            .count()
    );
    // Every binding carries an implementation digest and an exact pin.
    for binding in &snapshot.bindings {
        assert_eq!(
            binding.contract_pin.len(),
            "experimental-sim/".len() + binding.component_id.len() + 1 + binding.version.len()
        );
        assert_eq!(binding.implementation_digest.len(), 64);
    }
    // Stable across rebuilds and serialized as evidence.
    let again = ComponentRegistry::from_document(&document)
        .unwrap()
        .snapshot(&document)
        .unwrap();
    assert_eq!(again.registry_digest, snapshot.registry_digest);
    assert_eq!(again.bindings, snapshot.bindings);
    let json = snapshot.to_json();
    assert_eq!(json["schema"], "component-assembly-snapshot-v1");
}

#[test]
fn module_workflow_components_are_also_registry_bound() {
    let document = load("module-research-writer");
    let registry = ComponentRegistry::from_document(&document).expect("registry");
    let snapshot = registry.snapshot(&document).expect("snapshot");
    let nodes: Vec<&str> = snapshot
        .bindings
        .iter()
        .map(|binding| binding.node_id.as_str())
        .collect();
    // Flattened module nodes are bound individually, per instance.
    assert!(nodes.iter().any(|id| id.starts_with("i1__")));
    assert!(nodes.iter().any(|id| id.starts_with("i2__")));
    // The public admission helper returns the same snapshot.
    let helper = af_composition::document::assembly_snapshot(&document).expect("helper");
    assert_eq!(helper.registry_digest, snapshot.registry_digest);
}

#[test]
fn changed_implementation_under_the_same_version_is_refused() {
    let document = load("react-bounded");
    let registry = ComponentRegistry::from_document(&document).expect("registry");
    let snapshot = registry.snapshot(&document).expect("snapshot");

    // Mutate one component's behavior while keeping id and version.
    let mut changed = document.clone();
    if let Some(component) = changed.components.get_mut("react-tool") {
        component.behavior = "echo".to_owned();
    }
    let swapped = ComponentRegistry::from_document(&changed).expect("new registry");
    let err = swapped
        .verify(&changed, &snapshot)
        .expect_err("substitution must fail");
    assert_eq!(err.code(), "assembly_substituted");

    // And registering both under the same id@version is an immutability error.
    let mut duplicate = registry.clone();
    let definition = swapped
        .iter()
        .find(|definition| definition.identity.id == "react-tool")
        .unwrap()
        .clone();
    let err = duplicate
        .register(definition)
        .expect_err("immutable version");
    assert_eq!(err.code(), "component_version_exists");
}

#[test]
fn pin_substitution_and_unknown_components_fail_closed() {
    let document = load("react-bounded");
    ComponentRegistry::from_document(&document).expect("baseline registry builds");

    let mut tampered = document.clone();
    if let Some(component) = tampered.components.get_mut("react-tool") {
        component.assembly_pin = "experimental-sim/react-tool@tampered".to_owned();
    }
    let err = ComponentRegistry::from_document(&tampered)
        .and_then(|registry| registry.snapshot(&tampered))
        .expect_err("pin");
    assert_eq!(err.code(), "component_pin_rejected");

    // An unknown component referenced by a graph node cannot resolve.
    let mut orphan = document.clone();
    orphan.components.remove("react-parser");
    let err = ComponentRegistry::from_document(&orphan)
        .and_then(|registry| registry.snapshot(&orphan))
        .expect_err("unregistered");
    assert_eq!(err.code(), "component_unregistered");
}

#[test]
fn configuration_is_validated_against_a_declared_schema() {
    let definition = ComponentDefinition {
        identity: af_composition::ComponentIdentity {
            id: "cfg-tool".to_owned(),
            version: "1.0.0".to_owned(),
            contract_pin: "experimental-sim/cfg-tool@1.0.0".to_owned(),
        },
        role: "tool".to_owned(),
        implementation: af_composition::ImplementationId {
            behavior: "prefix".to_owned(),
            implementation_digest: "0".repeat(64),
        },
        inputs: vec![("in".to_owned(), "string".to_owned())],
        outputs: vec![("out".to_owned(), "string".to_owned())],
        config_schema: vec![
            ConfigField {
                name: "limit".to_owned(),
                value_type: "int64".to_owned(),
                required: true,
            },
            ConfigField {
                name: "verbose".to_owned(),
                value_type: "bool".to_owned(),
                required: false,
            },
        ],
        capabilities: vec!["tool_invocation".to_owned()],
        tool_selection: vec![],
        budget: af_composition::ComponentBudget::default(),
    };
    let mut registry = ComponentRegistry::default();
    registry.register(definition).expect("register");

    let ok = BTreeMap::from([
        ("limit".to_owned(), "7".to_owned()),
        ("verbose".to_owned(), "true".to_owned()),
    ]);
    registry
        .validate_config("cfg-tool", "1.0.0", &ok)
        .expect("valid config");

    let mut unknown = ok.clone();
    unknown.insert("mystery".to_owned(), "x".to_owned());
    assert_eq!(
        registry
            .validate_config("cfg-tool", "1.0.0", &unknown)
            .expect_err("unknown field")
            .code(),
        "component_config_unknown"
    );

    let bad_type = BTreeMap::from([("limit".to_owned(), "seven".to_owned())]);
    assert_eq!(
        registry
            .validate_config("cfg-tool", "1.0.0", &bad_type)
            .expect_err("bad type")
            .code(),
        "component_config_type_mismatch"
    );

    let empty = BTreeMap::new();
    assert_eq!(
        registry
            .validate_config("cfg-tool", "1.0.0", &empty)
            .expect_err("missing required")
            .code(),
        "component_config_missing"
    );
}

#[test]
fn admission_refuses_a_swapped_document_before_any_handler() {
    let mut document = load("react-bounded");
    let sealed = document.seal_registry_digest().expect("seal");
    assert_eq!(sealed.len(), 64);

    // The sealed digest survives a lossless JSON round-trip.
    let reparsed = WorkflowDocument::parse(&document.export()).expect("reparse");
    assert_eq!(
        reparsed.declared_registry_digest.as_deref(),
        Some(sealed.as_str())
    );

    let world = af_composition::CompileWorld::load().expect("world");
    // Baseline admission succeeds with the sealed registry.
    af_composition::inspect_document(&world, &document).expect("baseline admission");

    // Swap one implementation while keeping name, version and assembly pin.
    let mut swapped = document.clone();
    if let Some(component) = swapped.components.get_mut("react-model") {
        component.behavior = "fail".to_owned();
    }
    let err = af_composition::inspect_document(&world, &swapped).expect_err("swapped admission");
    assert_eq!(err.code(), "assembly_substituted");

    // A document without a sealed digest keeps the permissive path (older
    // files remain valid; pin/role checks still apply).
    let mut unsealed = load("react-bounded");
    unsealed.declared_registry_digest = None;
    af_composition::inspect_document(&world, &unsealed).expect("unsealed still admits");
}
