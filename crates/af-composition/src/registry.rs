//! Unified local component registry (INTERNAL / NON-WIRE).
//!
//! The registry makes the five component identities explicit and separable:
//!
//! 1. **definition** — a component id with an exact version;
//! 2. **implementation** — the deterministic simulator behavior behind it,
//!    with its own content digest;
//! 3. **contract pin** — the experimental assembly pin the document carries;
//! 4. **configuration** — typed per-instance config validated against a
//!    declared schema;
//! 5. **execution binding** — the exact (id, version, pin, config) tuple
//!    resolved for one flattened node at admission time.
//!
//! Versions are immutable: re-registering the same `(id, version)` with a
//! different implementation is refused, so an implementation can never be
//! silently swapped under a stable name. The [`AssemblySnapshot`] binds every
//! resolved component plus a registry-wide digest into the admission; running
//! a document whose components changed after compilation fails the snapshot
//! re-check before any handler call. Like the module layer, these are plain
//! internal SHA-256 digests ([`af_durability::journal::internal_sha2`]), not
//! HashV1 domains and not production component-contract digests.

use crate::document::{SimulatedComponent, WorkflowDocument};
use crate::error::CompositionError;
use af_durability::journal::internal_sha2;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The stable component identity: id, exact version and assembly pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentIdentity {
    /// Component name referenced by composition nodes.
    pub id: String,
    /// Exact version token; `latest` is refused at document parse.
    pub version: String,
    /// Experimental assembly pin (`experimental-sim/<id>@<version>`).
    pub contract_pin: String,
}

/// The implementation behind a component, with a content digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplementationId {
    /// Admitted simulator behavior name.
    pub behavior: String,
    /// Internal digest over the behavior and its deterministic configuration.
    pub implementation_digest: String,
}

/// One typed configuration field a component accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigField {
    /// Field name.
    pub name: String,
    /// `string`, `int64`, `bool`, or `list`.
    pub value_type: String,
    /// Whether an instance must provide the field.
    pub required: bool,
}

/// Optional budget/resource declaration attached to a component.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ComponentBudget {
    /// Maximum number of selectable tools (size of the tool allowlist).
    pub max_tool_catalog: usize,
    /// Failure identities the component is allowed to report.
    pub failure_types: Vec<String>,
}

/// One registered component definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentDefinition {
    /// Stable identity triple.
    pub identity: ComponentIdentity,
    /// `agent` or `tool`.
    pub role: String,
    /// Implementation identity.
    pub implementation: ImplementationId,
    /// Declared input ports as `(name, value_type)`.
    pub inputs: Vec<(String, String)>,
    /// Declared output ports as `(name, value_type)`.
    pub outputs: Vec<(String, String)>,
    /// Accepted configuration fields.
    pub config_schema: Vec<ConfigField>,
    /// Declared capability tokens.
    pub capabilities: Vec<String>,
    /// Model/tool selection range (the admitted tool allowlist).
    pub tool_selection: Vec<String>,
    /// Budget and failure limits.
    pub budget: ComponentBudget,
}

impl ComponentDefinition {
    /// Builds a registry definition from one document simulator declaration.
    ///
    /// # Errors
    /// [`CompositionError`] when the declaration is internally inconsistent.
    pub fn from_simulator(component: &SimulatedComponent) -> Result<Self, CompositionError> {
        let identity = ComponentIdentity {
            id: component.name.clone(),
            version: component.version.clone(),
            contract_pin: component.assembly_pin.clone(),
        };
        let expected_pin = format!("experimental-sim/{}@{}", component.name, component.version);
        if component.assembly_pin != expected_pin {
            return Err(CompositionError::new(
                "component_pin_rejected",
                format!(
                    "component {} pin {} does not match {expected_pin}",
                    component.name, component.assembly_pin
                ),
            ));
        }
        let implementation_digest = behavior_digest(component);
        let (inputs, outputs) = role_ports(&component.role);
        let config_schema = vec![
            ConfigField {
                name: "prefix".to_owned(),
                value_type: "string".to_owned(),
                required: false,
            },
            ConfigField {
                name: "tool_catalog".to_owned(),
                value_type: "list".to_owned(),
                required: false,
            },
            ConfigField {
                name: "failure".to_owned(),
                value_type: "string".to_owned(),
                required: false,
            },
        ];
        let mut capabilities = vec![format!("simulated:{}", component.behavior)];
        if component.role == "agent" {
            capabilities.push("model_invocation".to_owned());
        } else {
            capabilities.push("tool_invocation".to_owned());
        }
        let budget = ComponentBudget {
            max_tool_catalog: component.tool_catalog.len(),
            failure_types: component.failure.iter().cloned().collect(),
        };
        Ok(ComponentDefinition {
            identity,
            role: component.role.clone(),
            implementation: ImplementationId {
                behavior: component.behavior.clone(),
                implementation_digest,
            },
            inputs,
            outputs,
            config_schema,
            capabilities,
            tool_selection: component.tool_catalog.clone(),
            budget,
        })
    }

    /// Stable JSON row for the CLI, session API and registry digest input.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "identity": {
                "id": self.identity.id,
                "version": self.identity.version,
                "contract_pin": self.identity.contract_pin,
            },
            "role": self.role,
            "implementation": {
                "behavior": self.implementation.behavior,
                "implementation_digest": self.implementation.implementation_digest,
            },
            "inputs": self.inputs,
            "outputs": self.outputs,
            "config_schema": self.config_schema.iter().map(|field| json!({
                "name": field.name,
                "value_type": field.value_type,
                "required": field.required,
            })).collect::<Vec<_>>(),
            "capabilities": self.capabilities,
            "tool_selection": self.tool_selection,
            "budget": {
                "max_tool_catalog": self.budget.max_tool_catalog,
                "failure_types": self.budget.failure_types,
            },
        })
    }
}

/// One resolved execution binding for a flattened composition node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentBinding {
    /// Flattened composition node id.
    pub node_id: String,
    /// Bound component id.
    pub component_id: String,
    /// Exact version.
    pub version: String,
    /// Assembly pin resolved at admission.
    pub contract_pin: String,
    /// Implementation digest at admission.
    pub implementation_digest: String,
    /// Role the node invokes.
    pub role: String,
    /// Effective instance configuration (currently the component's own
    /// deterministic simulator settings).
    pub config: BTreeMap<String, String>,
}

/// The registry-wide admission snapshot bound before the reducer runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssemblySnapshot {
    /// Digest over every registered definition in stable order.
    pub registry_digest: String,
    /// Bindings resolved for every INVOKE node in the flattened graph.
    pub bindings: Vec<ComponentBinding>,
}

impl AssemblySnapshot {
    /// Stable JSON for evidence exports and cross-check tooling.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "schema": "component-assembly-snapshot-v1",
            "registry_digest": self.registry_digest,
            "bindings": self.bindings.iter().map(|binding| json!({
                "node_id": binding.node_id,
                "component_id": binding.component_id,
                "version": binding.version,
                "contract_pin": binding.contract_pin,
                "implementation_digest": binding.implementation_digest,
                "role": binding.role,
                "config": binding.config,
            })).collect::<Vec<_>>(),
        })
    }
}

/// The local component registry. Versions are immutable.
#[derive(Debug, Clone, Default)]
pub struct ComponentRegistry {
    definitions: BTreeMap<String, BTreeMap<String, ComponentDefinition>>,
}

impl ComponentRegistry {
    /// Builds a registry from every simulator declared in one workflow
    /// document, validating each pin and rejecting duplicates.
    ///
    /// # Errors
    /// Pin or registration violations.
    pub fn from_document(document: &WorkflowDocument) -> Result<Self, CompositionError> {
        let mut registry = Self::default();
        for component in document.components.values() {
            registry.register(ComponentDefinition::from_simulator(component)?)?;
        }
        Ok(registry)
    }

    /// Registers one definition. Identical re-registration is idempotent;
    /// changing the implementation under an existing version is refused.
    ///
    /// # Errors
    /// [`CompositionError`] naming the immutability violation.
    pub fn register(&mut self, definition: ComponentDefinition) -> Result<(), CompositionError> {
        let versions = self
            .definitions
            .entry(definition.identity.id.clone())
            .or_default();
        if let Some(existing) = versions.get(&definition.identity.version) {
            if existing != &definition {
                return Err(CompositionError::new(
                    "component_version_exists",
                    format!(
                        "component {} version {} is immutable and already has a different implementation",
                        definition.identity.id, definition.identity.version
                    ),
                ));
            }
            return Ok(());
        }
        versions.insert(definition.identity.version.clone(), definition);
        Ok(())
    }

    /// Number of registered component versions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.definitions.values().map(BTreeMap::len).sum()
    }

    /// Whether the registry is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }

    /// All definitions in stable id/version order.
    pub fn iter(&self) -> impl Iterator<Item = &ComponentDefinition> {
        self.definitions.values().flat_map(BTreeMap::values)
    }

    /// Resolves an exact component version and pin.
    ///
    /// # Errors
    /// Unknown id/version or a pin that no longer matches the registration.
    pub fn resolve(
        &self,
        id: &str,
        version: &str,
        pin: &str,
    ) -> Result<&ComponentDefinition, CompositionError> {
        let Some(versions) = self.definitions.get(id) else {
            return Err(CompositionError::new(
                "component_unknown",
                format!("component {id} is not registered"),
            ));
        };
        let Some(definition) = versions.get(version) else {
            return Err(CompositionError::new(
                "component_version_unknown",
                format!("component {id} version {version} is not registered"),
            ));
        };
        if definition.identity.contract_pin != pin {
            return Err(CompositionError::new(
                "component_pin_rejected",
                format!(
                    "component {id}@{version} assembly pin was substituted: expected {}, got {pin}",
                    definition.identity.contract_pin
                ),
            ));
        }
        Ok(definition)
    }

    /// Validates an instance configuration against the component schema.
    ///
    /// # Errors
    /// Unknown fields or type violations fail closed.
    pub fn validate_config(
        &self,
        id: &str,
        version: &str,
        config: &BTreeMap<String, String>,
    ) -> Result<(), CompositionError> {
        let definition = self
            .definitions
            .get(id)
            .and_then(|versions| versions.get(version))
            .ok_or_else(|| {
                CompositionError::new(
                    "component_version_unknown",
                    format!("component {id} version {version} is not registered"),
                )
            })?;
        let schema: BTreeMap<&str, &str> = definition
            .config_schema
            .iter()
            .map(|field| (field.name.as_str(), field.value_type.as_str()))
            .collect();
        for key in config.keys() {
            if !schema.contains_key(key.as_str()) {
                return Err(CompositionError::new(
                    "component_config_unknown",
                    format!("component {id} has no config field {key}"),
                ));
            }
        }
        for field in &definition.config_schema {
            if field.required && !config.contains_key(&field.name) {
                return Err(CompositionError::new(
                    "component_config_missing",
                    format!("component {id} requires config field {}", field.name),
                ));
            }
            if let Some(value) = config.get(&field.name) {
                validate_encoded(&field.value_type, value).map_err(|error| {
                    CompositionError::new(
                        "component_config_type_mismatch",
                        format!("component {id} field {}: {error}", field.name),
                    )
                })?;
            }
        }
        Ok(())
    }

    /// Computes the registry digest over all definitions in stable order.
    #[must_use]
    pub fn registry_digest(&self) -> String {
        let rows: Vec<Value> = self
            .iter()
            .map(ComponentDefinition::canonical_json)
            .collect();
        hex_bytes(&internal_sha2(json!(rows).to_string().as_bytes()))
    }

    /// Resolves every INVOKE node of the document's flattened composition and
    /// binds the exact component identities into an admission snapshot.
    ///
    /// # Errors
    /// Any unregistered component, pin substitution or role mismatch.
    pub fn snapshot(
        &self,
        document: &WorkflowDocument,
    ) -> Result<AssemblySnapshot, CompositionError> {
        let mut bindings = Vec::new();
        for node in &document.composition.nodes {
            let (component_id, role) = match &node.kind {
                crate::model::NodeKind::Agent { component } => (component.clone(), "agent"),
                crate::model::NodeKind::Tool { component } => (component.clone(), "tool"),
                _ => continue,
            };
            let Some(simulator) = document.components.get(&component_id) else {
                return Err(CompositionError::new(
                    "component_unregistered",
                    format!("component {component_id} is not in the registry"),
                ));
            };
            let definition =
                self.resolve(&component_id, &simulator.version, &simulator.assembly_pin)?;
            if definition.role != role {
                return Err(CompositionError::new(
                    "component_role_rejected",
                    format!(
                        "node {} invokes {component_id} as {role}, registered as {}",
                        node.id, definition.role
                    ),
                ));
            }
            let mut config = BTreeMap::new();
            config.insert("prefix".to_owned(), simulator.prefix.clone());
            if let Some(failure) = &simulator.failure {
                config.insert("failure".to_owned(), failure.clone());
            }
            if !simulator.tool_catalog.is_empty() {
                config.insert("tool_catalog".to_owned(), simulator.tool_catalog.join(","));
            }
            bindings.push(ComponentBinding {
                node_id: node.id.clone(),
                component_id,
                version: simulator.version.clone(),
                contract_pin: simulator.assembly_pin.clone(),
                implementation_digest: definition.implementation.implementation_digest.clone(),
                role: role.to_owned(),
                config,
            });
        }
        Ok(AssemblySnapshot {
            registry_digest: self.registry_digest(),
            bindings,
        })
    }

    /// Re-checks a previously bound snapshot against the current registry
    /// and document. Any substituted implementation fails before execution.
    ///
    /// # Errors
    /// The first assembly substitution detected.
    pub fn verify(
        &self,
        document: &WorkflowDocument,
        expected: &AssemblySnapshot,
    ) -> Result<(), CompositionError> {
        let current = self.snapshot(document)?;
        if current.registry_digest != expected.registry_digest {
            return Err(CompositionError::new(
                "assembly_substituted",
                format!(
                    "registry digest changed after admission: expected {}, now {}",
                    expected.registry_digest, current.registry_digest
                ),
            ));
        }
        if current.bindings != expected.bindings {
            return Err(CompositionError::new(
                "assembly_substituted",
                "component bindings changed after admission",
            ));
        }
        Ok(())
    }
}

/// Parses a workflow document and resolves every component reference
/// without requiring the compiler world. Used by the authoring project to
/// reject unknown components and pin substitutions at save time.
///
/// # Errors
/// Parse, registry or snapshot violations.
pub(crate) fn check_workflow_references(text: &str) -> Result<(), CompositionError> {
    let document = WorkflowDocument::parse(text)?;
    let registry = ComponentRegistry::from_document(&document)?;
    let snapshot = registry.snapshot(&document)?;
    registry.verify(&document, &snapshot)
}

/// Internal digest over the deterministic parts of one simulator.
fn behavior_digest(component: &SimulatedComponent) -> String {
    let material = json!({
        "role": component.role,
        "behavior": component.behavior,
        "prefix": component.prefix,
        "tool_catalog": component.tool_catalog,
        "failure": component.failure,
    });
    hex_bytes(&internal_sha2(material.to_string().as_bytes()))
}

/// A `(port name, value type)` table.
type PortTable = Vec<(String, String)>;

/// Port tables matching the frozen composition catalog for the two roles.
fn role_ports(role: &str) -> (PortTable, PortTable) {
    if role == "tool" {
        (
            vec![
                ("in".to_owned(), "string".to_owned()),
                ("code".to_owned(), "int64".to_owned()),
                ("flag".to_owned(), "bool".to_owned()),
                ("context".to_owned(), "string".to_owned()),
            ],
            vec![
                ("out".to_owned(), "string".to_owned()),
                ("code".to_owned(), "int64".to_owned()),
                ("items".to_owned(), "list".to_owned()),
            ],
        )
    } else {
        (
            vec![
                ("in".to_owned(), "string".to_owned()),
                ("context".to_owned(), "string".to_owned()),
            ],
            vec![("out".to_owned(), "string".to_owned())],
        )
    }
}

fn validate_encoded(value_type: &str, encoded: &str) -> Result<(), String> {
    match value_type {
        "string" | "list" => Ok(()),
        "int64" => encoded
            .parse::<i64>()
            .map(|_| ())
            .map_err(|_| format!("value {encoded:?} is not int64")),
        "bool" => match encoded {
            "true" | "false" => Ok(()),
            _ => Err(format!("value {encoded:?} is not true|false")),
        },
        other => Err(format!("unsupported config type {other}")),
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
