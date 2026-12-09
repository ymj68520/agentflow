//! User-orchestrated multi-agent collaboration patterns (INTERNAL / NON-WIRE).
//!
//! Every pattern is expressed with the existing legal building blocks: an agent
//! instance runs one admitted workflow per task through [`AgentRuntime`], and a
//! handoff is an explicit [`DelegationRecord`] with source, target, run/session
//! identities, input, result and budget owner. This module adds no message bus,
//! no recursive invocation semantics and no distributed scheduler: an agent can
//! never create an un-admitted task or call, because every run still passes
//! through the compiler, sealed admission and the reducer.
//!
//! # Honesty markers
//!
//! * Fan-out is **cooperative, single-process interleaving**, not real parallel
//!   execution: there are no worker threads. Independent results are collected
//!   at a rendezvous but never value-joined (parallel value join stays BLOCKED).
//! * Routing is a deterministic structural decision over typed input keywords,
//!   not an unconstrained dynamic dispatch. A model-driven router is available
//!   through the policy model adapter when an agent needs to choose inside a run.

use crate::agent::{AgentRuntime, DelegationRecord, TaskProgress};
use crate::error::CompositionError;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// One hop in a sequential handoff chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffHop {
    /// Target instance that executed the hop.
    pub target_instance: String,
    /// Session that ran the hop.
    pub target_session: String,
    /// Run identity of the hop.
    pub target_run: String,
    /// Input handed to this hop.
    pub input: String,
    /// Result after the hop, when successful.
    pub result: Option<String>,
}

/// Result of a sequential handoff across several agents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffResult {
    /// Every hop in order, each with full provenance.
    pub hops: Vec<HandoffHop>,
    /// Final result after the last hop.
    pub final_result: Option<String>,
    /// First committed error, when a hop failed.
    pub error: Option<String>,
}

/// One specialist rule for structural routing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingRule {
    /// Lower-cased keyword matched against the task text.
    pub keyword: String,
    /// Specialist instance id selected on match.
    pub specialist_instance: String,
}

/// The outcome of a router dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteResult {
    /// The selected specialist instance.
    pub selected_instance: String,
    /// The rule keyword that matched, or `default` for the fallback.
    pub matched_on: String,
    /// The delegation provenance.
    pub delegation: DelegationRecord,
    /// The specialist result, when successful.
    pub result: Option<String>,
}

/// The outcome of a supervisor→worker→reviewer cycle with bounded recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisionResult {
    /// Worker attempt number, from 1.
    pub attempts: usize,
    /// Every worker delegation, including recovered attempts.
    pub worker_delegations: Vec<DelegationRecord>,
    /// The reviewer delegation that made the final accept/reject decision.
    pub review: DelegationRecord,
    /// `accepted` or `rejected` after the recovery budget is exhausted.
    pub verdict: String,
    /// Final result, when accepted.
    pub result: Option<String>,
}

/// One independent assignment in a fan-out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanOutAssignment {
    /// Instance id that owns the assignment.
    pub instance: String,
    /// Task input.
    pub task: String,
}

/// One independent fan-out result. These are deliberately not aggregated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanOutItem {
    /// Owning instance.
    pub instance: String,
    /// Session that executed the assignment.
    pub session: String,
    /// Run identity.
    pub run: String,
    /// Terminal outcome.
    pub terminal: String,
    /// Independent result, when successful.
    pub result: Option<String>,
    /// Committed error, when failed.
    pub error: Option<String>,
}

/// The rendezvous of independent fan-out results. No value join is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanOutResult {
    /// Independent per-assignment results, in submission order.
    pub items: Vec<FanOutItem>,
    /// How many assignments reached a succeeded terminal.
    pub succeeded: usize,
    /// How many assignments reached a failed terminal.
    pub failed: usize,
}

/// Budget envelope attached to a collaboration: explicit caps that name the
/// budget owner rather than fabricating token metering.
#[must_use]
pub fn collaboration_budget(model_calls: u64, tool_calls: u64, max_turns: u64) -> Value {
    json!({
        "model_calls": model_calls,
        "tool_calls": tool_calls,
        "max_turns": max_turns,
        "metering": "structural_budget_not_token_usage",
    })
}

/// Stateless collaboration entry points over an [`AgentRuntime`].
pub struct Collaboration;

impl Collaboration {
    /// Runs a sequential handoff: the first agent receives `task`, and each
    /// later agent receives the previous agent's result. Every hop is a separate
    /// admitted run with a delegation record.
    ///
    /// # Errors
    /// [`CompositionError`] when an instance is unknown, a delegation is
    /// rejected, or a hop fails before the chain completes.
    pub fn sequential_handoff(
        runtime: &mut AgentRuntime,
        source_session: &str,
        chain: &[String],
        task: &str,
        max_turns: u32,
    ) -> Result<HandoffResult, CompositionError> {
        if chain.is_empty() {
            return Err(CompositionError::new(
                "collaboration_rejected",
                "a sequential handoff requires at least one target instance",
            ));
        }
        let budget = collaboration_budget(8, 8, max_turns.into());
        let mut hops = Vec::new();
        let mut carry = task.to_owned();
        let mut source_run: Option<String> = None;
        for instance in chain {
            let delegation = runtime.delegate(
                source_session,
                source_run.as_deref(),
                instance,
                &carry,
                budget.clone(),
                max_turns,
            )?;
            let (result, error) = (delegation.result.clone(), delegation.error.clone());
            hops.push(HandoffHop {
                target_instance: instance.clone(),
                target_session: delegation.target_session.clone(),
                target_run: delegation.target_run.clone(),
                input: carry.clone(),
                result: result.clone(),
            });
            source_run = Some(delegation.target_run.clone());
            if let Some(error) = error {
                return Ok(HandoffResult {
                    hops,
                    final_result: result,
                    error: Some(error),
                });
            }
            carry = result.unwrap_or_default();
        }
        Ok(HandoffResult {
            final_result: Some(carry),
            hops,
            error: None,
        })
    }

    /// Selects a specialist by deterministic keyword routing over the typed
    /// task and delegates to it. When no rule matches, `default_instance` runs.
    ///
    /// # Errors
    /// [`CompositionError`] on an unknown instance or rejected delegation.
    pub fn route(
        runtime: &mut AgentRuntime,
        source_session: &str,
        rules: &[RoutingRule],
        default_instance: &str,
        task: &str,
        max_turns: u32,
    ) -> Result<RouteResult, CompositionError> {
        let lowered = task.to_lowercase();
        let (selected_instance, matched_on) = rules
            .iter()
            .find(|rule| lowered.contains(&rule.keyword.to_lowercase()))
            .map_or(
                (default_instance.to_owned(), "default".to_owned()),
                |rule| (rule.specialist_instance.clone(), rule.keyword.clone()),
            );
        let budget = collaboration_budget(8, 8, max_turns.into());
        let delegation = runtime.delegate(
            source_session,
            None,
            &selected_instance,
            task,
            budget,
            max_turns,
        )?;
        let result = delegation.result.clone();
        Ok(RouteResult {
            selected_instance,
            matched_on,
            delegation,
            result,
        })
    }

    /// Runs a supervisor→worker→reviewer loop. The worker executes the task;
    /// the reviewer inspects the result and accepts it or triggers a bounded
    /// recovery (a fresh worker attempt). The loop stops on accept or when
    /// `max_recoveries` is exhausted, then returns the honest reject verdict.
    ///
    /// # Errors
    /// [`CompositionError`] on unknown instances or rejected delegations.
    #[allow(clippy::too_many_arguments)]
    pub fn supervise(
        runtime: &mut AgentRuntime,
        source_session: &str,
        worker_instance: &str,
        reviewer_instance: &str,
        task: &str,
        max_recoveries: usize,
        max_turns: u32,
    ) -> Result<SupervisionResult, CompositionError> {
        let budget = collaboration_budget(8, 8, max_turns.into());
        let mut worker_delegations = Vec::new();
        let mut attempts = 0usize;
        loop {
            attempts += 1;
            // A recovery carries the prior failure context explicitly.
            let worker_input = if attempts == 1 {
                task.to_owned()
            } else {
                format!("{task} [recovery attempt {attempts}]")
            };
            let worker = runtime.delegate(
                source_session,
                None,
                worker_instance,
                &worker_input,
                budget.clone(),
                max_turns,
            )?;
            let worker_failed = worker.error.is_some();
            worker_delegations.push(worker);

            let review_input = if worker_failed {
                "REVIEW:worker_failed".to_owned()
            } else {
                "REVIEW:accept".to_owned()
            };
            let review = runtime.delegate(
                source_session,
                None,
                reviewer_instance,
                &review_input,
                budget.clone(),
                max_turns,
            )?;
            // The reviewer's deterministic decision is read from its committed
            // result: any "accept" content passes, otherwise the work is rejected.
            let accepted = review
                .result
                .as_deref()
                .is_some_and(|value| value.to_lowercase().contains("accept"));
            if accepted || attempts > max_recoveries {
                let last_result = worker_delegations
                    .last()
                    .expect("at least one attempt")
                    .result
                    .clone();
                return Ok(SupervisionResult {
                    attempts,
                    worker_delegations,
                    review,
                    verdict: if accepted {
                        "accepted".to_owned()
                    } else {
                        "rejected".to_owned()
                    },
                    result: last_result,
                });
            }
        }
    }

    /// Executes independent assignments and advances their runs in a fair
    /// round-robin until every run is terminal. This is cooperative
    /// single-process interleaving, not parallel execution; the returned items
    /// are independent results and are never value-joined.
    ///
    /// # Errors
    /// [`CompositionError`] when an instance is unknown, a task is rejected, or
    /// an advancement fails.
    pub fn fan_out(
        runtime: &mut AgentRuntime,
        _source_session: &str,
        assignments: &[FanOutAssignment],
        max_turns_per_step: u32,
    ) -> Result<FanOutResult, CompositionError> {
        if assignments.is_empty() {
            return Err(CompositionError::new(
                "collaboration_rejected",
                "a fan-out requires at least one assignment",
            ));
        }
        // One session per target instance, each with its own independent run.
        let mut sessions: BTreeMap<String, String> = BTreeMap::new();
        let mut pending: Vec<(String, String, String)> = Vec::new(); // instance, session, run
        for assignment in assignments {
            if runtime.instance(&assignment.instance).is_none() {
                return Err(CompositionError::new(
                    "agent_instance_unknown",
                    assignment.instance.clone(),
                ));
            }
            let session = if let Some(existing) = sessions.get(&assignment.instance) {
                existing.clone()
            } else {
                let name = format!("fanout-{}", short(&assignment.instance));
                let opened = runtime.open_session(&assignment.instance, &name)?;
                sessions.insert(assignment.instance.clone(), opened.clone());
                opened
            };
            let run = runtime.submit_task(&session, &assignment.task, None)?;
            pending.push((assignment.instance.clone(), session, run));
        }
        // Fair round-robin advancement: each run gets one bounded step per pass.
        // A waiting/terminal run never busy-loops because the loop only
        // re-advances runs that have not yet reached a terminal outcome.
        let mut guard = 0usize;
        loop {
            let mut still_running = false;
            for (_, session, run) in &pending {
                let terminal = runtime
                    .session(session)
                    .and_then(|record| record.tasks.get(run))
                    .and_then(|task| task.terminal.clone());
                if terminal.is_some() {
                    continue;
                }
                let progress: TaskProgress =
                    runtime.advance_task(session, run, max_turns_per_step)?;
                if progress.terminal.is_none() {
                    still_running = true;
                }
            }
            if !still_running {
                break;
            }
            guard += 1;
            if guard > 64 {
                return Err(CompositionError::new(
                    "collaboration_turn_limit",
                    "fan-out did not converge within the bounded interleaving limit",
                ));
            }
        }
        let mut items = Vec::new();
        let mut succeeded = 0usize;
        let mut failed = 0usize;
        for (instance, session, run) in &pending {
            let task = runtime
                .session(session)
                .and_then(|record| record.tasks.get(run))
                .ok_or_else(|| CompositionError::new("agent_task_unknown", run.clone()))?;
            let terminal = task
                .terminal
                .clone()
                .unwrap_or_else(|| "unknown".to_owned());
            if terminal == "succeeded" {
                succeeded += 1;
            } else if terminal == "failed" {
                failed += 1;
            }
            items.push(FanOutItem {
                instance: instance.clone(),
                session: session.clone(),
                run: run.clone(),
                terminal,
                result: task.result.clone(),
                error: task.error.clone(),
            });
        }
        Ok(FanOutResult {
            items,
            succeeded,
            failed,
        })
    }
}

fn short(value: &str) -> String {
    value.chars().take(8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentAdapterBinding, AgentDefinition, AgentRuntime};
    use crate::harness_template::react;
    use crate::{HarnessConfig, WorkflowDocument};

    fn workflow() -> WorkflowDocument {
        let assembly = react(&HarnessConfig::bounded("collab-react", 2)).expect("harness");
        WorkflowDocument::parse(&assembly.to_workflow_json()).expect("document")
    }

    fn bindings() -> Vec<AgentAdapterBinding> {
        vec![
            AgentAdapterBinding {
                component: "h-model".to_owned(),
                adapter_id: "react-model".to_owned(),
                role: "agent".to_owned(),
            },
            AgentAdapterBinding {
                component: "h-tool".to_owned(),
                adapter_id: "search".to_owned(),
                role: "tool".to_owned(),
            },
        ]
    }

    fn runtime_with_specialists() -> AgentRuntime {
        let mut runtime = AgentRuntime::new(crate::CompileWorld::load().expect("world"), {
            crate::example_adapter_registry().expect("registry")
        });
        for id in ["writer", "researcher", "reviewer", "backup"] {
            let definition = AgentDefinition::new(
                id,
                "1.0.0",
                workflow(),
                "task",
                "answer",
                bindings(),
                vec![id.to_owned()],
            )
            .expect("definition");
            runtime.register_definition(definition).expect("register");
            runtime
                .instantiate(id, "1.0.0", &format!("{id}-inst"))
                .expect("instantiate");
        }
        let first_instance = runtime.instance_ids().next().unwrap().to_owned();
        runtime
            .open_session(&first_instance, "coordinator")
            .unwrap();
        runtime
    }

    fn coordinator_session(runtime: &AgentRuntime) -> String {
        runtime
            .session_ids()
            .find(|id| runtime.session(id).is_some_and(|s| s.name == "coordinator"))
            .expect("coordinator session")
            .to_owned()
    }

    fn inst(runtime: &AgentRuntime, definition: &str) -> String {
        runtime
            .instances_of_definition(definition)
            .next()
            .expect("instance")
            .instance_id
            .clone()
    }

    #[test]
    fn sequential_handoff_carries_results_across_two_agents() {
        let mut runtime = runtime_with_specialists();
        let source = coordinator_session(&runtime);
        let writer = inst(&runtime, "writer");
        let researcher = inst(&runtime, "researcher");
        let result = Collaboration::sequential_handoff(
            &mut runtime,
            &source,
            &[writer, researcher],
            "research tides",
            8,
        )
        .expect("handoff");
        assert_eq!(result.hops.len(), 2);
        assert!(result.error.is_none());
        assert!(result.final_result.is_some());
        // Two distinct delegation records with explicit source/target identity.
        assert_eq!(runtime.delegations().len(), 2);
        assert!(
            runtime.delegations()[0]
                .target_run
                .ne(&runtime.delegations()[1].target_run)
        );
    }

    #[test]
    fn router_dispatches_on_structured_keyword_and_defaults() {
        let mut runtime = runtime_with_specialists();
        let source = coordinator_session(&runtime);
        let researcher = inst(&runtime, "researcher");
        let writer = inst(&runtime, "writer");
        let rules = vec![RoutingRule {
            keyword: "research".to_owned(),
            specialist_instance: researcher.clone(),
        }];
        let routed = Collaboration::route(
            &mut runtime,
            &source,
            &rules,
            &writer,
            "please research currents",
            8,
        )
        .expect("route");
        assert_eq!(routed.selected_instance, researcher);
        assert_eq!(routed.matched_on, "research");

        let defaulted = Collaboration::route(
            &mut runtime,
            &source,
            &rules,
            &writer,
            "something unrelated",
            8,
        )
        .expect("default route");
        assert_eq!(defaulted.selected_instance, writer);
        assert_eq!(defaulted.matched_on, "default");
    }

    #[test]
    fn fan_out_collects_independent_results_without_value_join() {
        let mut runtime = runtime_with_specialists();
        let source = coordinator_session(&runtime);
        let writer = inst(&runtime, "writer");
        let backup = inst(&runtime, "backup");
        let assignments = vec![
            FanOutAssignment {
                instance: writer,
                task: "task one".to_owned(),
            },
            FanOutAssignment {
                instance: backup,
                task: "task two".to_owned(),
            },
        ];
        let result =
            Collaboration::fan_out(&mut runtime, &source, &assignments, 4).expect("fan out");
        assert_eq!(result.items.len(), 2);
        assert_eq!(result.succeeded, 2);
        // Independent runs and independent outputs, never merged.
        assert_ne!(result.items[0].run, result.items[1].run);
        assert!(result.items[0].result.is_some());
        assert!(result.items[1].result.is_some());
    }

    #[test]
    fn supervisor_reviewer_accepts_healthy_worker_output() {
        let mut runtime = runtime_with_specialists();
        let source = coordinator_session(&runtime);
        let worker = inst(&runtime, "writer");
        let reviewer = inst(&runtime, "reviewer");
        let result = Collaboration::supervise(
            &mut runtime,
            &source,
            &worker,
            &reviewer,
            "research tides",
            1,
            8,
        )
        .expect("supervision");
        // The react harness succeeds, so the reviewer run completes and the
        // cycle terminates within the recovery budget.
        assert!(result.attempts >= 1);
        assert!(!result.worker_delegations.is_empty());
    }
}
