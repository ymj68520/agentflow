//! Experimental per-node invocation policy and deterministic monotonic time.
//!
//! These are authoring/admission records, not new reducer facts, provider wire
//! fields, HashV1 domains, or runtime commands. A policy can only narrow the
//! implementation/profile/component capabilities that admission already proved.

use crate::adapter::adapter_digest;
use crate::error::CompositionError;
use crate::extension::SideEffectClass;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Distinct deadline vocabularies. Committed turns are never presented as
/// elapsed time, and a local transport timeout is not a provider timeout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeadlineKind {
    /// A bound over committed reducer turns.
    LogicalTurn,
    /// A bound over an injectable monotonic clock.
    Monotonic,
    /// The local transport's own execution window.
    TransportTimeout,
}

impl DeadlineKind {
    /// Stable evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LogicalTurn => "logical_turn",
            Self::Monotonic => "monotonic",
            Self::TransportTimeout => "transport_timeout",
        }
    }
}

/// Manual owner completion, deterministic test injection, or automatic local
/// transport execution. Public run-control APIs cannot claim Transport.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EffectExecutionMode {
    /// Explicit owner completion and explicit settle are required.
    #[default]
    Manual,
    /// Deterministic injection/settle is allowed and visibly labelled as test.
    Test,
    /// The bounded local transport becomes ready without user Settle clicks.
    Automatic,
}

impl EffectExecutionMode {
    /// Stable configuration/evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Test => "test",
            Self::Automatic => "automatic",
        }
    }

    /// Parses the closed mode vocabulary.
    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        match token {
            "manual" => Some(Self::Manual),
            "test" => Some(Self::Test),
            "automatic" => Some(Self::Automatic),
            _ => None,
        }
    }
}

/// The two completion sources a public owner API may explicitly select.
/// Transport completion is internal to the handler/driver boundary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OwnerCompletionSource {
    /// Existing explicit human recovery/completion contract.
    #[default]
    ManualRecovery,
    /// Deterministic test injection; never normal transport evidence.
    DeterministicTest,
}

/// One source-labelled owner completion payload. Exactly one of `output` and
/// `failure` is normally set; an empty pair reads as a refused completion.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnerCompletion {
    /// Succeeded output, when the owner accepts the attempt.
    pub output: Option<String>,
    /// Pinned failure identity, when the owner rejects the attempt.
    pub failure: Option<String>,
    /// Explicit legal public source.
    pub source: OwnerCompletionSource,
}

impl OwnerCompletion {
    /// A manual recovery completion carrying one side of the reply.
    #[must_use]
    pub fn manual(output: Option<String>, failure: Option<String>) -> Self {
        Self {
            output,
            failure,
            source: OwnerCompletionSource::ManualRecovery,
        }
    }

    /// A deterministic test injection carrying one side of the reply.
    #[must_use]
    pub fn test(output: Option<String>, failure: Option<String>) -> Self {
        Self {
            output,
            failure,
            source: OwnerCompletionSource::DeterministicTest,
        }
    }
}

impl OwnerCompletionSource {
    /// Stable evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ManualRecovery => "manual_recovery",
            Self::DeterministicTest => "deterministic_test",
        }
    }
}

/// Cancellation declared by a node. `Forbidden` prevents a new dispatch from
/// claiming that cancellation is safe; it does not rewrite reducer semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancellationPolicy {
    /// Cooperative cancellation may be requested; transport evidence decides
    /// whether the attempt is Cancelled or Unknown.
    Cooperative,
    /// This node must not be automatically cancelled by an autonomous driver.
    Forbidden,
}

impl CancellationPolicy {
    /// Stable evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cooperative => "cooperative",
            Self::Forbidden => "forbidden",
        }
    }
}

/// Retry ceiling for one node. Unknown retry is legal only for a pure operation
/// and remains subject to the reducer's own attempt/recovery contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryConstraint {
    /// Maximum attempt ordinal this node may dispatch (one means no retry).
    pub max_attempts: u32,
    /// Whether an explicit recovery may permit another attempt after Unknown.
    pub retry_unknown: bool,
}

impl Default for RetryConstraint {
    fn default() -> Self {
        Self {
            max_attempts: 1,
            retry_unknown: false,
        }
    }
}

/// One node's sealed invocation restrictions. `None` limits inherit the next
/// narrower enclosing contract; configured numbers are ceilings, not grants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvocationPolicy {
    /// Authoring node id. Occurrences inherit this entry after loop/module lowering.
    pub node_id: String,
    /// Required registered adapter id, when pinned on the node.
    pub adapter_id: Option<String>,
    /// Required profile identity, when pinned on the node.
    pub profile_id: Option<String>,
    /// Exact required profile version.
    pub profile_version: Option<String>,
    /// Logical committed-turn window, distinct from elapsed time.
    pub logical_deadline_turns: Option<u64>,
    /// Maximum time waiting in the local queue before actual execution.
    pub queue_timeout_ms: Option<u64>,
    /// Maximum local transport execution window.
    pub dispatch_timeout_ms: Option<u64>,
    /// Latest boundary for accepting an already-produced completion.
    pub completion_timeout_ms: Option<u64>,
    /// Bound for cooperative cancel/close observation.
    pub cancel_timeout_ms: Option<u64>,
    /// Maximum resolved request bytes.
    pub max_request_bytes: Option<usize>,
    /// Maximum response bytes, further narrowed by existing run/tool limits.
    pub max_response_bytes: Option<usize>,
    /// Stable adapter fault codes this node may surface.
    pub allowed_failures: Vec<String>,
    /// Cooperative cancellation declaration.
    pub cancellation: CancellationPolicy,
    /// Node's side-effect ceiling relative to the implementation declaration.
    pub side_effect: SideEffectClass,
    /// Retry ceiling and Unknown rule.
    pub retry: RetryConstraint,
    /// Maximum simultaneously pending occurrences of this node in one runtime.
    pub max_pending: u32,
    /// Internal experimental digest. Not a formal HashV1 domain.
    pub policy_digest: String,
}

/// Closed policy field vocabulary. An unknown field is rejected, never ignored.
const POLICY_FIELDS: &[&str] = &[
    "adapter_id",
    "profile_id",
    "profile_version",
    "logical_deadline_turns",
    "queue_timeout_ms",
    "dispatch_timeout_ms",
    "completion_timeout_ms",
    "cancel_timeout_ms",
    "max_request_bytes",
    "max_response_bytes",
    "allowed_failures",
    "cancellation",
    "side_effect",
    "max_attempts",
    "retry_unknown",
    "max_pending",
];

impl InvocationPolicy {
    /// Parses one node policy. Unknown fields and non-tightening numeric values
    /// are rejected instead of being ignored.
    pub fn from_value(node_id: &str, value: &Value) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            CompositionError::new("invocation_policy_rejected", "policy must be an object")
        })?;
        for key in object.keys() {
            if !POLICY_FIELDS.contains(&key.as_str()) {
                return Err(CompositionError::new(
                    "invocation_policy_rejected",
                    format!("unknown policy field {key}"),
                ));
            }
        }
        let adapter_id = optional_string(object, "adapter_id")?;
        let profile_id = optional_string(object, "profile_id")?;
        let profile_version = optional_string(object, "profile_version")?;
        if profile_id.is_some() != profile_version.is_some() {
            return Err(CompositionError::new(
                "invocation_policy_rejected",
                "profile_id and profile_version must be declared together",
            ));
        }
        let allowed_failures = string_list(object, "allowed_failures")?;
        let mut seen = BTreeSet::new();
        if allowed_failures.iter().any(|row| !seen.insert(row.clone())) {
            return Err(CompositionError::new(
                "invocation_policy_rejected",
                "allowed_failures contains a duplicate",
            ));
        }
        let cancellation = match object
            .get("cancellation")
            .and_then(Value::as_str)
            .unwrap_or("cooperative")
        {
            "cooperative" => CancellationPolicy::Cooperative,
            "forbidden" => CancellationPolicy::Forbidden,
            other => {
                return Err(CompositionError::new(
                    "invocation_policy_rejected",
                    format!("unknown cancellation policy {other}"),
                ));
            }
        };
        let side_effect = match object
            .get("side_effect")
            .and_then(Value::as_str)
            .unwrap_or("exclusive")
        {
            "pure" => SideEffectClass::Pure,
            "observable" => SideEffectClass::Observable,
            "exclusive" => SideEffectClass::Exclusive,
            other => {
                return Err(CompositionError::new(
                    "invocation_policy_rejected",
                    format!("unknown side_effect {other}"),
                ));
            }
        };
        let max_attempts = optional_u32(object, "max_attempts")?.unwrap_or(1);
        if max_attempts == 0 || max_attempts > 2 {
            return Err(CompositionError::new(
                "invocation_policy_rejected",
                "max_attempts must be one or two under the pinned attempt budget",
            ));
        }
        let retry_unknown = object
            .get("retry_unknown")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if retry_unknown && side_effect != SideEffectClass::Pure {
            return Err(CompositionError::new(
                "invocation_policy_rejected",
                "Unknown retry cannot be declared safe for a non-pure operation",
            ));
        }
        let max_pending = optional_u32(object, "max_pending")?.unwrap_or(1);
        if max_pending == 0 || max_pending > 64 {
            return Err(CompositionError::new(
                "invocation_policy_rejected",
                "max_pending must be in 1..=64",
            ));
        }
        let mut policy = Self {
            node_id: node_id.to_owned(),
            adapter_id,
            profile_id,
            profile_version,
            logical_deadline_turns: optional_positive(object, "logical_deadline_turns")?,
            queue_timeout_ms: optional_positive(object, "queue_timeout_ms")?,
            dispatch_timeout_ms: optional_positive(object, "dispatch_timeout_ms")?,
            completion_timeout_ms: optional_positive(object, "completion_timeout_ms")?,
            cancel_timeout_ms: optional_positive(object, "cancel_timeout_ms")?,
            max_request_bytes: optional_usize(object, "max_request_bytes")?,
            max_response_bytes: optional_usize(object, "max_response_bytes")?,
            allowed_failures,
            cancellation,
            side_effect,
            retry: RetryConstraint {
                max_attempts,
                retry_unknown,
            },
            max_pending,
            policy_digest: String::new(),
        };
        policy.policy_digest = policy_digest(&policy);
        Ok(policy)
    }

    /// Stable experimental JSON used by project save and admission sealing.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "node_id": self.node_id,
            "adapter_id": self.adapter_id,
            "profile_id": self.profile_id,
            "profile_version": self.profile_version,
            "logical_deadline_turns": self.logical_deadline_turns,
            "queue_timeout_ms": self.queue_timeout_ms,
            "dispatch_timeout_ms": self.dispatch_timeout_ms,
            "completion_timeout_ms": self.completion_timeout_ms,
            "cancel_timeout_ms": self.cancel_timeout_ms,
            "max_request_bytes": self.max_request_bytes,
            "max_response_bytes": self.max_response_bytes,
            "allowed_failures": self.allowed_failures,
            "cancellation": self.cancellation.as_str(),
            "side_effect": self.side_effect.as_str(),
            "max_attempts": self.retry.max_attempts,
            "retry_unknown": self.retry.retry_unknown,
            "max_pending": self.max_pending,
        })
    }

    /// Checks the resolved adapter/profile/tool ceilings. A node cannot turn a
    /// broader implementation into a pure/safely retryable operation by decree.
    pub fn validate_binding(
        &self,
        adapter_id: &str,
        profile: Option<&crate::adapter_profile::AdapterProfile>,
        tool: Option<&crate::extension::ToolDefinition>,
    ) -> Result<(), CompositionError> {
        if self
            .adapter_id
            .as_deref()
            .is_some_and(|id| id != adapter_id)
        {
            return Err(CompositionError::new(
                "invocation_policy_upgrade_rejected",
                format!("node {} requires a different adapter", self.node_id),
            ));
        }
        if let Some(profile) = profile {
            if self.profile_id.as_deref().is_some_and(|id| {
                id != profile.profile_id
                    || self.profile_version.as_deref() != Some(profile.profile_version.as_str())
            }) {
                return Err(CompositionError::new(
                    "invocation_policy_upgrade_rejected",
                    format!(
                        "node {} profile identity does not match its seal",
                        self.node_id
                    ),
                ));
            }
            if self
                .allowed_failures
                .iter()
                .any(|failure| !profile.failure_types.contains(failure))
            {
                return Err(CompositionError::new(
                    "invocation_policy_upgrade_rejected",
                    format!("node {} expands the profile failure set", self.node_id),
                ));
            }
        } else if self.profile_id.is_some() {
            return Err(CompositionError::new(
                "invocation_policy_upgrade_rejected",
                format!("node {} names a profile that was not sealed", self.node_id),
            ));
        }
        if let Some(tool) = tool {
            if side_effect_rank(self.side_effect) < side_effect_rank(tool.side_effect) {
                return Err(CompositionError::new(
                    "invocation_policy_upgrade_rejected",
                    format!(
                        "node {} cannot classify {} side effects as {}",
                        self.node_id,
                        tool.side_effect.as_str(),
                        self.side_effect.as_str()
                    ),
                ));
            }
            if self
                .max_request_bytes
                .is_some_and(|limit| limit > tool.max_request_bytes)
            {
                return Err(CompositionError::new(
                    "invocation_policy_upgrade_rejected",
                    format!("node {} expands the tool request limit", self.node_id),
                ));
            }
            if self
                .max_response_bytes
                .is_some_and(|limit| limit > tool.returns.max_bytes)
            {
                return Err(CompositionError::new(
                    "invocation_policy_upgrade_rejected",
                    format!("node {} expands the tool response limit", self.node_id),
                ));
            }
            if !tool.failure_types.is_empty()
                && self
                    .allowed_failures
                    .iter()
                    .any(|failure| !tool.failure_types.contains(failure))
            {
                return Err(CompositionError::new(
                    "invocation_policy_upgrade_rejected",
                    format!(
                        "node {} expands the ToolDefinition failure set",
                        self.node_id
                    ),
                ));
            }
            if let Some(ceiling) = tool.max_execution_ms
                && self
                    .dispatch_timeout_ms
                    .is_some_and(|timeout| timeout > ceiling)
            {
                return Err(CompositionError::new(
                    "invocation_policy_upgrade_rejected",
                    format!(
                        "node {} expands the ToolDefinition dispatch deadline",
                        self.node_id
                    ),
                ));
            }
        }
        Ok(())
    }
}

/// Runtime proof joining one consumed tool input to the exact successful model
/// attempt that produced its slot. The action digest is only a consistency
/// check; occurrence/attempt/port identities carry the authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOriginProof {
    /// Run shared by producer and consumer.
    pub run_id: String,
    /// Actual model occurrence owning the consumed value slot.
    pub model_occurrence: String,
    /// Successful model attempt found in the canonical journal.
    pub model_attempt: u32,
    /// Flattened model node (module instances remain distinct).
    pub model_node_id: String,
    /// Model component whose sealed profile authorizes the action.
    pub model_component: String,
    /// Digest of the consumed action text, not a source identifier.
    pub action_digest: String,
    /// Actual consuming tool occurrence.
    pub tool_occurrence: String,
    /// Consuming tool node.
    pub tool_node_id: String,
    /// Consuming tool attempt.
    pub tool_attempt: u32,
    /// Exact input port/slot consumption position.
    pub input_port: String,
    /// Canonical value slot id.
    pub input_slot: u32,
}

/// Runtime proof joining one model context input to the exact completed tool
/// attempt that produced its value through a direct, unprojected data edge.
/// The separate [`ToolOriginProof`] remains responsible for the model action
/// that produced the tool input; neither proof requires users to copy internal
/// action envelopes onto ordinary data ports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservationConsumerProof {
    /// Run shared by the tool producer and model consumer.
    pub run_id: String,
    /// Model occurrence consuming the observation.
    pub model_occurrence: String,
    /// Model attempt whose resolved context consumes the value.
    pub model_attempt: u32,
    /// Flattened consuming model node.
    pub model_node_id: String,
    /// Consuming model component.
    pub model_component: String,
    /// Actual producing tool occurrence.
    pub tool_occurrence: String,
    /// Producing tool node.
    pub tool_node_id: String,
    /// Successful producing tool attempt.
    pub tool_attempt: u32,
    /// Exact input port, always `context` for this proof.
    pub input_port: String,
    /// Canonical value slot shared by the tool output and model context input.
    pub input_slot: u32,
    /// Digest of the observation payload after its transport prefix is removed.
    pub observation_digest: String,
}

/// Static direct-edge index used to decide whether cross-profile catalog
/// sharing is admissible. A tool is eligible only when every bound consumer
/// node has exactly one unprojected direct Model producer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolProvenanceIndex {
    /// Adapter/tool ids whose complete consumer set is statically provable.
    pub shared_tools: BTreeSet<String>,
    /// Tool nodes with a unique direct model source.
    pub proven_nodes: BTreeSet<String>,
}

impl ToolProvenanceIndex {
    /// Builds the index from the actual flattened authoring edges and bindings.
    #[must_use]
    pub fn from_document(
        document: &crate::document::WorkflowDocument,
        component_adapters: &BTreeMap<String, String>,
    ) -> Self {
        let mut consumers: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
        for node in &document.composition.nodes {
            let crate::model::NodeKind::Tool { component } = &node.kind else {
                continue;
            };
            let Some(adapter_id) = component_adapters.get(component) else {
                continue;
            };
            let incoming = document
                .composition
                .edges
                .iter()
                .filter(|edge| edge.to == node.id && edge.to_port == "in")
                .collect::<Vec<_>>();
            let direct_model = incoming.len() == 1
                && document.composition.nodes.iter().any(|candidate| {
                    candidate.id == incoming[0].from
                        && matches!(candidate.kind, crate::model::NodeKind::Agent { .. })
                })
                && !document
                    .projections
                    .iter()
                    .any(|projection| projection.to == node.id && projection.to_port == "in");
            if direct_model {
                self_insert(&mut consumers, adapter_id.clone(), node.id.clone(), true);
            } else {
                self_insert(&mut consumers, adapter_id.clone(), node.id.clone(), false);
            }
        }
        let mut index = Self::default();
        for (tool, rows) in consumers {
            if !rows.is_empty() && rows.iter().all(|(_, proven)| *proven) {
                index.shared_tools.insert(tool);
            }
            for (node, proven) in rows {
                if proven {
                    index.proven_nodes.insert(node);
                }
            }
        }
        index
    }
}

fn self_insert(
    map: &mut BTreeMap<String, Vec<(String, bool)>>,
    tool: String,
    node: String,
    proven: bool,
) {
    map.entry(tool).or_default().push((node, proven));
}

/// Digest of one policy, using the existing non-HashV1 internal helper.
#[must_use]
pub fn policy_digest(policy: &InvocationPolicy) -> String {
    adapter_digest(&policy.canonical_json())
}

/// Digest over the complete node policy map. This joins the existing compile
/// admission snapshot; it is not a new formal domain or plan wire field.
#[must_use]
pub fn policy_map_digest(policies: &BTreeMap<String, InvocationPolicy>) -> String {
    adapter_digest(&json!({
        "format": "agentflow.invocation-policy-seal.experimental",
        "format_version": 1,
        "policies": policies.values().map(InvocationPolicy::canonical_json).collect::<Vec<_>>(),
    }))
}

/// Validates that every policy belongs to exactly one invoke node.
pub fn validate_policy_nodes(
    composition: &crate::model::Composition,
    policies: &BTreeMap<String, InvocationPolicy>,
) -> Result<(), CompositionError> {
    let mut invokes = BTreeSet::new();
    for node in &composition.nodes {
        if matches!(
            node.kind,
            crate::model::NodeKind::Agent { .. } | crate::model::NodeKind::Tool { .. }
        ) {
            invokes.insert(node.id.as_str());
        }
    }
    for (node_id, policy) in policies {
        if node_id != &policy.node_id || !invokes.contains(node_id.as_str()) {
            return Err(CompositionError::new(
                "invocation_policy_rejected",
                format!("policy node {node_id} is not a unique model/tool node"),
            ));
        }
    }
    Ok(())
}

/// Parses the experimental top-level policy array.
pub fn parse_policy_map(
    value: Option<&Value>,
) -> Result<BTreeMap<String, InvocationPolicy>, CompositionError> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    let rows = value.as_array().ok_or_else(|| {
        CompositionError::new(
            "invocation_policy_rejected",
            "invocation_policies must be an array",
        )
    })?;
    let mut policies = BTreeMap::new();
    for row in rows {
        let object = row.as_object().ok_or_else(|| {
            CompositionError::new("invocation_policy_rejected", "policy row must be an object")
        })?;
        let node_id = object
            .get("node_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                CompositionError::new("invocation_policy_rejected", "missing node_id")
            })?;
        let mut body = Map::new();
        for (key, value) in object {
            if key != "node_id" && key != "policy_digest" {
                body.insert(key.clone(), value.clone());
            }
        }
        let policy = InvocationPolicy::from_value(node_id, &Value::Object(body))?;
        if let Some(claimed) = object.get("policy_digest").and_then(Value::as_str) {
            if claimed != policy.policy_digest {
                return Err(CompositionError::new(
                    "invocation_policy_rejected",
                    format!("policy digest mismatch for {node_id}"),
                ));
            }
        }
        if policies.insert(node_id.to_owned(), policy).is_some() {
            return Err(CompositionError::new(
                "invocation_policy_rejected",
                format!("duplicate policy for {node_id}"),
            ));
        }
    }
    Ok(policies)
}

/// Cloneable monotonic time source. Manual time advances only under test
/// control; System uses Instant and never wall-clock time.
#[derive(Debug, Clone)]
pub enum MonotonicClock {
    /// Process-local monotonic elapsed milliseconds.
    System(Arc<Instant>),
    /// Deterministic injectable milliseconds.
    Manual(Arc<Mutex<u64>>),
}

impl MonotonicClock {
    /// A new system monotonic clock.
    #[must_use]
    pub fn system() -> Self {
        Self::System(Arc::new(Instant::now()))
    }

    /// A manual clock and its independent control handle.
    #[must_use]
    pub fn manual(start_ms: u64) -> (Self, ManualClockHandle) {
        let value = Arc::new(Mutex::new(start_ms));
        (Self::Manual(Arc::clone(&value)), ManualClockHandle(value))
    }

    /// Current monotonic milliseconds. A poisoned manual clock saturates at the
    /// largest representable instant, failing every finite deadline closed.
    #[must_use]
    pub fn now_ms(&self) -> u64 {
        match self {
            Self::System(start) => u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            Self::Manual(value) => value.lock().map_or(u64::MAX, |value| *value),
        }
    }
}

/// Test/operator control for a manual monotonic clock. No sleeping is needed.
#[derive(Debug, Clone)]
pub struct ManualClockHandle(Arc<Mutex<u64>>);

impl ManualClockHandle {
    /// Advances time monotonically; regression is rejected.
    pub fn advance(&self, delta_ms: u64) -> Result<u64, CompositionError> {
        let mut value = self.0.lock().map_err(|_| {
            CompositionError::new("monotonic_clock_poisoned", "manual clock lock poisoned")
        })?;
        *value = value.saturating_add(delta_ms);
        Ok(*value)
    }

    /// Current value for deterministic assertions.
    pub fn now_ms(&self) -> Result<u64, CompositionError> {
        self.0.lock().map(|value| *value).map_err(|_| {
            CompositionError::new("monotonic_clock_poisoned", "manual clock lock poisoned")
        })
    }
}

const fn side_effect_rank(class: SideEffectClass) -> u8 {
    match class {
        SideEffectClass::Pure => 0,
        SideEffectClass::Observable => 1,
        SideEffectClass::Exclusive => 2,
    }
}

fn optional_string(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<String>, CompositionError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if !value.is_empty() => Ok(Some(value.clone())),
        _ => Err(CompositionError::new(
            "invocation_policy_rejected",
            format!("{key} must be a non-empty string"),
        )),
    }
}

fn optional_positive(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<u64>, CompositionError> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .filter(|value| *value > 0)
            .map(Some)
            .ok_or_else(|| {
                CompositionError::new(
                    "invocation_policy_rejected",
                    format!("{key} must be a positive u64"),
                )
            }),
    }
}

fn optional_u32(object: &Map<String, Value>, key: &str) -> Result<Option<u32>, CompositionError> {
    optional_positive(object, key)?
        .map(|value| {
            u32::try_from(value).map_err(|_| {
                CompositionError::new(
                    "invocation_policy_rejected",
                    format!("{key} does not fit u32"),
                )
            })
        })
        .transpose()
}

fn optional_usize(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<usize>, CompositionError> {
    optional_positive(object, key)?
        .map(|value| {
            usize::try_from(value).map_err(|_| {
                CompositionError::new(
                    "invocation_policy_rejected",
                    format!("{key} does not fit usize"),
                )
            })
        })
        .transpose()
}

fn string_list(object: &Map<String, Value>, key: &str) -> Result<Vec<String>, CompositionError> {
    match object.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(rows)) => rows
            .iter()
            .map(|row| {
                row.as_str()
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        CompositionError::new(
                            "invocation_policy_rejected",
                            format!("{key} must contain non-empty strings"),
                        )
                    })
            })
            .collect(),
        _ => Err(CompositionError::new(
            "invocation_policy_rejected",
            format!("{key} must be an array"),
        )),
    }
}
