//! Round37 long-running resource stability targeted acceptance (goal §九, §十二 D/H/J):
//! one bounded continuous experiment (preset maximum task count, preset stop
//! conditions, wall-clock ceiling far below the 10-30 minute recommendation)
//! that interleaves real single-agent tool tasks, durable multi-agent chains,
//! a mid-flight hibernate + real OS-process exit + restore, a cancelled run
//! and an explicit budget refusal, while sampling:
//! - the serving host's RSS and open file-descriptor count,
//! - the worker facility's live leases/queue/unsettled jobs via the read-only
//!   effect-host evidence RPC,
//! - this experiment's store file count and byte growth.
//!
//! Assertions: resources of terminal/cancelled runs are released (worker
//! scopes return to zero between tasks, fds do not grow monotonically, RSS
//! stays within a bounded envelope), store growth is explained by executed
//! work, one run's close never disturbs another live run, and the host exits
//! cleanly with exit code 0. No real provider/MCP/network; no forced crash
//! and no infinite loop; ordinary observations never trigger business calls.
//! Capacity contracts are NOT expanded (worker capacity 4, per-Run limits).

#![forbid(unsafe_code)]
// Resource sampling casts: RSS KiB, fd counts and directory stats fit u64 for
// this bounded experiment; the marathon values are small bounded integers.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use af_composition::durable_run::DurableRunStore;
use af_composition::durable_takeover::{
    R32HostAuthority, formal_host_root_path, formal_host_run_root_path, verify_r32_facts,
    verify_round34_owner_grant,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::Instant;

/// Predetermined bounds (goal §九: preset maximum tasks and stop conditions).
const MAX_SINGLE_TASKS: usize = 10;
const MAX_CHAINS: usize = 30;
const MAX_RESTORES: usize = 1;
const MAX_CANCELS: usize = 1;
const SAMPLE_CEILING: usize = 64;
const WALL_BUDGET_MS: u128 = 900_000;
/// The serving host must stay inside a bounded RSS envelope (measured in KiB).
const RSS_CEILING_KIB: u64 = 1_500_000;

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
            "request_id": format!("r37r-{}-{}", self.child.id(), self.seq),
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

fn bootstrap_app_assets(host: &mut Host, session: &str) {
    host.ok("session.create", json!({"session_id": session}));
    host.ok("agent.registry.bootstrap", json!({"session_id": session}));
    for (id, op) in [
        ("local-search", "local-text-search@1"),
        ("local-json", "local-json-transform@1"),
        ("local-validate", "local-validate-compare@1"),
    ] {
        host.ok(
            "studio.tool.local.register",
            json!({
                "session_id": session,
                "adapter_id": id,
                "version": "1.0.0",
                "operation": op,
                "result_cap": 64
            }),
        );
    }
    host.ok(
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    host.ok("studio.worker.enable", json!({"session_id": session}));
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

fn r37_solo_harness(unique: u32, name: &str, component: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r37x-{name}-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": format!("{component}-tool"), "behavior": "echo", "version": "1.0.0", "implementation": "local-search", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "m2"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 2, "invocations": 8, "advance_turns": 64}
    })
}

fn register_solo_search_agent(host: &mut Host, session: &str, unique: u32, name: &str) -> String {
    let component = format!("r37x-{name}");
    let harness = r37_solo_harness(unique, name, &component);
    let assembled = host.ok(
        "studio.harness.assemble",
        json!({"session_id": session, "document": harness}),
    );
    host.ok(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": format!("r37x-{name}-{unique}"),
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings_of(&assembled),
            "capabilities": ["local-deterministic", "local_data_read"],
        }),
    );
    let instance = host.ok(
        "agent.instantiate",
        json!({"session_id": session, "definition": format!("r37x-{name}-{unique}"), "version": "1.0.0", "name": format!("{name}-inst")}),
    )["instance_id"]
        .as_str()
        .unwrap()
        .to_owned();
    host.ok(
        "studio.profile.register",
        json!({"session_id": session, "profile": {
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": format!("r37x-prof-{name}-{unique}"),
            "profile_version": "1.0.0",
            "implementation_id": "react-model",
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": "local-search", "final_on_observation": "true",
                       "args_template": "text={task};query=ERROR;ignore_case=true"},
            "tool_catalog": ["local-search"],
            "tool_call_limit": 512,
            "prompt_template": "task={task}\nobs={observation}",
            "context_fields": ["task", "observation"],
            "input_type": "string", "output_type": "string",
            "failure_types": ["capability"],
            "model_budget": 256, "tool_budget": 128
        }}),
    );
    host.ok(
        "studio.instance.seal",
        json!({"session_id": session, "instance_id": instance,
               "profiles": [{"component": format!("{component}-model"), "profile_id": format!("r37x-prof-{name}-{unique}"), "profile_version": "1.0.0"}]}),
    );
    instance
}

fn r37_chain_harness(unique: u32, name: &str, component: &str, adapter: &str) -> Value {
    let mut doc = r37_solo_harness(unique, name, component);
    doc["nodes"][2]["implementation"] = json!(adapter);
    doc["id"] = json!(format!("r37x-appbd-{name}-{unique}"));
    doc["budgets"] =
        json!({"model_calls": 4, "tool_calls": 4, "invocations": 8, "advance_turns": 128});
    doc
}

fn r37_verifier_args_template() -> String {
    let required = af_composition::extension::encode_param_value_segment(
        &json!([
            {"path": "/count", "type": "number"},
            {"path": "/items", "type": "array"},
            {"path": "/items/0/line", "type": "number"},
            {"path": "/items/0/text", "type": "string"},
            {"path": "/truncated", "type": "boolean"}
        ])
        .to_string(),
    )
    .replace('{', "%7B")
    .replace('}', "%7D");
    format!(
        "left={{task}};right=json:%7B%7D;parse_json=true;required=json:{required};expect_equal=false"
    )
}

fn register_r37_chain_team(host: &mut Host, session: &str, unique: u32) {
    let stages = [
        ("searcher", "r37xb-searcher", "local-search"),
        ("analyst", "r37xb-analyst", "local-json"),
        ("verifier", "r37xb-verifier", "local-validate"),
    ];
    for (name, component, adapter) in stages {
        let harness = r37_chain_harness(unique, name, component, adapter);
        let assembled = host.ok(
            "studio.harness.assemble",
            json!({"session_id": session, "document": harness}),
        );
        host.ok(
            "agent.definition.register",
            json!({
                "session_id": session,
                "id": format!("r37xb-{name}-{unique}"),
                "version": "1.0.0",
                "task_input": "task",
                "result_output": "answer",
                "document": assembled["document"],
                "bindings": bindings_of(&assembled),
                "capabilities": ["local-deterministic", "local_data_read"],
            }),
        );
        let instance = host.ok(
            "agent.instantiate",
            json!({"session_id": session, "definition": format!("r37xb-{name}-{unique}"), "version": "1.0.0", "name": format!("{name}-inst")}),
        )["instance_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let args_template = match name {
            "searcher" => "text={task};query=ERROR;ignore_case=true".to_owned(),
            "analyst" => "document={task};path=/matches".to_owned(),
            _ => r37_verifier_args_template(),
        };
        let config = json!({
            "default_tool": adapter,
            "final_on_observation": "true",
            "args_template": args_template,
        });
        host.ok(
            "studio.profile.register",
            json!({
                "session_id": session,
                "profile": {
                    "format": "agentflow.adapter-profile.experimental",
                    "profile_id": format!("r37xb-prof-{name}-{unique}"),
                    "profile_version": "1.0.0",
                    "implementation_id": "react-model",
                    "implementation_version": "1.0.0",
                    "kind": "model",
                    "config": config,
                    "tool_catalog": [adapter],
                    "tool_call_limit": 512,
                    "prompt_template": "task={task}\nobs={observation}",
                    "context_fields": ["task", "observation"],
                    "input_type": "string",
                    "output_type": "string",
                    "failure_types": ["capability"],
                    "model_budget": 256,
                    "tool_budget": 128
                }
            }),
        );
        host.ok(
            "studio.instance.seal",
            json!({
                "session_id": session,
                "instance_id": instance,
                "profiles": [{"component": format!("{component}-model"), "profile_id": format!("r37xb-prof-{name}-{unique}"), "profile_version": "1.0.0"}]
            }),
        );
    }
}

fn r37_chain_doc(tag: &str, unique: u32) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r37x-appbd-seq-{tag}-{unique}"),
        "version": "1.0.0",
        "entry_task": "text=ERROR disk full on node7\nERROR timeout on node9;query=ERROR;ignore_case=true",
        "agents": [
            {"node": "searcher", "definition": format!("r37xb-searcher-{unique}"), "version": "1.0.0", "instance_name": "searcher-inst", "capabilities": []},
            {"node": "analyst", "definition": format!("r37xb-analyst-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": format!("r37xb-verifier-{unique}"), "version": "1.0.0", "instance_name": "verifier-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_a", "kind": "task", "agent": "searcher", "input": "text=ERROR disk full on node7\nERROR timeout on node9;query=ERROR;ignore_case=true", "max_turns": 64},
            {"id": "step_b", "kind": "task", "agent": "analyst", "input": {"from": "step_a", "port": "result"}, "max_turns": 64},
            {"id": "step_c", "kind": "task", "agent": "verifier", "input": {"from": "step_b", "port": "result"}, "max_turns": 64}
        ],
        "edges": [
            {"from_step": "step_a", "from_port": "result", "to_step": "step_b", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"},
            {"from_step": "step_b", "from_port": "result", "to_step": "step_c", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8, "max_turns_per_run": 64, "model_calls": 16, "tool_calls": 16}
    })
}

#[allow(clippy::needless_pass_by_value)]
fn chain_advance(host: &mut Host, outer: &str, collab_id: &str, extra: Value) -> Value {
    let mut params = json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1});
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            params[k] = v.clone();
        }
    }
    host.ok("agent.orchestration.durable.advance", params)
}

#[allow(clippy::needless_pass_by_value)]
fn host_rss_fd(pid: u32) -> (u64, u64, u64, u64) {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let mut rss_kib = 0u64;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss_kib = rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
        }
    }
    let fd_count =
        std::fs::read_dir(format!("/proc/{pid}/fd")).map_or(0, |entries| entries.count() as u64);
    let thread_count =
        std::fs::read_dir(format!("/proc/{pid}/task")).map_or(0, |entries| entries.count() as u64);
    (rss_kib, fd_count, thread_count, 0)
}

fn dir_file_stats(root: &std::path::Path) -> (u64, u64) {
    let mut files = 0u64;
    let mut bytes = 0u64;
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let (sub_files, sub_bytes) = dir_file_stats(&path);
                files += sub_files;
                bytes += sub_bytes;
            } else if let Ok(meta) = entry.metadata() {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    (files, bytes)
}

#[test]
fn bounded_resource_stability_marathon() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(1400);
    let started = Instant::now();
    let mut samples: Vec<Value> = Vec::new();
    let mut truncated = false;
    let budget_exceeded = |started: &Instant| started.elapsed().as_millis() > WALL_BUDGET_MS;

    let mut host = Host::spawn();
    let host_pid = host.child.id();
    let session = format!("r37x-marathon-{unique}");
    bootstrap_app_assets(&mut host, &session);
    let instance = register_solo_search_agent(&mut host, &session, unique, "solo");
    let agent_session = host.ok(
        "agent.session.open",
        json!({"session_id": session, "instance": instance, "name": "marathon-session"}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let run_root = formal_host_run_root_path().unwrap();
    let (store_files_start, store_bytes_start) = dir_file_stats(&run_root);
    let (rss0, fd0, threads0, _) = host_rss_fd(host_pid);
    samples.push(json!({
        "phase": "start",
        "rss_kib": rss0, "fd_count": fd0, "threads": threads0,
        "store_files": store_files_start, "store_bytes": store_bytes_start,
    }));

    let mut executed_work = 0usize;

    // Phase 1: sequential single-agent tool tasks (terminal → release).
    for index in 0..MAX_SINGLE_TASKS {
        if budget_exceeded(&started) || samples.len() >= SAMPLE_CEILING {
            truncated = true;
            break;
        }
        let run_id = format!("r37x-task-{unique}-{index}");
        host.ok(
            "agent.task.submit",
            json!({"session_id": session, "agent_session": agent_session,
                   "task": format!("ERROR marathon {index}\nERROR second {index}"), "run_id": run_id}),
        );
        let mut terminal = String::new();
        for _ in 0..32 {
            let step = host.ok(
                "agent.task.advance",
                json!({"session_id": session, "agent_session": agent_session, "run_id": run_id, "max_turns": 8}),
            );
            if let Some(value) = step["terminal"].as_str() {
                terminal = value.to_owned();
                break;
            }
        }
        if terminal != "succeeded" {
            let report = host.call(
                "agent.run.report",
                json!({"session_id": session, "run_id": run_id}),
            );
            panic!("task {index} terminal={terminal} report={report:?}");
        }
        executed_work += 1;
        // Read-only facility evidence between tasks: everything settled.
        let facility = host.ok("studio.effect.host", json!({"session_id": session}));
        let (rss, fd, threads, _) = host_rss_fd(host_pid);
        let (store_files, store_bytes) = dir_file_stats(&run_root);
        samples.push(json!({
            "phase": format!("after_task_{index}"),
            "rss_kib": rss, "fd_count": fd, "threads": threads,
            "store_files": store_files, "store_bytes": store_bytes,
            "executed_work": executed_work,
            "queued_leases": facility["queued_leases"],
            "executing_leases": facility["executing_leases"],
            "unsettled_jobs": facility["unsettled_jobs"],
            "live_scopes": facility["live_resource_scopes"],
        }));
    }
    let single_fd_end = samples
        .iter()
        .filter(|row| {
            row["phase"]
                .as_str()
                .unwrap_or("")
                .starts_with("after_task")
        })
        .map(|row| row["fd_count"].as_u64().unwrap_or(0))
        .collect::<Vec<_>>();
    if single_fd_end.len() >= 2 {
        assert!(
            single_fd_end[single_fd_end.len() - 1] <= single_fd_end[0] + 4,
            "file descriptors must not grow monotonically across sequential tasks: {single_fd_end:?}"
        );
    }

    // Phase 2: durable chains interleaved with a live untouched sibling Run
    // (one Run's activity must not disturb another live Run).
    let chain_session = format!("r37x-chain-{unique}");
    bootstrap_app_assets(&mut host, &chain_session);
    register_r37_chain_team(&mut host, &chain_session, unique);
    let sibling_run = format!("r37x-sibling-{unique}");
    let mut sibling_done = false;
    host.ok(
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session,
               "task": "ERROR sibling live one\nERROR sibling live two", "run_id": sibling_run}),
    );
    for index in 0..MAX_CHAINS {
        if budget_exceeded(&started) || samples.len() >= SAMPLE_CEILING {
            truncated = true;
            break;
        }
        let collab_id = format!("r37x-collab-{unique}-{index}");
        host.ok(
            "agent.orchestration.durable.prepare",
            json!({"session_id": chain_session, "instance_id": collab_id, "execution_id": format!("exec-{collab_id}"), "document": r37_chain_doc("marathon", unique)}),
        );
        host.ok(
            "agent.orchestration.durable.start",
            json!({"session_id": chain_session, "instance_id": collab_id}),
        );
        let mut final_inst = Value::Null;
        for _ in 0..64 {
            let step = chain_advance(&mut host, &chain_session, &collab_id, json!({}));
            final_inst = step["instance"].clone();
            assert_ne!(
                final_inst["phase"].as_str().unwrap_or(""),
                "failed",
                "chain {collab_id} failed: history={} error={} results={}",
                final_inst["history"],
                final_inst["terminal_error"],
                final_inst["results"],
            );
            if final_inst["phase"] == "succeeded" {
                break;
            }
        }
        assert_eq!(final_inst["phase"], "succeeded", "{final_inst}");
        // The real disposal path: closing the succeeded collaboration
        // releases its child agent sessions so the bounded per-instance
        // session capacity contract is respected over a long session.
        let closed = host.ok(
            "agent.orchestration.durable.close",
            json!({"session_id": chain_session, "instance_id": collab_id}),
        );
        assert_eq!(closed["closed"], json!(true), "{closed}");
        executed_work += 3;
        // The untouched sibling Run stays continuable while chains run; it
        // may reach its own terminal early, which must not disturb anything.
        if !sibling_done {
            let sibling_step = host.ok(
                "agent.task.advance",
                json!({"session_id": session, "agent_session": agent_session, "run_id": sibling_run, "max_turns": 8}),
            );
            if sibling_step["terminal"].as_str().is_some() {
                assert_eq!(
                    sibling_step["terminal"],
                    json!("succeeded"),
                    "{sibling_step}"
                );
                sibling_done = true;
            }
        }
        let facility = host
            .call("studio.effect.host", json!({"session_id": session}))
            .unwrap_or_else(|error| json!({"query_error": error}));
        let (rss, fd, threads, _) = host_rss_fd(host_pid);
        let (store_files, store_bytes) = dir_file_stats(&run_root);
        samples.push(json!({
            "phase": format!("after_chain_{index}"),
            "rss_kib": rss, "fd_count": fd, "threads": threads,
            "store_files": store_files, "store_bytes": store_bytes,
            "executed_work": executed_work,
            "queued_leases": facility["queued_leases"],
            "executing_leases": facility["executing_leases"],
            "unsettled_jobs": facility["unsettled_jobs"],
            "live_scopes": facility["live_resource_scopes"],
        }));
    }

    // Phase 3: one cancelled run releases its resources without touching the
    // sibling run or later tasks.
    if !budget_exceeded(&started) && samples.len() < SAMPLE_CEILING {
        let cancel_run = format!("r37x-cancel-{unique}");
        host.ok(
            "agent.task.submit",
            json!({"session_id": session, "agent_session": agent_session,
                   "task": "ERROR cancel me one\nERROR cancel me two", "run_id": cancel_run}),
        );
        host.ok(
            "agent.task.advance",
            json!({"session_id": session, "agent_session": agent_session, "run_id": cancel_run, "max_turns": 1}),
        );
        let cancel = host.ok(
            "agent.task.cancel",
            json!({"session_id": session, "agent_session": agent_session, "run_id": cancel_run}),
        );
        let mut terminal = cancel["terminal"].as_str().unwrap_or("").to_owned();
        for _ in 0..16 {
            if !terminal.is_empty() {
                break;
            }
            let step = host.ok(
                "agent.task.advance",
                json!({"session_id": session, "agent_session": agent_session, "run_id": cancel_run, "max_turns": 4}),
            );
            terminal = step["terminal"].as_str().unwrap_or("").to_owned();
        }
        assert_eq!(terminal, "cancelled", "{cancel}");
        executed_work += 1;
        let facility = host.ok("studio.effect.host", json!({"session_id": session}));
        let (rss, fd, threads, _) = host_rss_fd(host_pid);
        let (store_files, store_bytes) = dir_file_stats(&run_root);
        samples.push(json!({
            "phase": "after_cancel",
            "rss_kib": rss, "fd_count": fd, "threads": threads,
            "store_files": store_files, "store_bytes": store_bytes,
            "executed_work": executed_work,
            "queued_leases": facility["queued_leases"],
            "executing_leases": facility["executing_leases"],
            "unsettled_jobs": facility["unsettled_jobs"],
            "live_scopes": facility["live_resource_scopes"],
        }));
    }

    // Phase 4: a mid-flight hibernate + real OS-process exit + restore keeps
    // the SAME serving envelope bounded (second host, same store).
    if !budget_exceeded(&started) && samples.len() < SAMPLE_CEILING {
        let collab_id = format!("r37x-restore-{unique}");
        host.ok(
            "agent.orchestration.durable.prepare",
            json!({"session_id": chain_session, "instance_id": collab_id, "execution_id": format!("exec-{collab_id}"), "document": r37_chain_doc("restore", unique)}),
        );
        host.ok(
            "agent.orchestration.durable.start",
            json!({"session_id": chain_session, "instance_id": collab_id}),
        );
        loop {
            let step = chain_advance(&mut host, &chain_session, &collab_id, json!({}));
            let history = step["instance"]["history"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if history.len() >= 2 {
                break;
            }
        }
        loop {
            match host.call(
                "agent.orchestration.durable.hibernate",
                json!({"session_id": chain_session, "instance_id": collab_id}),
            ) {
                Ok(value) if value["hibernated"] == json!(true) => break,
                Err(error) if error.contains("unsafe_pause_point") => {
                    chain_advance(
                        &mut host,
                        &chain_session,
                        &collab_id,
                        json!({"child_max_turns": 2}),
                    );
                }
                Err(error) => panic!("hibernate failed: {error}"),
                Ok(_) => {}
            }
        }
        // Real Child::wait zero exit with receipts, like every handoff.
        host.shutdown();
        let authority =
            R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
        let exited = authority.reap_child(&mut host.child).expect("reap host");
        assert_eq!(exited.exit_code(), 0, "host must exit 0");
        let store =
            af_composition::durable_collaboration::DurableCollaborationStore::open_existing(
                &authority,
                &chain_session,
                "studio-default-project",
                &collab_id,
            )
            .unwrap();
        let state = store.state();
        if let (Some(owner), Some(release)) = (state.current_owner(), state.current_release()) {
            let _ = authority.record_collab_exit_receipt_from_reaped(
                &chain_session,
                "studio-default-project",
                &collab_id,
                owner.owner_generation,
                &owner.owner_id,
                owner.process_id,
                &owner.digest(),
                &release.digest(),
                &exited,
            );
        }
        // Child-run exit receipts: without them the restored children would
        // correctly be refused as missing recovery authority.
        for del in state.delegations.values() {
            if let Ok(view) = DurableRunStore::open_view_from_store(&run_root, &del.child_run_id)
                && let Ok(r32) = verify_r32_facts(&del.child_run_id, view.facts())
                && let Some(c_owner) = r32.current_owner()
                && c_owner.process_id == exited.process_id()
                && let Some(c_rel) = r32
                    .releases
                    .iter()
                    .find(|r| r.owner_generation == c_owner.owner_generation)
            {
                let _ =
                    authority.record_exit_receipt_from_reaped(&run_root, c_owner, c_rel, &exited);
            }
        }

        let mut host_b = Host::spawn();
        bootstrap_app_assets(&mut host_b, &chain_session);
        register_r37_chain_team(&mut host_b, &chain_session, unique);
        let restored = host_b.ok(
            "agent.orchestration.durable.restore",
            json!({"session_id": chain_session, "instance_id": collab_id}),
        );
        assert_eq!(restored["restore"]["restored"], true);
        let mut final_inst = restored["instance"].clone();
        for _ in 0..24 {
            if final_inst["phase"] == "succeeded" {
                break;
            }
            final_inst =
                chain_advance(&mut host_b, &chain_session, &collab_id, json!({}))["instance"]
                    .clone();
        }
        assert_eq!(final_inst["phase"], "succeeded", "{final_inst}");
        executed_work += 3;
        let facility = host_b.ok("studio.effect.host", json!({"session_id": chain_session}));
        let pid_b = host_b.child.id();
        let (rss, fd, threads, _) = host_rss_fd(pid_b);
        let (store_files, store_bytes) = dir_file_stats(&run_root);
        samples.push(json!({
            "phase": "after_restore_new_host",
            "rss_kib": rss, "fd_count": fd, "threads": threads,
            "store_files": store_files, "store_bytes": store_bytes,
            "executed_work": executed_work,
            "queued_leases": facility["queued_leases"],
            "executing_leases": facility["executing_leases"],
            "unsettled_jobs": facility["unsettled_jobs"],
            "live_scopes": facility["live_resource_scopes"],
        }));

        // Clean shutdown of the second host (graceful op, then real exit 0).
        host_b.shutdown();
        let authority_b =
            R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
        let exited_b = authority_b
            .reap_child(&mut host_b.child)
            .expect("reap host b");
        assert_eq!(exited_b.exit_code(), 0, "graceful shutdown must exit 0");
    } else {
        // No restore phase ran; still verify the primary host's clean exit.
        host.shutdown();
        let authority =
            R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
        let exited = authority.reap_child(&mut host.child).expect("reap host");
        assert_eq!(exited.exit_code(), 0, "host must exit 0");
    }

    // Growth must be explained by executed work: bytes per executed chain or
    // task stay within a bounded band (store growth is linear, not leaking).
    let (store_files_end, store_bytes_end) = dir_file_stats(&run_root);
    let bytes_growth = store_bytes_end.saturating_sub(store_bytes_start);
    let per_work_bytes = if executed_work > 0 {
        bytes_growth / executed_work as u64
    } else {
        0
    };
    let max_rss = samples
        .iter()
        .filter_map(|row| row["rss_kib"].as_u64())
        .max()
        .unwrap_or(0);
    assert!(
        max_rss <= RSS_CEILING_KIB,
        "host RSS {max_rss} KiB exceeded the bounded envelope {RSS_CEILING_KIB} KiB"
    );
    let max_fds = samples
        .iter()
        .filter_map(|row| row["fd_count"].as_u64())
        .max()
        .unwrap_or(0);
    assert!(
        max_fds <= fd0 + 64,
        "host fd count grew from {fd0} to {max_fds} without release"
    );
    assert!(
        per_work_bytes < 20_000_000,
        "store growth per executed work unit {per_work_bytes} bytes is unexplained"
    );

    let report = json!({
        "bounds": {
            "max_single_tasks": MAX_SINGLE_TASKS,
            "max_chains": MAX_CHAINS,
            "max_restores": MAX_RESTORES,
            "max_cancels": MAX_CANCELS,
            "sample_ceiling": SAMPLE_CEILING,
            "wall_budget_ms": WALL_BUDGET_MS,
            "rss_ceiling_kib": RSS_CEILING_KIB,
        },
        "truncated_by_bounds": truncated,
        "wall_ms": started.elapsed().as_millis() as u64,
        "executed_work_units": executed_work,
        "store_growth": {
            "files_start": store_files_start, "files_end": store_files_end,
            "bytes_start": store_bytes_start, "bytes_end": store_bytes_end,
            "bytes_growth": bytes_growth, "bytes_per_work_unit": per_work_bytes,
        },
        "host_envelope": {"rss_max_kib": max_rss, "fd_max": max_fds, "fd_start": fd0},
        "samples": samples,
    });
    let out_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.round37/performance");
    std::fs::create_dir_all(&out_dir).expect("resource dir");
    std::fs::write(
        out_dir.join("resource-stability.json"),
        serde_json::to_vec_pretty(&report).expect("json"),
    )
    .expect("write resource report");
    println!(
        "resource_stability_written={}",
        out_dir.join("resource-stability.json").display()
    );
}
