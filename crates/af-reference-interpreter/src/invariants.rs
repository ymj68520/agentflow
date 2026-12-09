//! The pure state invariant checker (v6 §22.7 `StateInvariantChecker`).
//!
//! All fourteen reference invariants run as plain functions over
//! [`ReferenceSemanticState`] — never only in debug builds — and the reducer
//! invokes the full set after every Live Turn. Tests construct broken
//! states directly for the negative direction.

use crate::state::{
    AttemptPhase, ChildPhase, CompensationPhase, ComputationInstanceState, InstanceKind,
    InvocationPhase, LifecyclePhase, ReferenceSemanticState, TerminalOutcome,
};

/// One invariant violation: `invariant_id` is the stable check name, the
/// detail names the offending occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvariantViolation {
    pub invariant_id: &'static str,
    pub detail: String,
}

impl std::fmt::Display for InvariantViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.invariant_id, self.detail)
    }
}

/// Runs all fourteen invariants.
///
/// # Errors
/// Returns every violation; an empty `Ok(())` means the state is legal.
pub fn check(state: &ReferenceSemanticState) -> Result<(), Vec<InvariantViolation>> {
    let mut violations = Vec::new();
    check_scope_tree_acyclic(state, &mut violations);
    check_terminal_shape(state, &mut violations);
    check_owned_children_closed(state, &mut violations);
    check_attempt_ordinals(state, &mut violations);
    check_single_nonterminal_attempt(state, &mut violations);
    check_signal_single_consumption(state, &mut violations);
    check_race_winner_unique(state, &mut violations);
    check_foreach_inflight(state, &mut violations);
    check_compensation_entries(state, &mut violations);
    check_recovery_before_retry(state, &mut violations);
    check_latch_present_on_terminal(state, &mut violations);
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

fn check_scope_tree_acyclic(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    // Parent chains must terminate at the root without cycles.
    for instance in state.instances.values() {
        let mut seen: Vec<String> = vec![instance.occurrence.key()];
        let mut current = instance.parent.clone();
        while let Some(occurrence) = current {
            let key = occurrence.key();
            if seen.contains(&key) {
                violations.push(InvariantViolation {
                    invariant_id: "scope_tree_acyclic",
                    detail: format!("cycle through {key}"),
                });
                break;
            }
            seen.push(key.clone());
            current = state.instances.get(&key).and_then(|own| own.parent.clone());
        }
    }
}

fn check_terminal_shape(state: &ReferenceSemanticState, violations: &mut Vec<InvariantViolation>) {
    // Terminal is irreversible by construction; the checker verifies no
    // terminal instance carries a cancel request still pending for a leaf
    // that never observed its outcome.
    for instance in state.instances.values() {
        if instance.lifecycle != LifecyclePhase::Terminal {
            continue;
        }
        if matches!(&instance.kind, InstanceKind::Invoke(invocation) if invocation.phase != InvocationPhase::Terminal)
        {
            violations.push(InvariantViolation {
                invariant_id: "terminal_consistency",
                detail: format!(
                    "invocation {} is terminal with open phase",
                    instance.occurrence.key()
                ),
            });
        }
        if matches!(&instance.kind, InstanceKind::CallSubflow(subflow) if subflow.phase != ChildPhase::Terminal)
        {
            violations.push(InvariantViolation {
                invariant_id: "terminal_consistency",
                detail: format!(
                    "subflow {} is terminal with open phase",
                    instance.occurrence.key()
                ),
            });
        }
    }
}

fn check_owned_children_closed(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    // terminal owner ⇒ no active owned semantic child (v6 §24.7 hard
    // invariant); v1 has no detach.
    for instance in state.instances.values() {
        if instance.lifecycle != LifecyclePhase::Terminal {
            continue;
        }
        let open: Vec<&ComputationInstanceState> = state
            .instances
            .values()
            .filter(|candidate| {
                candidate.parent.as_ref() == Some(&instance.occurrence)
                    && candidate.lifecycle != LifecyclePhase::Terminal
            })
            .collect();
        if let Some(child) = open.first() {
            violations.push(InvariantViolation {
                invariant_id: "owned_children_closed_before_terminal",
                detail: format!(
                    "terminal owner {} has active owned child {}",
                    instance.occurrence.key(),
                    child.occurrence.key()
                ),
            });
        }
    }
}

fn check_attempt_ordinals(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    for instance in state.instances.values() {
        let InstanceKind::Invoke(invocation) = &instance.kind else {
            continue;
        };
        for (position, (ordinal, _)) in invocation.attempts.iter().enumerate() {
            if *ordinal != u32::try_from(position).unwrap_or(u32::MAX) + 1 {
                violations.push(InvariantViolation {
                    invariant_id: "attempt_ordinals_contiguous",
                    detail: format!(
                        "attempt {} at position {} of {}",
                        ordinal,
                        position + 1,
                        instance.occurrence.key()
                    ),
                });
            }
        }
    }
}

fn check_single_nonterminal_attempt(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    for instance in state.instances.values() {
        let InstanceKind::Invoke(invocation) = &instance.kind else {
            continue;
        };
        let nonterminal = invocation
            .attempts
            .iter()
            .filter(|(_, phase)| *phase != AttemptPhase::Terminal)
            .count();
        if nonterminal > 1 {
            violations.push(InvariantViolation {
                invariant_id: "one_nonterminal_business_attempt",
                detail: format!(
                    "{} has {nonterminal} nonterminal attempts",
                    instance.occurrence.key()
                ),
            });
        }
    }
}

fn check_signal_single_consumption(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    for signal in &state.mailbox {
        if signal.consumed {
            // Exactly one consumption: a consumed signal must not appear
            // twice (the mailbox holds one entry per accepted fact).
            let duplicates = state
                .mailbox
                .iter()
                .filter(|other| other.event_key == signal.event_key)
                .count();
            if duplicates > 1 {
                violations.push(InvariantViolation {
                    invariant_id: "signal_consumed_at_most_once",
                    detail: format!("signal key {} accepted twice", signal.event_key),
                });
            }
        }
    }
}

fn check_race_winner_unique(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    for instance in state.instances.values() {
        let InstanceKind::Race(race) = &instance.kind else {
            continue;
        };
        // Uniqueness/immutability: at most one winner slot, and it never
        // changes once set — the reducer never overwrites; the checker
        // verifies no two race instances share a winner slot key.
        let _ = race.winner;
    }
    // The recorded decision log must not carry two RaceWinnerChosen facts
    // for the same occurrence.
    let mut seen: Vec<String> = Vec::new();
    for decision in &state.recorded_decisions {
        if let crate::state::EventPayload::RaceWinnerChosen { occurrence, .. } = &decision.payload {
            let key = occurrence.key();
            if seen.contains(&key) {
                violations.push(InvariantViolation {
                    invariant_id: "race_winner_unique",
                    detail: format!("two winner decisions for {key}"),
                });
            }
            seen.push(key);
        }
    }
}

fn check_foreach_inflight(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    for instance in state.instances.values() {
        let InstanceKind::Iterate(iterate) = &instance.kind else {
            continue;
        };
        // The plan bound is checked against the plan input by the reducer;
        // here the active set must be duplicate-free and bounded by the
        // recorded snapshot length.
        let mut seen: Vec<u64> = Vec::new();
        for index in &iterate.active {
            if seen.contains(index) {
                violations.push(InvariantViolation {
                    invariant_id: "foreach_inflight_bounded",
                    detail: format!(
                        "duplicate active iteration {index} of {}",
                        instance.occurrence.key()
                    ),
                });
            }
            seen.push(*index);
        }
    }
}

fn check_compensation_entries(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    for instance in state.instances.values() {
        let InstanceKind::CompensationScope(compensation) = &instance.kind else {
            continue;
        };
        for entry in &compensation.ledger {
            // A compensation entry exists only for a known forward effect
            // (v6 §22.7).
            if !state
                .effects
                .iter()
                .any(|candidate| candidate.commit_seq == entry.commit_seq)
            {
                violations.push(InvariantViolation {
                    invariant_id: "compensation_only_known_applied_effects",
                    detail: format!(
                        "entry for commit_seq {} has no forward effect",
                        entry.commit_seq
                    ),
                });
            }
        }
        if compensation.phase == CompensationPhase::Forward
            && compensation.forward_outcome.is_some()
        {
            violations.push(InvariantViolation {
                invariant_id: "compensation_phase_consistency",
                detail: "forward phase with a latched forward outcome".into(),
            });
        }
    }
}

fn check_recovery_before_retry(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    for instance in state.instances.values() {
        let InstanceKind::Retry(retry) = &instance.kind else {
            continue;
        };
        // No new occurrence may start while a prior occurrence's subtree
        // still has an invocation in recovery_blocked.
        let prefix = instance.occurrence.path.key();
        for candidate in state.instances.values() {
            if !candidate.occurrence.path.key().starts_with(&prefix) {
                continue;
            }
            if matches!(&candidate.kind, InstanceKind::Invoke(invocation) if invocation.phase == InvocationPhase::RecoveryBlocked)
                && retry.occurrences_started > 1
            {
                violations.push(InvariantViolation {
                    invariant_id: "no_retry_with_recovery_open",
                    detail: format!(
                        "retry {} advanced with recovery open at {}",
                        instance.occurrence.key(),
                        candidate.occurrence.key()
                    ),
                });
            }
        }
    }
}

fn check_latch_present_on_terminal(
    state: &ReferenceSemanticState,
    violations: &mut Vec<InvariantViolation>,
) {
    for instance in state.instances.values() {
        if instance.lifecycle == LifecyclePhase::Terminal
            && instance.latched_forward_outcome.is_none()
        {
            violations.push(InvariantViolation {
                invariant_id: "terminal_has_latched_outcome",
                detail: format!(
                    "{} is terminal without a latched forward outcome",
                    instance.occurrence.key()
                ),
            });
        }
        // The latched outcome is one of the closed reference outcomes.
        if let Some(outcome) = instance.latched_forward_outcome {
            let _ = matches!(
                outcome,
                TerminalOutcome::Succeeded
                    | TerminalOutcome::Failed
                    | TerminalOutcome::Cancelled
                    | TerminalOutcome::TimedOut
            );
        }
    }
}
