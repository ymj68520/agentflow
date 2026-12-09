//! FakeTimerService: deterministic virtual-time timer side state (v6 §24.9;
//! SPEC P7 §7).
//!
//! * Time is explicit [`VirtualTime`] input. The crate source contains no
//!   wall clock, sleep or thread wait: reducer purity (v6 §24.6) extends to
//!   the simulation — the same `(registrations, advance-to)` inputs always
//!   produce the same ordered fire list.
//! * Timer semantic phases are `active / fired / closed` (v6 §24.9). The
//!   timer becomes **active when the reducer emitted ScheduleTimer and the
//!   outbox handler durably accepted it**, not at ACK transport time and not
//!   at physical registration.
//! * The service only produces [`ExternalSemanticCandidate`] values
//!   (`TimerFired`). Whether a fired timer changes workflow control is
//!   decided solely by the P5 Canonical Acceptance Gate + current P4 state:
//!   a candidate is never a fact, and a late fire after closure is inert.
//! * Side state here is **volatile** (like real timer registry side state);
//!   durable acceptance lives in the P5 `SimulatedHandler`. [`Self::crash_reset`]
//!   models losing the volatile table; re-registration after handler
//!   redelivery (Duplicate ACK) restores it idempotently.

use crate::identity::TimerId;
use af_durability::CommandDispatchGeneration;
use af_durability::{ExecutionEpoch, ExternalSemanticCandidate};
use af_reference_interpreter::EventPayload;
use std::collections::BTreeMap;

/// Explicit logical time (not a wall clock). Ordering of `VirtualTime` never
/// fixes canonical workflow order — JournalSeq does (v6 §4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct VirtualTime(pub u64);

impl std::fmt::Display for VirtualTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "vt{}", self.0)
    }
}

/// Timer side phases (v6 §24.9: `active/fired/closed`) plus the handler-FSM
/// cancel-before-schedule tombstone (v6 §24.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerPhase {
    Active,
    Fired,
    Closed,
    CancelTombstone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TimerRecord {
    slot: String,
    deadline: VirtualTime,
    phase: TimerPhase,
    generation: CommandDispatchGeneration,
}

/// A produced `TimerFired` candidate plus its deterministic timer identity.
/// It is still NOT a fact: the owner must offer/admit it through the P5 gate.
#[derive(Debug, Clone, PartialEq)]
pub struct TimerFireCandidate {
    pub timer: TimerId,
    pub slot: String,
    pub deadline: VirtualTime,
    pub candidate: ExternalSemanticCandidate,
}

/// Fail-closed timer service rejections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimerServiceError {
    /// A durable cancel tombstone blocks this slot: a late schedule cannot
    /// revive the timer.
    Tombstoned { slot: String },
    /// The presented dispatch generation is older than the recorded one.
    StaleGeneration { presented: u64, recorded: u64 },
    /// The slot already fired; a new schedule for the same deterministic
    /// slot cannot rearm it.
    AlreadyFired { slot: String },
    /// Fire requested for a timer not registered under this service.
    UnknownTimer { slot: String },
}

/// Result of a cancel delivery at the timer side state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerCancelOutcome {
    /// Active timer closed before firing.
    Closed,
    /// Cancel before schedule: tombstone recorded.
    TombstoneRecorded,
    /// Already fired/closed: no state change (cancel is inert).
    Inert,
}

/// The deterministic fake timer service (one Run per instance, like the
/// worker harness; cross-run isolation is structural by construction).
#[derive(Debug, Clone)]
pub struct FakeTimerService {
    timers: BTreeMap<String, TimerRecord>,
    run_id: String,
    epoch: ExecutionEpoch,
    /// Observed counters (test evidence; not semantic state).
    pub registrations: u64,
    pub fire_candidates_produced: u64,
}

impl Default for FakeTimerService {
    fn default() -> Self {
        Self::for_run(String::new(), ExecutionEpoch(0))
    }
}

impl FakeTimerService {
    /// Binds a fresh service to one run.
    #[must_use]
    pub fn for_run(run_id: impl Into<String>, epoch: ExecutionEpoch) -> Self {
        Self {
            timers: BTreeMap::new(),
            run_id: run_id.into(),
            epoch,
            registrations: 0,
            fire_candidates_produced: 0,
        }
    }

    /// The deterministic timer id for one slot (v6 §22.3 derived-id
    /// preference; internal derivation, not wire-frozen).
    #[must_use]
    pub fn id_for(slot: &str) -> TimerId {
        TimerId(format!("timer/{slot}"))
    }

    /// Activates a timer after ScheduleTimer was durably accepted by the
    /// handler. Re-registration with the same/greater generation is the
    /// crash-recovery path (idempotent); a stale generation is rejected; a
    /// tombstoned or already-fired slot cannot be rearmed.
    ///
    /// # Errors
    /// [`TimerServiceError`] fail-closed branches.
    pub fn register(
        &mut self,
        slot: &str,
        deadline: VirtualTime,
        generation: CommandDispatchGeneration,
    ) -> Result<TimerId, TimerServiceError> {
        if let Some(existing) = self.timers.get(slot) {
            match existing.phase {
                TimerPhase::CancelTombstone => {
                    return Err(TimerServiceError::Tombstoned {
                        slot: slot.to_owned(),
                    });
                }
                TimerPhase::Fired => {
                    return Err(TimerServiceError::AlreadyFired {
                        slot: slot.to_owned(),
                    });
                }
                TimerPhase::Active if generation < existing.generation => {
                    return Err(TimerServiceError::StaleGeneration {
                        presented: generation.0,
                        recorded: existing.generation.0,
                    });
                }
                // Same-generation redelivery (crash recovery) or failover:
                // no new timer, same id.
                TimerPhase::Active | TimerPhase::Closed => {
                    return Ok(Self::id_for(slot));
                }
            }
        }
        self.timers.insert(
            slot.to_owned(),
            TimerRecord {
                slot: slot.to_owned(),
                deadline,
                phase: TimerPhase::Active,
                generation,
            },
        );
        self.registrations += 1;
        Ok(Self::id_for(slot))
    }

    /// Applies a durably accepted CancelTimer: active → closed; absent →
    /// tombstone; fired/closed → inert (never un-fires).
    #[must_use]
    pub fn cancel(
        &mut self,
        slot: &str,
        generation: CommandDispatchGeneration,
    ) -> TimerCancelOutcome {
        let stale = self
            .timers
            .get(slot)
            .is_some_and(|record| generation < record.generation);
        if stale {
            // A stale dispatcher cannot cancel the current timer.
            return TimerCancelOutcome::Inert;
        }
        if let Some(record) = self.timers.get_mut(slot) {
            match record.phase {
                TimerPhase::Active => {
                    record.phase = TimerPhase::Closed;
                    TimerCancelOutcome::Closed
                }
                // Fired/closed/tombstoned: cancel never un-fires.
                TimerPhase::Fired | TimerPhase::Closed | TimerPhase::CancelTombstone => {
                    TimerCancelOutcome::Inert
                }
            }
        } else {
            self.timers.insert(
                slot.to_owned(),
                TimerRecord {
                    slot: slot.to_owned(),
                    deadline: VirtualTime(0),
                    phase: TimerPhase::CancelTombstone,
                    generation,
                },
            );
            TimerCancelOutcome::TombstoneRecorded
        }
    }

    /// The current side phase of one slot (ABSENT maps to `None`).
    #[must_use]
    pub fn phase_of(&self, slot: &str) -> Option<TimerPhase> {
        self.timers.get(slot).map(|record| record.phase)
    }

    /// Slots that would fire at or before `now`, in deterministic order
    /// `(deadline asc, slot asc)` — independent of any physical arrival.
    #[must_use]
    pub fn due_slots(&self, now: VirtualTime) -> Vec<String> {
        let mut due: Vec<(VirtualTime, String)> = self
            .timers
            .values()
            .filter(|record| record.phase == TimerPhase::Active && record.deadline <= now)
            .map(|record| (record.deadline, record.slot.clone()))
            .collect();
        due.sort();
        due.into_iter().map(|(_, slot)| slot).collect()
    }

    /// Advances virtual time to `now` and emits one fire candidate per due
    /// active timer (deterministic order), flipping each to `fired`. Does
    /// NOT admit anything: candidates still go through the owner's gate.
    pub fn advance(&mut self, now: VirtualTime) -> Vec<TimerFireCandidate> {
        let slots = self.due_slots(now);
        let mut out = Vec::with_capacity(slots.len());
        for slot in slots {
            let Some(record) = self.timers.get_mut(&slot) else {
                continue;
            };
            record.phase = TimerPhase::Fired;
            let deadline = record.deadline;
            self.fire_candidates_produced += 1;
            out.push(TimerFireCandidate {
                timer: Self::id_for(&slot),
                candidate: self.fire_candidate(&slot),
                slot,
                deadline,
            });
        }
        out
    }

    /// Produces the `TimerFired` candidate for one slot without changing
    /// side phase (duplicate/late fire injection; the gate decides whether
    /// the duplicate is deduped or the late fire is semantically inert).
    ///
    /// # Errors
    /// [`TimerServiceError::UnknownTimer`] when the slot was never seen.
    pub fn fire_candidate_for(&self, slot: &str) -> Result<TimerFireCandidate, TimerServiceError> {
        let record = self
            .timers
            .get(slot)
            .ok_or_else(|| TimerServiceError::UnknownTimer {
                slot: slot.to_owned(),
            })?;
        Ok(TimerFireCandidate {
            timer: Self::id_for(slot),
            slot: slot.to_owned(),
            deadline: record.deadline,
            candidate: self.fire_candidate(slot),
        })
    }

    fn fire_candidate(&self, slot: &str) -> ExternalSemanticCandidate {
        // Stable EventKey + dedupe: a redelivered fire is the same candidate
        // and the P5 gate classifies it Duplicate.
        let event_key = format!("timer-fire/{slot}");
        ExternalSemanticCandidate {
            run_id: self.run_id.clone(),
            source: "fake-timer-service".to_owned(),
            target: slot.to_owned(),
            execution_epoch: self.epoch,
            event_key,
            payload: EventPayload::TimerFired {
                timer_slot: slot.to_owned(),
            },
            dedupe: af_durability::DedupeInput(format!("timer-fire-dedupe/{slot}")),
        }
    }

    /// Simulates loss of the volatile timer registry (process crash). The
    /// durable handler acceptance in P5 survives; after redelivery returns
    /// `duplicate`, the owner re-registers timers via [`Self::register`].
    pub fn crash_reset(&mut self) {
        self.timers.clear();
    }
}
