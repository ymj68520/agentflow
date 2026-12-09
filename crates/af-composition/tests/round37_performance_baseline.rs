//! Round37 limited performance baseline targeted acceptance (goal §五, §六):
//! measurement only — no optimization, no semantics change, no second fact
//! system. All timing uses the process-local monotonic clock around real
//! RPC boundaries; no timing value enters any frozen journal fact, reducer
//! decision or semantic output. Sample counts and the wall-clock budget are
//! fixed before the first sample; the run truncates (and says so) instead of
//! exceeding the budget, so no unbounded "performance" regression runs here.
//!
//! Measured classes (goal §六): cold start + project open, single-agent real
//! tool task, multi-agent full data chain, durable mid-flight restore, long
//! session continuous Followup, full replay + checkpoint+tail, read-only
//! status queries of executed tasks. Build time and host startup are kept in
//! separate classes and never mixed into task latency.

#![forbid(unsafe_code)]
// Measurement-harness casts: elapsed millisecond samples fit u64 for this
// bounded baseline, and the percentile index is clamped to the sample range.
#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]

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

/// Predetermined measurement plan (goal §六: 5-20 bounded samples per class,
/// never mechanically increased).
const COLD_OPEN_SAMPLES: usize = 4;
const SINGLE_TASK_SAMPLES: usize = 6;
const CHAIN_SAMPLES: usize = 4;
const RESTORE_SAMPLES: usize = 3;
const FOLLOWUP_SAMPLES: usize = 5;
const READ_QUERY_SAMPLES: usize = 10;
const REPLAY_SAMPLE_CEILING: usize = 8;
const WALL_BUDGET_MS: u128 = 480_000;

const APP_B_BUNDLE: &str = include_str!("../editor/app-b-team.project.json");

/// In-process SessionManager host for project authoring operations, which
/// require a configured project root (the stdio runtime starts without one).
struct ProjectHost {
    manager: af_composition::SessionManager,
    sequence: u64,
    session: String,
}

impl ProjectHost {
    fn load(root: &std::path::Path, unique: u32, index: usize) -> (Self, u64) {
        let start = Instant::now();
        let mut manager = af_composition::SessionManager::load().expect("SessionManager");
        #[allow(clippy::cast_possible_truncation)]
        let load_ms = start.elapsed().as_millis() as u64;
        manager.set_project_root(root).expect("project root");
        (
            Self {
                manager,
                sequence: 0,
                session: format!("r37p-inproc-{unique}-{index}"),
            },
            load_ms,
        )
    }

    /// One timed dispatch through the in-process SessionManager. Every call
    /// carries the host session id, exactly like the stdio host.
    #[allow(clippy::needless_pass_by_value)]
    fn call_timed(&mut self, op: &str, mut params: Value) -> (Result<Value, String>, u128) {
        self.sequence += 1;
        params
            .as_object_mut()
            .unwrap_or_else(|| panic!("{op} params must be an object"))
            .insert("session_id".to_owned(), Value::String(self.session.clone()));
        let request = json!({
            "request_id": format!("r37p-inproc-{}", self.sequence),
            "op": op,
            "params": params,
        });
        let start = Instant::now();
        let response = self.manager.dispatch(&request);
        let elapsed = start.elapsed().as_millis();
        if response["ok"] == true {
            (Ok(response["data"].clone()), elapsed)
        } else {
            (
                Err(format!(
                    "{op}: {}",
                    response["error"]["code"].as_str().unwrap_or("unknown"),
                )),
                elapsed,
            )
        }
    }
}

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

    /// One timed RPC round trip: the sample is the monotonic wall time of the
    /// write-read cycle (queue + dispatch + processing + transport).
    #[allow(clippy::needless_pass_by_value)]
    fn call_timed(&mut self, op: &str, params: Value) -> (Result<Value, String>, u128) {
        self.seq += 1;
        let req = json!({
            "request_id": format!("r37p-{}-{}", self.child.id(), self.seq),
            "op": op,
            "params": params,
        });
        let start = Instant::now();
        writeln!(self.stdin, "{req}").expect("write req");
        self.stdin.flush().expect("flush req");
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line).expect("read resp");
        let elapsed = start.elapsed().as_millis();
        assert_ne!(read, 0, "host closed before answering {op}");
        let resp: Value = serde_json::from_str(&line).expect("json resp");
        let result = if resp["ok"] == true {
            Ok(resp["data"].clone())
        } else {
            Err(format!(
                "{}: {}",
                resp["error"]["code"].as_str().unwrap_or("unknown"),
                resp["error"]["message"].as_str().unwrap_or("")
            ))
        };
        (result, elapsed)
    }

    fn ok_timed(&mut self, op: &str, params: Value, sink: &mut Vec<u128>) -> Value {
        let (result, elapsed) = self.call_timed(op, params);
        sink.push(elapsed);
        result.unwrap_or_else(|err| panic!("{op} failed: {err}"))
    }

    fn ok(&mut self, op: &str, params: Value) -> Value {
        let (result, _) = self.call_timed(op, params);
        result.unwrap_or_else(|err| panic!("{op} failed: {err}"))
    }

    fn shutdown(&mut self) {
        self.ok("shutdown", json!({}));
    }
}

fn percentile(samples: &[u128], fraction: f64) -> u128 {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    if sorted.is_empty() {
        return 0;
    }
    let scaled = ((sorted.len() as f64 - 1.0) * fraction).round();
    let index = usize::try_from(scaled as i64)
        .unwrap_or(0)
        .min(sorted.len() - 1);
    sorted[index]
}

fn class_summary(samples: &[Value]) -> Value {
    let times: Vec<u128> = samples
        .iter()
        .filter_map(|row| row["ms"].as_u64())
        .map(u128::from)
        .collect();
    json!({
        "sample_count": samples.len(),
        "p50_ms": percentile(&times, 0.50),
        "p95_ms": percentile(&times, 0.95),
        "max_ms": times.iter().copied().max().unwrap_or(0),
        "raw": samples,
    })
}

fn bootstrap_app_assets(host: &mut Host, session: &str, sink: &mut Vec<u128>) {
    host.ok_timed("session.create", json!({"session_id": session}), sink);
    host.ok_timed(
        "agent.registry.bootstrap",
        json!({"session_id": session}),
        sink,
    );
    for (id, op) in [
        ("local-search", "local-text-search@1"),
        ("local-json", "local-json-transform@1"),
        ("local-validate", "local-validate-compare@1"),
    ] {
        host.ok_timed(
            "studio.tool.local.register",
            json!({"session_id": session, "adapter_id": id, "version": "1.0.0", "operation": op, "result_cap": 64}),
            sink,
        );
    }
    host.ok_timed(
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
        sink,
    );
    host.ok_timed("studio.worker.enable", json!({"session_id": session}), sink);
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

/// The standard react search harness; `prefix` feeds the profile args template
/// selection so one builder serves every measurement stage.
fn r37_solo_harness(unique: u32, name: &str, component: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r37p-{name}-{unique}"),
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

/// Registers one solo search agent with a profiled `args_template` and seals
/// the profile; returns the live instance id.
fn register_solo_search_agent(
    host: &mut Host,
    session: &str,
    unique: u32,
    name: &str,
    sink: &mut Vec<u128>,
) -> String {
    let component = format!("r37p-{name}");
    let harness = r37_solo_harness(unique, name, &component);
    let assembled = host.ok_timed(
        "studio.harness.assemble",
        json!({"session_id": session, "document": harness}),
        sink,
    );
    host.ok_timed(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": format!("r37p-{name}-{unique}"),
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings_of(&assembled),
            "capabilities": ["local-deterministic", "local_data_read"],
        }),
        sink,
    );
    let instance = host.ok_timed(
        "agent.instantiate",
        json!({"session_id": session, "definition": format!("r37p-{name}-{unique}"), "version": "1.0.0", "name": format!("{name}-inst")}),
        sink,
    )["instance_id"]
        .as_str()
        .unwrap()
        .to_owned();
    host.ok_timed(
        "studio.profile.register",
        json!({"session_id": session, "profile": {
            "format": "agentflow.adapter-profile.experimental",
            "profile_id": format!("r37p-prof-{name}-{unique}"),
            "profile_version": "1.0.0",
            "implementation_id": "react-model",
            "implementation_version": "1.0.0",
            "kind": "model",
            "config": {"default_tool": "local-search", "final_on_observation": "true",
                       "args_template": "text={task};query=ERROR;ignore_case=true"},
            "tool_catalog": ["local-search"],
            "tool_call_limit": 8,
            "prompt_template": "task={task}\nobs={observation}",
            "context_fields": ["task", "observation"],
            "input_type": "string", "output_type": "string",
            "failure_types": ["capability"],
            "model_budget": 256, "tool_budget": 128
        }}),
        sink,
    );
    host.ok_timed(
        "studio.instance.seal",
        json!({"session_id": session, "instance_id": instance,
               "profiles": [{"component": format!("{component}-model"), "profile_id": format!("r37p-prof-{name}-{unique}"), "profile_version": "1.0.0"}]}),
        sink,
    );
    instance
}

/// Registers the App-C-shaped final-task agent: one deterministic model node
/// that finalizes the task text directly. This is the product's persistent
/// assistant shape for Followup sessions (no tool args, no transcript drag).
fn register_final_task_agent(
    host: &mut Host,
    session: &str,
    unique: u32,
    name: &str,
    sink: &mut Vec<u128>,
) -> String {
    let component = format!("r37p-{name}");
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r37p-{name}-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model_final", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 0, "invocations": 4, "advance_turns": 64}
    });
    let assembled = host.ok_timed(
        "studio.harness.assemble",
        json!({"session_id": session, "document": harness}),
        sink,
    );
    host.ok_timed(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": format!("r37p-{name}-{unique}"),
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings_of(&assembled),
            "capabilities": ["local-deterministic"],
        }),
        sink,
    );
    host.ok_timed(
        "agent.instantiate",
        json!({"session_id": session, "definition": format!("r37p-{name}-{unique}"), "version": "1.0.0", "name": format!("{name}-inst")}),
        sink,
    )["instance_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn r37_chain_harness(unique: u32, name: &str, component: &str, adapter: &str) -> Value {
    let mut doc = r37_solo_harness(unique, name, component);
    doc["nodes"][2]["implementation"] = json!(adapter);
    doc["id"] = json!(format!("r37p-appbd-{name}-{unique}"));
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

fn register_r37_chain_team(host: &mut Host, session: &str, unique: u32, sink: &mut Vec<u128>) {
    bootstrap_app_assets(host, session, sink);
    let stages = [
        ("searcher", "r37pbd-searcher", "local-search"),
        ("analyst", "r37pbd-analyst", "local-json"),
        ("verifier", "r37pbd-verifier", "local-validate"),
    ];
    for (name, component, adapter) in stages {
        let harness = r37_chain_harness(unique, name, component, adapter);
        let assembled = host.ok_timed(
            "studio.harness.assemble",
            json!({"session_id": session, "document": harness}),
            sink,
        );
        host.ok_timed(
            "agent.definition.register",
            json!({
                "session_id": session,
                "id": format!("r37pbd-{name}-{unique}"),
                "version": "1.0.0",
                "task_input": "task",
                "result_output": "answer",
                "document": assembled["document"],
                "bindings": bindings_of(&assembled),
                "capabilities": ["local-deterministic", "local_data_read"],
            }),
            sink,
        );
        let instance = host.ok_timed(
            "agent.instantiate",
            json!({"session_id": session, "definition": format!("r37pbd-{name}-{unique}"), "version": "1.0.0", "name": format!("{name}-inst")}),
            sink,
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
        host.ok_timed(
            "studio.profile.register",
            json!({
                "session_id": session,
                "profile": {
                    "format": "agentflow.adapter-profile.experimental",
                    "profile_id": format!("r37pbd-prof-{name}-{unique}"),
                    "profile_version": "1.0.0",
                    "implementation_id": "react-model",
                    "implementation_version": "1.0.0",
                    "kind": "model",
                    "config": config,
                    "tool_catalog": [adapter],
                    "tool_call_limit": 8,
                    "prompt_template": "task={task}\nobs={observation}",
                    "context_fields": ["task", "observation"],
                    "input_type": "string",
                    "output_type": "string",
                    "failure_types": ["capability"],
                    "model_budget": 256,
                    "tool_budget": 128
                }
            }),
            sink,
        );
        host.ok_timed(
            "studio.instance.seal",
            json!({
                "session_id": session,
                "instance_id": instance,
                "profiles": [{"component": format!("{component}-model"), "profile_id": format!("r37pbd-prof-{name}-{unique}"), "profile_version": "1.0.0"}]
            }),
            sink,
        );
    }
}

fn r37_chain_doc(tag: &str, unique: u32) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r37p-appbd-seq-{tag}-{unique}"),
        "version": "1.0.0",
        "entry_task": "text=ERROR disk full on node7\nERROR timeout on node9;query=ERROR;ignore_case=true",
        "agents": [
            {"node": "searcher", "definition": format!("r37pbd-searcher-{unique}"), "version": "1.0.0", "instance_name": "searcher-inst", "capabilities": []},
            {"node": "analyst", "definition": format!("r37pbd-analyst-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": format!("r37pbd-verifier-{unique}"), "version": "1.0.0", "instance_name": "verifier-inst", "capabilities": []}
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

fn supervise_and_record(host: &mut Host, outer: &str, collab_id: &str) {
    host.shutdown();
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let exited = authority
        .reap_child(&mut host.child)
        .expect("real Child::wait zero exit");
    let store = af_composition::durable_collaboration::DurableCollaborationStore::open_existing(
        &authority,
        outer,
        "studio-default-project",
        collab_id,
    )
    .unwrap();
    let state = store.state();
    if let (Some(owner), Some(release)) = (state.current_owner(), state.current_release()) {
        let _ = authority.record_collab_exit_receipt_from_reaped(
            outer,
            "studio-default-project",
            collab_id,
            owner.owner_generation,
            &owner.owner_id,
            owner.process_id,
            &owner.digest(),
            &release.digest(),
            &exited,
        );
    }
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
            let _ = authority.record_exit_receipt_from_reaped(&run_root, c_owner, c_rel, &exited);
        }
    }
}

fn environment_record() -> Value {
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("model name"))
                .map(|line| line.split(':').nth(1).unwrap_or("").trim().to_owned())
        })
        .unwrap_or_default();
    let mem_total = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                line.starts_with("MemTotal")
                    .then(|| line.split_whitespace().nth(1).unwrap_or("").to_owned())
            })
        })
        .unwrap_or_default();
    json!({
        "clock": "std::time::Instant (monotonic, per-process)",
        "build_profile": "cargo test profile (opt-level 1, limited debug info per workspace policy)",
        "host_cpu": cpu,
        "host_mem_total_kb": mem_total,
        "head": "af141eaa3b3c45cb7aad2b683792efc5c79cc327 + preserved Round21-36 working tree",
        "note": "samples are one Linux host under the approved baseline task cgroup limits; small-sample quantiles are NOT a production SLA",
    })
}

#[test]
fn limited_performance_baseline_samples() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(1300);
    let started = Instant::now();
    let mut cold_open = Vec::new();
    let mut single_task = Vec::new();
    let mut chain = Vec::new();
    let mut restore = Vec::new();
    let mut followup = Vec::new();
    let mut read_query = Vec::new();
    let mut replay = Vec::new();
    let mut advance_rpc: Vec<u64> = Vec::new();
    let mut replay_run_ids: Vec<String> = Vec::new();
    let mut truncated = false;
    let budget_exceeded = |started: &Instant| started.elapsed().as_millis() > WALL_BUDGET_MS;

    // ---- Class 1: cold manager load + full project open (import + restore).
    // The stdio runtime starts without a project root, so the project-open
    // path runs through the same in-process SessionManager the bridge uses. ----
    for index in 0..COLD_OPEN_SAMPLES {
        if budget_exceeded(&started) {
            truncated = true;
            break;
        }
        let sample_start = Instant::now();
        let sandbox = std::env::temp_dir().join(format!("r37p-cold-{unique}-{index}"));
        std::fs::create_dir_all(&sandbox).expect("sandbox");
        let (mut project_host, load_ms) = ProjectHost::load(&sandbox, unique, index);
        let _ = project_host.call_timed("session.create", json!({}));
        let bundle: Value = serde_json::from_str(APP_B_BUNDLE).expect("bundle json");
        let name = bundle["manifest"]["name"].as_str().unwrap().to_owned();
        let imported = project_host
            .call_timed(
                "studio.project.import",
                json!({"name": format!("{name}-source-{index}"), "bundle": bundle}),
            )
            .0
            .expect("import");
        let (exported, export_ms) = project_host.call_timed(
            "studio.project.export",
            json!({"name": format!("{name}-source-{index}"), "inline": true}),
        );
        let exported = exported.expect("export");
        let (_reimport, reimport_ms) = project_host.call_timed(
            "studio.project.import",
            json!({"name": format!("{name}-{index}"), "bundle": exported["bundle"].clone()}),
        );
        let (restored, restore_ms) = project_host.call_timed(
            "studio.project.restore",
            json!({
                "name": format!("{name}-{index}"),
                "provider_transports": [],
                "provider_bindings": [],
                "local_tools": [
                    {"adapter_id": "local-search", "version": "1.0.0", "operation": "local-text-search@1", "result_cap": 128},
                    {"adapter_id": "local-json", "version": "1.0.0", "operation": "local-json-transform@1", "result_cap": 128},
                    {"adapter_id": "local-validate", "version": "1.0.0", "operation": "local-validate-compare@1", "result_cap": 128},
                ],
                "mcp_redeclare": false,
            }),
        );
        let restored = restored.expect("restore");
        let agents = restored["agents"]
            .as_array()
            .expect("restored agents")
            .len();
        assert!(imported["manifest"].is_object());
        let _ = export_ms;
        cold_open.push(json!({
            "ms": sample_start.elapsed().as_millis() as u64,
            "manager_load_ms": load_ms,
            "export_ms": export_ms,
            "reimport_ms": reimport_ms,
            "restore_ms": restore_ms,
            "agents_restored": agents,
        }));
    }

    // ---- Class 2: single-agent real tool task (submit → terminal) ----
    {
        let mut host = Host::spawn();
        let session = format!("r37p-solo-{unique}");
        let mut sink = Vec::new();
        bootstrap_app_assets(&mut host, &session, &mut sink);
        let instance = register_solo_search_agent(&mut host, &session, unique, "solo", &mut sink);
        let agent_session = host.ok_timed(
            "agent.session.open",
            json!({"session_id": session, "instance": instance, "name": "solo-agent-session"}),
            &mut sink,
        )["agent_session_id"]
            .as_str()
            .unwrap()
            .to_owned();
        for index in 0..SINGLE_TASK_SAMPLES {
            if budget_exceeded(&started) {
                truncated = true;
                break;
            }
            let sample_start = Instant::now();
            let run_id = format!("r37p-solo-run-{unique}-{index}");
            // Raw bounded user text; the sealed profile args_template composes
            // the real search parameters, exactly like the product flow.
            let task = format!("ERROR task {index}\nERROR extra {index}");
            host.ok(
                "agent.task.submit",
                json!({"session_id": session, "agent_session": agent_session, "task": task, "run_id": run_id}),
            );
            let mut turns = 0u64;
            let mut advances_ms = Vec::new();
            let mut terminal = String::new();
            for _ in 0..32 {
                let step_start = Instant::now();
                let step = host
                    .call_timed(
                        "agent.task.advance",
                        json!({"session_id": session, "agent_session": agent_session, "run_id": run_id, "max_turns": 8}),
                    )
                    .0
                    .expect("solo advance");
                let ms = step_start.elapsed().as_millis() as u64;
                advances_ms.push(ms);
                advance_rpc.push(ms);
                turns += step["turns_driven"].as_u64().unwrap_or(0);
                if let Some(value) = step["terminal"].as_str() {
                    terminal = value.to_owned();
                    break;
                }
            }
            let (report_value, report_ms) = host.call_timed(
                "agent.run.report",
                json!({"session_id": session, "run_id": run_id}),
            );
            let report = match report_value {
                Ok(value) => value,
                Err(err) => panic!("solo report unavailable: {err}; terminal={terminal}"),
            };
            assert_eq!(
                report["workflow_outcome"], "succeeded",
                "solo task must succeed: terminal={terminal} invocation_rows={} refusals={}",
                report["invocation_rows"], report["budget_refusal_rows"],
            );
            assert_eq!(report["workflow_outcome"], "succeeded");
            single_task.push(json!({
                "ms": sample_start.elapsed().as_millis() as u64,
                "turns": turns,
                "advance_calls": advances_ms.len(),
                "advance_steps_ms": advances_ms,
                "report_rpc_ms": report_ms,
            }));
            read_query.push(json!({"ms": report_ms, "query": "agent.run.report", "index": index}));
            replay_run_ids.push(run_id);
        }
        host.shutdown();
    }

    // ---- Classes 3+4: durable chain and durable mid-flight restore ----
    let chain_session = format!("r37p-chain-{unique}");
    {
        let mut host = Host::spawn();
        let mut sink = Vec::new();
        register_r37_chain_team(&mut host, &chain_session, unique, &mut sink);
        let chain_start_index = replay_run_ids.len();

        for index in 0..CHAIN_SAMPLES {
            if budget_exceeded(&started) {
                truncated = true;
                break;
            }
            let collab_id = format!("r37p-collab-{unique}-{index}");
            let sample_start = Instant::now();
            host.ok(
                "agent.orchestration.durable.prepare",
                json!({"session_id": chain_session, "instance_id": collab_id, "execution_id": format!("exec-{collab_id}"), "document": r37_chain_doc("perf", unique)}),
            );
            host.ok(
                "agent.orchestration.durable.start",
                json!({"session_id": chain_session, "instance_id": collab_id}),
            );
            let mut steps_ms = Vec::new();
            let mut advances = 0u64;
            let mut final_inst = Value::Null;
            for _ in 0..64 {
                let step_start = Instant::now();
                let step = host
                    .call_timed(
                        "agent.orchestration.durable.advance",
                        json!({"session_id": chain_session, "instance_id": collab_id, "max_actions": 1}),
                    )
                    .0
                    .expect("chain advance");
                let ms = step_start.elapsed().as_millis() as u64;
                steps_ms.push(ms);
                advance_rpc.push(ms);
                advances += 1;
                final_inst = step["instance"].clone();
                if final_inst["phase"] == "succeeded" {
                    break;
                }
            }
            assert_eq!(final_inst["phase"], "succeeded", "{final_inst}");
            for row in final_inst["history"].as_array().unwrap() {
                replay_run_ids.push(row["run_id"].as_str().unwrap().to_owned());
            }
            chain.push(json!({
                "ms": sample_start.elapsed().as_millis() as u64,
                "advance_calls": advances,
                "advance_steps_ms": steps_ms,
                "child_runs": final_inst["history"].as_array().map(Vec::len),
            }));
        }

        // Class 4 uses its own host per sample (real OS-process handoff).
        drop(host);
        for index in 0..RESTORE_SAMPLES {
            if budget_exceeded(&started) {
                truncated = true;
                break;
            }
            let collab_id = format!("r37p-restore-{unique}-{index}");
            let sample_start = Instant::now();
            let mut host_a = Host::spawn();
            let mut sink = Vec::new();
            register_r37_chain_team(&mut host_a, &chain_session, unique, &mut sink);
            host_a.ok(
                "agent.orchestration.durable.prepare",
                json!({"session_id": chain_session, "instance_id": collab_id, "execution_id": format!("exec-{collab_id}"), "document": r37_chain_doc("restore", unique)}),
            );
            host_a.ok(
                "agent.orchestration.durable.start",
                json!({"session_id": chain_session, "instance_id": collab_id}),
            );
            // Drive to a mid-flight safe point: step_a terminal, step_b live.
            loop {
                let step = host_a
                    .call_timed(
                        "agent.orchestration.durable.advance",
                        json!({"session_id": chain_session, "instance_id": collab_id, "max_actions": 1}),
                    )
                    .0
                    .expect("restore-prep advance");
                let history = step["instance"]["history"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if history.len() >= 2 {
                    break;
                }
            }
            let hibernate_start = Instant::now();
            loop {
                match host_a.call_timed(
                    "agent.orchestration.durable.hibernate",
                    json!({"session_id": chain_session, "instance_id": collab_id}),
                ) {
                    (Ok(value), ms) if value["hibernated"] == json!(true) => {
                        advance_rpc.push(ms as u64);
                        break;
                    }
                    (Ok(_), ms) => advance_rpc.push(ms as u64),
                    (Err(error), _) if error.contains("unsafe_pause_point") => {
                        let (_, ms) = host_a.call_timed(
                            "agent.orchestration.durable.advance",
                            json!({"session_id": chain_session, "instance_id": collab_id, "max_actions": 1, "child_max_turns": 2}),
                        );
                        advance_rpc.push(ms as u64);
                    }
                    (Err(error), _) => panic!("hibernate failed: {error}"),
                }
            }
            let hibernate_ms = hibernate_start.elapsed().as_millis() as u64;
            supervise_and_record(&mut host_a, &chain_session, &collab_id);
            let mut host_b = Host::spawn();
            register_r37_chain_team(&mut host_b, &chain_session, unique, &mut Vec::new());
            let (restored_value, restore_ms_raw) = host_b.call_timed(
                "agent.orchestration.durable.restore",
                json!({"session_id": chain_session, "instance_id": collab_id}),
            );
            let restore_ms = restore_ms_raw as u64;
            let restored = restored_value.expect("restore");
            assert_eq!(restored["restore"]["restored"], true);
            let complete_start = Instant::now();
            let mut final_inst = restored["instance"].clone();
            for _ in 0..24 {
                if final_inst["phase"] == "succeeded" {
                    break;
                }
                let (step, ms) = host_b.call_timed(
                    "agent.orchestration.durable.advance",
                    json!({"session_id": chain_session, "instance_id": collab_id, "max_actions": 4}),
                );
                advance_rpc.push(ms as u64);
                final_inst = step.expect("restore advance")["instance"].clone();
            }
            assert_eq!(final_inst["phase"], "succeeded", "{final_inst}");
            for row in final_inst["history"].as_array().unwrap() {
                replay_run_ids.push(row["run_id"].as_str().unwrap().to_owned());
            }
            restore.push(json!({
                "ms": sample_start.elapsed().as_millis() as u64,
                "hibernate_ms": hibernate_ms,
                "restore_rpc_ms": restore_ms,
                "complete_after_restore_ms": complete_start.elapsed().as_millis() as u64,
                "child_runs": final_inst["history"].as_array().map(Vec::len),
            }));
            host_b.shutdown();
        }
        let _ = chain_start_index;
    }

    // ---- Class 5: long session continuous Followup ----
    {
        let mut host = Host::spawn();
        let fu_session = format!("r37p-fu-{unique}");
        let mut sink = Vec::new();
        bootstrap_app_assets(&mut host, &fu_session, &mut sink);
        let solo = register_final_task_agent(&mut host, &fu_session, unique, "fusolo", &mut sink);
        let agent_session = host.ok_timed(
            "agent.session.open",
            json!({"session_id": fu_session, "instance": solo, "name": "fu-session"}),
            &mut sink,
        )["agent_session_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut prior = String::new();
        for index in 0..FOLLOWUP_SAMPLES {
            if budget_exceeded(&started) {
                truncated = true;
                break;
            }
            let sample_start = Instant::now();
            let run_id = format!("r37p-fu-{unique}-{index}");
            let (op, task) = if index == 0 {
                (
                    "agent.task.submit",
                    json!({
                        "session_id": fu_session, "agent_session": agent_session,
                        "task": "ERROR disk full on node7\nERROR timeout on node9",
                        "run_id": run_id,
                    }),
                )
            } else {
                (
                    "agent.task.followup",
                    json!({
                        "session_id": fu_session, "agent_session": agent_session,
                        "task": format!("ERROR followup {index}"),
                        "prior_run_id": prior, "run_id": run_id, "transcript_window": 8,
                    }),
                )
            };
            host.ok(op, task);
            let mut turns = 0u64;
            let mut advances_ms = Vec::new();
            let mut terminal = String::new();
            let mut last_advance = Value::Null;
            for _ in 0..32 {
                let step_start = Instant::now();
                let step = host
                    .call_timed(
                        "agent.task.advance",
                        json!({"session_id": fu_session, "agent_session": agent_session, "run_id": run_id, "max_turns": 8}),
                    )
                    .0
                    .expect("followup advance");
                let ms = step_start.elapsed().as_millis() as u64;
                advances_ms.push(ms);
                advance_rpc.push(ms);
                turns += step["turns_driven"].as_u64().unwrap_or(0);
                last_advance = step.clone();
                if let Some(value) = step["terminal"].as_str() {
                    terminal = value.to_owned();
                    break;
                }
            }
            assert_eq!(
                terminal, "succeeded",
                "followup {index} must succeed: terminal={terminal} last_advance={last_advance}"
            );
            prior = run_id.clone();
            replay_run_ids.push(run_id);
            followup.push(json!({
                "ms": sample_start.elapsed().as_millis() as u64,
                "index": index,
                "turns": turns,
                "advance_calls": advances_ms.len(),
                "advance_steps_ms": advances_ms,
                "session_task_count": index + 1,
            }));
        }
        host.shutdown();
    }

    // ---- Class 6: full replay + checkpoint+tail of executed durable runs ----
    {
        let authority =
            R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
        let run_root = formal_host_run_root_path().unwrap();
        let world = af_composition::CompileWorld::load().expect("compile world");
        let mut replayed = 0usize;
        for run_id in &replay_run_ids {
            if replayed >= REPLAY_SAMPLE_CEILING || budget_exceeded(&started) {
                break;
            }
            let Ok(view) = DurableRunStore::open_view_from_store(&run_root, run_id) else {
                continue;
            };
            let Some(history) = view.history_r31() else {
                continue;
            };
            let read_grant = af_composition::durable_run::issue_historical_access_grant_with_host(
                &authority,
                run_id,
                &history.access,
                &view.binding_digest_hex(),
            );
            let sample_start = Instant::now();
            let report = af_composition::durable_replay::replay_store_read_only(
                &world,
                &run_root,
                run_id,
                None,
                None,
                Some(&read_grant),
            )
            .expect("replay");
            assert_eq!(report.handler_calls, 0);
            assert_eq!(report.provider_calls, 0);
            assert_eq!(report.mcp_calls, 0);
            replay.push(json!({
                "ms": sample_start.elapsed().as_millis() as u64,
                "turns_replayed": report.turns_replayed,
                "checkpoints_checked": report.checkpoints_checked.len(),
                "handler_calls": report.handler_calls,
            }));
            replayed += 1;
        }
        assert!(replayed > 0, "at least one replay sample is required");
    }

    // ---- Class 7: read-only status queries on executed tasks ----
    {
        let mut host = Host::spawn();
        let mut sink = Vec::new();
        register_r37_chain_team(&mut host, &chain_session, unique, &mut sink);
        for index in 0..READ_QUERY_SAMPLES {
            let sample_start = Instant::now();
            let (_, ms) = host.call_timed(
                "agent.management.view",
                json!({"session_id": chain_session}),
            );
            read_query.push(json!({
                "ms": sample_start.elapsed().as_millis() as u64,
                "rpc_ms": ms,
                "query": "agent.management.view",
                "index": index,
            }));
        }
        for index in 0..4 {
            let sample_start = Instant::now();
            let (_, ms) = host.call_timed(
                "agent.orchestration.durable.status",
                json!({"session_id": chain_session, "instance_id": format!("r37p-collab-{unique}-0")}),
            );
            read_query.push(json!({
                "ms": sample_start.elapsed().as_millis() as u64,
                "rpc_ms": ms,
                "query": "agent.orchestration.durable.status",
                "index": index,
            }));
        }
        host.shutdown();
    }

    let report = json!({
        "method": {
            "clock": "monotonic Instant around real RPC round trips; no timing enters journal facts",
            "fixed_plan": {
                "cold_open_project": COLD_OPEN_SAMPLES,
                "single_agent_tool_task": SINGLE_TASK_SAMPLES,
                "multi_agent_durable_chain": CHAIN_SAMPLES,
                "durable_midflight_restore": RESTORE_SAMPLES,
                "session_followup": FOLLOWUP_SAMPLES,
                "full_replay_checkpoint_tail": REPLAY_SAMPLE_CEILING,
                "readonly_status_query": READ_QUERY_SAMPLES + 4,
            },
            "wall_budget_ms": WALL_BUDGET_MS,
        },
        "truncated_by_budget": truncated,
        "environment": environment_record(),
        "classes": {
            "cold_open_project": class_summary(&cold_open),
            "single_agent_tool_task": class_summary(&single_task),
            "multi_agent_durable_chain": class_summary(&chain),
            "durable_midflight_restore": class_summary(&restore),
            "session_followup": class_summary(&followup),
            "full_replay_checkpoint_tail": class_summary(&replay),
            "readonly_status_query": class_summary(&read_query),
            "advance_rpc_distribution": class_summary(
                &advance_rpc
                    .iter()
                    .enumerate()
                    .map(|(index, ms)| json!({"ms": ms, "index": index}))
                    .collect::<Vec<_>>(),
            ),
        },
    });

    let out_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.round37/performance");
    std::fs::create_dir_all(&out_dir).expect("perf dir");
    let out_path = out_dir.join("performance-baseline.json");
    std::fs::write(&out_path, serde_json::to_vec_pretty(&report).expect("json"))
        .expect("write baseline");
    println!("performance_baseline_written={}", out_path.display());
}
