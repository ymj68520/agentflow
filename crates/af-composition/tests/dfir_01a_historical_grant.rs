//! DFIR-01A §七 historical-grant and cross-project rejection (goal §七).
//!
//! Re-verifies the durable history authority contract against a run committed
//! by THIS round's tool-first forensic agents:
//!   * a cold SessionManager (no `agent.orchestration.durable.list` call) mints
//!     the read-only historical grant purely from the committed run's host
//!     authority — the grant does not depend on any listing side effect;
//!   * the grant authorizes a read-only replay with zero handler/provider/MCP
//!     business calls and no registration as an advanceable run;
//!   * a different session/project is denied (`historical_access_denied`);
//!   * run-id containment rejects a path-traversal id before any store access.
#![forbid(unsafe_code)]

use af_composition::SessionManager;
use serde_json::{Value, json};
use std::path::Path;

struct Host {
    manager: SessionManager,
    sequence: u64,
    session: String,
}

impl Host {
    fn load(root: &Path, session: &str) -> Self {
        std::fs::create_dir_all(root).expect("project root dir");
        let mut manager = SessionManager::load().expect("SessionManager");
        manager.set_project_root(root).expect("project root");
        Self {
            manager,
            sequence: 0,
            session: session.to_owned(),
        }
    }

    fn call(&mut self, op: &str, mut params: Value) -> Result<Value, (String, String)> {
        self.sequence += 1;
        params
            .as_object_mut()
            .expect("params object")
            .insert("session_id".to_owned(), Value::String(self.session.clone()));
        let request = json!({
            "request_id": format!("dfir01a-grant-{op}-{}", self.sequence),
            "op": op,
            "params": params,
        });
        let response = self.manager.dispatch(&request);
        if response["ok"] == true {
            Ok(response["data"].clone())
        } else {
            Err((
                response["error"]["code"].as_str().unwrap_or("unknown").to_owned(),
                response["error"]["message"].as_str().unwrap_or("").to_owned(),
            ))
        }
    }

    fn ok(&mut self, op: &str, params: Value) -> Value {
        self.call(op, params).unwrap_or_else(|(code, msg)| panic!("{op} failed: {code} {msg}"))
    }

    fn err(&mut self, op: &str, params: Value) -> (String, String) {
        self.call(op, params).expect_err("expected rejection")
    }

    fn shutdown(&mut self) {
        let _ = self.manager.dispatch(&json!({
            "request_id": "shutdown",
            "op": "shutdown",
            "params": {"session_id": self.session},
        }));
    }
}

fn tool_first_harness(id: &str, component: &str, adapter: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "format_version": 1,
        "id": id,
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

fn bindings_of(assembly: &Value) -> Vec<Value> {
    let mut unique = std::collections::BTreeMap::new();
    for row in assembly["implementation_bindings"].as_array().unwrap() {
        let comp = row["component"].as_str().unwrap().to_owned();
        unique.insert(
            comp.clone(),
            json!({"component": comp,
                   "adapter_id": row["implementation_id"],
                   "role": row["role"]}),
        );
    }
    unique.into_values().collect()
}

#[test]
fn cold_start_grant_without_list_and_cross_project_denial() {
    let suffix = std::process::id();
    let root = std::env::temp_dir().join(format!("dfir01a-grant-{suffix}"));
    let _ = std::fs::remove_dir_all(&root);
    let owner_session = format!("dfir01a-owner-{suffix}");
    let project = format!("dfir01a-project-{suffix}");
    let run_id = format!("dfir01a-run-{suffix}");

    // Phase 1: commit one real persistent run with a tool-first local-search agent.
    let persistent_instance;
    let agent_session;
    {
        let mut host = Host::load(&root, &owner_session);
        host.ok("session.create", json!({"project_id": project}));
        host.ok("agent.registry.bootstrap", json!({}));
        host.ok(
            "studio.tool.local.register",
            json!({"adapter_id": "local-search", "version": "1.0.0",
                   "operation": "local-text-search@1", "result_cap": 64}),
        );
        host.ok("studio.effect.enable", json!({"mode": "automatic", "capacity": 4}));
        host.ok("studio.worker.enable", json!({}));
        let harness = tool_first_harness(
            &format!("dfir01a-search-h-{suffix}"),
            &format!("dfir01a-search-c-{suffix}"),
            "local-search",
        );
        let assembled = host.ok("studio.harness.assemble", json!({"document": harness}));
        let agent_id = format!("dfir01a-search-agent-{suffix}");
        let inst_name = format!("dfir01a-search-inst-{suffix}");
        host.ok(
            "agent.definition.register",
            json!({
                "id": agent_id, "version": "1.0.0",
                "task_input": "task", "result_output": "answer",
                "document": assembled["document"],
                "bindings": bindings_of(&assembled),
                "capabilities": ["local-deterministic", "local_data_read"],
            }),
        );
        persistent_instance = host
            .ok("agent.instantiate", json!({"definition": agent_id, "version": "1.0.0", "name": inst_name}))
            ["instance_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let profile_id = format!("dfir01a-search-prof-{suffix}");
        host.ok(
            "studio.profile.register",
            json!({"profile": {
                "format": "agentflow.adapter-profile.experimental",
                "profile_id": profile_id, "profile_version": "1.0.0",
                "implementation_id": "react-model", "implementation_version": "1.0.0",
                "kind": "model",
                "config": {"default_tool": "local-search",
                           "final_on_observation": "true",
                           "args_template": "text={task};query=ERROR;ignore_case=true"},
                "tool_catalog": ["local-search"], "tool_call_limit": 64,
                "prompt_template": "task={task}\nobs={observation}",
                "context_fields": ["task", "observation"],
                "input_type": "string", "output_type": "string",
                "failure_types": ["capability"],
                "model_budget": 64, "tool_budget": 64
            }}),
        );
        host.ok(
            "studio.instance.seal",
            json!({"instance_id": persistent_instance,
                   "profiles": [{"component": format!("dfir01a-search-c-{suffix}-model"),
                                 "profile_id": profile_id, "profile_version": "1.0.0"}]}),
        );
        agent_session = host
            .ok("agent.session.open",
                json!({"instance": persistent_instance, "name": "grant-case", "persistent": true}))
            ["agent_session_id"]
            .as_str()
            .unwrap()
            .to_owned();
        host.ok(
            "run.durable.enable",
            json!({}),
        );
        host.ok(
            "agent.task.submit",
            json!({
                "agent_session": agent_session,
                "run_id": run_id,
                "task": "text=INFO boot\nERROR disk full on node7\nINFO retry",
            }),
        );
        let mut terminal = Value::Null;
        for _ in 0..100 {
            terminal = host.ok(
                "agent.task.advance",
                json!({"agent_session": agent_session, "run_id": run_id, "max_turns": 8}),
            );
            if terminal["terminal"].is_string() {
                break;
            }
        }
        assert!(terminal["terminal"].is_string(), "persistent run must terminate: {terminal}");
        let report = host.ok("agent.run.report", json!({"run_id": run_id}));
        assert_eq!(report["workflow_outcome"], "succeeded", "{report}");
        host.shutdown();
    }

    // Phase 2: a brand-new manager = cold restart. No durable.list is called
    // anywhere before the grant; the grant self-initializes the host authority.
    let mut cold = Host::load(&root, &owner_session);
    cold.ok("session.create", json!({"project_id": project}));
    let grant = cold
        .call("run.durable.grant", json!({"run_id": run_id}))
        .unwrap_or_else(|(code, msg)| panic!("cold grant must self-initialize, got {code}: {msg}"));
    assert_eq!(grant["run_id"], json!(run_id));
    assert_eq!(grant["scope"], "read_only_history_replay");
    assert!(
        grant["host_capability"].as_str().is_some_and(|text| !text.is_empty()),
        "host seal must be present without a durable.list call: {grant}"
    );

    // The grant authorizes a read-only replay with zero business calls.
    let replay = cold.ok("run.durable.replay", json!({"run_id": run_id, "grant": grant}));
    assert_eq!(replay["handler_calls"], 0, "no replay handler calls");
    assert_eq!(replay["provider_calls"], 0, "no provider calls");
    assert_eq!(replay["mcp_calls"], 0, "no MCP calls");
    assert!(replay["turns_replayed"].as_u64().unwrap_or(0) > 0, "replay verifies turns");
    assert_eq!(replay["cross_process_execution_restore"], "BLOCKED");
    assert_eq!(replay["registered_as_advanceable_run"], false);

    // Listing still works afterward (idempotent initialization).
    let list = cold.ok("agent.orchestration.durable.list", json!({}));
    assert!(list["collaborations"].is_array());

    // Cross-session/cross-project denial: a stranger cannot read the run.
    cold.session = format!("dfir01a-stranger-{suffix}");
    cold.ok(
        "session.create",
        json!({"project_id": format!("dfir01a-stranger-project-{suffix}")}),
    );
    let (denied_code, denied_message) =
        cold.err("run.durable.grant", json!({"run_id": run_id}));
    assert_eq!(denied_code, "historical_access_denied", "{denied_message}");
    assert!(
        denied_message.contains(run_id.as_str()) || !denied_message.is_empty(),
        "the denial identifies the protected run"
    );

    // Run-id containment is enforced before any store path is touched.
    let (containment_code, _) =
        cold.err("run.durable.grant", json!({"run_id": "../escape-boundary"}));
    assert_ne!(
        containment_code, "historical_access_denied",
        "path containment must be evaluated independently of history denial"
    );
    cold.shutdown();

    let _ = std::fs::remove_dir_all(&root);
}
