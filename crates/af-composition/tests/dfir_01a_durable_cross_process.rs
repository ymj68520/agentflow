//! DFIR-01A real cross-process durable data-flow closure (goal §七, DURABLE_DFIR_DATAFLOW).
//!
//! A supervised `af-session` host (process A) runs a four-agent forensic
//! orchestration with real `result -> task` data edges (collect -> exact ->
//! norm -> envelope) up to a mid-flight safe point where one child run has
//! settled and another is still non-terminal. The test process is the R32
//! supervisor: it asks host A to shut down, reaps the real child via
//! `Child::wait` (clean zero exit), and mints the signed collaboration +
//! child-run exit receipts through the formal host authority. A second fresh
//! OS process (host B) then calls `durable.restore`, takes ownership with a new
//! owner generation, continues the SAME runs and completes the gate-relevant
//! evidence envelope. No external script drives the agents; the supervisor
//! only reaps/mints receipts (the R32 authority boundary) and reads state.
#![forbid(unsafe_code)]

use af_composition::durable_run::DurableRunStore;
use af_composition::durable_takeover::{
    R32HostAuthority, formal_host_root_path, formal_host_run_root_path, verify_r32_facts,
    verify_round34_owner_grant,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

const PROJECT: &str = "studio-default-project";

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
        Self { child, stdin, stdout, seq: 0 }
    }

    fn call(&mut self, op: &str, params: Value) -> Result<Value, String> {
        self.seq += 1;
        let req = json!({
            "request_id": format!("dfir01a-{}-{}", self.child.id(), self.seq),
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
        self.call(op, params).unwrap_or_else(|err| panic!("{op} failed: {err}"))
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

fn tool_first_harness(unique: u32, role: &str, component: &str, adapter: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("dfir01a-{role}-harness-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": format!("{component}-model"),
             "behavior": "react_model", "version": "1.0.0", "implementation": "react-model",
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": format!("{component}-tool"),
             "behavior": "echo", "version": "1.0.0", "implementation": adapter,
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": format!("{component}-model"),
             "behavior": "react_model", "version": "1.0.0", "implementation": "react-model",
             "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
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

struct AgentSpec {
    role: &'static str,
    adapter: &'static str,
    args_template: &'static str,
}

fn register_team(host: &mut Host, session: &str, unique: u32) {
    host.ok("session.create", json!({"session_id": session}));
    host.ok("agent.registry.bootstrap", json!({"session_id": session}));
    for (adapter, operation) in [
        ("local-json", "local-json-transform@1"),
        ("local-event-filter", "local-event-filter@1"),
        ("local-envelope", "local-evidence-envelope@1"),
    ] {
        host.ok(
            "studio.tool.local.register",
            json!({"session_id": session, "adapter_id": adapter,
                   "version": "1.0.0", "operation": operation, "result_cap": 128}),
        );
    }
    host.ok(
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    host.ok("studio.worker.enable", json!({"session_id": session}));

    let specs = [
        AgentSpec { role: "collect", adapter: "local-json",
            args_template: "document={task};path=/events" },
        AgentSpec { role: "exact", adapter: "local-event-filter",
            args_template: "document={task};field=/event_id;equals=json:4625" },
        AgentSpec { role: "norm", adapter: "local-json",
            args_template: "document={task};path=/items;select=json:[\"/evidence_id\"]" },
        AgentSpec { role: "envelope", adapter: "local-envelope",
            // expected_total is an independent expectation over the fixed input
            // dossier (exactly two of its three events carry event_id 4625),
            // not a count read back from the filter's own result.
            args_template: "document={task};case_id=dfir01a-cross;evidence_id=dfir-exact;\
source_id=local-event-filter;source_locator=task://dfir/exact;stage=exact;expected_total=2" },
    ];
    for spec in specs {
        let agent_id = format!("dfir01a-{}-{}", spec.role, unique);
        let inst = format!("dfir01a-{}-inst", spec.role);
        let component = format!("dfir01a-{}-c-{}", spec.role, unique);
        let harness = tool_first_harness(unique, spec.role, &component, spec.adapter);
        let assembled = host.ok(
            "studio.harness.assemble",
            json!({"session_id": session, "document": harness}),
        );
        host.ok(
            "agent.definition.register",
            json!({
                "session_id": session, "id": agent_id, "version": "1.0.0",
                "task_input": "task", "result_output": "answer",
                "document": assembled["document"],
                "bindings": bindings_of(&assembled),
                "capabilities": ["local-deterministic", "local_data_read"],
            }),
        );
        let instance_id = host
            .ok(
                "agent.instantiate",
                json!({"session_id": session, "definition": agent_id,
                       "version": "1.0.0", "name": inst}),
            )["instance_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let profile_id = format!("dfir01a-{}-prof-{}", spec.role, unique);
        host.ok(
            "studio.profile.register",
            json!({"session_id": session, "profile": {
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": profile_id, "profile_version": "1.0.0",
                "implementation_id": "react-model", "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": spec.adapter, "final_on_observation": "true",
                           "args_template": spec.args_template},
                "tool_catalog": [spec.adapter], "tool_call_limit": 64,
                "prompt_template": "task={task}\nobs={observation}",
                "context_fields": ["task", "observation"],
                "input_type": "string", "output_type": "string",
                "failure_types": ["capability"],
                "model_budget": 64, "tool_budget": 64
            }}),
        );
        host.ok(
            "studio.instance.seal",
            json!({"session_id": session, "instance_id": instance_id,
                   "profiles": [{"component": format!("{component}-model"),
                                 "profile_id": profile_id, "profile_version": "1.0.0"}]}),
        );
    }
}

fn orchestration_doc(unique: u32, entry: &str) -> Value {
    let agent = |role: &str| {
        json!({
            "node": role,
            "definition": format!("dfir01a-{}-{}", role, unique),
            "version": "1.0.0",
            "instance_name": format!("dfir01a-{}-inst", role),
            "capabilities": []
        })
    };
    let edge = |from: &str, to: &str| {
        json!({"from_step": from, "from_port": "result", "to_step": to,
               "to_port": "task", "output_type": "string", "input_type": "string",
               "budget_owner": "root", "on_failure": "abort"})
    };
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("dfir01a-cross-doc-{unique}"),
        "version": "1.0.0",
        "entry_task": entry,
        "agents": [agent("collect"), agent("exact"), agent("norm"), agent("envelope")],
        "steps": [
            {"id": "s-collect", "kind": "task", "agent": "collect",
             "input": "entry", "max_turns": 8},
            {"id": "s-exact", "kind": "task", "agent": "exact",
             "input": {"from": "s-collect", "port": "result"}, "max_turns": 8},
            {"id": "s-norm", "kind": "task", "agent": "norm",
             "input": {"from": "s-exact", "port": "result"}, "max_turns": 8},
            {"id": "s-env", "kind": "task", "agent": "envelope",
             "input": {"from": "s-norm", "port": "result"}, "max_turns": 8},
            {"id": "seq", "kind": "sequence",
             "chain": ["s-collect", "s-exact", "s-norm", "s-env"]}
        ],
        "edges": [edge("s-collect", "s-exact"), edge("s-exact", "s-norm"),
                   edge("s-norm", "s-env")],
        "budget": {"max_delegations": 8, "max_depth": 6, "max_tasks": 8,
                   "max_turns_per_run": 8, "model_calls": 64, "tool_calls": 64}
    })
}

fn advance_once(host: &mut Host, outer: &str, collab: &str) -> Value {
    host.ok(
        "agent.orchestration.durable.advance",
        json!({"session_id": outer, "instance_id": collab, "max_actions": 1}),
    )
}

/// Real R32 supervision: controlled shutdown, reaped `Child::wait`, and signed
/// exit receipts for the collaboration and each delegated child run. Returns
/// the child run ids that received a reaped exit receipt.
fn supervise_exit_and_mint_receipts(
    host: &mut Host,
    outer: &str,
    collab: &str,
) -> Vec<String> {
    host.shutdown();
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let exited = authority.reap_child(&mut host.child).expect("reaped zero exit");
    assert_eq!(exited.exit_code(), 0, "supervised host exits cleanly");
    let store = af_composition::durable_collaboration::DurableCollaborationStore::open_existing(
        &authority, outer, PROJECT, collab,
    )
    .unwrap();
    let state = store.state();
    let owner = state.current_owner().expect("collab owner");
    let release = state.current_release().expect("collab release");
    authority
        .record_collab_exit_receipt_from_reaped(
            outer,
            PROJECT,
            collab,
            owner.owner_generation,
            &owner.owner_id,
            owner.process_id,
            &owner.digest(),
            &release.digest(),
            &exited,
        )
        .expect("collab exit receipt");
    let mut receipt_run_ids = Vec::new();
    for delegation in state.delegations.values() {
        if let Ok(view) = DurableRunStore::open_view_from_store(&run_root, &delegation.child_run_id)
            && let Ok(r32) = verify_r32_facts(&delegation.child_run_id, view.facts())
            && let Some(child_owner) = r32.current_owner()
            && child_owner.process_id == exited.process_id()
            && let Some(child_release) = r32
                .releases
                .iter()
                .find(|r| r.owner_generation == child_owner.owner_generation)
        {
            authority
                .record_exit_receipt_from_reaped(&run_root, child_owner, child_release, &exited)
                .expect("child run exit receipt");
            receipt_run_ids.push(delegation.child_run_id.clone());
        }
    }
    receipt_run_ids
}

#[test]
fn dfir_cross_process_durable_chain_restores_and_completes() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(910);
    let outer = format!("dfir01a-cross-{unique}");
    let collab = format!("dfir01a-collab-{unique}");
    // A bounded forensic dossier: two 4625 events plus a distractor event id.
    let entry = "dfir-case:json:{\"events\":[{\"event_id\":4625,\"evidence_id\":\"L03\"},\
{\"event_id\":46250,\"evidence_id\":\"L07\"},{\"event_id\":4625,\"evidence_id\":\"L11\"}]}";

    // === Process A: run the real data-edge chain to a mid-flight point. ===
    let mut host_a = Host::spawn();
    register_team(&mut host_a, &outer, unique);
    let doc = orchestration_doc(unique, entry);
    host_a.ok(
        "agent.orchestration.durable.prepare",
        json!({"session_id": outer, "instance_id": collab,
               "execution_id": format!("exec-{collab}"), "document": doc}),
    );
    host_a.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab}),
    );

    // Advance until at least one child settled while another is non-terminal.
    let mut mid: Option<Value> = None;
    for _ in 0..40 {
        let view = advance_once(&mut host_a, &outer, &collab);
        let inst = &view["instance"];
        let history = inst["history"].as_array().cloned().unwrap_or_default();
        let settled = history.iter().any(|h| h["terminal"] == "succeeded");
        let live = history.iter().any(|h| h["terminal"].is_null());
        if inst["phase"] == "succeeded" || inst["phase"] == "failed" {
            panic!("chain terminated before mid-flight handoff: {inst}");
        }
        if settled && live {
            mid = Some(view);
            break;
        }
    }
    let mid = mid.expect("reached one-settled/one-live safe point");
    let history = mid["instance"]["history"].as_array().unwrap();
    let settled_run = history
        .iter()
        .find(|h| h["terminal"] == "succeeded")
        .expect("a settled child run");
    let live_run = history
        .iter()
        .find(|h| h["terminal"].is_null())
        .expect("a non-terminal child run");
    let settled_id = settled_run["run_id"].as_str().unwrap().to_owned();
    let live_id = live_run["run_id"].as_str().unwrap().to_owned();
    assert_ne!(settled_id, live_id);

    // Hibernate at the safe point (retry on unsafe pause).
    let hibernated = loop {
        match host_a.call(
            "agent.orchestration.durable.hibernate",
            json!({"session_id": outer, "instance_id": collab}),
        ) {
            Ok(value) => break value,
            Err(error) if error.contains("unsafe_pause_point") => {
                advance_once(&mut host_a, &outer, &collab);
            }
            Err(error) => panic!("hibernate failed: {error}"),
        }
    };
    assert_eq!(hibernated["hibernated"], true);

    // === Supervisor: real process exit + reaped Child::wait receipts. ===
    let receipt_run_ids = supervise_exit_and_mint_receipts(&mut host_a, &outer, &collab);

    // === Process B: fresh OS process restores and completes the SAME chain. ===
    let mut host_b = Host::spawn();
    register_team(&mut host_b, &outer, unique);
    let restored = host_b.ok(
        "agent.orchestration.durable.restore",
        json!({"session_id": outer, "instance_id": collab}),
    );
    assert_eq!(restored["restore"]["restored"], true, "{restored}");
    assert_eq!(restored["restore"]["owner_generation"], 2);
    // The settled run is restored read-only; the live one is taken over.
    let read_only = restored["restore"]["terminal_children_restored_read_only"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        read_only.iter().any(|v| v.as_str() == Some(settled_id.as_str())),
        "settled run {settled_id} restored read-only: {read_only:?}"
    );
    let taken = restored["restore"]["nonterminal_children_taken_over"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        taken.iter().any(|v| v.as_str() == Some(live_id.as_str())),
        "live run {live_id} taken over: {taken:?}"
    );

    let mut final_inst = restored["instance"].clone();
    for _ in 0..40 {
        if final_inst["phase"] == "succeeded" {
            break;
        }
        let step = host_b.ok(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab, "max_actions": 1}),
        );
        final_inst = step["instance"].clone();
    }
    assert_eq!(final_inst["phase"], "succeeded", "{final_inst}");

    // Exactly the four declared child runs, each run id unique (no duplicates).
    let final_history = final_inst["history"].as_array().unwrap();
    assert_eq!(final_history.len(), 4, "four forensic child runs, no extra runs");
    let run_ids: Vec<&str> = final_history
        .iter()
        .map(|h| h["run_id"].as_str().unwrap())
        .collect();
    let unique_ids: std::collections::BTreeSet<&str> = run_ids.iter().copied().collect();
    assert_eq!(unique_ids.len(), run_ids.len(), "no duplicated child run ids");
    // The originally settled run keeps its identity across the process boundary.
    assert!(
        run_ids.iter().any(|id| *id == settled_id),
        "settled run {settled_id} survives restore"
    );

    // Final envelope fact derives from the real chain and seals COMPLETE evidence.
    let env_answer = final_inst["results"]["s-env"].as_str().expect("envelope result");
    let payload_start = env_answer.find("json:").expect("json marker") + 5;
    let envelope: Value = serde_json::from_str(&env_answer[payload_start..]).expect("envelope json");
    assert_eq!(envelope["schema"], "agentflow.evidence-envelope-v1");
    assert_eq!(envelope["completeness"], "COMPLETE");
    assert_eq!(envelope["evidence_id"], "dfir-exact");
    // The exact filter kept only the two 4625 events (46250 excluded by typed equality).
    assert_eq!(envelope["returned_count"], 2);

    // Read-only replay of the originally settled run performs zero business calls.
    let run_root = formal_host_run_root_path().unwrap();
    let world = af_composition::CompileWorld::load().expect("compile world");
    let view = DurableRunStore::open_view_from_store(&run_root, &settled_id)
        .expect("open settled run view");
    let history = view.history_r31().expect("r31 history");
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let grant = af_composition::durable_run::issue_historical_access_grant_with_host(
        &authority,
        &settled_id,
        &history.access,
        &view.binding_digest_hex(),
    );
    let replay = af_composition::durable_replay::replay_store_read_only(
        &world,
        &run_root,
        &settled_id,
        None,
        None,
        Some(&grant),
    )
    .expect("read-only replay");
    assert!(replay.turns_replayed > 0, "replay verifies committed turns");
    assert_eq!(replay.handler_calls, 0, "replay must make zero business calls");

    // Persist structured cross-process closure evidence for the delivery.
    let evidence = json!({
        "test": "dfir_cross_process_durable_chain_restores_and_completes",
        "outer_session": outer,
        "collaboration": collab,
        "distinct_agents": 4,
        "child_run_cap": 8,
        "midflight": {
            "settled_run": settled_id,
            "nonterminal_run": live_id
        },
        "supervised_exit": {
            "mechanism": "R32HostAuthority.reap_child -> Child::wait zero exit",
            "collab_exit_receipt_minted": true,
            "child_run_receipt_ids": receipt_run_ids
        },
        "restore": {
            "owner_generation": restored["restore"]["owner_generation"],
            "terminal_children_read_only": read_only,
            "nonterminal_taken_over": taken
        },
        "completion": {
            "phase": final_inst["phase"],
            "child_runs": run_ids,
            "unique_run_ids": unique_ids.len(),
            "envelope_completeness": envelope["completeness"],
            "envelope_returned_count": envelope["returned_count"]
        },
        "replay": {
            "turns_replayed": replay.turns_replayed,
            "handler_calls": replay.handler_calls
        }
    });
    let evidence_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.dfir-01a/evidence/durable-cross-process.json");
    if let Some(parent) = evidence_path.parent() {
        std::fs::create_dir_all(parent).expect("evidence dir");
    }
    std::fs::write(
        &evidence_path,
        serde_json::to_string_pretty(&evidence).unwrap(),
    )
    .expect("write cross-process evidence");

    host_b.shutdown();
}
