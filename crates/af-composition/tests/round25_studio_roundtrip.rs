//! Round25 Studio tool-execution closure (goal §九).
//!
//! The Round23-B/Round24 Studio path failed run A with
//! `adapter_bad_parameters`: the tool step received unusable arguments and
//! the run went terminal=failed — accepted then as a "lawful terminal".
//! This target drives the EXACT backend op sequence the Chrome Studio
//! scenario drives (tool define → scripted provider transport → model bind →
//! profile register → harness assemble → definition register → instantiate →
//! profile seal → agent session → automatic effects → worker facility →
//! submit → advance rounds) and asserts the REAL contract: the user-declared
//! tool receives the correctly typed arguments the model emitted, the
//! observation is bound, the second model round consumes it, and the run
//! terminates **succeeded** — not merely "any terminal".
//!
//! Fully offline: the provider transport is the deterministic scripted
//! fixture; no network, no provider, no credential. The same target hosts
//! the direct-Rust-vs-Studio-harness input-contract equality check.
//!
//! New dedicated target: it may run as a whole; no legacy target is
//! included.

use serde_json::{Value, json};

static NEXT_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

fn session_call(
    session: &mut af_composition::session::SessionManager,
    op: &str,
    params: Value,
) -> Result<Value, String> {
    let request_id = format!(
        "r25-{op}-{}",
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

/// The exact harness document the Round23-B Chrome scenario drives through
/// `studio-create-agent`: input → model (provider implementation, sealed
/// profile) → tool (echo implementation), model.out → tool.in.
fn studio_harness_document() -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "round25-worker-graph",
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            { "id": "task", "kind": "input", "name": "task", "value_type": "string" },
            { "id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model",
              "prefix": "echo", "version": "1.0.0", "implementation": "provider-plan-model",
              "profile": "provider-profile",
              "policy": { "completion_timeout_ms": 8000, "max_pending": 2, "side_effect": "pure" } },
            { "id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0",
              "implementation": "echo", "policy": { "completion_timeout_ms": 9000, "max_pending": 1, "side_effect": "pure" } },
            { "id": "m2", "kind": "model", "component": "model-a", "behavior": "react_model",
              "prefix": "echo", "version": "1.0.0", "implementation": "provider-plan-model",
              "profile": "provider-profile",
              "policy": { "completion_timeout_ms": 8000, "max_pending": 2, "side_effect": "pure" } },
            { "id": "main", "kind": "sequence", "children": ["m1", "t1", "m2"] }
        ],
        "edges": [
            { "from": "task", "from_port": "out", "to": "m1", "to_port": "in" },
            { "from": "m1", "from_port": "out", "to": "t1", "to_port": "in" },
            { "from": "task", "from_port": "out", "to": "m2", "to_port": "in" },
            { "from": "t1", "from_port": "out", "to": "m2", "to_port": "context" }
        ],
        "budgets": { "model_calls": 6, "tool_calls": 6, "invocations": 12, "advance_turns": 128 }
    })
}

#[test]
fn the_studio_backend_path_runs_the_full_tool_roundtrip_to_succeeded() {
    let mut manager = af_composition::session::SessionManager::load().expect("manager");
    let sid = || json!({"session_id": "round25-studio"});

    session_call(
        &mut manager,
        "session.create",
        json!({"session_id": "round25-studio"}),
    )
    .expect("session create");
    session_call(&mut manager, "agent.registry.bootstrap", sid()).expect("bootstrap");

    // 1. The user-declared tool through the real workbench op.
    session_call(
        &mut manager,
        "extension.tool.define",
        json!({
            "session_id": "round25-studio",
            "tool": {
                "format": "agentflow.tool-definition.experimental",
                "tool_id": "echo",
                "version": "1.0.0",
                "implementation_id": "echo",
                "implementation_version": "1.0.0",
                "params": [
                    {"name": "query", "value_type": "string", "required": true, "max_bytes": 256},
                ],
                "returns": {"value_type": "string", "max_bytes": 256},
                "side_effect": "pure",
                "max_request_bytes": 4096,
            },
        }),
    )
    .expect("tool define");

    // 2. The offline scripted provider transport with the tool-use turn.
    session_call(
        &mut manager,
        "extension.provider.transport.register",
        json!({
            "session_id": "round25-studio",
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "model_version": "1.0.0",
            "protocol": "openai-style",
            "turns": [
                {"finish": "tool_use", "tool_calls": [
                    {"call_id": "call-1", "tool": "echo", "arguments": "query=tides"}
                ]},
                {"finish": "stop", "content": "the tides answer"}
            ],
        }),
    )
    .expect("transport register");

    // 3. The model binding through the real workbench op (openai-style
    // protocol, the declared tool in the config).
    session_call(
        &mut manager,
        "extension.provider.model.bind",
        json!({
            "session_id": "round25-studio",
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "adapter_id": "provider-plan-model",
            "version": "1.0.0",
            "protocol": "openai-style",
            "system_prompt": "be deterministic",
            "tools": ["echo"],
        }),
    )
    .expect("model bind");

    // 4. The profile through the real workbench op.
    session_call(
        &mut manager,
        "studio.profile.register",
        json!({
            "session_id": "round25-studio",
            "profile": {
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": "provider-profile",
                "profile_version": "1.0.0",
                "implementation_id": "provider-plan-model",
                "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": "echo", "final_on_observation": "true"},
                "tool_catalog": ["echo"],
                "tool_call_limit": 2,
                "prompt_template": "task={task}",
                "context_fields": ["task"],
                "input_type": "string",
                "output_type": "string",
                "failure_types": ["capability"],
                "model_budget": 8,
                "tool_budget": 8,
            },
        }),
    )
    .expect("profile register");

    // 5. The harness assembly through the real Studio op.
    let assembled = session_call(
        &mut manager,
        "studio.harness.assemble",
        json!({
            "session_id": "round25-studio",
            "document": studio_harness_document(),
        }),
    )
    .expect("harness assemble");
    let workflow = assembled
        .get("document")
        .cloned()
        .expect("assembled document");
    let implementation_bindings = assembled
        .get("implementation_bindings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let profile_bindings = assembled
        .get("profile_bindings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    // 6. The definition registration with the create-agent binding
    // derivation: explicit per-node implementations win; tool components
    // with a declared implementation bind it.
    let mut bindings = Vec::new();
    for row in &implementation_bindings {
        let component = row
            .get("component")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let implementation = row
            .get("implementation_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let role = row.get("role").and_then(Value::as_str).unwrap_or("agent");
        if component.is_empty() || implementation.is_empty() {
            continue;
        }
        bindings.push(json!({
            "component": component,
            "adapter_id": implementation,
            "role": if role == "tool" { "tool" } else { "agent" },
        }));
    }
    session_call(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": "round25-studio",
            "id": "round25-worker-graph",
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": workflow,
            "bindings": bindings,
            "capabilities": ["round25-worker-graph"],
        }),
    )
    .expect("definition register");

    // 7. Instantiate and seal the profile onto the model component.
    let instance = session_call(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": "round25-studio",
            "definition": "round25-worker-graph",
            "version": "1.0.0",
            "name": "primary",
        }),
    )
    .expect("instantiate");
    let instance_id = instance
        .get("instance_id")
        .and_then(Value::as_str)
        .expect("instance id")
        .to_owned();
    if !profile_bindings.is_empty() {
        session_call(
            &mut manager,
            "studio.instance.seal",
            json!({
                "session_id": "round25-studio",
                "instance_id": instance_id,
                "profiles": profile_bindings.iter()
                    .map(|row| json!({
                        "component": row.get("component").cloned().unwrap_or(Value::Null),
                        "profile_id": row.get("profile_id").cloned().unwrap_or(Value::Null),
                        "profile_version": row
                            .get("profile_version")
                            .cloned()
                            .unwrap_or(json!("1.0.0")),
                    }))
                    .collect::<Vec<_>>(),
            }),
        )
        .expect("profile seal");
    }

    // 8. The agent session, automatic effects, and the worker facility.
    let opened = session_call(
        &mut manager,
        "agent.session.open",
        json!({"session_id": "round25-studio", "instance": instance_id, "name": "studio"}),
    )
    .expect("agent session open");
    let agent_session = opened
        .get("agent_session_id")
        .and_then(Value::as_str)
        .expect("agent session id")
        .to_owned();
    session_call(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": "round25-studio", "mode": "automatic"}),
    )
    .expect("effects automatic");
    session_call(&mut manager, "studio.worker.enable", sid()).expect("worker facility");

    // 9. Submit run A exactly like the Chrome scenario.
    let submitted = session_call(
        &mut manager,
        "agent.task.submit",
        json!({
            "session_id": "round25-studio",
            "agent_session": agent_session,
            "task": "research tides",
            "run_id": "run-studio-a",
        }),
    )
    .expect("submit");
    assert_eq!(
        submitted.get("run_id").and_then(Value::as_str),
        Some("run-studio-a")
    );

    // 10. Advance rounds until a real terminal (bounded like the Chrome
    // driver). The worker owns the model execution; the driver only
    // advances and polls.
    let started = std::time::Instant::now();
    let mut terminal = String::new();
    for _ in 0..256 {
        let progress = session_call(
            &mut manager,
            "agent.task.advance",
            json!({
                "session_id": "round25-studio",
                "agent_session": agent_session,
                "run_id": "run-studio-a",
                "max_turns": 1,
            }),
        )
        .expect("advance");
        if let Some(outcome) = progress.get("terminal").and_then(Value::as_str) {
            terminal = outcome.to_owned();
            break;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "the studio run never reached a terminal"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        terminal, "succeeded",
        "the Studio-path tool roundtrip must terminate succeeded, not merely any terminal"
    );

    // 11. The REAL contract assertions: the tool actually executed with the
    // correctly typed arguments, and the observation was bound into round
    // two.
    let calls = session_call(
        &mut manager,
        "agent.run.calls",
        json!({
            "session_id": "round25-studio",
            "agent_session": agent_session,
            "run_id": "run-studio-a",
        }),
    )
    .expect("run calls");
    let rows = calls
        .get("calls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tool_rows = rows
        .iter()
        .filter(|row| row.get("kind").and_then(Value::as_str) == Some("tool"))
        .map(|row| row.get("outcome").cloned().unwrap_or(Value::Null))
        .collect::<Vec<_>>();
    assert!(
        tool_rows
            .iter()
            .any(|outcome| outcome.as_str() == Some("observation")),
        "the tool actually executed and its observation was bound: {rows:?}"
    );
    assert!(
        !tool_rows
            .iter()
            .any(|outcome| outcome.as_str() == Some("adapter_bad_parameters")),
        "the historical Studio failure must not recur: {tool_rows:?}"
    );

    // The conversation carries the exact typed tool arguments the model
    // emitted and the final answer of round two — the two-round proof at
    // the conversation level (the model evidence rows may carry no run
    // scope; the committed conversation is the authoritative projection).
    let conversation = session_call(
        &mut manager,
        "agent.conversation",
        json!({
            "session_id": "round25-studio",
            "agent_session": agent_session,
        }),
    )
    .expect("conversation");
    let text = serde_json::to_string(&conversation).expect("text");
    assert!(
        text.contains("echoed:query=tides"),
        "the tool executed with the model's exact typed arguments: {text}"
    );
    assert!(
        text.contains("the tides answer"),
        "the second model round consumed the observation and finalized: {text}"
    );
    // Hygiene for the next serialized user of the process-global facility.
    if let Some(facility) = af_composition::ExecutionFacility::global() {
        let _ = facility.close(2000);
    }
}

/// The input-contract equality (goal §九): the SAME harness document drives
/// the same two-round tool flow whether assembled by the Studio assembly
/// path (assemble_user_harness over the user document) or bound directly —
/// the tool receives identical typed arguments in both.
#[test]
fn studio_assembled_harness_and_direct_bindings_produce_identical_tool_inputs() {
    let mut manager = af_composition::session::SessionManager::load().expect("manager");
    let sid = json!({"session_id": "round25-studio-direct"});
    session_call(
        &mut manager,
        "session.create",
        json!({"session_id": "round25-studio-direct"}),
    )
    .expect("session create");
    session_call(&mut manager, "agent.registry.bootstrap", sid).expect("bootstrap");
    session_call(
        &mut manager,
        "extension.tool.define",
        json!({
            "session_id": "round25-studio-direct",
            "tool": {
                "format": "agentflow.tool-definition.experimental",
                "tool_id": "echo",
                "version": "1.0.0",
                "implementation_id": "echo",
                "implementation_version": "1.0.0",
                "params": [
                    {"name": "query", "value_type": "string", "required": true, "max_bytes": 256},
                ],
                "returns": {"value_type": "string", "max_bytes": 256},
                "side_effect": "pure",
                "max_request_bytes": 4096,
            },
        }),
    )
    .expect("tool define");
    session_call(
        &mut manager,
        "extension.provider.transport.register",
        json!({
            "session_id": "round25-studio-direct",
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "model_version": "1.0.0",
            "protocol": "openai-style",
            "turns": [
                {"finish": "tool_use", "tool_calls": [
                    {"call_id": "call-1", "tool": "echo", "arguments": "query=tides"}
                ]},
                {"finish": "stop", "content": "the tides answer"}
            ],
        }),
    )
    .expect("transport register");
    session_call(
        &mut manager,
        "extension.provider.model.bind",
        json!({
            "session_id": "round25-studio-direct",
            "provider_id": "fixture-provider",
            "model_id": "plan-model",
            "adapter_id": "provider-plan-model",
            "version": "1.0.0",
            "protocol": "openai-style",
            "system_prompt": "be deterministic",
            "tools": ["echo"],
        }),
    )
    .expect("model bind");

    // Assemble the SAME document WITHOUT a profile: the direct-bind parity
    // case (explicit implementation bindings only, no seal).
    let mut document = studio_harness_document();
    document["id"] = json!("round25-direct-graph");
    let assembled = session_call(
        &mut manager,
        "studio.harness.assemble",
        json!({
            "session_id": "round25-studio-direct",
            "document": document,
        }),
    )
    .expect("harness assemble");
    let workflow = assembled.get("document").cloned().expect("document");
    let implementation_bindings = assembled
        .get("implementation_bindings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut bindings = Vec::new();
    for row in &implementation_bindings {
        let component = row
            .get("component")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let implementation = row
            .get("implementation_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let role = row.get("role").and_then(Value::as_str).unwrap_or("agent");
        if component.is_empty() || implementation.is_empty() {
            continue;
        }
        bindings.push(json!({
            "component": component,
            "adapter_id": implementation,
            "role": if role == "tool" { "tool" } else { "agent" },
        }));
    }
    session_call(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": "round25-studio-direct",
            "id": "round25-direct-graph",
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": workflow,
            "bindings": bindings,
            "capabilities": ["round25-direct-graph"],
        }),
    )
    .expect("definition register");
    let instance = session_call(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": "round25-studio-direct",
            "definition": "round25-direct-graph",
            "version": "1.0.0",
            "name": "primary",
        }),
    )
    .expect("instantiate");
    let instance_id = instance
        .get("instance_id")
        .and_then(Value::as_str)
        .expect("instance id")
        .to_owned();
    let opened = session_call(
        &mut manager,
        "agent.session.open",
        json!({"session_id": "round25-studio-direct", "instance": instance_id, "name": "direct"}),
    )
    .expect("agent session open");
    let agent_session = opened
        .get("agent_session_id")
        .and_then(Value::as_str)
        .expect("agent session id")
        .to_owned();
    session_call(
        &mut manager,
        "studio.effect.enable",
        json!({"session_id": "round25-studio-direct", "mode": "automatic"}),
    )
    .expect("effects automatic");
    // No worker facility here: the parity case runs inline (the process
    // global facility belongs to the sealed-profile test above).
    session_call(
        &mut manager,
        "agent.task.submit",
        json!({
            "session_id": "round25-studio-direct",
            "agent_session": agent_session,
            "task": "research tides",
            "run_id": "run-studio-direct",
        }),
    )
    .expect("submit");
    let started = std::time::Instant::now();
    let mut terminal = String::new();
    for _ in 0..256 {
        let progress = session_call(
            &mut manager,
            "agent.task.advance",
            json!({
                "session_id": "round25-studio-direct",
                "agent_session": agent_session,
                "run_id": "run-studio-direct",
                "max_turns": 1,
            }),
        )
        .expect("advance");
        if let Some(outcome) = progress.get("terminal").and_then(Value::as_str) {
            terminal = outcome.to_owned();
            break;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(30),
            "the direct-bind run never reached a terminal"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(terminal, "succeeded", "the direct-bind flow must succeed");
    let conversation = session_call(
        &mut manager,
        "agent.conversation",
        json!({
            "session_id": "round25-studio-direct",
            "agent_session": agent_session,
        }),
    )
    .expect("conversation");
    let text = serde_json::to_string(&conversation).expect("text");
    assert!(
        text.contains("echoed:query=tides") && text.contains("the tides answer"),
        "identical tool inputs through the direct-bind contract: {text}"
    );
}
