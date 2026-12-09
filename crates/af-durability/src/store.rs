//! The transactional durability store: the single-process internal model of
//! durable state (SPEC P5 §3.2).
//!
//! Commit model: every mutating operation builds a **staged full clone** of
//! the durable state and installs it with one atomic swap. Nothing partial
//! is ever observable; dropping or failing before the swap leaves the
//! committed state exactly as before — which is precisely the modeled
//! pre-commit crash. Failpoints make crash points explicit and recorded
//! (never silent), enabling the systematic crash matrix (SPEC P5 §9).
//!
//! Linearization: every staged transaction records the store `state_version`
//! it was built on; the swap is rejected as `StaleBase` if a concurrent
//! transaction already committed. This is the model's CAS point — it proves
//! gate mutual exclusion and ownership takeover ordering without any
//! process mutex and without sleeps (deterministic scheduling only).
//!
//! AUTHORITY NOTE: this in-memory store is the *model* of durable storage,
//! not a durable backend. No real storage engine exists in this repository
//! (SPEC P5 §3.3), so cross-process durable recovery is NOT claimed.

use crate::candidate::ExternalSemanticCandidate;
use crate::checkpoint::{CheckpointStateSnapshot, PlanPin};
use crate::error::DurabilityError;
use crate::fencing::{JournalWriterFence, RunIdentity, RunOwnerGeneration, RunOwnershipRecord};
use crate::gate::AcceptanceGate;
use crate::journal::{AppendOutcome, DedupeInput, JournalEventEnvelope, JournalState};
use crate::outbox::{AckKind, CommandId, DeliveryId, DispatchOutcome, OutboxState};
use crate::turn::{CommittedTurn, TurnCommitDigest, TurnCommitOutcome, TurnKey};
use af_reference_interpreter::{
    EventPayload, InternalDecisionProposal, ReferenceSemanticState, RunContext,
};
use af_spec::opcodes::DECISION_EVENT_MAP;
use std::collections::BTreeMap;

/// One committed durable snapshot of the model.
#[derive(Debug, Clone)]
pub struct StoreState {
    pub run: RunIdentity,
    pub ownership: RunOwnershipRecord,
    pub journal: JournalState,
    pub pending: crate::candidate::PendingFactStore,
    /// The materialized semantic state pointer (committed derivative of the
    /// journal — never an independent truth).
    pub state: ReferenceSemanticState,
    /// Monotonic commit version (CAS base for every staged transaction).
    pub state_version: u64,
    /// Committed turn records, keyed by internal `TurnId`.
    pub turns: BTreeMap<TurnKey, CommittedTurn>,
    pub outbox: OutboxState,
    /// Dispatch watermark: the last durably claimed dispatch generation.
    pub dispatch_watermark: u64,
    pub checkpoints: Vec<CheckpointStateSnapshot>,
    /// Explicit reducer revision recorded when this run was created.
    /// Empty means unbound. This is not a journal event and not a checkpoint field.
    pub reducer_revision: &'static str,
}

/// Explicit crash points (v6 §12.4 failpoint discipline; SPEC P5 §9). A
/// fired failpoint is *recorded*, never silent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Failpoint {
    /// Crash right before an external append commits.
    BeforeGateAdmit,
    /// Crash while the external append transaction is mid-flight.
    MidExternalAppend,
    /// Crash inside `AppendTurn`, before the atomic swap.
    MidTurnCommit,
    /// Crash immediately after the `AppendTurn` swap (caller response lost).
    AfterTurnCommit,
    /// Crash before an outbox dispatch claim commits.
    BeforeCommandDelivery,
    /// Crash after a delivery committed, before its ACK is processed.
    AfterDeliveryBeforeAck,
    /// Crash before a checkpoint persists.
    BeforeCheckpointPersist,
    /// The checkpoint persists with a torn/corrupt closure digest.
    CheckpointTruncated,
}

/// One recorded modeled crash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrashRecord {
    pub failpoint: Failpoint,
    pub at_version: u64,
    pub note: &'static str,
}

/// Admission outcome of the acceptance gate.
pub type AdmissionOutcome = AppendOutcome;

/// Complete verified materials for an execution-capable recovery. Construction
/// still rechecks journal, outbox, turns, semantic projection and checkpoints;
/// the R32 grant/ownership layer is separately responsible for authorizing the
/// supplied `ownership` record.
#[derive(Debug, Clone)]
pub struct VerifiedRecoveredStoreParts {
    pub run: RunIdentity,
    pub ownership: RunOwnershipRecord,
    pub journal: Vec<JournalEventEnvelope>,
    pub state: ReferenceSemanticState,
    pub state_version: u64,
    pub turns: Vec<CommittedTurn>,
    pub outbox_entries: Vec<crate::outbox::OutboxEntry>,
    pub checkpoints: Vec<CheckpointStateSnapshot>,
    pub plan: PlanPin,
}

/// The per-Run durability store (model of durable storage).
#[derive(Debug, Clone)]
pub struct DurabilityStore {
    committed: StoreState,
    failpoints: std::collections::BTreeSet<Failpoint>,
    crash_log: Vec<CrashRecord>,
}

impl DurabilityStore {
    /// A fresh store for one Run: no journal, no owner, empty pending
    /// ingress.
    #[must_use]
    pub fn new(run: RunIdentity) -> Self {
        Self {
            committed: StoreState {
                state: ReferenceSemanticState::new(RunContext {
                    run_id: run.run_id.clone(),
                    execution_epoch: u32::try_from(run.epoch.0).unwrap_or(u32::MAX),
                }),
                run,
                ownership: RunOwnershipRecord::fresh(),
                journal: JournalState::default(),
                pending: crate::candidate::PendingFactStore::default(),
                state_version: 0,
                turns: BTreeMap::new(),
                outbox: OutboxState::default(),
                dispatch_watermark: 0,
                checkpoints: Vec::new(),
                reducer_revision: af_reference_interpreter::REDUCER_CLOSURE_REVISION,
            },
            failpoints: std::collections::BTreeSet::new(),
            crash_log: Vec::new(),
        }
    }

    /// Consumes the store and returns its committed snapshot (used to hand a
    /// fully staged candidate snapshot to [`Self::publish_staged`]).
    #[must_use]
    pub fn into_state(self) -> StoreState {
        self.committed
    }

    /// Seals the exact final candidate state (including any checkpoint and
    /// version increments) into an opaque publication token. The token binds
    /// the original live base separately from the staged turn base.
    pub fn seal_turn_publication(
        &self,
        live_base_version: u64,
        fence: &JournalWriterFence,
        committed: &CommittedTurn,
    ) -> Result<StagedPublication, DurabilityError> {
        self.check_fence(fence)?;
        let staged_turn = self.committed.turns.get(&committed.turn).ok_or_else(|| {
            DurabilityError::TurnStructural(
                "publication candidate is missing its committed turn".to_owned(),
            )
        })?;
        if staged_turn.digest != committed.digest
            || committed.state_projection_digest
                != crate::projection::SemanticStateProjection::of(&self.committed.state).digest()
        {
            return Err(DurabilityError::TurnDeterminismViolation {
                turn: committed.turn.label(),
            });
        }
        let final_state_digest =
            crate::journal::internal_sha2(format!("{:?}", self.committed).as_bytes());
        Ok(StagedPublication {
            live_base_version,
            final_state: self.committed.clone(),
            run: self.committed.run.clone(),
            fence: fence.clone(),
            turn: committed.turn.clone(),
            turn_digest: committed.digest,
            final_state_digest,
        })
    }

    /// Publishes only an opaque token sealed by the exact candidate Store.
    /// Current run/fence, original live-base CAS, complete final-state digest,
    /// turn digest and final projection are revalidated before the swap.
    pub fn publish_staged(
        &mut self,
        publication: StagedPublication,
    ) -> Result<(), DurabilityError> {
        if publication.run != self.committed.run {
            return Err(DurabilityError::RunIdentityMismatch {
                expected: self.committed.run.run_id.clone(),
                actual: publication.run.run_id,
            });
        }
        self.check_fence(&publication.fence)?;
        publication.fence.validate(
            &publication.final_state.run,
            &publication.final_state.ownership,
        )?;
        if publication.live_base_version != self.committed.state_version {
            return Err(DurabilityError::StaleBase {
                base_version: publication.live_base_version,
                current_version: self.committed.state_version,
            });
        }
        let actual_digest =
            crate::journal::internal_sha2(format!("{:?}", publication.final_state).as_bytes());
        let turn = publication
            .final_state
            .turns
            .get(&publication.turn)
            .ok_or_else(|| {
                DurabilityError::TurnStructural(
                    "publication token lost its committed turn".to_owned(),
                )
            })?;
        if actual_digest != publication.final_state_digest
            || turn.digest != publication.turn_digest
            || turn.state_projection_digest
                != crate::projection::SemanticStateProjection::of(&publication.final_state.state)
                    .digest()
        {
            return Err(DurabilityError::TurnDeterminismViolation {
                turn: publication.turn.label(),
            });
        }
        self.committed = publication.final_state;
        Ok(())
    }

    /// Reconstructs a **read-only** store snapshot from verified disk facts
    /// for cross-process semantic replay (AF-R31-DURABLE-GRANT-001).
    /// Ownership is explicitly cleared (`RunOwnershipRecord::fresh()`), so no
    /// writer fence is valid and this handle can never accept new writes or
    /// advance live execution.
    #[must_use]
    pub fn from_recovered_read_only(mut state: StoreState) -> Self {
        state.ownership = RunOwnershipRecord::fresh();
        state.pending = crate::candidate::PendingFactStore::default();
        Self {
            committed: state,
            failpoints: std::collections::BTreeSet::new(),
            crash_log: Vec::new(),
        }
    }

    /// Reconstructs an execution-capable store from verified R31 materials and
    /// an R32-authorized owner. This does not execute a handler or advance a
    /// turn; every structural relation is revalidated before a RunDriver may
    /// use the returned store.
    pub fn from_verified_execution_recovery(
        parts: VerifiedRecoveredStoreParts,
    ) -> Result<Self, DurabilityError> {
        if parts.ownership.holder.is_none() || parts.ownership.last_owner_generation.0 == 0 {
            return Err(DurabilityError::StaleOwner);
        }
        if parts.state.run.run_id != parts.run.run_id
            || u64::from(parts.state.run.execution_epoch) != parts.run.epoch.0
            || parts.state_version == 0
        {
            return Err(DurabilityError::RunIdentityMismatch {
                expected: parts.run.run_id.clone(),
                actual: parts.state.run.run_id.clone(),
            });
        }
        let journal = JournalState::from_verified_envelopes(&parts.run, &parts.journal)?;
        if parts.state.journal_head_seq != journal.head() {
            return Err(DurabilityError::TurnStructural(
                "recovered semantic journal head differs from the verified envelopes".to_owned(),
            ));
        }
        let outbox =
            crate::outbox::OutboxState::from_verified_entries(&parts.run, parts.outbox_entries)?;
        let mut turns = BTreeMap::new();
        for (index, committed) in parts.turns.iter().enumerate() {
            let expected_no = index as u64 + 1;
            if committed.turn.turn_no != expected_no
                || committed.turn.run_id != parts.run.run_id
                || committed.turn.epoch != parts.run.epoch.0
                || committed.processed_seq > journal.head()
            {
                return Err(DurabilityError::TurnStructural(format!(
                    "recovered turn {expected_no} has invalid identity/cursor"
                )));
            }
            if let Some(previous) = turns.values().last() as Option<&CommittedTurn>
                && previous.processed_seq > committed.processed_seq
            {
                return Err(DurabilityError::TurnStructural(
                    "recovered turn cursors move backwards".to_owned(),
                ));
            }
            turns.insert(committed.turn.clone(), committed.clone());
        }
        let Some(last_turn) = turns.values().last() else {
            return Err(DurabilityError::TurnStructural(
                "execution recovery requires at least the bootstrap turn".to_owned(),
            ));
        };
        let projection = crate::projection::SemanticStateProjection::of(&parts.state).digest();
        if last_turn.state_projection_digest != projection
            || parts.state.processed_journal_seq != last_turn.processed_seq
        {
            return Err(DurabilityError::TurnDeterminismViolation {
                turn: "recovered final projection/processed cursor differs from the last turn"
                    .to_owned(),
            });
        }
        for checkpoint in &parts.checkpoints {
            checkpoint
                .validate(
                    &parts.run.run_id,
                    parts.run.epoch.0,
                    &parts.plan,
                    &journal.events,
                )
                .map_err(|error| {
                    DurabilityError::TurnStructural(format!(
                        "recovered checkpoint validation failed: {error:?}"
                    ))
                })?;
        }
        Ok(Self {
            committed: StoreState {
                run: parts.run,
                ownership: parts.ownership,
                journal,
                pending: crate::candidate::PendingFactStore::default(),
                state: parts.state,
                state_version: parts.state_version,
                turns,
                outbox,
                dispatch_watermark: 0,
                checkpoints: parts.checkpoints,
                reducer_revision: af_reference_interpreter::REDUCER_CLOSURE_REVISION,
            },
            failpoints: std::collections::BTreeSet::new(),
            crash_log: Vec::new(),
        })
    }

    /// Replays a committed turn into a read-only recovered `StoreState`
    /// without assigning ownership.
    #[must_use]
    pub fn committed_state(&self) -> &StoreState {
        &self.committed
    }

    // -- accessors --------------------------------------------------------

    /// The current committed store version (CAS base for proposals).
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.committed.state_version
    }

    /// The committed materialized semantic state pointer.
    #[must_use]
    pub fn state(&self) -> &ReferenceSemanticState {
        &self.committed.state
    }

    /// The committed journal.
    #[must_use]
    pub fn journal(&self) -> &[JournalEventEnvelope] {
        &self.committed.journal.events
    }

    /// Reducer revision bound when this run was created. Empty means unbound.
    #[must_use]
    pub fn reducer_revision(&self) -> &str {
        self.committed.reducer_revision
    }

    /// A store whose journal must not be recovered under the corrected reducer.
    ///
    /// The revision is not inferred from journal bytes. This is not a second runtime.
    #[must_use]
    pub fn open_unbound_historical(run: RunIdentity) -> Self {
        let mut store = Self::new(run);
        store.committed.reducer_revision = "";
        store
    }

    /// A store explicitly bound to a historical reducer pin.
    ///
    /// The pin is supplied by the caller. It is not inferred from journal
    /// bytes, and this is not a second runtime.
    #[must_use]
    pub fn open_historical_revision(run: RunIdentity, revision: &'static str) -> Self {
        let mut store = Self::new(run);
        store.committed.reducer_revision = revision;
        store
    }

    /// Full committed-journal integrity verification (recovery entry check;
    /// unknown content fails closed, never skipped).
    ///
    /// # Errors
    /// [`DurabilityError::JournalSeqViolation`] /
    /// [`DurabilityError::UnknownJournalContent`].
    pub fn committed_journal_integrity(&self) -> Result<(), DurabilityError> {
        self.committed.journal.verify_integrity()
    }

    /// The derived acceptance gate (never stored — always derived from
    /// authoritative data).
    #[must_use]
    pub fn gate(&self) -> AcceptanceGate {
        AcceptanceGate::derive(
            self.committed.journal.head(),
            self.committed.state.processed_journal_seq,
        )
    }

    /// The committed outbox.
    #[must_use]
    pub const fn outbox(&self) -> &OutboxState {
        &self.committed.outbox
    }

    /// The pending durable ingress.
    #[must_use]
    pub const fn pending(&self) -> &crate::candidate::PendingFactStore {
        &self.committed.pending
    }

    /// The run identity.
    #[must_use]
    pub const fn run(&self) -> &RunIdentity {
        &self.committed.run
    }

    /// The ownership record.
    #[must_use]
    pub const fn ownership(&self) -> &RunOwnershipRecord {
        &self.committed.ownership
    }

    /// Committed turn records.
    pub fn turn_records(&self) -> impl Iterator<Item = &CommittedTurn> {
        self.committed.turns.values()
    }

    /// One committed turn record.
    #[must_use]
    pub fn turn(&self, turn: &TurnKey) -> Option<&CommittedTurn> {
        self.committed.turns.get(turn)
    }

    /// Checkpoints (committed only).
    #[must_use]
    pub fn checkpoints(&self) -> &[CheckpointStateSnapshot] {
        &self.committed.checkpoints
    }

    /// Recorded modeled crashes.
    #[must_use]
    pub fn crash_log(&self) -> &[CrashRecord] {
        &self.crash_log
    }

    /// Arms one failpoint (fault injection; SPEC P5 §9 requires real
    /// injection, not "no crash happened during testing").
    pub fn arm_failpoint(&mut self, failpoint: Failpoint) {
        self.failpoints.insert(failpoint);
    }

    /// Disarms all failpoints.
    pub fn disarm_all(&mut self) {
        self.failpoints.clear();
    }

    /// Simulates externally corrupted durable storage (broken disk /
    /// torn write): mutates committed state bypassing all validation, so
    /// recovery paths can be tested against genuinely bad data.
    pub fn inject_durable_corruption_for_failpoint_tests(&mut self, corruption: Corruption) {
        match corruption {
            Corruption::UnknownJournalVariant { at_seq } => {
                if let Some(event) = self
                    .committed
                    .journal
                    .events
                    .iter_mut()
                    .find(|event| event.journal_seq == at_seq)
                {
                    event.event_type = CORRUPT_EVENT_TYPE;
                }
            }
            Corruption::TruncateJournal { keep } => {
                self.committed.journal.events.truncate(keep);
            }
            Corruption::CorruptCheckpointClosure { index } => {
                if let Some(snapshot) = self.committed.checkpoints.get_mut(index) {
                    snapshot.state_projection_digest = [0u8; 32];
                }
            }
            Corruption::BreakSeqContinuity { at_position } => {
                if let Some(event) = self.committed.journal.events.get_mut(at_position) {
                    event.journal_seq += 10;
                }
            }
        }
    }

    // -- failpoint / commit plumbing --------------------------------------

    fn crash(&mut self, failpoint: Failpoint, note: &'static str) -> DurabilityError {
        let record = CrashRecord {
            failpoint,
            at_version: self.committed.state_version,
            note,
        };
        self.crash_log.push(record);
        DurabilityError::Crashed(failpoint)
    }

    fn armed(&self, failpoint: Failpoint) -> bool {
        self.failpoints.contains(&failpoint)
    }

    fn check_fence(&self, fence: &JournalWriterFence) -> Result<(), DurabilityError> {
        fence.validate(&self.committed.run, &self.committed.ownership)
    }

    // -- staged transactions (deterministic concurrency model) ------------

    /// Stages an ownership acquire on the current committed state. The
    /// returned [`StagedCommit`] is installed through [`DurabilityStore::install_staged`],
    /// whose version CAS linearizes concurrent acquires: both staged from
    /// the same base → only the first install wins.
    ///
    /// # Errors
    /// Never fails today (failpoints would fire at install).
    pub fn stage_ownership_acquire(&self, holder: &str) -> Result<StagedCommit, DurabilityError> {
        let mut staged = self.committed.clone();
        staged.ownership.acquire(holder);
        staged.state_version += 1;
        Ok(StagedCommit {
            base_version: self.committed.state_version,
            staged,
            label: STAGE_OWNERSHIP,
            run: self.committed.run.clone(),
            fence: None,
        })
    }

    /// Convenience single-writer path: stage + install on the current
    /// version.
    ///
    /// # Errors
    /// See [`DurabilityStore::install_staged`].
    pub fn acquire_ownership(
        &mut self,
        holder: &str,
    ) -> Result<RunOwnerGeneration, DurabilityError> {
        let staged = self.stage_ownership_acquire(holder)?;
        let generation = staged.staged.ownership.last_owner_generation;
        self.install_staged(staged)?;
        Ok(generation)
    }

    /// The fence the current owner would present (`None` without an owner).
    #[must_use]
    pub fn current_fence(&self) -> Option<JournalWriterFence> {
        self.committed
            .ownership
            .holder
            .is_some()
            .then(|| self.committed.ownership.fence_for(&self.committed.run))
    }

    // -- durable ingress --------------------------------------------------

    /// Durable ingress of one external candidate (v6 §24.11 pending fact
    /// store). Ingress assigns no canonical order and survives crashes.
    ///
    /// # Errors
    /// [`DurabilityError::RunIdentityMismatch`] / [`DurabilityError::EpochMismatch`].
    pub fn offer_candidate(
        &mut self,
        candidate: ExternalSemanticCandidate,
    ) -> Result<u64, DurabilityError> {
        if candidate.run_id != self.committed.run.run_id {
            return Err(DurabilityError::RunIdentityMismatch {
                expected: self.committed.run.run_id.clone(),
                actual: candidate.run_id,
            });
        }
        if candidate.execution_epoch != self.committed.run.epoch {
            return Err(DurabilityError::EpochMismatch {
                expected: self.committed.run.epoch.0,
                actual: candidate.execution_epoch.0,
            });
        }
        let mut staged = self.committed.clone();
        let ingress_order = staged.pending.offer(candidate);
        staged.state_version += 1;
        self.committed = staged;
        Ok(ingress_order)
    }

    // -- canonical acceptance gate ----------------------------------------

    /// Canonical acceptance of one pending candidate (v6 §24.5/§24.6):
    /// fence validation → EventKey dedupe/conflict → gate mutual exclusion
    /// → append at `head + 1`. A duplicate keeps the original event
    /// identity and consumes no new canonical seq.
    ///
    /// # Errors
    /// See [`DurabilityError`]: identity/epoch mismatch, conflict (fail
    /// closed), gate closed, stale fence, stale base, or an armed crash
    /// failpoint.
    pub fn admit_candidate(
        &mut self,
        fence: &JournalWriterFence,
        ingress_order: u64,
    ) -> Result<AppendOutcome, DurabilityError> {
        self.check_fence(fence)?;
        let fact = self
            .committed
            .pending
            .get(ingress_order)
            .ok_or(DurabilityError::CommandUnknown)?
            .candidate
            .clone();
        // P7 hardening: every fact entering a per-Run journal must carry
        // exactly this Run/epoch (v6 §24.5 per-Run journal; envelopes carry
        // run_id + execution_epoch). A valid local fence never admits a
        // foreign-run or stale-epoch fact (correlation isolation).
        if fact.run_id != self.committed.run.run_id {
            return Err(DurabilityError::RunIdentityMismatch {
                expected: self.committed.run.run_id.clone(),
                actual: fact.run_id,
            });
        }
        if fact.execution_epoch != self.committed.run.epoch {
            return Err(DurabilityError::EpochMismatch {
                expected: self.committed.run.epoch.0,
                actual: fact.execution_epoch.0,
            });
        }
        if self.armed(Failpoint::BeforeGateAdmit) {
            return Err(self.crash(
                Failpoint::BeforeGateAdmit,
                "candidate acceptance did not happen; fact stays pending",
            ));
        }
        // Pre-check dedupe/conflict against committed keys so a duplicate
        // or conflict is classified before any gate bookkeeping.
        let event_type = crate::journal::canonical_event_type(&fact.payload)?;
        let dedupe = crate::journal::dedupe_digest(event_type, &fact.dedupe);
        if let Some(existing) = self.committed.journal.classify(&fact.event_key, dedupe)? {
            let mut staged = self.committed.clone();
            staged.pending.take(ingress_order);
            staged.state_version += 1;
            self.committed = staged;
            return Ok(AppendOutcome::Duplicate {
                journal_seq: existing,
            });
        }
        let gate = self.gate();
        if !gate.open {
            return Err(DurabilityError::GateClosed {
                head: gate.head,
                processed: gate.processed,
            });
        }
        let staged = self.stage_admission(ingress_order)?;
        let outcome = staged
            .staged
            .journal
            .events
            .last()
            .map(|event| AppendOutcome::Accepted {
                journal_seq: event.journal_seq,
                event_id: event.event_id.clone(),
            })
            .ok_or(DurabilityError::CommandUnknown)?;
        self.install_staged(staged)?;
        Ok(outcome)
    }

    /// Stages one external admission on the current committed state (the
    /// transaction "in flight"). Install is CAS-linearized: two admissions
    /// staged from the same base cannot both cross the gate.
    ///
    /// # Errors
    /// Unknown pending fact; fence errors surface at the caller.
    pub fn stage_admission(&self, ingress_order: u64) -> Result<StagedCommit, DurabilityError> {
        let mut staged = self.committed.clone();
        let candidate = staged
            .pending
            .take(ingress_order)
            .ok_or(DurabilityError::CommandUnknown)?;
        staged.journal.append_external(&candidate)?;
        staged.state_version += 1;
        Ok(StagedCommit {
            base_version: self.committed.state_version,
            staged,
            label: STAGE_ADMISSION,
            run: self.committed.run.clone(),
            fence: self.current_fence(),
        })
    }

    /// Installs a staged transaction as the new committed state — the
    /// model's linearization point. The install is rejected `StaleBase` if
    /// any concurrent transaction already committed from the same base.
    ///
    /// # Errors
    /// [`DurabilityError::StaleBase`] on CAS failure, or an armed crash
    /// failpoint (recorded, nothing committed).
    pub fn install_staged(&mut self, staged: StagedCommit) -> Result<(), DurabilityError> {
        let mid_flight_failpoint = match staged.label {
            STAGE_ADMISSION => Some(Failpoint::MidExternalAppend),
            _ => None,
        };
        if let Some(failpoint) = mid_flight_failpoint {
            if self.armed(failpoint) {
                return Err(self.crash(
                    failpoint,
                    "external append transaction mid-flight; nothing committed",
                ));
            }
        }
        if staged.run != self.committed.run {
            return Err(DurabilityError::RunIdentityMismatch {
                expected: self.committed.run.run_id.clone(),
                actual: staged.run.run_id,
            });
        }
        match staged.label {
            STAGE_OWNERSHIP => {
                if staged.staged.ownership.last_owner_generation.0
                    != self.committed.ownership.last_owner_generation.0 + 1
                {
                    return Err(DurabilityError::StaleOwner);
                }
            }
            STAGE_ADMISSION | STAGE_TURN_COMMIT => {
                let fence = staged.fence.as_ref().ok_or(DurabilityError::StaleOwner)?;
                self.check_fence(fence)?;
            }
            _ => {
                return Err(DurabilityError::TurnStructural(
                    "unknown staged transaction label".to_owned(),
                ));
            }
        }
        if staged.base_version != self.committed.state_version {
            return Err(DurabilityError::StaleBase {
                base_version: staged.base_version,
                current_version: self.committed.state_version,
            });
        }
        self.committed = staged.staged;
        Ok(())
    }

    /// Appends `RunStarted` at seq 1 — the only pre-owner canonical event
    /// (no fence required, v6 §24.18).
    ///
    /// # Errors
    /// [`DurabilityError::JournalNotInitialized`] is the *inverse* case
    /// (first fact not RunStarted); an already-initialized journal fails
    /// closed.
    pub fn initialize_run(&mut self) -> Result<u64, DurabilityError> {
        if !self.committed.journal.events.is_empty() {
            return Err(DurabilityError::UnknownJournalContent {
                detail: "RunStarted is only legal as the first fact".to_owned(),
            });
        }
        let mut staged = self.committed.clone();
        let outcome =
            staged
                .journal
                .append_external(&crate::candidate::ExternalSemanticCandidate {
                    run_id: staged.run.run_id.clone(),
                    source: "platform".to_owned(),
                    target: String::new(),
                    execution_epoch: staged.run.epoch,
                    event_key: "run-started".to_owned(),
                    payload: EventPayload::RunStarted,
                    dedupe: DedupeInput("run-started".to_owned()),
                })?;
        staged.state_version += 1;
        self.committed = staged;
        Ok(match outcome {
            AppendOutcome::Accepted { journal_seq, .. }
            | AppendOutcome::Duplicate { journal_seq } => journal_seq,
        })
    }

    // -- AppendTurn ---------------------------------------------------------

    /// Commits one turn proposal atomically (the five-component
    /// `AppendTurn`). See [`crate::turn`] for the transaction semantics.
    ///
    /// # Errors
    /// Fence/identity validation, idempotency/determinism classification,
    /// CAS base check, structural validation (decision/command closure,
    /// gate arithmetic, state-pointer consistency), or an armed crash
    /// failpoint.
    pub fn commit_turn(
        &mut self,
        fence: &JournalWriterFence,
        proposal: crate::proposal::VerifiedProposal,
    ) -> Result<TurnCommitOutcome, DurabilityError> {
        let staged = self.stage_turn_commit(fence, proposal)?;
        self.install_turn_commit(staged)
    }

    /// Stages one turn commit **without swapping**: every validation
    /// [`Self::commit_turn`] performs runs here, and the staged full clone is
    /// returned to the caller. This is the Round31 durable-commit hook: the
    /// candidate turn is fully validated (and its durable fact can be
    /// published) *before* any memory state is installed, so a durable
    /// refusal leaves the committed state byte-identical to the pre-candidate
    /// state.
    ///
    /// # Errors
    /// Identical to [`Self::commit_turn`] up to (excluding) the swap.
    pub fn stage_turn_commit(
        &mut self,
        fence: &JournalWriterFence,
        proposal: crate::proposal::VerifiedProposal,
    ) -> Result<StagedTurn, DurabilityError> {
        self.check_fence(fence)?;
        let proposal = proposal.into_proposal();
        if proposal.turn.run_id != self.committed.run.run_id {
            return Err(DurabilityError::RunIdentityMismatch {
                expected: self.committed.run.run_id.clone(),
                actual: proposal.turn.run_id,
            });
        }
        if proposal.turn.epoch != self.committed.run.epoch.0 {
            return Err(DurabilityError::EpochMismatch {
                expected: self.committed.run.epoch.0,
                actual: proposal.turn.epoch,
            });
        }
        // Turn idempotency FIRST: an `AfterTurnCommit` crash means the
        // caller never saw the response and resubmits with a stale base
        // version — it must reach the idempotent path, not the CAS check.
        let digest = proposal.commit_digest();
        if let Some(existing) = self.committed.turns.get(&proposal.turn) {
            if existing.digest == digest {
                return Ok(StagedTurn::IdempotentDuplicate(Box::new(existing.clone())));
            }
            return Err(DurabilityError::TurnDeterminismViolation {
                turn: proposal.turn.label(),
            });
        }
        if proposal.base_version != self.committed.state_version {
            return Err(DurabilityError::StaleBase {
                base_version: proposal.base_version,
                current_version: self.committed.state_version,
            });
        }
        if proposal.fence_generation != self.committed.ownership.last_owner_generation {
            return Err(DurabilityError::StaleOwner);
        }
        // Gate arithmetic: a turn with an external stimulus interprets
        // exactly the last accepted fact (gate closed, lag exactly 1); a
        // no-event scheduling turn requires an open gate and no decisions.
        let head = self.committed.journal.head();
        let processed = self.committed.state.processed_journal_seq;
        match proposal.external_seq {
            Some(seq) if seq == head && processed + 1 == head => {}
            Some(seq) => {
                return Err(DurabilityError::TurnStructural(format!(
                    "external_seq {seq} is not the single unprocessed head {head} (processed {processed})"
                )));
            }
            None => {
                if !proposal.decisions.is_empty() {
                    return Err(DurabilityError::TurnStructural(
                        "no-event scheduling turn cannot append decisions".to_owned(),
                    ));
                }
                if !self.gate().open {
                    return Err(DurabilityError::GateClosed { head, processed });
                }
            }
        }
        // Decision closure: exactly the frozen five internal decisions, in
        // the frozen decision→event mapping.
        for (key, payload) in &proposal.decisions {
            if !payload.is_internal_decision() {
                return Err(DurabilityError::TurnStructural(format!(
                    "decision {key:?} is not an internal decision payload"
                )));
            }
            let event_type = payload.event_type();
            let decision = DECISION_EVENT_MAP
                .iter()
                .find(|(_, event)| *event == event_type)
                .map(|(decision, _)| *decision)
                .ok_or_else(|| {
                    DurabilityError::TurnStructural(format!(
                        "decision event {event_type:?} is outside DECISION_EVENT_MAP"
                    ))
                })?;
            InternalDecisionProposal::new(decision, payload.clone()).map_err(|error| {
                DurabilityError::TurnStructural(format!(
                    "decision mapping rejected {key:?}: {error}"
                ))
            })?;
        }
        // Processed-seq / head continuity: decisions extend the head, and
        // the processed pointer lands exactly on the new head.
        let expected_head = head + proposal.decisions.len() as u64;
        if proposal.processed_seq_after != expected_head {
            return Err(DurabilityError::TurnStructural(format!(
                "processed_seq_after {} must equal the post-turn head {expected_head}",
                proposal.processed_seq_after
            )));
        }
        if proposal.state_after.processed_journal_seq != proposal.processed_seq_after
            || proposal.state_after.journal_head_seq != expected_head
        {
            return Err(DurabilityError::TurnStructural(
                "state pointer disagrees with the proposed sequence bookkeeping".to_owned(),
            ));
        }
        if self.armed(Failpoint::MidTurnCommit) {
            return Err(self.crash(
                Failpoint::MidTurnCommit,
                "AppendTurn transaction mid-flight; nothing committed",
            ));
        }
        // ---- staged build: the five components, before any swap ----
        let mut staged = self.committed.clone();
        let decision_seqs = staged.journal.append_internal(&proposal.decisions)?;
        staged.state = proposal.state_after.clone();
        staged.state.processed_journal_seq = proposal.processed_seq_after;
        let command_ids = staged
            .outbox
            .create_for_turn(&staged.run, &proposal.commands)?;
        let projection = crate::projection::SemanticStateProjection::of(&staged.state);
        let committed_turn = CommittedTurn {
            turn: proposal.turn.clone(),
            digest,
            external_seq: proposal.external_seq,
            decision_events: decision_seqs
                .into_iter()
                .zip(proposal.decisions.iter().map(|(key, _)| key.clone()))
                .collect(),
            processed_seq: proposal.processed_seq_after,
            command_ids,
            state_projection_digest: projection.digest(),
        };
        staged
            .turns
            .insert(proposal.turn.clone(), committed_turn.clone());
        staged.state_version += 1;
        Ok(StagedTurn::Commit(Box::new(StagedTurnCommit {
            turn: StagedCommit {
                base_version: self.committed.state_version,
                staged,
                label: STAGE_TURN_COMMIT,
                run: self.committed.run.clone(),
                fence: Some(fence.clone()),
            },
            committed: committed_turn,
        })))
    }

    /// Installs a staged turn — the memory publication point. An
    /// idempotent-duplicate stage installs nothing and replays the original
    /// record; a commit stage is CAS-linearized on the staged base version,
    /// and the `AfterTurnCommit` failpoint fires after the swap (the turn IS
    /// committed, only the caller response is lost).
    ///
    /// # Errors
    /// [`DurabilityError::StaleBase`] on CAS failure, or an armed
    /// `AfterTurnCommit` crash failpoint (recorded; the swap already
    /// happened).
    pub fn install_turn_commit(
        &mut self,
        staged: StagedTurn,
    ) -> Result<TurnCommitOutcome, DurabilityError> {
        let commit = match staged {
            StagedTurn::IdempotentDuplicate(record) => {
                return Ok(TurnCommitOutcome::IdempotentDuplicate(record));
            }
            StagedTurn::Commit(commit) => *commit,
        };
        if commit.turn.run != self.committed.run {
            return Err(DurabilityError::RunIdentityMismatch {
                expected: self.committed.run.run_id.clone(),
                actual: commit.turn.run.run_id,
            });
        }
        let fence = commit
            .turn
            .fence
            .as_ref()
            .ok_or(DurabilityError::StaleOwner)?;
        self.check_fence(fence)?;
        let staged_turn = commit
            .turn
            .staged
            .turns
            .get(&commit.committed.turn)
            .ok_or_else(|| {
                DurabilityError::TurnStructural(
                    "staged commit is missing its exact turn record".to_owned(),
                )
            })?;
        if staged_turn.digest != commit.committed.digest
            || staged_turn.state_projection_digest
                != crate::projection::SemanticStateProjection::of(&commit.turn.staged.state)
                    .digest()
        {
            return Err(DurabilityError::TurnDeterminismViolation {
                turn: commit.committed.turn.label(),
            });
        }
        if commit.turn.base_version != self.committed.state_version {
            return Err(DurabilityError::StaleBase {
                base_version: commit.turn.base_version,
                current_version: self.committed.state_version,
            });
        }
        self.committed = commit.turn.staged;
        // Post-commit gate window: lag must be ∈ {0,1} on committed state.
        let window = AcceptanceGate::derive(
            self.committed.journal.head(),
            self.committed.state.processed_journal_seq,
        );
        debug_assert!(window.window_legal(), "gate window violated on commit");
        if self.armed(Failpoint::AfterTurnCommit) {
            // The swap already happened: the turn IS durable, only the
            // caller's response is lost (idempotent resubmission covers it).
            return Err(self.crash(
                Failpoint::AfterTurnCommit,
                "AppendTurn committed; caller response lost (idempotent resubmission)",
            ));
        }
        Ok(TurnCommitOutcome::Committed(Box::new(commit.committed)))
    }

    // -- outbox -------------------------------------------------------------

    /// Claims a pending command for delivery (dispatcher side). The claim
    /// is a durable transaction: it is linearized by the store CAS and a
    /// stale dispatch generation is rejected.
    ///
    /// # Errors
    /// Fence validation, [`DurabilityError::StaleDispatch`],
    /// [`DurabilityError::CommandUnknown`], stale base, or an armed crash
    /// failpoint.
    pub fn dispatch_command(
        &mut self,
        fence: &JournalWriterFence,
        dispatch_generation: crate::fencing::CommandDispatchGeneration,
        command_id: &CommandId,
    ) -> Result<DispatchOutcome, DurabilityError> {
        self.check_fence(fence)?;
        if dispatch_generation.0 < self.committed.dispatch_watermark {
            return Err(DurabilityError::StaleDispatch {
                presented: dispatch_generation.0,
                watermark: self.committed.dispatch_watermark,
            });
        }
        if self.armed(Failpoint::BeforeCommandDelivery) {
            return Err(self.crash(
                Failpoint::BeforeCommandDelivery,
                "delivery claim not committed; entry stays pending",
            ));
        }
        let mut staged = self.committed.clone();
        let outcome = staged.outbox.claim(dispatch_generation, command_id)?;
        staged.dispatch_watermark = staged.dispatch_watermark.max(dispatch_generation.0);
        staged.state_version += 1;
        self.committed = staged;
        Ok(outcome)
    }

    /// Records a handler ACK for one delivery. The ACK stays outbox
    /// bookkeeping: it is structurally impossible to turn it into a journal
    /// fact, and it never advances the workflow lifecycle.
    ///
    /// # Errors
    /// Fence validation, unknown delivery, or an armed crash failpoint.
    pub fn ack_delivery(
        &mut self,
        fence: &JournalWriterFence,
        delivery_id: DeliveryId,
        ack: AckKind,
    ) -> Result<CommandId, DurabilityError> {
        self.check_fence(fence)?;
        if self.armed(Failpoint::AfterDeliveryBeforeAck) {
            return Err(self.crash(
                Failpoint::AfterDeliveryBeforeAck,
                "delivery committed; ACK lost (redelivery must be a duplicate)",
            ));
        }
        let mut staged = self.committed.clone();
        let command_id = staged.outbox.acknowledge(delivery_id, ack)?;
        staged.state_version += 1;
        self.committed = staged;
        Ok(command_id)
    }

    /// Marks one delivery transport-retryable (same CommandId will be
    /// re-delivered; no workflow retry budget is consumed).
    ///
    /// # Errors
    /// Fence validation or unknown delivery.
    pub fn fail_delivery(
        &mut self,
        fence: &JournalWriterFence,
        delivery_id: DeliveryId,
    ) -> Result<CommandId, DurabilityError> {
        self.check_fence(fence)?;
        let mut staged = self.committed.clone();
        let command_id = staged.outbox.mark_retryable(delivery_id)?;
        staged.state_version += 1;
        self.committed = staged;
        Ok(command_id)
    }

    // -- checkpoint -----------------------------------------------------------

    /// Creates a checkpoint at a committed turn boundary (gate open — all
    /// accepted facts processed; v6 §24.19). Fence-gated like every write.
    ///
    /// # Errors
    /// Fence validation,
    /// [`DurabilityError::CheckpointNotAtTurnBoundary`], or an armed crash
    /// failpoint.
    pub fn create_checkpoint(
        &mut self,
        fence: &JournalWriterFence,
        plan: PlanPin,
        schema_version: u32,
    ) -> Result<CheckpointStateSnapshot, DurabilityError> {
        self.check_fence(fence)?;
        let gate = self.gate();
        if !gate.open {
            return Err(DurabilityError::CheckpointNotAtTurnBoundary {
                head: gate.head,
                processed: gate.processed,
            });
        }
        if self.armed(Failpoint::BeforeCheckpointPersist) {
            return Err(self.crash(
                Failpoint::BeforeCheckpointPersist,
                "checkpoint not persisted; recovery falls back",
            ));
        }
        let mut staged = self.committed.clone();
        let mut snapshot = CheckpointStateSnapshot::create(
            schema_version,
            &staged.run.run_id,
            staged.run.epoch.0,
            plan,
            staged.state.processed_journal_seq,
            staged.journal.anchor(),
            staged.state.clone(),
        );
        if self.armed(Failpoint::CheckpointTruncated) {
            // Torn write: the snapshot persists with a broken closure.
            snapshot.state_projection_digest = [0u8; 32];
        }
        staged.checkpoints.push(snapshot.clone());
        staged.state_version += 1;
        self.committed = staged;
        Ok(snapshot)
    }
}

/// Externally corrupted durable storage (fault injection; bypasses all
/// validation the way a genuinely broken storage layer would).
#[derive(Debug, Clone, Copy)]
pub enum Corruption {
    /// An envelope's event type becomes an unknown variant — recovery must
    /// fail closed (never skip).
    UnknownJournalVariant { at_seq: u64 },
    /// The journal tail is lost.
    TruncateJournal { keep: usize },
    /// A checkpoint's strong object closure digest is broken.
    CorruptCheckpointClosure { index: usize },
    /// Envelope seq continuity is broken at a journal position.
    BreakSeqContinuity { at_position: usize },
}

/// A deliberately unknown event-type marker for corruption injection.
const CORRUPT_EVENT_TYPE: &str = "CorruptUnknownJournalVariant";

/// Staged-transaction label: ownership acquire.
const STAGE_OWNERSHIP: &str = "ownership-acquire";
/// Staged-transaction label: external admission through the gate.
const STAGE_ADMISSION: &str = "gate-admission";
/// Staged-transaction label: the five-component AppendTurn.
const STAGE_TURN_COMMIT: &str = "turn-commit";

/// One staged turn-commit pipeline result: either a full commit payload
/// awaiting install, or an idempotent replay of the already-committed record.
#[derive(Debug, Clone)]
pub enum StagedTurn {
    /// The turn validated and staged; [`DurabilityStore::install_turn_commit`]
    /// publishes it to memory.
    Commit(Box<StagedTurnCommit>),
    /// Same `TurnId` + same digest already committed: nothing to install.
    IdempotentDuplicate(Box<CommittedTurn>),
}

/// A fully validated turn commit staged against a committed base, awaiting
/// [`DurabilityStore::install_turn_commit`] (the memory publication point).
/// Round31 durable-commit participants publish their fact between staging and
/// install, so a durable refusal leaves the committed state untouched.
#[derive(Debug, Clone)]
pub struct StagedTurnCommit {
    turn: StagedCommit,
    committed: CommittedTurn,
}

/// A transaction staged on a committed base, awaiting the CAS install
/// (the model's linearization point). Fields are provenance-only: callers
/// cannot rebase, substitute or forge a candidate through public literals.
#[derive(Debug, Clone)]
pub struct StagedCommit {
    base_version: u64,
    staged: StoreState,
    label: &'static str,
    run: RunIdentity,
    fence: Option<JournalWriterFence>,
}

impl StagedCommit {
    #[must_use]
    pub const fn base_version(&self) -> u64 {
        self.base_version
    }

    #[must_use]
    pub fn staged_state(&self) -> &StoreState {
        &self.staged
    }

    #[must_use]
    pub const fn label(&self) -> &'static str {
        self.label
    }
}

/// Opaque final publication token sealed by the exact candidate Store after
/// turn installation and checkpoint creation. It carries the original live
/// base separately from the staged turn base (external admission may have
/// advanced the candidate several times).
#[derive(Debug, Clone)]
pub struct StagedPublication {
    live_base_version: u64,
    final_state: StoreState,
    run: RunIdentity,
    fence: JournalWriterFence,
    turn: TurnKey,
    turn_digest: TurnCommitDigest,
    final_state_digest: [u8; 32],
}

impl StagedPublication {
    #[must_use]
    pub fn digest_hex(&self) -> String {
        hex::encode(self.final_state_digest)
    }
}
