//! Reusable, user-authored composition modules (INTERNAL / NON-WIRE).
//!
//! A module is a named, versioned, content-addressed authoring fragment: a
//! small control graph with declared typed input ports, output ports and
//! constant parameters. Modules are **not** a fourteenth opcode and not a
//! second runtime. A [`ModuleLibrary`] deterministically *lowers* every module
//! instance into the plain [`crate::model::Composition`] graph by deep copying
//! the module body under a stable instance prefix, rewiring the module
//! boundary onto parent producers, and promoting un-wired inputs and
//! parameters to typed run parameters with defaults. The flattened graph then
//! flows through the unchanged validate → lower → `compile_static` →
//! durability/reducer path.
//!
//! The module digest is a plain internal SHA-256 over the canonical module
//! JSON ([`af_durability::journal::internal_sha2`], the same non-HashV1
//! integrity helper the replay bundle uses). It is deliberately not one of the
//! frozen 14 HashV1 domains: modules stay an experimental authoring layer.
//!
//! Fail-closed negatives: unknown module, wrong version, digest replacement,
//! recursive/transitively cyclic references, unknown ports, type mismatch at
//! the boundary, unbound required inputs/parameters, undeclared capabilities,
//! identity collisions and over-size expansions are all refused before any
//! opcode is lowered.

use crate::error::CompositionError;
use crate::model::{
    Composition, Edge, Node, NodeKind, port_type as catalog_port_type, reject_type_mismatch,
};
use af_durability::journal::internal_sha2;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Format token for one module file. A different token is refused.
pub const MODULE_FORMAT: &str = "agentflow.module.experimental";
/// Module format version. Later versions are refused until separately admitted.
pub const MODULE_FORMAT_VERSION: u64 = 1;
/// Maximum module nesting depth (the top workflow is depth 0).
pub const MAX_MODULE_EXPANSION_DEPTH: usize = 8;
/// Maximum nodes in a flattened graph.
pub const MAX_FLATTENED_NODES: usize = 512;
/// Maximum module instances materialized in one expansion.
pub const MAX_MODULE_INSTANCES: usize = 64;
/// Maximum size of one module file on disk.
pub const MAX_MODULE_FILE_BYTES: u64 = 256 * 1024;
/// Prefix separator joining instance path segments. Source ids may not contain
/// `_`, so a prefixed id can never collide with a source id.
pub const INSTANCE_SEP: &str = "__";

const VALUE_TYPES: &[&str] = &["string", "int64", "bool", "list"];

/// One typed module boundary port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModulePort {
    /// Port name unique inside the module.
    pub name: String,
    /// `string`, `int64`, `bool`, or `list`.
    pub value_type: String,
    /// Whether an instance must wire this input. Outputs are always required.
    pub required: bool,
    /// Encoded default admitted when an instance leaves the input un-wired.
    pub default: Option<String>,
}

/// One module parameter: a typed constant bound at instantiation time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleParam {
    /// Parameter name unique inside the module and disjoint from input names.
    pub name: String,
    /// `string`, `int64`, or `bool`.
    pub value_type: String,
    /// Encoded default used when an instance supplies no binding.
    pub default: Option<String>,
}

/// A module instance placed inside an authoring graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleInstance {
    /// Local node id, unique inside the containing graph.
    pub id: String,
    /// Referenced module id.
    pub module: String,
    /// Exact pinned version. `latest` is refused.
    pub version: String,
    /// Content digest pin recorded by the authoring tool.
    pub digest: String,
    /// Optional reusable-skill contract digest. Plain modules leave this
    /// absent; a skill reference pins both the module body and the complete
    /// contract so same-version contract edits cannot silently replace it.
    pub skill_digest: Option<String>,
    /// Parameter name to encoded constant value.
    pub bindings: BTreeMap<String, String>,
}

/// One node of an authoring graph: either a native composition node or a
/// module instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyNode {
    /// A plain composition node.
    Native(Node),
    /// A reusable module instance.
    Instance(ModuleInstance),
}

impl BodyNode {
    /// The local node id of either a native node or a module instance.
    #[must_use]
    pub fn local_id(&self) -> &str {
        match self {
            BodyNode::Native(node) => node.id.as_str(),
            BodyNode::Instance(instance) => instance.id.as_str(),
        }
    }
}

/// An authoring graph: the body of a module or the top-level workflow graph.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleGraph {
    /// Control root node id.
    pub root: String,
    /// Nodes in stable authoring order.
    pub nodes: Vec<BodyNode>,
    /// Data edges. Edges to/from instances use module port names.
    pub edges: Vec<Edge>,
}

/// A reusable module definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleDefinition {
    /// Stable module id, an ascii token.
    pub id: String,
    /// Exact version. Versions are immutable once registered.
    pub version: String,
    /// Declared input ports.
    pub inputs: Vec<ModulePort>,
    /// Declared output ports.
    pub outputs: Vec<ModulePort>,
    /// Declared parameters.
    pub params: Vec<ModuleParam>,
    /// Capability tokens: every agent/tool component the body invokes must be
    /// declared here. Non-component capability tokens may also be declared.
    pub capabilities: Vec<String>,
    /// Inner authoring graph.
    pub body: ModuleGraph,
}

impl ModuleDefinition {
    /// Recomputes the internal content digest over the canonical JSON.
    #[must_use]
    pub fn digest_hex(&self) -> String {
        hex_bytes(&internal_sha2(self.canonical_json().as_bytes()))
    }

    /// Stable `id@version` token.
    #[must_use]
    pub fn ref_token(&self) -> String {
        format!("{}@{}", self.id, self.version)
    }

    /// Canonical, field-order-fixed JSON representation.
    #[must_use]
    pub fn canonical_json(&self) -> String {
        canonical_module_value(self).to_string()
    }

    /// Finds a declared input port by name.
    #[must_use]
    pub fn input_port(&self, name: &str) -> Option<&ModulePort> {
        self.inputs.iter().find(|port| port.name == name)
    }

    /// Finds a declared output port by name.
    #[must_use]
    pub fn output_port(&self, name: &str) -> Option<&ModulePort> {
        self.outputs.iter().find(|port| port.name == name)
    }

    /// Finds a declared parameter by name.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&ModuleParam> {
        self.params.iter().find(|param| param.name == name)
    }
}

/// One provenance row: where a flattened node came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginRecord {
    /// Node id in the flattened composition.
    pub flattened_node: String,
    /// Instance-id path outer → inner. Empty for top-level native nodes.
    pub instance_path: Vec<String>,
    /// `module@version` whose body contained the original node, if any.
    pub origin_module: Option<String>,
    /// Original node id inside that module body (or the top-level id).
    pub origin_node: String,
}

/// One materialized module instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceRecord {
    /// Instance node id inside its parent graph.
    pub instance_id: String,
    /// Instance-id path outer → inner.
    pub path: Vec<String>,
    /// Module id.
    pub module: String,
    /// Pinned version.
    pub version: String,
    /// Verified content digest.
    pub digest: String,
    /// Verified reusable-skill contract digest, when this occurrence is a
    /// skill reference.
    pub skill_digest: Option<String>,
    /// Stable expansion ordinal, assigned in authoring order.
    pub ordinal: u32,
    /// Parameter bindings actually applied (encoded values).
    pub bindings: BTreeMap<String, String>,
}

/// The full expansion provenance. Joining this with
/// [`crate::LoweredWorkflow`] and the run's instance/invocation observations
/// yields the module-instance → original-node → lowered-op → occurrence chain.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpansionProvenance {
    /// Per-flattened-node origin rows, in flattened node order.
    pub origins: Vec<OriginRecord>,
    /// Materialized instances in ordinal order.
    pub instances: Vec<InstanceRecord>,
}

impl ExpansionProvenance {
    /// Origin of one flattened node.
    #[must_use]
    pub fn origin_of(&self, flattened_node: &str) -> Option<&OriginRecord> {
        self.origins
            .iter()
            .find(|record| record.flattened_node == flattened_node)
    }

    /// Stable JSON for the CLI, session API and editor.
    #[must_use]
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "schema": "module-expansion-provenance-v1",
            "origins": self.origins.iter().map(|record| serde_json::json!({
                "flattened_node": record.flattened_node,
                "instance_path": record.instance_path,
                "origin_module": record.origin_module,
                "origin_node": record.origin_node,
            })).collect::<Vec<_>>(),
            "instances": self.instances.iter().map(|record| serde_json::json!({
                "instance_id": record.instance_id,
                "path": record.path,
                "module": record.module,
                "version": record.version,
                "digest": record.digest,
                "ordinal": record.ordinal,
                "bindings": record.bindings,
            })).collect::<Vec<_>>(),
        })
    }
}

/// The result of one deterministic expansion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedModule {
    /// A plain composition ready for the unchanged validate/lower path.
    pub composition: Composition,
    /// Instance and node provenance.
    pub provenance: ExpansionProvenance,
    /// Digest binding every module version, content digest and parameter value.
    pub binding_digest: String,
}

/// The local module directory. Versions are immutable.
#[derive(Debug, Clone, Default)]
pub struct ModuleLibrary {
    modules: BTreeMap<String, BTreeMap<String, ModuleDefinition>>,
}

impl ModuleLibrary {
    /// Creates an empty library.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one definition. Re-registering the same `(id, version)` with
    /// identical content is idempotent; different content is refused.
    ///
    /// # Errors
    /// [`CompositionError`] for an invalid definition or an immutable version
    /// with changed content.
    pub fn register(&mut self, definition: ModuleDefinition) -> Result<(), CompositionError> {
        validate_definition(&definition)?;
        let versions = self.modules.entry(definition.id.clone()).or_default();
        if let Some(existing) = versions.get(&definition.version) {
            if existing != &definition {
                return Err(CompositionError::new(
                    "module_version_exists",
                    format!(
                        "module {} version {} is immutable and already contains different content",
                        definition.id, definition.version
                    ),
                ));
            }
            return Ok(());
        }
        versions.insert(definition.version.clone(), definition);
        Ok(())
    }

    /// Parses and registers one module JSON text.
    ///
    /// # Errors
    /// Same as [`Self::register`] plus parse failures.
    pub fn register_text(&mut self, text: &str) -> Result<(), CompositionError> {
        self.register(parse_module(text)?)
    }

    /// Number of registered module versions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.modules.values().map(BTreeMap::len).sum()
    }

    /// Whether the library is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    /// Resolves one exact module version.
    #[must_use]
    pub fn get(&self, id: &str, version: &str) -> Option<&ModuleDefinition> {
        self.modules
            .get(id)
            .and_then(|versions| versions.get(version))
    }

    /// All registered modules in stable order.
    pub fn iter(&self) -> impl Iterator<Item = &ModuleDefinition> {
        self.modules.values().flat_map(BTreeMap::values)
    }

    /// Resolves an instance pin, refusing unknown modules, unknown versions
    /// and any content digest that no longer matches the registered body.
    ///
    /// # Errors
    /// [`CompositionError`] naming the first pin violation.
    pub fn resolve_pin(
        &self,
        id: &str,
        version: &str,
        digest: &str,
    ) -> Result<&ModuleDefinition, CompositionError> {
        let Some(versions) = self.modules.get(id) else {
            return Err(CompositionError::new(
                "module_unknown",
                format!("module {id} is not in the module library"),
            ));
        };
        let Some(definition) = versions.get(version) else {
            return Err(CompositionError::new(
                "module_version_unknown",
                format!("module {id} version {version} is not registered"),
            ));
        };
        let current = definition.digest_hex();
        if digest != current {
            return Err(CompositionError::new(
                "module_version_replaced",
                format!(
                    "module {} instance pins digest {digest} but version {version} now has {current}; \
                     re-validate and recompile after the module change",
                    definition.id
                ),
            ));
        }
        Ok(definition)
    }

    /// Statically validates every instance reference: resolution, digest
    /// pins, port/binding names and the cross-module reference graph (cycles
    /// refused).
    ///
    /// # Errors
    /// The first broken reference or reference cycle.
    pub fn validate_references(&self) -> Result<(), CompositionError> {
        // Structural cycle check first: a self-referential module can never
        // carry a valid content digest, so the cycle is the primary error.
        let mut stack = Vec::new();
        for definition in self.iter() {
            self.reference_walk(definition, &mut stack)?;
        }
        for definition in self.iter() {
            validate_graph_references(self, &definition.body)?;
        }
        Ok(())
    }

    fn reference_walk(
        &self,
        definition: &ModuleDefinition,
        stack: &mut Vec<String>,
    ) -> Result<(), CompositionError> {
        if stack.contains(&definition.id) {
            return Err(CompositionError::new(
                "module_reference_cycle",
                format!(
                    "module reference cycle through {}: {}",
                    definition.id,
                    stack.join(" -> ")
                ),
            ));
        }
        stack.push(definition.id.clone());
        for node in &definition.body.nodes {
            if let BodyNode::Instance(instance) = node {
                // Structural self/cyclic reference is a primary rejection,
                // checked before any digest resolution.
                if stack.contains(&instance.module) {
                    return Err(CompositionError::new(
                        "module_reference_cycle",
                        format!(
                            "module reference cycle through {}: {}",
                            instance.module,
                            stack.join(" -> ")
                        ),
                    ));
                }
                let child =
                    self.resolve_pin(&instance.module, &instance.version, &instance.digest)?;
                self.reference_walk(child, stack)?;
            }
        }
        stack.pop();
        Ok(())
    }

    /// Loads every `*.module.json` file in a controlled local directory.
    ///
    /// # Errors
    /// Directory or file IO failures, over-size files, parse failures and
    /// registration violations.
    pub fn load_dir(dir: &Path) -> Result<Self, CompositionError> {
        let mut library = Self::new();
        let entries = std::fs::read_dir(dir).map_err(|error| {
            CompositionError::new(
                "module_dir_unreadable",
                format!("cannot read module directory {}: {error}", dir.display()),
            )
        })?;
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| {
                CompositionError::new("module_dir_unreadable", error.to_string())
            })?;
            let path = entry.path();
            let is_module_file = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".module.json"));
            if is_module_file {
                files.push(path);
            }
        }
        files.sort();
        for path in files {
            let metadata = std::fs::metadata(&path).map_err(|error| {
                CompositionError::new("module_dir_unreadable", error.to_string())
            })?;
            if !metadata.is_file() {
                return Err(CompositionError::new(
                    "module_path_rejected",
                    format!("{} is not a regular file", path.display()),
                ));
            }
            if metadata.len() > MAX_MODULE_FILE_BYTES {
                return Err(CompositionError::new(
                    "module_file_too_large",
                    format!("{} exceeds {MAX_MODULE_FILE_BYTES} bytes", path.display()),
                ));
            }
            let text = std::fs::read_to_string(&path).map_err(|error| {
                CompositionError::new("module_dir_unreadable", error.to_string())
            })?;
            library.register_text(&text)?;
        }
        Ok(library)
    }

    /// Writes one module into the controlled directory as
    /// `{id}-{version}.module.json`. The id and version are restricted to
    /// filename-safe tokens so no path escape is possible.
    ///
    /// # Errors
    /// Unsafe tokens, IO failures or registration violations.
    pub fn save_module(
        dir: &Path,
        definition: &ModuleDefinition,
    ) -> Result<PathBuf, CompositionError> {
        validate_definition(definition)?;
        if !safe_file_token(&definition.id) || !safe_file_token(&definition.version) {
            return Err(CompositionError::new(
                "module_path_rejected",
                "module id and version must be filename-safe ascii tokens",
            ));
        }
        std::fs::create_dir_all(dir)
            .map_err(|error| CompositionError::new("module_dir_unwritable", error.to_string()))?;
        let path = dir.join(format!(
            "{}-{}.module.json",
            definition.id, definition.version
        ));
        std::fs::write(&path, definition.canonical_json())
            .map_err(|error| CompositionError::new("module_dir_unwritable", error.to_string()))?;
        Ok(path)
    }

    /// Deterministically expands an authoring graph into a plain composition.
    ///
    /// # Errors
    /// Any structural, pin, boundary, type or size violation, named by code.
    pub fn expand(
        &self,
        graph: &ModuleGraph,
        name: &str,
    ) -> Result<ExpandedModule, CompositionError> {
        let mut expander = Expander {
            library: self,
            nodes: Vec::new(),
            edges: Vec::new(),
            origins: Vec::new(),
            instances: Vec::new(),
            frames: Vec::new(),
            node_budget: MAX_FLATTENED_NODES,
            instance_budget: MAX_MODULE_INSTANCES,
        };
        let root = expander.expand_graph(
            graph,
            "",
            &mut Vec::new(),
            &Vec::new(),
            None,
            None,
            &BTreeSet::new(),
            &BTreeMap::new(),
        )?;
        // Module expansion may nest one Sequence inside another. The frozen
        // scoped-dataflow rule only lets a sibling leaf read values produced
        // in the same owner scope; native authors express chained work as one
        // flat Sequence. Sequence composition is associative for the reducer
        // (ordered composition), so splice nested sequences into their parent
        // for module-expanded graphs only. Plain native graphs never enter
        // this expansion path.
        let mut spliced = BTreeSet::new();
        if !expander.instances.is_empty() {
            flatten_nested_sequences(&mut expander.nodes, &mut spliced);
            if !spliced.is_empty() {
                expander.nodes.retain(|node| !spliced.contains(&node.id));
                expander
                    .origins
                    .retain(|origin| !spliced.contains(&origin.flattened_node));
            }
        }
        let composition = Composition {
            name: name.to_owned(),
            nodes: expander.nodes,
            edges: expander.edges,
            root,
        };
        composition.validate()?;
        let binding_material = serde_json::to_string(
            &expander
                .instances
                .iter()
                .map(|record| {
                    let mut row = serde_json::json!({
                        "path": record.path,
                        "module": record.module,
                        "version": record.version,
                        "digest": record.digest,
                        "bindings": record.bindings,
                    });
                    if let Some(skill_digest) = &record.skill_digest {
                        row.as_object_mut().expect("instance row").insert(
                            "skill_digest".to_owned(),
                            Value::String(skill_digest.clone()),
                        );
                    }
                    row
                })
                .collect::<Vec<_>>(),
        )
        .expect("instance records serialize");
        let binding_digest = hex_bytes(&internal_sha2(binding_material.as_bytes()));
        Ok(ExpandedModule {
            composition,
            provenance: ExpansionProvenance {
                origins: expander.origins,
                instances: expander.instances,
            },
            binding_digest,
        })
    }
}

fn validate_graph_references(
    library: &ModuleLibrary,
    graph: &ModuleGraph,
) -> Result<(), CompositionError> {
    for node in &graph.nodes {
        let BodyNode::Instance(instance) = node else {
            continue;
        };
        let definition =
            library.resolve_pin(&instance.module, &instance.version, &instance.digest)?;
        for name in instance.bindings.keys() {
            if definition.param(name).is_none() {
                return Err(CompositionError::new(
                    "module_param_unknown",
                    format!(
                        "module {} has no parameter {name} bound by instance {}",
                        definition.ref_token(),
                        instance.id
                    ),
                ));
            }
        }
        for edge in &graph.edges {
            if edge.to == instance.id && definition.input_port(&edge.to_port).is_none() {
                return Err(CompositionError::new(
                    "module_port_unknown",
                    format!(
                        "module {} has no input port {} used by instance {}",
                        definition.ref_token(),
                        edge.to_port,
                        instance.id
                    ),
                ));
            }
            if edge.from == instance.id && definition.output_port(&edge.from_port).is_none() {
                return Err(CompositionError::new(
                    "module_port_unknown",
                    format!(
                        "module {} has no output port {} used by instance {}",
                        definition.ref_token(),
                        edge.from_port,
                        instance.id
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// One active graph expansion frame. Frames let a deeply nested module body
/// resolve a dropped boundary input transitively, walking parent edges until
/// it reaches an actually emitted producer node.
struct Frame<'a> {
    /// The graph being expanded in this frame.
    graph: &'a ModuleGraph,
    /// Id prefix active in this frame.
    prefix: String,
    /// Enclosing module instance id, or `None` for the top workflow frame.
    instance_id: Option<String>,
    /// Dropped boundary input node id → module input/param port name.
    dropped_input_ports: BTreeMap<String, String>,
    /// Boundary input node ids that were dropped because the parent wires them.
    dropped_input_nodes: BTreeSet<String>,
}

struct Expander<'a> {
    library: &'a ModuleLibrary,
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    origins: Vec<OriginRecord>,
    instances: Vec<InstanceRecord>,
    frames: Vec<Frame<'a>>,
    node_budget: usize,
    instance_budget: usize,
}

#[allow(clippy::too_many_arguments)]
impl<'a> Expander<'a> {
    fn expand_graph(
        &mut self,
        graph: &'a ModuleGraph,
        prefix: &str,
        ancestry: &mut Vec<(String, String)>,
        instance_path: &[String],
        origin_module: Option<&str>,
        instance_id: Option<String>,
        wired_ports: &BTreeSet<String>,
        param_values: &BTreeMap<String, String>,
    ) -> Result<String, CompositionError> {
        if ancestry.len() > MAX_MODULE_EXPANSION_DEPTH {
            return Err(CompositionError::new(
                "module_expansion_too_deep",
                format!("module nesting exceeds {MAX_MODULE_EXPANSION_DEPTH}"),
            ));
        }
        let frame = Frame {
            graph,
            prefix: prefix.to_owned(),
            instance_id,
            dropped_input_ports: BTreeMap::new(),
            dropped_input_nodes: BTreeSet::new(),
        };
        self.frames.push(frame);
        let result = self.expand_graph_inner(
            graph,
            prefix,
            ancestry,
            instance_path,
            origin_module,
            wired_ports,
            param_values,
        );
        self.frames.pop();
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_graph_inner(
        &mut self,
        graph: &ModuleGraph,
        prefix: &str,
        ancestry: &mut Vec<(String, String)>,
        instance_path: &[String],
        origin_module: Option<&str>,
        wired_ports: &BTreeSet<String>,
        param_values: &BTreeMap<String, String>,
    ) -> Result<String, CompositionError> {
        let mut local_index: BTreeMap<&str, &BodyNode> = BTreeMap::new();
        for node in &graph.nodes {
            let id = node.local_id();
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                return Err(CompositionError::new(
                    "module_node_id_rejected",
                    format!("node id {id:?} must be a non-empty ascii token without underscores"),
                ));
            }
            if local_index.insert(id, node).is_some() {
                return Err(CompositionError::new(
                    "duplicate_node",
                    format!("node id {id:?} is duplicated inside a module graph"),
                ));
            }
        }
        if !local_index.contains_key(graph.root.as_str()) {
            return Err(CompositionError::new(
                "missing_root",
                format!("root {:?} is not a node", graph.root),
            ));
        }
        if let Some(BodyNode::Native(node)) = local_index.get(graph.root.as_str()) {
            if matches!(node.kind, NodeKind::Input { .. } | NodeKind::Output { .. }) {
                return Err(CompositionError::new(
                    "input_root",
                    "an input or output cannot be the control root",
                ));
            }
        }

        // Pass 1: resolve local ids to flattened ids, recursing into instances.
        // Native nodes are collected locally so their control children can be
        // rewritten through the resolution map (an instance child resolves to
        // the flattened body root, not to a prefixed instance id).
        let mut resolved: BTreeMap<String, String> = BTreeMap::new();
        let mut dropped_input_ports: BTreeMap<String, String> = BTreeMap::new();
        let mut dropped_input_nodes: BTreeSet<String> = BTreeSet::new();
        let mut dropped_output_nodes: BTreeSet<String> = BTreeSet::new();
        let mut emitted_nodes: Vec<Node> = Vec::new();
        let mut emitted_origins: Vec<OriginRecord> = Vec::new();
        let is_body = origin_module.is_some();
        for node in &graph.nodes {
            match node {
                BodyNode::Native(native) => {
                    let flat_id = format!("{prefix}{}", native.id);
                    if let NodeKind::Input {
                        name, value_type, ..
                    } = &native.kind
                    {
                        if is_body {
                            if param_values.contains_key(name) {
                                let encoded = param_values.get(name).cloned();
                                self.emit_input(
                                    &mut emitted_nodes,
                                    &mut emitted_origins,
                                    &flat_id,
                                    value_type,
                                    encoded,
                                    instance_path,
                                    origin_module,
                                    &native.id,
                                )?;
                            } else if wired_ports.contains(name) {
                                dropped_input_nodes.insert(native.id.clone());
                                dropped_input_ports.insert(native.id.clone(), name.clone());
                                // Publish immediately: a nested instance's own
                                // pass 2 runs before this frame's pass 1.5.
                                if let Some(frame) = self.frames.last_mut() {
                                    frame.dropped_input_nodes.insert(native.id.clone());
                                    frame
                                        .dropped_input_ports
                                        .insert(native.id.clone(), name.clone());
                                }
                            } else {
                                let default_value = self.module_default(ancestry, name)?.cloned();
                                self.emit_input(
                                    &mut emitted_nodes,
                                    &mut emitted_origins,
                                    &flat_id,
                                    value_type,
                                    default_value,
                                    instance_path,
                                    origin_module,
                                    &native.id,
                                )?;
                            }
                        } else {
                            self.emit_node(
                                &mut emitted_nodes,
                                &mut emitted_origins,
                                native,
                                flat_id.clone(),
                                instance_path,
                                origin_module,
                                &native.id,
                            )?;
                        }
                    } else if let NodeKind::Output { .. } = &native.kind {
                        if is_body {
                            dropped_output_nodes.insert(native.id.clone());
                        } else {
                            self.emit_node(
                                &mut emitted_nodes,
                                &mut emitted_origins,
                                native,
                                flat_id.clone(),
                                instance_path,
                                origin_module,
                                &native.id,
                            )?;
                        }
                    } else {
                        self.emit_node(
                            &mut emitted_nodes,
                            &mut emitted_origins,
                            native,
                            flat_id.clone(),
                            instance_path,
                            origin_module,
                            &native.id,
                        )?;
                    }
                    resolved.insert(native.id.clone(), flat_id);
                }
                BodyNode::Instance(instance) => {
                    let flat_root =
                        self.expand_instance(graph, instance, prefix, ancestry, instance_path)?;
                    resolved.insert(instance.id.clone(), flat_root);
                }
            }
        }

        // Pass 1.5: rewrite control children through the resolution map.
        for emitted in &mut emitted_nodes {
            rewrite_resolved_controls(emitted, &resolved)?;
        }
        self.nodes.append(&mut emitted_nodes);
        self.origins.append(&mut emitted_origins);

        // Pass 2: emit data edges with boundary rewiring.
        for edge in &graph.edges {
            let from_node = local_index.get(edge.from.as_str()).copied();
            let to_node = local_index.get(edge.to.as_str()).copied();
            let (Some(_), Some(_)) = (from_node, to_node) else {
                return Err(CompositionError::new(
                    "bad_edge",
                    format!(
                        "edge {} -> {} references a missing node",
                        edge.from, edge.to
                    ),
                ));
            };

            if matches!(to_node, Some(BodyNode::Instance(_))) {
                // Incoming boundary edge: consumed by the recursive expansion.
                continue;
            }
            if dropped_output_nodes.contains(&edge.to) {
                // Feeds a module output: the parent emits the outgoing edge.
                continue;
            }
            if matches!(from_node, Some(BodyNode::Instance(_))) {
                let (producer, producer_port) =
                    self.resolve_output(graph, prefix, &edge.from, &edge.from_port)?;
                let target = resolved
                    .get(&edge.to)
                    .cloned()
                    .ok_or_else(|| CompositionError::new("missing_node", edge.to.clone()))?;
                self.edges.push(Edge {
                    from: producer,
                    from_port: producer_port,
                    to: target,
                    to_port: edge.to_port.clone(),
                });
                continue;
            }
            if dropped_input_nodes.contains(&edge.from) {
                let Some(port_name) = dropped_input_ports.get(&edge.from).cloned() else {
                    return Err(CompositionError::new(
                        "module_input_unwired",
                        format!("module boundary node {} has no port", edge.from),
                    ));
                };
                // Resolve the ultimate emitted producer, crossing any dropped
                // boundary inputs in enclosing module frames.
                let (producer, producer_port) = self.resolve_boundary(&port_name)?;
                let target = resolved
                    .get(&edge.to)
                    .cloned()
                    .ok_or_else(|| CompositionError::new("missing_node", edge.to.clone()))?;
                self.edges.push(Edge {
                    from: producer,
                    from_port: producer_port,
                    to: target,
                    to_port: edge.to_port.clone(),
                });
                continue;
            }

            let from = resolved
                .get(&edge.from)
                .cloned()
                .ok_or_else(|| CompositionError::new("missing_node", edge.from.clone()))?;
            let to = resolved
                .get(&edge.to)
                .cloned()
                .ok_or_else(|| CompositionError::new("missing_node", edge.to.clone()))?;
            self.edges.push(Edge {
                from,
                from_port: edge.from_port.clone(),
                to,
                to_port: edge.to_port.clone(),
            });
        }

        resolved
            .get(&graph.root)
            .cloned()
            .ok_or_else(|| CompositionError::new("missing_root", "expanded root disappeared"))
    }

    fn emit_input(
        &mut self,
        emitted_nodes: &mut Vec<Node>,
        emitted_origins: &mut Vec<OriginRecord>,
        flat_id: &str,
        value_type: &str,
        default_value: Option<String>,
        instance_path: &[String],
        origin_module: Option<&str>,
        origin_node: &str,
    ) -> Result<(), CompositionError> {
        if let Some(default) = &default_value {
            validate_encoded(value_type, default)
                .map_err(|error| CompositionError::new("module_param_type_mismatch", error))?;
        }
        let node = Node {
            id: flat_id.to_owned(),
            kind: NodeKind::Input {
                name: flat_id.to_owned(),
                value_type: value_type.to_owned(),
                default_value,
            },
        };
        self.emit_node(
            emitted_nodes,
            emitted_origins,
            &node,
            flat_id.to_owned(),
            instance_path,
            origin_module,
            origin_node,
        )
    }

    fn emit_node(
        &mut self,
        emitted_nodes: &mut Vec<Node>,
        emitted_origins: &mut Vec<OriginRecord>,
        node: &Node,
        flat_id: String,
        instance_path: &[String],
        origin_module: Option<&str>,
        origin_node: &str,
    ) -> Result<(), CompositionError> {
        if self.node_budget == 0 {
            return Err(CompositionError::new(
                "module_expansion_too_large",
                format!("flattened graph exceeds {MAX_FLATTENED_NODES} nodes"),
            ));
        }
        self.node_budget -= 1;
        emitted_origins.push(OriginRecord {
            flattened_node: flat_id.clone(),
            instance_path: instance_path.to_vec(),
            origin_module: origin_module.map(str::to_owned),
            origin_node: origin_node.to_owned(),
        });
        let mut cloned = node.clone();
        cloned.id = flat_id;
        emitted_nodes.push(cloned);
        Ok(())
    }

    fn module_default(
        &self,
        ancestry: &[(String, String)],
        name: &str,
    ) -> Result<Option<&String>, CompositionError> {
        let Some((module_id, version)) = ancestry.last() else {
            return Ok(None);
        };
        let definition = self.library.get(module_id, version).ok_or_else(|| {
            CompositionError::new("module_unknown", format!("module {module_id} vanished"))
        })?;
        let Some(port) = definition.input_port(name) else {
            return Err(CompositionError::new(
                "module_boundary_unknown",
                format!("module {module_id} declares no input {name}"),
            ));
        };
        if port.required && port.default.is_none() {
            return Err(CompositionError::new(
                "module_input_unwired",
                format!("module {module_id} required input {name} is not wired"),
            ));
        }
        Ok(port.default.as_ref())
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_instance(
        &mut self,
        parent_graph: &ModuleGraph,
        instance: &ModuleInstance,
        parent_prefix: &str,
        ancestry: &mut Vec<(String, String)>,
        parent_instance_path: &[String],
    ) -> Result<String, CompositionError> {
        if self.instance_budget == 0 {
            return Err(CompositionError::new(
                "module_expansion_too_large",
                format!("module instances exceed {MAX_MODULE_INSTANCES}"),
            ));
        }
        // Structural recursion is rejected before digest pin resolution so a
        // self-referential (necessarily unpinnable) module still reports the
        // real cause.
        if ancestry.iter().any(|(id, _)| id == &instance.module) {
            return Err(CompositionError::new(
                "module_recursion_rejected",
                format!(
                    "module {} references itself through instance {}",
                    instance.module, instance.id
                ),
            ));
        }
        let definition =
            self.library
                .resolve_pin(&instance.module, &instance.version, &instance.digest)?;
        self.instance_budget -= 1;
        let ordinal = u32::try_from(self.instances.len() + 1).unwrap_or(u32::MAX);
        let mut path = parent_instance_path.to_vec();
        path.push(instance.id.clone());

        let mut wired_ports = BTreeSet::new();
        for edge in &parent_graph.edges {
            if edge.to != instance.id {
                continue;
            }
            if !wired_ports.insert(edge.to_port.clone()) {
                return Err(CompositionError::new(
                    "duplicate_input",
                    format!(
                        "instance {} port {} has two producers",
                        instance.id, edge.to_port
                    ),
                ));
            }
            let port = definition.input_port(&edge.to_port).ok_or_else(|| {
                CompositionError::new(
                    "module_port_unknown",
                    format!(
                        "module {} has no input port {}",
                        definition.ref_token(),
                        edge.to_port
                    ),
                )
            })?;
            let producer_node = parent_graph
                .nodes
                .iter()
                .find(|node| node.local_id() == edge.from)
                .ok_or_else(|| CompositionError::new("bad_edge", edge.from.clone()))?;
            let producer_type = self.authoring_port_type(producer_node, &edge.from_port, true)?;
            reject_type_mismatch(
                &producer_type,
                &port.value_type,
                &format!("{}.{}", edge.from, edge.from_port),
                &format!("{}.{}", instance.id, edge.to_port),
            )?;
            wired_ports.insert(edge.to_port.clone());
        }
        for port in &definition.inputs {
            if port.required && port.default.is_none() && !wired_ports.contains(&port.name) {
                return Err(CompositionError::new(
                    "module_input_unwired",
                    format!(
                        "instance {} does not wire required input {}",
                        instance.id, port.name
                    ),
                ));
            }
        }

        let mut param_values = BTreeMap::new();
        for param in &definition.params {
            let encoded = match instance.bindings.get(&param.name) {
                Some(value) => {
                    validate_encoded(&param.value_type, value).map_err(|error| {
                        CompositionError::new("module_param_type_mismatch", error)
                    })?;
                    value.clone()
                }
                None => param.default.clone().ok_or_else(|| {
                    CompositionError::new(
                        "module_param_unbound",
                        format!(
                            "instance {} leaves parameter {} without a binding or default",
                            instance.id, param.name
                        ),
                    )
                })?,
            };
            param_values.insert(param.name.clone(), encoded);
        }
        for name in instance.bindings.keys() {
            if definition.param(name).is_none() {
                return Err(CompositionError::new(
                    "module_param_unknown",
                    format!("module {} has no parameter {name}", definition.ref_token()),
                ));
            }
        }

        let body_prefix = format!("{parent_prefix}{}{INSTANCE_SEP}", instance.id);
        self.instances.push(InstanceRecord {
            instance_id: instance.id.clone(),
            path: path.clone(),
            module: definition.id.clone(),
            version: definition.version.clone(),
            digest: definition.digest_hex(),
            skill_digest: instance.skill_digest.clone(),
            ordinal,
            bindings: param_values.clone(),
        });
        ancestry.push((definition.id.clone(), definition.version.clone()));
        let body_root = self.expand_graph(
            &definition.body,
            &body_prefix,
            ancestry,
            &path,
            Some(&definition.ref_token()),
            Some(instance.id.clone()),
            &wired_ports,
            &param_values,
        )?;
        ancestry.pop();
        Ok(body_root)
    }

    /// Resolves a graph-local output reference to its ultimate flattened
    /// producer. Native producers prefix directly; an instance producer
    /// follows the referenced module's declared output port through its body,
    /// recursing across nested module boundaries.
    fn resolve_output(
        &self,
        graph: &ModuleGraph,
        prefix: &str,
        local: &str,
        port: &str,
    ) -> Result<(String, String), CompositionError> {
        let node = graph
            .nodes
            .iter()
            .find(|node| node.local_id() == local)
            .ok_or_else(|| CompositionError::new("missing_node", local.to_owned()))?;
        match node {
            BodyNode::Native(_) => Ok((format!("{prefix}{local}"), port.to_owned())),
            BodyNode::Instance(instance) => {
                let definition = self.library.resolve_pin(
                    &instance.module,
                    &instance.version,
                    &instance.digest,
                )?;
                definition.output_port(port).ok_or_else(|| {
                    CompositionError::new(
                        "module_port_unknown",
                        format!("module {} has no output {port}", definition.ref_token()),
                    )
                })?;
                let output_node_id = definition
                    .body
                    .nodes
                    .iter()
                    .find_map(|node| match node {
                        BodyNode::Native(node) => match &node.kind {
                            NodeKind::Output { name } if name == port => Some(node.id.clone()),
                            _ => None,
                        },
                        BodyNode::Instance(_) => None,
                    })
                    .ok_or_else(|| {
                        CompositionError::new(
                            "output_unwired",
                            format!(
                                "module {} output {port} has no body node",
                                definition.ref_token()
                            ),
                        )
                    })?;
                let edge = definition
                    .body
                    .edges
                    .iter()
                    .find(|edge| edge.to == output_node_id && edge.to_port == "in")
                    .ok_or_else(|| {
                        CompositionError::new(
                            "output_unwired",
                            format!("module {} output {port} has no producer", definition.id),
                        )
                    })?;
                let body_prefix = format!("{prefix}{}{INSTANCE_SEP}", instance.id);
                self.resolve_output(&definition.body, &body_prefix, &edge.from, &edge.from_port)
            }
        }
    }

    /// Resolves a dropped boundary input of the current frame to its
    /// ultimate flattened producer, following parent boundary edges across
    /// dropped input nodes in enclosing module frames.
    fn resolve_boundary(&self, first_port: &str) -> Result<(String, String), CompositionError> {
        let mut depth =
            self.frames.len().checked_sub(1).ok_or_else(|| {
                CompositionError::new("module_input_unwired", first_port.to_owned())
            })?;
        let mut port = first_port.to_owned();
        loop {
            let Some(instance_id) = self.frames[depth].instance_id.clone() else {
                return Err(CompositionError::new(
                    "module_input_unwired",
                    format!("top-level frame has no boundary producer for {port}"),
                ));
            };
            if depth == 0 {
                return Err(CompositionError::new(
                    "module_input_unwired",
                    format!("module input {port} has no parent edge"),
                ));
            }
            let parent = &self.frames[depth - 1];
            let edge = parent
                .graph
                .edges
                .iter()
                .find(|edge| edge.to == instance_id && edge.to_port == port)
                .ok_or_else(|| {
                    CompositionError::new(
                        "module_input_unwired",
                        format!("no parent edge for instance {instance_id} port {port}"),
                    )
                })?;
            if parent.dropped_input_nodes.contains(&edge.from) {
                let next_port = parent
                    .dropped_input_ports
                    .get(&edge.from)
                    .cloned()
                    .ok_or_else(|| {
                        CompositionError::new(
                            "module_input_unwired",
                            format!("boundary node {} has no port", edge.from),
                        )
                    })?;
                port = next_port;
                depth -= 1;
                continue;
            }
            return self.resolve_output(parent.graph, &parent.prefix, &edge.from, &edge.from_port);
        }
    }

    fn authoring_port_type(
        &self,
        node: &BodyNode,
        port: &str,
        outbound: bool,
    ) -> Result<String, CompositionError> {
        match node {
            BodyNode::Native(native) => {
                if let NodeKind::Input { value_type, .. } = &native.kind {
                    if outbound && port == "out" {
                        return Ok(value_type.clone());
                    }
                }
                let direction = if outbound {
                    crate::catalog::Direction::Out
                } else {
                    crate::catalog::Direction::In
                };
                catalog_port_type(native, port, direction)
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        CompositionError::new(
                            "bad_port",
                            format!("node {} has no port {port}", native.id),
                        )
                    })
            }
            BodyNode::Instance(instance) => {
                let definition = self.library.resolve_pin(
                    &instance.module,
                    &instance.version,
                    &instance.digest,
                )?;
                if outbound {
                    definition
                        .output_port(port)
                        .map(|p| p.value_type.clone())
                        .ok_or_else(|| {
                            CompositionError::new(
                                "module_port_unknown",
                                format!("module {} has no output {port}", definition.ref_token()),
                            )
                        })
                } else {
                    definition
                        .input_port(port)
                        .map(|p| p.value_type.clone())
                        .ok_or_else(|| {
                            CompositionError::new(
                                "module_port_unknown",
                                format!("module {} has no input {port}", definition.ref_token()),
                            )
                        })
                }
            }
        }
    }
}

/// Splices Sequence nodes nested directly inside another Sequence into the
/// parent's child list, to a fixpoint. Only Sequence-in-Sequence nesting is
/// flattened; a Sequence used as a branch case, loop body or retry child keeps
/// its identity. The removed sequence ids are returned in `spliced`.
fn flatten_nested_sequences(nodes: &mut [Node], spliced: &mut BTreeSet<String>) {
    let mut changed = true;
    while changed {
        changed = false;
        for index in 0..nodes.len() {
            let parent_id = nodes[index].id.clone();
            let NodeKind::Sequence { children } = &nodes[index].kind else {
                continue;
            };
            let mut rewritten = Vec::with_capacity(children.len());
            for child in children.clone() {
                let inner = nodes
                    .iter()
                    .find(|node| node.id == child)
                    .and_then(|node| match &node.kind {
                        NodeKind::Sequence { children } => Some(children.clone()),
                        _ => None,
                    });
                if let Some(inner) = inner {
                    spliced.insert(child);
                    rewritten.extend(inner);
                    changed = true;
                } else {
                    rewritten.push(child);
                }
            }
            if let NodeKind::Sequence { children } = &mut nodes
                .iter_mut()
                .find(|node| node.id == parent_id)
                .expect("parent")
                .kind
            {
                *children = rewritten;
            }
        }
    }
}

/// Rewrites the local control children of one emitted node through the
/// graph-local resolution map (native node → prefixed id, instance → body root).
fn rewrite_resolved_controls(
    node: &mut Node,
    resolved: &BTreeMap<String, String>,
) -> Result<(), CompositionError> {
    fn resolve(
        resolved: &BTreeMap<String, String>,
        local: &str,
    ) -> Result<String, CompositionError> {
        resolved.get(local).cloned().ok_or_else(|| {
            CompositionError::new("missing_child", format!("child {local} vanished"))
        })
    }
    match &mut node.kind {
        NodeKind::Sequence { children } => {
            for child in children.iter_mut() {
                *child = resolve(resolved, child)?;
            }
        }
        NodeKind::Branch { cases, .. } => {
            for case in cases.iter_mut() {
                case.child = resolve(resolved, &case.child)?;
            }
        }
        NodeKind::Retry { child }
        | NodeKind::Loop { body: child, .. }
        | NodeKind::BoundedWhile { body: child, .. } => {
            *child = resolve(resolved, child)?;
        }
        NodeKind::Handle { child, handler, .. } => {
            *child = resolve(resolved, child)?;
            *handler = resolve(resolved, handler)?;
        }
        NodeKind::Parallel { branches } => {
            for branch in branches.iter_mut() {
                *branch = resolve(resolved, branch)?;
            }
        }
        NodeKind::Input { .. }
        | NodeKind::Agent { .. }
        | NodeKind::Tool { .. }
        | NodeKind::Output { .. } => {}
    }
    Ok(())
}

fn validate_encoded(value_type: &str, encoded: &str) -> Result<(), String> {
    match value_type {
        "string" | "list" => Ok(()),
        "int64" => encoded
            .parse::<i64>()
            .map(|_| ())
            .map_err(|_| format!("value {encoded:?} is not a valid int64")),
        "bool" => match encoded {
            "true" | "false" => Ok(()),
            _ => Err(format!("value {encoded:?} is not true|false")),
        },
        other => Err(format!("unsupported value type {other}")),
    }
}

fn safe_file_token(token: &str) -> bool {
    !token.is_empty()
        && token != "."
        && token != ".."
        && !token.contains(['/', '\\'])
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
}

fn safe_token(token: &str) -> bool {
    !token.is_empty() && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn validate_definition(definition: &ModuleDefinition) -> Result<(), CompositionError> {
    if !safe_token(&definition.id) {
        return Err(CompositionError::new(
            "module_id_rejected",
            "module id must be an ascii alphanumeric/dash token",
        ));
    }
    if definition.version.is_empty() || definition.version == "latest" {
        return Err(CompositionError::new(
            "module_version_rejected",
            "module version must be an exact non-latest token",
        ));
    }
    let mut boundary_names = BTreeSet::new();
    for port in &definition.inputs {
        if !safe_token(&port.name) || !boundary_names.insert(port.name.clone()) {
            return Err(CompositionError::new(
                "module_port_rejected",
                format!("duplicate or invalid input port {}", port.name),
            ));
        }
        if !VALUE_TYPES.contains(&port.value_type.as_str()) {
            return Err(CompositionError::new(
                "module_port_rejected",
                format!(
                    "input {} has unsupported type {}",
                    port.name, port.value_type
                ),
            ));
        }
        if let Some(default) = &port.default {
            validate_encoded(&port.value_type, default)
                .map_err(|error| CompositionError::new("module_port_rejected", error))?;
        }
    }
    for port in &definition.outputs {
        if !safe_token(&port.name) || !boundary_names.insert(port.name.clone()) {
            return Err(CompositionError::new(
                "module_port_rejected",
                format!("duplicate or invalid output port {}", port.name),
            ));
        }
        if !VALUE_TYPES.contains(&port.value_type.as_str()) {
            return Err(CompositionError::new(
                "module_port_rejected",
                format!(
                    "output {} has unsupported type {}",
                    port.name, port.value_type
                ),
            ));
        }
    }
    for param in &definition.params {
        if !safe_token(&param.name) || !boundary_names.insert(param.name.clone()) {
            return Err(CompositionError::new(
                "module_param_rejected",
                format!("duplicate or invalid parameter {}", param.name),
            ));
        }
        if !matches!(param.value_type.as_str(), "string" | "int64" | "bool") {
            return Err(CompositionError::new(
                "module_param_rejected",
                format!("param {} type must be string, int64 or bool", param.name),
            ));
        }
        if let Some(default) = &param.default {
            validate_encoded(&param.value_type, default)
                .map_err(|error| CompositionError::new("module_param_rejected", error))?;
        }
    }
    validate_body(definition)?;
    validate_capabilities(definition)?;
    Ok(())
}

fn validate_body(definition: &ModuleDefinition) -> Result<(), CompositionError> {
    let body = &definition.body;
    if body.root.is_empty() {
        return Err(CompositionError::new(
            "missing_root",
            "module body needs a control root",
        ));
    }
    let mut index: BTreeMap<&str, &BodyNode> = BTreeMap::new();
    for node in &body.nodes {
        let id = node.local_id();
        if !safe_token(id) || index.insert(id, node).is_some() {
            return Err(CompositionError::new(
                "module_node_id_rejected",
                format!("module body node id {id:?} is missing, duplicated or unsafe"),
            ));
        }
    }
    if !index.contains_key(body.root.as_str()) {
        return Err(CompositionError::new(
            "missing_root",
            format!(
                "module {} root {} is not a body node",
                definition.id, body.root
            ),
        ));
    }
    let mut input_names = BTreeSet::new();
    let mut output_names = BTreeSet::new();
    for node in &body.nodes {
        let BodyNode::Native(native) = node else {
            continue;
        };
        match &native.kind {
            NodeKind::Input {
                name, value_type, ..
            } => {
                input_names.insert(name.clone());
                if let Some(port) = definition.input_port(name) {
                    if port.value_type != *value_type {
                        return Err(CompositionError::new(
                            "module_boundary_type_mismatch",
                            format!(
                                "input {name} body node is {value_type} but declared {}",
                                port.value_type
                            ),
                        ));
                    }
                } else if let Some(param) = definition.param(name) {
                    if param.value_type != *value_type {
                        return Err(CompositionError::new(
                            "module_boundary_type_mismatch",
                            format!(
                                "param {name} body node is {value_type} but declared {}",
                                param.value_type
                            ),
                        ));
                    }
                } else {
                    return Err(CompositionError::new(
                        "module_boundary_unknown",
                        format!("module {} declares no input or param {name}", definition.id),
                    ));
                }
            }
            NodeKind::Output { name } => {
                output_names.insert(name.clone());
                let Some(port) = definition.output_port(name) else {
                    return Err(CompositionError::new(
                        "module_boundary_unknown",
                        format!("module {} declares no output {name}", definition.id),
                    ));
                };
                let Some(edge) = body
                    .edges
                    .iter()
                    .find(|edge| edge.to == native.id && edge.to_port == "in")
                else {
                    return Err(CompositionError::new(
                        "output_unwired",
                        format!("module output {name} has no producer"),
                    ));
                };
                let producer = index
                    .get(edge.from.as_str())
                    .ok_or_else(|| CompositionError::new("bad_edge", edge.from.clone()))?;
                // Nested-instance producers are type-checked at expansion,
                // where the referenced library is available.
                if let BodyNode::Native(producer_node) = producer {
                    let producer_type = catalog_port_type(
                        producer_node,
                        &edge.from_port,
                        crate::catalog::Direction::Out,
                    )
                    .ok_or_else(|| {
                        CompositionError::new("bad_port", format!("no port {}", edge.from_port))
                    })?;
                    if producer_type != port.value_type {
                        return Err(CompositionError::new(
                            "module_boundary_type_mismatch",
                            format!(
                                "output {name} declares {} but its producer is {producer_type}",
                                port.value_type
                            ),
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    for port in &definition.inputs {
        if !input_names.contains(&port.name) {
            return Err(CompositionError::new(
                "module_boundary_missing",
                format!(
                    "module {} input {} has no body boundary node",
                    definition.id, port.name
                ),
            ));
        }
    }
    for param in &definition.params {
        if !input_names.contains(&param.name) {
            return Err(CompositionError::new(
                "module_boundary_missing",
                format!(
                    "module {} param {} has no body boundary node",
                    definition.id, param.name
                ),
            ));
        }
    }
    for port in &definition.outputs {
        if !output_names.contains(&port.name) {
            return Err(CompositionError::new(
                "module_boundary_missing",
                format!(
                    "module {} output {} has no body boundary node",
                    definition.id, port.name
                ),
            ));
        }
    }
    Ok(())
}

fn validate_capabilities(definition: &ModuleDefinition) -> Result<(), CompositionError> {
    // A capability is declared once and covers any number of invocations
    // (harness rounds reuse the same simulator component).
    let declared: BTreeSet<&str> = definition.capabilities.iter().map(String::as_str).collect();
    for node in &definition.body.nodes {
        if let BodyNode::Native(native) = node {
            if let Some(component) = component_of(&native.kind) {
                if !declared.contains(component) {
                    return Err(CompositionError::new(
                        "module_capability_undeclared",
                        format!(
                            "module {} invokes component {component} without declaring it in capabilities",
                            definition.id
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn component_of(kind: &NodeKind) -> Option<&str> {
    match kind {
        NodeKind::Agent { component } | NodeKind::Tool { component } => Some(component),
        _ => None,
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[usize::from(byte >> 4)] as char);
        encoded.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    encoded
}

// ---------------------------------------------------------------------------
// JSON (de)serialization. Field order is fixed so the content digest is stable.
// ---------------------------------------------------------------------------

fn canonical_module_value(definition: &ModuleDefinition) -> Value {
    serde_json::json!({
        "format": MODULE_FORMAT,
        "format_version": MODULE_FORMAT_VERSION,
        "id": definition.id,
        "version": definition.version,
        "inputs": definition.inputs.iter().map(port_value).collect::<Vec<_>>(),
        "outputs": definition.outputs.iter().map(port_value).collect::<Vec<_>>(),
        "params": definition.params.iter().map(|param| serde_json::json!({
            "name": param.name,
            "value_type": param.value_type,
            "default": param.default,
        })).collect::<Vec<_>>(),
        "capabilities": definition.capabilities,
        "body": graph_value(&definition.body),
    })
}

fn port_value(port: &ModulePort) -> Value {
    serde_json::json!({
        "name": port.name,
        "value_type": port.value_type,
        "required": port.required,
        "default": port.default,
    })
}

fn graph_value(graph: &ModuleGraph) -> Value {
    serde_json::json!({
        "root": graph.root,
        "nodes": graph.nodes.iter().map(body_node_value).collect::<Vec<_>>(),
        "edges": graph.edges.iter().map(|edge| serde_json::json!({
            "from": edge.from,
            "from_port": edge.from_port,
            "to": edge.to,
            "to_port": edge.to_port,
        })).collect::<Vec<_>>(),
    })
}

fn body_node_value(node: &BodyNode) -> Value {
    match node {
        BodyNode::Native(native) => crate::document::export_authoring_node(native),
        BodyNode::Instance(instance) => {
            let mut row = serde_json::json!({
                "id": instance.id,
                "kind": "module",
                "module": instance.module,
                "version": instance.version,
                "digest": instance.digest,
                "bindings": instance.bindings,
            });
            if let Some(skill_digest) = &instance.skill_digest {
                row.as_object_mut().expect("instance row").insert(
                    "skill_digest".to_owned(),
                    Value::String(skill_digest.clone()),
                );
            }
            row
        }
    }
}

/// Serializes one definition as stable JSON text.
#[must_use]
pub fn module_to_json(definition: &ModuleDefinition) -> String {
    definition.canonical_json()
}

/// Parses one module JSON text.
///
/// # Errors
/// Any format, version or shape violation.
pub fn parse_module(text: &str) -> Result<ModuleDefinition, CompositionError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| CompositionError::new("module_json_rejected", error.to_string()))?;
    let object = object(&value, "module")?;
    let format = required_str(object, "format")?;
    if format != MODULE_FORMAT {
        return Err(CompositionError::new(
            "module_format_rejected",
            format!("format {format} is not {MODULE_FORMAT}"),
        ));
    }
    if required_u64(object, "format_version")? != MODULE_FORMAT_VERSION {
        return Err(CompositionError::new(
            "module_format_rejected",
            format!("format_version must be {MODULE_FORMAT_VERSION}"),
        ));
    }
    let body = parse_graph(required_value(object, "body")?)?;
    Ok(ModuleDefinition {
        id: required_str(object, "id")?,
        version: required_str(object, "version")?,
        inputs: parse_ports(required_value(object, "inputs")?)?,
        outputs: parse_ports(required_value(object, "outputs")?)?,
        params: parse_params(required_value(object, "params")?)?,
        capabilities: match object.get("capabilities") {
            Some(Value::Array(rows)) => rows
                .iter()
                .map(|row| {
                    row.as_str().map(str::to_owned).ok_or_else(|| {
                        CompositionError::new(
                            "workflow_field_rejected",
                            "capabilities must be strings",
                        )
                    })
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => {
                return Err(CompositionError::new(
                    "workflow_field_rejected",
                    "capabilities must be an array",
                ));
            }
            None => Vec::new(),
        },
        body,
    })
}

/// Parses an authoring graph (used by the workflow document too).
///
/// # Errors
/// Shape and node-kind violations.
pub fn parse_graph(value: &Value) -> Result<ModuleGraph, CompositionError> {
    let object = object(value, "graph")?;
    let nodes = required_array(object, "nodes")?
        .iter()
        .map(parse_body_node)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ModuleGraph {
        root: required_str(object, "root")?,
        nodes,
        edges: required_array(object, "edges")?
            .iter()
            .map(parse_edge_value)
            .collect::<Result<Vec<_>, _>>()?,
    })
}

/// Stable JSON for one authoring graph (workflow document export).
#[must_use]
pub(crate) fn graph_to_value(graph: &ModuleGraph) -> Value {
    graph_value(graph)
}

fn parse_body_node(value: &Value) -> Result<BodyNode, CompositionError> {
    let object = object(value, "node")?;
    let kind = required_str(object, "kind")?;
    let id = required_str(object, "id")?;
    if kind == "module" {
        let mut bindings = BTreeMap::new();
        if let Some(row) = object.get("bindings") {
            let map = row.as_object().ok_or_else(|| {
                CompositionError::new("workflow_field_rejected", "bindings must be an object")
            })?;
            for (key, value) in map {
                let encoded = value.as_str().ok_or_else(|| {
                    CompositionError::new(
                        "workflow_field_rejected",
                        "binding values must be strings",
                    )
                })?;
                bindings.insert(key.clone(), encoded.to_owned());
            }
        }
        return Ok(BodyNode::Instance(ModuleInstance {
            id,
            module: required_str(object, "module")?,
            version: required_str(object, "version")?,
            digest: required_str(object, "digest")?,
            skill_digest: optional_string_field(object, "skill_digest")?,
            bindings,
        }));
    }
    let node = crate::document::parse_native_node(value)?;
    Ok(BodyNode::Native(node))
}

fn parse_edge_value(value: &Value) -> Result<Edge, CompositionError> {
    let object = object(value, "edge")?;
    Ok(Edge {
        from: required_str(object, "from")?,
        from_port: required_str(object, "from_port")?,
        to: required_str(object, "to")?,
        to_port: required_str(object, "to_port")?,
    })
}

fn optional_string_field(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, CompositionError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_str().map(str::to_owned).map(Some).ok_or_else(|| {
            CompositionError::new(
                "workflow_field_rejected",
                format!("field {key} must be a string or null"),
            )
        }),
    }
}

fn parse_ports(value: &Value) -> Result<Vec<ModulePort>, CompositionError> {
    let rows = array(value, "ports")?;
    rows.iter()
        .map(|row| {
            let object = object(row, "port")?;
            Ok(ModulePort {
                name: required_str(object, "name")?,
                value_type: required_str(object, "value_type")?,
                required: object
                    .get("required")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                default: optional_string_field(object, "default")?,
            })
        })
        .collect()
}

fn parse_params(value: &Value) -> Result<Vec<ModuleParam>, CompositionError> {
    let rows = array(value, "params")?;
    rows.iter()
        .map(|row| {
            let object = object(row, "param")?;
            Ok(ModuleParam {
                name: required_str(object, "name")?,
                value_type: required_str(object, "value_type")?,
                default: optional_string_field(object, "default")?,
            })
        })
        .collect()
}

pub(crate) fn object<'a>(
    value: &'a Value,
    what: &str,
) -> Result<&'a Map<String, Value>, CompositionError> {
    value.as_object().ok_or_else(|| {
        CompositionError::new(
            "workflow_shape_rejected",
            format!("{what} must be an object"),
        )
    })
}

pub(crate) fn required_value<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a Value, CompositionError> {
    object.get(key).ok_or_else(|| {
        CompositionError::new("workflow_field_missing", format!("missing field {key}"))
    })
}

pub(crate) fn required_str(
    object: &Map<String, Value>,
    key: &str,
) -> Result<String, CompositionError> {
    required_value(object, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| {
            CompositionError::new(
                "workflow_field_rejected",
                format!("field {key} must be a string"),
            )
        })
}

pub(crate) fn required_u64(
    object: &Map<String, Value>,
    key: &str,
) -> Result<u64, CompositionError> {
    required_value(object, key)?.as_u64().ok_or_else(|| {
        CompositionError::new(
            "workflow_field_rejected",
            format!("field {key} must be an unsigned integer"),
        )
    })
}

pub(crate) fn required_array<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a [Value], CompositionError> {
    array(required_value(object, key)?, key)
}

pub(crate) fn array<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], CompositionError> {
    value.as_array().map(Vec::as_slice).ok_or_else(|| {
        CompositionError::new(
            "workflow_field_rejected",
            format!("field {key} must be an array"),
        )
    })
}
