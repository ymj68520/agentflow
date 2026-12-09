//! Round34 Durable Shared Profile Budget Execution Authority.
//!
//! Uses the existing P41/P35/P43/P36 `af-audit-runtime` Store Authority + CAS
//! so shared Profile allowances (`model_budget`, `tool_budget`) are durably
//! reserved *before* any actual business invocation occurs.
//!
//! Multiple Agents, Runs, and Sessions competing for the final remaining slot
//! serialize on the store's writer guard + disk reload + P36 CAS: at most one
//! caller receives a [`SharedBudgetPermit`] and may execute; all others are
//! refused before business execution rather than discovering a post-hoc
//! revision conflict after the call has already run.
//!
//! Lifecycle states are strictly separated:
//! - `Reserved`: pre-execution durable occupancy before `handler.submit`.
//! - `NotSent`: proved pre-send release/refusal (releases allowance).
//! - `Dispatched`: business send authorized (occupies allowance).
//! - `Unknown`: sent/dispatched with unknown outcome (permanently occupies
//!   allowance; never auto-released or refreshed).
//! - `Settled`: final settled consumption (permanently occupies allowance;
//!   duplicate settlement with identical material is idempotent; different
//!   material is rejected).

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

use crate::adapter::ProfileBudgetLedger;
use crate::durable_codec::{FrameReader, FrameWriter};
use crate::durable_run::{
    DURABLE_INITIAL_EPOCH, DURABLE_OWNER_IDENTITY, DURABLE_SUPERVISOR, DurableRunError,
    DurableRunStore, FACT_RECORD_TYPE, fact_digest,
};
use crate::durable_takeover::{HostRootClass, R32_GRANT_ID, R32HostAuthority, verify_r32_facts};
use crate::error::CompositionError;

pub const SHARED_BUDGET_LEAF: &str = "_shared_profile_budget_r34";
pub const SHARED_BUDGET_CODEC_VERSION: &str = "r34.shared-budget.v1";
const SHARED_BUDGET_FACT_PREFIX: &str = "r34.shared_budget.";

fn budget_error(code: &'static str, detail: impl Into<String>) -> CompositionError {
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

fn store_id_for(outer_key: &str) -> String {
    format!("af-r34-sbud-{}", &outer_key[..16])
}

fn store_writer_record(outer_key: &str, label: &str) -> Result<WriterLockRecord, CompositionError> {
    let store_id = store_id_for(outer_key);
    WriterLockRecord::new(
        &format!("r34-sbud-{label}"),
        DURABLE_SUPERVISOR,
        &store_id,
        DURABLE_OWNER_IDENTITY,
        &format!("r34-sbud-{label}-start"),
        LocalWriterEpoch::from_u64(DURABLE_INITIAL_EPOCH),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .map_err(|error| budget_error("shared_budget_writer_invalid", format!("{error:?}")))
}

fn store_reader_record(outer_key: &str, scope: &str) -> Result<ReaderLockRecord, CompositionError> {
    let store_id = store_id_for(outer_key);
    ReaderLockRecord::new(
        &store_id,
        DURABLE_OWNER_IDENTITY,
        &format!("r34-sbud-{scope}"),
        scope,
        std::process::id(),
    )
    .map_err(|error| budget_error("shared_budget_reader_invalid", format!("{error:?}")))
}

fn store_genesis_request(outer_key: &str) -> GenesisRequest {
    let store_id = store_id_for(outer_key);
    let mut writer = FrameWriter::new();
    writer.write_str("r34-shared-profile-budget-genesis");
    writer.write_str(SHARED_BUDGET_CODEC_VERSION);
    writer.write_str(outer_key);
    let material = writer.finish().unwrap_or_default();
    let digest = fact_digest(&material);
    GenesisRequest {
        store_namespace: "r34-shared-budget-namespace".to_owned(),
        store_identity: store_id,
        owner_identity: DURABLE_OWNER_IDENTITY.to_owned(),
        test_run_id: format!("r34-sbud-{}", &outer_key[..16]),
        initial_epoch: DURABLE_INITIAL_EPOCH,
        canonical_material: digest,
    }
}

/// Authoritative lifecycle phase of one shared Profile budget reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedBudgetPhase {
    Reserved,
    NotSent,
    Dispatched,
    Unknown,
    Settled,
}

impl SharedBudgetPhase {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reserved => "reserved",
            Self::NotSent => "not_sent",
            Self::Dispatched => "dispatched",
            Self::Unknown => "unknown",
            Self::Settled => "settled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "reserved" => Some(Self::Reserved),
            "not_sent" => Some(Self::NotSent),
            "dispatched" => Some(Self::Dispatched),
            "unknown" => Some(Self::Unknown),
            "settled" => Some(Self::Settled),
            _ => None,
        }
    }

    /// Whether this phase currently occupies one allowance unit against the
    /// shared Profile ceiling. Only `NotSent` releases capacity.
    #[must_use]
    pub const fn occupies_allowance(self) -> bool {
        !matches!(self, Self::NotSent)
    }
}

/// Complete binding for one shared Profile budget reservation request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedBudgetBinding {
    pub profile_digest: String,
    pub profile_id: String,
    pub profile_version: String,
    pub effect_role: String,
    pub ceiling: u32,
    pub run_id: String,
    pub occurrence: String,
    pub attempt: u32,
    pub occupancy_ordinal: u64,
    pub node_id: String,
    pub component: String,
    pub adapter_id: String,
    pub implementation_digest: String,
    pub command_id_hex: String,
    pub command_payload_digest_hex: String,
    pub occupancy_digest_hex: String,
}

impl SharedBudgetBinding {
    #[must_use]
    pub fn reservation_id(&self, outer_key: &str) -> String {
        let key = fact_digest(&format!(
            "agentflow.r34.shared-budget-reservation\x1f{outer_key}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}\x1f{}",
            self.profile_digest,
            self.effect_role,
            self.run_id,
            self.occurrence,
            self.attempt,
            self.occupancy_ordinal
        ));
        format!("sbr-{}", &key[..24])
    }

    #[must_use]
    pub fn effect_identity_digest(&self) -> String {
        let mut writer = FrameWriter::new();
        writer.write_str("r34.shared-budget-effect-identity");
        writer.write_str(&self.run_id);
        writer.write_str(&self.occurrence);
        writer.write_u64(u64::from(self.attempt));
        writer.write_u64(self.occupancy_ordinal);
        writer.write_str(&self.node_id);
        writer.write_str(&self.component);
        writer.write_str(&self.adapter_id);
        writer.write_str(&self.implementation_digest);
        writer.write_str(&self.command_id_hex);
        writer.write_str(&self.command_payload_digest_hex);
        fact_digest(&writer.finish().unwrap_or_default())
    }
}

/// Opaque pre-execution permit proving durable shared Profile budget occupancy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedBudgetPermit {
    reservation_id: String,
    profile_digest: String,
    effect_role: String,
    ceiling: u32,
    store_revision: u64,
}

impl SharedBudgetPermit {
    #[must_use]
    pub fn reservation_id(&self) -> &str {
        &self.reservation_id
    }

    #[must_use]
    pub fn profile_digest(&self) -> &str {
        &self.profile_digest
    }

    #[must_use]
    pub fn effect_role(&self) -> &str {
        &self.effect_role
    }

    #[must_use]
    pub const fn ceiling(&self) -> u32 {
        self.ceiling
    }

    #[must_use]
    pub const fn store_revision(&self) -> u64 {
        self.store_revision
    }
}

/// One append-only durable entry committed to the shared Profile budget store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedBudgetEntry {
    pub reservation_id: String,
    pub phase: SharedBudgetPhase,
    pub outer_session: String,
    pub project: String,
    pub approved_root_digest: String,
    pub grant_id: String,
    pub profile_digest: String,
    pub profile_id: String,
    pub profile_version: String,
    pub effect_role: String,
    pub ceiling: u32,
    pub run_id: String,
    pub occurrence: String,
    pub attempt: u32,
    pub occupancy_ordinal: u64,
    pub delivery_id: u64,
    pub effect_identity_digest: String,
    pub occupancy_digest_hex: String,
    pub dispatch_digest_hex: String,
    pub settlement_digest_hex: String,
    pub outcome: String,
    pub detail: String,
}

impl SharedBudgetEntry {
    #[must_use]
    pub fn identity(&self) -> String {
        format!(
            "r34.sbud:{}:{}:d{}",
            self.reservation_id,
            self.phase.as_str(),
            self.delivery_id
        )
    }

    #[must_use]
    pub fn fact_kind(&self) -> &'static str {
        match self.phase {
            SharedBudgetPhase::Reserved => "r34.shared_budget.reserved",
            SharedBudgetPhase::NotSent => "r34.shared_budget.not_sent",
            SharedBudgetPhase::Dispatched => "r34.shared_budget.dispatched",
            SharedBudgetPhase::Unknown => "r34.shared_budget.unknown",
            SharedBudgetPhase::Settled => "r34.shared_budget.settled",
        }
    }

    pub fn encode(&self) -> Result<String, CompositionError> {
        let mut writer = FrameWriter::new();
        writer.write_str(SHARED_BUDGET_CODEC_VERSION);
        writer.write_str(&self.reservation_id);
        writer.write_str(self.phase.as_str());
        writer.write_str(&self.outer_session);
        writer.write_str(&self.project);
        writer.write_str(&self.approved_root_digest);
        writer.write_str(&self.grant_id);
        writer.write_str(&self.profile_digest);
        writer.write_str(&self.profile_id);
        writer.write_str(&self.profile_version);
        writer.write_str(&self.effect_role);
        writer.write_u64(u64::from(self.ceiling));
        writer.write_str(&self.run_id);
        writer.write_str(&self.occurrence);
        writer.write_u64(u64::from(self.attempt));
        writer.write_u64(self.occupancy_ordinal);
        writer.write_u64(self.delivery_id);
        writer.write_str(&self.effect_identity_digest);
        writer.write_str(&self.occupancy_digest_hex);
        writer.write_str(&self.dispatch_digest_hex);
        writer.write_str(&self.settlement_digest_hex);
        writer.write_str(&self.outcome);
        writer.write_str(&self.detail);
        writer
            .finish()
            .map_err(|error| budget_error("shared_budget_codec_failed", error.to_string()))
    }

    pub fn decode(material: &str) -> Result<Self, CompositionError> {
        let mut reader = FrameReader::new(material)
            .map_err(|e| budget_error("shared_budget_codec_rejected", e.to_string()))?;
        let read_s = |r: &mut FrameReader<'_>| {
            r.read_str()
                .map(str::to_owned)
                .map_err(|e| budget_error("shared_budget_codec_rejected", e.to_string()))
        };
        let read_u32 = |r: &mut FrameReader<'_>| -> Result<u32, CompositionError> {
            let v = r
                .read_u64()
                .map_err(|e| budget_error("shared_budget_codec_rejected", e.to_string()))?;
            u32::try_from(v)
                .map_err(|_| budget_error("shared_budget_codec_rejected", "u32 overflow"))
        };
        let version = read_s(&mut reader)?;
        if version != SHARED_BUDGET_CODEC_VERSION {
            return Err(budget_error(
                "shared_budget_codec_rejected",
                format!("unsupported shared budget codec version {version:?}"),
            ));
        }
        let reservation_id = read_s(&mut reader)?;
        let phase_str = read_s(&mut reader)?;
        let phase = SharedBudgetPhase::parse(&phase_str).ok_or_else(|| {
            budget_error(
                "shared_budget_codec_rejected",
                format!("invalid phase {phase_str:?}"),
            )
        })?;
        let outer_session = read_s(&mut reader)?;
        let project = read_s(&mut reader)?;
        let approved_root_digest = read_s(&mut reader)?;
        let grant_id = read_s(&mut reader)?;
        let profile_digest = read_s(&mut reader)?;
        let profile_id = read_s(&mut reader)?;
        let profile_version = read_s(&mut reader)?;
        let effect_role = read_s(&mut reader)?;
        let ceiling = read_u32(&mut reader)?;
        let run_id = read_s(&mut reader)?;
        let occurrence = read_s(&mut reader)?;
        let attempt = read_u32(&mut reader)?;
        let occupancy_ordinal = reader
            .read_u64()
            .map_err(|e| budget_error("shared_budget_codec_rejected", e.to_string()))?;
        let delivery_id = reader
            .read_u64()
            .map_err(|e| budget_error("shared_budget_codec_rejected", e.to_string()))?;
        let effect_identity_digest = read_s(&mut reader)?;
        let occupancy_digest_hex = read_s(&mut reader)?;
        let dispatch_digest_hex = read_s(&mut reader)?;
        let settlement_digest_hex = read_s(&mut reader)?;
        let outcome = read_s(&mut reader)?;
        let detail = read_s(&mut reader)?;
        reader
            .finish()
            .map_err(|e| budget_error("shared_budget_codec_rejected", e.to_string()))?;
        Ok(Self {
            reservation_id,
            phase,
            outer_session,
            project,
            approved_root_digest,
            grant_id,
            profile_digest,
            profile_id,
            profile_version,
            effect_role,
            ceiling,
            run_id,
            occurrence,
            attempt,
            occupancy_ordinal,
            delivery_id,
            effect_identity_digest,
            occupancy_digest_hex,
            dispatch_digest_hex,
            settlement_digest_hex,
            outcome,
            detail,
        })
    }
}

/// Materialized current state of one reservation derived strictly by replaying
/// the append-only store stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedBudgetReservation {
    pub reservation_id: String,
    pub phase: SharedBudgetPhase,
    pub profile_digest: String,
    pub profile_id: String,
    pub profile_version: String,
    pub effect_role: String,
    pub ceiling: u32,
    pub run_id: String,
    pub occurrence: String,
    pub attempt: u32,
    pub occupancy_ordinal: u64,
    pub delivery_id: u64,
    pub effect_identity_digest: String,
    pub occupancy_digest_hex: String,
    pub dispatch_digest_hex: String,
    pub settlement_digest_hex: String,
    pub outcome: String,
    pub detail: String,
}

/// Complete materialized state of the shared Profile budget store.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SharedBudgetState {
    pub reservations: BTreeMap<String, SharedBudgetReservation>,
    pub ceilings: BTreeMap<(String, String), u32>,
}

impl SharedBudgetState {
    pub fn derive(
        entries: &[SharedBudgetEntry],
        expected_outer_session: &str,
        expected_project: &str,
        expected_root_digest: &str,
    ) -> Result<Self, CompositionError> {
        let mut state = Self::default();
        for entry in entries {
            if entry.outer_session != expected_outer_session
                || entry.project != expected_project
                || entry.approved_root_digest != expected_root_digest
            {
                return Err(budget_error(
                    "shared_budget_scope_mismatch",
                    "entry scope does not match shared Profile budget store",
                ));
            }
            if !matches!(entry.effect_role.as_str(), "model" | "tool") {
                return Err(budget_error(
                    "shared_budget_invalid_role",
                    format!("unsupported effect role {:?}", entry.effect_role),
                ));
            }
            let ceiling_key = (entry.profile_digest.clone(), entry.effect_role.clone());
            if let Some(&recorded_ceiling) = state.ceilings.get(&ceiling_key) {
                if entry.ceiling > recorded_ceiling {
                    return Err(budget_error(
                        "shared_budget_ceiling_inflation",
                        format!(
                            "cannot raise shared Profile ceiling from {recorded_ceiling} to {}",
                            entry.ceiling
                        ),
                    ));
                }
            } else {
                state.ceilings.insert(ceiling_key.clone(), entry.ceiling);
            }
            let active_ceiling = *state.ceilings.get(&ceiling_key).unwrap_or(&entry.ceiling);
            match entry.phase {
                SharedBudgetPhase::Reserved => {
                    if let Some(existing) = state.reservations.get(&entry.reservation_id) {
                        if existing.effect_identity_digest != entry.effect_identity_digest
                            || existing.profile_digest != entry.profile_digest
                            || existing.effect_role != entry.effect_role
                            || existing.run_id != entry.run_id
                        {
                            return Err(budget_error(
                                "shared_budget_reservation_conflict",
                                format!(
                                    "reservation {} already exists with different binding",
                                    entry.reservation_id
                                ),
                            ));
                        }
                        continue;
                    }
                    let occupied = state.occupied_count(&entry.profile_digest, &entry.effect_role);
                    if occupied >= active_ceiling {
                        return Err(budget_error(
                            "shared_profile_budget_exhausted",
                            format!(
                                "shared Profile {} ({}) limit {active_ceiling} exhausted before execution ({occupied} occupied)",
                                entry.profile_id, entry.effect_role
                            ),
                        ));
                    }
                    state.reservations.insert(
                        entry.reservation_id.clone(),
                        SharedBudgetReservation {
                            reservation_id: entry.reservation_id.clone(),
                            phase: SharedBudgetPhase::Reserved,
                            profile_digest: entry.profile_digest.clone(),
                            profile_id: entry.profile_id.clone(),
                            profile_version: entry.profile_version.clone(),
                            effect_role: entry.effect_role.clone(),
                            ceiling: entry.ceiling,
                            run_id: entry.run_id.clone(),
                            occurrence: entry.occurrence.clone(),
                            attempt: entry.attempt,
                            occupancy_ordinal: entry.occupancy_ordinal,
                            delivery_id: entry.delivery_id,
                            effect_identity_digest: entry.effect_identity_digest.clone(),
                            occupancy_digest_hex: entry.occupancy_digest_hex.clone(),
                            dispatch_digest_hex: entry.dispatch_digest_hex.clone(),
                            settlement_digest_hex: entry.settlement_digest_hex.clone(),
                            outcome: entry.outcome.clone(),
                            detail: entry.detail.clone(),
                        },
                    );
                }
                SharedBudgetPhase::Dispatched => {
                    let row = state
                        .reservations
                        .get_mut(&entry.reservation_id)
                        .ok_or_else(|| {
                            budget_error(
                                "shared_budget_transition_rejected",
                                format!(
                                    "cannot dispatch unreserved reservation {}",
                                    entry.reservation_id
                                ),
                            )
                        })?;
                    if row.effect_identity_digest != entry.effect_identity_digest {
                        return Err(budget_error(
                            "shared_budget_reservation_conflict",
                            "dispatch identity differs from reservation",
                        ));
                    }
                    match row.phase {
                        SharedBudgetPhase::Reserved => {
                            row.phase = SharedBudgetPhase::Dispatched;
                            row.delivery_id = entry.delivery_id;
                            row.dispatch_digest_hex
                                .clone_from(&entry.dispatch_digest_hex);
                            row.outcome.clone_from(&entry.outcome);
                            row.detail.clone_from(&entry.detail);
                        }
                        SharedBudgetPhase::Dispatched
                            if row.dispatch_digest_hex == entry.dispatch_digest_hex
                                && row.delivery_id == entry.delivery_id => {}
                        _ => {
                            return Err(budget_error(
                                "shared_budget_transition_rejected",
                                format!(
                                    "cannot transition reservation {} from {} to dispatched",
                                    entry.reservation_id,
                                    row.phase.as_str()
                                ),
                            ));
                        }
                    }
                }
                SharedBudgetPhase::NotSent => {
                    let row = state
                        .reservations
                        .get_mut(&entry.reservation_id)
                        .ok_or_else(|| {
                            budget_error(
                                "shared_budget_transition_rejected",
                                format!(
                                    "cannot release unknown reservation {}",
                                    entry.reservation_id
                                ),
                            )
                        })?;
                    match row.phase {
                        SharedBudgetPhase::Reserved | SharedBudgetPhase::Dispatched => {
                            row.phase = SharedBudgetPhase::NotSent;
                            row.outcome.clone_from(&entry.outcome);
                            row.detail.clone_from(&entry.detail);
                        }
                        SharedBudgetPhase::NotSent => {}
                        SharedBudgetPhase::Unknown | SharedBudgetPhase::Settled => {
                            return Err(budget_error(
                                "shared_budget_release_forbidden",
                                format!(
                                    "cannot release {} reservation {}; consumed/unknown allowance is immutable",
                                    row.phase.as_str(),
                                    entry.reservation_id
                                ),
                            ));
                        }
                    }
                }
                SharedBudgetPhase::Unknown => {
                    let row = state
                        .reservations
                        .get_mut(&entry.reservation_id)
                        .ok_or_else(|| {
                            budget_error(
                                "shared_budget_transition_rejected",
                                format!(
                                    "cannot mark unreserved reservation {} unknown",
                                    entry.reservation_id
                                ),
                            )
                        })?;
                    match row.phase {
                        SharedBudgetPhase::Reserved | SharedBudgetPhase::Dispatched => {
                            row.phase = SharedBudgetPhase::Unknown;
                            row.outcome.clone_from(&entry.outcome);
                            row.detail.clone_from(&entry.detail);
                        }
                        SharedBudgetPhase::Unknown => {}
                        SharedBudgetPhase::NotSent | SharedBudgetPhase::Settled => {
                            return Err(budget_error(
                                "shared_budget_transition_rejected",
                                format!(
                                    "cannot transition reservation {} from {} to unknown",
                                    entry.reservation_id,
                                    row.phase.as_str()
                                ),
                            ));
                        }
                    }
                }
                SharedBudgetPhase::Settled => {
                    let row = state
                        .reservations
                        .get_mut(&entry.reservation_id)
                        .ok_or_else(|| {
                            budget_error(
                                "shared_budget_transition_rejected",
                                format!(
                                    "cannot settle unreserved reservation {}",
                                    entry.reservation_id
                                ),
                            )
                        })?;
                    match row.phase {
                        SharedBudgetPhase::Reserved
                        | SharedBudgetPhase::Dispatched
                        | SharedBudgetPhase::Unknown => {
                            row.phase = SharedBudgetPhase::Settled;
                            row.settlement_digest_hex
                                .clone_from(&entry.settlement_digest_hex);
                            row.outcome.clone_from(&entry.outcome);
                            row.detail.clone_from(&entry.detail);
                        }
                        SharedBudgetPhase::Settled => {
                            if row.settlement_digest_hex != entry.settlement_digest_hex
                                || row.outcome != entry.outcome
                            {
                                return Err(budget_error(
                                    "shared_budget_settlement_conflict",
                                    format!(
                                        "reservation {} already settled with different material",
                                        entry.reservation_id
                                    ),
                                ));
                            }
                        }
                        SharedBudgetPhase::NotSent => {
                            return Err(budget_error(
                                "shared_budget_transition_rejected",
                                format!(
                                    "cannot settle released NotSent reservation {}",
                                    entry.reservation_id
                                ),
                            ));
                        }
                    }
                }
            }
        }
        Ok(state)
    }

    #[must_use]
    pub fn occupied_count(&self, profile_digest: &str, effect_role: &str) -> u32 {
        let count = self
            .reservations
            .values()
            .filter(|row| {
                row.profile_digest == profile_digest
                    && row.effect_role == effect_role
                    && row.phase.occupies_allowance()
            })
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    #[must_use]
    pub fn count_by_phase(
        &self,
        profile_digest: &str,
        effect_role: &str,
        phase: SharedBudgetPhase,
    ) -> u32 {
        let count = self
            .reservations
            .values()
            .filter(|row| {
                row.profile_digest == profile_digest
                    && row.effect_role == effect_role
                    && row.phase == phase
            })
            .count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// Projects authoritative durable reservations into `ProfileBudgetLedger`:
    /// - `model_calls` = settled + unknown (model)
    /// - `model_pending` = reserved + dispatched (model)
    /// - `tool_executions` = settled + unknown (tool)
    /// - `tool_pending` = reserved + dispatched (tool)
    #[must_use]
    pub fn to_profile_budget_ledger(&self) -> ProfileBudgetLedger {
        let mut ledger = ProfileBudgetLedger::default();
        for row in self.reservations.values() {
            match (row.effect_role.as_str(), row.phase) {
                ("model", SharedBudgetPhase::Settled | SharedBudgetPhase::Unknown) => {
                    *ledger
                        .model_calls
                        .entry(row.profile_digest.clone())
                        .or_insert(0) += 1;
                }
                ("model", SharedBudgetPhase::Reserved | SharedBudgetPhase::Dispatched) => {
                    *ledger
                        .model_pending
                        .entry(row.profile_digest.clone())
                        .or_insert(0) += 1;
                }
                ("tool", SharedBudgetPhase::Settled | SharedBudgetPhase::Unknown) => {
                    *ledger
                        .tool_executions
                        .entry(row.profile_digest.clone())
                        .or_insert(0) += 1;
                }
                ("tool", SharedBudgetPhase::Reserved | SharedBudgetPhase::Dispatched) => {
                    *ledger
                        .tool_pending
                        .entry(row.profile_digest.clone())
                        .or_insert(0) += 1;
                }
                _ => {}
            }
        }
        ledger
    }

    #[must_use]
    pub fn unknown_counts(&self) -> BTreeMap<String, u32> {
        let mut counts = BTreeMap::new();
        for row in self.reservations.values() {
            if row.phase == SharedBudgetPhase::Unknown {
                *counts.entry(row.profile_digest.clone()).or_insert(0) += 1;
            }
        }
        counts
    }

    #[must_use]
    pub fn settled_counts(&self) -> BTreeMap<String, u32> {
        let mut counts = BTreeMap::new();
        for row in self.reservations.values() {
            if row.phase == SharedBudgetPhase::Settled {
                *counts.entry(row.profile_digest.clone()).or_insert(0) += 1;
            }
        }
        counts
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut profiles = BTreeMap::<String, Value>::new();
        let all_digests: BTreeSet<&String> = self
            .ceilings
            .keys()
            .map(|(d, _)| d)
            .chain(self.reservations.values().map(|r| &r.profile_digest))
            .collect();
        for digest in all_digests {
            let model_ceiling = self
                .ceilings
                .get(&(digest.clone(), "model".to_owned()))
                .copied();
            let tool_ceiling = self
                .ceilings
                .get(&(digest.clone(), "tool".to_owned()))
                .copied();
            profiles.insert(
                digest.clone(),
                json!({
                    "model_ceiling": model_ceiling,
                    "model_reserved": self.count_by_phase(digest, "model", SharedBudgetPhase::Reserved),
                    "model_dispatched": self.count_by_phase(digest, "model", SharedBudgetPhase::Dispatched),
                    "model_unknown": self.count_by_phase(digest, "model", SharedBudgetPhase::Unknown),
                    "model_settled": self.count_by_phase(digest, "model", SharedBudgetPhase::Settled),
                    "model_not_sent": self.count_by_phase(digest, "model", SharedBudgetPhase::NotSent),
                    "model_occupied": self.occupied_count(digest, "model"),
                    "tool_ceiling": tool_ceiling,
                    "tool_reserved": self.count_by_phase(digest, "tool", SharedBudgetPhase::Reserved),
                    "tool_dispatched": self.count_by_phase(digest, "tool", SharedBudgetPhase::Dispatched),
                    "tool_unknown": self.count_by_phase(digest, "tool", SharedBudgetPhase::Unknown),
                    "tool_settled": self.count_by_phase(digest, "tool", SharedBudgetPhase::Settled),
                    "tool_not_sent": self.count_by_phase(digest, "tool", SharedBudgetPhase::NotSent),
                    "tool_occupied": self.occupied_count(digest, "tool"),
                }),
            );
        }
        json!({
            "profiles": profiles,
            "reservations": self.reservations.values().map(|r| json!({
                "reservation_id": r.reservation_id,
                "phase": r.phase.as_str(),
                "profile_digest": r.profile_digest,
                "profile_id": r.profile_id,
                "effect_role": r.effect_role,
                "ceiling": r.ceiling,
                "run_id": r.run_id,
                "occurrence": r.occurrence,
                "attempt": r.attempt,
                "occupancy_ordinal": r.occupancy_ordinal,
                "delivery_id": r.delivery_id,
                "outcome": r.outcome,
            })).collect::<Vec<_>>(),
        })
    }
}

fn decode_entries(
    state: &ProtectedAppendState,
) -> Result<Vec<(String, String, SharedBudgetEntry)>, CompositionError> {
    let mut rows = Vec::new();
    for record in state.stream().records() {
        if !record
            .core
            .narrative_category
            .starts_with(SHARED_BUDGET_FACT_PREFIX)
        {
            return Err(budget_error(
                "shared_budget_stream_corrupt",
                format!(
                    "unexpected narrative category {:?}",
                    record.core.narrative_category
                ),
            ));
        }
        let reference = record.core.primary_evidence_refs.first().ok_or_else(|| {
            budget_error(
                "shared_budget_stream_corrupt",
                "shared budget record lacks primary evidence",
            )
        })?;
        let material = reference.identity_reference.clone();
        let expected_digest = fact_digest(&material);
        if reference.evidence_digest.as_hex() != expected_digest {
            return Err(budget_error(
                "shared_budget_digest_mismatch",
                "shared budget evidence digest mismatch",
            ));
        }
        let decoded = SharedBudgetEntry::decode(&material)?;
        if decoded.identity() != record.core.idempotency_key {
            return Err(budget_error(
                "shared_budget_identity_mismatch",
                "shared budget entry identity does not match idempotency key",
            ));
        }
        rows.push((record.core.idempotency_key.clone(), material, decoded));
    }
    Ok(rows)
}

/// Authoritative P41/P35/P43/P36 store for shared Profile execution budgets.
pub struct DurableSharedBudgetStore {
    root: PathBuf,
    outer_session: String,
    project: String,
    outer_key: String,
    approved_root_digest: String,
    grant_id: String,
    store: LocalDurableTransactionStore,
    state: ProtectedAppendState,
    authority: VerifiedLocalStoreAuthority,
    entries: Vec<(String, String, SharedBudgetEntry)>,
    materialized: SharedBudgetState,
}

impl DurableSharedBudgetStore {
    #[must_use]
    pub fn outer_key(outer_session: &str, project: &str) -> String {
        fact_digest(&format!(
            "agentflow.r33.outer\x1f{outer_session}\x1f{project}"
        ))
    }

    pub fn open(
        host_authority: &R32HostAuthority,
        outer_session: &str,
        project: &str,
    ) -> Result<Self, CompositionError> {
        if host_authority.root_class() == HostRootClass::ReadOnlyR31Root {
            return Err(budget_error(
                "shared_budget_root_forbidden",
                "read-only R31 root cannot open a durable shared Profile budget store",
            ));
        }
        let outer_key = Self::outer_key(outer_session, project);
        let approved_root = host_authority.approved_root();
        let approved_root_digest = fact_digest(&approved_root.to_string_lossy());
        let parent = approved_root.join(SHARED_BUDGET_LEAF);
        let store_dir = parent.join(&outer_key);
        let mutex = process_store_mutex(&store_dir);
        let _proc_guard = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::fs::create_dir_all(&store_dir).map_err(|error| {
            budget_error(
                "shared_budget_store_unavailable",
                format!("{}: {error}", store_dir.display()),
            )
        })?;
        let canonical = store_dir.canonicalize().map_err(|error| {
            budget_error(
                "shared_budget_store_unavailable",
                format!("{}: {error}", store_dir.display()),
            )
        })?;
        if !canonical.starts_with(approved_root) {
            return Err(budget_error(
                "shared_budget_root_escape",
                "shared budget store escaped approved root",
            ));
        }
        let request = store_genesis_request(&outer_key);
        if !canonical.join("commit.pointer").exists() {
            let record = store_writer_record(&outer_key, "genesis")?;
            let admission = admit_fresh_genesis(&canonical, &request, record).map_err(|error| {
                budget_error("shared_budget_genesis_failed", error.code().to_owned())
            })?;
            admission.publish(None).map_err(|error| {
                budget_error("shared_budget_genesis_failed", error.code().to_owned())
            })?;
        }
        Self::reopen_inner(
            canonical,
            outer_session.to_owned(),
            project.to_owned(),
            outer_key,
            approved_root_digest,
            R32_GRANT_ID.to_owned(),
            &request,
        )
    }

    fn reopen_inner(
        canonical: PathBuf,
        outer_session: String,
        project: String,
        outer_key: String,
        approved_root_digest: String,
        grant_id: String,
        request: &GenesisRequest,
    ) -> Result<Self, CompositionError> {
        let mut session = VerifiedLocalBootstrapSession::open(
            &canonical,
            store_reader_record(&outer_key, "bootstrap")?,
            BootstrapLockMode::CooperativeExisting,
        )
        .map_err(|error| budget_error("shared_budget_open_failed", error.code().to_owned()))?;
        let observation = session
            .bootstrap_current()
            .map_err(|error| budget_error("shared_budget_open_failed", error.code().to_owned()))?;
        let state = observation.state().cloned().ok_or_else(|| {
            budget_error(
                "shared_budget_open_failed",
                "bootstrap returned no protected state",
            )
        })?;
        let store = observation.into_store_handle().ok_or_else(|| {
            budget_error(
                "shared_budget_open_failed",
                "bootstrap returned no store handle",
            )
        })?;
        let authority = resolve_local_store_authority(&canonical, request)
            .map_err(|error| budget_error("shared_budget_open_failed", error.code().to_owned()))?;
        let entries = decode_entries(&state)?;
        let decoded: Vec<SharedBudgetEntry> = entries.iter().map(|(_, _, e)| e.clone()).collect();
        let materialized =
            SharedBudgetState::derive(&decoded, &outer_session, &project, &approved_root_digest)?;
        Ok(Self {
            root: canonical,
            outer_session,
            project,
            outer_key,
            approved_root_digest,
            grant_id,
            store,
            state,
            authority,
            entries,
            materialized,
        })
    }

    /// Reloads the latest committed disk state into this handle.
    pub fn reload(&mut self) -> Result<(), CompositionError> {
        let mutex = process_store_mutex(&self.root);
        let _proc_guard = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.reload_unlocked()
    }

    fn reload_unlocked(&mut self) -> Result<(), CompositionError> {
        let request = store_genesis_request(&self.outer_key);
        let fresh = Self::reopen_inner(
            self.root.clone(),
            self.outer_session.clone(),
            self.project.clone(),
            self.outer_key.clone(),
            self.approved_root_digest.clone(),
            self.grant_id.clone(),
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
    pub fn state(&self) -> &SharedBudgetState {
        &self.materialized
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
    pub fn root_path(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn outer_scope(&self) -> (&str, &str) {
        (&self.outer_session, &self.project)
    }

    /// Atomically checks latest committed shared Profile budget on disk and
    /// persists a `Reserved` entry under P35 writer guard + P43 + P36 CAS
    /// BEFORE any business invocation occurs.
    pub fn reserve_before_execution(
        &mut self,
        binding: &SharedBudgetBinding,
    ) -> Result<SharedBudgetPermit, CompositionError> {
        let reservation_id = binding.reservation_id(&self.outer_key);
        let entry = SharedBudgetEntry {
            reservation_id: reservation_id.clone(),
            phase: SharedBudgetPhase::Reserved,
            outer_session: self.outer_session.clone(),
            project: self.project.clone(),
            approved_root_digest: self.approved_root_digest.clone(),
            grant_id: self.grant_id.clone(),
            profile_digest: binding.profile_digest.clone(),
            profile_id: binding.profile_id.clone(),
            profile_version: binding.profile_version.clone(),
            effect_role: binding.effect_role.clone(),
            ceiling: binding.ceiling,
            run_id: binding.run_id.clone(),
            occurrence: binding.occurrence.clone(),
            attempt: binding.attempt,
            occupancy_ordinal: binding.occupancy_ordinal,
            delivery_id: 0,
            effect_identity_digest: binding.effect_identity_digest(),
            occupancy_digest_hex: binding.occupancy_digest_hex.clone(),
            dispatch_digest_hex: String::new(),
            settlement_digest_hex: String::new(),
            outcome: "RESERVED_PRE_EXECUTION".to_owned(),
            detail: "durable pre-execution occupancy".to_owned(),
        };
        let revision = self.commit_entry_locked(entry)?;
        Ok(SharedBudgetPermit {
            reservation_id,
            profile_digest: binding.profile_digest.clone(),
            effect_role: binding.effect_role.clone(),
            ceiling: binding.ceiling,
            store_revision: revision,
        })
    }

    /// Transitions a reserved entry to `Dispatched` before business send.
    pub fn mark_dispatched(
        &mut self,
        reservation_id: &str,
        dispatch_digest_hex: &str,
        delivery_id: u64,
    ) -> Result<u64, CompositionError> {
        let entry = self.build_transition_entry(
            reservation_id,
            SharedBudgetPhase::Dispatched,
            delivery_id,
            Some(dispatch_digest_hex),
            None,
            "DISPATCHED_IN_FLIGHT",
            "before_actual_adapter_or_worker_send",
        )?;
        self.commit_entry_locked(entry)
    }

    /// Releases a `Reserved` or pre-send refused `Dispatched` reservation as
    /// `NotSent`. Never releases `Unknown` or `Settled`.
    pub fn mark_not_sent(
        &mut self,
        reservation_id: &str,
        detail: &str,
    ) -> Result<u64, CompositionError> {
        let entry = self.build_transition_entry(
            reservation_id,
            SharedBudgetPhase::NotSent,
            0,
            None,
            None,
            "NOT_SENT",
            detail,
        )?;
        self.commit_entry_locked(entry)
    }

    /// Marks an in-flight dispatched reservation as `Unknown`. Capacity stays
    /// permanently occupied.
    pub fn mark_unknown(
        &mut self,
        reservation_id: &str,
        detail: &str,
    ) -> Result<u64, CompositionError> {
        let entry = self.build_transition_entry(
            reservation_id,
            SharedBudgetPhase::Unknown,
            0,
            None,
            None,
            "UNKNOWN_OCCUPIED",
            detail,
        )?;
        self.commit_entry_locked(entry)
    }

    /// Settles a reservation with final completion evidence. Exact replay with
    /// identical `(settlement_digest_hex, outcome)` is idempotent; conflicting
    /// settlement material is rejected with `shared_budget_settlement_conflict`.
    pub fn settle(
        &mut self,
        reservation_id: &str,
        settlement_digest_hex: &str,
        outcome: &str,
        detail: &str,
    ) -> Result<u64, CompositionError> {
        let entry = self.build_transition_entry(
            reservation_id,
            SharedBudgetPhase::Settled,
            0,
            None,
            Some(settlement_digest_hex),
            outcome,
            detail,
        )?;
        self.commit_entry_locked(entry)
    }

    /// Revalidates from disk immediately before Worker job execution that this
    /// shared Profile budget reservation is genuinely in `Dispatched` state and
    /// bound to the exact `dispatch_digest_hex`.
    pub fn verify_worker_dispatched(
        &mut self,
        reservation_id: &str,
        dispatch_digest_hex: &str,
    ) -> Result<(), CompositionError> {
        self.reload()?;
        let row = self
            .materialized
            .reservations
            .get(reservation_id)
            .ok_or_else(|| {
                budget_error(
                    "shared_budget_worker_reservation_missing",
                    format!("reservation {reservation_id} missing on disk before worker send"),
                )
            })?;
        if row.phase != SharedBudgetPhase::Dispatched
            || row.dispatch_digest_hex != dispatch_digest_hex
        {
            return Err(budget_error(
                "shared_budget_worker_dispatch_mismatch",
                format!(
                    "reservation {reservation_id} is in phase {} (expected dispatched with matching digest)",
                    row.phase.as_str()
                ),
            ));
        }
        Ok(())
    }

    /// Recovery reconciliation against complete committed R32 Run facts:
    /// ensures every receipted or unknown Profile effect in the referenced runs
    /// is reflected as `Settled` or `Unknown` in the durable shared budget
    /// store so historical consumption can never be refreshed or lost.
    pub fn reconcile_from_run_facts(
        &mut self,
        run_root: &Path,
        run_ids: &[String],
        profile_ceilings: &BTreeMap<String, (String, String, u32, u32)>,
    ) -> Result<(), CompositionError> {
        self.reload()?;
        for run_id in run_ids {
            let view =
                DurableRunStore::open_view_from_store(run_root, run_id).map_err(|error| {
                    budget_error(
                        "shared_budget_run_unavailable",
                        format!(
                            "cannot open historical run {run_id} for budget reconciliation: {error}"
                        ),
                    )
                })?;
            let state = verify_r32_facts(run_id, view.facts())
                .map_err(DurableRunError::into_composition_error)?;
            let unknown_digests: BTreeSet<String> = state
                .unknown_effects()
                .into_iter()
                .filter_map(|e| e.digest().ok())
                .collect();
            let adapter_roles: BTreeMap<String, String> = state
                .execution_seal
                .as_ref()
                .and_then(|seal| seal.handler_closure["adapter_identities"].as_array())
                .map(|rows| {
                    rows.iter()
                        .filter_map(|row| {
                            Some((
                                row["id"].as_str()?.to_owned(),
                                row["kind"].as_str()?.to_owned(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            for effect in &state.effects {
                if effect.profile_digest.is_empty() {
                    continue;
                }
                let role = match adapter_roles.get(&effect.adapter_id).map(String::as_str) {
                    Some("tool") => "tool",
                    _ => "model",
                };
                let (profile_id, profile_version, model_cap, tool_cap) = if let Some(entry) =
                    profile_ceilings.get(&effect.profile_digest)
                {
                    entry.clone()
                } else if let Some(&existing_cap) = self
                    .materialized
                    .ceilings
                    .get(&(effect.profile_digest.clone(), role.to_owned()))
                {
                    (
                        "sealed-profile".to_owned(),
                        "1.0.0".to_owned(),
                        existing_cap,
                        existing_cap,
                    )
                } else {
                    return Err(budget_error(
                        "shared_budget_ceiling_missing",
                        format!(
                            "missing historical profile ceiling for profile_digest {} role {role}",
                            effect.profile_digest
                        ),
                    ));
                };
                let ceiling = if role == "model" { model_cap } else { tool_cap };
                let binding = SharedBudgetBinding {
                    profile_digest: effect.profile_digest.clone(),
                    profile_id,
                    profile_version,
                    effect_role: role.to_owned(),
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
                    occupancy_digest_hex: effect.occupancy_digest_hex.clone(),
                };
                let res_id = binding.reservation_id(&self.outer_key);
                match effect.phase.as_str() {
                    "receipt" => {
                        if !self.materialized.reservations.contains_key(&res_id) {
                            let _ = self.reserve_before_execution(&binding)?;
                        }
                        let row = self.materialized.reservations.get(&res_id).cloned();
                        if let Some(row) = row
                            && row.phase != SharedBudgetPhase::Settled
                            && row.phase != SharedBudgetPhase::NotSent
                        {
                            let settlement_digest = effect
                                .digest()
                                .unwrap_or_else(|_| fact_digest(&effect.identity()));
                            let _ = self.settle(
                                &res_id,
                                &settlement_digest,
                                &effect.outcome,
                                "reconciled_from_r32_receipt",
                            )?;
                        }
                    }
                    "dispatch" => {
                        let effect_digest = effect.digest().unwrap_or_default();
                        if unknown_digests.contains(&effect_digest) {
                            if !self.materialized.reservations.contains_key(&res_id) {
                                let _ = self.reserve_before_execution(&binding)?;
                            }
                            let row = self.materialized.reservations.get(&res_id).cloned();
                            if let Some(row) = row
                                && row.phase != SharedBudgetPhase::Unknown
                                && row.phase != SharedBudgetPhase::Settled
                            {
                                let _ = self.mark_unknown(
                                    &res_id,
                                    "reconciled_unknown_effect_from_r32_store",
                                )?;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn build_transition_entry(
        &mut self,
        reservation_id: &str,
        target_phase: SharedBudgetPhase,
        delivery_id: u64,
        dispatch_digest_hex: Option<&str>,
        settlement_digest_hex: Option<&str>,
        outcome: &str,
        detail: &str,
    ) -> Result<SharedBudgetEntry, CompositionError> {
        let mutex = process_store_mutex(&self.root);
        let _proc_guard = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.reload_unlocked()?;
        let row = self
            .materialized
            .reservations
            .get(reservation_id)
            .ok_or_else(|| {
                budget_error(
                    "shared_budget_reservation_missing",
                    format!("reservation {reservation_id} does not exist"),
                )
            })?
            .clone();
        Ok(SharedBudgetEntry {
            reservation_id: row.reservation_id,
            phase: target_phase,
            outer_session: self.outer_session.clone(),
            project: self.project.clone(),
            approved_root_digest: self.approved_root_digest.clone(),
            grant_id: self.grant_id.clone(),
            profile_digest: row.profile_digest,
            profile_id: row.profile_id,
            profile_version: row.profile_version,
            effect_role: row.effect_role,
            ceiling: row.ceiling,
            run_id: row.run_id,
            occurrence: row.occurrence,
            attempt: row.attempt,
            occupancy_ordinal: row.occupancy_ordinal,
            delivery_id: if delivery_id > 0 {
                delivery_id
            } else {
                row.delivery_id
            },
            effect_identity_digest: row.effect_identity_digest,
            occupancy_digest_hex: row.occupancy_digest_hex,
            dispatch_digest_hex: dispatch_digest_hex.map_or(row.dispatch_digest_hex, str::to_owned),
            settlement_digest_hex: settlement_digest_hex
                .map_or(row.settlement_digest_hex, str::to_owned),
            outcome: outcome.to_owned(),
            detail: detail.to_owned(),
        })
    }

    fn commit_entry_locked(&mut self, entry: SharedBudgetEntry) -> Result<u64, CompositionError> {
        let mutex = process_store_mutex(&self.root);
        let _proc_guard = mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Acquire OS-level P35 file writer guard BEFORE reloading disk state via
        // `recover_current_state_under_writer`, so cross-thread and cross-process
        // competitors strictly serialize on the final budget slot without reader-lock contention.
        let mut guard_attempts = 0usize;
        let guard = loop {
            match LocalKernelWriterGuard::acquire(
                &self.root,
                store_writer_record(&self.outer_key, "commit")?,
            ) {
                Ok(guard) => break guard,
                Err(_) if guard_attempts < 64 => {
                    guard_attempts += 1;
                    std::thread::yield_now();
                }
                Err(error) => {
                    return Err(budget_error(
                        "shared_budget_writer_guard_unavailable",
                        format!("writer guard unavailable: {error:?}"),
                    ));
                }
            }
        };
        if let Some(recovered_state) = self
            .store
            .recover_current_state_under_writer(&guard)
            .map_err(|error| budget_error("shared_budget_reload_failed", error.code().to_owned()))?
        {
            let entries = decode_entries(&recovered_state)?;
            let decoded: Vec<SharedBudgetEntry> =
                entries.iter().map(|(_, _, e)| e.clone()).collect();
            let materialized = SharedBudgetState::derive(
                &decoded,
                &self.outer_session,
                &self.project,
                &self.approved_root_digest,
            )?;
            self.state = recovered_state;
            self.entries = entries;
            self.materialized = materialized;
        }

        let identity = entry.identity();
        let fact_kind = entry.fact_kind();
        let material = entry.encode()?;

        if let Some((_, existing_material, _)) =
            self.entries.iter().find(|(id, _, _)| id == &identity)
        {
            if existing_material == &material {
                drop(guard);
                return Ok(self.store.revision());
            }
            drop(guard);
            let conflict_code = if entry.phase == SharedBudgetPhase::Settled {
                "shared_budget_settlement_conflict"
            } else {
                "shared_budget_reservation_conflict"
            };
            return Err(budget_error(
                conflict_code,
                format!(
                    "shared budget identity {identity:?} already committed with different material"
                ),
            ));
        }

        let mut candidate_entries: Vec<SharedBudgetEntry> =
            self.entries.iter().map(|(_, _, e)| e.clone()).collect();
        candidate_entries.push(entry.clone());
        let next_materialized = SharedBudgetState::derive(
            &candidate_entries,
            &self.outer_session,
            &self.project,
            &self.approved_root_digest,
        )?;

        let digest = fact_digest(&material);
        let reference = PrimaryEvidenceRef::new(
            "BudgetUsageEvidence",
            "af-effect-runtime",
            &material,
            &digest,
        )
        .map_err(|error| budget_error("shared_budget_evidence_failed", format!("{error}")))?;
        let record = AuditRecordCore {
            record_type: FACT_RECORD_TYPE.to_owned(),
            primary_evidence_refs: vec![reference],
            narrative_category: fact_kind.to_owned(),
            idempotency_key: identity.clone(),
        };
        let (mut next_stream, next_ledger) = self.state.clone().into_parts();
        let expected_head = next_stream.head();
        let _ = next_stream
            .append(
                expected_head.as_ref(),
                "af-r34-shared-budget-writer",
                record,
            )
            .map_err(|error| budget_error("shared_budget_stream_failed", format!("{error}")))?;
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
                budget_error("shared_budget_cas_failed", error.code().to_owned())
            });
        drop(guard);
        let receipt = receipt?;

        if receipt.outcome.as_str() == "ORIGINAL_COMMIT" {
            self.state = next_state;
            self.entries.push((identity, material, entry));
            self.materialized = next_materialized;
        }
        Ok(receipt.state_revision)
    }
}
