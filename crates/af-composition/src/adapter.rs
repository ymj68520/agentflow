//! Deterministic local model and tool adapters (INTERNAL / NON-WIRE).
//!
//! Adapters give the deterministic local models and tools an explicit, typed
//! execution surface that is independent of the concrete `SimulatedComponent`
//! behavior strings in [`crate::document`]. They exist to make a future real
//! provider integration a substitution behind a stable contract, without
//! changing the frozen execution path:
//!
//! ```text
//! ModelRequest / ToolRequest  (typed, internal)
//!   → ModelAdapter / ToolAdapter trait (identity + version + contract pin)
//!   → ModelResponse / ToolResult (structured action / observation / fault)
//!   → mapped onto the SAME string envelopes the reducer already evaluates
//!   → AdapterHandler: InvocationHandler
//!   → the existing RunDriver proposal/commit/reducer path (unchanged)
//! ```
//!
//! # Boundaries
//!
//! * No new opcode, journal event, HashV1 domain, plan wire ABI or reducer.
//!   The reducer still sees the historical `action=tool|final|unknown`
//!   envelopes and the same SELECT ordinals (1 tool, 2 final, 3 unknown).
//! * Every adapter is deterministic, local and offline. There is no network,
//!   no shell, no real provider and no fabricated token metering. A "timeout"
//!   or "cancelled" outcome is a deterministic configured fault, not an async
//!   runtime event.
//! * An adapter's identity binds an exact implementation digest. Re-registering
//!   the same id/version with a different digest is refused, and the
//!   [`AdapterSnapshot`] is re-checked before execution, so an implementation
//!   can never be silently swapped under a stable name.
//! * Digests are plain internal SHA-256 values
//!   ([`af_durability::journal::internal_sha2`]), not HashV1 domains and not
//!   production component-contract digests.

use crate::document::{OwnedSimulator, SimulatedComponent};
use crate::envelope::{final_answer, parser_ordinal, tool_action};
use crate::error::CompositionError;
use crate::execute::{
    CancelDisposition, DeferredOutcome, EffectCommandContext, EffectDispatchPermit,
    EffectExecutionParticipant, EffectExecutionStep, EffectOccupancyPermit, InvocationHandler,
    InvocationReply, InvocationRequest, PollOutcome,
};
use af_durability::journal::internal_sha2;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Specification id every adapter failure pin is namespaced under. These are
/// deterministic test-semantic failures, not production provider errors.
pub const ADAPTER_SPEC_ID: &str = "agentflow.test.semantic@1";
/// Format token for the adapter assembly snapshot (internal, non-wire).
pub const ADAPTER_SNAPSHOT_SCHEMA: &str = "adapter-assembly-snapshot-v1";
/// Experimental contract-pin prefix, parallel to `experimental-sim/...`.
pub const ADAPTER_PIN_PREFIX: &str = "experimental-adapter";

/// Stable failure pin for a deterministic adapter timeout fault.
pub const ADAPTER_TIMEOUT_FAILURE: &str = "agentflow.test.semantic@1/AdapterTimeout";
/// Stable failure pin for a cooperative cancellation observed at the adapter.
pub const ADAPTER_CANCELLED_FAILURE: &str = "agentflow.test.semantic@1/AdapterCancelled";
/// Stable failure pin for an adapter response that is not a legal action.
pub const ADAPTER_ILLEGAL_RESPONSE_FAILURE: &str =
    "agentflow.test.semantic@1/AdapterIllegalResponse";
/// Stable failure pin for typed input that fails parameter validation.
pub const ADAPTER_BAD_PARAMETERS_FAILURE: &str = "agentflow.test.semantic@1/AdapterBadParameters";
/// Stable failure pin for an unrecognized model action / tool response.
pub const ADAPTER_UNKNOWN_FAILURE: &str = "agentflow.test.semantic@1/AdapterUnknown";
/// Stable failure pin for a tool the bound adapter is not capable of invoking.
pub const ADAPTER_CAPABILITY_FAILURE: &str = "agentflow.test.semantic@1/AdapterCapability";
/// Stable failure pin when the exact same attempt is completed a second time.
pub const ADAPTER_DUPLICATE_FAILURE: &str = "agentflow.test.semantic@1/AdapterDuplicateCompletion";
/// Stable failure pin when one attempt is re-completed with different input
/// content. This is a conflict, never a second legitimate invocation.
pub const ADAPTER_ATTEMPT_CONFLICT_FAILURE: &str =
    "agentflow.test.semantic@1/AdapterAttemptConflict";
/// Stable failure pin when a result exceeds the declared output limit.
pub const ADAPTER_OUTPUT_LIMIT_FAILURE: &str = "agentflow.test.semantic@1/AdapterOutputLimit";

/// Whether an adapter drives a model (agent role) or a tool (tool role).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterKind {
    /// A model adapter, invoked from an `agent`-role composition node.
    Model,
    /// A tool adapter, invoked from a `tool`-role composition node.
    Tool,
}

impl AdapterKind {
    /// Stable token for JSON and evidence rows.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Tool => "tool",
        }
    }

    fn role(self) -> &'static str {
        match self {
            Self::Model => "agent",
            Self::Tool => "tool",
        }
    }
}

/// Classified, deterministic adapter faults. Every variant maps to a stable
/// pinned failure identity rather than an ad-hoc string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterFault {
    /// A deterministic timeout configured for testing, not a real timer.
    Timeout,
    /// Cooperative cancellation reached the adapter before completion.
    Cancelled,
    /// The adapter produced a response that is not a legal structured action.
    IllegalResponse,
    /// Typed parameters failed validation.
    BadParameters,
    /// An unrecognized action or response, classified fail-closed.
    Unknown,
    /// The requested capability/tool is outside the adapter's allowlist.
    Capability,
    /// One attempt was re-completed with different input content.
    AttemptConflict,
    /// A result exceeded the declared output byte limit.
    OutputLimit,
}

impl AdapterFault {
    /// Stable machine code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Timeout => "adapter_timeout",
            Self::Cancelled => "adapter_cancelled",
            Self::IllegalResponse => "adapter_illegal_response",
            Self::BadParameters => "adapter_bad_parameters",
            Self::Unknown => "adapter_unknown",
            Self::Capability => "adapter_capability_refused",
            Self::AttemptConflict => "adapter_attempt_conflict",
            Self::OutputLimit => "adapter_output_limit",
        }
    }

    /// The pinned failure identity reported through [`InvocationReply::Failed`].
    #[must_use]
    pub const fn failure_pin(self) -> &'static str {
        match self {
            Self::Timeout => ADAPTER_TIMEOUT_FAILURE,
            Self::Cancelled => ADAPTER_CANCELLED_FAILURE,
            Self::IllegalResponse => ADAPTER_ILLEGAL_RESPONSE_FAILURE,
            Self::BadParameters => ADAPTER_BAD_PARAMETERS_FAILURE,
            Self::Unknown => ADAPTER_UNKNOWN_FAILURE,
            Self::Capability => ADAPTER_CAPABILITY_FAILURE,
            Self::AttemptConflict => ADAPTER_ATTEMPT_CONFLICT_FAILURE,
            Self::OutputLimit => ADAPTER_OUTPUT_LIMIT_FAILURE,
        }
    }
}

/// A structured model action. This is the typed projection of the historical
/// `key=value` action envelope; it never reaches the semantic IR as a new value
/// kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelAction {
    /// The model chose to invoke a tool with typed arguments.
    ToolCall {
        /// Allowed tool name.
        tool: String,
        /// Tool argument string.
        args: String,
    },
    /// The model produced the terminal final answer.
    Final {
        /// Final answer text.
        answer: String,
    },
    /// The model could not produce a legal action; the run takes the fail-closed
    /// unknown branch rather than guessing.
    Unknown {
        /// Why the action could not be classified.
        reason: String,
    },
}

impl ModelAction {
    /// Renders the action onto the exact historical envelope string the reducer
    /// SELECT evaluates. Unknown actions keep the `action=unknown` shape so
    /// [`parser_ordinal`] classifies them as ordinal 3.
    #[must_use]
    pub fn to_envelope(&self) -> String {
        match self {
            Self::ToolCall { tool, args } => tool_action(tool, args),
            Self::Final { answer } => final_answer(answer),
            Self::Unknown { reason } => format!("action=unknown&reason={reason}"),
        }
    }
}

/// A typed model invocation request. Built from one reducer INVOKE attempt, so
/// the context↔invocation binding is the reducer occurrence, not adapter state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRequest {
    /// Stable per-attempt correlation id (`<node_id>#<attempt>`).
    pub invocation_id: String,
    /// Composition component name that owns the node.
    pub component: String,
    /// The agent-role node id requesting the model decision.
    pub agent_id: String,
    /// The task input (`in` port).
    pub task: String,
    /// The assembled transcript (`context` port); historical material stays
    /// available here but is never, by itself, proof of a current observation.
    pub context: String,
    /// Current-Run observation proven by run/component/action/tool occurrence
    /// and attempt evidence in the dispatching handler.
    pub current_observation: Option<String>,
    /// Explicitly historical result carried by a valid AFINT1 Followup. It may
    /// be reused only when the current user input is not a new parameter task.
    pub historical_result: Option<String>,
    /// Reducer attempt ordinal.
    pub attempt: u32,
    /// Reducer occurrence key of this attempt (Round25 goal §八): the
    /// identity provider-driven adapters bind their open tool calls to, so
    /// an observation completion can only be consumed by the exact chain
    /// that emitted the call.
    pub occurrence: String,
    /// Capability tokens bound to this invocation.
    pub capabilities: Vec<String>,
    /// Run-scoped conversation scope stamped by the dispatching handler.
    /// Provider-driven adapters use it to keep one conversation ledger per
    /// run; deterministic adapters ignore it. Empty on unscoped direct calls.
    pub conversation: String,
}

/// Byte measurements of the actual internal ModelRequest fields. This is not a
/// provider wire encoding or a claim that a context body cap covers the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelRequestBytes {
    /// Raw task port bytes.
    pub task_bytes: usize,
    /// Context port bytes (AFCTX1 bytes when that envelope is used).
    pub context_bytes: usize,
    /// Sum of every scalar field and capability token in the final request.
    pub model_request_bytes: usize,
}

impl ModelRequest {
    /// Measures the final internal request after all port bindings are resolved.
    #[must_use]
    pub fn byte_observation(&self) -> ModelRequestBytes {
        let model_request_bytes = self.invocation_id.len()
            + self.component.len()
            + self.agent_id.len()
            + self.task.len()
            + self.context.len()
            + self.current_observation.as_ref().map_or(0, String::len)
            + self.historical_result.as_ref().map_or(0, String::len)
            + self.attempt.to_string().len()
            + self.conversation.len()
            + self.capabilities.iter().map(String::len).sum::<usize>();
        ModelRequestBytes {
            task_bytes: self.task.len(),
            context_bytes: self.context.len(),
            model_request_bytes,
        }
    }
}

/// Returns the explicitly historical result only for a conversational
/// Followup. A new structured task document — a parameter document, a
/// `json:`-prefixed JSON document or a bare JSON object/array — always goes
/// through real tool admission on its own input instead of silently reusing
/// history, including malformed documents that must be refused at the
/// dispatch boundary (AF-B17).
pub(crate) fn reusable_historical_result(request: &ModelRequest) -> Option<&str> {
    if crate::structured::structured_task_document(&request.task) {
        None
    } else {
        request.historical_result.as_deref()
    }
}

/// A typed model response: either a structured next action or a classified fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelResponse {
    /// The model decided the next structured action.
    Action(ModelAction),
    /// A deterministic adapter fault.
    Fault(AdapterFault),
}

/// A typed tool invocation request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRequest {
    /// Stable per-attempt correlation id (`<node_id>#<attempt>`).
    pub invocation_id: String,
    /// Composition component name that owns the node.
    pub component: String,
    /// The tool the model selected.
    pub tool: String,
    /// Typed argument string.
    pub args: String,
    /// Assembled transcript available to the tool.
    pub context: String,
    /// Reducer attempt ordinal.
    pub attempt: u32,
}

/// A typed tool result: a structured observation that re-enters the model
/// context, or a classified fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolResult {
    /// The tool produced an observation. Rendered with the `obs=` prefix so the
    /// next model turn can observe it on the context port.
    Observation {
        /// Observation payload (without the `obs=` transport prefix).
        observation: String,
    },
    /// A deterministic adapter fault.
    Fault(AdapterFault),
}

impl ToolResult {
    /// Renders the observation onto the historical `obs=<tool>:<value>` shape.
    #[must_use]
    pub fn to_envelope(&self, tool: &str) -> String {
        match self {
            Self::Observation { observation } => format!("obs={tool}:{observation}"),
            Self::Fault { .. } => String::new(),
        }
    }
}

/// The stable identity of one adapter implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterIdentity {
    /// Adapter name referenced by component bindings.
    pub id: String,
    /// Exact immutable version token.
    pub version: String,
    /// Experimental contract pin (`experimental-adapter/<id>@<version>`).
    pub contract_pin: String,
    /// Model or tool.
    pub kind: AdapterKind,
    /// Internal digest over the implementation and its deterministic config.
    pub implementation_digest: String,
    /// Declared capability tokens.
    pub capabilities: Vec<String>,
}

impl AdapterIdentity {
    /// Builds the canonical contract pin for an id/version pair.
    #[must_use]
    pub fn pin_for(id: &str, version: &str) -> String {
        format!("{ADAPTER_PIN_PREFIX}/{id}@{version}")
    }

    /// Stable JSON row used inside the registry digest and evidence exports.
    #[must_use]
    pub fn canonical_json(&self) -> Value {
        json!({
            "id": self.id,
            "version": self.version,
            "contract_pin": self.contract_pin,
            "kind": self.kind.as_str(),
            "implementation_digest": self.implementation_digest,
            "capabilities": self.capabilities,
        })
    }
}

/// Computes the internal implementation digest for one deterministic adapter
/// configuration. The input is the adapter's stable, canonical config JSON.
#[must_use]
pub fn adapter_digest(canonical_config: &Value) -> String {
    hex_bytes(&internal_sha2(canonical_config.to_string().as_bytes()))
}

fn hex_bytes(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[usize::from(byte >> 4)] as char);
        encoded.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    encoded
}

/// Encodes identifier segments into one collision-free composite key. Every
/// segment is length-prefixed, so no separator inside a segment can split it
/// or alias with a differently shaped pair. This replaces the historical
/// unescaped `node#attempt` and `a|b|c` joins: an id containing `#` or `|`
/// can no longer forge another invocation's identity.
#[must_use]
pub fn invocation_key(parts: &[&str]) -> String {
    let mut key = String::new();
    for part in parts {
        key.push_str(&part.len().to_string());
        key.push(':');
        key.push_str(part);
        key.push('/');
    }
    key
}

/// The stable internal SHA-256 digest of one request's resolved inputs. Used
/// for attempt-conflict detection and call-fact evidence; this is not a
/// HashV1 domain value.
#[must_use]
pub fn request_digest(inputs: &BTreeMap<String, String>) -> String {
    let mut pairs: Vec<(&String, &String)> = inputs.iter().collect();
    pairs.sort_by(|left, right| left.0.cmp(right.0));
    let canonical = pairs
        .iter()
        .map(|(key, value)| invocation_key(&[key, value]))
        .collect::<String>();
    hex_bytes(&internal_sha2(canonical.as_bytes()))
}

/// A model adapter: turns a typed request into a deterministic structured
/// decision. Implementations must be pure functions of the request and their
/// own immutable configuration; the decision must not be pre-scripted per test
/// round. The method takes `&self` so an adapter holds no hidden per-call
/// mutable state — any sequencing (for example a fault on the first attempt)
/// must derive from the request's reducer-assigned attempt ordinal, which keeps
/// replay byte-identical. A future real provider client is itself shared behind
/// `&self` (its connection/session state is internal to that client).
pub trait ModelAdapter: Send + Sync {
    /// The stable identity (including the implementation digest).
    fn identity(&self) -> &AdapterIdentity;
    /// Deterministically decides the next model action or reports a fault.
    fn invoke(&self, request: &ModelRequest) -> ModelResponse;
    /// Profile-constrained execution hook. A sealed profile is the parameter,
    /// permission, budget and response-constraint layer — never a replacement
    /// for the adapter's own business execution. Adapters that genuinely
    /// execute under a profile return `Some(response)`; every other adapter
    /// keeps the deterministic profile decision path unchanged.
    fn invoke_with_profile(
        &self,
        request: &ModelRequest,
        profile: &crate::adapter_profile::AdapterProfile,
        tool_executions: u32,
    ) -> Option<ModelResponse> {
        let _ = (request, profile, tool_executions);
        None
    }
    /// Releases the adapter-owned per-run resources of one terminal run
    /// scope. Committed journal facts and call evidence are never touched:
    /// only the adapter's live conversation state is reclaimed.
    fn release_run(&self, run_scope: &str) {
        let _ = run_scope;
    }
    /// Read-only observation evidence: how many live per-run resource scopes
    /// this adapter currently holds, when it tracks a countable set. This
    /// never mutates adapter state, never executes business logic and never
    /// touches journal facts; terminal release ([`Self::release_run`]) is
    /// what shrinks the count. The default reports an untracked adapter.
    fn live_resource_scopes(&self) -> Option<usize> {
        None
    }
    /// Read-only prompt/context/snapshot binding evidence for admission.
    /// Model adapters without such configuration return None.
    fn dependency_evidence(&self) -> Option<Value> {
        None
    }
}

/// A tool adapter: turns a typed request into a deterministic observation, with
/// the same interior-immutability and replay rules as [`ModelAdapter`].
pub trait ToolAdapter: Send + Sync {
    /// The stable identity (including the implementation digest).
    fn identity(&self) -> &AdapterIdentity;
    /// Deterministically executes the tool or reports a fault. No side effects.
    fn invoke(&self, request: &ToolRequest) -> ToolResult;
}

// ---------------------------------------------------------------------------
// Deterministic local model adapters (two independently implemented policies)
// ---------------------------------------------------------------------------

/// The context-driven ReAct model. It is a pure function of the task and the
/// assembled transcript: an empty task yields an unknown action, a transcript
/// that already carries an observation yields the terminal final answer, and
/// otherwise the task is dispatched to the configured default tool. The test
/// never specifies the per-round branch — the model decides from context, so a
/// real tool observation changes the next round's decision.
#[derive(Debug, Clone)]
pub struct ReactiveModelAdapter {
    identity: AdapterIdentity,
    default_tool: String,
    /// Tools this model is allowed to select. An empty list allows the default.
    tool_allowlist: Vec<String>,
}

impl ReactiveModelAdapter {
    /// Creates the adapter with an exact version and default tool.
    ///
    /// # Errors
    /// [`CompositionError`] when the id/version/pin are inconsistent.
    pub fn new(id: &str, version: &str, default_tool: &str) -> Result<Self, CompositionError> {
        Self::with_allowlist(id, version, default_tool, Vec::new())
    }

    /// Creates the adapter with an explicit tool capability allowlist.
    ///
    /// # Errors
    /// [`CompositionError`] for an empty id/version or pin mismatch.
    pub fn with_allowlist(
        id: &str,
        version: &str,
        default_tool: &str,
        tool_allowlist: Vec<String>,
    ) -> Result<Self, CompositionError> {
        if id.trim().is_empty() || version.trim().is_empty() {
            return Err(CompositionError::new(
                "adapter_identity_rejected",
                "adapter id and version must not be empty",
            ));
        }
        let pin = AdapterIdentity::pin_for(id, version);
        let canonical = json!({
            "adapter": "reactive_model",
            "id": id,
            "version": version,
            "default_tool": default_tool,
            "tool_allowlist": tool_allowlist,
        });
        let identity = AdapterIdentity {
            id: id.to_owned(),
            version: version.to_owned(),
            contract_pin: pin,
            kind: AdapterKind::Model,
            implementation_digest: adapter_digest(&canonical),
            capabilities: vec!["model_invocation".to_owned()],
        };
        Ok(Self {
            identity,
            default_tool: default_tool.to_owned(),
            tool_allowlist,
        })
    }

    /// The tool a first (observation-free) turn selects.
    #[must_use]
    pub fn default_tool(&self) -> &str {
        &self.default_tool
    }
}

impl ModelAdapter for ReactiveModelAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ModelRequest) -> ModelResponse {
        if request.task.trim().is_empty() {
            return ModelResponse::Action(ModelAction::Unknown {
                reason: "empty_task".to_owned(),
            });
        }
        // Only a proven current-Run observation completes the tool loop. An
        // explicitly historical result may answer a natural-language Followup,
        // but can never satisfy a new parameter document.
        if let Some(observation) = &request.current_observation {
            return ModelResponse::Action(ModelAction::Final {
                answer: observation.clone(),
            });
        }
        if let Some(historical) = reusable_historical_result(request) {
            return ModelResponse::Action(ModelAction::Final {
                answer: historical.to_owned(),
            });
        }
        let tool = if self.default_tool.is_empty() {
            "search"
        } else {
            &self.default_tool
        };
        if !self.tool_allowlist.is_empty() && !self.tool_allowlist.iter().any(|name| name == tool) {
            return ModelResponse::Fault(AdapterFault::Capability);
        }
        ModelResponse::Action(ModelAction::ToolCall {
            tool: tool.to_owned(),
            args: request.task.clone(),
        })
    }
}

/// Deterministic task-final model for persistent assistants whose contract is
/// to return the actual task text instead of inventing a tool call. It shares
/// the same typed ModelAdapter/Profile/Worker path as every other local model.
#[derive(Debug, Clone)]
pub struct FinalTaskModelAdapter {
    identity: AdapterIdentity,
}

impl FinalTaskModelAdapter {
    /// Creates the adapter with an exact implementation identity.
    pub fn new(id: &str, version: &str) -> Result<Self, CompositionError> {
        if id.trim().is_empty() || version.trim().is_empty() {
            return Err(CompositionError::new(
                "adapter_identity_rejected",
                "adapter id and version must not be empty",
            ));
        }
        let canonical = json!({"adapter": "final_task_model", "id": id, "version": version});
        Ok(Self {
            identity: AdapterIdentity {
                id: id.to_owned(),
                version: version.to_owned(),
                contract_pin: AdapterIdentity::pin_for(id, version),
                kind: AdapterKind::Model,
                implementation_digest: adapter_digest(&canonical),
                capabilities: vec!["model_invocation".to_owned()],
            },
        })
    }

    fn final_response(request: &ModelRequest) -> ModelResponse {
        if request.task.trim().is_empty() {
            return ModelResponse::Action(ModelAction::Unknown {
                reason: "empty_task".to_owned(),
            });
        }
        if let Some(observation) = &request.current_observation {
            return ModelResponse::Action(ModelAction::Final {
                answer: observation.clone(),
            });
        }
        ModelResponse::Action(ModelAction::Final {
            answer: request.task.clone(),
        })
    }
}

impl ModelAdapter for FinalTaskModelAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ModelRequest) -> ModelResponse {
        Self::final_response(request)
    }

    fn invoke_with_profile(
        &self,
        request: &ModelRequest,
        _profile: &crate::adapter_profile::AdapterProfile,
        _tool_executions: u32,
    ) -> Option<ModelResponse> {
        Some(Self::final_response(request))
    }
}

/// One ordered rule of the policy model: when the task contains `keyword`,
/// emit the associated action. Rules are evaluated in declared order and the
/// first match wins. This is a second, independently implemented deterministic
/// policy — it does not share the reactive model's observation rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRule {
    /// Lower-cased substring matched against the task.
    pub keyword: String,
    /// Action emitted on match.
    pub action: ModelAction,
}

/// A deterministic keyword-policy model. It selects an action from an ordered
/// rule table and falls back to the default tool when no rule matches. Like the
/// reactive adapter it is local, deterministic and never round-scripted.
#[derive(Debug, Clone)]
pub struct PolicyModelAdapter {
    identity: AdapterIdentity,
    rules: Vec<PolicyRule>,
    default_tool: String,
}

impl PolicyModelAdapter {
    /// Creates the policy adapter with an ordered rule table.
    ///
    /// # Errors
    /// [`CompositionError`] for an empty id/version or an empty rule keyword.
    pub fn new(
        id: &str,
        version: &str,
        rules: Vec<PolicyRule>,
        default_tool: &str,
    ) -> Result<Self, CompositionError> {
        if id.trim().is_empty() || version.trim().is_empty() {
            return Err(CompositionError::new(
                "adapter_identity_rejected",
                "adapter id and version must not be empty",
            ));
        }
        for rule in &rules {
            if rule.keyword.trim().is_empty() {
                return Err(CompositionError::new(
                    "adapter_policy_rejected",
                    "a policy rule keyword must not be empty",
                ));
            }
        }
        let pin = AdapterIdentity::pin_for(id, version);
        let rule_rows: Vec<Value> = rules
            .iter()
            .map(|rule| {
                json!({
                    "keyword": rule.keyword,
                    "envelope": rule.action.to_envelope(),
                })
            })
            .collect();
        let canonical = json!({
            "adapter": "policy_model",
            "id": id,
            "version": version,
            "rules": rule_rows,
            "default_tool": default_tool,
        });
        let identity = AdapterIdentity {
            id: id.to_owned(),
            version: version.to_owned(),
            contract_pin: pin,
            kind: AdapterKind::Model,
            implementation_digest: adapter_digest(&canonical),
            capabilities: vec!["model_invocation".to_owned()],
        };
        Ok(Self {
            identity,
            rules,
            default_tool: default_tool.to_owned(),
        })
    }
}

impl ModelAdapter for PolicyModelAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ModelRequest) -> ModelResponse {
        if request.task.trim().is_empty() {
            return ModelResponse::Action(ModelAction::Unknown {
                reason: "empty_task".to_owned(),
            });
        }
        let lowered = request.task.to_lowercase();
        for rule in &self.rules {
            if lowered.contains(&rule.keyword.to_lowercase()) {
                return ModelResponse::Action(rule.action.clone());
            }
        }
        ModelResponse::Action(ModelAction::ToolCall {
            tool: self.default_tool.clone(),
            args: request.task.clone(),
        })
    }
}

// ---------------------------------------------------------------------------
// Deterministic local tool adapters
// ---------------------------------------------------------------------------

/// A deterministic echo/prefix tool. Its observation is a stable prefix applied
/// to the arguments, optionally including the transcript.
#[derive(Debug, Clone)]
pub struct EchoToolAdapter {
    identity: AdapterIdentity,
    prefix: String,
}

impl EchoToolAdapter {
    /// Creates an echo tool with a non-empty id/version and a prefix.
    ///
    /// # Errors
    /// [`CompositionError`] when the identity fields are empty.
    pub fn new(id: &str, version: &str, prefix: &str) -> Result<Self, CompositionError> {
        let mut identity = tool_identity(id, version, "echo_tool", &json!({ "prefix": prefix }))?;
        // Echo is a deterministic pure-data implementation; declaring the
        // effect allows Skill admission to verify it instead of using unknown.
        identity.capabilities.push("effect:pure".to_owned());
        identity
            .capabilities
            .push("host:in-process-worker".to_owned());
        Ok(Self {
            identity,
            prefix: prefix.to_owned(),
        })
    }
}

impl ToolAdapter for EchoToolAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ToolRequest) -> ToolResult {
        if request.args.trim().is_empty() {
            return ToolResult::Fault(AdapterFault::BadParameters);
        }
        let observation = if self.prefix.is_empty() {
            request.args.clone()
        } else {
            format!("{}:{}", self.prefix, request.args)
        };
        ToolResult::Observation { observation }
    }
}

/// A deterministic table-lookup tool. Missing keys fail closed with a pinned
/// unknown fault rather than inventing a value.
#[derive(Debug, Clone)]
pub struct LookupToolAdapter {
    identity: AdapterIdentity,
    table: BTreeMap<String, String>,
}

impl LookupToolAdapter {
    /// Creates a lookup tool from a deterministic key/value table.
    ///
    /// # Errors
    /// [`CompositionError`] when the identity fields are empty.
    pub fn new(
        id: &str,
        version: &str,
        table: BTreeMap<String, String>,
    ) -> Result<Self, CompositionError> {
        let identity = tool_identity(id, version, "lookup_tool", &json!({ "table": table }))?;
        Ok(Self { identity, table })
    }
}

impl ToolAdapter for LookupToolAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ToolRequest) -> ToolResult {
        if request.args.trim().is_empty() {
            return ToolResult::Fault(AdapterFault::BadParameters);
        }
        match self.table.get(&request.args) {
            Some(value) => ToolResult::Observation {
                observation: value.clone(),
            },
            None => ToolResult::Fault(AdapterFault::Unknown),
        }
    }
}

/// A deterministic argument-validation tool. It accepts only arguments that
/// parse as `key=value` pairs and reports an illegal-response fault otherwise.
#[derive(Debug, Clone)]
pub struct ValidatorToolAdapter {
    identity: AdapterIdentity,
    required_key: String,
}

impl ValidatorToolAdapter {
    /// Creates a validator that requires one `key=value` pair with `required_key`.
    ///
    /// # Errors
    /// [`CompositionError`] when the identity fields are empty.
    pub fn new(id: &str, version: &str, required_key: &str) -> Result<Self, CompositionError> {
        let identity = tool_identity(
            id,
            version,
            "validator_tool",
            &json!({ "required_key": required_key }),
        )?;
        Ok(Self {
            identity,
            required_key: required_key.to_owned(),
        })
    }
}

impl ToolAdapter for ValidatorToolAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ToolRequest) -> ToolResult {
        let Some((key, value)) = request.args.split_once('=') else {
            return ToolResult::Fault(AdapterFault::IllegalResponse);
        };
        if key != self.required_key || value.trim().is_empty() {
            return ToolResult::Fault(AdapterFault::BadParameters);
        }
        ToolResult::Observation {
            observation: format!("valid:{key}={value}"),
        }
    }
}

/// A deterministic fault-injection tool. It returns a configured fault when the
/// reducer-assigned attempt ordinal equals `fault_on_attempt`, and otherwise
/// behaves as an echo tool. Keying the fault to the attempt (rather than hidden
/// adapter state) lets a bounded RETRY/HANDLE recover deterministically and
/// keeps replay byte-identical, while exercising timeout/cancel/illegal/unknown
/// paths without real async, network or timers.
#[derive(Debug, Clone)]
pub struct FaultToolAdapter {
    identity: AdapterIdentity,
    fault: AdapterFault,
    fault_on_attempt: u32,
}

impl FaultToolAdapter {
    /// Creates a fault tool that faults on the 1-based `fault_on_attempt`
    /// ordinal of the reducer attempt.
    ///
    /// # Errors
    /// [`CompositionError`] when the identity fields are empty or the ordinal is zero.
    pub fn new(
        id: &str,
        version: &str,
        fault: AdapterFault,
        fault_on_attempt: u32,
    ) -> Result<Self, CompositionError> {
        if fault_on_attempt == 0 {
            return Err(CompositionError::new(
                "adapter_policy_rejected",
                "fault_on_attempt is 1-based and must be at least 1",
            ));
        }
        let identity = tool_identity(
            id,
            version,
            "fault_tool",
            &json!({ "fault": fault.code(), "fault_on_attempt": fault_on_attempt }),
        )?;
        Ok(Self {
            identity,
            fault,
            fault_on_attempt,
        })
    }
}

impl ToolAdapter for FaultToolAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ToolRequest) -> ToolResult {
        if request.attempt == self.fault_on_attempt {
            return ToolResult::Fault(self.fault);
        }
        if request.args.trim().is_empty() {
            return ToolResult::Fault(AdapterFault::BadParameters);
        }
        ToolResult::Observation {
            observation: request.args.clone(),
        }
    }
}

fn tool_identity(
    id: &str,
    version: &str,
    implementation: &str,
    config: &Value,
) -> Result<AdapterIdentity, CompositionError> {
    if id.trim().is_empty() || version.trim().is_empty() {
        return Err(CompositionError::new(
            "adapter_identity_rejected",
            "adapter id and version must not be empty",
        ));
    }
    let pin = AdapterIdentity::pin_for(id, version);
    let canonical = json!({
        "adapter": implementation,
        "id": id,
        "version": version,
        "config": config,
    });
    Ok(AdapterIdentity {
        id: id.to_owned(),
        version: version.to_owned(),
        contract_pin: pin,
        kind: AdapterKind::Tool,
        implementation_digest: adapter_digest(&canonical),
        capabilities: vec!["tool_invocation".to_owned()],
    })
}

// ---------------------------------------------------------------------------
// Registry, admission binding and the InvocationHandler bridge
// ---------------------------------------------------------------------------

struct RegisteredModel {
    identity: AdapterIdentity,
    adapter: Arc<dyn ModelAdapter>,
}

struct RegisteredTool {
    identity: AdapterIdentity,
    adapter: Arc<dyn ToolAdapter>,
}

/// One resolved binding of a composition component to a concrete adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterBinding {
    /// Composition component name referenced by a node.
    pub component: String,
    /// Bound adapter id.
    pub adapter_id: String,
    /// Exact adapter version.
    pub version: String,
    /// Contract pin resolved at admission.
    pub contract_pin: String,
    /// Implementation digest at admission.
    pub implementation_digest: String,
    /// `agent` or `tool`, matching the adapter kind.
    pub role: String,
}

/// The registry-wide adapter admission snapshot, analogous to
/// [`crate::AssemblySnapshot`]. A changed digest or binding after admission
/// fails before any adapter call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterSnapshot {
    /// Digest over every registered adapter identity in stable order.
    pub adapter_digest: String,
    /// Per-component bindings resolved for the admitted document.
    pub bindings: Vec<AdapterBinding>,
}

impl AdapterSnapshot {
    /// Stable JSON for evidence exports and cross-check tooling.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "schema": ADAPTER_SNAPSHOT_SCHEMA,
            "adapter_digest": self.adapter_digest,
            "bindings": self.bindings.iter().map(|binding| json!({
                "component": binding.component,
                "adapter_id": binding.adapter_id,
                "version": binding.version,
                "contract_pin": binding.contract_pin,
                "implementation_digest": binding.implementation_digest,
                "role": binding.role,
            })).collect::<Vec<_>>(),
        })
    }
}

/// The local adapter registry. Model and tool adapters are kept in separate
/// namespaces keyed by id; versions are immutable and a digest change under a
/// stable id/version is refused.
#[derive(Default)]
pub struct AdapterRegistry {
    models: BTreeMap<String, RegisteredModel>,
    tools: BTreeMap<String, RegisteredTool>,
}

impl AdapterRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reclaims the adapter-owned per-run resources of one terminal run
    /// scope across every registered model adapter. Journal facts, call
    /// evidence and registry identities are untouched: only live
    /// conversation state is released.
    pub fn release_run_resources(&self, run_scope: &str) {
        for row in self.models.values() {
            row.adapter.release_run(run_scope);
        }
    }

    /// Read-only observation evidence: the total number of live per-run
    /// resource scopes reported by every registered model adapter that
    /// tracks them. Adapters without a countable live resource set are not
    /// counted. Purely observational — never mutates adapter state.
    #[must_use]
    pub fn live_resource_scopes(&self) -> usize {
        self.models
            .values()
            .filter_map(|row| row.adapter.live_resource_scopes())
            .sum()
    }

    /// Registers a model adapter. Identical re-registration is idempotent; a
    /// changed implementation under the same id/version is rejected.
    ///
    /// # Errors
    /// [`CompositionError`] on an id/version collision with a different digest.
    pub fn register_model(
        &mut self,
        adapter: Arc<dyn ModelAdapter>,
    ) -> Result<(), CompositionError> {
        let identity = adapter.identity().clone();
        if identity.kind != AdapterKind::Model {
            return Err(CompositionError::new(
                "adapter_kind_rejected",
                format!("{} is not a model adapter", identity.id),
            ));
        }
        if let Some(existing) = self.models.get(&identity.id) {
            return Self::immutable_or_same(&existing.identity, &identity);
        }
        self.models
            .insert(identity.id.clone(), RegisteredModel { identity, adapter });
        Ok(())
    }

    /// Registers a tool adapter with the same immutability rule.
    ///
    /// # Errors
    /// [`CompositionError`] on an id/version collision with a different digest.
    pub fn register_tool(&mut self, adapter: Arc<dyn ToolAdapter>) -> Result<(), CompositionError> {
        let identity = adapter.identity().clone();
        if identity.kind != AdapterKind::Tool {
            return Err(CompositionError::new(
                "adapter_kind_rejected",
                format!("{} is not a tool adapter", identity.id),
            ));
        }
        if let Some(existing) = self.tools.get(&identity.id) {
            return Self::immutable_or_same(&existing.identity, &identity);
        }
        self.tools
            .insert(identity.id.clone(), RegisteredTool { identity, adapter });
        Ok(())
    }

    fn immutable_or_same(
        existing: &AdapterIdentity,
        candidate: &AdapterIdentity,
    ) -> Result<(), CompositionError> {
        if existing == candidate {
            Ok(())
        } else {
            Err(CompositionError::new(
                "adapter_implementation_replaced",
                format!(
                    "adapter {} {} is already registered with a different implementation digest",
                    candidate.id, candidate.version
                ),
            ))
        }
    }

    /// Number of registered model adapters.
    #[must_use]
    pub fn model_len(&self) -> usize {
        self.models.len()
    }

    /// Number of registered tool adapters.
    #[must_use]
    pub fn tool_len(&self) -> usize {
        self.tools.len()
    }

    /// All model identities in stable id order.
    pub fn model_identities(&self) -> impl Iterator<Item = &AdapterIdentity> {
        self.models.values().map(|row| &row.identity)
    }

    /// Read-only dependency evidence of one exact model adapter.
    #[must_use]
    pub fn model_dependency_evidence(&self, adapter_id: &str) -> Option<Value> {
        self.models
            .get(adapter_id)
            .and_then(|row| row.adapter.dependency_evidence())
    }

    /// All tool identities in stable id order.
    pub fn tool_identities(&self) -> impl Iterator<Item = &AdapterIdentity> {
        self.tools.values().map(|row| &row.identity)
    }

    /// Registry-wide digest over every identity in stable model-then-tool order.
    #[must_use]
    pub fn adapter_digest(&self) -> String {
        let rows: Vec<Value> = self
            .models
            .values()
            .map(|row| row.identity.canonical_json())
            .chain(self.tools.values().map(|row| row.identity.canonical_json()))
            .collect();
        adapter_digest(&json!(rows))
    }

    /// Builds the exact minimal registry named by historical bindings. Extra or
    /// newer registrations in the authoring runtime are not part of a recovered
    /// execution closure; every persisted version/pin/implementation must still
    /// resolve to the identical host implementation.
    pub(crate) fn exact_subset(
        &self,
        bindings: &[AdapterBinding],
    ) -> Result<(Self, AdapterSnapshot), CompositionError> {
        let mut subset = Self::new();
        for binding in bindings {
            match binding.role.as_str() {
                "agent" => {
                    let row = self.models.get(&binding.adapter_id).ok_or_else(|| {
                        CompositionError::new(
                            "historical_dependency_missing",
                            format!("model {} is not registered", binding.adapter_id),
                        )
                    })?;
                    if row.identity.version != binding.version
                        || row.identity.contract_pin != binding.contract_pin
                        || row.identity.implementation_digest != binding.implementation_digest
                    {
                        return Err(CompositionError::new(
                            "historical_dependency_digest_mismatch",
                            format!(
                                "model {} version/pin/implementation drift",
                                binding.adapter_id
                            ),
                        ));
                    }
                    subset.register_model(Arc::clone(&row.adapter))?;
                }
                "tool" => {
                    let row = self.tools.get(&binding.adapter_id).ok_or_else(|| {
                        CompositionError::new(
                            "historical_dependency_missing",
                            format!("tool {} is not registered", binding.adapter_id),
                        )
                    })?;
                    if row.identity.version != binding.version
                        || row.identity.contract_pin != binding.contract_pin
                        || row.identity.implementation_digest != binding.implementation_digest
                    {
                        return Err(CompositionError::new(
                            "historical_dependency_digest_mismatch",
                            format!(
                                "tool {} version/pin/implementation drift",
                                binding.adapter_id
                            ),
                        ));
                    }
                    subset.register_tool(Arc::clone(&row.adapter))?;
                }
                role => {
                    return Err(CompositionError::new(
                        "adapter_role_rejected",
                        format!("unsupported historical binding role {role}"),
                    ));
                }
            }
        }
        let requests = bindings
            .iter()
            .map(|binding| AdapterBindingRequest {
                component: &binding.component,
                adapter_id: &binding.adapter_id,
                role: &binding.role,
            })
            .collect::<Vec<_>>();
        let snapshot = subset.bind(&requests)?;
        Ok((subset, snapshot))
    }

    /// Binds each `(component, adapter_id, role)` tuple to the resolved adapter
    /// and seals the snapshot. Every binding is checked against the registry and
    /// the adapter kind/role.
    ///
    /// # Errors
    /// [`CompositionError`] for an unknown adapter, role mismatch or pin drift.
    pub fn bind(
        &self,
        requests: &[AdapterBindingRequest<'_>],
    ) -> Result<AdapterSnapshot, CompositionError> {
        let mut bindings = Vec::new();
        for request in requests {
            // Composition nodes speak roles (`agent`/`tool`); adapters speak
            // kinds (`model`/`tool`). Map explicitly so the two vocabularies
            // never get conflated at admission.
            let kind = match request.role {
                "agent" => AdapterKind::Model,
                "tool" => AdapterKind::Tool,
                other => {
                    return Err(CompositionError::new(
                        "adapter_role_rejected",
                        format!(
                            "component {} declares unsupported role {other}",
                            request.component
                        ),
                    ));
                }
            };
            // Locate the adapter in either namespace so a known id bound to the
            // wrong role gives a precise role error; only a wholly unknown id is
            // reported as unregistered.
            let identity = self
                .models
                .get(request.adapter_id)
                .map(|row| &row.identity)
                .or_else(|| self.tools.get(request.adapter_id).map(|row| &row.identity))
                .ok_or_else(|| {
                    CompositionError::new(
                        "adapter_unregistered",
                        format!("adapter {} is not registered", request.adapter_id),
                    )
                })?;
            if identity.kind != kind {
                return Err(CompositionError::new(
                    "adapter_role_rejected",
                    format!(
                        "component {} binds {} as {}, but it is a {} adapter",
                        request.component,
                        request.adapter_id,
                        request.role,
                        identity.kind.as_str()
                    ),
                ));
            }
            let expected_pin = AdapterIdentity::pin_for(&identity.id, &identity.version);
            if identity.contract_pin != expected_pin {
                return Err(CompositionError::new(
                    "adapter_pin_rejected",
                    format!(
                        "adapter {} pin is not the experimental contract pin",
                        identity.id
                    ),
                ));
            }
            bindings.push(AdapterBinding {
                component: request.component.to_owned(),
                adapter_id: identity.id.clone(),
                version: identity.version.clone(),
                contract_pin: identity.contract_pin.clone(),
                implementation_digest: identity.implementation_digest.clone(),
                role: kind.role().to_owned(),
            });
        }
        Ok(AdapterSnapshot {
            adapter_digest: self.adapter_digest(),
            bindings,
        })
    }

    /// Re-checks a previously sealed snapshot. Any digest or binding change
    /// fails before an adapter is invoked.
    ///
    /// # Errors
    /// [`CompositionError`] on the first substitution detected.
    pub fn verify(&self, expected: &AdapterSnapshot) -> Result<(), CompositionError> {
        if self.adapter_digest() != expected.adapter_digest {
            return Err(CompositionError::new(
                "adapter_assembly_substituted",
                "adapter registry digest changed after admission",
            ));
        }
        for binding in &expected.bindings {
            let current = self.bind(&[AdapterBindingRequest {
                component: &binding.component,
                adapter_id: &binding.adapter_id,
                role: &binding.role,
            }])?;
            if current.bindings.first() != Some(binding) {
                return Err(CompositionError::new(
                    "adapter_assembly_substituted",
                    format!(
                        "adapter binding for component {} changed after admission",
                        binding.component
                    ),
                ));
            }
        }
        Ok(())
    }
}

/// One component→adapter binding request resolved by [`AdapterRegistry::bind`].
#[derive(Debug, Clone, Copy)]
pub struct AdapterBindingRequest<'a> {
    /// Composition component name.
    pub component: &'a str,
    /// Adapter id to bind.
    pub adapter_id: &'a str,
    /// `agent` or `tool`.
    pub role: &'a str,
}

/// Managed execution phase of one queued effect. Internal host bookkeeping
/// vocabulary only: these names describe the host's own lifecycle, never a new
/// journal event, opcode or HashV1 domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectJobPhase {
    /// Admitted and waiting for an explicit host execution step.
    Queued,
    /// The host's bounded execution step is running the actual invocation.
    ExecutionStarted,
    /// The invocation finished; its result awaits pickup in the completion
    /// inbox. A poll may now observe it, but a poll never produced it.
    TransportCompleted,
    /// The owning run consumed the result from the inbox.
    ResultReceived,
}

impl EffectJobPhase {
    /// Stable evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::ExecutionStarted => "execution_started",
            Self::TransportCompleted => "transport_completed",
            Self::ResultReceived => "result_received",
        }
    }
}

/// Read-only host view of one queued effect job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredJobView {
    /// Run-scoped queue key.
    pub key: String,
    /// Composition component of the dispatched attempt.
    pub component: String,
    /// Authoring node whose occurrence owns this attempt.
    pub node_id: String,
    /// `agent` or `tool`.
    pub role: &'static str,
    /// Managed execution phase.
    pub phase: EffectJobPhase,
    /// Monotonic instant the job was admitted to the queue.
    pub queued_at_ms: u64,
    /// Monotonic instant the host's execution step began the invocation.
    pub execution_started_at_ms: Option<u64>,
    /// Monotonic instant the invocation finished.
    pub transport_completed_at_ms: Option<u64>,
    /// Monotonic instant the owning run picked the result up.
    pub result_received_at_ms: Option<u64>,
}

/// Bookkeeping state of one deferred adapter effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeferredJob {
    /// Composition component of the dispatched attempt.
    pub component: String,
    /// Authoring node whose occurrence owns this attempt.
    pub node_id: String,
    /// `agent` or `tool`.
    pub role: &'static str,
    /// Bounded host execution steps observed since dispatch.
    pub ready_checks: u32,
    /// An external settle was requested for this job.
    pub settle_requested: bool,
    /// The job executed and its result awaits pickup.
    pub delivered: Option<bool>,
    /// Optional per-job deterministic Automatic latency.
    pub ready_after: Option<u32>,
    /// Managed execution phase.
    pub phase: EffectJobPhase,
    /// Monotonic instant the job was admitted.
    pub queued_at_ms: u64,
    /// Monotonic instant the host execution step began.
    pub execution_started_at_ms: Option<u64>,
    /// Monotonic instant the invocation finished.
    pub transport_completed_at_ms: Option<u64>,
    /// Monotonic instant the owning run picked the result up.
    pub result_received_at_ms: Option<u64>,
    /// Executed reply held for exactly one inbox pickup.
    pub result: Option<InvocationReply>,
}

/// Deterministic in-process managed effect host for deferred adapter effects.
///
/// The host is the controlled boundary between submission and actual adapter
/// execution: admission/queueing, the explicit bounded execution step, the
/// completion inbox, bounded result polls, cancellation and close/drain.
/// The queue itself is bookkeeping only: it never executes anything. The
/// actual invocation runs only inside [`AdapterHandler::execute_due`] — the
/// host's explicit execution step driven by the run owner — never inside a
/// blocking wait and never implicitly at a result poll. An undelivered job can
/// be cancelled; the host then reports whether non-delivery is guaranteed
/// (in-process) or the side effect must be treated as unknown.
#[derive(Debug)]
pub struct DeferredEffectQueue {
    jobs: BTreeMap<String, DeferredJob>,
    /// Deterministic delay model: every job becomes execution-ready after this
    /// many bounded execution steps. `None` means jobs execute only on
    /// explicit settle requests.
    auto_settle_after: Option<u32>,
    /// Undelivered jobs report `Unknown` on cancellation instead of a
    /// guaranteed non-delivery, modeling a transport whose side effect may
    /// have committed even though no result arrived.
    unknown_side_effect_on_cancel: bool,
    /// Manual/Test/Automatic boundary. Automatic never requires Settle clicks.
    mode: crate::invocation::EffectExecutionMode,
    /// Maximum undelivered jobs across every run sharing this queue.
    capacity: usize,
    /// Closing rejects new submissions; existing work must be drained/cancelled.
    closed: bool,
    /// Injectable monotonic clock for the host's phase timestamps. The same
    /// clock instance is shared with the owning runs so queue phases and run
    /// deadlines are comparable; replay never reads it.
    clock: crate::invocation::MonotonicClock,
}

impl Default for DeferredEffectQueue {
    fn default() -> Self {
        Self {
            jobs: BTreeMap::new(),
            auto_settle_after: None,
            unknown_side_effect_on_cancel: false,
            mode: crate::invocation::EffectExecutionMode::Manual,
            capacity: 64,
            closed: false,
            clock: crate::invocation::MonotonicClock::system(),
        }
    }
}

impl DeferredEffectQueue {
    /// The run-scoped queue key of one invocation. A runtime-wide queue is
    /// shared by every run of the process, so the run id scopes the job: two
    /// runs never collide on the same composite invocation id.
    fn scoped_key(run_id: Option<&str>, invocation_id: &str) -> String {
        match run_id {
            Some(run_id) => format!("{run_id}/{invocation_id}"),
            None => invocation_id.to_owned(),
        }
    }

    /// Creates an empty queue without an auto-settle policy.
    pub fn new() -> Self {
        Self::default()
    }

    /// Deterministic delay model: every job auto-settles after `after`
    /// bounded polls. `after` must be at least one; zero is treated as one.
    #[must_use]
    pub fn with_auto_settle(after: u32) -> Self {
        Self {
            auto_settle_after: Some(after.max(1)),
            mode: crate::invocation::EffectExecutionMode::Automatic,
            ..Self::default()
        }
    }

    /// Selects Manual, Test or Automatic execution. Automatic becomes ready
    /// after one bounded execution step by default; Test and Manual never
    /// self-settle.
    #[must_use]
    pub fn with_mode(mode: crate::invocation::EffectExecutionMode) -> Self {
        Self {
            auto_settle_after: (mode == crate::invocation::EffectExecutionMode::Automatic)
                .then_some(1),
            mode,
            ..Self::default()
        }
    }

    /// Installs the run-shared monotonic clock so queue phase timestamps and
    /// run deadlines observe the same time source. Only live scheduling reads
    /// it; replay never does.
    pub fn set_clock(&mut self, clock: crate::invocation::MonotonicClock) {
        self.clock = clock;
    }

    /// Tightens the shared queue capacity before any new work is admitted.
    pub fn set_capacity(&mut self, capacity: usize) -> Result<(), CompositionError> {
        if capacity == 0 || capacity > 4096 || capacity < self.pending_count() {
            return Err(CompositionError::new(
                "deferred_capacity_rejected",
                "capacity must be non-zero, at most 4096, and no smaller than live pending work",
            ));
        }
        self.capacity = capacity;
        Ok(())
    }

    /// Current execution mode.
    #[must_use]
    pub const fn mode(&self) -> crate::invocation::EffectExecutionMode {
        self.mode
    }

    /// Stops new submissions. Existing jobs stay owned and are listed so the
    /// caller can drain or cooperatively cancel them without dropping evidence.
    pub fn close(&mut self) -> Vec<(String, String)> {
        self.closed = true;
        self.pending_ids()
    }

    /// Whether new submissions are closed.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// Marks up to `limit` already-owned jobs ready for bounded draining.
    pub fn drain(&mut self, limit: usize) -> usize {
        self.request_settle_all(limit)
    }

    /// Number of pending occurrences of one authoring node across runs.
    #[must_use]
    pub fn pending_for_node(&self, node_id: &str) -> usize {
        self.jobs
            .values()
            .filter(|job| job.delivered.is_none() && job.node_id == node_id)
            .count()
    }

    /// Number of pending occurrences of one authoring node of one run. A
    /// node's pending allowance is scoped by the run identity: two harnesses
    /// that reuse the same authoring node id never consume each other's
    /// allowance, while loop/module occurrences of the same run do.
    #[must_use]
    pub fn pending_for_run_node(&self, run_id: Option<&str>, node_id: &str) -> usize {
        let prefix = match run_id {
            Some(run_id) => format!("{run_id}/"),
            None => String::new(),
        };
        self.jobs
            .iter()
            .filter(|(key, job)| {
                job.delivered.is_none()
                    && job.node_id == node_id
                    && (run_id.is_none() || key.starts_with(&prefix))
            })
            .count()
    }

    /// Read-only view of every job the host currently tracks, in queue-key
    /// order. Observation only; it never executes or reorders anything.
    #[must_use]
    pub fn host_view(&self) -> Vec<DeferredJobView> {
        self.jobs
            .iter()
            .map(|(key, job)| DeferredJobView {
                key: key.clone(),
                component: job.component.clone(),
                node_id: job.node_id.clone(),
                role: job.role,
                phase: job.phase,
                queued_at_ms: job.queued_at_ms,
                execution_started_at_ms: job.execution_started_at_ms,
                transport_completed_at_ms: job.transport_completed_at_ms,
                result_received_at_ms: job.result_received_at_ms,
            })
            .collect()
    }

    /// Monotonic instant the host's execution step actually started one job,
    /// addressed by its run-scoped key. `None` while the job is still queued.
    #[must_use]
    pub fn execution_started_at_key(&self, key: &str) -> Option<u64> {
        self.jobs
            .get(key)
            .and_then(|job| job.execution_started_at_ms)
    }

    /// Monotonic instant one job's invocation actually finished, addressed by
    /// its run-scoped key. `None` while the invocation has not executed.
    #[must_use]
    pub fn transport_completed_at_key(&self, key: &str) -> Option<u64> {
        self.jobs
            .get(key)
            .and_then(|job| job.transport_completed_at_ms)
    }

    /// Gives one already-submitted Automatic job a distinct deterministic
    /// latency. This changes readiness order, never reducer or provider truth.
    pub fn set_ready_after(
        &mut self,
        run_id: Option<&str>,
        invocation_id: &str,
        polls: u32,
    ) -> Result<(), CompositionError> {
        let key = Self::scoped_key(run_id, invocation_id);
        let job = self.jobs.get_mut(&key).ok_or_else(|| {
            CompositionError::new("deferred_job_unknown", format!("unknown job {key}"))
        })?;
        if job.delivered.is_some() {
            return Err(CompositionError::new(
                "deferred_job_completed",
                "a delivered job cannot be rescheduled",
            ));
        }
        job.ready_after = Some(polls.max(1));
        Ok(())
    }

    /// Models a transport whose side effect may have committed before any
    /// result was delivered: cancelling an undelivered job reports `Unknown`.
    #[must_use]
    pub fn declaring_unknown_side_effects(mut self) -> Self {
        self.unknown_side_effect_on_cancel = true;
        self
    }

    /// Registers one dispatched job. A duplicate invocation id keeps the
    /// existing job: the dispatch guards of the handler make this unreachable.
    pub fn enqueue(
        &mut self,
        run_id: Option<&str>,
        invocation_id: &str,
        component: &str,
        node_id: &str,
        role: &'static str,
    ) -> Result<(), CompositionError> {
        if self.closed {
            return Err(CompositionError::new(
                "deferred_queue_closed",
                "the transport is closed and admits no new invocation",
            ));
        }
        if self.pending_count() >= self.capacity {
            return Err(CompositionError::new(
                "deferred_backpressure",
                format!("the transport capacity {} is exhausted", self.capacity),
            ));
        }
        let key = Self::scoped_key(run_id, invocation_id);
        let queued_at_ms = self.clock.now_ms();
        self.jobs.entry(key).or_insert_with(|| DeferredJob {
            component: component.to_owned(),
            node_id: node_id.to_owned(),
            role,
            ready_checks: 0,
            settle_requested: false,
            delivered: None,
            ready_after: None,
            phase: EffectJobPhase::Queued,
            queued_at_ms,
            execution_started_at_ms: None,
            transport_completed_at_ms: None,
            result_received_at_ms: None,
            result: None,
        });
        Ok(())
    }

    /// Requests the execution of one pending job. The execution itself still
    /// happens at the handler's next bounded poll.
    ///
    /// # Errors
    /// [`CompositionError`] when the invocation id is not a pending job of
    /// that run.
    pub fn request_settle(
        &mut self,
        run_id: Option<&str>,
        invocation_id: &str,
    ) -> Result<(), CompositionError> {
        if self.mode == crate::invocation::EffectExecutionMode::Automatic {
            return Err(CompositionError::new(
                "deferred_wrong_mode",
                "Settle is a Manual/Test control, not an Automatic transport command",
            ));
        }
        let key = Self::scoped_key(run_id, invocation_id);
        match self.jobs.get_mut(&key) {
            Some(job) => {
                job.settle_requested = true;
                Ok(())
            }
            None => Err(CompositionError::new(
                "deferred_job_unknown",
                format!("invocation {key} is not a pending deferred job"),
            )),
        }
    }

    /// Requests the execution of every pending job, bounded by `limit`.
    /// Returns the number of settle requests issued.
    pub fn request_settle_all(&mut self, limit: usize) -> usize {
        let mut requested = 0usize;
        for job in self.jobs.values_mut() {
            if job.delivered.is_none() && requested < limit {
                job.settle_requested = true;
                requested += 1;
            }
        }
        requested
    }

    /// One bounded host execution step: advances the readiness counter of
    /// every pending job of one run and returns the keys that must now
    /// actually execute. Readiness is scoped by the owning run — another
    /// run's execution steps never accelerate or execute this run's jobs.
    /// This is the only readiness decision the host makes; the executions
    /// themselves happen in [`AdapterHandler::execute_due`], never at a
    /// result poll.
    fn execution_candidates(&mut self, run_id: Option<&str>, limit: usize) -> Vec<String> {
        let prefix = run_id.map(|run_id| format!("{run_id}/"));
        let mut due = Vec::new();
        for (key, job) in &mut self.jobs {
            if due.len() >= limit {
                break;
            }
            if job.delivered.is_some() {
                continue;
            }
            if let Some(prefix) = &prefix
                && !key.starts_with(prefix)
            {
                continue;
            }
            job.ready_checks = job.ready_checks.saturating_add(1);
            let ready = job.settle_requested
                || job
                    .ready_after
                    .or(self.auto_settle_after)
                    .is_some_and(|after| job.ready_checks >= after);
            if ready {
                due.push(key.clone());
            }
        }
        due
    }

    /// Stamps the actual execution start of one admitted job. Executing a job
    /// whose result already arrived is a host bug and is ignored.
    pub(crate) fn execution_started(&mut self, key: &str, at_ms: u64) {
        if let Some(job) = self.jobs.get_mut(key)
            && job.delivered.is_none()
        {
            job.phase = EffectJobPhase::ExecutionStarted;
            job.execution_started_at_ms = Some(at_ms);
        }
    }

    /// Stores the executed result of one job. The result waits in the host's
    /// completion inbox; a result poll picks it up but never produced it.
    pub(crate) fn transport_completed(&mut self, key: &str, at_ms: u64, reply: InvocationReply) {
        if let Some(job) = self.jobs.get_mut(key)
            && job.delivered.is_none()
        {
            job.phase = EffectJobPhase::TransportCompleted;
            job.transport_completed_at_ms = Some(at_ms);
            job.delivered = Some(true);
            job.result = Some(reply);
        }
    }

    /// Reads and consumes one completed result from the inbox. Returns `None`
    /// while the invocation has not actually executed — a poll never executes
    /// and never fabricates a result.
    fn take_result(&mut self, key: &str) -> Option<InvocationReply> {
        let job = self.jobs.get_mut(key)?;
        if job.delivered != Some(true) {
            return None;
        }
        let reply = job.result.take()?;
        job.phase = EffectJobPhase::ResultReceived;
        job.result_received_at_ms = Some(self.clock.now_ms());
        Some(reply)
    }

    /// Drops the stored request bookkeeping of one job, keeping its delivery
    /// evidence. Used when a result is picked up or the job is cancelled.
    fn forget_request(&mut self, key: &str) {
        if let Some(job) = self.jobs.get_mut(key) {
            job.result = None;
        }
    }

    /// Whether the invocation id still refers to a pending (not delivered)
    /// job of that run.
    #[must_use]
    pub fn is_pending(&self, run_id: Option<&str>, invocation_id: &str) -> bool {
        self.jobs
            .get(&Self::scoped_key(run_id, invocation_id))
            .is_some_and(|job| job.delivered.is_none())
    }

    /// Marks one job's allowance as delivered without a queue result. Used
    /// only by owner-completion settlement: the completion came through the
    /// checked owner contract, not through the host's execution step, so the
    /// inbox stays empty and a poll can never observe a fabricated reply.
    fn record_delivery(&mut self, key: &str) {
        if let Some(job) = self.jobs.get_mut(key)
            && job.delivered.is_none()
        {
            job.delivered = Some(true);
            job.result = None;
        }
    }

    fn cancel_disposition(&self, key: &str) -> crate::execute::CancelDisposition {
        use crate::execute::CancelDisposition;
        match self.jobs.get(key) {
            None => CancelDisposition::NotPending,
            Some(job) if job.delivered.is_some() => CancelDisposition::NotPending,
            Some(_) if self.unknown_side_effect_on_cancel => CancelDisposition::Unknown,
            Some(_) => CancelDisposition::Cancelled,
        }
    }

    /// Cancels one job before its result arrived. A delivered job is not
    /// pending; an undelivered job reports the transport's side-effect
    /// guarantee. The job is removed either way so a later settle request can
    /// no longer revive it.
    fn cancel(&mut self, key: &str) -> crate::execute::CancelDisposition {
        use crate::execute::CancelDisposition;
        let job = self.jobs.remove(key);
        match job {
            None => CancelDisposition::NotPending,
            Some(job) if job.delivered.is_some() => CancelDisposition::NotPending,
            Some(_) if self.unknown_side_effect_on_cancel => CancelDisposition::Unknown,
            Some(_) => CancelDisposition::Cancelled,
        }
    }

    /// Pending (not yet delivered) jobs as `(run id, invocation id)` pairs,
    /// in key order. A run id of `""` marks an unscoped direct-handler job.
    pub fn pending_ids(&self) -> Vec<(String, String)> {
        self.jobs
            .iter()
            .filter(|(_, job)| job.delivered.is_none())
            .map(|(key, _)| match key.split_once('/') {
                Some((run, id)) if !run.is_empty() && key.contains('/') => {
                    (run.to_owned(), id.to_owned())
                }
                _ => (String::new(), key.clone()),
            })
            .collect()
    }

    /// The number of jobs still pending execution.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.jobs
            .values()
            .filter(|job| job.delivered.is_none())
            .count()
    }

    /// Whether one run-scoped key still refers to an undelivered job. Used
    /// by the facility drain to prove a completion's dispatch is still live
    /// before parking its reply; a cancelled or timed-out dispatch is an
    /// orphan whose late result is dropped, never applied.
    #[must_use]
    pub(crate) fn undelivered_key(&self, key: &str) -> bool {
        self.jobs
            .get(key)
            .is_some_and(|job| job.delivered.is_none())
    }

    /// Whether the named run (or, when unscoped, any run) still owns an
    /// undelivered job. Readiness observation only; it never executes or
    /// reorders anything.
    #[must_use]
    pub(crate) fn has_undelivered_for_run(&self, run_id: Option<&str>) -> bool {
        match run_id {
            None => self.jobs.values().any(|job| job.delivered.is_none()),
            Some(run_id) => {
                let prefix = format!("{run_id}/");
                self.jobs
                    .iter()
                    .any(|(key, job)| job.delivered.is_none() && key.starts_with(&prefix))
            }
        }
    }
}

/// One observed adapter call, retained as worker evidence. Recovery/replay does
/// not append to this log; the canonical journal stays the only semantic truth.
///
/// The row carries the full internal call correlation: run, occurrence,
/// attempt, component instance, adapter, profile and the actual request
/// digest. `run_id` is stamped only when the call is reported through a run's
/// evidence sink; direct handler use records `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterCall {
    /// Run that performed the call, when the association is known.
    pub run_id: Option<String>,
    /// Reducer occurrence key of the invoking node.
    pub occurrence: String,
    /// Length-prefixed composite correlation id over occurrence, node and
    /// attempt (see [`invocation_key`]).
    pub invocation_id: String,
    /// Composition component name.
    pub component: String,
    /// Adapter id that handled the call.
    pub adapter_id: String,
    /// Adapter implementation digest at call time.
    pub implementation_digest: String,
    /// `model` or `tool`.
    pub kind: &'static str,
    /// Reducer attempt ordinal.
    pub attempt: u32,
    /// Digest over the resolved request inputs.
    pub request_digest: String,
    /// Profile digest that governed the decision, when a profile was sealed.
    pub profile_digest: Option<String>,
    /// Actual ToolDefinition version selected for this tool call. Model calls
    /// and legacy untyped tool calls leave it absent.
    pub tool_definition: Option<crate::extension::ToolDefinitionPin>,
    /// Classified outcome: `action`, `observation`, a fault code, or the
    /// guard outcomes `duplicate` / `conflict` / `refused-before-dispatch`.
    pub outcome: String,
}

/// Runtime-shared profile budget scope. Different profiles have independent
/// rows; all runs of one runtime/profile contend for the same allowances.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileBudgetLedger {
    /// Actual or conservatively Unknown model calls.
    pub model_calls: BTreeMap<String, u32>,
    /// Submitted but not yet settled model calls.
    pub model_pending: BTreeMap<String, u32>,
    /// Actual tool executions by originating profile.
    pub tool_executions: BTreeMap<String, u32>,
    /// Reserved/dispatched but not yet settled tool executions.
    pub tool_pending: BTreeMap<String, u32>,
}

/// The [`InvocationHandler`] bridge that routes reducer INVOKE attempts through
/// the typed adapter contracts. It holds no execution state of its own beyond
/// an evidence log and the per-attempt completion guards; all semantic state
/// stays in the reducer store.
pub struct AdapterHandler {
    models: Arc<BTreeMap<String, RegisteredModel>>,
    tools: Arc<BTreeMap<String, RegisteredTool>>,
    /// component name → adapter id, sealed at admission.
    component_binding: BTreeMap<String, String>,
    snapshot: AdapterSnapshot,
    /// Deterministic simulator that handles any component not bound to an
    /// adapter (the harness's structural parser/context/stop scaffolding).
    fallback: Option<OwnedSimulator>,
    calls: Vec<AdapterCall>,
    /// Fingerprints of completed attempts. A re-delivered identical occurrence
    /// attempt is refused. A different occurrence of the same node, even with
    /// the same item and attempt ordinal, is a new iteration.
    completed: BTreeSet<String>,
    /// Attempt key → request digest of the first completed delivery. A second
    /// delivery of the same attempt with different resolved inputs is a
    /// conflict, never a second legitimate invocation that a changed
    /// fingerprint could slip past.
    attempt_digests: BTreeMap<String, String>,
    /// Sealed profile admission. Absent means the historical adapter path.
    profiles: Option<crate::adapter_profile::ProfileAdmission>,
    /// Shared decision evidence. The runtime reads this after the handler
    /// has been moved into the repository.
    decision_log: std::sync::Arc<std::sync::Mutex<Vec<crate::adapter_profile::DecisionTrace>>>,
    /// Actual model invocations per sealed profile digest. Several component
    /// instances referencing one profile share this budget scope explicitly;
    /// different profiles never share it.
    profile_model_calls: BTreeMap<String, u32>,
    /// Actual tool executions attributed per owning profile digest through
    /// the admission's tool ownership map. A proposed tool action is evidence
    /// in the decision log, never a counted execution.
    profile_tool_executions: BTreeMap<String, u32>,
    /// Tool definitions verified against the registry, keyed by adapter id.
    /// Absent for an adapter means the legacy untyped behavior.
    tool_definitions: Arc<BTreeMap<String, Arc<crate::extension::ToolDefinition>>>,
    /// All immutable versions, plus the exact per-component selections sealed
    /// into this Agent definition.
    tool_definition_catalog: Arc<BTreeMap<(String, String), Arc<crate::extension::ToolDefinition>>>,
    component_tool_pins: BTreeMap<String, crate::extension::ToolDefinitionPin>,
    /// Exact Skill constraint scopes inherited from the admitted workflow.
    skill_constraints: Vec<crate::lower::SkillConstraintScope>,
    /// Explicit Agent/user grants. Generic tool_invocation is separately proven
    /// by the sealed component/profile catalog; special capabilities live here.
    granted_capabilities: BTreeSet<String>,
    /// Shared run evidence sink and its run id, attached by the agent layer
    /// so call facts stay readable after the handler is boxed into a driver.
    evidence: Option<(std::sync::Arc<std::sync::Mutex<Vec<AdapterCall>>>, String)>,
    /// Deferred-effect completion queue. Absent means every dispatch is
    /// synchronous. Present means adapter-bound components submit into the
    /// queue and complete at a bounded poll; harness scaffolding stays sync.
    deferred_queue: Option<std::sync::Arc<std::sync::Mutex<DeferredEffectQueue>>>,
    /// Declared in-flight window for deferred dispatches, in committed turns
    /// from dispatch. The run owner enforces it as a real deadline.
    deferred_deadline_turns: Option<u64>,
    /// Model dispatches pending execution per sealed profile digest. A
    /// pending dispatch retains its profile's call allowance: the limit check
    /// sees used plus pending, and the pending slot is released when the
    /// dispatch is cancelled before execution.
    profile_model_pending: BTreeMap<String, u32>,
    /// Sealed per-node invocation restrictions copied from the admitted workflow.
    invocation_policies: BTreeMap<String, crate::invocation::InvocationPolicy>,
    /// Exact direct-edge origin proofs keyed by consuming tool attempt.
    tool_origins: BTreeMap<String, crate::invocation::ToolOriginProof>,
    /// Exact Tool→Model observation data-edge proofs keyed by consuming model attempt.
    observation_consumers: BTreeMap<String, crate::invocation::ObservationConsumerProof>,
    /// Shared runtime evidence retained after this handler enters a run.
    origin_evidence:
        Option<std::sync::Arc<std::sync::Mutex<Vec<crate::invocation::ToolOriginProof>>>>,
    /// Shared sink of proven observation completions. When a tool attempt
    /// with a bound origin proof succeeds, its completion row lands here so
    /// provider conversations can lawfully consume the observation.
    observation_evidence: Option<
        std::sync::Arc<std::sync::Mutex<Vec<crate::provider_adapter::ObservationProvenance>>>,
    >,
    /// Runtime-shared ledger attached by AgentRuntime. Direct handlers retain
    /// their historical local maps when this is absent.
    shared_profile_ledger: Option<std::sync::Arc<std::sync::Mutex<ProfileBudgetLedger>>>,
    /// Injectable monotonic clock shared with the deferred-effect host and the
    /// owning runs. Only live scheduling reads it; replay never does.
    host_clock: crate::invocation::MonotonicClock,
    /// Admitted requests of queued jobs, keyed by the queue's scoped key. The
    /// host's execution step uses the admitted request itself, so an execution
    /// can never resolve different inputs than the ones admission proved.
    queued_requests: BTreeMap<String, InvocationRequest>,
    /// The Round23-B global bounded worker facility, when installed. Present
    /// means the host's execution step hands admitted jobs to facility
    /// workers instead of executing them inline on the driving thread.
    execution_facility: Option<Arc<crate::worker::ExecutionFacility>>,
    /// Queue keys whose lease-refusal evidence row was already recorded, so
    /// a due job waiting out a facility refusal reports once, not per step.
    worker_refusals: BTreeSet<String>,
}

#[derive(Debug, Clone)]
struct ToolDispatch {
    resolved_id: String,
    selected: String,
    args: String,
    is_action: bool,
}

/// An immutable admitted execution snapshot: everything resolved before the
/// adapter call, plus the exact adapter to call. The facility's workers
/// consume only this — never handler, reducer or project state.
#[derive(Clone)]
pub(crate) enum PreparedExecution {
    /// One model attempt through a registered model adapter.
    Model {
        adapter: Arc<dyn ModelAdapter>,
        typed: ModelRequest,
        /// Sealed profile, when the component is profile-sealed.
        sealed: Option<Box<crate::adapter_profile::AdapterProfile>>,
        /// Actual tool executions of the profile scope at dispatch.
        tool_executions: u32,
        /// Whether the adapter declares the `provider-model` capability.
        provider_executed: bool,
        /// Serving adapter's registry id.
        adapter_name: String,
        /// Implementation digest at admission.
        implementation_digest: String,
        /// Resolved request-input digest at admission.
        input_digest: String,
    },
    /// One tool attempt through a registered tool adapter.
    Tool {
        adapter: Arc<dyn ToolAdapter>,
        typed: ToolRequest,
        /// Verified tool definition, when one is attached.
        definition: Option<Arc<crate::extension::ToolDefinition>>,
        /// Serving adapter's registry id.
        adapter_name: String,
        /// Implementation digest at admission.
        implementation_digest: String,
        /// Profile scope the execution is budget-attributed to.
        proven_profile: Option<String>,
        /// Owner scope from the admission's tool ownership map.
        owner_scope: Option<String>,
        /// Resolved request-input digest at admission.
        input_digest: String,
    },
    /// A refusal synthesized before any adapter call. The evidence rows and
    /// the final reply are exactly what the inline path would have produced.
    NoCall {
        records: Vec<AdapterCall>,
        /// Profile digest whose actual-call counter advances on the
        /// synchronous (non-deferred) path only.
        model_call_on_sync: Option<String>,
        reply: InvocationReply,
    },
}

impl std::fmt::Debug for PreparedExecution {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Model { typed, .. } => formatter
                .debug_struct("PreparedExecution::Model")
                .field("invocation_id", &typed.invocation_id)
                .finish(),
            Self::Tool { typed, .. } => formatter
                .debug_struct("PreparedExecution::Tool")
                .field("invocation_id", &typed.invocation_id)
                .field("tool", &typed.tool)
                .finish(),
            Self::NoCall { reply, .. } => formatter
                .debug_struct("PreparedExecution::NoCall")
                .field("reply", &reply)
                .finish(),
        }
    }
}

/// The raw adapter outcome a facility worker returns for one job.
pub(crate) enum RawExecution {
    /// The model response, or `None` when a sealed adapter declined profile
    /// execution (the driver classifies that exactly as before).
    Model(Option<ModelResponse>),
    /// The tool result and the serving tool name (for envelope sizing).
    Tool(ToolResult, String),
}

impl std::fmt::Debug for RawExecution {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Model(Some(response)) => formatter
                .debug_tuple("RawExecution::Model")
                .field(response)
                .finish(),
            Self::Model(None) => formatter.write_str("RawExecution::Model(None)"),
            Self::Tool(result, tool) => formatter
                .debug_tuple("RawExecution::Tool")
                .field(result)
                .field(tool)
                .finish(),
        }
    }
}

impl AdapterHandler {
    /// Builds a strict handler with no fallback: every invoked component must be
    /// bound to an adapter, otherwise the attempt fails. The registry is
    /// verified before construction so a substituted assembly never starts.
    ///
    /// # Errors
    /// [`CompositionError`] when the snapshot does not verify against the
    /// registry or a bound adapter is missing.
    pub fn new(
        registry: &AdapterRegistry,
        snapshot: AdapterSnapshot,
    ) -> Result<Self, CompositionError> {
        Self::build(registry, snapshot, None)
    }

    /// Builds a handler that routes adapter-bound components through the typed
    /// contracts and delegates every other component to the deterministic
    /// simulator scaffolding of the supplied component registry. This keeps the
    /// provider boundary narrow: a user swaps the model and the real tools, not
    /// the parser/context/stop plumbing.
    ///
    /// # Errors
    /// [`CompositionError`] when the snapshot does not verify against the
    /// registry or a bound adapter is missing.
    pub fn with_fallback(
        registry: &AdapterRegistry,
        snapshot: AdapterSnapshot,
        components: Arc<BTreeMap<String, SimulatedComponent>>,
    ) -> Result<Self, CompositionError> {
        Self::build(registry, snapshot, Some(OwnedSimulator::new(components)))
    }

    /// Like [`Self::with_fallback`], plus a sealed profile admission. The
    /// admission's config is what the model consults; the registry is only
    /// re-checked so a swapped implementation cannot start.
    ///
    /// # Errors
    /// [`CompositionError`] when the snapshot or a sealed pin does not match
    /// the live registry.
    pub fn with_fallback_and_profiles(
        registry: &AdapterRegistry,
        snapshot: AdapterSnapshot,
        components: Arc<BTreeMap<String, SimulatedComponent>>,
        admission: Option<crate::adapter_profile::ProfileAdmission>,
        decision_log: std::sync::Arc<std::sync::Mutex<Vec<crate::adapter_profile::DecisionTrace>>>,
    ) -> Result<Self, CompositionError> {
        let mut handler = Self::build(registry, snapshot, Some(OwnedSimulator::new(components)))?;
        handler.install_profiles(registry, admission, decision_log)?;
        Ok(handler)
    }

    /// Strict Profile-bearing handler without simulator fallback. The shared
    /// consumption ledger is attached separately and is checked at recovery.
    pub fn with_profiles(
        registry: &AdapterRegistry,
        snapshot: AdapterSnapshot,
        admission: Option<crate::adapter_profile::ProfileAdmission>,
        decision_log: std::sync::Arc<std::sync::Mutex<Vec<crate::adapter_profile::DecisionTrace>>>,
    ) -> Result<Self, CompositionError> {
        let mut handler = Self::build(registry, snapshot, None)?;
        handler.install_profiles(registry, admission, decision_log)?;
        Ok(handler)
    }

    fn install_profiles(
        &mut self,
        registry: &AdapterRegistry,
        admission: Option<crate::adapter_profile::ProfileAdmission>,
        decision_log: std::sync::Arc<std::sync::Mutex<Vec<crate::adapter_profile::DecisionTrace>>>,
    ) -> Result<(), CompositionError> {
        if let Some(admission) = &admission {
            for profile in admission.seals.values() {
                let live = registry
                    .model_identities()
                    .find(|row| row.id == profile.implementation_id);
                let Some(live) = live else {
                    return Err(CompositionError::new(
                        "profile_implementation_unknown",
                        format!(
                            "sealed implementation {} is no longer registered",
                            profile.implementation_id
                        ),
                    ));
                };
                if live.contract_pin != profile.implementation_pin
                    || live.implementation_digest != profile.implementation_digest
                {
                    return Err(CompositionError::new(
                        "profile_implementation_mismatch",
                        "sealed profile pin does not match the live implementation",
                    ));
                }
            }
        }
        self.profiles = admission;
        self.decision_log = decision_log;
        Ok(())
    }

    fn build(
        registry: &AdapterRegistry,
        snapshot: AdapterSnapshot,
        fallback: Option<OwnedSimulator>,
    ) -> Result<Self, CompositionError> {
        registry.verify(&snapshot)?;
        let mut component_binding = BTreeMap::new();
        for binding in &snapshot.bindings {
            component_binding.insert(binding.component.clone(), binding.adapter_id.clone());
        }
        Ok(Self {
            models: Arc::new(clone_models(&registry.models)),
            tools: Arc::new(clone_tools(&registry.tools)),
            component_binding,
            snapshot,
            fallback,
            calls: Vec::new(),
            completed: BTreeSet::new(),
            attempt_digests: BTreeMap::new(),
            profiles: None,
            decision_log: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
            profile_model_calls: BTreeMap::new(),
            profile_tool_executions: BTreeMap::new(),
            tool_definitions: Arc::new(BTreeMap::new()),
            tool_definition_catalog: Arc::new(BTreeMap::new()),
            component_tool_pins: BTreeMap::new(),
            skill_constraints: Vec::new(),
            granted_capabilities: BTreeSet::new(),
            evidence: None,
            deferred_queue: None,
            deferred_deadline_turns: None,
            profile_model_pending: BTreeMap::new(),
            invocation_policies: BTreeMap::new(),
            tool_origins: BTreeMap::new(),
            observation_consumers: BTreeMap::new(),
            origin_evidence: None,
            observation_evidence: None,
            shared_profile_ledger: None,
            host_clock: crate::invocation::MonotonicClock::system(),
            queued_requests: BTreeMap::new(),
            execution_facility: None,
            worker_refusals: BTreeSet::new(),
        })
    }

    /// Enables deferred (non-blocking) dispatch for adapter-bound components.
    /// Subsequent submits hand the attempt to the queue and return `Pending`;
    /// the actual invocation executes at a bounded poll — triggered by the
    /// queue's settle requests or its deterministic auto-settle policy — never
    /// inside a blocking wait. Harness scaffolding components keep their
    /// synchronous behavior.
    #[must_use]
    pub fn with_deferred_effects(
        mut self,
        queue: std::sync::Arc<std::sync::Mutex<DeferredEffectQueue>>,
        deadline_turns: Option<u64>,
    ) -> Self {
        self.deferred_queue = Some(queue);
        self.deferred_deadline_turns = deadline_turns;
        self
    }

    /// The deferred queue, when deferred dispatch is enabled.
    #[must_use]
    pub fn deferred_queue(&self) -> Option<&std::sync::Arc<std::sync::Mutex<DeferredEffectQueue>>> {
        self.deferred_queue.as_ref()
    }

    /// Installs the run-shared monotonic clock used for host phase timestamps.
    /// The same clock instance must also drive the owning runs and the queue,
    /// so phases and deadlines stay comparable.
    #[must_use]
    pub fn with_host_clock(mut self, clock: crate::invocation::MonotonicClock) -> Self {
        self.host_clock = clock;
        self
    }

    /// Attaches the global Round23-B worker facility: the host's execution
    /// step hands admitted jobs to facility workers instead of executing
    /// them inline on the driving thread, and drains their completions back
    /// into the same completion inbox. Absent (the default) keeps the
    /// historical inline execution behavior byte for byte.
    #[must_use]
    pub fn with_execution_facility(
        mut self,
        facility: Arc<crate::worker::ExecutionFacility>,
    ) -> Self {
        self.execution_facility = Some(facility);
        self
    }

    /// Model dispatches pending execution per sealed profile digest. A
    /// pending dispatch retains its profile's call allowance.
    #[must_use]
    pub fn profile_model_pending(&self) -> &BTreeMap<String, u32> {
        &self.profile_model_pending
    }

    /// Attaches verified tool definitions, keyed by adapter id. A definition
    /// turns on typed parameter and return validation for that adapter; the
    /// dispatch logic itself is unchanged.
    pub fn set_tool_definitions(
        &mut self,
        tool_definitions: Arc<BTreeMap<String, Arc<crate::extension::ToolDefinition>>>,
    ) {
        self.tool_definitions = tool_definitions;
    }

    /// Attaches the all-version catalog used by exact component pins.
    pub fn set_tool_definition_catalog(
        &mut self,
        catalog: Arc<BTreeMap<(String, String), Arc<crate::extension::ToolDefinition>>>,
    ) {
        self.tool_definition_catalog = catalog;
    }

    /// Seals exact ToolDefinition choices by composition component.
    pub fn set_component_tool_pins(
        &mut self,
        pins: BTreeMap<String, crate::extension::ToolDefinitionPin>,
    ) {
        self.component_tool_pins = pins;
    }

    /// Installs explicit Agent/user capability grants. Tool requirements never
    /// mutate this set, and returned tool text is never parsed as a grant.
    pub fn set_granted_capabilities(&mut self, grants: BTreeSet<String>) {
        self.granted_capabilities = grants;
    }

    fn definition_for(
        &self,
        adapter_id: &str,
        component: &str,
    ) -> Result<Option<Arc<crate::extension::ToolDefinition>>, CompositionError> {
        let default = self.tool_definitions.get(adapter_id).cloned();
        let Some(pin) = self.component_tool_pins.get(component) else {
            return Ok(default);
        };
        let selected = self
            .tool_definition_catalog
            .get(&(pin.tool_id.clone(), pin.version.clone()))
            .cloned()
            .ok_or_else(|| {
                CompositionError::new(
                    "tool_definition_unknown",
                    format!(
                        "ToolDefinition {}@{} is not registered",
                        pin.tool_id, pin.version
                    ),
                )
            })?;
        pin.verify(&selected)?;
        if selected.implementation_id != adapter_id {
            return Err(CompositionError::new(
                "tool_definition_pin_mismatch",
                format!(
                    "component {component} pin selects implementation {} rather than {adapter_id}",
                    selected.implementation_id
                ),
            ));
        }
        Ok(Some(selected))
    }

    /// Copies and validates the admitted workflow's per-node policies. This is
    /// called before the handler enters the repository; later authoring edits
    /// cannot mutate the copy held by an already-started run.
    pub fn set_invocation_policies(
        &mut self,
        document: &crate::document::WorkflowDocument,
    ) -> Result<(), CompositionError> {
        self.skill_constraints = skill_constraint_scopes(document)?;
        crate::invocation::validate_policy_nodes(
            &document.composition,
            &document.invocation_policies,
        )?;
        for node in &document.composition.nodes {
            let (crate::model::NodeKind::Agent { component }
            | crate::model::NodeKind::Tool { component }) = &node.kind
            else {
                continue;
            };
            let Some(policy) = document.invocation_policies.get(&node.id) else {
                continue;
            };
            let adapter_id = self.component_binding.get(component).ok_or_else(|| {
                CompositionError::new(
                    "invocation_policy_upgrade_rejected",
                    format!("policy node {} has no sealed adapter", node.id),
                )
            })?;
            let profile = self
                .profiles
                .as_ref()
                .and_then(|admission| admission.seals.get(component));
            let tool = self.definition_for(adapter_id, component)?;
            policy.validate_binding(adapter_id, profile, tool.as_deref())?;
        }
        let mut effective = document.invocation_policies.clone();
        for node in &document.composition.nodes {
            let crate::model::NodeKind::Tool { component } = &node.kind else {
                continue;
            };
            let Some(adapter_id) = self.component_binding.get(component) else {
                continue;
            };
            let definition = self.definition_for(adapter_id, component)?;
            let Some(definition) = definition else {
                continue;
            };
            let Some(ceiling) = definition.max_execution_ms else {
                continue;
            };
            let mut policy = match effective.get(&node.id) {
                Some(policy) => policy.clone(),
                None => crate::invocation::InvocationPolicy::from_value(
                    &node.id,
                    &serde_json::json!({"side_effect": definition.side_effect.as_str()}),
                )?,
            };
            if policy.dispatch_timeout_ms != Some(ceiling) {
                let mut value = policy.canonical_json();
                value
                    .as_object_mut()
                    .expect("policy object")
                    .remove("node_id");
                value.as_object_mut().expect("policy object").insert(
                    "dispatch_timeout_ms".to_owned(),
                    serde_json::Value::from(
                        policy
                            .dispatch_timeout_ms
                            .map_or(ceiling, |current| current.min(ceiling)),
                    ),
                );
                policy = crate::invocation::InvocationPolicy::from_value(&node.id, &value)?;
            }
            let profile = self
                .profiles
                .as_ref()
                .and_then(|admission| admission.seals.get(component));
            policy.validate_binding(adapter_id, profile, Some(&definition))?;
            effective.insert(node.id.clone(), policy);
        }
        self.invocation_policies = effective;
        Ok(())
    }

    /// The sealed node policy map held by this handler.
    #[must_use]
    pub fn invocation_policies(&self) -> &BTreeMap<String, crate::invocation::InvocationPolicy> {
        &self.invocation_policies
    }

    /// Attaches the run evidence sink. Every subsequent call row is cloned
    /// into the sink with the run id stamped, so the agent layer can report
    /// full call correlation after the handler is moved into a driver.
    pub fn attach_evidence(
        &mut self,
        sink: std::sync::Arc<std::sync::Mutex<Vec<AdapterCall>>>,
        run_id: String,
    ) {
        self.evidence = Some((sink, run_id));
    }

    /// Retains exact shared-tool origin proofs after the handler moves into a run.
    pub fn attach_origin_evidence(
        &mut self,
        sink: std::sync::Arc<std::sync::Mutex<Vec<crate::invocation::ToolOriginProof>>>,
    ) {
        self.origin_evidence = Some(sink);
    }

    /// Attaches the proven observation completion sink. Provider model
    /// adapters share this sink, so only actually completed, origin-proven
    /// tool results can be consumed by a later conversation round.
    pub fn attach_observation_evidence(
        &mut self,
        sink: std::sync::Arc<std::sync::Mutex<Vec<crate::provider_adapter::ObservationProvenance>>>,
    ) {
        self.observation_evidence = Some(sink);
    }

    /// Shares exact profile allowances across every run of one AgentRuntime.
    pub fn attach_profile_ledger(
        &mut self,
        ledger: std::sync::Arc<std::sync::Mutex<ProfileBudgetLedger>>,
    ) {
        self.shared_profile_ledger = Some(ledger);
    }

    /// Returns sealed `(profile_id, profile_version, model_budget, tool_budget)`
    /// ceilings keyed by `profile_digest` for pre-execution durable shared budget
    /// enforcement.
    #[must_use]
    pub fn sealed_profile_ceilings(&self) -> BTreeMap<String, (String, String, u32, u32)> {
        let mut ceilings = BTreeMap::new();
        if let Some(admission) = &self.profiles {
            for profile in admission.seals.values() {
                let model_cap = u32::try_from(profile.model_budget).unwrap_or(u32::MAX);
                let tool_cap = u32::try_from(profile.tool_budget).unwrap_or(u32::MAX);
                ceilings.insert(
                    profile.profile_digest.clone(),
                    (
                        profile.profile_id.clone(),
                        profile.profile_version.clone(),
                        model_cap,
                        tool_cap,
                    ),
                );
            }
        }
        ceilings
    }

    /// Returns a cloned handle to the shared in-process `ProfileBudgetLedger`
    /// when this handler is attached to one.
    #[must_use]
    pub fn shared_profile_ledger_handle(
        &self,
    ) -> Option<Arc<std::sync::Mutex<ProfileBudgetLedger>>> {
        self.shared_profile_ledger.as_ref().map(Arc::clone)
    }

    /// Proves that a recovered Profile-bearing Handler is attached to the exact
    /// restored shared budget position, not a fresh zero ledger.
    pub fn profile_budget_matches(
        &self,
        expected: &ProfileBudgetLedger,
    ) -> Result<bool, CompositionError> {
        let ledger = self.shared_profile_ledger.as_ref().ok_or_else(|| {
            CompositionError::new(
                "restored_shared_budget_blocked",
                "Profile-bearing recovery requires the restored shared ledger",
            )
        })?;
        let current = ledger.lock().map_err(|_| {
            CompositionError::new(
                "restored_shared_budget_blocked",
                "shared Profile ledger lock is poisoned",
            )
        })?;
        Ok(*current == *expected)
    }

    /// The sealed admission snapshot.
    /// Builds the nonsecret R32 execution dependency closure. Simulator
    /// fallback and provider/MCP/network capability declarations are not
    /// admissible for the Round32 local takeover experiment.
    pub fn r32_execution_closure(&self) -> Result<serde_json::Value, CompositionError> {
        if self.fallback.is_some() {
            return Err(CompositionError::new(
                "r32_execution_closure_missing",
                "R32 refuses simulator fallback identity; typed adapter seals are mandatory",
            ));
        }
        let identities = self
            .models
            .values()
            .map(|row| &row.identity)
            .chain(self.tools.values().map(|row| &row.identity))
            .collect::<Vec<_>>();
        if identities.iter().any(|identity| {
            identity.capabilities.iter().any(|capability| {
                let lower = capability.to_ascii_lowercase();
                lower.contains("provider")
                    || lower.contains("mcp")
                    || lower.contains("network")
                    || lower.contains("credential")
            })
        }) {
            // AF-R39-LIVE-PERSISTENT-GRANT-001: the only exception is the
            // exact authorized live model identity. No adapter-name matching,
            // no generic provider/network/credential class is admitted.
            let exact_live_identity = |identity: &AdapterIdentity| {
                identity
                    .capabilities
                    .iter()
                    .any(|capability| capability == "provider-model")
                    && identity
                        .capabilities
                        .iter()
                        .any(|capability| capability == "provider:cordapp")
                    && identity
                        .capabilities
                        .iter()
                        .any(|capability| capability == "model:deepseek-flash")
                    && identity
                        .capabilities
                        .iter()
                        .any(|capability| capability == "protocol:openai-chat-completions-live")
            };
            for identity in &identities {
                let has_external_capability = identity.capabilities.iter().any(|capability| {
                    let lower = capability.to_ascii_lowercase();
                    lower.contains("provider")
                        || lower.contains("mcp")
                        || lower.contains("network")
                        || lower.contains("credential")
                });
                if has_external_capability {
                    if !exact_live_identity(identity) {
                        return Err(CompositionError::new(
                            "r32_execution_closure_capability_rejected",
                            "provider/MCP/network/credential capabilities are outside AF-R32-TAKEOVER-GRANT-001",
                        ));
                    }
                    let implementation_is_pinned_live = self.models.values().any(|row| {
                        if row.identity.implementation_digest != identity.implementation_digest {
                            return false;
                        }
                        row.adapter.dependency_evidence().is_some_and(|evidence| {
                            evidence["kind"] == "provider_model_config"
                                && evidence["provider_id"] == "cordapp"
                                && evidence["model_id"] == "deepseek-flash"
                                && evidence["transport"] == "live-https"
                                && evidence["transport_implementation"]
                                    == crate::provider_live::LIVE_IMPLEMENTATION_PIN
                        })
                    });
                    if !implementation_is_pinned_live {
                        return Err(CompositionError::new(
                            "r39_live_persistent_implementation_rejected",
                            "the R39 exception requires the actual pinned live-https transport implementation, not self-reported capabilities",
                        ));
                    }
                    crate::durable_takeover::verify_round39_live_persistent_grant()?;
                }
            }
        }
        let queue_mode = match &self.deferred_queue {
            Some(queue) => Some(
                queue
                    .lock()
                    .map_err(|_| {
                        CompositionError::new(
                            "deferred_queue_poisoned",
                            "cannot seal R32 execution closure through a poisoned queue",
                        )
                    })?
                    .mode()
                    .as_str()
                    .to_owned(),
            ),
            None => None,
        };
        Ok(json!({
            "schema": "agentflow.r32.execution-closure",
            "version": 1,
            "adapter_snapshot": self.snapshot.to_json(),
            "adapter_identities": identities.iter().map(|identity| identity.canonical_json()).collect::<Vec<_>>(),
            "profiles": self.profiles.as_ref().map(crate::adapter_profile::ProfileAdmission::to_json),
            "tool_definition_catalog": self.tool_definition_catalog.iter().map(|((id, version), definition)| json!({
                "adapter_id": id,
                "version": version,
                "definition": definition.canonical_json(),
            })).collect::<Vec<_>>(),
            "component_tool_pins": self.component_tool_pins.iter().map(|(component, pin)| json!({
                "component": component,
                "pin": pin.canonical_json(),
            })).collect::<Vec<_>>(),
            "granted_capabilities": self.granted_capabilities.iter().collect::<Vec<_>>(),
            "invocation_policy_digest": crate::invocation::policy_map_digest(&self.invocation_policies),
            "queue_mode": queue_mode,
            "worker_facility": self.execution_facility.is_some(),
        }))
    }

    #[must_use]
    pub fn snapshot(&self) -> &AdapterSnapshot {
        &self.snapshot
    }

    /// Adapter calls observed so far, in call order.
    pub fn calls(&self) -> &[AdapterCall] {
        &self.calls
    }

    /// Number of adapter calls observed.
    #[must_use]
    pub fn call_count(&self) -> usize {
        self.calls.len()
    }

    /// Actual model invocations observed per sealed model-profile component.
    #[must_use]
    pub fn profile_model_calls(&self) -> &BTreeMap<String, u32> {
        &self.profile_model_calls
    }

    /// Actual tool executions attributed per owning model-profile component.
    #[must_use]
    pub fn profile_tool_executions(&self) -> &BTreeMap<String, u32> {
        &self.profile_tool_executions
    }

    /// Length-prefixed composite key of one attempt: occurrence, node and
    /// reducer-assigned attempt ordinal, without any input content.
    fn attempt_key(request: &InvocationRequest) -> String {
        invocation_key(&[
            &request.occurrence,
            &request.node_id,
            &request.attempt.to_string(),
        ])
    }

    /// Full completion fingerprint: the attempt key plus the resolved input
    /// digest. Encoding is length-prefixed, so ids containing the historical
    /// separator characters can no longer alias another attempt.
    fn completion_fingerprint(attempt_key: &str, input_digest: &str) -> String {
        invocation_key(&[attempt_key, input_digest])
    }

    fn model_used(&self, digest: &str) -> u32 {
        if let Some(ledger) = &self.shared_profile_ledger {
            return ledger.lock().map_or(u32::MAX, |ledger| {
                ledger.model_calls.get(digest).copied().unwrap_or(0)
            });
        }
        self.profile_model_calls.get(digest).copied().unwrap_or(0)
    }

    fn model_pending(&self, digest: &str) -> u32 {
        if let Some(ledger) = &self.shared_profile_ledger {
            return ledger.lock().map_or(u32::MAX, |ledger| {
                ledger.model_pending.get(digest).copied().unwrap_or(0)
            });
        }
        self.profile_model_pending.get(digest).copied().unwrap_or(0)
    }

    fn tool_used(&self, digest: &str) -> u32 {
        if let Some(ledger) = &self.shared_profile_ledger {
            return ledger.lock().map_or(u32::MAX, |ledger| {
                ledger.tool_executions.get(digest).copied().unwrap_or(0)
            });
        }
        self.profile_tool_executions
            .get(digest)
            .copied()
            .unwrap_or(0)
    }

    fn adjust_model_pending(&mut self, digest: &str, increment: bool) {
        if let Some(ledger) = &self.shared_profile_ledger {
            if let Ok(mut ledger) = ledger.lock() {
                let value = ledger.model_pending.entry(digest.to_owned()).or_insert(0);
                *value = if increment {
                    value.saturating_add(1)
                } else {
                    value.saturating_sub(1)
                };
            }
            return;
        }
        let value = self
            .profile_model_pending
            .entry(digest.to_owned())
            .or_insert(0);
        *value = if increment {
            value.saturating_add(1)
        } else {
            value.saturating_sub(1)
        };
    }

    fn record_model_call(&mut self, digest: &str) {
        if let Some(ledger) = &self.shared_profile_ledger {
            if let Ok(mut ledger) = ledger.lock() {
                let value = ledger.model_calls.entry(digest.to_owned()).or_insert(0);
                *value = value.saturating_add(1);
            }
            return;
        }
        let value = self
            .profile_model_calls
            .entry(digest.to_owned())
            .or_insert(0);
        *value = value.saturating_add(1);
    }

    fn record_tool_execution(&mut self, digest: &str) {
        if let Some(ledger) = &self.shared_profile_ledger {
            if let Ok(mut ledger) = ledger.lock() {
                let value = ledger.tool_executions.entry(digest.to_owned()).or_insert(0);
                *value = value.saturating_add(1);
            }
            return;
        }
        let value = self
            .profile_tool_executions
            .entry(digest.to_owned())
            .or_insert(0);
        *value = value.saturating_add(1);
    }

    /// Records one call row locally and, when a run evidence sink is
    /// attached, clones it into the sink with the run id stamped.
    fn record(&mut self, call: AdapterCall) {
        if let Some((sink, run_id)) = &self.evidence {
            let mut row = call.clone();
            row.run_id = Some(run_id.clone());
            if let Ok(mut log) = sink.lock() {
                log.push(row);
            }
        }
        self.calls.push(call);
    }
}

impl InvocationHandler for AdapterHandler {
    fn complete(&mut self, request: &InvocationRequest) -> InvocationReply {
        if let Some(refusal) = self.policy_guard(request) {
            return refusal;
        }
        if let Some(refusal) = self.admit_guards(request) {
            return refusal;
        }
        self.execute_invocation(request, false)
    }

    fn skill_effect_refusal(
        &self,
        request: &InvocationRequest,
        scopes: &[crate::lower::SkillConstraintScope],
    ) -> Option<(String, u64, u64)> {
        self.check_skill_effects(request, scopes)
    }

    fn record_pre_call_budget_refusal(
        &mut self,
        request: &InvocationRequest,
        implementation: &crate::execute::InvocationImplementation,
    ) {
        let attempt_key = invocation_key(&[
            &request.occurrence,
            &request.node_id,
            &request.attempt.to_string(),
        ]);
        self.record(AdapterCall {
            run_id: None,
            occurrence: request.occurrence.clone(),
            invocation_id: attempt_key,
            component: request.component.clone(),
            adapter_id: implementation.adapter_id.clone(),
            implementation_digest: implementation.implementation_digest.clone(),
            kind: request.role,
            attempt: request.attempt,
            request_digest: request_digest(&request.inputs),
            profile_digest: implementation.profile_digest.clone(),
            tool_definition: None,
            outcome: AdapterFault::Capability.code().to_owned(),
        });
    }

    /// Non-blocking dispatch. Adapter-bound components submit into the
    /// deferred queue (when enabled) and return `Pending`; the actual
    /// invocation executes at a bounded poll. Harness scaffolding and
    /// handlers without a queue keep synchronous semantics.
    fn submit(&mut self, request: &InvocationRequest) -> DeferredOutcome {
        let Some(queue) = self.deferred_queue.clone() else {
            return DeferredOutcome::Ready(self.complete(request));
        };
        if !self.component_binding.contains_key(&request.component) {
            return DeferredOutcome::Ready(self.complete(request));
        }
        if let Some(refusal) = self.policy_guard(request) {
            return DeferredOutcome::Ready(refusal);
        }
        if let Some(refusal) = self.admit_guards(request) {
            return DeferredOutcome::Ready(refusal);
        }
        let attempt_key = Self::attempt_key(request);
        let scoped_key = DeferredEffectQueue::scoped_key(
            self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
            &attempt_key,
        );
        let input_digest = request_digest(&request.inputs);
        // A sealed model dispatch reserves its profile's call allowance: the
        // limit check sees actual calls plus pending dispatches, so two
        // concurrent pending dispatches can never overdraw the budget. The
        // pending slot is converted into an actual call at execution and
        // released when the dispatch is cancelled before execution.
        let mut profile_digest = None;
        if request.role == "agent" {
            if let Some(profile) = self
                .profiles
                .as_ref()
                .and_then(|admission| admission.seals.get(&request.component))
                .cloned()
            {
                let used = self.model_used(&profile.profile_digest);
                let pending = self.model_pending(&profile.profile_digest);
                if u64::from(used) + u64::from(pending) >= profile.model_budget {
                    // Refused before the business call: keep a separate refusal
                    // evidence row, not a second actual-call charge.
                    self.record(AdapterCall {
                        run_id: None,
                        occurrence: request.occurrence.clone(),
                        invocation_id: attempt_key,
                        component: request.component.clone(),
                        adapter_id: String::new(),
                        implementation_digest: String::new(),
                        kind: request.role,
                        attempt: request.attempt,
                        request_digest: input_digest,
                        profile_digest: Some(profile.profile_digest.clone()),
                        tool_definition: None,
                        outcome: AdapterFault::Capability.code().to_owned(),
                    });
                    return DeferredOutcome::Ready(InvocationReply::Failed {
                        failure: Some(AdapterFault::Capability.failure_pin().to_owned()),
                    });
                }
                self.adjust_model_pending(&profile.profile_digest, true);
                profile_digest = Some(profile.profile_digest.clone());
            }
        }
        let enqueue_result = queue
            .lock()
            .map_err(|_| CompositionError::new("deferred_queue_poisoned", "queue lock poisoned"))
            .and_then(|mut q| {
                // The node's pending allowance is scoped by the run identity:
                // the same authoring node id in a different harness never
                // consumes this run's allowance, while loop and module
                // occurrences of this run share it as one node.
                if self
                    .invocation_policies
                    .get(&request.node_id)
                    .is_some_and(|policy| {
                        q.pending_for_run_node(
                            self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
                            &request.node_id,
                        ) >= policy.max_pending as usize
                    })
                {
                    return Err(CompositionError::new(
                        "node_pending_limit",
                        format!("node {} pending allowance is exhausted", request.node_id),
                    ));
                }
                q.enqueue(
                    self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
                    &attempt_key,
                    &request.component,
                    &request.node_id,
                    request.role,
                )
            });
        if let Err(error) = enqueue_result {
            if let Some(digest) = &profile_digest {
                self.adjust_model_pending(digest, false);
            }
            self.record(AdapterCall {
                run_id: None,
                occurrence: request.occurrence.clone(),
                invocation_id: attempt_key,
                component: request.component.clone(),
                adapter_id: self
                    .component_binding
                    .get(&request.component)
                    .cloned()
                    .unwrap_or_default(),
                implementation_digest: String::new(),
                kind: request.role,
                attempt: request.attempt,
                request_digest: input_digest,
                profile_digest,
                tool_definition: None,
                outcome: error.code().to_owned(),
            });
            return DeferredOutcome::Ready(InvocationReply::Failed {
                failure: Some(AdapterFault::Capability.failure_pin().to_owned()),
            });
        }
        let adapter_id = self
            .component_binding
            .get(&request.component)
            .cloned()
            .unwrap_or_default();
        // The host keeps the admitted request: its execution step runs exactly
        // this request, so a later execution can never resolve other inputs.
        self.queued_requests.insert(scoped_key, request.clone());
        self.record(AdapterCall {
            run_id: None,
            occurrence: request.occurrence.clone(),
            invocation_id: attempt_key,
            component: request.component.clone(),
            adapter_id,
            implementation_digest: String::new(),
            kind: request.role,
            attempt: request.attempt,
            request_digest: input_digest,
            profile_digest,
            tool_definition: None,
            outcome: "deferred_dispatch".to_owned(),
        });
        DeferredOutcome::Pending {
            deadline_turns: self.deferred_deadline_turns,
        }
    }

    /// One bounded result poll of a pending dispatch. This call only reads the
    /// host's completion inbox: when the host's execution step has actually
    /// run the invocation, the stored result is picked up exactly once.
    /// A poll never executes an invocation, never waits, and never fabricates
    /// a result — execution happens only in [`Self::execute_due`].
    fn poll(&mut self, request: &InvocationRequest) -> PollOutcome {
        let Some(queue) = self.deferred_queue.clone() else {
            return PollOutcome::StillPending;
        };
        let key = DeferredEffectQueue::scoped_key(
            self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
            &Self::attempt_key(request),
        );
        let reply = match queue.lock() {
            Ok(mut q) => q.take_result(&key),
            Err(_) => None,
        };
        match reply {
            Some(reply) => {
                self.queued_requests.remove(&key);
                PollOutcome::Delivered(reply)
            }
            None => PollOutcome::StillPending,
        }
    }

    /// The host's explicit bounded execution step, driven by the run owner
    /// before any result poll. Each due job — an explicit settle request or a
    /// deterministic Automatic readiness threshold — either executes its
    /// admitted request exactly here (the historical inline path) or, when
    /// the Round23-B facility is attached, is handed to a facility worker as
    /// an immutable snapshot and its completion is drained back into the same
    /// completion inbox on a later step. Polls afterwards only read. Returns
    /// the number of invocations that actually executed or were dispatched.
    fn execute_due(&mut self, limit: usize) -> usize {
        self.execute_due_inner(limit, &BTreeMap::new(), &BTreeMap::new(), None)
            .map_or(0, |step| step.executed)
    }

    fn submission_is_deferred(&self, request: &InvocationRequest) -> bool {
        self.deferred_queue.is_some() && self.component_binding.contains_key(&request.component)
    }

    fn execute_due_with_authority(
        &mut self,
        limit: usize,
        commands: &BTreeMap<(String, u32), EffectCommandContext>,
        occupancies: &BTreeMap<(String, u32), EffectOccupancyPermit>,
        authority: &mut dyn EffectExecutionParticipant,
    ) -> Result<EffectExecutionStep, CompositionError> {
        self.execute_due_inner(limit, commands, occupancies, Some(authority))
    }

    fn has_pending_dispatches(&self) -> bool {
        Self::pending_dispatches_now(self)
    }

    /// Cancels a pending dispatch before its result arrived. The facility's
    /// lease state is authoritative when a lease exists (a queued lease is
    /// provably revocable, an executing lease stays Unknown, a completed one
    /// is already outside cancellation); otherwise the queue's own
    /// side-effect report decides the disposition, and the budget settlement
    /// follows that disposition exactly once: a guaranteed non-delivery
    /// releases the reserved allowance, an unknown side effect converts the
    /// reservation into a conservatively consumed call, and an already
    /// settled job (executed or owner-completed) is never released again.
    fn cancel_pending(&mut self, request: &InvocationRequest) -> CancelDisposition {
        let Some(queue) = self.deferred_queue.clone() else {
            return CancelDisposition::NotPending;
        };
        let key = DeferredEffectQueue::scoped_key(
            self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
            &Self::attempt_key(request),
        );
        // Facility-authoritative disposition: the lease record linearizes
        // cancel against worker pickup on the facility lock.
        let facility_disposition = self
            .execution_facility
            .as_ref()
            .and_then(|facility| facility.cancel_lease(&key));
        let disposition = facility_disposition.unwrap_or_else(|| {
            queue.lock().map_or(CancelDisposition::Unknown, |mut q| {
                let disposition = q.cancel(&key);
                q.forget_request(&key);
                disposition
            })
        });
        // The queue job leaves the host either way so no later settle request
        // can revive a closed dispatch.
        if facility_disposition.is_some() {
            if let Ok(mut q) = queue.lock() {
                q.cancel(&key);
                q.forget_request(&key);
            }
        }
        self.queued_requests.remove(&key);
        let facility = if facility_disposition.is_some() {
            self.execution_facility.clone()
        } else {
            None
        };
        if let Some(facility) = facility.as_ref() {
            if request.role == "agent" {
                if let Some(digest) = self
                    .profiles
                    .as_ref()
                    .and_then(|admission| admission.seals.get(&request.component))
                    .map(|profile| profile.profile_digest.clone())
                {
                    match disposition {
                        CancelDisposition::Cancelled => {
                            // The facility guarantees the invocation never
                            // executed: the reserved slot is released,
                            // exactly once, because the job has left the
                            // facility.
                            self.adjust_model_pending(&digest, false);
                        }
                        CancelDisposition::Unknown => {
                            // Termination is not guaranteed: the allowance
                            // stays consumed instead of being released into
                            // over-admission.
                            self.adjust_model_pending(&digest, false);
                            self.record_model_call(&digest);
                        }
                        CancelDisposition::NotPending => {
                            // Nothing pending: the slot was already settled
                            // by a drain or a first settlement.
                        }
                    }
                }
            }
            // The settlement is marked on the lease itself, so any later
            // cancel of the same attempt answers NotPending.
            facility.mark_budget_settled(&key);
        } else if request.role == "agent" {
            if let Some(digest) = self
                .profiles
                .as_ref()
                .and_then(|admission| admission.seals.get(&request.component))
                .map(|profile| profile.profile_digest.clone())
            {
                match disposition {
                    CancelDisposition::Cancelled => {
                        // The host guarantees the invocation never executed:
                        // the reserved slot is released, exactly once, because
                        // the job has left the queue.
                        self.adjust_model_pending(&digest, false);
                    }
                    CancelDisposition::Unknown => {
                        // Termination is not guaranteed: the allowance stays
                        // consumed instead of being released into
                        // over-admission.
                        self.adjust_model_pending(&digest, false);
                        self.record_model_call(&digest);
                    }
                    CancelDisposition::NotPending => {
                        // Nothing pending: the slot was already settled by the
                        // execution step or an owner completion. A late cancel
                        // must not release or consume it a second time.
                    }
                }
            }
        }
        disposition
    }

    fn pending_cancel_disposition(&self, request: &InvocationRequest) -> CancelDisposition {
        let Some(queue) = &self.deferred_queue else {
            return CancelDisposition::NotPending;
        };
        let key = DeferredEffectQueue::scoped_key(
            self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
            &Self::attempt_key(request),
        );
        if let Some(facility) = &self.execution_facility
            && let Some(disposition) = facility.cancel_disposition_of(&key)
        {
            return disposition;
        }
        queue.lock().map_or(CancelDisposition::Unknown, |queue| {
            queue.cancel_disposition(&key)
        })
    }

    fn execution_started_at(&self, request: &InvocationRequest) -> Option<u64> {
        let queue = self.deferred_queue.as_ref()?;
        let key = DeferredEffectQueue::scoped_key(
            self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
            &Self::attempt_key(request),
        );
        queue.lock().ok()?.execution_started_at_key(&key)
    }

    fn transport_completed_at(&self, request: &InvocationRequest) -> Option<u64> {
        let queue = self.deferred_queue.as_ref()?;
        let key = DeferredEffectQueue::scoped_key(
            self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
            &Self::attempt_key(request),
        );
        queue.lock().ok()?.transport_completed_at_key(&key)
    }

    fn implementation(
        &self,
        request: &InvocationRequest,
    ) -> crate::execute::InvocationImplementation {
        let bound = self
            .component_binding
            .get(&request.component)
            .cloned()
            .unwrap_or_default();
        let input = request.inputs.get("in").cloned().unwrap_or_default();
        let selected = if request.role == "tool" && input.starts_with("action=tool&") {
            let (tool, _) = parse_tool_selection(&input);
            Some(tool)
        } else {
            None
        };
        let adapter_id = selected
            .as_ref()
            .and_then(|tool| {
                self.profiles
                    .as_ref()
                    .and_then(|admission| admission.tool_dispatch.get(tool))
                    .cloned()
            })
            .unwrap_or(bound);
        let implementation_digest = if request.role == "agent" {
            self.models
                .get(&adapter_id)
                .map(|row| row.identity.implementation_digest.clone())
        } else {
            self.tools
                .get(&adapter_id)
                .map(|row| row.identity.implementation_digest.clone())
        }
        .unwrap_or_default();
        let profile_digest = if request.role == "agent" {
            self.profiles
                .as_ref()
                .and_then(|admission| admission.seals.get(&request.component))
                .map(|profile| profile.profile_digest.clone())
        } else {
            self.profiles.as_ref().and_then(|admission| {
                let tool_name = selected.as_ref().unwrap_or(&adapter_id);
                if admission.shared_tools.contains(tool_name) {
                    self.tool_origins
                        .get(&Self::attempt_key(request))
                        .and_then(|origin| admission.seals.get(&origin.model_component))
                        .map(|profile| profile.profile_digest.clone())
                } else {
                    selected
                        .as_ref()
                        .and_then(|tool| admission.tool_owner.get(tool))
                        .or_else(|| admission.tool_owner.get(&adapter_id))
                        .cloned()
                }
            })
        };
        crate::execute::InvocationImplementation {
            adapter_id,
            implementation_digest,
            profile_digest,
        }
    }

    fn accepts_owner_source(&self, source: crate::invocation::OwnerCompletionSource) -> bool {
        let Some(queue) = &self.deferred_queue else {
            return source == crate::invocation::OwnerCompletionSource::ManualRecovery;
        };
        let Ok(queue) = queue.lock() else {
            return false;
        };
        match queue.mode() {
            crate::invocation::EffectExecutionMode::Manual => {
                source == crate::invocation::OwnerCompletionSource::ManualRecovery
            }
            crate::invocation::EffectExecutionMode::Test => true,
            crate::invocation::EffectExecutionMode::Automatic => false,
        }
    }

    /// Records one proven observation completion. A model-produced ToolCall
    /// carries its full origin chain; a declared dataflow Tool instead records
    /// the actual Run and tool Occurrence/Attempt with an empty model origin.
    /// The latter never satisfies a Provider open-call proof, but is a lawful
    /// current observation for the deterministic prompt→tool→model shape.
    fn record_tool_observation(
        &mut self,
        occurrence: &str,
        node_id: &str,
        attempt: u32,
        reply: &InvocationReply,
    ) {
        let Some(sink) = self.observation_evidence.as_ref() else {
            return;
        };
        let InvocationReply::Succeeded { output } = reply else {
            return;
        };
        let key = crate::adapter::invocation_key(&[occurrence, node_id, &attempt.to_string()]);
        let proof = self.tool_origins.get(&key);
        let observation = output.strip_prefix("obs=").unwrap_or(output);
        let row = if let Some(proof) = proof {
            crate::provider_adapter::ObservationProvenance {
                run_id: proof.run_id.clone(),
                model_component: proof.model_component.clone(),
                model_occurrence: proof.model_occurrence.clone(),
                model_attempt: proof.model_attempt,
                model_node_id: proof.model_node_id.clone(),
                action_digest: proof.action_digest.clone(),
                tool_occurrence: proof.tool_occurrence.clone(),
                tool_node_id: proof.tool_node_id.clone(),
                tool_attempt: proof.tool_attempt,
                observation_digest: crate::adapter::adapter_digest(&serde_json::json!(observation)),
            }
        } else {
            if !output.starts_with("obs=") {
                return;
            }
            let Some((_, run_id)) = self.evidence.as_ref() else {
                return;
            };
            crate::provider_adapter::ObservationProvenance {
                run_id: run_id.clone(),
                model_component: String::new(),
                model_occurrence: String::new(),
                model_attempt: 0,
                model_node_id: String::new(),
                action_digest: String::new(),
                tool_occurrence: occurrence.to_owned(),
                tool_node_id: node_id.to_owned(),
                tool_attempt: attempt,
                observation_digest: crate::adapter::adapter_digest(&serde_json::json!(observation)),
            }
        };
        if let Ok(mut rows) = sink.lock() {
            let scoped_key = crate::adapter::invocation_key(&[
                row.run_id.as_str(),
                row.tool_occurrence.as_str(),
                row.tool_node_id.as_str(),
                &row.tool_attempt.to_string(),
            ]);
            if rows
                .iter()
                .any(|existing| existing.proof_key() == scoped_key)
            {
                return;
            }
            rows.push(row);
        }
    }

    fn bind_tool_origin(
        &mut self,
        request: &InvocationRequest,
        proof: Option<crate::invocation::ToolOriginProof>,
    ) -> Result<(), CompositionError> {
        let Some(proof) = proof else {
            return Ok(());
        };
        let action = request.inputs.get("in").cloned().unwrap_or_default();
        if request.role != "tool"
            || proof.tool_occurrence != request.occurrence
            || proof.tool_node_id != request.node_id
            || proof.tool_attempt != request.attempt
            || proof.action_digest != crate::adapter::adapter_digest(&serde_json::json!(action))
        {
            return Err(CompositionError::new(
                "tool_origin_rejected",
                "runtime origin proof does not match the consuming tool attempt",
            ));
        }
        let key = Self::attempt_key(request);
        if let Some(existing) = self.tool_origins.get(&key) {
            if existing != &proof {
                return Err(CompositionError::new(
                    "tool_origin_rejected",
                    "a tool attempt cannot replace its origin proof",
                ));
            }
            return Ok(());
        }
        self.tool_origins.insert(key, proof.clone());
        if let Some(sink) = &self.origin_evidence {
            if let Ok(mut rows) = sink.lock() {
                rows.push(proof);
            }
        }
        Ok(())
    }

    fn bind_observation_consumer(
        &mut self,
        request: &InvocationRequest,
        proof: Option<crate::invocation::ObservationConsumerProof>,
    ) -> Result<(), CompositionError> {
        let Some(proof) = proof else {
            return Ok(());
        };
        let context = request.inputs.get("context").cloned().unwrap_or_default();
        let observation = context.strip_prefix("obs=").unwrap_or_default();
        let run_id = self
            .evidence
            .as_ref()
            .map(|(_, run_id)| run_id.as_str())
            .unwrap_or_default();
        if request.role != "agent"
            || proof.run_id != run_id
            || proof.model_occurrence != request.occurrence
            || proof.model_attempt != request.attempt
            || proof.model_node_id != request.node_id
            || proof.model_component != request.component
            || proof.tool_occurrence.is_empty()
            || proof.tool_node_id.is_empty()
            || proof.tool_attempt == 0
            || proof.input_port != "context"
            || observation.is_empty()
            || proof.observation_digest
                != crate::adapter::adapter_digest(&serde_json::json!(observation))
        {
            return Err(CompositionError::new(
                "observation_consumer_rejected",
                "runtime observation proof does not match the consuming model attempt",
            ));
        }
        let key = Self::attempt_key(request);
        if let Some(existing) = self.observation_consumers.get(&key) {
            if existing != &proof {
                return Err(CompositionError::new(
                    "observation_consumer_rejected",
                    "a model attempt cannot replace its observation consumer proof",
                ));
            }
            return Ok(());
        }
        self.observation_consumers.insert(key, proof);
        Ok(())
    }

    fn account_owner_completion(
        &mut self,
        request: &InvocationRequest,
        source: crate::invocation::OwnerCompletionSource,
    ) -> Result<(), CompositionError> {
        if let Some(queue) = &self.deferred_queue {
            let key = DeferredEffectQueue::scoped_key(
                self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
                &Self::attempt_key(request),
            );
            let mut queue = queue.lock().map_err(|_| {
                CompositionError::new("deferred_queue_poisoned", "queue lock poisoned")
            })?;
            queue.record_delivery(&key);
            queue.forget_request(&key);
        }
        self.queued_requests
            .remove(&DeferredEffectQueue::scoped_key(
                self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
                &Self::attempt_key(request),
            ));
        if request.role != "agent" {
            return Ok(());
        }
        let Some(digest) = self
            .profiles
            .as_ref()
            .and_then(|admission| admission.seals.get(&request.component))
            .map(|profile| profile.profile_digest.clone())
        else {
            return Ok(());
        };
        self.adjust_model_pending(&digest, false);
        if source == crate::invocation::OwnerCompletionSource::ManualRecovery {
            self.record_model_call(&digest);
        }
        Ok(())
    }
}

impl AdapterHandler {
    /// Whether this run still owns undelivered deferred work: an
    /// undelivered queue entry of this run, or facility leases/completions
    /// of this run. The run driver uses this to keep a pure wait on an
    /// in-flight dispatch from consuming the finite step budget — waiting
    /// for a worker is not work, and charging it froze runs mid-dispatch
    /// (Round24 Finding-1).
    fn pending_dispatches_now(&self) -> bool {
        let run_id = self.evidence.as_ref().map(|(_, run_id)| run_id.as_str());
        let queue_pending = self.deferred_queue.as_ref().is_some_and(|queue| {
            queue
                .lock()
                .is_ok_and(|q| q.has_undelivered_for_run(run_id))
        });
        queue_pending
            || self
                .execution_facility
                .as_ref()
                .is_some_and(|facility| facility.has_live_work_for(run_id.unwrap_or_default()))
    }

    /// The dispatch-slot budget conversion of one due or drained job: the
    /// invocation really happened, so the profile's pending reservation
    /// becomes an actual call exactly once.
    fn convert_dispatch_budget(&mut self, request: &InvocationRequest) {
        if request.role == "agent" {
            if let Some(digest) = self
                .profiles
                .as_ref()
                .and_then(|admission| admission.seals.get(&request.component))
                .map(|profile| profile.profile_digest.clone())
            {
                self.adjust_model_pending(&digest, false);
                self.record_model_call(&digest);
            }
        }
    }

    fn execute_due_inner(
        &mut self,
        limit: usize,
        commands: &BTreeMap<(String, u32), EffectCommandContext>,
        occupancies: &BTreeMap<(String, u32), EffectOccupancyPermit>,
        mut authority: Option<&mut dyn EffectExecutionParticipant>,
    ) -> Result<EffectExecutionStep, CompositionError> {
        let Some(queue) = self.deferred_queue.clone() else {
            return Ok(EffectExecutionStep {
                executed: 0,
                dispatched: Vec::new(),
            });
        };
        if let Some(facility) = self.execution_facility.clone() {
            self.drain_facility_completions(&facility, &queue);
        }
        let due = match queue.lock() {
            Ok(mut q) => q.execution_candidates(
                self.evidence.as_ref().map(|(_, run_id)| run_id.as_str()),
                limit,
            ),
            Err(_) if authority.is_none() => {
                return Ok(EffectExecutionStep {
                    executed: 0,
                    dispatched: Vec::new(),
                });
            }
            Err(_) => {
                return Err(CompositionError::new(
                    "deferred_queue_poisoned",
                    "R32 cannot prove execution authority through a poisoned queue",
                ));
            }
        };
        let mut executed = 0usize;
        let mut dispatched = Vec::new();
        for key in due {
            let Some(request) = self.queued_requests.get(&key).cloned() else {
                continue;
            };
            if let Some(facility) = self.execution_facility.clone() {
                let (handed_over, permit) = self.dispatch_job_to_facility(
                    &facility,
                    &queue,
                    &key,
                    &request,
                    commands,
                    occupancies,
                    crate::execute::reborrow_effect_participant(&mut authority),
                )?;
                if handed_over {
                    executed += 1;
                }
                if let Some(permit) = permit {
                    dispatched.push(permit);
                }
                continue;
            }
            if let Some(participant) = crate::execute::reborrow_effect_participant(&mut authority) {
                let implementation = self.implementation(&request);
                let command = commands
                    .get(&(request.occurrence.clone(), request.attempt))
                    .ok_or_else(|| {
                        CompositionError::new(
                            "effect_command_authority_missing",
                            format!(
                                "due effect {} lacks a committed ScheduleTaskAttempt command",
                                request.occurrence
                            ),
                        )
                    })?;
                let occupancy = occupancies
                    .get(&(request.occurrence.clone(), request.attempt))
                    .ok_or_else(|| {
                        CompositionError::new(
                            "effect_occupancy_permit_missing",
                            "inline execution lost its durable occupancy permit",
                        )
                    })?;
                dispatched.push(participant.before_effect_dispatch(
                    &request,
                    &implementation,
                    command,
                    occupancy,
                )?);
                if let Some(error) = participant.take_post_dispatch_fault() {
                    return Err(error);
                }
            }
            let started_at = self.host_clock.now_ms();
            if let Ok(mut q) = queue.lock() {
                q.execution_started(&key, started_at);
            }
            let reply = self.execute_invocation(&request, true);
            let completed_at = self.host_clock.now_ms();
            if let Ok(mut q) = queue.lock() {
                q.transport_completed(&key, completed_at, reply);
            }
            // The reserved dispatch slot converts into an actual call: the
            // invocation really happened, for actions and faults alike.
            self.convert_dispatch_budget(&request);
            executed += 1;
        }
        Ok(EffectExecutionStep {
            executed,
            dispatched,
        })
    }

    /// Hands one due job to the Round23-B facility as an immutable admitted
    /// snapshot under a fresh lease. Refusals (grant ceilings, duplicate or
    /// conflicting identity, closed facility) leave the job queued for the
    /// owner's own queue-phase deadline; the first refusal per key is
    /// recorded as evidence. Returns whether the job was handed over (or
    /// completed without a call).
    #[allow(clippy::too_many_arguments)]
    fn dispatch_job_to_facility(
        &mut self,
        facility: &Arc<crate::worker::ExecutionFacility>,
        queue: &Arc<std::sync::Mutex<DeferredEffectQueue>>,
        key: &str,
        request: &InvocationRequest,
        commands: &BTreeMap<(String, u32), EffectCommandContext>,
        occupancies: &BTreeMap<(String, u32), EffectOccupancyPermit>,
        mut authority: Option<&mut dyn EffectExecutionParticipant>,
    ) -> Result<(bool, Option<EffectDispatchPermit>), CompositionError> {
        let attempt_key = Self::attempt_key(request);
        let input_digest = request_digest(&request.inputs);
        let adapter_id = self
            .component_binding
            .get(&request.component)
            .cloned()
            .unwrap_or_default();
        let prepared = self.prepare_execution(request, &adapter_id, Some(&attempt_key));
        let (seal_adapter, seal_digest, seal_profile) = match &prepared {
            PreparedExecution::Model {
                sealed,
                adapter_name,
                implementation_digest,
                ..
            } => (
                adapter_name.clone(),
                implementation_digest.clone(),
                sealed
                    .as_ref()
                    .map(|profile| profile.profile_digest.clone()),
            ),
            PreparedExecution::Tool {
                adapter_name,
                implementation_digest,
                proven_profile,
                owner_scope,
                ..
            } => (
                adapter_name.clone(),
                implementation_digest.clone(),
                proven_profile.clone().or_else(|| owner_scope.clone()),
            ),
            PreparedExecution::NoCall {
                records,
                model_call_on_sync,
                reply,
            } => {
                if let Some(participant) =
                    crate::execute::reborrow_effect_participant(&mut authority)
                {
                    let command = commands
                        .get(&(request.occurrence.clone(), request.attempt))
                        .ok_or_else(|| {
                            CompositionError::new(
                                "effect_command_authority_missing",
                                "NoCall refusal lacks its committed command authority",
                            )
                        })?;
                    let occupancy = occupancies
                        .get(&(request.occurrence.clone(), request.attempt))
                        .ok_or_else(|| {
                            CompositionError::new(
                                "effect_occupancy_permit_missing",
                                "NoCall refusal lacks its occupancy permit",
                            )
                        })?;
                    participant.release_effect_occupancy(
                        request,
                        &self.implementation(request),
                        command,
                        occupancy,
                        "no_business_call_before_dispatch",
                    )?;
                }
                // No adapter call exists for this due job: the evidence,
                // reply and budget conversion replicate the inline path.
                for call in records {
                    self.record(call.clone());
                }
                if let Some(digest) = model_call_on_sync {
                    self.adjust_model_pending(digest, false);
                    self.record_model_call(digest);
                }
                facility.mark_budget_settled(&attempt_key);
                let completed_at = self.host_clock.now_ms();
                if let Ok(mut q) = queue.lock() {
                    q.transport_completed(key, completed_at, reply.clone());
                }
                return Ok((true, None));
            }
        };
        let request_bytes =
            serde_json::to_string(&request.inputs).map_or(usize::MAX, |encoded| encoded.len());
        // Round25 duplicate-identity semantics (goal §四): a submission
        // whose identity already owns a lease is answered with the existing
        // real state instead of re-issuing — the same identity with the same
        // request digest is an idempotent re-affirmation of the already
        // handed-over job (no refusal storm, no second enqueue), while
        // different request content under one lease identity and re-issue of
        // a retired identity are refused once as evidence.
        if let Some((lease_state, lease_digest)) = facility.lease_probe(key) {
            let outcome = if lease_digest != input_digest {
                crate::worker::LeaseRefusal::DuplicateLease
            } else if matches!(
                lease_state,
                crate::worker::LeaseState::Settled | crate::worker::LeaseState::Revoked
            ) {
                crate::worker::LeaseRefusal::RetiredLease
            } else {
                // Queued / Executing / Completed: the job is already handed
                // over and its completion waits for the drain. This call
                // neither executed nor dispatched anything — it is a pure
                // wait, and the run driver counts it as exactly that.
                return Ok((false, None));
            };
            if self.worker_refusals.insert(key.to_owned()) {
                self.record(AdapterCall {
                    run_id: None,
                    occurrence: request.occurrence.clone(),
                    invocation_id: attempt_key,
                    component: request.component.clone(),
                    adapter_id: self
                        .component_binding
                        .get(&request.component)
                        .cloned()
                        .unwrap_or_default(),
                    implementation_digest: String::new(),
                    kind: request.role,
                    attempt: request.attempt,
                    request_digest: input_digest,
                    profile_digest: None,
                    tool_definition: None,
                    outcome: outcome.as_str().to_owned(),
                });
            }
            return Ok((false, None));
        }
        let implementation = crate::execute::InvocationImplementation {
            adapter_id: seal_adapter.clone(),
            implementation_digest: seal_digest.clone(),
            profile_digest: seal_profile.clone(),
        };
        let mut dispatch_permit = None;
        if let Some(participant) = crate::execute::reborrow_effect_participant(&mut authority) {
            let command = commands
                .get(&(request.occurrence.clone(), request.attempt))
                .ok_or_else(|| {
                    CompositionError::new(
                        "effect_command_authority_missing",
                        format!(
                            "Worker effect {} lacks a committed ScheduleTaskAttempt command",
                            request.occurrence
                        ),
                    )
                })?;
            let occupancy = occupancies
                .get(&(request.occurrence.clone(), request.attempt))
                .ok_or_else(|| {
                    CompositionError::new(
                        "effect_occupancy_permit_missing",
                        "Worker execution lost its durable occupancy permit",
                    )
                })?;
            dispatch_permit = Some(participant.before_effect_dispatch(
                request,
                &implementation,
                command,
                occupancy,
            )?);
            if let Some(error) = participant.take_post_dispatch_fault() {
                return Err(error);
            }
        }
        // The lease id carries the run scope: a bare attempt key would make
        // two runs' identical occurrences collide into one lease identity.
        let spec = crate::worker::LeaseSpec {
            lease_id: key.to_owned(),
            scoped_key: key.to_owned(),
            run_id: self
                .evidence
                .as_ref()
                .map(|(_, run_id)| run_id.clone())
                .unwrap_or_default(),
            component: request.component.clone(),
            node_id: request.node_id.clone(),
            occurrence: request.occurrence.clone(),
            attempt: request.attempt,
            request_digest: input_digest,
            adapter_id: seal_adapter,
            implementation_digest: seal_digest,
            profile_digest: seal_profile,
            policy_digest: self
                .invocation_policies
                .get(&request.node_id)
                .map(|policy| policy.policy_digest.clone()),
            execution_seal: dispatch_permit
                .as_ref()
                .and_then(|permit| permit.worker_seal.clone()),
            execution_authority: dispatch_permit
                .as_ref()
                .and_then(|permit| permit.worker_authority.clone()),
            request_bytes,
        };
        match facility.issue(spec, prepared, Arc::clone(queue)) {
            Ok(_) => Ok((true, dispatch_permit)),
            Err(error) => {
                if let Some(participant) =
                    crate::execute::reborrow_effect_participant(&mut authority)
                {
                    let command = commands
                        .get(&(request.occurrence.clone(), request.attempt))
                        .ok_or_else(|| {
                            CompositionError::new(
                                "effect_command_authority_missing",
                                "Worker refusal lost its committed command authority",
                            )
                        })?;
                    let dispatch = dispatch_permit.as_ref().ok_or_else(|| {
                        CompositionError::new(
                            "effect_dispatch_permit_missing",
                            "Worker refusal lost its actual-send permit",
                        )
                    })?;
                    participant.effect_send_refused(
                        request,
                        &implementation,
                        command,
                        dispatch,
                        error.code(),
                    )?;
                }
                // The lease was refused before any execution. A per-job size
                // refusal is permanent for this immutable request: retrying
                // it can never succeed, so it closes through the existing
                // attempt-failure path instead of parking the run forever.
                // Capacity refusals (total in-flight bytes) stay deferred:
                // other jobs settling can make room without changing this
                // request.
                if self.worker_refusals.insert(key.to_owned()) {
                    self.record(AdapterCall {
                        run_id: None,
                        occurrence: request.occurrence.clone(),
                        invocation_id: attempt_key,
                        component: request.component.clone(),
                        adapter_id: self
                            .component_binding
                            .get(&request.component)
                            .cloned()
                            .unwrap_or_default(),
                        implementation_digest: String::new(),
                        kind: request.role,
                        attempt: request.attempt,
                        request_digest: request_digest(&request.inputs),
                        profile_digest: None,
                        tool_definition: None,
                        outcome: error.code().to_owned(),
                    });
                }
                let permanent_request_refusal = error.code() == "worker_lease_refused_request_bytes"
                    && request_bytes > crate::worker::MAX_JOB_REQUEST_BYTES;
                if permanent_request_refusal {
                    // The business call never happened: release the model
                    // slot reservation without recording an actual call.
                    if request.role == "agent"
                        && let Some(digest) = self
                            .profiles
                            .as_ref()
                            .and_then(|admission| admission.seals.get(&request.component))
                            .map(|profile| profile.profile_digest.clone())
                    {
                        self.adjust_model_pending(&digest, false);
                    }
                    // Deliver the classified failure into the same completion
                    // inbox the poll path reads, so the normal attempt outcome
                    // (no fabricated success, no output) closes the run.
                    if let Ok(mut q) = queue.lock() {
                        q.transport_completed(
                            key,
                            self.host_clock.now_ms(),
                            InvocationReply::Failed {
                                failure: Some(
                                    AdapterFault::Capability.failure_pin().to_owned(),
                                ),
                            },
                        );
                    }
                }
                Ok((false, None))
            }
        }
    }

    /// Drains this run's facility completions into the host's completion
    /// inbox. The worker already stamped the real execution start and the
    /// real completion instant; the poll path and every completion-fact
    /// admission rule stay exactly where they were. Orphan completions —
    /// dispatches already closed by cancel or timeout — are dropped without
    /// touching any budget, exactly once.
    fn drain_facility_completions(
        &mut self,
        facility: &Arc<crate::worker::ExecutionFacility>,
        queue: &Arc<std::sync::Mutex<DeferredEffectQueue>>,
    ) {
        let run_id = self
            .evidence
            .as_ref()
            .map(|(_, run_id)| run_id.clone())
            .unwrap_or_default();
        for completion in facility.take_completions(&run_id) {
            let key = completion.scoped_key.clone();
            let Some(request) = self.queued_requests.get(&key).cloned() else {
                facility.record_orphan();
                continue;
            };
            let live = queue.lock().is_ok_and(|q| q.undelivered_key(&key));
            if !live {
                facility.record_orphan();
                continue;
            }
            let reply = match completion.outcome {
                crate::worker::CompletionOutcome::Executed(raw) => {
                    self.complete_execution(&request, completion.prepared, raw, true)
                }
                crate::worker::CompletionOutcome::OverLimit => {
                    // The call really happened; the facility's result-byte
                    // reserve refused the payload. Evidence row + honest
                    // output-limit classification, budget converted below.
                    self.record_worker_result_row(
                        &request,
                        &completion.prepared,
                        AdapterFault::OutputLimit.code(),
                    );
                    if self.policy_allows_fault(&request.node_id, AdapterFault::OutputLimit) {
                        InvocationReply::Failed {
                            failure: Some(AdapterFault::OutputLimit.failure_pin().to_owned()),
                        }
                    } else {
                        InvocationReply::Failed {
                            failure: Some(AdapterFault::Capability.failure_pin().to_owned()),
                        }
                    }
                }
                crate::worker::CompletionOutcome::Panicked => {
                    // The lease boundary caught the panic: a classified
                    // untyped failure whose side effects stay unknown. The
                    // conservative conversion below never releases budget.
                    self.record_worker_result_row(&request, &completion.prepared, "worker_panic");
                    InvocationReply::Failed { failure: None }
                }
                crate::worker::CompletionOutcome::CancelledBeforeStart => {
                    // Provable non-execution reaches the drain only through
                    // the pickup race; the cancel path already closed the
                    // dispatch, so this branch parks nothing.
                    facility.record_orphan();
                    continue;
                }
            };
            self.convert_dispatch_budget(&request);
            facility.mark_budget_settled(&completion.lease_id);
            if let Ok(mut q) = queue.lock() {
                q.transport_completed(&key, completion.completed_at_ms, reply);
            }
        }
    }

    /// One evidence row for a worker-executed attempt whose raw result was
    /// refused by the facility (over-limit) or whose call panicked. The row
    /// mirrors the model/tool tail's record shape.
    fn record_worker_result_row(
        &mut self,
        request: &InvocationRequest,
        prepared: &PreparedExecution,
        outcome: &str,
    ) {
        let (adapter_name, implementation_digest, profile_digest) = match prepared {
            PreparedExecution::Model {
                adapter_name,
                implementation_digest,
                sealed,
                ..
            } => (
                adapter_name.clone(),
                implementation_digest.clone(),
                sealed
                    .as_ref()
                    .map(|profile| profile.profile_digest.clone()),
            ),
            PreparedExecution::Tool {
                adapter_name,
                implementation_digest,
                proven_profile,
                owner_scope,
                ..
            } => (
                adapter_name.clone(),
                implementation_digest.clone(),
                proven_profile.clone().or_else(|| owner_scope.clone()),
            ),
            PreparedExecution::NoCall { .. } => return,
        };
        let tool_scope = if request.role == "tool" {
            profile_digest.as_ref().map(|scope| {
                self.record_tool_execution(scope);
                scope.clone()
            })
        } else {
            None
        };
        self.record(AdapterCall {
            run_id: None,
            occurrence: request.occurrence.clone(),
            invocation_id: Self::attempt_key(request),
            component: request.component.clone(),
            adapter_id: adapter_name,
            implementation_digest,
            kind: request.role,
            attempt: request.attempt,
            request_digest: request_digest(&request.inputs),
            profile_digest: tool_scope,
            tool_definition: None,
            outcome: outcome.to_owned(),
        });
    }
}

impl AdapterHandler {
    /// Builds the decision trace of a profile-constrained provider execution
    /// from the response the bound transport actually produced. Worker
    /// evidence only.
    fn provider_decision_trace(
        request: &ModelRequest,
        profile: &crate::adapter_profile::AdapterProfile,
        response: &ModelResponse,
    ) -> crate::adapter_profile::DecisionTrace {
        let (tool, final_answer) = match response {
            ModelResponse::Action(ModelAction::ToolCall { tool, .. }) => (Some(tool.clone()), None),
            ModelResponse::Action(ModelAction::Final { answer }) => (None, Some(answer.clone())),
            _ => (None, None),
        };
        crate::adapter_profile::DecisionTrace {
            component: request.component.clone(),
            profile_digest: profile.profile_digest.clone(),
            implementation_pin: profile.implementation_pin.clone(),
            tool,
            final_answer,
            observation_bound: request.current_observation.is_some(),
            assembled_input: request.task.clone(),
        }
    }

    /// Pre-dispatch node restrictions. A refusal is not an implementation call
    /// and consumes no profile allowance.
    fn policy_guard(&mut self, request: &InvocationRequest) -> Option<InvocationReply> {
        let policy = self.invocation_policies.get(&request.node_id)?.clone();
        let request_bytes =
            serde_json::to_string(&request.inputs).map_or(usize::MAX, |encoded| encoded.len());
        let violation = if request.attempt > policy.retry.max_attempts {
            Some("node_retry_limit")
        } else if policy
            .max_request_bytes
            .is_some_and(|limit| request_bytes > limit)
        {
            Some("node_request_limit")
        } else {
            None
        };
        let violation = violation?;
        let attempt_key = Self::attempt_key(request);
        let adapter_id = self
            .component_binding
            .get(&request.component)
            .cloned()
            .unwrap_or_default();
        self.record(AdapterCall {
            run_id: None,
            occurrence: request.occurrence.clone(),
            invocation_id: attempt_key,
            component: request.component.clone(),
            adapter_id,
            implementation_digest: String::new(),
            kind: request.role,
            attempt: request.attempt,
            request_digest: request_digest(&request.inputs),
            profile_digest: None,
            tool_definition: None,
            outcome: violation.to_owned(),
        });
        Some(InvocationReply::Failed {
            failure: Some(AdapterFault::Capability.failure_pin().to_owned()),
        })
    }

    fn policy_allows_fault(&self, node_id: &str, fault: AdapterFault) -> bool {
        let Some(policy) = self.invocation_policies.get(node_id) else {
            return true;
        };
        if policy.allowed_failures.is_empty() {
            return true;
        }
        let short = fault
            .code()
            .strip_prefix("adapter_")
            .unwrap_or(fault.code())
            .strip_suffix("_refused")
            .unwrap_or_else(|| {
                fault
                    .code()
                    .strip_prefix("adapter_")
                    .unwrap_or(fault.code())
            });
        policy
            .allowed_failures
            .iter()
            .any(|allowed| allowed == fault.code() || allowed == short)
    }

    /// The dispatch admission guards shared by the synchronous and deferred
    /// paths: exact re-delivery refusal and same-attempt input conflict.
    fn admit_guards(&mut self, request: &InvocationRequest) -> Option<InvocationReply> {
        let attempt_key = Self::attempt_key(request);
        let input_digest = request_digest(&request.inputs);
        let fingerprint = Self::completion_fingerprint(&attempt_key, &input_digest);
        if !self.completed.insert(fingerprint) {
            // Exact re-delivery of an already-completed attempt.
            self.record(AdapterCall {
                run_id: None,
                occurrence: request.occurrence.clone(),
                invocation_id: attempt_key,
                component: request.component.clone(),
                adapter_id: String::new(),
                implementation_digest: String::new(),
                kind: request.role,
                attempt: request.attempt,
                request_digest: input_digest,
                profile_digest: None,
                tool_definition: None,
                outcome: "duplicate".to_owned(),
            });
            return Some(InvocationReply::Failed {
                failure: Some(ADAPTER_DUPLICATE_FAILURE.to_owned()),
            });
        }
        // A second delivery of the same attempt always carries the same input
        // digest here: the fingerprint (attempt key + digest) would have
        // collided otherwise. So any prior entry for this attempt key is a
        // genuine conflict — same attempt, different resolved inputs — and is
        // refused instead of being waved through by a changed fingerprint.
        if self
            .attempt_digests
            .insert(attempt_key.clone(), input_digest.clone())
            .is_some()
        {
            self.record(AdapterCall {
                run_id: None,
                occurrence: request.occurrence.clone(),
                invocation_id: attempt_key,
                component: request.component.clone(),
                adapter_id: String::new(),
                implementation_digest: String::new(),
                kind: request.role,
                attempt: request.attempt,
                request_digest: input_digest,
                profile_digest: None,
                tool_definition: None,
                outcome: AdapterFault::AttemptConflict.code().to_owned(),
            });
            return Some(InvocationReply::Failed {
                failure: Some(AdapterFault::AttemptConflict.failure_pin().to_owned()),
            });
        }
        None
    }

    /// Executes one admitted attempt through the typed adapter contracts.
    /// `deferred` marks a completion that executes from a bounded poll of a
    /// previously reserved dispatch: the model-call counter was already
    /// advanced by the poll caller, so it must not advance again here.
    fn execute_invocation(
        &mut self,
        request: &InvocationRequest,
        deferred: bool,
    ) -> InvocationReply {
        let Some(adapter_id) = self.component_binding.get(&request.component).cloned() else {
            // Not a provider-bound component: delegate to deterministic
            // simulator scaffolding with the same current/historical boundary
            // as typed models. The raw AFINT1 transcript never becomes a
            // current observation merely because it contains `obs=`.
            let normalized = if self
                .fallback
                .as_ref()
                .is_some_and(|simulator| simulator.is_react_model(&request.component))
            {
                let mut normalized = request.clone();
                let input = request.inputs.get("in").cloned().unwrap_or_default();
                let context = request.inputs.get("context").cloned().unwrap_or_default();
                let followup = crate::structured::followup_task_parts(&input);
                let current_task = followup.map_or(input.as_str(), |(task, _)| task);
                normalized
                    .inputs
                    .insert("in".to_owned(), current_task.to_owned());
                let current = self.proven_current_observation(request, &context);
                let historical = followup
                    .and_then(|(_, result)| result)
                    .filter(|_| !crate::structured::structured_task_document(current_task));
                let observation = current
                    .as_deref()
                    .or(historical)
                    .map(|value| value.strip_prefix("obs=").unwrap_or(value));
                normalized.inputs.insert(
                    "context".to_owned(),
                    observation.map_or_else(String::new, |value| format!("obs={value}")),
                );
                normalized
            } else {
                request.clone()
            };
            return match self.fallback {
                Some(ref mut simulator) => simulator.complete(&normalized),
                None => InvocationReply::Failed { failure: None },
            };
        };
        let reservation = deferred.then(|| Self::attempt_key(request));
        match self.prepare_execution(request, &adapter_id, reservation.as_deref()) {
            PreparedExecution::NoCall {
                records,
                model_call_on_sync,
                reply,
            } => {
                for call in records {
                    self.record(call);
                }
                if let Some(digest) = model_call_on_sync
                    && !deferred
                {
                    self.record_model_call(&digest);
                }
                reply
            }
            prepared => {
                let raw = crate::worker::perform_execution(&prepared);
                self.complete_execution(request, prepared, raw, deferred)
            }
        }
    }

    fn resolve_tool_dispatch(
        &self,
        request: &InvocationRequest,
        adapter_id: &str,
    ) -> Result<ToolDispatch, AdapterFault> {
        let input = request.inputs.get("in").cloned().unwrap_or_default();
        let is_action = input.starts_with("action=tool&");
        if input.starts_with("action=") && !is_action {
            return Err(AdapterFault::BadParameters);
        }
        let (selected, args) = if is_action {
            parse_tool_selection(&input)
        } else {
            (String::new(), input)
        };
        if is_action && selected.trim().is_empty() {
            return Err(AdapterFault::BadParameters);
        }
        let resolved = if is_action && !selected.is_empty() {
            match self.profiles.as_ref() {
                Some(admission) if !admission.tool_dispatch.is_empty() => {
                    admission.tool_dispatch.get(&selected).cloned()
                }
                _ => Some(adapter_id.to_owned()),
            }
        } else {
            Some(adapter_id.to_owned())
        };
        if let Some(admission) = self.profiles.as_ref() {
            if let Some(node_profile) = admission.seals.get(&request.component) {
                if node_profile.kind == "tool" && resolved.as_deref() != Some(adapter_id) {
                    return Err(AdapterFault::Capability);
                }
            }
        }
        let Some(resolved_id) = resolved else {
            return Err(AdapterFault::Capability);
        };
        Ok(ToolDispatch {
            resolved_id,
            selected,
            args,
            is_action,
        })
    }

    fn check_skill_effects(
        &self,
        request: &InvocationRequest,
        scopes: &[crate::lower::SkillConstraintScope],
    ) -> Option<(String, u64, u64)> {
        if !scopes
            .iter()
            .any(|scope| scope.node_ids.contains(&request.node_id))
        {
            return None;
        }
        let Some(adapter_id) = self.component_binding.get(&request.component).cloned() else {
            let actual = self
                .fallback
                .as_ref()
                .and_then(|simulator| simulator.effect_class(&request.component));
            return crate::execute::skill_effect_refusal_for_class(request, scopes, actual);
        };
        let Ok(dispatch) = self.resolve_tool_dispatch(request, &adapter_id) else {
            return crate::execute::skill_effect_refusal_for_class(request, scopes, None);
        };
        let Ok(definition) = self.definition_for(&dispatch.resolved_id, &request.component) else {
            return crate::execute::skill_effect_refusal_for_class(request, scopes, None);
        };
        let actual = match definition {
            Some(definition) => {
                let Some(identity) = self
                    .tools
                    .get(&dispatch.resolved_id)
                    .map(|row| &row.identity)
                else {
                    return crate::execute::skill_effect_refusal_for_class(request, scopes, None);
                };
                if !self.component_tool_pins.contains_key(&request.component) {
                    return crate::execute::skill_effect_refusal_for_class(request, scopes, None);
                }
                let effects = identity
                    .capabilities
                    .iter()
                    .filter_map(|token| token.strip_prefix("effect:"))
                    .collect::<Vec<_>>();
                if effects.len() != 1 || effects[0] != definition.side_effect.as_str() {
                    return crate::execute::skill_effect_refusal_for_class(request, scopes, None);
                }
                Some(definition.side_effect)
            }
            None => {
                return crate::execute::skill_effect_refusal_for_class(request, scopes, None);
            }
        };
        crate::execute::skill_effect_refusal_for_class(request, scopes, actual)
    }

    /// Extracts only an observation whose actual completion proof binds the
    /// same Run, model component and tool Occurrence/Attempt. A legacy joined
    /// transcript proves the producing action by its digest in context; a typed
    /// Tool→Model edge instead carries an exact consumer proof and need not
    /// duplicate that internal action on the ordinary observation port.
    /// Historical JSON can remain readable in the context, but cannot
    /// manufacture either proof.
    fn proven_current_observation(
        &self,
        request: &InvocationRequest,
        context: &str,
    ) -> Option<String> {
        let (_, run_id) = self.evidence.as_ref()?;
        // A joined transcript record ends at `|`, but the record itself may
        // contain `|`. Each boundary is only a digest candidate; acceptance
        // still requires exact equality with a recorded completion.
        let actions = context
            .match_indices("action=tool&")
            .flat_map(|(start, _)| {
                boundary_candidates(&context[start..])
                    .into_iter()
                    .map(move |action| (start, adapter_digest(&serde_json::json!(action))))
            })
            .collect::<Vec<_>>();
        let rows = self.observation_evidence.as_ref()?.lock().ok()?;
        let consumer = self.observation_consumers.get(&Self::attempt_key(request));
        // A legitimate observation may itself contain `obs=`, `|` or action
        // markers. Both the typed Tool→Model edge (consumer digest proof) and
        // the legacy joined transcript (producing action digest in context)
        // resolve the payload boundary with the same bounded, longest-first
        // candidate set. A candidate is only accepted when its exact digest
        // joins an actual current-Run completion below, so an internal `|` is
        // never a protocol boundary on its own and the historical first
        // segment remains the final candidate. Try observation positions from
        // newest to oldest; never accept an innermost string fragment from a
        // naive rsplit without a recorded proof.
        let observation_offsets = context.match_indices("obs=").collect::<Vec<_>>();
        for (observation_offset, _) in observation_offsets.into_iter().rev() {
            let payload = &context[observation_offset + 4..];
            let action_digests = actions
                .iter()
                .filter(|(start, _)| *start < observation_offset)
                .map(|(_, digest)| digest.clone())
                .collect::<BTreeSet<_>>();
            for observation in boundary_candidates(payload) {
                if observation.is_empty() {
                    continue;
                }
                let observation_digest = adapter_digest(&serde_json::json!(observation));
                let proof = rows.iter().rev().find(|row| {
                    let typed_data_edge = consumer.is_some_and(|proof| {
                        proof.run_id == row.run_id
                            && proof.model_occurrence == request.occurrence
                            && proof.model_attempt == request.attempt
                            && proof.model_node_id == request.node_id
                            && proof.model_component == request.component
                            && proof.tool_occurrence == row.tool_occurrence
                            && proof.tool_node_id == row.tool_node_id
                            && proof.tool_attempt == row.tool_attempt
                            && proof.observation_digest == observation_digest
                    });
                    let model_origin = row.model_component == request.component
                        && !row.model_occurrence.is_empty()
                        && row.model_attempt > 0
                        && !row.action_digest.is_empty()
                        && (action_digests.contains(&row.action_digest) || typed_data_edge);
                    let direct_dataflow = row.model_component.is_empty()
                        && row.model_occurrence.is_empty()
                        && row.model_attempt == 0
                        && row.action_digest.is_empty();
                    row.run_id == *run_id
                        && !row.tool_occurrence.is_empty()
                        && row.tool_attempt > 0
                        && row.observation_digest == observation_digest
                        && (model_origin || direct_dataflow)
                });
                if let Some(proof) = proof {
                    // Anchor the selected view to one completed tool
                    // Occurrence/Attempt, not just a matching string.
                    let _current_completion =
                        crate::provider_adapter::ObservationProvenance::proof_key(proof);
                    return Some(observation.to_owned());
                }
            }
        }
        None
    }

    /// Resolves one admitted attempt up to — but never through — the adapter
    /// call. Every guard, refusal and dispatch resolution of the historical
    /// inline path runs here verbatim; the returned snapshot is immutable and
    /// safe to hand to a facility worker. `reservation` is the exact attempt
    /// identity whose pending slot was created by `submit`; only that attempt
    /// may exclude its own slot at the final execution boundary. Consumption
    /// still happens once in `convert_dispatch_budget`, while cancellation
    /// before business execution releases that same reservation.
    fn prepare_execution(
        &mut self,
        request: &InvocationRequest,
        adapter_id: &str,
        reservation: Option<&str>,
    ) -> PreparedExecution {
        let attempt_key = Self::attempt_key(request);
        let input_digest = request_digest(&request.inputs);
        let invocation_id = attempt_key.clone();
        let input = request.inputs.get("in").cloned().unwrap_or_default();
        let context = request.inputs.get("context").cloned().unwrap_or_default();
        let followup = crate::structured::followup_task_parts(&input);
        let current_task = followup.map_or(input.as_str(), |(task, _)| task).to_owned();
        let historical_result = followup.and_then(|(_, result)| result).map(str::to_owned);
        let current_observation = self.proven_current_observation(request, &context);

        if request.role == "agent" {
            let Some(row) = self.models.get(adapter_id) else {
                return PreparedExecution::NoCall {
                    records: Vec::new(),
                    model_call_on_sync: None,
                    reply: InvocationReply::Failed { failure: None },
                };
            };
            let typed = ModelRequest {
                invocation_id,
                component: request.component.clone(),
                agent_id: request.node_id.clone(),
                task: current_task,
                context,
                current_observation,
                historical_result,
                attempt: request.attempt,
                occurrence: request.occurrence.clone(),
                capabilities: row.identity.capabilities.clone(),
                conversation: self
                    .evidence
                    .as_ref()
                    .map(|(_, run_id)| run_id.clone())
                    .unwrap_or_default(),
            };
            let adapter_name = row.identity.id.clone();
            let digest = row.identity.implementation_digest.clone();
            let sealed = self
                .profiles
                .as_ref()
                .and_then(|admission| admission.seals.get(&request.component))
                .cloned();
            if let Some(profile) = sealed {
                // Execution-before limit: the profile's model-call budget is
                // checked against actual model invocations of this profile
                // scope (shared explicitly when several nodes reference it).
                let used = self.model_used(&profile.profile_digest);
                let pending = self.model_pending(&profile.profile_digest);
                // A deferred or Worker execution already owns exactly one
                // reservation under this attempt key. Other reservations stay
                // included. A missing/mismatched own slot fails closed instead
                // of creating allowance from nothing.
                let pending = if reservation == Some(attempt_key.as_str()) {
                    pending.checked_sub(1).unwrap_or(u32::MAX)
                } else {
                    pending
                };
                let tool_executions = self.tool_used(&profile.profile_digest);
                let provider_executed = row
                    .identity
                    .capabilities
                    .iter()
                    .any(|token| token == "provider-model");
                if u64::from(used) + u64::from(pending) >= profile.model_budget {
                    // The historical budget-fault branch: the response goes
                    // through the same evidence row and fault mapping as a
                    // real call, without reaching any adapter.
                    let fault = AdapterFault::Capability;
                    let allowed = self.policy_allows_fault(&request.node_id, fault);
                    let reply = if allowed {
                        InvocationReply::Failed {
                            failure: Some(fault.failure_pin().to_owned()),
                        }
                    } else {
                        InvocationReply::Failed {
                            failure: Some(AdapterFault::Capability.failure_pin().to_owned()),
                        }
                    };
                    return PreparedExecution::NoCall {
                        records: vec![AdapterCall {
                            run_id: None,
                            occurrence: request.occurrence.clone(),
                            invocation_id: typed.invocation_id.clone(),
                            component: typed.component.clone(),
                            adapter_id: adapter_name,
                            implementation_digest: digest,
                            kind: "model",
                            attempt: request.attempt,
                            request_digest: input_digest,
                            profile_digest: Some(profile.profile_digest.clone()),
                            tool_definition: None,
                            outcome: fault.code().to_owned(),
                        }],
                        model_call_on_sync: Some(profile.profile_digest.clone()),
                        reply,
                    };
                }
                return PreparedExecution::Model {
                    adapter: Arc::clone(&row.adapter),
                    typed,
                    sealed: Some(Box::new(profile)),
                    tool_executions,
                    provider_executed,
                    adapter_name,
                    implementation_digest: digest,
                    input_digest,
                };
            }
            return PreparedExecution::Model {
                adapter: Arc::clone(&row.adapter),
                typed,
                sealed: None,
                tool_executions: 0,
                provider_executed: false,
                adapter_name,
                implementation_digest: digest,
                input_digest,
            };
        }

        let dispatch = match self.resolve_tool_dispatch(request, adapter_id) {
            Ok(dispatch) => dispatch,
            Err(fault) => {
                return Self::refuse_prepared(
                    request,
                    &invocation_id,
                    adapter_id,
                    &input_digest,
                    fault,
                );
            }
        };
        let resolved_id = dispatch.resolved_id.clone();
        let selected = dispatch.selected;
        let args = dispatch.args;
        let is_action = dispatch.is_action;
        let Some(row) = self.tools.get(&resolved_id) else {
            return PreparedExecution::NoCall {
                records: Vec::new(),
                model_call_on_sync: None,
                reply: InvocationReply::Failed { failure: None },
            };
        };
        let Ok(definition) = self.definition_for(&resolved_id, &request.component) else {
            return Self::refuse_prepared(
                request,
                &invocation_id,
                &resolved_id,
                &input_digest,
                AdapterFault::Capability,
            );
        };
        if self
            .check_skill_effects(request, &self.skill_constraints)
            .is_some()
        {
            return Self::refuse_prepared(
                request,
                &invocation_id,
                &resolved_id,
                &input_digest,
                AdapterFault::Capability,
            );
        }
        if let Some(definition) = &definition {
            if definition.host_binding == "in-process-worker" && self.execution_facility.is_none() {
                return Self::refuse_prepared(
                    request,
                    &invocation_id,
                    &resolved_id,
                    &input_digest,
                    AdapterFault::Capability,
                );
            }
            if definition
                .capabilities
                .iter()
                .filter(|token| token.as_str() != "tool_invocation")
                .any(|token| !self.granted_capabilities.contains(token))
            {
                return Self::refuse_prepared(
                    request,
                    &invocation_id,
                    &resolved_id,
                    &input_digest,
                    AdapterFault::Capability,
                );
            }
            // Typed parameter validation happens before dispatch: a
            // refused request never reaches the implementation, so no
            // execution or budget consumption can occur.
            if definition.validate_params(&args).is_err() {
                return Self::refuse_prepared(
                    request,
                    &invocation_id,
                    &resolved_id,
                    &input_digest,
                    AdapterFault::BadParameters,
                );
            }
        }
        let tool_name = if is_action && !selected.is_empty() {
            selected.clone()
        } else {
            definition
                .as_ref()
                .map_or_else(|| resolved_id.clone(), |def| def.tool_id.clone())
        };
        let mut proven_profile_digest = None;
        if let Some(admission) = self.profiles.as_ref() {
            if admission.shared_tools.contains(&tool_name) {
                let origin = self.tool_origins.get(&attempt_key).cloned();
                let Some(origin) = origin else {
                    return Self::refuse_prepared(
                        request,
                        &invocation_id,
                        &resolved_id,
                        &input_digest,
                        AdapterFault::Capability,
                    );
                };
                let Some(profile) = admission.seals.get(&origin.model_component) else {
                    return Self::refuse_prepared(
                        request,
                        &invocation_id,
                        &resolved_id,
                        &input_digest,
                        AdapterFault::Capability,
                    );
                };
                if profile.kind != "model"
                    || (!profile.tool_catalog.contains(&tool_name)
                        && !profile.tool_catalog.contains(&resolved_id))
                    || self
                        .evidence
                        .as_ref()
                        .is_some_and(|(_, run_id)| !run_id.is_empty() && origin.run_id != *run_id)
                {
                    return Self::refuse_prepared(
                        request,
                        &invocation_id,
                        &resolved_id,
                        &input_digest,
                        AdapterFault::Capability,
                    );
                }
                proven_profile_digest = Some(profile.profile_digest.clone());
            }
        }
        let typed = ToolRequest {
            invocation_id: invocation_id.clone(),
            component: request.component.clone(),
            tool: tool_name.clone(),
            args,
            context,
            attempt: request.attempt,
        };
        let adapter_name = row.identity.id.clone();
        let digest = row.identity.implementation_digest.clone();
        if let Some(policy) = self.invocation_policies.get(&request.node_id) {
            let profile = self
                .profiles
                .as_ref()
                .and_then(|admission| admission.seals.get(&request.component))
                .filter(|profile| profile.kind == "tool");
            if policy
                .validate_binding(&resolved_id, profile, definition.as_deref())
                .is_err()
            {
                return Self::refuse_prepared(
                    request,
                    &invocation_id,
                    &resolved_id,
                    &input_digest,
                    AdapterFault::Capability,
                );
            }
        }
        let owner_scope = self
            .profiles
            .as_ref()
            .and_then(|admission| admission.tool_owner.get(&tool_name))
            .cloned();
        PreparedExecution::Tool {
            adapter: Arc::clone(&row.adapter),
            typed,
            definition,
            adapter_name,
            implementation_digest: digest,
            proven_profile: proven_profile_digest,
            owner_scope,
            input_digest,
        }
    }

    /// The post-call tail of one executed attempt: decision traces, evidence
    /// rows, budget attribution, result validation and fault mapping. This
    /// runs only on a driver thread — never on a facility worker.
    fn complete_execution(
        &mut self,
        request: &InvocationRequest,
        prepared: PreparedExecution,
        raw: RawExecution,
        deferred: bool,
    ) -> InvocationReply {
        match (prepared, raw) {
            (
                PreparedExecution::Model {
                    typed,
                    sealed,
                    tool_executions,
                    provider_executed,
                    adapter_name,
                    implementation_digest,
                    input_digest,
                    ..
                },
                RawExecution::Model(raw_response),
            ) => {
                let profile_digest = sealed
                    .as_ref()
                    .map(|profile| profile.profile_digest.clone());
                let response = if let Some(profile) = &sealed {
                    match raw_response {
                        Some(response) => {
                            if let Ok(mut log) = self.decision_log.lock() {
                                log.push(Self::provider_decision_trace(&typed, profile, &response));
                            }
                            response
                        }
                        None if provider_executed => {
                            // A provider model that declines profile
                            // execution cannot legally take the simulated
                            // decision path: the attempt fails closed.
                            ModelResponse::Fault(AdapterFault::Capability)
                        }
                        None => {
                            match crate::adapter_profile::decide_with_profile(
                                profile,
                                &typed,
                                tool_executions,
                            ) {
                                Ok((response, trace)) => {
                                    if let Ok(mut log) = self.decision_log.lock() {
                                        log.push(trace);
                                    }
                                    response
                                }
                                Err(_error) => ModelResponse::Fault(AdapterFault::IllegalResponse),
                            }
                        }
                    }
                } else {
                    raw_response.unwrap_or(ModelResponse::Fault(AdapterFault::IllegalResponse))
                };
                // The invocation really happened; the actual-call counter
                // advances for actions and faults alike. A deferred (or
                // facility-drained) completion is converted by its caller.
                if let Some(digest) = &profile_digest
                    && !deferred
                {
                    self.record_model_call(digest);
                }
                self.record(AdapterCall {
                    run_id: None,
                    occurrence: request.occurrence.clone(),
                    invocation_id: typed.invocation_id.clone(),
                    component: typed.component.clone(),
                    adapter_id: adapter_name,
                    implementation_digest,
                    kind: "model",
                    attempt: request.attempt,
                    request_digest: input_digest,
                    profile_digest,
                    tool_definition: None,
                    outcome: match &response {
                        ModelResponse::Action(_) => "action".to_owned(),
                        ModelResponse::Fault(fault) => fault.code().to_owned(),
                    },
                });
                match response {
                    ModelResponse::Action(action) => InvocationReply::Succeeded {
                        output: action.to_envelope(),
                    },
                    ModelResponse::Fault(fault) => {
                        if self.policy_allows_fault(&request.node_id, fault) {
                            InvocationReply::Failed {
                                failure: Some(fault.failure_pin().to_owned()),
                            }
                        } else {
                            InvocationReply::Failed {
                                failure: Some(AdapterFault::Capability.failure_pin().to_owned()),
                            }
                        }
                    }
                }
            }
            (
                PreparedExecution::Tool {
                    typed,
                    definition,
                    adapter_name,
                    implementation_digest,
                    proven_profile,
                    owner_scope,
                    input_digest,
                    ..
                },
                RawExecution::Tool(result, tool_name),
            ) => {
                // The implementation really executed: the call is observed
                // and budget-attributed even when the result is later
                // rejected.
                let mut profile_digest = None;
                if let Some(scope) = proven_profile {
                    self.record_tool_execution(&scope);
                    profile_digest = Some(scope);
                } else if let Some(scope) = owner_scope {
                    self.record_tool_execution(&scope);
                    profile_digest = Some(scope);
                }
                self.record(AdapterCall {
                    run_id: None,
                    occurrence: request.occurrence.clone(),
                    invocation_id: typed.invocation_id.clone(),
                    component: typed.component.clone(),
                    adapter_id: adapter_name.clone(),
                    implementation_digest,
                    kind: "tool",
                    attempt: request.attempt,
                    request_digest: input_digest.clone(),
                    profile_digest: profile_digest.clone(),
                    tool_definition: definition
                        .as_deref()
                        .map(crate::extension::ToolDefinition::pin),
                    outcome: match &result {
                        ToolResult::Observation { .. } => "observation".to_owned(),
                        ToolResult::Fault(fault) => fault.code().to_owned(),
                    },
                });
                if let ToolResult::Observation { observation } = &result {
                    // The result is validated against the contract of the
                    // tool that actually ran: its definition when one is
                    // attached, or the node's own sealed tool profile. The
                    // first model profile is never consulted.
                    let rejection = if let Some(definition) = &definition {
                        definition.validate_return(observation).err().map(|error| {
                            if error.code() == "tool_return_limit_rejected" {
                                AdapterFault::OutputLimit
                            } else {
                                AdapterFault::IllegalResponse
                            }
                        })
                    } else {
                        self.profiles
                            .as_ref()
                            .and_then(|admission| admission.seals.get(&request.component))
                            .filter(|node_profile| node_profile.kind == "tool")
                            .and_then(|node_profile| {
                                crate::structured::validate_tool_return(
                                    &node_profile.output_type,
                                    observation,
                                )
                                .err()
                            })
                            .map(|_| AdapterFault::IllegalResponse)
                    };
                    if let Some(fault) = rejection {
                        // The executed call stays in the evidence log above;
                        // the rejected result is classified on top of it.
                        self.record(AdapterCall {
                            run_id: None,
                            occurrence: request.occurrence.clone(),
                            invocation_id: typed.invocation_id.clone(),
                            component: request.component.clone(),
                            adapter_id: adapter_name,
                            implementation_digest: String::new(),
                            kind: "tool",
                            attempt: request.attempt,
                            request_digest: input_digest,
                            profile_digest,
                            tool_definition: definition
                                .as_deref()
                                .map(crate::extension::ToolDefinition::pin),
                            outcome: fault.code().to_owned(),
                        });
                        return InvocationReply::Failed {
                            failure: Some(fault.failure_pin().to_owned()),
                        };
                    }
                }
                match result {
                    ToolResult::Observation { .. } => InvocationReply::Succeeded {
                        output: result.to_envelope(&tool_name),
                    },
                    ToolResult::Fault(fault) => {
                        let definition_allows = definition.as_ref().is_none_or(|definition| {
                            definition.failure_types.is_empty()
                                || definition.failure_types.contains(&fault.code().to_owned())
                        });
                        if definition_allows && self.policy_allows_fault(&request.node_id, fault) {
                            InvocationReply::Failed {
                                failure: Some(fault.failure_pin().to_owned()),
                            }
                        } else {
                            InvocationReply::Failed {
                                failure: Some(AdapterFault::Capability.failure_pin().to_owned()),
                            }
                        }
                    }
                }
            }
            _ => InvocationReply::Failed { failure: None },
        }
    }

    /// The prepared form of a pre-call refusal: the exact evidence row and
    /// reply the historical inline refusal produced, without any execution.
    fn refuse_prepared(
        request: &InvocationRequest,
        invocation_id: &str,
        adapter_id: &str,
        input_digest: &str,
        fault: AdapterFault,
    ) -> PreparedExecution {
        PreparedExecution::NoCall {
            records: vec![AdapterCall {
                run_id: None,
                occurrence: request.occurrence.clone(),
                invocation_id: invocation_id.to_owned(),
                component: request.component.clone(),
                adapter_id: adapter_id.to_owned(),
                implementation_digest: String::new(),
                kind: "tool",
                attempt: request.attempt,
                request_digest: input_digest.to_owned(),
                profile_digest: None,
                tool_definition: None,
                outcome: fault.code().to_owned(),
            }],
            model_call_on_sync: None,
            reply: InvocationReply::Failed {
                failure: Some(fault.failure_pin().to_owned()),
            },
        }
    }
}

/// Candidate record payloads for one transcript position, longest boundary
/// first. The complete remainder is always a candidate; each `|` offset adds a
/// shorter candidate prefix. Internal data characters are never a protocol
/// boundary on their own: a candidate is selected only when its exact digest
/// matches a recorded completion, so a legitimate payload may contain `|`.
fn boundary_candidates(record: &str) -> Vec<&str> {
    let mut ends = record
        .match_indices('|')
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    ends.reverse();
    let mut candidates = Vec::with_capacity(ends.len() + 1);
    candidates.push(record);
    candidates.extend(ends.into_iter().map(|index| &record[..index]));
    candidates
}

fn skill_constraint_scopes(
    document: &crate::document::WorkflowDocument,
) -> Result<Vec<crate::lower::SkillConstraintScope>, CompositionError> {
    let mut scopes = Vec::new();
    let Some(provenance) = &document.provenance else {
        return Ok(scopes);
    };
    for instance in &provenance.instances {
        let Some(contract_digest) = &instance.skill_digest else {
            continue;
        };
        let skill = document
            .skills
            .iter()
            .find(|skill| {
                skill.module.id == instance.module
                    && skill.module.version == instance.version
                    && skill.digest_hex() == *contract_digest
            })
            .ok_or_else(|| {
                CompositionError::new(
                    "skill_effect_scope_rejected",
                    format!(
                        "Skill occurrence {} has no verified contract",
                        instance.path.join("/")
                    ),
                )
            })?;
        if skill.constraints.effects.is_none() {
            continue;
        }
        let effects = match skill.constraints.effects.as_deref() {
            Some("none") => crate::extension::SideEffectClass::Pure,
            Some("read") => crate::extension::SideEffectClass::Observable,
            Some("write") => crate::extension::SideEffectClass::Exclusive,
            _ => {
                return Err(CompositionError::new(
                    "skill_effect_scope_rejected",
                    "unknown effects ceiling",
                ));
            }
        };
        let node_ids = provenance
            .origins
            .iter()
            .filter(|origin| origin.instance_path.starts_with(&instance.path))
            .map(|origin| origin.flattened_node.clone())
            .collect();
        scopes.push(crate::lower::SkillConstraintScope {
            instance_path: instance.path.clone(),
            skill: skill.ref_token(),
            contract_digest: contract_digest.clone(),
            max_turns: skill.constraints.max_turns,
            max_model_calls: skill.constraints.max_model_calls,
            max_tool_calls: skill.constraints.max_tool_calls,
            effects: Some(match effects {
                crate::extension::SideEffectClass::Pure => "none".to_owned(),
                crate::extension::SideEffectClass::Observable => "read".to_owned(),
                crate::extension::SideEffectClass::Exclusive => "write".to_owned(),
            }),
            node_ids,
        });
    }
    Ok(scopes)
}

fn clone_models(source: &BTreeMap<String, RegisteredModel>) -> BTreeMap<String, RegisteredModel> {
    source
        .iter()
        .map(|(key, row)| {
            (
                key.clone(),
                RegisteredModel {
                    identity: row.identity.clone(),
                    adapter: Arc::clone(&row.adapter),
                },
            )
        })
        .collect()
}

fn clone_tools(source: &BTreeMap<String, RegisteredTool>) -> BTreeMap<String, RegisteredTool> {
    source
        .iter()
        .map(|(key, row)| {
            (
                key.clone(),
                RegisteredTool {
                    identity: row.identity.clone(),
                    adapter: Arc::clone(&row.adapter),
                },
            )
        })
        .collect()
}

/// Parses the tool/args pair from a model action envelope. An unparseable
/// envelope yields empty strings; the tool adapter then fails closed rather
/// than dispatching an unnamed tool.
fn parse_tool_selection(envelope: &str) -> (String, String) {
    let Ok(parsed) = crate::envelope::parse_envelope(envelope) else {
        return (String::new(), String::new());
    };
    let tool = parsed
        .field("tool")
        .map_or_else(|_| String::new(), str::to_owned);
    let args = parsed
        .field("args")
        .map_or_else(|_| String::new(), str::to_owned);
    (tool, args)
}

/// The decision ordinal the reducer assigns to an action envelope. Re-exported
/// so agent-layer code can assert that an adapter output maps onto the frozen
/// SELECT branches without reaching into the envelope module.
#[must_use]
pub fn action_ordinal(envelope: &str) -> u8 {
    parser_ordinal(envelope)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reactive() -> ReactiveModelAdapter {
        ReactiveModelAdapter::new("model-a", "1.0.0", "search").expect("adapter")
    }

    #[test]
    fn reactive_model_decides_from_context_not_test_scripts() {
        let model = reactive();
        let first = model.invoke(&ModelRequest {
            invocation_id: "n#1".into(),
            component: "c".into(),
            agent_id: "n".into(),
            task: "research tides".into(),
            context: String::new(),
            current_observation: None,
            historical_result: None,
            attempt: 1,
            occurrence: "occ-test".to_owned(),
            capabilities: vec![],
            conversation: String::new(),
        });
        match first {
            ModelResponse::Action(ModelAction::ToolCall { tool, .. }) => assert_eq!(tool, "search"),
            other => panic!("expected tool call, got {other:?}"),
        }
        // The observation from the tool now drives the terminal decision.
        let second = model.invoke(&ModelRequest {
            invocation_id: "n#1".into(),
            component: "c".into(),
            agent_id: "n".into(),
            task: "research tides".into(),
            context: "obs=search:tide-table".into(),
            current_observation: Some("search:tide-table".into()),
            historical_result: None,
            attempt: 1,
            occurrence: "occ-test".to_owned(),
            capabilities: vec![],
            conversation: String::new(),
        });
        match second {
            ModelResponse::Action(ModelAction::Final { answer }) => {
                assert_eq!(answer, "search:tide-table");
            }
            other => panic!("expected final, got {other:?}"),
        }
    }

    #[test]
    fn policy_model_is_an_independent_second_adapter() {
        let rules = vec![PolicyRule {
            keyword: "answer".into(),
            action: ModelAction::Final {
                answer: "direct".into(),
            },
        }];
        let model = PolicyModelAdapter::new("model-b", "1.0.0", rules, "lookup").expect("policy");
        assert_ne!(
            model.identity().implementation_digest,
            reactive().identity().implementation_digest
        );
        let matched = model.invoke(&ModelRequest {
            invocation_id: "p#1".into(),
            component: "c".into(),
            agent_id: "p".into(),
            task: "please answer this".into(),
            context: String::new(),
            current_observation: None,
            historical_result: None,
            attempt: 1,
            occurrence: "occ-test".to_owned(),
            capabilities: vec![],
            conversation: String::new(),
        });
        assert!(matches!(
            matched,
            ModelResponse::Action(ModelAction::Final { .. })
        ));
        let fallback = model.invoke(&ModelRequest {
            invocation_id: "p#1".into(),
            component: "c".into(),
            agent_id: "p".into(),
            task: "something else".into(),
            context: String::new(),
            current_observation: None,
            historical_result: None,
            attempt: 1,
            occurrence: "occ-test".to_owned(),
            capabilities: vec![],
            conversation: String::new(),
        });
        assert!(matches!(
            fallback,
            ModelResponse::Action(ModelAction::ToolCall { .. })
        ));
    }

    #[test]
    fn tool_adapters_cover_success_and_fail_closed_paths() {
        let echo = EchoToolAdapter::new("echo", "1", "pre").expect("echo");
        assert!(matches!(
            echo.invoke(&ToolRequest {
                invocation_id: "t#1".into(),
                component: "c".into(),
                tool: "echo".into(),
                args: "x".into(),
                context: String::new(),
                attempt: 1,
            }),
            ToolResult::Observation { .. }
        ));
        assert!(matches!(
            echo.invoke(&ToolRequest {
                invocation_id: "t#1".into(),
                component: "c".into(),
                tool: "echo".into(),
                args: " ".into(),
                context: String::new(),
                attempt: 1,
            }),
            ToolResult::Fault(AdapterFault::BadParameters)
        ));

        let mut table = BTreeMap::new();
        table.insert("k".to_owned(), "v".to_owned());
        let lookup = LookupToolAdapter::new("lookup", "1", table).expect("lookup");
        assert!(matches!(
            lookup.invoke(&ToolRequest {
                invocation_id: "t#1".into(),
                component: "c".into(),
                tool: "lookup".into(),
                args: "k".into(),
                context: String::new(),
                attempt: 1,
            }),
            ToolResult::Observation { .. }
        ));
        assert!(matches!(
            lookup.invoke(&ToolRequest {
                invocation_id: "t#1".into(),
                component: "c".into(),
                tool: "lookup".into(),
                args: "missing".into(),
                context: String::new(),
                attempt: 1,
            }),
            ToolResult::Fault(AdapterFault::Unknown)
        ));

        let validator = ValidatorToolAdapter::new("validate", "1", "token").expect("validator");
        assert!(matches!(
            validator.invoke(&ToolRequest {
                invocation_id: "t#1".into(),
                component: "c".into(),
                tool: "validate".into(),
                args: "token=abc".into(),
                context: String::new(),
                attempt: 1,
            }),
            ToolResult::Observation { .. }
        ));
        assert!(matches!(
            validator.invoke(&ToolRequest {
                invocation_id: "t#1".into(),
                component: "c".into(),
                tool: "validate".into(),
                args: "garbage".into(),
                context: String::new(),
                attempt: 1,
            }),
            ToolResult::Fault(AdapterFault::IllegalResponse)
        ));
    }

    #[test]
    fn fault_tool_injects_deterministic_timeout_then_recovers() {
        let fault = FaultToolAdapter::new("flaky", "1", AdapterFault::Timeout, 1).expect("fault");
        let first = fault.invoke(&ToolRequest {
            invocation_id: "t#1".into(),
            component: "c".into(),
            tool: "flaky".into(),
            args: "work".into(),
            context: String::new(),
            attempt: 1,
        });
        assert!(matches!(first, ToolResult::Fault(AdapterFault::Timeout)));
        let second = fault.invoke(&ToolRequest {
            invocation_id: "t#2".into(),
            component: "c".into(),
            tool: "flaky".into(),
            args: "work".into(),
            context: String::new(),
            attempt: 2,
        });
        assert!(matches!(second, ToolResult::Observation { .. }));
    }

    #[test]
    fn every_classified_fault_maps_to_a_stable_pinned_failure() {
        // Directly exercise the Cancelled variant (and the full fault table)
        // through the typed tool contract and the handler bridge, so a
        // cooperative cancellation cannot surface as an untyped error.
        let cases = [
            (AdapterFault::Cancelled, ADAPTER_CANCELLED_FAILURE),
            (AdapterFault::Timeout, ADAPTER_TIMEOUT_FAILURE),
            (
                AdapterFault::IllegalResponse,
                ADAPTER_ILLEGAL_RESPONSE_FAILURE,
            ),
            (AdapterFault::BadParameters, ADAPTER_BAD_PARAMETERS_FAILURE),
            (AdapterFault::Unknown, ADAPTER_UNKNOWN_FAILURE),
            (AdapterFault::Capability, ADAPTER_CAPABILITY_FAILURE),
            (
                AdapterFault::AttemptConflict,
                ADAPTER_ATTEMPT_CONFLICT_FAILURE,
            ),
            (AdapterFault::OutputLimit, ADAPTER_OUTPUT_LIMIT_FAILURE),
        ];
        for (fault, expected_pin) in cases {
            let tool = FaultToolAdapter::new("faulty", "1", fault, 1).expect("fault tool");
            let result = tool.invoke(&ToolRequest {
                invocation_id: "t#1".into(),
                component: "c".into(),
                tool: "faulty".into(),
                args: "work".into(),
                context: String::new(),
                attempt: 1,
            });
            assert!(matches!(result, ToolResult::Fault(actual) if actual == fault));
            assert_eq!(fault.failure_pin(), expected_pin);

            // The same deterministic fault is preserved through AdapterHandler.
            let mut registry = AdapterRegistry::new();
            registry
                .register_tool(Arc::new(
                    FaultToolAdapter::new("faulty", "1", fault, 1).expect("fault tool"),
                ))
                .expect("register");
            let snapshot = registry
                .bind(&[AdapterBindingRequest {
                    component: "faulty-c",
                    adapter_id: "faulty",
                    role: "tool",
                }])
                .expect("bind");
            let mut handler = AdapterHandler::new(&registry, snapshot).expect("handler");
            let reply = handler.complete(&InvocationRequest {
                occurrence: "occ".into(),
                node_id: "n".into(),
                component: "faulty-c".into(),
                role: "tool",
                attempt: 1,
                inputs: BTreeMap::from([(
                    "in".to_owned(),
                    "action=tool&tool=faulty&args=work".to_owned(),
                )]),
            });
            match reply {
                InvocationReply::Failed { failure } => {
                    assert_eq!(failure.as_deref(), Some(expected_pin));
                }
                InvocationReply::Succeeded { output } => {
                    panic!("fault {fault:?} unexpectedly succeeded: {output}")
                }
            }
        }
    }

    #[test]
    fn registry_rejects_silent_implementation_swap() {
        let mut registry = AdapterRegistry::new();
        registry
            .register_model(Arc::new(reactive()))
            .expect("register");
        // Same id/version but a different default tool changes the digest.
        let changed = ReactiveModelAdapter::new("model-a", "1.0.0", "other-tool").expect("two");
        let error = registry.register_model(Arc::new(changed)).unwrap_err();
        assert_eq!(error.code(), "adapter_implementation_replaced");
        // Identical re-registration is idempotent.
        registry
            .register_model(Arc::new(reactive()))
            .expect("idempotent");
        assert_eq!(registry.model_len(), 1);
    }

    #[test]
    fn snapshot_verify_detects_substitution_and_role_mismatch() {
        let mut registry = AdapterRegistry::new();
        registry
            .register_model(Arc::new(reactive()))
            .expect("model");
        registry
            .register_tool(Arc::new(
                EchoToolAdapter::new("echo", "1", "pre").expect("echo"),
            ))
            .expect("tool");
        let snapshot = registry
            .bind(&[
                AdapterBindingRequest {
                    component: "agent-node",
                    adapter_id: "model-a",
                    role: "agent",
                },
                AdapterBindingRequest {
                    component: "tool-node",
                    adapter_id: "echo",
                    role: "tool",
                },
            ])
            .expect("bind");
        registry.verify(&snapshot).expect("verifies");

        let role_error = registry
            .bind(&[AdapterBindingRequest {
                component: "x",
                adapter_id: "model-a",
                role: "tool",
            }])
            .unwrap_err();
        assert_eq!(role_error.code(), "adapter_role_rejected");

        // A new registry with a changed model digest fails the sealed snapshot.
        let mut drifted = AdapterRegistry::new();
        drifted
            .register_model(Arc::new(
                ReactiveModelAdapter::new("model-a", "1.0.0", "changed").expect("d"),
            ))
            .expect("model");
        drifted
            .register_tool(Arc::new(
                EchoToolAdapter::new("echo", "1", "pre").expect("echo"),
            ))
            .expect("tool");
        assert_eq!(
            drifted.verify(&snapshot).unwrap_err().code(),
            "adapter_assembly_substituted"
        );
    }

    #[test]
    fn handler_maps_adapter_outputs_onto_reducer_envelopes() {
        let mut registry = AdapterRegistry::new();
        registry
            .register_model(Arc::new(reactive()))
            .expect("model");
        registry
            .register_tool(Arc::new(
                EchoToolAdapter::new("search", "1", "found").expect("search"),
            ))
            .expect("tool");
        let snapshot = registry
            .bind(&[
                AdapterBindingRequest {
                    component: "agent-c",
                    adapter_id: "model-a",
                    role: "agent",
                },
                AdapterBindingRequest {
                    component: "tool-c",
                    adapter_id: "search",
                    role: "tool",
                },
            ])
            .expect("bind");
        let mut handler = AdapterHandler::new(&registry, snapshot).expect("handler");

        let model_reply = handler.complete(&InvocationRequest {
            occurrence: "occ".into(),
            node_id: "agent-node".into(),
            component: "agent-c".into(),
            role: "agent",
            attempt: 1,
            inputs: BTreeMap::from([("in".to_owned(), "research tides".to_owned())]),
        });
        match model_reply {
            InvocationReply::Succeeded { output } => {
                assert_eq!(action_ordinal(&output), 1, "tool branch ordinal");
                assert!(output.starts_with("action=tool&tool=search"));
            }
            InvocationReply::Failed { failure } => panic!("{failure:?}"),
        }

        let tool_reply = handler.complete(&InvocationRequest {
            occurrence: "occ".into(),
            node_id: "tool-node".into(),
            component: "tool-c".into(),
            role: "tool",
            attempt: 1,
            inputs: BTreeMap::from([(
                "in".to_owned(),
                "action=tool&tool=search&args=tides".to_owned(),
            )]),
        });
        match tool_reply {
            InvocationReply::Succeeded { output } => assert_eq!(output, "obs=search:found:tides"),
            InvocationReply::Failed { failure } => panic!("{failure:?}"),
        }
        assert_eq!(handler.call_count(), 2);
    }

    #[test]
    fn handler_rejects_duplicate_and_conflicting_completions_but_allows_new_iterations() {
        let mut registry = AdapterRegistry::new();
        registry
            .register_tool(Arc::new(
                EchoToolAdapter::new("echo", "1", "p").expect("echo"),
            ))
            .expect("tool");
        let snapshot = registry
            .bind(&[AdapterBindingRequest {
                component: "echo-c",
                adapter_id: "echo",
                role: "tool",
            }])
            .expect("bind");
        let mut handler = AdapterHandler::new(&registry, snapshot).expect("handler");

        let request = InvocationRequest {
            occurrence: "occ".into(),
            node_id: "loop-echo".into(),
            component: "echo-c".into(),
            role: "tool",
            attempt: 1,
            inputs: BTreeMap::from([("in".to_owned(), "action=tool&tool=echo&args=alpha".into())]),
        };
        assert!(matches!(
            handler.complete(&request),
            InvocationReply::Succeeded { .. }
        ));
        // Exact re-delivery is a duplicate.
        assert!(matches!(
            handler.complete(&request),
            InvocationReply::Failed { .. }
        ));
        // The same attempt with different input content is a conflict: a
        // changed fingerprint cannot slip a second invocation past the guard.
        let conflicting = InvocationRequest {
            inputs: BTreeMap::from([("in".to_owned(), "action=tool&tool=echo&args=beta".into())]),
            ..request.clone()
        };
        match handler.complete(&conflicting) {
            InvocationReply::Failed { failure } => {
                assert_eq!(failure.as_deref(), Some(ADAPTER_ATTEMPT_CONFLICT_FAILURE));
            }
            InvocationReply::Succeeded { output } => {
                panic!("conflicting attempt unexpectedly succeeded: {output}")
            }
        }
        // The conflicting delivery is recorded as its own classified fact.
        let conflict_row = handler
            .calls()
            .iter()
            .find(|call| call.outcome == "adapter_attempt_conflict")
            .expect("conflict row");
        assert_eq!(conflict_row.component, "echo-c");
        assert_eq!(
            conflict_row.request_digest,
            request_digest(&conflicting.inputs)
        );

        // The same item on a different occurrence is a new iteration, not a
        // redelivery or a conflict.
        let other_occurrence = InvocationRequest {
            occurrence: "op3:iter.1/iter.0".into(),
            ..request
        };
        assert!(matches!(
            handler.complete(&other_occurrence),
            InvocationReply::Succeeded { .. }
        ));
    }

    #[test]
    fn invocation_keys_do_not_alias_across_separator_characters() {
        // The historical unescaped joins could alias: node "a|b" attempt 1
        // encoded like node "a" with a different shape. Length-prefixing
        // makes every segment self-delimiting.
        let first = invocation_key(&["a|b", "1"]);
        let second = invocation_key(&["a", "b1"]);
        let third = invocation_key(&["a", "1"]);
        assert_ne!(first, second);
        assert_ne!(first, third);
        assert_ne!(second, third);
        // Segments containing every separator character stay intact.
        let hostile = invocation_key(&["x#1|y", "2"]);
        assert!(hostile.contains("x#1|y"));
        assert_ne!(hostile, invocation_key(&["x", "1|y2"]));
    }
}
