//! Verifier-gap closure: shared Agent Instance across two collaborations with
//! Memory Snapshot/Proposal isolation and failed-task follow-up recovery.
//! New focused target; no existing target is swept.

use std::collections::BTreeMap;

use af_composition::user_harness::assemble_user_harness;
use af_composition::{
    AgentDefinition, AgentRuntime, BudgetLimits, CollaborationPhase, CompileWorld,
    MemoryProposalBook, MemorySnapshot, NodeKind, OrchestrationDocument, OrchestrationInstance,
    ProposalDecision, RunReport, WorkflowDocument, admit_snapshot, admit_snapshot_digest,
    bind_proposal_output, seal_snapshot, snapshot_text,
};
use serde_json::{Value, json};

fn assemble(value: &Value) -> WorkflowDocument {
    let assembled = assemble_user_harness(&value.to_string()).expect("assemble");
    WorkflowDocument::parse(&assembled.assembly.to_workflow_json()).expect("workflow")
}

fn echo_workflow() -> WorkflowDocument {
    assemble(&json!({
        "format": "agentflow.user-harness.experimental", "id": "shared-echo", "version": "1.0.0", "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "echo", "kind": "tool", "component": "echo-tool", "behavior": "echo", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["echo"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "echo", "to_port": "in"}]
    }))
}

fn memory_workflow(id: &str, snapshot: &MemorySnapshot) -> WorkflowDocument {
    let identity = snapshot.identity().identity_digest;
    let mut document = assemble(&json!({
        "format": "agentflow.user-harness.experimental", "id": id, "version": "1.0.0", "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
            {"id": "read", "kind": "context", "component": format!("{id}-read"), "behavior": "memory_read",
             "prefix": format!("key=topic;scope={};identity={identity}", snapshot.scope), "version": "1.0.0"},
            {"id": "model", "kind": "model", "component": format!("{id}-model"), "behavior": "prefix", "prefix": "decision", "version": "1.0.0"},
            {"id": "proposal", "kind": "context", "component": format!("{id}-proposal"), "behavior": "memory_propose",
             "prefix": format!("key=topic;scope={};identity={identity};next_version=2", snapshot.scope), "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["read", "model", "proposal"]}
        ],
        "edges": [
            {"from": "snap", "from_port": "out", "to": "read", "to_port": "in"},
            {"from": "read", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "proposal", "to_port": "in"},
            {"from": "snap", "from_port": "out", "to": "proposal", "to_port": "context"}
        ]
    }));
    let node = document
        .composition
        .nodes
        .iter_mut()
        .find(|node| node.id == "snap")
        .expect("snapshot input");
    let NodeKind::Input { default_value, .. } = &mut node.kind else {
        panic!("snap must be input")
    };
    *default_value = Some(snapshot_text(snapshot));
    document
}

fn snapshot(scope: &str, secret: &str) -> MemorySnapshot {
    seal_snapshot(
        "run_input",
        "1",
        scope,
        4,
        BTreeMap::from([("topic".to_owned(), secret.to_owned())]),
    )
    .expect("snapshot")
}

fn drive(
    runtime: &mut AgentRuntime,
    document: Value,
    execution: &str,
    instance_id: &str,
) -> OrchestrationInstance {
    let document = OrchestrationDocument::parse(&document.to_string()).expect("orchestration");
    let binding = document.bind(runtime).expect("binding");
    let mut instance =
        OrchestrationInstance::prepare(runtime, document, binding, execution, instance_id)
            .expect("prepare");
    instance.start().expect("start");
    for _ in 0..64 {
        if instance.phase().is_terminal() {
            break;
        }
        instance.advance(runtime, 4).expect("advance");
    }
    assert_eq!(instance.phase(), CollaborationPhase::Succeeded);
    instance
}

fn memory_collaboration(prefix: &str, task: &str) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental", "format_version": 1,
        "id": format!("{prefix}-memory-collab"), "version": "1.0.0", "entry_task": task,
        "agents": [
            {"node": "worker", "definition": format!("{prefix}-memory"), "version": "1.0.0",
             "instance_name": format!("{prefix}-worker"), "capabilities": [], "role": "worker"},
            {"node": "supervisor", "definition": "shared-echo", "version": "1.0.0",
             "instance_name": "shared-memory-reviewer", "capabilities": [], "role": "supervisor"}
        ],
        "context_visibility": {
            "worker": ["run_input"],
            "supervisor": ["run_input", "conversation", "tool_observation"]
        },
        "steps": [
            {"id": "work", "kind": "task", "agent": "worker", "input": task, "max_turns": 8},
            {"id": "watch", "kind": "task", "agent": "supervisor", "input": {"from": "work", "port": "result"}, "max_turns": 8},
            {"id": "chain", "kind": "sequence", "chain": ["work", "watch"]}
        ],
        "edges": [{"from_step": "work", "from_port": "result", "to_step": "watch", "to_port": "task",
                   "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}],
        "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8, "max_turns_per_run": 8, "model_calls": 16, "tool_calls": 16}
    })
}

fn simple_collaboration(prefix: &str, task: &str) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental", "format_version": 1,
        "id": format!("{prefix}-recovery-collab"), "version": "1.0.0", "entry_task": task,
        "agents": [
            {"node": "worker", "definition": "shared-echo", "version": "1.0.0", "instance_name": "shared-recovery-agent", "capabilities": [], "role": "worker"},
            {"node": "supervisor", "definition": "shared-echo", "version": "1.0.0", "instance_name": "shared-recovery-agent", "capabilities": [], "role": "supervisor"}
        ],
        "context_visibility": {"worker": ["run_input"], "supervisor": ["run_input", "conversation", "tool_observation"]},
        "steps": [
            {"id": "work", "kind": "task", "agent": "worker", "input": task, "max_turns": 8},
            {"id": "watch", "kind": "task", "agent": "supervisor", "input": {"from": "work", "port": "result"}, "max_turns": 8},
            {"id": "chain", "kind": "sequence", "chain": ["work", "watch"]}
        ],
        "edges": [{"from_step": "work", "from_port": "result", "to_step": "watch", "to_port": "task",
                   "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}],
        "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8, "max_turns_per_run": 8, "model_calls": 8, "tool_calls": 8}
    })
}

fn run_id(instance: &OrchestrationInstance, task: &str) -> String {
    instance
        .history()
        .iter()
        .find(|row| row.task_id == task)
        .unwrap_or_else(|| panic!("missing {task}"))
        .run_id
        .clone()
}

fn report(runtime: &AgentRuntime, run_id: &str) -> RunReport {
    let report = runtime.repository().report(run_id).expect("report");
    assert_eq!(report.live_projection_hex, report.replay_projection_hex);
    assert!(report.recovery_matches, "{:?}", report.recovery_error);
    report.clone()
}

fn input(report: &RunReport, node: &str) -> String {
    report
        .invocations
        .iter()
        .find(|call| call.node_id == node)
        .unwrap_or_else(|| panic!("missing invocation {node}"))
        .inputs
        .get("in")
        .expect("in")
        .clone()
}

fn projection(report: &RunReport) -> Value {
    json!({
        "run_id": report.run_id,
        "terminal": report.workflow_outcome,
        "live": report.live_projection_hex,
        "replay": report.replay_projection_hex,
    })
}

#[test]
fn shared_instance_memory_snapshots_and_proposals_do_not_cross_collaborations() {
    let alpha = snapshot("collab:alpha", "alpha-memory-secret");
    let beta = snapshot("collab:beta", "beta-memory-secret");
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::AdapterRegistry::new(),
    );
    runtime
        .register_definition(
            AgentDefinition::new(
                "shared-echo",
                "1.0.0",
                echo_workflow(),
                "task",
                "answer",
                Vec::new(),
                Vec::new(),
            )
            .expect("echo"),
        )
        .expect("register echo");
    for (id, base) in [("alpha-memory", &alpha), ("beta-memory", &beta)] {
        runtime
            .register_definition(
                AgentDefinition::new(
                    id,
                    "1.0.0",
                    memory_workflow(id, base),
                    "task",
                    "answer",
                    Vec::new(),
                    Vec::new(),
                )
                .expect("memory definition"),
            )
            .expect("register memory");
    }
    for name in ["shared-memory-reviewer", "alpha-worker", "beta-worker"] {
        runtime
            .instantiate(
                if name == "alpha-worker" {
                    "alpha-memory"
                } else if name == "beta-worker" {
                    "beta-memory"
                } else {
                    "shared-echo"
                },
                "1.0.0",
                name,
            )
            .unwrap_or_else(|error| panic!("instantiate {name}: {error}"));
    }
    let alpha_instance = drive(
        &mut runtime,
        memory_collaboration("alpha", "alpha-proposed"),
        "alpha-memory-exec",
        "alpha-memory-instance",
    );
    let beta_instance = drive(
        &mut runtime,
        memory_collaboration("beta", "beta-proposed"),
        "beta-memory-exec",
        "beta-memory-instance",
    );
    let alpha_work = report(&runtime, &run_id(&alpha_instance, "work"));
    let alpha_watch = report(&runtime, &run_id(&alpha_instance, "watch"));
    let beta_work = report(&runtime, &run_id(&beta_instance, "work"));
    let beta_watch = report(&runtime, &run_id(&beta_instance, "watch"));
    assert_eq!(input(&alpha_work, "model"), "alpha-memory-secret");
    assert_eq!(input(&beta_work, "model"), "beta-memory-secret");
    let alpha_watch_in = input(&alpha_watch, "echo");
    let beta_watch_in = input(&beta_watch, "echo");
    assert!(
        alpha_watch_in.contains("alpha-memory-secret"),
        "{alpha_watch_in}"
    );
    assert!(
        !alpha_watch_in.contains("beta-memory-secret"),
        "{alpha_watch_in}"
    );
    assert!(
        beta_watch_in.contains("beta-memory-secret"),
        "{beta_watch_in}"
    );
    assert!(
        !beta_watch_in.contains("alpha-memory-secret"),
        "{beta_watch_in}"
    );
    assert_ne!(
        alpha_instance.sessions().get("supervisor"),
        beta_instance.sessions().get("supervisor")
    );

    let mut alpha_book = MemoryProposalBook::default();
    let mut beta_book = MemoryProposalBook::default();
    alpha_book.register_snapshot(&alpha).expect("alpha base");
    beta_book.register_snapshot(&beta).expect("beta base");
    let alpha_output = alpha_work
        .outputs
        .iter()
        .find(|output| output.node_id == "proposal")
        .expect("alpha proposal")
        .clone();
    let beta_output = beta_work
        .outputs
        .iter()
        .find(|output| output.node_id == "proposal")
        .expect("beta proposal")
        .clone();
    let alpha_proposal = bind_proposal_output(&alpha_work, &alpha_output).expect("bind alpha");
    let beta_proposal = bind_proposal_output(&beta_work, &beta_output).expect("bind beta");
    assert!(alpha_instance.owns_run(&alpha_work.run_id));
    assert!(beta_instance.owns_run(&beta_work.run_id));
    assert!(!beta_instance.owns_run(&alpha_work.run_id));
    assert!(!alpha_instance.owns_run(&beta_work.run_id));
    let cross_alpha = resolve_owned(&beta_instance, &mut beta_book, &beta, &alpha_proposal)
        .expect_err("alpha proposal in beta book");
    let cross_beta = resolve_owned(&alpha_instance, &mut alpha_book, &alpha, &beta_proposal)
        .expect_err("beta proposal in alpha book");
    assert_eq!(cross_alpha, "memory_proposal_conflict");
    assert_eq!(cross_beta, "memory_proposal_conflict");
    assert_eq!(read_key_for_book(&beta_book, &beta), "beta-memory-secret");
    assert_eq!(
        read_key_for_book(&alpha_book, &alpha),
        "alpha-memory-secret"
    );

    let alpha_next = resolve_owned(&alpha_instance, &mut alpha_book, &alpha, &alpha_proposal)
        .expect("accept alpha")
        .snapshot;
    let beta_next = resolve_owned(&beta_instance, &mut beta_book, &beta, &beta_proposal)
        .expect("accept beta")
        .snapshot;
    assert_eq!(alpha_next.version, "2");
    assert_eq!(beta_next.version, "2");
    assert!(
        beta_book
            .snapshot(&alpha_next.identity().snapshot_id, "2")
            .is_none()
    );
    assert!(
        alpha_book
            .snapshot(&beta_next.identity().snapshot_id, "2")
            .is_none()
    );
    let read_alpha_as_beta = admit_snapshot_digest(
        &snapshot_text(&alpha_next),
        &beta_next.identity().identity_digest,
        "collab:alpha",
    )
    .expect_err("beta identity cannot read alpha");
    let read_beta_as_alpha = admit_snapshot_digest(
        &snapshot_text(&beta_next),
        &alpha_next.identity().identity_digest,
        "collab:beta",
    )
    .expect_err("alpha identity cannot read beta");
    assert_eq!(read_alpha_as_beta.code(), "memory_snapshot_replaced");
    assert_eq!(read_beta_as_alpha.code(), "memory_snapshot_replaced");
    assert_eq!(
        admit_snapshot(&snapshot_text(&alpha_next), Some("collab:beta"))
            .expect_err("wrong scope")
            .code(),
        "memory_scope_rejected"
    );

    let reports = [&alpha_work, &alpha_watch, &beta_work, &beta_watch];
    println!(
        "MEMORY_COLLAB_REPLAY {}",
        json!(reports.map(|report| projection(report)))
    );
    println!(
        "MEMORY_CROSS_ACCEPT alpha_into_beta={} beta_into_alpha={}",
        cross_alpha, cross_beta
    );
    println!(
        "MEMORY_CROSS_READ alpha_as_beta={} beta_as_alpha={}",
        read_alpha_as_beta.code(),
        read_beta_as_alpha.code()
    );
    let evidence = json!({
        "shared_instance": "shared-memory-reviewer",
        "alpha": {"base": alpha.identity().to_json(), "next": alpha_next.identity().to_json(), "work": projection(&alpha_work), "watch": projection(&alpha_watch)},
        "beta": {"base": beta.identity().to_json(), "next": beta_next.identity().to_json(), "work": projection(&beta_work), "watch": projection(&beta_watch)},
        "cross_accept": [cross_alpha, cross_beta],
        "cross_run_ownership": {
            "beta_owns_alpha_work": beta_instance.owns_run(&alpha_work.run_id),
            "alpha_owns_beta_work": alpha_instance.owns_run(&beta_work.run_id)
        },
        "cross_read": [read_alpha_as_beta.code(), read_beta_as_alpha.code()],
        "alpha_watch_has_beta": alpha_watch_in.contains("beta-memory-secret"),
        "beta_watch_has_alpha": beta_watch_in.contains("alpha-memory-secret"),
        "replay_scope": "in_process_store_model"
    });
    let evidence_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../docs/implementation/sustainable-collaboration/round16-logs/memory-collaboration-isolation.json",
    );
    std::fs::write(
        evidence_path,
        serde_json::to_string_pretty(&evidence).expect("JSON"),
    )
    .expect("write evidence");
}

fn resolve_owned(
    collaboration: &OrchestrationInstance,
    book: &mut MemoryProposalBook,
    base: &MemorySnapshot,
    proposal: &af_composition::MemoryProposal,
) -> Result<af_composition::ProposalResolution, &'static str> {
    let owned = proposal
        .source_run
        .as_deref()
        .is_some_and(|run_id| collaboration.owns_run(run_id));
    if !owned {
        return Err("memory_proposal_conflict");
    }
    book.resolve(base, proposal, ProposalDecision::Accept)
        .map_err(|error| error.code())
}

fn read_key_for_book(book: &MemoryProposalBook, base: &MemorySnapshot) -> String {
    let identity = base.identity();
    let stored = book
        .snapshot(&identity.snapshot_id, &identity.version)
        .expect("stored base");
    af_composition::read_key(stored, "topic")
        .expect("topic")
        .to_owned()
}

#[test]
fn failed_owned_task_followup_recovery_does_not_cross_collaborations() {
    let mut runtime = AgentRuntime::new(
        CompileWorld::load().expect("world"),
        af_composition::AdapterRegistry::new(),
    );
    runtime
        .register_definition(
            AgentDefinition::new(
                "shared-echo",
                "1.0.0",
                echo_workflow(),
                "task",
                "answer",
                Vec::new(),
                Vec::new(),
            )
            .expect("echo"),
        )
        .expect("register");
    runtime
        .instantiate("shared-echo", "1.0.0", "shared-recovery-agent")
        .expect("shared instance");
    let alpha = drive(
        &mut runtime,
        simple_collaboration("alpha", "alpha-owned-recovery"),
        "alpha-recovery-exec",
        "alpha-recovery-instance",
    );
    let beta = drive(
        &mut runtime,
        simple_collaboration("beta", "beta-owned-recovery"),
        "beta-recovery-exec",
        "beta-recovery-instance",
    );
    let alpha_watch = report(&runtime, &run_id(&alpha, "watch"));
    let beta_watch = report(&runtime, &run_id(&beta, "watch"));
    assert!(!input(&alpha_watch, "echo").contains("beta-owned-recovery"));
    assert!(!input(&beta_watch, "echo").contains("alpha-owned-recovery"));
    let alpha_session = alpha
        .sessions()
        .get("supervisor")
        .expect("alpha owned session")
        .clone();
    let beta_session = beta
        .sessions()
        .get("supervisor")
        .expect("beta owned session")
        .clone();
    assert_ne!(alpha_session, beta_session);

    let failed = runtime
        .submit_task_with_budget(
            &alpha_session,
            "alpha-failure-before-recovery",
            Some("alpha-failed-owned-run"),
            Some(BudgetLimits {
                tool_calls: Some(0),
                ..BudgetLimits::default()
            }),
        )
        .expect("failed task");
    let progress = runtime
        .run_task_to_terminal(&alpha_session, &failed, 8)
        .expect("failed terminal");
    assert_eq!(progress.terminal.as_deref(), Some("failed"));
    let failed_report = report(&runtime, &failed);
    let cross_recover = runtime.submit_followup_task(
        &beta_session,
        "foreign recovery",
        &failed,
        8,
        Some("foreign-recovery-run"),
    );
    assert_eq!(
        cross_recover.expect_err("cross-session recovery").code(),
        "agent_task_unknown"
    );
    let (recovered, snapshot) = runtime
        .submit_followup_task(
            &alpha_session,
            "alpha-explicit-recovery",
            &failed,
            8,
            Some("alpha-owned-recovery-run"),
        )
        .expect("owned recovery");
    assert_ne!(recovered, failed);
    assert_eq!(snapshot.prior_run_id, failed);
    assert!(!snapshot.bound_input.contains("beta-owned-recovery"));
    assert!(
        snapshot
            .transcript_window
            .iter()
            .all(|(_, _, content)| !content.contains("beta-owned-recovery"))
    );
    runtime
        .run_task_to_terminal(&alpha_session, &recovered, 8)
        .expect("recovery terminal");
    let recovery_report = report(&runtime, &recovered);
    assert!(!input(&recovery_report, "echo").contains("beta-owned-recovery"));
    let beta_after = report(&runtime, &beta_watch.run_id);
    assert_eq!(
        beta_after.live_projection_hex,
        beta_watch.live_projection_hex
    );
    println!(
        "FAILURE_RECOVERY_REPLAY failed={} recovery={} beta={} foreign=agent_task_unknown",
        projection(&failed_report),
        projection(&recovery_report),
        projection(&beta_after)
    );
}
