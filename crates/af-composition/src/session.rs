//! Long-lived, multi-session runtime over the in-process run repository.
//!
//! A [`SessionManager`] owns several independent [`Session`]s. Each session
//! owns one [`RunRepository`] plus the experimental process memory. The
//! manager is single-threaded and request/response driven: the `af-session`
//! binary feeds it line-delimited JSON over stdio, and the experimental
//! loopback bridge feeds it the same envelope over HTTP. No background work
//! exists between requests.
//!
//! # Wire shape (experimental, not frozen)
//!
//! Request:  `{"request_id": "r1", "op": "run.start", "params": {...}}`
//! Success:  `{"request_id": "r1", "ok": true, "data": {...}}`
//! Failure:  `{"request_id": "r1", "ok": false, "error": {"code": "...", "message": "..."}}`
//!
//! Workflow documents travel inline as JSON objects; the session never opens
//! caller-supplied file paths, so the stdio/HTTP surface has no filesystem
//! read primitive. Sessions are isolated: a run id, journal or memory entry in
//! one session is unreachable from another.

use crate::adapter::ModelAdapter as _;
use crate::agent::SessionState;
use crate::budget::PreDispatchRefusal;
use crate::compile::CompileWorld;
use crate::document::WorkflowDocument;
use crate::durable_run::{
    DurableEffectEntry, DurableFactReceipt, DurableResourceEntry, DurableRunError,
};
use crate::error::CompositionError;
use crate::memory::ExperimentalProcessMemory;
use crate::runrepo::{AdvanceView, JournalCursor, RunRepository};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Maximum concurrently open sessions. Bounded, fail-closed resource limit.
pub const MAX_SESSIONS: usize = 32;
/// Maximum events returned by one journal page over the wire.
pub const MAX_JOURNAL_PAGE: usize = 256;
/// Protocol format token. Not a frozen wire ABI.
pub const SESSION_PROTOCOL: &str = "agentflow.session.experimental";
/// Protocol version. Later versions are separately admitted.
pub const SESSION_PROTOCOL_VERSION: u64 = 1;

/// One interactive session: a run repository, its experimental memory and the
/// agent/adapter runtime for user-defined agent orchestration.
pub struct Session {
    id: String,
    project_id: String,
    repo: RunRepository,
    memory: ExperimentalProcessMemory,
    /// Sealed AFMEM1 authoring assets selected by an explicit local handle.
    memory_assets: BTreeMap<String, crate::MemorySnapshot>,
    /// User proposal resolutions and immutable version conflict checks.
    memory_proposal_book: crate::MemoryProposalBook,
    /// Actual run-bound proposals keyed by full binding id.
    memory_proposals: BTreeMap<String, crate::MemoryProposal>,
    /// Session-aware AFINT1 requests and one-shot follow-up consumption.
    interactions: crate::InteractionManager,
    agent: crate::AgentRuntime,
    /// Owner-authorized versioned AgentSession/Profile projection store.
    projection_store: Option<crate::persistent_session::SessionProjectionStore>,
    /// Cached orchestration bindings keyed by document digest, so an
    /// editor validate→bind→execute flow reuses the sealed identity pin.
    orchestration_bindings: BTreeMap<String, crate::OrchestrationBinding>,
    /// Retained steppable collaboration instances keyed by instance id.
    orchestration_instances: BTreeMap<String, crate::OrchestrationInstance>,
    /// Managed multi-collaboration scheduler over its own retained instances.
    collaboration_supervisor: crate::CollaborationSupervisor,
    /// Shared deferred-effect queue for this session's runs. `None` until the
    /// workbench explicitly enables deferred effects; enabling never changes
    /// handlers of already-started runs.
    deferred_queue: Option<Arc<std::sync::Mutex<crate::adapter::DeferredEffectQueue>>>,
    /// The gate of the Round24 controlled blocking local fixture transport,
    /// when one is registered. Studio visual scenario machinery only.
    live_block_gate: Option<Arc<crate::provider_live::LiveLatchGate>>,
    /// Honest summary of the last shutdown's ownership handling.
    shutdown_summary: Option<Value>,
    closed: bool,
}

impl Session {
    fn new(id: String, project_id: String, world: &CompileWorld) -> Self {
        let mut repo = RunRepository::new(world.clone());
        repo.set_historical_access_context(id.clone(), project_id.clone());
        Self {
            id,
            project_id,
            repo,
            memory: ExperimentalProcessMemory::new(),
            memory_assets: BTreeMap::new(),
            memory_proposal_book: crate::MemoryProposalBook::default(),
            memory_proposals: BTreeMap::new(),
            interactions: crate::InteractionManager::default(),
            agent: crate::AgentRuntime::new(world.clone(), crate::adapter::AdapterRegistry::new()),
            projection_store: None,
            orchestration_bindings: BTreeMap::new(),
            orchestration_instances: BTreeMap::new(),
            collaboration_supervisor: crate::CollaborationSupervisor::new(),
            deferred_queue: None,
            live_block_gate: None,
            shutdown_summary: None,
            closed: false,
        }
    }

    /// Closes only this outer Session's repositories and coordination state.
    /// The process-global Worker facility is deliberately left alive for other
    /// Sessions; [`SessionManager::shutdown`] performs that final global close.
    fn close_resources(&mut self) -> Value {
        if self.closed {
            return self
                .shutdown_summary
                .clone()
                .unwrap_or_else(|| json!({"session_id": self.id, "status": "already_closed"}));
        }
        let mut active_instances = 0usize;
        let mut cancel_requested = 0usize;
        for instance in self.orchestration_instances.values_mut() {
            if instance.is_hibernated() {
                continue;
            }
            if instance.has_active_children() || instance.has_open_reservations() {
                active_instances += 1;
                if instance.cancel().is_ok() {
                    cancel_requested += 1;
                }
            }
        }
        let supervised = self.collaboration_supervisor.list();
        let supervisor_active = supervised
            .iter()
            .filter(|row| {
                row.get("active_children")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    > 0
            })
            .count();
        let supervised_ids = supervised
            .iter()
            .filter_map(|row| {
                row.get("instance_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .collect::<Vec<_>>();
        for instance_id in supervised_ids {
            if self.collaboration_supervisor.cancel(&instance_id).is_ok() {
                cancel_requested += 1;
            }
        }
        self.agent.shutdown();
        self.repo.shutdown();
        self.memory.clear();
        self.closed = true;
        let row = json!({
            "session_id": self.id,
            "status": "closed",
            "active_instances_at_close": active_instances,
            "cancel_requested": cancel_requested,
            "supervisor_active_instances": supervisor_active,
            "handoffs_retained": self.agent.orchestration_handoffs().len(),
            "global_worker_close_requested": false,
            "note": "active owned runs received cooperative cancellation; no clean drain is claimed where reducer turns were not driven",
        });
        self.shutdown_summary = Some(row.clone());
        row
    }
}

/// The process-scoped session boundary. Owns every run store in the process.
pub struct SessionManager {
    world: CompileWorld,
    sessions: BTreeMap<String, Session>,
    sequence: u64,
    closed: bool,
    last_shutdown_summary: Option<Value>,
    /// Operator-selected project root. Client requests name a token under it,
    /// never a path.
    project_root: Option<PathBuf>,
    /// The one explicitly enabled Round28 local MCP host. It is manager-owned
    /// so closing or replacing a Studio session cannot reset its process-wide
    /// call budget or accidentally launch another server.
    mcp_local: Option<crate::mcp_local::McpLocalExperiment>,
    mcp_local_session: Option<String>,
}

impl SessionManager {
    /// Loads the compile world and opens an empty manager.
    ///
    /// # Errors
    /// [`CompositionError`] when the compile world cannot be loaded.
    pub fn load() -> Result<Self, CompositionError> {
        Ok(Self {
            world: CompileWorld::load()?,
            sessions: BTreeMap::new(),
            sequence: 0,
            closed: false,
            last_shutdown_summary: None,
            project_root: None,
            mcp_local: None,
            mcp_local_session: None,
        })
    }

    /// Sets the only directory project ops may touch. The client cannot
    /// replace this with a request path.
    ///
    /// # Errors
    /// [`CompositionError`] when `root` is not a directory.
    pub fn set_project_root(&mut self, root: impl AsRef<Path>) -> Result<(), CompositionError> {
        let root = root.as_ref();
        if !root.is_dir() {
            return Err(CompositionError::new(
                "studio_project_unconfigured",
                format!("{} is not a directory", root.display()),
            ));
        }
        let canonical = root.canonicalize().map_err(|error| {
            CompositionError::new(
                "studio_project_unconfigured",
                format!("{}: {error}", root.display()),
            )
        })?;
        if let Ok((formal, _)) = crate::durable_takeover::active_host_root_path()
            && (canonical.starts_with(&formal) || formal.starts_with(&canonical))
        {
            return Err(CompositionError::new(
                "studio_project_root_forbidden",
                "project root must not overlap the formal R32 approved host root",
            ));
        }
        if let Ok(r31_root) = crate::durable_takeover::readonly_r31_root_path()
            && (canonical.starts_with(&r31_root) || r31_root.starts_with(&canonical))
        {
            return Err(CompositionError::new(
                "studio_project_root_forbidden",
                "project root must not overlap the Round31 durable root",
            ));
        }
        self.project_root = Some(canonical);
        Ok(())
    }

    /// Whether [`SessionManager::shutdown`] closed the manager.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Closes every session, releasing every held store. Retained
    /// collaboration instances follow the same ownership rule as explicit
    /// close: each one that still owns active children or open reservations
    /// gets a cancellation request before the runtime shuts down, and the
    /// honest outcome (drained here, or only cancellation-requested at
    /// repository level) is recorded in a retrievable summary rather than
    /// reported as a clean release.
    pub fn shutdown(&mut self) {
        let mut summary = Vec::new();
        for session in self.sessions.values_mut() {
            summary.push(session.close_resources());
        }
        let worker_facility = match crate::ExecutionFacility::global_checked() {
            Ok(Some(facility)) => {
                let cleanup = facility.close(3_000);
                let view = facility.view();
                json!({
                    "global_close_requested": true,
                    "fully_shutdown": facility.is_fully_shutdown(),
                    "cleanup_pending": cleanup.is_some(),
                    "facility_observation_available": view.observation_available,
                    "queued_leases": view.queued_leases,
                    "executing_leases": view.executing_leases,
                    "completed_undrained": view.completed_undrained,
                    "unsettled_jobs": view.unsettled_jobs,
                    "exited_workers": view.exited_workers,
                    "detached_workers": view.detached_workers,
                })
            }
            Ok(None) => Value::Null,
            Err(error) => json!({
                "global_close_requested": false,
                "fully_shutdown": false,
                "cleanup_pending": true,
                "error_code": error.code(),
                "detail": error.to_string(),
            }),
        };
        let mcp_local = self.mcp_local.as_ref().map(|host| match host.shutdown() {
            Ok(status) => status,
            Err(failure) => serde_json::json!({
                "grant_id": crate::mcp_local::ROUND28_MCP_GRANT_ID,
                "closed": true,
                "clean_exit": false,
                "error_code": failure.code(),
            }),
        });
        self.closed = true;
        self.last_shutdown_summary = Some(serde_json::json!({
            "sessions": summary,
            "mcp_local": mcp_local,
            "worker_facility": worker_facility,
        }));
    }

    /// Read-only evidence of the last shutdown's ownership handling.
    #[must_use]
    pub fn last_shutdown_summary(&self) -> Option<&Value> {
        self.last_shutdown_summary.as_ref()
    }

    /// Round38 shutdown supervision manifest: the collaboration exit facts
    /// the supervising launcher needs after REALLY reaping this host process.
    /// Only hibernated durable collaborations with a complete committed
    /// owner/release pair appear. The facts carry no authority — the
    /// supervisor re-verifies the disk store before recording any receipt.
    #[must_use]
    pub fn collab_supervision_manifest(&self) -> Vec<Value> {
        let mut facts = Vec::new();
        for session in self.sessions.values() {
            for instance in session.orchestration_instances.values() {
                if let Some(fact) = instance.collab_supervision_fact() {
                    facts.push(fact);
                }
            }
        }
        facts
    }

    /// Dispatches one request envelope to a typed response envelope.
    #[must_use]
    pub fn dispatch(&mut self, request: &Value) -> Value {
        let request_id = request
            .get("request_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let Some(op) = request.get("op").and_then(Value::as_str) else {
            return envelope_error(&request_id, "request_rejected", "missing string op");
        };
        let params = request
            .get("params")
            .cloned()
            .unwrap_or(Value::Object(Map::new()));
        let result = match op {
            "ping" => Ok(serde_json::json!({
                "protocol": SESSION_PROTOCOL,
                "protocol_version": SESSION_PROTOCOL_VERSION,
                "pong": true,
            })),
            "session.create" => self.session_create(&params),
            "session.list" => self.session_list(),
            "session.get" => self.session_get(&params),
            "session.close" => self.session_close(&params),
            "workflow.validate" => self.workflow_validate(&params),
            "workflow.compile" => self.workflow_compile(&params),
            "component.describe" => self.component_describe(&params),
            "component.list" => self.component_list(&params),
            "module.list" => self.module_list(&params),
            "module.expand" => self.module_expand(&params),
            "registry.snapshot" => self.registry_snapshot(&params),
            "harness.templates" => Ok(crate::harness_template::harness_template_catalog()),
            "harness.instantiate" => harness_instantiate(&params),
            "module.seal" => module_seal(&params),
            "skill.seal" => skill_seal(&params),
            "skill.list" => self.skill_list(&params),
            "skill.occurrences" => self.skill_occurrences(&params),
            "run.prepare" => self.run_prepare(&params),
            "run.start_driver" => self.run_start_driver(&params),
            "run.start" => self.run_start(&params),
            "run.advance" => self.run_advance(&params),
            "run.cancel" => self.run_cancel(&params),
            "run.list" => self.run_list(&params),
            "run.status" => self.run_status(&params),
            "run.terminal" => self.run_terminal(&params),
            "run.outputs" => self.run_outputs(&params),
            "run.errors" => self.run_errors(&params),
            "run.instances" => self.run_instances(&params),
            "run.attempts" => self.run_attempts(&params),
            "run.journal" => self.run_journal(&params),
            "run.cancellation" => self.run_cancellation(&params),
            "run.budget" => self.run_budget(&params),
            "run.report" => self.run_report(&params),
            "run.replay_existing" => self.run_replay_existing(&params),
            "run.export_bundle" => self.run_export_bundle(&params),
            "run.record" => self.run_record(&params),
            "run.durable.enable" => self.run_durable_enable(&params),
            "run.durable" => self.run_durable(&params),
            "run.durable.facts" => self.run_durable_facts(&params),
            "run.durable.view" => self.run_durable_view(&params),
            "run.durable.grant" => {
                self.with_history_authority(&params, Self::run_durable_grant)
            }
            "run.durable.replay" => {
                self.with_history_authority(&params, Self::run_durable_replay)
            }
            "run.durable.reclaim" => self.run_durable_reclaim(&params),
            "run.durable.resource" => self.run_durable_resource(&params),
            "run.durable.effect" => self.run_durable_effect(&params),
            "run.r32.prepare" => self.run_r32_prepare(&params),
            "run.r32.start" => self.run_r32_start(&params),
            "run.r32.status" => self.run_r32_status(&params),
            "run.r32.grant" => self.run_r32_grant(&params),
            "run.r32.takeover" => self.run_r32_takeover(&params),
            "run.r32.close" => self.run_r32_close(&params),
            "memory.put" => self.memory_put(&params),
            "memory.get" => self.memory_get(&params),
            "memory.window" => self.memory_window(&params),
            "memory.clear" => self.memory_clear(&params),
            "memory.snapshot.seal" => self.memory_snapshot_seal(&params),
            "memory.snapshot.get" => self.memory_snapshot_get(&params),
            "memory.proposal.bind" => self.memory_proposal_bind(&params),
            "memory.proposal.resolve" => self.memory_proposal_resolve(&params),
            "memory.proposal.list" => self.memory_proposal_list(&params),
            "interaction.register" => self.interaction_register(&params),
            "interaction.resolve" => self.interaction_resolve(&params),
            "interaction.cancel" => self.interaction_cancel(&params),
            "interaction.consume" => self.interaction_consume(&params),
            "agent.registry.bootstrap" => self.agent_bootstrap(&params),
            "agent.registry.snapshot" => self.agent_registry_snapshot(&params),
            "agent.definition.register" => self.agent_definition_register(&params),
            "agent.instantiate" => self.agent_instantiate(&params),
            "agent.session.open" => self.agent_session_open(&params),
            "agent.session.hibernate" => self.agent_session_hibernate(&params),
            "agent.session.reopen" => self.agent_session_reopen(&params),
            "agent.session.close" => self.agent_session_close(&params),
            "agent.task.submit" => self.agent_task_submit(&params),
            "agent.task.run" => self.agent_task_run(&params),
            "agent.task.recover" => self.agent_task_recover(&params),
            "agent.task.advance" => self.agent_task_advance(&params),
            "agent.task.cancel" => self.agent_task_cancel(&params),
            "agent.run.report" => self.agent_run_report(&params),
            "agent.run.journal" => self.agent_run_journal(&params),
            "agent.run.replay_existing" => self.agent_run_replay(&params),
            "agent.conversation" => self.agent_conversation(&params),
            "agent.delegations" => self.agent_delegations(&params),
            "agent.collab.route" => self.agent_collab_route(&params),
            "agent.task.resume" => self.agent_task_resume(&params),
            "agent.task.followup" => self.agent_task_followup(&params),
            "agent.task.wait_reason" => self.agent_task_wait_reason(&params),
            "agent.task.observation" => self.agent_task_observation(&params),
            "agent.session.wait_state" => self.agent_session_wait_state(&params),
            "agent.management.view" => self.agent_management_view(&params),
            "agent.orchestration.validate" => self.agent_orch_validate(&params),
            "agent.orchestration.bind" => self.agent_orch_bind(&params),
            "agent.orchestration.execute" => self.agent_orch_execute(&params),
            "agent.orchestration.instance.prepare" => self.agent_orch_instance_prepare(&params),
            "agent.orchestration.instance.start" => self.agent_orch_instance_start(&params),
            "agent.orchestration.instance.advance" => self.agent_orch_instance_advance(&params),
            "agent.orchestration.instance.inspect" => self.agent_orch_instance_inspect(&params),
            "agent.orchestration.instance.list" => self.agent_orch_instance_list(&params),
            "agent.orchestration.instance.cancel" => self.agent_orch_instance_cancel(&params),
            "agent.orchestration.instance.close" => self.agent_orch_instance_close(&params),
            "agent.orchestration.instance.observe" => self.agent_orch_instance_observe(&params),
            "agent.orchestration.instance.snapshot" => self.agent_orch_instance_snapshot(&params),
            "agent.orchestration.durable.prepare" => self.agent_orch_durable_prepare(&params),
            "agent.orchestration.durable.start" => self.agent_orch_durable_start(&params),
            "agent.orchestration.durable.advance" => self.agent_orch_durable_advance(&params),
            "agent.orchestration.durable.hibernate" => self.agent_orch_durable_hibernate(&params),
            "agent.orchestration.durable.status" => self.agent_orch_durable_status(&params),
            "agent.orchestration.durable.list" => self.agent_orch_durable_list(&params),
            "agent.orchestration.durable.restore" => self.agent_orch_durable_restore(&params),
            "agent.orchestration.durable.cancel" => self.agent_orch_durable_cancel(&params),
            "agent.orchestration.durable.close" => self.agent_orch_durable_close(&params),
            "agent.orchestration.durable.arm_fault" => self.agent_orch_durable_arm_fault(&params),
            "agent.orchestration.supervisor.prepare" => self.agent_supervisor_prepare(&params),
            "agent.orchestration.supervisor.start" => self.agent_supervisor_start(&params),
            "agent.orchestration.supervisor.advance" => self.agent_supervisor_advance(&params),
            "agent.orchestration.supervisor.run_round" => self.agent_supervisor_run_round(&params),
            "agent.orchestration.supervisor.cancel" => self.agent_supervisor_cancel(&params),
            "agent.orchestration.supervisor.close" => self.agent_supervisor_close(&params),
            "agent.orchestration.supervisor.list" => self.agent_supervisor_list(&params),
            "agent.orchestration.supervisor.history" => self.agent_supervisor_history(&params),
            "agent.orchestration.supervisor.observe" => self.agent_supervisor_observe(&params),
            "agent.orchestration.supervisor.snapshot" => self.agent_supervisor_snapshot(&params),
            "agent.orchestration.handoff.list" => self.agent_orch_handoff_list(&params),
            "agent.orchestration.handoff.take" => self.agent_orch_handoff_take(&params),
            "studio.profile.register" => self.studio_profile_register(&params),
            "studio.profile.list" => self.studio_profile_list(&params),
            "extension.model.register" => self.extension_model_register(&params),
            "extension.provider.register" => self.extension_provider_register(&params),
            "extension.provider.transport.register" => {
                self.extension_provider_transport_register(&params)
            }
            "extension.provider.model.bind" => self.extension_provider_model_bind(&params),
            "extension.provider.transport.list" => self.extension_provider_transport_list(&params),
            "extension.provider.exchange.list" => self.extension_provider_exchange_list(&params),
            "extension.provider.list" => self.extension_provider_list(&params),
            "extension.tool.define" => self.extension_tool_define(&params),
            "extension.tool.list" => self.extension_tool_list(&params),
            "studio.tool.local.register" => self.studio_tool_local_register(&params),
            "studio.mcp.local.register" => self.studio_mcp_local_register(&params),
            "studio.mcp.local.status" => self.studio_mcp_local_status(&params),
            "studio.mcp.local.shutdown" => self.studio_mcp_local_shutdown(&params),
            "agent.run.calls" => self.agent_run_calls(&params),
            "studio.harness.assemble" => self.studio_harness_assemble(&params),
            "studio.harness.trace" => self.studio_harness_trace(&params),
            "studio.instance.seal" => self.studio_instance_seal(&params),
            "studio.workspace.prepare" => self.studio_workspace_prepare(&params),
            "studio.project.create" => self.studio_project_create(&params),
            "studio.project.open" => self.studio_project_open(&params),
            "studio.project.save" => self.studio_project_save(&params),
            "studio.project.read" => self.studio_project_read(&params),
            "studio.project.list" => self.studio_project_list(&params),
            "studio.project.save_runtime" => self.studio_project_save_runtime(&params),
            "studio.project.restore" => self.studio_project_restore(&params),
            "studio.project.export" => self.studio_project_export(&params),
            "studio.project.import" => self.studio_project_import(&params),
            "studio.effect.enable" => self.studio_effect_enable(&params),
            "studio.effect.host" => self.studio_effect_host(&params),
            "studio.worker.enable" => self.studio_worker_enable(&params),
            "studio.worker.facility" => self.studio_worker_facility(&params),
            "studio.diagnostics.export" => self.studio_diagnostics_export(&params),
            "studio.liveprovider.status" => self.studio_liveprovider_status(&params),
            "studio.liveprovider.enable" => self.studio_liveprovider_enable(&params),
            "studio.liveprovider.register_blocking_fixture" => {
                self.studio_liveprovider_register_blocking(&params)
            }
            "studio.liveprovider.release_blocking_fixture" => {
                self.studio_liveprovider_release_blocking(&params)
            }
            "studio.effect.pending" => self.studio_effect_pending(&params),
            "studio.effect.pending_for_instance" => {
                self.studio_effect_pending_for_instance(&params)
            }
            "studio.effect.deliver" => self.studio_effect_deliver(&params),
            "studio.effect.complete" => self.studio_effect_complete(&params),
            "studio.effect.settle" => self.studio_effect_settle(&params),
            "studio.effect.ready_after" => self.studio_effect_ready_after(&params),
            "studio.effect.settle_all" => self.studio_effect_settle_all(&params),
            "studio.effect.automatic_advance" => self.studio_effect_automatic_advance(&params),
            "studio.effect.delivery_log" => self.studio_effect_delivery_log(&params),
            "studio.effect.time_decisions" => self.studio_effect_time_decisions(&params),
            "studio.effect.origins" => self.studio_effect_origins(&params),
            "studio.effect.close" => self.studio_effect_close(&params),
            "studio.effect.resolve_recovery" => self.studio_effect_resolve_recovery(&params),
            "shutdown" => {
                self.shutdown();
                Ok(serde_json::json!({"closed": true}))
            }
            other => Err(CompositionError::new(
                "unknown_op",
                format!("op {other} is not part of the session protocol"),
            )),
        };
        match result {
            Ok(data) => serde_json::json!({
                "request_id": request_id,
                "ok": true,
                "data": data,
            }),
            Err(error) => envelope_error(&request_id, error.code(), error.message()),
        }
    }

    fn session_create(&mut self, params: &Value) -> Result<Value, CompositionError> {
        self.ensure_open()?;
        if self.sessions.len() >= MAX_SESSIONS {
            return Err(CompositionError::new(
                "session_capacity_reached",
                format!("a manager holds at most {MAX_SESSIONS} sessions"),
            ));
        }
        let id = if let Some(id) = params.get("session_id").and_then(Value::as_str) {
            let id = id.trim();
            if id.is_empty() {
                return Err(CompositionError::new(
                    "session_id_rejected",
                    "an explicit session id must not be empty",
                ));
            }
            if self.sessions.contains_key(id) {
                return Err(CompositionError::new(
                    "duplicate_session",
                    format!("session {id} already exists"),
                ));
            }
            id.to_owned()
        } else {
            self.sequence += 1;
            format!("session-{:04}", self.sequence)
        };
        let project_id = params
            .get("project_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("studio-default-project")
            .to_owned();
        let session = Session::new(id.clone(), project_id.clone(), &self.world);
        self.sessions.insert(id.clone(), session);
        Ok(serde_json::json!({"session_id": id, "project_id": project_id, "status": "open"}))
    }

    #[allow(clippy::unnecessary_wraps)]
    fn session_list(&self) -> Result<Value, CompositionError> {
        let rows = self
            .sessions
            .values()
            .map(|session| {
                serde_json::json!({
                    "session_id": session.id,
                    "status": if session.closed { "closed" } else { "open" },
                    "runs": session.repo.len(),
                    "memory_entries": session.memory.len(),
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({"sessions": rows}))
    }
    fn session_get(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        Ok(serde_json::json!({
            "session_id": session.id,
            "project_id": session.project_id,
            "status": if session.closed { "closed" } else { "open" },
            "runs": session.repo.len(),
            "memory_entries": session.memory.len(),
        }))
    }

    fn session_close(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let id = required_str(params, "session_id")?;
        let Some(session) = self.sessions.get_mut(&id) else {
            return Err(unknown_session(&id));
        };
        let summary = session.close_resources();
        Ok(serde_json::json!({
            "session_id": id,
            "status": "closed",
            "resources": summary,
        }))
    }

    #[allow(clippy::unused_self)]
    fn workflow_validate(&self, params: &Value) -> Result<Value, CompositionError> {
        let document = parse_document(params)?;
        document.composition.validate()?;
        let diagnostics = crate::diagnose(&document.composition);
        if !diagnostics.is_empty() {
            return Err(CompositionError::new(
                "workflow_diagnostic",
                diagnostics
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
        }
        Ok(serde_json::json!({
            "valid": true,
            "name": document.composition.name,
            "budgets": document.budgets.to_json(),
        }))
    }

    fn workflow_compile(&self, params: &Value) -> Result<Value, CompositionError> {
        let document = parse_document(params)?;
        let admission = crate::inspect_document(&self.world, &document)?;
        Ok(serde_json::json!({
            "compiled": true,
            "publish_gate_closed": true,
            "plan_digest_hex": admission.plan_digest_hex(),
            "ir_digest_hex": admission.ir_digest_hex(),
            "lock_graph_digest_hex": admission.lock_graph_digest_hex(),
            "invocation_policy_digest": admission.invocation_policy_digest(),
            "reducer_revision": admission.reducer_revision(),
            "semantics_version": admission.semantics_version(),
            "component_contract_pins": admission.component_contract_pins(),
            "resolution_snapshot": admission.resolution_snapshot(),
            "max_task_attempts": admission.max_task_attempts(),
        }))
    }

    #[allow(clippy::unused_self)]
    fn component_describe(&self, params: &Value) -> Result<Value, CompositionError> {
        let document = parse_document(params)?;
        let name = required_str(params, "component")?;
        crate::component_descriptor(&document, &name)
    }

    #[allow(clippy::unused_self)]
    fn component_list(&self, params: &Value) -> Result<Value, CompositionError> {
        let document = parse_document(params)?;
        Ok(serde_json::json!({
            "components": crate::component_descriptors(&document),
        }))
    }

    #[allow(clippy::unused_self)]
    fn module_list(&self, params: &Value) -> Result<Value, CompositionError> {
        let document = parse_document(params)?;
        let modules: Vec<Value> = document
            .modules
            .iter()
            .map(|module| {
                serde_json::json!({
                    "id": module.id,
                    "version": module.version,
                    "digest": module.digest_hex(),
                    "inputs": module.inputs.iter().map(|port| serde_json::json!({
                        "name": port.name, "value_type": port.value_type, "required": port.required,
                    })).collect::<Vec<_>>(),
                    "outputs": module.outputs.iter().map(|port| serde_json::json!({
                        "name": port.name, "value_type": port.value_type,
                    })).collect::<Vec<_>>(),
                    "capabilities": module.capabilities,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "modules": modules,
            "instances": document.provenance.as_ref().map_or(
                serde_json::json!([]),
                |provenance| provenance.to_json()["instances"].clone(),
            ),
            "binding_digest": document.module_binding_digest,
        }))
    }

    #[allow(clippy::unused_self)]
    fn module_expand(&self, params: &Value) -> Result<Value, CompositionError> {
        let document = parse_document(params)?;
        let Some(provenance) = &document.provenance else {
            return Ok(serde_json::json!({
                "modules": 0,
                "note": "plain native workflow, no module expansion",
            }));
        };
        Ok(serde_json::json!({
            "provenance": provenance.to_json(),
            "binding_digest": document.module_binding_digest,
            "flattened_nodes": document.composition.nodes.len(),
            "flattened_edges": document.composition.edges.len(),
        }))
    }

    #[allow(clippy::unused_self)]
    fn skill_list(&self, params: &Value) -> Result<Value, CompositionError> {
        let document = parse_document(params)?;
        let mut library = crate::skill::SkillLibrary::new();
        for skill in &document.skills {
            library.register(skill.clone())?;
        }
        let rows: Vec<Value> = document
            .skills
            .iter()
            .map(|skill| {
                serde_json::json!({
                    "id": skill.id,
                    "version": skill.version,
                    "name": skill.name,
                    "description": skill.description,
                    "purpose": skill.purpose,
                    "module_digest": skill.module.digest_hex(),
                    "inputs": skill.module.inputs.iter().map(|port| serde_json::json!({
                        "name": port.name, "value_type": port.value_type, "required": port.required,
                    })).collect::<Vec<_>>(),
                    "outputs": skill.module.outputs.iter().map(|port| serde_json::json!({
                        "name": port.name, "value_type": port.value_type,
                    })).collect::<Vec<_>>(),
                    "params": skill.module.params.iter().map(|param| serde_json::json!({
                        "name": param.name, "value_type": param.value_type, "default": param.default,
                    })).collect::<Vec<_>>(),
                    "requirements": {
                        "models": skill.requirements.models,
                        "tools": skill.requirements.tools,
                        "capabilities": skill.requirements.capabilities,
                    },
                    "dependencies": {
                        "prompt": skill.dependencies.prompt,
                        "context": skill.dependencies.context,
                        "memory": skill.dependencies.memory,
                    },
                    "constraints": {
                        "max_turns": skill.constraints.max_turns,
                        "max_model_calls": skill.constraints.max_model_calls,
                        "max_tool_calls": skill.constraints.max_tool_calls,
                        "effects": skill.constraints.effects,
                    },
                    "failure_outputs": skill.failure_outputs,
                    "origin": skill.origin.as_ref().map(|origin| serde_json::json!({
                        "document": origin.document,
                        "nodes": origin.nodes,
                    })),
                })
            })
            .collect();
        let references: Vec<Value> = library
            .reference_map()
            .into_iter()
            .map(|(skill, referenced)| {
                serde_json::json!({
                    "skill": skill,
                    "references": referenced.into_iter().collect::<Vec<_>>(),
                })
            })
            .collect();
        Ok(serde_json::json!({
            "skills": rows,
            "references": references,
            "skill_binding_digest": document.skill_binding_digest,
        }))
    }

    fn skill_occurrences(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        // A collaboration child run lives in the AgentRuntime repository;
        // a plain workflow run lives in the composition repository. Both are
        // read through their existing stores without copying any facts.
        let repository = if session.repo.document_of(&run_id).is_ok() {
            &session.repo
        } else {
            session.agent.repository()
        };
        let document = repository.document_of(&run_id)?;
        let Some(provenance) = &document.provenance else {
            return Ok(serde_json::json!({
                "skills": [],
                "note": "plain native workflow, no skill occurrences",
            }));
        };
        let report = repository.report(&run_id)?;
        let budget = repository.budget_view(&run_id)?;
        let adapter_calls = session.agent.adapter_calls_for_run(&run_id);
        let ownership = session.agent.session_ids().find_map(|agent_session_id| {
            let agent_session = session.agent.session(agent_session_id)?;
            let task = agent_session.tasks.get(&run_id)?;
            let instance = session.agent.instance(&agent_session.instance_id)?;
            Some(serde_json::json!({
                "agent_session": agent_session.session_id,
                "instance_id": instance.instance_id,
                "instance_name": instance.name,
                "definition_id": instance.definition_id,
                "definition_version": instance.version,
                "definition_digest": instance.definition_digest,
                "adapter_digest": instance.adapter_snapshot.adapter_digest,
                "profile_digest": instance.profile_seal.as_ref().map(|seal| seal.digest.clone()),
                "task_status": task.status,
                "task_terminal": task.terminal,
                "task_error": task.error,
            }))
        });
        let r32_effects = match repository.durable_facts(&run_id) {
            Ok(facts) => {
                crate::durable_takeover::verify_r32_facts(&run_id, &facts)
                    .map_err(DurableRunError::into_composition_error)?
                    .effects
            }
            Err(_) => Vec::new(),
        };
        let pin_instance = ownership
            .as_ref()
            .and_then(|row| row.get("instance_id"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let mut rows = Vec::new();
        for instance in &provenance.instances {
            let Some(skill) = document.skills.iter().find(|skill| {
                skill.module.id == instance.module && skill.module.version == instance.version
            }) else {
                continue;
            };
            let prefix = format!("{}{}", instance.instance_id, crate::module::INSTANCE_SEP);
            let invocations = report
                .invocations
                .iter()
                .filter(|invocation| invocation.node_id.starts_with(&prefix))
                .collect::<Vec<_>>();
            let model_calls = invocations.iter().filter(|row| row.role == "agent").count();
            let tool_calls = invocations.iter().filter(|row| row.role == "tool").count();
            let failures = invocations
                .iter()
                .filter(|row| row.outcome != "succeeded")
                .count();
            let occurrences = invocations
                .iter()
                .map(|invocation| -> Result<Value, CompositionError> {
                    let adapter = adapter_calls.iter().find(|call| {
                        call.occurrence.as_str() == invocation.occurrence.as_str()
                            && call.component.as_str() == invocation.component.as_str()
                            && call.attempt == invocation.attempt
                            && call.outcome != "deferred_dispatch"
                    });
                    let adapter_json = if let Some(call) = adapter {
                        json!({
                            "adapter_id": call.adapter_id,
                            "implementation_digest": call.implementation_digest,
                            "kind": call.kind,
                            "request_digest": call.request_digest,
                            "profile_digest": call.profile_digest,
                            "tool_definition": call.tool_definition.as_ref().map(crate::extension::ToolDefinitionPin::canonical_json),
                            "outcome": call.outcome,
                        })
                    } else if let Some(effect) = r32_effects.iter().find(|effect| {
                        effect.phase == "receipt"
                            && effect.occurrence == invocation.occurrence
                            && effect.attempt == invocation.attempt
                    }) {
                        let pin = if let Some(instance_id) = pin_instance.as_deref() {
                            session.agent.tool_pin_for_instance(instance_id, &invocation.component)?
                        } else {
                            None
                        };
                        json!({
                            "adapter_id": effect.adapter_id,
                            "implementation_digest": effect.implementation_digest,
                            "kind": if invocation.role == "agent" { "model" } else { "tool" },
                            "request_digest": effect.request_digest_hex,
                            "profile_digest": (!effect.profile_digest.is_empty()).then_some(&effect.profile_digest),
                            "tool_definition": pin.as_ref().map(crate::extension::ToolDefinitionPin::canonical_json),
                            "outcome": if effect.outcome == "SUCCEEDED" {
                                if invocation.role == "agent" { "action" } else { "observation" }
                            } else {
                                effect.outcome.as_str()
                            },
                        })
                    } else {
                        Value::Null
                    };
                    Ok(serde_json::json!({
                        "occurrence": invocation.occurrence,
                        "node": invocation.node_id,
                        "opcode": "invoke",
                        "lifecycle": "terminal",
                        "outcome": invocation.outcome,
                        "component": invocation.component,
                        "role": invocation.role,
                        "attempt": invocation.attempt,
                        "inputs": invocation.inputs,
                        "output": invocation.handler_output,
                        "failure": invocation.failure,
                        "adapter": adapter_json,
                        "origin": provenance.origin_of(&invocation.node_id).map(|origin| serde_json::json!({
                            "module": origin.origin_module,
                            "node": origin.origin_node,
                            "instance_path": origin.instance_path,
                        })),
                    }))
                })
                .collect::<Result<Vec<_>, CompositionError>>()?;
            rows.push(serde_json::json!({
                "skill": skill.ref_token(),
                "module_digest": instance.digest,
                "contract_digest": instance.skill_digest,
                "occurrence": instance.instance_id,
                "path": instance.path,
                "ordinal": instance.ordinal,
                "params": instance.bindings,
                "run_terminal": report.workflow_outcome,
                "budget": {
                    "model_calls": model_calls,
                    "tool_calls": tool_calls,
                    "invocations": invocations.len(),
                    "failures": failures,
                },
                "instances": occurrences,
            }));
        }
        rows.sort_by(|left, right| {
            left["occurrence"]
                .as_str()
                .cmp(&right["occurrence"].as_str())
        });
        Ok(serde_json::json!({
            "run_id": run_id,
            "terminal": report.workflow_outcome,
            "recovery_matches": report.recovery_matches,
            "agent": ownership,
            "budget": {
                "model_calls": budget.observation.model_calls,
                "tool_calls": budget.observation.tool_calls,
                "invocations": budget.observation.invocations,
                "loop_iterations": budget.observation.loop_iterations,
                "retry_occurrences": budget.observation.retry_occurrences,
                "refusals": budget.refusals.iter().map(refusal_json).collect::<Vec<_>>(),
            },
            "skills": rows,
        }))
    }

    #[allow(clippy::unused_self)]
    fn registry_snapshot(&self, params: &Value) -> Result<Value, CompositionError> {
        let document = parse_document(params)?;
        let snapshot = crate::document::assembly_snapshot(&document)?;
        Ok(snapshot.to_json())
    }

    fn run_prepare(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (id, session) = self.session_mut(params)?;
        let document = parse_document(params)?;
        let inputs = parse_inputs(params)?;
        let run_id = optional_str(params, "run_id")?;
        let handle = session
            .repo
            .prepare_run(&document, &inputs, run_id.as_deref())?;
        Ok(serde_json::json!({
            "session_id": id,
            "run_id": handle.run_id,
            "workflow": handle.workflow,
            "status": handle.status,
        }))
    }

    fn run_start_driver(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (id, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        let handle = session.repo.start_driver(&run_id)?;
        Ok(serde_json::json!({
            "session_id": id,
            "run_id": handle.run_id,
            "workflow": handle.workflow,
            "status": handle.status,
        }))
    }

    fn run_start(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (id, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        let handle = session.repo.start_run(&run_id)?;
        Ok(serde_json::json!({
            "session_id": id,
            "run_id": handle.run_id,
            "workflow": handle.workflow,
            "status": handle.status,
            "terminal": session.repo.terminal_of(&run_id)?,
        }))
    }

    fn run_advance(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (id, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        let max_turns = params.get("max_turns").map_or(Ok(1u32), |value| {
            value
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .filter(|number| *number >= 1)
                .ok_or_else(|| {
                    CompositionError::new(
                        "request_rejected",
                        "max_turns must be a positive integer",
                    )
                })
        })?;
        let view: AdvanceView = session.repo.advance_run(&run_id, max_turns)?;
        let evidence = if session.projection_store.is_some() {
            let revision = Self::persist_profile_budget_for_run(session, Some(&run_id))?;
            let _ = Self::save_loaded_agent_projections(session, None)?;
            revision
        } else {
            None
        };
        Ok(serde_json::json!({
            "session_id": id,
            "run_id": view.run_id,
            "status": view.status,
            "turns_driven": view.turns_driven,
            "terminal": view.terminal,
            "turn_cap_reached": view.turn_cap_reached,
            "skill_turn_caps": view.skill_turn_caps,
            "skill_turn_usage": view.skill_turn_usage,
            "skill_occurrence_turn_usage": view.skill_occurrence_turn_usage,
            "refusals": view.refusals.iter().map(refusal_json).collect::<Vec<_>>(),
            "profile_budget_revision": evidence,
        }))
    }

    fn run_cancel(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (id, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        let view = session.repo.cancel_run(&run_id)?;
        Ok(serde_json::json!({
            "session_id": id,
            "run_id": view.run_id,
            "status": view.status,
            "terminal": view.terminal,
            "turns_driven": view.turns_driven,
        }))
    }

    fn run_list(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let rows = session
            .repo
            .list_runs()
            .into_iter()
            .map(|summary| {
                serde_json::json!({
                    "run_id": summary.run_id,
                    "workflow": summary.workflow,
                    "status": summary.status,
                    "terminal": summary.terminal,
                    "turns": summary.turns,
                    "handler_calls": summary.handler_calls,
                    "plan_digest_hex": summary.plan_digest_hex,
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({"runs": rows}))
    }

    fn run_status(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        // A collaboration child run lives in the agent repository; a plain
        // run lives in the composition session store. Read whichever store
        // already has the run; this never copies events across stores.
        let (status, terminal) = if session.repo.status_of(&run_id).is_ok() {
            (
                session.repo.status_of(&run_id)?,
                session.repo.terminal_of(&run_id)?,
            )
        } else {
            let repo = session.agent.repository();
            (repo.status_of(&run_id)?, repo.terminal_of(&run_id)?)
        };
        Ok(serde_json::json!({
            "run_id": run_id,
            "status": status,
            "terminal": terminal,
        }))
    }

    fn run_terminal(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let terminal = if session.repo.terminal_of(&run_id).is_ok() {
            session.repo.terminal_of(&run_id)?
        } else {
            session.agent.repository().terminal_of(&run_id)?
        };
        Ok(serde_json::json!({
            "run_id": run_id,
            "terminal": terminal,
        }))
    }

    fn run_outputs(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let (outputs, results) = if session.repo.outputs(&run_id).is_ok() {
            session.repo.outputs(&run_id)?
        } else {
            session.agent.repository().outputs(&run_id)?
        };
        Ok(serde_json::json!({
            "outputs": outputs.iter().map(|output| serde_json::json!({
                "node_id": output.node_id,
                "occurrence": output.occurrence,
                "slot": output.slot,
                "value": output.value,
            })).collect::<Vec<_>>(),
            "workflow_results": results.iter().map(|result| serde_json::json!({
                "name": result.name,
                "value": result.value,
                "error": result.error,
                "replay_value": result.replay_value,
            })).collect::<Vec<_>>(),
        }))
    }

    fn run_errors(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        // A collaboration child run lives in the agent repository; a plain
        // run lives in the composition session store. Read whichever store
        // already has the run; this never copies events across stores.
        let view = if session.repo.errors(&run_id).is_ok() {
            session.repo.errors(&run_id)?
        } else {
            session.agent.repository().errors(&run_id)?
        };
        Ok(serde_json::json!({
            "terminal": view.terminal,
            "failed_attempts": view.failed_attempts.iter().map(|attempt| serde_json::json!({
                "node_id": attempt.node_id,
                "component": attempt.component,
                "role": attempt.role,
                "attempt": attempt.attempt,
                "failure": attempt.failure,
            })).collect::<Vec<_>>(),
            "recovery_error": view.recovery_error,
            "instance_failures": view.instance_failures,
        }))
    }

    fn run_instances(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let rows = session
            .repo
            .instances(&run_id)?
            .into_iter()
            .map(|view| {
                serde_json::json!({
                    "occurrence": view.occurrence,
                    "opcode": view.opcode,
                    "lifecycle": view.lifecycle,
                    "outcome": view.outcome,
                    "parent": view.parent,
                    "created_seq": view.created_seq,
                    "cancel_requested": view.cancel_requested,
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({"instances": rows}))
    }

    fn run_attempts(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let rows = session
            .repo
            .attempts(&run_id)?
            .into_iter()
            .map(|view| {
                serde_json::json!({
                    "occurrence": view.occurrence,
                    "attempt": view.attempt,
                    "phase": view.phase,
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({"attempts": rows}))
    }

    fn run_journal(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let after_seq = params.get("after_seq").map_or(Ok(0u64), |value| {
            value.as_u64().ok_or_else(|| {
                CompositionError::new("request_rejected", "after_seq must be an integer")
            })
        })?;
        let max_items = params.get("max_items").map_or(Ok(16usize), |value| {
            value
                .as_u64()
                .and_then(|number| usize::try_from(number).ok())
                .filter(|number| *number >= 1)
                .map(|number| number.min(MAX_JOURNAL_PAGE))
                .ok_or_else(|| {
                    CompositionError::new(
                        "request_rejected",
                        "max_items must be a positive integer",
                    )
                })
        })?;
        let page = session.repo.journal_page(
            &run_id,
            JournalCursor {
                after_seq,
                max_items,
            },
        )?;
        Ok(serde_json::json!({
            "run_id": page.run_id,
            "head_seq": page.head_seq,
            "has_more": page.has_more,
            "next_cursor": page.next_cursor.map(|cursor| serde_json::json!({
                "after_seq": cursor.after_seq,
                "max_items": cursor.max_items,
            })),
            "events": page.events.iter().map(|event| serde_json::json!({
                "seq": event.seq,
                "event_type": event.event_type,
                "event_key": event.event_key,
                "event_id": event.event_id,
                "epoch": event.epoch,
                "source": event.source,
                "target": event.target,
            })).collect::<Vec<_>>(),
        }))
    }

    fn run_cancellation(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let view = session.repo.cancellation(&run_id)?;
        Ok(serde_json::json!({
            "cancel_requested": view.cancel_requested,
            "terminal_cancelled": view.terminal_cancelled,
            "cancel_event_in_journal": view.cancel_event_in_journal,
        }))
    }

    fn run_budget(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        // A collaboration child run lives in the agent repository; a plain
        // run lives in the composition session store. Read whichever store
        // already has the run; this never copies events across stores.
        let view = if session.repo.budget_view(&run_id).is_ok() {
            session.repo.budget_view(&run_id)?
        } else {
            session.agent.repository().budget_view(&run_id)?
        };
        Ok(serde_json::json!({
            "observation": {
                "model_calls": view.observation.model_calls,
                "tool_calls": view.observation.tool_calls,
                "invocations": view.observation.invocations,
                "loop_iterations": view.observation.loop_iterations,
                "retry_occurrences": view.observation.retry_occurrences,
            },
            "refusals": view.refusals.iter().map(refusal_json).collect::<Vec<_>>(),
        }))
    }

    fn run_report(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let report = session.repo.report(&run_id)?;
        Ok(serde_json::json!({
            "run_id": report.run_id,
            "terminal": report.workflow_outcome,
            "turns": report.turns,
            "handler_calls": report.invocations.len(),
            "journal_events": report.journal_events,
            "recovery_matches": report.recovery_matches,
            "recovery_error": report.recovery_error,
            "live_projection_hex": report.live_projection_hex,
            "replay_projection_hex": report.replay_projection_hex,
            "tail_replay_verified": report.tail_replay_verified,
            "tail_scope": report.tail_scope,
            "budget_limits": report.budget_limits.to_json(),
            "budget_refusals": report.budget_refusals.iter().map(refusal_json).collect::<Vec<_>>(),
        }))
    }

    /// Handler-free replay of an existing run in the same session. The run's
    /// committed journal is re-interpreted; no business run is created and no
    /// component is invoked.
    fn run_replay_existing(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let replay = session.repo.replay_recorded(&run_id)?;
        Ok(serde_json::json!({
            "run_id": replay.run_id,
            "source": replay.source,
            "handler_calls": replay.handler_calls,
            "live_projection_hex": replay.live_projection_hex,
            "replay_projection_hex": replay.replay_projection_hex,
            "matches": replay.matches,
            "error": replay.error,
            "unprocessed": replay.unprocessed,
        }))
    }

    fn run_record(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let text = session.repo.export_run_record(&run_id)?;
        let value: Value = serde_json::from_str(&text).expect("export is json");
        Ok(value)
    }

    /// Prepares a persistent Run directly from the exact reusable Agent
    /// Instance definition. The caller supplies task inputs, never a replacement
    /// workflow, Adapter closure, root or execution capability.
    fn reject_caller_host_authority_fields(params: &Value) -> Result<(), CompositionError> {
        const FORBIDDEN: &[&str] = &[
            "grant",
            "old_exit_pid",
            "old_exit_code",
            "exit_receipt",
            "root",
            "approved_root",
            "run_root",
            "authority",
            "secret_hex",
            "host_proof",
            "signature",
        ];
        if FORBIDDEN.iter().any(|field| params.get(*field).is_some()) {
            return Err(CompositionError::new(
                "r32_caller_exit_proof_rejected",
                "RPC accepts no caller-supplied root, grant, authority, PID, exit code or exit receipt; use host-supervised recovery",
            ));
        }
        Ok(())
    }

    fn run_r32_prepare(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let run_id = required_str(params, "run_id")?;
        let instance_id = required_str(params, "instance")?;
        let inputs = parse_inputs(params)?;
        let (id, session) = self.session_mut(params)?;
        let _ = Self::ensure_r32_studio(session)?;
        let (workflow, _handler) = session.agent.persistent_execution(&instance_id, &run_id)?;
        let handle = session
            .repo
            .prepare_run(&workflow, &inputs, Some(&run_id))?;
        Ok(json!({
            "session_id": id,
            "run_id": handle.run_id,
            "workflow": handle.workflow,
            "status": handle.status,
            "definition_version": "instance_exact",
            "persistent_run": true,
        }))
    }

    /// Starts a normally prepared user Run with the exact reusable Agent
    /// Instance closure. No fixed workflow name, test handler or caller-supplied
    /// capability/root is accepted.
    fn run_r32_start(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let run_id = required_str(params, "run_id")?;
        let instance_id = required_str(params, "instance")?;
        let (id, session) = self.session_mut(params)?;
        let (authority, run_root) = Self::ensure_r32_studio(session)?;
        let (workflow, handler) = session.agent.persistent_execution(&instance_id, &run_id)?;
        if session.repo.document_of(&run_id)?.export() != workflow.export() {
            return Err(CompositionError::new(
                "agent_definition_version_mismatch",
                "the prepared Run document is not the selected Instance's exact historical definition",
            ));
        }
        let new_owner = authority.new_owner_id("studio-initial");
        let grant = authority.issue_grant(
            &run_root,
            &run_id,
            session.repo.historical_access_context(),
            "execute_initial",
            &new_owner,
        )?;
        let handle = session
            .repo
            .start_driver_with_handler_r32(&run_id, handler, &authority, &grant)?;
        Ok(json!({
            "session_id": id,
            "run_id": handle.run_id,
            "workflow": handle.workflow,
            "status": handle.status,
            "persistent_run": true,
            "agent_session_restored": false,
            "session_persistence": "NOT_APPLICABLE_PLAIN_RUN",
        }))
    }

    fn authorized_r32_view(
        session: &Session,
        authority: &crate::durable_takeover::R32HostAuthority,
        run_root: &Path,
        run_id: &str,
    ) -> Result<crate::durable_run::DurableRunView, CompositionError> {
        let view = crate::durable_run::DurableRunStore::open_view_from_store(run_root, run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let history = view.history_r31().ok_or_else(|| {
            CompositionError::new("historical_dependency_missing", "missing r31.run_history")
        })?;
        if history.access != *session.repo.historical_access_context() {
            return Err(CompositionError::new(
                "historical_access_denied",
                "the target Run belongs to another Session/Project history",
            ));
        }
        let grant = crate::durable_run::issue_historical_access_grant_with_host(
            authority,
            run_id,
            &history.access,
            &view.binding_digest_hex(),
        );
        crate::durable_run::verify_historical_access(
            authority,
            run_id,
            &history.access,
            &view.binding_digest_hex(),
            None,
            None,
            Some(&grant),
        )
        .map_err(DurableRunError::into_composition_error)?;
        Ok(view)
    }

    /// Round31: enables the authoritative reversible durable run store for runs
    /// started after this call. The sandbox root is fixed by governance;
    /// caller-supplied paths are refused.
    fn run_r32_status(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let run_id = required_str(params, "run_id")?;
        let (_, session) = self.session_mut(params)?;
        let (authority, run_root) = Self::ensure_r32_studio(session)?;
        let _ = Self::authorized_r32_view(session, &authority, &run_root, &run_id)?;
        let agent_owned = session.agent.session_ids().any(|agent_session| {
            session
                .agent
                .session(agent_session)
                .is_some_and(|record| record.tasks.contains_key(&run_id))
        });
        if agent_owned {
            session.agent.repository().r32_recovery_view(&run_id)
        } else {
            session.repo.r32_recovery_view(&run_id)
        }
    }

    fn run_r32_grant(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let run_id = required_str(params, "run_id")?;
        let (_, session) = self.session_mut(params)?;
        let (authority, run_root) = Self::ensure_r32_studio(session)?;
        let view = Self::authorized_r32_view(session, &authority, &run_root, &run_id)?;
        let agent_owned = session.agent.session_ids().any(|agent_session| {
            session
                .agent
                .session(agent_session)
                .is_some_and(|record| record.tasks.contains_key(&run_id))
        });
        let status = if agent_owned {
            session.agent.repository().r32_recovery_view(&run_id)?
        } else {
            session.repo.r32_recovery_view(&run_id)?
        };
        if status["owner_released"] != true {
            return Err(CompositionError::new(
                "r32_takeover_active_owner",
                "no takeover is possible while the previous owner is active or resources are undisposed",
            ));
        }
        let state = crate::durable_takeover::verify_r32_facts(&run_id, view.facts())
            .map_err(DurableRunError::into_composition_error)?;
        let previous = state.current_owner().cloned().ok_or_else(|| {
            CompositionError::new("r32_takeover_owner_missing", "no previous R32 owner")
        })?;
        let release = state
            .releases
            .iter()
            .find(|release| release.owner_generation == previous.owner_generation)
            .cloned()
            .ok_or_else(|| {
                CompositionError::new("r32_takeover_active_owner", "missing latest OwnerRelease")
            })?;
        let trusted_exit = authority
            .load_exit_receipt(&run_root, &previous, &release)
            .is_ok();
        Ok(json!({
            "old_owner": previous.owner_id,
            "old_owner_generation": previous.owner_generation,
            "trusted_exit_receipt": trusted_exit,
            "scope": "execution_takeover",
            "grant": "host_internal_not_serializable",
            "readonly_history_grant_sufficient": false,
        }))
    }

    fn run_r32_takeover(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let run_id = required_str(params, "run_id")?;
        Self::reject_caller_host_authority_fields(params)?;
        let (_, session) = self.session_mut(params)?;
        let (authority, run_root) = Self::ensure_r32_studio(session)?;
        let view = Self::authorized_r32_view(session, &authority, &run_root, &run_id)?;
        let history = view.history_r31().ok_or_else(|| {
            CompositionError::new("historical_dependency_missing", "missing r31.run_history")
        })?;
        if history.access != *session.repo.historical_access_context() {
            return Err(CompositionError::new(
                "historical_access_denied",
                "the target Run belongs to another Session/Project history",
            ));
        }
        let state = crate::durable_takeover::verify_r32_facts(&run_id, view.facts())
            .map_err(DurableRunError::into_composition_error)?;
        let previous = state.current_owner().cloned().ok_or_else(|| {
            CompositionError::new("r32_takeover_owner_missing", "no previous R32 owner")
        })?;
        let release = state
            .releases
            .iter()
            .find(|release| release.owner_generation == previous.owner_generation)
            .cloned()
            .ok_or_else(|| {
                CompositionError::new(
                    "r32_takeover_active_owner",
                    "the latest Owner has no controlled resource release",
                )
            })?;
        let exit_receipt = authority.load_exit_receipt(&run_root, &previous, &release)?;
        let new_owner = authority.new_owner_id("studio");
        let grant = authority.issue_grant(
            &run_root,
            &run_id,
            &history.access,
            "execution_takeover",
            &new_owner,
        )?;
        let seal = state.execution_seal.as_ref().ok_or_else(|| {
            CompositionError::new(
                "takeover_execution_closure_missing",
                "R32 genesis execution seal is missing",
            )
        })?;
        let handler = session.agent.persistent_handler_for_history(
            &history.document_json,
            &seal.handler_closure,
            &run_id,
        )?;
        session
            .repo
            .recover_run_r32(&run_id, handler, &authority, &grant, &exit_receipt)
    }

    fn run_r32_close(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let run_id = required_str(params, "run_id")?;
        let (_, session) = self.session_mut(params)?;
        let _ = Self::ensure_r32_studio(session)?;
        session.repo.close_execution_owner(&run_id)
    }

    fn run_durable_enable(&mut self, params: &Value) -> Result<Value, CompositionError> {
        if params.get("root").and_then(Value::as_str).is_some() {
            return Err(CompositionError::new(
                "durable_root_not_approved",
                "the durable sandbox root is fixed by governance; \
                 RPC callers cannot select arbitrary system paths",
            ));
        }
        let (id, session) = self.session_mut(params)?;
        if let Some(proj) = params
            .get("project_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Self::bind_project_context(session, proj)?;
        }
        let root = std::path::PathBuf::from(crate::durable_run::DURABLE_STUDIO_R31_ROOT);
        if let Some(parent) = root.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                CompositionError::new(
                    "durable_root_unwritable",
                    format!("the durable sandbox root cannot be created: {error}"),
                )
            })?;
        }
        session.repo.enable_durable_store(&root);
        Ok(serde_json::json!({
            "session_id": id,
            "project_id": session.project_id,
            "durable_enabled": true,
            "root": root.display().to_string(),
            "scope": crate::durable_run::DURABLE_STORE_SCOPE,
            "format": crate::durable_run::DURABLE_FORMAT_R31,
            "commit_authority": "PRE_PUBLICATION_DURABLE_R31",
            "grant_id": crate::durable_run::DURABLE_GRANT_R31_ID,
            "reference_only_history": "pre-Round31 stores stay preserved in their recorded format",
            "cross_process_execution_restore": crate::durable_run::CROSS_PROCESS_EXECUTION_RESTORE,
        }))
    }

    fn durable_status_json(status: &crate::durable_run::DurableStoreStatus) -> Value {
        serde_json::json!({
            "root": status.root,
            "store_identity": status.store_identity,
            "owner_identity": status.owner_identity,
            "authority_verified": status.authority_verified,
            "binding_verified": status.binding_verified,
            "format": status.format,
            "authoritative": status.authoritative,
            "recoverable_semantic_replay": status.recoverable_semantic_replay,
            "commit_authority": status.commit_authority,
            "reference_only": status.reference_only,
            "generation": status.generation,
            "state_revision": status.state_revision,
            "fact_count": status.fact_count,
            "indexed_transactions": status.indexed_transactions,
            "mirrored_turns": status.mirrored_turns,
            "journal_cursor": status.journal_cursor,
            "resource_counts": status.resource_counts,
            "settled_units": status.settled_units,
            "effect_count": status.effect_count,
            "checkpoint_bindings": status.checkpoint_bindings,
            "scope": status.scope,
            "cross_process_execution_restore": status.cross_process_execution_restore,
            "persistent_resource_ledger": status.persistent_resource_ledger,
            "blocks": status.blocks.iter().map(|block| serde_json::json!({
                "code": block.code,
                "detail": block.detail,
            })).collect::<Vec<_>>(),
        })
    }

    fn parse_optional_historical_grant(
        params: &Value,
    ) -> Result<Option<crate::durable_run::HistoricalAccessGrant>, CompositionError> {
        let Some(grant_val) = params.get("grant") else {
            return Ok(None);
        };
        if grant_val.is_null() {
            return Ok(None);
        }
        let Some(obj) = grant_val.as_object() else {
            return Err(CompositionError::new(
                "historical_access_denied",
                "grant must be a JSON object",
            ));
        };
        let field = |name: &str| -> String {
            obj.get(name)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Ok(Some(crate::durable_run::HistoricalAccessGrant {
            grant_id: field("grant_id"),
            run_id: field("run_id"),
            session_id: field("session_id"),
            project_id: field("project_id"),
            store_identity: field("store_identity"),
            scope: field("scope"),
            token: field("token"),
            host_capability: field("host_capability"),
        }))
    }

    const R32_STUDIO_APPROVED_ROOT: &str = "target/agentflow-r32-studio/approved";
    #[cfg(test)]
    const R32_STUDIO_RUN_ROOT: &str = "target/agentflow-r32-studio/approved/runs";

    fn ensure_r32_studio(
        session: &mut Session,
    ) -> Result<(crate::durable_takeover::R32HostAuthority, PathBuf), CompositionError> {
        // Round38: the active host root is the fixed user data root in
        // installed-package mode and the development formal root otherwise.
        // The CWD-relative legacy fallback stays development-only; installed
        // mode always creates/uses the fixed user root.
        let (active_root, active_class) = crate::durable_takeover::active_host_root_path()?;
        let run_root = active_root.join("runs");
        let authority = if active_root.exists() || run_root.exists() {
            crate::durable_takeover::R32HostAuthority::open_with_policy(
                &active_root,
                Some(active_class),
                false,
            )?
        } else if !crate::durable_takeover::installed_package_mode() {
            let plain = Path::new(Self::R32_STUDIO_APPROVED_ROOT);
            crate::durable_takeover::R32HostAuthority::open_with_policy(
                plain,
                Some(active_class),
                false,
            )?
        } else {
            crate::durable_takeover::R32HostAuthority::open_with_policy(
                &active_root,
                Some(active_class),
                false,
            )?
        };
        authority.contain_run_root(&run_root)?;
        session.repo.enable_durable_store(&run_root);
        Ok((authority, run_root))
    }

    fn current_shared_environment(
        session: &Session,
    ) -> crate::persistent_session::SessionEnvironment {
        crate::persistent_session::SessionEnvironment {
            memory_assets: session.memory_assets.clone(),
            memory_proposal_book: session.memory_proposal_book.clone(),
            memory_proposals: session.memory_proposals.clone(),
            interactions: session.interactions.clone(),
        }
    }

    fn apply_shared_environment(
        session: &mut Session,
        environment: crate::persistent_session::SessionEnvironment,
    ) {
        session.memory_assets = environment.memory_assets;
        session.memory_proposal_book = environment.memory_proposal_book;
        session.memory_proposals = environment.memory_proposals;
        session.interactions = environment.interactions;
    }

    fn persist_shared_environment_if_enabled(
        session: &mut Session,
    ) -> Result<Option<u64>, CompositionError> {
        if session.projection_store.is_none() {
            return Ok(None);
        }
        let env = Self::current_shared_environment(session);
        let (rev, _) = session
            .projection_store
            .as_mut()
            .expect("projection store")
            .save_shared_environment(&session.id, &session.project_id, &env)?;
        Ok(Some(rev))
    }

    /// DFIR-01 cold-start fix: history-read ops must not depend on a prior
    /// `agent.orchestration.durable.list` side effect. Performs the same
    /// idempotent host-authority initialization the list op performs, using
    /// only host-fixed roots. It never mints a grant, never re-issues Owner
    /// authority and never reads caller-supplied root fields; the ownership
    /// and delegation checks inside each read handler stay the sole gate.
    fn ensure_persistent_history_authority(
        &mut self,
        params: &Value,
    ) -> Result<(), CompositionError> {
        // Only host-fixed paths are used. The read handlers keep their own
        // authority/grant validation, including legal caller grant objects.
        let (_, session) = self.session_mut(params)?;
        if session.projection_store.is_none() {
            Self::enable_persistent_agent(session)?;
        }
        Ok(())
    }

    /// Runs one history-read handler after the idempotent authority
    /// initialization, keeping the dispatch arms plain expressions.
    fn with_history_authority<T>(
        &mut self,
        params: &Value,
        handler: impl FnOnce(&Self, &Value) -> Result<T, CompositionError>,
    ) -> Result<T, CompositionError> {
        self.ensure_persistent_history_authority(params)?;
        handler(self, params)
    }

    fn enable_persistent_agent(session: &mut Session) -> Result<(), CompositionError> {
        // Round38: same active-root rule as ensure_r32_studio — the fixed
        // user data root when installed, the development formal root
        // otherwise. Opening enforces the matching root class, so an
        // installed package can never attach to the development Store.
        let (authority_root, active_class) = crate::durable_takeover::active_host_root_path()?;
        if session.projection_store.is_none() {
            session.projection_store = Some(crate::SessionProjectionStore::open_with_class(
                &authority_root,
                active_class,
            )?);
        }
        let authority = session
            .projection_store
            .as_ref()
            .expect("projection store")
            .authority()
            .clone();
        let run_root = crate::durable_takeover::active_host_run_root_path()?;
        session
            .agent
            .enable_persistent_sessions(authority.clone(), run_root)?;
        session
            .agent
            .repository_mut()
            .set_historical_access_context(session.id.clone(), session.project_id.clone());
        let budget = session
            .projection_store
            .as_mut()
            .expect("projection store")
            .load_latest_budget(&session.id, &session.project_id)?
            .cloned();
        let mut merged_ledger = budget
            .as_ref()
            .map_or_else(crate::ProfileBudgetLedger::default, |s| s.ledger().clone());
        if let Ok(durable_budget) = crate::durable_budget::DurableSharedBudgetStore::open(
            &authority,
            &session.id,
            &session.project_id,
        ) {
            let durable_ledger = durable_budget.state().to_profile_budget_ledger();
            for (k, v) in durable_ledger.model_calls {
                let row = merged_ledger.model_calls.entry(k).or_insert(0);
                *row = (*row).max(v);
            }
            for (k, v) in durable_ledger.tool_executions {
                let row = merged_ledger.tool_executions.entry(k).or_insert(0);
                *row = (*row).max(v);
            }
        }
        if budget.is_some()
            || !merged_ledger.model_calls.is_empty()
            || !merged_ledger.tool_executions.is_empty()
        {
            session
                .agent
                .restore_profile_budget_ledger(&merged_ledger)?;
        }
        if let Some((_, disk_env)) = session
            .projection_store
            .as_mut()
            .expect("projection store")
            .load_latest_shared_environment(&session.id, &session.project_id)?
        {
            let current_env = Self::current_shared_environment(session);
            let merged_env = current_env.merge_monotonic(&disk_env)?;
            Self::apply_shared_environment(session, merged_env);
        }
        Ok(())
    }

    fn save_agent_projection(
        session: &mut Session,
        agent_session: &str,
    ) -> Result<Value, CompositionError> {
        let mut record = session
            .agent
            .session(agent_session)
            .ok_or_else(|| unknown_session(agent_session))?
            .clone();
        if !record.persistent {
            return Ok(json!({"persistent": false}));
        }
        let environment = Self::current_shared_environment(session);
        record.memory_versions = environment.memory_versions();
        let (revision, digest) = session
            .projection_store
            .as_ref()
            .expect("persistent Session store")
            .save_session(&record, &session.id, &session.project_id, &environment)?;
        let _ = session
            .projection_store
            .as_mut()
            .expect("persistent Session store")
            .save_shared_environment(&session.id, &session.project_id, &environment)?;
        session
            .agent
            .set_session_revision(agent_session, revision)?;
        Ok(json!({
            "persistent": true,
            "agent_session_id": agent_session,
            "revision": revision,
            "record_digest": digest,
        }))
    }

    fn persist_profile_budget(session: &mut Session) -> Result<Option<u64>, CompositionError> {
        Self::persist_profile_budget_for_run(session, None)
    }

    fn persist_profile_budget_for_run(
        session: &mut Session,
        current_run: Option<&str>,
    ) -> Result<Option<u64>, CompositionError> {
        let has_persistent = session.agent.session_ids().any(|session_id| {
            session
                .agent
                .session(session_id)
                .is_some_and(|record| record.persistent)
        });
        if !has_persistent {
            return Ok(None);
        }
        let mut ledger = session.agent.profile_budget_ledger().ok_or_else(|| {
            CompositionError::new(
                "restored_shared_budget_blocked",
                "cannot read shared Profile ledger",
            )
        })?;
        let mut unknown_calls = BTreeMap::new();
        let mut settled_calls = BTreeMap::new();
        if let Some(store) = session.projection_store.as_ref()
            && let Ok(durable_budget) = crate::durable_budget::DurableSharedBudgetStore::open(
                store.authority(),
                &session.id,
                &session.project_id,
            )
        {
            let durable_ledger = durable_budget.state().to_profile_budget_ledger();
            for (k, v) in durable_ledger.model_calls {
                let row = ledger.model_calls.entry(k).or_insert(0);
                *row = (*row).max(v);
            }
            for (k, v) in durable_ledger.tool_executions {
                let row = ledger.tool_executions.entry(k).or_insert(0);
                *row = (*row).max(v);
            }
            for (k, v) in durable_budget.state().unknown_counts() {
                let row = unknown_calls.entry(k).or_insert(0);
                *row = (*row).max(v);
            }
            for (k, v) in durable_budget.state().settled_counts() {
                let row = settled_calls.entry(k).or_insert(0);
                *row = (*row).max(v);
            }
        }
        let mut owner_generations = BTreeMap::new();
        let mut observation_rows = 0usize;
        let mut runs = BTreeSet::new();
        for record in session
            .agent
            .session_ids()
            .filter_map(|id| session.agent.session(id))
        {
            if record.persistent {
                runs.extend(record.task_order.iter().cloned());
            }
        }
        if let Some(run_id) = current_run
            && session.repo.has_verified_r32_execution(run_id)?
        {
            runs.insert(run_id.to_owned());
        }
        let run_root = crate::durable_takeover::active_host_run_root_path()?;
        for run_id in runs {
            let view =
                crate::durable_run::DurableRunStore::open_view_from_store(&run_root, &run_id)
                    .map_err(DurableRunError::into_composition_error)?;
            let state = crate::durable_takeover::verify_r32_facts(&run_id, view.facts())
                .map_err(DurableRunError::into_composition_error)?;
            if let Some(owner) = state.current_owner() {
                owner_generations.insert(run_id.clone(), owner.owner_generation);
            }
            for effect in state.unknown_effects() {
                *unknown_calls
                    .entry(effect.profile_digest.clone())
                    .or_insert(0) += 1;
            }
            for effect in state
                .effects
                .iter()
                .filter(|effect| effect.phase == "receipt")
            {
                *settled_calls
                    .entry(effect.profile_digest.clone())
                    .or_insert(0) += 1;
            }
            observation_rows += session.agent.observations_for_run(&run_id).len();
        }
        let cursor = json!({
            "call_rows": session.agent.adapter_calls().len(),
            "decision_rows": session.agent.decision_log().len(),
            "observation_rows": observation_rows,
            "owner_generations": owner_generations,
        });
        let revision = session
            .projection_store
            .as_mut()
            .expect("persistent Session store")
            .save_budget(
                &session.id,
                &session.project_id,
                &ledger,
                unknown_calls,
                settled_calls,
                cursor,
            )?;
        let persistent_sessions = session
            .agent
            .session_ids()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        for agent_session in persistent_sessions {
            if session
                .agent
                .session(&agent_session)
                .is_some_and(|record| record.persistent)
            {
                session
                    .agent
                    .set_session_budget_revision(&agent_session, revision)?;
            }
        }
        Ok(Some(revision))
    }

    fn save_loaded_agent_projections(
        session: &mut Session,
        selected: Option<&str>,
    ) -> Result<Value, CompositionError> {
        // Every currently loaded persistent Session names the same verified
        // shared-ledger revision. A partial failure leaves older records paired
        // with older revisions and is rejected on reopen instead of re-spending.
        let persistent_sessions = session
            .agent
            .session_ids()
            .filter(|id| {
                session
                    .agent
                    .session(id)
                    .is_some_and(|record| record.persistent)
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut projection = Value::Null;
        for id in persistent_sessions {
            let saved = Self::save_agent_projection(session, &id)?;
            if selected == Some(id.as_str()) {
                projection = saved;
            }
        }
        Ok(projection)
    }

    fn persist_agent_state(
        session: &mut Session,
        agent_session: &str,
    ) -> Result<Value, CompositionError> {
        let budget_revision = Self::persist_profile_budget(session)?;
        let projection = Self::save_loaded_agent_projections(session, Some(agent_session))?;
        Ok(json!({
            "budget_revision": budget_revision,
            "projection": projection,
        }))
    }

    fn persist_agent_state_if_persistent(
        session: &mut Session,
        agent_session: &str,
    ) -> Result<Value, CompositionError> {
        if session
            .agent
            .session(agent_session)
            .is_some_and(|record| record.persistent)
        {
            Self::persist_agent_state(session, agent_session)
        } else {
            Ok(Value::Null)
        }
    }

    fn persist_run_environment_if_persistent(
        session: &mut Session,
        run_id: &str,
    ) -> Result<Value, CompositionError> {
        let owner = session
            .agent
            .session_ids()
            .find(|id| {
                session
                    .agent
                    .session(id)
                    .is_some_and(|record| record.persistent && record.tasks.contains_key(run_id))
            })
            .map(str::to_owned);
        if let Some(owner) = owner {
            Self::persist_agent_state(session, &owner)
        } else {
            Ok(Value::Null)
        }
    }

    fn session_durable_root(session: &Session) -> std::path::PathBuf {
        // Persistent Agent runs live in the AgentRuntime repository under the
        // approved host run root, not necessarily in the workflow repository.
        // Prefer that already-admitted root before the workflow repository or
        // the legacy R31 default; this changes only store discovery, never the
        // ownership/delegation checks required before a grant is issued.
        if let Some(root) = session.agent.repository().durable_root() {
            return root.to_path_buf();
        }
        session.repo.durable_root().map_or_else(
            || std::path::PathBuf::from(crate::durable_run::DURABLE_STUDIO_R31_ROOT),
            std::path::Path::to_path_buf,
        )
    }

    /// Ordered, de-duplicated roots that may hold a committed run for this
    /// session: the preferred configured root (persistent-agent root,
    /// workflow repository root, or the legacy R31 default) followed by the
    /// legacy pre-publication R31 constant. Widening discovery here never
    /// widens authority: every caller still applies the same
    /// ownership/delegation or grant verification after opening a view.
    fn durable_discovery_roots(session: &Session) -> Vec<std::path::PathBuf> {
        let mut roots = vec![Self::session_durable_root(session)];
        roots.push(std::path::PathBuf::from(
            crate::durable_run::DURABLE_STUDIO_R31_ROOT,
        ));
        roots.dedup();
        roots
    }

    /// Round39 P0: true when a durable Round34 collaboration instance inside
    /// exactly this session's own `(outer_session, project)` scope holds a
    /// delegation binding this child run. All material is host-recorded
    /// collaboration fact state resolved under the session's projection
    /// authority — no caller-injected field can contribute. Fail-closed:
    /// without a projection authority the answer is always `false`.
    /// Opens an authorized read-only view across every discovery root.
    /// Missing/non-canonical roots fall through; identity, binding and
    /// access refusals propagate immediately. This keeps all history-read
    /// ops consistent after the cold-start initializer attaches the active
    /// persistent root to a previously uninitialized session.
    fn open_authorized_durable_view(
        session: &Session,
        run_id: &str,
        grant: Option<&crate::durable_run::HistoricalAccessGrant>,
    ) -> Result<crate::durable_run::DurableRunView, CompositionError> {
        let mut last_error = None;
        for root in Self::durable_discovery_roots(session) {
            match crate::durable_run::DurableRunStore::open_view_authorized(
                &root,
                run_id,
                Some(&session.id),
                Some(&session.project_id),
                grant,
            ) {
                Ok(view) => return Ok(view),
                Err(
                    error @ (crate::durable_run::DurableRunError::SandboxStateRefused(_)
                    | crate::durable_run::DurableRunError::Backend(_)),
                ) => last_error = Some(error),
                Err(error) => return Err(error.into_composition_error()),
            }
        }
        Err(last_error.map_or_else(
            || CompositionError::new("historical_access_denied", "no durable root available"),
            DurableRunError::into_composition_error,
        ))
    }

    fn session_scope_delegates_child(session: &Session, run_id: &str) -> bool {
        let authority = session
            .projection_store
            .as_ref()
            .map(|store| store.authority().clone());
        let Some(authority) = authority else {
            return false;
        };
        crate::durable_collaboration::DurableCollaborationStore::scope_delegates_child_run(
            &authority,
            &session.id,
            &session.project_id,
            run_id,
        )
    }

    /// Round29/31: the durable status of one run. Reads the live handle when
    /// this session holds the run; otherwise enforces Session/Project or
    /// explicit [`HistoricalAccessGrant`] authority before opening from disk.
    fn run_durable(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        crate::durable_run::validate_run_id_for_caller(&run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let grant = Self::parse_optional_historical_grant(params)?;
        let (source, status) = if let Ok(status) = session.repo.durable_status(&run_id) {
            ("live_session", status)
        } else {
            let view =
                Self::open_authorized_durable_view(session, &run_id, grant.as_ref())?;
            ("read_only_disk_view", view.status().clone())
        };
        let commit_block = session.repo.commit_block_of(&run_id).ok().flatten();
        let commit_blocked_status = session.repo.commit_blocked_status(&run_id).ok().flatten();
        let durable_block = session.repo.durable_block_of(&run_id).ok().flatten();
        Ok(serde_json::json!({
            "run_id": run_id,
            "source": source,
            "status": Self::durable_status_json(&status),
            "commit_blocked": commit_block.map(|(code, detail)| serde_json::json!({
                "code": code,
                "detail": detail,
            })),
            "commit_blocked_status": commit_blocked_status.map(|cb| serde_json::json!({
                "reason_code": cb.reason_code,
                "reason_detail": cb.reason_detail,
                "committed_turns_in_memory": cb.committed_turns_in_memory,
                "disk_committed_turns": cb.disk_committed_turns,
                "disk_ahead_of_memory": cb.disk_ahead_of_memory,
                "active_pending_effects": cb.active_pending_effects,
                "unknown_effects": cb.unknown_effects,
                "has_active_leases": cb.has_active_leases,
                "reclaimed_count": cb.reclaimed_effects.len(),
            })),
            "durable_block": durable_block.map(|(code, detail)| serde_json::json!({
                "code": code,
                "detail": detail,
            })),
        }))
    }

    /// Round29/31: the durable fact stream of one run (live or authorized
    /// read-only disk view). Another ordinary session cannot open full
    /// persisted payloads with `run_id` alone.
    fn run_durable_facts(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        crate::durable_run::validate_run_id_for_caller(&run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let grant = Self::parse_optional_historical_grant(params)?;
        let facts = if let Ok(facts) = session.repo.durable_facts(&run_id) {
            facts
        } else {
            let view = Self::open_authorized_durable_view(session, &run_id, grant.as_ref())?;
            view.facts().to_vec()
        };
        Ok(serde_json::json!({
            "run_id": run_id,
            "facts": facts.iter().map(|fact| serde_json::json!({
                "stream_seq": fact.stream_seq,
                "fact_kind": fact.fact_kind,
                "identity": fact.identity,
                "material": fact.material,
                "record_digest_hex": fact.record_digest_hex,
            })).collect::<Vec<_>>(),
        }))
    }

    /// Round29/31: reopens one run's durable store read-only directly from
    /// disk after verifying Session/Project ownership or an explicit
    /// [`HistoricalAccessGrant`]. Execution restore stays BLOCKED.
    fn run_durable_view(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        crate::durable_run::validate_run_id_for_caller(&run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let grant = Self::parse_optional_historical_grant(params)?;
        let view = Self::open_authorized_durable_view(session, &run_id, grant.as_ref())?;
        Ok(serde_json::json!({
            "run_id": run_id,
            "source": "read_only_disk_view",
            "binding": {
                "run_id": view.binding().run_id,
                "workflow": view.binding().workflow,
                "plan_digest_hex": view.binding().plan_digest_hex,
                "ir_digest_hex": view.binding().ir_digest_hex,
                "lock_graph_digest_hex": view.binding().lock_graph_digest_hex,
                "reducer_revision": view.binding().reducer_revision,
                "semantics_version": view.binding().semantics_version,
            },
            "status": Self::durable_status_json(view.status()),
            "facts": view.facts().iter().map(|fact| serde_json::json!({
                "stream_seq": fact.stream_seq,
                "fact_kind": fact.fact_kind,
                "identity": fact.identity,
                "material": fact.material,
                "record_digest_hex": fact.record_digest_hex,
            })).collect::<Vec<_>>(),
            "restore": "BLOCKED",
        }))
    }

    /// Round31: issues an explicit read-only [`HistoricalAccessGrant`] for a
    /// durable run owned by this session.
    fn run_durable_grant(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        crate::durable_run::validate_run_id_for_caller(&run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let grant = match session.repo.issue_historical_grant(&run_id) {
            Ok(grant) => grant,
            // Round38 reopen: a collaboration child run restored from disk
            // lives in the collaboration runtime's repository, not this
            // session's live repo. The HOST of this store mints the
            // read-only historical grant from the run's committed history —
            // the same authority act as the live-run path (no
            // caller-injected fields, host seal only; self-reported
            // Session/Project strings are routing metadata, never the
            // proof).
            Err(live_error) => {
                // DFIR-01 cold start: try every host root that may hold the
                // committed run (active persistent root, workflow root,
                // legacy R31 constant) instead of assuming one root exists.
                // Discovery widens; the ownership/delegation checks below
                // stay the sole authority gate.
                let mut last_disk_error = None;
                let mut opened = None;
                for root in Self::durable_discovery_roots(session) {
                    match crate::durable_run::DurableRunStore::open_view_from_store(
                        &root, &run_id,
                    ) {
                        Ok(view) => {
                            opened = Some((root, view));
                            break;
                        }
                        // A missing/non-canonical root means the run may live
                        // in the next discovery root; every other refusal is
                        // an authority or identity decision and propagates.
                        Err(disk_error)
                            if matches!(
                                disk_error,
                                crate::durable_run::DurableRunError::SandboxStateRefused(_)
                                    | crate::durable_run::DurableRunError::Backend(_)
                            ) =>
                        {
                            last_disk_error = Some(disk_error);
                        }
                        Err(error) => return Err(error.into_composition_error()),
                    }
                }
                let (root, view) = opened.ok_or_else(|| {
                    CompositionError::new(
                        "historical_access_denied",
                        format!(
                            "run {run_id} is neither a live run of this session \
                             ({live_error}) nor a committed run of this host store \
                             ({})",
                            last_disk_error
                                .map_or_else(|| "no durable root available".to_owned(), |error| error.to_string())
                        ),
                    )
                })?;
                let history = view.history_r31().ok_or_else(|| {
                    CompositionError::new(
                        "durable_history_missing",
                        format!("run {run_id} does not carry an r31.run_history fact"),
                    )
                })?;
                // Round39 P0 (`HISTORICAL_GRANT_AUTHORITY`): opening the host
                // store proves storage integrity, never this session's
                // authority over the run. A grant is minted only for a REAL
                // host-recorded relationship, verified here before any
                // issuance:
                // (a) the requesting session/project equals the run's genesis
                //     access binding (the reopened owner session), or
                // (b) the run is a child run bound by a durable Round34
                //     delegation inside THIS session's own
                //     (outer_session, project) collaboration scope (the legal
                //     collaboration child-run history replay entry).
                // Guessed run ids, self-reported identity strings and
                // other-project store paths never qualify.
                let owns = session.id == history.access.session_id
                    && session.project_id == history.access.project_id;
                let delegated = !owns && Self::session_scope_delegates_child(session, &run_id);
                if !owns && !delegated {
                    return Err(CompositionError::new(
                        "historical_access_denied",
                        format!(
                            "run {run_id} is neither owned by session {} in project {} \
                             nor delegated to it by a durable collaboration; reading \
                             the host store alone never grants history authority",
                            session.id, session.project_id
                        ),
                    ));
                }
                let authority =
                    crate::durable_takeover::R32HostAuthority::open_for_run_root(&root)?;
                crate::durable_run::issue_historical_access_grant_with_host(
                    &authority,
                    &run_id,
                    &history.access,
                    &view.binding_digest_hex(),
                )
            }
        };
        Ok(serde_json::json!({
            "grant_id": grant.grant_id,
            "run_id": grant.run_id,
            "session_id": grant.session_id,
            "project_id": grant.project_id,
            "store_identity": grant.store_identity,
            "scope": grant.scope,
            "token": grant.token,
            "host_capability": grant.host_capability,
        }))
    }

    /// Round31: executes authorized read-only semantic Replay & Checkpoint+Tail
    /// reconstruction strictly from disk (`AF-R31-DURABLE-GRANT-001`). Zero
    /// handler/model/tool/worker/provider/MCP calls; never registers an
    /// advanceable live Run.
    fn run_durable_replay(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        crate::durable_run::validate_run_id_for_caller(&run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let grant = Self::parse_optional_historical_grant(params)?;
        // DFIR-01 cold start: replay uses the same widened, authority-gated
        // root discovery as grant issuance; grant verification is unchanged.
        let mut last_error = None;
        let mut report = None;
        for root in Self::durable_discovery_roots(session) {
            match crate::durable_replay::replay_store_read_only(
                &self.world,
                &root,
                &run_id,
                Some(&session.id),
                Some(&session.project_id),
                grant.as_ref(),
            ) {
                Ok(built) => {
                    report = Some(built);
                    break;
                }
                // Only missing/non-canonical roots fall through to the next
                // discovery root; authority/identity decisions are final.
                Err(error)
                    if matches!(
                        error.code(),
                        "durable_sandbox_state_refused" | "durable_backend_refused"
                    ) =>
                {
                    last_error = Some(error);
                }
                Err(error) => return Err(error),
            }
        }
        let report = report.ok_or_else(|| {
            last_error.unwrap_or_else(|| {
                CompositionError::new("historical_access_denied", "no durable root available")
            })
        })?;
        Ok(serde_json::json!({
            "grant_id": report.grant_id,
            "run_id": report.run_id,
            "workflow": report.workflow,
            "format": report.format,
            "turns_replayed": report.turns_replayed,
            "scheduling_turns_replayed": report.scheduling_turns_replayed,
            "decisions_verified": report.decisions_verified,
            "final_projection_hex": report.final_projection_hex,
            "workflow_outcome": report.workflow_outcome,
            "outputs": report.outputs,
            "checkpoints_checked": report.checkpoints_checked.iter().map(|cp| serde_json::json!({
                "checkpoint_turn_no": cp.checkpoint_turn_no,
                "checkpoint_cursor": cp.checkpoint_cursor,
                "tail_turns_replayed": cp.tail_turns_replayed,
                "final_projection_hex": cp.final_projection_hex,
                "matches_full_replay": cp.matches_full_replay,
                "fell_back_to_full_replay": cp.fell_back_to_full_replay,
                "rejected_reason": cp.rejected_reason,
            })).collect::<Vec<_>>(),
            "handler_calls": report.handler_calls,
            "provider_calls": report.provider_calls,
            "mcp_calls": report.mcp_calls,
            "cross_process_execution_restore": report.cross_process_execution_restore,
            "registered_as_advanceable_run": report.registered_as_advanceable_run,
        }))
    }

    /// Round31: conservatively reclaims active worker dispatches/leases of a
    /// `CommitBlocked` run without advancing reducer state or retrying.
    fn run_durable_reclaim(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let run_id = required_str(params, "run_id")?;
        crate::durable_run::validate_run_id_for_caller(&run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let session = self.session_mut(params)?.1;
        let entries = session.repo.reclaim_commit_blocked_resources(&run_id)?;
        Ok(serde_json::json!({
            "run_id": run_id,
            "reclaimed": entries.iter().map(|e| serde_json::json!({
                "invocation_id": e.invocation_id,
                "occurrence": e.occurrence,
                "attempt": e.attempt,
                "disposition": e.disposition,
            })).collect::<Vec<_>>(),
        }))
    }

    /// Round29: records one authorization-consumption entry in a run's
    /// experimental durable ledger. Explicit caller action, never observation.
    fn run_durable_resource(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let entry = resource_entry_from_params(params)?;
        let session = self.session_mut(params)?.1;
        let run_id = required_str(params, "run_id")?;
        crate::durable_run::validate_run_id_for_caller(&run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let receipt = session.repo.record_durable_resource(&run_id, &entry)?;
        Ok(receipt_json(&receipt))
    }

    /// Round29/30: records one **manual experiment** effect fact for a run.
    /// Manual records live in the separate `r29.effect_*` identity space and
    /// are labelled as such in the response: they are experimental
    /// bookkeeping, never a real dispatch, send or receipt, and can never be
    /// mistaken for the runtime facts the driver records itself.
    fn run_durable_effect(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let run_id = required_str(params, "run_id")?;
        crate::durable_run::validate_run_id_for_caller(&run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let entry = DurableEffectEntry {
            phase: required_str(params, "phase")?.clone(),
            invocation_id: required_str(params, "invocation_id")?.clone(),
            attempt: params
                .get("attempt")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(1),
            occurrence: params
                .get("occurrence")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            request_digest_hex: params
                .get("request_digest_hex")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            implementation: params
                .get("implementation")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            outcome: params
                .get("outcome")
                .and_then(Value::as_str)
                .unwrap_or("UNKNOWN")
                .to_owned(),
        };
        let session = self.session_mut(params)?.1;
        let receipt = session.repo.record_durable_effect(&run_id, &entry)?;
        let mut response = receipt_json(&receipt);
        if let Some(object) = response.as_object_mut() {
            object.insert(
                "record_type".to_owned(),
                json!("manual_experiment_r29_space"),
            );
            object.insert(
                "authority".to_owned(),
                json!("EXPERIMENT_ONLY_NOT_A_REAL_DISPATCH_OR_RECEIPT"),
            );
        }
        Ok(response)
    }

    /// Exports the full read-only replay bundle for a terminal run.
    fn run_export_bundle(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let text = session.repo.export_replay_bundle(&run_id)?;
        let value: Value = serde_json::from_str(&text).expect("bundle is json");
        Ok(value)
    }

    fn memory_put(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (id, session) = self.session_mut(params)?;
        let key = required_str(params, "key")?;
        let value = required_str(params, "value")?;
        session.memory.put(&key, value)?;
        Ok(serde_json::json!({
            "session_id": id,
            "key": key,
            "entries": session.memory.len(),
        }))
    }

    fn memory_get(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let key = required_str(params, "key")?;
        Ok(serde_json::json!({
            "key": key,
            "value": session.memory.get(&key),
        }))
    }

    fn memory_window(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let offset = params.get("offset").map_or(Ok(0usize), |value| {
            value
                .as_u64()
                .and_then(|number| usize::try_from(number).ok())
                .ok_or_else(|| {
                    CompositionError::new("request_rejected", "offset must be an integer")
                })
        })?;
        let limit = params
            .get("limit")
            .map_or(Ok(32usize), |value| {
                value
                    .as_u64()
                    .and_then(|number| usize::try_from(number).ok())
                    .filter(|number| *number >= 1)
                    .ok_or_else(|| {
                        CompositionError::new(
                            "request_rejected",
                            "limit must be a positive integer",
                        )
                    })
            })?
            .min(256);
        let entries = session
            .memory
            .window(offset, limit)
            .into_iter()
            .map(|(key, value)| serde_json::json!({"key": key, "value": value}))
            .collect::<Vec<_>>();
        Ok(serde_json::json!({
            "offset": offset,
            "limit": limit,
            "total": session.memory.len(),
            "entries": entries,
        }))
    }

    fn memory_clear(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (id, session) = self.session_mut(params)?;
        session.memory.clear();
        Ok(serde_json::json!({"session_id": id, "entries": 0}))
    }

    fn memory_snapshot_seal(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let asset = required_str(params, "asset")?;
        let source = required_str(params, "source")?;
        let version = required_str(params, "version")?;
        let scope = required_str(params, "scope")?;
        let capacity = params
            .get("capacity")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or_else(|| {
                CompositionError::new("memory_snapshot_rejected", "capacity must fit usize")
            })?;
        let entries = params
            .get("entries")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                CompositionError::new("memory_snapshot_rejected", "entries must be an object")
            })?
            .iter()
            .map(|(key, value)| {
                value
                    .as_str()
                    .map(|value| (key.clone(), value.to_owned()))
                    .ok_or_else(|| {
                        CompositionError::new(
                            "memory_snapshot_rejected",
                            "every snapshot entry value must be a string",
                        )
                    })
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let snapshot = crate::seal_snapshot(&source, &version, &scope, capacity, entries)?;
        let (_, session) = self.session_mut(params)?;
        session.memory_proposal_book.register_snapshot(&snapshot)?;
        if session
            .memory_assets
            .get(&asset)
            .is_some_and(|existing| existing.identity() != snapshot.identity())
        {
            return Err(CompositionError::new(
                "memory_snapshot_conflict",
                "asset handle already names a different immutable snapshot",
            ));
        }
        session
            .memory_assets
            .insert(asset.clone(), snapshot.clone());
        let _ = Self::persist_shared_environment_if_enabled(session)?;
        Ok(serde_json::json!({
            "asset": asset,
            "text": crate::snapshot_text(&snapshot),
            "identity": snapshot.identity().to_json(),
        }))
    }

    fn memory_snapshot_get(&self, params: &Value) -> Result<Value, CompositionError> {
        let asset = required_str(params, "asset")?;
        let session = self.session(params)?;
        let snapshot = session.memory_assets.get(&asset).ok_or_else(|| {
            CompositionError::new(
                "memory_snapshot_unknown",
                "snapshot asset handle is unknown",
            )
        })?;
        Ok(serde_json::json!({
            "asset": asset,
            "text": crate::snapshot_text(snapshot),
            "identity": snapshot.identity().to_json(),
        }))
    }

    fn memory_proposal_bind(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let run_id = required_str(params, "run_id")?;
        let node_id = required_str(params, "node_id")?;
        let requested_occurrence = params
            .get("occurrence")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let (_, session) = self.session_mut(params)?;
        let report = session_run_report(session, &run_id)?;
        let candidates = report
            .outputs
            .iter()
            .filter(|output| {
                output.node_id == node_id
                    && requested_occurrence.is_none_or(|value| value == output.occurrence)
            })
            .collect::<Vec<_>>();
        if candidates.len() != 1 {
            return Err(CompositionError::new(
                "memory_proposal_rejected",
                "exactly one reducer-bound proposal output must match node/occurrence",
            ));
        }
        let proposal = crate::bind_proposal_output(report, candidates[0])?;
        let binding_id = proposal.binding_id();
        session
            .memory_proposals
            .insert(binding_id.clone(), proposal.clone());
        let _ = Self::persist_run_environment_if_persistent(session, &run_id)?;
        let mut value = proposal.to_json();
        value["text"] = Value::String(crate::proposal_text(&proposal));
        Ok(value)
    }

    fn memory_proposal_resolve(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let binding_id = required_str(params, "binding_id")?;
        let decision = match required_str(params, "decision")?.as_str() {
            "accept" => crate::ProposalDecision::Accept,
            "reject" => crate::ProposalDecision::Reject,
            _ => {
                return Err(CompositionError::new(
                    "memory_proposal_rejected",
                    "decision must be explicit accept or reject",
                ));
            }
        };
        let asset = params
            .get("asset")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let (_, session) = self.session_mut(params)?;
        let proposal = session
            .memory_proposals
            .get(&binding_id)
            .cloned()
            .ok_or_else(|| {
                CompositionError::new("memory_proposal_unknown", "proposal binding id is unknown")
            })?;
        let target = proposal.target.as_ref().ok_or_else(|| {
            CompositionError::new("memory_proposal_rejected", "proposal target is missing")
        })?;
        let base = session
            .memory_proposal_book
            .snapshot(&target.snapshot_id, &target.version)
            .cloned()
            .ok_or_else(|| {
                CompositionError::new(
                    "memory_snapshot_unknown",
                    "target snapshot is not a registered authoring asset",
                )
            })?;
        // Pre-validate the external asset-handle invariant against the exact
        // snapshot an acceptance would produce, before any book mutation. An
        // accepted resolution and its new snapshot version are committed only
        // when the handle is free or already names the same identity, so a
        // refused accept never leaves a half-committed proposal state.
        let mut prospective = None;
        if decision == crate::ProposalDecision::Accept {
            let preview = session
                .memory_proposal_book
                .preview_accepted_snapshot(&base, &proposal)?;
            let handle = asset
                .clone()
                .unwrap_or_else(|| format!("snapshot-{}", preview.version));
            if session
                .memory_assets
                .get(&handle)
                .is_some_and(|existing| existing.identity() != preview.identity())
            {
                return Err(CompositionError::new(
                    "memory_snapshot_conflict",
                    "accepted asset handle already names another snapshot",
                ));
            }
            prospective = Some((handle, preview));
        }
        let resolution = session
            .memory_proposal_book
            .resolve(&base, &proposal, decision)?;
        if decision == crate::ProposalDecision::Accept {
            let (handle, snapshot) = prospective.unwrap_or_else(|| {
                let snapshot = resolution.snapshot.clone();
                (format!("snapshot-{}", snapshot.version), snapshot)
            });
            session.memory_assets.insert(handle, snapshot);
        }
        if let Some(source_run) = proposal.source_run.as_deref() {
            let _ = Self::persist_run_environment_if_persistent(session, source_run)?;
        }
        let status = match resolution.status {
            crate::ProposalResolutionStatus::Accepted => "accepted",
            crate::ProposalResolutionStatus::Rejected => "rejected",
            crate::ProposalResolutionStatus::Duplicate => "duplicate",
        };
        let base_unchanged = resolution.snapshot.identity() == base.identity();
        Ok(serde_json::json!({
            "status": status,
            "resolution_id": resolution.resolution_id,
            "binding_id": binding_id,
            "snapshot": {
                "text": crate::snapshot_text(&resolution.snapshot),
                "identity": resolution.snapshot.identity().to_json(),
            },
            "base_unchanged": base_unchanged,
            "new_snapshot_created": resolution.status == crate::ProposalResolutionStatus::Accepted,
        }))
    }

    fn memory_proposal_list(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        Ok(Value::Array(
            session
                .memory_proposals
                .values()
                .map(|proposal| {
                    let mut row = proposal.to_json();
                    row["resolution"] = session.memory_proposal_book.resolution(proposal).map_or(
                        Value::Null,
                        |record| {
                            serde_json::json!({
                                "decision": record.decision,
                                "base": record.base.to_json(),
                                "result": record.result.to_json(),
                            })
                        },
                    );
                    row
                })
                .collect(),
        ))
    }

    fn interaction_register(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let agent_session = required_str(params, "agent_session_id")?;
        let run_id = required_str(params, "run_id")?;
        let node_id = required_str(params, "node_id")?;
        let occurrence = required_str(params, "occurrence")?;
        let (_, session) = self.session_mut(params)?;
        let report = session.agent.repository().report(&run_id)?.clone();
        let request = session.interactions.register(
            &session.agent,
            &agent_session,
            &report,
            &node_id,
            &occurrence,
        )?;
        let _ = Self::persist_agent_state_if_persistent(session, &agent_session)?;
        Ok(request.to_json())
    }

    fn interaction_resolve(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let agent_session = required_str(params, "agent_session_id")?;
        let interaction_id = required_str(params, "interaction_id")?;
        let input = interaction_input(params.get("input"))?;
        let (_, session) = self.session_mut(params)?;
        let resolution =
            session
                .interactions
                .resolve(&session.agent, &agent_session, &interaction_id, input)?;
        let _ = Self::persist_agent_state_if_persistent(session, &agent_session)?;
        Ok(serde_json::json!({
            "request": resolution.request.to_json(),
            "approved": resolution.approved,
            "response_text": resolution.response_text,
        }))
    }

    fn interaction_cancel(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let agent_session = required_str(params, "agent_session_id")?;
        let interaction_id = required_str(params, "interaction_id")?;
        let (_, session) = self.session_mut(params)?;
        let request = session
            .interactions
            .cancel(&agent_session, &interaction_id)?
            .to_json();
        let _ = Self::persist_agent_state_if_persistent(session, &agent_session)?;
        Ok(request)
    }

    fn interaction_consume(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let outer_session = required_str(params, "session_id")?;
        let agent_session = required_str(params, "agent_session_id")?;
        let interaction_id = required_str(params, "interaction_id")?;
        let window = params
            .get("transcript_window")
            .and_then(Value::as_u64)
            .unwrap_or(4);
        let window = usize::try_from(window).map_err(|_| {
            CompositionError::new(
                "interaction_request_rejected",
                "transcript window is invalid",
            )
        })?;
        let new_run = params
            .get("new_run_id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let persistent_accepted = {
            let (_, session) = self.session_mut(params)?;
            session
                .interactions
                .request(&interaction_id)
                .is_some_and(|request| {
                    session
                        .agent
                        .session(&agent_session)
                        .is_some_and(|record| record.persistent)
                        && request.state == crate::InteractionRequestState::Accepted
                })
        };
        if persistent_accepted {
            return self.interaction_consume_accepted_persistent(
                &outer_session,
                &agent_session,
                &interaction_id,
                window,
                new_run,
            );
        }
        let (_, session) = self.session_mut(params)?;
        let (run_id, snapshot) = session.interactions.consume_followup(
            &mut session.agent,
            &agent_session,
            &interaction_id,
            window,
            new_run,
        )?;
        let _ = Self::persist_agent_state_if_persistent(session, &agent_session)?;
        Ok(serde_json::json!({
            "continuation": "new_run_snapshot",
            "run_id": run_id,
            "snapshot": snapshot.to_json(),
            "recovered_existing": false,
        }))
    }

    fn interaction_consume_accepted_persistent(
        &mut self,
        outer_session: &str,
        agent_session: &str,
        interaction_id: &str,
        window: usize,
        new_run: Option<&str>,
    ) -> Result<Value, CompositionError> {
        let outer = json!({"session_id": outer_session});
        let run_id = crate::interaction::persistent_followup_run_id(interaction_id);
        if new_run.is_some_and(|candidate| candidate != run_id) {
            return Err(CompositionError::new(
                "interaction_followup_run_rejected",
                "persistent Interaction Followup id must be derived from the request identity",
            ));
        }
        let (snapshot, needs_recovery, terminal) = {
            let (_, session) = self.session_mut(&outer)?;
            let request = session
                .interactions
                .request(interaction_id)
                .cloned()
                .ok_or_else(|| {
                    CompositionError::new("interaction_request_unknown", interaction_id)
                })?;
            let response = request.response.clone().ok_or_else(|| {
                CompositionError::new(
                    "interaction_request_rejected",
                    "accepted response is missing",
                )
            })?;
            let source_run = request.source_run.clone().ok_or_else(|| {
                CompositionError::new("interaction_request_rejected", "source Run is missing")
            })?;
            if let Some(task) = session
                .agent
                .session(agent_session)
                .and_then(|record| record.tasks.get(&run_id))
            {
                let needs_recovery = task.status == "recovery_required";
                let snapshot = task.input_snapshot.clone().ok_or_else(|| {
                    CompositionError::new(
                        "interaction_followup_conflict",
                        "attached Followup has no input snapshot",
                    )
                })?;
                (snapshot, needs_recovery, None)
            } else {
                let (snapshot, inputs) = session.agent.interaction_followup_snapshot(
                    agent_session,
                    &response,
                    &source_run,
                    window,
                )?;
                let authority = session
                    .projection_store
                    .as_ref()
                    .expect("persistent store")
                    .authority()
                    .clone();
                let run_root = crate::durable_takeover::active_host_run_root_path()?;
                if !run_root.join(&run_id).is_dir() {
                    // No existing durable execution: use the ordinary Followup
                    // creation path, still with the deterministic identity.
                    let (created, snapshot) = session.interactions.consume_followup(
                        &mut session.agent,
                        agent_session,
                        interaction_id,
                        window,
                        Some(&run_id),
                    )?;
                    let _ = Self::persist_agent_state(session, agent_session)?;
                    return Ok(json!({
                        "continuation": "new_run_snapshot",
                        "run_id": created,
                        "snapshot": snapshot.to_json(),
                        "recovered_existing": false,
                    }));
                }
                let view = Self::authorized_r32_view(session, &authority, &run_root, &run_id)?;
                let history = view.history_r31().ok_or_else(|| {
                    CompositionError::new(
                        "historical_dependency_missing",
                        "missing Followup history",
                    )
                })?;
                if history.inputs != inputs {
                    return Err(CompositionError::new(
                        "interaction_followup_conflict",
                        "durable Followup inputs differ from the accepted Interaction snapshot",
                    ));
                }
                session.agent.attach_interaction_followup_recovery(
                    agent_session,
                    &run_id,
                    snapshot.clone(),
                    inputs,
                )?;
                let terminal = session.agent.repository().r32_recovery_view(&run_id)?["terminal"]
                    .as_str()
                    .map(str::to_owned);
                (snapshot, true, terminal)
            }
        };
        if needs_recovery {
            if terminal.is_some() {
                let session_id = outer_session;
                let (_, session) = self.session_mut(&json!({"session_id": session_id}))?;
                session
                    .agent
                    .restore_interaction_followup_terminal(agent_session, &run_id)?;
            } else {
                let session_id = outer_session;
                let _ = self.agent_task_recover(&json!({
                    "session_id": session_id,
                    "agent_session": agent_session,
                    "run_id": run_id,
                }))?;
            }
        }
        let session_id = outer_session;
        let (_, session) = self.session_mut(&json!({"session_id": session_id}))?;
        let snapshot = session.interactions.consume_existing_followup(
            &session.agent,
            agent_session,
            interaction_id,
            &run_id,
            &snapshot,
        )?;
        let _ = Self::persist_agent_state(session, agent_session)?;
        Ok(json!({
            "continuation": "new_run_snapshot",
            "run_id": run_id,
            "snapshot": snapshot.to_json(),
            "recovered_existing": true,
        }))
    }

    fn session(&self, params: &Value) -> Result<&Session, CompositionError> {
        let id = required_str(params, "session_id")?;
        let session = self.sessions.get(&id).ok_or_else(|| unknown_session(&id))?;
        if session.closed {
            return Err(CompositionError::new(
                "session_closed",
                format!("session {id} is closed"),
            ));
        }
        Ok(session)
    }

    fn session_mut(&mut self, params: &Value) -> Result<(String, &mut Session), CompositionError> {
        self.ensure_open()?;
        let id = required_str(params, "session_id")?;
        let contains = self.sessions.contains_key(&id);
        if !contains {
            return Err(unknown_session(&id));
        }
        let session = self.sessions.get_mut(&id).expect("checked above");
        if session.closed {
            return Err(CompositionError::new(
                "session_closed",
                format!("session {id} is closed"),
            ));
        }
        Ok((id, session))
    }

    fn ensure_open(&self) -> Result<(), CompositionError> {
        if self.closed {
            return Err(CompositionError::new(
                "manager_closed",
                "the session manager was shut down",
            ));
        }
        Ok(())
    }

    // ----- User-defined agent / adapter ops (same JSON envelope) -----

    fn studio_profile_register(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let document = params
            .get("profile")
            .cloned()
            .ok_or_else(|| CompositionError::new("profile_rejected", "missing profile object"))?;
        let profile =
            crate::adapter_profile::profile_from_value(&document, session.agent.registry_mut())?;
        let digest = profile.profile_digest.clone();
        let id = profile.profile_id.clone();
        let version = profile.profile_version.clone();
        let pin = profile.implementation_pin.clone();
        session.agent.profiles_mut().register(profile)?;
        Ok(serde_json::json!({
            "profile_id": id,
            "profile_version": version,
            "profile_digest": digest,
            "implementation_pin": pin,
        }))
    }

    fn studio_profile_list(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let rows: Vec<Value> = session
            .agent
            .profiles_mut()
            .iter()
            .map(|profile| {
                serde_json::json!({
                    "profile_id": profile.profile_id,
                    "profile_version": profile.profile_version,
                    "profile_digest": profile.profile_digest,
                    "implementation_pin": profile.implementation_pin,
                    "kind": profile.kind,
                })
            })
            .collect();
        Ok(serde_json::json!({ "profiles": rows }))
    }

    /// Registers one deterministic local model through the transport path and
    /// offers it under a local provider. This is the Studio-facing extension
    /// entry: the implementation is a plain Rust [`TransportModelAdapter`]
    /// registered into the existing adapter registry — no handler branch, no
    /// compiler change and no network.
    fn extension_model_register(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let model_id = required_str(params, "model_id")?;
        let version = params
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("1.0.0")
            .to_owned();
        let provider_id = params
            .get("provider_id")
            .and_then(Value::as_str)
            .unwrap_or("local-provider")
            .to_owned();
        let provider_version = params
            .get("provider_version")
            .and_then(Value::as_str)
            .unwrap_or("1.0.0")
            .to_owned();
        let tool_catalog = params
            .get("tool_catalog")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row.as_str().map(str::to_owned))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let model_budget = params
            .get("model_budget")
            .and_then(Value::as_u64)
            .unwrap_or(8);
        let tool_budget = params
            .get("tool_budget")
            .and_then(Value::as_u64)
            .unwrap_or(8);
        let pin = crate::adapter::AdapterIdentity::pin_for(&model_id, &version);
        let model = crate::extension::ModelDefinition {
            model_id: model_id.clone(),
            version: version.clone(),
            implementation_id: model_id.clone(),
            implementation_version: version.clone(),
            implementation_pin: pin,
            implementation_digest: String::new(),
            params: Vec::new(),
            prompt_template: params
                .get("prompt_template")
                .and_then(Value::as_str)
                .unwrap_or("task={task}\nobs={observation}")
                .to_owned(),
            context_fields: vec!["task".to_owned(), "observation".to_owned()],
            tool_catalog: tool_catalog.clone(),
            max_input_bytes: 65536,
            max_output_bytes: 16384,
            model_budget,
            tool_budget,
            failure_types: Vec::new(),
            response_type: params
                .get("response_type")
                .and_then(Value::as_str)
                .unwrap_or(crate::extension::ACTION_ENVELOPE_RESPONSE)
                .to_owned(),
            failure_policy: crate::extension::FAIL_CLOSED_POLICY.to_owned(),
            definition_digest: String::new(),
        };
        let (_, session) = self.session_mut(params)?;
        let response_type = params
            .get("response_type")
            .and_then(Value::as_str)
            .unwrap_or(crate::extension::ACTION_ENVELOPE_RESPONSE)
            .to_owned();
        if response_type == crate::extension::TASK_FINAL_RESPONSE {
            let adapter = crate::adapter::FinalTaskModelAdapter::new(&model_id, &version)?;
            session
                .agent
                .registry_mut()
                .register_model(std::sync::Arc::new(adapter))?;
        } else {
            let adapter = crate::extension::TransportModelAdapter::new(
                model,
                std::sync::Arc::new(crate::extension::DeterministicLocalTransport),
            );
            session
                .agent
                .registry_mut()
                .register_model(std::sync::Arc::new(adapter))?;
        }
        let document = serde_json::json!({
            "format": crate::extension::PROVIDER_FORMAT,
            "provider_id": provider_id,
            "version": provider_version,
            "kind": crate::extension::LOCAL_DETERMINISTIC_PROVIDER,
            "models": [{
                "model_id": model_id,
                "version": version,
                "implementation_id": model_id,
                "implementation_version": version,
                "response_type": response_type,
                "tool_catalog": tool_catalog,
                "model_budget": model_budget,
                "tool_budget": tool_budget,
            }],
        });
        let definition =
            crate::extension::ProviderDefinition::from_value(&document, session.agent.registry())?;
        let digest = definition.definition_digest.clone();
        session.agent.providers_mut().register(definition)?;
        Ok(serde_json::json!({
            "model_id": model_id,
            "version": version,
            "provider_id": provider_id,
            "provider_version": provider_version,
            "provider_digest": digest,
        }))
    }

    fn extension_provider_register(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let document = params
            .get("provider")
            .cloned()
            .ok_or_else(|| CompositionError::new("provider_rejected", "missing provider object"))?;
        let (_, session) = self.session_mut(params)?;
        let definition = crate::extension::ProviderDefinition::from_value(
            &document,
            session.agent.registry_mut(),
        )?;
        let digest = definition.definition_digest.clone();
        let provider_id = definition.provider_id.clone();
        let version = definition.version.clone();
        let models = definition
            .models
            .iter()
            .map(|model| {
                serde_json::json!({
                    "model_id": model.model_id,
                    "version": model.version,
                    "implementation_id": model.implementation_id,
                    "implementation_pin": model.implementation_pin,
                    "implementation_digest": model.implementation_digest,
                    "tool_catalog": model.tool_catalog,
                    "model_budget": model.model_budget,
                    "tool_budget": model.tool_budget,
                    "max_input_bytes": model.max_input_bytes,
                    "max_output_bytes": model.max_output_bytes,
                    "response_type": model.response_type,
                    "failure_policy": model.failure_policy,
                })
            })
            .collect::<Vec<_>>();
        session.agent.providers_mut().register(definition)?;
        Ok(serde_json::json!({
            "provider_id": provider_id,
            "version": version,
            "definition_digest": digest,
            "models": models,
        }))
    }

    /// Registers one offline scripted provider transport under an explicit
    /// protocol adapter. This is the Round21 Studio-facing execution entry:
    /// the transport joins the session runtime's provider registry and can
    /// then be bound onto a real model adapter. Only local fixtures exist —
    /// registration never claims an external service connection, and the
    /// `protocol` selects between the two internal offline protocol shapes.
    fn extension_provider_transport_register(
        &mut self,
        params: &Value,
    ) -> Result<Value, CompositionError> {
        let provider_id = required_str(params, "provider_id")?;
        let model_id = required_str(params, "model_id")?;
        let model_version =
            provider_optional_str(params, "model_version")?.unwrap_or_else(|| "1.0.0".to_owned());
        let protocol_name = required_str(params, "protocol")?;
        let protocol: std::sync::Arc<dyn crate::provider_adapter::ModelProtocolAdapter> =
            match protocol_name.as_str() {
                "openai-style" => {
                    std::sync::Arc::new(crate::provider_adapter::OpenAiStyleProtocolAdapter)
                }
                "anthropic-style" => {
                    std::sync::Arc::new(crate::provider_adapter::AnthropicStyleProtocolAdapter)
                }
                other => {
                    return Err(CompositionError::new(
                        "provider_protocol_unknown",
                        format!("no offline protocol fixture named {other}"),
                    ));
                }
            };
        let turns = params
            .get("turns")
            .and_then(Value::as_array)
            .map(
                |rows| -> Result<Vec<crate::provider_adapter::WireTurn>, CompositionError> {
                    rows.iter()
                        .map(scripted_turn_from_value)
                        .collect::<Result<Vec<_>, _>>()
                },
            )
            .transpose()?
            .unwrap_or_default();
        let transport = crate::provider_adapter::ScriptedProtocolTransport::new(
            crate::provider::ProviderIdentity {
                provider_id: provider_id.clone(),
                model_id: model_id.clone(),
                model_version: model_version.clone(),
                transport: "scripted".to_owned(),
            },
            protocol,
            turns,
        )
        .with_repeat_last();
        let (_, session) = self.session_mut(params)?;
        session
            .agent
            .register_provider_transport(std::sync::Arc::new(transport))
            .map_err(|failure| {
                CompositionError::new("provider_transport_rejected", failure.code())
            })?;
        Ok(serde_json::json!({
            "provider_id": provider_id,
            "model_id": model_id,
            "model_version": model_version,
            "protocol": protocol_name,
            "registered": true,
            "external_service": false,
        }))
    }

    /// Binds one registered provider transport onto a real model adapter in
    /// the session runtime. After this call a harness component can bind to
    /// `adapter_id` and every model turn executes through the pinned
    /// transport. No credential material is accepted or stored: the optional
    /// `credential_handle` is an opaque caller-held reference.
    fn extension_provider_model_bind(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let provider_id = required_str(params, "provider_id")?;
        let model_id = required_str(params, "model_id")?;
        let adapter_id = required_str(params, "adapter_id")?;
        let version =
            provider_optional_str(params, "version")?.unwrap_or_else(|| "1.0.0".to_owned());
        let tool_ids = provider_string_list(params, "tools")?;
        let (_, session) = self.session_mut(params)?;
        let tools = select_provider_tools(&session.agent, &tool_ids, params.get("tool_pins"))?;
        let max_response_bytes = provider_optional_u64(params, "max_response_bytes")?
            .map(|value| {
                usize::try_from(value).map_err(|_| {
                    CompositionError::new(
                        "provider_config_type_rejected",
                        "max_response_bytes does not fit the platform size",
                    )
                })
            })
            .transpose()?;
        let config = crate::provider_adapter::ProviderModelConfig {
            system_prompt: provider_optional_str(params, "system_prompt")?.unwrap_or_default(),
            prompt_template: provider_optional_str(params, "prompt_template")?,
            context_fields: provider_string_list(params, "context_fields")?,
            memory_snapshot: declared_memory_snapshot(params.get("memory_snapshot"))?,
            credential: provider_optional_str(params, "credential_handle")?
                .map(crate::provider::CredentialReference::with_handle)
                .unwrap_or_else(crate::provider::CredentialReference::none),
            max_response_bytes,
            timeout_ms: provider_optional_u64(params, "timeout_ms")?,
            cancellable: provider_optional_bool(params, "cancellable")?.unwrap_or(false),
            tools: tools
                .into_iter()
                .map(|definition| crate::provider_adapter::ProviderToolBinding { definition })
                .collect(),
        };
        let protocol_name =
            provider_optional_str(params, "protocol")?.unwrap_or_else(|| "openai-style".to_owned());
        // Round39 P0 (`PRODUCT_MODEL_CONFIGURATION` / `LIVE_PROVIDER_ADMISSION`):
        // binding against the grant-pinned live provider/model identity is a
        // REAL external-network configuration. It must pass the full live
        // admission preflight BEFORE any adapter exists — endpoint, model,
        // credential handle, response ceiling, timeout and pure-tool rules
        // are all validated from the Owner authorization binding, and the
        // live protocol adapter is the only legal protocol. Offline fixture
        // transports keep their existing offline protocol fixtures.
        let is_live_identity = provider_id == crate::provider_live::GRANT_PROVIDER_ID
            && model_id == crate::provider_live::GRANT_MODEL_ID;
        let protocol: std::sync::Arc<dyn crate::provider_adapter::ModelProtocolAdapter> =
            if is_live_identity {
                if protocol_name != "openai-chat-completions-live" {
                    return Err(CompositionError::new(
                        "live_protocol_required",
                        format!(
                            "the live grant requires protocol openai-chat-completions-live, not {protocol_name:?}"
                        ),
                    ));
                }
                crate::provider_live::admit_live_provider_config(&config)?;
                std::sync::Arc::new(crate::provider_live::OpenAiChatCompletionsLiveAdapter)
            } else {
                match protocol_name.as_str() {
                    "openai-style" => {
                        std::sync::Arc::new(crate::provider_adapter::OpenAiStyleProtocolAdapter)
                    }
                    "anthropic-style" => {
                        std::sync::Arc::new(crate::provider_adapter::AnthropicStyleProtocolAdapter)
                    }
                    other => {
                        return Err(CompositionError::new(
                            "provider_protocol_unknown",
                            format!("no offline protocol fixture named {other}"),
                        ));
                    }
                }
            };
        let identity = session.agent.bind_provider_model(
            &provider_id,
            &model_id,
            &adapter_id,
            &version,
            protocol,
            config,
        )?;
        Ok(serde_json::json!({
            "adapter_id": identity.id,
            "version": identity.version,
            "contract_pin": identity.contract_pin,
            "implementation_digest": identity.implementation_digest,
            "provider_id": provider_id,
            "model_id": model_id,
            "external_service": is_live_identity,
            "model_class": if is_live_identity { "live_network" } else { "offline_fixture" },
        }))
    }

    /// Session evidence of the registered provider transports and the bound
    /// provider model adapters. Read-only; no credential material appears.
    fn extension_provider_transport_list(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let transports = session.agent.provider_transports().evidence();
        let models = session
            .agent
            .registry()
            .model_identities()
            .filter(|identity| {
                identity
                    .capabilities
                    .iter()
                    .any(|token| token == "provider-model")
            })
            .map(|identity| {
                serde_json::json!({
                    "identity": identity.canonical_json(),
                    "dependency": session.agent.registry().model_dependency_evidence(&identity.id),
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({
            "transports": transports,
            "provider_models": models,
            "external_service": false,
        }))
    }

    fn extension_provider_exchange_list(&self, params: &Value) -> Result<Value, CompositionError> {
        let provider_id = required_str(params, "provider_id")?;
        let model_id = required_str(params, "model_id")?;
        let session = self.session(params)?;
        Ok(serde_json::json!({
            "provider_id": provider_id,
            "model_id": model_id,
            "exchanges": session.agent.provider_transports().exchange_evidence(&provider_id, &model_id),
            "external_service": false,
            "read_only": true,
        }))
    }

    fn extension_provider_list(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let rows = session
            .agent
            .providers()
            .iter()
            .map(|provider| {
                serde_json::json!({
                    "provider_id": provider.provider_id,
                    "version": provider.version,
                    "kind": provider.kind,
                    "definition_digest": provider.definition_digest,
                    "models": provider.models.iter().map(|model| serde_json::json!({
                        "model_id": model.model_id,
                        "version": model.version,
                        "implementation_id": model.implementation_id,
                        "implementation_pin": model.implementation_pin,
                        "tool_catalog": model.tool_catalog,
                        "model_budget": model.model_budget,
                        "tool_budget": model.tool_budget,
                        "max_input_bytes": model.max_input_bytes,
                        "max_output_bytes": model.max_output_bytes,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({ "providers": rows }))
    }

    fn studio_tool_local_register(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let adapter = local_tool_from_declaration(params)?;
        let identity = crate::adapter::ToolAdapter::identity(&adapter).clone();
        let (_, session) = self.session_mut(params)?;
        session
            .agent
            .registry_mut()
            .register_tool(std::sync::Arc::new(adapter))?;
        Ok(serde_json::json!({
            "adapter_id": identity.id,
            "version": identity.version,
            "contract_pin": identity.contract_pin,
            "implementation_digest": identity.implementation_digest,
            "capabilities": identity.capabilities,
            "external_service": false,
        }))
    }

    /// Explicitly starts and admits the one fixed Round28 MCP host. No request
    /// field other than `session_id` is legal: paths, digests, arguments,
    /// environment, schemas and budgets cannot be supplied through Studio.
    fn studio_mcp_local_register(&mut self, params: &Value) -> Result<Value, CompositionError> {
        if params
            .as_object()
            .is_none_or(|object| object.keys().any(|key| key != "session_id"))
        {
            return Err(CompositionError::new(
                "mcp_request_rejected",
                "fixed MCP registration accepts only session_id",
            ));
        }
        let session_id = required_str(params, "session_id")?;
        if self.mcp_local.is_some() {
            return Err(CompositionError::new(
                "mcp_host_already_registered",
                "this manager's one fixed MCP host is already registered",
            ));
        }
        {
            let session = self.session(params)?;
            if !session.agent.repository().is_empty()
                || session.agent.instance_ids().next().is_some()
                || session.deferred_queue.is_some()
            {
                return Err(CompositionError::new(
                    "mcp_registration_non_empty",
                    "fixed MCP registration requires a fresh session without runs, instances or effects",
                ));
            }
            if session
                .agent
                .registry()
                .tool_identities()
                .any(|identity| identity.id == crate::mcp_local::MCP_LOCAL_ADAPTER_ID)
                || session
                    .agent
                    .tool_definition_catalog()
                    .values()
                    .any(|definition| {
                        definition.implementation_id == crate::mcp_local::MCP_LOCAL_ADAPTER_ID
                    })
            {
                return Err(CompositionError::new(
                    "mcp_registration_conflict",
                    "the fixed MCP implementation or one of its definitions already exists",
                ));
            }
        }
        let experiment = {
            let (_, session) = self.session_mut(params)?;
            let experiment =
                crate::mcp_local::McpLocalExperiment::connect_fixed(session.agent.registry_mut())?;
            let registration = (|| -> Result<(), CompositionError> {
                for admission in &experiment.admissions {
                    session
                        .agent
                        .register_tool_definition(admission.definition.clone())?;
                }
                Ok(())
            })();
            if let Err(failure) = registration {
                let _ = experiment.shutdown();
                return Err(failure);
            }
            experiment
        };
        self.mcp_local = Some(experiment);
        self.mcp_local_session = Some(session_id);
        self.studio_mcp_local_status(params)
    }

    fn studio_mcp_local_status(&self, params: &Value) -> Result<Value, CompositionError> {
        if params
            .as_object()
            .is_none_or(|object| object.keys().any(|key| key != "session_id"))
        {
            return Err(CompositionError::new(
                "mcp_request_rejected",
                "fixed MCP status accepts only session_id",
            ));
        }
        self.session(params)?;
        let Some(host) = self.mcp_local.as_ref() else {
            return Ok(serde_json::json!({
                "grant_id": crate::mcp_local::ROUND28_MCP_GRANT_ID,
                "mode": crate::mcp_local::MCP_LOCAL_LIVE_EXECUTION,
                "enabled": false,
                "process_active": crate::mcp_local::active_local_mcp_processes(),
                "tool_calls_attempted": crate::mcp_local::local_mcp_tool_calls(),
                "tool_calls_remaining": crate::mcp_local::MCP_LOCAL_MAX_TOOL_CALLS
                    .saturating_sub(crate::mcp_local::local_mcp_tool_calls()),
                "external_network": false,
                "real_provider_requests": 0,
            }));
        };
        let mut status = host.adapter.status();
        status["enabled"] = Value::Bool(true);
        status["attached_session"] = self.mcp_local_session.clone().into();
        status["tools"] = host
            .admissions
            .iter()
            .map(|admission| tool_definition_public_json(&admission.definition))
            .collect();
        status["external_network"] = Value::Bool(false);
        status["real_provider_requests"] = Value::from(0);
        Ok(status)
    }

    fn studio_mcp_local_shutdown(&mut self, params: &Value) -> Result<Value, CompositionError> {
        if params
            .as_object()
            .is_none_or(|object| object.keys().any(|key| key != "session_id"))
        {
            return Err(CompositionError::new(
                "mcp_request_rejected",
                "fixed MCP shutdown accepts only session_id",
            ));
        }
        let session_id = required_str(params, "session_id")?;
        if self.mcp_local_session.as_deref() != Some(session_id.as_str()) {
            return Err(CompositionError::new(
                "mcp_session_rejected",
                "only the explicitly attached Studio session can close the MCP host",
            ));
        }
        let host = self.mcp_local.as_ref().ok_or_else(|| {
            CompositionError::new("mcp_host_not_registered", "no fixed MCP host is registered")
        })?;
        host.shutdown()
    }

    fn extension_tool_define(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let document = params.get("tool").cloned().ok_or_else(|| {
            CompositionError::new("tool_definition_rejected", "missing tool object")
        })?;
        let (_, session) = self.session_mut(params)?;
        let definition =
            crate::extension::ToolDefinition::from_value(&document, session.agent.registry_mut())?;
        let digest = definition.definition_digest.clone();
        let tool_id = definition.tool_id.clone();
        let version = definition.version.clone();
        let implementation = definition.implementation_id.clone();
        session.agent.register_tool_definition(definition)?;
        Ok(serde_json::json!({
            "tool_id": tool_id,
            "version": version,
            "implementation_id": implementation,
            "definition_digest": digest,
        }))
    }

    fn extension_tool_list(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let directory = session.agent.tool_definitions();
        let rows = session
            .agent
            .registry()
            .tool_identities()
            .map(|identity| {
                let definition = directory.get(&identity.id);
                serde_json::json!({
                    "adapter_id": identity.id,
                    "version": identity.version,
                    "contract_pin": identity.contract_pin,
                    "implementation_digest": identity.implementation_digest,
                    "capabilities": identity.capabilities,
                    "definition": definition.map(|def| tool_definition_public_json(def)),
                    "versions": session.agent.tool_definition_catalog().values()
                        .filter(|def| def.implementation_id == identity.id)
                        .map(|def| tool_definition_public_json(def))
                        .collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({ "tools": rows }))
    }

    fn agent_run_calls(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = params
            .get("run_id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let calls = match run_id {
            Some(run) => session.agent.adapter_calls_for_run(run),
            None => session.agent.adapter_calls(),
        };
        let rows = calls
            .iter()
            .map(|call| {
                serde_json::json!({
                    "run_id": call.run_id,
                    "occurrence": call.occurrence,
                    "invocation_id": call.invocation_id,
                    "component": call.component,
                    "adapter_id": call.adapter_id,
                    "implementation_digest": call.implementation_digest,
                    "kind": call.kind,
                    "attempt": call.attempt,
                    "request_digest": call.request_digest,
                    "profile_digest": call.profile_digest,
                    "tool_definition": call.tool_definition.as_ref().map(crate::extension::ToolDefinitionPin::canonical_json),
                    "outcome": call.outcome,
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({ "calls": rows }))
    }

    /// Enables deferred (non-blocking) adapter effects for this session's
    /// future runs. `deadline_turns` is the declared in-flight window each
    /// deferred dispatch carries; the run owner enforces it as a real deadline.
    fn studio_effect_enable(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let deadline_turns = params.get("deadline_turns").and_then(Value::as_u64);
        let mode = crate::invocation::EffectExecutionMode::parse(
            params
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("manual"),
        )
        .ok_or_else(|| {
            CompositionError::new(
                "deferred_wrong_mode",
                "mode must be manual, test or automatic",
            )
        })?;
        let mut queue = if mode == crate::invocation::EffectExecutionMode::Automatic {
            crate::adapter::DeferredEffectQueue::with_auto_settle(
                params
                    .get("auto_settle_after")
                    .and_then(Value::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .unwrap_or(1),
            )
        } else {
            crate::adapter::DeferredEffectQueue::with_mode(mode)
        };
        if let Some(capacity) = params.get("capacity").and_then(Value::as_u64) {
            queue.set_capacity(usize::try_from(capacity).unwrap_or(usize::MAX))?;
        }
        let queue = Arc::new(std::sync::Mutex::new(queue));
        // One shared monotonic clock instance for the host, its handlers and
        // every subsequently started run, so phase timestamps and deadlines
        // are comparable. Replay never reads it.
        {
            let clock = session.agent.clock();
            if let Ok(mut q) = queue.lock() {
                q.set_clock(clock);
            }
        }
        session
            .agent
            .enable_deferred_effects(Arc::clone(&queue), deadline_turns);
        session.deferred_queue = Some(queue);
        Ok(serde_json::json!({
            "enabled": true,
            "mode": mode.as_str(),
            "deadline_turns": deadline_turns,
            "deadline_kind": "logical_turn",
            "execution_scope": "bounded_in_process_local_transport",
            "external_provider": false,
        }))
    }

    /// Read-only managed effect host view: mode, capacity, and every tracked
    /// job with its phase and real phase timestamps. Observation only — this
    /// operation never submits, executes, settles or cancels anything.
    fn studio_effect_host(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let queue = session.deferred_queue.clone().ok_or_else(|| {
            CompositionError::new(
                "deferred_effects_disabled",
                "deferred effects are not enabled for this session",
            )
        })?;
        let (mode, closed, view) = match queue.lock() {
            Ok(q) => (
                q.mode().as_str(),
                q.is_closed(),
                q.host_view()
                    .iter()
                    .map(|job| {
                        serde_json::json!({
                            "key": job.key,
                            "component": job.component,
                            "node_id": job.node_id,
                            "role": job.role,
                            "phase": job.phase.as_str(),
                            "queued_at_ms": job.queued_at_ms,
                            "execution_started_at_ms": job.execution_started_at_ms,
                            "transport_completed_at_ms": job.transport_completed_at_ms,
                            "result_received_at_ms": job.result_received_at_ms,
                        })
                    })
                    .collect::<Vec<_>>(),
            ),
            Err(_) => {
                return Err(CompositionError::new(
                    "deferred_queue_poisoned",
                    "queue lock poisoned",
                ));
            }
        };
        // The Round23-B worker facility's read-only view rides on the same
        // effect host payload: real worker capacity, executing leases with
        // their run/job ownership and real phase stamps, settlement totals,
        // Unknown/cancel evidence and any CleanupPending record. Observation
        // only — this endpoint never issues, settles or cancels a lease.
        let worker = session.agent.worker_facility_view();
        Ok(serde_json::json!({
            "mode": mode,
            "closed": closed,
            "execution_scope": "bounded_in_process_local_transport",
            "execution_step_owner": "run_driver",
            "poll_triggers_execution": false,
            "external_provider": false,
            "jobs": view,
            "worker_facility": worker.as_ref().map(worker_facility_json),
            "adapter_resources": {
                "available": true,
                "live_scopes": session.agent.registry().live_resource_scopes(),
                "source": "adapter_registry_live_resource_scopes",
            },
            "profile_budget": session.agent.profile_budget_ledger().map(|ledger| serde_json::json!({
                "model_calls": ledger.model_calls,
                "model_pending": ledger.model_pending,
                "tool_executions": ledger.tool_executions,
            })),
        }))
    }

    /// Enables the Round23-B global bounded worker facility for this
    /// session's runtime under grant `AF-R23B-WORKER-GRANT-001`. Runs
    /// submitted afterwards hand admitted deferred jobs to facility workers
    /// instead of executing them inline on the driving thread.
    fn studio_worker_enable(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        session.agent.enable_worker_facility()?;
        let view = session.agent.worker_facility_view();
        Ok(serde_json::json!({
            "enabled": true,
            "grant_id": crate::worker::WORKER_GRANT_ID,
            "max_workers": crate::worker::MAX_WORKERS,
            "max_unsettled_jobs": crate::worker::MAX_UNSETTLED_JOBS,
            "view": view.as_ref().map(worker_facility_json),
        }))
    }

    /// Read-only observation of the worker facility alone: worker capacity,
    /// executing leases with job ownership and real phase stamps, settlement
    /// totals, Unknown/cancel evidence and any CleanupPending record.
    fn studio_worker_facility(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let view = session.agent.worker_facility_view().ok_or_else(|| {
            CompositionError::new(
                "worker_facility_disabled",
                "the worker facility is not enabled for this session",
            )
        })?;
        Ok(worker_facility_json(&view))
    }

    /// Round38 sanitized diagnostics export (goal §十二): a support bundle
    /// with versions, worker observation and shutdown state. It contains NO
    /// access tokens, NO capability material, NO credential references and
    /// NO development-host paths — only the public protocol/build identity,
    /// process-local runtime facts and the fixed user data root.
    fn studio_diagnostics_export(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let worker = session
            .agent
            .worker_facility_view()
            .map(|view| worker_facility_json(&view));
        let installed = crate::durable_takeover::installed_package_mode();
        let package_version = if installed {
            crate::durable_takeover::installed_package_root()
                .ok()
                .and_then(|root| {
                    std::fs::read_to_string(
                        root.join(crate::durable_takeover::PACKAGE_MANIFEST_LEAF),
                    )
                    .ok()
                })
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|value| value["package_version"].as_str().map(str::to_owned))
        } else {
            None
        };
        Ok(serde_json::json!({
            "protocol": SESSION_PROTOCOL,
            "protocol_version": SESSION_PROTOCOL_VERSION,
            "package_version": package_version,
            "installed_mode": installed,
            "data_root": crate::durable_takeover::user_data_root_path().map_or_else(
                |_| "unavailable".to_owned(),
                |root| root.to_string_lossy().into_owned(),
            ),
            "workspace": "workspace0019",
            "reducer": "reference-reducer-closure@4",
            "worker_facility": worker,
            "open_sessions": session.agent.session_ids().count(),
            "last_shutdown_summary": self.last_shutdown_summary.clone(),
            "provider_mcp_status": {
                "real_provider_authorized": session
                    .agent
                    .provider_transports()
                    .bind(
                        crate::provider_live::GRANT_PROVIDER_ID,
                        crate::provider_live::GRANT_MODEL_ID,
                    )
                    .is_some(),
                "real_provider_requests": crate::provider_live::LiveRequestLedger::global()
                    .executed_requests(),
                "mcp_requests": 0,
                "external_network": session
                    .agent
                    .provider_transports()
                    .bind(
                        crate::provider_live::GRANT_PROVIDER_ID,
                        crate::provider_live::GRANT_MODEL_ID,
                    )
                    .is_some(),
                "note": "历史实验累计 26/5 保持；真实 Provider 仅在 Owner 授权文件校验通过且用户显式启用后注册，未启用时为零真实 Provider/MCP/外部网络",
            },
            "excluded": ["access_tokens", "capability_material", "credential_references", "development_host_paths"],
        }))
    }

    /// Read-only Round24 live-provider status under grant
    /// `AF-R24-LIVE-GRANT-001`. Never mutates anything and never exposes
    /// credential material: presence only.
    fn studio_liveprovider_status(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        Ok(session.agent.live_provider_status())
    }

    /// Registers the grant-authorized live provider transport on this
    /// session's runtime and attaches its request/cost ledger. Refuses
    /// without a valid Owner authorization binding; re-registration is an
    /// idempotent no-op. No parameter of this op can widen the endpoint,
    /// budget, permission or request ceiling: everything is pinned by the
    /// grant constants. The ledger is the PROCESS-GLOBAL experiment ledger
    /// (Round25 goal §六): every session of this process shares one
    /// authorization budget — a fresh session can never reset the quota.
    fn studio_liveprovider_enable(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        if session
            .agent
            .provider_transports()
            .bind(
                crate::provider_live::GRANT_PROVIDER_ID,
                crate::provider_live::GRANT_MODEL_ID,
            )
            .is_some()
        {
            return Ok(session.agent.live_provider_status());
        }
        let ledger = crate::provider_live::LiveRequestLedger::global();
        let transport = crate::provider_live::LiveHttpsProviderTransport::new(Arc::clone(&ledger))?;
        session
            .agent
            .register_provider_transport(Arc::new(transport))
            .map_err(|failure| CompositionError::new("live_transport_rejected", failure.code()))?;
        session
            .agent
            .attach_live_provider_ledger(Arc::clone(&ledger));
        Ok(session.agent.live_provider_status())
    }

    /// Registers the Round24 controlled blocking *local* fixture transport
    /// (offline, latched, bounded): the Studio visual scenario parks one run
    /// inside a genuinely executing local transport call and releases it by
    /// an explicit op. No network, no provider, no credential. Refuses while
    /// a fixture gate already exists; the fixture identity is fixed.
    fn studio_liveprovider_register_blocking(
        &mut self,
        params: &Value,
    ) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        if session.live_block_gate.is_some() {
            return Err(CompositionError::new(
                "live_blocking_fixture_exists",
                "the controlled blocking fixture is already registered",
            ));
        }
        let gate = Arc::new(crate::provider_live::LiveLatchGate::new());
        let scripted = crate::provider_adapter::ScriptedProtocolTransport::new(
            crate::provider::ProviderIdentity {
                provider_id: "fixture-blocking".to_owned(),
                model_id: "plan-model-blocking".to_owned(),
                model_version: "1.0.0".to_owned(),
                transport: "latched-scripted".to_owned(),
            },
            Arc::new(crate::provider_adapter::OpenAiStyleProtocolAdapter),
            vec![
                crate::provider_adapter::WireTurn::Complete(
                    crate::provider_adapter::ProviderCompletionDraft {
                        finish: crate::provider::ProviderFinish::ToolUse,
                        content: None,
                        tool_calls: vec![crate::provider::ProviderToolCall {
                            call_id: "call-block-1".to_owned(),
                            tool: "echo".to_owned(),
                            arguments: "query=tides".to_owned(),
                        }],
                    },
                ),
                crate::provider_adapter::WireTurn::Complete(
                    crate::provider_adapter::ProviderCompletionDraft {
                        finish: crate::provider::ProviderFinish::Stop,
                        content: Some("the blocking fixture answer".to_owned()),
                        tool_calls: Vec::new(),
                    },
                ),
            ],
        );
        let transport =
            crate::provider_live::LatchedScriptedTransport::new(scripted, Arc::clone(&gate));
        session
            .agent
            .register_provider_transport(Arc::new(transport))
            .map_err(|failure| CompositionError::new("live_transport_rejected", failure.code()))?;
        session.live_block_gate = Some(gate);
        Ok(serde_json::json!({
            "registered": true,
            "provider_id": "fixture-blocking",
            "model_id": "plan-model-blocking",
            "transport": "latched-scripted-fixture (offline, no network)",
            "latch_bound_ms": u64::try_from(crate::provider_live::LIVE_LATCH_MAX_WAIT.as_millis())
                .unwrap_or(u64::MAX),
            "external_service": false,
        }))
    }

    /// Releases the controlled blocking fixture latch. Bounded waiters wake
    /// immediately; a fixture not registered is refused, not invented.
    fn studio_liveprovider_release_blocking(
        &mut self,
        params: &Value,
    ) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let gate = session.live_block_gate.as_ref().ok_or_else(|| {
            CompositionError::new(
                "live_blocking_fixture_absent",
                "no controlled blocking fixture is registered on this session",
            )
        })?;
        gate.release();
        Ok(serde_json::json!({"released": true}))
    }

    /// Pending deferred effects of one task, derived from the run's own
    /// dispatch records.
    fn studio_effect_pending(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let pending = session.agent.pending_effects_for_run(&run_id)?;
        Ok(serde_json::json!({
            "run_id": run_id,
            "pending": pending
                .iter()
                .map(pending_effect_json)
                .collect::<Vec<_>>(),
        }))
    }

    /// Pending deferred effects across every active child run of one retained
    /// orchestration instance. Each row keeps the owning session and run so a
    /// completion can be delivered to exactly one attempt.
    fn studio_effect_pending_for_instance(
        &self,
        params: &Value,
    ) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let instance = session
            .orchestration_instances
            .get(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        let mut rows = Vec::new();
        for child in instance.active_children() {
            let pending = session
                .agent
                .pending_effects(&child.session_id, &child.run_id);
            let Ok(pending) = pending else { continue };
            if pending.is_empty() {
                continue;
            }
            for view in pending {
                let mut row = pending_effect_json(&view);
                let object = row.as_object_mut().expect("pending object");
                object.insert("instance_id".to_owned(), json!(instance_id));
                object.insert("task_id".to_owned(), json!(child.task_id));
                object.insert("session_id".to_owned(), json!(child.session_id));
                object.insert("run_id".to_owned(), json!(child.run_id));
                rows.push(row);
            }
        }
        Ok(serde_json::json!({ "instance_id": instance_id, "pending": rows }))
    }

    /// Delivers one owner completion to a pending deferred effect. The
    /// delivery is validated against the run's dispatch records; refusals are
    /// evidence rows, never journal facts.
    fn studio_effect_deliver(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        let invocation_id = required_str(params, "invocation_id")?;
        let output = params
            .get("output")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let failure = params
            .get("failure")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let receipt =
            session
                .agent
                .deliver_effect_for_run(&run_id, &invocation_id, output, failure)?;
        let disposition = match receipt {
            crate::CompletionReceipt::Queued => "queued",
            crate::CompletionReceipt::Refused { disposition } => disposition,
        };
        Ok(serde_json::json!({ "disposition": disposition }))
    }

    /// Checked owner completion: run-bound token, request digest and an explicit
    /// ManualRecovery/DeterministicTest source are mandatory. No public source
    /// token can claim a real transport or external provider.
    fn studio_effect_complete(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        let invocation_id = required_str(params, "invocation_id")?;
        let request_digest = required_str(params, "request_digest")?;
        let completion_token = required_str(params, "completion_token")?;
        let source = match params
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("manual_recovery")
        {
            "manual_recovery" => crate::invocation::OwnerCompletionSource::ManualRecovery,
            "deterministic_test" => crate::invocation::OwnerCompletionSource::DeterministicTest,
            _ => {
                return Err(CompositionError::new(
                    "completion_source_rejected",
                    "public source must be manual_recovery or deterministic_test",
                ));
            }
        };
        let output = params
            .get("output")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let failure = params
            .get("failure")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let completion = crate::invocation::OwnerCompletion {
            output,
            failure,
            source,
        };
        let receipt = session.agent.deliver_checked_effect_for_run(
            &run_id,
            &invocation_id,
            &request_digest,
            &completion_token,
            completion,
        )?;
        let disposition = match receipt {
            crate::CompletionReceipt::Queued => "queued",
            crate::CompletionReceipt::Refused { disposition } => disposition,
        };
        Ok(serde_json::json!({
            "disposition": disposition,
            "source": source.as_str(),
            "transport_authority": false,
        }))
    }

    /// Requests the execution of one pending deferred job. The invocation
    /// executes inside the owning handler at its next bounded poll.
    fn studio_effect_settle(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let queue = session.deferred_queue.clone().ok_or_else(|| {
            CompositionError::new(
                "deferred_effects_disabled",
                "deferred effects are not enabled for this session",
            )
        })?;
        let run_id = params.get("run_id").and_then(Value::as_str);
        let invocation_id = required_str(params, "invocation_id")?;
        queue
            .lock()
            .map_err(|_| CompositionError::new("deferred_queue_poisoned", "queue lock poisoned"))?
            .request_settle(run_id, &invocation_id)?;
        Ok(serde_json::json!({ "settled": invocation_id }))
    }

    /// Gives one Automatic job of one run a distinct deterministic readiness
    /// horizon (in bounded host execution steps). This models a real wait
    /// window: the job stays queued while other work proceeds. It changes
    /// readiness order only — never reducer truth and never a fabricated
    /// result.
    fn studio_effect_ready_after(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let queue = session.deferred_queue.clone().ok_or_else(|| {
            CompositionError::new(
                "deferred_effects_disabled",
                "deferred effects are not enabled for this session",
            )
        })?;
        let run_id = required_str(params, "run_id")?;
        let invocation_id = required_str(params, "invocation_id")?;
        let steps = params
            .get("steps")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value >= 1 && *value <= 4096)
            .ok_or_else(|| {
                CompositionError::new(
                    "param_rejected",
                    "steps must be a positive integer of at most 4096",
                )
            })?;
        queue
            .lock()
            .map_err(|_| CompositionError::new("deferred_queue_poisoned", "queue lock poisoned"))?
            .set_ready_after(Some(&run_id), &invocation_id, steps)?;
        Ok(serde_json::json!({
            "run_id": run_id,
            "invocation_id": invocation_id,
            "ready_after_steps": steps,
            "wait_window": true,
        }))
    }

    /// Requests the execution of up to `limit` pending jobs of this session's
    /// queue. Returns the scoped keys that were marked.
    fn studio_effect_settle_all(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let queue = session.deferred_queue.clone().ok_or_else(|| {
            CompositionError::new(
                "deferred_effects_disabled",
                "deferred effects are not enabled for this session",
            )
        })?;
        let limit = params
            .get("limit")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(8);
        let (marked, ids) = {
            let mut q = queue.lock().map_err(|_| {
                CompositionError::new("deferred_queue_poisoned", "queue lock poisoned")
            })?;
            let ids = q.pending_ids();
            let mut marked = 0usize;
            let mut settled = Vec::new();
            for (run_id, invocation_id) in ids {
                if marked >= limit {
                    break;
                }
                if q.request_settle(Some(run_id.as_str()), &invocation_id)
                    .is_ok()
                {
                    marked += 1;
                    settled.push(
                        serde_json::json!({ "run_id": run_id, "invocation_id": invocation_id }),
                    );
                }
            }
            (marked, settled)
        };
        Ok(serde_json::json!({ "marked": marked, "settled": ids }))
    }

    /// Bounded Automatic execution over explicit independent runs, or over one
    /// collaboration through its unique coordinator entry. No Settle or
    /// simulated result input. Collaboration-owned child runs are never driven
    /// around their OrchestrationInstance: the instance path advances through
    /// the owning coordinator, and the run path refuses supervised ids.
    fn studio_effect_automatic_advance(
        &mut self,
        params: &Value,
    ) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        if let Some(rows) = params.get("run_ids").and_then(Value::as_array) {
            let run_ids = rows
                .iter()
                .map(|row| {
                    required_str(row, "run_id").or_else(|_| {
                        row.as_str().map(str::to_owned).ok_or_else(|| {
                            CompositionError::new("param_rejected", "run_ids must contain strings")
                        })
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let max_rounds = params
                .get("max_rounds")
                .and_then(Value::as_u64)
                .unwrap_or(32);
            let max_turns = params.get("max_turns").and_then(Value::as_u64).unwrap_or(2);
            let report = session.agent.drive_runs_automatic(
                &run_ids,
                u32::try_from(max_rounds).unwrap_or(u32::MAX),
                u32::try_from(max_turns).unwrap_or(u32::MAX),
            )?;
            let _ = Self::persist_profile_budget(session)?;
            return Ok(serde_json::json!({
                "rounds": report.rounds,
                "finished": report.finished,
                "coordinator": "run_scheduler",
                "progress": report.progress.iter().map(|row| serde_json::json!({
                    "run_id": row.run_id,
                    "status": row.status,
                    "turns_driven": row.turns_driven,
                    "terminal": row.terminal,
                    "turn_cap_reached": row.turn_cap_reached,
                })).collect::<Vec<_>>(),
                "pending": report.pending.iter().map(pending_effect_json).collect::<Vec<_>>(),
                "profile_budget": session.agent.profile_budget_ledger().map(|ledger| serde_json::json!({
                    "model_calls": ledger.model_calls,
                    "model_pending": ledger.model_pending,
                    "tool_executions": ledger.tool_executions,
                })),
                "mode": "automatic",
                "external_provider": false,
            }));
        }
        // Collaboration-owned child runs: advance through the owning
        // OrchestrationInstance coordinator only. Budget settlement, dependency
        // activation, cancellation and cleanup all stay on the actual owner.
        let instance_id = required_str(params, "instance_id")?;
        let max_actions = match params.get("max_actions") {
            None => crate::orchestration_instance::ORCH_DEFAULT_MAX_ACTIONS,
            Some(value) => value
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .filter(|v| {
                    *v >= 1 && *v <= crate::orchestration_instance::ORCH_MAX_ACTIONS_PER_ADVANCE
                })
                .ok_or_else(|| {
                    CompositionError::new(
                        "orchestration_invalid_work_amount",
                        format!(
                            "max_actions must be in 1..={}",
                            crate::orchestration_instance::ORCH_MAX_ACTIONS_PER_ADVANCE
                        ),
                    )
                })?,
        };
        let max_rounds = params
            .get("max_rounds")
            .and_then(Value::as_u64)
            .unwrap_or(32)
            .clamp(1, 64);
        let instance = session
            .orchestration_instances
            .get_mut(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        let mut rounds = 0u64;
        let mut actions_total = 0u64;
        let mut progressed_any = false;
        let mut last_phase = instance.phase().as_str().to_owned();
        for _ in 0..max_rounds {
            let view = instance.advance(&mut session.agent, max_actions)?;
            rounds += 1;
            actions_total += u64::try_from(view.actions).unwrap_or(u64::MAX);
            progressed_any |= view.progressed;
            view.phase.as_str().clone_into(&mut last_phase);
            if !view.progressed {
                break;
            }
        }
        let pending = instance
            .active_children()
            .iter()
            .filter_map(|child| {
                session
                    .agent
                    .pending_effects(&child.session_id, &child.run_id)
                    .ok()
            })
            .flatten()
            .collect::<Vec<_>>();
        Ok(serde_json::json!({
            "rounds": rounds,
            "actions": actions_total,
            "progressed": progressed_any,
            "finished": !instance.has_active_children() || instance.is_closed(),
            "coordinator": "orchestration_instance",
            "instance_id": instance_id,
            "phase": last_phase,
            "pending": pending.iter().map(pending_effect_json).collect::<Vec<_>>(),
            "profile_budget": session.agent.profile_budget_ledger().map(|ledger| serde_json::json!({
                "model_calls": ledger.model_calls,
                "model_pending": ledger.model_pending,
                "tool_executions": ledger.tool_executions,
            })),
            "mode": "automatic",
            "external_provider": false,
        }))
    }

    /// Every owner delivery classification of one task, including refusals.
    fn studio_effect_delivery_log(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let rows = session.agent.effect_delivery_log_for_run(&run_id)?;
        Ok(serde_json::json!({
            "run_id": run_id,
            "deliveries": rows
                .iter()
                .map(|row| {
                    serde_json::json!({
                        "invocation_id": row.invocation_id,
                        "disposition": row.disposition,
                        "outcome_shape": row.outcome_shape,
                        "source": row.source,
                        "request_digest": row.request_digest,
                        "completion_digest": row.completion_digest,
                        "adapter_id": row.adapter_id,
                        "profile_digest": row.profile_digest,
                        "policy_digest": row.policy_digest,
                        "received_at_ms": row.received_at_ms,
                    })
                })
                .collect::<Vec<_>>(),
        }))
    }

    fn studio_effect_time_decisions(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let rows = session.agent.effect_time_decisions_for_run(&run_id)?;
        Ok(serde_json::json!({
            "run_id": run_id,
            "decisions": rows.iter().map(|row| serde_json::json!({
                "invocation_id": row.invocation_id,
                "deadline_kind": row.deadline_kind,
                "observed_at_ms": row.observed_at_ms,
                "deadline_ms": row.deadline_ms,
                "disposition": row.disposition,
            })).collect::<Vec<_>>(),
            "replay_reads_clock": false,
        }))
    }

    fn studio_effect_origins(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let rows = session.agent.tool_origins_for_run(&run_id);
        Ok(serde_json::json!({
            "run_id": run_id,
            "origins": rows.iter().map(|row| serde_json::json!({
                "run_id": row.run_id,
                "model_occurrence": row.model_occurrence,
                "model_attempt": row.model_attempt,
                "model_node_id": row.model_node_id,
                "model_component": row.model_component,
                "action_digest": row.action_digest,
                "tool_occurrence": row.tool_occurrence,
                "tool_node_id": row.tool_node_id,
                "tool_attempt": row.tool_attempt,
                "input_port": row.input_port,
                "input_slot": row.input_slot,
            })).collect::<Vec<_>>(),
        }))
    }

    fn studio_effect_close(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let queue = session.deferred_queue.clone().ok_or_else(|| {
            CompositionError::new("deferred_effects_disabled", "effects are not enabled")
        })?;
        let pending = queue
            .lock()
            .map_err(|_| CompositionError::new("deferred_queue_poisoned", "queue lock poisoned"))?
            .close();
        Ok(serde_json::json!({
            "closed": true,
            "pending": pending.iter().map(|(run_id, invocation_id)| serde_json::json!({
                "run_id": run_id, "invocation_id": invocation_id,
            })).collect::<Vec<_>>(),
            "transport_cancelled": false,
        }))
    }

    /// Explicitly closes the mandatory recovery of one Unknown (lost) attempt.
    /// The reducer's own retry decision and attempt budget govern what follows.
    fn studio_effect_resolve_recovery(
        &mut self,
        params: &Value,
    ) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        let occurrence = required_str(params, "occurrence")?;
        let attempt = params
            .get("attempt")
            .and_then(Value::as_u64)
            .ok_or_else(|| CompositionError::new("param_rejected", "missing attempt"))?;
        let resolved = session.agent.resolve_effect_recovery_for_run(
            &run_id,
            &occurrence,
            u32::try_from(attempt).unwrap_or(u32::MAX),
        )?;
        Ok(serde_json::json!({ "resolved": resolved }))
    }

    fn studio_harness_assemble(&self, params: &Value) -> Result<Value, CompositionError> {
        let text = params
            .get("document")
            .map(|value| {
                if let Some(text) = value.as_str() {
                    text.to_owned()
                } else {
                    value.to_string()
                }
            })
            .ok_or_else(|| CompositionError::new("harness_rejected", "missing document"))?;
        let assembled = crate::user_harness::assemble_user_harness(&text)?;
        let workflow = assembled.assembly.to_workflow_json();
        let document = crate::document::WorkflowDocument::parse(&workflow)?;
        let admission = crate::inspect_document(&self.world, &document)?;
        let module = if let (Some(id), Some(version)) = (
            assembled.harness.module_id.as_deref(),
            assembled.harness.module_version.as_deref(),
        ) {
            Some(crate::module::module_to_json(
                &assembled.assembly.as_module(id, version)?,
            ))
        } else {
            None
        };
        Ok(serde_json::json!({
            "harness_id": assembled.harness.id,
            "version": assembled.harness.version,
            "max_steps": assembled.harness.max_steps,
            "prompt_template": assembled.harness.prompt_template,
            "bounded_unrolling": assembled.assembly.bounded_unrolling,
            "lowering": assembled.harness.lowering,
            "source_map": assembled.source_map_json(),
            "profile_bindings": assembled.profile_bindings_json(),
            "implementation_bindings": assembled.implementation_bindings_json(),
            "document": serde_json::from_str::<Value>(&workflow).unwrap_or(Value::Null),
            "plan_digest_hex": admission.plan_digest_hex(),
            "invocation_policy_digest": admission.invocation_policy_digest(),
            "module": module,
        }))
    }

    /// Joins a finished run's handler completions to the harness source map.
    /// The run must already be terminal in this session. No handler is called.
    fn studio_harness_trace(&self, params: &Value) -> Result<Value, CompositionError> {
        let session = self.session(params)?;
        let run_id = required_str(params, "run_id")?;
        let text = params
            .get("document")
            .map(|value| {
                if let Some(text) = value.as_str() {
                    text.to_owned()
                } else {
                    value.to_string()
                }
            })
            .ok_or_else(|| CompositionError::new("harness_rejected", "missing document"))?;
        let assembled = crate::user_harness::assemble_user_harness(&text)?;
        // A collaboration child run lives in the agent repository, not the
        // composition session store. Read whichever store already has the run.
        // This does not call a handler and does not copy events across stores.
        let store = if session.repo.report(&run_id).is_ok() {
            &session.repo
        } else {
            session.agent.repository()
        };
        let report = store.report(&run_id)?;
        let nodes = crate::user_harness::trace_invocations(
            &assembled.source_map,
            &report.invocations,
            &report.outputs,
        );
        let facts = store.control_facts(&run_id)?;
        // Cursor, guard history and the pinned envelope are already on the
        // committed store. This projection does not copy them into a second log.
        let turn = store.iterate_turn(&run_id)?;
        let budget = store.budget_view(&run_id)?;
        let named = |node_id: &str| {
            assembled
                .source_map
                .iter()
                .find(|row| row.lowered.iter().any(|lowered| lowered == node_id))
                .map(|row| row.user_node.clone())
        };
        let loops = turn
            .instances
            .iter()
            .filter(|row| row.opcode == "iterate")
            .map(|row| {
                serde_json::json!({
                    "occurrence": row.occurrence,
                    "parent": row.parent,
                    // The iterate occurrence is itself a loop frame. Ancestor
                    // `iter.` segments are the loops already entered around it.
                    "level": row.occurrence.matches("iter.").count() + 1,
                    "lifecycle": row.lifecycle,
                    "outcome": row.outcome,
                    "active": row.active,
                    "next_index": row.next_index,
                    "retired": row.retired,
                    "source_snapshot": row.source_snapshot,
                    "carry": row.carry,
                    "guards": row.guard_history,
                    "failure_latched": row.failure_latched,
                })
            })
            .collect::<Vec<_>>();
        let iteration_accounting = store.iteration_accounting(&run_id)?;
        let memory_snapshots = report
            .invocations
            .iter()
            .flat_map(|call| {
                call.inputs.iter().filter_map(move |(port, text)| {
                    observed_snapshot_identity(text).map(|identity| {
                        serde_json::json!({
                            "node_id": call.node_id,
                            "occurrence": call.occurrence,
                            "port": port,
                            "identity": identity.to_json(),
                        })
                    })
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({
            "run_id": report.run_id,
            "terminal": report.workflow_outcome,
            "projection": {
                "live": report.live_projection_hex,
                "replay": report.replay_projection_hex,
                "scope": "in_process_store_model",
            },
            "iteration_accounting": {
                "metric": iteration_accounting.metric,
                "mode": iteration_accounting.mode,
                "entered": iteration_accounting.entered(),
                "entries": iteration_accounting.entries.iter().map(|entry| serde_json::json!({
                    "loop_occurrence": entry.loop_occurrence,
                    "iteration": entry.iteration,
                })).collect::<Vec<_>>(),
                "guard_evaluations": iteration_accounting.guard_evaluations,
                "terminal_leaf_invocations": iteration_accounting.terminal_leaf_invocations,
                "successful_retirements": iteration_accounting.successful_retirements,
            },
            "memory_snapshots": memory_snapshots,
            "budget_refusals": report.budget_refusals.iter().map(refusal_json).collect::<Vec<_>>(),
            "budget": {
                "limits": report.budget_limits.to_json(),
                "observed": {
                    "model_calls": budget.observation.model_calls,
                    "tool_calls": budget.observation.tool_calls,
                    "invocations": budget.observation.invocations,
                    "loop_iterations": budget.observation.loop_iterations,
                    "retry_occurrences": budget.observation.retry_occurrences,
                },
            },
            "nodes": nodes,
            "branches": facts.branches.iter().map(|row| serde_json::json!({
                "user_node": named(&row.node_id),
                "lowered_node": row.node_id,
                "ordinal": row.ordinal,
                "child": row.child,
                "occurrence": row.occurrence,
            })).collect::<Vec<_>>(),
            "carries": facts.carries.iter().map(|row| serde_json::json!({
                "user_node": named(&row.node_id),
                "lowered_node": row.node_id,
                "port": row.port,
                "value": row.value,
                "occurrence": row.occurrence,
            })).collect::<Vec<_>>(),
            "loops": loops,
        }))
    }

    fn studio_instance_seal(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let rows = params
            .get("profiles")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                CompositionError::new("profile_rejected", "profiles must be an array")
            })?;
        let mut pairs = Vec::new();
        for row in rows {
            pairs.push((
                required_str(row, "component")?,
                required_str(row, "profile_id")?,
                required_str(row, "profile_version")?,
            ));
        }
        let borrowed: Vec<(&str, &str, &str)> = pairs
            .iter()
            .map(|(component, id, version)| (component.as_str(), id.as_str(), version.as_str()))
            .collect();
        let (_, session) = self.session_mut(params)?;
        let digest = session
            .agent
            .seal_instance_profiles(&instance_id, &borrowed)?;
        Ok(serde_json::json!({
            "instance_id": instance_id,
            "profile_digest": digest,
        }))
    }

    fn studio_workspace_prepare(&mut self, params: &Value) -> Result<Value, CompositionError> {
        {
            let (_, session) = self.session_mut(params)?;
            session.agent.bootstrap_builtin_adapters()?;
        }
        let harness_text = params
            .get("harness")
            .map(|value| {
                if let Some(text) = value.as_str() {
                    text.to_owned()
                } else {
                    value.to_string()
                }
            })
            .ok_or_else(|| CompositionError::new("harness_rejected", "missing harness"))?;
        let assembled = crate::user_harness::assemble_user_harness(&harness_text)?;
        let workflow =
            crate::document::WorkflowDocument::parse(&assembled.assembly.to_workflow_json())?;
        let profile_value = params
            .get("profile")
            .cloned()
            .ok_or_else(|| CompositionError::new("profile_rejected", "missing profile"))?;
        let instance_name =
            optional_str(params, "instance_name")?.unwrap_or_else(|| "primary".to_owned());
        let execution_id = required_str(params, "execution_id")?;
        let collab_id = required_str(params, "instance_id")?;
        let task = params
            .get("task")
            .and_then(Value::as_str)
            .unwrap_or("weather report")
            .to_owned();
        let (definition_digest, profile_digest, seal, pin, agent_instance_id) = {
            let (_, session) = self.session_mut(params)?;
            let profile = crate::adapter_profile::profile_from_value(
                &profile_value,
                session.agent.registry_mut(),
            )?;
            let profile_id = profile.profile_id.clone();
            let profile_version = profile.profile_version.clone();
            let profile_digest = profile.profile_digest.clone();
            let pin = profile.implementation_pin.clone();
            session.agent.profiles_mut().register(profile)?;
            let definition = crate::AgentDefinition::new(
                "worker",
                "1.0.0",
                workflow,
                "task",
                "answer",
                vec![
                    crate::AgentAdapterBinding {
                        component: "h-model".to_owned(),
                        adapter_id: "react-model".to_owned(),
                        role: "agent".to_owned(),
                    },
                    crate::AgentAdapterBinding {
                        component: "h-tool".to_owned(),
                        adapter_id: "search".to_owned(),
                        role: "tool".to_owned(),
                    },
                ],
                vec!["worker".to_owned()],
            )?;
            let definition_digest = definition.definition_digest.clone();
            session.agent.register_definition(definition)?;
            let agent_instance_id = session
                .agent
                .instantiate("worker", "1.0.0", &instance_name)?;
            let seal = session.agent.seal_instance_profiles(
                &agent_instance_id,
                &[("h-model", profile_id.as_str(), profile_version.as_str())],
            )?;
            (
                definition_digest,
                profile_digest,
                seal,
                pin,
                agent_instance_id,
            )
        };
        let document = serde_json::json!({
            "format": "agentflow.orchestration.experimental",
            "format_version": 1,
            "id": "studio-collab",
            "version": "1.0.0",
            "entry_task": task,
            "agents": [{
                "node": "worker",
                "definition": "worker",
                "version": "1.0.0",
                "instance_name": instance_name,
                "capabilities": []
            }],
            "steps": [{
                "id": "t1",
                "kind": "task",
                "agent": "worker",
                "input": task,
                "max_turns": 8
            }],
            "edges": [],
            "budget": {
                "max_delegations": 8,
                "max_depth": 2,
                "max_tasks": 8,
                "max_turns_per_run": 8,
                "model_calls": 16,
                "tool_calls": 16
            }
        });
        let mut prepare_params = params.clone();
        if let Some(object) = prepare_params.as_object_mut() {
            object.insert("document".to_owned(), document.clone());
            object.insert("instance_id".to_owned(), Value::String(collab_id));
            object.insert("execution_id".to_owned(), Value::String(execution_id));
        }
        let prepared = self.agent_orch_instance_prepare(&prepare_params)?;
        Ok(serde_json::json!({
            "definition_digest": definition_digest,
            "profile_digest": profile_digest,
            "seal_digest": seal,
            "implementation_pin": pin,
            "agent_instance_id": agent_instance_id,
            "bounded_unrolling": assembled.assembly.bounded_unrolling,
            "document": document,
            "prepared": prepared,
        }))
    }

    fn studio_project_save_runtime(&self, params: &Value) -> Result<Value, CompositionError> {
        let name = required_str(params, "name")?;
        let mut project = crate::AuthoringProject::open(self.project_dir(&name)?)?;
        let session = self.session(params)?;
        let mut saved = Vec::new();
        for provider in session.agent.providers().iter() {
            let document = provider.canonical_json();
            let asset = registry_asset_name(&provider.provider_id, &provider.definition_digest);
            project.save_provider(&asset, &document.to_string())?;
            saved.push(serde_json::json!({"kind": "provider", "asset": asset, "digest": provider.definition_digest}));
        }
        for definition in session.agent.tool_definition_catalog().values() {
            let document = definition.canonical_json();
            let asset = registry_asset_name(&definition.tool_id, &definition.definition_digest);
            project.save_tool(&asset, &document.to_string())?;
            saved.push(serde_json::json!({"kind": "tool", "asset": asset, "digest": definition.definition_digest}));
        }
        for profile in session.agent.profiles().iter() {
            let document = profile.canonical_json();
            let asset = registry_asset_name(&profile.profile_id, &profile.profile_digest);
            project.save_profile(&asset, &document.to_string())?;
            saved.push(serde_json::json!({"kind": "profile", "asset": asset, "digest": profile.profile_digest}));
        }
        Ok(serde_json::json!({
            "project": name,
            "saved": saved,
            "canonical_assets": true,
            "frontend_state_required": false,
        }))
    }

    /// Rebuilds all adapter/authoring assets in an empty temporary runtime.
    /// Nothing is committed to the live session until every reference, profile
    /// seal, agent definition and compile/admission check has succeeded.
    fn studio_project_restore(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let name = required_str(params, "name")?;
        let project = crate::AuthoringProject::open(self.project_dir(&name)?)?;
        project.admit_dependencies()?;
        project.check_references()?;
        let mcp_redeclare = match params.get("mcp_redeclare") {
            None => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => {
                return Err(CompositionError::new(
                    "mcp_restore_rejected",
                    "mcp_redeclare must be the boolean true when explicitly requested",
                ));
            }
        };
        let mcp_redeclaration = if mcp_redeclare {
            let session_id = required_str(params, "session_id")?;
            if self.mcp_local_session.as_deref() != Some(session_id.as_str()) {
                return Err(CompositionError::new(
                    "mcp_restore_rejected",
                    "MCP redeclaration does not own this manager's attached session",
                ));
            }
            let host = self.mcp_local.as_ref().ok_or_else(|| {
                CompositionError::new(
                    "mcp_restore_rejected",
                    "no explicitly verified MCP host exists to redeclare",
                )
            })?;
            if host.adapter.status()["closed"].as_bool() != Some(false) {
                return Err(CompositionError::new(
                    "mcp_restore_rejected",
                    "a closed MCP host cannot be reactivated by project restore",
                ));
            }
            Some((host.adapter.clone(), host.admissions.clone()))
        } else {
            None
        };
        let (_, session) = self.session_mut(params)?;
        if !session.agent.repository().is_empty()
            || session.agent.instance_ids().next().is_some()
            || session.deferred_queue.is_some()
        {
            return Err(CompositionError::new(
                "project_restore_non_empty",
                "restore requires a fresh Studio session without runs, instances or effect config",
            ));
        }
        let world = crate::CompileWorld::load()?;
        let mut restored = crate::AgentRuntime::new(world.clone(), crate::AdapterRegistry::new());
        restored.bootstrap_builtin_adapters()?;
        if let Some((adapter, _)) = &mcp_redeclaration {
            let adapter: Arc<dyn crate::adapter::ToolAdapter> = adapter.clone();
            restored.registry_mut().register_tool(adapter)?;
        }
        let mut restored_mcp_tools = 0usize;
        let mut declared_local_tools = 0usize;
        if let Some(rows) = params.get("local_tools").and_then(Value::as_array) {
            for row in rows {
                let adapter = local_tool_from_declaration(row)?;
                restored.registry_mut().register_tool(Arc::new(adapter))?;
                declared_local_tools += 1;
            }
        }
        // Host-declared offline provider transports: the owning process
        // re-declares the transports it serves before the saved version
        // dependencies re-admit, so a provider-bound agent restores against
        // the same pinned implementations. Declarations are transport-level
        // only — never credential material, never a network claim.
        let mut declared_transports = 0usize;
        let mut declared_bindings = 0usize;
        if let Some(rows) = params.get("provider_transports").and_then(Value::as_array) {
            for row in rows {
                restore_provider_transport_declaration(&mut restored, row)?;
                declared_transports += 1;
            }
        }
        let mut providers = 0usize;
        let mut tools = 0usize;
        let mut profiles = 0usize;
        let mut adapter_documents = Vec::new();
        for file in project.manifest().profiles.clone() {
            let asset = file.strip_suffix(".profile.json").ok_or_else(|| {
                CompositionError::new("project_asset_rejected", "invalid adapter asset name")
            })?;
            let text = project.read_asset("profile", asset)?;
            let document: Value = serde_json::from_str(&text).map_err(|error| {
                CompositionError::new("project_asset_rejected", error.to_string())
            })?;
            let format = document
                .get("format")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    CompositionError::new(
                        "adapter_restore_unknown_format",
                        format!("asset {file} has no restorable adapter format"),
                    )
                })?;
            if ![
                crate::extension::PROVIDER_FORMAT,
                crate::extension::TOOL_DEFINITION_FORMAT,
                crate::adapter_profile::PROFILE_FORMAT,
            ]
            .contains(&format)
            {
                return Err(CompositionError::new(
                    "adapter_restore_unknown_format",
                    format!("asset {file} has no restorable adapter format"),
                ));
            }
            adapter_documents.push((file, document));
        }
        // Dependency phases are semantic, never filename ordering: tool
        // definitions first (leaf dependencies), then the host-declared
        // provider bindings whose bound adapters the saved provider documents
        // pin, then the provider documents themselves, then profiles.
        for expected in [
            crate::extension::TOOL_DEFINITION_FORMAT,
            crate::extension::PROVIDER_FORMAT,
            crate::adapter_profile::PROFILE_FORMAT,
        ] {
            for (_, document) in adapter_documents.iter().filter(|(_, document)| {
                document.get("format").and_then(Value::as_str) == Some(expected)
            }) {
                match expected {
                    crate::extension::PROVIDER_FORMAT => {
                        restore_provider_document(&mut restored, document)?;
                        providers += 1;
                    }
                    crate::extension::TOOL_DEFINITION_FORMAT => {
                        let definition = crate::extension::ToolDefinition::from_value(
                            document,
                            restored.registry(),
                        )?;
                        if definition.implementation_id == crate::mcp_local::MCP_LOCAL_ADAPTER_ID {
                            let expected = mcp_redeclaration
                                .as_ref()
                                .and_then(|(_, admissions)| {
                                    admissions.iter().find(|admission| {
                                        admission.definition.tool_id == definition.tool_id
                                            && admission.definition.version == definition.version
                                    })
                                })
                                .ok_or_else(|| {
                                    CompositionError::new(
                                        "mcp_restore_rejected",
                                        "an MCP definition lacks an exact fixed-host redeclaration",
                                    )
                                })?;
                            if expected.definition.definition_digest != definition.definition_digest
                            {
                                return Err(CompositionError::new(
                                    "mcp_restore_rejected",
                                    "restored MCP schema or implementation digest differs from its live seal",
                                ));
                            }
                            restored_mcp_tools += 1;
                        }
                        restored.register_tool_definition(definition)?;
                        tools += 1;
                    }
                    _ => {
                        let profile = crate::adapter_profile::profile_from_value(
                            document,
                            restored.registry(),
                        )?;
                        restored.profiles_mut().register(profile)?;
                        profiles += 1;
                    }
                }
            }
            if expected == crate::extension::TOOL_DEFINITION_FORMAT {
                // The tool definitions the bindings declare are restored;
                // the bound provider model adapters can now be rebuilt.
                if let Some(rows) = params.get("provider_bindings").and_then(Value::as_array) {
                    for row in rows {
                        restore_provider_binding_declaration(&mut restored, row)?;
                        declared_bindings += 1;
                    }
                }
            }
        }
        if mcp_redeclaration.is_some()
            && restored_mcp_tools != crate::mcp_local::MCP_LOCAL_MAX_TOOL_KINDS
        {
            return Err(CompositionError::new(
                "mcp_restore_rejected",
                "MCP redeclaration requires exactly the two originally sealed tool definitions",
            ));
        }
        let mut restored_agents = Vec::new();
        for file in project.manifest().agents.clone() {
            let asset_name = file.strip_suffix(".agent.json").ok_or_else(|| {
                CompositionError::new("project_asset_rejected", "invalid agent asset name")
            })?;
            let asset_text = project.read_asset("agent", asset_name)?;
            let asset: Value = serde_json::from_str(&asset_text).map_err(|error| {
                CompositionError::new("project_asset_rejected", error.to_string())
            })?;
            let binding_rows =
                asset
                    .get("bindings")
                    .and_then(Value::as_array)
                    .ok_or_else(|| {
                        CompositionError::new(
                            "adapter_restore_incomplete",
                            format!("agent {asset_name} lacks its actual saved adapter bindings"),
                        )
                    })?;
            let mut bindings = Vec::new();
            for row in binding_rows {
                bindings.push(crate::AgentAdapterBinding {
                    component: required_str(row, "component")?,
                    adapter_id: required_str(row, "adapter_id")?,
                    role: required_str(row, "role")?,
                });
            }
            let harness_name = required_str(&asset, "harness")?;
            let harness_text = project.read_asset("harness", &harness_name)?;
            let assembled = crate::user_harness::assemble_user_harness(&harness_text)?;
            if asset.get("harness_version").and_then(Value::as_str)
                != Some(assembled.harness.version.as_str())
            {
                return Err(CompositionError::new(
                    "adapter_restore_version_conflict",
                    format!("agent {asset_name} harness version does not match the project asset"),
                ));
            }
            let harness_workflow =
                crate::WorkflowDocument::parse(&assembled.assembly.to_workflow_json())?;
            let harness_admission = crate::document::inspect_document(&world, &harness_workflow)?;
            let (workflow, admission) = if let Some(saved_workflow) = asset.get("workflow") {
                let text = match saved_workflow.as_str() {
                    Some(text) => text.to_owned(),
                    None => saved_workflow.to_string(),
                };
                let candidate = crate::WorkflowDocument::parse(&text)?;
                let candidate_admission = crate::document::inspect_document(&world, &candidate)?;
                if candidate_admission.plan_digest_hex() != harness_admission.plan_digest_hex() {
                    return Err(CompositionError::new(
                        "agent_workflow_diverged",
                        format!(
                            "agent {asset_name} saved skill workflow does not lower to the saved harness plan"
                        ),
                    ));
                }
                (candidate, candidate_admission)
            } else {
                (harness_workflow, harness_admission)
            };
            if let Some(saved) = asset
                .get("invocation_policy_digest")
                .and_then(Value::as_str)
            {
                if saved != admission.invocation_policy_digest() {
                    return Err(CompositionError::new(
                        "invocation_policy_seal_diverged",
                        format!("agent {asset_name} policy seal changed during restore"),
                    ));
                }
            }
            let id = required_str(&asset, "id")?;
            let version = required_str(&asset, "version")?;
            let task_input = required_str(&asset, "task_input")?;
            let result_output = required_str(&asset, "result_output")?;
            let capabilities = asset
                .get("capabilities")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let definition = crate::AgentDefinition::new(
                &id,
                &version,
                workflow,
                &task_input,
                &result_output,
                bindings,
                capabilities,
            )?
            .with_tool_pins(tool_pin_map(asset.get("tool_pins"))?)?;
            let definition = if asset.get("skill_dependency_bindings").is_some() {
                definition.with_skill_dependency_bindings(dependency_bindings_from_value(
                    asset.get("skill_dependency_bindings"),
                )?)?
            } else {
                definition
            };
            if asset
                .get("definition_digest")
                .and_then(Value::as_str)
                .is_some_and(|saved| saved != definition.definition_digest)
            {
                return Err(CompositionError::new(
                    "adapter_restore_definition_conflict",
                    format!("agent {asset_name} definition digest changed during restore"),
                ));
            }
            if let Some(saved_catalog) = asset.get("skill_catalog").and_then(Value::as_array) {
                let saved = saved_catalog
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                if saved != definition.skill_catalog() {
                    return Err(CompositionError::new(
                        "agent_skill_catalog_diverged",
                        format!("agent {asset_name} skill catalog changed during restore"),
                    ));
                }
            }
            let definition_digest = definition.definition_digest.clone();
            let skill_catalog = definition.skill_catalog();
            restored.register_definition(definition)?;
            let instance_name = required_str(&asset, "instance_name")?;
            let instance_id = restored.instantiate(&id, &version, &instance_name)?;
            let pair_rows = asset
                .get("profiles")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let pairs = pair_rows
                .iter()
                .map(|row| {
                    Ok((
                        required_str(row, "component")?,
                        required_str(row, "profile_id")?,
                        required_str(row, "profile_version")?,
                    ))
                })
                .collect::<Result<Vec<_>, CompositionError>>()?;
            let borrowed = pairs
                .iter()
                .map(|(component, id, version)| (component.as_str(), id.as_str(), version.as_str()))
                .collect::<Vec<_>>();
            let profile_digest = if borrowed.is_empty() {
                None
            } else {
                Some(restored.seal_instance_profiles(&instance_id, &borrowed)?)
            };
            restored_agents.push(serde_json::json!({
                "id": id,
                "version": version,
                "definition_digest": definition_digest,
                "instance_id": instance_id,
                "instance_name": instance_name,
                "harness": harness_name,
                "skill_catalog": skill_catalog,
                "profiles": pair_rows,
                "profile_digest": profile_digest,
                "invocation_policy_digest": admission.invocation_policy_digest(),
            }));
        }
        Self::bind_project_context(session, &name)?;
        session.agent = restored;
        Ok(serde_json::json!({
            "project": name,
            "restored": true,
            "providers": providers,
            "tools": tools,
            "profiles": profiles,
            "agents": restored_agents,
            "provider_transports_restored": declared_transports,
            "provider_bindings_restored": declared_bindings,
            "local_tools_restored": declared_local_tools,
            "mcp_tools_restored": restored_mcp_tools,
            "mcp_host_redeclared_without_respawn": mcp_redeclaration.is_some(),
            "compile_admission_rechecked": true,
            "frontend_state_required": false,
            "runtime_runs_restored": false,
            "cross_process_semantic_replay": "BLOCKED",
        }))
    }

    /// Binds projection and historical-access identities to the actual
    /// Authoring Project. Switching a live workspace would otherwise mix its
    /// Profile budget and Run access facts with another project's records.
    fn bind_project_context(session: &mut Session, name: &str) -> Result<(), CompositionError> {
        if session.project_id == name {
            return Ok(());
        }
        if !session.repo.is_empty()
            || !session.agent.repository().is_empty()
            || session.agent.session_ids().next().is_some()
            || session.agent.instance_ids().next().is_some()
            || session.projection_store.is_some()
        {
            return Err(CompositionError::new(
                "project_context_switch_rejected",
                "cannot change the Authoring Project of a nonempty or persistent Session",
            ));
        }
        name.clone_into(&mut session.project_id);
        session
            .repo
            .set_historical_access_context(session.id.clone(), name.to_owned());
        session
            .agent
            .repository_mut()
            .set_historical_access_context(session.id.clone(), name.to_owned());
        Ok(())
    }

    fn project_dir(&self, name: &str) -> Result<PathBuf, CompositionError> {
        if !crate::project::safe_project_token(name) {
            return Err(CompositionError::new(
                "project_path_rejected",
                "project name must be an ascii token",
            ));
        }
        let root = self.project_root.as_ref().ok_or_else(|| {
            CompositionError::new(
                "studio_project_unconfigured",
                "the bridge was started without --projects",
            )
        })?;
        Ok(root.join(name))
    }

    fn studio_project_create(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let name = required_str(params, "name")?;
        let path = self.project_dir(&name)?;
        let project = crate::AuthoringProject::create(&path, &name)?;
        let (_, session) = self.session_mut(params)?;
        Self::bind_project_context(session, &name)?;
        Ok(serde_json::json!({
            "name": project.manifest().name,
            "assets": project.manifest().to_public_json(),
        }))
    }

    fn studio_project_open(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let name = required_str(params, "name")?;
        let project = crate::AuthoringProject::open(self.project_dir(&name)?)?;
        let (_, session) = self.session_mut(params)?;
        Self::bind_project_context(session, &name)?;
        Ok(serde_json::json!({
            "name": project.manifest().name,
            "assets": project.manifest().to_public_json(),
            "dependencies": project.dependencies(),
        }))
    }

    fn studio_project_save(&self, params: &Value) -> Result<Value, CompositionError> {
        let name = required_str(params, "name")?;
        let kind = required_str(params, "kind")?;
        let asset = required_str(params, "asset")?;
        let text = params
            .get("document")
            .map(|value| {
                if let Some(text) = value.as_str() {
                    text.to_owned()
                } else {
                    value.to_string()
                }
            })
            .ok_or_else(|| CompositionError::new("project_asset_rejected", "missing document"))?;
        let mut project = crate::AuthoringProject::open(self.project_dir(&name)?)?;
        let path = project.write_asset_public(&kind, &asset, &text)?;
        Ok(serde_json::json!({
            "saved": path.file_name().and_then(|name| name.to_str()).unwrap_or(""),
            "kind": kind,
        }))
    }

    fn studio_project_read(&self, params: &Value) -> Result<Value, CompositionError> {
        let name = required_str(params, "name")?;
        let kind = required_str(params, "kind")?;
        let asset = required_str(params, "asset")?;
        let project = crate::AuthoringProject::open(self.project_dir(&name)?)?;
        let text = project.read_asset(&kind, &asset)?;
        Ok(serde_json::json!({
            "kind": kind,
            "asset": asset,
            "document": serde_json::from_str::<Value>(&text).unwrap_or(Value::String(text)),
        }))
    }

    fn studio_project_export(&self, params: &Value) -> Result<Value, CompositionError> {
        let name = required_str(params, "name")?;
        let project = crate::AuthoringProject::open(self.project_dir(&name)?)?;
        if params.get("inline").and_then(Value::as_bool) == Some(true) {
            return Ok(serde_json::json!({
                "project": name,
                "bundle": project.inline_bundle()?,
            }));
        }
        let destination = required_str(params, "destination")?;
        let exported = project.export_bundle(self.project_dir(&destination)?)?;
        Ok(serde_json::json!({
            "project": name,
            "destination": destination,
            "manifest": crate::AuthoringProject::open(exported)?.manifest().to_public_json(),
        }))
    }

    fn studio_project_import(&self, params: &Value) -> Result<Value, CompositionError> {
        let name = required_str(params, "name")?;
        let imported = if let Some(bundle) = params.get("bundle") {
            let staging_name = format!("{name}-inline-staging-{}", std::process::id());
            crate::AuthoringProject::import_inline_bundle(
                bundle,
                self.project_dir(&staging_name)?,
                self.project_dir(&name)?,
            )?
        } else {
            let source = required_str(params, "source")?;
            crate::AuthoringProject::import_bundle(
                self.project_dir(&source)?,
                self.project_dir(&name)?,
            )?
        };
        Ok(serde_json::json!({
            "source": params.get("source").and_then(Value::as_str).unwrap_or("inline-bundle"),
            "project": name,
            "manifest": imported.manifest().to_public_json(),
            "atomic_authoring_publication": true,
            "durable_runtime_transaction": false,
        }))
    }

    fn studio_project_list(&self, _params: &Value) -> Result<Value, CompositionError> {
        let root = self.project_root.as_ref().ok_or_else(|| {
            CompositionError::new(
                "studio_project_unconfigured",
                "the bridge was started without --projects",
            )
        })?;
        let mut names = Vec::new();
        if root.is_dir() {
            for entry in std::fs::read_dir(root).map_err(|error| {
                CompositionError::new("project_dir_unreadable", error.to_string())
            })? {
                let entry = entry.map_err(|error| {
                    CompositionError::new("project_dir_unreadable", error.to_string())
                })?;
                if entry.path().join("manifest.json").is_file() {
                    if let Some(name) = entry.file_name().to_str() {
                        if crate::project::safe_project_token(name) {
                            names.push(name.to_owned());
                        }
                    }
                }
            }
        }
        names.sort();
        Ok(serde_json::json!({ "projects": names }))
    }

    fn agent_bootstrap(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let digest = session.agent.bootstrap_builtin_adapters()?;
        Ok(serde_json::json!({
            "adapter_digest": digest,
            "model_adapters": session.agent.registry_mut().model_len(),
            "tool_adapters": session.agent.registry_mut().tool_len(),
        }))
    }

    fn agent_registry_snapshot(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        Ok(serde_json::json!({
            "adapter_digest": session.agent.adapter_digest(),
            "model_adapters": session.agent.registry_mut().model_len(),
            "tool_adapters": session.agent.registry_mut().tool_len(),
        }))
    }

    fn agent_definition_register(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let id = required_str(params, "id")?;
        let version = required_str(params, "version")?;
        let task_input = optional_str(params, "task_input")?.unwrap_or_else(|| "task".to_owned());
        let result_output =
            optional_str(params, "result_output")?.unwrap_or_else(|| "answer".to_owned());
        let document = parse_document(params)?;
        let mut bindings = Vec::new();
        if let Some(rows) = params.get("bindings").and_then(Value::as_array) {
            for row in rows {
                bindings.push(crate::AgentAdapterBinding {
                    component: required_str(row, "component")?,
                    adapter_id: required_str(row, "adapter_id")?,
                    role: required_str(row, "role")?,
                });
            }
        }
        let capabilities = params
            .get("capabilities")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let definition = crate::AgentDefinition::new(
            &id,
            &version,
            document,
            &task_input,
            &result_output,
            bindings,
            capabilities,
        )?
        .with_tool_pins(tool_pin_map(params.get("tool_pins"))?)?;
        let definition = if params.get("skill_dependency_bindings").is_some() {
            definition.with_skill_dependency_bindings(dependency_bindings_from_value(
                params.get("skill_dependency_bindings"),
            )?)?
        } else {
            definition
        };
        let digest = definition.definition_digest.clone();
        let skill_dependencies = definition.skill_dependency_evidence();
        session.agent.register_definition(definition)?;
        Ok(serde_json::json!({
            "id": id,
            "version": version,
            "definition_digest": digest,
            "skill_dependencies": skill_dependencies,
        }))
    }

    fn agent_instantiate(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let definition = required_str(params, "definition")?;
        let version = required_str(params, "version")?;
        let name = required_str(params, "name")?;
        let instance_id = session.agent.instantiate(&definition, &version, &name)?;
        Ok(serde_json::json!({"instance_id": instance_id, "name": name}))
    }

    fn agent_session_open(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let instance = required_str(params, "instance")?;
        let name = optional_str(params, "name")?.unwrap_or_else(|| "default".to_owned());
        let persistent = params.get("persistent").and_then(Value::as_bool) == Some(true);
        if persistent {
            Self::enable_persistent_agent(session)?;
        }
        let agent_session = if persistent {
            session.agent.open_persistent_session(&instance, &name)?
        } else {
            session.agent.open_session(&instance, &name)?
        };
        let evidence = if persistent {
            Self::persist_agent_state(session, &agent_session)?
        } else {
            Value::Null
        };
        Ok(serde_json::json!({
            "agent_session_id": agent_session,
            "instance_id": instance,
            "persistent": persistent,
            "reopenable": persistent,
            "evidence": evidence,
        }))
    }

    /// Safely closes a persistent Session only after every unfinished Run has a
    /// durable OwnerRelease. This is not cooperative cancellation.
    fn agent_session_hibernate(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        Self::ensure_session_not_orchestration_owned(session, &agent_session)?;
        let pending = session
            .agent
            .session(&agent_session)
            .ok_or_else(|| CompositionError::new("agent_session_unknown", agent_session.clone()))?
            .task_order
            .iter()
            .filter(|run_id| {
                session
                    .agent
                    .session(&agent_session)
                    .and_then(|record| record.tasks.get(*run_id))
                    .is_some_and(|task| task.terminal.is_none())
            })
            .cloned()
            .collect::<Vec<_>>();
        for run_id in pending {
            let view = session.agent.repository().r32_recovery_view(&run_id)?;
            if view["owner_released"] != true {
                session
                    .agent
                    .repository_mut()
                    .close_execution_owner(&run_id)?;
            }
        }
        session.agent.hibernate_session(&agent_session)?;
        let evidence = Self::persist_agent_state(session, &agent_session)?;
        Ok(json!({
            "agent_session_id": agent_session,
            "state": "closed",
            "reopenable": true,
            "reopen": "agent.session.reopen",
            "safe_point": "committed_owner_release_no_active_resources",
            "cancelled": false,
            "evidence": evidence,
        }))
    }

    /// Reopens the same original AgentSession from its latest verified record.
    /// Terminal history is restored read-only; unfinished Runs still need an
    /// explicit `agent.task.recover` with a host exit receipt.
    ///
    /// Outer shared Memory, Proposal, and Interaction state is merged strictly
    /// monotonically rather than overwritten, and any failure rolls back all
    /// staged environment, task, and budget changes atomically.
    fn agent_session_reopen(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let instance = required_str(params, "instance")?;
        let name = required_str(params, "name")?;

        // Snapshot prior live state so a failed reopen leaves zero partial
        // environment, task, session, or budget modifications.
        let prev_projection_store = session.projection_store.clone();
        let prev_budget_ledger = session.agent.profile_budget_ledger();
        let prev_env = Self::current_shared_environment(session);
        let mut prev_session_record: Option<(String, Option<crate::AgentSessionRecord>)> = None;
        let mut added_terminal_runs: Vec<String> = Vec::new();

        let outcome: Result<Value, CompositionError> = (|| {
            Self::enable_persistent_agent(session)?;
            let records = session
                .projection_store
                .as_ref()
                .expect("projection store")
                .list_sessions(&session.id, &session.project_id)?;
            let (mut record, historical_env) = records
                .into_iter()
                .filter(|(record, _)| record.instance_id == instance && record.name == name)
                .max_by_key(|(record, _)| record.revision)
                .ok_or_else(|| {
                    CompositionError::new(
                        "agent_session_history_missing",
                        format!("no persistent Session named {name} on the selected Instance"),
                    )
                })?;
            let current_budget = session
                .projection_store
                .as_ref()
                .and_then(|store| store.latest_budget())
                .cloned();
            if record.budget_revision > 0 {
                let historical = session
                    .projection_store
                    .as_ref()
                    .expect("projection store")
                    .verified_budget_revision(
                        &session.id,
                        &session.project_id,
                        record.budget_revision,
                    )?;
                let current = current_budget.as_ref().ok_or_else(|| {
                    CompositionError::new(
                        "persistent_budget_revision_mismatch",
                        "Session names a ledger revision but no current verified ledger exists",
                    )
                })?;
                current.verify_extension_of(&historical)?;
            }
            record.budget_revision = current_budget.as_ref().map_or(
                0,
                crate::persistent_session::ProfileBudgetSnapshot::revision,
            );
            let historical_versions = historical_env.memory_versions();
            if record.memory_versions != historical_versions {
                return Err(CompositionError::new(
                    "persistent_session_rejected",
                    "Session Memory version bindings differ from the restored AFMEM1 assets",
                ));
            }
            // Validate Session reopen eligibility BEFORE touching outer shared
            // environment or run tables.
            session.agent.validate_reopen_session(&record)?;
            // Merge outer shared environment strictly monotonically:
            // live outer state <- verified disk shared env <- reopened Session's
            // historical environment. Confirmed Memory, resolved Proposals, and
            // consumed Interactions can never roll back.
            let live_outer = Self::current_shared_environment(session);
            let merged_env = live_outer.merge_monotonic(&historical_env)?;
            record.memory_versions = merged_env.memory_versions();

            let task_terminal = record
                .task_order
                .iter()
                .filter_map(|run_id| record.tasks.get(run_id))
                .filter(|task| task.terminal.is_some())
                .map(|task| {
                    (
                        task.run_id.clone(),
                        task.terminal.clone(),
                        task.result.clone(),
                    )
                })
                .collect::<Vec<_>>();
            let nonterminal = record
                .task_order
                .iter()
                .filter(|run_id| {
                    record
                        .tasks
                        .get(*run_id)
                        .is_some_and(|task| task.terminal.is_none())
                })
                .cloned()
                .collect::<Vec<_>>();
            let agent_session = record.session_id.clone();
            prev_session_record = Some((
                agent_session.clone(),
                session.agent.session(&agent_session).cloned(),
            ));
            session.agent.reopen_session(record)?;
            let mut restored = 0usize;
            for (run_id, terminal, result) in task_terminal {
                let already_present = session.agent.repository().status_of(&run_id).is_ok();
                let (_, handler) = session.agent.persistent_execution(&instance, &run_id)?;
                let read_only = session
                    .agent
                    .repository_mut()
                    .restore_terminal_read_only(&run_id, handler)?;
                if !already_present {
                    added_terminal_runs.push(run_id.clone());
                }
                if read_only["handler_calls"] != 0 {
                    return Err(CompositionError::new(
                        "r32_read_only_replay_mismatch",
                        "terminal restoration invoked a business handler",
                    ));
                }
                let report = session.agent.repository().report(&run_id)?;
                let result_matches = result.is_none_or(|expected| {
                    report
                        .outputs
                        .last()
                        .is_some_and(|output| output.value == expected)
                        || report
                            .workflow_results
                            .iter()
                            .any(|row| row.value.as_deref() == Some(expected.as_str()))
                });
                if report.workflow_outcome.as_deref() != terminal.as_deref() || !result_matches {
                    return Err(CompositionError::new(
                        "persistent_session_rejected",
                        "restored terminal/result differs from the Session projection",
                    ));
                }
                restored += 1;
            }
            Self::apply_shared_environment(session, merged_env);
            let projection = Self::save_agent_projection(session, &agent_session)?;
            let evidence = json!({
                "budget_revision": current_budget.as_ref().map(crate::persistent_session::ProfileBudgetSnapshot::revision),
                "shared_env_revision": session.projection_store.as_ref().map(crate::SessionProjectionStore::latest_shared_env_revision),
                "projection": projection,
            });
            Ok(json!({
                "agent_session_id": agent_session,
                "instance_id": instance,
                "name": name,
                "reopened": true,
                "original_session": true,
                "terminal_runs_restored_read_only": restored,
                "nonterminal_pending_recovery": nonterminal,
                "session_persistence": "AUTHORIZED_VERSIONED_EXPERIMENTAL",
                "evidence": evidence,
            }))
        })();

        if outcome.is_err() {
            if let Some((session_id, previous)) = prev_session_record {
                session.agent.rollback_reopened_session(
                    &session_id,
                    previous,
                    &added_terminal_runs,
                );
            }
            Self::apply_shared_environment(session, prev_env);
            session.projection_store = prev_projection_store;
            if let Some(ledger) = prev_budget_ledger {
                let _ = session.agent.restore_profile_budget_ledger(&ledger);
            }
        }
        outcome
    }

    fn agent_session_close(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        Self::ensure_session_not_orchestration_owned(session, &agent_session)?;
        session.agent.close_session(&agent_session)?;
        let persistent = session
            .agent
            .session(&agent_session)
            .is_some_and(|record| record.persistent);
        let evidence = if persistent {
            Self::persist_agent_state(session, &agent_session)?
        } else {
            Value::Null
        };
        Ok(json!({
            "agent_session_id": agent_session,
            "state": "closed",
            "reopen": if persistent { "agent.session.reopen" } else { "BLOCKED_PENDING_OWNER_ADMISSION" },
            "pause": "NOT_CLAIMED; running tasks use cooperative cancellation",
            "evidence": evidence,
        }))
    }

    fn agent_task_submit(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        Self::ensure_session_not_orchestration_owned(session, &agent_session)?;
        let task = required_str(params, "task")?;
        let run_id = optional_str(params, "run_id")?;
        let run = session
            .agent
            .submit_task(&agent_session, &task, run_id.as_deref())?;
        let evidence = Self::persist_agent_state(session, &agent_session)?;
        Ok(serde_json::json!({"run_id": run, "status": "running", "evidence": evidence}))
    }

    fn agent_task_run(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        Self::ensure_session_not_orchestration_owned(session, &agent_session)?;
        let task = required_str(params, "task")?;
        let max_turns = turn_param(params, 8);
        let run = session.agent.submit_task(
            &agent_session,
            &task,
            optional_str(params, "run_id")?.as_deref(),
        )?;
        let progress = session
            .agent
            .run_task_to_terminal(&agent_session, &run, max_turns)?;
        let evidence = Self::persist_agent_state(session, &agent_session)?;
        Ok(serde_json::json!({
            "run_id": run,
            "status": progress.status,
            "terminal": progress.terminal,
            "turns_driven": progress.turns_driven,
            "evidence": evidence,
        }))
    }

    /// Recovers one nonterminal Run into the AgentRuntime repository that owns
    /// the reopened original AgentSession. No new task or Run identity is made.
    fn agent_task_recover(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let run_id = required_str(params, "run_id")?;
        Self::ensure_session_not_orchestration_owned(session, &agent_session)?;
        Self::ensure_run_not_orchestration_owned(session, &run_id)?;
        let record = session
            .agent
            .session(&agent_session)
            .ok_or_else(|| CompositionError::new("agent_session_unknown", agent_session.clone()))?
            .clone();
        if !record.persistent || record.state == SessionState::Closed {
            return Err(CompositionError::new(
                "agent_session_not_reopened",
                "the original persistent Session must be open before task recovery",
            ));
        }
        let current_budget_revision = session
            .projection_store
            .as_ref()
            .and_then(|store| store.latest_budget())
            .map(crate::persistent_session::ProfileBudgetSnapshot::revision);
        if current_budget_revision != Some(record.budget_revision) {
            return Err(CompositionError::new(
                "persistent_budget_revision_mismatch",
                "Session and verified shared Profile ledger revisions differ",
            ));
        }
        let task = record.tasks.get(&run_id).ok_or_else(|| {
            CompositionError::new(
                "agent_task_unknown",
                "Run is not owned by this AgentSession",
            )
        })?;
        if task.terminal.is_some() {
            return Err(CompositionError::new(
                "r32_terminal_read_only",
                "terminal Session tasks are restored read-only and need no takeover",
            ));
        }
        let instance = record.instance_id.clone();
        Self::enable_persistent_agent(session)?;
        let authority = session
            .projection_store
            .as_ref()
            .expect("projection store")
            .authority()
            .clone();
        let run_root = crate::durable_takeover::active_host_run_root_path()?;
        let view = Self::authorized_r32_view(session, &authority, &run_root, &run_id)?;
        let history = view.history_r31().ok_or_else(|| {
            CompositionError::new("historical_dependency_missing", "missing r31.run_history")
        })?;
        let state = crate::durable_takeover::verify_r32_facts(&run_id, view.facts())
            .map_err(DurableRunError::into_composition_error)?;
        let previous = state.current_owner().cloned().ok_or_else(|| {
            CompositionError::new("r32_takeover_owner_missing", "no previous R32 owner")
        })?;
        let release = state
            .releases
            .iter()
            .find(|release| release.owner_generation == previous.owner_generation)
            .cloned()
            .ok_or_else(|| {
                CompositionError::new("r32_takeover_active_owner", "missing latest OwnerRelease")
            })?;
        let exit_receipt = authority.load_exit_receipt(&run_root, &previous, &release)?;
        let seal = state.execution_seal.as_ref().ok_or_else(|| {
            CompositionError::new(
                "takeover_execution_closure_missing",
                "missing execution seal",
            )
        })?;
        let (_, handler) = session.agent.persistent_execution(&instance, &run_id)?;
        let owner = authority.new_owner_id("agent-takeover");
        let grant = authority.issue_grant(
            &run_root,
            &run_id,
            &history.access,
            "execution_takeover",
            &owner,
        )?;
        let snapshot = if seal.handler_closure["profiles"].is_null() {
            None
        } else {
            Some(
                session
                    .projection_store
                    .as_ref()
                    .and_then(|store| store.latest_budget())
                    .cloned()
                    .ok_or_else(|| {
                        CompositionError::new(
                            "restored_shared_budget_blocked",
                            "Profile-bearing Session has no verified shared budget snapshot",
                        )
                    })?,
            )
        };
        let mut result = if let Some(snapshot) = snapshot.as_ref() {
            session
                .agent
                .repository_mut()
                .recover_run_r32_with_profile_budget(
                    &run_id,
                    handler,
                    &authority,
                    &grant,
                    &exit_receipt,
                    snapshot,
                )?
        } else {
            session.agent.repository_mut().recover_run_r32(
                &run_id,
                handler,
                &authority,
                &grant,
                &exit_receipt,
            )?
        };
        session.agent.mark_task_recovered(&agent_session, &run_id)?;
        result["agent_session"] = json!(agent_session);
        result["same_original_session"] = json!(true);
        result["new_run_created"] = json!(false);
        let evidence = Self::persist_agent_state(session, &agent_session)?;
        result["evidence"] = evidence;
        Ok(result)
    }

    fn agent_task_advance(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let run = required_str(params, "run_id")?;
        Self::ensure_run_not_orchestration_owned(session, &run)?;
        let max_turns = turn_param(params, 4);
        let progress = session
            .agent
            .advance_task(&agent_session, &run, max_turns)?;
        let evidence = Self::persist_agent_state(session, &agent_session)?;
        Ok(serde_json::json!({
            "run_id": progress.run_id,
            "status": progress.status,
            "terminal": progress.terminal,
            "turns_driven": progress.turns_driven,
            "turn_cap_reached": progress.turn_cap_reached,
            "skill_turn_caps": progress.skill_turn_caps,
            "skill_turn_usage": progress.skill_turn_usage,
            "skill_occurrence_turn_usage": progress.skill_occurrence_turn_usage,
            "evidence": evidence,
        }))
    }

    fn agent_task_cancel(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let run = required_str(params, "run_id")?;
        Self::ensure_run_not_orchestration_owned(session, &run)?;
        let progress = session.agent.cancel_task(&agent_session, &run)?;
        let evidence = Self::persist_agent_state(session, &agent_session)?;
        Ok(serde_json::json!({
            "run_id": progress.run_id,
            "terminal": progress.terminal,
            "evidence": evidence,
        }))
    }

    fn agent_conversation(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let record = session.agent.session(&agent_session).ok_or_else(|| {
            crate::error::CompositionError::new("agent_session_unknown", agent_session.clone())
        })?;
        Ok(record.conversation.to_json())
    }

    fn agent_run_report(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        let report = session_run_report(session, &run_id)?;
        Ok(serde_json::json!({
            "run_id": report.run_id,
            "workflow_outcome": report.workflow_outcome,
            "turns": report.turns,
            "invocations": report.invocations.len(),
            "invocation_rows": report.invocations.iter().map(|call| serde_json::json!({
                "node_id": call.node_id,
                "component": call.component,
                "role": call.role,
                "attempt": call.attempt,
                "occurrence": call.occurrence,
                "outcome": call.outcome,
                "failure": call.failure,
                "inputs": call.inputs,
                "handler_output": call.handler_output,
            })).collect::<Vec<_>>(),
            "journal_events": report.journal_events,
            "recovery_matches": report.recovery_matches,
            "tail_scope": report.tail_scope,
            "outputs": report.outputs.iter().map(|output| serde_json::json!({
                "node_id": output.node_id,
                "value": output.value,
            })).collect::<Vec<_>>(),
            "budget_refusal_rows": report.budget_refusals.iter().map(refusal_json).collect::<Vec<_>>(),
            "budget_refusals": report.budget_refusals.len(),
        }))
    }

    fn agent_run_journal(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        let events = session.agent.repository().journal_all(&run_id)?;
        let names: Vec<Value> = events
            .iter()
            .map(|event| serde_json::json!({"seq": event.seq, "event": event.event_type}))
            .collect();
        Ok(serde_json::json!({"run_id": run_id, "events": names}))
    }

    fn agent_run_replay(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let run_id = required_str(params, "run_id")?;
        // Re-interprets the committed journal with zero handler calls. This is
        // in-process recorded replay; cross-process semantic replay stays BLOCKED.
        let recorded = session.agent.repository().replay_recorded(&run_id)?;
        Ok(serde_json::json!({
            "run_id": recorded.run_id,
            "source": recorded.source,
            "handler_calls": recorded.handler_calls,
            "matches": recorded.matches,
            "error": recorded.error,
            "live_projection_hex": recorded.live_projection_hex,
            "replay_projection_hex": recorded.replay_projection_hex,
        }))
    }

    fn agent_delegations(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let rows: Vec<Value> = session
            .agent
            .delegations()
            .iter()
            .map(crate::agent::DelegationRecord::to_json)
            .collect();
        Ok(serde_json::json!({"delegations": rows, "count": rows.len()}))
    }

    fn agent_collab_route(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let default_instance = required_str(params, "default_instance")?;
        let task = required_str(params, "task")?;
        let max_turns = turn_param(params, 8);
        let mut rules = Vec::new();
        if let Some(rows) = params.get("rules").and_then(Value::as_array) {
            for row in rows {
                rules.push(crate::RoutingRule {
                    keyword: required_str(row, "keyword")?,
                    specialist_instance: required_str(row, "specialist_instance")?,
                });
            }
        }
        let routed = crate::Collaboration::route(
            &mut session.agent,
            &agent_session,
            &rules,
            &default_instance,
            &task,
            max_turns,
        )?;
        Ok(serde_json::json!({
            "selected_instance": routed.selected_instance,
            "matched_on": routed.matched_on,
            "result": routed.result,
            "delegation": routed.delegation.to_json(),
        }))
    }

    /// Parses and statically validates a declarative orchestration document.
    fn agent_orch_validate(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, _session) = self.session_mut(params)?;
        let document = parse_orchestration(params)?;
        let budget = &document.budget;
        Ok(serde_json::json!({
            "document_digest": document.document_digest,
            "id": document.id,
            "version": document.version,
            "agents": document.agents.len(),
            "steps": document.steps.len(),
            "edges": document.edges.len(),
            "budget": {
                "max_delegations": budget.max_delegations,
                "max_depth": budget.max_depth,
                "max_tasks": budget.max_tasks,
                "max_turns_per_run": budget.max_turns_per_run,
                "model_calls": budget.model_calls,
                "tool_calls": budget.tool_calls,
            },
            "format": crate::orchestration::ORCHESTRATION_FORMAT,
        }))
    }

    /// Binds a validated document to the live runtime identities and caches the
    /// sealed binding on the session for later execution.
    fn agent_orch_bind(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let document = parse_orchestration(params)?;
        let binding = document.bind(&session.agent)?;
        let rows: Vec<Value> = binding
            .rows
            .values()
            .map(|row| {
                serde_json::json!({
                    "node": row.node,
                    "instance_id": row.instance_id,
                    "definition_id": row.definition_id,
                    "version": row.version,
                    "definition_digest": row.definition_digest,
                })
            })
            .collect();
        let digest = binding.binding_digest.clone();
        session
            .orchestration_bindings
            .insert(document.document_digest.clone(), binding);
        Ok(serde_json::json!({
            "document_digest": document.document_digest,
            "binding_digest": digest,
            "agents": rows,
        }))
    }

    /// Executes a declarative document through the single legal path: re-parse,
    /// reuse the cached binding (or bind once), verify identities, then drive the
    /// runtime through its legal agent operations.
    fn agent_orch_execute(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let execution_id = required_str(params, "execution_id")?;
        let mut document = parse_orchestration(params)?;
        apply_entry_override(&mut document, params, &["entry_input"])?;
        let document = crate::OrchestrationDocument::parse(&document.canonical_json().to_string())?;
        let (_, session) = self.session_mut(params)?;
        // Re-seal when no cached binding exists; a cached binding is re-verified
        // inside the engine before any task starts.
        if !session
            .orchestration_bindings
            .contains_key(&document.document_digest)
        {
            let binding = document.bind(&session.agent)?;
            session
                .orchestration_bindings
                .insert(document.document_digest.clone(), binding);
        }
        let binding = session
            .orchestration_bindings
            .get(&document.document_digest)
            .expect("binding cached above")
            .clone();
        let report = crate::OrchestrationEngine::execute(
            &mut session.agent,
            &document,
            &binding,
            &execution_id,
        )?;
        Ok(report.to_json())
    }

    /// Parses and binds a document, then creates a retained steppable
    /// collaboration instance in the `prepared` phase. No run is prepared.
    fn agent_orch_instance_prepare(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let execution_id = required_str(params, "execution_id")?;
        let mut document = parse_orchestration(params)?;
        let entry_input_supplied = params.get("entry_input").is_some();
        let entry_override = apply_entry_override(&mut document, params, &["entry_input"])?;
        // Match the existing supervisor contract: a run entry overrides only
        // entry_task. Sequence/Router/Supervise consume it through their
        // established carry semantics; literal standalone inputs stay fixed.
        // Consumption is reported from the admitted document, never from a
        // caller-supplied flag.
        let entry_input_consumed =
            entry_override.is_some() && orchestration_entry_input_consumed(&document);
        let document = crate::OrchestrationDocument::parse(&document.canonical_json().to_string())?;
        let (_, session) = self.session_mut(params)?;
        if session.orchestration_instances.contains_key(&instance_id) {
            return Err(CompositionError::new(
                "duplicate_orchestration_instance",
                format!("orchestration instance {instance_id} already exists"),
            ));
        }
        reject_duplicate_execution_identity(session, &execution_id)?;
        if !session
            .orchestration_bindings
            .contains_key(&document.document_digest)
        {
            let binding = document.bind(&session.agent)?;
            session
                .orchestration_bindings
                .insert(document.document_digest.clone(), binding);
        }
        let binding = session
            .orchestration_bindings
            .get(&document.document_digest)
            .expect("binding cached above")
            .clone();
        let instance = crate::OrchestrationInstance::prepare(
            &session.agent,
            document,
            binding,
            &execution_id,
            &instance_id,
        )?;
        let mut inspect = instance.inspect();
        inspect["run_input_binding"] = serde_json::json!({
            "entry_input_supplied": entry_input_supplied,
            "entry_input_consumed": entry_input_consumed,
            "entry_input_unconsumed": entry_input_supplied && !entry_input_consumed,
            "literal_step_inputs_overridden": false,
            "binding_contract": "entry_task_only",
        });
        session
            .orchestration_instances
            .insert(instance_id.clone(), instance);
        Ok(inspect)
    }

    /// Moves a prepared instance into the running phase.
    fn agent_orch_instance_start(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (session, instance_id) = self.instance_mut(params)?;
        let instance = session
            .orchestration_instances
            .get_mut(&instance_id)
            .expect("instance checked above");
        instance.start()?;
        Ok(instance.inspect())
    }

    /// Performs one bounded advance over a running instance.
    fn agent_orch_instance_advance(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let max_actions = match params.get("max_actions") {
            None => crate::orchestration_instance::ORCH_DEFAULT_MAX_ACTIONS,
            Some(value) => value
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .filter(|v| {
                    *v >= 1 && *v <= crate::orchestration_instance::ORCH_MAX_ACTIONS_PER_ADVANCE
                })
                .ok_or_else(|| {
                    CompositionError::new(
                        "orchestration_invalid_work_amount",
                        format!(
                            "max_actions must be in 1..={}",
                            crate::orchestration_instance::ORCH_MAX_ACTIONS_PER_ADVANCE
                        ),
                    )
                })?,
        };
        let (session, instance_id) = self.instance_mut(params)?;
        let instance = session
            .orchestration_instances
            .get_mut(&instance_id)
            .expect("instance checked above");
        let view = instance.advance(&mut session.agent, max_actions)?;
        Ok(serde_json::json!({
            "actions": view.actions,
            "phase": view.phase.as_str(),
            "progressed": view.progressed,
            "inspect": instance.inspect(),
        }))
    }

    /// Read-only inspection; never opens a session or starts a business call.
    fn agent_orch_instance_inspect(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let instance = session
            .orchestration_instances
            .get(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        Ok(instance.inspect())
    }

    /// Lists retained instances with their current phase.
    fn agent_orch_instance_list(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let rows = session
            .orchestration_instances
            .iter()
            .map(|(id, instance)| {
                serde_json::json!({
                    "instance_id": id,
                    "execution_id": instance.execution_id(),
                    "phase": instance.phase().as_str(),
                    "cancel_requested": instance.cancel_requested(),
                    "closed": instance.is_closed(),
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({ "instances": rows }))
    }

    /// Requests cooperative cancellation; active child runs are drained on
    /// the following advances.
    fn agent_orch_instance_cancel(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (session, instance_id) = self.instance_mut(params)?;
        let instance = session
            .orchestration_instances
            .get_mut(&instance_id)
            .expect("instance checked above");
        instance.cancel()
    }

    /// Closes a terminal instance and releases its owned agent sessions.
    fn agent_orch_instance_close(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (session, instance_id) = self.instance_mut(params)?;
        let instance = session
            .orchestration_instances
            .get_mut(&instance_id)
            .expect("instance checked above");
        instance.close(&mut session.agent)?;
        Ok(serde_json::json!({
            "instance_id": instance_id,
            "closed": true,
            "inspect": instance.inspect(),
        }))
    }

    fn instance_mut(&mut self, params: &Value) -> Result<(&mut Session, String), CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        if !session.orchestration_instances.contains_key(&instance_id) {
            return Err(unknown_orchestration_instance(&instance_id));
        }
        Ok((session, instance_id))
    }

    /// Session-level counterpart of the run ownership guard: a session opened
    /// by a collaboration for its agent node cannot receive ordinary task
    /// submissions, which would mix uncoordinated runs into its context and
    /// bypass the shared ledger.
    fn ensure_session_not_orchestration_owned(
        session: &Session,
        agent_session: &str,
    ) -> Result<(), CompositionError> {
        for instance in session.orchestration_instances.values() {
            if !instance.is_closed() && instance.owns_session(agent_session) {
                return Err(CompositionError::new(
                    "orchestration_session_owned",
                    format!(
                        "agent session {agent_session} is owned by collaboration {}; \
                         submit through the orchestration instance protocol",
                        instance.instance_id()
                    ),
                ));
            }
        }
        if session.collaboration_supervisor.owns_session(agent_session)
            || session.agent.owns_unreleased_session(agent_session)
            || session
                .agent
                .orchestration_handoffs()
                .owns_session(agent_session)
        {
            return Err(CompositionError::new(
                "orchestration_session_owned",
                format!(
                    "agent session {agent_session} is owned by a managed collaboration; \
                     close or cancel through its owning coordinator"
                ),
            ));
        }
        Ok(())
    }

    /// Ownership guard: a child run owned by a retained collaboration can
    /// only be advanced, cancelled or settled through the coordinator's own
    /// bounded protocol. Ordinary agent task operations on it are rejected;
    /// read-only run/journal/observation ops remain allowed.
    fn ensure_run_not_orchestration_owned(
        session: &Session,
        run_id: &str,
    ) -> Result<(), CompositionError> {
        for instance in session.orchestration_instances.values() {
            if !instance.is_closed() && instance.owns_run(run_id) {
                return Err(CompositionError::new(
                    "orchestration_run_owned",
                    format!(
                        "run {run_id} is owned by collaboration instance {}; \
                         use the orchestration instance protocol",
                        instance.instance_id()
                    ),
                ));
            }
        }
        for row in session.collaboration_supervisor.list() {
            if let Some(id) = row.get("instance_id").and_then(Value::as_str)
                && let Some(instance) = session.collaboration_supervisor.instance(id)
                && !instance.is_closed()
                && instance.owns_run(run_id)
            {
                return Err(CompositionError::new(
                    "orchestration_run_owned",
                    format!(
                        "run {run_id} is owned by supervised collaboration {id}; \
                         use the supervisor protocol"
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Bounded incremental observation over a retained instance's derived
    /// event log. Read-only: it never calls the runtime and starts no work.
    fn agent_orch_instance_observe(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let cursor = params.get("cursor").and_then(Value::as_u64).unwrap_or(0);
        let limit = params
            .get("limit")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(0);
        let (_, session) = self.session_mut(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let instance = session
            .orchestration_instances
            .get(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        let observe = instance.observe_since(cursor, limit)?;
        let mut page = observe.to_json();
        let mut pending = Vec::new();
        for child in instance.active_children() {
            let Ok(rows) = session
                .agent
                .pending_effects(&child.session_id, &child.run_id)
            else {
                continue;
            };
            for view in rows {
                pending.push(serde_json::json!({
                    "session_id": child.session_id,
                    "run_id": child.run_id,
                    "task_id": child.task_id,
                    "invocation_id": view.invocation_id,
                    "occurrence": view.occurrence,
                    "node_id": view.node_id,
                    "component": view.component,
                    "attempt": view.attempt,
                    "dispatched_turn": view.dispatched_turn,
                    "deadline_turn": view.deadline_turn,
                }));
            }
        }
        if let Some(object) = page.as_object_mut() {
            object.insert("pending_effects".to_owned(), serde_json::json!(pending));
        }
        Ok(page)
    }

    /// Unified live snapshot: pure instance state plus fact-derived active
    /// run observations and live reservation positions. Read-only.
    fn agent_orch_instance_snapshot(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (session, instance_id) = self.instance_mut(params)?;
        let instance = session
            .orchestration_instances
            .get(&instance_id)
            .expect("instance checked above");
        Ok(instance.live_snapshot(&session.agent))
    }

    /// Parses, binds and admits a new collaboration into the managed
    /// supervisor as a `prepared` instance. Run parameters (entry input and
    /// budget override) are applied to a private clone of the document, so the
    /// immutable definition and other runs are untouched.
    fn agent_supervisor_prepare(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let execution_id = required_str(params, "execution_id")?;
        let mut document = parse_orchestration(params)?;
        apply_entry_override(&mut document, params, &["entry_input"])?;
        if let Some(budget) = params.get("budget").and_then(Value::as_object) {
            document.budget = parse_budget_override(&document.budget, budget)?;
        }
        // Re-parse the modified document so its content digest binds the
        // actual admitted run parameters (entry input and tightened budget),
        // not the original definition text. The private document mutation
        // never reaches other runs.
        let document = crate::OrchestrationDocument::parse(&document.canonical_json().to_string())?;
        let (_, session) = self.session_mut(params)?;
        reject_duplicate_execution_identity(session, &execution_id)?;
        if !session
            .orchestration_bindings
            .contains_key(&document.document_digest)
        {
            let binding = document.bind(&session.agent)?;
            session
                .orchestration_bindings
                .insert(document.document_digest.clone(), binding);
        }
        let binding = session
            .orchestration_bindings
            .get(&document.document_digest)
            .expect("binding cached above")
            .clone();
        let instance = crate::OrchestrationInstance::prepare(
            &session.agent,
            document,
            binding,
            &execution_id,
            &instance_id,
        )?;
        let inspect = instance.inspect();
        session.collaboration_supervisor.admit(instance)?;
        Ok(inspect)
    }

    fn agent_supervisor_start(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        session.collaboration_supervisor.start(&instance_id)?;
        let instance = session
            .collaboration_supervisor
            .instance(&instance_id)
            .expect("started");
        Ok(instance.inspect())
    }

    fn agent_supervisor_advance(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let max_actions = params
            .get("max_actions")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(crate::orchestration_instance::ORCH_DEFAULT_MAX_ACTIONS);
        let (_, session) = self.session_mut(params)?;
        let view = session.collaboration_supervisor.advance_instance(
            &mut session.agent,
            &instance_id,
            max_actions,
        )?;
        let instance = session
            .collaboration_supervisor
            .instance(&instance_id)
            .expect("advanced");
        Ok(serde_json::json!({
            "actions": view.actions,
            "phase": view.phase.as_str(),
            "progressed": view.progressed,
            "inspect": instance.inspect(),
        }))
    }

    fn agent_supervisor_run_round(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let max_total = params
            .get("max_total_actions")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(crate::collaboration_runtime::SUPERVISOR_DEFAULT_ROUND_ACTIONS);
        let (_, session) = self.session_mut(params)?;
        let report = session
            .collaboration_supervisor
            .run_round(&mut session.agent, max_total)?;
        Ok(serde_json::json!({
            "round": report.to_json(),
            "instances": session.collaboration_supervisor.list(),
        }))
    }

    fn agent_supervisor_cancel(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        session.collaboration_supervisor.cancel(&instance_id)
    }

    fn agent_supervisor_close(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        session
            .collaboration_supervisor
            .close(&mut session.agent, &instance_id)?;
        Ok(serde_json::json!({
            "instance_id": instance_id,
            "closed": true,
            "history": session.collaboration_supervisor.history(),
        }))
    }

    fn agent_supervisor_list(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        Ok(serde_json::json!({
            "instances": session.collaboration_supervisor.list(),
            "history": session.collaboration_supervisor.history(),
        }))
    }

    fn agent_supervisor_history(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        Ok(serde_json::json!({ "history": session.collaboration_supervisor.history() }))
    }

    fn agent_supervisor_observe(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let cursor = params.get("cursor").and_then(Value::as_u64).unwrap_or(0);
        let limit = params
            .get("limit")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(0);
        let (_, session) = self.session_mut(params)?;
        let instance = session
            .collaboration_supervisor
            .instance(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        let observe = instance.observe_since(cursor, limit)?;
        let mut page = observe.to_json();
        let pending = session
            .collaboration_supervisor
            .pending_effects(&session.agent);
        let instance_pending: Vec<_> = pending
            .into_iter()
            .filter(|row| row["instance_id"] == serde_json::json!(instance_id))
            .collect();
        if let Some(object) = page.as_object_mut() {
            object.insert(
                "pending_effects".to_owned(),
                serde_json::json!(instance_pending),
            );
        }
        Ok(page)
    }

    fn agent_supervisor_snapshot(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        let instance = session
            .collaboration_supervisor
            .instance(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        Ok(instance.live_snapshot(&session.agent))
    }

    fn agent_orch_handoff_list(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        Ok(serde_json::json!({ "handoffs": session.agent.orchestration_handoffs().list() }))
    }

    /// Takes a facade-retained instance back into the retained instance map,
    /// where the normal instance protocol can resume or drain it.
    fn agent_orch_handoff_take(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        let record = session
            .agent
            .orchestration_handoffs_mut()
            .take(&instance_id)
            .ok_or_else(|| {
                CompositionError::new(
                    "orchestration_handoff_unknown",
                    format!("no handoff retains instance {instance_id}"),
                )
            })?;
        let inspect = record.instance.inspect();
        if !session.orchestration_instances.contains_key(&instance_id) {
            session
                .orchestration_instances
                .insert(instance_id.clone(), record.instance);
        }
        Ok(serde_json::json!({
            "instance_id": instance_id,
            "reason": record.reason,
            "detail": record.detail,
            "at_advance": record.at_advance,
            "instance": inspect,
        }))
    }

    /// Prepares a durable multi-agent collaboration under
    /// `AF-R34-DURABLE-COLLABORATION-GRANT-001`.
    fn agent_orch_durable_prepare(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let execution_id = required_str(params, "execution_id")?;
        let mut document = parse_orchestration(params)?;
        apply_entry_override(&mut document, params, &["entry_task", "entry_input"])?;
        if let Some(budget_override) = params.get("budget").and_then(Value::as_object) {
            document.budget = parse_budget_override(&document.budget, budget_override)?;
        }
        let document = crate::OrchestrationDocument::parse(&document.export())?;
        let (_, session) = self.session_mut(params)?;
        if session.orchestration_instances.contains_key(&instance_id) {
            return Err(CompositionError::new(
                "duplicate_orchestration_instance",
                format!("orchestration instance {instance_id} already exists"),
            ));
        }
        reject_duplicate_execution_identity(session, &execution_id)?;
        Self::enable_persistent_agent(session)?;
        let authority = session
            .projection_store
            .as_ref()
            .expect("projection store")
            .authority()
            .clone();
        let run_root = crate::durable_takeover::active_host_run_root_path()?;
        let binding = document.bind(&session.agent)?;
        let instance = crate::OrchestrationInstance::prepare_durable(
            &session.agent,
            document,
            binding,
            &execution_id,
            &instance_id,
            authority,
            run_root,
            &session.id,
            &session.project_id,
        )?;
        let inspect = instance.inspect();
        session
            .orchestration_instances
            .insert(instance_id, instance);
        Ok(inspect)
    }

    fn agent_orch_durable_start(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        let instance = session
            .orchestration_instances
            .get_mut(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        if !instance.is_durable() {
            return Err(CompositionError::new(
                "r34_collab_not_durable",
                format!("instance {instance_id} is not a durable collaboration"),
            ));
        }
        instance.start()?;
        Ok(instance.inspect())
    }

    fn agent_orch_durable_advance(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let max_actions = match params.get("max_actions") {
            None => crate::orchestration_instance::ORCH_DEFAULT_MAX_ACTIONS,
            Some(value) => value
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| {
                    CompositionError::new(
                        "orchestration_invalid_work_amount",
                        "max_actions must be a non-negative integer",
                    )
                })?,
        };
        let child_max_turns = params
            .get("child_max_turns")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok());
        let (_, session) = self.session_mut(params)?;
        let mut instance = session
            .orchestration_instances
            .remove(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        if !instance.is_durable() {
            session
                .orchestration_instances
                .insert(instance_id.clone(), instance);
            return Err(CompositionError::new(
                "r34_collab_not_durable",
                format!("instance {instance_id} is not a durable collaboration"),
            ));
        }
        let outcome = instance.advance_durable(&mut session.agent, max_actions, child_max_turns);
        let inspect = instance.inspect();
        session
            .orchestration_instances
            .insert(instance_id, instance);
        let view = outcome?;
        let _ = Self::persist_profile_budget(session)?;
        Ok(json!({
            "actions": view.actions,
            "phase": view.phase.as_str(),
            "progressed": view.progressed,
            "instance": inspect,
        }))
    }

    fn agent_orch_durable_hibernate(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        let mut instance = session
            .orchestration_instances
            .remove(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        let result = instance.hibernate_durable(&mut session.agent);
        session
            .orchestration_instances
            .insert(instance_id, instance);
        let data = result?;
        let _ = Self::persist_profile_budget(session)?;
        let _ = Self::persist_shared_environment_if_enabled(session)?;
        Ok(data)
    }

    fn agent_orch_durable_status(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        Self::enable_persistent_agent(session)?;
        let authority = session
            .projection_store
            .as_ref()
            .expect("projection store")
            .authority()
            .clone();
        let run_root = crate::durable_takeover::active_host_run_root_path()?;
        crate::OrchestrationInstance::durable_status(
            &authority,
            &run_root,
            &session.id,
            &session.project_id,
            &instance_id,
        )
    }

    fn agent_orch_durable_list(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let (_, session) = self.session_mut(params)?;
        Self::enable_persistent_agent(session)?;
        let authority = session
            .projection_store
            .as_ref()
            .expect("projection store")
            .authority()
            .clone();
        let run_root = crate::durable_takeover::active_host_run_root_path()?;
        let ids = crate::durable_collaboration::DurableCollaborationStore::list_instances(
            &authority,
            &session.id,
            &session.project_id,
        )?;
        let mut rows = Vec::new();
        for id in ids {
            if let Ok(status) = crate::OrchestrationInstance::durable_status(
                &authority,
                &run_root,
                &session.id,
                &session.project_id,
                &id,
            ) {
                rows.push(status);
            }
        }
        Ok(json!({ "collaborations": rows }))
    }

    fn agent_orch_durable_restore(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        if session
            .orchestration_instances
            .get(&instance_id)
            .is_some_and(|inst| !inst.is_closed())
        {
            return Err(CompositionError::new(
                "r34_collab_already_active",
                format!("collaboration {instance_id} is already active in this host"),
            ));
        }
        Self::enable_persistent_agent(session)?;
        let authority = session
            .projection_store
            .as_ref()
            .expect("projection store")
            .authority()
            .clone();
        let run_root = crate::durable_takeover::active_host_run_root_path()?;
        let budget_snapshot = session
            .projection_store
            .as_ref()
            .and_then(|s| s.latest_budget())
            .cloned();
        let snapshot_commit_fault = match optional_str(params, "test_fault")? {
            None => false,
            Some(token) if token == "after_ownership_before_snapshot_commit" => true,
            Some(token) => {
                return Err(CompositionError::new(
                    "r34_collab_fault_invalid",
                    format!("unsupported restore test fault {token}"),
                ));
            }
        };
        // Round38 reopen: point this host session's repo at the active run
        // store so follow-up read-only durable ops (view/facts/replay)
        // resolve the same root the restore just verified, instead of
        // falling back to the development-relative legacy path.
        session.repo.enable_durable_store(&run_root);
        let (instance, report) = crate::OrchestrationInstance::restore_durable(
            &mut session.agent,
            authority,
            run_root,
            &session.id,
            &session.project_id,
            &instance_id,
            budget_snapshot.as_ref(),
            snapshot_commit_fault,
        )?;
        let inspect = instance.inspect();
        session
            .orchestration_instances
            .insert(instance_id, instance);
        let _ = Self::persist_profile_budget(session)?;
        Ok(json!({
            "restore": report,
            "instance": inspect,
        }))
    }

    fn agent_orch_durable_cancel(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        let instance = session
            .orchestration_instances
            .get_mut(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        instance.cancel()
    }

    fn agent_orch_durable_close(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let (_, session) = self.session_mut(params)?;
        let mut instance = session
            .orchestration_instances
            .remove(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        let outcome = instance.close(&mut session.agent);
        if outcome.is_err() {
            session
                .orchestration_instances
                .insert(instance_id, instance);
            outcome?;
            unreachable!();
        }
        Ok(json!({"instance_id": instance_id, "closed": true}))
    }

    fn agent_orch_durable_arm_fault(&mut self, params: &Value) -> Result<Value, CompositionError> {
        Self::reject_caller_host_authority_fields(params)?;
        let instance_id = required_str(params, "instance_id")?;
        let fault_token = required_str(params, "fault")?;
        let (_, session) = self.session_mut(params)?;
        if fault_token == "child_after_dispatch_unknown" {
            if !session.orchestration_instances.contains_key(&instance_id) {
                return Err(unknown_orchestration_instance(&instance_id));
            }
            session
                .agent
                .repository_mut()
                .arm_r32_effect_fault("after_dispatch")?;
            return Ok(json!({
                "instance_id": instance_id,
                "armed_fault": "child_after_dispatch_unknown",
            }));
        }
        let fault = crate::durable_collaboration::CollabFaultPoint::parse(&fault_token)
            .ok_or_else(|| {
                CompositionError::new(
                    "r34_collab_fault_invalid",
                    format!("unknown collaboration fault point {fault_token:?}"),
                )
            })?;
        let instance = session
            .orchestration_instances
            .get_mut(&instance_id)
            .ok_or_else(|| unknown_orchestration_instance(&instance_id))?;
        instance.arm_durable_fault(fault)?;
        Ok(json!({"instance_id": instance_id, "armed_fault": fault.as_str()}))
    }

    /// Same-run resume: continues a still-running task with explicit input. The
    /// run id does not change and the admitted run inputs stay immutable.
    fn agent_task_resume(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let run_id = required_str(params, "run_id")?;
        Self::ensure_run_not_orchestration_owned(session, &run_id)?;
        let input = required_str(params, "input")?;
        let max_turns = turn_param(params, 8);
        let progress =
            session
                .agent
                .resume_waiting_task(&agent_session, &run_id, &input, max_turns)?;
        Ok(serde_json::json!({
            "run_id": progress.run_id,
            "status": progress.status,
            "terminal": progress.terminal,
            "turns_driven": progress.turns_driven,
            "turn_cap_reached": progress.turn_cap_reached,
            "skill_turn_caps": progress.skill_turn_caps,
            "skill_turn_usage": progress.skill_turn_usage,
            "skill_occurrence_turn_usage": progress.skill_occurrence_turn_usage,
            "continuation": "same_run",
        }))
    }

    /// Read-only factual wait reason for one task. The response carries the
    /// full wait vocabulary so clients cannot conflate a turn cap with an
    /// input wait, and names the supported follow-up route for new user text.
    fn agent_task_wait_reason(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let run_id = required_str(params, "run_id")?;
        let reason = session.agent.task_wait_reason(&agent_session, &run_id)?;
        let outcome = match &reason {
            crate::agent::TaskWaitReason::Terminal { outcome } => Some(outcome.clone()),
            _ => None,
        };
        Ok(serde_json::json!({
            "run_id": run_id,
            "wait_reason": reason.as_str(),
            "terminal_outcome": outcome,
            "vocabulary": wait_vocabulary(),
        }))
    }

    /// Unified fact-derived lifecycle observation for one owned task.
    fn agent_task_observation(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let run_id = required_str(params, "run_id")?;
        let observation = session.agent.task_observation(&agent_session, &run_id)?;
        let mut value = observation.to_json();
        if let Ok((turns, occurrences, caps)) = session.agent.repository().skill_usage_view(&run_id)
        {
            value["skill_turn_usage"] = json!(turns);
            value["skill_occurrence_turn_usage"] = json!(occurrences);
            value["skill_turn_caps"] = json!(caps);
        }
        Ok(value)
    }

    /// Read-only session-level wait state derived from live task facts.
    fn agent_session_wait_state(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let state = session.agent.session_wait_state(&agent_session)?;
        let run_id = match &state {
            crate::agent::SessionWaitState::TaskAdvancing { run_id }
            | crate::agent::SessionWaitState::TaskTurnBudgetExhausted { run_id } => {
                Some(run_id.clone())
            }
            _ => None,
        };
        Ok(serde_json::json!({
            "agent_session": agent_session,
            "wait_state": state.as_str(),
            "run_id": run_id,
            "vocabulary": wait_vocabulary(),
        }))
    }

    /// Follow-up: starts a NEW run in the same session with an explicit,
    /// immutable, digest-bound input snapshot of prior committed facts.
    fn agent_task_followup(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent_session = required_str(params, "agent_session")?;
        let task = required_str(params, "task")?;
        let prior_run_id = required_str(params, "prior_run_id")?;
        Self::ensure_run_not_orchestration_owned(session, &prior_run_id)?;
        let transcript_window = params
            .get("transcript_window")
            .and_then(Value::as_u64)
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(8);
        let memory_versions = session
            .memory_assets
            .iter()
            .map(|(handle, snapshot)| (handle.clone(), snapshot.identity().identity_digest))
            .collect::<BTreeMap<_, _>>();
        session
            .agent
            .set_session_memory_versions(&agent_session, memory_versions)?;
        let run_id = optional_str(params, "run_id")?;
        let (new_run, snapshot) = session.agent.submit_followup_task(
            &agent_session,
            &task,
            &prior_run_id,
            transcript_window,
            run_id.as_deref(),
        )?;
        let evidence = Self::persist_agent_state(session, &agent_session)?;
        Ok(serde_json::json!({
            "run_id": new_run,
            "status": "running",
            "continuation": "new_run_snapshot",
            "snapshot": snapshot.to_json(),
            "evidence": evidence,
        }))
    }

    /// Unified read-only inventory of definitions, instances, agent sessions,
    /// tasks and delegations for the workbench management view.
    fn agent_management_view(&mut self, params: &Value) -> Result<Value, CompositionError> {
        let (_, session) = self.session_mut(params)?;
        let agent = &session.agent;
        let instances: Vec<Value> = agent
            .instance_ids()
            .map(|instance_id| {
                let instance = agent.instance(instance_id).expect("listed instance");
                serde_json::json!({
                    "instance_id": instance.instance_id,
                    "name": instance.name,
                    "definition_id": instance.definition_id,
                    "version": instance.version,
                    "definition_digest": instance.definition_digest,
                })
            })
            .collect();
        let agent_sessions: Vec<Value> = agent
            .session_ids()
            .map(|session_id| {
                let record = agent.session(session_id).expect("listed session");
                let task_rows = record
                    .task_order
                    .iter()
                    .map(|run_id| {
                        let task = record.tasks.get(run_id).expect("ordered task");
                        let repository_status =
                            agent.repository().status_of(run_id).unwrap_or("unknown");
                        let wait_reason = agent
                            .task_wait_reason(&record.session_id, run_id)
                            .map_or("repository_unavailable", |reason| reason.as_str());
                        let projection = if task.terminal.is_some() {
                            "Terminal"
                        } else if repository_status == "commit_blocked" {
                            "CommitBlocked"
                        } else if repository_status == "prepared" {
                            "Prepared"
                        } else if wait_reason == "turn_budget_exhausted" {
                            "Waiting"
                        } else {
                            "Running"
                        };
                        json!({
                            "run_id": run_id,
                            "task_status": task.status,
                            "repository_status": repository_status,
                            "projection": projection,
                            "terminal": task.terminal,
                            "wait_reason": wait_reason,
                            "waiting_for_input": false,
                            "result": task.result,
                            "error": task.error,
                            "input_snapshot": task.input_snapshot.as_ref().map(|snapshot| json!({
                                "snapshot_digest": snapshot.snapshot_digest,
                                "prior_run_id": snapshot.prior_run_id,
                                "transcript_digest": snapshot.transcript_digest,
                            })),
                        })
                    })
                    .collect::<Vec<_>>();
                serde_json::json!({
                    "agent_session_id": record.session_id,
                    "name": record.name,
                    "instance_id": record.instance_id,
                    "state": record.state.as_str(),
                    "tasks": record.tasks.len(),
                    "task_order": record.task_order,
                    "task_rows": task_rows,
                    "conversation_messages": record.conversation.len(),
                    "session_persistence": if record.persistent {
                        "AUTHORIZED_VERSIONED_EXPERIMENTAL"
                    } else {
                        "NOT_ENABLED"
                    },
                    "persistent": record.persistent,
                    "reopenable": record.reopenable,
                    "revision": record.revision,
                    "budget_revision": record.budget_revision,
                })
            })
            .collect();
        Ok(serde_json::json!({
            "instances": instances,
            "sessions": agent_sessions,
            "delegations": agent.delegations().len(),
            "runs_in_repository": agent.repository().len(),
            "runtime_closed": agent.is_closed(),
            "session_persistence": "AUTHORIZED_VERSIONED_EXPERIMENTAL",
            "collaboration_execution_restore": "AUTHORIZED_AF_R34_DURABLE_COLLABORATION_GRANT_001",
        }))
    }
}

/// Applies one run-entry override under the single legal rule: a parameter is
/// either absent (the definition's `entry_task` stays authoritative) or a
/// non-blank JSON string. A supplied value of any other type is rejected; it
/// must never fall back to the definition and execute a different task while
/// still reporting the parameter as consumed.
fn apply_entry_override(
    document: &mut crate::OrchestrationDocument,
    params: &Value,
    keys: &[&str],
) -> Result<Option<String>, CompositionError> {
    let mut applied: Option<(&str, String)> = None;
    for key in keys {
        let Some(value) = params.get(*key) else {
            continue;
        };
        let text = value.as_str().ok_or_else(|| {
            CompositionError::new(
                "orchestration_entry_input_rejected",
                format!(
                    "{key} must be a JSON string; {} is not a legal entry input",
                    json_type_name(value)
                ),
            )
        })?;
        if text.trim().is_empty() {
            return Err(CompositionError::new(
                "orchestration_entry_input_rejected",
                format!("{key} must not be blank"),
            ));
        }
        if applied.is_none() {
            applied = Some((key, text.to_owned()));
        }
    }
    if let Some((_, text)) = &applied {
        text.clone_into(&mut document.entry_task);
    }
    Ok(applied.map(|(key, _)| key.to_owned()))
}

fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Rejects a second retained collaboration carrying an execution
/// discriminator that another live or parked instance already owns. The scope
/// is the session's authorized collaboration state: retained instances, the
/// managed supervisor and parked handoffs. The check runs before any instance
/// or child session is created, so a refused admission leaves no orphan run.
fn reject_duplicate_execution_identity(
    session: &Session,
    execution_id: &str,
) -> Result<(), CompositionError> {
    let retained = session
        .orchestration_instances
        .values()
        .any(|instance| instance.execution_id() == execution_id)
        || session
            .collaboration_supervisor
            .retains_execution_id(execution_id)
        || session
            .agent
            .orchestration_handoffs()
            .retains_execution_id(execution_id);
    if retained {
        return Err(CompositionError::new(
            "duplicate_orchestration_execution",
            format!(
                "execution id {execution_id} is already retained in this session; \
                 a new instance needs a distinct execution id"
            ),
        ));
    }
    Ok(())
}

/// Whether an existing orchestration pattern consumes `entry_task` as real
/// task input. FanOut assignments and standalone literal/upstream steps do not.
fn orchestration_entry_input_consumed(document: &crate::OrchestrationDocument) -> bool {
    document.steps.iter().any(|step| {
        matches!(
            &step.kind,
            crate::orchestration::OrchStepKind::Sequence { .. }
                | crate::orchestration::OrchStepKind::Router { .. }
                | crate::orchestration::OrchStepKind::Supervise { .. }
        )
    })
}

/// Parses an inline orchestration document object from request params.
fn parse_orchestration(params: &Value) -> Result<crate::OrchestrationDocument, CompositionError> {
    let value = params.get("document").ok_or_else(|| {
        CompositionError::new("request_rejected", "missing orchestration document object")
    })?;
    let text = value.to_string();
    crate::OrchestrationDocument::parse(&text)
}

/// Applies a run-parameter budget override. Run parameters may only tighten
/// the immutable definition's caps (never raise them), so a reused definition
/// with different run params cannot silently expand an admitted envelope.
fn parse_budget_override(
    baseline: &crate::OrchestrationBudget,
    override_value: &Map<String, Value>,
) -> Result<crate::OrchestrationBudget, CompositionError> {
    let mut budget = baseline.clone();
    let tighten = |field: &str, current: u64| -> Result<u64, CompositionError> {
        match override_value.get(field) {
            Some(value) => {
                let requested = value.as_u64().ok_or_else(|| {
                    CompositionError::new(
                        "orchestration_rejected",
                        format!("budget override {field} must be an unsigned integer"),
                    )
                })?;
                if requested > current {
                    return Err(CompositionError::new(
                        "orchestration_budget_override_rejected",
                        format!(
                            "run-parameter {field}={requested} may not exceed the definition cap {current}"
                        ),
                    ));
                }
                Ok(requested)
            }
            None => Ok(current),
        }
    };
    budget.max_delegations = tighten("max_delegations", budget.max_delegations)?;
    budget.max_depth = tighten("max_depth", budget.max_depth)?;
    budget.max_tasks = tighten("max_tasks", budget.max_tasks)?;
    budget.model_calls = tighten("model_calls", budget.model_calls)?;
    budget.tool_calls = tighten("tool_calls", budget.tool_calls)?;
    if let Some(value) = override_value.get("max_turns_per_run") {
        let requested = value
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| {
                CompositionError::new(
                    "orchestration_rejected",
                    "budget override max_turns_per_run must be a u32",
                )
            })?;
        if requested > budget.max_turns_per_run {
            return Err(CompositionError::new(
                "orchestration_budget_override_rejected",
                "run-parameter max_turns_per_run may not exceed the definition cap",
            ));
        }
        budget.max_turns_per_run = requested;
    }
    Ok(budget)
}

/// Reads a bounded turn parameter, saturating to `u32::MAX` for an oversized
/// value rather than silently truncating it.
fn turn_param(params: &Value, default: u32) -> u32 {
    params
        .get("max_turns")
        .and_then(Value::as_u64)
        .map_or(default, |value| u32::try_from(value).unwrap_or(u32::MAX))
}

fn parse_document(params: &Value) -> Result<WorkflowDocument, CompositionError> {
    let value = params
        .get("document")
        .ok_or_else(|| CompositionError::new("request_rejected", "missing document object"))?;
    let text = value.to_string();
    WorkflowDocument::parse(&text)
}

/// Validates a module definition and returns its authoritative content
/// digest so the editor can seal encapsulated modules without computing a
/// hash in JavaScript.
fn module_seal(params: &Value) -> Result<Value, CompositionError> {
    let value = params
        .get("module")
        .ok_or_else(|| CompositionError::new("request_rejected", "missing module object"))?;
    let module = crate::parse_module(&value.to_string())?;
    let mut library = crate::ModuleLibrary::new();
    library.register(module.clone())?;
    Ok(serde_json::json!({
        "id": module.id,
        "version": module.version,
        "digest": module.digest_hex(),
    }))
}

/// Authoritative skill seal: validates the skill contract exactly like a
/// document embedding would and returns its content digest. The editor never
/// computes a skill identity itself.
fn skill_seal(params: &Value) -> Result<Value, CompositionError> {
    let value = params
        .get("skill")
        .ok_or_else(|| CompositionError::new("request_rejected", "missing skill object"))?;
    let skill = crate::skill::parse_skill(&value.to_string())?;
    Ok(serde_json::json!({
        "id": skill.id,
        "version": skill.version,
        "digest": skill.digest_hex(),
        "module_digest": skill.module.digest_hex(),
    }))
}

/// Generates a full workflow document from a named harness template so the
/// editor can instantiate templates through the authoritative Rust builder.
fn harness_instantiate(params: &Value) -> Result<Value, CompositionError> {
    let template = required_str(params, "template")?;
    let name = required_str(params, "name")?;
    let rounds = params
        .get("rounds")
        .and_then(Value::as_u64)
        .unwrap_or(2)
        .try_into()
        .map_err(|_| CompositionError::new("request_rejected", "rounds out of range"))?;
    let config = crate::HarnessConfig::bounded(&name, rounds);
    let assembly = match template.as_str() {
        "react" => crate::react(&config)?,
        "plan-execute-review" => crate::plan_execute_review(&config, false),
        "generate-critique-refine" => crate::generate_critique_refine(&config, true),
        "router-specialist" => {
            let specialists = params
                .get("specialists")
                .and_then(Value::as_u64)
                .unwrap_or(3)
                .try_into()
                .map_err(|_| {
                    CompositionError::new("request_rejected", "specialists out of range")
                })?;
            crate::router_specialist(&config, specialists)
        }
        other => {
            return Err(CompositionError::new(
                "unknown_template",
                format!("harness template {other} is not available"),
            ));
        }
    };
    let document: Value = serde_json::from_str(&assembly.to_workflow_json())
        .map_err(|error| CompositionError::new("workflow_json_rejected", error.to_string()))?;
    Ok(serde_json::json!({ "document": document }))
}

fn parse_inputs(params: &Value) -> Result<BTreeMap<String, String>, CompositionError> {
    let mut inputs = BTreeMap::new();
    let Some(object) = params.get("inputs").and_then(Value::as_object) else {
        return Ok(inputs);
    };
    for (key, value) in object {
        let text = value.as_str().ok_or_else(|| {
            CompositionError::new("request_rejected", format!("input {key} must be a string"))
        })?;
        inputs.insert(key.clone(), text.to_owned());
    }
    Ok(inputs)
}

/// Stable support matrix for the five objective-level wait distinctions.
/// Only states backed by frozen reducer contracts are reported as supported;
/// the rest name the honest alternative instead of faking a state.
fn wait_vocabulary() -> Value {
    serde_json::json!({
        "WAITING_FOR_INPUT": crate::agent::WAITING_FOR_INPUT_STATUS,
        "WAITING_FOR_RESULT": "scheduler_scheduled_state_waiting",
        "TURN_BUDGET_EXHAUSTED": "turn_budget_exhausted",
        "PAUSED": crate::agent::PAUSED_STATUS,
        "TERMINAL": "terminal",
    })
}

/// Observation-only decoding of a snapshot already present in handler inputs.
/// The declared scope is not consulted for authorization; trusted reads happened
/// earlier through the component's sealed identity and authorized scope.
fn observed_snapshot_identity(text: &str) -> Option<crate::SnapshotIdentity> {
    let json_text = text.strip_prefix("AFMEM1\n")?;
    let value: Value = serde_json::from_str(json_text).ok()?;
    let scope = value.get("scope").and_then(Value::as_str)?;
    crate::admit_snapshot(text, Some(scope))
        .ok()
        .map(|snapshot| snapshot.identity())
}

fn session_run_report<'a>(
    session: &'a Session,
    run_id: &str,
) -> Result<&'a crate::RunReport, CompositionError> {
    if let Ok(report) = session.repo.report(run_id) {
        Ok(report)
    } else {
        session.agent.repository().report(run_id)
    }
}

fn interaction_input(value: Option<&Value>) -> Result<crate::InteractionInput, CompositionError> {
    let object = value.and_then(Value::as_object).ok_or_else(|| {
        CompositionError::new("interaction_type_rejected", "input must be a typed object")
    })?;
    if object.len() != 2 || !object.contains_key("type") || !object.contains_key("value") {
        return Err(CompositionError::new(
            "interaction_type_rejected",
            "input requires exactly type and value",
        ));
    }
    let value = object.get("value").expect("checked key");
    match object.get("type").and_then(Value::as_str) {
        Some("string") => value
            .as_str()
            .map(|value| crate::InteractionInput::String(value.to_owned()))
            .ok_or_else(|| {
                CompositionError::new("interaction_type_rejected", "string input is required")
            }),
        Some("bool") => value
            .as_bool()
            .map(crate::InteractionInput::Bool)
            .ok_or_else(|| {
                CompositionError::new("interaction_type_rejected", "bool input is required")
            }),
        Some("int64") => value
            .as_i64()
            .map(crate::InteractionInput::Int64)
            .ok_or_else(|| {
                CompositionError::new("interaction_type_rejected", "int64 input is required")
            }),
        Some("decision") => match value.as_str() {
            Some("approve") => Ok(crate::InteractionInput::Decision(
                crate::InteractionDecision::Approve,
            )),
            Some("reject") => Ok(crate::InteractionInput::Decision(
                crate::InteractionDecision::Reject,
            )),
            _ => Err(CompositionError::new(
                "interaction_type_rejected",
                "decision input must be approve or reject",
            )),
        },
        _ => Err(CompositionError::new(
            "interaction_type_rejected",
            "input type is not string, bool, int64, or decision",
        )),
    }
}

/// Parses a Round29 ledger entry from bridge parameters.
fn resource_entry_from_params(params: &Value) -> Result<DurableResourceEntry, CompositionError> {
    Ok(DurableResourceEntry {
        kind: required_str(params, "kind")?,
        ledger_id: required_str(params, "ledger_id")?,
        reference: params
            .get("reference")
            .and_then(Value::as_str)
            .map(str::to_owned),
        units: params.get("units").and_then(Value::as_u64).unwrap_or(0),
        scope: params
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("studio")
            .to_owned(),
    })
}

/// Round29 receipt JSON (stable outcome tokens from the P36 backend).
fn receipt_json(receipt: &DurableFactReceipt) -> Value {
    json!({
        "identity": receipt.identity,
        "outcome": receipt.outcome,
        "generation": receipt.generation,
        "state_revision": receipt.state_revision,
    })
}

fn required_str(params: &Value, key: &str) -> Result<String, CompositionError> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| CompositionError::new("request_rejected", format!("missing string {key}")))
}

fn dependency_target_from_value(
    value: &Value,
) -> Result<crate::agent::SkillDependencyTarget, CompositionError> {
    Ok(crate::agent::SkillDependencyTarget {
        kind: required_str(value, "kind")?,
        component: required_str(value, "component")?,
        node: required_str(value, "node")?,
        consumer_component: required_str(value, "consumer_component")?,
        consumer_node: required_str(value, "consumer_node")?,
        version: required_str(value, "version")?,
        reference: required_str(value, "reference")?,
        identity_digest: required_str(value, "identity_digest")?,
        content_digest: required_str(value, "content_digest")?,
        field: optional_str(value, "field")?.unwrap_or_default(),
    })
}

fn dependency_targets_from_value(
    value: Option<&Value>,
) -> Result<std::collections::BTreeMap<String, crate::agent::SkillDependencyTarget>, CompositionError>
{
    let Some(value) = value else {
        return Ok(std::collections::BTreeMap::new());
    };
    let rows = value.as_object().ok_or_else(|| {
        CompositionError::new(
            "skill_dependency_binding_rejected",
            "dependency targets must be an object keyed by token",
        )
    })?;
    rows.iter()
        .map(|(token, target)| Ok((token.clone(), dependency_target_from_value(target)?)))
        .collect()
}

fn dependency_bindings_from_value(
    value: Option<&Value>,
) -> Result<Vec<crate::agent::SkillDependencyBinding>, CompositionError> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let rows = value.as_array().ok_or_else(|| {
        CompositionError::new(
            "skill_dependency_binding_rejected",
            "skill_dependency_bindings must be an array",
        )
    })?;
    rows.iter()
        .map(|row| {
            Ok(crate::agent::SkillDependencyBinding {
                skill_id: required_str(row, "skill_id")?,
                skill_version: required_str(row, "skill_version")?,
                skill_digest: required_str(row, "skill_digest")?,
                prompt: dependency_targets_from_value(row.get("prompt"))?,
                context: dependency_targets_from_value(row.get("context"))?,
            })
        })
        .collect()
}

fn tool_definition_public_json(definition: &crate::extension::ToolDefinition) -> Value {
    serde_json::json!({
        "tool_id": definition.tool_id,
        "version": definition.version,
        "definition_digest": definition.definition_digest,
        "implementation_id": definition.implementation_id,
        "implementation_version": definition.implementation_version,
        "implementation_pin": definition.implementation_pin,
        "implementation_digest": definition.implementation_digest,
        "params": definition.params.iter().map(|param| serde_json::json!({
            "name": param.name,
            "value_type": param.value_type.as_str(),
            "required": param.required,
            "max_bytes": param.max_bytes,
        })).collect::<Vec<_>>(),
        "returns": {
            "value_type": definition.returns.value_type.as_str(),
            "max_bytes": definition.returns.max_bytes,
        },
        "capabilities": definition.capabilities,
        "side_effect": definition.side_effect.as_str(),
        "max_request_bytes": definition.max_request_bytes,
        "host_binding": definition.host_binding,
        "failure_types": definition.failure_types,
        "max_execution_ms": definition.max_execution_ms,
    })
}

fn tool_pin_map(
    value: Option<&Value>,
) -> Result<std::collections::BTreeMap<String, crate::extension::ToolDefinitionPin>, CompositionError>
{
    let Some(value) = value else {
        return Ok(std::collections::BTreeMap::new());
    };
    let rows = value.as_object().ok_or_else(|| {
        CompositionError::new(
            "tool_definition_pin_rejected",
            "tool_pins must be an object keyed by component",
        )
    })?;
    rows.iter()
        .map(|(component, row)| {
            Ok((
                component.clone(),
                crate::extension::ToolDefinitionPin::from_value(row)?,
            ))
        })
        .collect()
}

/// Parses one scripted fixture turn from Studio JSON. The finish token
/// vocabulary is the normalized provider contract's own; anything else is
/// rejected instead of guessed.
fn scripted_turn_from_value(
    row: &Value,
) -> Result<crate::provider_adapter::WireTurn, CompositionError> {
    use crate::provider::{ProviderFinish, ProviderToolCall};
    use crate::provider_adapter::{ProviderCompletionDraft, WireTurn};
    let object = row.as_object().ok_or_else(|| {
        CompositionError::new("provider_transport_rejected", "turn must be an object")
    })?;
    let finish_token = object
        .get("finish")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            CompositionError::new("provider_transport_rejected", "turn is missing finish")
        })?;
    let finish = match finish_token {
        "stop" => ProviderFinish::Stop,
        "tool_use" => ProviderFinish::ToolUse,
        "truncated" => ProviderFinish::Truncated,
        "rejected" => ProviderFinish::Rejected,
        other => {
            return Err(CompositionError::new(
                "provider_transport_rejected",
                format!("unknown finish token {other}"),
            ));
        }
    };
    let content = object
        .get("content")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let tool_calls = object
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|call| {
                    Ok(ProviderToolCall {
                        call_id: required_str(call, "call_id")?,
                        tool: required_str(call, "tool")?,
                        arguments: call
                            .get("arguments")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                    })
                })
                .collect::<Result<Vec<_>, CompositionError>>()
        })
        .transpose()?
        .unwrap_or_default();
    Ok(WireTurn::Complete(ProviderCompletionDraft {
        finish,
        content,
        tool_calls,
    }))
}

/// Builds the offline protocol adapter named by a Studio declaration.
fn declared_protocol(
    name: &str,
) -> Result<Arc<dyn crate::provider_adapter::ModelProtocolAdapter>, CompositionError> {
    match name {
        "openai-style" => Ok(Arc::new(
            crate::provider_adapter::OpenAiStyleProtocolAdapter,
        )),
        "anthropic-style" => Ok(Arc::new(
            crate::provider_adapter::AnthropicStyleProtocolAdapter,
        )),
        other => Err(CompositionError::new(
            "provider_protocol_unknown",
            format!("no offline protocol fixture named {other}"),
        )),
    }
}

/// Registers one host-declared provider transport onto a runtime being
/// restored. The owning process re-declares exactly the offline transports
/// it serves; nothing here reads credentials or touches a network.
fn local_tool_from_declaration(
    row: &Value,
) -> Result<crate::local_data::LocalDataToolAdapter, CompositionError> {
    let adapter_id = required_str(row, "adapter_id")?;
    let version = optional_str(row, "version")?.unwrap_or_else(|| "1.0.0".to_owned());
    let operation = required_str(row, "operation")?;
    let operation = crate::local_data::LocalDataOperation::parse(&operation).ok_or_else(|| {
        CompositionError::new(
            "local_adapter_config_rejected",
                "operation must be local-text-search@1, local-json-transform@1, local-validate-compare@1, local-evidence-envelope@1, local-event-filter@1, local-timeline@1, local-correlate@1, local-acceptance-gate@1, local-field-text@1, local-source-attestation@1, local-case-expectations@1 or local-forensic-review@1",
        )
    })?;
    let result_cap = row
        .get("result_cap")
        .and_then(Value::as_u64)
        .map(|value| {
            usize::try_from(value).map_err(|_| {
                CompositionError::new("local_adapter_config_rejected", "result_cap is too large")
            })
        })
        .transpose()?
        .unwrap_or(crate::local_data::LOCAL_DATA_MAX_RESULTS);
    crate::local_data::LocalDataToolAdapter::with_result_cap(
        &adapter_id,
        &version,
        operation,
        result_cap,
    )
}

fn is_live_grant_identity(provider_id: &str, model_id: &str) -> bool {
    provider_id == crate::provider_live::GRANT_PROVIDER_ID
        && model_id == crate::provider_live::GRANT_MODEL_ID
}

fn restore_provider_transport_declaration(
    runtime: &mut crate::AgentRuntime,
    row: &Value,
) -> Result<(), CompositionError> {
    let provider_id = required_str(row, "provider_id")?;
    let model_id = required_str(row, "model_id")?;
    let model_version =
        provider_optional_str(row, "model_version")?.unwrap_or_else(|| "1.0.0".to_owned());
    let protocol_name = required_str(row, "protocol")?;
    if is_live_grant_identity(&provider_id, &model_id) {
        if protocol_name != "openai-chat-completions-live"
            || model_version != crate::provider_live::GRANT_MODEL_VERSION
        {
            return Err(CompositionError::new(
                "live_restore_identity_rejected",
                "the live restore declaration must pin the grant model version and live protocol",
            ));
        }
        let ledger = crate::provider_live::LiveRequestLedger::global();
        let transport = crate::provider_live::LiveHttpsProviderTransport::new(Arc::clone(&ledger))?;
        runtime
            .register_provider_transport(Arc::new(transport))
            .map_err(|failure| {
                CompositionError::new("provider_transport_rejected", failure.code())
            })?;
        runtime.attach_live_provider_ledger(ledger);
        return Ok(());
    }
    let protocol = declared_protocol(protocol_name.as_str())?;
    let turns = row
        .get("turns")
        .and_then(Value::as_array)
        .map(
            |rows| -> Result<Vec<crate::provider_adapter::WireTurn>, CompositionError> {
                rows.iter()
                    .map(scripted_turn_from_value)
                    .collect::<Result<Vec<_>, _>>()
            },
        )
        .transpose()?
        .unwrap_or_default();
    let transport = crate::provider_adapter::ScriptedProtocolTransport::new(
        crate::provider::ProviderIdentity {
            provider_id: provider_id.clone(),
            model_id: model_id.clone(),
            model_version: model_version.clone(),
            transport: "scripted".to_owned(),
        },
        protocol,
        turns,
    )
    .with_repeat_last();
    runtime
        .register_provider_transport(Arc::new(transport))
        .map_err(|failure| CompositionError::new("provider_transport_rejected", failure.code()))
}

fn select_provider_tools(
    runtime: &crate::AgentRuntime,
    tool_ids: &[String],
    pins: Option<&Value>,
) -> Result<Vec<std::sync::Arc<crate::extension::ToolDefinition>>, CompositionError> {
    let pins = tool_pin_map(pins)?;
    if pins.keys().any(|tool_id| !tool_ids.contains(tool_id)) {
        return Err(CompositionError::new(
            "tool_definition_pin_rejected",
            "provider tool_pins contains a tool outside the declared tools list",
        ));
    }
    tool_ids
        .iter()
        .map(|tool_id| {
            if let Some(pin) = pins.get(tool_id) {
                let selected = runtime
                    .tool_definition_catalog()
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
                return Ok(selected);
            }
            runtime
                .tool_definitions()
                .get(tool_id)
                .cloned()
                .ok_or_else(|| {
                    CompositionError::new(
                        "tool_definition_unknown",
                        format!("tool definition {tool_id} is not registered"),
                    )
                })
        })
        .collect()
}

/// Rebuilds one host-declared provider model binding onto a runtime being
/// restored, after the tool definitions it names are present.
fn restore_provider_binding_declaration(
    runtime: &mut crate::AgentRuntime,
    row: &Value,
) -> Result<(), CompositionError> {
    let provider_id = required_str(row, "provider_id")?;
    let model_id = required_str(row, "model_id")?;
    let adapter_id = required_str(row, "adapter_id")?;
    let version = provider_optional_str(row, "version")?.unwrap_or_else(|| "1.0.0".to_owned());
    let tool_ids = provider_string_list(row, "tools")?;
    let tools = select_provider_tools(runtime, &tool_ids, row.get("tool_pins"))?;
    let max_response_bytes = provider_optional_u64(row, "max_response_bytes")?
        .map(|value| {
            usize::try_from(value).map_err(|_| {
                CompositionError::new(
                    "provider_config_type_rejected",
                    "max_response_bytes does not fit the platform size",
                )
            })
        })
        .transpose()?;
    let config = crate::provider_adapter::ProviderModelConfig {
        system_prompt: provider_optional_str(row, "system_prompt")?.unwrap_or_default(),
        prompt_template: provider_optional_str(row, "prompt_template")?,
        context_fields: provider_string_list(row, "context_fields")?,
        memory_snapshot: declared_memory_snapshot(row.get("memory_snapshot"))?,
        credential: provider_optional_str(row, "credential_handle")?
            .map(crate::provider::CredentialReference::with_handle)
            .unwrap_or_else(crate::provider::CredentialReference::none),
        max_response_bytes,
        timeout_ms: provider_optional_u64(row, "timeout_ms")?,
        cancellable: provider_optional_bool(row, "cancellable")?.unwrap_or(false),
        tools: tools
            .into_iter()
            .map(|definition| crate::provider_adapter::ProviderToolBinding { definition })
            .collect(),
    };
    let protocol_name =
        provider_optional_str(row, "protocol")?.unwrap_or_else(|| "openai-style".to_owned());
    let protocol: std::sync::Arc<dyn crate::provider_adapter::ModelProtocolAdapter> =
        if is_live_grant_identity(&provider_id, &model_id) {
            if protocol_name != "openai-chat-completions-live" {
                return Err(CompositionError::new(
                    "live_protocol_required",
                    "the restored live model must use openai-chat-completions-live",
                ));
            }
            crate::provider_live::admit_live_provider_config(&config)?;
            std::sync::Arc::new(crate::provider_live::OpenAiChatCompletionsLiveAdapter)
        } else {
            declared_protocol(protocol_name.as_str())?
        };
    runtime.bind_provider_model(
        &provider_id,
        &model_id,
        &adapter_id,
        &version,
        protocol,
        config,
    )?;
    Ok(())
}

fn optional_str(params: &Value, key: &str) -> Result<Option<String>, CompositionError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(CompositionError::new(
            "request_rejected",
            format!("field {key} must be a string"),
        )),
    }
}

/// Strictly typed provider configuration field: an absent or explicit null
/// field stays optional, but a present field of the wrong type is a rejected
/// request — never a silent fallback to the default value.
fn provider_optional_u64(row: &Value, key: &str) -> Result<Option<u64>, CompositionError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(value)) => value.as_u64().map(Some).ok_or_else(|| {
            CompositionError::new(
                "provider_config_type_rejected",
                format!("field {key} must be an unsigned integer"),
            )
        }),
        Some(_) => Err(CompositionError::new(
            "provider_config_type_rejected",
            format!("field {key} must be an unsigned integer"),
        )),
    }
}

/// Strictly typed provider configuration flag: see [`provider_optional_u64`].
fn provider_optional_bool(row: &Value, key: &str) -> Result<Option<bool>, CompositionError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(CompositionError::new(
            "provider_config_type_rejected",
            format!("field {key} must be a boolean"),
        )),
    }
}

/// Strictly typed provider configuration string: see [`provider_optional_u64`].
fn provider_optional_str(row: &Value, key: &str) -> Result<Option<String>, CompositionError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(CompositionError::new(
            "provider_config_type_rejected",
            format!("field {key} must be a string"),
        )),
    }
}

/// Parses one strictly typed, user-declared memory snapshot binding from a
/// bind/restore declaration. The object shape is `{document, keys, role,
/// scope?}`: `document` is the exact AFMEM1 snapshot text, `keys` is the
/// declared selection in assembly order, `role` is `system` or `user`. A
/// present but malformed field is a rejected request — never a silent
/// fallback; an absent or null field binds no memory at all.
fn declared_memory_snapshot(
    value: Option<&Value>,
) -> Result<Option<crate::provider_adapter::ProviderMemorySnapshotBinding>, CompositionError> {
    let Some(object) = value else {
        return Ok(None);
    };
    let Some(object) = object.as_object() else {
        return Err(CompositionError::new(
            "provider_config_type_rejected",
            "memory_snapshot must be an object",
        ));
    };
    let wrapper = Value::Object(object.clone());
    let document = provider_optional_str(&wrapper, "document")?.ok_or_else(|| {
        CompositionError::new(
            "provider_config_type_rejected",
            "memory_snapshot.document is required",
        )
    })?;
    let keys = provider_string_list(&wrapper, "keys")?;
    let role = match provider_optional_str(&wrapper, "role")?
        .unwrap_or_else(|| "system".to_owned())
        .as_str()
    {
        "system" => crate::provider_adapter::ProviderMemoryRole::System,
        "user" => crate::provider_adapter::ProviderMemoryRole::User,
        other => {
            return Err(CompositionError::new(
                "provider_config_type_rejected",
                format!("memory_snapshot.role must be system or user, not {other:?}"),
            ));
        }
    };
    let expected_scope = provider_optional_str(&wrapper, "scope")?;
    Ok(Some(
        crate::provider_adapter::ProviderMemorySnapshotBinding::new(
            &document,
            keys,
            role,
            expected_scope.as_deref(),
        )?,
    ))
}

/// Strictly typed provider string list. A missing or null field is an empty
/// list; a non-array field or a non-string element is rejected instead of
/// being silently dropped.
fn provider_string_list(row: &Value, key: &str) -> Result<Vec<String>, CompositionError> {
    match row.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(rows)) => rows
            .iter()
            .map(|value| {
                value.as_str().map(str::to_owned).ok_or_else(|| {
                    CompositionError::new(
                        "provider_config_type_rejected",
                        format!("field {key} must contain strings only"),
                    )
                })
            })
            .collect(),
        Some(_) => Err(CompositionError::new(
            "provider_config_type_rejected",
            format!("field {key} must be an array of strings"),
        )),
    }
}

fn unknown_session(id: &str) -> CompositionError {
    CompositionError::new(
        "unknown_session",
        format!("session {id} is not open in this manager"),
    )
}

fn unknown_orchestration_instance(id: &str) -> CompositionError {
    CompositionError::new(
        "unknown_orchestration_instance",
        format!("orchestration instance {id} is not retained in this session"),
    )
}

fn registry_asset_name(id: &str, digest: &str) -> String {
    let prefix = digest.get(..12).unwrap_or(digest);
    format!("{}-{prefix}", id.replace('_', "-"))
}

fn restore_provider_document(
    runtime: &mut crate::AgentRuntime,
    document: &Value,
) -> Result<(), CompositionError> {
    let models = document
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| CompositionError::new("provider_rejected", "models must be an array"))?;
    for row in models {
        let model_id = required_str(row, "model_id")?;
        let implementation_id = required_str(row, "implementation_id")?;
        if runtime
            .registry()
            .model_identities()
            .any(|identity| identity.id == implementation_id)
        {
            continue;
        }
        // Only the explicitly generic local TransportModelAdapter contract can
        // reconstruct a missing implementation. Unknown/custom bodies fail.
        if implementation_id != model_id
            || row
                .get("params")
                .and_then(Value::as_array)
                .is_some_and(|params| !params.is_empty())
        {
            return Err(CompositionError::new(
                "adapter_restore_unknown_implementation",
                format!("model implementation {implementation_id} is not locally reconstructable"),
            ));
        }
        let version = required_str(row, "version")?;
        let implementation_version = required_str(row, "implementation_version")?;
        let strings = |key: &str| -> Result<Vec<String>, CompositionError> {
            row.get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|value| {
                    value.as_str().map(str::to_owned).ok_or_else(|| {
                        CompositionError::new("provider_rejected", format!("{key} must be strings"))
                    })
                })
                .collect()
        };
        let pin = row
            .get("implementation_pin")
            .and_then(Value::as_str)
            .map_or(
                crate::AdapterIdentity::pin_for(&implementation_id, &implementation_version),
                str::to_owned,
            );
        let model = crate::extension::ModelDefinition {
            model_id: model_id.clone(),
            version,
            implementation_id: implementation_id.clone(),
            implementation_version: implementation_version.clone(),
            implementation_pin: pin,
            implementation_digest: String::new(),
            params: Vec::new(),
            prompt_template: row
                .get("prompt_template")
                .and_then(Value::as_str)
                .unwrap_or("task={task}\nobs={observation}")
                .to_owned(),
            context_fields: strings("context_fields")?,
            tool_catalog: strings("tool_catalog")?,
            max_input_bytes: usize::try_from(
                row.get("max_input_bytes")
                    .and_then(Value::as_u64)
                    .unwrap_or(65536),
            )
            .unwrap_or(usize::MAX),
            max_output_bytes: usize::try_from(
                row.get("max_output_bytes")
                    .and_then(Value::as_u64)
                    .unwrap_or(16384),
            )
            .unwrap_or(usize::MAX),
            model_budget: row.get("model_budget").and_then(Value::as_u64).unwrap_or(8),
            tool_budget: row.get("tool_budget").and_then(Value::as_u64).unwrap_or(8),
            failure_types: strings("failure_types")?,
            response_type: row
                .get("response_type")
                .and_then(Value::as_str)
                .unwrap_or(crate::extension::ACTION_ENVELOPE_RESPONSE)
                .to_owned(),
            failure_policy: row
                .get("failure_policy")
                .and_then(Value::as_str)
                .unwrap_or(crate::extension::FAIL_CLOSED_POLICY)
                .to_owned(),
            definition_digest: String::new(),
        };
        if model.response_type == crate::extension::TASK_FINAL_RESPONSE {
            let adapter = crate::adapter::FinalTaskModelAdapter::new(
                &implementation_id,
                &implementation_version,
            )?;
            if let Some(expected) = row.get("implementation_digest").and_then(Value::as_str)
                && expected != adapter.identity().implementation_digest
            {
                return Err(CompositionError::new(
                    "adapter_restore_implementation_mismatch",
                    format!(
                        "final-task implementation {implementation_id} digest changed during restore"
                    ),
                ));
            }
            runtime
                .registry_mut()
                .register_model(std::sync::Arc::new(adapter))?;
            continue;
        }
        let adapter = crate::extension::TransportModelAdapter::new(
            model,
            Arc::new(crate::extension::DeterministicLocalTransport),
        );
        runtime.registry_mut().register_model(Arc::new(adapter))?;
    }
    let definition =
        crate::extension::ProviderDefinition::from_value(document, runtime.registry())?;
    runtime.providers_mut().register(definition)?;
    Ok(())
}

/// Read-only JSON projection of one facility observation snapshot.
fn worker_facility_json(view: &crate::worker::FacilityView) -> Value {
    // Round38 observation contract: an unavailable observation (poisoned
    // facility lock) is published as explicitly unavailable. It never
    // borrows numeric placeholder values, because a missing observation must
    // not be readable as a zero observation. The `null` facility payload
    // (facility not enabled) stays the distinct honest "disabled" state.
    if !view.observation_available {
        return serde_json::json!({
            "available": false,
            "reason": "facility_observation_lock_poisoned",
        });
    }
    serde_json::json!({
        "available": true,
        "grant_id": view.grant_id,
        "max_workers": view.max_workers,
        "exited_workers": view.exited_workers,
        "detached_workers": view.detached_workers,
        "worker_threads": view.worker_threads.iter().map(|thread| {
            serde_json::json!({
                "index": thread.index,
                "name": thread.name,
                "finished": thread.finished,
                "executed_jobs": thread.executed_jobs,
            })
        }).collect::<Vec<_>>(),
        "closed": view.closed,
        "cleanup_pending": view.cleanup_pending.as_ref().map(|cleanup| {
            serde_json::json!({
                "recorded_at_ms": cleanup.recorded_at_ms,
                "detached_workers": cleanup.detached_workers,
                "executing_lease_ids": cleanup.executing_lease_ids,
                "undrained_completions": cleanup.undrained_completions,
            })
        }),
        "queued_leases": view.queued_leases,
        "executing_leases": view.executing_leases,
        "completed_undrained": view.completed_undrained,
        "unsettled_jobs": view.unsettled_jobs,
        "unsettled_request_bytes": view.unsettled_request_bytes,
        "unsettled_result_bytes": view.unsettled_result_bytes,
        "leases": view.leases.iter().map(|lease| {
            serde_json::json!({
                "lease_id": lease.lease_id,
                "scoped_key": lease.scoped_key,
                "run_id": lease.run_id,
                "component": lease.component,
                "node_id": lease.node_id,
                "occurrence": lease.occurrence,
                "attempt": lease.attempt,
                "request_digest": lease.request_digest,
                "adapter_id": lease.adapter_id,
                "implementation_digest": lease.implementation_digest,
                "profile_digest": lease.profile_digest,
                "policy_digest": lease.policy_digest,
                "grant_id": lease.grant_id,
                "request_bytes": lease.request_bytes,
                "state": lease.state.as_str(),
                "started_at_ms": lease.started_at_ms,
                "completed_at_ms": lease.completed_at_ms,
                "worker": lease.worker,
                "budget_settled": lease.budget_settled,
            })
        }).collect::<Vec<_>>(),
        "totals": {
            "issued": view.totals.issued,
            "drained": view.totals.drained,
            "orphans_dropped": view.totals.orphans_dropped,
            "revoked": view.totals.revoked,
            "refused": view.totals.refused,
            "panics": view.totals.panics,
            "over_limit_results": view.totals.over_limit_results,
        },
    })
}

fn pending_effect_json(view: &crate::PendingEffectView) -> Value {
    serde_json::json!({
        "invocation_id": view.invocation_id,
        "completion_token": view.completion_token,
        "occurrence": view.occurrence,
        "node_id": view.node_id,
        "component": view.component,
        "attempt": view.attempt,
        "dispatched_turn": view.dispatched_turn,
        "deadline_turn": view.deadline_turn,
        "logical_deadline_turn": view.deadline_turn,
        "request_digest": view.request_digest,
        "adapter_id": view.adapter_id,
        "implementation_digest": view.implementation_digest,
        "profile_digest": view.profile_digest,
        "policy_digest": view.policy_digest,
        "dispatched_at_ms": view.dispatched_at_ms,
        "queue_deadline_ms": view.queue_deadline_ms,
        "dispatch_deadline_ms": view.dispatch_deadline_ms,
        "completion_deadline_ms": view.completion_deadline_ms,
        "cancel_deadline_ms": view.cancel_deadline_ms,
        "execution_started_at_ms": view.execution_started_at_ms,
        "transport_completed_at_ms": view.transport_completed_at_ms,
        "monotonic_deadlines": {
            "queue": view.queue_deadline_ms,
            "dispatch": view.dispatch_deadline_ms,
            "completion": view.completion_deadline_ms,
            "cancel": view.cancel_deadline_ms,
        },
        "deadline_anchors": {
            "queue": "dispatched_at_ms",
            "dispatch": "execution_started_at_ms",
            "completion": "transport_completed_at_ms",
            "cancel": "cancel_requested_at_ms",
        },
    })
}

fn refusal_json(refusal: &PreDispatchRefusal) -> Value {
    serde_json::json!({
        "seq": refusal.seq,
        "occurrence": refusal.occurrence,
        "node_id": refusal.node_id,
        "component": refusal.component,
        "role": refusal.role,
        "budget": refusal.budget,
        "limit": refusal.limit,
        "observed": refusal.observed,
        "stage": refusal.stage,
    })
}

fn envelope_error(request_id: &str, code: &str, message: &str) -> Value {
    serde_json::json!({
        "request_id": request_id,
        "ok": false,
        "error": {"code": code, "message": message},
    })
}

#[cfg(test)]
mod round33_interaction_recovery_tests {
    use super::*;
    use crate::adapter::EchoToolAdapter;
    use std::sync::Arc;

    fn call(manager: &mut SessionManager, op: &str, params: Value) -> Result<Value, String> {
        let response = manager.dispatch(&json!({
            "request_id": format!("r33-interaction-internal-{op}"), "op": op, "params": params,
        }));
        if response["ok"] == true {
            Ok(response["data"].clone())
        } else {
            Err(format!(
                "{}: {}",
                response["error"]["code"].as_str().unwrap_or("unknown"),
                response["error"]["message"].as_str().unwrap_or("")
            ))
        }
    }

    fn ok(manager: &mut SessionManager, op: &str, params: Value) -> Value {
        call(manager, op, params).unwrap_or_else(|error| panic!("{op}: {error}"))
    }

    fn declare_host(manager: &mut SessionManager, outer: &str) -> String {
        ok(manager, "session.create", json!({"session_id": outer}));
        manager
            .sessions
            .get_mut(outer)
            .expect("outer Session")
            .agent
            .registry_mut()
            .register_tool(Arc::new(
                EchoToolAdapter::new("interaction-echo", "1.0.0", "").expect("exact host Echo"),
            ))
            .expect("register host Tool");
        let graph = json!({
            "format": "agentflow.user-harness.experimental", "id": "interaction-recovery-harness",
            "version": "1.0.0", "root": "main",
            "nodes": [
                {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
                {"id": "ask", "kind": "tool", "component": "interaction-tool", "behavior": "echo", "version": "1.0.0", "implementation": "interaction-echo", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
                {"id": "main", "kind": "sequence", "children": ["ask"]}
            ],
            "edges": [{"from": "task", "from_port": "out", "to": "ask", "to_port": "in"}],
            "budgets": {"tool_calls": 2, "invocations": 2, "advance_turns": 64}
        });
        let assembled = ok(
            manager,
            "studio.harness.assemble",
            json!({"session_id": outer, "document": graph}),
        );
        ok(
            manager,
            "agent.definition.register",
            json!({
                "session_id": outer, "id": "interaction-recovery-agent", "version": "1.0.0",
                "task_input": "task", "result_output": "answer", "document": assembled["document"],
                "bindings": [{"component": "interaction-tool", "adapter_id": "interaction-echo", "role": "tool"}],
                "capabilities": ["interaction-tool"],
            }),
        );
        ok(
            manager,
            "agent.instantiate",
            json!({"session_id": outer, "definition": "interaction-recovery-agent", "version": "1.0.0", "name": "primary"}),
        )["instance_id"].as_str().unwrap().to_owned()
    }

    #[test]
    fn interaction_followup_recovers_the_same_store_after_projection_interruption() {
        let unique = std::process::id();
        let outer = format!("r33-interaction-recovery-{unique}");
        let source_run = format!("r33-interaction-source-{unique}");
        let mut manager = SessionManager::load().expect("manager");
        let instance = declare_host(&mut manager, &outer);
        let agent_session = ok(
            &mut manager,
            "agent.session.open",
            json!({"session_id": outer, "instance": instance, "name": "recover-interaction", "persistent": true}),
        )["agent_session_id"].as_str().unwrap().to_owned();
        let request_text = crate::interaction::simulate_interaction(
            "kind=approval_request;input=decision",
            "Approve persistent recovery?",
        )
        .expect("canonical AFINT1 source");
        let source = ok(
            &mut manager,
            "agent.task.run",
            json!({"session_id": outer, "agent_session": agent_session, "run_id": source_run, "task": request_text.clone(), "max_turns": 8}),
        );
        assert_eq!(source["terminal"], "succeeded");
        let report = ok(
            &mut manager,
            "agent.run.report",
            json!({"session_id": outer, "run_id": source_run}),
        );
        assert_eq!(
            report["invocation_rows"][0]["handler_output"],
            format!("obs=interaction-echo:{request_text}")
        );
        let occurrence = report["invocation_rows"][0]["occurrence"].as_str().unwrap();
        let request = ok(
            &mut manager,
            "interaction.register",
            json!({"session_id": outer, "agent_session_id": agent_session, "run_id": source_run, "node_id": "ask", "occurrence": occurrence}),
        );
        let interaction_id = request["interaction_id"].as_str().unwrap().to_owned();
        ok(
            &mut manager,
            "interaction.resolve",
            json!({"session_id": outer, "agent_session_id": agent_session, "interaction_id": interaction_id, "input": {"type": "decision", "value": "approve"}}),
        );
        let followup = crate::interaction::persistent_followup_run_id(&interaction_id);
        crate::persistent_session::FAIL_STAGING_AFTER_WRITE
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let interrupted = call(
            &mut manager,
            "interaction.consume",
            json!({"session_id": outer, "agent_session_id": agent_session, "interaction_id": interaction_id, "transcript_window": 4}),
        )
        .expect_err("the consumption projection is interrupted after Run creation");
        assert!(
            interrupted.starts_with("persistent_record_write_failed:"),
            "{interrupted}"
        );
        assert!(
            Path::new(SessionManager::R32_STUDIO_RUN_ROOT)
                .join(&followup)
                .is_dir()
        );

        // Drive only the existing Run through AgentRuntime, deliberately not
        // calling SessionManager's successful projection boundary again.
        let session = manager.sessions.get_mut(&outer).expect("live Session");
        for _ in 0..64 {
            let progress = session
                .agent
                .advance_task(&agent_session, &followup, 8)
                .expect("advance existing Followup");
            if progress.terminal.is_some() {
                assert_eq!(progress.terminal.as_deref(), Some("succeeded"));
                break;
            }
        }
        for run in [&source_run, &followup] {
            session
                .agent
                .repository_mut()
                .close_execution_owner(run)
                .expect("single-Run release");
        }
        drop(manager);

        let mut restored = SessionManager::load().expect("fresh manager");
        let restored_instance = declare_host(&mut restored, &outer);
        assert_eq!(restored_instance, instance);
        let reopened = ok(
            &mut restored,
            "agent.session.reopen",
            json!({"session_id": outer, "instance": restored_instance, "name": "recover-interaction"}),
        );
        assert_eq!(reopened["agent_session_id"], agent_session);
        let consumed = ok(
            &mut restored,
            "interaction.consume",
            json!({"session_id": outer, "agent_session_id": agent_session, "interaction_id": interaction_id, "transcript_window": 4}),
        );
        assert_eq!(consumed["run_id"], followup);
        assert_eq!(consumed["recovered_existing"], true);
        let management = ok(
            &mut restored,
            "agent.management.view",
            json!({"session_id": outer}),
        );
        assert_eq!(
            management["sessions"][0]["task_order"],
            json!([&source_run, &followup])
        );
        assert_eq!(management["runs_in_repository"], 2);
        let duplicate = call(
            &mut restored,
            "interaction.consume",
            json!({"session_id": outer, "agent_session_id": agent_session, "interaction_id": interaction_id, "transcript_window": 4}),
        )
        .expect_err("the recovered consumed request cannot create another Run");
        assert!(
            duplicate.starts_with("interaction_request_closed:"),
            "{duplicate}"
        );
        let replay = ok(
            &mut restored,
            "agent.run.replay_existing",
            json!({"session_id": outer, "run_id": followup}),
        );
        assert_eq!(replay["handler_calls"], 0);
        assert_eq!(replay["matches"], true);
    }
}
