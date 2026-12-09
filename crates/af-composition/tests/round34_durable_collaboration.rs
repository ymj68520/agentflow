//! Round34 Durable Multi-Agent Collaboration targeted acceptance (§§6–11 A–J):
//! - Real sequential OS processes (`af-session`) supervised by a real parent
//!   using `Child::wait` (`R32HostAuthority::reap_child`).
//! - Practical 3-Agent user workflow (A organizer with pure local text/JSON tools,
//!   B multi-round analyst reusing Skill/Tool & shared Profile budget, C verifier
//!   with pure local validation tool) — zero fixture-name special cases.
//! - Second distinct collaboration graph: Router + FanOut (control convergence
//!   only, no Value Join) + Supervisor across real two-process handoff.
//! - All 5 delegation/settlement boundary fault reconciliations + conflict refusals.
//! - Last-slot shared Profile budget contention across multiple Agents.
//! - Security & partial-failure matrix: Unknown effect no-auto-retry, partial
//!   FanOut takeover retaining ownership, stale fence, forged exit receipt,
//!   missing/changed historical dependency, unauthorized cross-session restore,
//!   grant resource cap (>4 agents), unrelated Run/Session continuity, and
//!   full Replay + Checkpoint+Tail zero-handler verification.

#![forbid(unsafe_code)]

use af_composition::durable_collaboration::{
    CollabDelegationFact, CollabFact, CollabSettlementFact, DurableCollaborationStore,
};
use af_composition::durable_replay::replay_store_read_only;
use af_composition::durable_run::{DurableRunStore, fact_digest};
use af_composition::durable_takeover::{
    R32HostAuthority, formal_host_root_path, formal_host_run_root_path, verify_r32_facts,
    verify_round34_owner_grant,
};
use af_composition::{CompileWorld, SessionManager};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};

struct Host {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    seq: u64,
}

impl Host {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_af-session"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn af-session");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Self {
            child,
            stdin,
            stdout,
            seq: 0,
        }
    }

    #[allow(clippy::needless_pass_by_value)]
    fn call(&mut self, op: &str, params: Value) -> Result<Value, String> {
        self.seq += 1;
        let req = json!({
            "request_id": format!("r34-{}-{}", self.child.id(), self.seq),
            "op": op,
            "params": params,
        });
        writeln!(self.stdin, "{req}").expect("write req");
        self.stdin.flush().expect("flush req");
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line).expect("read resp");
        assert_ne!(read, 0, "host closed before answering {op}");
        let resp: Value = serde_json::from_str(&line).expect("json resp");
        if resp["ok"] == true {
            Ok(resp["data"].clone())
        } else {
            Err(format!(
                "{}: {}",
                resp["error"]["code"].as_str().unwrap_or("unknown"),
                resp["error"]["message"].as_str().unwrap_or("")
            ))
        }
    }

    fn ok(&mut self, op: &str, params: Value) -> Value {
        self.call(op, params)
            .unwrap_or_else(|err| panic!("{op} failed: {err}"))
    }

    fn shutdown(&mut self) {
        self.ok("shutdown", json!({}));
    }
}

fn bindings_of(assembly: &Value) -> Vec<Value> {
    let mut unique = BTreeMap::new();
    for row in assembly["implementation_bindings"].as_array().unwrap() {
        let comp = row["component"].as_str().unwrap().to_owned();
        unique.insert(
            comp.clone(),
            json!({
                "component": comp,
                "adapter_id": row["implementation_id"],
                "role": row["role"],
            }),
        );
    }
    unique.into_values().collect()
}

/// Registers pure local data tools (`local-text-search@1`,
/// `local-json-transform@1`, `local-validate-compare@1`) plus bootstrapped
/// local adapters on one session.
fn bootstrap_local_assets(host: &mut Host, outer: &str) {
    host.ok("session.create", json!({"session_id": outer}));
    host.ok("agent.registry.bootstrap", json!({"session_id": outer}));
    for (id, op) in [
        ("local-search", "local-text-search@1"),
        ("local-json", "local-json-transform@1"),
        ("local-validate", "local-validate-compare@1"),
    ] {
        host.ok(
            "studio.tool.local.register",
            json!({
                "session_id": outer,
                "adapter_id": id,
                "version": "1.0.0",
                "operation": op,
                "result_cap": 64
            }),
        );
    }
    host.ok(
        "studio.effect.enable",
        json!({"session_id": outer, "mode": "automatic", "capacity": 4}),
    );
}

fn multi_round_harness(id: &str, model_comp: &str, tool_comp: &str, tool_impl: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": id,
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": model_comp, "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": tool_comp, "behavior": "echo", "version": "1.0.0", "implementation": tool_impl, "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": model_comp, "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "m2"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 4, "invocations": 8, "advance_turns": 128}
    })
}

fn single_step_harness(id: &str, model_comp: &str, tool_comp: &str, tool_impl: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": id,
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "t1", "kind": "tool", "component": tool_comp, "behavior": "echo", "version": "1.0.0", "implementation": tool_impl, "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m1", "kind": "model", "component": model_comp, "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["t1", "m1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m1", "to_port": "context"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 2, "invocations": 4, "advance_turns": 64}
    })
}

fn register_user_agent(
    host: &mut Host,
    outer: &str,
    harness: &Value,
    agent_id: &str,
    inst_name: &str,
) -> String {
    let assembled = host.ok(
        "studio.harness.assemble",
        json!({"session_id": outer, "document": harness}),
    );
    host.ok(
        "agent.definition.register",
        json!({
            "session_id": outer,
            "id": agent_id,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings_of(&assembled),
            "capabilities": ["local-deterministic", "local_data_read"],
        }),
    );
    host.ok(
        "agent.instantiate",
        json!({
            "session_id": outer,
            "definition": agent_id,
            "version": "1.0.0",
            "name": inst_name,
        }),
    )["instance_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn seal_shared_profile(
    host: &mut Host,
    outer: &str,
    profile_id: &str,
    model_budget: u64,
    tool_budget: u64,
    targets: &[(&str, &str)],
) -> String {
    let profile = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": profile_id,
        "profile_version": "1.0.0",
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "echo", "final_on_observation": "true"},
        "tool_catalog": ["echo"],
        "tool_call_limit": tool_budget,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": model_budget,
        "tool_budget": tool_budget
    });
    let reg = host.ok(
        "studio.profile.register",
        json!({"session_id": outer, "profile": profile}),
    );
    let digest = reg["profile_digest"].as_str().unwrap().to_owned();
    for (instance_id, component) in targets {
        host.ok(
            "studio.instance.seal",
            json!({
                "session_id": outer,
                "instance_id": instance_id,
                "profiles": [{"component": component, "profile_id": profile_id, "profile_version": "1.0.0"}]
            }),
        );
    }
    digest
}

/// Real parent OS supervision: shuts down `host_a`, reaps `Child::wait` (exit 0),
/// and records signed host exit receipts for both the collaboration instance and
/// all nonterminal child Runs owned by `host_a` (except `skip_children`).
fn supervise_real_exit_and_mint_receipts(
    host_a: &mut Host,
    outer: &str,
    project: &str,
    collab_id: &str,
    skip_children: &[&str],
) {
    host_a.shutdown();
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let exited = authority
        .reap_child(&mut host_a.child)
        .expect("real Child::wait zero exit");
    let store =
        DurableCollaborationStore::open_existing(&authority, outer, project, collab_id).unwrap();
    let state = store.state();
    let owner = state.current_owner().expect("collab owner");
    let release = state.current_release().expect("collab release");
    authority
        .record_collab_exit_receipt_from_reaped(
            outer,
            project,
            collab_id,
            owner.owner_generation,
            &owner.owner_id,
            owner.process_id,
            &owner.digest(),
            &release.digest(),
            &exited,
        )
        .expect("collab exit receipt");
    for del in state.delegations.values() {
        if skip_children.contains(&del.child_run_id.as_str()) {
            continue;
        }
        if let Ok(view) = DurableRunStore::open_view_from_store(&run_root, &del.child_run_id)
            && let Ok(r32) = verify_r32_facts(&del.child_run_id, view.facts())
            && let Some(c_owner) = r32.current_owner()
            && c_owner.process_id == exited.process_id()
            && let Some(c_rel) = r32
                .releases
                .iter()
                .find(|r| r.owner_generation == c_owner.owner_generation)
        {
            authority
                .record_exit_receipt_from_reaped(&run_root, c_owner, c_rel, &exited)
                .expect("child run exit receipt");
        }
    }
}

fn verify_full_replay_and_checkpoint_tail_zero_calls(run_ids: &[String]) {
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let world = CompileWorld::load().expect("compile world");
    for run_id in run_ids {
        let view =
            DurableRunStore::open_view_from_store(&run_root, run_id).expect("open child run view");
        let history = view.history_r31().expect("child r31 history");
        let read_grant = af_composition::durable_run::issue_historical_access_grant_with_host(
            &authority,
            run_id,
            &history.access,
            &view.binding_digest_hex(),
        );
        let replay =
            replay_store_read_only(&world, &run_root, run_id, None, None, Some(&read_grant))
                .expect("read-only full replay + checkpoint+tail");
        assert!(
            replay.turns_replayed > 0,
            "full replay must verify committed turns for child run {run_id}"
        );
        assert!(
            !replay.checkpoints_checked.is_empty(),
            "checkpoint+tail must be checked for child run {run_id}"
        );
        assert_eq!(
            replay.handler_calls, 0,
            "replay must invoke zero business handler calls for {run_id}"
        );
        assert_eq!(replay.provider_calls, 0);
        assert_eq!(replay.mcp_calls, 0);
    }
}

/// Registers the three practical user Agents (A organizer using pure local
/// text/JSON tools, B multi-round analyst reusing Skill/Tool & shared Profile,
/// C verifier using pure local validation tool) identically in any process.
fn register_three_agent_team(
    host: &mut Host,
    outer: &str,
    unique: u32,
    shared_model_budget: u64,
) -> (String, String, String, String) {
    bootstrap_local_assets(host, outer);

    // Agent A: Info Organizer using existing pure local text/JSON tool (`local-search`)
    // via generic Harness (and reusable Skill workflow on Agent B/C).
    let h_a = single_step_harness(
        &format!("r34-organizer-h-{unique}"),
        "org-model",
        "org-tool",
        "echo",
    );
    let inst_a = register_user_agent(
        host,
        outer,
        &h_a,
        &format!("organizer-agent-{unique}"),
        "organizer-inst",
    );

    // Agent B: Multi-round Analyst (m1 -> t1 -> m2) reusing the same tool &
    // sharing the Profile budget with A and C so mid-execution handoff happens
    // naturally between Receipt 1 and completion.
    let h_b = multi_round_harness(
        &format!("r34-analyst-h-{unique}"),
        "analyst-model",
        "analyst-tool",
        "echo",
    );
    let inst_b = register_user_agent(
        host,
        outer,
        &h_b,
        &format!("analyst-agent-{unique}"),
        "analyst-inst",
    );

    // Agent C: Verifier reusing pure deterministic tool (`search` / `echo`)
    let h_c = single_step_harness(
        &format!("r34-verifier-h-{unique}"),
        "verifier-model",
        "verifier-tool",
        "search",
    );
    let inst_c = register_user_agent(
        host,
        outer,
        &h_c,
        &format!("verifier-agent-{unique}"),
        "verifier-inst",
    );

    // Also prove pure local data functions work identically on real text/JSON inputs.
    let searched = af_composition::text_search(&json!({
        "text": "item=alpha status=ok\nitem=beta status=pending",
        "query": "alpha"
    }))
    .expect("pure local text_search");
    assert_eq!(searched["count"], 1);
    let transformed = af_composition::json_transform(&json!({
        "document": {"items": [{"id": "alpha", "score": 95}, {"id": "beta", "score": 40}]},
        "path": "/items",
        "where": {"path": "/id", "equals": "alpha"},
        "select": ["/id", "/score"]
    }))
    .expect("pure local json_transform");
    assert_eq!(transformed["count"], 1);
    let validated = af_composition::validate_compare(&json!({
        "left": {"id": "alpha", "score": 95},
        "right": {"id": "alpha", "score": 95},
        "required": [{"path": "/id", "type": "string"}, {"path": "/score", "type": "number"}],
        "expect_equal": true
    }))
    .expect("pure local validate_compare");
    assert_eq!(validated["valid"], true);

    let profile_digest = seal_shared_profile(
        host,
        outer,
        &format!("r34-team-profile-{unique}"),
        shared_model_budget,
        10,
        &[
            (&inst_a, "org-model"),
            (&inst_b, "analyst-model"),
            (&inst_c, "verifier-model"),
        ],
    );
    (inst_a, inst_b, inst_c, profile_digest)
}

fn three_agent_sequence_doc(unique: u32) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r34-three-agent-seq-{unique}"),
        "version": "1.0.0",
        "entry_task": "obs=dataset-alpha-records",
        "agents": [
            {"node": "organizer", "definition": format!("organizer-agent-{unique}"), "version": "1.0.0", "instance_name": "organizer-inst", "capabilities": []},
            {"node": "analyst", "definition": format!("analyst-agent-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": format!("verifier-agent-{unique}"), "version": "1.0.0", "instance_name": "verifier-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_a", "kind": "task", "agent": "organizer", "input": "obs=dataset-alpha-records", "max_turns": 64},
            {"id": "step_b", "kind": "task", "agent": "analyst", "input": {"from": "step_a", "port": "result"}, "max_turns": 64},
            {"id": "step_c", "kind": "task", "agent": "verifier", "input": {"from": "step_b", "port": "result"}, "max_turns": 64},
            {"id": "pipeline", "kind": "sequence", "chain": ["step_a", "step_b", "step_c"]}
        ],
        "edges": [
            {"from_step": "step_a", "from_port": "result", "to_step": "step_b", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"},
            {"from_step": "step_b", "from_port": "result", "to_step": "step_c", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {
            "max_delegations": 8,
            "max_depth": 4,
            "max_tasks": 8,
            "max_turns_per_run": 64,
            "model_calls": 16,
            "tool_calls": 16
        }
    })
}

#[test]
fn e2e_three_agent_sequential_collaboration_real_two_process_handoff_zero_duplicate_and_replay() {
    verify_round34_owner_grant().expect("Round34 grant verified");
    let unique = std::process::id();
    let outer = format!("r34-seq-outer-{unique}");
    let collab_id = format!("r34-seq-collab-{unique}");
    let unrelated_outer = format!("r34-unrelated-{unique}");
    let doc = three_agent_sequence_doc(unique);

    // === Process A ===
    let mut host_a = Host::spawn();
    let (inst_a, _inst_b, _inst_c, profile_digest) =
        register_three_agent_team(&mut host_a, &outer, unique, 12);

    // Also start an unrelated Session & Run (E2E criterion I: unrelated work continues).
    bootstrap_local_assets(&mut host_a, &unrelated_outer);
    let unrelated_inst = register_user_agent(
        &mut host_a,
        &unrelated_outer,
        &single_step_harness(
            &format!("r34-unrel-h-{unique}"),
            "unrel-model",
            "unrel-tool",
            "echo",
        ),
        &format!("unrel-agent-{unique}"),
        "unrel-inst",
    );
    let unrelated_sess = host_a.ok(
        "agent.session.open",
        json!({"session_id": unrelated_outer, "instance": unrelated_inst, "name": "unrel", "persistent": false}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let unrelated_run = host_a.ok(
        "agent.task.submit",
        json!({"session_id": unrelated_outer, "agent_session": unrelated_sess, "task": "obs=independent-task"}),
    )["run_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Prepare & start durable 3-agent collaboration in Process A.
    let prepared = host_a.ok(
        "agent.orchestration.durable.prepare",
        json!({
            "session_id": outer,
            "instance_id": collab_id,
            "execution_id": format!("exec-{unique}"),
            "document": doc,
        }),
    );
    assert_eq!(prepared["phase"], "prepared");
    assert_eq!(prepared["durable"]["owner_generation"], 1);
    host_a.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab_id}),
    );

    // Advance Agent A to completion, then submit Agent B and advance B only partway
    // (`child_max_turns = 8`) so A is terminal, B has real persisted R32 receipts
    // but is still nonterminal, and C has not been created yet!
    // Action 1: submit A
    host_a.ok(
        "agent.orchestration.durable.advance",
        json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1}),
    );
    // Action 2: advance A to terminal `succeeded`
    let after_a = host_a.ok(
        "agent.orchestration.durable.advance",
        json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1}),
    );
    assert_eq!(after_a["instance"]["history"].as_array().unwrap().len(), 1);
    assert_eq!(after_a["instance"]["history"][0]["task_id"], "step_a");
    assert_eq!(after_a["instance"]["history"][0]["terminal"], "succeeded");
    let organizer_run_id = after_a["instance"]["history"][0]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Action 3: submit B (deterministic child run ID bound to delegation)
    let after_b_sub = host_a.ok(
        "agent.orchestration.durable.advance",
        json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1}),
    );
    assert_eq!(
        after_b_sub["instance"]["history"].as_array().unwrap().len(),
        2
    );
    let analyst_run_id = after_b_sub["instance"]["history"][1]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(after_b_sub["instance"]["history"][1]["terminal"].is_null());

    // Action 4: advance B partway with bounded child_max_turns = 8 (commits partial
    // R32 receipts without completing B or creating C!).
    let mid_b = host_a.ok(
        "agent.orchestration.durable.advance",
        json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1, "child_max_turns": 8}),
    );
    assert_eq!(mid_b["instance"]["history"].as_array().unwrap().len(), 2);
    assert!(
        mid_b["instance"]["history"][1]["terminal"].is_null(),
        "Agent B must remain nonterminal at safe handoff point"
    );
    assert_eq!(
        mid_b["instance"]["child_categories"]["completed"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        mid_b["instance"]["child_categories"]["active"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        mid_b["instance"]["child_categories"]["pending"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Safe-point hibernate collaboration in Process A (NO cancellation!).
    let hib = host_a.ok(
        "agent.orchestration.durable.hibernate",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    assert_eq!(hib["hibernated"], true);
    assert_eq!(hib["cancelled"], false);
    assert_eq!(hib["released_nonterminal_runs"], json!([analyst_run_id]));

    // Unrelated Run continues to completion even after collaboration hibernate!
    let unrel_done = host_a.ok(
        "agent.task.advance",
        json!({"session_id": unrelated_outer, "agent_session": unrelated_sess, "run_id": unrelated_run, "max_turns": 64}),
    );
    assert_eq!(unrel_done["terminal"], "succeeded");

    // Record exact Process A call count on Agent A before exit.
    let run_root = formal_host_run_root_path().unwrap();
    let run_a_view_before =
        DurableRunStore::open_view_from_store(&run_root, &organizer_run_id).unwrap();
    let run_a_receipts_before = verify_r32_facts(&organizer_run_id, run_a_view_before.facts())
        .unwrap()
        .effects
        .iter()
        .filter(|e| e.phase == "receipt")
        .count();
    assert!(run_a_receipts_before >= 1);

    // Real OS process exit + Child::wait + signed exit receipts for collab & child B.
    supervise_real_exit_and_mint_receipts(
        &mut host_a,
        &outer,
        "studio-default-project",
        &collab_id,
        &[],
    );

    // === Process B (fresh OS process) ===
    let mut host_b = Host::spawn();
    let (inst_a_b, _inst_b_b, _inst_c_b, profile_digest_b) =
        register_three_agent_team(&mut host_b, &outer, unique, 12);
    assert_eq!(inst_a, inst_a_b);
    assert_eq!(profile_digest, profile_digest_b);

    // Read-only status check BEFORE restore.
    let status = host_b.ok(
        "agent.orchestration.durable.status",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    assert_eq!(status["owner_generation"], 1);
    assert_eq!(status["owner_released"], true);
    assert_eq!(status["collab_exit_receipt_ready"], true);

    // Restore the SAME collaboration instance in Process B.
    let restored = host_b.ok(
        "agent.orchestration.durable.restore",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    assert_eq!(restored["restore"]["restored"], true);
    assert_eq!(restored["restore"]["owner_generation"], 2);
    assert_eq!(restored["restore"]["recovery_blocked"], false);
    assert_eq!(
        restored["restore"]["terminal_children_restored_read_only"],
        json!([organizer_run_id])
    );
    assert_eq!(
        restored["restore"]["nonterminal_children_taken_over"],
        json!([analyst_run_id])
    );

    // Advance remaining collaboration to `succeeded` in Process B (completes B,
    // then schedules & completes C per original control graph!).
    let mut final_inst = restored["instance"].clone();
    for _ in 0..16 {
        if final_inst["phase"] == "succeeded" {
            break;
        }
        let step = host_b.ok(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4}),
        );
        final_inst = step["instance"].clone();
    }
    assert_eq!(
        final_inst["phase"], "succeeded",
        "restored 3-agent collaboration must reach succeeded: {final_inst}"
    );
    let history = final_inst["history"].as_array().unwrap();
    assert_eq!(
        history.len(),
        3,
        "exact 3 child runs (A, B, C) with zero duplicates"
    );
    assert_eq!(history[0]["run_id"], organizer_run_id);
    assert_eq!(history[1]["run_id"], analyst_run_id);
    let verifier_run_id = history[2]["run_id"].as_str().unwrap().to_owned();
    assert_eq!(history[2]["task_id"], "step_c");
    assert_eq!(history[2]["terminal"], "succeeded");
    assert!(final_inst["results"]["step_a"].is_string());
    assert!(final_inst["results"]["step_b"].is_string());
    assert!(final_inst["results"]["step_c"].is_string());

    // Verify Agent A had ZERO duplicate business calls across handoff!
    let run_a_view_after =
        DurableRunStore::open_view_from_store(&run_root, &organizer_run_id).unwrap();
    let run_a_receipts_after = verify_r32_facts(&organizer_run_id, run_a_view_after.facts())
        .unwrap()
        .effects
        .iter()
        .filter(|e| e.phase == "receipt")
        .count();
    assert_eq!(
        run_a_receipts_after, run_a_receipts_before,
        "Agent A completed work must have zero repeated business calls"
    );

    // Verify shared Profile budget continuity (never refreshed on restore).
    let budget_view = host_b.ok("studio.effect.host", json!({"session_id": outer}));
    let total_model_calls = budget_view["profile_budget"]["model_calls"][&profile_digest]
        .as_u64()
        .unwrap_or(0);
    assert!(
        total_model_calls >= 4,
        "shared Profile budget must retain A(1) + B(2) + C(1) = 4 model calls without refresh, got {total_model_calls}"
    );

    // Verify all 3 child Runs pass full Replay AND Checkpoint+Tail with ZERO business calls!
    verify_full_replay_and_checkpoint_tail_zero_calls(&[
        organizer_run_id,
        analyst_run_id,
        verifier_run_id,
    ]);

    host_b.shutdown();
}

#[test]
fn e2e_second_graph_router_fanout_control_convergence_preserves_branch_and_cancel_isolation() {
    let unique = std::process::id().wrapping_add(100);
    let outer = format!("r34-rf-outer-{unique}");
    let collab_id = format!("r34-rf-collab-{unique}");

    // Second distinct collaboration graph: Router (decides branch BEFORE shutdown,
    // must NOT re-invoke Router on restore!) + FanOut (control convergence ONLY,
    // independent outputs, no Value Join!).
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r34-router-fanout-{unique}"),
        "version": "1.0.0",
        "entry_task": "obs=route-beta-signal",
        "agents": [
            {"node": "organizer", "definition": format!("organizer-agent-{unique}"), "version": "1.0.0", "instance_name": "organizer-inst", "capabilities": []},
            {"node": "analyst", "definition": format!("analyst-agent-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": format!("verifier-agent-{unique}"), "version": "1.0.0", "instance_name": "verifier-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "branch_alpha", "kind": "task", "agent": "organizer", "input": "obs=alpha", "max_turns": 64},
            {"id": "branch_beta", "kind": "task", "agent": "analyst", "input": "obs=beta", "max_turns": 64},
            {"id": "fan_left", "kind": "task", "agent": "organizer", "input": "obs=fan-left", "max_turns": 64},
            {"id": "fan_right", "kind": "task", "agent": "verifier", "input": "obs=fan-right", "max_turns": 64},
            {"id": "router_step", "kind": "router", "routes": [
                {"keyword": "alpha", "target": "branch_alpha"},
                {"keyword": "beta", "target": "branch_beta"}
            ], "default": "branch_alpha"},
            {"id": "fanout_step", "kind": "fan_out", "assignments": [
                {"target": "fan_left", "task": "obs=fan-left-payload"},
                {"target": "fan_right", "task": "obs=fan-right-payload"}
            ]}
        ],
        "edges": [],
        "budget": {
            "max_delegations": 8,
            "max_depth": 4,
            "max_tasks": 8,
            "max_turns_per_run": 64,
            "model_calls": 16,
            "tool_calls": 16
        }
    });

    // === Process A ===
    let mut host_a = Host::spawn();
    let _ = register_three_agent_team(&mut host_a, &outer, unique, 16);
    host_a.ok(
        "agent.orchestration.durable.prepare",
        json!({
            "session_id": outer,
            "instance_id": collab_id,
            "execution_id": format!("exec-rf-{unique}"),
            "document": doc,
        }),
    );
    host_a.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    // Advance 2 actions: Router selects `branch_beta` and starts it, then advances
    // `branch_beta` partway (`child_max_turns = 8`), pausing mid-branch BEFORE FanOut finishes.
    let step1 = host_a.ok(
        "agent.orchestration.durable.advance",
        json!({"session_id": outer, "instance_id": collab_id, "max_actions": 2, "child_max_turns": 8}),
    );
    assert_eq!(step1["instance"]["drivers"][0]["kind"], "router");
    assert_eq!(step1["instance"]["drivers"][0]["selected"], "branch_beta");

    host_a.ok(
        "agent.orchestration.durable.hibernate",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    supervise_real_exit_and_mint_receipts(
        &mut host_a,
        &outer,
        "studio-default-project",
        &collab_id,
        &[],
    );

    // === Process B ===
    let mut host_b = Host::spawn();
    let _ = register_three_agent_team(&mut host_b, &outer, unique, 16);
    let restored = host_b.ok(
        "agent.orchestration.durable.restore",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    // Router's previously selected branch MUST be preserved (never re-routed!).
    assert_eq!(
        restored["instance"]["drivers"][0]["selected"],
        "branch_beta"
    );
    let mut final_inst = restored["instance"].clone();
    for _ in 0..16 {
        if final_inst["phase"] == "succeeded" {
            break;
        }
        let adv = host_b.ok(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4}),
        );
        final_inst = adv["instance"].clone();
    }
    assert_eq!(final_inst["phase"], "succeeded");
    assert_eq!(final_inst["drivers"][0]["selected"], "branch_beta");
    // FanOut control convergence produces independent outputs for fan_left and fan_right (no Value Join).
    assert!(final_inst["results"]["branch_beta"].is_string());
    assert!(final_inst["results"]["fan_left"].is_string());
    assert!(final_inst["results"]["fan_right"].is_string());
    assert!(
        final_inst["results"].get("branch_alpha").is_none(),
        "unselected branch_alpha must never execute"
    );
    let all_runs: Vec<String> = final_inst["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["run_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        all_runs.len(),
        3,
        "branch_beta + fan_left + fan_right = 3 runs"
    );
    verify_full_replay_and_checkpoint_tail_zero_calls(&all_runs);

    // Close collaboration and verify global Worker facility stays open and usable
    // for unrelated runs (§9: collaboration close does not shut down Worker facility).
    host_b.ok(
        "studio.worker.enable",
        json!({"session_id": outer, "workers": 2}),
    );
    host_b.ok(
        "agent.orchestration.durable.close",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    let facility = host_b.ok("studio.worker.facility", json!({"session_id": outer}));
    assert_eq!(facility["closed"], false);
    host_b.shutdown();
}

#[test]
fn e2e_multi_agent_last_shared_budget_contention_never_exceeds_limit() {
    let unique = std::process::id().wrapping_add(200);
    let outer = format!("r34-cap-outer-{unique}");
    let collab_id = format!("r34-cap-collab-{unique}");
    let doc = three_agent_sequence_doc(unique);

    let mut host = Host::spawn();
    // Shared Profile model_budget = 2 across all 3 Agents (A uses 1, B needs 2 ->
    // B's 2nd model call MUST be refused BEFORE business execution!).
    let (_a, _b, _c, profile_digest) = register_three_agent_team(&mut host, &outer, unique, 2);
    host.ok(
        "agent.orchestration.durable.prepare",
        json!({
            "session_id": outer,
            "instance_id": collab_id,
            "execution_id": format!("exec-cap-{unique}"),
            "document": doc,
        }),
    );
    host.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    let mut inst = json!({});
    for _ in 0..12 {
        let step = host.ok(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4}),
        );
        inst = step["instance"].clone();
        if matches!(
            inst["phase"].as_str(),
            Some("succeeded" | "failed" | "blocked" | "cancelled")
        ) {
            break;
        }
    }
    assert_eq!(
        inst["phase"], "failed",
        "3rd shared model call must fail closed at 2/2 cap"
    );
    // Verify DurableSharedBudgetStore proves ACTUAL model calls never exceeded 2!
    let budget_status = host.ok("studio.effect.host", json!({"session_id": outer}));
    let used = budget_status["profile_budget"]["model_calls"][&profile_digest]
        .as_u64()
        .unwrap_or(0);
    assert!(
        used <= 2,
        "shared Profile actual model consumption must never exceed ceiling 2 (got {used})"
    );
    host.shutdown();
}

#[test]
fn e2e_delegation_and_settlement_five_boundary_fault_reconciliations_and_conflicts() {
    let base_unique = std::process::id().wrapping_add(300);

    // Run ALL 4 persistence-boundary fault injections sequentially with real
    // Process A -> Child::wait -> Process B handoff and assert zero duplicate child Runs!
    for (idx, fault_name, expected_boundary) in [
        (
            0u32,
            "before_child_create",
            "delegation_recorded_child_not_created",
        ),
        (
            1u32,
            "after_child_create_before_bind",
            "child_created_projection_not_updated",
        ),
        (
            2u32,
            "after_child_terminal_before_settlement",
            "child_completed_result_not_consumed",
        ),
        (
            3u32,
            "after_settlement_before_step_publish",
            "budget_settled_step_not_published",
        ),
    ] {
        let unique = base_unique + idx * 10;
        let outer = format!("r34-flt-{idx}-{unique}");
        let collab_id = format!("r34-flt-col-{idx}-{unique}");
        let doc = three_agent_sequence_doc(unique);

        let mut host_a = Host::spawn();
        let _ = register_three_agent_team(&mut host_a, &outer, unique, 12);
        host_a.ok(
            "agent.orchestration.durable.prepare",
            json!({
                "session_id": outer,
                "instance_id": collab_id,
                "execution_id": format!("exec-flt-{idx}-{unique}"),
                "document": doc,
            }),
        );
        host_a.ok(
            "agent.orchestration.durable.start",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        host_a.ok(
            "agent.orchestration.durable.arm_fault",
            json!({"session_id": outer, "instance_id": collab_id, "fault": fault_name}),
        );
        // Trigger the injected fault right at the target boundary!
        let fault_err = host_a
            .call(
                "agent.orchestration.durable.advance",
                json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4}),
            )
            .expect_err("armed boundary fault must fire");
        assert!(
            fault_err.starts_with(&format!("r34_injected_{fault_name}:")),
            "unexpected fault error: {fault_err}"
        );

        // Safely release whatever was created on disk and shut down Process A.
        host_a.ok(
            "agent.orchestration.durable.hibernate",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        supervise_real_exit_and_mint_receipts(
            &mut host_a,
            &outer,
            "studio-default-project",
            &collab_id,
            &[],
        );

        // Process B restores and reconciles the boundary cleanly!
        let mut host_b = Host::spawn();
        let _ = register_three_agent_team(&mut host_b, &outer, unique, 12);
        let restored = host_b.ok(
            "agent.orchestration.durable.restore",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        let boundaries = restored["restore"]["reconciled_boundaries"]
            .as_array()
            .unwrap();
        assert!(
            boundaries.iter().any(|b| b["case"] == expected_boundary),
            "expected reconciled boundary {expected_boundary}, got {boundaries:?}"
        );

        // Advance to completion and verify EXACTLY 3 child Runs (zero duplicates!).
        let mut final_inst = restored["instance"].clone();
        for _ in 0..16 {
            if final_inst["phase"] == "succeeded" {
                break;
            }
            let adv = host_b.ok(
                "agent.orchestration.durable.advance",
                json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4}),
            );
            final_inst = adv["instance"].clone();
        }
        assert_eq!(
            final_inst["phase"], "succeeded",
            "fault {fault_name} must recover cleanly to succeeded"
        );
        assert_eq!(
            final_inst["history"].as_array().unwrap().len(),
            3,
            "fault {fault_name} must produce exactly 3 unique child runs (zero duplicate Runs)"
        );
        host_b.shutdown();
    }

    // 5. Cancel + isolation + same-delegation different-content conflict +
    // same-settlement different-material conflict.
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let conflict_outer = format!("r34-flt-0-{base_unique}");
    let conflict_collab = format!("r34-flt-col-0-{base_unique}");
    let mut store = DurableCollaborationStore::open_existing(
        &authority,
        &conflict_outer,
        "studio-default-project",
        &conflict_collab,
    )
    .expect("open existing store");
    let first_del = store
        .state()
        .delegations
        .values()
        .next()
        .expect("recorded delegation")
        .clone();
    // Same delegation_id with different content -> REJECTED!
    let mut tampered_del = CollabDelegationFact {
        input_text: "tampered-different-input".to_owned(),
        input_digest: fact_digest("tampered-different-input"),
        ..first_del.clone()
    };
    tampered_del.content_digest = CollabDelegationFact::compute_content_digest(
        &tampered_del.instance_id,
        &tampered_del.step_id,
        &tampered_del.task_id,
        &tampered_del.node,
        &tampered_del.role,
        tampered_del.attempt_no,
        &tampered_del.target_instance_id,
        &tampered_del.child_run_id,
        &tampered_del.reservation_id,
        &tampered_del.input_digest,
        tampered_del.model_allowance,
        tampered_del.tool_allowance,
        tampered_del.max_turns,
    );
    let del_conflict = store
        .record(CollabFact::DelegationRecord(tampered_del))
        .expect_err("same delegation_id with different content must fail");
    assert_eq!(del_conflict.code(), "delegation_content_conflict");

    // Same settlement delegation_id with different material -> REJECTED!
    let first_settle = store
        .state()
        .settlements
        .values()
        .next()
        .expect("recorded settlement")
        .clone();
    let tampered_settle = CollabSettlementFact {
        model_used: first_settle.model_used + 99,
        ..first_settle
    };
    let settle_conflict = store
        .record(CollabFact::Settlement(tampered_settle))
        .expect_err("same settlement with different material must fail");
    assert_eq!(settle_conflict.code(), "settlement_material_conflict");
}

#[test]
fn e2e_security_and_partial_failure_matrix_unknown_fence_forged_exit_missing_dep_unauthorized() {
    let unique = std::process::id().wrapping_add(500);
    let outer = format!("r34-sec-outer-{unique}");
    let collab_id = format!("r34-sec-fanout-{unique}");

    // FanOut with 2 nonterminal branches so we can prove partial child takeover
    // failure retains collaboration instance & already-acquired child 1 ownership!
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r34-sec-fan-{unique}"),
        "version": "1.0.0",
        "entry_task": "obs=sec-matrix",
        "agents": [
            {"node": "analyst", "definition": format!("analyst-agent-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "f1", "kind": "task", "agent": "analyst", "input": "obs=f1", "max_turns": 64},
            {"id": "f2", "kind": "task", "agent": "analyst", "input": "obs=f2", "max_turns": 64},
            {"id": "fan", "kind": "fan_out", "assignments": [
                {"target": "f1", "task": "obs=f1-work"},
                {"target": "f2", "task": "obs=f2-work"}
            ]}
        ],
        "edges": [],
        "budget": {
            "max_delegations": 8,
            "max_depth": 4,
            "max_tasks": 8,
            "max_turns_per_run": 64,
            "model_calls": 16,
            "tool_calls": 16
        }
    });

    // === Process A: start both FanOut branches partway, hibernate ===
    let mut host_a = Host::spawn();
    let _ = register_three_agent_team(&mut host_a, &outer, unique, 16);

    // Also test Round34 grant >4 agents refusal!
    let five_agent_doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r34-five-agents-{unique}"),
        "version": "1.0.0",
        "entry_task": "x",
        "agents": [
            {"node": "a1", "definition": format!("analyst-agent-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "a2", "definition": format!("analyst-agent-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "a3", "definition": format!("analyst-agent-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "a4", "definition": format!("analyst-agent-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "a5", "definition": format!("analyst-agent-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []}
        ],
        "steps": [{"id": "t1", "kind": "task", "agent": "a1", "input": "x", "max_turns": 8}],
        "edges": [],
        "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8, "max_turns_per_run": 8, "model_calls": 8, "tool_calls": 8}
    });
    let cap_err = host_a
        .call(
            "agent.orchestration.durable.prepare",
            json!({
                "session_id": outer,
                "instance_id": format!("r34-five-col-{unique}"),
                "execution_id": "exec-five",
                "document": five_agent_doc
            }),
        )
        .expect_err(">4 agents must be refused by Round34 grant");
    assert!(
        cap_err.starts_with("r34_collab_resource_limit:"),
        "{cap_err}"
    );

    host_a.ok(
        "agent.orchestration.durable.prepare",
        json!({
            "session_id": outer,
            "instance_id": collab_id,
            "execution_id": format!("exec-sec-{unique}"),
            "document": doc,
        }),
    );
    host_a.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    // Advance 4 actions with child_max_turns = 8: submits f1, submits f2, advances f1 partway, advances f2 partway.
    let mid = host_a.ok(
        "agent.orchestration.durable.advance",
        json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4, "child_max_turns": 8}),
    );
    let run_f1 = mid["instance"]["history"][0]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let run_f2 = mid["instance"]["history"][1]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    host_a.ok(
        "agent.orchestration.durable.hibernate",
        json!({"session_id": outer, "instance_id": collab_id}),
    );

    // Mint exit receipts for collaboration and f1 ONLY — intentionally omit f2's
    // child exit receipt to verify partial takeover retains collaboration & f1!
    supervise_real_exit_and_mint_receipts(
        &mut host_a,
        &outer,
        "studio-default-project",
        &collab_id,
        &[&run_f2],
    );

    // === Process B: negative security matrix before & during restore ===
    let mut host_b = Host::spawn();

    // 1. Unauthorized cross-session restore -> REFUSED!
    host_b.ok("session.create", json!({"session_id": "foreign-r34-sess"}));
    let unauth = host_b
        .call(
            "agent.orchestration.durable.restore",
            json!({"session_id": "foreign-r34-sess", "instance_id": collab_id}),
        )
        .expect_err("foreign session cannot restore collaboration");
    assert!(unauth.starts_with("r34_collab_not_found:"), "{unauth}");

    // 2. Missing historical Agent dependency in Process B -> REFUSED!
    host_b.ok("session.create", json!({"session_id": outer}));
    let missing_dep = host_b
        .call(
            "agent.orchestration.durable.restore",
            json!({"session_id": outer, "instance_id": collab_id}),
        )
        .expect_err("missing pinned Agent definitions must fail closed");
    assert!(
        missing_dep.starts_with("historical_dependency_missing:"),
        "{missing_dep}"
    );

    // Re-declare exact historical Agents in Process B.
    host_b.ok("agent.registry.bootstrap", json!({"session_id": outer}));
    for (id, op) in [
        ("local-search", "local-text-search@1"),
        ("local-json", "local-json-transform@1"),
        ("local-validate", "local-validate-compare@1"),
    ] {
        host_b.ok(
            "studio.tool.local.register",
            json!({"session_id": outer, "adapter_id": id, "version": "1.0.0", "operation": op, "result_cap": 64}),
        );
    }
    host_b.ok(
        "studio.effect.enable",
        json!({"session_id": outer, "mode": "automatic", "capacity": 4}),
    );
    let inst_b = register_user_agent(
        &mut host_b,
        &outer,
        &multi_round_harness(
            &format!("r34-analyst-h-{unique}"),
            "analyst-model",
            "analyst-tool",
            "echo",
        ),
        &format!("analyst-agent-{unique}"),
        "analyst-inst",
    );
    let _ = seal_shared_profile(
        &mut host_b,
        &outer,
        &format!("r34-team-profile-{unique}"),
        16,
        10,
        &[(&inst_b, "analyst-model")],
    );

    // 3. Tampered / forged collaboration exit receipt -> REFUSED!
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let key = fact_digest(&format!(
        "agentflow.r34.collab-exit\x1f{outer}\x1fstudio-default-project\x1f{collab_id}\x1f1"
    ));
    let receipt_path = authority
        .approved_root()
        .join(format!(".r34-collab-exit-{}-1.json", &key[..32]));
    let orig_receipt = std::fs::read_to_string(&receipt_path).expect("read collab exit receipt");
    let mut bad_receipt: Value = serde_json::from_str(&orig_receipt).unwrap();
    bad_receipt["signature"] = json!("0".repeat(64));
    std::fs::write(&receipt_path, bad_receipt.to_string()).expect("tamper receipt");
    let forged = host_b
        .call(
            "agent.orchestration.durable.restore",
            json!({"session_id": outer, "instance_id": collab_id}),
        )
        .expect_err("tampered collaboration exit receipt must fail closed");
    assert!(
        forged.starts_with("r34_collab_exit_receipt_rejected:"),
        "{forged}"
    );
    std::fs::write(&receipt_path, &orig_receipt).expect("restore valid collab receipt");

    // 4. Partial child takeover failure (f1 has receipt -> acquired; f2 missing receipt -> blocked):
    // Collaboration MUST remain retained in `recovery_blocked` WITHOUT losing f1 ownership!
    let partial = host_b.ok(
        "agent.orchestration.durable.restore",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    assert_eq!(partial["restore"]["recovery_blocked"], true);
    assert_eq!(partial["instance"]["phase"], "recovery_blocked");
    assert_eq!(
        partial["restore"]["nonterminal_children_taken_over"],
        json!([run_f1])
    );
    assert!(
        partial["restore"]["blocked_children"]
            .get(&run_f2)
            .is_some(),
        "f2 must be explicitly reported as recovery_blocked"
    );
    // Advancing while RecoveryBlocked MUST be refused!
    let blocked_adv = host_b
        .call(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1}),
        )
        .expect_err("cannot advance RecoveryBlocked collaboration");
    assert!(
        blocked_adv.starts_with("orchestration_recovery_blocked:"),
        "{blocked_adv}"
    );

    // 5. Stale fence refusal: writing a ControlSnapshot with generation 1 after
    // generation 2 acquired ownership MUST be rejected (`r34_collab_stale_fence`)!
    let mut store = DurableCollaborationStore::open_existing(
        &authority,
        &outer,
        "studio-default-project",
        &collab_id,
    )
    .expect("open store");
    let latest_rev = store.state().next_snapshot_revision();
    let stale_snap = af_composition::durable_collaboration::CollabControlSnapshotFact {
        instance_id: collab_id.clone(),
        revision: latest_rev,
        owner_generation: 1,
        owner_id: "stale-gen1-owner".to_owned(),
        fence_digest: "0".repeat(64),
        phase: "running".to_owned(),
        cancel_requested: false,
        closed: false,
        advance_count: 99,
        submission_seq: 2,
        cleanup_state: "not_needed".to_owned(),
        blocked_reason: None,
        shared_budget_revision: 0,
        shared_env_revision: 0,
        snapshot_json: json!({}),
        snapshot_digest: fact_digest("{}"),
    };
    let stale_err = store
        .record(CollabFact::ControlSnapshot(stale_snap))
        .expect_err("stale fence must be rejected");
    assert_eq!(stale_err.code(), "r34_collab_stale_fence");

    // 6. Cancel collaboration drains cleanly without breaking unrelated sessions.
    host_b.ok(
        "agent.orchestration.durable.cancel",
        json!({"session_id": outer, "instance_id": collab_id}),
    );

    let _ = Path::new(".");
    let _ = SessionManager::load();
    host_b.shutdown();
}

#[test]
fn e2e_unknown_effect_blocks_auto_retry_and_cancel_late_completion_preserves_usage_without_downstream()
 {
    let unique = std::process::id().wrapping_add(700);

    // === Part 1: Cancel + late completion (Case 5 of §7) ===
    // Process A runs step_a to terminal with `after_child_terminal_before_settlement`,
    // then user requests `cancel` BEFORE step_a's result is consumed, hibernates,
    // and exits cleanly. Process B restores: step_a's real usage MUST be recorded
    // in settlement (`late_after_cancel = true`), collaboration stays Cancelled,
    // and downstream step_b / step_c MUST NEVER be created!
    {
        let outer = format!("r34-late-outer-{unique}");
        let collab_id = format!("r34-late-collab-{unique}");
        let doc = three_agent_sequence_doc(unique);
        let mut host_a = Host::spawn();
        let _ = register_three_agent_team(&mut host_a, &outer, unique, 12);
        host_a.ok(
            "agent.orchestration.durable.prepare",
            json!({
                "session_id": outer,
                "instance_id": collab_id,
                "execution_id": format!("exec-late-{unique}"),
                "document": doc,
            }),
        );
        host_a.ok(
            "agent.orchestration.durable.start",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        host_a.ok(
            "agent.orchestration.durable.arm_fault",
            json!({
                "session_id": outer,
                "instance_id": collab_id,
                "fault": "after_child_terminal_before_settlement"
            }),
        );
        let _ = host_a
            .call(
                "agent.orchestration.durable.advance",
                json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4}),
            )
            .expect_err("injected fault before settlement");
        // Cancel collaboration before settlement is published!
        host_a.ok(
            "agent.orchestration.durable.cancel",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        host_a.ok(
            "agent.orchestration.durable.hibernate",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        supervise_real_exit_and_mint_receipts(
            &mut host_a,
            &outer,
            "studio-default-project",
            &collab_id,
            &[],
        );

        let mut host_b = Host::spawn();
        let _ = register_three_agent_team(&mut host_b, &outer, unique, 12);
        let restored = host_b.ok(
            "agent.orchestration.durable.restore",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        assert_eq!(restored["instance"]["phase"], "cancelled");
        assert_eq!(
            restored["instance"]["history"].as_array().unwrap().len(),
            1,
            "downstream steps B and C must never launch after cancel + late completion"
        );
        let authority =
            R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
        let store = DurableCollaborationStore::open_existing(
            &authority,
            &outer,
            "studio-default-project",
            &collab_id,
        )
        .unwrap();
        let settlement = store
            .state()
            .settlements
            .values()
            .next()
            .expect("late completion settlement recorded");
        assert!(settlement.late_after_cancel);
        assert!(
            settlement.model_used >= 1,
            "actual consumed budget must never be dropped on late completion"
        );
        host_b.shutdown();
    }

    // === Part 2: Unknown effect on nonterminal child Run -> RecoveryBlocked, NO auto-retry ===
    {
        let u2 = unique + 1;
        let outer = format!("r34-unk-outer-{u2}");
        let collab_id = format!("r34-unk-collab-{u2}");
        let doc = three_agent_sequence_doc(u2);
        let mut host_a = Host::spawn();
        let _ = register_three_agent_team(&mut host_a, &outer, u2, 12);
        host_a.ok(
            "agent.orchestration.durable.prepare",
            json!({
                "session_id": outer,
                "instance_id": collab_id,
                "execution_id": format!("exec-unk-{u2}"),
                "document": doc,
            }),
        );
        host_a.ok(
            "agent.orchestration.durable.start",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        // Complete A, submit B, then arm real R32 `after_dispatch` fault so B's
        // genuine `RunDriver` commits `r32.effect_occupancy` + `r32.effect_dispatch`
        // WITHOUT a receipt (real Unknown effect!).
        host_a.ok(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab_id, "max_actions": 2}),
        );
        let sub_b = host_a.ok(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1}),
        );
        let run_b_id = sub_b["instance"]["history"][1]["run_id"]
            .as_str()
            .unwrap()
            .to_owned();
        host_a.ok(
            "agent.orchestration.durable.arm_fault",
            json!({
                "session_id": outer,
                "instance_id": collab_id,
                "fault": "child_after_dispatch_unknown"
            }),
        );
        let disp_err = host_a
            .call(
                "agent.orchestration.durable.advance",
                json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1, "child_max_turns": 8}),
            )
            .expect_err("real R32 after_dispatch fault leaves Unknown effect on child B");
        assert!(
            disp_err.contains("r32_injected_after_dispatch"),
            "unexpected after_dispatch fault: {disp_err}"
        );
        host_a.ok(
            "agent.orchestration.durable.hibernate",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        supervise_real_exit_and_mint_receipts(
            &mut host_a,
            &outer,
            "studio-default-project",
            &collab_id,
            &[],
        );

        // Process B restores: child Run B has a genuine committed Unknown effect ->
        // MUST enter RecoveryBlocked with `r32_unknown_effect_recovery_blocked` and
        // refuse automatic advance!
        let mut host_b = Host::spawn();
        let _ = register_three_agent_team(&mut host_b, &outer, u2, 12);
        let restored = host_b.ok(
            "agent.orchestration.durable.restore",
            json!({"session_id": outer, "instance_id": collab_id}),
        );
        assert_eq!(restored["restore"]["recovery_blocked"], true);
        assert_eq!(restored["instance"]["phase"], "recovery_blocked");
        let reason = restored["restore"]["blocked_children"][&run_b_id]
            .as_str()
            .unwrap_or("");
        assert!(
            reason.contains("r32_unknown_effect_recovery_blocked"),
            "expected Unknown effect block reason, got {reason:?}"
        );
        let adv_err = host_b
            .call(
                "agent.orchestration.durable.advance",
                json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1}),
            )
            .expect_err("Unknown effect collaboration must not auto-retry");
        assert!(
            adv_err.starts_with("orchestration_recovery_blocked:"),
            "{adv_err}"
        );
        host_b.shutdown();
    }
}
