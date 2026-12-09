//! Round37 runtime stability counterexamples targeted acceptance (goal §四, §十一):
//! - An advance window that ends without a terminal leaves the Run ACTIVE:
//!   the backend keeps it continuable, the management projection stays
//!   non-terminal, and a Followup bound to a non-terminal prior is refused.
//! - After request-level anomalies (unknown ids, wrong sessions) the real
//!   state stays readable and unchanged; failed requests never mutate facts.
//! - A cancel that has not settled keeps the real backend state: accepted
//!   cancel is not a terminal, and settled cancellations stop all business.
//! - A foreign Session can never advance, cancel or snapshot-reference
//!   another Session's Run.
//! - The last legal shared-budget slot is explicitly refused to the second
//!   claimant at preparation: no partial or unknown work is created.
//! - A durable snapshot-commit failure after ownership acquisition retains
//!   the instance and child identities (recovery_blocked, cleanup retained),
//!   and a clean re-restore of the SAME instance completes the recovery.
//! - Replay plus checkpoint+tail stays consistent after history growth across
//!   multiple durable Runs, with zero replay business calls.

#![forbid(unsafe_code)]

use af_composition::durable_run::{DurableRunStore, fact_digest};
use af_composition::durable_takeover::{
    R32HostAuthority, formal_host_root_path, formal_host_run_root_path, verify_r32_facts,
    verify_round34_owner_grant,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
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
            "request_id": format!("r37s-{}-{}", self.child.id(), self.seq),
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

fn register_user_agent(
    host: &mut Host,
    session: &str,
    harness: &Value,
    agent_id: &str,
    inst_name: &str,
) -> String {
    let assembled = host.ok(
        "studio.harness.assemble",
        json!({"session_id": session, "document": harness}),
    );
    host.ok(
        "agent.definition.register",
        json!({
            "session_id": session,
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
            "session_id": session,
            "definition": agent_id,
            "version": "1.0.0",
            "name": inst_name,
        }),
    )["instance_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The standard react search harness: model turn decides the ToolCall from
/// the task segments, the real local adapter answers, the second model turn
/// finalizes from the observation. Needs at least two advances with a
/// per-call turn cap of 1, which is what the window counterexample drives.
fn r37_search_harness(unique: u32, name: &str, component: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r37s-{name}-{unique}"),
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

fn register_search_agent(
    host: &mut Host,
    session: &str,
    unique: u32,
    agent: &str,
    name: &str,
) -> String {
    register_search_agent_on(host, session, unique, agent, name, true)
}

fn register_search_agent_on(
    host: &mut Host,
    session: &str,
    unique: u32,
    agent: &str,
    name: &str,
    bootstrap: bool,
) -> String {
    if bootstrap {
        bootstrap_app_assets(host, session);
    }
    let inst = register_user_agent(
        host,
        session,
        &r37_search_harness(unique, name, format!("r37s-{name}").as_str()),
        agent,
        format!("{name}-inst").as_str(),
    );
    let profile = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": format!("r37s-prof-{name}-{unique}"),
        "profile_version": "1.0.0",
        "implementation_id": "react-model",
        "implementation_version": "1.0.0",
        "kind": "model",
        "config": {"default_tool": "local-search", "final_on_observation": "true"},
        "tool_catalog": ["local-search"],
        "tool_call_limit": 8,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": 8,
        "tool_budget": 8
    });
    host.ok(
        "studio.profile.register",
        json!({"session_id": session, "profile": profile}),
    );
    host.ok(
        "studio.instance.seal",
        json!({
            "session_id": session,
            "instance_id": inst,
            "profiles": [{"component": format!("r37s-{name}-model"), "profile_id": format!("r37s-prof-{name}-{unique}"), "profile_version": "1.0.0"}]
        }),
    );
    inst
}

fn open_agent_session(host: &mut Host, session: &str, instance: &str, name: &str) -> String {
    host.ok(
        "agent.session.open",
        json!({"session_id": session, "instance": instance, "name": name}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn advance_once(
    host: &mut Host,
    session: &str,
    agent_session: &str,
    run_id: &str,
    max_turns: u64,
) -> Value {
    host.ok(
        "agent.task.advance",
        json!({"session_id": session, "agent_session": agent_session, "run_id": run_id, "max_turns": max_turns}),
    )
}

fn advance_until_terminal(
    host: &mut Host,
    session: &str,
    agent_session: &str,
    run_id: &str,
) -> Value {
    let mut last = Value::Null;
    for _ in 0..64 {
        last = advance_once(host, session, agent_session, run_id, 8);
        if last["terminal"].is_string() {
            return host.ok(
                "agent.run.report",
                json!({"session_id": session, "run_id": run_id}),
            );
        }
    }
    panic!("run {run_id} did not reach a terminal: {last}");
}

fn management_task<'a>(management: &'a Value, agent_session: &str, run_id: &str) -> &'a Value {
    management["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["agent_session_id"] == json!(agent_session))
        .unwrap_or_else(|| panic!("session {agent_session} missing from management view"))
        ["task_rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["run_id"] == json!(run_id))
        .unwrap_or_else(|| panic!("run {run_id} missing from management view"))
}

#[test]
fn window_exhausted_run_stays_active_and_followup_requires_terminal() {
    let unique = std::process::id().wrapping_add(900);
    let session = format!("r37s-window-{unique}");
    let mut host = Host::spawn();
    let inst = register_search_agent(
        &mut host,
        &session,
        unique,
        &format!("r37s-agent-{unique}"),
        "search",
    );
    let agent_session = open_agent_session(&mut host, &session, &inst, "window-session");
    let task = format!(
        "text={};query=ERROR;ignore_case=true",
        "INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9"
    );
    host.ok(
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session, "task": task, "run_id": format!("r37s-run-{unique}")}),
    );
    let run_id = format!("r37s-run-{unique}");

    // One bounded advance consumes one turn; the Run has no terminal yet.
    let first = advance_once(&mut host, &session, &agent_session, &run_id, 1);
    assert!(
        first["terminal"].is_null(),
        "one bounded advance must not finish the run: {first}"
    );
    assert_eq!(first["turns_driven"], json!(1), "{first}");

    // The authoritative projection stays non-terminal and continuable.
    let management = host.ok("agent.management.view", json!({"session_id": session}));
    let row = management_task(&management, &agent_session, &run_id);
    assert_ne!(row["projection"], json!("Terminal"), "{row}");
    assert!(
        ["Running", "Waiting"].contains(&row["projection"].as_str().unwrap_or("")),
        "window-exhausted run must project Running/Waiting: {row}"
    );

    // A Followup bound to the non-terminal prior is refused by the backend:
    // only committed facts may enter a follow-up snapshot.
    let rejected = host.call(
        "agent.task.followup",
        json!({"session_id": session, "agent_session": agent_session, "task": "text=x;query=y", "prior_run_id": run_id}),
    );
    assert!(
        rejected
            .as_ref()
            .err()
            .is_some_and(|err| err.contains("not terminal")),
        "non-terminal followup must be refused: {rejected:?}"
    );

    // Continue the SAME run to its real terminal: the window end never
    // stranded or lost the Run.
    let report = advance_until_terminal(&mut host, &session, &agent_session, &run_id);
    assert_eq!(report["workflow_outcome"], "succeeded", "{report}");
    let management_after = host.ok("agent.management.view", json!({"session_id": session}));
    assert_eq!(
        management_task(&management_after, &agent_session, &run_id)["projection"],
        json!("Terminal"),
    );

    // A duplicate run id is rejected before any admission.
    let duplicate = host.call(
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session, "task": "text=x;query=y", "run_id": run_id}),
    );
    assert!(
        duplicate
            .as_ref()
            .err()
            .is_some_and(|err| err.contains("duplicate")),
        "duplicate run id must be refused: {duplicate:?}"
    );
    host.shutdown();
}

#[test]
fn real_state_survives_rpc_anomalies() {
    let unique = std::process::id().wrapping_add(950);
    let session = format!("r37s-rpc-{unique}");
    let mut host = Host::spawn();
    let inst = register_search_agent(
        &mut host,
        &session,
        unique,
        &format!("r37s-agent-{unique}"),
        "search",
    );
    let agent_session = open_agent_session(&mut host, &session, &inst, "rpc-session");
    let run_id = format!("r37s-run-{unique}");
    host.ok(
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session, "task": "text=ERROR one\nERROR two;query=ERROR", "run_id": run_id}),
    );

    // A report for an unknown run fails without touching real facts.
    let unknown = host.call(
        "agent.run.report",
        json!({"session_id": session, "run_id": "run-never-existed"}),
    );
    assert!(unknown.is_err(), "{unknown:?}");

    // An advance on a foreign session fails without touching real facts.
    let foreign = host.call(
        "agent.task.advance",
        json!({"session_id": session, "agent_session": "agent-sess-unknown", "run_id": run_id, "max_turns": 2}),
    );
    assert!(foreign.is_err(), "{foreign:?}");

    // The real state is unchanged and still authoritative: the non-terminal
    // projection stays exactly what the backend said before the anomalies,
    // and a terminal query for a running run is refused rather than guessed.
    let management_before = host.ok("agent.management.view", json!({"session_id": session}));
    let before = management_task(&management_before, &agent_session, &run_id)["projection"].clone();
    let report_while_running = host.call(
        "agent.run.report",
        json!({"session_id": session, "run_id": run_id}),
    );
    assert!(
        report_while_running
            .as_ref()
            .err()
            .is_some_and(|err| err.contains("run_not_terminal")),
        "a running run must refuse terminal queries: {report_while_running:?}"
    );
    assert_eq!(
        before,
        management_task(
            &host.ok("agent.management.view", json!({"session_id": session})),
            &agent_session,
            &run_id
        )["projection"]
    );

    // The same run continues normally after the anomalies.
    let report = advance_until_terminal(&mut host, &session, &agent_session, &run_id);
    assert_eq!(report["workflow_outcome"], "succeeded", "{report}");
    host.shutdown();
}

#[test]
fn cancel_before_settlement_keeps_backend_truth() {
    let unique = std::process::id().wrapping_add(1000);
    let session = format!("r37s-cancel-{unique}");
    let mut host = Host::spawn();
    let inst = register_search_agent(
        &mut host,
        &session,
        unique,
        &format!("r37s-agent-{unique}"),
        "search",
    );
    let agent_session = open_agent_session(&mut host, &session, &inst, "cancel-session");
    let run_id = format!("r37s-run-{unique}");
    host.ok(
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session, "task": "text=ERROR one\nERROR two;query=ERROR", "run_id": run_id}),
    );
    advance_once(&mut host, &session, &agent_session, &run_id, 1);

    // The cancel request returns whatever the backend states: an immediate
    // terminal, or acceptance without one. It never invents "cancelled".
    let cancel = host.ok(
        "agent.task.cancel",
        json!({"session_id": session, "agent_session": agent_session, "run_id": run_id}),
    );
    let cancel_claimed_terminal = cancel["terminal"].is_string();

    // Settle the request with bounded advances; the terminal comes only from
    // the backend.
    let mut terminal = cancel["terminal"].as_str().unwrap_or("").to_owned();
    for _ in 0..16 {
        if !terminal.is_empty() {
            break;
        }
        let step = advance_once(&mut host, &session, &agent_session, &run_id, 4);
        terminal = step["terminal"].as_str().unwrap_or("").to_owned();
    }
    assert_eq!(
        terminal, "cancelled",
        "cancel must settle as cancelled: {cancel} -> {terminal}"
    );
    if !cancel_claimed_terminal {
        // The acceptance itself claimed no terminal: correct.
        assert!(cancel["terminal"].is_null(), "{cancel}");
    }

    // The settled cancellation is the authoritative projection and no further
    // business happens: a following advance drives zero turns.
    let management = host.ok("agent.management.view", json!({"session_id": session}));
    let row = management_task(&management, &agent_session, &run_id);
    assert_eq!(row["projection"], json!("Terminal"), "{row}");
    let turns_before = host.ok(
        "agent.run.report",
        json!({"session_id": session, "run_id": run_id}),
    )["turns"]
        .clone();
    let after = host.call(
        "agent.task.advance",
        json!({"session_id": session, "agent_session": agent_session, "run_id": run_id, "max_turns": 8}),
    );
    assert!(
        after
            .as_ref()
            .err()
            .is_some_and(|err| err.contains("only a running run can advance")),
        "a settled cancelled run must refuse further advances: {after:?}"
    );
    let turns_after = host.ok(
        "agent.run.report",
        json!({"session_id": session, "run_id": run_id}),
    )["turns"]
        .clone();
    assert_eq!(
        turns_before, turns_after,
        "cancelled run must not gain turns"
    );
    host.shutdown();
}

#[test]
fn foreign_session_never_owns_another_session_run() {
    let unique = std::process::id().wrapping_add(1050);
    let session = format!("r37s-foreign-{unique}");
    let mut host = Host::spawn();
    // Two agent instances with their own agent sessions in one outer session.
    bootstrap_app_assets(&mut host, &session);
    let inst_a = register_search_agent_on(
        &mut host,
        &session,
        unique,
        &format!("r37s-agent-a-{unique}"),
        "searcha",
        false,
    );
    let inst_b = register_search_agent_on(
        &mut host,
        &session,
        unique,
        &format!("r37s-agent-b-{unique}"),
        "searchb",
        false,
    );
    let sess_a = open_agent_session(&mut host, &session, &inst_a, "session-a");
    let sess_b = open_agent_session(&mut host, &session, &inst_b, "session-b");
    let run_a = format!("r37s-run-a-{unique}");
    host.ok(
        "agent.task.submit",
        json!({"session_id": session, "agent_session": sess_a, "task": "text=ERROR one;query=ERROR", "run_id": run_a}),
    );

    // Session B cannot advance, cancel or snapshot-reference run A.
    let advance = host.call(
        "agent.task.advance",
        json!({"session_id": session, "agent_session": sess_b, "run_id": run_a, "max_turns": 2}),
    );
    assert!(
        advance.is_err(),
        "foreign advance must be refused: {advance:?}"
    );
    let cancel = host.call(
        "agent.task.cancel",
        json!({"session_id": session, "agent_session": sess_b, "run_id": run_a}),
    );
    assert!(
        cancel.is_err(),
        "foreign cancel must be refused: {cancel:?}"
    );
    let followup = host.call(
        "agent.task.followup",
        json!({"session_id": session, "agent_session": sess_b, "task": "text=x;query=y", "prior_run_id": run_a}),
    );
    assert!(
        followup
            .as_ref()
            .err()
            .is_some_and(|err| err.contains("not owned by session")),
        "cross-session snapshot reference must be refused: {followup:?}"
    );

    // The real owner still works and the foreign attempts left no trace.
    let report = advance_until_terminal(&mut host, &session, &sess_a, &run_a);
    assert_eq!(report["workflow_outcome"], "succeeded", "{report}");
    let management = host.ok("agent.management.view", json!({"session_id": session}));
    let sess_b_row = management["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["agent_session_id"] == json!(sess_b))
        .expect("session b listed");
    assert_eq!(
        sess_b_row["task_order"].as_array().map(Vec::len),
        Some(0),
        "foreign session must hold no tasks: {sess_b_row}"
    );
    host.shutdown();
}

#[test]
fn shared_budget_last_slot_is_explicitly_refused() {
    let unique = std::process::id().wrapping_add(1100);
    let session = format!("r37s-budget-{unique}");
    let mut host = Host::spawn();
    let inst = register_search_agent(
        &mut host,
        &session,
        unique,
        &format!("r37s-agent-{unique}"),
        "search",
    );

    // One shared envelope with exactly ONE legal tool slot for TWO steps.
    let doc = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r37s-seq-{unique}"),
        "version": "1.0.0",
        "entry_task": "text=ERROR one\nERROR two;query=ERROR",
        "agents": [
            {"node": "solo", "definition": format!("r37s-agent-{unique}"), "version": "1.0.0", "instance_name": "search-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_a", "kind": "task", "agent": "solo", "input": "text=ERROR one\nERROR two;query=ERROR", "max_turns": 64},
            {"id": "step_b", "kind": "task", "agent": "solo", "input": "text=ERROR three;query=ERROR", "max_turns": 64}
        ],
        "budget": {
            "max_delegations": 8,
            "max_depth": 4,
            "max_tasks": 8,
            "max_turns_per_run": 64,
            "model_calls": 8,
            "tool_calls": 1
        }
    });
    // The second claimant of the last legal tool slot is refused explicitly
    // at the shared-envelope gate: no fabricated success, no UNKNOWN run.
    let refused = host
        .call(
            "agent.orchestration.execute",
            json!({"session_id": session, "execution_id": format!("r37s-exec-{unique}"), "document": doc}),
        )
        .expect_err("the last shared tool slot must be refused to the second claimant");
    assert!(
        refused.contains("shared tool allowance") || refused.contains("budget"),
        "the refusal must name the shared budget gate: {refused}"
    );
    assert!(inst.starts_with("agent-inst-"), "{inst}");
    host.shutdown();
}

/// Durable-chain helpers reused from the Round37 dataflow target (scenarios
/// that need a real persistent collaboration).
fn r37_chain_harness(unique: u32, name: &str, component: &str, adapter: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r37s-appbd-{name}-{unique}"),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": format!("{component}-tool"), "behavior": "echo", "version": "1.0.0", "implementation": adapter, "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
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

fn r37_chain_verifier_args_template() -> String {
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
    bootstrap_app_assets(host, session);
    let inst_a = register_user_agent(
        host,
        session,
        &r37_chain_harness(unique, "searcher", "r37sbd-searcher", "local-search"),
        &format!("r37sbd-searcher-{unique}"),
        "searcher-inst",
    );
    let inst_b = register_user_agent(
        host,
        session,
        &r37_chain_harness(unique, "analyst", "r37sbd-analyst", "local-json"),
        &format!("r37sbd-analyst-{unique}"),
        "analyst-inst",
    );
    let inst_c = register_user_agent(
        host,
        session,
        &r37_chain_harness(unique, "verifier", "r37sbd-verifier", "local-validate"),
        &format!("r37sbd-verifier-{unique}"),
        "verifier-inst",
    );
    for (profile_id, instance, component, tool, args_template) in [
        (
            format!("r37sbd-prof-searcher-{unique}"),
            &inst_a,
            "r37sbd-searcher-model",
            "local-search",
            "text={task};query=ERROR;ignore_case=true".to_owned(),
        ),
        (
            format!("r37sbd-prof-analyst-{unique}"),
            &inst_b,
            "r37sbd-analyst-model",
            "local-json",
            "document={task};path=/matches".to_owned(),
        ),
        (
            format!("r37sbd-prof-verifier-{unique}"),
            &inst_c,
            "r37sbd-verifier-model",
            "local-validate",
            r37_chain_verifier_args_template(),
        ),
    ] {
        let mut config = json!({"default_tool": tool, "final_on_observation": "true"});
        if !args_template.is_empty() {
            config["args_template"] = json!(args_template);
        }
        host.ok(
            "studio.profile.register",
            json!({
                "session_id": session,
                "profile": {
                    "format": "agentflow.adapter-profile.experimental",
                    "profile_id": profile_id,
                    "profile_version": "1.0.0",
                    "implementation_id": "react-model",
                    "implementation_version": "1.0.0",
                    "kind": "model",
                    "config": config,
                    "tool_catalog": [tool],
                    "tool_call_limit": 8,
                    "prompt_template": "task={task}\nobs={observation}",
                    "context_fields": ["task", "observation"],
                    "input_type": "string",
                    "output_type": "string",
                    "failure_types": ["capability"],
                    "model_budget": 8,
                    "tool_budget": 8
                }
            }),
        );
        host.ok(
            "studio.instance.seal",
            json!({
                "session_id": session,
                "instance_id": instance,
                "profiles": [{"component": component, "profile_id": profile_id, "profile_version": "1.0.0"}]
            }),
        );
    }
}

fn r37_chain_doc(tag: &str, unique: u32) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r37s-appbd-seq-{tag}-{unique}"),
        "version": "1.0.0",
        "entry_task": "text=ERROR disk full on node7\nERROR timeout on node9;query=ERROR;ignore_case=true",
        "agents": [
            {"node": "searcher", "definition": format!("r37sbd-searcher-{unique}"), "version": "1.0.0", "instance_name": "searcher-inst", "capabilities": []},
            {"node": "analyst", "definition": format!("r37sbd-analyst-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": format!("r37sbd-verifier-{unique}"), "version": "1.0.0", "instance_name": "verifier-inst", "capabilities": []}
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

fn hibernate_at_safe_point(host: &mut Host, outer: &str, collab_id: &str) -> Value {
    loop {
        match host.call(
            "agent.orchestration.durable.hibernate",
            json!({"session_id": outer, "instance_id": collab_id}),
        ) {
            Ok(value) => return value,
            Err(error) if error.contains("unsafe_pause_point") => {
                chain_advance(host, outer, collab_id, json!({"child_max_turns": 2}));
            }
            Err(error) => panic!("hibernate failed: {error}"),
        }
    }
}

fn supervise_real_exit_and_mint_receipts(
    host: &mut Host,
    outer: &str,
    project: &str,
    collab_id: &str,
) {
    host.shutdown();
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let exited = authority
        .reap_child(&mut host.child)
        .expect("real Child::wait zero exit");
    let store = af_composition::durable_collaboration::DurableCollaborationStore::open_existing(
        &authority, outer, project, collab_id,
    )
    .unwrap();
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

#[test]
fn durable_snapshot_commit_failure_retains_resources() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(1150);
    let outer = format!("r37s-snap-{unique}");
    let collab_id = format!("r37s-snap-collab-{unique}");

    // Process A: start the real data chain and hibernate at a safe point.
    let mut host_a = Host::spawn();
    register_r37_chain_team(&mut host_a, &outer, unique);
    host_a.ok(
        "agent.orchestration.durable.prepare",
        json!({"session_id": outer, "instance_id": collab_id, "execution_id": format!("exec-{collab_id}"), "document": r37_chain_doc("snap", unique)}),
    );
    host_a.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    chain_advance(&mut host_a, &outer, &collab_id, json!({}));
    let after_a = chain_advance(&mut host_a, &outer, &collab_id, json!({}));
    assert_eq!(after_a["instance"]["history"][0]["terminal"], "succeeded");
    let run_a = after_a["instance"]["history"][0]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    chain_advance(&mut host_a, &outer, &collab_id, json!({}));
    let mid_b = chain_advance(
        &mut host_a,
        &outer,
        &collab_id,
        json!({"child_max_turns": 4}),
    );
    assert!(
        mid_b["instance"]["history"][1]["terminal"].is_null(),
        "{mid_b}"
    );
    let run_b = mid_b["instance"]["history"][1]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let hib = hibernate_at_safe_point(&mut host_a, &outer, &collab_id);
    assert_eq!(hib["hibernated"], true);
    supervise_real_exit_and_mint_receipts(
        &mut host_a,
        &outer,
        "studio-default-project",
        &collab_id,
    );

    // Process B: restore with the injected snapshot-commit fault. The
    // instance and child identities stay present with recovery blocked and
    // cleanup responsibility retained; nothing is silently released.
    let mut host_b = Host::spawn();
    register_r37_chain_team(&mut host_b, &outer, unique);
    let blocked = host_b.ok(
        "agent.orchestration.durable.restore",
        json!({
            "session_id": outer,
            "instance_id": collab_id,
            "test_fault": "after_ownership_before_snapshot_commit"
        }),
    );
    assert_eq!(
        blocked["restore"]["snapshot_commit_failed"], true,
        "{blocked}"
    );
    assert_eq!(blocked["restore"]["recovery_blocked"], true);
    assert_eq!(blocked["restore"]["cleanup_responsibility_retained"], true);
    assert_eq!(blocked["instance"]["phase"], "recovery_blocked");
    assert_eq!(blocked["instance"]["history"][0]["run_id"], json!(run_a));
    assert_eq!(blocked["instance"]["history"][1]["run_id"], json!(run_b));
    assert_eq!(
        blocked["restore"]["terminal_children_restored_read_only"],
        json!([run_a])
    );
    let receipt_digest_of_blocked = |run_id: &str| -> String {
        let run_root = formal_host_run_root_path().unwrap();
        let view = DurableRunStore::open_view_from_store(&run_root, run_id).unwrap();
        let state = verify_r32_facts(run_id, view.facts()).unwrap();
        let joined: Vec<String> = state
            .effects
            .iter()
            .filter(|effect| effect.phase == "receipt")
            .map(|effect| {
                fact_digest(&format!(
                    "{}/{}",
                    effect.adapter_id, effect.completion_digest_hex
                ))
            })
            .collect();
        fact_digest(&joined.join(","))
    };
    let receipts_before = receipt_digest_of_blocked(&run_a);
    let hib_b = hibernate_at_safe_point(&mut host_b, &outer, &collab_id);
    assert_eq!(hib_b["hibernated"], true);
    supervise_real_exit_and_mint_receipts(
        &mut host_b,
        &outer,
        "studio-default-project",
        &collab_id,
    );
    assert_eq!(
        receipt_digest_of_blocked(&run_a),
        receipts_before,
        "blocked restore must not duplicate completed business"
    );

    // Process C: the clean re-restore of the SAME instance completes the
    // recovery with the same child identities.
    let mut host_c = Host::spawn();
    register_r37_chain_team(&mut host_c, &outer, unique);
    let recovered = host_c.ok(
        "agent.orchestration.durable.restore",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    assert_eq!(recovered["restore"]["snapshot_commit_failed"], false);
    assert_eq!(recovered["restore"]["recovery_blocked"], false);
    assert_eq!(recovered["restore"]["owner_generation"], 3);
    assert_eq!(
        recovered["restore"]["terminal_children_restored_read_only"],
        json!([run_a])
    );
    assert_eq!(
        recovered["restore"]["nonterminal_children_taken_over"],
        json!([run_b])
    );
    let mut final_inst = recovered["instance"].clone();
    for _ in 0..24 {
        if final_inst["phase"] == "succeeded" {
            break;
        }
        final_inst = host_c.ok(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4}),
        )["instance"]
            .clone();
    }
    assert_eq!(final_inst["phase"], "succeeded", "{final_inst}");
    let history = final_inst["history"].as_array().unwrap();
    assert_eq!(history.len(), 3, "exact three child runs");
    assert_eq!(history[0]["run_id"], json!(run_a));
    assert_eq!(history[1]["run_id"], json!(run_b));
    assert!(
        final_inst["results"]["step_c"]
            .as_str()
            .is_some_and(|text| text.contains("\"valid\":true")),
        "{final_inst}"
    );
    host_c.shutdown();
}

#[test]
fn replay_stays_consistent_after_history_growth() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(1200);
    let session = format!("r37s-replay-{unique}");
    let mut host = Host::spawn();
    let instance = register_search_agent(
        &mut host,
        &session,
        unique,
        &format!("r37s-agent-{unique}"),
        "search",
    );

    // Three durable Runs in sequence: the durable fact history grows per Run.
    let mut run_ids = Vec::new();
    for index in 0..3 {
        let run_id = format!("r37s-replay-{index}-{unique}");
        let task = format!("text=ERROR line {index}\nERROR other {index};query=ERROR");
        let assembled = host.ok(
            "studio.harness.assemble",
            json!({"session_id": session, "document": r37_search_harness(unique, "search", "r37s-search")}),
        );
        host.ok("run.prepare", json!({"session_id": session, "run_id": run_id, "document": assembled["document"], "inputs": {"task": task}}));
        let started = host.ok(
            "run.r32.start",
            json!({"session_id": session, "run_id": run_id, "instance": instance}),
        );
        assert_eq!(started["persistent_run"], true, "{started}");
        let mut last = Value::Null;
        for _ in 0..64 {
            last = host.ok(
                "run.advance",
                json!({"session_id": session, "run_id": run_id, "max_turns": 4}),
            );
            if last["terminal"].is_string() {
                break;
            }
        }
        assert_eq!(last["terminal"], json!("succeeded"), "{last}");
        run_ids.push(run_id);
    }

    // Replay plus checkpoint+tail of every grown-history run with zero
    // business calls: the facts stay the only authority.
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let world = af_composition::CompileWorld::load().expect("compile world");
    for run_id in &run_ids {
        let view =
            DurableRunStore::open_view_from_store(&run_root, run_id).expect("open child run view");
        let history = view.history_r31().expect("child r31 history");
        let read_grant = af_composition::durable_run::issue_historical_access_grant_with_host(
            &authority,
            run_id,
            &history.access,
            &view.binding_digest_hex(),
        );
        let replay = af_composition::durable_replay::replay_store_read_only(
            &world,
            &run_root,
            run_id,
            None,
            None,
            Some(&read_grant),
        )
        .expect("read-only full replay + checkpoint+tail");
        assert!(
            replay.turns_replayed > 0,
            "full replay must verify committed turns for {run_id}"
        );
        assert!(
            !replay.checkpoints_checked.is_empty(),
            "checkpoint+tail must be checked for {run_id}"
        );
        assert_eq!(
            replay.handler_calls, 0,
            "zero replay handler calls for {run_id}"
        );
        assert_eq!(replay.provider_calls, 0);
        assert_eq!(replay.mcp_calls, 0);
    }
    assert_eq!(run_ids.len(), 3);
    host.shutdown();
}
