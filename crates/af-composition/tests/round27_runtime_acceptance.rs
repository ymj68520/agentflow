//! Round27 full-path local tool acceptance A–I.
//! New dedicated target. Every execution uses SessionManager admission,
//! AgentRuntime, the existing Worker facility, Completion and Reducer.

use af_composition::{SessionManager, ToolDefinitionPin};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;

static FACILITY_TEST_LOCK: Mutex<()> = Mutex::new(());
static NEXT_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

fn call(
    manager: &mut SessionManager,
    op: &str,
    params: impl std::borrow::Borrow<Value>,
) -> Result<Value, String> {
    let request = json!({
        "request_id": format!("r27-{}", NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst)),
        "op": op,
        "params": params.borrow(),
    });
    let response = manager.dispatch(&request);
    if response["ok"] == false {
        return Err(format!(
            "{}: {}",
            response["error"]["code"].as_str().unwrap_or("?"),
            response["error"]["message"].as_str().unwrap_or("")
        ));
    }
    Ok(response["data"].clone())
}

fn ok(manager: &mut SessionManager, op: &str, params: impl std::borrow::Borrow<Value>) -> Value {
    call(manager, op, params).unwrap_or_else(|error| panic!("{op}: {error}"))
}

struct Fixture {
    manager: SessionManager,
    sid: String,
    root: std::path::PathBuf,
    pins: BTreeMap<String, ToolDefinitionPin>,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let sid = format!("round27-{name}");
        let root = std::env::temp_dir().join(format!("{sid}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("project root");
        let mut manager = SessionManager::load().expect("manager");
        manager.set_project_root(&root).expect("project root");
        ok(&mut manager, "session.create", json!({"session_id": sid}));
        ok(
            &mut manager,
            "agent.registry.bootstrap",
            json!({"session_id": sid}),
        );
        ok(
            &mut manager,
            "studio.effect.enable",
            json!({"session_id": sid, "mode": "automatic"}),
        );
        ok(
            &mut manager,
            "studio.worker.enable",
            json!({"session_id": sid}),
        );
        let mut fixture = Self {
            manager,
            sid,
            root,
            pins: BTreeMap::new(),
        };
        for (id, operation) in [
            ("local-search", "local-text-search@1"),
            ("local-json", "local-json-transform@1"),
            ("local-validate", "local-validate-compare@1"),
        ] {
            ok(
                &mut fixture.manager,
                "studio.tool.local.register",
                json!({
                    "session_id": fixture.sid,
                    "adapter_id": id,
                    "version": "1.0.0",
                    "operation": operation,
                    "result_cap": 128
                }),
            );
        }
        fixture.define_search_version("1.0.0");
        fixture.define_search_version("1.1.0");
        fixture.define_json_tool();
        fixture.define_validate_tool();
        fixture
    }

    fn define(&mut self, document: impl std::borrow::Borrow<Value>) -> ToolDefinitionPin {
        let response = ok(
            &mut self.manager,
            "extension.tool.define",
            json!({
                "session_id": self.sid,
                "tool": document.borrow(),
            }),
        );
        ToolDefinitionPin {
            tool_id: response["tool_id"].as_str().expect("tool id").to_owned(),
            version: response["version"].as_str().expect("version").to_owned(),
            definition_digest: response["definition_digest"]
                .as_str()
                .expect("digest")
                .to_owned(),
        }
    }

    fn define_search_version(&mut self, version: &str) {
        let pin = self.define(json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "local-search",
            "version": version,
            "implementation_id": "local-search",
            "implementation_version": "1.0.0",
            "params": [
                {"name": "text", "value_type": "string", "required": true, "max_bytes": 60000},
                {"name": "query", "value_type": "string", "required": true, "max_bytes": 1024},
                {"name": "ignore_case", "value_type": "bool", "required": false, "max_bytes": 8},
                {"name": "max_results", "value_type": "int64", "required": false, "max_bytes": 8}
            ],
            "returns": {"value_type": "string", "max_bytes": 60000},
            "capabilities": ["local_data_read"],
            "side_effect": "pure",
            "max_request_bytes": 60000,
            "host_binding": "in-process-worker",
            "failure_types": ["adapter_bad_parameters", "adapter_output_limit", "adapter_timeout", "adapter_cancelled"],
            "max_execution_ms": 1000
        }));
        self.pins
            .insert(format!("local-search@{version}"), pin.clone());
        self.pins.entry("local-search".to_owned()).or_insert(pin);
    }

    fn define_json_tool(&mut self) {
        let pin = self.define(json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "local-json",
            "version": "1.0.0",
            "implementation_id": "local-json",
            "implementation_version": "1.0.0",
            "params": [
                {"name": "document", "value_type": "string", "required": true, "max_bytes": 60000},
                {"name": "path", "value_type": "string", "required": false, "max_bytes": 256},
                {"name": "where", "value_type": "string", "required": false, "max_bytes": 1024},
                {"name": "select", "value_type": "string", "required": false, "max_bytes": 1024},
                {"name": "max_results", "value_type": "int64", "required": false, "max_bytes": 8}
            ],
            "returns": {"value_type": "string", "max_bytes": 60000},
            "capabilities": ["local_data_read"],
            "side_effect": "pure",
            "max_request_bytes": 60000,
            "host_binding": "in-process-worker",
            "failure_types": ["adapter_bad_parameters", "adapter_output_limit"],
            "max_execution_ms": 1000
        }));
        self.pins.insert("local-json".to_owned(), pin);
    }

    fn define_validate_tool(&mut self) {
        let pin = self.define(json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "local-validate",
            "version": "1.0.0",
            "implementation_id": "local-validate",
            "implementation_version": "1.0.0",
            "params": [
                {"name": "left", "value_type": "string", "required": true, "max_bytes": 30000},
                {"name": "right", "value_type": "string", "required": true, "max_bytes": 30000},
                {"name": "parse_json", "value_type": "bool", "required": false, "max_bytes": 8},
                {"name": "required", "value_type": "string", "required": false, "max_bytes": 2048},
                {"name": "expect_equal", "value_type": "bool", "required": false, "max_bytes": 8}
            ],
            "returns": {"value_type": "string", "max_bytes": 60000},
            "capabilities": ["local_data_read"],
            "side_effect": "pure",
            "max_request_bytes": 60000,
            "host_binding": "in-process-worker",
            "failure_types": ["adapter_bad_parameters", "adapter_output_limit"],
            "max_execution_ms": 1000
        }));
        self.pins.insert("local-validate".to_owned(), pin);
    }

    fn pin_json(&self, id: &str) -> Value {
        let pin = &self.pins[id];
        json!({"tool_id": pin.tool_id, "version": pin.version, "definition_digest": pin.definition_digest})
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(facility) = af_composition::ExecutionFacility::global() {
            let _ = facility.close(2000);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn direct_harness(id: &str, implementation: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": id,
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "work", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0", "implementation": implementation},
            {"id": "main", "kind": "sequence", "children": ["work"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "work", "to_port": "in"}],
        "budgets": {"model_calls": 10, "tool_calls": 10, "advance_turns": 128}
    })
}

fn roundtrip_harness(
    id: &str,
    model: &str,
    tool: &str,
    profile: Option<&str>,
    request_cap: usize,
) -> Value {
    let mut m1 = json!({"id": "m1", "kind": "model", "component": "model-a", "behavior": "react_model", "prefix": tool, "version": "1.0.0", "implementation": model});
    let mut m2 = m1.clone();
    m2["id"] = json!("m2");
    if let Some(profile) = profile {
        m1["profile"] = json!(profile);
        m2["profile"] = json!(profile);
    }
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": id,
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            m1,
            {"id": "t1", "kind": "tool", "component": "tool-a", "behavior": "echo", "version": "1.0.0", "implementation": tool,
             "policy": {"max_request_bytes": request_cap, "completion_timeout_ms": 2000, "side_effect": "pure"}},
            m2,
            {"id": "main", "kind": "sequence", "children": ["m1", "t1", "m2"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m2", "to_port": "context"}
        ],
        "budgets": {"model_calls": 10, "tool_calls": 10, "advance_turns": 128}
    })
}

#[derive(Debug)]
struct AgentHandle {
    session: String,
    workflow: Value,
    bindings: Value,
    definition_digest: String,
}

fn register_agent(fixture: &mut Fixture, harness: &Value, agent_id: &str) -> AgentHandle {
    let assembled = ok(
        &mut fixture.manager,
        "studio.harness.assemble",
        json!({
            "session_id": fixture.sid,
            "document": harness,
        }),
    );
    let implementation_rows = assembled["implementation_bindings"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let bindings = implementation_rows
        .iter()
        .map(|row| {
            json!({
                "component": row["component"],
                "adapter_id": row["implementation_id"],
                "role": if row["role"] == "tool" { "tool" } else { "agent" }
            })
        })
        .collect::<Vec<_>>();
    let mut tool_pins = Map::new();
    for row in &implementation_rows {
        if row["role"] == "tool" {
            let component = row["component"].as_str().expect("component").to_owned();
            let adapter = row["implementation_id"].as_str().expect("implementation");
            tool_pins.insert(component, fixture.pin_json(adapter));
        }
    }
    let capabilities = vec!["local_data_read", agent_id, "tool-a", "note-model"]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let registered = ok(
        &mut fixture.manager,
        "agent.definition.register",
        json!({
            "session_id": fixture.sid,
            "id": agent_id,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings,
            "capabilities": capabilities,
            "tool_pins": tool_pins,
        }),
    );
    let instance = ok(
        &mut fixture.manager,
        "agent.instantiate",
        json!({
            "session_id": fixture.sid,
            "definition": agent_id,
            "version": "1.0.0",
            "name": "primary",
        }),
    );
    let instance_id = instance["instance_id"]
        .as_str()
        .expect("instance")
        .to_owned();
    let profile_rows = assembled["profile_bindings"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !profile_rows.is_empty() {
        ok(
            &mut fixture.manager,
            "studio.instance.seal",
            json!({
                "session_id": fixture.sid,
                "instance_id": instance_id,
                "profiles": profile_rows.iter().map(|row| json!({
                    "component": row["component"],
                    "profile_id": row["profile_id"],
                    "profile_version": row["profile_version"]
                })).collect::<Vec<_>>()
            }),
        );
    }
    let opened = ok(
        &mut fixture.manager,
        "agent.session.open",
        json!({
            "session_id": fixture.sid,
            "instance": instance_id,
            "name": "acceptance",
        }),
    );
    AgentHandle {
        session: opened["agent_session_id"]
            .as_str()
            .expect("agent session")
            .to_owned(),
        workflow: assembled["document"].clone(),
        bindings: json!(bindings),
        definition_digest: registered["definition_digest"]
            .as_str()
            .expect("definition digest")
            .to_owned(),
    }
}

fn submit_and_drive(
    fixture: &mut Fixture,
    agent: &AgentHandle,
    run_id: &str,
    task: &str,
) -> String {
    ok(
        &mut fixture.manager,
        "agent.task.submit",
        json!({
            "session_id": fixture.sid,
            "agent_session": agent.session,
            "task": task,
            "run_id": run_id,
        }),
    );
    for _ in 0..512 {
        let progress = ok(
            &mut fixture.manager,
            "agent.task.advance",
            json!({
                "session_id": fixture.sid,
                "agent_session": agent.session,
                "run_id": run_id,
                "max_turns": 1,
            }),
        );
        if let Some(terminal) = progress["terminal"].as_str() {
            return terminal.to_owned();
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("run {run_id} did not reach a terminal")
}

fn conversation(fixture: &mut Fixture, agent: &AgentHandle) -> String {
    ok(
        &mut fixture.manager,
        "agent.conversation",
        json!({
            "session_id": fixture.sid,
            "agent_session": agent.session,
        }),
    )
    .to_string()
}

fn calls(fixture: &mut Fixture, run_id: &str) -> Vec<Value> {
    ok(
        &mut fixture.manager,
        "agent.run.calls",
        json!({
            "session_id": fixture.sid,
            "run_id": run_id,
        }),
    )["calls"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn encoded(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(name, value)| {
            format!(
                "{name}={}",
                af_composition::extension::encode_param_value_segment(value)
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

fn json_text(value: &Value) -> String {
    format!("json:{value}")
}

#[test]
fn case_a_text_search_executes_real_data_through_worker_and_reducer() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("case-a");
    let agent = register_agent(
        &mut fixture,
        &direct_harness("case-a-agent", "local-search"),
        "case-a-agent",
    );
    let task = encoded(&[
        ("text", "harbor log\n港口日志：北泊位开放\nmountain"),
        ("query", "港口"),
    ]);
    assert_eq!(
        submit_and_drive(&mut fixture, &agent, "run-case-a", &task),
        "succeeded"
    );
    let transcript = conversation(&mut fixture, &agent);
    assert!(transcript.contains("港口日志：北泊位开放"), "{transcript}");
    assert!(transcript.contains("\\\"count\\\":1"), "{transcript}");
    let rows = calls(&mut fixture, "run-case-a");
    assert!(
        rows.iter().any(|row| row["kind"] == "tool"
            && row["outcome"] == "observation"
            && row["tool_definition"]["version"] == "1.0.0"),
        "{rows:?}"
    );
}

#[test]
fn case_b_json_skill_produces_input_dependent_filtering_validation_results() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("case-b");
    let agent = register_agent(
        &mut fixture,
        &direct_harness("case-b-agent", "local-json"),
        "case-b-agent",
    );
    let document = json!({"records": [
        {"id": "r1", "title": "港口日志", "status": "open"},
        {"id": "r2", "title": "harbor log", "status": "closed"}
    ]});
    for (status, run_id, expected, absent) in [
        ("open", "run-case-b-open", "r1", "r2"),
        ("closed", "run-case-b-closed", "r2", "r1"),
    ] {
        let task = encoded(&[
            ("document", &json_text(&document)),
            ("path", "/records"),
            (
                "where",
                &json_text(&json!({"path": "/status", "equals": status})),
            ),
            ("select", &json_text(&json!(["/id", "/title"]))),
        ]);
        assert_eq!(
            submit_and_drive(&mut fixture, &agent, run_id, &task),
            "succeeded"
        );
        let report = ok(
            &mut fixture.manager,
            "agent.run.report",
            json!({
                "session_id": fixture.sid,
                "run_id": run_id,
            }),
        );
        let run_output = report["outputs"].to_string();
        assert!(run_output.contains(expected), "{run_output}");
        assert!(
            !run_output.contains(&format!("\\\"id\\\":\\\"{absent}\\\"")),
            "{run_output}"
        );
    }
    let validate_agent = register_agent(
        &mut fixture,
        &direct_harness("case-b-validator", "local-validate"),
        "case-b-validator",
    );
    let validation = encoded(&[
        ("left", &json_text(&document)),
        ("right", &json_text(&document)),
        ("parse_json", "true"),
        (
            "required",
            &json_text(&json!([{"path": "/records", "type": "array"}])),
        ),
        ("expect_equal", "true"),
    ]);
    assert_eq!(
        submit_and_drive(
            &mut fixture,
            &validate_agent,
            "run-case-b-validation",
            &validation
        ),
        "succeeded"
    );
    assert!(conversation(&mut fixture, &validate_agent).contains("\\\"valid\\\":true"));
}

#[test]
fn case_c_two_agents_share_tool_with_independent_profiles_scopes_and_budgets() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("case-c");
    for (profile, model_budget, tool_budget, call_limit) in
        [("profile-a", 2, 1, 1), ("profile-b", 4, 2, 2)]
    {
        ok(
            &mut fixture.manager,
            "studio.profile.register",
            json!({
                "session_id": fixture.sid,
                "profile": {
                    "format": "agentflow.adapter-profile.experimental",
                    "profile_id": profile,
                    "profile_version": "1.0.0",
                    "implementation_id": "react-model",
                    "implementation_version": "1.0.0",
                    "kind": "model",
                    "config": {"default_tool": "local-search", "final_on_observation": "true"},
                    "tool_catalog": ["local-search"],
                    "tool_call_limit": call_limit,
                    "prompt_template": "task={task}\nobs={observation}",
                    "context_fields": ["task", "observation"],
                    "input_type": "string",
                    "output_type": "string",
                    "failure_types": ["capability"],
                    "model_budget": model_budget,
                    "tool_budget": tool_budget
                }
            }),
        );
    }
    let mut profile_digests = std::collections::BTreeSet::new();
    let mut definition_pins = std::collections::BTreeSet::new();
    for (name, profile, request_cap, text, other) in [
        (
            "case-c-agent-a",
            "profile-a",
            512,
            "alpha-scope\n港口A",
            "港口B",
        ),
        (
            "case-c-agent-b",
            "profile-b",
            2048,
            "beta-scope\n港口B",
            "港口A",
        ),
    ] {
        let harness = roundtrip_harness(
            name,
            "react-model",
            "local-search",
            Some(profile),
            request_cap,
        );
        let agent = register_agent(&mut fixture, &harness, name);
        let task = encoded(&[("text", text), ("query", "港口")]);
        let run_id = format!("run-{name}");
        assert_eq!(
            submit_and_drive(&mut fixture, &agent, &run_id, &task),
            "succeeded"
        );
        let transcript = conversation(&mut fixture, &agent);
        let own_marker = text.lines().last().expect("own data marker");
        assert!(transcript.contains(own_marker), "{transcript}");
        assert!(
            !transcript.contains(other),
            "cross-agent data scope leaked: {transcript}"
        );
        let rows = calls(&mut fixture, &run_id);
        let observation = rows
            .iter()
            .find(|row| row["kind"] == "tool" && row["outcome"] == "observation")
            .unwrap_or_else(|| panic!("tool observation for {name}: {rows:?}"));
        profile_digests.insert(
            observation["profile_digest"]
                .as_str()
                .expect("profile digest")
                .to_owned(),
        );
        definition_pins.insert(observation["tool_definition"].to_string());
    }
    assert_eq!(
        profile_digests.len(),
        2,
        "independent profile/budget scopes"
    );
    assert_eq!(
        definition_pins.len(),
        1,
        "the exact ToolDefinition is genuinely shared"
    );
}

#[test]
fn case_d_model_tool_result_enters_second_round_and_replay_calls_nothing() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("case-d");
    let args = encoded(&[("text", "港口日志\nmountain"), ("query", "港口")]);
    ok(
        &mut fixture.manager,
        "extension.provider.transport.register",
        json!({
            "session_id": fixture.sid,
            "provider_id": "offline-provider",
            "model_id": "roundtrip-model",
            "model_version": "1.0.0",
            "protocol": "openai-style",
            "turns": [
                {"finish": "tool_use", "tool_calls": [{"call_id": "call-local-1", "tool": "local-search", "arguments": args}]},
                {"finish": "stop", "content": "final after actual local data"}
            ]
        }),
    );
    let search_pin = fixture.pin_json("local-search");
    ok(
        &mut fixture.manager,
        "extension.provider.model.bind",
        json!({
            "session_id": fixture.sid,
            "provider_id": "offline-provider",
            "model_id": "roundtrip-model",
            "adapter_id": "offline-roundtrip-model",
            "version": "1.0.0",
            "protocol": "openai-style",
            "tools": ["local-search"],
            "tool_pins": {"local-search": search_pin},
            "context_fields": ["task", "observation"]
        }),
    );
    let agent = register_agent(
        &mut fixture,
        &roundtrip_harness(
            "case-d-agent",
            "offline-roundtrip-model",
            "local-search",
            None,
            4096,
        ),
        "case-d-agent",
    );
    assert_eq!(
        submit_and_drive(
            &mut fixture,
            &agent,
            "run-case-d",
            "encoded request is declared by the offline turn"
        ),
        "succeeded"
    );
    let transcript = conversation(&mut fixture, &agent);
    assert!(
        transcript.contains("final after actual local data"),
        "{transcript}"
    );
    assert!(transcript.contains("港口日志"), "{transcript}");
    let exchanges = ok(
        &mut fixture.manager,
        "extension.provider.exchange.list",
        json!({
            "session_id": fixture.sid,
            "provider_id": "offline-provider",
            "model_id": "roundtrip-model",
        }),
    )["exchanges"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(exchanges.len() >= 2, "{exchanges:?}");
    let second_request = exchanges[1]["wire_request"].to_string();
    assert!(second_request.contains("港口日志"), "{second_request}");
    assert!(second_request.contains("json:"), "{second_request}");
    let replay = ok(
        &mut fixture.manager,
        "agent.run.replay_existing",
        json!({
            "session_id": fixture.sid,
            "run_id": "run-case-d",
        }),
    );
    assert_eq!(replay["matches"], true, "{replay}");
    assert_eq!(replay["handler_calls"], 0, "{replay}");
}

#[test]
fn case_e_skill_limit_precedes_parent_budget_before_third_model_call() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("case-e");
    let mut skill = json!({
        "format": "agentflow.skill.experimental",
        "format_version": 1,
        "id": "bounded-models",
        "version": "1.0.0",
        "name": "Bounded models",
        "description": "Three authored model steps with a two-call Skill ceiling",
        "purpose": "resource-contract",
        "module": {
            "format": "agentflow.module.experimental",
            "format_version": 1,
            "id": "bounded-models",
            "version": "1.0.0",
            "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
            "outputs": [],
            "params": [],
            "capabilities": ["note-model"],
            "body": {
                "root": "seq",
                "nodes": [
                    {"id": "input", "kind": "input", "name": "task", "value_type": "string"},
                    {"id": "m1", "kind": "agent", "component": "note-model"},
                    {"id": "m2", "kind": "agent", "component": "note-model"},
                    {"id": "m3", "kind": "agent", "component": "note-model"},
                    {"id": "seq", "kind": "sequence", "children": ["m1", "m2", "m3"]}
                ],
                "edges": [
                    {"from": "input", "from_port": "out", "to": "m1", "to_port": "in"},
                    {"from": "input", "from_port": "out", "to": "m2", "to_port": "in"},
                    {"from": "input", "from_port": "out", "to": "m3", "to_port": "in"}
                ]
            }
        },
        "requirements": {"models": ["note-model"], "tools": [], "capabilities": ["note-model"]},
        "dependencies": {},
        "constraints": {"max_turns": 8, "max_model_calls": 2, "max_tool_calls": 2, "effects": "read"},
        "failure_outputs": []
    });
    skill["digest"] = json!(
        af_composition::parse_skill(&skill.to_string())
            .expect("skill")
            .digest_hex()
    );
    let instance = json!({
        "id": "step", "kind": "module", "module": "bounded-models", "version": "1.0.0",
        "digest": af_composition::parse_skill(&skill.to_string()).expect("skill").module.digest_hex(),
        "skill_digest": skill["digest"]
    });
    let document = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "case-e-skill-budget",
        "root": "main",
        "components": [{"name": "note-model", "version": "sim-1", "role": "agent", "behavior": "react_model_final", "prefix": "x", "assembly_pin": "experimental-sim/note-model@sim-1", "support": "simulated"}],
        "skills": [skill],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            instance,
            {"id": "main", "kind": "sequence", "children": ["step"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "step", "to_port": "task"}],
        "budgets": {"model_calls": 10, "tool_calls": 10, "advance_turns": 128}
    });
    ok(
        &mut fixture.manager,
        "agent.definition.register",
        json!({
            "session_id": fixture.sid,
            "id": "case-e-agent",
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": document,
            "bindings": [{"component": "note-model", "adapter_id": "react-model", "role": "agent"}],
            "capabilities": ["note-model"],
        }),
    );
    let instance = ok(
        &mut fixture.manager,
        "agent.instantiate",
        json!({
            "session_id": fixture.sid, "definition": "case-e-agent", "version": "1.0.0", "name": "primary"
        }),
    );
    let opened = ok(
        &mut fixture.manager,
        "agent.session.open",
        json!({
            "session_id": fixture.sid, "instance": instance["instance_id"], "name": "budget"
        }),
    );
    let agent = AgentHandle {
        session: opened["agent_session_id"]
            .as_str()
            .expect("session")
            .to_owned(),
        workflow: Value::Null,
        bindings: Value::Null,
        definition_digest: String::new(),
    };
    assert_eq!(
        submit_and_drive(&mut fixture, &agent, "run-case-e", "three model steps"),
        "failed"
    );
    let rows = calls(&mut fixture, "run-case-e");
    let model_calls = rows
        .iter()
        .filter(|row| row["kind"] == "model" && row["outcome"] == "action")
        .count();
    assert_eq!(
        model_calls, 2,
        "third model call reached execution: {rows:?}"
    );
    let report = ok(
        &mut fixture.manager,
        "agent.run.report",
        json!({"session_id": fixture.sid, "run_id": "run-case-e"}),
    );
    assert!(
        report["budget_refusal_rows"]
            .to_string()
            .contains("skill_model_calls:step"),
        "{report}"
    );
}

fn skill_tool_document(max_turns: u32, effects: &str, behavior: &str) -> Value {
    let mut skill = json!({
        "format": "agentflow.skill.experimental", "format_version": 1,
        "id": "closure-tool", "version": "1.0.0", "name": "Closure tool",
        "description": "One actual tool occurrence for turn/effect closure", "purpose": "closure",
        "module": {
            "format": "agentflow.module.experimental", "format_version": 1,
            "id": "closure-tool", "version": "1.0.0",
            "inputs": [{"name": "in-1", "value_type": "string", "required": true, "default": null}],
            "outputs": [], "params": [], "capabilities": ["tool-a"],
            "body": {
                "root": "work",
                "nodes": [
                    {"id": "boundary-in-1", "kind": "input", "name": "in-1", "value_type": "string"},
                    {"id": "work", "kind": "tool", "component": "tool-a"}
                ],
                "edges": [{"from": "boundary-in-1", "from_port": "out", "to": "work", "to_port": "in"}]
            }
        },
        "requirements": {"models": [], "tools": ["tool-a"], "capabilities": []},
        "dependencies": {},
        "constraints": {"max_turns": max_turns, "max_tool_calls": 8, "effects": effects},
        "failure_outputs": []
    });
    skill["digest"] = json!(
        af_composition::parse_skill(&skill.to_string())
            .expect("skill")
            .digest_hex()
    );
    let module_digest = af_composition::parse_skill(&skill.to_string())
        .expect("skill")
        .module
        .digest_hex();
    json!({
        "format": "agentflow.workflow.experimental", "format_version": 1,
        "name": "closure-tool-flow", "root": "step",
        "components": [{
            "name": "tool-a", "version": "sim-1", "role": "tool", "behavior": behavior,
            "prefix": "key=topic;scope=alpha;identity=alpha-snapshot;next_version=2",
            "assembly_pin": "experimental-sim/tool-a@sim-1", "support": "simulated"
        }],
        "skills": [skill],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "step", "kind": "module", "module": "closure-tool", "version": "1.0.0",
             "digest": module_digest, "skill_digest": af_composition::parse_skill(&skill.to_string()).expect("skill").digest_hex()}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "step", "to_port": "in-1"}],
        "budgets": {"model_calls": 10, "tool_calls": 10, "advance_turns": 128}
    })
}

fn register_document_agent(
    fixture: &mut Fixture,
    document: Value,
    agent_id: &str,
    bindings: Value,
    capabilities: Vec<String>,
    tool_pins: Value,
) -> AgentHandle {
    let registered = ok(
        &mut fixture.manager,
        "agent.definition.register",
        json!({
            "session_id": fixture.sid,
            "id": agent_id,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": document,
            "bindings": bindings,
            "capabilities": capabilities,
            "tool_pins": tool_pins,
        }),
    );
    let instance = ok(
        &mut fixture.manager,
        "agent.instantiate",
        json!({
            "session_id": fixture.sid, "definition": agent_id, "version": "1.0.0", "name": "primary"
        }),
    );
    let opened = ok(
        &mut fixture.manager,
        "agent.session.open",
        json!({
            "session_id": fixture.sid, "instance": instance["instance_id"], "name": "closure"
        }),
    );
    drop((bindings, capabilities, tool_pins));
    AgentHandle {
        session: opened["agent_session_id"]
            .as_str()
            .expect("session")
            .to_owned(),
        workflow: document,
        bindings: json!([]),
        definition_digest: registered["definition_digest"]
            .as_str()
            .expect("digest")
            .to_owned(),
    }
}

fn drive_to_cap(fixture: &mut Fixture, agent: &AgentHandle, run_id: &str, task: &str) -> Value {
    ok(
        &mut fixture.manager,
        "agent.task.submit",
        json!({
            "session_id": fixture.sid, "agent_session": agent.session, "task": task, "run_id": run_id
        }),
    );
    for _ in 0..128 {
        let progress = ok(
            &mut fixture.manager,
            "agent.task.advance",
            json!({
                "session_id": fixture.sid,
                "agent_session": agent.session,
                "run_id": run_id,
                "max_turns": 1,
            }),
        );
        if progress["turn_cap_reached"] == true || progress["terminal"].is_string() {
            return progress;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("run {run_id} did not reach a cap or terminal")
}

#[test]
fn case_e2_skill_max_turns_pauses_before_next_turn_and_allows_exact_completion() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut capped = Fixture::new("turns-capped");
    let document = skill_tool_document(3, "read", "echo");
    let capped_pin = capped.pin_json("local-search");
    let agent = register_document_agent(
        &mut capped,
        document,
        "turns-capped-agent",
        json!([{"component": "tool-a", "adapter_id": "local-search", "role": "tool"}]),
        vec!["local_data_read".to_owned(), "tool-a".to_owned()],
        json!({"tool-a": capped_pin}),
    );
    let task = encoded(&[("text", "alpha\nbeta"), ("query", "alpha")]);
    let progress = drive_to_cap(&mut capped, &agent, "run-turns-capped", &task);
    assert_eq!(progress["turn_cap_reached"], true, "{progress}");
    assert!(
        progress["skill_turn_caps"].to_string().contains("step"),
        "{progress}"
    );
    assert!(progress["terminal"].is_null(), "{progress}");
    assert!(
        calls(&mut capped, "run-turns-capped")
            .iter()
            .all(|row| row["outcome"] != "observation")
    );
    let cancelled = ok(
        &mut capped.manager,
        "agent.task.cancel",
        json!({
            "session_id": capped.sid,
            "agent_session": agent.session,
            "run_id": "run-turns-capped",
        }),
    );
    assert_eq!(cancelled["terminal"], "cancelled", "{cancelled}");
    if let Some(facility) = af_composition::ExecutionFacility::global() {
        let _ = facility.close(2000);
    }

    let mut completed = Fixture::new("turns-complete");
    let document = skill_tool_document(4, "read", "echo");
    let completed_pin = completed.pin_json("local-search");
    let agent = register_document_agent(
        &mut completed,
        document,
        "turns-complete-agent",
        json!([{"component": "tool-a", "adapter_id": "local-search", "role": "tool"}]),
        vec!["local_data_read".to_owned(), "tool-a".to_owned()],
        json!({"tool-a": completed_pin}),
    );
    let task = encoded(&[("text", "alpha\nbeta"), ("query", "alpha")]);
    assert_eq!(
        submit_and_drive(&mut completed, &agent, "run-turns-complete", &task),
        "succeeded"
    );
    assert!(conversation(&mut completed, &agent).contains("alpha"));
}

#[test]
fn case_e3_unknown_effect_is_refused_before_execution_but_pure_tool_is_allowed() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("effects-unknown");
    let document = skill_tool_document(8, "write", "memory_propose");
    let agent = register_document_agent(
        &mut fixture,
        document,
        "effects-unknown-agent",
        json!([]),
        vec!["tool-a".to_owned()],
        json!({}),
    );
    let progress = drive_to_cap(&mut fixture, &agent, "run-effects-unknown", "key=topic");
    assert_eq!(progress["terminal"], "failed", "{progress}");
    let report = ok(
        &mut fixture.manager,
        "agent.run.report",
        json!({
            "session_id": fixture.sid, "run_id": "run-effects-unknown"
        }),
    );
    assert!(
        report["budget_refusal_rows"]
            .to_string()
            .contains("skill_effects:step"),
        "{report}"
    );
    assert!(
        calls(&mut fixture, "run-effects-unknown")
            .iter()
            .all(|row| row["outcome"] != "observation")
    );
    if let Some(facility) = af_composition::ExecutionFacility::global() {
        let _ = facility.close(2000);
    }

    let mut pure = Fixture::new("effects-pure");
    let document = skill_tool_document(8, "none", "echo");
    let pure_pin = pure.pin_json("local-search");
    let agent = register_document_agent(
        &mut pure,
        document,
        "effects-pure-agent",
        json!([{"component": "tool-a", "adapter_id": "local-search", "role": "tool"}]),
        vec!["local_data_read".to_owned(), "tool-a".to_owned()],
        json!({"tool-a": pure_pin}),
    );
    let task = encoded(&[("text", "alpha\nbeta"), ("query", "alpha")]);
    assert_eq!(
        submit_and_drive(&mut pure, &agent, "run-effects-pure", &task),
        "succeeded"
    );
}

#[test]
fn case_j_result_rejection_retains_actual_call_and_profile_budget() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("result-reject");
    let reject_pin = fixture.define(json!({
        "format": "agentflow.tool-definition.experimental",
        "tool_id": "local-search",
        "version": "1.0.0-reject",
        "implementation_id": "local-search",
        "implementation_version": "1.0.0",
        "params": [
            {"name": "text", "value_type": "string", "required": true, "max_bytes": 60000},
            {"name": "query", "value_type": "string", "required": true, "max_bytes": 1024}
        ],
        "returns": {"value_type": "string", "max_bytes": 8},
        "capabilities": ["local_data_read"],
        "side_effect": "pure",
        "max_request_bytes": 60000,
        "host_binding": "in-process-worker",
        "failure_types": ["adapter_bad_parameters", "adapter_output_limit"],
        "max_execution_ms": 1000
    }));
    fixture.pins.insert("local-search".to_owned(), reject_pin);
    ok(
        &mut fixture.manager,
        "studio.profile.register",
        json!({
            "session_id": fixture.sid,
            "profile": {
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": "reject-profile",
                "profile_version": "1.0.0",
                "implementation_id": "react-model",
                "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": "local-search", "final_on_observation": "true"},
                "tool_catalog": ["local-search"],
                "tool_call_limit": 1,
                "prompt_template": "task={task}\nobs={observation}",
                "context_fields": ["task", "observation"],
                "input_type": "string", "output_type": "string",
                "failure_types": ["capability", "output_limit"],
                "model_budget": 4,
                "tool_budget": 1
            }
        }),
    );
    let agent = register_agent(
        &mut fixture,
        &roundtrip_harness(
            "result-reject-agent",
            "react-model",
            "local-search",
            Some("reject-profile"),
            4096,
        ),
        "result-reject-agent",
    );
    let task = encoded(&[
        ("text", "a result longer than eight bytes"),
        ("query", "result"),
    ]);
    assert_eq!(
        submit_and_drive(&mut fixture, &agent, "run-result-reject", &task),
        "failed"
    );
    let rows = calls(&mut fixture, "run-result-reject");
    assert!(
        rows.iter().any(|row| row["outcome"] == "observation"),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row["outcome"] == "adapter_output_limit"),
        "{rows:?}"
    );
    let digest = rows
        .iter()
        .find(|row| row["outcome"] == "observation")
        .and_then(|row| row["profile_digest"].as_str())
        .expect("owner profile digest")
        .to_owned();
    let budget = ok(
        &mut fixture.manager,
        "studio.effect.host",
        json!({
            "session_id": fixture.sid
        }),
    );
    assert_eq!(
        budget["profile_budget"]["tool_executions"][digest], 1,
        "{budget}"
    );
}

#[test]
fn case_k_executing_cancel_retains_model_call_and_budget_without_tool_execution() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("executing-cancel");
    let echo_pin = fixture.define(json!({
        "format": "agentflow.tool-definition.experimental",
        "tool_id": "echo", "version": "1.0.0",
        "implementation_id": "echo", "implementation_version": "1.0.0",
        "params": [{"name": "query", "value_type": "string", "required": true, "max_bytes": 256}],
        "returns": {"value_type": "string", "max_bytes": 256},
        "capabilities": [], "side_effect": "pure", "max_request_bytes": 4096
    }));
    fixture.pins.insert("echo".to_owned(), echo_pin);
    ok(
        &mut fixture.manager,
        "studio.liveprovider.register_blocking_fixture",
        json!({
            "session_id": fixture.sid
        }),
    );
    ok(
        &mut fixture.manager,
        "extension.provider.model.bind",
        json!({
            "session_id": fixture.sid,
            "provider_id": "fixture-blocking",
            "model_id": "plan-model-blocking",
            "adapter_id": "blocking-model",
            "version": "1.0.0",
            "protocol": "openai-style",
            "tools": ["echo"]
        }),
    );
    ok(
        &mut fixture.manager,
        "studio.profile.register",
        json!({
            "session_id": fixture.sid,
            "profile": {
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": "cancel-profile",
                "profile_version": "1.0.0",
                "implementation_id": "blocking-model",
                "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": "echo", "final_on_observation": "true"},
                "tool_catalog": ["echo"], "tool_call_limit": 1,
                "prompt_template": "task={task}\nobs={observation}",
                "context_fields": ["task", "observation"],
                "input_type": "string", "output_type": "string",
                "failure_types": ["capability"], "model_budget": 4, "tool_budget": 1
            }
        }),
    );
    let agent = register_agent(
        &mut fixture,
        &roundtrip_harness(
            "executing-cancel-agent",
            "blocking-model",
            "echo",
            Some("cancel-profile"),
            4096,
        ),
        "executing-cancel-agent",
    );
    ok(
        &mut fixture.manager,
        "agent.task.submit",
        json!({
            "session_id": fixture.sid,
            "agent_session": agent.session,
            "task": "research tides",
            "run_id": "run-executing-cancel"
        }),
    );
    let mut reached_execution = false;
    for _ in 0..100 {
        let progress = ok(
            &mut fixture.manager,
            "agent.task.advance",
            json!({
                "session_id": fixture.sid,
                "agent_session": agent.session,
                "run_id": "run-executing-cancel",
                "max_turns": 1,
            }),
        );
        assert!(
            progress["terminal"].is_null(),
            "run ended before executing: {progress}"
        );
        let host = ok(
            &mut fixture.manager,
            "studio.effect.host",
            json!({"session_id": fixture.sid}),
        );
        if host["worker_facility"]["leases"]
            .as_array()
            .is_some_and(|leases| {
                leases.iter().any(|lease| {
                    lease["state"] == "executing" && lease["started_at_ms"].is_number()
                })
            })
        {
            reached_execution = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(reached_execution, "the model never entered execution");
    let cancelled = ok(
        &mut fixture.manager,
        "agent.task.cancel",
        json!({
            "session_id": fixture.sid,
            "agent_session": agent.session,
            "run_id": "run-executing-cancel"
        }),
    );
    assert!(cancelled["terminal"] != "succeeded", "{cancelled}");
    ok(
        &mut fixture.manager,
        "studio.liveprovider.release_blocking_fixture",
        json!({
            "session_id": fixture.sid
        }),
    );
    for _ in 0..128 {
        let observation = ok(
            &mut fixture.manager,
            "agent.task.observation",
            json!({
                "session_id": fixture.sid,
                "agent_session": agent.session,
                "run_id": "run-executing-cancel"
            }),
        );
        if observation["terminal"].is_string() {
            break;
        }
        let progress = ok(
            &mut fixture.manager,
            "agent.task.advance",
            json!({
                "session_id": fixture.sid,
                "agent_session": agent.session,
                "run_id": "run-executing-cancel",
                "max_turns": 1,
            }),
        );
        if progress["terminal"].is_string() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let rows = calls(&mut fixture, "run-executing-cancel");
    assert!(
        rows.iter()
            .any(|row| row["kind"] == "agent" && row["outcome"] == "deferred_dispatch"),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .all(|row| row["kind"] != "tool" || row["outcome"] != "observation"),
        "{rows:?}"
    );
    let budget = ok(
        &mut fixture.manager,
        "studio.effect.host",
        json!({
            "session_id": fixture.sid
        }),
    );
    let model_calls = budget["profile_budget"]["model_calls"]
        .as_object()
        .expect("model calls");
    assert!(
        model_calls.values().any(|value| value.as_u64() == Some(1)),
        "{budget}"
    );
}

fn prompt_skill_document(wired: bool) -> Value {
    let mut skill = json!({
        "format": "agentflow.skill.experimental", "format_version": 1,
        "id": "strict-prompt-skill", "version": "1.0.0", "name": "Strict prompt",
        "description": "Actual prompt/context dependency binding", "purpose": "dependency-proof",
        "module": {
            "format": "agentflow.module.experimental", "format_version": 1,
            "id": "strict-prompt-skill", "version": "1.0.0",
            "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
            "outputs": [{"name": "result", "value_type": "string", "required": true, "default": null}],
            "params": [], "capabilities": ["note-model", "tool-a", "shared-prompt"],
            "body": {
                "root": "seq",
                "nodes": [
                    {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
                    {"id": "prompt", "kind": "tool", "component": "shared-prompt"},
                    {"id": "model", "kind": "agent", "component": "note-model"},
                    {"id": "tool", "kind": "tool", "component": "tool-a"},
                    {"id": "model-2", "kind": "agent", "component": "note-model"},
                    {"id": "seq", "kind": "sequence", "children": ["prompt", "model", "tool", "model-2"]},
                    {"id": "out-result", "kind": "output", "name": "result"}
                ],
                "edges": [
                    {"from": "in-task", "from_port": "out", "to": "prompt", "to_port": "in"},
                    {"from": "in-task", "from_port": "out", "to": "model-2", "to_port": "in"},
                    {"from": "model", "from_port": "out", "to": "tool", "to_port": "in"},
                    {"from": "tool", "from_port": "out", "to": "model-2", "to_port": "context"},
                    {"from": "model-2", "from_port": "out", "to": "out-result", "to_port": "in"}
                ]
            }
        },
        "requirements": {"models": ["note-model"], "tools": ["tool-a"], "capabilities": ["local_data_read", "tool-a"]},
        "dependencies": {"prompt": ["note-template"], "context": ["task"], "memory": []},
        "constraints": {"max_turns": 32, "max_model_calls": 4, "max_tool_calls": 2, "effects": "read"},
        "failure_outputs": ["result"]
    });
    if wired {
        skill["module"]["body"]["edges"]
            .as_array_mut()
            .expect("edges")
            .insert(
                2,
                json!({
                    "from": "prompt", "from_port": "out", "to": "model", "to_port": "in"
                }),
            );
    } else {
        skill["module"]["body"]["edges"]
            .as_array_mut()
            .expect("edges")
            .insert(
                2,
                json!({
                    "from": "in-task", "from_port": "out", "to": "model", "to_port": "in"
                }),
            );
    }
    skill["digest"] = json!(
        af_composition::parse_skill(&skill.to_string())
            .expect("skill")
            .digest_hex()
    );
    let digest = af_composition::parse_skill(&skill.to_string())
        .expect("skill")
        .module
        .digest_hex();
    json!({
        "format": "agentflow.workflow.experimental", "format_version": 1,
        "name": "strict-prompt-flow", "root": "seq",
        "components": [
            {"name": "note-model", "version": "sim-1", "role": "agent", "behavior": "react_model", "prefix": "local-search", "assembly_pin": "experimental-sim/note-model@sim-1", "support": "simulated"},
            {"name": "tool-a", "version": "sim-1", "role": "tool", "behavior": "echo", "prefix": "local", "assembly_pin": "experimental-sim/tool-a@sim-1", "support": "simulated"},
            {"name": "shared-prompt", "version": "sim-1", "role": "tool", "behavior": "prompt", "prefix": "text={in};query=港口", "assembly_pin": "experimental-sim/shared-prompt@sim-1", "support": "simulated"}
        ],
        "skills": [skill],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "step", "kind": "module", "module": "strict-prompt-skill", "version": "1.0.0", "digest": digest, "skill_digest": skill["digest"]},
            {"id": "seq", "kind": "sequence", "children": ["step"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "step", "to_port": "task"}],
        "budgets": {"model_calls": 10, "tool_calls": 10, "advance_turns": 128}
    })
}

fn strict_prompt_bindings(document: &Value, profile_digest: &str) -> Value {
    let skill = &document["skills"][0];
    let parsed = af_composition::WorkflowDocument::parse(&document.to_string()).expect("document");
    let registry =
        af_composition::ComponentRegistry::from_document(&parsed).expect("component registry");
    let prompt = registry
        .resolve(
            "shared-prompt",
            "sim-1",
            "experimental-sim/shared-prompt@sim-1",
        )
        .expect("prompt implementation");
    let identity = prompt.implementation.implementation_digest.clone();
    json!([{
        "skill_id": skill["id"],
        "skill_version": skill["version"],
        "skill_digest": skill["digest"],
        "prompt": {"note-template": {
            "kind": "prompt_component", "component": "shared-prompt", "node": "prompt",
            "consumer_component": "note-model", "consumer_node": "model",
            "version": "sim-1", "reference": "sim-1",
            "identity_digest": identity, "content_digest": identity, "field": ""
        }},
        "context": {"task": {
            "kind": "native_field", "component": "note-model", "node": "model",
            "consumer_component": "note-model", "consumer_node": "model",
            "version": "1.0.0", "reference": "profile-a",
            "identity_digest": profile_digest, "content_digest": profile_digest, "field": "task"
        }}
    }])
}

fn register_strict_agent(
    fixture: &mut Fixture,
    document: Value,
    agent_id: &str,
    bindings: &Value,
    capabilities: &[String],
    tool_pins: &Value,
    dependency_and_profile: (Value, Option<(&str, &str)>),
) -> Result<AgentHandle, String> {
    let (dependencies, profile) = dependency_and_profile;
    let registered = call(
        &mut fixture.manager,
        "agent.definition.register",
        json!({
            "session_id": fixture.sid,
            "id": agent_id,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "result",
            "document": document,
            "bindings": bindings,
            "capabilities": capabilities,
            "tool_pins": tool_pins,
            "skill_dependency_bindings": dependencies,
        }),
    )?;
    let instance = call(
        &mut fixture.manager,
        "agent.instantiate",
        json!({
            "session_id": fixture.sid, "definition": agent_id, "version": "1.0.0", "name": "primary"
        }),
    )?;
    let instance_id = instance["instance_id"]
        .as_str()
        .expect("instance")
        .to_owned();
    if let Some((profile_id, profile_version)) = profile {
        call(
            &mut fixture.manager,
            "studio.instance.seal",
            json!({
                "session_id": fixture.sid,
                "instance_id": instance_id,
                "profiles": [{"component": "note-model", "profile_id": profile_id, "profile_version": profile_version}]
            }),
        )?;
    }
    let opened = call(
        &mut fixture.manager,
        "agent.session.open",
        json!({
            "session_id": fixture.sid, "instance": instance_id, "name": "strict"
        }),
    )?;
    drop(dependencies);
    Ok(AgentHandle {
        session: opened["agent_session_id"]
            .as_str()
            .expect("session")
            .to_owned(),
        workflow: document,
        bindings: json!([]),
        definition_digest: registered["definition_digest"]
            .as_str()
            .expect("digest")
            .to_owned(),
    })
}

fn register_dependency_profile(fixture: &mut Fixture, implementation: &str) -> String {
    ok(
        &mut fixture.manager,
        "studio.profile.register",
        json!({
            "session_id": fixture.sid,
            "profile": {
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": "profile-a", "profile_version": "1.0.0",
                "implementation_id": implementation, "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": "local-search", "final_on_observation": "true"},
                "tool_catalog": ["local-search"], "tool_call_limit": 2,
                "prompt_template": "task={task}\nobs={observation}",
                "context_fields": ["task", "observation"],
                "input_type": "string", "output_type": "string",
                "failure_types": ["capability"], "model_budget": 8, "tool_budget": 4
            }
        }),
    )["profile_digest"]
        .as_str()
        .expect("profile digest")
        .to_owned()
}

#[test]
fn case_l_prompt_component_and_native_field_binding_reach_real_execution() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("strict-prompt");
    let profile_digest = register_dependency_profile(&mut fixture, "react-model");
    let document = prompt_skill_document(true);
    let dependencies = strict_prompt_bindings(&document, &profile_digest);
    let tool_pin = fixture.pin_json("local-search");
    let agent = register_strict_agent(
        &mut fixture,
        document,
        "strict-prompt-agent",
        &json!([
            {"component": "note-model", "adapter_id": "react-model", "role": "agent"},
            {"component": "tool-a", "adapter_id": "local-search", "role": "tool"}
        ]),
        &[
            "local_data_read".to_owned(),
            "note-model".to_owned(),
            "tool-a".to_owned(),
        ],
        &json!({"tool-a": tool_pin}),
        (dependencies, Some(("profile-a", "1.0.0"))),
    )
    .expect("strict prompt and native field binding");
    assert_eq!(
        submit_and_drive(
            &mut fixture,
            &agent,
            "run-strict-prompt",
            "harbor log 港口日志"
        ),
        "succeeded"
    );
    let transcript = conversation(&mut fixture, &agent);
    assert!(transcript.contains("港口日志"), "{transcript}");
}

#[test]
fn case_m_missing_prompt_path_and_native_field_are_rejected() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("strict-reject");
    let profile_digest = register_dependency_profile(&mut fixture, "react-model");
    let document = prompt_skill_document(false);
    let tool_pin = fixture.pin_json("local-search");
    let dependencies = strict_prompt_bindings(&document, &profile_digest);
    let error = register_strict_agent(
        &mut fixture,
        document,
        "strict-missing-path-agent",
        &json!([
            {"component": "note-model", "adapter_id": "react-model", "role": "agent"},
            {"component": "tool-a", "adapter_id": "local-search", "role": "tool"}
        ]),
        &[
            "local_data_read".to_owned(),
            "note-model".to_owned(),
            "tool-a".to_owned(),
        ],
        &json!({"tool-a": tool_pin}),
        (dependencies, Some(("profile-a", "1.0.0"))),
    )
    .expect_err("missing prompt data path must fail");
    assert!(error.contains("skill_prompt_binding_rejected"), "{error}");

    let mut document = prompt_skill_document(true);
    document["skills"][0]["dependencies"]["context"] = json!(["missing"]);
    let missing_digest = af_composition::parse_skill(&document["skills"][0].to_string())
        .expect("skill")
        .digest_hex();
    document["skills"][0]["digest"] = json!(missing_digest);
    document["nodes"][1]["skill_digest"] = document["skills"][0]["digest"].clone();
    let mut dependencies = strict_prompt_bindings(&document, &profile_digest);
    dependencies[0]["context"] = json!({"missing": dependencies[0]["context"]["task"].clone()});
    dependencies[0]["context"]["missing"]["field"] = json!("missing");
    let error = register_strict_agent(
        &mut fixture,
        document,
        "strict-missing-field-agent",
        &json!([
            {"component": "note-model", "adapter_id": "react-model", "role": "agent"},
            {"component": "tool-a", "adapter_id": "local-search", "role": "tool"}
        ]),
        &[
            "local_data_read".to_owned(),
            "note-model".to_owned(),
            "tool-a".to_owned(),
        ],
        &json!({"tool-a": tool_pin}),
        (dependencies, Some(("profile-a", "1.0.0"))),
    )
    .expect_err("missing native field must fail profile seal");
    assert!(error.contains("skill_context_binding_rejected"), "{error}");

    let document = prompt_skill_document(true);
    let mut stale = strict_prompt_bindings(&document, &profile_digest);
    stale[0]["skill_digest"] = json!("0".repeat(64));
    let error = register_strict_agent(
        &mut fixture,
        document,
        "strict-stale-skill-agent",
        &json!([
            {"component": "note-model", "adapter_id": "react-model", "role": "agent"},
            {"component": "tool-a", "adapter_id": "local-search", "role": "tool"}
        ]),
        &[
            "local_data_read".to_owned(),
            "note-model".to_owned(),
            "tool-a".to_owned(),
        ],
        &json!({"tool-a": tool_pin}),
        (stale, Some(("profile-a", "1.0.0"))),
    )
    .expect_err("stale skill contract pin must fail");
    assert!(
        error.contains("skill_dependency_binding_rejected"),
        "{error}"
    );
}

fn provider_document() -> Value {
    let mut document = prompt_skill_document(true);
    document["skills"][0]["dependencies"]["context"] = json!(["task", "provider-session"]);
    let digest = af_composition::parse_skill(&document["skills"][0].to_string())
        .expect("provider skill")
        .digest_hex();
    document["skills"][0]["digest"] = json!(digest);
    document["nodes"][1]["skill_digest"] = document["skills"][0]["digest"].clone();
    document
}

fn provider_strict_bindings(
    document: &Value,
    config_digest: &str,
    implementation_digest: &str,
    snapshot_digest: &str,
) -> Value {
    let skill = &document["skills"][0];
    let prompt = json!({
        "kind": "provider_config", "component": "note-model", "node": "model",
        "consumer_component": "note-model", "consumer_node": "model",
        "version": "1.0.0", "reference": "fixture-provider/plan-model",
        "identity_digest": config_digest, "content_digest": implementation_digest, "field": ""
    });
    let native = json!({
        "kind": "native_field", "component": "note-model", "node": "model",
        "consumer_component": "note-model", "consumer_node": "model",
        "version": "1.0.0", "reference": "fixture-provider/plan-model",
        "identity_digest": config_digest, "content_digest": implementation_digest, "field": "task"
    });
    let memory = json!({
        "kind": "memory_snapshot", "component": "note-model", "node": "model",
        "consumer_component": "note-model", "consumer_node": "model",
        "version": "1.0.0", "reference": "fixture-provider/plan-model",
        "identity_digest": snapshot_digest, "content_digest": config_digest, "field": "provider-session"
    });
    json!([{
        "skill_id": skill["id"], "skill_version": skill["version"], "skill_digest": skill["digest"],
        "prompt": {"note-template": prompt},
        "context": {"task": native, "provider-session": memory}
    }])
}

fn snapshot_document(value: &str) -> (String, Value) {
    let snapshot = af_composition::context_compose::seal_snapshot(
        "run_input",
        "1.0.0",
        "provider-session",
        8,
        [
            ("operator-note".to_owned(), "SECRET-undeclared".to_owned()),
            ("tide-note".to_owned(), value.to_owned()),
        ]
        .into_iter()
        .collect(),
    )
    .expect("sealed snapshot");
    let digest = snapshot.identity().identity_digest.clone();
    let text = af_composition::context_compose::snapshot_text(&snapshot);
    (
        digest,
        json!({"document": text, "keys": ["tide-note"], "role": "user", "scope": "provider-session"}),
    )
}

#[test]
fn case_n_provider_prompt_and_snapshot_identity_bind_and_reject_drift() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let (snapshot_digest, snapshot) = snapshot_document("high tide at noon");
    let mut fixture = Fixture::new("provider-strict");
    ok(
        &mut fixture.manager,
        "extension.provider.transport.register",
        json!({
            "session_id": fixture.sid,
            "provider_id": "fixture-provider", "model_id": "plan-model", "model_version": "1.0.0",
            "protocol": "openai-style",
            "turns": [
                {"finish": "tool_use", "tool_calls": [{"call_id": "call-strict", "tool": "local-search", "arguments": "text=high tide;query=high"}]},
                {"finish": "stop", "content": "strict provider answer"}
            ]
        }),
    );
    ok(
        &mut fixture.manager,
        "extension.provider.model.bind",
        json!({
            "session_id": fixture.sid,
            "provider_id": "fixture-provider", "model_id": "plan-model", "adapter_id": "provider-plan-model",
            "version": "1.0.0", "protocol": "openai-style",
            "system_prompt": "be deterministic",
            "prompt_template": "task={task}\nobs={observation}",
            "context_fields": ["task", "observation"],
            "memory_snapshot": snapshot,
            "tools": ["local-search"]
        }),
    );
    let listed = ok(
        &mut fixture.manager,
        "extension.provider.transport.list",
        json!({
            "session_id": fixture.sid
        }),
    );
    let dependency = &listed["provider_models"][0]["dependency"];
    let config_digest = dependency["config_digest"]
        .as_str()
        .expect("config digest")
        .to_owned();
    let implementation_digest = dependency["implementation_digest"]
        .as_str()
        .expect("implementation digest")
        .to_owned();
    let profile_digest = register_dependency_profile(&mut fixture, "provider-plan-model");
    let _ = profile_digest;
    let document = provider_document();
    let bindings = provider_strict_bindings(
        &document,
        &config_digest,
        &implementation_digest,
        &snapshot_digest,
    );
    let tool_pin = fixture.pin_json("local-search");
    let agent = register_strict_agent(
        &mut fixture,
        document,
        "provider-strict-agent",
        &json!([
            {"component": "note-model", "adapter_id": "provider-plan-model", "role": "agent"},
            {"component": "tool-a", "adapter_id": "local-search", "role": "tool"}
        ]),
        &[
            "local_data_read".to_owned(),
            "note-model".to_owned(),
            "tool-a".to_owned(),
        ],
        &json!({"tool-a": tool_pin}),
        (bindings, Some(("profile-a", "1.0.0"))),
    )
    .expect("provider prompt/native/snapshot binding");
    assert_eq!(
        submit_and_drive(&mut fixture, &agent, "run-provider-strict", "high tide"),
        "succeeded"
    );

    let (other_digest, _) = snapshot_document("different tide");
    let mut drifted = provider_strict_bindings(
        &provider_document(),
        &config_digest,
        &implementation_digest,
        &other_digest,
    );
    drifted[0]["skill_digest"] = drifted[0]["skill_digest"].clone();
    let error = register_strict_agent(
        &mut fixture,
        provider_document(),
        "provider-snapshot-drift-agent",
        &json!([
            {"component": "note-model", "adapter_id": "provider-plan-model", "role": "agent"},
            {"component": "tool-a", "adapter_id": "local-search", "role": "tool"}
        ]),
        &[
            "local_data_read".to_owned(),
            "note-model".to_owned(),
            "tool-a".to_owned(),
        ],
        &json!({"tool-a": tool_pin}),
        (drifted, Some(("profile-a", "1.0.0"))),
    )
    .expect_err("same-scope different snapshot identity must fail");
    assert!(error.contains("skill_context_binding_rejected"), "{error}");
}

#[test]
fn case_o_empty_provider_prompt_cannot_satisfy_prompt_dependency() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let (snapshot_digest, snapshot) = snapshot_document("high tide at noon");
    let mut fixture = Fixture::new("provider-empty-prompt");
    ok(
        &mut fixture.manager,
        "extension.provider.transport.register",
        json!({
            "session_id": fixture.sid,
            "provider_id": "fixture-provider", "model_id": "plan-model", "model_version": "1.0.0",
            "protocol": "openai-style",
            "turns": [{"finish": "stop", "content": "no prompt binding"}]
        }),
    );
    ok(
        &mut fixture.manager,
        "extension.provider.model.bind",
        json!({
            "session_id": fixture.sid,
            "provider_id": "fixture-provider", "model_id": "plan-model", "adapter_id": "provider-plan-model",
            "version": "1.0.0", "protocol": "openai-style",
            "system_prompt": "be deterministic",
            "context_fields": ["task", "observation"],
            "memory_snapshot": snapshot,
            "tools": ["local-search"]
        }),
    );
    let listed = ok(
        &mut fixture.manager,
        "extension.provider.transport.list",
        json!({
            "session_id": fixture.sid
        }),
    );
    let dependency = &listed["provider_models"][0]["dependency"];
    let config_digest = dependency["config_digest"]
        .as_str()
        .expect("config digest")
        .to_owned();
    let implementation_digest = dependency["implementation_digest"]
        .as_str()
        .expect("implementation digest")
        .to_owned();
    register_dependency_profile(&mut fixture, "provider-plan-model");
    let document = provider_document();
    let tool_pin = fixture.pin_json("local-search");
    let bindings = provider_strict_bindings(
        &document,
        &config_digest,
        &implementation_digest,
        &snapshot_digest,
    );
    let error = register_strict_agent(
        &mut fixture,
        document,
        "provider-empty-prompt-agent",
        &json!([
            {"component": "note-model", "adapter_id": "provider-plan-model", "role": "agent"},
            {"component": "tool-a", "adapter_id": "local-search", "role": "tool"}
        ]),
        &[
            "local_data_read".to_owned(),
            "note-model".to_owned(),
            "tool-a".to_owned(),
        ],
        &json!({"tool-a": tool_pin}),
        (bindings, Some(("profile-a", "1.0.0"))),
    )
    .expect_err("prompt_template=None must not satisfy a prompt dependency");
    assert!(error.contains("skill_prompt_binding_rejected"), "{error}");
}

fn nested_turn_document(inner_max_turns: u32, outer_max_turns: u32) -> Value {
    let inner = skill_tool_document(inner_max_turns, "read", "echo");
    let mut inner_skill = inner["skills"][0].clone();
    inner_skill["module"]["outputs"] =
        json!([{"name": "result", "value_type": "string", "required": true, "default": null}]);
    inner_skill["module"]["body"]["nodes"]
        .as_array_mut()
        .expect("nodes")
        .push(json!({
            "id": "verify", "kind": "tool", "component": "tool-a"
        }));
    inner_skill["module"]["body"]["nodes"]
        .as_array_mut()
        .expect("nodes")
        .push(json!({
            "id": "out-result", "kind": "output", "name": "result"
        }));
    inner_skill["module"]["body"]["nodes"]
        .as_array_mut()
        .expect("nodes")
        .push(json!({
            "id": "seq", "kind": "sequence", "children": ["work", "verify"]
        }));
    inner_skill["module"]["body"]["root"] = json!("seq");
    inner_skill["module"]["body"]["edges"]
        .as_array_mut()
        .expect("edges")
        .retain(|edge| !(edge["from"] == "work" && edge["to"] == "out-result"));
    inner_skill["module"]["body"]["edges"]
        .as_array_mut()
        .expect("edges")
        .push(json!({
            "from": "work", "from_port": "out", "to": "verify", "to_port": "in"
        }));
    inner_skill["module"]["body"]["edges"]
        .as_array_mut()
        .expect("edges")
        .push(json!({
            "from": "verify", "from_port": "out", "to": "out-result", "to_port": "in"
        }));
    inner_skill["digest"] = json!(
        af_composition::parse_skill(&inner_skill.to_string())
            .expect("inner")
            .digest_hex()
    );
    let inner_module_digest = af_composition::parse_skill(&inner_skill.to_string())
        .expect("inner")
        .module
        .digest_hex();
    let mut outer = inner_skill.clone();
    outer["constraints"]["max_turns"] = json!(outer_max_turns);
    outer["id"] = json!("outer-note");
    outer["module"]["id"] = json!("outer-note");
    outer["module"]["inputs"][0]["name"] = json!("task");
    outer["module"]["body"] = json!({
        "root": "seq",
        "nodes": [
            {"id": "in-task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "model", "kind": "agent", "component": "note-model"},
            {"id": "wrapped", "kind": "module", "module": "closure-tool", "version": "1.0.0",
             "digest": inner_module_digest, "skill_digest": inner_skill["digest"], "bindings": {}},
            {"id": "seq", "kind": "sequence", "children": ["model", "wrapped"]},
            {"id": "out-result", "kind": "output", "name": "result"}
        ],
        "edges": [
            {"from": "in-task", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "model", "from_port": "out", "to": "wrapped", "to_port": "in-1"},
            {"from": "wrapped", "from_port": "result", "to": "out-result", "to_port": "in"}
        ]
    });
    outer["module"]["outputs"] =
        json!([{"name": "result", "value_type": "string", "required": true, "default": null}]);
    outer["module"]["capabilities"] = json!(["note-model", "tool-a"]);
    outer["requirements"]["models"] = json!(["note-model"]);
    outer["digest"] = json!(
        af_composition::parse_skill(&outer.to_string())
            .expect("outer")
            .digest_hex()
    );
    let document = json!({
        "format": "agentflow.workflow.experimental", "format_version": 1,
        "name": "nested-turn-flow", "root": "main",
        "components": [
            {"name": "note-model", "version": "sim-1", "role": "agent", "behavior": "react_model_final", "prefix": "x", "assembly_pin": "experimental-sim/note-model@sim-1", "support": "simulated"},
            inner["components"][0].clone()
        ],
        "skills": [inner_skill, outer],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "step", "kind": "module", "module": "outer-note", "version": "1.0.0",
             "digest": af_composition::parse_skill(&outer.to_string()).expect("outer").module.digest_hex(),
             "skill_digest": outer["digest"]},
            {"id": "main", "kind": "sequence", "children": ["step"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "step", "to_port": "task"}],
        "budgets": {"model_calls": 10, "tool_calls": 10, "advance_turns": 128}
    });
    document
}

#[test]
fn case_e4_nested_turn_accounting_tracks_each_scope() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("nested-turn-usage");
    let document = nested_turn_document(8, 8);
    let agent = register_document_agent(
        &mut fixture,
        document,
        "nested-turn-agent",
        json!([
            {"component": "note-model", "adapter_id": "react-model", "role": "agent"}
        ]),
        vec!["note-model".to_owned(), "tool-a".to_owned()],
        json!({}),
    );
    let task = encoded(&[("text", "alpha\nbeta"), ("query", "alpha")]);
    let progress = drive_to_cap(&mut fixture, &agent, "run-nested-turn-usage", &task);
    let evidence = json!({
        "aggregate": progress["skill_turn_usage"].clone(),
        "occurrences": progress["skill_occurrence_turn_usage"].clone(),
    });
    std::fs::write(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../.round27/nested-turn-usage.json"
        ),
        format!("{evidence}\n"),
    )
    .expect("write nested turn evidence");
    let report = ok(
        &mut fixture.manager,
        "agent.run.report",
        json!({"session_id": fixture.sid, "run_id": "run-nested-turn-usage"}),
    );
    assert_eq!(progress["terminal"], "succeeded", "{progress} {report}");
    assert_eq!(progress["turn_cap_reached"], false, "{progress}");
    let usage = progress["skill_turn_usage"]
        .as_object()
        .expect("aggregate turn usage");
    assert_eq!(usage["step"], json!(10), "{usage:?}");
    assert_eq!(usage["step/wrapped"], json!(7), "{usage:?}");
    let occurrences = progress["skill_occurrence_turn_usage"]
        .as_object()
        .expect("per-occurrence turn usage");
    assert_eq!(occurrences.len(), 5, "{occurrences:?}");
    assert_eq!(
        occurrences
            .keys()
            .filter(|key| key.starts_with("step@"))
            .count(),
        3,
        "{occurrences:?}"
    );
    assert_eq!(
        occurrences
            .keys()
            .filter(|key| key.starts_with("step/wrapped@"))
            .count(),
        2,
        "{occurrences:?}"
    );
    assert!(
        occurrences.values().all(|turns| turns.as_u64() == Some(4)),
        "each independent nested occurrence fits the historical max_turns=8: {occurrences:?}"
    );
}

#[test]
fn case_e5_nested_occurrence_turn_cap_remains_enforced() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("nested-turn-capped");
    let document = nested_turn_document(3, 8);
    let agent = register_document_agent(
        &mut fixture,
        document,
        "nested-turn-capped-agent",
        json!([
            {"component": "note-model", "adapter_id": "react-model", "role": "agent"}
        ]),
        vec!["note-model".to_owned(), "tool-a".to_owned()],
        json!({}),
    );
    let task = encoded(&[("text", "alpha\nbeta"), ("query", "alpha")]);
    let progress = drive_to_cap(&mut fixture, &agent, "run-nested-turn-capped", &task);
    assert_eq!(progress["turn_cap_reached"], true, "{progress}");
    assert!(progress["terminal"].is_null(), "{progress}");
    assert_eq!(
        progress["skill_turn_caps"],
        json!(["step/wrapped"]),
        "{progress}"
    );
    let occurrences = progress["skill_occurrence_turn_usage"]
        .as_object()
        .expect("per-occurrence turn usage");
    let inner = occurrences
        .iter()
        .find(|(key, _)| key.starts_with("step/wrapped@"))
        .expect("inner occurrence usage");
    assert_eq!(inner.1, &json!(3), "{occurrences:?}");
    let cancelled = ok(
        &mut fixture.manager,
        "agent.task.cancel",
        json!({
            "session_id": fixture.sid,
            "agent_session": agent.session,
            "run_id": "run-nested-turn-capped",
        }),
    );
    assert_eq!(cancelled["terminal"], "cancelled", "{cancelled}");
}

#[test]
fn case_f_imported_skill_does_not_grant_its_own_tool_capability() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("case-f");
    let mut skill = json!({
        "format": "agentflow.skill.experimental", "format_version": 1,
        "id": "imported-local-tool", "version": "1.0.0", "name": "Imported tool",
        "description": "Skill requirement must not become a grant", "purpose": "authorization",
        "module": {
            "format": "agentflow.module.experimental", "format_version": 1,
            "id": "imported-local-tool", "version": "1.0.0",
            "inputs": [{"name": "task", "value_type": "string", "required": true, "default": null}],
            "outputs": [], "params": [], "capabilities": ["tool-a"],
            "body": {
                "root": "work",
                "nodes": [
                    {"id": "input", "kind": "input", "name": "task", "value_type": "string"},
                    {"id": "work", "kind": "tool", "component": "tool-a"}
                ],
                "edges": [{"from": "input", "from_port": "out", "to": "work", "to_port": "in"}]
            }
        },
        "requirements": {"models": [], "tools": ["tool-a"], "capabilities": ["local_data_read"]},
        "dependencies": {}, "constraints": {"max_tool_calls": 2, "effects": "read"}, "failure_outputs": []
    });
    skill["digest"] = json!(
        af_composition::parse_skill(&skill.to_string())
            .expect("skill")
            .digest_hex()
    );
    ok(
        &mut fixture.manager,
        "skill.seal",
        json!({"session_id": fixture.sid, "skill": skill}),
    );
    let skill_module_digest = af_composition::parse_skill(&skill.to_string())
        .expect("skill")
        .module
        .digest_hex();
    let skill_contract_digest = skill["digest"].clone();
    let document = json!({
        "format": "agentflow.workflow.experimental", "format_version": 1,
        "name": "case-f-import", "root": "step",
        "components": [{"name": "tool-a", "version": "sim-1", "role": "tool", "behavior": "echo", "prefix": "x", "assembly_pin": "experimental-sim/tool-a@sim-1", "support": "simulated"}],
        "skills": [skill],
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "step", "kind": "module", "module": "imported-local-tool", "version": "1.0.0",
             "digest": skill_module_digest, "skill_digest": skill_contract_digest}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "step", "to_port": "task"}]
    });
    let sid = fixture.sid.clone();
    let search_pin = fixture.pin_json("local-search");
    let common = move |capabilities: Vec<&str>| {
        json!({
            "session_id": sid,
            "id": "case-f-agent", "version": "1.0.0", "task_input": "task", "result_output": "answer",
            "document": document,
            "bindings": [{"component": "tool-a", "adapter_id": "local-search", "role": "tool"}],
            "capabilities": capabilities,
            "tool_pins": {"tool-a": search_pin}
        })
    };
    let error = call(
        &mut fixture.manager,
        "agent.definition.register",
        common(vec!["tool-a"]),
    )
    .expect_err("requirement-only capability must be refused");
    assert!(
        error.starts_with("agent_skill_capability_not_granted"),
        "{error}"
    );
    ok(
        &mut fixture.manager,
        "agent.definition.register",
        common(vec!["tool-a", "local_data_read"]),
    );
}

#[test]
fn case_h_saved_tool_asset_restores_with_exact_pin_and_identical_execution() {
    let _guard = FACILITY_TEST_LOCK.lock().expect("lock");
    let mut fixture = Fixture::new("case-h");
    let harness = direct_harness("case-h-agent", "local-search");
    let agent = register_agent(&mut fixture, &harness, "case-h-agent");
    let task = encoded(&[("text", "港口日志\nmountain"), ("query", "港口")]);
    assert_eq!(
        submit_and_drive(&mut fixture, &agent, "run-case-h-original", &task),
        "succeeded"
    );
    let original = conversation(&mut fixture, &agent);
    assert!(original.contains("港口日志"));
    let project = "case-h-project";
    ok(
        &mut fixture.manager,
        "studio.project.create",
        json!({"session_id": fixture.sid, "name": project}),
    );
    ok(
        &mut fixture.manager,
        "studio.project.save",
        json!({
            "session_id": fixture.sid, "name": project, "kind": "harness", "asset": "case-h-agent", "document": harness
        }),
    );
    let agent_asset = json!({
        "format": "agentflow.agent-asset.experimental",
        "id": "case-h-agent", "version": "1.0.0", "harness": "case-h-agent", "harness_version": "1.0.0",
        "task_input": "task", "result_output": "answer", "bindings": agent.bindings,
        "profiles": [], "instance_name": "primary",
        "capabilities": ["local_data_read", "case-h-agent", "tool-a", "note-model"],
        "tool_pins": {"tool-a": fixture.pin_json("local-search")},
        "definition_digest": agent.definition_digest,
        "profile_digest": null, "invocation_policy_digest": null,
        "skill_catalog": [], "workflow": agent.workflow,
    });
    ok(
        &mut fixture.manager,
        "studio.project.save",
        json!({
            "session_id": fixture.sid, "name": project, "kind": "agent", "asset": "case-h-agent", "document": agent_asset
        }),
    );
    ok(
        &mut fixture.manager,
        "studio.project.save_runtime",
        json!({"session_id": fixture.sid, "name": project}),
    );
    ok(
        &mut fixture.manager,
        "studio.project.export",
        json!({
            "session_id": fixture.sid, "name": project, "destination": "case-h-export"
        }),
    );
    ok(
        &mut fixture.manager,
        "studio.project.import",
        json!({
            "session_id": fixture.sid, "source": "case-h-export", "name": "case-h-import"
        }),
    );
    let original_rows = calls(&mut fixture, "run-case-h-original");

    let sid = "case-h-fresh-manager";
    let mut restored = SessionManager::load().expect("fresh manager");
    restored
        .set_project_root(&fixture.root)
        .expect("same project root");
    ok(&mut restored, "session.create", json!({"session_id": sid}));
    ok(
        &mut restored,
        "agent.registry.bootstrap",
        json!({"session_id": sid}),
    );
    for (id, operation) in [
        ("local-search", "local-text-search@1"),
        ("local-json", "local-json-transform@1"),
        ("local-validate", "local-validate-compare@1"),
    ] {
        ok(
            &mut restored,
            "studio.tool.local.register",
            json!({
                "session_id": sid, "adapter_id": id, "version": "1.0.0", "operation": operation, "result_cap": 128
            }),
        );
    }
    let restore = ok(
        &mut restored,
        "studio.project.restore",
        json!({
            "session_id": sid,
            "name": "case-h-import",
            "local_tools": [
                {"adapter_id": "local-search", "version": "1.0.0", "operation": "local-text-search@1", "result_cap": 128},
                {"adapter_id": "local-json", "version": "1.0.0", "operation": "local-json-transform@1", "result_cap": 128},
                {"adapter_id": "local-validate", "version": "1.0.0", "operation": "local-validate-compare@1", "result_cap": 128}
            ]
        }),
    );
    assert_eq!(restore["runtime_runs_restored"], false, "{restore}");
    let restored_agent = restore["agents"]
        .as_array()
        .expect("agents")
        .first()
        .expect("one agent")
        .clone();
    let opened = ok(
        &mut restored,
        "agent.session.open",
        json!({
            "session_id": sid, "instance": restored_agent["instance_id"], "name": "restored"
        }),
    );
    let restored_handle = AgentHandle {
        session: opened["agent_session_id"]
            .as_str()
            .expect("session")
            .to_owned(),
        workflow: Value::Null,
        bindings: Value::Null,
        definition_digest: String::new(),
    };
    ok(
        &mut restored,
        "studio.effect.enable",
        json!({"session_id": sid, "mode": "automatic"}),
    );
    if let Some(facility) = af_composition::ExecutionFacility::global() {
        let _ = facility.close(2000);
    }
    ok(
        &mut restored,
        "studio.worker.enable",
        json!({"session_id": sid}),
    );
    let mut restored_fixture = Fixture {
        manager: restored,
        sid: sid.to_owned(),
        root: fixture.root.clone(),
        pins: fixture.pins.clone(),
    };
    assert_eq!(
        submit_and_drive(
            &mut restored_fixture,
            &restored_handle,
            "run-case-h-restored",
            &task
        ),
        "succeeded"
    );
    let restored_output = conversation(&mut restored_fixture, &restored_handle);
    assert!(restored_output.contains("港口日志"));
    let restored_rows = calls(&mut restored_fixture, "run-case-h-restored");
    let pin = |rows: &Vec<Value>| {
        rows.iter()
            .find(|row| row["kind"] == "tool" && row["outcome"] == "observation")
            .map(|row| row["tool_definition"].clone())
            .expect("tool pin")
    };
    assert_eq!(pin(&original_rows), pin(&restored_rows));
    assert_eq!(pin(&original_rows)["version"], "1.0.0");
}
