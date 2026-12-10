//! User workflow composition over the existing compiler and durability path.
//!
//! ```text
//! Composition graph
//!   → validate ports and control tree
//!   → lower onto the frozen 13 opcodes
//!   → af_compiler::compile_static
//!   → sealed execution admission (PlanCore identity, not a plan wire ABI)
//!   → existing durability AppendTurn + reference reducer
//!   → journal, bound outputs, full replay
//! ```
//!
//! This crate does not add an opcode, a journal event, a HashV1 domain, a
//! plan wire schema, or a second reducer. `PlanCore::publishable` stays
//! closed. Release readiness stays blocked. Context is a value port, not a
//! memory store. Parallel value join is not applied.

#![forbid(unsafe_code)]

pub mod adapter;
pub mod adapter_profile;
pub mod agent;
pub mod binding;
pub mod budget;
pub mod bundle;
pub mod catalog;
pub mod collaboration;
pub mod collaboration_runtime;
pub mod compile;
pub mod component_contract;
pub mod context_compose;
pub mod conversation;
pub mod descriptor;
pub mod document;
pub mod durable_budget;
pub mod durable_codec;
pub mod durable_collaboration;
pub mod durable_ledger;
pub mod durable_replay;
pub mod durable_run;
pub mod durable_takeover;
pub mod edit;
pub mod envelope;
pub mod error;
pub mod execute;
pub mod extension;
pub mod harness;
pub mod harness_template;
pub mod install_lock;
pub mod interaction;
pub mod invocation;
pub mod local_data;
pub mod local_forensics;
pub mod lower;
pub mod mcp;
pub mod mcp_local;
pub mod memory;
pub mod model;
pub mod module;
pub mod observe;
pub mod orchestration;
pub mod orchestration_instance;
pub mod persistent_session;
pub mod platform;
pub mod project;
pub mod provider;
pub mod provider_adapter;
pub mod provider_durable;
pub mod provider_live;
pub mod registry;
pub mod runrepo;
pub mod scheduler;
pub mod session;
pub mod skill;
pub mod structured;
pub mod user_harness;
pub mod worker;

pub use adapter::{
    ADAPTER_CANCELLED_FAILURE, ADAPTER_DUPLICATE_FAILURE, ADAPTER_ILLEGAL_RESPONSE_FAILURE,
    ADAPTER_TIMEOUT_FAILURE, ADAPTER_UNKNOWN_FAILURE, AdapterBinding, AdapterBindingRequest,
    AdapterCall, AdapterFault, AdapterHandler, AdapterIdentity, AdapterKind, AdapterRegistry,
    AdapterSnapshot, DeferredEffectQueue, DeferredJob, EchoToolAdapter, FaultToolAdapter,
    LookupToolAdapter, ModelAction, ModelAdapter, ModelRequest, ModelRequestBytes, ModelResponse,
    PolicyModelAdapter, PolicyRule, ProfileBudgetLedger, ReactiveModelAdapter, ToolAdapter,
    ToolRequest, ToolResult, ValidatorToolAdapter, action_ordinal, adapter_digest,
};
pub use agent::{
    AGENT_MAX_CONVERSATION, AGENT_MAX_INSTANCES, AGENT_MAX_SESSIONS_PER_INSTANCE,
    AGENT_MAX_TASKS_PER_SESSION, AgentAdapterBinding, AgentDefinition, AgentInstanceRecord,
    AgentRuntime, AgentSessionRecord, AutomaticDriveReport, DelegationRecord, DelegationSubmission,
    PAUSED_STATUS, SessionState, SessionWaitState, SkillDependencyBinding, SkillDependencyTarget,
    TaskInputSnapshot, TaskObservation, TaskProgress, TaskRecord, TaskWaitReason,
    WAITING_FOR_INPUT_STATUS, example_adapter_registry,
};
pub use binding::{
    ExecutionAdmission, RunValue, admit_encoded_inputs, admit_execution, admit_run_inputs,
    refuse_uncompiled, reject_substituted_graph, reject_version_binding,
};
pub use budget::{BudgetLimits, BudgetObservation, PreDispatchRefusal};
pub use bundle::{
    BundleVerification, REPLAY_BUNDLE_FORMAT, REPLAY_BUNDLE_FORMAT_VERSION, REPLAY_BUNDLE_SCOPE,
    verify_bundle,
};
pub use catalog::{
    CAPABILITIES, CATALOG, Capability, ComponentDesc, Direction, PortDesc, SupportStatus,
    catalog_document, describe, runtime_limits, support_of,
};
pub use collaboration::{
    Collaboration, FanOutAssignment, FanOutItem, FanOutResult, HandoffHop, HandoffResult,
    RouteResult, RoutingRule, SupervisionResult, collaboration_budget,
};
pub use collaboration_runtime::{
    CollaborationSupervisor, HandoffRecord, HandoffRejection, MAX_ORCH_HANDOFFS,
    OrchestrationHandoffStore, SUPERVISED_HISTORY_CAP, SUPERVISED_INSTANCE_CAP,
    SUPERVISOR_DEFAULT_ROUND_ACTIONS, SUPERVISOR_MAX_ROUND_ACTIONS, SupervisorHistoryRow,
    SupervisorRound,
};
pub use compile::{CompileOutcome, CompileWorld};
pub use component_contract::{
    CONTRACTS, ComponentClass, ContractRow, admit_behavior, contract_for, unified_catalog_json,
};
pub use context_compose::{
    ContextBinding, ContextSegment, ContextSourceKind, MemoryProposal, MemoryProposalBook,
    MemorySnapshot, PromptTemplate, ProposalDecision, ProposalResolution, ProposalResolutionRecord,
    ProposalResolutionStatus, SelectPolicy, SnapshotIdentity, StateExpr, StateValue,
    TransferContract, accept_proposal, admit_snapshot, admit_snapshot_digest,
    admit_snapshot_identity, bind_proposal_invocation, bind_proposal_output, compile_template,
    compose, condition_ordinal, instantiate_template, loop_accounting_limit, parse_proposal,
    parse_segments, parse_state_expr_json, project_transfer, proposal_text, propose,
    propose_snapshot, read_key, seal_snapshot, simulate_context, snapshot_text, state_expr_json,
};
pub use conversation::{
    Conversation, ConversationMessage, ConversationRole, DEFAULT_CONVERSATION_WINDOW,
};
pub use descriptor::{catalog_descriptor, component_descriptor, component_descriptors};
pub use document::{
    SimulatedComponent, WORKFLOW_FORMAT, WORKFLOW_FORMAT_VERSION, WorkflowDocument,
    inspect_document, run_document,
};
pub use edit::{
    add_node, check_connection, connect, instance_event_query, remove_edge, remove_node,
};
pub use envelope::{
    Envelope, EnvelopeKind, final_answer, parse_envelope, parser_ordinal, tool_action,
};
pub use error::CompositionError;
pub use execute::{
    AdvanceReport, BoundOutput, CancelDisposition, CompletionIdentity, CompletionReceipt,
    DeferredOutcome, DeliveryRecord, EffectCommandContext, EffectDispatchPermit,
    EffectExecutionParticipant, EffectExecutionStep, EffectOccupancyPermit, InstanceObservation,
    InvocationHandler, InvocationImplementation, InvocationObservation, InvocationReply,
    InvocationRequest, PendingEffectView, PollOutcome, RetainedWorkflow, RunDriver, RunReport,
    TimeDecisionRecord, WorkflowResult, run_admitted, run_workflow, run_workflow_retained,
    try_execute_candidate, try_execute_uncompiled, try_execute_with_version,
};
pub use extension::{
    ACTION_ENVELOPE_RESPONSE, DeterministicLocalTransport, FAIL_CLOSED_POLICY,
    LOCAL_DETERMINISTIC_PROVIDER, ModelDefinition, ModelTransport, ParamSpec, ParamType,
    ProviderDefinition, ProviderRegistry, ReturnSpec, SideEffectClass, ToolDefinition,
    ToolDefinitionPin, TransportModelAdapter, deterministic_local_decision, observation_of,
};
pub use harness::{
    HARNESS_CATALOG, HarnessBudget, HarnessComponent, harness_catalog_document, harness_component,
    observe_budget,
};
pub use harness_template::{
    ComponentSpec, HARNESS_MAX_ROUNDS, HarnessAssembly, HarnessBuilder, HarnessConfig, HarnessPart,
    generate_critique_refine, harness_template_catalog, plan_execute_review, react,
    router_specialist,
};
pub use interaction::{
    INTERACTION_REQUEST_ENCODING_VERSION, INTERACTION_RESPONSE_ENCODING_VERSION,
    InteractionDecision, InteractionInput, InteractionInputType, InteractionKind,
    InteractionManager, InteractionRequest, InteractionRequestState, InteractionResolution,
    bind_interaction_invocation, interaction_request_text, parse_interaction_request,
    simulate_interaction,
};
pub use invocation::{
    CancellationPolicy, DeadlineKind, EffectExecutionMode, InvocationPolicy, ManualClockHandle,
    MonotonicClock, OwnerCompletion, OwnerCompletionSource, RetryConstraint, ToolOriginProof,
    ToolProvenanceIndex, policy_map_digest,
};
pub use local_data::{
    LOCAL_DATA_MAX_DEPTH, LOCAL_DATA_MAX_INPUT_BYTES, LOCAL_DATA_MAX_NODES,
    LOCAL_DATA_MAX_OUTPUT_BYTES, LOCAL_DATA_MAX_RESULTS, LocalDataOperation, LocalDataToolAdapter,
    encode_local_output, json_transform, text_search, validate_compare,
};
pub use lower::{InvokeSite, LoweredWorkflow};
pub use mcp::{
    MCP_LIVE_EXECUTION, MCP_PROTOCOL_VERSION, McpAdmission, McpServerIdentity, McpToolCandidate,
    McpToolGrant, admit_candidate, decode_tool_result, encode_tool_call,
};
pub use mcp_local::{
    MCP_LOCAL_ADAPTER_ID, MCP_LOCAL_ADAPTER_VERSION, MCP_LOCAL_CALL_TIMEOUT,
    MCP_LOCAL_CALL_TIMEOUT_MS, MCP_LOCAL_LIVE_EXECUTION, MCP_LOCAL_MAX_LEDGER_MESSAGES,
    MCP_LOCAL_MAX_MESSAGE_BYTES, MCP_LOCAL_MAX_TOOL_CALLS, MCP_LOCAL_MAX_TOOL_KINDS,
    MCP_LOCAL_SERVER_BINARY, MCP_LOCAL_SERVER_ID, MCP_LOCAL_SERVER_VERSION, McpLocalExperiment,
    McpLocalLaunchContract, McpLocalMessageRecord, McpLocalServerState, McpLocalToolAdapter,
    ROUND28_MCP_GRANT_ID, ROUND28_MCP_GRANT_SOURCE_SHA256, active_local_mcp_processes,
    expected_tool_declarations, fixed_server_binary_path, handle_fixed_server_message,
    local_mcp_tool_calls, run_fixed_server_stdio, verify_fixed_owner_grant,
    verify_fixed_server_binary,
};
pub use memory::{
    EXPERIMENTAL_ENTRY_LIMIT, EXPERIMENTAL_MEMORY_CAPACITY, ExperimentalProcessMemory,
};
pub use model::{
    BranchCase, Composition, Edge, FailurePin, Node, NodeKind, ValidatedComposition, diagnose,
};
pub use module::{
    BodyNode, ExpandedModule, ExpansionProvenance, InstanceRecord, MODULE_FORMAT,
    MODULE_FORMAT_VERSION, ModuleDefinition, ModuleGraph, ModuleInstance, ModuleLibrary,
    ModuleParam, ModulePort, OriginRecord, module_to_json, parse_module,
};
pub use observe::{
    CancelFacts, LC_BUDGET_BLOCKED, LC_CANCELLED, LC_FAILED, LC_PREPARED, LC_RUNNING, LC_SUCCEEDED,
    LC_WAITING_TURN_BUDGET, LatestRefusal, RunObservation, lifecycle_vocabulary, observe_all,
    observe_run,
};
pub use orchestration::{
    BoundAgent, BudgetLedger, DeclaredAgent, FacadeLimits, FailurePolicy, FanDecl, LedgerView,
    NamedInput, ORCH_HANDOFF_PREFIX, OrchEdge, OrchStep, OrchStepKind, OrchestrationBinding,
    OrchestrationBudget, OrchestrationDocument, OrchestrationEngine, OrchestrationReport,
    RouteDecl, StepReport, TaskInput,
};
pub use orchestration_instance::{
    ActiveChildView, ChildAttempt, CleanupState, CollaborationPhase, EventPage, InstanceAdvance,
    InstanceEvent, IntegrityViolation, LedgerIntegrity, OrchestrationInstance, ReservationPhase,
    ReservationRecord,
};
pub use persistent_session::{
    PROFILE_BUDGET_SCHEMA, ProfileBudgetSnapshot, SESSION_PROJECTION_STATE, SESSION_RECORD_SCHEMA,
    SessionProjectionStore,
};
pub use project::{
    AuthoringProject, PROJECT_FORMAT, PROJECT_FORMAT_VERSION, ProjectManifest, ReferenceReport,
};
pub use provider::{
    CredentialReference, FixtureProviderTransport, FixtureScript, ProviderCancelDisposition,
    ProviderCapabilities, ProviderExecutionRegistry, ProviderFailure, ProviderFinish,
    ProviderIdentity, ProviderMessage, ProviderRequest, ProviderRequestParams, ProviderResponse,
    ProviderToolCall, ProviderToolDeclaration, ProviderTransport, ProviderTransportBinding,
    RegisteredProviderTransport,
};
pub use provider_adapter::{
    AnthropicStyleProtocolAdapter, ModelProtocolAdapter, ObservationProvenance,
    ObservationProvenanceLog, OpenAiStyleProtocolAdapter, PROVIDER_REQUEST_CONTRACT,
    ProviderCompletionDraft, ProviderExchange, ProviderMemoryRole, ProviderMemorySnapshotBinding,
    ProviderModelConfig, ProviderToolBinding, ProviderTransportModelAdapter,
    ScriptedProtocolTransport, WireTurn, wire_arguments_from_segments,
};
pub use provider_live::{
    GRANT_CONNECT_TIMEOUT, GRANT_COST_CEILING_MICRO_USD, GRANT_CREDENTIAL_ENV,
    GRANT_CREDENTIAL_HANDLE, GRANT_FILE, GRANT_HOST, GRANT_ID, GRANT_MAX_OUTPUT_TOKENS,
    GRANT_MAX_REQUEST_BYTES, GRANT_MAX_REQUESTS, GRANT_MAX_RESPONSE_BYTES,
    GRANT_MAX_VALIDATED_RESPONSE_BYTES, GRANT_MODEL_ID, GRANT_MODEL_VERSION, GRANT_PATH,
    GRANT_PORT, GRANT_PRICE_CAP_MICRO_USD_PER_TOKEN, GRANT_PROVIDER_ID, GRANT_RESPONSE_DEADLINE,
    GRANT_SOURCE_FILE, HttpsError, HttpsReply, LIVE_IMPLEMENTATION_PIN, LatchedScriptedTransport,
    LiveEndpoint, LiveHttpsChannel, LiveHttpsProviderTransport, LiveLatchGate, LiveProviderGrant,
    LiveReceiptRow, LiveRequestLedger, LiveRequestStage, LiveReservation, LiveUsage,
    OpenAiChatCompletionsLiveAdapter, ROUND25_EXPERIMENT_MAX_REQUESTS, RustlsHttpsChannel,
    admit_live_provider_config, extract_usage, grant_credential_present, grant_document_present,
    owner_grant_present,
};
pub use registry::{
    AssemblySnapshot, ComponentBinding, ComponentBudget, ComponentDefinition, ComponentIdentity,
    ComponentRegistry, ConfigField, ImplementationId,
};
pub use runrepo::{
    AdmissionSnapshot, AdvanceView, AttemptView, BudgetView, CancelView, FailedAttemptView,
    InstanceView, IterateTurnTrace, IterationAccounting, IterationEntry, JournalCursor,
    JournalEventView, JournalPage, MAX_RUNS_PER_REPOSITORY, OccurrenceTurnRow, RUN_RECORD_FORMAT,
    RUN_RECORD_FORMAT_VERSION, RUN_STORE_SCOPE, RecordedReplay, RunErrorView, RunHandle,
    RunRepository, RunSummary,
};
pub use scheduler::{CooperativeScheduler, ScheduledState, ScheduledTask, SchedulerReport};
pub use session::{MAX_SESSIONS, SESSION_PROTOCOL, SESSION_PROTOCOL_VERSION, SessionManager};
pub use skill::{
    MAX_SKILL_CONSTRAINT_CALLS, MAX_SKILL_CONSTRAINT_TURNS, MAX_SKILL_DEPENDENCIES,
    MAX_SKILL_TEXT_BYTES, SKILL_FORMAT, SKILL_FORMAT_VERSION, SkillConstraints, SkillDefinition,
    SkillDependencies, SkillLibrary, SkillOrigin, SkillRequirements, parse_skill, skill_to_json,
};
pub use worker::{
    CleanupPendingView, ExecutionFacility, FacilityTotals, FacilityView, Lease, LeaseRefusal,
    LeaseState, MAX_GLOBAL_FACILITIES, MAX_JOB_REQUEST_BYTES, MAX_JOB_RESULT_BYTES,
    MAX_LEASES_PER_RUN, MAX_TOTAL_REQUEST_BYTES, MAX_TOTAL_RESULT_BYTES, MAX_UNSETTLED_JOBS,
    MAX_WORKERS, WORKER_GRANT_ID, WorkerExecutionAuthoritySeal,
};
