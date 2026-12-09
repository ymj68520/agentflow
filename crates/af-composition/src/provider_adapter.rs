//! Generic provider↔model adaptation layer (INTERNAL / NON-WIRE).
//!
//! This module completes the Round21 execution chain
//!
//! ```text
//! User Harness → Model node → Provider/Model configuration → Compile
//!   → Admission seal → AdapterHandler → Managed Effect Host
//!   → ProviderTransport → legal Completion → Reducer
//! ```
//!
//! by adapting the existing [`crate::adapter::ModelAdapter`] interface onto a
//! registered [`crate::provider::ProviderTransport`]:
//!
//! * [`ProviderTransportModelAdapter`] is a normal model adapter. It converts
//!   the real run input (task, context, observation, node policy) into a
//!   [`crate::provider::ProviderRequest`], executes the bound transport,
//!   validates the response and maps it onto the existing action envelopes
//!   and the [`crate::adapter::AdapterFault`] vocabulary. The core handler
//!   dispatch, the compiler and the reducer are not modified: a new provider
//!   joins by registration and binding only.
//! * [`ModelProtocolAdapter`] converts the unified message vocabulary onto
//!   two concretely different offline protocol shapes (an OpenAI-style flat
//!   role/message form and an Anthropic-style block/content form). Both are
//!   local fixtures: no network, no real service, no API-compatibility claim.
//! * [`ScriptedProtocolTransport`] is the offline protocol fixture provider:
//!   it drives the actual encode → wire → decode path through the selected
//!   protocol adapter inside a real [`crate::provider::ProviderTransport`],
//!   so protocol fixtures always cross the provider adapter and the runtime.
//!
//! # Response safety
//!
//! Every normalized response is re-validated from its actual payload before
//! it may become a completion: identity agreement, known finish reason,
//! recomputed output size, declared tool names, argument schemas, call-id
//! uniqueness and the single-action expression contract. A truncated or
//! oversized response is never auto-accepted; the provider call still counts
//! as billable regardless of the outcome.
//!
//! # Conversation ownership
//!
//! The adapter keeps one conversation ledger per run-scoped conversation key.
//! A tool call produced in round one is answered in round two by a tool
//! result bound to the original call id. A response that cannot be expressed
//! by the current single-action contract is explicitly refused, never
//! silently truncated to its first tool call.

use crate::adapter::{
    AdapterFault, AdapterIdentity, AdapterKind, ModelAction, ModelRequest, ModelResponse,
    adapter_digest, invocation_key,
};
use crate::error::CompositionError;
use crate::extension::{
    ParamType, ToolDefinition, decode_param_value_segment, encode_param_value_segment,
};
use crate::provider::{
    CredentialReference, ProviderCapabilities, ProviderFailure, ProviderFinish, ProviderIdentity,
    ProviderMessage, ProviderRequest, ProviderRequestParams, ProviderResponse, ProviderToolCall,
    ProviderToolDeclaration, ProviderTransport, ProviderTransportBinding,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// The request-conversion contract version. It participates in the adapter
/// implementation digest, so a change of the request mapping is a new
/// implementation identity, never a silent re-pointing of a sealed run.
pub const PROVIDER_REQUEST_CONTRACT: &str = "provider-request-contract-v1";

/// The protocol implementation identity contract. Both offline protocol
/// fixtures derive their [`ModelProtocolAdapter::implementation_digest`] from
/// it, so the digest binds the actual protocol implementation, not just its
/// display name.
pub const PROTOCOL_IMPLEMENTATION_CONTRACT: &str = "model-protocol-impl-v1";

/// Digest shared by the offline protocol fixtures: identity over the
/// protocol implementation contract and the stable protocol name.
fn protocol_implementation_digest(name: &str) -> String {
    adapter_digest(&json!({
        "contract": PROTOCOL_IMPLEMENTATION_CONTRACT,
        "protocol": name,
    }))
}

/// One completion a fixture provider intends to produce. The scripted
/// transport renders it onto the selected protocol's wire shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCompletionDraft {
    /// Stop reason.
    pub finish: ProviderFinish,
    /// Final content, when the finish is a normal stop.
    pub content: Option<String>,
    /// Structured tool calls, when the finish is a tool use.
    pub tool_calls: Vec<ProviderToolCall>,
}

impl ProviderCompletionDraft {
    /// Builds the normalized [`ProviderResponse`] for this draft under one
    /// identity, with the output size recomputed from the actual payload.
    #[must_use]
    pub fn to_response(&self, identity: &ProviderIdentity) -> ProviderResponse {
        let response = ProviderResponse {
            finish: self.finish,
            content: self.content.clone(),
            output_bytes: 0,
            tool_calls: self.tool_calls.clone(),
            identity: identity.clone(),
        };
        ProviderResponse {
            output_bytes: response.actual_output_bytes(),
            ..response
        }
    }
}

/// One turn of the scripted protocol fixture. `Complete` renders a lawful
/// completion through the selected protocol adapter; `Raw` injects an exact
/// wire payload (used for truncated, illegal and duplicate-field payloads);
/// `Fail` fails at the transport boundary before any wire exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireTurn {
    /// A lawful scripted completion, encoded with the selected protocol.
    Complete(ProviderCompletionDraft),
    /// An exact wire response payload, decoded verbatim by the protocol.
    Raw(Value),
    /// A classifiable transport failure before any wire exchange.
    Fail(ProviderFailure),
}

impl WireTurn {
    /// The canonical identity form of one scripted turn. The exact scripted
    /// content — completions, raw payloads and failure classes — participates
    /// in the transport implementation pin, so the same declared identity can
    /// never stand for a different script in a restored process.
    #[must_use]
    pub fn identity_json(&self) -> Value {
        match self {
            Self::Complete(draft) => json!({
                "kind": "complete",
                "finish": draft.finish.as_str(),
                "content": draft.content,
                "tool_calls": draft
                    .tool_calls
                    .iter()
                    .map(|call| json!({
                        "call_id": call.call_id,
                        "tool": call.tool,
                        "arguments": call.arguments,
                    }))
                    .collect::<Vec<_>>(),
            }),
            Self::Raw(raw) => json!({
                "kind": "raw",
                "payload_digest": adapter_digest(raw),
            }),
            Self::Fail(failure) => json!({
                "kind": "fail",
                "code": failure.code(),
            }),
        }
    }
}

/// One observed provider exchange: the encoded request shape, the exact wire
/// response that was decoded, and the outcome class. Worker evidence only —
/// never a journal event and never a claim about an external service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderExchange {
    /// Protocol adapter that encoded the request.
    pub protocol: String,
    /// Digest of the encoded wire request.
    pub wire_request_digest: String,
    /// The actual encoded wire request, retained as worker evidence.
    pub wire_request: Value,
    /// Digest of the raw wire response (absent for transport failures).
    pub wire_response_digest: Option<String>,
    /// The actual raw wire response, when one existed.
    pub wire_response: Option<Value>,
    /// Outcome: `ok:<finish>` or the failure code.
    pub outcome: String,
    /// Actual recomputed response size, when a response existed.
    pub output_bytes: Option<usize>,
    /// The actual encoded wire request size in bytes. Distinct from the
    /// normalized request size: the wire form is what the protocol emitted.
    pub wire_request_bytes: usize,
    /// The actual wire response size in bytes, when a response existed.
    pub wire_response_bytes: Option<usize>,
}

/// Converts the unified provider request/response vocabulary onto one
/// concrete protocol shape. Implementations are offline, deterministic and
/// internal: encoding produces a local wire value, decoding parses a local
/// wire value back. Neither side touches a network.
pub trait ModelProtocolAdapter: Send + Sync {
    /// Stable protocol name; participates in the adapter identity.
    fn name(&self) -> &'static str;

    /// The implementation identity of this protocol adapter. Two protocol
    /// implementations that only share a name but differ in behavior must
    /// produce different digests, so a same-name swap can never silently
    /// re-enter a bound or restored adapter identity. Every implementation
    /// declares its own digest; there is no name-only default.
    fn implementation_digest(&self) -> String;

    /// Encodes one normalized request onto this protocol's wire shape.
    ///
    /// # Errors
    /// [`ProviderFailure`] when the request cannot be expressed.
    fn encode_request(&self, request: &ProviderRequest) -> Result<Value, ProviderFailure>;

    /// Renders one scripted completion onto this protocol's response shape
    /// (the fixture provider side of the exchange).
    ///
    /// # Errors
    /// [`ProviderFailure`] when the completion cannot be expressed.
    fn encode_response(
        &self,
        completion: &ProviderCompletionDraft,
        request: &ProviderRequest,
    ) -> Result<Value, ProviderFailure>;

    /// Decodes one wire response payload back onto the normalized form.
    /// Structural legality (known finish token, role shape, call ids, field
    /// duplication) is enforced here; contract legality (declared tools,
    /// ceilings, sizes) is the adapter layer's validation.
    ///
    /// # Errors
    /// [`ProviderFailure`] when the payload is not a legal response.
    fn decode_response(
        &self,
        raw: &Value,
        request: &ProviderRequest,
    ) -> Result<ProviderResponse, ProviderFailure>;
}

// ---------------------------------------------------------------------------
// OpenAI-style protocol fixture
// ---------------------------------------------------------------------------

/// OpenAI-style offline protocol fixture: a flat `messages` array with
/// `role`/`content` fields, assistant `tool_calls`, `role: "tool"` results
/// and a `choices[].finish_reason` response. Local fixture only — it never
/// contacts any service and makes no API compatibility claim.
#[derive(Debug, Default, Clone, Copy)]
pub struct OpenAiStyleProtocolAdapter;

impl OpenAiStyleProtocolAdapter {
    const FINISH: [(&'static str, ProviderFinish); 4] = [
        ("stop", ProviderFinish::Stop),
        ("tool_calls", ProviderFinish::ToolUse),
        ("length", ProviderFinish::Truncated),
        ("content_filter", ProviderFinish::Rejected),
    ];

    fn finish_token(finish: ProviderFinish) -> &'static str {
        Self::FINISH
            .iter()
            .find(|(_, value)| *value == finish)
            .map_or("stop", |(token, _)| *token)
    }

    fn encode_message(message: &ProviderMessage) -> Value {
        match message {
            ProviderMessage::System { text } => json!({"role": "system", "content": text}),
            ProviderMessage::User { text } => json!({"role": "user", "content": text}),
            ProviderMessage::Assistant { text } => json!({"role": "assistant", "content": text}),
            ProviderMessage::ToolCall {
                call_id,
                tool,
                arguments,
            } => json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": call_id,
                    "type": "function",
                    "function": {"name": tool, "arguments": arguments},
                }],
            }),
            ProviderMessage::ToolResult { call_id, text } => {
                json!({"role": "tool", "tool_call_id": call_id, "content": text})
            }
        }
    }
}

impl ModelProtocolAdapter for OpenAiStyleProtocolAdapter {
    fn name(&self) -> &'static str {
        "openai-style-fixture"
    }

    fn implementation_digest(&self) -> String {
        protocol_implementation_digest(self.name())
    }

    fn encode_request(&self, request: &ProviderRequest) -> Result<Value, ProviderFailure> {
        let messages: Vec<Value> = request.messages.iter().map(Self::encode_message).collect();
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "digest": tool.declaration_digest,
                        "parameters": tool.parameter_schema,
                    },
                })
            })
            .collect();
        Ok(json!({
            "model": request.identity.model_id,
            "messages": messages,
            "tools": tools,
            "max_response_tokens": request.params.max_response_bytes,
        }))
    }

    fn encode_response(
        &self,
        completion: &ProviderCompletionDraft,
        _request: &ProviderRequest,
    ) -> Result<Value, ProviderFailure> {
        let message = match completion.finish {
            ProviderFinish::ToolUse => {
                let calls: Vec<Value> = completion
                    .tool_calls
                    .iter()
                    .map(|call| {
                        json!({
                            "id": call.call_id,
                            "type": "function",
                            "function": {"name": call.tool, "arguments": call.arguments},
                        })
                    })
                    .collect();
                json!({"role": "assistant", "content": null, "tool_calls": calls})
            }
            _ => json!({"role": "assistant", "content": completion.content}),
        };
        Ok(json!({
            "choices": [{
                "message": message,
                "finish_reason": Self::finish_token(completion.finish),
            }],
        }))
    }

    fn decode_response(
        &self,
        raw: &Value,
        request: &ProviderRequest,
    ) -> Result<ProviderResponse, ProviderFailure> {
        let object = raw.as_object().ok_or(ProviderFailure::IllegalResponse)?;
        let choices = exactly_once(object, "choices")?
            .and_then(Value::as_array)
            .ok_or(ProviderFailure::IllegalResponse)?;
        if choices.len() != 1 {
            // Exactly one choice is expressible; anything else is refused
            // instead of silently taking the first.
            return Err(ProviderFailure::UnsupportedMultiTool);
        }
        let choice = &choices[0];
        let finish_token = choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .ok_or(ProviderFailure::IllegalResponse)?;
        let finish = Self::FINISH
            .iter()
            .find(|(token, _)| *token == finish_token)
            .map(|(_, finish)| *finish)
            .ok_or(ProviderFailure::IllegalResponse)?;
        let message = choice
            .get("message")
            .and_then(Value::as_object)
            .ok_or(ProviderFailure::IllegalResponse)?;
        let content = match message.get("content") {
            Some(Value::Null) => None,
            Some(Value::String(text)) => Some(text.clone()),
            _ => None,
        };
        let mut tool_calls = Vec::new();
        if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
            for call in calls {
                let function = call
                    .get("function")
                    .and_then(Value::as_object)
                    .ok_or(ProviderFailure::IllegalToolCall)?;
                let call_id = required_text(call.get("id"))?;
                let tool = required_text(function.get("name"))?;
                let arguments = match function.get("arguments") {
                    Some(Value::Null) => String::new(),
                    Some(Value::String(text)) => text.clone(),
                    _ => return Err(ProviderFailure::IllegalToolCall),
                };
                tool_calls.push(ProviderToolCall {
                    call_id,
                    tool,
                    arguments,
                });
            }
        }
        Ok(ProviderResponse {
            finish,
            content,
            output_bytes: 0,
            tool_calls,
            identity: request.identity.clone(),
        })
    }
}

fn required_text(value: Option<&Value>) -> Result<String, ProviderFailure> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Ok(text.clone()),
        _ => Err(ProviderFailure::IllegalToolCall),
    }
}

fn exactly_once<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a Value>, ProviderFailure> {
    // serde_json objects cannot hold duplicate keys, so a duplicated field
    // can only arrive as an explicitly doubled wrapper. The fixture protocol
    // forms mark duplicates with a `<key>__duplicate` twin; its presence is
    // a decode rejection.
    let duplicate = format!("{key}__duplicate");
    if object.contains_key(&duplicate) {
        return Err(ProviderFailure::IllegalResponse);
    }
    Ok(object.get(key))
}

// ---------------------------------------------------------------------------
// Anthropic-style protocol fixture
// ---------------------------------------------------------------------------

/// Anthropic-style offline protocol fixture: a top-level `system` field,
/// `messages` with typed `content` blocks (`text`, `tool_use`, `tool_result`
/// inside the next user turn) and a `stop_reason` response. Local fixture
/// only — it never contacts any service and makes no API compatibility claim.
#[derive(Debug, Default, Clone, Copy)]
pub struct AnthropicStyleProtocolAdapter;

impl AnthropicStyleProtocolAdapter {
    const FINISH: [(&'static str, ProviderFinish); 4] = [
        ("end_turn", ProviderFinish::Stop),
        ("tool_use", ProviderFinish::ToolUse),
        ("max_tokens", ProviderFinish::Truncated),
        ("refusal", ProviderFinish::Rejected),
    ];

    fn finish_token(finish: ProviderFinish) -> &'static str {
        Self::FINISH
            .iter()
            .find(|(_, value)| *value == finish)
            .map_or("end_turn", |(token, _)| *token)
    }
}

impl ModelProtocolAdapter for AnthropicStyleProtocolAdapter {
    fn name(&self) -> &'static str {
        "anthropic-style-fixture"
    }

    fn implementation_digest(&self) -> String {
        protocol_implementation_digest(self.name())
    }

    fn encode_request(&self, request: &ProviderRequest) -> Result<Value, ProviderFailure> {
        let mut system = String::new();
        let mut messages: Vec<Value> = Vec::new();
        for message in &request.messages {
            match message {
                ProviderMessage::System { text } => {
                    if !system.is_empty() {
                        return Err(ProviderFailure::BadRequest);
                    }
                    system = text.clone();
                }
                ProviderMessage::User { text } => messages.push(json!({
                    "role": "user",
                    "content": [{"type": "text", "text": text}],
                })),
                ProviderMessage::Assistant { text } => messages.push(json!({
                    "role": "assistant",
                    "content": [{"type": "text", "text": text}],
                })),
                ProviderMessage::ToolCall {
                    call_id,
                    tool,
                    arguments,
                } => {
                    // The tool call attaches to the last assistant message,
                    // mirroring the block protocol shape. The structured call
                    // is itself the assistant turn in the unified vocabulary
                    // (Round25 goal §七 — nothing synthesized upstream), so
                    // when no assistant message is open the encoder
                    // materializes it here instead of refusing.
                    if !messages.last().is_some_and(|message| {
                        message.get("role").and_then(Value::as_str) == Some("assistant")
                    }) {
                        messages.push(json!({
                            "role": "assistant",
                            "content": [],
                        }));
                    }
                    let entry = messages
                        .last_mut()
                        .filter(|message| {
                            message.get("role").and_then(Value::as_str) == Some("assistant")
                        })
                        .ok_or(ProviderFailure::BadRequest)?;
                    let content = entry
                        .get_mut("content")
                        .and_then(Value::as_array_mut)
                        .ok_or(ProviderFailure::BadRequest)?;
                    content.push(json!({
                        "type": "tool_use",
                        "id": call_id,
                        "name": tool,
                        "input": arguments,
                    }));
                }
                ProviderMessage::ToolResult { call_id, text } => {
                    // A tool result rides in the following user turn.
                    messages.push(json!({
                        "role": "user",
                        "content": [{"type": "tool_result", "tool_use_id": call_id, "content": text}],
                    }));
                }
            }
        }
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "declaration_digest": tool.declaration_digest,
                    "input_schema": tool.parameter_schema,
                })
            })
            .collect();
        Ok(json!({
            "model": request.identity.model_id,
            "system": system,
            "messages": messages,
            "tools": tools,
            "max_response_tokens": request.params.max_response_bytes,
        }))
    }

    fn encode_response(
        &self,
        completion: &ProviderCompletionDraft,
        _request: &ProviderRequest,
    ) -> Result<Value, ProviderFailure> {
        let mut content: Vec<Value> = Vec::new();
        if let Some(text) = &completion.content {
            content.push(json!({"type": "text", "text": text}));
        }
        for call in &completion.tool_calls {
            content.push(json!({
                "type": "tool_use",
                "id": call.call_id,
                "name": call.tool,
                "input": call.arguments,
            }));
        }
        Ok(json!({
            "content": content,
            "stop_reason": Self::finish_token(completion.finish),
        }))
    }

    fn decode_response(
        &self,
        raw: &Value,
        request: &ProviderRequest,
    ) -> Result<ProviderResponse, ProviderFailure> {
        let object = raw.as_object().ok_or(ProviderFailure::IllegalResponse)?;
        let stop_token = exactly_once(object, "stop_reason")?
            .and_then(Value::as_str)
            .ok_or(ProviderFailure::IllegalResponse)?;
        let finish = Self::FINISH
            .iter()
            .find(|(token, _)| *token == stop_token)
            .map(|(_, finish)| *finish)
            .ok_or(ProviderFailure::IllegalResponse)?;
        let blocks = exactly_once(object, "content")?
            .and_then(Value::as_array)
            .ok_or(ProviderFailure::IllegalResponse)?;
        let mut content: Option<String> = None;
        let mut tool_calls = Vec::new();
        for block in blocks {
            let block_type = block.get("type").and_then(Value::as_str);
            match block_type {
                Some("text") => {
                    let text = block
                        .get("text")
                        .and_then(Value::as_str)
                        .ok_or(ProviderFailure::IllegalResponse)?;
                    if content.is_some() {
                        return Err(ProviderFailure::IllegalResponse);
                    }
                    content = Some(text.to_owned());
                }
                Some("tool_use") => {
                    let call_id = required_text(block.get("id"))?;
                    let tool = required_text(block.get("name"))?;
                    let arguments = match block.get("input") {
                        Some(Value::String(text)) => text.clone(),
                        Some(Value::Null) => String::new(),
                        _ => return Err(ProviderFailure::IllegalToolCall),
                    };
                    tool_calls.push(ProviderToolCall {
                        call_id,
                        tool,
                        arguments,
                    });
                }
                _ => return Err(ProviderFailure::IllegalResponse),
            }
        }
        Ok(ProviderResponse {
            finish,
            content,
            output_bytes: 0,
            tool_calls,
            identity: request.identity.clone(),
        })
    }
}

// ---------------------------------------------------------------------------
// Scripted protocol fixture transport
// ---------------------------------------------------------------------------

/// Deterministic offline protocol fixture transport. It is a real
/// [`ProviderTransport`]: every exchange runs the selected protocol adapter's
/// encode → wire → decode path inside the transport boundary, so protocol
/// fixtures always cross the actual provider adapter and the runtime. It
/// never contacts any external service and never claims one.
pub struct ScriptedProtocolTransport {
    identity: ProviderIdentity,
    capabilities: ProviderCapabilities,
    protocol: Arc<dyn ModelProtocolAdapter>,
    turns: Mutex<Vec<WireTurn>>,
    /// Repeats the last turn after the script is exhausted instead of
    /// failing. Used for idempotent final answers in replay-adjacent tests.
    repeat_last: bool,
    /// The declared transport implementation pin: the scripted family plus
    /// the exact digest of the protocol implementation, the script content,
    /// the repetition policy and the declared capabilities. Registration
    /// records this token, so a same-identity different-script transport is
    /// a refused implementation swap, never a silent re-pointing.
    implementation_pin: String,
    exchanges: Mutex<Vec<ProviderExchange>>,
}

impl std::fmt::Debug for ScriptedProtocolTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScriptedProtocolTransport")
            .field("identity", &self.identity)
            .field("protocol", &self.protocol.name())
            .field("pending_turns", &self.turns.lock().map(|turns| turns.len()))
            .finish()
    }
}

impl ScriptedProtocolTransport {
    /// Builds a scripted transport over one protocol adapter.
    #[must_use]
    pub fn new(
        identity: ProviderIdentity,
        protocol: Arc<dyn ModelProtocolAdapter>,
        turns: Vec<WireTurn>,
    ) -> Self {
        let mut transport = Self {
            identity,
            capabilities: ProviderCapabilities::default(),
            protocol,
            turns: Mutex::new(turns),
            repeat_last: false,
            implementation_pin: String::new(),
            exchanges: Mutex::new(Vec::new()),
        };
        transport.implementation_pin = transport.compute_implementation_pin();
        transport
    }

    /// Repeats the final scripted turn after the script is exhausted.
    #[must_use]
    pub fn with_repeat_last(mut self) -> Self {
        self.repeat_last = true;
        self.implementation_pin = self.compute_implementation_pin();
        self
    }

    /// Overrides the declared capabilities (tightening only, like the
    /// round20 fixture).
    #[must_use]
    pub fn with_capabilities(mut self, capabilities: ProviderCapabilities) -> Self {
        self.capabilities = capabilities;
        self.implementation_pin = self.compute_implementation_pin();
        self
    }

    /// The exact script digest participating in the declared implementation
    /// pin: protocol implementation, script content, repetition policy and
    /// declared capabilities.
    #[must_use]
    pub fn script_digest(&self) -> String {
        adapter_digest(&json!({
            "protocol": self.protocol.implementation_digest(),
            "repeat_last": self.repeat_last,
            "capabilities": self.capabilities.capability_digest(),
            "turns": {
                "pending": self
                    .turns
                    .lock()
                    .map(|turns| turns.iter().map(WireTurn::identity_json).collect::<Vec<_>>())
                    .unwrap_or_default(),
            },
        }))
    }

    fn compute_implementation_pin(&self) -> String {
        format!("scripted-protocol-transport+{}", self.script_digest())
    }

    /// The observed exchanges, in order.
    #[must_use]
    pub fn exchanges(&self) -> Vec<ProviderExchange> {
        self.exchanges
            .lock()
            .map(|log| log.clone())
            .unwrap_or_default()
    }

    fn take_turn(&self) -> Result<WireTurn, ProviderFailure> {
        let mut turns = self.turns.lock().map_err(|_| ProviderFailure::Unknown)?;
        if turns.is_empty() {
            // Script exhausted and repetition disabled: the provider has
            // nothing left, which is an honest availability refusal.
            return Err(ProviderFailure::Unavailable);
        }
        if turns.len() == 1 && self.repeat_last {
            return Ok(turns[0].clone());
        }
        Ok(turns.remove(0))
    }
}

impl ProviderTransport for ScriptedProtocolTransport {
    fn identity(&self) -> &ProviderIdentity {
        &self.identity
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        &self.capabilities
    }

    fn implementation(&self) -> &str {
        &self.implementation_pin
    }

    fn protocol_name(&self) -> Option<&str> {
        Some(self.protocol.name())
    }

    fn exchange_evidence(&self) -> Vec<Value> {
        self.exchanges()
            .into_iter()
            .map(|exchange| {
                json!({
                    "protocol": exchange.protocol,
                    "wire_request_digest": exchange.wire_request_digest,
                    "wire_request": exchange.wire_request,
                    "wire_response_digest": exchange.wire_response_digest,
                    "wire_response": exchange.wire_response,
                    "outcome": exchange.outcome,
                    "output_bytes": exchange.output_bytes,
                    "wire_request_bytes": exchange.wire_request_bytes,
                    "wire_response_bytes": exchange.wire_response_bytes,
                })
            })
            .collect()
    }

    fn execute(&self, request: &ProviderRequest) -> Result<ProviderResponse, ProviderFailure> {
        // The same boundary checks as the round20 fixture: identity
        // agreement, credential policy and declared request ceilings.
        if request.identity != self.identity {
            return Err(ProviderFailure::BadRequest);
        }
        if request.credential.is_present() && request.credential.material() != "fixture-credential"
        {
            return Err(ProviderFailure::Unauthorized);
        }
        if request.request_bytes() > self.capabilities.max_request_bytes {
            return Err(ProviderFailure::OverLimit { field: "request" });
        }
        if !request.message_order_errors().is_empty() {
            return Err(ProviderFailure::BadRequest);
        }
        let protocol_name = self.protocol.name();
        let wire_request = self.protocol.encode_request(request)?;
        let wire_request_digest = adapter_digest(&wire_request);
        let turn = self.take_turn()?;
        match turn {
            WireTurn::Fail(failure) => {
                self.record(
                    protocol_name,
                    wire_request_digest,
                    wire_request.clone(),
                    None,
                    None,
                    failure.code(),
                    None,
                );
                Err(failure)
            }
            WireTurn::Complete(draft) => {
                let raw = self.protocol.encode_response(&draft, request)?;
                let raw_digest = adapter_digest(&raw);
                match self.protocol.decode_response(&raw, request) {
                    Ok(mut response) => {
                        response.output_bytes = response.actual_output_bytes();
                        if response.output_bytes > self.capabilities.max_response_bytes {
                            let failure = ProviderFailure::OverLimit { field: "response" };
                            self.record(
                                protocol_name,
                                wire_request_digest,
                                wire_request.clone(),
                                Some(raw_digest),
                                Some(raw),
                                failure.code(),
                                None,
                            );
                            Err(failure)
                        } else {
                            let outcome = format!("ok:{}", response.finish.as_str());
                            self.record(
                                protocol_name,
                                wire_request_digest,
                                wire_request.clone(),
                                Some(raw_digest),
                                Some(raw),
                                outcome.as_str(),
                                Some(response.output_bytes),
                            );
                            Ok(response)
                        }
                    }
                    Err(failure) => {
                        self.record(
                            protocol_name,
                            wire_request_digest,
                            wire_request.clone(),
                            Some(raw_digest),
                            Some(raw),
                            failure.code(),
                            None,
                        );
                        Err(failure)
                    }
                }
            }
            WireTurn::Raw(raw) => {
                let raw_digest = adapter_digest(&raw);
                match self.protocol.decode_response(&raw, request) {
                    Ok(mut response) => {
                        response.output_bytes = response.actual_output_bytes();
                        let outcome = format!("ok:{}", response.finish.as_str());
                        self.record(
                            protocol_name,
                            wire_request_digest,
                            wire_request.clone(),
                            Some(raw_digest),
                            Some(raw),
                            outcome.as_str(),
                            Some(response.output_bytes),
                        );
                        Ok(response)
                    }
                    Err(failure) => {
                        self.record(
                            protocol_name,
                            wire_request_digest,
                            wire_request.clone(),
                            Some(raw_digest),
                            Some(raw),
                            failure.code(),
                            None,
                        );
                        Err(failure)
                    }
                }
            }
        }
    }
}

impl ScriptedProtocolTransport {
    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        protocol: &str,
        wire_request_digest: String,
        wire_request: Value,
        wire_response_digest: Option<String>,
        wire_response: Option<Value>,
        outcome: &str,
        output_bytes: Option<usize>,
    ) {
        let wire_request_bytes = wire_request.to_string().len();
        let wire_response_bytes = wire_response.as_ref().map(|raw| raw.to_string().len());
        if let Ok(mut log) = self.exchanges.lock() {
            log.push(ProviderExchange {
                protocol: protocol.to_owned(),
                wire_request_digest,
                wire_request,
                wire_response_digest,
                wire_response,
                outcome: outcome.to_owned(),
                output_bytes,
                wire_request_bytes,
                wire_response_bytes,
            });
        }
    }
}

// ---------------------------------------------------------------------------
// ProviderTransportModelAdapter
// ---------------------------------------------------------------------------

/// One declared tool visible to the provider model. Declarations are built
/// from verified [`ToolDefinition`]s; the provider never invents tools.
#[derive(Debug, Clone)]
pub struct ProviderToolBinding {
    /// The verified tool definition (name, parameter schema, return schema).
    pub definition: Arc<ToolDefinition>,
}

impl ProviderToolBinding {
    /// The tool name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.definition.tool_id
    }

    /// The declaration digest shown to the provider.
    #[must_use]
    pub fn declaration_digest(&self) -> String {
        adapter_digest(&self.definition.canonical_json())
    }

    /// The actual verified parameter schema of this tool, rendered from the
    /// registered definition. This — not only the name and digest — is what
    /// the wire declaration carries.
    #[must_use]
    pub fn parameter_schema(&self) -> Value {
        json!({
            "params": self
                .definition
                .params
                .iter()
                .map(|param| json!({
                    "name": param.name,
                    "type": param.value_type.as_str(),
                    "required": param.required,
                    "max_bytes": param.max_bytes,
                }))
                .collect::<Vec<_>>(),
        })
    }

    /// Strict JSON Schema rendering of the declared parameters (Round25
    /// goal §七): an object schema, per-parameter JSON types matching the
    /// internal `ParamType` vocabulary exactly (`string`/`boolean`/
    /// `integer`/array-of-string), the declared required names, and
    /// `additionalProperties: false` so an undeclared parameter is refused
    /// by the schema itself, not only by the runtime. This — not the
    /// internal segment schema — is what a real provider declares to its
    /// model. Byte caps (`max_bytes`) are UTF-8-byte bounds and remain
    /// locally enforced; JSON Schema `maxLength` counts code points, so it
    /// is a bound hint here, never a loosening of the local check.
    #[must_use]
    pub fn json_schema(&self) -> Value {
        let mut properties = Map::new();
        let mut required = Vec::new();
        for param in &self.definition.params {
            let schema = match param.value_type {
                ParamType::String => json!({
                    "type": "string",
                    "minLength": 1,
                    "maxLength": param.max_bytes,
                }),
                ParamType::Bool => json!({"type": "boolean"}),
                ParamType::Int64 => json!({"type": "integer"}),
                ParamType::List => json!({
                    "type": "array",
                    "items": {"type": "string", "minLength": 1},
                    "minItems": 1,
                }),
            };
            properties.insert(param.name.clone(), schema);
            if param.required {
                required.push(json!(param.name));
            }
        }
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    }
}

/// The declared message role a user-declared memory snapshot assembles under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderMemoryRole {
    /// The declared entries fold into the (first) system instruction.
    System,
    /// The declared entries ride as one user turn after the task turn.
    User,
}

impl ProviderMemoryRole {
    /// Stable token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
        }
    }
}

/// A user-declared memory snapshot binding: an admitted AFMEM1 snapshot
/// (the Round15/16 sealed facility) plus the exact keys the user declares
/// into the assembly, in the declared order, under the declared message
/// role. Only the declared keys of the declared snapshot ever enter a
/// request — undeclared snapshot entries and undeclared session memory can
/// never reach the wire. The full snapshot identity, the declared keys and
/// the role participate in the adapter config digest, so a changed snapshot
/// or selection is a new adapter identity.
#[derive(Debug, Clone)]
pub struct ProviderMemorySnapshotBinding {
    /// The admitted AFMEM1 snapshot document (validated at construction).
    pub snapshot: crate::context_compose::MemorySnapshot,
    /// The declared keys, in the user's declared assembly order. Every key
    /// must exist in the snapshot; duplicates are refused.
    pub declared_keys: Vec<String>,
    /// The declared message role.
    pub role: ProviderMemoryRole,
}

impl ProviderMemorySnapshotBinding {
    /// Maximum rendered bytes of the declared section in one request.
    pub const MAX_SECTION_BYTES: usize = 16 * 1024;

    /// Admits an AFMEM1 snapshot document and validates the declared
    /// selection against it.
    ///
    /// # Errors
    /// [`CompositionError`] when the document is not an admissible AFMEM1
    /// snapshot, a declared key is missing from the snapshot or duplicated,
    /// the selection is empty, or the rendered section exceeds the bound.
    pub fn new(
        document: &str,
        declared_keys: Vec<String>,
        role: ProviderMemoryRole,
        expected_scope: Option<&str>,
    ) -> Result<Self, CompositionError> {
        let snapshot = crate::context_compose::admit_snapshot(document, expected_scope)?;
        if declared_keys.is_empty() {
            return Err(CompositionError::new(
                "provider_memory_selection_rejected",
                "a declared memory selection must name at least one key",
            ));
        }
        let mut seen = BTreeSet::new();
        for key in &declared_keys {
            if !snapshot.entries.contains_key(key) {
                return Err(CompositionError::new(
                    "provider_memory_selection_rejected",
                    format!("declared key {key:?} is not in the snapshot"),
                ));
            }
            if !seen.insert(key.as_str()) {
                return Err(CompositionError::new(
                    "provider_memory_selection_rejected",
                    format!("declared key {key:?} is duplicated"),
                ));
            }
        }
        let binding = Self {
            snapshot,
            declared_keys,
            role,
        };
        if binding.section_text().len() > Self::MAX_SECTION_BYTES {
            return Err(CompositionError::new(
                "provider_memory_selection_rejected",
                "the declared memory section exceeds the request section bound",
            ));
        }
        Ok(binding)
    }

    /// The exact rendered section: declared entries in declared order as
    /// `key=value` lines. This exact text is what a request may carry.
    #[must_use]
    pub fn section_text(&self) -> String {
        self.declared_keys
            .iter()
            .map(|key| {
                let value = self.snapshot.entries.get(key).map_or("", String::as_str);
                format!("{key}={value}")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The identity/evidence row of this binding.
    #[must_use]
    pub fn evidence(&self) -> Value {
        let identity = self.snapshot.identity();
        json!({
            "snapshot_id": identity.snapshot_id,
            "version": identity.version,
            "scope": identity.scope,
            "identity_digest": identity.identity_digest,
            "declared_keys": self.declared_keys,
            "role": self.role.as_str(),
            "undeclared_entry_count": self.snapshot.entries.len() - self.declared_keys.len(),
        })
    }
}

/// Configuration of one provider-driven model adapter. Every field is
/// caller-declared configuration that participates in the implementation
/// digest, so a config change is a new adapter identity.
#[derive(Debug, Clone)]
pub struct ProviderModelConfig {
    /// System instruction of the conversation.
    pub system_prompt: String,
    /// Optional user-declared prompt template. When present, the user turn is
    /// assembled from the declared template and context fields (the existing
    /// Round15/16 native assembly), so the provider consumes the declared
    /// information sources instead of a bare task string. Placeholders bind
    /// `task` and `observation`.
    pub prompt_template: Option<String>,
    /// The fields the declared prompt may bind. Empty with a template absent
    /// keeps the historical bare-task turn.
    pub context_fields: Vec<String>,
    /// Credential reference attached to every request. Only an opaque
    /// caller-held handle; never credential material.
    pub credential: CredentialReference,
    /// Optional response ceiling tighter than the transport's declaration.
    /// A value above the transport's declared ceiling is rejected at bind
    /// time: configuration tightens a transport, never widens it.
    pub max_response_bytes: Option<usize>,
    /// Optional declared provider execution window.
    pub timeout_ms: Option<u64>,
    /// Whether the caller asks for cooperative cancellation support.
    pub cancellable: bool,
    /// Tool calls permitted in this configuration. Undeclared tools are
    /// refused in responses.
    pub tools: Vec<ProviderToolBinding>,
    /// Optional user-declared memory snapshot binding. When present, the
    /// declared keys of the admitted AFMEM1 snapshot enter the assembly in
    /// the declared order under the declared role; nothing else from the
    /// snapshot — and no other session memory — ever reaches a request.
    pub memory_snapshot: Option<ProviderMemorySnapshotBinding>,
}

impl ProviderModelConfig {
    /// The stable config digest participating in the adapter identity.
    #[must_use]
    pub fn config_digest(&self) -> String {
        adapter_digest(&json!({
            "system_prompt": self.system_prompt,
            "prompt_template": self.prompt_template,
            "context_fields": self.context_fields,
            "memory_snapshot": self.memory_snapshot.as_ref().map(ProviderMemorySnapshotBinding::evidence),
            "credential": self.credential.evidence(),
            "max_response_bytes": self.max_response_bytes,
            "timeout_ms": self.timeout_ms,
            "cancellable": self.cancellable,
            "tools": self
                .tools
                .iter()
                .map(|tool| json!({
                    "name": tool.name(),
                    "declaration_digest": tool.declaration_digest(),
                    "parameter_schema": tool.parameter_schema(),
                }))
                .collect::<Vec<_>>(),
        }))
    }
}

/// One proven tool observation completion: either the exact model attempt whose
/// structured call was answered by the exact completed tool attempt, or a
/// declared direct-dataflow tool completion with no model origin. Built from
/// the runtime's bound [`crate::invocation::ToolOriginProof`] when present plus
/// the successful tool reply, so an observation may only reach a provider
/// conversation when its producing chain is actually proven. Worker evidence
/// only — never a journal event and never an authorization credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservationProvenance {
    /// Run shared by producer and consumer.
    pub run_id: String,
    /// Model component whose conversation consumed the call. Empty only for a
    /// declared direct-dataflow Tool with no producing Model occurrence.
    pub model_component: String,
    /// Model occurrence that produced the structured call, or empty for direct dataflow.
    pub model_occurrence: String,
    /// Successful model attempt, or zero for direct dataflow.
    pub model_attempt: u32,
    /// Flattened model node id, or empty for direct dataflow.
    pub model_node_id: String,
    /// Digest of the exact model action, or empty for direct dataflow.
    pub action_digest: String,
    /// Consuming tool occurrence.
    pub tool_occurrence: String,
    /// Consuming tool node.
    pub tool_node_id: String,
    /// Consuming tool attempt.
    pub tool_attempt: u32,
    /// Digest of the observation payload as it reaches the model context.
    pub observation_digest: String,
}

impl ObservationProvenance {
    /// The stable per-completion key, unique per Run and consuming tool attempt.
    #[must_use]
    pub fn proof_key(&self) -> String {
        crate::adapter::invocation_key(&[
            self.run_id.as_str(),
            self.tool_occurrence.as_str(),
            self.tool_node_id.as_str(),
            &self.tool_attempt.to_string(),
        ])
    }
}

/// Shared sink of proven observation completions. The runtime attaches the
/// same log to the executing handler and to the provider model adapters, so
/// only actually completed, origin-proven tool results can be consumed.
pub type ObservationProvenanceLog = std::sync::Arc<std::sync::Mutex<Vec<ObservationProvenance>>>;

/// Conversation state of one run-scoped provider conversation. The ledger
/// binds every produced tool call to its invocation identity so the answer
/// round can reference the original call id; an unanswered call can never be
/// silently dropped. `history` keeps the committed multi-turn messages so a
/// later round replays the authorized prior exchanges instead of only the
/// last call. `generation` gives the commit phase an optimistic conflict
/// check without holding the shared map across transport execution.
#[derive(Debug, Default, Clone)]
struct ConversationState {
    /// The open structured call awaiting its observation, with the exact
    /// action envelope this conversation emitted for it.
    open_call: Option<OpenToolCall>,
    /// Call ids already answered in this conversation.
    answered: BTreeSet<String>,
    /// Committed messages of the authorized prior exchanges of this chain.
    history: Vec<ProviderMessage>,
    /// Completed model rounds of this conversation.
    rounds: u32,
    /// Optimistic concurrency generation, advanced by every commit.
    generation: u64,
    /// Cumulative normalized request bytes of committed rounds.
    committed_request_bytes: usize,
    /// Proof keys of observation completions already consumed here. A past
    /// result can never be consumed a second time by the same conversation.
    consumed_proofs: BTreeSet<String>,
    /// The run scope this conversation belongs to (empty for unscoped calls).
    scope: String,
}

/// The open structured call plus the exact identity of the chain that
/// produced it. The envelope digest is the provenance join to the consuming
/// tool attempt; the call id itself is correlation, never authorization.
/// The model occurrence and attempt (Round25 goal §八) bind the open call to
/// the chain whose completion may lawfully answer it: a completed-but-
/// unconsumed record of an older chain can never be joined by a successor
/// chain, however byte-identical its action and observation are.
#[derive(Debug, Clone)]
struct OpenToolCall {
    call: ProviderToolCall,
    action_envelope: String,
    /// The model occurrence whose response emitted this call.
    model_occurrence: String,
    /// That model attempt's reducer ordinal.
    model_attempt: u32,
}

/// The generic [`crate::adapter::ModelAdapter`] over one registered provider
/// transport. This is the adapter-layer replacement path: a new provider
/// reaches real harness execution by registration and binding only, with no
/// core handler dispatch change and no per-provider dispatch branch.
pub struct ProviderTransportModelAdapter {
    identity: AdapterIdentity,
    binding: ProviderTransportBinding,
    protocol: Arc<dyn ModelProtocolAdapter>,
    config: ProviderModelConfig,
    conversations: Mutex<BTreeMap<String, ConversationState>>,
    /// In-flight transaction occupancy: conversation keys currently checked
    /// out of the map by an active transaction (its conversation state lives
    /// outside the map while its transport call runs). A missing entry here
    /// never reads as a new session, and an executing conversation keeps
    /// counting against the capacity. Every entry carries its conversation
    /// scope for the resource metering.
    in_flight: Mutex<BTreeMap<String, String>>,
    /// Conversation scopes that reached a terminal release. A released scope
    /// is never recreated by a late caller and never resurrected by a failed
    /// or committing in-flight transaction.
    released_scopes: Mutex<BTreeSet<String>>,
    /// Shared sink of proven observation completions. Attached by the agent
    /// runtime; without it, a scoped conversation can never prove an
    /// observation's origin and refuses the continuation instead.
    observation_evidence: Option<ObservationProvenanceLog>,
}

/// Occupancy guard of one in-flight conversation transaction. The key leaves
/// the in-flight set on every exit path — return, refusal or panic unwind —
/// so an abandoned transaction can never leak a permanent refusal.
struct InFlightGuard<'a> {
    in_flight: &'a Mutex<BTreeMap<String, String>>,
    key: String,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut in_flight) = self.in_flight.lock() {
            in_flight.remove(&self.key);
        }
    }
}

impl std::fmt::Debug for ProviderTransportModelAdapter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderTransportModelAdapter")
            .field("identity", &self.identity)
            .field("provider", &self.binding.identity().provider_id)
            .field("model", &self.binding.identity().model_id)
            .field("protocol", &self.protocol.name())
            .finish()
    }
}

impl ProviderTransportModelAdapter {
    /// Binds one admitted provider transport binding onto a model adapter.
    ///
    /// # Errors
    /// [`CompositionError`] when the ids are empty or the transport cannot
    /// serve structured tool calls while tools are declared.
    pub fn new(
        binding: ProviderTransportBinding,
        protocol: Arc<dyn ModelProtocolAdapter>,
        adapter_id: &str,
        version: &str,
        config: ProviderModelConfig,
    ) -> Result<Self, CompositionError> {
        if adapter_id.trim().is_empty() || version.trim().is_empty() {
            return Err(CompositionError::new(
                "adapter_identity_rejected",
                "provider model adapter needs a non-empty id and version",
            ));
        }
        if !config.tools.is_empty() && !binding.transport().capabilities().structured_tool_calls {
            return Err(CompositionError::new(
                "provider_capability_mismatch",
                format!(
                    "provider {} model {} does not declare structured tool calls",
                    binding.identity().provider_id,
                    binding.identity().model_id,
                ),
            ));
        }
        // The registered protocol and the protocol this binding would execute
        // must be the same protocol implementation. A mismatched pairing is
        // refused at bind time, never silently encoded/decoded across two
        // different protocol shapes.
        if let Some(transport_protocol) = binding.transport().protocol_name() {
            if transport_protocol != protocol.name() {
                return Err(CompositionError::new(
                    "provider_protocol_mismatch",
                    format!(
                        "transport of {}/{} executes protocol {transport_protocol}, not {}",
                        binding.identity().provider_id,
                        binding.identity().model_id,
                        protocol.name(),
                    ),
                ));
            }
        }
        // Configuration tightens a transport, never widens it: a declared
        // response ceiling above the transport's own declaration is refused.
        if let Some(ceiling) = config.max_response_bytes {
            if ceiling > binding.transport().capabilities().max_response_bytes {
                return Err(CompositionError::new(
                    "provider_capability_mismatch",
                    format!(
                        "configured response ceiling {ceiling} exceeds the declared transport \
                         ceiling {}",
                        binding.transport().capabilities().max_response_bytes,
                    ),
                ));
            }
        }
        let identity_provider = binding.identity();
        let implementation = adapter_digest(&json!({
            "contract": PROVIDER_REQUEST_CONTRACT,
            "transport_implementation": binding.registration.implementation,
            "transport_capability_digest": binding.registration.capability_digest,
            "provider_id": identity_provider.provider_id,
            "model_id": identity_provider.model_id,
            "model_version": identity_provider.model_version,
            "protocol": protocol.name(),
            "protocol_implementation": protocol.implementation_digest(),
            "config": config.config_digest(),
        }));
        let capabilities: Vec<String> = vec![
            "provider-model".to_owned(),
            format!("protocol:{}", protocol.name()),
            format!("provider:{}", identity_provider.provider_id),
            format!("model:{}", identity_provider.model_id),
            format!("model_version:{}", identity_provider.model_version),
        ];
        Ok(Self {
            identity: AdapterIdentity {
                id: adapter_id.to_owned(),
                version: version.to_owned(),
                contract_pin: AdapterIdentity::pin_for(adapter_id, version),
                kind: AdapterKind::Model,
                implementation_digest: implementation,
                capabilities,
            },
            binding,
            protocol,
            config,
            conversations: Mutex::new(BTreeMap::new()),
            in_flight: Mutex::new(BTreeMap::new()),
            released_scopes: Mutex::new(BTreeSet::new()),
            observation_evidence: None,
        })
    }

    /// Attaches the shared proven observation log. The same sink the
    /// executing handler records completions into; without it, a scoped
    /// conversation refuses observation continuations instead of guessing.
    #[must_use]
    pub fn with_observation_evidence(mut self, log: ObservationProvenanceLog) -> Self {
        self.observation_evidence = Some(log);
        self
    }

    /// The attached proven observation log, when present.
    #[must_use]
    pub fn observation_evidence(&self) -> Option<&ObservationProvenanceLog> {
        self.observation_evidence.as_ref()
    }

    /// The admission-time provider binding this adapter executes.
    #[must_use]
    pub fn binding(&self) -> &ProviderTransportBinding {
        &self.binding
    }

    /// The protocol adapter every exchange runs through.
    #[must_use]
    pub fn protocol(&self) -> &Arc<dyn ModelProtocolAdapter> {
        &self.protocol
    }

    /// The conversation scope of one model request: `(run scope, component)`.
    /// Every agent node bound to one business component inside one run shares
    /// that component's provider conversation — including the reactive loop's
    /// successor model nodes, which inherit the chain legally (that
    /// inheritance is what carries round one's tool call into round two's
    /// tool result). A new chain of the same component — a new loop iteration
    /// after a finished chain — is separated by the explicit fresh-turn
    /// ledger reset, and a different run by the run scope. The run scope is
    /// stamped by the handler; an empty scope means an unscoped
    /// direct-adapter call.
    fn conversation_key(request: &ModelRequest) -> String {
        invocation_key(&[request.conversation.as_str(), request.component.as_str()])
    }

    /// The effective declared tools of one turn. A sealed profile can only
    /// tighten the configuration's declaration: a tool outside the profile
    /// catalog is never declared to the provider at all, so the permission
    /// boundary is the declaration itself, not a post-hoc rejection.
    fn effective_tools<'a>(
        &'a self,
        profile_catalog: Option<&[String]>,
    ) -> Vec<&'a ProviderToolBinding> {
        self.config
            .tools
            .iter()
            .filter(|binding| {
                profile_catalog.is_none_or(|catalog| {
                    catalog
                        .iter()
                        .any(|name| name == &binding.definition.tool_id)
                })
            })
            .collect()
    }

    /// Reads the current observation for this request. Legacy non-Followup
    /// direct adapter calls may still supply the raw context, because the open
    /// ToolCall proof below independently validates it. AFINT1 Followups never
    /// use that fallback: their historical envelopes are reference data only.
    fn request_observation(request: &ModelRequest) -> Option<String> {
        if request.current_observation.is_none()
            && crate::structured::followup_task_parts(&request.context).is_none()
        {
            crate::structured::observation_field(&request.context)
        } else {
            request.current_observation.clone()
        }
    }

    /// Assembles the user turn text for this round. With a declared prompt
    /// template the turn is the assembled template binding (Round15/16 native
    /// assembly over `task` and `observation`); without one it stays the bare
    /// task, matching the historical wire shape.
    fn assemble_turn(&self, request: &ModelRequest) -> Result<String, AdapterFault> {
        match &self.config.prompt_template {
            Some(template) => {
                let observation = Self::request_observation(request);
                crate::structured::assemble_model_input(
                    template,
                    &request.task,
                    observation.as_deref(),
                    &self.config.context_fields,
                )
                .map(|assembled| assembled.text)
                .map_err(|_| AdapterFault::BadParameters)
            }
            None => Ok(request.task.clone()),
        }
    }

    /// Resolves the provenance record that proves the incoming observation is
    /// the actual completed result of this conversation's open structured
    /// call. Every dimension must match: the run scope, the consuming model
    /// component, THE EXACT MODEL OCCURRENCE AND ATTEMPT whose response
    /// opened this call (Round25 goal §八 — a completion of any other chain
    /// is not this chain's fact, however byte-identical its action and
    /// observation), the digest of the exact action envelope this
    /// conversation emitted, the digest of the observation payload as it
    /// reached the context, and a completion never consumed before. Exactly
    /// one completion may join: several matching rows are an ambiguity and
    /// refuse — never a latest-wins guess. The call id is correlation only;
    /// the proof is the recorded origin chain.
    fn observation_proof(
        &self,
        request: &ModelRequest,
        open: &OpenToolCall,
        observation: &str,
        state: &ConversationState,
    ) -> Option<ObservationProvenance> {
        let log = self.observation_evidence.as_ref()?;
        let rows = log.lock().ok()?;
        let action_digest = adapter_digest(&json!(open.action_envelope));
        let observation_digest = adapter_digest(&json!(observation));
        let candidates: Vec<ObservationProvenance> = rows
            .iter()
            .filter(|row| {
                row.run_id == request.conversation
                    && row.model_component == request.component
                    && row.model_occurrence == open.model_occurrence
                    && row.model_attempt == open.model_attempt
                    && row.action_digest == action_digest
                    && row.observation_digest == observation_digest
                    && !state.consumed_proofs.contains(&row.proof_key())
            })
            .cloned()
            .collect();
        if candidates.len() != 1 {
            return None;
        }
        candidates.into_iter().next()
    }

    /// Builds the unified conversation for this turn from the real run input:
    /// the retained authorized history, the system prompt, the current task
    /// turn and — when a proven observation is present — the assistant's
    /// recorded tool call answered by the bound observation.
    ///
    /// An observation may only become a Provider ToolResult when its origin
    /// is proven: a completed tool attempt whose recorded origin chain joins
    /// this conversation's open call. Fabricated observations, stale
    /// re-deliveries, already-consumed results and cross-run results are all
    /// refused — never silently accepted.
    fn conversation_for(
        &self,
        request: &ModelRequest,
        state: &mut ConversationState,
        profile_catalog: Option<&[String]>,
    ) -> Result<(Vec<ProviderMessage>, Vec<ProviderMessage>), AdapterFault> {
        let observation = Self::request_observation(request);
        if state.rounds >= Self::MAX_CONVERSATION_ROUNDS {
            return Err(AdapterFault::Capability);
        }
        let mut messages = Vec::new();
        // A user-declared memory snapshot under the system role folds into
        // the (first) system instruction. The section text is exactly the
        // declared keys of the admitted snapshot in declared order — nothing
        // else from the snapshot, and no other session memory, is rendered.
        let system_memory = self
            .config
            .memory_snapshot
            .as_ref()
            .filter(|binding| binding.role == ProviderMemoryRole::System)
            .map(ProviderMemorySnapshotBinding::section_text);
        let system_text = match (&self.config.system_prompt.is_empty(), &system_memory) {
            (false, Some(section)) => {
                format!("{}\n{}", self.config.system_prompt, section)
            }
            (false, None) => self.config.system_prompt.clone(),
            (true, Some(section)) => section.clone(),
            (true, None) => String::new(),
        };
        if !system_text.is_empty() {
            messages.push(ProviderMessage::System { text: system_text });
        }
        messages.extend(state.history.iter().cloned());
        if let Some(observation) = observation {
            let Some(open) = state.open_call.clone() else {
                // An observation arrived with no open call: the conversation
                // cannot be continued lawfully, so the turn is refused
                // instead of inventing a call nobody made.
                return Err(AdapterFault::IllegalResponse);
            };
            let Some(proof) = self.observation_proof(request, &open, &observation, state) else {
                // No proven completion joins this observation to the open
                // call: an unprovable source stays refused. This covers
                // fabricated observations, wrong call ids, stale results,
                // cross-run injections and same-text different-occurrence
                // swaps alike — none of them carry a matching proof.
                return Err(AdapterFault::IllegalResponse);
            };
            let call = open.call;
            state.consumed_proofs.insert(proof.proof_key());
            state.open_call = None;
            // The replayed assistant turn is the recorded tool call itself —
            // no synthetic text is invented around it, so the wire request
            // carries one assistant tool_calls message followed by its tool
            // result, exactly the conversation that lawfully happened
            // (Round25 goal §七: nothing synthesized, nothing dropped).
            let turn = vec![
                ProviderMessage::ToolCall {
                    call_id: call.call_id.clone(),
                    tool: call.tool.clone(),
                    arguments: call.arguments.clone(),
                },
                ProviderMessage::ToolResult {
                    call_id: call.call_id.clone(),
                    text: observation.clone(),
                },
            ];
            state.answered.insert(call.call_id);
            messages.extend(turn.iter().cloned());
            let _ = profile_catalog;
            Ok((messages, turn))
        } else {
            // A fresh conversation turn. A stale open call means the prior
            // chain was abandoned without its tool result, and a finished
            // chain (rounds completed, nothing open) means a new chain of
            // this component is starting. The history resets explicitly so
            // an old chain is never mixed into the new one.
            //
            // The consumed-proof ledger intentionally does NOT reset. Proof
            // keys are unique per completed tool attempt and one completion
            // feeds exactly one committed turn, so a past completion can
            // never lawfully need a second consumption. Keeping the ledger
            // means an earlier chain's completion row can never be revived
            // as "unconsumed" by a later chain of the same component: two
            // independent chains that emit the exact same action envelope
            // and observation cannot alias each other's facts, and a new
            // chain whose own tool attempt never completed cannot consume a
            // stale completion merely because its digest matches.
            if state.open_call.take().is_some() || (state.rounds > 0 && !state.history.is_empty()) {
                state.history.clear();
            }
            let task = self.assemble_turn(request)?;
            let mut turn = Vec::new();
            if let Some(historical) = &request.historical_result {
                // AFINT1 history is explicit reference material, never a
                // current ToolResult and never merged into the current task.
                turn.push(ProviderMessage::User {
                    text: format!(
                        "[confirmed historical result; reference only, not a current observation]\n{historical}"
                    ),
                });
            }
            turn.push(ProviderMessage::User { text: task });
            // A user-declared memory snapshot under the user role rides as one
            // user turn after the task turn — declared keys, declared order,
            // nothing else. The turn joins the committed history so later
            // rounds retain exactly what was authorized.
            if let Some(section) = self
                .config
                .memory_snapshot
                .as_ref()
                .filter(|binding| binding.role == ProviderMemoryRole::User)
                .map(ProviderMemorySnapshotBinding::section_text)
            {
                turn.push(ProviderMessage::User { text: section });
            }
            messages.extend(turn.iter().cloned());
            Ok((messages, turn))
        }
    }
}

/// A strict JSON object read that refuses duplicate keys. `serde_json`'s
/// map silently overwrites duplicates (last-write-wins), which would let a
/// repeated parameter bypass the runtime's duplicate-name refusal — so the
/// well-formed object (already verified by the JSON parser) is additionally
/// scanned key-by-key on its raw text here.
fn parse_strict_json_object(text: &str) -> Result<Vec<(String, Value)>, ProviderFailure> {
    let value: Value = serde_json::from_str(text).map_err(|_| ProviderFailure::IllegalToolCall)?;
    let Value::Object(map) = value else {
        return Err(ProviderFailure::IllegalToolCall);
    };
    if has_duplicate_top_level_keys(text) {
        return Err(ProviderFailure::IllegalToolCall);
    }
    Ok(map.into_iter().collect())
}

/// Whether the raw text of one (already well-formed) top-level JSON object
/// repeats any key. Escapes inside string keys are decoded so `"a"` and
/// `"\u0061"` compare equal.
fn has_duplicate_top_level_keys(text: &str) -> bool {
    fn read_json_string(bytes: &[u8], mut index: usize) -> Option<(String, usize)> {
        // bytes[index] is the opening quote.
        index += 1;
        let mut out = Vec::new();
        while index < bytes.len() {
            match bytes[index] {
                b'"' => {
                    return Some((String::from_utf8_lossy(&out).into_owned(), index + 1));
                }
                b'\\' => {
                    index += 1;
                    let escape = *bytes.get(index)?;
                    index += 1;
                    match escape {
                        b'"' | b'\\' | b'/' => out.push(escape),
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'u' => {
                            let hex = std::str::from_utf8(bytes.get(index..index + 4)?).ok()?;
                            let scalar = u32::from_str_radix(hex, 16).ok()?;
                            index += 4;
                            let ch = char::from_u32(scalar).unwrap_or('\u{FFFD}');
                            out.extend_from_slice(ch.to_string().as_bytes());
                        }
                        other => out.push(other),
                    }
                }
                byte => out.push(byte),
            }
            index += 1;
        }
        None
    }
    fn skip_value(bytes: &[u8], mut index: usize) -> Option<usize> {
        match bytes.get(index)? {
            b'"' => read_json_string(bytes, index).map(|(_, next)| next),
            open @ (b'{' | b'[') => {
                let close = if *open == b'{' { b'}' } else { b']' };
                let mut depth = 0usize;
                while index < bytes.len() {
                    match bytes[index] {
                        b'"' => {
                            index = read_json_string(bytes, index)?.1;
                            continue;
                        }
                        byte if byte == *open => depth += 1,
                        byte if byte == close => {
                            depth -= 1;
                            if depth == 0 {
                                return Some(index + 1);
                            }
                        }
                        _ => {}
                    }
                    index += 1;
                }
                None
            }
            _ => {
                // number / true / false / null run to the next delimiter.
                while index < bytes.len() && !matches!(bytes[index], b',' | b'}' | b']') {
                    index += 1;
                }
                Some(index)
            }
        }
    }
    let bytes = text.as_bytes();
    let mut index = 0usize;
    let skip_ws = |index: &mut usize| {
        while *index < bytes.len() && bytes[*index].is_ascii_whitespace() {
            *index += 1;
        }
    };
    skip_ws(&mut index);
    if bytes.get(index) != Some(&b'{') {
        return false;
    }
    index += 1;
    let mut seen = BTreeSet::new();
    loop {
        skip_ws(&mut index);
        match bytes.get(index) {
            None | Some(b'}') => return false,
            Some(b'"') => {}
            Some(_) => return false,
        }
        let Some((key, next)) = read_json_string(bytes, index) else {
            return false;
        };
        index = next;
        if !seen.insert(key) {
            return true;
        }
        skip_ws(&mut index);
        if bytes.get(index) != Some(&b':') {
            return false;
        }
        index += 1;
        skip_ws(&mut index);
        let Some(next) = skip_value(bytes, index) else {
            return false;
        };
        index = next;
        skip_ws(&mut index);
        match bytes.get(index) {
            Some(b',') => index += 1,
            Some(b'}') => return false,
            _ => return false,
        }
    }
}

/// The strict Round25 (goal §七) conversion of one wire tool-call arguments
/// string into the canonical internal segment form, typed against the
/// declared parameters. A JSON object is required: every declared name must
/// carry exactly the declared JSON type — string→string, boolean→bool,
/// integer→int64 (no string coercion, no float), array-of-nonempty-string
/// →list (no commas or whitespace inside elements: the internal list form
/// cannot express them) — `null` means the parameter is omitted (a required
/// parameter then refuses), unknown names, duplicate keys, empty lists and
/// oversized values all refuse. Declared values are then percent-escaped
/// (`%`, `;`, `&`) so no string value can inject a segment, split the
/// action envelope, or be truncated by string handling. Byte-identical
/// fidelity is guaranteed by the mirror decode in
/// [`crate::extension::validate_params`].
///
/// An argument string that is not a JSON object at all is still accepted
/// when it already parses as the internal segment form under the declared
/// schema — the offline scripted fixtures speak that form — but any other
/// text refuses. Conversion is never lossy and never silently drops or
/// rewrites a parameter.
fn normalize_tool_call_arguments(
    definition: &ToolDefinition,
    arguments: &str,
) -> Result<String, ProviderFailure> {
    let trimmed = arguments.trim();
    if trimmed.is_empty() {
        // No arguments at all: legal only when nothing is required.
        definition
            .validate_params("")
            .map(|_| String::new())
            .map_err(|_| ProviderFailure::BadRequest)?;
        return Ok(String::new());
    }
    if let Ok(pairs) = parse_strict_json_object(trimmed) {
        let mut seen = BTreeSet::new();
        let mut segments: Vec<String> = Vec::new();
        let mut provided = BTreeSet::new();
        for (key, value) in pairs {
            let Some(spec) = definition.params.iter().find(|param| param.name == key) else {
                // The schema's additionalProperties:false, enforced locally.
                return Err(ProviderFailure::BadRequest);
            };
            if !seen.insert(key.clone()) {
                return Err(ProviderFailure::BadRequest);
            }
            if value.is_null() {
                // Explicit null: the parameter is omitted; a required
                // parameter refuses below.
                continue;
            }
            let text = match (&spec.value_type, &value) {
                (ParamType::String, Value::String(text)) => {
                    if text.is_empty() {
                        return Err(ProviderFailure::BadRequest);
                    }
                    if crate::structured::native_string(text).is_err() {
                        return Err(ProviderFailure::BadRequest);
                    }
                    text.clone()
                }
                (ParamType::Bool, Value::Bool(flag)) => flag.to_string(),
                (ParamType::Int64, Value::Number(number)) => {
                    let Some(int) = number.as_i64() else {
                        return Err(ProviderFailure::BadRequest);
                    };
                    int.to_string()
                }
                (ParamType::List, Value::Array(items)) => {
                    let mut elements = Vec::with_capacity(items.len());
                    for item in items {
                        let Value::String(text) = item else {
                            return Err(ProviderFailure::BadRequest);
                        };
                        if text.is_empty()
                            || text.chars().any(char::is_whitespace)
                            || text.contains(',')
                        {
                            // The internal list form cannot express these.
                            return Err(ProviderFailure::BadRequest);
                        }
                        elements.push(text.clone());
                    }
                    elements.join(",")
                }
                _ => {
                    // Any other shape mismatches the declared type; no
                    // string coercion, ever.
                    return Err(ProviderFailure::BadRequest);
                }
            };
            if text.len() > spec.max_bytes {
                return Err(ProviderFailure::BadRequest);
            }
            provided.insert(key.clone());
            segments.push(format!("{key}={}", encode_param_value_segment(&text)));
        }
        for spec in &definition.params {
            if spec.required && !provided.contains(&spec.name) {
                return Err(ProviderFailure::BadRequest);
            }
        }
        return Ok(segments.join(crate::extension::PARAM_SEGMENT_SEPARATOR));
    }
    // Not a JSON object: accept only the already-canonical internal segment
    // form (the offline fixture vocabulary), validated under the same
    // declared schema. Any other text refuses.
    definition
        .validate_params(trimmed)
        .map(|_| trimmed.to_owned())
        .map_err(|_| ProviderFailure::BadRequest)
}

/// The wire replay of one canonical internal arguments segment string as a
/// JSON object text, the inverse of [`normalize_tool_call_arguments`]
/// (Round25 goal §七): the model's own round-two request must carry its
/// round-one arguments back in the JSON object shape the wire protocol
/// expects, never as the internal `name=value;...` text. Values are decoded
/// from the escape protocol first, so the replay is byte-faithful. A
/// segment text that does not parse as the internal form replays as one
/// escaped `input` member rather than being silently dropped or misframed.
#[must_use]
pub fn wire_arguments_from_segments(arguments: &str) -> String {
    if arguments.trim().is_empty() {
        return "{}".to_owned();
    }
    let mut object = Map::new();
    let mut parsed_any = false;
    for segment in arguments.split(crate::extension::PARAM_SEGMENT_SEPARATOR) {
        let Some((name, raw_value)) = segment.split_once('=') else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        parsed_any = true;
        object.insert(
            name.to_owned(),
            Value::String(decode_param_value_segment(raw_value)),
        );
    }
    if !parsed_any {
        // Not the internal form: one escaped member preserves the text.
        let mut only = Map::new();
        only.insert("input".to_owned(), Value::String(arguments.to_owned()));
        return Value::Object(only).to_string();
    }
    Value::Object(object).to_string()
}

/// Validates one normalized response against the request contract before it
/// may become a completion. Every rule re-derives from the actual payload;
/// provider-declared sizes and legality flags are never trusted. The tool
/// vocabulary is the *effective* declaration of this turn — a sealed profile
/// tightens it, so a tool outside the profile catalog is undeclared here.
fn validate_completion(
    request: &ProviderRequest,
    response: &mut ProviderResponse,
    config: &ProviderModelConfig,
    effective_tools: &[&ProviderToolBinding],
    answered: &BTreeSet<String>,
) -> Result<(), ProviderFailure> {
    // Identity: the response must be the answer to this exact request.
    if response.identity != request.identity {
        return Err(ProviderFailure::IdentityMismatch);
    }
    // Size: declared size must equal the recomputed actual size, and the
    // actual size must respect the effective ceiling.
    if response.output_bytes != response.actual_output_bytes() {
        return Err(ProviderFailure::SizeMismatch);
    }
    let ceiling = config
        .max_response_bytes
        .unwrap_or(request.params.max_response_bytes);
    if response.actual_output_bytes() > ceiling {
        return Err(ProviderFailure::OverLimit { field: "response" });
    }
    match response.finish {
        ProviderFinish::Stop => {
            if response.content.is_none() || !response.tool_calls.is_empty() {
                return Err(ProviderFailure::IllegalResponse);
            }
            Ok(())
        }
        ProviderFinish::ToolUse => {
            if response.content.is_some() {
                return Err(ProviderFailure::IllegalResponse);
            }
            // The current single-action contract can express exactly one
            // structured call. More are refused explicitly, never dropped.
            if response.tool_calls.len() > 1 {
                return Err(ProviderFailure::UnsupportedMultiTool);
            }
            let Some(call) = response.tool_calls.first() else {
                return Err(ProviderFailure::IllegalToolCall);
            };
            if call.call_id.is_empty() {
                return Err(ProviderFailure::IllegalToolCall);
            }
            if answered.contains(&call.call_id) {
                return Err(ProviderFailure::DuplicateCallId);
            }
            let binding = effective_tools
                .iter()
                .find(|binding| binding.name() == call.tool)
                .ok_or(ProviderFailure::UndeclaredTool)?;
            // Strict Round25 conversion (goal §七): wire JSON arguments are
            // typed against the declared schema and re-encoded into the
            // canonical escaped segment form in place, so the action
            // envelope, the dispatch and the tool adapter all see exactly
            // one unambiguous parameter encoding.
            let normalized = normalize_tool_call_arguments(&binding.definition, &call.arguments)?;
            let call_id = call.call_id.clone();
            if let Some(slot) = response
                .tool_calls
                .iter_mut()
                .find(|candidate| candidate.call_id == call_id)
            {
                slot.arguments.clone_from(&normalized);
            }
            Ok(())
        }
        // Truncation is not automatic success: the caller maps it onto the
        // output-limit fault under the existing result-acceptance contract.
        ProviderFinish::Truncated => Err(ProviderFailure::OverLimit { field: "response" }),
        ProviderFinish::Rejected => Err(ProviderFailure::Unauthorized),
    }
}

impl ProviderTransportModelAdapter {
    /// Conversation capacity of one adapter instance. A bound component may
    /// keep at most this many live conversations (run × component × node
    /// scopes); further scopes are refused instead of silently evicting a
    /// live chain.
    pub const MAX_CONVERSATIONS: usize = 256;
    /// Model rounds one conversation may complete before further rounds are
    /// refused. A run cannot extend a provider conversation forever.
    pub const MAX_CONVERSATION_ROUNDS: u32 = 64;
    /// Cumulative normalized request bytes one conversation may commit.
    /// Aligned with the default transport ceiling; a conversation cannot
    /// accumulate unbounded context across rounds.
    pub const MAX_CONVERSATION_BYTES: usize = 64 * 1024;

    /// Read-only count of live conversation scopes this adapter instance
    /// currently holds, including conversations whose state is currently
    /// checked out by an in-flight transaction: an executing conversation
    /// keeps occupying its resource slot until its worker exits. Observation
    /// only: it never mutates conversation state and never touches journal
    /// facts or call evidence. Terminal release
    /// ([`ModelAdapter::release_run`]) is what shrinks this count.
    #[must_use]
    pub fn live_conversations(&self) -> usize {
        let Ok(conversations) = self.conversations.lock() else {
            return 0;
        };
        let mut live = conversations
            .values()
            .filter(|state| !state.scope.is_empty())
            .count();
        if let Ok(in_flight) = self.in_flight.lock() {
            for (key, scope) in in_flight.iter() {
                // In-flight keys whose state is still in the map are double-
                // counted by the map itself; only true checkouts add here.
                if !scope.is_empty() && !conversations.contains_key(key) {
                    live += 1;
                }
            }
        }
        live
    }

    /// The number of conversation slots currently occupied: live map
    /// entries plus in-flight checkouts not present in the map. This is the
    /// capacity meter the admission check uses, so an executing conversation
    /// can never open a free slot for a newcomer.
    fn occupied_slots(&self, conversations: &BTreeMap<String, ConversationState>) -> usize {
        let map_only = conversations.len();
        let checked_out = self
            .in_flight
            .lock()
            .map(|in_flight| {
                in_flight
                    .keys()
                    .filter(|key| !conversations.contains_key(*key))
                    .count()
            })
            .unwrap_or(0);
        map_only + checked_out
    }

    /// The transactional conversation turn: prepare → execute → validate →
    /// commit.
    ///
    /// * Prepare takes the conversation entry out of the shared map under a
    ///   short lock and releases the map before any transport work, so no
    ///   shared structure is ever held across a provider execution.
    /// * Execute runs the transport with no conversation lock held.
    /// * Validate checks the response against the request contract.
    /// * Commit re-inserts the advanced state only when no concurrent
    ///   transaction moved the conversation forward; a conflict is refused,
    ///   never overwritten.
    ///
    /// A transport failure, timeout, cancellation or illegal response leaves
    /// the conversation exactly as it was: the open call stays open, nothing
    /// is marked answered, and a legal retry replays the original request
    /// against the original conversation state.
    fn invoke_inner(
        &self,
        request: &ModelRequest,
        profile: Option<&crate::adapter_profile::AdapterProfile>,
        tool_executions: u32,
    ) -> ModelResponse {
        let profile_catalog = profile.map(|profile| profile.tool_catalog.as_slice());
        let effective_tools = self.effective_tools(profile_catalog);
        let key = Self::conversation_key(request);
        let scope = request.conversation.clone();
        // -- Prepare: short lock, take the entry out, release the map. --
        let mut state = {
            let Ok(mut conversations) = self.conversations.lock() else {
                return ModelResponse::Fault(AdapterFault::IllegalResponse);
            };
            // A conversation released by a terminal cleanup is never
            // recreated by a late caller — not by a new round of a closed run,
            // and not by an in-flight worker of the released scope.
            let released = self
                .released_scopes
                .lock()
                .map(|released| released.contains(&scope))
                .unwrap_or(true);
            if released {
                return ModelResponse::Fault(AdapterFault::Capability);
            }
            // An in-flight transaction currently holds this conversation
            // outside the map: the request is refused before any business
            // call. A temporarily missing conversation is never a new
            // session.
            let occupied = self
                .in_flight
                .lock()
                .map(|in_flight| in_flight.contains_key(&key))
                .unwrap_or(true);
            if occupied {
                return ModelResponse::Fault(AdapterFault::IllegalResponse);
            }
            // Executing conversations keep counting against the capacity:
            // the occupancy meter sees map entries plus true checkouts.
            if !conversations.contains_key(&key)
                && self.occupied_slots(&conversations) >= Self::MAX_CONVERSATIONS
            {
                return ModelResponse::Fault(AdapterFault::Capability);
            }
            // Occupy the key for this transaction before the map is
            // released. The guard removes it on every exit path, including
            // a panic unwind.
            if let Ok(mut in_flight) = self.in_flight.lock() {
                in_flight.insert(key.clone(), scope.clone());
            }
            conversations.remove(&key).unwrap_or_default()
        };
        let _occupancy = InFlightGuard {
            in_flight: &self.in_flight,
            key: key.clone(),
        };
        let base_generation = state.generation;
        state.scope = request.conversation.clone();
        // The pre-round snapshot is what a refused turn restores: a failed
        // attempt can never commit partial candidate advances (a consumed
        // proof, an advanced counter) into the live conversation.
        let original = state.clone();
        let refuse_key = key.clone();
        let refuse_scope = scope.clone();
        // A failed turn must not clobber a concurrent commit: the pre-round
        // state is restored only when the conversation is still absent from
        // the map, and only while its scope has not been terminal-released
        // in the meantime — a released conversation is never resurrected.
        let refuse = move |fault| {
            if let Ok(mut conversations) = self.conversations.lock() {
                if !conversations.contains_key(&refuse_key) {
                    let released = self
                        .released_scopes
                        .lock()
                        .map(|released| released.contains(&refuse_scope))
                        .unwrap_or(true);
                    if !released {
                        conversations.insert(refuse_key, original);
                    }
                }
            }
            // The occupancy guard is a local of the transaction: it clears
            // the in-flight claim on this return path by itself.
            ModelResponse::Fault(fault)
        };
        // -- Assemble: conversation messages and candidate state advance. --
        let (conversation, turn) = match self.conversation_for(request, &mut state, profile_catalog)
        {
            Ok(assembled) => assembled,
            Err(fault) => return refuse(fault),
        };
        let identity = self.binding.identity().clone();
        let capabilities = self.binding.transport().capabilities().clone();
        let declarations: Vec<ProviderToolDeclaration> = effective_tools
            .iter()
            .map(|binding| ProviderToolDeclaration {
                name: binding.name().to_owned(),
                declaration_digest: binding.declaration_digest(),
                parameter_schema: binding.parameter_schema(),
                json_schema: binding.json_schema(),
            })
            .collect();
        let provider_request = ProviderRequest {
            identity: identity.clone(),
            messages: conversation,
            tools: declarations,
            params: ProviderRequestParams {
                attempt: request.attempt,
                max_request_bytes: capabilities.max_request_bytes,
                max_response_bytes: self
                    .config
                    .max_response_bytes
                    .unwrap_or(capabilities.max_response_bytes),
                timeout_ms: self.config.timeout_ms,
                cancellable: self.config.cancellable,
            },
            credential: self.config.credential.clone(),
        };
        // Adapter-side content and capability checks in the legal phase: the
        // adapter never relies on the transport alone to declare its limits.
        if !provider_request.message_order_errors().is_empty() {
            return refuse(AdapterFault::BadParameters);
        }
        if provider_request.request_bytes() > capabilities.max_request_bytes
            || state.committed_request_bytes + provider_request.request_bytes()
                > Self::MAX_CONVERSATION_BYTES
        {
            return refuse(AdapterFault::OutputLimit);
        }
        // -- Execute: no conversation lock is held across the transport. --
        let outcome = self.binding.transport().execute(&provider_request);
        let mut response = match outcome {
            Ok(response) => response,
            Err(failure) => {
                return refuse(failure.adapter_fault());
            }
        };
        if let Err(failure) = validate_completion(
            &provider_request,
            &mut response,
            &self.config,
            &effective_tools,
            &state.answered,
        ) {
            return refuse(failure.adapter_fault());
        }
        // Profile tool budget: the model call really happened and stays
        // billable, but a tool action past the profile's actual tool budget
        // is refused instead of entering the run.
        if response.finish == ProviderFinish::ToolUse
            && profile.is_some()
            && u64::from(tool_executions) >= profile.map_or(0, |profile| profile.tool_budget)
        {
            return refuse(AdapterFault::Capability);
        }
        // Outcome values are extracted before the commit moves the state.
        let finish = response.finish;
        let final_answer = response.content.clone().unwrap_or_default();
        let tool_call = response.tool_calls.first().cloned();
        // A tool action opens the next provenance-gated round on the
        // candidate state before the commit.
        if finish == ProviderFinish::ToolUse {
            let Some(call) = tool_call.clone() else {
                return refuse(AdapterFault::IllegalResponse);
            };
            let action_envelope = ModelAction::ToolCall {
                tool: call.tool.clone(),
                args: call.arguments.clone(),
            }
            .to_envelope();
            state.open_call = Some(OpenToolCall {
                call,
                action_envelope,
                model_occurrence: request.occurrence.clone(),
                model_attempt: request.attempt,
            });
        }
        // -- Commit: advance and re-insert only over the exact base
        // -- generation; a concurrent commit is a refused conflict, never a
        // -- silent overwrite. A scope terminal-released while this
        // -- transaction was in flight is never resurrected: the commit
        // -- refuses and the checked-out state is dropped.
        state.rounds += 1;
        state.committed_request_bytes += provider_request.request_bytes();
        state.history.extend(turn);
        let mut conflict = true;
        if let Ok(mut conversations) = self.conversations.lock() {
            let released = self
                .released_scopes
                .lock()
                .map(|released| released.contains(&scope))
                .unwrap_or(true);
            if !released
                && conversations
                    .get(&key)
                    .is_none_or(|current| current.generation == base_generation)
            {
                state.generation = base_generation + 1;
                conversations.insert(key, state);
                conflict = false;
            }
        }
        if conflict {
            return ModelResponse::Fault(AdapterFault::IllegalResponse);
        }
        match finish {
            ProviderFinish::Stop => ModelResponse::Action(ModelAction::Final {
                answer: final_answer,
            }),
            ProviderFinish::ToolUse => {
                let Some(call) = tool_call else {
                    return ModelResponse::Fault(AdapterFault::IllegalResponse);
                };
                ModelResponse::Action(ModelAction::ToolCall {
                    tool: call.tool,
                    args: call.arguments,
                })
            }
            // Already mapped by validation; unreachable but explicit.
            ProviderFinish::Truncated | ProviderFinish::Rejected => {
                ModelResponse::Fault(AdapterFault::Capability)
            }
        }
    }
}

impl crate::adapter::ModelAdapter for ProviderTransportModelAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn dependency_evidence(&self) -> Option<Value> {
        let provider = self.binding.identity();
        Some(json!({
            "kind": "provider_model_config",
            "provider_id": provider.provider_id,
            "model_id": provider.model_id,
            "model_version": provider.model_version,
            "transport": provider.transport,
            "transport_implementation": self.binding.registration.implementation,
            "transport_capability_digest": self.binding.registration.capability_digest,
            "config_digest": self.config.config_digest(),
            "implementation_digest": self.identity.implementation_digest,
            "prompt_template": self.config.prompt_template,
            "context_fields": self.config.context_fields,
            "memory_snapshot": self.config.memory_snapshot.as_ref().map(ProviderMemorySnapshotBinding::evidence),
        }))
    }

    fn invoke(&self, request: &ModelRequest) -> ModelResponse {
        self.invoke_inner(request, None, 0)
    }

    fn invoke_with_profile(
        &self,
        request: &ModelRequest,
        profile: &crate::adapter_profile::AdapterProfile,
        tool_executions: u32,
    ) -> Option<ModelResponse> {
        Some(self.invoke_inner(request, Some(profile), tool_executions))
    }

    fn release_run(&self, run_scope: &str) {
        if run_scope.is_empty() {
            return;
        }
        // The scope is marked released first: an in-flight transaction of
        // this scope observes the release at its commit (or failure
        // restore) and refuses, so a late worker can never resurrect a
        // released conversation. Its resources stay occupied until the
        // transaction exits — release does not claim a worker has stopped.
        if let Ok(mut released) = self.released_scopes.lock() {
            released.insert(run_scope.to_owned());
        }
        if let Ok(mut conversations) = self.conversations.lock() {
            conversations.retain(|_key, state| state.scope != run_scope);
        }
    }

    fn live_resource_scopes(&self) -> Option<usize> {
        Some(self.live_conversations())
    }
}
