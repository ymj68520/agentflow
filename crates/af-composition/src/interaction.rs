//! Experimental composable user interaction over existing task/follow-up runs.
//!
//! A component emits a read-only AFINT1 request as an INVOKE result. The user
//! resolves that request in this authoring manager, then consumes it exactly
//! once through `AgentRuntime::submit_followup_task`. No same-run input, new
//! Journal event, Runtime Command, or conversation-as-resume path is invented.

use crate::agent::{AgentRuntime, SessionState, TaskInputSnapshot};
use crate::error::CompositionError;
use crate::execute::RunReport;
use af_durability::journal::internal_sha2;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Exact internal request encoding.
pub const INTERACTION_REQUEST_ENCODING_VERSION: &str = "AFINT1";
/// Exact immutable user response encoding admitted to a follow-up run.
pub const INTERACTION_RESPONSE_ENCODING_VERSION: &str = "AFINTRESP1";
const MAX_INTERACTION_BYTES: usize = 65_536;

/// User-composable interaction vocabulary. Followup and FinalOutput use the
/// existing Input/follow-up/Output paths rather than emitting a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionKind {
    /// User Input.
    UserInput,
    /// Request Clarification.
    RequestClarification,
    /// Approval Request.
    ApprovalRequest,
    /// Human Decision.
    HumanDecision,
    /// Followup marker; consumed through a new run.
    Followup,
    /// Final Output marker; uses existing workflow output.
    FinalOutput,
}

impl InteractionKind {
    /// Stable authoring token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserInput => "user_input",
            Self::RequestClarification => "request_clarification",
            Self::ApprovalRequest => "approval_request",
            Self::HumanDecision => "human_decision",
            Self::Followup => "followup",
            Self::FinalOutput => "final_output",
        }
    }

    /// Parses one closed token.
    pub fn parse(token: &str) -> Result<Self, CompositionError> {
        match token {
            "user_input" => Ok(Self::UserInput),
            "request_clarification" => Ok(Self::RequestClarification),
            "approval_request" => Ok(Self::ApprovalRequest),
            "human_decision" => Ok(Self::HumanDecision),
            "followup" => Ok(Self::Followup),
            "final_output" => Ok(Self::FinalOutput),
            _ => Err(CompositionError::new(
                "interaction_kind_rejected",
                format!("interaction kind {token} is not in the closed vocabulary"),
            )),
        }
    }
}

/// Required user input type. No string appearance coercion is performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionInputType {
    /// UTF-8 string.
    String,
    /// Explicit bool.
    Bool,
    /// Explicit int64.
    Int64,
    /// Explicit approve/reject decision.
    Decision,
}

impl InteractionInputType {
    /// Stable token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Bool => "bool",
            Self::Int64 => "int64",
            Self::Decision => "decision",
        }
    }

    fn parse(token: &str) -> Result<Self, CompositionError> {
        match token {
            "string" => Ok(Self::String),
            "bool" => Ok(Self::Bool),
            "int64" => Ok(Self::Int64),
            "decision" => Ok(Self::Decision),
            _ => Err(CompositionError::new(
                "interaction_type_rejected",
                "interaction input must be string, bool, int64, or decision",
            )),
        }
    }
}

/// Explicit human decision; rejection is never converted into approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionDecision {
    /// Approve.
    Approve,
    /// Reject.
    Reject,
}

/// Typed user answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteractionInput {
    /// String answer.
    String(String),
    /// Bool answer.
    Bool(bool),
    /// Int64 answer.
    Int64(i64),
    /// Approval or rejection.
    Decision(InteractionDecision),
}

impl InteractionInput {
    fn value_type(&self) -> InteractionInputType {
        match self {
            Self::String(_) => InteractionInputType::String,
            Self::Bool(_) => InteractionInputType::Bool,
            Self::Int64(_) => InteractionInputType::Int64,
            Self::Decision(_) => InteractionInputType::Decision,
        }
    }
}

/// Request lifecycle stored only in the experimental interaction manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractionRequestState {
    /// Emitted, no user answer.
    Pending,
    /// Accepted answer, not yet consumed by a follow-up.
    Accepted,
    /// Explicitly rejected; cannot become approved implicitly.
    Rejected,
    /// Cancelled; no later answer or follow-up is legal.
    Cancelled,
    /// Consumed by exactly one follow-up run.
    Consumed,
}

impl InteractionRequestState {
    /// Stable token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Cancelled => "cancelled",
            Self::Consumed => "consumed",
        }
    }

    /// Strictly parses a persisted interaction lifecycle token.
    pub fn parse(value: &str) -> Result<Self, CompositionError> {
        match value {
            "pending" => Ok(Self::Pending),
            "accepted" => Ok(Self::Accepted),
            "rejected" => Ok(Self::Rejected),
            "cancelled" => Ok(Self::Cancelled),
            "consumed" => Ok(Self::Consumed),
            _ => Err(interaction_error(
                "interaction_request_rejected",
                "unknown interaction state",
            )),
        }
    }
}

/// One request and its actual source identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractionRequest {
    /// Stable digest of kind/prompt/required type.
    pub request_id: String,
    /// Interaction kind.
    pub kind: InteractionKind,
    /// User-facing prompt admitted as data.
    pub prompt: String,
    /// Required typed answer.
    pub required_type: InteractionInputType,
    /// Current manager state.
    pub state: InteractionRequestState,
    /// Owning Agent Session.
    pub session_id: Option<String>,
    /// Source Workflow Run.
    pub source_run: Option<String>,
    /// Source reducer occurrence.
    pub source_occurrence: Option<String>,
    /// Canonical typed user response after resolution.
    pub response: Option<String>,
    /// The single follow-up run after consumption.
    pub followup_run: Option<String>,
}

impl InteractionRequest {
    /// Full request identity including session/run/occurrence provenance.
    #[must_use]
    pub fn interaction_id(&self) -> String {
        digest_fields(&[
            self.session_id.as_deref().unwrap_or("").as_bytes(),
            self.source_run.as_deref().unwrap_or("").as_bytes(),
            self.source_occurrence.as_deref().unwrap_or("").as_bytes(),
            self.request_id.as_bytes(),
        ])
    }

    /// Stable observation row. No response is present before user resolution.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "schema": INTERACTION_REQUEST_ENCODING_VERSION,
            "interaction_id": self.interaction_id(),
            "request_id": self.request_id,
            "kind": self.kind.as_str(),
            "prompt": self.prompt,
            "required_type": self.required_type.as_str(),
            "state": self.state.as_str(),
            "session_id": self.session_id,
            "source_run": self.source_run,
            "source_occurrence": self.source_occurrence,
            "response": self.response,
            "followup_run": self.followup_run,
        })
    }
}

/// Creates the deterministic component output. Prompt text comes from the
/// existing `in` port; only kind/input are component configuration.
pub fn simulate_interaction(prefix: &str, prompt: &str) -> Result<String, CompositionError> {
    let fields = crate::context_compose::config_map(prefix)?;
    crate::context_compose::ensure_config_keys(&fields, &["kind", "input"])?;
    let kind = InteractionKind::parse(fields.get("kind").map_or("", String::as_str))?;
    let required_type =
        InteractionInputType::parse(fields.get("input").map_or("", String::as_str))?;
    validate_definition(kind, prompt, required_type)?;
    Ok(interaction_request_text(&new_request(
        kind,
        prompt,
        required_type,
    )))
}

fn validate_definition(
    kind: InteractionKind,
    prompt: &str,
    required_type: InteractionInputType,
) -> Result<(), CompositionError> {
    if prompt.is_empty()
        || matches!(
            kind,
            InteractionKind::Followup | InteractionKind::FinalOutput
        )
        || (matches!(
            kind,
            InteractionKind::ApprovalRequest | InteractionKind::HumanDecision
        ) && required_type != InteractionInputType::Decision)
        || (kind == InteractionKind::RequestClarification
            && required_type != InteractionInputType::String)
    {
        return Err(CompositionError::new(
            "interaction_request_rejected",
            "request needs a prompt and a legal kind/input type pair",
        ));
    }
    Ok(())
}

fn new_request(
    kind: InteractionKind,
    prompt: &str,
    required_type: InteractionInputType,
) -> InteractionRequest {
    let mut request = InteractionRequest {
        request_id: String::new(),
        kind,
        prompt: prompt.to_owned(),
        required_type,
        state: InteractionRequestState::Pending,
        session_id: None,
        source_run: None,
        source_occurrence: None,
        response: None,
        followup_run: None,
    };
    request.request_id = request_digest(&request);
    request
}

/// Canonical pending output. Manager resolutions are not rewritten into it.
#[must_use]
pub fn interaction_request_text(request: &InteractionRequest) -> String {
    format!(
        "{INTERACTION_REQUEST_ENCODING_VERSION}\n{}",
        json!({
            "request_id": request.request_id,
            "kind": request.kind.as_str(),
            "prompt": request.prompt,
            "required_type": request.required_type.as_str(),
            "state": "pending",
            "session_id": Value::Null,
            "source_run": Value::Null,
            "source_occurrence": Value::Null,
        })
    )
}

/// Parses only canonical pending, unbound component output. A model cannot
/// mark a request accepted, consumed, or source-bound by editing its text.
pub fn parse_interaction_request(text: &str) -> Result<InteractionRequest, CompositionError> {
    if text.len() > MAX_INTERACTION_BYTES {
        return Err(interaction_error(
            "interaction_request_rejected",
            "request is too large",
        ));
    }
    let json_text = text
        .strip_prefix(INTERACTION_REQUEST_ENCODING_VERSION)
        .and_then(|rest| rest.strip_prefix('\n'))
        .ok_or_else(|| interaction_error("interaction_request_rejected", "AFINT1 is required"))?;
    let value: Value = serde_json::from_str(json_text).map_err(|error| {
        CompositionError::new("interaction_request_rejected", error.to_string())
    })?;
    let object = exact_object(
        &value,
        &[
            "request_id",
            "kind",
            "prompt",
            "required_type",
            "state",
            "session_id",
            "source_run",
            "source_occurrence",
        ],
    )?;
    if object.get("state").and_then(Value::as_str) != Some("pending")
        || !matches!(object.get("session_id"), Some(Value::Null))
        || !matches!(object.get("source_run"), Some(Value::Null))
        || !matches!(object.get("source_occurrence"), Some(Value::Null))
    {
        return Err(interaction_error(
            "interaction_request_rejected",
            "only pending, unbound model output can be registered",
        ));
    }
    let request = new_request(
        InteractionKind::parse(required_string(object, "kind")?.as_str())?,
        required_string(object, "prompt")?.as_str(),
        InteractionInputType::parse(required_string(object, "required_type")?.as_str())?,
    );
    validate_definition(request.kind, &request.prompt, request.required_type)?;
    if request.request_id != required_string(object, "request_id")?
        || interaction_request_text(&request) != text
    {
        return Err(interaction_error(
            "interaction_request_rejected",
            "request identity or canonical encoding is invalid",
        ));
    }
    Ok(request)
}

/// Binds an actual invocation result to its report and claimed session.
pub fn bind_interaction_invocation(
    report: &RunReport,
    session_id: &str,
    node_id: &str,
    occurrence: &str,
) -> Result<InteractionRequest, CompositionError> {
    let invocation = report
        .invocations
        .iter()
        .find(|call| call.node_id == node_id && call.occurrence == occurrence)
        .ok_or_else(|| {
            interaction_error(
                "interaction_request_rejected",
                "source node/occurrence is absent from the run report",
            )
        })?;
    let output = invocation.handler_output.as_deref().ok_or_else(|| {
        interaction_error(
            "interaction_request_rejected",
            "source invocation has no output",
        )
    })?;
    // Simulator components historically emit raw AFINT1. Real Tool adapters
    // return the canonical `obs=<adapter>:<payload>` Observation envelope; the
    // same strict request digest/schema validation applies to its payload.
    let request_payload = if output.starts_with("AFINT1\n") || invocation.role != "tool" {
        output
    } else {
        output
            .strip_prefix("obs=")
            .and_then(|observation| observation.split_once(':'))
            .map(|(_, payload)| payload)
            .filter(|payload| payload.starts_with("AFINT1\n"))
            .unwrap_or(output)
    };
    let mut request = parse_interaction_request(request_payload)?;
    request.session_id = Some(session_id.to_owned());
    request.source_run = Some(report.run_id.clone());
    request.source_occurrence = Some(occurrence.to_owned());
    Ok(request)
}

/// User resolution evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractionResolution {
    /// Updated request.
    pub request: InteractionRequest,
    /// `Some(true)` only for explicit approve; `Some(false)` for reject.
    pub approved: Option<bool>,
    /// Canonical immutable response used only by an accepted follow-up.
    pub response_text: String,
}

/// Session-aware experimental request manager. It does not own workflow state.
#[derive(Debug, Clone, Default)]
pub struct InteractionManager {
    requests: BTreeMap<String, InteractionRequest>,
}

impl InteractionManager {
    /// Registers a request after proving that its source run belongs to the
    /// claimed session and reached a successful terminal state.
    pub fn register(
        &mut self,
        runtime: &AgentRuntime,
        session_id: &str,
        report: &RunReport,
        node_id: &str,
        occurrence: &str,
    ) -> Result<InteractionRequest, CompositionError> {
        let request = bind_interaction_invocation(report, session_id, node_id, occurrence)?;
        ensure_source(runtime, session_id, &request)?;
        let id = request.interaction_id();
        if let Some(existing) = self.requests.get(&id) {
            return Ok(existing.clone());
        }
        self.requests.insert(id, request.clone());
        Ok(request)
    }

    /// Read-only request lookup by full interaction id.
    #[must_use]
    pub fn request(&self, interaction_id: &str) -> Option<&InteractionRequest> {
        self.requests.get(interaction_id)
    }

    /// Monotonically merges `incoming` into `self` along the lattice
    /// `Pending < {Accepted, Rejected, Cancelled}` and `Accepted < Consumed`.
    /// Never reverts resolved or consumed interactions and rejects conflicting
    /// transitions, responses, or follow-up run identities.
    pub fn merge_monotonic(&self, incoming: &Self) -> Result<Self, CompositionError> {
        let mut merged = self.clone();
        for (id, inc) in &incoming.requests {
            let Some(cur) = merged.requests.get(id) else {
                merged.requests.insert(id.clone(), inc.clone());
                continue;
            };
            if cur == inc {
                continue;
            }
            if cur.request_id != inc.request_id
                || cur.kind != inc.kind
                || cur.prompt != inc.prompt
                || cur.required_type != inc.required_type
                || cur.session_id != inc.session_id
                || cur.source_run != inc.source_run
                || cur.source_occurrence != inc.source_occurrence
            {
                return Err(interaction_error(
                    "shared_environment_interaction_conflict",
                    format!("Interaction {id} provenance differs across projections"),
                ));
            }
            match (cur.state, inc.state) {
                (InteractionRequestState::Pending, _) => {
                    merged.requests.insert(id.clone(), inc.clone());
                }
                (_, InteractionRequestState::Pending) => {
                    // Never revert resolved or consumed interaction to Pending.
                }
                (InteractionRequestState::Accepted, InteractionRequestState::Consumed) => {
                    if cur.response != inc.response {
                        return Err(interaction_error(
                            "shared_environment_interaction_conflict",
                            format!("Interaction {id} consumed with conflicting response"),
                        ));
                    }
                    merged.requests.insert(id.clone(), inc.clone());
                }
                (InteractionRequestState::Consumed, InteractionRequestState::Accepted) => {
                    if cur.response != inc.response {
                        return Err(interaction_error(
                            "shared_environment_interaction_conflict",
                            format!("Interaction {id} response conflicts with consumed record"),
                        ));
                    }
                    // Keep Consumed; never revert to Accepted.
                }
                _ => {
                    return Err(interaction_error(
                        "shared_environment_interaction_conflict",
                        format!(
                            "Interaction {id} state transition conflict ({} vs {})",
                            cur.state.as_str(),
                            inc.state.as_str()
                        ),
                    ));
                }
            }
        }
        Ok(merged)
    }

    /// Versioned source-bound interaction projection. No response is generated.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "schema": "agentflow.interaction-manager.experimental",
            "version": 1,
            "requests": self.requests.values().map(InteractionRequest::to_json).collect::<Vec<_>>(),
        })
    }

    /// Strictly restores request state and one-shot consumption identities.
    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let object = value.as_object().ok_or_else(|| {
            interaction_error("interaction_request_rejected", "manager must be an object")
        })?;
        if object.keys().map(String::as_str).collect::<BTreeSet<_>>()
            != ["schema", "version", "requests"].into_iter().collect()
            || value["schema"] != "agentflow.interaction-manager.experimental"
            || value["version"] != 1
        {
            return Err(interaction_error(
                "interaction_request_rejected",
                "unknown Interaction manager schema or fields",
            ));
        }
        let rows = value["requests"].as_array().ok_or_else(|| {
            interaction_error("interaction_request_rejected", "requests must be an array")
        })?;
        let mut manager = Self::default();
        for row in rows {
            let fields = row.as_object().ok_or_else(|| {
                interaction_error("interaction_request_rejected", "request must be an object")
            })?;
            if fields.keys().map(String::as_str).collect::<BTreeSet<_>>()
                != [
                    "schema",
                    "interaction_id",
                    "request_id",
                    "kind",
                    "prompt",
                    "required_type",
                    "state",
                    "session_id",
                    "source_run",
                    "source_occurrence",
                    "response",
                    "followup_run",
                ]
                .into_iter()
                .collect()
                || row["schema"] != INTERACTION_REQUEST_ENCODING_VERSION
            {
                return Err(interaction_error(
                    "interaction_request_rejected",
                    "unknown Interaction request schema or fields",
                ));
            }
            let text = |name: &str| {
                row[name].as_str().map(str::to_owned).ok_or_else(|| {
                    interaction_error(
                        "interaction_request_rejected",
                        format!("{name} must be string"),
                    )
                })
            };
            let optional = |name: &str| {
                if row[name].is_null() {
                    Ok(None)
                } else {
                    text(name).map(Some)
                }
            };
            let request = InteractionRequest {
                request_id: text("request_id")?,
                kind: InteractionKind::parse(&text("kind")?)?,
                prompt: text("prompt")?,
                required_type: InteractionInputType::parse(&text("required_type")?)?,
                state: InteractionRequestState::parse(&text("state")?)?,
                session_id: optional("session_id")?,
                source_run: optional("source_run")?,
                source_occurrence: optional("source_occurrence")?,
                response: optional("response")?,
                followup_run: optional("followup_run")?,
            };
            if request.request_id != request_digest(&request)
                || text("interaction_id")? != request.interaction_id()
                || request.session_id.is_none()
                || request.source_run.is_none()
                || request.source_occurrence.is_none()
            {
                return Err(interaction_error(
                    "interaction_request_rejected",
                    "request identity or source binding mismatch",
                ));
            }
            let legal = match request.state {
                InteractionRequestState::Pending | InteractionRequestState::Cancelled => {
                    request.response.is_none() && request.followup_run.is_none()
                }
                InteractionRequestState::Accepted | InteractionRequestState::Rejected => {
                    request.response.is_some() && request.followup_run.is_none()
                }
                InteractionRequestState::Consumed => {
                    request.response.is_some() && request.followup_run.is_some()
                }
            };
            if !legal {
                return Err(interaction_error(
                    "interaction_request_rejected",
                    "response/followup state is inconsistent",
                ));
            }
            if manager
                .requests
                .insert(request.interaction_id(), request)
                .is_some()
            {
                return Err(interaction_error(
                    "interaction_request_rejected",
                    "duplicate Interaction identity",
                ));
            }
        }
        Ok(manager)
    }

    /// Resolves one pending request with an exact typed answer.
    pub fn resolve(
        &mut self,
        runtime: &AgentRuntime,
        session_id: &str,
        interaction_id: &str,
        input: InteractionInput,
    ) -> Result<InteractionResolution, CompositionError> {
        let current = self.requests.get(interaction_id).cloned().ok_or_else(|| {
            interaction_error(
                "interaction_request_unknown",
                "interaction request id is unknown",
            )
        })?;
        ensure_request_session(runtime, session_id, &current)?;
        if current.state != InteractionRequestState::Pending {
            return Err(interaction_error(
                "interaction_request_closed",
                "duplicate, rejected, cancelled, or consumed requests cannot be resolved again",
            ));
        }
        if current.required_type != input.value_type() {
            return Err(interaction_error(
                "interaction_type_rejected",
                "user answer does not match the declared interaction input type",
            ));
        }
        if matches!(&input, InteractionInput::String(value) if value.is_empty()) {
            return Err(interaction_error(
                "interaction_type_rejected",
                "an empty clarification or user input is not admitted",
            ));
        }
        let (state, approved, input_json) = match input {
            InteractionInput::String(value) => (
                InteractionRequestState::Accepted,
                None,
                json!({"type": "string", "value": value}),
            ),
            InteractionInput::Bool(value) => (
                InteractionRequestState::Accepted,
                None,
                json!({"type": "bool", "value": value}),
            ),
            InteractionInput::Int64(value) => (
                InteractionRequestState::Accepted,
                None,
                json!({"type": "int64", "value": value}),
            ),
            InteractionInput::Decision(InteractionDecision::Approve) => (
                InteractionRequestState::Accepted,
                Some(true),
                json!({"type": "decision", "value": "approve"}),
            ),
            InteractionInput::Decision(InteractionDecision::Reject) => (
                InteractionRequestState::Rejected,
                Some(false),
                json!({"type": "decision", "value": "reject"}),
            ),
        };
        let response_text = format!(
            "{INTERACTION_RESPONSE_ENCODING_VERSION}\n{}",
            json!({"interaction_id": interaction_id, "input": input_json})
        );
        let mut updated = current;
        updated.state = state;
        updated.response = Some(response_text.clone());
        self.requests
            .insert(interaction_id.to_owned(), updated.clone());
        Ok(InteractionResolution {
            request: updated,
            approved,
            response_text,
        })
    }

    /// Cancels a pending or accepted request. Later resolution/consumption fails.
    pub fn cancel(
        &mut self,
        session_id: &str,
        interaction_id: &str,
    ) -> Result<InteractionRequest, CompositionError> {
        let request = self.requests.get_mut(interaction_id).ok_or_else(|| {
            interaction_error(
                "interaction_request_unknown",
                "interaction request id is unknown",
            )
        })?;
        if request.session_id.as_deref() != Some(session_id) {
            return Err(interaction_error(
                "interaction_session_rejected",
                "request belongs to another session",
            ));
        }
        if !matches!(
            request.state,
            InteractionRequestState::Pending | InteractionRequestState::Accepted
        ) {
            return Err(interaction_error(
                "interaction_request_closed",
                "only pending or accepted requests can be cancelled",
            ));
        }
        request.state = InteractionRequestState::Cancelled;
        request.response = None;
        Ok(request.clone())
    }

    /// Completes consumption against an already attached/recovered deterministic
    /// Followup. This path never prepares or starts a Run.
    pub(crate) fn consume_existing_followup(
        &mut self,
        runtime: &AgentRuntime,
        session_id: &str,
        interaction_id: &str,
        run_id: &str,
        snapshot: &TaskInputSnapshot,
    ) -> Result<TaskInputSnapshot, CompositionError> {
        let request = self.requests.get(interaction_id).cloned().ok_or_else(|| {
            interaction_error(
                "interaction_request_unknown",
                "interaction request id is unknown",
            )
        })?;
        ensure_request_session(runtime, session_id, &request)?;
        if request.state != InteractionRequestState::Accepted {
            return Err(interaction_error(
                "interaction_request_closed",
                "only an accepted request can bind its recovered Followup",
            ));
        }
        let session = runtime.session(session_id).ok_or_else(|| {
            interaction_error("interaction_session_rejected", "session is unknown")
        })?;
        let task = session.tasks.get(run_id).ok_or_else(|| {
            interaction_error(
                "interaction_followup_conflict",
                "Followup task is not attached",
            )
        })?;
        if task.input_snapshot.as_ref() != Some(snapshot)
            || snapshot.user_input != request.response.clone().unwrap_or_default()
            || Some(snapshot.prior_run_id.as_str()) != request.source_run.as_deref()
        {
            return Err(interaction_error(
                "interaction_followup_conflict",
                "recovered Followup snapshot differs from the accepted Interaction",
            ));
        }
        let mut updated = request;
        updated.state = InteractionRequestState::Consumed;
        updated.followup_run = Some(run_id.to_owned());
        self.requests.insert(interaction_id.to_owned(), updated);
        Ok(snapshot.clone())
    }

    /// Consumes one accepted answer through the existing new-run snapshot API.
    pub fn consume_followup(
        &mut self,
        runtime: &mut AgentRuntime,
        session_id: &str,
        interaction_id: &str,
        transcript_window: usize,
        new_run_id: Option<&str>,
    ) -> Result<(String, TaskInputSnapshot), CompositionError> {
        let request = self.requests.get(interaction_id).cloned().ok_or_else(|| {
            interaction_error(
                "interaction_request_unknown",
                "interaction request id is unknown",
            )
        })?;
        ensure_request_session(runtime, session_id, &request)?;
        if request.state != InteractionRequestState::Accepted {
            return Err(interaction_error(
                "interaction_request_closed",
                "only an accepted, unconsumed, uncancelled request can continue as a follow-up",
            ));
        }
        let response = request.response.clone().ok_or_else(|| {
            interaction_error(
                "interaction_request_rejected",
                "accepted request has no response",
            )
        })?;
        let source_run = request.source_run.clone().ok_or_else(|| {
            interaction_error("interaction_request_rejected", "source run is not bound")
        })?;
        let mut selected_run_id = new_run_id.map(str::to_owned);
        if runtime
            .session(session_id)
            .is_some_and(|session| session.persistent)
        {
            let expected = persistent_followup_run_id(interaction_id);
            if selected_run_id.as_deref().is_some_and(|id| id != expected) {
                return Err(interaction_error(
                    "interaction_followup_run_rejected",
                    "persistent Interaction Followup id must be derived from the request identity",
                ));
            }
            // A retry after a host interruption must address the same Run, not
            // allocate a second execution from the same accepted response.
            selected_run_id = Some(expected);
        }
        let result = runtime.submit_followup_task(
            session_id,
            &response,
            &source_run,
            transcript_window,
            selected_run_id.as_deref(),
        )?;
        let mut updated = request;
        updated.state = InteractionRequestState::Consumed;
        updated.followup_run = Some(result.0.clone());
        self.requests.insert(interaction_id.to_owned(), updated);
        Ok(result)
    }
}

pub(crate) fn persistent_followup_run_id(interaction_id: &str) -> String {
    let digest = digest_fields(&[interaction_id.as_bytes()]);
    format!("interaction-followup-{}", &digest[..32])
}

fn ensure_request_session(
    runtime: &AgentRuntime,
    session_id: &str,
    request: &InteractionRequest,
) -> Result<(), CompositionError> {
    if request.session_id.as_deref() != Some(session_id) {
        return Err(interaction_error(
            "interaction_session_rejected",
            "request belongs to another session",
        ));
    }
    ensure_source(runtime, session_id, request)
}

fn ensure_source(
    runtime: &AgentRuntime,
    session_id: &str,
    request: &InteractionRequest,
) -> Result<(), CompositionError> {
    let session = runtime
        .session(session_id)
        .ok_or_else(|| interaction_error("interaction_session_rejected", "session is unknown"))?;
    if session.state != SessionState::Open {
        return Err(interaction_error(
            "interaction_session_rejected",
            "a closed session cannot resolve or continue a request",
        ));
    }
    let source_run = request.source_run.as_deref().ok_or_else(|| {
        interaction_error("interaction_request_rejected", "source run is not bound")
    })?;
    let task = session.tasks.get(source_run).ok_or_else(|| {
        interaction_error(
            "interaction_session_rejected",
            "source run is not owned by the claimed session",
        )
    })?;
    if task.status != "terminal" || task.terminal.as_deref() != Some("succeeded") {
        return Err(interaction_error(
            "interaction_request_closed",
            "failed, cancelled, or nonterminal source runs cannot continue",
        ));
    }
    Ok(())
}

fn request_digest(request: &InteractionRequest) -> String {
    digest_fields(&[
        request.kind.as_str().as_bytes(),
        request.prompt.as_bytes(),
        request.required_type.as_str().as_bytes(),
    ])
}

fn digest_fields(fields: &[&[u8]]) -> String {
    let mut bytes = Vec::new();
    for field in fields {
        bytes.extend_from_slice(&u64::try_from(field.len()).unwrap_or(u64::MAX).to_le_bytes());
        bytes.extend_from_slice(field);
    }
    internal_sha2(&bytes)
        .iter()
        .fold(String::new(), |mut text, byte| {
            write!(text, "{byte:02x}").expect("writing to String cannot fail");
            text
        })
}

fn exact_object<'a>(
    value: &'a Value,
    keys: &[&str],
) -> Result<&'a Map<String, Value>, CompositionError> {
    let object = value
        .as_object()
        .ok_or_else(|| interaction_error("interaction_request_rejected", "expected an object"))?;
    if object.len() != keys.len() || keys.iter().any(|key| !object.contains_key(*key)) {
        return Err(interaction_error(
            "interaction_request_rejected",
            "request has missing or unknown fields",
        ));
    }
    Ok(object)
}

fn required_string(object: &Map<String, Value>, key: &str) -> Result<String, CompositionError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            interaction_error(
                "interaction_request_rejected",
                "request field must be a string",
            )
        })
}

fn interaction_error(code: &'static str, message: impl Into<String>) -> CompositionError {
    CompositionError::new(code, message)
}
