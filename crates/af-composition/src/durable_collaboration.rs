//! Round34 Durable Multi-Agent Collaboration Coordination Store.
//!
//! Backed by the existing P41/P35/P43/P36 `af-audit-runtime` Store Authority
//! under `AF-R34-DURABLE-COLLABORATION-GRANT-001`.
//!
//! Transaction boundaries are explicit and non-overlapping:
//! 1. **Collaboration Coordination Store** (this module): owns collaboration
//!    definition/binding pins, owner generation & fence, control-tree positions,
//!    deterministic delegation intents/bindings, reservation/settlement facts,
//!    and waiting/blocked/cancel/cleanup/terminal status.
//! 2. **Per-Child Run Store** (`DurableRunStore` under `approved/runs/<run_id>`):
//!    remains the sole authority for each child Run's compiled plan, admission,
//!    journal events, turns, checkpoints, R32 owner/release, and R32 effects.
//!    This layer never duplicates Run journals as mutable business state.
//! 3. **Shared Resource Authority** (`DurableSharedBudgetStore` under
//!    `approved/_shared_profile_budget_r34/<outer_key>`): owns cross-Agent,
//!    cross-Run, and cross-Session pre-execution Profile budget reservations,
//!    dispatches, unknowns, releases, and settlements.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, DurableTransactionError, LocalDurableTransactionStore,
    VerifiedLocalBootstrapSession, VerifiedLocalStoreAuthority, resolve_local_store_authority,
};
use af_audit_runtime::evidence::PrimaryEvidenceRef;
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::AuditRecordCore;
use serde_json::{Value, json};

use crate::durable_codec::{FrameReader, FrameWriter};
use crate::durable_run::{
    DURABLE_INITIAL_EPOCH, DURABLE_OWNER_IDENTITY, DURABLE_SUPERVISOR, FACT_RECORD_TYPE,
    fact_digest,
};
use crate::durable_takeover::{
    HostRootClass, R32HostAuthority, R34_GRANT_ID, verify_round34_owner_grant,
};
use crate::error::CompositionError;

pub const COLLAB_STORE_LEAF: &str = "_collaborations_r34";
pub const COLLAB_CODEC_VERSION: &str = "r34.collab.v1";
pub const MAX_DURABLE_COLLAB_AGENTS: usize = 4;
pub const MAX_DURABLE_COLLAB_CHILD_RUNS: usize = 8;
const COLLAB_FACT_PREFIX: &str = "r34.collab.";

fn collab_error(code: &'static str, detail: impl Into<String>) -> CompositionError {
    CompositionError::new(code, detail)
}

fn process_store_mutex(canonical_root: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let table = LOCKS.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut guard = table
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(
        guard
            .entry(canonical_root.to_path_buf())
            .or_insert_with(|| Arc::new(Mutex::new(()))),
    )
}

/// Deterministic fault injection hooks for verifying every delegation and
/// settlement persistence boundary without duplicating child Runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollabFaultPoint {
    /// Fail right after persisting `CollabDelegationFact`, BEFORE creating the
    /// child R32 Run.
    BeforeChildCreate,
    /// Fail right after creating the child R32 Run on disk, BEFORE persisting
    /// `CollabDelegationBoundFact` and updating coordination projection.
    AfterChildCreateBeforeBind,
    /// Fail right after the child R32 Run reaches terminal on disk, BEFORE
    /// recording `CollabSettlementFact` or consuming the result.
    AfterChildTerminalBeforeSettlement,
    /// Fail right after recording `CollabSettlementFact` (budget settled),
    /// BEFORE publishing the updated `CollabControlSnapshotFact`.
    AfterSettlementBeforeStepPublish,
    /// Fail before closing a nonterminal child owner during safe hibernation.
    BeforeChildClose,
    /// Fail after recovery ownership acquisition, before the control snapshot commit.
    AfterOwnershipBeforeSnapshotCommit,
}

impl CollabFaultPoint {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "before_child_create" => Some(Self::BeforeChildCreate),
            "after_child_create_before_bind" => Some(Self::AfterChildCreateBeforeBind),
            "after_child_terminal_before_settlement" => {
                Some(Self::AfterChildTerminalBeforeSettlement)
            }
            "after_settlement_before_step_publish" => Some(Self::AfterSettlementBeforeStepPublish),
            "before_child_close" => Some(Self::BeforeChildClose),
            "after_ownership_before_snapshot_commit" => {
                Some(Self::AfterOwnershipBeforeSnapshotCommit)
            }
            _ => None,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BeforeChildCreate => "before_child_create",
            Self::AfterChildCreateBeforeBind => "after_child_create_before_bind",
            Self::AfterChildTerminalBeforeSettlement => "after_child_terminal_before_settlement",
            Self::AfterSettlementBeforeStepPublish => "after_settlement_before_step_publish",
            Self::BeforeChildClose => "before_child_close",
            Self::AfterOwnershipBeforeSnapshotCommit => "after_ownership_before_snapshot_commit",
        }
    }
}

/// Stable deterministic delegation identity bound to exact instance, execution,
/// step/task, attempt, and submission sequence.
#[must_use]
pub fn deterministic_delegation_id(
    instance_id: &str,
    execution_id: &str,
    task_id: &str,
    attempt_no: usize,
    submission_seq: u64,
) -> String {
    let key = fact_digest(&format!(
        "agentflow.r34.delegation\x1f{instance_id}\x1f{execution_id}\x1f{task_id}\x1f{attempt_no}\x1f{submission_seq}"
    ));
    format!("del-{}-a{attempt_no}-s{submission_seq}", &key[..16])
}

/// Stable deterministic child Run ID bound strictly to outer scope and
/// delegation identity, so retrying or recovering the same delegation can never
/// mint a second duplicate business Run.
#[must_use]
pub fn deterministic_child_run_id(
    outer_session: &str,
    project: &str,
    instance_id: &str,
    execution_id: &str,
    delegation_id: &str,
) -> String {
    let key = fact_digest(&format!(
        "agentflow.r34.child-run\x1f{outer_session}\x1f{project}\x1f{instance_id}\x1f{execution_id}\x1f{delegation_id}"
    ));
    format!("crun-{}", &key[..24])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedCollabAgent {
    pub node: String,
    pub definition_id: String,
    pub definition_version: String,
    pub definition_digest: String,
    pub instance_id: String,
    pub adapter_snapshot_digest: String,
    pub capabilities: Vec<String>,
}

impl PinnedCollabAgent {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "node": self.node,
            "definition_id": self.definition_id,
            "definition_version": self.definition_version,
            "definition_digest": self.definition_digest,
            "instance_id": self.instance_id,
            "adapter_snapshot_digest": self.adapter_snapshot_digest,
            "capabilities": self.capabilities,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let s = |k: &str| {
            value[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        let capabilities = value["capabilities"]
            .as_array()
            .ok_or_else(|| collab_error("r34_collab_fact_invalid", "capabilities must be array"))?
            .iter()
            .map(|v| {
                v.as_str().map(str::to_owned).ok_or_else(|| {
                    collab_error("r34_collab_fact_invalid", "capability must be string")
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            node: s("node")?,
            definition_id: s("definition_id")?,
            definition_version: s("definition_version")?,
            definition_digest: s("definition_digest")?,
            instance_id: s("instance_id")?,
            adapter_snapshot_digest: s("adapter_snapshot_digest")?,
            capabilities,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabSealFact {
    pub instance_id: String,
    pub execution_id: String,
    pub outer_session: String,
    pub project: String,
    pub approved_root_digest: String,
    pub grant_id: String,
    pub document_canonical_json: String,
    pub document_digest: String,
    pub binding_digest: String,
    pub bound_agents: Vec<PinnedCollabAgent>,
    pub max_agents: usize,
    pub max_child_runs: usize,
}

impl CollabSealFact {
    #[must_use]
    pub fn digest(&self) -> String {
        fact_digest(&self.to_json().to_string())
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "instance_id": self.instance_id,
            "execution_id": self.execution_id,
            "outer_session": self.outer_session,
            "project": self.project,
            "approved_root_digest": self.approved_root_digest,
            "grant_id": self.grant_id,
            "document_canonical_json": self.document_canonical_json,
            "document_digest": self.document_digest,
            "binding_digest": self.binding_digest,
            "bound_agents": self.bound_agents.iter().map(PinnedCollabAgent::to_json).collect::<Vec<_>>(),
            "max_agents": self.max_agents,
            "max_child_runs": self.max_child_runs,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let s = |k: &str| {
            value[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        let bound_agents = value["bound_agents"]
            .as_array()
            .ok_or_else(|| collab_error("r34_collab_fact_invalid", "bound_agents must be array"))?
            .iter()
            .map(PinnedCollabAgent::from_json)
            .collect::<Result<Vec<_>, _>>()?;
        let max_agents = usize::try_from(
            value["max_agents"]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", "max_agents"))?,
        )
        .map_err(|_| collab_error("r34_collab_fact_invalid", "max_agents overflow"))?;
        let max_child_runs = usize::try_from(
            value["max_child_runs"]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", "max_child_runs"))?,
        )
        .map_err(|_| collab_error("r34_collab_fact_invalid", "max_child_runs overflow"))?;
        Ok(Self {
            instance_id: s("instance_id")?,
            execution_id: s("execution_id")?,
            outer_session: s("outer_session")?,
            project: s("project")?,
            approved_root_digest: s("approved_root_digest")?,
            grant_id: s("grant_id")?,
            document_canonical_json: s("document_canonical_json")?,
            document_digest: s("document_digest")?,
            binding_digest: s("binding_digest")?,
            bound_agents,
            max_agents,
            max_child_runs,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabOwnerFact {
    pub instance_id: String,
    pub owner_generation: u64,
    pub owner_id: String,
    pub process_id: u32,
    pub previous_owner_generation: u64,
    pub previous_owner_id: Option<String>,
    pub previous_release_digest: Option<String>,
    pub old_exit_pid: Option<u32>,
    pub old_exit_code: Option<i32>,
    pub fence_digest: String,
}

impl CollabOwnerFact {
    #[must_use]
    pub fn digest(&self) -> String {
        fact_digest(&self.to_json().to_string())
    }

    #[must_use]
    pub fn compute_fence(
        instance_id: &str,
        owner_generation: u64,
        owner_id: &str,
        process_id: u32,
        previous_release_digest: Option<&str>,
    ) -> String {
        fact_digest(&format!(
            "agentflow.r34.collab-fence\x1f{instance_id}\x1f{owner_generation}\x1f{owner_id}\x1f{process_id}\x1f{}",
            previous_release_digest.unwrap_or("initial")
        ))
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "instance_id": self.instance_id,
            "owner_generation": self.owner_generation,
            "owner_id": self.owner_id,
            "process_id": self.process_id,
            "previous_owner_generation": self.previous_owner_generation,
            "previous_owner_id": self.previous_owner_id,
            "previous_release_digest": self.previous_release_digest,
            "old_exit_pid": self.old_exit_pid,
            "old_exit_code": self.old_exit_code,
            "fence_digest": self.fence_digest,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let s = |k: &str| {
            value[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        let opt_s = |k: &str| {
            if value[k].is_null() {
                Ok(None)
            } else {
                s(k).map(Some)
            }
        };
        let process_id = u32::try_from(
            value["process_id"]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", "process_id"))?,
        )
        .map_err(|_| collab_error("r34_collab_fact_invalid", "process_id overflow"))?;
        let old_exit_pid = if value["old_exit_pid"].is_null() {
            None
        } else {
            Some(
                u32::try_from(
                    value["old_exit_pid"]
                        .as_u64()
                        .ok_or_else(|| collab_error("r34_collab_fact_invalid", "old_exit_pid"))?,
                )
                .map_err(|_| collab_error("r34_collab_fact_invalid", "old_exit_pid overflow"))?,
            )
        };
        let old_exit_code = if value["old_exit_code"].is_null() {
            None
        } else {
            Some(
                i32::try_from(
                    value["old_exit_code"]
                        .as_i64()
                        .ok_or_else(|| collab_error("r34_collab_fact_invalid", "old_exit_code"))?,
                )
                .map_err(|_| collab_error("r34_collab_fact_invalid", "old_exit_code overflow"))?,
            )
        };
        Ok(Self {
            instance_id: s("instance_id")?,
            owner_generation: value["owner_generation"]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", "owner_generation"))?,
            owner_id: s("owner_id")?,
            process_id,
            previous_owner_generation: value["previous_owner_generation"].as_u64().ok_or_else(
                || collab_error("r34_collab_fact_invalid", "previous_owner_generation"),
            )?,
            previous_owner_id: opt_s("previous_owner_id")?,
            previous_release_digest: opt_s("previous_release_digest")?,
            old_exit_pid,
            old_exit_code,
            fence_digest: s("fence_digest")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabOwnerReleaseFact {
    pub instance_id: String,
    pub owner_generation: u64,
    pub owner_id: String,
    pub release_reason: String,
    pub safe_point_revision: u64,
    pub child_run_states: Value,
}

impl CollabOwnerReleaseFact {
    #[must_use]
    pub fn digest(&self) -> String {
        fact_digest(&self.to_json().to_string())
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "instance_id": self.instance_id,
            "owner_generation": self.owner_generation,
            "owner_id": self.owner_id,
            "release_reason": self.release_reason,
            "safe_point_revision": self.safe_point_revision,
            "child_run_states": self.child_run_states,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let s = |k: &str| {
            value[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        Ok(Self {
            instance_id: s("instance_id")?,
            owner_generation: value["owner_generation"]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", "owner_generation"))?,
            owner_id: s("owner_id")?,
            release_reason: s("release_reason")?,
            safe_point_revision: value["safe_point_revision"]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", "safe_point_revision"))?,
            child_run_states: value["child_run_states"].clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabDelegationFact {
    pub delegation_id: String,
    pub instance_id: String,
    pub parent_run_id: Option<String>,
    pub step_id: String,
    pub task_id: String,
    pub node: String,
    pub role: String,
    pub attempt_no: usize,
    pub submission_seq: u64,
    pub target_instance_id: String,
    pub target_session_id: String,
    pub child_run_id: String,
    pub reservation_id: String,
    pub depth: u64,
    pub input_text: String,
    pub input_digest: String,
    pub model_allowance: u64,
    pub tool_allowance: u64,
    pub max_turns: u32,
    pub content_digest: String,
}

impl CollabDelegationFact {
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn compute_content_digest(
        instance_id: &str,
        step_id: &str,
        task_id: &str,
        node: &str,
        role: &str,
        attempt_no: usize,
        target_instance_id: &str,
        child_run_id: &str,
        reservation_id: &str,
        input_digest: &str,
        model_allowance: u64,
        tool_allowance: u64,
        max_turns: u32,
    ) -> String {
        fact_digest(&format!(
            "agentflow.r34.delegation-content\x1f{instance_id}\x1f{step_id}\x1f{task_id}\x1f{node}\x1f{role}\x1f{attempt_no}\x1f{target_instance_id}\x1f{child_run_id}\x1f{reservation_id}\x1f{input_digest}\x1f{model_allowance}\x1f{tool_allowance}\x1f{max_turns}"
        ))
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "delegation_id": self.delegation_id,
            "instance_id": self.instance_id,
            "parent_run_id": self.parent_run_id,
            "step_id": self.step_id,
            "task_id": self.task_id,
            "node": self.node,
            "role": self.role,
            "attempt_no": self.attempt_no,
            "submission_seq": self.submission_seq,
            "target_instance_id": self.target_instance_id,
            "target_session_id": self.target_session_id,
            "child_run_id": self.child_run_id,
            "reservation_id": self.reservation_id,
            "depth": self.depth,
            "input_text": self.input_text,
            "input_digest": self.input_digest,
            "model_allowance": self.model_allowance,
            "tool_allowance": self.tool_allowance,
            "max_turns": self.max_turns,
            "content_digest": self.content_digest,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let s = |k: &str| {
            value[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        let opt_s = |k: &str| {
            if value[k].is_null() {
                Ok(None)
            } else {
                s(k).map(Some)
            }
        };
        let u64_f = |k: &str| {
            value[k]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        Ok(Self {
            delegation_id: s("delegation_id")?,
            instance_id: s("instance_id")?,
            parent_run_id: opt_s("parent_run_id")?,
            step_id: s("step_id")?,
            task_id: s("task_id")?,
            node: s("node")?,
            role: s("role")?,
            attempt_no: usize::try_from(u64_f("attempt_no")?)
                .map_err(|_| collab_error("r34_collab_fact_invalid", "attempt_no overflow"))?,
            submission_seq: u64_f("submission_seq")?,
            target_instance_id: s("target_instance_id")?,
            target_session_id: s("target_session_id")?,
            child_run_id: s("child_run_id")?,
            reservation_id: s("reservation_id")?,
            depth: u64_f("depth")?,
            input_text: s("input_text")?,
            input_digest: s("input_digest")?,
            model_allowance: u64_f("model_allowance")?,
            tool_allowance: u64_f("tool_allowance")?,
            max_turns: u32::try_from(u64_f("max_turns")?)
                .map_err(|_| collab_error("r34_collab_fact_invalid", "max_turns overflow"))?,
            content_digest: s("content_digest")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabDelegationBoundFact {
    pub delegation_id: String,
    pub instance_id: String,
    pub child_run_id: String,
    pub child_store_identity: String,
    pub child_owner_generation: u64,
    pub reservation_id: String,
}

impl CollabDelegationBoundFact {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "delegation_id": self.delegation_id,
            "instance_id": self.instance_id,
            "child_run_id": self.child_run_id,
            "child_store_identity": self.child_store_identity,
            "child_owner_generation": self.child_owner_generation,
            "reservation_id": self.reservation_id,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let s = |k: &str| {
            value[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        Ok(Self {
            delegation_id: s("delegation_id")?,
            instance_id: s("instance_id")?,
            child_run_id: s("child_run_id")?,
            child_store_identity: s("child_store_identity")?,
            child_owner_generation: value["child_owner_generation"]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", "child_owner_generation"))?,
            reservation_id: s("reservation_id")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabSettlementFact {
    pub delegation_id: String,
    pub instance_id: String,
    pub child_run_id: String,
    pub reservation_id: String,
    pub terminal_outcome: String,
    pub result_text: Option<String>,
    pub result_digest: String,
    pub error: Option<String>,
    pub model_used: u64,
    pub tool_used: u64,
    pub child_journal_turns: u64,
    pub shared_budget_revision: u64,
    pub late_after_cancel: bool,
}

impl CollabSettlementFact {
    #[must_use]
    pub fn material_digest(&self) -> String {
        fact_digest(&format!(
            "agentflow.r34.settlement\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}",
            self.delegation_id,
            self.child_run_id,
            self.reservation_id,
            self.terminal_outcome,
            self.result_digest,
            self.model_used,
            self.tool_used,
            self.child_journal_turns,
        ))
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "delegation_id": self.delegation_id,
            "instance_id": self.instance_id,
            "child_run_id": self.child_run_id,
            "reservation_id": self.reservation_id,
            "terminal_outcome": self.terminal_outcome,
            "result_text": self.result_text,
            "result_digest": self.result_digest,
            "error": self.error,
            "model_used": self.model_used,
            "tool_used": self.tool_used,
            "child_journal_turns": self.child_journal_turns,
            "shared_budget_revision": self.shared_budget_revision,
            "late_after_cancel": self.late_after_cancel,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let s = |k: &str| {
            value[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        let opt_s = |k: &str| {
            if value[k].is_null() {
                Ok(None)
            } else {
                s(k).map(Some)
            }
        };
        let u64_f = |k: &str| {
            value[k]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        Ok(Self {
            delegation_id: s("delegation_id")?,
            instance_id: s("instance_id")?,
            child_run_id: s("child_run_id")?,
            reservation_id: s("reservation_id")?,
            terminal_outcome: s("terminal_outcome")?,
            result_text: opt_s("result_text")?,
            result_digest: s("result_digest")?,
            error: opt_s("error")?,
            model_used: u64_f("model_used")?,
            tool_used: u64_f("tool_used")?,
            child_journal_turns: u64_f("child_journal_turns")?,
            shared_budget_revision: u64_f("shared_budget_revision")?,
            late_after_cancel: value["late_after_cancel"].as_bool().unwrap_or(false),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollabControlSnapshotFact {
    pub instance_id: String,
    pub revision: u64,
    pub owner_generation: u64,
    pub owner_id: String,
    pub fence_digest: String,
    pub phase: String,
    pub cancel_requested: bool,
    pub closed: bool,
    pub advance_count: u64,
    pub submission_seq: u64,
    pub cleanup_state: String,
    pub blocked_reason: Option<String>,
    pub shared_budget_revision: u64,
    pub shared_env_revision: u64,
    pub snapshot_json: Value,
    pub snapshot_digest: String,
}

impl CollabControlSnapshotFact {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "instance_id": self.instance_id,
            "revision": self.revision,
            "owner_generation": self.owner_generation,
            "owner_id": self.owner_id,
            "fence_digest": self.fence_digest,
            "phase": self.phase,
            "cancel_requested": self.cancel_requested,
            "closed": self.closed,
            "advance_count": self.advance_count,
            "submission_seq": self.submission_seq,
            "cleanup_state": self.cleanup_state,
            "blocked_reason": self.blocked_reason,
            "shared_budget_revision": self.shared_budget_revision,
            "shared_env_revision": self.shared_env_revision,
            "snapshot_json": self.snapshot_json,
            "snapshot_digest": self.snapshot_digest,
        })
    }

    pub fn from_json(value: &Value) -> Result<Self, CompositionError> {
        let s = |k: &str| {
            value[k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        let opt_s = |k: &str| {
            if value[k].is_null() {
                Ok(None)
            } else {
                s(k).map(Some)
            }
        };
        let u64_f = |k: &str| {
            value[k]
                .as_u64()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", format!("missing {k}")))
        };
        let snapshot_json = value["snapshot_json"].clone();
        let snapshot_digest = s("snapshot_digest")?;
        if fact_digest(&snapshot_json.to_string()) != snapshot_digest {
            return Err(collab_error(
                "r34_collab_snapshot_digest_mismatch",
                "control snapshot digest mismatch",
            ));
        }
        Ok(Self {
            instance_id: s("instance_id")?,
            revision: u64_f("revision")?,
            owner_generation: u64_f("owner_generation")?,
            owner_id: s("owner_id")?,
            fence_digest: s("fence_digest")?,
            phase: s("phase")?,
            cancel_requested: value["cancel_requested"]
                .as_bool()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", "cancel_requested"))?,
            closed: value["closed"]
                .as_bool()
                .ok_or_else(|| collab_error("r34_collab_fact_invalid", "closed"))?,
            advance_count: u64_f("advance_count")?,
            submission_seq: u64_f("submission_seq")?,
            cleanup_state: s("cleanup_state")?,
            blocked_reason: opt_s("blocked_reason")?,
            shared_budget_revision: u64_f("shared_budget_revision")?,
            shared_env_revision: u64_f("shared_env_revision")?,
            snapshot_json,
            snapshot_digest,
        })
    }
}

/// Closed vocabulary of append-only coordination facts in `DurableCollaborationStore`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollabFact {
    Seal(CollabSealFact),
    OwnerAcquire(CollabOwnerFact),
    OwnerRelease(CollabOwnerReleaseFact),
    DelegationRecord(CollabDelegationFact),
    DelegationBound(CollabDelegationBoundFact),
    Settlement(CollabSettlementFact),
    ControlSnapshot(CollabControlSnapshotFact),
}

impl CollabFact {
    #[must_use]
    pub fn fact_kind(&self) -> &'static str {
        match self {
            Self::Seal(_) => "r34.collab.seal",
            Self::OwnerAcquire(_) => "r34.collab.owner_acquire",
            Self::OwnerRelease(_) => "r34.collab.owner_release",
            Self::DelegationRecord(_) => "r34.collab.delegation_record",
            Self::DelegationBound(_) => "r34.collab.delegation_bound",
            Self::Settlement(_) => "r34.collab.settlement",
            Self::ControlSnapshot(_) => "r34.collab.control_snapshot",
        }
    }

    #[must_use]
    pub fn identity(&self) -> String {
        match self {
            Self::Seal(s) => format!("r34.collab:seal:{}", s.instance_id),
            Self::OwnerAcquire(o) => {
                format!("r34.collab:owner:{}:g{}", o.instance_id, o.owner_generation)
            }
            Self::OwnerRelease(r) => {
                format!(
                    "r34.collab:release:{}:g{}",
                    r.instance_id, r.owner_generation
                )
            }
            Self::DelegationRecord(d) => format!("r34.collab:delegation:{}", d.delegation_id),
            Self::DelegationBound(b) => format!("r34.collab:bound:{}", b.delegation_id),
            Self::Settlement(s) => format!("r34.collab:settlement:{}", s.delegation_id),
            Self::ControlSnapshot(c) => {
                format!("r34.collab:snapshot:{}:r{}", c.instance_id, c.revision)
            }
        }
    }

    pub fn encode(&self) -> Result<String, CompositionError> {
        let mut writer = FrameWriter::new();
        writer.write_str(COLLAB_CODEC_VERSION);
        writer.write_str(self.fact_kind());
        let body = match self {
            Self::Seal(v) => v.to_json().to_string(),
            Self::OwnerAcquire(v) => v.to_json().to_string(),
            Self::OwnerRelease(v) => v.to_json().to_string(),
            Self::DelegationRecord(v) => v.to_json().to_string(),
            Self::DelegationBound(v) => v.to_json().to_string(),
            Self::Settlement(v) => v.to_json().to_string(),
            Self::ControlSnapshot(v) => v.to_json().to_string(),
        };
        writer.write_str(&body);
        writer
            .finish()
            .map_err(|e| collab_error("r34_collab_codec_failed", e.to_string()))
    }

    pub fn decode(material: &str) -> Result<Self, CompositionError> {
        let mut reader = FrameReader::new(material)
            .map_err(|e| collab_error("r34_collab_codec_rejected", e.to_string()))?;
        let version = reader
            .read_str()
            .map_err(|e| collab_error("r34_collab_codec_rejected", e.to_string()))?;
        if version != COLLAB_CODEC_VERSION {
            return Err(collab_error(
                "r34_collab_codec_rejected",
                format!("unsupported collaboration codec {version:?}"),
            ));
        }
        let kind = reader
            .read_str()
            .map_err(|e| collab_error("r34_collab_codec_rejected", e.to_string()))?;
        let body = reader
            .read_str()
            .map_err(|e| collab_error("r34_collab_codec_rejected", e.to_string()))?;
        reader
            .finish()
            .map_err(|e| collab_error("r34_collab_codec_rejected", e.to_string()))?;
        let value: Value = serde_json::from_str(body)
            .map_err(|e| collab_error("r34_collab_codec_rejected", e.to_string()))?;
        match kind {
            "r34.collab.seal" => Ok(Self::Seal(CollabSealFact::from_json(&value)?)),
            "r34.collab.owner_acquire" => {
                Ok(Self::OwnerAcquire(CollabOwnerFact::from_json(&value)?))
            }
            "r34.collab.owner_release" => Ok(Self::OwnerRelease(
                CollabOwnerReleaseFact::from_json(&value)?,
            )),
            "r34.collab.delegation_record" => Ok(Self::DelegationRecord(
                CollabDelegationFact::from_json(&value)?,
            )),
            "r34.collab.delegation_bound" => Ok(Self::DelegationBound(
                CollabDelegationBoundFact::from_json(&value)?,
            )),
            "r34.collab.settlement" => {
                Ok(Self::Settlement(CollabSettlementFact::from_json(&value)?))
            }
            "r34.collab.control_snapshot" => Ok(Self::ControlSnapshot(
                CollabControlSnapshotFact::from_json(&value)?,
            )),
            other => Err(collab_error(
                "r34_collab_codec_rejected",
                format!("unknown collaboration fact kind {other:?}"),
            )),
        }
    }
}

/// Complete materialized coordination state derived strictly by replaying the
/// append-only stream in `DurableCollaborationStore`.
#[derive(Debug, Clone, Default)]
pub struct CollabFactState {
    pub seal: Option<CollabSealFact>,
    pub owners: Vec<CollabOwnerFact>,
    pub releases: Vec<CollabOwnerReleaseFact>,
    pub delegations: BTreeMap<String, CollabDelegationFact>,
    pub delegation_order: Vec<String>,
    pub bounds: BTreeMap<String, CollabDelegationBoundFact>,
    pub settlements: BTreeMap<String, CollabSettlementFact>,
    pub snapshots: Vec<CollabControlSnapshotFact>,
}

impl CollabFactState {
    pub fn derive(
        facts: &[CollabFact],
        expected_instance_id: &str,
        expected_outer_session: &str,
        expected_project: &str,
        expected_root_digest: &str,
    ) -> Result<Self, CompositionError> {
        let mut state = Self::default();
        for fact in facts {
            match fact {
                CollabFact::Seal(seal) => {
                    if seal.instance_id != expected_instance_id
                        || seal.outer_session != expected_outer_session
                        || seal.project != expected_project
                        || seal.approved_root_digest != expected_root_digest
                        || seal.grant_id != R34_GRANT_ID
                    {
                        return Err(collab_error(
                            "r34_collab_access_denied",
                            "collaboration seal scope or grant binding mismatch",
                        ));
                    }
                    if seal.bound_agents.len() > MAX_DURABLE_COLLAB_AGENTS
                        || seal.max_agents > MAX_DURABLE_COLLAB_AGENTS
                        || seal.max_child_runs > MAX_DURABLE_COLLAB_CHILD_RUNS
                    {
                        return Err(collab_error(
                            "r34_collab_resource_limit",
                            "collaboration exceeds Round34 grant limits (max 4 agents, 8 child runs)",
                        ));
                    }
                    if let Some(existing) = &state.seal {
                        if existing != seal {
                            return Err(collab_error(
                                "r34_collab_seal_conflict",
                                "genesis seal already committed with different material",
                            ));
                        }
                    } else {
                        state.seal = Some(seal.clone());
                    }
                }
                CollabFact::OwnerAcquire(owner) => {
                    if state.seal.is_none() || owner.instance_id != expected_instance_id {
                        return Err(collab_error(
                            "r34_collab_owner_invalid",
                            "owner acquisition requires a verified genesis seal",
                        ));
                    }
                    let expected_fence = CollabOwnerFact::compute_fence(
                        &owner.instance_id,
                        owner.owner_generation,
                        &owner.owner_id,
                        owner.process_id,
                        owner.previous_release_digest.as_deref(),
                    );
                    if owner.fence_digest != expected_fence {
                        return Err(collab_error(
                            "r34_collab_stale_fence",
                            "collaboration owner fence digest mismatch",
                        ));
                    }
                    let expected_gen = state
                        .owners
                        .last()
                        .map_or(1, |prev| prev.owner_generation + 1);
                    if owner.owner_generation != expected_gen {
                        return Err(collab_error(
                            "r34_collab_owner_generation_mismatch",
                            format!(
                                "expected owner generation {expected_gen}, got {}",
                                owner.owner_generation
                            ),
                        ));
                    }
                    if let Some(prev) = state.owners.last() {
                        let release = state
                            .releases
                            .iter()
                            .find(|r| r.owner_generation == prev.owner_generation)
                            .ok_or_else(|| {
                                collab_error(
                                    "r34_collab_owner_active",
                                    "previous collaboration owner has not released ownership",
                                )
                            })?;
                        if owner.previous_owner_generation != prev.owner_generation
                            || owner.previous_owner_id.as_deref() != Some(prev.owner_id.as_str())
                            || owner.previous_release_digest.as_deref()
                                != Some(release.digest().as_str())
                            || owner.old_exit_pid != Some(prev.process_id)
                            || owner.old_exit_code != Some(0)
                        {
                            return Err(collab_error(
                                "r34_collab_takeover_chain_invalid",
                                "replacement collaboration owner does not bind previous release and zero exit",
                            ));
                        }
                    }
                    state.owners.push(owner.clone());
                }
                CollabFact::OwnerRelease(release) => {
                    let current = state.owners.last().ok_or_else(|| {
                        collab_error(
                            "r34_collab_owner_missing",
                            "cannot release without active owner",
                        )
                    })?;
                    if release.instance_id != expected_instance_id
                        || release.owner_generation != current.owner_generation
                        || release.owner_id != current.owner_id
                    {
                        return Err(collab_error(
                            "r34_collab_stale_fence",
                            "owner release does not match current active owner generation",
                        ));
                    }
                    if state
                        .releases
                        .iter()
                        .any(|r| r.owner_generation == release.owner_generation)
                    {
                        return Err(collab_error(
                            "r34_collab_release_duplicate",
                            "owner generation already released",
                        ));
                    }
                    state.releases.push(release.clone());
                }
                CollabFact::DelegationRecord(del) => {
                    if del.instance_id != expected_instance_id {
                        return Err(collab_error(
                            "r34_collab_fact_invalid",
                            "delegation instance mismatch",
                        ));
                    }
                    let expected_content = CollabDelegationFact::compute_content_digest(
                        &del.instance_id,
                        &del.step_id,
                        &del.task_id,
                        &del.node,
                        &del.role,
                        del.attempt_no,
                        &del.target_instance_id,
                        &del.child_run_id,
                        &del.reservation_id,
                        &del.input_digest,
                        del.model_allowance,
                        del.tool_allowance,
                        del.max_turns,
                    );
                    if del.content_digest != expected_content {
                        return Err(collab_error(
                            "delegation_content_conflict",
                            "delegation content digest verification failed",
                        ));
                    }
                    if let Some(existing) = state.delegations.get(&del.delegation_id) {
                        if existing != del {
                            return Err(collab_error(
                                "delegation_content_conflict",
                                format!(
                                    "delegation {} already recorded with different content",
                                    del.delegation_id
                                ),
                            ));
                        }
                        continue;
                    }
                    if state.delegations.len() >= MAX_DURABLE_COLLAB_CHILD_RUNS {
                        return Err(collab_error(
                            "r34_collab_resource_limit",
                            format!(
                                "durable collaboration reached max {MAX_DURABLE_COLLAB_CHILD_RUNS} child runs"
                            ),
                        ));
                    }
                    state.delegation_order.push(del.delegation_id.clone());
                    state
                        .delegations
                        .insert(del.delegation_id.clone(), del.clone());
                }
                CollabFact::DelegationBound(bound) => {
                    let del = state.delegations.get(&bound.delegation_id).ok_or_else(|| {
                        collab_error(
                            "r34_collab_delegation_missing",
                            format!("cannot bind unknown delegation {}", bound.delegation_id),
                        )
                    })?;
                    if bound.instance_id != expected_instance_id
                        || bound.child_run_id != del.child_run_id
                        || bound.reservation_id != del.reservation_id
                    {
                        return Err(collab_error(
                            "delegation_content_conflict",
                            "delegation bound fact differs from recorded delegation identity",
                        ));
                    }
                    if let Some(existing) = state.bounds.get(&bound.delegation_id) {
                        if existing != bound {
                            return Err(collab_error(
                                "delegation_content_conflict",
                                format!("delegation {} bound differently", bound.delegation_id),
                            ));
                        }
                        continue;
                    }
                    state
                        .bounds
                        .insert(bound.delegation_id.clone(), bound.clone());
                }
                CollabFact::Settlement(settle) => {
                    let del = state
                        .delegations
                        .get(&settle.delegation_id)
                        .ok_or_else(|| {
                            collab_error(
                                "r34_collab_delegation_missing",
                                format!(
                                    "cannot settle unknown delegation {}",
                                    settle.delegation_id
                                ),
                            )
                        })?;
                    if settle.instance_id != expected_instance_id
                        || settle.child_run_id != del.child_run_id
                        || settle.reservation_id != del.reservation_id
                    {
                        return Err(collab_error(
                            "settlement_material_conflict",
                            "settlement identity differs from recorded delegation",
                        ));
                    }
                    if let Some(existing) = state.settlements.get(&settle.delegation_id) {
                        if existing.material_digest() != settle.material_digest() {
                            return Err(collab_error(
                                "settlement_material_conflict",
                                format!(
                                    "delegation {} already settled with different material",
                                    settle.delegation_id
                                ),
                            ));
                        }
                        continue;
                    }
                    state
                        .settlements
                        .insert(settle.delegation_id.clone(), settle.clone());
                }
                CollabFact::ControlSnapshot(snap) => {
                    let current = state.owners.last().ok_or_else(|| {
                        collab_error("r34_collab_owner_missing", "snapshot requires active owner")
                    })?;
                    if snap.instance_id != expected_instance_id
                        || snap.owner_generation != current.owner_generation
                        || snap.owner_id != current.owner_id
                        || snap.fence_digest != current.fence_digest
                    {
                        return Err(collab_error(
                            "r34_collab_stale_fence",
                            "control snapshot writer fence does not match active owner",
                        ));
                    }
                    if state
                        .releases
                        .iter()
                        .any(|r| r.owner_generation == current.owner_generation)
                    {
                        return Err(collab_error(
                            "r34_collab_stale_fence",
                            "cannot write control snapshot after owner generation was released",
                        ));
                    }
                    let expected_rev = state.snapshots.last().map_or(1, |s| s.revision + 1);
                    if snap.revision != expected_rev {
                        return Err(collab_error(
                            "r34_collab_revision_mismatch",
                            format!(
                                "expected control snapshot revision {expected_rev}, got {}",
                                snap.revision
                            ),
                        ));
                    }
                    state.snapshots.push(snap.clone());
                }
            }
        }
        Ok(state)
    }

    #[must_use]
    pub fn current_owner(&self) -> Option<&CollabOwnerFact> {
        self.owners.last()
    }

    #[must_use]
    pub fn current_release(&self) -> Option<&CollabOwnerReleaseFact> {
        let owner = self.current_owner()?;
        self.releases
            .iter()
            .find(|r| r.owner_generation == owner.owner_generation)
    }

    #[must_use]
    pub fn current_owner_released(&self) -> bool {
        self.current_release().is_some()
    }

    #[must_use]
    pub fn latest_snapshot(&self) -> Option<&CollabControlSnapshotFact> {
        self.snapshots.last()
    }

    #[must_use]
    pub fn next_snapshot_revision(&self) -> u64 {
        self.snapshots.last().map_or(1, |s| s.revision + 1)
    }
}

fn store_id_for(outer_key: &str, instance_key: &str) -> String {
    format!("af-r34-col-{}-{}", &outer_key[..8], &instance_key[..8])
}

fn store_writer_record(
    outer_key: &str,
    instance_key: &str,
    label: &str,
) -> Result<WriterLockRecord, CompositionError> {
    let store_id = store_id_for(outer_key, instance_key);
    WriterLockRecord::new(
        &format!("r34-col-{label}"),
        DURABLE_SUPERVISOR,
        &store_id,
        DURABLE_OWNER_IDENTITY,
        &format!("r34-col-{label}-start"),
        LocalWriterEpoch::from_u64(DURABLE_INITIAL_EPOCH),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .map_err(|error| collab_error("r34_collab_writer_invalid", format!("{error:?}")))
}

fn store_reader_record(
    outer_key: &str,
    instance_key: &str,
    scope: &str,
) -> Result<ReaderLockRecord, CompositionError> {
    let store_id = store_id_for(outer_key, instance_key);
    ReaderLockRecord::new(
        &store_id,
        DURABLE_OWNER_IDENTITY,
        &format!("r34-col-{scope}"),
        scope,
        std::process::id(),
    )
    .map_err(|error| collab_error("r34_collab_reader_invalid", format!("{error:?}")))
}

fn store_genesis_request(outer_key: &str, instance_key: &str) -> GenesisRequest {
    let store_id = store_id_for(outer_key, instance_key);
    let mut writer = FrameWriter::new();
    writer.write_str("r34-durable-collaboration-genesis");
    writer.write_str(COLLAB_CODEC_VERSION);
    writer.write_str(outer_key);
    writer.write_str(instance_key);
    let material = writer.finish().unwrap_or_default();
    let digest = fact_digest(&material);
    GenesisRequest {
        store_namespace: "r34-durable-collaboration-namespace".to_owned(),
        store_identity: store_id,
        owner_identity: DURABLE_OWNER_IDENTITY.to_owned(),
        test_run_id: format!("r34-col-{}", &instance_key[..16]),
        initial_epoch: DURABLE_INITIAL_EPOCH,
        canonical_material: digest,
    }
}

fn decode_facts(
    state: &ProtectedAppendState,
) -> Result<Vec<(String, String, CollabFact)>, CompositionError> {
    let mut out = Vec::new();
    for record in state.stream().records() {
        if !record
            .core
            .narrative_category
            .starts_with(COLLAB_FACT_PREFIX)
        {
            return Err(collab_error(
                "r34_collab_stream_corrupt",
                format!("foreign narrative {:?}", record.core.narrative_category),
            ));
        }
        let reference = record.core.primary_evidence_refs.first().ok_or_else(|| {
            collab_error(
                "r34_collab_stream_corrupt",
                "collaboration record has no primary evidence",
            )
        })?;
        let material = reference.identity_reference.clone();
        if fact_digest(&material) != reference.evidence_digest.as_hex() {
            return Err(collab_error(
                "r34_collab_digest_mismatch",
                "collaboration evidence digest mismatch",
            ));
        }
        let fact = CollabFact::decode(&material)?;
        if fact.identity() != record.core.idempotency_key {
            return Err(collab_error(
                "r34_collab_identity_mismatch",
                "collaboration fact identity mismatch",
            ));
        }
        out.push((record.core.idempotency_key.clone(), material, fact));
    }
    Ok(out)
}

/// P41/P35/P43/P36 append-only durable coordination store for one collaboration
/// instance.
pub struct DurableCollaborationStore {
    root: PathBuf,
    instance_id: String,
    outer_session: String,
    project: String,
    outer_key: String,
    instance_key: String,
    approved_root_digest: String,
    store: LocalDurableTransactionStore,
    state: ProtectedAppendState,
    authority: VerifiedLocalStoreAuthority,
    entries: Vec<(String, String, CollabFact)>,
    materialized: CollabFactState,
}

impl std::fmt::Debug for DurableCollaborationStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DurableCollaborationStore")
            .field("instance_id", &self.instance_id)
            .field("outer_session", &self.outer_session)
            .field("project", &self.project)
            .field("revision", &self.store.revision())
            .finish_non_exhaustive()
    }
}

impl DurableCollaborationStore {
    #[must_use]
    pub fn outer_key(outer_session: &str, project: &str) -> String {
        fact_digest(&format!(
            "agentflow.r33.outer\x1f{outer_session}\x1f{project}"
        ))
    }

    #[must_use]
    pub fn instance_key(instance_id: &str) -> String {
        fact_digest(&format!("agentflow.r34.collab-instance\x1f{instance_id}"))
    }

    /// Creates or opens a collaboration store after verifying
    /// `AF-R34-DURABLE-COLLABORATION-GRANT-001`.
    pub fn open_or_create(
        host_authority: &R32HostAuthority,
        outer_session: &str,
        project: &str,
        instance_id: &str,
    ) -> Result<Self, CompositionError> {
        verify_round34_owner_grant()?;
        Self::open_inner(host_authority, outer_session, project, instance_id, true)
    }

    /// Opens an existing collaboration store strictly without creating one.
    pub fn open_existing(
        host_authority: &R32HostAuthority,
        outer_session: &str,
        project: &str,
        instance_id: &str,
    ) -> Result<Self, CompositionError> {
        verify_round34_owner_grant()?;
        Self::open_inner(host_authority, outer_session, project, instance_id, false)
    }

    /// Round39 P0 (`HISTORICAL_GRANT_AUTHORITY`): whether some durable
    /// collaboration instance inside exactly the given
    /// `(outer_session, project)` scope delegated the given child run. Every
    /// input is fixed by the session record and the run id under test — no
    /// caller-injectable field contributes. Read-only and fail-closed: any
    /// authority, grant or store failure answers `false`, never a hint of
    /// authority.
    #[must_use]
    pub fn scope_delegates_child_run(
        host_authority: &R32HostAuthority,
        outer_session: &str,
        project: &str,
        child_run_id: &str,
    ) -> bool {
        let Ok(ids) = Self::list_instances(host_authority, outer_session, project) else {
            return false;
        };
        ids.iter().any(|id| {
            Self::open_existing(host_authority, outer_session, project, id).is_ok_and(|store| {
                let state = store.state();
                state
                    .bounds
                    .values()
                    .any(|bound| bound.child_run_id == child_run_id)
                    || state
                        .delegations
                        .values()
                        .any(|delegation| delegation.child_run_id == child_run_id)
            })
        })
    }

    /// Lists all durable collaboration instance IDs persisted under one
    /// `(outer_session, project)` scope.
    pub fn list_instances(
        host_authority: &R32HostAuthority,
        outer_session: &str,
        project: &str,
    ) -> Result<Vec<String>, CompositionError> {
        verify_round34_owner_grant()?;
        let scope_dir = host_authority
            .approved_root()
            .join(COLLAB_STORE_LEAF)
            .join(Self::outer_key(outer_session, project));
        if !scope_dir.exists() {
            return Ok(Vec::new());
        }
        let mut ids = BTreeSet::new();
        for entry in std::fs::read_dir(&scope_dir)
            .map_err(|e| collab_error("r34_collab_store_unavailable", e.to_string()))?
        {
            let entry =
                entry.map_err(|e| collab_error("r34_collab_store_unavailable", e.to_string()))?;
            if !entry
                .file_type()
                .map_err(|e| collab_error("r34_collab_store_unavailable", e.to_string()))?
                .is_dir()
            {
                continue;
            }
            let meta_path = entry.path().join("instance-id.txt");
            if let Ok(id) = std::fs::read_to_string(&meta_path) {
                let id = id.trim();
                if !id.is_empty() {
                    ids.insert(id.to_owned());
                }
            }
        }
        Ok(ids.into_iter().collect())
    }

    fn open_inner(
        host_authority: &R32HostAuthority,
        outer_session: &str,
        project: &str,
        instance_id: &str,
        create: bool,
    ) -> Result<Self, CompositionError> {
        if host_authority.root_class() == HostRootClass::ReadOnlyR31Root {
            return Err(collab_error(
                "r34_collab_root_forbidden",
                "read-only R31 root cannot host a durable collaboration store",
            ));
        }
        let outer_key = Self::outer_key(outer_session, project);
        let instance_key = Self::instance_key(instance_id);
        let approved_root = host_authority.approved_root();
        let approved_root_digest = fact_digest(&approved_root.to_string_lossy());
        let dir = approved_root
            .join(COLLAB_STORE_LEAF)
            .join(&outer_key)
            .join(&instance_key);
        let mutex = process_store_mutex(&dir);
        let _proc_guard = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !dir.join("commit.pointer").exists() {
            if !create {
                return Err(collab_error(
                    "r34_collab_not_found",
                    format!("durable collaboration {instance_id} does not exist in this scope"),
                ));
            }
            std::fs::create_dir_all(&dir).map_err(|e| {
                collab_error(
                    "r34_collab_store_unavailable",
                    format!("{}: {e}", dir.display()),
                )
            })?;
            let canonical = dir.canonicalize().map_err(|e| {
                collab_error(
                    "r34_collab_store_unavailable",
                    format!("{}: {e}", dir.display()),
                )
            })?;
            if !canonical.starts_with(approved_root) {
                return Err(collab_error(
                    "r34_collab_root_escape",
                    "collaboration store escaped approved root",
                ));
            }
            let request = store_genesis_request(&outer_key, &instance_key);
            let record = store_writer_record(&outer_key, &instance_key, "genesis")?;
            let admission = admit_fresh_genesis(&canonical, &request, record)
                .map_err(|e| collab_error("r34_collab_genesis_failed", e.code().to_owned()))?;
            admission
                .publish(None)
                .map_err(|e| collab_error("r34_collab_genesis_failed", e.code().to_owned()))?;
            let _ = std::fs::write(canonical.join("instance-id.txt"), instance_id.as_bytes());
        }
        let canonical = dir.canonicalize().map_err(|e| {
            collab_error(
                "r34_collab_store_unavailable",
                format!("{}: {e}", dir.display()),
            )
        })?;
        if !canonical.starts_with(approved_root) {
            return Err(collab_error(
                "r34_collab_root_escape",
                "collaboration store escaped approved root",
            ));
        }
        let request = store_genesis_request(&outer_key, &instance_key);
        Self::reopen_inner(
            canonical,
            instance_id.to_owned(),
            outer_session.to_owned(),
            project.to_owned(),
            outer_key,
            instance_key,
            approved_root_digest,
            &request,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn reopen_inner(
        canonical: PathBuf,
        instance_id: String,
        outer_session: String,
        project: String,
        outer_key: String,
        instance_key: String,
        approved_root_digest: String,
        request: &GenesisRequest,
    ) -> Result<Self, CompositionError> {
        let mut session = VerifiedLocalBootstrapSession::open(
            &canonical,
            store_reader_record(&outer_key, &instance_key, "bootstrap")?,
            BootstrapLockMode::CooperativeExisting,
        )
        .map_err(|e| collab_error("r34_collab_open_failed", e.code().to_owned()))?;
        let observation = session
            .bootstrap_current()
            .map_err(|e| collab_error("r34_collab_open_failed", e.code().to_owned()))?;
        let state = observation
            .state()
            .cloned()
            .ok_or_else(|| collab_error("r34_collab_open_failed", "bootstrap returned no state"))?;
        let store = observation.into_store_handle().ok_or_else(|| {
            collab_error(
                "r34_collab_open_failed",
                "bootstrap returned no store handle",
            )
        })?;
        let authority = resolve_local_store_authority(&canonical, request)
            .map_err(|e| collab_error("r34_collab_open_failed", e.code().to_owned()))?;
        let entries = decode_facts(&state)?;
        let decoded: Vec<CollabFact> = entries.iter().map(|(_, _, f)| f.clone()).collect();
        let materialized = CollabFactState::derive(
            &decoded,
            &instance_id,
            &outer_session,
            &project,
            &approved_root_digest,
        )?;
        Ok(Self {
            root: canonical,
            instance_id,
            outer_session,
            project,
            outer_key,
            instance_key,
            approved_root_digest,
            store,
            state,
            authority,
            entries,
            materialized,
        })
    }

    /// Reloads latest committed facts from disk.
    pub fn reload(&mut self) -> Result<(), CompositionError> {
        let mutex = process_store_mutex(&self.root);
        let _proc_guard = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.reload_unlocked()
    }

    fn reload_unlocked(&mut self) -> Result<(), CompositionError> {
        let request = store_genesis_request(&self.outer_key, &self.instance_key);
        let fresh = Self::reopen_inner(
            self.root.clone(),
            self.instance_id.clone(),
            self.outer_session.clone(),
            self.project.clone(),
            self.outer_key.clone(),
            self.instance_key.clone(),
            self.approved_root_digest.clone(),
            &request,
        )?;
        self.store = fresh.store;
        self.state = fresh.state;
        self.authority = fresh.authority;
        self.entries = fresh.entries;
        self.materialized = fresh.materialized;
        Ok(())
    }

    #[must_use]
    pub fn state(&self) -> &CollabFactState {
        &self.materialized
    }

    #[must_use]
    pub fn root_path(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn revision(&self) -> u64 {
        self.store.revision()
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.store.generation()
    }

    #[must_use]
    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    #[must_use]
    pub fn outer_scope(&self) -> (&str, &str) {
        (&self.outer_session, &self.project)
    }

    /// Appends one coordination fact atomically under P35 writer guard + P43
    /// authority + P36 CAS. Same identity + identical material is idempotent;
    /// same identity + different material or stale fence is rejected BEFORE
    /// touching disk.
    pub fn record(&mut self, fact: CollabFact) -> Result<u64, CompositionError> {
        let mutex = process_store_mutex(&self.root);
        let _proc_guard = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut guard_attempts = 0usize;
        let guard = loop {
            match LocalKernelWriterGuard::acquire(
                &self.root,
                store_writer_record(&self.outer_key, &self.instance_key, "commit")?,
            ) {
                Ok(guard) => break guard,
                Err(_) if guard_attempts < 64 => {
                    guard_attempts += 1;
                    std::thread::yield_now();
                }
                Err(error) => {
                    return Err(collab_error(
                        "r34_collab_writer_guard_unavailable",
                        format!("writer guard unavailable: {error:?}"),
                    ));
                }
            }
        };
        if let Some(recovered_state) = self
            .store
            .recover_current_state_under_writer(&guard)
            .map_err(|error| collab_error("r34_collab_reload_failed", error.code().to_owned()))?
        {
            let entries = decode_facts(&recovered_state)?;
            let decoded: Vec<CollabFact> = entries.iter().map(|(_, _, f)| f.clone()).collect();
            let materialized = CollabFactState::derive(
                &decoded,
                &self.instance_id,
                &self.outer_session,
                &self.project,
                &self.approved_root_digest,
            )?;
            self.state = recovered_state;
            self.entries = entries;
            self.materialized = materialized;
        }

        let identity = fact.identity();
        let fact_kind = fact.fact_kind();
        let material = fact.encode()?;

        if let Some((_, existing_material, _)) =
            self.entries.iter().find(|(id, _, _)| id == &identity)
        {
            if existing_material == &material {
                drop(guard);
                return Ok(self.store.revision());
            }
            drop(guard);
            let code = match fact {
                CollabFact::DelegationRecord(_) | CollabFact::DelegationBound(_) => {
                    "delegation_content_conflict"
                }
                CollabFact::Settlement(_) => "settlement_material_conflict",
                _ => "r34_collab_fact_conflict",
            };
            return Err(collab_error(
                code,
                format!(
                    "collaboration fact {identity:?} already committed with different material"
                ),
            ));
        }

        let mut candidate: Vec<CollabFact> =
            self.entries.iter().map(|(_, _, f)| f.clone()).collect();
        candidate.push(fact.clone());
        let next_materialized = CollabFactState::derive(
            &candidate,
            &self.instance_id,
            &self.outer_session,
            &self.project,
            &self.approved_root_digest,
        )?;

        let digest = fact_digest(&material);
        let reference = PrimaryEvidenceRef::new(
            "RunOwnershipAndFenceEvidence",
            "af-durability / af-coordination-runtime",
            &material,
            &digest,
        )
        .map_err(|error| collab_error("r34_collab_evidence_failed", format!("{error}")))?;
        let record = AuditRecordCore {
            record_type: FACT_RECORD_TYPE.to_owned(),
            primary_evidence_refs: vec![reference],
            narrative_category: fact_kind.to_owned(),
            idempotency_key: identity.clone(),
        };
        let (mut next_stream, next_ledger) = self.state.clone().into_parts();
        let expected_head = next_stream.head();
        let _ = next_stream
            .append(expected_head.as_ref(), "af-r34-collab-writer", record)
            .map_err(|error| collab_error("r34_collab_stream_failed", format!("{error}")))?;
        let next_state = ProtectedAppendState::new(next_stream, next_ledger);
        let expected_revision = Some(self.store.revision());

        let receipt = self
            .store
            .commit_with_local_store_authority(
                &self.authority,
                &guard,
                &next_state,
                &identity,
                expected_revision,
                DURABLE_INITIAL_EPOCH,
            )
            .map_err(|error: DurableTransactionError| {
                collab_error("r34_collab_cas_failed", error.code().to_owned())
            });
        drop(guard);
        let receipt = receipt?;

        if receipt.outcome.as_str() == "ORIGINAL_COMMIT" {
            self.state = next_state;
            self.entries.push((identity, material, fact));
            self.materialized = next_materialized;
        }
        Ok(receipt.state_revision)
    }
}
