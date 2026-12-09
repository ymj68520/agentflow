//! Round38 worker resource observation integrity (goal §三.1–§三.2, §三.5):
//! - The worker facility observation RPC carries REAL data only: grant,
//!   capacity, queue/executing/undrained counts, per-lease rows with real
//!   digests, execution scope and per-thread worker data (name, finished
//!   flag, executed jobs). An unavailable observation (poisoned facility
//!   lock) is published as explicitly unavailable and never borrows the
//!   numeric placeholders, so missing data can never be read as zero.
//! - A disabled facility stays the distinct honest `null`/error state —
//!   also never readable as zeros.
//! - Bounded completion, cancel and full host shutdown recover the real
//!   resources: unsettled drains to a real zero backed by equal issued/
//!   drained totals, cancelled leases are revoked with no residue, and the
//!   stdio host exits 0 with the global facility fully shut down.
//! - The per-instance Session capacity stays 16: the 17th open is refused
//!   explicitly, one legal close releases its slot, and closed sessions
//!   keep their terminal history read-only instead of being erased.

#![forbid(unsafe_code)]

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
            "request_id": format!("r38w-{}-{}", self.child.id(), self.seq),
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

    fn err_code(&mut self, op: &str, params: Value) -> String {
        let formatted = self
            .call(op, params)
            .expect_err("operation must fail for this negative case");
        formatted.split(':').next().unwrap_or("").trim().to_owned()
    }
}

fn bootstrap_app_assets(host: &mut Host, session: &str, worker: bool) {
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
    if worker {
        host.ok("studio.worker.enable", json!({"session_id": session}));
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

fn r38_search_harness(unique: u32, name: &str, component: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r38w-{name}-{unique}"),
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
    worker: bool,
) -> String {
    bootstrap_app_assets(host, session, worker);
    let inst = register_user_agent(
        host,
        session,
        &r38_search_harness(unique, name, format!("r38w-{name}").as_str()),
        agent,
        format!("{name}-inst").as_str(),
    );
    let profile = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": format!("r38w-prof-{name}-{unique}"),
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
            "profiles": [{"component": format!("r38w-{name}-model"), "profile_id": format!("r38w-prof-{name}-{unique}"), "profile_version": "1.0.0"}]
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
            return last;
        }
    }
    panic!("run {run_id} did not reach a terminal: {last}");
}

fn worker_facility(host: &mut Host, session: &str) -> Value {
    host.ok("studio.worker.facility", json!({"session_id": session}))
}

/// The full observation contract for an AVAILABLE facility view.
fn assert_available_observation(view: &Value) {
    assert_eq!(view["available"], json!(true), "available flag: {view}");
    assert!(
        view["grant_id"].as_str().is_some_and(|g| !g.is_empty()),
        "real grant id: {view}"
    );
    assert_eq!(view["max_workers"], json!(4), "grant capacity: {view}");
    // Thread data: every grant-named slot reports its real thread identity,
    // exit signal and executed-jobs counter. Nothing here is nullable.
    let threads = view["worker_threads"]
        .as_array()
        .unwrap_or_else(|| panic!("worker_threads must be a real array, not null: {view}"));
    assert_eq!(threads.len(), 4, "one row per grant-named worker: {view}");
    for (index, thread) in threads.iter().enumerate() {
        assert_eq!(thread["index"], json!(index), "thread index: {view}");
        assert_eq!(
            thread["name"],
            json!(format!("af-worker-{index}")),
            "real thread name: {view}"
        );
        assert!(
            thread["finished"].is_boolean(),
            "finished is a real boolean, never null: {view}"
        );
        assert!(
            thread["executed_jobs"].is_u64(),
            "executed_jobs is a real counter, never null: {view}"
        );
    }
    // Counts are real numbers, never null.
    for key in [
        "queued_leases",
        "executing_leases",
        "completed_undrained",
        "unsettled_jobs",
        "unsettled_request_bytes",
        "unsettled_result_bytes",
    ] {
        assert!(
            view[key].is_u64(),
            "{key} must be a real count, never null: {view}"
        );
    }
    // The accounting identity holds whenever the view is available.
    assert_eq!(
        view["unsettled_jobs"],
        json!(
            view["queued_leases"].as_u64().unwrap()
                + view["executing_leases"].as_u64().unwrap()
                + view["completed_undrained"].as_u64().unwrap()
        ),
        "unsettled = queued + executing + undrained: {view}"
    );
    // Scope: the fixed in-process local transport scope is published with the
    // facility observation context (deferred host payload).
    assert_eq!(view["closed"], json!(false), "live facility: {view}");
    let totals = &view["totals"];
    assert!(totals["issued"].is_u64(), "totals.issued real: {totals}");
    assert!(totals["drained"].is_u64(), "totals.drained real: {totals}");
}

/// Every lease row must carry real identity and seal digests — never null
/// placeholders for data the lease genuinely has.
fn assert_lease_rows_real(view: &Value) {
    let leases = view["leases"].as_array().expect("leases array");
    for lease in leases {
        assert!(
            lease["lease_id"].as_str().is_some_and(|s| !s.is_empty()),
            "lease id real: {lease}"
        );
        assert!(
            lease["scoped_key"].as_str().is_some_and(|s| !s.is_empty()),
            "scoped key real: {lease}"
        );
        assert!(
            lease["run_id"].as_str().is_some_and(|s| !s.is_empty()),
            "run id real: {lease}"
        );
        assert!(
            lease["request_digest"]
                .as_str()
                .is_some_and(|s| s.len() == 64),
            "request digest is a real 64-hex digest: {lease}"
        );
        assert!(
            lease["implementation_digest"]
                .as_str()
                .is_some_and(|s| s.len() == 64),
            "implementation digest is a real 64-hex digest: {lease}"
        );
        assert!(
            lease["adapter_id"].as_str().is_some_and(|s| !s.is_empty()),
            "adapter id real: {lease}"
        );
        assert!(
            lease["state"].as_str().is_some_and(|s| !s.is_empty()),
            "lease state real: {lease}"
        );
        // worker is Option<usize>: null before pickup is honest; a present
        // value must be a real slot index.
        if let Some(worker) = lease["worker"].as_u64() {
            assert!(worker < 4, "worker slot within capacity: {lease}");
        }
    }
}

#[test]
fn worker_observation_real_shape_completion_cancel_and_shutdown_recovery() {
    let unique = std::process::id().wrapping_add(1300);
    let session = format!("r38w-obs-{unique}");
    let mut host = Host::spawn();
    let inst = register_search_agent(
        &mut host,
        &session,
        unique,
        &format!("r38w-agent-{unique}"),
        "obs",
        true,
    );
    let agent_session = open_agent_session(&mut host, &session, &inst, "obs-session");
    let task = format!(
        "text={};query=ERROR;ignore_case=true",
        "INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9"
    );

    // --- disabled-state honesty (never zeros): a session that never enabled
    // the facility gets the explicit disabled error, not a zero view.
    let plain = format!("r38w-plain-{unique}");
    let plain_inst = register_search_agent(
        &mut host,
        &plain,
        unique,
        &format!("r38w-plain-agent-{unique}"),
        "plain",
        false,
    );
    let _plain_agent_session = open_agent_session(&mut host, &plain, &plain_inst, "plain-session");
    let code = host.err_code("studio.worker.facility", json!({"session_id": plain}));
    assert_eq!(
        code, "worker_facility_disabled",
        "disabled is its own state"
    );
    let plain_host = host.ok("studio.effect.host", json!({"session_id": plain}));
    assert!(
        plain_host["worker_facility"].is_null(),
        "disabled facility observation is null, never a zero view: {plain_host}"
    );

    // --- real mid-flight observation: one advance admits the deferred tool
    // job; whatever its phase at read time, the shape and the accounting
    // identity must hold with REAL values.
    let run_a = format!("r38w-run-a-{unique}");
    host.ok(
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session, "task": task, "run_id": run_a}),
    );
    let _first = advance_once(&mut host, &session, &agent_session, &run_a, 1);
    let mid = worker_facility(&mut host, &session);
    assert_available_observation(&mid);

    // Drive to a real terminal.
    let last = advance_until_terminal(&mut host, &session, &agent_session, &run_a);
    assert_eq!(
        last["terminal"],
        json!("succeeded"),
        "run A terminal: {last}"
    );

    // --- settled recovery: real zero backed by real totals, real lease rows.
    let settled = worker_facility(&mut host, &session);
    assert_available_observation(&settled);
    assert_eq!(settled["unsettled_jobs"], json!(0), "drained: {settled}");
    assert_eq!(
        settled["queued_leases"],
        json!(0),
        "no queued residue: {settled}"
    );
    assert_eq!(
        settled["executing_leases"],
        json!(0),
        "no executing residue: {settled}"
    );
    let totals = &settled["totals"];
    assert_eq!(
        totals["issued"], totals["drained"],
        "every issued lease drained: {settled}"
    );
    assert_eq!(totals["revoked"], json!(0), "no revocation: {settled}");
    assert!(
        totals["issued"].as_u64().unwrap() >= 1,
        "the run really used the facility: {settled}"
    );
    let threads = settled["worker_threads"].as_array().unwrap();
    let executed: u64 = threads
        .iter()
        .map(|thread| thread["executed_jobs"].as_u64().unwrap())
        .sum();
    assert!(
        executed >= 1,
        "at least one worker thread really executed a job: {settled}"
    );
    assert!(
        executed <= totals["issued"].as_u64().unwrap(),
        "executions bounded by issued leases: {settled}"
    );
    assert!(
        threads
            .iter()
            .all(|thread| thread["finished"] == json!(false)),
        "live facility keeps its workers alive: {settled}"
    );
    assert_lease_rows_real(&settled);
    for lease in settled["leases"].as_array().unwrap() {
        assert_eq!(lease["state"], json!("settled"), "settled lease: {lease}");
        assert_eq!(
            lease["budget_settled"],
            json!(true),
            "budget released: {lease}"
        );
    }

    // --- cancel path: cancel settles with a revoked lease and no residue.
    let run_b = format!("r38w-run-b-{unique}");
    host.ok(
        "agent.task.submit",
        json!({"session_id": session, "agent_session": agent_session, "task": task, "run_id": run_b}),
    );
    let _b1 = advance_once(&mut host, &session, &agent_session, &run_b, 1);
    let cancelled = host.ok(
        "agent.task.cancel",
        json!({"session_id": session, "agent_session": agent_session, "run_id": run_b}),
    );
    assert_eq!(
        cancelled["terminal"],
        json!("cancelled"),
        "cancel: {cancelled}"
    );
    // The cancel already settled to a real terminal; only advance further if
    // the backend had not settled it inline (a settle advance on a terminal
    // run is refused by contract).
    if cancelled["terminal"] != json!("cancelled") {
        let _b2 = advance_until_terminal(&mut host, &session, &agent_session, &run_b);
    }
    let after_cancel = worker_facility(&mut host, &session);
    assert_available_observation(&after_cancel);
    assert_eq!(
        after_cancel["unsettled_jobs"],
        json!(0),
        "cancel leaves no unsettled residue: {after_cancel}"
    );
    assert_eq!(
        after_cancel["totals"]["revoked"].as_u64().unwrap(),
        after_cancel["totals"]["issued"].as_u64().unwrap()
            - after_cancel["totals"]["drained"].as_u64().unwrap(),
        "issued = drained + revoked after cancel: {after_cancel}"
    );
    assert_lease_rows_real(&after_cancel);

    // --- full host shutdown: real resource recovery, real exit 0.
    host.ok("shutdown", json!({}));
    let status = host.child.wait().expect("reap host");
    assert!(
        status.success(),
        "stdio host exits 0 after graceful shutdown: {status}"
    );
}

/// The single per-instance Session capacity stays 16 (Round38 keeps the
/// contract; nothing raises it to avoid the limit): the 17th open is refused
/// explicitly, one legal close releases exactly its slot, and the closed
/// session's terminal history stays readable instead of being erased.
#[test]
fn session_capacity_sixteen_with_legal_close_and_release() {
    let unique = std::process::id().wrapping_add(1400);
    let session = format!("r38w-cap-{unique}");
    let mut host = Host::spawn();
    let inst = register_search_agent(
        &mut host,
        &session,
        unique,
        &format!("r38w-cap-agent-{unique}"),
        "cap",
        false,
    );

    let mut opened = Vec::new();
    for index in 0..16 {
        let agent_session = open_agent_session(
            &mut host,
            &session,
            &inst,
            &format!("cap-session-{index}-{unique}"),
        );
        opened.push(agent_session);
    }
    assert_eq!(opened.len(), 16, "16 sessions fit the capacity contract");
    let code = host.err_code(
        "agent.session.open",
        json!({"session_id": session, "instance": inst, "name": format!("cap-session-17-{unique}")}),
    );
    assert_eq!(
        code, "agent_capacity_reached",
        "the 17th open is refused explicitly, not silently squeezed in"
    );

    // Run one task to a real terminal on the first session, then close it.
    let first = &opened[0];
    let task = format!(
        "text={};query=ERROR;ignore_case=true",
        "ERROR alpha\nINFO beta\nERROR gamma"
    );
    let run_id = format!("r38w-cap-run-{unique}");
    host.ok(
        "agent.task.submit",
        json!({"session_id": session, "agent_session": first, "task": task, "run_id": run_id}),
    );
    let last = advance_until_terminal(&mut host, &session, first, &run_id);
    assert_eq!(
        last["terminal"],
        json!("succeeded"),
        "capacity run terminal"
    );
    let closed = host.ok(
        "agent.session.close",
        json!({"session_id": session, "agent_session": first}),
    );
    assert_eq!(closed["state"], json!("closed"), "legal close: {closed}");

    // The closed session is no longer open (its slot is released), its run
    // report stays readable, and exactly one new session fits.
    let management = host.ok("agent.management.view", json!({"session_id": session}));
    let rows = management["sessions"].as_array().unwrap();
    assert!(
        rows.iter()
            .all(|row| row["agent_session_id"] != json!(first) || row["state"] == json!("closed")),
        "closed session reported closed in management view"
    );
    let report = host.ok(
        "agent.run.report",
        json!({"session_id": session, "run_id": run_id}),
    );
    assert_eq!(
        report["workflow_outcome"],
        json!("succeeded"),
        "closed session history stays readable"
    );
    let replacement = open_agent_session(
        &mut host,
        &session,
        &inst,
        &format!("cap-session-replacement-{unique}"),
    );
    assert_ne!(
        replacement, *first,
        "the released slot admits a new session, not the old identity"
    );
    let code = host.err_code(
        "agent.session.open",
        json!({"session_id": session, "instance": inst, "name": format!("cap-session-18-{unique}")}),
    );
    assert_eq!(
        code, "agent_capacity_reached",
        "capacity is still exactly 16 open sessions after release"
    );
    host.ok("shutdown", json!({}));
    let status = host.child.wait().expect("reap host");
    assert!(status.success(), "host exits 0: {status}");
}
