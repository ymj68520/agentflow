//! In-process run and session management over the existing durability store.
//!
//! # Identity mapping (no new taxonomy, no new hash domain)
//!
//! The frozen five-category identity model reserves the runtime-occurrence
//! category but does not yet freeze wire types for it. This module therefore
//! materializes run management using identities that already exist, and it
//! never invents a new id scheme or ABI:
//!
//! | Objective name | Materialized as |
//! |---|---|
//! | `WorkflowRun` | one [`af_durability::RunIdentity`] `{ run_id, ExecutionEpoch(0) }` plus one [`RunRecord`] in this repository |
//! | `ExecutionEpoch` | `ExecutionEpoch(0)`; a run never chains to a second epoch in this in-process model |
//! | `AgentInstance` / `Occurrence` | one reducer [`ComputationInstanceState`], keyed by its deterministic [`ComputationOccurrence::key`] inside the run's own store |
//! | `Attempt` | one `(occurrence, attempt ordinal)` row from the reducer's frozen `InvocationState.attempts` |
//! | `AgentSession` | not a separate frozen type; the [`RunRepository`] itself is the process-scoped session boundary |
//!
//! Occurrence keys are plan-path based and are identical for two runs of the
//! same workflow. Isolation therefore comes from each run owning a separate
//! [`DurabilityStore`] under a distinct [`RunIdentity`], and every query is
//! scoped by `run_id`; one run's journal or instances are never reachable from
//! another run's handle.
//!
//! # Truth and scope
//!
//! The canonical journal inside each run's [`DurabilityStore`] remains the
//! only workflow semantic truth. This repository holds the stores and returns
//! borrowed views; it does not copy events into a second log. Recorded replay
//! re-interprets the committed journal through
//! [`af_durability::recovery::full_replay`] and takes no handler, so replay
//! never re-invokes a component.
//!
//! Runs have three lifecycle states: `prepared` (sealed admission, no store),
//! `running` (a [`RunDriver`] owns the live store and can advance a bounded
//! number of reducer turns) and `terminal` (the same evidence the one-shot
//! path always built). A running run is not a second state machine: the
//! durable reducer state is the state, and every advance is the existing
//! proposal/commit/checkpoint sequence.
//!
//! This is an **in-process, non-durable** model. When the process exits the
//! stores are released. [`RunRepository::export_run_record`] writes a
//! controlled, read-only evidence record (journal event names and digests,
//! not a restorable store); cross-process checkpoint restore stays blocked and
//! is never claimed.
//!
//! [`ComputationInstanceState`]: af_reference_interpreter::ComputationInstanceState
//! [`ComputationOccurrence::key`]: af_reference_interpreter::ComputationOccurrence::key

use crate::budget::{BudgetLimits, BudgetObservation, PreDispatchRefusal};
use crate::compile::CompileWorld;
use crate::document::{OwnedSimulator, WorkflowDocument, admit_document};
use crate::durable_run::{
    DurableEffectEntry, DurableEffectRuntimeFactR31, DurableFactReceipt, DurableResourceEntry,
    DurableRunBinding, DurableRunError, DurableRunHistoryR31, DurableRunStore, DurableRunView,
    DurableStoreStatus, DurableTurnFactR31, HistoricalAccessBinding, HistoricalAccessGrant,
    RecoveredFact, issue_historical_access_grant_with_host, outbox_state_token, parse_r31_effect,
};
use crate::durable_takeover::{
    R32EffectFact, R32ExecutionGrant, R32ExecutionSeal, R32FactState, R32HostAuthority,
    R32HostExitReceipt, R32JobAuthority, R32OwnerFact, R32OwnerReleaseFact, R32TurnAuthorityFact,
};
use crate::error::CompositionError;
use crate::execute::{
    BoundOutput, CandidateTurnCommit, CommitBlockedReclaimEntry, CompletionReceipt, DeliveryRecord,
    EffectCommandContext, EffectDispatchPermit, EffectExecutionParticipant, EffectOccupancyPermit,
    InvocationHandler, InvocationImplementation, InvocationReply, InvocationRequest,
    MAX_DRIVER_STEPS, PendingEffectView, RecoveredEffectReply, RetainedWorkflow, RunDriver,
    RunReport, TurnCommitParticipant, WorkflowResult,
};
use crate::invocation::OwnerCompletionSource;
use crate::lower::LoweredWorkflow;
use af_durability::{
    DurabilityStore, JournalWriterFence, PlanPin, SemanticStateProjection, recovery::full_replay,
};
use af_reference_interpreter::{
    AttemptPhase, CommandPayload, ComputationOccurrence, EventPayload, InstanceKind,
    ReferenceProfile, TerminalOutcome, plan::ReferencePlanInput,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Scope token every exported record and view carries. Not a storage backend.
pub const RUN_STORE_SCOPE: &str = "in_process_store_model";
/// Format token of the controlled read-only evidence export.
pub const RUN_RECORD_FORMAT: &str = "agentflow.run-record.experimental";
/// Format version of the evidence export. Later versions are separately admitted.
pub const RUN_RECORD_FORMAT_VERSION: u64 = 1;
/// Maximum runs one repository holds at once. A bounded, fail-closed resource
/// limit, not a frozen runtime constant.
pub const MAX_RUNS_PER_REPOSITORY: usize = 128;

/// Attempt identity evidence rows: `(occurrence key, attempt)` → node id and
/// the resolved dispatch inputs, borrowed from the driver's observations.
type AttemptRowMap<'a> = BTreeMap<(String, u32), (&'a String, &'a BTreeMap<String, String>)>;

/// One process-scoped session holding workflow runs.
///
/// The repository is single-threaded by construction (`&mut self` to prepare,
/// start and advance). It owns no background task and performs no I/O itself.
pub struct RunRepository {
    world: CompileWorld,
    runs: BTreeMap<String, RunRecord>,
    sequence: u64,
    closed: bool,
    /// Shared injectable monotonic scheduling clock for newly started runs.
    clock: crate::invocation::MonotonicClock,
    /// Round29/31: when set, started runs commit every candidate turn
    /// atomically to a per-run durable store sandbox under `root` BEFORE
    /// publishing in-memory state. Opt-in; `None` keeps non-durable behavior.
    durable_root: Option<std::path::PathBuf>,
    /// Round31: explicit Session/Project historical access binding attached to
    /// newly started durable runs.
    historical_access: HistoricalAccessBinding,
    /// Round31: optional one-shot deterministic fault injection firing AFTER
    /// disk commit succeeded and BEFORE memory publication.
    next_post_disk_publish_fault: Option<String>,
    /// One-shot R32 genesis context consumed by the next typed-handler start.
    r32_pending: Option<R32RunContext>,
    /// Deterministic fault at the next actual Effect boundary.
    next_r32_effect_fault: Option<String>,
}

pub(crate) struct RunRecord {
    pub(crate) workflow_name: String,
    pub(crate) inputs: BTreeMap<String, String>,
    pub(crate) document: WorkflowDocument,
    pub(crate) lifecycle: RunLifecycle,
    /// Worker-side budget override supplied by a shared collaboration
    /// envelope. It may only tighten the document-declared limits and never
    /// changes the sealed admission digest.
    pub(crate) runtime_budget: Option<BudgetLimits>,
}

pub(crate) enum RunLifecycle {
    /// Graph validated and sealed by an execution admission; no store exists yet.
    /// Boxed so the enum stays small while the admission is held.
    Prepared(Box<PreparedRecord>),
    /// Store created; a driver can advance a bounded number of reducer turns.
    Running(Box<RunningRecord>),
    /// Store created, journal committed through the terminal workflow outcome.
    /// Boxed so the small enum is not padded to the store's size.
    Terminal(Box<TerminalRecord>),
    /// Round30: a durable open, binding, bootstrap-turn mirror, turn mirror
    /// or checkpoint mirror refused after the run started. The run keeps its
    /// identity, its accepted in-memory history, its driver (worker/effect
    /// ownership) and its durable handle; every further advance is refused
    /// until a fresh session re-derives authority from disk. This is the
    /// explicitly queryable CommitBlocked state — never a silent retry and
    /// never a lost run record.
    CommitBlocked(Box<CommitBlockedRecord>),
}

pub(crate) struct CommitBlockedRecord {
    pub(crate) snapshot: AdmissionSnapshot,
    pub(crate) driver: RunDriver<Box<dyn InvocationHandler>>,
    pub(crate) durable: Option<DurableRunStore>,
    /// R32 ownership retained for explicit manual recovery after reconstruction.
    pub(crate) r32: Option<R32RunContext>,
    /// Stable refusal code (`durable_*` or `disk_committed_memory_publish_failed`).
    pub(crate) reason_code: String,
    /// Refusal detail (backend diagnostic, continuity violation, or publish fault).
    pub(crate) reason_detail: String,
    /// True when the disk transaction ALREADY committed while memory publication
    /// failed (reconstruction-blocked state: never re-execute business logic).
    pub(crate) disk_ahead_of_memory: bool,
    /// Conservative resource-reclamation entries collected while CommitBlocked.
    pub(crate) reclaimed_effects: Vec<CommitBlockedReclaimEntry>,
}

/// Structured read-only diagnostic view of a `CommitBlocked` run, clearly
/// distinguishing committed memory state, disk-committed state, active leases,
/// unknown effects, and conservative cleanup outcomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitBlockedStatusView {
    /// Run identity.
    pub run_id: String,
    /// Stable refusal code.
    pub reason_code: String,
    /// Refusal detail.
    pub reason_detail: String,
    /// Turns published in memory.
    pub committed_turns_in_memory: u64,
    /// Turns durably committed on disk (when a durable handle is held).
    pub disk_committed_turns: u64,
    /// True when disk committed ahead of memory publication.
    pub disk_ahead_of_memory: bool,
    /// Currently active pending dispatches / leases still owned by the driver.
    pub active_pending_effects: usize,
    /// Dispatched effects whose receipt is unknown / uncommitted.
    pub unknown_effects: usize,
    /// Whether the driver or worker host still holds active leases/dispatches.
    pub has_active_leases: bool,
    /// Conservative reclamation entries performed so far.
    pub reclaimed_effects: Vec<CommitBlockedReclaimEntry>,
}

/// R32 per-run authority retained only after a verified initial/takeover
/// acquisition. No public caller can construct a Running record without it.
#[derive(Debug, Clone)]
pub(crate) struct R32RunContext {
    owner: R32OwnerFact,
    seal: R32ExecutionSeal,
    policy_digests: BTreeMap<String, String>,
    authority: R32HostAuthority,
    outer_access: HistoricalAccessBinding,
    profile_ceilings: BTreeMap<String, (String, String, u32, u32)>,
    shared_profile_ledger: Option<Arc<std::sync::Mutex<crate::adapter::ProfileBudgetLedger>>>,
}

/// Round31/32 pre-publication durable commit participant bridging `RunDriver`
/// directly to the durable store BEFORE memory publication.
struct DurableTurnParticipant<'a> {
    durable: &'a mut DurableRunStore,
    r32: Option<&'a R32RunContext>,
    post_disk_fault: Option<String>,
    effect_fault: Option<String>,
    last_durable_error: Option<DurableRunError>,
}

impl TurnCommitParticipant for DurableTurnParticipant<'_> {
    fn commit_candidate_turn(
        &mut self,
        candidate: &CandidateTurnCommit<'_>,
    ) -> Result<(), CompositionError> {
        let fact = DurableTurnFactR31::from_staged(
            candidate.committed_turn,
            candidate.candidate_store,
            candidate.checkpoint,
        )
        .map_err(|error| {
            self.last_durable_error = Some(error.clone());
            error.into_composition_error()
        })?;
        if let Some(context) = self.r32 {
            let state = self.durable.r32_state().map_err(|error| {
                self.last_durable_error = Some(error.clone());
                error.into_composition_error()
            })?;
            let current = state.current_owner().ok_or_else(|| {
                CompositionError::new("r32_owner_missing", "R32 turn has no current owner")
            })?;
            if state.current_owner_released()
                || current.owner_generation != context.owner.owner_generation
                || current.owner_id != context.owner.owner_id
            {
                return Err(CompositionError::new(
                    "r32_stale_execution_owner",
                    "candidate turn writer is not the current durable owner",
                ));
            }
            let base_state_version = self
                .durable
                .facts()
                .iter()
                .filter(|fact| fact.fact_kind == crate::durable_run::FACT_KIND_R31_TURN)
                .filter_map(|fact| crate::durable_run::parse_r31_turn(&fact.material).ok())
                .map(|turn| turn.state_version)
                .max()
                .unwrap_or(context.owner.base_state_version);
            let authority = R32TurnAuthorityFact {
                run_id: context.owner.run_id.clone(),
                turn_no: candidate.turn_no,
                epoch: candidate.epoch,
                owner_generation: context.owner.owner_generation,
                owner_id: context.owner.owner_id.clone(),
                base_state_version,
                turn_commit_digest_hex: fact.commit_digest_hex.clone(),
                turn_fact_digest_hex: crate::durable_run::fact_digest(
                    &fact.canonical_material().map_err(|error| {
                        self.last_durable_error = Some(error.clone());
                        error.into_composition_error()
                    })?,
                ),
                execution_closure_digest: context.seal.closure_digest.clone(),
                grant_id: context.owner.grant_id.clone(),
            };
            self.durable
                .record_r32_turn(&fact, &authority)
                .map_err(|error| {
                    self.last_durable_error = Some(error.clone());
                    error.into_composition_error()
                })?;
        } else {
            self.durable.record_r31_turn(&fact).map_err(|error| {
                self.last_durable_error = Some(error.clone());
                error.into_composition_error()
            })?;
        }
        Ok(())
    }

    fn effect_execution(&mut self) -> Option<&mut dyn EffectExecutionParticipant> {
        self.r32.is_some().then_some(self)
    }

    fn take_post_disk_publish_fault(&mut self) -> Option<CompositionError> {
        self.post_disk_fault
            .take()
            .map(|detail| CompositionError::new("disk_committed_memory_publish_failed", detail))
    }
}

impl DurableTurnParticipant<'_> {
    fn r32_context(&self) -> Result<&R32RunContext, CompositionError> {
        self.r32.ok_or_else(|| {
            CompositionError::new(
                "r32_effect_authority_missing",
                "R32 effect hook requires a verified R32 run context",
            )
        })
    }

    fn r32_current_state(&mut self) -> Result<R32FactState, CompositionError> {
        let (expected_generation, expected_owner) = {
            let context = self.r32_context()?.clone();
            (
                context.owner.owner_generation,
                context.owner.owner_id.clone(),
            )
        };
        let state = self.durable.r32_state().map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        let owner = state.current_owner().ok_or_else(|| {
            CompositionError::new("r32_owner_missing", "R32 effect has no current owner")
        })?;
        if state.current_owner_released()
            || owner.owner_generation != expected_generation
            || owner.owner_id != expected_owner
        {
            return Err(CompositionError::new(
                "r32_stale_execution_owner",
                "effect writer is not the current durable execution owner",
            ));
        }
        Ok(state)
    }

    fn validate_effect_request(
        context: &R32RunContext,
        effect: &R32EffectFact,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
    ) -> Result<(), CompositionError> {
        let expected_invocation = crate::adapter::invocation_key(&[
            &request.occurrence,
            &request.node_id,
            &request.attempt.to_string(),
        ]);
        let expected_policy = context
            .policy_digests
            .get(&request.node_id)
            .cloned()
            .unwrap_or_default();
        let mismatch = [
            (
                "occurrence/attempt/invocation",
                effect.occurrence == request.occurrence
                    && effect.attempt == request.attempt
                    && effect.invocation_id == expected_invocation,
            ),
            (
                "request_digest",
                effect.request_digest_hex == crate::adapter::request_digest(&request.inputs),
            ),
            (
                "adapter/implementation",
                effect.adapter_id == implementation.adapter_id
                    && effect.implementation_digest == implementation.implementation_digest,
            ),
            (
                "profile_digest",
                effect.profile_digest == implementation.profile_digest.clone().unwrap_or_default(),
            ),
            ("policy_digest", effect.policy_digest == expected_policy),
            (
                "command",
                effect.command_id_hex == command.command_id_hex
                    && effect.command_payload_digest_hex == command.command_payload_digest_hex,
            ),
            (
                "execution_closure",
                effect.execution_closure_digest == context.seal.closure_digest,
            ),
            (
                "execution_grant",
                effect.execution_grant_id == context.owner.grant_id,
            ),
            (
                "adapter_identity",
                !effect.adapter_id.is_empty()
                    && !effect.implementation_digest.is_empty()
                    && effect.adapter_id != "deterministic-simulator",
            ),
        ]
        .into_iter()
        .find_map(|(field, matches)| (!matches).then_some(field));
        if let Some(field) = mismatch {
            return Err(CompositionError::new(
                "r32_effect_binding_mismatch",
                format!(
                    "request/adapter/command/policy/closure binding differs from durable effect authority: {field}"
                ),
            ));
        }
        Ok(())
    }

    fn effect_by_digest(
        state: &R32FactState,
        phase: &str,
        digest: &str,
    ) -> Result<R32EffectFact, CompositionError> {
        state
            .effects
            .iter()
            .find(|effect| effect.phase == phase && effect.digest().ok().as_deref() == Some(digest))
            .cloned()
            .ok_or_else(|| {
                CompositionError::new(
                    "r32_effect_permit_rejected",
                    format!("no persisted {phase} fact matches the presented permit"),
                )
            })
    }
    fn shared_budget_binding(
        context: &R32RunContext,
        request: &InvocationRequest,
        effect: &R32EffectFact,
        occupancy_digest_hex: &str,
    ) -> Result<Option<crate::durable_budget::SharedBudgetBinding>, CompositionError> {
        if effect.profile_digest.is_empty() {
            return Ok(None);
        }
        let Some((profile_id, profile_version, model_cap, tool_cap)) =
            context.profile_ceilings.get(&effect.profile_digest)
        else {
            return Err(CompositionError::new(
                "shared_profile_budget_material_missing",
                format!(
                    "shared profile {} is bound to effect {} but budget ceiling material is missing",
                    effect.profile_digest, effect.invocation_id
                ),
            ));
        };
        let effect_role = if request.role == "agent" {
            "model"
        } else {
            "tool"
        };
        let ceiling = if effect_role == "model" {
            *model_cap
        } else {
            *tool_cap
        };
        Ok(Some(crate::durable_budget::SharedBudgetBinding {
            profile_digest: effect.profile_digest.clone(),
            profile_id: profile_id.clone(),
            profile_version: profile_version.clone(),
            effect_role: effect_role.to_owned(),
            ceiling,
            run_id: effect.run_id.clone(),
            occurrence: effect.occurrence.clone(),
            attempt: effect.attempt,
            occupancy_ordinal: effect.occupancy_ordinal,
            node_id: effect.invocation_id.clone(),
            component: effect.adapter_id.clone(),
            adapter_id: effect.adapter_id.clone(),
            implementation_digest: effect.implementation_digest.clone(),
            command_id_hex: effect.command_id_hex.clone(),
            command_payload_digest_hex: effect.command_payload_digest_hex.clone(),
            occupancy_digest_hex: occupancy_digest_hex.to_owned(),
        }))
    }

    fn sync_in_memory_profile_ledger(
        context: &R32RunContext,
        store: &crate::durable_budget::DurableSharedBudgetStore,
    ) {
        let Some(handle) = &context.shared_profile_ledger else {
            return;
        };
        let projected = store.state().to_profile_budget_ledger();
        if let Ok(mut live) = handle.lock() {
            for (k, v) in projected.model_calls {
                let row = live.model_calls.entry(k).or_insert(0);
                *row = (*row).max(v);
            }
            for (k, v) in projected.tool_executions {
                let row = live.tool_executions.entry(k).or_insert(0);
                *row = (*row).max(v);
            }
        }
    }
}

impl EffectExecutionParticipant for DurableTurnParticipant<'_> {
    fn before_effect_occupancy(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
    ) -> Result<EffectOccupancyPermit, CompositionError> {
        let mut context = self.r32_context()?.clone();
        if self.effect_fault.as_deref() == Some("missing_profile_material") {
            let profile_digest = implementation.profile_digest.clone().unwrap_or_default();
            context.profile_ceilings.remove(&profile_digest);
        }
        let state = self.r32_current_state()?;
        let occupancy_ordinal = state.next_occupancy_ordinal(&request.occurrence, request.attempt);
        let attempt_execution_generation = state
            .effects
            .iter()
            .filter(|effect| {
                effect.phase == "dispatch"
                    && effect.occurrence == request.occurrence
                    && effect.attempt == request.attempt
            })
            .map(|effect| effect.attempt_execution_generation)
            .max()
            .map_or(1, |generation| generation.saturating_add(1));
        let mut effect = R32EffectFact::from_request(
            "occupancy",
            &context.owner,
            context.owner.owner_generation,
            attempt_execution_generation,
            occupancy_ordinal,
            0,
            request,
            implementation,
            command.command_id_hex.clone(),
            command.command_payload_digest_hex.clone(),
            context
                .policy_digests
                .get(&request.node_id)
                .cloned()
                .unwrap_or_default(),
            context.seal.closure_digest.clone(),
        );
        "OCCUPIED".clone_into(&mut effect.outcome);
        "before_handler_submit".clone_into(&mut effect.detail);
        Self::validate_effect_request(&context, &effect, request, implementation, command)?;
        let digest = effect.digest().map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        if let Some(binding) = Self::shared_budget_binding(&context, request, &effect, &digest)? {
            let mut shared_budget = crate::durable_budget::DurableSharedBudgetStore::open(
                &context.authority,
                &context.outer_access.session_id,
                &context.outer_access.project_id,
            )?;
            if let Err(error) = shared_budget.reserve_before_execution(&binding) {
                Self::sync_in_memory_profile_ledger(&context, &shared_budget);
                return Err(error);
            }
        }
        self.durable.record_r32_effect(&effect).map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        Ok(EffectOccupancyPermit::new(
            request.occurrence.clone(),
            request.attempt,
            digest,
        ))
    }

    fn before_effect_dispatch(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
        occupancy_permit: &EffectOccupancyPermit,
    ) -> Result<EffectDispatchPermit, CompositionError> {
        let context = self.r32_context()?.clone();
        let state = self.r32_current_state()?;
        let occupancy = Self::effect_by_digest(&state, "occupancy", occupancy_permit.digest_hex())?;
        Self::validate_effect_request(&context, &occupancy, request, implementation, command)?;
        let delivery_id = state.next_delivery_id(
            &request.occurrence,
            request.attempt,
            occupancy.occupancy_ordinal,
        );
        let mut effect = R32EffectFact::from_request(
            "dispatch",
            &context.owner,
            occupancy.command_dispatch_generation,
            occupancy.attempt_execution_generation,
            occupancy.occupancy_ordinal,
            delivery_id,
            request,
            implementation,
            command.command_id_hex.clone(),
            command.command_payload_digest_hex.clone(),
            occupancy.policy_digest.clone(),
            context.seal.closure_digest.clone(),
        );
        effect.occupancy_digest_hex = occupancy.digest().map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        "DISPATCH_UNKNOWN".clone_into(&mut effect.outcome);
        "before_actual_adapter_or_worker_send".clone_into(&mut effect.detail);
        let digest = effect.digest().map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        let mut shared_budget_check = None;
        if let Some(binding) =
            Self::shared_budget_binding(&context, request, &effect, &effect.occupancy_digest_hex)?
        {
            let outer_key = crate::durable_budget::DurableSharedBudgetStore::outer_key(
                &context.outer_access.session_id,
                &context.outer_access.project_id,
            );
            let reservation_id = binding.reservation_id(&outer_key);
            let mut shared_budget = crate::durable_budget::DurableSharedBudgetStore::open(
                &context.authority,
                &context.outer_access.session_id,
                &context.outer_access.project_id,
            )?;
            shared_budget.mark_dispatched(&reservation_id, &digest, delivery_id)?;
            shared_budget_check = Some((
                context.authority.clone(),
                context.outer_access.session_id.clone(),
                context.outer_access.project_id.clone(),
                reservation_id,
            ));
        }
        self.durable.record_r32_effect(&effect).map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        let seal = crate::worker::WorkerExecutionAuthoritySeal {
            run_id: effect.run_id.clone(),
            epoch: effect.epoch,
            owner_generation: effect.owner_generation,
            command_dispatch_generation: effect.command_dispatch_generation,
            attempt_execution_generation: effect.attempt_execution_generation,
            command_id_hex: effect.command_id_hex.clone(),
            command_payload_digest_hex: effect.command_payload_digest_hex.clone(),
            execution_grant_id: effect.execution_grant_id.clone(),
            occupancy_digest_hex: effect.occupancy_digest_hex.clone(),
            dispatch_digest_hex: digest.clone(),
        };
        let parent = self
            .durable
            .root_path()
            .parent()
            .expect("per-run durable store has a parent root");
        let validator_store = DurableRunStore::open(parent, &self.durable.binding().clone())
            .map_err(|error| {
                self.last_durable_error.replace(error.clone());
                error.into_composition_error()
            })?;
        let validator = R32JobAuthority {
            store: std::sync::Mutex::new(validator_store),
            owner_generation: effect.owner_generation,
            owner_id: effect.owner_id.clone(),
            dispatch_digest_hex: digest.clone(),
            execution_closure_digest: effect.execution_closure_digest.clone(),
            shared_budget_check,
        };
        Ok(EffectDispatchPermit::new(
            occupancy_permit,
            digest,
            Some(seal),
            Some(Arc::new(validator)),
        ))
    }

    fn effect_send_refused(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
        dispatch: &EffectDispatchPermit,
        detail: &str,
    ) -> Result<(), CompositionError> {
        let context = self.r32_context()?.clone();
        let state = self.r32_current_state()?;
        let mut effect =
            Self::effect_by_digest(&state, "dispatch", dispatch.dispatch_digest_hex())?;
        Self::validate_effect_request(&context, &effect, request, implementation, command)?;
        "not_sent".clone_into(&mut effect.phase);
        dispatch
            .dispatch_digest_hex()
            .clone_into(&mut effect.dispatch_digest_hex);
        "NOT_SENT".clone_into(&mut effect.outcome);
        detail.clone_into(&mut effect.detail);
        self.durable.record_r32_effect(&effect).map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        if let Some(binding) =
            Self::shared_budget_binding(&context, request, &effect, &effect.occupancy_digest_hex)?
        {
            let outer_key = crate::durable_budget::DurableSharedBudgetStore::outer_key(
                &context.outer_access.session_id,
                &context.outer_access.project_id,
            );
            let reservation_id = binding.reservation_id(&outer_key);
            let mut shared_budget = crate::durable_budget::DurableSharedBudgetStore::open(
                &context.authority,
                &context.outer_access.session_id,
                &context.outer_access.project_id,
            )?;
            shared_budget.mark_not_sent(&reservation_id, detail)?;
            Self::sync_in_memory_profile_ledger(&context, &shared_budget);
        }
        Ok(())
    }

    fn release_effect_occupancy(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
        occupancy: &EffectOccupancyPermit,
        detail: &str,
    ) -> Result<(), CompositionError> {
        let context = self.r32_context()?.clone();
        let state = self.r32_current_state()?;
        let mut effect = Self::effect_by_digest(&state, "occupancy", occupancy.digest_hex())?;
        Self::validate_effect_request(&context, &effect, request, implementation, command)?;
        let occupancy_digest = effect.digest().map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        "release".clone_into(&mut effect.phase);
        effect.occupancy_digest_hex = occupancy_digest;
        "RELEASED".clone_into(&mut effect.outcome);
        detail.clone_into(&mut effect.detail);
        self.durable.record_r32_effect(&effect).map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        if let Some(binding) =
            Self::shared_budget_binding(&context, request, &effect, &effect.occupancy_digest_hex)?
        {
            let outer_key = crate::durable_budget::DurableSharedBudgetStore::outer_key(
                &context.outer_access.session_id,
                &context.outer_access.project_id,
            );
            let reservation_id = binding.reservation_id(&outer_key);
            let mut shared_budget = crate::durable_budget::DurableSharedBudgetStore::open(
                &context.authority,
                &context.outer_access.session_id,
                &context.outer_access.project_id,
            )?;
            shared_budget.mark_not_sent(&reservation_id, detail)?;
            Self::sync_in_memory_profile_ledger(&context, &shared_budget);
        }
        Ok(())
    }

    fn after_effect_completion(
        &mut self,
        request: &InvocationRequest,
        implementation: &InvocationImplementation,
        command: &EffectCommandContext,
        dispatch: &EffectDispatchPermit,
        reply: &InvocationReply,
        completion_source: &str,
    ) -> Result<(), CompositionError> {
        let context = self.r32_context()?.clone();
        let state = self.r32_current_state()?;
        let mut effect =
            Self::effect_by_digest(&state, "dispatch", dispatch.dispatch_digest_hex())?;
        Self::validate_effect_request(&context, &effect, request, implementation, command)?;
        "receipt".clone_into(&mut effect.phase);
        dispatch
            .dispatch_digest_hex()
            .clone_into(&mut effect.dispatch_digest_hex);
        "actual_completion_before_reducer_commit".clone_into(&mut effect.detail);
        effect.bind_reply(reply, completion_source);
        let receipt_digest = effect.digest().map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        self.durable.record_r32_effect(&effect).map_err(|error| {
            self.last_durable_error.replace(error.clone());
            error.into_composition_error()
        })?;
        if let Some(binding) =
            Self::shared_budget_binding(&context, request, &effect, &effect.occupancy_digest_hex)?
        {
            let outer_key = crate::durable_budget::DurableSharedBudgetStore::outer_key(
                &context.outer_access.session_id,
                &context.outer_access.project_id,
            );
            let reservation_id = binding.reservation_id(&outer_key);
            let mut shared_budget = crate::durable_budget::DurableSharedBudgetStore::open(
                &context.authority,
                &context.outer_access.session_id,
                &context.outer_access.project_id,
            )?;
            shared_budget.settle(
                &reservation_id,
                &receipt_digest,
                &effect.outcome,
                completion_source,
            )?;
            Self::sync_in_memory_profile_ledger(&context, &shared_budget);
        }
        Ok(())
    }

    fn take_post_dispatch_fault(&mut self) -> Option<CompositionError> {
        (self.effect_fault.as_deref() == Some("after_dispatch")).then(|| {
            self.effect_fault.take();
            CompositionError::new(
                "r32_injected_after_dispatch",
                "deterministic fault after durable Dispatch before business send",
            )
        })
    }

    fn take_post_receipt_fault(&mut self) -> Option<CompositionError> {
        (self.effect_fault.as_deref() == Some("after_receipt")).then(|| {
            self.effect_fault.take();
            CompositionError::new(
                "r32_injected_after_receipt",
                "deterministic fault after durable Receipt before reducer commit",
            )
        })
    }
}

pub(crate) struct PreparedRecord {
    pub(crate) admission: crate::ExecutionAdmission,
}

pub(crate) struct RunningRecord {
    pub(crate) snapshot: AdmissionSnapshot,
    pub(crate) driver: RunDriver<Box<dyn InvocationHandler>>,
    /// Round29 durable fact store when the repository enabled durable
    /// persistence. `None` keeps the historical in-process-only behavior.
    pub(crate) durable: Option<DurableRunStore>,
    /// Present only after a verified R32 initial/takeover acquisition.
    pub(crate) r32: Option<R32RunContext>,
}

pub(crate) struct TerminalRecord {
    pub(crate) snapshot: AdmissionSnapshot,
    pub(crate) report: RunReport,
    pub(crate) store: DurabilityStore,
    #[allow(dead_code)] // fencing identity retained for the lifetime of the run
    pub(crate) fence: JournalWriterFence,
    #[allow(dead_code)] // plan pin used to validate checkpoints inside the execution path
    pub(crate) pin: PlanPin,
    /// Round29 durable fact store carried out of the running state.
    pub(crate) durable: Option<DurableRunStore>,
    /// Round30: a checkpoint-mirror refusal at finalize is explicit,
    /// queryable evidence (`code`, `detail`) — never silent and never a
    /// rewritten success.
    pub(crate) durable_block: Option<(String, String)>,
}

/// The admission identities captured when a run was prepared. These are
/// identity strings, not a frozen plan wire ABI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionSnapshot {
    /// PlanCore digest hex from the sealed compile.
    pub plan_digest_hex: String,
    /// Semantic IR digest hex.
    pub ir_digest_hex: String,
    /// LockGraph digest hex.
    pub lock_graph_digest_hex: String,
    /// Reducer closure revision fixed at admission.
    pub reducer_revision: String,
    /// Plan semantics version fixed at admission.
    pub semantics_version: String,
    /// Attempt budget pinned with the profile.
    pub max_task_attempts: u32,
    /// IR component-contract pins.
    pub component_contract_pins: Vec<String>,
    /// Process-local resolution snapshot token.
    pub resolution_snapshot: String,
    /// Experimental immutable per-node invocation policy seal.
    pub invocation_policy_digest: String,
}

/// Handle returned by prepare/start. It is not a new identity: `run_id` is the
/// same string the durability store uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunHandle {
    /// The run identity shared with the durability [`af_durability::RunIdentity`].
    pub run_id: String,
    /// Workflow name this run is bound to.
    pub workflow: String,
    /// `prepared`, `running` or `terminal`.
    pub status: &'static str,
}

/// One row of the run list / history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSummary {
    /// Run identity.
    pub run_id: String,
    /// Bound workflow name.
    pub workflow: String,
    /// `prepared`, `running` or `terminal`.
    pub status: &'static str,
    /// Terminal workflow outcome token when the run reached one.
    pub terminal: Option<String>,
    /// Committed turns including bootstrap, once started.
    pub turns: Option<u64>,
    /// Handler completions, once started.
    pub handler_calls: Option<usize>,
    /// Sealed PlanCore digest.
    pub plan_digest_hex: String,
}

/// Result of one bounded advance over a running run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvanceView {
    /// Run identity.
    pub run_id: String,
    /// `running` or `terminal` after the advance.
    pub status: &'static str,
    /// Reducer turns committed by this call.
    pub turns_driven: u64,
    /// Terminal outcome reached during this call, when the run finalized.
    pub terminal: Option<String>,
    /// The declared turn budget stopped further progress.
    pub turn_cap_reached: bool,
    /// Exact Skill instance paths whose max_turns cap stopped the next turn.
    pub skill_turn_caps: Vec<String>,
    /// Aggregate per-Skill committed turn usage keyed by exact instance path.
    pub skill_turn_usage: BTreeMap<String, usize>,
    /// Per-Occurrence committed turn usage; the max_turns enforcement domain.
    pub skill_occurrence_turn_usage: BTreeMap<String, usize>,
    /// Refusals decided during this call.
    pub refusals: Vec<PreDispatchRefusal>,
}

/// Live budget counts and the pinned envelope for one started run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetView {
    /// Counts derived from committed reducer state.
    pub observation: BudgetObservation,
    /// Refusal ledger entries decided so far.
    pub refusals: Vec<PreDispatchRefusal>,
}

/// One committed occurrence in an iterate turn projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OccurrenceTurnRow {
    /// Occurrence key, including the path.
    pub occurrence: String,
    /// Parent occurrence key.
    pub parent: Option<String>,
    /// Opcode token.
    pub opcode: &'static str,
    /// Lifecycle token.
    pub lifecycle: &'static str,
    /// Latched terminal outcome, if any.
    pub outcome: Option<&'static str>,
    /// Cooperative cancel was requested.
    pub cancel_requested: bool,
    /// Active iteration indexes. Empty unless this occurrence is ITERATE.
    pub active: Vec<u64>,
    /// Next foreach index. None unless this occurrence is ITERATE.
    pub next_index: Option<u64>,
    /// Indexes already retired once.
    pub retired: Vec<u64>,
    /// Foreach source snapshot, if materialized.
    pub source_snapshot: Option<String>,
    /// Carry and other values bound on this occurrence.
    pub carry: Vec<String>,
    /// Recorded while guard decisions.
    pub guard_history: Vec<String>,
    /// First latched body failure.
    pub failure_latched: Option<&'static str>,
}

/// Committed iterate cursor, commands and consumed facts for one turn boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IterateTurnTrace {
    /// Workflow outcome, if the root has closed.
    pub workflow_outcome: Option<String>,
    /// Outbox command names and slots. Not a second command log.
    pub commands: Vec<String>,
    /// Accepted journal keys, in canonical order.
    pub consumed_facts: Vec<String>,
    /// Every occurrence, parent path included.
    pub instances: Vec<OccurrenceTurnRow>,
}

/// One actually entered loop iteration. The full loop occurrence keeps sibling
/// and nested `iter.N` paths distinct; the index distinguishes repeated rounds.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct IterationEntry {
    /// Full reducer occurrence of the owning ITERATE instance.
    pub loop_occurrence: String,
    /// Zero-based iteration index recorded by that occurrence.
    pub iteration: u64,
}

/// Experimental exact iteration observation over existing reducer facts.
/// The entry identity is the same `(full loop occurrence, iteration index)`
/// unit the pre-dispatch loop budget now enforces; this projection is still
/// read-only evidence and never refuses a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IterationAccounting {
    /// Stable metric token.
    pub metric: &'static str,
    /// Honest enforcement boundary.
    pub mode: &'static str,
    /// Every entered `(loop occurrence, iteration)` exactly once.
    pub entries: Vec<IterationEntry>,
    /// WHILE guard evaluations, including a final false evaluation.
    pub guard_evaluations: usize,
    /// Terminal INVOKE occurrences, separate from loop entries.
    pub terminal_leaf_invocations: usize,
    /// Retired iterations whose direct body occurrence succeeded.
    pub successful_retirements: usize,
}

impl IterationAccounting {
    /// Projects committed ITERATE state with the same exact entry identity as
    /// the loop budget and the terminal budget observation.
    pub fn from_trace(trace: &IterateTurnTrace) -> Result<Self, CompositionError> {
        let mut entries = BTreeSet::new();
        let mut seen_guards = BTreeSet::new();
        let mut guard_evaluations = 0usize;
        let mut successful_retirements = 0usize;
        for row in trace.instances.iter().filter(|row| row.opcode == "iterate") {
            if row.source_snapshot.is_some() {
                let next = row.next_index.ok_or_else(|| {
                    CompositionError::new(
                        "iteration_observation_rejected",
                        "a materialized foreach has no next index",
                    )
                })?;
                for iteration in 0..next {
                    entries.insert(IterationEntry {
                        loop_occurrence: row.occurrence.clone(),
                        iteration,
                    });
                }
            } else {
                for fact in &row.guard_history {
                    let (raw_index, raw_proceed) = fact.split_once(':').ok_or_else(|| {
                        CompositionError::new(
                            "iteration_observation_rejected",
                            format!("malformed guard fact {fact:?}"),
                        )
                    })?;
                    let iteration = raw_index.parse::<u64>().map_err(|_| {
                        CompositionError::new(
                            "iteration_observation_rejected",
                            format!("malformed guard index {raw_index:?}"),
                        )
                    })?;
                    let proceed = match raw_proceed {
                        "true" => true,
                        "false" => false,
                        _ => {
                            return Err(CompositionError::new(
                                "iteration_observation_rejected",
                                format!("malformed guard decision {raw_proceed:?}"),
                            ));
                        }
                    };
                    let identity = (row.occurrence.clone(), iteration);
                    if !seen_guards.insert(identity.clone()) {
                        return Err(CompositionError::new(
                            "iteration_observation_rejected",
                            "one loop occurrence evaluated the same index twice",
                        ));
                    }
                    guard_evaluations += 1;
                    if proceed {
                        entries.insert(IterationEntry {
                            loop_occurrence: identity.0,
                            iteration,
                        });
                    }
                }
            }
            for retired in &row.retired {
                let segment = format!("iter.{retired}");
                let succeeded = trace.instances.iter().any(|candidate| {
                    candidate.parent.as_deref() == Some(row.occurrence.as_str())
                        && candidate.outcome == Some("succeeded")
                        && candidate
                            .occurrence
                            .rsplit(['/', ':'])
                            .next()
                            .is_some_and(|tail| tail == segment)
                });
                successful_retirements += usize::from(succeeded);
            }
        }
        let terminal_leaf_invocations = trace
            .instances
            .iter()
            .filter(|row| row.opcode == "invoke" && row.lifecycle == "terminal")
            .count();
        Ok(Self {
            metric: "entered_loop_iterations",
            mode: "POST_HOC_OBSERVATION",
            entries: entries.into_iter().collect(),
            guard_evaluations,
            terminal_leaf_invocations,
            successful_retirements,
        })
    }

    /// Number of distinct full-occurrence iteration entries.
    #[must_use]
    pub fn entered(&self) -> usize {
        self.entries.len()
    }
}

/// One reducer instance (runtime occurrence) inside a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceView {
    /// Deterministic occurrence key (`op<id>:<path>`).
    pub occurrence: String,
    /// Frozen opcode the instance implements.
    pub opcode: &'static str,
    /// `active`, `completing`, or `terminal`.
    pub lifecycle: &'static str,
    /// Latched forward outcome token, if any.
    pub outcome: Option<&'static str>,
    /// Parent occurrence key, if the instance has a control-tree parent.
    pub parent: Option<String>,
    /// Journal seq at which the occurrence was created.
    pub created_seq: u64,
    /// Cooperative cancellation was requested for this occurrence.
    pub cancel_requested: bool,
}

/// One scheduled attempt of an INVOKE occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptView {
    /// Owning occurrence key.
    pub occurrence: String,
    /// Attempt ordinal, contiguous from 1.
    pub attempt: u32,
    /// Frozen attempt-phase token.
    pub phase: &'static str,
}

/// One journal event projected for pagination. The repository does not keep a
/// copy: this is a borrowed view of the canonical journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEventView {
    /// Acceptance-assigned event identity.
    pub event_id: String,
    /// Logical dedupe identity.
    pub event_key: String,
    /// Per-run canonical order, contiguous from 1.
    pub seq: u64,
    /// Frozen journal event family name (the 22-name closure).
    pub event_type: &'static str,
    /// Execution epoch recorded on the envelope.
    pub epoch: u64,
    /// Event source.
    pub source: String,
    /// Event target.
    pub target: String,
}

/// One `SelectCaseChosen` fact joined to the authoring node that lowered to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchChoice {
    /// Authoring node id.
    pub node_id: String,
    /// Case ordinal the reducer chose.
    pub ordinal: u32,
    /// Child of that case, when the node still declares it.
    pub child: Option<String>,
    /// Occurrence key from the journal event.
    pub occurrence: String,
}

/// One loop item or local value still bound on the loop occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopCarry {
    /// Loop node id.
    pub node_id: String,
    /// `item` or `local`.
    pub port: String,
    /// String rendering of a string, int64, or bool binding. Other kinds are omitted.
    pub value: String,
    /// Occurrence that owns the binding.
    pub occurrence: String,
}

/// Control facts already committed for one run. Not a second journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlFacts {
    /// Chosen branch cases.
    pub branches: Vec<BranchChoice>,
    /// Bound loop item and local values.
    pub carries: Vec<LoopCarry>,
}

/// A cursor over one run's journal. `after_seq` is the last seq already read
/// (0 to start); `max_items` is the page size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalCursor {
    /// Last seq the caller has consumed.
    pub after_seq: u64,
    /// Maximum events returned in one page. Must be non-zero.
    pub max_items: usize,
}

/// One journal page plus the cursor to continue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalPage {
    /// Run this page belongs to.
    pub run_id: String,
    /// Events in canonical seq order.
    pub events: Vec<JournalEventView>,
    /// Cursor for the next page, or `None` at the journal head.
    pub next_cursor: Option<JournalCursor>,
    /// Whether more events remain after this page.
    pub has_more: bool,
    /// Current journal head seq.
    pub head_seq: u64,
}

/// One failed handler attempt observed in the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedAttemptView {
    /// Composition node id.
    pub node_id: String,
    /// Component name.
    pub component: String,
    /// `agent` or `tool`.
    pub role: String,
    /// Attempt ordinal.
    pub attempt: u32,
    /// Pinned failure identity when the simulator reported one.
    pub failure: Option<String>,
}

/// Error and failure observations for one run. A successful run has empty rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunErrorView {
    /// Terminal workflow outcome token.
    pub terminal: Option<String>,
    /// Failed handler attempts in call order.
    pub failed_attempts: Vec<FailedAttemptView>,
    /// Full-replay divergence recorded at execution, if any.
    pub recovery_error: Option<String>,
    /// Occurrences latched to a failed outcome with their failure type.
    pub instance_failures: Vec<(String, String)>,
}

/// Cancellation observations for one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelView {
    /// The committed state records a cooperative cancel request.
    pub cancel_requested: bool,
    /// The run terminated as `cancelled`.
    pub terminal_cancelled: bool,
    /// A `RunCancelRequested` envelope is present in the canonical journal.
    pub cancel_event_in_journal: bool,
}

/// Result of re-interpreting the recorded journal. No handler is involved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedReplay {
    /// Run identity.
    pub run_id: String,
    /// Always `recorded_journal`: the source is the committed journal.
    pub source: &'static str,
    /// Always zero: replay has no handler entry point.
    pub handler_calls: usize,
    /// Projection digest of the live committed state.
    pub live_projection_hex: String,
    /// Projection digest rebuilt from the journal.
    pub replay_projection_hex: String,
    /// Live and replayed projections are identical.
    pub matches: bool,
    /// Why replay did not match, when it did not.
    pub error: Option<String>,
    /// Canonical seqs accepted beyond the processed pointer at commit time.
    pub unprocessed: Vec<u64>,
}

pub(crate) type SkillUsageView = (
    BTreeMap<String, usize>,
    BTreeMap<String, usize>,
    Vec<String>,
);

impl RunRepository {
    /// Opens an empty repository over an already-loaded compile world.
    #[must_use]
    pub fn new(world: CompileWorld) -> Self {
        Self {
            world,
            runs: BTreeMap::new(),
            sequence: 0,
            closed: false,
            clock: crate::invocation::MonotonicClock::system(),
            durable_root: None,
            historical_access: HistoricalAccessBinding {
                session_id: "default-session".to_owned(),
                project_id: "default-project".to_owned(),
                scope: "session_owner_readonly".to_owned(),
            },
            next_post_disk_publish_fault: None,
            r32_pending: None,
            next_r32_effect_fault: None,
        }
    }

    /// Sets the Session/Project historical access context recorded in newly
    /// started Round31 durable runs.
    pub fn set_historical_access_context(
        &mut self,
        session_id: impl Into<String>,
        project_id: impl Into<String>,
    ) {
        self.historical_access = HistoricalAccessBinding {
            session_id: session_id.into(),
            project_id: project_id.into(),
            scope: "session_owner_readonly".to_owned(),
        };
    }

    /// Returns the current historical access context bound to new durable runs.
    #[must_use]
    pub fn historical_access_context(&self) -> &HistoricalAccessBinding {
        &self.historical_access
    }

    /// Deterministic one-shot fault injection: after the next durable turn
    /// commits atomically to disk, fail BEFORE memory publication so the run
    /// enters reconstruction-blocked `CommitBlocked` (`disk_ahead_of_memory = true`).
    pub fn arm_post_disk_publish_fault(&mut self, detail: impl Into<String>) {
        self.next_post_disk_publish_fault = Some(detail.into());
    }

    /// Arms one deterministic R32 Effect boundary fault: `after_dispatch`,
    /// `after_receipt`, or `missing_profile_material`. The latter removes only
    /// the presented Profile's ceiling from the next occupancy snapshot and
    /// must fail before handler submission or business execution.
    pub fn arm_r32_effect_fault(&mut self, phase: &str) -> Result<(), CompositionError> {
        if !matches!(
            phase,
            "after_dispatch" | "after_receipt" | "missing_profile_material"
        ) {
            return Err(CompositionError::new(
                "r32_effect_fault_rejected",
                format!("unsupported Effect fault phase {phase:?}"),
            ));
        }
        self.next_r32_effect_fault = Some(phase.to_owned());
        Ok(())
    }

    /// Issues an explicit read-only [`HistoricalAccessGrant`] for a durable
    /// run owned by this repository (for authorized fresh-process semantic
    /// replay under `AF-R31-DURABLE-GRANT-001`).
    pub fn issue_historical_grant(
        &self,
        run_id: &str,
    ) -> Result<HistoricalAccessGrant, CompositionError> {
        self.ensure_open()?;
        let durable = self.durable_of(run_id)?;
        let history = durable.history_r31().ok_or_else(|| {
            CompositionError::new(
                "durable_history_missing",
                format!("run {run_id} does not carry an r31.run_history fact"),
            )
        })?;
        let root = self.durable_root.as_ref().ok_or_else(|| {
            CompositionError::new("durable_not_enabled", "no durable parent root")
        })?;
        let authority = R32HostAuthority::open_for_run_root(root)?;
        Ok(issue_historical_access_grant_with_host(
            &authority,
            run_id,
            &history.access,
            &durable.binding_digest_hex(),
        ))
    }

    /// Enables Round29 durable persistence for runs started after this call.
    /// Every committed turn is mirrored into a per-run store sandbox under
    /// `root` through the already-admitted local durable prototype. This
    /// never touches already-running runs and never claims cross-process
    /// execution restore.
    pub fn enable_durable_store(&mut self, root: &std::path::Path) {
        self.durable_root = Some(root.to_path_buf());
    }

    /// Whether durable persistence is enabled, and its sandbox root.
    #[must_use]
    pub fn durable_root(&self) -> Option<&std::path::Path> {
        self.durable_root.as_deref()
    }

    /// Sets the clock inherited by subsequently started runs. Existing drivers
    /// keep their original scheduling clock and committed replay is unaffected.
    pub fn set_clock(&mut self, clock: crate::invocation::MonotonicClock) {
        self.clock = clock;
    }

    /// The clock inherited by subsequently started runs. The managed effect
    /// host and its handlers share this instance so queue phases and run
    /// deadlines observe one comparable time source.
    #[must_use]
    pub fn clock(&self) -> crate::invocation::MonotonicClock {
        self.clock.clone()
    }

    /// Loads the compile world and opens an empty repository.
    ///
    /// # Errors
    /// [`CompositionError`] when the compile world cannot be loaded.
    pub fn load() -> Result<Self, CompositionError> {
        Ok(Self::new(CompileWorld::load()?))
    }

    /// Number of runs currently held (prepared, running and terminal).
    #[must_use]
    pub fn len(&self) -> usize {
        self.runs.len()
    }

    /// Whether the repository holds no runs.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    /// Whether [`RunRepository::shutdown`] released the repository.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Conservatively reclaims active worker dispatches/leases across all
    /// running and `CommitBlocked` runs before closing the repository. Never
    /// drops active worker ownership silently via a bare `self.runs.clear()`.
    /// Any run still holding uncollected active worker ownership stays
    /// traceable in `self.runs` in `CommitBlocked` until reclaimed; runs with
    /// no active leases are released.
    pub fn shutdown(&mut self) {
        let mut retained_active = BTreeMap::new();
        let all_runs = std::mem::take(&mut self.runs);
        for (run_id, mut record) in all_runs {
            match &mut record.lifecycle {
                RunLifecycle::Running(running) => {
                    let _ = running.driver.reclaim_pending_dispatches_conservatively();
                    if running.driver.has_active_deferred_dispatches() {
                        let RunLifecycle::Running(running_box) = record.lifecycle else {
                            unreachable!("lifecycle checked above");
                        };
                        let RunningRecord {
                            snapshot,
                            driver,
                            durable,
                            r32,
                        } = *running_box;
                        record.lifecycle =
                            RunLifecycle::CommitBlocked(Box::new(CommitBlockedRecord {
                                snapshot,
                                driver,
                                durable,
                                reason_code: "shutdown_active_leases_retained".to_owned(),
                                reason_detail: "repository shutdown retained active worker lease ownership until reclaimed".to_owned(),
                                disk_ahead_of_memory: false,
                                reclaimed_effects: Vec::new(),
                                r32,
                            }));
                        retained_active.insert(run_id, record);
                    }
                }
                RunLifecycle::CommitBlocked(blocked) => {
                    let reclaimed = blocked.driver.reclaim_pending_dispatches_conservatively();
                    blocked.reclaimed_effects.extend(reclaimed);
                    if blocked.driver.has_active_deferred_dispatches() {
                        retained_active.insert(run_id, record);
                    }
                }
                RunLifecycle::Prepared(_) | RunLifecycle::Terminal(_) => {}
            }
        }
        self.runs = retained_active;
        self.closed = true;
    }

    /// Closes one R32 execution owner after conservative result collection.
    /// Only the named Run's dispatches/leases are reclaimed. The process-global
    /// Worker facility and this repository remain available to every other Run;
    /// full facility shutdown belongs to [`crate::SessionManager::shutdown`].
    /// No durable release is written while the named Run still owns live work.
    pub fn close_execution_owner(
        &mut self,
        run_id: &str,
    ) -> Result<serde_json::Value, CompositionError> {
        let Some(mut record) = self.runs.remove(run_id) else {
            return Err(unknown_run(run_id));
        };
        let result = (|| {
            let mut active_driver_after_reclaim = false;
            match &mut record.lifecycle {
                RunLifecycle::Running(running) => {
                    for _ in 0..32 {
                        let _ = running.driver.reclaim_pending_dispatches_conservatively();
                        if !running.driver.has_active_deferred_dispatches() {
                            break;
                        }
                        std::thread::yield_now();
                    }
                    active_driver_after_reclaim = running.driver.has_active_deferred_dispatches();
                }
                RunLifecycle::CommitBlocked(blocked) => {
                    for _ in 0..32 {
                        let reclaimed = blocked.driver.reclaim_pending_dispatches_conservatively();
                        blocked.reclaimed_effects.extend(reclaimed);
                        if !blocked.driver.has_active_deferred_dispatches() {
                            break;
                        }
                        std::thread::yield_now();
                    }
                    active_driver_after_reclaim = blocked.driver.has_active_deferred_dispatches();
                }
                RunLifecycle::Terminal(_) => {}
                RunLifecycle::Prepared(_) => {
                    return Err(CompositionError::new(
                        "r32_owner_missing",
                        "a prepared run has no R32 execution owner to close",
                    ));
                }
            }
            let facility_view = if let Some(facility) = crate::ExecutionFacility::global_checked()?
            {
                let drain_deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
                loop {
                    match &mut record.lifecycle {
                        RunLifecycle::Running(running) => {
                            let _ = running.driver.reclaim_pending_dispatches_conservatively();
                        }
                        RunLifecycle::CommitBlocked(blocked) => {
                            let reclaimed =
                                blocked.driver.reclaim_pending_dispatches_conservatively();
                            blocked.reclaimed_effects.extend(reclaimed);
                        }
                        _ => {}
                    }
                    let driver_active = match &record.lifecycle {
                        RunLifecycle::Running(running) => {
                            running.driver.has_active_deferred_dispatches()
                        }
                        RunLifecycle::CommitBlocked(blocked) => {
                            blocked.driver.has_active_deferred_dispatches()
                        }
                        RunLifecycle::Prepared(_) | RunLifecycle::Terminal(_) => false,
                    };
                    if !driver_active && !facility.has_live_work_for_checked(run_id)? {
                        break;
                    }
                    if std::time::Instant::now() >= drain_deadline {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                let active_driver = match &record.lifecycle {
                    RunLifecycle::Running(running) => {
                        running.driver.has_active_deferred_dispatches()
                    }
                    RunLifecycle::CommitBlocked(blocked) => {
                        blocked.driver.has_active_deferred_dispatches()
                    }
                    RunLifecycle::Prepared(_) | RunLifecycle::Terminal(_) => false,
                };
                let run_live_work = facility.has_live_work_for_checked(run_id)?;
                if active_driver || run_live_work {
                    let view = facility.view();
                    return Err(CompositionError::new(
                        "r32_owner_close_active_worker",
                        serde_json::json!({
                            "run_id": run_id,
                            "run_live_work": run_live_work,
                            "active_driver": active_driver,
                            "queued_leases": view.queued_leases,
                            "executing_leases": view.executing_leases,
                            "completed_undrained": view.completed_undrained,
                            "unsettled_jobs": view.unsettled_jobs,
                        })
                        .to_string(),
                    ));
                }
                let view = facility.view();
                Some(serde_json::json!({
                    "scope": "process_global_observation_only",
                    "global_close_requested": false,
                    "fully_shutdown": facility.is_fully_shutdown(),
                    "run_live_work": false,
                    "queued_leases": view.queued_leases,
                    "executing_leases": view.executing_leases,
                    "completed_undrained": view.completed_undrained,
                    "unsettled_jobs": view.unsettled_jobs,
                    "exited_workers": view.exited_workers,
                    "detached_workers": view.detached_workers,
                }))
            } else {
                if active_driver_after_reclaim {
                    return Err(CompositionError::new(
                        "r32_owner_close_active_driver",
                        "driver still owns deferred work without a Worker facility to prove resource disposal",
                    ));
                }
                None
            };
            let durable = Self::durable_mut(&mut record)?;
            let mut state = durable.r32_state().map_err(|error| {
                CompositionError::new("r32_owner_facts_invalid", error.detail().to_owned())
            })?;
            if state.current_owner_released() {
                return Ok(crate::durable_takeover::recovery_view_json(&state));
            }
            let owner = state.current_owner().cloned().ok_or_else(|| {
                CompositionError::new("r32_owner_missing", "no R32 owner to release")
            })?;
            let occupancies = state
                .effects
                .iter()
                .filter(|occupancy| {
                    occupancy.phase == "occupancy"
                        && !state.effects.iter().any(|effect| {
                            effect.phase == "dispatch"
                                && effect.occupancy_ordinal == occupancy.occupancy_ordinal
                                && effect.occurrence == occupancy.occurrence
                                && effect.attempt == occupancy.attempt
                        })
                        && !state.effects.iter().any(|effect| {
                            effect.phase == "release"
                                && effect.occupancy_ordinal == occupancy.occupancy_ordinal
                                && effect.occurrence == occupancy.occurrence
                                && effect.attempt == occupancy.attempt
                        })
                })
                .cloned()
                .collect::<Vec<_>>();
            let mut released_unsent = 0usize;
            for occupancy in occupancies {
                let occupancy_digest = occupancy.digest().map_err(|error| {
                    CompositionError::new("r32_owner_facts_invalid", error.detail().to_owned())
                })?;
                let mut release = occupancy;
                "release".clone_into(&mut release.phase);
                release.occupancy_digest_hex = occupancy_digest;
                "RELEASED".clone_into(&mut release.outcome);
                "controlled_owner_close_unsent".clone_into(&mut release.detail);
                durable.record_r32_effect(&release).map_err(|error| {
                    CompositionError::new("r32_owner_release_failed", error.detail().to_owned())
                })?;
                released_unsent += 1;
            }
            state = durable.r32_state().map_err(|error| {
                CompositionError::new("r32_owner_facts_invalid", error.detail().to_owned())
            })?;
            let release = R32OwnerReleaseFact {
                run_id: owner.run_id.clone(),
                epoch: owner.epoch,
                owner_generation: owner.owner_generation,
                owner_id: owner.owner_id.clone(),
                execution_closure_digest: owner.execution_closure_digest.clone(),
                active_workers: 0,
                active_dispatches: 0,
                unknown_effects: state.unknown_effects().len(),
                released_unsent_occupancies: released_unsent,
                close_mode: "controlled_run_close".to_owned(),
            };
            durable.record_r32_release(&release).map_err(|error| {
                CompositionError::new("r32_owner_release_failed", error.detail().to_owned())
            })?;
            let mut view = crate::durable_takeover::recovery_view_json(
                &durable.r32_state().map_err(|error| {
                    CompositionError::new("r32_owner_facts_invalid", error.detail().to_owned())
                })?,
            );
            view["worker_facility"] = serde_json::json!(facility_view);
            view["repository_closed"] = serde_json::json!(self.closed);
            view["close_scope"] = serde_json::json!("single_run");
            Ok(view)
        })();
        self.runs.insert(run_id.to_owned(), record);
        result
    }

    /// Whether this live Run has a complete R32 execution identity in this
    /// Repository's Session/Project. Plain and older R31 Runs return false;
    /// inconsistent R32 ownership or history fails closed.
    pub fn has_verified_r32_execution(&self, run_id: &str) -> Result<bool, CompositionError> {
        let record = self.record(run_id)?;
        let (durable, r32_context) = match &record.lifecycle {
            RunLifecycle::Prepared(_) => return Ok(false),
            RunLifecycle::Running(running) => (&running.durable, running.r32.as_ref()),
            RunLifecycle::CommitBlocked(blocked) => (&blocked.durable, blocked.r32.as_ref()),
            RunLifecycle::Terminal(terminal) => (&terminal.durable, None),
        };
        let Some(durable) = durable else {
            if r32_context.is_some() {
                return Err(CompositionError::new(
                    "r32_execution_closure_missing",
                    "R32 live context has no durable Store",
                ));
            }
            return Ok(false);
        };
        let state = durable.r32_state().map_err(|error| {
            CompositionError::new("r32_owner_facts_invalid", error.detail().to_owned())
        })?;
        if state.execution_seal.is_none() {
            if r32_context.is_some() {
                return Err(CompositionError::new(
                    "r32_execution_closure_missing",
                    "R32 live context has no execution seal",
                ));
            }
            return Ok(false);
        }
        let history = durable.history_r31().ok_or_else(|| {
            CompositionError::new(
                "historical_dependency_missing",
                "R32 execution seal has no historical access binding",
            )
        })?;
        if history.access != self.historical_access {
            return Err(CompositionError::new(
                "historical_access_denied",
                "R32 Run belongs to another Session/Project",
            ));
        }
        Ok(true)
    }

    /// Fresh-disk R32 recovery observation without registering an advanceable
    /// run. Execution takeover uses a separate authorized entry point below.
    pub fn r32_recovery_view(&self, run_id: &str) -> Result<serde_json::Value, CompositionError> {
        let root = self.durable_root.as_ref().ok_or_else(|| {
            CompositionError::new("r32_durable_root_required", "no durable root configured")
        })?;
        let view = DurableRunStore::open_view_from_store(root, run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let state = crate::durable_takeover::verify_r32_facts(run_id, view.facts())
            .map_err(DurableRunError::into_composition_error)?;
        let mut result = crate::durable_takeover::recovery_view_json(&state);
        result["turns"] = serde_json::json!(view.status().mirrored_turns);
        result["disk_generation"] = serde_json::json!(view.status().generation);
        result["disk_revision"] = serde_json::json!(view.status().state_revision);
        result["terminal"] = serde_json::json!(
            crate::durable_replay::recover_execution_artifact(&self.world, &view)?
                .state
                .workflow_outcome
                .map(af_reference_interpreter::TerminalOutcome::as_str)
        );
        Ok(result)
    }

    /// Acquires a new fenced execution owner and restores one nonterminal R32
    /// run from the latest committed disk facts. Persistent acquisition is the
    /// final fallible step before registration; no advance occurs in this call.
    pub fn recover_run_r32(
        &mut self,
        run_id: &str,
        handler: crate::adapter::AdapterHandler,
        authority: &R32HostAuthority,
        grant: &R32ExecutionGrant,
        exit_receipt: &R32HostExitReceipt,
    ) -> Result<serde_json::Value, CompositionError> {
        self.recover_run_r32_impl(run_id, handler, authority, grant, exit_receipt, None)
    }

    /// Recovers a Profile-bearing Run only with a host-verified shared-ledger
    /// snapshot that matches the Handler's actually attached budget position.
    pub fn recover_run_r32_with_profile_budget(
        &mut self,
        run_id: &str,
        handler: crate::adapter::AdapterHandler,
        authority: &R32HostAuthority,
        grant: &R32ExecutionGrant,
        exit_receipt: &R32HostExitReceipt,
        snapshot: &crate::persistent_session::ProfileBudgetSnapshot,
    ) -> Result<serde_json::Value, CompositionError> {
        self.recover_run_r32_impl(
            run_id,
            handler,
            authority,
            grant,
            exit_receipt,
            Some(snapshot),
        )
    }

    fn recover_run_r32_impl(
        &mut self,
        run_id: &str,
        handler: crate::adapter::AdapterHandler,
        authority: &R32HostAuthority,
        grant: &R32ExecutionGrant,
        exit_receipt: &R32HostExitReceipt,
        profile_budget: Option<&crate::persistent_session::ProfileBudgetSnapshot>,
    ) -> Result<serde_json::Value, CompositionError> {
        self.ensure_open()?;
        if self.runs.contains_key(run_id) {
            return Err(CompositionError::new(
                "r32_recovery_run_already_registered",
                format!("run {run_id} is already registered in this repository"),
            ));
        }
        let root = self.durable_root.clone().ok_or_else(|| {
            CompositionError::new("r32_durable_root_required", "no durable root configured")
        })?;
        authority.contain_run_root(&root)?;
        let view = DurableRunStore::open_view_from_store(&root, run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let state = crate::durable_takeover::verify_r32_facts(run_id, view.facts())
            .map_err(DurableRunError::into_composition_error)?;
        let history = view.history_r31().ok_or_else(|| {
            CompositionError::new("historical_dependency_missing", "missing r31.run_history")
        })?;
        authority.verify_grant(
            grant,
            &root,
            run_id,
            &history.access,
            "execution_takeover",
            &grant.new_owner_id,
        )?;
        let capability_digest = grant.capability_digest();
        if state
            .owners
            .iter()
            .any(|owner| owner.grant_capability_digest == capability_digest)
        {
            return Err(CompositionError::new(
                "r32_takeover_grant_replayed",
                "this execution grant capability has already acquired an owner generation",
            ));
        }
        let previous = state.current_owner().cloned().ok_or_else(|| {
            CompositionError::new("r32_takeover_owner_missing", "no previous R32 owner")
        })?;
        let previous_release = state
            .releases
            .iter()
            .find(|release| release.owner_generation == previous.owner_generation)
            .cloned()
            .ok_or_else(|| {
                CompositionError::new(
                    "r32_takeover_active_owner",
                    "previous owner has not proved controlled resource release",
                )
            })?;
        let observed_exit = authority.load_exit_receipt(&root, &previous, &previous_release)?;
        if observed_exit != *exit_receipt {
            return Err(CompositionError::new(
                "r32_host_exit_receipt_rejected",
                "supplied receipt differs from the host-held latest exit observation",
            ));
        }
        let seal = state.execution_seal.clone().ok_or_else(|| {
            CompositionError::new(
                "takeover_execution_closure_missing",
                "R32 genesis execution seal is missing",
            )
        })?;
        seal.verify_recovery_binding(&root, run_id, &history.access)?;
        let profile_ceilings = handler.sealed_profile_ceilings();
        let shared_profile_ledger = handler.shared_profile_ledger_handle();
        if !seal.handler_closure["profiles"].is_null() {
            let mut shared_budget = crate::durable_budget::DurableSharedBudgetStore::open(
                authority,
                &history.access.session_id,
                &history.access.project_id,
            )?;
            shared_budget.reconcile_from_run_facts(
                &root,
                &[run_id.to_owned()],
                &profile_ceilings,
            )?;
            let snapshot = profile_budget.ok_or_else(|| {
                CompositionError::new(
                    "restored_shared_budget_blocked",
                    "profile-bearing recovery requires a host-verified shared ledger snapshot",
                )
            })?;
            snapshot.verify_access(authority, &history.access)?;
            let disk_ledger = shared_budget.state().to_profile_budget_ledger();
            for (digest, used) in &disk_ledger.model_calls {
                if snapshot
                    .ledger()
                    .model_calls
                    .get(digest)
                    .copied()
                    .unwrap_or(0)
                    < *used
                {
                    return Err(CompositionError::new(
                        "restored_shared_budget_mismatch",
                        "verified shared Profile ledger cannot regress below durable Run consumption",
                    ));
                }
            }
            for (digest, used) in &disk_ledger.tool_executions {
                if snapshot
                    .ledger()
                    .tool_executions
                    .get(digest)
                    .copied()
                    .unwrap_or(0)
                    < *used
                {
                    return Err(CompositionError::new(
                        "restored_shared_budget_mismatch",
                        "verified shared Profile tool ledger cannot regress below durable Run consumption",
                    ));
                }
            }
            if !handler.profile_budget_matches(snapshot.ledger())? {
                return Err(CompositionError::new(
                    "restored_shared_budget_mismatch",
                    "the attached shared Profile ledger differs from the verified snapshot",
                ));
            }
        }
        seal.verify_current_handler(&handler.r32_execution_closure()?)?;
        let artifact = crate::durable_replay::recover_execution_artifact(&self.world, &view)?;
        if let Some(outcome) = artifact.state.workflow_outcome {
            return Err(CompositionError::new(
                "r32_terminal_read_only",
                format!(
                    "terminal run is read-only ({}); no owner was acquired",
                    outcome.as_str()
                ),
            ));
        }
        let latest_state_version = artifact.turns.last().map_or(0, |turn| turn.state_version);
        let new_owner = R32OwnerFact {
            run_id: run_id.to_owned(),
            epoch: previous.epoch,
            owner_generation: previous.owner_generation.saturating_add(1),
            previous_owner_generation: previous.owner_generation,
            owner_id: grant.new_owner_id.clone(),
            previous_owner_id: Some(previous.owner_id.clone()),
            store_identity: previous.store_identity.clone(),
            root_identity_digest: previous.root_identity_digest.clone(),
            base_disk_generation: view.status().generation,
            base_turn_no: artifact.turns.len() as u64,
            base_state_version: latest_state_version.saturating_add(1),
            execution_closure_digest: seal.closure_digest.clone(),
            grant_id: grant.grant_id.clone(),
            grant_capability_digest: grant.capability_digest(),
            phase: "takeover".to_owned(),
            previous_release_digest: Some(previous_release.digest().map_err(|error| {
                CompositionError::new("r32_owner_facts_invalid", error.detail().to_owned())
            })?),
            old_exit_pid: Some(exit_receipt.process_id),
            old_exit_code: Some(exit_receipt.exit_code),
            process_id: std::process::id(),
        };
        let ownership = af_durability::RunOwnershipRecord {
            last_owner_generation: af_durability::RunOwnerGeneration(new_owner.owner_generation),
            holder: Some(new_owner.owner_id.clone()),
        };
        let recovered_store = DurabilityStore::from_verified_execution_recovery(
            af_durability::VerifiedRecoveredStoreParts {
                run: af_durability::RunIdentity {
                    run_id: run_id.to_owned(),
                    epoch: af_durability::ExecutionEpoch(previous.epoch),
                },
                ownership,
                journal: artifact.journal.clone(),
                state: artifact.state.clone(),
                state_version: new_owner.base_state_version,
                turns: artifact.committed_turns.clone(),
                outbox_entries: artifact.outbox_entries.clone(),
                checkpoints: artifact
                    .checkpoints
                    .iter()
                    .map(|checkpoint| checkpoint.snapshot.clone())
                    .collect(),
                plan: artifact.plan_pin.clone(),
            },
        )
        .map_err(|error| {
            CompositionError::new("r32_recovered_store_rejected", error.to_string())
        })?;
        let recovered_replies = state
            .effects
            .iter()
            .filter(|effect| {
                if effect.phase != "receipt" {
                    return false;
                }
                artifact
                    .state
                    .instances
                    .get(&effect.occurrence)
                    .and_then(|instance| {
                        let InstanceKind::Invoke(invocation) = &instance.kind else {
                            return None;
                        };
                        invocation
                            .attempts
                            .iter()
                            .find(|(ordinal, _)| *ordinal == effect.attempt)
                            .map(|(_, phase)| *phase)
                    })
                    == Some(AttemptPhase::Started)
            })
            .map(|effect| RecoveredEffectReply {
                occurrence: effect.occurrence.clone(),
                attempt: effect.attempt,
                implementation: InvocationImplementation {
                    adapter_id: effect.adapter_id.clone(),
                    implementation_digest: effect.implementation_digest.clone(),
                    profile_digest: (!effect.profile_digest.is_empty())
                        .then(|| effect.profile_digest.clone()),
                },
                request_digest: effect.request_digest_hex.clone(),
                reply: match effect.outcome.as_str() {
                    "SUCCEEDED" => InvocationReply::Succeeded {
                        output: effect.output.clone().unwrap_or_default(),
                    },
                    _ => InvocationReply::Failed {
                        failure: effect.failure.clone(),
                    },
                },
            })
            .collect::<Vec<_>>();
        let recovered_receipt_count = recovered_replies.len();
        let policy_digests = artifact
            .admission
            .invocation_policies()
            .iter()
            .map(|(node, policy)| (node.clone(), policy.policy_digest.clone()))
            .collect::<BTreeMap<_, _>>();
        let snapshot = snapshot_of_admission(&artifact.admission);
        let mut driver = RunDriver::from_verified_execution_recovery(
            &self.world,
            artifact.admission.clone(),
            &artifact.inputs,
            recovered_store,
            &artifact.states_after_turns,
            recovered_replies,
            Box::new(handler) as Box<dyn InvocationHandler>,
            seal.budgets.clone(),
        )?;
        driver.set_clock(self.clock.clone())?;
        // All prevalidation is complete. The protected acquisition is the only
        // persistent takeover step and precedes any advanceable registration.
        let mut durable = DurableRunStore::open(&root, &history.binding)
            .map_err(DurableRunError::into_composition_error)?;
        authority.consume_exit_receipt(exit_receipt, &new_owner)?;
        let document = WorkflowDocument::parse(&history.document_json)?;
        durable
            .record_r32_owner(&new_owner)
            .map_err(DurableRunError::into_composition_error)?;
        let record = RunRecord {
            workflow_name: history.binding.workflow.clone(),
            inputs: artifact.inputs.clone(),
            document,
            lifecycle: if state.unknown_effects().is_empty() {
                RunLifecycle::Running(Box::new(RunningRecord {
                    snapshot,
                    driver,
                    durable: Some(durable),
                    r32: Some(R32RunContext {
                        owner: new_owner.clone(),
                        seal: seal.clone(),
                        policy_digests,
                        authority: authority.clone(),
                        outer_access: history.access.clone(),
                        profile_ceilings,
                        shared_profile_ledger,
                    }),
                }))
            } else {
                RunLifecycle::CommitBlocked(Box::new(CommitBlockedRecord {
                    snapshot,
                    driver,
                    durable: Some(durable),
                    reason_code: "r32_unknown_effect_recovery_blocked".to_owned(),
                    reason_detail:
                        "sent effects without receipts remain UNKNOWN; automatic retry is forbidden"
                            .to_owned(),
                    disk_ahead_of_memory: false,
                    reclaimed_effects: Vec::new(),
                    r32: Some(R32RunContext {
                        owner: new_owner.clone(),
                        seal: seal.clone(),
                        policy_digests,
                        authority: authority.clone(),
                        outer_access: history.access.clone(),
                        profile_ceilings,
                        shared_profile_ledger,
                    }),
                }))
            },
            runtime_budget: None,
        };
        self.runs.insert(run_id.to_owned(), record);
        let mut result = self.r32_recovery_view(run_id)?;
        result["restored_run_id"] = serde_json::json!(run_id);
        result["recovered_receipts_requiring_reducer_consumption"] =
            serde_json::json!(recovered_receipt_count);
        result["registered_as_advanceable_run"] =
            serde_json::json!(state.unknown_effects().is_empty());
        result["recovery_blocked"] = serde_json::json!(!state.unknown_effects().is_empty());
        Ok(result)
    }

    /// Detaches one nonterminal Run only after its controlled OwnerRelease is
    /// durable. This changes no journal, budget or execution ownership facts.
    pub(crate) fn detach_released_run(&mut self, run_id: &str) -> Result<(), CompositionError> {
        self.ensure_open()?;
        let view = self.r32_recovery_view(run_id)?;
        if view["owner_released"] != true || view["terminal"].is_string() {
            return Err(CompositionError::new(
                "agent_session_safe_point_required",
                "only a nonterminal Run with a durable OwnerRelease may be detached",
            ));
        }
        self.runs.remove(run_id);
        Ok(())
    }

    /// Rebuilds a terminal Run read-only through the ordinary recovered Driver
    /// and finalizer. No new Owner, business call, or durable fact is created.
    pub(crate) fn restore_terminal_read_only(
        &mut self,
        run_id: &str,
        handler: crate::adapter::AdapterHandler,
    ) -> Result<serde_json::Value, CompositionError> {
        self.ensure_open()?;
        if self.runs.contains_key(run_id) {
            return Ok(json!({
                "run_id": run_id,
                "registered_read_only": true,
                "handler_calls": 0,
                "idempotent": true,
            }));
        }
        let root = self.durable_root.clone().ok_or_else(|| {
            CompositionError::new("r32_durable_root_required", "no durable root configured")
        })?;
        let view = DurableRunStore::open_view_from_store(&root, run_id)
            .map_err(DurableRunError::into_composition_error)?;
        let state = crate::durable_takeover::verify_r32_facts(run_id, view.facts())
            .map_err(DurableRunError::into_composition_error)?;
        let history = view.history_r31().ok_or_else(|| {
            CompositionError::new("historical_dependency_missing", "missing r31.run_history")
        })?;
        if history.access != self.historical_access {
            return Err(CompositionError::new(
                "historical_access_denied",
                "terminal Run belongs to another Session/Project",
            ));
        }
        let seal = state.execution_seal.clone().ok_or_else(|| {
            CompositionError::new(
                "takeover_execution_closure_missing",
                "missing execution seal",
            )
        })?;
        seal.verify_recovery_binding(&root, run_id, &history.access)?;
        seal.verify_current_handler(&handler.r32_execution_closure()?)?;
        let artifact = crate::durable_replay::recover_execution_artifact(&self.world, &view)?;
        let terminal = artifact.state.workflow_outcome.ok_or_else(|| {
            CompositionError::new(
                "r32_nonterminal_requires_takeover",
                "a nonterminal Run is not registered by the read-only terminal restorer",
            )
        })?;
        let owner = state
            .current_owner()
            .cloned()
            .ok_or_else(|| CompositionError::new("r32_takeover_owner_missing", "no R32 owner"))?;
        let latest_state_version = artifact.turns.last().map_or(0, |turn| turn.state_version);
        let store = DurabilityStore::from_verified_execution_recovery(
            af_durability::VerifiedRecoveredStoreParts {
                run: af_durability::RunIdentity {
                    run_id: run_id.to_owned(),
                    epoch: af_durability::ExecutionEpoch(owner.epoch),
                },
                ownership: af_durability::RunOwnershipRecord {
                    last_owner_generation: af_durability::RunOwnerGeneration(
                        owner.owner_generation,
                    ),
                    holder: Some(owner.owner_id.clone()),
                },
                journal: artifact.journal.clone(),
                state: artifact.state.clone(),
                state_version: latest_state_version.saturating_add(1),
                turns: artifact.committed_turns.clone(),
                outbox_entries: artifact.outbox_entries.clone(),
                checkpoints: artifact
                    .checkpoints
                    .iter()
                    .map(|checkpoint| checkpoint.snapshot.clone())
                    .collect(),
                plan: artifact.plan_pin.clone(),
            },
        )
        .map_err(|error| {
            CompositionError::new("r32_recovered_store_rejected", error.to_string())
        })?;
        let snapshot = snapshot_of_admission(&artifact.admission);
        let driver = RunDriver::from_verified_execution_recovery(
            &self.world,
            artifact.admission.clone(),
            &artifact.inputs,
            store,
            &artifact.states_after_turns,
            Vec::new(),
            Box::new(handler) as Box<dyn InvocationHandler>,
            seal.budgets.clone(),
        )?;
        let retained = driver.finalize(&self.world)?;
        if !retained.report.recovery_matches || !retained.report.tail_replay_verified {
            return Err(CompositionError::new(
                "r32_read_only_replay_mismatch",
                "terminal Replay or Checkpoint+Tail does not match the committed history",
            ));
        }
        let durable = DurableRunStore::open(&root, &history.binding)
            .map_err(DurableRunError::into_composition_error)?;
        let report = retained.report;
        let record = RunRecord {
            workflow_name: history.binding.workflow.clone(),
            inputs: artifact.inputs.clone(),
            document: WorkflowDocument::parse(&history.document_json)?,
            lifecycle: RunLifecycle::Terminal(Box::new(TerminalRecord {
                snapshot,
                report,
                store: retained.store,
                fence: retained.fence,
                pin: retained.pin,
                durable: Some(durable),
                durable_block: None,
            })),
            runtime_budget: None,
        };
        self.runs.insert(run_id.to_owned(), record);
        Ok(json!({
            "run_id": run_id,
            "terminal": terminal.as_str(),
            "registered_read_only": true,
            "new_owner_acquired": false,
            "handler_calls": 0,
            "recovery_matches": true,
            "tail_replay_verified": true,
        }))
    }

    /// Validates and admits one run without starting it. The run id is taken
    /// from `run_id`, or minted deterministically (no clock) when absent. A
    /// duplicate, empty, reused or over-capacity id is rejected before
    /// admission.
    ///
    /// # Errors
    /// [`CompositionError`] when the repository is closed/full, the id is
    /// invalid or duplicated, or the graph/component registry/compile
    /// rejects the run.
    pub fn prepare_run(
        &mut self,
        document: &WorkflowDocument,
        inputs: &BTreeMap<String, String>,
        run_id: Option<&str>,
    ) -> Result<RunHandle, CompositionError> {
        self.prepare_run_with_budget(document, inputs, run_id, None)
    }

    /// Like [`Self::prepare_run`] but attaches a worker-side budget override
    /// that may only tighten the document-declared limits. The override is
    /// applied at the preparation gate (see
    /// [`BudgetLimits::tightened_by`]); the sealed document admission and its
    /// digest are untouched.
    ///
    /// # Errors
    /// [`CompositionError`] under the same conditions as [`Self::prepare_run`].
    pub fn prepare_run_with_budget(
        &mut self,
        document: &WorkflowDocument,
        inputs: &BTreeMap<String, String>,
        run_id: Option<&str>,
        runtime_budget: Option<BudgetLimits>,
    ) -> Result<RunHandle, CompositionError> {
        self.ensure_open()?;
        if self.runs.len() >= MAX_RUNS_PER_REPOSITORY {
            return Err(CompositionError::new(
                "repository_capacity_reached",
                format!("a repository holds at most {MAX_RUNS_PER_REPOSITORY} runs"),
            ));
        }
        let run_id = match run_id {
            Some(id) => {
                let id = id.trim();
                if id.is_empty() {
                    return Err(CompositionError::new(
                        "run_id_rejected",
                        "an explicit run id must not be empty",
                    ));
                }
                if self.runs.contains_key(id) {
                    return Err(CompositionError::new(
                        "duplicate_run",
                        format!("run id {id} is already bound in this session"),
                    ));
                }
                id.to_owned()
            }
            None => self.mint_run_id(&document.composition.name),
        };
        // Validate and seal before storing anything, so an invalid graph never
        // reserves an id.
        let admission = admit_document(&self.world, document)?;
        self.runs.insert(
            run_id.clone(),
            RunRecord {
                workflow_name: document.composition.name.clone(),
                inputs: inputs.clone(),
                document: document.clone(),
                lifecycle: RunLifecycle::Prepared(Box::new(PreparedRecord { admission })),
                runtime_budget,
            },
        );
        Ok(RunHandle {
            run_id,
            workflow: document.composition.name.clone(),
            status: "prepared",
        })
    }

    /// Starts a prepared run and drives it to a terminal outcome through the
    /// existing durability/reducer path. The behavior is identical to the
    /// one-shot execution path; bounded control is available through
    /// [`RunRepository::start_driver`] plus [`RunRepository::advance_run`].
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown, already started, closed,
    /// or execution rejects an input or turn.
    pub fn start_run(&mut self, run_id: &str) -> Result<RunHandle, CompositionError> {
        self.ensure_open()?;
        self.start_driver(run_id)?;
        let view = self.advance_run(run_id, MAX_DRIVER_STEPS)?;
        Ok(RunHandle {
            run_id: run_id.to_owned(),
            workflow: self.record(run_id)?.workflow_name.clone(),
            status: if view.terminal.is_some() {
                "terminal"
            } else {
                "running"
            },
        })
    }

    /// Creates the store for a prepared run and commits the bootstrap turn,
    /// leaving the run in the `running` state. No business handler is invoked
    /// by this call. The deterministic simulator handles every component.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown, already started, closed,
    /// or the bootstrap turn is rejected.
    pub fn start_driver(&mut self, run_id: &str) -> Result<RunHandle, CompositionError> {
        let components = {
            let record = self.runs.get(run_id).ok_or_else(|| unknown_run(run_id))?;
            Arc::new(record.document.components.clone())
        };
        let handler: Box<dyn InvocationHandler> = Box::new(OwnedSimulator::new(components));
        self.start_driver_with_handler(run_id, handler)
    }

    /// Creates the store for a prepared run using an explicit, already-admitted
    /// handler. The agent layer uses this to drive an adapter-bound workflow
    /// through the exact same [`RunDriver`]/reducer path: admission is still the
    /// sealed document admission, and the supplied handler is the single INVOKE
    /// completion entry point, never a second runtime.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown, already started, closed,
    /// or the bootstrap turn is rejected.
    pub fn start_driver_with_handler(
        &mut self,
        run_id: &str,
        handler: Box<dyn InvocationHandler>,
    ) -> Result<RunHandle, CompositionError> {
        self.ensure_open()?;
        let Some(mut record) = self.runs.remove(run_id) else {
            return Err(unknown_run(run_id));
        };
        let RunLifecycle::Prepared(prepared) = &record.lifecycle else {
            let status = lifecycle_status(&record.lifecycle);
            self.runs.insert(run_id.to_owned(), record);
            return Err(CompositionError::new(
                "run_already_started",
                format!("run {run_id} is already {status}"),
            ));
        };
        let admission = prepared.admission.clone();
        let snapshot = snapshot_of_admission(&admission);
        // A shared collaboration envelope can only tighten the document's own
        // pre-dispatch limits; the gate still fires before any TaskAttempt.
        let effective_budgets = record
            .document
            .budgets
            .tightened_by(record.runtime_budget.as_ref());
        let mut driver = match RunDriver::new_pre_bootstrap(
            &self.world,
            admission,
            run_id,
            &record.inputs,
            handler,
            record.document.cancel_before_start,
            effective_budgets,
        ) {
            Ok(driver) => driver,
            Err(error) => {
                // The prepared record is gone; reinsert it so the id does not dangle.
                let admission = admit_document(&self.world, &record.document)?;
                record.lifecycle = RunLifecycle::Prepared(Box::new(PreparedRecord { admission }));
                self.runs.insert(run_id.to_owned(), record);
                return Err(error);
            }
        };
        if let Err(error) = driver.set_clock(self.clock.clone()) {
            let admission = admit_document(&self.world, &record.document)?;
            record.lifecycle = RunLifecycle::Prepared(Box::new(PreparedRecord { admission }));
            self.runs.insert(run_id.to_owned(), record);
            return Err(error);
        }
        let workflow = record.workflow_name.clone();
        let mut r32 = self.r32_pending.take();
        if r32.is_some() && self.durable_root.is_none() {
            let admission = admit_document(&self.world, &record.document)?;
            record.lifecycle = RunLifecycle::Prepared(Box::new(PreparedRecord { admission }));
            self.runs.insert(run_id.to_owned(), record);
            return Err(CompositionError::new(
                "r32_durable_root_required",
                "R32 execution requires an approved durable root",
            ));
        }
        // Round31 real pre-publication durable commit boundary: open the
        // per-run durable store, seal `r31.store_format` + full
        // `r31.run_history` (document JSON, inputs, admission digests,
        // session/project access binding), and commit Turn 1 (`RunStarted`)
        // atomically to disk BEFORE publishing memory state! A refusal keeps
        // the run record in `CommitBlocked` with zero memory advance.
        let durable = if let Some(root) = &self.durable_root {
            let inputs = record.inputs.clone();
            let binding = Self::durable_binding_of(run_id, &workflow, &snapshot, &inputs);
            let history = DurableRunHistoryR31 {
                binding: binding.clone(),
                document_json: record.document.export(),
                inputs,
                access: self.historical_access.clone(),
            };
            let opened = DurableRunStore::open(root, &binding).and_then(|mut store| {
                store.ensure_r31_store_format()?;
                store.record_r31_history(&history)?;
                if let Some(context) = r32.as_mut() {
                    if store
                        .facts()
                        .iter()
                        .any(|fact| fact.fact_kind == crate::durable_run::FACT_KIND_R31_TURN)
                    {
                        return Err(DurableRunError::FactContinuity(
                            "R32 initial start cannot reuse a store with committed turns".into(),
                        ));
                    }
                    store.record_r32_execution_seal(&context.seal)?;
                    context.owner.base_disk_generation = store.status().generation;
                    context.owner.base_state_version = driver.store().version();
                    store.record_r32_owner(&context.owner)?;
                }
                Ok(store)
            });
            match opened {
                Ok(mut store) => {
                    let post_disk_fault = self.next_post_disk_publish_fault.take();
                    let mut participant = DurableTurnParticipant {
                        durable: &mut store,
                        r32: r32.as_ref(),
                        post_disk_fault,
                        effect_fault: None,
                        last_durable_error: None,
                    };
                    let boot_result = driver.bootstrap_turn(&self.world, Some(&mut participant));
                    let last_err = participant.last_durable_error.take();
                    match boot_result {
                        Ok(()) => Some(store),
                        Err(error) => {
                            let disk_ahead = error.code() == "disk_committed_memory_publish_failed";
                            let (code, detail) = match last_err {
                                Some(derr) => (derr.code(), derr.detail().to_owned()),
                                None => (error.code().to_owned(), error.message().to_owned()),
                            };
                            Self::enter_commit_blocked_with_reason(
                                &mut record,
                                snapshot,
                                driver,
                                Some(store),
                                code,
                                detail,
                                disk_ahead,
                            );
                            self.runs.insert(run_id.to_owned(), record);
                            return Err(error);
                        }
                    }
                }
                Err(error) => {
                    Self::enter_commit_blocked(&mut record, snapshot, driver, None, &error);
                    let error = error.into_composition_error();
                    self.runs.insert(run_id.to_owned(), record);
                    return Err(error);
                }
            }
        } else {
            if let Err(error) = driver.bootstrap_turn(&self.world, None) {
                let admission = admit_document(&self.world, &record.document)?;
                record.lifecycle = RunLifecycle::Prepared(Box::new(PreparedRecord { admission }));
                self.runs.insert(run_id.to_owned(), record);
                return Err(error);
            }
            None
        };
        record.lifecycle = RunLifecycle::Running(Box::new(RunningRecord {
            snapshot,
            driver,
            durable,
            r32,
        }));
        self.runs.insert(run_id.to_owned(), record);
        Ok(RunHandle {
            run_id: run_id.to_owned(),
            workflow,
            status: "running",
        })
    }

    /// Starts one R32 durable run with a typed deterministic local Adapter
    /// closure and an explicit `execute_initial` host grant.
    pub fn start_driver_with_handler_r32(
        &mut self,
        run_id: &str,
        handler: crate::adapter::AdapterHandler,
        authority: &R32HostAuthority,
        grant: &R32ExecutionGrant,
    ) -> Result<RunHandle, CompositionError> {
        self.ensure_open()?;
        let root = self.durable_root.clone().ok_or_else(|| {
            CompositionError::new(
                "r32_durable_root_required",
                "enable an approved durable root before R32 start",
            )
        })?;
        authority.contain_run_root(&root)?;
        authority.verify_grant(
            grant,
            &root,
            run_id,
            &self.historical_access,
            "execute_initial",
            &grant.new_owner_id.clone(),
        )?;
        let record = self.runs.get(run_id).ok_or_else(|| unknown_run(run_id))?;
        let RunLifecycle::Prepared(prepared) = &record.lifecycle else {
            return Err(CompositionError::new(
                "run_already_started",
                format!(
                    "run {run_id} is already {}",
                    lifecycle_status(&record.lifecycle)
                ),
            ));
        };
        let profile_ceilings = handler.sealed_profile_ceilings();
        let shared_profile_ledger = handler.shared_profile_ledger_handle();
        let handler_closure = handler.r32_execution_closure()?;
        let budgets = record
            .document
            .budgets
            .tightened_by(record.runtime_budget.as_ref());
        let seal = R32ExecutionSeal::new(
            &root,
            run_id,
            &self.historical_access,
            handler_closure,
            budgets,
        )?;
        let policy_digests = prepared
            .admission
            .invocation_policies()
            .iter()
            .map(|(node, policy)| (node.clone(), policy.policy_digest.clone()))
            .collect();
        let owner = R32OwnerFact {
            run_id: run_id.to_owned(),
            epoch: 0,
            owner_generation: 1,
            previous_owner_generation: 0,
            owner_id: grant.new_owner_id.clone(),
            previous_owner_id: None,
            store_identity: seal.store_identity.clone(),
            root_identity_digest: seal.root_identity_digest.clone(),
            base_disk_generation: 0,
            base_turn_no: 0,
            base_state_version: 0,
            execution_closure_digest: seal.closure_digest.clone(),
            grant_id: grant.grant_id.clone(),
            grant_capability_digest: grant.capability_digest(),
            phase: "initial".to_owned(),
            previous_release_digest: None,
            old_exit_pid: None,
            old_exit_code: None,
            process_id: std::process::id(),
        };
        self.r32_pending = Some(R32RunContext {
            owner,
            seal,
            policy_digests,
            authority: authority.clone(),
            outer_access: self.historical_access.clone(),
            profile_ceilings,
            shared_profile_ledger,
        });
        self.start_driver_with_handler(run_id, Box::new(handler))
    }

    /// Read-only access to the repository's compile world.
    #[must_use]
    pub(crate) fn compile_world(&self) -> &CompileWorld {
        &self.world
    }

    /// Removes a read-only restored terminal run record during transactional
    /// reopen rollback so a failed reopen leaves no partial run table entries.
    pub(crate) fn remove_read_only_run(&mut self, run_id: &str) {
        if let Some(record) = self.runs.get(run_id)
            && matches!(record.lifecycle, RunLifecycle::Terminal(_))
        {
            self.runs.remove(run_id);
        }
    }

    /// Drives a running run by at most `max_turns` reducer turns. When the run
    /// reaches a terminal outcome it is finalized into the same terminal
    /// evidence the one-shot path produces.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown/not running or a turn is
    /// rejected.
    pub fn advance_run(
        &mut self,
        run_id: &str,
        max_turns: u32,
    ) -> Result<AdvanceView, CompositionError> {
        self.ensure_open()?;
        let Some(mut record) = self.runs.remove(run_id) else {
            return Err(unknown_run(run_id));
        };
        let RunLifecycle::Running(running) = &mut record.lifecycle else {
            let status = lifecycle_status(&record.lifecycle);
            self.runs.insert(run_id.to_owned(), record);
            return Err(CompositionError::new(
                "run_not_running",
                format!("run {run_id} is {status}; only a running run can advance"),
            ));
        };
        // Round31 real pre-publication durable commit boundary: when durable
        // persistence is enabled, each turn is driven with a
        // `DurableTurnParticipant` plugged DIRECTLY into `RunDriver` so
        // candidate turn validation and atomic P36/P43 disk commit happen
        // BEFORE memory publication (`DurabilityStore::publish_staged`).
        // A durable refusal or post-disk memory-publish fault transitions the
        // run to `CommitBlocked` with zero uncommitted memory advance and
        // retains full driver/worker ownership.
        let mut turns_total = 0u64;
        let mut terminal: Option<String> = None;
        let mut turn_cap_reached = false;
        let mut skill_turn_caps: Vec<String> = Vec::new();
        let mut refusals: Vec<PreDispatchRefusal> = Vec::new();
        loop {
            if turns_total >= u64::from(u32::max(max_turns, 1)) {
                break;
            }
            let (report, sync_error) = if let Some(durable) = running.durable.as_mut() {
                let post_disk_fault = self.next_post_disk_publish_fault.take();
                let mut participant = DurableTurnParticipant {
                    durable,
                    r32: running.r32.as_ref(),
                    post_disk_fault,
                    effect_fault: self.next_r32_effect_fault.clone(),
                    last_durable_error: None,
                };
                let step_result = if running.r32.is_some() {
                    running.driver.advance_with_unified_participant(
                        &self.world,
                        1,
                        &mut participant,
                    )
                } else {
                    running
                        .driver
                        .advance_with_participant(&self.world, 1, Some(&mut participant))
                };
                let last_durable_error = participant.last_durable_error.take();
                self.next_r32_effect_fault = participant.effect_fault.take();
                match step_result {
                    Ok(report) => {
                        let effect_res = if running.r32.is_some() {
                            Ok(())
                        } else {
                            Self::sync_runtime_effect_facts_r31(durable, &running.driver)
                        };
                        (Ok(report), effect_res.err())
                    }
                    Err(error) => {
                        let is_durable_failure = last_durable_error.is_some()
                            || error.code() == "disk_committed_memory_publish_failed"
                            || error.code().starts_with("durable_")
                            || error.code().starts_with("r32_")
                            || error.code().starts_with("effect_")
                            || error.code() == "historical_access_denied";
                        if is_durable_failure {
                            let disk_ahead = error.code() == "disk_committed_memory_publish_failed";
                            let (reason_code, reason_detail) = match last_durable_error {
                                Some(derr) => (derr.code(), derr.detail().to_owned()),
                                None => (error.code().to_owned(), error.message().to_owned()),
                            };
                            let RunLifecycle::Running(running_box) = record.lifecycle else {
                                unreachable!("lifecycle checked above")
                            };
                            let RunningRecord {
                                snapshot,
                                driver,
                                durable,
                                r32,
                            } = *running_box;
                            record.lifecycle =
                                RunLifecycle::CommitBlocked(Box::new(CommitBlockedRecord {
                                    snapshot,
                                    driver,
                                    durable,
                                    reason_code,
                                    reason_detail,
                                    disk_ahead_of_memory: disk_ahead,
                                    reclaimed_effects: Vec::new(),
                                    r32,
                                }));
                            self.runs.insert(run_id.to_owned(), record);
                            return Err(error);
                        }
                        (Err(error), None)
                    }
                }
            } else {
                (running.driver.advance(&self.world, 1), None)
            };
            let report = match report {
                Ok(report) => report,
                Err(error) => {
                    // A rejected reducer turn leaves the atomic store unchanged;
                    // the run stays running and queryable.
                    self.runs.insert(run_id.to_owned(), record);
                    return Err(error);
                }
            };
            turns_total += report.turns_driven;
            refusals.extend(report.refusals);
            turn_cap_reached = report.turn_cap_reached;
            skill_turn_caps = report.skill_turn_caps;
            if let Some(error) = sync_error {
                let RunLifecycle::Running(running_box) = record.lifecycle else {
                    unreachable!("lifecycle checked above")
                };
                let RunningRecord {
                    snapshot,
                    driver,
                    durable,
                    r32,
                } = *running_box;
                record.lifecycle = RunLifecycle::CommitBlocked(Box::new(CommitBlockedRecord {
                    snapshot,
                    driver,
                    durable,
                    reason_code: error.code(),
                    reason_detail: error.detail().to_owned(),
                    disk_ahead_of_memory: false,
                    reclaimed_effects: Vec::new(),
                    r32,
                }));
                let error = error.into_composition_error();
                self.runs.insert(run_id.to_owned(), record);
                return Err(error);
            }
            if report.terminal.is_some() {
                terminal = report.terminal;
                break;
            }
            if report.turns_driven == 0 {
                // Stopped by a cap, a terminal gate or an inert turn.
                break;
            }
        }
        let skill_turn_usage = running.driver.skill_turn_usage();
        let skill_occurrence_turn_usage = running.driver.skill_occurrence_turn_usage();
        if terminal.is_some() {
            // Round31 finalize safety: pre-check finalize readiness BEFORE
            // consuming `driver` so a finalize error NEVER drops `record` or
            // active worker ownership from `self.runs`!
            if let Err(error) = running.driver.verify_finalize_ready(&self.world) {
                let RunLifecycle::Running(running_box) = record.lifecycle else {
                    unreachable!("lifecycle checked immediately above")
                };
                let RunningRecord {
                    snapshot,
                    driver,
                    durable,
                    r32,
                } = *running_box;
                record.lifecycle = RunLifecycle::CommitBlocked(Box::new(CommitBlockedRecord {
                    snapshot,
                    driver,
                    durable,
                    reason_code: error.code().to_owned(),
                    reason_detail: error.message().to_owned(),
                    disk_ahead_of_memory: false,
                    reclaimed_effects: Vec::new(),
                    r32,
                }));
                self.runs.insert(run_id.to_owned(), record);
                return Err(error);
            }
            // Finalize: consume the driver and build the terminal evidence.
            let RunLifecycle::Running(running) = record.lifecycle else {
                unreachable!("lifecycle checked immediately above")
            };
            let RunningRecord {
                snapshot,
                driver,
                durable,
                r32,
            } = *running;
            let retained = match driver.finalize(&self.world) {
                Ok(retained) => retained,
                Err(error) => {
                    // Fallback guard: re-seat lifecycle before reinserting so id never dangles.
                    if let Ok(admission) = admit_document(&self.world, &record.document) {
                        record.lifecycle =
                            RunLifecycle::Prepared(Box::new(PreparedRecord { admission }));
                        self.runs.insert(run_id.to_owned(), record);
                    }
                    return Err(error);
                }
            };
            let RetainedWorkflow {
                report,
                store,
                pin,
                fence,
            } = retained;
            let mut durable = durable;
            let mut durable_block: Option<(String, String)> = None;
            if r32.is_none()
                && let Some(durable) = durable.as_mut()
            {
                // Record a standalone reversible terminal checkpoint snapshot
                // (`r31.checkpoint`) in addition to per-turn embedded
                // checkpoints. A refusal is explicit, queryable evidence.
                if let Some(checkpoint) = store.checkpoints().last() {
                    let turn_no = resolve_checkpoint_turn(
                        &store,
                        checkpoint.processed_journal_seq,
                        &checkpoint.state_projection_digest,
                    );
                    match crate::durable_codec::encode_checkpoint_snapshot(
                        turn_no,
                        &snapshot.reducer_revision,
                        checkpoint,
                    ) {
                        Ok(encoded_snapshot) => {
                            let cp_fact = crate::durable_run::DurableCheckpointFactR31 {
                                run_id: run_id.to_owned(),
                                turn_no,
                                journal_cursor: checkpoint.processed_journal_seq,
                                encoded_snapshot,
                            };
                            if let Err(error) = durable.record_r31_checkpoint(&cp_fact) {
                                durable_block = Some((error.code(), error.detail().to_owned()));
                            }
                        }
                        Err(error) => {
                            durable_block =
                                Some(("durable_codec_rejected".to_owned(), error.to_string()));
                        }
                    }
                }
            }
            record.lifecycle = RunLifecycle::Terminal(Box::new(TerminalRecord {
                snapshot,
                report,
                store,
                fence,
                pin,
                durable,
                durable_block,
            }));
        }
        self.runs.insert(run_id.to_owned(), record);
        Ok(AdvanceView {
            run_id: run_id.to_owned(),
            status: if terminal.is_some() {
                "terminal"
            } else {
                "running"
            },
            turns_driven: turns_total,
            terminal,
            turn_cap_reached,
            skill_turn_caps,
            skill_turn_usage,
            skill_occurrence_turn_usage,
            refusals,
        })
    }

    /// Moves a run record into the explicitly queryable CommitBlocked state.
    /// Identity, accepted history, driver (worker/effect ownership) and the
    /// durable handle (when one exists) are all retained; only the lifecycle
    /// changes so no further turn or effect may start.
    fn enter_commit_blocked(
        record: &mut RunRecord,
        snapshot: AdmissionSnapshot,
        driver: RunDriver<Box<dyn InvocationHandler>>,
        durable: Option<DurableRunStore>,
        error: &DurableRunError,
    ) {
        Self::enter_commit_blocked_with_reason(
            record,
            snapshot,
            driver,
            durable,
            error.code(),
            error.detail().to_owned(),
            false,
        );
    }

    fn enter_commit_blocked_with_reason(
        record: &mut RunRecord,
        snapshot: AdmissionSnapshot,
        driver: RunDriver<Box<dyn InvocationHandler>>,
        durable: Option<DurableRunStore>,
        reason_code: String,
        reason_detail: String,
        disk_ahead_of_memory: bool,
    ) {
        record.lifecycle = RunLifecycle::CommitBlocked(Box::new(CommitBlockedRecord {
            snapshot,
            driver,
            durable,
            reason_code,
            reason_detail,
            disk_ahead_of_memory,
            reclaimed_effects: Vec::new(),
            r32: None,
        }));
    }

    /// Round31 CommitBlocked resource closure: conservatively collects any
    /// already-finished worker results and cancels still-running dispatches to
    /// release active worker leases **without** advancing reducer state,
    /// publishing unauthorized turns, or triggering automatic retries.
    pub fn reclaim_commit_blocked_resources(
        &mut self,
        run_id: &str,
    ) -> Result<Vec<CommitBlockedReclaimEntry>, CompositionError> {
        self.ensure_open()?;
        let Some(record) = self.runs.get_mut(run_id) else {
            return Err(unknown_run(run_id));
        };
        let RunLifecycle::CommitBlocked(blocked) = &mut record.lifecycle else {
            let status = lifecycle_status(&record.lifecycle);
            return Err(CompositionError::new(
                "run_not_commit_blocked",
                format!(
                    "run {run_id} is {status}; resource reclamation is for commit_blocked runs"
                ),
            ));
        };
        let reclaimed = blocked.driver.reclaim_pending_dispatches_conservatively();
        blocked.reclaimed_effects.extend(reclaimed.clone());
        Ok(reclaimed)
    }

    /// Returns the structured CommitBlocked diagnostic status for a run,
    /// clearly distinguishing memory committed turns, disk committed turns,
    /// active leases/pending effects, unknown effects, and conservative
    /// reclamation outcomes.
    pub fn commit_blocked_status(
        &self,
        run_id: &str,
    ) -> Result<Option<CommitBlockedStatusView>, CompositionError> {
        let record = self.record(run_id)?;
        let RunLifecycle::CommitBlocked(blocked) = &record.lifecycle else {
            return Ok(None);
        };
        let committed_turns_in_memory = blocked.driver.turns_committed();
        let disk_committed_turns = blocked
            .durable
            .as_ref()
            .map_or(0, |d| d.status().mirrored_turns);
        let active_pending_effects = blocked.driver.pending_effects().len();
        let unknown_effects = blocked
            .reclaimed_effects
            .iter()
            .filter(|e| e.disposition == "unknown_side_effect_retained")
            .count()
            + active_pending_effects;
        Ok(Some(CommitBlockedStatusView {
            run_id: run_id.to_owned(),
            reason_code: blocked.reason_code.clone(),
            reason_detail: blocked.reason_detail.clone(),
            committed_turns_in_memory,
            disk_committed_turns,
            disk_ahead_of_memory: blocked.disk_ahead_of_memory,
            active_pending_effects,
            unknown_effects,
            has_active_leases: blocked.driver.has_active_deferred_dispatches(),
            reclaimed_effects: blocked.reclaimed_effects.clone(),
        }))
    }

    /// Requests cooperative cancellation and drives a running run to its
    /// cancelled terminal. On a `CommitBlocked` run, cancellation does NOT
    /// advance the reducer or start new turns; instead it performs authorized
    /// conservative cleanup of active worker leases/dispatches and returns a
    /// 0-turn view.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not cancellable.
    pub fn cancel_run(&mut self, run_id: &str) -> Result<AdvanceView, CompositionError> {
        self.ensure_open()?;
        let is_commit_blocked = {
            let record = self.record(run_id)?;
            match &record.lifecycle {
                RunLifecycle::Running(_) => false,
                RunLifecycle::CommitBlocked(_) => true,
                _ => {
                    return Err(CompositionError::new(
                        "run_not_running",
                        format!("run {run_id} cannot be cancelled from its lifecycle state"),
                    ));
                }
            }
        };
        if is_commit_blocked {
            let _ = self.reclaim_commit_blocked_resources(run_id)?;
            let record = self.record(run_id)?;
            let RunLifecycle::CommitBlocked(blocked) = &record.lifecycle else {
                unreachable!("lifecycle checked above");
            };
            return Ok(AdvanceView {
                run_id: run_id.to_owned(),
                status: "commit_blocked",
                turns_driven: 0,
                terminal: None,
                turn_cap_reached: false,
                skill_turn_caps: Vec::new(),
                skill_turn_usage: blocked.driver.skill_turn_usage(),
                skill_occurrence_turn_usage: blocked.driver.skill_occurrence_turn_usage(),
                refusals: Vec::new(),
            });
        }
        if let Some(record) = self.runs.get_mut(run_id) {
            if let RunLifecycle::Running(running) = &mut record.lifecycle {
                running.driver.request_cancel();
            }
        }
        self.advance_run(run_id, MAX_DRIVER_STEPS)
    }

    /// Queues one owner-delivered completion for a pending deferred effect of
    /// a running run. The delivery is validated against the run's dispatch
    /// records: an unknown, already-completed, duplicate or late invocation id
    /// is refused as evidence and never reaches the journal.
    ///
    /// Legacy scope restriction: this entry derives the request digest and
    /// completion token from the run's own dispatch record, so the caller
    /// never states the full completion identity. It therefore stays legal
    /// only in the explicitly restricted Manual recovery scope — a Manual
    /// queue, or a handler without deferred effects at all. A Test transport
    /// must use the explicit source-labelled checked contract; an Automatic
    /// transport refuses every public owner source. The derived token is a
    /// run-bound correlation value, not an authorization credential.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not running.
    pub fn deliver_effect_completion(
        &mut self,
        run_id: &str,
        invocation_id: &str,
        output: Option<String>,
        failure: Option<String>,
    ) -> Result<CompletionReceipt, CompositionError> {
        self.ensure_open()?;
        {
            let record = self.record(run_id)?;
            let driver = match &record.lifecycle {
                RunLifecycle::Running(running) => &running.driver,
                RunLifecycle::CommitBlocked(blocked) => &blocked.driver,
                other => {
                    let status = lifecycle_status(other);
                    return Err(CompositionError::new(
                        "run_not_running",
                        format!(
                            "run {run_id} is {status}; effects can only complete on a running or commit_blocked run"
                        ),
                    ));
                }
            };
            let manual_legal = driver.handler_accepts(OwnerCompletionSource::ManualRecovery);
            let test_legal = driver.handler_accepts(OwnerCompletionSource::DeterministicTest);
            if test_legal || !manual_legal {
                return Err(CompositionError::new(
                    "completion_source_rejected",
                    "legacy completion is restricted to the Manual recovery scope; \
                     declare an explicit source through the checked contract instead",
                ));
            }
        }
        let (request_digest, completion_token) = self
            .pending_effects(run_id)?
            .into_iter()
            .find(|pending| pending.invocation_id == invocation_id)
            .map(|pending| (pending.request_digest, pending.completion_token))
            .unwrap_or_default();
        self.deliver_effect_completion_checked(
            run_id,
            invocation_id,
            &request_digest,
            &completion_token,
            crate::invocation::OwnerCompletion::manual(output, failure),
        )
    }

    /// Source-labelled checked completion. Automatic mode refuses every public
    /// owner source; Test injection is accepted only by an explicit Test queue.
    pub fn deliver_effect_completion_checked(
        &mut self,
        run_id: &str,
        invocation_id: &str,
        request_digest: &str,
        completion_token: &str,
        completion: crate::invocation::OwnerCompletion,
    ) -> Result<CompletionReceipt, CompositionError> {
        self.ensure_open()?;
        let reply = match completion {
            crate::invocation::OwnerCompletion {
                output: Some(output),
                ..
            } => InvocationReply::Succeeded { output },
            crate::invocation::OwnerCompletion { failure, .. } => {
                InvocationReply::Failed { failure }
            }
        };
        let Some(record) = self.runs.get_mut(run_id) else {
            return Err(unknown_run(run_id));
        };
        match &mut record.lifecycle {
            RunLifecycle::Running(running) => Ok(running.driver.deliver_completion_checked(
                invocation_id,
                request_digest,
                completion_token,
                reply,
                completion.source,
            )),
            RunLifecycle::CommitBlocked(blocked) => {
                // Round31 CommitBlocked resource closure: allow conservative
                // late-completion collection without advancing reducer state
                // or triggering automatic retries!
                Ok(blocked.driver.record_late_completion_in_commit_blocked(
                    invocation_id,
                    request_digest,
                    completion_token,
                    &reply,
                    completion.source,
                ))
            }
            other => {
                let status = lifecycle_status(other);
                Err(CompositionError::new(
                    "run_not_running",
                    format!(
                        "run {run_id} is {status}; effects can only complete on a running or commit_blocked run"
                    ),
                ))
            }
        }
    }

    /// Explicit deterministic test injection with a mandatory request digest.
    pub fn inject_test_effect_completion(
        &mut self,
        run_id: &str,
        invocation_id: &str,
        request_digest: &str,
        completion_token: &str,
        output: Option<String>,
        failure: Option<String>,
    ) -> Result<CompletionReceipt, CompositionError> {
        self.deliver_effect_completion_checked(
            run_id,
            invocation_id,
            request_digest,
            completion_token,
            crate::invocation::OwnerCompletion::test(output, failure),
        )
    }

    /// Pending deferred effects of a running or `CommitBlocked` run, derived
    /// from the driver's own dispatch records.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or cannot hold pending effects.
    pub fn pending_effects(
        &self,
        run_id: &str,
    ) -> Result<Vec<PendingEffectView>, CompositionError> {
        self.ensure_open()?;
        let record = self.record(run_id)?;
        match &record.lifecycle {
            RunLifecycle::Running(running) => Ok(running.driver.pending_effects()),
            RunLifecycle::CommitBlocked(blocked) => Ok(blocked.driver.pending_effects()),
            other => {
                let status = lifecycle_status(other);
                Err(CompositionError::new(
                    "run_not_running",
                    format!(
                        "run {run_id} is {status}; only a running or commit_blocked run can hold pending effects"
                    ),
                ))
            }
        }
    }

    /// Every owner delivery classification of a running, `CommitBlocked`, or
    /// terminal run, including refusals.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or prepared.
    pub fn effect_delivery_log(
        &self,
        run_id: &str,
    ) -> Result<Vec<DeliveryRecord>, CompositionError> {
        self.ensure_open()?;
        let record = self.record(run_id)?;
        match &record.lifecycle {
            RunLifecycle::Running(running) => Ok(running.driver.delivery_log().to_vec()),
            RunLifecycle::CommitBlocked(blocked) => Ok(blocked.driver.delivery_log().to_vec()),
            RunLifecycle::Terminal(terminal) => Ok(terminal.report.effect_deliveries.clone()),
            RunLifecycle::Prepared(_) => Err(CompositionError::new(
                "run_not_running",
                format!("run {run_id} is prepared; no delivery evidence is held"),
            )),
        }
    }

    /// Live monotonic/logical timeout decisions of a running, `CommitBlocked`,
    /// or terminal run.
    pub fn effect_time_decisions(
        &self,
        run_id: &str,
    ) -> Result<Vec<crate::TimeDecisionRecord>, CompositionError> {
        self.ensure_open()?;
        let record = self.record(run_id)?;
        match &record.lifecycle {
            RunLifecycle::Running(running) => Ok(running.driver.time_decisions().to_vec()),
            RunLifecycle::CommitBlocked(blocked) => Ok(blocked.driver.time_decisions().to_vec()),
            RunLifecycle::Terminal(terminal) => Ok(terminal.report.time_decisions.clone()),
            RunLifecycle::Prepared(_) => Err(CompositionError::new(
                "run_not_running",
                format!("run {run_id} is not running"),
            )),
        }
    }

    /// Explicitly closes the mandatory recovery of one Unknown (lost) attempt
    /// of a running run. The driver never schedules the follow-up attempt on
    /// its own; the reducer's attempt budget still governs the retry.
    ///
    /// Returns `false` when no occurrence of the run is recovery-blocked for
    /// that attempt.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown/not running or the
    /// recovery fact is rejected.
    pub fn resolve_effect_recovery(
        &mut self,
        run_id: &str,
        occurrence_key: &str,
        attempt: u32,
    ) -> Result<bool, CompositionError> {
        self.ensure_open()?;
        let Some(mut record) = self.runs.remove(run_id) else {
            return Err(unknown_run(run_id));
        };
        let result = match &mut record.lifecycle {
            RunLifecycle::Running(running) => self.resolve_effect_recovery_parts(
                &mut running.driver,
                running.durable.as_mut(),
                running.r32.as_ref(),
                occurrence_key,
                attempt,
            ),
            RunLifecycle::CommitBlocked(blocked) => self.resolve_effect_recovery_parts(
                &mut blocked.driver,
                blocked.durable.as_mut(),
                blocked.r32.as_ref(),
                occurrence_key,
                attempt,
            ),
            _ => Err(CompositionError::new(
                "run_not_running",
                format!("run {run_id} cannot resolve Unknown recovery in its current lifecycle"),
            )),
        };
        if matches!(result, Ok(true)) && matches!(record.lifecycle, RunLifecycle::CommitBlocked(_))
        {
            let RunLifecycle::CommitBlocked(blocked) = record.lifecycle else {
                unreachable!("matched CommitBlocked")
            };
            record.lifecycle = RunLifecycle::Running(Box::new(RunningRecord {
                snapshot: blocked.snapshot,
                driver: blocked.driver,
                durable: blocked.durable,
                r32: blocked.r32,
            }));
        }
        self.runs.insert(run_id.to_owned(), record);
        result
    }

    fn resolve_effect_recovery_parts(
        &mut self,
        driver: &mut RunDriver<Box<dyn InvocationHandler>>,
        durable: Option<&mut DurableRunStore>,
        r32: Option<&R32RunContext>,
        occurrence_key: &str,
        attempt: u32,
    ) -> Result<bool, CompositionError> {
        if let Some(durable) = durable
            && let Some(context) = r32
        {
            let mut participant = DurableTurnParticipant {
                durable,
                r32: Some(context),
                post_disk_fault: None,
                effect_fault: None,
                last_durable_error: None,
            };
            return driver.resolve_unknown_recovery_with_participant(
                &self.world,
                occurrence_key,
                attempt,
                &mut participant,
            );
        }
        driver.resolve_unknown_recovery(&self.world, occurrence_key, attempt)
    }

    /// Prepares and starts one run in a single call.
    ///
    /// # Errors
    /// Same as [`RunRepository::prepare_run`] plus [`RunRepository::start_run`].
    pub fn run_document(
        &mut self,
        document: &WorkflowDocument,
        inputs: &BTreeMap<String, String>,
        run_id: Option<&str>,
    ) -> Result<RunHandle, CompositionError> {
        let handle = self.prepare_run(document, inputs, run_id)?;
        self.start_run(&handle.run_id)
    }

    /// Every run in identity order, oldest minted id first for string ordering.
    #[must_use]
    pub fn list_runs(&self) -> Vec<RunSummary> {
        self.runs
            .iter()
            .map(|(run_id, record)| {
                let (status, terminal, turns, handler_calls) = match &record.lifecycle {
                    RunLifecycle::Prepared(_) => ("prepared", None, None, None),
                    RunLifecycle::Running(running) => (
                        "running",
                        running
                            .driver
                            .store()
                            .state()
                            .workflow_outcome
                            .map(|outcome| outcome.as_str().to_owned()),
                        Some(running.driver.turns_committed()),
                        Some(running.driver.invocations().len()),
                    ),
                    RunLifecycle::CommitBlocked(blocked) => (
                        "commit_blocked",
                        blocked
                            .driver
                            .store()
                            .state()
                            .workflow_outcome
                            .map(|outcome| outcome.as_str().to_owned()),
                        Some(blocked.driver.turns_committed()),
                        Some(blocked.driver.invocations().len()),
                    ),
                    RunLifecycle::Terminal(terminal) => (
                        "terminal",
                        terminal.report.workflow_outcome.clone(),
                        Some(terminal.report.turns),
                        Some(terminal.report.invocations.len()),
                    ),
                };
                RunSummary {
                    run_id: run_id.clone(),
                    workflow: record.workflow_name.clone(),
                    status,
                    terminal,
                    turns,
                    handler_calls,
                    plan_digest_hex: Self::snapshot_of(record).plan_digest_hex,
                }
            })
            .collect()
    }

    /// Status token (`prepared` / `running` / `terminal`) for one run.
    ///
    /// # Errors
    /// [`CompositionError`] when the run id is unknown.
    pub fn status_of(&self, run_id: &str) -> Result<&'static str, CompositionError> {
        Ok(lifecycle_status(&self.record(run_id)?.lifecycle))
    }

    /// Whether the run's last advance was stopped by its committed-turn
    /// budget. This is the factual `TURN_BUDGET_EXHAUSTED` marker: a running
    /// run with this flag set is parked at a turn cap, not waiting for user
    /// input and not paused by request. Prepared and terminal runs report
    /// `false`.
    ///
    /// # Errors
    /// [`CompositionError`] when the run id is unknown.
    pub fn turn_cap_reached(&self, run_id: &str) -> Result<bool, CompositionError> {
        let record = self.record(run_id)?;
        Ok(match &record.lifecycle {
            RunLifecycle::Running(running) => running.driver.turn_cap_reached(),
            RunLifecycle::Prepared(_)
            | RunLifecycle::Terminal(_)
            | RunLifecycle::CommitBlocked(_) => false,
        })
    }

    /// Terminal workflow outcome token, or `None` while not terminal.
    ///
    /// # Errors
    /// [`CompositionError`] when the run id is unknown.
    pub fn terminal_of(&self, run_id: &str) -> Result<Option<String>, CompositionError> {
        let record = self.record(run_id)?;
        Ok(match &record.lifecycle {
            RunLifecycle::Prepared(_) | RunLifecycle::CommitBlocked(_) => None,
            RunLifecycle::Running(running) => running
                .driver
                .store()
                .state()
                .workflow_outcome
                .map(|outcome| outcome.as_str().to_owned()),
            RunLifecycle::Terminal(terminal) => terminal.report.workflow_outcome.clone(),
        })
    }

    /// The bound run-input snapshot. Inputs are immutable once prepared.
    ///
    /// # Errors
    /// [`CompositionError`] when the run id is unknown.
    pub fn inputs_of(&self, run_id: &str) -> Result<&BTreeMap<String, String>, CompositionError> {
        Ok(&self.record(run_id)?.inputs)
    }

    /// Read-only view of the stored workflow document of one run. Observation
    /// only: reading it never triggers execution.
    ///
    /// # Errors
    /// [`CompositionError`] when the run id is unknown.
    pub fn document_of(&self, run_id: &str) -> Result<&WorkflowDocument, CompositionError> {
        Ok(&self.record(run_id)?.document)
    }

    /// Reducer instances (runtime occurrences) committed in one run.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not yet started.
    pub fn instances(&self, run_id: &str) -> Result<Vec<InstanceView>, CompositionError> {
        let store = self.started_store(run_id)?;
        let mut views = store
            .state()
            .instances
            .values()
            .map(|instance| InstanceView {
                occurrence: instance.occurrence.key(),
                opcode: opcode_token(&instance.kind),
                lifecycle: instance.lifecycle.as_str(),
                outcome: instance
                    .latched_forward_outcome
                    .map(TerminalOutcome::as_str),
                parent: instance.parent.as_ref().map(ComputationOccurrence::key),
                created_seq: instance.created_seq,
                cancel_requested: instance.cancel_requested,
            })
            .collect::<Vec<_>>();
        views.sort_by(|left, right| left.occurrence.cmp(&right.occurrence));
        Ok(views)
    }

    /// Read-only iterate projection of the committed store. This is not a second
    /// fact log: occurrence identity, cursor, carry and commands come from the
    /// reducer state and the existing outbox.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not yet started.
    pub fn iterate_turn(&self, run_id: &str) -> Result<IterateTurnTrace, CompositionError> {
        let store = self.started_store(run_id)?;
        let state = store.state();
        let mut instances = state
            .instances
            .values()
            .map(|instance| {
                let (active, next_index, retired, source_snapshot, guard_history, failure_latched) =
                    match &instance.kind {
                        InstanceKind::Iterate(iterate) => (
                            iterate.active.clone(),
                            Some(iterate.next_index),
                            iterate.retired.clone(),
                            iterate.source_snapshot.as_ref().map(value_token),
                            iterate
                                .guard_history
                                .iter()
                                .map(|(index, proceed)| format!("{index}:{proceed}"))
                                .collect(),
                            iterate.failure_latched.map(TerminalOutcome::as_str),
                        ),
                        _ => (Vec::new(), None, Vec::new(), None, Vec::new(), None),
                    };
                let carry = state
                    .values
                    .get(&instance.occurrence.key())
                    .map(|slots| {
                        slots
                            .iter()
                            .map(|(slot, value)| format!("{slot}={}", value_token(value)))
                            .collect()
                    })
                    .unwrap_or_default();
                OccurrenceTurnRow {
                    occurrence: instance.occurrence.key(),
                    parent: instance.parent.as_ref().map(ComputationOccurrence::key),
                    opcode: opcode_token(&instance.kind),
                    lifecycle: instance.lifecycle.as_str(),
                    outcome: instance
                        .latched_forward_outcome
                        .map(TerminalOutcome::as_str),
                    cancel_requested: instance.cancel_requested,
                    active,
                    next_index,
                    retired,
                    source_snapshot,
                    carry,
                    guard_history,
                    failure_latched,
                }
            })
            .collect::<Vec<_>>();
        instances.sort_by(|left, right| left.occurrence.cmp(&right.occurrence));
        let mut commands = store
            .outbox()
            .entries
            .values()
            .map(|entry| format!("{} {}", entry.command_type, entry.slot.0))
            .collect::<Vec<_>>();
        commands.sort();
        let consumed_facts = store
            .journal()
            .iter()
            .map(|event| format!("{} {}", event.journal_seq, event.event_key))
            .collect();
        Ok(IterateTurnTrace {
            workflow_outcome: state
                .workflow_outcome
                .map(|outcome| outcome.as_str().to_owned()),
            commands,
            consumed_facts,
            instances,
        })
    }

    /// Exact experimental iteration observation derived from the same committed
    /// reducer state as [`Self::iterate_turn`]. It is not a pre-dispatch gate.
    pub fn iteration_accounting(
        &self,
        run_id: &str,
    ) -> Result<IterationAccounting, CompositionError> {
        IterationAccounting::from_trace(&self.iterate_turn(run_id)?)
    }

    /// Every scheduled INVOKE attempt in one run, in occurrence then ordinal order.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not yet started.
    pub fn attempts(&self, run_id: &str) -> Result<Vec<AttemptView>, CompositionError> {
        let store = self.started_store(run_id)?;
        let mut views = Vec::new();
        for instance in store.state().instances.values() {
            let InstanceKind::Invoke(invocation) = &instance.kind else {
                continue;
            };
            for (ordinal, phase) in &invocation.attempts {
                views.push(AttemptView {
                    occurrence: instance.occurrence.key(),
                    attempt: *ordinal,
                    phase: attempt_phase_token(*phase),
                });
            }
        }
        views.sort_by(|left, right| {
            left.occurrence
                .cmp(&right.occurrence)
                .then(left.attempt.cmp(&right.attempt))
        });
        Ok(views)
    }

    /// One cursor-bounded page of the run's canonical journal.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown, not started, or the
    /// cursor has a zero page size / points past the journal head.
    pub fn journal_page(
        &self,
        run_id: &str,
        cursor: JournalCursor,
    ) -> Result<JournalPage, CompositionError> {
        if cursor.max_items == 0 {
            return Err(CompositionError::new(
                "journal_cursor_rejected",
                "max_items must be non-zero",
            ));
        }
        let store = self.started_store(run_id)?;
        let journal = store.journal();
        let head_seq = journal.last().map_or(0, |envelope| envelope.journal_seq);
        if cursor.after_seq > head_seq {
            return Err(CompositionError::new(
                "journal_cursor_rejected",
                format!(
                    "cursor after_seq {} is past the journal head {head_seq}",
                    cursor.after_seq
                ),
            ));
        }
        let page: Vec<JournalEventView> = journal
            .iter()
            .filter(|envelope| envelope.journal_seq > cursor.after_seq)
            .take(cursor.max_items)
            .map(|envelope| JournalEventView {
                event_id: envelope.event_id.clone(),
                event_key: envelope.event_key.clone(),
                seq: envelope.journal_seq,
                event_type: envelope.event_type,
                epoch: envelope.execution_epoch,
                source: envelope.source.clone(),
                target: envelope.target.clone(),
            })
            .collect();
        let last_seq = page.last().map_or(cursor.after_seq, |event| event.seq);
        let has_more = last_seq < head_seq;
        let next_cursor = has_more.then_some(JournalCursor {
            after_seq: last_seq,
            max_items: cursor.max_items,
        });
        Ok(JournalPage {
            run_id: run_id.to_owned(),
            events: page,
            next_cursor,
            has_more,
            head_seq,
        })
    }

    /// Reads the full journal by walking cursor pages until the head. This is a
    /// convenience over [`RunRepository::journal_page`], not a second log.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not started.
    pub fn journal_all(&self, run_id: &str) -> Result<Vec<JournalEventView>, CompositionError> {
        let mut cursor = JournalCursor {
            after_seq: 0,
            max_items: 16,
        };
        let mut events = Vec::new();
        loop {
            let page = self.journal_page(run_id, cursor)?;
            let done = !page.has_more;
            events.extend(page.events);
            match page.next_cursor {
                Some(next) => cursor = next,
                None => break,
            }
            if done {
                break;
            }
        }
        Ok(events)
    }

    /// Branch choices and loop carry values already committed in this run.
    ///
    /// Branch rows come from `SelectCaseChosen` in the existing journal. Carry
    /// rows come from bound slots on the loop occurrence. Nodes that were not
    /// chosen and slots that were not bound are omitted.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not terminal.
    pub fn control_facts(&self, run_id: &str) -> Result<ControlFacts, CompositionError> {
        let document = &self.record(run_id)?.document;
        let store = &self.terminal(run_id)?.store;
        let lowered = LoweredWorkflow::lower(&document.composition.validate()?)?;
        let mut branches = Vec::new();
        for envelope in store.journal() {
            let EventPayload::SelectCaseChosen {
                occurrence,
                ordinal,
            } = &envelope.payload
            else {
                continue;
            };
            let Some(node_id) = lowered
                .computation_nodes
                .get(&occurrence.plan_op.raw())
                .cloned()
            else {
                continue;
            };
            let child = document.composition.nodes.iter().find_map(|node| {
                let crate::NodeKind::Branch { cases, .. } = &node.kind else {
                    return None;
                };
                if node.id != node_id {
                    return None;
                }
                cases
                    .iter()
                    .find(|case| case.ordinal == *ordinal)
                    .map(|case| case.child.clone())
            });
            branches.push(BranchChoice {
                node_id,
                ordinal: *ordinal,
                child,
                occurrence: occurrence.key(),
            });
        }
        let mut carries = Vec::new();
        for (key, slot) in &lowered.output_slots {
            let Some((node_id, port)) = key.rsplit_once('#') else {
                continue;
            };
            if port != "item" && port != "local" {
                continue;
            }
            if !lowered
                .computation_nodes
                .values()
                .any(|node| node == node_id)
            {
                continue;
            }
            for instance in store.state().instances.values() {
                let Some(value) = store
                    .state()
                    .values
                    .get(&instance.occurrence.key())
                    .and_then(|bindings| bindings.get(slot))
                    .and_then(string_fact)
                else {
                    continue;
                };
                carries.push(LoopCarry {
                    node_id: node_id.to_owned(),
                    port: port.to_owned(),
                    value,
                    occurrence: instance.occurrence.key(),
                });
            }
        }
        Ok(ControlFacts { branches, carries })
    }

    /// Reducer-bound outputs and declared workflow results for one run.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not terminal.
    pub fn outputs(
        &self,
        run_id: &str,
    ) -> Result<(&[BoundOutput], &[WorkflowResult]), CompositionError> {
        let terminal = self.terminal(run_id)?;
        Ok((
            terminal.report.outputs.as_slice(),
            terminal.report.workflow_results.as_slice(),
        ))
    }

    /// Failure observations for one run. A successful run returns empty rows.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not started.
    pub fn errors(&self, run_id: &str) -> Result<RunErrorView, CompositionError> {
        let store = self.started_store(run_id)?;
        let (terminal, invocations) = match &self.record(run_id)?.lifecycle {
            RunLifecycle::Terminal(terminal) => (
                terminal.report.workflow_outcome.clone(),
                Some(terminal.report.invocations.clone()),
            ),
            _ => (
                store
                    .state()
                    .workflow_outcome
                    .map(|outcome| outcome.as_str().to_owned()),
                None,
            ),
        };
        let failed_attempts = invocations
            .unwrap_or_default()
            .into_iter()
            .filter(|call| call.outcome == "failed")
            .map(|call| FailedAttemptView {
                node_id: call.node_id,
                component: call.component,
                role: call.role.to_owned(),
                attempt: call.attempt,
                failure: call.failure,
            })
            .collect();
        let mut instance_failures = Vec::new();
        for instance in store.state().instances.values() {
            if let Some(failure_type) = &instance.failure_type {
                instance_failures.push((instance.occurrence.key(), failure_type.clone()));
            }
        }
        let recovery_error = match &self.record(run_id)?.lifecycle {
            RunLifecycle::Terminal(terminal) => terminal.report.recovery_error.clone(),
            _ => None,
        };
        Ok(RunErrorView {
            terminal,
            failed_attempts,
            recovery_error,
            instance_failures,
        })
    }

    /// Cancellation observations for one run.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not started.
    pub fn cancellation(&self, run_id: &str) -> Result<CancelView, CompositionError> {
        let store = self.started_store(run_id)?;
        let cancel_event_in_journal = store
            .journal()
            .iter()
            .any(|envelope| envelope.event_type == "RunCancelRequested");
        let terminal_cancelled = store
            .state()
            .workflow_outcome
            .is_some_and(|outcome| outcome == TerminalOutcome::Cancelled);
        Ok(CancelView {
            cancel_requested: store.state().cancel_requested,
            terminal_cancelled,
            cancel_event_in_journal,
        })
    }

    /// Live budget observation and refusal ledger for one started run.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not yet started.
    pub fn budget_view(&self, run_id: &str) -> Result<BudgetView, CompositionError> {
        let record = self.record(run_id)?;
        match &record.lifecycle {
            RunLifecycle::Prepared(_) => Err(CompositionError::new(
                "run_not_started",
                format!("run {run_id} is admitted but not started; it has no budget view"),
            )),
            RunLifecycle::Running(running) => Ok(BudgetView {
                observation: running.driver.observation(),
                refusals: running.driver.refusals().to_vec(),
            }),
            RunLifecycle::Terminal(terminal) => Ok(BudgetView {
                observation: crate::harness::observe_budget(
                    terminal.snapshot.max_task_attempts,
                    &terminal.report,
                    &self.instances(run_id)?,
                )
                .into(),
                refusals: terminal.report.budget_refusals.clone(),
            }),
            RunLifecycle::CommitBlocked(blocked) => Ok(BudgetView {
                observation: blocked.driver.observation(),
                refusals: blocked.driver.refusals().to_vec(),
            }),
        }
    }

    /// Read-only Skill turn/cap evidence for a live or CommitBlocked Run.
    /// Recovered values are reconstructed from every committed before/after state.
    pub(crate) fn skill_usage_view(
        &self,
        run_id: &str,
    ) -> Result<SkillUsageView, CompositionError> {
        let record = self.record(run_id)?;
        match &record.lifecycle {
            RunLifecycle::Running(running) => Ok((
                running.driver.skill_turn_usage(),
                running.driver.skill_occurrence_turn_usage(),
                running.driver.skill_turn_cap_paths(),
            )),
            RunLifecycle::CommitBlocked(blocked) => Ok((
                blocked.driver.skill_turn_usage(),
                blocked.driver.skill_occurrence_turn_usage(),
                blocked.driver.skill_turn_cap_paths(),
            )),
            RunLifecycle::Prepared(_) | RunLifecycle::Terminal(_) => Err(CompositionError::new(
                "run_not_running",
                "Skill usage view requires a live or CommitBlocked Run",
            )),
        }
    }

    /// Re-interprets the recorded journal through full replay without a
    /// handler. The stored document is re-lowered and re-admitted first, and
    /// the rebuilt PlanCore digest must equal the sealed snapshot before the
    /// journal is replayed.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown/not terminal, the document
    /// no longer compiles to the sealed plan, or replay fails closed.
    pub fn replay_recorded(&self, run_id: &str) -> Result<RecordedReplay, CompositionError> {
        let terminal = self.terminal(run_id)?;
        let record = self.record(run_id)?;
        let live_projection_hex = terminal.report.live_projection_hex.clone();
        let recovered = self.replay_stored_document(record, terminal)?;
        let replay_projection = SemanticStateProjection::of(&recovered.state);
        let replay_projection_hex = hex_bytes(&replay_projection.digest());
        let matches = replay_projection_hex == live_projection_hex;
        Ok(RecordedReplay {
            run_id: run_id.to_owned(),
            source: "recorded_journal",
            handler_calls: 0,
            live_projection_hex,
            replay_projection_hex,
            matches,
            error: if matches {
                None
            } else {
                Some(
                    "recorded replay projection disagrees with the live committed projection"
                        .to_owned(),
                )
            },
            unprocessed: recovered.unprocessed,
        })
    }

    /// The full execution report captured at run time.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not terminal.
    pub fn report(&self, run_id: &str) -> Result<&RunReport, CompositionError> {
        Ok(&self.terminal(run_id)?.report)
    }

    /// The admission identity snapshot (digests, revisions and attempt budget)
    /// bound when the run was prepared.
    ///
    /// # Errors
    /// [`CompositionError`] when the run id is unknown.
    pub fn admission_snapshot(&self, run_id: &str) -> Result<AdmissionSnapshot, CompositionError> {
        let record = self.record(run_id)?;
        Ok(Self::snapshot_of(record))
    }

    /// Round29 read-only durable status of one run. Live for running and
    /// terminal runs in this repository; refused for runs that never had
    /// durable persistence enabled.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or holds no durable
    /// store.
    pub fn durable_status(&self, run_id: &str) -> Result<DurableStoreStatus, CompositionError> {
        Ok(self.durable_of(run_id)?.status())
    }

    /// Round29 durable facts of one run, in stream order.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or holds no durable
    /// store.
    pub fn durable_facts(&self, run_id: &str) -> Result<Vec<RecoveredFact>, CompositionError> {
        Ok(self.durable_of(run_id)?.facts().to_vec())
    }

    /// Round30: the CommitBlocked reason of one run, when the run is in the
    /// commit-blocked lifecycle (`code`, `detail`). `None` for runs that are
    /// prepared, running or terminal.
    ///
    /// # Errors
    /// [`CompositionError`] when the run id is unknown.
    pub fn commit_block_of(
        &self,
        run_id: &str,
    ) -> Result<Option<(String, String)>, CompositionError> {
        let record = self.record(run_id)?;
        Ok(match &record.lifecycle {
            RunLifecycle::CommitBlocked(blocked) => {
                Some((blocked.reason_code.clone(), blocked.reason_detail.clone()))
            }
            _ => None,
        })
    }

    /// Round30: the checkpoint-mirror refusal recorded at finalize, when one
    /// occurred (`code`, `detail`). A terminal run with this set keeps its
    /// full committed evidence but its durable checkpoint binding is absent.
    ///
    /// # Errors
    /// [`CompositionError`] when the run id is unknown.
    pub fn durable_block_of(
        &self,
        run_id: &str,
    ) -> Result<Option<(String, String)>, CompositionError> {
        let record = self.record(run_id)?;
        Ok(match &record.lifecycle {
            RunLifecycle::Terminal(terminal) => terminal.durable_block.clone(),
            _ => None,
        })
    }

    /// Records one authorization-consumption entry in the run's durable
    /// ledger. Explicit caller-driven bookkeeping; ordinary observation never
    /// touches this.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown, holds no durable store,
    /// or the ledger refuses the entry.
    pub fn record_durable_resource(
        &mut self,
        run_id: &str,
        entry: &DurableResourceEntry,
    ) -> Result<DurableFactReceipt, CompositionError> {
        let record = self
            .runs
            .get_mut(run_id)
            .ok_or_else(|| unknown_run(run_id))?;
        let durable = Self::durable_mut(record)?;
        durable
            .record_resource(entry)
            .map_err(DurableRunError::into_composition_error)
    }

    /// Records one effect dispatch/receipt fact in the run's durable store.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown, holds no durable store,
    /// or the store refuses the entry.
    pub fn record_durable_effect(
        &mut self,
        run_id: &str,
        entry: &DurableEffectEntry,
    ) -> Result<DurableFactReceipt, CompositionError> {
        let record = self
            .runs
            .get_mut(run_id)
            .ok_or_else(|| unknown_run(run_id))?;
        let durable = Self::durable_mut(record)?;
        durable
            .record_effect(entry)
            .map_err(DurableRunError::into_composition_error)
    }

    /// Opens a fresh read-only view of one run's durable store directly from
    /// disk through the protected bootstrap. This never invokes a handler,
    /// never starts a worker and never re-executes business logic; when the
    /// run has no committed store yet it is refused. Cross-process execution
    /// restore stays BLOCKED regardless of what the view contains.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or the store cannot be
    /// opened read-only.
    pub fn open_durable_view(&self, run_id: &str) -> Result<DurableRunView, CompositionError> {
        let root = self.durable_root.as_ref().ok_or_else(|| {
            CompositionError::new(
                "durable_not_enabled",
                "this repository has no durable store root enabled",
            )
        })?;
        let binding = self.durable_binding_for(run_id)?;
        DurableRunStore::open_view(root, &binding).map_err(DurableRunError::into_composition_error)
    }

    /// The durable binding for one run (current identity facts).
    fn durable_binding_for(&self, run_id: &str) -> Result<DurableRunBinding, CompositionError> {
        let record = self.record(run_id)?;
        let snapshot = Self::snapshot_of(record);
        Ok(Self::durable_binding_of(
            run_id,
            &record.workflow_name,
            &snapshot,
            &record.inputs,
        ))
    }

    fn durable_of(&self, run_id: &str) -> Result<&DurableRunStore, CompositionError> {
        let record = self.record(run_id)?;
        Self::durable_ref(record)
    }

    fn durable_ref(record: &RunRecord) -> Result<&DurableRunStore, CompositionError> {
        match &record.lifecycle {
            RunLifecycle::Prepared(_) => Err(CompositionError::new(
                "run_not_started",
                format!(
                    "run {} is admitted but not started; it holds no durable store",
                    record.workflow_name
                ),
            )),
            RunLifecycle::Running(running) => running.durable.as_ref().ok_or_else(|| {
                CompositionError::new(
                    "durable_not_enabled",
                    format!(
                        "run {} started without durable persistence",
                        record.workflow_name
                    ),
                )
            }),
            RunLifecycle::Terminal(terminal) => terminal.durable.as_ref().ok_or_else(|| {
                CompositionError::new(
                    "durable_not_enabled",
                    format!(
                        "run {} finalized without durable persistence",
                        record.workflow_name
                    ),
                )
            }),
            RunLifecycle::CommitBlocked(blocked) => blocked.durable.as_ref().ok_or_else(|| {
                CompositionError::new(
                    "durable_not_enabled",
                    format!(
                        "run {} was commit-blocked without a durable store ({})",
                        record.workflow_name, blocked.reason_code
                    ),
                )
            }),
        }
    }

    fn durable_mut(record: &mut RunRecord) -> Result<&mut DurableRunStore, CompositionError> {
        match &mut record.lifecycle {
            RunLifecycle::Prepared(_) => Err(CompositionError::new(
                "run_not_started",
                "a prepared run holds no durable store",
            )),
            RunLifecycle::Running(running) => running.durable.as_mut().ok_or_else(|| {
                CompositionError::new(
                    "durable_not_enabled",
                    format!(
                        "run {} started without durable persistence",
                        record.workflow_name
                    ),
                )
            }),
            RunLifecycle::Terminal(terminal) => terminal.durable.as_mut().ok_or_else(|| {
                CompositionError::new(
                    "durable_not_enabled",
                    format!(
                        "run {} finalized without durable persistence",
                        record.workflow_name
                    ),
                )
            }),
            RunLifecycle::CommitBlocked(blocked) => blocked.durable.as_mut().ok_or_else(|| {
                CompositionError::new(
                    "durable_not_enabled",
                    format!(
                        "run {} was commit-blocked without a durable store",
                        record.workflow_name
                    ),
                )
            }),
        }
    }

    /// Mirrors every committed turn past the durable mirror cursor as a full
    /// Round30 fact (complete envelopes with payload material, decision
    /// identities, command identities, commit relations), then syncs the
    /// runtime effect facts derived from the driver's own dispatch and
    /// completion evidence. Returns the highest mirrored turn.
    ///
    /// # Errors
    /// [`DurableRunError`] on any backend refusal or continuity violation —
    /// the caller moves the run to CommitBlocked.
    /// Round31 runtime effect authority sync: records `r31.effect_dispatch`
    /// and `r31.effect_receipt` facts derived ONLY from real driver dispatch
    /// and canonical journal close evidence (`TaskAttemptOutcome` /
    /// `TaskAttemptLost`). Every effect fact MUST bind a committed Outbox
    /// `CommandId`; `UNKNOWN` stays `UNKNOWN` and never triggers auto-retry.
    fn sync_runtime_effect_facts_r31(
        durable: &mut DurableRunStore,
        driver: &RunDriver<Box<dyn InvocationHandler>>,
    ) -> Result<(), DurableRunError> {
        let store = driver.store();
        let run_id = store.run().run_id.clone();
        let epoch = store.run().epoch.0;
        // Adapter seals already recorded in r31 dispatch facts, by invocation id.
        let mut sealed: BTreeMap<String, (String, String, String)> = BTreeMap::new();
        for fact in durable.facts() {
            if fact.fact_kind != crate::durable_run::FACT_KIND_R31_EFFECT_DISPATCH {
                continue;
            }
            if let Ok(parsed) = parse_r31_effect(&fact.material) {
                sealed.insert(
                    parsed.invocation_id,
                    (
                        parsed.adapter_id,
                        parsed.implementation_digest,
                        parsed.profile_digest,
                    ),
                );
            }
        }
        // Dispatch facts from live pending dispatches (full adapter seal +
        // committed outbox command id + outbox state).
        for view in driver.pending_effects() {
            let Some((command_id_hex, outbox_state)) =
                store
                    .outbox()
                    .entries
                    .values()
                    .find_map(|entry| match &entry.payload {
                        CommandPayload::ScheduleTaskAttempt {
                            occurrence,
                            attempt,
                        } if occurrence.key() == view.occurrence && *attempt == view.attempt => {
                            Some((entry.command_id.hex(), outbox_state_token(entry.state)))
                        }
                        _ => None,
                    })
            else {
                return Err(DurableRunError::FactContinuity(format!(
                    "pending effect {} lacks a committed outbox ScheduleTaskAttempt command",
                    view.invocation_id
                )));
            };
            let fact = DurableEffectRuntimeFactR31 {
                phase: "dispatch".to_owned(),
                run_id: run_id.clone(),
                epoch,
                occurrence: view.occurrence.clone(),
                attempt: view.attempt,
                invocation_id: view.invocation_id.clone(),
                request_digest_hex: view.request_digest.clone(),
                adapter_id: view.adapter_id.clone(),
                implementation_digest: view.implementation_digest.clone(),
                profile_digest: view.profile_digest.clone().unwrap_or_default(),
                command_id_hex,
                outbox_state,
                outcome: "PENDING".to_owned(),
                detail: format!("dispatched_turn={}", view.dispatched_turn),
            };
            durable.record_r31_effect(&fact)?;
        }
        // Attempt identity evidence from driver observations.
        let mut attempt_rows: AttemptRowMap = BTreeMap::new();
        for observation in driver.invocations() {
            attempt_rows
                .entry((observation.occurrence.clone(), observation.attempt))
                .or_insert((&observation.node_id, &observation.inputs));
        }
        // Receipt facts from canonical journal close evidence only.
        for envelope in store.journal() {
            let (occurrence_key, attempt, outcome) = match &envelope.payload {
                EventPayload::TaskAttemptOutcome {
                    occurrence,
                    attempt,
                    outcome,
                    ..
                } => (
                    occurrence.key(),
                    *attempt,
                    match outcome {
                        TerminalOutcome::Succeeded => "SUCCEEDED",
                        TerminalOutcome::Failed => "FAILED",
                        TerminalOutcome::Cancelled => "CANCELLED",
                        TerminalOutcome::TimedOut => "TIMED_OUT",
                    },
                ),
                EventPayload::TaskAttemptLost {
                    occurrence,
                    attempt,
                } => (occurrence.key(), *attempt, "UNKNOWN"),
                _ => continue,
            };

            let Some((node_id, inputs)) = attempt_rows.get(&(occurrence_key.clone(), attempt))
            else {
                return Err(DurableRunError::FactContinuity(format!(
                    "journal close at seq {} names attempt {attempt} of {occurrence_key:?} without a driver dispatch record",
                    envelope.journal_seq
                )));
            };
            let invocation_id = crate::adapter::invocation_key(&[
                occurrence_key.as_str(),
                node_id.as_str(),
                &attempt.to_string(),
            ]);
            let Some((command_id_hex, outbox_state)) =
                store
                    .outbox()
                    .entries
                    .values()
                    .find_map(|entry| match &entry.payload {
                        CommandPayload::ScheduleTaskAttempt {
                            occurrence,
                            attempt: command_attempt,
                        } if occurrence.key() == occurrence_key && *command_attempt == attempt => {
                            Some((entry.command_id.hex(), outbox_state_token(entry.state)))
                        }
                        _ => None,
                    })
            else {
                return Err(DurableRunError::FactContinuity(format!(
                    "journal close for {invocation_id} lacks a committed outbox ScheduleTaskAttempt command"
                )));
            };
            let (adapter_id, implementation_digest, profile_digest) = match sealed
                .get(&invocation_id)
            {
                Some((adapter, implementation, profile)) => {
                    (adapter.clone(), implementation.clone(), profile.clone())
                }
                None => (
                    "deterministic-simulator".to_owned(),
                    crate::durable_run::fact_digest(&format!("deterministic-simulator/{node_id}")),
                    String::new(),
                ),
            };
            let fact = DurableEffectRuntimeFactR31 {
                phase: "receipt".to_owned(),
                run_id: run_id.clone(),
                epoch,
                occurrence: occurrence_key,
                attempt,
                invocation_id,
                request_digest_hex: crate::adapter::request_digest(inputs),
                adapter_id,
                implementation_digest,
                profile_digest,
                command_id_hex,
                outbox_state,
                outcome: outcome.to_owned(),
                detail: format!("journal_seq={}", envelope.journal_seq),
            };
            durable.record_r31_effect(&fact)?;
        }
        Ok(())
    }

    /// The durable binding identity for one run: the sealed admission
    /// identity set plus the canonical input-snapshot digest. Historical
    /// bindings only; runtime latest values can never substitute.
    fn durable_binding_of(
        run_id: &str,
        workflow: &str,
        snapshot: &AdmissionSnapshot,
        inputs: &BTreeMap<String, String>,
    ) -> DurableRunBinding {
        DurableRunBinding {
            run_id: run_id.to_owned(),
            plan_digest_hex: snapshot.plan_digest_hex.clone(),
            ir_digest_hex: snapshot.ir_digest_hex.clone(),
            lock_graph_digest_hex: snapshot.lock_graph_digest_hex.clone(),
            reducer_revision: snapshot.reducer_revision.clone(),
            semantics_version: snapshot.semantics_version.clone(),
            workflow: workflow.to_owned(),
            max_task_attempts: snapshot.max_task_attempts,
            component_contract_pins: snapshot.component_contract_pins.clone(),
            resolution_snapshot: snapshot.resolution_snapshot.clone(),
            invocation_policy_digest: snapshot.invocation_policy_digest.clone(),
            inputs_digest_hex: DurableRunBinding::inputs_digest(inputs),
        }
    }

    /// Writes a controlled, read-only evidence record for one terminal run.
    /// It carries journal event names and identity digests, not a restorable
    /// store; `cross_process_restore` is always `false`.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not terminal.
    pub fn export_run_record(&self, run_id: &str) -> Result<String, CompositionError> {
        let terminal = self.terminal(run_id)?;
        let report = &terminal.report;
        let journal = terminal
            .store
            .journal()
            .iter()
            .map(|envelope| {
                serde_json::json!({
                    "seq": envelope.journal_seq,
                    "event": envelope.event_type,
                    "event_key": envelope.event_key,
                    "event_id": envelope.event_id,
                    "epoch": envelope.execution_epoch,
                })
            })
            .collect::<Vec<_>>();
        let instances = self
            .instances(run_id)?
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
        let attempts = self
            .attempts(run_id)?
            .into_iter()
            .map(|view| {
                serde_json::json!({
                    "occurrence": view.occurrence,
                    "attempt": view.attempt,
                    "phase": view.phase,
                })
            })
            .collect::<Vec<_>>();
        let invocations = report
            .invocations
            .iter()
            .map(|call| {
                serde_json::json!({
                    "node_id": call.node_id,
                    "component": call.component,
                    "role": call.role,
                    "attempt": call.attempt,
                    "outcome": call.outcome,
                    "failure": call.failure,
                })
            })
            .collect::<Vec<_>>();
        let outputs = report
            .outputs
            .iter()
            .map(|output| {
                serde_json::json!({
                    "node_id": output.node_id,
                    "occurrence": output.occurrence,
                    "slot": output.slot,
                    "value": output.value,
                })
            })
            .collect::<Vec<_>>();
        let workflow_results = report
            .workflow_results
            .iter()
            .map(|result| {
                serde_json::json!({
                    "name": result.name,
                    "value": result.value,
                    "error": result.error,
                    "replay_value": result.replay_value,
                })
            })
            .collect::<Vec<_>>();
        let refusals = report
            .budget_refusals
            .iter()
            .map(|refusal| {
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
            })
            .collect::<Vec<_>>();
        let record = serde_json::json!({
            "format": RUN_RECORD_FORMAT,
            "format_version": RUN_RECORD_FORMAT_VERSION,
            "scope": RUN_STORE_SCOPE,
            "cross_process_restore": false,
            "run_id": run_id,
            "execution_epoch": 0,
            "workflow": self.record(run_id)?.workflow_name,
            "status": "terminal",
            "inputs": self.record(run_id)?.inputs,
            "admission": {
                "plan_digest_hex": terminal.snapshot.plan_digest_hex,
                "ir_digest_hex": terminal.snapshot.ir_digest_hex,
                "lock_graph_digest_hex": terminal.snapshot.lock_graph_digest_hex,
                "reducer_revision": terminal.snapshot.reducer_revision,
                "semantics_version": terminal.snapshot.semantics_version,
                "max_task_attempts": terminal.snapshot.max_task_attempts,
                "component_contract_pins": terminal.snapshot.component_contract_pins,
                "resolution_snapshot": terminal.snapshot.resolution_snapshot,
            },
            "terminal": report.workflow_outcome,
            "journal": journal,
            "instances": instances,
            "attempts": attempts,
            "invocations": invocations,
            "outputs": outputs,
            "workflow_results": workflow_results,
            "budget_limits": report.budget_limits.to_json(),
            "budget_refusals": refusals,
            "recovery_matches": report.recovery_matches,
            "live_projection_hex": report.live_projection_hex,
            "replay_projection_hex": report.replay_projection_hex,
            "tail_replay_verified": report.tail_replay_verified,
            "tail_scope": report.tail_scope,
            "non_claims": [
                "in_process_store_model: stores are released when the process exits",
                "this export is read-only evidence, not a restorable checkpoint",
                "cross_process_checkpoint_restore=blocked",
                "simulated local components, not a production agent platform",
            ],
            "release": "RELEASE_BLOCKED",
        });
        Ok(record.to_string())
    }

    /// Writes a full, read-only replay bundle for one terminal run. Unlike
    /// [`RunRepository::export_run_record`] (a summary with event names and
    /// digests) the bundle carries every journal envelope's payload and
    /// integrity digests, the full document and the sealed admission, so a
    /// fresh process can verify it without invoking a handler or rebuilding
    /// a store. Cross-process restore remains blocked and is never claimed.
    ///
    /// # Errors
    /// [`CompositionError`] when the run is unknown or not terminal.
    pub fn export_replay_bundle(&self, run_id: &str) -> Result<String, CompositionError> {
        let record = self.record(run_id)?;
        let terminal = self.terminal(run_id)?;
        Ok(crate::bundle::bundle_json(record, terminal))
    }

    /// Re-lowers and re-admits the stored document, then re-interprets the
    /// run's recorded journal through full replay. The rebuilt PlanCore digest
    /// must equal the sealed snapshot before the journal is replayed.
    fn replay_stored_document(
        &self,
        record: &RunRecord,
        terminal: &TerminalRecord,
    ) -> Result<af_durability::recovery::RecoveryOutcome, CompositionError> {
        let validated = record.document.composition.validate()?;
        let lowered = crate::LoweredWorkflow::lower(&validated)?;
        let readmission = crate::admit_execution(&self.world, &lowered)?;
        if readmission.plan_digest_hex() != terminal.snapshot.plan_digest_hex {
            return Err(CompositionError::new(
                "recorded_replay_rejected",
                "the stored document no longer compiles to the sealed PlanCore digest",
            ));
        }
        if readmission.reducer_revision() != terminal.snapshot.reducer_revision
            || readmission.semantics_version() != terminal.snapshot.semantics_version
        {
            return Err(CompositionError::new(
                "recorded_replay_rejected",
                "rebuilt admission changed the reducer revision or semantics version",
            ));
        }
        let plan = ReferencePlanInput::new(
            &lowered.document,
            &self.world.schemas,
            ReferenceProfile {
                semantics_version: terminal.snapshot.semantics_version.clone(),
                max_task_attempts: terminal.snapshot.max_task_attempts,
            },
        )
        .map_err(|error| CompositionError::new("plan_input_rejected", error.to_string()))?;
        full_replay(&terminal.store, &plan)
            .map_err(|error| CompositionError::new("recorded_replay_rejected", error.to_string()))
    }

    fn ensure_open(&self) -> Result<(), CompositionError> {
        if self.closed {
            return Err(CompositionError::new(
                "repository_closed",
                "the run repository was shut down; no new runs are admitted",
            ));
        }
        Ok(())
    }

    fn mint_run_id(&mut self, workflow_name: &str) -> String {
        self.sequence += 1;
        let slug: String = workflow_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        let slug = slug.trim_matches('-');
        let slug = if slug.is_empty() { "workflow" } else { slug };
        format!("run-{slug}-{:04}", self.sequence)
    }

    fn record(&self, run_id: &str) -> Result<&RunRecord, CompositionError> {
        self.runs.get(run_id).ok_or_else(|| unknown_run(run_id))
    }

    fn started_store(&self, run_id: &str) -> Result<&DurabilityStore, CompositionError> {
        let record = self.record(run_id)?;
        match &record.lifecycle {
            RunLifecycle::Prepared(_) => Err(CompositionError::new(
                "run_not_started",
                format!("run {run_id} is admitted but not started; it has no journal"),
            )),
            RunLifecycle::Running(running) => Ok(running.driver.store()),
            RunLifecycle::Terminal(terminal) => Ok(&terminal.store),
            RunLifecycle::CommitBlocked(blocked) => Ok(blocked.driver.store()),
        }
    }

    fn terminal(&self, run_id: &str) -> Result<&TerminalRecord, CompositionError> {
        let record = self.record(run_id)?;
        match &record.lifecycle {
            RunLifecycle::Prepared(_) => Err(CompositionError::new(
                "run_not_started",
                format!("run {run_id} is admitted but not started; it has no journal"),
            )),
            RunLifecycle::Running(_) => Err(CompositionError::new(
                "run_not_terminal",
                format!("run {run_id} is still running; finalize it before terminal queries"),
            )),
            RunLifecycle::CommitBlocked(blocked) => Err(CompositionError::new(
                "run_commit_blocked",
                format!(
                    "run {run_id} is commit-blocked ({}); no terminal evidence is published",
                    blocked.reason_code
                ),
            )),
            RunLifecycle::Terminal(terminal) => Ok(terminal),
        }
    }

    fn snapshot_of(record: &RunRecord) -> AdmissionSnapshot {
        match &record.lifecycle {
            RunLifecycle::Prepared(prepared) => snapshot_of_admission(&prepared.admission),
            RunLifecycle::Running(running) => running.snapshot.clone(),
            RunLifecycle::Terminal(terminal) => terminal.snapshot.clone(),
            RunLifecycle::CommitBlocked(blocked) => blocked.snapshot.clone(),
        }
    }
}

fn snapshot_of_admission(admission: &crate::ExecutionAdmission) -> AdmissionSnapshot {
    AdmissionSnapshot {
        plan_digest_hex: admission.plan_digest_hex().to_owned(),
        ir_digest_hex: admission.ir_digest_hex().to_owned(),
        lock_graph_digest_hex: admission.lock_graph_digest_hex().to_owned(),
        reducer_revision: admission.reducer_revision().to_owned(),
        semantics_version: admission.semantics_version().to_owned(),
        max_task_attempts: admission.max_task_attempts(),
        component_contract_pins: admission.component_contract_pins().to_vec(),
        resolution_snapshot: admission.resolution_snapshot().to_owned(),
        invocation_policy_digest: admission.invocation_policy_digest().to_owned(),
    }
}

fn lifecycle_status(lifecycle: &RunLifecycle) -> &'static str {
    match lifecycle {
        RunLifecycle::Prepared(_) => "prepared",
        RunLifecycle::Running(_) => "running",
        RunLifecycle::Terminal(_) => "terminal",
        RunLifecycle::CommitBlocked(_) => "commit_blocked",
    }
}

fn unknown_run(run_id: &str) -> CompositionError {
    CompositionError::new(
        "unknown_run",
        format!("run {run_id} is not bound in this session"),
    )
}

fn value_token(value: &af_core::Value) -> String {
    format!("{value:?}")
}

fn opcode_token(kind: &InstanceKind) -> &'static str {
    match kind {
        InstanceKind::Invoke(_) => "invoke",
        InstanceKind::Await(_) => "await",
        InstanceKind::CallSubflow(_) => "call_subflow",
        InstanceKind::Sequence(_) => "sequence",
        InstanceKind::Select(_) => "select",
        InstanceKind::Parallel(_) => "parallel",
        InstanceKind::Race(_) => "race",
        InstanceKind::Iterate(_) => "iterate",
        InstanceKind::Retry(_) => "retry",
        InstanceKind::Timeout(_) => "timeout",
        InstanceKind::Handle(_) => "handle",
        InstanceKind::Scope => "scope",
        InstanceKind::CompensationScope(_) => "compensation_scope",
    }
}

fn attempt_phase_token(phase: AttemptPhase) -> &'static str {
    match phase {
        AttemptPhase::ScheduleRequested => "schedule_requested",
        AttemptPhase::Started => "started",
        AttemptPhase::CancelRequested => "cancel_requested",
        AttemptPhase::Terminal => "terminal",
    }
}

fn string_fact(value: &af_core::Value) -> Option<String> {
    match value {
        af_core::Value::String(text) => Some(text.clone()),
        af_core::Value::Int64(number) => Some(number.to_string()),
        af_core::Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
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

/// Resolves the committed turn a checkpoint anchors: the committed turn
/// whose processed seq and projection digest both match the checkpoint
/// closure. Returns 0 when no committed turn matches (the checkpoint is then
/// refused by the v2 binding validation, never guessed).
fn resolve_checkpoint_turn(store: &DurabilityStore, processed: u64, digest: &[u8; 32]) -> u64 {
    store
        .turn_records()
        .filter(|turn| turn.processed_seq == processed && &turn.state_projection_digest == digest)
        .map(|turn| turn.turn.turn_no)
        .min()
        .unwrap_or(0)
}
