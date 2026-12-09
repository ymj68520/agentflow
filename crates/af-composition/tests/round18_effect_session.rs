//! Round18 effect-session end to end: per-node implementation bindings, the
//! deferred-effect session ops and the supervisor's pending view drive real
//! AgentRuntime/RunDriver/reducer execution — no browser, no second runtime.
//!
//! Cases:
//! * A — deferred effects enable per session; a submitted collaboration run
//!   dispatches its model call and stays pending (non-blocking).
//! * B — the supervisor's pending view reports the waiting child run from the
//!   backend dispatch records while a second collaboration completes.
//! * C — an owner delivery closes the pending attempt; the run continues to
//!   its terminal through the reducer.
//! * D — per-node `implementation` bindings are extracted from a user harness
//!   and create per-node agent definitions; conflicting declarations on one
//!   component are rejected.

use serde_json::{Value, json};

fn session_call(
    session: &mut af_composition::session::SessionManager,
    op: &str,
    params: Value,
) -> Result<Value, String> {
    let request_id = format!(
        "r18-{op}-{}",
        NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    );
    let mut request = serde_json::Map::new();
    request.insert("request_id".to_owned(), json!(request_id));
    request.insert("op".to_owned(), json!(op));
    request.insert("params".to_owned(), params);
    let envelope = session.dispatch(&Value::Object(request));
    if envelope.as_object().is_none() {
        return Err("empty envelope".to_owned());
    }
    if envelope.get("ok").and_then(Value::as_bool) == Some(false) {
        let error = envelope.get("error").cloned().unwrap_or(Value::Null);
        let code = error
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_owned();
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        return Err(format!("{code}: {message}"));
    }
    Ok(envelope.get("data").cloned().unwrap_or(Value::Null))
}

static NEXT_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

fn two_model_tool_harness() -> Value {
    // Two model nodes declare DIFFERENT registered implementations over ONE
    // shared tool implementation; every binding is per-node and explicit.
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round18-effect-session",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model",
             "prefix": "search", "version": "1.0.0", "implementation": "react-model"},
            {"id": "m2", "kind": "model", "component": "model-b", "behavior": "react_model",
             "prefix": "echo", "version": "1.0.0", "implementation": "policy-model"},
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo",
             "version": "1.0.0", "implementation": "echo"},
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "m2"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"}
        ],
        "components": [],
        "budgets": {"model_calls": 4, "tool_calls": 8, "invocations": 16}
    })
}

fn register_session_agent(session: &mut af_composition::session::SessionManager) -> Value {
    let harness = two_model_tool_harness();
    let assembled = session_call(
        session,
        "studio.harness.assemble",
        json!({
            "session_id": "s1",
            "document": harness,
        }),
    )
    .expect("assemble");
    let implementations = assembled["implementation_bindings"]
        .as_array()
        .expect("implementation bindings")
        .clone();
    assert_eq!(
        implementations.len(),
        3,
        "three nodes declare implementations"
    );
    let bootstrap = session_call(
        session,
        "agent.registry.bootstrap",
        json!({
            "session_id": "s1",
        }),
    )
    .expect("bootstrap");
    let _ = bootstrap;
    let bindings: Vec<Value> = implementations
        .iter()
        .map(|row| {
            json!({
                "component": row["component"],
                "adapter_id": row["implementation_id"],
                "role": row["role"],
            })
        })
        .collect();
    session_call(
        session,
        "agent.definition.register",
        json!({
            "session_id": "s1",
            "id": "round18-effect-worker",
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings,
            "capabilities": ["round18"],
        }),
    )
    .expect("register");
    let instance = session_call(
        session,
        "agent.instantiate",
        json!({
            "session_id": "s1",
            "definition": "round18-effect-worker",
            "version": "1.0.0",
            "name": "primary",
        }),
    )
    .expect("instantiate");
    json!({
        "instance": instance["instance_id"].clone(),
        "assembled": assembled,
        "harness": harness,
    })
}

#[test]
fn case_a_deferred_session_dispatch_stays_pending() {
    let mut manager = af_composition::session::SessionManager::load().expect("manager");
    session_call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    let enabled = session_call(
        &mut manager,
        "studio.effect.enable",
        json!({
            "session_id": "s1",
            "deadline_turns": 8,
        }),
    )
    .expect("enable");
    assert_eq!(enabled["enabled"], json!(true));

    let ctx = register_session_agent(&mut manager);
    let instance = ctx["instance"].as_str().expect("instance id").to_owned();
    let opened = session_call(
        &mut manager,
        "agent.session.open",
        json!({
            "session_id": "s1",
            "instance": instance,
            "name": "conv",
        }),
    )
    .expect("open session");
    let agent_session = opened["agent_session_id"]
        .as_str()
        .expect("agent session")
        .to_owned();
    let submitted = session_call(
        &mut manager,
        "agent.task.submit",
        json!({
            "session_id": "s1",
            "agent_session": agent_session,
            "task": "research tides",
            "run_id": "run-effect-a",
        }),
    )
    .expect("submit");

    let run_id = submitted["run_id"].as_str().expect("run id").to_owned();
    // Bounded serial advances: the dispatch is a deferred submit, not a wait.
    let mut pending = Vec::new();
    for _ in 0..12 {
        let view = session_call(
            &mut manager,
            "studio.effect.pending",
            json!({
                "session_id": "s1",
                "run_id": run_id,
            }),
        )
        .expect("pending");
        pending = view["pending"].as_array().cloned().unwrap_or_default();
        if !pending.is_empty() {
            break;
        }
        session_call(
            &mut manager,
            "agent.task.advance",
            json!({
                "session_id": "s1",
                "agent_session": agent_session,
                "run_id": run_id,
                "max_turns": 1,
            }),
        )
        .expect("advance");
    }
    assert_eq!(pending.len(), 1, "the model call is pending");
    assert_eq!(pending[0]["component"], json!("model-a"));
    assert_eq!(pending[0]["node_id"], json!("m1"));

    // No terminal yet: the run parks on its pending effect.
    let status = session_call(
        &mut manager,
        "run.status",
        json!({
            "session_id": "s1",
            "run_id": run_id,
        }),
    )
    .expect("status");
    assert_eq!(status["status"], json!("running"));
}

#[test]
fn case_c_owner_delivery_completes_through_reducer() {
    let mut manager = af_composition::session::SessionManager::load().expect("manager");
    session_call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    session_call(
        &mut manager,
        "studio.effect.enable",
        json!({
            "session_id": "s1",
            "deadline_turns": 16,
        }),
    )
    .expect("enable");
    let ctx = register_session_agent(&mut manager);
    let instance = ctx["instance"].as_str().expect("instance id").to_owned();
    let opened = session_call(
        &mut manager,
        "agent.session.open",
        json!({
            "session_id": "s1",
            "instance": instance,
            "name": "conv",
        }),
    )
    .expect("open session");
    let agent_session = opened["agent_session_id"]
        .as_str()
        .expect("agent session")
        .to_owned();
    let submitted = session_call(
        &mut manager,
        "agent.task.submit",
        json!({
            "session_id": "s1",
            "agent_session": agent_session,
            "task": "research tides",
            "run_id": "run-effect-c",
        }),
    )
    .expect("submit");
    let run_id = submitted["run_id"].as_str().expect("run id").to_owned();

    let mut invocation_id = String::new();
    for _ in 0..12 {
        let view = session_call(
            &mut manager,
            "studio.effect.pending",
            json!({
                "session_id": "s1",
                "run_id": run_id,
            }),
        )
        .expect("pending");
        let pending = view["pending"].as_array().cloned().unwrap_or_default();
        if let Some(row) = pending.first() {
            invocation_id = row["invocation_id"]
                .as_str()
                .expect("invocation")
                .to_owned();
            break;
        }
        session_call(
            &mut manager,
            "agent.task.advance",
            json!({
                "session_id": "s1",
                "agent_session": agent_session,
                "run_id": run_id,
                "max_turns": 1,
            }),
        )
        .expect("advance");
    }
    assert!(!invocation_id.is_empty(), "the model effect dispatched");

    // The search action envelope the profile-driven model would emit.
    let delivered = session_call(
        &mut manager,
        "studio.effect.deliver",
        json!({
            "session_id": "s1",
            "run_id": run_id,
            "invocation_id": invocation_id,
            "output": "action=tool&tool=search&args=tides",
        }),
    )
    .expect("deliver");
    assert_eq!(delivered["disposition"], json!("queued"));

    // The queued delivery is classified while the run is still running.
    let log = session_call(
        &mut manager,
        "studio.effect.delivery_log",
        json!({
            "session_id": "s1",
            "run_id": run_id,
        }),
    )
    .expect("delivery log");
    let dispositions: Vec<&str> = log["deliveries"]
        .as_array()
        .expect("rows")
        .iter()
        .filter_map(|row| row["disposition"].as_str())
        .collect();
    assert!(dispositions.contains(&"queued"));

    // Bounded advances settle the run through the real reducer. Every later
    // deferred effect (the shared tool and the second model) is completed by
    // an explicit settle or owner delivery; nothing busy-polls.
    let mut terminal = String::new();
    for _ in 0..60 {
        let status = session_call(
            &mut manager,
            "run.status",
            json!({
                "session_id": "s1",
                "run_id": run_id,
            }),
        )
        .expect("status");
        if status["status"] == json!("terminal") {
            terminal = status["status"].as_str().expect("status").to_owned();
            break;
        }
        let view = session_call(
            &mut manager,
            "studio.effect.pending",
            json!({
                "session_id": "s1",
                "run_id": run_id,
            }),
        )
        .expect("pending");
        let pending = view["pending"].as_array().cloned().unwrap_or_default();
        for row in &pending {
            let component = row["component"].as_str().unwrap_or_default();
            let inv = row["invocation_id"].as_str().unwrap_or_default();
            if component == "tool-a" {
                session_call(
                    &mut manager,
                    "studio.effect.settle",
                    json!({
                        "session_id": "s1",
                        "run_id": run_id,
                        "invocation_id": inv,
                    }),
                )
                .expect("settle tool");
            } else {
                session_call(
                    &mut manager,
                    "studio.effect.deliver",
                    json!({
                        "session_id": "s1",
                        "run_id": run_id,
                        "invocation_id": inv,
                        "output": "action=final&answer=done",
                    }),
                )
                .expect("deliver model");
            }
        }
        session_call(
            &mut manager,
            "agent.task.advance",
            json!({
                "session_id": "s1",
                "agent_session": agent_session,
                "run_id": run_id,
                "max_turns": 2,
            }),
        )
        .expect("advance");
    }
    assert_eq!(terminal, "terminal");
    let terminal_view = session_call(
        &mut manager,
        "run.terminal",
        json!({
            "session_id": "s1",
            "run_id": run_id,
        }),
    )
    .expect("terminal");
    assert_eq!(terminal_view["terminal"], json!("succeeded"));

    // The delivery is classified against the dispatch records.
}

#[test]
fn case_d_conflicting_implementation_on_one_component_rejected() {
    let mut manager = af_composition::session::SessionManager::load().expect("manager");
    session_call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    let mut harness = two_model_tool_harness();
    harness["nodes"][1]["implementation"] = json!("react-model");
    harness["nodes"][2]["implementation"] = json!("policy-model");
    // m2 now shares model-a's component identity with the same behavior
    // config but a DIFFERENT implementation declaration: the conflict is the
    // implementation, not the component config.
    harness["nodes"][2]["component"] = json!("model-a");
    harness["nodes"][2]["prefix"] = json!("search");
    let error = session_call(
        &mut manager,
        "studio.harness.assemble",
        json!({
            "session_id": "s1",
            "document": harness,
        }),
    )
    .expect_err("conflicting implementations must be rejected");
    assert!(
        error.starts_with("component_implementation_conflict"),
        "got {error}"
    );
}

#[test]
fn case_b_supervisor_pending_view_reports_waiting_child() {
    let mut manager = af_composition::session::SessionManager::load().expect("manager");
    session_call(&mut manager, "session.create", json!({"session_id": "s1"})).expect("session");
    session_call(
        &mut manager,
        "studio.effect.enable",
        json!({
            "session_id": "s1",
        }),
    )
    .expect("enable");
    let ctx = register_session_agent(&mut manager);
    let _instance_id = ctx["instance"].as_str().expect("instance id").to_owned();

    // Two managed collaborations share the tool implementation; both dispatch
    // deferred model calls. The supervisor's pending view is derived from the
    // runs' own dispatch records.
    for id in ["collab-a", "collab-b"] {
        let document = json!({
            "format": "agentflow.orchestration.experimental",
            "format_version": 1,
            "id": id,
            "version": "1.0.0",
            "entry_task": "task",
            "agents": [{
                "node": "worker",
                "definition": "round18-effect-worker",
                "version": "1.0.0",
                "instance_name": "primary",
                "capabilities": [],
                "role": "worker",
            }],
            "steps": [{
                "id": "t1",
                "kind": "task",
                "agent": "worker",
                "input": "task",
                "max_turns": 16,
            }],
            "edges": [],
            "budget": {
                "max_delegations": 4, "max_depth": 2, "max_tasks": 4,
                "max_turns_per_run": 16, "model_calls": 8, "tool_calls": 8,
            },
        });
        session_call(
            &mut manager,
            "agent.orchestration.instance.prepare",
            json!({
                "session_id": "s1",
                "instance_id": id,
                "execution_id": format!("{id}-exec"),
                "document": document,
            }),
        )
        .expect("prepare");
        session_call(
            &mut manager,
            "agent.orchestration.instance.start",
            json!({
                "session_id": "s1",
                "instance_id": id,
            }),
        )
        .expect("start");
    }

    let mut pending_seen = false;
    for _ in 0..12 {
        let view = session_call(
            &mut manager,
            "agent.orchestration.instance.observe",
            json!({
                "session_id": "s1",
                "instance_id": "collab-a",
                "cursor": 0,
                "limit": 32,
            }),
        )
        .expect("observe");
        let rows = view["pending_effects"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if !rows.is_empty() {
            assert!(
                rows[0]["run_id"]
                    .as_str()
                    .unwrap_or_default()
                    .starts_with("run-"),
                "the pending row names its run"
            );
            assert_eq!(rows[0]["task_id"], json!("t1"));
            pending_seen = true;
            break;
        }
        session_call(
            &mut manager,
            "agent.orchestration.instance.advance",
            json!({
                "session_id": "s1",
                "instance_id": "collab-a",
                "max_actions": 1,
            }),
        )
        .expect("advance a");
    }
    assert!(pending_seen, "collab-a parks with a pending effect");

    // Dispatch collab-b's model effect, settle exactly ITS job, and let it
    // finish while collab-a stays pending: other collaborations keep
    // progressing, and a settle request wakes only its own run.
    let mut b_invocation = String::new();
    let mut b_run = String::new();
    for _ in 0..12 {
        let view = session_call(
            &mut manager,
            "agent.orchestration.instance.observe",
            json!({
                "session_id": "s1",
                "instance_id": "collab-b",
                "cursor": 0,
                "limit": 32,
            }),
        )
        .expect("observe b");
        let rows = view["pending_effects"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if let Some(row) = rows.first() {
            b_run = row["run_id"].as_str().unwrap_or_default().to_owned();
            b_invocation = row["invocation_id"].as_str().unwrap_or_default().to_owned();
            break;
        }
        session_call(
            &mut manager,
            "agent.orchestration.instance.advance",
            json!({
                "session_id": "s1",
                "instance_id": "collab-b",
                "max_actions": 1,
            }),
        )
        .expect("advance b");
    }
    assert!(!b_invocation.is_empty(), "collab-b dispatched its effect");
    let settled = session_call(
        &mut manager,
        "studio.effect.settle",
        json!({
            "session_id": "s1",
            "run_id": b_run,
            "invocation_id": b_invocation,
        }),
    )
    .expect("settle b");
    assert_eq!(settled["settled"], json!(b_invocation));

    // Drive collab-b to its terminal: every later deferred effect (the shared
    // tool and the second model) completes by an explicit settle or owner
    // delivery; collab-a is never advanced again.
    let mut b_terminal = false;
    for _ in 0..60 {
        let inspect = session_call(
            &mut manager,
            "agent.orchestration.instance.inspect",
            json!({
                "session_id": "s1",
                "instance_id": "collab-b",
            }),
        )
        .expect("inspect b");
        if inspect["phase"] == json!("failed") || inspect["phase"] == json!("cancelled") {
            let errors = session_call(
                &mut manager,
                "run.errors",
                json!({
                    "session_id": "s1",
                    "run_id": inspect["history"][0]["run_id"],
                }),
            );
            let calls = session_call(
                &mut manager,
                "agent.run.calls",
                json!({
                    "session_id": "s1",
                    "run_id": inspect["history"][0]["run_id"],
                }),
            );
            panic!(
                "collab-b reached {} during the drive loop; errors={errors:?}; calls={calls:?}",
                inspect["phase"]
            );
        }
        if inspect["phase"] == json!("succeeded") {
            b_terminal = true;
            break;
        }
        let view = session_call(
            &mut manager,
            "agent.orchestration.instance.observe",
            json!({
                "session_id": "s1",
                "instance_id": "collab-b",
                "cursor": 0,
                "limit": 32,
            }),
        )
        .expect("observe b");
        for row in view["pending_effects"]
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            let component = row["component"].as_str().unwrap_or_default().to_owned();
            let invocation = row["invocation_id"].as_str().unwrap_or_default().to_owned();
            let run = row["run_id"].as_str().unwrap_or_default().to_owned();
            if component == "tool-a" {
                session_call(
                    &mut manager,
                    "studio.effect.settle",
                    json!({
                        "session_id": "s1",
                        "run_id": run,
                        "invocation_id": invocation,
                    }),
                )
                .expect("settle tool");
            } else if component == "model-a" {
                // The search-model's legal completion is the tool action
                // envelope its downstream tool consumes.
                session_call(
                    &mut manager,
                    "studio.effect.deliver",
                    json!({
                        "session_id": "s1",
                        "run_id": run,
                        "invocation_id": invocation,
                        "output": "action=tool&tool=search&args=tides",
                    }),
                )
                .expect("deliver search model");
            } else {
                // The second model finalizes the run.
                session_call(
                    &mut manager,
                    "studio.effect.deliver",
                    json!({
                        "session_id": "s1",
                        "run_id": run,
                        "invocation_id": invocation,
                        "output": "action=final&answer=done",
                    }),
                )
                .expect("deliver final model");
            }
        }
        session_call(
            &mut manager,
            "agent.orchestration.instance.advance",
            json!({
                "session_id": "s1",
                "instance_id": "collab-b",
                "max_actions": 2,
            }),
        )
        .expect("advance b");
    }
    assert!(b_terminal, "collab-b completed after its settle request");

    // collab-a was never touched: its effect stays pending and its run is
    // still running — the wake-up touched only collab-b.
    let view_a = session_call(
        &mut manager,
        "agent.orchestration.instance.observe",
        json!({
            "session_id": "s1",
            "instance_id": "collab-a",
            "cursor": 0,
            "limit": 32,
        }),
    )
    .expect("observe a");
    let rows_a = view_a["pending_effects"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(!rows_a.is_empty(), "collab-a stays pending");
}
