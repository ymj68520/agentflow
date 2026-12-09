//! Round33 generic persistent user Runs through the normal stdio Session API.
//!
//! A real parent supervises sequential af-session processes. No workflow-name
//! special case, caller exit assertion, external Provider/MCP/network or shell.

use af_composition::durable_run::{DurableRunStore, fact_digest};
use af_composition::durable_takeover::{R32HostAuthority, verify_r32_facts};
use af_composition::session::SessionManager;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// The canonical workspace formal host root, resolved as a clean absolute
/// path (no `..` components — the authority admission rejects traversal).
/// The harness previously used CWD-relative strings, which resolve under
/// `crates/af-composition/target/...`, a forbidden repo subtree that never
/// matches the store the product sessions actually open (the workspace
/// formal root). Round38 harness-path alignment only; assertions unchanged.
fn approved_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .join("target/agentflow-r32-studio/approved")
}

fn run_root() -> PathBuf {
    approved_root().join("runs")
}

struct Host {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    sequence: u64,
}

impl Host {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_af-session"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn af-session");
        let stdin = child.stdin.take().expect("child stdin");
        let stdout = BufReader::new(child.stdout.take().expect("child stdout"));
        Self {
            child,
            stdin,
            stdout,
            sequence: 0,
        }
    }

    #[allow(clippy::needless_pass_by_value)] // Envelope ownership keeps call sites concise.
    fn call(&mut self, op: &str, params: Value) -> Result<Value, String> {
        self.sequence += 1;
        let request = json!({
            "request_id": format!("r33-{}-{}", self.child.id(), self.sequence),
            "op": op,
            "params": params,
        });
        writeln!(self.stdin, "{request}").expect("write request");
        self.stdin.flush().expect("flush request");
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line).expect("read response");
        assert_ne!(read, 0, "host closed before answering {op}");
        let response: Value = serde_json::from_str(&line).expect("JSON response");
        if response["ok"] == true {
            Ok(response["data"].clone())
        } else {
            Err(format!(
                "{}: {}",
                response["error"]["code"].as_str().unwrap_or("unknown"),
                response["error"]["message"].as_str().unwrap_or("")
            ))
        }
    }

    fn ok(&mut self, op: &str, params: Value) -> Value {
        self.call(op, params)
            .unwrap_or_else(|error| panic!("{op}: {error}"))
    }

    fn shutdown(&mut self) {
        self.ok("shutdown", json!({}));
    }
}

fn harness(id: &str, model: &str, tool: &str, multi_round: bool) -> Value {
    if multi_round {
        json!({
            "format": "agentflow.user-harness.experimental",
            "id": id,
            "version": "1.0.0",
            "root": "main",
            "nodes": [
                {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
                {"id": "m1", "kind": "model", "component": model, "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
                {"id": "t1", "kind": "tool", "component": tool, "behavior": "echo", "version": "1.0.0", "implementation": "echo", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
                {"id": "m2", "kind": "model", "component": model, "behavior": "react_model", "version": "1.0.0", "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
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
    } else {
        json!({
            "format": "agentflow.user-harness.experimental",
            "id": id,
            "version": "1.0.0",
            "root": "main",
            "nodes": [
                {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
                {"id": "m1", "kind": "model", "component": model, "behavior": "react_model", "version": "1.0.0", "implementation": "policy-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
                {"id": "main", "kind": "sequence", "children": ["m1"]}
            ],
            "edges": [
                {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}
            ],
            "budgets": {"model_calls": 2, "tool_calls": 0, "invocations": 2, "advance_turns": 64}
        })
    }
}

fn bindings(assembly: &Value) -> Vec<Value> {
    let mut unique = BTreeMap::new();
    for row in assembly["implementation_bindings"]
        .as_array()
        .expect("implementation bindings")
    {
        let component = row["component"].as_str().expect("component").to_owned();
        unique.insert(
            component.clone(),
            json!({
                "component": component,
                "adapter_id": row["implementation_id"],
                "role": row["role"],
            }),
        );
    }
    unique.into_values().collect()
}

/// Creates a reusable Agent through the same public operations used by Studio.
#[allow(clippy::needless_pass_by_value)] // The JSON macro serializes the owned user document.
fn create_agent(
    host: &mut Host,
    session: &str,
    user_harness: Value,
    agent: &str,
) -> (Value, String) {
    host.ok("session.create", json!({"session_id": session}));
    host.ok("agent.registry.bootstrap", json!({"session_id": session}));
    host.ok(
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    let assembled = host.ok(
        "studio.harness.assemble",
        json!({"session_id": session, "document": user_harness}),
    );
    let registered = host.ok(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": agent,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings(&assembled),
            "capabilities": ["local-deterministic"],
        }),
    );
    assert!(registered["definition_digest"].is_string());
    let instance = host.ok(
        "agent.instantiate",
        json!({
            "session_id": session,
            "definition": agent,
            "version": "1.0.0",
            "name": "persistent-primary",
        }),
    );
    (
        assembled["document"].clone(),
        instance["instance_id"]
            .as_str()
            .expect("instance id")
            .to_owned(),
    )
}

/// Re-declares the same exact author assets in a fresh host without replacing
/// any implementation or selecting a latest version.
#[allow(clippy::needless_pass_by_value)] // The JSON macro serializes the owned user document.
fn recreate_agent(host: &mut Host, session: &str, user_harness: Value, agent: &str) -> String {
    let existing = host.ok("session.get", json!({"session_id": session}));
    assert_eq!(existing["status"], "open");
    host.ok("agent.registry.bootstrap", json!({"session_id": session}));
    host.ok(
        "studio.effect.enable",
        json!({"session_id": session, "mode": "automatic", "capacity": 4}),
    );
    let assembled = host.ok(
        "studio.harness.assemble",
        json!({"session_id": session, "document": user_harness}),
    );
    host.ok(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": agent,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings(&assembled),
            "capabilities": ["local-deterministic"],
        }),
    );
    host.ok(
        "agent.instantiate",
        json!({
            "session_id": session,
            "definition": agent,
            "version": "1.0.0",
            "name": "persistent-primary",
        }),
    )["instance_id"]
        .as_str()
        .expect("instance id")
        .to_owned()
}

fn seal_shared_profile(
    host: &mut Host,
    session: &str,
    instance: &str,
    component: &str,
    model_budget: u64,
    tool_budget: u64,
) -> String {
    let profile = json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": "shared-profile",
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
    let registered = host.ok(
        "studio.profile.register",
        json!({"session_id": session, "profile": profile}),
    );
    let digest = registered["profile_digest"].as_str().unwrap().to_owned();
    host.ok("studio.instance.seal", json!({
        "session_id": session,
        "instance_id": instance,
        "profiles": [{"component": component, "profile_id": "shared-profile", "profile_version": "1.0.0"}]
    }));
    digest
}

fn prepare(
    host: &mut Host,
    session: &str,
    document: &Value,
    run_id: &str,
    input: &str,
    instance: &str,
) {
    host.ok(
        "run.prepare",
        json!({"session_id": session, "run_id": run_id, "document": document, "inputs": {"task": input}}),
    );
    let started = host.ok(
        "run.r32.start",
        json!({"session_id": session, "run_id": run_id, "instance": instance}),
    );
    assert_eq!(started["persistent_run"], true);
    assert_eq!(started["session_persistence"], "NOT_APPLICABLE_PLAIN_RUN");
}

fn advance_until(
    host: &mut Host,
    session: &str,
    run_id: &str,
    receipts: Option<u64>,
    terminal: bool,
) -> Value {
    let mut last = Value::Null;
    for _ in 0..128 {
        let status = host.ok(
            "run.status",
            json!({"session_id": session, "run_id": run_id}),
        );
        let recovery = host.ok(
            "run.r32.status",
            json!({"session_id": session, "run_id": run_id}),
        );
        last = json!({
            "run_id": run_id,
            "status": status["status"],
            "terminal": status["terminal"],
            "receipts": recovery["effect_fact_counts"]["receipt"],
            "unknown_effects": recovery["unknown_effects"],
        });
        let call_match =
            receipts.is_none_or(|expected| last["receipts"].as_u64() == Some(expected));
        if call_match && !terminal && last["terminal"].is_null() {
            return last;
        }
        if call_match && terminal && last["terminal"].is_string() {
            return host.ok(
                "run.report",
                json!({"session_id": session, "run_id": run_id}),
            );
        }
        assert!(
            !last["terminal"].is_string() || terminal,
            "run {run_id} reached terminal before the requested safe point: {last}"
        );
        host.ok(
            "run.advance",
            json!({"session_id": session, "run_id": run_id, "max_turns": 1}),
        );
    }
    panic!("run {run_id} did not reach its bounded target: {last}")
}

fn advance_agent_until(
    host: &mut Host,
    session: &str,
    agent_session: &str,
    run_id: &str,
    receipts: Option<u64>,
    terminal: bool,
) -> Value {
    let mut last = Value::Null;
    for _ in 0..160 {
        last = host.ok(
            "run.r32.status",
            json!({"session_id": session, "run_id": run_id}),
        );
        let receipt_match = receipts.is_none_or(|expected| {
            last["effect_fact_counts"]["receipt"].as_u64() == Some(expected)
        });
        if receipt_match && !terminal && last["terminal"].is_null() {
            return last;
        }
        if receipt_match && terminal && last["terminal"].is_string() {
            return host.ok(
                "agent.run.report",
                json!({"session_id": session, "run_id": run_id}),
            );
        }
        let terminal_detail = if last["terminal"].is_string() {
            json!({
                "report": host.ok("agent.run.report", json!({"session_id": session, "run_id": run_id})),
                "errors": host.ok("run.errors", json!({"session_id": session, "run_id": run_id})),
                "calls": host.ok("agent.run.calls", json!({"session_id": session, "run_id": run_id})),
            })
        } else {
            Value::Null
        };
        assert!(
            !last["terminal"].is_string(),
            "Agent Run {run_id} reached terminal before its requested target: {last}; report={terminal_detail}"
        );
        host.ok(
            "agent.task.advance",
            json!({
                "session_id": session,
                "agent_session": agent_session,
                "run_id": run_id,
                "max_turns": 1
            }),
        );
    }
    panic!("Agent Run {run_id} did not reach its bounded target: {last}")
}

fn latest_revision_path(directory: &Path) -> PathBuf {
    std::fs::read_dir(directory)
        .expect("revision directory")
        .map(|entry| entry.expect("revision entry").path())
        .filter_map(|path| {
            let revision = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.parse::<u64>().ok())?;
            Some((revision, path))
        })
        .max_by_key(|(revision, _)| *revision)
        .expect("a persisted Profile revision")
        .1
}

fn receipt_path(run_id: &str, generation: u64) -> PathBuf {
    let digest = fact_digest(run_id);
    approved_root().as_path().join(format!(
        ".r32-host-exit-{}-{generation}.json",
        &digest[..16]
    ))
}

fn current_owner_and_release(
    run_id: &str,
) -> (
    af_composition::durable_takeover::R32OwnerFact,
    af_composition::durable_takeover::R32OwnerReleaseFact,
) {
    let view = DurableRunStore::open_view_from_store(run_root().as_path(), run_id).expect("view");
    let state = verify_r32_facts(run_id, view.facts()).expect("R32 facts");
    let owner = state.current_owner().expect("current owner").clone();
    let release = state
        .releases
        .iter()
        .find(|release| release.owner_generation == owner.owner_generation)
        .expect("current release")
        .clone();
    (owner, release)
}

fn copy_tree(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("copied directory");
    for entry in std::fs::read_dir(source).expect("source directory") {
        let entry = entry.expect("directory entry");
        let file_type = entry.file_type().expect("file type");
        let destination = target.join(entry.file_name());
        if file_type.is_dir() {
            copy_tree(&entry.path(), &destination);
        } else {
            assert!(file_type.is_file(), "symlinks are not copied");
            std::fs::copy(entry.path(), destination).expect("copy protected run facts");
        }
    }
}

fn copy_run_store(run_id: &str, destination: &Path) {
    copy_tree(
        &run_root().as_path().join(run_id),
        &destination.join(run_id),
    );
}

#[test]
fn generic_multi_round_run_recovers_with_real_supervised_exit_and_multi_run_isolation() {
    let unique = std::process::id();
    let session = format!("r33-session-{unique}");
    let agent_a = format!("r33-agent-a-{unique}");
    let agent_b = format!("r33-agent-b-{unique}");
    let run_a = format!("r33-run-a-{unique}");
    let run_b = format!("r33-run-b-{unique}");
    let graph_a = harness(
        &format!("r33-harness-a-{unique}"),
        "model-a",
        "tool-a",
        true,
    );
    let graph_b = harness(
        &format!("r33-harness-b-{unique}"),
        "model-b",
        "unused-b",
        false,
    );

    let mut host_a = Host::spawn();
    let (document_a, instance_a) = create_agent(&mut host_a, &session, graph_a.clone(), &agent_a);
    prepare(
        &mut host_a,
        &session,
        &document_a,
        &run_a,
        "obs=alpha",
        &instance_a,
    );
    let midway = advance_until(&mut host_a, &session, &run_a, Some(2), false);
    assert_eq!(
        midway["receipts"], 2,
        "Model and Tool must both have persisted Receipts before handoff"
    );
    assert!(midway["terminal"].is_null());
    let budget_before = host_a.ok(
        "run.budget",
        json!({"session_id": session, "run_id": run_a}),
    );
    assert_eq!(budget_before["observation"]["model_calls"], 1);
    assert_eq!(budget_before["observation"]["tool_calls"], 1);

    // A second, different user graph remains executable after Run A closes.
    host_a.ok(
        "session.create",
        json!({"session_id": format!("{session}-second")}),
    );
    let second_session = format!("{session}-second");
    let (document_b, instance_b) = {
        host_a.ok(
            "agent.registry.bootstrap",
            json!({"session_id": second_session}),
        );
        host_a.ok(
            "studio.effect.enable",
            json!({"session_id": second_session, "mode": "automatic", "capacity": 4}),
        );
        let assembled = host_a.ok(
            "studio.harness.assemble",
            json!({"session_id": second_session, "document": graph_b.clone()}),
        );
        host_a.ok("agent.definition.register", json!({
            "session_id": second_session, "id": agent_b, "version": "1.0.0", "task_input": "task", "result_output": "answer",
            "document": assembled["document"], "bindings": bindings(&assembled), "capabilities": ["local-deterministic"]
        }));
        let instance = host_a.ok("agent.instantiate", json!({"session_id": second_session, "definition": agent_b, "version": "1.0.0", "name": "persistent-primary"}));
        (
            assembled["document"].clone(),
            instance["instance_id"].as_str().unwrap().to_owned(),
        )
    };
    prepare(
        &mut host_a,
        &second_session,
        &document_b,
        &run_b,
        "answer beta",
        &instance_b,
    );
    let closed = host_a.ok(
        "run.r32.close",
        json!({"session_id": session, "run_id": run_a}),
    );
    assert_eq!(closed["close_scope"], "single_run");
    assert_eq!(closed["repository_closed"], false);
    let forged = host_a.call("run.r32.takeover", json!({
        "session_id": session, "run_id": run_a, "old_exit_pid": closed["owner"]["process_id"], "old_exit_code": 0
    })).expect_err("caller exit assertions are not trusted");
    assert!(
        forged.starts_with("r32_caller_exit_proof_rejected:"),
        "{forged}"
    );
    let premature = host_a
        .call(
            "run.r32.takeover",
            json!({"session_id": session, "run_id": run_a}),
        )
        .expect_err("live old host has no exit receipt");
    assert!(
        premature.starts_with("r32_trusted_exit_receipt_required:"),
        "{premature}"
    );
    let done_b = advance_until(&mut host_a, &second_session, &run_b, None, true);
    assert_eq!(done_b["terminal"], "succeeded");

    host_a.shutdown();
    let authority = R32HostAuthority::open(approved_root().as_path()).expect("host authority");
    let (owner, release) = current_owner_and_release(&run_a);
    authority
        .observe_child_exit(run_root().as_path(), &owner, &release, &mut host_a.child)
        .expect("actual Child::wait exit receipt");

    // A separately created Authority/root cannot re-root or extend this Run's grant.
    let other = std::env::temp_dir().join(format!("agentflow-r33-wrong-root-{unique}"));
    let other_runs = other.join("runs");
    copy_run_store(&run_a, &other_runs);
    let other_authority = R32HostAuthority::open(&other).expect("other authority");
    let view = DurableRunStore::open_view_from_store(&other_runs, &run_a).expect("copied view");
    let state = verify_r32_facts(&run_a, view.facts()).expect("internally consistent copied facts");
    let error = state
        .execution_seal
        .as_ref()
        .expect("seal")
        .verify_recovery_binding(
            &other_runs,
            &run_a,
            &view.history_r31().expect("history").access,
        )
        .expect_err("copied root lineage must be rejected");
    assert_eq!(error.code(), "r32_recovery_store_binding_mismatch");
    let other_grant = other_authority
        .issue_grant(
            &other_runs,
            &run_a,
            &view.history_r31().unwrap().access,
            "execution_takeover",
            "foreign-owner",
        )
        .expect("other root grant");
    assert_ne!(
        other_grant.capability_digest(),
        owner.grant_capability_digest
    );
    let _ = std::fs::remove_dir_all(&other);

    let mut host_b = Host::spawn();
    host_b.ok("session.create", json!({"session_id": session}));
    let missing = host_b
        .call(
            "run.r32.takeover",
            json!({"session_id": session, "run_id": run_a}),
        )
        .expect_err("missing historical Adapter/Agent closure");
    assert!(
        missing.starts_with("historical_dependency_missing:"),
        "{missing}"
    );
    host_b.ok(
        "session.create",
        json!({"session_id": "foreign-r33-session"}),
    );
    let foreign = host_b
        .call(
            "run.r32.takeover",
            json!({"session_id": "foreign-r33-session", "run_id": run_a}),
        )
        .expect_err("foreign Session must not read or recover the Run");
    assert!(
        foreign.starts_with("historical_access_denied:"),
        "{foreign}"
    );
    let restored_instance = recreate_agent(&mut host_b, &session, graph_a, &agent_a);
    assert_eq!(
        restored_instance, instance_a,
        "deterministic Instance identity survives redeclaration"
    );

    // A tampered signed receipt is rejected before a new Owner is persisted.
    let receipt_path = receipt_path(&run_a, owner.owner_generation);
    let original_receipt = std::fs::read_to_string(&receipt_path).expect("signed receipt");
    let mut receipt_json: Value = serde_json::from_str(&original_receipt).expect("receipt JSON");
    receipt_json["signature"] = json!("0".repeat(64));
    std::fs::write(&receipt_path, receipt_json.to_string()).expect("tamper receipt");
    let tampered = host_b
        .call(
            "run.r32.takeover",
            json!({"session_id": session, "run_id": run_a}),
        )
        .expect_err("tampered receipt");
    assert!(
        tampered.starts_with("r32_host_exit_receipt_rejected:"),
        "{tampered}"
    );
    std::fs::write(&receipt_path, original_receipt).expect("restore host receipt");

    let recovered = host_b.ok(
        "run.r32.takeover",
        json!({"session_id": session, "run_id": run_a}),
    );
    assert_eq!(recovered["restored_run_id"], run_a);
    assert_eq!(recovered["owner_generation"], 2);
    let calls_after_takeover = host_b.ok(
        "agent.run.calls",
        json!({"session_id": session, "run_id": run_a}),
    );
    assert_eq!(
        calls_after_takeover["calls"].as_array().unwrap().len(),
        0,
        "takeover/Replay is handler-free"
    );
    let final_report = advance_until(&mut host_b, &session, &run_a, None, true);
    assert_eq!(final_report["terminal"], "succeeded");
    assert_eq!(final_report["recovery_matches"], true);
    assert_eq!(final_report["tail_replay_verified"], true);
    let budget_after = host_b.ok(
        "run.budget",
        json!({"session_id": session, "run_id": run_a}),
    );
    let calls_after = host_b.ok(
        "agent.run.calls",
        json!({"session_id": session, "run_id": run_a}),
    );
    let outputs = host_b.ok(
        "run.outputs",
        json!({"session_id": session, "run_id": run_a}),
    );
    let instances = host_b.ok(
        "run.instances",
        json!({"session_id": session, "run_id": run_a}),
    );
    assert_eq!(
        budget_after["observation"]["model_calls"], 2,
        "only the second Model executes after recovery; report={final_report}; budget={budget_after}; calls={calls_after}; outputs={outputs}; instances={instances}"
    );
    assert_eq!(
        budget_after["observation"]["tool_calls"], 1,
        "completed Tool is not repeated"
    );
    let rows = calls_after["calls"].as_array().unwrap();
    assert_eq!(
        rows.iter().filter(|row| row["outcome"] == "action").count(),
        1,
        "fresh host executes only the remaining Model: {rows:?}"
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row["outcome"] == "observation")
            .count(),
        0,
        "the previously completed Tool has no fresh-host observation: recovered={recovered}; rows={rows:?}"
    );
    let replay = host_b.ok(
        "run.replay_existing",
        json!({"session_id": session, "run_id": run_a}),
    );
    assert_eq!(replay["matches"], true);
    assert_eq!(replay["handler_calls"], 0);

    let replayed_receipt = host_b
        .call(
            "run.r32.takeover",
            json!({"session_id": session, "run_id": run_a}),
        )
        .expect_err("consumed receipt/terminal/registered Run cannot be taken over again");
    assert!(!replayed_receipt.is_empty());
    let view =
        DurableRunStore::open_view_from_store(run_root().as_path(), &run_a).expect("final view");
    let state = verify_r32_facts(&run_a, view.facts()).expect("final facts");
    assert_eq!(state.current_owner().unwrap().owner_generation, 2);
    assert_eq!(
        state.owners.len(),
        2,
        "forged/replayed exit proofs acquire no Owner"
    );
    host_b.shutdown();
}

#[test]
fn persistent_run_admits_profile_and_retains_redacted_debug() {
    let unique = std::process::id();
    let session = format!("r33-profile-session-{unique}");
    let agent = format!("r33-profile-agent-{unique}");
    let run_id = format!("r33-profile-run-{unique}");
    let graph = harness(
        &format!("r33-profile-harness-{unique}"),
        "profile-model",
        "profile-tool",
        true,
    );
    let mut host = Host::spawn();
    let (document, instance) = create_agent(&mut host, &session, graph, &agent);
    seal_shared_profile(&mut host, &session, &instance, "profile-model", 2, 2);
    host.ok("run.prepare", json!({
        "session_id": session, "run_id": run_id, "document": document, "inputs": {"task": "obs=profile"}
    }));
    let started = host.ok(
        "run.r32.start",
        json!({"session_id": session, "run_id": run_id, "instance": instance}),
    );
    assert_eq!(started["persistent_run"], true);
    let terminal = advance_until(&mut host, &session, &run_id, None, true);
    assert_eq!(terminal["terminal"], "succeeded");
    let budget = host.ok(
        "run.budget",
        json!({"session_id": session, "run_id": run_id}),
    );
    assert_eq!(budget["observation"]["model_calls"], 2);
    assert_eq!(budget["observation"]["tool_calls"], 1);
    host.shutdown();

    let path = std::env::temp_dir().join(format!("r33-debug-redaction-{unique}"));
    let authority = R32HostAuthority::open(&path).expect("authority");
    let debug = format!("{authority:?}");
    assert!(debug.contains("[REDACTED]"));
    let secret =
        std::fs::read_to_string(path.join(".r32-host-authority.json")).expect("authority encoding");
    let secret_value: Value = serde_json::from_str(&secret).expect("authority JSON");
    let secret_text = secret_value["secret_hex"].as_str().expect("secret field");
    assert!(
        !debug.contains(secret_text),
        "Debug must not disclose the authority secret"
    );
    let _ = std::fs::remove_dir_all(&path);
}

#[test]
fn live_agent_session_rejects_same_run_input_and_preserves_followup_order() {
    let unique = std::process::id();
    let session = format!("r33-followup-session-{unique}");
    let agent = format!("r33-followup-agent-{unique}");
    let graph = harness(
        &format!("r33-followup-harness-{unique}"),
        "followup-model",
        "followup-tool",
        true,
    );
    let mut host = Host::spawn();
    let (_document, instance) = create_agent(&mut host, &session, graph, &agent);
    let opened = host.ok(
        "agent.session.open",
        json!({"session_id": session, "instance": instance, "name": "long-lived"}),
    );
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();
    host.ok("agent.task.submit", json!({
        "session_id": session, "agent_session": agent_session, "task": "obs=old-marker", "run_id": "r33-first"
    }));
    let conversation_before = host.ok(
        "agent.conversation",
        json!({"session_id": session, "agent_session": agent_session}),
    );
    let rejected = host.call("agent.task.resume", json!({
        "session_id": session, "agent_session": agent_session, "run_id": "r33-first", "input": "new-input-must-not-mutate", "max_turns": 8
    })).expect_err("same-Run user input is forbidden");
    assert!(rejected.contains("BLOCKED_USE_FOLLOWUP_RUN"), "{rejected}");
    let conversation_after = host.ok(
        "agent.conversation",
        json!({"session_id": session, "agent_session": agent_session}),
    );
    assert_eq!(conversation_after, conversation_before);

    for _ in 0..64 {
        let progress = host.ok("agent.task.advance", json!({
            "session_id": session, "agent_session": agent_session, "run_id": "r33-first", "max_turns": 8
        }));
        if progress["terminal"].is_string() {
            break;
        }
    }
    let old_report = host.ok(
        "agent.run.report",
        json!({"session_id": session, "run_id": "r33-first"}),
    );
    assert_eq!(old_report["workflow_outcome"], "succeeded");
    let followup = host.ok(
        "agent.task.followup",
        json!({
            "session_id": session,
            "agent_session": agent_session,
            "task": "obs=followup-marker",
            "prior_run_id": "r33-first",
            "run_id": "r33-second",
            "transcript_window": 8
        }),
    );
    assert_eq!(followup["run_id"], "r33-second");
    assert_eq!(followup["continuation"], "new_run_snapshot");
    assert_eq!(followup["snapshot"]["prior_run_id"], "r33-first");
    assert!(
        followup["snapshot"]["bound_input"]
            .as_str()
            .unwrap()
            .contains("old-marker")
    );
    let old_report_after = host.ok(
        "agent.run.report",
        json!({"session_id": session, "run_id": "r33-first"}),
    );
    assert_eq!(
        old_report_after, old_report,
        "Followup never changes old Run facts or inputs"
    );
    for _ in 0..64 {
        let progress = host.ok("agent.task.advance", json!({
            "session_id": session, "agent_session": agent_session, "run_id": "r33-second", "max_turns": 8
        }));
        if progress["terminal"].is_string() {
            break;
        }
    }
    let management = host.ok("agent.management.view", json!({"session_id": session}));
    assert_eq!(
        management["sessions"][0]["task_order"],
        json!(["r33-first", "r33-second"])
    );
    assert_eq!(
        management["sessions"][0]["session_persistence"],
        "NOT_ENABLED"
    );
    let rows = management["sessions"][0]["task_rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|row| row["projection"] == "Terminal" && row["waiting_for_input"] == false)
    );
    assert_eq!(rows[1]["input_snapshot"]["prior_run_id"], "r33-first");
    let closed = host.ok(
        "agent.session.close",
        json!({"session_id": session, "agent_session": agent_session}),
    );
    assert_eq!(closed["reopen"], "BLOCKED_PENDING_OWNER_ADMISSION");
    let after_close = host.call("agent.task.submit", json!({
        "session_id": session, "agent_session": agent_session, "task": "obs=closed", "run_id": "r33-closed"
    })).expect_err("closed AgentSession rejects new work");
    assert!(
        after_close.starts_with("agent_session_closed:"),
        "{after_close}"
    );
    host.shutdown();
}

#[test]
fn original_session_recovers_with_shared_profile_and_followup_budget_closure() {
    let unique = std::process::id();
    let outer = format!("r33-original-session-{unique}");
    let agent = format!("r33-profiled-agent-{unique}");
    let run_id = format!("r33-original-run-{unique}");
    let graph = harness(
        &format!("r33-profiled-harness-{unique}"),
        "profiled-model",
        "profiled-tool",
        true,
    );
    let mut host_a = Host::spawn();
    let (_document, instance) = create_agent(&mut host_a, &outer, graph.clone(), &agent);
    let profile_digest =
        seal_shared_profile(&mut host_a, &outer, &instance, "profiled-model", 4, 4);
    let opened = host_a.ok(
        "agent.session.open",
        json!({
            "session_id": outer, "instance": instance, "name": "original", "persistent": true
        }),
    );
    assert_eq!(opened["reopenable"], true);
    let agent_session = opened["agent_session_id"].as_str().unwrap().to_owned();
    host_a.ok("agent.task.submit", json!({
        "session_id": outer, "agent_session": agent_session, "task": "obs=original-alpha", "run_id": run_id
    }));
    let midway = advance_agent_until(&mut host_a, &outer, &agent_session, &run_id, Some(2), false);
    assert_eq!(midway["effect_fact_counts"]["receipt"], 2);
    let conversation_before = host_a.ok(
        "agent.conversation",
        json!({
            "session_id": outer, "agent_session": agent_session
        }),
    );
    let memory = host_a.ok(
        "memory.snapshot.seal",
        json!({
            "session_id": outer,
            "asset": "mem-base",
            "source": "run_input",
            "version": "1",
            "scope": format!("session:{outer}"),
            "capacity": 4,
            "entries": {"topic": "alpha-first"}
        }),
    );
    let memory_identity = memory["identity"]["identity_digest"]
        .as_str()
        .unwrap()
        .to_owned();
    let hibernated = host_a.ok(
        "agent.session.hibernate",
        json!({
            "session_id": outer, "agent_session": agent_session
        }),
    );
    assert_eq!(hibernated["cancelled"], false);
    assert_eq!(
        hibernated["safe_point"],
        "committed_owner_release_no_active_resources"
    );
    host_a.shutdown();
    let authority = R32HostAuthority::open(approved_root().as_path()).expect("authority");
    let (owner, release) = current_owner_and_release(&run_id);
    authority
        .observe_child_exit(run_root().as_path(), &owner, &release, &mut host_a.child)
        .expect("real original Session host exit");

    let mut host_b = Host::spawn();
    host_b.ok("session.create", json!({"session_id": outer}));
    let restored_instance = recreate_agent(&mut host_b, &outer, graph, &agent);
    assert_eq!(restored_instance, instance);
    let restored_profile = seal_shared_profile(
        &mut host_b,
        &outer,
        &restored_instance,
        "profiled-model",
        4,
        4,
    );
    assert_eq!(restored_profile, profile_digest);
    let scope = fact_digest(&format!(
        "agentflow.r33.outer\u{1f}{outer}\u{1f}studio-default-project"
    ));
    let budget_dir = approved_root()
        .as_path()
        .join("profile-budgets")
        .join(scope);
    let latest_budget = latest_revision_path(&budget_dir);
    let withheld = approved_root()
        .as_path()
        .join(format!(".r33-withheld-budget-{unique}"));
    std::fs::rename(&latest_budget, &withheld).expect("withhold only this scope's latest budget");
    let stale = host_b
        .call(
            "agent.session.reopen",
            json!({
                "session_id": outer, "instance": restored_instance, "name": "original"
            }),
        )
        .expect_err("an older available ledger cannot satisfy the Session's exact revision");
    assert!(
        stale.starts_with("persistent_budget_revision_mismatch:"),
        "{stale}"
    );
    std::fs::rename(&withheld, &latest_budget).expect("restore exact verified budget revision");
    let reopened = host_b.ok(
        "agent.session.reopen",
        json!({
            "session_id": outer, "instance": restored_instance, "name": "original"
        }),
    );
    assert_eq!(reopened["original_session"], true);
    assert_eq!(reopened["agent_session_id"], agent_session);
    assert_eq!(
        reopened["nonterminal_pending_recovery"],
        json!([run_id.clone()])
    );
    let conversation_after = host_b.ok(
        "agent.conversation",
        json!({
            "session_id": outer, "agent_session": agent_session
        }),
    );
    assert_eq!(conversation_after, conversation_before);
    let management = host_b.ok("agent.management.view", json!({"session_id": outer}));
    assert_eq!(
        management["sessions"][0]["task_order"],
        json!([run_id.clone()])
    );
    assert_eq!(management["sessions"][0]["persistent"], true);
    assert_eq!(management["sessions"][0]["reopenable"], true);
    let memory_after = host_b.ok(
        "memory.snapshot.get",
        json!({
            "session_id": outer, "asset": "mem-base"
        }),
    );
    assert_eq!(memory_after["identity"]["identity_digest"], memory_identity);

    let recovered = host_b.ok(
        "agent.task.recover",
        json!({
            "session_id": outer, "agent_session": agent_session, "run_id": run_id
        }),
    );
    assert_eq!(recovered["same_original_session"], true);
    assert_eq!(recovered["new_run_created"], false);
    assert_eq!(recovered["owner_generation"], 2);
    let original_final =
        advance_agent_until(&mut host_b, &outer, &agent_session, &run_id, None, true);
    assert_eq!(original_final["workflow_outcome"], "succeeded");
    let budget = host_b.ok("studio.effect.host", json!({"session_id": outer}));
    assert_eq!(budget["profile_budget"]["model_calls"][&profile_digest], 2);
    let original_replay = host_b.ok(
        "agent.run.replay_existing",
        json!({
            "session_id": outer, "run_id": run_id
        }),
    );
    assert_eq!(original_replay["handler_calls"], 0);
    assert_eq!(original_replay["matches"], true);

    let old_before_followup = host_b.ok(
        "agent.run.report",
        json!({
            "session_id": outer, "run_id": run_id
        }),
    );
    let followup = host_b.ok(
        "agent.task.followup",
        json!({
            "session_id": outer,
            "agent_session": agent_session,
            "task": "obs=original-followup",
            "prior_run_id": run_id,
            "run_id": format!("{run_id}-followup"),
            "transcript_window": 8
        }),
    );
    let followup_id = followup["run_id"].as_str().unwrap().to_owned();
    assert_eq!(followup["snapshot"]["prior_run_id"], run_id);
    assert_eq!(
        followup["snapshot"]["memory_versions"]["mem-base"],
        memory_identity
    );
    let old_after_followup = host_b.ok(
        "agent.run.report",
        json!({
            "session_id": outer, "run_id": run_id
        }),
    );
    assert_eq!(old_after_followup, old_before_followup);
    let followup_final = advance_agent_until(
        &mut host_b,
        &outer,
        &agent_session,
        &followup_id,
        None,
        true,
    );
    assert_eq!(followup_final["workflow_outcome"], "succeeded");
    let budget = host_b.ok("studio.effect.host", json!({"session_id": outer}));
    assert_eq!(budget["profile_budget"]["model_calls"][&profile_digest], 4);

    // A further Followup is legal, but its first Model is refused before any
    // actual business call because the shared Profile remains at 4/4.
    let over_id = format!("{run_id}-over-budget");
    host_b.ok(
        "agent.task.followup",
        json!({
            "session_id": outer,
            "agent_session": agent_session,
            "task": "obs=over-budget",
            "prior_run_id": followup_id,
            "run_id": over_id,
            "transcript_window": 8
        }),
    );
    let over = advance_agent_until(&mut host_b, &outer, &agent_session, &over_id, None, true);
    assert_eq!(over["workflow_outcome"], "failed");
    let calls = host_b.ok(
        "agent.run.calls",
        json!({"session_id": outer, "run_id": over_id}),
    );
    let rows = calls["calls"].as_array().unwrap();
    assert!(
        !rows.is_empty(),
        "pre-call Profile refusal evidence must exist"
    );
    assert!(
        rows.iter()
            .all(|row| row["outcome"] != "action" && row["outcome"] != "observation")
    );
    let budget = host_b.ok("studio.effect.host", json!({"session_id": outer}));
    assert_eq!(budget["profile_budget"]["model_calls"][&profile_digest], 4);
    let management = host_b.ok("agent.management.view", json!({"session_id": outer}));
    assert_eq!(
        management["sessions"][0]["task_order"],
        json!([run_id, followup_id, over_id])
    );
    host_b.shutdown();
}

fn register_workflow_agent(
    host: &mut Host,
    session: &str,
    workflow: &Value,
    agent: &str,
    create_session: bool,
) -> String {
    if create_session {
        host.ok("session.create", json!({"session_id": session}));
    }
    host.ok("agent.registry.bootstrap", json!({"session_id": session}));
    host.ok(
        "studio.effect.enable",
        json!({
            "session_id": session, "mode": "automatic", "capacity": 4
        }),
    );
    host.ok("studio.worker.enable", json!({"session_id": session}));
    let mut tool_pins = serde_json::Map::new();
    for component in workflow["components"]
        .as_array()
        .expect("workflow components")
        .iter()
        .filter(|component| component["role"] == "tool")
    {
        let name = component["name"].as_str().unwrap().to_owned();
        let defined = host.ok("extension.tool.define", json!({
            "session_id": session,
            "tool": {
                "format": "agentflow.tool-definition.experimental",
                "tool_id": name,
                "version": "1.0.0",
                "implementation_id": "echo",
                "implementation_version": "1.0.0",
                "params": [
                    {"name": "obs", "value_type": "string", "required": true, "max_bytes": 65536}
                ],
                "returns": {"value_type": "string", "max_bytes": 65536},
                "capabilities": ["tool_invocation"],
                "side_effect": "pure",
                "max_request_bytes": 65536,
                "host_binding": "in-process-worker",
                "failure_types": []
            }
        }));
        tool_pins.insert(
            name.clone(),
            json!({
                "tool_id": name,
                "version": "1.0.0",
                "definition_digest": defined["definition_digest"],
            }),
        );
    }
    let capabilities = workflow["components"]
        .as_array()
        .expect("workflow components")
        .iter()
        .map(|component| component["name"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    let bindings = workflow["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|component| {
            json!({
                "component": component["name"],
                "adapter_id": if component["role"] == "agent" { "react-model" } else { "echo" },
                "role": component["role"],
            })
        })
        .collect::<Vec<_>>();
    host.ok(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": agent,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": workflow,
            "bindings": bindings,
            "capabilities": capabilities,
            "tool_pins": tool_pins,
        }),
    );
    host.ok(
        "agent.instantiate",
        json!({
            "session_id": session,
            "definition": agent,
            "version": "1.0.0",
            "name": "persistent-primary",
        }),
    )["instance_id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn skill_session_reopens_and_recovers_with_exact_turn_usage() {
    let unique = std::process::id();
    let outer = format!("r33-skill-session-{unique}");
    let agent = format!("r33-skill-agent-{unique}");
    let run_id = format!("r33-skill-run-{unique}");
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/round26-skill-reuse.workflow.json");
    let mut workflow: Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    workflow["name"] = json!(format!("r33-user-skill-workflow-{unique}"));

    let mut host_a = Host::spawn();
    let instance = register_workflow_agent(&mut host_a, &outer, &workflow, &agent, true);
    let agent_session = host_a.ok(
        "agent.session.open",
        json!({
            "session_id": outer, "instance": instance, "name": "skill-original", "persistent": true
        }),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    host_a.ok("agent.task.submit", json!({
        "session_id": outer, "agent_session": agent_session, "task": "obs=skill-alpha", "run_id": run_id
    }));
    let midway = advance_agent_until(&mut host_a, &outer, &agent_session, &run_id, Some(2), false);
    assert_eq!(midway["effect_fact_counts"]["receipt"], 2);
    let before = host_a.ok(
        "agent.task.observation",
        json!({
            "session_id": outer, "agent_session": agent_session, "run_id": run_id
        }),
    );
    assert!(!before["skill_turn_usage"].as_object().unwrap().is_empty());
    assert!(
        !before["skill_occurrence_turn_usage"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    host_a.ok(
        "agent.session.hibernate",
        json!({
            "session_id": outer, "agent_session": agent_session
        }),
    );
    host_a.shutdown();
    let authority = R32HostAuthority::open(approved_root().as_path()).expect("authority");
    let (owner, release) = current_owner_and_release(&run_id);
    authority
        .observe_child_exit(run_root().as_path(), &owner, &release, &mut host_a.child)
        .expect("real Skill host exit");

    let mut host_b = Host::spawn();
    host_b.ok("session.create", json!({"session_id": outer}));
    let restored = register_workflow_agent(&mut host_b, &outer, &workflow, &agent, false);
    assert_eq!(restored, instance);
    let reopened = host_b.ok(
        "agent.session.reopen",
        json!({
            "session_id": outer, "instance": restored, "name": "skill-original"
        }),
    );
    assert_eq!(reopened["original_session"], true);
    host_b.ok(
        "agent.task.recover",
        json!({
            "session_id": outer, "agent_session": agent_session, "run_id": run_id
        }),
    );
    let after = host_b.ok(
        "agent.task.observation",
        json!({
            "session_id": outer, "agent_session": agent_session, "run_id": run_id
        }),
    );
    assert_eq!(after["skill_turn_usage"], before["skill_turn_usage"]);
    assert_eq!(
        after["skill_occurrence_turn_usage"],
        before["skill_occurrence_turn_usage"]
    );
    let final_report =
        advance_agent_until(&mut host_b, &outer, &agent_session, &run_id, None, true);
    assert_eq!(final_report["workflow_outcome"], "succeeded");
    let budget = host_b.ok("run.budget", json!({"session_id": outer, "run_id": run_id}));
    assert_eq!(budget["observation"]["model_calls"], 2);
    assert_eq!(budget["observation"]["tool_calls"], 2);
    let skills = host_b.ok(
        "skill.occurrences",
        json!({"session_id": outer, "run_id": run_id}),
    );
    assert_eq!(skills["skills"].as_array().unwrap().len(), 2);
    assert!(
        skills["skills"].as_array().unwrap().iter().all(|skill| {
            skill["instances"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["outcome"] == "succeeded")
        }),
        "Skill occurrence evidence: {skills}"
    );
    let replay = host_b.ok(
        "agent.run.replay_existing",
        json!({
            "session_id": outer, "run_id": run_id
        }),
    );
    assert_eq!(replay["handler_calls"], 0);
    assert_eq!(replay["matches"], true);
    host_b.shutdown();
}

#[test]
fn authoring_project_identity_scopes_persistent_workspace_state() {
    let unique = std::process::id();
    let root = std::env::temp_dir().join(format!("agentflow-r33-project-context-{unique}"));
    std::fs::create_dir_all(&root).expect("create isolated project root");
    let mut manager = SessionManager::load().expect("manager");
    manager.set_project_root(&root).expect("project root");
    let mut sequence = 0u64;
    let mut call = |op: &str, params: Value| -> Result<Value, String> {
        sequence += 1;
        let response = manager.dispatch(&json!({
            "request_id": format!("r33-project-context-{sequence}"),
            "op": op,
            "params": params,
        }));
        if response["ok"] == true {
            Ok(response["data"].clone())
        } else {
            Err(format!(
                "{}: {}",
                response["error"]["code"].as_str().unwrap_or("unknown"),
                response["error"]["message"].as_str().unwrap_or("")
            ))
        }
    };
    call("session.create", json!({"session_id": "studio-session"})).expect("outer Session");
    let project_a = format!("r33-project-a-{unique}");
    let project_b = format!("r33-project-b-{unique}");
    call(
        "studio.project.create",
        json!({"session_id": "studio-session", "name": project_a}),
    )
    .expect("create first Authoring Project");
    let selected = call("session.get", json!({"session_id": "studio-session"}))
        .expect("read selected project");
    assert_eq!(selected["project_id"], project_a);

    let agent = format!("r33-project-context-agent-{unique}");
    let graph = harness(
        &format!("r33-project-context-harness-{unique}"),
        "project-model",
        "project-tool",
        true,
    );
    call(
        "agent.registry.bootstrap",
        json!({"session_id": "studio-session"}),
    )
    .expect("Adapter registry");
    let assembled = call(
        "studio.harness.assemble",
        json!({"session_id": "studio-session", "document": graph}),
    )
    .expect("assemble user graph");
    call(
        "agent.definition.register",
        json!({
            "session_id": "studio-session", "id": agent, "version": "1.0.0",
            "task_input": "task", "result_output": "answer",
            "document": assembled["document"], "bindings": bindings(&assembled),
            "capabilities": ["local-deterministic"],
        }),
    )
    .expect("register exact Agent definition");
    call(
        "agent.instantiate",
        json!({"session_id": "studio-session", "definition": agent, "version": "1.0.0", "name": "primary"}),
    )
    .expect("materialize an existing project Instance");
    let switched = call(
        "studio.project.create",
        json!({"session_id": "studio-session", "name": project_b}),
    )
    .expect_err("an existing Instance prevents a silent project/budget switch");
    assert!(
        switched.starts_with("project_context_switch_rejected:"),
        "{switched}"
    );
    let durable_switch = call(
        "run.durable.enable",
        json!({"session_id": "studio-session", "project_id": project_b}),
    )
    .expect_err("durable enablement must use the same Project context guard");
    assert!(
        durable_switch.starts_with("project_context_switch_rejected:"),
        "{durable_switch}"
    );
    let retained = call("session.get", json!({"session_id": "studio-session"}))
        .expect("read retained project");
    assert_eq!(retained["project_id"], project_a);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn persistent_sessions_enforce_ownership_and_recovery_gates() {
    let unique = std::process::id();
    let outer = format!("r33-isolated-sessions-{unique}");
    let agent = format!("r33-isolated-agent-{unique}");
    let run_a = format!("r33-isolated-run-a-{unique}");
    let run_b = format!("r33-isolated-run-b-{unique}");
    let graph = harness(
        &format!("r33-isolated-harness-{unique}"),
        "isolated-model",
        "isolated-tool",
        true,
    );
    let mut host = Host::spawn();
    let (_document, instance) = create_agent(&mut host, &outer, graph, &agent);
    let session_a = host.ok(
        "agent.session.open",
        json!({"session_id": outer, "instance": instance, "name": "one", "persistent": true}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let session_b = host.ok(
        "agent.session.open",
        json!({"session_id": outer, "instance": instance, "name": "two", "persistent": true}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    host.ok(
        "agent.task.submit",
        json!({
            "session_id": outer, "agent_session": session_a, "task": "obs=one", "run_id": run_a
        }),
    );
    host.ok(
        "agent.task.submit",
        json!({
            "session_id": outer, "agent_session": session_b, "task": "obs=two", "run_id": run_b
        }),
    );
    let status_before = host.ok(
        "run.r32.status",
        json!({"session_id": outer, "run_id": run_b}),
    );
    let conversation_before = host.ok(
        "agent.conversation",
        json!({"session_id": outer, "agent_session": session_a}),
    );
    for op in ["agent.task.advance", "agent.task.cancel"] {
        let error = host
            .call(
                op,
                json!({
                    "session_id": outer, "agent_session": session_a, "run_id": run_b,
                    "max_turns": 1
                }),
            )
            .expect_err("a foreign AgentSession Run must not execute or cancel");
        assert!(error.starts_with("agent_task_unknown:"), "{op}: {error}");
    }
    assert_eq!(
        host.ok(
            "run.r32.status",
            json!({"session_id": outer, "run_id": run_b})
        ),
        status_before,
        "foreign advance/cancel changed the other Session's Run"
    );
    assert_eq!(
        host.ok(
            "agent.conversation",
            json!({"session_id": outer, "agent_session": session_a})
        ),
        conversation_before,
        "foreign advance/cancel polluted the claimed Session"
    );

    let active_reopen = host
        .call(
            "agent.session.reopen",
            json!({"session_id": outer, "instance": instance, "name": "one"}),
        )
        .expect_err("an active Session cannot reset itself from a projection");
    assert!(
        active_reopen.starts_with("persistent_session_reopen_active:"),
        "{active_reopen}"
    );
    advance_agent_until(&mut host, &outer, &session_a, &run_a, Some(2), false);
    host.ok(
        "agent.session.hibernate",
        json!({"session_id": outer, "agent_session": session_a}),
    );
    let closed = host
        .call(
            "agent.task.advance",
            json!({"session_id": outer, "agent_session": session_a, "run_id": run_a, "max_turns": 1}),
        )
        .expect_err("hibernated Session rejects advance");
    assert!(closed.starts_with("agent_session_closed:"), "{closed}");
    let reopened = host.ok(
        "agent.session.reopen",
        json!({"session_id": outer, "instance": instance, "name": "one"}),
    );
    assert_eq!(reopened["agent_session_id"], session_a);
    for op in ["agent.task.advance", "agent.task.cancel"] {
        let error = host
            .call(
                op,
                json!({
                    "session_id": outer, "agent_session": session_a, "run_id": run_a,
                    "max_turns": 1
                }),
            )
            .expect_err("reopened Run must wait for explicit recovery");
        assert!(
            error.starts_with("agent_task_recovery_required:"),
            "{op}: {error}"
        );
    }
    host.shutdown();
    assert!(
        host.child
            .wait()
            .expect("reap isolated Session host")
            .success()
    );
}

#[test]
fn persistent_close_records_cancelled_terminal_and_reopens_read_only() {
    let unique = std::process::id();
    let outer = format!("r33-close-session-{unique}");
    let agent = format!("r33-close-agent-{unique}");
    let run_id = format!("r33-close-run-{unique}");
    let graph = harness(
        &format!("r33-close-harness-{unique}"),
        "close-model",
        "close-tool",
        true,
    );
    let mut host_a = Host::spawn();
    let (_document, instance) = create_agent(&mut host_a, &outer, graph.clone(), &agent);
    let agent_session = host_a.ok(
        "agent.session.open",
        json!({"session_id": outer, "instance": instance, "name": "close-original", "persistent": true}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    host_a.ok("agent.task.submit", json!({
        "session_id": outer, "agent_session": agent_session, "task": "obs=cancel", "run_id": run_id
    }));
    let closed = host_a.ok(
        "agent.session.close",
        json!({"session_id": outer, "agent_session": agent_session}),
    );
    assert_eq!(closed["reopen"], "agent.session.reopen");
    let management = host_a.ok("agent.management.view", json!({"session_id": outer}));
    let task = &management["sessions"][0]["task_rows"][0];
    assert_eq!(task["terminal"], "cancelled");
    assert_eq!(task["task_status"], "terminal");
    host_a.shutdown();
    let authority = R32HostAuthority::open(approved_root().as_path()).expect("authority");
    let (owner, release) = current_owner_and_release(&run_id);
    authority
        .observe_child_exit(run_root().as_path(), &owner, &release, &mut host_a.child)
        .expect("real closed Session host exit");

    let mut host_b = Host::spawn();
    host_b.ok("session.create", json!({"session_id": outer}));
    let restored_instance = recreate_agent(&mut host_b, &outer, graph, &agent);
    let reopened = host_b.ok(
        "agent.session.reopen",
        json!({"session_id": outer, "instance": restored_instance, "name": "close-original"}),
    );
    assert_eq!(reopened["terminal_runs_restored_read_only"], 1);
    assert_eq!(reopened["nonterminal_pending_recovery"], json!([]));
    let management = host_b.ok("agent.management.view", json!({"session_id": outer}));
    assert_eq!(
        management["sessions"][0]["task_rows"][0]["terminal"],
        "cancelled"
    );
    let replay = host_b.ok(
        "agent.run.replay_existing",
        json!({"session_id": outer, "run_id": run_id}),
    );
    assert_eq!(replay["handler_calls"], 0);
    assert_eq!(replay["matches"], true);
    host_b.shutdown();
    assert!(host_b.child.wait().expect("reap read-only host").success());
}

#[test]
fn proposal_and_interaction_projections_preserve_one_shot_consumption() {
    let unique = std::process::id();
    let interaction_harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r33-interaction-source-{unique}"), "version": "1.0.0", "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "ask", "kind": "context", "component": "interaction-request", "behavior": "interaction_request", "prefix": "kind=approval_request;input=decision", "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["ask"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "ask", "to_port": "in"}]
    });
    let assembled =
        af_composition::user_harness::assemble_user_harness(&interaction_harness.to_string())
            .expect("assemble actual Interaction source");
    let workflow = af_composition::WorkflowDocument::parse(&assembled.assembly.to_workflow_json())
        .expect("Interaction workflow");
    let mut runtime = af_composition::AgentRuntime::new(
        af_composition::CompileWorld::load().expect("world"),
        af_composition::AdapterRegistry::new(),
    );
    runtime
        .register_definition(
            af_composition::AgentDefinition::new(
                "interaction-source",
                "1.0.0",
                workflow,
                "task",
                "answer",
                vec![],
                vec![],
            )
            .expect("Interaction definition"),
        )
        .expect("register Interaction definition");
    let instance = runtime
        .instantiate("interaction-source", "1.0.0", "primary")
        .expect("Interaction instance");
    let agent_session = runtime
        .open_session(&instance, "interaction-original")
        .expect("source AgentSession");
    runtime
        .submit_task(&agent_session, "approve?", Some("interaction-source-run"))
        .expect("submit Interaction source");
    runtime
        .run_task_to_terminal(&agent_session, "interaction-source-run", 8)
        .expect("execute Interaction source");
    let source_report = runtime
        .repository()
        .report("interaction-source-run")
        .expect("source report")
        .clone();
    let source = source_report
        .invocations
        .iter()
        .find(|row| row.node_id == "ask")
        .expect("actual ask invocation");
    let mut interactions = af_composition::InteractionManager::default();
    let request = interactions
        .register(
            &runtime,
            &agent_session,
            &source_report,
            "ask",
            &source.occurrence,
        )
        .expect("bind actual AFINT1 output");
    let interaction_id = request.interaction_id();
    interactions
        .resolve(
            &runtime,
            &agent_session,
            &interaction_id,
            af_composition::InteractionInput::Decision(
                af_composition::InteractionDecision::Approve,
            ),
        )
        .expect("accept actual Interaction");
    let consumed = interactions
        .consume_followup(
            &mut runtime,
            &agent_session,
            &interaction_id,
            4,
            Some("interaction-followup-one"),
        )
        .expect("consume once into a new Run");
    assert_eq!(consumed.0, "interaction-followup-one");

    let mut entries = BTreeMap::new();
    entries.insert("topic".to_owned(), "alpha-first".to_owned());
    let base =
        af_composition::context_compose::seal_snapshot("run_input", "1", "session:s1", 4, entries)
            .expect("base AFMEM1");
    let proposal_harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r33-proposal-source-{unique}"), "version": "1.0.0", "root": "main",
        "nodes": [
            {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
            {"id": "read", "kind": "context", "component": "mem-read", "behavior": "memory_read", "prefix": format!("key=topic;scope=session:s1;identity={}", base.identity().identity_digest), "version": "1.0.0"},
            {"id": "proposal", "kind": "context", "component": "mem-proposal", "behavior": "memory_propose", "prefix": format!("key=topic;scope=session:s1;identity={};next_version=2", base.identity().identity_digest), "version": "1.0.0"},
            {"id": "main", "kind": "sequence", "children": ["read", "proposal"]}
        ],
        "edges": [
            {"from": "snap", "from_port": "out", "to": "read", "to_port": "in"},
            {"from": "read", "from_port": "out", "to": "proposal", "to_port": "in"},
            {"from": "snap", "from_port": "out", "to": "proposal", "to_port": "context"}
        ]
    });
    let assembled =
        af_composition::user_harness::assemble_user_harness(&proposal_harness.to_string())
            .expect("assemble actual Proposal source");
    let workflow = af_composition::WorkflowDocument::parse(&assembled.assembly.to_workflow_json())
        .expect("Proposal workflow");
    let mut repository = af_composition::RunRepository::new(
        af_composition::CompileWorld::load().expect("Proposal world"),
    );
    let proposal_run = repository
        .run_document(
            &workflow,
            &BTreeMap::from([(
                "snap".to_owned(),
                af_composition::context_compose::snapshot_text(&base),
            )]),
            Some("proposal-source-run"),
        )
        .expect("execute real memory-propose output");
    let proposal_report = repository
        .report(&proposal_run.run_id)
        .expect("Proposal report");
    let proposal_output = proposal_report
        .outputs
        .iter()
        .find(|output| output.node_id == "proposal")
        .expect("Reducer-bound Proposal output");
    let proposal =
        af_composition::context_compose::bind_proposal_output(proposal_report, proposal_output)
            .expect("bind actual AFPROP1 output");
    let mut proposal_book = af_composition::MemoryProposalBook::default();
    proposal_book
        .register_snapshot(&base)
        .expect("register base");
    let accepted = proposal_book
        .resolve(&base, &proposal, af_composition::ProposalDecision::Accept)
        .expect("accept Proposal once");
    assert_eq!(
        accepted.status,
        af_composition::ProposalResolutionStatus::Accepted
    );

    let mut memory_assets = BTreeMap::new();
    memory_assets.insert("mem-base".to_owned(), base.clone());
    memory_assets.insert("mem-next".to_owned(), accepted.snapshot.clone());
    let environment = af_composition::persistent_session::SessionEnvironment {
        memory_assets,
        memory_proposal_book: proposal_book,
        memory_proposals: BTreeMap::from([(proposal.binding_id(), proposal.clone())]),
        interactions,
    };
    let mut record = runtime
        .session(&agent_session)
        .expect("source Session")
        .clone();
    record.persistent = true;
    record.reopenable = true;
    record.memory_versions = environment
        .memory_assets
        .iter()
        .map(|(handle, snapshot)| (handle.clone(), snapshot.identity().identity_digest))
        .collect();
    let outer = format!("r33-projection-session-{unique}");
    let project = format!("r33-projection-project-{unique}");
    let store = af_composition::SessionProjectionStore::open(approved_root().as_path())
        .expect("authorized projection Store");
    store
        .save_session(&record, &outer, &project, &environment)
        .expect("save consumed Interaction and accepted Proposal");
    let (_restored_record, mut restored) = store
        .latest_session(&outer, &project, &record.session_id)
        .expect("load projection")
        .expect("saved projection");
    assert_eq!(
        restored
            .interactions
            .request(&interaction_id)
            .unwrap()
            .state,
        af_composition::InteractionRequestState::Consumed
    );
    let task_count = runtime.session(&agent_session).unwrap().tasks.len();
    let duplicate = restored
        .interactions
        .consume_followup(
            &mut runtime,
            &agent_session,
            &interaction_id,
            4,
            Some("interaction-followup-two"),
        )
        .expect_err("a restored consumed Interaction cannot mint another Run");
    assert_eq!(duplicate.code(), "interaction_request_closed");
    assert_eq!(
        runtime.session(&agent_session).unwrap().tasks.len(),
        task_count
    );

    let mut restored_proposals = restored.memory_proposals;
    let restored_proposal = restored_proposals
        .remove(&proposal.binding_id())
        .expect("restored Proposal");
    let duplicate = restored
        .memory_proposal_book
        .clone()
        .resolve(
            &base,
            &restored_proposal,
            af_composition::ProposalDecision::Accept,
        )
        .expect("idempotent accepted decision");
    assert_eq!(
        duplicate.status,
        af_composition::ProposalResolutionStatus::Duplicate
    );
    assert_eq!(duplicate.snapshot.identity(), accepted.snapshot.identity());
    let conflict = restored
        .memory_proposal_book
        .clone()
        .resolve(
            &base,
            &restored_proposal,
            af_composition::ProposalDecision::Reject,
        )
        .expect_err("restored Proposal rejects a conflicting second decision");
    assert_eq!(conflict.code(), "memory_proposal_conflict");
}

#[test]
fn sequential_original_sessions_migrate_to_verified_newer_shared_budget() {
    let unique = std::process::id();
    let outer = format!("r33-sequential-sessions-{unique}");
    let agent = format!("r33-sequential-agent-{unique}");
    let direct_run = format!("r33-sequential-direct-{unique}");
    let session_run_b = format!("r33-sequential-b-run-{unique}");
    let graph = harness(
        &format!("r33-sequential-harness-{unique}"),
        "sequential-model",
        "sequential-tool",
        true,
    );
    let mut host_a = Host::spawn();
    let (document, instance) = create_agent(&mut host_a, &outer, graph.clone(), &agent);
    let profile_digest =
        seal_shared_profile(&mut host_a, &outer, &instance, "sequential-model", 4, 4);
    let session_a = host_a.ok(
        "agent.session.open",
        json!({"session_id": outer, "instance": instance, "name": "a", "persistent": true}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let session_b = host_a.ok(
        "agent.session.open",
        json!({"session_id": outer, "instance": instance, "name": "b", "persistent": true}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    host_a.ok("agent.task.submit", json!({
        "session_id": outer, "agent_session": session_b, "task": "obs=sequential-b", "run_id": session_run_b
    }));
    let terminal_b =
        advance_agent_until(&mut host_a, &outer, &session_b, &session_run_b, None, true);
    assert_eq!(terminal_b["workflow_outcome"], "succeeded");
    for agent_session in [&session_a, &session_b] {
        host_a.ok(
            "agent.session.hibernate",
            json!({"session_id": outer, "agent_session": agent_session}),
        );
    }
    host_a.shutdown();
    assert!(
        host_a
            .child
            .wait()
            .expect("reap initial Session host")
            .success()
    );

    let mut host_b = Host::spawn();
    host_b.ok("session.create", json!({"session_id": outer}));
    let restored = recreate_agent(&mut host_b, &outer, graph.clone(), &agent);
    assert_eq!(
        seal_shared_profile(&mut host_b, &outer, &restored, "sequential-model", 4, 4),
        profile_digest
    );
    let reopened_a = host_b.ok(
        "agent.session.reopen",
        json!({"session_id": outer, "instance": restored, "name": "a"}),
    );
    assert_eq!(reopened_a["agent_session_id"], session_a);
    prepare(
        &mut host_b,
        &outer,
        &document,
        &direct_run,
        "obs=sequential-direct",
        &restored,
    );
    let terminal = advance_until(&mut host_b, &outer, &direct_run, None, true);
    assert_eq!(terminal["terminal"], "succeeded");
    host_b.ok(
        "run.r32.close",
        json!({"session_id": outer, "run_id": direct_run}),
    );
    host_b.shutdown();
    let authority = R32HostAuthority::open(approved_root().as_path()).expect("authority");
    let (owner, release) = current_owner_and_release(&direct_run);
    authority
        .observe_child_exit(run_root().as_path(), &owner, &release, &mut host_b.child)
        .expect("real direct-Run host exit");

    // B was never loaded while the direct Run advanced. Its exact old revision
    // remains available, while the newer current ledger carries real consumption.
    let mut host_c = Host::spawn();
    host_c.ok("session.create", json!({"session_id": outer}));
    let restored = recreate_agent(&mut host_c, &outer, graph, &agent);
    assert_eq!(
        seal_shared_profile(&mut host_c, &outer, &restored, "sequential-model", 4, 4),
        profile_digest
    );
    let reopened_b = host_c.ok(
        "agent.session.reopen",
        json!({"session_id": outer, "instance": restored, "name": "b"}),
    );
    assert_eq!(reopened_b["agent_session_id"], session_b);
    let budget = host_c.ok("studio.effect.host", json!({"session_id": outer}));
    assert_eq!(budget["profile_budget"]["model_calls"][&profile_digest], 4);
    assert_eq!(
        budget["profile_budget"]["tool_executions"][&profile_digest],
        2
    );
    let replay_b = host_c.ok(
        "agent.run.replay_existing",
        json!({"session_id": outer, "run_id": session_run_b}),
    );
    assert_eq!(replay_b["handler_calls"], 0);
    assert_eq!(replay_b["matches"], true);
    host_c.shutdown();
    assert!(
        host_c
            .child
            .wait()
            .expect("reap second Session host")
            .success()
    );
}

#[test]
fn mixed_plain_run_advance_does_not_require_r32_effect_facts() {
    let unique = std::process::id();
    let outer = format!("r33-mixed-plain-{unique}");
    let agent = format!("r33-mixed-plain-agent-{unique}");
    let run_id = format!("r33-mixed-plain-run-{unique}");
    let graph = harness(
        &format!("r33-mixed-plain-harness-{unique}"),
        "mixed-plain-model",
        "mixed-plain-tool",
        false,
    );
    let mut host = Host::spawn();
    let (document, instance) = create_agent(&mut host, &outer, graph, &agent);
    let agent_session = host.ok(
        "agent.session.open",
        json!({"session_id": outer, "instance": instance, "name": "mixed", "persistent": true}),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    host.ok("run.prepare", json!({
        "session_id": outer, "run_id": run_id, "document": document, "inputs": {"task": "obs=plain"}
    }));
    host.ok(
        "run.start_driver",
        json!({"session_id": outer, "run_id": run_id}),
    );
    let mut terminal = None;
    for _ in 0..32 {
        let progress = host.ok(
            "run.advance",
            json!({"session_id": outer, "run_id": run_id, "max_turns": 8}),
        );
        if let Some(outcome) = progress["terminal"].as_str() {
            terminal = Some(outcome.to_owned());
            break;
        }
    }
    assert_eq!(terminal.as_deref(), Some("succeeded"));
    let closed = host.ok(
        "agent.session.close",
        json!({"session_id": outer, "agent_session": agent_session}),
    );
    assert_eq!(closed["state"], "closed");
    host.shutdown();
    assert!(host.child.wait().expect("reap mixed-mode host").success());
}
