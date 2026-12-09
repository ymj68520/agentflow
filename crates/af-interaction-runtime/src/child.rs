//! FakeChildRuntime: the simulated owned-child execution boundary (v6
//! §4.2, §22.4, §24.7, §24.9; SPEC P7 §9).
//!
//! * Child semantic phases are `start_requested / started /
//!   cancel_requested / terminal` (v6 §24.9). A StartChildExecution **ACK is
//!   not a start**: only a canonical `ChildStarted` fact moves the child to
//!   started, and the service produces that fact as a candidate the owner
//!   must admit through the P5 gate.
//! * Every child is owned by exactly one parent scope; v1 has no detached
//!   child (v6 §24.7). The ownership registry maps `(run, child_run)` to one
//!   parent occurrence key and structurally rejects a second parent and any
//!   parent-less registration.
//! * Cancel-before-start builds a tombstone: a late start candidate cannot
//!   revive the child (v6 §24.11).
//! * Completion enters the parent only as a canonical `ChildTerminal`
//!   candidate — the runtime never writes the journal or parent state.
//! * This is a simulated child runtime, NOT a production child run service:
//!   no RunManifest/admission is created (SPEC P7 §9.1 BLOCKED).

use crate::identity::ChildExecutionId;
use af_durability::CommandDispatchGeneration;
use af_durability::{ExternalSemanticCandidate, RunIdentity};
use af_reference_interpreter::{EventPayload, TerminalOutcome};
use std::collections::BTreeMap;

/// Child side phases (v6 §24.9) plus the handler-FSM cancel-before-start
/// tombstone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildSidePhase {
    StartRequested,
    Started,
    CancelRequested,
    Terminal,
    CancelTombstone,
}

/// Which canonical fact a child candidate carries.
#[derive(Debug, Clone, PartialEq)]
pub enum ChildCandidateKind {
    Started,
    Terminal {
        outcome: TerminalOutcome,
        output: Option<af_core::Value>,
    },
}

/// A produced `ChildStarted`/`ChildTerminal` candidate plus its bindings.
/// Still NOT a fact until the owner admits it.
#[derive(Debug, Clone)]
pub struct ChildCandidate {
    pub child: ChildExecutionId,
    pub child_run: String,
    pub parent_key: String,
    pub event_key: String,
    pub kind: ChildCandidateKind,
    pub candidate: ExternalSemanticCandidate,
}

/// Ownership registry violations (structured concurrency, v6 §24.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnershipError {
    /// The child_run is already owned by a different parent scope.
    AlreadyOwnedByOtherParent {
        child_run: String,
        owner: String,
        other: String,
    },
    /// Registration without a parent: detached children are forbidden in v1.
    DetachedChildForbidden { child_run: String },
}

/// Fail-closed child runtime rejections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildRuntimeError {
    Ownership(OwnershipError),
    /// Cancel tombstone blocks this child: a late start cannot revive it.
    Tombstoned {
        child_run: String,
    },
    /// Terminal fact requested before any canonical start.
    NeverStarted {
        child_run: String,
    },
    /// The child already terminated; terminal is irreversible.
    AlreadyTerminal {
        child_run: String,
    },
    UnknownChild {
        child_run: String,
    },
    StaleGeneration {
        presented: u64,
        recorded: u64,
    },
}

impl From<OwnershipError> for ChildRuntimeError {
    fn from(value: OwnershipError) -> Self {
        Self::Ownership(value)
    }
}

/// Side effect of an accepted CancelChildExecution delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildCancelOutcome {
    /// Started child: cooperative cancellation requested.
    CancelRequested,
    /// Cancel before start: tombstone recorded.
    TombstoneRecorded,
    /// Terminal/already cancelled/tombstoned: no state change.
    Inert,
}

#[derive(Debug, Clone)]
struct ChildRecord {
    // The child run identity is the map key (`(run_id, child_run)`).
    parent_key: String,
    phase: ChildSidePhase,
    generation: CommandDispatchGeneration,
    terminal_outcome: Option<TerminalOutcome>,
    started_seq: Option<u64>,
    terminal_seq: Option<u64>,
}

type ChildKey = (String, String);

/// The deterministic fake child runtime + ownership registry.
#[derive(Debug, Clone, Default)]
pub struct FakeChildRuntime {
    children: BTreeMap<ChildKey, ChildRecord>,
    /// Test evidence counters (never semantic state).
    pub start_candidates_produced: u64,
    pub terminal_candidates_produced: u64,
}

impl FakeChildRuntime {
    /// Records durable acceptance of StartChildExecution (the ACK boundary):
    /// side state becomes `start_requested` — NOT started. Ownership is
    /// established here: exactly one parent, no detach.
    ///
    /// # Errors
    /// Ownership violations, tombstones and stale generations.
    pub fn on_start_accepted(
        &mut self,
        run: &RunIdentity,
        child_run: &str,
        parent_key: &str,
        generation: CommandDispatchGeneration,
    ) -> Result<ChildExecutionId, ChildRuntimeError> {
        if parent_key.is_empty() {
            return Err(OwnershipError::DetachedChildForbidden {
                child_run: child_run.to_owned(),
            }
            .into());
        }
        let key = Self::key(run, child_run);
        if let Some(existing) = self.children.get(&key) {
            // A cancel-before-start tombstone (possibly recorded by a cancel
            // that arrived with no start at all) blocks any later start.
            if existing.phase == ChildSidePhase::CancelTombstone {
                return Err(ChildRuntimeError::Tombstoned {
                    child_run: child_run.to_owned(),
                });
            }
            if existing.parent_key != parent_key {
                return Err(OwnershipError::AlreadyOwnedByOtherParent {
                    child_run: child_run.to_owned(),
                    owner: existing.parent_key.clone(),
                    other: parent_key.to_owned(),
                }
                .into());
            }
            // Same parent, not tombstoned: idempotent re-acceptance (handler
            // redelivered the same CommandId after an ACK loss).
            let _ = existing.phase;
            return Ok(Self::id(child_run));
        }
        self.children.insert(
            key,
            ChildRecord {
                parent_key: parent_key.to_owned(),
                phase: ChildSidePhase::StartRequested,
                generation,
                terminal_outcome: None,
                started_seq: None,
                terminal_seq: None,
            },
        );
        Ok(Self::id(child_run))
    }

    /// Records durable acceptance of a cancel-before-schedule (handler side)
    /// without any prior start acceptance. Used for the pure FSM tombstone
    /// case; normal cancellation flows through [`Self::on_cancel_accepted`].
    pub fn record_cancel_tombstone(
        &mut self,
        run: &RunIdentity,
        child_run: &str,
        parent_key: &str,
    ) {
        let key = Self::key(run, child_run);
        self.children.insert(
            key,
            ChildRecord {
                parent_key: parent_key.to_owned(),
                phase: ChildSidePhase::CancelTombstone,
                generation: CommandDispatchGeneration(0),
                terminal_outcome: None,
                started_seq: None,
                terminal_seq: None,
            },
        );
    }

    /// Applies a durably accepted CancelChildExecution (cooperative; an ACK is
    /// never a terminal).
    #[must_use]
    pub fn on_cancel_accepted(
        &mut self,
        run: &RunIdentity,
        child_run: &str,
        generation: CommandDispatchGeneration,
    ) -> ChildCancelOutcome {
        let key = Self::key(run, child_run);
        if let Some(record) = self.children.get_mut(&key) {
            if generation < record.generation {
                return ChildCancelOutcome::Inert;
            }
            match record.phase {
                ChildSidePhase::Started => {
                    record.phase = ChildSidePhase::CancelRequested;
                    ChildCancelOutcome::CancelRequested
                }
                ChildSidePhase::StartRequested => {
                    record.phase = ChildSidePhase::CancelTombstone;
                    ChildCancelOutcome::TombstoneRecorded
                }
                ChildSidePhase::CancelRequested
                | ChildSidePhase::Terminal
                | ChildSidePhase::CancelTombstone => ChildCancelOutcome::Inert,
            }
        } else {
            // Cancel-before-start at the runtime side: tombstone so the
            // late start cannot revive.
            self.children.insert(
                key,
                ChildRecord {
                    parent_key: String::new(),
                    phase: ChildSidePhase::CancelTombstone,
                    generation,
                    terminal_outcome: None,
                    started_seq: None,
                    terminal_seq: None,
                },
            );
            ChildCancelOutcome::TombstoneRecorded
        }
    }

    /// Produces the `ChildStarted` candidate. Allowed only in
    /// `start_requested` (v6 §24.9: only the fact enters started).
    ///
    /// # Errors
    /// Tombstone / lifecycle rejections.
    pub fn started_candidate(
        &mut self,
        run: &RunIdentity,
        child_run: &str,
    ) -> Result<ChildCandidate, ChildRuntimeError> {
        let record = self.record(child_run, run)?;
        if record.phase == ChildSidePhase::CancelTombstone {
            return Err(ChildRuntimeError::Tombstoned {
                child_run: child_run.to_owned(),
            });
        }
        if record.phase != ChildSidePhase::StartRequested {
            return Err(ChildRuntimeError::AlreadyTerminal {
                child_run: child_run.to_owned(),
            });
        }
        let parent_key = record.parent_key.clone();
        let event_key = format!("child-start/{child_run}");
        let candidate = ExternalSemanticCandidate {
            run_id: run.run_id.clone(),
            source: "fake-child-runtime".to_owned(),
            target: parent_key.clone(),
            execution_epoch: run.epoch,
            event_key: event_key.clone(),
            payload: EventPayload::ChildStarted {
                child_run: child_run.to_owned(),
            },
            dedupe: af_durability::DedupeInput(format!("child-start-dedupe/{child_run}")),
        };
        self.start_candidates_produced += 1;
        Ok(ChildCandidate {
            child: Self::id(child_run),
            child_run: child_run.to_owned(),
            parent_key,
            event_key,
            kind: ChildCandidateKind::Started,
            candidate,
        })
    }

    /// Records that the `ChildStarted` fact was canonically accepted at
    /// `journal_seq` (only then the side phase becomes started).
    ///
    /// # Errors
    /// Unknown child.
    pub fn mark_started(
        &mut self,
        run: &RunIdentity,
        child_run: &str,
        journal_seq: u64,
    ) -> Result<(), ChildRuntimeError> {
        let record = self.record_mut(child_run, run)?;
        record.phase = ChildSidePhase::Started;
        record.started_seq = Some(journal_seq);
        Ok(())
    }

    /// Produces the `ChildTerminal` candidate (success/failure/cancel/
    /// timeout). Allowed only from `started`/`cancel_requested`; terminal is
    /// never emitted for a tombstoned or never-started child.
    ///
    /// # Errors
    /// Lifecycle rejections.
    pub fn terminal_candidate(
        &mut self,
        run: &RunIdentity,
        child_run: &str,
        outcome: TerminalOutcome,
        output: Option<af_core::Value>,
    ) -> Result<ChildCandidate, ChildRuntimeError> {
        let record = self.record(child_run, run)?;
        match record.phase {
            ChildSidePhase::Started | ChildSidePhase::CancelRequested => {}
            ChildSidePhase::Terminal => {
                return Err(ChildRuntimeError::AlreadyTerminal {
                    child_run: child_run.to_owned(),
                });
            }
            ChildSidePhase::StartRequested | ChildSidePhase::CancelTombstone => {
                return Err(ChildRuntimeError::NeverStarted {
                    child_run: child_run.to_owned(),
                });
            }
        }
        let parent_key = record.parent_key.clone();
        let event_key = format!("child-terminal/{child_run}");
        let candidate = ExternalSemanticCandidate {
            run_id: run.run_id.clone(),
            source: "fake-child-runtime".to_owned(),
            target: parent_key.clone(),
            execution_epoch: run.epoch,
            event_key: event_key.clone(),
            payload: EventPayload::ChildTerminal {
                child_run: child_run.to_owned(),
                outcome,
                output: output.clone(),
            },
            dedupe: af_durability::DedupeInput(format!(
                "child-terminal-dedupe/{child_run}/{outcome:?}"
            )),
        };
        self.terminal_candidates_produced += 1;
        Ok(ChildCandidate {
            child: Self::id(child_run),
            child_run: child_run.to_owned(),
            parent_key,
            event_key,
            kind: ChildCandidateKind::Terminal { outcome, output },
            candidate,
        })
    }

    /// Records canonical acceptance of the terminal fact. Terminal is
    /// irreversible: no API moves a record out of this phase.
    ///
    /// # Errors
    /// Unknown child or a never-started child.
    pub fn mark_terminal(
        &mut self,
        run: &RunIdentity,
        child_run: &str,
        journal_seq: u64,
        outcome: TerminalOutcome,
    ) -> Result<(), ChildRuntimeError> {
        let record = self.record_mut(child_run, run)?;
        if record.started_seq.is_none() {
            return Err(ChildRuntimeError::NeverStarted {
                child_run: child_run.to_owned(),
            });
        }
        record.phase = ChildSidePhase::Terminal;
        record.terminal_seq = Some(journal_seq);
        record.terminal_outcome = Some(outcome);
        Ok(())
    }

    /// The current side phase.
    #[must_use]
    pub fn phase_of(&self, run: &RunIdentity, child_run: &str) -> Option<ChildSidePhase> {
        self.children
            .get(&Self::key(run, child_run))
            .map(|record| record.phase)
    }

    /// The unique owning parent occurrence key.
    #[must_use]
    pub fn owner_of(&self, run: &RunIdentity, child_run: &str) -> Option<&str> {
        self.children
            .get(&Self::key(run, child_run))
            .map(|record| record.parent_key.as_str())
    }

    /// Non-terminal children owned by `parent_key` in this run (side-table
    /// view; the canonical closure check lives in [`crate::invariants`]).
    #[must_use]
    pub fn active_owned_children(&self, run: &RunIdentity, parent_key: &str) -> usize {
        self.children
            .iter()
            .filter(|((owner_run, _), record)| {
                owner_run == &run.run_id
                    && record.parent_key == parent_key
                    && !matches!(
                        record.phase,
                        ChildSidePhase::Terminal | ChildSidePhase::CancelTombstone
                    )
            })
            .count()
    }

    /// Deterministic child execution id (internal derivation, not frozen).
    #[must_use]
    pub fn id(child_run: &str) -> ChildExecutionId {
        ChildExecutionId(format!("child-exec/{child_run}"))
    }

    fn key(run: &RunIdentity, child_run: &str) -> ChildKey {
        (run.run_id.clone(), child_run.to_owned())
    }

    fn record(
        &self,
        child_run: &str,
        run: &RunIdentity,
    ) -> Result<&ChildRecord, ChildRuntimeError> {
        self.children
            .get(&Self::key(run, child_run))
            .ok_or_else(|| ChildRuntimeError::UnknownChild {
                child_run: child_run.to_owned(),
            })
    }

    fn record_mut(
        &mut self,
        child_run: &str,
        run: &RunIdentity,
    ) -> Result<&mut ChildRecord, ChildRuntimeError> {
        let key = Self::key(run, child_run);
        self.children
            .get_mut(&key)
            .ok_or_else(|| ChildRuntimeError::UnknownChild {
                child_run: child_run.to_owned(),
            })
    }
}
