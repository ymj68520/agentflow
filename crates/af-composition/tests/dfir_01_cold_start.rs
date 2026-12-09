//! DFIR-01 WP4: cold-start historical access self-initialization.
//!
//! The original DFIR trial restarted the host, restored the project and
//! called `run.durable.grant` before any `agent.orchestration.durable.list`.
//! The durable root did not exist yet, so canonicalization failed with
//! `durable_sandbox_state_refused: sandbox root not canonical`. The legal
//! history entry now performs the same idempotent host-authority
//! initialization the list op already performed. This target proves:
//!
//! * a fresh SessionManager grants a committed run without any list call;
//! * the grant then drives zero-call read-only replay;
//! * cross-session/cross-project denial and run-id containment are intact;
//! * the initialization is idempotent and durable.list still works afterward.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use af_composition::SessionManager;
use serde_json::{Value, json};

const APP_A: &str = include_str!("../editor/app-a-research.project.json");
const LOCAL_TOOLS: &[(&str, &str)] = &[
    ("local-search", "local-text-search@1"),
    ("local-json", "local-json-transform@1"),
    ("local-validate", "local-validate-compare@1"),
];

struct Host {
    manager: SessionManager,
    sequence: u64,
    session: String,
}

impl Host {
    fn load(root: &Path, session: &str) -> Self {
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
            .unwrap_or_else(|| panic!("{op} params must be an object"))
            .insert("session_id".to_owned(), Value::String(self.session.clone()));
        let request = json!({
            "request_id": format!("dfir-01-cold-{op}-{}", self.sequence),
            "op": op,
            "params": params,
        });
        let response = self.manager.dispatch(&request);
        if response["ok"] == true {
            Ok(response["data"].clone())
        } else {
            Err((
                response["error"]["code"]
                    .as_str()
                    .unwrap_or("unknown")
                    .to_owned(),
                response["error"]["message"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned(),
            ))
        }
    }

    fn ok(&mut self, op: &str, params: Value) -> Value {
        self.call(op, params)
            .unwrap_or_else(|(code, message)| panic!("{op}: {code}: {message}"))
    }

    fn err(&mut self, op: &str, params: Value) -> (String, String) {
        self.call(op, params).expect_err("op must fail")
    }

    fn restore_project(&mut self, bundle_text: &str) -> Value {
        let bundle: Value = serde_json::from_str(bundle_text).expect("bundle JSON");
        let name = bundle["manifest"]["name"].as_str().expect("name").to_owned();
        self.ok("session.create", json!({}));
        self.ok("agent.registry.bootstrap", json!({}));
        for (adapter_id, operation) in LOCAL_TOOLS {
            self.ok(
                "studio.tool.local.register",
                json!({"adapter_id": adapter_id, "version": "1.0.0", "operation": operation, "result_cap": 128}),
            );
        }
        self.ok("studio.project.import", json!({"name": name, "bundle": bundle}));
        let restored = self.ok(
            "studio.project.restore",
            json!({
                "name": name,
                "provider_transports": [],
                "provider_bindings": [],
                "local_tools": local_declarations(),
                "mcp_redeclare": false,
            }),
        );
        self.ok("studio.effect.enable", json!({"mode": "automatic", "capacity": 4}));
        self.ok("studio.worker.enable", json!({}));
        restored
    }

    fn shutdown(&mut self) {
        self.manager.shutdown();
        assert!(self.manager.is_closed());
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if !self.manager.is_closed() {
            self.manager.shutdown();
        }
    }
}

fn local_declarations() -> Value {
    Value::Array(
        LOCAL_TOOLS
            .iter()
            .map(|(adapter_id, operation)| {
                json!({"adapter_id": adapter_id, "version": "1.0.0", "operation": operation, "result_cap": 128})
            })
            .collect(),
    )
}

fn sandbox(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "agentflow-dfir-01-cold-{}-{name}",
        std::process::id()
    ));
    if root.exists() {
        std::fs::remove_dir_all(&root).expect("remove old sandbox");
    }
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

#[test]
fn grant_self_initializes_on_cold_start_without_list_side_effect() {
    let suffix = std::process::id();
    let owner_session = format!("dfir-cs-owner-{suffix}");
    let project = format!("app-a-research");
    let run_id = format!("dfir-cs-run-{suffix}");
    let root = sandbox("grant-cold-start");

    // Phase 1: a normal host commits one real persistent-agent run.
    let durable_instance;
    {
        let mut host = Host::load(&root, &owner_session);
        let restored = host.restore_project(APP_A);
        durable_instance = restored["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|agent| agent["id"] == "app-a-durable-research-agent")
            .expect("durable agent")["instance_id"]
            .as_str()
            .expect("instance")
            .to_owned();
        let agent_session = host.ok(
            "agent.session.open",
            json!({"instance": durable_instance, "name": "cold-case", "persistent": true}),
        )["agent_session_id"]
            .as_str()
            .expect("agent session")
            .to_owned();
        host.ok(
            "agent.task.submit",
            json!({
                "agent_session": agent_session,
                "task": "text=INFO startup OK\nERROR pipeline | stage 1 failed;query=ERROR;ignore_case=true",
                "run_id": run_id,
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
        assert!(terminal["terminal"].is_string(), "run never terminated: {terminal}");
        let report = host.ok("agent.run.report", json!({"run_id": run_id}));
        assert_eq!(report["workflow_outcome"], "succeeded", "{report}");
        host.shutdown();
    }

    // Phase 2: a brand-new manager simulates the cold restart. No
    // agent.orchestration.durable.list is ever called before the grant.
    let mut cold = Host::load(&root, &owner_session);
    cold.ok("session.create", json!({"project_id": project}));
    let grant = cold
        .call("run.durable.grant", json!({"run_id": run_id}))
        .unwrap_or_else(|(code, message)| {
            panic!("cold grant must self-initialize, got {code}: {message}")
        });
    assert_eq!(grant["run_id"], json!(run_id));
    assert!(
        grant["host_capability"].as_str().is_some_and(|text| !text.is_empty()),
        "host seal missing: {grant}"
    );

    // The same grant authorizes a zero-call read-only replay.
    let replay = cold.ok(
        "run.durable.replay",
        json!({"run_id": run_id, "grant": grant}),
    );
    assert_eq!(replay["handler_calls"], 0, "{replay}");
    assert_eq!(replay["provider_calls"], 0, "{replay}");
    assert_eq!(replay["mcp_calls"], 0, "{replay}");
    assert_eq!(replay["cross_process_execution_restore"], "BLOCKED", "{replay}");
    assert_eq!(replay["registered_as_advanceable_run"], false, "{replay}");
    let checkpoints = replay["checkpoints_checked"]
        .as_array()
        .expect("checkpoint list");
    assert!(!checkpoints.is_empty(), "{replay}");
    assert!(
        checkpoints
            .iter()
            .all(|row| row["matches_full_replay"] == true),
        "{replay}"
    );

    // Initialization is idempotent: listing after reading still works.
    let list = cold.ok("agent.orchestration.durable.list", json!({}));
    assert!(list["collaborations"].is_array(), "{list}");

    // Cross-session/cross-project denial is unchanged.
    cold.session = format!("dfir-cs-stranger-{suffix}");
    cold.ok(
        "session.create",
        json!({"project_id": format!("dfir-cs-stranger-project-{suffix}")}),
    );
    let (denied_code, denied_message) =
        cold.err("run.durable.grant", json!({"run_id": run_id}));
    assert_eq!(denied_code, "historical_access_denied", "{denied_message}");

    // Run-id containment is evaluated before any path is touched.
    let (identity_code, _) = cold.err(
        "run.durable.grant",
        json!({"run_id": "../escape-boundary"}),
    );
    assert_ne!(identity_code, "historical_access_denied");
    cold.shutdown();
}
