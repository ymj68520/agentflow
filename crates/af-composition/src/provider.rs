//! Provider-agnostic execution and capability contract (INTERNAL / NON-WIRE).
//!
//! This module deepens the existing [`crate::extension::ModelTransport`],
//! [`crate::extension::ProviderRegistry`] and [`crate::extension::ToolDefinition`]
//! into an explicit replaceable provider execution contract:
//!
//! ```text
//! ProviderRequest (messages, params, tool declarations, credential reference)
//!   → ProviderTransport::execute       (the provider execution boundary)
//!   → ProviderResponse (normalized content / structured tool calls / finish)
//!   → mapped onto the existing action envelopes and AdapterFault vocabulary
//! ```
//!
//! # Boundaries
//!
//! * No network, no shell, no MCP, no external command execution, no dynamic
//!   library loading. The only implementation in this module is the offline
//!   deterministic fixture transport; it never contacts any external service.
//! * No real credentials: a [`CredentialReference`] is an opaque handle the
//!   caller already holds. No API key is ever read, stored in a project,
//!   journal, log or frontend value, or transmitted anywhere.
//! * A new provider implementation enters by registering a transport in the
//!   runtime's provider registry. The core handler dispatch, the compiler and
//!   the reducer are not modified — the same substitution path as
//!   [`crate::extension::TransportModelAdapter`].
//! * The normalized completion of a real transport reaches a run only through
//!   the controlled internal completion channel (the managed effect host's
//!   execution step). No public API of this module can inject a completion
//!   into an Automatic run, and declaring a fixture transport never claims an
//!   external service connection.

use serde_json::{Value, json};

/// Opaque credential handle. The holder proves it owns a credential without
/// the contract ever seeing the credential material itself.
///
/// The handle is deliberately private and [`std::fmt::Debug`] is implemented
/// by hand: every derived or printed form shows only presence and a digest,
/// never the handle itself. No real credential material may enter a project,
/// an admission summary, a journal, an invocation log, a browser response or
/// an ordinary debug string.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CredentialReference {
    /// Caller-held opaque handle. Not a key, not a token, never logged and
    /// never exposed through a public accessor.
    handle: String,
}

impl CredentialReference {
    /// An absent credential reference: the request runs without credentials.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Attaches a caller-held opaque handle. The reference only proves
    /// identity and requests authorization; it is never a credential store
    /// and never an authentication service.
    #[must_use]
    pub fn with_handle(handle: impl Into<String>) -> Self {
        Self {
            handle: handle.into(),
        }
    }

    /// Whether any credential handle was attached.
    #[must_use]
    pub fn is_present(&self) -> bool {
        !self.handle.is_empty()
    }

    /// The credential material at the transport boundary only. Crate-private:
    /// evidence, debug and display forms can never reach it.
    pub(crate) fn material(&self) -> &str {
        &self.handle
    }

    /// The evidence-safe form: presence and a short digest only. The handle
    /// itself never enters logs, journals or project files.
    #[must_use]
    pub fn evidence(&self) -> Value {
        json!({
            "present": self.is_present(),
            "handle_digest": if self.is_present() {
                Some(crate::adapter::adapter_digest(&json!(self.handle)))
            } else {
                None
            },
            "material_stored": false,
        })
    }
}

impl std::fmt::Debug for CredentialReference {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CredentialReference")
            .field("present", &self.is_present())
            .field("material_stored", &false)
            .finish()
    }
}

impl std::fmt::Display for CredentialReference {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_present() {
            write!(formatter, "credential(present)")
        } else {
            write!(formatter, "credential(absent)")
        }
    }
}

/// Provider and model identity carried by every request and response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderIdentity {
    /// Registered provider id (for example `fixture-provider`).
    pub provider_id: String,
    /// Model identity served by the provider.
    pub model_id: String,
    /// Model version.
    pub model_version: String,
    /// Transport identity token.
    pub transport: String,
}

impl ProviderIdentity {
    /// The evidence-safe identity row.
    #[must_use]
    pub fn evidence(&self) -> Value {
        json!({
            "provider_id": self.provider_id,
            "model_id": self.model_id,
            "model_version": self.model_version,
            "transport": self.transport,
            "external_service": false,
        })
    }
}

/// One normalized request message. This is the unified INTERNAL/NON-WIRE
/// conversation vocabulary: every protocol adapter converts exactly these
/// roles onto its own wire shape, and every supported historical role stays
/// expressible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderMessage {
    /// System instruction. At most one, and only as the first message.
    System {
        /// Instruction text.
        text: String,
    },
    /// User/task turn.
    User {
        /// Turn text.
        text: String,
    },
    /// A previous assistant turn of the same conversation.
    Assistant {
        /// Assistant text.
        text: String,
    },
    /// One structured tool call the assistant produced in an earlier turn.
    /// It carries the transport-assigned call id and the declared tool name;
    /// it never authorizes anything by itself.
    ToolCall {
        /// Transport-assigned call identifier.
        call_id: String,
        /// Declared tool name.
        tool: String,
        /// Structured arguments payload.
        arguments: String,
    },
    /// A previous tool call's observed result fed back to the model. The
    /// `call_id` must reference a [`ProviderMessage::ToolCall`] of the same
    /// conversation; the binding is validated before any transport runs.
    ToolResult {
        /// Identifier of the answered structured call.
        call_id: String,
        /// Observation text.
        text: String,
    },
}

impl ProviderMessage {
    /// Stable role token used by protocol adapters and evidence rows.
    #[must_use]
    pub fn role(&self) -> &'static str {
        match self {
            Self::System { .. } => "system",
            Self::User { .. } => "user",
            Self::Assistant { .. } => "assistant",
            Self::ToolCall { .. } => "tool_call",
            Self::ToolResult { .. } => "tool_result",
        }
    }

    /// The text length this message contributes to the request size.
    fn text_bytes(&self) -> usize {
        match self {
            Self::System { text }
            | Self::User { text }
            | Self::Assistant { text }
            | Self::ToolResult { text, .. } => text.len(),
            Self::ToolCall {
                call_id,
                tool,
                arguments,
            } => call_id.len() + tool.len() + arguments.len(),
        }
    }

    /// The call id this message references, when it carries one.
    #[must_use]
    pub fn call_id(&self) -> Option<&str> {
        match self {
            Self::ToolCall { call_id, .. } | Self::ToolResult { call_id, .. } => {
                Some(call_id.as_str())
            }
            _ => None,
        }
    }
}

/// Declared tool visibility inside one request. Declarations name existing
/// [`crate::extension::ToolDefinition`]s; the provider never invents tools.
/// The declaration carries the tool's actual verified parameter schema, not
/// only its name and digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderToolDeclaration {
    /// Registered tool name.
    pub name: String,
    /// Digest of the canonical tool declaration the provider was shown.
    pub declaration_digest: String,
    /// The actual verified parameter schema of the declared tool, rendered
    /// from its registered definition. An absent schema is `null`.
    pub parameter_schema: Value,
    /// Strict JSON Schema rendering of the declared parameters (Round25
    /// goal §七): an object schema with per-parameter JSON types, the
    /// declared required names and `additionalProperties: false`. This — not
    /// the internal segment schema — is what a real provider declares to its
    /// model.
    pub json_schema: Value,
}

/// Request parameters. Numeric values are ceilings, never grants.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderRequestParams {
    /// Attempt ordinal of the calling occurrence.
    pub attempt: u32,
    /// Maximum resolved request bytes.
    pub max_request_bytes: usize,
    /// Maximum normalized response bytes.
    pub max_response_bytes: usize,
    /// Provider-side execution window, when the provider declares one.
    pub timeout_ms: Option<u64>,
    /// Whether the caller asked for cooperative cancellation support.
    pub cancellable: bool,
}

/// One provider execution request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRequest {
    /// Provider and model identity.
    pub identity: ProviderIdentity,
    /// Normalized message structure.
    pub messages: Vec<ProviderMessage>,
    /// Tool declarations visible to the model.
    pub tools: Vec<ProviderToolDeclaration>,
    /// Request parameters.
    pub params: ProviderRequestParams,
    /// Opaque credential reference. No credential material travels here.
    pub credential: CredentialReference,
}

impl ProviderRequest {
    /// Resolved request size used against the declared ceiling.
    #[must_use]
    pub fn request_bytes(&self) -> usize {
        let messages: usize = self.messages.iter().map(ProviderMessage::text_bytes).sum();
        let tools: usize = self.tools.iter().map(|tool| tool.name.len()).sum();
        messages + tools
    }

    /// Structural conversation legality. These are the unified message-order
    /// rules every protocol adapter may rely on:
    ///
    /// * at most one [`ProviderMessage::System`], and only as the first
    ///   message;
    /// * at least one [`ProviderMessage::User`];
    /// * every [`ProviderMessage::ToolResult`] references an earlier
    ///   [`ProviderMessage::ToolCall`] of the same request by exact call id,
    ///   so a result can never answer a call nobody made;
    /// * a [`ProviderMessage::ToolCall`] follows an [`ProviderMessage::Assistant`]
    ///   or another tool-call turn of the same assistant decision.
    #[must_use]
    pub fn message_order_errors(&self) -> Vec<&'static str> {
        let mut errors = Vec::new();
        let mut announced_calls: Vec<&str> = Vec::new();
        let mut answered: Vec<&str> = Vec::new();
        for (index, message) in self.messages.iter().enumerate() {
            match message {
                ProviderMessage::System { .. } => {
                    if index != 0 {
                        errors.push("system_message_not_first");
                    }
                }
                ProviderMessage::User { .. } => {}
                ProviderMessage::Assistant { .. } => {}
                ProviderMessage::ToolCall { call_id, .. } => {
                    if index == 0 {
                        errors.push("tool_call_first_message");
                    }
                    // A structured call IS the assistant turn in the unified
                    // vocabulary — a user turn followed directly by the
                    // model's tool call is the canonical single-round
                    // sequence. What cannot happen is a tool call floating
                    // directly after ANOTHER round's tool result with no
                    // assistant turn in between (Round25 goal §七: nothing
                    // synthesized, nothing dropped).
                    if index > 0
                        && matches!(self.messages[index - 1], ProviderMessage::ToolResult { .. })
                    {
                        errors.push("tool_call_without_assistant_turn");
                    }
                    announced_calls.push(call_id.as_str());
                }
                ProviderMessage::ToolResult { call_id, .. } => {
                    if !announced_calls.contains(&call_id.as_str())
                        || answered.contains(&call_id.as_str())
                    {
                        errors.push("tool_result_without_matching_call");
                    } else {
                        answered.push(call_id.as_str());
                    }
                }
            }
        }
        if !self
            .messages
            .iter()
            .any(|message| matches!(message, ProviderMessage::User { .. }))
        {
            errors.push("missing_user_message");
        }
        errors
    }
}

/// One structured tool call produced by the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderToolCall {
    /// Provider-assigned call identifier.
    pub call_id: String,
    /// Declared tool name.
    pub tool: String,
    /// Structured arguments payload.
    pub arguments: String,
}

/// Why the provider stopped producing content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderFinish {
    /// Normal stop with final content.
    Stop,
    /// The model requested one or more structured tool calls.
    ToolUse,
    /// Output was cut at the declared ceiling.
    Truncated,
    /// The request was rejected before generation.
    Rejected,
}

impl ProviderFinish {
    /// Stable evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stop => "stop",
            Self::ToolUse => "tool_use",
            Self::Truncated => "truncated",
            Self::Rejected => "rejected",
        }
    }
}

/// One normalized provider response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderResponse {
    /// Stop reason.
    pub finish: ProviderFinish,
    /// Final content, when the finish is a normal stop.
    pub content: Option<String>,
    /// Structured tool calls, when the finish is a tool use.
    pub tool_calls: Vec<ProviderToolCall>,
    /// Resolved response size.
    pub output_bytes: usize,
    /// The identity that produced this response.
    pub identity: ProviderIdentity,
}

impl ProviderResponse {
    /// The output size recomputed from the actual payload. A response's
    /// declared `output_bytes` is never trusted: validation compares this
    /// re-derived value against the declared one and refuses a mismatch.
    #[must_use]
    pub fn actual_output_bytes(&self) -> usize {
        let content = self.content.as_ref().map_or(0, String::len);
        let calls: usize = self
            .tool_calls
            .iter()
            .map(|call| call.call_id.len() + call.tool.len() + call.arguments.len())
            .sum();
        content + calls
    }

    /// Normalized size evidence row.
    #[must_use]
    pub fn evidence(&self) -> Value {
        json!({
            "finish": self.finish.as_str(),
            "content_bytes": self.content.as_ref().map(String::len),
            "tool_calls": self.tool_calls.len(),
            "output_bytes": self.output_bytes,
            "identity": self.identity.evidence(),
        })
    }
}

/// Classifiable provider failure. Every variant maps onto the existing
/// internal adapter fault vocabulary — no new formal failure domain is
/// introduced, and a Timeout classification never claims the provider
/// actually stopped executing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderFailure {
    /// Malformed or oversized request.
    BadRequest,
    /// Declared limits exceeded.
    OverLimit {
        /// Which ceiling was exceeded: `request` or `response`.
        field: &'static str,
    },
    /// The declared execution window elapsed. This classifies the local
    /// observation only; whether the provider actually stopped is unknown
    /// without a real stop guarantee.
    Timeout,
    /// Cooperative cancellation was accepted before any result.
    Cancelled,
    /// The response was not a legal normalized payload.
    IllegalResponse,
    /// The declared tool call was structurally illegal.
    IllegalToolCall,
    /// The credential reference was rejected by the provider policy.
    Unauthorized,
    /// The provider is not available for this request.
    Unavailable,
    /// Registration refused: the same provider/model identity would replace a
    /// different actual registration. A registered identity is immutable.
    IdentityConflict,
    /// Registration refused: the same declared identity would silently swap
    /// the actual implementation instance or its declared capabilities.
    ImplementationConflict,
    /// A response names an identity other than the request's.
    IdentityMismatch,
    /// A response names a tool that was never declared to the provider.
    UndeclaredTool,
    /// The response carries more structured tool calls than the current
    /// single-action contract can express. Refused explicitly, never dropped.
    UnsupportedMultiTool,
    /// A response reuses a call id that was already produced or answered.
    DuplicateCallId,
    /// The declared response size disagrees with the actual content.
    SizeMismatch,
    /// Nothing classifiable.
    Unknown,
}

impl ProviderFailure {
    /// Stable failure code token.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::BadRequest => "provider_bad_request",
            Self::OverLimit { .. } => "provider_over_limit",
            Self::Timeout => "provider_timeout",
            Self::Cancelled => "provider_cancelled",
            Self::IllegalResponse => "provider_illegal_response",
            Self::IllegalToolCall => "provider_illegal_tool_call",
            Self::Unauthorized => "provider_unauthorized",
            Self::Unavailable => "provider_unavailable",
            Self::IdentityConflict => "provider_identity_conflict",
            Self::ImplementationConflict => "provider_implementation_conflict",
            Self::IdentityMismatch => "provider_identity_mismatch",
            Self::UndeclaredTool => "provider_undeclared_tool",
            Self::UnsupportedMultiTool => "provider_multi_tool_unsupported",
            Self::DuplicateCallId => "provider_duplicate_call_id",
            Self::SizeMismatch => "provider_size_mismatch",
            Self::Unknown => "provider_unknown",
        }
    }

    /// Mapping onto the existing internal adapter fault vocabulary.
    #[must_use]
    pub const fn adapter_fault(&self) -> crate::adapter::AdapterFault {
        use crate::adapter::AdapterFault;
        match self {
            Self::BadRequest | Self::IllegalToolCall => AdapterFault::BadParameters,
            Self::OverLimit { .. } | Self::SizeMismatch => AdapterFault::OutputLimit,
            Self::Timeout => AdapterFault::Timeout,
            Self::IllegalResponse | Self::Unknown | Self::UnsupportedMultiTool => {
                AdapterFault::IllegalResponse
            }
            Self::Cancelled => AdapterFault::Cancelled,
            Self::Unauthorized
            | Self::Unavailable
            | Self::IdentityConflict
            | Self::ImplementationConflict
            | Self::IdentityMismatch
            | Self::UndeclaredTool => AdapterFault::Capability,
            Self::DuplicateCallId => AdapterFault::IllegalResponse,
        }
    }
}

/// Declared capabilities of one provider transport. Every capability is an
/// honest declaration, never an assumption; the boolean facets are the
/// declaration itself, not hidden control flow.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCapabilities {
    /// Maximum accepted request bytes.
    pub max_request_bytes: usize,
    /// Maximum produced response bytes.
    pub max_response_bytes: usize,
    /// The provider honors a declared execution window.
    pub timeout_supported: bool,
    /// The provider reports cooperative cancellation outcomes.
    pub cancel_supported: bool,
    /// Structured tool calls are supported.
    pub structured_tool_calls: bool,
    /// Streaming output. Always false in this internal contract.
    pub streaming: bool,
    /// Whether the transport reaches an external service. Always false here:
    /// every transport in this module is offline and deterministic.
    pub external_network: bool,
}

impl Default for ProviderCapabilities {
    fn default() -> Self {
        Self {
            max_request_bytes: 64 * 1024,
            max_response_bytes: 64 * 1024,
            timeout_supported: false,
            cancel_supported: false,
            structured_tool_calls: true,
            streaming: false,
            external_network: false,
        }
    }
}

impl ProviderCapabilities {
    /// Capability evidence row.
    #[must_use]
    pub fn evidence(&self) -> Value {
        json!({
            "max_request_bytes": self.max_request_bytes,
            "max_response_bytes": self.max_response_bytes,
            "timeout_supported": self.timeout_supported,
            "cancel_supported": self.cancel_supported,
            "structured_tool_calls": self.structured_tool_calls,
            "streaming": self.streaming,
            "external_network": self.external_network,
        })
    }

    /// The stable internal digest of the declared capabilities. Registration
    /// binds this digest, so a capability change under a stable identity is a
    /// refused implementation swap, never a silent upgrade.
    #[must_use]
    pub fn capability_digest(&self) -> String {
        crate::adapter::adapter_digest(&self.evidence())
    }
}

/// Cooperative cancellation report of one provider call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderCancelDisposition {
    /// The call provably never produced a result or observable effect.
    CancelledBeforeStart,
    /// Termination cannot be proven; treat the attempt as Unknown.
    Unknown,
    /// The provider holds nothing for this call.
    NotPending,
}

impl ProviderCancelDisposition {
    /// Stable evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CancelledBeforeStart => "cancelled_before_start",
            Self::Unknown => "unknown",
            Self::NotPending => "not_pending",
        }
    }
}

/// Replaceable provider execution contract. Implementations are synchronous,
/// in-process and offline; the normalized completion of a real transport
/// reaches a run only through the managed effect host's controlled internal
/// completion channel.
pub trait ProviderTransport: Send + Sync {
    /// Provider and model identity served by this transport.
    fn identity(&self) -> &ProviderIdentity;
    /// Honest capability declaration.
    fn capabilities(&self) -> &ProviderCapabilities;
    /// The declared transport implementation pin. Registration records this
    /// token, so the same declared identity can never silently stand for a
    /// different actual implementation.
    fn implementation(&self) -> &str {
        "undeclared-transport"
    }
    /// The protocol this transport actually executes, when the transport is
    /// protocol-bound. A model binding whose declared protocol differs from
    /// the registered transport protocol is refused at bind time, so a
    /// registered protocol can never silently diverge from the protocol the
    /// wire exchange actually runs.
    fn protocol_name(&self) -> Option<&str> {
        None
    }
    /// Executes one request: converts the normalized request into the
    /// provider form, produces the normalized response or a classifiable
    /// failure. Declared ceilings are enforced here.
    ///
    /// # Errors
    /// [`ProviderFailure`] when the request cannot be executed lawfully.
    fn execute(&self, request: &ProviderRequest) -> Result<ProviderResponse, ProviderFailure>;
    /// Actual offline request/response evidence retained by a transport that
    /// supports inspection. Live transports may return an empty row set; this
    /// method never performs a request and is never part of admission.
    fn exchange_evidence(&self) -> Vec<Value> {
        Vec::new()
    }
    /// Reports the cooperative cancellation state of one call identifier.
    fn cancel(&self, call_id: &str) -> ProviderCancelDisposition {
        let _ = call_id;
        ProviderCancelDisposition::NotPending
    }
}

/// Scripted behavior of the offline fixture transport.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FixtureScript {
    /// Echo normalization: content mirrors the last user message and each
    /// declared tool may be echoed back as one structured call.
    #[default]
    Normal,
    /// Fail with an explicit classifiable failure.
    Fail(ProviderFailure),
    /// Produce content cut at `bytes` and finish truncated.
    Truncate(usize),
    /// Produce a structurally illegal tool call.
    IllegalToolCall,
}

/// Deterministic offline fixture transport. It proves request/response
/// conversion, error responses, truncation, illegal tool calls and ceiling
/// enforcement without any network. It is never presented as a connected
/// external provider.
pub struct FixtureProviderTransport {
    identity: ProviderIdentity,
    capabilities: ProviderCapabilities,
    script: FixtureScript,
}

impl FixtureProviderTransport {
    /// Builds a fixture transport for one provider/model identity.
    #[must_use]
    pub fn new(identity: ProviderIdentity, script: FixtureScript) -> Self {
        Self {
            identity,
            capabilities: ProviderCapabilities::default(),
            script,
        }
    }

    /// Overrides the declared capabilities (a fixture may model a provider
    /// with tighter ceilings; it can never widen a caller's own contract).
    #[must_use]
    pub fn with_capabilities(mut self, capabilities: ProviderCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    fn normalized_content(request: &ProviderRequest) -> String {
        request
            .messages
            .iter()
            .rev()
            .find_map(|message| match message {
                ProviderMessage::User { text } => Some(format!("echo:{text}")),
                _ => None,
            })
            .unwrap_or_else(|| "echo:".to_owned())
    }
}

impl ProviderTransport for FixtureProviderTransport {
    fn identity(&self) -> &ProviderIdentity {
        &self.identity
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        &self.capabilities
    }

    fn implementation(&self) -> &str {
        "fixture-provider-transport"
    }

    fn execute(&self, request: &ProviderRequest) -> Result<ProviderResponse, ProviderFailure> {
        // Identity consistency: a request naming another provider is refused
        // before anything is converted.
        if request.identity != self.identity {
            return Err(ProviderFailure::BadRequest);
        }
        // Credential policy: the reference must be absent or a declared
        // fixture handle. The contract never inspects credential material.
        if request.credential.is_present() && request.credential.material() != "fixture-credential"
        {
            return Err(ProviderFailure::Unauthorized);
        }
        // Declared request ceiling enforcement.
        if request.request_bytes() > self.capabilities.max_request_bytes
            || request.params.max_request_bytes > self.capabilities.max_request_bytes
        {
            return Err(ProviderFailure::OverLimit { field: "request" });
        }
        match &self.script {
            FixtureScript::Fail(failure) => Err(failure.clone()),
            FixtureScript::Truncate(bytes) => {
                let full = Self::normalized_content(request);
                let cut: String = full.chars().take(*bytes).collect();
                let output_bytes = cut.len().min(self.capabilities.max_response_bytes);
                let content: String = cut.chars().take(output_bytes).collect();
                Ok(ProviderResponse {
                    finish: ProviderFinish::Truncated,
                    output_bytes: content.len(),
                    content: Some(content),
                    tool_calls: Vec::new(),
                    identity: self.identity.clone(),
                })
            }
            FixtureScript::IllegalToolCall => {
                let tool_calls = vec![ProviderToolCall {
                    call_id: "fixture-call".to_owned(),
                    // An undeclared tool is structurally illegal: the
                    // caller validates the call against its declarations.
                    tool: "undeclared_tool".to_owned(),
                    arguments: String::new(),
                }];
                let response = ProviderResponse {
                    finish: ProviderFinish::ToolUse,
                    content: None,
                    output_bytes: 0,
                    tool_calls,
                    identity: self.identity.clone(),
                };
                Ok(ProviderResponse {
                    output_bytes: response.actual_output_bytes(),
                    ..response
                })
            }
            FixtureScript::Normal => {
                let content = Self::normalized_content(request);
                let tool_calls = request
                    .tools
                    .iter()
                    .enumerate()
                    .map(|(index, tool)| ProviderToolCall {
                        call_id: format!("fixture-call-{index}"),
                        tool: tool.name.clone(),
                        arguments: String::new(),
                    })
                    .collect::<Vec<_>>();
                let finish = if tool_calls.is_empty() {
                    ProviderFinish::Stop
                } else {
                    ProviderFinish::ToolUse
                };
                let content = if finish == ProviderFinish::Stop {
                    Some(content)
                } else {
                    None
                };
                let response = ProviderResponse {
                    finish,
                    output_bytes: 0,
                    content,
                    tool_calls,
                    identity: self.identity.clone(),
                };
                let output_bytes = response.actual_output_bytes();
                if output_bytes > self.capabilities.max_response_bytes {
                    return Err(ProviderFailure::OverLimit { field: "response" });
                }
                Ok(ProviderResponse {
                    output_bytes,
                    ..response
                })
            }
        }
    }
}

/// One immutable registration row. A registered `(provider id, model id)`
/// pair pins the declared identity, the transport implementation pin, the
/// capability digest and the exact implementation instance together. None of
/// them can change without a refused re-registration.
#[derive(Clone)]
pub struct RegisteredProviderTransport {
    /// Declared provider and model identity.
    pub identity: ProviderIdentity,
    /// Declared transport implementation pin.
    pub implementation: String,
    /// Digest of the declared capabilities at registration time.
    pub capability_digest: String,
    /// The exact implementation instance.
    pub transport: std::sync::Arc<dyn ProviderTransport>,
}

impl RegisteredProviderTransport {
    /// Stable evidence row. No credential or request payload ever appears.
    #[must_use]
    pub fn evidence(&self) -> Value {
        json!({
            "identity": self.identity.evidence(),
            "implementation": self.implementation,
            "capability_digest": self.capability_digest,
            "capabilities": self.transport.capabilities().evidence(),
        })
    }
}

/// The immutable binding snapshot a caller receives at admission time. A run
/// holds this exact binding: later registry edits, profile edits or project
/// asset changes cannot re-point an already admitted execution.
#[derive(Clone)]
pub struct ProviderTransportBinding {
    /// The pinned registration row.
    pub registration: std::sync::Arc<RegisteredProviderTransport>,
}

impl ProviderTransportBinding {
    /// The exact implementation instance of this binding.
    #[must_use]
    pub fn transport(&self) -> &std::sync::Arc<dyn ProviderTransport> {
        &self.registration.transport
    }

    /// The pinned provider and model identity.
    #[must_use]
    pub fn identity(&self) -> &ProviderIdentity {
        &self.registration.identity
    }

    /// Evidence row of the pinned binding.
    #[must_use]
    pub fn evidence(&self) -> Value {
        json!({
            "binding": "admission_snapshot",
            "registration": self.registration.evidence(),
        })
    }
}

/// Registry of provider transports keyed by `(provider id, model id)`. One
/// provider may serve several models; one model identity has exactly one
/// immutable registration. A new provider implementation enters here; the
/// core handler dispatch, the compiler and the reducer stay untouched. This
/// is the future real-provider access point — registering a transport never
/// claims an external service connection.
#[derive(Clone, Default)]
pub struct ProviderExecutionRegistry {
    transports:
        std::collections::BTreeMap<(String, String), std::sync::Arc<RegisteredProviderTransport>>,
}

impl std::fmt::Debug for ProviderExecutionRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderExecutionRegistry")
            .field("providers", &self.provider_ids())
            .finish()
    }
}

impl ProviderExecutionRegistry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers one transport. The `(provider id, model id)` identity is
    /// immutable:
    ///
    /// * the identical implementation instance re-registering is idempotent;
    /// * a different declared identity under the same key is an
    ///   [`ProviderFailure::IdentityConflict`];
    /// * the same declared identity backed by a different implementation
    ///   instance or different declared capabilities is an
    ///   [`ProviderFailure::ImplementationConflict`] — a registration is
    ///   never silently replaced.
    ///
    /// # Errors
    /// [`ProviderFailure::IdentityConflict`] or
    /// [`ProviderFailure::ImplementationConflict`] as described above.
    pub fn register(
        &mut self,
        transport: std::sync::Arc<dyn ProviderTransport>,
    ) -> Result<(), ProviderFailure> {
        let identity = transport.identity();
        let key = (identity.provider_id.clone(), identity.model_id.clone());
        if let Some(existing) = self.transports.get(&key) {
            let same_instance = std::sync::Arc::as_ptr(&existing.transport).addr()
                == std::sync::Arc::as_ptr(&transport).addr();
            if same_instance {
                return Ok(());
            }
            if existing.identity != *identity {
                return Err(ProviderFailure::IdentityConflict);
            }
            if existing.implementation != transport.implementation()
                || existing.capability_digest != transport.capabilities().capability_digest()
            {
                return Err(ProviderFailure::ImplementationConflict);
            }
            // Same identity, same pins, but a distinct instance: still a
            // silent replacement of the registered implementation.
            return Err(ProviderFailure::ImplementationConflict);
        }
        let row = std::sync::Arc::new(RegisteredProviderTransport {
            identity: identity.clone(),
            implementation: transport.implementation().to_owned(),
            capability_digest: transport.capabilities().capability_digest(),
            transport,
        });
        self.transports.insert(key, row);
        Ok(())
    }

    /// Resolves the immutable binding of one exact provider/model pair.
    #[must_use]
    pub fn bind(&self, provider_id: &str, model_id: &str) -> Option<ProviderTransportBinding> {
        self.transports
            .get(&(provider_id.to_owned(), model_id.to_owned()))
            .map(|registration| ProviderTransportBinding {
                registration: std::sync::Arc::clone(registration),
            })
    }

    /// Legacy single-model resolution: returns a binding only when the
    /// provider serves exactly one model, so an ambiguous multi-model
    /// provider can never resolve by provider id alone.
    #[must_use]
    pub fn resolve(&self, provider_id: &str) -> Option<ProviderTransportBinding> {
        let models = self.model_ids(provider_id);
        if models.len() != 1 {
            return None;
        }
        self.bind(provider_id, &models[0])
    }

    /// The model ids one registered provider serves, in stable order.
    #[must_use]
    pub fn model_ids(&self, provider_id: &str) -> Vec<String> {
        self.transports
            .keys()
            .filter(|(provider, _)| provider == provider_id)
            .map(|(_, model)| model.clone())
            .collect()
    }

    /// Registered provider ids, in order.
    #[must_use]
    pub fn provider_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .transports
            .keys()
            .map(|(provider, _)| provider.clone())
            .collect();
        ids.dedup();
        ids
    }

    /// Evidence rows of every registered transport.
    #[must_use]
    pub fn evidence(&self) -> Vec<Value> {
        self.transports.values().map(|row| row.evidence()).collect()
    }

    /// Read-only actual exchanges of one exact provider/model transport.
    #[must_use]
    pub fn exchange_evidence(&self, provider_id: &str, model_id: &str) -> Vec<Value> {
        self.transports
            .get(&(provider_id.to_owned(), model_id.to_owned()))
            .map_or_else(Vec::new, |row| row.transport.exchange_evidence())
    }
}
