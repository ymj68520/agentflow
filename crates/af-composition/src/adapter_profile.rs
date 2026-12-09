//! Experimental adapter profiles (INTERNAL / NON-WIRE).
//!
//! A profile is a legal configuration of one already-registered adapter
//! implementation. The profile digest is the configuration identity. The
//! implementation pin and digest stay the implementation identity. Two
//! profiles may share one pin and still decide different tools.
//!
//! Profiles do not add an opcode, a provider, or a second executor. The
//! sealed copy on an instance is what a run admits; editing the store
//! afterwards does not rewrite that copy.

use crate::adapter::{
    AdapterFault, AdapterIdentity, AdapterKind, AdapterRegistry, ModelAction, ModelRequest,
    ModelResponse, adapter_digest,
};
use crate::error::CompositionError;
use crate::structured::{assemble_model_input, validate_tool_return};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Format token for a stored profile document.
pub const PROFILE_FORMAT: &str = "agentflow.adapter-profile.experimental";

/// One observed profile decision. This is worker evidence, not a journal event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionTrace {
    /// Component that asked for the decision.
    pub component: String,
    /// Profile digest that produced the decision.
    pub profile_digest: String,
    /// Implementation pin, unchanged across profiles of the same adapter.
    pub implementation_pin: String,
    /// Selected tool, when the decision was a tool call.
    pub tool: Option<String>,
    /// Final answer, when the decision stopped the loop.
    pub final_answer: Option<String>,
    /// Whether the assembled input bound a prior observation.
    pub observation_bound: bool,
    /// The prompt text the decision actually saw.
    pub assembled_input: String,
}

/// The configuration identity of one adapter, separate from its implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterProfile {
    /// Profile id. Not an implementation id.
    pub profile_id: String,
    /// Exact profile version.
    pub profile_version: String,
    /// Registered implementation id.
    pub implementation_id: String,
    /// Registered implementation version.
    pub implementation_version: String,
    /// Implementation contract pin. Shared by every profile of that implementation.
    pub implementation_pin: String,
    /// Implementation digest copied from the registry at registration.
    pub implementation_digest: String,
    /// `model` or `tool`.
    pub kind: String,
    /// Legal configuration keys for this implementation.
    pub config: BTreeMap<String, String>,
    /// Tool adapter ids this profile may select.
    pub tool_catalog: Vec<String>,
    /// Maximum tool calls this profile may emit before it must stop.
    pub tool_call_limit: u32,
    /// Prompt template. Placeholders are native field names.
    pub prompt_template: String,
    /// Fields the prompt may bind. `observation` is optional.
    pub context_fields: Vec<String>,
    /// Declared input type. JSON text is not a record type.
    pub input_type: String,
    /// Declared output type.
    pub output_type: String,
    /// Failure codes this profile is allowed to surface.
    pub failure_types: Vec<String>,
    /// Model-call budget declared by the profile.
    pub model_budget: u64,
    /// Tool-call budget declared by the profile.
    pub tool_budget: u64,
    /// Digest over the configuration. Distinct from [`Self::implementation_digest`].
    pub profile_digest: String,
}

impl AdapterProfile {
    /// Stable JSON used for the profile digest and project files.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "format": PROFILE_FORMAT,
            "profile_id": self.profile_id,
            "profile_version": self.profile_version,
            "implementation_id": self.implementation_id,
            "implementation_version": self.implementation_version,
            "implementation_pin": self.implementation_pin,
            "implementation_digest": self.implementation_digest,
            "kind": self.kind,
            "config": self.config,
            "tool_catalog": self.tool_catalog,
            "tool_call_limit": self.tool_call_limit,
            "prompt_template": self.prompt_template,
            "context_fields": self.context_fields,
            "input_type": self.input_type,
            "output_type": self.output_type,
            "failure_types": self.failure_types,
            "model_budget": self.model_budget,
            "tool_budget": self.tool_budget,
        })
    }

    /// The tool a first observation-free turn selects.
    #[must_use]
    pub fn default_tool(&self) -> Option<&str> {
        self.config.get("default_tool").map(String::as_str)
    }
}

/// A profile admission sealed onto one instance. Later store edits do not
/// mutate this copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileAdmission {
    /// Component name → owned profile.
    pub seals: BTreeMap<String, AdapterProfile>,
    /// Tool name → registered tool adapter id, taken from the sealed catalogs.
    pub tool_dispatch: BTreeMap<String, String>,
    /// Tool name → owning budget scope. The scope is the sealed profile
    /// digest, not the component: several component instances may reference
    /// one profile and then share its budget explicitly, while two different
    /// profiles must never claim the same tool (their local limits could
    /// never attribute the executions unambiguously).
    pub tool_owner: BTreeMap<String, String>,
    /// Shared tools for which every static consumer has direct-edge origin proof.
    /// Runtime still requires the exact occurrence/attempt proof on every call.
    pub shared_tools: BTreeSet<String>,
    /// Digest over the sealed component/profile pairs.
    pub digest: String,
}

impl ProfileAdmission {
    /// Stable JSON evidence row.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "digest": self.digest,
            "seals": self.seals.iter().map(|(component, profile)| json!({
                "component": component,
                "profile_id": profile.profile_id,
                "profile_digest": profile.profile_digest,
                "implementation_pin": profile.implementation_pin,
                "implementation_digest": profile.implementation_digest,
            })).collect::<Vec<_>>(),
            "tool_dispatch": self.tool_dispatch,
            "tool_owner": self.tool_owner,
            "shared_tools": self.shared_tools,
        })
    }
}

/// In-process profile store. Versions are immutable.
#[derive(Debug, Clone, Default)]
pub struct ProfileStore {
    profiles: BTreeMap<(String, String), AdapterProfile>,
}

impl ProfileStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one profile against the live implementation registry.
    ///
    /// # Errors
    /// [`CompositionError`] for an unknown implementation, a pin mismatch,
    /// an illegal parameter, or a capability the implementation does not have.
    pub fn register(&mut self, profile: AdapterProfile) -> Result<(), CompositionError> {
        let key = (profile.profile_id.clone(), profile.profile_version.clone());
        if let Some(existing) = self.profiles.get(&key) {
            if existing.profile_digest != profile.profile_digest {
                return Err(CompositionError::new(
                    "profile_immutable",
                    format!(
                        "profile {}@{} is already registered with a different digest",
                        profile.profile_id, profile.profile_version
                    ),
                ));
            }
            return Ok(());
        }
        self.profiles.insert(key, profile);
        Ok(())
    }

    /// Resolves one exact profile version.
    #[must_use]
    pub fn get(&self, id: &str, version: &str) -> Option<&AdapterProfile> {
        self.profiles.get(&(id.to_owned(), version.to_owned()))
    }

    /// All profiles in stable id/version order.
    pub fn iter(&self) -> impl Iterator<Item = &AdapterProfile> {
        self.profiles.values()
    }

    /// Number of registered profiles.
    #[must_use]
    pub fn len(&self) -> usize {
        self.profiles.len()
    }

    /// Whether the store is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }
}

const MODEL_CONFIG_KEYS: &[&str] = &[
    "default_tool",
    "route_keyword",
    "route_tool",
    "final_on_observation",
    "args_template",
];

/// Builds a profile from a document object and the live registry.
///
/// # Errors
/// [`CompositionError`] when the implementation is unknown, the pin does not
/// match, a config key is illegal, or a catalog tool is not registered.
pub fn profile_from_value(
    value: &Value,
    registry: &AdapterRegistry,
) -> Result<AdapterProfile, CompositionError> {
    let object = value
        .as_object()
        .ok_or_else(|| CompositionError::new("profile_rejected", "profile must be an object"))?;
    if object.get("format").and_then(Value::as_str) != Some(PROFILE_FORMAT) {
        return Err(CompositionError::new(
            "profile_rejected",
            "unknown profile format",
        ));
    }
    let profile_id = required_token(object, "profile_id")?;
    let profile_version = required_version(object, "profile_version")?;
    let implementation_id = required_token(object, "implementation_id")?;
    let implementation_version = required_version(object, "implementation_version")?;
    let kind = required_token(object, "kind")?;
    if kind != "model" && kind != "tool" {
        return Err(CompositionError::new(
            "profile_rejected",
            "profile kind must be model or tool",
        ));
    }
    let identity = resolve_identity(registry, &implementation_id, &kind)?;
    if identity.version != implementation_version {
        return Err(CompositionError::new(
            "profile_implementation_mismatch",
            format!(
                "implementation {implementation_id} version is {}, not {implementation_version}",
                identity.version
            ),
        ));
    }
    let claimed_pin = object
        .get("implementation_pin")
        .and_then(Value::as_str)
        .unwrap_or(identity.contract_pin.as_str());
    if claimed_pin != identity.contract_pin {
        return Err(CompositionError::new(
            "profile_implementation_mismatch",
            format!(
                "pin {claimed_pin} does not match registered {}",
                identity.contract_pin
            ),
        ));
    }
    // A saved profile document pins the implementation digest it was sealed
    // against. A live registration under the same identity that carries a
    // different actual implementation — for example a provider transport
    // restored with a changed script, protocol or capability set — is a
    // refused restore, never a silent re-pointing of the profile.
    if let Some(claimed_digest) = object.get("implementation_digest").and_then(Value::as_str) {
        if claimed_digest != identity.implementation_digest {
            return Err(CompositionError::new(
                "profile_implementation_mismatch",
                format!(
                    "saved implementation digest does not match the live registration of {implementation_id}"
                ),
            ));
        }
    }
    let config = string_map(object, "config")?;
    let tool_catalog = string_list(object, "tool_catalog")?;
    let tool_call_limit = u32::try_from(
        object
            .get("tool_call_limit")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                CompositionError::new("profile_rejected", "tool_call_limit must be a u64")
            })?,
    )
    .map_err(|_| {
        CompositionError::new("profile_rejected", "tool_call_limit does not fit in u32")
    })?;
    let prompt_template = object
        .get("prompt_template")
        .and_then(Value::as_str)
        .unwrap_or("task={task}")
        .to_owned();
    let context_fields = string_list(object, "context_fields")?;
    let input_type = object
        .get("input_type")
        .and_then(Value::as_str)
        .unwrap_or("string")
        .to_owned();
    let output_type = object
        .get("output_type")
        .and_then(Value::as_str)
        .unwrap_or("string")
        .to_owned();
    let failure_types = string_list(object, "failure_types")?;
    let model_budget = object
        .get("model_budget")
        .and_then(Value::as_u64)
        .unwrap_or(8);
    let tool_budget = object
        .get("tool_budget")
        .and_then(Value::as_u64)
        .unwrap_or(8);
    validate_schema(
        &kind,
        identity,
        &config,
        &tool_catalog,
        &context_fields,
        &input_type,
        &output_type,
        &prompt_template,
        registry,
    )?;
    let mut profile = AdapterProfile {
        profile_id,
        profile_version,
        implementation_id,
        implementation_version,
        implementation_pin: identity.contract_pin.clone(),
        implementation_digest: identity.implementation_digest.clone(),
        kind: kind.clone(),
        config,
        tool_catalog,
        tool_call_limit,
        prompt_template,
        context_fields,
        input_type,
        output_type,
        failure_types,
        model_budget,
        tool_budget,
        profile_digest: String::new(),
    };
    profile.profile_digest = adapter_digest(&profile.canonical_json());
    if profile.profile_digest == profile.implementation_digest {
        return Err(CompositionError::new(
            "profile_identity_rejected",
            "profile digest must not collapse into the implementation digest",
        ));
    }
    Ok(profile)
}

/// Seals component→profile pairs into an admission the instance owns.
///
/// # Errors
/// [`CompositionError`] when a profile is unknown, the component's bound
/// adapter pin does not match the profile, or a catalog tool is missing.
pub fn seal_profiles(
    store: &ProfileStore,
    registry: &AdapterRegistry,
    requests: &[(&str, &str, &str)],
    component_adapters: &BTreeMap<String, String>,
) -> Result<ProfileAdmission, CompositionError> {
    seal_profiles_with_provenance(
        store,
        registry,
        requests,
        component_adapters,
        &crate::invocation::ToolProvenanceIndex::default(),
    )
}

/// Seals profiles with a static direct-edge index. Cross-profile catalog
/// sharing is admitted only for tools whose complete consumer set is provable.
pub fn seal_profiles_with_provenance(
    store: &ProfileStore,
    registry: &AdapterRegistry,
    requests: &[(&str, &str, &str)],
    component_adapters: &BTreeMap<String, String>,
    provenance: &crate::invocation::ToolProvenanceIndex,
) -> Result<ProfileAdmission, CompositionError> {
    let mut seals: BTreeMap<String, AdapterProfile> = BTreeMap::new();
    let mut tool_dispatch = BTreeMap::new();
    let mut tool_owner = BTreeMap::new();
    let mut shared_tools = BTreeSet::new();
    for (component, profile_id, profile_version) in requests {
        let profile = store.get(profile_id, profile_version).ok_or_else(|| {
            CompositionError::new(
                "profile_unknown",
                format!("profile {profile_id}@{profile_version} is not registered"),
            )
        })?;
        let adapter_id = component_adapters.get(*component).ok_or_else(|| {
            CompositionError::new(
                "profile_component_unbound",
                format!("component {component} has no adapter binding"),
            )
        })?;
        let identity = resolve_identity(registry, adapter_id, &profile.kind)?;
        if identity.contract_pin != profile.implementation_pin
            || identity.implementation_digest != profile.implementation_digest
        {
            return Err(CompositionError::new(
                "profile_implementation_mismatch",
                format!(
                    "component {component} adapter {adapter_id} does not match profile pin {}",
                    profile.implementation_pin
                ),
            ));
        }
        if profile.kind == "model" && !seals.contains_key(*component) {
            // An idempotent re-seal of an already-sealed component does not
            // walk its catalog twice.
            for tool in &profile.tool_catalog {
                if registry.tool_identities().all(|row| row.id != *tool) {
                    return Err(CompositionError::new(
                        "profile_capability_mismatch",
                        format!("tool {tool} is not a registered tool adapter"),
                    ));
                }
                if let Some(existing_scope) = tool_owner.get(tool) {
                    // Two different profiles must not share a tool: a shared
                    // name could never attribute its actual executions to one
                    // budget scope. The same profile referenced by several
                    // components is explicitly one shared scope and stays
                    // allowed; its dispatch entry is already present.
                    if existing_scope != &profile.profile_digest {
                        if !provenance.shared_tools.contains(tool) {
                            return Err(CompositionError::new(
                                "profile_tool_catalog_conflict",
                                format!(
                                    "tool {tool} has no complete direct-edge origin proof; \
                                     co-sealed profiles must keep disjoint catalogs"
                                ),
                            ));
                        }
                        shared_tools.insert(tool.clone());
                    }
                } else {
                    tool_owner.insert(tool.clone(), profile.profile_digest.clone());
                }
                tool_dispatch.insert(tool.clone(), tool.clone());
            }
        }
        if let Some(existing) = seals.get(*component) {
            if existing.profile_id != profile.profile_id
                || existing.profile_version != profile.profile_version
                || existing.profile_digest != profile.profile_digest
            {
                return Err(CompositionError::new(
                    "profile_version_conflict",
                    format!(
                        "component {component} is already sealed to {}@{}; {}@{} would overwrite it",
                        existing.profile_id,
                        existing.profile_version,
                        profile.profile_id,
                        profile.profile_version
                    ),
                ));
            }
            continue;
        }
        seals.insert((*component).to_owned(), profile.clone());
    }
    let mut digest_document = json!({
        "seals": seals.iter().map(|(component, profile)| json!({
            "component": component,
            "profile_digest": profile.profile_digest,
            "implementation_pin": profile.implementation_pin,
        })).collect::<Vec<_>>(),
    });
    if !shared_tools.is_empty() {
        digest_document
            .as_object_mut()
            .expect("profile digest object")
            .insert("shared_tools".to_owned(), json!(shared_tools));
    }
    let digest = adapter_digest(&digest_document);
    Ok(ProfileAdmission {
        seals,
        tool_dispatch,
        tool_owner,
        shared_tools,
        digest,
    })
}

/// Validates an args_template: it must bind `{task}` and may additionally bind
/// named orchestration handoff slots `{input:<name>}`. A constant-only template
/// stays rejected so a template can never impersonate upstream data.
fn validate_args_template(template: &str) -> Result<(), CompositionError> {
    if !template.contains("{task}") {
        return Err(CompositionError::new(
            "args_template_rejected",
            "model args template must bind {task}",
        ));
    }
    let mut cursor = template;
    while let Some(start) = cursor.find('{') {
        let Some(relative_end) = cursor[start..].find('}') else {
            return Err(CompositionError::new(
                "args_template_rejected",
                "args template placeholder is missing its closing brace",
            ));
        };
        let token = &cursor[start + 1..start + relative_end];
        if token != "task" {
            let binding = token.strip_prefix("input:").ok_or_else(|| {
                CompositionError::new(
                    "args_template_rejected",
                    format!(
                        "unknown args template placeholder {{{token}}}; use {{task}} or {{input:<name>[:bare|:json]}}"
                    ),
                )
            })?;
            let name = binding
                .strip_suffix(":bare")
                .or_else(|| binding.strip_suffix(":json"))
                .unwrap_or(binding);
            if name.is_empty()
                || name.contains(':')
                || !name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
            {
                return Err(CompositionError::new(
                    "args_template_rejected",
                    format!(
                        "args template input slot {{{token}}} needs an ascii alphanumeric/dash name"
                    ),
                ));
            }
        }
        cursor = &cursor[start + relative_end + 1..];
    }
    Ok(())
}

/// Local deterministic transport prefixes that may wrap a child run result.
const LOCAL_RESULT_PREFIXES: &[&str] = &[
    "local-text-search@1:",
    "local-json-transform@1:",
    "local-validate-compare@1:",
    "local-evidence-envelope@1:",
    "local-event-filter@1:",
    "local-timeline@1:",
    "local-correlate@1:",
    "local-acceptance-gate@1:",
    "local-field-text@1:",
    "local-source-attestation@1:",
    "local-case-expectations@1:",
    "local-forensic-review@1:",
    "local-search:",
    "local-json:",
    "local-validate:",
    "local-envelope:",
    "local-event-filter:",
    "local-timeline:",
    "local-correlate:",
    "local-acceptance-gate:",
    "local-field-text:",
    "local-source-attestation:",
    "local-case-expectations:",
    "local-forensic-review:",
];

/// Removes one deterministic local transport wrapper from a handoff value
/// when the template explicitly requests the `:bare` modifier. Only known
/// local prefixes are stripped (observation/final envelopes plus the local
/// adapter id), so an ordinary business value containing a colon is returned
/// unchanged.
fn strip_local_transport(value: &str) -> String {
    let mut text = value;
    if let Some(rest) = text.strip_prefix("action=final&answer=") {
        text = rest;
    }
    if let Some(rest) = text.strip_prefix("obs=") {
        // Drop the adapter token up to and including its first ':'.
        if let Some(offset) = rest.find(':') {
            text = &rest[offset + 1..];
        }
    }
    for prefix in LOCAL_RESULT_PREFIXES {
        if let Some(rest) = text.strip_prefix(prefix) {
            return rest.to_owned();
        }
    }
    text.to_owned()
}

/// Reduces a handoff value to its raw JSON document for the `:json` modifier:
/// the local transport prefixes (`obs=`, model-final envelope, adapter id and
/// the optional `json:` marker) are removed, leaving the compact JSON text.
/// Non-JSON content is returned unchanged so a malformed value fails at the
/// consuming tool rather than being silently rewritten.
fn strip_to_json(value: &str) -> String {
    let mut text = strip_local_transport(value);
    if let Some(rest) = text.strip_prefix("json:") {
        text = rest.to_owned();
    }
    text
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotMode {
    /// Full transported value (default).
    Full,
    /// Scalar with the local transport prefix removed.
    Bare,
    /// Raw JSON document with the full transport wrapper removed.
    Json,
}

/// Applies an args_template to the task. A template referencing named handoff
/// slots requires the deterministic orchestration handoff document carrying
/// every requested slot and fails closed otherwise. Legacy templates without
/// slots keep the exact Round37 single `{task}` substitution.
///
/// The template is interpreted exactly once: literal text is copied verbatim
/// and each placeholder is replaced by one encoded binding value. Inserted
/// values are opaque data and are never rescanned for placeholders, so a
/// legal upstream note containing `{task}` (or another slot token) reaches the
/// tool unchanged instead of being expanded a second time.
fn compose_template_args(
    template: &str,
    task: &str,
) -> Result<String, CompositionError> {
    let has_named_slots = template.contains("{input:");
    if has_named_slots {
        // Validate the slot syntax before interpreting the template so a
        // malformed sealed token still fails closed.
        let mut scan = template;
        while let Some(start) = scan.find("{input:") {
            let rest = &scan[start + 7..];
            let relative_end = rest.find('}').ok_or_else(|| {
                CompositionError::new(
                    "args_template_rejected",
                    "args template input slot is missing its closing brace",
                )
            })?;
            scan = &rest[relative_end + 1..];
        }
    }
    let primary_and_inputs = if has_named_slots {
        let (primary, inputs) =
            crate::orchestration::parse_named_handoff(task).ok_or_else(|| {
                CompositionError::new(
                    "args_template_rejected",
                    "template binds named inputs but the task is not an orchestration handoff document",
                )
            })?;
        Some((primary, inputs))
    } else {
        None
    };
    let primary = primary_and_inputs
        .as_ref()
        .map_or(task, |(primary, _)| primary.as_str());
    let inputs = primary_and_inputs.as_ref().map(|(_, inputs)| inputs);

    let mut composed = String::with_capacity(template.len() + task.len());
    let mut cursor = 0usize;
    while let Some(relative_start) = template[cursor..].find('{') {
        let start = cursor + relative_start;
        composed.push_str(&template[cursor..start]);
        let Some(relative_end) = template[start..].find('}') else {
            // An unclosed brace cannot come from a validated template; keep
            // the remaining literal bytes rather than guessing.
            composed.push_str(&template[start..]);
            return Ok(composed);
        };
        let end = start + relative_end;
        let token = &template[start + 1..end];
        if token == "task" {
            let encoded = crate::extension::encode_param_value_segment(primary);
            composed.push_str(&encoded);
        } else if let Some(binding) = token.strip_prefix("input:") {
            let (name, mode) = if let Some(name) = binding.strip_suffix(":bare") {
                (name, SlotMode::Bare)
            } else if let Some(name) = binding.strip_suffix(":json") {
                (name, SlotMode::Json)
            } else {
                (binding, SlotMode::Full)
            };
            let value = inputs
                .and_then(|inputs| inputs.get(name))
                .ok_or_else(|| {
                    CompositionError::new(
                        "args_template_rejected",
                        format!("orchestration handoff has no input slot {name}"),
                    )
                })?;
            let resolved = match mode {
                SlotMode::Full => value.clone(),
                SlotMode::Bare => strip_local_transport(value),
                SlotMode::Json => strip_to_json(value),
            };
            let encoded = crate::extension::encode_param_value_segment(&resolved);
            composed.push_str(&encoded);
        } else {
            // Unknown tokens are refused at profile admission. Keeping the
            // literal here preserves byte compatibility for already-sealed
            // historical templates that never contained one.
            composed.push_str(&template[start..=end]);
        }
        cursor = end + 1;
    }
    composed.push_str(&template[cursor..]);
    Ok(composed)
}

/// Applies a sealed model profile. The implementation pin is not consulted
/// for the tool choice; the profile config is.
///
/// # Errors
/// [`CompositionError`] when the prompt cannot be bound or the selected tool
/// is outside the catalog.
pub fn decide_with_profile(
    profile: &AdapterProfile,
    request: &ModelRequest,
    tool_calls_so_far: u32,
) -> Result<(ModelResponse, DecisionTrace), CompositionError> {
    let observation = request.current_observation.clone();
    let assembled = assemble_model_input(
        &profile.prompt_template,
        &request.task,
        observation.as_deref(),
        &profile.context_fields,
    )?;
    let trace_base = |tool: Option<String>, final_answer: Option<String>| DecisionTrace {
        component: request.component.clone(),
        profile_digest: profile.profile_digest.clone(),
        implementation_pin: profile.implementation_pin.clone(),
        tool,
        final_answer,
        observation_bound: assembled.observation_bound,
        assembled_input: assembled.text.clone(),
    };
    if request.task.trim().is_empty() {
        return Ok((
            ModelResponse::Action(ModelAction::Unknown {
                reason: "empty_task".to_owned(),
            }),
            trace_base(None, None),
        ));
    }
    let final_on_observation = profile
        .config
        .get("final_on_observation")
        .map(String::as_str)
        != Some("false");
    if assembled.observation_bound && final_on_observation {
        let answer = observation.unwrap_or_default();
        if let Err(error) = validate_tool_return(&profile.output_type, &answer) {
            return Ok((
                ModelResponse::Fault(AdapterFault::IllegalResponse),
                trace_base(None, Some(error.message().to_owned())),
            ));
        }
        return Ok((
            ModelResponse::Action(ModelAction::Final {
                answer: answer.clone(),
            }),
            trace_base(None, Some(answer)),
        ));
    }
    if let Some(historical) = crate::adapter::reusable_historical_result(request) {
        if let Err(error) = validate_tool_return(&profile.output_type, historical) {
            return Ok((
                ModelResponse::Fault(AdapterFault::IllegalResponse),
                trace_base(None, Some(error.message().to_owned())),
            ));
        }
        return Ok((
            ModelResponse::Action(ModelAction::Final {
                answer: historical.to_owned(),
            }),
            trace_base(None, Some(historical.to_owned())),
        ));
    }
    if tool_calls_so_far >= profile.tool_call_limit {
        return Ok((
            ModelResponse::Fault(AdapterFault::Capability),
            trace_base(None, None),
        ));
    }
    let selected = select_tool(profile, &request.task)?;
    if !profile.tool_catalog.iter().any(|name| name == &selected) {
        return Err(CompositionError::new(
            "profile_capability_mismatch",
            format!(
                "profile {} cannot select tool {selected}",
                profile.profile_id
            ),
        ));
    }
    // An optional args template reshapes the consumed task into the bound
    // tool's segment arguments (Round37 durable data chaining). The task is
    // segment-encoded first so upstream envelope characters (`&`, `;`, `%`)
    // cannot break the tool-action envelope or the parameter structure; the
    // tool-side parameter decoder restores the exact original bytes. The
    // template must bind {task}, so the tool always works on the real
    // upstream data rather than a constant impersonating a prior result.
    // DFIR-01A extends the same mechanism with named {input:<name>} slots fed
    // by the orchestration's deterministic multi-input handoff document.
    let composed_args = match profile.config.get("args_template") {
        Some(template) if !template.is_empty() => compose_template_args(template, &request.task)?,
        _ => request.task.clone(),
    };
    Ok((
        ModelResponse::Action(ModelAction::ToolCall {
            tool: selected.clone(),
            args: composed_args,
        }),
        trace_base(Some(selected), None),
    ))
}

fn select_tool(profile: &AdapterProfile, task: &str) -> Result<String, CompositionError> {
    if let (Some(keyword), Some(tool)) = (
        profile.config.get("route_keyword"),
        profile.config.get("route_tool"),
    ) {
        if !keyword.is_empty()
            && task
                .to_ascii_lowercase()
                .contains(&keyword.to_ascii_lowercase())
        {
            return Ok(tool.clone());
        }
    }
    profile.config.get("default_tool").cloned().ok_or_else(|| {
        CompositionError::new(
            "profile_config_rejected",
            "model profile is missing default_tool",
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn validate_schema(
    kind: &str,
    identity: &AdapterIdentity,
    config: &BTreeMap<String, String>,
    tool_catalog: &[String],
    context_fields: &[String],
    input_type: &str,
    output_type: &str,
    prompt_template: &str,
    registry: &AdapterRegistry,
) -> Result<(), CompositionError> {
    if input_type != "string" || output_type != "string" {
        return Err(CompositionError::new(
            "profile_config_rejected",
            "experimental profiles admit string ports only; a JSON string is not a record",
        ));
    }
    if kind == "model" {
        if identity.kind != AdapterKind::Model {
            return Err(CompositionError::new(
                "profile_capability_mismatch",
                "a model profile cannot bind a tool implementation",
            ));
        }
        for key in config.keys() {
            if !MODEL_CONFIG_KEYS.contains(&key.as_str()) {
                return Err(CompositionError::new(
                    "profile_config_rejected",
                    format!("unknown model config key {key}"),
                ));
            }
        }
        let default_tool = config.get("default_tool").ok_or_else(|| {
            CompositionError::new("profile_config_rejected", "default_tool is required")
        })?;
        if !tool_catalog.iter().any(|name| name == default_tool) {
            return Err(CompositionError::new(
                "profile_capability_mismatch",
                format!("default_tool {default_tool} is not in the profile catalog"),
            ));
        }
        if let Some(route_tool) = config.get("route_tool") {
            if !tool_catalog.iter().any(|name| name == route_tool) {
                return Err(CompositionError::new(
                    "profile_capability_mismatch",
                    format!("route_tool {route_tool} is not in the profile catalog"),
                ));
            }
        }
        if let Some(flag) = config.get("final_on_observation") {
            if flag != "true" && flag != "false" {
                return Err(CompositionError::new(
                    "profile_config_rejected",
                    "final_on_observation must be true or false",
                ));
            }
        }
        if let Some(template) = config.get("args_template") {
            validate_args_template(template)?;
        }
        if !prompt_template.contains("{task}") {
            return Err(CompositionError::new(
                "prompt_template_rejected",
                "model prompt template must bind {task}",
            ));
        }
        if !context_fields.iter().any(|name| name == "task") {
            return Err(CompositionError::new(
                "profile_config_rejected",
                "context_fields must include task",
            ));
        }
        for tool in tool_catalog {
            if registry.tool_identities().all(|row| row.id != *tool) {
                return Err(CompositionError::new(
                    "profile_capability_mismatch",
                    format!("tool {tool} is not registered"),
                ));
            }
        }
    } else if identity.kind != AdapterKind::Tool {
        return Err(CompositionError::new(
            "profile_capability_mismatch",
            "a tool profile cannot bind a model implementation",
        ));
    }
    Ok(())
}

fn resolve_identity<'a>(
    registry: &'a AdapterRegistry,
    id: &str,
    kind: &str,
) -> Result<&'a AdapterIdentity, CompositionError> {
    let found = if kind == "model" {
        registry.model_identities().find(|row| row.id == id)
    } else {
        registry.tool_identities().find(|row| row.id == id)
    };
    found.ok_or_else(|| {
        CompositionError::new(
            "profile_implementation_unknown",
            format!("adapter implementation {id} is not registered as {kind}"),
        )
    })
}

fn required_token(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<String, CompositionError> {
    let value = object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| CompositionError::new("profile_rejected", format!("missing {key}")))?;
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(CompositionError::new(
            "profile_rejected",
            format!("{key} must be an ascii token"),
        ));
    }
    Ok(value.to_owned())
}

fn required_version(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<String, CompositionError> {
    let value = object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| CompositionError::new("profile_rejected", format!("missing {key}")))?;
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(CompositionError::new(
            "profile_rejected",
            format!("{key} must be a version token"),
        ));
    }
    Ok(value.to_owned())
}

fn string_map(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<BTreeMap<String, String>, CompositionError> {
    let Some(value) = object.get(key) else {
        return Ok(BTreeMap::new());
    };
    let map = value.as_object().ok_or_else(|| {
        CompositionError::new("profile_rejected", format!("{key} must be an object"))
    })?;
    let mut out = BTreeMap::new();
    for (name, item) in map {
        let text = item.as_str().ok_or_else(|| {
            CompositionError::new(
                "profile_config_rejected",
                format!("config {name} must be a string"),
            )
        })?;
        out.insert(name.clone(), text.to_owned());
    }
    Ok(out)
}

fn string_list(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Vec<String>, CompositionError> {
    let Some(value) = object.get(key) else {
        return Ok(Vec::new());
    };
    let rows = value.as_array().ok_or_else(|| {
        CompositionError::new("profile_rejected", format!("{key} must be an array"))
    })?;
    rows.iter()
        .map(|row| {
            row.as_str().map(str::to_owned).ok_or_else(|| {
                CompositionError::new("profile_rejected", format!("{key} must be strings"))
            })
        })
        .collect()
}
