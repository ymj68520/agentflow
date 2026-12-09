//! Experimental reusable skill assets.
//!
//! A skill is an authoring-layer capability contract wrapped around exactly
//! one reusable module definition. It is not an opcode, not a runtime and not
//! an executor: at document parse time every skill is lowered into its module
//! and expanded by the ordinary module machinery, so composition, admission,
//! budgets and observation stay on the existing sealed path.
//!
//! Layering:
//!
//! * the [`SkillDefinition`] carries the user-facing contract — description,
//!   typed ports (via the module), parameters, required models/tools/
//!   capabilities, prompt/context/memory dependencies, invocation and resource
//!   constraints, the failure contract and the encapsulation origin map;
//! * the embedded [`ModuleDefinition`] carries the structured workflow
//!   fragment and is the only thing the compiler and reducer ever see;
//! * a [`SkillInstance`](crate::ModuleInstance) placed in a graph is an
//!   ordinary module instance pinning `id@version@digest`, so distinct
//!   references keep distinct occurrences, parameters and state.
//!
//! Requirements declared by a skill are execution needs, never a source of
//! permission. Effective authority stays with the caller, the agent profile,
//! the invocation policies and the existing admission seal.

use crate::error::CompositionError;
use crate::module::{ModuleDefinition, ModuleLibrary, parse_module};
use af_durability::journal::internal_sha2;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Skill asset format token.
pub const SKILL_FORMAT: &str = "agentflow.skill.experimental";
/// Skill format version. Later versions are refused until separately admitted.
pub const SKILL_FORMAT_VERSION: u64 = 1;
/// Maximum bytes of one description or purpose text.
pub const MAX_SKILL_TEXT_BYTES: usize = 2048;
/// Maximum number of declared dependency tokens in one direction.
pub const MAX_SKILL_DEPENDENCIES: usize = 32;
/// Upper bound for declared turn constraints. The reducer attempt profile
/// stays the frozen budget; a skill constraint may only tighten a run.
pub const MAX_SKILL_CONSTRAINT_TURNS: u32 = 4096;
/// Upper bound for declared adapter-call constraints.
pub const MAX_SKILL_CONSTRAINT_CALLS: u32 = 4096;

/// Declared execution requirements of one skill.
///
/// These are needs the surrounding agent definition and run must already be
/// able to satisfy. They never enlarge the model permission, the tool
/// catalog, the memory scope, the network targets, the provider grant, the
/// budget or the side-effect capability of any run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SkillRequirements {
    /// Model ids the skill expects to drive. Tokens only; binding stays with
    /// the agent adapter bindings.
    pub models: Vec<String>,
    /// Component names (tools) the skill expects to invoke. Every name must
    /// be covered by the module capabilities, because the body invokes them.
    pub tools: Vec<String>,
    /// Capability tokens the caller must already hold for the skill to be
    /// admitted into an agent definition.
    pub capabilities: Vec<String>,
}

/// Declared prompt, context and memory dependencies of one skill.
///
/// Tokens name authoring-level dependencies; actual context composition and
/// memory access keep flowing through the existing context/memory paths of
/// the harness and the run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SkillDependencies {
    /// Prompt template tokens the skill expects to be available.
    pub prompt: Vec<String>,
    /// Context scope tokens the skill reads.
    pub context: Vec<String>,
    /// Memory scope tokens the skill reads.
    pub memory: Vec<String>,
}

/// Declared invocation and resource constraints of one skill.
///
/// Every field is an optional tightening. `None` inherits the surrounding
/// run budget; the reducer's own attempt profile remains authoritative and
/// no skill scope can refresh a parent run allowance.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SkillConstraints {
    /// Maximum committed reducer turns for each computation occurrence in this
    /// Skill instance. Independent model/tool occurrences have independent
    /// turn allowances; model/tool call limits remain aggregate per Skill.
    pub max_turns: Option<u32>,
    /// Maximum model adapter calls the skill expects to make.
    pub max_model_calls: Option<u32>,
    /// Maximum tool adapter calls the skill expects to make.
    pub max_tool_calls: Option<u32>,
    /// Declared effect level: `none`, `read` or `write`. A declaration is
    /// authoring metadata; the real effect authority is the existing
    /// admission path.
    pub effects: Option<String>,
}

/// Provenance of an encapsulation: which document and nodes produced the
/// skill. Authoring metadata only; the operational origin of every expanded
/// node stays in the module expansion provenance.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SkillOrigin {
    /// Name of the source workflow document, when encapsulated from one.
    pub document: Option<String>,
    /// Source node ids that were encapsulated.
    pub nodes: Vec<String>,
}

/// A reusable skill asset: the user-facing contract plus exactly one module
/// definition that carries the workflow fragment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDefinition {
    /// Stable skill id, an ascii token. Also the id of the lowered module.
    pub id: String,
    /// Exact immutable version.
    pub version: String,
    /// Short human-readable name.
    pub name: String,
    /// What the skill does, for the asset library.
    pub description: String,
    /// Capability purpose statement.
    pub purpose: String,
    /// The lowered module: typed ports, parameters, capabilities and the
    /// structured workflow fragment body.
    pub module: ModuleDefinition,
    /// Declared execution requirements (needs, not permissions).
    pub requirements: SkillRequirements,
    /// Declared prompt/context/memory dependencies.
    pub dependencies: SkillDependencies,
    /// Declared invocation and resource constraints.
    pub constraints: SkillConstraints,
    /// Output port names that carry failure results. Every name must be a
    /// declared module output.
    pub failure_outputs: Vec<String>,
    /// Encapsulation origin map, when the skill was wrapped from a document.
    pub origin: Option<SkillOrigin>,
    /// Content digest recorded by the authoritative seal op. Empty until
    /// sealed.
    pub digest: String,
}

impl SkillDefinition {
    /// Recomputes the internal content digest over the canonical JSON.
    ///
    /// The digest binds every contract field and the full module digest, so
    /// any change to the body, ports, parameters or requirements is a new
    /// version rather than a silent replacement.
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
        canonical_skill_value(self).to_string()
    }

    /// Fails closed unless the skill shape is the admitted experimental one.
    ///
    /// # Errors
    /// [`CompositionError`] when ids, tokens, ports, requirements,
    /// constraints, the failure contract or the module body are not the
    /// admitted shape.
    pub fn validate(&self) -> Result<(), CompositionError> {
        if !safe_token(&self.id) {
            return Err(CompositionError::new(
                "skill_id_rejected",
                format!("skill id {} is not a safe ascii token", self.id),
            ));
        }
        if !safe_version(&self.version) {
            return Err(CompositionError::new(
                "skill_version_rejected",
                format!("skill version {} is not a safe token", self.version),
            ));
        }
        if self.version == "latest" {
            return Err(CompositionError::new(
                "skill_version_rejected",
                "version latest is reserved and refused",
            ));
        }
        for (field, value) in [
            ("name", &self.name),
            ("description", &self.description),
            ("purpose", &self.purpose),
        ] {
            if value.len() > MAX_SKILL_TEXT_BYTES {
                return Err(CompositionError::new(
                    "skill_text_rejected",
                    format!(
                        "skill {} {field} exceeds {MAX_SKILL_TEXT_BYTES} bytes",
                        self.id
                    ),
                ));
            }
        }
        validate_requirements(&self.id, &self.requirements, &self.module.capabilities)?;
        validate_dependencies(&self.id, &self.dependencies)?;
        validate_constraints(&self.id, &self.constraints)?;
        let declared_outputs: BTreeSet<&str> = self
            .module
            .outputs
            .iter()
            .map(|port| port.name.as_str())
            .collect();
        for name in &self.failure_outputs {
            if !declared_outputs.contains(name.as_str()) {
                return Err(CompositionError::new(
                    "skill_failure_port_unknown",
                    format!(
                        "skill {} declares failure output {name} that is not a module output",
                        self.id
                    ),
                ));
            }
        }
        if let Some(origin) = &self.origin {
            for node in &origin.nodes {
                if !safe_token(node) {
                    return Err(CompositionError::new(
                        "skill_origin_rejected",
                        format!("skill {} origin node {node} is not a safe token", self.id),
                    ));
                }
            }
        }
        // The embedded module must itself be a valid module definition. This
        // is the same shape validation an embedded module file receives.
        let mut library = ModuleLibrary::new();
        library.register(self.module.clone())?;
        Ok(())
    }
}

fn validate_requirements(
    id: &str,
    requirements: &SkillRequirements,
    module_capabilities: &[String],
) -> Result<(), CompositionError> {
    for (field, list) in [
        ("models", &requirements.models),
        ("tools", &requirements.tools),
        ("capabilities", &requirements.capabilities),
    ] {
        if list.len() > MAX_SKILL_DEPENDENCIES {
            return Err(CompositionError::new(
                "skill_requirements_rejected",
                format!("skill {id} declares more than {MAX_SKILL_DEPENDENCIES} {field}"),
            ));
        }
        for token in list {
            if !safe_token(token) {
                return Err(CompositionError::new(
                    "skill_requirements_rejected",
                    format!("skill {id} requirement {field} token {token} is not safe"),
                ));
            }
        }
    }
    // A required tool must already be a declared capability of the embedded
    // module. A requirement can therefore never introduce a tool the skill
    // does not already use; the run's own admission still gates execution.
    let declared: BTreeSet<&str> = module_capabilities.iter().map(String::as_str).collect();
    for tool in &requirements.tools {
        if !declared.contains(tool.as_str()) {
            return Err(CompositionError::new(
                "skill_capability_undeclared",
                format!(
                    "skill {id} requires tool {tool} without declaring it as a module capability"
                ),
            ));
        }
    }
    Ok(())
}

fn validate_dependencies(
    id: &str,
    dependencies: &SkillDependencies,
) -> Result<(), CompositionError> {
    for (field, list) in [
        ("prompt", &dependencies.prompt),
        ("context", &dependencies.context),
        ("memory", &dependencies.memory),
    ] {
        if list.len() > MAX_SKILL_DEPENDENCIES {
            return Err(CompositionError::new(
                "skill_dependency_rejected",
                format!(
                    "skill {id} declares more than {MAX_SKILL_DEPENDENCIES} {field} dependencies"
                ),
            ));
        }
        for token in list {
            if !safe_token(token) {
                return Err(CompositionError::new(
                    "skill_dependency_rejected",
                    format!("skill {id} dependency {field} token {token} is not safe"),
                ));
            }
        }
    }
    Ok(())
}

fn validate_constraints(id: &str, constraints: &SkillConstraints) -> Result<(), CompositionError> {
    let bounded = |name: &str, value: Option<u32>, max: u32| -> Result<(), CompositionError> {
        if value.is_some_and(|number| number == 0 || number > max) {
            return Err(CompositionError::new(
                "skill_constraint_rejected",
                format!("skill {id} constraint {name} must be between 1 and {max}"),
            ));
        }
        Ok(())
    };
    bounded(
        "max_turns",
        constraints.max_turns,
        MAX_SKILL_CONSTRAINT_TURNS,
    )?;
    bounded(
        "max_model_calls",
        constraints.max_model_calls,
        MAX_SKILL_CONSTRAINT_CALLS,
    )?;
    bounded(
        "max_tool_calls",
        constraints.max_tool_calls,
        MAX_SKILL_CONSTRAINT_CALLS,
    )?;
    if let Some(effects) = &constraints.effects {
        if !matches!(effects.as_str(), "none" | "read" | "write") {
            return Err(CompositionError::new(
                "skill_constraint_rejected",
                format!("skill {id} constraint effects {effects} is not none, read or write"),
            ));
        }
    }
    Ok(())
}

/// The local skill directory. Versions are immutable; same-version content
/// conflicts are refused instead of silently overwritten.
#[derive(Debug, Clone, Default)]
pub struct SkillLibrary {
    skills: BTreeMap<(String, String), SkillDefinition>,
}

impl SkillLibrary {
    /// Creates an empty library.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one skill definition.
    ///
    /// # Errors
    /// [`CompositionError`] when the skill is invalid or when the same
    /// `(id, version)` is re-registered with different content.
    pub fn register(&mut self, skill: SkillDefinition) -> Result<(), CompositionError> {
        skill.validate()?;
        let key = (skill.id.clone(), skill.version.clone());
        if let Some(existing) = self.skills.get(&key) {
            if existing.canonical_json() != skill.canonical_json() {
                return Err(CompositionError::new(
                    "skill_version_conflict",
                    format!(
                        "skill {} version {} is already registered with different content",
                        skill.id, skill.version
                    ),
                ));
            }
            return Ok(());
        }
        self.skills.insert(key, skill);
        Ok(())
    }

    /// Number of registered skill versions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.skills.len()
    }

    /// Whether the library is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }

    /// Resolves one exact skill version.
    #[must_use]
    pub fn get(&self, id: &str, version: &str) -> Option<&SkillDefinition> {
        self.skills.get(&(id.to_owned(), version.to_owned()))
    }

    /// All registered skills in stable order.
    pub fn iter(&self) -> impl Iterator<Item = &SkillDefinition> {
        self.skills.values()
    }

    /// Resolves an instance pin, refusing unknown skills, unknown versions
    /// and digest mismatches. Mirrors the fail-closed module pin resolution.
    ///
    /// # Errors
    /// [`CompositionError`] when the pin does not resolve exactly.
    pub fn resolve_pin(
        &self,
        id: &str,
        version: &str,
        digest: &str,
    ) -> Result<&SkillDefinition, CompositionError> {
        let Some(skill) = self.get(id, version) else {
            return Err(CompositionError::new(
                "skill_unknown",
                format!("skill {id}@{version} is not registered"),
            ));
        };
        if skill.module.digest_hex() != digest {
            return Err(CompositionError::new(
                "skill_digest_mismatch",
                format!(
                    "skill {id}@{version} is pinned with digest {digest} but its module digest is {}",
                    skill.module.digest_hex()
                ),
            ));
        }
        Ok(skill)
    }

    /// Resolves both halves of a skill reference pin: the lowered module
    /// digest and the complete skill-contract digest.
    ///
    /// # Errors
    /// [`CompositionError`] when either identity is absent or diverges.
    pub fn resolve_contract_pin(
        &self,
        id: &str,
        version: &str,
        module_digest: &str,
        contract_digest: &str,
    ) -> Result<&SkillDefinition, CompositionError> {
        let skill = self.resolve_pin(id, version, module_digest)?;
        if contract_digest.is_empty() {
            return Err(CompositionError::new(
                "skill_contract_pin_missing",
                format!("skill reference {id}@{version} has no contract digest pin"),
            ));
        }
        let expected = skill.digest_hex();
        if contract_digest != expected {
            return Err(CompositionError::new(
                "skill_contract_digest_mismatch",
                format!(
                    "skill {id}@{version} is pinned with contract digest {contract_digest} but its content digest is {expected}"
                ),
            ));
        }
        Ok(skill)
    }

    /// Validates everything required before a document may compile: the
    /// acyclic reference closure, an authoritative seal on every embedded
    /// skill, and both pins on every nested skill reference.
    ///
    /// # Errors
    /// [`CompositionError`] on a cycle, an unsealed/invalid seal or a bad pin.
    pub fn validate_admission(&self) -> Result<(), CompositionError> {
        self.validate_closure()?;
        for skill in self.iter() {
            if skill.digest.is_empty() {
                return Err(CompositionError::new(
                    "skill_unsealed",
                    format!("skill {} is an unsealed draft", skill.ref_token()),
                ));
            }
            if skill.digest != skill.digest_hex() {
                return Err(CompositionError::new(
                    "skill_seal_mismatch",
                    format!("skill {} carries a stale contract seal", skill.ref_token()),
                ));
            }
        }
        for skill in self.iter() {
            for node in &skill.module.body.nodes {
                if let crate::BodyNode::Instance(instance) = node {
                    if self.get(&instance.module, &instance.version).is_some() {
                        self.resolve_contract_pin(
                            &instance.module,
                            &instance.version,
                            &instance.digest,
                            instance.skill_digest.as_deref().unwrap_or(""),
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The lowered module definitions, in stable skill order. Registering
    /// these into the workflow's module library is the entire lowering step;
    /// expansion, admission and execution stay unchanged.
    #[must_use]
    pub fn lowered_modules(&self) -> Vec<ModuleDefinition> {
        self.iter().map(|skill| skill.module.clone()).collect()
    }

    /// The skill-to-skill reference edges read from module body instance
    /// pins. A skill body may reference other skills and plain modules;
    /// plain-module references are resolved by the caller's module library.
    #[must_use]
    pub fn reference_map(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut map = BTreeMap::new();
        let mut by_ref: BTreeMap<(String, String), String> = BTreeMap::new();
        for skill in self.iter() {
            by_ref.insert(
                (skill.module.id.clone(), skill.module.version.clone()),
                skill.ref_token(),
            );
        }
        for skill in self.iter() {
            let mut referenced = BTreeSet::new();
            for node in &skill.module.body.nodes {
                if let crate::BodyNode::Instance(instance) = node {
                    if let Some(target) =
                        by_ref.get(&(instance.module.clone(), instance.version.clone()))
                    {
                        referenced.insert(target.clone());
                    }
                }
            }
            map.insert(skill.ref_token(), referenced);
        }
        map
    }

    /// Statically validates the dependency closure: every referenced skill
    /// resolves, the reference graph is acyclic and the nesting depth stays
    /// within the module expansion limit.
    ///
    /// # Errors
    /// [`CompositionError`] on a missing reference, a cycle (recursion is
    /// always rejected) or an over-deep nesting chain.
    pub fn validate_closure(&self) -> Result<(), CompositionError> {
        let map = self.reference_map();
        let mut stack: Vec<String> = Vec::new();
        let mut done: BTreeSet<String> = BTreeSet::new();
        for root in map.keys() {
            walk_closure(root, &map, &mut stack, &mut done)?;
        }
        Ok(())
    }
}

fn walk_closure(
    current: &str,
    map: &BTreeMap<String, BTreeSet<String>>,
    stack: &mut Vec<String>,
    done: &mut BTreeSet<String>,
) -> Result<(), CompositionError> {
    if done.contains(current) {
        return Ok(());
    }
    if stack.iter().any(|entry| entry == current) {
        let mut cycle = stack
            .split_last()
            .map_or(String::new(), |(last, _)| last.clone());
        cycle.push_str(" -> ");
        cycle.push_str(current);
        return Err(CompositionError::new(
            "skill_reference_cycle",
            format!("skill reference cycle detected: {cycle}"),
        ));
    }
    stack.push(current.to_owned());
    if stack.len() > crate::module::MAX_MODULE_EXPANSION_DEPTH {
        return Err(CompositionError::new(
            "skill_nesting_exceeds_limit",
            format!(
                "skill nesting exceeds {} levels at {current}",
                crate::module::MAX_MODULE_EXPANSION_DEPTH
            ),
        ));
    }
    if let Some(referenced) = map.get(current) {
        for target in referenced {
            if !map.contains_key(target) {
                return Err(CompositionError::new(
                    "skill_reference_unknown",
                    format!("skill {current} references unregistered skill {target}"),
                ));
            }
            walk_closure(target, map, stack, done)?;
        }
    }
    stack.pop();
    done.insert(current.to_owned());
    Ok(())
}

fn canonical_skill_value(skill: &SkillDefinition) -> Value {
    let module_json = crate::module_to_json(&skill.module);
    let module: Value = serde_json::from_str(&module_json).unwrap_or(Value::Null);
    Value::Object({
        let mut object = Map::new();
        object.insert("format".to_owned(), Value::String(SKILL_FORMAT.to_owned()));
        object.insert(
            "format_version".to_owned(),
            Value::from(SKILL_FORMAT_VERSION),
        );
        object.insert("id".to_owned(), Value::String(skill.id.clone()));
        object.insert("version".to_owned(), Value::String(skill.version.clone()));
        object.insert("name".to_owned(), Value::String(skill.name.clone()));
        object.insert(
            "description".to_owned(),
            Value::String(skill.description.clone()),
        );
        object.insert("purpose".to_owned(), Value::String(skill.purpose.clone()));
        object.insert("module".to_owned(), module);
        object.insert(
            "requirements".to_owned(),
            serde_json::json!({
                "models": skill.requirements.models,
                "tools": skill.requirements.tools,
                "capabilities": skill.requirements.capabilities,
            }),
        );
        object.insert(
            "dependencies".to_owned(),
            serde_json::json!({
                "prompt": skill.dependencies.prompt,
                "context": skill.dependencies.context,
                "memory": skill.dependencies.memory,
            }),
        );
        object.insert(
            "constraints".to_owned(),
            serde_json::json!({
                "max_turns": skill.constraints.max_turns,
                "max_model_calls": skill.constraints.max_model_calls,
                "max_tool_calls": skill.constraints.max_tool_calls,
                "effects": skill.constraints.effects,
            }),
        );
        object.insert(
            "failure_outputs".to_owned(),
            Value::Array(
                skill
                    .failure_outputs
                    .iter()
                    .map(|name| Value::String(name.clone()))
                    .collect(),
            ),
        );
        object.insert(
            "origin".to_owned(),
            match &skill.origin {
                Some(origin) => serde_json::json!({
                    "document": origin.document,
                    "nodes": origin.nodes,
                }),
                None => Value::Null,
            },
        );
        // The recorded `digest` field is deliberately excluded: the digest is
        // computed over exactly this canonical value, so including it would
        // be circular. A stored skill carries the seal result beside it.
        object
    })
}

/// Serializes one skill definition as stable JSON text.
#[must_use]
pub fn skill_to_json(skill: &SkillDefinition) -> String {
    canonical_skill_value(skill).to_string()
}

/// Parses one skill JSON text.
///
/// # Errors
/// [`CompositionError`] when the format, tokens, ports or contract fields are
/// not the admitted experimental shape.
pub fn parse_skill(text: &str) -> Result<SkillDefinition, CompositionError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| CompositionError::new("skill_json_rejected", error.to_string()))?;
    parse_skill_value(&value)
}

/// Parses one skill from a JSON value (document embedding).
///
/// # Errors
/// Same as [`parse_skill`].
pub fn parse_skill_value(value: &Value) -> Result<SkillDefinition, CompositionError> {
    let object = crate::module::object(value, "skill")?;
    let format = crate::module::required_str(object, "format")?;
    if format != SKILL_FORMAT {
        return Err(CompositionError::new(
            "skill_format_rejected",
            format!("format {format} is not {SKILL_FORMAT}"),
        ));
    }
    let format_version = crate::module::required_u64(object, "format_version")?;
    if format_version != SKILL_FORMAT_VERSION {
        return Err(CompositionError::new(
            "skill_format_rejected",
            format!("format_version {format_version} is not {SKILL_FORMAT_VERSION}"),
        ));
    }
    let module_value = crate::module::required_value(object, "module")?;
    let module = parse_module(&module_value.to_string())?;
    let requirements = parse_requirements(object.get("requirements"))?;
    let dependencies = parse_dependencies(object.get("dependencies"))?;
    let constraints = parse_constraints(object.get("constraints"))?;
    let failure_outputs = match object.get("failure_outputs") {
        Some(_) => string_list_field(object, "failure_outputs", "skill")?,
        None => Vec::new(),
    };
    let origin = match object.get("origin") {
        Some(value) if !value.is_null() => {
            let origin_object = crate::module::object(value, "skill origin")?;
            Some(SkillOrigin {
                document: optional_string(origin_object, "document")?,
                nodes: string_list_field(origin_object, "nodes", "skill origin")?,
            })
        }
        _ => None,
    };
    let skill = SkillDefinition {
        id: crate::module::required_str(object, "id")?.clone(),
        version: crate::module::required_str(object, "version")?.clone(),
        name: optional_string(object, "name")?.unwrap_or_default(),
        description: optional_string(object, "description")?.unwrap_or_default(),
        purpose: optional_string(object, "purpose")?.unwrap_or_default(),
        module,
        requirements,
        dependencies,
        constraints,
        failure_outputs,
        origin,
        digest: optional_string(object, "digest")?.unwrap_or_default(),
    };
    skill.validate()?;
    Ok(skill)
}

fn optional_string(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, CompositionError> {
    match object.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(value) => value.as_str().map(str::to_owned).map(Some).ok_or_else(|| {
            CompositionError::new(
                "skill_json_rejected",
                format!("field {key} must be a string"),
            )
        }),
    }
}

fn string_list_field(
    object: &Map<String, Value>,
    key: &str,
    what: &str,
) -> Result<Vec<String>, CompositionError> {
    match object.get(key) {
        Some(value) => value
            .as_array()
            .ok_or_else(|| {
                CompositionError::new(
                    "skill_json_rejected",
                    format!("{what} {key} must be an array"),
                )
            })?
            .iter()
            .map(|row| {
                row.as_str().map(str::to_owned).ok_or_else(|| {
                    CompositionError::new(
                        "skill_json_rejected",
                        format!("{what} {key} entries must be strings"),
                    )
                })
            })
            .collect(),
        None => Ok(Vec::new()),
    }
}

fn parse_requirements(value: Option<&Value>) -> Result<SkillRequirements, CompositionError> {
    let Some(value) = value else {
        return Ok(SkillRequirements::default());
    };
    let object = crate::module::object(value, "skill requirements")?;
    Ok(SkillRequirements {
        models: string_list_field(object, "models", "skill requirements")?,
        tools: string_list_field(object, "tools", "skill requirements")?,
        capabilities: string_list_field(object, "capabilities", "skill requirements")?,
    })
}

fn parse_dependencies(value: Option<&Value>) -> Result<SkillDependencies, CompositionError> {
    let Some(value) = value else {
        return Ok(SkillDependencies::default());
    };
    let object = crate::module::object(value, "skill dependencies")?;
    Ok(SkillDependencies {
        prompt: string_list_field(object, "prompt", "skill dependencies")?,
        context: string_list_field(object, "context", "skill dependencies")?,
        memory: string_list_field(object, "memory", "skill dependencies")?,
    })
}

fn parse_constraints(value: Option<&Value>) -> Result<SkillConstraints, CompositionError> {
    let Some(value) = value else {
        return Ok(SkillConstraints::default());
    };
    let object = crate::module::object(value, "skill constraints")?;
    let bounded_u32 = |key: &str| -> Result<Option<u32>, CompositionError> {
        match object.get(key) {
            Some(Value::Null) | None => Ok(None),
            Some(number) => {
                let raw = number.as_u64().ok_or_else(|| {
                    CompositionError::new(
                        "skill_constraint_rejected",
                        format!("constraint {key} must be a non-negative integer"),
                    )
                })?;
                u32::try_from(raw).map(Some).map_err(|_| {
                    CompositionError::new(
                        "skill_constraint_rejected",
                        format!("constraint {key} out of range"),
                    )
                })
            }
        }
    };
    Ok(SkillConstraints {
        max_turns: bounded_u32("max_turns")?,
        max_model_calls: bounded_u32("max_model_calls")?,
        max_tool_calls: bounded_u32("max_tool_calls")?,
        effects: effects_string(object)?,
    })
}

fn effects_string(object: &Map<String, Value>) -> Result<Option<String>, CompositionError> {
    match object.get("effects") {
        Some(Value::Null) | None => Ok(None),
        Some(value) => value.as_str().map(str::to_owned).map(Some).ok_or_else(|| {
            CompositionError::new(
                "skill_constraint_rejected",
                "constraint effects must be a string",
            )
        }),
    }
}

fn safe_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 64
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !token.starts_with('-')
        && !token.starts_with('_')
}

fn safe_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 64
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0x0f) as usize] as char);
    }
    text
}
