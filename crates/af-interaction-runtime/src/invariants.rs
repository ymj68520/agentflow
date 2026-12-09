//! P7 interaction state invariants (SPEC P7 §13): read-only checks over the
//! P4 canonical semantic state plus journal-only mailbox reconstruction.
//! These extend the frozen P4 invariant set; they do not replace it
//! ([`check_all`] runs P4's `invariants::check` first). All violations are
//! reported (never only in debug builds).

use crate::mailbox::reconstruction_matches_state;
use af_durability::DurabilityStore;
use af_reference_interpreter::{
    ChildPhase, InstanceKind, LifecyclePhase, ReferenceSemanticState, TerminalOutcome, invariants,
};

/// One P7 invariant violation (`invariant_id` is a stable check name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractionViolation {
    pub invariant_id: &'static str,
    pub detail: String,
}

impl std::fmt::Display for InteractionViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.invariant_id, self.detail)
    }
}

/// Runs the P7 interaction invariants over canonical state.
///
/// # Errors
/// Every violation; an empty `Ok(())` means the state is legal.
pub fn check_interaction_invariants(
    state: &ReferenceSemanticState,
) -> Result<(), Vec<InteractionViolation>> {
    let mut violations = Vec::new();
    check_mailbox_journal_order(state, &mut violations);
    check_mailbox_keys_unique(state, &mut violations);
    check_timeout_latch_consistency(state, &mut violations);
    check_child_phase_consistency(state, &mut violations);
    check_terminal_owner_no_active_child(state, &mut violations);
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

/// Runs P4's invariant set plus the P7 interaction invariants, and verifies
/// the mailbox is reconstructable from the canonical Journal alone.
///
/// # Errors
/// Human-readable lines for every violation from either checker.
pub fn check_all(store: &DurabilityStore) -> Result<(), Vec<String>> {
    let state = store.state();
    let mut violations = Vec::new();
    if let Err(p4) = invariants::check(state) {
        violations.extend(p4.iter().map(|violation| format!("P4:{violation}")));
    }
    if let Err(p7) = check_interaction_invariants(state) {
        violations.extend(p7.iter().map(|violation| format!("P7:{violation}")));
    }
    if !reconstruction_matches_state(store) {
        violations.push(
            "P7:mailbox_reconstruction: semantic mailbox is not reconstructable from the journal"
                .to_owned(),
        );
    }
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

/// The mailbox stays ordered by JournalSeq (v6 §24.9): canonical order, not
/// physical arrival.
fn check_mailbox_journal_order(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InteractionViolation>,
) {
    for pair in state.mailbox.windows(2) {
        if pair[0].journal_seq >= pair[1].journal_seq {
            violations.push(InteractionViolation {
                invariant_id: "mailbox_ordered_by_journal_seq",
                detail: format!("{} after {}", pair[0].journal_seq, pair[1].journal_seq),
            });
        }
    }
}

/// One accepted EventKey appears at most once in the mailbox (P5 key dedupe
/// is authoritative; this re-derives it from semantic state).
fn check_mailbox_keys_unique(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InteractionViolation>,
) {
    let mut seen: Vec<&str> = Vec::new();
    for signal in &state.mailbox {
        if seen.contains(&signal.event_key.as_str()) {
            violations.push(InteractionViolation {
                invariant_id: "mailbox_event_key_unique",
                detail: format!("signal key {} present twice", signal.event_key),
            });
        }
        seen.push(&signal.event_key);
    }
}

/// `timer_won` and the TimedOut forward latch must agree; once latched the
/// winner is immutable (v6 §22.4/§24.8).
fn check_timeout_latch_consistency(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InteractionViolation>,
) {
    for instance in state.instances.values() {
        let InstanceKind::Timeout(timeout) = &instance.kind else {
            continue;
        };
        if timeout.timer_won && instance.latched_forward_outcome != Some(TerminalOutcome::TimedOut)
        {
            violations.push(InteractionViolation {
                invariant_id: "timer_won_latches_timed_out",
                detail: format!(
                    "{} won but has no TimedOut latch",
                    instance.occurrence.key()
                ),
            });
        }
        if instance.latched_forward_outcome == Some(TerminalOutcome::TimedOut) && !timeout.timer_won
        {
            violations.push(InteractionViolation {
                invariant_id: "timed_out_latch_requires_timer_win",
                detail: format!(
                    "{} latches TimedOut without a canonical timer win",
                    instance.occurrence.key()
                ),
            });
        }
    }
}

/// CallSubflow phase/shape consistency (v6 §24.9): only `started` and later
/// carry the child run id; terminal ⇒ lifecycle terminal + latch +
/// `ChildPhase::Terminal` (terminal irreversible).
fn check_child_phase_consistency(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InteractionViolation>,
) {
    for instance in state.instances.values() {
        let InstanceKind::CallSubflow(subflow) = &instance.kind else {
            continue;
        };
        let key = instance.occurrence.key();
        match subflow.phase {
            ChildPhase::StartRequested => {
                if subflow.child_run.is_some() {
                    violations.push(InteractionViolation {
                        invariant_id: "child_run_only_after_started_fact",
                        detail: format!("{key} has a child run before ChildStarted"),
                    });
                }
            }
            ChildPhase::Started | ChildPhase::CancelRequested => {
                if subflow.child_run.is_none() {
                    violations.push(InteractionViolation {
                        invariant_id: "started_child_has_run_identity",
                        detail: format!("{key} is started without a child run id"),
                    });
                }
                if instance.lifecycle == LifecyclePhase::Terminal {
                    violations.push(InteractionViolation {
                        invariant_id: "child_lifecycle_phase_consistency",
                        detail: format!("{key} is lifecycle-terminal in an open child phase"),
                    });
                }
            }
            ChildPhase::Terminal => {
                if instance.lifecycle != LifecyclePhase::Terminal {
                    violations.push(InteractionViolation {
                        invariant_id: "child_terminal_is_terminal",
                        detail: format!("{key} has terminal child phase but open lifecycle"),
                    });
                }
                if instance.latched_forward_outcome.is_none() {
                    violations.push(InteractionViolation {
                        invariant_id: "child_terminal_has_outcome",
                        detail: format!("{key} terminal without a latched outcome"),
                    });
                }
            }
        }
    }
}

/// P7 restatement of the v6 §24.7 hard invariant through interaction lenses:
/// a terminal owner has no active owned semantic child; v1 has no detach.
fn check_terminal_owner_no_active_child(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InteractionViolation>,
) {
    for owner in state.instances.values() {
        if owner.lifecycle != LifecyclePhase::Terminal {
            continue;
        }
        let open: Vec<String> = state
            .instances
            .values()
            .filter(|child| {
                child.parent.as_ref() == Some(&owner.occurrence)
                    && child.lifecycle != LifecyclePhase::Terminal
            })
            .map(|child| child.occurrence.key())
            .collect();
        if let Some(open_child) = open.first() {
            violations.push(InteractionViolation {
                invariant_id: "terminal_owner_no_active_owned_child",
                detail: format!(
                    "{} still owns active child {open_child}",
                    owner.occurrence.key()
                ),
            });
        }
    }
}
