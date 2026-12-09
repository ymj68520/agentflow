//! Round36 canonical AuthoringProject portability and real execution acceptance.
//! New small dedicated target; all three apps use the exact browser bundles.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use af_composition::SessionManager;
use serde_json::{Value, json};

const APP_A: &str = include_str!("../editor/app-a-research.project.json");
const APP_B: &str = include_str!("../editor/app-b-team.project.json");
const APP_C: &str = include_str!("../editor/app-c-persistent-agent.project.json");
const SESSION_PREFIX: &str = "round36-product-session";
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
    fn load(root: &Path) -> Self {
        let mut manager = SessionManager::load().expect("SessionManager");
        manager.set_project_root(root).expect("project root");
        Self {
            manager,
            sequence: 0,
            session: format!("{SESSION_PREFIX}-{}", std::process::id()),
        }
    }

    fn call(&mut self, op: &str, mut params: Value) -> Result<Value, String> {
        self.sequence += 1;
        params
            .as_object_mut()
            .unwrap_or_else(|| panic!("{op} params must be an object"))
            .insert("session_id".to_owned(), Value::String(self.session.clone()));
        let request = json!({
            "request_id": format!("round36-app-{op}-{}", self.sequence),
            "op": op,
            "params": params,
        });
        let response = self.manager.dispatch(&request);
        if response["ok"] == true {
            Ok(response["data"].clone())
        } else {
            Err(format!(
                "{op}: {}: {}",
                response["error"]["code"].as_str().unwrap_or("unknown"),
                response["error"]["message"].as_str().unwrap_or("")
            ))
        }
    }

    fn ok(&mut self, op: &str, params: Value) -> Value {
        self.call(op, params)
            .unwrap_or_else(|error| panic!("{error}"))
    }

    fn shutdown(&mut self) {
        self.manager.shutdown();
        assert!(self.manager.is_closed());
        let summary = self
            .manager
            .last_shutdown_summary()
            .expect("shutdown summary");
        let worker = &summary["worker_facility"];
        assert!(
            worker.is_null() || worker["fully_shutdown"] == true,
            "Worker must close cleanly: {worker}"
        );
    }

    fn import_export_import_and_restore(&mut self, bundle_text: &str) -> (Value, Value, Value) {
        let bundle: Value = serde_json::from_str(bundle_text).expect("canonical bundle JSON");
        let name = bundle["manifest"]["name"]
            .as_str()
            .expect("project name")
            .to_owned();
        self.ok("session.create", json!({}));
        self.ok("agent.registry.bootstrap", json!({}));
        for (adapter_id, operation) in LOCAL_TOOLS {
            self.ok(
                "studio.tool.local.register",
                json!({"adapter_id": adapter_id, "version": "1.0.0", "operation": operation, "result_cap": 128}),
            );
        }
        let source = format!("{name}-source");
        let imported = self.ok(
            "studio.project.import",
            json!({"name": source, "bundle": bundle}),
        );
        let source_manifest = imported["manifest"].clone();
        assert_complete_manifest(&source_manifest);
        let exported = self.ok(
            "studio.project.export",
            json!({"name": source, "inline": true}),
        );
        let exported_bundle = exported["bundle"].clone();
        assert_eq!(exported_bundle["manifest"], source_manifest);
        assert_eq!(
            exported_bundle["assets"], bundle["assets"],
            "export must preserve every exact asset"
        );
        self.ok(
            "studio.project.import",
            json!({"name": name, "bundle": exported_bundle}),
        );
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
        // Restore requires a fresh session without effect config. Execution
        // facilities are enabled only after complete project re-admission.
        self.ok(
            "studio.effect.enable",
            json!({"mode": "automatic", "capacity": 4}),
        );
        self.ok("studio.worker.enable", json!({}));
        assert!(
            restored["agents"]
                .as_array()
                .is_some_and(|agents| !agents.is_empty())
        );
        assert_eq!(
            restored["runtime_runs_restored"].as_u64().unwrap_or(0),
            0,
            "authoring import must not restore runtime Runs"
        );
        let run_config_name = source_manifest["run_configs"][0]
            .as_str()
            .expect("run config")
            .strip_suffix(".runconfig.json")
            .expect("run config filename");
        let run_config = self.ok(
            "studio.project.read",
            json!({"name": name, "kind": "run_config", "asset": run_config_name}),
        );
        (source_manifest, restored, run_config["document"].clone())
    }

    fn restore_existing_project(&mut self, bundle_text: &str) -> (Value, Value, Value) {
        let bundle: Value = serde_json::from_str(bundle_text).expect("canonical bundle JSON");
        let name = bundle["manifest"]["name"]
            .as_str()
            .expect("project name")
            .to_owned();
        self.ok("session.create", json!({}));
        self.ok("agent.registry.bootstrap", json!({}));
        for (adapter_id, operation) in LOCAL_TOOLS {
            self.ok(
                "studio.tool.local.register",
                json!({"adapter_id": adapter_id, "version": "1.0.0", "operation": operation, "result_cap": 128}),
            );
        }
        let opened = self.ok("studio.project.open", json!({"name": name}));
        let source_manifest = opened["assets"].clone();
        assert_complete_manifest(&source_manifest);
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
        self.ok(
            "studio.effect.enable",
            json!({"mode": "automatic", "capacity": 4}),
        );
        self.ok("studio.worker.enable", json!({}));
        let run_config_name = source_manifest["run_configs"][0]
            .as_str()
            .expect("run config")
            .strip_suffix(".runconfig.json")
            .expect("run config filename");
        let run_config = self.ok(
            "studio.project.read",
            json!({"name": name, "kind": "run_config", "asset": run_config_name}),
        );
        (source_manifest, restored, run_config["document"].clone())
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
            .collect::<Vec<_>>(),
    )
}

fn assert_complete_manifest(manifest: &Value) {
    for key in [
        "harnesses",
        "agents",
        "orchestrations",
        "profiles",
        "run_configs",
        "skills",
        "workflows",
    ] {
        assert!(
            manifest[key]
                .as_array()
                .is_some_and(|rows| !rows.is_empty()),
            "manifest must include {key}: {manifest}"
        );
    }
    assert!(
        manifest["profiles"].as_array().unwrap().len() >= 4,
        "Profile + three ToolDefinitions"
    );
    assert!(manifest["snapshots"].as_array().is_some());
}

fn sandbox(name: &str) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("agentflow-r36-apps-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

fn advance_agent(host: &mut Host, agent_session: &str, run_id: &str) -> Value {
    let mut last = Value::Null;
    for _ in 0..100 {
        last = host.ok(
            "agent.task.advance",
            json!({"agent_session": agent_session, "run_id": run_id, "max_turns": 8}),
        );
        if last["terminal"].is_string() {
            return host.ok("agent.run.report", json!({"run_id": run_id}));
        }
    }
    panic!("agent run {run_id} did not reach terminal: {last}")
}

fn final_answer(report: &Value) -> String {
    let outputs = report["outputs"].as_array().expect("report outputs");
    let value = outputs.last().expect("nonempty output")["value"]
        .as_str()
        .expect("output value");
    value
        .strip_prefix("action=final&answer=")
        .unwrap_or(value)
        .to_owned()
}

fn fact_json(answer: &str) -> Value {
    let start = answer.find("json:").expect("json payload") + 4;
    let payload = answer[start..].trim_start();
    let offset = payload.find('{').expect("object");
    let payload = &payload[offset..];
    let mut depth = 0usize;
    let mut end = 0usize;
    for (index, character) in payload.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = index + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    assert!(end > 0, "unbalanced JSON: {answer}");
    serde_json::from_str(&payload[..end]).expect("fact JSON")
}

fn run_agent_task(
    host: &mut Host,
    instance: &str,
    session_name: &str,
    task: &str,
    run_id: &str,
    persistent: bool,
) -> (String, Value) {
    let opened = host.ok(
        "agent.session.open",
        json!({"instance": instance, "name": session_name, "persistent": persistent}),
    );
    let agent_session = opened["agent_session_id"]
        .as_str()
        .expect("agent session")
        .to_owned();
    host.ok(
        "agent.task.submit",
        json!({"agent_session": agent_session, "task": task, "run_id": run_id}),
    );
    let report = advance_agent(host, &agent_session, run_id);
    assert_eq!(report["workflow_outcome"], "succeeded", "{report}");
    (agent_session, report)
}

fn assert_tool_observation(host: &mut Host, run_id: &str, adapter: &str) {
    let calls = host.ok("agent.run.calls", json!({"run_id": run_id}));
    assert!(
        calls["calls"]
            .as_array()
            .expect("calls")
            .iter()
            .any(|call| { call["adapter_id"] == adapter && call["outcome"] == "observation" }),
        "run {run_id} must prove actual {adapter} business: {calls}"
    );
}

fn app_a_execution() {
    let root = sandbox("app-a");
    let mut host = Host::load(&root);
    let (_manifest, restored, _run_config) = host.import_export_import_and_restore(APP_A);
    let agent = restored["agents"][0].clone();
    let instance = agent["instance_id"].as_str().expect("instance");
    let task_one = "text=INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9;query=ERROR;ignore_case=true";
    let run_one = format!("app-a-run-one-{}", std::process::id());
    let (_session_one, report_one) = run_agent_task(
        &mut host,
        instance,
        "research-one",
        task_one,
        &run_one,
        false,
    );
    let answer_one = final_answer(&report_one);
    let fact_one = fact_json(&answer_one);
    assert_eq!(fact_one["count"], 2, "{fact_one}");
    assert!(
        fact_one["matches"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["text"] == "ERROR disk full on node7")
    );
    assert_tool_observation(&mut host, &run_one, "local-search");

    // Edit the actual retrieval parameters and input data, then execute through
    // a new legal Run rather than mutating the old one.
    let task_two = "text=INFO only\nWARN disk full on node7\nERROR unrelated\nWARN timeout on node9;query=WARN;ignore_case=true";
    let run_two = format!("app-a-run-two-{}", std::process::id());
    let (_session_two, report_two) = run_agent_task(
        &mut host,
        instance,
        "research-two",
        task_two,
        &run_two,
        false,
    );
    let answer_two = final_answer(&report_two);
    let fact_two = fact_json(&answer_two);
    assert_eq!(fact_two["count"], 2, "{fact_two}");
    assert!(
        fact_two["matches"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["text"].as_str().unwrap().starts_with("WARN"))
    );
    assert_ne!(answer_one, answer_two);
    assert_tool_observation(&mut host, &run_two, "local-search");
    let old = host.ok("agent.run.report", json!({"run_id": run_one}));
    assert_eq!(
        final_answer(&old),
        answer_one,
        "old Run remains byte-identical"
    );
    host.shutdown();
}

fn app_b_execution() {
    let root = sandbox("app-b");
    let mut host = Host::load(&root);
    let (manifest, _restored, run_config) = host.import_export_import_and_restore(APP_B);
    assert_eq!(manifest["agents"].as_array().unwrap().len(), 6);
    let orchestration_name = run_config["orchestration"]
        .as_str()
        .expect("default orchestration");
    let orchestration = host.ok(
        "studio.project.read",
        json!({"name": manifest["name"], "kind": "orchestration", "asset": orchestration_name}),
    );
    let report = host.call(
        "agent.orchestration.execute",
        json!({"execution_id": format!("app-b-execution-{}", std::process::id()), "document": orchestration["document"]}),
    )
    .unwrap_or_else(|error| {
        let management = host.ok("agent.management.view", json!({}));
        let failed = host.ok("agent.run.report", json!({"run_id": "run-app-b-verifier-harness-0003"}));
        panic!("{error}; actual management={management}; failed_report={failed}")
    });
    assert_eq!(report["terminal"], "succeeded", "{report}");
    let steps = report["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .filter(|step| step["kind"] == "task")
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(steps.len(), 3);
    let fact_a = fact_json(
        steps[0]["result"]
            .as_str()
            .unwrap()
            .strip_prefix("action=final&answer=")
            .unwrap_or(steps[0]["result"].as_str().unwrap()),
    );
    let fact_b = fact_json(
        steps[1]["result"]
            .as_str()
            .unwrap()
            .strip_prefix("action=final&answer=")
            .unwrap_or(steps[1]["result"].as_str().unwrap()),
    );
    let fact_c = fact_json(
        steps[2]["result"]
            .as_str()
            .unwrap()
            .strip_prefix("action=final&answer=")
            .unwrap_or(steps[2]["result"].as_str().unwrap()),
    );
    assert_eq!(fact_a["count"], 2);
    assert_eq!(fact_b["count"], 2);
    assert_eq!(fact_b["items"][0]["text"], fact_a["matches"][0]["text"]);
    assert_eq!(fact_c["valid"], true, "{fact_c}");
    assert_eq!(
        fact_c["equal"], false,
        "independent reference, not self-comparison"
    );
    for (index, adapter) in ["local-search", "local-json", "local-validate"]
        .iter()
        .enumerate()
    {
        let run_id = steps[index]["run_ids"][0].as_str().expect("child run");
        assert_tool_observation(&mut host, run_id, adapter);
    }
    host.shutdown();
}

fn drive_run(host: &mut Host, run_id: &str) -> Value {
    host.ok("run.start", json!({"run_id": run_id}));
    for _ in 0..40 {
        let status = host.ok("run.status", json!({"run_id": run_id}));
        if status["terminal"].is_string() {
            return host.ok("run.report", json!({"run_id": run_id}));
        }
        host.ok("run.advance", json!({"run_id": run_id, "max_turns": 4}));
    }
    panic!("proposal run did not finish: {run_id}")
}

fn app_c_execution() {
    let root = sandbox("app-c");
    let mut host = Host::load(&root);
    let (manifest, restored, run_config) = host.import_export_import_and_restore(APP_C);
    let agent = restored["agents"][0].clone();
    let instance = agent["instance_id"].as_str().expect("instance").to_owned();
    let session_name = run_config["session"]["name"]
        .as_str()
        .expect("session name");
    let task = run_config["io"]["input"]["example"]
        .as_str()
        .expect("task input");
    let run_one = format!("app-c-run-one-{}", std::process::id());
    let proposal_accept = format!("app-c-proposal-accept-{}", std::process::id());
    let proposal_reject = format!("app-c-proposal-reject-{}", std::process::id());
    let run_two = format!("app-c-run-two-{}", std::process::id());
    let (agent_session, report_one) =
        run_agent_task(&mut host, &instance, session_name, task, &run_one, true);
    assert!(final_answer(&report_one).contains("task-one-marker"));

    let memory = run_config["memory_proposal"].clone();
    let base_declaration = memory["base_snapshot_declaration"].clone();
    let scope = memory["scope"].as_str().expect("memory scope");
    host.ok(
        "memory.snapshot.seal",
        json!({
            "asset": memory["base_asset"],
            "source": base_declaration["source"],
            "version": base_declaration["version"],
            "scope": scope,
            "capacity": base_declaration["capacity"],
            "entries": base_declaration["entries"],
        }),
    );
    let identity = host.ok(
        "memory.snapshot.get",
        json!({"asset": memory["base_asset"]}),
    );
    assert_eq!(
        identity["identity"]["identity_digest"],
        memory["identity_digest"]
    );
    let workflow_name = memory["workflow"].as_str().expect("proposal workflow");
    let proposal_document = host.ok(
        "studio.project.read",
        json!({"name": manifest["name"], "kind": "workflow", "asset": workflow_name}),
    );
    host.ok(
        "run.prepare",
        json!({"run_id": proposal_accept.clone(), "document": proposal_document["document"], "inputs": memory["inputs"]}),
    );
    let proposal_report = drive_run(&mut host, &proposal_accept);
    assert_eq!(
        proposal_report["terminal"], "succeeded",
        "{proposal_report}"
    );
    let binding = host.ok(
        "memory.proposal.bind",
        json!({"run_id": proposal_accept.clone(), "node_id": "proposal"}),
    );
    let accepted_asset = format!("{}-next", memory["base_asset"].as_str().unwrap());
    let accepted = host.ok(
        "memory.proposal.resolve",
        json!({"binding_id": binding["binding_id"], "decision": "accept", "asset": accepted_asset.clone()}),
    );
    assert_eq!(accepted["status"], "accepted");
    assert_eq!(accepted["new_snapshot_created"], true);
    let duplicate = host.ok(
        "memory.proposal.resolve",
        json!({"binding_id": binding["binding_id"], "decision": "accept", "asset": accepted_asset.clone()}),
    );
    assert_eq!(duplicate["status"], "duplicate");
    assert_eq!(duplicate["new_snapshot_created"], false);

    let mut reject_inputs = memory["inputs"].clone();
    reject_inputs["task"] = json!("propose rejected topic");
    host.ok(
        "run.prepare",
        json!({"run_id": proposal_reject.clone(), "document": proposal_document["document"], "inputs": reject_inputs}),
    );
    drive_run(&mut host, &proposal_reject);
    let reject_binding = host.ok(
        "memory.proposal.bind",
        json!({"run_id": proposal_reject.clone(), "node_id": "proposal"}),
    );
    let rejected = host.ok(
        "memory.proposal.resolve",
        json!({"binding_id": reject_binding["binding_id"], "decision": "reject"}),
    );
    assert_eq!(rejected["status"], "rejected");
    let hibernated = host.ok(
        "agent.session.hibernate",
        json!({"agent_session": agent_session}),
    );
    assert_eq!(hibernated["cancelled"], false);
    host.shutdown();
    drop(host);

    // Fresh host, same project bundle and same original Session identity.
    let mut reopened_host = Host::load(&root);
    let (_manifest, restored_again, _config) = reopened_host.restore_existing_project(APP_C);
    let instance_again = restored_again["agents"][0]["instance_id"]
        .as_str()
        .expect("instance")
        .to_owned();
    assert_eq!(instance_again, instance);
    let reopened = reopened_host.ok(
        "agent.session.reopen",
        json!({"instance": instance_again, "name": session_name}),
    );
    assert_eq!(reopened["original_session"], true);
    assert_eq!(reopened["agent_session_id"], json!(agent_session));
    let restored_memory = reopened_host.ok(
        "memory.snapshot.get",
        json!({"asset": accepted_asset.clone()}),
    );
    assert_eq!(restored_memory["identity"]["version"], "2");
    let followup = reopened_host.ok(
        "agent.task.followup",
        json!({
            "agent_session": agent_session,
            "task": "obs=followup-task-marker",
            "prior_run_id": run_one.clone(),
            "run_id": run_two.clone(),
            "transcript_window": 8,
        }),
    );
    assert_eq!(followup["continuation"], "new_run_snapshot");
    assert_eq!(
        followup["snapshot"]["memory_versions"][accepted_asset],
        restored_memory["identity"]["identity_digest"]
    );
    let report_two = advance_agent(&mut reopened_host, &agent_session, &run_two);
    assert_eq!(report_two["workflow_outcome"], "succeeded", "{report_two}");
    let old = reopened_host.ok("agent.run.report", json!({"run_id": run_one}));
    assert_eq!(old["workflow_outcome"], "succeeded");
    reopened_host.shutdown();
}

#[test]
fn canonical_projects_export_import_and_execute_real_business() {
    app_a_execution();
    app_b_execution();
    app_c_execution();
}

#[test]
fn inline_bundles_have_no_secrets_and_exact_manifest_coverage() {
    for text in [APP_A, APP_B, APP_C] {
        let bundle: Value = serde_json::from_str(text).expect("bundle");
        assert_complete_manifest(&bundle["manifest"]);
        let mut expected = BTreeMap::new();
        for row in bundle["assets"].as_array().expect("assets") {
            let key = format!(
                "{}/{}",
                row["kind"].as_str().unwrap(),
                row["name"].as_str().unwrap()
            );
            assert!(
                expected.insert(key, row["document"].clone()).is_none(),
                "duplicate asset"
            );
        }
        for key in [
            "workflows",
            "harnesses",
            "agents",
            "orchestrations",
            "profiles",
            "run_configs",
            "skills",
        ] {
            let kind = match key {
                "workflows" => "workflow",
                "harnesses" => "harness",
                "agents" => "agent",
                "orchestrations" => "orchestration",
                "profiles" => "profile",
                "run_configs" => "run_config",
                "skills" => "skill",
                _ => unreachable!(),
            };
            for file in bundle["manifest"][key].as_array().unwrap() {
                let identity = format!("{kind}/{}", file.as_str().unwrap());
                assert!(expected.contains_key(&identity), "missing {identity}");
            }
        }
        let lower = text.to_lowercase();
        for forbidden in [
            "api_key",
            "apikey",
            "secret",
            "bearer ",
            "capability_grant",
            "private_key",
        ] {
            assert!(
                !lower.contains(forbidden),
                "bundle contains forbidden material marker {forbidden}"
            );
        }
    }
}
